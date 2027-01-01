//! The command line.
//!
//! Everything the window can do, this can do — that is the contract, and
//! `AGENTS.md` states it as one. A feature that cannot be driven from a
//! terminal is a feature somebody has to click, which rules out scripting it
//! and rules out an agent doing it at all.
//!
//! Two things follow from that and shape the whole module.
//!
//! The first is that a command has to take effect in a window that is already
//! open. GTK hands a second invocation's arguments to the instance already
//! running, so that instance is the one that executes it — the terminal gets
//! the output and the exit status back across the same hand-off. Nothing
//! polls and nothing watches a file: the app is told, and it refreshes the
//! part that changed.
//!
//! The second is that output is built rather than printed. The same code runs
//! in a process with a real stdout and in a window answering for somebody
//! else's terminal, so an [`Outcome`] is returned and whoever called decides
//! where it goes.

use std::rc::Rc;

use omacharts_engine::providers;
use chrono::NaiveDate;
use omacharts_engine::exchanges::Schedule;
use omacharts_engine::{Instrument, Provider, SearchIndex, Timeframe};

use crate::loader::{Listing, Loader, Request, BACKFILL};
use crate::store::{Store, ROOT_SECTION};

pub mod aside;
pub mod charts;
pub mod completions;
pub mod context;
pub mod desks;
pub mod exec;
pub mod parser;
pub mod skill;
pub mod spec;
pub mod trading;
pub mod transfer;
pub mod windows;

/// What the shell is told. Documented in `doc/cli.md` and in the JSON
/// surface, because an agent cannot read a message — only this.
pub const EXIT_OK: u8 = 0;
/// Something went wrong that none of the others describe.
pub const EXIT_ERROR: u8 = 1;
/// The command was not spelled in a way the parser accepts.
pub const EXIT_USAGE: u8 = 2;
/// The watchlist, section, chartbook, chart or symbol named does not exist.
pub const EXIT_NOT_FOUND: u8 = 3;
/// The name given fits more than one thing; say which with `id:N`.
pub const EXIT_AMBIGUOUS: u8 = 4;
/// Understood, and refused: deleting the last chartbook, or the one
/// watchlist that cannot be deleted.
pub const EXIT_REFUSED: u8 = 5;
/// The command meant "the chart I am looking at", and nothing is open to be
/// looking at. Its own code because the fix is different from every other
/// failure: start the app, or name a chart.
pub const EXIT_NO_WINDOW: u8 = 6;
/// The command hit a bug in Omacharts and was abandoned part-way.
///
/// Its own code because it means something no other code does: nothing is
/// wrong with the command, and running it again will do the same thing. Worth
/// reporting, and worth a caller treating differently from a refusal.
pub const EXIT_BUG: u8 = 7;

pub const EXIT_CODES: &[(u8, &str)] = &[
    (EXIT_OK, "the command did what it says"),
    (EXIT_ERROR, "something went wrong that none of the others describe"),
    (EXIT_USAGE, "the command was not spelled in a way the parser accepts"),
    (EXIT_NOT_FOUND, "what was named does not exist"),
    (EXIT_AMBIGUOUS, "the name fits more than one thing; say which with id:N"),
    (EXIT_REFUSED, "understood, and refused"),
    (EXIT_NO_WINDOW, "the command meant the chart you are looking at, and no window is open"),
    (EXIT_BUG, "the command hit a bug in Omacharts and did not finish"),
];

/// A command that could not be carried out, and why.
#[derive(Debug)]
pub struct Fault {
    pub code: u8,
    pub message: String,
}

impl Fault {
    pub fn new(code: u8, message: String) -> Fault {
        Fault { code, message }
    }
    pub fn usage(message: String) -> Fault {
        Fault { code: EXIT_USAGE, message }
    }
    pub fn not_found(message: String) -> Fault {
        Fault { code: EXIT_NOT_FOUND, message }
    }
    pub fn ambiguous(message: String) -> Fault {
        Fault { code: EXIT_AMBIGUOUS, message }
    }
    pub fn refused(message: String) -> Fault {
        Fault { code: EXIT_REFUSED, message }
    }
    /// Nothing is open, so there is no "the one I am looking at".
    ///
    /// Never answered from what was stored when the window last closed: an
    /// agent cannot tell last week's arrangement from this one, and would act
    /// on it.
    pub fn no_window(what: &str) -> Fault {
        Fault {
            code: EXIT_NO_WINDOW,
            message: format!(
                "no window is open, so there is no {what} to act on; \
                 name one, or start Omacharts"
            ),
        }
    }
}

/// A file named on the command line, made absolute where it was typed.
///
/// With a window open, the command runs in the window's process, whose
/// working directory is not the terminal's; `backup restore ./omacharts.db`
/// has to mean the file beside the person typing it, the way any command
/// would. So the path is settled here, before it travels. A name that is not
/// a file here is left alone: `backup restore settings-20261021-140307` names
/// a backup.
///
/// Wherever the command sits, since the line handed to a window still has the
/// launch options in front of it.
pub fn caller_paths(mut args: Vec<String>) -> Vec<String> {
    let at = args.windows(2).position(|pair| pair[0] == "backup" && pair[1] == "restore");
    if let Some(named) = at.and_then(|at| args.get_mut(at + 2)) {
        let path = std::path::Path::new(named.as_str());
        if !path.is_absolute() && path.is_file() {
            if let Ok(full) = std::path::absolute(path) {
                *named = full.to_string_lossy().into_owned();
            }
        }
    }
    args
}

/// Whoever typed the command, for what a command reads from them rather than
/// from the database: a file they named, or what they piped in.
///
/// A command inside the window runs in another process from the terminal that
/// typed it, with another working directory and no stdin of its own. Reading
/// `./watchlists.json` there would read the window's file, not theirs.
pub trait Caller {
    /// The text of `path` as the caller means it: relative to where they
    /// were, or their stdin for `-`.
    fn read(&self, path: &str) -> Result<String, Fault>;

    /// The home directory a command that writes outside the database writes
    /// under — `plugin install` and `uninstall` edit the shell's configuration
    /// there. Whoever is running, unless a test says otherwise.
    fn home(&self) -> std::path::PathBuf {
        crate::store::home()
    }

    /// Where a command that answers later, or keeps answering, writes: the
    /// terminal that typed it, held open until it is let go. Only a window
    /// has one to give: with no window nothing waits for anything.
    fn sink(&self) -> Option<std::rc::Rc<dyn Sink>> {
        None
    }
}

/// A terminal a command keeps writing to after it has returned: `trading
/// watch` and `trading wait`. It stays open until [`Sink::end`], or until it
/// is dropped.
pub trait Sink {
    /// Write `text` to it, as it is.
    fn say(&self, text: &str);
    /// The command is done, with this exit code: the terminal gets its
    /// prompt back once the last hold on it is let go.
    fn end(&self, code: u8);
}

/// This process, which is the caller whenever there is no window.
pub struct Here;

impl Caller for Here {
    fn read(&self, path: &str) -> Result<String, Fault> {
        use std::io::Read;
        let mut text = String::new();
        let read = match path {
            "-" => std::io::stdin().read_to_string(&mut text).map(|_| text),
            path => std::fs::read_to_string(path),
        };
        read.map_err(|error| unreadable(path, error))
    }
}

/// A file that could not be read, said the same way wherever it was read.
pub fn unreadable(path: &str, error: impl std::fmt::Display) -> Fault {
    match path {
        "-" => Fault::new(EXIT_ERROR, format!("could not read stdin: {error}")),
        path => Fault::not_found(format!("could not read {path:?}: {error}")),
    }
}

/// A `-` asking for stdin when stdin is the terminal itself.
///
/// Checked in the process that was typed in, before anything is handed on:
/// the window can read a caller's stdin but cannot tell a pipe from a
/// keyboard, and a read from a keyboard waits for an end of input that never
/// comes — on the window's own main loop, so the whole app with it.
pub fn stdin_is_not_piped(args: &[String]) -> Option<Outcome> {
    use std::io::IsTerminal;
    (is_command(args) && args.iter().any(|arg| arg == "-") && std::io::stdin().is_terminal())
        .then(|| {
            Outcome::failed(Fault::usage(
                "`-` reads what is piped in, and nothing is; pipe a file in with `< FILE`".into(),
            ))
        })
}

/// What a command produced, kept apart from where it is written.
///
/// A command runs either in a short-lived process of its own or inside the
/// window, answering a terminal in another process entirely. Returning the
/// text rather than printing it is what lets one implementation serve both.
#[derive(Default)]
pub struct Outcome {
    pub code: u8,
    pub out: String,
    pub err: String,
}

impl Outcome {
    pub fn ok(out: String) -> Outcome {
        Outcome { code: EXIT_OK, out, err: String::new() }
    }
    pub fn failed(fault: Fault) -> Outcome {
        Outcome {
            code: fault.code,
            out: String::new(),
            err: format!("omacharts: {}\n", fault.message),
        }
    }
}

/// What a zoom, or a step back from one, left on the focused chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Zoomed {
    /// The chart, named back as every command names it.
    pub chart: String,
    /// Whether the view changed: false for a step back with none to take,
    /// or a zoom on a chart with no bars.
    pub changed: bool,
    /// The first and last moments in view and the prices at the bottom and
    /// top of the scale, after.
    pub view: Option<(i64, i64, f64, f64)>,
    /// How many zooms are left to step back through.
    pub back: usize,
}

/// What `chart zoom` asks of the focused chart: the bars from one moment to
/// another and, given them, the prices at the bottom and top of the scale.
/// Passed as an `Option`, where `None` is a step back.
pub type ZoomSpan = (i64, i64, Option<(f64, f64)>);

/// The window, to a command typed in a terminal.
///
/// Three methods, and all three exist because of one thing: the arrangement
/// of charts is held in memory and written out on a debounce, so a command
/// that read the stored copy would see what was true a moment ago, and one
/// that wrote it would be overwritten by the next save.
///
/// So the window flushes before a command reads, and reloads after one
/// writes. Everything else — watchlists, sections, settings — is rows, which
/// a command can change directly; the window only has to be told to show them
/// again.
pub trait Live {
    /// Write the arrangement out now, so a command about to read or change it
    /// sees what is on screen.
    fn flush_workspace(&self);
    /// Write every window's arrangement out now, for a command that reads
    /// them all.
    fn flush_every_workspace(&self) {
        self.flush_workspace();
    }
    /// Which window this is, among those written down: see
    /// [`crate::windows`]. Nothing for a stand-in that is none.
    fn window_id(&self) -> Option<crate::windows::Id> {
        None
    }
    /// What this window is called, as its title bar says.
    fn window_title(&self) -> Option<String> {
        None
    }
    /// How many windows are open.
    fn window_count(&self) -> usize {
        1
    }
    /// Every window open, in the order they were opened.
    fn windows(&self) -> Vec<WindowInfo> {
        Vec::new()
    }
    /// Open a copy of this window, as New window does: its id and title.
    fn new_window(&self) -> Result<crate::windows::Named, Fault> {
        Err(Fault::no_window("window"))
    }
    /// Close window `id` and forget it, as Close window does.
    fn close_window(&self, _id: crate::windows::Id) -> Result<(), Fault> {
        Err(Fault::no_window("window"))
    }
    /// Raise window `id`.
    fn focus_window(&self, _id: crate::windows::Id) -> Result<(), Fault> {
        Err(Fault::no_window("window"))
    }
    /// Give this window `title` as its own, as Rename window… does, or with
    /// `None` name it after its symbol again; what it is called now.
    fn rename_window(&self, _title: Option<&str>) -> Option<String> {
        None
    }
    /// Change this window's desks, by `change`, which is handed the window
    /// as it is written down and says whether it changed anything: see
    /// [`crate::desks`]. Whether it did.
    fn change_desks(&self, _change: &mut dyn FnMut(&mut serde_json::Value) -> bool) -> bool {
        false
    }
    /// Bring back the desk closed last, as Ctrl+Z does. Its id, or `None`
    /// with none closed since the window opened.
    fn reopen_desk(&self) -> Option<crate::desks::Id> {
        None
    }
    /// A command changed a desk this window is not showing, with `--desk`:
    /// draw its tab again. With `on_screen`, the desk on screen changed with
    /// it, and is read again. Nothing to do without a window.
    fn desks_changed(&self, _on_screen: bool) {}
    /// The feed order stored before the one a command just stored.
    fn feed_order_before(&self) -> Vec<String> {
        Vec::new()
    }
    /// The feed order now stored was chosen for a desk not on screen: every
    /// window keeps the one it charts from.
    fn keep_feeds(&self) {}
    /// The default account was `was` until one was chosen for a desk not on
    /// screen: every window that traded in it still does.
    fn keep_account(&self, _was: &str) {}
    /// What is selected on chart `pane` of the chartbook on screen: held by
    /// the window and nowhere else, so nothing without one.
    fn selection(&self, _pane: u32) -> Option<Selection> {
        None
    }
    /// The focused chart's clock, used to read ruler anchors as the chart reads time.
    fn measurement_zone(&self) -> chrono_tz::Tz { chrono_tz::UTC }

    /// Show or clear a temporary ruler on the focused chart, using its live bars.
    fn measure(
        &self,
        _anchors: Option<(omacharts_engine::Anchor, omacharts_engine::Anchor)>,
    ) -> Result<(String, Option<omacharts_engine::measurement::Measurement>), Fault> {
        Err(Fault::no_window("focused chart"))
    }

    /// Zoom the focused chart to the bars from one moment to another, the
    /// price scale held at `prices` when given, or with `None` step back to
    /// the view before its last zoom. Held by the chart on screen only.
    fn zoom(&self, _span: Option<ZoomSpan>) -> Result<Zoomed, Fault> {
        Err(Fault::no_window("focused chart"))
    }

    /// Merge the focused chart's volume profile holding `ts` into the one
    /// before it, or split the composite holding it. Only the window knows
    /// where a period begins, from its bars.
    fn profile(&self, _id: Option<u32>, _ts: i64, _merge: bool) -> Result<String, Fault> {
        Err(Fault::no_window("focused chart"))
    }

    /// Expand the focused chart's market profile holding `ts`, its TPOs
    /// laid out over time, or collapse it back into a stack.
    fn expand_profile(&self, _id: Option<u32>, _ts: i64, _expand: bool) -> Result<String, Fault> {
        Err(Fault::no_window("focused chart"))
    }

    /// The focused chart's volume profiles, each with whether it is on
    /// screen, and the chart they are on.
    fn profiles(&self, _id: Option<u32>) -> Result<(String, Vec<(omacharts_engine::indicators::Profile, bool)>), Fault> {
        Err(Fault::no_window("focused chart"))
    }

    /// The focused chart's volume or market profile study as it is drawn:
    /// [`Live::profiles`], with a market profile's TPOs and the profiles it
    /// is drawn as one pair with. Without a window's own, the profiles
    /// alone, as a volume profile's.
    fn profile_listing(&self, id: Option<u32>) -> Result<ProfileListing, Fault> {
        let (chart, profiles) = self.profiles(id)?;
        Ok(ProfileListing {
            chart,
            indicator: id,
            market: None,
            partners: Vec::new(),
            profiles: profiles
                .into_iter()
                .map(|(profile, visible)| ListedProfile { profile, visible, tpo: None, paired: Vec::new() })
                .collect(),
        })
    }

