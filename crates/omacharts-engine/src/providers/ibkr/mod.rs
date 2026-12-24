//! Charts from Interactive Brokers, through the TWS or IB Gateway running
//! on this machine or another: futures, shares, indexes, currencies.
//!
//! The protocol is [`ibkr`]'s, and so are IB's names for things. This
//! layer says what the feed serves, asks for bars, and folds the trades as
//! they print into the bar that is forming ([`super::live`]).
//!
//! **One connection, made by the first chart.** Nothing here runs, and no
//! connection is made, until something charts from it.
//!
//! **A root is IB's own continuous series**, as traded, and its live
//! trades are those of the month that series is in, which IB says. Where
//! IB has none, as for micro silver, a root is its front month alone.
//!
//! **Live or late, and it says which.** A login with no live data for an
//! exchange is given the same a quarter of an hour late, and the chart is
//! told so ([`Provider::delay_minutes`]).

pub mod setup;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

use ::ibkr::symbols::{Instrument as Named, Month};
use ::ibkr::{BarSize, Market};

use crate::bars::{Bar, Timeframe, Unit};
use crate::contracts;
use crate::exchanges::registry;
use crate::provider::{Capability, FetchFailure, Provider, ProviderError, Sink, Stream, Subscription, Update};
use crate::providers::live::{serve, Clock, Event, Fold, Heard, Live, Load, Trade};
use crate::specs::root_of;
use crate::symbols::{Instrument, InstrumentKind};

/// How the feed is offered.
pub const LISTED: crate::providers::Listed = crate::providers::Listed {
    id: "ibkr",
    label: "Interactive Brokers",
    serves: "Futures, stocks, indexes and currencies from your TWS or IB Gateway",
    covers: "Futures, stocks, indexes, FX",
    build: |_| Box::new(Ibkr),
    setup: Some(&setup::Setup),
    experimental: false,
    gate: None,
    login: None,
};

const CAPABILITIES: &[Capability] = &[
    Capability { timeframe: Timeframe::minutes(1), history_days: None, max_request_days: None },
    Capability { timeframe: Timeframe::minutes(5), history_days: None, max_request_days: None },
    Capability { timeframe: Timeframe::minutes(15), history_days: None, max_request_days: None },
    Capability { timeframe: Timeframe::minutes(30), history_days: None, max_request_days: None },
    Capability { timeframe: Timeframe::hours(1), history_days: None, max_request_days: None },
    Capability { timeframe: Timeframe::days(1), history_days: None, max_request_days: None },
];

const DAY: i64 = 86_400;

/// How far back one request reaches. IB answers the last few days of
/// minutes within a second and a month of them not in half a minute, so a
/// chart starts with what comes at once and reads on as it is scrolled.
fn depth(timeframe: Timeframe) -> i64 {
    match (timeframe.unit, timeframe.count) {
        (Unit::Minute, ..15) => 5 * DAY,
        (Unit::Minute, _) => 10 * DAY,
        (Unit::Hour, _) => 30 * DAY,
        _ => 730 * DAY,
    }
}

fn size_of(timeframe: Timeframe) -> Result<BarSize, ProviderError> {
    Ok(match (timeframe.unit, timeframe.count) {
        (Unit::Minute, 1) => BarSize::Minute,
        (Unit::Minute, 5) => BarSize::Minutes5,
        (Unit::Minute, 15) => BarSize::Minutes15,
        (Unit::Minute, 30) => BarSize::Minutes30,
        (Unit::Hour, 1) => BarSize::Hour,
        (Unit::Day, 1) => BarSize::Day,
        _ => return Err(ProviderError::Unsupported(format!("{timeframe:?} bars"))),
    })
}

