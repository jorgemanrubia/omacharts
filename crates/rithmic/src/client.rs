//! The data half of a login's connection: the ticker plant for live prices
//! and reference data, and the history plant for bars.
//!
//! A [`Client`] is a handle on it, lent by [`Connection::data`]. Its calls
//! block the caller, never the connection: each is a request handed to the
//! runtime and waited for, with a deadline. The plants themselves belong to
//! the connection's supervisor, which signs in, notices a drop, reconnects
//! and subscribes again to whatever is still watched.
//!
//! [`Connection::data`]: crate::Connection::data

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rithmic_rs::rti::messages::RithmicMessage;
use rithmic_rs::rti::request_search_symbols::{InstrumentType, Pattern};
use rithmic_rs::rti::{FrontMonthContractUpdate, LastTrade, OrderPriceLimits, ResponseReferenceData};
use rithmic_rs::{
    ConnectStrategy, RithmicConfig, RithmicEnv, RithmicError, RithmicHistoryPlant,
    RithmicHistoryPlantHandle, RithmicResponse, RithmicTickerPlant, RithmicTickerPlantHandle,
    TickBarReplayRequest, TimeBarType, VolumeProfileMinuteBarsRequest,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::connection::{Command, Inner, Owner, Phase};
use crate::share::{PeerDataNotice, RemoteData, RemoteDataEvent};
use crate::{Bar, Error, LadderMinute, Live, Period, Side, Trade, App, Credentials};

/// How long a call waits for the data half to be signed in before it gives
/// up and says why it is not.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long one ordinary request may take.
pub(crate) const REQUEST: Duration = Duration::from_secs(15);

/// How long a replay of bars may take. The history plant answers a large
/// window in pieces, and the whole of it can take a while; past this it is
/// not coming.
const REPLAY: Duration = Duration::from_secs(120);

/// How long a front month is believed before it is asked for again. A roll
/// happens once a quarter; asking once an hour costs nothing.
const FRONT_FRESH: Duration = Duration::from_secs(3_600);

/// When Rithmic will not say which contract is the front month and nobody
/// above has said how to choose, the nearest to expire is, until this many
/// days before it expires. Traders roll the quarterly index contracts about
/// eight days early.
const ROLL_DAYS: i64 = 8;

pub(crate) type Sink = Arc<dyn Fn(Live) + Send + Sync>;

/// When a contract expires: its year, month and day.
pub type Expiry = (i32, u32, u32);

/// The plants' handles, for requests from any thread. A handle's methods
/// take `&self`, so one is shared rather than one made per call.
pub(crate) struct Handles {
    ticker: RithmicTickerPlantHandle,
    history: RithmicHistoryPlantHandle,
}

/// Where the data half's RPCs execute: directly on Rithmic's plants, over the
/// local sharing socket, or on a test's fake plant.
#[derive(Clone)]
pub(crate) enum DataBackend {
    Rithmic(Arc<Handles>),
    #[cfg(unix)]
    Remote(Arc<RemoteData>),
    #[cfg(test)]
    Fake(tests::Fake),
}

/// Where the data half stands, under the generation it is open as.
pub(crate) type Told = (u64, State);

#[derive(Clone)]
pub(crate) enum State {
    /// Signing in for the first time.
    Connecting,
    /// Signed in.
    Up(DataBackend),
    /// Lost, and reconnecting by itself.
    Down(Error),
    /// Will not try again by itself: refused, nothing to sign in with, or
    /// signed out.
    Stopped(Error),
}

/// Front months already asked for, by root and exchange.
#[derive(Default)]
pub(crate) struct Fronts(Mutex<HashMap<(String, String), (String, Instant)>>);

impl Fronts {
    pub(crate) fn get(&self, root: &str, exchange: &str) -> Option<String> {
        let fronts = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (contract, at) = fronts.get(&(root.to_string(), exchange.to_string()))?;
        (at.elapsed() < FRONT_FRESH).then(|| contract.clone())
    }

    /// Remembered here, and in [`FOUND`] for the trading half; and said to
    /// whoever listens, when it is news.
    pub(crate) fn put(&self, root: &str, exchange: &str, contract: &str) {
        let key = (root.to_string(), exchange.to_string());
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (contract.to_string(), Instant::now()));
        found(root, exchange, contract);
    }

    /// The roots asked about on `exchange` and still remembered.
    fn roots(&self, exchange: &str) -> Vec<String> {
        let fronts = self.0.lock().unwrap_or_else(|e| e.into_inner());
        fronts.keys().filter(|(_, on)| on == exchange).map(|(root, _)| root.clone()).collect()
    }

    pub(crate) fn forget(&self, root: &str, exchange: &str) {
        let key = (root.to_string(), exchange.to_string());
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        if let Some(found) = FOUND.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            found.remove(&key);
        }
    }

    fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// Every front month found in this process, by root and exchange, and when:
/// kept when the data half that asked closes or drops, because an order on
/// a chart fed from elsewhere goes to it all the same.
static FOUND: Mutex<Option<Found>> = Mutex::new(None);
type Found = HashMap<(String, String), (String, Instant)>;

/// The front month last found for `root` on `exchange` by any connection,
/// and whether it is fresh enough not to ask again.
pub(crate) fn found_front_month(root: &str, exchange: &str) -> Option<(String, bool)> {
    let found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let (contract, at) = found.as_ref()?.get(&(root.to_string(), exchange.to_string()))?;
    Some((contract.clone(), at.elapsed() < FRONT_FRESH))
}

/// `contract` is `root`'s front month on `exchange`, found just now: asked,
/// chosen from a listing, or pushed by Rithmic. Kept in [`FOUND`], fresh,
/// and told to every [`on_front_month`] listener when it was not already
/// what was known.
fn found(root: &str, exchange: &str, contract: &str) {
    let news = {
        let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
        let key = (root.to_string(), exchange.to_string());
        let was = found.get_or_insert_with(HashMap::new).insert(key, (contract.to_string(), Instant::now()));
        was.is_none_or(|(known, _)| known != contract)
    };
    if !news {
        return;
    }
    let listeners = FRONT_MONTH_LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for listener in listeners {
        listener(root, exchange, contract);
    }
}

type FrontMonthListener = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;
static FRONT_MONTH_LISTENERS: Mutex<Vec<FrontMonthListener>> = Mutex::new(Vec::new());

/// Call `listener` with a root, its exchange and the contract that is its
/// front month, whenever that becomes known or changes in this process:
/// asked of Rithmic, chosen from its listing, or pushed by it on a roll.
/// On whichever thread finds it. Every listener is kept and told.
pub fn on_front_month(listener: impl Fn(&str, &str, &str) + Send + Sync + 'static) {
    FRONT_MONTH_LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::new(listener));
}

type Chooser = Arc<dyn Fn(&str, &str, &[(String, Expiry)]) -> Option<String> + Send + Sync>;
static CHOOSER: Mutex<Option<Chooser>> = Mutex::new(None);

/// When Rithmic will not say which contract is a root's front month, hand
/// its listing of the root's contracts, each with its expiry, to `chooser`,
/// and take the contract it names. Rithmic Test says "no data" for every
/// root. A chooser that returns `None` leaves the choice to this crate: the
/// nearest to expire, until eight days before it does. One chooser per
/// process; a second replaces the first.
pub fn choose_front_month_with(
    chooser: impl Fn(&str, &str, &[(String, Expiry)]) -> Option<String> + Send + Sync + 'static,
) {
    *CHOOSER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(chooser));
}

/// The front month among `listed`, by the chooser installed above, or
/// failing that the nearest to expire.
fn chosen(root: &str, exchange: &str, listed: &[(String, Expiry)]) -> Result<String, Error> {
    let chooser = CHOOSER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    chooser
        .and_then(|choose| choose(root, exchange, listed))
        .or_else(|| nearest(listed, now_seconds()))
        .ok_or_else(|| Error::NotFound(format!("contract of {root} on {exchange} trading now")))
}

/// The exchange's price limits for the day on a contract: the lowest and
/// highest price it takes an order at, as the data half last heard them
/// for a contract it watches. Kept when the data half closes, as the day's
/// limits do not change with it.
pub fn price_limits(contract: &str, exchange: &str) -> (Option<f64>, Option<f64>) {
    let limits = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    limits.as_ref().and_then(|limits| limits.get(&(contract.to_string(), exchange.to_string())).copied()).unwrap_or_default()
}

static LIMITS: Mutex<Option<Limits>> = Mutex::new(None);
type Limits = HashMap<(String, String), (Option<f64>, Option<f64>)>;

/// Price limits pushed for a contract: what is present replaces what was,
/// what is cleared is no longer known. Returns `(contract, exchange, low, high)`
/// when updated so a host can forward them to attached peers.
pub(crate) fn heard_limits(heard: &OrderPriceLimits) -> Option<(String, String, Option<f64>, Option<f64>)> {
    let (Some(symbol), Some(exchange)) = (heard.symbol.clone(), heard.exchange.clone()) else {
        return None;
    };
    const HIGH: u32 = 1;
    const LOW: u32 = 2;
    let present = heard.presence_bits.unwrap_or(0);
    let cleared = heard.clear_bits.unwrap_or(0);
    let mut limits = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    let (low, high) = limits.get_or_insert_with(HashMap::new).entry((symbol.clone(), exchange.clone())).or_default();
    let pick = |bit: u32, now: Option<f64>, was: &mut Option<f64>| {
        if cleared & bit != 0 {
            *was = None;
        } else if (present & bit != 0 || present == 0) && now.is_some_and(|price| price > 0.0) {
            *was = now;
        }
    };
    pick(HIGH, heard.high_price_limit, high);
    pick(LOW, heard.low_price_limit, low);
    Some((symbol, exchange, *low, *high))
}

/// Apply price limits forwarded from a sharing host.
pub(crate) fn heard_limits_values(contract: &str, exchange: &str, low: Option<f64>, high: Option<f64>) {
    let mut limits = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    limits
        .get_or_insert_with(HashMap::new)
        .insert((contract.to_string(), exchange.to_string()), (low, high));
}

/// What Rithmic says a contract is: the step its price moves in, what a
/// point of it is worth, and in which currency.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub tick: Option<f64>,
    pub point: Option<f64>,
    pub currency: Option<String>,
}

impl Reference {
    fn of(data: &ResponseReferenceData) -> Reference {
        let positive = |value: Option<f64>| value.filter(|value| value.is_finite() && *value > 0.0);
        Reference {
            tick: positive(data.min_qprice_change),
            point: positive(data.single_point_value),
            currency: data.currency.clone().filter(|currency| !currency.is_empty()),
        }
    }
}

type ReferenceListener = Arc<dyn Fn(&str, &str, &Reference) + Send + Sync>;
static REFERENCES: Mutex<Option<HashMap<(String, String), Reference>>> = Mutex::new(None);
static REFERENCE_LISTENER: Mutex<Option<ReferenceListener>> = Mutex::new(None);

/// Call `listener` with a contract, its exchange and what Rithmic says it
/// is, the first time the data half hears it. One listener per process.
pub fn on_reference(listener: impl Fn(&str, &str, &Reference) + Send + Sync + 'static) {
    *REFERENCE_LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(listener));
}

/// Has the contract's reference data been heard in this process? It is
/// asked once: a contract's specification does not change.
fn referenced(contract: &str, exchange: &str) -> bool {
    let all = REFERENCES.lock().unwrap_or_else(|e| e.into_inner());
    all.as_ref().is_some_and(|all| all.contains_key(&(contract.to_string(), exchange.to_string())))
}

pub(crate) fn reference_cached(contract: &str, exchange: &str) -> Option<Reference> {
    let all = REFERENCES.lock().unwrap_or_else(|e| e.into_inner());
    all.as_ref()?.get(&(contract.to_string(), exchange.to_string())).cloned()
}

pub(crate) fn heard_reference(contract: &str, exchange: &str, reference: Reference) {
    REFERENCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert((contract.to_string(), exchange.to_string()), reference.clone());
    let listener = REFERENCE_LISTENER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(listener) = listener {
        listener(contract, exchange, &reference);
    }
}

/// The exchanges the login `login` has level 1 market data for, once its
/// data half has asked: `None` before its first sign-in, and after its data
/// half is closed. Each login is entitled apart: two logins in one process
/// are two sets.
pub fn entitled_exchanges(login: &str) -> Option<Vec<String>> {
    ENTITLED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(login).cloned()
}

/// Call `listener` whenever any login's [`entitled_exchanges`] changes, on
/// the connection's thread. One listener per process; a second replaces the
/// first.
pub fn on_entitlements(listener: impl Fn() + Send + Sync + 'static) {
    *LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(listener));
}

static ENTITLED: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);
type Listener = Arc<dyn Fn() + Send + Sync>;
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

/// Forget what `login` was entitled to, or every login's with `None`.
pub(crate) fn forget_entitlements(login: Option<&str>) {
    let mut held = ENTITLED.lock().unwrap_or_else(|e| e.into_inner());
    match (login, held.as_mut()) {
        (Some(login), Some(all)) => {
            all.remove(login);
        }
        (None, _) => *held = None,
        (Some(_), None) => {}
    }
}

pub(crate) fn entitle(login: &str, exchanges: Vec<String>) {
    let changed = {
        let mut held = ENTITLED.lock().unwrap_or_else(|e| e.into_inner());
        let all = held.get_or_insert_with(HashMap::new);
        let changed = all.get(login) != Some(&exchanges);
        all.insert(login.to_string(), exchanges);
        changed
    };
    let listener = LISTENER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if changed && let Some(listener) = listener {
        listener();
    }
}

/// The exchanges a permissions reply grants level 1 market data on, sorted.
fn exchanges_of(responses: &[RithmicResponse]) -> Vec<String> {
    let mut exchanges: Vec<String> = responses
        .iter()
        .filter_map(|response| match &response.message {
            RithmicMessage::ResponseListExchangePermissions(found) => {
                let level_1 = found.level_1_market_data.as_deref()?;
                granted(level_1).then(|| found.exchange.clone()).flatten()
            }
            _ => None,
        })
        .collect();
    exchanges.sort();
    exchanges.dedup();
    exchanges
}

/// Does an entitlement status say yes? Rithmic spells it as a word.
fn granted(status: &str) -> bool {
    let status = status.trim().to_ascii_lowercase();
    matches!(status.as_str(), "enabled" | "enable" | "true" | "yes" | "1" | "granted" | "allowed")
}

/// A login's market data. Cheap to clone; every clone is the same data
/// half, until it is closed: a client from before a close stays closed.
#[derive(Clone)]
pub struct Client {
    pub(crate) inner: Arc<Inner>,
    pub(crate) generation: u64,
}

impl Client {
    pub(crate) fn of(inner: Arc<Inner>, generation: u64) -> Client {
        Client { inner, generation }
    }

