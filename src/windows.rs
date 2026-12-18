//! The windows, as they are written down.
//!
//! One setting, `windows`, holds every window that was open when the app
//! last quit, in the order they were opened: each one's chartbooks, its
//! title when it has one of its own, which of the rail, the drawing tools
//! and the trading panel it was showing, the feeds it charts from and the
//! account it trades in.
//!
//! ```text
//! windows: [
//!   { id: 1, title: null, workspace: { books: [...], active: 0 } },
//!   { id: 2, title: "Metals", workspace: { ... } }
//! ]
//! ```
//!
//! Edited as [`serde_json::Value`], by the window and by the command line
//! alike, for the reason `crate::cli::charts` gives: a field this build does
//! not know about is somebody's, and must not be dropped by being read.
//!
//! Before there were several windows, the one window's chartbooks were the
//! `workspace` setting. With no `windows` written yet, that is read as
//! window 1, with no title of its own, and the first save writes the list.
//! The old row is left where it is, for an older build to read.

use serde_json::{json, Value};

use crate::store::Store;

/// Where the list is kept.
pub const SETTING: &str = "windows";

/// The window used last, by id: the one a command acts on when no window is
/// open to say so, and the one `omacharts windows` marks.
pub const LAST_USED: &str = "last_window";

/// Where the one window's chartbooks were kept before there were several.
pub const LEGACY: &str = "workspace";

/// A window's id: stable for as long as the window exists, and never handed
/// to another while it does. Not the number the app tells a window's charts
/// apart by in its feeds, which is only good for one run.
pub type Id = u64;

/// What a window is called with no title of its own and no chart showing
/// anything to name it after.
pub const UNTITLED: &str = "Omacharts";

/// Every window written down, in the order they were opened.
///
/// A list that cannot be read is no windows at all, which is what a
/// workspace nobody could read always was: the app opens one new window,
/// and that window's first save writes over it.
pub fn entries(store: &Store) -> Vec<Value> {
    match store.setting(SETTING) {
        Some(json) => match serde_json::from_str::<Value>(&json) {
            Ok(Value::Array(all)) => all,
            _ => Vec::new(),
        }
        .into_iter()
            .filter(|entry| entry["id"].as_u64().is_some())
            .collect(),
        None => legacy(store).into_iter().collect(),
    }
}

/// The one window of the builds before there were several, as window 1.
fn legacy(store: &Store) -> Option<Value> {
    let json = store.setting(LEGACY)?;
    let workspace = serde_json::from_str::<Value>(&json).unwrap_or(Value::Null);
    Some(json!({ "id": 1, "title": null, "workspace": workspace }))
}

/// Write the whole list down.
pub fn save_entries(store: &Store, entries: &[Value]) {
    store.set_setting(SETTING, &Value::Array(entries.to_vec()).to_string());
}

/// The window with this id, as written down.
pub fn entry(store: &Store, id: Id) -> Option<Value> {
    entries(store).into_iter().find(|entry| entry["id"].as_u64() == Some(id))
}

/// Change the window with this id, adding it at the end when it is not
/// written down yet.
pub fn update(store: &Store, id: Id, change: impl FnOnce(&mut Value)) {
    let mut all = entries(store);
    let at = match all.iter().position(|entry| entry["id"].as_u64() == Some(id)) {
        Some(at) => at,
        None => {
            all.push(json!({ "id": id, "title": null, "workspace": null }));
            all.len() - 1
        }
    };
    if let Some(entry) = all.get_mut(at) {
        change(entry);
        // Whatever the change did, the id stays the one it was written under.
        entry["id"] = json!(id);
    }
    save_entries(store, &all);
}

/// Forget the window with this id.
pub fn remove(store: &Store, id: Id) {
    let mut all = entries(store);
    let before = all.len();
    all.retain(|entry| entry["id"].as_u64() != Some(id));
    if all.len() != before {
        save_entries(store, &all);
    }
    if last_used_stored(store) == Some(id) {
        store.remove_setting(LAST_USED);
    }
}

/// An id no window written down has, nor any of `open`.
pub fn next_id(store: &Store, open: &[Id]) -> Id {
    entries(store)
        .iter()
        .filter_map(|entry| entry["id"].as_u64())
        .chain(open.iter().copied())
        .max()
        .unwrap_or(0)
        + 1
}

