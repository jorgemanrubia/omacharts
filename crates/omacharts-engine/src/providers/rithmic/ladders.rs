//! Rithmic's volume at price: minute ladders from the history plant, and
//! live ones folded from the trades the session already hears.
//!
//! History is the plant's volume-profile minute bars as they come: bid and
//! ask volume and trade counts at each price, minute by minute, nothing
//! rebuilt from ticks. Live, each trade on the front month goes into a
//! [`Tape`] — the session's trade buffer and the forming minute — through a
//! watch on the one subscription the session holds for the contract: a
//! chart's bars and its ladders are two listeners on one feed, and Rithmic
//! is asked for the contract's trades once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use crate::exchanges::registry;
use crate::ladders::{to_tick, Forming, Ladder, Minute, Side};
use crate::provider::{LadderSink, LadderUpdate, Ladders, PrintSink, ProviderError, Subscription};
use crate::studies::orders::{Aggressor, Print};
use crate::ticks::{Tape, Trade, DEFAULT_CAPACITY};

use super::{exchange_of, map_err, session, Rithmic, CME_GROUP};

/// How far back the history plant's minute ladders are asked for, in days:
/// as far back as a chart's own intraday bars go, so a session profile has
/// a ladder under every session an hourly chart shows. The plant answers
/// the whole span in one request — ninety days of ES is some 74,000 minutes
/// — and a span is asked for once and kept. A root is asked for no further
/// back than the oldest of its months still trading took over
/// ([`Ladders::history_since`]), which for a quarterly root is about as far. Days older than this that the
/// store kept from earlier runs are still drawn; they are only never asked
/// for.
const HISTORY_DAYS: u32 = super::INTRADAY_DAYS;

/// A minute from the plant, as a ladder of whole ticks.
pub fn minute_of(found: &rithmic::LadderMinute, tick_size: f64) -> Minute {
    let mut ladder = Ladder::with_capacity(found.prices.len());
    for (i, price) in found.prices.iter().enumerate() {
        let tick = to_tick(*price, tick_size);
        let at = |values: &[u64]| values.get(i).copied().unwrap_or(0);
        let count = |values: &[u32]| values.get(i).copied().unwrap_or(0);
        for (size, side, trades) in [
            (at(&found.bid), Side::Sell, count(&found.bid_trades)),
            (at(&found.ask), Side::Buy, count(&found.ask_trades)),
            (at(&found.unknown), Side::Unknown, count(&found.unknown_trades)),
        ] {
            if size > 0 || trades > 0 {
                ladder.add_trade(tick, size, side, trades);
            }
        }
    }
    // The bar's volume is the plant's; anything it counts that no price
    // carries is volume with no known side.
    let priced = ladder.sides.volume();
    ladder.sides.unknown += found.volume.saturating_sub(priced);
    Minute {
        ts: found.start,
        open: found.open,
        high: found.high,
        low: found.low,
        close: found.close,
        volume: found.volume.max(priced),
        ladder,
    }
}

fn side_of(trade: &rithmic::Trade) -> Side {
    match trade.aggressor {
        Some(rithmic::Side::Buy) => Side::Buy,
        Some(rithmic::Side::Sell) => Side::Sell,
        None => Side::Unknown,
    }
}

/// What the watch's thread hears.
enum Event {
    Live(rithmic::Live),
    Stop,
}

struct Watching {
    stop: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
}

impl Subscription for Watching {}

impl Drop for Watching {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.events.send(Event::Stop);
    }
}