    fn open(&self) -> bool {
        self.inner.data_open(self.generation)
    }

    /// Wait for the data half to be signed in, or say why it is not.
    fn up(&self) -> Result<DataBackend, Error> {
        if !self.open() {
            return Err(Error::Closed);
        }
        let generation = self.generation;
        let inner = self.inner.clone();
        let mut states = self.inner.data.clone();
        let state = self.inner.handle.block_on(async move {
            let settled = tokio::time::timeout(
                PATIENCE,
                states.wait_for(|(told, state)| {
                    !inner.data_open(generation)
                        || (*told == generation && matches!(state, State::Up(_) | State::Stopped(_)))
                }),
            )
            .await
            .map(|waited| waited.map(|told| told.1.clone()));
            match settled {
                Ok(Ok(state)) => Ok(state),
                Ok(Err(_)) => Err(Error::Closed),
                Err(_) => Ok(match &*states.borrow() {
                    (told, state) if *told == generation => state.clone(),
                    _ => State::Connecting,
                }),
            }
        })?;
        // Closed while this waited.
        if !self.open() {
            return Err(Error::Closed);
        }
        match state {
            State::Up(backend) => Ok(backend),
            State::Stopped(error) | State::Down(error) => Err(error),
            State::Connecting => Err(Error::Timeout),
        }
    }

    /// Sign in now, if the data half is not already, and wait for it.
    pub fn sign_in(&self) -> Result<(), Error> {
        self.up().map(|_| ())
    }

    /// The contract trading now for a futures root, such as `ESZ6` for `ES`
    /// on `CME`. Asked once and remembered for an hour, or until
    /// [`Client::forget_front_month`].
    pub fn front_month(&self, root: &str, exchange: &str) -> Result<String, Error> {
        if let Some(contract) = self.inner.fronts.get(root, exchange) {
            return Ok(contract);
        }
        let backend = self.up()?;
        let contract = self.inner.handle.block_on(backend_front_month(&backend, root, exchange))?;
        self.inner.fronts.put(root, exchange, &contract);
        Ok(contract)
    }

    /// Ask again next time: a request for the remembered contract failed,
    /// which is what a roll looks like from here.
    pub fn forget_front_month(&self, root: &str, exchange: &str) {
        self.inner.fronts.forget(root, exchange);
        #[cfg(unix)]
        if let State::Up(DataBackend::Remote(remote)) = &self.inner.data.borrow().1 {
            remote.forget_front_month(root, exchange);
        }
    }

    /// The contracts listed for a futures root on `exchange`, each with the
    /// day it expires, in no particular order: what a chooser installed with
    /// [`choose_front_month_with`] is handed.
    pub fn listed(&self, root: &str, exchange: &str) -> Result<Vec<(String, Expiry)>, Error> {
        let backend = self.up()?;
        self.inner.handle.block_on(backend_listed(&backend, root, exchange))
    }

    /// Bars of `contract` from `from` to `to`, in unix seconds, oldest first.
    ///
    /// The whole window in one request however long it is: the history
    /// plant caps a reply at 10,000 bars unless asked not to, and this asks.
    /// Daily bars are asked for by date, which is how the plant takes them.
    /// Seconds are `i32` on the wire, so a time past 2038 is clamped.
    pub fn bars(&self, contract: &str, exchange: &str, period: Period, from: i64, to: i64) -> Result<Vec<Bar>, Error> {
        let backend = self.up()?;
        self.inner.handle.block_on(backend_bars(&backend, contract, exchange, period, from, to))
    }

    /// Minute ladders of `contract` for minutes opening in `from..to`, unix
    /// seconds, oldest first: the history plant's volume-profile minute
    /// bars, bid and ask volume and trade counts at each price.
    ///
    /// One request, however long the window: the plant continues a reply it
    /// cut short by itself. Rithmic keeps a data quota, so a caller asks for
    /// a span once and keeps it.
    pub fn ladders(&self, contract: &str, exchange: &str, from: i64, to: i64) -> Result<Vec<LadderMinute>, Error> {
        let backend = self.up()?;
        self.inner.handle.block_on(backend_ladders(&backend, contract, exchange, from, to))
    }

    /// Every trade of `contract` in `from..to`, unix seconds, oldest first:
    /// the history plant's tick bars of one trade each.
    ///
    /// Asked a piece at a time, [`TRADES_PIECE`] long, oldest first, each
    /// held to the time a bar replay is: a whole day of ES is hundreds of
    /// thousands of trades, which the plant streams in four-second bursts,
    /// and asked in one request it ran past that time and came back as
    /// nothing at all. A piece that still runs past it is asked again as two
    /// halves, down to a minute. Within a piece, a replay that stops short —
    /// some servers end one at half a million trades — is asked again from
    /// the last second it reached, that second's trades read afresh so none
    /// is counted twice or lost.
    pub fn trades(&self, contract: &str, exchange: &str, from: i64, to: i64) -> Result<Vec<Trade>, Error> {
        let backend = self.up()?;
        self.inner.handle.block_on(backend_trades(&backend, contract, exchange, from, to))
    }

    /// Cut the connection the way a dropped network does, from underneath:
    /// every plant of the login is aborted, and the supervisor finds out as
    /// it would about a real drop, reports it and reconnects. For proving
    /// that a chart survives one; nothing in the app calls it.
    #[doc(hidden)]
    pub fn sever(&self) {
        let _ = self.inner.commands.send(Command::Sever);
    }

    /// Watch `root`'s front month on `exchange`: every trade on it is handed
    /// to `sink`, on the connection's thread, until the [`Watch`] is dropped.
    ///
    /// Returns at once. The first thing `sink` hears is [`Live::Watching`]
    /// once the contract is subscribed, or [`Live::Lost`] saying why it could
    /// not be. A watch outlives a dropped connection: it hears `Lost`, and
    /// `Watching` again once the data half is back. And it outlives a roll:
    /// when Rithmic says the front month is now another contract, the watch
    /// moves to it and hears `Watching` with the new one.
    pub fn watch(&self, root: &str, exchange: &str, sink: impl Fn(Live) + Send + Sync + 'static) -> Watch {
        self.watch_subject(Subject::Front { root: root.to_string() }, exchange, Arc::new(sink))
    }

    /// Watch `contract` itself on `exchange`, whether or not it is anything's
    /// front month: nothing is asked, and a roll leaves it where it is. As
    /// [`Client::watch`] otherwise, `Watching` first.
    pub fn watch_contract(&self, contract: &str, exchange: &str, sink: impl Fn(Live) + Send + Sync + 'static) -> Watch {
        self.watch_subject(Subject::Contract { contract: contract.to_string() }, exchange, Arc::new(sink))
    }

    fn watch_subject(&self, subject: Subject, exchange: &str, sink: Sink) -> Watch {
        let id = self.inner.next_watch.fetch_add(1, Ordering::Relaxed);
        if !self.open() {
            sink(Live::Lost(Error::Closed));
        } else {
            let _ = self.inner.commands.send(Command::Watch {
                generation: self.generation,
                id,
                subject,
                exchange: exchange.to_string(),
                sink,
            });
        }
        Watch { id, commands: self.inner.commands.clone() }
    }
}

/// Wait for the host's data half to be up (used by the sharing server, which
/// does not hold a local generation).
#[cfg(unix)]
async fn host_up(inner: &Inner) -> Result<DataBackend, Error> {
    let mut states = inner.data.clone();
    let settled = tokio::time::timeout(
        PATIENCE,
        states.wait_for(|(_, state)| matches!(state, State::Up(_) | State::Stopped(_))),
    )
    .await
    .map(|waited| waited.map(|told| told.1.clone()));
    let state = match settled {
        Ok(Ok(state)) => state,
        Ok(Err(_)) => return Err(Error::Closed),
        Err(_) => states.borrow().1.clone(),
    };
    match state {
        State::Up(backend) => Ok(backend),
        State::Stopped(error) | State::Down(error) => Err(error),
        State::Connecting => Err(Error::Timeout),
    }
}

async fn backend_front_month(backend: &DataBackend, root: &str, exchange: &str) -> Result<String, Error> {
    match backend {
        DataBackend::Rithmic(handles) => front_month(&handles.ticker, root, exchange).await,
        #[cfg(unix)]
        DataBackend::Remote(remote) => remote.front_month(root, exchange).await,
        #[cfg(test)]
        DataBackend::Fake(fake) => fake.front_month(root.to_string(), exchange.to_string()).await,
    }
}

async fn backend_listed(backend: &DataBackend, root: &str, exchange: &str) -> Result<Vec<(String, Expiry)>, Error> {
    match backend {
        DataBackend::Rithmic(handles) => listed(&handles.ticker, root, exchange).await,
        #[cfg(unix)]
        DataBackend::Remote(remote) => remote.listed(root, exchange).await,
        #[cfg(test)]
        DataBackend::Fake(fake) => Ok(fake.listed_for(root)),
    }
}

async fn backend_bars(
    backend: &DataBackend,
    contract: &str,
    exchange: &str,
    period: Period,
    from: i64,
    to: i64,
) -> Result<Vec<Bar>, Error> {
    match backend {
        DataBackend::Rithmic(handles) => {
            let (kind, count, start, end) = match period {
                Period::Minutes(count) => (TimeBarType::MinuteBar, count, wire_seconds(from), wire_seconds(to)),
                Period::Days(count) => (TimeBarType::DailyBar, count, date_number(from), date_number(to)),
            };
            let count = i32::try_from(count.max(1)).unwrap_or(1);
            let replay = handles.history.load_time_bars_all(
                contract.to_string(),
                exchange.to_string(),
                kind,
                count,
                start,
                end,
            );
            let responses = match tokio::time::timeout(REPLAY, replay).await {
                Ok(result) => result.map_err(error_of),
                Err(_) => Err(Error::Timeout),
            }?;
            bars_of(&responses, period)
        }
        #[cfg(unix)]
        DataBackend::Remote(remote) => remote.bars(contract, exchange, period, from, to).await,
        #[cfg(test)]
        DataBackend::Fake(fake) => Ok(fake.bars_for(contract, period, from, to)),
    }
}

async fn backend_ladders(
    backend: &DataBackend,
    contract: &str,
    exchange: &str,
    from: i64,
    to: i64,
) -> Result<Vec<LadderMinute>, Error> {
    match backend {
        DataBackend::Rithmic(handles) => {
            let request = VolumeProfileMinuteBarsRequest::new()
                .symbol(contract)
                .exchange(exchange)
                .bar_type_period(1)
                .start_time_sec(wire_seconds(from))
                .end_time_sec(wire_seconds(to))
                .resume_bars(true)
                .build()
                .map_err(error_of)?;
            let replay = handles.history.load_volume_profile_minute_bars(request);
            let responses = match tokio::time::timeout(REPLAY, replay).await {
                Ok(result) => result.map_err(error_of),
                Err(_) => Err(Error::Timeout),
            }?;
            let minutes = ladders_of(&responses)?;
            Ok(minutes.into_iter().filter(|m| (from..to).contains(&m.start)).collect())
        }
        #[cfg(unix)]
        DataBackend::Remote(remote) => remote.ladders(contract, exchange, from, to).await,
        #[cfg(test)]
        DataBackend::Fake(fake) => Ok(fake.ladders_for(contract, from, to)),
    }
}

async fn backend_trades(
    backend: &DataBackend,
    contract: &str,
    exchange: &str,
    from: i64,
    to: i64,
) -> Result<Vec<Trade>, Error> {
    match backend {
        DataBackend::Rithmic(handles) => {
            trades_in_async(from, to, TRADES_PIECE, |since, end| {
                let handles = handles.clone();
                let contract = contract.to_string();
                let exchange = exchange.to_string();
                async move {
                    let request = TickBarReplayRequest::new()
                        .symbol(&contract)
                        .exchange(&exchange)
                        .bar_length(1)
                        .start_time_sec(wire_seconds(since))
                        .end_time_sec(wire_seconds(end))
                        .resume_bars(true);
                    let replay = handles.history.load_tick_bar_replay(request);
                    match tokio::time::timeout(REPLAY, replay).await {
                        Ok(Ok(responses)) => trades_of(&responses),
                        Ok(Err(err)) => Err(error_of(err)),
                        Err(_) => Err(Error::Timeout),
                    }
                }
            })
            .await
        }
        #[cfg(unix)]
        DataBackend::Remote(remote) => remote.trades(contract, exchange, from, to).await,
        #[cfg(test)]
        DataBackend::Fake(fake) => Ok(fake.trades_for(contract, from, to)),
    }
}

#[cfg(unix)]
pub(crate) async fn host_front_month(inner: &Inner, root: &str, exchange: &str) -> Result<String, Error> {
    if let Some(contract) = inner.fronts.get(root, exchange) {
        return Ok(contract);
    }
    let backend = host_up(inner).await?;
    let contract = backend_front_month(&backend, root, exchange).await?;
    inner.fronts.put(root, exchange, &contract);
    Ok(contract)
}

#[cfg(unix)]
pub(crate) async fn host_listed(inner: &Inner, root: &str, exchange: &str) -> Result<Vec<(String, Expiry)>, Error> {
    let backend = host_up(inner).await?;
    backend_listed(&backend, root, exchange).await
}

#[cfg(unix)]
pub(crate) async fn host_bars(
    inner: &Inner,
    contract: &str,
    exchange: &str,
    period: Period,
    from: i64,
    to: i64,
) -> Result<Vec<Bar>, Error> {
    let backend = host_up(inner).await?;
    backend_bars(&backend, contract, exchange, period, from, to).await
}

#[cfg(unix)]
pub(crate) async fn host_ladders(
    inner: &Inner,
    contract: &str,
    exchange: &str,
    from: i64,
    to: i64,
) -> Result<Vec<LadderMinute>, Error> {
    let backend = host_up(inner).await?;
    backend_ladders(&backend, contract, exchange, from, to).await
}

