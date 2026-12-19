//! A window among several: its title, the Windows submenu, renaming it,
//! copying it, closing it and writing it down.
//!
//! What a window is written down as is [`crate::windows`]'s; what the app
//! does with all of them, opening them at launch and keeping them on the
//! way out, is [`Shared`](super::Shared)'s. This is the window's own half.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{json, Value};

use super::{Window, SHOW_DRAWING_TOOLS, SHOW_WATCHLIST};
use crate::ui::shortcuts;
use crate::windows::{self, Id};

/// The Windows submenu's heading in the main menu.
pub const WINDOWS_MENU: &str = "Windows";

impl Window {
    /// Which window this is among those written down.
    pub fn window_id(&self) -> Id {
        self.id.get()
    }

    /// What the window is called: the title somebody gave it, or else its
    /// [`symbol_title`](Self::symbol_title).
    pub fn title(&self) -> String {
        self.custom_title.borrow().clone().unwrap_or_else(|| self.symbol_title())
    }

    /// Whether the window was given a title of its own.
    pub fn has_custom_title(&self) -> bool {
        self.custom_title.borrow().is_some()
    }

    /// What the window is called with no title of its own, as a chart's
    /// header writes a symbol: the window's symbol while any chart in it is
    /// linked, which every linked chart shows. With none linked, the
    /// window's symbol is on no chart, so the title is the focused chart's
    /// symbol instead, the one in front of you; with no chart to ask either,
    /// the window's symbol all the same.
    pub fn symbol_title(&self) -> String {
        let shown = match self.linked_count().0 {
            0 => self
                .panes
                .borrow()
                .iter()
                .find(|pane| pane.id == self.focused.get())
                .map(|pane| super::stored_symbol(pane.instrument.borrow().as_ref(), pane.pending.borrow().as_ref()))
                .filter(|(symbol, _)| !symbol.is_empty())
                .or_else(|| self.symbol.borrow().clone()),
            _ => self.symbol.borrow().clone(),
        };
        match shown {
            Some((symbol, suffix)) if !symbol.is_empty() => windows::spell(&symbol, suffix.as_deref()),
            _ => windows::UNTITLED.to_string(),
        }
    }

    /// Put the title on the window, where Hyprland's switcher, the bar and
    /// window rules read it, and in every Windows submenu, when it changed.
    /// Cheap enough to ask after anything that may have moved it.
    pub(super) fn retitle(&self) {
        let title = self.title();
        if self.window.title().as_deref() != Some(title.as_str()) {
            self.window.set_title(Some(&title));
            self.shared.windows_changed();
        }
    }

    /// Give the window `title` as its own, or with `None` (or nothing but
    /// spaces) go back to naming it after its symbol.
    pub fn rename(&self, title: Option<&str>) {
        let title = title.map(str::trim).filter(|title| !title.is_empty()).map(String::from);
        if *self.custom_title.borrow() == title {
            return;
        }
        *self.custom_title.borrow_mut() = title;
        self.retitle();
        self.save_workspace_quietly();
    }

    /// Rename window…: the window's own title, asked for in one field that
    /// shows, while it is empty, the symbol the window is called without
    /// one. Left empty, the symbol names it again.
    pub fn ask_window_title(self: &Rc<Self>) {
        let current = self.custom_title.borrow().clone().unwrap_or_default();
        let this = Rc::downgrade(self);
        crate::ui::preferences::ask_window_title(&self.window, &current, &self.symbol_title(), move |chosen| {
            if let Some(this) = this.upgrade() {
                this.rename(Some(&chosen));
            }
        });
    }

    /// Bring this window to the front, which makes it the one used last.
    pub fn raise(&self) {
        self.window.present();
    }

    /// Closed for good: written down nowhere, and nothing still queued for it
    /// writes it back.
    pub(super) fn forget(&self) {
        self.forgotten.set(true);
        windows::remove(&self.store, self.window_id());
    }

    /// Write the window down: `workspace`, its chartbooks, when given, and
    /// always what else it keeps of its own: its symbol, its title when it
    /// was given one, which of the rail,
    /// the drawing tools and the trading panel are out, its feeds and the
    /// account it trades in. Nothing once it has been closed for good.
    pub(super) fn write_down(&self, workspace: Option<Value>) {
        if self.forgotten.get() {
            return;
        }
        let rail = self.watchlist_toggle.borrow().as_ref().map(|toggle| toggle.is_active());
        let tools = self.drawing_bar.borrow().as_ref().map(|bar| bar.is_shown());
        windows::update(&self.store, self.window_id(), |entry| {
            if let Some(workspace) = workspace {
                entry["workspace"] = workspace;
            }
            windows::set_symbol(entry, self.symbol.borrow().as_ref());
            windows::set_custom_title(entry, self.custom_title.borrow().as_deref());
            entry["feeds"] = json!(*self.feed_order.borrow());
            entry["trades_with"] = json!(*self.trades_with.borrow());
            if let Some(rail) = rail {
                entry[SHOW_WATCHLIST] = json!(rail);
            }
            if let Some(tools) = tools {
                entry[SHOW_DRAWING_TOOLS] = json!(tools);
            }
            entry[super::trade::SHOW_TRADING_PANEL] = json!(self.trading_panel_shown.get());
        });
    }

