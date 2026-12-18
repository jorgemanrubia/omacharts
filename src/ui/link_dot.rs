//! The link group a chart or a watchlist is on: the dot that shows it, and
//! the picker behind the dot.
//!
//! One dot for both, because they are one idea: a chart in Group 3 and a
//! list driving Group 3 should be seen to belong together across the
//! window, and the only way to see that is for them to wear the same mark.
//! A dot in the group's colour with its number on it — the colour to find
//! the others at a glance, the number to be sure.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use omacharts_engine::link::{self, LinkGroup};
use omacharts_engine::Theme;

/// A group's dot, on a button that opens the picker.
pub struct LinkDot {
    pub button: gtk::MenuButton,
    group: Rc<Cell<LinkGroup>>,
    /// The group's colour against the theme in force, resolved by whoever
    /// has the theme and handed in: the dot is drawn on every frame, and
    /// the theme it comes from changes far more rarely.
    colour: Rc<RefCell<Option<String>>>,
}

impl LinkDot {
    /// `kind` names what it is the group of, for the tooltip: "Chart" or
    /// "Watchlist".
    pub fn new(kind: &'static str) -> LinkDot {
        let group = Rc::new(Cell::new(LinkGroup::Unlinked));
        let colour: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let button = gtk::MenuButton::new();
        button.set_child(Some(&dot(group.clone(), colour.clone())));
        button.add_css_class("flat");
        button.add_css_class("legend-link");
        button.set_valign(gtk::Align::Center);
        // A MenuButton draws a chevron beside whatever it is given unless it
        // is told not to, and a dot with an arrow under it reads as a
        // dropdown rather than as the mark it is.
        button.set_always_show_arrow(false);
        button.connect_active_notify(|button| match button.is_active() {
            true => button.add_css_class("open"),
            false => button.remove_css_class("open"),
        });
        // SAFETY: stored and read back as the same type, under a key only
        // this module uses.
        unsafe { button.set_data(KIND, kind) };
        let made = LinkDot { button, group, colour };
        made.set(LinkGroup::Unlinked, None);
        made
    }

    pub fn group(&self) -> LinkGroup {
        self.group.get()
    }

