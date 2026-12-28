//! One login's connection to Rithmic, and the thread that keeps it.
//!
//! Rithmic signs a session out when the same login signs in to the same
//! plant again, so a login is connected once, here, whatever wants it. A
//! [`Connection`] owns the login's runtime, where its sign-in comes from and
//! the one supervisor that signs its plants in, and it lends out two halves
//! of it: the data half ([`Client`]: the ticker and history plants) and the
//! trading half ([`Trading`]: the order and PnL plants). Either opens without
//! the other's plants, and each closes on its own; when both are closed the
//! connection ends and its threads stop.
//!
//! Both halves live by one policy. A drop is reported, and the half signs
//! in again by itself with a doubling wait the two share, after reading the
//! login again; a refusal is not retried, because the same password would
//! only be refused again; and a forced logout — the same login signing in
//! somewhere else — stops both, since signing back in would log the other
//! one out, and the two would take turns for ever.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use rithmic_rs::rti::messages::RithmicMessage;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::client::{self, dropped, DataHalf, DataPlants, Fronts, Settled, Sink, Subject, Watched};
use crate::share::{
    self, Election, HostClaim, PeerDataNotice, PeerTradingNotice, PeerTradingSink, RemoteDataEvent,
    RemoteTradingEvent, ShareDir,
};
use crate::trading::{self, Pulse, PulseSink, TradingHalf, TradingPlants, TradingWaiter, WaitKind};
use crate::{App, Client, Error, Live, Login, Trading};

/// Makes ring the process's rustls provider, before any plant dials. rustls
/// picks one by itself only while exactly one is compiled in, and the one it
/// gets has to be the one the rest of the process uses: thinkorswim and ureq
/// are built against ring too. Installing twice is harmless.
pub(crate) fn tls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// How long closing waits for a session to sign out before it lets go:
/// long enough for Rithmic to hear both plant logouts and for the sharing
/// server to drain, short enough that quitting is not held up by a silent
/// gateway.
pub const SIGN_OUT_WAIT: Duration = Duration::from_secs(6);

/// The wait before reconnecting after a drop, doubling to the ceiling, and
/// put back to the floor by a half that stayed up for [`STABLE`].
const BACKOFF_FLOOR: Duration = Duration::from_secs(1);
const BACKOFF_CEILING: Duration = Duration::from_secs(60);
const STABLE: Duration = Duration::from_secs(60);

/// What a forced logout is reported as.
pub(crate) const EVICTED: &str = "Rithmic signed this session out, as it does when the same login signs in \
                                  somewhere else";

pub(crate) type Source = Arc<dyn Fn() -> Result<Login, Error> + Send + Sync>;

/// Where the plants are signed in: Rithmic, or a test's gateway.
#[derive(Clone)]
pub(crate) enum Dial {
    Rithmic,
    #[cfg(test)]
    Fake(Arc<tests::Gateway>),
}

/// Where a half stands, as the supervisor keeps it.
#[derive(Clone, Debug)]
pub(crate) enum Phase {
    /// Closed, or never opened.
    Off,
    /// Signing in.
    Opening,
    Up(Instant),
    /// Lost, and signing in again when the wait is out.
    Down,
    /// Will not try again by itself: refused, nothing to sign in with, or
    /// signed out from elsewhere.
    Stopped(Error),
}

impl Phase {
    fn stable(&self) -> bool {
        matches!(self, Phase::Up(since) if since.elapsed() >= STABLE)
    }
}

/// Who owns a lease, watch, or renew request on a connection's supervisor:
/// the local process itself, or a peer connected over the sharing socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Local,
    Peer(u64),
}

/// Why opening the trading half failed, and whether it is closed for it.
pub(crate) type Opened = Result<(), (Error, bool)>;

pub(crate) enum Command {
    OpenData { generation: u64 },
    CloseData { done: oneshot::Sender<()> },
    Watch { generation: u64, id: u64, subject: Subject, exchange: String, sink: Sink },
    Unwatch { id: u64 },
    PeerOpenData {
        peer_id: u64,
        sink: mpsc::UnboundedSender<PeerDataNotice>,
        reply: oneshot::Sender<Result<Option<Vec<String>>, Error>>,
    },
    PeerCloseData { peer_id: u64 },
    PeerWatch { peer_id: u64, id: u64, subject: Subject, exchange: String, sink: Sink },
    DataEntitlements(Vec<String>),
    OpenTrading { generation: u64, pulse: PulseSink, reply: oneshot::Sender<Opened> },
    CloseTrading { done: oneshot::Sender<()> },
    PeerOpenTrading { peer_id: u64, sink: PeerTradingSink, reply: oneshot::Sender<Opened> },
    PeerCloseTrading { peer_id: u64 },
    /// Sign the trading half out of its plants and straight back in, and
    /// answer once it is: see [`Trading::relist`].
    RenewTrading { caller: Owner, reply: oneshot::Sender<Opened> },
    /// The host's trading book moved locally (e.g. refresh or order placement)
    /// without a push update; notify attached peers so they pull the update.
    BookMoved,
    /// Cut every plant as a network failure would, to prove recovery.
    Sever,
    /// What a forced logout on any plant does, for a test's fake plants.
    #[cfg(test)]
    ForcedOut,
    /// What a front month update on the ticker plant does, for a test's
    /// fake plants.
    #[cfg(test)]
    Rolled(rithmic_rs::rti::FrontMonthContractUpdate),
    /// What a last-trade push on the ticker plant does, for a test's fake plants.
    #[cfg(test)]
    Trade(rithmic_rs::rti::LastTrade),
    Stop { done: oneshot::Sender<()> },
}

/// Which halves are lent out, by generation: a handle from before a half
/// was closed is closed for good, even once the half opens again.
#[derive(Default)]
struct Halves {
    data: Option<u64>,
    trading: Option<u64>,
    next: u64,
}

impl Halves {
    fn mint(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

pub(crate) struct Inner {
    login: String,
    pub(crate) handle: tokio::runtime::Handle,
    /// Held to keep the threads alive, and shut down without waiting when
    /// the last handle goes. Never dropped on one of its own threads: no
    /// task holds an `Inner`.
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    pub(crate) commands: mpsc::UnboundedSender<Command>,
    source: Arc<Mutex<Source>>,
    halves: Mutex<Halves>,
    pub(crate) data: watch::Receiver<client::Told>,
    pub(crate) trading: watch::Receiver<trading::Standing>,
    pub(crate) fronts: Arc<Fronts>,
    pub(crate) book: Arc<Mutex<trading::State>>,
    pub(crate) accounts: Arc<Mutex<Vec<trading::Account>>>,
    pub(crate) refresh_flight: Arc<Mutex<Option<Arc<trading::RefreshFlight>>>>,
    pub(crate) next_watch: AtomicU64,
    ended: AtomicBool,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            runtime.shutdown_background();
        }
    }
}

impl Inner {
    pub(crate) fn login(&self) -> &str {
        &self.login
    }

    /// Is the data half lent out as `generation` still open?
    pub(crate) fn data_open(&self, generation: u64) -> bool {
        self.halves.lock().unwrap_or_else(|e| e.into_inner()).data == Some(generation)
    }

    pub(crate) fn trading_open(&self, generation: u64) -> bool {
        self.halves.lock().unwrap_or_else(|e| e.into_inner()).trading == Some(generation)
    }
}

/// A login's connection. Cheap to clone; every clone is the same one.
#[derive(Clone)]
pub struct Connection {
    inner: Arc<Inner>,
}

static CONNECTIONS: Mutex<Option<HashMap<String, Connection>>> = Mutex::new(None);

fn registry() -> std::sync::MutexGuard<'static, Option<HashMap<String, Connection>>> {
    CONNECTIONS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The connection of the login `login`, started if there is none yet.
///
/// `app` is who Rithmic is told is signing in, and is the first caller's.
/// `source` is asked for the login each time a half signs in, which is
/// when it opens and after every drop, so a password changed in the
/// keyring is the one the next sign-in uses; the latest caller's source is
/// the one asked. It runs on the connection's thread and may be slow; it
/// must not block on the connection.
///
/// Starting is the only thing here that costs anything — a runtime on two
/// threads — and nothing signs in until a half is asked for.
pub fn connection(
    app: App,
    login: &str,
    source: impl Fn() -> Result<Login, Error> + Send + Sync + 'static,
) -> Result<Connection, Error> {
    let source: Source = Arc::new(source);
    let mut registry = registry();
    let connections = registry.get_or_insert_with(HashMap::new);
    if let Some(connection) = connections.get(login)
        && !connection.inner.ended.load(Ordering::Acquire)
    {
        *connection.inner.source.lock().unwrap_or_else(|e| e.into_inner()) = source;
        return Ok(connection.clone());
    }
    let connection = Connection::start(app, login, source, Dial::Rithmic, ShareDir::from_env())?;
    connections.insert(login.to_string(), connection.clone());
    Ok(connection)
}

/// Hard-close every connection in this process on exit, signing Rithmic out
/// cleanly in parallel and releasing any shared-socket host locks so peer
/// processes can immediately promote to host.
pub fn quit() {
    client::forget_entitlements(None);
    let all: Vec<Connection> = {
        let registry = registry();
        registry.as_ref().map(|map| map.values().cloned().collect()).unwrap_or_default()
    };
    let mut pending = Vec::with_capacity(all.len());
    for connection in all {
        if let Some(finished) = connection.begin_stop() {
            pending.push((connection, finished));
        }
    }
    let deadline = Instant::now() + SIGN_OUT_WAIT;
    for (connection, finished) in pending {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let _ = connection.inner.handle.block_on(async { tokio::time::timeout(left, finished).await });
    }
}

/// Close both halves of the login `login`'s connection, if it has one,
/// waiting [`SIGN_OUT_WAIT`] at most for Rithmic to hear it.
pub fn close(login: &str) {
    client::forget_entitlements(Some(login));
    let found = registry().as_ref().and_then(|connections| connections.get(login).cloned());
    if let Some(connection) = found {
        connection.quit();
    }
}

/// Every connection with its data half open.
fn feeding() -> Vec<Connection> {
    let registry = registry();
    let Some(connections) = registry.as_ref() else { return Vec::new() };
    connections
        .values()
        .filter(|connection| connection.inner.halves.lock().unwrap_or_else(|e| e.into_inner()).data.is_some())
        .cloned()
        .collect()
}

/// Is market data open on any connection in this process?
pub fn running() -> bool {
    !feeding().is_empty()
}

/// Is market data open on the login `login`'s connection?
pub fn feeding_login(login: &str) -> bool {
    feeding().iter().any(|connection| connection.inner.login == login)
}

/// Close the data half of the login `login`'s connection alone, as
/// [`shutdown`] closes every one: the session the charts of that login's
/// feed share ends, and the other logins' go on. Its trading half is left
/// as it is.
pub fn close_data(login: &str) {
    client::forget_entitlements(Some(login));
    for connection in feeding().into_iter().filter(|connection| connection.inner.login == login) {
        connection.close_data();
    }
}

/// The data half of the login `login`'s connection, when it is open now:
/// the session the charts share, borrowed. Never opens one, nor starts a
/// connection, so whatever asks here adds no market-data session that was
/// not there already. `None` while it is closed.
pub fn open_data(login: &str) -> Option<Client> {
    let registry = registry();
    let connection = registry.as_ref()?.get(login)?;
    if connection.inner.ended.load(Ordering::Acquire) {
        return None;
    }
    let generation = connection.inner.halves.lock().unwrap_or_else(|e| e.into_inner()).data?;
    Some(Client::of(connection.inner.clone(), generation))
}

/// The data half of any login's connection that is open now, its own
/// first: [`open_data`] for `login`, else another login's, borrowed the
/// same way. Prices are the exchange's whoever hears them.
pub fn open_data_or_any(login: &str) -> Option<Client> {
    open_data(login).or_else(|| {
        let mut logins: Vec<String> = feeding().iter().map(|connection| connection.inner.login.clone()).collect();
        logins.sort();
        logins.iter().find_map(|other| open_data(other))
    })
}

/// Close the data half of every connection, waiting a few seconds at most
/// for Rithmic to acknowledge: what charting is done with. Whatever is
/// watching hears [`Error::Closed`], and the next [`Connection::data`]
/// opens it afresh. A trading half is left as it is.
pub fn shutdown() {
    client::forget_entitlements(None);
    for connection in feeding() {
        connection.close_data();
    }
}

impl Connection {
    pub(crate) fn of(inner: Arc<Inner>) -> Connection {
        Connection { inner }
    }

