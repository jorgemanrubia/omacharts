//! The time range tool: a stretch of time dragged across a chart, a note
//! about it, and everything the chartbook's charts hold over it copied for an
//! agent to read. The chart does the dragging, [`context`] the gathering.

use super::*;
use crate::cli::charts::Workspace;
use crate::cli::context;

impl Window {
    /// Pick up the time range tool on the focused chart. It has no button:
    /// Ctrl+Shift+C is the way to it, and Escape puts it down.
    pub(super) fn arm_time_range(&self) {
        // Over a dialog the chart cannot be dragged on.
        if self.window.visible_dialog().is_some() {
            return;
        }
        let pane = self.focused_pane();
        pane.view.arm_span();
        pane.view.area.grab_focus();
        self.sync_drawing_bar();
    }

    pub(crate) fn put_on_clipboard(&self, text: &str) {
        gtk::prelude::WidgetExt::display(&self.window).clipboard().set_text(text);
    }

    /// Ask what to say about the range chosen on chart `id`, and copy it.
    /// The range stays lit on the chart until the dialog is answered.
    pub(super) fn offer_time_range(self: &Rc<Self>, id: u32, from: i64, to: i64) {
        let Some(pane) = self.pane(id) else { return };
        let note = gtk::TextView::new();
        note.set_wrap_mode(gtk::WrapMode::WordChar);
        note.set_top_margin(10);
        note.set_bottom_margin(10);
        note.set_left_margin(10);
        note.set_right_margin(10);
        note.set_accepts_tab(false);
        note.update_property(&[gtk::accessible::Property::Label("Note")]);
        let frame = gtk::ScrolledWindow::new();
        frame.set_child(Some(&note));
        frame.set_min_content_height(130);
        // Room to write in, and for the two buttons side by side.
        frame.set_size_request(460, -1);
        frame.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        frame.add_css_class("card");

        let dialog = adw::AlertDialog::new(Some("Copy time range"), Some(&self.time_range_said(&pane, from, to)));
        dialog.set_extra_child(Some(&frame));
        dialog.add_response("dismiss", "Dismiss");
        dialog.add_response("copy", "Copy to clipboard");
        dialog.set_response_appearance("copy", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("copy"));
        dialog.set_close_response("dismiss");

        // Return is a new line in the note, so copying takes Ctrl with it.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let finish = dialog.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| {
            use gtk::gdk::Key;
            if !matches!(key, Key::Return | Key::KP_Enter) || !state.contains(gtk::gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            if let Some(dialog) = finish.upgrade() {
                dialog.emit_by_name::<()>("response", &[&"copy"]);
                dialog.close();
            }
            glib::Propagation::Stop
        });
        dialog.add_controller(keys);

        let shown = Self::time_range_of(&pane);
        let this = Rc::downgrade(self);
        let view = Rc::downgrade(&pane);
        let written = note.buffer();
        // Closing after an answer is a second one.
        let answered = Cell::new(false);
        dialog.connect_response(None, move |_, response| {
            if answered.replace(true) {
                return;
            }
            if let Some(pane) = view.upgrade() {
                pane.view.light_span(None);
            }
            let Some(this) = this.upgrade().filter(|_| response == "copy") else { return };
            // A command can put something else on the chart meanwhile.
            if view.upgrade().is_none_or(|pane| Self::time_range_of(&pane) != shown) {
                this.ensure_toasts();
                this.toast("The chart changed, so nothing was copied");
            } else {
                let (start, end) = written.bounds();
                this.copy_time_range(id, from, to, &written.text(&start, &end, false));
            }
        });
        dialog.present(Some(&self.window));
        note.grab_focus();
    }

    /// What a chart shows: its symbol and its resolution.
    fn time_range_of(pane: &ChartPane) -> (Option<String>, omacharts_engine::Timeframe) {
        (pane.instrument.borrow().as_ref().map(|instrument| instrument.display_symbol()), pane.view.timeframe())
    }

    /// The chart and the stretch of time, as the dialog says them.
    fn time_range_said(&self, pane: &ChartPane, from: i64, to: i64) -> String {
        let instrument = pane.instrument.borrow().clone();
        let clock = instrument.as_ref().map(|instrument| self.clock_for(instrument)).unwrap_or_default();
        let symbol = instrument.as_ref().map(|instrument| instrument.display_symbol()).unwrap_or_default();
        let timeframe = pane.view.timeframe();
        let bars = pane.view.bar_range(omacharts_chart::BarPick::Reaching(from, to));
        let count = match bars.len() {
            1 => "1 bar".to_string(),
            n => format!("{n} bars"),
        };
        // Bars of a day and longer are named by their dates, which are read in
        // UTC, the last one's own; shorter ones by the clock, up to when the
        // last one ends.
        let intraday = timeframe.is_intraday();
        let stamp = |at: Option<usize>| pane.view.with_bars(|held| at.and_then(|at| held.get(at)).map_or(from, |bar| bar.ts));
        let (start, end, zone) = match intraday {
            true => (from, to, clock.zone),
            false => (stamp(Some(bars.start)), stamp(bars.end.checked_sub(1)), chrono_tz::UTC),
        };
        let read = |ts: i64| chrono::DateTime::from_timestamp(ts, 0).map(|at| at.with_timezone(&zone));
        let span = match (read(start), read(end)) {
            (Some(a), Some(b)) => {
                let day = |at: &chrono::DateTime<chrono_tz::Tz>| at.format("%-d %b %Y").to_string();
                let time = |at: &chrono::DateTime<chrono_tz::Tz>| at.format(clock.format.pattern()).to_string();
                match (intraday, a.date_naive() == b.date_naive()) {
                    (true, true) => format!("{}, {} to {}", day(&a), time(&a), time(&b)),
                    (true, false) => format!("{}, {} to {}, {}", day(&a), time(&a), day(&b), time(&b)),
                    (false, true) => day(&a),
                    (false, false) => format!("{} to {}", day(&a), day(&b)),
                }
            }
            _ => String::new(),
        };
        format!("{symbol} {}, {count}\n{span}", timeframe.label())
    }

    /// Everything the open chartbook's charts hold over the range, with
    /// `note`, on the clipboard.
    fn copy_time_range(self: &Rc<Self>, id: u32, from: i64, to: i64, note: &str) {
        // The settings are read as a command reads them: from what is written
        // down, which is brought up to what is on screen first.
        self.save_workspace();
        let workspace = Workspace::load_of(&self.store, self.window_id());
        let ask = context::Ask { chart: id, from, to: Some(to), note };
        self.ensure_toasts();
        match context::gather(&workspace, self, &ask) {
            Ok(text) => {
                self.put_on_clipboard(&text);
                self.toast("Copied to clipboard");
            }
            Err(fault) => self.toast(&fault.message),
        }
    }
}

#[cfg(test)]
mod tests;
