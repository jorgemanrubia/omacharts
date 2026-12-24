//! A live series out of trades and history: what every feed that streams
//! trades needs, and none does its own way.
//!
//! A feed hands [`serve`] what it hears, [`Heard`], and a way to fetch bars
//! from a time on. The trades are folded into the bar that is forming, and
//! a bar they were not all there for is asked for whole once it closes, so
//! the chart ends up with the feed's own history whatever was missed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use crate::bars::{Bar, Timeframe, Unit};
use crate::exchanges::registry;
use crate::provider::{FetchFailure, ProviderError, Subscription, Update};
use crate::specs::root_of;
use crate::symbols::{Instrument, InstrumentKind};

/// One trade, as any feed tells it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Trade {
    pub price: f64,
    pub size: f64,
    /// When the exchange matched it, in nanoseconds since 1970.
    pub at_nanos: i64,
}

/// What a feed's session says of a series.
pub(super) enum Heard {
    /// Trades follow from here, and whatever came before may be missing
    /// some: the cue for a snapshot.
    Watching,
    Trade(Trade),
    /// Nothing more until the next [`Heard::Watching`], and why.
    Lost(FetchFailure),
}

/// Where a trade at `ts` lands at `timeframe`: the start of its minute or
/// hour, or midnight UTC of its trading date, which is how daily bars from
/// the history plant are stamped.
pub(super) fn bucket(ts: i64, timeframe: Timeframe, root: &str) -> i64 {
    if timeframe.unit == Unit::Day {
        let instrument = Instrument { symbol: root_of(root).to_string(), kind: InstrumentKind::FutureRoot, ..placeholder() };
        let date = registry()
            .for_instrument(&instrument)
            .and_then(|schedule| schedule.trading_date(ts))
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|midnight| midnight.and_utc().timestamp());
        return date.unwrap_or(ts.div_euclid(86_400) * 86_400);
    }
    let step = timeframe.seconds().max(60);
    ts.div_euclid(step) * step
}

pub(super) fn placeholder() -> Instrument {
    Instrument {
        symbol: String::new(),
        name: String::new(),
        kind: InstrumentKind::FutureRoot,
        suffix: None,
        currency: None,
        tier: 0,
        session_origin: 0,
        overrides: Vec::new(),
        exchange: None,
        popularity: 0,
        local_name: None,
        formula: None,
    }
}

/// The bar a series is forming, from the trades that arrive.
///
/// Fed a snapshot first. The history plant's newest bar is usually the one
/// still forming, as far as the plant had got when it answered, and that
/// bar is taken as the forming one: every trade after it moves its close,
/// high and low. A trade the plant may already have counted — one matched
/// before it answered — moves the price and adds no size. Once that bar has
/// closed it is asked for again, whole, and replaces what was folded, which
/// settles any size counted twice or missed.
///
/// A snapshot that ends on a bar already closed leaves the next bar to the
/// trades, and that first bar may have missed some from before the
/// subscription began: it is asked for again the same way. Before it
/// closes, once the plant has the minute its first trade was in, the
/// minutes it has so far are asked for too and put under the trades
/// ([`Fold::mend`]): its open, and the high and low it made before
/// anybody was listening, are the market's rather than the first trade's.
///
/// A snapshot can also end short of the bar before the one forming: the
/// plant has a bar a few seconds after it closes, and a subscription that
/// starts in those seconds — a switch of chartbook is one — is answered
/// without it. Nothing else would ever fill that slot, so the first one
/// missing is asked for once it is due, with everything after it, and so
/// is a bar the plant folded as forming that closed before it answered.
///
/// The plant is not always that quick: at an open, with everybody asking,
/// it can be a minute behind. An answer without the bar asked for, and
/// with nothing after it either, is the plant still behind rather than a
/// slot nobody traded in, and the bar is asked for again, each time twice
/// as long after ([`Owed`]); the forming bar's minutes too. One that holds
/// a later bar says the slot is empty, and it is not asked again. After
/// [`PATIENCE`] misses a bar is left as it is until the next
/// [`Fold::reconcile`], which a chart coming back on screen asks for.
///
/// Only a trade for a bar older than the one forming is dropped. That bar is
/// the snapshot's, or is asked for whole.
pub(super) struct Fold {
    pub(super) timeframe: Timeframe,
    pub(super) root: String,
    /// Trades in bars that start before this are left out.
    pub(super) floor: Option<i64>,
    pub(super) forming: Option<Bar>,
    /// The snapshot's own forming bar, and when the plant answered, in
    /// nanoseconds: a trade in it matched no later than that may be in it.
    pub(super) counted: Option<(i64, i64)>,
    /// Bars that may be missing trades, or missing altogether: asked for
    /// again, with every bar after them, once they have closed.
    pub(super) partial: Vec<Owed>,
    /// Those asked for and not yet answered.
    pub(super) asked: Vec<Owed>,
    /// The oldest bar asked for [`PATIENCE`] times and never had: the next
    /// reconcile reaches back to it.
    pub(super) doubt: Option<i64>,
    /// When the plant was last asked to reconcile, in seconds.
    pub(super) reconciled: Option<i64>,
    /// The next new bar is partial.
    pub(super) fresh: bool,
    /// The forming bar the trades started part-way through, waiting for
    /// its finished minutes.
    pub(super) seed: Option<Seed>,
    /// A snapshot has arrived: until one has, there is nothing to fold into.
    pub(super) ready: bool,
    /// Snapshots asked for and not yet answered.
    pub(super) loading: usize,
    /// Trades heard while a snapshot was being fetched. The snapshot may be
    /// older than the newest of them, so they are folded onto it again.
    pub(super) heard: Vec<Trade>,
}