fn last_used_stored(store: &Store) -> Option<Id> {
    store.setting(LAST_USED).and_then(|id| id.trim().parse().ok())
}

/// The window used last, among those written down: the one remembered, or
/// the last opened when that one has gone. `None` with no windows at all.
pub fn last_used(store: &Store) -> Option<Id> {
    last_used_of(store, &entries(store))
}

/// [`last_used`], among entries already read.
pub fn last_used_of(store: &Store, all: &[Value]) -> Option<Id> {
    let mut ids = all.iter().filter_map(|entry| entry["id"].as_u64());
    // One window is the one used last without asking the store.
    if all.len() < 2 {
        return ids.next();
    }
    match last_used_stored(store) {
        Some(id) if ids.clone().any(|known| known == id) => Some(id),
        _ => ids.next_back(),
    }
}

/// Remember `id` as the window used last.
pub fn set_last_used(store: &Store, id: Id) {
    if last_used_stored(store) != Some(id) {
        store.set_setting(LAST_USED, &id.to_string());
    }
}

/// The window's chartbooks as JSON, as the window and the command line read
/// them: nothing for a window that has none written down yet.
pub fn workspace_json(store: &Store, id: Id) -> Option<String> {
    entry(store, id).map(|entry| entry["workspace"].clone()).filter(|value| !value.is_null()).map(|value| value.to_string())
}

/// Write the window's chartbooks down.
pub fn set_workspace(store: &Store, id: Id, workspace: Value) {
    update(store, id, |entry| entry["workspace"] = workspace);
}

/// The first window's chartbooks as JSON, for a test with one window.
#[cfg(test)]
pub fn first_workspace(store: &Store) -> Option<String> {
    let id = entries(store).first().and_then(|entry| entry["id"].as_u64())?;
    workspace_json(store, id)
}

/// Write the first window's chartbooks, for a test with one window: window
/// 1 when none is written down yet.
#[cfg(test)]
pub fn set_first_workspace(store: &Store, json: &str) {
    let id = entries(store).first().and_then(|entry| entry["id"].as_u64()).unwrap_or(1);
    set_workspace(store, id, serde_json::from_str(json).unwrap_or(Value::Null));
}

/// The title a window was given, if it was given one.
pub fn custom_title(entry: &Value) -> Option<String> {
    entry["title"].as_str().map(str::trim).filter(|title| !title.is_empty()).map(String::from)
}

/// What a window with no title of its own is called: the symbol of the
/// focused chart in the chartbook it shows, as the chart's header writes it.
pub fn automatic_title(entry: &Value) -> String {
    let workspace = &entry["workspace"];
    // A workspace from before chartbooks is one book at the top level.
    let book = match workspace["books"].as_array() {
        Some(books) => {
            let active = workspace["active"].as_u64().unwrap_or(0) as usize;
            books.get(active.min(books.len().saturating_sub(1))).cloned().unwrap_or(Value::Null)
        }
        None => workspace.clone(),
    };
    let panes = book["panes"].as_array().cloned().unwrap_or_default();
    let focused = book["focused"].as_u64();
    let pane = panes.iter().find(|pane| pane["id"].as_u64() == focused).or_else(|| panes.first());
    pane.and_then(|pane| {
        let symbol = pane["symbol"].as_str().filter(|symbol| !symbol.is_empty())?;
        Some(spell(symbol, pane["suffix"].as_str()))
    })
    .unwrap_or_else(|| UNTITLED.to_string())
}

/// A symbol as a chart's header writes it: with its venue after a dot.
pub fn spell(symbol: &str, suffix: Option<&str>) -> String {
    match suffix.filter(|suffix| !suffix.is_empty()) {
        Some(suffix) => format!("{symbol}.{suffix}"),
        None => symbol.to_string(),
    }
}

/// What a window is called: its own title, or the automatic one.
pub fn title(entry: &Value) -> String {
    custom_title(entry).unwrap_or_else(|| automatic_title(entry))
}

/// A window, as somebody picking one by name or id sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub id: Id,
    pub title: String,
}

/// Why no window answered to a name.
#[derive(Debug, PartialEq)]
pub enum NotFound {
    /// No window has that name or id.
    None,
    /// More than one window is called that: each of them.
    Several(Vec<Named>),
}

