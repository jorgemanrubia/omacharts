//! The local database: settings, cached bars, and themes the user saved.
//!
//! Two files in `$XDG_DATA_HOME/omacharts/`, opened as one. `omacharts.db`
//! holds everything somebody made — settings, chartbooks, watchlists,
//! drawings, themes — and is the file to copy to take them elsewhere.
//! `market.db` beside it holds what was fetched: bars, quotes and minute
//! ladders (see `store/ladders.rs`), attached
//! as the `market` schema. A query names a table and SQLite finds it in
//! whichever file has it, so nothing below needs to know there are two.
//!
//! Bars are stored columnar: one row per (symbol, timeframe) holding parallel
//! blobs of timestamps and prices. A row per bar would mean tens of thousands
//! of rows per series and a decode per row; this way a chart is one query and
//! one memcpy. Series are small enough — two years of hourly bars is about
//! 12,000 — that rewriting the whole row on a tail fetch costs less than
//! managing chunks would.

use std::path::{Path, PathBuf};

use omacharts_engine::{Bar, Configurations, Drawing, Indicator, Theme, Timeframe};

/// Where the drawing configurations live, as one JSON value.
pub const SETTING_DRAWING_CONFIGURATIONS: &str = "drawing_configurations";

mod ladders;
pub mod prints;
pub(crate) use ladders::forget_day as forget_ladder_day;
pub(crate) use prints::forget_day as forget_print_day;

use crate::migrations;
use rusqlite::{params, Connection, OptionalExtension};

/// The key market data is kept under, for the feed's key `key`.
///
/// A feed of one login's, `rithmic@<id>:ES`, keeps it under its kind,
/// `rithmic:ES`: the exchange's trades are the same whichever login fetched
/// them, so two logins keep one copy, and the data login changed finds
/// everything still there. Everything else a login has of its own — its
/// session, its entitlements, which login serves a chart — goes by the
/// feed's key, and never reaches the store.
pub fn market_key(key: &str) -> std::borrow::Cow<'_, str> {
    let Some((feed, rest)) = key.split_once(':') else { return key.into() };
    match feed.split_once(omacharts_engine::providers::LOGIN_MARK) {
        Some((kind, _)) => format!("{kind}:{rest}").into(),
        None => key.into(),
    }
}

pub struct Store {
    conn: Connection,
    /// The file behind it, when there is one. The background cache sweep
    /// opens its own connection to the same database, and this is how it
    /// knows which one — an in-memory store has nothing to sweep.
    path: Option<PathBuf>,
}

/// Symbols kept outside any section, in the watchlist that has always been
/// there. Every watchlist has a root of its own; this is the one whose row
/// predates there being more than one.
pub const ROOT_SECTION: i64 = 0;

/// What a root section's position is, in a column where every named section's
/// is zero or more. One number, below everything it is ordered against, is
/// what makes "the section that is not a section" a query rather than a rule
/// written down in two places.
const ROOT_POSITION: i64 = -1;

/// The watchlist every install has and nobody can delete.
///
/// A fixed row id rather than a name, because it can be renamed: resolving it
/// by the string "Default" would lose it the moment somebody called it
/// something else.
pub const DEFAULT_WATCHLIST: i64 = 1;

/// A named group of symbols in a watchlist. The root section has an empty
/// name and is drawn without a header.
#[derive(Clone, PartialEq, Debug)]
pub struct Section {
    pub id: i64,
    pub name: String,
    /// Sections fold away like they do in every other watchlist. The root
    /// never collapses — there is no header to click.
    pub collapsed: bool,
    /// The section holding whatever is not in a section. One per watchlist,
    /// so its id is only [`ROOT_SECTION`] in the default one.
    pub root: bool,
    pub entries: Vec<Entry>,
}

/// A watchlist entry, stored canonically so it survives a provider change.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Entry {
    pub symbol: String,
    pub suffix: Option<String>,
}

/// What we already have for one series, so a fetch can ask only for the gap.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Coverage {
    pub first_ts: i64,
    pub last_ts: i64,
    pub count: usize,
    pub fetched_at: i64,
}

/// A symbol's latest two closes as last fetched in a batch, and when.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoredCloses {
    pub last: f64,
    pub previous: f64,
    /// The latest close's session, unix seconds.
    pub at: i64,
    /// The previous close's session.
    pub previous_at: i64,
    pub fetched_at: i64,
}

impl Store {
    pub fn open() -> Result<Store, migrations::Error> {
        // A test build's tests share one default store, and two opening it
        // for the first time at once both set out to migrate it.
        #[cfg(test)]
        static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        #[cfg(test)]
        let _opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let dir = data_dir();
        let _ = std::fs::create_dir_all(&dir);
        Store::open_at(&dir.join("omacharts.db"))
    }

    pub fn open_at(path: &Path) -> Result<Store, migrations::Error> {
        match Store::open_both(path) {
            Ok(store) => Ok(store),
            // The market file is a cache. One that cannot be read, or that a
            // newer Omacharts wrote, is set aside and started again rather
            // than allowed to stand between somebody and their settings. Never
            // when it is the settings file this build cannot read: that
            // refusal stands, and the cache beside it is somebody's too.
            Err(_) if !market_usable(path) && settings_usable(path) => {
                set_aside_market(path);
                Store::open_both(path)
            }
            Err(error) => Err(error),
        }
    }

    fn open_both(path: &Path) -> Result<Store, migrations::Error> {
        let conn = connect(path)?;
        let store = Store { conn, path: Some(path.to_path_buf()) };
        // Where a migration that could lose something leaves a copy first.
        // Beside the database rather than in a temp directory, because the
        // person who needs it has to be able to find it.
        store.migrate(Some(&path.with_extension("db.bak")))?;
        Ok(store)
    }

    /// A database with no file behind it: the tests, and the fallback when
    /// the real one cannot be opened. Nothing to snapshot.
    pub fn memory() -> Result<Store, migrations::Error> {
        let conn = Connection::open_in_memory()?;
        conn.execute("ATTACH ':memory:' AS market", [])?;
        let store = Store { conn, path: None };
        store.migrate(None)?;
        Ok(store)
    }

    /// A store over a connection somebody else opened, with no migration run
    /// and no file recorded.
    ///
    /// For the background cache sweep, which opens its own connection to a
    /// database the window has already brought up to date, and wants the
    /// settings table without reimplementing it.
    pub(crate) fn adopt(conn: Connection) -> Store {
        Store { conn, path: None }
    }

    /// The database's file, for anything that needs a second connection to it.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Write a consistent copy of the settings file — not the market data —
    /// to `to`, which must not exist yet. See [`crate::backup`].
    pub fn snapshot_settings(&self, to: &Path) -> rusqlite::Result<()> {
        self.conn.execute("VACUUM main INTO ?1", params![to.to_string_lossy()])?;
        Ok(())
    }

    /// Replace every row of the settings file with the rows of the settings
    /// file at `from`, which has to be at this build's schema already.
    ///
    /// Row by row in one transaction rather than by swapping files, because
    /// this runs while other connections — the window's, its loader's — have
    /// the file open, and they see the new rows on their next read.
    ///
    /// Every table but `meta`, which is bookkeeping about the cache rather
    /// than anything somebody made. Tables are read out of the schema rather
    /// than named here, so a table added later is restored without anybody
    /// remembering to add it to a list; columns are named, because a column
    /// added by `ALTER` sits in a different position than one created with
    /// its table.
    pub fn replace_settings(&self, from: &Path) -> rusqlite::Result<()> {
        self.conn.execute("ATTACH ?1 AS restore", params![from.to_string_lossy()])?;
        let replaced = self.replace_from_attached();
        let detached = self.conn.execute("DETACH restore", []);
        replaced.and(detached.map(|_| ()))
    }

