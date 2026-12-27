//! What the keys do, in one table.
//!
//! A shortcut that only exists inside a key handler is a shortcut
//! nobody finds. The menus and the tooltips should say so themselves,
//! and they should say it in the desktop's own words — "Ctrl+K" here,
//! something else on a machine set up differently — which is what
//! `gtk::accelerator_get_label` is for.
//!
//! So the table is the one place a binding is written down, and the
//! constants under it are the one place for the keys no action owns.
//! The application registers what it can from the table, the menu
//! items carry a key as the `accel` attribute GTK draws on the right
//! of a row, the tooltips append it in brackets, and the shortcuts
//! window reads it rather than repeating it.

use adw::prelude::*;
use gtk::gio;

/// One key, and what it does.
pub struct Binding {
    /// The action it activates, group and all: "win.find".
    pub action: &'static str,
    /// In GTK's accelerator syntax, most important first — the first
    /// is what menus and tooltips show.
    pub accels: &'static [&'static str],
    /// Whether the application may handle it.
    ///
    /// Registering an accelerator puts it above the focused widget,
    /// which is right for Ctrl+K and wrong for Ctrl+V: the window
    /// would split while somebody was pasting a symbol into a box. The
    /// ones marked false are handled by a controller that checks what
    /// has the keyboard first, and appear here only so that they are
    /// still written down where people look.
    pub global: bool,
}