    pub(crate) fn start(
        app: App,
        login: &str,
        source: Source,
        dial: Dial,
        share: Option<ShareDir>,
    ) -> Result<Connection, Error> {
        tls();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rithmic")
            .enable_all()
            .build()
            .map_err(|error| Error::Connection(error.to_string()))?;
        let handle = runtime.handle().clone();
        let (commands, inbox) = mpsc::unbounded_channel();
        let (data_state, data) = watch::channel((0, client::State::Connecting));
        let (trading_state, trading) = watch::channel(trading::Standing::Connecting);
        let fronts = Arc::new(Fronts::default());
        let book = Arc::new(Mutex::new(trading::State::default()));
        let accounts = Arc::new(Mutex::new(Vec::new()));
        let refresh_flight = Arc::new(Mutex::new(None));
        let source = Arc::new(Mutex::new(source));
        let (rounds, opened) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            login: login.to_string(),
            handle: handle.clone(),
            runtime: Mutex::new(Some(runtime)),
            commands: commands.clone(),
            source: source.clone(),
            halves: Mutex::new(Halves::default()),
            data,
            trading,
            fronts: fronts.clone(),
            book: book.clone(),
            accounts: accounts.clone(),
            refresh_flight: refresh_flight.clone(),
            next_watch: AtomicU64::new(1),
            ended: AtomicBool::new(false),
        });
        let supervisor = Supervisor {
            app,
            login: login.to_string(),
            dial,
            source,
            share,
            role: Arc::new(tokio::sync::Mutex::new(ShareRole::Unassigned)),
            stopped: Arc::new(AtomicBool::new(false)),
            identity: None,
            weak: Arc::downgrade(&inner),
            commands,
            #[cfg(unix)]
            book: book.clone(),
            #[cfg(unix)]
            accounts: accounts.clone(),
            inbox,
            rounds,
            opened,
            in_flight: tokio::task::JoinSet::new(),
            closing: tokio::task::JoinSet::new(),
            data_epoch: Arc::new(AtomicU64::new(0)),
            trading_epoch: Arc::new(AtomicU64::new(0)),
            data_open_lock: Arc::new(tokio::sync::Mutex::new(())),
            trading_open_lock: Arc::new(tokio::sync::Mutex::new(())),
            local_data_gen: None,
            local_trading_gen: None,
            data: DataHalf::new(data_state, fronts),
            trading: TradingHalf::new(trading_state, book, accounts, refresh_flight),
            backoff: BACKOFF_FLOOR,
            retry: None,
            data_evicted: false,
            trading_evicted: false,
        };
        handle.spawn(supervisor.run());
        Ok(Connection { inner })
    }

    /// The login this is the connection of.
    pub fn login(&self) -> &str {
        &self.inner.login
    }

    /// The data half: the ticker and history plants, opened if they are not
    /// yet. Returns at once; the first call that needs Rithmic waits for the
    /// sign-in.
    pub fn data(&self) -> Client {
        let mut halves = self.inner.halves.lock().unwrap_or_else(|e| e.into_inner());
        let generation = match halves.data {
            Some(generation) => generation,
            None => {
                let generation = halves.mint();
                halves.data = Some(generation);
                let _ = self.inner.commands.send(Command::OpenData { generation });
                generation
            }
        };
        Client::of(self.inner.clone(), generation)
    }

    /// The trading half: the order and PnL plants, signed in if they are
    /// not yet, which this blocks for, so it is for a thread of its own.
    /// The accounts are listed, and what they push subscribed to, before it
    /// returns; what they hold now is [`Trading::refresh`]'s to ask.
    ///
    /// `pulse` hears, on the connection's thread, whenever an order,
    /// position or balance moves ([`Pulse::Moved`]), the half drops or is
    /// signed out from elsewhere ([`Pulse::Lost`]), and it is back after a
    /// drop ([`Pulse::Back`]), which is the cue to refresh and then to
    /// reconcile. It replaces the pulse of whoever opened it before.
    ///
    /// Signing in fails the first time and the half is closed again; once
    /// it has been up, a drop is reconnected, and orders are refused until
    /// it is back. An order is never sent again behind a trader's back.
    pub fn trading(&self, pulse: impl Fn(Pulse) + Send + Sync + 'static) -> Result<Trading, Error> {
        let pulse: PulseSink = Arc::new(pulse);
        let (reply, answer) = oneshot::channel();
        let generation = {
            let mut halves = self.inner.halves.lock().unwrap_or_else(|e| e.into_inner());
            let stopped = matches!(&*self.inner.trading.borrow(), trading::Standing::Stopped(_));
            let generation = match halves.trading {
                Some(generation) if !stopped => generation,
                _ => {
                    let generation = halves.mint();
                    halves.trading = Some(generation);
                    generation
                }
            };
            let _ = self.inner.commands.send(Command::OpenTrading { generation, pulse, reply });
            generation
        };
        let outcome = self.inner.handle.block_on(answer).unwrap_or(Err((Error::Closed, true)));
        match outcome {
            Ok(()) => Ok(Trading::of(self.inner.clone(), generation)),
            Err((error, closed)) => {
                if closed {
                    self.forget_trading(generation);
                }
                Err(error)
            }
        }
    }

    /// The trading half failed to open as `generation` and is closed: release
    /// our local lease while holding `halves` so a concurrent `trading()` call
    /// cannot race ahead of `CloseTrading`.
    fn forget_trading(&self, generation: u64) {
        let mut halves = self.inner.halves.lock().unwrap_or_else(|e| e.into_inner());
        if halves.trading != Some(generation) {
            return;
        }
        halves.trading = None;
        let (done, _) = oneshot::channel();
        let _ = self.inner.commands.send(Command::CloseTrading { done });
    }

    /// No half is open: take it out of the registry, so the next caller
    /// starts afresh. Called with the registry held.
    fn end(&self, registry: &mut Option<HashMap<String, Connection>>) {
        self.inner.ended.store(true, Ordering::Release);
        if let Some(connections) = registry.as_mut()
            && connections.get(&self.inner.login).is_some_and(|held| Arc::ptr_eq(&held.inner, &self.inner))
        {
            connections.remove(&self.inner.login);
        }
    }

    /// Close one local half (keeping plants up if remote peers still hold a
    /// lease, or ending the connection when no holder remains) and wait
    /// [`SIGN_OUT_WAIT`] at most.
    fn close_half(&self, data: bool, expected: Option<u64>) {
        let finished = {
            let mut halves = self.inner.halves.lock().unwrap_or_else(|e| e.into_inner());
            let held = match data {
                true => halves.data,
                false => halves.trading,
            };
            // Closed already, or closed and opened again by somebody else.
            if held.is_none() || expected.is_some_and(|expected| held != Some(expected)) {
                return;
            }
            if data {
                halves.data = None;
            } else {
                halves.trading = None;
            }
            let (done, finished) = oneshot::channel();
            let command = match data {
                true => Command::CloseData { done },
                false => Command::CloseTrading { done },
            };
            // Sent while holding `halves` so a concurrent `data()` / `trading()`
            // cannot race ahead of `Close*`.
            self.inner.commands.send(command).ok().map(|_| finished)
        };
        if let Some(finished) = finished {
            let _ = self.inner.handle.block_on(async { tokio::time::timeout(SIGN_OUT_WAIT, finished).await });
        }
    }

    /// Sign the data half out of its plants. Whatever is watching hears
    /// [`Error::Closed`].
    pub fn close_data(&self) {
        self.close_half(true, None);
    }

    /// Sign the trading half out of its plants.
    pub fn close_trading(&self) {
        self.close_half(false, None);
    }

    /// Sign the trading half out if it is still the one lent as
    /// `generation`.
    pub(crate) fn close_trading_as(&self, generation: u64) {
        self.close_half(false, Some(generation));
    }

    /// Sign the trading half, as `generation`, out of its plants and back
    /// in, and wait until it is: whatever the plants serve, they serve from
    /// what the login held when it signed in. The data half stays as it is.
    #[cfg(test)]
    pub(crate) fn renew_trading(&self, generation: u64) -> Result<(), Error> {
        if !self.inner.trading_open(generation) {
            return Err(Error::Closed);
        }
        let (reply, answer) = oneshot::channel();
        self.inner
            .commands
            .send(Command::RenewTrading { caller: Owner::Local, reply })
            .map_err(|_| Error::Closed)?;
        self.inner.handle.block_on(answer).unwrap_or(Err((Error::Closed, true))).map_err(|(error, _)| error)
    }

    /// Sign both halves out and end the connection (including any shared-socket
    /// host lock), waiting [`SIGN_OUT_WAIT`] at most. Use [`close_data`] or
    /// [`close_trading`] to release only a local half while keeping peer leases.
    pub fn close(&self) {
        self.quit();
    }

    fn begin_stop(&self) -> Option<oneshot::Receiver<()>> {
        let mut registry = registry();
        let mut halves = self.inner.halves.lock().unwrap_or_else(|e| e.into_inner());
        halves.data = None;
        halves.trading = None;
        self.end(&mut registry);
        let (done, finished) = oneshot::channel();
        self.inner.commands.send(Command::Stop { done }).ok().map(|_| finished)
    }

    /// Hard-close this connection for process exit or explicit sign-out: drops
    /// all local and peer leases, signs Rithmic out cleanly, and releases the
    /// shared-socket host lock so peers can immediately promote to host.
    pub fn quit(&self) {
        if let Some(finished) = self.begin_stop() {
            let _ = self.inner.handle.block_on(async { tokio::time::timeout(SIGN_OUT_WAIT, finished).await });
        }
    }

    /// Cut every plant the way a dropped network does, from underneath, for
    /// proving that both halves come back. Nothing in the app calls it.
    #[doc(hidden)]
    pub fn sever(&self) {
        let _ = self.inner.commands.send(Command::Sever);
    }
}

/// What a round of signing in came back with, for each half it was for.
/// Carries the per-half `OwnedMutexGuard` until adoption (or until a superseded
/// round's plants finish signing out) so a close/reopen can never race adoption.
pub(crate) struct Round {
    identity: Option<(String, String)>,
    /// True when `source` returned a `(system, user)` different from the
    /// currently signed-in/hosted identity, so `open()` aborted before dialling
    /// and the supervisor must perform a full identity reset.
    identity_mismatch: bool,
    data_epoch: u64,
    trading_epoch: u64,
    data: Option<Result<DataPlants, Error>>,
    trading: Option<Result<TradingPlants, Error>>,
    data_guard: Option<tokio::sync::OwnedMutexGuard<()>>,
    trading_guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Round {
    /// Nobody wanted it after all: sign out of whatever signed in before
    /// releasing the per-half open locks.
    async fn discard(self) {
        let _dg = self.data_guard;
        let _tg = self.trading_guard;
        if let Some(Ok(plants)) = self.data {
            plants.close(true).await;
        }
        if let Some(Ok(plants)) = self.trading {
            plants.close(true).await;
        }
    }
}

/// Where this connection stands in local Unix-socket sharing.
enum ShareRole {
    Unassigned,
    Host(HostClaim),
    #[cfg(unix)]
    Remote(std::path::PathBuf),
}

/// A per-half FIFO lock ticket registered synchronously on the supervisor
/// before spawning a task, so Tokio's LIFO scheduler can never reorder a
/// `Close*` and a subsequent `Open*` behind each other.
enum HalfPermit {
    Ready(tokio::sync::OwnedMutexGuard<()>),
    Pending(std::pin::Pin<Box<dyn std::future::Future<Output = tokio::sync::OwnedMutexGuard<()>> + Send>>),
}

impl HalfPermit {
    fn enqueue(lock: Arc<tokio::sync::Mutex<()>>) -> Self {
        let mut fut = Box::pin(lock.lock_owned());
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match fut.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(guard) => HalfPermit::Ready(guard),
            std::task::Poll::Pending => HalfPermit::Pending(fut),
        }
    }

    async fn acquire(self) -> tokio::sync::OwnedMutexGuard<()> {
        match self {
            HalfPermit::Ready(guard) => guard,
            HalfPermit::Pending(fut) => fut.await,
        }
    }
}

/// Context passed into an async [`open`] task.
struct OpenCtx {
    app: App,
    login: String,
    dial: Dial,
    source: Source,
    share: Option<ShareDir>,
    role: Arc<tokio::sync::Mutex<ShareRole>>,
    stopped: Arc<AtomicBool>,
    expected_identity: Option<(String, String)>,
    data_epoch: Arc<AtomicU64>,
    trading_epoch: Arc<AtomicU64>,
    my_data_epoch: u64,
    my_trading_epoch: u64,
    data_permit: Option<HalfPermit>,
    trading_permit: Option<HalfPermit>,
    weak: Weak<Inner>,
    #[cfg(unix)]
    book: Arc<Mutex<trading::State>>,
    #[cfg(unix)]
    accounts: Arc<Mutex<Vec<trading::Account>>>,
}

/// Sign in to the halves asked for, with the login read once for both.
/// Uses pre-enqueued per-half FIFO permits (`data_permit` / `trading_permit`),
/// holding `OwnedMutexGuard`s inside the returned `Round` until adoption (or
/// until superseded plants finish signing out).
async fn open(
    mut ctx: OpenCtx,
    data: bool,
    trading: bool,
    close_before: Option<TradingPlants>,
    prefetched: Option<Result<Login, Error>>,
) -> Round {
    // Always await data_permit before trading_permit to keep a strict global
    // lock order when a reconnect opens both halves together.
    let mut data_guard = match ctx.data_permit.take() {
        Some(permit) => Some(permit.acquire().await),
        None => None,
    };
    let mut trading_guard = match ctx.trading_permit.take() {
        Some(permit) => Some(permit.acquire().await),
        None => None,
    };

    if let Some(old) = close_before {
        old.close(true).await;
    }

    let data_live = data && ctx.data_epoch.load(Ordering::Acquire) == ctx.my_data_epoch;
    let trading_live = trading && ctx.trading_epoch.load(Ordering::Acquire) == ctx.my_trading_epoch;
    if !data_live {
        data_guard = None;
    }
    if !trading_live {
        trading_guard = None;
    }
    if ctx.stopped.load(Ordering::Acquire) || (!data_live && !trading_live) {
        return Round {
            identity: None,
            identity_mismatch: false,
            data_epoch: ctx.my_data_epoch,
            trading_epoch: ctx.my_trading_epoch,
            data: data_live.then_some(Err(Error::Closed)),
            trading: trading_live.then_some(Err(Error::Closed)),
            data_guard: None,
            trading_guard: None,
        };
    }
    // Nothing signs in anywhere until it is known where trading goes.
    #[cfg(unix)]
    if !tunnel::is_settled()
        && let Err(why) = tokio::task::spawn_blocking(tunnel::settled).await.unwrap_or_else(|error| Err(error.to_string()))
    {
        let error = Error::Connection(why);
        return Round {
            identity: None,
            identity_mismatch: false,
            data_epoch: ctx.my_data_epoch,
            trading_epoch: ctx.my_trading_epoch,
            data: data_live.then(|| Err(error.clone())),
            trading: trading_live.then_some(Err(error)),
            data_guard: None,
            trading_guard: None,
        };
    }
    // A connection may have been started before it was known.
    #[cfg(unix)]
    if let Some(far) = ShareDir::through() {
        ctx.share = Some(far);
    }
    let login = match prefetched.unwrap_or_else(|| (ctx.source)()) {
        Ok(login) => login,
        Err(error) => {
            return Round {
                identity: None,
                identity_mismatch: false,
                data_epoch: ctx.my_data_epoch,
                trading_epoch: ctx.my_trading_epoch,
                data: data_live.then(|| Err(error.clone())),
                trading: trading_live.then_some(Err(error)),
                data_guard: None,
                trading_guard: None,
            };
        }
    };
    let identity = login.identity();
    if let Some(expected) = &ctx.expected_identity
        && expected != &identity
    {
        return Round {
            identity: Some(identity),
            identity_mismatch: true,
            data_epoch: ctx.my_data_epoch,
            trading_epoch: ctx.my_trading_epoch,
            data: None,
            trading: None,
            data_guard: None,
            trading_guard: None,
        };
    }

    #[cfg(unix)]
    if let Some(dir) = &ctx.share {
        let (system, user) = &identity;
        // Before the role is locked: ssh may take a while to connect.
        let mut elsewhere = match &dir.far {
            Some(far) => Some(far.elect(system, user).await),
            None => None,
        };
        let remote_sock = {
            let mut role = ctx.role.lock().await;
            if ctx.stopped.load(Ordering::Acquire) {
                return Round {
                    identity: None,
                    identity_mismatch: false,
                    data_epoch: ctx.my_data_epoch,
                    trading_epoch: ctx.my_trading_epoch,
                    data: data_live.then_some(Err(Error::Closed)),
                    trading: trading_live.then_some(Err(Error::Closed)),
                    data_guard: None,
                    trading_guard: None,
                };
            }
            if let ShareRole::Host(ref claim) = *role
                && !claim.matches(system, user)
            {
                return Round {
                    identity: Some(identity),
                    identity_mismatch: true,
                    data_epoch: ctx.my_data_epoch,
                    trading_epoch: ctx.my_trading_epoch,
                    data: None,
                    trading: None,
                    data_guard: None,
                    trading_guard: None,
                };
            }
            if matches!(&*role, ShareRole::Unassigned | ShareRole::Remote(_)) {
                match elsewhere.take().unwrap_or_else(|| share::elect(dir, system, user, ctx.weak.clone())) {
                    Election::Host(claim) => *role = ShareRole::Host(claim),
                    Election::Remote(path) => *role = ShareRole::Remote(path),
                    Election::Failed(err) => {
                        return Round {
                            identity: None,
                            identity_mismatch: false,
                            data_epoch: ctx.my_data_epoch,
                            trading_epoch: ctx.my_trading_epoch,
                            data: data_live.then(|| Err(err.clone())),
                            trading: trading_live.then_some(Err(err)),
                            data_guard: None,
                            trading_guard: None,
                        };
                    }
                }
            }
            match &*role {
                ShareRole::Remote(path) => Some(path.clone()),
                _ => None,
            }
        };
        if let Some(sock_path) = remote_sock {
            // Another process holds the lock for this `(system, user)`: attach
            // over the shared socket without reading passwords or dialling Rithmic.
            let mut data_res = match data_live {
                true => Some(
                    share::RemoteData::connect(sock_path.clone(), system.clone(), user.clone(), dir.far.clone())
                        .await
                        .map(|(remote, ent, events)| DataPlants::remote(remote, ent, events)),
                ),
                false => None,
            };
            let mut trading_res = match trading_live {
                true => Some(
                    share::RemoteTrading::connect(
                        sock_path,
                        system.clone(),
                        user.clone(),
                        ctx.book.clone(),
                        ctx.accounts.clone(),
                        dir.far.clone(),
                    )
                    .await
                    .map(|(remote, accounts, listing, events)| {
                        TradingPlants::remote(remote, accounts, listing, events)
                    }),
                ),
                false => None,
            };
            if ctx.data_epoch.load(Ordering::Acquire) != ctx.my_data_epoch {
                if let Some(Ok(plants)) = data_res.take() {
                    plants.close(true).await;
                }
                data_guard = None;
            }
            if ctx.trading_epoch.load(Ordering::Acquire) != ctx.my_trading_epoch {
                if let Some(Ok(plants)) = trading_res.take() {
                    plants.close(true).await;
                }
                trading_guard = None;
            }
            return Round {
                identity: Some(identity),
                identity_mismatch: false,
                data_epoch: ctx.my_data_epoch,
                trading_epoch: ctx.my_trading_epoch,
                data: data_res,
                trading: trading_res,
                data_guard,
                trading_guard,
            };
        }
    }

    let credentials = match login.credentials().await {
        Ok(credentials) => credentials,
        Err(error) => {
            return Round {
                identity: Some(identity),
                identity_mismatch: false,
                data_epoch: ctx.my_data_epoch,
                trading_epoch: ctx.my_trading_epoch,
                data: data_live.then(|| Err(error.clone())),
                trading: trading_live.then_some(Err(error)),
                data_guard: None,
                trading_guard: None,
            };
        }
    };
    let data_still = data_live && ctx.data_epoch.load(Ordering::Acquire) == ctx.my_data_epoch;
    let trading_still = trading_live && ctx.trading_epoch.load(Ordering::Acquire) == ctx.my_trading_epoch;
    if !data_still {
        data_guard = None;
    }
    if !trading_still {
        trading_guard = None;
    }
    if ctx.stopped.load(Ordering::Acquire) || (!data_still && !trading_still) {
        drop(credentials);
        return Round {
            identity: None,
            identity_mismatch: false,
            data_epoch: ctx.my_data_epoch,
            trading_epoch: ctx.my_trading_epoch,
            data: data_still.then_some(Err(Error::Closed)),
            trading: trading_still.then_some(Err(Error::Closed)),
            data_guard: None,
            trading_guard: None,
        };
    }
    let (mut data_res, mut trading_res) = match ctx.dial {
        Dial::Rithmic => (
            match data_still {
                true => Some(client::connect(ctx.app, &credentials).await),
                false => None,
            },
            match trading_still {
                true => Some(trading::connect(ctx.app, &ctx.login, &credentials).await),
                false => None,
            },
        ),
        #[cfg(test)]
        Dial::Fake(gateway) => gateway.dial(data_still, trading_still),
    };
    drop(credentials);
    // If this half was closed/superseded while `connect()` was running, sign
    // out immediately and drop that half's guard right away so a queued reopen
    // or drain can proceed without waiting for the supervisor to adopt `None`.
    if ctx.data_epoch.load(Ordering::Acquire) != ctx.my_data_epoch {
        if let Some(Ok(plants)) = data_res.take() {
            plants.close(true).await;
        }
        data_guard = None;
    }
    if ctx.trading_epoch.load(Ordering::Acquire) != ctx.my_trading_epoch {
        if let Some(Ok(plants)) = trading_res.take() {
            plants.close(true).await;
        }
        trading_guard = None;
    }
    Round {
        identity: Some(identity),
        identity_mismatch: false,
        data_epoch: ctx.my_data_epoch,
        trading_epoch: ctx.my_trading_epoch,
        data: data_res,
        trading: trading_res,
        data_guard,
        trading_guard,
    }
}

