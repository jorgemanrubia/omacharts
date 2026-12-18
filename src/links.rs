//! Linking across everything a window keeps: the one place that says which
//! charts a window's symbol reaches.
//!
//! Every window has one symbol. A linked chart shows it, in every chartbook
//! of the window, the ones kept as data included; an unlinked chart keeps
//! its own. So the rules are written once, here, over [`Chart`], and
//! everything that holds charts — a chart on screen, a chartbook kept as data
//! by the window, a chartbook in the stored arrangement a command edits —
//! answers to them the same way. The window and the command line decide
//! where the charts are; this decides what happens to them.
//!
//! - **Setting the window's symbol moves every linked chart in the window**
//!   ([`move_linked`]), and nothing in any other window.
//! - **Linking a chart takes the window's symbol**; unlinking moves nothing.
//! - **A new chart is linked.**

use serde_json::{json, Value};

/// What a chart or a window shows: a symbol and its venue suffix.
pub type Shown = (String, Option<String>);

/// A chart, as far as linking is concerned: whether it is linked, what it
/// shows, and how to put something else on it.
pub trait Chart {
    fn linked(&self) -> bool;
    /// Its symbol and venue suffix, or nothing for a chart with no symbol.
    fn showing(&self) -> Option<Shown>;
    /// Put `symbol` on it. `true` when that changed what it shows.
    fn take(&mut self, symbol: &str, suffix: Option<&str>) -> bool;
}

/// Put `symbol` on every linked one of `charts`. How many changed.
pub fn move_linked<'a, C: Chart + 'a>(charts: impl IntoIterator<Item = &'a mut C>, symbol: &str, suffix: Option<&str>) -> usize {
    charts.into_iter().filter(|chart| chart.linked()).filter_map(|chart| chart.take(symbol, suffix).then_some(())).count()
}

// ---------------------------------------------------------------------------
// A chart in the stored arrangement
// ---------------------------------------------------------------------------

/// A stored chart, as the JSON a command edits: `linked`, `symbol` and
/// `suffix`. Read the way the window reads it, so a chart written by any
/// version is linked or not from both sides alike.
///
/// `Value` has a `take` of its own, which a method call finds first: call
/// this one as `Chart::take`.
impl Chart for Value {
    fn linked(&self) -> bool {
        omacharts_engine::link::is_linked(self)
    }

    fn showing(&self) -> Option<Shown> {
        let symbol = self["symbol"].as_str().filter(|symbol| !symbol.is_empty())?;
        Some((symbol.to_string(), self["suffix"].as_str().map(String::from)))
    }

    fn take(&mut self, symbol: &str, suffix: Option<&str>) -> bool {
        if self.showing().is_some_and(|(at, on)| at == symbol && on.as_deref() == suffix) {
            return false;
        }
        self["symbol"] = json!(symbol);
        self["suffix"] = json!(suffix);
        // What it traded instead goes with what it charted, unless that still
        // tracks the new symbol: NQ charted where ES was must not go on
        // trading MES at NQ's prices. The window does the same as it charts.
        let traded = self["trading_symbol"].as_str().map(omacharts_engine::specs::root_of).map(String::from);
        if traded.is_some_and(|traded| {
            !omacharts_engine::specs::track_together(&traded, omacharts_engine::specs::root_of(symbol))
        }) && let Some(fields) = self.as_object_mut()
        {
            fields.remove("trading_symbol");
            fields.remove("trading_suffix");
        }
        true
    }
}

/// Write whether a stored chart is linked, in the shape this version writes.
pub fn set_linked(chart: &mut Value, linked: bool) {
    if let Some(fields) = chart.as_object_mut() {
        fields.remove("link");
        fields.insert(omacharts_engine::link::LINKED.to_string(), json!(linked));
    }
}