const fn global(action: &'static str, accels: &'static [&'static str]) -> Binding {
    Binding { action, accels, global: true }
}

const fn careful(action: &'static str, accels: &'static [&'static str]) -> Binding {
    Binding { action, accels, global: false }
}

pub const BINDINGS: &[Binding] = &[
    // Nothing here can be typed into a box, so the application can own
    // them outright.
    // Ctrl+F was a second key for this until trading took it for going
    // flat: Ctrl+K and / are the ways to a symbol.
    global("win.find", &["<Ctrl>k"]),
    // With Shift since trading took Ctrl+B to buy, the way the drawing
    // tools beside it took Ctrl+Shift+D.
    global("win.watchlist", &["<Ctrl><Shift>b"]),
    global("win.preferences", &["<Ctrl>comma"]),
    // M for messages, shown and hidden: Ctrl+M on its own maximizes a
    // chart, and Ctrl+L is linking.
    global("win.log", &["<Ctrl><Shift>m"]),
    global("chart.indicators", &["<Ctrl>i"]),
    // A letter, because Shift and punctuation together is a trap. GTK
    // matches the keyval the key produces *after* modifiers, and shifting
    // the comma key does not produce a comma: it gives "<" on a US layout
    // and ";" on a Spanish one, so `<Ctrl><Shift>comma` matched on neither
    // and chart settings had no key at all. Naming the shifted keyval
    // instead only moves which layouts it is broken on. Punctuation can be
    // bound here, but only bare, the way `question` below is.
    global("chart.settings", &["<Ctrl><Shift>s"]),
    // Shift as well, because Ctrl+G on its own is "find the next one" to
    // everything with a box you can type in, and this window has one.
    global("chart.grid", &["<Ctrl><Shift>g"]),
    // H for hide, all at once, for a look at the bars: bare, the drawings,
    // the chart's own and the shared, what gets in the way most often.
    global("chart.show-drawings", &["<Ctrl>h"]),
    // With Shift, the indicators. Ctrl+Shift+I would sit beside Ctrl+I, but
    // the indicator list adds one with it.
    global("chart.show-indicators", &["<Ctrl><Shift>h"]),
    // With every modifier, the bars: they are the chart itself, so hiding
    // them should not be a key anybody presses by accident.
    global("chart.bars", &["<Ctrl><Alt><Shift>h"]),
    // O, not P: Ctrl+P is kept for a command palette. A screenshot of the
    // chartbook is the same key with Alt, since trading took Ctrl+Shift+O
    // for its orders.
    global("chart.screenshot", &["<Ctrl>o"]),
    // No button has it: the menu of shortcuts and the manual say it is there.
    global("chart.copy-range", &["<Ctrl><Shift>c"]),
    global("win.screenshot", &["<Ctrl><Alt>o"]),
    // The trading panel, each key on its own tab: Accounts, Positions and
    // Orders. With no login there is no action, and the key does nothing.
    global("win.trading-accounts", &["<Ctrl><Shift>a"]),
    global("win.trading-positions", &["<Ctrl><Shift>p"]),
    global("win.trading-orders", &["<Ctrl><Shift>o"]),
    // A new order with every choice in front of you, E for entry: N is the
    // rail's new watchlist and O the orders tab already.
    global("win.order-entry", &["<Ctrl><Shift>e"]),
    // Alt with a letter is the drawing tools' register: a line and a
    // rectangle. Resetting the view used to be Alt+R and gave the key up:
    // a tool is reached for many times an hour and a reset once. Escape
    // already means "back to the chart", and Ctrl with it means all the way
    // back, to how the chart opens.
    global("chart.draw-line", &["<Alt>l"]),
    global("chart.draw-hline", &["<Alt>h"]),
    global("chart.draw-arrow", &["<Alt>a"]),
    // G for the zig-zag's jagged run of corners: it gave Z up to Zoom,
    // which is reached for far more often than a zig-zag is drawn.
    global("chart.draw-zigzag", &["<Alt>g"]),
    global("chart.draw-rect", &["<Alt>r"]),
    global("chart.draw-ellipse", &["<Alt>c"]),
    global("chart.draw-text", &["<Alt>t"]),
    // V for volume: P is a profile, but Alt+P is a menu's mnemonic often
    // enough that a tool there would be found by accident.
    global("chart.draw-profile", &["<Alt>v"]),
    // W for weighted: V went to the volume profile above it, and A is the
    // arrow's.
    global("chart.draw-avwap", &["<Alt>w"]),
    // F for Fibonacci: there is no menu bar for it to be a mnemonic of.
    global("chart.draw-fib", &["<Alt>f"]),
    // K for risk: R is the rectangle's, and P, for a position, is left
    // alone for the reason the profile left it.
    global("chart.draw-rr", &["<Alt>k"]),
    global("chart.measure", &["<Alt>m"]),
    // Z for zoom, and back is the same key with Shift: one key for the pair,
    // a step in and a step out.
    global("chart.zoom", &["<Alt>z"]),
    global("chart.zoom-back", &["<Alt><Shift>z"]),
    // The bar itself is a panel, so its key is the watchlist's neighbour:
    // Ctrl+Shift+B for the rail on the right, Ctrl+Shift+D for the tools on
    // the left.
    global("win.drawing-tools", &["<Ctrl><Shift>d"]),
    global("chart.reset-view", &["<Ctrl>Escape"]),
    global("chart.split-h", &["<Ctrl><Alt>h"]),
    global("chart.maximize", &["<Ctrl>m"]),
    global("win.new-chartbook", &["<Ctrl>n"]),
    global("win.rename-chartbook", &["<Ctrl><Shift>r"]),
    // A window is the chartbook's bigger sibling, so its key is the
    // chartbook's with every modifier: Ctrl+N, with Alt and Shift as well.
    // Closing one is the desktop's own key.
    global("win.new-window", &["<Ctrl><Alt><Shift>n"]),
    // Everything that arranges charts is on Ctrl+Alt, which is where the
    // rest of "go to another chart" already lives: Ctrl+Alt and an arrow
    // walks the chartbooks and the symbols. It moved there when Ctrl+C,
    // Ctrl+V and Ctrl+X stopped being free — those three mean one thing
    // each to the hand that presses them, whatever an application would
    // rather they meant — and nothing is typed into a box with Ctrl+Alt, so
    // these can be owned outright rather than caught on the way down.
    //
    // Closing a chart is Ctrl+Alt+X, so the chartbook holding it is the
    // same key with Shift.
    global("chart.split-v", &["<Ctrl><Alt>v"]),
    global("chart.close", &["<Ctrl><Alt>x"]),
    global("win.close-chartbook", &["<Ctrl><Shift><Alt>x"]),
    // A bare key, which an entry has to see first.
    careful("win.shortcuts", &["question"]),
    // F2 is what renames the thing in hand on every desktop. Careful, not
    // global: a selected drawing with words on it takes F2 for its own text
    // first, and a box being typed in keeps it.
    careful("chart.edit-title", &["F2"]),
    // The trading keys, there only with a trading account. Never while
    // something is typed, and never taken from a label being written, so
    // the window's key controller handles them, not an accelerator: an
    // order is not something a key in a box should ever place.
    careful("chart.buy-market", &["<Ctrl>b"]),
    careful("chart.sell-market", &["<Ctrl>s"]),
    careful("chart.go-flat", &["<Ctrl>f"]),
    // Linking the focused chart: the window's key controller handles it, so
    // a label being typed keeps Ctrl+L.
    careful("chart.linked", &["<Ctrl>l"]),
];

/// The keys no action owns, for saying so where somebody is looking.
///
/// The table above is addressed by action, which these have nothing to be
/// addressed by: a key controller reads them, or GTK does, and no `GAction` is
/// ever activated. Ctrl+N is the window's new-chartbook until the keyboard is
/// in the rail, where it means a symbol instead. Ctrl+Shift+N and Ctrl+Shift+I
/// each serve one list, and an application accelerator is owned everywhere —
/// taking a key from the whole app to serve one list is not a trade worth
/// making. Delete and F10 are what GTK and the desktop already call them.
///
/// They are written down here all the same, because a button that spells its
/// own key is a button that goes on spelling the old one.
pub const ADD_SYMBOL: &str = "<Ctrl>n";
pub const ADD_SECTION: &str = "<Ctrl><Shift>n";
pub const REMOVE_SYMBOL: &str = "Delete";
pub const ADD_INDICATOR: &str = "<Ctrl><Shift>i";
pub const MAIN_MENU: &str = "F10";

/// Hand the application everything it is safe to own.
pub fn install(app: &adw::Application) {
    for binding in BINDINGS.iter().filter(|binding| binding.global) {
        app.set_accels_for_action(binding.action, binding.accels);
    }
}

/// The chords a label being typed on the chart needs for itself.
///
/// Bold and italic, which is what those two keys mean in every application
/// that has text in it, and what they have to mean here while there is a
/// caret in a label.
const TEXT_EDITING_CHORDS: &[&str] = &["<Ctrl>b", "<Ctrl>i"];

/// Lend those chords to the text editor, or take them back.
///
/// An application accelerator is owned everywhere: GTK activates it at the
/// window, on the way down, before the widget with the keyboard is offered
/// the key at all. So a controller on the editor cannot win Ctrl+B from the
/// rail by being closer to the hand — Ctrl+B simply opened the rail, with
/// the caret still blinking in the label. The only way the editor gets them
/// is for the accelerators not to be there while it is open, which is also
/// the honest description of what is true: while you are typing a label,
/// Ctrl+B is bold.
///
/// Driven off the same table the accelerators are installed from, so a chord
/// moved to another action goes on being lent to the editor, and one of
/// these taken off an action stops being lent without anybody remembering to
/// come back here.
pub fn lend_to_text_editor(app: &adw::Application, lend: bool) {
    for binding in BINDINGS.iter().filter(|binding| binding.global) {
        if !binding.accels.iter().any(|accel| TEXT_EDITING_CHORDS.contains(accel)) {
            continue;
        }
        match lend {
            // Only the lent chord goes; an action with another accelerator
            // keeps the rest of its keys.
            true => {
                let left: Vec<&str> = binding
                    .accels
                    .iter()
                    .copied()
                    .filter(|accel| !TEXT_EDITING_CHORDS.contains(accel))
                    .collect();
                app.set_accels_for_action(binding.action, &left);
            }
            false => app.set_accels_for_action(binding.action, binding.accels),
        }
    }
}

fn binding(action: &str) -> Option<&'static Binding> {
    BINDINGS.iter().find(|binding| binding.action == action)
}

/// The first accelerator for an action, in GTK's syntax.
pub fn accel(action: &str) -> Option<&'static str> {
    binding(action).and_then(|binding| binding.accels.first().copied())
}