/// What woke the supervisor.
enum Event {
    Command(Option<Command>),
    Round(Round),
    Retry,
    Ticker(Result<rithmic_rs::RithmicResponse, RecvError>),
    History(Result<rithmic_rs::RithmicResponse, RecvError>),
    Settled(Settled),
    Orders(Result<rithmic_rs::RithmicResponse, RecvError>),
    Pnl(Result<rithmic_rs::RithmicResponse, RecvError>),
    RemoteData(RemoteDataEvent),
    RemoteTrading(RemoteTradingEvent),
}

async fn next<T: Clone>(receiver: Option<&mut broadcast::Receiver<T>>) -> Result<T, RecvError> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

async fn recv_unbounded<T>(receiver: Option<&mut mpsc::UnboundedReceiver<T>>) -> Option<T> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

async fn until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

pub(crate) struct Supervisor {
    app: App,
    /// The login this is the connection of.
    login: String,
    dial: Dial,
    source: Arc<Mutex<Source>>,
    share: Option<ShareDir>,
    role: Arc<tokio::sync::Mutex<ShareRole>>,
    stopped: Arc<AtomicBool>,
    /// The `(system, user)` identity currently signed in or hosting; if `source`
    /// changes to a different user, both halves and any host claim are reset.
    identity: Option<(String, String)>,
    weak: Weak<Inner>,
    commands: mpsc::UnboundedSender<Command>,
    #[cfg(unix)]
    book: Arc<Mutex<trading::State>>,
    #[cfg(unix)]
    accounts: Arc<Mutex<Vec<trading::Account>>>,
    inbox: mpsc::UnboundedReceiver<Command>,
    rounds: mpsc::UnboundedSender<Round>,
    opened: mpsc::UnboundedReceiver<Round>,
    /// Active `open()` tasks tracked so `stop()` never releases `HostClaim`
    /// while a sign-in is still in flight.
    in_flight: tokio::task::JoinSet<()>,
    /// Active off-loop `plants.close(...)` tasks tracked so `stop()` waits for
    /// every Rithmic logout to finish before releasing `HostClaim`.
    closing: tokio::task::JoinSet<()>,
    /// Per-half monotonic epochs + FIFO open/close locks: graceful per-half
    /// closes (`schedule_*_close`) and opens (`sign_in`) join this FIFO queue
    /// synchronously on the supervisor before spawning, and `Round` carries the
    /// `OwnedMutexGuard` until adoption (or superseded close). Non-graceful
    /// aborts (`close(false)`), identity resets, and full `stop()` run outside it.
    data_epoch: Arc<AtomicU64>,
    trading_epoch: Arc<AtomicU64>,
    data_open_lock: Arc<tokio::sync::Mutex<()>>,
    trading_open_lock: Arc<tokio::sync::Mutex<()>>,
    /// The local generations last processed by the supervisor so an identity
    /// reset clears ONLY already-processed stale generations, never fresh ones
    /// still queued in `inbox`.
    local_data_gen: Option<u64>,
    local_trading_gen: Option<u64>,
    data: DataHalf,
    trading: TradingHalf,
    /// The wait before the next retry, shared by both halves.
    backoff: Duration,
    /// When the halves that are down sign in again.
    retry: Option<tokio::time::Instant>,
    /// Per-half forced-logout flags: keep `HostClaim` held and reject peer
    /// attaches on evicted halves (even if `Off`) until the local user reopens.
    data_evicted: bool,
    trading_evicted: bool,
}