    /// Read the arrangement back and rebuild from it.
    fn reload_workspace(&self);
    /// Read back the arrangements of windows `ids`, other than this one,
    /// after a template a command changed reached them:
    /// with `indicators`, only indicators changed, drawn again in place.
    /// Nothing to do without a window.
    fn refresh_windows(&self, _ids: &[crate::windows::Id], _indicators: bool) {}
    /// Read every window's arrangement back, after a command replaced them
    /// all: a backup put back.
    fn reload_every_workspace(&self) {
        self.reload_workspace();
    }
    /// Read the arrangement back after a command changed only indicators,
    /// a chart's or a template's, and draw them on the charts on screen
    /// as a change in their settings is drawn, rebuilding nothing. Without
    /// a window of its own to say so, the same as [`Live::reload_workspace`].
    fn adopt_indicators(&self) {
        self.reload_workspace();
    }
    /// Draw the rail again, after a command changed a watchlist.
    fn reload_watchlists(&self);
    /// Re-read the theme and bar scheme, and repaint.
    fn adopt_theming(&self);
    /// Chart from the feeds each window charts from, as the settings now
    /// have them, in every window: what a login or a feed set up changes.
    /// Nothing to do without a window.
    fn adopt_feed(&self) {}
    /// This window charts from the order the settings now name, which a
    /// command has just chosen for it, and every other window from the one
    /// it charted from. Nothing to do without a window.
    fn adopt_feed_order(&self) {
        self.adopt_feed();
    }
    /// This window trades in `account`, by its key, which is the default
    /// for new windows now too; every other window keeps the account it
    /// trades in. Nothing to do without a window: see
    /// [`crate::windows::choose_account`].
    fn choose_account(&self, _account: &str) {}
    /// Show the header the settings now name on every chart on screen.
    /// Nothing to do without a window.
    fn adopt_header(&self) {}
    /// Draw every chart on screen in the time zone and the time format the
    /// settings now name. Nothing to do without a window.
    fn adopt_clock(&self) {}
    /// Zoom every chart at the sensitivity the settings now name. Nothing to
    /// do without a window.
    fn adopt_zoom(&self) {}
    /// Put the preset resolutions the settings now list on every chart's
    /// strip. Nothing to do without a window.
    fn adopt_timeframes(&self) {}
    /// Write every chart's P&L as the settings now say, money or R.
    /// Nothing to do without a window.
    fn adopt_pnl(&self) {}
    /// Put in or take out what the feature flags now switch, in place.
    /// Nothing to do without a window.
    fn adopt_features(&self) {}
    /// Make `symbol` this window's, as a click in its sidebar does: every
    /// linked chart in the window shows it, the ones on screen charted at
    /// once. How many charts moved; nothing without a window, which leaves
    /// it to the command to write down.
    fn set_window_symbol(&self, _instrument: &omacharts_engine::Instrument) -> Option<usize> {
        None
    }
    /// Show or hide the open chartbook's sidebar as its corner button does,
    /// which is also what remembers it with the chartbook. Nothing to do
    /// without a window.
    fn show_sidebar(&self, _shown: bool) {}
    /// Put the drawing tools out or away as Ctrl+Shift+D does, which is also
    /// what remembers it. Nothing to do without a window.
    fn show_drawing_tools(&self, _shown: bool) {}

    /// Save a picture of the focused chart, or of the whole open chartbook.
    ///
    /// The one chart verb that cannot be answered without a window at all, not
    /// even from a selector: a screenshot is pixels, and a stored arrangement
    /// has none. Answers with what it photographed and where it went, because
    /// an implicit target has to be named back.
    fn screenshot(
        &self,
        whole_book: bool,
        into: Option<&std::path::Path>,
        clipboard: bool,
    ) -> Result<(String, std::path::PathBuf), Fault>;
    /// Queue a paced background fetch of these instruments' daily bars, and
    /// return immediately.
    ///
    /// This is the whole reason the trait exists for anything but redrawing:
    /// a command running inside the window runs *on its main loop*, so a
    /// command that fetches freezes the app for as long as the provider's
    /// pacing takes. The window already owns a loader thread that fetches
    /// nearest-wanted-first and shares one throttle across every request it
    /// has ever made, which is strictly the better place to do it.
    fn warm(&self, instruments: &[Instrument]);
    /// Queue batches of closes on the window's loader, the same bargain as
    /// [`Self::warm`] for the rows a batch can cover.
    fn warm_closes(&self, batches: Vec<Vec<Listing>>);
    /// The window's symbol index, if it already names every listing.
    ///
    /// Same bargain as `warm`: the window has spent the milliseconds once, so
    /// a command on its main loop borrows the result instead of spending them
    /// again on every tick of a bar widget's timer.
    ///
    /// `None` while the window is still showing the curated half, a few
    /// hundred milliseconds after it opens. A caller that needs the whole
    /// catalogue has to build one then, and had better say so.
    fn symbols(&self) -> Option<Rc<SearchIndex>>;

    /// A symbol a feed confirmed that no listing has: searchable in the
    /// window from now on, so a chart a command just set to it can be
    /// restored. Nothing to do without a window.
    fn learned(&self, _instrument: &Instrument) {}

    /// Read the US listings from disk again and search them: the window's
    /// half of `symbol refresh`. Whether there was a window to do it.
    fn reload_listings(&self) -> bool {
        false
    }

    /// Lay the focused chart across `range`, at `resolution` when one is
    /// given, and say which chart that was. Held by the chart on screen and
    /// not stored, so without a window there is nothing to set.
    fn show_range(
        &self,
        _range: omacharts_engine::Range,
        _resolution: Option<omacharts_engine::Timeframe>,
    ) -> Result<String, Fault> {
        Err(Fault::new(EXIT_NO_WINDOW, "no window is open, and chart range acts on the chart on screen".into()))
    }

    /// What the window holds a stream subscription to, for a provider that
    /// streams. Empty for one that does not, and with no window at all.
    fn streaming(&self) -> Vec<crate::live::Report> {
        Vec::new()
    }

    /// Trading as the window has it: the logins, their accounts and the
    /// book its sessions keep, and how each login stands, by id. None with
    /// no window, where nothing is signed in.
    fn trading_view(&self) -> Option<(crate::trading::View, Vec<(String, crate::trading::Standing)>)> {
        None
    }
    /// The trading services a login can be added for, by id and label.
    fn trading_services(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// Open the sign-in dialog for a new login of `service` in the window.
    fn add_login(&self, _service: &str) -> Result<(), Fault> {
        Err(trading::no_window())
    }
    /// Sign the login `id` in with its saved password; true when it has
    /// none and its dialog opened for one instead.
    fn sign_in_login(&self, _id: &str) -> Result<bool, Fault> {
        Err(trading::no_window())
    }
    /// End the login `id`'s session, before it is signed out or removed.
    fn end_session(&self, _id: &str) {}
    /// Ask every signed-in login for its accounts again, and what they
    /// hold, as the Trading panel's sync does: the logins asked, by name.
    fn sync_accounts(&self) -> Result<Vec<String>, Fault> {
        Err(trading::no_window())
    }
    /// Read Trading again after a command changed it in the store: the
    /// logins, the default account, the quantities, the order labels.
    fn adopt_trading(&self) {}
    /// Carry out `act` on an account, as the chart or the Trading panel
    /// would, and say what was said doing it.
    fn trade(&self, _act: trading::Act) -> Result<trading::Said, Fault> {
        Err(trading::no_window())
    }
    /// What an agent trading from the command line asks of the window:
    /// a snapshot, a wait, a stream of events, a price alert.
    fn agent(&self, _ask: trading::Ask) -> Result<String, Fault> {
        Err(trading::no_window())
    }
    /// Chart `chart` on screen in numbers: its last `last` bars, its
    /// indicators' latest values and its levels.
    fn read_chart(
        &self,
        _chart: u32,
        _last: usize,
    ) -> Result<crate::trading::reading::ChartRead, Fault> {
        Err(Fault::no_window("chart on screen"))
    }
    /// Everything chart `chart` holds over a stretch of time: see
    /// [`context`].
    fn read_range(
        &self,
        _chart: u32,
        _ask: &crate::trading::reading::RangeAsk,
    ) -> Result<crate::trading::reading::RangeRead, Fault> {
        Err(Fault::no_window("a chart is read"))
    }
    /// Put `text` on the clipboard.
    fn copy_text(&self, _text: &str) -> Result<(), Fault> {
        Err(Fault::no_window("the clipboard is"))
    }
    /// Chart `chart`'s indicators in numbers, as `chart values` asks for
    /// them: see [`crate::trading::reading::ValuesAsk`].
    fn read_values(
        &self,
        _chart: u32,
        _ask: &crate::trading::reading::ValuesAsk,
    ) -> Result<crate::trading::reading::ValuesRead, Fault> {
        Err(Fault::no_window("chart on screen"))
    }
    /// Stream chart `ask.chart`'s readings to `ask.sink` as it moves: see
    /// [`crate::trading::reading::StreamAsk`]. Answers at once with
    /// nothing; the lines go to the sink.
    fn stream_values(&self, _ask: crate::trading::reading::StreamAsk) -> Result<String, Fault> {
        Err(Fault::no_window("chart on screen"))
    }
    /// The last price a chart on screen has of `instrument`, with when its
    /// last bar began and the step its price moves in; none with no chart
    /// of it.
    fn chart_price(&self, _instrument: &Instrument) -> Option<(f64, i64, Option<f64>)> {
        None
    }
}

/// A window, as `omacharts windows` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    pub id: crate::windows::Id,
    pub title: String,
    /// Whether the title is one somebody gave it, rather than its symbol.
    pub custom: bool,
    /// The window's symbol, which is its title unless it was given one, and
    /// its venue suffix.
    pub symbol: Option<crate::links::Shown>,
    /// How many of its charts are linked to it, in every chartbook, of how
    /// many.
    pub linked: usize,
    pub charts: usize,
    /// The chartbook it is showing.
    pub chartbook: String,
    /// The data feeds it charts from, by id, first first.
    pub feeds: Vec<String>,
    /// The trading account it trades in, by its key, if any.
    pub account: Option<String>,
    /// Whether it is the one used last, which a command acts on.
    pub last_used: bool,
}

/// A command line with its launch options taken off, and what they said.
#[derive(Debug)]
pub struct Launched {
    /// What is left, including `argv[0]`, for the command dispatch and the
    /// symbol to open.
    pub args: Vec<String>,
    /// The feed `--provider` named, already checked against the catalogue.
    pub provider: Option<&'static omacharts_engine::providers::Listed>,
    /// The watchlist `--watchlist` named, as typed. Resolved against the
    /// store by [`watchlist_named`] where there is one: peeling happens
    /// before any database is open.
    pub watchlist: Option<String>,
    /// The window `--window` named, as typed: resolved against the windows
    /// open, or with none open, the windows written down.
    pub window: Option<String>,
    /// The desk `--desk` named, as typed: resolved against the window's.
    pub desk: Option<String>,
    /// The computer `--trading-host` named, checked to be a name ssh can be
    /// given.
    pub trading_host: Option<String>,
}

/// Takes the options in [`spec::LAUNCH`] off a command line.
///
/// Before anything else looks at the arguments, because a launch option is
/// not a command's argument and not a symbol: `omacharts --provider tos NVDA`
/// has to leave `NVDA` looking like the ticker it is, and
/// `omacharts --provider tos watchlist list` has to still be a `watchlist`
/// command. Taking them off here is also what keeps [`is_command`] and
/// [`runs_in_the_caller`] reading `args[1]` — they ask what was typed, and a
/// launch option is not part of the answer.
///
/// Refuses rather than ignores. A name that is not a feed we have is a
/// mistake worth stopping for: carrying on with Yahoo would chart from the
/// wrong source for an hour before anybody noticed, and a script that
/// misspells a feed wants to hear about it.
pub fn peel_launch(args: &[String]) -> Result<Launched, Fault> {
    let mut kept: Vec<String> = Vec::with_capacity(args.len());
    let mut provider = None;
    let mut watchlist = None;
    let mut window = None;
    let mut desk = None;
    let mut trading_host = None;
    let mut rest = args.iter();

    while let Some(arg) = rest.next() {
        let Some((long, inline)) = arg.strip_prefix("--").map(split_option) else {
            kept.push(arg.clone());
            continue;
        };
        let Some(option) = spec::LAUNCH.iter().find(|option| option.long == long) else {
            kept.push(arg.clone());
            continue;
        };
        let value = match inline {
            Some(value) => value.to_string(),
            None => rest
                .next()
                .cloned()
                .ok_or_else(|| Fault::usage(format!("--{long} takes a {}", option.value)))?,
        };
        match option.long {
            "provider" => provider = Some(feed_named(&value)?),
            "watchlist" => watchlist = Some(value),
            "window" => window = Some(value),
            "desk" => desk = Some(value),
            "trading-host" => trading_host = Some(tunnel::checked(&value).map_err(Fault::usage)?.to_string()),
            // Unreachable while every entry in LAUNCH has an arm, and the
            // compiler cannot know that. A new launch option lands here.
            other => return Err(Fault::usage(format!("--{other} is not handled"))),
        }
    }

    name_the_noun(&mut kept);

    // A list to open things in means nothing to a command, and a command
    // that ran as if it had been scoped to one is worse than one that was
    // refused: `--watchlist Tech chart set --symbol NVDA` would act on the
    // focused chart wherever it is, and exit 0.
    if watchlist.is_some() && is_command(&kept) {
        return Err(Fault::usage(
            "--watchlist says which list to open a symbol in; it does not apply to commands"
                .into(),
        ));
    }

    // Said of the app as it starts. A command to an open window trades where
    // that window does.
    if trading_host.is_some() && is_command(&kept) {
        return Err(Fault::usage("--trading-host starts the app; it does not apply to commands".into()));
    }

    Ok(Launched { args: kept, provider, watchlist, window, desk, trading_host })
}

/// The watchlist `--watchlist` named, a name or `id:N`, as its id and name.
pub fn watchlist_named(store: &Store, selector: &str) -> Result<(i64, String), Fault> {
    exec::find_list(store, selector)
}

/// `name=value` as a long option's two halves.
fn split_option(rest: &str) -> (&str, Option<&str>) {
    match rest.split_once('=') {
        Some((long, value)) => (long, Some(value)),
        None => (rest, None),
    }
}

/// The feed with this name, or a usage error listing the ones there are.
fn feed_named(name: &str) -> Result<&'static omacharts_engine::providers::Listed, Fault> {
    providers::listed(name).ok_or_else(|| {
        Fault::usage(format!(
            "no such data feed: {name:?}; the feeds are {}",
            spec::launch_values("provider").join(", ")
        ))
    })
}

