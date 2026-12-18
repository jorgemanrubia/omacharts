//! The link group a chart or a watchlist is on: the dot that shows it, and
//! the picker behind the dot.
//!
//! One mark for both, because they are one idea: a chart in Group 3 and a
//! rail driving Group 3 should be seen to belong together across the
//! window, and the only way to see that is for them to wear the same mark.
//! A chain, solid in the group's colour: the colour is how the others are
//! found at a glance. Unlinked is the same chain as an outline, with nothing
//! inside it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use omacharts_engine::link::{self, ChartLink, LinkGroup};
use omacharts_engine::Theme;

/// A group's dot, on a button that opens the picker.
pub struct LinkDot {
    pub button: gtk::MenuButton,
    link: Rc<Cell<ChartLink>>,
    /// The group's colour against the theme in force, resolved by whoever
    /// has the theme and handed in: the dot is drawn on every frame, and
    /// the theme it comes from changes far more rarely.
    colour: Rc<RefCell<Option<String>>>,
}

impl LinkDot {
    /// `kind` names what it is the group of, for the tooltip: "Chart" or
    /// "Watchlist".
    pub fn new(kind: &'static str) -> LinkDot {
        let link = Rc::new(Cell::new(ChartLink::default()));
        let colour: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let button = gtk::MenuButton::new();
        button.set_child(Some(&dot(colour.clone())));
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
        let made = LinkDot { button, link, colour };
        made.set(LinkGroup::Unlinked, None);
        made
    }

    /// What it shows, as chosen: Watchlist rather than the group it means.
    pub fn link(&self) -> ChartLink {
        self.link.get()
    }

