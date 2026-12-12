//! Sierra Chart's data folder as a library: the feed without the app.
//!
//! The Sierra Chart feed ([`crate::providers::sierra`]) serves charts: a
//! symbol routed to it, a stream that follows the file, bars handed to a
//! chart a span at a time. Another program reading the same folder wants
//! the same answers asked another way — a symbol and a span, the bars back
//! at once, in columns — and wants them to be *the same answers*: the same
//! file for each contract, the same front month, the same rolls, the same
//! fold of the trades. This module is that, compiled without the `feeds`
//! feature so it costs no network stack, and the feed reads its folder
//! through it, so there is one way from a symbol to a file.
//!
//! - [`Folder`] is the listing of a data folder and the rules that pick a
//!   file: of two of one contract, the one written now; a root's front
//!   month by [`crate::contracts`], or the soonest unexpired month Sierra
//!   Chart has trades of when the rule's has no file yet.
//! - [`Feed`] answers with it: a root's one-minute bars stitched at the
//!   rolls by [`crate::continuous`], as traded; a dated contract's own; daily
//!   bars; any minute or hour resolution; minute ladders under a part; and
//!   for the trades themselves, each part's file and window.
//! - [`cache`] folds a file once and afterwards only what it gained, on disk
//!   in a folder the caller names.
//!
//! Synchronous, range-based and free of global state: a [`Feed`] is a value
//! opened on a folder, and asks nothing of anything but the files.

pub mod cache;
pub mod ladders;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use chrono::NaiveDate;

use crate::bars::{Bar, Timeframe, Unit};
use crate::contracts::{self, Month};
use crate::continuous;
use crate::provider::ProviderError;
use crate::specs::root_of;

/// The files a symbol is read from: one contract's, the one written now.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// Its stem, `ESZ26_FUT_CME` or `ESZ6.CME`.
    pub stem: String,
    /// Its intraday file, every trade; `None` for a contract of daily bars
    /// alone.
    pub scid: Option<PathBuf>,
    /// How many trades that file holds, as its size says.
    pub records: u64,
    /// The file's prices times this are real prices.
    pub multiplier: f64,
    /// The stem whose daily bars stand for it: its own, or, when it has
    /// none, another file's of the same contract that has them.
    pub daily_stem: String,
    pub dly: Option<PathBuf>,
    pub daily_multiplier: f64,
}

/// How live a file is, for choosing between two of one contract: one with
/// trades over one without, and of two without, one with daily bars beside
/// it; then the one written last, then the one with more trades, then one
/// with daily bars beside it.
fn liveness(entry: &sierra::Entry) -> (bool, bool, Option<std::time::SystemTime>, u64, bool) {
    let records = entry.intraday.as_ref().map_or(0, |intraday| intraday.records);
    let modified = entry.intraday.as_ref().and_then(|intraday| intraday.modified);
    let daily = records == 0 && entry.daily.is_some();
    (records > 0, daily, modified, records, entry.daily.is_some())
}

/// A data folder as it was read: the install it belongs to, when there is
/// one, and what it holds.
pub struct Folder {
    /// The install whose symbol settings price its files. `None` for a
    /// folder of files with no install round it, whose prices are taken as
    /// stored, as Sierra Chart takes a symbol it has no settings for.
    pub install: Option<sierra::Install>,
    pub listing: sierra::Listing,
    pub(crate) listed_at: Instant,
    /// What each symbol asked of this listing was resolved to, so it is
    /// worked out once a listing, not once a request.
    pub(crate) resolved: Mutex<HashMap<String, Option<Resolved>>>,
    /// The day a root's front month is reckoned on: today in Chicago,
    /// unless a caller fixed it.
    today: Option<NaiveDate>,
}

impl Folder {
    pub fn new(install: sierra::Install, listing: sierra::Listing) -> Folder {
        Folder { install: Some(install), listing, listed_at: Instant::now(), resolved: Mutex::new(HashMap::new()), today: None }
    }

