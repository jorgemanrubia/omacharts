//! Market data: contracts, bars, and trades as they print.
//!
//! One connection serves every chart, and comes back by itself: a watch
//! says when it is lost and when trades follow again.
//!
//! Trades come tick by tick, each one as it printed, when the login may
//! have them. IB allows only a few of those at once, so one past that is
//! read from the streaming quotes instead, whose trades come gathered a
//! few times a second; and a login with no live data for a contract has
//! the same quotes delayed, which is said ([`Live::Watching`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::client::{self, Client, Event};
use crate::symbols::{self, Instrument, Month};
use crate::wire::{Body, Fields, Message};
use crate::{Endpoint, Error};

const MARKET_DATA: u32 = 1;
const CANCEL_MARKET_DATA: u32 = 2;
const CONTRACT: u32 = 9;
const HISTORY: u32 = 20;
/// IB's error for a contract it does not have.
const NO_CONTRACT: i64 = 200;
const CANCEL_HISTORY: u32 = 25;
const DATA_TYPE: u32 = 59;
const TICK_BY_TICK: u32 = 97;
const CANCEL_TICK_BY_TICK: u32 = 98;

const TICK_PRICE: u32 = 1;
const TICK_SIZE: u32 = 2;
const CONTRACT_ROW: u32 = 10;
const BARS: u32 = 17;
const TICK_TEXT: u32 = 46;
const CONTRACT_END: u32 = 52;
const DATA_TYPE_IS: u32 = 58;
const TICK: u32 = 99;

/// Live where the login has it, delayed where it does not.
const LIVE_ELSE_DELAYED: i64 = 3;

const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(20);
/// IB answers minutes in a second or two and years in ten or more.
const HISTORY_ANSWER: Duration = Duration::from_secs(60);
const BACKOFF: Duration = Duration::from_millis(500);
/// Knocking on this machine's own port costs nothing, and a gateway that
/// restarts every night is back on the chart seconds after it is up.
const BACKOFF_CAP: Duration = Duration::from_secs(5);

/// The client numbers tried, in turn, for one nobody holds.
const CLIENTS: std::ops::Range<i32> = 7600..7616;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A price's time span.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarSize {
    Second,
    Minute,
    Minutes5,
    Minutes15,
    Minutes30,
    Hour,
    Day,
}

impl BarSize {
    fn name(self) -> &'static str {
        match self {
            BarSize::Second => "1 secs",
            BarSize::Minute => "1 min",
            BarSize::Minutes5 => "5 mins",
            BarSize::Minutes15 => "15 mins",
            BarSize::Minutes30 => "30 mins",
            BarSize::Hour => "1 hour",
            BarSize::Day => "1 day",
        }
    }
}

/// One bar: the second it starts, or midnight UTC of its trading day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub at: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// One trade, or a few at one price where the feed gathers them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trade {
    pub price: f64,
    pub size: f64,
    /// Nanoseconds since 1970: to the second tick by tick, which is all IB
    /// says, and to the millisecond from the streaming quotes.
    pub at_nanos: i64,
}

/// What a watch hears, on the thread that reads the socket.
#[derive(Clone, Debug, PartialEq)]
pub enum Live {
    /// Trades follow from here, late when the login has no live data for
    /// it. Said again after a drop: what printed meanwhile was not heard.
    Watching { delayed: bool },
    Trade(Trade),
    /// Nothing more until the next [`Live::Watching`]. The connection is
    /// being brought back unless the gateway refused the contract itself.
    Lost(Error),
}

/// What sort of thing a contract is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Future,
    Stock,
    /// An option, a currency, a bond: held and shown, and not traded here.
    Other,
}

/// A contract as IB lists it, in everybody's terms.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// IB's number for it.
    pub id: i64,
    /// A future's root, or the share, index or currency.
    pub symbol: String,
    pub exchange: String,
    pub month: Option<Month>,
    /// The last day it trades, as `(year, month, day)`.
    pub expires: Option<(i32, u32, u32)>,
    /// The step its price moves in, in the units it is quoted in: a
    /// quarter for corn, which is quoted in cents.
    pub tick: Option<f64>,
    /// What one whole point of its quoted price is worth: 50 for corn too.
    pub point: f64,
    pub currency: String,
    pub kind: Kind,
    /// What IB calls the contract, `MESH7`.
    pub local: String,
}

fn date(text: &str) -> Option<(i32, u32, u32)> {
    let month = Month::parse(text)?;
    let day = text.get(6..8)?.parse().ok().filter(|day| (1..=31).contains(day))?;
    Some((month.year, month.month, day))
}

/// A contract asked for, as IB wants it. A future with no month is asked
/// for as every month there is.
pub(crate) fn asked(instrument: &Instrument) -> Body {
    let body = Body::new();
    match instrument {
        Instrument::Future { root, exchange, month } => {
            let month = month.map(|month| format!("{:04}{:02}", month.year, month.month)).unwrap_or_default();
            body.text(2, symbols::future_symbol(root))
                .text(3, "FUT")
                .text(4, &month)
                .text(8, symbols::exchange_at_ib(exchange))
                .text(12, root)
        }
        Instrument::Stock { symbol, primary, currency } => body
            .text(2, &symbols::stock_at_ib(symbol))
            .text(3, "STK")
            .text(8, "SMART")
            .text(9, primary.as_deref().unwrap_or(""))
            .text(10, currency),
        Instrument::Index { symbol, exchange } => body.text(2, symbol).text(3, "IND").text(8, exchange),
        Instrument::Fx { base, quote } => body.text(2, base).text(3, "CASH").text(8, "IDEALPRO").text(10, quote),
        Instrument::Crypto { base, quote } => body.text(2, base).text(3, "CRYPTO").text(8, "PAXOS").text(10, quote),
    }
}

