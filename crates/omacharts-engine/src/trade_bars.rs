//! Bars that are not a span of time: volume bars and range bars, built from
//! single trades.
//!
//! A time bar closes when the clock says so, however much or little traded
//! in it. These close when the market has done a set amount instead: a
//! volume bar when a fixed number of contracts have traded, a range bar when
//! the price has covered a fixed number of ticks. A quiet hour is a bar or
//! two and the open is dozens, so each bar is about the same amount of
//! market.
//!
//! **Volume.** Every finished bar holds exactly the volume asked for. A
//! trade bigger than what its bar has room for fills it and goes on into
//! the next, and the one after, at its own price: nothing is rounded into a
//! bar that then holds more than its neighbours.
//!
//! **Range.** No bar is taller than the range asked for, high to low. A
//! trade that would make its bar taller opens the next bar instead, at its
//! own price: every price in a bar traded there, and a gap leaves the bar
//! before it short rather than filled with prices nobody dealt at.
//!
//! **Time.** A bar is stamped with the second its first trade printed in,
//! and a chart knows a bar by its stamp, so no two share one: a bar opened
//! in the second the one before it did is stamped a second on. While bars
//! open faster than one a second the stamps run ahead of the clock, a
//! second a bar, and fall back to it only once the market has been slower
//! than that for as long. So a stamp is a name and an order, not a time:
//! when each bar really opened is kept beside it ([`Builder::opened`]),
//! and that is what places a trade on its bar and a bar in its trading day. [`Builder::cut`]
//! ends the forming bar where a session does, so each trading day's bars
//! are that day's trades alone and the first bar of a session opens with it.
//!
//! **At each price.** Beside each bar is its ladder, what traded at each of
//! its prices and on which side, split as the bar's volume is: what a
//! footprint, a volume profile and a delta are read from on such a chart,
//! exactly, as a time bar's are read from its minutes'.
//!
//! Built a trade at a time and nothing is looked at twice, so a day of a
//! busy contract is a few milliseconds, and a live trade is the forming bar
//! moved or a new one opened.

//!
//! ```
//! use omacharts_engine::ladders::Days;
//! use omacharts_engine::studies::orders::{Aggressor, Print};
//! use omacharts_engine::trade_bars::{self, Builder, Rule};
//! use omacharts_engine::Timeframe;
//!
//! // `100v` and `8r` are resolutions like any other, each with its rule.
//! let rule = Rule::of(Timeframe::parse("100v").unwrap()).unwrap();
//! assert_eq!(rule, Rule::Volume(100));
//!
//! // Trades in, a tick being a quarter point: 250 lots make two bars of a
//! // hundred and one forming.
//! let mut builder = Builder::new(rule, 0.25);
//! let second = 1_000_000_000;
//! builder.push(&Print::new(10 * second, 30_000, 250, Aggressor::Buy, false));
//! assert_eq!(builder.bars().iter().map(|bar| bar.volume).collect::<Vec<_>>(), [100.0, 100.0, 50.0]);
//! assert_eq!(builder.ladders()[0].at(30_000).at_ask, 100);
//!
//! // What a chart of them reads its footprint and profiles from.
//! let held = trade_bars::held(0.25, &Days::fixed(0), &builder);
//! let first = builder.bars()[0].ts;
//! assert_eq!(held.between(first, first + Timeframe::volume(100).ladder_span()).unwrap().total(), 100);
//! ```

use crate::bars::{Bar, Timeframe, Unit};
use crate::ladders::{Days, Held, Ladder, Minute, Series, Side};
use crate::studies::orders::{Aggressor, Print};

/// What closes a bar.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Rule {
    /// So much traded, in contracts or shares.
    Volume(u64),
    /// So many ticks covered, high to low.
    Range(u32),
}

impl Rule {
    /// The rule a resolution's bars are built by, or `None` for one that
    /// is a span of time.
    pub fn of(timeframe: Timeframe) -> Option<Rule> {
        let count = timeframe.count.max(1);
        match timeframe.unit {
            Unit::Volume => Some(Rule::Volume(u64::from(count))),
            Unit::Range => Some(Rule::Range(count)),
            _ => None,
        }
    }
}

