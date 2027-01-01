//! What the app holds once, however many windows are open.
//!
//! Whatever holds a connection, a login, a timer or a file is the app's, not
//! a window's: the store, theming and the symbol search, the data feeds and
//! the machinery that keeps them current, the trading desk with its one
//! session per login, dictation's agent, the About and Log windows, the
//! update checks, the bar widget, backups and the cache sweep, and the
//! clipboard. A [`Window`] is what is drawn and what it holds — its charts,
//! chartbooks, rail, drawing tools and trading panel — and what it chooses:
//! which feeds it charts from, in what order, and which account it trades.
//!
//! Each window holds the one [`Shared`], and the [`Shared`] keeps every open
//! window, weakly, so what arrives — bars, ticks, ladders, order updates,
//! the Log — goes to every window that wants it. A feed is built the first
//! time any window charts from it and retired once none does: two windows
//! charting the same symbol from the same feed read and stream it once.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Instant;

use adw::prelude::*;
use gtk::glib;
use omacharts_engine::{FetchFailure, Provider, providers};

use super::{about, dictation, log, Clipboard, Feed, Window};
use super::{BACKFILL_POLL_SECONDS, HIDDEN_DRAIN_WAIT, REFRESH_TICK_SECONDS, THEME_POLL_SECONDS, wants_refresh_timer};
use crate::live::{Change, Live, Series, Written};
use crate::loader::Response;
use crate::store::Store;
use crate::theming::Theming;
use crate::ui::search::SymbolSearch;
use crate::ui::watchlist::DEFAULTS;

/// How many bits of a chart's id are its own, in the id it is known by to
/// the feeds: the rest say which window it is in. A window numbers its
/// charts from one and writes the numbers down with its chartbooks, so two
/// windows have charts of the same number; a feed's streams, ladders and
/// trades are shared by every window, and know a chart by
/// [`Window::watcher`]. The first window's charts are known by their own
/// numbers.
const CHART_BITS: u32 = 22;

/// The app: one per process, built before the first window.
pub struct Shared {
    pub(super) store: Rc<Store>,
    pub(super) index: crate::inventory::Inventory,
    pub(super) theming: Rc<RefCell<Theming>>,
    pub(super) search: Rc<SymbolSearch>,
    /// Every trading service login's session, at most one each, for the life
    /// of the app.
    pub(super) desk: Rc<crate::trading::Desk>,
    /// Every feed some window charts from, one per provider, each with its
    /// loader and, for a feed that streams, its registry. Which of them a
    /// window charts from, and in what order, is the window's.
    feeds: RefCell<Vec<Rc<Feed>>>,
    /// The windows open, in the order they were opened.
    windows: RefCell<Vec<Weak<Window>>>,
    /// The window used last: the one a command acts on.
    last_used: RefCell<Weak<Window>>,
    /// How many windows have been opened, which numbers the next.
    opened: Cell<u32>,
    /// The Log and what the app has said in it.
    pub(super) said: log::Said,
    /// The agent dictation goes to, kept warm.
    pub(super) dictation: dictation::Dispatching,
    /// The About dialog, while it is open.
    pub(super) about: RefCell<Option<Rc<about::About>>>,
    /// What was last copied, waiting to be put down somewhere.
    ///
    /// The app's rather than the system's: a drawing is a moment, a price
    /// and a look, and the only thing that can read one back is this
    /// application. Being the app's also means a copy carries between
    /// charts, chartbooks and windows, which is most of what copying a
    /// drawing is for. An indicator is copied the same way, with its
    /// settings.
    pub(super) clipboard: RefCell<Clipboard>,
    /// A drain is already on a frame clock, so a second wake before it runs
    /// has nothing to add.
    drain_scheduled: Cell<bool>,
    /// The one timer for asking a lost series again, at the earliest retry
    /// due. Replaced rather than added to when a loss is due sooner.
    retry_timer: RefCell<Option<glib::SourceId>>,
    /// The refresh timer is installed, so a feed switch to another polled
    /// feed does not install a second one.
    refresh_timer_on: Cell<bool>,
    /// The first window's first frame has started what waits for one:
    /// signing in, the update checks.
    started: Cell<bool>,
    /// The feed order as it was last stored: what a desk not on screen that
    /// follows it was charting from, when it changes.
    stored_feeds: RefCell<Vec<String>>,
    /// The app is quitting: every window closing now is kept, to open again
    /// next launch, rather than forgotten as Close window forgets one.
    quitting: Cell<bool>,
    /// The computer trading goes through, as the windows show it.
    pub(super) elsewhere: RefCell<Option<super::trading_host::Elsewhere>>,
}

impl Shared {
    /// The app on `store`, with nothing open yet.
    pub fn new(store: Rc<Store>) -> Rc<Shared> {
        store.seed_watchlist_if_empty(DEFAULTS);
        crate::zoom::adopt(&store);
        crate::features::adopt(&store);

        let index = crate::inventory::Inventory::curated();
        let theming = Rc::new(RefCell::new(Theming::load(&store)));
        theming.borrow_mut().carry_over_candle_colours(&store);
        theming.borrow_mut().apply();
        let search = SymbolSearch::new(index.clone());
        // A root opened in the picker asks the feed serving it what it
        // lists, through the order the app charts from.
        let ordered = store.clone();
        search.list_contracts_through(move |root, done| {
            crate::feeds::list_contracts(crate::feeds::order(&ordered), root, done);
        });
        // A ticker nobody listed is asked of the same feeds, and what they
        // know is searchable from then on, here and in every process after.
        let (ordered, found) = (store.clone(), index.clone());
        search.look_up_through(move |guess, answer| {
            let found = found.clone();
            crate::feeds::look_up(crate::feeds::order(&ordered), guess, move |looked| {
                if let Ok(instrument) = &looked {
                    found.add_found(instrument.clone());
                }
                answer(looked.map_err(|why| why.message().to_string()));
            });
        });

        let desk = Rc::new(crate::trading::Desk::new(crate::trading::registry()));
        desk.planned.read(&store);
        let stored_feeds = RefCell::new(crate::feeds::stored_order(&store));
        let shared = Rc::new(Shared {
            stored_feeds,
            store,
            index,
            theming,
            search,
            desk,
            feeds: RefCell::new(Vec::new()),
            windows: RefCell::new(Vec::new()),
            last_used: RefCell::new(Weak::new()),
            opened: Cell::new(0),
            said: log::Said::new(omacharts_engine::log::global()),
            dictation: Default::default(),
            about: RefCell::new(None),
            clipboard: RefCell::new(Clipboard::Empty),
            drain_scheduled: Cell::new(false),
            retry_timer: RefCell::new(None),
            refresh_timer_on: Cell::new(false),
            started: Cell::new(false),
            quitting: Cell::new(false),
            elsewhere: RefCell::default(),
        });
        shared.watch_trading_host();
        shared.watch_trading();
        shared.watch_log();
        shared.wire_theme_polling();
        shared.wire_backfill();
        shared.wire_entitlements();
        shared.wire_rolls();
        // The long tail of listings arrives on a thread once the first
        // window is up: the names you are most likely to type are already in
        // the curated half.
        shared.load_listings();
        shared.keep_listings_current();
        shared
    }