    // -- feeds and accounts ------------------------------------------------

    /// The feed order this window charts from, by id: its own, or the one
    /// stored for every window that has not chosen.
    pub(super) fn own_order(&self) -> Vec<String> {
        self.feed_order.borrow().clone().unwrap_or_else(|| crate::feeds::stored_order(&self.store))
    }

    /// The stored order was just chosen in this window: it follows it.
    pub(super) fn follow_stored_order(&self) {
        if self.feed_order.replace(None).is_some() {
            self.save_workspace_quietly();
        }
    }

    /// The stored order was just chosen in another window: this one keeps
    /// the order it charts from, if it followed the stored one and that is
    /// no longer it.
    pub(super) fn keep_own_order(&self) {
        if self.feed_order.borrow().is_some() {
            return;
        }
        let charted: Vec<String> = self.feeds.borrow().iter().map(|feed| feed.provider.id().to_string()).collect();
        if charted.is_empty() || charted == crate::feeds::stored_order(&self.store) {
            return;
        }
        *self.feed_order.borrow_mut() = Some(charted);
        self.save_workspace_quietly();
    }

    /// The window's own choices written down, the chartbooks as they last
    /// were: for a change to its feeds or account, which is no change to
    /// what is on screen.
    fn save_workspace_quietly(&self) {
        self.write_down(None);
    }

    /// Trade in `account`, by its key, in this window, and make it the
    /// default every window opened after trades in. Every other window that
    /// traded in the default keeps the account it traded in: a window's
    /// account changes only in that window. What the Trading page's Make
    /// default and `omacharts trading default` do.
    pub fn choose_account_here(self: &Rc<Self>, account: &str) {
        for window in self.shared.windows().iter().filter(|window| !Rc::ptr_eq(window, self)) {
            if window.trades_with.borrow().is_some() {
                continue;
            }
            let trades = window.trading.borrow().default_account().map(crate::trading::Account::key);
            if let Some(trades) = trades.filter(|trades| trades != account) {
                window.trades_with.replace(Some(trades));
                window.save_workspace_quietly();
                window.adopt_trading();
            }
        }
        crate::trading::set_default_account(&self.store, account);
        self.trades_with.replace(None);
        self.save_workspace_quietly();
        self.adopt_trading();
    }

    // -- New window --------------------------------------------------------

    /// New window: a copy of this one, opened beside it. The same
    /// chartbooks on the same templates, the same symbols, the same symbol
    /// of its own and the same rail, charting from the same feeds and
    /// trading in the same account. Change the copy's symbol and it goes its
    /// own way: no window's symbol ever reaches another. Never its title, so
    /// two windows are not both called the same by name.
    pub fn new_window(self: &Rc<Self>) -> Option<Rc<Window>> {
        let app = self.window.application().and_downcast::<adw::Application>()?;
        self.save_workspace();
        let mut entry = windows::entry(&self.store, self.window_id())?;
        let id = self.shared.new_window_id();
        entry["id"] = json!(id);
        windows::set_custom_title(&mut entry, None);
        // Each chart its own name among the drawings, as a copied chart is.
        fresh_names(&mut entry["workspace"]);
        let mut all = windows::entries(&self.store);
        all.push(entry);
        windows::save_entries(&self.store, &all);

        let providers: Vec<Arc<dyn omacharts_engine::Provider>> =
            self.feeds.borrow().iter().map(|feed| feed.provider.clone()).collect();
        let copy = Window::build_for(&app, &self.shared, providers, Some(id));
        copy.window.present();
        Some(copy)
    }

    // -- the menu ----------------------------------------------------------

    /// The Windows submenu: New window, Rename window… and Close window;
    /// Link all charts and Unlink all charts, for every chartbook of this
    /// window; then every window open by its title, this one checked.
    pub(super) fn windows_menu(&self) -> gio::Menu {
        let menu = gio::Menu::new();
        let acts = gio::Menu::new();
        shortcuts::append(&acts, "New window", "win.new-window");
        shortcuts::append(&acts, "Rename window…", "win.rename-window");
        shortcuts::append(&acts, "Close window", "win.close-window");
        menu.append_section(None, &acts);
        let link = gio::Menu::new();
        shortcuts::append(&link, "Link all charts", "win.link-window");
        shortcuts::append(&link, "Unlink all charts", "win.unlink-window");
        menu.append_section(None, &link);
        menu.append_section(None, &self.window_list);
        menu
    }

