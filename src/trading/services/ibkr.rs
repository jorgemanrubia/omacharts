//! Interactive Brokers, as a [`TradingService`] and its [`Session`].
//!
//! The TWS or IB Gateway running on this machine is signed in to IB, and
//! takes this app on its word; so a login is where it listens, port 4002
//! unless said otherwise, and its accounts are whatever it is signed in to.
//!
//! **Contracts are the exchange's spelling above this**, `ESH7`, `6EH7`,
//! `SILH7`, and a share its ticker, `BRK.B`. IB's own names, and the number
//! an order must carry, are [`ibkr`]'s to find.
//!
//! **Futures and US shares trade.** Anything else an account holds, an
//! option or a currency, is shown under IB's name for it.
//!
//! **A gateway that is down is waited for.** The session says it is lost
//! and why, and is signed in by itself when the gateway is back, whether it
//! went down meanwhile or was not up when the app started.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use omacharts_engine::providers::ibkr::{self as feed, setup};
use omacharts_engine::specs::{self, root_of};
use omacharts_engine::{contracts, InstrumentKind};

use ::ibkr::symbols::{Instrument as Named, Month};
use ::ibkr::{Kind, Listed};

use crate::trading::brackets::{segments, Exits};
use crate::trading::*;

/// How a share is priced: IB sends its orders wherever is best.
const SMART: &str = "SMART";
const CENT: f64 = 0.01;

pub struct Ibkr;

fn endpoint_of(login: &Login) -> ::ibkr::Endpoint {
    setup::endpoint_of(|key| login.value(key))
}

impl TradingService for Ibkr {
    fn id(&self) -> &'static str {
        feed::LISTED.id
    }

    fn label(&self) -> &'static str {
        feed::LISTED.label
    }

    fn has_feed(&self) -> bool {
        true
    }

    fn signs_in_to(&self, login: &Login) -> Option<String> {
        Some(endpoint_of(login).place())
    }

    /// No password: the gateway has it.
    fn keep_password(&self, _: &dyn Secrets, _: &Login, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn forget_password(&self, _: &dyn Secrets, _: &Login, _: bool) -> Result<(), String> {
        Ok(())
    }

    fn sign_in(&self, login: &Login, changed: Box<dyn Fn(Change) + Send + Sync>) -> Result<Arc<dyn Session>, String> {
        let endpoint = endpoint_of(login);
        let changed: Arc<dyn Fn(Change) + Send + Sync> = Arc::from(changed);
        let told = || {
            let changed = changed.clone();
            move |pulse| match pulse {
                ::ibkr::Pulse::Back => changed(Change::Back),
                ::ibkr::Pulse::Moved | ::ibkr::Pulse::Lost(_) => changed(Change::Moved),
            }
        };
        let trading = match ::ibkr::Trading::sign_in(&endpoint, told()) {
            Err(why @ ::ibkr::Error::Unreachable(_)) => ::ibkr::Trading::awaiting(&endpoint, why, told()),
            other => other,
        }
        .map_err(|error| error.to_string())?;
        Ok(Arc::new(IbkrSession { login: login.id.clone(), trading: Arc::new(trading) }))
    }

    /// Nothing is typed to sign in, so a saved login always can.
    fn signs_in_saved(&self, _: &Login) -> bool {
        true
    }
}

/// A drop or a timeout is no answer, not a no.
fn failed(error: ::ibkr::Error) -> Failure {
    match error {
        ::ibkr::Error::Timeout | ::ibkr::Error::Closed | ::ibkr::Error::Partly(_) => Failure::Unanswered(error.to_string()),
        error => Failure::Refused(error.to_string()),
    }
}

/// A contract as the app names it, and where it trades.
fn named(contract: &Listed) -> (String, String) {
    let month = contract.month.and_then(|month| contracts::Month::new(month.year, month.month));
    match (contract.kind, month) {
        (Kind::Future, Some(month)) => (contracts::symbol(&contract.symbol, month), contract.exchange.clone()),
        (Kind::Stock, _) => (contract.symbol.clone(), SMART.to_string()),
        _ => (contract.local.clone(), contract.exchange.clone()),
    }
}

