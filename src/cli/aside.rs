//! `--desk`: a command on a desk that is not the one on screen.
//!
//! What a command reads and changes of a desk is what the window wrote down
//! for the desk on screen (see [`crate::desks`]). So the desk named is put
//! in that place, in what is written down and nowhere else, the command
//! runs, and the desk that was there is put back. The window goes on showing
//! what it showed, and is told afterwards what changed.
//!
//! What only a chart on screen can answer, its bars, a picture, a zoom, is
//! refused: the desk has to be shown first.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use omacharts_engine::{Instrument, SearchIndex};
use crate::loader::Listing;
use serde_json::{json, Value};

use super::{charts, desks as named, trading, Caller, Fault, Live, Outcome, WindowInfo, Zoomed, ZoomSpan};
use crate::desks::{self, Desk, Id};
use crate::store::Store;
use crate::windows;

/// Run `args` on the desk `selector` names, of the window the command acts
/// on. Nobody can tell from the answer alone which desk that was, so it is
/// said.
pub fn run(args: &[String], store: &Store, live: Option<&dyn Live>, caller: &dyn Caller, selector: &str) -> Outcome {
    if let Err(fault) = applies(args) {
        return Outcome::failed(fault);
    }
    // Everything a window holds is written down before its desks change
    // places, and nothing is until they are back.
    if let Some(live) = live {
        live.flush_every_workspace();
    }
    let window = charts::target(store);
    let Some(before) = windows::entry(store, window) else {
        return Outcome::failed(Fault::not_found(format!("no window {window}; open the app once")));
    };
    let desk = match named::pick(&before, selector) {
        Ok(desk) => desk,
        Err(fault) => return Outcome::failed(fault),
    };
    let on_screen = desks::on_screen(&before);
    let mut outcome = match desk == on_screen {
        true => super::run_aimed(args, store, live, caller),
        false => {
            let title = title_of(&before, desk);
            windows::update(store, window, |entry| {
                desks::switch(entry, desk);
            });
            let aside = live.map(|live| Aside { live, store, window, desk, title, later: RefCell::default(), reached: RefCell::default(), rebuilt: Cell::default() });
            let outcome = super::run_aimed(args, store, aside.as_ref().map(|aside| aside as &dyn Live), caller);
            windows::update(store, window, |entry| {
                desks::switch(entry, on_screen);
            });
            if let Some(aside) = aside {
                aside.tell(&before);
            }
            outcome
        }
    };
    if outcome.code == super::EXIT_OK
        && let Some(entry) = windows::entry(store, window)
    {
        super::name_in(&mut outcome, "desk", desk, &title_of(&entry, desk));
    }
    outcome
}

fn title_of(window: &Value, id: Id) -> String {
    desks::list(window).into_iter().find(|desk| desk.id == id).map(|Desk { title, .. }| title).unwrap_or_default()
}

/// Whether a command is about one desk. Refused rather than ignored when it
/// is not: an order placed with `--desk` must never go to the account of
/// another one.
fn applies(args: &[String]) -> Result<(), Fault> {
    let words: Vec<&str> = args.iter().skip(1).map(String::as_str).filter(|word| !word.starts_with('-')).collect();
    let feed = |key: &str| key == crate::feeds::SETTING || key == crate::feeds::ONE_FEED;
    match words.as_slice() {
        ["chart" | "chartbook", ..]
        | ["windows" | "desks", "symbol" | "link", ..]
        | ["template", "create", ..]
        | ["trading", "default" | "data", ..] => Ok(()),
        ["config", "set", key, ..] if feed(key) => Ok(()),
        ["desks", ..] => Err(Fault::usage("--desk does not apply to this command; name the desk after it, as in `omacharts desks show Metals`".into())),
        other => Err(Fault::usage(format!(
            "--desk says which desk a command on charts, chartbooks, a desk's symbol, feeds or account acts on; it does not apply to `{}`",
            other.iter().take(2).copied().collect::<Vec<_>>().join(" ")
        ))),
    }
}

/// Something to tell the window once its own desk is back in its place.
type Later = Box<dyn FnOnce(&dyn Live)>;

/// The window, to a command on a desk it is not showing. Nothing here may
/// have the window write itself down, or read itself again, while the other
/// desk is in its place: that waits for [`Aside::tell`].
struct Aside<'a> {
    live: &'a dyn Live,
    store: &'a Store,
    window: windows::Id,
    desk: Id,
    title: String,
    later: RefCell<Vec<Later>>,
    /// The other windows a template reached.
    reached: RefCell<Vec<windows::Id>>,
    /// Whether anything but indicators changed in those.
    rebuilt: Cell<bool>,
}

impl Aside<'_> {
    fn later(&self, tell: impl FnOnce(&dyn Live) + 'static) {
        self.later.borrow_mut().push(Box::new(tell));
    }

    fn not_on_screen(&self) -> Fault {
        Fault::refused(format!(
            "desk {} {:?} is not on screen, and this needs its charts drawn; `omacharts desks show {}` puts it there",
            self.desk, self.title, self.desk
        ))
    }

    /// Tell the window what the command changed, with its own desk, as it
    /// was `before`, in its place again. That desk is read again only when
    /// it changed too, which a template does.
    fn tell(self, before: &Value) {
        let after = windows::entry(self.store, self.window).unwrap_or_default();
        let changed = ["workspace", "symbol", "suffix"].iter().any(|field| before.get(*field) != after.get(*field));
        self.live.desks_changed(changed);
        let reached = self.reached.take();
        if !reached.is_empty() {
            self.live.refresh_windows(&reached, !self.rebuilt.get());
        }
        for tell in self.later.take() {
            tell(self.live);
        }
    }
}

