//! The chain in a chart's corner: whether the chart is linked to its
//! window's symbol, and the button that links or unlinks it.
//!
//! A chain solid in the theme's accent, quietened, for a linked chart, and
//! the same chain as an empty outline for an unlinked one. Clicking it
//! toggles.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

/// What a chart's chain says while it is linked, and while it is not.
pub const LINKED_TIP: &str = "Linked to the window's symbol · click to unlink";
pub const UNLINKED_TIP: &str = "Unlinked: keeps its own symbol · click to link";

/// A chart's chain, on a button that toggles it.
pub struct LinkDot {
    pub button: gtk::Button,
    linked: Rc<Cell<bool>>,
    /// The chain's colour against the theme in force, handed in by whoever
    /// has the theme: the chain is drawn on every frame, and the theme it
    /// comes from changes far more rarely.
    colour: Rc<RefCell<String>>,
}

impl LinkDot {
    pub fn new() -> LinkDot {
        let linked = Rc::new(Cell::new(true));
        let colour: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        let button = gtk::Button::new();
        button.set_child(Some(&chain(linked.clone(), colour.clone())));
        button.add_css_class("flat");
        button.add_css_class("legend-link");
        button.set_valign(gtk::Align::Center);
        let made = LinkDot { button, linked, colour };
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

    /// Draw the chain in `colour` from now on: see
    /// [`omacharts_engine::link::chain_colour`].
    pub fn set_colour(&self, colour: String) {
        if *self.colour.borrow() != colour {
            *self.colour.borrow_mut() = colour;
            self.redraw();
        }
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

/// The mark itself: solid in the chain's colour when linked, or an outline
/// in the legend's own colour, which dims with it, when not.
fn chain(linked: Rc<Cell<bool>>, colour: Rc<RefCell<String>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(18);
    area.set_content_height(18);
    area.set_draw_func(move |area, cr, width, height| {
        let colour = colour.borrow();
        let solid = (linked.get() && !colour.is_empty()).then_some(colour.as_str());
        draw_chain(cr, area, width as f64, height as f64, solid, 1.0);
    });
    area
}

/// Two links of a chain on the diagonal, filling a box `w` by `h`.
///
/// Each link is a band: a rounded outline with a rounded hole in it. With a
/// colour the bands are filled solid in it. Without one, which is Unlinked,
/// only their edges are drawn, in the widget's own colour at `ink_alpha` of
/// its strength: the same chain, empty.
pub fn draw_chain(
    cr: &gtk::cairo::Context,
    widget: &impl IsA<gtk::Widget>,
    w: f64,
    h: f64,
    colour: Option<&str>,
    ink_alpha: f64,
) {
    let side = w.min(h);
    // One link, its band and the two links' overlap, against the box: sized so
    // the pair fills it corner to corner on the diagonal.
    let (link_w, link_h) = (side * 0.6, side * 0.4);
    let band = (side * 0.13).max(1.6);
    let overlap = link_h * 0.5;
    let total = link_w * 2.0 - overlap;

    cr.save().ok();
    cr.translate(w / 2.0, h / 2.0);
    cr.rotate(-std::f64::consts::FRAC_PI_4);
    match colour {
        Some(hex) => crate::ui::colors::set_source(cr, hex),
        None => {
            let ink = widget.as_ref().color();
            cr.set_source_rgba(ink.red() as f64, ink.green() as f64, ink.blue() as f64, ink.alpha() as f64 * ink_alpha);
        }
    }
    for x in [-total / 2.0, -total / 2.0 + link_w - overlap] {
        let y = -link_h / 2.0;
        rounded(cr, x, y, link_w, link_h, link_h / 2.0);
        let (iw, ih) = (link_w - band * 2.0, link_h - band * 2.0);
        rounded(cr, x + band, y + band, iw, ih, ih / 2.0);
        match colour {
            Some(_) => {
                cr.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
                let _ = cr.fill();
            }
            None => {
                cr.set_line_width((side / 18.0).max(0.9));
                let _ = cr.stroke();
            }
        }
    }
    cr.restore().ok();
}

/// A rectangle with its ends rounded by `r`, as a closed sub-path of its own.
fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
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
