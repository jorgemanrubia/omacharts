//! What the Log says, and the one place anything is put in it from the app.
//!
//! A raw error is a feed's or a system's words: an HTTP status, an SQLite
//! code, a trading service's refusal. Each is turned here into a sentence a trader
//! reads, with the raw words kept behind the entry's "Details". Nothing else
//! writes words into the log, so the voice is one and the rules hold in one
//! place:
//!
//! - who said it is a feed's or a login's **name**, never a user ID;
//! - no password, token or user ID is ever written: every login's user ID is
//!   concealed from the log as soon as it is known ([`conceal_logins`]);
//! - a routine success — a bar fetched, a chart opened — is not news and is
//!   not logged.

use omacharts_engine::log::{self, Entry};
use omacharts_engine::{FetchFailure, Timeframe};

use crate::trading::{self, Login, Order, OrderRequest, Stage};

/// Put `entry` in the log.
pub fn say(entry: Entry) {
    log::add(entry);
}

/// Keep every login's user ID out of the log from now on, whatever a feed or
/// a trading service repeats back.
pub fn conceal_logins(logins: &[Login]) {
    for login in logins {
        log::global().conceal(&login.user);
    }
}

/// The first sentence of something a provider said, for a line with room
/// for one; the whole of it goes in the details.
fn gist(said: &str) -> &str {
    let said = said.trim();
    let line = said.lines().next().unwrap_or(said);
    match line.find(". ") {
        Some(end) => &line[..end],
        None => line.trim_end_matches('.'),
    }
}

/// Which failures need somebody to look: a reply nobody can read, or a disk
/// that will not open. The rest fix themselves or are on the chart already.
fn serious(failure: FetchFailure) -> bool {
    matches!(failure, FetchFailure::Garbled | FetchFailure::LocalCache)
}

/// A fetch for a chart failed: "AAPL 1D · The data feed is not answering.
/// Prices fill in when it does."
pub fn fetch_failed(feed: &str, symbol: &str, timeframe: Timeframe, failure: FetchFailure) -> Entry {
    let text = format!("{symbol} {} · {}", timeframe.label(), failure.message());
    match serious(failure) {
        true => Entry::error(feed, text),
        false => Entry::warning(feed, text),
    }
}

/// The watchlist's prices did not come.
pub fn closes_failed(feed: &str, failure: FetchFailure) -> Entry {
    let text = format!("Watchlist prices · {}", failure.message());
    match serious(failure) {
        true => Entry::error(feed, text),
        false => Entry::warning(feed, text),
    }
}

/// A live chart's stream stopped.
pub fn stream_lost(feed: &str, symbol: &str, timeframe: Timeframe, why: FetchFailure) -> Entry {
    Entry::warning(feed, format!("Lost {symbol} {} · {}", timeframe.label(), why.message()))
}

/// The same stream, flowing again.
pub fn stream_back(feed: &str, symbol: &str, timeframe: Timeframe) -> Entry {
    Entry::info(feed, format!("{symbol} {} back", timeframe.label()))
}

/// One step of signing in to a feed, as the feed says it.
pub fn feed_step(feed: &str, line: &str) -> Entry {
    Entry::info(feed, capitalised(line))
}

/// How signing in to a feed ended.
pub fn feed_signed_in(feed: &str, outcome: &Result<(), String>) -> Entry {
    match outcome {
        Ok(()) => Entry::info(feed, "Signed in"),
        Err(why) => Entry::error(feed, format!("Not signed in · {}", gist(why))).detail(why.clone()),
    }
}

/// The feeds took on what their logins may chart, and the charts moved.
pub fn serving_changed() -> Entry {
    Entry::info("Data feeds", "Data feeds changed what they serve · charts moved")
}

/// How a trading service sign-in ended: "Signed in · 2 accounts", or the trading service's
/// refusal. Signed in with none listed is a warning: nothing can be traded.
pub fn signed_in(login: &str, outcome: Result<usize, &str>) -> Entry {
    signed_in_heard(login, outcome, None)
}