/// Every contract IB has for `instrument`, soonest to expire first.
///
/// For a dated future, verifies the returned contract's delivery month matches
/// the requested month: NYMEX energy contracts (`CL`, `MCL`, `NG`) expire in
/// the calendar month prior to their delivery month, so IB's `YYYYMM` filter
/// on `lastTradeDateOrContractMonth` can match the expiry month instead (e.g.
/// returning March `MCLH7` when February `MCLG7` was asked for). When that
/// happens, falls back to listing all active months for `(root, exchange)` and
/// selecting the exact contract month.
pub(crate) fn look_up_instrument(client: &Client, instrument: &Instrument) -> Result<Vec<Listed>, Error> {
    if let Instrument::Future { root, exchange, month: Some(target) } = instrument {
        let matched = |found: Vec<Listed>| -> Vec<Listed> {
            found.into_iter().filter(|c| c.month.is_none_or(|m| m == *target)).collect()
        };
        match look_up(client, &asked(instrument)) {
            Ok(found) => {
                let exact = matched(found);
                if !exact.is_empty() {
                    return Ok(exact);
                }
            }
            Err(Error::Said { code: NO_CONTRACT, .. }) => {}
            Err(err) => return Err(err),
        }
        let all = Instrument::Future { root: root.clone(), exchange: exchange.clone(), month: None };
        let found = look_up(client, &asked(&all))?;
        return Ok(found.into_iter().filter(|c| c.month == Some(*target)).collect());
    }
    look_up(client, &asked(instrument))
}

/// Every contract IB has for `contract`, soonest to expire first.
pub(crate) fn look_up(client: &Client, contract: &Body) -> Result<Vec<Listed>, Error> {
    let mut found = client.ask(
        CONTRACT,
        |request| Body::new().int(1, request).message(2, contract),
        Vec::new(),
        |found: &mut Vec<Listed>, message: Message<'_>| {
            if message.id == CONTRACT_ROW
                && let Some(contract) = message.fields.get(2)
            {
                found.extend(listed(contract.fields(), message.fields.get(3).map(|details| details.fields())));
            }
            message.id == CONTRACT_END
        },
        ANSWER,
    )?;
    found.sort_by_key(|listed| listed.expires);
    Ok(found)
}

fn continuing(root: &str, exchange: &str) -> Body {
    let body = Body::new().text(2, symbols::future_symbol(root)).text(3, "CONTFUT");
    body.text(8, symbols::exchange_at_ib(exchange)).text(12, root)
}

/// A contract IB sent, with its details when it sent those.
pub(crate) fn listed(contract: Fields<'_>, details: Option<Fields<'_>>) -> Option<Listed> {
    let text = |tag| contract.get(tag).map_or("", |value| value.text());
    let (kind, class, local, expiry) = (text(3), text(12), text(11), text(4));
    let future = matches!(kind, "FUT" | "CONTFUT");
    let magnifier = details.and_then(|d| d.get(5)).map_or(1, |value| value.int()).max(1) as f64;
    let tick = details.and_then(|d| d.get(2)).and_then(|value| value.decimal()).filter(|tick| *tick > 0.0);
    let last_day = Some(text(21)).filter(|day| !day.is_empty()).unwrap_or(expiry);
    Some(Listed {
        id: contract.get(1)?.int(),
        symbol: match kind {
            "FUT" | "CONTFUT" => class.to_string(),
            "CASH" | "CRYPTO" => format!("{}{}", text(2), text(10)),
            _ => symbols::stock_from_ib(text(2)),
        },
        exchange: symbols::exchange_from_ib(text(8)).to_string(),
        month: match future {
            true => symbols::month_of(local, class, expiry)
                .or_else(|| details.and_then(|d| d.get(8)).and_then(|value| Month::parse(value.text()))),
            false => None,
        },
        expires: future.then(|| date(last_day)).flatten(),
        tick: tick.map(|tick| tick * magnifier),
        point: contract.get(7).and_then(|value| value.double()).filter(|n| *n > 0.0).unwrap_or(1.0) / magnifier,
        currency: text(10).to_string(),
        kind: match kind {
            "FUT" | "CONTFUT" => Kind::Future,
            "STK" => Kind::Stock,
            _ => Kind::Other,
        },
        local: local.to_string(),
    })
}

/// What a price of `instrument` is made of: a currency pair and an index
/// have no trades of their own at IB.
fn shown(instrument: &Instrument) -> &'static str {
    match instrument {
        Instrument::Fx { .. } => "MIDPOINT",
        Instrument::Crypto { .. } => "AGGTRADES",
        _ => "TRADES",
    }
}

/// How long to ask for, in IB's words, to reach back `seconds`.
fn duration(seconds: i64, size: BarSize) -> String {
    let days = (seconds + 86_399) / 86_400;
    match size {
        BarSize::Second => format!("{} S", seconds.clamp(30, 1800)),
        _ if days > 365 => format!("{} Y", (days + 364) / 365),
        _ => format!("{} D", days.max(1)),
    }
}