/// A forming bar started by the first trade heard, which the minutes
/// before that trade belong in too.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seed {
    /// The bar's start.
    start: i64,
    /// The end of the minute the first trade was in, in seconds: the
    /// minutes the plant has by then hold every trade before it.
    after: i64,
    /// The size of the trades from `after` on, which those minutes do not.
    volume: f64,
    /// When to ask for its minutes, in seconds.
    due: i64,
    /// Asked for, and not yet answered.
    asked: bool,
    /// Answers so far without its minutes.
    missed: u32,
}

/// A bar to be asked for whole, with every bar after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Owed {
    start: i64,
    /// When to ask, in seconds.
    due: i64,
    /// Answers so far that did not have it.
    missed: u32,
}

/// The plant has a closed minute a few seconds after it closes.
pub(super) const SETTLED: i64 = 30;

/// How many answers without a bar are taken for the plant being behind.
/// Asked after [`SETTLED`] and then twice as long each time, the last ask
/// is a quarter of an hour after the bar closed.
pub(super) const PATIENCE: u32 = 5;

/// How long after an answer at `asked`, in seconds, that missed a bar for
/// the `missed`th time, to ask for it again.
pub(super) fn again(asked: i64, missed: u32) -> i64 {
    asked + (SETTLED << missed.min(PATIENCE))
}

/// How many bars before the newest a reconcile asks for, as the first
/// snapshot overlaps what the chart holds.
pub(super) const RECONCILED: i64 = 5;

impl Fold {
    pub(super) fn new(timeframe: Timeframe, root: &str) -> Fold {
        Fold {
            timeframe,
            root: root.to_string(),
            floor: None,
            forming: None,
            counted: None,
            partial: Vec::new(),
            asked: Vec::new(),
            doubt: None,
            reconciled: None,
            fresh: true,
            seed: None,
            ready: false,
            loading: 0,
            heard: Vec::new(),
        }
    }

    /// A snapshot has been asked for.
    pub(super) fn asking(&mut self) {
        self.loading += 1;
    }

    /// The snapshot asked for could not be had.
    pub(super) fn failed(&mut self) {
        self.loading = self.loading.saturating_sub(1);
        if self.loading == 0 {
            self.heard.clear();
        }
    }

    pub(super) fn bucket(&self, nanos: i64) -> i64 {
        bucket(nanos.div_euclid(1_000_000_000), self.timeframe, &self.root)
    }

    /// Start again from a snapshot asked for at `asked` and answered at
    /// `answered`, both in nanoseconds. The forming bar, if the trades
    /// heard while it was fetched moved it past what the snapshot says.
    pub(super) fn snapshot(&mut self, bars: &[Bar], asked: i64, answered: i64) -> Option<Bar> {
        self.loading = self.loading.saturating_sub(1);
        self.ready = true;
        self.forming = None;
        self.counted = None;
        self.seed = None;
        let now = self.bucket(answered);
        match bars.last() {
            Some(last) if last.ts == now => {
                self.floor = Some(last.ts);
                self.forming = Some(*last);
                self.counted = Some((last.ts, answered));
                self.owe(last.ts);
                self.fresh = false;
            }
            last => {
                self.floor = last.map(|bar| bar.ts + 1);
                self.fresh = true;
                if let Some(last) = last {
                    // Forming when the plant was asked, and closed by the
                    // time it answered: what it had of the bar then.
                    if last.ts == self.bucket(asked) {
                        self.owe(last.ts);
                    }
                    // The plant had not got as far as the bar before the
                    // one forming: the first slot it left out, and the
                    // rest with it. Intraday only, where every slot is
                    // the same length and an empty one asked for costs
                    // one answer with nothing in it.
                    let next = last.ts + self.timeframe.seconds();
                    if self.timeframe.is_intraday() && next < now {
                        self.owe(next);
                    }
                }
            }
        }
        let heard = if self.loading == 0 { std::mem::take(&mut self.heard) } else { self.heard.clone() };
        let mut moved = None;
        for trade in &heard {
            if let Some(bar) = self.fold(trade) {
                moved = Some(bar);
            }
        }
        moved
    }