    /// The store every window reads and writes.
    pub fn store(&self) -> &Rc<Store> {
        &self.store
    }

    // -- windows -----------------------------------------------------------

    /// Take `window` in, as the window used last, and say which number it
    /// goes by among the windows: see [`CHART_BITS`].
    pub(super) fn adopt_window(self: &Rc<Self>, window: &Rc<Window>) {
        self.windows.borrow_mut().push(Rc::downgrade(window));
        *self.last_used.borrow_mut() = Rc::downgrade(window);
        // Whichever window has the keyboard is the one used last: the one a
        // command acts on, now and, written down, with no window open.
        let shared = Rc::downgrade(self);
        let used = Rc::downgrade(window);
        window.window.connect_is_active_notify(move |shown| {
            if shown.is_active()
                && let Some(shared) = shared.upgrade()
                && let Some(window) = used.upgrade()
            {
                shared.used(&window);
            }
        });
    }

    /// `window` is the one used last.
    fn used(&self, window: &Rc<Window>) {
        *self.last_used.borrow_mut() = Rc::downgrade(window);
        if !window.forgotten.get() {
            crate::windows::set_last_used(&self.store, window.window_id());
        }
        // What `provider status` calls the feed in use is this window's.
        if let Some(top) = window.feeds.borrow().first() {
            crate::feeds::note_running(top.provider.id());
        }
    }

    /// A number for a window about to be built, never one in use.
    pub(super) fn next_tag(&self) -> u32 {
        let tag = self.opened.get();
        self.opened.set(tag + 1);
        tag
    }

    /// Every window open, in the order they were opened.
    pub fn windows(&self) -> Vec<Rc<Window>> {
        self.windows.borrow().iter().filter_map(Weak::upgrade).collect()
    }

    /// Do `act` to every window open, without making a list of them: what
    /// a tick does, so it costs a tick nothing with one window. A window
    /// opened or closed by `act` is not missed or visited twice.
    pub(super) fn each_window(&self, mut act: impl FnMut(&Rc<Window>)) {
        let mut at = 0;
        loop {
            let window = match self.windows.borrow().get(at) {
                Some(window) => window.upgrade(),
                None => return,
            };
            at += 1;
            if let Some(window) = window {
                act(&window);
            }
        }
    }

    /// The window used last, or the first still open if that one has gone.
    pub fn last_used(&self) -> Option<Rc<Window>> {
        self.last_used.borrow().upgrade().or_else(|| self.windows().into_iter().next())
    }

    /// Do `act` to every window open, in the order they were opened: what a
    /// change to the whole app — a preference, the theme, a watchlist —
    /// asks of each.
    pub fn each(&self, act: impl FnMut(&Rc<Window>)) {
        self.each_window(act);
    }

    /// The window open with this id.
    pub fn window_by_id(&self, id: crate::windows::Id) -> Option<Rc<Window>> {
        self.windows().into_iter().find(|window| window.window_id() == id)
    }

    /// The first window written down that is not open, which is what a
    /// window built without being told which is: see [`Window::build`].
    pub fn unopened_window(&self) -> Option<crate::windows::Id> {
        let open: Vec<crate::windows::Id> = self.windows().iter().map(|window| window.window_id()).collect();
        crate::windows::entries(&self.store).iter().filter_map(|entry| entry["id"].as_u64()).find(|id| !open.contains(id))
    }

    /// An id for a new window: none written down has it, nor any open.
    pub(super) fn new_window_id(&self) -> crate::windows::Id {
        let open: Vec<crate::windows::Id> = self.windows().iter().map(|window| window.window_id()).collect();
        crate::windows::next_id(&self.store, &open)
    }

    /// Open every window written down, in the order they were opened, each
    /// as it was left; or one new window when there are none. The one used
    /// last is used last again, and is the one handed back, for the caller
    /// to put up last, over the others.
    pub fn open_windows(self: &Rc<Self>, app: &adw::Application) -> Option<Rc<Window>> {
        self.open_windows_with(|shared, id| Window::open(app, shared, id))
    }

    /// [`Shared::open_windows`], each window built by `build`.
    pub(super) fn open_windows_with(
        self: &Rc<Self>,
        build: impl Fn(&Rc<Shared>, Option<crate::windows::Id>) -> Rc<Window>,
    ) -> Option<Rc<Window>> {
        let remembered = crate::windows::last_used(&self.store);
        let ids: Vec<crate::windows::Id> =
            crate::windows::entries(&self.store).iter().filter_map(|entry| entry["id"].as_u64()).collect();
        if ids.is_empty() {
            build(self, None);
        }
        for id in ids {
            build(self, Some(id));
        }
        let last = remembered.and_then(|id| self.window_by_id(id)).or_else(|| self.last_used());
        if let Some(last) = &last {
            *self.last_used.borrow_mut() = Rc::downgrade(last);
            for window in self.windows().iter().filter(|window| !Rc::ptr_eq(window, last)) {
                window.window.present();
            }
        }
        last
    }

