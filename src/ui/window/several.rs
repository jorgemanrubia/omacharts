//! A window among several: its title, the Windows submenu, copying it,
//! renaming it, closing it and writing it down.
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

/// What the rename dialog's field says while it is empty.
pub const AUTOMATIC_TITLE_HINT: &str = "Leave empty to use the current symbol as the window title";

impl Window {
    /// Which window this is among those written down.
    pub fn window_id(&self) -> Id {
        self.id.get()
    }

    /// What the window is called: its own title, or the symbol of the
    /// focused chart in the chartbook showing, as the chart's header writes
    /// it.
    pub fn title(&self) -> String {
        self.custom_title.borrow().clone().unwrap_or_else(|| self.automatic_title())
    }

    /// The symbol of the focused chart, or one still being found, as its
    /// header writes it: "ES", not "ESH7", and no resolution.
    fn automatic_title(&self) -> String {
        let panes = self.panes.borrow();
        let focused = panes.iter().find(|pane| pane.id == self.focused.get()).or_else(|| panes.first());
        let named = focused.map(|pane| {
            let (symbol, suffix) = super::stored_symbol(pane.instrument.borrow().as_ref(), pane.pending.borrow().as_ref());
            windows::spell(&symbol, suffix.as_deref())
        });
        named.filter(|named| !named.is_empty()).unwrap_or_else(|| windows::UNTITLED.to_string())
    }

    /// Put the title on the window, where Hyprland's switcher, the bar and
    /// window rules read it, and in every Windows submenu, when it changed.
    /// Cheap enough to ask after anything that may have moved it: the focus,
    /// a symbol, the chartbook showing.
    pub(super) fn retitle(&self) {
        let title = self.title();
        if self.window.title().as_deref() != Some(title.as_str()) {
            self.window.set_title(Some(&title));
            self.shared.windows_changed();
        }
    }

    /// Give the window `title` as its own, or with `None` (or nothing but
    /// spaces) go back to naming it after its focused chart.
    pub fn rename(self: &Rc<Self>, title: Option<&str>) {
        let title = title.map(str::trim).filter(|title| !title.is_empty()).map(String::from);
        if *self.custom_title.borrow() == title {
            return;
        }
        *self.custom_title.borrow_mut() = title;
        self.retitle();
        self.save_workspace();
    }