impl Supervisor {
    async fn run(mut self) {
        loop {
            let (ticker, history, answers, remote_data) = match &mut self.data.live {
                Some((plants, subscriptions)) => {
                    let direct = !plants.is_remote();
                    (
                        direct.then_some(&mut plants.ticker_updates),
                        direct.then_some(&mut plants.history_updates),
                        direct.then_some(&mut subscriptions.settled),
                        plants.remote_events.as_mut(),
                    )
                }
                None => (None, None, None, None),
            };
            let (orders, pnl, remote_trading) = match &mut self.trading.live {
                Some(plants) => {
                    let direct = !plants.is_remote();
                    (
                        direct.then_some(&mut plants.order_updates),
                        direct.then_some(&mut plants.pnl_updates),
                        plants.remote_events.as_mut(),
                    )
                }
                None => (None, None, None),
            };
            let event = tokio::select! {
                command = self.inbox.recv() => Event::Command(command),
                Some(round) = self.opened.recv() => Event::Round(round),
                _ = until(self.retry) => Event::Retry,
                update = next(ticker) => Event::Ticker(update),
                update = next(history) => Event::History(update),
                Some(answer) = recv_unbounded(answers) => Event::Settled(answer),
                update = next(orders) => Event::Orders(update),
                update = next(pnl) => Event::Pnl(update),
                Some(ev) = recv_unbounded(remote_data) => Event::RemoteData(ev),
                Some(ev) = recv_unbounded(remote_trading) => Event::RemoteTrading(ev),
            };
            match event {
                // Every handle went away.
                Event::Command(None) => return self.stop().await,
                Event::Command(Some(Command::Stop { done })) => {
                    self.stop().await;
                    let _ = done.send(());
                    return;
                }
                Event::Command(Some(command)) => {
                    if self.command(command).await {
                        return;
                    }
                }
                Event::Round(round) => self.adopt(round).await,
                Event::Retry => {
                    self.retry = None;
                    self.reopen();
                }
                Event::Ticker(update) => match update {
                    Ok(update) => {
                        if matches!(update.message, RithmicMessage::ForcedLogout(_)) {
                            self.evict();
                        } else if let Some(error) = dropped(&update) {
                            self.data_lost(error);
                        } else if let RithmicMessage::LastTrade(trade) = &update.message {
                            self.data.watches.trade(trade);
                        } else if let RithmicMessage::OrderPriceLimits(limits) = &update.message {
                            if let Some((contract, exchange, low, high)) = client::heard_limits(limits) {
                                self.data.notify_peers(PeerDataNotice::PriceLimits {
                                    contract,
                                    exchange,
                                    low,
                                    high,
                                });
                            }
                        } else if let RithmicMessage::FrontMonthContractUpdate(rolled) = &update.message {
                            let resolved = match &mut self.data.live {
                                Some((_, subscriptions)) => self.data.watches.heard_roll(rolled, subscriptions),
                                None => None,
                            };
                            if let Some((root, exchange, contract)) = resolved {
                                self.data.notify_peers(PeerDataNotice::FrontMonth { root, exchange, contract });
                            }
                        }
                    }
                    // Trades were missed. Everything watching starts over,
                    // which to a chart means a fresh snapshot.
                    Err(RecvError::Lagged(_)) => self.data.watches.start_over(),
                    Err(RecvError::Closed) => self.data_lost(Error::Connection("the ticker plant closed".into())),
                },
                Event::History(update) => match update {
                    Ok(update) => {
                        if matches!(update.message, RithmicMessage::ForcedLogout(_)) {
                            self.evict();
                        } else if let Some(error) = dropped(&update) {
                            self.data_lost(error);
                        }
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => self.data_lost(Error::Connection("the history plant closed".into())),
                },
                Event::Settled(answer) => {
                    let subscribed_contract = match &answer {
                        Settled::Subscribed { contract, exchange, outcome: Ok(()) } => {
                            Some((contract.clone(), exchange.clone()))
                        }
                        _ => None,
                    };
                    let resolved = match &mut self.data.live {
                        Some((_, subscriptions)) => self.data.watches.settle(answer, subscriptions),
                        None => None,
                    };
                    if let Some((root, exchange, contract)) = resolved {
                        self.data.notify_peers(PeerDataNotice::FrontMonth {
                            root,
                            exchange: exchange.clone(),
                            contract: contract.clone(),
                        });
                        // Forward cached contract metadata in case the resolved
                        // front month was already subscribed by another watch.
                        self.forward_contract_meta_to_peers(&contract, &exchange, None);
                    }
                    if let Some((contract, exchange)) = subscribed_contract {
                        self.forward_contract_meta_to_peers(&contract, &exchange, None);
                    }
                }
                Event::Orders(update) | Event::Pnl(update) => match update {
                    Ok(update) => {
                        if matches!(update.message, RithmicMessage::ForcedLogout(_)) {
                            self.evict();
                        } else if let Some(error) = dropped(&update) {
                            self.trading_lost(error);
                        } else {
                            self.trading.apply(&update.message);
                        }
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => self.trading_lost(Error::Connection("the session closed".into())),
                },
                Event::RemoteData(ev) => self.remote_data_event(ev),
                Event::RemoteTrading(ev) => self.remote_trading_event(ev),
            }
        }
    }

    fn forward_contract_meta_to_peers(&self, contract: &str, exchange: &str, only_peer: Option<u64>) {
        if self.data.peers.is_empty() {
            return;
        }
        if let Some(reference) = client::reference_cached(contract, exchange) {
            let notice = PeerDataNotice::Reference {
                contract: contract.to_string(),
                exchange: exchange.to_string(),
                reference,
            };
            match only_peer {
                Some(peer_id) => self.data.notify_peer(peer_id, notice),
                None => self.data.notify_peers(notice),
            }
        }
        let (low, high) = client::price_limits(contract, exchange);
        if low.is_some() || high.is_some() {
            let notice = PeerDataNotice::PriceLimits {
                contract: contract.to_string(),
                exchange: exchange.to_string(),
                low,
                high,
            };
            match only_peer {
                Some(peer_id) => self.data.notify_peer(peer_id, notice),
                None => self.data.notify_peers(notice),
            }
        }
    }

    fn remote_data_event(&mut self, ev: RemoteDataEvent) {
        match ev {
            RemoteDataEvent::Watch { watch_id, live } => self.data.watches.tell_remote(watch_id, live),
            RemoteDataEvent::Missed => self.data.watches.start_over(),
            RemoteDataEvent::Entitlements(exchanges) => self.data.set_entitlements(&self.login, exchanges),
            RemoteDataEvent::FrontMonth { root, exchange, contract } => {
                self.data.watches.fronts.put(&root, &exchange, &contract);
            }
            RemoteDataEvent::PriceLimits { contract, exchange, low, high } => {
                client::heard_limits_values(&contract, &exchange, low, high);
            }
            RemoteDataEvent::Reference { contract, exchange, reference } => {
                client::heard_reference(&contract, &exchange, reference);
            }
            RemoteDataEvent::HostUp => {
                if let Some((plants, _)) = &self.data.live {
                    self.data.phase = Phase::Up(Instant::now());
                    self.data.watches.set(client::State::Up(plants.backend()));
                }
            }
            RemoteDataEvent::HostDown(err) => {
                self.data.phase = Phase::Down;
                self.data.watches.lose(err);
            }
            RemoteDataEvent::HostStopped(err) => {
                if let Some((plants, _)) = self.data.live.take() {
                    self.closing.spawn(plants.close(false));
                }
                self.retry = None;
                self.data.phase = Phase::Stopped(err.clone());
                self.data.watches.refuse(err);
            }
            RemoteDataEvent::Disconnected(err) => self.data_lost(err),
        }
    }

    fn remote_trading_event(&mut self, ev: RemoteTradingEvent) {
        match ev {
            RemoteTradingEvent::Listing(listing) => trading::remember_listing(&self.login, listing),
            RemoteTradingEvent::Pulse(pulse) => {
                if let Pulse::Lost(err @ (Error::Refused(_) | Error::NoLogin(_))) = &pulse {
                    if let Some(plants) = self.trading.live.take() {
                        self.closing.spawn(plants.close(false));
                    }
                    self.retry = None;
                    self.trading.phase = Phase::Stopped(err.clone());
                } else if matches!(pulse, Pulse::Lost(_)) {
                    self.trading.phase = Phase::Down;
                } else if matches!(pulse, Pulse::Back) {
                    self.trading.phase = Phase::Up(Instant::now());
                }
                self.trading.remote_pulse(pulse);
            }
            RemoteTradingEvent::Disconnected(err) => self.trading_lost(err),
        }
    }

    /// Perform a full identity reset: invalidate ONLY already-processed stale
    /// local generations BEFORE any `.await` (never wiping fresh handles queued
    /// in `inbox`), sign out both halves, drain in-flight background tasks, and
    /// release the old user's host lock.
    async fn perform_identity_reset(&mut self, keep_data_gen: Option<u64>, keep_trading_gen: Option<u64>) {
        self.data_epoch.fetch_add(1, Ordering::AcqRel);
        self.trading_epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(inner) = self.weak.upgrade() {
            let mut halves = inner.halves.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(old_gen) = self.local_data_gen
                && halves.data == Some(old_gen)
                && keep_data_gen != Some(old_gen)
            {
                halves.data = None;
            }
            if let Some(old_gen) = self.local_trading_gen
                && halves.trading == Some(old_gen)
                && keep_trading_gen != Some(old_gen)
            {
                halves.trading = None;
            }
        }
        self.local_data_gen = keep_data_gen;
        self.local_trading_gen = keep_trading_gen;
        self.data.close().await;
        self.trading.close().await;
        self.drain_background().await;
        self.release_claim().await;
        self.identity = None;
        self.data_evicted = false;
        self.trading_evicted = false;
        self.retry = None;
    }

    /// If the configured login's `(system, user)` changed from what this
    /// supervisor signed in as, perform a full identity reset before opening
    /// under the new identity so we can never trade the old user's account.
    /// Returns the read `Login` result (when `source` was consulted) so a
    /// subsequent `sign_in` does not call `source` twice.
    async fn reset_if_identity_changed(
        &mut self,
        keep_data_gen: Option<u64>,
        keep_trading_gen: Option<u64>,
    ) -> Option<Result<Login, Error>> {
        let current = self.identity.as_ref()?;
        let fetched = {
            let source = self.source.lock().unwrap_or_else(|e| e.into_inner()).clone();
            source()
        };
        if let Ok(login) = &fetched
            && &login.identity() != current
        {
            self.perform_identity_reset(keep_data_gen, keep_trading_gen).await;
        }
        Some(fetched)
    }

    /// Queue a graceful data-half logout on the per-half FIFO `data_open_lock`
    /// so it waits for any superseded in-flight open, finishes logging out
    /// BEFORE any subsequent reopen can dial, and fires `done` after logout.
    fn schedule_data_close(
        &mut self,
        plants: Option<DataPlants>,
        wait_in_flight: bool,
        done: Option<oneshot::Sender<()>>,
    ) {
        if plants.is_none() && !wait_in_flight {
            if let Some(done) = done {
                let _ = done.send(());
            }
            return;
        }
        // Enqueue in the FIFO lock queue synchronously on the supervisor BEFORE
        // spawning so a subsequent `OpenData` cannot overtake this close.
        let permit = HalfPermit::enqueue(self.data_open_lock.clone());
        self.closing.spawn(async move {
            let _guard = permit.acquire().await;
            if let Some(plants) = plants {
                plants.close(true).await;
            }
            if let Some(done) = done {
                let _ = done.send(());
            }
        });
    }

    /// Queue a graceful trading-half logout on the per-half FIFO `trading_open_lock`.
    fn schedule_trading_close(
        &mut self,
        plants: Option<TradingPlants>,
        wait_in_flight: bool,
        done: Option<oneshot::Sender<()>>,
    ) {
        if plants.is_none() && !wait_in_flight {
            if let Some(done) = done {
                let _ = done.send(());
            }
            return;
        }
        let permit = HalfPermit::enqueue(self.trading_open_lock.clone());
        self.closing.spawn(async move {
            let _guard = permit.acquire().await;
            if let Some(plants) = plants {
                plants.close(true).await;
            }
            if let Some(done) = done {
                let _ = done.send(());
            }
        });
    }

    /// Returns `true` when the supervisor has finished stopping and the loop should exit.
    async fn command(&mut self, command: Command) -> bool {
        self.reap_finished();
        match command {
            Command::OpenData { generation } => {
                let prefetched = self.reset_if_identity_changed(Some(generation), None).await;
                self.local_data_gen = Some(generation);
                self.data_evicted = false;
                self.data.local_open = true;
                self.data.watches.generation = generation;
                match &self.data.phase {
                    Phase::Up(_) => {
                        if let Some((plants, _)) = &self.data.live {
                            self.data.watches.set(client::State::Up(plants.backend()));
                        }
                        if let Some(ent) = &self.data.entitlements {
                            client::entitle(&self.login, ent.clone());
                        }
                    }
                    Phase::Opening => {
                        self.data.watches.set(client::State::Connecting);
                    }
                    Phase::Down => {
                        let current = self.data.watches.now();
                        self.data.watches.set(current);
                    }
                    Phase::Off | Phase::Stopped(_) => {
                        self.data.phase = Phase::Opening;
                        self.data.watches.set(client::State::Connecting);
                        self.sign_in(true, false, None, prefetched);
                    }
                }
            }
            Command::CloseData { done } => {
                self.local_data_gen = None;
                let was_opening = matches!(self.data.phase, Phase::Opening);
                let plants = self.data.release_local();
                let closing_half = !self.data.has_holders();
                if closing_half {
                    self.data_epoch.fetch_add(1, Ordering::AcqRel);
                }
                let stop = !self.data.has_holders() && !self.trading.has_holders() && self.end_connection_if_idle();
                if stop {
                    if let Some(plants) = plants {
                        self.closing.spawn(plants.close(true));
                    }
                    self.stop().await;
                    let _ = done.send(());
                    return true;
                }
                self.schedule_data_close(plants, closing_half && was_opening, Some(done));
            }
            Command::Watch { generation, id, subject, exchange, sink } => {
                if generation != self.data.watches.generation {
                    sink(Live::Lost(Error::Closed));
                    return false;
                }
                match &self.data.phase {
                    Phase::Off => sink(Live::Lost(Error::Closed)),
                    Phase::Stopped(error) => sink(Live::Lost(error.clone())),
                    _ => {
                        let told_lost = match self.data.watches.now() {
                            client::State::Down(error) => {
                                sink(Live::Lost(error));
                                true
                            }
                            _ => false,
                        };
                        self.data
                            .watches
                            .watched
                            .insert(id, Watched::new(Owner::Local, subject.clone(), exchange.clone(), sink, told_lost));
                        if let Some((plants, subscriptions)) = &mut self.data.live {
                            #[cfg(unix)]
                            if let Some(remote) = plants.remote_client() {
                                remote.watch(id, subject, exchange);
                                return false;
                            }
                            let _ = plants;
                            self.data.watches.begin(id, subscriptions);
                        }
                    }
                }
            }
            Command::Unwatch { id } => match &mut self.data.live {
                Some((plants, subscriptions)) => {
                    #[cfg(unix)]
                    if let Some(remote) = plants.remote_client() {
                        self.data.watches.watched.remove(&id);
                        remote.unwatch(id);
                        return false;
                    }
                    let _ = plants;
                    self.data.watches.end(id, subscriptions);
                }
                None => {
                    self.data.watches.watched.remove(&id);
                }
            },
            Command::PeerOpenData { peer_id, sink, reply } => {
                if self.data_evicted {
                    let _ = reply.send(Err(Error::Refused(EVICTED.into())));
                    return false;
                }
                self.data.peers.insert(peer_id, sink);
                match &self.data.phase {
                    Phase::Up(_) => {
                        let _ = reply.send(Ok(self.data.entitlements.clone()));
                    }
                    Phase::Down => {
                        let down = match self.data.watches.now() {
                            client::State::Down(err) => err,
                            _ => Error::Connection("the data session is reconnecting".into()),
                        };
                        self.data.notify_peer(peer_id, PeerDataNotice::Down(down));
                        let _ = reply.send(Ok(self.data.entitlements.clone()));
                    }
                    Phase::Opening => {
                        self.data.waiting_peers.push((peer_id, reply));
                    }
                    Phase::Off | Phase::Stopped(_) => {
                        self.data.phase = Phase::Opening;
                        self.data.watches.set(client::State::Connecting);
                        self.data.waiting_peers.push((peer_id, reply));
                        self.sign_in(true, false, None, None);
                    }
                }
            }
            Command::PeerCloseData { peer_id } => {
                let was_opening = matches!(self.data.phase, Phase::Opening);
                let plants = self.data.release_peer(peer_id);
                let closing_half = !self.data.has_holders();
                if closing_half {
                    self.data_epoch.fetch_add(1, Ordering::AcqRel);
                }
                let stop = !self.data.has_holders() && !self.trading.has_holders() && self.end_connection_if_idle();
                if stop {
                    if let Some(plants) = plants {
                        self.closing.spawn(plants.close(true));
                    }
                    self.stop().await;
                    return true;
                }
                self.schedule_data_close(plants, closing_half && was_opening, None);
            }
            Command::PeerWatch { peer_id, id, subject, exchange, sink } => {
                if !self.data.peers.contains_key(&peer_id) {
                    sink(Live::Lost(Error::Closed));
                    return false;
                }
                match &self.data.phase {
                    Phase::Off => sink(Live::Lost(Error::Closed)),
                    Phase::Stopped(error) => sink(Live::Lost(error.clone())),
                    _ => {
                        let told_lost = match self.data.watches.now() {
                            client::State::Down(error) => {
                                sink(Live::Lost(error));
                                true
                            }
                            _ => false,
                        };
                        self.data.watches.watched.insert(
                            id,
                            Watched::new(Owner::Peer(peer_id), subject, exchange.clone(), sink, told_lost),
                        );
                        if let Some((_, subscriptions)) = &mut self.data.live {
                            self.data.watches.begin(id, subscriptions);
                        }
                        if let Some(contract) = self.data.watches.watched.get(&id).and_then(|w| w.contract.clone()) {
                            self.forward_contract_meta_to_peers(&contract, &exchange, Some(peer_id));
                        }
                    }
                }
            }
            Command::DataEntitlements(exchanges) => {
                self.data.set_entitlements(&self.login, exchanges);
            }
            Command::OpenTrading { generation, pulse, reply } => {
                if self.weak.upgrade().is_some_and(|inner| !inner.trading_open(generation)) {
                    let _ = reply.send(Err((Error::Closed, false)));
                    return false;
                }
                let prefetched = self.reset_if_identity_changed(None, Some(generation)).await;
                self.local_trading_gen = Some(generation);
                self.trading_evicted = false;
                self.trading.local_open = true;
                self.trading.pulse = Some(pulse);
                match self.trading.phase {
                    // Up, or coming back by itself: the handle is good now.
                    Phase::Up(_) | Phase::Down => {
                        let _ = reply.send(Ok(()));
                    }
                    Phase::Opening if self.trading.been_up => {
                        let _ = reply.send(Ok(()));
                    }
                    Phase::Opening => self.trading.waiting.push(TradingWaiter {
                        owner: Owner::Local,
                        kind: WaitKind::Attach,
                        reply,
                    }),
                    Phase::Off | Phase::Stopped(_) => {
                        self.trading.reset();
                        self.trading.phase = Phase::Opening;
                        self.trading.waiting.push(TradingWaiter {
                            owner: Owner::Local,
                            kind: WaitKind::Attach,
                            reply,
                        });
                        self.sign_in(false, true, None, prefetched);
                    }
                }
            }
            Command::CloseTrading { done } => {
                self.local_trading_gen = None;
                let was_opening = matches!(self.trading.phase, Phase::Opening);
                let plants = self.trading.release_local();
                let closing_half = !self.trading.has_holders();
                if closing_half {
                    self.trading_epoch.fetch_add(1, Ordering::AcqRel);
                }
                let stop = !self.data.has_holders() && !self.trading.has_holders() && self.end_connection_if_idle();
                if stop {
                    if let Some(plants) = plants {
                        self.closing.spawn(plants.close(true));
                    }
                    self.stop().await;
                    let _ = done.send(());
                    return true;
                }
                self.schedule_trading_close(plants, closing_half && was_opening, Some(done));
            }
            Command::PeerOpenTrading { peer_id, sink, reply } => {
                if self.trading_evicted {
                    let _ = reply.send(Err((Error::Refused(EVICTED.into()), true)));
                    return false;
                }
                self.trading.peers.insert(peer_id, sink);
                match self.trading.phase {
                    Phase::Up(_) => {
                        let _ = reply.send(Ok(()));
                    }
                    Phase::Down => {
                        if let Some(sink) = self.trading.peers.get(&peer_id) {
                            let _ = sink.pulses.send(PeerTradingNotice::Pulse(Pulse::Lost(Error::Connection(
                                "the trading session is reconnecting".into(),
                            ))));
                        }
                        let _ = reply.send(Ok(()));
                    }
                    Phase::Opening if self.trading.been_up => {
                        // Host is actively reconnecting: tell the peer it is down
                        // so if the retry fails it never falsely shows `Up`.
                        if let Some(sink) = self.trading.peers.get(&peer_id) {
                            let _ = sink.pulses.send(PeerTradingNotice::Pulse(Pulse::Lost(Error::Connection(
                                "the trading session is reconnecting".into(),
                            ))));
                        }
                        let _ = reply.send(Ok(()));
                    }
                    Phase::Opening => self.trading.waiting.push(TradingWaiter {
                        owner: Owner::Peer(peer_id),
                        kind: WaitKind::Attach,
                        reply,
                    }),
                    Phase::Off | Phase::Stopped(_) => {
                        self.trading.reset();
                        self.trading.phase = Phase::Opening;
                        self.trading.waiting.push(TradingWaiter {
                            owner: Owner::Peer(peer_id),
                            kind: WaitKind::Attach,
                            reply,
                        });
                        self.sign_in(false, true, None, None);
                    }
                }
            }
            Command::PeerCloseTrading { peer_id } => {
                let was_opening = matches!(self.trading.phase, Phase::Opening);
                let plants = self.trading.release_peer(peer_id);
                let closing_half = !self.trading.has_holders();
                if closing_half {
                    self.trading_epoch.fetch_add(1, Ordering::AcqRel);
                }
                let stop = !self.data.has_holders() && !self.trading.has_holders() && self.end_connection_if_idle();
                if stop {
                    if let Some(plants) = plants {
                        self.closing.spawn(plants.close(true));
                    }
                    self.stop().await;
                    return true;
                }
                self.schedule_trading_close(plants, closing_half && was_opening, None);
            }
            Command::RenewTrading { caller, reply } => match self.trading.phase {
                // Signed out first (off the supervisor loop so live charts never
                // stall during a relist): the same login signing in again while
                // still signed in is logged out by Rithmic.
                Phase::Up(_) => {
                    #[cfg(unix)]
                    if let Some(remote) = self.trading.live.as_ref().and_then(|p| p.remote_client()).cloned() {
                        tokio::spawn(async move {
                            let outcome = remote.relist().await.map_err(|err| (err, false));
                            let _ = reply.send(outcome);
                        });
                        return false;
                    }
                    let old_plants = self.trading.live.take();
                    self.trading.phase = Phase::Opening;
                    self.trading.renew(caller);
                    self.trading.waiting.push(TradingWaiter {
                        owner: caller,
                        kind: WaitKind::Renew,
                        reply,
                    });
                    self.sign_in(false, true, old_plants, None);
                }
                // Signing in again already, which is as fresh.
                Phase::Opening | Phase::Down => self.trading.waiting.push(TradingWaiter {
                    owner: caller,
                    kind: WaitKind::Renew,
                    reply,
                }),
                Phase::Off | Phase::Stopped(_) => {
                    let _ = reply.send(Err((Error::Closed, false)));
                }
            },
            Command::BookMoved => {
                self.trading.tell(Pulse::Moved);
            }
            #[cfg(test)]
            Command::ForcedOut => self.evict(),
            #[cfg(test)]
            Command::Rolled(rolled) => {
                let resolved = match &mut self.data.live {
                    Some((_, subscriptions)) => self.data.watches.heard_roll(&rolled, subscriptions),
                    None => None,
                };
                if let Some((root, exchange, contract)) = resolved {
                    self.data.notify_peers(PeerDataNotice::FrontMonth { root, exchange, contract });
                }
            }
            #[cfg(test)]
            Command::Trade(trade) => {
                self.data.watches.trade(&trade);
            }
            Command::Sever => {
                if let Some((plants, _)) = &self.data.live {
                    plants.abort();
                }
                if let Some(plants) = &self.trading.live {
                    plants.abort();
                }
            }
            Command::Stop { .. } => unreachable!("the loop stops"),
        }
        false
    }

    fn reap_finished(&mut self) {
        while self.in_flight.try_join_next().is_some() {}
        while self.closing.try_join_next().is_some() {}
    }

    /// Wait for any in-flight `open()` and `plants.close()` tasks to finish
    /// (bounded so a silent gateway cannot hang shutdown), continuously
    /// discarding newly completed `Round`s from `opened` so their carried
    /// `OwnedMutexGuard`s are released immediately for any queued tasks.
    async fn drain_background(&mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(4), async {
            while !self.in_flight.is_empty() {
                tokio::select! {
                    round = self.opened.recv() => {
                        if let Some(round) = round {
                            round.discard().await;
                        }
                    }
                    _ = self.in_flight.join_next() => {}
                }
            }
        })
        .await;
        self.in_flight.abort_all();
        while let Ok(round) = self.opened.try_recv() {
            round.discard().await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(4), async {
            while self.closing.join_next().await.is_some() {}
        })
        .await;
    }

    /// Take this connection out of the registry when neither local nor remote
    /// holders remain, synchronized with `Connection` lock ordering (`registry`
    /// then `halves`).
    fn end_connection_if_idle(&self) -> bool {
        let Some(inner) = self.weak.upgrade() else {
            return true;
        };
        let mut reg = registry();
        let halves = inner.halves.lock().unwrap_or_else(|e| e.into_inner());
        if halves.data.is_some() || halves.trading.is_some() {
            return false;
        }
        inner.ended.store(true, Ordering::Release);
        if let Some(connections) = reg.as_mut()
            && connections.get(&inner.login).is_some_and(|held| Arc::ptr_eq(&held.inner, &inner))
        {
            connections.remove(&inner.login);
        }
        true
    }

    /// Release any held `HostClaim` off-thread, AFTER Rithmic sign-out.
    async fn release_claim(&self) {
        let old = {
            let mut role = self.role.lock().await;
            std::mem::replace(&mut *role, ShareRole::Unassigned)
        };
        if let ShareRole::Host(claim) = old {
            claim.release().await;
        }
    }

    /// If neither half is live, opening, or retrying — and we were not evicted
    /// and have no attached peers — drop `HostClaim` so we do not squat on the
    /// lock after an initial `NoLogin` or credential refusal.
    async fn maybe_release_idle_claim(&self) {
        if self.data_evicted
            || self.trading_evicted
            || !self.data.peers.is_empty()
            || !self.trading.peers.is_empty()
        {
            return;
        }
        let active = |phase: &Phase| matches!(phase, Phase::Opening | Phase::Up(_) | Phase::Down);
        if !active(&self.data.phase) && !active(&self.trading.phase) {
            self.release_claim().await;
        }
    }

    /// Sign every half out, drain all in-flight opens and closes, and ONLY THEN
    /// release any shared-socket host lock so a newly-promoted peer never races
    /// our logout or a late sign-in.
    async fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.data.close().await;
        self.trading.close().await;
        self.drain_background().await;
        self.release_claim().await;
    }