/// An accelerator written the way this desktop writes it: "Ctrl+K".
///
/// One place does this, so that every row and every button says a key in the
/// same words — and in the words of the machine it is running on rather than
/// the ones somebody typed into a format string.
pub fn accel_label(accel: &str) -> Option<String> {
    let (key, mods) = gtk::accelerator_parse(accel)?;
    let label = gtk::accelerator_get_label(key, mods);
    (!label.is_empty()).then(|| label.to_string())
}

/// The same, for an action the table names.
pub fn label(action: &str) -> Option<String> {
    accel_label(accel(action)?)
}

/// A menu row that says what it does and what key does it.
///
/// The `accel` attribute is what a GTK popover menu draws down the
/// right-hand side, and it draws it whether or not the application
/// registered the key — which is the only way to show a shortcut that
/// has to be handled more carefully than an accelerator can be.
pub fn item(label: &str, action: &str) -> gio::MenuItem {
    match accel(action) {
        Some(accel) => item_with_key(label, action, accel),
        None => gio::MenuItem::new(Some(label), Some(action)),
    }
}

/// The same, for a row whose key the table has no name to give — one of the
/// constants above, on an action that lives only as long as the menu it was
/// built for.
pub fn item_with_key(label: &str, action: &str, accel: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(action));
    item.set_attribute_value("accel", Some(&accel.to_variant()));
    item
}

/// Add one to a menu.
pub fn append(menu: &gio::Menu, label: &str, action: &str) {
    menu.append_item(&item(label, action));
}