/// The window `selector` names, among `windows`: an id, `id:N`, or a title,
/// in any case. An id wins over a title that happens to be a number.
pub fn pick(windows: &[Named], selector: &str) -> Result<Id, NotFound> {
    let wanted = selector.trim();
    let as_id = wanted.strip_prefix("id:").unwrap_or(wanted).parse::<Id>().ok();
    if let Some(id) = as_id.filter(|id| windows.iter().any(|window| window.id == *id)) {
        return Ok(id);
    }
    let named: Vec<&Named> =
        windows.iter().filter(|window| window.title.to_lowercase() == wanted.to_lowercase()).collect();
    match named.as_slice() {
        [one] => Ok(one.id),
        [] => Err(NotFound::None),
        many => Err(NotFound::Several(many.iter().map(|window| (*window).clone()).collect())),
    }
}

/// Every window written down, by id and title.
pub fn named(store: &Store) -> Vec<Named> {
    entries(store)
        .iter()
        .filter_map(|entry| Some(Named { id: entry["id"].as_u64()?, title: title(entry) }))
        .collect()
}

/// What the window's own `key` says, or for a window written before it
/// had one, the setting that held it for every window then.
pub fn flag(store: &Store, entry: Option<&Value>, key: &str, default: bool) -> bool {
    entry.and_then(|entry| entry[key].as_bool()).unwrap_or_else(|| store.setting_bool(key, default))
}

/// Window `id` charts from the feed order now stored, which was chosen for
/// it, and every other window that followed the order keeps `was`, the one
/// it charted from: a window's feeds change only in that window.
pub fn follow_stored_feeds(store: &Store, id: Id, was: &[String]) {
    let mut all = entries(store);
    if all.is_empty() {
        return;
    }
    let moved = crate::feeds::stored_order(store) != was;
    for entry in &mut all {
        if entry["id"].as_u64() == Some(id) {
            entry["feeds"] = Value::Null;
        } else if moved && entry["feeds"].is_null() {
            entry["feeds"] = json!(was);
        }
    }
    save_entries(store, &all);
}

/// Window `id` trades in `account`, by its key, which is the default for new
/// windows now too; every other window that traded in the default keeps the
/// account it traded in.
pub fn choose_account(store: &Store, id: Id, account: &str) {
    let was = store.setting(crate::trading::DEFAULT_ACCOUNT);
    let mut all = entries(store);
    for entry in &mut all {
        if entry["id"].as_u64() == Some(id) {
            entry["trades_with"] = Value::Null;
        } else if entry["trades_with"].is_null() && was.as_deref().is_some_and(|was| was != account) {
            entry["trades_with"] = json!(was);
        }
    }
    if !all.is_empty() {
        save_entries(store, &all);
    }
    crate::trading::set_default_account(store, account);
}

/// Every link group a chart or a rail uses, in any window written down.
pub fn groups_in_use(store: &Store) -> Vec<omacharts_engine::LinkGroup> {
    use crate::links::Chart;
    let mut charts = Vec::new();
    let mut rails = Vec::new();
    for entry in entries(store) {
        let books = books_of(&entry["workspace"]);
        charts.extend(crate::links::charts(&books).map(|(rail, chart)| chart.group_in(rail)));
        rails.extend(books.iter().filter(|book| book.is_object()).map(crate::links::rail_of));
    }
    crate::links::in_use(charts, rails)
}

/// A stored workspace's chartbooks: its `books`, or for one written before
/// chartbooks, the one book it is.
fn books_of(workspace: &Value) -> Vec<Value> {
    match workspace["books"].as_array() {
        Some(books) => books.clone(),
        None if workspace.is_object() => vec![workspace.clone()],
        None => Vec::new(),
    }
}

