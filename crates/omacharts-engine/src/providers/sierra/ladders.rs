//! Sierra Chart's volume at price, from the trades in its intraday files.
//!
//! Every record of a tick file is one trade with the volume that traded at
//! the bid and the volume that traded at the ask, so a minute ladder here
//! is exact: built from the prints, never estimated from a bar's range.
//! History is the mapped file, a span of it found by binary search and
//! folded a minute at a time — across threads for a long span — and live is
//! the file growing, each flush folded into the forming minute.
//!
//! Its single trades, for large orders, are the same records as prints:
//! history is a span of the mapped file, and live is the file growing, each
//! flush handed on as the prints history would have read from it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ladders::{Forming, Minute, Side};
use crate::studies::orders::Print;
use crate::provider::{LadderSink, LadderUpdate, Ladders, PrintSink, ProviderError, Subscription};

use super::{mapped, not_set_up, opened, read_failed, Resolved, Sierra};

/// How far back a request may go, in days: as far as a file does, which
/// for a quarterly contract is about four months.
const HISTORY_DAYS: u32 = 400;

/// Records spanned before a fold is split across threads.
const PARALLEL_ABOVE: usize = 1 << 20;

/// One record's trades at its price, scaled by `multiplier`: its tick,
/// its price and [`sierra::prints::trades`]. `None` for a record whose price
/// is not a number.
type Prints = (i32, f64, [(u64, Side); 3]);

fn prints(record: &sierra::Record, multiplier: f64, tick_size: f64) -> Option<Prints> {
    let price = f64::from(record.close) * multiplier;
    let (tick, sides) = sierra::prints::trades(record, price, tick_size)?;
    Some((tick, price, sides))
}

/// The minutes of `records` after records up to `latest`, oldest first, in
/// whole ticks of `tick_size`, and the latest time once they are in. Each
/// record is in the minute of the time the bars of the file take it at: a
/// record written a little before the one ahead of it is in the minute
/// already open.
fn minutes_of(records: &[sierra::Record], multiplier: f64, tick_size: f64, mut latest: i64) -> (Vec<Minute>, i64) {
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
pub(super) fn minutes_in(records: &[sierra::Record], multiplier: f64, tick_size: f64) -> Vec<Minute> {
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

struct Watching {
    stop: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<sierra::StopHandle>>>,
}

impl Subscription for Watching {}

impl Drop for Watching {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(wake) = self.wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            wake.stop();
        }
    }
}

/// Follow `symbol`'s file, folding each flush into the forming minute:
/// the minute forming after each, and a minute as it seals. The file
/// started over is a drop, and following it again the feed resumed.
fn watch(symbol: String, tick_size: f64, say: &dyn Fn(LadderUpdate), stop: &AtomicBool, wake: &Mutex<Option<sierra::StopHandle>>) {
    let mut started = false;
    let mut forming = Forming::new(tick_size);
    while !stop.load(Ordering::Acquire) {
        let Some(resolved) = opened().and_then(|opened| opened.resolve(&symbol)) else { return };
        let Some(path) = resolved.scid else { return };
        let multiplier = resolved.multiplier;
        let Ok(scid) = mapped(&path) else { return };
        let position = scid.lock().unwrap_or_else(|e| e.into_inner()).len();
        let Ok(mut tail) = sierra::Tail::open(&path, position) else { return };
        *wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(tail.stop_handle());
        if std::mem::replace(&mut started, true) {
            say(LadderUpdate::Resumed);
        }
        loop {
            if stop.load(Ordering::Acquire) {
                return;
            }
            match tail.wait(Duration::from_secs(5)) {
                Ok(sierra::Appended::Records(records)) => {
                    for record in records {
                        let Some((tick, _, sides)) = prints(record, multiplier, tick_size) else { continue };
                        let nanos = record.unix_micros() * 1_000;
                        for (size, side) in sides.into_iter().filter(|(size, _)| *size > 0) {
                            if let Some(sealed) = forming.push(nanos, tick, size, side) {
                                say(LadderUpdate::Sealed { minute: sealed, covered: forming.covered() });
                            }
                        }
                    }
                    if let Some(current) = forming.current() {
                        say(LadderUpdate::Forming(current.clone()));
                    }
                }
                Ok(sierra::Appended::Idle) => {
                    let now = chrono::Utc::now().timestamp();
                    if let Some(sealed) = forming.seal_by(now) {
                        say(LadderUpdate::Sealed { minute: sealed, covered: forming.covered() });
                    }
                }
                Ok(sierra::Appended::Stopped) => return,
                Ok(sierra::Appended::Truncated | sierra::Appended::Replaced | sierra::Appended::Removed) | Err(_) => {
                    say(LadderUpdate::Dropped(forming.disconnect()));
                    break;
                }
            }
        }
    }
}