    /// Show `group`, drawn in `colour`.
    ///
    /// Unlinked is quiet: no dot at all until the pointer is over the chart
    /// or the rail, so a chart that links to nothing looks as it always did.
    pub fn set(&self, group: LinkGroup, colour: Option<String>) {
        self.group.set(group);
        *self.colour.borrow_mut() = colour;
        // SAFETY: only `new` writes this key, with this type.
        let kind = unsafe { self.button.data::<&'static str>(KIND).map(|kind| *kind.as_ref()) }.unwrap_or("Link");
        self.button.set_tooltip_text(Some(&format!("{kind} link group: {}", group.label())));
        match group.is_linked() {
            true => self.button.remove_css_class("quiet"),
            false => self.button.add_css_class("quiet"),
        }
        if let Some(dot) = self.button.child() {
            dot.queue_draw();
        }
    }
}

const KIND: &str = "omacharts-link-kind";

/// The dot itself: the group's colour, its number written over it in black
/// or white, whichever reads on that colour. Unlinked is a ring in the
/// legend's own colour, which dims with it.
fn dot(group: Rc<Cell<LinkGroup>>, colour: Rc<RefCell<Option<String>>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(18);
    area.set_content_height(18);
    area.set_draw_func(move |area, cr, width, height| {
        let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
        let (group, colour) = (group.get(), colour.borrow().clone());
        let (Some(number), Some(fill)) = (group.is_linked().then(|| group.number()), colour) else {
            let ink = area.color();
            cr.set_source_rgba(ink.red() as f64, ink.green() as f64, ink.blue() as f64, ink.alpha() as f64);
            cr.set_line_width(1.3);
            cr.arc(cx, cy, 5.6, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            return;
        };
        crate::ui::colors::set_source(cr, &fill);
        cr.arc(cx, cy, 7.5, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();

        // The number, centred on its ink rather than on its line, so a 1
        // sits in the middle of the dot and not to the left of it. Ten is
        // two figures, set a little smaller to stay inside.
        let text = number.to_string();
        let layout = area.create_pango_layout(Some(&text));
        let mut font = gtk::pango::FontDescription::new();
        font.set_weight(gtk::pango::Weight::Bold);
        let size = if text.len() > 1 { 7.5 } else { 9.0 };
        font.set_absolute_size(size * gtk::pango::SCALE as f64);
        layout.set_font_description(Some(&font));
        let (ink, _) = layout.pixel_extents();
        crate::ui::colors::set_source(cr, LinkGroup::figure_on(&fill));
        cr.move_to(
            cx - ink.x() as f64 - ink.width() as f64 / 2.0,
            cy - ink.y() as f64 - ink.height() as f64 / 2.0,
        );
        pangocairo::functions::show_layout(cr, &layout);
    });
    area
}

/// A group picker as a menu: its model, and the rows that stand in for the
/// model's items.
///
/// Rows of our own rather than the menu's, because a row has to show the
/// group's colour and a menu's row shows text alone: GTK draws an item's
/// icon only when it has no label, and takes no markup in one. So each item
/// names a widget, which is a row drawn the way the menu draws its own —
/// the same height, padding, hover and tick — with the dot in it.
pub struct Picker {
    pub menu: gio::Menu,
    pub rows: Vec<(String, gtk::Widget)>,
}

impl Picker {
    /// Hand the rows to the popover showing [`Picker::menu`].
    pub fn fill(self, popover: &gtk::PopoverMenu) {
        for (id, row) in &self.rows {
            popover.add_child(row, id);
        }
    }
}

/// The picker's rows, Unlinked and then every group, with the tick on
/// `current` when there is one: the same rows on the dot, in the chart menu,
/// on a chartbook's tab and in the rail. `chosen` is told the group picked,
/// once the menu has closed.
pub fn picker(theme: &Theme, current: Option<LinkGroup>, chosen: Rc<dyn Fn(LinkGroup)>) -> Picker {
    let menu = gio::Menu::new();
    let (way_out, groups) = (gio::Menu::new(), gio::Menu::new());
    let mut rows = Vec::new();
    for group in link::ALL {
        let id = format!("link-group-{}", group.key());
        let item = gio::MenuItem::new(None, None);
        item.set_attribute_value("custom", Some(&id.to_variant()));
        match group.is_linked() {
            true => groups.append_item(&item),
            false => way_out.append_item(&item),
        }
        rows.push((id, pick_row(group, group.colour(theme), current == Some(group), chosen.clone())));
    }
    menu.append_section(None, &way_out);
    menu.append_section(None, &groups);
    Picker { menu, rows }
}

/// One row: the tick when it is the group in force, the group's dot, and
/// its name.
fn pick_row(group: LinkGroup, colour: Option<String>, current: bool, chosen: Rc<dyn Fn(LinkGroup)>) -> gtk::Widget {
    let tick = gtk::Image::from_icon_name("object-select-symbolic");
    tick.add_css_class("link-pick-tick");
    tick.set_opacity(if current { 1.0 } else { 0.0 });

    let dot = gtk::DrawingArea::new();
    dot.set_content_width(12);
    dot.set_content_height(12);
    dot.set_valign(gtk::Align::Center);
    dot.set_draw_func(move |area, cr, width, height| {
        let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
        match colour.as_deref() {
            Some(hex) => {
                crate::ui::colors::set_source(cr, hex);
                cr.arc(cx, cy, 5.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
            None => {
                let ink = area.color();
                cr.set_source_rgba(ink.red() as f64, ink.green() as f64, ink.blue() as f64, ink.alpha() as f64 * 0.55);
                cr.set_line_width(1.2);
                cr.arc(cx, cy, 4.4, 0.0, std::f64::consts::TAU);
                let _ = cr.stroke();
            }
        }
    });

    let label = gtk::Label::new(Some(&group.label()));
    label.set_xalign(0.0);
    label.set_hexpand(true);

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&tick);
    line.append(&dot);
    line.append(&label);

    let row = gtk::Button::new();
    row.set_child(Some(&line));
    row.add_css_class("flat");
    row.add_css_class("link-pick");
    row.set_tooltip_text(None);
    row.connect_clicked(move |row| {
        // Closed first and then picked, as the menu's own rows are: what
        // picking does may rebuild the thing the menu was opened from.
        if let Some(popover) = row.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
            popover.popdown();
        }
        let chosen = chosen.clone();
        glib::idle_add_local_once(move || chosen(group));
    });
    row.upcast()
}

/// Give `dot` its picker, built afresh each time it opens so it wears the
/// theme in force, with the tick on the group `current` names then.
/// `chosen` is told the group picked. No theme, which is a window that has
/// gone, opens nothing.
pub fn wire(
    dot: &LinkDot,
    theme: impl Fn() -> Option<Theme> + 'static,
    current: impl Fn() -> LinkGroup + 'static,
    chosen: impl Fn(LinkGroup) + 'static,
) {
    let chosen: Rc<dyn Fn(LinkGroup)> = Rc::new(chosen);
    dot.button.set_create_popup_func(move |button| {
        let Some(theme) = theme() else { return };
        let picker = picker(&theme, Some(current()), chosen.clone());
        crate::ui::menus::set_model(button, &picker.menu);
        if let Some(popover) = button.popover().and_downcast::<gtk::PopoverMenu>() {
            picker.fill(&popover);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_group_is_a_row_and_unlinked_heads_them() {
        crate::ui::on_gtk(|| {
            let theme = omacharts_engine::theme::builtin_themes()[0].clone();
            let picked = Rc::new(Cell::new(None));
            let told = picked.clone();
            let picker = picker(&theme, Some(LinkGroup::Group(2)), Rc::new(move |group| told.set(Some(group))));
            let ids: Vec<String> = (0..picker.menu.n_items())
                .filter_map(|at| picker.menu.item_link(at, gio::MENU_LINK_SECTION))
                .flat_map(|section| {
                    (0..section.n_items())
                        .filter_map(|at| {
                            section
                                .item_attribute_value(at, "custom", Some(glib::VariantTy::STRING))
                                .and_then(|value| value.get::<String>())
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            assert_eq!(ids.len(), link::ALL.len());
            assert_eq!(ids[0], "link-group-unlinked", "the way out first");
            assert_eq!(ids[10], "link-group-10");
            assert_eq!(picker.rows.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), ids, "a row for every item");
            // The tick is on the group in force and nowhere else.
            let ticked: Vec<bool> = picker
                .rows
                .iter()
                .map(|(_, row)| {
                    let line = row.first_child().expect("its line");
                    line.first_child().expect("the tick").opacity() > 0.5
                })
                .collect();
            assert_eq!(ticked.iter().position(|on| *on), Some(2));
            assert_eq!(ticked.iter().filter(|on| **on).count(), 1);
        });
    }

    #[test]
    fn a_dot_says_its_group_and_is_quiet_only_when_unlinked() {
        crate::ui::on_gtk(|| {
            let dot = LinkDot::new("Chart");
            assert!(dot.button.has_css_class("quiet"));
            dot.set(LinkGroup::Group(4), Some("#123456".into()));
            assert_eq!(dot.group(), LinkGroup::Group(4));
            assert!(!dot.button.has_css_class("quiet"));
            assert_eq!(dot.button.tooltip_text().as_deref(), Some("Chart link group: Group 4"));
        });
    }
}
