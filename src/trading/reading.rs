//! What a chart says in numbers, for a program rather than an eye: its
//! bars, each indicator's latest values, and the levels a trader reads off
//! it — the session's VWAP and its bands, the volume profile's point of
//! control and value area, this session's and the last one's range.
//!
//! Written terse on purpose: a price carries the places its step has and
//! no more, so an agent reading it every half minute reads little.

use omacharts_chart::Drawn;
use omacharts_engine::Bar;
use omacharts_engine::indicators::{Kind, Output};
use serde_json::{Value, json};

/// `price` with as many places as `places` and none it does not need:
/// 7612.25, 7612.5, 7612.
pub fn num(price: f64, places: usize) -> String {
    let text = format!("{price:.places$}");
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text,
    }
}

/// How many places a price stepping `tick` has.
pub fn places(tick: Option<f64>) -> usize {
    tick.filter(|tick| tick.is_finite() && *tick > 0.0).map_or(2, |tick| omacharts_engine::on_tick(0.0, tick).1 as usize)
}

/// A price as a JSON number on its step, or null.
pub fn price(value: Option<f64>, places: usize) -> Value {
    match value.filter(|value| value.is_finite()) {
        Some(value) => {
            let scale = 10f64.powi(places as i32);
            json!((value * scale).round() / scale)
        }
        None => Value::Null,
    }
}

fn last(values: &[Option<f64>]) -> Option<f64> {
    values.last().copied().flatten()
}

/// A chart on screen in numbers, as the window read it.
#[derive(Clone, Debug)]
pub struct ChartRead {
    /// What the chart is called back: `pos:0 ES 15m in "Futures"`.
    pub label: String,
    pub symbol: String,
    /// Its resolution, `15m`.
    pub timeframe: String,
    /// A bar is shorter than a day.
    pub intraday: bool,
    /// How many places its prices have.
    pub places: usize,
    /// The clock it reads time on.
    pub zone: chrono_tz::Tz,
    /// Its last bars, oldest first; the last one may still be forming.
    pub bars: Vec<Bar>,
    /// Each indicator's latest values: see [`values`].
    pub values: Vec<Value>,
    pub levels: Levels,
}

/// The levels read off a chart. Each `None` where the chart has nothing
/// to read it from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub vwap: Option<f64>,
    /// Each enabled band of the VWAP, innermost first: deviations, upper,
    /// lower.
    pub bands: Vec<(f64, f64, f64)>,
    pub poc: Option<f64>,
    pub vah: Option<f64>,
    pub val: Option<f64>,
    /// The volume profile's strongest high-volume nodes and the deepest
    /// low-volume ones, at most [`NODES_READ`] of each, lowest price first.
    pub hvn: Vec<f64>,
    pub lvn: Vec<f64>,
    /// This session's high and low.
    pub high: Option<f64>,
    pub low: Option<f64>,
    /// The session before's high, low and close.
    pub prior: Option<(f64, f64, f64)>,
}

/// How many of a profile's nodes of each kind the levels carry: the
/// strongest, so a line read every half minute names the shelves that
/// matter and stays one line.
pub const NODES_READ: usize = 2;

/// The prices of the strongest `NODES_READ` of `nodes`, lowest first.
fn strongest(profile: &omacharts_engine::indicators::Profile, nodes: &[omacharts_engine::indicators::profile::Node]) -> Vec<f64> {
    let mut nodes: Vec<_> = nodes.iter().collect();
    nodes.sort_by(|a, b| b.strength.total_cmp(&a.strength));
    let mut prices: Vec<f64> = nodes.iter().take(NODES_READ).filter_map(|node| profile.rows.get(node.row)).map(|row| row.low).collect();
    prices.sort_by(f64::total_cmp);
    prices
}

