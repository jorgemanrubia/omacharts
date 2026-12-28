//! Trading through another computer, as the windows know it: Alt held while
//! the app starts asks for one, and every window says which one it is, and
//! whether it is there, for as long as the app is open. The connection
//! itself is [`tunnel`]'s.

use std::time::{Duration, Instant};

use tunnel::{Ssh, Standing, Tunnel};

use super::*;

/// How long after a window has the keyboard Alt may still come down, and how
/// long to wait for one that is never given it, as when it opens on another
/// workspace.
const ALT_COMES: Duration = Duration::from_millis(250);
const NO_KEYBOARD: Duration = Duration::from_millis(1000);
const LOOK: Duration = Duration::from_millis(25);

/// The computer trading goes through, and what was last said of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Elsewhere {
    pub host: String,
    /// Why it cannot be reached. Kept while it is tried again, so that the
    /// mark does not flicker between the two.
    pub lost: Option<String>,
    pub up: bool,
}

impl Elsewhere {
    fn new(host: &str) -> Elsewhere {
        Elsewhere { host: host.to_string(), lost: None, up: false }
    }

    /// Take on how the connection stands. What to put in the log, if it is
    /// news.
    fn hear(&mut self, standing: Standing) -> Option<omacharts_engine::log::Entry> {
        use crate::log_words;
        match standing {
            Standing::Up if !self.up => {
                (self.up, self.lost) = (true, None);
                Some(log_words::note("Trading", format!("Trading through {}", self.host)))
            }
            Standing::Down(why) => {
                let news = self.up || self.lost.is_none();
                (self.up, self.lost) = (false, Some(why.clone()));
                // The mark says it for as long as it lasts, so this passes.
                news.then(|| {
                    omacharts_engine::log::Entry::warning("Trading", format!("{} is not connected, so no orders are sent to it", self.host))
                        .detail(why)
                })
            }
            _ => None,
        }
    }

    fn words(&self) -> String {
        match (&self.lost, self.up) {
            (Some(_), _) => format!("{} · not connected", self.host),
            (None, true) => format!("Trading through {}", self.host),
            (None, false) => format!("{} · connecting", self.host),
        }
    }
}

/// Whether to ask, from what is seen while the first window comes up.
#[derive(Default)]
struct Alt {
    /// Since a window has had the keyboard.
    had: Option<Duration>,
    held: u32,
}

impl Alt {
    /// Looked at `at` this long after the first frame. `None` to look again.
    fn seen(&mut self, at: Duration, keyboard: bool, held: bool) -> Option<bool> {
        if keyboard && self.had.is_none() {
            self.had = Some(at);
        }
        // Twice running: a chord that started the app may let go of Alt last.
        self.held = if keyboard && held { self.held + 1 } else { 0 };
        match self.had {
            _ if self.held >= 2 => Some(true),
            Some(had) => (at >= had + ALT_COMES && self.held == 0).then_some(false),
            None => (at >= NO_KEYBOARD).then_some(false),
        }
    }
}

impl Shared {
    /// Know where trading goes, then call `then`: at once when the app was
    /// started with it, else once Alt is seen not to be held, or the dialog
    /// it brings is answered. Nothing connects to a broker before.
    pub(super) fn settle_trading_host(self: &Rc<Self>, then: impl FnOnce() + 'static) {
        if tunnel::is_settled() {
            return then();
        }
        let (started, mut alt) = (Instant::now(), Alt::default());
        let (shared, mut then) = (Rc::downgrade(self), Some(then));
        glib::timeout_add_local(LOOK, move || {
            let Some(this) = shared.upgrade() else { return glib::ControlFlow::Break };
            let window = this.windows().into_iter().find(|window| window.window.is_active());
            let Some(ask) = alt.seen(started.elapsed(), window.is_some(), alt_alone()) else { return glib::ControlFlow::Continue };
            let Some(then) = then.take() else { return glib::ControlFlow::Break };
            match window.filter(|_| ask) {
                Some(window) => this.ask_trading_host(&window, |host| Tunnel::new(host, Ssh::default()), then),
                None => {
                    tunnel::settle();
                    then();
                }
            }
            glib::ControlFlow::Break
        });
    }

