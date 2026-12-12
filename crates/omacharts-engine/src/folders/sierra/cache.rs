//! What a contract file folds to, kept on disk: its one-minute bars, and
//! its minute ladders a day at a time.
//!
//! Sierra Chart appends to the file it records all day, and folding a
//! quarter's trades takes half a second, so a file is folded once and
//! afterwards only what it gained. Whether it only gained is asked of the
//! file itself, never of its modification time: **is the record the fold
//! stopped at still at that index, with that timestamp?** Then everything
//! before it is as it was, and the fold goes on from there. The last bar
//! kept was the minute still trading when it was kept, so it is folded
//! again with what came after it; ladders fold their last day again. A
//! file that fails the question — fewer records, or another record where
//! the last one was, as when Sierra Chart downloads a contract again — is
//! folded again from the start.
//!
//! One file per contract file and multiplier for the minutes, and one per
//! contract file, multiplier and tick size for the ladders, in the folder
//! the caller names. Each is written whole to a file of its own and renamed
//! over the old one, so a reader never sees half of one: it has the old
//! file or the new.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use omacharts_ticks::ladders::encode_day;

use crate::bars::Bar;

use super::ladders::{self, day_start};

const MINUTES_MAGIC: &[u8; 8] = b"OMCMIN01";
const LADDERS_MAGIC: &[u8; 8] = b"OMCLAD01";

/// Magic, records folded, the last of them's Sierra Chart time, how many
/// entries follow.
const HEADER: usize = 8 + 8 + 8 + 8;
const BAR: usize = 48;
/// A day of ladders' entry in the index: its day, where its bytes start,
/// how many there are.
const INDEX_ENTRY: usize = 24;

/// A folder of kept folds.
#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
}

/// One-minute bars kept: read from the file mapped, or just folded.
pub struct Minutes {
    held: Held,
    folded: bool,
}

enum Held {
    Mapped(memmap2::Mmap),
    Folded(Vec<Bar>),
}

impl Minutes {
    /// Were any folded now, rather than all read back?
    pub fn folded(&self) -> bool {
        self.folded
    }

    pub fn len(&self) -> usize {
        match &self.held {
            Held::Mapped(map) => (map.len() - HEADER) / BAR,
            Held::Folded(bars) => bars.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn ts(&self, at: usize) -> i64 {
        match &self.held {
            Held::Mapped(map) => i64::from_le_bytes(map[HEADER + at * BAR..][..8].try_into().expect("eight bytes")),
            Held::Folded(bars) => bars[at].ts,
        }
    }

    fn bar(&self, at: usize) -> Bar {
        match &self.held {
            Held::Mapped(map) => bar_from(&map[HEADER + at * BAR..][..BAR]),
            Held::Folded(bars) => bars[at],
        }
    }

    /// The bars from `since` and before `until`.
    pub fn between(&self, since: i64, until: Option<i64>) -> Vec<Bar> {
        let first = partition(self.len(), |at| self.ts(at) < since);
        let end = until.map_or(self.len(), |until| partition(self.len(), |at| self.ts(at) < until)).max(first);
        match &self.held {
            Held::Folded(bars) => bars[first..end].to_vec(),
            Held::Mapped(_) => (first..end).map(|at| self.bar(at)).collect(),
        }
    }

    /// Every bar.
    pub fn all(&self) -> Vec<Bar> {
        self.between(i64::MIN, None)
    }
}

fn partition(len: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, len);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match before(mid) {
            true => lo = mid + 1,
            false => hi = mid,
        }
    }
    lo
}

