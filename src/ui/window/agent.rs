//! What an agent asks of the window from the command line: a snapshot of a
//! chart in a few lines, and a wait for the next thing that matters. Behind
//! the `agent-trading` feature flag, what is trading's: the chart's account,
//! position and orders in the snapshot, a stream of every order, position
//! and P&L change, and price alerts.
//!
//! Everything is answered from what the window already holds — the book
//! its sessions keep, the bars and indicators on screen — so a snapshot
//! costs no request to anybody, and an agent can ask for one every half
//! minute.
//!
//! Events are numbered as they happen and the last few hundred kept, so a
//! snapshot can hand out a token, `SEQ.BAR`, and the next one, given it,
//! says only what changed since: the bars that closed after it and the
//! events after it.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use serde_json::{Value, json};

use super::Window;
use crate::cli::trading::{Ask, Token};
use crate::cli::{Fault, Sink};
use crate::trading::{self, events, reading};
use crate::ui::pane::ChartPane;

mod stream;

/// How many events are kept for a token to be answered from.
const KEPT: usize = 512;

/// How many streams and waits may be open at once: a terminal closed
/// without a word is only noticed by writing to it, so the oldest goes.
const LISTENERS: usize = 16;

/// A fill comes as a burst — the order, then the position, then the cancel
/// of whatever was linked to it — and the trading service may tell each in
/// an update of its own. A wait woken by the first answers once the book
/// has said nothing new for this long…
const QUIET: Duration = Duration::from_millis(300);

/// …and the fill has reached the position and its bracket's other leg has
/// stopped working; or once this long has gone by regardless, saying so.
const SETTLE_AT_MOST: Duration = Duration::from_millis(1500);

/// What the window keeps for agents.
#[derive(Default)]
pub(super) struct Agent {
    /// The number of the last event.
    seq: Cell<u64>,
    log: RefCell<VecDeque<(u64, Value)>>,
    /// The book as events were last read off it; none until the first.
    seen: RefCell<Option<trading::Book>>,
    /// What was last said of each order and each position, by account and
    /// order or contract: a book that drops an order for a moment and has
    /// it again says nothing new.
    said: RefCell<std::collections::HashMap<String, Value>>,
    /// Each account's P&L as last said, and when.
    pnl_said: RefCell<Vec<(String, f64, f64)>>,
    pnl_at: Cell<Option<Instant>>,
    /// When the book last made an order or position event.
    book_moved_at: Cell<Option<Instant>>,
    listeners: RefCell<Vec<Listener>>,
    next_listener: Cell<u64>,
    alerts: RefCell<Vec<Alert>>,
    next_alert: Cell<u32>,
}

struct Listener {
    id: u64,
    sink: Rc<dyn Sink>,
    json: bool,
    kind: Kind,
}

enum Kind {
    /// `trading watch`: every event, P&L at most this often.
    Stream { pnl_every: Option<Duration> },
    /// `trading wait`: the first event that wakes it, or the time.
    Wait(Waiting),
    /// `chart stream`: one chart's readings as it moves.
    Chart(Box<stream::Charting>),
}

struct Waiting {
    chart: u32,
    bars: usize,
    since: Option<Token>,
    /// The last event before it began to wait.
    from: u64,
    /// The order or position event that woke it, and when, while the rest
    /// of its burst comes in: see [`QUIET`].
    settling: Option<(Value, Instant)>,
    /// Each price it wakes at, with the side of it the price was last on.
    crosses: Vec<(f64, Option<bool>)>,
    /// Wake when a bar after this one begins.
    bar_close: Option<i64>,
}

/// A price alert on an instrument, said once when the price crosses it.
#[derive(Clone)]
struct Alert {
    id: u32,
    /// The instrument, by its display symbol.
    symbol: String,
    price: f64,
    places: usize,
    /// Whether the price was last above it; none until a price is heard.
    above: Option<bool>,
}

impl Window {
    /// Carry out what an agent asked.
    pub fn agent_command(self: &Rc<Self>, ask: Ask) -> Result<String, Fault> {
        match ask {
            Ask::Snapshot { chart, bars, since, json } => {
                let pane = self.agent_pane(chart)?;
                Ok(self.snapshot(&pane, bars, since, json))
            }
            Ask::Watch { pnl_every, json, sink } => {
                let sink = sink.ok_or_else(|| Fault::refused("nothing to stream to: run it from a terminal".into()))?;
                let pnl_every = (pnl_every > 0).then(|| Duration::from_secs(pnl_every));
                self.agent_seen();
                let watching = json!({"ev": "watching", "seq": self.agent.seq.get()});
                sink.say(&line(&watching, json));
                self.listen(sink, json, Kind::Stream { pnl_every });
                Ok(String::new())
            }
            Ask::Wait { chart, bars, since, timeout, crosses, bar_close, json, sink } => {
                let pane = self.agent_pane(chart)?;
                self.agent_seen();
                // Already happened since the snapshot it was given: at once.
                if let Some(token) = since {
                    let missed = self
                        .agent
                        .log
                        .borrow()
                        .iter()
                        .find(|(seq, event)| *seq > token.seq && events::wakes(event))
                        .map(|(_, event)| event.clone());
                    let closed = bar_close.then(|| self.closed_bar(&pane, token.bar)).flatten();
                    if let Some(event) = missed.or(closed) {
                        let settled = !from_book(&event) || (self.book_quiet() && self.fill_told(&event, token.seq));
                        let Some(sink) = sink.filter(|_| !settled) else {
                            return Ok(self.woken(&pane, &event, bars, since, json, true));
                        };
                        // The burst it began may still be coming in.
                        let waiting = Waiting {
                            chart,
                            bars,
                            since,
                            from: token.seq,
                            settling: Some((event, Instant::now())),
                            crosses: Vec::new(),
                            bar_close: None,
                        };
                        self.listen(sink, json, Kind::Wait(waiting));
                        self.settle_later(Duration::ZERO);
                        self.settle_later(SETTLE_AT_MOST);
                        return Ok(String::new());
                    }
                }
                let last = pane.view.last_price();
                let waiting = Waiting {
                    chart,
                    bars,
                    since,
                    from: self.agent.seq.get(),
                    settling: None,
                    crosses: crosses.into_iter().map(|price| (price, last.map(|last| last > price))).collect(),
                    bar_close: bar_close.then(|| pane.view.with_bars(|bars| bars.last().map(|bar| bar.ts))).flatten(),
                };
                let Some(sink) = sink else {
                    // Nothing to answer later on: say how it stands now.
                    return Ok(self.woken(&pane, &json!({"ev": "timeout"}), bars, since, json, true));
                };
                let id = self.listen(sink, json, Kind::Wait(waiting));
                let this = Rc::downgrade(self);
                glib::timeout_add_local_once(Duration::from_secs(timeout), move || {
                    if let Some(this) = this.upgrade() {
                        this.wake(id, &json!({"ev": "timeout"}));
                    }
                });
                Ok(String::new())
            }
            Ask::Alert { chart, price, remove, clear, json } => self.alert_command(chart, price, remove, clear, json),
        }
    }

    /// Chart `id` on screen.
    fn agent_pane(&self, id: u32) -> Result<Rc<ChartPane>, Fault> {
        self.panes.borrow().iter().find(|pane| pane.id == id).cloned().ok_or_else(|| Fault::not_found(format!("no chart {id} on screen")))
    }

    fn listen(&self, sink: Rc<dyn Sink>, json: bool, kind: Kind) -> u64 {
        let id = self.agent.next_listener.get() + 1;
        self.agent.next_listener.set(id);
        let mut listeners = self.agent.listeners.borrow_mut();
        if listeners.len() >= LISTENERS {
            let oldest = listeners.remove(0);
            oldest.sink.end(0);
        }
        listeners.push(Listener { id, sink, json, kind });
        id
    }