/// IB's name and exchange for an index, for those asked of a gateway.
/// Anything else is left to another feed rather than guessed.
const INDEXES: &[(&str, &str, &str)] = &[
    ("GSPC", "SPX", "CBOE"),
    ("NDX", "NDX", "NASDAQ"),
    ("IXIC", "COMP", "NASDAQ"),
    ("DJI", "INDU", "CME"),
    ("RUT", "RUT", "RUSSELL"),
    ("VIX", "VIX", "CBOE"),
    ("SOX", "SOX", "PHLX"),
    ("GDAXI", "DAX", "EUREX"),
    ("IBEX", "IBEX", "MEFFRV"),
    ("N225", "N225", "OSE.JPN"),
];

/// The exchange at IB of a listing with this suffix, and what it is
/// priced in.
const LISTINGS: &[(&str, &str, &str)] = &[("MC", "BM", "EUR"), ("DE", "IBIS", "EUR")];

/// This instrument as this feed's requests and the bar cache name it, if
/// it serves it: a future as itself, and anything else with its kind in
/// front, since `ES` is a share too.
pub fn ibkr_symbol(instrument: &Instrument) -> Option<String> {
    if let Some(explicit) = instrument.override_for(LISTED.id) {
        return Some(explicit.to_string());
    }
    let symbol = instrument.symbol.as_str();
    match instrument.kind {
        InstrumentKind::FutureRoot => registry().contract_exchange(root_of(symbol)).map(|_| symbol.to_string()),
        InstrumentKind::Equity | InstrumentKind::Etf => match instrument.suffix.as_deref() {
            None => Some(format!("stock:{symbol}:USD")),
            Some(suffix) => LISTINGS
                .iter()
                .find(|(ours, ..)| *ours == suffix)
                .map(|(_, exchange, currency)| format!("stock:{symbol}:{currency}:{exchange}")),
        },
        InstrumentKind::Index => INDEXES
            .iter()
            .find(|(ours, ..)| *ours == symbol)
            .map(|(_, theirs, exchange)| format!("index:{theirs}:{exchange}")),
        InstrumentKind::Fx => (symbol.len() == 6 && symbol.is_ascii()).then(|| format!("fx:{symbol}")),
        InstrumentKind::Crypto => None,
    }
}

/// What [`ibkr_symbol`] named, as the crate asks IB for it. A root has no
/// month.
fn named(symbol: &str) -> Option<Named> {
    let mut parts = symbol.split(':');
    let (first, rest) = (parts.next()?, parts.collect::<Vec<_>>());
    Some(match (first, rest.as_slice()) {
        (_, []) => {
            let root = root_of(first).to_string();
            let exchange = registry().contract_exchange(&root)?.to_string();
            let month = match root == first {
                true => None,
                false => Some(contracts::parse(first, contracts::today())?.1),
            };
            let month = month.and_then(|month| Month::parse(&month.first_day().format("%Y%m").to_string()));
            Named::Future { root, exchange, month }
        }
        ("stock", [symbol, currency, rest @ ..]) => Named::Stock {
            symbol: symbol.to_string(),
            currency: currency.to_string(),
            primary: rest.first().map(|exchange| exchange.to_string()),
        },
        ("index", [symbol, exchange]) => Named::Index { symbol: symbol.to_string(), exchange: exchange.to_string() },
        ("fx", [pair]) => {
            let (base, quote) = pair.split_at_checked(3)?;
            Named::Fx { base: base.into(), quote: quote.into() }
        }
        _ => return None,
    })
}

/// The one market-data connection, and where it is to.
static MARKET: Mutex<Option<(::ibkr::Endpoint, Arc<Market>)>> = Mutex::new(None);
/// A day, and the month a root's series was in on it.
type Front = (chrono::NaiveDate, Option<String>);
/// The month IB's continuous series of each root is in, and the day it was
/// asked: `None` where IB has no such series.
static FRONTS: Mutex<Option<HashMap<String, Front>>> = Mutex::new(None);
/// What IB has said this login has no data of, by symbol: passed over for
/// the next feed that has it, until the connection is made afresh.
static LACKED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Has IB said that a kind of instrument comes late to this login?
static LATE: [AtomicBool; 6] = [const { AtomicBool::new(false) }; 6];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn market() -> Result<Arc<Market>, ProviderError> {
    let endpoint = setup::endpoint().ok_or_else(|| ProviderError::NeedsSetup(setup::NOT_SET_UP.into()))?;
    let mut held = lock(&MARKET);
    match held.as_ref() {
        Some((at, market)) if *at == endpoint => Ok(market.clone()),
        _ => {
            let market = Arc::new(Market::new(endpoint.clone()));
            *held = Some((endpoint, market.clone()));
            Ok(market)
        }
    }
}

