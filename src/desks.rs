//! The desks of a window: each a set of chartbooks of its own, one on
//! screen at a time, named in a row of tabs along the top.
//!
//! A desk is to a window what a window is to the app. It has its own
//! chartbooks, symbol, sidebars, feeds and trading account, and no desk's
//! symbol reaches another's.
//!
//! They are written down in the window's entry (see [`crate::windows`]).
//! The desk on screen is the entry itself: its chartbooks are the window's
//! `workspace`, its symbol the window's `symbol`, so whatever reads or
//! changes a window reads and changes the desk in front of you, and never
//! has to know there are others. Those are parked beside it:
//!
//! ```text
//! { id: 1, symbol: "ES", workspace: {...}, desk: 2, desk_name: null,
//!   desks: [
//!     { id: 1, symbol: "NQ", workspace: {...}, desk_name: "Tech" },
//!     { id: 2 }
//!   ] }
//! ```
//!
//! `desks` gives the order of the tabs, with nothing but its id for the one
//! on screen. A window with one desk has neither `desks` nor `desk`, which
//! is every window written before there were any.

use serde_json::{json, Value};

use crate::store::Store;
use crate::windows;

/// A desk's id: stable for as long as the desk exists, and its window's
/// alone. The first desk of every window is 1.
pub type Id = u64;

/// Everything of a window's entry that is the desk's on screen, and goes
/// with it when another takes its place.
const FIELDS: &[&str] = &[
    NAME,
    "symbol",
    "suffix",
    "workspace",
    "feeds",
    "trades_with",
    crate::ui::window::SHOW_WATCHLIST,
    crate::ui::window::SHOW_DRAWING_TOOLS,
    crate::ui::window::SHOW_TRADING_PANEL,
];

/// The name somebody gave the desk, when they gave it one.
const NAME: &str = "desk_name";
/// The desks in the order of their tabs, and which is on screen.
const DESKS: &str = "desks";
const ON_SCREEN: &str = "desk";

/// A desk, as its tab and the command line show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    pub id: Id,
    /// The name it was given, or else its symbol, as a window's title is.
    pub title: String,
    /// Whether the name is one somebody gave it.
    pub custom: bool,
    pub symbol: Option<crate::links::Shown>,
    pub chartbooks: usize,
    /// Whether it is the one its window shows.
    pub on_screen: bool,
}

/// The id of the desk on screen.
pub fn on_screen(window: &Value) -> Id {
    match window[DESKS].as_array() {
        Some(_) => window[ON_SCREEN].as_u64().unwrap_or(1),
        None => 1,
    }
}

/// The parked desks and the place of the one on screen, tidied: a list with
/// no place for the one on screen, or two, or an entry with no id, was
/// written by nobody here and is put right rather than trusted.
fn places(window: &Value) -> Vec<Value> {
    let current = on_screen(window);
    let mut seen = std::collections::HashSet::new();
    let mut all: Vec<Value> = window[DESKS]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|desk| desk["id"].as_u64().is_some_and(|id| seen.insert(id)))
        .cloned()
        .collect();
    if !seen.contains(&current) {
        all.insert(0, json!({ "id": current }));
    }
    all
}

fn write_places(window: &mut Value, places: Vec<Value>) {
    let current = on_screen(window);
    // One unnumbered desk is how a window with no desks is written.
    if places.len() < 2 && current == 1 {
        if let Some(fields) = window.as_object_mut() {
            fields.remove(DESKS);
            fields.remove(ON_SCREEN);
        }
        return;
    }
    window[ON_SCREEN] = json!(current);
    window[DESKS] = Value::Array(places);
}

fn position(places: &[Value], id: Id) -> Option<usize> {
    places.iter().position(|desk| desk["id"].as_u64() == Some(id))
}

/// How many desks the window has: never none.
pub fn count(window: &Value) -> usize {
    match window[DESKS].is_array() {
        true => places(window).len(),
        false => 1,
    }
}