    /// Answer the wait `id` with `event` and the snapshot, and let it go.
    /// One already woken by an order or a position answers with that, once
    /// it settles, rather than with this.
    fn wake(self: &Rc<Self>, id: u64, event: &Value) {
        let settling = self
            .agent
            .listeners
            .borrow()
            .iter()
            .any(|listener| listener.id == id && matches!(listener.kind, Kind::Wait(Waiting { settling: Some(_), .. })));
        if !settling {
            self.answer(id, event, true);
        }
    }

    /// Answer the wait `id`, saying so when the book had not settled.
    fn answer(self: &Rc<Self>, id: u64, event: &Value, settled: bool) {
        let found = {
            let mut listeners = self.agent.listeners.borrow_mut();
            listeners.iter().position(|listener| listener.id == id).map(|at| listeners.remove(at))
        };
        let Some(listener) = found else { return };
        let Kind::Wait(waiting) = &listener.kind else {
            return;
        };
        let text = match self.agent_pane(waiting.chart) {
            Ok(pane) => self.woken(&pane, event, waiting.bars, waiting.since, listener.json, settled),
            Err(fault) => format!("{}\n{}\n", line(event, listener.json).trim_end(), fault.message),
        };
        listener.sink.say(&text);
        listener.sink.end(0);
    }

    /// What woke a wait, then the snapshot.
    fn woken(&self, pane: &ChartPane, event: &Value, bars: usize, since: Option<Token>, json: bool, settled: bool) -> String {
        match json {
            true => {
                let snapshot: Value = serde_json::from_str(&self.snapshot(pane, bars, since, true)).unwrap_or(Value::Null);
                let mut answer = json!({"woke": event, "snapshot": snapshot});
                if !settled {
                    answer["settled"] = json!(false);
                }
                format!("{answer}\n")
            }
            false => {
                let unsettled = match settled {
                    true => String::new(),
                    false => format!("unsettled: the book was still moving after {}s\n", SETTLE_AT_MOST.as_secs_f64()),
                };
                format!("woke {}\n{unsettled}{}", events::text(event), self.snapshot(pane, bars, since, false))
            }
        }
    }

    /// Look at the waits that are settling once `after` has gone by.
    fn settle_later(self: &Rc<Self>, after: Duration) {
        let this = Rc::downgrade(self);
        glib::timeout_add_local_once(after, move || {
            if let Some(this) = this.upgrade() {
                this.agent_settle();
            }
        });
    }

    /// Answer each wait woken by an order or a position whose burst is
    /// over: the book quiet for [`QUIET`] and showing what the fill did;
    /// or [`SETTLE_AT_MOST`] gone by, saying it had not settled.
    fn agent_settle(self: &Rc<Self>) {
        let quiet = self.book_quiet();
        let mut done = Vec::new();
        for listener in self.agent.listeners.borrow().iter() {
            let Kind::Wait(Waiting { settling: Some((event, began)), from, .. }) = &listener.kind else {
                continue;
            };
            if began.elapsed() >= SETTLE_AT_MOST {
                done.push((listener.id, event.clone(), false));
            } else if quiet && self.fill_told(event, *from) {
                done.push((listener.id, event.clone(), true));
            }
        }
        for (id, event, settled) in done {
            self.answer(id, &event, settled);
        }
    }

    /// Whether the book has said nothing new for [`QUIET`].
    fn book_quiet(&self) -> bool {
        self.agent.book_moved_at.get().is_none_or(|at| at.elapsed() >= QUIET)
    }

    /// Whether all a fill did has reached the book, as far as can be told:
    /// the position has moved since event `from`, and, the position flat,
    /// nothing placed along with the filled order still works — the other
    /// leg of its bracket. Anything but a fill has nothing to wait for.
    fn fill_told(&self, event: &Value, from: u64) -> bool {
        if !matches!(event["ev"].as_str(), Some("filled" | "partial")) {
            return true;
        }
        let (Some(account), Some(contract), Some(basket)) = (event["acct"].as_str(), event["sym"].as_str(), event["id"].as_str()) else {
            return true;
        };
        let moved = self
            .agent
            .log
            .borrow()
            .iter()
            .any(|(seq, told)| *seq > from && told["ev"] == "pos" && told["acct"] == account && told["sym"] == contract);
        if !moved {
            return false;
        }
        let view = self.trading.borrow();
        let on = |order: &trading::Order| events::number(&order.account) == account && order.contract == contract;
        let flat = !view
            .book
            .positions
            .iter()
            .any(|held| events::number(&held.account) == account && held.contract == contract && held.net != 0);
        let tag = view.book.orders.iter().find(|order| order.basket_id == basket && on(order)).and_then(|order| order.tag.as_deref());
        match (flat, tag) {
            (true, Some(tag)) => !view
                .book
                .orders
                .iter()
                .any(|order| order.basket_id != basket && on(order) && order.status.working() && order.tag.as_deref() == Some(tag)),
            _ => true,
        }
    }

    /// Number `event`, keep it, and tell whoever listens.
    fn agent_event(self: &Rc<Self>, mut event: Value) {
        let seq = self.agent.seq.get() + 1;
        self.agent.seq.set(seq);
        if let Some(fields) = event.as_object_mut() {
            fields.insert("seq".into(), json!(seq));
        }
        {
            let mut log = self.agent.log.borrow_mut();
            if log.len() >= KEPT {
                log.pop_front();
            }
            log.push_back((seq, event.clone()));
        }
        let pnl = event["ev"] == "pnl";
        let book = from_book(&event);
        if book {
            self.agent.book_moved_at.set(Some(Instant::now()));
        }
        let mut woken = Vec::new();
        let (mut settling, mut began) = (false, false);
        for listener in self.agent.listeners.borrow_mut().iter_mut() {
            match &mut listener.kind {
                Kind::Stream { pnl_every } => {
                    if !pnl || pnl_every.is_some() {
                        listener.sink.say(&line(&event, listener.json));
                    }
                }
                // Already woken, by what it will answer with.
                Kind::Wait(Waiting { settling: Some(_), .. }) => settling = true,
                // By an order or a position: answered once what that set
                // off has come in too, so the snapshot shows it done.
                Kind::Wait(waiting) if book && events::wakes(&event) => {
                    waiting.settling = Some((event.clone(), Instant::now()));
                    (settling, began) = (true, true);
                }
                Kind::Wait(_) if events::wakes(&event) => woken.push(listener.id),
                Kind::Wait(_) | Kind::Chart(_) => {}
            }
        }
        for id in woken {
            self.wake(id, &event);
        }
        if settling && book {
            self.settle_later(QUIET + Duration::from_millis(10));
        }
        if began {
            self.settle_later(SETTLE_AT_MOST);
        }
    }

    /// Note the book as it is, so the first events are about what changes
    /// from now on rather than everything there is.
    fn agent_seen(&self) {
        if self.agent.seen.borrow().is_none() {
            *self.agent.seen.borrow_mut() = Some(self.trading.borrow().book.clone());
        }
    }

    /// The book moved: say what changed in it. Nothing is kept until
    /// somebody has asked, so with no agent it costs nothing.
    pub(super) fn agent_heard_book(self: &Rc<Self>) {
        if !crate::features::agent_trading() {
            return;
        }
        let now = self.trading.borrow().book.clone();
        let before = self.agent.seen.borrow_mut().replace(now.clone());
        let Some(before) = before else { return };
        for event in events::diff(&before, &now) {
            let (key, what) = match event["ev"].as_str() {
                Some("pos") => (format!("{}/{}", event["acct"], event["sym"]), event["net"].clone()),
                _ => (format!("{}/{}", event["acct"], event["id"]), json!([event["ev"], event["filled"], event["px"]])),
            };
            if self.agent.said.borrow().get(&key) == Some(&what) {
                continue;
            }
            self.agent.said.borrow_mut().insert(key, what);
            self.agent_event(event);
        }
        self.agent_heard_pnl();
    }