pub(super) fn connected() -> bool {
    lock(&MARKET).is_some()
}

/// Done with the gateway: the connection closes, and what was learned on
/// it is forgotten.
fn hang_up() {
    let held = lock(&MARKET).take();
    drop(held);
    *lock(&FRONTS) = None;
    *lock(&LACKED) = None;
    for late in &LATE {
        late.store(false, Ordering::Release);
    }
}

fn late(kind: InstrumentKind) -> &'static AtomicBool {
    &LATE[kind as usize]
}

/// How late IB is for a kind of instrument, where it is.
fn lateness(kind: InstrumentKind) -> u32 {
    match kind {
        InstrumentKind::FutureRoot => 10,
        _ => 15,
    }
}

fn kind_of(named: &Named) -> InstrumentKind {
    match named {
        Named::Future { .. } => InstrumentKind::FutureRoot,
        Named::Stock { .. } => InstrumentKind::Equity,
        Named::Index { .. } => InstrumentKind::Index,
        Named::Fx { .. } => InstrumentKind::Fx,
        Named::Crypto { .. } => InstrumentKind::Crypto,
    }
}

fn map_err(error: ::ibkr::Error) -> ProviderError {
    use ::ibkr::Error;
    match error {
        Error::Unreachable(why) => ProviderError::Offline(why),
        // No such contract.
        Error::Said { code: 200, .. } => ProviderError::NotFound,
        // The history farm's answer to having nothing, among others.
        Error::Said { code: 162, message } if message.contains("pacing violation") => ProviderError::RateLimited,
        Error::Said { message, .. } if message.contains("not subscribed") => ProviderError::NotSubscribed(message),
        Error::Said { message, .. } => ProviderError::Unsupported(message),
        error => ProviderError::Network(error.to_string()),
    }
}

/// The month IB's continuous series of `root` is in, asked once a day and
/// told to [`crate::contracts`], so that a chart's bars, its live trades
/// and an order on it are the same month's. `None` where IB has no series
/// of it.
fn series_month(market: &Market, root: &str, exchange: &str) -> Result<Option<String>, ProviderError> {
    let today = contracts::today();
    if let Some((_, front)) = lock(&FRONTS).get_or_insert_default().get(root).filter(|(on, _)| *on == today) {
        return Ok(front.clone());
    }
    let front = match market.front(root, exchange) {
        Ok(listed) => listed
            .month
            .and_then(|month| contracts::Month::new(month.year, month.month))
            .map(|month| contracts::symbol(root, month)),
        Err(::ibkr::Error::Protocol(_) | ::ibkr::Error::Said { code: 200, .. }) => None,
        Err(error) => return Err(map_err(error)),
    };
    if let Some(front) = &front {
        contracts::supply_front(root, front);
    }
    lock(&FRONTS).get_or_insert_default().insert(root.to_string(), (today, front.clone()));
    Ok(front)
}

/// What `symbol`'s live trades are, and orders on it: itself, or a root's
/// front month.
fn traded(market: &Market, symbol: &str) -> Result<Named, ProviderError> {
    match named(symbol).ok_or(ProviderError::NotFound)? {
        Named::Future { root, exchange, month: None } => {
            let front = match series_month(market, &root, &exchange)? {
                Some(front) => front,
                None => contracts::front(&root, contracts::today()).ok_or(ProviderError::NotFound)?.symbol,
            };
            named(&front).ok_or(ProviderError::NotFound)
        }
        named => Ok(named),
    }
}

