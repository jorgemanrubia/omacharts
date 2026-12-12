//! Minute ladders from Sierra Chart's trades: volume at each price, on
//! each side, folded from the records of an intraday file. The fold the
//! Sierra Chart feed draws its charts' ladders with, and the one a reader of
//! the folder keeps a day at a time ([`folded_days`], [`super::cache`]).

use omacharts_ticks::ladders::{Day, Series, TradingDays};

use crate::ladders::{Minute, Side};

/// Days cut every 24 hours at 22:00 UTC: how ladders are kept, a day to a
/// file's entry. Only a unit of storage; nothing reads it as a session.
#[derive(Clone, Copy, Debug, Default)]
pub struct StoredDays;

/// Where [`StoredDays`] cut, seconds after midnight UTC.
pub const DAY_CUT: i64 = 79_200;

impl TradingDays for StoredDays {
    #[inline]
    fn of(&self, ts: i64) -> i64 {
        (ts - DAY_CUT).div_euclid(86_400)
    }
}

/// Where the day `day` of [`StoredDays`] starts, unix seconds.
pub fn day_start(day: i64) -> i64 {
    day.saturating_mul(86_400).saturating_add(DAY_CUT)
}

/// Records spanned before a fold is split across threads.
pub(crate) const PARALLEL_ABOVE: usize = 1 << 20;

/// One record's trades at its price, scaled by `multiplier`: its tick,
/// its price and [`sierra::prints::trades`]. `None` for a record whose price
/// is not a number.
pub(crate) type Prints = (i32, f64, [(u64, Side); 3]);

pub(crate) fn prints(record: &sierra::Record, multiplier: f64, tick_size: f64) -> Option<Prints> {
    let price = f64::from(record.close) * multiplier;
    let (tick, sides) = sierra::prints::trades(record, price, tick_size)?;
    Some((tick, price, sides))
}

/// The minutes of `records` after records up to `latest`, oldest first, in
/// whole ticks of `tick_size`, and the latest time once they are in. Each
/// record is in the minute of the time the bars of the file take it at: a
/// record written a little before the one ahead of it is in the minute
/// already open.
pub(crate) fn minutes_of(records: &[sierra::Record], multiplier: f64, tick_size: f64, mut latest: i64) -> (Vec<Minute>, i64) {
    let mut minutes: Vec<Minute> = Vec::new();
    for record in records {
        let Some((tick, price, sides)) = prints(record, multiplier, tick_size) else { continue };
        latest = sierra::fold::in_order(record.datetime, latest);
        let ts = sierra::unix_micros_from_sc(latest).div_euclid(60_000_000) * 60;
        let minute = match minutes.last_mut() {
            Some(minute) if minute.ts == ts => minute,
            _ => {
                minutes.push(Minute::opening(ts, price));
                minutes.last_mut().expect("just pushed")
            }
        };
        // One trade, counted once, on the side that took it.
        let mut counted = false;
        for (size, side) in sides {
            if size > 0 {
                minute.add_trade(tick, price, size, side, u32::from(!counted));
                counted = true;
            }
        }
    }
    (minutes, latest)
}

/// [`minutes_of`], split across threads at minute boundaries for a span
/// long enough to be worth it.
pub fn minutes_in(records: &[sierra::Record], multiplier: f64, tick_size: f64) -> Vec<Minute> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    if records.len() < PARALLEL_ABOVE || threads < 2 {
        return minutes_of(records, multiplier, tick_size, i64::MIN).0;
    }
    // Cut where a minute starts, so no minute is in two pieces.
    let mut cuts = vec![0];
    for piece in 1..threads {
        let at = records.len() * piece / threads;
        let minute = records[at].unix_seconds().div_euclid(60);
        let from = *cuts.last().unwrap_or(&0);
        let cut = from + records[from..].partition_point(|record| record.unix_seconds().div_euclid(60) < minute);
        if cut > from && cut < records.len() {
            cuts.push(cut);
        }
    }
    cuts.push(records.len());
    let pieces: Vec<&[sierra::Record]> = cuts.windows(2).map(|w| &records[w[0]..w[1]]).collect();
    let folded: Vec<(Vec<Minute>, i64)> = std::thread::scope(|scope| {
        let folding: Vec<_> =
            pieces.iter().map(|piece| scope.spawn(move || minutes_of(piece, multiplier, tick_size, i64::MIN))).collect();
        folding.into_iter().map(|folded| folded.join().unwrap_or_default()).collect()
    });
    // Joined as one fold would have made them: a piece that opens on a
    // record written before the latest of the pieces ahead is folded again
    // from that latest, and its first minute, if it is the minute already
    // open, goes on in it.
    let mut minutes: Vec<Minute> = Vec::with_capacity(folded.iter().map(|(minutes, _)| minutes.len()).sum());
    let mut latest = i64::MIN;
    for (piece, (mut piece_minutes, mut last)) in pieces.iter().zip(folded) {
        let Some(first) = piece.iter().find(|record| f64::from(record.close).is_finite()) else { continue };
        if first.datetime < latest {
            (piece_minutes, last) = minutes_of(piece, multiplier, tick_size, latest);
        }
        latest = last;
        let mut rest = piece_minutes.into_iter();
        if let (Some(open), Some(next)) = (minutes.last_mut(), rest.as_slice().first())
            && next.ts == open.ts
        {
            open.merge(next);
            rest.next();
        }
        minutes.extend(rest);
    }
    minutes
}

/// `records` folded into minute ladders, grouped into days of
/// [`StoredDays`].
pub fn days(records: &[sierra::Record], multiplier: f64, tick_size: f64) -> Vec<Day> {
    let mut series = Series::new(tick_size);
    for minute in minutes_in(records, multiplier, tick_size) {
        series.insert(&StoredDays, minute);
    }
    series.days
}

/// The days holding `from..to` of `records`' minute ladders, each encoded by
/// [`omacharts_ticks::ladders::encode_day`]: the span's own trades, a day
/// either side, folded and kept nowhere.
pub fn folded_days(records: &[sierra::Record], multiplier: f64, tick_size: f64, from: i64, to: i64) -> Vec<Vec<u8>> {
    let (first, last) = (StoredDays.of(from), StoredDays.of(to - 1));
    let lo_at = sierra::sc_from_unix_micros(day_start(first) * 1_000_000);
    let hi_at = sierra::sc_from_unix_micros(day_start(last + 1) * 1_000_000);
    let lo = records.partition_point(|r| r.datetime < lo_at);
    let hi = records.partition_point(|r| r.datetime < hi_at).max(lo);
    days(&records[lo..hi], multiplier, tick_size)
        .iter()
        .filter(|day| (first..=last).contains(&day.day))
        .map(|day| omacharts_ticks::ladders::encode_day(day, tick_size))
        .collect()
}
