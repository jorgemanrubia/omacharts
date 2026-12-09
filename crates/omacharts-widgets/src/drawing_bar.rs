//! The drawing tools, on a bar down the left edge.
//!
//! The rail of watchlists lives on the right; the tools live on the left, the
//! same way: a key, or a toggle brings them in, and they take no room when
//! they are out. The toggle is the left-panel glyph in the window's
//! bottom-left corner at the time axis's height, the mirror of the trading
//! panel's in the bottom-right. It stands at one place in the window
//! whether the bar is out or not, centred under the column of tools: at the
//! foot of the bar while the bar is out, and over the bottom-left chart,
//! left of its first date, when it is not.
//!
//! One column of buttons, which is the shape a handful of tools wants and
//! stays the shape as they are added. Each button is a sign the app drew
//! itself — a pointer, a line, a box, the same box as a curve, a letter —
//! each the bare shape, in the palette's own ink and nothing else, dim
//! until it is hovered or lit, rather than a stock glyph that would look
//! like every other application's or a preview that would compete with the
//! chart.
//!
//! The first button is no tool at all: the pointer, which selects and moves
//! what is drawn, and is what Escape goes back to. One button is lit at a
//! time, the way radio buttons are, and clicking the lit one leaves it lit:
//! the way to put a tool down is to pick another, or the pointer. A
//! right-click on a tool opens that kind's configurations.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use omacharts_engine::drawings::Kind;

/// The width of a tool button, which is also the bar's.
const TOOL: i32 = 36;

/// Which band of the bar a tool belongs to.
///
/// Read off the kind rather than written out as a list, so a kind added to
/// the engine lands in the right band without anybody remembering to come
/// back here.
fn tool_group(kind: Option<Kind>) -> u8 {
    match kind {
        None => 0,
        Some(k) if k.is_line() => 1,
        Some(k) if k.is_text() => 3,
        // A trade laid out rather than a mark made: on its own at the foot
        // of the column, under a rule.
        Some(k) if k.is_position() => 4,
        Some(_) => 2,
    }
}

/// A button in the bar, for what it says on hover.
#[derive(Clone, Copy)]
enum Button {
    Pointer,
    Measure,
    Zoom,
    Draw(Kind),
}

/// A button's tooltip: its name and its key, the way every other button in
/// the window writes one. How to use a tool is the manual's to say, not a
/// sentence that pops up every time the hand passes over it.
fn tooltip(button: Button) -> String {
    use crate::shortcuts;
    match button {
        Button::Pointer => shortcuts::tooltip_with_key("Pointer", "Escape"),
        Button::Measure => shortcuts::tooltip("Measure", "chart.measure"),
        Button::Zoom => shortcuts::tooltip("Zoom", "chart.zoom"),
        Button::Draw(kind) => shortcuts::tooltip(kind.label(), &format!("chart.draw-{}", kind.key())),
    }
}

/// How far down the bar its first tool starts, the bar's own ring of
/// padding aside: level with the header along the top of a chart.
const TOOLS_TOP: i32 = 8;
/// What the column leaves free at the bar's foot for the toggle there: the
/// time axis's height, and some air.
const TOOLS_FOOT: i32 = omacharts_chart::TIME_AXIS_H as i32 + 8;
/// The column's margin either side.
const COLUMN_SIDE: i32 = 4;
/// Where the middle of the column of tools stands, from the bar's left
/// edge and so from the window's: the bar's ring of padding, the column's
/// margin and half a tool. The toggle centres on it, open or shut.
pub const COLUMN_CENTRE: i32 = omacharts_engine::frame::RING_WIDTH as i32 + COLUMN_SIDE + TOOL / 2;

pub struct DrawingBar {
    /// What goes in the layout: the bar with its ground, shown and hidden.
    pub root: gtk::Box,
    /// The button that opens and shuts this bar, lit while it is out. The
    /// window puts it in its bottom-left corner.
    pub toggle: gtk::ToggleButton,
    /// The pointer first, as `None`, then a button a tool.
    buttons: Vec<(Option<Kind>, gtk::ToggleButton, gtk::DrawingArea)>,
    /// The configuration number worn by the tool in hand, so Alt+R, Alt+3
    /// shows a 3 on the rectangle before anything is drawn. One per button,
    /// the pointer's never shown.
    badges: Vec<gtk::Label>,
    ruler: gtk::ToggleButton,
    zoom: gtk::ToggleButton,
    /// Set while the buttons are being shown a state, so their own signal
    /// does not read as a click.
    showing: std::cell::Cell<bool>,
    /// Whether Ctrl was down on the press that is about to become a toggle.
    ///
    /// A toggle says which button was lit and nothing about the keyboard,
    /// so the press is watched on the way down and what it saw is read a
    /// moment later by the toggle it causes.
    sticky_press: std::cell::Cell<bool>,
}