/// How long before a stream of trades opens it starts, in seconds. Large
/// orders reads history only up to the last minute settled, so the trades
/// since then come from the stream; any it read already it leaves out.
const REPLAYED: i64 = 180;

/// How many records before where a stream of trades starts are read for
/// whether a trade Sierra Chart split is still being read there.
const SPLIT_LOOKBACK: usize = 1024;

/// How often a stream of trades looks again for the file it follows: the
/// root rolled, or the folder went over to the other service and writes
/// another file of the contract.
const PRINTS_RECHECK: Duration = Duration::from_secs(60);

/// The file `symbol`'s trades are read from now, and what its prices are
/// multiplied by.
fn trades_file(symbol: &str) -> Option<(PathBuf, f64)> {
    let resolved = opened()?.resolve(symbol)?;
    Some((resolved.scid?, resolved.multiplier))
}

fn wall_clock() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Follow the file `file` names, handing each flush's trades to `say` as
/// [`sierra::prints::prints_in`] reads them for history: the same price,
/// side and split trades. It starts [`REPLAYED`] seconds before `clock`
/// says it is, and follows the file named again once it is replaced,
/// started over or another, from as far back.
fn follow_prints(
    file: &dyn Fn() -> Option<(PathBuf, f64)>,
    tick_size: f64,
    clock: fn() -> i64,
    say: &dyn Fn(&[Print]),
    stop: &AtomicBool,
    wake: &Mutex<Option<sierra::StopHandle>>,
) {
    let mut batch: Vec<Print> = Vec::new();
    while !stop.load(Ordering::Acquire) {
        let Some((path, multiplier)) = file() else { return };
        let Ok(scid) = mapped(&path) else { return };
        // Where to start, and whether a split trade is being read there.
        let (start, mut prints) = {
            let scid = scid.lock().unwrap_or_else(|e| e.into_inner());
            let start = scid.len() - scid.from(clock() - REPLAYED).len();
            let mut prints = sierra::prints::Prints::new();
            for record in &scid.records()[start.saturating_sub(SPLIT_LOOKBACK)..start] {
                prints.push(record, f64::from(record.close) * multiplier, tick_size, |_| {});
            }
            (start, prints)
        };
        let Ok(mut tail) = sierra::Tail::open(&path, start) else { return };
        *wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(tail.stop_handle());
        let mut checked = Instant::now();
        loop {
            if stop.load(Ordering::Acquire) {
                return;
            }
            match tail.wait(Duration::from_secs(5)) {
                Ok(sierra::Appended::Records(records)) => {
                    batch.clear();
                    for record in records {
                        prints.push(record, f64::from(record.close) * multiplier, tick_size, |print| batch.push(print));
                    }
                    if !batch.is_empty() {
                        say(&batch);
                    }
                }
                Ok(sierra::Appended::Idle) => {}
                Ok(sierra::Appended::Stopped) => return,
                Ok(sierra::Appended::Truncated | sierra::Appended::Replaced | sierra::Appended::Removed) => break,
                Err(_) => {
                    std::thread::sleep(Duration::from_secs(5));
                    break;
                }
            }
            if checked.elapsed() >= PRINTS_RECHECK {
                checked = Instant::now();
                if file().is_some_and(|(now, _)| now != path) {
                    break;
                }
            }
        }
    }
}

/// The files `symbol` is read from, as every reader here finds them.
fn resolved(symbol: &str) -> Result<Resolved, ProviderError> {
    opened().ok_or_else(not_set_up)?.resolve(symbol).ok_or(ProviderError::NotFound)
}

impl Ladders for Sierra {
    /// A contract Sierra Chart has trades of, or a root whose front month
    /// it has.
    fn serves(&self, symbol: &str) -> bool {
        resolved(symbol).is_ok_and(|resolved| resolved.records > 0)
    }

    fn history_days(&self) -> u32 {
        HISTORY_DAYS
    }

    /// The file a root is read from: its front month, which rolls.
    fn contract(&self, symbol: &str) -> Option<String> {
        resolved(symbol).ok().map(|resolved| resolved.stem)
    }