/// `contract` as IB is asked for it.
fn asked(contract: &str, exchange: &str) -> Option<Named> {
    if exchange == SMART {
        return Some(Named::Stock { symbol: contract.to_string(), primary: None, currency: "USD".into() });
    }
    let (root, month) = contracts::parse(contract, contracts::today())?;
    let first = month.first_day();
    let month = Month::parse(&first.format("%Y%m").to_string())?;
    Some(Named::Future { root, exchange: exchange.to_string(), month: Some(month) })
}

fn side_of(side: ::ibkr::Side) -> Side {
    match side {
        ::ibkr::Side::Buy => Side::Buy,
        ::ibkr::Side::Sell => Side::Sell,
    }
}

/// `20261224 05:22:54 US/Central` in unix seconds; with no zone, this
/// machine's, which is the gateway's.
fn at_of(time: &str) -> Option<i64> {
    let mut parts = time.split_whitespace();
    let clock = format!("{} {}", parts.next()?, parts.next()?);
    let naive = chrono::NaiveDateTime::parse_from_str(&clock, "%Y%m%d %H:%M:%S").ok()?;
    match parts.next().and_then(|zone| zone.parse::<chrono_tz::Tz>().ok()) {
        Some(zone) => naive.and_local_timezone(zone).earliest().map(|at| at.timestamp()),
        None => naive.and_local_timezone(chrono::Local).earliest().map(|at| at.timestamp()),
    }
}

fn whole(qty: f64) -> u32 {
    qty.abs() as u32
}

struct IbkrSession {
    login: String,
    trading: Arc<::ibkr::Trading>,
}

impl IbkrSession {
    /// The contract an order names, as IB numbers it: what is held or
    /// working already says, else IB is asked, once.
    fn listed(&self, contract: &str, exchange: &str) -> Result<Listed, Failure> {
        let named = asked(contract, exchange).ok_or_else(|| Failure::Refused(format!("{contract} is not traded here")))?;
        let found = self.trading.listed(&named).map_err(failed)?;
        found.into_iter().next().ok_or_else(|| Failure::Refused(format!("Interactive Brokers knows no {contract}")))
    }

    fn new_order(&self, order: &OrderRequest) -> Result<::ibkr::NewOrder, Failure> {
        Ok(::ibkr::NewOrder {
            account: order.account.clone(),
            contract: self.listed(&order.contract, &order.exchange)?,
            side: match order.side {
                Side::Buy => ::ibkr::Side::Buy,
                Side::Sell => ::ibkr::Side::Sell,
            },
            qty: order.qty.into(),
            kind: match order.kind {
                OrderKind::Market => ::ibkr::OrderKind::Market,
                OrderKind::Limit => ::ibkr::OrderKind::Limit,
                OrderKind::Stop => ::ibkr::OrderKind::Stop,
            },
            price: order.price,
            time_in_force: ::ibkr::TimeInForce::Day,
            tag: order.tag.clone(),
        })
    }
}

/// The orders that close `entry`, filled at `fill`, each target with the
/// stop for the same contracts.
fn exits_of(entry: &::ibkr::NewOrder, exits: &Exits, fill: f64) -> Result<Vec<Vec<::ibkr::NewOrder>>, Failure> {
    let tick = entry.contract.tick.ok_or_else(|| Failure::Refused("the contract's tick is not known".into()))?;
    let (side, toward) = match entry.side {
        ::ibkr::Side::Buy => (::ibkr::Side::Sell, 1.0),
        ::ibkr::Side::Sell => (::ibkr::Side::Buy, -1.0),
    };
    let exit = |qty: u32, kind, ticks: f64| ::ibkr::NewOrder {
        side,
        qty: qty.into(),
        kind,
        price: Some(on_contract_tick(fill + ticks * tick, Some(tick))),
        tag: new_tag(),
        ..entry.clone()
    };
    let pair = |segment: &crate::trading::brackets::Segment| {
        let target = segment.target.map(|ticks| exit(segment.qty, ::ibkr::OrderKind::Limit, toward * f64::from(ticks)));
        let stop = segment.stop.map(|ticks| exit(segment.qty, ::ibkr::OrderKind::Stop, -toward * f64::from(ticks)));
        target.into_iter().chain(stop).collect()
    };
    Ok(segments(exits).iter().map(pair).collect())
}

