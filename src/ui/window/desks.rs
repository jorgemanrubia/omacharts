//! The window's desks: the row of tabs along the top, the Desks submenu, and
//! putting another desk on screen.
//!
//! What a desk is written down as is [`crate::desks`]'s. The window holds
//! the one on screen, as the window itself, and nothing of the others: they
//! are read off the store when their tabs are drawn or one is opened, so a
//! change made to one elsewhere, by a command or a template, is never
//! written over by what this window remembers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{json, Value};

use super::Window;
use crate::desks::{self, Desk, Id};
use crate::ui::{drop_line, shortcuts};
use crate::windows;

/// The Desks submenu's heading in the main menu.
pub const DESKS_MENU: &str = "Desks";

/// How much of a desk's name its tab shows.
const NAME_CHARS: i32 = 16;

/// The row of desk tabs along the top of the window, and the button for one
/// more past its end.
///
/// Boxes rather than an `AdwTabBar`, which is the face of a view owning a
/// widget for every page: a desk is no page, it is the same widgets showing
/// something else.
pub(super) struct DeskBar {
    pub root: gtk::Box,
    scroller: gtk::ScrolledWindow,
    tabs: gtk::Box,
    drawn: RefCell<Vec<DeskTab>>,
}

#[derive(Clone)]
struct DeskTab {
    id: Id,
    root: gtk::Box,
    name: gtk::Label,
}

impl DeskTab {
    /// Call the tab `title`, cut short past [`NAME_CHARS`]. Only then may
    /// it be cut: a label that may always be shrinks to nothing before the
    /// row scrolls. And only then is there more for a tooltip to say.
    fn say(&self, title: &str) {
        let cut = title.chars().count() as i32 > NAME_CHARS;
        let (wide, how) = if cut { (NAME_CHARS, gtk::pango::EllipsizeMode::End) } else { (-1, gtk::pango::EllipsizeMode::None) };
        self.name.set_label(title);
        self.name.set_ellipsize(how);
        self.name.set_width_chars(wide);
        self.name.set_max_width_chars(wide);
        self.root.set_tooltip_text(cut.then_some(title));
    }
}

impl DeskBar {
    pub fn new() -> DeskBar {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("desk-bar");
        root.set_visible(false);
        let tabs = gtk::Box::builder().spacing(2).accessible_role(gtk::AccessibleRole::TabList).build();
        let scroller = gtk::ScrolledWindow::new();
        scroller.add_css_class("desk-scroller");
        // External: it scrolls, with no bar to say so, and gives way in a
        // narrow window where Never would hold the window open.
        scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        scroller.set_propagate_natural_width(true);
        scroller.set_child(Some(&tabs));
        // A wheel turns the row sideways, which is the only way it goes.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let along = scroller.hadjustment();
        wheel.connect_scroll(move |_, dx, dy| {
            along.set_value(along.value() + (dx + dy) * 48.0);
            glib::Propagation::Stop
        });
        scroller.add_controller(wheel);
        let (row, within) = (tabs.downgrade(), scroller.downgrade());
        scroller.hadjustment().connect_changed(move |_| {
            if let (Some(within), Some(row)) = (within.upgrade(), row.upgrade()) {
                reveal_active(&within, &row);
            }
        });
        root.append(&scroller);

        let add = gtk::Button::from_icon_name("list-add-symbolic");
        add.add_css_class("flat");
        add.add_css_class("desk-add");
        add.set_valign(gtk::Align::Center);
        add.set_focus_on_click(false);
        add.set_tooltip_text(Some("New desk"));
        add.set_action_name(Some("win.new-desk"));
        root.append(&add);
        DeskBar { root, scroller, tabs, drawn: RefCell::default() }
    }

    fn tab(&self, id: Id) -> Option<DeskTab> {
        self.drawn.borrow().iter().find(|tab| tab.id == id).cloned()
    }

    /// Scroll the row to have the tab on screen in it. Laid out again, for a
    /// tab more or a narrower window, it does so by itself.
    fn reveal_active(&self) {
        reveal_active(&self.scroller, &self.tabs);
    }
}