    /// Start a round of signing in for the halves named, on a task of its
    /// own, so that what is already up goes on being served meanwhile.
    fn sign_in(
        &mut self,
        data: bool,
        trading: bool,
        close_before: Option<TradingPlants>,
        prefetched: Option<Result<Login, Error>>,
    ) {
        let source = self.source.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let rounds = self.rounds.clone();
        let my_data_epoch = self.data_epoch.load(Ordering::Acquire);
        let my_trading_epoch = self.trading_epoch.load(Ordering::Acquire);
        // Enqueue in the FIFO lock queue(s) synchronously on the supervisor
        // before spawning (always data before trading) so Tokio's LIFO slot
        // can never reorder an `Open*` ahead of a preceding `Close*`.
        let data_permit = data.then(|| HalfPermit::enqueue(self.data_open_lock.clone()));
        let trading_permit = trading.then(|| HalfPermit::enqueue(self.trading_open_lock.clone()));
        let ctx = OpenCtx {
            app: self.app,
            login: self.login.clone(),
            dial: self.dial.clone(),
            source,
            share: self.share.clone(),
            role: self.role.clone(),
            stopped: self.stopped.clone(),
            expected_identity: self.identity.clone(),
            data_epoch: self.data_epoch.clone(),
            trading_epoch: self.trading_epoch.clone(),
            my_data_epoch,
            my_trading_epoch,
            data_permit,
            trading_permit,
            weak: self.weak.clone(),
            #[cfg(unix)]
            book: self.book.clone(),
            #[cfg(unix)]
            accounts: self.accounts.clone(),
        };
        self.in_flight.spawn(async move {
            let round = open(ctx, data, trading, close_before, prefetched).await;
            if let Err(mpsc::error::SendError(round)) = rounds.send(round) {
                round.discard().await;
            }
        });
    }

    /// Sign in again whatever is down.
    fn reopen(&mut self) {
        let data = matches!(self.data.phase, Phase::Down);
        let trading = matches!(self.trading.phase, Phase::Down);
        if data {
            self.data.phase = Phase::Opening;
        }
        if trading {
            self.trading.phase = Phase::Opening;
        }
        if data || trading {
            self.sign_in(data, trading, None, None);
        }
    }

    /// Try again after the shared wait, which doubles each time; a half
    /// that stayed up a while puts it back to the floor first. A second
    /// half going down before the retry joins the same one.
    fn later(&mut self, stable: bool) {
        if stable {
            self.backoff = BACKOFF_FLOOR;
        }
        if self.retry.is_none() {
            self.retry = Some(tokio::time::Instant::now() + self.backoff);
            self.backoff = (self.backoff * 2).min(BACKOFF_CEILING);
        }
    }

    async fn adopt(&mut self, round: Round) {
        self.reap_finished();
        if round.identity_mismatch {
            // `source` changed to a different `(system, user)` during a
            // reconnect, peer open, or relist: never dial the new user under
            // the old user's host lock or peer sockets. Reset everything and
            // invalidate already-processed stale handles.
            drop(round.data_guard);
            drop(round.trading_guard);
            self.perform_identity_reset(None, None).await;
            return;
        }
        if let Some(id) = round.identity {
            self.identity = Some(id);
        }
        if let Some(outcome) = round.data {
            self.adopt_data(outcome, round.data_epoch, round.data_guard).await;
        }
        if let Some(outcome) = round.trading {
            self.adopt_trading(outcome, round.trading_epoch, round.trading_guard).await;
        }
    }

    async fn adopt_data(
        &mut self,
        outcome: Result<DataPlants, Error>,
        epoch: u64,
        guard: Option<tokio::sync::OwnedMutexGuard<()>>,
    ) {
        if epoch != self.data_epoch.load(Ordering::Acquire) || !matches!(self.data.phase, Phase::Opening) {
            if let Ok(plants) = outcome {
                self.closing.spawn(async move {
                    let _guard = guard;
                    plants.close(true).await;
                });
            }
            return;
        }
        drop(guard);
        match outcome {
            Ok(plants) => {
                self.data.phase = Phase::Up(Instant::now());
                self.data.up(plants, &self.login, &self.commands);
            }
            Err(error @ (Error::Refused(_) | Error::NoLogin(_))) => {
                self.data.phase = Phase::Stopped(error.clone());
                self.data.watches.refuse(error.clone());
                self.data.fail_waiting_peers(&error);
                self.data.notify_peers(PeerDataNotice::Stopped(error));
                self.maybe_release_idle_claim().await;
            }
            Err(error) => {
                self.data.phase = Phase::Down;
                self.data.watches.lose(error.clone());
                self.data.fail_waiting_peers(&error);
                self.data.notify_peers(PeerDataNotice::Down(error));
                self.later(false);
            }
        }
    }

    async fn adopt_trading(
        &mut self,
        outcome: Result<TradingPlants, Error>,
        epoch: u64,
        guard: Option<tokio::sync::OwnedMutexGuard<()>>,
    ) {
        if epoch != self.trading_epoch.load(Ordering::Acquire) || !matches!(self.trading.phase, Phase::Opening) {
            if let Ok(plants) = outcome {
                self.closing.spawn(async move {
                    let _guard = guard;
                    plants.close(true).await;
                });
            }
            return;
        }
        drop(guard);
        match outcome {
            Ok(plants) => {
                self.trading.phase = Phase::Up(Instant::now());
                self.trading.up(plants, &self.login);
            }
            // Never up: the one who asked hears why, and it is closed.
            Err(error) if !self.trading.been_up => {
                self.trading.phase = Phase::Off;
                self.trading.fail(error, true);
                self.maybe_release_idle_claim().await;
            }
            Err(error @ (Error::Refused(_) | Error::NoLogin(_))) => {
                self.trading.phase = Phase::Stopped(error.clone());
                self.trading.fail(error, false);
                self.maybe_release_idle_claim().await;
            }
            Err(error) => {
                self.trading.phase = Phase::Down;
                self.trading.fail(error, false);
                self.later(false);
            }
        }
    }

    fn data_lost(&mut self, error: Error) {
        let Some((plants, _)) = self.data.live.take() else { return };
        self.closing.spawn(plants.close(false));
        let stable = self.data.phase.stable();
        self.data.phase = Phase::Down;
        self.data.watches.lose(error.clone());
        self.data.notify_peers(PeerDataNotice::Down(error));
        self.later(stable);
    }

    fn trading_lost(&mut self, error: Error) {
        let Some(plants) = self.trading.live.take() else { return };
        self.closing.spawn(plants.close(false));
        let stable = self.trading.phase.stable();
        self.trading.phase = Phase::Down;
        self.trading.lose(error);
        self.later(stable);
    }

