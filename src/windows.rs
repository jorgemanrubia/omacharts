//! The windows, as they are written down.
//!
//! One setting, `windows`, holds every window that was open when the app
//! last quit, in the order they were opened: each one's chartbooks, its
//! symbol, which of the rail, the drawing tools and the trading panel it was
//! showing, the feeds it charts from, the account it trades in, and its
//! title when somebody gave it one.
//!
//! ```text
//! windows: [
//!   { id: 1, symbol: "ES", suffix: null, workspace: { books: [...], active: 0 } },
//!   { id: 2, symbol: "GC", suffix: null, title: "Metals", workspace: { ... } }
//! ]
//! ```
//!
//! The symbol is the window's: every linked chart in it shows it (see
//! [`crate::links`]), and it is the window's title unless the window was
//! given one of its own.
//!
//! A window with several desks keeps the ones not on screen in its entry
//! too: see [`crate::desks`].
//!
//! Edited as [`serde_json::Value`], by the window and by the command line
//! alike, for the reason `crate::cli::charts` gives: a field this build does
//! not know about is somebody's, and must not be dropped by being read.
//!
//! Before there were several windows, the one window's chartbooks were the
//! `workspace` setting. With no `windows` written yet, that is read as
//! window 1, and the first save writes the list.
//! The old row is left where it is, for an older build to read.

use serde_json::{json, Value};

use crate::links::Shown;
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

/// What a window is called with no symbol to name it after.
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
    Some(json!({ "id": 1, "workspace": workspace }))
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
            all.push(json!({ "id": id, "workspace": null }));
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

/// The window's symbol: the one written down with it, or for a window
/// written before it had one, the one it starts on (see
/// [`crate::links::starting_symbol`]).
pub fn symbol(entry: &Value) -> Option<Shown> {
    match entry["symbol"].as_str().filter(|symbol| !symbol.is_empty()) {
        Some(symbol) => Some((symbol.to_string(), entry["suffix"].as_str().map(String::from))),
        None => crate::links::starting_symbol(&entry["workspace"]),
    }
}

/// Write the window's symbol into its entry, or none.
pub fn set_symbol(entry: &mut Value, shown: Option<&Shown>) {
    entry["symbol"] = json!(shown.map(|(symbol, _)| symbol));
    entry["suffix"] = json!(shown.and_then(|(_, suffix)| suffix.as_ref()));
}

/// A symbol as a chart's header writes it: with its venue after a dot.
pub fn spell(symbol: &str, suffix: Option<&str>) -> String {
    match suffix.filter(|suffix| !suffix.is_empty()) {
        Some(suffix) => format!("{symbol}.{suffix}"),
        None => symbol.to_string(),
    }
}

/// The title somebody gave the window, if any.
pub fn custom_title(entry: &Value) -> Option<String> {
    entry["title"].as_str().map(str::trim).filter(|title| !title.is_empty()).map(String::from)
}

/// Give the window `title` as its own, or with `None` (or nothing but
/// spaces) none: only a title somebody gave is written down, never the
/// symbol one.
pub fn set_custom_title(entry: &mut Value, title: Option<&str>) {
    match title.map(str::trim).filter(|title| !title.is_empty()) {
        Some(title) => entry["title"] = json!(title),
        None => {
            if let Some(fields) = entry.as_object_mut() {
                fields.remove("title");
            }
        }
    }
}

/// What a window is called: the title somebody gave it, or else the name
/// of the desk on screen when that was given one, or else its symbol as a
/// chart's header writes it, or with no chart in it linked, its focused
/// chart's.
pub fn title(entry: &Value) -> String {
    custom_title(entry).or_else(|| crate::desks::name(entry)).unwrap_or_else(|| symbol_title(entry))
}

/// What a window with no title of its own is called: its symbol, or with
/// no chart in it linked, its focused chart's.
pub fn symbol_title(entry: &Value) -> String {
    // As the open window titles itself: with nothing linked, the focused
    // chart's symbol.
    let workspace = &entry["workspace"];
    let books: &[Value] = match workspace["books"].as_array() {
        Some(books) => books,
        None => std::slice::from_ref(workspace),
    };
    let any_linked = crate::links::charts(books).any(|chart| crate::links::Chart::linked(chart));
    let shown = match any_linked {
        false => crate::links::focused_symbol(workspace).or_else(|| symbol(entry)),
        true => symbol(entry),
    };
    match shown {
        Some((symbol, suffix)) => spell(&symbol, suffix.as_deref()),
        None => UNTITLED.to_string(),
    }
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

/// The data feeds a window or a desk, `held` as written down, charts from.
pub fn feeds_of(store: &Store, held: &Value) -> Vec<String> {
    match held["feeds"].as_array() {
        Some(feeds) => feeds.iter().filter_map(|feed| feed.as_str().map(String::from)).collect(),
        None => crate::feeds::stored_order(store),
    }
}

/// The account a window or a desk trades in, by its key, if any.
pub fn account_of(store: &Store, held: &Value) -> Option<String> {
    held["trades_with"].as_str().map(String::from).or_else(|| store.setting(crate::trading::DEFAULT_ACCOUNT))
}

/// Window `id` charts from the feed order now stored, which was chosen for
/// the desk it shows, and every other window and desk that followed the
/// order keeps `was`, the one it charted from: a window's feeds change only
/// in that window.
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
    if moved {
        keep_parked_feeds(store, was);
    }
}