    /// The positions were marked to a new price: say each account's P&L
    /// as often as a stream asks.
    pub(super) fn agent_heard_pnl(self: &Rc<Self>) {
        if !crate::features::agent_trading() {
            return;
        }
        let every = self
            .agent
            .listeners
            .borrow()
            .iter()
            .filter_map(|listener| match listener.kind {
                Kind::Stream { pnl_every } => pnl_every,
                Kind::Wait(_) | Kind::Chart(_) => None,
            })
            .min();
        let Some(every) = every else { return };
        if self.agent.pnl_at.get().is_some_and(|at| at.elapsed() < every) {
            return;
        }
        let moved = events::pnl(&self.trading.borrow().book, &self.agent.pnl_said.borrow());
        if moved.is_empty() {
            return;
        }
        self.agent.pnl_at.set(Some(Instant::now()));
        {
            let mut said = self.agent.pnl_said.borrow_mut();
            for (key, day, open) in &moved {
                said.retain(|(other, _, _)| other != key);
                said.push((key.clone(), *day, *open));
            }
        }
        for (key, day, open) in moved {
            self.agent_event(events::pnl_event(&key, day, open));
        }
    }

    /// Chart `pane` moved: streams of it, alerts and waits on its price,
    /// and on its bars.
    pub(super) fn agent_heard_price(self: &Rc<Self>, pane: &ChartPane) {
        self.stream_heard(pane);
        if self.agent.alerts.borrow().is_empty()
            && self.agent.listeners.borrow().iter().all(|listener| matches!(listener.kind, Kind::Stream { .. } | Kind::Chart(_)))
        {
            return;
        }
        let Some(last) = pane.view.last_price() else {
            return;
        };
        let symbol = pane.instrument.borrow().as_ref().map(|instrument| instrument.display_symbol()).unwrap_or_default();
        let mut crossed = Vec::new();
        self.agent.alerts.borrow_mut().retain_mut(|alert| {
            if alert.symbol != symbol {
                return true;
            }
            let above = last > alert.price;
            let hit = last == alert.price || alert.above.is_some_and(|was| was != above);
            alert.above = Some(above);
            if hit {
                crossed.push(json!({
                    "ev": "alert",
                    "id": alert.id,
                    "sym": alert.symbol,
                    "dir": if above { "up" } else { "down" },
                    "px": alert.price,
                    "last": reading::num(last, alert.places).parse::<f64>().unwrap_or(last),
                }));
            }
            !hit
        });
        for event in crossed {
            self.agent_event(event);
        }
        // The waits on this chart.
        let mut woken = Vec::new();
        let latest = pane.view.with_bars(|bars| bars.last().map(|bar| bar.ts));
        for listener in self.agent.listeners.borrow_mut().iter_mut() {
            let Kind::Wait(waiting) = &mut listener.kind else {
                continue;
            };
            if waiting.chart != pane.id {
                continue;
            }
            for (price, side) in waiting.crosses.iter_mut() {
                let above = last > *price;
                let hit = last == *price || side.is_some_and(|was| was != above);
                *side = Some(above);
                if hit {
                    woken.push((listener.id, json!({"ev": "cross", "dir": if above { "up" } else { "down" }, "px": *price, "last": last})));
                    break;
                }
            }
            if let (Some(started), Some(latest)) = (waiting.bar_close, latest)
                && latest > started
                && let Some(event) = self.closed_bar(pane, started)
            {
                woken.push((listener.id, event));
            }
        }
        for (id, event) in woken {
            self.wake(id, &event);
        }
    }

    /// The bar that began at or after `from` and has closed, as a `bar`
    /// event: none while the bar `from` is the newest.
    fn closed_bar(&self, pane: &ChartPane, from: i64) -> Option<Value> {
        let places = reading::places(pane.view.tick());
        pane.view.with_bars(|bars| {
            let newest = bars.last()?;
            if newest.ts <= from {
                return None;
            }
            let closed = bars.iter().rev().nth(1)?;
            let p = |price: f64| reading::num(price, places).parse::<f64>().unwrap_or(price);
            Some(json!({"ev": "bar", "t": closed.ts, "o": p(closed.open), "h": p(closed.high), "l": p(closed.low), "c": p(closed.close), "v": closed.volume.round()}))
        })
    }

    /// The window is closing: every stream and wait is told, and let go.
    pub(super) fn agent_closing(&self) {
        let listeners: Vec<Listener> = self.agent.listeners.borrow_mut().drain(..).collect();
        for listener in listeners {
            listener.sink.say(&line(&json!({"ev": "closed"}), listener.json));
            listener.sink.end(0);
        }
    }

    fn alert_command(
        self: &Rc<Self>,
        chart: Option<u32>,
        price: Option<f64>,
        remove: Option<u32>,
        clear: bool,
        as_json: bool,
    ) -> Result<String, Fault> {
        if clear {
            self.agent.alerts.borrow_mut().clear();
        }
        if let Some(id) = remove {
            let mut alerts = self.agent.alerts.borrow_mut();
            let before = alerts.len();
            alerts.retain(|alert| alert.id != id);
            if alerts.len() == before {
                return Err(Fault::not_found(format!("no alert {id}")));
            }
        }
        if let (Some(chart), Some(price)) = (chart, price) {
            let pane = self.agent_pane(chart)?;
            let symbol = pane
                .instrument
                .borrow()
                .as_ref()
                .map(|instrument| instrument.display_symbol())
                .ok_or_else(|| Fault::refused("that chart charts nothing".into()))?;
            let id = self.agent.next_alert.get() + 1;
            self.agent.next_alert.set(id);
            let above = pane.view.last_price().map(|last| last > price);
            let places = reading::places(pane.view.tick());
            self.agent.alerts.borrow_mut().push(Alert { id, symbol, price, places, above });
        }
        let alerts = self.agent.alerts.borrow();
        if as_json {
            let rows: Vec<Value> = alerts.iter().map(|alert| json!({"id": alert.id, "sym": alert.symbol, "px": alert.price})).collect();
            return Ok(format!("{}\n", json!({"alerts": rows})));
        }
        if alerts.is_empty() {
            return Ok("no alerts\n".into());
        }
        Ok(alerts.iter().map(|alert| format!("{} {} {}\n", alert.id, alert.symbol, reading::num(alert.price, alert.places))).collect())
    }

    /// Chart `chart` on screen in numbers.
    pub fn read_chart(&self, chart: u32, last: usize) -> Result<reading::ChartRead, Fault> {
        let pane = self.agent_pane(chart)?;
        Ok(self.chart_read(&pane, last))
    }