/// The trading day `at` falls in: CME's, which starts at 5 p.m. Chicago
/// time, named by the date it ends on.
fn trading_day(at: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDate {
    let chicago = at.with_timezone(&chrono_tz::America::Chicago);
    (chicago + chrono::Duration::hours(7)).date_naive()
}

/// The session a bar at `ts` belongs to: the trading day, CME's.
fn session_of(ts: i64) -> Option<chrono::NaiveDate> {
    chrono::DateTime::from_timestamp(ts, 0).map(trading_day)
}

/// The levels of a chart with `bars`, drawing `drawn`; `intraday` when a
/// bar is shorter than a day, where sessions are told apart.
pub fn levels(bars: &[Bar], drawn: &[Drawn], intraday: bool) -> Levels {
    let mut levels = Levels::default();
    for one in drawn.iter().filter(|one| one.indicator.visible) {
        match (&one.indicator.kind, &one.output) {
            (Kind::Vwap, Output::Bands(bands)) if levels.vwap.is_none() => {
                levels.vwap = last(&bands.center);
                levels.bands = bands
                    .bands
                    .iter()
                    .filter(|band| band.enabled)
                    .filter_map(|band| Some((band.deviations, last(&band.upper)?, last(&band.lower)?)))
                    .collect();
            }
            (Kind::Vwap, Output::Line(line)) if levels.vwap.is_none() => levels.vwap = last(line),
            (Kind::VolumeProfile, Output::Profiles(profiles)) if levels.poc.is_none() => {
                if let Some(profile) = profiles.last().filter(|profile| !profile.rows.is_empty()) {
                    let (val, vah) = profile.value_area_bounds();
                    levels.poc = Some(profile.poc_price());
                    levels.vah = Some(vah);
                    levels.val = Some(val);
                    let nodes = profile.nodes();
                    levels.hvn = strongest(profile, &nodes.high);
                    levels.lvn = strongest(profile, &nodes.low);
                }
            }
            _ => {}
        }
    }
    if intraday && let Some(now) = bars.last().and_then(|bar| session_of(bar.ts)) {
        let today: Vec<&Bar> = bars.iter().rev().take_while(|bar| session_of(bar.ts) == Some(now)).collect();
        levels.high = today.iter().map(|bar| bar.high).reduce(f64::max);
        levels.low = today.iter().map(|bar| bar.low).reduce(f64::min);
        let before = &bars[..bars.len() - today.len()];
        if let Some(then) = before.last().and_then(|bar| session_of(bar.ts)) {
            let prior: Vec<&Bar> = before.iter().rev().take_while(|bar| session_of(bar.ts) == Some(then)).collect();
            let high = prior.iter().map(|bar| bar.high).reduce(f64::max);
            let low = prior.iter().map(|bar| bar.low).reduce(f64::min);
            if let (Some(high), Some(low), Some(close)) = (high, low, before.last().map(|bar| bar.close)) {
                levels.prior = Some((high, low, close));
            }
        }
    }
    levels
}

impl Levels {
    /// One line: `vwap 7605.5 b1 7600.25/7610.75 poc 7608 vah 7612 val 7601 hvn 7590,7608 lvn 7598 hi 7615 lo 7598 prev 7620/7590/7601`.
    pub fn text(&self, places: usize) -> String {
        let n = |price: f64| num(price, places);
        let mut parts = Vec::new();
        if let Some(vwap) = self.vwap {
            parts.push(format!("vwap {}", n(vwap)));
        }
        for (deviations, upper, lower) in &self.bands {
            parts.push(format!("{}sd {}/{}", num(*deviations, 2), n(*upper), n(*lower)));
        }
        for (name, value) in [("poc", self.poc), ("vah", self.vah), ("val", self.val)] {
            if let Some(value) = value {
                parts.push(format!("{name} {}", n(value)));
            }
        }
        for (name, prices) in [("hvn", &self.hvn), ("lvn", &self.lvn)] {
            if !prices.is_empty() {
                parts.push(format!("{name} {}", prices.iter().map(|price| n(*price)).collect::<Vec<_>>().join(",")));
            }
        }
        for (name, value) in [("hi", self.high), ("lo", self.low)] {
            if let Some(value) = value {
                parts.push(format!("{name} {}", n(value)));
            }
        }
        if let Some((high, low, close)) = self.prior {
            parts.push(format!("prev h{} l{} c{}", n(high), n(low), n(close)));
        }
        parts.join(" ")
    }

    pub fn json(&self, places: usize) -> Value {
        let p = |value: Option<f64>| price(value, places);
        let bands: Vec<Value> = self
            .bands
            .iter()
            .map(|(deviations, upper, lower)| json!({"sd": deviations, "up": p(Some(*upper)), "dn": p(Some(*lower))}))
            .collect();
        json!({
            "vwap": p(self.vwap),
            "bands": bands,
            "poc": p(self.poc),
            "vah": p(self.vah),
            "val": p(self.val),
            "hvn": self.hvn.iter().map(|price| p(Some(*price))).collect::<Vec<_>>(),
            "lvn": self.lvn.iter().map(|price| p(Some(*price))).collect::<Vec<_>>(),
            "hi": p(self.high),
            "lo": p(self.low),
            "prev": self.prior.map(|(high, low, close)| json!({"h": p(Some(high)), "l": p(Some(low)), "c": p(Some(close))})),
        })
    }
}

/// Each indicator on a chart with its latest values, as `chart values`
/// gives them.
pub fn values(drawn: &[Drawn], places: usize, label: impl Fn(&Drawn) -> String) -> Vec<Value> {
    let p = |value: Option<f64>| price(value, places);
    drawn
        .iter()
        .filter_map(|one| {
            let mut row = json!({
                "id": one.indicator.id,
                "kind": one.indicator.kind.key(),
                "label": label(one),
                "visible": one.indicator.visible,
            });
            let fields = match &one.output {
                Output::Line(line) => json!({"value": p(last(line))}),
                Output::Bands(bands) => json!({
                    "value": p(last(&bands.center)),
                    "bands": bands.bands.iter().filter(|band| band.enabled).map(|band| json!({
                        "deviations": band.deviations,
                        "upper": p(last(&band.upper)),
                        "lower": p(last(&band.lower)),
                    })).collect::<Vec<_>>(),
                }),
                Output::Profiles(profiles) => match profiles.last().filter(|profile| !profile.rows.is_empty()) {
                    Some(profile) => {
                        let (val, vah) = profile.value_area_bounds();
                        json!({
                            "from": profile.start_ts,
                            "to": profile.end_ts,
                            "poc": p(Some(profile.poc_price())),
                            "vah": p(Some(vah)),
                            "val": p(Some(val)),
                            "volume": profile.total_volume.round(),
                        })
                    }
                    None => json!({"poc": null, "vah": null, "val": null}),
                },
                Output::MarketProfiles(profiles) => match profiles.last() {
                    Some(market) => json!({
                        "from": market.profile.start_ts,
                        "to": market.profile.end_ts,
                        "poc": p(Some(market.reading.poc)),
                        "vah": p(Some(market.reading.vah)),
                        "val": p(Some(market.reading.val)),
                        "tpos": market.profile.total_volume,
                        "row_ticks": market.row_ticks,
                    }),
                    None => json!({"poc": null, "vah": null, "val": null}),
                },
                Output::Volume { values, .. } => json!({"value": values.last()}),
                Output::Pane(pane) => json!({
                    "value": last(&pane.values),
                    "signal": pane.signal.as_deref().and_then(last),
                    "histogram": pane.histogram.as_deref().and_then(last),
                }),
                Output::Time(_) => return None,
                Output::Unmet(why) => json!({"unmet": why}),
                // Drawn from the ladders and the prints, with no series of
                // their own to read back: their settings are in `indicator list`.
                Output::Footprint | Output::LargeOrders => json!({}),
            };
            if let (Some(row), Value::Object(fields)) = (row.as_object_mut(), fields) {
                row.extend(fields);
            }
            Some(row)
        })
        .collect()
}

/// What `chart values` asks of a chart: which indicators (every one, with
/// neither list given), and either their latest values or, with `pick`,
/// each of those bars' readings.
#[derive(Clone, Debug, Default)]
pub struct ValuesAsk {
    pub pick: Option<omacharts_chart::BarPick>,
    pub kinds: Vec<Kind>,
    pub ids: Vec<u32>,
    /// Ticks a footprint's rows hold, or its own.
    pub row_ticks: Option<u32>,
}

impl ValuesAsk {
    /// Whether `indicator` is one asked for.
    pub fn wants(&self, id: u32, kind: Kind) -> bool {
        (self.kinds.is_empty() && self.ids.is_empty()) || self.ids.contains(&id) || self.kinds.contains(&kind)
    }
}

/// The most bars of a chart a stretch of time gives, the newest of them. Six
/// weeks picked on a daily chart are ten thousand five-minute bars, more than
/// anybody can paste.
pub const MOST_BARS: usize = 1000;

/// What a stretch of time asks of one chart: see [`crate::cli::context`].
#[derive(Clone, Copy, Debug)]
pub struct RangeAsk {
    /// The chart the stretch was chosen on. One with longer bars than it is
    /// read with a screenful around them.
    pub chosen_on: u32,
    pub from: i64,
    /// Not included.
    pub to: i64,
}

/// What one chart holds over a stretch of time.
#[derive(Clone, Debug)]
pub struct RangeRead {
    /// Its bars over the stretch, oldest first, and those around it.
    pub bars: Vec<Bar>,
    /// When the first of those opens and the last ends.
    pub covers: Option<(i64, i64)>,
    /// The bars that reach into the stretch, every one of them.
    pub within: Vec<Bar>,
    /// When the first of those opens and the last ends.
    pub span: Option<(i64, i64)>,
    /// How many of those, the oldest, [`bars`](Self::bars) leaves out: see
    /// [`MOST_BARS`].
    pub left_out: usize,
    /// Read with a screenful around the stretch.
    pub around: bool,
    /// The last of the bars is the chart's newest, which may still form.
    pub newest: bool,
    /// The first and last bar the chart holds.
    pub held: Option<(i64, i64)>,
    pub tick: Option<f64>,
    /// Each indicator's readings over those bars.
    pub values: ValuesRead,
    /// Each indicator's settings, by its id.
    pub settings: Vec<(u32, Value)>,
    /// Each indicator whole, as the chart keeps it.
    pub indicators: Vec<omacharts_engine::Indicator>,
    /// Where it is scrolled to: from, to, and the lowest and highest price.
    pub screen: Option<(i64, i64, f64, f64)>,
    pub drawings: Vec<omacharts_engine::Drawing>,
    /// Those the chart shows where it is scrolled to now, by id.
    pub on_screen: Vec<i64>,
    pub looks: omacharts_engine::Configurations,
    /// What each anchored VWAP among the drawings reads, by its id.
    pub anchored: Vec<(i64, Vec<(i64, f64)>)>,
    pub fills: omacharts_chart::Executions,
    /// Each compared market's bars.
    pub compared: Vec<(String, Vec<Bar>)>,
}

/// What `chart stream` asks of a chart: which indicators, as
/// [`ValuesAsk`] says without a pick, how often to say them and for how
/// long, and where to.
pub struct StreamAsk {
    pub chart: u32,
    pub want: ValuesAsk,
    /// An update at most this often; zero, every change.
    pub every: std::time::Duration,
    /// Stop after this many updates and closes.
    pub count: Option<u64>,
    /// Stop after this long.
    pub lasting: Option<std::time::Duration>,
    /// The reading process's name on the session bus, to stop when it goes.
    pub caller: Option<String>,
    pub sink: Option<std::rc::Rc<dyn crate::cli::Sink>>,
}

/// One indicator read out: its id, kind, label and visibility with what it
/// reads, and for a footprint its bars to write out.
#[derive(Clone, Debug)]
pub struct Entry {
    pub fields: Value,
    pub footprint: Option<omacharts_chart::FootprintRead>,
}

/// A chart's indicators in numbers, as `chart values` writes them.
#[derive(Clone, Debug)]
pub struct ValuesRead {
    pub label: String,
    pub symbol: String,
    pub timeframe: String,
    pub intraday: bool,
    pub places: usize,
    pub zone: chrono_tz::Tz,
    /// Each bar's readings rather than the latest.
    pub ranged: bool,
    pub entries: Vec<Entry>,
    /// Read off the chart with the latest values only.
    pub levels: Option<Levels>,
}

/// A MACD's reading as the library names its fields.
pub fn macd_json(value: omacharts_engine::studies::MacdValue) -> Value {
    json!({"line": value.line, "signal": value.signal, "histogram": value.histogram})
}

/// A stochastic's reading as the library names its fields.
pub fn stochastic_json(value: omacharts_engine::studies::StochasticValue) -> Value {
    json!({"k": value.k, "d": value.d})
}

/// A bar of a delta as the library names its fields.
pub fn delta_json(bar: &omacharts_engine::studies::DeltaBar) -> Value {
    json!({"open": bar.open, "high": bar.high, "low": bar.low, "close": bar.close, "estimated": bar.estimated, "starts": bar.starts})
}

/// What `kind`'s `output` reads at bar `i`, in the library's field names:
/// see the readings table in `omacharts_studies`. None where it reads
/// nothing there; whole periods, footprints and large orders are read
/// another way ([`profiles_json`], the chart's footprint and orders).
pub fn reading_at(kind: Kind, output: &Output, i: usize, places: usize) -> Option<Value> {
    let p = |value: Option<f64>| price(value, places);
    let at = |values: &[Option<f64>]| values.get(i).copied().flatten();
    match output {
        Output::Line(line) => at(line).map(|value| json!({"value": p(Some(value))})),
        Output::Bands(bands) => at(&bands.center).map(|center| {
            json!({
                "center": p(Some(center)),
                "bands": bands.bands.iter().filter(|band| band.enabled).map(|band| json!({
                    "deviations": band.deviations,
                    "upper": p(at(&band.upper)),
                    "lower": p(at(&band.lower)),
                })).collect::<Vec<_>>(),
            })
        }),
        Output::Volume { values, .. } => values.get(i).map(|value| json!({"value": value})),
        Output::Pane(pane) => match (kind, &pane.delta) {
            (_, Some(delta)) => delta.get(i).map(delta_json),
            (Kind::Macd, None) => at(&pane.values).map(|line| {
                macd_json(omacharts_engine::studies::MacdValue {
                    line,
                    signal: pane.signal.as_deref().and_then(at),
                    histogram: pane.histogram.as_deref().and_then(at),
                })
            }),
            (Kind::Stochastic, None) => at(&pane.values)
                .map(|k| stochastic_json(omacharts_engine::studies::StochasticValue { k, d: pane.signal.as_deref().and_then(at) })),
            _ => at(&pane.values).map(|value| json!({"value": value})),
        },
        _ => None,
    }
}

/// Each period's profile that reaches into the bars `range` indexes, as
/// `chart values` gives a volume or market profile's latest.
pub fn profiles_json(output: &Output, range: std::ops::Range<usize>, places: usize) -> Option<Vec<Value>> {
    let p = |value: f64| price(Some(value), places);
    let within = |first: usize, last: usize| last >= range.start && first < range.end;
    match output {
        Output::Profiles(profiles) => Some(
            profiles
                .iter()
                .filter(|profile| !profile.rows.is_empty() && within(profile.first_bar, profile.last_bar))
                .map(|profile| {
                    let (val, vah) = profile.value_area_bounds();
                    json!({"from": profile.start_ts, "to": profile.end_ts, "poc": p(profile.poc_price()), "vah": p(vah), "val": p(val), "volume": profile.total_volume.round()})
                })
                .collect(),
        ),
        Output::MarketProfiles(profiles) => Some(
            profiles
                .iter()
                .filter(|market| within(market.profile.first_bar, market.profile.last_bar))
                .map(|market| {
                    json!({
                        "from": market.profile.start_ts,
                        "to": market.profile.end_ts,
                        "poc": p(market.reading.poc),
                        "vah": p(market.reading.vah),
                        "val": p(market.reading.val),
                        "tpos": market.profile.total_volume,
                        "row_ticks": market.row_ticks,
                    })
                })
                .collect(),
        ),
        _ => None,
    }
}

/// Each bar of `range`'s reading of `drawn`, with its time.
pub fn series_json(drawn: &Drawn, bars: &[Bar], range: std::ops::Range<usize>, places: usize) -> Vec<Value> {
    range
        .filter_map(|i| {
            let bar = bars.get(i)?;
            let mut row = reading_at(drawn.indicator.kind, &drawn.output, i, places)?;
            if let Some(fields) = row.as_object_mut() {
                fields.insert("time".into(), json!(bar.ts));
            }
            Some(row)
        })
        .collect()
}

/// Large orders, oldest first: when the first fill printed (unix seconds,
/// and nanoseconds), the size-weighted price, size, side, fills and whether
/// it printed in regular hours.
pub fn orders_json(orders: &[omacharts_engine::studies::orders::Placed], tick_size: f64, places: usize) -> Vec<Value> {
    use omacharts_engine::studies::orders::Aggressor;
    orders
        .iter()
        .map(|placed| {
            let order = &placed.order;
            json!({
                "time": order.ts_nanos.div_euclid(1_000_000_000),
                "time_ns": order.ts_nanos,
                "price": price(Some(order.tick * tick_size), places),
                "size": order.size,
                "side": match order.side { Aggressor::Buy => "buy", Aggressor::Sell => "sell", Aggressor::Unknown => "unknown" },
                "fills": order.fills,
                "regular": placed.regular,
            })
        })
        .collect()
}

/// `fields` as `name value` pairs, a band as `2sd upper/lower`, leaving
/// out what names the indicator, its time and nulls.
fn fields_text(fields: &Value, places: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    let Some(object) = fields.as_object() else { return String::new() };
    for (key, field) in object {
        if matches!(key.as_str(), "id" | "kind" | "label" | "visible" | "time" | "bars" | "profiles" | "orders") || field.is_null() {
            continue;
        }
        if let (Some(bands), "bands") = (field.as_array(), key.as_str()) {
            for band in bands {
                let at = |name: &str| band[name].as_f64().map_or("-".to_string(), |n| num(n, places));
                out.push(format!("{}sd {}/{}", at("deviations"), at("upper"), at("lower")));
            }
            continue;
        }
        out.push(format!("{key} {field}"));
    }
    out.join(" ")
}

/// Unix seconds as the chart's clock reads them: `HH:MM` (with seconds
/// when `seconds`) for intraday bars, the date for longer ones.
fn clock(ts: i64, read: &ValuesRead, seconds: bool) -> String {
    let at = chrono::DateTime::from_timestamp(ts, 0).map(|at| at.with_timezone(&read.zone));
    match (at, read.intraday, seconds) {
        (Some(at), true, false) => at.format("%m-%d %H:%M").to_string(),
        (Some(at), true, true) => at.format("%m-%d %H:%M:%S").to_string(),
        (Some(at), false, _) => at.format("%Y-%m-%d").to_string(),
        (None, ..) => ts.to_string(),
    }
}

/// One indicator of `chart values` as terse text: its label and latest
/// reading on a line, or its label and then a line a bar, a profile or an
/// order.
pub fn entry_text(entry: &Entry, read: &ValuesRead) -> String {
    let fields = &entry.fields;
    let label = fields["label"].as_str().unwrap_or("");
    if let Some(footprint) = &entry.footprint {
        return format!("{label}\n{}", footprint_text(footprint, read.places, read.intraday, read.zone));
    }
    let mut out = format!("{label} {}\n", fields_text(fields, read.places));
    for bar in fields["bars"].as_array().into_iter().flatten() {
        out.push_str(&format!("{} {}\n", clock(bar["time"].as_i64().unwrap_or(0), read, false), fields_text(bar, read.places)));
    }
    for profile in fields["profiles"].as_array().into_iter().flatten() {
        let from = clock(profile["from"].as_i64().unwrap_or(0), read, false);
        let mut rest = profile.clone();
        if let Some(object) = rest.as_object_mut() {
            object.remove("from");
            object.remove("to");
        }
        out.push_str(&format!("{from} {}\n", fields_text(&rest, read.places)));
    }
    for order in fields["orders"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "{} {} {} @ {}\n",
            clock(order["time"].as_i64().unwrap_or(0), read, true),
            order["side"].as_str().unwrap_or(""),
            order["size"],
            order["price"],
        ));
    }
    out
}

