use super::*;

use chrono::{NaiveDate, TimeZone};
use omacharts_ticks::ladders::decode_day;

/// A Sierra Chart install of made-up files, removed when dropped.
struct Install(PathBuf);

impl Install {
    fn new(name: &str) -> Install {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("omacharts-sierra-folder-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Data")).unwrap();
        std::fs::write(root.join("Sierra4.config"), b"").unwrap();
        Install(root)
    }

    fn data(&self) -> PathBuf {
        self.0.join("Data")
    }

    fn path(&self, stem: &str) -> PathBuf {
        self.data().join(format!("{stem}.scid"))
    }

    /// `stem.scid` holding `records`.
    fn scid(&self, stem: &str, records: &[sierra::Record]) -> &Install {
        std::fs::write(self.path(stem), bytes(records)).unwrap();
        self
    }

    /// `records` appended to `stem.scid`, as Sierra Chart records.
    fn append(&self, stem: &str, records: &[sierra::Record]) {
        use std::io::Write;
        let mut file = std::fs::File::options().append(true).open(self.path(stem)).unwrap();
        file.write_all(&bytes(records)[sierra::scid::HEADER_SIZE..]).unwrap();
    }

    fn feed(&self, today: NaiveDate) -> Feed {
        Feed::open(&self.data()).unwrap().on(today)
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bytes(records: &[sierra::Record]) -> Vec<u8> {
    let mut bytes = vec![0u8; sierra::scid::HEADER_SIZE];
    bytes[0..4].copy_from_slice(b"SCID");
    bytes[4..8].copy_from_slice(&(sierra::scid::HEADER_SIZE as u32).to_le_bytes());
    bytes[8..12].copy_from_slice(&(sierra::scid::RECORD_SIZE as u32).to_le_bytes());
    for record in records {
        bytes.extend_from_slice(&record.datetime.to_le_bytes());
        for price in [record.open, record.high, record.low, record.close] {
            bytes.extend_from_slice(&price.to_le_bytes());
        }
        for count in [record.trades, record.volume, record.bid_volume, record.ask_volume] {
            bytes.extend_from_slice(&count.to_le_bytes());
        }
    }
    bytes
}

/// A trade at `secs`, priced `price`, of `size` lifting the offer.
fn trade(secs: i64, price: f32, size: u32) -> sierra::Record {
    sierra::Record {
        datetime: sierra::sc_from_unix_micros(secs * 1_000_000),
        open: 0.0,
        high: price,
        low: price,
        close: price,
        trades: 1,
        volume: size,
        bid_volume: 0,
        ask_volume: size,
    }
}

/// A trade every `every` seconds from `from` and before `to`, its price
/// walking a tick at a time.
fn trades(from: i64, to: i64, every: i64, base: f32) -> Vec<sierra::Record> {
    (0..)
        .map(|n| from + n * every)
        .take_while(|secs| *secs < to)
        .enumerate()
        .map(|(n, secs)| trade(secs, base + (n % 9) as f32 * 0.25, 1 + (n % 3) as u32))
        .collect()
}

fn utc(year: i32, month: u32, day: u32, hour: u32) -> i64 {
    chrono::Utc.with_ymd_and_hms(year, month, day, hour, 0, 0).unwrap().timestamp()
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

/// Scratch of its own for a cache, removed when dropped.
struct Kept(PathBuf);

impl Kept {
    fn new(name: &str) -> Kept {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("omacharts-sierra-kept-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Kept(dir)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// September's roll, the 10th, cuts at the trading day's open: 18:00 New
/// York the evening before, 22:00 UTC in summer.
const SEPTEMBER_ROLL: (i32, u32, u32, u32) = (2026, 9, 9, 22);

#[test]
fn a_root_is_each_month_over_the_span_it_was_the_front_month() {
    let install = Install::new("stitched");
    let roll = utc(SEPTEMBER_ROLL.0, SEPTEMBER_ROLL.1, SEPTEMBER_ROLL.2, SEPTEMBER_ROLL.3);
    let (from, to) = (roll - 2 * 86_400, roll + 2 * 86_400);
    install.scid("ESU26_FUT_CME", &trades(from, to, 30, 6_000.0)).scid("ESZ26_FUT_CME", &trades(from, to, 30, 6_050.0));
    let feed = install.feed(date(2026, 10, 1));
    assert_eq!(feed.front("ES").as_deref(), Some("ESZ26"));
    assert_eq!(feed.contracts("ES"), ["ESU26", "ESZ26"]);
    assert_eq!(feed.roots(), ["ES"]);

    let series = feed.minutes("ES", from, None).unwrap();
    assert_eq!(series.parts.len(), 2);
    let (september, december) = (&series.parts[0], &series.parts[1]);
    assert_eq!((september.contract.as_str(), september.first, september.to), ("ESU26", 0, Some(roll)));
    assert_eq!((december.contract.as_str(), december.from, december.to), ("ESZ26", roll, None));
    assert_eq!(series.bars.time[december.first], roll, "December from the trading day's open");
    assert!(series.bars.close[..december.first].iter().all(|close| *close < 6_010.0), "September's own prices, as traded");
    assert!(series.bars.close[december.first..].iter().all(|close| *close >= 6_050.0));
    assert!(series.bars.time.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(series.contract(), Some("ESZ26"));
    assert_eq!(december.path.as_deref(), Some(install.path("ESZ26_FUT_CME").as_path()));

    // A dated contract is its own file, whole.
    let own = feed.minutes("ESU26", from, None).unwrap();
    assert_eq!(own.bars.len(), ((to - from) / 60) as usize);
    assert_eq!(own.parts[0].contract, "ESU26");
    assert_eq!(feed.minutes("ESU6", from, None).unwrap(), own, "spelled either way");
}

/// With December's data up to date and no March file yet, the series runs
/// on past December's roll: the rule's front month has no file, so the
/// soonest unexpired one Sierra Chart has is the front.
#[test]
fn the_newest_contract_runs_past_its_roll_until_the_next_has_a_file() {
    let install = Install::new("past-roll");
    let roll = utc(2026, 12, 9, 23);
    let (from, to) = (roll - 2 * 86_400, roll + 2 * 86_400);
    install.scid("ESZ26_FUT_CME", &trades(from, to, 30, 6_800.0));
    let feed = install.feed(date(2026, 12, 11));
    assert_eq!(feed.front("ES").as_deref(), Some("ESZ26"));
    let series = feed.minutes("ES", from, None).unwrap();
    assert_eq!(series.parts.len(), 1);
    assert_eq!(*series.bars.time.last().unwrap(), to - 60, "past the roll, to the file's end");

    // March's file appears: it takes over at the roll.
    install.scid("ESH27_FUT_CME", &trades(roll - 86_400, to, 60, 6_850.0));
    let feed = install.feed(date(2026, 12, 11));
    assert_eq!(feed.front("ES").as_deref(), Some("ESH27"));
    let series = feed.minutes("ES", from, None).unwrap();
    let contracts: Vec<&str> = series.parts.iter().map(|part| part.contract.as_str()).collect();
    assert_eq!(contracts, ["ESZ26", "ESH27"]);
    assert_eq!(series.parts[1].from, roll);
}

/// A month with no file is drawn from the month after it, over its span.
#[test]
fn a_missing_month_is_stood_in_for_by_the_next() {
    let install = Install::new("stood-in");
    let roll = utc(SEPTEMBER_ROLL.0, SEPTEMBER_ROLL.1, SEPTEMBER_ROLL.2, SEPTEMBER_ROLL.3);
    let (from, to) = (roll - 86_400, roll + 86_400);
    install.scid("ESZ26_FUT_CME", &trades(from, to, 60, 6_050.0));
    let series = install.feed(date(2026, 10, 1)).minutes("ES", from, None).unwrap();
    assert_eq!(series.parts.len(), 1);
    assert_eq!(series.parts[0].contract, "ESZ26");
    assert_eq!(series.bars.time[0], from);
}

#[test]
fn a_span_is_the_bars_from_its_start_and_before_its_end() {
    let install = Install::new("span");
    let start = utc(2026, 10, 5, 14);
    install.scid("ESZ26_FUT_CME", &trades(start, start + 3_600, 10, 6_050.0));
    let kept = Kept::new("span");
    for feed in [install.feed(date(2026, 10, 6)), install.feed(date(2026, 10, 6)).cached(&kept.0)] {
        let series = feed.minutes("ES", start + 600, Some(start + 1_200)).unwrap();
        assert_eq!(series.bars.len(), 10);
        assert_eq!((series.bars.time[0], *series.bars.time.last().unwrap()), (start + 600, start + 1_140));
        let hours = feed.bars("ES", Timeframe::minutes(15), start, None).unwrap();
        assert_eq!(hours.bars.time, [start, start + 900, start + 1_800, start + 2_700]);
        assert_eq!(hours.bars.volume.iter().sum::<f64>(), series_volume(&feed, start));
    }
}

fn series_volume(feed: &Feed, start: i64) -> f64 {
    feed.minutes("ES", start, None).unwrap().bars.volume.iter().sum()
}

/// A part that starts inside a bucket keeps the bucket it starts in.
#[test]
fn a_resampled_series_keeps_each_part_where_its_bucket_is() {
    let install = Install::new("resampled");
    let roll = utc(SEPTEMBER_ROLL.0, SEPTEMBER_ROLL.1, SEPTEMBER_ROLL.2, SEPTEMBER_ROLL.3);
    install.scid("ESU26_FUT_CME", &trades(roll - 7_200, roll + 7_200, 60, 6_000.0)).scid("ESZ26_FUT_CME", &trades(roll - 7_200, roll + 7_200, 60, 6_050.0));
    let series = install.feed(date(2026, 10, 1)).bars("ES", Timeframe::hours(1), roll - 7_200, None).unwrap();
    assert_eq!(series.bars.time, [roll - 7_200, roll - 3_600, roll, roll + 3_600]);
    assert_eq!(series.parts.iter().map(|part| part.first).collect::<Vec<_>>(), [0, 2]);
}

#[test]
fn the_data_folder_and_its_install_are_the_same_folder() {
    let install = Install::new("either");
    let start = utc(2026, 10, 5, 14);
    install.scid("ESZ26_FUT_CME", &trades(start, start + 600, 10, 6_050.0));
    let by_install = Feed::open(&install.0).unwrap().on(date(2026, 10, 6));
    let by_data = install.feed(date(2026, 10, 6));
    assert_eq!(by_install.minutes("ES", start, None).unwrap(), by_data.minutes("ES", start, None).unwrap());
    assert!(by_data.folder().install.is_some(), "the install above it");
    assert!(Feed::open(&install.0.join("nothing")).is_err());
}

/// The cache folds a file once, then only what it gained; a file it was
/// not folded from is folded again whole. Whatever it did, the bars are the
/// whole file's fold.
#[test]
fn kept_minutes_are_carried_forward_and_folded_again_as_the_file_changes() {
    let install = Install::new("kept-minutes");
    let kept = Kept::new("minutes");
    let cache = cache::Cache::new(kept.0.clone());
    let start = utc(2026, 10, 5, 14);
    let first = trades(start, start + 600, 7, 6_050.0);
    install.scid("ESZ26_FUT_CME", &first);
    let path = install.path("ESZ26_FUT_CME");
    let whole = |multiplier| cache::fold_minutes(sierra::Scid::open(&path).unwrap().records(), multiplier);

    let read = cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap();
    assert!(read.folded());
    assert_eq!(read.all(), whole(0.01));

    let again = cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap();
    assert!(!again.folded(), "nothing new: read back");
    assert_eq!(again.all(), whole(0.01));

    // Trades land in the minute that was still trading, and after it.
    install.append("ESZ26_FUT_CME", &trades(start + 600 - 3, start + 900, 5, 6_060.0));
    let carried = cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap();
    assert!(carried.folded());
    assert_eq!(carried.all(), whole(0.01), "the open minute folded again with the rest");
    assert!(!cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap().folded());

    // Sierra Chart downloads the contract again: other records.
    install.scid("ESZ26_FUT_CME", &trades(start - 60, start + 900, 11, 6_070.0));
    let refolded = cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap();
    assert!(refolded.folded());
    assert_eq!(refolded.all(), whole(0.01));

    // A shorter file is another file.
    install.scid("ESZ26_FUT_CME", &first[..10]);
    assert_eq!(cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap().all(), whole(0.01));

    // Another multiplier is kept apart.
    assert_eq!(cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 1.0).unwrap().all(), whole(1.0));
    assert!(!cache.minutes("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01).unwrap().folded());
}

#[test]
fn a_cached_feed_answers_as_an_uncached_one() {
    let install = Install::new("cached");
    let kept = Kept::new("cached");
    let roll = utc(SEPTEMBER_ROLL.0, SEPTEMBER_ROLL.1, SEPTEMBER_ROLL.2, SEPTEMBER_ROLL.3);
    install.scid("ESU26_FUT_CME", &trades(roll - 86_400, roll + 3_600, 13, 6_000.0)).scid("ESZ26_FUT_CME", &trades(roll - 3_600, roll + 86_400, 13, 6_050.0));
    let plain = install.feed(date(2026, 10, 1));
    let cached = install.feed(date(2026, 10, 1)).cached(&kept.0);
    for (from, to) in [(roll - 86_400, None), (roll - 600, Some(roll + 600)), (roll + 60, Some(roll + 7_200))] {
        let mut a = plain.minutes("ES", from, to).unwrap();
        let mut b = cached.minutes("ES", from, to).unwrap();
        (a.folded, b.folded) = (false, false);
        assert_eq!(a, b, "{from} {to:?}");
    }
}

fn decoded(days: &[Vec<u8>]) -> Vec<omacharts_ticks::ladders::Day> {
    days.iter().map(|bytes| decode_day(bytes, 0.25).unwrap()).collect()
}

/// Ladders kept a day at a time: read back, the last day folded again with
/// what the file gained, folded whole when the file is another.
#[test]
fn kept_ladders_are_carried_forward_and_folded_again_as_the_file_changes() {
    let install = Install::new("kept-ladders");
    let kept = Kept::new("ladders");
    let cache = cache::Cache::new(kept.0.clone());
    // Two stored days and a bit: they cut at 22:00 UTC.
    let start = utc(2026, 10, 5, 20);
    install.scid("ESZ26_FUT_CME", &trades(start, start + 2 * 86_400, 97, 6_050.0));
    let path = install.path("ESZ26_FUT_CME");
    let (first, last) = (ladders::StoredDays.of_ts(start), ladders::StoredDays.of_ts(start + 3 * 86_400));
    let whole = || {
        let scid = sierra::Scid::open(&path).unwrap();
        decoded(&ladders::folded_days(scid.records(), 0.01, 0.25, start - 86_400, start + 4 * 86_400))
    };
    let read = |cache: &cache::Cache| decoded(&cache.ladder_days("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01, 0.25, first, last).unwrap());

    assert_eq!(read(&cache).len(), 3);
    assert_eq!(read(&cache), whole());
    assert_eq!(read(&cache), whole(), "read back");

    install.append("ESZ26_FUT_CME", &trades(start + 2 * 86_400 - 30, start + 2 * 86_400 + 600, 7, 6_060.0));
    assert_eq!(read(&cache), whole(), "the last day folded again with what came after it");

    install.scid("ESZ26_FUT_CME", &trades(start + 3_600, start + 86_400, 53, 6_070.0));
    assert_eq!(read(&cache), whole(), "another file, folded whole");

    let some = cache.ladder_days("ESZ26_FUT_CME", &sierra::Scid::open(&path).unwrap(), 0.01, 0.25, first + 1, first + 1).unwrap();
    assert_eq!(decoded(&some).iter().map(|day| day.day).collect::<Vec<_>>(), [first + 1], "only the days asked for");
}

#[test]
fn a_parts_ladders_are_its_trades_minutes_a_day_at_a_time() {
    let install = Install::new("part-ladders");
    let kept = Kept::new("part-ladders");
    let start = utc(2026, 10, 5, 14);
    install.scid("ESZ26_FUT_CME", &trades(start, start + 86_400, 31, 6_050.0));
    for feed in [install.feed(date(2026, 10, 6)), install.feed(date(2026, 10, 6)).cached(&kept.0)] {
        let series = feed.minutes("ES", start, None).unwrap();
        let days = decoded(&feed.ladder_days(&series.parts[0], 0.25, start, start + 86_400).unwrap());
        let minutes: Vec<i64> = days.iter().flat_map(|day| day.minutes.iter().map(|minute| minute.ts)).collect();
        assert_eq!(minutes, series.bars.time, "a ladder for every bar");
        let volume: u64 = days.iter().flat_map(|day| day.minutes.iter()).map(|minute| minute.ladder.total()).sum();
        assert_eq!(volume as f64, series.bars.volume.iter().sum::<f64>());
    }
}

trait OfTs {
    fn of_ts(&self, ts: i64) -> i64;
}

impl OfTs for ladders::StoredDays {
    fn of_ts(&self, ts: i64) -> i64 {
        omacharts_ticks::ladders::TradingDays::of(self, ts)
    }
}

/// `stem.dly`: a day's bar for every weekday from `from` to `to`.
fn dly(install: &Install, stem: &str, from: NaiveDate, to: NaiveDate, close: f64) {
    let mut text = String::from("Date, Open, High, Low, Close, Volume, OpenInterest\n");
    let mut day = from;
    while day <= to {
        use chrono::Datelike;
        if day.weekday().number_from_monday() <= 5 {
            text.push_str(&format!("{}, {close}, {close}, {close}, {close}, 100, 0\n", day.format("%Y/%m/%d")));
        }
        day = day.succ_opt().unwrap();
    }
    std::fs::write(install.data().join(format!("{stem}.dly")), text).unwrap();
}

/// A stitch of daily bars reaches back past 2000, where a contract's
/// two-digit year would be read as this century's.
#[test]
fn daily_bars_are_stitched_back_past_two_thousand() {
    let install = Install::new("daily");
    // December 1999 rolled on 9 December 1999, to March 2000.
    dly(&install, "ESZ99_FUT_CME", date(1999, 9, 1), date(1999, 12, 17), 1_400.0);
    dly(&install, "ESH00_FUT_CME", date(1999, 9, 1), date(2000, 3, 17), 1_450.0);
    install.scid("ESH00_FUT_CME", &trades(utc(2000, 3, 1, 15), utc(2000, 3, 1, 16), 60, 1_450.0));
    let feed = install.feed(date(2000, 2, 1));
    let series = feed.daily("ES", 0, None).unwrap();
    let contracts: Vec<&str> = series.parts.iter().map(|part| part.contract.as_str()).collect();
    assert_eq!(contracts, ["ESZ99", "ESH00"]);
    assert_eq!(series.bars.time[0], utc(1999, 9, 9, 0), "from September's roll, December's");
    assert_eq!(series.parts[1].from, utc(1999, 12, 9, 0), "a daily seam is on the roll's date");
    assert!(series.bars.close[..series.parts[1].first].iter().all(|close| *close == 1_400.0));
}