/// The window's desks, in the order of their tabs.
pub fn list(window: &Value) -> Vec<Desk> {
    let current = on_screen(window);
    places(window)
        .iter()
        .filter_map(|desk| {
            let id = desk["id"].as_u64()?;
            let held = if id == current { window } else { desk };
            Some(Desk {
                id,
                title: title(held),
                custom: name(held).is_some(),
                symbol: windows::symbol(held),
                chartbooks: held["workspace"]["books"].as_array().map_or(1, Vec::len).max(1),
                on_screen: id == current,
            })
        })
        .collect()
}

/// What is written down of desk `id`, laid out as a window's entry is.
pub fn held(window: &Value, id: Id) -> Option<&Value> {
    match id == on_screen(window) {
        true => Some(window),
        false => parked(window).find(|desk| desk["id"].as_u64() == Some(id)),
    }
}

/// The name given to a desk, `held` as an entry on screen or parked.
pub fn name(held: &Value) -> Option<String> {
    held[NAME].as_str().map(str::trim).filter(|name| !name.is_empty()).map(String::from)
}

/// What a desk is called: its name, or else its symbol.
fn title(held: &Value) -> String {
    name(held).unwrap_or_else(|| windows::symbol_title(held))
}

/// Give desk `id` a name, or with `None`, or nothing but spaces, let its
/// symbol name it. `false` when the window has no such desk.
pub fn rename(window: &mut Value, id: Id, name: Option<&str>) -> bool {
    let write = |held: &mut Value| match name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => held[NAME] = json!(name),
        None => {
            if let Some(fields) = held.as_object_mut() {
                fields.remove(NAME);
            }
        }
    };
    if id == on_screen(window) {
        write(window);
        return true;
    }
    let mut places = places(window);
    let Some(at) = position(&places, id) else { return false };
    write(&mut places[at]);
    write_places(window, places);
    true
}

/// Put desk `id` on screen, and park the one that was. `false` when the
/// window has no such desk, or it is on screen already.
pub fn switch(window: &mut Value, id: Id) -> bool {
    let current = on_screen(window);
    let mut places = places(window);
    let (Some(from), Some(to)) = (position(&places, current), position(&places, id)) else { return false };
    if from == to {
        return false;
    }
    let mut parked = json!({ "id": current });
    move_fields(window, &mut parked);
    let mut taken = std::mem::replace(&mut places[to], json!({ "id": id }));
    move_fields(&mut taken, window);
    places[from] = parked;
    window[ON_SCREEN] = json!(id);
    window[DESKS] = Value::Array(places);
    true
}

/// The desk's own fields out of `from` and into `to`, where any that were
/// there go.
fn move_fields(from: &mut Value, to: &mut Value) {
    for field in FIELDS {
        let value = from.as_object_mut().and_then(|fields| fields.remove(*field));
        match (value, to.as_object_mut()) {
            (Some(value), Some(fields)) => drop(fields.insert((*field).to_string(), value)),
            (None, Some(fields)) => drop(fields.remove(*field)),
            _ => {}
        }
    }
}

/// Open a fresh desk beside the one on screen, parked: on its symbol, feeds
/// and account, with none of its chartbooks and no name. Its window gives it
/// one chart as it shows it. Its id.
pub fn add_new(window: &mut Value) -> Id {
    let current = on_screen(window);
    let fresh = carried(window, &[NAME, "workspace"]);
    add_beside(window, current, fresh)
}

/// Copy desk `id`, on screen or not, into one beside it, parked: everything
/// it has, under its name and "copy". The charts are the copy's from then
/// on, each with a name of its own among the drawings. The copy's id, or
/// `None` when the window has no such desk.
pub fn duplicate(window: &mut Value, id: Id) -> Option<Id> {
    let held = held(window, id)?;
    let name = format!("{} copy", title(held));
    let mut copy = carried(held, &[NAME]);
    copy[NAME] = json!(name);
    if let Some(workspace) = copy.get_mut("workspace") {
        fresh_names(workspace);
    }
    Some(add_beside(window, id, copy))
}

