//! The trading panel, under the charts: the accounts, the positions held
//! and the orders of the day, with "Cancel all · Demo" for the default
//! account.
//!
//! Only ever built once a trading service login exists, and only the first time it
//! is shown: a window with no login has no panel, no divider for it and no
//! button to open it. While it is open, drawn again from the window's
//! [`View`] whenever a session pushes something, never on a timer.
//!
//! Between the tabs and the buttons, each trading service's artwork, as its
//! terms ask: Rithmic's logos while a Rithmic login is listed.
//!
//! The Orders tab shows the open orders, or all of the day's: a pair of
//! toggles beside Cancel all, there only while that tab is in front,
//! which hide and show rows already drawn rather than drawing them again.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;

use crate::store::Store;
use crate::trading::{self, Order, OrderKind, Side, Stage, Status, View};

/// Where the Orders tab was left: `open` or `all`.
pub const ORDERS_FILTER: &str = "orders_filter";

/// Which of the day's orders the Orders tab shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrdersFilter {
    /// Still to fill or be cancelled: pending at the trading service, working,
    /// part filled. The same orders Cancel all would cancel.
    Open,
    /// Every order of the day, whatever became of it.
    All,
}

impl OrdersFilter {
    pub fn shows(self, status: &Status) -> bool {
        match self {
            OrdersFilter::Open => status.working(),
            OrdersFilter::All => true,
        }
    }

    fn key(self) -> &'static str {
        match self {
            OrdersFilter::Open => "open",
            OrdersFilter::All => "all",
        }
    }

    /// As last left, which is Open until somebody chooses All.
    fn load(store: &Store) -> OrdersFilter {
        match store.setting(ORDERS_FILTER).as_deref() {
            Some("all") => OrdersFilter::All,
            _ => OrdersFilter::Open,
        }
    }

    fn empty_words(self) -> &'static str {
        match self {
            OrdersFilter::Open => "No open orders",
            OrdersFilter::All => "No orders",
        }
    }
}

/// A call about an account and an order: the account's key, the basket.
pub type OnOrder = Box<dyn Fn(&str, &str)>;
/// A call about an account's position: its key, the contract, the exchange.
pub type OnPosition = Box<dyn Fn(&str, &str, &str)>;

/// What the panel asks of the window: the orders and positions belong to
/// sessions only the window can reach.
pub struct Hands {
    /// Cancel the order `basket` on the account with this key.
    pub cancel: OnOrder,
    /// Flatten the account's position in a contract, on an exchange.
    pub flatten: OnPosition,
    /// Cancel every working order on the account with this key.
    pub cancel_all: Box<dyn Fn(&str)>,
    /// Ask every signed-in login for its accounts again, and what they
    /// hold.
    pub sync: Box<dyn Fn()>,
}

const SYNC_ICON: &str = "view-refresh-symbolic";
const SYNC_TOOLTIP: &str = "Sync accounts";

pub struct TradingPanel {
    pub root: gtk::Box,
    /// The three tabs, by name: "accounts", "positions", "orders".
    stack: gtk::Stack,
    accounts: gtk::Box,
    positions: gtk::Box,
    orders: gtk::Box,
    cancel_all: gtk::Button,
    /// The panel's top right: ask every login for its accounts again. A
    /// spinner in place of its icon while any is being asked.
    sync: gtk::Button,
    /// Where the trading services' artwork goes, between the tabs and the
    /// buttons: Rithmic's terms ask for its logos wherever its data shows.
    credits: gtk::Box,
    /// The services whose artwork is in `credits`, as last drawn.
    credited: RefCell<Vec<String>>,
    /// The default account's key, as last drawn.
    default: Rc<RefCell<Option<String>>>,
    hands: Rc<Hands>,
    store: Rc<Store>,
    filter: Cell<OrdersFilter>,
    /// The Open and All toggles, with the box they stand in.
    filter_toggles: (gtk::Box, gtk::ToggleButton, gtk::ToggleButton),
    /// The orders drawn, each row's cells with whether the order is open,
    /// and the table they are in: a `redraw` builds the rows that moved, a
    /// change of filter only shows and hides them.
    order_rows: RefCell<Vec<(bool, Vec<gtk::Widget>)>>,
    orders_drawn: RefCell<Option<OrdersTable>>,
    /// The orders as last drawn, with their accounts' names, so a push
    /// that moved none of them draws nothing again. None before the first.
    drawn: RefCell<Option<(Vec<Order>, Vec<String>)>>,
}