/// Bars being built from trades, oldest first.
#[derive(Clone, Debug)]
pub struct Builder {
    rule: Rule,
    tick_size: f64,
    bars: Vec<Bar>,
    /// What traded at each price in each bar, one for one with `bars`.
    ladders: Vec<Ladder>,
    /// The second each bar's first trade printed in, one for one with
    /// `bars`: never ahead of the clock, as a stamp can be.
    opened: Vec<i64>,
    /// The forming bar's high and low in whole ticks, as trades are priced:
    /// what a range is measured in, exactly.
    extent: (i32, i32),
    /// The next trade opens a bar, whatever room the last one has.
    cut: bool,
}

impl Builder {
    /// A builder of bars by `rule`, from trades priced in whole ticks of
    /// `tick_size`.
    pub fn new(rule: Rule, tick_size: f64) -> Builder {
        Builder {
            rule,
            tick_size,
            bars: Vec::new(),
            ladders: Vec::new(),
            opened: Vec::new(),
            extent: (0, 0),
            cut: true,
        }
    }

    /// The bars so far, the last of them forming.
    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    /// What traded at each price in each of [`Self::bars`], one for one.
    pub fn ladders(&self) -> &[Ladder] {
        &self.ladders
    }

    /// The second each of [`Self::bars`] really opened in, one for one,
    /// oldest first and never falling: several bars of a burst share one,
    /// where their stamps are a second apart.
    pub fn opened(&self) -> &[i64] {
        &self.opened
    }

    /// The bars so far, handed over.
    pub fn into_bars(self) -> Vec<Bar> {
        self.bars
    }

    /// The bars so far and the ladder of each, handed over.
    pub fn into_parts(self) -> (Vec<Bar>, Vec<Ladder>) {
        (self.bars, self.ladders)
    }

    /// Let go of the oldest `count` bars: a chart keeps so many and no
    /// more. The forming bar is never one of them.
    pub fn drop_first(&mut self, count: usize) {
        let count = count.min(self.bars.len().saturating_sub(1));
        self.bars.drain(..count);
        self.ladders.drain(..count);
        self.opened.drain(..count);
    }

    /// End the forming bar here: a session's end, or a stretch the trades
    /// of which are not known. The next trade opens a bar of its own.
    pub fn cut(&mut self) {
        self.cut = true;
    }

    /// Take one trade, the next in time. A trade of no size moves nothing.
    pub fn push(&mut self, print: &Print) {
        let size = print.size();
        if size == 0 {
            return;
        }
        let at = print.ts_nanos.div_euclid(1_000_000_000);
        let side = match print.side() {
            Aggressor::Buy => Side::Buy,
            Aggressor::Sell => Side::Sell,
            Aggressor::Unknown => Side::Unknown,
        };
        match self.rule {
            Rule::Volume(per_bar) => {
                let per_bar = per_bar.max(1) as f64;
                let mut left = size as f64;
                while left > 0.0 {
                    let room = match self.bars.last() {
                        Some(bar) if !self.cut => per_bar - bar.volume,
                        _ => 0.0,
                    };
                    if room <= 0.0 {
                        self.open(at, print.tick);
                        continue;
                    }
                    let taken = left.min(room);
                    // One trade, counted once: in the bar its first lot
                    // went into.
                    self.extend(print.tick, taken, side, u32::from(left == size as f64));
                    left -= taken;
                }
            }
            Rule::Range(ticks) => {
                let ticks = i64::from(ticks.max(1));
                let fits = !self.cut && !self.bars.is_empty() && {
                    let (low, high) = self.extent;
                    i64::from(high.max(print.tick)) - i64::from(low.min(print.tick)) <= ticks
                };
                if !fits {
                    self.open(at, print.tick);
                }
                self.extend(print.tick, size as f64, side, 1);
            }
        }
    }

    /// Open a bar at `tick`, holding nothing yet, stamped `at` or a second
    /// after the bar before it, whichever is later.
    fn open(&mut self, at: i64, tick: i32) {
        let ts = match self.bars.last() {
            Some(last) => at.max(last.ts + 1),
            None => at,
        };
        let price = self.price(tick);
        self.bars.push(Bar {
            ts,
            open: price,
            high: price,
            low: price,
            close: price,
            volume: 0.0,
        });
        self.ladders.push(Ladder::new());
        self.opened.push(self.opened.last().map_or(at, |last| at.max(*last)));
        self.extent = (tick, tick);
        self.cut = false;
    }