/// Fold what the session hears into `tape`, and say so: the forming minute
/// after each print, a minute as it seals, and a drop — or a start over
/// after prints were missed — as a drop, followed by the feed resumed once
/// the session is watching again.
fn fold(events: &mpsc::Receiver<Event>, mut tape: Tape, say: &dyn Fn(LadderUpdate), stop: &AtomicBool) {
    let tick_size = tape.forming.tick_size();
    // Heard from the session at all: a Watching after this is a return.
    let mut started = false;
    for event in events {
        if stop.load(Ordering::Acquire) {
            return;
        }
        match event {
            Event::Stop => return,
            Event::Live(rithmic::Live::Trade(trade)) => {
                let print = Trade {
                    ts_nanos: trade.at_nanos,
                    price_tick: to_tick(trade.price, tick_size),
                    size: trade.size,
                    side: side_of(&trade),
                };
                if let Some(sealed) = tape.push(print) {
                    say(LadderUpdate::Sealed { minute: sealed, covered: tape.forming.covered() });
                }
                if let Some(forming) = tape.forming.current() {
                    say(LadderUpdate::Forming(forming.clone()));
                }
            }
            // The first Watching starts the feed; a later one, or one after
            // a loss, is the session starting over, after a reconnect or
            // missed prints, and what it missed can be asked for now.
            Event::Live(rithmic::Live::Watching { .. }) => {
                if tape.forming.is_connected() || tape.forming.current().is_some() {
                    say(LadderUpdate::Dropped(tape.forming.disconnect()));
                }
                if std::mem::replace(&mut started, true) {
                    say(LadderUpdate::Resumed);
                }
            }
            // Volume at a price is counted from the prints heard: the one a
            // subscription opens with may be in a minute the plant has.
            Event::Live(rithmic::Live::Last(_)) => {}
            Event::Live(rithmic::Live::Lost(_)) => {
                started = true;
                if tape.forming.is_connected() || tape.forming.current().is_some() {
                    say(LadderUpdate::Dropped(tape.forming.disconnect()));
                }
            }
        }
    }
}

/// One event on a live Rithmic minute/trade stream opened with [`stream_minutes`].
///
/// Folded by the same [`Forming`] and [`Minute`] ladder machinery charts use, on a
/// single underlying Rithmic subscription with no duplicate watches.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    /// Subscription active (or re-established / rolled) on `contract`.
    Watching { contract: String },
    /// One raw print as it arrived (24-byte [`Trade`]).
    Trade(Trade),
    /// A one-minute bar just sealed on the arrival of the first print in a
    /// newer minute: its exact volume-at-price [`Minute`] ladder paired with
    /// the exact prints that were folded into it (whose sizes sum to
    /// `minute.volume`). `covered` is the contiguous span `[from, to)` of
    /// complete minutes covered since the stream connected (`None` until a
    /// minute starting on the dot has sealed, as on a mid-minute join).
    Sealed { minute: Minute, trades: Vec<Trade>, covered: Option<(i64, i64)> },
    /// The stream restarted or rolled while a minute was open; carries any
    /// partial minute that was forming before the reset.
    Dropped(Option<Minute>),
    /// The underlying Rithmic watch reported a loss; always emitted (even
    /// before the first trade), carrying both the error and any partial minute
    /// that was forming.
    Lost { error: rithmic::Error, partial: Option<Minute> },
}

/// Historical volume-at-price minute ladders for `symbol` over `from..to`
/// (unix seconds), stitched across contract rolls the same way charts read
/// them, using a caller-supplied [`rithmic::Client`].
pub fn history_minutes(
    client: &rithmic::Client,
    symbol: &str,
    tick_size: f64,
    from: i64,
    to: i64,
) -> Result<Vec<Minute>, rithmic::Error> {
    let exchange = exchange_of(symbol);
    let mut minutes = Vec::new();
    for (contract, from, to) in contracts_of(symbol, chrono::Utc::now().timestamp(), from, to) {
        let contract = match contract {
            Some(contract) => contract,
            None => client.front_month(symbol, exchange)?,
        };
        let found = client.ladders(&contract, exchange, from, to)?;
        // Each plant minute let go as it is turned into a ladder: ninety
        // days is some 74,000 of them, and holding both at once doubles it.
        minutes.extend(found.into_iter().map(|m| minute_of(&m, tick_size)));
    }
    Ok(minutes)
}

struct StreamState {
    forming: Forming,
    trades: Vec<Trade>,
}

impl StreamState {
    fn new(tick_size: f64) -> Self {
        Self { forming: Forming::new(tick_size), trades: Vec::new() }
    }
}