#[cfg(unix)]
pub(crate) async fn host_trades_stream(
    inner: &Inner,
    contract: &str,
    exchange: &str,
    from: i64,
    to: i64,
    tx: mpsc::Sender<Result<Vec<Trade>, Error>>,
) {
    let backend = match host_up(inner).await {
        Ok(b) => b,
        Err(err) => {
            let _ = tx.send(Err(err)).await;
            return;
        }
    };
    match backend {
        DataBackend::Rithmic(handles) => {
            let mut windows: Vec<(i64, i64)> = Vec::new();
            let mut end = to;
            while end > from {
                let start = (end - TRADES_PIECE.max(TRADES_SMALLEST)).max(from);
                windows.push((start, end));
                end = start;
            }
            while let Some((start, end)) = windows.pop() {
                let mut since = start;
                let mut piece: Vec<Trade> = Vec::new();
                loop {
                    let request = TickBarReplayRequest::new()
                        .symbol(contract)
                        .exchange(exchange)
                        .bar_length(1)
                        .start_time_sec(wire_seconds(since))
                        .end_time_sec(wire_seconds(end))
                        .resume_bars(true);
                    let replay = handles.history.load_tick_bar_replay(request);
                    let fetched = match tokio::time::timeout(REPLAY, replay).await {
                        Ok(Ok(responses)) => trades_of(&responses),
                        Ok(Err(err)) => Err(error_of(err)),
                        Err(_) => Err(Error::Timeout),
                    };
                    match fetched {
                        Ok(mut more) => {
                            more.retain(|trade| (since * NANOS..end * NANOS).contains(&trade.at_nanos));
                            let next = continue_from(&mut piece, more, since, end);
                            if !piece.is_empty() && tx.send(Ok(std::mem::take(&mut piece))).await.is_err() {
                                return;
                            }
                            match next {
                                Some(next) => since = next,
                                None => break,
                            }
                        }
                        Err(Error::Timeout) if end - since > TRADES_SMALLEST => {
                            let middle = since + (end - since) / 2;
                            windows.push((middle, end));
                            windows.push((since, middle));
                            break;
                        }
                        Err(error) => {
                            let _ = tx.send(Err(error)).await;
                            return;
                        }
                    }
                }
            }
        }
        other => match backend_trades(&other, contract, exchange, from, to).await {
            Ok(trades) => {
                if !trades.is_empty() {
                    let _ = tx.send(Ok(trades)).await;
                }
            }
            Err(err) => {
                let _ = tx.send(Err(err)).await;
            }
        },
    }
}

/// A watch on a contract's trades. Dropping it unsubscribes, and never
/// blocks.
pub struct Watch {
    id: u64,
    commands: mpsc::UnboundedSender<Command>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Unwatch { id: self.id });
    }
}

/// What a watch is on: a root's front month, whichever contract that is at
/// the time, or one contract for good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Subject {
    Front { root: String },
    Contract { contract: String },
}

pub(crate) struct Watched {
    pub(crate) owner: Owner,
    pub(crate) subject: Subject,
    pub(crate) exchange: String,
    pub(crate) sink: Sink,
    /// The contract it is subscribed to, once it is.
    pub(crate) contract: Option<String>,
    /// Told of a loss it has not yet been told is over.
    pub(crate) told_lost: bool,
}

impl Watched {
    pub(crate) fn new(owner: Owner, subject: Subject, exchange: String, sink: Sink, told_lost: bool) -> Watched {
        Watched { owner, subject, exchange, sink, contract: None, told_lost }
    }

    /// Is this a watch on `root`'s front month on `exchange`?
    fn follows(&self, root: &str, exchange: &str) -> bool {
        self.exchange == exchange && matches!(&self.subject, Subject::Front { root: own } if own == root)
    }
}

/// The data plants of a signed-in data half: what the supervisor hears
/// from them, what a watch asks of them, and what is closed with them.
pub(crate) struct DataPlants {
    pub(crate) ticker_updates: broadcast::Receiver<RithmicResponse>,
    pub(crate) history_updates: broadcast::Receiver<RithmicResponse>,
    pub(crate) remote_events: Option<mpsc::UnboundedReceiver<RemoteDataEvent>>,
    pub(crate) remote_entitlements: Option<Vec<String>>,
    watcher: Watcher,
    link: DataLink,
}

enum DataLink {
    Rithmic {
        ticker: RithmicTickerPlant,
        history: RithmicHistoryPlant,
        ticker_handle: RithmicTickerPlantHandle,
        history_handle: RithmicHistoryPlantHandle,
        handles: Arc<Handles>,
        /// Who signed in, for asking what they may see.
        user: String,
    },
    #[cfg(unix)]
    Remote { remote: Arc<RemoteData> },
    /// A test's, holding its channels open. Never made outside one.
    #[cfg(test)]
    Fake {
        fake: tests::Fake,
        _hold: Vec<broadcast::Sender<RithmicResponse>>,
    },
}

impl DataPlants {
    #[cfg(test)]
    pub(crate) fn fake(
        ticker_updates: broadcast::Receiver<RithmicResponse>,
        plant: tests::Fake,
    ) -> DataPlants {
        let (history, history_updates) = broadcast::channel(16);
        DataPlants {
            ticker_updates,
            history_updates,
            remote_events: None,
            remote_entitlements: None,
            watcher: Watcher::Fake(plant.clone()),
            link: DataLink::Fake { fake: plant, _hold: vec![history] },
        }
    }

    #[cfg(unix)]
    pub(crate) fn remote(
        remote: Arc<RemoteData>,
        entitlements: Option<Vec<String>>,
        events: mpsc::UnboundedReceiver<RemoteDataEvent>,
    ) -> DataPlants {
        let (_, ticker_updates) = broadcast::channel(1);
        let (_, history_updates) = broadcast::channel(1);
        DataPlants {
            ticker_updates,
            history_updates,
            remote_events: Some(events),
            remote_entitlements: entitlements,
            watcher: Watcher::Remote(remote.clone()),
            link: DataLink::Remote { remote },
        }
    }

    pub(crate) fn is_remote(&self) -> bool {
        #[cfg(unix)]
        if matches!(self.link, DataLink::Remote { .. }) {
            return true;
        }
        false
    }

    #[cfg(unix)]
    pub(crate) fn remote_client(&self) -> Option<&Arc<RemoteData>> {
        match &self.link {
            DataLink::Remote { remote } => Some(remote),
            _ => None,
        }
    }

    pub(crate) fn backend(&self) -> DataBackend {
        match &self.link {
            DataLink::Rithmic { handles, .. } => DataBackend::Rithmic(handles.clone()),
            #[cfg(unix)]
            DataLink::Remote { remote } => DataBackend::Remote(remote.clone()),
            #[cfg(test)]
            DataLink::Fake { fake, .. } => DataBackend::Fake(fake.clone()),
        }
    }

    /// Cut the plants from underneath, as a network failure would.
    pub(crate) fn abort(&self) {
        match &self.link {
            DataLink::Rithmic { ticker_handle, history_handle, .. } => {
                ticker_handle.abort();
                history_handle.abort();
            }
            #[cfg(unix)]
            DataLink::Remote { remote } => remote.abort(),
            #[cfg(test)]
            DataLink::Fake { .. } => {}
        }
    }

    /// Sign out, or with `graceful` false only cut the plants, and wait for
    /// them to stop: dropping a plant does not stop it, and the old session
    /// would stay open next to the new one.
    pub(crate) async fn close(self, graceful: bool) {
        match self.link {
            DataLink::Rithmic { ticker, history, ticker_handle, history_handle, .. } => {
                if graceful {
                    let _ = within(Duration::from_secs(2), ticker_handle.disconnect()).await;
                    let _ = within(Duration::from_secs(2), history_handle.disconnect()).await;
                }
                ticker_handle.abort();
                history_handle.abort();
                let _ = tokio::time::timeout(Duration::from_secs(3), ticker.await_shutdown()).await;
                let _ = tokio::time::timeout(Duration::from_secs(3), history.await_shutdown()).await;
            }
            #[cfg(unix)]
            DataLink::Remote { remote } => {
                if graceful {
                    remote.detach().await;
                } else {
                    remote.abort();
                }
            }
            #[cfg(test)]
            DataLink::Fake { .. } => {}
        }
    }
}

/// The plant a watch asks: Rithmic's ticker plant, a remote host, or a test's.
#[derive(Clone)]
pub(crate) enum Watcher {
    Rithmic(Arc<Handles>),
    #[cfg(unix)]
    Remote(Arc<RemoteData>),
    #[cfg(test)]
    Fake(tests::Fake),
}

impl Plant for Watcher {
    async fn front_month(&self, root: String, exchange: String) -> Result<String, Error> {
        match self {
            Watcher::Rithmic(handles) => handles.front_month(root, exchange).await,
            #[cfg(unix)]
            Watcher::Remote(remote) => remote.front_month(&root, &exchange).await,
            #[cfg(test)]
            Watcher::Fake(fake) => fake.front_month(root, exchange).await,
        }
    }

    async fn subscribe(&self, contract: String, exchange: String) -> Result<(), Error> {
        match self {
            Watcher::Rithmic(handles) => handles.subscribe(contract, exchange).await,
            #[cfg(unix)]
            Watcher::Remote(_) => Ok(()),
            #[cfg(test)]
            Watcher::Fake(fake) => fake.subscribe(contract, exchange).await,
        }
    }

    async fn unsubscribe(&self, contract: String, exchange: String) {
        match self {
            Watcher::Rithmic(handles) => handles.unsubscribe(contract, exchange).await,
            #[cfg(unix)]
            Watcher::Remote(_) => {}
            #[cfg(test)]
            Watcher::Fake(fake) => fake.unsubscribe(contract, exchange).await,
        }
    }
}

/// What the plants are connected with: the login, and the app it is for.
pub(crate) fn config(app: App, credentials: &Credentials) -> Result<RithmicConfig, Error> {
    RithmicConfig::builder(RithmicEnv::Test)
        .url(&credentials.url)
        // Only read by a strategy that alternates, and required regardless.
        .beta_url(&credentials.url)
        .user(&credentials.user)
        .password(&credentials.password)
        .system_name(&credentials.system)
        .app_name(app.name)
        .app_version(app.version)
        .connect_attempt_timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| Error::NoLogin("the Rithmic login is incomplete".into()))
}

/// Sign in to the ticker and history plants.
pub(crate) async fn connect(app: App, credentials: &Credentials) -> Result<DataPlants, Error> {
    let config = config(app, credentials)?;
    // Kept to ask which exchanges it is entitled to; never logged.
    let user = credentials.user.clone();

    let ticker = within(REQUEST, RithmicTickerPlant::connect(&config, ConnectStrategy::Simple)).await?;
    let ticker_updates = ticker.get_handle();
    if let Err(error) = signed_in("ticker", credentials, within(REQUEST, ticker_updates.login()).await) {
        ticker_updates.abort();
        return Err(error);
    }
    let history = match within(REQUEST, RithmicHistoryPlant::connect(&config, ConnectStrategy::Simple)).await {
        Ok(history) => history,
        Err(error) => {
            let _ = within(REQUEST, ticker_updates.disconnect()).await;
            return Err(error);
        }
    };
    let history_updates = history.get_handle();
    if let Err(error) = signed_in("history", credentials, within(REQUEST, history_updates.login()).await) {
        history_updates.abort();
        let _ = within(REQUEST, ticker_updates.disconnect()).await;
        return Err(error);
    }
    let handles = Arc::new(Handles { ticker: ticker.get_handle(), history: history.get_handle() });
    // Heard by the supervisor, and the handles kept to sign out with.
    let (mut ticker_handle, mut history_handle) = (ticker_updates, history_updates);
    let ticker_updates = std::mem::replace(&mut ticker_handle.subscription_receiver, broadcast::channel(1).1);
    let history_updates = std::mem::replace(&mut history_handle.subscription_receiver, broadcast::channel(1).1);
    Ok(DataPlants {
        ticker_updates,
        history_updates,
        remote_events: None,
        remote_entitlements: None,
        watcher: Watcher::Rithmic(handles.clone()),
        link: DataLink::Rithmic { ticker, history, ticker_handle, history_handle, handles, user },
    })
}

/// What a watch asks of the ticker plant, apart from the trades it then
/// hears: which contract is a root's front month, and subscribing to one.
/// The plant itself, or a test's.
pub(crate) trait Plant: Clone + Send + Sync + 'static {
    fn front_month(&self, root: String, exchange: String) -> impl Future<Output = Result<String, Error>> + Send;
    fn subscribe(&self, contract: String, exchange: String) -> impl Future<Output = Result<(), Error>> + Send;
    fn unsubscribe(&self, contract: String, exchange: String) -> impl Future<Output = ()> + Send;
}

impl Plant for Arc<Handles> {
    async fn front_month(&self, root: String, exchange: String) -> Result<String, Error> {
        front_month(&self.ticker, &root, &exchange).await
    }

    async fn subscribe(&self, contract: String, exchange: String) -> Result<(), Error> {
        let response = within(REQUEST, self.ticker.subscribe(&contract, &exchange)).await?;
        if let Some(error) = &response.error {
            return Err(rejected(error));
        }
        // The day's price limits too, which say where an order would be
        // refused: nothing is lost without them.
        let _ = within(REQUEST, self.ticker.subscribe_order_price_limits(&contract, &exchange)).await;
        // And what the contract is, once: its tick and what a point is worth.
        if !referenced(&contract, &exchange)
            && let Ok(asked) = within(REQUEST, self.ticker.get_reference_data(&contract, &exchange)).await
            && let RithmicMessage::ResponseReferenceData(data) = &asked.message
        {
            heard_reference(&contract, &exchange, Reference::of(data));
        }
        Ok(())
    }

    async fn unsubscribe(&self, contract: String, exchange: String) {
        let _ = within(REQUEST, self.ticker.unsubscribe_order_price_limits(&contract, &exchange)).await;
        let _ = within(REQUEST, self.ticker.unsubscribe(&contract, &exchange)).await;
    }
}

/// A request to the plant that watches were waiting on, answered.
pub(crate) enum Settled {
    /// A root's front month, or why there is none.
    Resolved { root: String, exchange: String, outcome: Result<String, Error> },
    /// A contract subscribed to, or why it could not be.
    Subscribed { contract: String, exchange: String, outcome: Result<(), Error> },
    /// A contract nothing watches any more, unsubscribed.
    Unsubscribed { contract: String, exchange: String },
}

/// The subscriptions of one signed-in data half, and the requests for them
/// still out.
///
/// A request is a round trip to Chicago, and the loop that asks is the one
/// that hands every trade on. So none is waited for there: each runs as a
/// task of its own and its answer comes back as a [`Settled`], while the
/// trades of every contract already watched go on arriving. Dropped with
/// its plants, so an answer meant for ones that are gone is never heard.
pub(crate) struct Subscriptions<P> {
    plant: P,
    /// How many watches each subscribed contract has, by contract and
    /// exchange.
    subscribed: HashMap<(String, String), usize>,
    /// Roots whose front month is being asked, and the watches waiting on
    /// each.
    resolving: HashMap<(String, String), Vec<u64>>,
    /// Contracts being subscribed, or waiting for an unsubscribe of theirs
    /// to finish first, and the watches waiting on each.
    subscribing: HashMap<(String, String), Vec<u64>>,
    /// Contracts being unsubscribed. A subscribe to one waits for it, or
    /// the two could reach the plant the wrong way round.
    unsubscribing: HashSet<(String, String)>,
    answers: mpsc::UnboundedSender<Settled>,
    pub(crate) settled: mpsc::UnboundedReceiver<Settled>,
}