    /// Ask for the computer to trade through. It has to be reached before the
    /// dialog closes on it. Trading is from here only when that is chosen:
    /// Escape, or closing the window, ends the app with nothing connected.
    fn ask_trading_host(
        self: &Rc<Self>,
        window: &Rc<Window>,
        make: impl Fn(&str) -> Tunnel + 'static,
        then: impl FnOnce() + 'static,
    ) {
        let host = adw::EntryRow::builder().title("Computer").build();
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.append(&host);

        let title = gtk::Label::new(Some("Trade through another computer"));
        title.add_css_class("title-2");
        title.set_wrap(true);
        let why = gtk::Label::new(None);
        why.add_css_class("error");
        why.set_wrap(true);
        why.set_visible(false);
        why.set_max_width_chars(40);
        why.set_xalign(0.0);

        let here = gtk::Button::with_label("Trade from here");
        let connect = gtk::Button::with_label("Connect");
        connect.add_css_class("suggested-action");
        connect.set_sensitive(false);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        buttons.set_homogeneous(true);
        buttons.append(&here);
        buttons.append(&connect);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        for (set, by) in [
            (gtk::Box::set_margin_top as fn(&gtk::Box, i32), 24),
            (gtk::Box::set_margin_bottom, 24),
            (gtk::Box::set_margin_start, 24),
            (gtk::Box::set_margin_end, 24),
        ] {
            set(&content, by);
        }
        content.append(&title);
        content.append(&list);
        content.append(&why);
        content.append(&buttons);
        let dialog = adw::Dialog::builder().title("Trade through another computer").content_width(400).child(&content).build();
        dialog.set_default_widget(Some(&connect));
        dialog.set_can_close(false);
        dialog.connect_close_attempt({
            let shared = Rc::downgrade(self);
            move |_| {
                // After the close it is part of.
                let shared = shared.clone();
                glib::idle_add_local_once(move || {
                    if let Some(shared) = shared.upgrade() {
                        shared.quit();
                    }
                });
            }
        });

        host.connect_changed({
            let (connect, why) = (connect.clone(), why.clone());
            move |host| {
                why.set_visible(false);
                connect.set_sensitive(tunnel::checked(&host.text()).is_ok());
            }
        });
        host.connect_entry_activated({
            let connect = connect.clone();
            move |_| {
                if connect.is_sensitive() {
                    connect.emit_clicked();
                }
            }
        });
        here.connect_clicked({
            let dialog = dialog.downgrade();
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.force_close();
                }
            }
        });

        let reached: Rc<RefCell<Option<Tunnel>>> = Rc::default();
        connect.connect_clicked({
            let (dialog, reached, host) = (dialog.downgrade(), reached.clone(), host.clone());
            move |connect| {
                let Ok(name) = tunnel::checked(&host.text()).map(str::to_string) else { return };
                let made = make(&name);
                let (tell, told) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let answer = made.reach();
                    let _ = tell.send_blocking((made, answer));
                });
                why.set_visible(false);
                connect.set_sensitive(false);
                connect.set_label("Connecting");
                host.set_sensitive(false);
                let (connect, why, host) = (connect.clone(), why.clone(), host.clone());
                let (dialog, reached) = (dialog.clone(), reached.clone());
                glib::spawn_future_local(async move {
                    let Ok((made, answer)) = told.recv().await else { return };
                    // Closed meanwhile: trading is from here, and the
                    // connection ends with `made`.
                    let Some(dialog) = dialog.upgrade().filter(|dialog| dialog.is_mapped()) else { return };
                    match answer {
                        Ok(()) => {
                            *reached.borrow_mut() = Some(made);
                            dialog.force_close();
                        }
                        Err(said) => {
                            why.set_label(&said);
                            why.set_visible(true);
                            connect.set_label("Connect");
                            connect.set_sensitive(true);
                            host.set_sensitive(true);
                            host.grab_focus();
                        }
                    }
                });
            }
        });

        let (shared, then) = (Rc::downgrade(self), Cell::new(Some(then)));
        dialog.connect_closed(move |_| {
            let (Some(this), Some(then)) = (shared.upgrade(), then.take()) else { return };
            if this.quitting() {
                return;
            }
            if let Some(tunnel) = reached.borrow_mut().take()
                && let Err(error) = tunnel::adopt(tunnel)
            {
                crate::log_words::say(crate::log_words::note("Trading", error));
            }
            this.watch_trading_host();
            tunnel::settle();
            then();
        });
        dialog.present(Some(&window.window));
        host.grab_focus();
    }

    /// Show the computer trading goes through, if there is one, and follow
    /// how it stands.
    pub(super) fn watch_trading_host(self: &Rc<Self>) {
        let Some(tunnel) = tunnel::through().filter(|_| self.elsewhere.borrow().is_none()) else { return };
        *self.elsewhere.borrow_mut() = Some(Elsewhere::new(tunnel.host()));
        self.each_window(|window| window.rebuild_book_strip());
        let (said, heard) = async_channel::unbounded::<()>();
        let _ = said.try_send(());
        tunnel.on_change(move || {
            let _ = said.try_send(());
        });
        let shared = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while heard.recv().await.is_ok() {
                let Some(shared) = shared.upgrade() else { return };
                shared.trading_host_stands(tunnel.standing());
            }
        });
        tunnel.keep();
    }

    fn trading_host_stands(&self, standing: Standing) {
        let before = self.elsewhere.borrow().clone();
        let news = self.elsewhere.borrow_mut().as_mut().and_then(|elsewhere| elsewhere.hear(standing));
        if let Some(entry) = news {
            crate::log_words::say(entry);
        }
        // A tab may be being renamed there.
        if *self.elsewhere.borrow() != before {
            self.each_window(|window| window.rebuild_book_strip());
        }
    }

    pub(super) fn trades_elsewhere(&self) -> bool {
        self.elsewhere.borrow().is_some()
    }
}