    fn replace_from_attached(&self) -> rusqlite::Result<()> {
        let tables: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT name FROM main.sqlite_master
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != 'meta'
                 ORDER BY rowid",
            )?;
            stmt.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?
        };
        let columns = |schema: &str, table: &str| -> rusqlite::Result<Vec<String>> {
            let mut stmt =
                self.conn.prepare(&format!("PRAGMA {schema}.table_info({})", quoted(table)))?;
            stmt.query_map([], |row| row.get::<_, String>(1))?.collect()
        };

        let tx = self.conn.unchecked_transaction()?;
        // Children before parents on the way out, parents first on the way
        // in: foreign keys are enforced, and the tables were created in the
        // order that satisfies them.
        for table in tables.iter().rev() {
            tx.execute(&format!("DELETE FROM main.{}", quoted(table)), [])?;
        }
        for table in &tables {
            let theirs = columns("restore", table)?;
            let shared: Vec<String> = columns("main", table)?
                .into_iter()
                .filter(|column| theirs.contains(column))
                .map(|column| quoted(&column))
                .collect();
            if shared.is_empty() {
                continue;
            }
            let list = shared.join(", ");
            tx.execute(
                &format!(
                    "INSERT INTO main.{t} ({list}) SELECT {list} FROM restore.{t}",
                    t = quoted(table)
                ),
                [],
            )?;
        }
        tx.commit()
    }

    /// Bring the database up to date, then decide whether what is cached in
    /// it is still worth believing.
    ///
    /// Two different questions, kept apart deliberately: one is the *shape* of
    /// the database, which only ever moves forward and is recorded in
    /// `user_version`; the other is whether the bars already in it were
    /// fetched correctly, which has its own counter because it moves on its
    /// own schedule. A release can change either without touching the other.
    fn migrate(&self, snapshot_to: Option<&Path>) -> Result<(), migrations::Error> {
        let from = migrations::run(&self.conn, snapshot_to)?;
        // The bars just moved out leave their pages behind, and a settings
        // file the size of the cache it no longer holds is not one anybody
        // will think to copy. Once, on the launch that moved them.
        if (1..migrations::MARKET_MOVED_OUT).contains(&from) {
            self.conn.execute_batch("VACUUM main")?;
        }
        self.invalidate_stale_cache()?;
        // Not a migration: a template is a setting somebody can delete, and
        // a schema step cannot tell that from never having had one.
        crate::templates::seed(self);
        Ok(())
    }

    /// Throw away cached bars written by a version that fetched them wrongly.
    ///
    /// Bumped when the *content* of the cache stops being trustworthy rather
    /// than when its shape changes — version 2 is the daily series fetched
    /// with `range=max`, which Yahoo silently coarsened into month-ends. Those
    /// bars look perfectly valid, so nothing else would ever notice them.
    fn invalidate_stale_cache(&self) -> rusqlite::Result<()> {
        const CACHE_VERSION: i64 = 2;
        let stored: i64 = self
            .conn
            .query_row("SELECT value FROM market.meta WHERE key = 'cache_version'", [], |r| {
                r.get::<_, String>(0)
            })
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if stored == CACHE_VERSION {
            return Ok(());
        }
        self.conn.execute("DELETE FROM bar_series", [])?;
        self.conn.execute("DELETE FROM quotes", [])?;
        self.conn.execute(
            "INSERT INTO market.meta (key, value) VALUES ('cache_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![CACHE_VERSION.to_string()],
        )?;
        Ok(())
    }

    // -- settings ----------------------------------------------------------

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    /// Whether a setting has been written at all, without reading it.
    pub fn has_setting(&self, key: &str) -> bool {
        self.conn
            .query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE key = ?1)", params![key], |r| {
                r.get(0)
            })
            .unwrap_or(false)
    }

    /// Every setting that has been written, in key order.
    ///
    /// For `omacharts config list`, which is the only way somebody outside
    /// the app can find out what a setting is called before asking for it.
    pub fn settings(&self) -> Vec<(String, String)> {
        let Ok(mut stmt) = self.conn.prepare("SELECT key, value FROM settings ORDER BY key") else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        let _ = self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }

    /// Forget a setting, whatever it holds.
    pub fn remove_setting(&self, key: &str) {
        let _ = self.conn.execute("DELETE FROM settings WHERE key = ?1", params![key]);
    }

    /// Forget a setting, so it reads as never written — but only while it
    /// still says `value`. A row somebody rewrote after it was read is
    /// theirs, and theirs to clear.
    pub fn remove_setting_if(&self, key: &str, value: &str) {
        let _ = self
            .conn
            .execute("DELETE FROM settings WHERE key = ?1 AND value = ?2", params![key, value]);
    }

    /// A stored flag, read the way people write one.
    ///
    /// The app writes "1" and "0", but a setting can also be typed —
    /// `omacharts config set <key> false` — and only the two digits were
    /// understood, so every other spelling silently fell back to the default
    /// and the command looked as though it had done nothing. The words cost
    /// nothing to accept and are what somebody reaches for first.
    pub fn setting_bool(&self, key: &str, default: bool) -> bool {
        match self.setting(key) {
            Some(value) => match value.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => true,
                "0" | "false" | "no" | "off" => false,
                _ => default,
            },
            None => default,
        }
    }

    pub fn set_setting_bool(&self, key: &str, value: bool) {
        self.set_setting(key, if value { "1" } else { "0" });
    }

    // -- bars --------------------------------------------------------------

    pub fn coverage(&self, key: &str, timeframe: Timeframe) -> Option<Coverage> {
        let key = &*market_key(key);
        self.conn
            .query_row(
                "SELECT first_ts, last_ts, count, fetched_at FROM bar_series
                 WHERE key = ?1 AND interval = ?2",
                params![key, timeframe.key()],
                |r| {
                    Ok(Coverage {
                        first_ts: r.get(0)?,
                        last_ts: r.get(1)?,
                        count: r.get::<_, i64>(2)? as usize,
                        fetched_at: r.get(3)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The last bar of the most recently fetched intraday series of `key`,
    /// as its stamp, when that series was fetched, and its close.
    ///
    /// The sidebar asks this for every row, every time a quote moves, so the
    /// close column is read for the one series chosen, not for each of them.
    pub fn latest_intraday_close(&self, key: &str) -> Option<(i64, i64, f64)> {
        let key = &*market_key(key);
        let (timeframe, last_ts, fetched_at) = self.latest_intraday_series(key)?;
        let close: Vec<u8> = self
            .conn
            .prepare_cached("SELECT substr(close, -8) FROM bar_series WHERE key = ?1 AND interval = ?2")
            .ok()?
            .query_row(params![key, timeframe.key()], |r| r.get(0))
            .ok()?;
        Some((last_ts, fetched_at, f64::from_le_bytes(close.try_into().ok()?)))
    }

    /// Which intraday series of `key` was fetched most recently: its
    /// resolution, the stamp of its last bar, and when it was fetched. The
    /// series [`Store::latest_intraday_close`] reads its close from.
    pub fn latest_intraday_series(&self, key: &str) -> Option<(Timeframe, i64, i64)> {
        let key = &*market_key(key);
        let mut series = self
            .conn
            .prepare_cached("SELECT interval, last_ts, fetched_at FROM bar_series WHERE key = ?1")
            .ok()?;
        series
            .query_map(params![key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
            .ok()?
            .filter_map(Result::ok)
            .filter_map(|(interval, last_ts, fetched_at)| {
                Timeframe::parse(&interval).filter(|tf| tf.is_intraday()).map(|tf| (tf, last_ts, fetched_at))
            })
            .max_by_key(|&(_, last_ts, fetched_at)| (fetched_at, last_ts))
    }

    /// Note that we asked and the provider had nothing new to add.
    ///
    /// `fetched_at` means what its name says — when this series was last
    /// fetched — and a reply with no new bars in it is still a reply. Without
    /// this a chart refreshing itself on a timer would ask again on every
    /// tick for as long as the provider had nothing to give it, which is
    /// precisely the position a public holiday or a thin overnight session
    /// puts it in.
    ///
    /// It also sharpens the proxy for use that [`crate::cache::evict`] orders
    /// by, in the one place that comment admits it is blunt: a series being
    /// polled is a series somebody has on screen.
    pub fn mark_fetched(&self, key: &str, timeframe: Timeframe) {
        let key = &*market_key(key);
        let _ = self.conn.execute(
            "UPDATE bar_series SET fetched_at = ?3 WHERE key = ?1 AND interval = ?2",
            params![key, timeframe.key(), chrono::Utc::now().timestamp()],
        );
    }

    // -- quotes ------------------------------------------------------------

    /// Store the closes a batch brought back for `key`.
    pub fn write_closes(&self, key: &str, closes: &omacharts_engine::Closes) {
        let key = &*market_key(key);
        let _ = self.conn.execute(
            "INSERT INTO quotes (key, last, previous, at, previous_at, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(key) DO UPDATE SET last = excluded.last, previous = excluded.previous,
                 at = excluded.at, previous_at = excluded.previous_at,
                 fetched_at = excluded.fetched_at",
            params![
                key,
                closes.last,
                closes.previous,
                closes.at,
                closes.previous_at,
                chrono::Utc::now().timestamp()
            ],
        );
    }

    /// Record that `key` was asked for in a batch and left out of the answer.
    ///
    /// Whatever closes it had before go: they are no longer the latest, and
    /// kept beside a fresh `fetched_at` they would pass for current. A row
    /// asked for and left with none is what tells the next refresh to fetch
    /// its bars instead, see [`crate::cli::plan_refresh`], rather than asking
    /// the batch again on every run and getting the same nothing.
    pub fn mark_closes_asked(&self, key: &str) {
        let key = &*market_key(key);
        let _ = self.conn.execute(
            "INSERT INTO quotes (key, fetched_at) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET fetched_at = excluded.fetched_at,
                 last = NULL, previous = NULL, at = NULL, previous_at = NULL",
            params![key, chrono::Utc::now().timestamp()],
        );
    }

    /// The closes last fetched for `key` in a batch, if any came back.
    pub fn load_closes(&self, key: &str) -> Option<StoredCloses> {
        let key = &*market_key(key);
        self.conn
            .query_row(
                "SELECT last, previous, at, previous_at, fetched_at FROM quotes
                 WHERE key = ?1 AND last IS NOT NULL AND previous IS NOT NULL AND at IS NOT NULL
                     AND previous_at IS NOT NULL",
                params![key],
                |r| {
                    Ok(StoredCloses {
                        last: r.get(0)?,
                        previous: r.get(1)?,
                        at: r.get(2)?,
                        previous_at: r.get(3)?,
                        fetched_at: r.get(4)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// When `key` was last asked for in a batch, answered or not.
    pub fn closes_fetched_at(&self, key: &str) -> Option<i64> {
        let key = &*market_key(key);
        self.conn
            .query_row("SELECT fetched_at FROM quotes WHERE key = ?1", params![key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    /// Pretend a series was last fetched at `at`, for tests about staleness.
    #[cfg(test)]
    pub fn backdate(&self, key: &str, timeframe: Timeframe, at: i64) {
        let key = &*market_key(key);
        let _ = self.conn.execute(
            "UPDATE bar_series SET fetched_at = ?3 WHERE key = ?1 AND interval = ?2",
            params![key, timeframe.key(), at],
        );
    }

    /// Pretend a batch of closes was last fetched at `at`.
    #[cfg(test)]
    pub fn backdate_closes(&self, key: &str, at: i64) {
        let key = &*market_key(key);
        let _ = self.conn.execute("UPDATE quotes SET fetched_at = ?2 WHERE key = ?1", params![key, at]);
    }

    /// The series exactly as the provider gave it. Never cleaned here: what
    /// is read may be written back, so a chart cleans what it draws with
    /// [`omacharts_engine::drawable`] instead.
    pub fn load_bars(&self, key: &str, timeframe: Timeframe) -> Vec<Bar> {
        let key = &*market_key(key);
        let row: Option<(Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT ts, open, high, low, close, volume FROM bar_series
                 WHERE key = ?1 AND interval = ?2",
                params![key, timeframe.key()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .ok()
            .flatten();

        let Some((ts, open, high, low, close, volume)) = row else {
            return Vec::new();
        };
        let stamps = decode_i64(&ts);
        let (o, h, l, c, v) = (
            decode_f64(&open),
            decode_f64(&high),
            decode_f64(&low),
            decode_f64(&close),
            decode_f64(&volume),
        );
        let n = stamps.len().min(o.len()).min(h.len()).min(l.len()).min(c.len());
        (0..n)
            .map(|i| Bar {
                ts: stamps[i],
                open: o[i],
                high: h[i],
                low: l[i],
                close: c[i],
                volume: v.get(i).copied().unwrap_or(0.0),
            })
            .collect()
    }

    /// Merge `fresh` into whatever is stored.
    ///
    /// Completed bars are immutable, but the last bar we stored may have been
    /// forming when we saw it, so a bar arriving with a timestamp we already
    /// hold always wins. Returns the merged series.
    pub fn merge_bars(&self, key: &str, timeframe: Timeframe, fresh: &[Bar]) -> Vec<Bar> {
        let key = &*market_key(key);
        let mut bars = self.load_bars(key, timeframe);
        if fresh.is_empty() {
            return bars;
        }
        if bars.is_empty() {
            bars = fresh.to_vec();
        } else {
            for bar in fresh {
                match bars.binary_search_by_key(&bar.ts, |b| b.ts) {
                    Ok(at) => bars[at] = *bar,
                    Err(at) => bars.insert(at, *bar),
                }
            }
        }
        self.write_bars(key, timeframe, &bars);
        bars
    }

    /// Replace a series wholesale. Used by [`Self::merge_bars`], and when an
    /// overlap mismatch means the cached history can no longer be trusted.
    pub fn write_bars(&self, key: &str, timeframe: Timeframe, bars: &[Bar]) {
        let key = &*market_key(key);
        if bars.is_empty() {
            let _ = self.conn.execute(
                "DELETE FROM bar_series WHERE key = ?1 AND interval = ?2",
                params![key, timeframe.key()],
            );
            return;
        }
        let ts: Vec<i64> = bars.iter().map(|b| b.ts).collect();
        let col = |f: fn(&Bar) -> f64| encode_f64(&bars.iter().map(f).collect::<Vec<_>>());
        let _ = self.conn.execute(
            "INSERT INTO bar_series
                 (key, interval, first_ts, last_ts, count, fetched_at,
                  ts, open, high, low, close, volume)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(key, interval) DO UPDATE SET
                 first_ts = excluded.first_ts, last_ts = excluded.last_ts,
                 count = excluded.count, fetched_at = excluded.fetched_at,
                 ts = excluded.ts, open = excluded.open, high = excluded.high,
                 low = excluded.low, close = excluded.close,
                 volume = excluded.volume",
            params![
                key,
                timeframe.key(),
                ts.first().copied().unwrap_or(0),
                ts.last().copied().unwrap_or(0),
                bars.len() as i64,
                chrono::Utc::now().timestamp(),
                encode_i64(&ts),
                col(|b| b.open),
                col(|b| b.high),
                col(|b| b.low),
                col(|b| b.close),
                col(|b| b.volume),
            ],
        );
    }

    pub fn drop_series(&self, key: &str, timeframe: Timeframe) {
        let key = &*market_key(key);
        let _ = self.conn.execute(
            "DELETE FROM bar_series WHERE key = ?1 AND interval = ?2",
            params![key, timeframe.key()],
        );
    }

    /// Approximate bytes the cached bars occupy.
    pub fn cache_bytes(&self) -> i64 {
        self.conn
            .query_row(
                "SELECT COALESCE(SUM(LENGTH(ts) + LENGTH(open) + LENGTH(high)
                        + LENGTH(low) + LENGTH(close) + LENGTH(volume)), 0)
                 FROM bar_series",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    pub fn cached_series(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM bar_series", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// Settings and saved themes survive; only market data goes.
    pub fn clear_market_data(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM bar_series", [])?;
        self.conn.execute("DELETE FROM quotes", [])?;
        self.conn.execute_batch("DELETE FROM ladder_days; DELETE FROM ladder_tail; DELETE FROM ladder_coverage;")?;
        self.conn.execute_batch("VACUUM market")?;
        Ok(())
    }

    /// What the database occupies now.
    ///
    /// The same number the sweep evicts against, and the same one settings
    /// shows. Three places quoting three measurements of "the cache" would
    /// mean watching a prune run and seeing the figure sit still.
    pub fn used_bytes(&self) -> i64 {
        crate::cache::used_bytes(&self.conn)
    }

    /// What the cache is allowed to occupy.
    /// What the cache is allowed to occupy: [`crate::cache::UNLIMITED`] for
    /// no limit at all.
    pub fn cache_limit(&self) -> i64 {
        let stored = self.setting(crate::cache::SETTING_LIMIT);
        if stored.as_deref().is_some_and(|v| v.trim().eq_ignore_ascii_case("unlimited")) {
            return crate::cache::UNLIMITED;
        }
        stored
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|bytes| *bytes > 0)
            .unwrap_or(crate::cache::DEFAULT_LIMIT)
    }

    pub fn set_cache_limit(&self, bytes: i64) {
        let value = match bytes {
            crate::cache::UNLIMITED => "unlimited".to_string(),
            bytes => bytes.to_string(),
        };
        self.set_setting(crate::cache::SETTING_LIMIT, &value);
    }

    /// Whether enough time has passed to be worth looking again.
    ///
    /// A cache that was under its limit six hours ago is almost certainly
    /// still under it, and the one case that cannot wait — the user choosing
    /// a smaller limit — sweeps on the spot rather than through this.
    pub fn cache_sweep_due(&self) -> bool {
        let last = self
            .setting(crate::cache::SETTING_SWEPT_AT)
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        chrono::Utc::now().timestamp() - last >= crate::cache::CADENCE
    }

    // -- watchlist ---------------------------------------------------------

    /// Run `change` as one transaction: all of it lands, or none of it does.
    ///
    /// The writers below each commit on their own, which is right for one
    /// symbol dragged in the rail and wrong for an import of fifty, where
    /// stopping halfway would leave a watchlist nobody wrote. `None` from
    /// `change` is it giving up, and what it wrote before that is rolled back.
    pub fn atomically<T>(&self, change: impl FnOnce() -> Option<T>) -> Option<T> {
        let transaction = self.conn.unchecked_transaction().ok()?;
        let done = change()?;
        transaction.commit().ok()?;
        Some(done)
    }

    /// Every watchlist, in display order, as id and name.
    pub fn watchlists(&self) -> Vec<(i64, String)> {
        let Ok(mut stmt) =
            self.conn.prepare("SELECT id, name FROM watchlists ORDER BY position, id")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn watchlist_exists(&self, id: i64) -> bool {
        self.conn
            .query_row("SELECT 1 FROM watchlists WHERE id = ?1", params![id], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// The default watchlist, in display order.
    ///
    /// The one the bar widget shows, which is why it is the one this returns:
    /// switching the rail to a scratch list is a thing you do while looking at
    /// the app, and it has no business rewriting what sits in the system bar.
    pub fn watchlist(&self) -> Vec<Section> {
        self.watchlist_sections(DEFAULT_WATCHLIST)
    }

    /// One watchlist's sections, in display order.
    ///
    /// Sections are optional: symbols can sit at the root. The root comes back
    /// as a nameless section, present only when it holds something, so callers
    /// render one uniform list either way.
    pub fn watchlist_sections(&self, watchlist: i64) -> Vec<Section> {
        let root_id = self.root_section(watchlist);
        let mut out = Vec::new();
        let root = self.section_entries(root_id);
        if !root.is_empty() {
            out.push(Section {
                id: root_id,
                name: String::new(),
                collapsed: false,
                root: true,
                entries: root,
            });
        }
        out.extend(self.named_sections(watchlist));
        out
    }

    /// Where a symbol lands when it is put in a watchlist rather than in one
    /// of its sections.
    ///
    /// Every watchlist has one, held apart from the named sections by a
    /// position no section it is ordered against can reach. The default
    /// watchlist's is [`ROOT_SECTION`], which is the row that was there before
    /// any of this.
    pub fn root_section(&self, watchlist: i64) -> i64 {
        self.conn
            .query_row(
                "SELECT id FROM watchlist_sections
                 WHERE watchlist_id = ?1 AND position = ?2 ORDER BY id LIMIT 1",
                params![watchlist, ROOT_POSITION],
                |r| r.get(0),
            )
            .unwrap_or(ROOT_SECTION)
    }

    fn named_sections(&self, watchlist: i64) -> Vec<Section> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, name, collapsed FROM watchlist_sections
             WHERE watchlist_id = ?1 AND position <> ?2 ORDER BY position, id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![watchlist, ROOT_POSITION], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0))
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok)
            .map(|(id, name, collapsed)| Section {
                id,
                name,
                collapsed,
                root: false,
                entries: self.section_entries(id),
            })
            .collect()
    }

    /// Create an empty watchlist, with the root section it needs to hold a
    /// symbol that is not in a section.
    pub fn add_watchlist(&self, name: &str) -> Option<i64> {
        let position: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM watchlists", [], |r| r.get(0))
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT INTO watchlists (name, position) VALUES (?1, ?2)",
                params![name, position],
            )
            .ok()?;
        let id = self.conn.last_insert_rowid();
        self.conn
            .execute(
                "INSERT INTO watchlist_sections (name, position, watchlist_id)
                 VALUES ('', ?1, ?2)",
                params![ROOT_POSITION, id],
            )
            .ok()?;
        Some(id)
    }

    /// [`add_watchlist`](Self::add_watchlist), linked to the group of the
    /// list it is made beside: the one the rail showed, or the one a section
    /// was taken out of. A list made where clicks moved a group goes on
    /// moving it, as every list did before lists had groups of their own.
    pub fn add_watchlist_beside(&self, name: &str, beside: i64) -> Option<i64> {
        let id = self.add_watchlist(name)?;
        self.set_watchlist_group(id, self.watchlist_group(beside));
        Some(id)
    }

    pub fn rename_watchlist(&self, id: i64, name: &str) {
        let _ = self
            .conn
            .execute("UPDATE watchlists SET name = ?2 WHERE id = ?1", params![id, name]);
    }

    /// Remove a watchlist and everything in it. The default one stays: it is
    /// what the bar widget shows and what a deleted watchlist falls back to,
    /// so there has to be one that is always there.
    pub fn remove_watchlist(&self, id: i64) {
        if id == DEFAULT_WATCHLIST {
            return;
        }
        let _ = self.conn.execute(
            "DELETE FROM watchlist_entries WHERE section_id IN
             (SELECT id FROM watchlist_sections WHERE watchlist_id = ?1)",
            params![id],
        );
        let _ = self
            .conn
            .execute("DELETE FROM watchlist_sections WHERE watchlist_id = ?1", params![id]);
        let _ = self.conn.execute("DELETE FROM watchlists WHERE id = ?1", params![id]);
    }

    /// The link group a watchlist's clicks move, `Unlinked` for one that
    /// moves nothing, and for a list that is not there.
    pub fn watchlist_group(&self, id: i64) -> omacharts_engine::LinkGroup {
        self.conn
            .query_row("SELECT link_group FROM watchlists WHERE id = ?1", params![id], |r| r.get::<_, i64>(0))
            .ok()
            .and_then(|n| u8::try_from(n).ok())
            .map(omacharts_engine::LinkGroup::numbered)
            .unwrap_or_default()
    }

    /// Link a watchlist to a group, or to none.
    pub fn set_watchlist_group(&self, id: i64, group: omacharts_engine::LinkGroup) {
        let _ = self.conn.execute(
            "UPDATE watchlists SET link_group = ?2 WHERE id = ?1",
            params![id, i64::from(group.number())],
        );
    }

    pub fn set_section_collapsed(&self, id: i64, collapsed: bool) {
        let _ = self.conn.execute(
            "UPDATE watchlist_sections SET collapsed = ?2 WHERE id = ?1",
            params![id, collapsed as i64],
        );
    }

    fn section_entries(&self, section_id: i64) -> Vec<Entry> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT symbol, suffix FROM watchlist_entries
             WHERE section_id = ?1 ORDER BY position, symbol",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![section_id], |r| {
            Ok(Entry {
                symbol: r.get(0)?,
                suffix: {
                    let s: String = r.get(1)?;
                    if s.is_empty() { None } else { Some(s) }
                },
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Put a symbol at the root of the default watchlist, outside any section.
    pub fn add_to_root(&self, symbol: &str, suffix: Option<&str>) {
        self.add_to_section(ROOT_SECTION, symbol, suffix);
    }

    pub fn add_section(&self, watchlist: i64, name: &str) -> Option<i64> {
        let position: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM watchlist_sections
                 WHERE watchlist_id = ?1",
                params![watchlist],
                |r| r.get(0),
            )
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT INTO watchlist_sections (name, position, watchlist_id)
                 VALUES (?1, ?2, ?3)",
                params![name, position, watchlist],
            )
            .ok()?;
        Some(self.conn.last_insert_rowid())
    }

    pub fn rename_section(&self, id: i64, name: &str) {
        let _ = self.conn.execute(
            "UPDATE watchlist_sections SET name = ?2 WHERE id = ?1",
            params![id, name],
        );
    }

    /// The named sections of a watchlist, in display order.
    ///
    /// The ids alone, because reordering has no use for the symbols and
    /// reading them costs a query per section.
    pub fn section_order(&self, watchlist: i64) -> Vec<i64> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT id FROM watchlist_sections
             WHERE watchlist_id = ?1 AND position <> ?2 ORDER BY position, id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![watchlist, ROOT_POSITION], |r| r.get(0)) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Persist a new order for a watchlist's named sections.
    ///
    /// A section's symbols are positioned within the section, so moving the
    /// section moves its symbols with it and no entry has to be touched. That
    /// is also what stops one section's symbols ever landing among another's.
    ///
    /// The root is not in `ordered` and cannot be put there: it is held at
    /// [`ROOT_POSITION`], below every position a named section can take, which
    /// is what keeps the nameless bucket first however the rest are dragged
    /// about.
    ///
    /// `ordered` is the whole order rather than a change to part of it.
    /// Positions are written straight from it, so a named section left out
    /// keeps an old position that one of these may now collide with.
    pub fn reorder_sections(&self, watchlist: i64, ordered: &[i64]) {
        for (position, id) in ordered.iter().enumerate() {
            let _ = self.conn.execute(
                "UPDATE watchlist_sections SET position = ?3
                 WHERE id = ?1 AND watchlist_id = ?2 AND position <> ?4",
                params![id, watchlist, position as i64, ROOT_POSITION],
            );
        }
    }

    /// Remove a section and everything in it. A root cannot be removed —
    /// there is no header to remove it from, and its watchlist would have
    /// nowhere to put a symbol that is not in a section.
    pub fn remove_section(&self, id: i64) {
        let position: i64 = self
            .conn
            .query_row("SELECT position FROM watchlist_sections WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .unwrap_or(ROOT_POSITION);
        if id == ROOT_SECTION || position == ROOT_POSITION {
            return;
        }
        let _ = self
            .conn
            .execute("DELETE FROM watchlist_entries WHERE section_id = ?1", params![id]);
        let _ = self
            .conn
            .execute("DELETE FROM watchlist_sections WHERE id = ?1", params![id]);
    }

    pub fn add_to_section(&self, section_id: i64, symbol: &str, suffix: Option<&str>) {
        let position: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM watchlist_entries
                 WHERE section_id = ?1",
                params![section_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO watchlist_entries (section_id, symbol, suffix, position)
             VALUES (?1, ?2, ?3, ?4)",
            params![section_id, symbol, suffix.unwrap_or(""), position],
        );
    }

    pub fn remove_from_section(&self, section_id: i64, symbol: &str, suffix: Option<&str>) {
        let _ = self.conn.execute(
            "DELETE FROM watchlist_entries
             WHERE section_id = ?1 AND symbol = ?2 AND suffix = ?3",
            params![section_id, symbol, suffix.unwrap_or("")],
        );
    }

    /// Persist a new order for one section's entries.
    ///
    /// Positions are rewritten from the list given, so the caller only has to
    /// know the order it wants, not what the old positions were.
    pub fn reorder_entries(&self, section_id: i64, ordered: &[Entry]) {
        for (position, entry) in ordered.iter().enumerate() {
            let _ = self.conn.execute(
                "UPDATE watchlist_entries SET position = ?4
                 WHERE section_id = ?1 AND symbol = ?2 AND suffix = ?3",
                params![
                    section_id,
                    entry.symbol,
                    entry.suffix.clone().unwrap_or_default(),
                    position as i64
                ],
            );
        }
    }

    /// Move one entry so it sits where `before` currently sits.
    pub fn move_entry(&self, section_id: i64, moving: &Entry, before: &Entry) {
        let mut entries = self.section_entries(section_id);
        let Some(from) = entries.iter().position(|e| e == moving) else { return };
        let entry = entries.remove(from);
        let to = entries.iter().position(|e| e == before).unwrap_or(entries.len());
        entries.insert(to, entry);
        self.reorder_entries(section_id, &entries);
    }

    /// Move an entry into another section, landing before `before` when given
    /// and at the end otherwise.
    pub fn move_entry_to_section(
        &self,
        from: i64,
        to: i64,
        moving: &Entry,
        before: Option<&Entry>,
    ) {
        if from == to {
            if let Some(before) = before {
                self.move_entry(from, moving, before);
            }
            return;
        }
        self.remove_from_section(from, &moving.symbol, moving.suffix.as_deref());
        self.add_to_section(to, &moving.symbol, moving.suffix.as_deref());
        if let Some(before) = before {
            self.move_entry(to, moving, before);
        }
    }

    /// Give a new install something to look at rather than an empty rail.
    pub fn seed_watchlist_if_empty(&self, defaults: &[(&str, &[&str])]) {
        let existing: i64 = self
            .conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM watchlist_sections WHERE id <> ?1)
                      + (SELECT COUNT(*) FROM watchlist_entries)",
                params![ROOT_SECTION],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if existing > 0 {
            return;
        }
        for (name, symbols) in defaults {
            if let Some(id) = self.add_section(DEFAULT_WATCHLIST, name) {
                for symbol in *symbols {
                    self.add_to_section(id, symbol, None);
                }
            }
        }
    }

    // -- indicators --------------------------------------------------------

    /// The indicators on the chart. One set, shared by every symbol — arrowing
    /// down a watchlist to compare setups only works if the chart keeps its
    /// shape.
    pub fn indicators(&self) -> Vec<Indicator> {
        match self.setting("indicators") {
            // A chart nobody has configured carries nothing, the same as a
            // chart in a new chartbook. Volume used to be drawn here
            // unconditionally, and keeping it as the default meant a fresh
            // install opened with an indicator the user never asked for.
            None => Vec::new(),
            Some(json) => serde_json::from_str(&json).unwrap_or_default(),
        }
    }

    pub fn set_indicators(&self, indicators: &[Indicator]) {
        if let Ok(json) = serde_json::to_string(indicators) {
            self.set_setting("indicators", &json);
        }
    }

    // -- drawings ----------------------------------------------------------

    /// What has been drawn on a symbol, oldest first. The suffix is part of
    /// the key, as it is for a watchlist entry: BHP in Sydney and BHP in
    /// London are two charts.
    pub fn drawings(&self, symbol: &str, suffix: Option<&str>) -> Vec<Drawing> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT id, json FROM drawings WHERE symbol = ?1 AND suffix = ?2 ORDER BY id")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![symbol, suffix.unwrap_or("")], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        }) else {
            return Vec::new();
        };
        let mut drawings = rows
            .filter_map(Result::ok)
            .filter_map(|(id, json)| {
                let mut drawing: Drawing = serde_json::from_str(&json).ok()?;
                // The row is the id. What is inside the JSON is whatever the
                // drawing had when it was written, which for a new one is
                // nothing.
                drawing.id = id;
                Some(drawing)
            })
            .collect::<Vec<Drawing>>();
        omacharts_engine::drawings::sort_for_painting(&mut drawings);
        drawings
    }

    /// Write a drawing down for the first time. Hands back its id, which the
    /// caller keeps on the drawing so later writes find the same row.
    pub fn add_drawing(&self, symbol: &str, suffix: Option<&str>, drawing: &Drawing) -> Option<i64> {
        let json = serde_json::to_string(drawing).ok()?;
        self.conn
            .execute(
                "INSERT INTO drawings (symbol, suffix, json) VALUES (?1, ?2, ?3)",
                params![symbol, suffix.unwrap_or(""), json],
            )
            .ok()?;
        Some(self.conn.last_insert_rowid())
    }

    /// A drawing that moved, or changed colour. One that was never added is
    /// not written: there is no row for it to go in.
    pub fn update_drawing(&self, drawing: &Drawing) {
        if drawing.id == 0 {
            return;
        }
        if let Ok(json) = serde_json::to_string(drawing) {
            let _ = self
                .conn
                .execute("UPDATE drawings SET json = ?1 WHERE id = ?2", params![json, drawing.id]);
        }
    }

    pub fn remove_drawing(&self, id: i64) {
        let _ = self.conn.execute("DELETE FROM drawings WHERE id = ?1", params![id]);
    }

    /// A drawing back under the id it had: what undo needs after a deletion,
    /// so the row a redo would remove again is the same row.
    pub fn put_drawing(&self, symbol: &str, suffix: Option<&str>, drawing: &Drawing) {
        if drawing.id <= 0 {
            return;
        }
        if let Ok(json) = serde_json::to_string(drawing) {
            let _ = self.conn.execute(
                "INSERT INTO drawings (id, symbol, suffix, json) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET json = excluded.json",
                params![drawing.id, symbol, suffix.unwrap_or(""), json],
            );
        }
    }

    /// Everything drawn on a symbol, gone.
    pub fn clear_drawings(&self, symbol: &str, suffix: Option<&str>) {
        let _ = self.conn.execute(
            "DELETE FROM drawings WHERE symbol = ?1 AND suffix = ?2",
            params![symbol, suffix.unwrap_or("")],
        );
    }

    /// The nine configurations of each kind of drawing, as edited; the
    /// shipped nine until somebody edits one. A stored value this build
    /// cannot read is the defaults rather than a crash.
    pub fn drawing_configurations(&self) -> Configurations {
        self.setting(SETTING_DRAWING_CONFIGURATIONS)
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_drawing_configurations(&self, configs: &Configurations) {
        if let Ok(json) = serde_json::to_string(configs) {
            self.set_setting(SETTING_DRAWING_CONFIGURATIONS, &json);
        }
    }

    // -- saved themes ------------------------------------------------------

    pub fn custom_themes(&self) -> Vec<Theme> {
        self.json_rows("SELECT json FROM custom_themes ORDER BY id")
    }

    pub fn save_theme(&self, theme: &Theme) {
        if let Ok(json) = serde_json::to_string(theme) {
            let _ = self.conn.execute(
                "INSERT INTO custom_themes (id, json) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET json = excluded.json",
                params![theme.id, json],
            );
        }
    }

    pub fn delete_theme(&self, id: &str) {
        let _ = self.conn.execute("DELETE FROM custom_themes WHERE id = ?1", params![id]);
    }

    /// A bar scheme somebody saved before candle colours belonged to themes,
    /// by id. Read once, to carry the colours of the one in use into a theme.
    pub fn legacy_bar_scheme(&self, id: &str) -> Option<omacharts_engine::BarScheme> {
        self.json_rows::<omacharts_engine::BarScheme>("SELECT json FROM custom_bar_schemes")
            .into_iter()
            .find(|scheme| scheme.id == id)
    }

    /// A row of JSON that fails to parse is skipped rather than fatal: a theme
    /// saved by a newer version must not stop the app opening.
    fn json_rows<T: serde::de::DeserializeOwned>(&self, sql: &str) -> Vec<T> {
        let Ok(mut stmt) = self.conn.prepare(sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok)
            .filter_map(|json| serde_json::from_str(&json).ok())
            .collect()
    }
}

/// An identifier as SQL, for a table or column name read out of the schema.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The market data file that goes with a settings file: beside it.
pub fn market_path(settings: &Path) -> PathBuf {
    settings.with_file_name("market.db")
}

/// Whether the market file beside `settings` can be read by this build:
/// absent, or a database at a version it knows.
fn market_usable(settings: &Path) -> bool {
    let market = market_path(settings);
    if !market.exists() {
        return true;
    }
    Connection::open(&market)
        .and_then(|conn| conn.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0)))
        .is_ok_and(|version| version <= migrations::MARKET_LATEST)
}

/// Whether this build can read the settings file itself, so that a failure
/// to open is the market file's alone.
fn settings_usable(settings: &Path) -> bool {
    Connection::open(settings)
        .and_then(|conn| conn.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0)))
        .is_ok_and(|version| version <= migrations::LATEST)
}

/// Move an unusable market file out of the way, kept rather than deleted in
/// case somebody wants to look at what was in it.
fn set_aside_market(settings: &Path) {
    let market = market_path(settings);
    for suffix in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{suffix}", market.display()));
        let to = PathBuf::from(format!("{}.unreadable{suffix}", market.display()));
        let _ = std::fs::rename(&from, &to);
    }
}

/// A connection to a settings file with its market data attached, both
/// written the same way. Not migrated: [`Store::open_at`] does that, and a
/// second connection to a file the window has opened has nothing to do.
pub fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute("ATTACH ?1 AS market", [market_path(path).to_string_lossy()])?;
    // WAL so a background fetch writing never blocks the window reading.
    // One batch rather than a pragma call each: this runs on every launch.
    // `market` is migrations::MARKET, spelled out to keep the batch static.
    conn.execute_batch(
        "PRAGMA main.journal_mode = WAL; PRAGMA market.journal_mode = WAL;
         PRAGMA main.synchronous = NORMAL; PRAGMA market.synchronous = NORMAL;",
    )?;
    Ok(conn)
}

/// `$XDG_DATA_HOME/omacharts`, falling back to `~/.local/share/omacharts`.
///
/// A test build ignores `XDG_DATA_HOME`, which is usually the real one, and
/// takes the folder under its scratch home instead.
pub fn data_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty() && !cfg!(test)) {
        return PathBuf::from(base).join("omacharts");
    }
    home().join(".local/share/omacharts")
}

/// `$HOME`, or a scratch directory in a test build.
///
/// A test that reaches a path under home, such as the default store or the
/// bar widget's files, would otherwise write into the real home of whoever
/// runs the suite: an older build migrates their store, and their window
/// then finds a file from another version and sets it aside.
pub fn home() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("omacharts-test-{}", std::process::id()));
    }
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn encode_i64(values: &[i64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 8);
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn encode_f64(values: &[f64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 8);
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn decode_i64(bytes: &[u8]) -> Vec<i64> {
    bytes
        .chunks_exact(8)
        .map(|c| i64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn decode_f64(bytes: &[u8]) -> Vec<f64> {
    bytes
        .chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every symbol in a watchlist, sections and all, for the tests that only
    /// care about which watchlist a symbol ended up in.
    fn symbols(sections: &[Section]) -> Vec<String> {
        sections.iter().flat_map(|s| &s.entries).map(|e| e.symbol.clone()).collect()
    }

    fn bar(ts: i64, close: f64) -> Bar {
        Bar { ts, open: close - 1.0, high: close + 1.0, low: close - 2.0, close, volume: 100.0 }
    }

    #[test]
    fn bars_round_trip() {
        let store = Store::memory().unwrap();
        let bars = vec![bar(100, 10.0), bar(200, 11.0), bar(300, 12.0)];
        store.write_bars("yahoo:ES=F", Timeframe::days(1), &bars);

        let back = store.load_bars("yahoo:ES=F", Timeframe::days(1));
        assert_eq!(back, bars);

        let coverage = store.coverage("yahoo:ES=F", Timeframe::days(1)).unwrap();
        assert_eq!((coverage.first_ts, coverage.last_ts, coverage.count), (100, 300, 3));
    }

    #[test]
    fn what_a_chart_would_not_draw_is_still_read_and_merged_as_served() {
        let store = Store::memory().unwrap();
        let daily = Timeframe::days(1);
        let phantom = Bar { ts: 200, open: 40.0, high: 40.0, low: 40.0, close: 40.0, volume: 0.0 };
        let stray = Bar { ts: 300, open: 34.2, high: 34.3, low: 0.5, close: 34.2, volume: 0.0 };
        let served = [bar(100, 34.0), phantom, stray, bar(400, 34.1)];
        store.write_bars("k", daily, &served);
        assert_eq!(store.load_bars("k", daily), served);

        // A merge hands back what it wrote, which a live series keeps and
        // writes again: so it is the cache, not what a chart draws.
        let merged = store.merge_bars("k", daily, &[bar(500, 34.3)]);
        assert_eq!(merged[..4], served);
        assert_eq!(store.load_bars("k", daily), merged);
    }

    #[test]
    fn a_tail_fetch_overwrites_the_provisional_last_bar() {
        let store = Store::memory().unwrap();
        store.write_bars("k", Timeframe::hours(1), &[bar(100, 10.0), bar(200, 11.0)]);

        // 200 was still forming when we stored it; 300 is new.
        let merged = store.merge_bars("k", Timeframe::hours(1), &[bar(200, 99.0), bar(300, 12.0)]);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[1].close, 99.0);
        assert_eq!(merged[2].ts, 300);
    }

    #[test]
    fn backfill_extends_without_duplicating() {
        let store = Store::memory().unwrap();
        store.write_bars("k", Timeframe::days(1), &[bar(300, 12.0)]);
        let merged = store.merge_bars("k", Timeframe::days(1), &[bar(100, 10.0), bar(200, 11.0)]);
        assert_eq!(merged.iter().map(|b| b.ts).collect::<Vec<_>>(), vec![100, 200, 300]);
    }

    #[test]
    fn timeframes_do_not_collide() {
        let store = Store::memory().unwrap();
        store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
        store.write_bars("k", Timeframe::hours(1), &[bar(100, 2.0), bar(200, 3.0)]);
        assert_eq!(store.load_bars("k", Timeframe::days(1)).len(), 1);
        assert_eq!(store.load_bars("k", Timeframe::hours(1)).len(), 2);
    }

    #[test]
    fn clearing_market_data_keeps_settings_and_themes() {
        let store = Store::memory().unwrap();
        store.set_setting("theme", "midnight");
        store.save_theme(&omacharts_engine::theme::builtin_themes()[0].duplicate("mine", "Mine"));
        store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
        assert!(store.cache_bytes() > 0);

        store.clear_market_data().unwrap();

        assert_eq!(store.cache_bytes(), 0);
        assert_eq!(store.cached_series(), 0);
        assert_eq!(store.setting("theme").as_deref(), Some("midnight"));
        assert_eq!(store.custom_themes().len(), 1);
    }

    #[test]
    fn the_watchlist_round_trips() {
        let store = Store::memory().unwrap();
        let indexes = store.add_section(DEFAULT_WATCHLIST, "Indexes").unwrap();
        let crypto = store.add_section(DEFAULT_WATCHLIST, "Crypto").unwrap();
        store.add_to_section(indexes, "GSPC", None);
        store.add_to_section(indexes, "NDX", None);
        store.add_to_section(crypto, "BTC", None);
        store.add_to_section(indexes, "SAN", Some("MC"));

        let list = store.watchlist();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Indexes");
        assert_eq!(list[0].entries.len(), 3);
        assert_eq!(list[1].name, "Crypto");
        assert_eq!(list[1].entries[0].symbol, "BTC");
        assert!(list[0].entries.iter().any(|e| e.suffix.as_deref() == Some("MC")));
    }

    #[test]
    fn symbols_can_live_at_the_root_without_a_section() {
        let store = Store::memory().unwrap();
        store.add_to_root("ES", None);
        store.add_to_root("GC", None);

        let list = store.watchlist();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, ROOT_SECTION);
        assert!(list[0].name.is_empty(), "the root has no name");
        assert_eq!(list[0].entries.len(), 2);
    }

    #[test]
    fn the_root_comes_before_named_sections_and_only_when_used() {
        let store = Store::memory().unwrap();
        store.add_section(DEFAULT_WATCHLIST, "Crypto");
        assert_eq!(store.watchlist().len(), 1, "an empty root is not shown");

        store.add_to_root("ES", None);
        let list = store.watchlist();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, ROOT_SECTION);
        assert_eq!(list[1].name, "Crypto");
    }

    #[test]
    fn the_root_reorders_like_any_section() {
        let store = Store::memory().unwrap();
        for symbol in ["A", "B", "C"] {
            store.add_to_root(symbol, None);
        }
        let entry = |s: &str| Entry { symbol: s.into(), suffix: None };
        store.move_entry(ROOT_SECTION, &entry("C"), &entry("A"));
        let order: Vec<String> =
            store.watchlist()[0].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(order, vec!["C", "A", "B"]);
    }

    /// A watchlist somebody has just made and dropped a symbol or two into
    /// has exactly one section, and it is the root — the one `section_order`
    /// leaves out. So the order is empty while the table is not, which is the
    /// state the first named section arrives into, and the one nobody sets up
    /// on purpose. It has to come out as a second section after the loose
    /// symbols, and it has to be the only thing in the order.
    #[test]
    fn the_first_named_section_lands_after_the_loose_symbols_it_was_added_beside() {
        let store = Store::memory().unwrap();
        let scratch = store.add_watchlist("Scratch").expect("made");
        let root = store.root_section(scratch);
        store.add_to_section(root, "ES", None);
        store.add_to_section(root, "GC", None);
        assert!(store.section_order(scratch).is_empty(), "a root is not in the order");

        let energy = store.add_section(scratch, "Energy").expect("made");

        assert_eq!(store.section_order(scratch), vec![energy]);
        let list = store.watchlist_sections(scratch);
        assert_eq!(list.iter().map(|s| s.id).collect::<Vec<_>>(), vec![root, energy]);
        assert!(list[0].root, "the loose symbols stay first");
        assert_eq!(symbols(&list), vec!["ES", "GC"]);

        // And the operations that read that order cope with one named section
        // beside the root: moving a symbol down into it, ordering the one
        // section there is, and taking it away again.
        let entry = Entry { symbol: "GC".into(), suffix: None };
        store.move_entry_to_section(root, energy, &entry, None);
        store.reorder_sections(scratch, &[energy]);
        let list = store.watchlist_sections(scratch);
        assert_eq!(list.iter().map(|s| s.id).collect::<Vec<_>>(), vec![root, energy]);
        assert_eq!(symbols(&list), vec!["ES", "GC"]);

        store.remove_section(energy);
        let list = store.watchlist_sections(scratch);
        assert_eq!(list.len(), 1, "back to loose symbols and nothing else");
        assert!(list[0].root);
        assert_eq!(symbols(&list), vec!["ES"], "GC went with the section it was in");
        assert!(store.section_order(scratch).is_empty());
    }

    /// Dragging a section header reorders the sections and nothing else: the
    /// symbols are positioned inside their own section, so they come along
    /// without a single entry being rewritten.
    #[test]
    fn reordering_sections_carries_their_symbols_and_leaves_the_order_inside_them() {
        let store = Store::memory().unwrap();
        let energy = store.add_section(DEFAULT_WATCHLIST, "Energy").unwrap();
        let metals = store.add_section(DEFAULT_WATCHLIST, "Metals").unwrap();
        store.add_to_section(energy, "CL", None);
        store.add_to_section(energy, "NG", None);
        store.add_to_section(metals, "GC", None);
        assert_eq!(store.section_order(DEFAULT_WATCHLIST), vec![energy, metals]);

        store.reorder_sections(DEFAULT_WATCHLIST, &[metals, energy]);

        let list = store.watchlist();
        assert_eq!(list.iter().map(|s| s.id).collect::<Vec<_>>(), vec![metals, energy]);
        assert_eq!(symbols(&list), vec!["GC", "CL", "NG"], "Energy's two stay together, in order");
    }

    /// The nameless bucket is the one section that cannot move. It is held
    /// below everything the named ones are ordered against, so asking for it
    /// anywhere in the order changes nothing.
    #[test]
    fn the_root_stays_first_however_the_named_sections_are_ordered() {
        let store = Store::memory().unwrap();
        let root = store.root_section(DEFAULT_WATCHLIST);
        store.add_to_root("SPY", None);
        let energy = store.add_section(DEFAULT_WATCHLIST, "Energy").unwrap();
        store.add_to_section(energy, "CL", None);

        assert!(!store.section_order(DEFAULT_WATCHLIST).contains(&root), "it is not orderable");
        store.reorder_sections(DEFAULT_WATCHLIST, &[energy, root]);

        let list = store.watchlist();
        assert_eq!(list[0].id, root, "still the first row in the rail");
        assert_eq!(list[1].id, energy);
    }

    /// Sections of other watchlists are ordered against their own, so an id
    /// from somewhere else is ignored rather than given a position in this one.
    #[test]
    fn reordering_only_touches_the_watchlist_asked_about() {
        let store = Store::memory().unwrap();
        let scratch = store.add_watchlist("Scratch").unwrap();
        let mine = store.add_section(DEFAULT_WATCHLIST, "Mine").unwrap();
        let theirs = store.add_section(scratch, "Theirs").unwrap();

        store.reorder_sections(DEFAULT_WATCHLIST, &[theirs, mine]);

        assert_eq!(store.section_order(DEFAULT_WATCHLIST), vec![mine]);
        assert_eq!(store.section_order(scratch), vec![theirs]);
    }

    /// The database on a machine that has been running this app has sections
    /// A build older than the one that last wrote the file has to stop here,
    /// where the caller can still tell this apart from a database it simply
    /// could not read. Falling back to an empty one would put a pristine
    /// watchlist on screen over the top of somebody's real one.
    #[test]
    fn a_database_from_a_newer_omacharts_is_refused_rather_than_opened() {
        let dir = scratch_dir("future");
        let path = dir.join("omacharts.db");

        let store = Store::open_at(&path).unwrap();
        store.add_section(DEFAULT_WATCHLIST, "Mine").unwrap();
        drop(store);

        let ahead = Connection::open(&path).unwrap();
        ahead.pragma_update(None, "user_version", migrations::LATEST + 1).unwrap();
        drop(ahead);

        match Store::open_at(&path) {
            Err(migrations::Error::FromTheFuture { found, known }) => {
                assert_eq!((found, known), (migrations::LATEST + 1, migrations::LATEST));
            }
            other => panic!("expected a refusal, got {:?}", other.map(|_| "a store")),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A market file that cannot be read, or one from a newer build, is set
    /// aside rather than costing anybody their settings.
    #[test]
    fn an_unusable_market_file_is_set_aside_and_settings_survive() {
        let dir = scratch_dir("unusable-market");
        let path = dir.join("omacharts.db");
        let store = Store::open_at(&path).unwrap();
        store.set_setting("keep", "me");
        drop(store);

        for (what, write) in [
            ("garbage", Box::new(|market: &Path| std::fs::write(market, b"not a database").unwrap())
                as Box<dyn Fn(&Path)>),
            ("from the future", Box::new(|market: &Path| {
                let conn = Connection::open(market).unwrap();
                conn.pragma_update(None, "user_version", migrations::MARKET_LATEST + 1).unwrap();
            })),
        ] {
            let market = market_path(&path);
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", market.display()));
            }
            write(&market);
            let store = Store::open_at(&path).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(store.setting("keep").as_deref(), Some("me"), "{what}");
            assert_eq!(store.cached_series(), 0, "{what}");
            assert!(dir.join("market.db.unreadable").exists(), "{what} was not kept");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A settings file from a newer build is refused, and the market file
    /// beside it — newer too, and perfectly good — is left exactly where it
    /// was for the build that wrote it.
    #[test]
    fn a_refused_settings_file_leaves_the_market_file_alone() {
        let dir = scratch_dir("both-newer");
        let path = dir.join("omacharts.db");
        let store = Store::open_at(&path).unwrap();
        store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
        drop(store);
        for (file, version) in [
            ("omacharts.db", migrations::LATEST + 1),
            ("market.db", migrations::MARKET_LATEST + 1),
        ] {
            let conn = Connection::open(dir.join(file)).unwrap();
            conn.pragma_update(None, "user_version", version).unwrap();
        }

        assert!(matches!(
            Store::open_at(&path),
            Err(migrations::Error::FromTheFuture { .. })
        ));
        assert!(!dir.join("market.db.unreadable").exists(), "the cache was set aside");
        let kept: i64 = Connection::open(dir.join("market.db"))
            .unwrap()
            .query_row("SELECT COUNT(*) FROM bar_series", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory of its own for a test that needs files: the market data
    /// file sits beside the settings one, so two tests sharing a directory
    /// would share a cache.
    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("omacharts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_symbol_put_in_one_watchlist_stays_out_of_the_others() {
        let store = Store::memory().unwrap();
        let scratch = store.add_watchlist("Scratch").unwrap();

        store.add_to_root("SPY", None);
        store.add_to_section(store.root_section(scratch), "BTC", None);

        assert_eq!(symbols(&store.watchlist()), vec!["SPY"]);
        assert_eq!(symbols(&store.watchlist_sections(scratch)), vec!["BTC"]);
    }

    /// Every watchlist needs somewhere to put a symbol that is not in a
    /// section, and sharing one would be the same bug as sharing the symbols.
    #[test]
    fn each_watchlist_gets_a_root_of_its_own() {
        let store = Store::memory().unwrap();
        let scratch = store.add_watchlist("Scratch").unwrap();
        assert_eq!(store.root_section(DEFAULT_WATCHLIST), ROOT_SECTION);
        assert_ne!(store.root_section(scratch), ROOT_SECTION);
    }

    #[test]
    fn the_default_watchlist_can_be_renamed_but_not_deleted() {
        let store = Store::memory().unwrap();
        store.rename_watchlist(DEFAULT_WATCHLIST, "Majors");
        store.remove_watchlist(DEFAULT_WATCHLIST);
        assert_eq!(store.watchlists(), vec![(DEFAULT_WATCHLIST, "Majors".to_string())]);
    }

    #[test]
    fn deleting_a_watchlist_takes_its_sections_and_symbols() {
        let store = Store::memory().unwrap();
        let scratch = store.add_watchlist("Scratch").unwrap();
        let section = store.add_section(scratch, "Metals").unwrap();
        store.add_to_section(section, "GC", None);

        store.remove_watchlist(scratch);
        assert!(!store.watchlist_exists(scratch));
        assert!(store.watchlist_sections(scratch).is_empty());
        assert!(store.watchlist().is_empty(), "the default one is untouched and still empty");
    }

    /// What the bar widget reads. Switching the rail to a scratch list is
    /// something you do while looking at the app; the system bar has no
    /// business changing because of it.
    #[test]
    fn the_bar_widget_reads_the_default_watchlist_whatever_else_exists() {
        let store = Store::memory().unwrap();
        store.add_to_root("SPY", None);
        let scratch = store.add_watchlist("Scratch").unwrap();
        store.add_to_section(store.root_section(scratch), "BTC", None);

        assert_eq!(symbols(&store.watchlist()), vec!["SPY"]);
    }

    #[test]
    fn sections_keep_the_order_they_were_made_in() {
        let store = Store::memory().unwrap();
        for name in ["First", "Second", "Third"] {
            store.add_section(DEFAULT_WATCHLIST, name);
        }
        let names: Vec<String> = store.watchlist().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["First", "Second", "Third"]);
    }

    #[test]
    fn adding_the_same_symbol_twice_is_harmless() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "Watchlist").unwrap();
        store.add_to_section(id, "ES", None);
        store.add_to_section(id, "ES", None);
        assert_eq!(store.watchlist()[0].entries.len(), 1);
    }

    #[test]
    fn the_root_cannot_be_removed() {
        let store = Store::memory().unwrap();
        store.add_to_root("ES", None);
        store.remove_section(ROOT_SECTION);
        assert_eq!(store.watchlist()[0].entries.len(), 1, "the root survives");
    }

    #[test]
    fn removing_a_section_takes_its_entries() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "Temp").unwrap();
        store.add_to_section(id, "ES", None);
        store.remove_section(id);
        assert!(store.watchlist().is_empty());
        let count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM watchlist_entries", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn sections_remember_being_collapsed() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "Futures").unwrap();
        assert!(!store.watchlist()[0].collapsed, "new sections start open");

        store.set_section_collapsed(id, true);
        assert!(store.watchlist()[0].collapsed);

        store.set_section_collapsed(id, false);
        assert!(!store.watchlist()[0].collapsed);
    }

    #[test]
    fn sections_can_be_renamed_and_entries_removed() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "Old").unwrap();
        store.add_to_section(id, "ES", None);
        store.add_to_section(id, "NQ", None);
        store.rename_section(id, "New");
        store.remove_from_section(id, "ES", None);

        let list = store.watchlist();
        assert_eq!(list[0].name, "New");
        assert_eq!(list[0].entries.len(), 1);
        assert_eq!(list[0].entries[0].symbol, "NQ");
    }

    #[test]
    fn seeding_only_happens_once() {
        let store = Store::memory().unwrap();
        let defaults: &[(&str, &[&str])] = &[("Indexes", &["GSPC"]), ("Crypto", &["BTC"])];
        store.seed_watchlist_if_empty(defaults);
        store.seed_watchlist_if_empty(defaults);
        assert_eq!(store.watchlist().len(), 2);
    }

    #[test]
    fn entries_can_be_reordered() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "W").unwrap();
        for symbol in ["A", "B", "C"] {
            store.add_to_section(id, symbol, None);
        }
        let entry = |s: &str| Entry { symbol: s.into(), suffix: None };

        // Drag C above A.
        store.move_entry(id, &entry("C"), &entry("A"));
        let order: Vec<String> =
            store.watchlist()[0].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(order, vec!["C", "A", "B"]);

        // And back to the end.
        store.reorder_entries(id, &[entry("A"), entry("B"), entry("C")]);
        let order: Vec<String> =
            store.watchlist()[0].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(order, vec!["A", "B", "C"]);
    }

    #[test]
    fn an_entry_can_move_between_sections() {
        let store = Store::memory().unwrap();
        let a = store.add_section(DEFAULT_WATCHLIST, "A").unwrap();
        let b = store.add_section(DEFAULT_WATCHLIST, "B").unwrap();
        store.add_to_section(a, "ES", None);
        store.add_to_section(a, "NQ", None);
        store.add_to_section(b, "BTC", None);
        let entry = |s: &str| Entry { symbol: s.into(), suffix: None };

        // Dropped onto BTC, so it lands above it.
        store.move_entry_to_section(a, b, &entry("ES"), Some(&entry("BTC")));

        let list = store.watchlist();
        let in_a: Vec<String> = list[0].entries.iter().map(|e| e.symbol.clone()).collect();
        let in_b: Vec<String> = list[1].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(in_a, vec!["NQ"]);
        assert_eq!(in_b, vec!["ES", "BTC"]);
    }

    #[test]
    fn dropping_on_a_section_rather_than_a_row_appends() {
        let store = Store::memory().unwrap();
        let a = store.add_section(DEFAULT_WATCHLIST, "A").unwrap();
        let b = store.add_section(DEFAULT_WATCHLIST, "B").unwrap();
        store.add_to_section(a, "ES", None);
        store.add_to_section(b, "BTC", None);
        store.move_entry_to_section(a, b, &Entry { symbol: "ES".into(), suffix: None }, None);

        let in_b: Vec<String> =
            store.watchlist()[1].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(in_b, vec!["BTC", "ES"]);
    }

    #[test]
    fn moving_within_a_section_still_reorders() {
        let store = Store::memory().unwrap();
        let a = store.add_section(DEFAULT_WATCHLIST, "A").unwrap();
        for symbol in ["X", "Y", "Z"] {
            store.add_to_section(a, symbol, None);
        }
        let entry = |s: &str| Entry { symbol: s.into(), suffix: None };
        store.move_entry_to_section(a, a, &entry("Z"), Some(&entry("X")));
        let order: Vec<String> =
            store.watchlist()[0].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(order, vec!["Z", "X", "Y"]);
    }

    #[test]
    fn moving_onto_an_unknown_target_appends() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "W").unwrap();
        for symbol in ["A", "B"] {
            store.add_to_section(id, symbol, None);
        }
        let entry = |s: &str| Entry { symbol: s.into(), suffix: None };
        store.move_entry(id, &entry("A"), &entry("GONE"));
        let order: Vec<String> =
            store.watchlist()[0].entries.iter().map(|e| e.symbol.clone()).collect();
        assert_eq!(order, vec!["B", "A"]);
    }

    #[test]
    fn moving_something_that_is_not_there_is_a_no_op() {
        let store = Store::memory().unwrap();
        let id = store.add_section(DEFAULT_WATCHLIST, "W").unwrap();
        store.add_to_section(id, "A", None);
        let entry = |s: &str| Entry { symbol: s.into(), suffix: None };
        store.move_entry(id, &entry("ZZ"), &entry("A"));
        assert_eq!(store.watchlist()[0].entries.len(), 1);
    }

    /// Ten series of a thousand bars, a limit set halfway through them, and
    /// the ones fetched longest ago are what goes.
    #[test]
    fn a_cache_over_its_limit_loses_its_oldest_series_first() {
        let store = Store::memory().unwrap();
        let bars: Vec<Bar> = (0..1000).map(|i| bar(i, i as f64)).collect();
        for series in 0..10 {
            store.write_bars(&format!("yahoo:S{series}"), Timeframe::days(1), &bars);
            // write_bars stamps them all in the same second, so the order has
            // to be made explicit or there is nothing to call oldest.
            store
                .conn
                .execute(
                    "UPDATE bar_series SET fetched_at = ?2 WHERE key = ?1",
                    params![format!("yahoo:S{series}"), 1_700_000_000i64 + series],
                )
                .unwrap();
        }

        let full = store.used_bytes();
        let limit = full / 2;
        let swept = crate::cache::evict(&store.conn, limit, &Default::default()).unwrap();

        assert!(swept.dropped > 0, "something had to go to get under {limit}");
        assert!(swept.after <= limit, "{} is still over {limit}", swept.after);
        assert!(
            store.load_bars("yahoo:S0", Timeframe::days(1)).is_empty(),
            "the oldest should have gone first"
        );
        assert_eq!(
            store.load_bars("yahoo:S9", Timeframe::days(1)).len(),
            1000,
            "the newest should still be there"
        );
    }

    /// A day of single trades, `n` of them, kept for `key` as day `day`.
    fn trades(store: &Store, key: &str, day: i64, n: i64) {
        use omacharts_engine::studies::orders::{Aggressor, Print};
        let start = day * 86_400;
        let held = prints::PrintDay {
            tick_size: 0.25,
            upto: (start + 86_400) * 1_000_000_000,
            complete: true,
            prints: (0..n).map(|i| Print::new((start + i) * 1_000_000_000, 1, 1, Aggressor::Buy, false)).collect(),
            source: String::new(),
        };
        store.save_print_day(key, day, &held).unwrap();
    }

    fn kept_days(store: &Store, key: &str) -> Vec<i64> {
        let mut statement = store.conn.prepare("SELECT day FROM print_days WHERE key = ?1 ORDER BY day").unwrap();
        statement.query_map([key], |row| row.get(0)).unwrap().flatten().collect()
    }

    /// Single trades are most of what a futures cache holds. A sweep that
    /// could not drop them never got under its limit, and dropped every
    /// series and ladder day it could on every sweep instead.
    #[test]
    fn trade_days_are_dropped_oldest_first_like_ladder_days() {
        let store = Store::memory().unwrap();
        for day in 20_000..20_010 {
            trades(&store, "fake:ES", day, 20_000);
        }
        store.write_bars("yahoo:SPY", Timeframe::days(1), &[bar(100, 1.0)]);
        let limit = store.used_bytes() / 2;
        let swept = crate::cache::evict(&store.conn, limit, &Default::default()).unwrap();
        assert!(swept.after <= limit, "{} is still over {limit}", swept.after);
        let kept = kept_days(&store, "fake:ES");
        assert!(!kept.is_empty() && kept.len() < 10, "{kept:?}");
        assert_eq!(kept.last(), Some(&20_009), "the newest day went: {kept:?}");
        assert!(kept.windows(2).all(|pair| pair[1] == pair[0] + 1), "a hole punched in the middle: {kept:?}");
    }

    /// What the open charts draw is never dropped: a sweep that cannot get
    /// under its limit without it stops short, and the next one, finding
    /// the same, drops nothing — rather than dropping it for the charts to
    /// fetch straight back, sweep after sweep.
    #[test]
    fn what_the_open_charts_draw_is_never_dropped_however_far_over() {
        let store = Store::memory().unwrap();
        for day in 20_000..20_010 {
            trades(&store, "fake:ES", day, 20_000);
            trades(&store, "fake:NQ", day, 2_000);
        }
        let bars: Vec<Bar> = (0..1000).map(|i| bar(i, i as f64)).collect();
        store.write_bars("fake:ES", Timeframe::minutes(1), &bars);
        store.write_bars("yahoo:SPY", Timeframe::days(1), &bars);
        let in_use = crate::cache::InUse {
            series: vec![("fake:ES".into(), Timeframe::minutes(1).key())],
            // The chart's first bar is in day 20,004: from it on.
            days: vec![("fake:ES".into(), 20_004 * 86_400 + 600)],
        };
        let swept = crate::cache::evict(&store.conn, 1, &in_use).unwrap();
        assert!(swept.dropped > 0);
        assert_eq!(kept_days(&store, "fake:ES"), (20_004..20_010).collect::<Vec<_>>(), "the chart's days went");
        assert!(kept_days(&store, "fake:NQ").is_empty(), "nothing draws these");
        assert_eq!(store.load_bars("fake:ES", Timeframe::minutes(1)).len(), 1000, "the chart's bars went");
        assert!(store.load_bars("yahoo:SPY", Timeframe::days(1)).is_empty());

        let again = crate::cache::evict(&store.conn, 1, &in_use).unwrap();
        assert_eq!(again.dropped, 0, "the next sweep dropped what the charts draw");
    }

    /// Unlimited keeps everything ever fetched.
    #[test]
    fn an_unlimited_cache_drops_nothing() {
        let store = Store::memory().unwrap();
        trades(&store, "fake:ES", 20_000, 20_000);
        let swept = crate::cache::evict(&store.conn, crate::cache::UNLIMITED, &Default::default()).unwrap();
        assert_eq!(swept.dropped, 0);
        assert_eq!(kept_days(&store, "fake:ES"), vec![20_000]);
    }

    /// Bars one Rithmic login fetched are there for another: the store keeps
    /// the market's data once, whichever login asked for it.
    #[test]
    fn what_one_login_fetched_another_reads_without_asking() {
        let store = Store::memory().unwrap();
        store.write_bars("rithmic@first:ESZ6", Timeframe::days(1), &[bar(100, 1.0)]);
        assert_eq!(store.load_bars("rithmic@second:ESZ6", Timeframe::days(1)).len(), 1);
        assert_eq!(store.cached_series(), 1);
        assert_eq!(market_key("rithmic@first:ESZ6"), "rithmic:ESZ6");
        assert_eq!(market_key("yahoo:ES=F"), "yahoo:ES=F");
    }

    /// The usual case: a cache nowhere near its limit is left alone, and
    /// nothing is read or rewritten to find that out.
    #[test]
    fn a_cache_under_its_limit_is_left_alone() {
        let store = Store::memory().unwrap();
        store.write_bars("yahoo:ES=F", Timeframe::days(1), &[bar(100, 1.0)]);

        let swept = crate::cache::evict(&store.conn, 1024 * 1024 * 1024, &Default::default()).unwrap();
        assert_eq!(swept.dropped, 0);
        assert_eq!(swept.before, swept.after);
        assert_eq!(store.cached_series(), 1);
    }

    /// Six hours between sweeps, so a launch is never held up by work that
    /// was done this morning.
    #[test]
    fn a_sweep_waits_out_its_cadence_but_a_fresh_database_does_not() {
        let store = Store::memory().unwrap();
        assert!(store.cache_sweep_due(), "nothing has ever swept this one");

        let now = chrono::Utc::now().timestamp();
        store.set_setting(crate::cache::SETTING_SWEPT_AT, &now.to_string());
        assert!(!store.cache_sweep_due(), "swept just now");

        store.set_setting(
            crate::cache::SETTING_SWEPT_AT,
            &(now - crate::cache::CADENCE - 1).to_string(),
        );
        assert!(store.cache_sweep_due(), "swept longer ago than the cadence");
    }

    /// The limit is a number people choose from a short list, and a database
    /// that has never been asked still has to answer.
    #[test]
    fn the_cache_limit_falls_back_to_a_gigabyte() {
        let store = Store::memory().unwrap();
        assert_eq!(store.cache_limit(), crate::cache::DEFAULT_LIMIT);

        store.set_cache_limit(512 * 1024 * 1024);
        assert_eq!(store.cache_limit(), 512 * 1024 * 1024);

        // Nonsense in the settings table is not a reason to have no limit.
        store.set_setting(crate::cache::SETTING_LIMIT, "nonsense");
        assert_eq!(store.cache_limit(), crate::cache::DEFAULT_LIMIT);

        // Asking for none is.
        store.set_cache_limit(crate::cache::UNLIMITED);
        assert_eq!(store.setting(crate::cache::SETTING_LIMIT).as_deref(), Some("unlimited"));
        assert_eq!(store.cache_limit(), crate::cache::UNLIMITED);
    }

    /// The settings file started afresh — restored, moved aside, or never
    /// copied over — beside the market file that was always there: the
    /// cache is the same cache, and nothing in it is fetched again.
    #[test]
    fn a_fresh_settings_file_keeps_the_market_file_beside_it() {
        let dir = scratch_dir("fresh-settings");
        let file = dir.join("omacharts.db");
        {
            let store = Store::open_at(&file).unwrap();
            store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
        }
        for leftover in ["omacharts.db", "omacharts.db-wal", "omacharts.db-shm"] {
            let _ = std::fs::remove_file(dir.join(leftover));
        }
        let store = Store::open_at(&file).unwrap();
        assert_eq!(store.cached_series(), 1, "the bars beside a new settings file were thrown away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cache_written_by_an_older_version_is_discarded_once() {
        let dir = scratch_dir("cache");
        let file = dir.join("omacharts.db");

        {
            let store = Store::open_at(&file).unwrap();
            store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
            store.set_setting("keep", "me");
            // Pretend it was written before the fix.
            store
                .conn
                .execute("UPDATE market.meta SET value = '1' WHERE key = 'cache_version'", [])
                .unwrap();
        }

        let store = Store::open_at(&file).unwrap();
        assert_eq!(store.cached_series(), 0, "stale bars are dropped");
        assert_eq!(store.setting("keep").as_deref(), Some("me"), "settings survive");

        // And a second open does not drop anything again.
        store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
        drop(store);
        let store = Store::open_at(&file).unwrap();
        assert_eq!(store.cached_series(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }


    /// The app writes "1" and "0", but `omacharts config set <key> false` puts
    /// a word there, and a reader that understood only the digits treated it
    /// as unset — so the command appeared to do nothing at all.
    #[test]
    fn a_flag_is_read_the_way_people_write_one() {
        let store = Store::memory().unwrap();
        for yes in ["1", "true", "TRUE", "yes", "on", " true "] {
            store.set_setting("flag", yes);
            assert!(store.setting_bool("flag", false), "{yes:?} should read as true");
        }
        for no in ["0", "false", "False", "no", "off"] {
            store.set_setting("flag", no);
            assert!(!store.setting_bool("flag", true), "{no:?} should read as false");
        }

        // Anything else is not an answer, so the default stands.
        store.set_setting("flag", "maybe");
        assert!(store.setting_bool("flag", true));
        assert!(!store.setting_bool("flag", false));
        assert!(store.setting_bool("never set", true));
    }

    /// A fresh install opens on an empty chart. Volume was the default here
    /// when it was drawn unconditionally, which made the very first chart
    /// arrive carrying an indicator nobody had added.
    #[test]
    fn a_chart_nobody_has_configured_carries_nothing() {
        use omacharts_engine::IndicatorKind;
        let store = Store::memory().unwrap();
        assert!(store.indicators().is_empty(), "a fresh chart came with indicators on it");

        // And what somebody did add comes back.
        store.set_indicators(&[Indicator::new(1, IndicatorKind::Volume)]);
        assert_eq!(store.indicators().len(), 1);
    }

    #[test]
    fn indicators_round_trip() {
        use omacharts_engine::IndicatorKind;
        let store = Store::memory().unwrap();

        let set = vec![Indicator::new(1, IndicatorKind::Sma), Indicator::new(2, IndicatorKind::Vwap)];
        store.set_indicators(&set);
        assert_eq!(store.indicators(), set);

        store.set_indicators(&[]);
        assert!(store.indicators().is_empty());
    }

    #[test]
    fn drawings_belong_to_a_symbol_and_survive_a_round_trip() {
        use omacharts_engine::{Anchor, DrawingKind};
        let store = Store::memory().unwrap();
        assert!(store.drawings("AAPL", None).is_empty(), "a fresh symbol came with drawings");

        let mut line = Drawing::new(DrawingKind::Line, Anchor::new(100, 1.0), Anchor::new(200, 2.0));
        line.id = store.add_drawing("AAPL", None, &line).unwrap();
        let mut rect = Drawing::new(DrawingKind::Rect, Anchor::new(300, 3.0), Anchor::new(400, 4.0));
        rect.follow(4);
        rect.id = store.add_drawing("AAPL", None, &rect).unwrap();
        assert_ne!(line.id, rect.id);
        assert_eq!(store.drawings("AAPL", None), vec![line.clone(), rect.clone()]);

        // Another symbol, and the same symbol on another exchange, are other
        // charts.
        assert!(store.drawings("NVDA", None).is_empty());
        assert!(store.drawings("AAPL", Some("L")).is_empty());

        line.to = Anchor::new(250, 2.5);
        store.update_drawing(&line);
        assert_eq!(store.drawings("AAPL", None)[0].to, Anchor::new(250, 2.5));

        store.remove_drawing(line.id);
        assert_eq!(store.drawings("AAPL", None), vec![rect]);
        store.clear_drawings("AAPL", None);
        assert!(store.drawings("AAPL", None).is_empty());
    }

    #[test]
    fn a_drawing_that_was_never_added_is_not_written_by_an_update() {
        use omacharts_engine::{Anchor, DrawingKind};
        let store = Store::memory().unwrap();
        let unsaved = Drawing::new(DrawingKind::Line, Anchor::new(1, 1.0), Anchor::new(2, 2.0));
        store.update_drawing(&unsaved);
        assert!(store.drawings("AAPL", None).is_empty());
    }

    /// Shading used to be held between 0.02 and 0.6, so the figures worth
    /// checking are the ones the old range refused. Nothing clamps on the way
    /// out — the band that comes back is the band that went in.
    #[test]
    fn band_shading_round_trips_at_either_end() {
        use omacharts_engine::{IndicatorKind, Params};
        let store = Store::memory().unwrap();

        for wanted in [0.0, 1.0] {
            let mut vwap = Indicator::new(1, IndicatorKind::Vwap);
            if let Params::Vwap { bands, .. } = &mut vwap.params {
                for band in bands.iter_mut() {
                    band.fill_alpha = Some(wanted);
                }
            }
            store.set_indicators(&[vwap.clone()]);

            let back = store.indicators();
            assert_eq!(back, vec![vwap]);
            let Params::Vwap { bands, .. } = &back[0].params else { panic!("not a vwap") };
            assert!(bands.iter().all(|b| b.alpha() == wanted), "{wanted} came back changed");
        }
    }

    #[test]
    fn an_unreadable_indicator_list_is_ignored_rather_than_fatal() {
        let store = Store::memory().unwrap();
        store.set_setting("indicators", "{ this is not json");
        assert!(store.indicators().is_empty());
    }

    /// Left out of a batch: remembered as asked, with nothing to show, so the
    /// next refresh fetches its bars rather than the same batch again. Closes
    /// from an earlier batch go with it: under a fresh stamp they would pass
    /// for current, and never be asked for again.
    #[test]
    fn a_symbol_left_out_of_a_batch_is_asked_and_has_no_closes() {
        let store = Store::memory().unwrap();
        let closes = omacharts_engine::Closes {
            symbol: "AAPL".into(), last: 2.0, previous: 1.0, at: 86_400, previous_at: 0,
        };
        store.write_closes("yahoo:AAPL", &closes);
        store.mark_closes_asked("yahoo:AAPL");
        assert_eq!(store.load_closes("yahoo:AAPL"), None, "yesterday's closes are not today's");
        assert!(store.closes_fetched_at("yahoo:AAPL").is_some());
    }

    #[test]
    fn settings_round_trip() {
        let store = Store::memory().unwrap();
        assert_eq!(store.setting("missing"), None);
        assert!(store.setting_bool("auto", true));
        store.set_setting_bool("auto", false);
        assert!(!store.setting_bool("auto", true));
    }

    #[test]
    fn saved_themes_round_trip_and_delete() {
        let store = Store::memory().unwrap();
        let mine = omacharts_engine::theme::builtin_themes()[0].duplicate("mine", "Mine");
        store.save_theme(&mine);
        assert_eq!(store.custom_themes(), vec![mine.clone()]);
        store.delete_theme("mine");
        assert!(store.custom_themes().is_empty());
    }

    #[test]
    fn an_empty_write_removes_the_series() {
        let store = Store::memory().unwrap();
        store.write_bars("k", Timeframe::days(1), &[bar(100, 1.0)]);
        store.write_bars("k", Timeframe::days(1), &[]);
        assert!(store.coverage("k", Timeframe::days(1)).is_none());
    }
}