/// See [`DeskBar::reveal_active`]. From idle, as the row is told how wide it
/// is while it is being laid out, which is no moment to scroll it.
fn reveal_active(scroller: &gtk::ScrolledWindow, tabs: &gtk::Box) {
    let (scroller, tabs) = (scroller.downgrade(), tabs.downgrade());
    glib::idle_add_local_once(move || {
        let (Some(scroller), Some(tabs)) = (scroller.upgrade(), tabs.upgrade()) else { return };
        let mut child = tabs.first_child();
        while let Some(tab) = child {
            if tab.has_css_class("active") {
                if let Some(at) = tab.compute_bounds(&tabs) {
                    scroller.hadjustment().clamp_page(at.x() as f64, (at.x() + at.width()) as f64);
                }
                return;
            }
            child = tab.next_sibling();
        }
    });
}

impl Window {
    /// The window's desks as they stand, the one on screen under the name
    /// it goes by now.
    pub fn desks(&self) -> Vec<Desk> {
        let entry = windows::entry(&self.store, self.window_id()).unwrap_or(Value::Null);
        let mut all = desks::list(&entry);
        if let Some(shown) = all.iter_mut().find(|desk| desk.on_screen) {
            shown.title = self.desk_title();
            shown.symbol = self.symbol.borrow().clone();
            shown.chartbooks = self.books.borrow().len().max(1);
        }
        all
    }

    /// What the desk on screen is called: the name it was given, or else its
    /// symbol, as the window's title says it.
    pub(super) fn desk_title(&self) -> String {
        self.desk_name.borrow().clone().unwrap_or_else(|| self.symbol_title())
    }

    /// Change the window's desks by `change`, which is handed the window as
    /// it is written down and says whether it changed anything. The tabs
    /// follow, and when another desk is left on screen, so does everything
    /// under them. What every way of changing them goes through, a command's
    /// included.
    pub fn change_desks(self: &Rc<Self>, change: &mut dyn FnMut(&mut Value) -> bool) -> bool {
        if self.forgotten.get() {
            return false;
        }
        self.save_workspace();
        let (mut changed, mut moved) = (false, false);
        windows::update(&self.store, self.window_id(), |entry| {
            let was = desks::on_screen(entry);
            changed = change(entry);
            moved = desks::on_screen(entry) != was;
        });
        if moved {
            self.adopt_desk();
        } else if changed {
            self.read_desk_name();
            self.sync_desk_bar();
            self.retitle();
        }
        changed
    }

    /// The name of the desk on screen, read again.
    pub(super) fn read_desk_name(&self) {
        let entry = windows::entry(&self.store, self.window_id());
        *self.desk_name.borrow_mut() = entry.as_ref().and_then(desks::name);
    }

    /// Put up the desk the window is now written down as showing, in place
    /// of the one that was.
    ///
    /// Nothing here may write the window down until the new desk's charts
    /// are up: what is in memory until then is the old desk's. The feeds and
    /// the account come before the charts, which ask both what to show.
    fn adopt_desk(self: &Rc<Self>) {
        let Some(entry) = windows::entry(&self.store, self.window_id()) else { return };
        *self.symbol.borrow_mut() = windows::symbol(&entry);
        *self.desk_name.borrow_mut() = desks::name(&entry);
        let charted = self.own_order();
        *self.feed_order.borrow_mut() = super::written_order(&entry);
        // `--provider` is the whole launch's, whatever a desk chose.
        if self.own_order() != charted && crate::feeds::for_this_launch().is_none() {
            let feeds = crate::feeds::ordered_as(&self.store, &self.own_order());
            self.regroup_feeds(feeds.into_iter().map(std::sync::Arc::from).collect());
        }
        *self.trades_with.borrow_mut() = entry["trades_with"].as_str().map(String::from);
        self.read_trading();
        let flag = |key: &str, default: bool| windows::flag(&self.store, Some(&entry), key, default);
        let panel = flag(super::trade::SHOW_TRADING_PANEL, false);
        let tools = flag(super::SHOW_DRAWING_TOOLS, false);
        self.trading_panel_shown.set(panel);

        if !self.restore_workspace() {
            // As a window with nothing to restore opens: one chart, on the
            // desk's symbol when it has one.
            let instrument = self.window_instrument();
            self.books.borrow_mut().clear();
            self.active.set(0);
            self.mount_single_chart(instrument);
            let book = self.capture_book(String::new());
            self.books.borrow_mut().push(book);
        }
        self.adopt_window_symbol();
        self.show_trading_panel(panel);
        self.show_drawing_tools(tools);
        self.sync_trading();
        self.rebuild_book_strip();
        self.sync_desk_bar();
        self.retitle();
        self.chart_changed_elsewhere();
        self.save_workspace();
        // To the chart, as opening a chartbook does: see `activate_book`.
        let this = self.clone();
        glib::idle_add_local_once(move || {
            this.focused_pane().view.area.grab_focus();
        });
    }