impl Session for IbkrSession {
    fn accounts(&self) -> Vec<Account> {
        let book = self.trading.book();
        book.accounts
            .iter()
            .map(|id| {
                let money = book.balances.iter().find(|money| money.account == *id);
                Account {
                    login: self.login.clone(),
                    name: is_paper(id).then(|| format!("{id} (paper)")),
                    currency: money.map(|money| money.currency.clone()).filter(|currency| !currency.is_empty()),
                    balance: money.and_then(|money| money.net),
                    id: id.clone(),
                }
            })
            .collect()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            kinds: vec![OrderKind::Market, OrderKind::Limit, OrderKind::Stop],
            flatten: true,
            flatten_cancels: true,
            cancel_all: true,
            modify: true,
            link: Linking::AtSubmission,
            // Today's alone, which the book has.
            history: false,
            snapshot: true,
            brackets: true,
            bracket_holder: Holder::TradingService,
        }
    }

    fn is_simulated(&self) -> bool {
        let accounts = self.trading.accounts();
        !accounts.is_empty() && accounts.iter().all(|id| is_paper(id))
    }

    /// A root as the month that is front, as every feed charts it.
    fn contract_for(&self, instrument: &omacharts_engine::Instrument) -> Result<Contract, Refusal> {
        match instrument.kind {
            InstrumentKind::FutureRoot => {
                let root = root_of(&instrument.symbol);
                let exchange = omacharts_engine::exchanges::registry().contract_exchange(root).ok_or(Refusal::NotTradable)?;
                let symbol = match root == instrument.symbol {
                    true => contracts::front(root, contracts::today()).ok_or(Refusal::NotKnownYet)?.symbol,
                    false => {
                        let (root, month) = contracts::parse(&instrument.symbol, contracts::today()).ok_or(Refusal::NotTradable)?;
                        contracts::symbol(&root, month)
                    }
                };
                Ok(Contract { tick: specs::tick(root), exchange: exchange.to_string(), symbol })
            }
            InstrumentKind::Equity | InstrumentKind::Etf if instrument.suffix.is_none() && instrument.formula.is_none() => {
                Ok(Contract { symbol: instrument.symbol.clone(), exchange: SMART.into(), tick: Some(CENT) })
            }
            _ => Err(Refusal::NotTradable),
        }
    }

    fn book(&self) -> Book {
        let book = self.trading.book();
        let tick = |contract: &Listed| contract.tick.or_else(|| specs::tick(&contract.symbol));
        let mut fills: HashMap<&str, Vec<Fill>> = HashMap::new();
        for fill in &book.fills {
            fills.entry(&fill.order).or_default().push(Fill {
                basket: fill.order.clone(),
                at: at_of(&fill.time).unwrap_or_default(),
                qty: whole(fill.qty),
                price: fill.price,
            });
        }
        let mut orders: Vec<Order> = book
            .orders
            .iter()
            .map(|order| {
                let (contract, exchange) = named(&order.contract);
                let (stage, said) = match &order.stage {
                    ::ibkr::Stage::Pending => (Stage::Pending, None),
                    ::ibkr::Stage::Working if order.filled > 0.0 => (Stage::PartiallyFilled, None),
                    ::ibkr::Stage::Working => (Stage::Working, None),
                    ::ibkr::Stage::Filled => (Stage::Filled, None),
                    ::ibkr::Stage::Cancelled => (Stage::Cancelled, None),
                    ::ibkr::Stage::Rejected(why) => (Stage::Rejected, Some(why.clone())),
                };
                Order {
                    account: order.account.clone(),
                    fills: fills.remove(order.id.as_str()).unwrap_or_default(),
                    basket_id: order.id.clone(),
                    contract,
                    exchange,
                    side: side_of(order.side),
                    qty: whole(order.qty),
                    filled: whole(order.filled),
                    kind: match &order.kind {
                        ::ibkr::OrderKind::Market => OrderKind::Market,
                        ::ibkr::OrderKind::Limit => OrderKind::Limit,
                        ::ibkr::OrderKind::Stop => OrderKind::Stop,
                        // At its trigger, where it has one, as a stop is.
                        ::ibkr::OrderKind::Other(_) => OrderKind::Stop,
                    },
                    price: order.price,
                    status: Status { stage, said, bound: None },
                    fill_price: order.avg_fill_price,
                    at: order.at,
                    tag: Some(order.tag.clone()).filter(|tag| !tag.is_empty()),
                    tick: tick(&order.contract),
                }
            })
            .collect();
        // Filled before this session began: IB tells the fills of the day,
        // and no longer the orders.
        let mut before: HashMap<&str, Order> = HashMap::new();
        for fill in book.fills.iter().filter(|fill| fills.contains_key(fill.order.as_str())) {
            let (contract, exchange) = named(&fill.contract);
            let at = at_of(&fill.time).unwrap_or_default();
            let order = before.entry(&fill.order).or_insert_with(|| Order {
                account: fill.account.clone(),
                basket_id: fill.order.clone(),
                contract,
                exchange,
                side: side_of(fill.side),
                qty: 0,
                filled: 0,
                kind: OrderKind::Market,
                price: None,
                status: Stage::Filled.into(),
                fill_price: Some(0.0),
                fills: Vec::new(),
                at,
                tag: None,
                tick: tick(&fill.contract),
            });
            let (had, more) = (f64::from(order.qty), f64::from(whole(fill.qty)));
            order.fill_price = order.fill_price.map(|price| (price * had + fill.price * more) / (had + more).max(1.0));
            order.qty += whole(fill.qty);
            order.filled = order.qty;
            order.at = order.at.max(at);
        }
        for (id, mut order) in before {
            order.fills = fills.remove(id).unwrap_or_default();
            orders.push(order);
        }
        // Those of the same second by their ids: `before` hands them over in
        // another order each time, and a book read twice has to read the same.
        orders.sort_by(|a, b| (b.at, &b.basket_id).cmp(&(a.at, &a.basket_id)));
        Book {
            capabilities: HashMap::new(),
            refreshed: book.synced,
            accounts: book
                .balances
                .iter()
                .map(|money| Money {
                    key: money.account.clone(),
                    balance: money.net,
                    unrealized: money.open_pnl,
                    day_pnl: money.day_pnl,
                    limits: None,
                })
                .collect(),
            positions: book
                .positions
                .iter()
                .filter(|held| whole(held.qty) > 0)
                .map(|held| {
                    let (contract, exchange) = named(&held.contract);
                    Position {
                        account: held.account.clone(),
                        contract,
                        exchange,
                        net: held.qty as i32,
                        avg: held.avg_price,
                        open_pnl: held.open_pnl,
                        tick: tick(&held.contract),
                        point: Some(held.contract.point),
                    }
                })
                .collect(),
            orders,
        }
    }

    fn refresh(&self) -> Result<(), String> {
        self.trading.refresh().map_err(|error| error.to_string())
    }

    fn history(&self, _: &str, _: i64, _: i64) -> Result<Vec<Order>, Failure> {
        Err(Failure::Refused("Interactive Brokers tells programs the day's orders alone".into()))
    }

    fn place(&self, order: &OrderRequest) -> Result<String, Failure> {
        self.trading.place(&self.new_order(order)?).map_err(failed)
    }

    fn place_pair(&self, orders: &[OrderRequest; 2]) -> Result<[String; 2], Failure> {
        let ids = self.trading.place_group(&[self.new_order(&orders[0])?, self.new_order(&orders[1])?]).map_err(failed)?;
        ids.try_into().map_err(|_| Failure::Unanswered("the pair was not told back whole".into()))
    }

    /// With a price of its own, the entry and its exits go to IB together,
    /// which holds the exits until it fills. At the market there is no
    /// price to count them from until it has, so they go in as it fills.
    fn place_bracket(&self, order: &OrderRequest, exits: &Exits) -> Result<String, Failure> {
        let entry = self.new_order(order)?;
        if let Some(price) = entry.price {
            let pairs = exits_of(&entry, exits, price)?;
            return self.trading.place_bracket(&entry, &pairs).map(|mut ids| ids.swap_remove(0)).map_err(failed);
        }
        // Whatever could refuse them is found out before the entry goes.
        exits_of(&entry, exits, 0.0)?;
        let id = self.trading.place(&entry).map_err(failed)?;
        let (trading, exits, watched) = (self.trading.clone(), exits.clone(), id.clone());
        let what = order.contract.clone();
        let spawned = std::thread::Builder::new().name("omacharts ibkr exits".into()).spawn(move || {
            let Some(fill) = trading.filled(&watched) else { return };
            for pair in exits_of(&entry, &exits, fill).unwrap_or_default() {
                if let Err(why) = trading.place_group(&pair) {
                    crate::log_words::say(crate::log_words::exits_not_placed(feed::LISTED.label, &what, &why.to_string()));
                }
            }
        });
        spawned.map_err(|error| Failure::Unanswered(format!("the entry is placed and its exits are not: {error}")))?;
        Ok(id)
    }

    fn cancel(&self, _account: &str, basket: &str) -> Result<(), Failure> {
        self.trading.cancel(basket).map_err(failed)
    }

    fn modify(&self, _account: &str, basket: &str, price: f64) -> Result<(), Failure> {
        self.trading.modify(basket, price).map_err(failed)
    }

    /// Never asked: [`Plan`] links them as they are placed.
    fn link(&self, _account: &str, _baskets: &[String]) -> Result<(), Failure> {
        Err(Failure::Refused("Interactive Brokers links orders only as they are placed together".into()))
    }

    fn cancel_all(&self, account: &str) -> Result<(), Failure> {
        match self.trading.cancel_all(account, None, Duration::from_secs(5)).map_err(failed)? {
            0 => Ok(()),
            left => Err(Failure::Refused(format!("{left} still working, placed by another program or not answered yet"))),
        }
    }

    fn flatten(&self, account: &str, contract: &str, _exchange: &str) -> Result<usize, Failure> {
        let held = self.trading.book().positions.into_iter().find(|held| held.account == account && named(&held.contract).0 == contract);
        match held {
            Some(held) => self.trading.flatten(account, held.contract.id, &new_tag()).map_err(failed),
            None => {
                crate::log_words::say(crate::log_words::already_flat(feed::LISTED.label, account, contract));
                Ok(0)
            }
        }
    }

    fn trouble(&self) -> Option<String> {
        self.trading.trouble().map(|error| error.to_string())
    }

    fn sign_out(&self) {
        self.trading.sign_out();
    }
}