/// A stored workspace's chartbooks, to change: its `books`, or for one
/// written before chartbooks, the one book it is.
fn books_mut(workspace: &mut Value) -> Vec<&mut Value> {
    match workspace.get("books").is_some() {
        true => match workspace["books"].as_array_mut() {
            Some(books) => books.iter_mut().collect(),
            None => Vec::new(),
        },
        false if workspace.is_object() => vec![workspace],
        false => Vec::new(),
    }
}

/// Every chart of every stored chartbook.
pub fn charts(books: &[Value]) -> impl Iterator<Item = &Value> {
    books.iter().flat_map(in_book)
}

/// Every chart of one stored chartbook.
pub fn in_book(book: &Value) -> impl Iterator<Item = &Value> {
    book["panes"].as_array().map(|panes| panes.as_slice()).unwrap_or(&[]).iter()
}

/// Every chart of every stored chartbook, to change.
pub fn charts_mut(books: &mut [Value]) -> impl Iterator<Item = &mut Value> {
    books.iter_mut().flat_map(|book| match book["panes"].as_array_mut() {
        Some(panes) => panes.iter_mut(),
        None => Default::default(),
    })
}

/// Write every chart of a stored workspace in the shape this version
/// writes: `linked`, `true` or `false`, read from whatever it was written
/// with before (see [`omacharts_engine::link::is_linked`]). In place; `true`
/// when anything changed.
///
/// On the stored value rather than on the window's own structs, so that a
/// window and a command reading the same row with no window open read every
/// chart alike.
pub fn upgrade(workspace: &mut Value) -> bool {
    let mut any = false;
    for book in books_mut(workspace) {
        let Some(panes) = book.get_mut("panes").and_then(Value::as_array_mut) else { continue };
        for pane in panes.iter_mut().filter(|pane| pane.is_object()) {
            let written = pane.get("link").is_some() || !pane.get(omacharts_engine::link::LINKED).is_some_and(Value::is_boolean);
            if written {
                let linked = pane.linked();
                set_linked(pane, linked);
                any = true;
            }
        }
    }
    any
}

/// What the focused chart of the chartbook showing shows, from a stored
/// workspace: the symbol linking gives the window, and the window's title
/// while nothing in it is linked.
pub fn focused_symbol(workspace: &Value) -> Option<Shown> {
    let books: Vec<&Value> = match workspace["books"].as_array() {
        Some(books) => books.iter().collect(),
        None if workspace.is_object() => vec![workspace],
        None => Vec::new(),
    };
    let active = workspace["active"].as_u64().unwrap_or(0) as usize;
    books.get(active.min(books.len().saturating_sub(1))).and_then(|book| book_focused_symbol(book))
}

/// What chartbook `book`'s focused chart shows, or its first chart's.
pub fn book_focused_symbol(book: &Value) -> Option<Shown> {
    let id = book["focused"].as_u64();
    let panes: Vec<&Value> = in_book(book).collect();
    panes.iter().find(|pane| pane["id"].as_u64() == id).or_else(|| panes.first()).and_then(|pane| Chart::showing(*pane))
}