/// `omacharts desk new` is `omacharts desks new`, and the same for a window:
/// every other noun is singular, and read as a symbol it would put one
/// called DESK on the chart. Only before a verb or a request for help,
/// because on its own DESK is a symbol there is.
fn name_the_noun(args: &mut [String]) {
    let [_, first, second, ..] = args else { return };
    let plural = match first.as_str() {
        "desk" => "desks",
        "window" => "windows",
        _ => return,
    };
    let verbs = spec::SURFACE.iter().filter(|noun| noun.name == plural).flat_map(|noun| noun.verbs);
    if matches!(second.as_str(), "--help" | "-h" | "--json") || verbs.into_iter().any(|verb| verb.name == second) {
        *first = plural.to_string();
    }
}

/// Is this argument list a command rather than a symbol to open?
///
/// Checked against the table rather than by looking for a leading dash,
/// because `omacharts NVDA` and `omacharts watchlist add` arrive the same
/// way and mean entirely different things.
pub fn is_command(args: &[String]) -> bool {
    let Some(first) = args.get(1).map(String::as_str) else { return false };
    matches!(first, "help" | "surface") || spec::SURFACE.iter().chain(spec::HIDDEN).any(|n| n.name == first)
}

/// Does this command have to run in the process it was typed in?
///
/// The whole noun, not the verbs that happen to write something: `--help` and
/// a misspelled flag have to be answered by the process whose environment the
/// answer describes, or the help is right about somebody else's machine. See
/// [`spec::Noun::local`] for which nouns those are and why.
pub fn runs_in_the_caller(args: &[String]) -> bool {
    let Some(first) = args.get(1).map(String::as_str) else { return false };
    if spec::SURFACE.iter().any(|noun| noun.name == first && noun.local) {
        return true;
    }
    // And the handful of verbs whose own reason is not their noun's. See
    // [`spec::IN_THE_CALLER`]: a sign-in waits on a person, and waiting on a
    // person inside the window's main loop is a frozen window.
    let Some(second) = args.get(2).map(String::as_str) else { return false };
    spec::IN_THE_CALLER.contains(&(first, second))
}

/// Whether this command streams to the terminal that typed it until it
/// is stopped, and so wants the window told who is reading.
pub fn streams(args: &[String]) -> bool {
    args.get(1).map(String::as_str) == Some("chart") && args.get(2).map(String::as_str) == Some("stream")
}

/// Whether a command that ran in the caller has to tell an open window
/// afterwards: `symbol refresh`, whose download the window must read.
pub fn tells_the_window(args: &[String]) -> bool {
    args.get(1).map(String::as_str) == Some("symbol") && args.get(2).map(String::as_str) == Some("refresh")
}

/// Run one command.
///
/// `live` is the window when there is one. Its absence is not an error: the
/// same commands work with nothing running, which is what makes this usable
/// over ssh and out of a script.
pub fn run(args: &[String], store: &Store, live: Option<&dyn Live>, caller: &dyn Caller) -> Outcome {
    run_for(args, store, live, caller, None, None)
}

/// [`run`], on the window `window` names when no window is open to say: see
/// [`spec::LAUNCH`]'s `--window`. With one open, the caller has already
/// picked it among the windows open, and `live` is it. With `desk`, on that
/// desk of the window's, on screen or not.
pub fn run_for(
    args: &[String],
    store: &Store,
    live: Option<&dyn Live>,
    caller: &dyn Caller,
    window: Option<&str>,
    desk: Option<&str>,
) -> Outcome {
    // Still on the line when the caller did not peel the launch options:
    // taken off here, so the parser never sees it.
    let (kept, typed_window) = strip(args, "--window");
    let (kept, typed_desk) = strip(&kept, "--desk");
    let args = kept.as_slice();
    let window = window.or(typed_window.as_deref());
    let desk = desk.or(typed_desk.as_deref());
    let target = match (live.and_then(Live::window_id), window) {
        (Some(id), _) => Some(id),
        (None, Some(named)) => match pick_window(&crate::windows::named(store), named) {
            Ok(id) => Some(id),
            Err(fault) => return Outcome::failed(fault),
        },
        (None, None) => None,
    };
    let before = charts::aim(target);
    let mut outcome = match desk {
        Some(desk) => aside::run(args, store, live, caller, desk),
        None => run_aimed(args, store, live, caller),
    };
    charts::aim(before);
    if outcome.code == EXIT_OK && names_its_window(args) {
        name_the_window(&mut outcome, store, live, target);
    }
    outcome
}

/// `args` without `option` and its value, and the value.
fn strip(args: &[String], option: &str) -> (Vec<String>, Option<String>) {
    let mut kept = Vec::with_capacity(args.len());
    let mut named = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.strip_prefix(option) {
            Some("") => named = rest.next().cloned(),
            Some(value) if value.starts_with('=') => named = Some(value[1..].to_string()),
            _ => kept.push(arg.clone()),
        }
    }
    (kept, named)
}

/// The window `selector` names among `windows`, or why none does.
pub fn pick_window(windows: &[crate::windows::Named], selector: &str) -> Result<crate::windows::Id, Fault> {
    crate::windows::pick(windows, selector).map_err(|why| match why {
        crate::windows::NotFound::None => Fault::not_found(format!(
            "no window is called {selector:?}; `omacharts windows` lists them"
        )),
        crate::windows::NotFound::Several(several) => Fault::ambiguous(format!(
            "{} windows are called {selector:?}: {}; name one by its id",
            several.len(),
            several.iter().map(|window| format!("id {}", window.id)).collect::<Vec<_>>().join(" and ")
        )),
    })
}

/// Does this command act on one window, and so say which in its answer?
/// The chart and chartbook commands, and the feed and trading ones, which
/// a window chooses for itself.
fn names_its_window(args: &[String]) -> bool {
    let words: Vec<&str> = args.iter().skip(1).map(String::as_str).filter(|word| !word.starts_with('-')).collect();
    match words.as_slice() {
        ["chart" | "chartbook" | "trading" | "desks", ..] => true,
        ["config", "set", key, ..] => *key == crate::feeds::SETTING || *key == crate::feeds::ONE_FEED,
        _ => false,
    }
}

/// Say which window a command acted on, once there is more than one it
/// could have been: "…, window NQ" on a line, or a `window` field in an
/// object of JSON. With one window there is no wrong one to catch it going
/// to, and the answer is as it always was.
fn name_the_window(outcome: &mut Outcome, store: &Store, live: Option<&dyn Live>, target: Option<crate::windows::Id>) {
    let count = match live {
        Some(live) => live.window_count(),
        None => crate::windows::entries(store).len(),
    };
    if count < 2 || outcome.out.trim().is_empty() {
        return;
    }
    let (id, title) = match live {
        Some(live) => (live.window_id(), live.window_title()),
        None => {
            let id = target.or_else(|| crate::windows::last_used(store));
            (id, id.and_then(|id| crate::windows::entry(store, id)).map(|entry| crate::windows::title(&entry)))
        }
    };
    let (Some(id), Some(title)) = (id, title) else { return };
    name_in(outcome, "window", id, &title);
}

/// Say which window, or which desk, by `what`, an answer is about.
fn name_in(outcome: &mut Outcome, what: &str, id: u64, title: &str) {
    let text = outcome.out.trim_end();
    if text.is_empty() {
        return;
    }
    if let Ok(serde_json::Value::Object(mut fields)) = serde_json::from_str::<serde_json::Value>(text) {
        fields.insert(what.into(), serde_json::json!({"id": id, "title": title}));
        outcome.out = format!("{}\n", serde_json::Value::Object(fields));
        return;
    }
    if text.starts_with('{') || text.starts_with('[') {
        return;
    }
    outcome.out = match text.contains('\n') {
        false => format!("{text}, {what} {title}\n"),
        true => format!("{what} {title} (id {id})\n{text}\n"),
    };
}

fn run_aimed(args: &[String], store: &Store, live: Option<&dyn Live>, caller: &dyn Caller) -> Outcome {
    // A command runs inside the window when there is one, and a panic there
    // does not merely fail: GLib calls us from C, so unwinding through that
    // frame aborts the process. The window goes, and the arrangement somebody
    // had on screen goes with it — because of a bug reached by typing a
    // command. Nothing a command can do is worth that, so whatever happens in
    // here comes back as a failed command and the window survives it.
    //
    // `AssertUnwindSafe` because neither a `Store` nor the window is unwind
    // safe by the type system's reckoning, and the question the marker really
    // asks is whether a half-finished command can leave either in a state the
    // next one reads as valid. It cannot: a watchlist change is one SQL
    // statement, and the arrangement is written as one value at the end of the
    // verb that changed it, so an abandoned command leaves the last complete
    // version of both.
    let attempt = std::panic::AssertUnwindSafe(|| exec::dispatch(args, store, live, caller));
    std::panic::catch_unwind(attempt).unwrap_or_else(|_| {
        Outcome::failed(Fault::new(
            EXIT_BUG,
            format!(
                "{:?} hit a bug in Omacharts and did not finish; nothing else was affected",
                args.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")
            ),
        ))
    })
}

/// A volume or market profile study's profiles as its chart draws them,
/// for `chart profile list`.
pub struct ProfileListing {
    /// The chart, as a command names it.
    pub chart: String,
    /// The study's id, when known.
    pub indicator: Option<u32>,
    /// A market profile's TPO period, in minutes: none for a volume profile.
    pub market: Option<u32>,
    /// The other profile studies drawn as one pair with it, by id.
    pub partners: Vec<u32>,
    pub profiles: Vec<ListedProfile>,
}

/// One profile of a [`ProfileListing`].
pub struct ListedProfile {
    /// Begun at its first bar, with its periods' starts.
    pub profile: omacharts_engine::indicators::Profile,
    /// Whether any of it is on screen.
    pub visible: bool,
    /// A market profile's TPOs, as drawn.
    pub tpo: Option<ListedTpo>,
    /// The profiles of the same span its partners draw beside it: each
    /// one's study and start.
    pub paired: Vec<(u32, i64)>,
}

/// A market profile's TPO structure, as the chart draws it.
pub struct ListedTpo {
    pub market: std::sync::Arc<omacharts_engine::indicators::market::MarketProfile>,
    /// Whether it is drawn expanded, its TPOs over its bars.
    pub expanded: bool,
    /// Its opening price, its first bar's open, and its closing price, its
    /// last bar's close: the latest, while it forms.
    pub open: f64,
    pub close: f64,
    /// Each TPO period that has bars, in its column's order: its letter,
    /// its first and last bars' times, and its high and low.
    pub periods: Vec<TpoPeriod>,
}

/// One TPO period of a [`ListedTpo`].
pub struct TpoPeriod {
    pub letter: char,
    pub start: i64,
    pub end: i64,
    pub high: f64,
    pub low: f64,
}

/// How many closes the row's sparkline gets.
///
/// Enough to show a shape, few enough that a watchlist of forty stays a small
/// payload: the widget re-reads this every couple of minutes.
const SPARK_POINTS: usize = 30;

/// How long a row whose market is shut goes before a `--refresh` run fetches
/// it anyway.
///
/// When a row is due is otherwise the window's own rule,
/// [`omacharts_engine::refresh::due`]: once a quarter of an hour while its
/// market trades, never while it is shut. Never is right for a chart on
/// screen, which was fetched while the market was open, and wrong for a
/// widget nobody ran since Thursday: on Saturday it would go on showing
/// Thursday's close until Monday. Once a day is enough to catch that, and
/// costs a weekend two requests.
const CLOSED_REFRESH_SECONDS: i64 = 86_400;

/// Most symbols one invocation will fetch bars for, one request each.
///
/// Only rows with no daily bars at all are fetched this way, or every row
/// on a provider that cannot batch. The bar calls this on a timer, and a run
/// that tried forty would spend minutes being paced apart and overlap the
/// next run. Whatever is stalest goes first, so a few runs cover everything.
const MAX_REFRESH: usize = 6;

/// Most batches of closes one widget run will send. Sixty rows at Yahoo's
/// twenty a request; a longer list takes its stalest first and the rest on
/// the next run. A run is a process of its own, which has to be done before
/// the next one starts.
const MAX_BATCHES: usize = 3;

/// How far ahead of UTC a session's own day runs.
///
/// A daily bar is stamped at its session's open, and a few sessions open on
/// their own date while it is still the evening before in UTC: FX at London
/// midnight, 23:00 UTC in summer, Sydney at 23:00 and Wellington at 21:00.
/// Everything else opens between midnight and 15:00 UTC. Three hours on
/// puts every one of them on its own date.
const SESSION_LEAD_SECONDS: i64 = 3 * 3_600;

/// The day the session at `ts` belongs to, as days since the epoch.
///
/// What a daily stamp means, rather than the UTC date it happens to fall
/// on: EURUSD's Friday is stamped Thursday 23:00 in summer and Friday 00:00
/// in winter, and is Friday's either way.
pub fn session_day(ts: i64) -> i64 {
    (ts + SESSION_LEAD_SECONDS).div_euclid(86_400)
}

pub struct Quote {
    pub last: f64,
    pub change: f64,
    pub change_pct: f64,
    pub as_of: i64,
}

/// Read an instrument's move from the cache.
pub fn quote(store: &Store, provider: &dyn Provider, instrument: &Instrument) -> Option<Quote> {
    let key = cache_key(provider, instrument)?;
    quote_from(store, &key, instrument, &daily_bars(store, &key, instrument.kind))
}

/// The daily bars cached under `key`, as a chart draws them.
pub fn daily_bars(
    store: &Store,
    key: &str,
    kind: omacharts_engine::InstrumentKind,
) -> Vec<omacharts_engine::Bar> {
    let mut bars = store.load_bars(key, Timeframe::days(1));
    omacharts_engine::drawable(&mut bars, Timeframe::days(1), kind);
    bars
}

#[cfg(test)]
fn quote_at(store: &Store, key: &str, instrument: &Instrument) -> Option<Quote> {
    quote_from(store, key, instrument, &store.load_bars(key, Timeframe::days(1)))
}