fn fetch(symbol: &str, timeframe: Timeframe, from: i64, until: Option<i64>) -> Result<Vec<Bar>, ProviderError> {
    let bars = fetched(symbol, timeframe, from, until);
    if let Err(ProviderError::NotSubscribed(_)) = &bars {
        lock(&LACKED).get_or_insert_default().insert(symbol.to_string());
    }
    bars
}

fn fetched(symbol: &str, timeframe: Timeframe, from: i64, until: Option<i64>) -> Result<Vec<Bar>, ProviderError> {
    let size = size_of(timeframe)?;
    let market = market()?;
    let bars = match named(symbol).ok_or(ProviderError::NotFound)? {
        Named::Future { root, exchange, month: None } if series_month(&market, &root, &exchange)?.is_some() => {
            // The continuous series is only ever answered up to now.
            let mut bars = market.continuous(&root, &exchange, size, from).map_err(map_err)?;
            bars.retain(|bar| until.is_none_or(|until| bar.at < until));
            bars
        }
        _ => market.bars(&traded(&market, symbol)?, size, from, until).map_err(map_err)?,
    };
    let bar = |bar: ::ibkr::Bar| Bar {
        ts: bar.at,
        open: bar.open,
        high: bar.high,
        low: bar.low,
        close: bar.close,
        volume: bar.volume,
    };
    Ok(bars.into_iter().map(bar).collect())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// One subscription's life, on a thread of its own.
#[allow(clippy::too_many_arguments)]
fn stream(
    symbol: String,
    timeframe: Timeframe,
    since: Option<i64>,
    sink: Sink,
    stop: Arc<AtomicBool>,
    events: mpsc::Receiver<Event>,
    sender: mpsc::Sender<Event>,
) {
    let say = |update: Update| {
        if !stop.load(Ordering::Acquire) {
            sink(update);
        }
    };
    // Everything of this is late by as much when IB sends it late: the
    // history stops short of now by what the trades are behind.
    let behind = Arc::new(AtomicI64::new(0));
    // A gateway that is not up yet is waited for: the crate goes on
    // knocking for a watch, and this does for the month to watch.
    let mut said = false;
    let (market, of) = loop {
        let found = market().and_then(|market| traded(&market, &symbol).map(|of| (market, of)));
        match found {
            Ok(found) => break found,
            Err(error) => {
                if !std::mem::replace(&mut said, true) {
                    say(Update::Lost(FetchFailure::from(&error)));
                }
                if !matches!(error, ProviderError::Offline(_) | ProviderError::Network(_)) {
                    return;
                }
                match events.recv_timeout(std::time::Duration::from_secs(3)) {
                    Ok(Event::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    _ => {}
                }
            }
        }
    };
    let kind = kind_of(&of);
    let (heard, lag) = (sender.clone(), behind.clone());
    // Lost, or not begun: the next word of watching is a cue to load. Told
    // of again otherwise only to say the data is late.
    let mut lost = true;
    let _watch = market.watch(&of, move |live| {
        let event = match live {
            ::ibkr::Live::Watching { delayed } => {
                late(kind).store(delayed, Ordering::Release);
                lag.store(if delayed { i64::from(lateness(kind)) * 60 } else { 0 }, Ordering::Release);
                match std::mem::replace(&mut lost, false) {
                    true => Heard::Watching,
                    false => return,
                }
            }
            ::ibkr::Live::Trade(trade) => {
                Heard::Trade(Trade { price: trade.price, size: trade.size, at_nanos: trade.at_nanos })
            }
            ::ibkr::Live::Lost(error) => {
                lost = true;
                Heard::Lost(FetchFailure::from(&map_err(error)))
            }
        };
        let _ = heard.send(Event::Live(event));
    });
    let clock: Clock = Arc::new(move || {
        let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(i64::MAX);
        now - behind.load(Ordering::Acquire) * 1_000_000_000
    });
    let root = root_of(&symbol).to_string();
    let load: Load = Box::new(move |from| fetch(&symbol, timeframe, from, None));
    serve(&events, sender, Fold::new(timeframe, &root), since, depth(timeframe), load, clock, &say, &stop);
}

/// Nothing in it: the connection belongs to the first fetch.
pub struct Ibkr;

impl Stream for Ibkr {
    fn subscribe(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        since: Option<i64>,
        sink: Sink,
    ) -> Result<Box<dyn Subscription>, ProviderError> {
        size_of(timeframe)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (events, inbox) = mpsc::channel();
        let (symbol, sender, stopping) = (symbol.to_string(), events.clone(), stop.clone());
        std::thread::Builder::new()
            .name("omacharts ibkr stream".into())
            .spawn(move || stream(symbol, timeframe, since, sink, stopping, inbox, sender))
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        Ok(Box::new(Live { stop, events }))
    }
}

impl Provider for Ibkr {
    fn id(&self) -> &'static str {
        LISTED.id
    }

    fn label(&self) -> &'static str {
        LISTED.label
    }

    /// None, until IB has said this login's data comes late.
    fn delay_minutes(&self, kind: InstrumentKind) -> u32 {
        let kind = if kind == InstrumentKind::Etf { InstrumentKind::Equity } else { kind };
        if late(kind).load(Ordering::Acquire) { lateness(kind) } else { 0 }
    }

    fn native_symbol(&self, instrument: &Instrument) -> Option<String> {
        let symbol = ibkr_symbol(instrument)?;
        let lacked = lock(&LACKED).as_ref().is_some_and(|lacked| lacked.contains(&symbol));
        (!lacked).then_some(symbol)
    }

    fn could_serve(&self, instrument: &Instrument) -> bool {
        ibkr_symbol(instrument).is_some()
    }

    fn charted_contract(&self, instrument: &Instrument) -> Option<String> {
        if instrument.kind != InstrumentKind::FutureRoot {
            return None;
        }
        let symbol = self.symbol_for(instrument)?;
        match root_of(&symbol) == symbol {
            true => contracts::front(&symbol, contracts::today()).map(|front| front.symbol),
            false => Some(symbol),
        }
    }

    fn capabilities(&self) -> &'static [Capability] {
        CAPABILITIES
    }

    fn continuity(&self) -> crate::continuous::Continuity {
        crate::continuous::Continuity::native(&[crate::continuous::Adjustment::AsTraded])
    }

    fn bars(&self, symbol: &str, timeframe: Timeframe, since: Option<i64>) -> Result<Vec<Bar>, ProviderError> {
        fetch(symbol, timeframe, since.unwrap_or_else(|| now() - depth(timeframe)), None)
    }

    fn bars_between(&self, symbol: &str, timeframe: Timeframe, since: i64, until: i64) -> Result<Vec<Bar>, ProviderError> {
        fetch(symbol, timeframe, since, Some(until))
    }

    /// A root's minutes only as far as its first load: IB answers its
    /// series up to now alone, so a span further back is all of it again,
    /// and more minutes than it answers in time.
    fn reaches_back(&self, symbol: &str, timeframe: Timeframe) -> Option<i64> {
        size_of(timeframe).ok()?;
        let root = !symbol.contains(':') && root_of(symbol) == symbol;
        (!root || timeframe.unit != Unit::Minute).then(|| depth(timeframe))
    }

    fn contracts(&self, root: &str) -> Result<Vec<(String, chrono::NaiveDate)>, ProviderError> {
        let named = named(root).ok_or(ProviderError::NotFound)?;
        let listed = market()?.listed(&named).map_err(map_err)?;
        Ok(listed
            .into_iter()
            .filter_map(|listed| {
                let (month, (year, on, day)) = (listed.month?, listed.expires?);
                let month = contracts::Month::new(month.year, month.month)?;
                Some((contracts::symbol(root, month), chrono::NaiveDate::from_ymd_opt(year, on, day)?))
            })
            .collect())
    }

    fn stream(&self) -> Option<&dyn Stream> {
        Some(self)
    }

    fn retire(&self) {
        hang_up();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instrument(kind: InstrumentKind, symbol: &str) -> Instrument {
        Instrument { symbol: symbol.into(), kind, ..crate::providers::live::placeholder() }
    }

    /// Every root the app knows goes to IB under IB's name and class, and
    /// each of its months too.
    #[test]
    fn every_futures_root_is_named() {
        let table = include_str!("../../contracts.tsv");
        let roots: Vec<&str> = table.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split('\t').next()).collect();
        assert!(roots.len() > 40);
        for root in roots {
            assert_eq!(ibkr_symbol(&instrument(InstrumentKind::FutureRoot, root)).as_deref(), Some(root));
            let dated = format!("{root}H7");
            assert_eq!(ibkr_symbol(&instrument(InstrumentKind::FutureRoot, &dated)).as_deref(), Some(dated.as_str()));
            let Some(Named::Future { root: whole, month: None, .. }) = named(root) else { panic!("{root}") };
            let Some(Named::Future { root: of, month: Some(month), .. }) = named(&dated) else { panic!("{dated}") };
            assert_eq!((whole.as_str(), of.as_str()), (root, root));
            assert_eq!((month.year, month.month), (2027, 3), "{dated}");
        }
    }

    #[test]
    fn a_share_is_never_taken_for_a_future() {
        let of = |kind, symbol| ibkr_symbol(&instrument(kind, symbol));
        assert_eq!(of(InstrumentKind::Equity, "ES").as_deref(), Some("stock:ES:USD"));
        assert!(matches!(named("stock:ES:USD"), Some(Named::Stock { .. })));
        assert_eq!(of(InstrumentKind::Index, "GSPC").as_deref(), Some("index:SPX:CBOE"));
        assert_eq!(of(InstrumentKind::Index, "BSESN"), None, "not guessed at");
        assert_eq!(of(InstrumentKind::Fx, "EURUSD").as_deref(), Some("fx:EURUSD"));
        assert_eq!(of(InstrumentKind::FutureRoot, "ZZZ"), None);
        let madrid = Instrument { suffix: Some("MC".into()), ..instrument(InstrumentKind::Equity, "SAN") };
        let Some(Named::Stock { primary, currency, .. }) = ibkr_symbol(&madrid).as_deref().and_then(named) else {
            panic!("a share in Madrid")
        };
        assert_eq!((primary.as_deref(), currency.as_str()), (Some("BM"), "EUR"));
    }

    /// What the account has no subscription to is the next feed's to chart,
    /// and may still be chosen by hand.
    #[test]
    fn what_is_not_subscribed_to_is_passed_over() {
        let words = "Historical Market Data Service error message:The required market data packages are not subscribed.";
        let refused = map_err(::ibkr::Error::Said { code: 162, message: words.into() });
        assert_eq!(FetchFailure::from(&refused), FetchFailure::NotSubscribed);
        let pair = instrument(InstrumentKind::Fx, "NOKSEK");
        assert_eq!(Ibkr.symbol_for(&pair).as_deref(), Some("fx:NOKSEK"));
        lock(&LACKED).get_or_insert_default().insert("fx:NOKSEK".into());
        assert_eq!(Ibkr.symbol_for(&pair), None);
        assert!(Ibkr.could_serve(&pair));
    }

    /// Building it, and asking it everything a settings page does, makes
    /// no connection.
    #[test]
    fn it_costs_nothing_until_it_is_charted_from() {
        let feed = Ibkr;
        feed.capabilities();
        feed.symbol_for(&instrument(InstrumentKind::FutureRoot, "ES"));
        feed.charted_contract(&instrument(InstrumentKind::FutureRoot, "ES"));
        feed.delay_minutes(InstrumentKind::FutureRoot);
        crate::providers::SignIn::access(&setup::Setup);
        assert!(!connected());
        assert!(matches!(feed.bars("ES", Timeframe::minutes(1), None), Err(ProviderError::NeedsSetup(_))));
        assert!(!connected());
    }
}