impl<P: Plant> Subscriptions<P> {
    pub(crate) fn new(plant: P) -> Subscriptions<P> {
        let (answers, settled) = mpsc::unbounded_channel();
        Subscriptions {
            plant,
            subscribed: HashMap::new(),
            resolving: HashMap::new(),
            subscribing: HashMap::new(),
            unsubscribing: HashSet::new(),
            answers,
            settled,
        }
    }

    fn resolve(&self, root: &str, exchange: &str) {
        let (plant, answers) = (self.plant.clone(), self.answers.clone());
        let (root, exchange) = (root.to_string(), exchange.to_string());
        tokio::spawn(async move {
            let outcome = plant.front_month(root.clone(), exchange.clone()).await;
            let _ = answers.send(Settled::Resolved { root, exchange, outcome });
        });
    }

    fn subscribe(&self, contract: &str, exchange: &str) {
        let (plant, answers) = (self.plant.clone(), self.answers.clone());
        let (contract, exchange) = (contract.to_string(), exchange.to_string());
        tokio::spawn(async move {
            let outcome = plant.subscribe(contract.clone(), exchange.clone()).await;
            let _ = answers.send(Settled::Subscribed { contract, exchange, outcome });
        });
    }

    fn unsubscribe(&mut self, key: (String, String)) {
        if !self.unsubscribing.insert(key.clone()) {
            return;
        }
        let (plant, answers) = (self.plant.clone(), self.answers.clone());
        tokio::spawn(async move {
            let (contract, exchange) = key;
            plant.unsubscribe(contract.clone(), exchange.clone()).await;
            let _ = answers.send(Settled::Unsubscribed { contract, exchange });
        });
    }
}

/// The data half, as the connection's supervisor keeps it.
pub(crate) struct DataHalf {
    pub(crate) phase: Phase,
    pub(crate) local_open: bool,
    pub(crate) watches: Watches,
    pub(crate) live: Option<(DataPlants, Subscriptions<Watcher>)>,
    pub(crate) entitlements: Option<Vec<String>>,
    pub(crate) peers: HashMap<u64, mpsc::UnboundedSender<PeerDataNotice>>,
    pub(crate) waiting_peers: Vec<(u64, oneshot::Sender<Result<Option<Vec<String>>, Error>>)>,
}

impl DataHalf {
    pub(crate) fn new(state: watch::Sender<Told>, fronts: Arc<Fronts>) -> DataHalf {
        DataHalf {
            phase: Phase::Off,
            local_open: false,
            watches: Watches::new(state, fronts),
            live: None,
            entitlements: None,
            peers: HashMap::new(),
            waiting_peers: Vec::new(),
        }
    }

    pub(crate) fn has_holders(&self) -> bool {
        self.local_open || !self.peers.is_empty()
    }

    pub(crate) fn notify_peers(&self, notice: PeerDataNotice) {
        for tx in self.peers.values() {
            let _ = tx.send(notice.clone());
        }
    }

    pub(crate) fn notify_peer(&self, peer_id: u64, notice: PeerDataNotice) {
        if let Some(tx) = self.peers.get(&peer_id) {
            let _ = tx.send(notice);
        }
    }

    pub(crate) fn set_entitlements(&mut self, login: &str, exchanges: Vec<String>) {
        self.entitlements = Some(exchanges.clone());
        if self.local_open {
            entitle(login, exchanges.clone());
        }
        self.notify_peers(PeerDataNotice::Entitlements(exchanges));
    }

    /// Signed in: say so, ask which exchanges the login may see, and
    /// subscribe again everything still watched, each hearing
    /// [`Live::Watching`] once it is, which is its cue to load a snapshot.
    pub(crate) fn up(&mut self, plants: DataPlants, login: &str, commands: &mpsc::UnboundedSender<Command>) {
        let mut subscriptions = Subscriptions::new(plants.watcher.clone());
        self.watches.set(State::Up(plants.backend()));
        if let Some(ent) = plants.remote_entitlements.clone() {
            self.set_entitlements(login, ent);
        } else if let DataLink::Rithmic { handles, user, .. } = &plants.link {
            let (handles, user, commands) = (handles.clone(), user.clone(), commands.clone());
            tokio::spawn(async move {
                if let Ok(responses) = within(REQUEST, handles.ticker.list_exchange_permissions(&user)).await {
                    let _ = commands.send(Command::DataEntitlements(exchanges_of(&responses)));
                }
            });
        }
        for (_, tx) in self.waiting_peers.drain(..) {
            let _ = tx.send(Ok(self.entitlements.clone()));
        }
        self.notify_peers(PeerDataNotice::Up);
        if plants.is_remote() {
            #[cfg(unix)]
            if let Some(remote) = plants.remote_client() {
                for (&id, watched) in &self.watches.watched {
                    remote.watch(id, watched.subject.clone(), watched.exchange.clone());
                }
            }
        } else {
            let ids: Vec<u64> = self.watches.watched.keys().copied().collect();
            for id in ids {
                self.watches.begin(id, &mut subscriptions);
            }
        }
        self.live = Some((plants, subscriptions));
    }

    pub(crate) fn fail_waiting_peers(&mut self, error: &Error) {
        for (peer_id, tx) in self.waiting_peers.drain(..) {
            self.peers.remove(&peer_id);
            let _ = tx.send(Err(error.clone()));
        }
    }

    /// Release only the local holder's watches/handles. Keeps the plants alive
    /// if remote peers still hold a lease; returns the plants to close off the
    /// supervisor loop when no holders remain.
    pub(crate) fn release_local(&mut self) -> Option<DataPlants> {
        self.local_open = false;
        if self.peers.is_empty() {
            return self.take_close();
        }
        let subs = self.live.as_mut().map(|(_, s)| s);
        self.watches.close_owner(Owner::Local, subs);
        // Keep the backend state intact for peers (`host_up`), while nudging
        // the watch channel so any waiting local `Client::up` wakes and sees
        // `!inner.data_open(generation)`.
        let current = self.watches.now();
        self.watches.generation = 0;
        self.watches.set(current);
        None
    }

    /// Release a single remote peer's lease & watches; returns plants to close
    /// off the supervisor loop when it was the last holder.
    pub(crate) fn release_peer(&mut self, peer_id: u64) -> Option<DataPlants> {
        self.peers.remove(&peer_id);
        self.waiting_peers.retain(|(id, _)| *id != peer_id);
        if !self.local_open && self.peers.is_empty() {
            return self.take_close();
        }
        let subs = self.live.as_mut().map(|(_, s)| s);
        self.watches.close_owner(Owner::Peer(peer_id), subs);
        None
    }

    /// Reset all state for closing and return the live plants (if any) so the
    /// caller can close them synchronously (on `stop`) or asynchronously (so
    /// closing one half never stalls the supervisor's live trade loop).
    pub(crate) fn take_close(&mut self) -> Option<DataPlants> {
        let plants = self.live.take().map(|(plants, _)| plants);
        self.phase = Phase::Off;
        self.local_open = false;
        self.entitlements = None;
        self.fail_waiting_peers(&Error::Closed);
        self.peers.clear();
        self.watches.closed();
        plants
    }

    /// Sign out synchronously, waiting for Rithmic logout.
    pub(crate) async fn close(&mut self) {
        if let Some(plants) = self.take_close() {
            plants.close(true).await;
        }
    }
}

/// Everything watched on the data half, and what it has been told.
pub(crate) struct Watches {
    state: watch::Sender<Told>,
    /// The generation the half is open as. A watch asked for by a client
    /// of another is closed, and what a client waits for is told it under
    /// its own, so a client opening the half again never takes the close
    /// before it for an answer.
    pub(crate) generation: u64,
    pub(crate) fronts: Arc<Fronts>,
    pub(crate) watched: HashMap<u64, Watched>,
    /// Most recent trade seen per `contract -> exchange`, indexed as nested
    /// maps so hot-path updates allocate zero strings after the first print.
    last_trades: HashMap<String, HashMap<String, Trade>>,
}

impl Watches {
    pub(crate) fn new(state: watch::Sender<Told>, fronts: Arc<Fronts>) -> Watches {
        Watches { state, generation: 0, fronts, watched: HashMap::new(), last_trades: HashMap::new() }
    }

    /// Where the half stands now, as its clients are told.
    pub(crate) fn set(&self, state: State) {
        let _ = self.state.send((self.generation, state));
    }

    pub(crate) fn now(&self) -> State {
        self.state.borrow().1.clone()
    }

    /// Subscribe watch `id` to its contract, or its root's front month, and
    /// tell it so once it is. Returns at once: what the plant has to be
    /// asked is asked by a task, and its answer [`Watches::settle`]d when it
    /// comes.
    pub(crate) fn begin<P: Plant>(&mut self, id: u64, subscriptions: &mut Subscriptions<P>) {
        let Some((subject, exchange)) = self.watched.get(&id).map(|w| (w.subject.clone(), w.exchange.clone())) else {
            return;
        };
        let root = match subject {
            Subject::Contract { contract } => return self.attach(id, contract, subscriptions),
            Subject::Front { root } => root,
        };
        if let Some(contract) = self.fronts.get(&root, &exchange) {
            return self.attach(id, contract, subscriptions);
        }
        let key = (root, exchange);
        match subscriptions.resolving.get_mut(&key) {
            Some(waiting) => waiting.push(id),
            None => {
                subscriptions.resolve(&key.0, &key.1);
                subscriptions.resolving.insert(key, vec![id]);
            }
        }
    }

    /// Watch `id` is on `contract`: watching at once if that is subscribed
    /// already, and otherwise once it is.
    fn attach<P: Plant>(&mut self, id: u64, contract: String, subscriptions: &mut Subscriptions<P>) {
        let Some(exchange) = self.watched.get(&id).map(|w| w.exchange.clone()) else { return };
        let key = (contract, exchange);
        if subscriptions.subscribed.contains_key(&key) {
            return self.subscribed(id, &key, subscriptions);
        }
        match subscriptions.subscribing.get_mut(&key) {
            Some(waiting) => waiting.push(id),
            None => {
                if !subscriptions.unsubscribing.contains(&key) {
                    subscriptions.subscribe(&key.0, &key.1);
                }
                subscriptions.subscribing.insert(key, vec![id]);
            }
        }
    }

    /// Watch `id` is on `key`, which is subscribed: tell it so. If another
    /// watch already subscribed to `key`, also forward the cached last trade
    /// so the newcomer gets an immediate `Live::Last`.
    fn subscribed<P: Plant>(&mut self, id: u64, key: &(String, String), subscriptions: &mut Subscriptions<P>) {
        let Some(watched) = self.watched.get_mut(&id) else { return };
        let count = subscriptions.subscribed.entry(key.clone()).or_insert(0);
        *count += 1;
        let already = *count > 1;
        watched.contract = Some(key.0.clone());
        watched.told_lost = false;
        self.tell(id, Live::Watching { contract: key.0.clone() });
        if already
            && let Some(last) = self
                .last_trades
                .get(&key.0)
                .and_then(|by_ex| by_ex.get(&key.1))
                .copied()
        {
            self.tell(id, Live::Last(last));
        }
    }

