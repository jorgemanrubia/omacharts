//! Heikin Ashi candles: each bar averaged with the candle before it.
//!
//! Not an indicator but a way of drawing the bars, so it is not in
//! [`INDICATORS`](crate::INDICATORS) and is not a [`Study`](crate::Study):
//! it has no key, no parameters and no warm-up. It is here because it is
//! arithmetic over bars, one at a time, that anything drawing a chart the
//! way this one does wants computed the same way.

use crate::Ohlcv;

/// One Heikin Ashi candle.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Candle {
    /// Halfway between the open and the close of the candle before; of the
    /// bar itself for the first.
    pub open: f64,
    /// The highest of the bar's high and the candle's open and close.
    pub high: f64,
    /// The lowest of the bar's low and the candle's open and close.
    pub low: f64,
    /// The mean of the bar's open, high, low and close.
    pub close: f64,
}

impl Candle {
    /// Whether it is drawn as a rise: a close at its open or above.
    pub fn rising(&self) -> bool {
        self.close >= self.open
    }
}

/// Heikin Ashi candles, a bar at a time.
///
/// Each candle opens from the one before, so a series is a chain: a bar
/// that changes moves every candle after it, by half as much each time.
/// [`HeikinAshi::after`] picks the chain up at any candle, which is how a
/// forming bar is drawn again without the series behind it being redone.
///
/// ```
/// use omacharts_studies::{Bar, HeikinAshi};
///
/// let bar = |open, high, low, close| Bar { ts: 0, open, high, low, close, volume: 0.0 };
/// let mut candles = HeikinAshi::new();
/// let first = candles.step(&bar(10.0, 14.0, 9.0, 12.0));
/// assert_eq!((first.open, first.close), (11.0, 11.25));
/// let second = candles.step(&bar(12.0, 13.0, 11.0, 12.0));
/// assert_eq!((second.open, second.high, second.low, second.close), (11.125, 13.0, 11.0, 12.0));
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct HeikinAshi {
    /// The open and the close of the last candle taken.
    before: Option<(f64, f64)>,
}

impl HeikinAshi {
    /// Before any bar: the first one stepped opens the chain.
    pub fn new() -> HeikinAshi {
        HeikinAshi { before: None }
    }

    /// Carrying on from a candle already worked out.
    pub fn after(candle: &Candle) -> HeikinAshi {
        let mut chain = HeikinAshi::new();
        chain.take(candle);
        chain
    }

    /// Take the next bar and answer its candle.
    #[inline]
    pub fn step<B: Ohlcv>(&mut self, bar: &B) -> Candle {
        let candle = self.peek(bar);
        self.take(&candle);
        candle
    }

    /// The candle [`HeikinAshi::step`] would answer for `bar`, without
    /// taking it: a bar still forming, on every print.
    #[inline]
    pub fn peek<B: Ohlcv>(&self, bar: &B) -> Candle {
        let close = (bar.open() + bar.high() + bar.low() + bar.close()) / 4.0;
        let open = match self.before {
            Some((open, close)) => (open + close) / 2.0,
            None => (bar.open() + bar.close()) / 2.0,
        };
        Candle { open, high: bar.high().max(open).max(close), low: bar.low().min(open).min(close), close }
    }

    /// A candle that is not a number is not carried on: the chain would
    /// never be one again. The next candle opens from the last that was.
    fn take(&mut self, candle: &Candle) {
        if candle.open.is_finite() && candle.close.is_finite() {
            self.before = Some((candle.open, candle.close));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Bar;

    fn bar(open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar { ts: 0, open, high, low, close, volume: 1.0 }
    }

    #[test]
    fn the_first_candle_opens_between_its_own_open_and_close() {
        let candle = HeikinAshi::new().step(&bar(10.0, 14.0, 9.0, 12.0));
        assert_eq!(candle, Candle { open: 11.0, high: 14.0, low: 9.0, close: 11.25 });
        assert!(candle.rising());
    }

    #[test]
    fn each_candle_opens_halfway_through_the_one_before() {
        let mut chain = HeikinAshi::new();
        chain.step(&bar(10.0, 14.0, 9.0, 12.0));
        let second = chain.step(&bar(12.0, 13.0, 11.0, 12.0));
        assert_eq!(second, Candle { open: 11.125, high: 13.0, low: 11.0, close: 12.0 });
        let third = chain.step(&bar(12.0, 12.0, 8.0, 8.0));
        assert_eq!(third, Candle { open: 11.5625, high: 12.0, low: 8.0, close: 10.0 });
        assert!(!third.rising());
    }

    /// A gap leaves the candle's open outside the bar's own range, and the
    /// wick reaches it: no body ever stands clear of its wick.
    #[test]
    fn a_candle_reaches_its_own_open_and_close() {
        let mut chain = HeikinAshi::new();
        chain.step(&bar(10.0, 10.0, 10.0, 10.0));
        let gapped = chain.step(&bar(20.0, 21.0, 19.0, 20.0));
        assert_eq!((gapped.open, gapped.low, gapped.high), (10.0, 10.0, 21.0));
        let fell = chain.step(&bar(5.0, 6.0, 4.0, 5.0));
        assert_eq!((fell.open, fell.high, fell.low), (15.0, 15.0, 4.0));
    }

    #[test]
    fn peeking_changes_nothing_and_answers_what_the_step_does() {
        let mut chain = HeikinAshi::new();
        chain.step(&bar(10.0, 14.0, 9.0, 12.0));
        let forming = bar(12.0, 12.5, 11.5, 12.25);
        let peeked = chain.peek(&forming);
        assert_eq!(chain.peek(&bar(1.0, 2.0, 0.5, 1.5)).open, peeked.open);
        assert_eq!(chain.step(&forming), peeked);
    }

    #[test]
    fn a_chain_picked_up_at_a_candle_carries_on_as_the_whole_one_does() {
        let bars = [bar(10.0, 14.0, 9.0, 12.0), bar(12.0, 13.0, 11.0, 12.0), bar(12.0, 12.0, 8.0, 8.0)];
        let mut whole = HeikinAshi::new();
        let candles: Vec<Candle> = bars.iter().map(|bar| whole.step(bar)).collect();
        assert_eq!(HeikinAshi::after(&candles[1]).step(&bars[2]), candles[2]);
    }

    /// One bar that is not a number is one candle that is not: the chain
    /// opens the next from the last candle that was.
    #[test]
    fn a_bar_that_is_not_a_number_does_not_poison_the_chain() {
        let mut chain = HeikinAshi::new();
        let first = chain.step(&bar(10.0, 14.0, 9.0, 12.0));
        assert!(chain.step(&bar(12.0, 13.0, 11.0, f64::NAN)).close.is_nan());
        let next = chain.step(&bar(12.0, 13.0, 11.0, 12.0));
        assert_eq!(next.open, (first.open + first.close) / 2.0);
        assert!(next.high.is_finite() && next.low.is_finite());
    }
}
