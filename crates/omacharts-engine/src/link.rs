//! Linking: a chart either shows its window's symbol or keeps its own.
//!
//! Each window has one symbol. A chart is Linked, and shows that symbol in
//! every chartbook of the window, or Unlinked, and changes only when
//! somebody changes that chart. What a window holds and how a symbol reaches
//! its charts is the app's; this is the part with no window in it: how a
//! stored chart says whether it is linked, from every shape a chart has been
//! written in.

use serde_json::Value;

/// Where a stored chart says whether it is linked.
pub const LINKED: &str = "linked";

/// Whether a stored chart is linked, read leniently from every shape a
/// chart has been written in, so a chart from any version reads the same
/// from the window and from a command:
///
/// - **`linked`**, as this version writes it: `true` or `false`. The oldest
///   layouts wrote the same key as `true`, or a group's number, 0 for none.
/// - **`link`**, from the versions between: a link mode, where `"follow"`
///   is linked and `"focus"` and `"pinned"` are not; or a link group, any
///   group from 1 up or `"watchlist"` linked, and 0 or `"unlinked"` not.
/// - **Neither**: linked, as every new chart is.
pub fn is_linked(chart: &Value) -> bool {
    if let Some(linked) = chart.get(LINKED).filter(|linked| !linked.is_null()) {
        return truthy(linked);
    }
    match chart.get("link") {
        Some(link) if !link.is_null() => truthy(link),
        _ => true,
    }
}

/// A stored link, in any of its shapes, as linked or not.
fn truthy(link: &Value) -> bool {
    match link {
        Value::Bool(linked) => *linked,
        Value::Number(n) => n.as_f64().is_some_and(|n| n >= 1.0),
        Value::String(word) => {
            let word = word.trim().to_ascii_lowercase();
            match word.as_str() {
                "follow" | "watchlist" | "linked" | "on" | "true" => true,
                other => other.strip_prefix("group").unwrap_or(other).trim().parse::<u32>().is_ok_and(|n| n >= 1),
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{builtin_themes, delta_e};
    use serde_json::json;

    #[test]
    fn a_chart_from_any_version_reads_as_linked_or_not() {
        let linked = |chart: Value| is_linked(&chart);
        assert!(linked(json!({"linked": true})));
        assert!(!linked(json!({"linked": false})));
        assert!(linked(json!({})), "a new chart is linked");
        // The oldest layouts: the single link, or a group's number.
        assert!(linked(json!({"linked": 4})));
        assert!(!linked(json!({"linked": 0})));
        // The link modes.
        assert!(linked(json!({"link": "follow"})));
        assert!(!linked(json!({"link": "focus"})));
        assert!(!linked(json!({"link": "pinned"})));
        // The link groups.
        assert!(linked(json!({"link": 3})));
        assert!(linked(json!({"link": "watchlist"})));
        assert!(!linked(json!({"link": 0})));
        assert!(!linked(json!({"link": "unlinked"})));
        // What this version writes wins over what came before.
        assert!(!linked(json!({"linked": false, "link": 2})));
    }
}