/// [`signed_in`], with what the sign-in heard from the trading service as the
/// entry's detail: for Rithmic, who signed in where and every account list
/// reply. A refusal one of those replies carried, though accounts were
/// listed, is a warning that says it.
pub fn signed_in_heard(login: &str, outcome: Result<usize, &str>, heard: Option<&trading::Heard>) -> Entry {
    let detail = heard.map(|heard| heard.detail.as_str()).unwrap_or_default();
    let warning = heard.and_then(|heard| heard.warning.as_deref());
    let counted = |accounts: usize| match accounts {
        1 => "Signed in · 1 account".to_string(),
        accounts => format!("Signed in · {accounts} accounts"),
    };
    match (outcome, warning) {
        (Err(why), _) => {
            let detail = [why, detail].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join("\n\n");
            Entry::error(login, format!("Not signed in · {}", gist(why))).detail(detail)
        }
        (Ok(0), None) => Entry::warning(login, "Signed in · the trading service lists no accounts").detail(detail),
        (Ok(0), Some(refused)) => {
            Entry::warning(login, format!("Signed in · no accounts · the account list was refused: {}", gist(refused)))
                .detail(detail)
        }
        (Ok(accounts), Some(refused)) => Entry::warning(
            login,
            format!("{} · the account list was partly refused: {}", counted(accounts), gist(refused)),
        )
        .detail(detail),
        (Ok(accounts), None) => Entry::info(login, counted(accounts)).detail(detail),
    }
}

/// A login's accounts were asked for again, from the Trading panel's sync
/// or `trading sync`: how many it listed before and after.
pub fn synced(login: &str, before: usize, after: usize, outcome: &Result<(), String>) -> Entry {
    let counted = match after {
        1 => "1 account".to_string(),
        accounts => format!("{accounts} accounts"),
    };
    match outcome {
        Err(why) => Entry::error(login, format!("Not synced · {}", gist(why))).detail(why.as_str()),
        Ok(()) if after > before => Entry::info(login, format!("Synced · {counted} · {} new", after - before)),
        Ok(()) => Entry::info(login, format!("Synced · {counted}")),
    }
}

/// The data half of a login did not sign in, though trading did.
pub fn data_not_signed_in(login: &str, why: &str) -> Entry {
    Entry::error(login, format!("Data not signed in · {}", gist(why))).detail(why)
}

/// A session that ended by itself.
pub fn session_ended(login: &str, why: &str) -> Entry {
    Entry::error(login, format!("Signed out · {}", gist(why))).detail(why)
}

/// Signed out from Trading.
pub fn signed_out(login: &str) -> Entry {
    Entry::info(login, "Signed out")
}

/// An order sent: "Buy Limit 2 ESZ6 at 7,620.00", "Buy 2 ESZ6 at market".
pub fn order_sent(account: &str, order: &OrderRequest, decimals: usize) -> Entry {
    let price = order.price.map(|price| omacharts_engine::grouped_decimals(price, decimals));
    Entry::info(account, trading::order_text(order.side, order.kind, order.qty, &order.contract, price.as_deref()))
}

/// Something asked for that was not done: "Not flattened · nothing
/// held".
pub fn refused(account: &str, text: impl Into<String>) -> Entry {
    Entry::error(account, text)
}

/// A flatten done though orders on the position would not cancel:
/// "Flattened · 2 orders could not be cancelled: check them". What happened
/// is that it is flat, so it is said as done, in a toast too, but as a
/// warning: those orders are still working.
pub fn flattened_uncancelled(account: &str, uncancelled: usize) -> Entry {
    let text = match uncancelled {
        1 => "Flattened · 1 order could not be cancelled: check it".to_string(),
        many => format!("Flattened · {many} orders could not be cancelled: check them"),
    };
    Entry::warning(account, text).confirming()
}

/// Something asked for and done, said in a toast too.
pub fn confirmed(account: &str, text: impl Into<String>) -> Entry {
    Entry::info(account, text).confirming()
}