fn utc(at: i64) -> String {
    let (days, seconds) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    let (year, month, day) = civil(days);
    format!("{year:04}{month:02}{day:02}-{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// The date `days` after 1970-01-01, and back.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

fn days_of(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn bar(fields: Fields<'_>) -> Option<Bar> {
    let mut bar = Bar { at: i64::MIN, open: f64::NAN, high: f64::NAN, low: f64::NAN, close: f64::NAN, volume: 0.0 };
    for (tag, value) in fields {
        match tag {
            1 => {
                let text = value.text();
                bar.at = match (text.len(), date(text)) {
                    (8, Some((year, month, day))) => days_of(year.into(), month.into(), day.into()) * 86_400,
                    _ => text.parse().ok()?,
                }
            }
            2 => bar.open = value.double()?,
            3 => bar.high = value.double()?,
            4 => bar.low = value.double()?,
            5 => bar.close = value.double()?,
            // -1 where a series has no volume.
            6 => bar.volume = value.decimal().unwrap_or(0.0).max(0.0),
            _ => {}
        }
    }
    (bar.at != i64::MIN && bar.open.is_finite() && bar.high.is_finite() && bar.low.is_finite() && bar.close.is_finite())
        .then_some(bar)
}

/// Market data from one gateway, shared by whoever charts from it.
/// Connects when first asked for something.
pub struct Market {
    inner: Arc<Inner>,
}

struct Inner {
    endpoint: Endpoint,
    /// Held while connecting, so that two charts opened at once make one
    /// connection.
    client: Mutex<Option<Arc<Client>>>,
    /// IB's number for each month of a future asked for so far.
    months: Mutex<HashMap<Instrument, i64>>,
    watches: Mutex<HashMap<u64, Arc<Watching>>>,
    next: AtomicU64,
    /// A thread is bringing the connection back.
    returning: AtomicBool,
    retired: AtomicBool,
}

/// What moves the price of a thing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Prints {
    #[default]
    Trades,
    /// A currency pair: the middle of its bid and ask.
    Middle,
    /// An index, which is worked out and never traded.
    Levels,
}

struct Watching {
    instrument: Instrument,
    /// It is being started: finding its month takes a moment.
    starting: AtomicBool,
    prints: Prints,
    hear: Mutex<Box<dyn FnMut(Live) + Send>>,
    /// The requests feeding it, and the message that ends each.
    requests: Mutex<Vec<(i64, u32)>>,
    over: AtomicBool,
}

impl Watching {
    fn say(&self, live: Live) {
        if !self.over.load(Ordering::Acquire) {
            lock(&self.hear)(live);
        }
    }
}

/// An open watch. Dropping it ends it.
pub struct Watch {
    market: Weak<Inner>,
    number: u64,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let Some(market) = self.market.upgrade() else { return };
        let Some(watching) = lock(&market.watches).remove(&self.number) else { return };
        watching.over.store(true, Ordering::Release);
        let requests = std::mem::take(&mut *lock(&watching.requests));
        // Never waits for a connection being made.
        let client = market.client.try_lock().ok().and_then(|client| client.clone());
        if let Some(client) = client {
            for (request, cancel) in requests {
                client.forget(request);
                let _ = client.send(cancel, &Body::new().int(1, request));
            }
        }
    }
}

impl Market {
    pub fn new(endpoint: Endpoint) -> Market {
        Market {
            inner: Arc::new(Inner {
                endpoint,
                client: Mutex::default(),
                months: Mutex::default(),
                watches: Mutex::default(),
                next: AtomicU64::new(1),
                returning: AtomicBool::new(false),
                retired: AtomicBool::new(false),
            }),
        }
    }

    /// Every contract IB lists for `instrument`: a root's months, oldest
    /// first, or the one thing it names.
    pub fn listed(&self, instrument: &Instrument) -> Result<Vec<Listed>, Error> {
        look_up_instrument(&*self.inner.client()?, instrument)
    }

    /// The month IB's continuous series of `root` is in now. Refused when
    /// IB answers for another root, as it does with full-size silver for
    /// micro silver.
    pub fn front(&self, root: &str, exchange: &str) -> Result<Listed, Error> {
        let contract = continuing(root, exchange);
        let found = look_up(&*self.inner.client()?, &contract)?;
        found
            .into_iter()
            .find(|found: &Listed| found.symbol == root && found.month.is_some())
            .ok_or_else(|| Error::Protocol(format!("IB has no continuous series of {root}")))
    }

    /// The bars of `instrument` starting in `from..until`, oldest first;
    /// up to now with no `until`. A future is one month's: a root is
    /// refused here, since IB's own continuous series takes no `until` and
    /// answers another contract's bars for some roots.
    pub fn bars(&self, instrument: &Instrument, size: BarSize, from: i64, until: Option<i64>) -> Result<Vec<Bar>, Error> {
        if let Instrument::Future { month: None, .. } = instrument {
            return Err(Error::Protocol("bars are one contract's: name the month".into()));
        }
        if until.is_some_and(|until| from >= until) {
            return Ok(Vec::new());
        }
        let contract = self.inner.contract(&*self.inner.client()?, instrument)?;
        self.history(contract, shown(instrument), size, from, until)
    }

    /// IB's own continuous series of `root`, as traded, up to now, for a
    /// root [`Market::front`] has a month of.
    pub fn continuous(&self, root: &str, exchange: &str, size: BarSize, from: i64) -> Result<Vec<Bar>, Error> {
        self.history(continuing(root, exchange), "TRADES", size, from, None)
    }

    fn history(&self, contract: Body, shown: &str, size: BarSize, from: i64, until: Option<i64>) -> Result<Vec<Bar>, Error> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
        let end = until.unwrap_or(now);
        if from >= end {
            return Ok(Vec::new());
        }
        let client = self.inner.client()?;
        let mut number = 0;
        let answer = client.ask(
            HISTORY,
            |request| {
                number = request;
                Body::new()
                    .int(1, request)
                    .message(2, &contract)
                    .text(3, &until.map(utc).unwrap_or_default())
                    .text(4, size.name())
                    .text(5, &duration(end - from, size))
                    .text(7, shown)
                    .int(8, 2)
            },
            Vec::new(),
            |bars: &mut Vec<Bar>, message: Message<'_>| {
                if message.id == BARS {
                    bars.extend(message.fields.filter(|(tag, _)| *tag == 2).filter_map(|(_, row)| bar(row.fields())));
                }
                message.id == BARS
            },
            HISTORY_ANSWER,
        );
        // Left running, it would hold up the next one.
        if answer == Err(Error::Timeout) {
            let _ = client.send(CANCEL_HISTORY, &Body::new().int(1, number));
        }
        let mut bars = answer?;
        bars.retain(|bar| bar.at >= from && until.is_none_or(|until| bar.at < until));
        Ok(bars)
    }

    /// Hear the trades of `instrument`, on the thread that reads them.
    /// Returns before anything touches the network.
    pub fn watch(&self, instrument: &Instrument, hear: impl FnMut(Live) + Send + 'static) -> Watch {
        let number = self.inner.next.fetch_add(1, Ordering::Relaxed);
        let watching = Arc::new(Watching {
            instrument: instrument.clone(),
            starting: AtomicBool::new(false),
            prints: match instrument {
                Instrument::Fx { .. } => Prints::Middle,
                Instrument::Index { .. } => Prints::Levels,
                _ => Prints::Trades,
            },
            hear: Mutex::new(Box::new(hear)),
            requests: Mutex::default(),
            over: AtomicBool::new(false),
        });
        lock(&self.inner.watches).insert(number, watching.clone());
        let inner = self.inner.clone();
        let spawned = std::thread::Builder::new().name("ibkr watch".into()).spawn(move || match inner.client() {
            Ok(client) => inner.start(&client, &watching),
            Err(error) => {
                watching.say(Live::Lost(error));
                inner.come_back();
            }
        });
        // With no thread to be had, the watch is one that hears nothing.
        drop(spawned);
        Watch { market: Arc::downgrade(&self.inner), number }
    }

    /// Hang up. What is asked for next connects again.
    pub fn close(&self) {
        lock(&self.inner.client).take();
    }
}