/// Subscribe to live trades on `symbol` through `client`, folding them into a
/// [`Forming`] minute ladder inline and delivering synchronized [`StreamEvent`]s
/// (raw prints, sealed one-minute ladders paired with the exact prints folded
/// into them, and watch/drop/loss notifications).
///
/// **Threading and delivery contract:**
/// - `sink` runs on Rithmic's shared connection callback thread (after the
///   internal fold lock is released). Keep `sink` fast and non-panicking
///   (e.g. send to a channel) so it never stalls other listeners on the same
///   connection.
/// - On a closed client, `sink` may be invoked synchronously with
///   [`StreamEvent::Lost`] before `stream_minutes` returns.
/// - Dropping the returned [`rithmic::Watch`] unsubscribes asynchronously; a
///   few already-queued events may still reach `sink` afterwards.
/// - A minute seals when the first print of a newer minute arrives; in a quiet
///   market with no prints, [`StreamEvent::Sealed`] does not fire until the
///   next trade arrives.
pub fn stream_minutes(
    client: &rithmic::Client,
    symbol: &str,
    tick_size: f64,
    sink: impl Fn(StreamEvent) + Send + Sync + 'static,
) -> rithmic::Watch {
    let state = Mutex::new(StreamState::new(tick_size));
    let hear = move |live: rithmic::Live| {
        let mut emitted = Vec::with_capacity(2);
        {
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            fold_stream(&mut st, live, &mut emitted);
        }
        for event in emitted {
            sink(event);
        }
    };
    if crate::specs::root_of(symbol) == symbol {
        client.watch(symbol, exchange_of(symbol), hear)
    } else {
        client.watch_contract(&super::spelled(symbol), exchange_of(symbol), hear)
    }
}

fn fold_stream(state: &mut StreamState, live: rithmic::Live, out: &mut Vec<StreamEvent>) {
    let tick_size = state.forming.tick_size();
    match live {
        rithmic::Live::Watching { contract } => {
            if state.forming.is_connected() || state.forming.current().is_some() {
                state.trades.clear();
                out.push(StreamEvent::Dropped(state.forming.disconnect()));
            }
            out.push(StreamEvent::Watching { contract });
        }
        rithmic::Live::Trade(trade) => {
            let print = Trade {
                ts_nanos: trade.at_nanos,
                price_tick: to_tick(trade.price, tick_size),
                size: trade.size,
                side: side_of(&trade),
            };
            if let Some(sealed) =
                state.forming.push(print.ts_nanos, print.price_tick, print.size, print.side)
            {
                let trades = std::mem::take(&mut state.trades);
                out.push(StreamEvent::Sealed {
                    minute: sealed,
                    trades,
                    covered: state.forming.covered(),
                });
            }
            state.trades.push(print);
            out.push(StreamEvent::Trade(print));
        }
        rithmic::Live::Last(_) => {}
        rithmic::Live::Lost(error) => {
            state.trades.clear();
            let partial = if state.forming.is_connected() || state.forming.current().is_some() {
                state.forming.disconnect()
            } else {
                None
            };
            out.push(StreamEvent::Lost { error, partial });
        }
    }
}

/// What `symbol` is read from over `from..to` at unix time `now`, oldest
/// first, each contract as Rithmic spells it: a root's months still
/// trading, each over its own span, and `None` for the front one, which
/// Rithmic is asked for. A dated contract is its own.
fn contracts_of(symbol: &str, now: i64, from: i64, to: i64) -> Vec<(Option<String>, i64, i64)> {
    if crate::specs::root_of(symbol) != symbol {
        return vec![(Some(super::spelled(symbol)), from, to)];
    }
    crate::continuous::month_spans(symbol, now, from, to)
        .into_iter()
        .map(|(month, from, to)| (month.map(|month| super::spelled(&crate::continuous::contract(symbol, month))), from, to))
        .collect()
}

impl Ladders for Rithmic {
    /// Every contract on a CME group exchange: the history plant has
    /// volume-profile minute bars for any of them.
    fn serves(&self, symbol: &str) -> bool {
        registry().contract_exchange(crate::specs::root_of(symbol)).is_some_and(|exchange| CME_GROUP.contains(&exchange))
    }