/// What is a desk's own in `held`, but for `without`.
fn carried(held: &Value, without: &[&str]) -> Value {
    let mut desk = json!({});
    for field in FIELDS.iter().filter(|field| !without.contains(field)) {
        if let Some(value) = held.get(*field) {
            desk[*field] = value.clone();
        }
    }
    desk
}

/// Put `desk` in the row after desk `id`, under an id of its own.
fn add_beside(window: &mut Value, id: Id, mut desk: Value) -> Id {
    let mut places = places(window);
    let new = places.iter().filter_map(|desk| desk["id"].as_u64()).max().unwrap_or(1) + 1;
    desk["id"] = json!(new);
    let at = position(&places, id).map_or(places.len(), |at| at + 1);
    places.insert(at, desk);
    write_places(window, places);
    new
}

/// Forget desk `id`. The one on screen gives way to the desk after it, or
/// the last one left. `false` when the window has no such desk, or no other.
pub fn remove(window: &mut Value, id: Id) -> bool {
    let places = places(window);
    let Some(at) = position(&places, id) else { return false };
    if places.len() < 2 {
        return false;
    }
    if id == on_screen(window) {
        let next = if at + 1 < places.len() { at + 1 } else { at - 1 };
        let Some(next) = places[next]["id"].as_u64() else { return false };
        switch(window, next);
    }
    let mut places = self::places(window);
    places.retain(|desk| desk["id"].as_u64() != Some(id));
    write_places(window, places);
    true
}

/// A desk that was closed: all it had, and where it was, for
/// [`reopen`] to leave things as they were.
#[derive(Clone, Debug)]
pub struct Closed {
    desk: Value,
    at: usize,
    on_screen: bool,
}

/// The desks `before` had and `after` has not, in the order of their tabs.
pub fn closed_between(before: &Value, after: &Value) -> Vec<Closed> {
    let left = places(after);
    places(before)
        .iter()
        .enumerate()
        .filter_map(|(at, place)| {
            let id = place["id"].as_u64()?;
            if position(&left, id).is_some() {
                return None;
            }
            let mut desk = carried(held(before, id)?, &[]);
            desk["id"] = json!(id);
            Some(Closed { desk, at, on_screen: id == on_screen(before) })
        })
        .collect()
}

/// Put a closed desk back where it was in the row, and on screen when that
/// is where it was closed. Its id, which is another when a desk opened since
/// has taken its own.
pub fn reopen(window: &mut Value, closed: &Closed) -> Id {
    let mut places = places(window);
    let ids = || places.iter().filter_map(|desk| desk["id"].as_u64());
    let own = closed.desk["id"].as_u64().filter(|own| ids().all(|id| id != *own));
    let id = own.unwrap_or_else(|| ids().max().unwrap_or(1) + 1);
    let mut desk = closed.desk.clone();
    desk["id"] = json!(id);
    places.insert(closed.at.min(places.len()), desk);
    write_places(window, places);
    if closed.on_screen {
        switch(window, id);
    }
    id
}

/// Put desk `id` at `to` in the order of the tabs, counted from 0. `false`
/// when that moves nothing.
pub fn reorder(window: &mut Value, id: Id, to: usize) -> bool {
    let mut places = places(window);
    let Some(from) = position(&places, id) else { return false };
    let to = to.min(places.len() - 1);
    if from == to {
        return false;
    }
    let desk = places.remove(from);
    places.insert(to, desk);
    write_places(window, places);
    true
}

/// The desk before or after the one on screen, round the ends. None in a
/// window with one.
pub fn beside(window: &Value, delta: i32) -> Option<Id> {
    let places = places(window);
    if places.len() < 2 {
        return None;
    }
    let at = position(&places, on_screen(window))? as i32;
    places[(at + delta).rem_euclid(places.len() as i32) as usize]["id"].as_u64()
}