    /// The plant answered a request that watches were waiting on.
    /// Returns `(root, exchange, contract)` when a front month resolved so
    /// the host can forward it to attached peers.
    pub(crate) fn settle<P: Plant>(
        &mut self,
        settled: Settled,
        subscriptions: &mut Subscriptions<P>,
    ) -> Option<(String, String, String)> {
        match settled {
            Settled::Resolved { root, exchange, outcome } => {
                // Nobody asking any more: Rithmic pushed the answer while
                // this was out, and the push is the later word.
                let Some(waiting) = subscriptions.resolving.remove(&(root.clone(), exchange.clone())) else {
                    return None;
                };
                match outcome {
                    Ok(contract) => {
                        self.fronts.put(&root, &exchange, &contract);
                        for id in waiting {
                            self.attach(id, contract.clone(), subscriptions);
                        }
                        return Some((root, exchange, contract));
                    }
                    Err(error) => {
                        for id in waiting {
                            self.tell(id, Live::Lost(error.clone()));
                        }
                    }
                }
            }
            Settled::Subscribed { contract, exchange, outcome } => {
                let key = (contract, exchange);
                let waiting: Vec<u64> = subscriptions
                    .subscribing
                    .remove(&key)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|id| self.watched.contains_key(id))
                    .collect();
                match outcome {
                    // Everything that wanted it went while it was asked for.
                    Ok(()) if waiting.is_empty() => subscriptions.unsubscribe(key),
                    Ok(()) => {
                        for id in waiting {
                            self.subscribed(id, &key, subscriptions);
                        }
                    }
                    Err(error) => {
                        for id in waiting {
                            self.tell(id, Live::Lost(error.clone()));
                        }
                    }
                }
            }
            Settled::Unsubscribed { contract, exchange } => {
                let key = (contract, exchange);
                subscriptions.unsubscribing.remove(&key);
                // Watched again while it was being let go.
                if subscriptions.subscribing.contains_key(&key) {
                    subscriptions.subscribe(&key.0, &key.1);
                }
            }
        }
        None
    }

    /// Forget every watch belonging to `owner`, telling only those watches
    /// it is closed, and unsubscribing contracts nothing else watches.
    pub(crate) fn close_owner<P: Plant>(&mut self, owner: Owner, mut subscriptions: Option<&mut Subscriptions<P>>) {
        let ids: Vec<u64> = self
            .watched
            .iter()
            .filter(|(_, w)| w.owner == owner)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(watched) = self.watched.remove(&id) {
                if let (Some(contract), Some(subs)) = (watched.contract, subscriptions.as_deref_mut()) {
                    if release((contract.clone(), watched.exchange.clone()), subs) {
                        self.forget_last_trade(&contract, &watched.exchange);
                    }
                }
                (watched.sink)(Live::Lost(Error::Closed));
            }
        }
    }

    /// Forget watch `id`, and unsubscribe its contract if nothing else
    /// watches it. Returns at once.
    pub(crate) fn end<P: Plant>(&mut self, id: u64, subscriptions: &mut Subscriptions<P>) {
        let Some(watched) = self.watched.remove(&id) else { return };
        // Still waiting for its contract: the answer finds it gone.
        if let Some(contract) = watched.contract {
            if release((contract.clone(), watched.exchange.clone()), subscriptions) {
                self.forget_last_trade(&contract, &watched.exchange);
            }
        }
    }

    /// Rithmic says `root`'s front month on `exchange` is `contract` now,
    /// pushed or answered: remember it, and move every watch on the root's
    /// front month over, each hearing [`Live::Watching`] with the new
    /// contract once it is subscribed. The old contract is let go when
    /// nothing watches it any more; a watch on that very contract keeps it.
    pub(crate) fn rolled<P: Plant>(
        &mut self,
        root: &str,
        exchange: &str,
        contract: &str,
        subscriptions: &mut Subscriptions<P>,
    ) {
        self.fronts.put(root, exchange, contract);
        let key = (root.to_string(), exchange.to_string());
        // Still asking: this is the answer.
        let mut moving = subscriptions.resolving.remove(&key).unwrap_or_default();
        for (id, watched) in &mut self.watched {
            if !watched.follows(root, exchange) || watched.contract.as_deref() == Some(contract) {
                continue;
            }
            match watched.contract.take() {
                Some(old) => {
                    if release((old.clone(), exchange.to_string()), subscriptions) {
                        if let Some(by_ex) = self.last_trades.get_mut(&old) {
                            by_ex.remove(exchange);
                        }
                    }
                    moving.push(*id);
                }
                // Being subscribed to the old one, whose subscribe then
                // answers to nobody and lets it go; or lost on it, and the
                // new one is another chance.
                None => {
                    for (subscribing, waiting) in &mut subscriptions.subscribing {
                        if subscribing.1 == exchange {
                            waiting.retain(|waiting| waiting != id);
                        }
                    }
                    moving.push(*id);
                }
            }
        }
        for id in moving {
            self.attach(id, contract.to_string(), subscriptions);
        }
    }

    /// Every root whose front month is watched on `exchange`, or was asked
    /// about: the roots a pushed roll can be of.
    fn roots(&self, exchange: &str) -> Vec<String> {
        let mut roots: Vec<String> = self
            .watched
            .values()
            .filter_map(|watched| match &watched.subject {
                Subject::Front { root } if watched.exchange == exchange => Some(root.clone()),
                _ => None,
            })
            .chain(self.fronts.roots(exchange))
            .collect();
        roots.sort();
        roots.dedup();
        roots
    }

    /// Rithmic pushed that a front month changed. Which root's it says in
    /// `symbol`, when that is a root asked about here; otherwise the root is
    /// the longest asked about that the contract spells.
    pub(crate) fn heard_roll<P: Plant>(
        &mut self,
        update: &FrontMonthContractUpdate,
        subscriptions: &mut Subscriptions<P>,
    ) -> Option<(String, String, String)> {
        let exchange = update.exchange.as_deref().or(update.trading_exchange.as_deref())?;
        let (root, contract) = roll_of(update, &self.roots(exchange))?;
        self.rolled(&root, exchange, &contract, subscriptions);
        Some((root, exchange.to_string(), contract))
    }

    pub(crate) fn tell_remote(&mut self, id: u64, live: Live) {
        if let Some(watched) = self.watched.get_mut(&id) {
            match &live {
                Live::Watching { contract } => {
                    watched.contract = Some(contract.clone());
                    watched.told_lost = false;
                    if let Subject::Front { root } = &watched.subject {
                        self.fronts.put(root, &watched.exchange, contract);
                    }
                }
                Live::Lost(_) => {
                    watched.contract = None;
                    watched.told_lost = true;
                }
                _ => {}
            }
            (watched.sink)(live);
        }
    }

    fn forget_last_trade(&mut self, contract: &str, exchange: &str) {
        if let Some(by_ex) = self.last_trades.get_mut(contract) {
            by_ex.remove(exchange);
        }
    }

    fn tell(&self, id: u64, live: Live) {
        if let Some(watched) = self.watched.get(&id) {
            (watched.sink)(live);
        }
    }

    pub(crate) fn trade(&mut self, trade: &LastTrade) {
        let Some(found) = trade_of(trade) else { return };
        let (Some(symbol), Some(exchange)) = (trade.symbol.as_deref(), trade.exchange.as_deref()) else {
            return;
        };
        if let Some(slot) = self.last_trades.get_mut(symbol).and_then(|by_ex| by_ex.get_mut(exchange)) {
            *slot = found;
        } else {
            self.last_trades
                .entry(symbol.to_string())
                .or_default()
                .insert(exchange.to_string(), found);
        }
        let live = match trade.is_snapshot {
            Some(true) => Live::Last(found),
            _ => Live::Trade(found),
        };
        self.deliver(symbol, exchange, live);
    }

    /// A trade on `symbol`, to everything watching it.
    fn deliver(&self, symbol: &str, exchange: &str, live: Live) {
        for watched in self.watched.values() {
            if watched.contract.as_deref() == Some(symbol) && watched.exchange == exchange {
                (watched.sink)(live.clone());
            }
        }
    }

    pub(crate) fn start_over(&self) {
        for watched in self.watched.values() {
            if let Some(contract) = &watched.contract {
                (watched.sink)(Live::Watching { contract: contract.clone() });
            }
        }
    }

    /// The plants are gone: nothing is subscribed, and a front month is
    /// asked for again.
    fn unsubscribed(&mut self) {
        for watched in self.watched.values_mut() {
            watched.contract = None;
        }
        self.fronts.clear();
        self.last_trades.clear();
    }

    /// The data half is down and will be tried again: say so, once, to
    /// everything watching.
    pub(crate) fn lose(&mut self, error: Error) {
        self.unsubscribed();
        self.set(State::Down(error.clone()));
        for watched in self.watched.values_mut() {
            if !watched.told_lost {
                watched.told_lost = true;
                (watched.sink)(Live::Lost(error.clone()));
            }
        }
    }

    /// Rithmic refused the login, or there is none, or it signed this one
    /// out: say so to everything watching now, and try nothing more until
    /// the half is closed and opened again.
    pub(crate) fn refuse(&mut self, error: Error) {
        self.unsubscribed();
        self.set(State::Stopped(error.clone()));
        for watched in self.watched.values() {
            (watched.sink)(Live::Lost(error.clone()));
        }
    }

    /// Signed out: everything locally watching hears so, and all watches are
    /// forgotten. Peer watches are NOT told `Error::Closed` — they hear a
    /// socket disconnect once the host finishes signing out so they promote
    /// cleanly instead of treating host exit as a permanent close.
    fn closed(&mut self) {
        self.unsubscribed();
        self.set(State::Stopped(Error::Closed));
        for watched in self.watched.values() {
            if watched.owner == Owner::Local {
                (watched.sink)(Live::Lost(Error::Closed));
            }
        }
        self.watched.clear();
    }
}

/// One watch fewer on a subscribed contract, and unsubscribed when it was
/// the last. Returns `true` when the contract was unsubscribed.
fn release<P: Plant>(key: (String, String), subscriptions: &mut Subscriptions<P>) -> bool {
    let Some(count) = subscriptions.subscribed.get_mut(&key) else { return false };
    *count -= 1;
    if *count == 0 {
        subscriptions.subscribed.remove(&key);
        subscriptions.unsubscribe(key);
        return true;
    }
    false
}

/// Which of `roots` a pushed roll is of, and the contract it names. The
/// update carries what the request did in `symbol` and the contract in
/// `trading_symbol`, as the answer to the request does; but Rithmic's
/// own documentation is thin on it, so each of its names is read as the
/// root when it is one asked about, and as the contract when it spells a
/// contract of one, the longest root first.
fn roll_of(update: &FrontMonthContractUpdate, roots: &[String]) -> Option<(String, String)> {
    let names = [update.trading_symbol.as_deref(), update.symbol_name.as_deref(), update.symbol.as_deref()];
    let named_root = names.into_iter().flatten().find(|name| roots.iter().any(|root| root == name));
    let mut by_length: Vec<&String> = roots.iter().collect();
    by_length.sort_by_key(|root| std::cmp::Reverse(root.len()));
    let contract_of = |root: &str| names.into_iter().flatten().find(|name| is_contract(root, name)).map(str::to_string);
    match named_root {
        Some(root) => contract_of(root).map(|contract| (root.to_string(), contract)),
        None => by_length.into_iter().find_map(|root| contract_of(root).map(|contract| (root.clone(), contract))),
    }
}

pub(crate) async fn within<T>(
    patience: Duration,
    future: impl std::future::Future<Output = Result<T, RithmicError>>,
) -> Result<T, Error> {
    match tokio::time::timeout(patience, future).await {
        Ok(result) => result.map_err(error_of),
        Err(_) => Err(Error::Timeout),
    }
}

/// A login's outcome: a refusal is the login's fault and final, a broken
/// connection is worth another go.
/// A plant's login answered: its session is told of ([`crate::sessions`]),
/// or the refusal is Rithmic's refusing the login.
pub(crate) fn signed_in(
    plant: &'static str,
    credentials: &Credentials,
    outcome: Result<RithmicResponse, Error>,
) -> Result<(), Error> {
    match outcome {
        Ok(response) => {
            crate::sessions::heard(plant, credentials, &response);
            Ok(())
        }
        Err(Error::Rejected(why)) => Err(Error::Refused(why)),
        Err(error) => Err(error),
    }
}

pub(crate) fn error_of(error: RithmicError) -> Error {
    if error.is_connection_issue() {
        return Error::Connection(error.to_string());
    }
    match &error {
        RithmicError::RequestRejected(why) => Error::Rejected(
            why.message.clone().filter(|message| !message.is_empty()).unwrap_or_else(|| why.to_string()),
        ),
        _ => Error::Rejected(error.to_string()),
    }
}

fn rejected(error: &RithmicError) -> Error {
    error_of(error.clone())
}

/// The connection is gone, if this update says so.
pub(crate) fn dropped(update: &RithmicResponse) -> Option<Error> {
    match &update.message {
        // A heartbeat the server turned down is about the heartbeat; the
        // connection is fine.
        RithmicMessage::HeartbeatTimeout if matches!(update.error, Some(RithmicError::RequestRejected(_))) => None,
        RithmicMessage::ConnectionError | RithmicMessage::HeartbeatTimeout | RithmicMessage::ForcedLogout(_) => {
            Some(Error::Connection(match &update.error {
                Some(error) => error.to_string(),
                None => "the connection dropped".into(),
            }))
        }
        _ => None,
    }
}

fn trade_of(trade: &LastTrade) -> Option<Trade> {
    let price = trade.trade_price.filter(|price| price.is_finite() && *price > 0.0)?;
    let size = u64::try_from(trade.trade_size?).ok().filter(|size| *size > 0)?;
    let seconds = i64::from(trade.source_ssboe.or(trade.ssboe)?);
    let nanos = trade
        .source_nsecs
        .map(i64::from)
        .or_else(|| trade.source_usecs.or(trade.usecs).map(|micros| i64::from(micros) * 1_000))
        .unwrap_or(0);
    Some(Trade {
        price,
        size,
        aggressor: match trade.aggressor {
            Some(1) => Some(Side::Buy),
            Some(2) => Some(Side::Sell),
            _ => None,
        },
        at_nanos: seconds * 1_000_000_000 + nanos,
    })
}

/// The front month of `root`: what Rithmic says it is, or, when it will not
/// say, the one [`chosen`] from the contracts it lists. Rithmic Test
/// answers the question with "no data" for every root, and lists the
/// contracts. Asked with updates: a roll then arrives on the ticker plant
/// as a [`FrontMonthContractUpdate`], which the supervisor hears.
async fn front_month(ticker: &RithmicTickerPlantHandle, root: &str, exchange: &str) -> Result<String, Error> {
    let asked = within(REQUEST, ticker.get_front_month_contract(root, exchange, true)).await?;
    if let RithmicMessage::ResponseFrontMonthContract(front) = &asked.message
        && let Some(contract) = front
            .trading_symbol
            .as_deref()
            .or(front.symbol.as_deref())
            .filter(|symbol| is_contract(root, symbol))
    {
        return Ok(contract.to_string());
    }
    let listed = listed(ticker, root, exchange).await?;
    chosen(root, exchange, &listed)
}

/// The contracts of `root` listed on `exchange`, each with the day it
/// expires. Whatever is listed that is not a contract of the root, such as
/// a spread, is left out.
async fn listed(ticker: &RithmicTickerPlantHandle, root: &str, exchange: &str) -> Result<Vec<(String, Expiry)>, Error> {
    let listed = within(
        REQUEST,
        ticker.search_symbols(root, Some(exchange), Some(root), Some(InstrumentType::Future), Some(Pattern::Equals)),
    )
    .await?;
    Ok(listed
        .iter()
        .filter_map(|response| match &response.message {
            RithmicMessage::ResponseSearchSymbols(found) => {
                let symbol = found.symbol.as_deref().filter(|symbol| is_contract(root, symbol))?;
                let expires = found.expiration_date.as_deref()?.parse::<i32>().ok()?;
                Some((symbol.to_string(), expiry(expires)?))
            }
            _ => None,
        })
        .collect())
}

/// The contract expiring soonest, but not within [`ROLL_DAYS`] of `now`.
fn nearest(listed: &[(String, Expiry)], now: i64) -> Option<String> {
    listed
        .iter()
        .map(|(symbol, expires)| (symbol, expiry_start(*expires)))
        .filter(|(_, expires)| *expires > now + ROLL_DAYS * 86_400)
        .min_by_key(|(_, expires)| *expires)
        .map(|(symbol, _)| symbol.clone())
}

/// `ESZ6` or `CLF30` for `ES` and `CL`: the root, a month code and a year.
fn is_contract(root: &str, symbol: &str) -> bool {
    let Some(rest) = symbol.strip_prefix(root) else { return false };
    let mut chars = rest.chars();
    matches!(chars.next(), Some('F' | 'G' | 'H' | 'J' | 'K' | 'M' | 'N' | 'Q' | 'U' | 'V' | 'X' | 'Z'))
        && {
            let year: &str = chars.as_str();
            (1..=2).contains(&year.len()) && year.chars().all(|c| c.is_ascii_digit())
        }
}

fn bars_of(responses: &[RithmicResponse], period: Period) -> Result<Vec<Bar>, Error> {
    let mut bars: Vec<Bar> = Vec::with_capacity(responses.len());
    for response in responses {
        let RithmicMessage::ResponseTimeBarReplay(bar) = &response.message else { continue };
        let (Some(marker), Some(open), Some(high), Some(low), Some(close)) =
            (bar.marker, bar.open_price, bar.high_price, bar.low_price, bar.close_price)
        else {
            continue;
        };
        // Minute bars are marked with the time they close; daily ones with
        // their trading date.
        let start = match period {
            Period::Minutes(count) => i64::from(marker) - 60 * i64::from(count.max(1)),
            Period::Days(_) => match date_start(marker) {
                Some(start) => start,
                None => continue,
            },
        };
        bars.push(Bar { start, open, high, low, close, volume: bar.volume.unwrap_or(0) });
    }
    // A reply with nothing in it and a refusal on its end marker is a
    // refusal; one cut short after some bars is still those bars.
    if bars.is_empty()
        && let Some(error) = responses.last().and_then(|end| end.error.as_ref())
    {
        return Err(rejected(error));
    }
    bars.sort_by_key(|bar| bar.start);
    bars.dedup_by_key(|bar| bar.start);
    Ok(bars)
}