impl Drop for Market {
    fn drop(&mut self) {
        self.inner.retired.store(true, Ordering::Release);
        self.close();
    }
}

impl Inner {
    /// `instrument` as bars and trades are asked for. One month of a future
    /// is asked for by IB's number for it, since asked for by its month IB
    /// may answer the one that expires then: see [`look_up_instrument`].
    fn contract(&self, client: &Client, instrument: &Instrument) -> Result<Body, Error> {
        let Instrument::Future { exchange, month: Some(_), .. } = instrument else {
            return Ok(asked(instrument));
        };
        let known = lock(&self.months).get(instrument).copied();
        let id = match known {
            Some(id) => id,
            None => {
                let found = look_up_instrument(client, instrument)?;
                let id = found
                    .first()
                    .map(|listed| listed.id)
                    .ok_or_else(|| Error::Said { code: NO_CONTRACT, message: "IB does not list that month".into() })?;
                lock(&self.months).insert(instrument.clone(), id);
                id
            }
        };
        Ok(Body::new().int(1, id).text(8, symbols::exchange_at_ib(exchange)))
    }

    /// The connection, made if there is none.
    fn client(self: &Arc<Self>) -> Result<Arc<Client>, Error> {
        let mut held = lock(&self.client);
        if let Some(client) = held.as_ref().filter(|client| !client.is_closed()) {
            return Ok(client.clone());
        }
        let mut last = Error::ClientInUse;
        for number in CLIENTS {
            let weak = Arc::downgrade(self);
            let rest = move |event: Event<'_>| {
                let Some(inner) = weak.upgrade() else { return };
                match event {
                    Event::Closed => inner.lost(),
                    Event::Stray(_, code, _) | Event::Notice(code, _) => inner.servers(code),
                    _ => {}
                }
            };
            match Client::connect(&self.endpoint, number, CONNECT, rest) {
                Ok(client) => {
                    client.send(DATA_TYPE, &Body::new().int(1, LIVE_ELSE_DELAYED))?;
                    let client = Arc::new(client);
                    *held = Some(client.clone());
                    return Ok(client);
                }
                Err(Error::ClientInUse) => last = Error::ClientInUse,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }

    /// The gateway lost IB's servers, or has them again. What it was
    /// sending may be sent again or not, and what printed meanwhile was
    /// missed either way, so everything starts afresh on a new connection.
    fn servers(&self, code: i64) {
        match client::servers(code) {
            Some(false) => {
                let watches: Vec<_> = lock(&self.watches).values().cloned().collect();
                for watching in watches {
                    watching.say(Live::Lost(Error::Unreachable("the gateway has lost its connection to IB".into())));
                }
            }
            Some(true) => {
                // Not waited for: whoever holds it is connecting already.
                if let Some(client) = self.client.try_lock().ok().and_then(|client| client.clone()) {
                    client.close();
                }
            }
            None => {}
        }
    }

    /// The connection dropped, or was hung up.
    fn lost(self: &Arc<Self>) {
        let watches: Vec<_> = lock(&self.watches).values().cloned().collect();
        for watching in &watches {
            lock(&watching.requests).clear();
            watching.say(Live::Lost(Error::Closed));
        }
        if !watches.is_empty() {
            self.come_back();
        }
    }

    /// Connect again and start every watch again, on a thread of its own,
    /// for as long as anybody is watching.
    fn come_back(self: &Arc<Self>) {
        if self.returning.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("ibkr return".into()).spawn(move || {
            let mut wait = BACKOFF;
            loop {
                std::thread::sleep(wait);
                let Some(inner) = weak.upgrade() else { return };
                if inner.retired.load(Ordering::Acquire) || lock(&inner.watches).is_empty() {
                    inner.returning.store(false, Ordering::Release);
                    return;
                }
                if let Ok(client) = inner.client() {
                    inner.returning.store(false, Ordering::Release);
                    let watches: Vec<_> = lock(&inner.watches).values().cloned().collect();
                    for watching in watches.iter().filter(|watching| lock(&watching.requests).is_empty()) {
                        inner.start(&client, watching);
                    }
                    return;
                }
                wait = (wait * 2).min(BACKOFF_CAP);
            }
        });
        if spawned.is_err() {
            self.returning.store(false, Ordering::Release);
        }
    }

    /// Find what is watched and hear it, unless that is under way.
    fn start(self: &Arc<Self>, client: &Arc<Client>, watching: &Arc<Watching>) {
        if watching.starting.swap(true, Ordering::AcqRel) {
            return;
        }
        let found = self.contract(client, &watching.instrument);
        if let Ok(contract) = &found {
            self.hear(client, watching, contract);
        }
        watching.starting.store(false, Ordering::Release);
        if let Err(error) = found {
            // Refused, it would be refused again.
            let refused = matches!(error, Error::Said { .. });
            watching.say(Live::Lost(error));
            if !refused {
                self.come_back();
            }
        }
    }

    /// Tick by tick, unless what is watched has no trades.
    fn hear(self: &Arc<Self>, client: &Arc<Client>, watching: &Arc<Watching>, contract: &Body) {
        if watching.prints != Prints::Trades {
            return self.stream(client, watching, contract);
        }
        let request = client.next_id();
        let (weak, held, told) = (Arc::downgrade(self), Arc::downgrade(client), watching.clone());
        let quoted = contract.clone();
        // IB answers nothing until the first trade, which a quiet contract
        // may not have for hours: said now, and corrected if refused.
        watching.say(Live::Watching { delayed: false });
        let hear = move |event: Event<'_>| match event {
            Event::Message(message) if message.id == TICK => {
                if let Some(trade) = tick(message.fields) {
                    told.say(Live::Trade(trade));
                }
            }
            // Not the login's to have, or one too many: the quotes have it.
            Event::Error(..) => {
                if let (Some(inner), Some(client)) = (weak.upgrade(), held.upgrade()) {
                    client.forget(request);
                    lock(&told.requests).retain(|(held, _)| *held != request);
                    inner.stream(&client, &told, &quoted);
                }
            }
            _ => {}
        };
        let body = Body::new().int(1, request).message(2, contract).text(3, "AllLast");
        self.request(client, watching, request, hear, (TICK_BY_TICK, CANCEL_TICK_BY_TICK), &body);
    }