    fn history_days(&self) -> u32 {
        HISTORY_DAYS
    }

    /// A root is charted as Rithmic's own continuous series, as traded:
    /// each month while it was front. The month rolled from trades on for a
    /// week or so, and the plant serves it until it expires, so the root is
    /// read from each month still trading over its own span, and from no
    /// further back than the oldest of them took over. A dated contract is
    /// itself all the way back.
    fn history_since(&self, symbol: &str, now: i64) -> Option<i64> {
        match crate::specs::root_of(symbol) == symbol {
            true => crate::continuous::trading_months(symbol, now).last().map(|(_, since)| *since),
            false => None,
        }
    }

    fn rolls(&self, symbol: &str, now: i64) -> Vec<i64> {
        match crate::specs::root_of(symbol) == symbol {
            true => {
                let months = crate::continuous::trading_months(symbol, now);
                months.iter().rev().skip(1).map(|(_, since)| *since).collect()
            }
            false => Vec::new(),
        }
    }

    fn minutes(&self, symbol: &str, tick_size: f64, from: i64, to: i64) -> Result<Vec<Minute>, ProviderError> {
        if !session::here() {
            return Err(ProviderError::NeedsSetup(
                "Rithmic ladders are served by the open window, which holds the one session".into(),
            ));
        }
        let login = self.login();
        let client = session::client(login).map_err(|error| map_err(login, error))?;
        history_minutes(&client, symbol, tick_size, from, to).map_err(|error| map_err(login, error))
    }

    fn watch(&self, symbol: &str, tick_size: f64, sink: LadderSink) -> Result<Box<dyn Subscription>, ProviderError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (events, inbox) = mpsc::channel();
        let sender = events.clone();
        let stopping = stop.clone();
        let root = symbol.to_string();
        let login = self.login();
        std::thread::Builder::new()
            .name("omacharts rithmic ladders".into())
            .spawn(move || {
                let say = |update: LadderUpdate| {
                    if !stopping.load(Ordering::Acquire) {
                        sink(update);
                    }
                };
                let client = match session::client(login) {
                    Ok(client) => client,
                    Err(error) => {
                        eprintln!("omacharts: Rithmic ladders of {root}: no session: {error}");
                        return;
                    }
                };
                let hear = move |live| {
                    let _ = sender.send(Event::Live(live));
                };
                let _watch = match crate::specs::root_of(&root) == root {
                    true => client.watch(&root, exchange_of(&root), hear),
                    false => client.watch_contract(&super::spelled(&root), exchange_of(&root), hear),
                };
                fold(&inbox, Tape::new(tick_size, DEFAULT_CAPACITY), &say, &stopping);
            })
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        Ok(Box::new(Watching { stop, events }))
    }

    /// The plant replays any contract it has minute ladders of a trade at a
    /// time.
    fn has_prints(&self, symbol: &str) -> bool {
        self.serves(symbol)
    }

    /// The plant's tick bars of one trade each, as far back as it keeps
    /// them: a day it has nothing of comes back empty, which is where a walk
    /// back stops.
    fn prints(&self, symbol: &str, tick_size: f64, from: i64, to: i64) -> Result<Vec<Print>, ProviderError> {
        if !session::here() {
            return Err(ProviderError::NeedsSetup(
                "Rithmic trades are served by the open window, which holds the one session".into(),
            ));
        }
        let login = self.login();
        let client = session::client(login).map_err(|error| map_err(login, error))?;
        let exchange = exchange_of(symbol);
        let mut prints = Vec::new();
        for (contract, from, to) in contracts_of(symbol, chrono::Utc::now().timestamp(), from, to) {
            let contract = match contract {
                Some(contract) => contract,
                None => client.front_month(symbol, exchange).map_err(|error| map_err(login, error))?,
            };
            let trades = client.trades(&contract, exchange, from, to).map_err(|error| map_err(login, error))?;
            prints.extend(trades.iter().map(|trade| print_of(trade, tick_size)));
        }
        Ok(prints)
    }

    /// Each trade the session hears on the contract, handed on as it comes:
    /// a third listener on the one subscription the session holds.
    fn watch_prints(&self, symbol: &str, tick_size: f64, sink: PrintSink) -> Result<Option<Box<dyn Subscription>>, ProviderError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (events, inbox) = mpsc::channel::<Event>();
        let stopping = stop.clone();
        let root = symbol.to_string();
        let login = self.login();
        std::thread::Builder::new()
            .name("omacharts rithmic trades".into())
            .spawn(move || {
                let client = match session::client(login) {
                    Ok(client) => client,
                    Err(error) => {
                        eprintln!("omacharts: Rithmic trades of {root}: no session: {error}");
                        return;
                    }
                };
                let heard = Arc::new(sink);
                let hear = {
                    let stopping = stopping.clone();
                    let root = root.clone();
                    move |live| match live {
                        rithmic::Live::Trade(trade) if !stopping.load(Ordering::Acquire) => {
                            heard(&[print_of(&trade, tick_size)]);
                        }
                        rithmic::Live::Lost(error) => eprintln!("omacharts: Rithmic trades of {root}: {error}"),
                        _ => {}
                    }
                };
                let _watch = match crate::specs::root_of(&root) == root {
                    true => client.watch(&root, exchange_of(&root), hear),
                    false => client.watch_contract(&super::spelled(&root), exchange_of(&root), hear),
                };
                // Held until the subscription is let go.
                for event in &inbox {
                    if matches!(event, Event::Stop) || stopping.load(Ordering::Acquire) {
                        return;
                    }
                }
            })
            .map_err(|error| ProviderError::Network(error.to_string()))?;
        Ok(Some(Box::new(Watching { stop, events })))
    }
}

