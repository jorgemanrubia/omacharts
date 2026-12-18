//! The chain in a chart's corner: whether the chart is linked to its
//! window's symbol, and the button that links or unlinks it.
//!
//! An infinity sign, a plain outline in the light ink of the header's other
//! icons: at full strength for a linked chart, faint for an unlinked one.
//! Clicking it toggles.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;

/// What a chart's chain says while it is linked, and while it is not.
pub const LINKED_TIP: &str = "Linked to the window's symbol · click to unlink";
pub const UNLINKED_TIP: &str = "Unlinked: keeps its own symbol · click to link";

/// A chart's chain, on a button that toggles it.
pub struct LinkDot {
    pub button: gtk::Button,
    linked: Rc<Cell<bool>>,
}

impl LinkDot {
    pub fn new() -> LinkDot {
        let linked = Rc::new(Cell::new(true));
        let button = gtk::Button::new();
        button.set_child(Some(&chain()));
        button.add_css_class("flat");
        button.add_css_class("legend-link");
        button.set_valign(gtk::Align::Center);
        let made = LinkDot { button, linked };
        made.set(true);
        made
    }

    pub fn linked(&self) -> bool {
        self.linked.get()
    }

    /// Show the chart as linked or not. An unlinked chart's chain is the
    /// quieter of the two.
    pub fn set(&self, linked: bool) {
        self.linked.set(linked);
        self.button.set_tooltip_text(Some(if linked { LINKED_TIP } else { UNLINKED_TIP }));
        match linked {
            true => self.button.remove_css_class("quiet"),
            false => self.button.add_css_class("quiet"),
        }
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(chain) = self.button.child() {
            chain.queue_draw();
        }
    }
}

impl Default for LinkDot {
    fn default() -> LinkDot {
        LinkDot::new()
    }
}

/// The mark itself, in the legend's own ink like the gear beside it: the
/// same outline linked or not, the stylesheet fading it when not.
fn chain() -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(18);
    area.set_content_height(18);
    area.set_draw_func(move |area, cr, width, height| {
        draw_infinity(cr, area, width as f64, height as f64);
    });
    area
}

/// An infinity sign, ∞, as one thin outline filling a box `w` by `h` across:
/// a lemniscate of Bernoulli, opened up a little so its two loops read at
/// eighteen pixels, stroked in the widget's own colour and never filled.
pub fn draw_infinity(cr: &gtk::cairo::Context, widget: &impl IsA<gtk::Widget>, w: f64, h: f64) {
    let side = w.min(h);
    let a = side * 0.46;
    // The lemniscate is flat, its loops 0.35 of its half-width tall; drawn
    // a third taller they stay open at small sizes.
    let tall = 1.35;
    let ink = widget.as_ref().color();
    cr.save().ok();
    cr.translate(w / 2.0, h / 2.0);
    cr.set_source_rgba(ink.red() as f64, ink.green() as f64, ink.blue() as f64, ink.alpha() as f64);
    const STEPS: usize = 96;
    for step in 0..=STEPS {
        let t = step as f64 / STEPS as f64 * std::f64::consts::TAU;
        let (sin, cos) = t.sin_cos();
        let d = 1.0 + sin * sin;
        let (x, y) = (a * cos / d, a * sin * cos / d * tall);
        match step {
            0 => cr.move_to(x, y),
            _ => cr.line_to(x, y),
        }
    }
    cr.close_path();
    cr.set_line_width((side / 11.0).max(1.4));
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    let _ = cr.stroke();
    cr.restore().ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_says_whether_it_is_linked_and_is_quiet_only_when_not() {
        crate::ui::on_gtk(|| {
            let dot = LinkDot::new();
            assert!(dot.linked(), "a new chart is linked");
            assert!(!dot.button.has_css_class("quiet"));
            assert_eq!(dot.button.tooltip_text().as_deref(), Some(LINKED_TIP));
            dot.set(false);
            assert!(!dot.linked());
            assert!(dot.button.has_css_class("quiet"));
            assert_eq!(dot.button.tooltip_text().as_deref(), Some(UNLINKED_TIP));
        });
    }
}
