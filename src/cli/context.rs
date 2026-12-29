//! What every chart of a chartbook holds over a stretch of time, as one JSON
//! object: what the time range tool puts on the clipboard, and what
//! `chart context` prints.
//!
//! It is written for an agent that has only this text to go by. So it says
//! what it is and how to read it, tells the chart the range was chosen on
//! from the others, and spells every bar's time in its chart's clock beside
//! the seconds. Nothing in it names an account: it is made to be pasted
//! somewhere else.

use std::collections::HashMap;

use omacharts_engine::{Bar, Drawing, DrawingKind};
use serde_json::{Map, Value, json};

use super::charts::{self, Workspace};
use super::exec::{drawing_json, pane_json, spell_moment};
use super::{Fault, Live};
use crate::trading::reading::{self, RangeAsk, RangeRead};

/// The shape of what [`gather`] writes. Goes up when a field changes what it
/// means or goes away, never when one is added.
const VERSION: u32 = 1;

const ABOUT: &str = "Market data from Omacharts over a stretch of time a person chose on a chart. \
`note` is what they wrote about it. `selected` names the chart they chose it on; the other charts were open beside it. \
`range` is the stretch: unix seconds and the selected chart's clock, `to` not included. \
A chart's `bars` are rows in the order of `fields`, oldest first: `t` is when the bar opens in unix seconds, `when` the same in the chart's `zone`, or the date alone for bars of a day and longer. \
A chart with longer bars than the selected one has `context` true: its bars, drawings, fills, compared markets and most indicators also cover what is around the range, \
and `in_range` says which bars reach into it and sums those up. \
`drawings` are what people drew on the chart and wrote there, their words in `text`: all that reach into the range or, on a chart with `context`, what is around it, \
and all on the chart's screen when this was made, wherever in time they are. `in_range` and `on_screen` say which of the two each one is. \
The same drawing, by `id` and `symbol`, can be on several charts, unless its `scope` is local. Footprints and large orders are of the range alone. \
`bars_left_out` counts the oldest bars of the range left out to keep this short; `in_range` still sums them up. \
Where `newest_bar_included` is true the last bar may still be forming. `held` is the first and last bar the chart has loaded. \
`layout` is how the charts are arranged, and a chart's `setup` what it is made of, as the app keeps it: they are for a program to build the same charts again and say nothing the rest does not. \
`fills` and `trades` are null on a chart that does not show fills, which says nothing about whether there were any. \
Bars are the real prices whatever the chart's style.";

/// What of a chart's settings is said. A list of what goes in rather than of
/// what stays out, so that nothing about who trades it, or the login its data
/// comes by, is ever in there by being new.
const SETTINGS: [&str; 24] = [
    "title", "symbol", "suffix", "display", "resolution", "style", "bar_style", "bars", "colouring", "hollow_up", "swapped", "session",
    "continuous", "grid", "auto_scale", "log_scale", "indicators_shown", "drawings_shown", "legend", "linked", "show_drawings", "template",
    "compare", "shows_fills",
];

/// The most bars a footprint is given for, the newest: each is a row a price.
const FOOTPRINT_BARS: usize = 200;

pub struct Ask<'a> {
    /// The chart the range was chosen on, by id.
    pub chart: u32,
    pub from: i64,
    /// Not included. `None` is the end of that chart's newest bar.
    pub to: Option<i64>,
    pub note: &'a str,
}

/// The charts of `workspace`'s open chartbook over the range, as JSON text.
/// Refused when the chart asked about has no bars there.
pub fn gather(workspace: &Workspace, live: &dyn Live, ask: &Ask) -> Result<String, Fault> {
    let at = workspace.active();
    let book = workspace.book(at)?;
    let mut over = RangeAsk { chosen_on: ask.chart, from: ask.from, to: ask.to.unwrap_or(i64::MAX) };
    let chosen = live.read_range(ask.chart, &over)?;
    let Some((_, end)) = chosen.span else {
        return Err(Fault::not_found(format!("{} has no bars in that range", chosen.values.label)));
    };
    if ask.to.is_none() {
        over.to = end;
    }
    let mut selected = Value::Null;
    let mut rows = Vec::new();
    let mut names = HashMap::new();
    // In the order they are laid out, which is what `pos:` counts.
    for (position, id) in charts::leaves(&book["layout"]).into_iter().enumerate() {
        let Some(pane) = charts::panes(book).iter().find(|pane| pane["id"].as_u64() == Some(u64::from(id))) else {
            continue;
        };
        let name = format!("pos:{position}");
        if id == ask.chart {
            selected = json!(name);
        }
        names.insert(id, name.clone());
        let read = live.read_range(id, &over)?;
        rows.push(chart_json(&name, id == ask.chart, pane, &read, &over));
    }
    let zone = chosen.values.zone;
    let out = json!({
        "type": "omacharts.time-range",
        "version": VERSION,
        "app_version": crate::launch::VERSION,
        "about": ABOUT,
        "note": ask.note.trim(),
        "selected": selected,
        "range": {
            "from": over.from,
            "to": over.to,
            "from_when": spell_moment(over.from, zone),
            "to_when": spell_moment(over.to, zone),
            "zone": zone.name(),
        },
        "chartbook": workspace.name_of(at),
        "layout": arranged(&book["layout"], &names),
        "charts": rows,
    });
    Ok(out.to_string())
}