    /// Chart `chart`'s indicators in numbers, as `ask` asks: see
    /// [`reading::ValuesAsk`]. Refused when an id or a kind asked for is not
    /// on the chart, but for a footprint, read from the chart's volume at
    /// price whether one is drawn or not.
    pub fn read_values(&self, chart: u32, ask: &reading::ValuesAsk) -> Result<reading::ValuesRead, Fault> {
        use omacharts_engine::indicators::{Kind, Output};
        let pane = self.agent_pane(chart)?;
        let base = self.chart_read(&pane, 1);
        let view = &pane.view;
        let len = view.bar_count();
        let range = ask.pick.map(|pick| view.bar_range(pick));
        // The latest is the newest bar, for what is read a bar at a time.
        let pick = ask.pick.unwrap_or(omacharts_chart::BarPick::Last(1));
        // What trades by price and by print says is long: only of the stretch
        // asked about, never of the bars around it.
        let close = match pick {
            omacharts_chart::BarPick::Around(from, to) => omacharts_chart::BarPick::Reaching(from, to),
            pick => pick,
        };
        let shown = match ask.pick {
            Some(_) => view.bar_range(close),
            None => len.saturating_sub(1)..len,
        };
        let places = base.places;
        let timeframe = view.timeframe();
        let footprint = |id: Option<u32>, label: String, visible: bool| {
            let mut fields = json!({"id": id, "kind": Kind::Footprint.key(), "label": label, "visible": visible});
            let read = view.read_footprint(close, ask.row_ticks);
            if read.is_none() {
                fields["unmet"] = json!(omacharts_engine::indicators::NEEDS_VOLUME_AT_PRICE);
            }
            reading::Entry { fields, footprint: read }
        };
        let mut entries = Vec::new();
        let mut found_ids = Vec::new();
        let mut found_kinds = Vec::new();
        view.with_indicators(|drawn| {
            view.with_bars(|bars| {
                for one in drawn {
                    let (id, kind) = (one.indicator.id, one.indicator.kind);
                    if !ask.wants(id, kind) || matches!(one.output, Output::Time(_)) {
                        continue;
                    }
                    found_ids.push(id);
                    found_kinds.push(kind);
                    let label = one.indicator.label_for(timeframe);
                    if kind == Kind::Footprint && !matches!(one.output, Output::Unmet(_)) {
                        entries.push(footprint(Some(id), label, one.indicator.visible));
                        continue;
                    }
                    let mut fields = json!({"id": id, "kind": kind.key(), "label": label, "visible": one.indicator.visible});
                    match (&one.output, &range) {
                        (Output::Unmet(why), _) => fields["unmet"] = json!(why),
                        (Output::LargeOrders, _) => {
                            fields["orders"] = match view.read_large_orders(id, shown.clone()) {
                                Some((orders, tick)) => json!(reading::orders_json(&orders, tick, places)),
                                None => Value::Null,
                            };
                        }
                        (Output::Profiles(_) | Output::MarketProfiles(_), Some(range)) => {
                            fields["profiles"] = json!(reading::profiles_json(&one.output, range.clone(), places));
                        }
                        (_, Some(range)) => fields["bars"] = json!(reading::series_json(one, bars, range.clone(), places)),
                        (_, None) => {
                            let latest = reading::values(std::slice::from_ref(one), places, |one| one.indicator.label_for(timeframe));
                            fields = latest.into_iter().next().unwrap_or(fields);
                        }
                    }
                    entries.push(reading::Entry { fields, footprint: None });
                }
            })
        });
        for id in &ask.ids {
            if !found_ids.contains(id) {
                return Err(Fault::not_found(format!("{} has no indicator {id}; `chart indicator list` says which it has", base.label)));
            }
        }
        for kind in &ask.kinds {
            if found_kinds.contains(kind) {
                continue;
            }
            if *kind == Kind::Footprint {
                entries.push(footprint(None, "Footprint".into(), false));
                continue;
            }
            return Err(Fault::not_found(format!("{} has no {}; `chart indicator list` says what it has", base.label, kind.key())));
        }
        Ok(reading::ValuesRead {
            label: base.label,
            symbol: base.symbol,
            timeframe: base.timeframe,
            intraday: base.intraday,
            places,
            zone: base.zone,
            ranged: range.is_some(),
            entries,
            levels: range.is_none().then_some(base.levels),
        })
    }

    /// Everything chart `chart` holds over a stretch of time.
    pub fn read_range(&self, chart: u32, ask: &reading::RangeAsk) -> Result<reading::RangeRead, Fault> {
        use omacharts_chart::BarPick;
        let pane = self.agent_pane(chart)?;
        let view = &pane.view;
        let close = BarPick::Reaching(ask.from, ask.to);
        let reached = view.bar_range(close);
        let around = chart != ask.chosen_on && {
            let chosen = &self.agent_pane(ask.chosen_on)?.view;
            let (own, theirs) = (view.timeframe(), chosen.timeframe());
            // A bar built from trades has no length to compare, so the longer
            // ones are those there are fewer of.
            match own.is_built() || theirs.is_built() {
                true => reached.len() < chosen.bar_range(close).len(),
                false => own.seconds() > theirs.seconds(),
            }
        };
        let left_out = reached.len().saturating_sub(reading::MOST_BARS);
        let newest = view.time_of(reached.start + left_out..reached.end);
        let pick = match (around, newest) {
            (true, _) if left_out == 0 => BarPick::Around(ask.from, ask.to),
            (_, Some((from, _))) if left_out > 0 => BarPick::Reaching(from, ask.to),
            _ => close,
        };
        let taken = view.bar_range(pick);
        let drawings = view.drawings();
        let anchored = drawings
            .iter()
            .map(|drawing| (drawing.id, view.anchored_values(drawing, taken.clone())))
            .filter(|(_, line)| !line.is_empty())
            .collect();
        let settings = view.with_indicators(|drawn| {
            drawn.iter().map(|one| (one.indicator.id, serde_json::to_value(&one.indicator.params).unwrap_or_default())).collect()
        });
        Ok(reading::RangeRead {
            bars: view.with_bars(|bars| bars.get(taken.clone()).unwrap_or_default().to_vec()),
            covers: view.time_of(taken.clone()),
            within: view.with_bars(|bars| bars.get(reached.clone()).unwrap_or_default().to_vec()),
            span: view.time_of(reached),
            left_out,
            around,
            newest: !taken.is_empty() && taken.end == view.bar_count(),
            held: view.with_bars(|bars| Some((bars.first()?.ts, bars.last()?.ts))),
            tick: view.tick(),
            values: self.read_values(chart, &reading::ValuesAsk { pick: Some(pick), ..Default::default() })?,
            settings,
            indicators: view.with_indicators(|drawn| drawn.iter().map(|one| one.indicator.clone()).collect()),
            screen: view.view_span(),
            drawings,
            on_screen: view.drawings_on_screen(),
            looks: view.configurations(),
            anchored,
            fills: view.executions(),
            compared: view.compared(),
        })
    }

    fn chart_read(&self, pane: &ChartPane, last: usize) -> reading::ChartRead {
        let instrument = pane.instrument.borrow().clone();
        let timeframe = pane.view.timeframe();
        let intraday = timeframe.seconds() < 86_400;
        let places = reading::places(pane.view.tick());
        let zone = instrument.as_ref().map_or(chrono_tz::UTC, |instrument| self.clock_for(instrument).zone);
        let bars = pane.view.with_bars(|bars| bars[bars.len().saturating_sub(last)..].to_vec());
        let (values, levels) = pane.view.with_indicators(|drawn| {
            let values = reading::values(drawn, places, |one| one.indicator.label_for(timeframe));
            let levels = pane.view.with_bars(|bars| reading::levels(bars, drawn, intraday));
            (values, levels)
        });
        reading::ChartRead {
            label: self.chart_named(pane),
            symbol: instrument.as_ref().map(|instrument| instrument.display_symbol()).unwrap_or_default(),
            timeframe: timeframe.label(),
            intraday,
            places,
            zone,
            bars,
            values,
            levels,
        }
    }

    /// The last price of a chart on screen of `instrument`.
    pub fn chart_price(&self, instrument: &omacharts_engine::Instrument) -> Option<(f64, i64, Option<f64>)> {
        let panes = self.panes.borrow().clone();
        panes.iter().find_map(|pane| {
            let same = pane
                .instrument
                .borrow()
                .as_ref()
                .is_some_and(|shown| shown.symbol.eq_ignore_ascii_case(&instrument.symbol) && shown.suffix == instrument.suffix);
            if !same {
                return None;
            }
            let (last, at) = pane.view.with_bars(|bars| bars.last().map(|bar| (bar.close, bar.ts)))?;
            Some((last, at, pane.view.tick()))
        })
    }