/// One trade of a tick replay of a trade a bar, if it says its price.
fn replayed_trade(bar: &rithmic_rs::rti::ResponseTickBarReplay) -> Option<Trade> {
    let price = bar.close_price?;
    // The bar's close, its second time, is the trade's own: the plant
    // stamps the first bar's open with the second it was asked from.
    let seconds = i64::from(*bar.data_bar_ssboe.get(1).or(bar.data_bar_ssboe.first())?);
    let micros = i64::from(bar.data_bar_usecs.get(1).or(bar.data_bar_usecs.first()).copied().unwrap_or(0));
    let size = bar.volume.unwrap_or(0);
    // Named by the aggressor, as the minute ladders are: bid volume is
    // buyers lifting the offer.
    let aggressor = match (bar.bid_volume.unwrap_or(0), bar.ask_volume.unwrap_or(0)) {
        (bought, 0) if bought > 0 => Some(Side::Buy),
        (0, sold) if sold > 0 => Some(Side::Sell),
        _ => None,
    };
    Some(Trade { price, size, aggressor, at_nanos: seconds * 1_000_000_000 + micros * 1_000 })
}

/// The trades of a tick replay, oldest first.
fn trades_of(responses: &[RithmicResponse]) -> Result<Vec<Trade>, Error> {
    let trades: Vec<Trade> = responses
        .iter()
        .filter_map(|response| match &response.message {
            RithmicMessage::ResponseTickBarReplay(bar) => replayed_trade(bar),
            _ => None,
        })
        .collect();
    if trades.is_empty()
        && let Some(error) = responses.last().and_then(|end| end.error.as_ref())
    {
        return Err(rejected(error));
    }
    Ok(trades)
}

/// Put `more`, a replay from `since`, after `trades`. Where the replay
/// stopped short of `to` and got further than `since`, the second it
/// reached is dropped from what is held, to be read whole by the next
/// request, from that second; answered. `None` once the window is done.
fn continue_from(trades: &mut Vec<Trade>, more: Vec<Trade>, since: i64, to: i64) -> Option<i64> {
    let last = more.last().map(|trade| trade.at_nanos.div_euclid(1_000_000_000));
    trades.extend(more);
    let last = last?;
    // Within the last second of the window, it is done.
    if last + 1 >= to || last <= since {
        return None;
    }
    let cut = trades.partition_point(|trade| trade.at_nanos < last * 1_000_000_000);
    trades.truncate(cut);
    Some(last)
}

/// How long a piece of a trades replay is: a busy half hour of ES is some
/// tens of thousands of trades, well inside [`REPLAY`].
pub(crate) const TRADES_PIECE: i64 = 30 * 60;

/// The shortest piece a trades replay is split down to when one runs past
/// its time.
const TRADES_SMALLEST: i64 = 60;

const NANOS: i64 = 1_000_000_000;

/// Every trade in `from..to`, oldest first, asked of `fetch` a window of at
/// most `piece` seconds at a time, oldest first. A window `fetch` answers
/// short of its end is asked again from the last second it reached; one it
/// times out on is asked again as two halves, until it is
/// [`TRADES_SMALLEST`] long, when the time out is the answer. Any other
/// failure is the answer at once.
async fn trades_in_async<Fut>(
    from: i64,
    to: i64,
    piece: i64,
    mut fetch: impl FnMut(i64, i64) -> Fut,
) -> Result<Vec<Trade>, Error>
where
    Fut: Future<Output = Result<Vec<Trade>, Error>>,
{
    let mut trades: Vec<Trade> = Vec::new();
    let mut windows: Vec<(i64, i64)> = Vec::new();
    // Pushed newest first, popped oldest first.
    let mut end = to;
    while end > from {
        let start = (end - piece.max(TRADES_SMALLEST)).max(from);
        windows.push((start, end));
        end = start;
    }
    while let Some((start, end)) = windows.pop() {
        let mut since = start;
        loop {
            match fetch(since, end).await {
                Ok(mut more) => {
                    // The plant's window takes in its last second too: a
                    // trade there is the next window's, never counted twice.
                    more.retain(|trade| (since * NANOS..end * NANOS).contains(&trade.at_nanos));
                    match continue_from(&mut trades, more, since, end) {
                        Some(next) => since = next,
                        None => break,
                    }
                }
                // What was read before it stands: the halves go on from
                // where it stopped.
                Err(Error::Timeout) if end - since > TRADES_SMALLEST => {
                    let middle = since + (end - since) / 2;
                    windows.push((middle, end));
                    windows.push((since, middle));
                    break;
                }
                Err(error) => return Err(error),
            }
        }
    }
    Ok(trades)
}

#[cfg(test)]
fn trades_in(
    from: i64,
    to: i64,
    piece: i64,
    mut fetch: impl FnMut(i64, i64) -> Result<Vec<Trade>, Error>,
) -> Result<Vec<Trade>, Error> {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(trades_in_async(from, to, piece, |a, b| std::future::ready(fetch(a, b))))
}

/// One minute of a volume-profile replay, if it says its prices.
fn ladder_minute(bar: &rithmic_rs::rti::ResponseVolumeProfileMinuteBars) -> Option<LadderMinute> {
    let (Some(marker), Some(open), Some(high), Some(low), Some(close)) =
        (bar.marker, bar.open_price, bar.high_price, bar.low_price, bar.close_price)
    else {
        return None;
    };
    let n = bar.profile_price.len();
    let wide = |values: &[i32]| -> Vec<u64> {
        (0..n).map(|i| values.get(i).map_or(0, |v| u64::try_from(*v).unwrap_or(0))).collect()
    };
    let count = |values: &[i32]| -> Vec<u32> {
        (0..n).map(|i| values.get(i).map_or(0, |v| u32::try_from(*v).unwrap_or(0))).collect()
    };
    Some(LadderMinute {
        start: i64::from(marker) - 60,
        open,
        high,
        low,
        close,
        volume: bar.volume.unwrap_or(0),
        prices: bar.profile_price.clone(),
        // Rithmic names a side by its aggressor: its bid volume is what
        // bidders took, buyers lifting the offer, and goes with its bid
        // aggressor trades. Read the other way round, a session's cumulative
        // delta came out the mirror of Sierra Chart's on the same ES day
        // (November 2026).
        bid: wide(&bar.profile_ask_volume),
        ask: wide(&bar.profile_bid_volume),
        unknown: wide(&bar.profile_no_aggressor_volume),
        bid_trades: count(&bar.profile_ask_aggressor_trades),
        ask_trades: count(&bar.profile_bid_aggressor_trades),
        unknown_trades: count(&bar.profile_no_aggressor_trades),
    })
}

/// The minutes of a volume-profile replay, oldest first. Marked, as minute
/// bars are, with the time they close.
fn ladders_of(responses: &[RithmicResponse]) -> Result<Vec<LadderMinute>, Error> {
    let mut minutes: Vec<LadderMinute> = responses
        .iter()
        .filter_map(|response| match &response.message {
            RithmicMessage::ResponseVolumeProfileMinuteBars(bar) => ladder_minute(bar),
            _ => None,
        })
        .collect();
    if minutes.is_empty()
        && let Some(error) = responses.last().and_then(|end| end.error.as_ref())
    {
        return Err(rejected(error));
    }
    minutes.sort_by_key(|m| m.start);
    minutes.dedup_by_key(|m| m.start);
    Ok(minutes)
}

fn now_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs() as i64).unwrap_or(0)
}

fn wire_seconds(ts: i64) -> i32 {
    i32::try_from(ts.max(0)).unwrap_or(i32::MAX)
}

/// Unix seconds as the `YYYYMMDD` the history plant takes daily bars by.
fn date_number(ts: i64) -> i32 {
    let (year, month, day) = civil(ts.div_euclid(86_400));
    i32::try_from(year * 10_000 + month * 100 + day).unwrap_or(i32::MAX)
}

/// A `YYYYMMDD` date as a year, month and day, when it is one.
fn expiry(date: i32) -> Option<Expiry> {
    let (year, month, day) = (date / 10_000, (date / 100 % 100) as u32, (date % 100) as u32);
    ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some((year, month, day))
}

/// Midnight UTC of the day a contract expires.
fn expiry_start((year, month, day): Expiry) -> i64 {
    days_from_civil(i64::from(year), i64::from(month), i64::from(day)) * 86_400
}

/// Midnight UTC of a `YYYYMMDD` date.
fn date_start(date: i32) -> Option<i64> {
    let (year, month, day) = (i64::from(date / 10_000), i64::from(date / 100 % 100), i64::from(date % 100));
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400)
}