/// The layout with its charts by the names they go by here, and without
/// those that are not. A split with one side left is that side.
fn arranged(node: &Value, names: &HashMap<u32, String>) -> Value {
    if let Some(id) = node["leaf"].as_u64() {
        return names.get(&(id as u32)).map_or(Value::Null, |name| json!({"chart": name}));
    }
    let split = &node["split"];
    if !split.is_object() {
        return Value::Null;
    }
    match (arranged(&split["first"], names), arranged(&split["second"], names)) {
        (Value::Null, only) | (only, Value::Null) => only,
        (first, second) => json!({"split": {
            "horizontal": split["horizontal"].as_bool().unwrap_or(true),
            "ratio": split["ratio"].as_f64().unwrap_or(0.5),
            "first": first,
            "second": second,
        }}),
    }
}

/// What the chart is made of, whole, to build it again: its indicators, the
/// `drawings` said of it and where it is scrolled to. A drawing carries the
/// look it has, as the configurations it may follow are this install's own.
fn setup(read: &RangeRead, drawings: &[&Drawing]) -> Value {
    let drawings: Vec<Drawing> = drawings
        .iter()
        .map(|drawing| Drawing {
            config: None,
            style: Some(drawing.style(&read.looks).clone()),
            origin: None,
            ..(*drawing).clone()
        })
        .collect();
    json!({
        "indicators": read.indicators,
        "drawings": drawings,
        "screen": read.screen.map(|(from, to, low, high)| json!({"from": from, "to": to, "low": low, "high": high})),
    })
}

fn chart_json(name: &str, selected: bool, pane: &Value, read: &RangeRead, over: &RangeAsk) -> Value {
    let (zone, places) = (read.values.zone, read.values.places);
    let when = |ts: i64| spell_moment(ts, zone);
    let price = |value: f64| reading::price(Some(value), places);
    // A day's bar is a date, whichever moment its feed stamps it with.
    let intraday = read.values.intraday;
    let opens = |ts: i64| match chrono::DateTime::from_timestamp(ts, 0) {
        Some(at) if !intraday => at.format("%Y-%m-%d").to_string(),
        _ => when(ts),
    };
    // What is drawn beside the bars is said for as long as the bars last.
    let (first, last) = read.covers.unwrap_or((over.from, over.to));
    let (from, to) = (first.min(over.from), last.max(over.to));
    let inside = |ts: i64| (from..to).contains(&ts);

    let all: Value = serde_json::from_str(&pane_json(pane)).unwrap_or_default();
    let settings: Map<String, Value> = SETTINGS.iter().map(|name| (name.to_string(), all[*name].clone())).collect();
    let fills_shown = settings.get("shows_fills") == Some(&json!(true));
    let drawn: Vec<(&Drawing, bool)> = read
        .drawings
        .iter()
        .map(|drawing| (drawing, read.on_screen.contains(&drawing.id)))
        .filter(|(drawing, on_screen)| *on_screen || reaches(drawing, from, to))
        .collect();
    let setup = setup(read, &drawn.iter().map(|(drawing, _)| *drawing).collect::<Vec<_>>());
    let drawings: Vec<Value> = drawn
        .into_iter()
        .map(|(drawing, on_screen)| {
            let mut out = drawing_json(drawing, &read.looks, zone);
            out["in_range"] = json!(reaches(drawing, over.from, over.to));
            out["on_screen"] = json!(on_screen);
            if let Some((_, line)) = read.anchored.iter().find(|(id, _)| *id == drawing.id) {
                out["values"] = line.iter().map(|(ts, value)| json!([ts, price(*value)])).collect();
            }
            out
        })
        .collect();
    let fills: Vec<Value> = read
        .fills
        .marks
        .iter()
        .filter(|fill| inside(fill.ts))
        .map(|fill| {
            json!({
                "t": fill.ts, "when": when(fill.ts), "side": if fill.buy { "buy" } else { "sell" },
                "price": fill.price, "opens": fill.opens, "closes": fill.closes,
            })
        })
        .collect();
    let trips: Vec<Value> = read
        .fills
        .trips
        .iter()
        .filter(|trip| trip.from.0 < to && trip.to.0 >= from)
        .map(|trip| {
            let end = |(ts, price): (i64, f64)| json!({"t": ts, "when": when(ts), "price": price});
            json!({"entry": end(trip.from), "exit": end(trip.to), "won": trip.won})
        })
        .collect();
    // Bar for bar beside the chart's own.
    let kept = read.bars.first().map_or(from, |bar| bar.ts)..to;
    let compared: Vec<Value> = read
        .compared
        .iter()
        .map(|(symbol, bars)| {
            let bars: Vec<Value> = bars.iter().filter(|bar| kept.contains(&bar.ts)).map(|bar| json!([bar.ts, bar.close])).collect();
            json!({"symbol": symbol, "fields": ["t", "c"], "bars": bars})
        })
        .collect();
    json!({
        "chart": name,
        "selected": selected,
        "symbol": read.values.symbol,
        "resolution": read.values.timeframe,
        "zone": zone.name(),
        "tick_size": read.tick,
        "settings": settings,
        "held": read.held.map(|(first, last)| json!({"from": first, "to": last, "from_when": opens(first), "to_when": opens(last)})),
        "context": read.around,
        "in_range": summary(&read.within, places, &opens),
        "bars_left_out": read.left_out,
        "newest_bar_included": read.newest,
        "fields": ["t", "when", "o", "h", "l", "c", "v"],
        "bars": read.bars.iter().map(|bar| {
            json!([bar.ts, opens(bar.ts), price(bar.open), price(bar.high), price(bar.low), price(bar.close), amount(bar.volume)])
        }).collect::<Vec<_>>(),
        "indicators": indicators(read),
        "drawings": drawings,
        "fills": fills_shown.then_some(fills),
        "trades": fills_shown.then_some(trips),
        "compared": compared,
        "setup": setup,
    })
}