    /// The folder at `path`: a Sierra Chart install, the data folder of one
    /// (the install above it, or whichever of the usual places names it),
    /// or a folder of files that belongs to none.
    pub fn open(path: &Path) -> Result<Folder, sierra::Problem> {
        if let Ok(install) = sierra::Install::open(path) {
            let listing = install.listing();
            return Ok(Folder::new(install, listing));
        }
        if !path.is_dir() {
            return Err(sierra::Problem::NoFolder);
        }
        let listing = sierra::Listing::read(path);
        let install = install_of(path);
        Ok(Folder { install, listing, listed_at: Instant::now(), resolved: Mutex::new(HashMap::new()), today: None })
    }

    /// The same folder with its front months reckoned on `today`.
    pub fn on(mut self, today: NaiveDate) -> Folder {
        self.today = Some(today);
        self.resolved.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self
    }

    /// When it was listed.
    pub fn listed_at(&self) -> Instant {
        self.listed_at
    }

    fn today(&self) -> NaiveDate {
        self.today.unwrap_or_else(contracts::today)
    }

    /// The files `symbol` is read from — a dated contract's own, or a
    /// root's front month — by the rules of [`Folder::contract`]. The one
    /// way from a symbol to a file: bars, ladders, trades and streams all
    /// ask it, so two readers of one contract never read two files. Kept
    /// with the listing.
    pub fn resolve(&self, symbol: &str) -> Option<Resolved> {
        if let Some(known) = self.resolved.lock().unwrap_or_else(|e| e.into_inner()).get(symbol) {
            return known.clone();
        }
        let found = stem_for(self, symbol).map(|stem| self.resolved_stem(stem));
        self.resolved.lock().unwrap_or_else(|e| e.into_inner()).insert(symbol.to_string(), found.clone());
        found
    }

    /// [`Folder::resolve`] for `root`'s contract of `month`, named by its
    /// month rather than a symbol: a symbol's two-digit year is this
    /// century's, and a stitch reaches back past it.
    pub fn resolve_month(&self, root: &str, month: Month) -> Option<Resolved> {
        let key = format!("{root}\u{0}{}{}", month.code(), month.year);
        if let Some(known) = self.resolved.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return known.clone();
        }
        let found = self.contract(root, month.code(), month.year).map(|entry| self.resolved_stem(entry.symbol.stem.clone()));
        self.resolved.lock().unwrap_or_else(|e| e.into_inner()).insert(key, found.clone());
        found
    }

    fn resolved_stem(&self, stem: String) -> Resolved {
        let entry = self.listing.get(&stem);
        let daily_stem = self.daily_stem(&stem);
        Resolved {
            scid: entry.and_then(|entry| entry.intraday.as_ref()).map(|intraday| intraday.path.clone()),
            records: self.records(&stem),
            multiplier: multiplier(self, &stem),
            dly: self.listing.get(&daily_stem).and_then(|entry| entry.daily.clone()),
            daily_multiplier: multiplier(self, &daily_stem),
            daily_stem,
            stem,
        }
    }

    /// The file of `root`'s contract of `month` in `year`. Two services may
    /// each have written one, Sierra Chart's own `ESZ26_FUT_CME` and
    /// Rithmic's `ESZ6.CME`, and only one is written now: it is the one
    /// whose trades were written last, the one with more of them when both
    /// were written at once. A file of no trades, the header Sierra Chart
    /// writes for a contract before its first trade, loses to any that has
    /// them, and to one of daily bars; alone, it is the contract's file,
    /// which fills as the contract trades. Never two at once: they are the
    /// same trades from two sources, and would count each twice.
    fn contract(&self, root: &str, month: char, year: i32) -> Option<&sierra::Entry> {
        let wanted = sierra::Contract { year, month };
        self.listing
            .of_root(root)
            .iter()
            .filter(|entry| entry.symbol.contract == Some(wanted))
            .max_by_key(|entry| liveness(entry))
    }

    /// The stem whose daily bars stand for `stem`'s: its own, or, when it
    /// has none, another file's of the same contract that has them.
    fn daily_stem(&self, stem: &str) -> String {
        let Some(entry) = self.listing.get(stem) else { return stem.to_string() };
        if entry.daily.is_some() {
            return stem.to_string();
        }
        let Some(contract) = entry.symbol.contract else { return stem.to_string() };
        self.listing
            .of_root(&entry.symbol.root)
            .iter()
            .filter(|other| other.symbol.contract == Some(contract) && other.daily.is_some())
            .max_by_key(|other| liveness(other))
            .map_or_else(|| stem.to_string(), |other| other.symbol.stem.clone())
    }

    /// How the intraday file written last is spelled: the service Sierra
    /// Chart is on now, most likely.
    pub fn style(&self) -> Option<sierra::Style> {
        self.listing
            .entries()
            .iter()
            .filter(|entry| entry.symbol.contract.is_some() && entry.has_intraday_records())
            .max_by_key(|entry| liveness(entry))
            .map(|entry| entry.symbol.style)
    }

    /// How many trades the intraday file `stem` holds, as its size says.
    fn records(&self, stem: &str) -> u64 {
        self.listing.get(stem).and_then(|entry| entry.intraday.as_ref()).map_or(0, |intraday| intraday.records)
    }

    /// The contract of `root` whose intraday file was written last.
    fn newest_with_trades(&self, root: &str) -> Option<&sierra::Entry> {
        self.listing
            .contracts_of(root)
            .filter(|entry| entry.has_intraday_records())
            .max_by_key(|entry| liveness(entry))
    }

    /// Is there anything of `root` to chart: trades, or daily bars?
    pub fn has_root(&self, root: &str) -> bool {
        self.listing.of_root(root).iter().any(|entry| entry.has_intraday_records() || entry.daily.is_some())
    }

    /// The file's prices times this are real prices: Sierra Chart keeps them
    /// as its service sends them, ES at a hundred times the price.
    pub fn multiplier(&self, stem: &str) -> f64 {
        multiplier(self, stem)
    }
}