/// Put a copy's charts and rails on groups of their own: each group they
/// are in becomes the next one nobody in `used` is on, the same one for
/// every chart and rail that was in it, so what moved together still does,
/// and never with what it was copied from. Out of groups, the rest are
/// Unlinked. A chart on Watchlist stays there, in the group its rail is
/// given. How many charts, and how many rails, were left unlinked for want
/// of a group.
pub fn regroup(workspace: &mut Value, used: &[omacharts_engine::LinkGroup]) -> (usize, usize) {
    use crate::links::Chart;
    use omacharts_engine::LinkGroup;
    let mut free = omacharts_engine::link::ALL.iter().copied().filter(|group| group.is_linked() && !used.contains(group));
    let mut given: Vec<(LinkGroup, LinkGroup)> = Vec::new();
    let mut regrouped = |was: LinkGroup| -> LinkGroup {
        if !was.is_linked() {
            return was;
        }
        match given.iter().find(|(from, _)| *from == was) {
            Some((_, to)) => *to,
            None => {
                let to = free.next().unwrap_or(LinkGroup::Unlinked);
                given.push((was, to));
                to
            }
        }
    };
    let (mut charts, mut rails) = (0, 0);
    let books: Vec<&mut Value> = match workspace.get("books").is_some() {
        true => match workspace["books"].as_array_mut() {
            Some(books) => books.iter_mut().collect(),
            None => Vec::new(),
        },
        false => vec![workspace],
    };
    for book in books {
        if !book.is_object() {
            continue;
        }
        // The rail first: the group a chartbook's clicks move is the one
        // its charts are named after, and it keeps the lowest free group.
        let was = crate::links::rail_of(book);
        let rail = regrouped(was);
        rails += usize::from(was.is_linked() && !rail.is_linked());
        crate::links::set_rail(book, rail);
        let Some(panes) = book.get_mut("panes").and_then(Value::as_array_mut) else { continue };
        // A chart on Watchlist stays on it: it follows the rail, which has
        // just been given its group.
        for pane in panes.iter_mut().filter(|pane| !pane.link().is_watchlist()) {
            let was = pane.group_in(was);
            let now = regrouped(was);
            charts += usize::from(was.is_linked() && !now.is_linked());
            pane["link"] = json!(now.number());
        }
    }
    (charts, rails)
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacharts_engine::LinkGroup;

    fn store() -> Store {
        Store::memory().expect("a store")
    }

    #[test]
    fn the_one_workspace_of_before_is_window_one() {
        let store = store();
        assert!(entries(&store).is_empty(), "nothing written, no windows");
        store.set_setting(LEGACY, r#"{"books":[{"name":"Macro","layout":{"leaf":1},"focused":1,"panes":[{"id":1,"symbol":"ES"}]}],"active":0}"#);
        let all = entries(&store);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0]["id"], 1);
        assert!(custom_title(&all[0]).is_none());
        assert_eq!(title(&all[0]), "ES");
        assert_eq!(last_used(&store), Some(1));

        // Written once, the list is what is read, and the old row is left
        // for an older build.
        update(&store, 1, |entry| entry["title"] = json!("Macro"));
        assert!(store.setting(SETTING).is_some());
        assert!(store.setting(LEGACY).is_some());
        assert_eq!(title(&entry(&store, 1).unwrap()), "Macro");
    }

    #[test]
    fn a_list_nobody_can_read_is_no_windows() {
        let store = store();
        store.set_setting(LEGACY, r#"{"books":[]}"#);
        store.set_setting(SETTING, "not json");
        assert!(entries(&store).is_empty());
        assert_eq!(last_used(&store), None);
    }

    #[test]
    fn ids_are_never_reused_while_a_window_has_one() {
        let store = store();
        update(&store, 1, |_| {});
        update(&store, 2, |_| {});
        assert_eq!(next_id(&store, &[]), 3);
        assert_eq!(next_id(&store, &[7]), 8, "an open window not written yet counts");
        remove(&store, 1);
        assert_eq!(next_id(&store, &[]), 3);
        assert_eq!(entries(&store).len(), 1);
    }

    #[test]
    fn the_last_used_is_remembered_and_falls_back_to_the_last_opened() {
        let store = store();
        update(&store, 1, |_| {});
        update(&store, 2, |_| {});
        assert_eq!(last_used(&store), Some(2));
        set_last_used(&store, 1);
        assert_eq!(last_used(&store), Some(1));
        remove(&store, 1);
        assert_eq!(last_used(&store), Some(2));
    }

    #[test]
    fn the_automatic_title_is_the_focused_chart_in_the_book_showing() {
        let entry = json!({"id": 1, "workspace": {"active": 1, "books": [
            {"focused": 1, "panes": [{"id": 1, "symbol": "ES"}]},
            {"focused": 3, "panes": [{"id": 2, "symbol": "NQ"}, {"id": 3, "symbol": "BMW", "suffix": "DE"}]}
        ]}});
        assert_eq!(automatic_title(&entry), "BMW.DE");
        assert_eq!(automatic_title(&json!({"id": 1, "workspace": null})), UNTITLED);
        let named = json!({"id": 1, "title": "  ", "workspace": entry["workspace"]});
        assert_eq!(title(&named), "BMW.DE", "a blank title is no title");
    }

    #[test]
    fn a_window_is_picked_by_id_or_by_a_title_only_it_has() {
        let windows = vec![
            Named { id: 1, title: "ES".into() },
            Named { id: 2, title: "NQ".into() },
            Named { id: 3, title: "es".into() },
        ];
        assert_eq!(pick(&windows, "2"), Ok(2));
        assert_eq!(pick(&windows, "id:3"), Ok(3));
        assert_eq!(pick(&windows, "nq"), Ok(2));
        assert_eq!(pick(&windows, "GC"), Err(NotFound::None));
        assert!(matches!(pick(&windows, "ES"), Err(NotFound::Several(both)) if both.len() == 2));
    }

    #[test]
    fn a_copy_moves_together_on_groups_nobody_uses() {
        let mut workspace = json!({"books": [
            {"rail_link": 1, "panes": [{"id": 1, "link": 1}, {"id": 2, "link": 1}, {"id": 3, "link": 0}]},
            {"rail_link": 0, "panes": [{"id": 4, "link": 3}, {"id": 5, "link": 1}]}
        ]});
        let used = [LinkGroup::Group(1), LinkGroup::Group(2), LinkGroup::Group(3)];
        assert_eq!(regroup(&mut workspace, &used), (0, 0));
        let links: Vec<u64> = crate::links::charts(workspace["books"].as_array().unwrap())
            .map(|(_, pane)| pane["link"].as_u64().unwrap())
            .collect();
        assert_eq!(links, [4, 4, 0, 5, 4], "group 1 is 4 everywhere, group 3 is 5");
        let rails: Vec<u64> = workspace["books"].as_array().unwrap().iter().map(|book| book["rail_link"].as_u64().unwrap()).collect();
        assert_eq!(rails, [4, 0], "the rail moves with its charts, and one on none stays on none");
    }

    /// A rail counts as using its group, so a copy never lands on a group
    /// only a rail drives; one written before rails had groups is on
    /// Group 1.
    #[test]
    fn the_groups_in_use_count_every_rail_in_every_window() {
        let store = store();
        update(&store, 1, |entry| entry["workspace"] = json!({"books": [{"rail_link": 4, "panes": [{"id": 1, "link": 2}]}], "active": 0}));
        update(&store, 2, |entry| entry["workspace"] = json!({"books": [{"panes": [{"id": 1, "link": 0}]}], "active": 0}));
        assert_eq!(groups_in_use(&store), [LinkGroup::Group(1), LinkGroup::Group(2), LinkGroup::Group(4)]);
    }

    #[test]
    fn out_of_groups_the_rest_of_a_copy_is_unlinked() {
        let mut workspace = json!({"books": [{"rail_link": 2, "panes": [{"id": 1, "link": 1}, {"id": 2, "link": 2}, {"id": 3, "link": 2}]}]});
        let used: Vec<LinkGroup> = (1..=9).map(LinkGroup::Group).collect();
        assert_eq!(regroup(&mut workspace, &used), (1, 0), "group 1's chart");
        assert_eq!(workspace["books"][0]["rail_link"], 10, "the rail's group goes first");
        let links: Vec<u64> = workspace["books"][0]["panes"].as_array().unwrap().iter().map(|p| p["link"].as_u64().unwrap()).collect();
        assert_eq!(links, [0, 10, 10]);
        let used: Vec<LinkGroup> = (1..=10).map(LinkGroup::Group).collect();
        let mut workspace = json!({"books": [{"rail_link": 3, "panes": [{"id": 1, "link": 3}]}]});
        assert_eq!(regroup(&mut workspace, &used), (1, 1), "none left at all");
    }
}