    /// Put desk `id` on screen. `false` when it is there already, or there
    /// is no such desk.
    pub fn show_desk(self: &Rc<Self>, id: Id) -> bool {
        self.change_desks(&mut |window| desks::switch(window, id))
    }

    /// Walk to the desk before or after this one, round the ends.
    pub fn step_desk(self: &Rc<Self>, delta: i32) {
        self.change_desks(&mut |window| match desks::beside(window, delta) {
            Some(id) => desks::switch(window, id),
            None => false,
        });
    }

    /// New desk: a copy of the one on screen, opened beside it. The same
    /// chartbooks, symbols, sidebars, feeds and account, and from then on
    /// its own: what New window is to a window.
    pub fn new_desk(self: &Rc<Self>) {
        self.change_desks(&mut |window| {
            let id = desks::add_copy(window);
            desks::switch(window, id)
        });
    }

    /// Give desk `id` a name, or with nothing in it, its symbol's again.
    pub fn rename_desk(self: &Rc<Self>, id: Id, name: &str) {
        self.change_desks(&mut |window| desks::rename(window, id, Some(name)));
    }

    /// Put desk `id` at `to` in the row.
    pub(super) fn move_desk(self: &Rc<Self>, id: Id, to: usize) {
        self.change_desks(&mut |window| desks::reorder(window, id, to));
    }

    /// Rename desk…, for the one on screen: the one field Rename window…
    /// asks in, and there with one desk too, which has no tab to type on.
    fn ask_desk_name(self: &Rc<Self>) {
        let current = self.desk_name.borrow().clone().unwrap_or_default();
        let this = Rc::downgrade(self);
        crate::ui::preferences::ask_own_title(&self.window, "Rename desk", &current, &self.symbol_title(), move |chosen| {
            if let Some(this) = this.upgrade() {
                let on_screen = this.desks().into_iter().find(|desk| desk.on_screen);
                this.rename_desk(on_screen.map_or(1, |desk| desk.id), &chosen);
            }
        });
    }

    /// Ask before closing the desk on screen, which takes its chartbooks
    /// with it. The only one does not go.
    fn ask_close_desk(self: &Rc<Self>) {
        let all = self.desks();
        let Some(desk) = all.iter().find(|desk| desk.on_screen).filter(|_| all.len() > 1) else { return };
        let books = match desk.chartbooks {
            1 => "chartbook".to_string(),
            n => format!("{n} chartbooks"),
        };
        let body = format!("{} and its {books} will be removed. This cannot be undone.", desk.title);
        let dialog = adw::AlertDialog::new(Some("Close desk"), Some(&body));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("close", "Close");
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let (this, id) = (Rc::downgrade(self), desk.id);
        dialog.connect_response(None, move |_, response| {
            if let Some(this) = this.upgrade().filter(|_| response == "close") {
                this.change_desks(&mut |window| desks::remove(window, id));
            }
        });
        dialog.present(Some(&self.window));
    }

    // -- the tabs ----------------------------------------------------------

    /// Bring the row of tabs, and the submenu's list, up to the desks there
    /// are. Hidden with one.
    ///
    /// With the same desks in the same order, the tabs stay the widgets they
    /// are: made anew at every switch, the row would lose where it was
    /// scrolled to, and the tab under a double-click with it.
    pub(super) fn sync_desk_bar(self: &Rc<Self>) {
        let all = self.desks();
        let bar = &self.desk_bar;
        let ids: Vec<Id> = all.iter().map(|desk| desk.id).collect();
        let same = bar.drawn.borrow().iter().map(|tab| tab.id).eq(ids.iter().copied());
        if !same {
            while let Some(child) = bar.tabs.first_child() {
                bar.tabs.remove(&child);
            }
            *bar.drawn.borrow_mut() = ids.iter().map(|id| self.build_desk_tab(*id)).collect();
        }
        for (tab, desk) in bar.drawn.borrow().iter().zip(&all) {
            tab.say(&desk.title);
            match desk.on_screen {
                true => tab.root.add_css_class("active"),
                false => tab.root.remove_css_class("active"),
            }
            tab.root.update_state(&[gtk::accessible::State::Selected(Some(desk.on_screen))]);
        }
        bar.root.set_visible(all.len() > 1);
        bar.reveal_active();
        self.fill_desk_list(&all);
    }