/// The move of the series cached under `key`, from daily bars already
/// loaded ([`daily_bars`], so that what a chart would not draw is not quoted
/// either): its latest close against the one before, from whichever of the
/// three places a close is kept is newer.
///
/// The daily bars; the closes a batch fetched for the sidebar and the bar
/// widget; and the last bar of an intraday series, which a chart on screen
/// keeps current on its own clock. Without the third, a 1h chart's candle
/// moved and the sidebar beside it kept the price from its last batch for
/// up to a quarter of an hour. Newer means the later session first, then
/// the later fetch: a chart refreshed a minute after the widget's batch has
/// the fresher close for the same day.
pub fn quote_from(
    store: &Store,
    key: &str,
    instrument: &Instrument,
    bars: &[omacharts_engine::Bar],
) -> Option<Quote> {
    let daily = Timeframe::days(1);
    let from_bars = match bars {
        [.., previous, last] => {
            let fetched_at = store.coverage(key, daily).map_or(0, |c| c.fetched_at);
            Some((last.ts, fetched_at, last.close, previous.close))
        }
        _ => None,
    };
    let from_closes = store.load_closes(key).map(|c| {
        // A batch now and then comes back with a session missing, and its
        // previous close is then two sessions old: the move shown would be
        // yesterday's and today's together. When the bars hold a session in
        // the gap, the latest of them is the previous close.
        let day = session_day;
        let previous = bars
            .iter()
            .rev()
            .find(|bar| day(bar.ts) > day(c.previous_at) && day(bar.ts) < day(c.at))
            .map_or(c.previous, |bar| bar.close);
        (c.at, c.fetched_at, c.last, previous)
    });
    // An intraday close only ever stands in for the close of a session the
    // daily bars or the batch already hold, against that source's previous
    // close: on its own it says nothing about which close came before. The
    // batch is usually the one: the daily bars lag a session behind it from
    // midnight until a chart at 1D is next refreshed. Which session a bar
    // is in is the exchange's to say, and with no hours known none stands
    // in: hours this does not know are hours it must not rule on.
    let hours = omacharts_engine::exchanges::registry().for_instrument(instrument);
    let latest = store.latest_intraday_close(key);
    // An intraday bar in a session newer than every close kept: the daily
    // bars and the batch both stop at a session before it. A streamed feed
    // asks for its daily bars only now and then, and a chart left on
    // overnight is the one that finds them a session behind. The move is
    // that bar against the close before it, or no move at all: the latest
    // daily bar against the one before is yesterday's, and when it was
    // fetched mid-session it is not even that.
    if let (Some(hours), Some((ts, _, close)), Some(newest)) = (hours, latest, bars.last())
        && counted(&hours, instrument, ts)
        && let Some(day) = hours.trading_date(ts)
        && [Some(newest.ts), from_closes.map(|(at, ..)| at)]
            .into_iter()
            .flatten()
            .all(|at| hours.trading_date(at).is_some_and(|date| date < day))
    {
        let previous = previous_close(store, key, instrument, &hours, bars, day)?;
        let change = close - previous;
        let change_pct = if previous == 0.0 { 0.0 } else { change / previous * 100.0 };
        return Some(Quote { last: close, change, change_pct, as_of: ts });
    }
    let stand_in = hours.and_then(|hours| {
        let (ts, fetched_at, close) = latest?;
        let counted = counted(&hours, instrument, ts);
        // Fetched after the close, the last bar can miss the closing
        // auction (ARA.MX: 5.29 against an official 5.32), and nothing
        // would replace it until the next session.
        let day = hours.trading_date(ts)?;
        let live = hours.is_open(fetched_at) && hours.trading_date(fetched_at) == Some(day);
        (counted && live).then_some((day, fetched_at, close))
    });
    let stand_ins = [from_bars, from_closes].map(|source| {
        let (at, _, _, previous) = source?;
        let (day, fetched_at, close) = stand_in?;
        (hours?.trading_date(at) == Some(day)).then_some((at, fetched_at, close, previous))
    });
    let newer = |(at, fetched_at, ..): &(i64, i64, f64, f64)| (session_day(*at), *fetched_at);
    let (as_of, _, last, previous) =
        [from_bars, from_closes].into_iter().chain(stand_ins).flatten().max_by_key(newer)?;
    let change = last - previous;
    Some(Quote {
        last,
        change,
        change_pct: if previous == 0.0 { 0.0 } else { change / previous * 100.0 },
        as_of,
    })
}

/// Whether a print at `ts` is one a daily bar holds. A future's daily bar
/// holds its whole day; a share's only regular hours, so its pre- and
/// post-market prints stay out.
fn counted(hours: &Schedule, instrument: &Instrument, ts: i64) -> bool {
    hours.part_at(ts).is_some_and(|part| counts(instrument, part))
}

fn counts(instrument: &Instrument, part: omacharts_engine::exchanges::Part) -> bool {
    instrument.kind == omacharts_engine::InstrumentKind::FutureRoot || !part.is_extended()
}

/// Where the part of the trading day `date` a daily bar holds opens and
/// closes, when it is a day the market keeps.
fn counted_span(hours: &Schedule, instrument: &Instrument, date: NaiveDate) -> Option<(i64, i64)> {
    let day = hours.day(date)?;
    let spans = || day.segments.iter().filter(|(part, ..)| counts(instrument, *part));
    Some((spans().map(|s| s.1).min()?, spans().map(|s| s.2).max()?))
}

/// The close of the session before the trading day `day`, when it can be
/// trusted: a daily bar fetched once that session, and any the calendar
/// puts between it and `day`, had closed; or the last bar of that session
/// in the chart's own intraday series, reaching its close. A daily bar
/// fetched mid-session holds whatever price it was fetched at, which is
/// how a chart came to show yesterday's morning against yesterday's
/// settlement as today's move.
fn previous_close(
    store: &Store,
    key: &str,
    instrument: &Instrument,
    hours: &Schedule,
    bars: &[omacharts_engine::Bar],
    day: NaiveDate,
) -> Option<f64> {
    let newest = bars.last()?;
    let held = hours.trading_date(newest.ts)?;
    let fetched_at = store.coverage(key, Timeframe::days(1)).map_or(0, |c| c.fetched_at);
    let closes: Vec<i64> = held
        .iter_days()
        .take_while(|date| *date < day)
        .filter_map(|date| counted_span(hours, instrument, date).map(|(_, close)| close))
        .collect();
    if counted_span(hours, instrument, held).is_some() && closes.iter().all(|close| fetched_at >= *close) {
        return Some(newest.close);
    }
    let (timeframe, ..) = store.latest_intraday_series(key)?;
    let intraday = store.load_bars(key, timeframe);
    let last = intraday.iter().rev().find(|bar| {
        hours.trading_date(bar.ts).is_some_and(|date| date < day) && counted(hours, instrument, bar.ts)
    })?;
    let date = hours.trading_date(last.ts)?;
    let (_, close) = counted_span(hours, instrument, date)?;
    (date >= held && last.ts + timeframe.seconds() >= close).then_some(last.close)
}

/// The session the daily bars a chart's move is read from are behind on at
/// `now`, when they are: their newest bar is of a session before the one
/// under way, or was fetched before its session closed and that session
/// has. Asking again once per session it names, and not before, is what
/// keeps a feed that refuses from being asked on every flush.
///
/// `None` with nothing cached as well: whether to ask for a first history
/// is the caller's to decide.
pub fn stale_daily(store: &Store, key: &str, instrument: &Instrument, now: i64) -> Option<NaiveDate> {
    let hours = omacharts_engine::exchanges::registry().for_instrument(instrument)?;
    let coverage = store.coverage(key, Timeframe::days(1))?;
    let newest = hours.trading_date(coverage.last_ts)?;
    let today = hours.trading_date(now)?;
    // The latest session that has opened, holidays included: the calendar
    // knows weekends, not those, and a day with nothing to fetch is asked
    // about once.
    let current = (0..10)
        .filter_map(|back| today.checked_sub_days(chrono::Days::new(back)))
        .find(|date| counted_span(&hours, instrument, *date).is_some_and(|(open, _)| open <= now))?;
    let partial = counted_span(&hours, instrument, newest)
        .is_some_and(|(_, close)| coverage.fetched_at < close && close <= now);
    (newest < current || partial).then_some(current)
}

pub fn cache_key(provider: &dyn Provider, instrument: &Instrument) -> Option<String> {
    provider.symbol_for(instrument).map(|symbol| format!("{}:{symbol}", provider.id()))
}

/// What one refresh of the widget's rows asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Refresh {
    /// Rows to fetch daily bars for, one request each: those with none
    /// cached, whose sparkline needs a history that closes alone cannot give,
    /// and any row on a provider that cannot batch.
    pub bars: Vec<Instrument>,
    /// The rest, one request per batch, when any of them is due.
    pub closes: Vec<Vec<Listing>>,
}

/// Whether a row with something cached is worth asking about again.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Due {
    Now,
    /// Not yet, but its market trades and it is over halfway there: worth
    /// a place in a batch that is going anyway, see [`plan_refresh`].
    Soon,
    Later,
}

/// Is a row with something cached worth asking about again at `now`?
///
/// By its age and its market alone, as if every feed were polled. Whether a
/// streamed feed may be polled at all is the sender's to decide: the window
/// keeps a streamed row to what the stream gives it ([`Live::warm`]), while
/// a widget process with no window has no stream running, and a quote it
/// never refetched would stay at its first price for good.
fn row_due(instrument: &Instrument, fetched_at: i64, now: i64) -> Due {
    use omacharts_engine::refresh::{self, Held};
    let timeframe = Timeframe::days(1);
    let candidate = refresh::Candidate {
        delivery: omacharts_engine::Delivery::Polled,
        visible: true,
        at_latest: true,
        timeframe,
        instrument,
        fetched_at: Some(fetched_at),
    };
    match refresh::due(&candidate, now) {
        Ok(()) => Due::Now,
        Err(Held::Closed) if now - fetched_at > CLOSED_REFRESH_SECONDS => Due::Now,
        Err(Held::Fresh) if now - fetched_at >= refresh::period(timeframe) / 2 => Due::Soon,
        Err(_) => Due::Later,
    }
}

/// Decide what a refresh of `instruments` asks for at `now`.
///
/// Once any row that can be batched is due, the due rows go, and with them
/// the rows that would fall due within the next half period: the request is
/// one whether it names three symbols or twenty, and rows fetched together
/// stay together, rather than each falling due on its own minute and going
/// in a request of its own. A row whose market is shut is due only once a
/// day, so a list of shares and one coin asks for the coin over the
/// weekend, not for the shares beside it.
///
/// A row the batch left out last time it was asked has its bars fetched
/// instead, as a chart's would be, and is tried in a batch again a day
/// later. Without that it sits on the price it had, asked for again and
/// again in a request that never answers for it.
///
/// At most `max_batches` batches, stalest rows first. A list longer than
/// that is split across runs, and the split repeats every cycle: the rows
/// left over fall due a run after the rest, too late to join their batch.
/// So the cap is for a caller that must be quick, not a budget.
///
/// Who sends it depends on where we are running, which is the distinction
/// [`Live::warm`] exists to make.
pub fn plan_refresh(
    store: &Store,
    provider: &dyn Provider,
    instruments: &[Instrument],
    now: i64,
    max_batches: usize,
) -> Refresh {
    let daily = Timeframe::days(1);
    let batch = provider.max_batch();
    let mut bars: Vec<(i64, &Instrument)> = Vec::new();
    let mut batchable: Vec<(i64, Listing)> = Vec::new();
    let mut any_due = false;
    let mut seen = std::collections::HashSet::new();
    for instrument in instruments {
        let Some(symbol) = provider.symbol_for(instrument) else { continue };
        let key = format!("{}:{symbol}", provider.id());
        // Listed twice, in two sections or under two labels: asked for once.
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some(coverage) = store.coverage(&key, daily) else {
            bars.push((0, instrument));
            continue;
        };
        let asked = store.closes_fetched_at(&key);
        let left_out = asked.is_some_and(|at| now - at < CLOSED_REFRESH_SECONDS)
            && store.load_closes(&key).is_none();
        let fetched_at =
            if left_out { coverage.fetched_at } else { coverage.fetched_at.max(asked.unwrap_or(0)) };
        let due = row_due(instrument, fetched_at, now);
        // A formula is several series worked together, which a batch of
        // closes cannot ask for.
        let unbatchable = omacharts_engine::formula::is_formula(&symbol);
        if batch == 0 || unbatchable || left_out {
            if due == Due::Now {
                bars.push((fetched_at, instrument));
            }
            continue;
        }
        any_due |= due == Due::Now;
        if due != Due::Later {
            batchable.push((fetched_at, Listing { key, symbol }));
        }
    }

    bars.sort_by_key(|(fetched_at, _)| *fetched_at);
    let mut plan = Refresh {
        bars: bars.into_iter().take(MAX_REFRESH).map(|(_, i)| i.clone()).collect(),
        closes: Vec::new(),
    };
    if any_due {
        batchable.sort_by_key(|(fetched_at, _)| *fetched_at);
        let listings: Vec<Listing> =
            batchable.into_iter().take(batch.saturating_mul(max_batches)).map(|(_, l)| l).collect();
        plan.closes = listings.chunks(batch).map(<[Listing]>::to_vec).collect();
    }
    plan
}

/// Fetch what `plan` asks for, here and now.
///
/// Only correct with no window open, where "here" is a short-lived process
/// that exists to answer one question and has nothing to block. Inside the
/// window this would run on the GTK main loop — see [`Live::warm`].
///
/// Through the loader rather than the provider directly, because the loader
/// is the one place that paces requests. Speculative, so they go two seconds
/// apart and are refused outright while the provider is throttling: a bar
/// widget must never cost the app its rate limit.
///
/// A loader of `provider`'s own, because pacing and cooldowns are a feed's:
/// one feed's rate limit must not hold another's rows back.
fn refresh(provider: &dyn Provider, plan: Refresh) {
    let (sender, receiver) = async_channel::unbounded();
    let built = omacharts_engine::providers::built_or_default(provider.id());
    let loader = Loader::new(std::sync::Arc::from(built), sender);
    let mut outstanding = 0;
    // The batches first: a request each for the whole list, against one each
    // for the rows that need a history.
    for listings in plan.closes {
        loader.fetch_closes(listings, BACKFILL);
        outstanding += 1;
    }
    for (rank, instrument) in plan.bars.iter().enumerate() {
        let Some(symbol) = provider.symbol_for(instrument) else { continue };
        let Some(key) = cache_key(provider, instrument) else { continue };
        let request = Request { key, symbol, timeframe: Timeframe::days(1), speculative: true };
        loader.fetch(request, BACKFILL.saturating_add(1 + rank as u32));
        outstanding += 1;
    }
    // The loader writes whatever arrives to the cache itself. All that is
    // left is to wait until it has.
    for _ in 0..outstanding {
        if receiver.recv_blocking().is_err() {
            break;
        }
    }
}

/// The watchlist as JSON, for the bar widget.
pub fn watchlist_json(store: &Store, refresh_first: bool, live: Option<&dyn Live>) -> String {
    let index = resolver(live);
    let feeds = crate::feeds::Feeds::load(store);

    let sections = store.watchlist();
    if refresh_first {
        let instruments: Vec<Instrument> = sections
            .iter()
            .flat_map(|section| section.entries.iter())
            .filter_map(|entry| index.find(&entry.symbol, entry.suffix.as_deref()).cloned())
            .collect();
        let now = chrono::Utc::now().timestamp();
        // One plan per feed, over the rows that feed serves: a batch of
        // closes is one feed's request, in that feed's spelling.
        for (provider, _) in &feeds.feeds {
            let served: Vec<Instrument> = instruments
                .iter()
                .filter(|instrument| {
                    feeds.route(instrument).is_some_and(|(by, _)| by.id() == provider.id())
                })
                .cloned()
                .collect();
            if served.is_empty() {
                continue;
            }
            let plan = plan_refresh(store, provider.as_ref(), &served, now, MAX_BATCHES);
            match live {
                // Inside the window, on its main loop. Hand the work to the
                // loader thread and answer from the cache, which is all the
                // widget draws anyway: a quote that arrives on the next tick
                // is not worth six seconds of frozen application.
                Some(live) => {
                    live.warm(&plan.bars);
                    live.warm_closes(plan.closes);
                }
                // A process of its own, with no window and nothing to block.
                None => refresh(provider.as_ref(), plan),
            }
        }
    }

    let mut out = String::from("{\"sections\":[");
    for (s, section) in sections.iter().enumerate() {
        if s > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"name\":{},\"root\":{},\"entries\":[",
            json_string(&section.name),
            section.id == ROOT_SECTION
        ));
        // Resolve first, then count. The separator has to be decided over the
        // entries that made it into the array, not over the stored rows: a row
        // that resolves to nothing and is skipped anyway used to spend its turn
        // on a comma, which put one before the first entry or two between a
        // pair — and a bar widget parsing the answer got nothing at all.
        let resolved = section
            .entries
            .iter()
            .filter_map(|entry| index.find(&entry.symbol, entry.suffix.as_deref()));
        for (e, instrument) in resolved.enumerate() {
            if e > 0 {
                out.push(',');
            }
            let serving = feeds.route(instrument).map(|(provider, _)| provider);
            out.push_str(&entry_json(store, serving, instrument));
        }
        out.push_str("]}");
    }
    out.push_str(&format!(
        "],\"colors\":{},\"updatedAt\":{}}}",
        colors_json(store),
        chrono::Utc::now().timestamp()
    ));
    out
}

