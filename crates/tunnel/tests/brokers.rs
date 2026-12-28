//! Orders to gateways on another computer, through a real sshd. The
//! gateways are simulated, and listen on that computer alone.

use std::time::{Duration, Instant};

use tunnel::desk::{Desk, Held};

fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Long enough for what was written while it stalled to have arrived, had
/// anything been.
const ARRIVED: Duration = Duration::from_millis(600);

/// One test, because where trading goes is the process's.
#[test]
fn orders_go_through_and_none_is_left_on_its_way_when_the_link_stalls() {
    let Some(desk) = Desk::start("brokers") else { return };
    tunnel::adopt(desk.tunnel("client")).unwrap();
    let tunnel = tunnel::through().unwrap();
    interactive_brokers(tunnel);
    sierra(tunnel);
    tunnel.close();
}

fn interactive_brokers(tunnel: &'static tunnel::Tunnel) {
    use ibkr::fake::{ACCOUNT, paper};
    use ibkr::{NewOrder, OrderKind, Side, TimeInForce, Trading};

    let corn = || paper::future(5, "ZC", "CBOT", "20270312", "ZCH7", 5000.0);
    let gateway = paper::gateway(vec![(corn(), "0.0025", 100)], vec![paper::position(&corn(), "2", 22353.01)]);
    let endpoint = gateway.endpoint();
    assert_eq!(endpoint.place(), format!("desk, port {}", endpoint.port));
    let trading = Trading::sign_in(&endpoint, |_| ()).expect("signed in there");
    until("the contract", || trading.book().positions.first().is_some_and(|held| held.contract.tick.is_some()));
    let order = NewOrder {
        account: ACCOUNT.into(),
        contract: trading.book().positions[0].contract.clone(),
        side: Side::Buy,
        qty: 1.0,
        kind: OrderKind::Market,
        price: None,
        time_in_force: TimeInForce::Day,
        tag: "omacharts:1".into(),
    };
    trading.place(&order).expect("placed there");
    until("the fill", || trading.book().fills.len() == 1);
    let resting = NewOrder { kind: OrderKind::Limit, price: Some(430.0), ..order.clone() };
    let resting = trading.place(&resting).expect("placed there");

    std::thread::sleep(ARRIVED);
    let held = Held::hold(tunnel);
    let asked = Instant::now();
    let refused = trading.place(&order).unwrap_err();
    assert!(matches!(refused, ibkr::Error::Unreachable(_)), "known not to be sent: {refused:?}");
    assert!(trading.cancel(&resting).is_err() && trading.modify(&resting, 431.0).is_err());
    assert!(asked.elapsed() < Duration::from_secs(8), "said soon: {:?}", asked.elapsed());
    drop(held);
    std::thread::sleep(ARRIVED);
    assert_eq!(trading.book().fills.len(), 1, "it arrived late");
    let still = trading.book().orders.into_iter().find(|order| order.id == resting).unwrap();
    assert_eq!((still.price, still.stage), (Some(430.0), ibkr::Stage::Working));

    // A group is asked for once: nothing of it went.
    let held = Held::hold(tunnel);
    let exit = |kind, price| NewOrder { side: Side::Sell, kind, price: Some(price), ..order.clone() };
    let pair = [exit(OrderKind::Limit, 450.0), exit(OrderKind::Stop, 440.0)];
    let working = trading.book().orders.len();
    assert!(matches!(trading.place_group(&pair), Err(ibkr::Error::Unreachable(_))));
    assert!(matches!(trading.flatten(ACCOUNT, 5, "omacharts:9"), Err(ibkr::Error::Unreachable(_))));
    drop(held);
    std::thread::sleep(ARRIVED);
    assert_eq!(trading.book().orders.len(), working);
    assert!(trading.book().orders.iter().any(|order| order.id == resting && order.stage == ibkr::Stage::Working), "its stop is still there");

    // Stalled once the flatten has begun: nobody is told the stop is gone.
    until("answering", || tunnel.alive());
    let held = Held::hold(tunnel);
    let said = trading.flatten(ACCOUNT, 5, "omacharts:10").unwrap_err();
    assert!(matches!(&said, ibkr::Error::Partly(why) if why.contains("may or may not have been cancelled") && !why.contains("nothing was sent")), "{said:?}");
    drop(held);
    until("back after it", || trading.book().synced && tunnel.alive());

    // Lost, and back by itself: the login with it, and orders after it.
    until("signed in again", || trading.book().synced && tunnel.alive());
    tunnel::desk::cut(tunnel);
    until("noticed", || !trading.book().synced);
    until("back", || trading.book().synced);
    trading.place(&order).expect("placed again");

    let nobody = ibkr::Endpoint { port: tunnel::desk::free_port(), ..endpoint };
    let said = Trading::sign_in(&nobody, |_| ()).err().unwrap().to_string();
    assert!(said.contains("no TWS or IB Gateway at desk, port"), "{said}");
}

fn sierra(tunnel: &'static tunnel::Tunnel) {
    use dtc::{NewOrder, OrderKind, Side, TimeInForce, Trading};

    const PLACE: u16 = 208;
    let fake = dtc::fake::Fake::builder().account("Sim1").position("Sim1", "ESZ26_FUT_CME", 2, 7650.25).start();
    let trading = Trading::sign_in(&fake.endpoint(), "omacharts test", |_| ()).expect("signed in there");
    let order = NewOrder {
        account: "Sim1".into(),
        symbol: "ESZ26_FUT_CME".into(),
        exchange: None,
        side: Side::Buy,
        qty: 1,
        kind: OrderKind::Limit,
        price1: Some(7600.0),
        price2: None,
        time_in_force: TimeInForce::Day,
        tag: None,
    };
    trading.place(&order).expect("placed there");
    assert_eq!(fake.received_of(PLACE).len(), 1);
    std::thread::sleep(ARRIVED);
    let held = Held::hold(tunnel);
    let refused = trading.place(&order).unwrap_err();
    assert!(matches!(refused, dtc::Error::Rejected(_)), "known not to be sent: {refused:?}");
    drop(held);
    std::thread::sleep(ARRIVED);
    assert_eq!(fake.received_of(PLACE).len(), 1, "it arrived late");

    until("answering", || tunnel.alive());
    let held = Held::hold(tunnel);
    let said = trading.flatten("Sim1", "ESZ26_FUT_CME").unwrap_err();
    assert!(matches!(&said, dtc::Error::Unreachable(why) if why.contains("may or may not have been cancelled") && !why.contains("nothing was sent")), "{said:?}");
    drop(held);
}