/// The Sierra Chart install whose data folder `data` is: the one in the
/// folder above it, or whichever install of the usual places names it in
/// its `DataFilesFolder.txt`. Failing both, the one above, whatever it calls
/// its data folder, as a folder of files beside an install was always read.
fn install_of(data: &Path) -> Option<sierra::Install> {
    let same = |a: &Path, b: &Path| a == b || a.canonicalize().ok().is_some_and(|a| b.canonicalize().ok() == Some(a));
    let above = data.parent().and_then(|root| sierra::Install::open(root).ok());
    if above.as_ref().is_some_and(|install| same(&install.data, data)) {
        return above;
    }
    sierra::candidates()
        .iter()
        .filter_map(|root| sierra::Install::open(root).ok())
        .find(|install| same(&install.data, data))
        .or(above)
}

fn multiplier(folder: &Folder, stem: &str) -> f64 {
    folder.install.as_ref().and_then(|install| install.scale(stem)).map_or(1.0, |scale| scale.multiplier)
}

/// A contract as the app names it, `ESZ6` or `ESZ26`, as Sierra Chart's
/// file stem says it: `ESZ26_FUT_CME` or `ESZ6.CME`, whichever is being
/// written, if the folder has one.
pub fn stem_of_contract(folder: &Folder, symbol: &str) -> Option<String> {
    let (root, month) = contracts::parse(symbol, folder.today())?;
    folder.contract(&root, month.code(), month.year).map(|entry| entry.symbol.stem.clone())
}

/// The contract a root charts as: the rule's front month when Sierra Chart
/// has its trades, else the soonest contract it has trades of that has not
/// expired, else the one it has the most recent trades of.
pub fn front_stem(folder: &Folder, root: &str) -> Option<String> {
    let today = folder.today();
    let populated = |stem: &str| folder.records(stem) > 0;
    if let Some(front) = contracts::front(root, today)
        && let Some(stem) = stem_of_contract(folder, &front.symbol)
        && populated(&stem)
    {
        return Some(stem);
    }
    for listed in contracts::listing(root, today) {
        if let Some(stem) = stem_of_contract(folder, &listed.symbol).filter(|stem| populated(stem)) {
            return Some(stem);
        }
    }
    folder.newest_with_trades(root).map(|entry| entry.symbol.stem.clone())
}