/// Add one that brings its own key.
pub fn append_with_key(menu: &gio::Menu, label: &str, action: &str, accel: &str) {
    menu.append_item(&item_with_key(label, action, accel));
}

/// "Watchlist (Ctrl+B)", for a button that has no room to say more.
pub fn tooltip(text: &str, action: &str) -> String {
    match accel(action) {
        Some(accel) => tooltip_with_key(text, accel),
        None => text.to_string(),
    }
}

/// The same, for a key no action owns.
pub fn tooltip_with_key(text: &str, accel: &str) -> String {
    match accel_label(accel) {
        Some(key) => format!("{text} ({key})"),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_binding_is_an_accelerator_gtk_understands() {
        // Parsing one is GTK's job and GTK needs a display to say so.
        // Where there is none this checks the rest, which is still the
        // part that goes wrong.
        // A typo here is a shortcut that silently does nothing, and a
        // menu row that confidently advertises it.
        crate::on_gtk(|| {
            for binding in BINDINGS {
                for accel in binding.accels {
                    assert!(gtk::accelerator_parse(*accel).is_some(), "{} cannot be parsed, for {}", accel, binding.action);
                }
            }
        });
        for binding in BINDINGS {
            assert!(!binding.accels.is_empty(), "{} has no key", binding.action);
            assert!(binding.action.contains('.'), "{} has no action group", binding.action);
        }
    }

    /// The same typo, in the keys the table cannot check for it. A constant
    /// GTK cannot parse spells nothing, and the tooltip then quietly drops the
    /// half somebody hovered for.
    #[test]
    fn the_keys_no_action_owns_are_accelerators_too() {
        crate::on_gtk(|| {
            for accel in [ADD_SYMBOL, ADD_SECTION, REMOVE_SYMBOL, ADD_INDICATOR, MAIN_MENU] {
                assert!(accel_label(accel).is_some(), "{accel} spells nothing");
            }
        });
    }

    /// A tooltip says the key after what the button does, whether the key came
    /// from the table or from one of the constants beside it — and says nothing
    /// extra when there is no key, rather than inventing one.
    #[test]
    fn a_tooltip_carries_the_key_it_was_given() {
        crate::on_gtk(|| {
            assert_eq!(tooltip("Watchlist", "win.watchlist"), "Watchlist (Shift+Ctrl+B)");
            assert_eq!(tooltip_with_key("Add a symbol", ADD_SYMBOL), "Add a symbol (Ctrl+N)");
            assert_eq!(tooltip("Turn into a watchlist", "section.promote"), "Turn into a watchlist");
        });
    }

    #[test]
    fn nothing_claims_a_key_twice() {
        let mut seen: Vec<&str> = Vec::new();
        for binding in BINDINGS {
            for accel in binding.accels {
                assert!(!seen.contains(accel), "{accel} is claimed twice");
                seen.push(accel);
            }
        }
    }

    /// Trading took Ctrl+B, Ctrl+S and Ctrl+F; the sidebars moved to Shift
    /// and finding a symbol kept Ctrl+K.
    #[test]
    fn the_sidebars_moved_to_shift_for_trading() {
        assert_eq!(binding("win.watchlist").unwrap().accels, ["<Ctrl><Shift>b"]);
        assert_eq!(binding("win.drawing-tools").unwrap().accels, ["<Ctrl><Shift>d"]);
        assert_eq!(binding("win.find").unwrap().accels, ["<Ctrl>k"]);
        for (action, key) in
            [("chart.buy-market", "<Ctrl>b"), ("chart.sell-market", "<Ctrl>s"), ("chart.go-flat", "<Ctrl>f")]
        {
            assert_eq!(accel(action), Some(key));
        }
        // None of the three is an accelerator the application installs.
        assert!(!BINDINGS
            .iter()
            .filter(|binding| binding.global)
            .any(|binding| binding.accels.iter().any(|a| ["<Ctrl>b", "<Ctrl>s", "<Ctrl>f", "<Ctrl>d"].contains(a))));
    }

    /// The keys that moved to Ctrl+Shift reach their actions once installed,
    /// and reach them as a keyboard delivers them. With Shift held a key types
    /// its capital — `B`, Shift consumed — and GTK matches `<Ctrl><Shift>b` by
    /// uppercasing the letter it was given and comparing. So each accelerator
    /// has to be the lowercase letter with Shift as a modifier: GDK4 has no
    /// public way to make a key event to prove the rest with, which is what a
    /// run in `bin/headless-window` is for.
    #[test]
    fn the_keys_moved_to_shift_reach_their_actions() {
        use gtk::gdk::{Key, ModifierType};
        crate::on_gtk(|| {
            let _ = adw::init();
            let app = adw::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
            install(&app);
            for (accel, action, delivered) in [
                ("<Ctrl><Shift>b", "win.watchlist", Key::B),
                ("<Ctrl><Shift>d", "win.drawing-tools", Key::D),
                ("<Ctrl><Shift>m", "win.log", Key::M),
                ("<Ctrl><Shift>a", "win.trading-accounts", Key::A),
                ("<Ctrl><Shift>p", "win.trading-positions", Key::P),
                ("<Ctrl><Shift>o", "win.trading-orders", Key::O),
                ("<Ctrl><Shift>e", "win.order-entry", Key::E),
            ] {
                let actions = app.actions_for_accel(accel);
                assert!(actions.iter().any(|a| a == action), "{accel} reaches {actions:?}, not {action}");
                let (key, mods) = gtk::accelerator_parse(accel).expect(accel);
                assert_eq!(mods, ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK, "{accel}");
                assert_eq!(key.to_upper(), delivered, "{accel}");
            }
        });
    }

    /// Trading's orders took Ctrl+Shift+O, and the chartbook's screenshot
    /// moved beside the chart's, on Alt.
    #[test]
    fn the_chartbook_screenshot_moved_to_alt() {
        crate::on_gtk(|| {
            let _ = adw::init();
            let app = adw::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
            install(&app);
            assert_eq!(app.actions_for_accel("<Ctrl><Alt>o"), ["win.screenshot"]);
            assert_eq!(app.actions_for_accel("<Ctrl><Shift>o"), ["win.trading-orders"]);
            assert!(app.actions_for_accel("<Ctrl><Shift>j").is_empty(), "the Log's old key");
        });
    }

    /// Screenshots went on Ctrl+O, and linking on Ctrl+L, so that Ctrl+P
    /// is free for a command palette.
    #[test]
    fn ctrl_p_is_left_for_a_command_palette() {
        assert!(!BINDINGS.iter().any(|binding| binding.accels.contains(&"<Ctrl>p")));
    }

    #[test]
    fn what_is_typed_into_a_box_is_never_taken_by_the_application() {
        // The one that would break typing a question mark. If it is ever
        // marked global, the bug it causes is somebody else's afternoon.
        // Splitting and closing are not among them any more: they are on
        // Ctrl+Alt, which nothing types. Nor are the trading keys: a key
        // pressed in a box must never place an order.
        for action in ["win.shortcuts", "chart.buy-market", "chart.sell-market", "chart.go-flat"] {
            let binding = binding(action).expect(action);
            assert!(!binding.global, "{action} must stay out of the accelerator table");
        }
    }

    /// Zoom took Alt+Z from the zig-zag, which moved to Alt+G, and going back
    /// is the zoom's key with Shift. Each reaches its own action and nothing
    /// else once installed, and the zig-zag's old key and the zoom's first one
    /// are left to nobody.
    #[test]
    fn zoom_is_alt_z_and_the_zig_zag_moved_to_alt_g() {
        use gtk::gdk::ModifierType;
        assert_eq!(binding("chart.zoom").unwrap().accels, ["<Alt>z"]);
        assert_eq!(binding("chart.zoom-back").unwrap().accels, ["<Alt><Shift>z"]);
        assert_eq!(binding("chart.draw-zigzag").unwrap().accels, ["<Alt>g"]);
        crate::on_gtk(|| {
            let _ = adw::init();
            let app = adw::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
            install(&app);
            for (accel, action, mods) in [
                ("<Alt>z", "chart.zoom", ModifierType::ALT_MASK),
                ("<Alt><Shift>z", "chart.zoom-back", ModifierType::ALT_MASK | ModifierType::SHIFT_MASK),
                ("<Alt>g", "chart.draw-zigzag", ModifierType::ALT_MASK),
            ] {
                assert_eq!(app.actions_for_accel(accel), [action], "{accel}");
                let (_, parsed) = gtk::accelerator_parse(accel).expect(accel);
                assert_eq!(parsed, mods, "{accel}");
            }
            assert!(app.actions_for_accel("<Alt>x").is_empty(), "the zoom's first key");
        });
    }

    /// Nothing is typed into a box with Ctrl+Shift+G, so the gridlines are
    /// the application's to own — and what it owns is a letter rather than a
    /// shifted punctuation key, for the reason the table says above.
    #[test]
    fn the_gridlines_are_an_accelerator_the_application_owns() {
        let binding = binding("chart.grid").expect("chart.grid");
        assert!(binding.global, "the grid key has to work over a chart");
        assert_eq!(binding.accels, ["<Ctrl><Shift>g"]);
    }
}