/// What became of an order placed or cancelled here, once the trading service says
/// so: a fill or a cancel in a toast and here, a rejection as an error.
pub fn order_moved_on(order: &Order, before: Stage, decimals: usize, account: &str) -> Option<Entry> {
    let text = trading::outcome_text(order, before, decimals)?;
    let source = if account.is_empty() { "Trading" } else { account };
    Some(match (order.status.stage, order.status.bound, &order.status.said) {
        // The trading service's own words, which the line has put plainly.
        (Stage::Rejected, Some(_), Some(said)) => Entry::error(source, text).detail(said.clone()),
        (Stage::Rejected, ..) => Entry::error(source, text),
        _ => Entry::info(source, text).confirming(),
    })
}

/// Volume at price for a series flowing again after a drop, the gap
/// asked for in `spans` stretches. Asking the first time is routine and not
/// said.
pub fn ladders_back(key: &str, spans: usize) -> Entry {
    let (feed, symbol) = feed_and_symbol(key);
    let stretches = if spans == 1 { "1 stretch".to_string() } else { format!("{spans} stretches") };
    Entry::info(feed, format!("{symbol} · Volume at price back after a drop · asked for {stretches}"))
}

/// Volume at price for a series did not come; it is asked again next time.
pub fn ladders_failed(key: &str, error: impl std::fmt::Display) -> Entry {
    let (feed, symbol) = feed_and_symbol(key);
    Entry::warning(feed, format!("{symbol} · Volume at price not loaded")).detail(error.to_string())
}

/// Volume at price the feed answered with nothing of, for `minutes` the
/// market was open in; it is asked for again next time.
pub fn ladders_short(key: &str, minutes: i64) -> Entry {
    let (feed, symbol) = feed_and_symbol(key);
    let stretch = match minutes {
        ..120 => format!("{minutes} min"),
        _ => format!("{} h", minutes / 60),
    };
    Entry::warning(feed, format!("{symbol} · Volume at price missing for {stretch} of trading"))
        .detail("The feed answered with nothing for a stretch the market was open in. It is asked for again the next time the chart loads.")
}

/// A cache key's feed, by name when it is one this build knows, and symbol.
fn feed_and_symbol(key: &str) -> (String, &str) {
    let (id, symbol) = key.split_once(':').unwrap_or(("", key));
    let feed = omacharts_engine::providers::listed(id).map_or(id.to_string(), |feed| feed.label.to_string());
    (feed, omacharts_engine::continuous::shown(symbol))
}

/// Something of the app's own went wrong — a file, the database, the bar
/// widget: `what` in plain words, `error` as the system put it.
pub fn trouble(source: &str, what: &str, error: impl std::fmt::Display) -> Entry {
    Entry::error(source, what).detail(error.to_string())
}

/// Something worth knowing that is not trouble: anything asked of a trading service
/// besides an order ("Flatten ESZ6"), the cache trimmed, ladders asked for.
pub fn note(source: &str, what: impl Into<String>) -> Entry {
    Entry::info(source, what)
}

/// A contract sent to a trading service under a name its server confirmed,
/// nothing it had said having named it: "ESZ6 · Sent to Sierra Chart as
/// ESZ6.CME".
pub fn spelled_as(source: &str, contract: &str, spelling: &str) -> Entry {
    Entry::info(source, format!("{contract} · Sent to {source} as {spelling}"))
}

/// No name a trading service's server knows for a contract, so nothing was
/// sent: each name tried, with what became of it, behind the details.
pub fn unspelled(source: &str, contract: &str, tried: &[String]) -> Entry {
    Entry::warning(source, format!("{contract} · {source} knows no contract by that name, so nothing was sent")).detail(tried.join("\n"))
}

/// A market order sent under the name of the file a trading service's
/// charts write a contract to, its server silent on every name asked.
pub fn sent_unconfirmed(source: &str, contract: &str, spelling: &str) -> Entry {
    Entry::warning(source, format!("{contract} · Sent to {source} as {spelling}, its chart's name, which it did not confirm"))
}

/// A flatten that found nothing held or working: closed already, by a fill.
pub fn already_flat(source: &str, account: &str, contract: &str) -> Entry {
    Entry::info(source, format!("{account} · Already flat in {contract}"))
}