impl Window {
    /// The mark at the right end of the row under the charts.
    pub(super) fn trading_host_mark(&self) -> Option<gtk::Widget> {
        let elsewhere = self.shared.elsewhere.borrow();
        let elsewhere = elsewhere.as_ref()?;
        let mark = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        mark.add_css_class("trading-host");
        mark.set_hexpand(true);
        mark.set_halign(gtk::Align::End);
        mark.append(&gtk::Image::from_icon_name(match elsewhere.lost {
            Some(_) => "network-offline-symbolic",
            None => "network-server-symbolic",
        }));
        let words = gtk::Label::new(Some(&elsewhere.words()));
        words.set_ellipsize(gtk::pango::EllipsizeMode::End);
        mark.append(&words);
        if let Some(why) = &elsewhere.lost {
            mark.add_css_class("lost");
            mark.set_tooltip_text(Some(why));
        }
        Some(mark.upcast())
    }
}

/// Is Alt down, and nothing else that would make it part of a chord?
fn alt_alone() -> bool {
    use gtk::gdk::ModifierType as Held;
    let keyboard = gtk::gdk::Display::default().and_then(|display| display.default_seat()).and_then(|seat| seat.keyboard());
    let held = keyboard.map_or(Held::empty(), |keyboard| keyboard.modifier_state());
    held.contains(Held::ALT_MASK) && !held.intersects(Held::SUPER_MASK | Held::CONTROL_MASK | Held::SHIFT_MASK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(steps: &[(u64, bool, bool)]) -> Option<bool> {
        let mut alt = Alt::default();
        steps.iter().find_map(|(at, keyboard, held)| alt.seen(Duration::from_millis(*at), *keyboard, *held))
    }

    #[test]
    fn alt_held_as_the_window_takes_the_keyboard_asks_and_nothing_else_does() {
        assert_eq!(look(&[(0, false, false), (25, true, true), (50, true, true)]), Some(true));
        assert_eq!(look(&[(0, true, false), (200, true, true), (225, true, true)]), Some(true), "a little late");
        assert_eq!(look(&[(0, true, false), (225, true, false), (250, true, false)]), Some(false));
        assert_eq!(look(&[(0, true, true), (25, true, false), (250, true, false)]), Some(false), "the end of a chord");
        assert_eq!(look(&[(0, false, true), (975, false, true)]), None, "not this window's to know");
        assert_eq!(look(&[(0, false, false), (1000, false, false)]), Some(false), "never given the keyboard");
    }

    /// The row under the charts is there to say it even with one chartbook,
    /// and beside the tabs with more.
    #[test]
    fn every_window_says_which_computer_and_whether_it_is_there() {
        crate::ui::on_gtk(|| {
            let window = crate::ui::window::trade::tests::window(&Rc::new(crate::store::Store::memory().unwrap()));
            assert!(window.trading_host_mark().is_none() && !window.book_strip.property::<bool>("visible"));
            *window.shared.elsewhere.borrow_mut() = Some(Elsewhere::new("desk"));
            let says = |words: &str, lost: bool| {
                let mark = window.book_strip.last_child().filter(|mark| mark.has_css_class("trading-host")).expect("a mark");
                let label = mark.last_child().and_downcast::<gtk::Label>().unwrap();
                assert_eq!((label.text().as_str(), mark.has_css_class("lost")), (words, lost));
                assert!(window.book_strip.property::<bool>("visible"));
            };
            window.shared.trading_host_stands(Standing::Up);
            says("Trading through desk", false);
            window.shared.trading_host_stands(Standing::Down("the connection to desk was lost".into()));
            says("desk · not connected", true);
            window.shared.trading_host_stands(Standing::Connecting);
            says("desk · not connected", true);
            let args = ["omacharts", "chartbook", "create", "Two"].map(String::from);
            assert_eq!(crate::cli::run(&args, &window.store, Some(&window), &crate::cli::Here).code, 0);
            window.shared.trading_host_stands(Standing::Up);
            says("Trading through desk", false);
            assert!(window.book_strip.first_child().is_some_and(|tab| tab.has_css_class("chartbook-tab")));
        });
    }

    #[test]
    fn a_lost_computer_is_said_once_and_stays_lost_until_it_is_back() {
        let mut desk = Elsewhere::new("desk");
        assert_eq!(desk.words(), "desk · connecting");
        assert!(desk.hear(Standing::Up).is_some());
        assert_eq!(desk.words(), "Trading through desk");
        assert!(desk.hear(Standing::Down("gone".into())).is_some());
        for again in [Standing::Connecting, Standing::Down("still gone".into())] {
            assert!(desk.hear(again).is_none(), "already said");
            assert_eq!(desk.words(), "desk · not connected");
        }
        assert!(desk.hear(Standing::Up).is_some());
        assert_eq!(desk.lost, None);
    }
}