    /// The window `selector` names among those open: a title or an id.
    pub fn window_named(&self, selector: &str) -> Result<Rc<Window>, crate::cli::Fault> {
        let named: Vec<crate::windows::Named> = self
            .windows()
            .iter()
            .map(|window| crate::windows::Named { id: window.window_id(), title: window.title() })
            .collect();
        let id = crate::cli::pick_window(&named, selector)?;
        self.window_by_id(id).ok_or_else(|| crate::cli::Fault::not_found(format!("no window {id} is open")))
    }

    /// Every window open, as `omacharts windows` lists them.
    pub fn window_infos(&self) -> Vec<crate::cli::WindowInfo> {
        let last = self.last_used();
        self.windows()
            .iter()
            .map(|window| crate::cli::WindowInfo {
                id: window.window_id(),
                title: window.title(),
                custom: window.has_custom_title(),
                symbol: window.window_symbol(),
                linked: window.linked_count().0,
                charts: window.linked_count().1,
                chartbook: window.book_label(window.active.get()),
                feeds: window.own_order(),
                account: window.trades_with().or_else(|| self.store.setting(crate::trading::DEFAULT_ACCOUNT)),
                last_used: last.as_ref().is_some_and(|last| Rc::ptr_eq(last, window)),
            })
            .collect()
    }

    /// A window opened, closed or changed its title: every Windows submenu
    /// lists the windows again.
    pub(super) fn windows_changed(&self) {
        self.each_window(|window| window.fill_window_list());
    }

    /// Quit: every window is written down as it is and closed, and every one
    /// of them opens again next launch. What Ctrl+Q does, from any window.
    pub fn quit(&self) {
        self.quitting.set(true);
        for window in self.windows() {
            window.save_workspace();
        }
        for window in self.windows() {
            window.close_dialogs();
            window.window.close();
        }
    }

    /// Is the app quitting, rather than a window being closed?
    pub fn quitting(&self) -> bool {
        self.quitting.get()
    }

    /// Chart from the feeds each window charts from, as the settings now
    /// have them: a login signed in or out, a feed set up, a flag switched.
    ///
    /// With `origin`, the stored order was just chosen in that window, which
    /// charts from it now; every other window that followed the stored order
    /// keeps the one it charted from, so a window's feeds change only in
    /// that window. Preferences still chooses for every window opened after.
    pub fn adopt_feeds(&self, origin: Option<&Rc<Window>>) {
        let now = crate::feeds::stored_order(&self.store);
        let was = self.stored_feeds.replace(now.clone());
        if let Some(origin) = origin {
            // Nor does it change in the desks not on screen.
            if was != now {
                crate::windows::keep_parked_feeds(&self.store, &was);
            }
            for window in self.windows() {
                match Rc::ptr_eq(&window, origin) {
                    true => window.follow_stored_order(),
                    false => window.keep_own_order(),
                }
            }
        }
        for window in self.windows() {
            window.adopt_feed();
        }
    }

    /// The stored feed order as the windows last knew it.
    pub fn stored_feeds(&self) -> Vec<String> {
        self.stored_feeds.borrow().clone()
    }

    /// Every window keeps the feeds it charts from: the order now stored was
    /// chosen for a desk none of them shows, which is written down already.
    pub fn keep_feeds(&self) {
        *self.stored_feeds.borrow_mut() = crate::feeds::stored_order(&self.store);
        for window in self.windows() {
            window.keep_own_order();
        }
        for window in self.windows() {
            window.adopt_feed();
        }
    }

    /// Read the theme and the bar scheme again, and repaint every window.
    pub fn adopt_theming(&self) {
        self.theming.borrow_mut().reload_selection(&self.store);
        self.each_window(|window| window.restyle());
    }

    /// The windows charting from `feed`.
    fn windows_on(&self, feed: &Rc<Feed>) -> Vec<Rc<Window>> {
        self.windows()
            .into_iter()
            .filter(|window| window.feeds.borrow().iter().any(|own| Rc::ptr_eq(own, feed)))
            .collect()
    }

    /// `window` is closing. Its charts let go of what they streamed, and
    /// the feeds nobody else charts from are retired. The last window
    /// takes everything with it: ten seconds of ticks are in memory and
    /// nowhere else, a feed's threads are still running, and every trading
    /// session is signed out too, so a closed app leaves nothing signed in
    /// at the trading service, waiting no longer than the data session does.
    pub(super) fn window_closing(&self, window: &Rc<Window>) {
        // Closed by itself, with others open, a window is forgotten: Close
        // window, or the desktop's own key for it. The last one, or every
        // one on the way out, is kept as it was, to open again.
        let others = self.windows().iter().any(|open| !Rc::ptr_eq(open, window));
        match others && !self.quitting.get() {
            true => window.forget(),
            false => window.save_workspace(),
        }
        self.windows.borrow_mut().retain(|open| open.upgrade().is_some_and(|open| !Rc::ptr_eq(&open, window)));
        if self.last_used.borrow().upgrade().is_some_and(|used| Rc::ptr_eq(&used, window)) {
            *self.last_used.borrow_mut() = Weak::new();
        }
        // The last one goes with its feeds, which write down what they hold
        // as they are retired.
        if !self.windows().is_empty() {
            window.release_all_panes();
        }
        window.feeds.borrow_mut().clear();
        self.let_go_of_feeds();
        if self.windows().is_empty() {
            self.desk.sign_out_all(crate::trading::SIGN_OUT_WAIT);
            self.stop_dictation();
        }
        self.windows_changed();
    }

    // -- feeds -------------------------------------------------------------

    /// The feed of `provider`, built and wired the first time any window
    /// asks for it, and the same one for every window after: one loader,
    /// one registry of streams and one connection.
    pub(super) fn feed(self: &Rc<Self>, provider: Arc<dyn Provider>) -> Rc<Feed> {
        let kept = self.feeds.borrow().iter().find(|feed| feed.provider.id() == provider.id()).cloned();
        if let Some(kept) = kept {
            kept.read_access();
            return kept;
        }
        let (sender, receiver) = async_channel::unbounded::<Response>();
        let feed = Rc::new(Feed::new(provider, &self.store, sender));
        self.feeds.borrow_mut().push(feed.clone());
        self.wire_responses(Rc::downgrade(&feed), receiver);
        if let Some(live) = &feed.live {
            self.wire_live_of(Rc::downgrade(&feed), live.clone());
        }
        if let Some(at_price) = &feed.at_price {
            self.wire_at_price(at_price.clone());
        }
        if let Some(large) = &feed.large_orders {
            self.wire_large_orders(large.clone());
        }
        feed
    }

