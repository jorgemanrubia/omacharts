//! Link groups across everything that is kept: the one place that says which
//! charts a change of symbol reaches, which group a new chart goes on, and
//! what a group is showing.
//!
//! A group is not owned by a chartbook, and soon not by a window either: it
//! spans every chart that is written down. So the rules are written once,
//! here, over [`Chart`], and everything that holds charts — a chart on
//! screen, a chartbook kept as data by the window, a chartbook in the stored
//! arrangement a command edits — answers to the same three questions. The
//! window and the command line decide where the charts are; this decides
//! what happens to them.
//!
//! The rules:
//!
//! - **Charts in a group show one symbol.** Moving any of them moves every
//!   chart in the group, wherever it is ([`move_group`]).
//! - **Joining a group takes its symbol** ([`shown_by`]); a group nobody is
//!   in yet takes the symbol of the chart that joins.
//! - **A new chart goes on the group of its chartbook's rail**, and only
//!   when that rail is on none, on the group of the chart it was split from
//!   ([`for_new_chart`]).
//! - **A chart on Watchlist is in its chartbook's rail's group**, whatever
//!   that is now. So every chart comes with the rail of the chartbook it is
//!   in, `(rail, chart)`, and its group is worked out from both.

use omacharts_engine::{ChartLink, LinkGroup};
use serde_json::{json, Value};


/// What a chart or a group shows: a symbol and its venue suffix.
pub type Shown = (String, Option<String>);

/// A chart, as far as link groups are concerned: which group it is in, what
/// it shows, and how to put something else on it.
pub trait Chart {
    /// What it is linked to, as chosen: a group, none, or Watchlist.
    fn link(&self) -> ChartLink;
    /// The group it is in, in a chartbook whose rail is on `rail`.
    fn group_in(&self, rail: LinkGroup) -> LinkGroup {
        self.link().resolved(rail)
    }
    /// Its symbol and venue suffix, or nothing for a chart with no symbol.
    fn showing(&self) -> Option<(String, Option<String>)>;
    /// Put `symbol` on it. `true` when that changed what it shows.
    fn take(&mut self, symbol: &str, suffix: Option<&str>) -> bool;
}

/// The group a new chart goes on: the group of its chartbook's rail, so
/// that in a chartbook whose rail drives a group every chart follows the
/// rail from the start. With the rail on none, a chart split from another
/// stays in that one's group, and anything else starts on none.
pub fn for_new_chart(rail: LinkGroup, split_from: Option<ChartLink>) -> ChartLink {
    match rail.is_linked() {
        true => ChartLink::Group(rail),
        false => split_from.unwrap_or_default(),
    }
}

