//! What the accounts of a gateway hold, as this crate reads it:
//!
//!     cargo run -p ibkr --example book [PORT] [--orders]
//!
//! With `--orders`, and on a paper account alone, a limit far under the
//! market is placed on MES, moved, and cancelled. Accounts are not named.

use std::time::Duration;

use ibkr::symbols::Instrument;
use ibkr::{Endpoint, NewOrder, OrderKind, Side, TimeInForce, Trading};

fn main() -> Result<(), ibkr::Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = args.iter().find_map(|arg| arg.parse().ok()).unwrap_or(ibkr::DEFAULT_PORT);
    let started = std::time::Instant::now();
    let trading = Trading::sign_in(&Endpoint { port, ..Endpoint::default() }, |pulse| println!("  {pulse:?}"))?;
    println!("signed in within {:?}", started.elapsed());
    std::thread::sleep(Duration::from_secs(2));
    let book = trading.book();
    println!("{} accounts, every one paper: {}", book.accounts.len(), book.accounts.iter().all(|id| id.starts_with('D')));
    for held in &book.positions {
        println!("position {} {} at {:?}, open {:?}", held.contract.local, held.qty, held.avg_price, held.open_pnl);
    }
    for order in &book.orders {
        println!("order {} {:?} {} {:?} {:?}, ours {}", order.contract.local, order.side, order.qty, order.price, order.stage, order.ours);
    }
    for fill in &book.fills {
        println!("fill {} {:?} {} at {} on {}", fill.contract.local, fill.side, fill.qty, fill.price, fill.time);
    }
    if !args.iter().any(|arg| arg == "--orders") {
        return Ok(());
    }
    let account = trading.accounts().into_iter().next().filter(|id| id.starts_with("DU")).expect("a paper account");
    let mes = Instrument::Future { root: "MES".into(), exchange: "CME".into(), month: None };
    let contract = trading.listed(&mes)?.into_iter().next().expect("MES");
    println!("{contract:?}");
    let started = std::time::Instant::now();
    let id = trading.place(&NewOrder {
        account,
        contract,
        side: Side::Buy,
        qty: 1.0,
        kind: OrderKind::Limit,
        price: Some(7100.0),
        time_in_force: TimeInForce::Day,
        tag: "omacharts:example".into(),
    })?;
    println!("placed within {:?}", started.elapsed());
    trading.modify(&id, 7101.25)?;
    std::thread::sleep(Duration::from_secs(1));
    let price = trading.book().orders.iter().find(|order| order.id == id).and_then(|order| order.price);
    println!("moved to {price:?}");
    trading.cancel(&id)?;
    println!("{:?}", trading.book().orders.iter().find(|order| order.id == id).map(|order| &order.stage));
    Ok(())
}