    /// The file the trades are read from: of the two a folder may have of
    /// a contract, the one written now.
    fn source(&self, symbol: &str) -> Option<String> {
        resolved(symbol).ok().map(|resolved| resolved.stem)
    }

    fn minutes(&self, symbol: &str, tick_size: f64, from: i64, to: i64) -> Result<Vec<Minute>, ProviderError> {
        let resolved = resolved(symbol)?;
        let scid = mapped(resolved.scid.as_ref().ok_or(ProviderError::NotFound)?)?;
        let scid = scid.lock().unwrap_or_else(|e| e.into_inner());
        Ok(minutes_in(scid.between(from, to), resolved.multiplier, tick_size))
    }

    /// Every record of a tick file is one trade.
    fn has_prints(&self, symbol: &str) -> bool {
        self.serves(symbol)
    }

    fn prints(&self, symbol: &str, tick_size: f64, from: i64, to: i64) -> Result<Vec<Print>, ProviderError> {
        let resolved = resolved(symbol)?;
        let scid = mapped(resolved.scid.as_ref().ok_or(ProviderError::NotFound)?)?;
        let scid = scid.lock().unwrap_or_else(|e| e.into_inner());
        Ok(sierra::prints::prints_in(scid.between(from, to), resolved.multiplier, tick_size))
    }