/// A bar as `[time, open, high, low, close, volume]`, prices on their step.
pub fn bar_json(bar: &Bar, places: usize) -> Value {
    let p = |value: f64| price(Some(value), places);
    json!([bar.ts, p(bar.open), p(bar.high), p(bar.low), p(bar.close), bar.volume.round()])
}

/// Bars as a terse table, one a line: time, open, high, low, close,
/// volume. The time is `HH:MM` in `zone` for bars shorter than a day, the
/// date for longer.
pub fn bars_text(bars: &[Bar], places: usize, intraday: bool, zone: chrono_tz::Tz) -> String {
    let mut out = String::new();
    for bar in bars {
        let at = chrono::DateTime::from_timestamp(bar.ts, 0).map(|at| at.with_timezone(&zone));
        let time = match (at, intraday) {
            (Some(at), true) => at.format("%H:%M").to_string(),
            (Some(at), false) => at.format("%m-%d").to_string(),
            (None, _) => bar.ts.to_string(),
        };
        let n = |price: f64| num(price, places);
        out.push_str(&format!("{time} {} {} {} {} {}\n", n(bar.open), n(bar.high), n(bar.low), n(bar.close), bar.volume.round()));
    }
    out
}

/// A footprint read out, bar by bar, as `chart values --footprint --json`
/// writes it: see `doc/cli.md` for the schema. A row's `low` and `high`
/// are the first and last price it covers; `poc` is the low of the bar's
/// most traded row.
pub fn footprint_json(read: &omacharts_chart::FootprintRead, places: usize) -> Value {
    let tick = read.tick_size;
    let step = read.row_ticks as i32;
    let at = |t: i32| price(Some(omacharts_engine::ladders::to_price(t, tick)), places);
    let bars: Vec<Value> = read
        .bars
        .iter()
        .map(|one| {
            let bar = &one.bar;
            let p = |value: f64| price(Some(value), places);
            let rows: Vec<Value> = one
                .rows
                .iter()
                .map(|row| {
                    let s = &row.sides;
                    json!({
                        "low": at(row.low_tick),
                        "high": at(row.low_tick + step - 1),
                        "at_bid": s.at_bid,
                        "at_ask": s.at_ask,
                        "delta": s.delta(),
                        "total": s.total(),
                        "trades": s.trades,
                    })
                })
                .collect();
            json!({
                "time": bar.ts,
                "open": p(bar.open),
                "high": p(bar.high),
                "low": p(bar.low),
                "close": p(bar.close),
                "volume": bar.volume.round(),
                "delta": one.totals.delta(),
                "poc": one.poc.map_or(Value::Null, at),
                "rows": rows,
            })
        })
        .collect();
    json!({"tick_size": tick, "row_ticks": read.row_ticks, "bars": bars})
}

