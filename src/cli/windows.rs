//! `omacharts windows`: the windows, listed, opened, renamed, closed and
//! raised.
//!
//! With the app running, each verb is what its row in the Windows submenu
//! does, done by the window. With nothing running, the windows written down
//! are listed, renamed and forgotten as data, and the two that need a screen
//! — opening a window and raising one — say there is none.

use serde_json::json;

use super::exec::{arg, required, said, wrap_list};
use super::{charts, Fault, Live, WindowInfo, EXIT_REFUSED};
use crate::store::Store;
use crate::windows;

pub fn run(store: &Store, verb: &str, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    match verb {
        "list" => list(store, live, as_json),
        "new" => {
            let live = live.ok_or_else(|| Fault::no_window("window to copy"))?;
            let title = arg(m, "title").map(|title| title.trim()).filter(|title| !title.is_empty());
            let from = live.window_title().unwrap_or_default();
            let made = live.new_window(title)?;
            said(
                as_json,
                json!({"id": made.id, "title": made.title, "copied": live.window_id()}),
                format!("opened window {} {:?}, a copy of {from:?}", made.id, made.title),
            )
        }
        "rename" => {
            let id = pick(store, live, required(m, "WINDOW")?)?;
            let wanted = required(m, "TITLE")?.trim();
            let title = (!wanted.is_empty()).then_some(wanted);
            let now = match live {
                Some(live) => live.rename_window(id, title)?,
                None => {
                    windows::update(store, id, |entry| entry["title"] = json!(title));
                    windows::entry(store, id).map(|entry| windows::title(&entry)).unwrap_or_default()
                }
            };
            let text = match title {
                Some(_) => format!("window {id} is called {now:?}"),
                None => format!("window {id} is named after its focused chart's symbol again, {now:?}"),
            };
            said(as_json, json!({"id": id, "title": now, "custom": title.is_some()}), text)
        }
        "close" => {
            let id = pick(store, live, required(m, "WINDOW")?)?;
            // The last window open closing is a quit, which keeps it.
            if let Some(live) = live.filter(|live| live.window_count() < 2) {
                live.close_window(id)?;
                return said(
                    as_json,
                    json!({"id": id, "closed": true, "kept": true}),
                    format!("closed window {id}, the last one, which quits; it opens again next launch"),
                );
            }
            match live {
                Some(live) => live.close_window(id)?,
                None => {
                    // There is always a window to open: forgetting the last
                    // would leave the next launch a new one in its place.
                    if windows::entries(store).len() < 2 {
                        return Err(Fault::new(
                            EXIT_REFUSED,
                            format!("window {id} is the only window, and there is always one to open"),
                        ));
                    }
                    windows::remove(store, id);
                }
            }
            said(as_json, json!({"id": id, "closed": true}), format!("closed window {id}; it does not come back next launch"))
        }
        "focus" => {
            let live = live.ok_or_else(|| Fault::no_window("window to raise"))?;
            let id = pick(store, Some(live), required(m, "WINDOW")?)?;
            live.focus_window(id)?;
            let title = live.windows().into_iter().find(|window| window.id == id).map(|window| window.title).unwrap_or_default();
            said(as_json, json!({"id": id, "title": title, "focused": true}), format!("raised window {id} {title:?}"))
        }
        _ => Err(Fault::usage(format!("no such command: windows {verb}"))),
    }
}

/// The window `selector` names: among those open, or with none open, among
/// those written down.
fn pick(store: &Store, live: Option<&dyn Live>, selector: &str) -> Result<windows::Id, Fault> {
    let named: Vec<windows::Named> = match live {
        Some(live) => live.windows().into_iter().map(|window| windows::Named { id: window.id, title: window.title }).collect(),
        None => windows::named(store),
    };
    super::pick_window(&named, selector)
}

/// Every window, open or written down.
fn listed(store: &Store, live: Option<&dyn Live>) -> Vec<WindowInfo> {
    if let Some(live) = live {
        return live.windows();
    }
    let last = windows::last_used(store);
    windows::entries(store)
        .iter()
        .filter_map(|entry| {
            let id = entry["id"].as_u64()?;
            let workspace = charts::Workspace::load_of(store, id);
            let chartbook = match workspace.books().is_empty() {
                true => String::new(),
                false => workspace.name_of(workspace.active().min(workspace.books().len() - 1)),
            };
            Some(WindowInfo {
                id,
                title: windows::title(entry),
                custom: windows::custom_title(entry).is_some(),
                chartbook,
                last_used: last == Some(id),
            })
        })
        .collect()
}

fn list(store: &Store, live: Option<&dyn Live>, as_json: bool) -> Result<String, Fault> {
    let all = listed(store, live);
    if as_json {
        let rows = all
            .iter()
            .map(|window| {
                json!({
                    "id": window.id,
                    "title": window.title,
                    "custom": window.custom,
                    "chartbook": window.chartbook,
                    "lastUsed": window.last_used,
                    "open": live.is_some(),
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("windows", rows));
    }
    if all.is_empty() {
        return Ok("no windows yet; open the app once\n".to_string());
    }
    let mut out = match live {
        Some(_) => String::new(),
        None => "nothing is open; these are the windows the next launch opens\n\n".to_string(),
    };
    let wide = all.iter().map(|window| window.title.chars().count()).max().unwrap_or(0);
    for window in &all {
        out.push_str(&format!(
            "{} {:>3}  {:<wide$}  {:<9} {}\n",
            if window.last_used { "*" } else { " " },
            window.id,
            window.title,
            if window.custom { "custom" } else { "automatic" },
            window.chartbook,
        ));
    }
    Ok(out)
}