    /// From the streaming quotes, live or late.
    fn stream(self: &Arc<Self>, client: &Arc<Client>, watching: &Arc<Watching>, contract: &Body) {
        let request = client.next_id();
        let told = watching.clone();
        let mut quotes = Quotes { prints: watching.prints, ..Quotes::default() };
        let hear = move |event: Event<'_>| match event {
            Event::Message(message) if message.id == DATA_TYPE_IS => {
                let delayed = message.fields.get(2).is_some_and(|kind| kind.int() >= 3);
                told.say(Live::Watching { delayed });
            }
            Event::Message(message) => {
                if let Some(trade) = quotes.hear(message) {
                    told.say(Live::Trade(trade));
                }
            }
            Event::Error(code, message) => told.say(Live::Lost(Error::Said { code, message: message.to_string() })),
            _ => {}
        };
        let ticks = if watching.prints == Prints::Trades { "233" } else { "" };
        let body = Body::new().int(1, request).message(2, contract).text(3, ticks);
        self.request(client, watching, request, hear, (MARKET_DATA, CANCEL_MARKET_DATA), &body);
    }

    fn request(
        &self,
        client: &Client,
        watching: &Watching,
        request: i64,
        hear: impl FnMut(Event<'_>) + Send + 'static,
        (start, cancel): (u32, u32),
        body: &Body,
    ) {
        lock(&watching.requests).push((request, cancel));
        if client.listen(request, hear).is_err() || client.send(start, body).is_err() {
            return;
        }
        // Ended while this was being asked for: nobody else will cancel it.
        if watching.over.load(Ordering::Acquire) {
            client.forget(request);
            let _ = client.send(cancel, &Body::new().int(1, request));
        }
    }
}

/// A trade of its own, from TickByTickData. One reported late or outside
/// the market moves no price.
fn tick(fields: Fields<'_>) -> Option<Trade> {
    let trade = fields.get(3)?.fields();
    let (mut at, mut price, mut size, mut counts) = (0, None, 0.0, true);
    for (tag, value) in trade {
        match tag {
            1 => at = value.int(),
            2 => counts = value.fields().all(|(_, flag)| flag.int() == 0),
            3 => price = value.double(),
            4 => size = value.decimal().unwrap_or(0.0),
            _ => {}
        }
    }
    (counts && at > 0).then_some(Trade { price: price?, size, at_nanos: at * 1_000_000_000 })
}

/// Trades worked out of streaming quotes.
#[derive(Default)]
struct Quotes {
    prints: Prints,
    bid: Option<f64>,
    ask: Option<f64>,
    /// Late data has no trade in one piece: a price, the day's volume and
    /// the trade's time come one after another, the time last.
    last: Option<f64>,
    volume: Option<f64>,
    counted: Option<f64>,
    middle: Option<f64>,
    at: i64,
}