    /// The bar starting at `start` is to be asked for whole once closed.
    pub(super) fn owe(&mut self, start: i64) {
        if !self.partial.iter().chain(&self.asked).any(|owed| owed.start == start) {
            let due = start + self.timeframe.seconds() + SETTLED;
            self.partial.push(Owed { start, due, missed: 0 });
        }
    }

    /// One trade, as it arrives. The bar it changed, if it changed one.
    pub(super) fn trade(&mut self, trade: &Trade) -> Option<Bar> {
        if self.loading > 0 {
            self.heard.push(*trade);
        }
        if !self.ready {
            return None;
        }
        self.fold(trade)
    }

    pub(super) fn fold(&mut self, trade: &Trade) -> Option<Bar> {
        let ts = trade.at_nanos.div_euclid(1_000_000_000);
        let start = bucket(ts, self.timeframe, &self.root);
        if self.floor.is_some_and(|floor| start < floor) {
            return None;
        }
        let counted = self.counted.is_some_and(|(bar, until)| bar == start && trade.at_nanos <= until);
        let volume = if counted { 0.0 } else { trade.size };
        match self.forming.as_mut() {
            Some(bar) if bar.ts == start => {
                bar.high = bar.high.max(trade.price);
                bar.low = bar.low.min(trade.price);
                bar.close = trade.price;
                bar.volume += volume;
                if let Some(seed) = self.seed.as_mut().filter(|seed| seed.start == start && ts >= seed.after) {
                    seed.volume += volume;
                }
            }
            // A late trade for a bar already behind us: the bar it belongs to
            // is asked for whole once it has closed, so it is dropped here.
            Some(bar) if start < bar.ts => return None,
            _ => {
                self.seed = None;
                if std::mem::take(&mut self.fresh) {
                    self.owe(start);
                    // A minute is the finest the plant has: a one-minute
                    // bar has nothing to be seeded from.
                    if self.timeframe.seconds() > 60 {
                        let after = (ts.div_euclid(60) + 1) * 60;
                        let due = after + SETTLED;
                        self.seed = Some(Seed { start, after, volume: 0.0, due, asked: false, missed: 0 });
                    }
                }
                self.forming = Some(Bar {
                    ts: start,
                    open: trade.price,
                    high: trade.price,
                    low: trade.price,
                    close: trade.price,
                    volume,
                });
            }
        }
        self.forming
    }

    /// What to ask the plant for at `now`, by start: partial bars that
    /// closed long enough ago for the plant to have them whole, taken off
    /// the list, and the forming bar's minutes once it has the first.
    pub(super) fn due(&mut self, now: i64) -> Vec<i64> {
        let (owed, waiting): (Vec<Owed>, Vec<Owed>) = self.partial.iter().partition(|owed| owed.due <= now);
        self.partial = waiting;
        let mut due: Vec<i64> = owed.iter().map(|owed| owed.start).collect();
        self.asked.extend(owed);
        // A bar that has closed is asked for whole, not for its minutes.
        if self.seed.is_some_and(|seed| seed.start + self.timeframe.seconds() <= now) {
            self.seed = None;
        }
        if let Some(seed) = self.seed.as_mut().filter(|seed| !seed.asked && seed.due <= now) {
            seed.asked = true;
            if !due.contains(&seed.start) {
                due.push(seed.start);
            }
        }
        due
    }