/// A day count since 1970 as year, month and day.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Rithmic is told the caller's name and version, not this crate's.
    #[test]
    fn the_plants_are_told_the_app_the_caller_names() {
        let app = App { name: "someapp", version: "9.8.7" };
        let credentials = Credentials {
            user: "someone".into(),
            password: "secret".into(),
            system: crate::TEST_SYSTEM.into(),
            url: crate::TEST_URL.into(),
        };
        let config = config(app, &credentials).expect("a config");
        assert_eq!(config.app_name, "someapp");
        assert_eq!(config.app_version, "9.8.7");
        assert_ne!(config.app_version, env!("CARGO_PKG_VERSION"));
    }

    /// A plant dials its gateway over rustls, with the system's roots and
    /// ring as the provider: what reaches the socket is a TLS ClientHello
    /// naming the gateway's host. The gateway here is a local socket that
    /// reads the hello and hangs up, so the dial fails, and nothing is ever
    /// sent anywhere but this machine.
    #[test]
    fn a_plant_dials_over_tls() {
        use std::io::Read;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
        let port = listener.local_addr().unwrap().port();
        let gateway = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("the plant to dial");
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut hello = vec![0; 2048];
            let read = socket.read(&mut hello).expect("a ClientHello");
            hello.truncate(read);
            hello
        });

        crate::connection::tls();
        let credentials = Credentials {
            user: "someone".into(),
            password: "secret".into(),
            system: crate::TEST_SYSTEM.into(),
            url: format!("wss://localhost:{port}"),
        };
        let config = config(App { name: "test", version: "0" }, &credentials).expect("a config");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let dialled = runtime.block_on(RithmicTickerPlant::connect(&config, ConnectStrategy::Simple));
        assert!(dialled.is_err(), "a gateway that hangs up cannot be signed in to");

        let hello = gateway.join().unwrap();
        // A TLS handshake record carrying a ClientHello.
        assert!(hello.len() > 5, "{hello:?}");
        assert_eq!(hello[0], 0x16, "not a TLS handshake: {hello:?}");
        assert_eq!(hello[5], 0x01, "not a ClientHello: {hello:?}");
        assert!(hello.windows(9).any(|w| w == b"localhost"), "no server name in the hello");
    }

    /// A minute's bid aggressors are its buyers: Rithmic's bid volume is
    /// what lifted the offer, its ask volume what hit the bid.
    #[test]
    fn rithmics_bid_aggressors_are_buyers() {
        let mut bar = rithmic_rs::rti::ResponseVolumeProfileMinuteBars::default();
        bar.marker = Some(1_700_000_060);
        bar.open_price = Some(100.0);
        bar.high_price = Some(100.25);
        bar.low_price = Some(100.0);
        bar.close_price = Some(100.25);
        bar.volume = Some(10);
        bar.profile_price = vec![100.0];
        bar.profile_bid_volume = vec![7];
        bar.profile_ask_volume = vec![3];
        bar.profile_bid_aggressor_trades = vec![4];
        bar.profile_ask_aggressor_trades = vec![2];
        let minute = ladder_minute(&bar).expect("a minute");
        assert_eq!((minute.ask.as_slice(), minute.ask_trades.as_slice()), (&[7][..], &[4][..]), "buyers");
        assert_eq!((minute.bid.as_slice(), minute.bid_trades.as_slice()), (&[3][..], &[2][..]), "sellers");
    }

    /// A tick bar of one trade is that trade: its bid volume a buyer, its
    /// ask volume a seller, timed to the microsecond.
    #[test]
    fn a_tick_bar_of_one_trade_is_the_trade() {
        let mut bar = rithmic_rs::rti::ResponseTickBarReplay::default();
        bar.close_price = Some(6_000.25);
        bar.volume = Some(12);
        bar.bid_volume = Some(12);
        bar.ask_volume = Some(0);
        bar.data_bar_ssboe = vec![1_700_000_000];
        bar.data_bar_usecs = vec![250];
        let trade = replayed_trade(&bar).expect("a trade");
        assert_eq!(trade, Trade { price: 6_000.25, size: 12, aggressor: Some(Side::Buy), at_nanos: 1_700_000_000_000_250_000 });
        bar.bid_volume = Some(0);
        bar.ask_volume = Some(12);
        assert_eq!(replayed_trade(&bar).unwrap().aggressor, Some(Side::Sell));
        bar.bid_volume = None;
        bar.ask_volume = None;
        assert_eq!(replayed_trade(&bar).unwrap().aggressor, None);
        bar.data_bar_ssboe.clear();
        assert_eq!(replayed_trade(&bar), None, "no time, no trade");
    }

    /// A replay that stops short is asked again from the last second it
    /// reached, and that second is read once, whole.
    #[test]
    fn a_replay_cut_short_goes_on_from_its_last_second() {
        let at = |seconds: i64, nanos: i64| Trade { price: 1.0, size: 1, aggressor: None, at_nanos: seconds * 1_000_000_000 + nanos };
        let mut held = Vec::new();
        let next = continue_from(&mut held, vec![at(100, 0), at(150, 0), at(150, 5)], 100, 1_000);
        assert_eq!(next, Some(150));
        assert_eq!(held, vec![at(100, 0)], "the second it reached is read again");
        let next = continue_from(&mut held, vec![at(150, 0), at(150, 5), at(999, 0)], 150, 1_000);
        assert_eq!(next, None, "it reached the end");
        assert_eq!(held.len(), 4);
        assert_eq!(continue_from(&mut held, Vec::new(), 10, 1_000), None, "nothing more");
        let mut stuck = Vec::new();
        assert_eq!(continue_from(&mut stuck, vec![at(10, 0)], 10, 1_000), None, "no progress, no loop");
    }

    /// The plant's one-trade tick bar is stamped with its open and its
    /// close, and the first of a replay opens at the second asked from:
    /// the close is the trade's time.
    #[test]
    fn a_tick_bar_is_timed_by_its_close() {
        let mut bar = rithmic_rs::rti::ResponseTickBarReplay::default();
        bar.close_price = Some(6_000.25);
        bar.volume = Some(3);
        bar.data_bar_ssboe = vec![1_700_000_000, 1_700_000_007];
        bar.data_bar_usecs = vec![0, 125];
        assert_eq!(replayed_trade(&bar).unwrap().at_nanos, 1_700_000_007_000_125_000);
    }

    /// A tick bar as the plant sends one, for a trade at `at_nanos`.
    fn tick_bar(at_nanos: i64, size: u64, bought: bool) -> rithmic_rs::rti::ResponseTickBarReplay {
        let mut bar = rithmic_rs::rti::ResponseTickBarReplay::default();
        bar.close_price = Some(6_000.0);
        bar.volume = Some(size);
        bar.bid_volume = Some(if bought { size } else { 0 });
        bar.ask_volume = Some(if bought { 0 } else { size });
        let (seconds, micros) = (at_nanos.div_euclid(1_000_000_000), at_nanos.rem_euclid(1_000_000_000) / 1_000);
        bar.data_bar_ssboe = vec![seconds as i32, seconds as i32];
        bar.data_bar_usecs = vec![micros as i32, micros as i32];
        bar
    }

    /// A day of trades, one every `every` seconds, sized by their second:
    /// a plant that answers any window of it, its end second included, and
    /// times out on any window longer than `patience` seconds.
    struct History {
        trades: Vec<rithmic_rs::rti::ResponseTickBarReplay>,
        patience: i64,
        asked: Vec<(i64, i64)>,
    }

    impl History {
        fn new(from: i64, to: i64, every: i64, patience: i64) -> History {
            let trades = (from..to)
                .step_by(every as usize)
                .map(|second| tick_bar(second * 1_000_000_000 + 500_000, (second % 97) as u64 + 1, second % 2 == 0))
                .collect();
            History { trades, patience, asked: Vec::new() }
        }

        fn replay(&mut self, since: i64, until: i64) -> Result<Vec<Trade>, Error> {
            self.asked.push((since, until));
            if until - since > self.patience {
                return Err(Error::Timeout);
            }
            Ok(self
                .trades
                .iter()
                .filter_map(replayed_trade)
                .filter(|trade| (since * 1_000_000_000..(until + 1) * 1_000_000_000).contains(&trade.at_nanos))
                .collect())
        }
    }

    /// A day of ES is never asked for in one request, which ran past the
    /// time a replay is given and came back as nothing: it is asked for a
    /// piece at a time, oldest first, and every trade comes back once, in
    /// order, with its side.
    #[test]
    fn a_day_of_trades_is_asked_for_a_piece_at_a_time() {
        let (from, to) = (1_700_000_000, 1_700_000_000 + 23 * 3_600);
        let mut plant = History::new(from, to, 7, i64::MAX);
        let trades = trades_in(from, to, TRADES_PIECE, |a, b| plant.replay(a, b)).unwrap();
        let expected: Vec<Trade> = History::new(from, to, 7, i64::MAX).trades.iter().filter_map(replayed_trade).collect();
        assert_eq!(trades.len(), expected.len());
        assert_eq!(trades, expected, "every trade once, oldest first");
        assert!(trades.iter().any(|t| t.aggressor == Some(Side::Buy)) && trades.iter().any(|t| t.aggressor == Some(Side::Sell)));
        assert!(plant.asked.iter().all(|(a, b)| b - a <= TRADES_PIECE), "{:?}", plant.asked);
        // 23 hours in half hours, each asked once more from its last trade
        // when that is short of its end: a quiet tail and a reply cut short
        // look the same.
        let pieces: Vec<(i64, i64)> = plant.asked.iter().filter(|(a, _)| (a - from) % TRADES_PIECE == 0).copied().collect();
        assert_eq!(pieces.len(), 46, "{pieces:?}");
        assert!(pieces.windows(2).all(|w| w[0].1 == w[1].0), "back to back, oldest first");
        assert!(plant.asked.len() <= 2 * 46);
    }

    /// A piece the plant takes too long over is asked again in halves,
    /// down to a minute; a minute it still cannot answer is the answer.
    #[test]
    fn a_piece_that_times_out_is_asked_again_in_halves() {
        let (from, to) = (1_700_000_000, 1_700_000_000 + 3_600);
        let mut plant = History::new(from, to, 3, 450);
        let trades = trades_in(from, to, TRADES_PIECE, |a, b| plant.replay(a, b)).unwrap();
        let expected: Vec<Trade> = History::new(from, to, 3, 450).trades.iter().filter_map(replayed_trade).collect();
        assert_eq!(trades, expected);
        assert!(plant.asked.iter().any(|(a, b)| b - a <= 450), "split: {:?}", plant.asked);

        let mut hopeless = History::new(from, to, 3, 10);
        let failed = trades_in(from, to, TRADES_PIECE, |a, b| hopeless.replay(a, b));
        assert!(matches!(failed, Err(Error::Timeout)), "{failed:?}");
        assert!(hopeless.asked.iter().all(|(a, b)| b - a >= TRADES_SMALLEST / 2), "never below a minute: {:?}", hopeless.asked);

        let refused = trades_in(from, to, TRADES_PIECE, |_, _| Err(Error::Rejected("no permission".into())));
        assert!(matches!(refused, Err(Error::Rejected(_))), "anything else is the answer at once");
    }

    /// A piece the plant ends short of its end, as some servers do at half
    /// a million trades, goes on from the last second it reached.
    #[test]
    fn a_piece_cut_short_goes_on_where_it_stopped() {
        let (from, to) = (1_700_000_000, 1_700_000_000 + 1_800);
        let mut plant = History::new(from, to, 1, i64::MAX);
        let mut calls = 0;
        let trades = trades_in(from, to, TRADES_PIECE, |a, b| {
            calls += 1;
            let mut got = plant.replay(a, b)?;
            got.truncate(500);
            Ok(got)
        })
        .unwrap();
        assert_eq!(trades.len(), 1_800);
        assert!(calls > 3, "{calls}");
    }

    #[test]
    fn dates_go_both_ways() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_760), (2026, 11, 3));
        assert_eq!(date_start(20261103), Some(20_760 * 86_400));
        assert_eq!(date_number(20_760 * 86_400 + 3_600), 20261103);
        assert_eq!(date_start(20261340), None);
    }

    /// Rithmic Test answers "enabled" for each of CME, CBOT, NYMEX and
    /// COMEX; anything else is a no.
    #[test]
    fn an_entitlement_is_granted_only_when_it_says_so() {
        assert!(granted("enabled"));
        assert!(granted(" Enabled "));
        assert!(!granted("disabled"));
        assert!(!granted(""));
        assert!(!granted("pending"));
    }

    #[test]
    fn a_contract_is_a_root_a_month_and_a_year() {
        assert!(is_contract("ES", "ESZ6"));
        assert!(is_contract("CL", "CLF30"));
        assert!(!is_contract("GC", "GC"));
        assert!(!is_contract("ES", "ESZ"));
        assert!(!is_contract("ES", "ESA6"));
        assert!(!is_contract("ES", "ESZ6 C5000"));
        assert!(!is_contract("M", "MESZ6"));
    }

    /// Reference data says a contract's tick, point value and currency, a
    /// zero or an empty field being nothing said, and is passed on once heard.
    #[test]
    fn reference_data_is_read_and_passed_on() {
        let mut data = ResponseReferenceData::default();
        data.min_qprice_change = Some(0.25);
        data.single_point_value = Some(50.0);
        data.currency = Some("USD".into());
        let said = Reference::of(&data);
        assert_eq!(said, Reference { tick: Some(0.25), point: Some(50.0), currency: Some("USD".into()) });
        data.single_point_value = Some(0.0);
        data.currency = Some(String::new());
        assert_eq!(Reference::of(&data), Reference { tick: Some(0.25), point: None, currency: None });

        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        on_reference(move |contract, exchange, said| {
            into.lock().unwrap().push((contract.to_string(), exchange.to_string(), said.clone()));
        });
        assert!(!referenced("REFZ6", "CME"));
        heard_reference("REFZ6", "CME", said.clone());
        assert!(referenced("REFZ6", "CME"), "asked once");
        assert!(!referenced("REFZ6", "CBOT"));
        assert!(heard.lock().unwrap().contains(&("REFZ6".to_string(), "CME".to_string(), said)));
    }

    /// A contract's price limits as pushed: a snapshot sets both, an update
    /// replaces what it carries, and a cleared limit is no longer known.
    #[test]
    fn price_limits_follow_what_is_pushed() {
        let pushed = |high: Option<f64>, low: Option<f64>, present: u32, cleared: u32| {
            let mut heard = OrderPriceLimits::default();
            heard.symbol = Some("LIMZ6".into());
            heard.exchange = Some("CME".into());
            heard.high_price_limit = high;
            heard.low_price_limit = low;
            heard.presence_bits = Some(present);
            heard.clear_bits = Some(cleared);
            heard_limits(&heard);
        };
        assert_eq!(price_limits("LIMZ6", "CME"), (None, None), "nothing heard");
        pushed(Some(8_189.0), Some(7_117.0), 3, 0);
        assert_eq!(price_limits("LIMZ6", "CME"), (Some(7_117.0), Some(8_189.0)));
        pushed(Some(8_200.0), None, 1, 0);
        assert_eq!(price_limits("LIMZ6", "CME"), (Some(7_117.0), Some(8_200.0)), "the low kept");
        pushed(None, None, 0, 2);
        assert_eq!(price_limits("LIMZ6", "CME"), (None, Some(8_200.0)), "the low cleared");
        assert_eq!(price_limits("LIMZ6", "CBOT"), (None, None), "another exchange's is its own");
    }

    /// The nearest to expiring trades now, until the roll a week before it
    /// expires, and then the next one does.
    #[test]
    fn the_front_month_rolls_a_week_before_it_expires() {
        let day = 86_400;
        // Days 100, 10 and 190 of 1970.
        let listed = vec![
            ("ESH7".to_string(), (1970, 4, 11)),
            ("ESZ6".to_string(), (1970, 1, 11)),
            ("ESM7".to_string(), (1970, 7, 10)),
        ];
        assert_eq!(expiry_start((1970, 7, 10)), 190 * day);
        assert_eq!(nearest(&listed, 0).as_deref(), Some("ESZ6"));
        assert_eq!(nearest(&listed, 3 * day).as_deref(), Some("ESH7"));
        assert_eq!(nearest(&listed, 200 * day), None);
        assert_eq!(expiry(20261218), Some((2026, 12, 18)));
        assert_eq!(expiry(20261340), None);
    }

    /// A pushed roll names the root as the request did and the contract as
    /// its trading symbol; read either way round, and against the roots
    /// asked about, the longest first, when it names only the contract.
    #[test]
    fn a_pushed_roll_is_read_against_the_roots_asked_about() {
        let roots = vec!["ES".to_string(), "MES".to_string()];
        let update = |symbol: &str, trading: Option<&str>| {
            let mut update = FrontMonthContractUpdate::default();
            update.symbol = Some(symbol.into());
            update.trading_symbol = trading.map(str::to_string);
            update
        };
        let roll = |symbol, trading| roll_of(&update(symbol, trading), &roots);
        assert_eq!(roll("ES", Some("ESH7")), Some(("ES".into(), "ESH7".into())));
        assert_eq!(roll("ESH7", Some("ES")), Some(("ES".into(), "ESH7".into())), "either way round");
        assert_eq!(roll("MESH7", None), Some(("MES".into(), "MESH7".into())), "the longest root it spells");
        assert_eq!(roll("ESH7", None), Some(("ES".into(), "ESH7".into())));
        assert_eq!(roll("ES", None), None, "no contract named");
        assert_eq!(roll("NQ", Some("NQH7")), None, "not a root asked about");
        assert_eq!(roll("ES", Some("ESH7 C5000")), None, "not a contract");
    }

    /// A roll pushed for a root moves every watch on its front month to the
    /// new contract, which each hears, and lets the old contract go once
    /// nothing watches it: a watch on that very contract stays on it, and
    /// a watch on another root's front month is untouched.
    #[tokio::test]
    async fn a_pushed_roll_moves_the_watches_on_a_front_month_and_not_those_on_a_contract() {
        let fake = Fake::default();
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();

        watch_root(&mut supervisor, &mut subscriptions, 1, "RLA", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        watch_root(&mut supervisor, &mut subscriptions, 2, "RLA", &heard);
        watch_contract(&mut supervisor, &mut subscriptions, 3, "RLAZ6", &heard);
        watch_root(&mut supervisor, &mut subscriptions, 4, "RLB", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.subscribes.lock().unwrap().as_slice(), &["RLAZ6", "RLBZ6"]);
        assert_eq!(heard.lock().unwrap().len(), 4, "all four are watching");
        heard.lock().unwrap().clear();

        supervisor.rolled("RLA", "CME", "RLAH7", &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.subscribes.lock().unwrap().as_slice(), &["RLAZ6", "RLBZ6", "RLAH7"], "subscribed once");
        assert!(fake.unsubscribes.lock().unwrap().is_empty(), "RLAZ6 is still watched by itself");
        let mut moved: Vec<(u64, Live)> = heard.lock().unwrap().clone();
        moved.sort_by_key(|(id, _)| *id);
        let watching = |contract: &str| Live::Watching { contract: contract.into() };
        assert_eq!(moved, vec![(1, watching("RLAH7")), (2, watching("RLAH7"))]);
        assert_eq!(supervisor.fronts.get("RLA", "CME").as_deref(), Some("RLAH7"));
        assert_eq!(found_front_month("RLA", "CME"), Some(("RLAH7".into(), true)), "fresh for the trading half");

        // A trade on each goes to whoever is on it now.
        heard.lock().unwrap().clear();
        supervisor.deliver("RLAZ6", "CME", Live::Trade(print(1)));
        supervisor.deliver("RLAH7", "CME", Live::Trade(print(2)));
        let mut trades: Vec<(u64, i64)> =
            heard.lock().unwrap().iter().map(|(id, live)| (*id, match live { Live::Trade(t) => t.at_nanos, _ => 0 })).collect();
        trades.sort();
        assert_eq!(trades, vec![(1, 2_000_000_000), (2, 2_000_000_000), (3, 1_000_000_000)]);

        // The contract watch goes: nothing is on RLAZ6 any more.
        supervisor.end(3, &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.unsubscribes.lock().unwrap().as_slice(), &["RLAZ6"]);

        // And a roll nothing else holds lets the old contract go at once.
        supervisor.rolled("RLA", "CME", "RLAM7", &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.subscribes.lock().unwrap().as_slice(), &["RLAZ6", "RLBZ6", "RLAH7", "RLAM7"]);
        assert_eq!(fake.unsubscribes.lock().unwrap().as_slice(), &["RLAZ6", "RLAH7"]);
        supervisor.deliver("RLBZ6", "CME", Live::Trade(print(3)));
        let nq = heard.lock().unwrap().iter().filter(|(id, _)| *id == 4).count();
        assert_eq!(nq, 1, "RLB heard its trade and nothing of RLA's rolls");
    }

    /// A roll pushed while the old contract is still being subscribed moves
    /// the watch before it is told anything, and the old subscribe, answered
    /// to nobody, is let go.
    #[tokio::test]
    async fn a_roll_during_a_subscribe_moves_the_watch_before_it_hears() {
        let fake = Fake::default();
        fake.slow.lock().unwrap().insert("RSZ6".into());
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();
        watch_root(&mut supervisor, &mut subscriptions, 1, "RS", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert!(subscriptions.subscribing.contains_key(&("RSZ6".into(), "CME".into())), "the subscribe is out");

        supervisor.rolled("RS", "CME", "RSH7", &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(heard.lock().unwrap().as_slice(), &[(1, Live::Watching { contract: "RSH7".into() })]);
        fake.gate.add_permits(1);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.unsubscribes.lock().unwrap().as_slice(), &["RSZ6"], "let go once it answered");
        assert_eq!(heard.lock().unwrap().len(), 1, "never told of the old one");
    }

    /// Whoever listens for front months hears one found, and the roll that
    /// replaces it, and nothing when it is found again unchanged.
    #[tokio::test]
    async fn listeners_hear_a_front_month_found_and_rolled() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        on_front_month(move |root, exchange, contract| {
            if root == "LSN" {
                into.lock().unwrap().push((exchange.to_string(), contract.to_string()));
            }
        });
        let fake = Fake::default();
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let sinks: Heard = Arc::default();
        watch_root(&mut supervisor, &mut subscriptions, 1, "LSN", &sinks);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(heard.lock().unwrap().as_slice(), &[("CME".to_string(), "LSNZ6".to_string())]);

        supervisor.rolled("LSN", "CME", "LSNH7", &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        supervisor.rolled("LSN", "CME", "LSNH7", &mut subscriptions);
        let told: Vec<String> = heard.lock().unwrap().iter().map(|(_, contract)| contract.clone()).collect();
        assert_eq!(told, vec!["LSNZ6", "LSNH7"], "the roll once");
    }

    /// When the plant will not say which contract is the front month, the
    /// chooser installed above names it from the listing; one that leaves
    /// the choice open gets the nearest to expire.
    #[tokio::test]
    async fn the_chooser_names_the_front_month_when_the_plant_will_not() {
        let listing = vec![("CHZ6".to_string(), (2099, 12, 18)), ("CHH7".to_string(), (2100, 3, 19))];
        let handed = Arc::new(Mutex::new(Vec::new()));
        let into = handed.clone();
        choose_front_month_with(move |root, exchange, listed| {
            into.lock().unwrap().push((root.to_string(), exchange.to_string(), listed.to_vec()));
            (root == "CH").then(|| "CHH7".to_string())
        });
        let fake = Fake::default();
        fake.unknown.lock().unwrap().insert("CH".into(), listing.clone());
        fake.unknown.lock().unwrap().insert("NC".into(), listing.iter().map(|(s, e)| (s.replace("CH", "NC"), *e)).collect());
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();

        watch_root(&mut supervisor, &mut subscriptions, 1, "CH", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(heard.lock().unwrap().as_slice(), &[(1, Live::Watching { contract: "CHH7".into() })]);
        assert_eq!(handed.lock().unwrap().as_slice(), &[("CH".to_string(), "CME".to_string(), listing)]);
        assert_eq!(found_front_month("CH", "CME"), Some(("CHH7".into(), true)));

        watch_root(&mut supervisor, &mut subscriptions, 2, "NC", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(heard.lock().unwrap()[1], (2, Live::Watching { contract: "NCZ6".into() }), "the nearest, left to the crate");
    }

    /// A watch on a contract subscribes to it and nothing else: no front
    /// month is asked, and it hears `Watching` with the contract it named.
    #[tokio::test]
    async fn a_watch_on_a_contract_never_asks_the_front_month() {
        let fake = Fake::default();
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();
        watch_contract(&mut supervisor, &mut subscriptions, 1, "ESM7", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(heard.lock().unwrap().as_slice(), &[(1, Live::Watching { contract: "ESM7".into() })]);
        assert_eq!(fake.subscribes.lock().unwrap().as_slice(), &["ESM7"]);
        assert!(fake.asked.lock().unwrap().is_empty(), "nothing asked");
        assert!(subscriptions.resolving.is_empty());
        supervisor.end(1, &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.unsubscribes.lock().unwrap().as_slice(), &["ESM7"]);
    }

    #[test]
    fn no_error_carries_a_password() {
        // Every constructor of an error here is built from Rithmic's words
        // or this crate's; none takes a login. What a refusal looks like:
        let login = Credentials {
            user: "someone".into(),
            password: "secret".into(),
            system: crate::TEST_SYSTEM.into(),
            url: crate::TEST_URL.into(),
        };
        let refused = signed_in("order", &login, Err(Error::Rejected("permission denied".into()))).unwrap_err();
        assert_eq!(refused, Error::Refused("permission denied".into()));
        assert_eq!(refused.to_string(), "Rithmic refused the login: permission denied");
    }

    /// A ticker plant that answers a front month at once, the December
    /// contract, except for a root in `unknown`, whose contracts it lists
    /// instead as Rithmic Test does. A contract named in `slow` is
    /// subscribed, and a root named there answered, only when the test
    /// lets it through the gate.
    #[derive(Clone)]
    pub(crate) struct Fake {
        pub(crate) slow: Arc<Mutex<HashSet<String>>>,
        pub(crate) gate: Arc<tokio::sync::Semaphore>,
        unknown: Arc<Mutex<HashMap<String, Listing>>>,
        /// The roots whose front month was asked, in order.
        pub(crate) asked: Arc<Mutex<Vec<String>>>,
        pub(crate) subscribes: Arc<Mutex<Vec<String>>>,
        pub(crate) unsubscribes: Arc<Mutex<Vec<String>>>,
        pub(crate) bars_reply: Arc<Mutex<Vec<Bar>>>,
        pub(crate) trades_reply: Arc<Mutex<Vec<Trade>>>,
    }

    impl Fake {
        pub(crate) fn listed_for(&self, root: &str) -> Vec<(String, Expiry)> {
            self.unknown.lock().unwrap().get(root).cloned().unwrap_or_else(|| vec![(format!("{root}Z6"), (2026, 12, 18))])
        }

        pub(crate) fn bars_for(&self, _contract: &str, _period: Period, _from: i64, _to: i64) -> Vec<Bar> {
            self.bars_reply.lock().unwrap().clone()
        }

        pub(crate) fn ladders_for(&self, _contract: &str, _from: i64, _to: i64) -> Vec<LadderMinute> {
            Vec::new()
        }

        pub(crate) fn trades_for(&self, _contract: &str, _from: i64, _to: i64) -> Vec<Trade> {
            self.trades_reply.lock().unwrap().clone()
        }
    }

    impl Plant for Fake {
        async fn front_month(&self, root: String, exchange: String) -> Result<String, Error> {
            self.asked.lock().unwrap().push(root.clone());
            let slow = self.slow.lock().unwrap().contains(&root);
            if slow {
                self.gate.acquire().await.unwrap().forget();
            }
            let listed = self.unknown.lock().unwrap().get(&root).cloned();
            match listed {
                Some(listed) => chosen(&root, &exchange, &listed),
                None => Ok(format!("{root}Z6")),
            }
        }

        async fn subscribe(&self, contract: String, _exchange: String) -> Result<(), Error> {
            self.subscribes.lock().unwrap().push(contract.clone());
            let slow = self.slow.lock().unwrap().contains(&contract);
            if slow {
                self.gate.acquire().await.unwrap().forget();
            }
            Ok(())
        }

        async fn unsubscribe(&self, contract: String, _exchange: String) {
            self.unsubscribes.lock().unwrap().push(contract);
        }
    }

    impl Default for Fake {
        fn default() -> Fake {
            Fake {
                slow: Arc::default(),
                gate: Arc::new(tokio::sync::Semaphore::new(0)),
                unknown: Arc::default(),
                asked: Arc::default(),
                subscribes: Arc::default(),
                unsubscribes: Arc::default(),
                bars_reply: Arc::default(),
                trades_reply: Arc::default(),
            }
        }
    }

    type Heard = Arc<Mutex<Vec<(u64, Live)>>>;
    type Listing = Vec<(String, Expiry)>;

    fn supervisor() -> Watches {
        Watches::new(watch::channel((0, State::Connecting)).0, Arc::new(Fronts::default()))
    }

    fn watch_root(supervisor: &mut Watches, subscriptions: &mut Subscriptions<Fake>, id: u64, root: &str, heard: &Heard) {
        watch_subject(supervisor, subscriptions, id, Subject::Front { root: root.into() }, heard);
    }

    fn watch_contract(
        supervisor: &mut Watches,
        subscriptions: &mut Subscriptions<Fake>,
        id: u64,
        contract: &str,
        heard: &Heard,
    ) {
        watch_subject(supervisor, subscriptions, id, Subject::Contract { contract: contract.into() }, heard);
    }

    fn watch_subject(
        supervisor: &mut Watches,
        subscriptions: &mut Subscriptions<Fake>,
        id: u64,
        subject: Subject,
        heard: &Heard,
    ) {
        let heard = heard.clone();
        let sink: Sink = Arc::new(move |live| heard.lock().unwrap().push((id, live)));
        supervisor.watched.insert(id, Watched::new(Owner::Local, subject, "CME".into(), sink, false));
        supervisor.begin(id, subscriptions);
    }

    /// Take the plant's next answer, as the session's loop would.
    async fn settle_next(supervisor: &mut Watches, subscriptions: &mut Subscriptions<Fake>) {
        let settled = tokio::time::timeout(Duration::from_secs(5), subscriptions.settled.recv())
            .await
            .expect("an answer")
            .expect("the channel is open");
        supervisor.settle(settled, subscriptions);
    }

    fn print(seconds: i64) -> Trade {
        Trade { price: 7_625.0, size: 1, aggressor: None, at_nanos: seconds * 1_000_000_000 }
    }

    /// Opening a chart on a contract the session has not subscribed to
    /// takes a round trip or two to the plant, and the contracts already
    /// watched go on hearing their trades all the while.
    #[tokio::test]
    async fn subscribing_to_a_contract_does_not_hold_back_the_trades_of_another() {
        let fake = Fake::default();
        fake.slow.lock().unwrap().insert("NQZ6".into());
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();

        watch_root(&mut supervisor, &mut subscriptions, 1, "ES", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(heard.lock().unwrap().as_slice(), &[(1, Live::Watching { contract: "ESZ6".into() })]);

        // NQ's front month is answered, and its subscribe is held up.
        watch_root(&mut supervisor, &mut subscriptions, 2, "NQ", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        let pending = tokio::time::timeout(Duration::from_millis(50), subscriptions.settled.recv()).await;
        assert!(pending.is_err(), "the subscribe to NQZ6 is still out");
        assert_eq!(fake.subscribes.lock().unwrap().as_slice(), &["ESZ6", "NQZ6"]);

        for second in 0..3 {
            supervisor.deliver("ESZ6", "CME", Live::Trade(print(second)));
        }
        let trades = heard.lock().unwrap().iter().filter(|(id, live)| *id == 1 && matches!(live, Live::Trade(_))).count();
        assert_eq!(trades, 3, "ES trades arrive while NQ is being subscribed");
        assert!(heard.lock().unwrap().iter().all(|(id, _)| *id == 1), "NQ hears nothing yet");

        fake.gate.add_permits(1);
        settle_next(&mut supervisor, &mut subscriptions).await;
        supervisor.deliver("NQZ6", "CME", Live::Trade(print(10)));
        let nq: Vec<Live> = heard.lock().unwrap().iter().filter(|(id, _)| *id == 2).map(|(_, l)| l.clone()).collect();
        assert_eq!(nq, vec![Live::Watching { contract: "NQZ6".into() }, Live::Trade(print(10))]);
    }

    /// A subscription opens with the last trade before it, which is told
    /// apart from the trades after it: the market's price until it trades
    /// again, already in a finished bar the history plant gives.
    #[tokio::test]
    async fn the_trade_a_subscription_opens_with_is_the_last_one() {
        let fake = Fake::default();
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();
        watch_root(&mut supervisor, &mut subscriptions, 1, "ES", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;

        let mut opening = LastTrade::default();
        opening.symbol = Some("ESZ6".into());
        opening.exchange = Some("CME".into());
        opening.trade_price = Some(7_653.25);
        opening.trade_size = Some(1);
        opening.ssboe = Some(1_793_818_562);
        opening.is_snapshot = Some(true);
        supervisor.trade(&opening);
        opening.is_snapshot = None;
        opening.trade_price = Some(7_653.5);
        supervisor.trade(&opening);
        let lives: Vec<Live> = heard.lock().unwrap().iter().skip(1).map(|(_, live)| live.clone()).collect();
        let at_nanos = 1_793_818_562 * 1_000_000_000;
        let trade = |price| Trade { price, size: 1, aggressor: None, at_nanos };
        assert_eq!(lives, vec![Live::Last(trade(7_653.25)), Live::Trade(trade(7_653.5))]);
    }

    /// Two charts opened on one contract while it is being subscribed share
    /// one subscribe; a chart closed before its subscribe lands leaves
    /// nothing subscribed behind it.
    #[tokio::test]
    async fn a_contract_is_subscribed_once_and_let_go_when_nothing_waits_for_it() {
        let fake = Fake::default();
        fake.slow.lock().unwrap().insert("ESZ6".into());
        let mut subscriptions = Subscriptions::new(fake.clone());
        let mut supervisor = supervisor();
        let heard: Heard = Arc::default();

        watch_root(&mut supervisor, &mut subscriptions, 1, "ES", &heard);
        watch_root(&mut supervisor, &mut subscriptions, 2, "ES", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        fake.gate.add_permits(1);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.subscribes.lock().unwrap().as_slice(), &["ESZ6"]);
        assert_eq!(heard.lock().unwrap().len(), 2, "both are watching");

        // Another root, closed before its subscribe answers.
        fake.slow.lock().unwrap().insert("NQZ6".into());
        watch_root(&mut supervisor, &mut subscriptions, 3, "NQ", &heard);
        settle_next(&mut supervisor, &mut subscriptions).await;
        supervisor.end(3, &mut subscriptions);
        fake.gate.add_permits(1);
        settle_next(&mut supervisor, &mut subscriptions).await;
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.unsubscribes.lock().unwrap().as_slice(), &["NQZ6"]);
        assert!(heard.lock().unwrap().iter().all(|(id, _)| *id != 3));

        supervisor.end(1, &mut subscriptions);
        assert_eq!(fake.unsubscribes.lock().unwrap().len(), 1, "ES still has a watch");
        supervisor.end(2, &mut subscriptions);
        settle_next(&mut supervisor, &mut subscriptions).await;
        assert_eq!(fake.unsubscribes.lock().unwrap().as_slice(), &["NQZ6", "ESZ6"]);
    }
}