    /// Every feed some window charts from.
    pub(super) fn all_feeds(&self) -> Vec<Rc<Feed>> {
        self.feeds.borrow().clone()
    }

    /// Retire the feeds no window charts from any more.
    pub(super) fn let_go_of_feeds(&self) {
        let windows = self.windows();
        let gone: Vec<Rc<Feed>> = {
            let mut feeds = self.feeds.borrow_mut();
            let (kept, gone) = feeds.drain(..).partition(|feed: &Rc<Feed>| {
                windows.iter().any(|window| window.feeds.borrow().iter().any(|own| Rc::ptr_eq(own, feed)))
            });
            *feeds = kept;
            gone
        };
        for feed in &gone {
            Window::retire_feed(feed);
        }
    }

    /// The feed whose cache key this is, among every window's.
    fn feed_of(&self, key: &str) -> Option<Rc<Feed>> {
        self.feeds.borrow().iter().find(|feed| feed.owns(key)).cloned()
    }

    /// Say `entry` in the Log.
    pub(super) fn say(&self, entry: omacharts_engine::log::Entry) {
        self.said.say(entry);
    }

    /// Fold arriving bars into the charts. Runs on the main thread.
    ///
    /// One of these per feed, holding its feed weakly: the feed owns the
    /// loader whose worker owns the sender, so a strong hold here would keep
    /// a retired feed's thread alive for as long as it sent nothing. What a
    /// reply means to the feed — warming the next resolution, a pause after
    /// a refusal, the line in the Log — is done once; what it means to a
    /// chart is done in every window charting from the feed.
    fn wire_responses(self: &Rc<Self>, feed: Weak<Feed>, receiver: async_channel::Receiver<Response>) {
        let shared = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(response) = receiver.recv().await {
                // The feed this reply came from has been retired. Whatever
                // the worker had already sent is for charts that no longer
                // exist in that world, and this task ends with it.
                let Some(feed) = feed.upgrade() else { break };
                if feed.retired.get() {
                    break;
                }
                let Some(shared) = shared.upgrade() else { break };
                let windows = shared.windows_on(&feed);
                match response {
                    // The rail reads the newer of a row's bars and its closes,
                    // so a batch the widget asked for moves its prices too.
                    Response::Closes { keys, failure } => {
                        if !keys.is_empty() {
                            for window in &windows {
                                window.quotes_moved();
                            }
                        }
                        // Any failure, not only a refusal: a batch that came
                        // back with nothing leaves every row in it due, and
                        // the next tick would send it again a minute later.
                        if let Some(failure) = failure {
                            feed.pause_backfill();
                            shared.say(crate::log_words::closes_failed(feed.provider.label(), failure));
                        }
                    }
                    Response::Bars { key, timeframe, bars } => {
                        each_with(&windows, bars, |window, bars| window.present(&key, timeframe, bars, None));
                        // One at a time, each asked for as the last lands.
                        feed.loader.keep_warming(&key, timeframe, |tf| shared.store.coverage(&key, tf).is_some());
                    }
                    Response::Failed { key, timeframe, bars, failure, unasked } => {
                        // The one place a failed fetch is taken in, so the
                        // one place it is logged.
                        let symbol = key.split_once(':').map_or(key.as_str(), |(_, symbol)| symbol);
                        shared.say(crate::log_words::fetch_failed(feed.provider.label(), symbol, timeframe, failure));
                        // A failure shows the same chart and says what went
                        // wrong. Never an empty pane, and never a pane that
                        // blames the symbol for a request that never arrived.
                        //
                        // Unless nobody asked. A refresh that was refused
                        // leaves the chart exactly as it was, because the one
                        // thing this feature must never do is put "rate
                        // limited" in the corner of a chart somebody is
                        // reading happily, about a request they did not make
                        // and cannot act on.
                        if !unasked {
                            each_with(&windows, bars, |window, bars| window.present(&key, timeframe, bars, Some(failure)));
                        }
                        // Three more requests is the worst possible answer to
                        // a provider that has just refused one.
                        feed.loader.stop_warming(&key);
                        if unasked {
                            feed.pause_refresh();
                        }
                        // Being throttled is the one failure worth acting on
                        // rather than just showing: carrying on would spend a
                        // queue of speculative requests on certain refusals
                        // and keep the cooldown climbing.
                        if failure == FetchFailure::RateLimited {
                            feed.pause_backfill();
                        }
                    }
                }
            }
        });
    }

    // -- streaming ---------------------------------------------------------

    /// Hook a feed's registry up to the main loop: wakes drain on a frame
    /// clock, and the writer's answers paint and refresh the rails.
    ///
    /// Nothing here runs while nothing arrives. There is no timer; a tick
    /// sends one wake, the wake schedules one drain on the next frame, and
    /// the frame clock stops again when the drain has run.
    fn wire_live_of(self: &Rc<Self>, feed: Weak<Feed>, live: Rc<Live>) {
        let shared = Rc::downgrade(self);
        let nudges = live.nudges();
        glib::spawn_future_local(async move {
            while nudges.recv().await.is_ok() {
                let Some(shared) = shared.upgrade() else { return };
                shared.schedule_drain();
            }
        });

        let shared = Rc::downgrade(self);
        let written = live.written();
        glib::spawn_future_local(async move {
            while let Ok(written) = written.recv().await {
                let Some(shared) = shared.upgrade() else { return };
                match written {
                    Written::Merged { series, bars } => {
                        if let Some(change) = live.merged(&series, bars) {
                            shared.apply_live_change(&live, change);
                        }
                        // Ticks that waited for the merge are applied on
                        // top of it in the same breath.
                        shared.drain_live();
                    }
                    Written::Flushed { .. } => {
                        let Some(feed) = feed.upgrade() else { continue };
                        for window in shared.windows_on(&feed) {
                            window.quotes_moved();
                        }
                    }
                }
            }
        });
    }

    /// The same for a feed's volume at price: its live wakes drain on the
    /// frame clock with the streams', and what its thread loads is put in
    /// place and drawn by the charts that wanted it, in whichever window.
    pub(super) fn wire_at_price(self: &Rc<Self>, at_price: Rc<crate::at_price::AtPrice>) {
        let shared = Rc::downgrade(self);
        let nudges = at_price.nudges();
        glib::spawn_future_local(async move {
            while nudges.recv().await.is_ok() {
                let Some(shared) = shared.upgrade() else { return };
                shared.schedule_drain();
            }
        });
        let shared = Rc::downgrade(self);
        let done = at_price.done();
        glib::spawn_future_local(async move {
            while let Ok(first) = done.recv().await {
                // Whatever else is back by now goes in before the charts
                // are worked out again, once: a scroll back asks a day of
                // pieces at a time.
                let mut watchers = at_price.finished(first);
                while let Ok(more) = done.try_recv() {
                    watchers.extend(at_price.finished(more));
                }
                let Some(shared) = shared.upgrade() else { return };
                shared.recompute(&watchers);
            }
        });
    }

    /// The same for a feed's large orders: a book built is swapped in and
    /// only the charts drawing it are drawn again, once however many came
    /// back together. Nothing is worked out again.
    pub(super) fn wire_large_orders(self: &Rc<Self>, large: Rc<crate::large_orders::LargeOrders>) {
        let shared = Rc::downgrade(self);
        let done = large.done();
        let built = large.built();
        let bars = large.clone();
        glib::spawn_future_local(async move {
            while let Ok(first) = done.recv().await {
                let mut watchers = large.finished(first);
                while let Ok(more) = done.try_recv() {
                    watchers.extend(large.finished(more));
                }
                let Some(shared) = shared.upgrade() else { return };
                watchers.sort_unstable();
                watchers.dedup();
                for window in shared.windows() {
                    for watcher in &watchers {
                        if let Some(pane) = window.own(*watcher).and_then(|id| window.pane(id)) {
                            pane.view.large_orders_changed();
                        }
                    }
                }
            }
        });
        // And the bars it builds for charts at a volume or range resolution.
        let shared = Rc::downgrade(self);
        let large = bars;
        glib::spawn_future_local(async move {
            use crate::large_orders::Moved;
            while let Ok(first) = built.recv().await {
                // Everything waiting is one redraw of each chart.
                let mut moved: Vec<(u32, Moved)> = Vec::new();
                let mut next = Some(first);
                while let Some(built) = next.take().or_else(|| built.try_recv().ok()) {
                    let how = if built.whole { Moved::Whole } else { Moved::From(built.from) };
                    for watcher in large.bars_built(built) {
                        match moved.iter_mut().find(|(id, _)| *id == watcher) {
                            Some((_, was)) => *was = was.and(how),
                            None => moved.push((watcher, how)),
                        }
                    }
                }
                let Some(shared) = shared.upgrade() else { return };
                for window in shared.windows() {
                    for (watcher, how) in &moved {
                        if let Some(id) = window.own(*watcher) {
                            window.draw_built(id, &large, *how);
                        }
                    }
                }
            }
        });
    }

    /// Work out again the indicators of the charts these watchers are, in
    /// whichever window each is.
    fn recompute(&self, watchers: &[u32]) {
        if watchers.is_empty() {
            return;
        }
        self.each_window(|window| {
            let ids: Vec<u32> = watchers.iter().filter_map(|watcher| window.own(*watcher)).collect();
            if !ids.is_empty() {
                window.recompute_panes(&ids);
            }
        });
    }

    /// Drain on the next frame, once, however many wakes arrive before it.
    ///
    /// The frame clock rather than an idle: the expensive half of a tick —
    /// the indicators — then runs once per frame whatever the tick rate, and
    /// a `queue_draw` from inside the update phase is painted in that same
    /// frame. Every window's clock is asked and the first to tick drains for
    /// all of them; a frozen clock (a window on another workspace) holds
    /// nothing up while another runs, and the mailboxes hold the newest bars
    /// until one does.
    pub(super) fn schedule_drain(self: &Rc<Self>) {
        if self.drain_scheduled.replace(true) {
            return;
        }
        self.each_window(|window| {
            // One frame asked of each window at a time: a window with no
            // frames coming is not asked again while it still owes one.
            if window.drain_asked.replace(true) {
                return;
            }
            let (shared, asked) = (Rc::downgrade(self), Rc::downgrade(window));
            window.window.add_tick_callback(move |_, _| {
                if let Some(asked) = asked.upgrade() {
                    asked.drain_asked.set(false);
                }
                if let Some(shared) = shared.upgrade()
                    && shared.drain_scheduled.get()
                {
                    shared.drain_live();
                }
                glib::ControlFlow::Break
            });
        });
        // A window on another workspace gets no frames, and a drain that
        // only ever ran on one would leave the series, the cache and
        // `provider status` where they were when a window was last seen.
        // So if no frame has come for the wake, the drain runs anyway, a
        // tenth of a second later: the series stays current and the writer
        // keeps writing, while painting stays the frame clock's. With a
        // window on screen the frame comes first and this finds nothing to
        // do.
        let shared = Rc::downgrade(self);
        glib::timeout_add_local_once(HIDDEN_DRAIN_WAIT, move || {
            if let Some(shared) = shared.upgrade()
                && shared.drain_scheduled.get()
            {
                shared.drain_live();
            }
        });
    }

    /// Fold everything that arrived into the series in memory and redraw
    /// what changed, in every window.
    pub(super) fn drain_live(self: &Rc<Self>) {
        self.drain_scheduled.set(false);
        let mut retry = false;
        for feed in self.all_feeds() {
            if let Some(at_price) = &feed.at_price {
                let touched = at_price.drain();
                self.recompute(&touched);
            }
            if let Some(large) = &feed.large_orders {
                large.tick();
            }
            let Some(live) = &feed.live else { continue };
            let drained = live.drain();
            for change in drained.changes {
                self.apply_live_change(live, change);
            }
            if drained.schedule_flush {
                let registry = live.clone();
                glib::timeout_add_local_once(crate::live::WRITE_BEHIND, move || registry.flush());
            }
            retry |= drained.schedule_retry;
        }
        if retry {
            self.schedule_retry();
        }
    }

    /// One change to one series of `live`'s, on every chart watching it in
    /// every window, and in the Log once.
    pub(super) fn apply_live_change(&self, live: &Rc<Live>, change: Change) {
        match &change {
            Change::Snapshot(series) => {
                if self.said.lost.borrow_mut().remove(series) {
                    self.say_of_stream(series, None);
                }
            }
            Change::Lost { series, why } => {
                self.said.lost.borrow_mut().insert(series.clone());
                self.say_of_stream(series, Some(*why));
            }
            Change::Tail { .. } => {}
        }
        self.each_window(|window| window.apply_live_change(live, &change));
    }

    /// A stream lost for `why`, or back when there is none.
    fn say_of_stream(&self, series: &Series, why: Option<FetchFailure>) {
        let Some(feed) = self.feed_of(&series.key) else { return };
        let feed = feed.provider.label();
        let symbol = series.key.split_once(':').map_or(series.key.as_str(), |(_, symbol)| symbol);
        self.say(match why {
            Some(why) => crate::log_words::stream_lost(feed, symbol, series.native, why),
            None => crate::log_words::stream_back(feed, symbol, series.native),
        });
    }

    /// The registries of the feeds that stream.
    fn lives(&self) -> Vec<Rc<Live>> {
        self.feeds.borrow().iter().filter_map(|feed| feed.live.clone()).collect()
    }

    /// Keep one timer at the earliest retry due, replacing whatever was
    /// timed before. No lost series, no timer.
    fn schedule_retry(self: &Rc<Self>) {
        let lives = self.lives();
        if lives.is_empty() {
            return;
        }
        if let Some(old) = self.retry_timer.borrow_mut().take() {
            old.remove();
        }
        let Some(at) = lives.iter().filter_map(|live| live.next_retry_at()).min() else { return };
        let shared = Rc::downgrade(self);
        let wait = at.saturating_duration_since(Instant::now());
        let source = glib::timeout_add_local_once(wait, move || {
            let Some(shared) = shared.upgrade() else { return };
            *shared.retry_timer.borrow_mut() = None;
            let now = Instant::now();
            let mut again = false;
            for live in &lives {
                again |= live.retry_due(now);
            }
            if again {
                shared.schedule_retry();
            }
        });
        *self.retry_timer.borrow_mut() = Some(source);
    }

    // -- keeping current ---------------------------------------------------

    /// Keep asking, on a slow timer, whether a rail has rows with no price:
    /// see [`Window::backfill`].
    ///
    /// A timer rather than a hook on every way a watchlist can change: symbols
    /// arrive from a terminal as well as from a window, sections are expanded
    /// and collapsed, and the question — "is anything on screen showing a dash"
    /// — is the same one however it came to be true. It is also what lets the
    /// backfill offer itself again after the provider has refused it.
    fn wire_backfill(self: &Rc<Self>) {
        // Behind the first frame, with the rest of the housekeeping: a dash
        // filling in a moment later is not worth delaying the window for.
        let shared = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(shared) = shared.upgrade() {
                shared.backfill();
            }
        });
        let shared = Rc::downgrade(self);
        glib::timeout_add_seconds_local(BACKFILL_POLL_SECONDS, move || {
            let Some(shared) = shared.upgrade() else { return glib::ControlFlow::Break };
            shared.backfill();
            glib::ControlFlow::Continue
        });
    }

    fn backfill(&self) {
        for window in self.windows() {
            window.backfill();
        }
    }

    /// Keep the charts on screen from quietly going stale.
    ///
    /// Whether a chart needs this at all is the provider's to say, through
    /// [`Provider::delivery`]: one that streams has nothing to be asked for,
    /// and one that does not — Yahoo, which has no stream and nothing cheaper
    /// to poll than the series itself — has to be asked again or the chart
    /// stops being true with nothing on screen to say so. Refreshing a chart
    /// means refetching its tail, which the loader already does in one small
    /// request from a few bars before where the cache ends.
    ///
    /// There is no setting beside the provider's answer, and deliberately
    /// not: the off position was a chart that looked current and was not. An
    /// `auto_refresh` row left in an older settings table is simply ignored.
    ///
    /// Which leaves the only question worth engineering: how rarely this can
    /// get away with asking. That answer belongs to
    /// [`omacharts_engine::refresh`], one chart at a time, and most ticks of
    /// this timer queue nothing at all.
    ///
    /// One timer for the app, asking every window, while any feed a window
    /// charts from has to be asked again; none while every one streams.
    pub(super) fn wire_refresh(self: &Rc<Self>) {
        if !self.any_polled() || self.refresh_timer_on.get() {
            return;
        }
        self.refresh_timer_on.set(true);
        // No first pass on idle, unlike the backfill: every chart on screen
        // has just been fetched by the thing that put it there, so there is
        // nothing a tick at startup could usefully do.
        let shared = Rc::downgrade(self);
        glib::timeout_add_seconds_local(REFRESH_TICK_SECONDS, move || {
            let Some(shared) = shared.upgrade() else { return glib::ControlFlow::Break };
            // A switch to feeds that all stream: the timer stands down, and
            // a later switch back installs it again.
            if !shared.any_polled() {
                shared.refresh_timer_on.set(false);
                return glib::ControlFlow::Break;
            }
            for window in shared.windows() {
                window.refresh_charts();
            }
            glib::ControlFlow::Continue
        });
    }

    /// Is any feed one that has to be asked again to stay current?
    fn any_polled(&self) -> bool {
        self.feeds.borrow().iter().any(|feed| wants_refresh_timer(feed.provider.delivery()))
    }

    /// Whether the desktop's theme changed, every few seconds, and every
    /// window repainted when it did.
    fn wire_theme_polling(self: &Rc<Self>) {
        let shared = Rc::downgrade(self);
        glib::timeout_add_seconds_local(THEME_POLL_SECONDS, move || {
            let Some(shared) = shared.upgrade() else { return glib::ControlFlow::Break };
            if shared.theming.borrow_mut().poll_omarchy() {
                for window in shared.windows() {
                    window.restyle();
                }
            }
            glib::ControlFlow::Continue
        });
    }

    /// Re-route every window's charts when a feed's session says what its
    /// login may chart, or that changes: a root on an exchange the login is
    /// not entitled to goes to the next feed. Nothing listens until a
    /// session exists to say anything.
    fn wire_entitlements(self: &Rc<Self>) {
        let (said, heard) = async_channel::unbounded::<()>();
        providers::on_serving_changed(move || {
            let _ = said.try_send(());
        });
        let shared = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while heard.recv().await.is_ok() {
                let Some(shared) = shared.upgrade() else { return };
                if providers::adopt_serving() {
                    shared.say(crate::log_words::serving_changed());
                    for window in shared.windows() {
                        window.reroute();
                    }
                }
            }
        });
    }

    /// Re-route every window's charts when a stitched root followed live
    /// rolls: the month its chart is drawn up to is in its symbol, so a
    /// chart of it is shown again as the month that is front now.
    fn wire_rolls(self: &Rc<Self>) {
        let (said, heard) = async_channel::unbounded::<()>();
        // Heard for as long as the app is: once it has gone, so has the
        // receiving end, and the engine lets this go.
        omacharts_engine::continuous::on_rolled(move || said.try_send(()).is_ok());
        let shared = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while heard.recv().await.is_ok() {
                let Some(shared) = shared.upgrade() else { return };
                for window in shared.windows() {
                    window.reroute();
                }
            }
        });
    }

    /// What is in use in every window, for the cache sweep to leave alone.
    pub fn in_use(&self) -> crate::cache::InUse {
        let mut in_use = crate::cache::InUse::default();
        for window in self.windows() {
            let theirs = window.in_use();
            in_use.series.extend(theirs.series);
            in_use.days.extend(theirs.days);
        }
        in_use.series.sort();
        in_use.series.dedup();
        in_use.days.sort();
        in_use.days.dedup();
        in_use
    }

    /// Catch every window up with the log whenever it is added to, and the
    /// Log window if it is open. Nothing runs while nothing is said.
    fn watch_log(self: &Rc<Self>) {
        let woken = self.said.log.get().woken();
        let shared = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while woken.recv().await.is_ok() {
                let Some(shared) = shared.upgrade() else { return };
                for window in shared.windows() {
                    window.catch_up_log();
                }
                shared.said.catch_up_window();
            }
        });
    }

    // -- trading -----------------------------------------------------------

    /// Keep the cache and every window's headers in step with the trading
    /// sessions: a balance arriving, or a session ending by itself, is
    /// noted on the main loop once and every window redrawn. Pushed by the
    /// session's thread, never looked for.
    fn watch_trading(self: &Rc<Self>) {
        let woken = self.desk.woken();
        let shared = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(wake) = woken.recv().await {
                let Some(shared) = shared.upgrade() else { return };
                if matches!(wake, crate::trading::Wake::Priced) {
                    for window in shared.windows() {
                        window.mark_to_market();
                    }
                    continue;
                }
                // A data feed signed in with its login changes which feeds
                // can be used.
                let fed = matches!(&wake, crate::trading::Wake::Opened(_, _, Some(_), _));
                let opened = match &wake {
                    crate::trading::Wake::Opened(login, Ok(_), ..) => Some(login.id.clone()),
                    _ => None,
                };
                shared.desk.take(wake);
                if let Some(login) = opened {
                    for window in shared.windows() {
                        window.find_contracts(&login);
                    }
                }
                shared.desk.note(&shared.store);
                if fed {
                    shared.adopt_feeds(None);
                }
                shared.desk.tell();
            }
        });
    }

    /// The first window's first frame is on screen: sign the saved trading
    /// logins in, once for the app, behind whatever the charts asked for on
    /// the way, and start keeping up to date. A window that is never shown,
    /// as in a test, signs nobody in.
    pub(super) fn after_first_frame(self: &Rc<Self>, window: &Rc<Window>) {
        let shared = Rc::downgrade(self);
        let mapped = Rc::new(Cell::new(false));
        window.window.connect_map(move |shown| {
            if mapped.replace(true) {
                return;
            }
            let Some(clock) = shown.frame_clock() else { return };
            let painted: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
            let (shared, once) = (shared.clone(), painted.clone());
            let handler = clock.connect_after_paint(move |clock| {
                if let Some(handler) = once.borrow_mut().take() {
                    clock.disconnect(handler);
                }
                let Some(this) = shared.upgrade() else { return };
                if this.started.replace(true) {
                    return;
                }
                let shared = shared.clone();
                this.settle_trading_host(move || {
                    glib::idle_add_local_full(glib::Priority::LOW, move || {
                        if let Some(shared) = shared.upgrade() {
                            shared.desk.sign_in_saved(&crate::trading::logins(&shared.store));
                            shared.desk.tell();
                        }
                        glib::ControlFlow::Break
                    });
                });
                this.update_after_first_frame();
            });
            *painted.borrow_mut() = Some(handler);
        });
    }

    // -- the rest ----------------------------------------------------------

    /// Stop the agent kept warm for dictation, if one is.
    fn stop_dictation(&self) {
        if let Some(dispatcher) = self.dictation.dispatcher.get() {
            dispatcher.stop();
        }
    }

    /// Put the bar widget in the bar, the first time this runs on a desktop
    /// that has one: see [`Window::offer_bar_widget`]. Once for the app.
    pub(super) fn offer_bar_widget(&self) {
        Window::offer_bar_widget_on(&self.store);
    }

    /// Keep an installed bar widget current with this version. After the
    /// window is on screen, never before it: housekeeping does not get to
    /// sit in front of the first frame.
    pub fn refresh_bar_widget(&self) {
        glib::idle_add_local_once(|| {
            if let Some(home) = glib::home_dir().to_str().map(std::path::PathBuf::from)
                && crate::bar_plugin::launch_owns_widget(&home)
                && let Err(error) = crate::bar_plugin::refresh(&home)
            {
                eprintln!("omacharts: bar widget not updated: {error}");
                crate::log_words::say(crate::log_words::trouble("Bar widget", "Bar widget not updated", &error));
            }
        });
    }

    /// Start the housekeeping that goes behind the first frame: the
    /// backups, on a thread of their own, and a minute in, the cache sweep
    /// when one is due. Once, by whoever opened the store.
    pub fn keep_house(self: &Rc<Self>) {
        // A backup is for the next time something goes wrong, not for this
        // launch.
        if let Some(settings) = self.store.path().map(std::path::Path::to_path_buf) {
            glib::idle_add_local_once(move || crate::backup::keep_taking(settings));
        }
        // Trimming the cache is housekeeping too: a cache that has been
        // over its limit for six hours can be over it a second longer.
        let Some((path, limit)) =
            self.store.path().filter(|_| self.store.cache_sweep_due()).map(|path| (path.to_path_buf(), self.store.cache_limit()))
        else {
            return;
        };
        // A minute in, not at the first idle: by then the charts have read
        // what they draw, and the sweep knows to leave it.
        let shared = Rc::downgrade(self);
        glib::timeout_add_seconds_local_once(60, move || {
            let in_use = shared.upgrade().map(|shared| shared.in_use()).unwrap_or_default();
            crate::cache::sweep_in_background(path, limit, in_use, |swept| {
                if swept.dropped > 0 {
                    eprintln!("omacharts: cache over its limit, dropped {} series and days", swept.dropped);
                    crate::log_words::say(crate::log_words::note(
                        "Price cache",
                        format!("Over its limit · dropped {} series and days", swept.dropped),
                    ));
                }
            });
        });
    }
}

