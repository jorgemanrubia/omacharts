//! A trading session: the login's accounts, what they hold and have
//! working, and the orders placed, moved and cancelled through it.
//!
//! What the gateway pushes is folded into one [`Book`] by the thread that
//! reads, and a [`Pulse`] says so; nothing polls. Whatever has to ask and
//! wait does so on a second thread, so a fill is never behind a question.
//!
//! **An order is never sent twice.** A drop is said, the connection
//! brought back, and everything asked for again before [`Pulse::Back`];
//! nothing placed is resent.
//!
//! **A position moves with its fills.** The gateway goes on telling the
//! position from before a fill for a second or two after it, so a fill
//! moves it here at once, and the old number is not taken back meanwhile.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak, mpsc};
use std::time::{Duration, Instant};

use crate::client::{self, Client, Event};
use crate::market::{self, Kind, Listed, listed};
use crate::symbols::Instrument;
use crate::wire::{Body, Fields, Message};
use crate::{Endpoint, Error};

pub(crate) use crate::link::{CANCEL, PLACE};
pub(crate) const OPEN_ORDERS: u32 = 5;
pub(crate) const EXECUTIONS: u32 = 7;
const AUTO_OPEN: u32 = 15;
pub(crate) const ALL_OPEN_ORDERS: u32 = 16;
pub(crate) const POSITIONS: u32 = 61;
pub(crate) const SUMMARY: u32 = 62;
pub(crate) const PNL: u32 = 92;
pub(crate) const PNL_SINGLE: u32 = 94;
const CANCEL_PNL_SINGLE: u32 = 95;

pub(crate) const STATUS: u32 = 3;
pub(crate) const OPEN_ORDER: u32 = 5;
pub(crate) const EXECUTION: u32 = 11;
pub(crate) const OPEN_END: u32 = 53;
pub(crate) const EXECUTIONS_END: u32 = 55;
pub(crate) const POSITION: u32 = 61;
pub(crate) const POSITIONS_END: u32 = 62;
pub(crate) const SUMMARY_ROW: u32 = 63;
pub(crate) const SUMMARY_END: u32 = 64;
pub(crate) const PNL_IS: u32 = 94;
pub(crate) const PNL_SINGLE_IS: u32 = 95;

/// The client that also hears and may change the orders typed into TWS.
const MASTER: i32 = 0;
/// The numbers tried after it, when another program is that one.
const OTHERS: std::ops::Range<i32> = 7620..7630;

const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(10);
/// Wait passively for unsolicited `openOrder`/`orderStatus` acks on newly
/// placed orders before asking `OPEN_ORDERS` to reconcile any silent leg.
#[cfg(not(any(test, feature = "fake")))]
const PLACE_QUIET: Duration = Duration::from_secs(4);
#[cfg(any(test, feature = "fake"))]
const PLACE_QUIET: Duration = Duration::from_millis(150);
#[cfg(not(any(test, feature = "fake")))]
const PLACE_RECONCILE: Duration = Duration::from_secs(6);
#[cfg(any(test, feature = "fake"))]
const PLACE_RECONCILE: Duration = Duration::from_millis(250);
const BACKOFF: Duration = Duration::from_millis(500);
const BACKOFF_CAP: Duration = Duration::from_secs(5);
/// How long the gateway may go on telling a position from before a fill.
#[cfg(not(any(test, feature = "fake")))]
const STALE: Duration = Duration::from_secs(4);
#[cfg(any(test, feature = "fake"))]
const STALE: Duration = Duration::from_millis(300);
/// How long to wait after a position moves before asking IB for all working
/// orders, so multi-leg brackets and immediate exit moves settle into one
/// listing.
#[cfg(not(any(test, feature = "fake")))]
const OTHER_ORDERS: Duration = Duration::from_millis(800);
#[cfg(any(test, feature = "fake"))]
const OTHER_ORDERS: Duration = Duration::from_millis(60);
/// One follow-up order listing after a position move, catching exits placed
/// or cancelled (or still in `PendingCancel`) slightly after the first listing.
#[cfg(not(any(test, feature = "fake")))]
const OTHER_ORDERS_FOLLOWUP: Duration = Duration::from_secs(4);
#[cfg(any(test, feature = "fake"))]
const OTHER_ORDERS_FOLLOWUP: Duration = Duration::from_millis(120);
/// How long a flatten waits for its cancels before it closes what is left.
const CANCELS: Duration = Duration::from_secs(2);
const FILLS_KEPT: usize = 1000;