/// The file stem `symbol` is charted from: a dated contract's own, or a
/// root's front month. Asked only by [`Folder::resolve`], which keeps it.
pub fn stem_for(folder: &Folder, symbol: &str) -> Option<String> {
    match root_of(symbol) == symbol {
        true => front_stem(folder, symbol),
        false => stem_of_contract(folder, symbol),
    }
}

/// A contract of Sierra Chart's, `ESZ26_FUT_CME` or `ESZ6.CME`, as the
/// exchange spells it, `ESZ6`; a name that is not a dated future as it is.
pub fn exchange_contract(sierra: &str) -> String {
    let Some(file) = sierra::symbols::parse(sierra) else { return sierra.to_string() };
    match file.contract.and_then(|contract| Month::of(contract.month, contract.year)) {
        Some(month) => contracts::symbol(&file.root, month),
        None => sierra.to_string(),
    }
}

/// Bars in columns: what a program that walks a series bar by bar wants,
/// and what crosses a pipe without being taken apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Columns {
    /// Each bar's start, unix seconds.
    pub time: Vec<i64>,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<f64>,
}

impl Columns {
    pub fn with_capacity(capacity: usize) -> Columns {
        Columns {
            time: Vec::with_capacity(capacity),
            open: Vec::with_capacity(capacity),
            high: Vec::with_capacity(capacity),
            low: Vec::with_capacity(capacity),
            close: Vec::with_capacity(capacity),
            volume: Vec::with_capacity(capacity),
        }
    }

    pub fn len(&self) -> usize {
        self.time.len()
    }

    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }

    pub fn push(&mut self, bar: &Bar) {
        self.time.push(bar.ts);
        self.open.push(bar.open);
        self.high.push(bar.high);
        self.low.push(bar.low);
        self.close.push(bar.close);
        self.volume.push(bar.volume);
    }

    pub fn extend(&mut self, bars: &[Bar]) {
        self.time.extend(bars.iter().map(|bar| bar.ts));
        self.open.extend(bars.iter().map(|bar| bar.open));
        self.high.extend(bars.iter().map(|bar| bar.high));
        self.low.extend(bars.iter().map(|bar| bar.low));
        self.close.extend(bars.iter().map(|bar| bar.close));
        self.volume.extend(bars.iter().map(|bar| bar.volume));
    }

    /// The bar at `at`.
    pub fn bar(&self, at: usize) -> Bar {
        Bar { ts: self.time[at], open: self.open[at], high: self.high[at], low: self.low[at], close: self.close[at], volume: self.volume[at] }
    }
}

/// One contract's stretch of a series.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The contract, as a per-contract feed is asked for it: `ESZ26`.
    pub contract: String,
    /// Its file's stem, `ESZ26_FUT_CME` or `ESZ6.CME`.
    pub stem: String,
    /// Its first bar in the series.
    pub first: usize,
    /// The first second it owns: where it took over from the month before,
    /// or where the span asked for starts.
    pub from: i64,
    /// The first second it no longer owns: where the next month takes
    /// over, or where the span asked for ends. `None` runs on.
    pub to: Option<i64>,
    /// Its intraday file, every trade, for whoever reads the trades
    /// themselves; `None` for a series of daily bars alone.
    pub path: Option<PathBuf>,
    /// The file's prices times this are real prices.
    pub multiplier: f64,
}

/// Bars over a span, and the contracts they came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Series {
    pub bars: Columns,
    /// Each contract's stretch, oldest first, the first at index 0. Only
    /// contracts that gave bars.
    pub parts: Vec<Part>,
    /// Was anything folded from the trades for it, rather than read from
    /// the cache?
    pub folded: bool,
}