    /// Rename window…: the window's own title, asked for in a dialog. The
    /// field is empty while the window has none, and saved empty goes back
    /// to the automatic title.
    pub fn ask_window_title(self: &Rc<Self>) {
        let current = self.custom_title.borrow().clone().unwrap_or_default();
        let this = self.clone();
        crate::ui::preferences::ask_window_title(&self.window, &current, AUTOMATIC_TITLE_HINT, move |chosen| {
            this.rename(Some(&chosen));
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
    /// always what else it keeps of its own: its title, which of the rail,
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
            entry["title"] = json!(*self.custom_title.borrow());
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
    /// chartbooks on the same templates, the same symbols and the same rail,
    /// charting from the same feeds and trading in the same account; never
    /// its title, so two windows are not both called the same by name. Each
    /// link group its charts and rails are in becomes the next one no chart
    /// and no rail uses, so what moved together still does, and never with
    /// this window. Out of groups, the rest are Unlinked, and the copy says
    /// so.
    pub fn new_window(self: &Rc<Self>) -> Option<Rc<Window>> {
        let app = self.window.application().and_downcast::<adw::Application>()?;
        // Every window as it is now, for the groups in use.
        for window in self.shared.windows() {
            window.save_workspace();
        }
        let mut entry = windows::entry(&self.store, self.window_id())?;
        let id = self.shared.new_window_id();
        entry["id"] = json!(id);
        entry["title"] = Value::Null;
        let used = windows::groups_in_use(&self.store);
        let unlinked = windows::regroup(&mut entry["workspace"], &used);
        // Each chart its own name among the drawings, as a copied chart is.
        fresh_names(&mut entry["workspace"]);
        let mut all = windows::entries(&self.store);
        all.push(entry);
        windows::save_entries(&self.store, &all);

        let providers: Vec<Arc<dyn omacharts_engine::Provider>> =
            self.feeds.borrow().iter().map(|feed| feed.provider.clone()).collect();
        let copy = Window::build_for(&app, &self.shared, providers, Some(id));
        copy.window.present();
        if unlinked != (0, 0) {
            copy.say_out_of_groups(unlinked);
        }
        Some(copy)
    }

    /// Say, in the window, how many of its charts and rails are on no group
    /// for want of a free one.
    fn say_out_of_groups(&self, (charts, rails): (usize, usize)) {
        let counted = |n: usize, one: &str, many: &str| match n {
            1 => format!("a {one}"),
            n => format!("{n} {many}"),
        };
        let what = match (charts, rails) {
            (0, rails) => counted(rails, "sidebar", "sidebars"),
            (charts, 0) => counted(charts, "chart", "charts"),
            (charts, rails) => format!("{} and {}", counted(charts, "chart", "charts"), counted(rails, "sidebar", "sidebars")),
        };
        let (groups, are) = match charts + rails {
            1 => ("No link group was free", "is"),
            _ => ("No link groups were free", "are"),
        };
        let text = format!("{groups}, so {what} in this window {are} Unlinked");
        self.say(crate::log_words::note("Windows", text.clone()));
        #[cfg(test)]
        self.toasted.borrow_mut().push(text.clone());
        self.ensure_toasts();
        if let Some(toasts) = self.trade.toasts.borrow().as_ref() {
            let toast = adw::Toast::new(&text);
            toast.set_timeout(8);
            toasts.add_toast(toast);
        }
    }

    /// What the window has said in a toast of its own.
    #[cfg(test)]
    fn toasts_said(&self) -> Vec<String> {
        self.toasted.borrow().clone()
    }

    // -- the menu ----------------------------------------------------------

    /// The Windows submenu: New window, Rename window… and Close window,
    /// then every window open by its title, this one checked.
    pub(super) fn windows_menu(&self) -> gio::Menu {
        let menu = gio::Menu::new();
        let acts = gio::Menu::new();
        shortcuts::append(&acts, "New window", "win.new-window");
        shortcuts::append(&acts, "Rename window…", "win.rename-window");
        shortcuts::append(&acts, "Close window", "win.close-window");
        menu.append_section(None, &acts);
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
    use omacharts_engine::LinkGroup;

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

    fn chart(window: &Rc<Window>, symbol: &str) {
        let instrument = window.index.find(symbol, None).expect("a symbol the inventory has");
        window.show_in(&window.focused_pane(), instrument);
    }

    /// Run a command at `window`, as a terminal would with it used last.
    fn command(window: &Rc<Window>, words: &[&str]) -> crate::cli::Outcome {
        let args: Vec<String> = std::iter::once("omacharts").chain(words.iter().copied()).map(String::from).collect();
        let live: &dyn crate::cli::Live = window;
        crate::cli::run(&args, &window.store, Some(live), &crate::cli::Here)
    }

    /// A window with no title of its own is named after its focused chart,
    /// and follows it: a new symbol, another chart focused. A title of its
    /// own wins, and taking it away, or giving it nothing but spaces, goes
    /// back to the symbol. Only the title of its own is written down.
    #[test]
    fn a_window_is_named_after_its_focused_chart_until_it_is_given_a_name() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let window = open(&app, &shared);
            chart(&window, "ES");
            assert_eq!(window.title(), "ES");
            assert_eq!(window.window.title().as_deref(), Some("ES"), "Hyprland reads it off the window");

            window.split_focused(true);
            chart(&window, "NQ");
            assert_eq!(window.window.title().as_deref(), Some("NQ"), "the chart split off has the focus");
            let first = window.layout.borrow().leaves()[0];
            window.focus(first);
            assert_eq!(window.window.title().as_deref(), Some("ES"), "focusing another chart retitles");

            window.rename(Some("Indices"));
            assert_eq!(window.window.title().as_deref(), Some("Indices"));
            chart(&window, "GC");
            assert_eq!(window.title(), "Indices", "its own title stays whatever it charts");
            let entry = windows::entry(&store, window.window_id()).expect("written down");
            assert_eq!(entry["title"], "Indices");

            window.rename(Some("   "));
            assert_eq!(window.title(), "GC");
            let entry = windows::entry(&store, window.window_id()).expect("written down");
            assert!(entry["title"].is_null(), "an automatic title is worked out, not written: {entry}");
        });
    }

    /// Quitting keeps every window, closing one of several forgets it, and
    /// the last window closing is kept like a quit. The next launch opens
    /// every window kept, each with its chartbooks and its title, and the
    /// one used last is used last again.
    #[test]
    fn quitting_keeps_every_window_and_close_window_forgets_one() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            // Unlinked, as windows opened from scratch both start on Group
            // 1, and three windows showing three symbols on one group is
            // not a state anything leaves them in.
            let first = open(&app, &shared);
            first.link_book(LinkGroup::Unlinked);
            chart(&first, "ES");
            let second = open(&app, &shared);
            second.link_book(LinkGroup::Unlinked);
            chart(&second, "NQ");
            second.rename(Some("Tech"));
            let third = open(&app, &shared);
            third.link_book(LinkGroup::Unlinked);
            chart(&third, "GC");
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
            assert_eq!(open.iter().map(|window| window.title()).collect::<Vec<_>>(), ["ES", "Tech"]);
            assert_eq!(open[1].custom_title.borrow().as_deref(), Some("Tech"));
            assert_eq!(last.map(|window| window.window_id()), Some(second.window_id()), "the one used last");

            // The last window closing by itself is a quit, not a forgetting.
            close(&open[1]);
            close(&open[0]);
            assert_eq!(windows::entries(&store).len(), 1, "the last one is kept");
        });
    }

    /// New window is a copy, on groups of its own: what moved together in
    /// the original moves together in the copy, on a group nobody else is
    /// on, and never with the original. No title of its own comes with it;
    /// the feeds and the rail do.
    #[test]
    fn a_new_window_is_a_copy_on_groups_of_its_own() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let window = open(&app, &shared);
            chart(&window, "ES");
            window.split_focused(true);
            window.split_focused(false);
            let ids = window.layout.borrow().leaves();
            window.set_pane_group(ids[0], LinkGroup::Group(1));
            window.set_pane_group(ids[1], LinkGroup::Group(1));
            window.set_pane_group(ids[2], LinkGroup::Unlinked);
            window.rename(Some("ES"));
            window.save_workspace();
            let used = windows::groups_in_use(&store);

            let copy = window.new_window().expect("a copy");
            assert_eq!(shared.windows().len(), 2);
            assert!(copy.custom_title.borrow().is_none(), "never its title");
            assert_eq!(copy.title(), "ES", "named after the same chart");
            assert_eq!(copy.layout.borrow().leaves().len(), 3, "the same arrangement");
            let groups: Vec<LinkGroup> = copy.layout.borrow().leaves().iter().map(|id| copy.pane(*id).unwrap().group()).collect();
            assert_eq!(groups[0], groups[1], "what moved together still does");
            assert!(groups[0].is_linked() && !used.contains(&groups[0]), "on a group nobody was on: {groups:?} {used:?}");
            assert_eq!(groups[2], LinkGroup::Unlinked);
            assert_eq!(copy.rail_group(), groups[0], "the rail moves with the charts it moved");
            assert_eq!(window.rail_group(), LinkGroup::Group(1), "and the original's stays");
            let feeds = |window: &Window| window.feeds().iter().map(|feed| feed.provider.id().to_string()).collect::<Vec<_>>();
            assert_eq!(feeds(&copy), feeds(&window), "the same feeds");
            let uid = |window: &Window, at: usize| window.pane(window.layout.borrow().leaves()[at]).unwrap().uid.borrow().clone();
            assert_ne!(uid(&copy, 0), uid(&window, 0), "a name of its own among the drawings");

            // Moving the copy's group leaves the original alone.
            let gc = copy.index.find("GC", None).expect("GC");
            copy.show_in(&copy.focused_pane(), gc.clone());
            let first = copy.pane(copy.layout.borrow().leaves()[0]).unwrap();
            copy.show_in(&first, gc);
            assert!(window.pane(ids[0]).unwrap().instrument.borrow().as_ref().is_some_and(|shown| shown.symbol == "ES"));
            assert!(copy.toasts_said().is_empty(), "groups to spare: nothing to say");
        });
    }

    /// Out of free groups, the rest of the copy is Unlinked, and the copy
    /// says so.
    #[test]
    fn a_copy_with_no_groups_to_spare_says_so() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let window = open(&app, &shared);
            chart(&window, "ES");
            window.split_focused(true);
            let ids = window.layout.borrow().leaves();
            for (at, id) in ids.iter().enumerate() {
                window.set_pane_group(*id, LinkGroup::Group(at as u8 + 1));
            }
            // Every other group taken by a rail, in a window kept from
            // before.
            let books: Vec<Value> = (3..=omacharts_engine::link::GROUP_COUNT)
                .map(|n| json!({"rail_link": n, "panes": []}))
                .collect();
            windows::update(&store, 99, |entry| entry["workspace"] = json!({"books": books, "active": 0}));
            let copy = window.new_window().expect("a copy");
            let groups: Vec<LinkGroup> = copy.layout.borrow().leaves().iter().map(|id| copy.pane(*id).unwrap().group()).collect();
            assert_eq!(groups, [LinkGroup::Unlinked, LinkGroup::Unlinked]);
            assert_eq!(copy.rail_group(), LinkGroup::Unlinked);
            assert_eq!(copy.toasts_said(), ["No link groups were free, so 2 charts and a sidebar in this window are Unlinked"]);
        });
    }

    /// The ES window and its NQ copy, each on groups of its own: a click in
    /// either rail moves only its own window, a chart that joins the other
    /// window's group takes that group's symbol and goes with it from then
    /// on, and a change to a chart template or a chartbook template reaches
    /// both windows.
    #[test]
    fn groups_and_templates_reach_every_window() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let es = open(&app, &shared);
            let find = |symbol: &str| es.index.find(symbol, None).expect(symbol);
            let shown = |window: &Window, at: usize| {
                let id = window.layout.borrow().leaves()[at];
                window.pane(id).and_then(|pane| pane.instrument.borrow().as_ref().map(|i| i.symbol.clone())).unwrap_or_default()
            };
            let rsi = vec![omacharts_engine::Indicator::new(1, omacharts_engine::IndicatorKind::Rsi)];
            let study = crate::templates::create_from(&store, "Study", rsi);
            es.put_on_template(&es.focused_pane(), Some(study.id));
            es.show(find("ES"));
            es.save_as_new_book_template("Pair");
            es.split_focused(true);
            assert_eq!(es.rail_group(), LinkGroup::Group(1));

            let nq = es.new_window().expect("a copy");
            nq.show(find("NQ"));
            assert_eq!(nq.rail_group(), nq.focused_pane().group());
            assert_ne!(nq.rail_group(), LinkGroup::Group(1));
            assert_eq!((shown(&es, 0), shown(&es, 1)), ("ES".into(), "ES".into()), "NQ's group is not ES's");

            // Rail clicks move only their own window.
            assert!(es.show_from_rail(find("CL")));
            assert_eq!((shown(&es, 0), shown(&nq, 0), shown(&nq, 1)), ("CL".into(), "NQ".into(), "NQ".into()));
            assert!(nq.show_from_rail(find("GC")));
            assert_eq!((shown(&es, 1), shown(&nq, 1)), ("CL".into(), "GC".into()));

            // A chart of the NQ window joining Group 1 takes what it shows
            // in the ES window, and moves with it.
            let joiner = nq.layout.borrow().leaves()[1];
            nq.set_pane_group(joiner, LinkGroup::Group(1));
            assert_eq!(shown(&nq, 1), "CL", "joining takes the symbol from the other window");
            assert!(es.show_from_rail(find("SI")));
            assert_eq!((shown(&nq, 0), shown(&nq, 1)), ("GC".into(), "SI".into()));
            assert!(windows::entry(&store, nq.window_id()).is_some_and(|entry| entry.to_string().contains("\"SI\"")), "written down");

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
            // chartbook template, comes to the NQ window's on it too, on the
            // NQ window's own group and symbol.
            assert_eq!(nq.layout.borrow().leaves().len(), 2);
            es.split_focused(false);
            es.save_workspace();
            assert_eq!(nq.layout.borrow().leaves().len(), 3, "the copy's chartbook followed the template");
            let added = nq.layout.borrow().leaves().iter().filter_map(|id| nq.pane(*id)).map(|pane| pane.group()).collect::<Vec<_>>();
            assert!(added.iter().all(|group| *group != LinkGroup::Unlinked), "{added:?}");
        });
    }

    /// A command at one window reaches the others: a symbol given to a chart
    /// in a group moves that group's charts in every window, and the other
    /// window is drawn again from what was written.
    #[test]
    fn a_command_moves_a_group_in_every_window() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            let second = open(&app, &shared);
            let find = |symbol: &str| first.index.find(symbol, None).expect(symbol);
            first.show(find("ES"));
            second.set_pane_group(second.focused.get(), LinkGroup::Group(3));
            second.show(find("NQ"));
            assert_eq!(first.focused_pane().instrument.borrow().as_ref().map(|i| i.symbol.clone()).as_deref(), Some("ES"));
            second.set_pane_group(second.focused.get(), LinkGroup::Group(1));
            assert_eq!(second.focused_pane().instrument.borrow().as_ref().map(|i| i.symbol.clone()).as_deref(), Some("ES"), "joined");

            let out = command(&first, &["chart", "set", "--symbol", "CL"]);
            assert_eq!(out.code, 0, "{}", out.err);
            assert!(out.out.contains("1 other chart in Group 1 now shows CL"), "{}", out.out);
            let on_second = second.focused_pane().instrument.borrow().as_ref().map(|i| i.symbol.clone());
            assert_eq!(on_second.as_deref(), Some("CL"), "the other window was drawn again");

            let listed = command(&first, &["links", "list", "--json"]);
            let parsed: Value = serde_json::from_str(listed.out.trim()).expect("json");
            let charts = parsed["groups"][0]["charts"].as_array().cloned().unwrap_or_default();
            assert_eq!(charts.len(), 2, "{parsed}");
            assert!(charts.iter().all(|chart| chart["window"]["id"].is_u64()), "named by window: {parsed}");
            let rails = parsed["groups"][0]["rails"].as_array().cloned().unwrap_or_default();
            assert_eq!(rails.len(), 2, "both windows' rails are on Group 1: {parsed}");
        });
    }

    /// The Windows submenu: its three rows, then every window open by its
    /// title, this one checked; another picked is raised, and this one
    /// stays checked.
    #[test]
    fn the_windows_submenu_lists_every_window_with_this_one_checked() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            chart(&first, "ES");
            let second = open(&app, &shared);
            chart(&second, "NQ");
            second.rename(Some("Big_Tech"));

            let menu = first.windows_menu();
            assert_eq!(menu.n_items(), 2, "two sections");
            let acts = menu.item_link(0, gio::MENU_LINK_SECTION).expect("the rows");
            let label = |model: &gio::MenuModel, at: i32| {
                model.item_attribute_value(at, "label", None).and_then(|v| v.get::<String>()).unwrap_or_default()
            };
            let rows: Vec<String> = (0..acts.n_items()).map(|at| label(&acts, at)).collect();
            assert_eq!(rows, ["New window", "Rename window…", "Close window"]);
            assert_eq!(shortcuts::accel("win.new-window"), Some("<Ctrl><Alt><Shift>n"));
            assert_eq!(shortcuts::accel("win.rename-window"), Some("<Ctrl><Alt><Shift>r"));

            let listed = menu.item_link(1, gio::MENU_LINK_SECTION).expect("the windows");
            let names: Vec<String> = (0..listed.n_items()).map(|at| label(&listed, at)).collect();
            assert_eq!(names, ["ES", "Big__Tech"], "an underscore is not a mnemonic");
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
            chart(&first, "GC");
            let listed = second.windows_menu().item_link(1, gio::MENU_LINK_SECTION).expect("the windows");
            assert_eq!(label(&listed, 0), "GC");
        });
    }

    /// The commands: the windows listed, renamed and closed; `--window`
    /// picks one when none is open; and with two windows, what a chart
    /// command did names the window it did it in.
    #[test]
    fn the_windows_are_listed_renamed_and_named_from_the_command_line() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let app = app();
            let shared = Shared::new(store.clone());
            let first = open(&app, &shared);
            chart(&first, "ES");
            let alone = command(&first, &["chart", "list"]);
            assert!(!alone.out.contains("window"), "one window, nothing to tell apart: {}", alone.out);
            let second = open(&app, &shared);
            chart(&second, "NQ");

            let listed = command(&first, &["windows", "list", "--json"]);
            let listed: serde_json::Value = serde_json::from_str(&listed.out).expect("json");
            let rows = listed["windows"].as_array().expect("windows");
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0]["title"], "ES");
            assert_eq!(rows[1]["title"], "NQ");
            assert_eq!(rows[1]["custom"], false);

            let renamed = command(&first, &["windows", "rename", &second.window_id().to_string(), "Tech"]);
            assert_eq!(renamed.code, 0, "{}", renamed.err);
            assert_eq!(second.title(), "Tech");

            // Named back with the chart it changed.
            let set = command(&second, &["chart", "set", "--resolution", "5m"]);
            assert_eq!(set.code, 0, "{}", set.err);
            assert!(set.out.trim_end().ends_with(", window Tech"), "{}", set.out);
            let json = command(&second, &["chart", "set", "--resolution", "15m", "--json"]);
            let json: serde_json::Value = serde_json::from_str(&json.out).expect("json");
            assert_eq!(json["window"]["title"], "Tech");

            // A name two windows share is refused, naming both.
            first.rename(Some("Tech"));
            let both = command(&first, &["windows", "focus", "Tech"]);
            assert_eq!(both.code, crate::cli::EXIT_AMBIGUOUS);
            assert!(both.err.contains(&format!("id {}", first.window_id())) && both.err.contains(&format!("id {}", second.window_id())), "{}", both.err);

            // With none open, `--window` picks among those written down.
            first.save_workspace();
            second.save_workspace();
            let args: Vec<String> = ["omacharts", "chartbook", "list"].iter().map(|word| word.to_string()).collect();
            let picked = crate::cli::run_for(&args, &store, None, &crate::cli::Here, Some(&second.window_id().to_string()));
            assert_eq!(picked.code, 0, "{}", picked.err);
            let nobody = crate::cli::run_for(&args, &store, None, &crate::cli::Here, Some("Metals"));
            assert_eq!(nobody.code, crate::cli::EXIT_NOT_FOUND);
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