    /// Put `volume` traded at `tick` on `side` into the forming bar, as
    /// `trades` trades.
    fn extend(&mut self, tick: i32, volume: f64, side: Side, trades: u32) {
        let price = self.price(tick);
        if let Some(ladder) = self.ladders.last_mut() {
            ladder.add_trade(tick, volume as u64, side, trades);
        }
        self.extent = (self.extent.0.min(tick), self.extent.1.max(tick));
        if let Some(bar) = self.bars.last_mut() {
            bar.high = bar.high.max(price);
            bar.low = bar.low.min(price);
            bar.close = price;
            bar.volume += volume;
        }
    }

    fn price(&self, tick: i32) -> f64 {
        f64::from(tick) * self.tick_size
    }
}

/// A bar and its ladder as the ladders hold one: the ladder at the bar's
/// stamp.
pub fn ladder_bar(bar: &Bar, ladder: Ladder) -> Minute {
    Minute { ts: bar.ts, open: bar.open, high: bar.high, low: bar.low, close: bar.close, volume: bar.volume as u64, ladder }
}

/// The ladders of `builder`'s bars, held the way a chart's volume at price
/// is: what its indicators and its footprint read a bar or a run of bars
/// from, over [`Timeframe::ladder_span`]. Each bar goes into the trading
/// day `days` says it opened in.
pub fn held(tick_size: f64, days: &Days, builder: &Builder) -> Held {
    let bars = builder.bars().iter().zip(builder.ladders()).zip(builder.opened());
    held_of(tick_size, bars.map(|((bar, ladder), opened)| (days.of(*opened), ladder_bar(bar, ladder.clone()))))
}

/// [`held`], from each bar's trading day and ladder already paired.
pub fn held_of(tick_size: f64, bars: impl IntoIterator<Item = (i64, Minute)>) -> Held {
    let mut series = Series::new(tick_size);
    bars.into_iter().for_each(|(day, bar)| series.insert_minute(day, bar));
    let mut held = Held::of(&series);
    // Built from the first trade on: nothing is unknown before the first
    // bar, as it is before the first minute a feed's history has.
    held.floor = i64::MIN;
    held.floor_day = series.days.first().map_or(i64::MAX, |day| day.day);
    held
}