    /// What the plant answered, asked at `asked` in nanoseconds, for bars
    /// from `start` on: the bars it changed, oldest first.
    ///
    /// A bar that had closed when the plant was asked is whole, and is
    /// taken as it is. The one forming then is its finished minutes, and
    /// only the bar the trades started part-way through is put on them:
    /// their open, the trades' close — the market's last word — and the
    /// high and low of both. The size is the minutes' and that of the
    /// trades after them; the bar is asked for whole once closed, which
    /// settles it.
    ///
    /// A bar asked for that the answer does not have, with nothing after
    /// it either, is the plant behind: it is asked for again later, and so
    /// are the forming bar's minutes when they were not there.
    pub(super) fn mend(&mut self, start: i64, bars: &[Bar], asked: i64) -> Vec<Bar> {
        let open = self.bucket(asked);
        let seconds = asked.div_euclid(1_000_000_000);
        if let Some(at) = self.asked.iter().position(|owed| owed.start == start) {
            let owed = self.asked.remove(at);
            if !bars.iter().any(|bar| bar.ts >= start) {
                let missed = owed.missed + 1;
                match missed < PATIENCE {
                    true => self.partial.push(Owed { start, due: again(seconds, missed), missed }),
                    false => self.doubt = Some(self.doubt.map_or(start, |doubt| doubt.min(start))),
                }
            }
        }
        let mut changed = Vec::new();
        for bar in bars {
            if bar.ts < open {
                if let Some(forming) = self.forming.as_mut().filter(|forming| forming.ts == bar.ts) {
                    *forming = *bar;
                }
                // Whole now, so its minutes are not wanted any more.
                if self.seed.is_some_and(|seed| seed.start == bar.ts) {
                    self.seed = None;
                }
                changed.push(*bar);
                continue;
            }
            let Some(seed) = self.seed.filter(|seed| seed.asked && seed.start == bar.ts) else { continue };
            let Some(forming) = self.forming.as_mut().filter(|forming| forming.ts == bar.ts) else { continue };
            *forming = Bar {
                ts: bar.ts,
                open: bar.open,
                high: bar.high.max(forming.high),
                low: bar.low.min(forming.low),
                close: forming.close,
                volume: bar.volume + seed.volume,
            };
            self.seed = None;
            changed.push(*forming);
        }
        // Still waiting for its minutes: the plant had not got to them.
        if let Some(seed) = self.seed.as_mut().filter(|seed| seed.asked && seed.start == start) {
            seed.asked = false;
            seed.missed += 1;
            seed.due = again(seconds, seed.missed);
            if seed.missed >= PATIENCE {
                self.seed = None;
            }
        }
        changed
    }

    /// Where to ask the plant from at `now`, in seconds, to bring the last
    /// bars up to date, when it is worth asking: the few before `newest`,
    /// the newest bar the chart was sent, and back to any bar given up on.
    ///
    /// Not before a snapshot, which is the same answer and is on its way,
    /// and not again within [`SETTLED`] of the last: a chartbook flicked
    /// through and back asks once.
    pub(super) fn reconcile(&mut self, now: i64, newest: Option<i64>) -> Option<i64> {
        if !self.ready || self.loading > 0 || self.reconciled.is_some_and(|at| now - at < SETTLED) {
            return None;
        }
        let newest = newest?;
        self.reconciled = Some(now);
        let from = newest - RECONCILED * self.timeframe.seconds();
        Some(self.doubt.take().map_or(from, |doubt| doubt.min(from)))
    }
}

/// What the subscription's thread is told: what the session hears, and what
/// its history thread fetched.
pub(super) enum Event {
    Live(Heard),
    /// A snapshot, and when the plant was asked and answered, in
    /// nanoseconds.
    Loaded { bars: Result<Vec<Bar>, ProviderError>, asked: i64, at: i64 },
    /// A partial bar asked for again once it closed, and the bars after it,
    /// as the plant has them, and when it was asked, in nanoseconds:
    /// nothing, when the plant had nothing or could not be asked.
    Whole { start: i64, bars: Vec<Bar>, asked: i64 },
    /// A chart showing the series came back on screen.
    Reconcile,
    Stop,
}

/// What the history thread is asked to fetch.
pub(super) enum Job {
    /// A snapshot, from this time on.
    Snapshot(i64),
    /// The bar starting then, whole, and every bar after it.
    Whole(i64),
}

/// Fetches bars from a time on.
pub(super) type Load = Box<dyn FnMut(i64) -> Result<Vec<Bar>, ProviderError> + Send>;

/// The time now, in nanoseconds: the wall clock, or a test's.
pub(super) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// An open subscription. Dropping it tells its thread to stop, without
/// waiting for it.
pub(super) struct Live {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) events: mpsc::Sender<Event>,
}

impl Subscription for Live {
    fn reconcile(&self) {
        let _ = self.events.send(Event::Reconcile);
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.events.send(Event::Stop);
    }
}