/// The bars that reach into the range as one, or null where there are none.
fn summary(bars: &[Bar], places: usize, when: &impl Fn(i64) -> String) -> Value {
    let (Some(first), Some(last)) = (bars.first(), bars.last()) else { return Value::Null };
    let price = |value: f64| reading::price(Some(value), places);
    let high = bars.iter().map(|bar| bar.high).fold(f64::MIN, f64::max);
    let low = bars.iter().map(|bar| bar.low).fold(f64::MAX, f64::min);
    let change = last.close - first.open;
    json!({
        "bars": bars.len(),
        "first": first.ts,
        "last": last.ts,
        "first_when": when(first.ts),
        "last_when": when(last.ts),
        "open": price(first.open),
        "high": price(high),
        "low": price(low),
        "close": price(last.close),
        "volume": amount(bars.iter().map(|bar| bar.volume).sum()),
        "change": price(change),
        "change_percent": (first.open != 0.0).then(|| (change / first.open.abs() * 10_000.0).round() / 100.0),
    })
}

/// A volume, whole where it is whole: a coin trades in fractions.
fn amount(volume: f64) -> Value {
    match volume.fract() == 0.0 && volume.abs() < 9e15 {
        true => json!(volume as i64),
        false => json!((volume * 1e6).round() / 1e6),
    }
}

/// Every indicator on the chart, with its settings and what it reads over
/// the bars. One with nothing to read, as session times has, is its settings.
fn indicators(read: &RangeRead) -> Vec<Value> {
    let settings = |id: Option<u64>| read.settings.iter().find(|(own, _)| id == Some(u64::from(*own)));
    let mut said = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for entry in &read.values.entries {
        let id = entry.fields["id"].as_u64();
        let mut fields = entry.fields.as_object().cloned().unwrap_or_default();
        if let Some((_, own)) = settings(id) {
            fields.insert("settings".into(), own.clone());
        }
        if let Some(footprint) = &entry.footprint {
            let mut footprint = footprint.clone();
            let over = footprint.bars.len().saturating_sub(FOOTPRINT_BARS);
            footprint.bars.drain(..over);
            fields.insert("bars_left_out".into(), json!(over));
            if let Value::Object(rows) = reading::footprint_json(&footprint, read.values.places) {
                fields.extend(rows);
            }
        }
        said.extend(id);
        out.push(Value::Object(fields));
    }
    for (id, own) in read.settings.iter().filter(|(id, _)| !said.contains(&u64::from(*id))) {
        let mut fields = Map::new();
        fields.insert("id".into(), json!(id));
        fields.insert("kind".into(), own["kind"].clone());
        fields.insert("settings".into(), own.clone());
        out.push(Value::Object(fields));
    }
    out
}

/// Whether any of `drawing` is between `from` and `to`. An anchored
/// VWAP runs on from its anchor.
fn reaches(drawing: &Drawing, from: i64, to: i64) -> bool {
    let corners = drawing.corners();
    let first = corners.iter().map(|corner| corner.ts).min().unwrap_or(drawing.from.ts);
    let last = corners.iter().map(|corner| corner.ts).max().unwrap_or(drawing.to.ts);
    match drawing.kind {
        DrawingKind::Vwap => drawing.from.ts < to,
        _ => first < to && last >= from,
    }
}