/// The symbol a window with none written down starts on, from its stored
/// workspace: the focused chart of the chartbook showing when that chart is
/// linked, else the first linked chart anywhere, else the focused chart's,
/// whatever it is.
pub fn starting_symbol(workspace: &Value) -> Option<Shown> {
    let books: Vec<&Value> = match workspace["books"].as_array() {
        Some(books) => books.iter().collect(),
        None if workspace.is_object() => vec![workspace],
        None => Vec::new(),
    };
    let active = workspace["active"].as_u64().unwrap_or(0) as usize;
    let book = books.get(active.min(books.len().saturating_sub(1))).copied();
    let focused = book.and_then(|book| {
        let id = book["focused"].as_u64();
        let panes = book["panes"].as_array()?;
        panes.iter().find(|pane| pane["id"].as_u64() == id).or_else(|| panes.first())
    });
    focused
        .filter(|pane| pane.linked())
        .and_then(Chart::showing)
        .or_else(|| books.iter().flat_map(|book| in_book(book)).filter(|pane| pane.linked()).find_map(Chart::showing))
        .or_else(|| focused.and_then(Chart::showing))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(symbol: &str, linked: bool) -> Value {
        json!({"id": 1, "symbol": symbol, "suffix": null, "linked": linked})
    }

    #[test]
    fn the_linked_charts_move_together_and_nothing_else_does() {
        let mut charts = [chart("ES", true), chart("NQ", false), chart("ES", true), chart("SPY", false)];
        assert_eq!(move_linked(charts.iter_mut(), "CL", None), 2);
        let shown: Vec<&str> = charts.iter().map(|c| c["symbol"].as_str().unwrap()).collect();
        assert_eq!(shown, ["CL", "NQ", "CL", "SPY"]);
        assert_eq!(move_linked(charts.iter_mut(), "CL", None), 0, "already there");
    }

    #[test]
    fn a_chart_moved_off_its_market_stops_trading_the_old_one() {
        let mut moved = json!({"symbol": "ES", "linked": true, "trading_symbol": "MES", "trading_suffix": "CME"});
        // Through the trait: `Value` has a `take` of its own.
        assert!(Chart::take(&mut moved, "NQ", None));
        assert!(moved.get("trading_symbol").is_none() && moved.get("trading_suffix").is_none(), "{moved}");
        let mut rolled = json!({"symbol": "ES", "linked": true, "trading_symbol": "MESZ6"});
        assert!(Chart::take(&mut rolled, "ESZ6", None));
        assert_eq!(rolled["trading_symbol"], "MESZ6", "MES still tracks ES");
    }

    #[test]
    fn every_chart_comes_forward_linked_or_not() {
        let mut old = json!({"books": [{"panes": [
            {"id": 1, "linked": 4}, {"id": 2, "link": "pinned"}, {"id": 3, "link": "follow"},
            {"id": 4, "link": 0}, {"id": 5, "link": "watchlist"}, {"id": 6}
        ]}]});
        assert!(upgrade(&mut old));
        let linked: Vec<Value> = charts(old["books"].as_array().unwrap()).map(|chart| chart["linked"].clone()).collect();
        assert_eq!(linked, [true, false, true, false, true, true]);
        assert!(charts(old["books"].as_array().unwrap()).all(|chart| chart.get("link").is_none()));
        assert!(!upgrade(&mut old), "nothing left to carry");
        // And a layout from before chartbooks, one book at the top.
        let mut older = json!({"panes": [{"id": 1, "linked": 2}]});
        assert!(upgrade(&mut older));
        assert_eq!(older["panes"][0]["linked"], true);
    }

    #[test]
    fn a_window_starts_on_its_focused_linked_chart_else_the_first_linked_else_the_focused() {
        let workspace = json!({"active": 1, "books": [
            {"focused": 1, "panes": [{"id": 1, "symbol": "ES", "linked": true}]},
            {"focused": 3, "panes": [{"id": 2, "symbol": "NQ", "linked": true}, {"id": 3, "symbol": "SAP", "suffix": "DE", "linked": true}]}
        ]});
        assert_eq!(starting_symbol(&workspace), Some(("SAP".into(), Some("DE".into()))));
        let mut unfocused = workspace.clone();
        unfocused["books"][1]["panes"][1]["linked"] = json!(false);
        assert_eq!(starting_symbol(&unfocused), Some(("ES".into(), None)), "the first linked chart");
        let mut none = unfocused.clone();
        none["books"][0]["panes"][0]["linked"] = json!(false);
        none["books"][1]["panes"][0]["linked"] = json!(false);
        assert_eq!(starting_symbol(&none), Some(("SAP".into(), Some("DE".into()))), "the focused chart's");
        assert_eq!(starting_symbol(&Value::Null), None);
    }
}
