//! The three kinds of resolution, under a box one is typed in: Time, Volume
//! and Range, the one being typed pressed.
//!
//! What is typed is the only thing that says the kind: `100v` is volume,
//! `8r` range, and a number alone is time, in minutes, on every chart. The
//! buttons show that back as it is typed, which is where somebody learns
//! the letters, and a click on one types the number again as that kind,
//! for a hand on the mouse. Neither takes the keyboard from the box.

use std::rc::Rc;

use gtk::prelude::*;
use omacharts_engine::BarKind;

/// The row of buttons, bound to the box they describe.
pub struct Kinds {
    pub row: gtk::Box,
    buttons: Vec<(BarKind, gtk::ToggleButton)>,
}

impl Kinds {
    /// The three buttons for `entry`: following what is typed in it, and
    /// typing into it when clicked.
    pub fn new(entry: &(impl IsA<gtk::Editable> + IsA<gtk::Widget>)) -> Rc<Kinds> {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("linked");
        row.add_css_class("resolution-kinds");
        row.set_halign(gtk::Align::Center);
        row.set_valign(gtk::Align::Center);
        let mut buttons = Vec::with_capacity(BarKind::ALL.len());
        for kind in BarKind::ALL {
            let button = gtk::ToggleButton::with_label(kind.label());
            button.add_css_class("flat");
            button.set_tooltip_text(Some(kind.hint()));
            // The box keeps the keyboard: these are pressed with the mouse.
            button.set_focus_on_click(false);
            button.set_focusable(false);
            row.append(&button);
            buttons.push((kind, button));
        }
        let kinds = Rc::new(Kinds { row, buttons });
        for (kind, button) in &kinds.buttons {
            let (kind, editable, weak) = (*kind, entry.clone().upcast::<gtk::Editable>(), Rc::downgrade(&kinds));
            let focus = entry.clone().upcast::<gtk::Widget>();
            button.connect_clicked(move |_| {
                let text = editable.text().to_string();
                // The one already pressed leaves what was typed alone:
                // `4h` is of time, and is not to be made four minutes.
                let retyped = if BarKind::typed(&text) == Some(kind) { text.clone() } else { kind.retyped(&text) };
                if retyped != text {
                    editable.set_text(&retyped);
                }
                focus.grab_focus();
                editable.set_position(-1);
                // The click pressed or let go of the button itself: back
                // to what the box says.
                if let Some(kinds) = weak.upgrade() {
                    kinds.show(&editable.text());
                }
            });
        }
        let weak = Rc::downgrade(&kinds);
        entry.connect_changed(move |entry| {
            if let Some(kinds) = weak.upgrade() {
                kinds.show(&entry.text());
            }
        });
        kinds.show(&entry.text());
        kinds
    }

    /// Press the button of the kind `text` is being typed as, and no other.
    pub fn show(&self, text: &str) {
        let typed = BarKind::typed(text);
        for (kind, button) in &self.buttons {
            button.set_active(typed == Some(*kind));
        }
    }

    /// Whether the chart's feed has the single trades volume and range bars
    /// are built from: without them those two cannot be chosen.
    pub fn set_trades(&self, trades: bool) {
        for (kind, button) in &self.buttons {
            let offered = trades || *kind == BarKind::Time;
            button.set_sensitive(offered);
            button.set_tooltip_text(Some(if offered { kind.hint() } else { NO_TRADES_HINT }));
        }
    }
}

/// What a button says on a chart whose feed has no single trades.
const NO_TRADES_HINT: &str = "Built from single trades, which this chart's data feed does not have";

/// What the box says of a volume or range resolution typed on such a chart.
pub const NO_TRADES: &str = "this data feed has no single trades";