    /// The desk on screen goes by another name when its symbol moves. Asked
    /// after anything that may have moved it, so it costs a comparison when
    /// nothing did.
    pub(super) fn retitle_desk(&self) {
        let title = self.desk_title();
        let bar = &self.desk_bar;
        let renamed = {
            let drawn = bar.drawn.borrow();
            let Some(tab) = drawn.iter().find(|tab| tab.root.has_css_class("active")) else { return };
            let renamed = tab.name.text() != title.as_str();
            if renamed {
                tab.say(&title);
            }
            renamed
        };
        if renamed {
            bar.reveal_active();
            self.fill_desk_list(&self.desks());
        }
    }

    /// One tab: click to switch, double-click to rename, drag to put it
    /// elsewhere, right-click for its menu. The gestures of a chartbook's
    /// tab, for the reasons `build_book_tab` gives for each.
    fn build_desk_tab(self: &Rc<Self>, id: Id) -> DeskTab {
        let tab = gtk::Box::builder().accessible_role(gtk::AccessibleRole::Tab).focusable(true).focus_on_click(false).build();
        tab.add_css_class("desk-tab");
        let name = gtk::Label::new(None);
        name.add_css_class("desk-name");
        tab.append(&name);
        self.desk_bar.tabs.append(&tab);

        let click = gtk::GestureClick::new();
        let this = Rc::downgrade(self);
        click.connect_pressed(move |click, presses, _, _| {
            // A box is not a button, and does not look pressed by itself.
            if let Some(tab) = click.widget() {
                tab.set_state_flags(gtk::StateFlags::ACTIVE, false);
            }
            if let Some(this) = this.upgrade().filter(|_| presses >= 2) {
                this.type_desk_name(id);
            }
        });
        let dragging = Rc::new(Cell::new(false));
        let (this, held) = (Rc::downgrade(self), dragging.clone());
        click.connect_released(move |click, presses, _, _| {
            if let Some(tab) = click.widget() {
                tab.unset_state_flags(gtk::StateFlags::ACTIVE);
            }
            if let Some(this) = this.upgrade().filter(|_| presses < 2 && !held.get()) {
                this.show_desk(id);
            }
        });
        click.connect_cancel(|click, _| {
            if let Some(tab) = click.widget() {
                tab.unset_state_flags(gtk::StateFlags::ACTIVE);
            }
        });
        tab.add_controller(click);

        // Marked as a desk's, so a chartbook's tab dropped here, which
        // travels as a bare number, is not taken for one.
        let source = gtk::DragSource::new();
        source.set_actions(gtk::gdk::DragAction::MOVE);
        source.connect_prepare(move |_, _, _| Some(gtk::gdk::ContentProvider::for_value(&format!("desk:{id}").to_value())));
        let started = dragging.clone();
        source.connect_drag_begin(move |source, _| {
            started.set(true);
            if let Some(tab) = source.widget() {
                source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&tab)).current_image()), 0, 0);
                tab.add_css_class("dragging");
            }
        });
        source.connect_drag_end(move |source, _, _| {
            dragging.set(false);
            if let Some(tab) = source.widget() {
                tab.remove_css_class("dragging");
            }
        });
        tab.add_controller(source);
        // Where the tab dragged and the one under it stand now.
        let this = Rc::downgrade(self);
        let places = move |value: &glib::Value| -> Option<(Id, usize, usize)> {
            let from: Id = value.get::<String>().ok()?.strip_prefix("desk:")?.parse().ok()?;
            let this = this.upgrade()?;
            let drawn = this.desk_bar.drawn.borrow();
            let at = |id: Id| drawn.iter().position(|tab| tab.id == id);
            Some((from, at(from)?, at(id)?))
        };
        let (this, dropped) = (Rc::downgrade(self), places.clone());
        tab.add_controller(drop_line::target(
            &tab,
            move |value| places(value).and_then(|(_, from, to)| drop_line::edge(from, to)),
            move |value| match (this.upgrade(), dropped(value)) {
                (Some(this), Some((desk, from, to))) if from != to => {
                    this.move_desk(desk, to);
                    true
                }
                _ => false,
            },
        ));

        let menu = gtk::GestureClick::new();
        menu.set_button(gtk::gdk::BUTTON_SECONDARY);
        let this = Rc::downgrade(self);
        menu.connect_pressed(move |_, _, x, y| {
            if let Some(this) = this.upgrade() {
                this.open_desk_menu(id, x, y);
            }
        });
        tab.add_controller(menu);

        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |keys, key, _, state| {
            use gtk::gdk::Key;
            let (Some(this), Some(tab)) = (this.upgrade(), keys.widget()) else { return glib::Propagation::Proceed };
            let held = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
            // A name being typed on the tab has every key.
            if tab.has_css_class("renaming") || (state.intersects(held) && key != Key::F10) {
                return glib::Propagation::Proceed;
            }
            match key {
                Key::Return | Key::KP_Enter | Key::space => drop(this.show_desk(id)),
                Key::Left => drop(tab.prev_sibling().map(|tab| tab.grab_focus())),
                Key::Right => drop(tab.next_sibling().map(|tab| tab.grab_focus())),
                Key::F2 => this.type_desk_name(id),
                Key::Menu => this.open_desk_menu(id, 0.0, tab.height() as f64),
                Key::F10 if state.contains(gtk::gdk::ModifierType::SHIFT_MASK) => this.open_desk_menu(id, 0.0, tab.height() as f64),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        tab.add_controller(keys);
        DeskTab { id, root: tab, name }
    }

    /// The tab's own menu, which acts on the desk on screen: so that desk is
    /// put there first, as a chartbook's tab does it.
    fn open_desk_menu(self: &Rc<Self>, id: Id, x: f64, y: f64) {
        self.show_desk(id);
        let Some(tab) = self.desk_bar.tab(id) else { return };
        let model = gio::Menu::new();
        let desk = gio::Menu::new();
        shortcuts::append(&desk, "Rename", "win.type-desk-name");
        shortcuts::append(&desk, "Duplicate", "win.new-desk");
        model.append_section(None, &desk);
        let close = gio::Menu::new();
        shortcuts::append(&close, "Close", "win.close-desk");
        model.append_section(None, &close);
        super::popup_menu(&model, &tab.root, x, y);
    }

    /// Swap a tab's name for a box to type a new one in, as a chartbook's
    /// tab does. Return or clicking away takes what was typed, Escape puts
    /// the name back, and nothing in it goes back to the symbol.
    fn type_desk_name(self: &Rc<Self>, id: Id) {
        let Some(tab) = self.desk_bar.tab(id).filter(|tab| !tab.root.has_css_class("renaming")) else { return };
        let was = tab.name.text().to_string();
        let field = gtk::Text::new();
        field.add_css_class("desk-rename");
        field.set_text(&was);
        let wide = (was.chars().count() as i32 + 1).clamp(6, 24);
        field.set_width_chars(wide);
        field.set_max_width_chars(wide);
        tab.root.add_css_class("renaming");
        tab.name.set_visible(false);
        tab.root.append(&field);

        // Whichever comes first, and only that one: putting the name back
        // takes the keyboard from the field, which is another way out of it.
        let done = Rc::new(Cell::new(false));
        let this = Rc::downgrade(self);
        let finish = Rc::new(move |field: &gtk::Text, take: bool, back: bool| {
            if done.replace(true) {
                return;
            }
            let typed = field.text().to_string();
            tab.root.remove(field);
            tab.root.remove_css_class("renaming");
            tab.name.set_visible(true);
            let Some(this) = this.upgrade() else { return };
            // The name it already goes by is not one given to it.
            if take && typed != was {
                this.rename_desk(id, &typed);
            }
            if back {
                this.focused_pane().view.area.grab_focus();
            }
        });
        let entered = finish.clone();
        field.connect_activate(move |field| entered(field, true, true));
        let focus = gtk::EventControllerFocus::new();
        let left = finish.clone();
        focus.connect_leave(move |focus| {
            // Once the keyboard has settled where it is going: a field taken
            // out of the window while GTK is still telling it that it lost
            // the keyboard has GTK looking for the next one for ever.
            if let Some(field) = focus.widget().and_downcast::<gtk::Text>() {
                let left = left.clone();
                glib::idle_add_local_once(move || left(&field, true, false));
            }
        });
        field.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |keys, key, _, _| {
            match keys.widget().and_downcast::<gtk::Text>().filter(|_| key == gtk::gdk::Key::Escape) {
                Some(field) => {
                    finish(&field, false, true);
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        field.add_controller(keys);
        // Last: a controller that did not see the keyboard arrive never says
        // that it left.
        field.grab_focus();
        field.select_region(0, -1);
    }

    // -- the menu ----------------------------------------------------------

    /// The Desks submenu, laid out as the Windows one is: what to do with
    /// them, then each by its name, the one on screen checked.
    pub(super) fn desks_menu(&self) -> gio::Menu {
        let menu = gio::Menu::new();
        let acts = gio::Menu::new();
        shortcuts::append(&acts, "New desk", "win.new-desk");
        shortcuts::append(&acts, "Rename desk…", "win.rename-desk");
        shortcuts::append(&acts, "Close desk", "win.close-desk");
        menu.append_section(None, &acts);
        menu.append_section(None, &self.desk_list);
        menu
    }

    /// The actions behind the submenu and the tabs' own menu.
    pub(super) fn wire_desk_actions(self: &Rc<Self>) {
        let acts: [(&str, fn(&Rc<Window>)); 4] = [
            ("new-desk", Window::new_desk),
            ("rename-desk", Window::ask_desk_name),
            ("type-desk-name", |this| {
                if let Some(desk) = this.desks().iter().find(|desk| desk.on_screen) {
                    this.type_desk_name(desk.id);
                }
            }),
            ("close-desk", Window::ask_close_desk),
        ];
        for (name, act) in acts {
            let action = gio::SimpleAction::new(name, None);
            let this = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(this) = this.upgrade() {
                    act(&this);
                }
            });
            self.window.add_action(&action);
        }
        // Its state is the desk on screen, which checks its row; set as the
        // rows are drawn.
        let show = gio::SimpleAction::new_stateful("show-desk", Some(glib::VariantTy::STRING), &"1".to_variant());
        let this = Rc::downgrade(self);
        show.connect_activate(move |_, value| {
            let id = value.and_then(|value| value.get::<String>()).and_then(|id| id.parse::<Id>().ok());
            if let (Some(this), Some(id)) = (this.upgrade(), id) {
                this.show_desk(id);
            }
        });
        self.window.add_action(&show);
    }

    /// The submenu's list of `all`, and what its rows are checked by.
    fn fill_desk_list(&self, all: &[Desk]) {
        self.desk_list.remove_all();
        for desk in all {
            // A menu reads an underscore as the key to press for the row.
            let item = gio::MenuItem::new(Some(&desk.title.replace('_', "__")), None);
            item.set_action_and_target_value(Some("win.show-desk"), Some(&desk.id.to_string().to_variant()));
            self.desk_list.append_item(&item);
        }
        let action = |name: &str| self.window.lookup_action(name).and_downcast::<gio::SimpleAction>();
        if let (Some(show), Some(desk)) = (action("show-desk"), all.iter().find(|desk| desk.on_screen)) {
            show.set_state(&desk.id.to_string().to_variant());
        }
        if let Some(close) = action("close-desk") {
            close.set_enabled(all.len() > 1);
        }
    }

    // -- templates ---------------------------------------------------------

    /// Bring every desk not on screen, in every window, after the chart
    /// templates as they are now.
    pub(super) fn follow_templates_parked(&self) {
        let templates = crate::templates::all(&self.store);
        self.change_parked_books(|_, books| {
            let was = books.clone();
            crate::cli::charts::follow_chart_templates(books, &templates);
            *books != was
        });
    }

    /// Do `change` to the chartbooks of every desk not on screen, in every
    /// window, each given with its desk.
    pub(super) fn change_parked_books(&self, mut change: impl FnMut(Option<&crate::links::Shown>, &mut Vec<Value>) -> bool) {
        desks::change_parked(&self.store, |desk| {
            let symbol = windows::symbol(desk);
            match desk["workspace"].get_mut("books").and_then(Value::as_array_mut) {
                Some(books) => change(symbol.as_ref(), books),
                None => false,
            }
        });
    }

    /// How many chartbooks of the window's other desks are on `template`.
    pub(super) fn parked_on_book_template(&self, template: u32) -> usize {
        let entry = windows::entry(&self.store, self.window_id()).unwrap_or(json!({}));
        desks::parked(&entry)
            .filter_map(|desk| desk["workspace"]["books"].as_array())
            .flatten()
            .filter(|book| crate::book_templates::linked(book) == Some(template))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::store::Store;
    use crate::ui::window::trade::tests::FROZEN_AT;
    use crate::ui::Shared;

    fn open(store: &Rc<Store>) -> (adw::Application, Rc<Window>) {
        let _ = adw::init();
        let app = adw::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
        let window = reopen(&app, store);
        (app, window)
    }

    fn reopen(app: &adw::Application, store: &Rc<Store>) -> Rc<Window> {
        Window::build_with(app, &Shared::new(store.clone()), vec![Arc::new(omacharts_engine::providers::Synthetic::frozen(FROZEN_AT))])
    }

    fn command(window: &Rc<Window>, words: &str) -> crate::cli::Outcome {
        let args: Vec<String> = std::iter::once("omacharts").chain(words.split(' ')).map(String::from).collect();
        let live: &dyn crate::cli::Live = window;
        crate::cli::run(&args, &window.store, Some(live), &crate::cli::Here)
    }

    fn show(window: &Rc<Window>, symbol: &str) {
        window.show(window.index.find(symbol, None).expect(symbol));
    }

    /// The tabs in the row, the one on screen in brackets.
    fn tabs(window: &Window) -> Vec<String> {
        // Its own flag: the window is not up, so nothing in it is visible.
        if !window.desk_bar.root.get_visible() {
            return Vec::new();
        }
        let drawn = window.desk_bar.drawn.borrow();
        drawn.iter().map(|tab| if tab.root.has_css_class("active") { format!("[{}]", tab.name.text()) } else { tab.name.text().to_string() }).collect()
    }

    fn listed(window: &Window) -> Vec<String> {
        (0..window.desk_list.n_items())
            .map(|at| window.desk_list.item_attribute_value(at, "label", None).and_then(|label| label.get::<String>()).expect("a label"))
            .collect()
    }

    fn charts(window: &Window) -> usize {
        window.layout.borrow().leaves().len()
    }

    /// Every desk has its own chartbooks, symbol, sidebars and account, comes
    /// back as it was left, and the row is there from the second.
    #[test]
    fn each_desk_is_a_window_of_its_own() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let (app, window) = open(&store);
            show(&window, "ES");
            assert!(tabs(&window).is_empty(), "nothing to choose between");
            assert_eq!(listed(&window), ["ES"]);

            window.new_desk();
            assert_eq!(tabs(&window), ["ES", "[ES]"], "a copy, beside it");
            assert!(window.show_from_rail(window.index.find("NQ", None).expect("NQ")));
            assert_eq!(tabs(&window), ["ES", "[NQ]"], "named after its symbol as it moves");
            assert_eq!((window.title(), listed(&window)), ("NQ".into(), vec!["ES".to_string(), "NQ".into()]));
            window.split_focused(true);
            window.show_drawing_tools(true);
            let rail = window.shows_sidebar();
            window.set_rail_shown(!rail);
            window.trades_with.replace(Some("demo/2".into()));

            window.step_desk(1);
            assert_eq!(tabs(&window), ["[ES]", "NQ"], "round the end");
            assert_eq!((window.title(), charts(&window), window.shows_sidebar()), ("ES".into(), 1, rail));
            assert_eq!(window.trades_with(), None);
            let tools = || window.drawing_bar.borrow().as_ref().is_some_and(|bar| bar.is_shown());
            assert!(!tools());

            window.step_desk(-1);
            assert_eq!((window.title(), charts(&window), window.shows_sidebar()), ("NQ".into(), 2, !rail));
            assert_eq!(window.trades_with().as_deref(), Some("demo/2"));
            assert!(tools());

            window.rename_desk(2, "Tech");
            assert_eq!((window.title(), tabs(&window)), ("Tech".into(), vec!["ES".to_string(), "[Tech]".into()]));
            window.move_desk(2, 0);
            assert_eq!(tabs(&window), ["[Tech]", "ES"]);

            // The next launch.
            window.save_workspace();
            let again = reopen(&app, &store);
            assert_eq!((tabs(&again), charts(&again), again.title()), (vec!["[Tech]".to_string(), "ES".into()], 2, "Tech".into()));
            // A window's own title is still the window's, whatever desk is up.
            again.rename(Some("Mine"));
            again.show_desk(1);
            assert_eq!((again.title(), tabs(&again)), ("Mine".into(), vec!["Tech".to_string(), "[ES]".into()]));
        });
    }

    /// A switch moves the mark along the tabs that are there: made anew,
    /// the row would jump back to its start, and take the tab out from
    /// under a double-click.
    #[test]
    fn a_switch_keeps_the_tabs_and_a_typed_name_is_taken_once() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let (_app, window) = open(&store);
            show(&window, "ES");
            window.new_desk();
            let first = window.desk_bar.tab(1).expect("a tab").root;
            window.show_desk(1);
            assert_eq!(window.desk_bar.tab(1).expect("a tab").root, first);

            let field = || first.last_child().and_downcast::<gtk::Text>();
            window.type_desk_name(1);
            field().expect("a field").set_text("A name longer than its tab");
            field().expect("a field").emit_activate();
            assert!(field().is_none() && !first.has_css_class("renaming"));
            assert_eq!(first.tooltip_text().as_deref(), Some("A name longer than its tab"), "cut on the tab");
            // Going back to the chart takes what was typed too.
            window.type_desk_name(1);
            field().expect("a field").set_text("Index");
            window.focused_pane().view.area.grab_focus();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while field().is_some() && std::time::Instant::now() < until {
                glib::MainContext::default().iteration(false);
            }
            assert!(field().is_none(), "the keyboard left it");
            assert_eq!(window.desks()[0].title, "Index");
            // The name it already has, left as it was, is not one given to it.
            window.show_desk(2);
            window.type_desk_name(2);
            window.desk_bar.tab(2).unwrap().root.last_child().and_downcast::<gtk::Text>().expect("a field").emit_activate();
            assert!(!window.desks()[1].custom);
        });
    }

    /// A template is every desk's: what changes in one reaches the books on
    /// it in the desks not on screen.
    #[test]
    fn a_chartbook_template_reaches_the_desks_not_on_screen() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let (_app, window) = open(&store);
            show(&window, "ES");
            window.save_as_new_book_template("Pair");
            let template = window.active_book_template().expect("on it").id;
            window.new_desk();
            show(&window, "NQ");
            assert_eq!(window.books_on_book_template(template), 2);
            window.split_focused(true);
            window.save_workspace();
            window.show_desk(1);
            assert_eq!((charts(&window), window.title()), (2, "ES".into()), "split there too, on its own symbol");
        });
    }

    /// Apply to all charts now is every chartbook's, in every desk.
    #[test]
    fn the_chart_defaults_reach_the_desks_not_on_screen() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let (_app, window) = open(&store);
            show(&window, "ES");
            window.new_desk();
            let mut defaults = crate::chart_defaults::ChartDefaults::load(&store);
            let grid = !window.focused_pane().show_grid.get();
            defaults.show_grid = grid;
            window.apply_chart_defaults_now(&defaults);
            window.show_desk(1);
            assert_eq!((window.focused_pane().show_grid.get(), window.title()), (grid, "ES".into()));
        });
    }

    /// The command does what the tabs do, in the window that is open, and
    /// the same to what is written down when none is.
    #[test]
    fn the_command_and_the_window_agree() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let (_app, window) = open(&store);
            show(&window, "ES");
            assert_eq!(command(&window, "desks close 1").code, crate::cli::EXIT_REFUSED, "there is always one");
            let made = command(&window, "desks new Metals");
            assert_eq!((made.code, made.out.as_str()), (0, "opened desk 2 \"Metals\", a copy of \"ES\"\n"));
            show(&window, "GC");
            assert_eq!(tabs(&window), ["ES", "[Metals]"]);
            assert_eq!(command(&window, "desks move metals 1").out, "desk 2 is tab 1 of 2\n");
            assert_eq!(command(&window, "desks show ES").code, 0);
            assert_eq!((tabs(&window), window.title()), (vec!["Metals".to_string(), "[ES]".into()], "ES".into()));
            assert_eq!(command(&window, "chart set --symbol NQ").code, 0);
            assert_eq!(tabs(&window), ["Metals", "[NQ]"], "a command changes the desk on screen");
            assert_eq!(command(&window, "desks rename Metals").out, "desk 2 is called \"GC\", after its symbol\n");
            assert_eq!(command(&window, "desks").out, "    2  GC  GC       1 chartbook\n*   1  NQ  NQ       1 chartbook\n");
            assert_eq!(command(&window, "desks show SI").code, crate::cli::EXIT_NOT_FOUND);

            // With nothing open, the same store says and does the same.
            let offline = |words: &str| {
                let args: Vec<String> = std::iter::once("omacharts").chain(words.split(' ')).map(String::from).collect();
                crate::cli::run(&args, &store, None, &crate::cli::Here)
            };
            assert_eq!(offline("desks").out, command(&window, "desks").out);
            assert_eq!(offline("desks show 2").code, 0);
            window.forgotten.set(true);
            assert_eq!(windows::title(&windows::entry(&store, window.window_id()).unwrap()), "GC");
            assert_eq!(offline("desks close 2").code, 0);
            assert_eq!(offline("desks list --json").out.matches("\"id\"").count(), 1);
        });
    }
}