/// The index the feed resolves stored entries against.
///
/// It has to be the whole catalogue, because `watchlist add` admits the whole
/// catalogue: resolving against the curated few hundred left most of what the
/// app lets somebody watchlist out of the feed entirely.
///
/// Where it comes from is the only question. Inside the window there is one
/// already, so borrow it — building eleven thousand rows on the main loop
/// every time a bar widget ticks is milliseconds the frame has no business
/// paying. Outside, in the short-lived process that has no window and no
/// index, build it: that is exactly what `everything` is for.
///
/// The window's first few hundred milliseconds are the one case where
/// borrowing is not on offer, and there the cost gets paid. It is a bad moment
/// for it and still the right call: the alternative is a feed that quietly
/// drops half a watchlist, and the widget asks again only every two minutes by
/// default, so a short answer would sit on the bar until it did.
fn resolver(live: Option<&dyn Live>) -> Rc<SearchIndex> {
    live.and_then(|live| live.symbols())
        .unwrap_or_else(|| Rc::new(crate::inventory::everything()))
}

/// The colours the widget draws in, from the app's own palette.
///
/// Sent with the data rather than worked out in the widget, so there is one
/// palette and one mapping from the desktop theme to it: the bar and the
/// window cannot disagree about what up looks like, a bar scheme picked in
/// the window — red up, monochrome, a custom one — reaches the bar too, and
/// changing the desktop theme moves both. Every colour is the palette's ink,
/// already checked as text against the panel and a hovered row, and the change
/// pill's fill and label are the chart's own last-price tag.
///
/// Cheap enough for a command polled every couple of minutes: two small
/// files and a handful of settings rows, the same reads the window makes when
/// it starts.
fn colors_json(store: &Store) -> String {
    let ink = crate::theming::Theming::load(store).bar_widget_ink();
    let tag = |tag: &omacharts_engine::Tag| {
        format!("{{\"fill\":{},\"label\":{}}}", json_string(&tag.fill), json_string(&tag.label))
    };
    format!(
        "{{\"text\":{},\"muted\":{},\"up\":{},\"down\":{},\"flat\":{},\"hover\":{},\"tags\":{{\"up\":{},\"down\":{},\"flat\":{}}}}}",
        json_string(&ink.text),
        json_string(&ink.muted),
        json_string(&ink.up),
        json_string(&ink.down),
        json_string(&ink.flat),
        json_string(&ink.hover),
        tag(&ink.up_tag),
        tag(&ink.down_tag),
        tag(&ink.flat_tag),
    )
}

/// One row, from the feed serving it; `None` when no feed has a name for it,
/// which leaves it with no price and no line.
fn entry_json(store: &Store, provider: Option<&dyn Provider>, instrument: &Instrument) -> String {
    let mut fields = format!(
        "{{\"symbol\":{},\"suffix\":{},\"display\":{},\"name\":{},\"kind\":{}",
        json_string(&instrument.symbol),
        match &instrument.suffix {
            Some(suffix) => json_string(suffix),
            None => "null".to_string(),
        },
        json_string(&instrument.display_symbol()),
        json_string(&instrument.name),
        json_string(instrument.kind.label()),
    );
    let quote = provider.and_then(|provider| quote(store, provider, instrument));
    if let Some(key) = provider.and_then(|provider| cache_key(provider, instrument)) {
        let bars = daily_bars(store, &key, instrument.kind);
        let mut closes: Vec<(i64, f64)> = bars.iter().map(|bar| (bar.ts, bar.close)).collect();
        // The line ends where the price beside it does. A batch of closes is
        // usually newer than the bars: its close replaces the day it shares
        // with them, or follows them for a day they do not have yet.
        if let Some(q) = &quote {
            let day = session_day(q.as_of);
            match closes.last_mut() {
                Some(last) if session_day(last.0) == day => last.1 = q.last,
                Some(last) if session_day(last.0) < day => closes.push((q.as_of, q.last)),
                _ => {}
            }
        }
        let tail = &closes[closes.len().saturating_sub(SPARK_POINTS)..];
        if tail.len() >= 2 {
            let points: Vec<String> =
                tail.iter().map(|(_, close)| format!("{close:.6}")).collect();
            fields.push_str(&format!(",\"spark\":[{}]", points.join(",")));
        }
    }
    match quote {
        // A quote we do not have is absent rather than zero. Zero is a price.
        Some(q) => fields.push_str(&format!(
            ",\"last\":{:.6},\"change\":{:.6},\"changePct\":{:.4},\"asOf\":{}",
            q.last, q.change, q.change_pct, q.as_of
        )),
        None => fields.push_str(",\"last\":null,\"change\":null,\"changePct\":null,\"asOf\":null"),
    }
    fields.push('}');
    fields
}

/// Minimal JSON string escaping — enough for symbols and section names.
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The old top-level help, kept as the one-line summary `--help` opens with.
///
/// The real help is rendered by the parser from `spec`, so this is only what
/// a caller that wants a string rather than a printed page gets.
pub fn usage() -> String {
    parser::command().render_help().to_string()
}

/// Implemented for `Rc<Window>` rather than for `Window`, so that `&self` is
/// already the `Rc` the window's own methods are written against — rebuilding
/// an arrangement builds widgets that hold the window, and a method that does
/// that cannot be handed a bare reference. The alternative, recovering an `Rc`
/// from a `&Window`, is a use-after-free waiting to happen.
/// What somebody has selected on a chart: the drawings wearing grips, and
/// the indicator picked in its legend or on its line. One or the other: taking
/// an indicator lets go of the drawings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub drawings: Vec<i64>,
    pub indicator: Option<u32>,
}

impl Live for Rc<crate::ui::Window> {
    fn selection(&self, pane: u32) -> Option<Selection> {
        crate::ui::Window::selection_on(self, pane)
    }

    fn measurement_zone(&self) -> chrono_tz::Tz {
        crate::ui::Window::measurement_zone(self)
    }

    fn measure(
        &self,
        anchors: Option<(omacharts_engine::Anchor, omacharts_engine::Anchor)>,
    ) -> Result<(String, Option<omacharts_engine::measurement::Measurement>), Fault> {
        Ok(crate::ui::Window::measure(self, anchors))
    }

    fn zoom(&self, span: Option<ZoomSpan>) -> Result<Zoomed, Fault> {
        Ok(crate::ui::Window::zoom_focused(self, span))
    }

    fn profile(&self, id: Option<u32>, ts: i64, merge: bool) -> Result<String, Fault> {
        crate::ui::Window::change_profile_at(self, id, ts, merge).map_err(Fault::not_found)
    }

    fn expand_profile(&self, id: Option<u32>, ts: i64, expand: bool) -> Result<String, Fault> {
        crate::ui::Window::expand_profile_at(self, id, ts, expand).map_err(Fault::not_found)
    }

    fn profiles(
        &self,
        id: Option<u32>,
    ) -> Result<(String, Vec<(omacharts_engine::indicators::Profile, bool)>), Fault> {
        crate::ui::Window::profiles_on_focused(self, id).map_err(Fault::not_found)
    }

    fn profile_listing(&self, id: Option<u32>) -> Result<ProfileListing, Fault> {
        crate::ui::Window::profile_listing(self, id).map_err(Fault::not_found)
    }

    fn flush_workspace(&self) {
        crate::ui::Window::save_workspace(self);
    }

    fn flush_every_workspace(&self) {
        for window in self.shared().windows() {
            window.save_workspace();
        }
    }

    fn window_id(&self) -> Option<crate::windows::Id> {
        Some(crate::ui::Window::window_id(self))
    }

    fn window_title(&self) -> Option<String> {
        Some(crate::ui::Window::title(self))
    }

    fn window_count(&self) -> usize {
        self.shared().windows().len()
    }

    fn windows(&self) -> Vec<WindowInfo> {
        self.shared().window_infos()
    }

    fn new_window(&self) -> Result<crate::windows::Named, Fault> {
        let made = crate::ui::Window::new_window(self)
            .ok_or_else(|| Fault::new(EXIT_ERROR, "the window could not be copied".into()))?;
        Ok(crate::windows::Named { id: crate::ui::Window::window_id(&made), title: crate::ui::Window::title(&made) })
    }

    fn close_window(&self, id: crate::windows::Id) -> Result<(), Fault> {
        let window = self.shared().window_by_id(id).ok_or_else(|| Fault::not_found(format!("no window {id} is open")))?;
        // After the answer has gone back: closing the last window ends the
        // app, and the terminal that asked is still waiting to hear.
        gtk::glib::idle_add_local_once(move || gtk::prelude::GtkWindowExt::close(&window.window));
        Ok(())
    }

    fn focus_window(&self, id: crate::windows::Id) -> Result<(), Fault> {
        let window = self.shared().window_by_id(id).ok_or_else(|| Fault::not_found(format!("no window {id} is open")))?;
        window.raise();
        Ok(())
    }

    fn rename_window(&self, title: Option<&str>) -> Option<String> {
        crate::ui::Window::rename(self, title);
        Some(crate::ui::Window::title(self))
    }

    fn change_desks(&self, change: &mut dyn FnMut(&mut serde_json::Value) -> bool) -> bool {
        crate::ui::Window::change_desks(self, change)
    }

    fn reload_workspace(&self) {
        crate::ui::Window::reload_workspace(self);
    }

    fn reload_every_workspace(&self) {
        self.shared().each(crate::ui::Window::reload_workspace);
    }

    fn refresh_windows(&self, ids: &[crate::windows::Id], indicators: bool) {
        for id in ids.iter().filter(|id| **id != crate::ui::Window::window_id(self)) {
            if let Some(window) = self.shared().window_by_id(*id) {
                match indicators {
                    true => window.adopt_indicators(),
                    false => window.reload_workspace(),
                }
            }
        }
    }

    fn adopt_indicators(&self) {
        crate::ui::Window::adopt_indicators(self);
    }

    // What a command changes for the whole app reaches every window.

    fn reload_watchlists(&self) {
        self.shared().each(crate::ui::Window::reload_watchlists);
    }

    fn adopt_theming(&self) {
        self.shared().adopt_theming();
    }

    fn adopt_feed(&self) {
        self.shared().adopt_feeds(None);
    }

    fn adopt_feed_order(&self) {
        self.shared().adopt_feeds(Some(self));
    }

    fn choose_account(&self, account: &str) {
        crate::ui::Window::choose_account_here(self, account);
    }

    fn adopt_header(&self) {
        self.shared().each(crate::ui::Window::apply_header);
    }

    fn adopt_clock(&self) {
        self.shared().each(crate::ui::Window::adopt_clock);
    }

    fn adopt_zoom(&self) {
        crate::ui::Window::adopt_zoom(self);
    }

    fn adopt_timeframes(&self) {
        self.shared().each(crate::ui::Window::adopt_timeframes);
    }

    fn adopt_pnl(&self) {
        self.shared().each(crate::ui::Window::adopt_pnl_display);
    }

    fn adopt_features(&self) {
        self.shared().each(crate::ui::Window::adopt_features);
    }

    fn reopen_desk(&self) -> Option<crate::desks::Id> {
        crate::ui::Window::reopen_desk(self)
    }

    fn desks_changed(&self, on_screen: bool) {
        crate::ui::Window::desks_changed(self, on_screen);
    }

    fn feed_order_before(&self) -> Vec<String> {
        self.shared().stored_feeds()
    }

    fn keep_feeds(&self) {
        self.shared().keep_feeds();
    }

    fn keep_account(&self, was: &str) {
        for window in self.shared().windows() {
            window.keep_account(was);
        }
    }

    fn set_window_symbol(&self, instrument: &omacharts_engine::Instrument) -> Option<usize> {
        Some(crate::ui::Window::set_symbol_named(self, instrument))
    }

    fn show_sidebar(&self, shown: bool) {
        crate::ui::Window::show_sidebar(self, shown);
    }

    fn show_drawing_tools(&self, shown: bool) {
        crate::ui::Window::show_drawing_tools(self, shown);
    }

    fn screenshot(
        &self,
        whole_book: bool,
        into: Option<&std::path::Path>,
        clipboard: bool,
    ) -> Result<(String, std::path::PathBuf), Fault> {
        crate::ui::Window::screenshot(self, whole_book, into, clipboard)
            .map_err(|error| Fault::new(EXIT_ERROR, error))
    }

    fn warm(&self, instruments: &[Instrument]) {
        crate::ui::Window::warm(self, instruments);
    }

    fn warm_closes(&self, batches: Vec<Vec<Listing>>) {
        crate::ui::Window::warm_closes(self, batches);
    }

    fn symbols(&self) -> Option<Rc<SearchIndex>> {
        crate::ui::Window::symbols(self)
    }

    fn learned(&self, instrument: &Instrument) {
        crate::ui::Window::learn_symbol(self, instrument);
    }

    fn reload_listings(&self) -> bool {
        self.load_listings();
        true
    }

    fn streaming(&self) -> Vec<crate::live::Report> {
        crate::ui::Window::streaming(self)
    }

    fn trading_view(&self) -> Option<(crate::trading::View, Vec<(String, crate::trading::Standing)>)> {
        Some(crate::ui::Window::trading_now(self))
    }

    fn trading_services(&self) -> Vec<(String, String)> {
        crate::ui::Window::trading_services(self)
    }

    fn add_login(&self, service: &str) -> Result<(), Fault> {
        crate::ui::Window::ask_login(self, service).map_err(Fault::refused)
    }

    fn sign_in_login(&self, id: &str) -> Result<bool, Fault> {
        crate::ui::Window::sign_in_login(self, id).map_err(Fault::refused)
    }

    fn end_session(&self, id: &str) {
        crate::ui::Window::desk(self).end(id);
    }

    fn sync_accounts(&self) -> Result<Vec<String>, Fault> {
        Ok(crate::ui::Window::sync_accounts(self))
    }

    fn adopt_trading(&self) {
        self.shared().each(crate::ui::Window::adopt_trading_settings);
    }

    fn trade(&self, act: trading::Act) -> Result<trading::Said, Fault> {
        crate::ui::Window::trade_command(self, act)
    }

    fn agent(&self, ask: trading::Ask) -> Result<String, Fault> {
        crate::ui::Window::agent_command(self, ask)
    }