impl DrawingBar {
    pub fn show_ruler(&self, armed: bool) {
        self.showing.set(true);
        self.ruler.set_active(armed);
        self.showing.set(false);
    }

    pub fn show_zoom(&self, armed: bool) {
        self.showing.set(true);
        self.zoom.set_active(armed);
        self.showing.set(false);
    }

    /// `on_arm` is told which tool was picked — `None` for the pointer —
    /// and whether it should stay in hand after each drawing, which is what
    /// Ctrl on the click asks for;
    /// `on_configure` which kind's configurations to open; `on_toggle` that
    /// the toggle was pressed; `on_ruler` and `on_zoom` that the ruler or
    /// the zoom tool was picked up.
    pub fn new(
        on_arm: impl Fn(Option<Kind>, bool) + Clone + 'static,
        on_configure: impl Fn(Kind) + Clone + 'static,
        on_toggle: impl Fn() + 'static,
        on_ruler: impl Fn() + 'static,
        on_zoom: impl Fn() + 'static,
    ) -> Rc<DrawingBar> {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        column.add_css_class("drawing-bar");
        column.set_valign(gtk::Align::Start);
        // From the top, the first tool level with the charts' headers: the
        // bar's toggle is at its foot now, at the time axis's height.
        column.set_margin_top(TOOLS_TOP);
        // And clear of that toggle at the foot, on a window short enough
        // for the column to reach it.
        column.set_margin_bottom(TOOLS_FOOT);
        // The same either side. It was six and two, which put the column a
        // visible two pixels left of centre in its own bar — the kind of
        // thing you cannot name but can see.
        column.set_margin_start(COLUMN_SIDE);
        column.set_margin_end(COLUMN_SIDE);

        let mut buttons: Vec<(Option<Kind>, gtk::ToggleButton, gtk::DrawingArea)> = Vec::new();
        let mut badges = Vec::new();
        let mut group_so_far: Option<u8> = None;
        for kind in std::iter::once(None).chain(Kind::ALL.into_iter().map(Some)) {
            // A rule between the groups: the pointer, which selects rather
            // than draws; the strokes; the shapes; the words. A
            // `GtkSeparator` rather than a line drawn here, because that is
            // what a toolbar's dividers are made of everywhere else and it
            // takes the theme's own colour for the job.
            let group = tool_group(kind);
            if group_so_far.is_some_and(|last| last != group) {
                let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
                rule.add_css_class("drawing-tool-rule");
                column.append(&rule);
            }
            group_so_far = Some(group);
            let icon = gtk::DrawingArea::new();
            icon.set_size_request(TOOL - 10, TOOL - 10);
            let badge = gtk::Label::new(None);
            badge.add_css_class("drawing-config-badge");
            badge.set_halign(gtk::Align::End);
            badge.set_valign(gtk::Align::End);
            badge.set_visible(false);
            let stack = gtk::Overlay::new();
            stack.set_child(Some(&icon));
            stack.add_overlay(&badge);
            badges.push(badge);
            let button = gtk::ToggleButton::new();
            button.add_css_class("drawing-tool");
            button.add_css_class("flat");
            button.set_child(Some(&stack));
            button.set_size_request(TOOL, TOOL);
            button.set_tooltip_text(Some(&tooltip(match kind {
                None => Button::Pointer,
                Some(kind) => Button::Draw(kind),
            })));
            // One lit at a time, and a click on the lit one changes nothing:
            // a group of toggles is a set of radio buttons.
            if let Some((_, first, _)) = buttons.first() {
                button.set_group(Some(first));
            }
            column.append(&button);

            let Some(kind) = kind else {
                buttons.push((None, button, icon));
                continue;
            };

            // Right-click: the configurations of this kind.
            let menu = gio::Menu::new();
            let item = gio::MenuItem::new(Some(&format!("{} configurations…", kind.label())), None);
            item.set_action_and_target_value(Some("tools.configure"), Some(&kind.key().to_variant()));
            menu.append_item(&item);
            let popover = gtk::PopoverMenu::from_model(Some(&menu));
            popover.set_parent(&button);
            popover.set_has_arrow(false);
            let right = gtk::GestureClick::new();
            right.set_button(gtk::gdk::BUTTON_SECONDARY);
            let popover_for_click = popover.clone();
            right.connect_pressed(move |_, _, x, y| {
                popover_for_click.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover_for_click.popup();
            });
            button.add_controller(right);
            buttons.push((Some(kind), button, icon));
        }

        let ruler = hand_tool(Button::Measure, |area, cr, w, h| {
            // GTK may give the icon more than its requested 26 pixels.
            cr.translate(w as f64 / 2.0 - 14.0, h as f64 / 2.0 - 14.0);
            let fg = area.color();
            cr.set_source_rgba(
                fg.red() as f64,
                fg.green() as f64,
                fg.blue() as f64,
                fg.alpha() as f64,
            );
            cr.set_line_width(1.3);
            cr.move_to(4.0, 20.0);
            cr.line_to(20.0, 4.0);
            cr.line_to(24.0, 8.0);
            cr.line_to(8.0, 24.0);
            cr.close_path();
            for n in 0..5 {
                let x = 7.0 + n as f64 * 3.0;
                cr.move_to(x, 24.0 - x);
                cr.line_to(x + 2.5, 26.5 - x);
            }
            cr.stroke().ok();
        });
        let zoom = hand_tool(Button::Zoom, paint_zoom);
        // Straight under the pointer, inside its rule: all three change what
        // the hand does on the chart, where everything below the rule draws.
        // The zoom tool under the ruler: both are put down once used.
        if let Some((_, pointer, _)) = buttons.first() {
            ruler.set_group(Some(pointer));
            zoom.set_group(Some(pointer));
            column.insert_child_after(&ruler, Some(pointer));
            column.insert_child_after(&zoom, Some(&ruler));
        }

        let bar = Rc::new(DrawingBar {
            root: gtk::Box::new(gtk::Orientation::Vertical, 0),
            toggle: gtk::ToggleButton::new(),
            buttons,
            badges,
            ruler,
            zoom,
            showing: std::cell::Cell::new(false),
            sticky_press: std::cell::Cell::new(false),
        });
        // There at once, the way the rail is. The rail cannot slide without
        // every chart redrawing at every step, and two edges that open
        // differently read as two apps.
        bar.root.add_css_class("drawing-tools");
        bar.root.append(&column);
        bar.root.set_visible(false);

        bar.toggle.set_icon_name("sidebar-show-symbolic");
        bar.toggle.set_tooltip_text(Some(&crate::shortcuts::tooltip("Drawing tools", "win.drawing-tools")));
        bar.toggle.add_css_class("flat");
        // `set_shown` lights the button too, which toggles it again; only a
        // press that disagrees with the bar is somebody asking for a change.
        let root = bar.root.clone();
        bar.toggle.connect_toggled(move |toggle| {
            if toggle.is_active() != root.get_visible() {
                on_toggle();
            }
        });

        {
            let weak = Rc::downgrade(&bar);
            bar.ruler.connect_toggled(move |button| {
                if let Some(bar) = weak.upgrade()
                    && button.is_active()
                    && !bar.showing.get()
                {
                    on_ruler();
                }
            });
        }
        {
            let weak = Rc::downgrade(&bar);
            bar.zoom.connect_toggled(move |button| {
                if let Some(bar) = weak.upgrade()
                    && button.is_active()
                    && !bar.showing.get()
                {
                    on_zoom();
                }
            });
        }

        for (kind, button, _) in &bar.buttons {
            let kind = *kind;
            let on_arm = on_arm.clone();
            let weak = Rc::downgrade(&bar);
            {
                // On the way down, before the toggle it causes.
                let press = gtk::GestureClick::new();
                press.set_propagation_phase(gtk::PropagationPhase::Capture);
                let weak = Rc::downgrade(&bar);
                press.connect_pressed(move |gesture, _, _, _| {
                    let Some(bar) = weak.upgrade() else { return };
                    let ctrl = gesture
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::CONTROL_MASK);
                    bar.sticky_press.set(ctrl);
                });
                button.add_controller(press);
            }
            button.connect_toggled(move |button| {
                let Some(bar) = weak.upgrade() else { return };
                // The group lights one and dims the rest; only the one
                // lit is a choice.
                if bar.showing.get() || !button.is_active() {
                    return;
                }
                on_arm(kind, bar.sticky_press.take());
            });
        }