impl Series {
    /// The contract the series ends on: what its last price is a price of.
    pub fn contract(&self) -> Option<&str> {
        self.parts.last().map(|part| part.contract.as_str())
    }
}

/// Sierra Chart's data folder, answering a symbol and a span: see the
/// module docs.
pub struct Feed {
    folder: Folder,
    cache: Option<cache::Cache>,
}

/// What a month gave a stitch: its bars, and whether any were folded now.
type Given = Result<Option<Vec<Bar>>, ProviderError>;

fn read_failed(error: std::io::Error) -> ProviderError {
    ProviderError::Malformed(format!("Sierra Chart's file could not be read: {error}"))
}

impl Feed {
    /// The folder at `path`, as [`Folder::open`] reads it, with no cache:
    /// each span folded from the trades as it is asked for.
    pub fn open(path: &Path) -> Result<Feed, sierra::Problem> {
        Ok(Feed { folder: Folder::open(path)?, cache: None })
    }

    /// The same, keeping what it folds in `dir`: see [`cache`].
    pub fn cached(mut self, dir: impl Into<PathBuf>) -> Feed {
        self.cache = Some(cache::Cache::new(dir.into()));
        self
    }

    /// The same, with its front months reckoned on `today`.
    pub fn on(mut self, today: NaiveDate) -> Feed {
        self.folder = self.folder.on(today);
        self
    }

    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    /// Every root with a dated contract of trades in the folder, in order.
    pub fn roots(&self) -> Vec<String> {
        let listing = &self.folder.listing;
        listing
            .roots()
            .filter(|root| listing.contracts_of(root).any(|entry| entry.has_intraday_records()))
            .map(str::to_string)
            .collect()
    }

    /// The dated contracts of `root` the folder has trades of, oldest
    /// first, each once, as a per-contract feed is asked for them: `ESZ26`.
    pub fn contracts(&self, root: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for entry in self.folder.listing.contracts_of(root).filter(|entry| entry.has_intraday_records()) {
            let Some(contract) = entry.symbol.contract else { continue };
            let Some(month) = Month::of(contract.month, contract.year) else { continue };
            let named = continuous::contract(root, month);
            if found.last() != Some(&named) {
                found.push(named);
            }
        }
        found
    }

    /// The contract a chart of `root` is drawn up to: the front month by
    /// the rule, or the soonest unexpired one the folder has trades of when
    /// the rule's has none yet. `ESZ26`.
    pub fn front(&self, root: &str) -> Option<String> {
        self.front_month(root).map(|month| continuous::contract(root, month))
    }

    fn front_month(&self, root: &str) -> Option<Month> {
        let resolved = self.folder.resolve(root)?;
        let file = sierra::symbols::parse(&resolved.stem)?;
        let contract = file.contract?;
        (file.root == root).then_some(())?;
        Month::of(contract.month, contract.year)
    }

    /// `symbol`'s one-minute bars from `from` and before `to`, unix seconds:
    /// a dated contract's own (`ESZ26`, or `ESZ6`), or a root's stitched
    /// from each month over the span it was the front month, as traded.
    pub fn minutes(&self, symbol: &str, from: i64, to: Option<i64>) -> Result<Series, ProviderError> {
        self.series(symbol, Timeframe::minutes(1), from, to)
    }

    /// `symbol`'s daily bars, Sierra Chart's own, each stamped at midnight
    /// UTC of its date; a root's stitched at the same rolls.
    pub fn daily(&self, symbol: &str, from: i64, to: Option<i64>) -> Result<Series, ProviderError> {
        self.series(symbol, Timeframe::days(1), from, to)
    }

    /// `symbol` at `timeframe`: a number of minutes or hours, each bucket
    /// starting on a multiple of it since the epoch, from the one-minute
    /// bars; one day, Sierra Chart's daily bars.
    pub fn bars(&self, symbol: &str, timeframe: Timeframe, from: i64, to: Option<i64>) -> Result<Series, ProviderError> {
        match timeframe.unit {
            Unit::Day if timeframe.count == 1 => self.daily(symbol, from, to),
            Unit::Minute | Unit::Hour => {
                let step = timeframe.seconds();
                let minutes = self.minutes(symbol, from.div_euclid(step) * step, to)?;
                Ok(resampled(minutes, step))
            }
            _ => Err(ProviderError::Unsupported(format!("{} is not served from Sierra Chart's files", timeframe.label()))),
        }
    }