    fn read_chart(
        &self,
        chart: u32,
        last: usize,
    ) -> Result<crate::trading::reading::ChartRead, Fault> {
        crate::ui::Window::read_chart(self, chart, last)
    }

    fn read_range(
        &self,
        chart: u32,
        ask: &crate::trading::reading::RangeAsk,
    ) -> Result<crate::trading::reading::RangeRead, Fault> {
        crate::ui::Window::read_range(self, chart, ask)
    }

    fn copy_text(&self, text: &str) -> Result<(), Fault> {
        self.put_on_clipboard(text);
        Ok(())
    }

    fn read_values(
        &self,
        chart: u32,
        ask: &crate::trading::reading::ValuesAsk,
    ) -> Result<crate::trading::reading::ValuesRead, Fault> {
        crate::ui::Window::read_values(self, chart, ask)
    }

    fn stream_values(&self, ask: crate::trading::reading::StreamAsk) -> Result<String, Fault> {
        crate::ui::Window::stream_values(self, ask)
    }

    fn chart_price(&self, instrument: &Instrument) -> Option<(f64, i64, Option<f64>)> {
        crate::ui::Window::chart_price(self, instrument)
    }

    fn show_range(
        &self,
        range: omacharts_engine::Range,
        resolution: Option<omacharts_engine::Timeframe>,
    ) -> Result<String, Fault> {
        Ok(crate::ui::Window::show_range_at(self, range, resolution))
    }
}