/// The bars `prints` make by `rule`, oldest first: one run of trades, as a
/// session's are.
pub fn build(prints: &[Print], rule: Rule, tick_size: f64) -> Vec<Bar> {
    let mut builder = Builder::new(rule, tick_size);
    for print in prints {
        builder.push(print);
    }
    builder.into_bars()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studies::orders::Aggressor;

    const SECOND: i64 = 1_000_000_000;

    fn print(second: i64, tick: i32, size: u64) -> Print {
        Print::new(second * SECOND, tick, size, Aggressor::Buy, false)
    }

    fn ohlcv(bar: &Bar) -> (f64, f64, f64, f64, f64) {
        (bar.open, bar.high, bar.low, bar.close, bar.volume)
    }

    #[test]
    fn a_resolution_of_time_has_no_rule_and_the_others_have_theirs() {
        assert_eq!(Rule::of(Timeframe::minutes(5)), None);
        assert_eq!(Rule::of(Timeframe::days(1)), None);
        assert_eq!(Rule::of(Timeframe::volume(100)), Some(Rule::Volume(100)));
        assert_eq!(Rule::of(Timeframe::range(8)), Some(Rule::Range(8)));
    }

    #[test]
    fn every_finished_volume_bar_holds_exactly_its_volume() {
        // Ticks of a quarter: 40 is 10.00.
        let prints = [
            print(0, 40, 60),
            print(5, 42, 30),
            // Ten fill the first bar; the other fifteen open the second.
            print(9, 41, 25),
            print(60, 39, 85),
            print(61, 44, 7),
        ];
        let bars = build(&prints, Rule::Volume(100), 0.25);
        assert_eq!(bars.len(), 3);
        assert_eq!(ohlcv(&bars[0]), (10.0, 10.5, 10.0, 10.25, 100.0));
        assert_eq!(ohlcv(&bars[1]), (10.25, 10.25, 9.75, 9.75, 100.0));
        assert_eq!(ohlcv(&bars[2]), (11.0, 11.0, 11.0, 11.0, 7.0), "the forming bar");
        assert_eq!(bars.iter().map(|bar| bar.ts).collect::<Vec<_>>(), vec![0, 9, 61]);
        let traded: f64 = bars.iter().map(|bar| bar.volume).sum();
        assert_eq!(traded, 207.0, "every contract in one bar or another");
    }

    #[test]
    fn a_trade_bigger_than_a_bar_fills_as_many_as_it_takes_each_stamped_apart() {
        let bars = build(&[print(100, 40, 30), print(100, 41, 350)], Rule::Volume(100), 0.25);
        // Seventy fill the first; then two whole bars and eighty forming.
        assert_eq!(bars.iter().map(|bar| bar.volume).collect::<Vec<_>>(), vec![100.0, 100.0, 100.0, 80.0]);
        assert_eq!(bars.iter().map(|bar| bar.ts).collect::<Vec<_>>(), vec![100, 101, 102, 103], "no two bars share a stamp");
        assert_eq!(ohlcv(&bars[1]), (10.25, 10.25, 10.25, 10.25, 100.0));
        // The clock catches the stamps up once the market draws breath.
        let mut builder = Builder::new(Rule::Volume(100), 0.25);
        for p in [print(100, 40, 30), print(100, 41, 350), print(500, 41, 50)] {
            builder.push(&p);
        }
        assert_eq!(builder.bars().last().map(|bar| bar.ts), Some(500));
    }

    #[test]
    fn no_range_bar_is_taller_than_its_range_and_every_price_in_it_traded() {
        // A range of four ticks: 40 to 44 fits, 45 opens the next.
        let prints = [
            print(0, 40, 1),
            print(1, 42, 2),
            print(2, 44, 3),
            print(3, 45, 4),
            print(4, 41, 5),
            // A gap down: the bar before it is left short.
            print(5, 20, 6),
            print(6, 24, 7),
            print(7, 19, 8),
        ];
        let bars = build(&prints, Rule::Range(4), 0.25);
        assert_eq!(bars.len(), 4);
        assert_eq!(ohlcv(&bars[0]), (10.0, 11.0, 10.0, 11.0, 6.0));
        assert_eq!(ohlcv(&bars[1]), (11.25, 11.25, 10.25, 10.25, 9.0));
        assert_eq!(ohlcv(&bars[2]), (5.0, 6.0, 5.0, 6.0, 13.0));
        assert_eq!(ohlcv(&bars[3]), (4.75, 4.75, 4.75, 4.75, 8.0));
        for bar in &bars {
            assert!((bar.high - bar.low) / 0.25 <= 4.0 + 1e-9, "no taller than four ticks: {bar:?}");
        }
    }

    #[test]
    fn a_cut_ends_the_forming_bar_whatever_room_it_has() {
        let mut builder = Builder::new(Rule::Volume(100), 0.25);
        builder.push(&print(0, 40, 30));
        builder.cut();
        builder.push(&print(3_600, 48, 30));
        builder.cut();
        builder.cut();
        builder.push(&print(7_200, 48, 30));
        assert_eq!(builder.bars().iter().map(|bar| (bar.ts, bar.volume)).collect::<Vec<_>>(), vec![(0, 30.0), (3_600, 30.0), (7_200, 30.0)]);

        let mut builder = Builder::new(Rule::Range(10), 0.25);
        builder.push(&print(0, 40, 1));
        builder.cut();
        builder.push(&print(1, 41, 1));
        assert_eq!(builder.bars().len(), 2, "a range bar too");
    }

    #[test]
    fn built_a_trade_at_a_time_is_built_all_at_once() {
        let prints: Vec<Print> = (0..500i64)
            .map(|n| print(n / 3, 400 + ((n * 7) % 23) as i32 - ((n * 3) % 11) as i32, 1 + (n % 9) as u64))
            .collect();
        for rule in [Rule::Volume(25), Rule::Range(6)] {
            let whole = build(&prints, rule, 0.25);
            let mut builder = Builder::new(rule, 0.25);
            for (n, p) in prints.iter().enumerate() {
                let before = builder.bars().len();
                builder.push(p);
                // A trade moves the forming bar and opens those after it:
                // no bar before the forming one changes.
                assert!(builder.bars().len() >= before);
                if n == 250 {
                    assert_eq!(builder.bars()[..before.saturating_sub(1)], whole[..before.saturating_sub(1)]);
                }
            }
            assert_eq!(builder.bars(), &whole[..]);
            assert!(whole.windows(2).all(|pair| pair[0].ts < pair[1].ts), "stamps strictly rising");
        }
    }

    /// Each bar's ladder is what the bar traded: its volume, at its prices
    /// and on the side each trade took, a trade split across bars split in
    /// the ladders as it is in the bars and counted as one trade.
    #[test]
    fn each_bars_ladder_is_what_it_traded_at_each_price() {
        let side = |second, tick, size, side| Print::new(second * SECOND, tick, size, side, false);
        let prints = [
            side(1, 100, 30, Aggressor::Buy),
            side(2, 101, 50, Aggressor::Sell),
            side(3, 102, 250, Aggressor::Buy),
            side(9, 99, 15, Aggressor::Unknown),
        ];
        for rule in [Rule::Volume(100), Rule::Range(2)] {
            let mut builder = Builder::new(rule, 0.25);
            prints.iter().for_each(|print| builder.push(print));
            assert_eq!(builder.ladders().len(), builder.bars().len());
            for (bar, ladder) in builder.bars().iter().zip(builder.ladders()) {
                assert_eq!(ladder.total() as f64, bar.volume, "{rule:?}");
                assert_eq!(f64::from(ladder.low_tick) * 0.25, bar.low);
                assert_eq!(f64::from(ladder.high_tick().unwrap()) * 0.25, bar.high);
            }
            let (bought, sold, trades) = builder.ladders().iter().fold((0, 0, 0), |(b, s, t), ladder| {
                (b + ladder.sides.at_ask, s + ladder.sides.at_bid, t + ladder.sides.ask_trades + ladder.sides.bid_trades + ladder.sides.unknown_trades)
            });
            assert_eq!((bought, sold, trades), (280, 50, 4), "{rule:?}");
            builder.drop_first(1);
            assert_eq!(builder.ladders().len(), builder.bars().len());
        }
        // The first volume bar: thirty bought at 100, fifty sold at 101,
        // and the first twenty of the big buy at 102.
        let mut builder = Builder::new(Rule::Volume(100), 0.25);
        prints.iter().for_each(|print| builder.push(print));
        let first = &builder.ladders()[0];
        assert_eq!((first.at(100).at_ask, first.at(101).at_bid, first.at(102).at_ask), (30, 50, 20));
        assert_eq!(builder.ladders()[1].at(102).at_ask, 100);
    }

    /// Bars opening faster than one a second are stamped a second apart,
    /// ahead of the clock, and each keeps the second it really opened in:
    /// never ahead of its first trade, and never before the bar before it.
    #[test]
    fn a_bar_keeps_when_it_really_opened_however_far_its_stamp_runs_on() {
        let mut builder = Builder::new(Rule::Volume(10), 0.25);
        // Thirty bars in one second, then one a minute later.
        builder.push(&print(100, 4_000, 300));
        builder.push(&print(160, 4_000, 10));
        let (bars, opened) = (builder.bars(), builder.opened());
        assert_eq!(opened.len(), bars.len());
        assert_eq!(bars[29].ts, 129, "the stamps ran half a minute on");
        assert!(opened[..30].iter().all(|opened| *opened == 100), "each opened when the trade printed");
        assert_eq!((bars[30].ts, opened[30]), (160, 160), "and the clock is caught up with");
        assert!(opened.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(bars.iter().zip(opened).all(|(bar, opened)| *opened <= bar.ts));
        // A trade is placed on the last bar opened by then.
        assert_eq!(opened.partition_point(|opened| *opened <= 110), 30);
        builder.drop_first(5);
        assert_eq!(builder.opened().len(), builder.bars().len());
    }

    #[test]
    fn a_trade_of_no_size_moves_nothing() {
        assert!(build(&[print(0, 40, 0)], Rule::Volume(10), 0.25).is_empty());
        assert!(build(&[print(0, 40, 0)], Rule::Range(10), 0.25).is_empty());
    }
}