/// Every desk not on screen that followed the stored feed order keeps
/// `was`, the one it charted from.
pub fn keep_parked_feeds(store: &Store, was: &[String]) {
    crate::desks::change_parked(store, |desk| {
        let follows = desk.get("feeds").is_none_or(Value::is_null);
        if follows {
            desk["feeds"] = json!(was);
        }
        follows
    });
}

/// Every desk not on screen that traded in the default account keeps `was`,
/// the one that was it.
pub fn keep_parked_account(store: &Store, was: &str) {
    crate::desks::change_parked(store, |desk| {
        let follows = desk.get("trades_with").is_none_or(Value::is_null);
        if follows {
            desk["trades_with"] = json!(was);
        }
        follows
    });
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
    if let Some(was) = was.as_deref().filter(|was| *was != account) {
        keep_parked_account(store, was);
    }
    crate::trading::set_default_account(store, account);
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(title(&all[0]), "ES");
        assert_eq!(last_used(&store), Some(1));

        // Written once, the list is what is read, and the old row is left
        // for an older build.
        update(&store, 1, |entry| set_symbol(entry, Some(&("NQ".into(), None))));
        assert!(store.setting(SETTING).is_some());
        assert!(store.setting(LEGACY).is_some());
        assert_eq!(title(&entry(&store, 1).unwrap()), "NQ");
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
    fn the_title_is_the_windows_symbol() {
        let mut entry = json!({"id": 1, "workspace": {"active": 1, "books": [
            {"focused": 1, "panes": [{"id": 1, "symbol": "ES", "linked": true}]},
            {"focused": 3, "panes": [{"id": 2, "symbol": "NQ", "linked": true}, {"id": 3, "symbol": "BMW", "suffix": "DE", "linked": true}]}
        ]}});
        assert_eq!(title(&entry), "BMW.DE", "none written down: the one it starts on");
        set_symbol(&mut entry, Some(&("GC".into(), None)));
        assert_eq!(title(&entry), "GC");
        assert_eq!(title(&json!({"id": 1, "workspace": null})), UNTITLED);
    }

    #[test]
    fn a_title_of_its_own_wins_until_it_is_cleared() {
        let mut entry = json!({"id": 1, "symbol": "GC", "workspace": {"books": [
            {"focused": 1, "panes": [{"id": 1, "symbol": "GC", "linked": true}]}
        ]}});
        set_custom_title(&mut entry, Some("  Metals "));
        assert_eq!(title(&entry), "Metals");
        assert_eq!(custom_title(&entry).as_deref(), Some("Metals"));
        assert_eq!(symbol_title(&entry), "GC");
        set_symbol(&mut entry, Some(&("SI".into(), None)));
        assert_eq!(title(&entry), "Metals", "whatever it charts");

        set_custom_title(&mut entry, Some("   "));
        assert_eq!(title(&entry), "SI");
        assert!(entry.get("title").is_none(), "only a title somebody gave is written: {entry}");
        set_custom_title(&mut entry, Some("Metals"));
        set_custom_title(&mut entry, None);
        assert!(entry.get("title").is_none());
    }

    /// A feed or an account chosen in the desk on screen is that desk's:
    /// one parked keeps what it had, in this window and in the others.
    #[test]
    fn what_a_desk_chooses_leaves_the_parked_ones_alone() {
        let store = store();
        crate::trading::set_default_account(&store, "a/1");
        for id in [1, 2] {
            update(&store, id, |entry| {
                crate::desks::add_new(entry);
            });
        }
        let was = crate::feeds::stored_order(&store);
        choose_account(&store, 1, "a/2");
        store.set_setting(crate::feeds::SETTING, r#"["synthetic","yahoo"]"#);
        assert_ne!(crate::feeds::stored_order(&store), was);
        follow_stored_feeds(&store, 1, &was);
        for id in [1, 2] {
            let entry = entry(&store, id).expect("the window");
            let parked: Vec<&Value> = crate::desks::parked(&entry).collect();
            assert_eq!(parked.len(), 1);
            assert_eq!((&parked[0]["trades_with"], &parked[0]["feeds"]), (&json!("a/1"), &json!(was)), "window {id}");
        }
        assert!(entry(&store, 1).unwrap()["trades_with"].is_null(), "the one that chose follows the default");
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
}
