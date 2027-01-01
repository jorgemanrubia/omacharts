//! The Chartbooks submenu, laid out as the Windows and Desks ones are, one
//! level down from each: the chartbooks of the desk on screen.

use super::*;

/// The Chartbooks submenu's heading in the main menu.
pub const CHARTBOOKS_MENU: &str = "Chartbooks";

impl Window {
    /// The Chartbooks submenu: what to do with the one on screen, then
    /// each by its name, the one on screen checked.
    pub(super) fn chartbooks_menu(&self) -> gio::Menu {
        let menu = gio::Menu::new();
        let acts = gio::Menu::new();
        shortcuts::append(&acts, "New chartbook", "win.new-chartbook");
        shortcuts::append(&acts, "Rename chartbook", "win.rename-chartbook");
        shortcuts::append(&acts, "Duplicate chartbook", "win.duplicate-chartbook");
        shortcuts::append(&acts, "Remove chartbook", "win.close-chartbook");
        menu.append_section(None, &acts);
        menu.append_section(None, &self.book_list);
        menu
    }

    /// The actions behind the submenu that the tabs have no use for.
    pub(super) fn wire_chartbook_list(self: &Rc<Self>) {
        // Its state is the chartbook on screen, which checks its row.
        let show = gio::SimpleAction::new_stateful("show-chartbook", Some(glib::VariantTy::STRING), &"0".to_variant());
        let this = Rc::downgrade(self);
        show.connect_activate(move |_, value| {
            let index = value.and_then(|value| value.get::<String>()).and_then(|index| index.parse().ok());
            if let (Some(this), Some(index)) = (this.upgrade(), index) {
                this.activate_book(index);
            }
        });
        self.window.add_action(&show);
    }

    /// Bring the submenu's list up to the chartbooks there are. The only one
    /// has no tab to rename it in, and is not removed.
    pub(super) fn fill_book_list(&self) {
        let count = self.books.borrow().len();
        self.book_list.remove_all();
        for index in 0..count {
            // A menu reads an underscore as the key to press for the row.
            let item = gio::MenuItem::new(Some(&self.book_label(index).replace('_', "__")), None);
            item.set_action_and_target_value(Some("win.show-chartbook"), Some(&index.to_string().to_variant()));
            self.book_list.append_item(&item);
        }
        let action = |name: &str| self.window.lookup_action(name).and_downcast::<gio::SimpleAction>();
        if let Some(show) = action("show-chartbook") {
            show.set_state(&self.active.get().to_string().to_variant());
        }
        for name in ["rename-chartbook", "close-chartbook"] {
            if let Some(action) = action(name) {
                action.set_enabled(count > 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn rows(menu: &gio::Menu) -> Vec<Vec<String>> {
        (0..menu.n_items())
            .map(|at| {
                let section = menu.item_link(at, gio::MENU_LINK_SECTION).expect("a section");
                let label = |n| section.item_attribute_value(n, "label", None).and_then(|label| label.get::<String>()).expect("a label");
                (0..section.n_items()).map(label).collect()
            })
            .collect()
    }

    #[test]
    fn the_chartbooks_submenu_lists_them_and_shows_the_one_picked() {
        crate::ui::on_gtk(|| {
            let _ = adw::init();
            let app = adw::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
            let window = Window::build_with(
                &app,
                &Shared::new(Rc::new(Store::memory().expect("a store"))),
                vec![std::sync::Arc::new(omacharts_engine::providers::Synthetic::frozen(trade::tests::FROZEN_AT))],
            );
            let enabled = |name: &str| window.window.lookup_action(name).expect("the action").is_enabled();
            let menu = window.chartbooks_menu();
            assert_eq!(rows(&menu)[1], ["Chartbook 1"]);
            assert!(!enabled("rename-chartbook") && !enabled("close-chartbook"), "the only one");

            window.duplicate_chartbook();
            window.rename_book(1, "Gap_ups");
            assert_eq!(
                rows(&menu),
                [
                    vec!["New chartbook", "Rename chartbook", "Duplicate chartbook", "Remove chartbook"],
                    vec!["Chartbook 1", "Gap__ups"],
                ]
            );
            assert!(enabled("rename-chartbook") && enabled("close-chartbook"));
            let checked = || {
                let state = window.window.lookup_action("show-chartbook").and_then(|action| action.state());
                state.and_then(|state| state.get::<String>()).expect("a state")
            };
            assert_eq!(checked(), "1");
            WidgetExt::activate_action(&window.window, "win.show-chartbook", Some(&"0".to_variant())).expect("the action");
            assert_eq!((window.active.get(), checked().as_str()), (0, "0"));
        });
    }
}