        let actions = gio::SimpleActionGroup::new();
        let configure = gio::SimpleAction::new("configure", Some(glib::VariantTy::STRING));
        configure.connect_activate(move |_, target| {
            let Some(kind) = target.and_then(|t| t.str()).and_then(Kind::from_key) else { return };
            on_configure(kind);
        });
        actions.add_action(&configure);
        column.insert_action_group("tools", Some(&actions));

        bar.paint();
        // The pointer, until a tool is picked.
        bar.show_armed(None, 1, false);
        bar
    }

    /// Light the button of the tool in hand — the pointer, when there is
    /// none — with the configuration it will draw in on it, when that is
    /// not the first: the usual one needs no saying, and a badge that is
    /// always there is one nobody reads.
    pub fn show_armed(&self, armed: Option<Kind>, config: u8, sticky: bool) {
        self.showing.set(true);
        for ((kind, button, _), badge) in self.buttons.iter().zip(&self.badges) {
            let lit = armed == *kind;
            button.set_active(lit);
            badge.set_text(&format!("{config}"));
            badge.set_visible(lit && kind.is_some() && config != 1);
            // A tool that stays in hand says so, or the chart simply goes
            // on drawing and nobody knows why.
            match lit && sticky {
                true => button.add_css_class("drawing-tool-stuck"),
                false => button.remove_css_class("drawing-tool-stuck"),
            }
        }
        self.showing.set(false);
    }

    pub fn set_shown(&self, shown: bool) {
        self.root.set_visible(shown);
        self.toggle.set_active(shown);
    }

    pub fn is_shown(&self) -> bool {
        self.root.get_visible()
    }

    /// After a theme change: the ink is the button's own colour, read at
    /// draw time, so there is nothing to do but draw.
    pub fn restyle(&self) {
        for (_, _, icon) in &self.buttons {
            icon.queue_draw();
        }
        for button in [&self.ruler, &self.zoom] {
            if let Some(icon) = button.child() {
                icon.queue_draw();
            }
        }
    }

    /// The signs, in the button's ink: the palette's foreground, which the
    /// button dims until it is hovered or lit. No colour of their own and
    /// no candle under the box — a toolbar is a row of signs, not of
    /// previews, and the chart beside it is the only thing that should
    /// have colour.
    fn paint(&self) {
        for (kind, _, icon) in &self.buttons {
            let kind = *kind;
            icon.set_draw_func(move |area, cr, w, h| {
                let (w, h) = (w as f64, h as f64);
                let fg = area.color();
                let (r, g, b, a) = (fg.red() as f64, fg.green() as f64, fg.blue() as f64, fg.alpha() as f64);
                cr.set_source_rgba(r, g, b, a);
                cr.set_line_width(1.5);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);
                match kind {
                    None => {
                        // The arrow every pointer is.
                        let (x, y) = ((w / 2.0 - 5.0).round() + 0.5, (h / 2.0 - 7.5).round() + 0.5);
                        cr.move_to(x, y);
                        cr.line_to(x, y + 14.0);
                        cr.line_to(x + 3.5, y + 10.5);
                        cr.line_to(x + 6.0, y + 16.0);
                        cr.line_to(x + 8.5, y + 15.0);
                        cr.line_to(x + 6.0, y + 9.5);
                        cr.line_to(x + 11.0, y + 9.5);
                        cr.close_path();
                        let _ = cr.fill();
                    }
                    Some(Kind::Line) => {
                        let (a, b) = ((4.5, h - 4.5), (w - 4.5, 4.5));
                        cr.move_to(a.0, a.1);
                        cr.line_to(b.0, b.1);
                        let _ = cr.stroke();
                    }
                    // Flat, which is the whole of what it is: the sign is
                    // the one thing in the column that cannot be mistaken
                    // for the line above it.
                    Some(Kind::Horizontal) => {
                        let y = (h / 2.0).round() + 0.5;
                        cr.move_to(4.5, y);
                        cr.line_to(w - 4.5, y);
                        let _ = cr.stroke();
                    }
                    // Three legs climbing, and a head on the last. Four
                    // made an M — too many turns at this size to read as
                    // anything but a letter — and swinging about one level
                    // made it a symbol rather than a picture of what the
                    // tool draws. A run of swings on a chart goes
                    // somewhere; this one goes up, and says so.
                    Some(Kind::Zigzag) => {
                        let (x0, x1) = (4.5, w - 5.5);
                        let step = (x1 - x0) / 3.0;
                        // Up, back a quarter of the way, up the same again:
                        // the two rises are equal and the pull-back sits
                        // between them, so the shape is the same read from
                        // either end. The first try had three legs of three
                        // different lengths and leaned.
                        let (lo, hi) = (h - 5.0, 5.0);
                        let dip = (lo - hi) * 0.25;
                        let rise = (lo - hi + dip) / 2.0;
                        let corners = [
                            (x0, lo),
                            (x0 + step, lo - rise),
                            (x0 + step * 2.0, lo - rise + dip),
                            (x1, hi),
                        ];
                        cr.move_to(corners[0].0, corners[0].1);
                        for (x, y) in &corners[1..] {
                            cr.line_to(*x, *y);
                        }
                        let _ = cr.stroke();
                        let (tail, tip) = (corners[2], corners[3]);
                        let angle = (tip.1 - tail.1).atan2(tip.0 - tail.0);
                        for side in [-1.0, 1.0] {
                            let away = angle + std::f64::consts::PI + side * 0.45;
                            cr.move_to(tip.0, tip.1);
                            cr.line_to(tip.0 + 6.0 * away.cos(), tip.1 + 6.0 * away.sin());
                        }
                        let _ = cr.stroke();
                    }
                    // The line, with the open head it is drawn with.
                    Some(Kind::Arrow) => {
                        let (a, b) = ((4.5, h - 4.5), (w - 5.0, 5.0));
                        cr.move_to(a.0, a.1);
                        cr.line_to(b.0, b.1);
                        let _ = cr.stroke();
                        let angle = (b.1 - a.1).atan2(b.0 - a.0);
                        let (spread, length) = (0.42, 6.5);
                        for side in [-1.0, 1.0] {
                            let away = angle + std::f64::consts::PI + side * spread;
                            cr.move_to(b.0, b.1);
                            cr.line_to(b.0 + length * away.cos(), b.1 + length * away.sin());
                        }
                        let _ = cr.stroke();
                    }
                    Some(Kind::Rect) => {
                        // A box, faintly filled the way the drawn one is.
                        let (x, y, rw, rh) = (4.5, 5.5, w - 9.0, h - 11.0);
                        cr.rectangle(x, y, rw, rh);
                        cr.set_source_rgba(r, g, b, a * 0.18);
                        let _ = cr.fill_preserve();
                        cr.set_source_rgba(r, g, b, a);
                        cr.set_line_width(1.0);
                        let _ = cr.stroke();
                    }
                    Some(Kind::Ellipse) => {
                        // The box's sign with the outline swapped for the
                        // curve. Drawn a little wider than tall, because the
                        // tool is not held to a circle and the sign should
                        // not promise one.
                        let (x, y, rw, rh) = (4.5, 5.5, w - 9.0, h - 11.0);
                        let curve = |cr: &gtk::cairo::Context| {
                            cr.save().ok();
                            cr.translate(x + rw / 2.0, y + rh / 2.0);
                            cr.scale(rw / 2.0, rh / 2.0);
                            cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
                            cr.restore().ok();
                        };
                        curve(cr);
                        cr.set_source_rgba(r, g, b, a * 0.18);
                        let _ = cr.fill();
                        cr.set_source_rgba(r, g, b, a);
                        cr.set_line_width(1.0);
                        curve(cr);
                        let _ = cr.stroke();
                    }
                    // Rows of volume off a left edge, longest in the
                    // middle, with the busiest one marked across: a
                    // profile, which is what the tool lays down.
                    Some(Kind::Profile) => {
                        let (x, top) = (5.5, 5.0);
                        let rows = [0.35, 0.6, 1.0, 0.75, 0.45, 0.25];
                        let row_h = (h - 10.0) / rows.len() as f64;
                        let reach = w - 11.0;
                        for (n, share) in rows.iter().enumerate() {
                            cr.rectangle(x, top + n as f64 * row_h + 0.5, reach * share, row_h - 1.0);
                        }
                        cr.set_source_rgba(r, g, b, a * 0.45);
                        let _ = cr.fill();
                        cr.set_source_rgba(r, g, b, a);
                        cr.set_line_width(1.0);
                        cr.move_to(x - 0.5, top);
                        cr.line_to(x - 0.5, h - 5.0);
                        let y = (top + 2.5 * row_h).round() + 0.5;
                        cr.move_to(x, y);
                        cr.line_to(x + reach, y);
                        let _ = cr.stroke();
                    }
                    // Two candles crossed by the line that is anchored
                    // below them: an open ring, and the average rising out
                    // of it straight through both bodies. Hollow bodies, so
                    // the line is seen going through them rather than
                    // laid on top. Candles rather than bands, because what
                    // sets it apart from a line through two points is where
                    // it starts and what it is read off.
                    Some(Kind::Vwap) => {
                        let ring = (5.0, h - 5.0);
                        let end = (w - 3.0, 5.0);
                        let y_at = |x: f64| ring.1 + (end.1 - ring.1) * (x - ring.0) / (end.0 - ring.0);
                        // At the ink the profile's rows are, so the line is
                        // the one thing at full strength and reads over them.
                        cr.set_source_rgba(r, g, b, a * 0.55);
                        cr.set_line_width(1.0);
                        for x in [10.5, 18.5] {
                            // Each body centred on where the line passes.
                            let mid = y_at(x).round() + 0.5;
                            cr.move_to(x, mid - 7.0);
                            cr.line_to(x, mid - 4.0);
                            cr.move_to(x, mid + 4.0);
                            cr.line_to(x, mid + 7.0);
                            cr.rectangle(x - 3.0, mid - 4.0, 6.0, 8.0);
                        }
                        let _ = cr.stroke();
                        // Thinner than the other tools' lines: it is read
                        // through the candles, and at full weight it is the
                        // only thing anybody sees.
                        cr.set_source_rgba(r, g, b, a);
                        cr.set_line_width(1.0);
                        // From the ring's edge, so the line does not show
                        // inside it.
                        let length = (end.0 - ring.0).hypot(end.1 - ring.1);
                        let step = ((end.0 - ring.0) / length, (end.1 - ring.1) / length);
                        cr.move_to(ring.0 + step.0 * 2.25, ring.1 + step.1 * 2.25);
                        cr.line_to(end.0, end.1);
                        let _ = cr.stroke();
                        cr.set_line_width(1.25);
                        cr.arc(ring.0, ring.1, 2.25, 0.0, std::f64::consts::TAU);
                        let _ = cr.stroke();
                    }
                    // Levels across a swing: its two ends at full ink, two
                    // levels between them at the golden ratios, quieter,
                    // and the swing itself as a faint diagonal under them.
                    // Spaced as the ratios are, so it is a retracement and
                    // not a list.
                    Some(Kind::Fib) => {
                        let (left, right) = (4.5, w - 4.5);
                        let (top, bottom) = (5.5, h - 5.5);
                        cr.set_line_width(1.0);
                        cr.set_source_rgba(r, g, b, a * 0.4);
                        cr.set_dash(&[1.5, 2.0], 0.0);
                        cr.move_to(left, bottom);
                        cr.line_to(right, top);
                        let _ = cr.stroke();
                        cr.set_dash(&[], 0.0);
                        for (ratio, ink) in [(0.0, 1.0), (0.382, 0.6), (0.618, 0.6), (1.0, 1.0)] {
                            let y = (top + (bottom - top) * ratio).round() + 0.5;
                            cr.set_source_rgba(r, g, b, a * ink);
                            cr.move_to(left, y);
                            cr.line_to(right, y);
                            let _ = cr.stroke();
                        }
                    }
                    // A trade: the entry across at full ink, the reward
                    // over it, taller and filled a little up to its target,
                    // and the risk under it, shorter and filled more.
                    // One to two, as the first configuration is. No box
                    // round it: that is the rectangle's mark.
                    Some(Kind::RiskReward) => {
                        let (left, right) = (5.0, w - 5.0);
                        let (top, bottom) = (4.0, h - 4.0);
                        let entry = (top + (bottom - top) * 2.0 / 3.0).round();
                        cr.set_source_rgba(r, g, b, a * 0.22);
                        cr.rectangle(left, top, right - left, entry - top);
                        let _ = cr.fill();
                        cr.set_source_rgba(r, g, b, a * 0.4);
                        cr.rectangle(left, entry, right - left, bottom - entry);
                        let _ = cr.fill();
                        cr.set_source_rgba(r, g, b, a * 0.6);
                        cr.set_line_cap(gtk::cairo::LineCap::Butt);
                        cr.set_line_width(1.0);
                        for y in [top + 0.5, bottom - 0.5] {
                            cr.move_to(left, y);
                            cr.line_to(right, y);
                            let _ = cr.stroke();
                        }
                        cr.set_source_rgba(r, g, b, a);
                        cr.set_line_width(2.0);
                        cr.move_to(left - 2.0, entry);
                        cr.line_to(right + 2.0, entry);
                        let _ = cr.stroke();
                    }
                    Some(Kind::Text) => {
                        // A capital I with its serifs: the mark every
                        // application puts on its text tool, and the one
                        // thing in this column that is a letter rather than
                        // a shape — which is the point, since the tool makes
                        // letters.
                        let (cx, top, bottom) = ((w / 2.0).round() + 0.5, 5.5, h - 5.5);
                        let arm = 4.0;
                        cr.set_line_width(1.5);
                        cr.move_to(cx, top);
                        cr.line_to(cx, bottom);
                        cr.move_to(cx - arm, top);
                        cr.line_to(cx + arm, top);
                        cr.move_to(cx - arm, bottom);
                        cr.line_to(cx + arm, bottom);
                        let _ = cr.stroke();
                    }
                }
            });
            icon.queue_draw();
        }
    }
}

