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