    /// Chart `pane` and its account, terse: see [`crate::cli::trading::Ask::Snapshot`].
    fn snapshot(&self, pane: &ChartPane, bars: usize, since: Option<Token>, as_json: bool) -> String {
        let read = self.chart_read(pane, bars.max(1));
        let places = read.places;
        let n = |price: f64| reading::num(price, places);
        let newest = read.bars.last().map_or(0, |bar| bar.ts);
        let token = Token { seq: self.agent.seq.get(), bar: newest };
        // Only what is newer than the token: the bar forming then has
        // closed since, so it is shown again.
        let shown: Vec<omacharts_engine::Bar> = match since {
            Some(since) => read.bars.iter().filter(|bar| bar.ts >= since.bar).copied().collect(),
            None => {
                if bars == 0 {
                    Vec::new()
                } else {
                    read.bars.clone()
                }
            }
        };
        let happened: Vec<Value> = match since {
            Some(since) => self.agent.log.borrow().iter().filter(|(seq, _)| *seq > since.seq).map(|(_, event)| event.clone()).collect(),
            None => Vec::new(),
        };
        // The account, the position and the orders are trading's, behind
        // its flag; the chart's own numbers are anybody's.
        let trades = crate::features::agent_trading();
        let target = if trades { self.order_target(pane).ok() } else { None };
        let view = self.trading.borrow();
        let key = target.as_ref().map(|target| target.account.key());
        let contract = target.as_ref().map(|target| target.contract.clone());
        let last = target.as_ref().and_then(|target| self.market_price(pane, target)).or_else(|| pane.view.last_price());
        let money = key.as_deref().and_then(|key| view.book.money(key)).cloned();
        let money = money.as_ref();
        let held = match (&key, &contract) {
            (Some(key), Some(contract)) => view.book.position(key, contract).cloned(),
            _ => None,
        };
        let working: Vec<trading::Order> = match (&key, &contract) {
            (Some(key), Some(contract)) => view.book.working(key, contract).cloned().collect(),
            _ => Vec::new(),
        };
        drop(view);
        let day = money.and_then(|money| money.day_pnl);
        if as_json {
            let p = |price: Option<f64>| price.map(|price| reading::num(price, places).parse::<f64>().unwrap_or(price));
            let mut said = json!({
                "tok": token.to_string(),
                "sym": read.symbol,
                "contract": contract,
                "tf": read.timeframe,
                "last": p(last),
                "bid": null,
                "ask": null,
                "acct": key.as_ref().map(|key| json!({
                    "id": events::number(key),
                    "bal": money.and_then(|money| money.balance),
                    "day": day,
                    "open": money.and_then(|money| money.unrealized),
                })),
                "pos": held.as_ref().map(|held| json!({"net": held.net, "avg": p(held.avg), "open": held.open_pnl})),
                "ord": working.iter().map(|order| json!([order.basket_id, side_letter(order.side), order.qty, kind_word(order.kind), p(order.price)])).collect::<Vec<_>>(),
                "lv": read.levels.json(places),
                "bars": shown.iter().map(|bar| reading::bar_json(bar, places)).collect::<Vec<_>>(),
                "ev": happened,
            });
            if !trades && let Some(said) = said.as_object_mut() {
                for key in ["acct", "pos", "ord"] {
                    said.remove(key);
                }
            }
            return format!("{said}\n");
        }
        let mut out = String::new();
        let price_or_dash = |price: Option<f64>| price.map_or("-".to_string(), n);
        out.push_str(&format!(
            "tok {token} {} {} last {} bid - ask -\n",
            contract.as_deref().unwrap_or(&read.symbol),
            read.timeframe,
            price_or_dash(last)
        ));
        match (&key, money) {
            _ if !trades => {}
            (Some(key), money) => {
                let mut line = format!("acct {}", events::number(key));
                if let Some(balance) = money.and_then(|money| money.balance) {
                    line.push_str(&format!(" bal {}", reading::num(balance, 2)));
                }
                line.push_str(&format!(
                    " day {} open {}",
                    events::signed(day.unwrap_or(0.0)),
                    events::signed(money.and_then(|money| money.unrealized).unwrap_or(0.0))
                ));
                out.push_str(&line);
                out.push('\n');
            }
            (None, _) => out.push_str("acct - (the chart trades no account)\n"),
        }
        match &held {
            _ if !trades => {}
            Some(held) => out.push_str(&format!(
                "pos {}{} @{} open {}\n",
                if held.net > 0 { "+" } else { "" },
                held.net,
                price_or_dash(held.avg),
                events::signed(held.open_pnl.unwrap_or(0.0))
            )),
            None => out.push_str("pos flat\n"),
        }
        match working.is_empty() {
            _ if !trades => {}
            true => out.push_str("ord none\n"),
            false => {
                let orders: Vec<String> = working
                    .iter()
                    .map(|order| {
                        format!(
                            "{} {} {} {} {}",
                            order.basket_id,
                            side_letter(order.side),
                            order.qty,
                            kind_word(order.kind),
                            price_or_dash(order.price)
                        )
                    })
                    .collect();
                out.push_str(&format!("ord {}\n", orders.join(" | ")));
            }
        }
        let levels = read.levels.text(places);
        if !levels.is_empty() {
            out.push_str(&format!("lv {levels}\n"));
        }
        if !shown.is_empty() {
            out.push_str("bars t o h l c v\n");
            out.push_str(&reading::bars_text(&shown, places, read.intraday, read.zone));
        }
        if since.is_some() {
            match happened.is_empty() {
                true => out.push_str("ev none\n"),
                false => {
                    for event in &happened {
                        out.push_str(&format!("ev {}\n", events::text(event)));
                    }
                }
            }
        }
        out
    }
}

/// Whether `event` came from the book: an order's or a position's.
fn from_book(event: &Value) -> bool {
    event["ev"] == "pos" || (event.get("id").is_some() && event.get("acct").is_some())
}

/// An event or an answer, one line: JSON or text.
fn line(event: &Value, json: bool) -> String {
    match json {
        true => format!("{event}\n"),
        false => format!("{}\n", events::text(event)),
    }
}

fn side_letter(side: trading::Side) -> &'static str {
    match side {
        trading::Side::Buy => "B",
        trading::Side::Sell => "S",
    }
}