impl Quotes {
    fn hear(&mut self, message: Message<'_>) -> Option<Trade> {
        let kind = message.fields.get(2)?.int();
        let value = message.fields.get(3)?;
        match (message.id, kind) {
            // Bid and ask, live or late.
            (TICK_PRICE, 1 | 66) => self.bid = value.double().filter(|price| *price > 0.0),
            (TICK_PRICE, 2 | 67) => self.ask = value.double().filter(|price| *price > 0.0),
            (TICK_PRICE, 4) if self.prints == Prints::Levels => {
                return value.double().filter(|price| *price > 0.0).and_then(now_at);
            }
            (TICK_PRICE, 68) => self.last = value.double().filter(|price| *price > 0.0),
            (TICK_SIZE, 74) => self.volume = value.decimal(),
            (TICK_TEXT, 48) => return gathered(value.text()),
            (TICK_TEXT, 88) => return self.late(value.text().parse().ok()?),
            _ => return None,
        }
        (self.prints == Prints::Middle).then(|| self.moved()).flatten()
    }

    fn moved(&mut self) -> Option<Trade> {
        let middle = (self.bid? + self.ask?) / 2.0;
        if self.middle.replace(middle) == Some(middle) {
            return None;
        }
        now_at(middle)
    }

    fn late(&mut self, at: i64) -> Option<Trade> {
        if at < self.at {
            return None;
        }
        self.at = at;
        let price = self.last?;
        let size = match (self.volume, self.counted) {
            (Some(volume), Some(counted)) => (volume - counted).max(0.0),
            _ => 0.0,
        };
        self.counted = self.volume.or(self.counted);
        Some(Trade { price, size, at_nanos: at * 1_000_000_000 })
    }
}

/// A price that comes with no time of its own.
fn now_at(price: f64) -> Option<Trade> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(Trade { price, size: 0.0, at_nanos: now.as_nanos() as i64 })
}

/// `price;size;time in ms;day's volume;vwap;one trade`, IB's RTVolume. A
/// trade that moves no price has none written.
fn gathered(text: &str) -> Option<Trade> {
    let mut parts = text.split(';');
    let price = parts.next()?.parse().ok().filter(|price: &f64| price.is_finite())?;
    let size = parts.next()?.parse().ok().filter(|size: &f64| size.is_finite() && *size >= 0.0)?;
    let at: i64 = parts.next()?.parse().ok()?;
    Some(Trade { price, size, at_nanos: at.checked_mul(1_000_000)? })
}