/// An entry filled and the orders that would close it were refused, so what
/// was bought or sold is held with no exit.
pub fn exits_not_placed(source: &str, contract: &str, why: &str) -> Entry {
    Entry::warning(source, format!("{contract} · Filled, and its exits were not placed: {why}"))
}

/// A trading service reported a position or an order in a symbol that is no
/// futures contract, so it is on no chart.
pub fn unread_symbol(source: &str, symbol: &str) -> Entry {
    Entry::warning(source, format!("{symbol} · Not a contract Omacharts can chart, so what is held or working in it is on no chart"))
}

/// A dictation sent to the agent: "Sent “add an RSI”", the words whole in
/// the details. Said in the Log only; the glow says the agent is working.
pub fn dictation_sent(agent: &str, said: &str) -> Entry {
    Entry::info(agent, format!("Sent “{}”", quoted(said))).detail(said.trim())
}

/// A dictation waiting for the one the agent is on, and `ahead` more.
pub fn dictation_queued(said: &str, ahead: usize) -> Entry {
    let waiting = match ahead {
        1 => "after the one the agent is on".to_string(),
        n => format!("after {n} more"),
    };
    Entry::info("Agent", format!("Queued “{}” {waiting}", quoted(said))).detail(said.trim())
}

/// A dictation starting a new conversation with the agent, and `why`.
pub fn dictation_afresh(agent: &str, why: &str) -> Entry {
    Entry::info(agent, format!("New conversation · {why}"))
}

/// The agent done with a dictation: its answer's first line, and the words
/// and the whole answer, line by line, in the details.
pub fn dictation_done(agent: &str, said: &str, reply: Option<&str>) -> Entry {
    let first = reply.and_then(|reply| reply.lines().map(str::trim).find(|line| !line.is_empty()));
    match (first, reply) {
        (Some(first), Some(reply)) => {
            Entry::info(agent, format!("Done · {}", quoted(first))).detail(format!("“{}”\n\n{}", said.trim(), reply.trim()))
        }
        _ => Entry::info(agent, format!("Done “{}”", quoted(said))).detail(said.trim()),
    }
}

/// A dictation handed to an agent Omacharts does not run itself, in a
/// terminal Omarchy opened.
pub fn dictation_opened(agent: &str, said: &str) -> Entry {
    Entry::info(agent, format!("Opened in a terminal with “{}”", quoted(said))).detail(said.trim())
}

/// A dictation that came to nothing: no default agent, a launch that
/// failed, a turn that failed, a terminal Omarchy would not open. The one
/// thing about dictation said in a toast, the words and what the agent said
/// in the details.
pub fn dictation_failed(said: &str, why: &str, detail: Option<&str>) -> Entry {
    let detail = match detail {
        Some(detail) => format!("“{}”\n\n{}", said.trim(), detail.trim()),
        None => format!("“{}”", said.trim()),
    };
    Entry::error("Agent", why).detail(detail).confirming()
}

/// The longest a dictation's words are quoted in a line; the details have
/// them whole.
const QUOTE: usize = 80;

fn quoted(text: &str) -> String {
    let text = text.trim();
    match text.chars().count() > QUOTE {
        true => format!("{}…", text.chars().take(QUOTE - 1).collect::<String>().trim_end()),
        false => text.to_string(),
    }
}

