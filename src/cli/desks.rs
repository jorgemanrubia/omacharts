//! `omacharts desks`: the desks of a window, listed, opened, renamed, put in
//! order, shown and closed.
//!
//! Each is what its tab does. The window the command acts on makes the
//! change itself when it is open; with none open it is made to what is
//! written down, and the next launch opens on it.

use serde_json::{json, Value};

use super::exec::{arg, required, said, wrap_list};
use super::{charts, Fault, Live, EXIT_REFUSED};
use crate::desks::{self, Desk, Id};
use crate::store::Store;
use crate::windows::{self, NotFound};

pub fn run(store: &Store, verb: &str, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    let window = charts::target(store);
    let entry = || windows::entry(store, window).ok_or_else(|| Fault::not_found(format!("no window {window}; open the app once")));
    if verb == "list" {
        return list(&entry()?, as_json);
    }
    let named = |of: Id| -> Result<Desk, Fault> {
        desks::list(&entry()?).into_iter().find(|desk| desk.id == of).ok_or_else(|| Fault::not_found(format!("no desk {of}")))
    };
    let picked = || -> Result<Id, Fault> { pick(&entry()?, required(m, "DESK")?) };
    match verb {
        "new" => {
            let was = desks::on_screen(&entry()?);
            let from = named(was)?;
            let name = arg(m, "NAME").map(String::from);
            let mut id = was;
            change(store, live, window, &mut |entry| {
                id = desks::add_copy(entry);
                if let Some(name) = &name {
                    desks::rename(entry, id, Some(name));
                }
                desks::switch(entry, id)
            });
            let made = named(id)?;
            said(
                as_json,
                json!({"id": made.id, "title": made.title, "copied": from.id}),
                format!("opened desk {} {:?}, a copy of {:?}", made.id, made.title, from.title),
            )
        }
        "show" => {
            let id = picked()?;
            change(store, live, window, &mut |entry| desks::switch(entry, id));
            let desk = named(id)?;
            said(as_json, json!({"id": id, "title": desk.title, "shown": true}), format!("showing desk {id} {:?}", desk.title))
        }
        "rename" => {
            let id = picked()?;
            let name = arg(m, "NAME").map(String::from);
            change(store, live, window, &mut |entry| desks::rename(entry, id, name.as_deref()));
            let desk = named(id)?;
            let text = match desk.custom {
                true => format!("desk {id} is called {:?}", desk.title),
                false => format!("desk {id} is called {:?}, after its symbol", desk.title),
            };
            said(as_json, json!({"id": id, "title": desk.title, "custom": desk.custom}), text)
        }
        "move" => {
            let id = picked()?;
            let to = required(m, "POSITION")?
                .parse::<usize>()
                .ok()
                .and_then(|place| place.checked_sub(1))
                .ok_or_else(|| Fault::usage("a position is a number from 1, the first tab".to_string()))?;
            change(store, live, window, &mut |entry| desks::reorder(entry, id, to));
            let all = desks::list(&entry()?);
            let at = all.iter().position(|desk| desk.id == id).unwrap_or(0) + 1;
            said(as_json, json!({"id": id, "position": at}), format!("desk {id} is tab {at} of {}", all.len()))
        }
        "close" => {
            let id = picked()?;
            let desk = named(id)?;
            if !change(store, live, window, &mut |entry| desks::remove(entry, id)) {
                return Err(Fault::new(EXIT_REFUSED, format!("{:?} is the window's only desk, and there is always one", desk.title)));
            }
            said(as_json, json!({"id": id, "closed": true}), format!("closed desk {id} {:?} and its chartbooks", desk.title))
        }
        _ => Err(Fault::usage(format!("no such command: desks {verb}"))),
    }
}

/// Have the window change its desks, or with none open, change them where
/// they are written down. Whether anything changed.
fn change(store: &Store, live: Option<&dyn Live>, window: windows::Id, change: &mut dyn FnMut(&mut Value) -> bool) -> bool {
    match live {
        Some(live) => live.change_desks(change),
        None => {
            let mut changed = false;
            windows::update(store, window, |entry| changed = change(entry));
            changed
        }
    }
}

fn pick(window: &Value, selector: &str) -> Result<Id, Fault> {
    desks::pick(window, selector).map_err(|why| match why {
        NotFound::None => Fault::not_found(format!("no desk is called {selector:?}; `omacharts desks` lists them")),
        NotFound::Several(several) => Fault::ambiguous(
            format!(
                "{} desks are called {selector:?}: {}; name one by its id",
                several.len(),
                several.iter().map(|desk| format!("id {}", desk.id)).collect::<Vec<_>>().join(" and ")
            ),
        ),
    })
}

fn list(window: &Value, as_json: bool) -> Result<String, Fault> {
    let all = desks::list(window);
    if as_json {
        let rows = all
            .iter()
            .map(|desk| {
                json!({
                    "id": desk.id,
                    "title": desk.title,
                    "custom": desk.custom,
                    "symbol": desk.symbol.as_ref().map(|(symbol, _)| symbol),
                    "suffix": desk.symbol.as_ref().and_then(|(_, suffix)| suffix.as_ref()),
                    "chartbooks": desk.chartbooks,
                    "shown": desk.on_screen,
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("desks", rows));
    }
    let wide = all.iter().map(|desk| desk.title.chars().count()).max().unwrap_or(0);
    Ok(all
        .iter()
        .map(|desk| {
            let symbol = desk.symbol.as_ref().map(|(symbol, suffix)| windows::spell(symbol, suffix.as_deref())).unwrap_or_default();
            format!(
                "{} {:>3}  {:<wide$}  {symbol:<8} {} {}\n",
                if desk.on_screen { "*" } else { " " },
                desk.id,
                desk.title,
                desk.chartbooks,
                if desk.chartbooks == 1 { "chartbook" } else { "chartbooks" },
            )
        })
        .collect())
}