/// The Orders tab with orders to list.
#[derive(Clone)]
struct OrdersTable {
    table: gtk::ScrolledWindow,
    /// Inside `table`: the headings, then a row for each order.
    grid: gtk::Grid,
    /// What is drawn for a filter that leaves none.
    empty: gtk::Label,
}

/// How many places a price is written to: its tick's, when the trading service said
/// it, else two.
pub fn decimals_of(tick: Option<f64>) -> usize {
    tick.map(|tick| omacharts_engine::on_tick(0.0, tick).1).unwrap_or(2)
}

fn price_text(price: Option<f64>, tick: Option<f64>) -> String {
    match price {
        Some(price) => omacharts_engine::grouped_decimals(price, decimals_of(tick)),
        None => "—".into(),
    }
}

fn time_text(at: i64) -> String {
    gtk::glib::DateTime::from_unix_local(at)
        .and_then(|time| time.format("%H:%M:%S"))
        .map(|text| text.to_string())
        .unwrap_or_default()
}

fn cell(text: &str, numeric: bool) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(if numeric { 1.0 } else { 0.0 });
    if numeric {
        label.add_css_class("numeric");
    }
    label
}

/// A side or a position's size, in the theme's colour for it: the one the
/// chart's marks and the header's Buy and Sell wear, so the panel agrees
/// with them. Numeric for a size, which is read down a column.
fn side_cell(text: &str, class: &str) -> gtk::Label {
    let label = cell(text, text.starts_with(['+', '-']));
    label.add_css_class(class);
    label
}

/// A signed P&L, in the theme's profit or loss colour.
fn pnl_cell(value: Option<f64>, currency: Option<&str>) -> gtk::Label {
    let Some(value) = value else { return cell("—", true) };
    let label = cell(&trading::pnl_text(value, currency), true);
    match value {
        value if value > 0.0 => label.add_css_class("pnl-gain"),
        value if value < 0.0 => label.add_css_class("pnl-loss"),
        _ => {}
    }
    label
}

fn heading(text: &str, numeric: bool) -> gtk::Label {
    let label = cell(text, numeric);
    label.add_css_class("trading-heading");
    label
}

fn clear(into: &gtk::Box) {
    while let Some(child) = into.first_child() {
        into.remove(&child);
    }
}

/// What a tab says with nothing to list.
fn empty_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("dim-label");
    label.set_vexpand(true);
    label
}

/// A table of `headings` with `rows` under them, scrolling, and the grid in it.
fn grid_of(headings: &[(&str, bool)], rows: &[Vec<gtk::Widget>]) -> (gtk::ScrolledWindow, gtk::Grid) {
    let grid = gtk::Grid::new();
    grid.set_column_spacing(18);
    grid.set_row_spacing(4);
    grid.add_css_class("trading-table");
    for (column, (text, numeric)) in headings.iter().enumerate() {
        grid.attach(&heading(text, *numeric), column as i32, 0, 1, 1);
    }
    for (row, cells) in rows.iter().enumerate() {
        attach_row(&grid, row, cells);
    }
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_child(Some(&grid));
    scrolled.set_vexpand(true);
    scrolled.set_propagate_natural_height(false);
    (scrolled, grid)
}

/// `cells` as the row numbered `row` under the headings.
fn attach_row(grid: &gtk::Grid, row: usize, cells: &[gtk::Widget]) {
    for (column, widget) in cells.iter().enumerate() {
        grid.attach(widget, column as i32, row as i32 + 1, 1, 1);
    }
}

/// For each order of `now`, the row of `was` that already says it, if one
/// does: the same order with nothing moved, and below the one kept before
/// it, so the rows kept are in place once the others are out.
fn kept_rows(was: (&[Order], &[String]), now: (&[Order], &[String])) -> Vec<Option<usize>> {
    let rows: HashMap<(&str, &str), usize> =
        was.0.iter().enumerate().map(|(row, order)| ((order.account.as_str(), order.basket_id.as_str()), row)).collect();
    let mut next = 0;
    now.0
        .iter()
        .zip(now.1)
        .map(|(order, name)| {
            let row = *rows.get(&(order.account.as_str(), order.basket_id.as_str()))?;
            let same = row >= next && was.0.get(row) == Some(order) && was.1.get(row) == Some(name);
            same.then(|| {
                next = row + 1;
                row
            })
        })
        .collect()
}

/// A table of `headings` with `rows` under them, or `empty` with none.
fn table(into: &gtk::Box, headings: &[(&str, bool)], rows: Vec<Vec<gtk::Widget>>, empty: &str) {
    clear(into);
    match rows.is_empty() {
        true => into.append(&empty_label(empty)),
        false => into.append(&grid_of(headings, &rows).0),
    }
}