/// Hand `value` to `act` for every window: a copy for each but the last,
/// which takes it, so one window costs what it did before there were more.
fn each_with<T: Clone>(windows: &[Rc<Window>], value: T, act: impl Fn(&Rc<Window>, T)) {
    let Some((last, rest)) = windows.split_last() else { return };
    for window in rest {
        act(window, value.clone());
    }
    act(last, value);
}

impl Window {
    /// What chart `id` of this window is known by to the shared feeds.
    pub(super) fn watcher(&self, id: u32) -> u32 {
        (self.tag << CHART_BITS) | (id & ((1 << CHART_BITS) - 1))
    }

    /// The chart of this window a feed's `watcher` is, if it is one of
    /// this window's.
    pub(super) fn own(&self, watcher: u32) -> Option<u32> {
        (watcher >> CHART_BITS == self.tag).then_some(watcher & ((1 << CHART_BITS) - 1))
    }

    /// Is a feed's `watcher` one of this window's charts?
    pub(super) fn owns_watcher(&self, watcher: u32) -> bool {
        watcher >> CHART_BITS == self.tag
    }

    /// The app this window is one of.
    pub fn shared(&self) -> &Rc<Shared> {
        &self.shared
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::window::trade::tests::{settle, FROZEN_AT};

    fn synthetic() -> Arc<dyn Provider> {
        Arc::new(providers::Synthetic::frozen(FROZEN_AT))
    }

    /// Two windows on one app: one feed between them, built once, one
    /// trading desk and one clipboard; each its own charts, numbered from
    /// one, known apart to the feed; and the feed retired only when the
    /// last window charting from it goes.
    #[test]
    fn two_windows_share_one_feed_and_one_desk() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let _ = adw::init();
            let app = adw::Application::new(None::<&str>, gtk::gio::ApplicationFlags::NON_UNIQUE);
            let shared = Shared::new(store.clone());
            let first = Window::build_with(&app, &shared, vec![synthetic()]);
            let second = Window::build_with(&app, &shared, vec![synthetic()]);

            assert_eq!(shared.windows().len(), 2);
            assert_eq!(shared.all_feeds().len(), 1, "one feed for both windows");
            assert!(Rc::ptr_eq(&first.feeds()[0], &second.feeds()[0]), "the same connection");
            assert!(Rc::ptr_eq(&first.desk(), &second.desk()), "one trading desk");
            assert!(Rc::ptr_eq(first.shared(), second.shared()));

            // Each numbers its own charts, and the feed tells the same number
            // in two windows apart.
            let one = first.focused_pane().id;
            assert_ne!(first.watcher(one), second.watcher(one));
            assert_eq!(first.watcher(one), one, "the first window's charts keep their numbers");
            assert_eq!(second.own(second.watcher(one)), Some(one));
            assert_eq!(first.own(second.watcher(one)), None);
            assert!(!first.owns_watcher(second.watcher(one)));

            // The same series in both is one stream, drawn in both.
            let es = first.index.find("ES", None).expect("ES");
            let (left, right) = (first.focused_pane(), second.focused_pane());
            first.show_in(&left, es.clone());
            second.show_in(&right, es);
            let streams = || first.shared.lives().iter().flat_map(|live| live.report()).filter(|report| report.symbol.contains("ES")).collect::<Vec<_>>();
            assert!(
                settle(&first, || streams().len() == 1 && streams()[0].charts == 2),
                "one stream with a chart in each window: {:?}",
                streams().iter().map(|report| (report.symbol.clone(), report.charts)).collect::<Vec<_>>()
            );
            assert!(settle(&first, || left.view.last_price().is_some() && right.view.last_price().is_some()), "drawn in both");

            // A copy in one window pastes in the other.
            assert!(!second.has_copied());
            *shared.clipboard.borrow_mut() = Clipboard::Indicator(omacharts_engine::Indicator::new(1, omacharts_engine::IndicatorKind::Sma));
            assert!(second.has_copied());

            // One window going leaves the other charting from the feed.
            let kept = first.feeds()[0].clone();
            shared.window_closing(&second);
            assert_eq!(shared.windows().len(), 1);
            assert!(!kept.retired.get(), "still charted from");
            shared.window_closing(&first);
            assert!(kept.retired.get(), "retired with the last window");
            assert!(shared.all_feeds().is_empty());
        });
    }
}