    /// List the windows open in the submenu again.
    pub(super) fn fill_window_list(&self) {
        let windows = self.shared.windows();
        self.window_list.remove_all();
        for window in &windows {
            // A menu reads an underscore as the key to press for the row.
            let label = window.title().replace('_', "__");
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some("win.raise-window"), Some(&window.window_id().to_string().to_variant()));
            self.window_list.append_item(&item);
        }
    }

    /// The actions behind the submenu.
    pub(super) fn wire_window_actions(self: &Rc<Self>) {
        let new = gio::SimpleAction::new("new-window", None);
        let this = Rc::downgrade(self);
        new.connect_activate(move |_, _| {
            if let Some(this) = this.upgrade() {
                this.new_window();
            }
        });
        self.window.add_action(&new);

        let rename = gio::SimpleAction::new("rename-window", None);
        let this = Rc::downgrade(self);
        rename.connect_activate(move |_, _| {
            if let Some(this) = this.upgrade() {
                this.ask_window_title();
            }
        });
        self.window.add_action(&rename);

        // Linking: every chart in the chartbook on screen, from its tab, or
        // in every chartbook of the window, from this submenu.
        for (name, linked, whole) in
            [("link-book", true, false), ("unlink-book", false, false), ("link-window", true, true), ("unlink-window", false, true)]
        {
            let action = gio::SimpleAction::new(name, None);
            let this = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                let Some(this) = this.upgrade() else { return };
                match whole {
                    true => this.link_window(linked),
                    false => this.link_book(linked),
                }
            });
            self.window.add_action(&action);
        }

        let close = gio::SimpleAction::new("close-window", None);
        let shown = self.window.downgrade();
        close.connect_activate(move |_, _| {
            if let Some(shown) = shown.upgrade() {
                shown.close();
            }
        });
        self.window.add_action(&close);

        // Stateful, its state this window's own id, so the submenu checks
        // the row that is this window; picking another raises that one and
        // leaves this one's state as it is.
        let raise = gio::SimpleAction::new_stateful(
            "raise-window",
            Some(glib::VariantTy::STRING),
            &self.window_id().to_string().to_variant(),
        );
        let this = Rc::downgrade(self);
        raise.connect_activate(move |_, value| {
            let Some(this) = this.upgrade() else { return };
            let Some(id) = value.and_then(|value| value.get::<String>()).and_then(|id| id.parse::<Id>().ok()) else { return };
            if let Some(window) = this.shared.window_by_id(id) {
                window.raise();
            }
        });
        self.window.add_action(&raise);
    }
}