/// The same as a terse table: a line a bar — time, open, high, low, close,
/// volume, delta, point of control — then its rows from the top, each its
/// low price, sold at the bid x bought at the ask, delta, total, trades.
pub fn footprint_text(read: &omacharts_chart::FootprintRead, places: usize, intraday: bool, zone: chrono_tz::Tz) -> String {
    let tick = read.tick_size;
    let mut out = format!("rows of {} tick{}\n", read.row_ticks, if read.row_ticks == 1 { "" } else { "s" });
    for one in &read.bars {
        let bar = &one.bar;
        let at = chrono::DateTime::from_timestamp(bar.ts, 0).map(|at| at.with_timezone(&zone));
        let time = match (at, intraday) {
            (Some(at), true) => at.format("%m-%d %H:%M").to_string(),
            (Some(at), false) => at.format("%Y-%m-%d").to_string(),
            (None, _) => bar.ts.to_string(),
        };
        let n = |price: f64| num(price, places);
        let delta = one.totals.delta();
        let poc = one.poc.map_or("-".to_string(), |t| n(omacharts_engine::ladders::to_price(t, tick)));
        out.push_str(&format!(
            "{time} {} {} {} {} vol {} delta {delta:+} poc {poc}\n",
            n(bar.open),
            n(bar.high),
            n(bar.low),
            n(bar.close),
            bar.volume.round()
        ));
        for row in one.rows.iter().rev() {
            let s = &row.sides;
            out.push_str(&format!(
                "  {} {} x {} {:+} {} {}\n",
                n(omacharts_engine::ladders::to_price(row.low_tick, tick)),
                s.at_bid,
                s.at_ask,
                s.delta(),
                s.total(),
                s.trades
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(ts: i64, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar { ts, open, high, low, close, volume: 10.0 }
    }

    /// The footprint read out keeps its schema: a bar's fields, its rows
    /// lowest first with each side, the price a row covers, and the point
    /// of control at its row's low.
    #[test]
    fn a_footprint_reads_out_in_its_schema() {
        use omacharts_chart::{FootprintBar, FootprintRead, FootprintRow};
        use omacharts_engine::studies::footprint::Sides;
        let row = |low_tick, at_bid, at_ask, unknown, trades| FootprintRow { low_tick, sides: Sides { at_bid, at_ask, unknown, trades } };
        let read = FootprintRead {
            tick_size: 0.25,
            row_ticks: 2,
            bars: vec![
                FootprintBar {
                    bar: Bar { ts: 1_700_000_040, open: 100.25, high: 101.0, low: 100.0, close: 100.75, volume: 40.0 },
                    rows: vec![row(400, 6, 2, 0, 5), row(402, 3, 20, 1, 9), row(404, 0, 8, 0, 2)],
                    poc: Some(402),
                    totals: Sides { at_bid: 9, at_ask: 30, unknown: 1, trades: 16 },
                },
                FootprintBar { bar: bar(1_700_000_100, 100.0, 100.0, 100.0, 100.0), rows: Vec::new(), poc: None, totals: Sides::default() },
            ],
        };
        let json = footprint_json(&read, 2);
        let expected: Value = serde_json::from_str(
            r#"{"bars":[{"close":100.75,"delta":21,"high":101.0,"low":100.0,"open":100.25,"poc":100.5,"rows":[{"at_ask":2,"at_bid":6,"delta":-4,"high":100.25,"low":100.0,"total":8,"trades":5},{"at_ask":20,"at_bid":3,"delta":17,"high":100.75,"low":100.5,"total":24,"trades":9},{"at_ask":8,"at_bid":0,"delta":8,"high":101.25,"low":101.0,"total":8,"trades":2}],"time":1700000040,"volume":40.0},{"close":100.0,"delta":0,"high":100.0,"low":100.0,"open":100.0,"poc":null,"rows":[],"time":1700000100,"volume":10.0}],"row_ticks":2,"tick_size":0.25}"#,
        )
        .unwrap();
        assert_eq!(json, expected);
        let text = footprint_text(&read, 2, true, chrono_tz::UTC);
        assert_eq!(
            text,
            "rows of 2 ticks\n11-14 22:14 100.25 101 100 100.75 vol 40 delta +21 poc 100.5\n  101 0 x 8 +8 8 2\n  100.5 3 x 20 +17 24 9\n  100 6 x 2 -4 8 5\n11-14 22:15 100 100 100 100 vol 10 delta +0 poc -\n"
        );
    }

    #[test]
    fn a_price_has_no_places_it_does_not_need() {
        assert_eq!(num(7612.25, 2), "7612.25");
        assert_eq!(num(7612.5, 2), "7612.5");
        assert_eq!(num(7612.0, 2), "7612");
        assert_eq!(num(1.08455, 5), "1.08455");
        assert_eq!(num(120.0, 0), "120");
        assert_eq!(places(Some(0.25)), 2);
    }

    #[test]
    fn the_trading_day_starts_at_five_in_chicago() {
        let at = |text: &str| chrono::DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&chrono::Utc);
        let day = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap();
        // 4:59 p.m. CST on the 16th is still the 16th's day; 5 p.m. is the 17th's.
        assert_eq!(trading_day(at("2026-11-16T22:59:00Z")), day("2026-11-16"));
        assert_eq!(trading_day(at("2026-11-16T23:00:00Z")), day("2026-11-17"));
        assert_eq!(trading_day(at("2026-11-17T03:00:00Z")), day("2026-11-17"));
    }

    #[test]
    fn sessions_are_told_apart_at_five_in_chicago() {
        // 2026-11-16 16:00 CST and 16:30, then 17:00 and 17:30, in UTC.
        let bars = [
            bar(1_794_866_400, 10.0, 12.0, 9.0, 11.0),
            bar(1_794_868_200, 11.0, 13.0, 10.0, 12.0),
            bar(1_794_870_000, 12.0, 14.0, 11.5, 13.0),
            bar(1_794_871_800, 13.0, 15.0, 12.5, 14.0),
        ];
        let levels = levels(&bars, &[], true);
        assert_eq!((levels.high, levels.low), (Some(15.0), Some(11.5)));
        assert_eq!(levels.prior, Some((13.0, 9.0, 12.0)));
        assert_eq!(levels.text(2), "hi 15 lo 11.5 prev h13 l9 c12");
        let daily = super::levels(&bars, &[], false);
        assert_eq!(daily.high, None, "no sessions on a daily chart");
    }

    #[test]
    fn the_levels_name_the_strongest_nodes_lowest_first() {
        use omacharts_engine::indicators::{Profile, ProfileRow};
        // Three shelves a quarter apart, the middle one the weakest.
        let shelf = |at: f64, centre: f64, height: f64| height * (-((at - centre) / 3.0).powi(2)).exp();
        let rows: Vec<ProfileRow> = (0..90)
            .map(|at| {
                let x = at as f64;
                let volume = 10.0 + shelf(x, 15.0, 1000.0) + shelf(x, 45.0, 300.0) + shelf(x, 75.0, 700.0);
                ProfileRow { low: 7500.0 + x * 0.25, high: 7500.25 + x * 0.25, volume }
            })
            .collect();
        let profile = Profile {
            start_ts: 0,
            parts: vec![0],
            end_ts: 0,
            first_bar: 0,
            last_bar: 0,
            max_volume: 1010.0,
            total_volume: 0.0,
            poc: 15,
            value_area: (10, 20),
            rows,
        };
        let nodes = profile.nodes();
        assert_eq!(nodes.high.len(), 3);
        let levels = Levels {
            poc: Some(profile.poc_price()),
            hvn: strongest(&profile, &nodes.high),
            lvn: strongest(&profile, &nodes.low),
            ..Levels::default()
        };
        assert_eq!(levels.hvn, vec![7503.75, 7518.75], "the two strongest, the weak middle one left out");
        assert_eq!(levels.lvn.len(), 2);
        let text = levels.text(2);
        assert!(text.starts_with("poc 7503.88 hvn 7503.75,7518.75 lvn 75"), "{text}");
        assert_eq!(levels.json(2)["hvn"], json!([7503.75, 7518.75]));
    }

    #[test]
    fn bars_are_a_line_each() {
        let text = bars_text(&[bar(1_794_866_400, 10.0, 12.25, 9.5, 11.0)], 2, true, chrono_tz::America::Chicago);
        assert_eq!(text, "16:00 10 12.25 9.5 11 10\n");
        assert_eq!(bar_json(&bar(5, 1.0, 2.0, 0.5, 1.5), 2), json!([5, 1.0, 2.0, 0.5, 1.5, 10.0]));
    }
}