/// A button for something the hand does on the chart other than drawing —
/// the ruler, the zoom tool — with its sign drawn by `paint`.
fn hand_tool(
    button: Button,
    paint: impl Fn(&gtk::DrawingArea, &gtk::cairo::Context, i32, i32) + 'static,
) -> gtk::ToggleButton {
    let toggle = gtk::ToggleButton::new();
    toggle.add_css_class("drawing-tool");
    toggle.add_css_class("flat");
    toggle.set_size_request(TOOL, TOOL);
    toggle.set_tooltip_text(Some(&tooltip(button)));
    let icon = gtk::DrawingArea::new();
    icon.set_size_request(TOOL - 10, TOOL - 10);
    icon.set_draw_func(paint);
    toggle.set_child(Some(&icon));
    toggle
}

/// The zoom tool's sign: a plain lens with its handle, which is what every
/// application's zoom is.
fn paint_zoom(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: i32, h: i32) {
    let (w, h) = (w as f64, h as f64);
    let fg = area.color();
    let (r, g, b, a) = (fg.red() as f64, fg.green() as f64, fg.blue() as f64, fg.alpha() as f64);
    cr.set_source_rgba(r, g, b, a);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    // The lens up and to the left, so the handle has the corner.
    let (cx, cy, radius) = (w / 2.0 - 2.5, h / 2.0 - 2.5, 8.0);
    cr.set_line_width(1.3);
    cr.arc(cx, cy, radius, 0.0, std::f64::consts::TAU);
    let _ = cr.stroke();
    let reach = std::f64::consts::FRAC_1_SQRT_2;
    cr.set_line_width(1.75);
    cr.move_to(cx + (radius + 0.65) * reach, cy + (radius + 0.65) * reach);
    cr.line_to(cx + (radius + 6.0) * reach, cy + (radius + 6.0) * reach);
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_button_says_its_name_and_its_key_and_nothing_else() {
        // The key is written by GTK, which needs a display to do it.
        crate::on_gtk(|| {
            assert_eq!(tooltip(Button::Pointer), "Pointer (Escape)");
            assert_eq!(tooltip(Button::Measure), "Measure (Alt+M)");
            assert_eq!(tooltip(Button::Zoom), "Zoom (Alt+Z)");
            assert_eq!(tooltip(Button::Draw(Kind::Rect)), "Rectangle (Alt+R)");
            assert_eq!(tooltip(Button::Draw(Kind::RiskReward)), "Risk/reward (Alt+K)");
            // The last tool in the column, in a band of its own, so a rule
            // stands over it.
            assert_eq!(Kind::ALL.last(), Some(&Kind::RiskReward));
            let band = tool_group(Some(Kind::RiskReward));
            assert!(Kind::ALL.into_iter().filter(|kind| tool_group(Some(*kind)) == band).count() == 1);
            for kind in Kind::ALL {
                let tip = tooltip(Button::Draw(kind));
                assert!(tip.starts_with(kind.label()) && tip.ends_with(')') && !tip.contains(':'), "{tip}");
            }
        });
    }
}