/// IB's paper accounts, and its demo ones, are numbered from a D.
fn is_paper(account: &str) -> bool {
    account.starts_with('D')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trading::brackets::ExitLeg;
    use crate::trading::fake::tests::instrument;
    use ::ibkr::fake::{paper, Gateway, ACCOUNT};

    const ES: i64 = 7;

    fn login(port: u16) -> Login {
        Login {
            id: "ibkr-1".into(),
            name: "Interactive Brokers".into(),
            service: "ibkr".into(),
            user: String::new(),
            values: vec![(setup::PORT.into(), port.to_string())],
            signed_out: false,
        }
    }

    /// ES of the month that is front now, as IB lists it, and its spelling.
    fn es() -> (::ibkr::wire::Body, String) {
        let front = contracts::front("ES", contracts::today()).expect("a front month");
        let (_, month) = contracts::parse(&front.symbol, contracts::today()).expect("a month");
        let expires = month.first_day().format("%Y%m18").to_string();
        (paper::future(ES, "ES", "CME", &expires, &front.symbol, 50.0), front.symbol)
    }

    /// Long 2 ES at 7,400, and trading AAPL as well.
    fn gateway() -> (Gateway, String) {
        let (es, symbol) = es();
        let standing = vec![paper::position(&es, "2", 370_000.0), paper::execution(&es, 70, "BOT", "2")];
        (paper::gateway(vec![(es, "0.25", 1), (paper::stock(8, "AAPL"), "0.01", 1)], standing), symbol)
    }

    fn signed_in(gateway: &Gateway) -> Arc<dyn Session> {
        Ibkr.sign_in(&login(gateway.endpoint().port), Box::new(|_| {})).expect("signed in")
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        for _ in 0..600 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("never: {what}");
    }

    fn order(contract: &str, exchange: &str, side: Side, kind: OrderKind, price: Option<f64>) -> OrderRequest {
        OrderRequest { account: ACCOUNT.into(), contract: contract.into(), exchange: exchange.into(), side, qty: 2, kind, price, tag: new_tag() }
    }

    /// Orders filled in the same second before the session began keep their
    /// places: the panel takes a book in another order for one that moved.
    #[test]
    fn a_book_read_again_lists_its_orders_in_the_same_order() {
        let (es, _) = es();
        let standing = (70..82).map(|number| paper::execution(&es, number, "BOT", "1")).collect();
        let gateway = paper::gateway(vec![(es, "0.25", 1)], standing);
        let session = signed_in(&gateway);
        until("the fills", || session.book().orders.len() == 12);
        let orders = session.book().orders;
        for _ in 0..20 {
            assert_eq!(session.book().orders, orders);
        }
    }

    #[test]
    fn a_sessions_book_is_ibs_in_the_apps_words() {
        let (gateway, es) = gateway();
        let session = signed_in(&gateway);
        until("the tick", || session.book().position(ACCOUNT, &es).is_some_and(|held| held.open_pnl.is_some()));
        let accounts = session.accounts();
        assert_eq!((accounts[0].id.as_str(), accounts[0].balance), (ACCOUNT, Some(1_000_000.5)));
        assert_eq!(accounts[0].currency.as_deref(), Some("USD"));
        assert!(session.is_simulated());
        let book = session.book();
        let held = book.position(ACCOUNT, &es).expect("in the exchange's spelling");
        assert_eq!((held.net, held.avg, held.tick, held.point), (2, Some(7_400.0), Some(0.25), Some(50.0)));
        assert_eq!((held.exchange.as_str(), held.open_pnl), ("CME", Some(12.5)));
        let filled = &book.orders[0];
        assert_eq!((filled.contract.as_str(), filled.qty, filled.status.stage), (es.as_str(), 2, Stage::Filled), "filled before it signed in");
        assert_eq!((filled.fill_price, filled.at), (Some(447.0), 1_798_111_374));
        session.sign_out();
    }

    /// What an account trades is what any feed charts: a root is the month
    /// every feed calls front, and a US share is its ticker.
    #[test]
    fn it_trades_futures_and_us_shares_by_the_names_every_feed_uses() {
        let (gateway, es) = gateway();
        let session = signed_in(&gateway);
        let trades = |symbol, kind| session.contract_for(&instrument(symbol, kind)).map(|contract| (contract.symbol, contract.exchange, contract.tick));
        assert_eq!(trades("ES", InstrumentKind::FutureRoot), Ok((es.clone(), "CME".into(), Some(0.25))));
        assert_eq!(trades(&es, InstrumentKind::FutureRoot), Ok((es.clone(), "CME".into(), Some(0.25))));
        assert_eq!(trades("BRK.B", InstrumentKind::Equity), Ok(("BRK.B".into(), "SMART".into(), Some(0.01))));
        assert_eq!(trades("SPX", InstrumentKind::Index), Err(Refusal::NotTradable));
        for contract in [(es.as_str(), "CME"), ("AAPL", "SMART")] {
            let id = session.place(&order(contract.0, contract.1, Side::Buy, OrderKind::Limit, Some(7_000.0))).expect("placed");
            let book = session.book();
            let placed = book.order(&id).expect("in the book");
            assert_eq!((placed.contract.as_str(), placed.exchange.as_str(), placed.price), (contract.0, contract.1, Some(7_000.0)));
        }
        let refused = session.place(&order(&es, "CME", Side::Buy, OrderKind::Limit, Some(1.0))).unwrap_err();
        assert!(matches!(&refused, Failure::Refused(why) if why.contains("too far")), "{refused:?}");
        session.sign_out();
    }

    /// At a limit the exits are IB's from the start; at the market they are
    /// counted from the fill.
    #[test]
    fn a_brackets_exits_are_counted_from_its_entry() {
        let (gateway, es) = gateway();
        let session = signed_in(&gateway);
        let exits = Exits { targets: vec![ExitLeg { qty: 2, ticks: 8 }], stops: vec![ExitLeg { qty: 1, ticks: 4 }, ExitLeg { qty: 1, ticks: 12 }] };
        let exits_at = |entry: f64| {
            let mut wanted = vec![(OrderKind::Limit, entry + 2.0, 1), (OrderKind::Limit, entry + 2.0, 1), (OrderKind::Stop, entry - 1.0, 1), (OrderKind::Stop, entry - 3.0, 1)];
            wanted.sort_by(|a, b| a.1.total_cmp(&b.1));
            wanted
        };
        let working = || {
            let mut found: Vec<_> = session.book().working(ACCOUNT, &es).filter(|order| order.side == Side::Sell).map(|order| (order.kind, order.price.unwrap(), order.qty)).collect();
            found.sort_by(|a, b| a.1.total_cmp(&b.1));
            found
        };
        session.place_bracket(&order(&es, "CME", Side::Buy, OrderKind::Limit, Some(7_000.0)), &exits).expect("placed");
        until("the limit's exits", || working() == exits_at(7_000.0));
        session.cancel_all(ACCOUNT).expect("cancelled");
        assert!(working().is_empty());
        session.place_bracket(&order(&es, "CME", Side::Buy, OrderKind::Market, None), &exits).expect("placed");
        until("the market's exits", || working() == exits_at(447.0));
        session.sign_out();
    }

    /// A target and a stop go as one group, and a flatten closes what is
    /// held once they are cancelled.
    #[test]
    fn a_pair_is_linked_by_ib_and_a_flatten_leaves_nothing() {
        let (gateway, es) = gateway();
        let session = signed_in(&gateway);
        let pair = [
            order(&es, "CME", Side::Sell, OrderKind::Limit, Some(7_500.0)),
            order(&es, "CME", Side::Sell, OrderKind::Stop, Some(7_300.0)),
        ];
        let plan = Plan::Pair(pair);
        assert_eq!(plan.run(session.as_ref(), ACCOUNT).link.expect("linked").expect("linked").holder, Holder::TradingService);
        assert_eq!(session.book().working(ACCOUNT, &es).count(), 2);
        assert_eq!(session.flatten(ACCOUNT, &es, "CME"), Ok(0));
        until("flat", || session.book().position(ACCOUNT, &es).is_none());
        assert_eq!(session.book().working(ACCOUNT, &es).count(), 0);
        assert_eq!(session.flatten(ACCOUNT, &es, "CME"), Ok(0), "already flat");
        session.sign_out();
    }

    /// With no gateway the login is signed in all the same, says what is
    /// wrong, and refuses orders; it does not need signing in again.
    #[test]
    fn a_gateway_that_is_down_is_waited_for() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let session = Ibkr.sign_in(&login(port), Box::new(|_| {})).expect("waiting");
        assert!(session.trouble().is_some());
        assert!(!session.book().refreshed);
        assert!(session.place(&order("ESH7", "CME", Side::Buy, OrderKind::Market, None)).is_err());
        session.sign_out();
    }
}