    /// Show `link`, drawn in `colour`: the colour of the group it puts the
    /// chart in, which for Watchlist is the rail's, and nothing for a chart
    /// in no group.
    ///
    /// A chart in no group is quiet: no dot at all until the pointer is over
    /// the chart or the rail, so a chart that links to nothing looks as it
    /// always did.
    pub fn set(&self, link: impl Into<ChartLink>, colour: Option<String>) {
        let link = link.into();
        self.link.set(link);
        let quiet = colour.is_none();
        *self.colour.borrow_mut() = colour;
        // SAFETY: only `new` writes this key, with this type.
        let kind = unsafe { self.button.data::<&'static str>(KIND).map(|kind| *kind.as_ref()) }.unwrap_or("Link");
        self.button.set_tooltip_text(Some(&format!("{kind} link group: {}", link.label())));
        match !quiet {
            true => self.button.remove_css_class("quiet"),
            false => self.button.add_css_class("quiet"),
        }
        if let Some(dot) = self.button.child() {
            dot.queue_draw();
        }
    }
}

const KIND: &str = "omacharts-link-kind";

/// The mark itself: a chain solid in the group's colour, or for a chart in
/// no group the same chain as an outline in the legend's own colour, which
/// dims with it.
fn dot(colour: Rc<RefCell<Option<String>>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(18);
    area.set_content_height(18);
    area.set_draw_func(move |area, cr, width, height| {
        let colour = colour.borrow().clone();
        draw_chain(cr, area, width as f64, height as f64, colour.as_deref(), 1.0);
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

/// The picker's rows, with the tick on `current` when there is one: the
/// same rows on the dot, in the chart menu, on a chartbook's tab and in the
/// rail. Unlinked, then Watchlist when `watchlist` is the group of the rail
/// it would follow, then every group, each in a section of its own. A
/// rail's picker has no Watchlist: it is what Watchlist follows. `chosen` is
/// told the choice picked, once the menu has closed.
pub fn picker(
    theme: &Theme,
    current: Option<ChartLink>,
    watchlist: Option<LinkGroup>,
    chosen: Rc<dyn Fn(ChartLink)>,
) -> Picker {
    let menu = gio::Menu::new();
    let (way_out, rail, groups) = (gio::Menu::new(), gio::Menu::new(), gio::Menu::new());
    let mut rows = Vec::new();
    for choice in link::CHART_LINKS {
        let colour = match choice {
            ChartLink::Watchlist => match watchlist {
                Some(rail) => rail.colour(theme),
                None => continue,
            },
            ChartLink::Group(group) => group.colour(theme),
        };
        let id = format!("link-group-{}", choice.key());
        let item = gio::MenuItem::new(None, None);
        item.set_attribute_value("custom", Some(&id.to_variant()));
        match choice {
            ChartLink::Watchlist => rail.append_item(&item),
            ChartLink::Group(group) if group.is_linked() => groups.append_item(&item),
            ChartLink::Group(_) => way_out.append_item(&item),
        }
        rows.push((id, pick_row(choice, colour, current == Some(choice), chosen.clone())));
    }
    menu.append_section(None, &way_out);
    if rail.n_items() > 0 {
        menu.append_section(None, &rail);
    }
    menu.append_section(None, &groups);
    Picker { menu, rows }
}

/// One row: the tick when it is the choice in force, the chain of the group
/// it puts a chart in, and its name.
fn pick_row(choice: ChartLink, colour: Option<String>, current: bool, chosen: Rc<dyn Fn(ChartLink)>) -> gtk::Widget {
    let tick = gtk::Image::from_icon_name("object-select-symbolic");
    tick.add_css_class("link-pick-tick");
    tick.set_opacity(if current { 1.0 } else { 0.0 });

    let dot = gtk::DrawingArea::new();
    dot.set_content_width(16);
    dot.set_content_height(16);
    dot.set_valign(gtk::Align::Center);
    dot.set_draw_func(move |area, cr, width, height| {
        draw_chain(cr, area, width as f64, height as f64, colour.as_deref(), 0.7);
    });

    let label = gtk::Label::new(Some(&choice.label()));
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
        glib::idle_add_local_once(move || chosen(choice));
    });
    row.upcast()
}

/// Give `dot` its picker, built afresh each time it opens so it wears the
/// theme in force, with the tick on the choice `current` names then and a
/// Watchlist row when `watchlist` names the rail's group, as for
/// [`picker`]. `chosen` is told the choice picked. No theme, which is a
/// window that has gone, opens nothing.
pub fn wire(
    dot: &LinkDot,
    theme: impl Fn() -> Option<Theme> + 'static,
    current: impl Fn() -> ChartLink + 'static,
    watchlist: impl Fn() -> Option<LinkGroup> + 'static,
    chosen: impl Fn(ChartLink) + 'static,
) {
    let chosen: Rc<dyn Fn(ChartLink)> = Rc::new(chosen);
    dot.button.set_create_popup_func(move |button| {
        let Some(theme) = theme() else { return };
        let picker = picker(&theme, Some(current()), watchlist(), chosen.clone());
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
            let picker =
                picker(&theme, Some(LinkGroup::Group(2).into()), None, Rc::new(move |group| told.set(Some(group))));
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
            assert_eq!(dot.link(), LinkGroup::Group(4).into());
            assert!(!dot.button.has_css_class("quiet"));
            assert_eq!(dot.button.tooltip_text().as_deref(), Some("Chart link group: Group 4"));
        });
    }

    /// The ids of a picker's items, section by section.
    fn sections(picker: &Picker) -> Vec<Vec<String>> {
        (0..picker.menu.n_items())
            .filter_map(|at| picker.menu.item_link(at, gio::MENU_LINK_SECTION))
            .map(|section| {
                (0..section.n_items())
                    .filter_map(|at| {
                        section
                            .item_attribute_value(at, "custom", Some(glib::VariantTy::STRING))
                            .and_then(|value| value.get::<String>())
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_charts_picker_has_watchlist_in_a_section_between_unlinked_and_the_groups() {
        crate::ui::on_gtk(|| {
            let theme = omacharts_engine::theme::builtin_themes()[0].clone();
            let picker = picker(&theme, Some(ChartLink::Watchlist), Some(LinkGroup::Group(3)), Rc::new(|_| {}));
            let found = sections(&picker);
            assert_eq!(found.len(), 3);
            assert_eq!(found[0], ["link-group-unlinked"]);
            assert_eq!(found[1], ["link-group-watchlist"]);
            assert_eq!(found[2].len(), usize::from(link::GROUP_COUNT));
            let ticked = picker.rows.iter().position(|(_, row)| row.first_child().unwrap().first_child().unwrap().opacity() > 0.5);
            assert_eq!(ticked, Some(1), "the tick on Watchlist");
            // A rail's picker: no Watchlist, and no empty section for it.
            let rail = picker_for_rail(&theme);
            assert_eq!(sections(&rail).len(), 2);
            assert!(rail.rows.iter().all(|(id, _)| id != "link-group-watchlist"));
        });
    }

    fn picker_for_rail(theme: &Theme) -> Picker {
        picker(theme, Some(LinkGroup::Unlinked.into()), None, Rc::new(|_| {}))
    }

    #[test]
    fn a_dot_on_watchlist_says_so_and_is_quiet_while_the_rail_is_on_none() {
        crate::ui::on_gtk(|| {
            let dot = LinkDot::new("Chart");
            dot.set(ChartLink::Watchlist, None);
            assert!(dot.button.has_css_class("quiet"));
            assert_eq!(dot.button.tooltip_text().as_deref(), Some("Chart link group: Watchlist"));
            dot.set(ChartLink::Watchlist, Some("#123456".into()));
            assert!(!dot.button.has_css_class("quiet"));
        });
    }
}