const MONEY: &str = "NetLiquidation,TotalCashValue,AvailableFunds,MaintMarginReq";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Buy => "BUY",
            Side::Sell => "SELL",
        }
    }

    fn of(name: &str) -> Side {
        // SELL, SSHORT, and an execution's SLD.
        match name.starts_with('S') {
            true => Side::Sell,
            false => Side::Buy,
        }
    }

    fn signed(self, qty: f64) -> f64 {
        match self {
            Side::Buy => qty,
            Side::Sell => -qty,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderKind {
    Market,
    Limit,
    /// At the market once the price is reached.
    Stop,
    /// One this crate places none of, by IB's name: `TRAIL`, `STP LMT`.
    Other(String),
}

impl OrderKind {
    fn name(&self) -> &str {
        match self {
            OrderKind::Market => "MKT",
            OrderKind::Limit => "LMT",
            OrderKind::Stop => "STP",
            OrderKind::Other(name) => name,
        }
    }

    fn of(name: &str) -> OrderKind {
        match name {
            "MKT" => OrderKind::Market,
            "LMT" => OrderKind::Limit,
            "STP" => OrderKind::Stop,
            other => OrderKind::Other(other.to_string()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeInForce {
    #[default]
    Day,
    GoodTillCancelled,
}

/// An order to place.
#[derive(Clone, Debug, PartialEq)]
pub struct NewOrder {
    pub account: String,
    /// The contract, as [`crate::Market::listed`] or a position gave it.
    pub contract: Listed,
    pub side: Side,
    pub qty: f64,
    pub kind: OrderKind,
    /// The limit, or the stop's trigger, as quoted.
    pub price: Option<f64>,
    pub time_in_force: TimeInForce,
    /// Free text that comes back with the order.
    pub tag: String,
}

/// Where an order stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Sent, and not yet taken.
    Pending,
    Working,
    Filled,
    Cancelled,
    /// Refused, in the gateway's words.
    Rejected(String),
}

impl Stage {
    pub fn working(&self) -> bool {
        matches!(self, Stage::Pending | Stage::Working)
    }

    fn of(status: &str) -> Option<Stage> {
        Some(match status {
            "PendingSubmit" | "ApiPending" => Stage::Pending,
            "PreSubmitted" | "Submitted" | "PendingCancel" => Stage::Working,
            "Filled" => Stage::Filled,
            "Cancelled" | "ApiCancelled" => Stage::Cancelled,
            "Inactive" => Stage::Rejected("the order is inactive".into()),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    /// IB's permanent number for it, the same whoever asks and whenever.
    pub id: String,
    pub account: String,
    pub contract: Listed,
    pub side: Side,
    pub qty: f64,
    pub filled: f64,
    pub kind: OrderKind,
    pub price: Option<f64>,
    pub avg_fill_price: Option<f64>,
    pub stage: Stage,
    pub tag: String,
    /// What it cancels, and is cancelled by.
    pub group: String,
    /// Can this session move and cancel it? Not one placed by another
    /// program, which IB lets nobody else touch.
    pub ours: bool,
    /// When it was last heard of, in unix seconds.
    pub at: i64,
    number: i64,
    parent: i64,
    tif: String,
    /// The order as IB sent it, for sending it back moved.
    limit: Option<f64>,
    aux: Option<f64>,
    group_kind: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub account: String,
    pub contract: Listed,
    /// Positive long, negative short.
    pub qty: f64,
    /// As quoted, with commissions in it, as IB counts it.
    pub avg_price: Option<f64>,
    pub open_pnl: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub id: String,
    /// The order's.
    pub order: String,
    pub account: String,
    pub contract: Listed,
    pub side: Side,
    pub qty: f64,
    pub price: f64,
    /// `20261224 05:22:54 US/Central`: the exchange's or the gateway's
    /// clock, whose zone is in the words.
    pub time: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Balance {
    pub account: String,
    pub currency: String,
    /// What the account is worth, positions and all.
    pub net: Option<f64>,
    pub cash: Option<f64>,
    pub available: Option<f64>,
    pub margin: Option<f64>,
    pub day_pnl: Option<f64>,
    pub open_pnl: Option<f64>,
}

/// Everything the session knows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub accounts: Vec<String>,
    pub balances: Vec<Balance>,
    pub positions: Vec<Position>,
    pub orders: Vec<Order>,
    /// Today's, oldest first.
    pub fills: Vec<Fill>,
    /// Asked for and answered in full since the last connect.
    pub synced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pulse {
    Moved,
    /// Dropped, and being brought back.
    Lost(Error),
    /// Back, with the book asked for afresh.
    Back,
}

/// What a position was opened at. Kept as it was told, since a contract's
/// units may come after its first fill.
#[derive(Clone, Copy, Debug)]
enum Cost {
    /// IB's average cost, which has the multiplier in it.
    Multiplied(f64),
    /// As quoted, from the fills.
    Quoted(f64),
}

impl Cost {
    fn quoted(self, point: f64) -> f64 {
        match self {
            Cost::Multiplied(cost) => cost / point,
            Cost::Quoted(price) => price,
        }
    }
}

/// A position as folded.
#[derive(Clone, Debug, Default)]
struct Held {
    qty: f64,
    cost: Option<Cost>,
    open_pnl: Option<f64>,
    /// The quantities it had before the fills just heard, not to be taken
    /// back from a late message.
    before: Vec<(f64, Instant)>,
    /// How far IB's position moved with no fill heard for it yet: the fill
    /// behind it is counted in already. IB tells either first.
    ahead: Option<(f64, Instant)>,
    /// The listing that last had it.
    round: u64,
}

impl Held {
    /// How much of a fill of `signed` the position has in it already.
    fn counted(&mut self, signed: f64) -> f64 {
        let Some((ahead, at)) = self.ahead.take().filter(|(_, at)| at.elapsed() < STALE) else { return 0.0 };
        if ahead.signum() != signed.signum() {
            self.ahead = Some((ahead, at));
            return 0.0;
        }
        let counted = signed.signum() * ahead.abs().min(signed.abs());
        self.ahead = Some((ahead - counted, at)).filter(|(left, _)| *left != 0.0);
        counted
    }
}

#[derive(Default)]
struct State {
    accounts: Vec<String>,
    money: HashMap<String, Balance>,
    held: HashMap<(String, i64), Held>,
    contracts: HashMap<i64, Listed>,
    /// Contracts whose details have been asked for.
    detailed: HashSet<i64>,
    orders: HashMap<i64, Order>,
    fills: Vec<Fill>,
    heard: HashSet<String>,
    /// What came of each order sent here and not yet answered, by number.
    answers: HashMap<i64, Option<Result<String, Error>>>,
    client: i32,
    round: u64,
    positions_told: u64,
    orders_told: u64,
    /// The orders of the listing being heard.
    listing: HashSet<i64>,
    synced: bool,
    syncing: bool,
    /// A position moved while a sync was in flight; re-list orders once done.
    orders_dirty: bool,
}

/// What the second thread is asked to do.
enum Job {
    /// Ask for a contract's tick and units.
    Detail(i64),
    /// Follow, or stop following, a position's profit.
    Follow(String, i64),
    /// Ask what is held once what is late has come, a fill just heard.
    Recount,
    /// Ask again for all working orders after another client moved a position.
    Orders,
    Return,
    Stop,
}

struct Inner {
    endpoint: Endpoint,
    state: Mutex<State>,
    moved: Condvar,
    client: Mutex<Option<Arc<Client>>>,
    jobs: Mutex<mpsc::Sender<Job>>,
    /// Serialises full syncs and order listings so `State::listing` is never
    /// shared by two concurrent listings.
    listing_lock: Mutex<()>,
    /// The profit followed for each position, by request.
    followed: Mutex<HashMap<(String, i64), i64>>,
    told: Box<dyn Fn(Pulse) + Send + Sync>,
    trouble: Mutex<Option<Error>>,
    found: Mutex<HashMap<Instrument, Vec<Listed>>>,
    /// The gateway is there, and IB's servers behind it are not: an order
    /// sent now would go nowhere, or go when nobody expects it.
    adrift: AtomicBool,
    over: AtomicBool,
}

/// A session. Dropping it ends it; what is working goes on working.
pub struct Trading {
    inner: Arc<Inner>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Is `code`, said of an order, only a remark? It is held until the open,
/// its time in force was filled in, it was cancelled as asked.
fn is_remark(code: i64) -> bool {
    matches!(code, 202 | 399 | 404 | 10349 | 2100..=2199)
}

impl Trading {
    /// Sign in, and ask for everything. Blocks until it has come.
    pub fn sign_in(endpoint: &Endpoint, told: impl Fn(Pulse) + Send + Sync + 'static) -> Result<Trading, Error> {
        Trading::start(endpoint, Box::new(told), None)
    }

    /// A session of a gateway that is not up, `why` being what was said of
    /// it: lost from the start, and signed in as soon as it is
    /// ([`Pulse::Back`]).
    pub fn awaiting(endpoint: &Endpoint, why: Error, told: impl Fn(Pulse) + Send + Sync + 'static) -> Result<Trading, Error> {
        Trading::start(endpoint, Box::new(told), Some(why))
    }

    fn start(endpoint: &Endpoint, told: Box<dyn Fn(Pulse) + Send + Sync>, down: Option<Error>) -> Result<Trading, Error> {
        let (jobs, queue) = mpsc::channel();
        let inner = Arc::new(Inner {
            endpoint: endpoint.clone(),
            state: Mutex::default(),
            moved: Condvar::new(),
            client: Mutex::default(),
            jobs: Mutex::new(jobs),
            listing_lock: Mutex::new(()),
            followed: Mutex::default(),
            told,
            trouble: Mutex::new(down.clone()),
            found: Mutex::default(),
            adrift: AtomicBool::new(false),
            over: AtomicBool::new(false),
        });
        let trading = Trading { inner: inner.clone() };
        if down.is_none() {
            inner.connect(std::iter::once(MASTER).chain(OTHERS))?;
        }
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("ibkr trading".into())
            .spawn(move || work(&weak, &queue))
            .map_err(|error| Error::Unreachable(error.to_string()))?;
        match down {
            None => inner.sync()?,
            Some(_) => inner.job(Job::Return),
        }
        Ok(trading)
    }

    pub fn accounts(&self) -> Vec<String> {
        lock(&self.inner.state).accounts.clone()
    }

    /// Why there is no connection now, while there is none.
    pub fn trouble(&self) -> Option<Error> {
        lock(&self.inner.trouble).clone()
    }

    /// What IB lists for `instrument`: a root's months, or the one thing.
    /// Asked of it once a session.
    pub fn listed(&self, instrument: &Instrument) -> Result<Vec<Listed>, Error> {
        if let Some(found) = lock(&self.inner.found).get(instrument) {
            return Ok(found.clone());
        }
        let found = market::look_up_instrument(&*self.inner.client()?, instrument)?;
        lock(&self.inner.found).insert(instrument.clone(), found.clone());
        Ok(found)
    }

    /// Wait until the order `id` has filled whole: its average price.
    /// `None` when it ends otherwise, or the session does.
    pub fn filled(&self, id: &str) -> Option<f64> {
        while !self.inner.over.load(Ordering::Acquire) {
            let outcome = self.inner.wait(Duration::from_secs(60), |state| {
                let order = state.orders.values().find(|order| order.id == id)?;
                match &order.stage {
                    Stage::Filled => order.avg_fill_price.map(Some),
                    stage if stage.working() => None,
                    _ => Some(None),
                }
            });
            if let Some(outcome) = outcome {
                return outcome;
            }
        }
        None
    }

    /// Ask again for everything the accounts hold and have working.
    pub fn refresh(&self) -> Result<(), Error> {
        self.inner.sync()
    }

    pub fn book(&self) -> Book {
        lock(&self.inner.state).book()
    }

    /// Place `order`, and wait for the gateway to take it. Its permanent
    /// number. [`Error::Timeout`] is no answer, not a no: it may be
    /// working.
    pub fn place(&self, order: &NewOrder) -> Result<String, Error> {
        self.inner.place(&[(order.clone(), Place::default())]).map(|mut ids| ids.remove(0))
    }

    /// Place orders of which one filled cancels the rest, a part filled
    /// taken off them.
    pub fn place_group(&self, orders: &[NewOrder]) -> Result<Vec<String>, Error> {
        let group = self.inner.group()?;
        let placed: Vec<_> =
            orders.iter().map(|order| (order.clone(), Place { group: group.clone(), ..Place::default() })).collect();
        self.inner.place(&placed)
    }

    /// Place `entry` with the exits that close it, held by IB and working
    /// from when it fills. Each pair of exits cancels the other. The ids:
    /// the entry's, then the exits' in order.
    pub fn place_bracket(&self, entry: &NewOrder, exits: &[Vec<NewOrder>]) -> Result<Vec<String>, Error> {
        let mut placed = vec![(entry.clone(), Place::default())];
        for pair in exits {
            let group = self.inner.group()?;
            placed.extend(pair.iter().map(|exit| (exit.clone(), Place { group: group.clone(), child: true })));
        }
        self.inner.place(&placed)
    }

    /// Move a working order to `price`, everything else as it was.
    pub fn modify(&self, id: &str, price: f64) -> Result<(), Error> {
        let mut order = self.working(id)?;
        match order.kind {
            OrderKind::Limit => order.limit = Some(price),
            OrderKind::Stop => order.aux = Some(price),
            _ => return Err(Error::Protocol(format!("an order of kind {} is not moved here", order.kind.name()))),
        }
        self.inner.client()?.ready()?;
        self.inner.send_order(order.number, &order.contract, &again(&order))
    }

    /// Cancel a working order, and wait until it is.
    pub fn cancel(&self, id: &str) -> Result<(), Error> {
        let order = self.working(id)?;
        let client = self.inner.client()?;
        client.ready()?;
        client.send(CANCEL, &Body::new().int(1, order.number))?;
        self.settled(&[order.number], ANSWER).then_some(()).ok_or(Error::Timeout)
    }

    /// Cancel what `account` has working, of `contract` alone when one is
    /// given, that this session may cancel. How many are working still.
    pub fn cancel_all(&self, account: &str, contract: Option<i64>, within: Duration) -> Result<usize, Error> {
        self.cancel_these(account, contract, within).map(|cancels| cancels.left)
    }

    /// [`Trading::cancel_all`], and what became of the cancels.
    fn cancel_these(&self, account: &str, contract: Option<i64>, within: Duration) -> Result<Cancels, Error> {
        let client = self.inner.client()?;
        let working = |state: &State| -> Vec<(i64, bool)> {
            let on = |order: &&Order| order.stage.working() && order.account == account && contract.is_none_or(|id| order.contract.id == id);
            state.orders.values().filter(on).map(|order| (order.number, order.ours)).collect()
        };
        let ours: Vec<i64> = working(&lock(&self.inner.state)).into_iter().filter_map(|(number, ours)| ours.then_some(number)).collect();
        if !ours.is_empty() {
            client.ready()?;
        }
        for number in &ours {
            client.send(CANCEL, &Body::new().int(1, *number))?;
        }
        self.settled(&ours, within);
        let left = working(&lock(&self.inner.state));
        let open = left.iter().filter(|(number, _)| ours.contains(number)).count();
        Ok(Cancels { sent: ours.len(), done: ours.len() - open, left: left.len() })
    }

    /// Close what `account` holds of `contract` at the market, its working
    /// orders cancelled first. How many of those are working still.
    pub fn flatten(&self, account: &str, contract: i64, tag: &str) -> Result<usize, Error> {
        let cancels = self.cancel_these(account, Some(contract), CANCELS)?;
        // Read after the cancels, so one that filled instead is counted, and
        // after the fills of whatever IB says has filled: it may say so first.
        self.inner.wait(CANCELS, |state| {
            let told = |order: &&Order| order.ours && order.account == account && order.contract.id == contract && now() - order.at < 60;
            let whole = |order: &Order| {
                let heard: f64 = state.fills.iter().filter(|fill| fill.order == order.id).map(|fill| fill.qty).sum();
                heard >= order.filled
            };
            state.orders.values().filter(told).all(whole).then_some(())
        });
        let held = lock(&self.inner.state).book().positions.into_iter().find(|held| held.account == account && held.contract.id == contract);
        let Some(held) = held else { return Ok(cancels.left) };
        self.place(&NewOrder {
            account: account.to_string(),
            side: if held.qty > 0.0 { Side::Sell } else { Side::Buy },
            qty: held.qty.abs(),
            contract: held.contract,
            kind: OrderKind::Market,
            price: None,
            time_in_force: TimeInForce::Day,
            tag: tag.to_string(),
        })
        .map_err(|error| match error {
            Error::Unreachable(_) | Error::Timeout | Error::Closed if cancels.sent > 0 => {
                let placed = !matches!(error, Error::Unreachable(_));
                Error::Partly(cancels.half_closed(placed, &error.to_string()))
            }
            error => error,
        })?;
        Ok(cancels.left)
    }

    pub fn sign_out(&self) {
        self.inner.end();
    }

    fn working(&self, id: &str) -> Result<Order, Error> {
        let state = lock(&self.inner.state);
        let order = state.orders.values().find(|order| order.id == id && order.stage.working());
        match order {
            None => Err(Error::Protocol("the order is not working any more".into())),
            Some(order) if !order.ours => Err(Error::Protocol("the order was placed by another program, which alone can change it".into())),
            Some(order) => Ok(order.clone()),
        }
    }

    /// Wait until none of these orders is working.
    fn settled(&self, numbers: &[i64], within: Duration) -> bool {
        let over = |state: &State| !state.orders.values().any(|order| order.ours && order.stage.working() && numbers.contains(&order.number));
        self.inner.wait(within, |state| over(state).then_some(())).is_some()
    }
}

impl Drop for Trading {
    fn drop(&mut self) {
        self.inner.end();
    }
}

/// What became of cancelling several orders.
struct Cancels {
    sent: usize,
    /// Seen to have stopped working.
    done: usize,
    /// Working still, those of other programs too.
    left: usize,
}

impl Cancels {
    /// [`tunnel::half_closed`], a stop another program placed, which cannot
    /// be cancelled from here, being one that still works.
    fn half_closed(&self, placed: bool, why: &str) -> String {
        tunnel::half_closed(self.done + self.left, self.done, placed, why)
    }
}

/// How an order goes with others placed together.
#[derive(Clone, Default)]
struct Place {
    group: String,
    /// Waits for the first order of those placed with it.
    child: bool,
}

/// An order written for IB.
fn written(order: &NewOrder, place: &Place, parent: i64, transmit: bool) -> Body {
    let mut body = Body::new();
    if parent != 0 {
        body = body.int(4, parent);
    }
    body = body.text(5, order.side.name()).text(6, &order.qty.to_string()).text(8, order.kind.name());
    match (&order.kind, order.price) {
        (OrderKind::Limit, Some(price)) => body = body.double(9, price),
        (OrderKind::Stop, Some(price)) => body = body.double(10, price),
        _ => {}
    }
    let tif = match order.time_in_force {
        TimeInForce::Day => "DAY",
        TimeInForce::GoodTillCancelled => "GTC",
    };
    body = body.text(11, tif).text(12, &order.account);
    // Working whenever the market is open, not in its day session alone.
    if order.kind != OrderKind::Market {
        body = body.flag(19, true);
    }
    body = body.text(27, &place.group).text(28, &order.tag);
    if !place.group.is_empty() {
        body = body.int(30, 2);
    }
    body.flag(66, transmit)
}

/// A working order written again, moved.
fn again(order: &Order) -> Body {
    let mut body = Body::new();
    if order.parent != 0 {
        body = body.int(4, order.parent);
    }
    body = body.text(5, order.side.name()).text(6, &order.qty.to_string()).text(8, order.kind.name());
    if let Some(limit) = order.limit {
        body = body.double(9, limit);
    }
    if let Some(aux) = order.aux {
        body = body.double(10, aux);
    }
    body = body.text(11, &order.tif).text(12, &order.account).flag(19, true).text(27, &order.group).text(28, &order.tag);
    if !order.group.is_empty() {
        body = body.int(30, order.group_kind);
    }
    body.flag(66, true)
}

impl Inner {
    fn client(&self) -> Result<Arc<Client>, Error> {
        if self.adrift.load(Ordering::Acquire) {
            return Err(Error::Unreachable("the gateway has lost its connection to IB".into()));
        }
        lock(&self.client).clone().filter(|client| !client.is_closed()).ok_or(Error::Closed)
    }

    fn end(&self) {
        self.over.store(true, Ordering::Release);
        let _ = lock(&self.jobs).send(Job::Stop);
        lock(&self.client).take();
        self.moved.notify_all();
    }

    fn job(&self, job: Job) {
        let _ = lock(&self.jobs).send(job);
    }

    /// A name no other group has.
    fn group(&self) -> Result<String, Error> {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        Ok(format!("omx-{since}-{}", self.client()?.next_id()))
    }

    /// Connect as the first of `numbers` nobody else is. IB lets an order be
    /// changed only by the client number that placed it, so a session that
    /// comes back does so as who it was, waiting while the gateway has not
    /// yet let go of the connection that dropped.
    fn connect(self: &Arc<Self>, numbers: impl Iterator<Item = i32>) -> Result<(), Error> {
        let mut last = Error::ClientInUse;
        for number in numbers {
            let weak = Arc::downgrade(self);
            let rest = move |event: Event<'_>| {
                if let Some(inner) = weak.upgrade() {
                    inner.hear(event);
                }
            };
            lock(&self.state).client = number;
            match Client::connect(&self.endpoint, number, CONNECT, rest) {
                Ok(client) => {
                    lock(&self.state).accounts = client.accounts().to_vec();
                    lock(&self.followed).clear();
                    self.adrift.store(false, Ordering::Release);
                    *lock(&self.client) = Some(Arc::new(client));
                    return Ok(());
                }
                Err(Error::ClientInUse) => last = Error::ClientInUse,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }

    /// Wait until `ready` says something of the state.
    fn wait<T>(&self, within: Duration, mut ready: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + within;
        let mut state = lock(&self.state);
        loop {
            if let Some(found) = ready(&mut state) {
                return Some(found);
            }
            let left = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?;
            if self.over.load(Ordering::Acquire) {
                return None;
            }
            state = self.moved.wait_timeout(state, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    }

    /// Ask for everything, and wait for it. What a listing leaves out is
    /// gone.
    fn sync(self: &Arc<Self>) -> Result<(), Error> {
        {
            let _listing = lock(&self.listing_lock);
            let client = self.client()?;
            let (positions, orders, accounts, master) = {
                let mut state = lock(&self.state);
                state.syncing = true;
                state.orders_dirty = false;
                state.round += 1;
                state.listing.clear();
                (state.positions_told, state.orders_told, state.accounts.clone(), state.client == MASTER)
            };
            struct SyncGuard<'a>(&'a Inner);
            impl Drop for SyncGuard<'_> {
                fn drop(&mut self) {
                    let dirty = {
                        let mut state = lock(&self.0.state);
                        state.syncing = false;
                        std::mem::take(&mut state.orders_dirty)
                    };
                    if dirty {
                        self.0.job(Job::Orders);
                    }
                }
            }
            let _guard = SyncGuard(self);
            client.send(POSITIONS, &Body::new())?;
            if master {
                client.send(AUTO_OPEN, &Body::new().flag(1, true))?;
            }
            client.send(OPEN_ORDERS, &Body::new())?;
            client.send(ALL_OPEN_ORDERS, &Body::new())?;
            self.money(&client, &accounts)?;

            self.fetch_executions(&client)?;
            self.wait(ANSWER, |state| match state.positions_told > positions && state.orders_told >= orders + 2 {
                true => Some(Ok(())),
                // Dropped meanwhile: the rest is not coming.
                false => client.is_closed().then_some(Err(Error::Closed)),
            })
            .unwrap_or(Err(Error::Timeout))?;
            {
                let mut state = lock(&self.state);
                state.listed_alone();
                state.reconcile_unlisted(false);
                state.synced = true;
            }
            *lock(&self.trouble) = None;
        }
        self.moved.notify_all();
        (self.told)(Pulse::Moved);
        Ok(())
    }

    fn fetch_executions(self: &Arc<Self>, client: &Arc<Client>) -> Result<(), Error> {
        let hearing = self.clone();
        client.ask(
            EXECUTIONS,
            |request| Body::new().int(1, request).message(2, &Body::new()),
            (),
            move |(), message| {
                if message.id == EXECUTION {
                    hearing.fold(message, false);
                }
                message.id == EXECUTIONS_END
            },
            ANSWER,
        )
    }

    /// The accounts' money and profit, once, and followed from then on.
    fn money(self: &Arc<Self>, client: &Arc<Client>, accounts: &[String]) -> Result<(), Error> {
        // One pair of requests a connection: asked again, IB would refuse.
        let key = |account: &str| (account.to_string(), 0);
        if accounts.iter().all(|account| lock(&self.followed).contains_key(&key(account))) {
            return Ok(());
        }
        let request = client.next_id();
        let (weak, (tell, told)) = (Arc::downgrade(self), mpsc::channel());
        client.listen(request, move |event| match event {
            Event::Message(message) if message.id == SUMMARY_END => drop(tell.send(Ok(()))),
            Event::Message(message) => {
                if let Some(inner) = weak.upgrade() {
                    inner.fold(message, true);
                }
            }
            Event::Error(code, message) => drop(tell.send(Err(Error::Said { code, message: message.to_string() }))),
            Event::Closed => drop(tell.send(Err(Error::Closed))),
            _ => {}
        })?;
        client.send(SUMMARY, &Body::new().int(1, request).text(2, "All").text(3, MONEY))?;
        told.recv_timeout(ANSWER).unwrap_or(Err(Error::Timeout))?;
        for account in accounts {
            let request = client.next_id();
            let (weak, whose) = (Arc::downgrade(self), account.clone());
            client.listen(request, move |event| {
                if let (Event::Message(message), Some(inner)) = (event, weak.upgrade())
                    && message.id == PNL_IS
                {
                    inner.change(|state| {
                        let money = state.money.entry(whose.clone()).or_default();
                        money.day_pnl = message.fields.get(2).and_then(|value| value.double());
                        money.open_pnl = message.fields.get(3).and_then(|value| value.double());
                    });
                }
            })?;
            client.send(PNL, &Body::new().int(1, request).text(2, account))?;
            lock(&self.followed).insert(key(account), request);
        }
        Ok(())
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut lock(&self.state));
        self.moved.notify_all();
        (self.told)(Pulse::Moved);
    }

    fn hear(self: &Arc<Self>, event: Event<'_>) {
        match event {
            Event::Message(message) => self.fold(message, true),
            Event::Stray(_, code, _) | Event::Notice(code, _) if client::servers(code).is_some() => {
                if client::servers(code) == Some(false) {
                    if !self.adrift.swap(true, Ordering::AcqRel) {
                        lock(&self.state).synced = false;
                        let why = Error::Unreachable("the gateway has lost its connection to IB".into());
                        *lock(&self.trouble) = Some(why.clone());
                        (self.told)(Pulse::Lost(why));
                    }
                } else if let Some(client) = lock(&self.client).clone() {
                    // Back on a new connection, as after any drop, so that
                    // everything is asked for afresh.
                    client.close();
                }
            }
            Event::Stray(number, code, words) if !is_remark(code) => {
                let mut state = lock(&self.state);
                if let Some(answer @ None) = state.answers.get_mut(&number) {
                    *answer = Some(Err(Error::Said { code, message: words.to_string() }));
                }
                drop(state);
                self.moved.notify_all();
            }
            Event::Closed => {
                {
                    let mut state = lock(&self.state);
                    state.synced = false;
                    // Sent, and nobody can say now what came of them.
                    for answer in state.answers.values_mut().filter(|answer| answer.is_none()) {
                        *answer = Some(Err(Error::Timeout));
                    }
                }
                self.moved.notify_all();
                if !self.over.load(Ordering::Acquire) {
                    lock(&self.trouble).get_or_insert(Error::Closed);
                    (self.told)(Pulse::Lost(Error::Closed));
                    self.job(Job::Return);
                }
            }
            _ => {}
        }
    }

    /// One message into the state, and `tell` of it.
    fn fold(&self, message: Message<'_>, tell: bool) {
        let mut jobs = Vec::new();
        let moved = lock(&self.state).fold(message, &mut jobs);
        for job in jobs {
            self.job(job);
        }
        if moved {
            self.moved.notify_all();
            if tell {
                (self.told)(Pulse::Moved);
            }
        }
    }

    fn send_order(&self, number: i64, contract: &Listed, order: &Body) -> Result<(), Error> {
        let exchange = match contract.kind {
            Kind::Future => crate::symbols::exchange_at_ib(&contract.exchange),
            _ => "SMART",
        };
        let named = Body::new().int(1, contract.id).text(8, exchange);
        self.client()?.send(PLACE, &Body::new().int(1, number).message(2, &named).message(3, order))
    }

    /// Send orders as one: held by the gateway until the last is there,
    /// and all taken back when one is refused.
    fn place(&self, orders: &[(NewOrder, Place)]) -> Result<Vec<String>, Error> {
        let client = self.client()?;
        client.ready()?;
        let numbers: Vec<i64> = orders.iter().map(|_| client.next_id()).collect();
        let tied = orders.iter().any(|(_, place)| place.child);
        lock(&self.state).answers.extend(numbers.iter().map(|number| (*number, None)));
        let mut result = Ok(());
        for (at, ((order, place), number)) in orders.iter().zip(&numbers).enumerate() {
            let parent = if place.child { numbers[0] } else { 0 };
            let transmit = !tied || at + 1 == orders.len();
            result = result.and_then(|()| self.send_order(*number, &order.contract, &written(order, place, parent, transmit)));
        }
        let ids = result.and_then(|()| {
            let answered = |state: &mut State| {
                let answers: Vec<_> = numbers.iter().map(|number| state.answers.get(number).cloned().flatten()).collect();
                if let Some(refused) = answers.iter().flatten().find_map(|answer| answer.as_ref().err()) {
                    return Some(Err(refused.clone()));
                }
                if let Some(ok) = answers.into_iter().collect::<Option<Result<Vec<_>, _>>>() {
                    return Some(ok);
                }
                client.is_closed().then_some(Err(Error::Closed))
            };
            if let Some(done) = self.wait(PLACE_QUIET, answered) {
                return done;
            }
            // One or more legs went unanswered passively; ask IB for our open
            // orders before giving up so a silently accepted child leg is
            // reconciled instead of cancelling a live bracket.
            client.send(OPEN_ORDERS, &Body::new())?;
            self.wait(PLACE_RECONCILE, answered).unwrap_or(Err(Error::Timeout))
        });
        // One leg alone is not what was asked for. Skip legs already confirmed
        // Filled so a timed-out bracket does not send meaningless cancels on
        // an entry that already executed.
        if ids.is_err() && orders.len() > 1 {
            let filled: HashSet<i64> = {
                let state = lock(&self.state);
                numbers
                    .iter()
                    .copied()
                    .filter(|n| state.orders.values().any(|o| o.number == *n && o.stage == Stage::Filled))
                    .collect()
            };
            for number in &numbers {
                if !filled.contains(number) {
                    let _ = client.send(CANCEL, &Body::new().int(1, *number));
                }
            }
        }
        lock(&self.state).answers.retain(|number, _| !numbers.contains(number));
        ids
    }
}

/// The second thread: whatever asks and waits.
fn work(weak: &Weak<Inner>, queue: &mpsc::Receiver<Job>) {
    let mut wait = BACKOFF;
    // When what is held is asked for again, a fill having been heard.
    let mut recount: Option<Instant> = None;
    // When all working orders are asked for again (primary + one follow-up).
    let mut orders: Option<(Instant, bool)> = None;
    loop {
        let next = match (recount, orders.map(|(at, _)| at)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let job = match next {
            None => queue.recv().ok(),
            Some(at) => match queue.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    let do_recount = recount.is_some_and(|at| at <= now);
                    let do_orders = orders.filter(|(at, _)| *at <= now);
                    if do_recount {
                        recount = None;
                    }
                    if let Some((_, followup)) = do_orders {
                        orders = followup.then(|| (now + OTHER_ORDERS_FOLLOWUP, false));
                    }
                    let Some(inner) = weak.upgrade() else { return };
                    if do_recount {
                        // Dropped meanwhile, it is all asked for on return.
                        let _ = inner.recount();
                    }
                    if do_orders.is_some() {
                        let _ = inner.refresh_orders();
                    }
                    continue;
                }
                job => job.ok(),
            },
        };
        let Some(job) = job else { return };
        let Some(inner) = weak.upgrade() else { return };
        if inner.over.load(Ordering::Acquire) {
            return;
        }
        match job {
            Job::Stop => return,
            Job::Detail(id) => inner.detail(id),
            Job::Follow(account, id) => inner.follow(account, id),
            Job::Recount => recount = Some(Instant::now() + STALE),
            // Keep the earliest deadline so a burst of moves cannot starve the
            // listing, while ensuring a follow-up still runs afterwards.
            Job::Orders => {
                let first = Instant::now() + OTHER_ORDERS;
                orders = match orders {
                    Some((at, _)) if at <= first => Some((at, true)),
                    _ => Some((first, true)),
                };
            }
            Job::Return => {
                drop(inner);
                std::thread::sleep(wait);
                let Some(inner) = weak.upgrade() else { return };
                if inner.over.load(Ordering::Acquire) {
                    return;
                }
                if inner.client().is_ok() {
                    continue;
                }
                let number = lock(&inner.state).client;
                match inner.connect(std::iter::once(number)).and_then(|()| inner.sync()) {
                    Ok(()) => {
                        wait = BACKOFF;
                        (inner.told)(Pulse::Back);
                    }
                    Err(why) => {
                        *lock(&inner.trouble) = Some(why);
                        lock(&inner.client).take();
                        wait = (wait * 2).min(BACKOFF_CAP);
                        inner.job(Job::Return);
                    }
                }
            }
        }
    }
}

impl Inner {
    /// Ask what is held, and hold that.
    fn recount(&self) -> Result<(), Error> {
        {
            let _listing = lock(&self.listing_lock);
            let told = {
                let mut state = lock(&self.state);
                state.round += 1;
                state.positions_told
            };
            self.client()?.send(POSITIONS, &Body::new())?;
            self.wait(ANSWER, |state| (state.positions_told > told).then_some(())).ok_or(Error::Timeout)?;
            lock(&self.state).listed_alone();
        }
        (self.told)(Pulse::Moved);
        Ok(())
    }

    /// Ask for all working orders and today's executions across every API
    /// client (IB pushes position changes live across clients, but
    /// `ALL_OPEN_ORDERS` is a one-shot snapshot). Foreign working orders that
    /// dropped out of the listing are marked `Filled` when backed by fills,
    /// otherwise `Cancelled`, leaving this session's own orders untouched.
    fn refresh_orders(self: &Arc<Self>) -> Result<(), Error> {
        {
            let _listing = lock(&self.listing_lock);
            let client = self.client()?;
            let told = {
                let mut state = lock(&self.state);
                state.listing.clear();
                state.orders_told
            };
            client.send(ALL_OPEN_ORDERS, &Body::new())?;
            self.fetch_executions(&client)?;
            self.wait(ANSWER, |state| match state.orders_told > told {
                true => Some(Ok(())),
                false => client.is_closed().then_some(Err(Error::Closed)),
            })
            .unwrap_or(Err(Error::Timeout))?;
            lock(&self.state).reconcile_unlisted(true);
        }
        self.moved.notify_all();
        (self.told)(Pulse::Moved);
        Ok(())
    }

    fn detail(&self, id: i64) {
        let found = self.client().and_then(|client| market::look_up(&client, &Body::new().int(1, id)));
        match found.map(|found| found.into_iter().next()) {
            Ok(Some(found)) => self.change(|state| {
                state.contracts.insert(id, found);
            }),
            // Asked for again with the next message that names it.
            _ => drop(lock(&self.state).detailed.remove(&id)),
        }
    }

    fn follow(self: &Arc<Self>, account: String, id: i64) {
        let Ok(client) = self.client() else { return };
        let key = (account.clone(), id);
        let held = lock(&self.state).held.get(&key).is_some_and(|held| held.qty != 0.0);
        let followed = lock(&self.followed).get(&key).copied();
        match (held, followed) {
            (true, None) => {
                let request = client.next_id();
                lock(&self.followed).insert(key.clone(), request);
                let weak = Arc::downgrade(self);
                let heard = client.listen(request, move |event| {
                    if let (Event::Message(message), Some(inner)) = (event, weak.upgrade())
                        && message.id == PNL_SINGLE_IS
                    {
                        inner.change(|state| {
                            if let Some(held) = state.held.get_mut(&key) {
                                held.open_pnl = message.fields.get(4).and_then(|value| value.double());
                            }
                        });
                    }
                });
                if heard.is_ok() {
                    let _ = client.send(PNL_SINGLE, &Body::new().int(1, request).text(2, &account).int(4, id));
                }
            }
            (false, Some(request)) => {
                lock(&self.followed).remove(&key);
                client.forget(request);
                let _ = client.send(CANCEL_PNL_SINGLE, &Body::new().int(1, request));
            }
            _ => {}
        }
    }
}

impl State {
    /// Let go of the positions the last listing left out, but for one a
    /// fill has just made.
    fn listed_alone(&mut self) {
        let round = self.round;
        self.held.retain(|_, held| held.round == round || held.before.iter().any(|(_, at)| at.elapsed() < STALE));
    }

    /// Settle working orders missing from the latest `ALL_OPEN_ORDERS` listing:
    /// mark `Filled` if today's executions account for them, otherwise
    /// `Cancelled`. When `foreign_only` is true, orders placed by this session
    /// are left untouched.
    fn reconcile_unlisted(&mut self, foreign_only: bool) {
        let State { orders, listing, fills, .. } = self;
        for (id, order) in orders.iter_mut() {
            if !order.stage.working() || listing.contains(id) || (foreign_only && order.ours) {
                continue;
            }
            let (mut filled_qty, mut notional) = (0.0, 0.0);
            for fill in fills.iter().filter(|fill| fill.order == order.id && fill.contract.id == order.contract.id) {
                filled_qty += fill.qty;
                notional += fill.qty * fill.price;
            }
            if filled_qty > 0.0 {
                // `EXECUTIONS` returns today's fills only, so keep any larger
                // prior fill count/price reported across sessions.
                if filled_qty >= order.filled {
                    order.avg_fill_price = Some(notional / filled_qty);
                }
                order.filled = order.filled.max(filled_qty);
            }
            order.stage = if order.qty > 0.0 && order.filled + 1e-9 >= order.qty {
                Stage::Filled
            } else {
                Stage::Cancelled
            };
        }
    }

    fn fold(&mut self, message: Message<'_>, jobs: &mut Vec<Job>) -> bool {
        let fields = message.fields;
        let folded = match message.id {
            POSITION => self.position(fields, jobs),
            POSITIONS_END => {
                self.positions_told += 1;
                Some(())
            }
            OPEN_ORDER => self.order(fields, jobs),
            STATUS => self.status(fields),
            OPEN_END => {
                self.orders_told += 1;
                Some(())
            }
            EXECUTION => self.execution(fields, jobs),
            SUMMARY_ROW => self.summary(fields),
            _ => None,
        };
        folded.is_some()
    }

    /// The contract of a message, its details asked for once.
    fn contract(&mut self, fields: Fields<'_>, jobs: &mut Vec<Job>) -> Option<Listed> {
        let contract = listed(fields, None)?;
        if self.detailed.insert(contract.id) {
            jobs.push(Job::Detail(contract.id));
        }
        Some(self.contracts.entry(contract.id).or_insert(contract).clone())
    }

    fn position(&mut self, fields: Fields<'_>, jobs: &mut Vec<Job>) -> Option<()> {
        let account = fields.get(1)?.text().to_string();
        let contract = self.contract(fields.get(2)?.fields(), jobs)?;
        let qty = fields.get(3)?.decimal()?;
        let cost = fields.get(4).and_then(|cost| cost.double()).filter(|cost| *cost != 0.0).map(Cost::Multiplied);
        let key = (account.clone(), contract.id);
        let round = self.round;
        let synced = self.synced;
        let syncing = self.syncing;
        let fresh = Held { round, ..Held::default() };
        let held = self.held.entry(key.clone()).or_insert(fresh);
        held.round = round;
        held.before.retain(|(_, at)| at.elapsed() < STALE);
        // Any position change not already accounted for by a local fill
        // (another client's trade, or IB pushing position before our fill).
        let position_moved = if qty == held.qty {
            held.before.clear();
            false
        } else if held.before.iter().any(|(before, _)| *before == qty) {
            return None;
        } else if synced {
            let already = held.ahead.filter(|(_, at)| at.elapsed() < STALE).map_or(0.0, |(ahead, _)| ahead);
            held.ahead = Some((already + qty - held.qty, Instant::now()));
            true
        } else {
            // During sign-in or reconnect sync, `synced` is still false; record
            // any position movement so `sync()` schedules a post-sync listing.
            syncing
        };
        let was = held.qty != 0.0;
        held.qty = qty;
        held.cost = cost.or(held.cost.filter(|_| qty != 0.0));
        if (qty != 0.0) != was || qty != 0.0 {
            jobs.push(Job::Follow(account, contract.id));
        }
        if position_moved {
            if syncing {
                self.orders_dirty = true;
            } else {
                jobs.push(Job::Orders);
            }
        }
        if qty == 0.0 && held.before.is_empty() && held.ahead.is_none() {
            self.held.remove(&key);
        }
        Some(())
    }

    fn execution(&mut self, fields: Fields<'_>, jobs: &mut Vec<Job>) -> Option<()> {
        let contract = self.contract(fields.get(2)?.fields(), jobs)?;
        let done = fields.get(3)?.fields();
        let id = done.get(2)?.text().to_string();
        let text = |tag| done.get(tag).map_or("", |value| value.text());
        // A combination's own line, whose legs are each told too.
        if text(6).is_empty() || !self.heard.insert(id.clone()) {
            return None;
        }
        let live = fields.get(1).is_none_or(|request| request.int() == -1);
        let (account, side, qty) = (text(4).to_string(), Side::of(text(6)), done.get(7)?.decimal()?);
        let price = done.get(8)?.double()?;
        if live {
            let fresh = Held { round: self.round, ..Held::default() };
            let held = self.held.entry((account.clone(), contract.id)).or_insert(fresh);
            let counted = held.counted(side.signed(qty));
            let (before, now) = (held.qty, held.qty + side.signed(qty) - counted);
            if now != before {
                held.before.push((before, Instant::now()));
            }
            held.cost = match (held.cost, now != before && (before == 0.0 || before.signum() != now.signum())) {
                (_, true) => Some(Cost::Quoted(price)),
                (Some(cost), false) if now.abs() > before.abs() => {
                    Some(Cost::Quoted((cost.quoted(contract.point) * before.abs() + price * (now - before).abs()) / now.abs()))
                }
                (cost, false) => cost,
            };
            held.qty = now;
            held.open_pnl = held.open_pnl.filter(|_| now != 0.0);
            jobs.push(Job::Follow(account.clone(), contract.id));
            jobs.push(Job::Recount);
        }
        let order = done.get(9).map_or(0, |order| order.int()).to_string();
        self.fills.push(Fill { id, order, account, contract, side, qty, price, time: text(3).to_string() });
        if self.fills.len() > FILLS_KEPT {
            self.fills.remove(0);
        }
        Some(())
    }

    fn order(&mut self, fields: Fields<'_>, jobs: &mut Vec<Job>) -> Option<()> {
        let number = fields.get(1)?.int();
        let contract = self.contract(fields.get(2)?.fields(), jobs)?;
        let order = fields.get(3)?.fields();
        let state = fields.get(4)?.fields();
        let text = |tag| order.get(tag).map_or("", |value| value.text());
        let int = |tag| order.get(tag).map_or(0, |value| value.int());
        let double = |tag| order.get(tag).and_then(|value| value.double()).filter(|price| *price != 0.0);
        let id = int(3);
        let ours = int(1) == i64::from(self.client);
        let said = state.get(26).or(state.get(28)).map_or("", |words| words.text());
        let mut stage = Stage::of(state.get(1).map_or("", |status| status.text()))?;
        if let (Stage::Rejected(why), false) = (&mut stage, said.is_empty()) {
            *why = said.to_string();
        }
        let kind = OrderKind::of(text(8));
        let (limit, aux) = (double(9), double(10));
        let known = self.orders.get(&id);
        if known.is_some_and(|k| k.stage == Stage::Filled) {
            stage = Stage::Filled;
        }
        let told = Order {
            id: id.to_string(),
            account: text(12).to_string(),
            contract,
            side: Side::of(text(5)),
            qty: order.get(6)?.decimal()?,
            filled: known.map_or(0.0, |known| known.filled),
            price: match kind {
                OrderKind::Limit => limit,
                OrderKind::Market => None,
                _ => aux.or(limit),
            },
            kind,
            avg_fill_price: known.and_then(|known| known.avg_fill_price),
            stage: stage.clone(),
            tag: text(28).to_string(),
            group: text(27).to_string(),
            ours,
            at: now(),
            number,
            parent: int(4),
            tif: text(11).to_string(),
            limit,
            aux,
            group_kind: int(30),
        };
        self.listing.insert(id);
        self.orders.insert(id, told);
        self.answered(number, ours, id, &stage);
        Some(())
    }

    fn status(&mut self, fields: Fields<'_>) -> Option<()> {
        let (number, id) = (fields.get(1)?.int(), fields.get(6)?.int());
        let stage = Stage::of(fields.get(2)?.text())?;
        let order = self.orders.get_mut(&id)?;
        // A filled order is terminal; a late/raced cancel status must not
        // regress it or shrink its filled count. A refusal keeps its words.
        if order.stage != Stage::Filled && !matches!((&order.stage, &stage), (Stage::Rejected(_), Stage::Rejected(_))) {
            order.stage = stage.clone();
        }
        if let Some(filled) = fields.get(3).and_then(|filled| filled.decimal()) {
            order.filled = order.filled.max(filled);
        }
        if let Some(price) = fields.get(5).and_then(|price| price.double()).filter(|price| *price != 0.0) {
            order.avg_fill_price = Some(price);
        }
        order.at = now();
        let ours = order.ours;
        self.answered(number, ours, id, &stage);
        Some(())
    }

    /// An order sent here has been taken, or has not.
    fn answered(&mut self, number: i64, ours: bool, id: i64, stage: &Stage) {
        if !ours {
            return;
        }
        if let Some(answer @ None) = self.answers.get_mut(&number) {
            *answer = match stage {
                Stage::Working | Stage::Filled => Some(Ok(id.to_string())),
                // Why comes in a message of its own, right behind.
                Stage::Pending | Stage::Cancelled | Stage::Rejected(_) => None,
            };
        }
    }

    fn summary(&mut self, fields: Fields<'_>) -> Option<()> {
        let account = fields.get(2)?.text().to_string();
        let value = fields.get(4)?.decimal();
        let money = self.money.entry(account).or_default();
        money.currency = fields.get(5).map_or("", |currency| currency.text()).to_string();
        match fields.get(3)?.text() {
            "NetLiquidation" => money.net = value,
            "TotalCashValue" => money.cash = value,
            "AvailableFunds" => money.available = value,
            "MaintMarginReq" => money.margin = value,
            _ => return None,
        }
        Some(())
    }

    fn book(&self) -> Book {
        let named = |contract: &Listed| self.contracts.get(&contract.id).unwrap_or(contract).clone();
        let mut positions: Vec<Position> = self
            .held
            .iter()
            .filter(|(_, held)| held.qty != 0.0)
            .filter_map(|((account, id), held)| {
                let contract = self.contracts.get(id)?.clone();
                Some(Position {
                    account: account.clone(),
                    qty: held.qty,
                    avg_price: held.cost.map(|cost| cost.quoted(contract.point)),
                    open_pnl: held.open_pnl,
                    contract,
                })
            })
            .collect();
        positions.sort_by(|a, b| (&a.account, &a.contract.local).cmp(&(&b.account, &b.contract.local)));
        let mut orders: Vec<Order> =
            self.orders.values().map(|order| Order { contract: named(&order.contract), ..order.clone() }).collect();
        orders.sort_by_key(|order| std::cmp::Reverse((order.at, order.number)));
        Book {
            accounts: self.accounts.clone(),
            balances: self
                .accounts
                .iter()
                .filter_map(|account| Some(Balance { account: account.clone(), ..self.money.get(account)?.clone() }))
                .collect(),
            positions,
            orders,
            fills: self.fills.iter().map(|fill| Fill { contract: named(&fill.contract), ..fill.clone() }).collect(),
            synced: self.synced,
        }
    }
}

#[cfg(test)]
#[path = "trading_tests.rs"]
mod tests;