/// The window as something a command can refresh.
///
/// An `Option` because the same function is asked in a process that has no
/// window — there, a command still runs against the database and still answers
/// the terminal, and there is simply nothing on screen to catch up.
pub fn live(window: &Rc<crate::ui::Window>) -> Option<Box<dyn Live>> {
    Some(Box::new(window.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacharts_engine::providers::Yahoo;

    fn line(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_launch_option_comes_off_and_leaves_the_rest_alone() {
        let peeled = peel_launch(&line(&["omacharts", "--provider", "tos", "NVDA"])).unwrap();
        assert_eq!(peeled.args, line(&["omacharts", "NVDA"]));
        assert_eq!(peeled.provider.map(|feed| feed.id), Some("tos"));

        // The feed's name must not survive as a symbol — this is the bug the
        // peeling exists to prevent, because the symbol filter only drops
        // arguments that start with a dash.
        assert!(!peeled.args.iter().any(|arg| arg == "tos"));
    }

    #[test]
    fn it_is_written_either_way_round() {
        for written in [
            line(&["omacharts", "--provider=tos"]),
            line(&["omacharts", "--provider", "tos"]),
        ] {
            assert_eq!(peel_launch(&written).unwrap().provider.map(|f| f.id), Some("tos"));
        }
    }

    /// A command keeps being a command with a launch option in front of it,
    /// which is what `is_command` and `runs_in_the_caller` read `args[1]`
    /// for.
    #[test]
    fn a_command_behind_a_launch_option_is_still_that_command() {
        let peeled = peel_launch(&line(&["omacharts", "--provider", "tos", "watchlist", "list"]))
            .unwrap();
        assert!(is_command(&peeled.args));
        let local = peel_launch(&line(&["omacharts", "--provider", "yahoo", "skill", "status"]))
            .unwrap();
        assert!(runs_in_the_caller(&local.args));
    }

    #[test]
    fn nothing_to_peel_is_the_line_unchanged() {
        let given = line(&["omacharts", "chart", "symbol", "AAPL"]);
        let peeled = peel_launch(&given).unwrap();
        assert_eq!(peeled.args, given);
        assert!(peeled.provider.is_none());
    }

    /// The bar widget names the list it shows, so a click moves the window to
    /// it. Kept as typed: there is no database to resolve it against yet.
    #[test]
    fn a_watchlist_comes_off_as_typed_and_leaves_the_symbol() {
        let peeled =
            peel_launch(&line(&["omacharts", "--watchlist", "id:1", "SAP", "DE"])).unwrap();
        assert_eq!(peeled.args, line(&["omacharts", "SAP", "DE"]));
        assert_eq!(peeled.watchlist.as_deref(), Some("id:1"));
        assert!(!is_command(&peeled.args));
    }

    /// A command run as if it were scoped to a list, when it was not, is the
    /// answer an agent cannot tell from the right one.
    #[test]
    fn a_watchlist_in_front_of_a_command_is_refused() {
        let fault = peel_launch(&line(&["omacharts", "--watchlist", "Tech", "watchlist", "list"]))
            .unwrap_err();
        assert_eq!(fault.code, EXIT_USAGE);
        assert!(fault.message.contains("--watchlist"), "{}", fault.message);
    }

    #[test]
    fn a_watchlist_is_found_by_name_or_id_and_refused_when_missing() {
        let store = Store::memory().expect("an in-memory store");
        let id = store.add_watchlist("Tech").expect("a watchlist");
        assert_eq!(watchlist_named(&store, "tech").unwrap(), (id, "Tech".into()));
        assert_eq!(watchlist_named(&store, &format!("id:{id}")).unwrap().0, id);
        assert_eq!(watchlist_named(&store, "id:1").unwrap().0, crate::store::DEFAULT_WATCHLIST);
        assert_eq!(watchlist_named(&store, "Nowhere").unwrap_err().code, EXIT_NOT_FOUND);
    }

    /// Charting from the wrong source because a name was misspelled is worse
    /// than refusing to start, and a script that typos a feed wants to know.
    #[test]
    fn a_feed_we_do_not_have_is_a_usage_error_naming_the_ones_we_do() {
        let fault = peel_launch(&line(&["omacharts", "--provider", "bloomberg"])).unwrap_err();
        assert_eq!(fault.code, EXIT_USAGE);
        assert!(fault.message.contains("bloomberg"), "{}", fault.message);
        assert!(fault.message.contains("yahoo"), "{}", fault.message);
        assert!(fault.message.contains("tos"), "{}", fault.message);
    }

    /// The computer to trade through is the app's, for as long as it is
    /// open: a command neither takes one nor could hold one.
    #[test]
    fn the_computer_to_trade_through_is_for_starting_the_app() {
        let line = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        let peeled = peel_launch(&line(&["omacharts", "--trading-host", "me@desk", "ES"])).unwrap();
        assert_eq!((peeled.trading_host.as_deref(), peeled.args), (Some("me@desk"), line(&["omacharts", "ES"])));
        for wrong in ["--trading-host=-oProxyCommand=x", "--trading-host=a b", "--trading-host="] {
            assert_eq!(peel_launch(&line(&["omacharts", wrong])).unwrap_err().code, EXIT_USAGE, "{wrong}");
        }
        assert!(peel_launch(&line(&["omacharts", "--trading-host", "desk", "trading", "logins"])).is_err());
    }

    #[test]
    fn an_option_with_nothing_after_it_says_what_it_wanted() {
        let fault = peel_launch(&line(&["omacharts", "--provider"])).unwrap_err();
        assert_eq!(fault.code, EXIT_USAGE);
        assert!(fault.message.contains("NAME"), "{}", fault.message);
    }

    /// Everything else that looks like an option is left where it was, for
    /// `peel_off` and clap to have their say — a launch option list is not a
    /// licence to swallow arguments.
    #[test]
    fn another_option_is_not_ours_to_take() {
        let given = line(&["omacharts", "--nonsense", "--version"]);
        assert_eq!(peel_launch(&given).unwrap().args, given);
    }

    /// A window that goes wrong. `flush_workspace` is the first thing a command
    /// touching the arrangement calls, so panicking there stands in for a bug
    /// anywhere inside one.
    struct Breaks;

    impl Live for Breaks {
        fn flush_workspace(&self) {
            panic!("a bug somewhere inside the window")
        }
        fn reload_workspace(&self) {}
        fn reload_watchlists(&self) {}
        fn adopt_theming(&self) {}
        fn warm(&self, _instruments: &[Instrument]) {}
        fn warm_closes(&self, _batches: Vec<Vec<Listing>>) {}
        fn symbols(&self) -> Option<Rc<SearchIndex>> {
            None
        }
        fn screenshot(
            &self,
            _whole_book: bool,
            _into: Option<&std::path::Path>,
            _clipboard: bool,
        ) -> Result<(String, std::path::PathBuf), Fault> {
            panic!("a bug somewhere inside the window")
        }
    }

    /// Unwinding out of a command would cross the C frame GLib called it from,
    /// which aborts rather than unwinds — so a bug reached by typing a command
    /// would cost somebody the arrangement they had on screen. The command
    /// fails; the window does not.
    #[test]
    fn a_command_that_hits_a_bug_fails_rather_than_taking_the_window_with_it() {
        let store = Store::memory().unwrap();
        let args: Vec<String> =
            ["omacharts", "status", "show"].iter().map(|a| a.to_string()).collect();
        let outcome = run(&args, &store, Some(&Breaks), &Here);
        assert_eq!(outcome.code, EXIT_BUG);
        assert!(outcome.err.contains("status show"), "it has to say which: {}", outcome.err);
    }

    #[test]
    fn a_desk_or_a_window_is_a_command_in_the_singular_too() {
        let peeled = |typed: &str| {
            let args: Vec<String> = typed.split_whitespace().map(String::from).collect();
            peel_launch(&args).expect("a command line").args.join(" ")
        };
        assert_eq!(peeled("omacharts desk new Jorge"), "omacharts desks new Jorge");
        assert_eq!(peeled("omacharts desk --help"), "omacharts desks --help");
        assert_eq!(peeled("omacharts --window 2 window close NQ"), "omacharts windows close NQ");
        // The ticker, alone or with its venue.
        assert_eq!(peeled("omacharts desk"), "omacharts desk");
        assert_eq!(peeled("omacharts DESK US"), "omacharts DESK US");
    }

    /// `main` asks this to decide where a command runs, so the answer has to
    /// come out of the table rather than from a noun's name written down a
    /// second time there — and it is the whole noun either way. A `--help` or
    /// a misspelled flag answered by the window would be right about the
    /// window's machine and wrong about the one somebody typed on.
    #[test]
    fn a_caller_local_noun_runs_in_the_caller_however_it_is_typed() {
        for noun in spec::SURFACE {
            for tail in ["", " status", " install --to", " --help", " nonsense"] {
                let typed = format!("omacharts {}{tail}", noun.name);
                let args: Vec<String> = typed.split_whitespace().map(String::from).collect();
                assert_eq!(runs_in_the_caller(&args), noun.local, "{typed}");
            }
        }
    }

    /// The bug this is here for: with a window open, `skill` was handed to it,
    /// so `CODEX_HOME` came from the window's environment and a relative
    /// `--to` resolved against the window's working directory — never the
    /// directory the person was standing in.
    /// A relative path to a file is made absolute where it was typed, in
    /// front of launch options too; a backup's name is left as it is.
    #[test]
    fn a_relative_file_to_restore_is_settled_where_it_was_typed() {
        let dir = std::env::temp_dir().join(format!("omacharts-caller-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("theirs.db");
        std::fs::write(&file, b"x").unwrap();
        let here = std::env::current_dir().unwrap();
        let relative = pathdiff(&file, &here);
        let line = |tail: &[&str]| {
            let mut args = vec!["omacharts".to_string(), "--provider".into(), "yahoo".into()];
            args.extend(tail.iter().map(|s| s.to_string()));
            args
        };
        let settled = caller_paths(line(&["backup", "restore", &relative]));
        let settled = std::path::Path::new(&settled[5]);
        assert!(settled.is_absolute(), "{}", settled.display());
        assert_eq!(settled.canonicalize().unwrap(), file.canonicalize().unwrap());
        let named = caller_paths(line(&["backup", "restore", "settings-20261021-140307"]));
        assert_eq!(named[5], "settings-20261021-140307");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `to`, relative to `from`, with as many `..` as it takes.
    fn pathdiff(to: &std::path::Path, from: &std::path::Path) -> String {
        let up = from.components().count();
        let mut out = "../".repeat(up);
        out.push_str(to.strip_prefix("/").unwrap().to_str().unwrap());
        out
    }

    #[test]
    fn skill_is_a_caller_local_noun() {
        let skill = spec::SURFACE.iter().find(|noun| noun.name == "skill").expect("a skill noun");
        assert!(skill.local);
    }

    #[test]
    fn a_symbol_or_a_bare_option_is_not_a_caller_local_command() {
        for typed in ["omacharts", "omacharts NVDA", "omacharts --help", "omacharts --version"] {
            let args: Vec<String> = typed.split_whitespace().map(String::from).collect();
            assert!(!runs_in_the_caller(&args), "{typed}");
        }
    }

    #[test]
    fn the_payload_carries_the_palettes_ink() {
        let store = Store::memory().unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&colors_json(&store)).unwrap();
        for key in ["text", "muted", "up", "down", "flat", "hover"] {
            let value = parsed[key].as_str().unwrap_or_default();
            assert!(value.starts_with('#') && value.len() >= 7, "{key}: {value:?}");
        }
        assert_ne!(parsed["up"], parsed["down"], "up and down must differ");
        for way in ["up", "down", "flat"] {
            for part in ["fill", "label"] {
                let value = parsed["tags"][way][part].as_str().unwrap_or_default();
                assert!(value.starts_with('#') && value.len() >= 7, "tags.{way}.{part}: {value:?}");
            }
        }

        // The bar reads a rise the way the window does.
        store.set_setting_bool(crate::chart_defaults::SETTING_SWAP_COLOURS, true);
        let red: serde_json::Value = serde_json::from_str(&colors_json(&store)).unwrap();
        assert_eq!((&red["up"], &red["down"]), (&parsed["down"], &parsed["up"]));
        assert_eq!(
            (&red["tags"]["up"], &red["tags"]["down"]),
            (&parsed["tags"]["down"], &parsed["tags"]["up"])
        );
    }

    /// The scheme chosen in the window reaches the bar: somebody who reads a
    /// rise as red reads it that way in the bar too, and still does when it
    /// was an older version that wrote the choice down, as a scheme of its
    /// own.
    #[test]
    fn the_payload_follows_whichever_bar_scheme_was_chosen() {
        let store = Store::memory().unwrap();
        let theme: serde_json::Value = serde_json::from_str(&colors_json(&store)).unwrap();
        store.set_setting(crate::theming::SETTING_BARS, omacharts_engine::theme::THEME_RED_UP_ID);
        let chosen: serde_json::Value = serde_json::from_str(&colors_json(&store)).unwrap();
        assert_ne!(chosen["up"], theme["up"]);
        assert_ne!(chosen["down"], theme["down"]);
        // Surfaces and text are the theme's, whatever the candles wear.
        assert_eq!(chosen["text"], theme["text"]);
        assert_eq!(chosen["hover"], theme["hover"]);
    }

    /// Every palette on offer — vivid, soft, quiet and monochrome — reaches
    /// the widget whole: the change text, the sparklines (which
    /// are drawn in the same up and down) and the pill all come from the
    /// chosen scheme's colours, by the same rules the chart applies to them.
    #[test]
    fn every_scheme_on_offer_reaches_the_widget() {
        use omacharts_engine::{ink::legible, Tag};
        let store = Store::memory().unwrap();
        let theming = crate::theming::Theming::load(&store);
        let schemes = omacharts_engine::theme::bar_schemes(&theming.theme());
        assert_eq!(schemes.len(), omacharts_engine::BarColouring::ALL.len());
        for scheme in schemes {
            store.set_setting(crate::theming::SETTING_BARS, &scheme.id);
            let sent: serde_json::Value = serde_json::from_str(&colors_json(&store)).unwrap();
            let theme = crate::theming::Theming::load(&store);
            let ui = theme.theme().ui;
            let hover = sent["hover"].as_str().unwrap().to_string();
            let grounds = [ui.background.as_str(), ui.surface.as_str(), hover.as_str()];
            for (way, colour) in [("up", &scheme.up), ("down", &scheme.down)] {
                assert_eq!(sent[way], legible(colour, &grounds).as_str(), "{}: {way}", scheme.id);
                let tag = Tag::on(colour);
                assert_eq!(sent["tags"][way]["fill"], tag.fill.as_str(), "{}: {way} pill", scheme.id);
                assert_eq!(sent["tags"][way]["label"], tag.label.as_str(), "{}: {way} label", scheme.id);
            }
        }
    }

    #[test]
    fn strings_are_escaped() {
        assert_eq!(json_string("plain"), "\"plain\"");
        assert_eq!(json_string("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(json_string("back\\slash"), "\"back\\\\slash\"");
        assert_eq!(json_string("two\nlines"), "\"two\\nlines\"");
        assert_eq!(json_string("bell\u{7}"), "\"bell\\u0007\"");
    }

    #[test]
    fn a_section_name_with_quotes_does_not_break_the_json() {
        let store = Store::memory().unwrap();
        let id = store
            .add_section(crate::store::DEFAULT_WATCHLIST, "My \"best\" picks")
            .unwrap();
        store.add_to_section(id, "ES", None);

        let name = json_string(&store.watchlist()[0].name);
        let parsed: serde_json::Value = serde_json::from_str(&name).unwrap();
        assert_eq!(parsed.as_str().unwrap(), "My \"best\" picks");
    }

    #[test]
    fn an_entry_without_bars_reports_no_quote_rather_than_zero() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let instrument = index.find("ES", None).unwrap();

        let json = entry_json(&store, Some(&provider), instrument);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed["last"].is_null(), "a missing price must not read as 0");
        assert_eq!(parsed["symbol"], "ES");
        assert_eq!(parsed["kind"], "Futures");
    }

    /// `watchlist add` takes anything in the catalogue, so the feed has to be
    /// able to name anything in the catalogue. It used to resolve against the
    /// curated few hundred instead, which dropped every mid-cap somebody had
    /// put on their bar — and dropped it mid-array, so the comma that row had
    /// already been counted for went out with nothing in front of it. FOXF
    /// first, because that is the position that makes the JSON unparseable.
    #[test]
    fn the_feed_names_every_symbol_a_watchlist_can_hold() {
        let store = Store::memory().unwrap();
        store.add_to_section(ROOT_SECTION, "FOXF", None);
        store.add_to_section(ROOT_SECTION, "AAPL", None);

        let json = watchlist_json(&store, false, None);
        let parsed: serde_json::Value =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"));

        let entries = parsed["sections"][0]["entries"].as_array().expect("entries");
        let symbols: Vec<&str> = entries.iter().filter_map(|e| e["symbol"].as_str()).collect();
        assert_eq!(symbols, ["FOXF", "AAPL"], "a long-tail listing belongs on the bar");
    }

    /// The widget hands these three fields straight back as `omacharts SAP DE`
    /// when somebody clicks the row, and `SearchIndex::find` matches on the
    /// ticker and the suffix as two things. Emitting `SAP.DE` as the symbol
    /// would read as a ticker nobody lists and quietly open nothing.
    #[test]
    fn a_listing_abroad_carries_its_suffix_apart_from_its_ticker() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let instrument = index.find("SAP", Some("DE")).unwrap();

        let parsed: serde_json::Value =
            serde_json::from_str(&entry_json(&store, Some(&provider), instrument)).unwrap();
        assert_eq!(parsed["symbol"], "SAP", "the ticker alone, for looking it up again");
        assert_eq!(parsed["suffix"], "DE");
        assert_eq!(parsed["display"], "SAP.DE", "and the spelling people read");
    }

    #[test]
    fn a_row_carries_a_short_series_for_its_sparkline() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let instrument = index.find("ES", None).unwrap();
        let key = cache_key(&provider, instrument).unwrap();

        // More history than the sparkline wants, so it has to take the tail.
        let bars: Vec<omacharts_engine::Bar> = (0..100)
            .map(|i| omacharts_engine::Bar {
                ts: (i + 1) * 86_400,
                open: i as f64,
                high: i as f64,
                low: i as f64,
                close: i as f64,
                volume: 1.0,
            })
            .collect();
        store.write_bars(&key, Timeframe::days(1), &bars);

        let parsed: serde_json::Value =
            serde_json::from_str(&entry_json(&store, Some(&provider), instrument)).unwrap();
        let spark = parsed["spark"].as_array().unwrap();
        assert_eq!(spark.len(), SPARK_POINTS);
        assert_eq!(spark.last().unwrap().as_f64().unwrap(), 99.0, "the tail, not the start");
    }

    #[test]
    fn a_row_with_nothing_to_draw_has_no_series() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let instrument = index.find("ES", None).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_str(&entry_json(&store, Some(&provider), instrument)).unwrap();
        assert!(parsed["spark"].is_null(), "an absent series beats an empty one");
    }

    #[test]
    fn an_entry_with_bars_reports_its_move() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let instrument = index.find("ES", None).unwrap();
        let key = cache_key(&provider, instrument).unwrap();

        let bar = |ts, close| omacharts_engine::Bar {
            ts,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        };
        store.write_bars(&key, Timeframe::days(1), &[bar(86_400, 100.0), bar(172_800, 110.0)]);

        let parsed: serde_json::Value =
            serde_json::from_str(&entry_json(&store, Some(&provider), instrument)).unwrap();
        assert_eq!(parsed["last"].as_f64().unwrap(), 110.0);
        assert_eq!(parsed["change"].as_f64().unwrap(), 10.0);
        assert!((parsed["changePct"].as_f64().unwrap() - 10.0).abs() < 1e-6);
    }

    // -- refreshing the widget's rows ---------------------------------------

    /// Wednesday 2026-10-14, 11:00 in New York: US shares trading.
    const OPEN: i64 = 1_791_990_000;
    /// Saturday 2026-10-17, noon in New York: nothing but crypto trading.
    const SATURDAY: i64 = 1_792_252_800;

    fn listed(symbol: &str) -> Instrument {
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let mut instrument = index.find("AAPL", None).unwrap().clone();
        instrument.symbol = symbol.to_string();
        instrument
    }

    /// `symbol` with two daily bars cached, last fetched at `fetched_at`.
    fn cached(store: &Store, provider: &dyn Provider, symbol: &str, fetched_at: i64) -> Instrument {
        let instrument = listed(symbol);
        let key = cache_key(provider, &instrument).unwrap();
        let bar = |ts| omacharts_engine::Bar { ts, open: 1.0, high: 1.0, low: 1.0, close: 1.0, volume: 1.0 };
        store.write_bars(&key, Timeframe::days(1), &[bar(86_400), bar(172_800)]);
        store.backdate(&key, Timeframe::days(1), fetched_at);
        instrument
    }

    fn batched(plan: &Refresh) -> Vec<Vec<&str>> {
        plan.closes.iter().map(|b| b.iter().map(|l| l.symbol.as_str()).collect()).collect()
    }

    /// One row due brings the rows over halfway to due with it, in the one
    /// request it costs anyway, so that they fall due together from then on.
    /// A row fetched a minute ago stays out, whether by its bars or a batch.
    #[test]
    fn one_stale_row_brings_the_rows_nearly_due_in_one_request() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let rows = [
            cached(&store, &provider, "FRESH", OPEN - 60),
            cached(&store, &provider, "BATCHED", OPEN - 3_600),
            cached(&store, &provider, "HALFWAY", OPEN - 600),
            cached(&store, &provider, "STALE", OPEN - 3_600),
        ];
        let closes = omacharts_engine::Closes {
            symbol: "BATCHED".into(), last: 2.0, previous: 1.0, at: OPEN, previous_at: OPEN - 86_400,
        };
        store.write_closes("yahoo:BATCHED", &closes);
        store.backdate_closes("yahoo:BATCHED", OPEN - 60);
        let plan = plan_refresh(&store, &provider, &rows, OPEN, MAX_BATCHES);
        assert!(plan.bars.is_empty());
        assert_eq!(batched(&plan), vec![vec!["STALE", "HALFWAY"]], "stalest first, one request");
    }

    /// Yahoo takes twenty to a request, and a run sends at most three.
    #[test]
    fn a_long_list_is_cut_into_batches_the_provider_takes() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let rows: Vec<Instrument> =
            (0..70).map(|i| cached(&store, &provider, &format!("S{i:02}"), OPEN - 3_600 - i)).collect();
        let plan = plan_refresh(&store, &provider, &rows, OPEN, MAX_BATCHES);
        let sizes: Vec<usize> = plan.closes.iter().map(Vec::len).collect();
        assert_eq!(sizes, vec![20, 20, 20]);
        assert_eq!(plan.closes[0][0].symbol, "S69", "the stalest go first; the rest next run");
    }

    /// Saturday: a shut market is asked for nothing while its close is
    /// recent and once a day otherwise, so a widget left off since Thursday
    /// does not show Thursday all weekend. A coin trades through it, and
    /// brings no shut row with it that is not due.
    #[test]
    fn a_shut_market_is_asked_once_a_day_at_most() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let friday = cached(&store, &provider, "FRI", SATURDAY - 3 * 3_600);
        let thursday = cached(&store, &provider, "THU", SATURDAY - 2 * 86_400);
        let coin = Instrument { kind: omacharts_engine::InstrumentKind::Crypto, ..listed("BTC") };
        let key = cache_key(&provider, &coin).unwrap();
        let bar = |ts| omacharts_engine::Bar { ts, open: 1.0, high: 1.0, low: 1.0, close: 1.0, volume: 1.0 };
        store.write_bars(&key, Timeframe::days(1), &[bar(86_400), bar(172_800)]);
        store.backdate(&key, Timeframe::days(1), SATURDAY - 3_600);

        let plan = plan_refresh(&store, &provider, &[friday, thursday, coin], SATURDAY, MAX_BATCHES);
        assert_eq!(batched(&plan), vec![vec!["THU", "BTC-USD"]]);
    }

    /// thinkorswim streams, but not into a widget process with no window: a
    /// stale row there is fetched by its bars, as it always was, or its
    /// price would stop at the first one fetched.
    #[test]
    fn a_streamed_feed_still_plans_its_stale_rows() {
        let store = Store::memory().unwrap();
        let provider = omacharts_engine::providers::Tos::new();
        let row = cached(&store, &provider, "AAPL", OPEN - 3_600);
        let plan = plan_refresh(&store, &provider, std::slice::from_ref(&row), OPEN, MAX_BATCHES);
        assert_eq!((plan.bars.len(), plan.closes.len()), (1, 0));
    }

    /// A row the batch left out goes to its bars, at the cadence a chart
    /// keeps, rather than sitting on the price it had for good; a day later
    /// the batch gets another try.
    #[test]
    fn a_row_the_batch_left_out_gets_its_bars() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let row = cached(&store, &provider, "GONE", OPEN - 3_600);
        let key = cache_key(&provider, &row).unwrap();
        store.mark_closes_asked(&key);
        store.backdate_closes(&key, OPEN - 60);
        let plan = plan_refresh(&store, &provider, std::slice::from_ref(&row), OPEN, MAX_BATCHES);
        assert_eq!(plan.bars.len(), 1, "due by its bars, fetched an hour ago");
        assert!(plan.closes.is_empty());

        store.backdate_closes(&key, OPEN - 2 * 86_400);
        let plan = plan_refresh(&store, &provider, &[row], OPEN, MAX_BATCHES);
        assert_eq!(batched(&plan), vec![vec!["GONE"]]);
    }

    /// EURUSD on Thursday 2026-10-15 at 10:57 UTC. The bars stamp its days
    /// at London midnight, 23:00 UTC the evening before, today's included;
    /// the batch's closes, taken from Yahoo's own answer, must land on the
    /// same day rather than a day after it, or the move is measured against
    /// today's own price and the line draws today twice.
    #[test]
    fn an_fx_batch_and_its_bars_agree_on_the_day() {
        let store = Store::memory().unwrap();
        let key = "yahoo:EURUSD=X";
        let bar = |ts, close| omacharts_engine::Bar { ts, open: close, high: close, low: close, close, volume: 0.0 };
        let (tuesday, wednesday, thursday) = (1_791_846_000, 1_791_932_400, 1_792_018_800);
        store.write_bars(key, Timeframe::days(1), &[bar(tuesday, 1.116), bar(wednesday, 1.1204), bar(thursday, 1.1210)]);
        store.backdate(key, Timeframe::days(1), thursday + 3_600);
        let body = serde_json::json!({ "EURUSD=X": { "symbol": "EURUSD=X",
            "timestamp": [tuesday, wednesday, 1_792_061_850],
            "close": [1.116, 1.1204, 1.1217] } });
        let closes = omacharts_engine::providers::yahoo::parse_spark(&body).unwrap();
        store.write_closes(key, &closes[0]);

        let eurusd = Instrument { kind: omacharts_engine::InstrumentKind::Fx, ..listed("EURUSD") };
        let q = quote_at(&store, key, &eurusd).unwrap();
        assert_eq!(q.last, 1.1217);
        assert!((q.change - 0.0013).abs() < 1e-9, "against Wednesday, not today: {}", q.change);
        assert_eq!(q.as_of, thursday);

        let parsed: serde_json::Value =
            serde_json::from_str(&entry_json(&store, Some(&Yahoo::new()), &eurusd)).unwrap();
        let spark: Vec<f64> =
            parsed["spark"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert_eq!(spark, vec![1.116, 1.1204, 1.1217], "today once, at the batch's price");

        // A chart fetched after the batch has the fresher price for the day.
        let fresher = [bar(tuesday, 1.116), bar(wednesday, 1.1204), bar(thursday, 1.1220)];
        store.write_bars(key, Timeframe::days(1), &fresher);
        store.backdate(key, Timeframe::days(1), thursday + 7_200);
        store.backdate_closes(key, thursday + 60);
        assert_eq!(quote_at(&store, key, &eurusd).unwrap().last, 1.1220);
    }

    /// FX's session opens at London midnight: 23:00 UTC in summer, 00:00 in
    /// winter. A stamp from either side of the clock change is the same
    /// session, where its UTC date would put the two a day apart.
    #[test]
    fn a_session_keeps_its_day_across_the_clock_change() {
        let (thursday_summer, thursday_winter) = (1_792_018_800, 1_792_022_400);
        assert_eq!(session_day(thursday_summer), session_day(thursday_winter));
        assert_ne!(thursday_summer.div_euclid(86_400), thursday_winter.div_euclid(86_400));
    }

    /// A batch that skipped a session: the bars' close in the gap is the
    /// previous one, not the batch's, which is two sessions old.
    #[test]
    fn a_batch_missing_a_session_takes_the_previous_close_from_the_bars() {
        let store = Store::memory().unwrap();
        let key = "yahoo:BTC-USD";
        let coin = Instrument { kind: omacharts_engine::InstrumentKind::Crypto, ..listed("BTC") };
        let bar = |day: i64, close| omacharts_engine::Bar { ts: day * 86_400, open: close, high: close, low: close, close, volume: 1.0 };
        store.write_bars(key, Timeframe::days(1), &[bar(1, 100.0), bar(2, 110.0)]);
        store.write_closes(key, &omacharts_engine::Closes {
            symbol: "BTC-USD".into(), last: 111.0, previous: 100.0, at: 3 * 86_400, previous_at: 86_400,
        });
        let q = quote_at(&store, key, &coin).unwrap();
        assert_eq!((q.last, q.change), (111.0, 1.0), "against day 2's close, not day 1's");

        // With no gap the batch's own previous close stands, though the bars
        // were fetched mid-session and hold an earlier price for that day.
        store.write_closes(key, &omacharts_engine::Closes {
            symbol: "BTC-USD".into(), last: 111.0, previous: 109.0, at: 3 * 86_400, previous_at: 2 * 86_400,
        });
        assert_eq!(quote_at(&store, key, &coin).unwrap().change, 2.0);
    }

    /// A chart's intraday close stands in for the latest one when it was
    /// fetched later, while its market traded, and falls in the same trading
    /// day, in the part of it a daily bar holds.
    #[test]
    fn a_chart_fetched_later_moves_the_quote() {
        use omacharts_engine::InstrumentKind::{Crypto, FutureRoot};
        let gc = Instrument { kind: FutureRoot, ..listed("GC") };
        let btc = Instrument { kind: Crypto, ..listed("BTC") };
        let adbe = listed("ADBE");
        let shel = Instrument { suffix: Some("L".into()), currency: Some("GBP".into()), ..listed("SHEL") };
        // Tuesday 2026-11-03, as each market stamps its day: GC at midnight
        // in New York, a coin at midnight UTC, ADBE at its open, SHEL.L at its.
        let tue = 1_793_664_000;
        let (gc_tue, us_tue, lse_tue) = (tue + 5 * 3_600, tue + 52_200, tue + 8 * 3_600);
        let h = 3_600;
        // (case, instrument, key, daily closes, daily fetched, batch a
        // session past them as (last, previous, fetched), hourly bar,
        // hourly fetched, expected (last, change))
        type Case<'a> = (&'a str, &'a Instrument, &'a str, [(i64, f64); 2], i64, Option<(f64, f64, i64)>, (i64, f64), i64, (f64, f64));
        let cases: [Case; 8] = [
            ("chart after the daily bars", &gc, "yahoo:GC=F", [(gc_tue - 86_400, 3969.6), (gc_tue, 3918.4)], gc_tue + 30_000,
             None, (gc_tue + 33_600, 3959.2), gc_tue + 33_700, (3959.2, 3959.2 - 3969.6)),
            ("daily bars after the chart", &gc, "yahoo:GC=F", [(gc_tue - 86_400, 3969.6), (gc_tue, 3918.4)], gc_tue + 34_000,
             None, (gc_tue + 33_600, 3959.2), gc_tue + 33_700, (3918.4, 3918.4 - 3969.6)),
            ("coin late in the UTC day", &btc, "yahoo:BTC-USD", [(tue - 86_400, 100.0), (tue, 101.0)], tue + h,
             None, (tue + 22 * h, 104.0), tue + 22 * h + 60, (104.0, 4.0)),
            ("chart after the batch", &btc, "yahoo:BTC-USD", [(tue - 86_400, 76_000.0), (tue, 77_000.0)], tue + 34_000,
             Some((78_050.0, 77_345.0, tue + 86_400 + 26_695)), (tue + 86_400 + 25_200, 78_100.0), tue + 86_400 + 26_878, (78_100.0, 755.0)),
            ("batch after the chart", &btc, "yahoo:BTC-USD", [(tue - 86_400, 76_000.0), (tue, 77_000.0)], tue + 34_000,
             Some((78_050.0, 77_345.0, tue + 86_400 + 27_000)), (tue + 86_400 + 25_200, 78_100.0), tue + 86_400 + 26_878, (78_050.0, 705.0)),
            ("share in regular hours", &adbe, "yahoo:ADBE", [(us_tue - 86_400, 100.0), (us_tue, 101.0)], us_tue + h,
             None, (tue + 20 * h + 1_800, 102.0), tue + 20 * h + 2_700, (102.0, 2.0)),
            ("share's post-market", &adbe, "yahoo:ADBE", [(us_tue - 86_400, 100.0), (us_tue, 101.0)], us_tue + h,
             None, (tue + 21 * h, 103.0), tue + 21 * h + 300, (101.0, 1.0)),
            ("fetched after the close", &shel, "yahoo:SHEL.L", [(lse_tue - 86_400, 100.0), (lse_tue, 101.0)], lse_tue + h,
             None, (tue + 16 * h, 99.0), tue + 17 * h + 1_800, (101.0, 1.0)),
        ];
        let bar = |(ts, close): (i64, f64)| omacharts_engine::Bar { ts, open: close, high: close, low: close, close, volume: 1.0 };
        let hourly = Timeframe::parse("1h").unwrap();
        for (case, instrument, key, daily, daily_fetched, batch, intraday, intraday_fetched, (last, change)) in cases {
            let store = Store::memory().unwrap();
            store.write_bars(key, Timeframe::days(1), &daily.map(bar));
            store.backdate(key, Timeframe::days(1), daily_fetched);
            if let Some((last, previous, fetched)) = batch {
                let (symbol, previous_at) = (instrument.symbol.clone(), daily[1].0);
                let at = previous_at + 86_400;
                store.write_closes(key, &omacharts_engine::Closes { symbol, last, previous, at, previous_at });
                store.backdate_closes(key, fetched);
            }
            store.write_bars(key, hourly, &[bar(intraday)]);
            store.backdate(key, hourly, intraday_fetched);
            let q = quote_at(&store, key, instrument).unwrap();
            assert_eq!(q.last, last, "{case}");
            assert!((q.change - change).abs() < 1e-9, "{case}: change {}", q.change);
        }
    }

    /// An instant on Chicago's wall clock, where ES keeps its day.
    fn chicago(day: u32, hour: u32, minute: u32) -> i64 {
        use chrono::TimeZone as _;
        chrono_tz::America::Chicago.with_ymd_and_hms(2026, 11, day, hour, minute, 0).single().unwrap().timestamp()
    }

    fn es() -> Instrument {
        Instrument { kind: omacharts_engine::InstrumentKind::FutureRoot, ..listed("ES") }
    }

    fn flat(ts: i64, close: f64) -> omacharts_engine::Bar {
        omacharts_engine::Bar { ts, open: close, high: close, low: close, close, volume: 1.0 }
    }

    /// ES's daily bars for Monday 16 and Tuesday 17 November, stamped at
    /// midnight UTC, as a streamed feed left them: fetched at `fetched_at`.
    fn es_daily(store: &Store, key: &str, tuesday_close: f64, fetched_at: i64) {
        let midnight = |day: u32| chicago(day - 1, 18, 0);
        store.write_bars(key, Timeframe::days(1), &[flat(midnight(16), 5000.0), flat(midnight(17), tuesday_close)]);
        store.backdate(key, Timeframe::days(1), fetched_at);
    }

    /// Wednesday 18 November, 02:44 in Chicago: ES on a streamed feed in
    /// the overnight session, its daily bars last fetched on Tuesday
    /// morning, mid-session, at 4950. Against Monday's 5000 that is -1%,
    /// Tuesday's move as of Tuesday morning, shown as Wednesday's.
    /// Wednesday's move is its last trade against Tuesday's close: read off
    /// the chart's own bars when they hold it, and otherwise nothing at
    /// all, never the stale figure.
    #[test]
    fn a_new_session_on_a_partial_daily_is_measured_from_a_close_it_can_trust() {
        let key = "stream:ES";
        let two = Timeframe::parse("2m").unwrap();
        let now = chicago(18, 2, 44);
        // (case, Tuesday's 2m bars, expected (last, change))
        let cases: [(&str, &[(i64, f64)], Option<(f64, f64)>); 3] = [
            ("the chart holds Tuesday's close", &[(chicago(17, 15, 58), 5005.0)], Some((5010.0, 5.0))),
            ("the chart holds Wednesday alone", &[], None),
            ("the chart stops before Tuesday's close", &[(chicago(17, 14, 0), 4990.0)], None),
        ];
        for (case, tuesday, expected) in cases {
            let store = Store::memory().unwrap();
            es_daily(&store, key, 4950.0, chicago(17, 9, 0));
            let mut bars: Vec<_> = tuesday.iter().map(|&(ts, close)| flat(ts, close)).collect();
            bars.push(flat(now, 5010.0));
            store.write_bars(key, two, &bars);
            store.backdate(key, two, now + 60);
            let q = quote_at(&store, key, &es()).map(|q| (q.last, q.change, q.as_of));
            assert_eq!(q.map(|(last, change, _)| (last, change)), expected, "{case}");
            if let Some((_, _, as_of)) = q {
                assert_eq!(as_of, now, "{case}: Wednesday's, so a trade keeps it moving");
            }
        }
    }

    /// Tuesday's daily bar fetched once Tuesday had closed is its close,
    /// and Wednesday's first trades are measured from it, on Wednesday
    /// morning or any time before the daily bars catch up.
    #[test]
    fn a_new_session_on_a_settled_daily_is_measured_from_its_close() {
        let (store, key, two) = (Store::memory().unwrap(), "stream:ES", Timeframe::parse("2m").unwrap());
        es_daily(&store, key, 4990.0, chicago(17, 16, 30));
        let now = chicago(18, 2, 44);
        store.write_bars(key, two, &[flat(now, 5010.0)]);
        store.backdate(key, two, now + 60);
        let q = quote_at(&store, key, &es()).unwrap();
        assert_eq!((q.last, q.as_of), (5010.0, now));
        assert!((q.change - 20.0).abs() < 1e-9, "against Tuesday's settled close: {}", q.change);

        // Fetched before a session it skipped had closed, the newest daily
        // bar is two sessions back, and its close is not the previous one.
        let thursday = chicago(19, 2, 44);
        store.write_bars(key, two, &[flat(thursday, 5020.0)]);
        store.backdate(key, two, thursday + 60);
        assert!(quote_at(&store, key, &es()).is_none(), "Wednesday's close is nowhere");
    }

    /// GC's daily bar for Tuesday fetched at 13:53 in New York, and an hourly
    /// bar from Tuesday evening, which is Wednesday's session. It stands in
    /// for nothing of Tuesday's; nor is Wednesday measured from a close
    /// fetched mid-session.
    #[test]
    fn a_futures_evening_on_a_partial_daily_shows_no_move() {
        let store = Store::memory().unwrap();
        let (key, tue, h) = ("yahoo:GC=F", 1_793_664_000, 3_600);
        let gc = Instrument { kind: omacharts_engine::InstrumentKind::FutureRoot, ..listed("GC") };
        let gc_tue = tue + 5 * h;
        store.write_bars(key, Timeframe::days(1), &[flat(gc_tue - 86_400, 3969.6), flat(gc_tue, 3959.8)]);
        store.backdate(key, Timeframe::days(1), gc_tue + 50_000);
        let hourly = Timeframe::parse("1h").unwrap();
        store.write_bars(key, hourly, &[flat(tue + 23 * h, 3990.0)]);
        store.backdate(key, hourly, tue + 23 * h + 600);
        assert!(quote_at(&store, key, &gc).is_none());
    }

    /// A share's pre-market is no session of its own: its prints are left
    /// out of a daily bar, so the move stays the last regular session's.
    #[test]
    fn a_shares_pre_market_keeps_the_last_sessions_move() {
        let store = Store::memory().unwrap();
        let (key, adbe) = ("yahoo:ADBE", listed("ADBE"));
        let (tue, h) = (1_793_664_000, 3_600);
        let us_tue = tue + 52_200;
        store.write_bars(key, Timeframe::days(1), &[flat(us_tue - 86_400, 100.0), flat(us_tue, 101.0)]);
        store.backdate(key, Timeframe::days(1), us_tue + 8 * h);
        let hourly = Timeframe::parse("1h").unwrap();
        let wednesday_pre = tue + 86_400 + 11 * h;
        store.write_bars(key, hourly, &[flat(wednesday_pre, 104.0)]);
        store.backdate(key, hourly, wednesday_pre + 60);
        let q = quote_at(&store, key, &adbe).unwrap();
        assert_eq!((q.last, q.change), (101.0, 1.0));
    }

    /// When ES's daily bars are behind, and for which session: once Tuesday
    /// has closed on a bar fetched Tuesday morning, and once Wednesday has
    /// opened on Tuesday's; never while Tuesday's is still trading, or once
    /// it was fetched after the close, or over a weekend on Friday's.
    #[test]
    fn daily_bars_are_stale_once_their_session_is_over() {
        let (key, es) = ("stream:ES", es());
        let date = |day| NaiveDate::from_ymd_opt(2026, 11, day).unwrap();
        let store = Store::memory().unwrap();
        assert_eq!(stale_daily(&store, key, &es, chicago(17, 12, 0)), None, "nothing cached");
        es_daily(&store, key, 4950.0, chicago(17, 9, 0));
        assert_eq!(stale_daily(&store, key, &es, chicago(17, 12, 0)), None, "still trading");
        assert_eq!(stale_daily(&store, key, &es, chicago(17, 16, 30)), Some(date(17)), "closed since");
        assert_eq!(stale_daily(&store, key, &es, chicago(18, 2, 44)), Some(date(18)), "a session on");

        es_daily(&store, key, 4990.0, chicago(17, 16, 30));
        assert_eq!(stale_daily(&store, key, &es, chicago(17, 16, 45)), None, "settled");
        assert_eq!(stale_daily(&store, key, &es, chicago(17, 17, 5)), Some(date(18)), "Wednesday open");

        let friday = |day: u32| chicago(day - 1, 18, 0);
        store.write_bars(key, Timeframe::days(1), &[flat(friday(19), 1.0), flat(friday(20), 1.0)]);
        store.backdate(key, Timeframe::days(1), chicago(20, 16, 30));
        assert_eq!(stale_daily(&store, key, &es, chicago(21, 12, 0)), None, "Saturday");
        assert_eq!(stale_daily(&store, key, &es, chicago(22, 17, 30)), Some(date(23)), "Sunday evening is Monday");
    }

    #[test]
    fn one_bar_is_not_enough_for_a_change() {
        let store = Store::memory().unwrap();
        let provider = Yahoo::new();
        let index = SearchIndex::new(omacharts_engine::symbols::seed());
        let instrument = index.find("ES", None).unwrap();
        let key = cache_key(&provider, instrument).unwrap();
        store.write_bars(
            &key,
            Timeframe::days(1),
            &[omacharts_engine::Bar {
                ts: 86_400,
                open: 100.0,
                high: 100.0,
                low: 100.0,
                close: 100.0,
                volume: 1.0,
            }],
        );
        assert!(quote(&store, &provider, instrument).is_none());
    }
}