    fn series(&self, symbol: &str, timeframe: Timeframe, from: i64, to: Option<i64>) -> Result<Series, ProviderError> {
        let folded = std::cell::Cell::new(false);
        let read = |resolved: Option<Resolved>, since: i64, until: Option<i64>| -> Given {
            let Some(resolved) = resolved else { return Ok(None) };
            let (bars, fresh) = match timeframe.unit {
                Unit::Day => (self.daily_of(&resolved)?, false),
                _ => match self.minutes_of(&resolved, since, until)? {
                    Some(read) => read,
                    None => return Ok(None),
                },
            };
            folded.set(folded.get() || fresh);
            let a = bars.partition_point(|bar| bar.ts < since);
            let b = until.map_or(bars.len(), |until| bars.partition_point(|bar| bar.ts < until)).max(a);
            Ok(Some(bars[a..b].to_vec()))
        };
        let mut series = Series::default();
        let mut push = |contract: String, resolved: Option<Resolved>, from: i64, to: Option<i64>, bars: &[Bar]| {
            if bars.is_empty() {
                return;
            }
            let (stem, path, multiplier) = match resolved {
                Some(resolved) if timeframe.unit == Unit::Day => (resolved.daily_stem, None, resolved.daily_multiplier),
                Some(resolved) => (resolved.stem, resolved.scid, resolved.multiplier),
                None => (String::new(), None, 1.0),
            };
            series.parts.push(Part { contract, stem, first: series.bars.len(), from, to, path, multiplier });
            series.bars.extend(bars);
        };
        if root_of(symbol) != symbol {
            let resolved = self.folder.resolve(symbol);
            let bars = read(resolved.clone(), from, to)?.ok_or(ProviderError::NotFound)?;
            let contract = resolved.as_ref().map_or_else(|| symbol.to_string(), |resolved| named(&resolved.stem, symbol));
            push(contract, resolved, from, to, &bars);
        } else {
            let root = symbol;
            let front = self.front_month(root).ok_or(ProviderError::NotFound)?;
            let fetch = |month: Month, since: i64, until: Option<i64>| read(self.folder.resolve_month(root, month), since, until);
            for piece in continuous::as_traded(root, front, timeframe, from, to, &fetch)? {
                let contract = continuous::contract(root, piece.month);
                let resolved = self.folder.resolve_month(root, piece.month);
                push(contract, resolved, piece.from.max(from), piece.to, &piece.bars);
            }
        }
        series.folded = folded.get();
        Ok(series)
    }

    /// A contract's one-minute bars over a span, and whether any were
    /// folded now: from the cache when there is one, which folds the whole
    /// file once, else folded from the span's own trades.
    fn minutes_of(&self, resolved: &Resolved, since: i64, until: Option<i64>) -> Result<Option<(Vec<Bar>, bool)>, ProviderError> {
        let Some(path) = &resolved.scid else { return Ok(None) };
        let scid = sierra::Scid::open(path).map_err(read_failed)?;
        if let Some(cache) = &self.cache {
            let minutes = cache.minutes(&resolved.stem, &scid, resolved.multiplier).map_err(read_failed)?;
            return Ok(Some((minutes.between(since, until), minutes.folded())));
        }
        let from = since.div_euclid(60) * 60;
        let records = match until {
            Some(until) => scid.between(from, until.div_euclid(60) * 60 + if until.rem_euclid(60) == 0 { 0 } else { 60 }),
            None => scid.from(from),
        };
        Ok(Some((cache::fold_minutes(records, resolved.multiplier), true)))
    }