fn capitalised(line: &str) -> String {
    let mut chars = line.trim().chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trading::OrderKind;
    use omacharts_engine::log::Level;

    #[test]
    fn a_fetch_failure_says_its_sentence_and_only_a_bad_reply_is_an_error() {
        let entry = fetch_failed("Yahoo Finance", "AAPL", Timeframe::days(1), FetchFailure::Unreachable);
        assert_eq!(entry.level, Level::Warning);
        assert_eq!(entry.source, "Yahoo Finance");
        assert_eq!(entry.text, "AAPL 1D · The data feed is not answering. Prices fill in when it does.");
        assert_eq!(fetch_failed("Yahoo Finance", "AAPL", Timeframe::days(1), FetchFailure::Garbled).level, Level::Error);
    }

    /// Flat, with orders on it that would not cancel: said as done, in a
    /// toast, but a warning, and never as "Not flattened".
    #[test]
    fn a_flatten_that_left_orders_working_says_it_is_flat_and_to_check_them() {
        let one = flattened_uncancelled("Demo", 1);
        assert_eq!((one.level, one.text.as_str(), one.confirms), (Level::Warning, "Flattened · 1 order could not be cancelled: check it", true));
        let two = flattened_uncancelled("Demo", 2);
        assert_eq!((two.level, two.text.as_str(), two.confirms), (Level::Warning, "Flattened · 2 orders could not be cancelled: check them", true));
    }

    #[test]
    fn a_refusal_keeps_its_first_sentence_and_the_rest_behind_details() {
        let entry = signed_in("Rithmic Test", Err("permission denied. Check the system name.\ncode 13"));
        assert_eq!(entry.level, Level::Error);
        assert_eq!(entry.text, "Not signed in · permission denied");
        assert_eq!(entry.detail.as_deref(), Some("permission denied. Check the system name.\ncode 13"));
        assert_eq!(signed_in("Rithmic Test", Ok(2)).text, "Signed in · 2 accounts");
        assert_eq!(signed_in("Rithmic Test", Ok(1)).text, "Signed in · 1 account");
        let none = signed_in("Rithmic Test", Ok(0));
        assert_eq!((none.level, none.text.as_str()), (Level::Warning, "Signed in · the trading service lists no accounts"));
        assert_eq!(feed_step("Rithmic Test", "connecting to the gateway").text, "Connecting to the gateway");
    }

    /// A sign-in's entry carries what the trading service said as its detail, and
    /// warns of a refusal on the account list though accounts were listed.
    #[test]
    fn a_sign_in_says_what_the_service_heard_in_its_detail() {
        let heard = trading::Heard { warning: None, detail: "User: ••• (the login's own)\nAccount list replies: 1".into() };
        let none = signed_in_heard("Rithmic Test", Ok(0), Some(&heard));
        assert_eq!((none.level, none.text.as_str()), (Level::Warning, "Signed in · the trading service lists no accounts"));
        assert_eq!(none.detail.as_deref(), Some(heard.detail.as_str()));
        let one = signed_in_heard("Rithmic Test", Ok(1), Some(&heard));
        assert_eq!((one.level, one.detail.as_deref()), (Level::Info, Some(heard.detail.as_str())));

        let refused = trading::Heard { warning: Some("Rithmic refused the request: permission denied".into()), ..heard.clone() };
        let partly = signed_in_heard("Rithmic Test", Ok(1), Some(&refused));
        assert_eq!(partly.level, Level::Warning);
        assert_eq!(
            partly.text,
            "Signed in · 1 account · the account list was partly refused: Rithmic refused the request: permission denied"
        );
        let failed = signed_in_heard("Rithmic Test", Err("permission denied"), Some(&heard));
        assert_eq!(failed.text, "Not signed in · permission denied");
        assert_eq!(failed.detail.as_deref(), Some(format!("permission denied\n\n{}", heard.detail).as_str()));
    }

    #[test]
    fn an_order_sent_reads_as_it_was_asked() {
        let mut order = OrderRequest {
            account: "951".into(),
            contract: "ESZ6".into(),
            exchange: "CME".into(),
            side: trading::Side::Buy,
            qty: 2,
            kind: OrderKind::Market,
            price: None,
            tag: "omacharts:1".into(),
        };
        assert_eq!(order_sent("Demo", &order, 2).text, "Buy 2 ESZ6 at market");
        (order.kind, order.price, order.side) = (OrderKind::Limit, Some(7_620.0), trading::Side::Sell);
        assert_eq!(order_sent("Demo", &order, 2).text, "Sell Limit 2 ESZ6 at 7,620.00");
    }

    #[test]
    fn a_fill_is_confirmed_and_a_rejection_is_an_error() {
        use crate::trading::fake::tests::order;
        use crate::trading::{Side, Status};
        let mut bought = order("a", Side::Buy, OrderKind::Market, None, Stage::Filled);
        bought.fill_price = Some(7_612.25);
        let filled = order_moved_on(&bought, Stage::Pending, 2, "951").expect("said");
        assert!(filled.confirms);
        assert_eq!(filled.level, Level::Info);
        let refused = order("c", Side::Buy, OrderKind::Limit, Some(1.0), Status::said(Stage::Rejected, "price out of band"));
        let rejected = order_moved_on(&refused, Stage::Pending, 2, "951").expect("said");
        assert_eq!((rejected.level, rejected.confirms), (Level::Error, false));
        assert_eq!(rejected.line(), "951 · Rejected · Buy Limit 1 ESZ6 at 1.00 · price out of band", "the account said once");

        let raw = "Order price is outside bands 'Ask of 748000.00 violates Low Band 752125.00'";
        let mut banded = order("f", Side::Sell, OrderKind::Limit, Some(7_480.0), Status::said(Stage::Rejected, raw));
        banded.status.bound = Some(trading::Bound { price: 7_521.25, kind: trading::BoundKind::Band });
        let rejected = order_moved_on(&banded, Stage::Pending, 2, "951").expect("said");
        assert_eq!(rejected.text, "Rejected · Sell Limit 1 ESZ6 at 7,480.00 · too far below the market (exchange band 7,521.25)");
        assert_eq!(rejected.detail.as_deref(), Some(raw), "the trading service's words kept behind Details");
    }

    #[test]
    fn trouble_of_the_apps_own_is_a_plain_sentence_with_the_error_behind_it() {
        let entry = trouble("Backups", "Settings not backed up", "disk I/O error (code 10)");
        assert_eq!(entry.text, "Settings not backed up");
        assert_eq!(entry.detail.as_deref(), Some("disk I/O error (code 10)"));
    }

    #[test]
    fn a_dictation_is_said_in_the_log_and_toasted_only_when_it_fails() {
        let sent = dictation_sent("Claude Code", "add an RSI");
        assert_eq!(sent.line(), "Claude Code · Sent “add an RSI”");
        let queued = dictation_queued("now a MACD", 2);
        assert_eq!(queued.line(), "Agent · Queued “now a MACD” after 2 more");
        let afresh = dictation_afresh("Claude Code", "the model changed");
        assert_eq!(afresh.line(), "Claude Code · New conversation · the model changed");
        let done = dictation_done("Claude Code", "add an RSI", Some("\nAdded RSI(14) on pos:0 ES 5m.\n\nAnything else?"));
        assert_eq!(done.line(), "Claude Code · Done · Added RSI(14) on pos:0 ES 5m.");
        assert_eq!(done.detail.as_deref(), Some("“add an RSI”\n\nAdded RSI(14) on pos:0 ES 5m.\n\nAnything else?"));
        let quiet = dictation_done("Claude Code", "add an RSI", None);
        assert_eq!(quiet.line(), "Claude Code · Done “add an RSI”");
        let opened = dictation_opened("Pi", "add an RSI");
        assert_eq!(opened.line(), "Pi · Opened in a terminal with “add an RSI”");
        for entry in [&sent, &queued, &afresh, &done, &quiet, &opened] {
            assert_eq!(entry.level, Level::Info, "{}", entry.line());
            assert!(!entry.confirms, "no toast for {}", entry.line());
        }

        let failed = dictation_failed("add an RSI", "No default agent", None);
        assert_eq!(failed.level, Level::Error);
        assert!(failed.confirms, "a failure is toasted");
        assert_eq!(failed.detail.as_deref(), Some("“add an RSI”"));
        let failed = dictation_failed("add an RSI", "Claude Code failed", Some("rate limited\n"));
        assert_eq!(failed.detail.as_deref(), Some("“add an RSI”\n\nrate limited"));

        let long = "word ".repeat(40);
        let line = dictation_sent("Claude Code", &long).text;
        assert!(line.chars().count() <= QUOTE + 8 && line.ends_with("…”"));
    }
}
