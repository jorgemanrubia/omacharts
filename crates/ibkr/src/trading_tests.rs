//! Against a gateway in memory that trades one corn contract as the paper
//! gateway was heard to.

use super::*;
use crate::fake::{ACCOUNT, Gateway, paper};

const SOON: Duration = Duration::from_secs(3);
const CORN: i64 = 5;

fn corn() -> Body {
    paper::future(CORN, "ZC", "CBOT", "20270312", "ZCH7", 5000.0)
}

fn position(qty: &str, cost: f64) -> (u32, Body) {
    paper::position(&corn(), qty, cost)
}

fn open(number: i64, client: i64, order: &Body, status: &str) -> (u32, Body) {
    paper::open(&corn(), number, client, order, status)
}

fn gateway(standing: Vec<(u32, Body)>) -> Gateway {
    paper::gateway(vec![(corn(), "0.0025", 100)], standing)
}

fn signed_in(gateway: &Gateway) -> (Trading, mpsc::Receiver<Pulse>) {
    let (tell, told) = mpsc::channel();
    let trading = Trading::sign_in(&gateway.endpoint(), move |pulse| drop(tell.send(pulse))).unwrap();
    (trading, told)
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + SOON;
    while !ready() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn new(side: Side, kind: OrderKind, price: Option<f64>) -> NewOrder {
    NewOrder {
        account: ACCOUNT.into(),
        contract: listed(corn().fields(), Some(Body::new().text(2, "0.0025").int(5, 100).fields())).unwrap(),
        side,
        qty: 1.0,
        kind,
        price,
        time_in_force: TimeInForce::Day,
        tag: "omacharts:1".into(),
    }
}

#[test]
fn signing_in_brings_the_whole_book() {
    let theirs = Body::new().text(5, "SELL").text(6, "2").text(8, "LMT").double(9, 460.0).text(11, "GTC").text(12, ACCOUNT);
    let gateway = gateway(vec![position("2", 22353.01), open(70, 99, &theirs, "Submitted")]);
    let (trading, _told) = signed_in(&gateway);
    until("the position's units and profit", || {
        trading.book().positions.first().is_some_and(|held| held.contract.tick.is_some() && held.open_pnl.is_some())
    });
    let book = trading.book();
    assert!(book.synced);
    let held = &book.positions[0];
    assert_eq!((held.qty, held.contract.point, held.contract.tick), (2.0, 50.0, Some(0.25)));
    assert!((held.avg_price.unwrap() - 447.0602).abs() < 1e-9, "cents, commission and all");
    assert_eq!(held.open_pnl, Some(12.5));
    let money = &book.balances[0];
    assert_eq!((money.net, money.cash, money.day_pnl), (Some(1_000_000.5), Some(900.0), Some(-18.5)));
    let order = &book.orders[0];
    assert_eq!((order.price, order.ours, &order.stage), (Some(460.0), false, &Stage::Working));
    let refused = trading.cancel(&order.id).unwrap_err().to_string();
    assert!(refused.contains("another program"), "{refused}");
}

/// The position is there with its fill, and the gateway's late "0" does
/// not take it away.
#[test]
fn a_fill_moves_the_position_at_once() {
    let gateway = gateway(Vec::new());
    let (trading, _told) = signed_in(&gateway);
    let id = trading.place(&new(Side::Buy, OrderKind::Market, None)).unwrap();
    until("the fill", || trading.book().fills.len() == 1);
    // Whatever is behind the fill has been read once this has answered.
    trading.refresh().unwrap();
    let book = trading.book();
    assert_eq!(book.fills[0].order, id);
    assert_eq!(book.positions.iter().map(|held| held.qty).collect::<Vec<_>>(), [1.0]);
    until("the average in cents", || trading.book().positions[0].avg_price == Some(447.0));

    assert_eq!(trading.flatten(ACCOUNT, CORN, "omacharts:2"), Ok(0));
    until("flat", || trading.book().positions.is_empty());
    assert_eq!(trading.flatten(ACCOUNT, CORN, "omacharts:3"), Ok(0), "nothing left to close");
    assert_eq!(trading.book().fills.len(), 2, "and nothing sold twice");
}

#[test]
fn an_order_is_moved_and_cancelled_and_a_refusal_is_said() {
    let gateway = gateway(Vec::new());
    let (trading, _told) = signed_in(&gateway);
    let id = trading.place(&new(Side::Buy, OrderKind::Limit, Some(430.25))).unwrap();
    trading.modify(&id, 431.5).unwrap();
    until("moved", || trading.book().orders[0].price == Some(431.5));
    assert_eq!(trading.book().orders.len(), 1);
    assert_eq!(trading.book().orders[0].tag, "omacharts:1");
    trading.cancel(&id).unwrap();
    assert_eq!(trading.book().orders[0].stage, Stage::Cancelled);
    assert!(trading.modify(&id, 432.0).is_err(), "not once it is over");
    let refused = trading.place(&new(Side::Buy, OrderKind::Limit, Some(1.0)));
    assert!(matches!(refused, Err(Error::Said { code: 201, .. })), "{refused:?}");
}

#[test]
fn exits_wait_for_their_entry_and_cancel_each_other() {
    let gateway = gateway(Vec::new());
    let (trading, _told) = signed_in(&gateway);
    let exits = vec![new(Side::Sell, OrderKind::Limit, Some(450.0)), new(Side::Sell, OrderKind::Stop, Some(440.0))];
    let ids = trading.place_bracket(&new(Side::Buy, OrderKind::Limit, Some(445.0)), &[exits]).unwrap();
    let book = trading.book();
    let of = |id: &String| book.orders.iter().find(|order| order.id == *id).unwrap();
    let (entry, target, stop) = (of(&ids[0]), of(&ids[1]), of(&ids[2]));
    assert_eq!((target.parent, stop.parent, entry.parent), (entry.number, entry.number, 0));
    assert!(!target.group.is_empty() && target.group == stop.group && entry.group.is_empty());
    assert_eq!(stop.price, Some(440.0));
    assert_eq!(trading.cancel_all(ACCOUNT, None, SOON), Ok(0));
}

#[test]
fn a_drop_is_said_and_the_book_comes_back() {
    let gateway = gateway(vec![position("2", 22353.01)]);
    let (trading, told) = signed_in(&gateway);
    // The gateway has not let go of the number that dropped at first.
    gateway.linger(1);
    gateway.drop_everyone();
    let next = |wanted: &str, is: fn(&Pulse) -> bool| while !is(&told.recv_timeout(SOON).expect(wanted)) {};
    next("lost", |pulse| matches!(pulse, Pulse::Lost(_)));
    next("back", |pulse| *pulse == Pulse::Back);
    assert!(trading.book().synced);
    assert_eq!(trading.book().positions.len(), 1);
    let id = trading.place(&new(Side::Buy, OrderKind::Limit, Some(430.0))).expect("orders go out again");
    trading.modify(&id, 431.0).expect("as who placed them");
}

/// Whatever takes the gateway away, the book is whole again after it.
#[test]
fn it_recovers_from_a_hang_and_from_ib_being_gone() {
    let gateway = gateway(vec![position("2", 22353.01)]);
    let (trading, told) = signed_in(&gateway);
    let next = |wanted: &str, is: fn(&Pulse) -> bool| while !is(&told.recv_timeout(SOON).expect(wanted)) {};
    let said = |code| Body::new().int(1, -1).int(3, code).text(4, "connectivity");

    gateway.push(4, &said(1100));
    next("lost", |pulse| matches!(pulse, Pulse::Lost(_)));
    let refused = trading.place(&new(Side::Buy, OrderKind::Limit, Some(430.0))).unwrap_err();
    assert!(matches!(refused, Error::Unreachable(_)), "nothing is sent into the void: {refused:?}");
    gateway.push(4, &said(1102));
    next("back", |pulse| *pulse == Pulse::Back);
    trading.place(&new(Side::Buy, OrderKind::Limit, Some(430.0))).expect("and orders go again");

    gateway.hang(true);
    next("lost to a hang", |pulse| matches!(pulse, Pulse::Lost(_)));
    gateway.hang(false);
    let deadline = Instant::now() + Duration::from_secs(12);
    while !trading.book().synced {
        assert!(Instant::now() < deadline, "never back from a hang");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(trading.book().positions.len(), 1);
}

/// The gateway not up yet is waited for, and not given up on.
#[test]
fn a_gateway_that_comes_up_later_is_signed_in_to() {
    let gateway = gateway(vec![position("2", 22353.01)]);
    gateway.hang(true);
    let (tell, told) = mpsc::channel();
    let why = Error::Unreachable("refused".into());
    let trading = Trading::awaiting(&gateway.endpoint(), why.clone(), move |pulse| drop(tell.send(pulse))).unwrap();
    assert_eq!(trading.trouble(), Some(why));
    gateway.hang(false);
    while told.recv_timeout(Duration::from_secs(12)).expect("signed in by itself") != Pulse::Back {}
    assert_eq!((trading.trouble(), trading.book().positions.len()), (None, 1));
}

/// IB tells a fill and the position it makes in either order, and the
/// position several times over, late ones among them. It is counted once.
#[test]
fn a_fill_is_counted_once_whichever_comes_first() {
    let gateway = gateway(vec![position("1", 22_350.0)]);
    let (trading, _told) = signed_in(&gateway);
    let held = || trading.book().positions.iter().map(|held| held.qty).collect::<Vec<_>>();
    let mut number = 100;
    // What is told, and the one quantity right after it.
    let mut tell = |told: Vec<&str>, after: &[f64]| {
        for part in &told {
            match *part {
                "BOT" | "SLD" => {
                    number += 1;
                    let (id, body) = paper::execution(&corn(), number, part, "1");
                    gateway.push(id, &body);
                }
                qty => gateway.push(POSITION, &position(qty, 22_350.0).1),
            }
        }
        until(&format!("{after:?} after {told:?}"), || trading.book().fills.len() as i64 == number - 100 && held() == after);
        // Nothing late changes it, nor does asking again.
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(held(), after, "after {told:?}");
    };
    tell(vec!["2", "BOT", "2", "2"], &[2.0]);
    tell(vec!["SLD", "2", "1"], &[1.0]);
    tell(vec!["0", "SLD", "0", "0", "0"], &[]);
    tell(vec!["SLD", "0", "-1"], &[-1.0]);
    // Two fills behind one position, and one ahead of its fill by a part.
    tell(vec!["1", "BOT", "BOT", "1"], &[1.0]);
    tell(vec!["2", "BOT", "BOT", "2", "3"], &[3.0]);
    // Asked again, it is whatever IB says it is.
    until("IB's own count", || held() == [1.0]);
}

/// An order said to be filled before its fill is told: a flatten waits for
/// it, and closes it.
#[test]
fn a_flatten_counts_a_fill_not_told_yet() {
    let gateway = gateway(Vec::new());
    let (trading, _told) = signed_in(&gateway);
    trading.place(&new(Side::Buy, OrderKind::Limit, Some(447.0))).unwrap();
    let number = trading.book().orders[0].number;
    let (id, filled) = paper::status(number, "Filled", "1");
    gateway.push(id, &filled);
    until("filled", || trading.book().orders[0].stage == Stage::Filled);
    assert!(trading.book().positions.is_empty(), "its fill not told");
    std::thread::scope(|scope| {
        let flatten = scope.spawn(|| trading.flatten(ACCOUNT, CORN, "omacharts:2"));
        std::thread::sleep(Duration::from_millis(100));
        let (id, fill) = paper::execution(&corn(), number, "BOT", "1");
        gateway.push(id, &fill);
        assert_eq!(flatten.join().unwrap(), Ok(0));
    });
    until("sold", || trading.book().fills.last().is_some_and(|fill| fill.side == Side::Sell));
    until("flat", || trading.book().positions.is_empty());
}

/// Another API client opens a bracket and later closes it: IB pushes the
/// position change live, and this session automatically re-asks `ALL_OPEN_ORDERS`
/// and `EXECUTIONS` so the foreign stop and target appear — and resolve cleanly
/// to `Filled` vs `Cancelled` once closed — without disturbing working orders
/// placed by this session itself.
#[test]
fn another_clients_position_change_refreshes_working_orders() {
    let foreign: Arc<Mutex<Vec<(u32, Body)>>> = Arc::default();
    let foreign_fills: Arc<Mutex<Vec<(u32, Body)>>> = Arc::default();
    let foreign_ans = foreign.clone();
    let fills_ans = foreign_fills.clone();
    let base = vec![(corn(), "0.25", 1)];
    let gateway = Gateway::start(move |id, request| {
        let first = request.fields().get(1).map_or(0, |value| value.int());
        match id {
            POSITIONS => vec![(POSITIONS_END, Body::new())],
            OPEN_ORDERS => vec![(OPEN_END, Body::new())],
            ALL_OPEN_ORDERS => {
                let mut out = lock(&foreign_ans).clone();
                out.push((OPEN_END, Body::new()));
                out
            }
            EXECUTIONS => {
                let mut out: Vec<(u32, Body)> = lock(&fills_ans)
                    .iter()
                    .map(|(mid, body)| {
                        let req_body = body.fields().fold(Body::new().int(1, first), |acc, (tag, value)| match (tag, value) {
                            (2 | 3, crate::wire::Value::Bytes(part)) => acc.message(tag, &Body::from(part)),
                            _ => acc,
                        });
                        (*mid, req_body)
                    })
                    .collect();
                out.push((EXECUTIONS_END, Body::new().int(1, first)));
                out
            }
            SUMMARY => {
                let row = |tag, value| (SUMMARY_ROW, Body::new().int(1, first).text(2, ACCOUNT).text(3, tag).text(4, value).text(5, "USD"));
                vec![row("NetLiquidation", "100000"), (SUMMARY_END, Body::new().int(1, first))]
            }
            PNL => vec![(PNL_IS, Body::new().int(1, first).double(2, 0.0).double(3, 0.0))],
            PNL_SINGLE => vec![(PNL_SINGLE_IS, Body::new().int(1, first).double(4, 0.0))],
            9 => {
                let details = Body::new().text(2, base[0].1).int(5, base[0].2);
                vec![(10, Body::new().int(1, first).message(2, &base[0].0).message(3, &details)), (52, Body::new().int(1, first))]
            }
            PLACE => {
                let order = request.fields().get(3).unwrap().fields();
                let body = order.fold(Body::new(), |body, (tag, value)| match value {
                    crate::wire::Value::Bytes(_) => body.text(tag, value.text()),
                    crate::wire::Value::Varint(n) => body.int(tag, n as i64),
                    _ => body.double(tag, value.double().unwrap_or_default()),
                });
                vec![paper::open(&base[0].0, first, 0, &body, "Submitted"), paper::status(first, "Submitted", "0")]
            }
            _ => Vec::new(),
        }
    });
    let (trading, _told) = signed_in(&gateway);
    // Place one order of our own so we verify foreign refresh never prunes it.
    let own_id = trading.place(&new(Side::Buy, OrderKind::Limit, Some(440.0))).unwrap();

    // Another client (client_id=77) opens +2 with a stop (perm 9301) and target (perm 9302).
    let stop = Body::new().text(5, "SELL").text(6, "2").text(8, "STP").double(10, 442.0).text(11, "GTC").text(12, ACCOUNT);
    let target = Body::new().text(5, "SELL").text(6, "2").text(8, "LMT").double(9, 455.0).text(11, "GTC").text(12, ACCOUNT);
    *lock(&foreign) = vec![
        paper::open(&corn(), 301, 77, &stop, "Submitted"),
        paper::open(&corn(), 302, 77, &target, "Submitted"),
    ];
    gateway.push(POSITION, &position("2", 44_700.0).1);

    until("foreign stop and target appear", || {
        let orders = trading.book().orders;
        orders.iter().any(|o| !o.ours && o.kind == OrderKind::Stop && o.price == Some(442.0) && o.stage.working())
            && orders.iter().any(|o| !o.ours && o.kind == OrderKind::Limit && o.price == Some(455.0) && o.stage.working())
    });

    // Later the foreign target (302 -> perm 9302) fills and its paired stop (301 -> perm 9301) is cancelled.
    lock(&foreign).clear();
    *lock(&foreign_fills) = vec![paper::execution(&corn(), 302, "SLD", "2")];
    gateway.push(POSITION, &position("0", 0.0).1);

    until("foreign target marked filled, paired stop cancelled, and own order kept", || {
        let orders = trading.book().orders;
        orders.iter().any(|o| o.id == "9302" && o.stage == Stage::Filled && o.filled == 2.0)
            && orders.iter().any(|o| o.id == "9301" && o.stage == Stage::Cancelled)
            && orders.iter().any(|o| o.id == own_id && o.ours && o.stage.working())
    });

    // Late-arriving foreign exit placed after the first listing is caught by the follow-up.
    let late_stop = Body::new().text(5, "SELL").text(6, "1").text(8, "STP").double(10, 441.0).text(11, "GTC").text(12, ACCOUNT);
    gateway.push(POSITION, &position("1", 22_350.0).1);
    std::thread::sleep(Duration::from_millis(85));
    *lock(&foreign) = vec![paper::open(&corn(), 303, 77, &late_stop, "Submitted")];

    until("follow-up listing picks up late foreign exit", || {
        trading.book().orders.iter().any(|o| o.id == "9303" && !o.ours && o.stage.working())
    });

    // A continuous burst of position updates every 20 ms (well under OTHER_ORDERS = 60 ms)
    // must still trigger a refresh *while* the burst is ongoing instead of starving it.
    let burst_stop = Body::new().text(5, "SELL").text(6, "2").text(8, "STP").double(10, 443.0).text(11, "GTC").text(12, ACCOUNT);
    *lock(&foreign) = vec![paper::open(&corn(), 304, 77, &burst_stop, "Submitted")];
    let mut seen_during_burst = false;
    for step in 0..40 {
        let qty = if step % 2 == 0 { "2" } else { "3" };
        gateway.push(POSITION, &position(qty, 44_700.0).1);
        std::thread::sleep(Duration::from_millis(20));
        if trading.book().orders.iter().any(|o| o.id == "9304" && !o.ours && o.stage.working()) {
            seen_during_burst = true;
            break;
        }
    }
    assert!(seen_during_burst, "order refresh was starved while position updates kept arriving");
}

#[test]
fn foreign_filled_order_without_execution_does_not_stall_flatten() {
    let theirs = Body::new().text(5, "BUY").text(6, "1").text(8, "LMT").double(9, 447.0).text(11, "GTC").text(12, ACCOUNT);
    let gateway = gateway(vec![open(71, 99, &theirs, "Filled")]);
    let (trading, _told) = signed_in(&gateway);
    // Mark the foreign order as filled with no local execution record.
    let (id, status) = paper::status(71, "Filled", "1");
    gateway.push(id, &status);
    let started = Instant::now();
    assert_eq!(trading.flatten(ACCOUNT, CORN, "omacharts:4"), Ok(0));
    assert!(started.elapsed() < Duration::from_secs(1), "foreign order should not stall flatten for 2s: {:?}", started.elapsed());
}

#[test]
fn position_change_during_sync_defers_order_refresh() {
    for synced in [false, true] {
        let mut state = State::default();
        state.synced = synced;
        state.syncing = true;
        let body = position("2", 44_700.0).1;
        let mut jobs = Vec::new();
        assert!(state.position(body.fields(), &mut jobs).is_some());
        assert!(
            !jobs.iter().any(|job| matches!(job, Job::Orders)),
            "syncing defers instead of scheduling immediately (synced={synced})"
        );
        assert!(state.orders_dirty, "deferred flag recorded for post-sync refresh (synced={synced})");
        assert_eq!(
            state.held[&(ACCOUNT.to_string(), CORN)].ahead.is_some(),
            synced,
            "ahead is only tracked once synced (synced={synced})"
        );
    }
}

#[test]
fn partial_fill_then_cancel_reconciles_as_cancelled_for_foreign_and_own_orders() {
    let mut state = State::default();
    let contract = listed(corn().fields(), None).unwrap();
    let make_order = |perm: i64, ours: bool| Order {
        id: perm.to_string(),
        number: 1,
        account: ACCOUNT.into(),
        contract: contract.clone(),
        side: Side::Buy,
        qty: 2.0,
        kind: OrderKind::Limit,
        price: Some(447.0),
        stage: Stage::Working,
        filled: 0.0,
        avg_fill_price: None,
        ours,
        at: 1_700_000_000,
        tag: String::new(),
        parent: 0,
        group: String::new(),
        group_kind: 0,
        tif: "DAY".into(),
        limit: Some(447.0),
        aux: None,
    };
    state.orders.insert(9101, make_order(9101, false));
    state.orders.insert(9102, make_order(9102, true));
    for (exec_id, order_id) in [("e1", "9101"), ("e2", "9102")] {
        state.fills.push(Fill {
            id: exec_id.into(),
            order: order_id.into(),
            account: ACCOUNT.into(),
            contract: contract.clone(),
            side: Side::Buy,
            qty: 1.0,
            price: 447.25,
            time: "20261224 05:22:54 US/Central".into(),
        });
    }

    // Foreign-only reconcile settles the foreign order as Cancelled (with filled=1) and leaves ours Working.
    state.reconcile_unlisted(true);
    let foreign = &state.orders[&9101];
    assert_eq!(foreign.stage, Stage::Cancelled);
    assert_eq!(foreign.filled, 1.0);
    assert_eq!(foreign.avg_fill_price, Some(447.25));
    assert_eq!(state.orders[&9102].stage, Stage::Working);

    // Full reconcile (as in sync()) also settles our partly-filled unlisted order as Cancelled, never Filled.
    state.reconcile_unlisted(false);
    let own = &state.orders[&9102];
    assert_eq!(own.stage, Stage::Cancelled);
    assert_eq!(own.filled, 1.0);
    assert_eq!(own.avg_fill_price, Some(447.25));
}

/// A bracket whose child target leg receives no unsolicited ack is reconciled
/// via `OPEN_ORDERS` before timing out, avoiding an unnecessary cancel/undo.
#[test]
fn bracket_reconciles_silent_child_via_open_orders_before_timeout() {
    let accepted: Arc<Mutex<Vec<(i64, Body)>>> = Arc::default();
    let cancels: Arc<Mutex<Vec<i64>>> = Arc::default();
    let open_asks: Arc<Mutex<usize>> = Arc::default();
    let acc_h = accepted.clone();
    let can_h = cancels.clone();
    let ask_h = open_asks.clone();
    let base = vec![(corn(), "0.25", 1)];
    let gateway = Gateway::start(move |id, request| {
        let first = request.fields().get(1).map_or(0, |value| value.int());
        match id {
            POSITIONS => vec![(POSITIONS_END, Body::new())],
            OPEN_ORDERS => {
                *lock(&ask_h) += 1;
                let mut out: Vec<(u32, Body)> = lock(&acc_h)
                    .iter()
                    .map(|(num, body)| paper::open(&base[0].0, *num, 0, body, "Submitted"))
                    .collect();
                out.push((OPEN_END, Body::new()));
                out
            }
            ALL_OPEN_ORDERS => vec![(OPEN_END, Body::new())],
            EXECUTIONS => vec![(EXECUTIONS_END, Body::new().int(1, first))],
            SUMMARY => {
                let row = |tag, value| (SUMMARY_ROW, Body::new().int(1, first).text(2, ACCOUNT).text(3, tag).text(4, value).text(5, "USD"));
                vec![row("NetLiquidation", "100000"), (SUMMARY_END, Body::new().int(1, first))]
            }
            PNL => vec![(PNL_IS, Body::new().int(1, first).double(2, 0.0).double(3, 0.0))],
            9 => {
                let details = Body::new().text(2, base[0].1).int(5, base[0].2);
                vec![(10, Body::new().int(1, first).message(2, &base[0].0).message(3, &details)), (52, Body::new().int(1, first))]
            }
            PLACE => {
                let order = request.fields().get(3).unwrap().fields();
                let kind = order.get(8).map_or("", |v| v.text()).to_string();
                let body = order.fold(Body::new(), |body, (tag, value)| match value {
                    crate::wire::Value::Bytes(_) => body.text(tag, value.text()),
                    crate::wire::Value::Varint(n) => body.int(tag, n as i64),
                    _ => body.double(tag, value.double().unwrap_or_default()),
                });
                lock(&acc_h).push((first, body.clone()));
                // Drop unsolicited ack on the LMT target leg; only OPEN_ORDERS will reveal it.
                if kind == "LMT" {
                    Vec::new()
                } else {
                    vec![paper::open(&base[0].0, first, 0, &body, "Submitted"), paper::status(first, "Submitted", "0")]
                }
            }
            CANCEL => {
                lock(&can_h).push(first);
                Vec::new()
            }
            _ => Vec::new(),
        }
    });

    let (trading, _told) = signed_in(&gateway);
    let asks_before = *lock(&open_asks);
    let exits = vec![new(Side::Sell, OrderKind::Limit, Some(450.0)), new(Side::Sell, OrderKind::Stop, Some(440.0))];
    let ids = trading.place_bracket(&new(Side::Buy, OrderKind::Market, None), &[exits]).expect("reconciled via OPEN_ORDERS");
    assert_eq!(ids.len(), 3);
    assert!(*lock(&open_asks) > asks_before, "expected OPEN_ORDERS reconciliation request");
    assert!(lock(&cancels).is_empty(), "must not cancel a bracket reconciled as working");
}

/// If a bracket leg genuinely never appears even after `OPEN_ORDERS`, `place_bracket`
/// still times out and cancels every leg of the bracket.
#[test]
fn bracket_still_cancels_and_times_out_when_leg_truly_missing() {
    let cancels: Arc<Mutex<Vec<i64>>> = Arc::default();
    let can_h = cancels.clone();
    let base = vec![(corn(), "0.25", 1)];
    let gateway = Gateway::start(move |id, request| {
        let first = request.fields().get(1).map_or(0, |value| value.int());
        match id {
            POSITIONS => vec![(POSITIONS_END, Body::new())],
            OPEN_ORDERS | ALL_OPEN_ORDERS => vec![(OPEN_END, Body::new())],
            EXECUTIONS => vec![(EXECUTIONS_END, Body::new().int(1, first))],
            SUMMARY => {
                let row = |tag, value| (SUMMARY_ROW, Body::new().int(1, first).text(2, ACCOUNT).text(3, tag).text(4, value).text(5, "USD"));
                vec![row("NetLiquidation", "100000"), (SUMMARY_END, Body::new().int(1, first))]
            }
            PNL => vec![(PNL_IS, Body::new().int(1, first).double(2, 0.0).double(3, 0.0))],
            9 => {
                let details = Body::new().text(2, base[0].1).int(5, base[0].2);
                vec![(10, Body::new().int(1, first).message(2, &base[0].0).message(3, &details)), (52, Body::new().int(1, first))]
            }
            PLACE => {
                let order = request.fields().get(3).unwrap().fields();
                let kind = order.get(8).map_or("", |v| v.text()).to_string();
                let body = order.fold(Body::new(), |body, (tag, value)| match value {
                    crate::wire::Value::Bytes(_) => body.text(tag, value.text()),
                    crate::wire::Value::Varint(n) => body.int(tag, n as i64),
                    _ => body.double(tag, value.double().unwrap_or_default()),
                });
                if kind == "LMT" {
                    Vec::new()
                } else {
                    vec![paper::open(&base[0].0, first, 0, &body, "Submitted"), paper::status(first, "Submitted", "0")]
                }
            }
            CANCEL => {
                lock(&can_h).push(first);
                Vec::new()
            }
            _ => Vec::new(),
        }
    });

    let (trading, _told) = signed_in(&gateway);
    let exits = vec![new(Side::Sell, OrderKind::Limit, Some(450.0)), new(Side::Sell, OrderKind::Stop, Some(440.0))];
    let err = trading.place_bracket(&new(Side::Buy, OrderKind::Market, None), &[exits]).unwrap_err();
    assert_eq!(err, Error::Timeout);
    until("every leg of the timed-out bracket is cancelled", || lock(&cancels).len() == 3);
}

#[test]
fn filled_order_status_never_regresses_on_late_cancel() {
    let mut state = State::default();
    let contract = listed(corn().fields(), None).unwrap();
    state.orders.insert(
        7001,
        Order {
            id: "7001".into(),
            account: ACCOUNT.into(),
            contract,
            side: Side::Buy,
            qty: 1.0,
            filled: 1.0,
            price: None,
            kind: OrderKind::Market,
            avg_fill_price: Some(447.25),
            stage: Stage::Filled,
            tag: "omatm-x-e".into(),
            group: String::new(),
            ours: true,
            at: now(),
            number: 11,
            parent: 0,
            tif: "DAY".into(),
            limit: None,
            aux: None,
            group_kind: 0,
        },
    );

    // A stale/raced Cancelled status with filled=0 and avg_price=0 must never
    // erase a terminal Filled order's stage, filled qty, or fill price.
    let cancel_msg = Body::new().int(1, 11).text(2, "Cancelled").text(3, "0").double(5, 0.0).int(6, 7001);
    let mut jobs = Vec::new();
    state.fold(Message { id: STATUS, fields: cancel_msg.fields() }, &mut jobs);

    let order = &state.orders[&7001];
    assert_eq!(order.stage, Stage::Filled);
    assert_eq!(order.filled, 1.0);
    assert_eq!(order.avg_fill_price, Some(447.25));
}

#[test]
fn a_stop_of_another_program_is_not_said_to_be_gone() {
    let said = |left| Cancels { sent: 1, done: 1, left }.half_closed(false, "it does not answer");
    assert!(said(0).contains("no longer working"));
    assert!(said(1).contains("may or may not have been cancelled"));
}