/// The desk `selector` names among the window's: an id, `id:N`, or a title,
/// in any case, as a window is named.
pub fn pick(window: &Value, selector: &str) -> Result<Id, windows::NotFound> {
    let named: Vec<windows::Named> =
        list(window).into_iter().map(|desk| windows::Named { id: desk.id, title: desk.title }).collect();
    windows::pick(&named, selector)
}

/// Every desk not on screen in `window`, for a change that reaches further
/// than the desk it was made in. Each is laid out as a window's entry is.
pub fn parked_mut(window: &mut Value) -> impl Iterator<Item = &mut Value> {
    let current = on_screen(window);
    window.get_mut(DESKS).and_then(Value::as_array_mut).into_iter().flatten().filter(move |desk| desk["id"].as_u64() != Some(current))
}

/// The desks not on screen in `window`: see [`parked_mut`].
pub fn parked(window: &Value) -> impl Iterator<Item = &Value> {
    let current = on_screen(window);
    window[DESKS].as_array().into_iter().flatten().filter(move |desk| desk["id"].as_u64() != Some(current))
}

/// Do `change` to every desk not on screen, in every window written down,
/// and write them back if it says any changed.
pub fn change_parked(store: &Store, mut change: impl FnMut(&mut Value) -> bool) {
    let mut all = windows::entries(store);
    let mut changed = false;
    for window in &mut all {
        for desk in parked_mut(window) {
            changed |= change(desk);
        }
    }
    if changed {
        windows::save_entries(store, &all);
    }
}

