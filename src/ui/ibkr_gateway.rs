//! The dialogs Interactive Brokers is set up in, as a trading login and as
//! a data feed: where TWS or IB Gateway listens, asked as it is typed
//! whether it is there.
//!
//! There is no user and no password: the gateway is signed in to IB in its
//! own window, and which account it is, paper or not, is what it says.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use omacharts_engine::providers::ibkr::{self as feed, setup};
use omacharts_engine::providers::Saved;

use crate::trading::{self, Login, Typed};

const DONE: &str = "done";
const CANCEL: &str = "cancel";

/// What lets a program in, in IB's own words.
const STEPS: &[(&str, &str)] = &[
    ("In TWS or IB Gateway", "Configure → Settings → API → Settings"),
    ("Enable ActiveX and Socket Clients", "On, in TWS"),
    ("Read-Only API", "Off, to place orders"),
    ("Socket port", "the port above"),
];

/// Host, port and what is there now, over a button named `done`.
struct Form {
    dialog: adw::AlertDialog,
    host: adw::EntryRow,
    port: adw::EntryRow,
}

impl Form {
    fn values(&self) -> [(&'static str, String); 2] {
        let or = |text: glib::GString, fallback: String| match text.trim() {
            "" => fallback,
            text => text.to_string(),
        };
        [
            (setup::HOST, or(self.host.text(), setup::DEFAULT_HOST.to_string())),
            (setup::PORT, or(self.port.text(), setup::DEFAULT_PORT.to_string())),
        ]
    }
}

fn form<'a>(title: &str, done: &str, known: impl Fn(&str) -> Option<&'a str>) -> Form {
    let dialog = adw::AlertDialog::new(Some(title), None);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);

    let host = adw::EntryRow::new();
    host.set_title("Host");
    host.set_text(known(setup::HOST).unwrap_or(setup::DEFAULT_HOST));
    list.append(&host);

    let port = adw::EntryRow::new();
    port.set_title("Port");
    port.set_input_purpose(gtk::InputPurpose::Digits);
    port.set_text(known(setup::PORT).unwrap_or(&setup::DEFAULT_PORT.to_string()));
    list.append(&port);

    let gateway = adw::ActionRow::new();
    gateway.set_use_markup(false);
    gateway.add_css_class("property");
    list.append(&gateway);

    let steps = adw::ExpanderRow::new();
    steps.set_title("Let programs in");
    for (setting, value) in STEPS {
        let row = adw::ActionRow::new();
        row.set_use_markup(false);
        row.set_title(setting);
        row.set_subtitle(value);
        row.add_css_class("property");
        steps.add_row(&row);
    }
    list.append(&steps);

    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[(CANCEL, "Cancel"), (DONE, done)]);
    dialog.set_response_appearance(DONE, adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some(DONE));
    dialog.set_close_response(CANCEL);

    // Asked on a thread whenever the host or the port changes, and only the
    // latest answer shown. A gateway that is not up is no reason not to go
    // on: it is signed in to when it is. A port that is no port is.
    let asked = Rc::new(Cell::new(0u64));
    let ask_gateway = {
        let (dialog, host, port) = (dialog.downgrade(), host.downgrade(), port.downgrade());
        move || {
            let (Some(dialog), Some(host), Some(port)) = (dialog.upgrade(), host.upgrade(), port.upgrade()) else { return };
            let ask = asked.get() + 1;
            asked.set(ask);
            let typed = port.text();
            let valid = typed.trim().is_empty() || typed.trim().parse::<u16>().is_ok_and(|port| port > 0);
            dialog.set_response_enabled(DONE, valid);
            if !valid {
                gateway.set_title("Not a port");
                gateway.add_css_class("error");
                return;
            }
            let (at, to) = (host.text(), typed);
            let endpoint = setup::endpoint_of(|key| Some(if key == setup::HOST { at.as_str() } else { to.as_str() }));
            gateway.remove_css_class("error");
            gateway.set_title("Asking…");
            let (tell, heard) = async_channel::bounded(1);
            let spawned = std::thread::Builder::new().name("omacharts ibkr probe".into()).spawn(move || {
                let _ = tell.send_blocking(setup::listening(&endpoint));
            });
            drop(spawned);
            let (gateway, steps, asked) = (gateway.clone(), steps.clone(), asked.clone());
            glib::spawn_future_local(async move {
                let Ok(found) = heard.recv().await else { return };
                if asked.get() != ask {
                    return;
                }
                steps.set_expanded(found.is_err());
                match found {
                    Ok(words) => gateway.set_title(&words),
                    Err(words) => {
                        gateway.set_title(&words);
                        gateway.add_css_class("error");
                    }
                }
            });
        }
    };
    ask_gateway();
    let again = Rc::new(ask_gateway);
    let on_host = again.clone();
    host.connect_changed(move |_| on_host());
    port.connect_changed(move |_| again());
    Form { dialog, host, port }
}

/// Ask for a trading login over `parent`, a new one or `known` again, and
/// hand it to `signed`. A new one is called Interactive Brokers, numbered
/// apart from the names `taken`.
pub fn ask(parent: &gtk::Widget, known: Option<&Login>, taken: &[String], signed: Box<dyn Fn(Typed)>) {
    let name = known.map_or_else(|| trading::numbered(feed::LISTED.label, taken), |login| login.name.clone());
    let form = form("Trade through Interactive Brokers", "Sign in", |key| known.and_then(|login| login.value(key)));
    let dialog = form.dialog.clone();
    dialog.connect_response(None, move |_, response| {
        if response == DONE {
            signed(Typed {
                service: feed::LISTED.id.to_string(),
                name: name.clone(),
                user: String::new(),
                password: String::new(),
                values: form.values().map(|(key, value)| (key.to_string(), value)).to_vec(),
            });
        }
    });
    dialog.present(Some(parent));
}

/// The feed's dialog, for the Data page, filled in from `known`.
pub fn dialog(known: Saved, done: Box<dyn Fn(Saved)>) -> adw::AlertDialog {
    let form = form("Set up Interactive Brokers", "Set up", |key| known.value(key));
    let dialog = form.dialog.clone();
    dialog.connect_response(None, move |_, response| {
        if response == DONE {
            done(form.values().iter().fold(Saved::default(), |saved, (key, value)| saved.with(key, value)));
        }
    });
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unopened, it is this machine's gateway at IB's port for paper, and
    /// what is typed is what is kept, whether or not anything is there.
    #[test]
    fn a_gateway_is_this_machines_at_4002_unless_typed_otherwise() {
        crate::ui::on_gtk(|| {
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let (dialog, signed) = super::super::opened(ask, None, &["Interactive Brokers"]);
            let row = |title| super::super::row_titled::<adw::EntryRow>(dialog.upcast_ref(), title).expect(title);
            assert_eq!((row("Host").text().as_str(), row("Port").text().as_str()), ("127.0.0.1", "4002"));
            row("Port").set_text("70000");
            assert!(!dialog.is_response_enabled(DONE), "no such port");
            row("Port").set_text(&port.to_string());
            assert!(dialog.is_response_enabled(DONE), "a gateway not up yet can be set up");
            dialog.emit_by_name::<()>("response", &[&DONE]);
            dialog.force_close();
            let typed = signed.borrow();
            let typed = typed.as_ref().expect("signed in");
            assert_eq!((typed.service.as_str(), typed.name.as_str()), ("ibkr", "Interactive Brokers 2"));
            assert_eq!(typed.values, vec![("host".into(), "127.0.0.1".into()), ("port".into(), port.to_string())]);
        });
    }
}