fn kind_word(kind: trading::OrderKind) -> &'static str {
    match kind {
        trading::OrderKind::Market => "mkt",
        trading::OrderKind::Limit => "lmt",
        trading::OrderKind::Stop => "stp",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use serde_json::Value;

    use super::super::trade::tests::{long_es, settle};
    use super::*;
    use crate::trading::{OrderKind, Session as _};

    /// A terminal, kept: what it was told, and whether it was let go.
    #[derive(Default)]
    struct Terminal {
        said: RefCell<String>,
        ended: Cell<bool>,
    }

    impl Sink for Terminal {
        fn say(&self, text: &str) {
            self.said.borrow_mut().push_str(text);
        }
        fn end(&self, _code: u8) {
            self.ended.set(true);
        }
    }

    /// A caller whose terminal is [`Terminal`].
    struct Typed(Rc<Terminal>);

    impl crate::cli::Caller for Typed {
        fn read(&self, path: &str) -> Result<String, Fault> {
            crate::cli::Here.read(path)
        }
        fn sink(&self) -> Option<Rc<dyn Sink>> {
            Some(self.0.clone())
        }
    }

    fn command_from(window: &Rc<Window>, line: &str, caller: &dyn crate::cli::Caller) -> (u8, String) {
        let args: Vec<String> = std::iter::once("omacharts").chain(line.split_whitespace()).map(String::from).collect();
        let live: &dyn crate::cli::Live = window;
        let outcome = crate::cli::run(&args, &window.store, Some(live), caller);
        (outcome.code, if outcome.code == 0 { outcome.out } else { outcome.err })
    }

    fn command(window: &Rc<Window>, line: &str) -> (u8, String) {
        command_from(window, line, &crate::cli::Here)
    }

    fn working(session: &trading::fake::FakeSession) -> Vec<trading::Order> {
        session.book.lock().unwrap().orders.iter().filter(|order| order.status.working()).cloned().collect()
    }

    fn agents_on() {
        crate::features::force(crate::features::Feature::AgentTrading, true);
    }

    /// `--target` and `--stop-loss` send the entry and its exits as one
    /// bracket: the trading service puts the target and the stop in,
    /// linked, at their distance from the fill. Off, they are refused.
    #[test]
    fn an_entry_goes_with_its_exits_as_one_bracket() {
        crate::ui::on_gtk(|| {
            let (window, pane, session, key) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.last_price().is_some()));
            let (code, why) = command(&window, "trading sell --target -6 --stop-loss +4");
            assert_eq!(code, crate::cli::EXIT_USAGE, "off, a bracket is not an order: {why}");

            agents_on();
            let (code, why) = command(&window, "trading sell --target +6");
            assert_eq!(code, crate::cli::EXIT_REFUSED, "a short's target is below: {why}");
            assert!(why.contains("- points"), "{why}");

            let (code, out) = command(&window, "trading sell --quantity 1 --target -6 --stop-loss +4");
            assert_eq!(code, 0, "{out}");
            assert!(settle(&window, || working(&session).len() == 2 && !window.trade.placing.busy(&key)), "no exits");
            assert!(session.heard.lock().unwrap().contains(&"bracket"));
            let fill = session
                .book
                .lock()
                .unwrap()
                .orders
                .iter()
                .find(|order| order.kind == OrderKind::Market && order.side == trading::Side::Sell)
                .and_then(|order| order.fill_price)
                .expect("the entry filled");
            let exits = working(&session);
            let target = exits.iter().find(|order| order.kind == OrderKind::Limit).expect("a target");
            let stop = exits.iter().find(|order| order.kind == OrderKind::Stop).expect("a stop");
            assert_eq!((target.side, target.price), (trading::Side::Buy, Some(fill - 6.0)));
            assert_eq!((stop.side, stop.price), (trading::Side::Buy, Some(fill + 4.0)));
            assert!(
                session.links.lock().unwrap().iter().any(|group| group.contains(&target.basket_id) && group.contains(&stop.basket_id)),
                "not linked"
            );
        });
    }

    /// `trading watch` tells a terminal each order and position change as
    /// it happens, and lets it go when the window closes; `trading wait`
    /// answers with what woke it and the snapshot; a snapshot's token,
    /// given back, says only what came after it.
    #[test]
    fn a_watch_streams_a_wait_wakes_and_a_snapshot_says_what_changed() {
        crate::ui::on_gtk(|| {
            let (window, pane, session, key) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.last_price().is_some()));
            agents_on();
            window.agent_heard_book();

            let watching = Rc::new(Terminal::default());
            let (code, out) = command_from(&window, "trading watch --json", &Typed(watching.clone()));
            assert_eq!((code, out.as_str()), (0, ""));
            let waiting = Rc::new(Terminal::default());
            let (code, out) = command_from(&window, "trading wait --timeout 60", &Typed(waiting.clone()));
            assert_eq!((code, out.as_str()), (0, ""), "it answers later");

            let (code, out) = command(&window, "trading sell");
            assert_eq!(code, 0, "{out}");
            assert!(settle(&window, || waiting.ended.get() && !window.trade.placing.busy(&key)), "the wait never woke");
            assert!(settle(&window, || watching.said.borrow().contains(r#""ev":"pos""#)), "{}", watching.said.borrow());
            let lines: Vec<Value> = watching.said.borrow().lines().map(|line| serde_json::from_str(line).expect("JSON")).collect();
            assert_eq!(lines[0]["ev"], "watching");
            assert!(lines.iter().any(|line| line["ev"] == "filled" && line["side"] == "S"), "{lines:?}");
            assert!(lines.iter().any(|line| line["ev"] == "pos" && line["net"] == 0 && line["was"] == 1), "{lines:?}");
            let woke = waiting.said.borrow().clone();
            assert!(woke.starts_with("woke "), "{woke}");
            assert!(woke.contains("\ntok "), "{woke}");

            let (code, first) = command(&window, "trading snapshot");
            assert_eq!(code, 0, "{first}");
            assert!(first.starts_with("tok "), "{first}");
            assert!(first.contains("\npos flat\n"), "{first}");
            assert!(first.contains("\nbars "), "{first}");
            let token = first.split_whitespace().nth(1).expect("a token").to_string();
            let (_, again) = command(&window, &format!("trading snapshot --since {token}"));
            assert!(again.contains("ev none"), "{again}");
            let seq: u64 = token.split('.').next().unwrap().parse().unwrap();
            session
                .place(&trading::OrderRequest {
                    account: "951".into(),
                    contract: "ESZ6".into(),
                    exchange: "CME".into(),
                    side: trading::Side::Buy,
                    qty: 1,
                    kind: OrderKind::Limit,
                    price: Some(7000.0),
                    tag: trading::new_tag(),
                })
                .unwrap();
            assert!(settle(&window, || window.agent.seq.get() > seq), "no event");
            let (_, after) = command(&window, &format!("trading snapshot --since {token} --json"));
            let after: Value = serde_json::from_str(&after).expect("JSON");
            assert_eq!(after["ev"][0]["ev"], "placed", "{after}");
            assert!(after["ord"].to_string().contains("7000"), "{after}");
            // An order put in is no news to whoever put it in: a wait from
            // that token sleeps on, and wakes when it is cancelled.
            let later = Rc::new(Terminal::default());
            let (code, out) = command_from(&window, &format!("trading wait --since {token} --timeout 60"), &Typed(later.clone()));
            assert_eq!((code, out.as_str()), (0, ""), "woken by its own order");
            let basket = working(&session).iter().find(|order| order.price == Some(7000.0)).expect("the order").basket_id.clone();
            session.cancel("951", &basket).unwrap();
            assert!(settle(&window, || later.ended.get()), "the wait never woke");
            assert!(later.said.borrow().starts_with("woke cancelled"), "{}", later.said.borrow());
            // One given a token from before the cancel answers at once.
            let (code, out) =
                command_from(&window, &format!("trading wait --since {token} --timeout 60"), &Typed(Rc::new(Terminal::default())));
            assert_eq!(code, 0, "{out}");
            assert!(out.starts_with("woke cancelled"), "{out}");

            window.agent_closing();
            assert!(watching.ended.get(), "still held after the window went");
            assert!(watching.said.borrow().trim_end().ends_with(r#"{"ev":"closed"}"#), "{}", watching.said.borrow());
        });
    }

    /// A bracket's stop fills and the trading service tells it in three
    /// updates: the fill, then the position, then the target cancelled.
    /// The wait woken by the fill answers with the book as it ends up —
    /// flat, and nothing working — not as it stood at the first of them.
    #[test]
    fn a_wait_woken_by_a_fill_answers_once_the_bracket_has_settled() {
        crate::ui::on_gtk(|| {
            let (window, pane, session, key) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.last_price().is_some()));
            agents_on();
            let (code, out) = command(&window, "trading sell");
            assert_eq!(code, 0, "{out}");
            assert!(settle(&window, || window.trading.borrow().book.positions.is_empty() && !window.trade.placing.busy(&key)));
            let (code, out) = command(&window, "trading sell --quantity 1 --target -6 --stop-loss +4");
            assert_eq!(code, 0, "{out}");
            assert!(settle(&window, || window.trading.borrow().book.orders.iter().filter(|order| order.status.working()).count() == 2 && !window.trade.placing.busy(&key)), "no exits");
            let exits = working(&session);
            let stop = exits.iter().find(|order| order.kind == OrderKind::Stop).expect("a stop").basket_id.clone();
            let target = exits.iter().find(|order| order.kind == OrderKind::Limit).expect("a target").basket_id.clone();
            pump(&window, Duration::from_millis(400));

            let waiting = Rc::new(Terminal::default());
            let (code, out) = command_from(&window, "trading wait --timeout 60", &Typed(waiting.clone()));
            assert_eq!((code, out.as_str()), (0, ""));

            // The stop fills: the order first, on its own.
            {
                let mut book = session.book.lock().unwrap();
                let order = book.orders.iter_mut().find(|order| order.basket_id == stop).expect("the stop");
                order.status = trading::Stage::Filled.into();
                order.filled = 1;
                order.fill_price = order.price;
            }
            session.moved();
            pump(&window, Duration::from_millis(100));
            assert!(!waiting.ended.get(), "answered before the position: {}", waiting.said.borrow());
            // Then the position, flat.
            session.book.lock().unwrap().positions.clear();
            session.moved();
            // And, longer after than the book stays quiet, the target cancelled.
            pump(&window, Duration::from_millis(500));
            assert!(!waiting.ended.get(), "answered with the target working: {}", waiting.said.borrow());
            {
                let mut book = session.book.lock().unwrap();
                let order = book.orders.iter_mut().find(|order| order.basket_id == target).expect("the target");
                order.status = trading::Stage::Cancelled.into();
            }
            session.moved();
            let until = Instant::now() + Duration::from_secs(3);
            while !waiting.ended.get() && Instant::now() < until {
                pump(&window, Duration::from_millis(20));
            }
            let woke = waiting.said.borrow().clone();
            assert!(woke.starts_with(&format!("woke filled {stop} B 1 ESZ6 stp")), "{woke}");
            assert!(woke.contains("\npos flat\n"), "{woke}");
            assert!(woke.contains("\nord none\n"), "{woke}");
            assert!(!woke.contains("unsettled"), "{woke}");
        });
    }

    /// Run the window for `long`, hearing the trading service throughout.
    fn pump(window: &Rc<Window>, long: Duration) {
        let context = glib::MainContext::default();
        let until = Instant::now() + long;
        while Instant::now() < until {
            window.desk.tell();
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A wait with nothing to wake it answers at its timeout; a wait on a
    /// price needs no trading, so trading's flag is left off.
    #[test]
    fn a_wait_times_out() {
        crate::ui::on_gtk(|| {
            let (window, pane, _session, _) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.last_price().is_some()));
            let waiting = Rc::new(Terminal::default());
            let (code, _) = command_from(&window, "trading wait --timeout 1 --cross 1", &Typed(waiting.clone()));
            assert_eq!(code, 0);
            let context = glib::MainContext::default();
            let until = Instant::now() + Duration::from_secs(3);
            while !waiting.ended.get() && Instant::now() < until {
                context.iteration(false);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(waiting.said.borrow().starts_with("woke timeout"), "{}", waiting.said.borrow());
        });
    }

    /// The chart in numbers: bars, indicator values, a quote and a
    /// snapshot, with trading's flag off, as they read only the chart. The
    /// snapshot keeps the account, the position and the orders for the flag,
    /// and the stream and the alerts are trading's alone.
    #[test]
    fn a_chart_is_read_in_numbers() {
        crate::ui::on_gtk(|| {
            let (window, pane, _session, _) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.bar_count() > 5));
            let (code, out) = command(&window, "chart bars --last 3 --json");
            assert_eq!(code, 0, "{out}");
            let bars: Value = serde_json::from_str(&out).expect("JSON");
            assert_eq!(bars["bars"].as_array().map(Vec::len), Some(3), "{bars}");
            let close = pane.view.last_price().map(|last| (last * 100.0).round() / 100.0);
            assert_eq!(bars["bars"][2][4].as_f64(), close, "{bars}");
            // As Heikin Ashi candles: what a chart of that style draws of
            // the same bars, whatever style this one is in.
            let (code, out) = command(&window, "chart bars --last 3 --heikin-ashi --json");
            assert_eq!(code, 0, "{out}");
            let candles: Value = serde_json::from_str(&out).expect("JSON");
            assert_eq!(candles["style"], "heikin-ashi", "{candles}");
            let drawn = pane.view.with_bars(|bars| omacharts_engine::heikin_ashi::Candles::of(bars).as_slice().to_vec());
            let round = |price: f64| (price * 100.0).round() / 100.0;
            for (candle, drawn) in candles["bars"].as_array().unwrap().iter().zip(&drawn[drawn.len() - 3..]) {
                assert_eq!(candle[0].as_i64(), Some(drawn.ts), "{candles}");
                assert_eq!((candle[1].as_f64(), candle[4].as_f64()), (Some(round(drawn.open)), Some(round(drawn.close))), "{candles}");
            }
            assert_eq!(candles["bars"][2][5], bars["bars"][2][5], "each with its bar's volume");
            assert!(bars.get("style").is_none(), "the real bars say nothing of a style");
            let (code, out) = command(&window, "chart values --json");
            assert_eq!(code, 0, "{out}");
            let values: Value = serde_json::from_str(&out).expect("JSON");
            assert!(values["indicators"].is_array(), "{values}");
            assert!(values["levels"].is_object(), "{values}");
            let (code, out) = command(&window, "symbol quote ES --json");
            assert_eq!(code, 0, "{out}");
            let quote: Value = serde_json::from_str(&out).expect("JSON");
            assert_eq!(quote["source"], "chart", "{quote}");
            assert_eq!(quote["last"].as_f64(), close, "{quote}");
            assert!(quote["bid"].is_null());

            let (code, out) = command(&window, "trading snapshot --json");
            assert_eq!(code, 0, "{out}");
            let read: Value = serde_json::from_str(&out).expect("JSON");
            assert!(read["bars"].is_array() && read["last"].is_number(), "{read}");
            for key in ["acct", "pos", "ord"] {
                assert!(read.get(key).is_none(), "off, the snapshot says nothing of trading: {read}");
            }
            let (code, out) = command(&window, "trading snapshot");
            assert_eq!(code, 0, "{out}");
            assert!(!out.contains("\nacct ") && !out.contains("\npos "), "{out}");
            for verb in ["trading watch", "trading alert 9000"] {
                let (code, why) = command(&window, verb);
                assert_eq!(code, crate::cli::EXIT_USAGE, "off, {verb} is refused: {why}");
            }

            agents_on();
            let (code, out) = command(&window, "trading snapshot --json");
            assert_eq!(code, 0, "{out}");
            let read: Value = serde_json::from_str(&out).expect("JSON");
            assert!(read["acct"].is_object() && read["pos"].is_object(), "on, the account and the position: {read}");
        });
    }

    /// `chart values` reads every bar of a range in the library's field
    /// names, the newest the latest it gives with no range; refuses an
    /// indicator the chart has not got, and names the kinds there are.
    #[test]
    fn a_charts_indicators_are_read_bar_by_bar() {
        crate::ui::on_gtk(|| {
            let (window, pane, _session, _) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.bar_count() > 40));
            for add in ["chart indicator add sma --period 3", "chart indicator add macd"] {
                let (code, out) = command(&window, add);
                assert_eq!(code, 0, "{out}");
            }
            let read = |line: &str| {
                let (code, out) = command(&window, line);
                assert_eq!(code, 0, "{line}: {out}");
                serde_json::from_str::<Value>(&out).expect("JSON")
            };
            let latest = read("chart values --indicator sma --json");
            let ranged = read("chart values --indicator sma --last 4 --json");
            assert_eq!(ranged["indicators"].as_array().map(Vec::len), Some(1), "{ranged}");
            let bars = ranged["indicators"][0]["bars"].as_array().cloned().unwrap_or_default();
            assert_eq!(bars.len(), 4, "{ranged}");
            assert!(bars.windows(2).all(|two| two[0]["time"].as_i64() < two[1]["time"].as_i64()), "{ranged}");
            assert_eq!(bars[3]["value"], latest["indicators"][0]["value"], "the newest is the latest");
            assert!(ranged.get("levels").is_none(), "{ranged}");

            let macd = read("chart values --indicator macd --last 2 --json");
            let bar = &macd["indicators"][0]["bars"][1];
            for field in ["time", "line", "signal", "histogram"] {
                assert!(bar.get(field).is_some(), "{field}: {macd}");
            }
            let both = read("chart values --indicator sma --indicator macd --visible --json");
            assert_eq!(both["indicators"].as_array().map(Vec::len), Some(2), "{both}");

            let footprint = read("chart values --footprint --json");
            assert_eq!(footprint["indicators"][0]["kind"], "footprint", "{footprint}");

            let (code, _) = command(&window, "chart values --id 999");
            assert_eq!(code, crate::cli::EXIT_NOT_FOUND);
            let (code, _) = command(&window, "chart values --indicator rsi");
            assert_eq!(code, crate::cli::EXIT_NOT_FOUND);
            let (code, why) = command(&window, "chart values --indicator nope");
            assert_eq!(code, crate::cli::EXIT_USAGE);
            assert!(why.contains("large_orders"), "{why}");
            let (code, _) = command(&window, "chart values --last 3 --visible");
            assert_eq!(code, crate::cli::EXIT_USAGE);
        });
    }

    /// `pane`'s newest bar is `bar` (a new one when it begins later), its
    /// indicators worked out again and the chart told, as a tick does.
    fn ticked(window: &Rc<Window>, pane: &Rc<ChartPane>, bar: omacharts_engine::Bar) {
        pane.view.apply_tail(&[bar]);
        let instrument = pane.instrument.borrow().clone().expect("an instrument");
        let drawn = pane.view.with_bars(|bars| window.drawn_indicators(pane, &instrument, pane.timeframe.get(), bars));
        pane.view.set_indicators(drawn);
        window.chart_moved(pane);
    }

    fn lines_of(terminal: &Terminal) -> Vec<Value> {
        terminal.said.borrow().lines().map(|line| serde_json::from_str(line).expect("a JSON line")).collect()
    }

    /// `chart stream` says a snapshot, then an update for each change of
    /// the newest bar and a close as each bar ends, in the readings
    /// `chart values` gives; nothing when the chart moves without its bars
    /// changing; and stops after --count or --for, or when the window goes.
    /// Off the `agent-trading` flag: it trades nothing.
    #[test]
    fn a_stream_says_each_change_of_a_charts_readings() {
        crate::ui::on_gtk(|| {
            let (window, pane, _session, _) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.bar_count() > 40));
            crate::features::force(crate::features::Feature::AgentTrading, false);
            let (code, out) = command(&window, "chart indicator add sma --period 3");
            assert_eq!(code, 0, "{out}");
            let newest = || pane.view.with_bars(|bars| *bars.last().unwrap());

            let streaming = Rc::new(Terminal::default());
            let (code, out) =
                command_from(&window, "chart stream --indicator sma --every 0 --count 3", &Typed(streaming.clone()));
            assert_eq!((code, out.as_str()), (0, ""), "it answers on the terminal");
            let lines = lines_of(&streaming);
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert_eq!(lines[0]["ev"], "snapshot");
            assert_eq!(lines[0]["symbol"], "ES");
            assert_eq!(lines[0]["indicators"][0]["kind"], "sma", "{lines:?}");
            assert_eq!(lines[0]["bar"][0], newest().ts, "{lines:?}");

            // Moved, the bars as they were: nothing to say.
            window.chart_moved(&pane);
            assert_eq!(lines_of(&streaming).len(), 1, "{}", streaming.said.borrow());

            let bar = newest();
            ticked(&window, &pane, omacharts_engine::Bar { close: bar.close + 1.0, high: bar.high.max(bar.close + 1.0), volume: bar.volume + 5.0, ..bar });
            let lines = lines_of(&streaming);
            assert_eq!(lines.len(), 2, "{lines:?}");
            assert_eq!(lines[1]["ev"], "update");
            let near = |said: &Value, price: f64| said.as_f64().is_some_and(|said| (said - price).abs() <= 0.005 + 1e-9);
            assert!(near(&lines[1]["bar"][4], bar.close + 1.0), "{lines:?}");
            let (_, read) = command(&window, "chart values --indicator sma --last 1 --json");
            let read: Value = serde_json::from_str(&read).expect("JSON");
            assert_eq!(lines[1]["indicators"][0]["value"], read["indicators"][0]["bars"][0]["value"], "as chart values reads it");

            let closing = newest();
            let next = omacharts_engine::Bar { ts: closing.ts + pane.timeframe.get().seconds(), open: closing.close, high: closing.close, low: closing.close, close: closing.close, volume: 1.0 };
            ticked(&window, &pane, next);
            let lines = lines_of(&streaming);
            assert_eq!(lines.len(), 4, "{lines:?}");
            assert_eq!((&lines[2]["ev"], &lines[2]["bar"][0]), (&json!("close"), &json!(closing.ts)), "{lines:?}");
            assert_eq!((&lines[3]["ev"], &lines[3]["bar"][0]), (&json!("update"), &json!(next.ts)), "{lines:?}");
            assert!(streaming.ended.get(), "three events, and --count 3");

            // Held back to one update every --every, the last change in it.
            let held = Rc::new(Terminal::default());
            let (code, _) = command_from(&window, "chart stream --id 1 --every 300", &Typed(held.clone()));
            assert_eq!(code, 0);
            for step in 1..=3 {
                let bar = newest();
                ticked(&window, &pane, omacharts_engine::Bar { close: bar.close + 0.25, high: bar.high.max(bar.close + 0.25), volume: bar.volume + step as f64, ..bar });
            }
            assert_eq!(lines_of(&held).len(), 1, "within --every of the snapshot: {}", held.said.borrow());
            assert!(settle(&window, || lines_of(&held).len() == 2), "never said: {}", held.said.borrow());
            let lines = lines_of(&held);
            assert!(near(&lines[1]["bar"][4], newest().close), "the last of them: {lines:?}");
            assert_eq!(lines[1]["indicators"].as_array().map(Vec::len), Some(1), "only --id 1: {lines:?}");

            let timed = Rc::new(Terminal::default());
            let (code, _) = command_from(&window, "chart stream --for 1", &Typed(timed.clone()));
            assert_eq!(code, 0);
            assert!(settle(&window, || timed.ended.get()), "--for 1 never ended it");

            let (code, why) = command_from(&window, "chart stream --id 999", &Typed(Rc::new(Terminal::default())));
            assert_eq!(code, crate::cli::EXIT_NOT_FOUND, "{why}");
            let (code, _) = command_from(&window, "chart stream --every soon", &Typed(Rc::new(Terminal::default())));
            assert_eq!(code, crate::cli::EXIT_USAGE);

            window.agent_closing();
            assert!(held.ended.get(), "still held after the window went");
            assert_eq!(lines_of(&held).last().map(|line| line["ev"].clone()), Some(json!("closed")));
        });
    }

    /// Alerts are set, listed and taken off.
    #[test]
    fn alerts_are_set_listed_and_removed() {
        crate::ui::on_gtk(|| {
            let (window, pane, _session, _) = long_es(trading::Linking::AfterTheFact);
            assert!(settle(&window, || pane.view.last_price().is_some()));
            agents_on();
            let (code, out) = command(&window, "trading alert 9000");
            assert_eq!(code, 0, "{out}");
            let (code, out) = command(&window, "trading alert --json");
            assert_eq!(code, 0, "{out}");
            assert!(out.contains("9000"), "{out}");
            let (code, out) = command(&window, "trading alert --remove 1");
            assert_eq!(code, 0, "{out}");
            assert!(!out.contains("9000"), "{out}");
            let (code, _) = command(&window, "trading alert --remove 1");
            assert_eq!(code, crate::cli::EXIT_NOT_FOUND);
        });
    }
}