/// Give every chart of a copied arrangement a name of its own among the
/// drawings: two charts answering to one name means a switch on either
/// takes back what both drew. See `cli::charts::copy_pane`.
pub fn fresh_names(workspace: &mut Value) {
    let books: Vec<&mut Value> = match workspace.get("books").is_some() {
        true => match workspace["books"].as_array_mut() {
            Some(books) => books.iter_mut().collect(),
            None => Vec::new(),
        },
        false => vec![workspace],
    };
    for book in books {
        let Some(panes) = book.get_mut("panes").and_then(Value::as_array_mut) else { continue };
        for pane in panes.iter_mut() {
            pane["drawing_uid"] = json!(gtk::glib::uuid_string_random().to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the desk on screen, with no name of its own.
    fn copy(window: &mut Value) -> Id {
        let id = duplicate(window, on_screen(window)).expect("a copy");
        rename(window, id, None);
        id
    }

    fn window(symbol: &str) -> Value {
        json!({
            "id": 7, "title": "Mine", "symbol": symbol, "suffix": null, "feeds": ["yahoo"], "trades_with": "a/1",
            "show_watchlist": false,
            "workspace": {"active": 0, "books": [{"focused": 1, "panes": [{"id": 1, "symbol": symbol, "linked": true, "drawing_uid": "u"}]}]}
        })
    }

    fn titles(window: &Value) -> Vec<String> {
        list(window).into_iter().map(|desk| if desk.on_screen { format!("[{}]", desk.title) } else { desk.title }).collect()
    }

    fn symbolise(window: &mut Value, symbol: &str) {
        windows::set_symbol(window, Some(&(symbol.into(), None)));
        window["workspace"]["books"][0]["panes"][0]["symbol"] = json!(symbol);
    }

    #[test]
    fn a_window_written_before_desks_is_one_desk() {
        let window = window("ES");
        assert_eq!(count(&window), 1);
        let desks = list(&window);
        assert_eq!((desks[0].id, desks[0].title.as_str(), desks[0].on_screen, desks[0].custom), (1, "ES", true, false));
        assert_eq!(beside(&window, 1), None);
    }

    /// The copy has the original's chartbooks, feeds and account, and from
    /// then on each keeps its own through any number of switches. The
    /// window's own id and title are no desk's.
    #[test]
    fn a_new_desk_is_a_copy_that_goes_its_own_way() {
        let mut window = window("ES");
        rename(&mut window, 1, Some("Index"));
        let id = copy(&mut window);
        assert_eq!(titles(&window), ["[Index]", "ES"], "beside it, with no name of its own");
        assert!(switch(&mut window, id));
        assert_eq!(titles(&window), ["Index", "[ES]"]);
        assert_ne!(window["workspace"]["books"][0]["panes"][0]["drawing_uid"], "u", "a name of its own among the drawings");
        symbolise(&mut window, "NQ");
        window["trades_with"] = Value::Null;
        window["show_watchlist"] = json!(true);

        assert!(switch(&mut window, 1));
        assert_eq!(titles(&window), ["[Index]", "NQ"]);
        assert_eq!((window["symbol"].as_str(), window["trades_with"].as_str()), (Some("ES"), Some("a/1")));
        assert_eq!((&window["show_watchlist"], &window["id"], &window["title"]), (&json!(false), &json!(7), &json!("Mine")));
        assert_eq!(window["workspace"]["books"][0]["panes"][0]["symbol"], "ES");
        assert!(!switch(&mut window, 1), "there already");
        assert!(!switch(&mut window, 9), "no such desk");

        assert!(switch(&mut window, id));
        assert!(window["trades_with"].is_null() && window.get(NAME).is_none(), "{window}");
        assert_eq!(window["show_watchlist"], true);
    }

    #[test]
    fn closing_the_desk_on_screen_shows_the_one_after_it_and_the_last_stays() {
        let mut window = window("ES");
        for symbol in ["NQ", "GC"] {
            let id = copy(&mut window);
            switch(&mut window, id);
            symbolise(&mut window, symbol);
        }
        assert_eq!(titles(&window), ["ES", "NQ", "[GC]"]);
        switch(&mut window, 2);
        assert!(remove(&mut window, 2));
        assert_eq!(titles(&window), ["ES", "[GC]"]);
        assert!(remove(&mut window, 3), "the last tab gives way to the one before");
        assert_eq!(titles(&window), ["[ES]"]);
        assert!(!remove(&mut window, 1), "there is always one");
        assert!(window.get(DESKS).is_none() && window.get(ON_SCREEN).is_none(), "as a window with no desks: {window}");

        // The first may go as well, and what is left keeps its id.
        let id = copy(&mut window);
        remove(&mut window, 1);
        assert_eq!((count(&window), on_screen(&window)), (1, id));
        assert!(copy(&mut window) > id);
        assert_eq!(count(&window), 2);
    }

    #[test]
    fn the_tabs_keep_the_order_they_are_put_in() {
        let mut window = window("ES");
        for name in ["B", "C"] {
            let id = copy(&mut window);
            switch(&mut window, id);
            rename(&mut window, id, Some(name));
        }
        assert!(reorder(&mut window, 3, 0));
        assert_eq!(titles(&window), ["[C]", "ES", "B"]);
        assert_eq!((beside(&window, 1), beside(&window, -1)), (Some(1), Some(2)), "round the ends");
        assert!(!reorder(&mut window, 2, 99), "already last");
        assert!(rename(&mut window, 2, Some("  ")), "blank is none");
        assert_eq!(titles(&window), ["[C]", "ES", "ES"]);
        assert_eq!(pick(&window, "c"), Ok(3));
        assert_eq!(pick(&window, "id:2"), Ok(2));
        assert!(matches!(pick(&window, "ES"), Err(windows::NotFound::Several(both)) if both.len() == 2));
    }

    /// A list somebody edited by hand, or half of one, still opens.
    #[test]
    fn a_list_that_makes_no_sense_is_put_right() {
        let mut window = window("ES");
        window[DESKS] = json!([{"id": 2, "symbol": "NQ"}, {"id": 2}, {"nothing": 1}, 5]);
        window[ON_SCREEN] = json!(4);
        assert_eq!(titles(&window), ["[ES]", "NQ"]);
        assert!(switch(&mut window, 2));
        assert_eq!(titles(&window), ["ES", "[NQ]"]);
    }
}