const ORDER_HEADINGS: &[(&str, bool)] = &[
    ("Time", true),
    ("Account", false),
    ("Contract", false),
    ("Side", false),
    ("Qty", true),
    ("Type", false),
    ("Price", true),
    ("Status", false),
    ("Filled at", true),
    ("", false),
];

impl TradingPanel {
    pub fn new(hands: Hands, store: Rc<Store>) -> Rc<TradingPanel> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("trading-panel");
        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        let page = |name: &str, title: &str| {
            let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
            page.add_css_class("trading-page");
            stack.add_titled(&page, Some(name), title);
            page
        };
        let accounts = page("accounts", "Accounts");
        let positions = page("positions", "Positions");
        let orders = page("orders", "Orders");

        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(&stack));

        // Open or All, set like the tabs: the same flat toggles, one of
        // them down. Only with the Orders tab in front, since it is that
        // tab's.
        let filter = OrdersFilter::load(&store);
        let toggles = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let open = gtk::ToggleButton::with_label("Open");
        let all = gtk::ToggleButton::with_label("All");
        all.set_group(Some(&open));
        for toggle in [&open, &all] {
            toggle.add_css_class("flat");
            toggles.append(toggle);
        }
        match filter {
            OrdersFilter::Open => open.set_active(true),
            OrdersFilter::All => all.set_active(true),
        }
        let on_orders = |stack: &gtk::Stack| stack.visible_child_name().as_deref() == Some("orders");
        toggles.set_visible(on_orders(&stack));
        let shown = toggles.clone();
        stack.connect_visible_child_name_notify(move |stack| shown.set_visible(on_orders(stack)));

        let cancel_all = gtk::Button::with_label("Cancel all");
        cancel_all.add_css_class("flat");
        let sync = gtk::Button::from_icon_name(SYNC_ICON);
        sync.add_css_class("flat");
        sync.add_css_class("trading-sync");
        sync.set_valign(gtk::Align::Center);
        sync.set_tooltip_text(Some(SYNC_TOOLTIP));
        let trailing = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        trailing.set_halign(gtk::Align::End);
        trailing.set_hexpand(true);
        trailing.append(&toggles);
        trailing.append(&cancel_all);
        trailing.append(&sync);
        let credits = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        credits.add_css_class("trading-credits");
        credits.set_valign(gtk::Align::Center);
        credits.set_margin_start(12);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bar.add_css_class("trading-tabs");
        bar.append(&switcher);
        bar.append(&credits);
        bar.append(&trailing);
        root.append(&bar);
        root.append(&stack);

        let hands = Rc::new(hands);
        let default: Rc<RefCell<Option<String>>> = Rc::default();
        let (pressed, on) = (hands.clone(), default.clone());
        cancel_all.connect_clicked(move |_| {
            if let Some(key) = on.borrow().clone() {
                (pressed.cancel_all)(&key);
            }
        });
        let pressed = hands.clone();
        sync.connect_clicked(move |_| (pressed.sync)());
        let panel = Rc::new(TradingPanel {
            root,
            stack,
            accounts,
            positions,
            orders,
            cancel_all,
            sync,
            credits,
            credited: RefCell::default(),
            default,
            hands,
            store,
            filter: Cell::new(filter),
            filter_toggles: (toggles, open.clone(), all.clone()),
            order_rows: RefCell::default(),
            orders_drawn: RefCell::default(),
            drawn: RefCell::default(),
        });
        for (toggle, chosen) in [(open, OrdersFilter::Open), (all, OrdersFilter::All)] {
            let this = Rc::downgrade(&panel);
            toggle.connect_toggled(move |toggle| {
                if toggle.is_active()
                    && let Some(this) = this.upgrade()
                {
                    this.choose(chosen);
                }
            });
        }
        panel
    }

    /// The tab in front: "accounts", "positions" or "orders".
    pub fn tab(&self) -> Option<String> {
        self.stack.visible_child_name().map(|name| name.to_string())
    }

    /// Bring the tab called `name` to the front.
    pub fn show_tab(&self, name: &str) {
        self.stack.set_visible_child_name(name);
    }

    /// Every word the Accounts and the Positions tabs show, for the tests.
    #[cfg(test)]
    pub fn accounts_and_positions(&self) -> Vec<String> {
        fn under(widget: &gtk::Widget, found: &mut Vec<String>) {
            let mut next = widget.first_child();
            while let Some(child) = next {
                if let Some(label) = child.downcast_ref::<gtk::Label>() {
                    found.push(label.label().to_string());
                }
                under(&child, found);
                next = child.next_sibling();
            }
        }
        let mut found = Vec::new();
        under(self.accounts.upcast_ref(), &mut found);
        under(self.positions.upcast_ref(), &mut found);
        found
    }

    /// The filter the Orders tab shows by.
    pub fn filter(&self) -> OrdersFilter {
        self.filter.get()
    }

    /// Show the Orders tab by `filter`, from now on and the next time.
    pub fn choose(&self, filter: OrdersFilter) {
        let (_, open, all) = &self.filter_toggles;
        let toggle = match filter {
            OrdersFilter::Open => open,
            OrdersFilter::All => all,
        };
        if !toggle.is_active() {
            // Comes back here through the toggle, and goes on from there.
            toggle.set_active(true);
            return;
        }
        if self.filter.replace(filter) == filter {
            return;
        }
        self.store.set_setting(ORDERS_FILTER, filter.key());
        self.apply_filter();
    }

    /// Show the rows the filter keeps and hide the rest, and with none
    /// kept, say so where the table was.
    fn apply_filter(&self) {
        let filter = self.filter.get();
        let mut shown = 0;
        for (open, cells) in self.order_rows.borrow().iter() {
            let visible = filter == OrdersFilter::All || *open;
            shown += visible as usize;
            for cell in cells {
                cell.set_visible(visible);
            }
        }
        if let Some(OrdersTable { table, empty, .. }) = self.orders_drawn.borrow().as_ref() {
            table.set_visible(shown > 0);
            empty.set_label(filter.empty_words());
            empty.set_visible(shown == 0);
        }
    }

    /// Show the sync at work while `syncing`, a spinner in place of its icon
    /// and not to be pressed again; and only pressable at all when there is
    /// a login signed in to ask, `live`.
    pub fn show_syncing(&self, syncing: bool, live: bool) {
        let spinning = self.sync.child().is_some_and(|child| child.is::<gtk::Spinner>());
        if syncing != spinning {
            match syncing {
                true => {
                    let spinner = gtk::Spinner::new();
                    spinner.set_size_request(16, 16);
                    spinner.start();
                    self.sync.set_child(Some(&spinner));
                }
                false => self.sync.set_icon_name(SYNC_ICON),
            }
        }
        self.sync.set_sensitive(live && !syncing);
        self.sync.set_tooltip_text(Some(match syncing {
            true => "Syncing accounts…",
            false => SYNC_TOOLTIP,
        }));
    }

    /// Whether the sync is at work, as drawn.
    pub fn syncing(&self) -> bool {
        self.sync.child().is_some_and(|child| child.is::<gtk::Spinner>())
    }

    /// Whether the sync can be pressed now.
    pub fn can_sync(&self) -> bool {
        self.sync.is_sensitive()
    }

    /// Press the sync, as a click does.
    pub fn press_sync(&self) {
        self.sync.emit_clicked();
    }

    /// Draw everything again from `view`.
    pub fn redraw(&self, view: &View) {
        self.redraw_credits(view);
        self.redraw_accounts(view);
        self.redraw_positions(view);
        self.redraw_orders(view);

        let default = view.default_account().map(trading::Account::key);
        let working = default
            .as_deref()
            .is_some_and(|key| view.book.orders.iter().any(|order| order.account == key && order.status.working()));
        self.cancel_all.set_sensitive(working);
        let can = default.as_deref().and_then(|key| view.book.capabilities_of(key)).is_none_or(|can| can.cancel_all);
        self.cancel_all.set_visible(can);
        let label = match view.default_account() {
            Some(account) => format!("Cancel all · {}", view.account_name(account)),
            None => "Cancel all".to_string(),
        };
        self.cancel_all.set_label(&label);
        // Read when it is pressed, so it cancels on the default in force.
        *self.default.borrow_mut() = default;
    }

    /// The artwork of each trading service the panel shows a login of,
    /// once each, put there again only when which they are changes.
    fn redraw_credits(&self, view: &View) {
        let mut services: Vec<String> = Vec::new();
        for login in &view.logins {
            if !services.contains(&login.service) {
                services.push(login.service.clone());
            }
        }
        if *self.credited.borrow() == services {
            return;
        }
        while let Some(child) = self.credits.first_child() {
            self.credits.remove(&child);
        }
        for credits in services.iter().filter_map(|service| super::sign_in_dialogs::trading_credits(service)) {
            self.credits.append(&credits);
        }
        *self.credited.borrow_mut() = services;
    }

    /// The services whose artwork the tab bar shows.
    #[cfg(test)]
    pub fn credited(&self) -> Vec<String> {
        self.credited.borrow().clone()
    }

    fn currency_of<'a>(view: &'a View, key: &str) -> Option<&'a str> {
        view.accounts.iter().find(|account| account.key() == key).and_then(|account| account.currency.as_deref())
    }

    fn redraw_accounts(&self, view: &View) {
        let rows = view
            .accounts
            .iter()
            .map(|account| {
                let money = view.book.money(&account.key());
                let currency = account.currency.as_deref();
                let balance = match money.and_then(|m| m.balance).or(account.balance) {
                    Some(value) => trading::money_text(value, currency),
                    None => "—".to_string(),
                };
                let limits = money.and_then(|m| m.limits.as_ref());
                let amount = |value: Option<f64>| match value {
                    Some(value) => trading::money_text(value, currency),
                    None => "—".to_string(),
                };
                vec![
                    cell(&view.account_name(account), false).upcast(),
                    cell(currency.unwrap_or("—"), false).upcast(),
                    cell(&balance, true).upcast(),
                    pnl_cell(money.and_then(|m| m.day_pnl), currency).upcast(),
                    pnl_cell(money.and_then(|m| m.unrealized), currency).upcast(),
                    cell(&amount(limits.and_then(|l| l.loss_limit)), true).upcast(),
                    cell(&amount(limits.and_then(|l| l.liquidate_at)), true).upcast(),
                ]
            })
            .collect();
        table(
            &self.accounts,
            &[
                ("Account", false),
                ("Currency", false),
                ("Balance", true),
                ("Day P&L", true),
                ("Open P&L", true),
                ("Loss limit", true),
                ("Liquidates at", true),
            ],
            rows,
            "No accounts",
        );
    }

    fn redraw_positions(&self, view: &View) {
        let rows = view
            .book
            .positions
            .iter()
            .filter(|held| held.net != 0)
            .map(|held| {
                let flatten = gtk::Button::with_label("Flatten");
                flatten.add_css_class("flat");
                let hands = self.hands.clone();
                let (account, contract, exchange) = (held.account.clone(), held.contract.clone(), held.exchange.clone());
                flatten.connect_clicked(move |_| (hands.flatten)(&account, &contract, &exchange));
                flatten.set_visible(view.book.capabilities_of(&held.account).is_some_and(|can| can.flatten));
                vec![
                    cell(&view.name_of(&held.account), false).upcast(),
                    cell(&held.contract, false).upcast(),
                    side_cell(&trading::net_text(held.net), if held.net > 0 { "trade-long" } else { "trade-short" }).upcast(),
                    cell(&price_text(held.avg, held.tick), true).upcast(),
                    pnl_cell(held.open_pnl, Self::currency_of(view, &held.account)).upcast(),
                    flatten.upcast(),
                ]
            })
            .collect();
        table(
            &self.positions,
            &[("Account", false), ("Contract", false), ("Qty", true), ("Average", true), ("Open P&L", true), ("", false)],
            rows,
            "No positions",
        );
    }

    /// Every order of the day as a row. Only the rows whose order moved are
    /// built: a day has hundreds, and building them all again for one is
    /// time the charts wait. A push that changed money or a position leaves
    /// them all as they are. The filter then shows the rows it keeps.
    fn redraw_orders(&self, view: &View) {
        let orders = &view.book.orders;
        let names: Vec<String> = orders.iter().map(|order| view.name_of(&order.account)).collect();
        if self.drawn.borrow().as_ref().is_some_and(|(drawn, named)| drawn == orders && *named == names) {
            return;
        }
        if orders.is_empty() {
            clear(&self.orders);
            self.orders.append(&empty_label("No orders"));
            self.order_rows.borrow_mut().clear();
            *self.orders_drawn.borrow_mut() = None;
            *self.drawn.borrow_mut() = Some((Vec::new(), names));
            return;
        }
        let table = self.orders_drawn.borrow().clone();
        let OrdersTable { grid, .. } = table.unwrap_or_else(|| {
            clear(&self.orders);
            let (table, grid) = grid_of(ORDER_HEADINGS, &[]);
            let empty = empty_label("");
            self.orders.append(&table);
            self.orders.append(&empty);
            let drawn = OrdersTable { table, grid, empty };
            *self.orders_drawn.borrow_mut() = Some(drawn.clone());
            drawn
        });

        let (was, named) = self.drawn.take().unwrap_or_default();
        let kept = kept_rows((&was, &named), (orders, &names));
        let mut standing: Vec<Option<(bool, Vec<gtk::Widget>)>> = self.order_rows.take().into_iter().map(Some).collect();
        let mut stays = vec![false; standing.len()];
        for row in kept.iter().flatten() {
            stays[*row] = true;
        }
        for row in (0..standing.len()).rev().filter(|row| !stays[*row]) {
            grid.remove_row(row as i32 + 1);
        }
        let last_kept = kept.iter().rposition(Option::is_some);
        let rows = orders
            .iter()
            .zip(&names)
            .zip(&kept)
            .enumerate()
            .map(|(row, ((order, name), kept))| {
                if let Some(cells) = kept.and_then(|kept| standing[kept].take()) {
                    return cells;
                }
                let open = order.status.working();
                let cells = self.order_cells(order, name);
                // Hidden before it is in the table, which costs less than after.
                for cell in &cells {
                    cell.set_visible(self.filter.get().shows(&order.status));
                }
                // Room among the rows kept; past the last there is nothing to move.
                if last_kept.is_some_and(|last| row < last) {
                    grid.insert_row(row as i32 + 1);
                }
                attach_row(&grid, row, &cells);
                (open, cells)
            })
            .collect();
        *self.order_rows.borrow_mut() = rows;
        *self.drawn.borrow_mut() = Some((orders.clone(), names));
        self.apply_filter();
    }

    /// An order's row, with a Cancel button while there is one to cancel.
    fn order_cells(&self, order: &Order, name: &str) -> Vec<gtk::Widget> {
        let status = match (order.status.stage, &order.status.said) {
            (Stage::Rejected | Stage::Cancelled, Some(said)) => format!("{} · {said}", order.status.word()),
            _ => order.status.word().to_string(),
        };
        let price = match order.kind {
            OrderKind::Market => "Market".to_string(),
            _ => price_text(order.price, order.tick),
        };
        let status_cell = cell(&status, false);
        status_cell.set_ellipsize(gtk::pango::EllipsizeMode::End);
        status_cell.set_max_width_chars(40);
        status_cell.set_tooltip_text(Some(&status));
        let labels = [
            cell(&time_text(order.at), true),
            cell(name, false),
            cell(&order.contract, false),
            side_cell(&format!("{} {}", order.side.glyph(), order.side.word()), match order.side {
                Side::Buy => "trade-buy",
                Side::Sell => "trade-sell",
            }),
            cell(&order.qty.to_string(), true),
            cell(order.kind.word(), false),
            cell(&price, true),
            status_cell,
            cell(&price_text(order.average_fill(), order.tick), true),
        ];
        // Pending is faint here as it is on the chart: asked, and
        // not yet the trading service's.
        if order.status == Stage::Pending {
            for label in &labels {
                label.add_css_class("dim-label");
            }
        }
        let mut cells: Vec<gtk::Widget> = labels.into_iter().map(Cast::upcast).collect();
        if order.status.working() {
            let cancel = gtk::Button::with_label("Cancel");
            cancel.add_css_class("flat");
            let hands = self.hands.clone();
            let (account, basket) = (order.account.clone(), order.basket_id.clone());
            cancel.connect_clicked(move |_| (hands.cancel)(&account, &basket));
            cells.push(cancel.upcast());
        }
        cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trading::fake::day_of_orders;

    #[test]
    fn a_price_is_written_to_its_tick() {
        assert_eq!(decimals_of(Some(0.25)), 2);
        assert_eq!(decimals_of(Some(0.001)), 3);
        assert_eq!(decimals_of(None), 2);
        assert_eq!(price_text(Some(7_612.25), Some(0.25)), "7,612.25");
    }

    /// Open is what Cancel all would cancel: pending at the trading service
    /// counts, and nothing that is over does.
    #[test]
    fn open_orders_are_the_ones_still_to_fill_or_be_cancelled() {
        let open = [Stage::Pending, Stage::Working, Stage::PartiallyFilled];
        let over = [Stage::Filled, Stage::Cancelled, Stage::Rejected];
        for stage in open {
            assert!(OrdersFilter::Open.shows(&stage.into()), "{stage:?}");
        }
        for stage in over {
            assert!(!OrdersFilter::Open.shows(&stage.into()), "{stage:?}");
        }
        for stage in open.into_iter().chain(over) {
            assert!(OrdersFilter::All.shows(&stage.into()), "{stage:?}");
        }
    }

    fn panel(store: &Rc<Store>) -> Rc<TradingPanel> {
        let hands = Hands {
            cancel: Box::new(|_, _| {}),
            flatten: Box::new(|_, _, _| {}),
            cancel_all: Box::new(|_| {}),
            sync: Box::new(|| {}),
        };
        TradingPanel::new(hands, store.clone())
    }

    fn view(orders: Vec<Order>) -> View {
        View { book: trading::Book { orders, ..day_of_orders() }, ..View::default() }
    }

    /// The status column of each row on show, top to bottom.
    fn shown(panel: &TradingPanel) -> Vec<String> {
        panel
            .order_rows
            .borrow()
            .iter()
            .filter(|(_, cells)| cells[0].is_visible())
            .map(|(_, cells)| cells[7].downcast_ref::<gtk::Label>().expect("a label").text().to_string())
            .collect()
    }

    fn stack(panel: &TradingPanel) -> gtk::Stack {
        panel.stack.clone()
    }

    fn toggles(panel: &TradingPanel) -> (bool, bool, bool) {
        let (toggles, open, all) = &panel.filter_toggles;
        (toggles.is_visible(), open.is_active(), all.is_active())
    }

    /// Rithmic's terms ask for its logos wherever its orders, positions and
    /// fills show: in the tab bar while a Rithmic login is listed, once
    /// however many there are, and gone with them.
    #[test]
    fn a_rithmic_login_puts_its_logos_in_the_tab_bar() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let panel = panel(&store);
            let rithmic = crate::trading::fake::tests::test_login("a", "Demo", "Rithmic Test");
            let other = crate::trading::fake::tests::test_login("b", "Practice", "Rithmic Test");
            panel.redraw(&View { logins: vec![rithmic, other], ..view(Vec::new()) });
            assert_eq!(panel.credited(), ["rithmic"]);
            let logos = panel.credits.first_child().expect("Rithmic's logos");
            assert!(logos.has_css_class("rithmic-attribution"));
            assert!(logos.next_sibling().is_none(), "once");

            panel.redraw(&view(Vec::new()));
            assert!(panel.credits.first_child().is_none(), "gone with the login");
        });
    }

    /// The tab opens on the open orders, with a pending one faint among
    /// them; All shows the day, is remembered, and the next panel opens
    /// on it. The toggles are there only with the Orders tab in front.
    #[test]
    fn the_orders_tab_shows_the_open_orders_or_all_and_remembers_which() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let panel = panel(&store);
            assert_eq!(panel.filter(), OrdersFilter::Open);
            assert_eq!(toggles(&panel), (false, true, false), "on the Accounts tab");
            stack(&panel).set_visible_child_name("orders");
            assert_eq!(toggles(&panel), (true, true, false));

            panel.redraw(&view(day_of_orders().orders));
            assert_eq!(shown(&panel), ["Pending", "Working", "Part filled"]);
            let OrdersTable { table, empty, .. } = panel.orders_drawn.borrow().clone().expect("a table");
            assert!(table.is_visible() && !empty.is_visible());
            let rows = panel.order_rows.borrow();
            assert!(rows[0].1.iter().take(9).all(|cell| cell.has_css_class("dim-label")), "pending is faint");
            assert!(rows[1].1.iter().all(|cell| !cell.has_css_class("dim-label")), "working is not");
            assert_eq!(rows[0].1.len(), 10, "an open order can be cancelled");
            assert_eq!(rows[5].1.len(), 9, "a filled one cannot");
            drop(rows);

            panel.filter_toggles.2.set_active(true);
            assert_eq!(panel.filter(), OrdersFilter::All);
            assert_eq!(
                shown(&panel),
                ["Pending", "Working", "Part filled", "Cancelled · by the trader", "Rejected · too far from the market", "Filled"]
            );
            assert_eq!(store.setting(ORDERS_FILTER).as_deref(), Some("all"));
            assert_eq!(toggles(&panel), (true, false, true));

            let again = self::panel(&store);
            assert_eq!(again.filter(), OrdersFilter::All, "as it was left");
            assert_eq!(toggles(&again), (false, false, true));
            again.choose(OrdersFilter::Open);
            assert_eq!(toggles(&again), (false, true, false), "chosen from outside, the toggle follows");
            assert_eq!(store.setting(ORDERS_FILTER).as_deref(), Some("open"));

            stack(&panel).set_visible_child_name("positions");
            assert!(!toggles(&panel).0, "the toggles are the Orders tab's");
        });
    }

    /// Each row's first cell and its words, with every cell where the
    /// table has its row and no other left in it.
    fn rows_in_place(panel: &TradingPanel) -> Vec<(gtk::Widget, Vec<String>)> {
        let grid = panel.orders_drawn.borrow().clone().expect("a table").grid;
        let rows = panel.order_rows.borrow();
        let mut count = ORDER_HEADINGS.len();
        for (row, (_, cells)) in rows.iter().enumerate() {
            count += cells.len();
            for (column, cell) in cells.iter().enumerate() {
                assert_eq!(grid.child_at(column as i32, row as i32 + 1).as_ref(), Some(cell), "row {row}, column {column}");
            }
        }
        assert_eq!(grid.observe_children().n_items() as usize, count, "a cell left behind");
        let words = |cells: &[gtk::Widget]| {
            cells.iter().filter_map(|cell| cell.downcast_ref::<gtk::Label>()).map(|label| label.text().to_string()).collect()
        };
        rows.iter().map(|(_, cells)| (cells[0].clone(), words(cells))).collect()
    }

    /// An order that comes, goes, moves up or changes is the one row built,
    /// in its place, and the table reads as one drawn from nothing would.
    #[test]
    fn only_the_rows_of_orders_that_moved_are_drawn_again() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            store.set_setting(ORDERS_FILTER, "all");
            let panel = panel(&store);
            let first = day_of_orders().orders;
            let count = first.len();
            let new = |id: &str| Order { basket_id: id.into(), ..first[1].clone() };
            let with = |change: &dyn Fn(&mut Vec<Order>)| {
                let mut orders = first.clone();
                change(&mut orders);
                orders
            };
            // Each day from `first`, and how many of its rows are built.
            let days: Vec<(&str, Vec<Order>, usize)> = vec![
                ("a new one on top", with(&|orders| orders.insert(0, new("new"))), 1),
                ("a new one in the middle", with(&|orders| orders.insert(3, new("new"))), 1),
                ("a new one last", with(&|orders| orders.push(new("new"))), 1),
                ("one gone", with(&|orders| drop(orders.remove(2))), 0),
                ("one filled", with(&|orders| orders[1].status = Stage::Filled.into()), 1),
                ("one filled and first", with(&|orders| {
                    let mut order = orders.remove(4);
                    order.at += 60;
                    orders.insert(0, order);
                }), 1),
                ("two swapped", with(&|orders| orders.swap(1, 2)), 1),
                ("turned over", with(&|orders| orders.reverse()), count - 1),
                ("all others", (0..4).map(|id| new(&format!("other {id}"))).collect(), 4),
            ];
            for (what, day, built) in days {
                panel.redraw(&view(first.clone()));
                let before: Vec<gtk::Widget> = rows_in_place(&panel).into_iter().map(|(cell, _)| cell).collect();
                panel.redraw(&view(day.clone()));
                let rows = rows_in_place(&panel);
                assert_eq!(rows.iter().filter(|(cell, _)| !before.contains(cell)).count(), built, "{what}");

                let fresh = self::panel(&store);
                fresh.redraw(&view(day));
                let words = |rows: Vec<(gtk::Widget, Vec<String>)>| rows.into_iter().map(|(_, words)| words).collect::<Vec<_>>();
                assert_eq!(words(rows), words(rows_in_place(&fresh)), "{what}");
            }
        });
    }

    /// With nothing the filter keeps, the table goes and the tab says so
    /// in two words; with no orders at all, as it always did. And a push
    /// that moved no order leaves the rows as they are.
    #[test]
    fn a_filter_that_keeps_nothing_says_so_and_an_idle_push_draws_nothing() {
        crate::ui::on_gtk(|| {
            let store = Rc::new(Store::memory().expect("a store"));
            let panel = panel(&store);
            let over: Vec<Order> = day_of_orders().orders.into_iter().filter(|order| !order.status.working()).collect();
            panel.redraw(&view(over.clone()));
            let OrdersTable { table, empty, .. } = panel.orders_drawn.borrow().clone().expect("a table");
            assert!(!table.is_visible() && empty.is_visible());
            assert_eq!(empty.text(), "No open orders");
            assert!(shown(&panel).is_empty());

            panel.redraw(&view(over.clone()));
            let same = panel.orders_drawn.borrow().clone().expect("a table").table;
            assert_eq!(same, table, "drawn again for nothing");

            panel.choose(OrdersFilter::All);
            assert!(table.is_visible() && !empty.is_visible());
            assert_eq!(shown(&panel).len(), 3);
            let same = panel.orders_drawn.borrow().clone().expect("a table").table;
            assert_eq!(same, table, "a change of filter draws nothing");

            let mut moved = over.clone();
            moved[0].status = Stage::Working.into();
            panel.redraw(&view(moved));
            assert_eq!(shown(&panel)[0], "Working", "an order that moved is drawn");

            panel.redraw(&view(Vec::new()));
            assert!(panel.orders_drawn.borrow().is_none());
            let label: gtk::Label = panel.orders.first_child().and_downcast().expect("a label");
            assert_eq!(label.text(), "No orders");
            assert!(panel.orders.first_child().and_then(|first| first.next_sibling()).is_none());
        });
    }
}