    /// Rithmic logged a half out, which it does when the same login signs
    /// in somewhere else. Both halves stop: signing straight back in would
    /// log that one out in turn. Keeps `HostClaim` held so peers do not
    /// promote into a kick-fight.
    fn evict(&mut self) {
        let error = Error::Refused(EVICTED.into());
        self.data_epoch.fetch_add(1, Ordering::AcqRel);
        self.trading_epoch.fetch_add(1, Ordering::AcqRel);
        self.data_evicted = true;
        self.trading_evicted = true;
        self.retry = None;
        if !matches!(self.data.phase, Phase::Off) {
            if let Some((plants, _)) = self.data.live.take() {
                self.closing.spawn(plants.close(false));
            }
            self.data.phase = Phase::Stopped(error.clone());
            self.data.watches.refuse(error.clone());
            self.data.fail_waiting_peers(&error);
            self.data.notify_peers(PeerDataNotice::Stopped(error.clone()));
        }
        if !matches!(self.trading.phase, Phase::Off) {
            if let Some(plants) = self.trading.live.take() {
                self.closing.spawn(plants.close(false));
            }
            let never = !self.trading.been_up;
            self.trading.phase = if never { Phase::Off } else { Phase::Stopped(error.clone()) };
            self.trading.fail(error, never);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: App = App { name: "test", version: "0" };

    fn nobody() -> Result<Login, Error> {
        Err(Error::NoLogin("a test signs in to nothing".into()))
    }

    /// One login is one connection, however many ask for it; another login
    /// is another.
    #[test]
    fn a_login_has_one_connection() {
        let first = connection(APP, "test-one", nobody).unwrap();
        let again = connection(APP, "test-one", nobody).unwrap();
        let other = connection(APP, "test-other", nobody).unwrap();
        assert!(Arc::ptr_eq(&first.inner, &again.inner));
        assert!(!Arc::ptr_eq(&first.inner, &other.inner));
        assert_eq!(first.login(), "test-one");
        first.close();
        other.close();
        let after = connection(APP, "test-one", nobody).unwrap();
        assert!(!Arc::ptr_eq(&first.inner, &after.inner), "a closed connection is not handed out again");
        after.close();
    }

    /// Both halves are lent from the one connection, and the data half is
    /// one session however many charts ask.
    #[test]
    fn the_halves_share_the_connection() {
        let connection = connection(APP, "test-halves", nobody).unwrap();
        let data = connection.data();
        let again = connection.data();
        assert!(Arc::ptr_eq(&data.inner, &again.inner));
        assert_eq!(data.generation, again.generation);
        // Nothing to sign in with: the data half says so, and is not
        // retried; the trading half fails to open, and is closed for it.
        assert!(matches!(data.sign_in(), Err(Error::NoLogin(_))));
        assert!(matches!(connection.trading(|_| {}), Err(Error::NoLogin(_))));
        assert!(connection.inner.halves.lock().unwrap().trading.is_none());
        assert!(connection.inner.halves.lock().unwrap().data.is_some());
        connection.close();
        assert!(matches!(data.sign_in(), Err(Error::Closed)));
    }

    /// Borrowing a login's data half never opens it: with its trading half
    /// alone signed in, there is none to borrow and nothing is dialled; once
    /// a chart has opened it, it is that one, and closed it is gone again.
    #[test]
    fn borrowing_data_never_opens_a_session() {
        let gateway = Arc::new(Gateway::default());
        let (connection, _) = faked(&gateway);
        registry().get_or_insert_with(HashMap::new).insert("fake-borrow".into(), connection.clone());
        let _trading = connection.trading(|_| {}).expect("signed in");
        assert!(open_data("fake-borrow").is_none(), "trading alone lends no data half");
        assert!(open_data("nobody-at-all").is_none(), "nor does a login with no connection");
        assert!(registry().as_ref().unwrap().get("nobody-at-all").is_none(), "and none is started for it");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(gateway.dialled(), ["trading"], "no data plant was dialled");

        let charts = connection.data();
        let borrowed = open_data("fake-borrow").expect("the charts' data half");
        assert!(Arc::ptr_eq(&charts.inner, &borrowed.inner));
        assert_eq!(charts.generation, borrowed.generation, "the same session, not a second");
        connection.close_data();
        assert!(open_data("fake-borrow").is_none(), "closed, there is none to borrow");
        connection.close();
        registry().as_mut().unwrap().remove("fake-borrow");
    }

    /// Closing the data half leaves the connection to the trading half, and
    /// a client from before the close stays closed when it opens again.
    #[test]
    fn closing_a_half_closes_its_handles_for_good() {
        let connection = connection(APP, "test-close", nobody).unwrap();
        let before = connection.data();
        // Held open by a trading half that is still lent out.
        connection.inner.halves.lock().unwrap().trading = Some(999);
        connection.close_data();
        assert!(!connection.inner.ended.load(Ordering::Acquire), "the trading half keeps it");
        assert!(matches!(before.sign_in(), Err(Error::Closed)));
        let after = connection.data();
        assert_ne!(before.generation, after.generation);
        assert!(matches!(after.sign_in(), Err(Error::NoLogin(_))));
        assert!(matches!(before.sign_in(), Err(Error::Closed)), "still closed");
        connection.close_trading();
        connection.close_data();
        assert!(connection.inner.ended.load(Ordering::Acquire), "nothing is open: it is over");
    }

    /// A gateway that signs in to fake plants, and keeps their channels to
    /// push on or to cut.
    #[derive(Default)]
    pub(crate) struct Gateway {
        /// What each sign-in was for, in order.
        dialled: Mutex<Vec<&'static str>>,
        ticker: Mutex<Option<broadcast::Sender<rithmic_rs::RithmicResponse>>>,
        orders: Mutex<Option<broadcast::Sender<rithmic_rs::RithmicResponse>>>,
        plant: client::tests::Fake,
        desk: Arc<trading::FakeDesk>,
        /// Optional error returned by `dial` on trading (for failed-attach tests).
        fail_trading: Mutex<Option<Error>>,
        /// Optional gate held during `dial` for data (tests close/reopen mid-dial).
        data_dial_gate: Mutex<Option<Arc<Mutex<()>>>>,
        /// The accounts a trading sign-in lists.
        accounts: Mutex<Vec<trading::Account>>,
    }

    type Dialled = (Option<Result<DataPlants, Error>>, Option<Result<TradingPlants, Error>>);

    impl Gateway {
        pub(crate) fn dial(&self, data: bool, trading: bool) -> Dialled {
            let data = data.then(|| {
                let gate = self.data_dial_gate.lock().unwrap().clone();
                if let Some(gate) = gate {
                    let _g = gate.lock().unwrap();
                }
                self.dialled.lock().unwrap().push("data");
                let (ticker, updates) = broadcast::channel(64);
                *self.ticker.lock().unwrap() = Some(ticker);
                Ok(DataPlants::fake(updates, self.plant.clone()))
            });
            let trading = trading.then(|| {
                self.dialled.lock().unwrap().push("trading");
                if let Some(err) = self.fail_trading.lock().unwrap().clone() {
                    return Err(err);
                }
                let (orders, updates) = broadcast::channel(64);
                *self.orders.lock().unwrap() = Some(orders);
                Ok(TradingPlants::fake(updates, self.accounts.lock().unwrap().clone(), self.desk.clone()))
            });
            (data, trading)
        }

        fn dialled(&self) -> Vec<&'static str> {
            self.dialled.lock().unwrap().clone()
        }

        /// The network goes: every plant's channel closes.
        fn cut(&self) {
            self.ticker.lock().unwrap().take();
            self.orders.lock().unwrap().take();
        }
    }

    /// A connection to the gateway, and how many times it read the login.
    fn faked(gateway: &Arc<Gateway>) -> (Connection, Arc<AtomicU64>) {
        faked_with_share(gateway, "trader", None)
    }

    fn faked_with_share(
        gateway: &Arc<Gateway>,
        user: &str,
        share: Option<ShareDir>,
    ) -> (Connection, Arc<AtomicU64>) {
        let reads = Arc::new(AtomicU64::new(0));
        let counted = reads.clone();
        let user = user.to_string();
        let source: Source = Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(Login::Given(crate::Credentials {
                user: user.clone(),
                password: "secret".into(),
                system: crate::TEST_SYSTEM.into(),
                url: crate::TEST_URL.into(),
            }))
        });
        (Connection::start(APP, "fake", source, Dial::Fake(gateway.clone()), share).unwrap(), reads)
    }

    fn next<T>(heard: &std::sync::mpsc::Receiver<T>) -> T {
        heard.recv_timeout(Duration::from_secs(10)).expect("heard in time")
    }

    #[test]
    fn automated_trading_handle_leaves_manual_handles_manual() {
        let gateway = Arc::new(Gateway::default());
        let (connection, _) = faked(&gateway);
        let manual = connection.trading(|_| {}).expect("signed in");
        assert!(!manual.is_automated());

        let auto = manual.clone().automated();
        assert!(auto.is_automated());
        assert!(!manual.is_automated(), "cloning into automated leaves the manual handle manual");
        connection.close();
    }

    /// Trading opens without the data plants, and data without the trading
    /// ones. A drop takes both down; they come back together, on one read
    /// of the login: the data half subscribes again to what is watched, and
    /// the trading half says it is back.
    #[test]
    fn a_reconnect_subscribes_data_again_and_tells_trading() {
        let gateway = Arc::new(Gateway::default());
        let (connection, reads) = faked(&gateway);
        let (pulse, pulses) = std::sync::mpsc::channel();
        let trading = connection.trading(move |news| pulse.send(news).unwrap()).expect("signed in");
        assert_eq!(gateway.dialled(), ["trading"], "trading opened no data plants");

        let (heard, hearing) = std::sync::mpsc::channel();
        let watch = connection.data().watch("ES", "CME", move |live| heard.send(live).unwrap());
        assert_eq!(next(&hearing), Live::Watching { contract: "ESZ6".into() });
        assert_eq!(gateway.dialled(), ["trading", "data"], "data opened no trading plants");
        assert_eq!(reads.load(Ordering::SeqCst), 2);

        gateway.cut();
        assert!(matches!(next(&hearing), Live::Lost(Error::Connection(_))));
        assert_eq!(next(&hearing), Live::Watching { contract: "ESZ6".into() }, "subscribed again");
        assert!(matches!(next(&pulses), Pulse::Lost(Error::Connection(_))));
        assert_eq!(next(&pulses), Pulse::Back);
        assert!(trading.trouble().is_none(), "trading is back");
        assert_eq!(gateway.dialled(), ["trading", "data", "data", "trading"]);
        assert_eq!(reads.load(Ordering::SeqCst), 3, "one read of the login for both halves");
        assert_eq!(gateway.plant.subscribes.lock().unwrap().as_slice(), ["ESZ6", "ESZ6"]);

        drop(watch);
        connection.close();
        assert_eq!(trading.trouble(), Some(Error::Closed));
    }

    fn fake_account(id: &str) -> trading::Account {
        trading::Account { id: id.into(), name: None, currency: Some("USD".into()), fcm: "FAKE-FCM".into(), ib: "FAKE-IB".into() }
    }

    fn numbers(trading: &Trading) -> Vec<String> {
        trading.accounts().into_iter().map(|account| account.id).collect()
    }

    /// An account opened since sign-in is served only to a sign-in made
    /// since, so renewing signs the trading half out and back in: the new
    /// sign-in lists it, and the data half stays as it was. It is not told as back, which would have
    /// it refreshed twice: whoever renewed refreshes.
    #[test]
    fn renewing_trading_signs_in_again_and_lists_the_account_opened_since() {
        let gateway = Arc::new(Gateway::default());
        *gateway.accounts.lock().unwrap() = vec![fake_account("FAKE-1")];
        let (connection, _) = faked(&gateway);
        let (pulse, pulses) = std::sync::mpsc::channel();
        let trading = connection.trading(move |news| pulse.send(news).unwrap()).expect("signed in");
        let (heard, hearing) = std::sync::mpsc::channel();
        let watch = connection.data().watch("ES", "CME", move |live| heard.send(live).unwrap());
        assert_eq!(next(&hearing), Live::Watching { contract: "ESZ6".into() });
        assert_eq!(numbers(&trading), ["FAKE-1"]);

        // Bought at the firm after sign-in.
        gateway.accounts.lock().unwrap().push(fake_account("FAKE-2"));
        trading.renew().expect("signed in again");
        assert_eq!(numbers(&trading), ["FAKE-1", "FAKE-2"]);
        assert_eq!(gateway.dialled(), ["trading", "data", "trading"], "the data half stayed");
        assert!(trading.trouble().is_none());
        assert!(hearing.try_recv().is_err(), "the chart heard nothing of it");

        drop(watch);
        connection.close();
        // Anything the sign-in told was told before the close was taken.
        assert_eq!(pulses.try_iter().collect::<Vec<_>>(), [], "not told as back");
        assert_eq!(trading.renew(), Err(Error::Closed), "nothing to renew once closed");
    }

    /// Rithmic signing one half out stops both, and neither signs in again
    /// by itself: that would sign the other session out in turn. Opening
    /// trading again is a trader's choice, and signs in afresh.
    #[test]
    fn a_forced_logout_stops_both_halves() {
        let gateway = Arc::new(Gateway::default());
        let (connection, _) = faked(&gateway);
        let (pulse, pulses) = std::sync::mpsc::channel();
        let trading = connection.trading(move |news| pulse.send(news).unwrap()).expect("signed in");
        let (heard, hearing) = std::sync::mpsc::channel();
        let watch = connection.data().watch("ES", "CME", move |live| heard.send(live).unwrap());
        assert_eq!(next(&hearing), Live::Watching { contract: "ESZ6".into() });

        // What a `ForcedLogout` on any plant does; `rithmic-rs` builds no
        // update outside its own plants.
        connection.inner.commands.send(Command::ForcedOut).unwrap();
        let evicted = Error::Refused(EVICTED.into());
        assert_eq!(next(&hearing), Live::Lost(evicted.clone()));
        assert_eq!(next(&pulses), Pulse::Lost(evicted.clone()));
        assert_eq!(trading.trouble(), Some(evicted.clone()));
        std::thread::sleep(BACKOFF_FLOOR + Duration::from_millis(500));
        assert_eq!(gateway.dialled(), ["trading", "data"], "nothing signed in again");
        assert!(matches!(connection.data().sign_in(), Err(Error::Refused(_))));

        let again = connection.trading(|_| {}).expect("signed in again");
        assert!(again.trouble().is_none());
        assert_eq!(trading.trouble(), Some(Error::Closed), "the one from before stays signed out");
        assert_eq!(gateway.dialled(), ["trading", "data", "trading"]);
        drop(watch);
        connection.close();
    }

    /// Signing trading out leaves the data half watching; closing the
    /// connection ends both, and what was watching hears so.
    #[test]
    fn closing_trading_leaves_data_and_closing_both_ends_it() {
        let gateway = Arc::new(Gateway::default());
        let (connection, _) = faked(&gateway);
        let trading = connection.trading(|_| {}).expect("signed in");
        let (heard, hearing) = std::sync::mpsc::channel();
        let watch = connection.data().watch("ES", "CME", move |live| heard.send(live).unwrap());
        assert_eq!(next(&hearing), Live::Watching { contract: "ESZ6".into() });

        trading.sign_out();
        assert_eq!(trading.trouble(), Some(Error::Closed));
        assert!(!connection.inner.ended.load(Ordering::Acquire), "the data half keeps it");
        assert!(hearing.recv_timeout(Duration::from_millis(300)).is_err(), "the watch heard nothing");

        connection.close();
        assert_eq!(next(&hearing), Live::Lost(Error::Closed));
        assert!(connection.inner.ended.load(Ordering::Acquire));
        drop(watch);
    }

    /// An order on a chart fed from elsewhere still finds its contract: the
    /// trading half asks the data half, opening it to ask, watches only
    /// until it is answered, and remembers the answer once the data half
    /// has closed.
    #[test]
    fn trading_finds_a_front_month_no_chart_asked_for() {
        let gateway = Arc::new(Gateway::default());
        let (connection, _) = faked(&gateway);
        let trading = connection.trading(|_| {}).expect("signed in");
        assert_eq!(client::found_front_month("RTY", "CME"), None);

        let (found, finding) = std::sync::mpsc::channel();
        let once = found.clone();
        // Held up, so that the second ask comes before the first is answered.
        gateway.plant.slow.lock().unwrap().insert("RTY".into());
        assert_eq!(trading.front_month("RTY", "CME", move || once.send(()).unwrap()), None, "never waits");
        assert_eq!(trading.front_month("RTY", "CME", move || found.send(()).unwrap()), None);
        gateway.plant.gate.add_permits(1);
        next(&finding);
        assert!(finding.recv_timeout(Duration::from_millis(300)).is_err(), "asked once");
        assert_eq!(gateway.dialled(), ["trading", "data"], "the data half opened to ask");
        assert_eq!(trading.front_month("RTY", "CME", || panic!("known")), Some("RTYZ6".into()));
        assert_eq!(gateway.plant.subscribes.lock().unwrap().as_slice(), ["RTYZ6"]);

        connection.close_data();
        let kept = client::found_front_month("RTY", "CME");
        assert_eq!(kept, Some(("RTYZ6".into(), true)), "kept past the data half");
        assert_eq!(trading.front_month("RTY", "CME", || panic!("known")), Some("RTYZ6".into()));
        connection.close();
    }

    /// Rithmic pushes a roll to the ticker plant, and a chart on the root's
    /// front month follows it to the new contract without asking, while a
    /// chart on the contract itself stays; the trading half sees the new
    /// one as found.
    #[test]
    fn a_pushed_roll_moves_a_chart_on_the_front_month_and_not_one_on_the_contract() {
        let gateway = Arc::new(Gateway::default());
        let (connection, _) = faked(&gateway);
        let (heard, hearing) = std::sync::mpsc::channel();
        let front = connection.data().watch("YM", "CBOT", move |live| heard.send(live).unwrap());
        assert_eq!(next(&hearing), Live::Watching { contract: "YMZ6".into() });
        let (heard, hearing_fixed) = std::sync::mpsc::channel();
        let fixed = connection.data().watch_contract("YMZ6", "CBOT", move |live| heard.send(live).unwrap());
        assert_eq!(next(&hearing_fixed), Live::Watching { contract: "YMZ6".into() });
        assert_eq!(gateway.plant.asked.lock().unwrap().as_slice(), ["YM"], "the contract watch asked nothing");

        let mut rolled = rithmic_rs::rti::FrontMonthContractUpdate::default();
        rolled.symbol = Some("YM".into());
        rolled.exchange = Some("CBOT".into());
        rolled.trading_symbol = Some("YMH7".into());
        rolled.trading_exchange = Some("CBOT".into());
        connection.inner.commands.send(Command::Rolled(rolled)).unwrap();
        assert_eq!(next(&hearing), Live::Watching { contract: "YMH7".into() });
        assert!(hearing_fixed.recv_timeout(Duration::from_millis(300)).is_err(), "the contract watch stays");
        assert_eq!(gateway.plant.subscribes.lock().unwrap().as_slice(), ["YMZ6", "YMH7"]);
        assert!(gateway.plant.unsubscribes.lock().unwrap().is_empty(), "YMZ6 is still watched");
        assert_eq!(client::found_front_month("YM", "CBOT"), Some(("YMH7".into(), true)));
        assert_eq!(gateway.plant.asked.lock().unwrap().as_slice(), ["YM"], "nothing asked again");

        drop(fixed);
        eventually(|| gateway.plant.unsubscribes.lock().unwrap().as_slice() == ["YMZ6"]);
        drop(front);
        eventually(|| gateway.plant.unsubscribes.lock().unwrap().as_slice() == ["YMZ6", "YMH7"]);
        connection.close();
    }

    /// Wait for what a task of the connection's does after the command
    /// that asked for it has been taken.
    fn eventually(check: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !check() {
            assert!(std::time::Instant::now() < deadline, "in time");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    fn temp_share_dir(tag: &str) -> (ShareDir, std::path::PathBuf) {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("rithmic-share-test-{}-{tag}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        (ShareDir::custom(path.clone()), path)
    }

    #[cfg(unix)]
    fn push_last_trade(conn: &Connection, symbol: &str, exchange: &str, price: f64, size: i32, ssboe: i32) {
        let mut trade = rithmic_rs::rti::LastTrade::default();
        trade.symbol = Some(symbol.into());
        trade.exchange = Some(exchange.into());
        trade.trade_price = Some(price);
        trade.trade_size = Some(size);
        trade.ssboe = Some(ssboe);
        trade.usecs = Some(0);
        conn.inner.commands.send(Command::Trade(trade)).unwrap();
    }

    /// Two connections sharing a socket dir for the same `(system, user)` elect
    /// one host; the second attaches over the Unix domain socket without ever
    /// dialling its own gateway, receives live trades, cached `Live::Last` for
    /// late-joining watches, front-month rolls, and chunked history replays.
    #[cfg(unix)]
    #[test]
    fn shared_socket_elects_one_host_and_serves_peer_data_without_second_dial() {
        let (dir, dir_path) = temp_share_dir("data");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.plant.bars_reply.lock().unwrap() = vec![crate::Bar {
            start: 1_700_000_000,
            open: 5000.0,
            high: 5005.0,
            low: 4998.0,
            close: 5002.0,
            volume: 42,
        }];
        *host_gw.plant.trades_reply.lock().unwrap() = vec![crate::Trade {
            at_nanos: 1_700_000_001_000_000_000,
            price: 5002.25,
            size: 3,
            aggressor: Some(crate::Side::Buy),
        }];

        let (host, _) = faked_with_share(&host_gw, "shared-data-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "shared-data-user", Some(dir));

        // Host opens data first and wins election.
        let (host_tx, host_rx) = std::sync::mpsc::channel();
        let host_watch = host.data().watch("ES", "CME", move |live| host_tx.send(live).unwrap());
        assert_eq!(next(&host_rx), Live::Watching { contract: "ESZ6".into() });
        assert_eq!(host_gw.dialled(), ["data"]);

        // Peer opens data and attaches over the Unix socket; zero dials on peer_gw!
        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let peer_watch = peer.data().watch("ES", "CME", move |live| peer_tx.send(live).unwrap());
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() });
        assert!(peer_gw.dialled().is_empty(), "peer must never dial Rithmic directly");

        // Live trade pushed on host reaches both host and peer.
        push_last_trade(&host, "ESZ6", "CME", 5010.25, 7, 1_700_000_010);
        let h_live = next(&host_rx);
        let p_live = next(&peer_rx);
        assert!(matches!(h_live, Live::Trade(t) if t.price == 5010.25 && t.size == 7));
        assert!(matches!(p_live, Live::Trade(t) if t.price == 5010.25 && t.size == 7));

        // Late-joining watch on the peer gets Live::Watching AND cached Live::Last.
        let (late_tx, late_rx) = std::sync::mpsc::channel();
        let late_watch = peer.data().watch("ES", "CME", move |live| late_tx.send(live).unwrap());
        assert_eq!(next(&late_rx), Live::Watching { contract: "ESZ6".into() });
        assert!(matches!(next(&late_rx), Live::Last(t) if t.price == 5010.25 && t.size == 7));

        // Chunked history and contract listing over the shared socket.
        let bars = peer.data().bars("ESZ6", "CME", crate::Period::Minutes(1), 1_699_999_900, 1_700_000_100).unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].close, 5002.0);
        let trades = peer.data().trades("ESZ6", "CME", 1_699_999_900, 1_700_000_100).unwrap();
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].price, 5002.25);
        let listed = peer.data().listed("ES", "CME").unwrap();
        assert_eq!(listed, vec![("ESZ6".into(), (2026, 12, 18))]);

        // Pushed front-month roll on host rolls both host and peer.
        let mut rolled = rithmic_rs::rti::FrontMonthContractUpdate::default();
        rolled.symbol = Some("ES".into());
        rolled.exchange = Some("CME".into());
        rolled.trading_symbol = Some("ESH7".into());
        rolled.trading_exchange = Some("CME".into());
        host.inner.commands.send(Command::Rolled(rolled)).unwrap();
        assert_eq!(next(&host_rx), Live::Watching { contract: "ESH7".into() });
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESH7".into() });
        assert!(peer_gw.dialled().is_empty());

        drop(late_watch);
        drop(peer_watch);
        drop(host_watch);
        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Trading over the shared socket preserves each caller's CME Rule 576
    /// `automated` flag in BOTH directions (manual host + automated peer, and
    /// automated host + manual peer) and guarantees read-your-own-writes book
    /// visibility on the peer immediately after `place`.
    #[cfg(unix)]
    #[test]
    fn shared_socket_trading_preserves_automated_flag_both_ways_and_syncs_book() {
        let (dir, dir_path) = temp_share_dir("trading");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];

        let (host, _) = faked_with_share(&host_gw, "shared-trade-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "shared-trade-user", Some(dir));

        // Direction 1: Manual host + Automated peer.
        let host_manual = host.trading(|_| {}).expect("host signed in");
        let peer_auto = peer.trading(|_| {}).expect("peer attached").automated();
        assert_eq!(numbers(&peer_auto), ["ACCT-1"]);
        assert!(peer_gw.dialled().is_empty(), "peer did not dial trading directly");

        let order = trading::Order {
            account: "ACCT-1".into(),
            contract: "ESZ6".into(),
            exchange: "CME".into(),
            side: crate::Side::Buy,
            qty: 2,
            kind: trading::Kind::Limit,
            price: Some(5000.0),
            tag: "peer-auto".into(),
        };
        let peer_basket = peer_auto.place(&order).expect("peer placed order");
        // Read-your-own-writes: peer's book immediately contains its placed order!
        assert!(
            peer_auto.book().orders.iter().any(|o| o.basket_id == peer_basket),
            "peer book must reflect placed order before place() returns"
        );

        let mut manual_order = order.clone();
        manual_order.tag = "host-manual".into();
        let _ = host_manual.place(&manual_order).expect("host placed order");

        // Direction 2: Automated host + Manual peer.
        let host_auto = host_manual.clone().automated();
        let peer_manual = peer.trading(|_| {}).expect("peer manual handle");
        let mut peer_manual_order = order.clone();
        peer_manual_order.tag = "peer-manual".into();
        let _ = peer_manual.place(&peer_manual_order).expect("peer manual placed");
        let mut host_auto_order = order.clone();
        host_auto_order.tag = "host-auto".into();
        let _ = host_auto.place(&host_auto_order).expect("host auto placed");

        let calls = host_gw.desk.calls.lock().unwrap().clone();
        let flags: Vec<bool> = calls
            .iter()
            .map(|c| match c {
                trading::FakeOrderCall::Place { automated, .. } => *automated,
                _ => panic!("expected Place call"),
            })
            .collect();
        assert_eq!(flags, [true, false, false, true], "CME Rule 576 automated flag preserved in both directions");
        assert!(peer_gw.dialled().is_empty());

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// A login hosted on another computer, started weeks before this one:
    /// orders go through whatever its clock says, and nothing is ever signed
    /// in from here, not even once the program there has gone.
    #[cfg(unix)]
    #[test]
    fn a_login_on_another_computer_trades_there_and_never_signs_in_here() {
        let (dir, path) = temp_share_dir("far");
        trades_there(dir, path.clone(), share::Far::Dir(path));
    }

    /// The same through ssh; and an order is not left on a link that has
    /// stalled, to arrive when it moves again.
    #[cfg(unix)]
    #[test]
    fn a_login_on_another_computer_is_reached_through_ssh() {
        let Some(desk) = tunnel::desk::Desk::start("rithmic") else { return };
        let through: &'static tunnel::Tunnel = Box::leak(Box::new(desk.tunnel("client")));
        let path = desk.dir.join("shares");
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        trades_there(ShareDir::custom(path.clone()), path, share::Far::Tunnel(through));
        through.close();
    }

    #[cfg(unix)]
    fn trades_there(dir: ShareDir, dir_path: std::path::PathBuf, far: share::Far) {
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];
        let away = ShareDir { skew_ms: 21 * 86_400_000, ..dir };

        let near = || faked_with_share(&peer_gw, "far-user", Some(ShareDir::reached(far.clone()))).0;
        let early = near().trading(|_| {}).err().expect("nobody is signed in there yet");
        assert!(early.to_string().contains("no program on desk is signed in"), "{early}");

        let (host, _) = faked_with_share(&host_gw, "far-user", Some(away));
        let hosting = host.trading(|_| {}).expect("host signed in");
        let (pulse_tx, pulse_rx) = std::sync::mpsc::channel();
        let peer = near();
        let trading = peer.trading(move |pulse| drop(pulse_tx.send(pulse))).expect("reached it there");
        assert_eq!(numbers(&trading), ["ACCT-1"]);
        let order = trading::Order {
            account: "ACCT-1".into(),
            contract: "ESZ6".into(),
            exchange: "CME".into(),
            side: crate::Side::Buy,
            qty: 1,
            kind: trading::Kind::Limit,
            price: Some(5000.0),
            tag: "far".into(),
        };
        let basket = trading.place(&order).expect("placed there");
        assert!(trading.book().orders.iter().any(|o| o.basket_id == basket));
        trading.cancel("ACCT-1", &basket).expect("cancelled there");
        if let share::Far::Tunnel(tunnel) = far {
            let sent = host_gw.desk.calls.lock().unwrap().len();
            std::thread::sleep(Duration::from_millis(600));
            let held = tunnel::desk::Held::hold(tunnel);
            let refused = trading.place(&order).unwrap_err();
            assert!(matches!(refused, Error::Rejected(_)), "known not to be sent: {refused:?}");
            drop(held);
            std::thread::sleep(Duration::from_millis(600));
            assert_eq!(host_gw.desk.calls.lock().unwrap().len(), sent, "it arrived late");
        }

        drop(hosting);
        host.quit();
        let lost = |pulse: &Pulse| matches!(pulse, Pulse::Lost(_));
        assert!(pulse_rx.iter().take(20).any(|pulse| lost(&pulse)), "told of the drop");
        assert!(trading.place(&order).is_err(), "nowhere to place it");
        std::thread::sleep(BACKOFF_FLOOR * 2);
        assert!(peer_gw.dialled().is_empty(), "signed in from here");
        peer.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Host closing its local half keeps the plants alive while a peer holds a
    /// lease; reopening locally reuses the live plants without redialling; and
    /// when the host exits (`quit()`), the peer promotes itself to host.
    #[cfg(unix)]
    #[test]
    fn host_local_close_keeps_peer_alive_and_host_quit_promotes_peer() {
        let (dir, dir_path) = temp_share_dir("lifecycle");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];
        *peer_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];

        let (host, _) = faked_with_share(&host_gw, "lifecycle-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "lifecycle-user", Some(dir));

        let (host_tx, host_rx) = std::sync::mpsc::channel();
        let host_watch = host.data().watch("ES", "CME", move |live| host_tx.send(live).unwrap());
        assert_eq!(next(&host_rx), Live::Watching { contract: "ESZ6".into() });

        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let peer_watch = peer.data().watch("ES", "CME", move |live| peer_tx.send(live).unwrap());
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() });
        let (pulse_tx, pulse_rx) = std::sync::mpsc::channel();
        let peer_trading = peer.trading(move |p| pulse_tx.send(p).unwrap()).expect("peer trading");
        assert_eq!(host_gw.dialled(), ["data", "trading"]);
        assert!(peer_gw.dialled().is_empty());

        // Host closes its local data half -> local watch closes, peer keeps receiving live trades!
        host.close_data();
        assert_eq!(next(&host_rx), Live::Lost(Error::Closed));
        push_last_trade(&host, "ESZ6", "CME", 5025.5, 4, 1_700_000_020);
        assert!(matches!(next(&peer_rx), Live::Trade(t) if t.price == 5025.5));

        // Host reopens local data -> reuses the already-live data plants (zero second dial!).
        host.data().sign_in().expect("reused live data");
        assert_eq!(host_gw.dialled(), ["data", "trading"]);

        // Host quits (process exit) -> releases flock & socket -> peer promotes itself to Host!
        drop(host_watch);
        host.quit();

        assert!(matches!(next(&peer_rx), Live::Lost(Error::Connection(_))));
        assert!(matches!(next(&pulse_rx), Pulse::Lost(Error::Connection(_))));
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() }, "peer promoted and resubscribed");
        assert_eq!(next(&pulse_rx), Pulse::Back, "peer trading promoted and came back");
        assert!(peer_trading.trouble().is_none());
        assert_eq!(peer_gw.dialled().len(), 2, "peer dialled both halves once promoted");

        drop(peer_watch);
        peer.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// A forced logout (`EVICTED`) on the host stops both halves, keeps the
    /// host lock held, and notifies peers — so peers stop instead of promoting
    /// into a kick-fight.
    #[cfg(unix)]
    #[test]
    fn forced_logout_on_host_stops_peer_without_kick_fight() {
        let (dir, dir_path) = temp_share_dir("evict");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];

        let (host, _) = faked_with_share(&host_gw, "evict-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "evict-user", Some(dir));

        let (host_tx, host_rx) = std::sync::mpsc::channel();
        let _host_watch = host.data().watch("ES", "CME", move |live| host_tx.send(live).unwrap());
        assert_eq!(next(&host_rx), Live::Watching { contract: "ESZ6".into() });
        let _host_trading = host.trading(|_| {}).expect("host trading");

        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let _peer_watch = peer.data().watch("ES", "CME", move |live| peer_tx.send(live).unwrap());
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() });
        let (pulse_tx, pulse_rx) = std::sync::mpsc::channel();
        let peer_trading = peer.trading(move |p| pulse_tx.send(p).unwrap()).expect("peer trading");

        // Rithmic forces host out.
        host.inner.commands.send(Command::ForcedOut).unwrap();
        let evicted = Error::Refused(EVICTED.into());
        assert_eq!(next(&peer_rx), Live::Lost(evicted.clone()));
        assert_eq!(next(&pulse_rx), Pulse::Lost(evicted.clone()));
        assert_eq!(peer_trading.trouble(), Some(evicted));

        // Wait past BACKOFF_FLOOR: neither host nor peer should redial!
        std::thread::sleep(BACKOFF_FLOOR + Duration::from_millis(500));
        assert_eq!(host_gw.dialled(), ["data", "trading"]);
        assert!(peer_gw.dialled().is_empty(), "peer must NOT promote into a kick-fight after eviction");

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// A host killed with `SIGKILL` leaves a stale `.sock` file behind, while
    /// the OS kernel releases its `flock`; a peer immediately promotes to host,
    /// cleans up the stale socket, and binds a fresh one.
    #[cfg(unix)]
    #[test]
    fn host_sigkill_releases_flock_and_peer_promotes() {
        const HELPER_ENV: &str = "RITHMIC_TEST_SIGKILL_HOST_DIR";
        if let Ok(dir_str) = std::env::var(HELPER_ENV) {
            // Child process role: claim host, open data, print READY, sleep until SIGKILL.
            let dir = ShareDir::custom(std::path::PathBuf::from(dir_str));
            let gw = Arc::new(Gateway::default());
            let (host, _) = faked_with_share(&gw, "sigkill-user", Some(dir));
            let (tx, rx) = std::sync::mpsc::channel();
            let _w = host.data().watch("ES", "CME", move |live| tx.send(live).unwrap());
            assert_eq!(next(&rx), Live::Watching { contract: "ESZ6".into() });
            println!("HOST_READY");
            use std::io::Write;
            let _ = std::io::stdout().flush();
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }

        let (dir, dir_path) = temp_share_dir("sigkill");
        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(exe)
            .arg("--exact")
            .arg("connection::tests::host_sigkill_releases_flock_and_peer_promotes")
            .arg("--nocapture")
            .env(HELPER_ENV, &dir_path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn child host");

        // Wait for child to announce HOST_READY.
        let stdout = child.stdout.take().unwrap();
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).unwrap();
            assert!(n > 0, "child exited before HOST_READY");
            if line.trim() == "HOST_READY" {
                break;
            }
        }

        // Parent attaches as peer over the real cross-process Unix domain socket!
        let peer_gw = Arc::new(Gateway::default());
        let (peer, _) = faked_with_share(&peer_gw, "sigkill-user", Some(dir));
        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let peer_watch = peer.data().watch("ES", "CME", move |live| peer_tx.send(live).unwrap());
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() });
        assert!(peer_gw.dialled().is_empty(), "parent attached to child host over Unix socket");

        // SIGKILL the child host — no Drop runs, stale .sock remains, OS releases flock.
        child.kill().unwrap();
        let _ = child.wait();

        assert!(matches!(next(&peer_rx), Live::Lost(Error::Connection(_))));
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() }, "parent promoted after SIGKILL");
        assert_eq!(peer_gw.dialled(), ["data"]);

        drop(peer_watch);
        peer.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// A failed peer attach must remove the peer from `peers` and release an
    /// otherwise idle `HostClaim` so another process can become host.
    #[cfg(unix)]
    #[test]
    fn failed_peer_attach_does_not_leak_lease_and_releases_lock() {
        let (dir, dir_path) = temp_share_dir("failed-attach");
        let host_gw = Arc::new(Gateway::default());
        *host_gw.fail_trading.lock().unwrap() = Some(Error::Refused("bad trading password".into()));
        let peer_gw = Arc::new(Gateway::default());
        *peer_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-OK")];

        let (host, _) = faked_with_share(&host_gw, "fail-attach-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "fail-attach-user", Some(dir.clone()));

        // Host opens data so it wins the flock, while trading is configured to fail.
        let (host_tx, host_rx) = std::sync::mpsc::channel();
        let host_watch = host.data().watch("ES", "CME", move |live| host_tx.send(live).unwrap());
        assert_eq!(next(&host_rx), Live::Watching { contract: "ESZ6".into() });

        // Peer tries to open trading -> fails with Refused.
        let err = peer.trading(|_| {}).err().expect("peer trading should fail");
        assert!(matches!(err, Error::Refused(_)));

        // Host now closes its local data half. Because the failed trading peer
        // was cleaned up (NOT leaked in `trading.peers`), the host has zero
        // holders left and shuts down + releases the lock!
        drop(host_watch);
        host.close_data();
        eventually(|| host.inner.ended.load(Ordering::Acquire));

        // Now a fresh process with working credentials immediately elects itself
        // host and signs in to trading without being locked out.
        let (fresh, _) = faked_with_share(&peer_gw, "fail-attach-user", Some(dir));
        let fresh_trading = fresh.trading(|_| {}).expect("fresh host signed in");
        assert_eq!(numbers(&fresh_trading), ["ACCT-OK"]);

        peer.quit();
        fresh.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Changing the login's `(system, user)` identity on a host connection must
    /// never reuse the old user's plants, even while a peer held a lease.
    #[cfg(unix)]
    #[test]
    fn identity_change_on_host_never_reuses_old_users_plants() {
        let (dir, dir_path) = temp_share_dir("id-change");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("USER-A-ACCT")];

        let current_user = Arc::new(Mutex::new("user-a".to_string()));
        let u_clone = current_user.clone();
        let source: Source = Arc::new(move || {
            let user = u_clone.lock().unwrap().clone();
            Ok(Login::Given(crate::Credentials {
                user,
                password: "secret".into(),
                system: crate::TEST_SYSTEM.into(),
                url: crate::TEST_URL.into(),
            }))
        });
        let host = Connection::start(APP, "id-change", source, Dial::Fake(host_gw.clone()), Some(dir.clone())).unwrap();
        let (peer, _) = faked_with_share(&peer_gw, "user-a", Some(dir));

        let host_t1 = host.trading(|_| {}).expect("user-a trading");
        assert_eq!(numbers(&host_t1), ["USER-A-ACCT"]);
        let _peer_t = peer.trading(|_| {}).expect("peer on user-a");

        // Local host closes trading (peer keeps user-a's plants alive), then
        // credentials switch to user-b and host opens trading again.
        host.close_trading();
        *current_user.lock().unwrap() = "user-b".into();
        *host_gw.accounts.lock().unwrap() = vec![fake_account("USER-B-ACCT")];

        let host_t2 = host.trading(|_| {}).expect("user-b trading");
        assert_eq!(numbers(&host_t2), ["USER-B-ACCT"], "must sign in fresh as user-b, never reuse user-a");
        assert_eq!(host_gw.dialled(), ["trading", "trading"]);

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Overlapping `refresh()` calls from host and peer coalesce into a single
    /// host refresh so concurrent refreshes never corrupt `positions_pushed`.
    #[cfg(unix)]
    #[test]
    fn overlapping_host_and_peer_refreshes_coalesce_single_flight() {
        let (dir, dir_path) = temp_share_dir("refresh-coalesce");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];
        *host_gw.desk.refresh_delay.lock().unwrap() = Some(Duration::from_millis(200));

        let (host, _) = faked_with_share(&host_gw, "coalesce-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "coalesce-user", Some(dir));

        let host_t = host.trading(|_| {}).expect("host trading");
        let peer_t = peer.trading(|_| {}).expect("peer trading");

        let h_clone = host_t.clone();
        let p_clone = peer_t.clone();
        let t1 = std::thread::spawn(move || h_clone.refresh());
        std::thread::sleep(Duration::from_millis(40));
        let t2 = std::thread::spawn(move || p_clone.refresh());

        t1.join().unwrap().expect("host refresh ok");
        t2.join().unwrap().expect("peer refresh ok");
        assert_eq!(
            host_gw.desk.refresh_count.load(Ordering::SeqCst),
            1,
            "overlapping host + peer refreshes must coalesce into one execution"
        );

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Flooding the per-peer live trade queue (>4096 trades) drops ONLY live
    /// trades and never discards reliable control events (`Rolled` / `Stopped`).
    #[cfg(unix)]
    #[test]
    fn trade_flood_overflow_preserves_control_events() {
        let (dir, dir_path) = temp_share_dir("flood");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());

        let (host, _) = faked_with_share(&host_gw, "flood-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "flood-user", Some(dir));

        let (host_tx, host_rx) = std::sync::mpsc::channel();
        let _hw = host.data().watch("ES", "CME", move |live| host_tx.send(live).unwrap());
        assert_eq!(next(&host_rx), Live::Watching { contract: "ESZ6".into() });

        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let _pw = peer.data().watch("ES", "CME", move |live| peer_tx.send(live).unwrap());
        assert_eq!(next(&peer_rx), Live::Watching { contract: "ESZ6".into() });

        // Burst 5000 trades (> LIVE_QUEUE_CAP = 4096), immediately followed by a
        // reliable control event (`ForcedOut` -> `Stopped`).
        for i in 0..5000 {
            push_last_trade(&host, "ESZ6", "CME", 5000.0 + (i as f64) * 0.25, 1, 1_700_000_000 + i);
        }
        host.inner.commands.send(Command::ForcedOut).unwrap();

        let evicted = Error::Refused(EVICTED.into());
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut saw_evicted = false;
        while Instant::now() < deadline {
            match peer_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Live::Lost(err)) if err == evicted => {
                    saw_evicted = true;
                    break;
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        assert!(saw_evicted, "control event `Stopped(EVICTED)` must survive trade queue overflow");

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Quitting while a sign-in is still in flight drains the in-flight open
    /// and releases the lock cleanly so a peer can elect itself immediately.
    #[cfg(unix)]
    #[test]
    fn quit_mid_sign_in_releases_lock_cleanly() {
        let (dir, dir_path) = temp_share_dir("quit-mid-open");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());

        let gate = Arc::new(Mutex::new(()));
        let hold = gate.lock().unwrap();
        let gate_c = gate.clone();
        let source: Source = Arc::new(move || {
            let _g = gate_c.lock().unwrap();
            Ok(Login::Given(crate::Credentials {
                user: "mid-quit-user".into(),
                password: "secret".into(),
                system: crate::TEST_SYSTEM.into(),
                url: crate::TEST_URL.into(),
            }))
        });
        let host = Connection::start(APP, "mid-quit", source, Dial::Fake(host_gw.clone()), Some(dir.clone())).unwrap();
        let _ = host.data(); // triggers async open(), currently blocked on `gate`
        std::thread::sleep(Duration::from_millis(50));

        // Release gate right as quit() begins so open() races with stop().
        let quitter = std::thread::spawn(move || host.quit());
        std::thread::sleep(Duration::from_millis(30));
        drop(hold);
        quitter.join().unwrap();

        // Another connection can immediately become host with no stale lock.
        let (peer, _) = faked_with_share(&peer_gw, "mid-quit-user", Some(dir));
        let (tx, rx) = std::sync::mpsc::channel();
        let _w = peer.data().watch("ES", "CME", move |live| tx.send(live).unwrap());
        assert_eq!(next(&rx), Live::Watching { contract: "ESZ6".into() });
        assert_eq!(peer_gw.dialled(), ["data"]);

        peer.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// A failed relist (`RenewTrading`) on an already-attached peer must NOT
    /// remove that peer from `peers`: the peer receives `Pulse::Lost`, stays
    /// attached, and receives `Pulse::Back` + updated accounts once the host
    /// recovers.
    #[cfg(unix)]
    #[test]
    fn failed_peer_relist_keeps_peer_attached_and_recovers() {
        let (dir, dir_path) = temp_share_dir("failed-relist");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];

        let (host, _) = faked_with_share(&host_gw, "relist-fail-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "relist-fail-user", Some(dir));

        let _host_t = host.trading(|_| {}).expect("host trading");
        let (pulse_tx, pulse_rx) = std::sync::mpsc::channel();
        let peer_t = peer.trading(move |p| pulse_tx.send(p).unwrap()).expect("peer trading");
        assert_eq!(numbers(&peer_t), ["ACCT-1"]);

        // Make the next trading sign-in fail transiently, then trigger peer relist.
        *host_gw.fail_trading.lock().unwrap() = Some(Error::Connection("transient relist error".into()));
        let err = peer_t.relist().expect_err("relist should report transient failure");
        assert!(matches!(err, Error::Connection(_)));
        assert!(matches!(next(&pulse_rx), Pulse::Lost(Error::Connection(_))));

        // Clear the transient failure: host reconnects on backoff and peer
        // (still attached!) receives `Pulse::Back` and the newly opened account!
        host_gw.accounts.lock().unwrap().push(fake_account("ACCT-2"));
        *host_gw.fail_trading.lock().unwrap() = None;
        assert_eq!(next(&pulse_rx), Pulse::Back, "peer stayed attached after failed relist and got Pulse::Back");
        eventually(|| numbers(&peer_t) == ["ACCT-1", "ACCT-2"]);
        assert!(peer_gw.dialled().is_empty());

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// If `source` changes to a different `(system, user)` before an automatic
    /// reconnect, the host MUST NOT dial user B while holding user A's lock and
    /// serving user A's peers; instead it resets both halves and releases A's lock.
    #[cfg(unix)]
    #[test]
    fn identity_change_during_reconnect_never_dials_under_old_host_lock() {
        let (dir, dir_path) = temp_share_dir("id-reconnect");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("USER-A")];

        let current_user = Arc::new(Mutex::new("reconnect-user-a".to_string()));
        let u_clone = current_user.clone();
        let source: Source = Arc::new(move || {
            let user = u_clone.lock().unwrap().clone();
            Ok(Login::Given(crate::Credentials {
                user,
                password: "secret".into(),
                system: crate::TEST_SYSTEM.into(),
                url: crate::TEST_URL.into(),
            }))
        });
        let host = Connection::start(APP, "id-recon", source, Dial::Fake(host_gw.clone()), Some(dir.clone())).unwrap();
        let (peer, _) = faked_with_share(&peer_gw, "reconnect-user-a", Some(dir));

        let host_t = host.trading(|_| {}).expect("user-a trading");
        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let _peer_t = peer.trading(move |p| peer_tx.send(p).unwrap()).expect("peer on user-a");
        assert_eq!(host_gw.dialled(), ["trading"]);

        // Switch saved login to user-b, then simulate a network drop on host.
        *current_user.lock().unwrap() = "reconnect-user-b".into();
        *host_gw.accounts.lock().unwrap() = vec![fake_account("USER-B")];
        host_gw.cut();

        // Wait past BACKOFF_FLOOR: host must detect mismatch in `open()`, NOT
        // dial user-b under user-a's lock, and invalidate stale user-a handles.
        eventually(|| host_t.trouble() == Some(Error::Closed));
        assert_eq!(host_gw.dialled(), ["trading"], "must not dial user-b under user-a's host lock");
        // Peer loses connection to old host (and can now promote on user-a's released lock).
        assert!(matches!(next(&peer_rx), Pulse::Lost(Error::Connection(_))));

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Closing and immediately reopening a half while its sign-in is still in
    /// flight (with the other half keeping the connection alive) must wait for
    /// the superseded round to finish and never dial twice concurrently or
    /// adopt the superseded round.
    #[cfg(unix)]
    #[test]
    fn close_and_reopen_during_in_flight_sign_in_never_overlaps() {
        let (dir, dir_path) = temp_share_dir("reopen-mid-open");
        let gw = Arc::new(Gateway::default());
        *gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];
        let dial_gate = Arc::new(Mutex::new(()));
        *gw.data_dial_gate.lock().unwrap() = Some(dial_gate.clone());

        let (conn, _) = faked_with_share(&gw, "reopen-mid-user", Some(dir));
        let _trading = conn.trading(|_| {}).expect("trading up");

        // Block round 1 INSIDE `Gateway::dial` (holding `data_open_lock`), then
        // call `close_data()` on another thread while round 1 is mid-dial!
        let hold = dial_gate.lock().unwrap();
        let first_data = conn.data();
        std::thread::sleep(Duration::from_millis(60));

        let conn_c = conn.clone();
        let closer = std::thread::spawn(move || conn_c.close_data());
        std::thread::sleep(Duration::from_millis(60));
        // Clear gate so round 2 won't block, then release round 1 from dial.
        *gw.data_dial_gate.lock().unwrap() = None;
        drop(hold);
        closer.join().unwrap();

        // Round 1 finished dialling, saw its epoch was superseded, closed its
        // own plants BEFORE releasing `data_open_lock`, and only then did
        // `close_data()` return. Now round 2 opens cleanly without overlap!
        assert_eq!(first_data.sign_in(), Err(Error::Closed));
        let second_data = conn.data();
        let (tx, rx) = std::sync::mpsc::channel();
        let _watch = second_data.watch("ES", "CME", move |live| tx.send(live).unwrap());
        assert_eq!(next(&rx), Live::Watching { contract: "ESZ6".into() });
        assert_eq!(gw.dialled(), ["trading", "data", "data"]);

        conn.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Signing in the data half right after opening the trading half (the
    /// Preferences / `Desk::sign_in` sequence: trading opens, `close_data`
    /// resets only the data half, then data signs in) must reuse the existing
    /// connection without closing trading, dropping attached peers, or signing
    /// in to trading a second time.
    #[cfg(unix)]
    #[test]
    fn closing_data_during_sign_in_keeps_trading_and_shared_peer_alive() {
        let (dir, dir_path) = temp_share_dir("data-signin-keeps-trading");
        let host_gw = Arc::new(Gateway::default());
        let peer_gw = Arc::new(Gateway::default());
        *host_gw.accounts.lock().unwrap() = vec![fake_account("ACCT-1")];

        let (host, _) = faked_with_share(&host_gw, "reuse-signin-user", Some(dir.clone()));
        let (peer, _) = faked_with_share(&peer_gw, "reuse-signin-user", Some(dir));

        let host_t = host.trading(|_| {}).expect("host trading opens");
        let (pulse_tx, pulse_rx) = std::sync::mpsc::channel();
        let peer_t = peer.trading(move |p| pulse_tx.send(p).unwrap()).expect("peer attaches");
        assert_eq!(numbers(&host_t), ["ACCT-1"]);
        assert_eq!(numbers(&peer_t), ["ACCT-1"]);

        // Mirror `session::sign_in` followed by `session::connect`:
        // `close_data` is a no-op on the trading half and host socket, then
        // `data().sign_in()` opens only the data half on the same connection.
        host.close_data();
        let host_d = host.data();
        host_d.sign_in().expect("data signs in on existing connection");

        assert_eq!(host_t.trouble(), None, "trading half must stay live");
        assert_eq!(peer_t.trouble(), None, "attached peer must stay live");
        assert!(pulse_rx.try_recv().is_err(), "peer must not receive a disconnect pulse");
        assert_eq!(host_gw.dialled(), ["trading", "data"], "trading must not sign in twice");
        assert!(peer_gw.dialled().is_empty(), "peer must never dial Rithmic directly");

        peer.quit();
        host.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }

    /// Two distinct login entries in the same process that resolve to the same
    /// `(system, user)` must reuse one underlying Rithmic connection over the
    /// shared socket rather than signing in a second time and evicting the first.
    #[cfg(unix)]
    #[test]
    fn two_login_ids_with_same_identity_in_one_process_share_one_connection() {
        let (dir, dir_path) = temp_share_dir("same-proc-two-ids");
        let gw_a = Arc::new(Gateway::default());
        let gw_b = Arc::new(Gateway::default());
        *gw_a.accounts.lock().unwrap() = vec![fake_account("ACCT-SHARED")];

        let make_source = |user: &str| -> Source {
            let user = user.to_string();
            Arc::new(move || {
                Ok(Login::Given(crate::Credentials {
                    user: user.clone(),
                    password: "secret".into(),
                    system: crate::TEST_SYSTEM.into(),
                    url: crate::TEST_URL.into(),
                }))
            })
        };
        let conn_a = Connection::start(
            APP,
            "login-a",
            make_source("same-proc-user"),
            Dial::Fake(gw_a.clone()),
            Some(dir.clone()),
        )
        .unwrap();
        let conn_b = Connection::start(
            APP,
            "login-b",
            make_source("same-proc-user"),
            Dial::Fake(gw_b.clone()),
            Some(dir),
        )
        .unwrap();

        let t_a = conn_a.trading(|_| {}).expect("login-a trading");
        let t_b = conn_b.trading(|_| {}).expect("login-b trading attaches as peer");
        assert_eq!(numbers(&t_a), ["ACCT-SHARED"]);
        assert_eq!(numbers(&t_b), ["ACCT-SHARED"]);

        let (tx_b, rx_b) = std::sync::mpsc::channel();
        let _watch_b = conn_b.data().watch("ES", "CME", move |live| tx_b.send(live).unwrap());
        assert_eq!(next(&rx_b), Live::Watching { contract: "ESZ6".into() });

        assert_eq!(gw_a.dialled(), ["trading", "data"]);
        assert!(gw_b.dialled().is_empty(), "second login id in same process must not dial Rithmic");

        // Closing login-a's local halves keeps login-b alive via host lease retention.
        conn_a.close_trading();
        conn_a.close_data();
        assert_eq!(t_b.trouble(), None);
        assert_eq!(numbers(&t_b), ["ACCT-SHARED"]);

        conn_b.quit();
        conn_a.quit();
        let _ = std::fs::remove_dir_all(&dir_path);
    }
}