    /// A contract's daily bars, Sierra Chart's own, at midnight UTC of
    /// their date. A negative or zero settlement is a price; only a close
    /// that is not a number is left out.
    fn daily_of(&self, resolved: &Resolved) -> Result<Vec<Bar>, ProviderError> {
        let Some(path) = &resolved.dly else { return Ok(Vec::new()) };
        let days = sierra::dly::read(path).map_err(read_failed)?;
        let multiplier = resolved.daily_multiplier;
        Ok(days
            .iter()
            .map(|day| Bar {
                ts: sierra::unix_seconds_from_civil(day.year, day.month, day.day),
                open: day.open * multiplier,
                high: day.high * multiplier,
                low: day.low * multiplier,
                close: day.close * multiplier,
                volume: day.volume as f64,
            })
            .filter(|bar| bar.close.is_finite())
            .collect())
    }

    /// The minute ladders of `part`'s file — volume at each price, on each
    /// side, from its trades — for the trading days that hold `from..to`,
    /// each day encoded by [`omacharts_ticks::ladders::encode_day`], days
    /// cut at [`ladders::DAY_CUT`]. From the cache when there is one, which
    /// folds the file once and afterwards its newest day and what it
    /// gained; else folded from the span's own trades.
    pub fn ladder_days(&self, part: &Part, tick_size: f64, from: i64, to: i64) -> Result<Vec<Vec<u8>>, ProviderError> {
        let path = part.path.as_ref().ok_or(ProviderError::NotFound)?;
        let scid = sierra::Scid::open(path).map_err(read_failed)?;
        let days = ladders::StoredDays;
        let (first, last) = (omacharts_ticks::ladders::TradingDays::of(&days, from), omacharts_ticks::ladders::TradingDays::of(&days, to - 1));
        if let Some(cache) = &self.cache
            && let Ok(kept) = cache.ladder_days(&part.stem, &scid, part.multiplier, tick_size, first, last)
        {
            return Ok(kept);
        }
        Ok(ladders::folded_days(scid.records(), part.multiplier, tick_size, from, to))
    }
}

/// A contract named as `asked` is, by its file: `ESZ26` for `ESZ26_FUT_CME`
/// whether it was asked for as `ESZ6` or `ESZ26`.
fn named(stem: &str, asked: &str) -> String {
    let file = sierra::symbols::parse(stem);
    match file.and_then(|file| Some((file.contract?, file.root))) {
        Some((contract, root)) => Month::of(contract.month, contract.year).map_or_else(|| asked.to_string(), |month| continuous::contract(&root, month)),
        None => asked.to_string(),
    }
}

/// One-minute bars into buckets of `step` seconds, each starting on a
/// multiple of it since the epoch, with each part's first index moved to
/// the bucket it starts in. A bucket is the contract's its first minute
/// is; a roll cuts at a trading day's open, which is on the hour.
fn resampled(minutes: Series, step: i64) -> Series {
    if step <= 60 {
        return minutes;
    }
    let source = &minutes.bars;
    let mut out = Columns::with_capacity(source.len() / (step / 60) as usize + 1);
    let mut parts = minutes.parts.clone();
    let mut next_part = 0;
    for at in 0..source.len() {
        let bucket = source.time[at].div_euclid(step) * step;
        while next_part < parts.len() && parts[next_part].first == at {
            parts[next_part].first = match out.time.last() {
                Some(last) if *last == bucket => out.len() - 1,
                _ => out.len(),
            };
            next_part += 1;
        }
        match out.time.last() {
            Some(last) if *last == bucket => {
                let i = out.len() - 1;
                out.high[i] = out.high[i].max(source.high[at]);
                out.low[i] = out.low[i].min(source.low[at]);
                out.close[i] = source.close[at];
                out.volume[i] += source.volume[at];
            }
            _ => out.push(&Bar { ts: bucket, ..source.bar(at) }),
        }
    }
    parts.dedup_by(|later, earlier| later.first == earlier.first && {
        *earlier = later.clone();
        true
    });
    Series { bars: out, parts, folded: minutes.folded }
}

#[cfg(test)]
mod tests;