    /// Each flush Sierra Chart makes to the file, as it lands.
    fn watch_prints(&self, symbol: &str, tick_size: f64, sink: PrintSink) -> Result<Option<Box<dyn Subscription>>, ProviderError> {
        let stop = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Mutex::new(None));
        let (stopping, waking) = (stop.clone(), wake.clone());
        let symbol = symbol.to_string();
        std::thread::Builder::new()
            .name("omacharts sierra trades".into())
            .spawn(move || {
                let say = |prints: &[Print]| {
                    if !stopping.load(Ordering::Acquire) {
                        sink(prints);
                    }
                };
                follow_prints(&|| trades_file(&symbol), tick_size, wall_clock, &say, &stopping, &waking);
            })
            .map_err(|error| read_failed(std::io::Error::other(error)))?;
        Ok(Some(Box::new(Watching { stop, wake })))
    }

    fn watch(&self, symbol: &str, tick_size: f64, sink: LadderSink) -> Result<Box<dyn Subscription>, ProviderError> {
        let stop = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Mutex::new(None));
        let (stopping, waking) = (stop.clone(), wake.clone());
        let symbol = symbol.to_string();
        std::thread::Builder::new()
            .name("omacharts sierra ladders".into())
            .spawn(move || {
                let say = |update: LadderUpdate| {
                    if !stopping.load(Ordering::Acquire) {
                        sink(update);
                    }
                };
                watch(symbol, tick_size, &say, &stopping, &waking);
            })
            .map_err(|error| read_failed(std::io::Error::other(error)))?;
        Ok(Box::new(Watching { stop, wake }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ladders::to_tick;
    use crate::studies::orders::Aggressor;

    fn trade(seconds: i64, price: f32, size: u32, at_ask: bool) -> sierra::Record {
        let micros = seconds * 1_000_000;
        sierra::Record {
            datetime: sierra::sc_from_unix_micros(micros),
            open: 0.0,
            high: price + 25.0,
            low: price,
            close: price,
            trades: 1,
            volume: size,
            bid_volume: if at_ask { 0 } else { size },
            ask_volume: if at_ask { size } else { 0 },
        }
    }

    /// A minute's ladder is the trades in it, each at its price and on the
    /// side that took it, priced at the file's scale.
    #[test]
    fn a_minute_is_the_trades_in_it_on_the_side_that_took_them() {
        let records = [trade(600, 764700.0, 2, true), trade(630, 764725.0, 3, false), trade(661, 764700.0, 1, true)];
        let minutes = minutes_of(&records, 0.01, 0.25, i64::MIN).0;
        assert_eq!(minutes.len(), 2);
        let first = &minutes[0];
        assert_eq!((first.ts, first.open, first.high, first.close, first.volume), (600, 7647.0, 7647.25, 7647.25, 5));
        assert_eq!(first.ladder.at(to_tick(7647.0, 0.25)).at_ask, 2);
        assert_eq!(first.ladder.at(to_tick(7647.25, 0.25)).at_bid, 3);
        assert_eq!((first.ladder.sides.ask_trades, first.ladder.sides.bid_trades), (1, 1));
        assert_eq!(minutes[1].ts, 660);
    }

    /// A file of a month of trades, as Sierra Chart writes one: a header and
    /// fixed-size records, oldest first.
    fn month_of_trades(path: &std::path::Path, start: i64) -> Vec<sierra::Record> {
        let records: Vec<sierra::Record> = (0..30 * 24 * 120)
            .map(|i| trade(start + i * 30, 764_700.0 + ((i * 7) % 41) as f32 * 25.0, 1 + (i % 4) as u32, i % 3 == 0))
            .collect();
        write_scid(path, &records);
        records
    }

    /// `records` as a file's bytes hold them.
    fn bytes_of(records: &[sierra::Record]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(records.len() * sierra::scid::RECORD_SIZE);
        for r in records {
            bytes.extend_from_slice(&r.datetime.to_le_bytes());
            for price in [r.open, r.high, r.low, r.close] {
                bytes.extend_from_slice(&price.to_le_bytes());
            }
            for count in [r.trades, r.volume, r.bid_volume, r.ask_volume] {
                bytes.extend_from_slice(&count.to_le_bytes());
            }
        }
        bytes
    }

    /// A file of `records`, as Sierra Chart writes one: a header and
    /// fixed-size records, oldest first.
    fn write_scid(path: &std::path::Path, records: &[sierra::Record]) {
        let mut bytes = vec![0u8; sierra::scid::HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"SCID");
        bytes[4..8].copy_from_slice(&(sierra::scid::HEADER_SIZE as u32).to_le_bytes());
        bytes[8..12].copy_from_slice(&(sierra::scid::RECORD_SIZE as u32).to_le_bytes());
        bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&bytes_of(records));
        std::fs::write(path, bytes).unwrap();
    }

    /// Sierra Chart flushing `records` to the end of the file.
    fn flush(path: &std::path::Path, records: &[sierra::Record]) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(&bytes_of(records)).unwrap();
    }

    /// 2026-09-21 14:00 UTC, when the streams below open.
    const OPENS: i64 = 1_789_999_200;

    fn opens() -> i64 {
        OPENS
    }

    /// A stream of `path`'s trades on a thread of its own, into a channel:
    /// stopped as a subscription is dropped.
    struct Streamed {
        prints: std::sync::mpsc::Receiver<Vec<Print>>,
        watching: Option<Watching>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Streamed {
        fn of(path: &std::path::Path, multiplier: f64, tick_size: f64) -> Streamed {
            let (send, prints) = std::sync::mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let wake = Arc::new(Mutex::new(None));
            let (stopping, waking, path) = (stop.clone(), wake.clone(), path.to_path_buf());
            let thread = std::thread::spawn(move || {
                let file = || Some((path.clone(), multiplier));
                let say = |prints: &[Print]| send.send(prints.to_vec()).unwrap();
                follow_prints(&file, tick_size, opens, &say, &stopping, &waking);
            });
            Streamed { prints, watching: Some(Watching { stop, wake }), thread: Some(thread) }
        }

        /// What arrives until `count` prints have, or a few seconds pass.
        fn take(&self, count: usize) -> Vec<Print> {
            let mut taken = Vec::new();
            let until = Instant::now() + Duration::from_secs(10);
            while taken.len() < count {
                let left = until.saturating_duration_since(Instant::now());
                match self.prints.recv_timeout(left) {
                    Ok(batch) => taken.extend(batch),
                    Err(_) => break,
                }
            }
            taken
        }

        /// Stopped, and its thread ended.
        fn stop(mut self) {
            drop(self.watching.take());
            self.thread.take().unwrap().join().unwrap();
        }
    }

    /// Trades appended to the file arrive as they land, each the print the
    /// history reads of it, at the same price, on the same side, a split
    /// trade continued across where the stream started; the last minutes
    /// before it opened come first, and nothing older.
    #[test]
    fn a_live_file_s_trades_arrive_as_history_reads_them() {
        let dir = std::env::temp_dir().join(format!("omacharts-sierra-live-prints-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ESZ26_FUT_CME.scid");
        let mut split = trade(OPENS - REPLAYED - 5, 764_700.0, 3, true);
        split.open = sierra::FIRST_SUB_TRADE_OF_UNBUNDLED_TRADE;
        let mut rest = trade(OPENS - REPLAYED + 5, 764_725.0, 4, true);
        rest.open = sierra::LAST_SUB_TRADE_OF_UNBUNDLED_TRADE;
        let mut both = trade(OPENS - 30, 764_750.0, 9, true);
        (both.bid_volume, both.ask_volume) = (2, 5);
        let before = [trade(OPENS - 3_600, 764_600.0, 1, false), split, rest, both];
        write_scid(&path, &before);

        let stream = Streamed::of(&path, 0.01, 0.25);
        let replayed = stream.take(4);
        let flushed = [trade(OPENS + 1, 764_700.0, 120, false), trade(OPENS + 2, 764_725.0, 1, true)];
        flush(&path, &flushed);
        let live = stream.take(2);
        stream.stop();

        let all: Vec<sierra::Record> = before.iter().chain(&flushed).copied().collect();
        let history = sierra::prints::prints_in(&all, 0.01, 0.25);
        let from = (OPENS - REPLAYED) * 1_000_000_000;
        let expected: Vec<Print> = history.iter().filter(|print| print.ts_nanos >= from).copied().collect();
        assert_eq!(replayed.iter().chain(&live).copied().collect::<Vec<_>>(), expected);
        assert!(replayed[0].continues(), "the split trade goes on from before the stream");
        assert_eq!(
            live.iter().map(|print| (print.ts_nanos, print.tick, print.size(), print.side())).collect::<Vec<_>>(),
            [
                ((OPENS + 1) * 1_000_000_000, to_tick(7647.0, 0.25), 120, Aggressor::Sell),
                ((OPENS + 2) * 1_000_000_000, to_tick(7647.25, 0.25), 1, Aggressor::Buy),
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A day weeks back in a file is found by its time, not read through to,
    /// and its minutes are exactly the minutes of its trades.
    #[test]
    fn a_day_deep_in_a_file_is_read_by_its_time_and_whole() {
        let dir = std::env::temp_dir().join(format!("omacharts-sierra-ladders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ESZ26_FUT_CME.scid");
        let start = 1_790_000_000 - 1_790_000_000 % 86_400;
        let records = month_of_trades(&path, start);
        let scid = sierra::Scid::open(&path).unwrap();
        assert_eq!(scid.len(), records.len());

        let (from, to) = (start + 4 * 86_400 + 14 * 3_600, start + 4 * 86_400 + 20 * 3_600);
        let read = scid.between(from, to);
        assert_eq!(read.len(), 6 * 120, "the six hours' trades and no others");
        let expected: Vec<sierra::Record> =
            records.iter().filter(|r| (from..to).contains(&r.unix_seconds())).copied().collect();
        assert_eq!(minutes_in(read, 0.01, 0.25), minutes_of(&expected, 0.01, 0.25, i64::MIN).0);
        assert_eq!(minutes_in(read, 0.01, 0.25).len(), 6 * 60);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Split across threads, the minutes are the same minutes: records
    /// written out of order, and one stamped far ahead, included.
    #[test]
    fn minutes_folded_in_pieces_are_the_minutes_folded_whole() {
        let mut records: Vec<sierra::Record> = (0..(PARALLEL_ABOVE as i64 + 5_000))
            .map(|i| trade(1_700_000_000 + i / 7, 764700.0 + (i % 13) as f32 * 25.0, 1 + (i % 3) as u32, i % 2 == 0))
            .collect();
        for (i, record) in records.iter_mut().enumerate() {
            match i % 997 {
                0 => record.datetime -= 30_000_000,
                1 if i % 3 == 0 => record.datetime += 86_400_000_000,
                _ => {}
            }
        }
        assert_eq!(minutes_in(&records, 0.01, 0.25), minutes_of(&records, 0.01, 0.25, i64::MIN).0);
    }

    /// A record written before the one ahead of it is in the minute already
    /// open, as the bars of the file take it, and a price below zero is a
    /// price.
    #[test]
    fn a_minute_takes_its_trades_as_the_bars_do() {
        let records = [
            trade(600, 100.0, 1, true),
            trade(665, 200.0, 1, true),
            trade(655, -350.0, 4, false),
            trade(720, 0.0, 2, true),
        ];
        let minutes = minutes_of(&records, 0.01, 0.25, i64::MIN).0;
        assert_eq!(minutes.iter().map(|m| (m.ts, m.volume)).collect::<Vec<_>>(), [(600, 1), (660, 5), (720, 2)]);
        assert_eq!(minutes[1].low, -3.5);
        assert_eq!(minutes[1].ladder.at(to_tick(-3.5, 0.25)).at_bid, 4);
        let bars = sierra::fold::bars(&records, 60, 0.01);
        assert_eq!(bars.iter().map(|b| (b.start, b.volume)).collect::<Vec<_>>(), [(600, 1), (660, 5), (720, 2)]);
    }
}