/// Fetch what [`serve`] asks for, in the order it asks, and hand it back as
/// events: on a thread of its own, so that a trade never waits behind a
/// request to the history plant.
pub(super) fn fetch(jobs: mpsc::Receiver<Job>, mut load: Load, clock: Clock, back: mpsc::Sender<Event>) {
    for job in jobs {
        let event = match job {
            Job::Snapshot(from) => {
                let asked = clock();
                let bars = load(from);
                Event::Loaded { bars, asked, at: clock() }
            }
            // Sent back even with nothing in it: that is how the fold
            // knows to ask again.
            Job::Whole(start) => {
                let asked = clock();
                let bars: Vec<Bar> = load(start).unwrap_or_default().into_iter().filter(|bar| bar.ts >= start).collect();
                Event::Whole { start, bars, asked }
            }
        };
        if back.send(event).is_err() {
            return;
        }
    }
}

/// Turn what the session hears into updates: a snapshot each time it says
/// it is watching — which it says again after every reconnect, and after
/// trades were missed — the forming bar on each trade, and a loss as a
/// loss. `load` fetches bars from a time on, on a thread of its own whose
/// answers come back through `back`, so a trade is never behind a fetch;
/// `since` is what the chart already holds, and `depth` how far back, in
/// seconds, a chart that holds nothing starts.
#[allow(clippy::too_many_arguments)]
pub(super) fn serve(
    events: &mpsc::Receiver<Event>,
    back: mpsc::Sender<Event>,
    mut fold: Fold,
    since: Option<i64>,
    depth: i64,
    load: Load,
    clock: Clock,
    say: &dyn Fn(Update),
    stop: &AtomicBool,
) {
    let timeframe = fold.timeframe;
    let (jobs, queue) = mpsc::channel();
    let fetching = clock.clone();
    let spawned = std::thread::Builder::new()
        .name("omacharts live history".into())
        .spawn(move || fetch(queue, load, fetching, back));
    if let Err(error) = spawned {
        return say(Update::Lost(FetchFailure::from(&ProviderError::Network(error.to_string()))));
    }
    // What the chart holds already, and then what this has sent it.
    let mut newest = since;
    // A snapshot has been sent, so the chart holds every bar up to `newest`.
    let mut served = false;
    let sent =|bar: &Bar, newest: &mut Option<i64>| {
        *newest = Some(newest.map_or(bar.ts, |held| held.max(bar.ts)));
    };
    for event in events {
        if stop.load(Ordering::Acquire) {
            return;
        }
        match event {
            Event::Stop => return,
            Event::Live(Heard::Watching) => {
                // The first from a few bars before what the chart holds, as
                // the loader overlaps. Watching again, after a drop or
                // missed trades, is from the newest bar sent, the one the
                // drop cut: every bar before it was whole, and the gap after
                // it is all that is asked of the plant's quota.
                let from = match newest {
                    Some(newest) if served => newest,
                    Some(newest) => newest - 5 * timeframe.seconds(),
                    None => clock().div_euclid(1_000_000_000) - depth,
                };
                fold.asking();
                if jobs.send(Job::Snapshot(from)).is_err() {
                    return;
                }
            }
            Event::Loaded { bars: Ok(bars), asked, at } => {
                served = true;
                let moved = fold.snapshot(&bars, asked, at);
                if let Some(last) = bars.last() {
                    sent(last, &mut newest);
                }
                say(Update::Snapshot(bars));
                if let Some(bar) = moved {
                    sent(&bar, &mut newest);
                    say(Update::Bar(bar));
                }
            }
            Event::Loaded { bars: Err(error), .. } => {
                fold.failed();
                say(Update::Lost(FetchFailure::from(&error)));
            }
            Event::Whole { start, bars, asked } => {
                for bar in fold.mend(start, &bars, asked) {
                    sent(&bar, &mut newest);
                    say(Update::Bar(bar));
                }
            }
            Event::Reconcile => {
                if let Some(from) = fold.reconcile(clock().div_euclid(1_000_000_000), newest)
                    && jobs.send(Job::Whole(from)).is_err()
                {
                    return;
                }
            }
            // The trade a subscription opens with is folded as any other:
            // a finished bar the plant gave already has it and leaves it
            // out, and the bar forming now, which the plant does not give,
            // starts from it rather than from whenever the market next
            // trades, so the last price is the market's at once.
            Event::Live(Heard::Trade(trade)) => {
                if let Some(bar) = fold.trade(&trade) {
                    sent(&bar, &mut newest);
                    say(Update::Bar(bar));
                }
                for start in fold.due(clock().div_euclid(1_000_000_000)) {
                    if jobs.send(Job::Whole(start)).is_err() {
                        return;
                    }
                }
            }
            Event::Live(Heard::Lost(failure)) => say(Update::Lost(failure)),
        }
    }
}