/// Is a gateway there and taking programs? What it lists, when it is.
pub fn probe(endpoint: &Endpoint, timeout: Duration) -> Result<Vec<String>, Error> {
    let started = Instant::now();
    for number in CLIENTS.rev() {
        let left = timeout.checked_sub(started.elapsed()).ok_or(Error::Timeout)?;
        match Client::connect(endpoint, number, left, |_| {}) {
            Err(Error::ClientInUse) => {}
            other => return other.map(|client| client.accounts().to_vec()),
        }
    }
    Err(Error::ClientInUse)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::fake::Gateway;

    const SOON: Duration = Duration::from_secs(3);

    fn future(root: &str, exchange: &str) -> Instrument {
        Instrument::Future { root: root.into(), exchange: exchange.into(), month: Some(Month { year: 2027, month: 3 }) }
    }

    fn number(request: &crate::fake::Request) -> i64 {
        request.fields().get(1).unwrap().int()
    }

    fn trade(of: i64, at: i64, price: f64, size: &str) -> Body {
        let last = Body::new().int(1, at).double(3, price).text(4, size);
        Body::new().int(1, of).int(2, 2).message(3, &last)
    }

    fn refusal(of: i64, code: i64) -> (u32, Body) {
        (4, Body::new().int(1, of).int(3, code).text(4, "not subscribed"))
    }

    /// March of ES, as the gateway lists it: what a chart of it asks for
    /// before anything else.
    fn march(of: i64) -> Vec<(u32, Body)> {
        let listed = Body::new().int(1, 77).text(2, "ES").text(3, "FUT").text(4, "20270319").double(7, 50.0);
        let listed = listed.text(8, "CME").text(10, "USD").text(11, "ESH7").text(12, "ES");
        vec![(CONTRACT_ROW, Body::new().int(1, of).message(2, &listed)), (CONTRACT_END, Body::new().int(1, of))]
    }

    #[test]
    fn dates_go_both_ways() {
        for days in [-1, 0, 59, 11_016, 20_811, 20_812, 47_541] {
            let (year, month, day) = civil(days);
            assert_eq!(days_of(year, month, day), days, "{year}-{month}-{day}");
        }
        assert_eq!(utc(1_798_110_540), "20261224-11:09:00");
    }

    #[test]
    fn a_future_is_asked_for_by_symbol_and_class() {
        let silver = asked(&future("SIL", "COMEX"));
        let text = |body: &Body, tag| body.fields().get(tag).map(|value| value.text().to_string());
        assert_eq!(text(&silver, 2).as_deref(), Some("SI"));
        assert_eq!(text(&silver, 12).as_deref(), Some("SIL"));
        assert_eq!(text(&silver, 4).as_deref(), Some("202703"));
        assert_eq!(text(&asked(&future("KC", "ICEUS")), 8).as_deref(), Some("NYBOT"));
        let share = Instrument::Stock { symbol: "BRK.B".into(), primary: None, currency: "USD".into() };
        assert_eq!(text(&asked(&share), 2).as_deref(), Some("BRK B"));
    }

    /// Corn as IB sends it: dollars for the multiplier and the tick, cents
    /// for the price.
    #[test]
    fn a_contract_is_told_in_the_units_it_is_quoted_in() {
        let corn = Body::new().int(1, 5).text(2, "ZC").text(3, "FUT").text(4, "20270312 13:20:00 US/Central");
        let corn = corn.double(7, 5000.0).text(8, "CBOT").text(10, "USD").text(11, "ZCH7").text(12, "ZC");
        let details = Body::new().text(2, "0.0025").int(5, 100);
        let listed = listed(corn.fields(), Some(details.fields())).unwrap();
        assert_eq!((listed.tick, listed.point), (Some(0.25), 50.0));
        assert_eq!((listed.month, listed.expires), (Some(Month { year: 2027, month: 3 }), Some((2027, 3, 12))));
    }

    #[test]
    fn bars_come_within_what_was_asked() {
        let gateway = Gateway::start(|id, request| {
            if id == CONTRACT {
                return march(number(request));
            }
            if id != HISTORY {
                return Vec::new();
            }
            assert_eq!(request.fields().get(5).unwrap().text(), "1 D");
            let row = |at: &str| Body::new().text(1, at).double(2, 1.0).double(3, 2.0).double(4, 0.5).double(5, 1.5).text(6, "7");
            let bars = ["900", "960", "1020", "1080"].iter().fold(Body::new().int(1, number(request)), |b, at| b.message(2, &row(at)));
            vec![(BARS, bars)]
        });
        let market = Market::new(gateway.endpoint());
        let bars = market.bars(&future("ES", "CME"), BarSize::Minute, 960, Some(1080)).unwrap();
        assert_eq!(bars.iter().map(|bar| bar.at).collect::<Vec<_>>(), [960, 1020]);
        assert_eq!(bars[0].volume, 7.0);
        let root = Instrument::Future { root: "ES".into(), exchange: "CME".into(), month: None };
        assert!(market.bars(&root, BarSize::Minute, 0, None).is_err());
    }

    /// Asked for micro silver's continuous series, IB answers full-size.
    #[test]
    fn a_front_month_is_the_roots_own_or_none() {
        let gateway = Gateway::start(|id, request| {
            if id != CONTRACT {
                return Vec::new();
            }
            let silver = Body::new().int(1, 9).text(2, "SI").text(3, "CONTFUT").text(4, "20270329").double(7, 5000.0);
            let silver = silver.text(8, "COMEX").text(11, "SIH7").text(12, "SI");
            let of = number(request);
            vec![(CONTRACT_ROW, Body::new().int(1, of).message(2, &silver)), (CONTRACT_END, Body::new().int(1, of))]
        });
        let market = Market::new(gateway.endpoint());
        assert_eq!(market.front("SI", "COMEX").unwrap().month, Some(Month { year: 2027, month: 3 }));
        assert!(market.front("SIL", "COMEX").is_err());
    }

    #[test]
    fn trades_come_tick_by_tick_and_again_after_a_drop() {
        let gateway = Gateway::start(|id, request| match id {
            CONTRACT => march(number(request)),
            TICK_BY_TICK => vec![(TICK, trade(number(request), 100, 7450.25, "3"))],
            _ => Vec::new(),
        });
        let market = Market::new(gateway.endpoint());
        let (tell, told) = mpsc::channel();
        let watch = market.watch(&future("ES", "CME"), move |live| drop(tell.send(live)));
        let first = Trade { price: 7450.25, size: 3.0, at_nanos: 100_000_000_000 };
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Watching { delayed: false });
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Trade(first));
        gateway.drop_everyone();
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Lost(Error::Closed));
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Watching { delayed: false });
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Trade(first));
        drop(watch);
        assert!(told.recv_timeout(SOON).is_err(), "nothing after it ended");
    }

    #[test]
    fn ibs_servers_going_and_coming_back_starts_the_trades_again() {
        let gateway = Gateway::start(|id, request| match id {
            CONTRACT => march(number(request)),
            TICK_BY_TICK => vec![(TICK, trade(number(request), 100, 7450.25, "3"))],
            _ => Vec::new(),
        });
        let market = Market::new(gateway.endpoint());
        let (tell, told) = mpsc::channel();
        let _watch = market.watch(&future("ES", "CME"), move |live| drop(tell.send(live)));
        let next = |wanted: &str, is: fn(&Live) -> bool| while !is(&told.recv_timeout(SOON).expect(wanted)) {};
        let said = |code| Body::new().int(1, -1).int(3, code).text(4, "connectivity");
        next("a trade", |live| matches!(live, Live::Trade(_)));
        gateway.push(4, &said(1100));
        next("lost", |live| matches!(live, Live::Lost(Error::Unreachable(_))));
        gateway.push(4, &said(1101));
        next("watching again", |live| matches!(live, Live::Watching { .. }));
        next("a trade again", |live| matches!(live, Live::Trade(_)));
    }

    /// What the paper login heard: no tick by tick, and late quotes.
    #[test]
    fn with_no_live_data_trades_come_late_and_say_so() {
        let gateway = Gateway::start(|id, request| {
            let of = number(request);
            let size = |n: &str| (TICK_SIZE, Body::new().int(1, of).int(2, 74).text(3, n));
            let at = |t: &str| (TICK_TEXT, Body::new().int(1, of).int(2, 88).text(3, t));
            let price = |p| (TICK_PRICE, Body::new().int(1, of).int(2, 68).double(3, p));
            match id {
                CONTRACT => march(of),
                TICK_BY_TICK => vec![refusal(of, 10189)],
                MARKET_DATA => vec![
                    (DATA_TYPE_IS, Body::new().int(1, of).int(2, 3)),
                    refusal(of, 10167),
                    size("500"),
                    price(7456.5),
                    at("100"),
                    size("504"),
                    price(7456.75),
                    at("101"),
                ],
                _ => Vec::new(),
            }
        });
        let market = Market::new(gateway.endpoint());
        let (tell, told) = mpsc::channel();
        let _watch = market.watch(&future("ES", "CME"), move |live| drop(tell.send(live)));
        let at = |price, size, second: i64| Live::Trade(Trade { price, size, at_nanos: second * 1_000_000_000 });
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Watching { delayed: false });
        assert_eq!(told.recv_timeout(SOON).unwrap(), Live::Watching { delayed: true });
        assert_eq!(told.recv_timeout(SOON).unwrap(), at(7456.5, 0.0, 100), "the day's volume is no trade's");
        assert_eq!(told.recv_timeout(SOON).unwrap(), at(7456.75, 4.0, 101));
    }

    #[test]
    fn a_gathered_trade_is_read_and_nonsense_is_not() {
        let read = gathered("7450.25;3;1798110540123;120034;7448.1;true").unwrap();
        assert_eq!((read.price, read.size, read.at_nanos), (7450.25, 3.0, 1_798_110_540_123_000_000));
        for text in ["", ";0;1798110540123;1;1;true", "nan;1;5;", "7450;1"] {
            assert_eq!(gathered(text), None, "{text}");
        }
    }

    #[test]
    fn a_trade_that_moves_no_price_is_left_out() {
        let last = Body::new().int(1, 100).message(2, &Body::new().flag(2, true)).double(3, 1.0).text(4, "1");
        assert_eq!(tick(Body::new().int(1, 1).message(3, &last).fields()), None);
    }

    /// A gateway with two months of micro crude, which answers February with
    /// March: March stops trading in February.
    fn crude() -> (Gateway, Arc<Mutex<Vec<(u32, i64)>>>) {
        let month = |id, expires: &str, local: &str| {
            let body = Body::new().int(1, id).text(2, "MCL").text(3, "FUT").text(4, expires).double(7, 100.0);
            body.text(8, "NYMEX").text(10, "USD").text(11, local).text(12, "MCL")
        };
        let (feb, mar) = (month(201, "20270119", "MCLG7"), month(202, "20270219", "MCLH7"));
        // What was asked for, and by which of IB's numbers.
        let heard: Arc<Mutex<Vec<(u32, i64)>>> = Arc::default();
        let hears = heard.clone();
        let gateway = Gateway::start(move |id, request| {
            let of = number(request);
            let Some(asked) = request.fields().get(2).map(|asked| asked.fields()) else { return Vec::new() };
            if matches!(id, CONTRACT | HISTORY | TICK_BY_TICK) {
                lock(&hears).push((id, asked.get(1).map_or(0, |id| id.int())));
            }
            let row = |month: &Body| (CONTRACT_ROW, Body::new().int(1, of).message(2, month));
            let end = (CONTRACT_END, Body::new().int(1, of));
            match (id, asked.get(4).map_or("", |month| month.text())) {
                (CONTRACT, "202702") => vec![row(&mar), end],
                (CONTRACT, "") => vec![row(&feb), row(&mar), end],
                (CONTRACT, _) => vec![refusal(of, NO_CONTRACT)],
                (HISTORY, _) => vec![(BARS, Body::new().int(1, of))],
                (TICK_BY_TICK, _) => vec![(TICK, trade(of, 100, 61.5, "1"))],
                _ => Vec::new(),
            }
        });
        (gateway, heard)
    }

    fn micro_crude(month: u32) -> Instrument {
        Instrument::Future { root: "MCL".into(), exchange: "NYMEX".into(), month: Some(Month { year: 2027, month }) }
    }

    #[test]
    fn a_month_is_its_delivery_not_the_one_that_expires_then() {
        let (gateway, _) = crude();
        let market = Market::new(gateway.endpoint());
        let found = market.listed(&micro_crude(2)).unwrap();
        assert_eq!(found.iter().map(|listed| listed.local.as_str()).collect::<Vec<_>>(), ["MCLG7"]);
        assert!(market.listed(&micro_crude(5)).unwrap().is_empty(), "never another month in its place");
    }

    /// The chart is of the contract the orders go to: its bars and its
    /// trades are asked for by IB's number, found once.
    #[test]
    fn bars_and_trades_are_of_the_very_month() {
        let (gateway, heard) = crude();
        let market = Market::new(gateway.endpoint());
        market.bars(&micro_crude(2), BarSize::Minute, 0, Some(60)).unwrap();
        market.bars(&micro_crude(2), BarSize::Minute, 60, Some(120)).unwrap();
        let (tell, told) = mpsc::channel();
        let _watch = market.watch(&micro_crude(2), move |live| drop(tell.send(live)));
        while !matches!(told.recv_timeout(SOON).expect("a trade"), Live::Trade(_)) {}
        assert_eq!(*lock(&heard), [(CONTRACT, 0), (CONTRACT, 0), (HISTORY, 201), (HISTORY, 201), (TICK_BY_TICK, 201)]);

        let refused = market.bars(&micro_crude(5), BarSize::Minute, 0, Some(60));
        assert!(matches!(refused, Err(Error::Said { code: NO_CONTRACT, .. })), "{refused:?}");
    }

    #[test]
    fn a_gateway_is_probed() {
        let gateway = Gateway::start(|_, _| Vec::new());
        assert_eq!(probe(&gateway.endpoint(), SOON).unwrap(), [crate::fake::ACCOUNT]);
    }
}