/// A trade as large orders keep it.
fn print_of(trade: &rithmic::Trade, tick_size: f64) -> Print {
    let side = match trade.aggressor {
        Some(rithmic::Side::Buy) => Aggressor::Buy,
        Some(rithmic::Side::Sell) => Aggressor::Sell,
        None => Aggressor::Unknown,
    };
    Print::new(trade.at_nanos, to_tick(trade.price, tick_size), trade.size, side, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trade(seconds: i64, price: f64, size: u64, aggressor: Option<rithmic::Side>) -> Event {
        Event::Live(rithmic::Live::Trade(rithmic::Trade { price, size, aggressor, at_nanos: seconds * 1_000_000_000 }))
    }

    fn utc(text: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(text).unwrap().timestamp()
    }

    /// ES is read as ESZ6 in November, which took over from ESU6 on 10
    /// September, a trading day that opened at 17:00 Chicago the evening
    /// before: nothing from before that is asked of it, at any depth. A
    /// dated contract is itself all the way back.
    #[test]
    fn a_root_is_asked_back_to_where_its_front_month_took_over() {
        let rithmic = Rithmic::new();
        assert_eq!(rithmic.history_days(), 90, "as far as a chart's intraday bars");
        let november = utc("2026-11-14T15:00:00Z");
        assert_eq!(rithmic.history_since("ES", november), Some(utc("2026-09-09T22:00:00Z")));
        assert_eq!(rithmic.history_since("ESZ6", november), None);
        assert_eq!(rithmic.history_since("ESZ26", november), None);
        assert!(rithmic.rolls("ES", november).is_empty(), "one month trading");
        // After the December roll ESZ6 trades on until 18 December, and its
        // span is still read; once it has expired, ESH7's, from 10 December.
        let roll = utc("2026-12-09T23:00:00Z");
        for trading in ["2026-12-11T15:00:00Z", "2026-12-18T12:00:00Z"] {
            assert_eq!(rithmic.history_since("ES", utc(trading)), Some(utc("2026-09-09T22:00:00Z")), "{trading}");
            assert_eq!(rithmic.rolls("ES", utc(trading)), vec![roll], "{trading}");
        }
        assert_eq!(rithmic.history_since("ES", utc("2026-12-19T15:00:00Z")), Some(roll));
        assert!(rithmic.rolls("ES", utc("2026-12-19T15:00:00Z")).is_empty());
        assert!(rithmic.rolls("ESZ6", utc("2026-12-11T15:00:00Z")).is_empty());
    }

    /// Either side of a roll is read from its own month, and the front
    /// month is Rithmic's to name.
    #[test]
    fn a_root_is_read_from_each_month_over_its_own_span() {
        let roll = utc("2026-12-09T23:00:00Z");
        let (from, to) = (roll - 86_400, roll + 86_400);
        let after = utc("2026-12-11T15:00:00Z");
        assert_eq!(contracts_of("ES", after, from, to), vec![(Some("ESZ6".into()), from, roll), (None, roll, to)]);
        assert_eq!(contracts_of("ES", after, roll, to), vec![(None, roll, to)]);
        assert_eq!(contracts_of("ES", after, from, roll), vec![(Some("ESZ6".into()), from, roll)]);
        // Before the roll, and once ESZ6 has expired, one month serves it.
        assert_eq!(contracts_of("ES", roll - 3_600, from, roll), vec![(None, from, roll)]);
        assert_eq!(contracts_of("ES", utc("2026-12-19T15:00:00Z"), from, to), vec![(None, from, to)]);
        assert_eq!(contracts_of("ESZ26", after, from, to), vec![(Some("ESZ6".into()), from, to)]);
    }

    /// A trade is kept in whole ticks, its aggressor its side.
    #[test]
    fn a_trade_is_a_print_in_whole_ticks() {
        let trade = rithmic::Trade { price: 6_000.5, size: 80, aggressor: Some(rithmic::Side::Sell), at_nanos: 7 };
        let print = print_of(&trade, 0.25);
        assert_eq!((print.ts_nanos, print.tick, print.size(), print.side()), (7, 24_002, 80, Aggressor::Sell));
        let unsaid = rithmic::Trade { aggressor: None, ..trade };
        assert_eq!(print_of(&unsaid, 0.25).side(), Aggressor::Unknown);
    }

    /// A plant minute becomes a ladder of whole ticks, each side where the
    /// plant put it, and volume no price carries is volume with no side.
    #[test]
    fn a_plant_minute_is_a_ladder_of_whole_ticks() {
        let found = rithmic::LadderMinute {
            start: 600,
            open: 7625.0,
            high: 7625.5,
            low: 7625.0,
            close: 7625.25,
            volume: 40,
            prices: vec![7625.0, 7625.25, 7625.5],
            bid: vec![10, 0, 3],
            ask: vec![2, 15, 0],
            unknown: vec![0, 0, 0],
            bid_trades: vec![4, 0, 1],
            ask_trades: vec![1, 6, 0],
            unknown_trades: vec![0, 0, 0],
        };
        let minute = minute_of(&found, 0.25);
        assert_eq!(minute.ts, 600);
        assert_eq!(minute.ladder.low_tick, 30_500);
        assert_eq!(minute.ladder.at(30_500).at_bid, 10);
        assert_eq!(minute.ladder.at(30_501).at_ask, 15);
        assert_eq!(minute.ladder.at(30_502).bid_trades, 1);
        assert_eq!((minute.ladder.sides.at_bid, minute.ladder.sides.at_ask, minute.ladder.sides.unknown), (13, 17, 10));
        assert_eq!(minute.volume, 40);
    }

    /// Trades go into the forming minute, which seals when one arrives for
    /// the next; the feed starting over is a drop, so the minute it was in
    /// is never taken as complete.
    #[test]
    fn trades_build_minutes_and_a_start_over_is_a_drop() {
        let (send, events) = mpsc::channel();
        let watching = || Event::Live(rithmic::Live::Watching { contract: "ESZ6".into() });
        send.send(watching()).unwrap();
        send.send(trade(600, 7625.0, 2, Some(rithmic::Side::Buy))).unwrap();
        send.send(trade(660, 7625.0, 1, Some(rithmic::Side::Sell))).unwrap();
        send.send(trade(725, 7625.25, 3, Some(rithmic::Side::Buy))).unwrap();
        send.send(trade(726, 7625.25, 1, None)).unwrap();
        send.send(watching()).unwrap();
        send.send(Event::Stop).unwrap();
        let heard = std::cell::RefCell::new(Vec::new());
        fold(&events, Tape::new(0.25, 1_000), &|u| heard.borrow_mut().push(u), &AtomicBool::new(false));
        let heard = heard.into_inner();
        let sealed: Vec<(i64, Option<(i64, i64)>)> = heard
            .iter()
            .filter_map(|u| match u {
                LadderUpdate::Sealed { minute, covered } => Some((minute.ts, *covered)),
                _ => None,
            })
            .collect();
        // Joined on the dot at 600, so 600 on is complete.
        assert_eq!(sealed, vec![(600, Some((600, 660))), (660, Some((600, 720)))]);
        let [.., LadderUpdate::Dropped(Some(partial)), LadderUpdate::Resumed] = heard.as_slice() else {
            panic!("{heard:?}")
        };
        assert_eq!((partial.ts, partial.volume, partial.ladder.sides.unknown), (720, 4, 1));
        assert!(heard.iter().any(|u| matches!(u, LadderUpdate::Forming(m) if m.ts == 720)));
        assert_eq!(heard.iter().filter(|u| **u == LadderUpdate::Resumed).count(), 1, "the first Watching is no return");
    }

    /// A drop is a drop at once, and the session watching again is the feed
    /// resumed: the cue to ask for what it missed, said once.
    #[test]
    fn coming_back_after_a_drop_is_the_feed_resumed() {
        let (send, events) = mpsc::channel();
        let watching = || Event::Live(rithmic::Live::Watching { contract: "ESZ6".into() });
        send.send(watching()).unwrap();
        send.send(trade(600, 7625.0, 2, Some(rithmic::Side::Buy))).unwrap();
        send.send(Event::Live(rithmic::Live::Lost(rithmic::Error::Connection("connection closed".into())))).unwrap();
        send.send(watching()).unwrap();
        send.send(Event::Stop).unwrap();
        let heard = std::cell::RefCell::new(Vec::new());
        fold(&events, Tape::new(0.25, 1_000), &|u| heard.borrow_mut().push(u), &AtomicBool::new(false));
        let heard = heard.into_inner();
        let [LadderUpdate::Forming(_), LadderUpdate::Dropped(Some(partial)), LadderUpdate::Resumed] = heard.as_slice()
        else {
            panic!("{heard:?}")
        };
        assert_eq!(partial.ts, 600);
    }

    #[test]
    fn stream_minutes_emits_synchronized_sealed_ladder_and_trades() {
        let mut st = StreamState::new(0.25);
        let mut events = Vec::new();
        let t = |sec: i64, price: f64, size: u64, aggressor: Option<rithmic::Side>| {
            rithmic::Live::Trade(rithmic::Trade { price, size, aggressor, at_nanos: sec * 1_000_000_000 })
        };

        // 1. Ordered happy path + mid-minute join coverage tracking.
        fold_stream(&mut st, rithmic::Live::Watching { contract: "NQH7".into() }, &mut events);
        fold_stream(&mut st, t(610, 20_000.0, 3, Some(rithmic::Side::Buy)), &mut events);
        fold_stream(&mut st, t(615, 20_000.25, 5, Some(rithmic::Side::Sell)), &mut events);
        // Crossing into minute 660 seals partial minute 600 (joined mid-minute -> covered = None).
        fold_stream(&mut st, t(660, 20_001.0, 2, Some(rithmic::Side::Buy)), &mut events);
        // Crossing into minute 720 seals complete minute 660 (covered = Some((660, 720))).
        fold_stream(&mut st, t(720, 20_002.0, 4, Some(rithmic::Side::Buy)), &mut events);

        let sealed: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::Sealed { minute, trades, covered } => Some((minute, trades, *covered)),
                _ => None,
            })
            .collect();
        assert_eq!(sealed.len(), 2);
        assert_eq!((sealed[0].0.ts, sealed[0].0.volume, sealed[0].2), (600, 8, None));
        assert_eq!(sealed[0].1.iter().map(|p| p.size).sum::<u64>(), sealed[0].0.volume);
        assert_eq!((sealed[1].0.ts, sealed[1].0.volume, sealed[1].2), (660, 2, Some((660, 720))));
        assert_eq!(sealed[1].1.iter().map(|p| p.size).sum::<u64>(), sealed[1].0.volume);

        // 2. Same-minute reconnect discards old prints so Sealed.trades matches Sealed.minute exactly.
        events.clear();
        fold_stream(&mut st, rithmic::Live::Lost(rithmic::Error::Connection("cut".into())), &mut events);
        assert!(matches!(
            &events[0],
            StreamEvent::Lost { error: rithmic::Error::Connection(_), partial: Some(m) } if m.ts == 720 && m.volume == 4
        ));
        fold_stream(&mut st, rithmic::Live::Watching { contract: "NQH7".into() }, &mut events);
        fold_stream(&mut st, t(730, 20_003.0, 5, Some(rithmic::Side::Buy)), &mut events);
        fold_stream(&mut st, t(780, 20_004.0, 1, Some(rithmic::Side::Sell)), &mut events);
        let sealed = events
            .iter()
            .find_map(|e| match e {
                StreamEvent::Sealed { minute, trades, covered } => Some((minute, trades, *covered)),
                _ => None,
            })
            .expect("sealed after same-minute reconnect");
        assert_eq!((sealed.0.ts, sealed.0.volume, sealed.2), (720, 5, None));
        assert_eq!(sealed.1.iter().map(|p| p.size).sum::<u64>(), sealed.0.volume);

        // 3. Same-minute roll drops old contract's prints before watching new contract.
        events.clear();
        fold_stream(&mut st, rithmic::Live::Watching { contract: "NQM7".into() }, &mut events);
        assert!(matches!(&events[0], StreamEvent::Dropped(Some(m)) if m.ts == 780 && m.volume == 1));
        assert!(matches!(&events[1], StreamEvent::Watching { contract } if contract == "NQM7"));
        fold_stream(&mut st, t(790, 20_100.0, 6, Some(rithmic::Side::Buy)), &mut events);
        fold_stream(&mut st, t(840, 20_101.0, 2, Some(rithmic::Side::Buy)), &mut events);
        let sealed = events
            .iter()
            .find_map(|e| match e {
                StreamEvent::Sealed { minute, trades, covered } => Some((minute, trades, *covered)),
                _ => None,
            })
            .expect("sealed after roll");
        assert_eq!((sealed.0.ts, sealed.0.volume, sealed.2), (780, 6, None));
        assert_eq!(sealed.1.iter().map(|p| p.size).sum::<u64>(), sealed.0.volume);

        // 4. Late print stays paired with the forming minute it was folded into.
        events.clear();
        fold_stream(&mut st, t(839, 20_100.5, 7, Some(rithmic::Side::Sell)), &mut events);
        fold_stream(&mut st, t(842, 20_101.5, 11, Some(rithmic::Side::Buy)), &mut events);
        fold_stream(&mut st, t(900, 20_102.0, 1, Some(rithmic::Side::Buy)), &mut events);
        let sealed = events
            .iter()
            .find_map(|e| match e {
                StreamEvent::Sealed { minute, trades, .. } => Some((minute, trades)),
                _ => None,
            })
            .expect("sealed with late print");
        assert_eq!((sealed.0.ts, sealed.0.volume), (840, 2 + 7 + 11));
        assert_eq!(sealed.1.iter().map(|p| p.size).sum::<u64>(), sealed.0.volume);

        // 5. Lost before any trade still emits StreamEvent::Lost with the error.
        let mut fresh = StreamState::new(0.25);
        let mut fresh_events = Vec::new();
        fold_stream(&mut fresh, rithmic::Live::Lost(rithmic::Error::Refused("denied".into())), &mut fresh_events);
        assert_eq!(
            fresh_events,
            vec![StreamEvent::Lost { error: rithmic::Error::Refused("denied".into()), partial: None }]
        );
    }
}