impl Live for Aside<'_> {
    // What the desk holds is read from what is written down, and only from
    // there.

    fn flush_workspace(&self) {}
    fn flush_every_workspace(&self) {}
    fn reload_workspace(&self) {}
    fn adopt_indicators(&self) {}

    fn refresh_windows(&self, ids: &[windows::Id], indicators: bool) {
        self.reached.borrow_mut().extend(ids);
        self.rebuilt.set(self.rebuilt.get() || !indicators);
    }

    fn show_sidebar(&self, shown: bool) {
        let mut workspace = charts::Workspace::load(self.store);
        let active = workspace.active();
        if let Ok(book) = workspace.book_mut(active) {
            book["sidebar_shown"] = json!(shown);
            workspace.save(self.store);
        }
    }

    fn show_drawing_tools(&self, shown: bool) {
        windows::update(self.store, self.window, |entry| entry[crate::ui::window::SHOW_DRAWING_TOOLS] = json!(shown));
    }

    /// The order just stored was chosen for the desk, and every other desk
    /// keeps the one it charted from.
    fn adopt_feed_order(&self) {
        let was = self.live.feed_order_before();
        windows::follow_stored_feeds(self.store, self.window, &was);
        self.later(|live| live.keep_feeds());
    }

    fn choose_account(&self, account: &str) {
        let was = self.store.setting(crate::trading::DEFAULT_ACCOUNT);
        windows::choose_account(self.store, self.window, account);
        if let Some(was) = was.filter(|was| was != account) {
            self.later(move |live| live.keep_account(&was));
        }
    }

    // What is the app's, told to it once the desks are back.

    fn reload_watchlists(&self) {
        self.later(|live| live.reload_watchlists());
    }
    fn adopt_theming(&self) {
        self.later(|live| live.adopt_theming());
    }
    fn adopt_feed(&self) {
        self.later(|live| live.adopt_feed());
    }
    fn adopt_header(&self) {
        self.later(|live| live.adopt_header());
    }
    fn adopt_trading(&self) {
        self.later(|live| live.adopt_trading());
    }

    // What the window answers the same whichever desk is asked about.

    fn window_id(&self) -> Option<windows::Id> {
        self.live.window_id()
    }
    fn window_title(&self) -> Option<String> {
        self.live.window_title()
    }
    fn window_count(&self) -> usize {
        self.live.window_count()
    }
    fn windows(&self) -> Vec<WindowInfo> {
        self.live.windows()
    }
    fn measurement_zone(&self) -> chrono_tz::Tz {
        self.live.measurement_zone()
    }
    fn warm(&self, instruments: &[Instrument]) {
        self.live.warm(instruments);
    }
    fn warm_closes(&self, batches: Vec<Vec<Listing>>) {
        self.live.warm_closes(batches);
    }
    fn symbols(&self) -> Option<Rc<SearchIndex>> {
        self.live.symbols()
    }
    fn learned(&self, instrument: &Instrument) {
        self.live.learned(instrument);
    }
    fn streaming(&self) -> Vec<crate::live::Report> {
        self.live.streaming()
    }
    fn trading_view(&self) -> Option<(crate::trading::View, Vec<(String, crate::trading::Standing)>)> {
        self.live.trading_view()
    }
    fn copy_text(&self, text: &str) -> Result<(), Fault> {
        self.live.copy_text(text)
    }

    // What takes a chart on screen.

    fn measure(
        &self,
        _anchors: Option<(omacharts_engine::Anchor, omacharts_engine::Anchor)>,
    ) -> Result<(String, Option<omacharts_engine::measurement::Measurement>), Fault> {
        Err(self.not_on_screen())
    }
    fn zoom(&self, _span: Option<ZoomSpan>) -> Result<Zoomed, Fault> {
        Err(self.not_on_screen())
    }
    fn profile(&self, _id: Option<u32>, _ts: i64, _merge: bool) -> Result<String, Fault> {
        Err(self.not_on_screen())
    }
    fn expand_profile(&self, _id: Option<u32>, _ts: i64, _expand: bool) -> Result<String, Fault> {
        Err(self.not_on_screen())
    }
    fn profiles(&self, _id: Option<u32>) -> Result<(String, Vec<(omacharts_engine::indicators::Profile, bool)>), Fault> {
        Err(self.not_on_screen())
    }
    fn screenshot(
        &self,
        _whole_book: bool,
        _into: Option<&std::path::Path>,
        _clipboard: bool,
    ) -> Result<(String, std::path::PathBuf), Fault> {
        Err(self.not_on_screen())
    }
    fn show_range(
        &self,
        _range: omacharts_engine::Range,
        _resolution: Option<omacharts_engine::Timeframe>,
    ) -> Result<String, Fault> {
        Err(self.not_on_screen())
    }
    fn read_chart(&self, _chart: u32, _last: usize) -> Result<crate::trading::reading::ChartRead, Fault> {
        Err(self.not_on_screen())
    }
    fn read_range(
        &self,
        _chart: u32,
        _ask: &crate::trading::reading::RangeAsk,
    ) -> Result<crate::trading::reading::RangeRead, Fault> {
        Err(self.not_on_screen())
    }
    fn read_values(
        &self,
        _chart: u32,
        _ask: &crate::trading::reading::ValuesAsk,
    ) -> Result<crate::trading::reading::ValuesRead, Fault> {
        Err(self.not_on_screen())
    }
    fn stream_values(&self, _ask: crate::trading::reading::StreamAsk) -> Result<String, Fault> {
        Err(self.not_on_screen())
    }

    // `applies` lets no order through; nor does this.

    fn trade(&self, _act: trading::Act) -> Result<trading::Said, Fault> {
        Err(self.not_on_screen())
    }
    fn agent(&self, _ask: trading::Ask) -> Result<String, Fault> {
        Err(self.not_on_screen())
    }
}
