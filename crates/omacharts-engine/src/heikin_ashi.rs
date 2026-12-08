//! A series drawn as Heikin Ashi candles, kept beside the bars it is of.
//!
//! The arithmetic is [`omacharts_studies::HeikinAshi`], a bar at a time.
//! This is that folded over a series and kept, because each candle opens
//! from the one before: worked out where it is drawn, a chart would walk
//! its whole history on every frame to draw the last candle.

use omacharts_studies::heikin_ashi::Candle;
use omacharts_studies::HeikinAshi;

use crate::bars::Bar;

/// The Heikin Ashi candles of a series: one for each bar, at its time and
/// with its volume, so that whatever draws a bar draws one of these.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candles {
    candles: Vec<Bar>,
}

impl Candles {
    pub fn new() -> Candles {
        Candles::default()
    }

    /// The candles of `bars`, from the first.
    pub fn of(bars: &[Bar]) -> Candles {
        let mut candles = Candles::new();
        candles.refresh(bars, 0);
        candles
    }

    /// Bring the candles up to `bars`, of which `bars[from..]` changed
    /// since they were last brought up to it: a bar replaced, put in or
    /// added. Every candle from there on is worked out again, as each
    /// opens from the one before; a print on the forming bar is one candle.
    ///
    /// What is kept is the room: once the series has been seen, a print
    /// allocates nothing.
    pub fn refresh(&mut self, bars: &[Bar], from: usize) {
        let from = from.min(self.candles.len()).min(bars.len());
        self.candles.truncate(from);
        // From the last candle that is a number, which is the one before
        // `from` unless a bar there was not one.
        let mut chain = self
            .candles
            .iter()
            .rev()
            .find(|candle| candle.open.is_finite() && candle.close.is_finite())
            .map(|candle| HeikinAshi::after(&Candle {
                open: candle.open,
                high: candle.high,
                low: candle.low,
                close: candle.close,
            }))
            .unwrap_or_default();
        self.candles.extend(bars[from..].iter().map(|bar| {
            let candle = chain.step(bar);
            Bar { ts: bar.ts, open: candle.open, high: candle.high, low: candle.low, close: candle.close, volume: bar.volume }
        }));
    }

    /// Forget the series, keeping the room.
    pub fn clear(&mut self) {
        self.candles.clear();
    }

    pub fn len(&self) -> usize {
        self.candles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.candles.is_empty()
    }

    /// Every candle, in the order of the bars.
    pub fn as_slice(&self) -> &[Bar] {
        &self.candles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(count: usize) -> Vec<Bar> {
        (0..count)
            .map(|i| {
                let open = 100.0 + (i as f64 * 0.9).sin() * 6.0;
                let close = 100.0 + (i as f64 * 0.9 + 0.7).sin() * 6.0;
                Bar {
                    ts: i as i64 * 60,
                    open,
                    high: open.max(close) + 1.5,
                    low: open.min(close) - 0.75,
                    close,
                    volume: 10.0 + i as f64,
                }
            })
            .collect()
    }

    #[test]
    fn a_series_is_the_formulas_bar_by_bar() {
        let bars = series(40);
        let candles = Candles::of(&bars);
        assert_eq!(candles.len(), bars.len());
        let drawn = candles.as_slice();
        assert_eq!(drawn[0].open, (bars[0].open + bars[0].close) / 2.0);
        for (i, (candle, bar)) in drawn.iter().zip(&bars).enumerate() {
            assert_eq!((candle.ts, candle.volume), (bar.ts, bar.volume));
            assert_eq!(candle.close, (bar.open + bar.high + bar.low + bar.close) / 4.0);
            if i > 0 {
                assert_eq!(candle.open, (drawn[i - 1].open + drawn[i - 1].close) / 2.0);
            }
            assert_eq!(candle.high, bar.high.max(candle.open).max(candle.close));
            assert_eq!(candle.low, bar.low.min(candle.open).min(candle.close));
            // Never inside the bar it is of, so a scale that fits the
            // candles fits the bars too.
            assert!(candle.high >= bar.high && candle.low <= bar.low);
        }
    }

    /// Live: the forming bar printing, the next bar opening, a correction
    /// to an older bar and a bar put into a gap all leave the candles what
    /// the whole series would have made them, to the bit.
    #[test]
    fn refreshing_from_what_changed_is_the_series_done_again() {
        let mut bars = series(30);
        let mut candles = Candles::of(&bars);

        let last = bars.len() - 1;
        bars[last].close += 2.25;
        bars[last].high += 2.25;
        candles.refresh(&bars, last);
        assert_eq!(candles, Candles::of(&bars));

        bars.push(Bar { ts: 30 * 60, open: 101.0, high: 103.0, low: 100.5, close: 102.0, volume: 4.0 });
        candles.refresh(&bars, last + 1);
        assert_eq!(candles, Candles::of(&bars));

        bars[7].close -= 3.0;
        bars[7].low -= 3.0;
        candles.refresh(&bars, 7);
        assert_eq!(candles, Candles::of(&bars));

        bars.insert(12, Bar { ts: 12 * 60 - 30, open: 99.0, high: 99.5, low: 98.0, close: 98.5, volume: 1.0 });
        candles.refresh(&bars, 12);
        assert_eq!(candles, Candles::of(&bars));

        // A shorter series, said to have changed past its end.
        bars.truncate(5);
        candles.refresh(&bars, 20);
        assert_eq!(candles, Candles::of(&bars));
        candles.refresh(&[], 0);
        assert!(candles.is_empty());
    }

    /// A print on the forming bar is one candle, in room already there.
    #[test]
    fn a_print_on_the_forming_bar_allocates_nothing() {
        let mut bars = series(500);
        let mut candles = Candles::of(&bars);
        let room = candles.candles.capacity();
        let at = candles.candles.as_ptr();
        let last = bars.len() - 1;
        for tick in 0..100 {
            bars[last].close += 0.01 * tick as f64;
            candles.refresh(&bars, last);
        }
        assert_eq!((candles.candles.capacity(), candles.candles.as_ptr()), (room, at));
        assert_eq!(candles, Candles::of(&bars));
    }

    /// A bar that is not a number is a candle that is not, and the candles
    /// after it carry on from the last that was, however they are reached.
    #[test]
    fn a_bar_that_is_not_a_number_is_one_candle_that_is_not() {
        let mut bars = series(12);
        bars[5].close = f64::NAN;
        let whole = Candles::of(&bars);
        assert!(whole.as_slice()[5].close.is_nan());
        assert!(whole.as_slice()[6..].iter().all(|candle| candle.open.is_finite() && candle.close.is_finite()));

        let mut live = Candles::of(&bars[..6]);
        live.refresh(&bars, 6);
        assert_eq!(format!("{live:?}"), format!("{whole:?}"));
    }
}