/// What `group` is showing: the symbol of the first of `charts` in it that
/// shows one. Nothing for `Unlinked`, which is no pool to agree with, and
/// for a group no chart with a symbol is in.
pub fn shown_by<'a, C: Chart + 'a>(
    charts: impl IntoIterator<Item = (LinkGroup, &'a C)>,
    group: LinkGroup,
) -> Option<(String, Option<String>)> {
    if !group.is_linked() {
        return None;
    }
    charts.into_iter().filter(|(rail, chart)| chart.group_in(*rail) == group).find_map(|(_, chart)| chart.showing())
}

/// Put `symbol` on every one of `charts` in `group`. How many changed.
///
/// `Unlinked` moves nothing: an unlinked chart changes only when somebody
/// changes that chart.
pub fn move_group<'a, C: Chart + 'a>(
    charts: impl IntoIterator<Item = (LinkGroup, &'a mut C)>,
    group: LinkGroup,
    symbol: &str,
    suffix: Option<&str>,
) -> usize {
    if !group.is_linked() {
        return 0;
    }
    let mut moved = 0;
    for (rail, chart) in charts {
        if chart.group_in(rail) == group && chart.take(symbol, suffix) {
            moved += 1;
        }
    }
    moved
}

/// The groups in use among `charts` and `rails`, in order.
pub fn in_use(charts: impl IntoIterator<Item = LinkGroup>, rails: impl IntoIterator<Item = LinkGroup>) -> Vec<LinkGroup> {
    let mut groups: Vec<LinkGroup> = charts.into_iter().chain(rails).filter(|group| group.is_linked()).collect();
    groups.sort_unstable();
    groups.dedup();
    groups
}

// ---------------------------------------------------------------------------
// A chart in the stored arrangement
// ---------------------------------------------------------------------------

/// A stored chart, as the JSON a command edits: its `link`, `symbol` and
/// `suffix`. Read the way the window reads it, so a chart written by any
/// version is in the same group from both sides.
///
/// `Value` has a `take` of its own, which a method call finds first: call
/// this one as `Chart::take`.
impl Chart for Value {
    fn link(&self) -> ChartLink {
        serde_json::from_value(self["link"].clone()).unwrap_or_default()
    }

    fn showing(&self) -> Option<(String, Option<String>)> {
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

/// Write what a chart is linked to.
pub fn set_group(chart: &mut Value, link: impl Into<ChartLink>) {
    chart["link"] = json!(link.into());
}

/// Every chart of every stored chartbook, each with its chartbook's rail.
pub fn charts(books: &[Value]) -> impl Iterator<Item = (LinkGroup, &Value)> {
    books.iter().flat_map(in_book)
}

/// Every chart of one stored chartbook, each with the chartbook's rail.
pub fn in_book(book: &Value) -> impl Iterator<Item = (LinkGroup, &Value)> {
    let rail = rail_of(book);
    book["panes"].as_array().map(|panes| panes.as_slice()).unwrap_or(&[]).iter().map(move |chart| (rail, chart))
}

/// Every chart of every stored chartbook, to change, each with its
/// chartbook's rail.
pub fn charts_mut(books: &mut [Value]) -> impl Iterator<Item = (LinkGroup, &mut Value)> {
    books.iter_mut().flat_map(|book| {
        let rail = rail_of(book);
        let panes = match book["panes"].as_array_mut() {
            Some(panes) => panes.iter_mut(),
            None => Default::default(),
        };
        panes.map(move |chart| (rail, chart))
    })
}

/// Bring the charts on Watchlist in stored chartbook `at` to the symbol
/// of its rail's group, after the rail changed group or they were put on
/// Watchlist: joining a group takes its symbol. `elsewhere` is what the
/// group shows in charts beyond `books`, asked when nothing in them
/// answers. A group that shows nothing yet keeps what they show. How many
/// changed.
pub fn join_rail(books: &mut [Value], at: usize, elsewhere: impl FnOnce(LinkGroup) -> Option<Shown>) -> usize {
    let Some(book) = books.get(at) else { return 0 };
    let rail = rail_of(book);
    if !rail.is_linked() {
        return 0;
    }
    let others = books
        .iter()
        .enumerate()
        .flat_map(|(n, book)| in_book(book).filter(move |(_, chart)| n != at || !chart.link().is_watchlist()));
    let Some((symbol, suffix)) = shown_by(others, rail).or_else(|| elsewhere(rail)) else { return 0 };
    let Some(panes) = books[at]["panes"].as_array_mut() else { return 0 };
    let mut moved = 0;
    for chart in panes.iter_mut().filter(|chart| chart.link().is_watchlist()) {
        if Chart::take(chart, &symbol, suffix.as_deref()) {
            moved += 1;
        }
    }
    moved
}

/// The group a stored chartbook's rail is linked to: the group a click in
/// it moves, and the group a new chart in the chartbook goes on.
///
/// Kept with the chartbook, beside the list it shows, rather than with the
/// list, so one list can drive Group 1 in one window and Group 2 in another.
/// A book written before rails had groups of their own reads as
/// [`FIRST_RAIL`], where every rail was brought forward to.
pub fn rail_of(book: &Value) -> LinkGroup {
    match book.get(RAIL) {
        Some(group) if !group.is_null() => serde_json::from_value(group.clone()).unwrap_or_default(),
        _ => FIRST_RAIL,
    }
}

/// Link a stored chartbook's rail to `group`, or to none.
pub fn set_rail(book: &mut Value, group: LinkGroup) {
    book[RAIL] = json!(group.number());
}

/// Where a chartbook keeps its rail's group.
pub const RAIL: &str = "rail_link";

/// The group a rail with nothing written down is on: a book from before
/// rails had groups, and the first chartbook there is. Group 1, where the
/// charts that followed the list came forward to, so what followed it still
/// does.
pub const FIRST_RAIL: LinkGroup = LinkGroup::Group(1);

/// The group the rail of the chartbook showing in `workspace` is on, as
/// last written down: what a new chartbook made beside it starts on.
pub fn active_rail(workspace: &crate::cli::charts::Workspace) -> LinkGroup {
    match workspace.books().get(workspace.active()) {
        Some(book) => rail_of(book),
        None => FIRST_RAIL,
    }
}

/// Carry the single link a chart was stored with in the oldest layouts,
/// `"linked"`, over to `"link"`, where [`LinkGroup`]'s reading of it puts
/// it on the group it named. In place; `true` when there was anything to
/// carry.
///
/// On the stored value rather than on the window's own structs, so that a
/// window and a command reading the same row with no window open put the
/// chart on the same group.
pub fn upgrade(workspace: &mut Value) -> bool {
    // The arrangement from before chartbooks is one book at the top level.
    let books: Vec<&mut Value> = match workspace.get("books").is_some() {
        true => match workspace["books"].as_array_mut() {
            Some(books) => books.iter_mut().collect(),
            None => return false,
        },
        false => vec![workspace],
    };
    let mut any = false;
    for book in books {
        let Some(panes) = book.get_mut("panes").and_then(Value::as_array_mut) else { continue };
        for pane in panes.iter_mut() {
            let Some(fields) = pane.as_object_mut() else { continue };
            let Some(linked) = fields.remove("linked") else { continue };
            any = true;
            if !fields.contains_key("link") {
                let group: LinkGroup = serde_json::from_value(linked).unwrap_or_default();
                fields.insert("link".to_string(), json!(group.number()));
            }
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(symbol: &str, group: u8) -> Value {
        json!({"id": 1, "symbol": symbol, "suffix": null, "link": group})
    }

    #[test]
    fn a_new_chart_goes_on_the_rails_group_and_else_on_its_sources() {
        let (none, one, two) = (LinkGroup::Unlinked, LinkGroup::Group(1), LinkGroup::Group(2));
        assert_eq!(for_new_chart(one, Some(two.into())), one.into(), "the rail's group wins");
        assert_eq!(for_new_chart(one, None), one.into());
        assert_eq!(for_new_chart(none, Some(two.into())), two.into(), "a split keeps its source's group");
        assert_eq!(for_new_chart(none, Some(ChartLink::Watchlist)), ChartLink::Watchlist);
        assert_eq!(for_new_chart(none, None), none.into(), "anything else starts on none");
    }

    #[test]
    fn a_group_moves_together_and_nothing_else_does() {
        let mut charts = [chart("ES", 1), chart("NQ", 2), chart("ES", 1), chart("SPY", 0), chart("GC", 0)];
        let none = LinkGroup::Unlinked;
        assert_eq!(move_group(charts.iter_mut().map(|c| (none, c)), LinkGroup::Group(1), "CL", None), 2);
        let shown: Vec<&str> = charts.iter().map(|c| c["symbol"].as_str().unwrap()).collect();
        assert_eq!(shown, ["CL", "NQ", "CL", "SPY", "GC"]);
        assert_eq!(move_group(charts.iter_mut().map(|c| (none, c)), none, "AAPL", None), 0, "unlinked is no group");
        assert_eq!(move_group(charts.iter_mut().map(|c| (none, c)), LinkGroup::Group(1), "CL", None), 0, "already there");
    }

    #[test]
    fn a_group_shows_the_symbol_of_its_charts_and_unlinked_shows_none() {
        let charts = [json!({"symbol": "", "link": 3}), chart("NQ", 3), chart("SPY", 0)];
        let all = || charts.iter().map(|c| (LinkGroup::Unlinked, c));
        assert_eq!(shown_by(all(), LinkGroup::Group(3)), Some(("NQ".to_string(), None)));
        assert_eq!(shown_by(all(), LinkGroup::Group(4)), None);
        assert_eq!(shown_by(all(), LinkGroup::Unlinked), None);
    }

    #[test]
    fn a_chart_moved_off_its_market_stops_trading_the_old_one() {
        let mut moved = json!({"symbol": "ES", "link": 1, "trading_symbol": "MES", "trading_suffix": "CME"});
        // Through the trait: `Value` has a `take` of its own.
        assert!(Chart::take(&mut moved, "NQ", None));
        assert!(moved.get("trading_symbol").is_none() && moved.get("trading_suffix").is_none(), "{moved}");
        let mut rolled = json!({"symbol": "ES", "link": 1, "trading_symbol": "MESZ6"});
        assert!(Chart::take(&mut rolled, "ESZ6", None));
        assert_eq!(rolled["trading_symbol"], "MESZ6", "MES still tracks ES");
    }

    #[test]
    fn the_single_link_of_the_oldest_layouts_comes_forward_on_its_group() {
        let mut old = json!({"books": [{"panes": [
            {"id": 1, "linked": true}, {"id": 2, "linked": 4}, {"id": 3, "linked": false},
            {"id": 4, "link": "follow"}
        ]}]});
        assert!(upgrade(&mut old));
        let groups: Vec<LinkGroup> =
            charts(old["books"].as_array().unwrap()).map(|(rail, chart)| chart.group_in(rail)).collect();
        assert_eq!(groups, [LinkGroup::Group(1), LinkGroup::Group(4), LinkGroup::Unlinked, LinkGroup::Group(1)]);
        assert!(!upgrade(&mut old), "nothing left to carry");
        // And a layout from before chartbooks, one book at the top.
        let mut older = json!({"panes": [{"id": 1, "linked": 2}]});
        assert!(upgrade(&mut older));
        assert_eq!(older["panes"][0]["link"], 2);
    }

    #[test]
    fn a_rail_is_on_its_own_group_and_one_written_before_on_group_one() {
        let mut book = json!({"watchlist": 3, "panes": []});
        assert_eq!(rail_of(&book), FIRST_RAIL, "written before rails had groups");
        set_rail(&mut book, LinkGroup::Unlinked);
        assert_eq!(rail_of(&book), LinkGroup::Unlinked, "none is a choice, not a gap");
        set_rail(&mut book, LinkGroup::Group(7));
        assert_eq!(rail_of(&book), LinkGroup::Group(7));
        book["rail_link"] = Value::Null;
        assert_eq!(rail_of(&book), FIRST_RAIL);
    }

    #[test]
    fn the_groups_in_use_are_listed_once_each_in_order() {
        let used = in_use(
            [LinkGroup::Group(3), LinkGroup::Unlinked, LinkGroup::Group(1)],
            [LinkGroup::Group(3), LinkGroup::Group(10)],
        );
        assert_eq!(used, [LinkGroup::Group(1), LinkGroup::Group(3), LinkGroup::Group(10)]);
    }

    #[test]
    fn a_chart_on_watchlist_is_in_its_rails_group_and_moves_with_it() {
        let mut books = vec![
            json!({"rail_link": 2, "panes": [
                {"symbol": "ES", "link": "watchlist"}, {"symbol": "GC", "link": 0}
            ]}),
            json!({"rail_link": 0, "panes": [{"symbol": "CL", "link": "watchlist"}, {"symbol": "NQ", "link": 2}]}),
        ];
        let groups: Vec<LinkGroup> = charts(&books).map(|(rail, chart)| chart.group_in(rail)).collect();
        assert_eq!(groups, [LinkGroup::Group(2), LinkGroup::Unlinked, LinkGroup::Unlinked, LinkGroup::Group(2)]);
        assert_eq!(move_group(charts_mut(&mut books), LinkGroup::Group(2), "YM", None), 2);
        assert_eq!(books[0]["panes"][0]["symbol"], "YM");
        assert_eq!(books[1]["panes"][0]["symbol"], "CL", "a rail on none takes Watchlist nowhere");
        // The rail goes to Group 2's neighbour, and its Watchlist charts with it.
        set_rail(&mut books[1], LinkGroup::Group(2));
        assert_eq!(join_rail(&mut books, 1, |_| None), 1);
        assert_eq!(books[1]["panes"][0]["symbol"], "YM");
        assert_eq!(books[1]["panes"][0]["link"], "watchlist", "still Watchlist, not the group it means");
        // A group nobody else is in keeps what they show.
        set_rail(&mut books[0], LinkGroup::Group(9));
        assert_eq!(join_rail(&mut books, 0, |_| None), 0);
        assert_eq!(join_rail(&mut books, 0, |_| Some(("ZB".into(), None))), 1, "found in another window");
        assert_eq!(books[0]["panes"][0]["symbol"], "ZB");
    }
}
