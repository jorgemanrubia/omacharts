//! `omacharts windows`: the windows, listed, opened, renamed, closed and
//! raised, and each one's symbol and the charts linked to it.
//!
//! With the app running, each verb is what its row in the Windows submenu
//! does, or a click in the window's sidebar, done by the window. With
//! nothing running, the windows written down are listed, changed and
//! forgotten as data, and the two that need a screen — opening a window and
//! raising one — say there is none.

use serde_json::json;

use super::exec::{required, said, wrap_list};
use super::{charts, Fault, Live, WindowInfo, EXIT_REFUSED};
use crate::links::{self, Chart};
use crate::store::Store;
use crate::windows;

pub fn run(store: &Store, verb: &str, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    match verb {
        "list" => list(store, live, as_json),
        "new" => {
            let live = live.ok_or_else(|| Fault::no_window("window"))?;
            let from = live.window_title().unwrap_or_default();
            let made = live.new_window()?;
            said(
                as_json,
                json!({"id": made.id, "title": made.title, "copied": live.window_id()}),
                format!("opened window {} {:?}, a copy of {from:?}", made.id, made.title),
            )
        }
        "symbol" => symbol(store, m, as_json, live),
        "link" => link(store, m, as_json, live),
        "rename" => rename(store, m, as_json, live),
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
            let live = live.ok_or_else(|| Fault::no_window("window"))?;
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
            let every: Vec<&serde_json::Value> = links::charts(workspace.books()).collect();
            Some(WindowInfo {
                id,
                title: windows::title(entry),
                custom: windows::custom_title(entry).is_some(),
                symbol: workspace.symbol.clone(),
                linked: every.iter().filter(|chart| chart.linked()).count(),
                charts: every.len(),
                chartbook,
                feeds: match entry["feeds"].as_array() {
                    Some(feeds) => feeds.iter().filter_map(|feed| feed.as_str().map(String::from)).collect(),
                    None => crate::feeds::stored_order(store),
                },
                account: entry["trades_with"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| store.setting(crate::trading::DEFAULT_ACCOUNT)),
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
                    "symbol": window.symbol.as_ref().map(|(symbol, _)| symbol),
                    "suffix": window.symbol.as_ref().and_then(|(_, suffix)| suffix.as_ref()),
                    "linked": window.linked,
                    "charts": window.charts,
                    "chartbook": window.chartbook,
                    "feeds": window.feeds,
                    "account": window.account,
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
        let linked = format!("{} of {} linked", window.linked, window.charts);
        let mut row = format!(
            "{} {:>3}  {:<wide$}  {:<16} {}",
            if window.last_used { "*" } else { " " },
            window.id,
            window.title,
            linked,
            window.chartbook,
        );
        if !window.feeds.is_empty() {
            row.push_str(&format!("  feeds {}", window.feeds.join(", ")));
        }
        if let Some(account) = &window.account {
            row.push_str(&format!("  trades in {account}"));
        }
        out.push_str(&row);
        out.push('\n');
    }
    Ok(out)
}

/// `windows symbol SYMBOL [SUFFIX]`: the window's symbol, as a click in its
/// sidebar sets it. Every linked chart in the window shows it, in every
/// chartbook; no other window is touched.
fn symbol(store: &Store, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    let given = super::exec::arg(m, "SUFFIX").map(|suffix| suffix.to_uppercase());
    let index = crate::inventory::everything();
    let (symbol, suffix) = super::exec::listing(&index, required(m, "SYMBOL")?, given);
    let instrument = super::exec::known_or_asked(store, &index, &symbol, suffix.as_deref(), live)?;
    let mut workspace = charts::Workspace::load(store);
    let moved = match live.and_then(|live| live.set_window_symbol(&instrument)) {
        Some(moved) => moved,
        None => {
            let moved = workspace.set_symbol(&symbol, suffix.as_deref());
            workspace.save(store);
            moved
        }
    };
    let spelled = windows::spell(&symbol, suffix.as_deref());
    let window = workspace.window;
    said(
        as_json,
        json!({"window": window, "symbol": symbol, "suffix": suffix, "moved": moved}),
        format!("window {window} is on {spelled}; {moved} linked {} moved to it", if moved == 1 { "chart" } else { "charts" }),
    )
}

/// `windows rename [TITLE]`: the window's own title, as Rename window…
/// gives it, which it is called whatever it charts; empty or left out, it
/// is named after its symbol again.
fn rename(store: &Store, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    let wanted = super::exec::arg(m, "TITLE").map(|title| title.trim()).filter(|title| !title.is_empty());
    let (id, now) = match live {
        Some(live) => {
            let now = live.rename_window(wanted).ok_or_else(|| Fault::no_window("window"))?;
            (live.window_id().unwrap_or_else(|| charts::target(store)), now)
        }
        None => {
            let id = charts::target(store);
            if windows::entry(store, id).is_none() {
                return Err(Fault::not_found(format!("no window {id}; open the app once")));
            }
            windows::update(store, id, |entry| windows::set_custom_title(entry, wanted));
            (id, windows::entry(store, id).map(|entry| windows::title(&entry)).unwrap_or_default())
        }
    };
    let text = match wanted {
        Some(_) => format!("window {id} is called {now:?}"),
        None => format!("window {id} is called {now:?}, after its symbol"),
    };
    said(as_json, json!({"id": id, "title": now, "custom": wanted.is_some()}), text)
}

/// `windows link on|off`: every chart in every chartbook of the window
/// linked, on the focused chart's symbol, which becomes the window's; or
/// unlinked, keeping what it shows.
fn link(store: &Store, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    let linked = super::exec::switched(required(m, "STATE")?)?;
    let mut workspace = charts::Workspace::load(store);
    // The focused chart gives the window its symbol, as linking one chart
    // does, and every other chart takes it.
    let shows = links::focused_symbol(&workspace.value).or_else(|| workspace.symbol.clone());
    let mut changed = 0;
    for chart in links::charts_mut(workspace.books_mut()) {
        if chart.linked() != linked {
            changed += 1;
        }
        links::set_linked(chart, linked);
        if let Some((symbol, suffix)) = shows.as_ref().filter(|_| linked) {
            Chart::take(chart, symbol, suffix.as_deref());
        }
    }
    if linked {
        workspace.symbol = shows.clone();
    }
    workspace.save(store);
    if let Some(live) = live {
        live.reload_workspace();
    }
    let window = workspace.window;
    let text = match (linked, &shows) {
        (true, Some((symbol, suffix))) => format!(
            "every chart in window {window} is linked, showing {}; {changed} changed",
            windows::spell(symbol, suffix.as_deref())
        ),
        (true, None) => format!("every chart in window {window} is linked; {changed} changed"),
        (false, _) => format!("every chart in window {window} is unlinked and keeps what it shows; {changed} changed"),
    };
    said(as_json, json!({"window": window, "linked": linked, "changed": changed}), text)
}