/// Give every chart of a copied arrangement a name of its own among the
/// drawings: two charts answering to one name means a switch on either
/// takes back what both drew. See `cli::charts::copy_pane`.
fn fresh_names(workspace: &mut Value) {
    let books: Vec<&mut Value> = match workspace.get("books").is_some() {
        true => match workspace["books"].as_array_mut() {
            Some(books) => books.iter_mut().collect(),
            None => Vec::new(),
        },
        false => vec![workspace],
    };
    for book in books {
        let Some(panes) = book.get_mut("panes").and_then(Value::as_array_mut) else { continue };
        for pane in panes.iter_mut() {
            pane["drawing_uid"] = json!(glib::uuid_string_random().to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::ui::window::trade::tests::FROZEN_AT;
    use crate::ui::Shared;

    fn app() -> adw::Application {
        let _ = adw::init();
        adw::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE)
    }

    fn synthetic() -> Arc<dyn omacharts_engine::Provider> {
        Arc::new(omacharts_engine::providers::Synthetic::frozen(FROZEN_AT))
    }

    fn open(app: &adw::Application, shared: &Rc<Shared>) -> Rc<Window> {
        Window::build_with(app, shared, vec![synthetic()])
    }

    /// Run a command at `window`, as a terminal would with it used last.
    fn command(window: &Rc<Window>, words: &[&str]) -> crate::cli::Outcome {
        let args: Vec<String> = std::iter::once("omacharts").chain(words.iter().copied()).map(String::from).collect();
        let live: &dyn crate::cli::Live = window;
        crate::cli::run(&args, &window.store, Some(live), &crate::cli::Here)
    }

    /// What chart `at` of the chartbook on screen shows.
    fn shown(window: &Window, at: usize) -> String {
        let id = window.layout.borrow().leaves()[at];
        window.pane(id).and_then(|pane| pane.instrument.borrow().as_ref().map(|i| i.symbol.clone())).unwrap_or_default()
    }

    /// The symbols of the charts of stored chartbook `at` of a window, as
    /// written into it while it is not on screen.
    fn kept(window: &Window, at: usize) -> Vec<String> {
        window.books.borrow()[at].panes.iter().map(|pane| pane.symbol.clone()).collect()
    }

    /// A window is called by its symbol, and follows it: a symbol picked in
    /// the sidebar or on a linked chart. An unlinked chart focused or
    /// changed leaves it alone. The symbol is written down with the window.
    #[test]
    fn a_window_is_named_after_its_symbol() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let window = open(&app, &shared);
            let find = |symbol: &str| window.index.find(symbol, None).expect(symbol);
            window.show(find("ES"));
            assert_eq!(window.title(), "ES");
            assert_eq!(window.window.title().as_deref(), Some("ES"), "Hyprland reads it off the window");

            window.split_focused(true);
            assert_eq!(shown(&window, 1), "ES", "a new chart is linked, on the window's symbol");
            window.set_linked(window.focused.get(), false);
            window.show(find("NQ"));
            assert_eq!(window.title(), "ES", "an unlinked chart is not the window");
            assert_eq!(shown(&window, 0), "ES");

            assert!(window.show_from_rail(find("GC")));
            assert_eq!(window.title(), "GC");
            assert_eq!((shown(&window, 0), shown(&window, 1)), ("GC".into(), "NQ".into()), "the unlinked chart stays put");
            let entry = windows::entry(&store, window.window_id()).expect("written down");
            assert_eq!(entry["symbol"], "GC");
            assert!(entry.get("title").is_none(), "no title of its own: {entry}");

            // Linking gives the window the chart's symbol.
            window.set_linked(window.focused.get(), true);
            assert_eq!((shown(&window, 0), shown(&window, 1)), ("NQ".into(), "NQ".into()));
            assert_eq!(window.title(), "NQ");

            // With nothing linked, the title is the focused chart's symbol.
            window.link_book(false);
            window.show(find("CL"));
            assert_eq!(window.title(), "CL");
            window.focus(window.layout.borrow().leaves()[0]);
            assert_eq!(window.title(), "NQ");
        });
    }

    /// Quitting keeps every window, closing one of several forgets it, and
    /// the last window closing is kept like a quit. The next launch opens
    /// every window kept, each with its chartbooks, its symbol and which of
    /// its charts are linked, and the one used last is used last again.
    #[test]
    fn quitting_keeps_every_window_and_close_window_forgets_one() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            let find = |symbol: &str| first.index.find(symbol, None).expect(symbol);
            first.show(find("ES"));
            first.split_focused(true);
            first.set_linked(first.focused.get(), false);
            let second = open(&app, &shared);
            second.show(find("NQ"));
            let third = open(&app, &shared);
            third.show(find("GC"));
            assert_ne!(first.window_id(), second.window_id());
            assert_eq!(windows::entries(&store).len(), 3, "written down as they open");

            // What closing one does, which a window never shown cannot be
            // asked to by `close`.
            let close = |window: &Window| {
                window.window.emit_by_name::<bool>("close-request", &[]);
            };
            // Close window on the third: gone, and not back next launch.
            close(&third);
            assert_eq!(shared.windows().len(), 2);
            assert!(windows::entry(&store, third.window_id()).is_none(), "forgotten");
            // A save queued before it closed does not bring it back.
            third.save_workspace();
            assert!(windows::entry(&store, third.window_id()).is_none());

            crate::windows::set_last_used(&store, second.window_id());
            shared.quit();
            close(&first);
            close(&second);
            assert!(shared.windows().is_empty());
            assert_eq!(windows::entries(&store).len(), 2, "a quit keeps them all");

            // The next launch.
            let again = Shared::new(store.clone());
            let last = again.open_windows_with(|shared, id| Window::build_for(&app, shared, vec![synthetic()], id));
            let open = again.windows();
            assert_eq!(open.iter().map(|window| window.title()).collect::<Vec<_>>(), ["ES", "NQ"]);
            let linked: Vec<bool> = open[0].layout.borrow().leaves().iter().map(|id| open[0].pane(*id).unwrap().linked()).collect();
            assert_eq!(linked, [true, false], "which charts are linked comes back");
            assert_eq!(last.map(|window| window.window_id()), Some(second.window_id()), "the one used last");

            // The last window closing by itself is a quit, not a forgetting.
            close(&open[1]);
            close(&open[0]);
            assert_eq!(windows::entries(&store).len(), 1, "the last one is kept");
        });
    }

    /// New window is a copy, its symbol included; changing the copy's
    /// symbol leaves the original alone, and the feeds and the rail come
    /// with it.
    #[test]
    fn a_new_window_is_a_copy_that_goes_its_own_way() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let window = open(&app, &shared);
            let find = |symbol: &str| window.index.find(symbol, None).expect(symbol);
            window.show(find("ES"));
            window.split_focused(true);
            window.split_focused(false);
            let ids = window.layout.borrow().leaves();
            window.set_linked(ids[2], false);

            let copy = window.new_window().expect("a copy");
            assert_eq!(shared.windows().len(), 2);
            assert_eq!(copy.title(), "ES", "the same symbol");
            assert_eq!(copy.layout.borrow().leaves().len(), 3, "the same arrangement");
            let linked: Vec<bool> = copy.layout.borrow().leaves().iter().map(|id| copy.pane(*id).unwrap().linked()).collect();
            assert_eq!(linked, [true, true, false]);
            let feeds = |window: &Window| window.feeds().iter().map(|feed| feed.provider.id().to_string()).collect::<Vec<_>>();
            assert_eq!(feeds(&copy), feeds(&window), "the same feeds");
            let uid = |window: &Window, at: usize| window.pane(window.layout.borrow().leaves()[at]).unwrap().uid.borrow().clone();
            assert_ne!(uid(&copy, 0), uid(&window, 0), "a name of its own among the drawings");

            assert!(copy.show_from_rail(find("NQ")));
            assert_eq!(copy.title(), "NQ");
            assert_eq!((shown(&copy, 0), shown(&copy, 1), shown(&copy, 2)), ("NQ".into(), "NQ".into(), "ES".into()));
            assert_eq!((window.title(), shown(&window, 0)), ("ES".into(), "ES".into()), "the original is not touched");
        });
    }

    /// Two windows, ES and NQ, two chartbooks each: a click in either
    /// sidebar moves its own window's linked charts, on screen and in the
    /// chartbook not showing, and nothing in the other window; an unlinked
    /// chart stays put. Link all and Unlink all, from the tab and from the
    /// Windows menu, reach what they say.
    #[test]
    fn a_sidebar_click_moves_only_its_own_windows_linked_charts() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let es = open(&app, &shared);
            let find = |symbol: &str| es.index.find(symbol, None).expect(symbol);
            es.show(find("ES"));
            es.split_focused(true);
            es.open_chartbook("Two", None, None);
            assert_eq!(shown(&es, 0), "ES", "a new chartbook's chart is linked");
            es.activate_book(0);
            let nq = es.new_window().expect("a copy");
            nq.show_from_rail(find("NQ"));
            // One chart of the ES window's first chartbook keeps its own.
            let pinned = es.layout.borrow().leaves()[1];
            es.set_linked(pinned, false);

            assert!(es.show_from_rail(find("CL")));
            assert_eq!((shown(&es, 0), shown(&es, 1)), ("CL".into(), "ES".into()), "the unlinked chart stays put");
            assert_eq!(kept(&es, 1), ["CL"], "the chartbook not showing follows");
            assert_eq!((shown(&nq, 0), shown(&nq, 1), kept(&nq, 1)[0].as_str()), ("NQ".into(), "NQ".into(), "NQ"));
            assert!(nq.show_from_rail(find("GC")));
            assert_eq!((shown(&es, 0), kept(&es, 1)[0].as_str()), ("CL".into(), "CL"), "nothing in the other window");
            assert_eq!(kept(&nq, 1), ["GC"]);

            // Unlink all from the tab, then the window moves alone.
            es.link_book(false);
            assert!(es.show_from_rail(find("SI")));
            assert_eq!(shown(&es, 0), "CL");
            assert_eq!(kept(&es, 1), ["SI"], "the other chartbook is still linked");
            // Link all from the tab: the focused chart, the unlinked ES
            // one, gives the window its symbol, and every linked chart
            // follows, in the other chartbook too.
            WidgetExt::activate_action(&es.window, "win.link-book", None).expect("the action");
            assert_eq!((shown(&es, 0), shown(&es, 1)), ("ES".into(), "ES".into()));
            assert_eq!(kept(&es, 1), ["ES"]);
            // Unlink all and Link all for the whole window, from its menu.
            WidgetExt::activate_action(&es.window, "win.unlink-window", None).expect("the action");
            assert!(es.books.borrow()[1].panes.iter().all(|pane| !pane.linked));
            assert!(es.panes.borrow().iter().all(|pane| !pane.linked()));
            // Nothing linked: a click charts the focused chart, and only it.
            assert!(es.show_from_rail(find("ZB")));
            assert_eq!((shown(&es, 0), shown(&es, 1), kept(&es, 1)[0].as_str()), ("ES".into(), "ZB".into(), "ES"));
            assert_eq!(es.title(), "ZB", "nothing linked: the focused chart's symbol");
            WidgetExt::activate_action(&es.window, "win.link-window", None).expect("the action");
            assert_eq!((shown(&es, 0), shown(&es, 1), kept(&es, 1)[0].as_str()), ("ZB".into(), "ZB".into(), "ZB"));
            assert_eq!(es.title(), "ZB");
            assert_eq!(nq.title(), "GC");
        });
    }

    /// A change to a chart template or a chartbook template reaches both
    /// windows; a chart the template adds in the other window is linked,
    /// on that window's own symbol.
    #[test]
    fn templates_reach_every_window() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let es = open(&app, &shared);
            let find = |symbol: &str| es.index.find(symbol, None).expect(symbol);
            let rsi = vec![omacharts_engine::Indicator::new(1, omacharts_engine::IndicatorKind::Rsi)];
            let study = crate::templates::create_from(&store, "Study", rsi);
            es.put_on_template(&es.focused_pane(), Some(study.id));
            es.show(find("ES"));
            es.save_as_new_book_template("Pair");
            es.split_focused(true);

            let nq = es.new_window().expect("a copy");
            nq.show_from_rail(find("NQ"));
            assert_eq!((shown(&es, 0), shown(&es, 1)), ("ES".into(), "ES".into()));

            // A study added to the chart template reaches the copy's chart.
            let both = vec![
                omacharts_engine::Indicator::new(1, omacharts_engine::IndicatorKind::Rsi),
                omacharts_engine::Indicator::new(2, omacharts_engine::IndicatorKind::Atr),
            ];
            es.set_template_indicators(study.id, both.clone());
            let on_study = |window: &Window| {
                window.panes.borrow().iter().filter(|pane| pane.template.get() == Some(study.id)).map(|pane| pane.indicators.borrow().len()).collect::<Vec<_>>()
            };
            assert!(!on_study(&nq).is_empty() && on_study(&nq).iter().all(|n| *n == 2), "{:?}", on_study(&nq));

            // A third chart split in the ES window's chartbook, on its
            // chartbook template, comes to the NQ window's on it too, linked
            // and on the NQ window's own symbol.
            assert_eq!(nq.layout.borrow().leaves().len(), 2);
            es.split_focused(false);
            es.save_workspace();
            assert_eq!(nq.layout.borrow().leaves().len(), 3, "the copy's chartbook followed the template");
            assert!(nq.panes.borrow().iter().all(|pane| pane.linked()));
            assert_eq!((shown(&nq, 0), shown(&nq, 1), shown(&nq, 2)), ("NQ".into(), "NQ".into(), "NQ".into()));
            assert_eq!(shown(&es, 2), "ES");
        });
    }

    /// A command at one window acts on that window alone: a symbol given to
    /// a linked chart is the window's, and moves its linked charts and
    /// nothing in the other window. `windows symbol` and `windows link` do
    /// what a sidebar click and the Windows menu do.
    #[test]
    fn a_command_moves_only_its_own_window() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            let second = open(&app, &shared);
            let find = |symbol: &str| first.index.find(symbol, None).expect(symbol);
            first.show(find("ES"));
            first.split_focused(true);
            second.show(find("NQ"));

            let out = command(&first, &["chart", "set", "--symbol", "CL"]);
            assert_eq!(out.code, 0, "{}", out.err);
            assert!(out.out.contains("1 other linked chart in the window now shows CL"), "{}", out.out);
            assert_eq!((shown(&first, 0), shown(&first, 1)), ("CL".into(), "CL".into()));
            assert_eq!(first.title(), "CL");
            assert_eq!(shown(&second, 0), "NQ", "the other window is not touched");

            let out = command(&second, &["windows", "symbol", "GC", "--json"]);
            assert_eq!(out.code, 0, "{}", out.err);
            let parsed: Value = serde_json::from_str(out.out.trim()).expect("json");
            assert_eq!(parsed["symbol"], "GC");
            assert_eq!((second.title(), shown(&second, 0)), ("GC".into(), "GC".into()));
            assert_eq!(first.title(), "CL");

            let out = command(&first, &["windows", "link", "off"]);
            assert_eq!(out.code, 0, "{}", out.err);
            assert!(first.panes.borrow().iter().all(|pane| !pane.linked()));
            let listed = command(&first, &["chart", "list", "--json"]);
            let parsed: Value = serde_json::from_str(listed.out.trim()).expect("json");
            assert!(parsed["charts"].as_array().unwrap().iter().all(|chart| chart["linked"] == false), "{parsed}");
            assert!(second.panes.borrow().iter().all(|pane| pane.linked()), "nor here");
        });
    }

    /// The Windows submenu: New window and Close window, then Link all and
    /// Unlink all, then every window open by its title, this one checked;
    /// another picked is raised, and this one stays checked.
    #[test]
    fn the_windows_submenu_lists_every_window_with_this_one_checked() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            let find = |symbol: &str| first.index.find(symbol, None).expect(symbol);
            first.show(find("ES"));
            let second = open(&app, &shared);
            second.show(find("NQ"));

            let menu = first.windows_menu();
            assert_eq!(menu.n_items(), 3, "three sections");
            let label = |model: &gio::MenuModel, at: i32| {
                model.item_attribute_value(at, "label", None).and_then(|v| v.get::<String>()).unwrap_or_default()
            };
            let rows = |at: i32| {
                let section = menu.item_link(at, gio::MENU_LINK_SECTION).expect("a section");
                (0..section.n_items()).map(|n| label(&section, n)).collect::<Vec<_>>()
            };
            assert_eq!(rows(0), ["New window", "Rename window…", "Close window"]);
            assert_eq!(rows(1), ["Link all charts", "Unlink all charts"]);
            assert_eq!(shortcuts::accel("win.new-window"), Some("<Ctrl><Alt><Shift>n"));
            assert_eq!(shortcuts::accel("win.rename-window"), None, "a menu item, with no key");

            let listed = menu.item_link(2, gio::MENU_LINK_SECTION).expect("the windows");
            let names: Vec<String> = (0..listed.n_items()).map(|at| label(&listed, at)).collect();
            assert_eq!(names, ["ES", "NQ"]);
            let target = |at: i32| {
                listed.item_attribute_value(at, "target", None).and_then(|v| v.get::<String>()).unwrap_or_default()
            };
            let state = |window: &Window| {
                window.window.lookup_action("raise-window").and_then(|action| action.state()).and_then(|v| v.get::<String>())
            };
            assert_eq!(state(&first), Some(target(0)), "this one is checked");
            assert_eq!(state(&second), Some(target(1)));

            WidgetExt::activate_action(&first.window, "win.raise-window", Some(&target(1).to_variant())).expect("the action");
            assert_eq!(state(&first), Some(target(0)), "still this one");

            // Retitled, every window's list says so.
            first.show(find("GC"));
            let listed = second.windows_menu().item_link(2, gio::MENU_LINK_SECTION).expect("the windows");
            assert_eq!(label(&listed, 0), "GC");

            // Renamed too.
            first.rename(Some("Big_Metals"));
            let listed = second.windows_menu().item_link(2, gio::MENU_LINK_SECTION).expect("the windows");
            assert_eq!(label(&listed, 0), "Big__Metals", "an underscore is not a mnemonic");
        });
    }

    /// Rename window…: a title of its own, on the window and written down,
    /// whatever it charts; blank, its symbol names it again, live. A copy
    /// never takes the title, and a relaunch finds it.
    #[test]
    fn a_window_renamed_keeps_its_title_until_it_is_cleared() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let window = open(&app, &shared);
            let find = |symbol: &str| window.index.find(symbol, None).expect(symbol);
            window.show(find("ES"));
            assert!(window.window.lookup_action("rename-window").is_some(), "the menu item has its action");

            window.rename(Some("  Indices "));
            assert_eq!(window.title(), "Indices");
            assert_eq!(window.window.title().as_deref(), Some("Indices"));
            assert!(window.show_from_rail(find("GC")));
            assert_eq!(window.title(), "Indices", "whatever it charts");
            assert_eq!(window.symbol_title(), "GC", "what the dialog shows while the field is empty");
            let entry = windows::entry(&store, window.window_id()).expect("written down");
            assert_eq!(entry["title"], "Indices");

            let copy = window.new_window().expect("a copy");
            assert_eq!(copy.title(), "GC", "never its title");
            assert!(windows::entry(&store, copy.window_id()).expect("written down").get("title").is_none());

            // The next launch finds it called so.
            let next = Shared::new(store.clone());
            next.open_windows_with(|shared, id| Window::build_for(&app, shared, vec![synthetic()], id));
            let titles: Vec<String> = next.windows().iter().map(|window| window.title()).collect();
            assert_eq!(titles, ["Indices", "GC"]);

            window.rename(Some("   "));
            assert_eq!(window.window.title().as_deref(), Some("GC"));
            assert!(window.show_from_rail(find("NQ")));
            assert_eq!(window.window.title().as_deref(), Some("NQ"), "the symbol names it again, as it changes");
            let entry = windows::entry(&store, window.window_id()).expect("written down");
            assert!(entry.get("title").is_none(), "only a title somebody gave is written: {entry}");
        });
    }

    /// The commands: the windows listed with their symbols and renamed;
    /// `--window` picks one when none is open; a title two windows share is
    /// refused, naming both; and with two windows, what a chart command did
    /// names the window it did it in.
    #[test]
    fn the_windows_are_listed_and_named_from_the_command_line() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            let find = |symbol: &str| first.index.find(symbol, None).expect(symbol);
            first.show(find("ES"));
            let alone = command(&first, &["chart", "list"]);
            assert!(!alone.out.contains("window"), "one window, nothing to tell apart: {}", alone.out);
            let second = open(&app, &shared);
            second.show(find("NQ"));

            let listed = command(&first, &["windows", "list", "--json"]);
            let listed: serde_json::Value = serde_json::from_str(&listed.out).expect("json");
            let rows = listed["windows"].as_array().expect("windows");
            assert_eq!(rows.len(), 2);
            assert_eq!((rows[0]["title"].as_str(), rows[0]["symbol"].as_str()), (Some("ES"), Some("ES")));
            assert_eq!(rows[1]["title"], "NQ");
            assert_eq!(rows[1]["linked"], 1);
            assert_eq!(rows[1]["charts"], 1);
            let text = command(&first, &["windows"]);
            assert!(text.out.contains("1 of 1 linked"), "{}", text.out);

            // Named back with the chart it changed.
            let set = command(&second, &["chart", "set", "--resolution", "5m"]);
            assert_eq!(set.code, 0, "{}", set.err);
            assert!(set.out.trim_end().ends_with(", window NQ"), "{}", set.out);
            let json = command(&second, &["chart", "set", "--resolution", "15m", "--json"]);
            let json: serde_json::Value = serde_json::from_str(&json.out).expect("json");
            assert_eq!(json["window"]["title"], "NQ");

            // A title two windows share is refused, naming both.
            first.show(find("NQ"));
            let both = command(&first, &["windows", "focus", "nq"]);
            assert_eq!(both.code, crate::cli::EXIT_AMBIGUOUS);
            assert!(both.err.contains(&format!("id {}", first.window_id())) && both.err.contains(&format!("id {}", second.window_id())), "{}", both.err);

            // Renamed, it is picked by its title, and the list says so.
            let renamed = command(&second, &["windows", "rename", "Tech"]);
            assert_eq!(renamed.code, 0, "{}", renamed.err);
            assert_eq!(renamed.out.trim(), format!("window {} is called \"Tech\"", second.window_id()));
            assert_eq!(second.window.title().as_deref(), Some("Tech"));
            let listed = command(&first, &["windows", "list", "--json"]);
            let listed: serde_json::Value = serde_json::from_str(&listed.out).expect("json");
            assert_eq!((listed["windows"][1]["title"].as_str(), listed["windows"][1]["custom"].as_bool()), (Some("Tech"), Some(true)));
            assert_eq!(listed["windows"][0]["custom"], false);
            assert_eq!(command(&first, &["windows", "focus", "tech"]).code, 0);
            let cleared = command(&second, &["windows", "rename", "", "--json"]);
            let cleared: serde_json::Value = serde_json::from_str(&cleared.out).expect("json");
            assert_eq!((cleared["title"].as_str(), cleared["custom"].as_bool()), (Some("NQ"), Some(false)));
            assert_eq!(second.title(), "NQ");
            second.rename(Some("Tech"));

            // With none open, `--window` picks among those written down.
            first.save_workspace();
            second.save_workspace();
            let args: Vec<String> = ["omacharts", "chartbook", "list"].iter().map(|word| word.to_string()).collect();
            let picked = crate::cli::run_for(&args, &store, None, &crate::cli::Here, Some(&second.window_id().to_string()));
            assert_eq!(picked.code, 0, "{}", picked.err);
            let nobody = crate::cli::run_for(&args, &store, None, &crate::cli::Here, Some("Metals"));
            assert_eq!(nobody.code, crate::cli::EXIT_NOT_FOUND);

            // And renamed there as data, by its title; left out, cleared.
            let rename = |words: &[&str], window: Option<&str>| {
                let args: Vec<String> = std::iter::once("omacharts").chain(words.iter().copied()).map(String::from).collect();
                crate::cli::run_for(&args, &store, None, &crate::cli::Here, window)
            };
            let metals = rename(&["windows", "rename", "Metals"], Some("Tech"));
            assert_eq!(metals.code, 0, "{}", metals.err);
            assert_eq!(metals.out.trim(), format!("window {} is called \"Metals\"", second.window_id()));
            assert_eq!(windows::entry(&store, second.window_id()).expect("written")["title"], "Metals");
            let cleared = rename(&["windows", "rename"], Some("Metals"));
            assert_eq!(cleared.code, 0, "{}", cleared.err);
            assert!(cleared.out.contains("is called \"NQ\", after its symbol"), "{}", cleared.out);
            assert!(windows::entry(&store, second.window_id()).expect("written").get("title").is_none());
        });
    }

    /// A window's feeds are its own: chosen in one window, the stored order
    /// is what that window charts from, and every other window keeps what
    /// it charted from. A window that never chose follows the stored order.
    #[test]
    fn feeds_chosen_in_one_window_leave_the_others_as_they_were() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            let second = open(&app, &shared);
            assert!(second.feed_order.borrow().is_none(), "follows the stored order");
            first.follow_stored_order();
            second.keep_own_order();
            assert_eq!(second.own_order(), ["synthetic"], "kept what it charts from");
            assert_eq!(first.own_order(), crate::feeds::stored_order(&store));
            let entry = windows::entry(&store, second.window_id()).expect("written down");
            assert_eq!(entry["feeds"], json!(["synthetic"]));

            // New window copies them.
            let copy = second.new_window().expect("a copy");
            assert_eq!(copy.own_order(), ["synthetic"]);
        });
    }
}