fn bar_from(bytes: &[u8]) -> Bar {
    let f = |at: usize| f64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"));
    Bar { ts: i64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")), open: f(8), high: f(16), low: f(24), close: f(32), volume: f(40) }
}

fn put_bar(out: &mut Vec<u8>, bar: &Bar) {
    out.extend_from_slice(&bar.ts.to_le_bytes());
    for value in [bar.open, bar.high, bar.low, bar.close, bar.volume] {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

/// A kept file's header: how many records it was folded from, the last
/// one's time, and how many entries it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stopped {
    records: usize,
    last: i64,
    entries: usize,
}

fn header_of(bytes: &[u8], magic: &[u8; 8]) -> Option<Stopped> {
    (bytes.len() >= HEADER && &bytes[..8] == magic).then_some(())?;
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"));
    Some(Stopped { records: word(8) as usize, last: word(16) as i64, entries: word(24) as usize })
}

fn put_header(out: &mut Vec<u8>, magic: &[u8; 8], stopped: Stopped) {
    out.extend_from_slice(magic);
    out.extend_from_slice(&(stopped.records as u64).to_le_bytes());
    out.extend_from_slice(&stopped.last.to_le_bytes());
    out.extend_from_slice(&(stopped.entries as u64).to_le_bytes());
}

/// Where the fold of `records` stopped.
fn stopped_at(records: &[sierra::Record], entries: usize) -> Stopped {
    Stopped { records: records.len(), last: records.last().map_or(0, |record| record.datetime), entries }
}

/// Did the file only gain since the fold that stopped here? The record it
/// stopped at, still at that index with that timestamp.
fn carried(stopped: &Stopped, records: &[sierra::Record]) -> bool {
    stopped.records > 0 && records.len() >= stopped.records && records[stopped.records - 1].datetime == stopped.last
}

/// One-minute bars of `records`, at real prices.
pub fn fold_minutes(records: &[sierra::Record], multiplier: f64) -> Vec<Bar> {
    sierra::fold::bars(records, 60, multiplier)
        .iter()
        .map(|bar| Bar { ts: bar.start, open: bar.open, high: bar.high, low: bar.low, close: bar.close, volume: bar.volume as f64 })
        .collect()
}

fn map(path: &Path) -> io::Result<memmap2::Mmap> {
    let file = File::open(path)?;
    // SAFETY: a kept file is only ever replaced by a rename, never written
    // in place, so the mapping's bytes do not change under it.
    unsafe { memmap2::Mmap::map(&file) }
}

impl Cache {
    pub fn new(dir: PathBuf) -> Cache {
        Cache { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn minutes_path(&self, stem: &str, multiplier: f64) -> PathBuf {
        self.dir.join(format!("{stem}-{:016x}.minutes", multiplier.to_bits()))
    }

    fn ladders_path(&self, stem: &str, multiplier: f64, tick_size: f64) -> PathBuf {
        self.dir.join(format!("{stem}-{:016x}-{:016x}.ladders", multiplier.to_bits(), tick_size.to_bits()))
    }

    /// `scid`'s one-minute bars at `multiplier`, the file `stem`'s: read
    /// back when it gained nothing, carried forward over what it gained,
    /// folded whole when it is not the file they were folded from. Kept
    /// when it can be; a cache that cannot be written is not an error, the
    /// bars are in hand.
    pub fn minutes(&self, stem: &str, scid: &sierra::Scid, multiplier: f64) -> io::Result<Minutes> {
        let records = scid.records();
        let path = self.minutes_path(stem, multiplier);
        let kept = map(&path).ok().and_then(|map| {
            let stopped = header_of(&map, MINUTES_MAGIC)?;
            (map.len() == HEADER + stopped.entries * BAR).then_some(())?;
            carried(&stopped, records).then_some((map, stopped))
        });
        let Some((map, stopped)) = kept else {
            let bars = fold_minutes(records, multiplier);
            let _ = self.write_minutes(&path, stopped_at(records, bars.len()), &[], &bars);
            return Ok(Minutes { held: Held::Folded(bars), folded: true });
        };
        if stopped.records == records.len() {
            return Ok(Minutes { held: Held::Mapped(map), folded: false });
        }
        // The last bar kept was still trading: folded again with the rest.
        let keep = stopped.entries.saturating_sub(1);
        let resume = match stopped.entries {
            0 => i64::MIN,
            _ => i64::from_le_bytes(map[HEADER + keep * BAR..][..8].try_into().expect("eight bytes")),
        };
        let from = records.partition_point(|record| record.unix_seconds() < resume);
        let tail = fold_minutes(&records[from..], multiplier);
        let head = &map[HEADER..HEADER + keep * BAR];
        let mut bars: Vec<Bar> = Vec::with_capacity(keep + tail.len());
        bars.extend(head.chunks_exact(BAR).map(bar_from));
        bars.extend_from_slice(&tail);
        let _ = self.write_minutes(&path, stopped_at(records, keep + tail.len()), head, &tail);
        Ok(Minutes { held: Held::Folded(bars), folded: true })
    }

    fn write_minutes(&self, path: &Path, stopped: Stopped, head: &[u8], tail: &[Bar]) -> io::Result<()> {
        let mut out = Vec::with_capacity(HEADER + head.len() + tail.len() * BAR);
        put_header(&mut out, MINUTES_MAGIC, stopped);
        out.extend_from_slice(head);
        for bar in tail {
            put_bar(&mut out, bar);
        }
        self.replace(path, &out)
    }

    /// Write `bytes` to a file of their own and rename it over `path`.
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(&self.dir)?;
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("kept");
        let temporary = self.dir.join(format!(".{name}.{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let written = (|| {
            let mut file = File::create(&temporary)?;
            file.write_all(bytes)?;
            std::fs::rename(&temporary, path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written
    }

    /// `scid`'s minute ladders at `multiplier` in ticks of `tick_size`, the
    /// file `stem`'s, for the days `first..=last` of
    /// [`super::ladders::StoredDays`], each encoded by
    /// [`omacharts_ticks::ladders::encode_day`]. Kept like the minutes: read
    /// back, carried forward from the last day kept, or folded whole. An
    /// error only when what is kept cannot be read back.
    pub fn ladder_days(&self, stem: &str, scid: &sierra::Scid, multiplier: f64, tick_size: f64, first: i64, last: i64) -> io::Result<Vec<Vec<u8>>> {
        let records = scid.records();
        let path = self.ladders_path(stem, multiplier, tick_size);
        let kept = map(&path).ok().and_then(|map| {
            let stopped = header_of(&map, LADDERS_MAGIC)?;
            (map.len() >= HEADER + stopped.entries * INDEX_ENTRY).then_some(())?;
            carried(&stopped, records).then_some((map, stopped))
        });
        let wanted = |days: Vec<(i64, Vec<u8>)>| days.into_iter().filter(|(day, _)| (first..=last).contains(day)).map(|(_, bytes)| bytes).collect();
        let days: Vec<(i64, Vec<u8>)> = match kept {
            Some((map, stopped)) if stopped.records == records.len() => return read_days(&map, stopped, first, last),
            Some((map, stopped)) => {
                // The last day kept folded again, with what came after it.
                let mut days = read_index(&map, stopped)?;
                let resume = days.last().map_or(i64::MIN, |(day, _)| *day);
                days.pop();
                let start = day_start(resume);
                let from = records.partition_point(|record| record.unix_seconds() < start);
                days.extend(encoded(&records[from..], multiplier, tick_size).into_iter().filter(|(day, _)| *day >= resume));
                days
            }
            None => encoded(records, multiplier, tick_size),
        };
        let mut out = Vec::with_capacity(HEADER + days.len() * INDEX_ENTRY + days.iter().map(|(_, bytes)| bytes.len()).sum::<usize>());
        put_header(&mut out, LADDERS_MAGIC, stopped_at(records, days.len()));
        let mut at = (HEADER + days.len() * INDEX_ENTRY) as u64;
        for (day, bytes) in &days {
            out.extend_from_slice(&day.to_le_bytes());
            out.extend_from_slice(&at.to_le_bytes());
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            at += bytes.len() as u64;
        }
        for (_, bytes) in &days {
            out.extend_from_slice(bytes);
        }
        let _ = self.replace(&path, &out);
        Ok(wanted(days))
    }
}

fn encoded(records: &[sierra::Record], multiplier: f64, tick_size: f64) -> Vec<(i64, Vec<u8>)> {
    ladders::days(records, multiplier, tick_size).iter().map(|day| (day.day, encode_day(day, tick_size))).collect()
}

fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a kept file of ladders is cut short")
}

/// Each day kept, its number and where its bytes are.
fn index(map: &[u8], stopped: Stopped) -> impl Iterator<Item = (i64, usize, usize)> + '_ {
    (0..stopped.entries).map(move |entry| {
        let at = HEADER + entry * INDEX_ENTRY;
        let word = |offset: usize| u64::from_le_bytes(map[at + offset..at + offset + 8].try_into().expect("eight bytes"));
        (word(0) as i64, word(8) as usize, word(16) as usize)
    })
}

fn read_index(map: &[u8], stopped: Stopped) -> io::Result<Vec<(i64, Vec<u8>)>> {
    index(map, stopped)
        .map(|(day, at, len)| map.get(at..at + len).map(|bytes| (day, bytes.to_vec())).ok_or_else(corrupt))
        .collect()
}

fn read_days(map: &[u8], stopped: Stopped, first: i64, last: i64) -> io::Result<Vec<Vec<u8>>> {
    index(map, stopped)
        .filter(|(day, _, _)| (first..=last).contains(day))
        .map(|(_, at, len)| map.get(at..at + len).map(<[u8]>::to_vec).ok_or_else(corrupt))
        .collect()
}
