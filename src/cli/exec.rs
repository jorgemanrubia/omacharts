//! Carrying out a command.
//!
//! One arm per verb in [`super::spec`], and nothing here decides what the
//! surface is — the table does. Adding a command means adding it there and
//! here, and the test at the bottom of `parser` fails if only one of the two
//! happened.
//!
//! Every arm returns text rather than printing, because the same code answers
//! a terminal in this process and a terminal in somebody else's. See
//! [`super::Outcome`].

use serde_json::{json, Value};

use chrono_tz::Tz;
use omacharts_engine::indicators::time::{MAX_ALPHA, MIN_ALPHA};
use omacharts_engine::indicators::{
    bollinger::MAX_DEVIATIONS, Hours, LineStyle, Preset, Stroke, TimeRange, MAX_FILL_ALPHA,
    MAX_OUTLINE_WIDTH, MAX_PANE_SHARE, MIN_FILL_ALPHA, MIN_OUTLINE_WIDTH, MIN_PANE_SHARE,
};
use omacharts_engine::providers;
use omacharts_engine::theme::{
    ColorChoice, PALETTE_NAMES, THEME_QUIET_ID, THEME_MONO_ID, THEME_SOFT_ID,
};
use omacharts_engine::{
    BarStyle, Indicator, IndicatorKind, LinkGroup, Reset, Session, Timeframe,
};

use super::charts::{self, Workspace};
use super::{parser, Caller, Fault, Live, Outcome, EXIT_USAGE};
use crate::chart_defaults::ChartDefaults;
use crate::links::{self, Chart};
use crate::store::{Entry, Section, Store, DEFAULT_WATCHLIST};
use crate::trading::chart_pnl;
use crate::ui::window::{SHOW_DRAWING_TOOLS, SHOW_WATCHLIST};

/// Parse and run.
pub fn dispatch(
    args: &[String],
    store: &Store,
    live: Option<&dyn Live>,
    caller: &dyn Caller,
) -> Outcome {
    // `omacharts watchlist [--refresh]` was the whole command line once, and
    // it is what the bar widget installed on people's desktops still runs on a
    // timer. `watchlist` grew subcommands around it; this keeps the bare form
    // meaning what it has always meant rather than answering a widget with a
    // usage error.
    if args.get(1).map(String::as_str) == Some("watchlist")
        && args.iter().skip(2).all(|arg| arg == "--refresh")
    {
        return Outcome::ok(format!(
            "{}\n",
            super::watchlist_json(store, args.iter().any(|arg| arg == "--refresh"), live)
        ));
    }

    let parsed = match parser::command_for(args).try_get_matches_from(args) {
        Ok(parsed) => parsed,
        // Clap's own rendering, which is where "did you mean" and the usage
        // line come from. A help or version request is a success that happens
        // to arrive as an error.
        Err(error) => {
            let text = error.render().to_string();
            return match error.use_stderr() {
                false => Outcome::ok(text),
                true => Outcome { code: EXIT_USAGE, out: String::new(), err: text },
            };
        }
    };

    let Some((noun, rest)) = parsed.subcommand() else {
        return Outcome::ok(parser::command().render_help().to_string());
    };

    if noun == "help" {
        return help_for(rest.get_many::<String>("COMMAND").map(|c| c.cloned().collect()));
    }
    if noun == "surface" {
        return surface(rest);
    }

    // Bare, a group that has a verb for it answers as that verb: `omacharts
    // links` is `omacharts links list`. See `spec::BARE`.
    if let Some((_, verb)) = super::spec::BARE.iter().find(|(named, _)| *named == noun)
        && rest.subcommand().is_none()
    {
        if super::spec::verb(noun, verb).is_some_and(|spec| spec.workspace)
            && let Some(live) = live
        {
            live.flush_every_workspace();
        }
        return match (noun, *verb) {
            ("links", "list") => match links_list(store, false) {
                Ok(out) => Outcome::ok(out),
                Err(fault) => Outcome::failed(fault),
            },
            ("windows", "list") => match super::windows::run(store, "list", rest, false, live) {
                Ok(out) => Outcome::ok(out),
                Err(fault) => Outcome::failed(fault),
            },
            _ => Outcome::failed(Fault::usage(format!("no such command: {noun}"))),
        };
    }

    // Bare, the feature flags are listed, as `features list` lists them.
    if noun == "features" && rest.subcommand().is_none() {
        return match features_list(store, false) {
            Ok(out) => Outcome::ok(out),
            Err(fault) => Outcome::failed(fault),
        };
    }

    let Some((verb, m)) = rest.subcommand() else {
        return Outcome::ok(parser::command().render_help().to_string());
    };
    let Some(spec) = super::spec::verb(noun, verb) else {
        return Outcome::failed(Fault::usage(format!("no such command: {noun} {verb}")));
    };

    // A command that reads the arrangement has to see what is on screen, not
    // what was saved a moment ago; one that writes it must not be overwritten
    // by the next save. Both are the same hand-off, so both happen here
    // rather than in every arm that could forget.
    if let Some(live) = live.filter(|_| spec.workspace) {
        // What every window holds, for the commands that read or change
        // more than the one they act on.
        match (noun, verb) {
            ("links", _) | ("windows", _) | ("backup", _) => live.flush_every_workspace(),
            _ => live.flush_workspace(),
        }
    }

    let json = flag(m, "json");

    // Nothing to do with the database or the window: these reach into an
    // agent's configuration, and only ever because somebody typed them. See
    // `super::skill` for why that is the whole design.
    //
    // Answered here rather than in the table of arms below because a run over
    // two agents can half work — installed for one, refused for the other —
    // and a `Result<String, Fault>` has nowhere to put both halves.
    if noun == "skill" {
        return super::skill::run(verb, &chosen_agents(m), json);
    }

    let result = match (noun, verb) {
        ("chart" | "template", "indicator") if arg(m, "ACTION").is_some_and(|action| action == "kinds") => {
            Ok(indicator_kinds(json))
        }
        ("symbol", "search") => symbol_search(store, m, json, live),
        ("symbol", "show") => symbol_show(store, m, json, live),
        ("symbol", "refresh") => symbol_refresh(json),
        ("symbol", "reload") => symbol_reload(live),
        ("symbol", "quote") => symbol_quote(store, m, json, live),
        ("chart", "bars") => chart_bars(store, m, json, live),
        ("chart", "values") => chart_values(store, m, json, live),
        ("chart", "stream") => chart_stream(store, m, live, caller),
        ("symbol", "contracts") => symbol_contracts(m, json),

        ("watchlist", "list") => watchlist_list(store, json),
        ("watchlist", "show") => watchlist_show(store, m, json),
        ("watchlist", "create") => watchlist_create(store, m, json),
        ("watchlist", "rename") => watchlist_rename(store, m, json),
        ("watchlist", "delete") => watchlist_delete(store, m, json),
        ("watchlist", "add") => watchlist_add(store, m, json, true, live),
        ("watchlist", "remove") => watchlist_add(store, m, json, false, live),
        ("watchlist", "move") => watchlist_move(store, m, json),
        ("watchlist", "sort") => watchlist_sort(store, m, json),
        ("watchlist", "feed") => Ok(super::watchlist_json(store, flag(m, "refresh"), live)),
        ("watchlist", "export") => watchlist_export(store, m),
        ("watchlist", "import") => watchlist_import(store, m, json, caller),
        ("watchlist", "link") => watchlist_link(store, m, json),
        ("links", "list") => links_list(store, json),
        // They tell the windows themselves, which open, close and retitle
        // as the menu would have them.
        ("windows", _) => return match super::windows::run(store, verb, m, json, live) {
            Ok(out) => Outcome::ok(out),
            Err(fault) => Outcome::failed(fault),
        },

        ("section", "list") => section_list(store, m, json),
        ("section", "create") => section_create(store, m, json),
        ("section", "rename") => section_rename(store, m, json),
        ("section", "delete") => section_delete(store, m, json),
        ("section", "promote") => section_promote(store, m, json),
        ("section", "order") => section_order(store, m, json),

        ("status", "show") => status(store, live.is_some(), json),
        // Before the arm below, which answers out of the stored arrangement.
        // These two cannot: there are no pixels in a saved layout.
        ("chart", "screenshot") => screenshot(live, m, json, false),
        ("chartbook", "screenshot") => screenshot(live, m, json, true),
        ("chart", "crosshair") => crosshair(store, m, json),
        ("chart", "drawing-tools") => drawing_tools(store, m, json, live),
        ("chartbook", "sidebar") => {
            if live.is_none() && !names_a_target(noun, verb, m) {
                return Outcome::failed(Fault::no_window("open chartbook"));
            }
            chartbook_sidebar(store, m, json, live)
        }
        // A range is held by the chart on screen and nowhere else.
        ("chart", "range") => chart_range(live, m),
        ("chart", "measure") => chart_measure(live, m, json),
        ("chart", "zoom") => chart_zoom(live, m, json),
        ("chart", "profile") => chart_profile(live, m, json),
        ("chartbook", _) | ("chart", _) => {
            // "The one I am looking at" needs something to be looking at. The
            // stored arrangement is what the window had when it last closed,
            // and an agent cannot tell that from what is on screen now — so a
            // command with no target is refused rather than answered from it.
            if live.is_none() && !names_a_target(noun, verb, m) {
                return Outcome::failed(Fault::no_window(match noun {
                    "chartbook" => "open chartbook",
                    _ => "focused chart",
                }));
            }
            charts_verb(store, noun, verb, m, json, live)
        }

        ("template", _) => {
            // Made from "the chart I am looking at", which the same rule as
            // the chart verbs keeps from being answered out of storage.
            if verb == "create" && flag(m, "from-chart") && live.is_none() && arg(m, "book").is_none() {
                return Outcome::failed(Fault::no_window("focused chart"));
            }
            let outcome = template_verb(store, verb, m, json);
            // A new name touches no chart, only the header of one showing it,
            // so the window is told that rather than rebuilt.
            if outcome.is_ok()
                && verb == "rename"
                && let Some(live) = live
            {
                live.adopt_header();
            }
            outcome
        }

        ("provider", "list") => provider_list(store, json),
        ("provider", "status") => provider_status(store, live, json),
        ("provider", "login") => provider_login(store, m, json),
        ("provider", "logout") => provider_logout(store, m, json),
        ("provider", "setup") => {
            let outcome = provider_setup(store, m, json);
            if outcome.is_ok()
                && let Some(live) = live
            {
                live.adopt_feed();
            }
            outcome
        }

        ("trading", _) => super::trading::run(store, verb, m, json, live, caller),

        ("config", "list") => config_list(store, json),
        ("config", "get") => config_get(store, m, json),
        ("config", "set") => {
            let was_order = crate::feeds::stored_order(store);
            let outcome = config_set(store, m, json);
            // With no window open, the window it acts on is written down as
            // following the order now stored, and every other window keeps
            // the one it charted from: see `windows::choose_feeds`.
            if outcome.is_ok()
                && live.is_none()
                && required(m, "KEY").is_ok_and(|key| key == crate::feeds::SETTING || key == crate::feeds::ONE_FEED)
            {
                crate::windows::follow_stored_feeds(store, charts::target(store), &was_order);
            }
            // The settings a window acts on the moment they change: the feed,
            // whose charts switch with nothing to restart, and the header,
            // which every chart on screen shows.
            if outcome.is_ok()
                && let Some(live) = live
            {
                match required(m, "KEY") {
                    // Chosen for the window it was typed at, and for new
                    // windows; the others keep what they chart from.
                    Ok(key) if key == crate::feeds::SETTING || key == crate::feeds::ONE_FEED => {
                        live.adopt_feed_order()
                    }
                    // A login changed: which charts it can serve may have
                    // too.
                    Ok(key) if crate::feeds::signs_in_from(key) => live.adopt_feed(),
                    Ok(key) if crate::header::Section::ALL.iter().any(|section| section.setting() == key) => {
                        live.adopt_header()
                    }
                    Ok(key) if key == crate::clock::SETTING_ZONE || key == crate::clock::SETTING_FORMAT => {
                        live.adopt_clock()
                    }
                    Ok(key) if key == crate::zoom::SETTING => live.adopt_zoom(),
                    Ok(key) if key == "timeframes" => live.adopt_timeframes(),
                    // The theme the window wears, and the palette its bars
                    // take from it, changed on screen as Preferences would.
                    Ok(key) if key == crate::theming::SETTING_THEME || key == crate::theming::SETTING_BARS => {
                        live.adopt_theming()
                    }
                    Ok(key) if key == chart_pnl::DISPLAY || key == chart_pnl::R_AMOUNT => live.adopt_pnl(),
                    Ok(key)
                        if key == crate::ui::trading_settings::ORDER_LABELS
                            || key == crate::trading::sizes::SIZE_TEMPLATES =>
                    {
                        live.adopt_trading()
                    }
                    _ => {}
                }
            }
            outcome
        }
        ("config", "bars") => config_bars(store, m, json, live),
        ("config", "themes") => config_themes(store, json),

        ("plugin", "status") => plugin_status(&caller.home(), json),
        ("plugin", "install") => plugin_install(&caller.home(), json),
        ("plugin", "uninstall") => plugin_uninstall(&caller.home(), json),

        ("cache", "status") => cache_status(store, json),
        ("cache", "clear") => cache_clear(store, json),
        ("cache", "limit") => cache_limit(store, m, json),

        ("features", "list") => features_list(store, json),
        ("features", "enable") => features_set(store, m, json, true, live),
        ("features", "disable") => features_set(store, m, json, false, live),

        ("backup", "list") => backup_list(store, json),
        ("backup", "create") => backup_create(store, json),
        ("backup", "restore") => backup_restore(store, m, json, live),

        ("update", "check") => update_now(json, false),
        ("update", "download") => update_now(json, true),
        ("update", "reset") => update_reset(json, flag(m, "all")),

        _ => Err(Fault::usage(format!("no such command: {noun} {verb}"))),
    };

    match result {
        Err(fault) => Outcome::failed(fault),
        Ok(out) => {
            // Only after it worked, and only what it touched. Rebuilding the
            // window because a setting changed would be the kind of thing
            // that is fine with five symbols and stutters with five hundred.
            if let Some(live) = live.filter(|_| spec.writes && !TELL_THE_WINDOW.contains(&(noun, verb))) {
                match spec.workspace {
                    true if ONLY_INDICATORS.contains(&(noun, verb)) => live.adopt_indicators(),
                    // Every window's arrangement was put back.
                    true if (noun, verb) == ("backup", "restore") => live.reload_every_workspace(),
                    true => live.reload_workspace(),
                    false => live.reload_watchlists(),
                }
            }
            Outcome::ok(out)
        }
    }
}

/// The verbs that tell the window what they changed themselves, as a click
/// would, so nothing is rebuilt after them. Putting the sidebar away is one
/// button; rebuilding every chart for it would flicker the whole window.
const TELL_THE_WINDOW: &[(&str, &str)] = &[("chartbook", "sidebar"), ("chart", "drawing-tools")];

/// The verbs that change nothing in the arrangement but indicators, which
/// the window draws again on the charts it already has. Rebuilding every
/// chart for one indicator's colour redrew the whole window, and a colour
/// changed from a terminal should be seen to change the way one changed in
/// the settings is.
const ONLY_INDICATORS: &[(&str, &str)] = &[("chart", "indicator"), ("template", "indicator")];

/// Did the command say which chartbook or chart it meant?
///
/// Verbs that take one as a required argument always have; the rest default
/// to what is on screen, and that default only exists while something is.
fn names_a_target(noun: &str, verb: &str, m: &clap::ArgMatches) -> bool {
    if arg(m, "BOOK").is_some() || arg(m, "book").is_some() {
        return true;
    }
    // Creating one invents its own target, and listing them all needs none.
    // The drawing configurations are about every chart rather than one.
    matches!((noun, verb), ("chartbook", "create") | ("chartbook", "list"))
        // A chartbook template is named on the line; only saving and applying
        // are about a chartbook.
        || (noun == "chartbook"
            && verb == "template"
            && matches!(arg(m, "ACTION").map(String::as_str), Some("list" | "rename" | "delete")))
        || (noun == "chart"
            && verb == "drawing"
            && matches!(
                arg(m, "ACTION").map(String::as_str),
                Some("configs" | "configure" | "reset-configs")
            ))
}

fn help_for(path: Option<Vec<String>>) -> Outcome {
    let mut cmd = parser::command();
    let Some(path) = path.filter(|p| !p.is_empty()) else {
        return Outcome::ok(cmd.render_help().to_string());
    };
    for step in &path {
        let found = cmd.get_subcommands().find(|c| c.get_name() == step).cloned();
        match found {
            Some(next) => cmd = next,
            None => {
                return Outcome::failed(Fault::usage(format!(
                    "no such command: {}; try `omacharts --help`",
                    path.join(" ")
                )))
            }
        }
    }
    Outcome::ok(cmd.render_help().to_string())
}

fn surface(m: &clap::ArgMatches) -> Outcome {
    if let Some(shell) = arg(m, "completions") {
        return Outcome::ok(completions(shell));
    }
    if flag(m, "man") {
        return Outcome::ok(man_page());
    }
    Outcome::ok(format!("{}\n", parser::surface_json()))
}

// -- symbols --------------------------------------------------------------

fn symbol_search(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let query = required(m, "QUERY")?;
    let limit: usize = m
        .get_one::<String>("limit")
        .map(|l| l.parse().unwrap_or(10))
        .unwrap_or(10);
    let index = crate::inventory::everything();
    // A whole formula first, the way the search field offers it.
    let exact = index.spelled(query);
    let found: Vec<&omacharts_engine::Instrument> =
        index.search(query, limit).iter().filter_map(|h| index.get(h.index)).collect();
    // Then a ticker no listing has, when the feed knows it: what the search
    // field offers to look up, looked up, since a command cannot be asked
    // twice. A feed that does not know it adds nothing, and says nothing.
    // Not for a word some name answers to: `nvidia` is a name, and a search
    // for one never waits on the network.
    let asked = match crate::inventory::guess(query) {
        Some(guess)
            if exact.is_none()
                && index.find(&guess.symbol, guess.suffix.as_deref()).is_none()
                && !found.iter().any(|hit| crate::inventory::names_it(&hit.name, query)) =>
        {
            ask_feed(store, &guess, live).ok()
        }
        _ => None,
    };
    let hits: Vec<&omacharts_engine::Instrument> =
        exact.iter().chain(asked.iter()).chain(found).take(limit).collect();
    if hits.is_empty() {
        return Err(Fault::not_found(format!("nothing matches {query:?}")));
    }
    if as_json {
        return Ok(wrap_list("symbols", hits.iter().map(|i| instrument_json(i)).collect()));
    }
    Ok(hits
        .iter()
        .map(|i| {
            format!(
                "{:<10} {:<34} {:<8} {}",
                i.display_symbol(),
                truncate(&i.full_name(), 34),
                i.kind.label(),
                i.exchange_label().unwrap_or("")
            )
            .trim_end()
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

/// `symbol refresh`: the published listings fetched now, in the process it
/// was typed in. `main` then hands `symbol reload` to an open window.
fn symbol_refresh(as_json: bool) -> Result<String, Fault> {
    let fetched = crate::listings::refresh(
        &crate::listings::source(),
        &crate::listings::dir(),
        crate::inventory::compiled(),
    )
    .map_err(|why| Fault::new(super::EXIT_ERROR, format!("{why}; search keeps the listings it had")))?;
    let built = fetched.summary.built.as_deref().unwrap_or("before build dates were recorded");
    said(
        as_json,
        json!({"built": fetched.summary.built, "rows": fetched.summary.rows, "updated": fetched.updated}),
        match fetched.updated {
            true => format!("downloaded the US listings built {built}: {} of them", fetched.summary.rows),
            false => format!("the US listings are current: built {built}, {} of them", fetched.summary.rows),
        },
    )
}

/// `symbol reload`: an open window reads the listings again. Silent, since
/// it is the tail of `symbol refresh`, whose answer — JSON or a line — has
/// already been printed and must stay the only one.
fn symbol_reload(live: Option<&dyn Live>) -> Result<String, Fault> {
    if let Some(live) = live {
        live.reload_listings();
    }
    Ok(String::new())
}

/// Ask the feed about `guess`, a ticker no listing has, and keep what it
/// knows: on disk for every process after this one, and in an open window.
fn ask_feed(
    store: &Store,
    guess: &omacharts_engine::Instrument,
    live: Option<&dyn Live>,
) -> Result<omacharts_engine::Instrument, crate::inventory::NotLookedUp> {
    let found = crate::inventory::look_up(&crate::inventory::look_up_feeds(store), guess)?;
    if let Err(error) = crate::inventory::remember(&found) {
        eprintln!("omacharts: {} not kept for next time: {error}", found.display_symbol());
    }
    if let Some(live) = live {
        live.learned(&found);
    }
    Ok(found)
}

/// The instrument `symbol` names: the inventory's, or for a ticker it does
/// not have, the feed's. A company that listed this morning is charted by
/// the command that names it, not refused until the listings catch up.
fn known_or_asked(
    store: &Store,
    index: &omacharts_engine::SearchIndex,
    symbol: &str,
    suffix: Option<&str>,
    live: Option<&dyn Live>,
) -> Result<omacharts_engine::Instrument, Fault> {
    if let Some(found) = index.resolve(symbol, suffix) {
        return Ok(found);
    }
    let spelled = spell(symbol, suffix);
    let Some(guess) = crate::inventory::guess(&spelled) else {
        return Err(Fault::not_found(format!(
            "no instrument called {spelled}; try `omacharts symbol search {symbol}`"
        )));
    };
    ask_feed(store, &guess, live).map_err(|why| {
        let listings = match why {
            crate::inventory::NotLookedUp::Unknown(_) => "",
            crate::inventory::NotLookedUp::Unanswered(_) => " in the listings",
        };
        Fault::not_found(format!(
            "no instrument called {spelled}{listings} ({}); try `omacharts symbol search {symbol}`",
            why.message()
        ))
    })
}

/// A root's dated contracts as the rule lists them, or as a feed listed
/// them to this process: a command-line process holds no feed session, so
/// it is the rule's listing that answers here.
fn symbol_contracts(m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    use omacharts_engine::contracts;
    let index = crate::inventory::everything();
    let typed = required(m, "ROOT")?.to_uppercase();
    let root = index
        .find(&typed, None)
        .filter(|i| i.kind == omacharts_engine::InstrumentKind::FutureRoot)
        .ok_or_else(|| Fault::not_found(format!("no futures root called {typed}; try `omacharts symbol search {typed}`")))?;
    let listed = contracts::listing(root.root(), contracts::today());
    if as_json {
        let rows: Vec<serde_json::Value> = listed
            .iter()
            .map(|listing| {
                serde_json::json!({
                    "symbol": listing.symbol,
                    "month": listing.month.label(),
                    "expires": listing.expires.to_string(),
                    "rolls": listing.rolls.to_string(),
                    "front": listing.front,
                })
            })
            .collect();
        return Ok(format!("{}\n", serde_json::Value::Array(rows)));
    }
    Ok(listed
        .iter()
        .map(|listing| {
            format!(
                "{:<8}{:<10}expires {}  rolls {}{}",
                listing.symbol,
                listing.month.label(),
                listing.expires,
                listing.rolls,
                if listing.front { "  front" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

fn symbol_show(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let index = crate::inventory::everything();
    let (symbol, suffix) =
        listing(&index, required(m, "SYMBOL")?, arg(m, "SUFFIX").map(|s| s.to_uppercase()));
    let found = known_or_asked(store, &index, &symbol, suffix.as_deref(), live)?;
    let found = &found;
    if as_json {
        return Ok(format!("{}\n", instrument_json(found)));
    }
    Ok(format!(
        "{}\n{}\nkind      {}\nexchange  {}\ncurrency  {}\n",
        found.display_symbol(),
        found.full_name(),
        found.kind.label(),
        found.exchange_label().unwrap_or("unknown"),
        found.currency.as_deref().unwrap_or("unknown"),
    ))
}

/// `symbol quote`: the last price from a chart of it on screen, which is
/// live, else from the cache, which is as last fetched. No feed here gives
/// a bid or an ask, so they are null rather than made up.
fn symbol_quote(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let index = crate::inventory::everything();
    let (symbol, suffix) = listing(
        &index,
        required(m, "SYMBOL")?,
        arg(m, "SUFFIX").map(|s| s.to_uppercase()),
    );
    let found = index.resolve(&symbol, suffix.as_deref()).ok_or_else(|| {
        Fault::not_found(format!(
            "no instrument called {}; try `omacharts symbol search {symbol}`",
            spell(&symbol, suffix.as_deref())
        ))
    })?;
    let feeds = crate::feeds::Feeds::load(store);
    let cached = feeds
        .route(&found)
        .and_then(|(provider, _)| super::quote(store, provider, &found));
    let on_screen = live.and_then(|live| live.chart_price(&found));
    let (last, at, source, places) = match (on_screen, &cached) {
        (Some((last, at, tick)), _) => (last, at, "chart", crate::trading::reading::places(tick)),
        (None, Some(quote)) => (quote.last, quote.as_of, "cache", 2),
        (None, None) => {
            return Err(Fault::not_found(format!(
                "no price for {}: no chart of it is on screen and none has been fetched",
                found.display_symbol()
            )));
        }
    };
    let change = cached
        .as_ref()
        .map(|quote| (quote.change, quote.change_pct));
    let num = |price: f64| crate::trading::reading::num(price, places);
    if as_json {
        return Ok(format!(
            "{}\n",
            json!({
                "symbol": found.display_symbol(),
                "last": crate::trading::reading::price(Some(last), places),
                "bid": null,
                "ask": null,
                "change": change.map(|(change, _)| change),
                "change_pct": change.map(|(_, pct)| pct),
                "as_of": at,
                "source": source,
            })
        ));
    }
    let moved = change
        .map(|(change, pct)| format!(" {change:+.2} ({pct:+.2}%)"))
        .unwrap_or_default();
    Ok(format!(
        "{} {}{moved} ({source})\n",
        found.display_symbol(),
        num(last)
    ))
}

/// The chart `--chart` names in the chartbook `--book` names, on screen.
fn chart_on_screen(store: &Store, m: &clap::ArgMatches) -> Result<u32, Fault> {
    let workspace = Workspace::load(store);
    let at = workspace.resolve(arg(m, "book").map(String::as_str))?;
    if at != workspace.active() {
        return Err(Fault::refused(format!(
            "only the open chartbook's charts hold their bars, and {} is not it; switch to it first",
            workspace.name_of(at)
        )));
    }
    super::charts::resolve_pane(workspace.book(at)?, arg(m, "chart").map(String::as_str))
}

/// What `chart bars` and `chart values` say with no window: the bars and
/// what is computed from them are the window's.
fn no_chart_window() -> Fault {
    Fault::new(
        super::EXIT_NO_WINDOW,
        "no window is open, and a chart's bars and indicators are held by the chart on screen; start Omacharts".into(),
    )
}

/// `chart bars`: the chart's last bars, as it holds them.
fn chart_bars(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let last = match arg(m, "last") {
        None => 20,
        Some(text) => text
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=10_000).contains(n))
            .ok_or_else(|| {
                Fault::usage(format!(
                    "--last is a number of bars from 1 to 10000, not {text:?}"
                ))
            })?,
    };
    let live = live.ok_or_else(no_chart_window)?;
    let chart = chart_on_screen(store, m)?;
    // Each Heikin Ashi candle opens from the one before, so the last few
    // are worked out over as much of the chart as can be read: what the
    // chart draws, to the last decimal it prints.
    let heikin = m.get_flag("heikin-ashi");
    let mut read = live.read_chart(chart, if heikin { 10_000 } else { last })?;
    if heikin {
        let candles = omacharts_engine::heikin_ashi::Candles::of(&read.bars);
        let from = candles.len().saturating_sub(last);
        read.bars = candles.as_slice()[from..].to_vec();
    }
    if as_json {
        let bars: Vec<Value> = read
            .bars
            .iter()
            .map(|bar| crate::trading::reading::bar_json(bar, read.places))
            .collect();
        let mut out = json!({"chart": read.label, "symbol": read.symbol, "resolution": read.timeframe, "fields": ["t", "o", "h", "l", "c", "v"], "bars": bars});
        if heikin {
            out["style"] = json!("heikin-ashi");
        }
        return Ok(format!("{out}\n"));
    }
    Ok(format!(
        "{}\n{}",
        read.label,
        crate::trading::reading::bars_text(&read.bars, read.places, read.intraday, read.zone)
    ))
}

/// `chart values`: each indicator's latest values, and the levels.
/// Which indicators `--indicator`, `--footprint` and `--id` name, and the
/// rows `--row-ticks` asks a footprint for: what `chart values` and
/// `chart stream` read.
fn values_wanted(m: &clap::ArgMatches) -> Result<crate::trading::reading::ValuesAsk, Fault> {
    let mut kinds = Vec::new();
    for text in m.get_many::<String>("indicator").into_iter().flatten() {
        let wanted = text.trim().to_lowercase();
        let kind = IndicatorKind::ALL.into_iter().find(|kind| kind.key() == wanted).ok_or_else(|| {
            Fault::usage(format!("{text:?} is not an indicator; try {}", IndicatorKind::ALL.map(|kind| kind.key()).join(", ")))
        })?;
        if kind == IndicatorKind::SessionTimes {
            return Err(Fault::usage("session_times shades hours and has no values to read".into()));
        }
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    if flag(m, "footprint") && !kinds.contains(&IndicatorKind::Footprint) {
        kinds.push(IndicatorKind::Footprint);
    }
    let mut ids = Vec::new();
    for text in m.get_many::<String>("id").into_iter().flatten() {
        ids.push(text.trim().parse::<u32>().map_err(|_| Fault::usage(format!("{text:?} is not an indicator id")))?);
    }
    let row_ticks = match arg(m, "row-ticks").map(|text| text.trim()) {
        None | Some("auto") => None,
        Some(text) => Some(
            text.parse::<u32>()
                .ok()
                .filter(|n| (1..=omacharts_engine::studies::footprint::MAX_ROW_TICKS).contains(n))
                .ok_or_else(|| Fault::usage(format!("--row-ticks is auto or a number of ticks from 1 to 10000, not {text:?}")))?,
        ),
    };
    Ok(crate::trading::reading::ValuesAsk { pick: None, kinds, ids, row_ticks })
}

/// `chart stream`: see [`crate::trading::reading::StreamAsk`].
fn chart_stream(store: &Store, m: &clap::ArgMatches, live: Option<&dyn Live>, caller: &dyn Caller) -> Result<String, Fault> {
    use std::time::Duration;
    let want = values_wanted(m)?;
    let number = |name: &str, what: &str, low: u64| -> Result<Option<u64>, Fault> {
        arg(m, name)
            .map(|text| {
                text.trim()
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n >= low)
                    .ok_or_else(|| Fault::usage(format!("--{name} is {what}, not {text:?}")))
            })
            .transpose()
    };
    let every = number("every", "a number of milliseconds, 0 for every change", 0)?.unwrap_or(250);
    let count = number("count", "a number of events from 1", 1)?;
    let lasting = number("for", "a number of seconds from 1", 1)?;
    let live = live.ok_or_else(no_chart_window)?;
    let chart = chart_on_screen(store, m)?;
    live.stream_values(crate::trading::reading::StreamAsk {
        chart,
        want,
        every: Duration::from_millis(every),
        count,
        lasting: lasting.map(Duration::from_secs),
        caller: arg(m, "caller").map(|name| name.to_string()),
        sink: caller.sink(),
    })
}

fn chart_values(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    use crate::trading::reading::{self, ValuesAsk};
    use omacharts_chart::BarPick;
    let want = values_wanted(m)?;
    let live = live.ok_or_else(no_chart_window)?;
    let chart = chart_on_screen(store, m)?;
    let zone = live.read_chart(chart, 1)?.zone;
    let pick = match (arg(m, "last"), arg(m, "from"), arg(m, "to"), flag(m, "visible")) {
        (None, None, None, false) => None,
        (None, None, None, true) => Some(BarPick::Visible),
        (Some(text), None, None, false) => Some(BarPick::Last(
            text.trim()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=10_000).contains(n))
                .ok_or_else(|| Fault::usage(format!("--last is a number of bars from 1 to 10000, not {text:?}")))?,
        )),
        (None, Some(from), to, false) => {
            let from = read_when(from, "from", zone)?;
            let to = match to {
                Some(to) => read_when(to, "to", zone)?,
                None => i64::MAX,
            };
            if to <= from {
                return Err(Fault::usage("--to has to be after --from".into()));
            }
            Some(BarPick::Between(from, to))
        }
        (None, None, Some(_), false) => return Err(Fault::usage("--to needs a --from".into())),
        _ => return Err(Fault::usage("say which bars with one of --last, --from (and --to) or --visible".into())),
    };
    let read = live.read_values(chart, &ValuesAsk { pick, ..want })?;
    if as_json {
        let indicators: Vec<Value> = read
            .entries
            .iter()
            .map(|entry| {
                let mut fields = entry.fields.clone();
                if let (Some(footprint), Some(object)) = (&entry.footprint, fields.as_object_mut())
                    && let Value::Object(rows) = reading::footprint_json(footprint, read.places)
                {
                    object.extend(rows);
                }
                fields
            })
            .collect();
        let mut out = json!({"chart": read.label, "symbol": read.symbol, "resolution": read.timeframe, "indicators": indicators});
        if let Some(levels) = &read.levels {
            out["levels"] = levels.json(read.places);
        }
        return Ok(format!("{out}\n"));
    }
    let mut out = format!("{}\n", read.label);
    for entry in &read.entries {
        out.push_str(&reading::entry_text(entry, &read));
    }
    if let Some(levels) = &read.levels {
        out.push_str(&format!("levels {}\n", levels.text(read.places)));
    }
    Ok(out)
}

fn instrument_json(i: &omacharts_engine::Instrument) -> String {
    json!({
        "symbol": i.symbol,
        "suffix": i.suffix,
        "display": i.display_symbol(),
        "name": i.name,
        "local_name": i.local_name,
        "kind": i.kind.label(),
        "exchange": i.exchange_label(),
        "currency": i.currency,
    })
    .to_string()
}

// -- watchlists -----------------------------------------------------------

/// Resolve `a name, or id:N` against the watchlists.
pub(super) fn find_list(store: &Store, selector: &str) -> Result<(i64, String), Fault> {
    let lists = store.watchlists();
    if let Some(rest) = selector.strip_prefix("id:") {
        let id: i64 = rest
            .parse()
            .map_err(|_| Fault::usage(format!("{selector:?} is not a watchlist id")))?;
        return lists
            .iter()
            .find(|(i, _)| *i == id)
            .cloned()
            .ok_or_else(|| Fault::not_found(format!("no watchlist with id {id}")));
    }
    let wanted = selector.to_lowercase();
    let hits: Vec<&(i64, String)> =
        lists.iter().filter(|(_, name)| name.to_lowercase() == wanted).collect();
    match hits.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(Fault::not_found(format!(
            "no watchlist called {selector:?}; try `omacharts watchlist list`"
        ))),
        many => Err(Fault::ambiguous(format!(
            "{} watchlists are called {selector:?}; use {}",
            many.len(),
            many.iter().map(|(i, _)| format!("id:{i}")).collect::<Vec<_>>().join(" or ")
        ))),
    }
}

/// The watchlist a command acts on when none was named.
fn list_or_default(store: &Store, m: &clap::ArgMatches) -> Result<(i64, String), Fault> {
    match arg(m, "LIST") {
        Some(selector) => find_list(store, selector),
        None => find_list(store, &format!("id:{DEFAULT_WATCHLIST}")),
    }
}

/// A link group, as a command spells it: `unlinked`, or 1 to 10.
fn link_group(text: &str) -> Result<LinkGroup, Fault> {
    LinkGroup::from_key(text).ok_or_else(|| {
        Fault::usage(format!(
            "{text:?} is not a link group; use unlinked, or a group from 1 to {}",
            omacharts_engine::link::GROUP_COUNT
        ))
    })
}

/// How a listing names a group: `Group 3`, or `unlinked`.
fn group_label(group: LinkGroup) -> String {
    match group.is_linked() {
        true => group.label(),
        false => "unlinked".to_string(),
    }
}

fn watchlist_sort(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    use crate::ui::watchlist::{store_sort, stored_sort, Column, Sort};
    let (id, name) = find_list(store, required(m, "LIST")?)?;
    let Some(wanted) = arg(m, "COLUMN") else {
        let sort = stored_sort(store, id).map(Sort::key);
        let text = sort.clone().unwrap_or_else(|| "none".to_string());
        return said(as_json, json!({"id": id, "name": name, "sort": sort}), text);
    };
    // `none` is no column, which is the list's own order; the parser has
    // already refused anything that is neither.
    let descending = flag(m, "descending");
    let sort = Column::from_key(wanted).map(|column| Sort { column, descending });
    store_sort(store, id, sort);
    let text = match sort {
        None => format!("{name:?} is in its own order"),
        Some(sort) => format!(
            "{name:?} sorted by {}, {}",
            sort.column.key(),
            if sort.descending { "high to low" } else { "low to high" }
        ),
    };
    said(as_json, json!({"id": id, "name": name, "sort": sort.map(Sort::key)}), text)
}

/// Every watchlist.
fn watchlist_list(store: &Store, as_json: bool) -> Result<String, Fault> {
    let lists = store.watchlists();
    let counted = |id: i64| -> usize {
        store.watchlist_sections(id).iter().map(|s| s.entries.len()).sum()
    };
    if as_json {
        let rows = lists
            .iter()
            .map(|(id, name)| {
                json!({
                    "id": id,
                    "name": name,
                    "symbols": counted(*id),
                    "isDefault": *id == DEFAULT_WATCHLIST,
                    "sort": crate::ui::watchlist::stored_sort(store, *id)
                        .map(crate::ui::watchlist::Sort::key),
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("watchlists", rows));
    }
    Ok(lists
        .iter()
        .map(|(id, name)| {
            let tag = if *id == DEFAULT_WATCHLIST { "(default)" } else { "" };
            format!("{id:<4} {name:<24} {:>4} symbols  {tag}", counted(*id))
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

fn watchlist_show(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (id, name) = list_or_default(store, m)?;
    let sections = store.watchlist_sections(id);
    if as_json {
        return Ok(format!(
            "{}\n",
            json!({ "id": id, "name": name, "sections": sections_json(&sections) })
        ));
    }
    let mut out = format!("{name}\n");
    for section in &sections {
        out.push_str(&format!("\n  {}\n", section_title(section)));
        for entry in &section.entries {
            out.push_str(&format!("    {}\n", spell(&entry.symbol, entry.suffix.as_deref())));
        }
    }
    Ok(out)
}

fn sections_json(sections: &[Section]) -> Value {
    Value::Array(
        sections
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "root": s.root,
                    "collapsed": s.collapsed,
                    "symbols": s.entries.iter().map(|e| json!({
                        "symbol": e.symbol,
                        "suffix": e.suffix,
                        "display": spell(&e.symbol, e.suffix.as_deref()),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// Every watchlist, or the ones named, as a file `watchlist import` reads.
fn watchlist_export(store: &Store, m: &clap::ArgMatches) -> Result<String, Fault> {
    let lists = match m.get_many::<String>("LIST") {
        None => store.watchlists(),
        Some(named) => named.map(|selector| find_list(store, selector)).collect::<Result<_, _>>()?,
    };
    let file = super::transfer::export(store, &lists);
    let text = serde_json::to_string_pretty(&file)
        .map_err(|error| Fault::new(super::EXIT_ERROR, error.to_string()))?;
    Ok(format!("{text}\n"))
}

/// Bring in a file from `watchlist export`, adding what is missing.
fn watchlist_import(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    caller: &dyn Caller,
) -> Result<String, Fault> {
    let file = super::transfer::parse(&caller.read(required(m, "FILE")?)?)?;
    let imported = super::transfer::import(store, &file, flag(m, "replace"))?;
    if as_json {
        let rows = imported
            .iter()
            .map(|done| {
                json!({
                    "name": done.name,
                    "action": done.action.key(),
                    "symbols": done.symbols,
                    "sections": done.sections,
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("watchlists", rows));
    }
    match imported.is_empty() {
        true => Ok("the file holds no watchlists\n".to_string()),
        false => Ok(imported.iter().map(|done| done.describe() + "\n").collect()),
    }
}

fn watchlist_create(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let name = required(m, "NAME")?;
    // Beside the list the chartbook on screen shows, so on its link group,
    // as one made in the rail is.
    let id = store
        .add_watchlist_beside(name, links::rail_list(store))
        .ok_or_else(|| Fault::new(super::EXIT_ERROR, "could not create the watchlist".into()))?;
    let group = store.watchlist_group(id);
    let on = match group.is_linked() {
        true => format!(", linked to {group}"),
        false => String::new(),
    };
    said(
        as_json,
        json!({"id": id, "name": name, "link": group.key()}),
        format!("created watchlist {name:?} (id {id}){on}"),
    )
}

/// Link a watchlist to a group, or to none. Nothing moves: the next click
/// in it is what moves the group.
fn watchlist_link(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (id, name) = find_list(store, required(m, "LIST")?)?;
    let group = link_group(required(m, "GROUP")?)?;
    store.set_watchlist_group(id, group);
    let text = match group.is_linked() {
        true => format!("watchlist {name:?} is linked to {group}; a click in it moves that group's charts"),
        false => format!("watchlist {name:?} is linked to no group; a click in it moves no chart"),
    };
    said(as_json, json!({"id": id, "name": name, "link": group.key()}), text)
}

/// Every link group in use, from the stored arrangement and the watchlists:
/// its colour in the theme in force, what it shows, and its charts, by
/// chartbook and position, and its watchlists.
/// A window, by its id and its title.
type Named = (crate::windows::Id, String);

fn links_list(store: &Store, as_json: bool) -> Result<String, Fault> {
    // Every window's: a group spans them all. Each named by its title once
    // there is more than one to tell apart.
    let mut every: Vec<(crate::windows::Id, String, Workspace)> = crate::windows::entries(store)
        .iter()
        .filter_map(|entry| {
            let id = entry["id"].as_u64()?;
            Some((id, crate::windows::title(entry), Workspace::load_of(store, id)))
        })
        .collect();
    if every.is_empty() {
        let workspace = Workspace::load(store);
        every.push((workspace.window, String::new(), workspace));
    }
    let several = every.len() > 1;
    let lists: Vec<(i64, String, LinkGroup)> =
        store.watchlists().into_iter().map(|(id, name)| (id, name.clone(), store.watchlist_group(id))).collect();
    let groups = links::in_use(
        every.iter().flat_map(|(_, _, workspace)| links::charts(workspace.books()).map(|chart| chart.group())),
        lists.iter().map(|(_, _, group)| *group),
    );
    let theme = crate::theming::Theming::load(store).theme();
    let mut rows = Vec::new();
    let mut text = String::new();
    for group in &groups {
        let charts: Vec<(String, String, Option<Named>)> = every
            .iter()
            .flat_map(|(window, title, workspace)| {
                workspace.books().iter().enumerate().flat_map(move |(at, book)| {
                    let name = workspace.name_of(at);
                    charts::panes(book)
                        .iter()
                        .filter(|pane| pane.group() == *group)
                        .map(|pane| {
                            let id = pane["id"].as_u64().unwrap_or(0) as u32;
                            let at = charts::position_of(book, id).map(|at| format!("pos:{at}")).unwrap_or_default();
                            (name.clone(), at, several.then(|| (*window, title.clone())))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let watchlists: Vec<&str> =
            lists.iter().filter(|(_, _, on)| on == group).map(|(_, name, _)| name.as_str()).collect();
        let shows = every
            .iter()
            .find_map(|(_, _, workspace)| workspace.group_shows(*group, None))
            .map(|(symbol, suffix)| spell(&symbol, suffix.as_deref()));
        let colour = group.colour(&theme).unwrap_or_default();
        rows.push(
            json!({
                "group": group.number(),
                "colour": group.swatch(),
                "hex": colour,
                "symbol": shows,
                "charts": charts
                    .iter()
                    .map(|(book, at, window)| match window {
                        Some((id, title)) => json!({"chartbook": book, "chart": at, "window": {"id": id, "title": title}}),
                        None => json!({"chartbook": book, "chart": at}),
                    })
                    .collect::<Vec<_>>(),
                "watchlists": watchlists,
            })
            .to_string(),
        );
        let charts: Vec<(String, String)> = charts
            .into_iter()
            .map(|(book, at, window)| match window {
                Some((_, title)) => (format!("{book}, window {title}"), at),
                None => (book, at),
            })
            .collect();
        text.push_str(&format!(
            "{group}  {} {colour}  {}\n",
            group.swatch().unwrap_or(""),
            shows.as_deref().unwrap_or("no symbol yet")
        ));
        let mut by_book: Vec<(String, Vec<String>)> = Vec::new();
        for (book, at) in charts {
            match by_book.iter_mut().find(|(named, _)| *named == book) {
                Some((_, ats)) => ats.push(at),
                None => by_book.push((book, vec![at])),
            }
        }
        for (book, ats) in by_book {
            text.push_str(&format!("  {book}: {}\n", ats.join(" ")));
        }
        if !watchlists.is_empty() {
            text.push_str(&format!(
                "  {}: {}\n",
                if watchlists.len() == 1 { "watchlist" } else { "watchlists" },
                watchlists.iter().map(|name| format!("{name:?}")).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    if as_json {
        return Ok(wrap_list("groups", rows));
    }
    Ok(match groups.is_empty() {
        true => "no link groups in use; every chart and watchlist is unlinked\n".to_string(),
        false => text,
    })
}

fn watchlist_rename(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (id, was) = find_list(store, required(m, "LIST")?)?;
    let name = required(m, "NAME")?;
    store.rename_watchlist(id, name);
    said(as_json, json!({"id": id, "name": name}), format!("renamed {was:?} to {name:?}"))
}

fn watchlist_delete(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (id, name) = find_list(store, required(m, "LIST")?)?;
    if id == DEFAULT_WATCHLIST {
        return Err(Fault::refused(format!(
            "{name:?} is the watchlist the bar widget shows and cannot be deleted; rename it instead"
        )));
    }
    store.remove_watchlist(id);
    said(as_json, json!({"id": id, "name": name}), format!("deleted watchlist {name:?}"))
}

/// Add symbols, or take them out. One function because they differ in a verb
/// and nothing else, and two would drift.
fn watchlist_add(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    adding: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let (id, name) = find_list(store, required(m, "LIST")?)?;
    let suffix = arg(m, "suffix").map(|s| s.to_uppercase());
    let symbols: Vec<String> = m
        .get_many::<String>("SYMBOL")
        .map(|given| given.map(|s| s.to_uppercase()).collect())
        .unwrap_or_default();
    if symbols.is_empty() {
        return Err(Fault::usage("name at least one symbol".into()));
    }

    let section = match arg(m, "section") {
        None => store.root_section(id),
        Some(wanted) => find_section(store, id, wanted)?.id,
    };

    let index = crate::inventory::everything();
    let mut done: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for typed in &symbols {
        // Each one on its own, so `2330.TW 6488.TWO` can share a command.
        let (symbol, suffix) = listing(&index, typed, suffix.clone());
        // Taking out what nobody listed needs no feed's word for it; adding
        // a ticker the listings do not have yet asks.
        let known = index.resolve(&symbol, suffix.as_deref()).is_some()
            || (adding && known_or_asked(store, &index, &symbol, suffix.as_deref(), live).is_ok());
        if !known {
            unknown.push(spell(&symbol, suffix.as_deref()));
            continue;
        }
        match adding {
            true => store.add_to_section(section, &symbol, suffix.as_deref()),
            false => store.remove_from_section(section, &symbol, suffix.as_deref()),
        }
        done.push(spell(&symbol, suffix.as_deref()));
    }

    if done.is_empty() {
        return Err(Fault::not_found(format!(
            "none of those are instruments this knows: {}",
            unknown.join(", ")
        )));
    }
    let verb = if adding { "added" } else { "removed" };
    let preposition = if adding { "to" } else { "from" };
    let mut text = format!("{verb} {} {preposition} {name:?}: {}", done.len(), done.join(" "));
    if !unknown.is_empty() {
        text.push_str(&format!("\nskipped, not instruments: {}", unknown.join(" ")));
    }
    said(
        as_json,
        json!({"watchlist": name, "changed": done, "skipped": unknown}),
        text,
    )
}

/// Move one symbol: into another section, to another place in the one it is
/// in, or both at once.
///
/// What dragging a row in the rail does. The drag knows which copy of the
/// symbol was picked up because the pointer was on it; a command has no
/// pointer, which is the only thing `--from` is for — the same symbol sitting
/// in two sections of one watchlist.
fn watchlist_move(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (list, name) = find_list(store, required(m, "LIST")?)?;
    let moving = Entry {
        symbol: required(m, "SYMBOL")?.to_uppercase(),
        suffix: arg(m, "suffix").map(|s| s.to_uppercase()),
    };
    let shown = spell(&moving.symbol, moving.suffix.as_deref());

    let from = match arg(m, "from") {
        Some(wanted) => find_section(store, list, wanted)?,
        None => holder_of(store, list, &moving, &name, &shown)?,
    };
    if !from.entries.contains(&moving) {
        return Err(Fault::not_found(format!(
            "{shown} is not in {}",
            section_title(&from)
        )));
    }

    let to = match arg(m, "section") {
        Some(wanted) => find_section(store, list, wanted)?,
        None => from.clone(),
    };
    let before = match arg(m, "before") {
        None => None,
        Some(wanted) => Some(landing_before(&to, &wanted.to_uppercase(), &moving)?),
    };
    if to.id == from.id && before.is_none() {
        return Err(Fault::usage(
            "nowhere to move it to: name a --section, a --before, or both".into(),
        ));
    }

    store.move_entry_to_section(from.id, to.id, &moving, before.as_ref());

    let landed = match &before {
        Some(before) => {
            format!("in front of {}", spell(&before.symbol, before.suffix.as_deref()))
        }
        None => "at the end".to_string(),
    };
    let text = match from.id == to.id {
        true => format!("moved {shown} in {} of {name:?}, {landed}", section_title(&to)),
        false => format!(
            "moved {shown} from {} to {} in {name:?}, {landed}",
            section_title(&from),
            section_title(&to)
        ),
    };
    said(
        as_json,
        json!({
            "watchlist": name,
            "symbol": shown,
            "from": {"id": from.id, "name": from.name},
            "to": {"id": to.id, "name": to.name},
            "before": before.map(|b| spell(&b.symbol, b.suffix.as_deref())),
        }),
        text,
    )
}

/// The section a symbol is in, when the command did not say.
///
/// One watchlist can hold the same symbol in two sections, and there is no
/// pointer here to say which one was meant — so that is refused rather than
/// resolved by taking the first and moving a symbol the caller was not
/// looking at.
fn holder_of(
    store: &Store,
    list: i64,
    moving: &Entry,
    name: &str,
    shown: &str,
) -> Result<Section, Fault> {
    let holding: Vec<Section> = all_sections(store, list)
        .into_iter()
        .filter(|section| section.entries.contains(moving))
        .collect();
    match holding.as_slice() {
        [_] => Ok(holding.into_iter().next().expect("one")),
        [] => Err(Fault::not_found(format!("{shown} is not in {name:?}"))),
        // Each alternative repeats the flag, so one of them can be pasted
        // straight back onto the line that failed.
        many => Err(Fault::ambiguous(format!(
            "{shown} is in {} sections of {name:?}; say which with --from {}",
            many.len(),
            many.iter().map(|s| format!("id:{}", s.id)).collect::<Vec<_>>().join(" or --from ")
        ))),
    }
}

/// The entry a move lands in front of.
///
/// Named by symbol alone, without its venue suffix, because the symbol being
/// moved already carries `--suffix` and asking for a second one to point at a
/// neighbour is a flag nobody would guess.
fn landing_before(to: &Section, wanted: &str, moving: &Entry) -> Result<Entry, Fault> {
    if wanted == moving.symbol {
        return Err(Fault::usage(format!(
            "{} cannot land in front of itself",
            spell(&moving.symbol, moving.suffix.as_deref())
        )));
    }
    to.entries
        .iter()
        .find(|entry| entry.symbol == wanted)
        .cloned()
        .ok_or_else(|| Fault::not_found(format!("{wanted} is not in {}", section_title(to))))
}

// -- sections -------------------------------------------------------------

/// Every section of a watchlist, the nameless root included even when it is
/// empty.
///
/// `watchlist_sections` leaves an empty root out because the rail has nothing
/// to draw for it. A command does have something to do with it: `id:N` is the
/// only way to name the root, and a symbol has to be able to move back out of
/// a section into one that is currently empty.
fn all_sections(store: &Store, list: i64) -> Vec<Section> {
    let mut sections = store.watchlist_sections(list);
    if !sections.iter().any(|section| section.root) {
        sections.insert(
            0,
            Section {
                id: store.root_section(list),
                name: String::new(),
                collapsed: false,
                root: true,
                entries: Vec::new(),
            },
        );
    }
    sections
}

/// What a section is called where somebody reads it. The root has no name to
/// print, and an empty string in the middle of a sentence reads as a bug.
fn section_title(section: &Section) -> &str {
    match section.root {
        true => "(no section)",
        false => &section.name,
    }
}

fn find_section(store: &Store, list: i64, selector: &str) -> Result<Section, Fault> {
    let sections = all_sections(store, list);
    if let Some(rest) = selector.strip_prefix("id:") {
        let id: i64 = rest
            .parse()
            .map_err(|_| Fault::usage(format!("{selector:?} is not a section id")))?;
        return sections
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| Fault::not_found(format!("no section with id {id}")));
    }
    let wanted = selector.to_lowercase();
    let hits: Vec<Section> =
        sections.into_iter().filter(|s| s.name.to_lowercase() == wanted).collect();
    match hits.len() {
        1 => Ok(hits.into_iter().next().expect("one")),
        0 => Err(Fault::not_found(format!("no section called {selector:?}"))),
        n => Err(Fault::ambiguous(format!(
            "{n} sections are called {selector:?}; use {}",
            hits.iter().map(|s| format!("id:{}", s.id)).collect::<Vec<_>>().join(" or ")
        ))),
    }
}

fn section_list(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (id, name) = list_or_default(store, m)?;
    let sections = store.watchlist_sections(id);
    if as_json {
        return Ok(format!("{}\n", json!({"watchlist": name, "sections": sections_json(&sections)})));
    }
    Ok(sections
        .iter()
        .map(|s| {
            format!("{:<5} {:<24} {:>3} symbols", s.id, section_title(s), s.entries.len())
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

fn section_create(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (list, list_name) = find_list(store, required(m, "LIST")?)?;
    let name = required(m, "NAME")?;
    let id = store
        .add_section(list, name)
        .ok_or_else(|| Fault::new(super::EXIT_ERROR, "could not create the section".into()))?;
    said(
        as_json,
        json!({"id": id, "name": name, "watchlist": list_name}),
        format!("created section {name:?} in {list_name:?}"),
    )
}

fn section_rename(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (list, _) = find_list(store, required(m, "LIST")?)?;
    let section = find_section(store, list, required(m, "SECTION")?)?;
    let name = required(m, "NAME")?;
    store.rename_section(section.id, name);
    said(
        as_json,
        json!({"id": section.id, "name": name}),
        format!("renamed section {:?} to {name:?}", section.name),
    )
}

fn section_delete(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (list, _) = find_list(store, required(m, "LIST")?)?;
    let section = find_section(store, list, required(m, "SECTION")?)?;
    if section.root {
        return Err(Fault::refused(
            "that is where symbols outside a section live, and cannot be removed".into(),
        ));
    }
    store.remove_section(section.id);
    said(
        as_json,
        json!({"id": section.id, "name": section.name, "symbols": section.entries.len()}),
        format!("deleted section {:?} and its {} symbols", section.name, section.entries.len()),
    )
}

/// Turn a section into a watchlist of its own.
///
/// The symbols are copied across before the section goes, so a run that dies
/// in the middle leaves them in both places and never in neither.
fn section_promote(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (list, _) = find_list(store, required(m, "LIST")?)?;
    let section = find_section(store, list, required(m, "SECTION")?)?;
    if section.root {
        return Err(Fault::refused(
            "symbols outside a section have no name to give a watchlist".into(),
        ));
    }
    let id = store.add_watchlist_beside(&section.name, list).ok_or_else(|| {
        Fault::new(super::EXIT_ERROR, "could not create the watchlist".into())
    })?;
    let root = store.root_section(id);
    for entry in &section.entries {
        store.add_to_section(root, &entry.symbol, entry.suffix.as_deref());
    }
    store.remove_section(section.id);
    said(
        as_json,
        json!({"id": id, "name": section.name, "symbols": section.entries.len()}),
        format!(
            "turned section {:?} into a watchlist with its {} symbols",
            section.name,
            section.entries.len()
        ),
    )
}

/// Put a watchlist's sections in the order given.
///
/// Sections left out keep the order they had, behind the ones named, so "put
/// Energy first" is one section long rather than the whole list spelled out.
///
/// The symbols come with their section rather than being moved: they are
/// positioned inside it, which is what makes it impossible for two sections'
/// symbols to end up interleaved however the sections are shuffled.
fn section_order(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let (list, name) = find_list(store, required(m, "LIST")?)?;
    let wanted: Vec<String> =
        m.get_many::<String>("SECTION").map(|given| given.cloned().collect()).unwrap_or_default();
    if wanted.is_empty() {
        return Err(Fault::usage("name at least one section".into()));
    }

    let mut ordered: Vec<i64> = Vec::new();
    for selector in &wanted {
        let section = find_section(store, list, selector)?;
        if section.root {
            return Err(Fault::refused(
                "symbols outside a section are always first and cannot be ordered".into(),
            ));
        }
        if ordered.contains(&section.id) {
            return Err(Fault::usage(format!("{selector:?} is named twice")));
        }
        ordered.push(section.id);
    }
    // Positions are written straight from this list, so it has to be the whole
    // order: a section left out would keep a position one of these has taken.
    for id in store.section_order(list) {
        if !ordered.contains(&id) {
            ordered.push(id);
        }
    }
    store.reorder_sections(list, &ordered);

    let sections = store.watchlist_sections(list);
    let named: Vec<&Section> = sections.iter().filter(|section| !section.root).collect();
    said(
        as_json,
        json!({
            "watchlist": name,
            "sections": named
                .iter()
                .map(|s| json!({"id": s.id, "name": s.name}))
                .collect::<Vec<_>>(),
        }),
        format!(
            "sections of {name:?}: {}",
            named.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
        ),
    )
}

// -- chartbooks and charts ------------------------------------------------

/// A picture of what is on screen, written to a file and never to a dialog.
///
/// A command has to be able to run in a script and in an agent, so this reaches
/// the writing path directly rather than the one the keyboard uses: the
/// "save automatically" setting is not consulted here, and the file chooser it
/// can open is not reachable from this call at all.
fn screenshot(
    live: Option<&dyn Live>,
    m: &clap::ArgMatches,
    as_json: bool,
    whole_book: bool,
) -> Result<String, Fault> {
    let live = live.ok_or_else(|| {
        Fault::new(
            crate::cli::EXIT_NO_WINDOW,
            format!(
                "no window is open, and a screenshot is of what is on screen; \
                 start Omacharts, then take a picture of {}",
                if whole_book { "its chartbook" } else { "its chart" }
            ),
        )
    })?;
    let into = arg(m, "output").map(std::path::PathBuf::from);
    let clipboard = flag(m, "clipboard");
    let (of, path) = live.screenshot(whole_book, into.as_deref(), clipboard)?;
    Ok(match as_json {
        true => format!(
            "{}\n",
            json!({ "of": of, "path": path.display().to_string(), "clipboard": clipboard })
        ),
        false if clipboard => format!("saved {of} to {}, and copied it\n", path.display()),
        false => format!("saved {of} to {}\n", path.display()),
    })
}

/// Lay the focused chart across a stretch of the calendar.
fn chart_range(live: Option<&dyn Live>, m: &clap::ArgMatches) -> Result<String, Fault> {
    let text = required(m, "RANGE")?;
    let range = omacharts_engine::Range::parse(text)
        .ok_or_else(|| Fault::usage(format!("{text} is not a date, span or custom range; try oct 22, ytd or 2025:")))?;
    let today = chrono::Local::now().date_naive();
    if !range.holds_days(today) {
        // Still to come, or ends before it starts: either way nothing to show.
        let why = match range.start(today) {
            Some(start) if start > today => format!("{text} is in the future, with no days up to today"),
            _ => format!("{text} holds no days up to today"),
        };
        return Err(Fault::usage(why));
    }
    let resolution = match m.get_one::<String>("resolution") {
        None => None,
        Some(text) => Some(
            Timeframe::parse(text)
                .ok_or_else(|| Fault::usage(format!("{text} is not a resolution; try 5m, 1h, 1D or 1W")))?,
        ),
    };
    // How many bars of volume or range a span of days makes nobody knows:
    // a range is shown at a resolution of time.
    if let Some(built) = resolution.filter(|resolution| resolution.is_built()) {
        return Err(Fault::usage(format!(
            "{} is a {} resolution; a range of days is shown at one of time, such as 5m, 1h or 1D",
            built.key(),
            built.kind().label().to_lowercase()
        )));
    }
    let live = live.ok_or_else(|| {
        Fault::new(
            crate::cli::EXIT_NO_WINDOW,
            "no window is open, and chart range acts on the chart on screen; start Omacharts, then run it again".into(),
        )
    })?;
    Ok(format!("{}\n", live.show_range(range, resolution)?))
}

fn charts_verb(
    store: &Store,
    noun: &str,
    verb: &str,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let mut workspace = Workspace::load(store);
    let selector = arg(m, "BOOK").or_else(|| arg(m, "book"));

    let text = match (noun, verb) {
        ("chartbook", "list") => {
            let rows: Vec<String> = (0..workspace.books().len())
                .map(|i| {
                    let book = &workspace.books()[i];
                    json!({
                        "id": i,
                        "name": workspace.name_of(i),
                        "charts": charts::panes(book).len(),
                        "watchlist": book["watchlist"],
                        "sidebar": sidebar_of(store, book),
                        "active": i == workspace.active(),
                    })
                    .to_string()
                })
                .collect();
            if !as_json && workspace.books().is_empty() {
                return Ok("no chartbooks yet; open the app once, or create one\n".to_string());
            }
            return Ok(match as_json {
                true => wrap_list("chartbooks", rows),
                false => (0..workspace.books().len())
                    .map(|i| {
                        format!(
                            "{}{:<4} {:<24} {:>2} charts  {}",
                            if i == workspace.active() { "* " } else { "  " },
                            format!("id:{i}"),
                            workspace.name_of(i),
                            charts::panes(&workspace.books()[i]).len(),
                            rail_label(store, &workspace.books()[i]),
                        )
                        .trim_end()
                        .to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n",
            });
        }
        ("chartbook", "show") | ("chart", "list") => {
            let at = workspace.resolve(selector.map(String::as_str))?;
            let book = workspace.book(at)?;
            let rows: Vec<String> = charts::panes(book).iter().map(pane_json).collect();
            return Ok(match as_json {
                true => format!(
                    "{{\"chartbook\":{},\"watchlist\":{},\"sidebar\":{},\"charts\":[{}]}}\n",
                    super::json_string(&workspace.name_of(at)),
                    book["watchlist"],
                    sidebar_of(store, book),
                    rows.join(",")
                ),
                false => {
                    let focused = book["focused"].as_u64().unwrap_or(0);
                    // Which list a book shows and which group a chart is in
                    // are half of what either one is for, so they belong in
                    // the listing a person reads and not only in the JSON.
                    let shows = rail_label(store, book);
                    let mut out = match shows.is_empty() {
                        true => workspace.name_of(at),
                        false => format!("{} — {shows}", workspace.name_of(at)),
                    };
                    out.push('\n');
                    for pane in charts::panes(book) {
                        let id = pane["id"].as_u64().unwrap_or(0);
                        // Its title last, quoted: it is the one column that
                        // may have spaces in it.
                        let title = pane["title"]
                            .as_str()
                            .filter(|title| !title.is_empty())
                            .map(|title| format!("{title:?}"))
                            .unwrap_or_default();
                        out.push_str(
                            format!(
                                "{} {:<4} {:<12} {:<6} {:<8} {:<8} {}\n",
                                if id == focused { "*" } else { " " },
                                id,
                                spell(
                                    pane["symbol"].as_str().unwrap_or("?"),
                                    pane["suffix"].as_str()
                                ),
                                pane["timeframe"].as_str().unwrap_or(""),
                                shown_style(pane),
                                group_label(pane.group()),
                                title,
                            )
                            .trim_end(),
                        );
                        out.push('\n');
                    }
                    out
                }
            });
        }
        ("chartbook", "create") => {
            let name = required(m, "NAME")?;
            let symbol = m
                .get_one::<String>("symbol")
                .map(|s| s.to_uppercase())
                .unwrap_or_else(|| "SPY".to_string());
            let watchlist = match arg(m, "watchlist") {
                Some(selector) => {
                    let (id, name) = find_list(store, selector)?;
                    // The book being made is not in the list yet, so nothing
                    // is excepted: any book holding this list is another one.
                    if let Some(holder) = book_using(&workspace, usize::MAX, id) {
                        return Err(Fault::refused(format!(
                            "chartbook {holder:?} already shows {name:?}; a watchlist belongs to one"
                        )));
                    }
                    Some(id)
                }
                None => None,
            };
            let id = workspace.next_pane();
            let template = arg(m, "template").map(|t| find_book_template(store, t)).transpose()?;
            let mut book = json!({
                "name": name,
                "layout": {"leaf": id},
                "focused": id,
                "panes": [fresh_pane(store, id, &symbol)],
                "watchlist": watchlist,
            });
            // Its chart is a new chart, on the group of the list beside it,
            // showing what that group shows. Given a symbol the group is not
            // showing, it starts on none instead: a new chartbook asked for
            // with its own symbol is not a request to move every chart in
            // the group, wherever they are.
            let mut group = links::list_group(store, &book);
            let shows = workspace.group_shows(group, None);
            let mut symbol = symbol;
            let mut on = String::new();
            if let Some(chart) = book["panes"].get_mut(0) {
                match (m.get_one::<String>("symbol"), &shows) {
                    (Some(_), Some((shown, suffix))) if spell(shown, suffix.as_deref()) != symbol => {
                        on = format!(", unlinked: {group} shows {}", spell(shown, suffix.as_deref()));
                        group = LinkGroup::Unlinked;
                    }
                    (None, Some((shown, suffix))) => {
                        Chart::take(chart, shown, suffix.as_deref());
                        symbol = spell(shown, suffix.as_deref());
                    }
                    _ => {}
                }
                links::set_group(chart, group);
                if group.is_linked() {
                    on = format!(", on {group}");
                }
            }
            // Built from its one chart, as taking the template would be.
            if let Some(template) = &template {
                let charts = crate::templates::all(store);
                let mut next = id + 1;
                let shows = workspace.group_shows(group, None);
                if !crate::book_templates::apply(&mut book, &template.shape, &charts, &mut next, None, group, shows.as_ref()) {
                    return Err(Fault::new(
                        super::EXIT_ERROR,
                        format!("chartbook template {:?} is not an arrangement", template.name),
                    ));
                }
                crate::book_templates::set_link(&mut book, Some(template.id));
            }
            let at = workspace.push(book);
            if flag(m, "switch") {
                workspace.set_active(at);
            }
            match template {
                Some(template) => format!(
                    "created chartbook {name:?} (id:{at}) showing {symbol}{on}, on chartbook template {:?}: {}",
                    template.name,
                    charts_counted(template.shape.panes.len())
                ),
                None => format!("created chartbook {name:?} (id:{at}) showing {symbol}{on}"),
            }
        }
        ("chartbook", "rename") => {
            let at = workspace.find(required(m, "BOOK")?)?;
            let was = workspace.name_of(at);
            let name = required(m, "NAME")?;
            workspace.book_mut(at)?["name"] = json!(name);
            format!("renamed chartbook {was:?} to {name:?}")
        }
        ("chartbook", "delete") => {
            let at = workspace.find(required(m, "BOOK")?)?;
            if workspace.books().len() < 2 {
                return Err(Fault::refused(
                    "this is the only chartbook; there has to be one".into(),
                ));
            }
            let name = workspace.name_of(at);
            let charts = charts::panes(workspace.book(at)?).len();
            workspace.remove(at);
            format!("deleted chartbook {name:?} and its {charts} charts")
        }
        ("chartbook", "switch") => {
            let at = workspace.find(required(m, "BOOK")?)?;
            workspace.set_active(at);
            format!("switched to chartbook {:?}", workspace.name_of(at))
        }
        ("chartbook", "link") => {
            let at = workspace.resolve(selector.map(String::as_str))?;
            let group = link_group(required(m, "GROUP")?)?;
            let name = workspace.name_of(at);
            // A group with charts anywhere brings them all to its symbol;
            // one with none takes the focused chart's, the chart joining it.
            let book = workspace.book(at)?.clone();
            let focused = book["focused"].as_u64();
            let shows = workspace.group_shows(group, None).or_else(|| {
                charts::panes(&book).iter().find(|pane| pane["id"].as_u64() == focused).and_then(|pane| pane.showing())
            });
            let target = workspace.book_mut(at)?;
            for pane in charts::panes_mut(target)? {
                links::set_group(pane, group);
                if let Some((symbol, suffix)) = shows.as_ref().filter(|_| group.is_linked()) {
                    Chart::take(pane, symbol, suffix.as_deref());
                }
            }
            match (group.is_linked(), &shows) {
                (false, _) => format!("unlinked every chart in {name:?}"),
                (true, Some((symbol, suffix))) => {
                    format!("linked every chart in {name:?} to {group}, showing {}", spell(symbol, suffix.as_deref()))
                }
                (true, None) => format!("linked every chart in {name:?} to {group}"),
            }
        }
        ("chartbook", "watchlist") => {
            let at = workspace.find(required(m, "BOOK")?)?;
            let (id, name) = find_list(store, required(m, "LIST")?)?;
            if let Some(holder) = book_using(&workspace, at, id) {
                return Err(Fault::refused(format!(
                    "chartbook {holder:?} already shows {name:?}; a watchlist belongs to one"
                )));
            }
            workspace.book_mut(at)?["watchlist"] = json!(id);
            format!("chartbook {:?} now shows watchlist {name:?}", workspace.name_of(at))
        }
        ("chartbook", "duplicate") => {
            let at = workspace.resolve(selector.map(String::as_str))?;
            let was = workspace.name_of(at);
            let name = match arg(m, "name") {
                Some(name) => name.trim().to_string(),
                None => format!("{was} copy"),
            };
            if name.is_empty() {
                return Err(Fault::usage("a chartbook needs a name".into()));
            }
            let mut copy = workspace.book(at)?.clone();
            let mut next = workspace.next_pane();
            let mut ids = std::collections::HashMap::new();
            for pane in charts::panes_mut(&mut copy)? {
                let Some(old) = pane["id"].as_u64() else { continue };
                ids.insert(old as u32, next);
                pane["id"] = json!(next);
                // Its own name among the drawings: see `charts::copy_pane`.
                pane["drawing_uid"] = json!(gtk::glib::uuid_string_random().to_string());
                next += 1;
            }
            let renamed = |id: &Value| {
                id.as_u64().and_then(|id| ids.get(&(id as u32))).map_or(Value::Null, |id| json!(id))
            };
            copy["layout"] = charts::relabel(&copy["layout"], &ids);
            copy["focused"] = renamed(&copy["focused"]);
            copy["maximized"] = renamed(&copy["maximized"]);
            copy["name"] = json!(name);
            // A watchlist is one chartbook's.
            if copy["watchlist"].as_i64().is_some_and(|list| list != DEFAULT_WATCHLIST) {
                copy["watchlist"] = json!(DEFAULT_WATCHLIST);
            }
            let placed = workspace.insert(at + 1, copy);
            if flag(m, "switch") {
                workspace.set_active(placed);
            }
            format!("duplicated chartbook {was:?} as {name:?} (id:{placed})")
        }
        ("chartbook", "template") => {
            return book_template_verb(store, m, as_json, &mut workspace, selector.map(String::as_str));
        }
        ("chart", _) => return chart_verb(store, verb, m, as_json, &mut workspace, live),
        _ => return Err(Fault::usage(format!("no such command: {noun} {verb}"))),
    };

    workspace.save(store);
    said(as_json, json!({"message": text}), text)
}

/// Merge or split a volume or market profile on the chart on screen, or
/// expand or collapse a market profile.
fn chart_profile(
    live: Option<&dyn Live>,
    m: &clap::ArgMatches,
    as_json: bool,
) -> Result<String, Fault> {
    let live = live.ok_or_else(|| Fault::no_window("focused chart"))?;
    let id = match arg(m, "id") {
        None => None,
        Some(text) => Some(text.parse::<u32>().map_err(|_| Fault::usage(format!("{text:?} is not an indicator id")))?),
    };
    let merge = match required(m, "ACTION")?.as_str() {
        "list" => {
            let detail = Detail { rows: flag(m, "rows"), nodes: flag(m, "nodes"), last: flag(m, "last"), tpos: flag(m, "tpos") };
            return list_profiles(live, id, flag(m, "on-screen"), detail, as_json);
        }
        "merge" => true,
        "split" => false,
        expand @ ("expand" | "collapse") => {
            let expand = expand == "expand";
            let Some(when) = arg(m, "at") else {
                return Err(Fault::usage(
                    "say which profile with --at, a moment inside it".into(),
                ));
            };
            let ts = read_when(when, "at", live.measurement_zone())?;
            let chart = live.expand_profile(id, ts, expand)?;
            let (done, action) = match expand {
                true => ("expanded the market profile", "expand"),
                false => ("collapsed the market profile", "collapse"),
            };
            return said(
                as_json,
                json!({"chart": chart, "action": action, "at": ts}),
                format!("{done} on {chart}"),
            );
        }
        other => {
            return Err(Fault::usage(format!(
                "{other:?} is not list, merge, split, expand or collapse"
            )));
        }
    };
    let Some(when) = arg(m, "at") else {
        return Err(Fault::usage("say which profile with --at, a moment inside it".into()));
    };
    let ts = read_when(when, "at", live.measurement_zone())?;
    let chart = live.profile(id, ts, merge)?;
    let done = if merge { "merged the profile into the one before it" } else { "split the composite profile" };
    let action = if merge { "merge" } else { "split" };
    said(as_json, json!({"chart": chart, "action": action, "at": ts}), format!("{done} on {chart}"))
}

/// What `chart profile list` adds to each profile beyond its levels, and
/// whether it keeps only the newest.
#[derive(Clone, Copy, Default)]
struct Detail {
    rows: bool,
    nodes: bool,
    last: bool,
    /// A market profile's TPO periods, and the letters in each row.
    tpos: bool,
}

/// The profiles a chart draws, as numbers a script can compare: where each
/// begins and ends, the periods in it, its point of control and value area;
/// and on request its rows, and the high- and low-volume nodes in them.
fn list_profiles(live: &dyn Live, id: Option<u32>, visible: bool, detail: Detail, as_json: bool) -> Result<String, Fault> {
    let zone = live.measurement_zone();
    let listing = live.profile_listing(id)?;
    let chart = &listing.chart;
    let day = |ts: i64| {
        chrono::DateTime::from_timestamp(ts, 0)
            .map(|at| at.with_timezone(&zone).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    let mut shown: Vec<_> = listing.profiles.iter().filter(|l| (!visible || l.visible) && !l.profile.rows.is_empty()).collect();
    if detail.last {
        shown = shown.split_off(shown.len().saturating_sub(1));
    }
    if as_json {
        let rows: Vec<Value> = shown
            .iter()
            .map(|listed| {
                let p = &listed.profile;
                let (low, high) = p.value_area_bounds();
                let mut row = json!({
                    "start": p.start_ts,
                    "end": p.end_ts,
                    "start_text": day(p.start_ts),
                    "end_text": day(p.end_ts),
                    "periods": p.parts,
                    "composite": p.is_composite(),
                    "poc": p.poc_price(),
                    "value_area_low": low,
                    "value_area_high": high,
                    "volume": p.total_volume,
                    "visible": listed.visible,
                });
                if let Some(fields) = row.as_object_mut() {
                    fields.extend(profile_detail_json(p, detail));
                    if let Some(tpo) = &listed.tpo {
                        fields.extend(tpo_json(p, tpo, detail));
                    }
                    if !listed.paired.is_empty() {
                        let paired: Vec<Value> =
                            listed.paired.iter().map(|(indicator, start)| json!({"indicator": indicator, "start": start})).collect();
                        fields.insert("paired_with".into(), Value::Array(paired));
                    }
                }
                row
            })
            .collect();
        let mut out = json!({"chart": chart, "profiles": rows});
        if let (Some(fields), Some(indicator)) = (out.as_object_mut(), listing.indicator) {
            fields.insert("indicator".into(), json!(indicator));
            let kind = if listing.market.is_some() { "market_profile" } else { "volume_profile" };
            fields.insert("kind".into(), json!(kind));
            if let Some(minutes) = listing.market {
                fields.insert("tpo_minutes".into(), json!(minutes));
            }
            fields.insert("paired_with".into(), json!(listing.partners));
        }
        return Ok(format!("{out}\n"));
    }
    let mut out = format!("{} profiles on {chart}\n", shown.len());
    for listed in shown {
        let p = &listed.profile;
        let (poc, low, high) = match &listed.tpo {
            Some(tpo) => market_levels(p, tpo.market.tick_size),
            None => {
                let (low, high) = p.value_area_bounds();
                (p.poc_price(), low, high)
            }
        };
        let places = listed.tpo.as_ref().map_or(profile_places(p), |tpo| {
            crate::trading::reading::places(Some(tpo.market.tick_size)).min(6).max(profile_places(p))
        });
        // To the tick and in full, as the point of control and value
        // area beside them.
        let n = |price: f64| format!("{price:.places$}");
        out.push_str(&format!(
            "{}  {} → {}  POC {:.2}  VA {:.2}–{:.2}{}{}\n",
            if listed.visible { "●" } else { "○" },
            day(p.start_ts),
            day(p.end_ts),
            poc,
            low,
            high,
            if p.is_composite() { format!("  composite of {}", p.parts.len()) } else { String::new() },
            match &listed.tpo {
                Some(tpo) => format!(
                    "  open {} close {}{}",
                    n(tpo.open),
                    n(tpo.close),
                    if tpo.expanded { "  expanded" } else { "" }
                ),
                None => String::new(),
            },
        ));
        out.push_str(&profile_detail_text(p, detail));
        if let (Some(tpo), true) = (&listed.tpo, detail.tpos) {
            for period in &tpo.periods {
                out.push_str(&format!(
                    "   {} {} → {}  {}–{}\n",
                    period.letter,
                    day(period.start),
                    day(period.end),
                    n(period.low),
                    n(period.high)
                ));
            }
            for (at, row) in p.rows.iter().enumerate() {
                let letters: String = tpo.market.letters_of(at).iter().map(|l| omacharts_engine::indicators::market::letter(*l)).collect();
                out.push_str(&format!("   {} {}\n", n(row.low + tpo.market.tick_size / 2.0), letters));
            }
        }
    }
    Ok(out)
}

/// A market profile's point of control and value area on ticks, as its
/// rows are named: its rows' edges are half a tick off them.
fn market_levels(p: &omacharts_engine::indicators::Profile, tick: f64) -> (f64, f64, f64) {
    let half = tick / 2.0;
    let (low, high) = p.value_area_bounds();
    (p.rows[p.poc].low + half, low + half, high - half)
}

/// A market profile's TPO structure, as it is drawn: its row height in
/// ticks and price, whether it is expanded, its open and close with the
/// rows they are in (a row named by its lowest tick); and on
/// request each TPO period, with its letter, its first and last bars'
/// times and its high and low, and each row's letters.
fn tpo_json(p: &omacharts_engine::indicators::Profile, tpo: &crate::cli::ListedTpo, detail: Detail) -> serde_json::Map<String, Value> {
    use omacharts_engine::indicators::market::letter;
    // To the tick, which every row's price and every TPO period's high and
    // low are a whole number of.
    let places = crate::trading::reading::places(Some(tpo.market.tick_size)).min(6).max(profile_places(p));
    let price = |value: f64| crate::trading::reading::price(Some(value), places);
    let m = &tpo.market;
    // A market profile's row is named by its lowest tick: its low is the
    // edge half a tick below it.
    let half = tpo.market.tick_size / 2.0;
    let row_price = |row: usize| p.rows.get(row).map(|r| price(r.low + half)).unwrap_or(Value::Null);
    let mut fields = serde_json::Map::new();
    // Its levels on ticks, as its rows are named: the point of control's
    // row and the value area's lowest row by their lowest tick, the value
    // area's highest row by its highest.
    let (poc, low, high) = market_levels(p, m.tick_size);
    fields.insert("poc".into(), price(poc));
    fields.insert("value_area_low".into(), price(low));
    fields.insert("value_area_high".into(), price(high));
    fields.insert("expanded".into(), json!(tpo.expanded));
    fields.insert("tick_size".into(), json!(m.tick_size));
    fields.insert("row_ticks".into(), json!(m.row_ticks));
    fields.insert("row_height".into(), price(m.tick_size * m.row_ticks as f64));
    fields.insert("tpo_count".into(), json!(m.letters.len()));
    fields.insert("open".into(), json!({"price": price(tpo.open), "row": row_price(m.open_row)}));
    fields.insert("close".into(), json!({"price": price(tpo.close), "row": row_price(m.close_row)}));
    if detail.tpos {
        let periods: Vec<Value> = tpo
            .periods
            .iter()
            .map(|period| {
                json!({
                    "letter": period.letter.to_string(),
                    "start": period.start,
                    "end": period.end,
                    "high": price(period.high),
                    "low": price(period.low),
                })
            })
            .collect();
        fields.insert("tpo_periods".into(), Value::Array(periods));
    }
    if detail.tpos || detail.rows {
        let rows: Vec<Value> = (0..p.rows.len())
            .map(|at| {
                let letters: String = m.letters_of(at).iter().map(|l| letter(*l)).collect();
                json!([row_price(at), letters.len(), letters])
            })
            .collect();
        fields.insert("rows".into(), Value::Array(rows));
        fields.insert("row_height".into(), price(m.tick_size * m.row_ticks as f64));
    }
    fields
}

/// How many places a profile's prices are given to: those of its row
/// height, which is the instrument's tick when a row is a tick.
fn profile_places(p: &omacharts_engine::indicators::Profile) -> usize {
    let height = p.rows.first().map(|row| row.high - row.low);
    crate::trading::reading::places(height).min(6)
}

/// A profile's nodes, each with the price at its heart, the prices it
/// spans, its smoothed row volume and its strength as a share of the point
/// of control's.
fn node_json(p: &omacharts_engine::indicators::Profile, nodes: &[omacharts_engine::indicators::profile::Node]) -> Vec<Value> {
    let places = profile_places(p);
    let at = |row: usize, edge: fn(&omacharts_engine::indicators::profile::ProfileRow) -> f64| {
        crate::trading::reading::price(p.rows.get(row).map(edge), places)
    };
    nodes
        .iter()
        .map(|node| {
            json!({
                "price": at(node.row, |row| row.low),
                "low": at(node.rows.0, |row| row.low),
                "high": at(node.rows.1, |row| row.high),
                "volume": node.volume.round(),
                "strength": (node.strength * 100.0).round() / 100.0,
            })
        })
        .collect()
}

fn profile_detail_json(p: &omacharts_engine::indicators::Profile, detail: Detail) -> serde_json::Map<String, Value> {
    let mut fields = serde_json::Map::new();
    let places = profile_places(p);
    if detail.rows {
        let height = p.rows.first().map(|row| row.high - row.low);
        fields.insert("row_height".into(), crate::trading::reading::price(height, places));
        let rows: Vec<Value> = p
            .rows
            .iter()
            .map(|row| json!([crate::trading::reading::price(Some(row.low), places), row.volume.round()]))
            .collect();
        fields.insert("rows".into(), Value::Array(rows));
    }
    if detail.nodes {
        let nodes = p.nodes();
        fields.insert("hvn".into(), Value::Array(node_json(p, &nodes.high)));
        fields.insert("lvn".into(), Value::Array(node_json(p, &nodes.low)));
    }
    fields
}

/// The nodes as one line each, `hvn 7565 (7562–7568) 0.82 · …`, and the
/// rows as a `price volume` table from the lowest price, indented under
/// the profile they belong to.
fn profile_detail_text(p: &omacharts_engine::indicators::Profile, detail: Detail) -> String {
    let places = profile_places(p);
    let n = |price: f64| crate::trading::reading::num(price, places);
    let mut out = String::new();
    if detail.nodes {
        let nodes = p.nodes();
        for (name, list) in [("hvn", &nodes.high), ("lvn", &nodes.low)] {
            let each: Vec<String> = list
                .iter()
                .filter_map(|node| {
                    let (heart, low, high) = (p.rows.get(node.row)?, p.rows.get(node.rows.0)?, p.rows.get(node.rows.1)?);
                    Some(format!("{} ({}–{}) {:.2}", n(heart.low), n(low.low), n(high.high), node.strength))
                })
                .collect();
            let each = if each.is_empty() { "none".to_string() } else { each.join(" · ") };
            out.push_str(&format!("   {name} {each}\n"));
        }
    }
    if detail.rows {
        let height = p.rows.first().map_or(0.0, |row| row.high - row.low);
        out.push_str(&format!("   rows of {}, price volume:\n", n(height)));
        for row in &p.rows {
            out.push_str(&format!("   {} {}\n", n(row.low), row.volume.round()));
        }
    }
    out
}

fn chart_measure(
    live: Option<&dyn Live>,
    m: &clap::ArgMatches,
    as_json: bool,
) -> Result<String, Fault> {
    let live = live.ok_or_else(|| Fault::no_window("focused chart"))?;
    let zone = live.measurement_zone();
    let from = anchor(m, "from", zone)?;
    let to = anchor(m, "to", zone)?;
    let clear = flag(m, "clear");
    let anchors = match (clear, from, to) {
        (true, None, None) => None,
        (false, Some(a), Some(b))
            if a.price.is_finite()
                && b.price.is_finite()
                && (b.price - a.price).is_finite()
                && chrono::DateTime::from_timestamp(a.ts, 0).is_some()
                && chrono::DateTime::from_timestamp(b.ts, 0).is_some() =>
        {
            Some((a, b))
        }
        _ => {
            return Err(Fault::usage(
                "provide finite --from and --to anchors together, or --clear alone".into(),
            ));
        }
    };
    let (chart, measured) = live.measure(anchors)?;
    let text = match measured {
        Some(m) => format!("{} on {chart}", m.parts().line()),
        None => format!("cleared measurement on {chart}"),
    };
    said(
        as_json,
        json!({"chart": chart, "measurement": measured}),
        text,
    )
}

fn chart_zoom(live: Option<&dyn Live>, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let live = live.ok_or_else(|| Fault::no_window("focused chart"))?;
    let zone = live.measurement_zone();
    let back = arg(m, "ACTION").is_some_and(|action| action == "back");
    let given = ["from", "to", "low", "high"].into_iter().filter(|id| arg(m, id).is_some()).count();
    let span = match back {
        true if given > 0 => {
            return Err(Fault::usage("chart zoom back takes no --from, --to, --low or --high".into()));
        }
        true => None,
        false => {
            let (Some(from), Some(to)) = (arg(m, "from"), arg(m, "to")) else {
                return Err(Fault::usage(
                    "say which bars to zoom to with --from and --to, or step back with chart zoom back".into(),
                ));
            };
            let (from, to) = (read_when(from, "from", zone)?, read_when(to, "to", zone)?);
            let price = |id: &str| -> Result<Option<f64>, Fault> {
                arg(m, id)
                    .map(|text| {
                        text.trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|p| p.is_finite())
                            .ok_or_else(|| Fault::usage(format!("--{id} takes a price, not {text:?}")))
                    })
                    .transpose()
            };
            let prices = match (price("low")?, price("high")?) {
                (None, None) => None,
                (Some(low), Some(high)) if low < high => Some((low, high)),
                (Some(_), Some(_)) => return Err(Fault::usage("--low has to be below --high".into())),
                _ => return Err(Fault::usage("give --low and --high together, or neither".into())),
            };
            Some((from, to, prices))
        }
    };
    let zoomed = live.zoom(span)?;
    let chart = &zoomed.chart;
    let shown = zoomed.view.map(|(from, to, low, high)| {
        let at = |ts: i64| {
            chrono::DateTime::from_timestamp(ts, 0).map_or_else(
                || ts.to_string(),
                |utc| {
                    let local = utc.with_timezone(&zone);
                    match local.format("%H:%M").to_string().as_str() {
                        "00:00" => local.format("%Y-%m-%d").to_string(),
                        _ => local.format("%Y-%m-%d %H:%M").to_string(),
                    }
                },
            )
        };
        format!("{} to {}, prices {} to {}", at(from), at(to), trim_price(low), trim_price(high))
    });
    let shown = shown.unwrap_or_else(|| "nothing".into());
    let text = match (back, zoomed.changed) {
        (false, true) => format!("zoomed {chart} to {shown}"),
        (false, false) => format!("{chart} has no bars to zoom to"),
        (true, true) => format!("back to the view before the last zoom on {chart}: {shown}"),
        (true, false) => format!("no zoom to go back from on {chart}"),
    };
    let (from, to, low, high) = match zoomed.view {
        Some((from, to, low, high)) => (json!(from), json!(to), json!(low), json!(high)),
        None => (Value::Null, Value::Null, Value::Null, Value::Null),
    };
    said(
        as_json,
        json!({
            "chart": chart,
            "changed": zoomed.changed,
            "from": from,
            "to": to,
            "low": low,
            "high": high,
            "back": zoomed.back,
        }),
        text,
    )
}

/// A price as short as it says itself: six decimals at most, and none of
/// the zeros at the end.
fn trim_price(price: f64) -> String {
    let text = format!("{price:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn chart_verb(
    store: &Store,
    verb: &str,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let at = workspace.resolve(arg(m, "book").map(String::as_str))?;
    let wanted = arg(m, "chart").map(String::as_str);
    let book = workspace.book(at)?.clone();
    let pane = charts::resolve_pane(&book, wanted)?;
    // What is selected is on screen, so only the chartbook on screen has any.
    let selection = live
        .filter(|_| at == workspace.active())
        .and_then(|live| live.selection(pane))
        .unwrap_or_default();

    let text = match verb {
        "split" => {
            let horizontal =
                arg(m, "DIRECTION").map(|d| d == "horizontal").unwrap_or(true);
            let added = workspace.next_pane();
            let from = charts::panes(&book)
                .iter()
                .find(|p| p["id"].as_u64() == Some(pane as u64))
                .cloned()
                .unwrap_or_else(|| fresh_pane(store, added, "SPY"));
            // A new chart, on the group of the list beside the book, or with
            // that list on none, on the group of the chart it was split
            // from; on another group than that one's, it takes what the
            // group shows.
            let mut copy = charts::copy_pane(&from, added);
            let group = links::for_new_chart(links::list_group(store, &book), Some(from.group()));
            let mut joined = String::new();
            if group != from.group() {
                links::set_group(&mut copy, group);
                joined = format!(", on {group}");
                if let Some((symbol, suffix)) = workspace.group_shows(group, None) {
                    Chart::take(&mut copy, &symbol, suffix.as_deref());
                    joined.push_str(&format!(" showing {}", spell(&symbol, suffix.as_deref())));
                }
            }
            let target = workspace.book_mut(at)?;
            target["layout"] = charts::split_leaf(&target["layout"], pane, added, horizontal);
            charts::panes_mut(target)?.push(copy);
            target["focused"] = json!(added);
            format!(
                "split chart {pane} {}; the new chart is {added}{joined}",
                if horizontal { "horizontally" } else { "vertically" }
            )
        }
        "close" => {
            let Some(pruned) = charts::remove_leaf(&book["layout"], pane) else {
                return Err(Fault::refused(
                    "this is the only chart in the chartbook; there has to be one".into(),
                ));
            };
            let kept = charts::leaves(&pruned);
            let target = workspace.book_mut(at)?;
            target["layout"] = pruned;
            charts::panes_mut(target)?
                .retain(|p| p["id"].as_u64().is_some_and(|id| kept.contains(&(id as u32))));
            target["focused"] = json!(kept.first().copied().unwrap_or(0));
            // A chart that is gone cannot be filling the window. The window
            // would ignore a stale one, but what is stored should not need
            // ignoring.
            if target["maximized"].as_u64() == Some(u64::from(pane)) {
                target["maximized"] = Value::Null;
            }
            format!("closed chart {pane}")
        }
        "focus" => {
            // Through the same resolver as every other verb, so `pos:N` works
            // here too. It is the form worth using, and a verb that took only
            // a raw id would be the one place that is not true.
            let wanted = required(m, "CHART")?;
            let id = charts::resolve_pane(&book, Some(wanted))?;
            workspace.book_mut(at)?["focused"] = json!(id);
            format!("focused {}", chart_label(&book, id))
        }
        "set" => return chart_set(store, m, as_json, workspace, at, pane, live),
        "indicator" => return chart_indicator(store, m, as_json, workspace, at, pane, &selection),
        "drawing" => return chart_drawing(store, m, as_json, workspace, at, pane, &selection),
        "compare" => return chart_compare(store, m, as_json, workspace, at, pane),
        _ => return Err(Fault::usage(format!("no such command: chart {verb}"))),
    };

    workspace.save(store);
    said(as_json, json!({"message": text, "chart": pane}), text)
}

fn chart_set(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
    at: usize,
    pane: u32,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let given = arg(m, "suffix").map(|s| s.to_uppercase());
    let mut changed: Vec<String> = Vec::new();

    // Everything is checked before anything is written, so a command with one
    // bad value does not leave the chart half-changed.
    let (symbol, suffix) = match arg(m, "symbol") {
        None => (None, given),
        Some(text) => {
            let index = crate::inventory::everything();
            let (symbol, suffix) = listing(&index, text, given);
            known_or_asked(store, &index, &symbol, suffix.as_deref(), live)?;
            (Some(symbol), suffix)
        }
    };
    let timeframe = match arg(m, "resolution") {
        None => None,
        Some(text) => Some(Timeframe::parse(text).ok_or_else(|| {
            Fault::usage(format!("{text:?} is not a resolution; try 5m, 1h, 1D, 1W, 100v or 8r"))
        })?),
    };
    // None is not a style but the bars hidden, which keeps the style they
    // had for showing them again.
    let style = match arg(m, "style").map(String::as_str) {
        None => None,
        Some("none") => Some(None),
        Some(text) => Some(Some(
            BarStyle::from_key(text)
                .ok_or_else(|| Fault::usage(format!("{text:?} is not a bar style")))?,
        )),
    };
    // A scheme a released version offered for a hollow rise or for red up
    // is the palette with that switch on, for this chart.
    let colouring = match arg(m, "colouring") {
        None => None,
        Some(text) => Some(
            omacharts_engine::BarColouring::from_stored(text)
                .ok_or_else(|| Fault::usage(format!("{text:?} is not a bar colouring")))?,
        ),
    };
    let session = match arg(m, "session") {
        None => None,
        Some(text) => Some(
            Session::from_key(text)
                .ok_or_else(|| Fault::usage(format!("{text:?} is not a session")))?,
        ),
    };
    let continuous = match arg(m, "continuous") {
        None => None,
        Some(text) => Some(
            omacharts_engine::continuous::Adjustment::from_key(text)
                .ok_or_else(|| Fault::usage(format!("{text:?} is not back-adjusted or as-traded")))?,
        ),
    };
    let group = arg(m, "link").map(|text| link_group(text)).transpose()?;
    let switch = |id: &str| -> Result<Option<bool>, Fault> {
        match arg(m, id).map(String::as_str) {
            None => Ok(None),
            Some("on") => Ok(Some(true)),
            Some("off") => Ok(Some(false)),
            Some(other) => Err(Fault::usage(format!("--{id} is on or off, not {other:?}"))),
        }
    };
    let bars = switch("bars")?;
    if let (Some(Some(style)), Some(false)) = (style, bars) {
        return Err(Fault::usage(format!(
            "--style {} shows the bars, and --bars off hides them; pass one",
            style.key()
        )));
    }
    if let (Some(None), Some(true)) = (style, bars) {
        return Err(Fault::usage("--style none hides the bars, and --bars on shows them; pass one".into()));
    }
    let hollow_up = switch("hollow-up")?;
    let swapped = switch("swap-colours")?;
    let thickness = arg(m, "thickness").map(|text| parse_thickness(text, "--thickness")).transpose()?;
    // Blank takes the title away, as clearing it in the header does.
    let title = arg(m, "title").map(|text| crate::ui::window::clean_title(text));
    use omacharts_engine::drawings::ShowDrawings;
    let shows_drawings = match arg(m, "show-drawings").map(String::as_str) {
        None => None,
        Some("on") => Some(ShowDrawings::All),
        Some("off") => Some(ShowDrawings::Hide),
        Some(text) => Some(ShowDrawings::from_key(text).ok_or_else(|| {
            Fault::usage(format!("--show-drawings takes none, chartbook or all, not {text:?}"))
        })?),
    };
    let sends_drawings = switch("send-drawings")?;
    let legend = switch("legend")?;
    let template = match arg(m, "template") {
        None => None,
        Some(text) if text.eq_ignore_ascii_case("none") => Some(None),
        Some(text) => Some(Some(find_template(store, text)?)),
    };

    let shows_fills = switch("show-fills")?;
    // The order template, by name or id:N, or none.
    let order_template = match arg(m, "order-template") {
        None => None,
        Some(text) if text.trim().eq_ignore_ascii_case("none") => Some(None),
        Some(text) => {
            let templates = crate::trading::order_templates::load(store);
            let template = crate::trading::order_templates::find(&templates, text).ok_or_else(|| {
                Fault::not_found(super::trading::no_template_text(&templates, text))
            })?;
            Some(Some((template.id, template.name.clone())))
        }
    };
    let trading = chart_trading(store, m, workspace.book(at)?, pane)?;

    // Which group it was on, read before anything is written: only joining
    // one takes its symbol. Re-stating the group a chart is already on is
    // not somebody asking for it to move.
    let was = charts::panes(workspace.book(at)?)
        .iter()
        .find(|p| p["id"].as_u64() == Some(u64::from(pane)))
        .map(|p| p.group())
        .unwrap_or_default();
    // What a group it joins shows, wherever its charts are, read before this
    // chart is on it.
    let joined = group.filter(|group| *group != was && group.is_linked());
    let joined_shows = joined.and_then(|group| workspace.group_shows(group, Some((at, pane))));

    let target = workspace.book_mut(at)?;
    let Some(chart) = charts::pane_mut(target, pane) else {
        return Err(Fault::not_found(format!("no chart {pane}")));
    };
    match title.as_deref() {
        None => {}
        Some("") => {
            if let Some(fields) = chart.as_object_mut() {
                fields.remove("title");
            }
            changed.push("untitled".to_string());
        }
        Some(title) => {
            chart["title"] = json!(title);
            changed.push(format!("title {title:?}"));
        }
    }
    if let Some(symbol) = &symbol {
        chart["symbol"] = json!(symbol);
        chart["suffix"] = json!(suffix);
        changed.push(format!("symbol {}", spell(symbol, suffix.as_deref())));
    }
    if let Some(timeframe) = timeframe {
        chart["timeframe"] = json!(timeframe.key());
        changed.push(format!("resolution {}", timeframe.key()));
    }
    match style {
        None => {}
        Some(Some(style)) => {
            chart["bar_style"] = json!(style.key());
            chart["bars_hidden"] = json!(false);
            changed.push(format!("style {}", style.key()));
        }
        Some(None) => {
            chart["bars_hidden"] = json!(true);
            changed.push("bars hidden".to_string());
        }
    }
    // Said once: `--style none --bars off` agree, and are one change.
    if let Some(shown) = bars.filter(|_| style.is_none()) {
        chart["bars_hidden"] = json!(!shown);
        changed.push(match shown {
            true => format!("bars shown, as {}", chart["bar_style"].as_str().unwrap_or("candles")),
            false => "bars hidden".to_string(),
        });
    }
    if let Some(look) = colouring {
        chart["colouring"] = json!(look.colouring.key());
        changed.push(format!("colouring {}", look.colouring.key()));
        if look.hollow_up {
            chart["hollow_up"] = json!(true);
            changed.push("rises hollow".to_string());
        }
        if look.swapped {
            chart["swapped"] = json!(true);
            changed.push("up and down swapped".to_string());
        }
    }
    if let Some(thickness) = thickness {
        chart["ohlc_thickness"] = json!(thickness);
        changed.push(format!("OHLC bars {thickness}px"));
    }
    if let Some(hollow_up) = hollow_up {
        chart["hollow_up"] = json!(hollow_up);
        changed.push(format!("rises {}", if hollow_up { "hollow" } else { "filled" }));
    }
    if let Some(swapped) = swapped {
        chart["swapped"] = json!(swapped);
        changed.push(format!("up and down {}", if swapped { "swapped" } else { "as the colouring has them" }));
    }
    if let Some(session) = session {
        chart["session"] = json!(session.key());
        changed.push(format!("session {}", session.key()));
    }
    if let Some(continuous) = continuous {
        chart["continuous"] = json!(continuous.key());
        changed.push(format!("continuous futures {}", continuous.key()));
    }
    if let Some(group) = group {
        links::set_group(chart, group);
        changed.push(match group.is_linked() {
            true => format!("on {group}"),
            false => "unlinked".to_string(),
        });
    }
    if let Some(grid) = arg(m, "grid") {
        chart["show_grid"] = json!(grid == "on");
        changed.push(format!("grid {grid}"));
    }
    if let Some(shows) = shows_drawings {
        // The switch beside it for a version that reads only that.
        chart["shows_drawings"] = json!(shows.any());
        chart["show_drawings"] = json!(shows.key());
        changed.push(format!("drawings from other charts {}", shows.key()));
    }
    if let Some(sends) = sends_drawings {
        let was = chart["sends_drawings"].as_bool().unwrap_or(true);
        chart["sends_drawings"] = json!(sends);
        if was != sends {
            move_this_chart_s_drawings(store, chart, sends);
        }
        changed.push(format!("sends drawings to other charts {}", on_off(sends)));
    }
    if let Some(auto) = arg(m, "auto-scale") {
        chart["auto_scale"] = json!(auto == "on");
        // A scale that fits itself holds no prices.
        if auto == "on"
            && let Some(chart) = chart.as_object_mut()
        {
            chart.remove("price_window");
        }
        changed.push(format!("auto-scale {auto}"));
    }
    if let Some(log) = arg(m, "log-scale") {
        chart["log_scale"] = json!(log == "on");
        changed.push(format!("log scale {log}"));
    }
    if let Some(shown) = arg(m, "indicators") {
        chart["indicators_shown"] = json!(shown == "on");
        changed.push(format!("indicators {}", if shown == "on" { "shown" } else { "hidden" }));
    }
    if let Some(shown) = legend {
        chart["shows_legend"] = json!(shown);
        changed.push(format!("legend {}", if shown { "shown" } else { "hidden" }));
    }
    if let Some(shown) = arg(m, "drawings") {
        chart["drawings_shown"] = json!(shown == "on");
        changed.push(format!("drawings {}", if shown == "on" { "shown" } else { "hidden" }));
    }
    match template {
        None => {}
        // The template's indicators replace the chart's own, which go: the
        // chart shows what the template holds from now on.
        Some(Some(template)) => {
            chart["template"] = json!(template.id);
            chart["indicators"] = to_value(&template.indicators)?;
            changed.push(format!("chart template {:?}", template.name));
        }
        // None is the empty set: the chart shows no indicators.
        Some(None) => {
            chart["template"] = Value::Null;
            chart["indicators"] = json!([]);
            changed.push("no chart template, and no indicators".to_string());
        }
    }
    match order_template {
        None => {}
        Some(None) => {
            if let Some(fields) = chart.as_object_mut() {
                fields.remove("order_template");
            }
            changed.push("no order template".to_string());
        }
        Some(Some((id, name))) => {
            chart["order_template"] = json!(id);
            changed.push(format!("order template {name:?}"));
        }
    }
    if let Some(shows) = shows_fills {
        if shows {
            chart["shows_fills"] = json!(true);
        } else if let Some(fields) = chart.as_object_mut() {
            fields.remove("shows_fills");
        }
        changed.push(format!("fills {}", if shows { "marked" } else { "not marked" }));
    }
    let ChartTrading { account, feed, symbol: traded, size } = trading;
    if let Some(fields) = chart.as_object_mut() {
        match account {
            None => {}
            Some(None) => {
                fields.remove("account");
                changed.push("on the default account".to_string());
            }
            Some(Some((key, name))) => {
                fields.insert("account".into(), json!(key));
                changed.push(format!("on {name}"));
            }
        }
        match feed {
            None => {}
            Some((None, said)) => {
                fields.remove("source");
                changed.push(said);
            }
            Some((Some(id), said)) => {
                fields.insert("source".into(), json!(id));
                changed.push(said);
            }
        }
        match traded {
            None => {}
            Some(None) => {
                fields.remove("trading_symbol");
                fields.remove("trading_suffix");
                changed.push("trades what it charts".to_string());
            }
            Some(Some((symbol, suffix))) => {
                changed.push(format!("trades {}", spell(&symbol, suffix.as_deref())));
                fields.insert("trading_symbol".into(), json!(symbol));
                match suffix {
                    Some(suffix) => fields.insert("trading_suffix".into(), json!(suffix)),
                    None => fields.remove("trading_suffix"),
                };
            }
        }
        if let Some(picked) = size {
            changed.push(format!("quantity {}", picked.size));
            fields.insert("trading_size".into(), to_value(&picked)?);
        }
    }
    if changed.is_empty() {
        return Err(Fault::usage(
            "nothing to change; pass --title, --symbol, --resolution, --style, --thickness, --bars, --colouring, --hollow-up, \
             --swap-colours, --session, --link, --grid, --auto-scale, --log-scale, --indicators, \
             --drawings, --show-drawings, --send-drawings, --template, --account, --quantity, \
             --trading-symbol, --order-template or --show-fills"
                .into(),
        ));
    }

    // A chart joining a group takes the symbol the group shows, unless a
    // symbol was given too, which the whole group then moves to. A symbol
    // given to a chart in a group moves the group, in every chartbook.
    let now = group.unwrap_or(was);
    let mut moved = 0;
    let mut shows = None;
    match (&symbol, joined_shows) {
        (Some(symbol), _) => {
            moved = workspace.move_group(now, symbol, suffix.as_deref());
            shows = Some(spell(symbol, suffix.as_deref()));
        }
        (None, Some((symbol, suffix))) => {
            if let Some(chart) = workspace.book_mut(at).ok().and_then(|book| charts::pane_mut(book, pane)) {
                Chart::take(chart, &symbol, suffix.as_deref());
            }
            changed.push(format!("now showing {}", spell(&symbol, suffix.as_deref())));
        }
        (None, None) => {}
    }

    workspace.save(store);
    let mut text = format!("chart {pane}: {}", changed.join(", "));
    if moved > 0 {
        let named = shows.unwrap_or_default();
        text.push_str(&match moved {
            1 => format!("; 1 other chart in {now} now shows {named}"),
            n => format!("; {n} other charts in {now} now show {named}"),
        });
    }
    said(
        as_json,
        json!({"chart": pane, "changed": changed, "link": now.key(), "moved": moved}),
        text,
    )
}

fn chart_indicator(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
    at: usize,
    pane: u32,
    selection: &crate::cli::Selection,
) -> Result<String, Fault> {
    let action = required(m, "ACTION")?.as_str();
    let book = workspace.book(at)?.clone();
    let chart = charts::panes(&book)
        .iter()
        .find(|p| p["id"].as_u64() == Some(pane as u64))
        .cloned()
        .unwrap_or_else(|| json!({}));

    if action == "list" {
        let mut listed = chart["indicators"].as_array().cloned().unwrap_or_default();
        for indicator in &mut listed {
            let picked = selection.indicator.is_some_and(|id| indicator["id"].as_u64() == Some(id.into()));
            indicator["selected"] = json!(picked);
        }
        if flag(m, "selected") {
            listed.retain(|indicator| indicator["selected"] == true);
        }
        return Ok(list_indicators(&listed, json!({"chart": pane}), as_json));
    }

    // Everything is read and checked before anything is written, so a command
    // carrying one bad value leaves the chart exactly as it was.
    let wanted = wanted_indicator(m, Some(selection), pane)?;
    let listed = chart["indicators"].as_array().cloned().unwrap_or_default();
    let kind = wanted_kind(m, action, &listed, wanted, &format!("chart {pane}"))?;
    let mut edits = Edits::read(m)?;
    if edits.touches_colours() {
        edits.look = Some(ColourLook::load(store).worn_by(&chart));
    }

    // A chart on a template shows the template's indicators, and changing
    // them from the chart changes the template — and every chart on it — the
    // same as the window does. Taking a chart off its template is its own
    // choice: `chart set --template none`.
    if let Some(id) = chart["template"].as_u64()
        && let Some(template) = crate::templates::get(store, id as u32)
    {
        let mut list: Vec<Value> =
            template.indicators.iter().map(to_value).collect::<Result<_, _>>()?;
        let text = edit_indicators(wanted, action, kind, &edits, &mut list, "this chart's template")
            .map_err(|why| refused_on(why, kind, &given_settings(m)))?;
        let indicators: Vec<Indicator> = serde_json::from_value(Value::Array(list))
            .map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
        crate::templates::set_indicators(store, template.id, indicators.clone());
        let following = follow_template(workspace, template.id, Some(&to_value(&indicators)?));
        workspace.save(store);
        let others = following.saturating_sub(1);
        let where_at = format!(
            "{text} on {} in {:?}, in chart template {:?}{}",
            chart_label(workspace.book(at)?, pane),
            workspace.name_of(at),
            template.name,
            match others {
                0 => String::new(),
                1 => ", and on the other chart using it".to_string(),
                n => format!(", and on the {n} other charts using it"),
            }
        );
        return said(
            as_json,
            json!({"chart": pane, "template": template.id, "message": where_at, "charts": following}),
            where_at,
        );
    }

    let target = workspace.book_mut(at)?;
    let Some(chart) = charts::pane_mut(target, pane) else {
        return Err(Fault::not_found(format!("no chart {pane}")));
    };
    // A template that is no longer there is no template: what the chart shows
    // is its own, and it is written down as on none, as the window reads it.
    chart["template"] = Value::Null;
    let indicators = chart["indicators"].as_array_mut().ok_or_else(|| {
        Fault::new(super::EXIT_ERROR, "this chart's indicators are not a list".into())
    })?;
    let text = edit_indicators(wanted, action, kind, &edits, indicators, "this chart")
        .map_err(|why| refused_on(why, kind, &given_settings(m)))?;

    workspace.save(store);

    // What it actually hit, not just that it worked. A command that named no
    // chart has to say which one it found, or nobody can catch it reaching
    // the wrong one.
    let where_at = format!(
        "{text} on {} in {:?}",
        chart_label(workspace.book(at)?, pane),
        workspace.name_of(at)
    );
    said(as_json, json!({"chart": pane, "message": where_at}), where_at)
}

/// What a stored chart compares, or nothing for one that compares nothing or
/// holds something this build cannot read.
fn stored_compare(chart: &Value) -> omacharts_engine::compare::Compare {
    serde_json::from_value(chart["compare"].clone()).unwrap_or_default()
}

/// A colour as `--color` takes it back: the palette name, or the hex.
fn colour_words(choice: &ColorChoice) -> String {
    match choice {
        ColorChoice::Swatch { name } => name.clone(),
        ColorChoice::Fixed { hex } => hex.clone(),
    }
}

/// Where a comparison's lines are measured from, in words.
fn compare_base(compare: &omacharts_engine::compare::Compare, zone: Tz) -> String {
    match compare.from {
        None => "from the left edge".to_string(),
        Some(ts) => match chrono::DateTime::from_timestamp(ts, 0) {
            Some(utc) => {
                let local = utc.with_timezone(&zone);
                let midnight = local.format("%H:%M").to_string() == "00:00";
                format!("from {}", local.format(if midnight { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M" }))
            }
            None => format!("from {ts}"),
        },
    }
}

/// `chart compare`: other markets drawn against the chart's own, in percent.
///
/// Everything named is checked before anything is written, so a typo in the
/// third symbol leaves the first two uncompared rather than half the list in.
fn chart_compare(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
    at: usize,
    pane: u32,
) -> Result<String, Fault> {
    use omacharts_engine::compare::{Compare, Comparison};
    let action = required(m, "ACTION")?.as_str();
    let book = workspace.book(at)?.clone();
    let chart = charts::panes(&book)
        .iter()
        .find(|p| p["id"].as_u64() == Some(pane as u64))
        .cloned()
        .ok_or_else(|| Fault::not_found(format!("no chart {pane}")))?;
    let own_symbol = chart["symbol"].as_str().unwrap_or("").to_string();
    let own_suffix = chart["suffix"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let zone = chart_zone(store, &own_symbol, own_suffix.as_deref());
    let label = chart_label(&book, pane);
    let mut compare = stored_compare(&chart);

    let report = |compare: &Compare, message: String| -> Result<String, Fault> {
        let listed: Vec<Value> = compare
            .symbols
            .iter()
            .map(|c| json!({"symbol": c.spelled(), "color": c.color.as_ref().map(colour_words)}))
            .collect();
        said(
            as_json,
            json!({
                "chart": pane,
                "compare": listed,
                "from": compare.from,
                "lines_only": compare.lines_only,
                "message": message,
            }),
            message,
        )
    };

    let named: Vec<String> = m.get_many::<String>("SYMBOL").map(|given| given.cloned().collect()).unwrap_or_default();
    if action == "list" {
        if !named.is_empty() {
            return Err(Fault::usage("`chart compare list` takes no symbols".into()));
        }
        let message = match compare.symbols.is_empty() {
            true => format!("{label} compares nothing"),
            false => format!(
                "{label} compared with {}, {}{}",
                compare.symbols.iter().map(Comparison::spelled).collect::<Vec<_>>().join(", "),
                compare_base(&compare, zone),
                if compare.lines_only { ", lines only" } else { "" }
            ),
        };
        return report(&compare, message);
    }

    // Read and check everything first.
    let index = crate::inventory::everything();
    let mut markets: Vec<(String, Option<String>)> = Vec::new();
    for text in &named {
        let (symbol, suffix) = listing(&index, text, None);
        // Kept as the instrument it resolves to, so BTC-USD is the coin the
        // listings call BTC.
        let Some(found) = index.resolve(&symbol, suffix.as_deref()) else {
            return Err(Fault::not_found(format!(
                "no instrument called {}; try `omacharts symbol search {symbol}`",
                spell(&symbol, suffix.as_deref())
            )));
        };
        markets.push((found.symbol, found.suffix));
    }
    let from = match arg(m, "from").map(String::as_str) {
        None => None,
        Some(text) if text.eq_ignore_ascii_case("left") => Some(None),
        Some(text) => Some(Some(read_when(text, "from", zone)?)),
    };
    let lines_only = match arg(m, "lines-only").map(String::as_str) {
        None => None,
        Some("on") => Some(true),
        Some("off") => Some(false),
        Some(text) => return Err(Fault::usage(format!("--lines-only takes on or off, not {text:?}"))),
    };
    let color = match arg(m, "color").map(String::as_str) {
        None => None,
        Some(text) if text.eq_ignore_ascii_case("auto") => Some(None),
        Some(_) => Some(colour(m, "color")?),
    };

    let mut said_what: Vec<String> = Vec::new();
    match action {
        "add" => {
            if markets.is_empty() {
                return Err(Fault::usage("say which markets to compare, like `chart compare add GC NQ`".into()));
            }
            for (symbol, suffix) in &markets {
                let spelled = spell(symbol, suffix.as_deref());
                if symbol.eq_ignore_ascii_case(&own_symbol)
                    && suffix.as_deref().unwrap_or("").eq_ignore_ascii_case(own_suffix.as_deref().unwrap_or(""))
                {
                    return Err(Fault::refused(format!("{label} is {spelled}; compare it with another market")));
                }
                if !compare.add(Comparison::new(symbol, suffix.as_deref())) {
                    said_what.push(format!("{spelled} was compared already"));
                }
            }
            let added: Vec<String> = markets.iter().map(|(s, x)| spell(s, x.as_deref())).collect();
            said_what.insert(0, format!("compared {}", added.join(", ")));
        }
        "remove" => {
            if markets.is_empty() {
                return Err(Fault::usage(
                    "say which markets to stop comparing, or `chart compare clear` for all of them".into(),
                ));
            }
            for (symbol, suffix) in &markets {
                let spelled = spell(symbol, suffix.as_deref());
                if !compare.remove(symbol, suffix.as_deref()) {
                    return Err(Fault::not_found(format!("{label} does not compare {spelled}")));
                }
            }
            let removed: Vec<String> = markets.iter().map(|(s, x)| spell(s, x.as_deref())).collect();
            said_what.push(format!("stopped comparing {}", removed.join(", ")));
        }
        "clear" => {
            if !markets.is_empty() {
                return Err(Fault::usage("`chart compare clear` takes no symbols; it takes them all off".into()));
            }
            compare = Compare::default();
            said_what.push("stopped comparing anything".to_string());
        }
        "set" => {
            if from.is_none() && lines_only.is_none() && color.is_none() {
                return Err(Fault::usage("say what to set: --from, --lines-only or --color".into()));
            }
        }
        other => return Err(Fault::usage(format!("{other:?} is not something chart compare does"))),
    }

    // The settings, after the list is what it is going to be.
    if compare.is_empty() && (from.is_some() || lines_only.is_some() || color.is_some()) && action != "clear" {
        return Err(Fault::refused(format!(
            "{label} compares nothing; add a market first, like `chart compare add GC`"
        )));
    }
    if let Some(color) = color {
        if markets.is_empty() {
            return Err(Fault::usage("--color is for the markets named; say which".into()));
        }
        for (symbol, suffix) in &markets {
            let at = compare.position(symbol, suffix.as_deref()).ok_or_else(|| {
                Fault::not_found(format!("{label} does not compare {}", spell(symbol, suffix.as_deref())))
            })?;
            if let Some(comparison) = compare.symbols.get_mut(at) {
                comparison.color = color.clone();
            }
        }
        let named: Vec<String> = markets.iter().map(|(s, x)| spell(s, x.as_deref())).collect();
        said_what.push(match &color {
            Some(paint) => format!("{} coloured {}", named.join(", "), colour_words(paint)),
            None => format!("{} coloured by the theme", named.join(", ")),
        });
    }
    if let Some(from) = from {
        compare.from = from;
        said_what.push(compare_base(&compare, zone));
    }
    if let Some(on) = lines_only {
        compare.lines_only = on;
        said_what.push(if on { "lines only".to_string() } else { "with its bars".to_string() });
    }

    let target = workspace.book_mut(at)?;
    let Some(stored) = charts::pane_mut(target, pane) else {
        return Err(Fault::not_found(format!("no chart {pane}")));
    };
    stored["compare"] = serde_json::to_value(&compare).map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
    workspace.save(store);
    let message = format!("{} on {label} in {:?}", said_what.join(", "), workspace.name_of(at));
    report(&compare, message)
}

/// A chart as a new one opens: the defaults, and the template they name.
fn fresh_pane(store: &Store, id: u32, symbol: &str) -> Value {
    let defaults = ChartDefaults::load(store);
    let mut pane = charts::new_pane(id, symbol, None, &defaults);
    if let Some(template) = defaults.template.and_then(|id| crate::templates::get(store, id)) {
        pane["template"] = json!(template.id);
        pane["indicators"] = serde_json::to_value(&template.indicators).unwrap_or_else(|_| json!([]));
    }
    pane
}

/// The template a selector names, or why there is none.
fn find_template(store: &Store, selector: &str) -> Result<crate::templates::Template, Fault> {
    use crate::templates::Lookup;
    let all = crate::templates::all(store);
    match crate::templates::find(&all, selector) {
        Lookup::Found(found) => Ok(found.clone()),
        Lookup::Missing => Err(Fault::not_found(format!(
            "no chart template called {selector:?}; see `omacharts template list`"
        ))),
        Lookup::Ambiguous(ids) => Err(Fault::ambiguous(format!(
            "{} chart templates are called {selector:?}; use {}",
            ids.len(),
            ids.iter().map(|id| format!("id:{id}")).collect::<Vec<_>>().join(" or ")
        ))),
    }
}

/// Indicators as `indicator list` prints them, for a chart or a template.
fn list_indicators(listed: &[Value], whose: Value, as_json: bool) -> String {
    if as_json {
        let rows: Vec<Value> = listed
            .iter()
            .map(|i| {
                json!({
                    "id": i["id"],
                    "kind": i["kind"],
                    "params": i["params"],
                    "color": i["color"],
                    // How solid the line is drawn, beside its colour; null
                    // while solid, as stored. --transparency is 1 less it.
                    "alpha": i.get("alpha").cloned().unwrap_or(Value::Null),
                    "stroke": i["stroke"],
                    "visible": i["visible"],
                    // Absent from an indicator stored before it could be
                    // left out, which was in the legend.
                    "in_legend": i.get("in_legend").cloned().unwrap_or(json!(true)),
                    // Selected in the window, picked in its legend or on its
                    // line; a chart template's list has no window to ask.
                    "selected": i.get("selected").cloned().unwrap_or(json!(false)),
                })
            })
            .collect();
        let mut out = whose;
        out["indicators"] = Value::Array(rows);
        return format!("{out}\n");
    }
    listed
        .iter()
        .map(|i| match i["selected"] == true {
            true => format!("{} · selected", describe_indicator(i)),
            false => describe_indicator(i),
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Flags of the `indicator` verbs that say which chart or indicator, or
/// what to list, rather than change a setting.
const NOT_SETTINGS: &[&str] = &["book", "chart", "id", "selected"];

/// A value `flag` takes, to try it on an indicator with.
fn sample(flag: &super::spec::Flag) -> String {
    if flag.long == "add-range" {
        return "london".into();
    }
    if let Some(first) = flag.values.first() {
        return first.to_string();
    }
    match (flag.long, flag.value.unwrap_or("")) {
        ("overbought", _) => "80".into(),
        ("anchor", _) => "session".into(),
        ("bands", _) => "1,2".into(),
        ("add-range", _) => "09:30-16:00".into(),
        ("remove-range" | "range", _) => "1".into(),
        ("from", _) => "09:30".into(),
        ("to", _) => "16:00".into(),
        ("zone", _) => "UTC".into(),
        ("rows" | "row-ticks", _) => "4".into(),
        ("tpo-minutes", _) => "30".into(),
        ("fast", _) => "3".into(),
        ("slow", _) => "40".into(),
        (_, "N") => "5".into(),
        (_, "F") => "0.5".into(),
        (_, "COLOUR") => "#ff0000".into(),
        (_, "BOOL") => "on".into(),
        (_, "STYLE") => "dashed".into(),
        (_, "TEXT") => "Lunch".into(),
        _ => "1".into(),
    }
}

/// Whether `flag` is a setting of `kind`: given with a value it takes, to
/// an indicator of that kind at its defaults, it is taken rather than
/// refused, by the same code `chart indicator set` runs.
fn takes(parser: &mut clap::Command, flag: &super::spec::Flag, kind: IndicatorKind) -> bool {
    let mut line: Vec<String> = ["omacharts", "chart", "indicator", "set", kind.key()].map(String::from).to_vec();
    line.push(format!("--{}", flag.long));
    if flag.value.is_some() {
        line.push(sample(flag));
    }
    // A range for a session times' range flags to change.
    if matches!(flag.long, "from" | "to" | "name" | "zone") {
        line.extend(["--add-range".into(), "london".into()]);
    }
    let Ok(m) = parser.try_get_matches_from_mut(&line) else { return false };
    let Some(m) = m.subcommand_matches("chart").and_then(|m| m.subcommand_matches("indicator")) else { return false };
    let Ok(mut edits) = Edits::read(m) else { return false };
    if edits.touches_colours() {
        let theme = omacharts_engine::theme::builtin_themes().into_iter().next();
        let Some(theme) = theme else { return false };
        let scheme = omacharts_engine::BarColouring::default().scheme(&theme);
        edits.look = Some(ColourLook { theme, house: Default::default(), swapped: false, scheme });
    }
    let Ok(mut stored) = serde_json::to_value(Indicator::new(1, kind)) else { return false };
    edits.apply(&mut stored, kind).is_ok()
}

/// Every flag of the `indicator` verbs that changes a setting, with the
/// kinds it is a setting of, worked out once by [`takes`]: so what this
/// says a flag applies to is what the command does, and cannot drift.
pub(super) fn indicator_flag_kinds() -> &'static [(&'static str, Vec<IndicatorKind>)] {
    static TABLE: std::sync::OnceLock<Vec<(&'static str, Vec<IndicatorKind>)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut parser = parser::command_for(&["omacharts".into(), "chart".into()]);
        super::spec::INDICATOR_FLAGS
            .iter()
            .filter(|flag| !NOT_SETTINGS.contains(&flag.long))
            .map(|flag| (flag.long, IndicatorKind::ALL.into_iter().filter(|kind| takes(&mut parser, flag, *kind)).collect()))
            .collect()
    })
}

/// Every indicator kind, as `chart indicator kinds --json` and `surface
/// --json` give it: its key, name, category, what it needs, whether it has
/// a pane of its own, the flags that set it, and its settings at their
/// defaults as `indicator list --json` writes them.
pub(super) fn indicator_kinds_json() -> Vec<Value> {
    use omacharts_engine::indicators::Needs;
    IndicatorKind::ALL
        .into_iter()
        .map(|kind| {
            let flags: Vec<&str> = indicator_flag_kinds()
                .iter()
                .filter(|(_, kinds)| kinds.contains(&kind))
                .map(|(flag, _)| *flag)
                .collect();
            json!({
                "kind": kind.key(),
                "name": kind.name(),
                "category": kind.category().label(),
                "needs": match kind.needs() { Needs::Bars => "bars", Needs::VolumeAtPrice => "volume at price" },
                "ownPane": kind.in_own_pane(),
                "flags": flags,
                "defaults": serde_json::to_value(Indicator::new(1, kind)).map(|stored| stored["params"].clone()).unwrap_or(Value::Null),
            })
        })
        .collect()
}

/// `chart indicator kinds`: every kind there is.
fn indicator_kinds(as_json: bool) -> String {
    let kinds = indicator_kinds_json();
    if as_json {
        return format!("{}\n", json!({"kinds": kinds}));
    }
    let width = kinds.iter().filter_map(|kind| kind["kind"].as_str()).map(str::len).max().unwrap_or(0);
    kinds
        .iter()
        .map(|kind| {
            let needs = match kind["needs"].as_str() {
                Some("bars") | None => String::new(),
                Some(needs) => format!(", needs {needs}"),
            };
            let flags: Vec<String> =
                kind["flags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|flag| format!("--{flag}")).collect();
            format!(
                "{:width$}  {} ({}{needs})\n{:width$}  {}\n",
                kind["kind"].as_str().unwrap_or(""),
                kind["name"].as_str().unwrap_or(""),
                kind["category"].as_str().unwrap_or(""),
                "",
                flags.join(" "),
            )
        })
        .collect()
}

/// The setting flags given on an `indicator` command line.
fn given_settings(m: &clap::ArgMatches) -> Vec<&'static str> {
    super::spec::INDICATOR_FLAGS
        .iter()
        .map(|flag| flag.long)
        .filter(|long| !NOT_SETTINGS.contains(long) && m.try_contains_id(long).unwrap_or(false) && m.value_source(long).is_some())
        .collect()
}

/// A refusal of `flags` on `kind`, naming the kinds each one is a setting
/// of, after `why`.
fn refused_on(why: Fault, kind: IndicatorKind, given: &[&str]) -> Fault {
    let mut extra = Vec::new();
    for (flag, kinds) in indicator_flag_kinds() {
        if given.contains(flag) && !kinds.contains(&kind) {
            extra.push(match kinds.as_slice() {
                [] => format!("--{flag} is a setting of no indicator alone"),
                kinds => format!("--{flag} is for {}", kinds.iter().map(|kind| kind.key()).collect::<Vec<_>>().join(", ")),
            });
        }
    }
    match extra.is_empty() {
        true => why,
        false => Fault::new(why.code, format!("{}; {}", why.message, extra.join("; "))),
    }
}

/// The indicator kind an `indicator` verb names.
fn indicator_kind(m: &clap::ArgMatches, action: &str) -> Result<IndicatorKind, Fault> {
    let wanted = arg(m, "KIND")
        .ok_or_else(|| Fault::usage(format!("`indicator {action}` needs an indicator to {action}")))?
        .to_lowercase();
    IndicatorKind::ALL.into_iter().find(|k| k.key() == wanted).ok_or_else(|| {
        Fault::usage(format!(
            "{wanted:?} is not an indicator; try {}",
            IndicatorKind::ALL.map(|k| k.key()).join(", ")
        ))
    })
}

/// The kind of indicator a verb works on, from `indicators`: the KIND
/// given, or with `--id` and no KIND the kind of the one the id names,
/// since the id alone says which. A KIND the id's indicator is not is
/// refused rather than read as another indicator. `whose` names the list.
fn wanted_kind(
    m: &clap::ArgMatches,
    action: &str,
    indicators: &[Value],
    wanted: Option<u64>,
    whose: &str,
) -> Result<IndicatorKind, Fault> {
    let Some(id) = wanted.filter(|_| action != "add") else { return indicator_kind(m, action) };
    let named = indicators
        .iter()
        .find(|i| i["id"].as_u64() == Some(id))
        .and_then(|i| IndicatorKind::ALL.into_iter().find(|kind| is_kind(i, *kind)))
        .ok_or_else(|| Fault::not_found(format!("{whose} has no indicator {id}; `indicator list` gives the ids")))?;
    if arg(m, "KIND").is_none() {
        return Ok(named);
    }
    let given = indicator_kind(m, action)?;
    if given != named {
        return Err(Fault::usage(format!(
            "indicator {id} is {}, not {}; leave the kind out and --id alone says which",
            named.short_name(),
            given.short_name()
        )));
    }
    Ok(given)
}

/// Add, remove or reconfigure one indicator in a list of them.
///
/// One list, whoever it belongs to: a chart's and a template's are the same
/// shape and take the same flags, so they are changed by the same code and
/// cannot come to read a flag differently. `whose` is how a refusal names
/// the list — "this chart has no RSI".
/// The indicator `--id` names: a number from `indicator list`, or
/// `selected` for the one selected on chart `pane` in the window.
fn wanted_indicator(
    m: &clap::ArgMatches,
    selection: Option<&crate::cli::Selection>,
    pane: u32,
) -> Result<Option<u64>, Fault> {
    match arg(m, "id").map(String::as_str) {
        None => Ok(None),
        Some("selected") => match selection {
            None => Err(Fault::usage("a chart template has nothing selected; name the indicator with --id N".into())),
            Some(selection) => selection.indicator.map(|id| Some(id.into())).ok_or_else(|| {
                Fault::not_found(format!(
                    "no indicator is selected on chart {pane}; `chart indicator list` gives the ids"
                ))
            }),
        },
        Some(text) => text
            .parse::<u64>()
            .map(Some)
            .map_err(|_| Fault::usage(format!("{text:?} is not an indicator id; a number, or selected"))),
    }
}

fn edit_indicators(
    wanted_id: Option<u64>,
    action: &str,
    kind: IndicatorKind,
    edits: &Edits,
    indicators: &mut Vec<Value>,
    whose: &str,
) -> Result<String, Fault> {
    Ok(match action {
        // One Session Times holds every range; a second would shade the same
        // ETH twice, which only reads as the shading being too dark. And a
        // chart draws one footprint: a second is never seen.
        "add" if kind.one_per_chart() && indicators.iter().any(|i| is_kind(i, kind)) => {
            return Err(Fault::usage(match kind {
                IndicatorKind::SessionTimes => format!(
                    "{whose} already has Session Times; add a range to it with `indicator set session_times --add-range`"
                ),
                _ => format!(
                    "{whose} already has a {}, and draws only one; change it with `indicator set {}`",
                    kind.name(),
                    kind.key()
                ),
            }));
        }
        "add" => {
            let next = indicators
                .iter()
                .filter_map(|i| i["id"].as_u64())
                .max()
                .map(|id| id as u32 + 1)
                .unwrap_or(1);
            let mut added = serde_json::to_value(Indicator::new(next, kind))
                .map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
            edits.apply(&mut added, kind)?;
            let described = describe_indicator(&added);
            indicators.push(added);
            format!("added {described}")
        }
        "remove" => {
            let before = indicators.len();
            // With an id, that one; without, every one of the kind.
            indicators.retain(|i| !(is_kind(i, kind) && wanted_id.is_none_or(|id| i["id"].as_u64() == Some(id))));
            if indicators.len() == before {
                return Err(Fault::not_found(format!("{whose} has no {}", kind.short_name())));
            }
            format!("removed {}", kind.short_name())
        }
        "set" => {
            let matching: Vec<usize> = indicators
                .iter()
                .enumerate()
                .filter(|(_, i)| is_kind(i, kind))
                .filter(|(_, i)| wanted_id.is_none_or(|id| i["id"].as_u64() == Some(id)))
                .map(|(at, _)| at)
                .collect();
            let which = match matching.as_slice() {
                [one] => *one,
                [] => {
                    return Err(Fault::not_found(format!("{whose} has no {}", kind.short_name())))
                }
                many => {
                    return Err(Fault::ambiguous(format!(
                        "{whose} has {} of them; say which with --id {}",
                        many.len(),
                        many.iter()
                            .filter_map(|at| indicators.get(*at).and_then(|i| i["id"].as_u64()))
                            .map(|id| id.to_string())
                            .collect::<Vec<_>>()
                            .join(" or ")
                    )))
                }
            };
            if edits.is_empty() {
                return Err(Fault::usage(
                    "nothing to change; pass --period, --anchor, --rows, --color and so on \
                     (see `omacharts chart indicator --help`)"
                        .into(),
                ));
            }
            let Some(chosen) = indicators.get_mut(which) else {
                return Err(Fault::not_found(format!("{whose} has no {}", kind.short_name())));
            };
            edits.apply(chosen, kind)?;
            format!("set {}", describe_indicator(chosen))
        }
        other => return Err(Fault::usage(format!("{other:?} is not list, add, remove or set"))),
    })
}

/// A drawing `--id` names, given a KIND too: refused when it is another
/// kind, rather than changed or removed as though it were that one. The
/// KIND can be left out; the id alone says which.
fn drawing_is(drawing: &omacharts_engine::drawings::Drawing, kind: Option<omacharts_engine::drawings::Kind>) -> Result<(), Fault> {
    match kind {
        Some(kind) if kind != drawing.kind => Err(Fault::usage(format!(
            "drawing {} is {}, not {}; leave the kind out and --id alone says which",
            drawing.id,
            drawing.kind.key(),
            kind.key()
        ))),
        _ => Ok(()),
    }
}

/// What is drawn on a chart's symbol, from a terminal.
///
/// Drawings belong to the symbol rather than the chart, so the chart named
/// here is mostly the way to say which symbol: a line added through `pos:0`
/// showing AAPL is on every chart of AAPL that shares it, as one drawn by
/// hand would be. The exception is a local drawing, which stays with the
/// chart it was made on and is kept in the chart's own record. Anchors are a
/// moment and a price, the way the chart stores them; a look is either a
/// configuration number or properties given by hand, and colours are the
/// nine presets or a hex.
fn chart_drawing(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
    at: usize,
    pane: u32,
    selection: &crate::cli::Selection,
) -> Result<String, Fault> {
    use omacharts_engine::drawings::{Drawing, Kind, Scope, CONFIGURATIONS};

    let action = required(m, "ACTION")?.as_str();
    let kind = match arg(m, "KIND") {
        None => None,
        Some(text) => Some(
            Kind::from_key(text).ok_or_else(|| Fault::usage(format!("{text:?} is not line or rect")))?,
        ),
    };

    // The configurations are about every chart, so they come before the
    // chart is even looked at.
    if let Some(answer) = configurations_verb(store, m, as_json, action, kind)? {
        return Ok(answer);
    }

    let book = workspace.book(at)?.clone();
    let chart = charts::panes(&book)
        .iter()
        .find(|p| p["id"].as_u64() == Some(pane as u64))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let symbol = chart["symbol"].as_str().unwrap_or("").to_string();
    let suffix = chart["suffix"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    if symbol.is_empty() {
        return Err(Fault::refused("that chart has no symbol to draw on".into()));
    }
    let shows = charts::shows_drawings(&chart);
    // The chartbook's charts by name, whose drawings it shows when it shows
    // its chartbook's.
    let book_uids: Vec<String> =
        charts::panes(&book).iter().filter_map(|p| p["drawing_uid"].as_str().map(str::to_string)).collect();
    let sends = chart["sends_drawings"].as_bool().unwrap_or(true);
    let configs = store.drawing_configurations();
    let zone = chart_zone(store, &symbol, suffix.as_deref());

    // What this chart shows: the symbol's, when it is shown what other
    // charts send, and its own either way.
    let locals: Vec<Drawing> = chart["drawings"]
        .as_array()
        .map(|list| list.iter().filter_map(|d| serde_json::from_value(d.clone()).ok()).collect())
        .unwrap_or_default();
    let mine = chart["drawing_uid"].as_str().unwrap_or("").to_string();
    let shown = |store: &Store, locals: &[Drawing]| -> Vec<Drawing> {
        omacharts_engine::drawings::seen_by(&store.drawings(&symbol, suffix.as_deref()), locals, &mine, shows, &book_uids)
    };

    if action == "list" {
        let mut listed = shown(store, &locals);
        let selected = |d: &Drawing| d.id != 0 && selection.drawings.contains(&d.id);
        if flag(m, "selected") {
            listed.retain(|d| selected(d));
        }
        return match as_json {
            true => Ok(format!(
                "{{\"chart\":{pane},\"symbol\":{},\"shows_drawings\":{},\"show_drawings\":{},\"sends_drawings\":{sends},\"drawings\":[{}]}}\n",
                json!(spell(&symbol, suffix.as_deref())),
                shows.any(),
                json!(shows.key()),
                listed
                    .iter()
                    .map(|d| {
                        let mut row = drawing_json(d, &configs, zone);
                        row["selected"] = json!(selected(d));
                        row.to_string()
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            )),
            false if listed.is_empty() && flag(m, "selected") => {
                Ok(format!("nothing selected on {}\n", spell(&symbol, suffix.as_deref())))
            }
            false if listed.is_empty() => Ok(format!("nothing drawn on {}\n", spell(&symbol, suffix.as_deref()))),
            false => Ok(listed
                .iter()
                .map(|d| match selected(d) {
                    true => format!("{} · selected", describe_drawing(d, &configs, zone)),
                    false => describe_drawing(d, &configs, zone),
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n"),
        };
    }

    // Every flag is read and checked before anything is written, so one bad
    // anchor leaves the symbol's drawings exactly as they were.
    let from = anchor(m, "from", zone)?;
    let to = anchor(m, "to", zone)?;
    let corners = anchors(m, "point", zone)?;
    if corners.len() == 1 {
        return Err(Fault::usage(
            "a zig-zag needs at least two --point corners; one corner is not a drawing".into(),
        ));
    }
    // What a kind that has no corners of its own should hear, rather than
    // having them quietly dropped: four points on a rectangle is somebody
    // expecting a polygon.
    // A volume profile carries no words: there is no inside free of its
    // rows to put them in.
    let takes_no_text = |kind: omacharts_engine::DrawingKind| {
        Fault::usage(format!("a {} drawing takes no --text or --text-at", kind.label().to_lowercase()))
    };
    let not_a_path = || {
        Fault::usage("--point is a zig-zag's corners; every other kind is --from and --to".into())
    };
    let config = match arg(m, "config") {
        None => None,
        Some(text) => Some(
            text.parse::<u8>()
                .ok()
                .filter(|n| (1..=CONFIGURATIONS).contains(n))
                .ok_or_else(|| Fault::usage(format!("--config is a number from 1 to {CONFIGURATIONS}, not {text:?}")))?,
        ),
    };
    let mut style = StyleEdits::read(m)?;
    if style.colouring.is_some() {
        style.look = Some(ColourLook::load(store));
    }
    let words = TextEdits::read(m)?;
    // A risk/reward's target as a price, and its side: the two things said
    // of one that are the drawing's rather than its look's.
    let target = number(m, "target")?;
    let side = match arg(m, "side").map(|side| side.to_lowercase()).as_deref() {
        None => None,
        Some("long") => Some(true),
        Some("short") => Some(false),
        Some(other) => return Err(Fault::usage(format!("--side is long or short, not {other:?}"))),
    };
    if (target.is_some() || side.is_some()) && !matches!(action, "add" | "set") {
        return Err(Fault::usage(
            "--target and --side are said of one risk/reward, with `drawing add rr` or `drawing set`".into(),
        ));
    }
    if target.is_some() && style.position.ratio.is_some() {
        return Err(Fault::usage(
            "--target and --ratio both say where a risk/reward's target is; give one".into(),
        ));
    }
    if action == "set" && style.position.ratio.is_some() {
        return Err(Fault::usage(
            "--ratio is the shape a risk/reward is put down in; one already drawn keeps its own prices: move its target with --target, its entry with --from or its stop with --to".into(),
        ));
    }
    let scope = match arg(m, "scope") {
        None => None,
        Some(text) => Some(Scope::from_key(text).ok_or_else(|| {
            Fault::usage(format!("{text:?} is not a scope; try shared or local"))
        })?),
    };
    let order = match arg(m, "order").map(String::as_str) {
        None => None,
        Some("front") => Some(true),
        Some("back") => Some(false),
        Some(other) => return Err(Fault::usage(format!("{other:?} is not front or back"))),
    };
    let id = match arg(m, "id").map(String::as_str) {
        None => None,
        // The one selected in the window: one, since a change is made to
        // one drawing at a time here.
        Some("selected") => match selection.drawings.as_slice() {
            [one] => Some(*one),
            [] => return Err(Fault::not_found(format!("no drawing is selected on chart {pane}"))),
            many => {
                return Err(Fault::ambiguous(format!(
                    "{} drawings are selected on chart {pane}; say which with --id {}",
                    many.len(),
                    many.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(" or ")
                )))
            }
        },
        Some(text) => Some(text.parse::<i64>().map_err(|_| {
            Fault::usage(format!("--id takes a number from `drawing list`, or selected, not {text:?}"))
        })?),
    };

    // Where a drawing with this scope is kept, and the id it gets there.
    let mut locals = locals;
    let text = match action {
        "add" => {
            let kind = kind.ok_or_else(|| {
                Fault::usage("`drawing add` needs a kind: line, hline, arrow, zigzag, rect, ellipse, text, profile, avwap, fib or rr".into())
            })?;
            if !corners.is_empty() && !kind.is_path() {
                return Err(not_a_path());
            }
            if !kind.takes_text() && !words.is_empty() {
                return Err(takes_no_text(kind));
            }
            // Words sit at a point, so a text drawing takes one anchor and
            // uses it for both. A zig-zag given its corners has its ends
            // among them and needs no --from and --to of its own. Everything
            // else spans two.
            let (from, to) = match (kind.one_anchor(), corners.first(), corners.last()) {
                (_, Some(first), Some(last)) => (*first, *last),
                (true, ..) => {
                    let Some(at) = from.or(to) else {
                        return Err(Fault::usage(match kind.is_text() {
                            true => "`drawing add text` needs --from WHEN,PRICE: where the words go".into(),
                            false => "`drawing add avwap` needs --from WHEN,PRICE: the bar it starts from; the price is not read".into(),
                        }));
                    };
                    (at, at)
                }
                (false, ..) => match (from, to) {
                    (Some(from), Some(to)) => (from, to),
                    _ if kind.is_path() => {
                        return Err(Fault::usage(
                            "`drawing add zigzag` needs --point WHEN,PRICE for each corner, or --from and --to for a single leg".into(),
                        ))
                    }
                    _ => {
                        return Err(Fault::usage(
                            "`drawing add` needs --from and --to, each WHEN,PRICE".into(),
                        ))
                    }
                },
            };
            if kind.is_text() && words.words.as_deref().unwrap_or_default().is_empty() {
                return Err(Fault::usage(
                    "`drawing add text` needs --text: a text drawing with nothing to say draws nothing".into(),
                ));
            }
            let mut drawing = Drawing::new(kind, from, to);
            if !corners.is_empty() {
                drawing.set_corners(corners.clone());
            }
            drawing.origin = chart["drawing_uid"].as_str().map(str::to_string).filter(|u| !u.is_empty());
            drawing.follow(config.unwrap_or(1));
            if !style.is_empty() {
                style.check(drawing.kind)?;
                let kind = drawing.kind;
                drawing.edit_style(&configs, |s| style.apply(kind, s));
            }
            aim_position(&mut drawing, &configs, target, side)?;
            if !words.is_empty() {
                words.apply(&mut drawing);
            }
            drawing.scope = scope.unwrap_or(match sends {
                true => Scope::Shared,
                false => Scope::Local,
            });
            drawing.order = shown(store, &locals).iter().map(|d| d.order).max().unwrap_or(0);
            if drawing.is_local() {
                drawing.id = next_local_id(&locals);
                locals.push(drawing.clone());
                write_locals(workspace, at, pane, &locals)?;
            } else {
                let Some(id) = store.add_drawing(&symbol, suffix.as_deref(), &drawing) else {
                    return Err(Fault::new(super::EXIT_ERROR, "could not write the drawing down".into()));
                };
                drawing.id = id;
            }
            format!("drew {}", describe_drawing(&drawing, &configs, zone))
        }
        "set" => {
            let Some(id) = id else {
                return Err(Fault::usage("`drawing set` needs --id, from `drawing list`".into()));
            };
            if from.is_none()
                && to.is_none()
                && corners.is_empty()
                && config.is_none()
                && style.is_empty()
                && words.is_empty()
                && scope.is_none()
                && order.is_none()
                && target.is_none()
                && side.is_none()
            {
                return Err(Fault::usage(
                    "nothing to set: give --from, --to, --point, --config, --scope, --order, --text, or a property".into(),
                ));
            }
            let mut drawing = find_drawing(store, &symbol, suffix.as_deref(), &locals, id)?;
            drawing_is(&drawing, kind)?;
            // One written before it kept its target keeps the one it was
            // drawn with while its entry or its stop moves.
            drawing.settle_target(&configs);
            let was_local = drawing.is_local();
            if !drawing.kind.takes_text() && !words.is_empty() {
                return Err(takes_no_text(drawing.kind));
            }
            // Through `move_grip` rather than straight onto the field, so a
            // text drawing's two anchors stay the one point they are. A
            // risk/reward's are its entry and its stop, said outright: a
            // hand cannot pull the entry past the stop or the target, and
            // a command may put each anywhere that leaves a trade.
            if drawing.kind.is_position() {
                drawing.from = from.unwrap_or(drawing.from);
                drawing.to = to.unwrap_or(drawing.to);
            } else {
                if let Some(from) = from {
                    drawing.move_grip(omacharts_engine::Grip::From, from);
                }
                if let Some(to) = to {
                    drawing.move_grip(omacharts_engine::Grip::To, to);
                }
            }
            // Last, so that the path's own corners settle the ends rather
            // than the other way about.
            if !corners.is_empty() && !drawing.set_corners(corners.clone()) {
                return Err(not_a_path());
            }
            if let Some(n) = config {
                drawing.follow(n);
            }
            if !style.is_empty() {
                style.check(drawing.kind)?;
                let kind = drawing.kind;
                drawing.edit_style(&configs, |s| style.apply(kind, s));
            }
            aim_position(&mut drawing, &configs, target, side)?;
            if !words.is_empty() {
                words.apply(&mut drawing);
            }
            if drawing.kind.is_text() && !drawing.has_text() {
                return Err(Fault::usage(
                    "a text drawing with nothing to say draws nothing; `drawing remove` is the way to take it off".into(),
                ));
            }
            if let Some(scope) = scope {
                drawing.scope = scope;
            }
            if let Some(front) = order {
                let others = shown(store, &locals);
                let (lo, hi) = others.iter().fold((0i64, 0i64), |(lo, hi), d| (lo.min(d.order), hi.max(d.order)));
                drawing.order = if front { hi + 1 } else { lo - 1 };
            }
            // A drawing that changed sides moves house: out of where it was,
            // into where its scope now says.
            match (was_local, drawing.is_local()) {
                (true, true) => {
                    if let Some(slot) = locals.iter_mut().find(|d| d.id == id) {
                        *slot = drawing.clone();
                    }
                    write_locals(workspace, at, pane, &locals)?;
                }
                (false, false) => store.update_drawing(&drawing),
                (true, false) => {
                    locals.retain(|d| d.id != id);
                    write_locals(workspace, at, pane, &locals)?;
                    drawing.id = 0;
                    drawing.id = store
                        .add_drawing(&symbol, suffix.as_deref(), &drawing)
                        .ok_or_else(|| Fault::new(super::EXIT_ERROR, "could not write the drawing down".into()))?;
                }
                (false, true) => {
                    store.remove_drawing(id);
                    drawing.id = next_local_id(&locals);
                    locals.push(drawing.clone());
                    write_locals(workspace, at, pane, &locals)?;
                }
            }
            format!("set {}", describe_drawing(&drawing, &configs, zone))
        }
        "remove" => {
            let Some(id) = id else {
                return Err(Fault::usage("`drawing remove` needs --id, from `drawing list`".into()));
            };
            let found = find_drawing(store, &symbol, suffix.as_deref(), &locals, id)?;
            drawing_is(&found, kind)?;
            if found.is_local() {
                locals.retain(|d| d.id != id);
                write_locals(workspace, at, pane, &locals)?;
            } else {
                store.remove_drawing(id);
            }
            format!("removed {}", describe_drawing(&found, &configs, zone))
        }
        "clear" => {
            let count = shown(store, &locals).len();
            store.clear_drawings(&symbol, suffix.as_deref());
            locals.clear();
            write_locals(workspace, at, pane, &locals)?;
            format!("removed {count} drawing{}", if count == 1 { "" } else { "s" })
        }
        other => {
            return Err(Fault::usage(format!(
                "{other:?} is not list, add, set, remove, clear, configs, configure or reset-configs"
            )))
        }
    };

    workspace.save(store);
    let where_at = format!(
        "{text} on {} in {:?}",
        chart_label(workspace.book(at)?, pane),
        workspace.name_of(at)
    );
    said(as_json, json!({"chart": pane, "message": where_at}), where_at)
}

/// The three actions about configurations rather than drawings. `None` when
/// the action is about drawings.
fn configurations_verb(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    action: &str,
    kind: Option<omacharts_engine::DrawingKind>,
) -> Result<Option<String>, Fault> {
    use omacharts_engine::drawings::{Kind, CONFIGURATIONS};
    let kinds: Vec<Kind> = kind.map(|k| vec![k]).unwrap_or_else(|| Kind::ALL.to_vec());
    match action {
        "configs" => {
            let configs = store.drawing_configurations();
            if as_json {
                let rows: Vec<String> = kinds
                    .iter()
                    .flat_map(|kind| {
                        let configs = &configs;
                        (1..=CONFIGURATIONS).map(move |n| {
                            json!({
                                "kind": kind.key(),
                                "config": n,
                                "style": style_json(*kind, configs.of(*kind, n)),
                                "default": configs.is_default(*kind, n),
                            })
                            .to_string()
                        })
                    })
                    .collect();
                return Ok(Some(wrap_list("configurations", rows)));
            }
            let mut out = String::new();
            for kind in &kinds {
                for n in 1..=CONFIGURATIONS {
                    let tag = if configs.is_default(*kind, n) { "" } else { "  (edited)" };
                    out.push_str(&format!("{} {n}  {}{tag}\n", kind.key(), describe_style(*kind, configs.of(*kind, n))));
                }
            }
            Ok(Some(out))
        }
        "configure" => {
            let kind = kind.ok_or_else(|| Fault::usage("`drawing configure` needs a kind: line or rect".into()))?;
            let n = arg(m, "config")
                .ok_or_else(|| Fault::usage("`drawing configure` needs --config N".into()))?
                .parse::<u8>()
                .ok()
                .filter(|n| (1..=CONFIGURATIONS).contains(n))
                .ok_or_else(|| Fault::usage(format!("--config is a number from 1 to {CONFIGURATIONS}")))?;
            let mut edits = StyleEdits::read(m)?;
            if edits.colouring.is_some() {
                edits.look = Some(ColourLook::load(store));
            }
            if edits.is_empty() {
                return Err(Fault::usage("nothing to configure: give --color, --width, --arrow, --head, --border, --fill or --alpha".into()));
            }
            edits.check(kind)?;
            let mut configs = store.drawing_configurations();
            let mut style = configs.of(kind, n).clone();
            edits.apply(kind, &mut style);
            configs.set(kind, n, style.clone());
            store.set_drawing_configurations(&configs);
            let text = format!("{} configuration {n} is now {}", kind.label(), describe_style(kind, &style));
            Ok(Some(said(as_json, json!({"kind": kind.key(), "config": n, "style": style_json(kind, &style), "message": text}), text)?))
        }
        "reset-configs" => {
            let mut configs = store.drawing_configurations();
            for kind in &kinds {
                configs.reset(*kind);
            }
            store.set_drawing_configurations(&configs);
            let what = kinds.iter().map(|k| k.label().to_lowercase()).collect::<Vec<_>>().join(" and ");
            let text = format!("restored the default {what} configurations");
            Ok(Some(said(as_json, json!({"message": text}), text)?))
        }
        _ => Ok(None),
    }
}

/// A chart's local drawings get negative ids, below everything the store
/// hands out, so one number names a drawing wherever it lives.
/// Take back what this chart sent, or send what it has been keeping.
///
/// The window does the same thing when the switch is flicked there. Only
/// this chart's own move: each drawing remembers which chart made it, so a
/// switch here never withdraws another chart's work, and a drawing made
/// before charts had names belongs to none of them and stays put.
fn move_this_chart_s_drawings(store: &Store, chart: &mut Value, sends: bool) {
    use omacharts_engine::{Drawing, Scope};
    let symbol = chart["symbol"].as_str().unwrap_or("").to_string();
    if symbol.is_empty() {
        return;
    }
    let suffix = chart["suffix"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let suffix = suffix.as_deref();
    let mine = chart["drawing_uid"].as_str().unwrap_or("").to_string();
    let mut locals: Vec<Drawing> = chart["drawings"]
        .as_array()
        .map(|list| list.iter().filter_map(|d| serde_json::from_value(d.clone()).ok()).collect())
        .unwrap_or_default();

    match sends {
        true => {
            for mut drawing in locals.drain(..) {
                drawing.id = 0;
                drawing.scope = Scope::Shared;
                if !mine.is_empty() {
                    drawing.origin = Some(mine.clone());
                }
                store.add_drawing(&symbol, suffix, &drawing);
            }
        }
        false => {
            if mine.is_empty() {
                return;
            }
            let sent: Vec<Drawing> = store
                .drawings(&symbol, suffix)
                .into_iter()
                .filter(|d| d.origin.as_deref() == Some(mine.as_str()))
                .collect();
            for mut drawing in sent {
                store.remove_drawing(drawing.id);
                drawing.id = next_local_id(&locals);
                drawing.scope = Scope::Local;
                locals.push(drawing);
            }
        }
    }
    chart["drawings"] = json!(locals);
}

fn next_local_id(locals: &[omacharts_engine::Drawing]) -> i64 {
    locals.iter().map(|d| d.id).min().unwrap_or(0).min(0) - 1
}

/// Put a chart's local drawings back in its record.
fn write_locals(
    workspace: &mut Workspace,
    at: usize,
    pane: u32,
    locals: &[omacharts_engine::Drawing],
) -> Result<(), Fault> {
    let book = workspace.book_mut(at)?;
    let Some(target) = charts::pane_mut(book, pane) else {
        return Err(Fault::not_found(format!("chart {pane} is not in this chartbook")));
    };
    target["drawings"] = serde_json::to_value(locals).unwrap_or_else(|_| json!([]));
    Ok(())
}

/// A drawing by id, from the store or the chart's own.
fn find_drawing(
    store: &Store,
    symbol: &str,
    suffix: Option<&str>,
    locals: &[omacharts_engine::Drawing],
    id: i64,
) -> Result<omacharts_engine::Drawing, Fault> {
    let found = if id < 0 {
        locals.iter().find(|d| d.id == id).cloned()
    } else {
        store.drawings(symbol, suffix).into_iter().find(|d| d.id == id)
    };
    found.ok_or_else(|| Fault::not_found(format!("no drawing {id} on {}", spell(symbol, suffix))))
}

/// What `--target` and `--side` say of a risk/reward, done to it, and the
/// two things every risk/reward is checked for: a stop that is not its
/// entry, and a target past the entry from the stop. Any other kind is
/// refused the two flags and otherwise left alone.
///
/// One with no target yet, a new one given none, takes the one its look's
/// initial R:R puts it at. The side next, which mirrors the stop and the
/// target; then the target said outright.
fn aim_position(
    drawing: &mut omacharts_engine::Drawing,
    configs: &omacharts_engine::Configurations,
    target: Option<f64>,
    side: Option<bool>,
) -> Result<(), Fault> {
    if !drawing.kind.is_position() {
        return match target.is_some() || side.is_some() {
            true => Err(Fault::usage(format!(
                "--target and --side are a risk/reward's; a {} has none",
                drawing.kind.label().to_lowercase()
            ))),
            false => Ok(()),
        };
    }
    let (entry, stop) = (drawing.from.price, drawing.to.price);
    if entry == stop || !entry.is_finite() || !stop.is_finite() {
        return Err(Fault::usage(
            "a risk/reward's stop is --to's price and cannot be its entry, --from's: there would be nothing at risk".into(),
        ));
    }
    drawing.settle_target(configs);
    if let Some(long) = side {
        drawing.set_long(long);
    }
    if let Some(target) = target {
        drawing.target = Some(target);
    }
    let (entry, stop) = (drawing.from.price, drawing.to.price);
    let target = drawing.target_price(&drawing.style(configs).risk_reward);
    if (target - entry) * (entry - stop) <= 0.0 || !target.is_finite() {
        return Err(Fault::usage(format!(
            "the target, {target}, is not past the entry, {entry}, from the stop, {stop}: a {} makes money {} its entry",
            if drawing.is_long() { "long" } else { "short" },
            if drawing.is_long() { "above" } else { "below" },
        )));
    }
    Ok(())
}

fn drawing_json(d: &omacharts_engine::Drawing, configs: &omacharts_engine::Configurations, zone: Tz) -> Value {
    let mut out = drawing_json_of(d, configs, zone);
    // Only a risk/reward is a trade, so only a risk/reward says one: the
    // side, the three prices and the reward over the risk they make.
    if d.kind.is_position() {
        let target = d.target_price(&d.style(configs).risk_reward);
        let ratio = omacharts_engine::risk_reward::ratio_of(d.from.price, d.to.price, target);
        out["position"] = json!({
            "side": if d.is_long() { "long" } else { "short" },
            "entry": d.from.price,
            "stop": d.to.price,
            "target": target,
            "ratio": omacharts_engine::risk_reward::ratio_text(ratio),
        });
    }
    out
}

fn drawing_json_of(d: &omacharts_engine::Drawing, configs: &omacharts_engine::Configurations, zone: Tz) -> Value {
    json!({
        "id": d.id,
        "kind": d.kind.key(),
        "from": {"ts": d.from.ts, "when": spell_moment(d.from.ts, zone), "price": d.from.price},
        "to": {"ts": d.to.ts, "when": spell_moment(d.to.ts, zone), "price": d.to.price},
        // Only a zig-zag has corners of its own; for every other kind they
        // would be `from` and `to` said a second time.
        "corners": d.kind.is_path().then(|| d.corners().iter().map(|a| json!({
            "ts": a.ts, "when": spell_moment(a.ts, zone), "price": a.price,
        })).collect::<Vec<_>>()),
        "config": d.config,
        // Where a look of its own came from, for a drawing that has one.
        "started_from": d.started_from,
        "style": style_json(d.kind, d.style(configs)),
        "scope": d.scope.key(),
        "order": d.order,
        "text": d.has_text().then(|| json!({
            "words": d.text.plain_text(),
            // The same words as `--text` would take to make them, emphasis
            // and all, so a label can be read off one drawing and put on
            // another without going through the runs by hand.
            "markup": d.text.markup(),
            "at": d.text.at.key(),
            // The runs, so a reader can see where the bold is rather than
            // only that the characters are there. A plain label is one run.
            "spans": d.text.spans.iter().map(|span| json!({
                "text": span.text,
                "bold": span.bold,
                "italic": span.italic,
            })).collect::<Vec<_>>(),
        })),
    })
}

fn style_json(kind: omacharts_engine::DrawingKind, style: &omacharts_engine::Style) -> Value {
    let mut out = json!({
        "color": style.colour.spell(),
        // As drawn, its own or the kind's.
        "color_transparency": 1.0 - style.colour_strength(kind),
        // A retracement's thickness is its levels': the one they share, or
        // null when they differ.
        "width": match kind {
            omacharts_engine::DrawingKind::Fib => json!(style.fib.width()),
            _ => json!(style.width),
        },
        "arrow": style.arrow.key(),
        "head": style.head.key(),
        "border": style.border,
        "line_style": style.line_style.label().to_lowercase(),
        "select_by_border": style.edge_only,
        "fill": style.fill.spell(),
        "alpha": style.alpha,
        "text_color": style.text.colour.spell(),
        "text_transparency": 1.0 - style.text.strength(),
        // Null for the desktop's own font, which is a role rather than a
        // family and resolves differently on another machine.
        "font": style.text.family_name(),
        "font_size": style.text.clamped_size(),
    });
    // Only a volume profile has these, so only a volume profile says them.
    if kind == omacharts_engine::DrawingKind::Profile {
        let strengths = style.profile_strengths();
        out["profile"] = json!({
            "poc_color": style.profile.poc.spell(),
            "style": style.profile.shape.key(),
            "align": style.profile.align.key(),
            "value_area": style.profile.value_area,
            "transparency": 1.0 - style.profile_alpha(),
            // Each part as drawn, whether set apart or following the rows.
            "value_area_transparency": 1.0 - strengths.value_area,
            "outside_transparency": 1.0 - strengths.outside,
            "outline_transparency": 1.0 - strengths.outline_in(style.profile.shape),
            "poc_transparency": 1.0 - strengths.poc,
            "highlight_value_area": style.profile.highlight,
            // Null while it is the background's own.
            "value_area_color": style.profile.value_area_paint.as_ref().map(|paint| paint.spell()),
            "poc_width": style.profile.poc_width,
            "poc_style": style.profile.poc_style.label().to_lowercase(),
            "poc": style.profile.show_poc,
            // Null while automatic, as the study's.
            "rows": style.profile.rows,
            "method": style.profile.method.key(),
            // Null while it follows the chart's bars.
            "colouring": style.profile.colouring.map(|c| c.key()),
            "width": style.profile.drawn_width(),
        });
    }
    // And only an anchored VWAP has these.
    if kind == omacharts_engine::DrawingKind::Vwap {
        out["vwap"] = json!({
            "source": style.vwap.source.key(),
            "style": style.vwap.line.label().to_lowercase(),
            "bands": style.vwap.bands.iter().enumerate().map(|(n, band)| json!({
                "band": n + 1,
                "enabled": band.enabled,
                "deviations": band.deviations,
                // Null for the line's own colour, which it follows.
                "color": band.colour.as_ref().map(|paint| paint.spell()),
                "shaded": band.fill,
                "band_alpha": band.fill_alpha,
                "transparency": 1.0 - band.edge_alpha(),
                "width": band.stroke.width,
                "style": band.stroke.style.label().to_lowercase(),
            })).collect::<Vec<_>>(),
        });
    }
    // And only a risk/reward has these.
    if kind == omacharts_engine::DrawingKind::RiskReward {
        let look = &style.risk_reward;
        out["rr"] = json!({
            // The initial R:R, reward first: the shape a new one is put
            // down in.
            "ratio": format!("{}:{}", omacharts_engine::risk_reward::trimmed(look.reward), omacharts_engine::risk_reward::trimmed(look.risk)),
            // Null while it is Preferences' to say.
            "r_amount": look.r_amount,
            // Null while it follows how the charts write P&L.
            "pnl": look.pnl.map(|display| display.key()),
            "reward_color": look.reward_colour.spell(),
            "risk_color": look.risk_colour.spell(),
            "reward_transparency": 1.0 - look.reward_alpha,
            "risk_transparency": 1.0 - look.risk_alpha,
        });
    }
    // And only a retracement has these.
    if kind == omacharts_engine::DrawingKind::Fib {
        out["fib"] = json!({
            "fib_labels": style.fib.fib_labels,
            "price_labels": style.fib.price_labels,
            "levels": style.fib.levels.iter().map(|level| json!({
                "level": level.ratio,
                "enabled": level.enabled,
                // Null for the drawing's own colour, which it follows.
                "color": level.colour.as_ref().map(|paint| paint.spell()),
                "transparency": 1.0 - style.level_strength(level),
                "width": level.stroke.width,
                "style": level.stroke.style.label().to_lowercase(),
            })).collect::<Vec<_>>(),
        });
    }
    out
}

/// A drawing, said back in one line:
/// `#3 line  2026-09-01 180.50 → 2026-09-19 192.00  configuration 4 · global`.
fn describe_drawing(drawing: &omacharts_engine::Drawing, configs: &omacharts_engine::Configurations, zone: Tz) -> String {
    let look = match drawing.config {
        Some(n) => format!("configuration {n}"),
        None => describe_style(drawing.kind, drawing.style(configs)),
    };
    // What it says, in quotes, since a label is the thing somebody is
    // looking for in a list of six boxes. Trimmed to a line: the whole of a
    // paragraph belongs in `--json`, not in a line of a listing.
    let words = match drawing.has_text() {
        false => String::new(),
        true => format!("  {:?}", shorten(&drawing.text.markup().replace('\n', " "), 40)),
    };
    // A word is at one point, so saying the same moment twice would be noise;
    // an anchored VWAP is at one moment, and its price is the bars'.
    let span = match drawing.kind.one_anchor() {
        true if drawing.kind.reads_bars() => format!("from {}", spell_moment(drawing.from.ts, zone)),
        true => format!("{} {:.2}", spell_moment(drawing.from.ts, zone), drawing.from.price),
        false => format!(
            "{} {:.2} → {} {:.2}",
            spell_moment(drawing.from.ts, zone),
            drawing.from.price,
            spell_moment(drawing.to.ts, zone),
            drawing.to.price
        ),
    };
    format!(
        "#{} {}  {span}{words}  {look} · {}",
        drawing.id,
        drawing.kind.key(),
        drawing.scope.key()
    )
}

/// A string cut to `most` characters, with an ellipsis standing for the rest.
fn shorten(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        false => text.to_string(),
        true => text.chars().take(most.saturating_sub(1)).collect::<String>() + "…",
    }
}

/// A look in words: `amber, 2.5px, arrow at the end` for a line; `fill amber
/// at 0.16, edge amber 1px` for a rectangle.
fn describe_style(kind: omacharts_engine::DrawingKind, style: &omacharts_engine::Style) -> String {
    use omacharts_engine::drawings::{Arrow, ArrowHead, Kind};
    match kind {
        Kind::Line | Kind::Horizontal | Kind::Arrow | Kind::Zigzag => {
            let arrow = match (style.arrow, style.head) {
                (Arrow::None, _) => String::new(),
                (arrow, ArrowHead::Filled) => format!(", arrow {}", arrow.label().to_lowercase()),
                (arrow, head) => {
                    format!(", {} arrow {}", head.label().to_lowercase(), arrow.label().to_lowercase())
                }
            };
            format!("{}, {}px{}{arrow}", style.colour.spell(), style.width, pattern_words(style.line_style))
        }
        Kind::Rect | Kind::Ellipse => {
            let edge = match style.border {
                true => format!(", edge {} {}px{}", style.colour.spell(), style.width, pattern_words(style.line_style)),
                false => ", no edge".to_string(),
            };
            let held = if style.edge_only { ", selected by its border" } else { "" };
            format!("fill {} at {:.2}{edge}{held}", style.fill.spell(), style.alpha)
        }
        Kind::Text => describe_text_style(style),
        Kind::Profile => {
            let look = &style.profile;
            let area = match (look.highlight, &look.value_area_paint) {
                (false, _) => ", not set apart".to_string(),
                (true, Some(paint)) => format!(" in {}", paint.spell()),
                (true, None) => String::new(),
            };
            let rows = match look.rows {
                Some(rows) => format!(", {rows} rows"),
                None => String::new(),
            };
            let poc = match look.show_poc {
                true => format!("point of control {}", look.poc.spell()),
                false => "no point of control".to_string(),
            };
            let reach = match look.drawn_width() {
                w if w >= omacharts_engine::indicators::profile::MAX_WIDTH => String::new(),
                w => format!(", {:.0}% wide", w * 100.0),
            };
            // A delta has no value area, and is painted in its colouring.
            let measured = match look.method {
                omacharts_engine::drawings::ProfileMethod::Total => {
                    format!("value area {:.0}%{area}", look.value_area * 100.0)
                }
                omacharts_engine::drawings::ProfileMethod::Delta => match look.colouring {
                    Some(colouring) => format!("delta in {}", colouring.key()),
                    None => "delta".to_string(),
                },
            };
            format!(
                "{} {}{rows}, from the {}{reach}, {poc}, {measured}, transparency {:.0}%",
                style.colour.spell(),
                look.shape.key(),
                look.align.key(),
                (1.0 - style.profile_alpha()) * 100.0
            )
        }
        Kind::Vwap => {
            let shown: Vec<String> = style.vwap.shown().map(|band| format!("±{}σ", band.deviations)).collect();
            let bands = match shown.is_empty() {
                true => "no bands".to_string(),
                false => format!("bands {}", shown.join(" ")),
            };
            let pattern = match style.vwap.line {
                LineStyle::Solid => String::new(),
                other => format!(" {}", other.label().to_lowercase()),
            };
            format!("{}, {}px{pattern}, {}, {bands}", style.colour.spell(), style.width, style.vwap.source.key())
        }
        Kind::Fib => {
            let look = &style.fib;
            let shown: Vec<String> = look.enabled().map(|level| level.name()).collect();
            let levels = match shown.len() {
                0 => "no levels".to_string(),
                n if n == look.levels.len() => "every level".to_string(),
                _ => format!("levels {}", shown.join(" ")),
            };
            let width = match look.width() {
                Some(width) => format!("{width}px"),
                None => "mixed widths".to_string(),
            };
            let labels = match (look.fib_labels, look.price_labels) {
                (true, false) => "ratio labels",
                (true, true) => "ratio and price labels",
                (false, true) => "price labels",
                (false, false) => "no labels",
            };
            format!("{}, {width}, {levels}, {labels}", style.colour.spell())
        }
        Kind::RiskReward => {
            use omacharts_engine::risk_reward::trimmed;
            let look = &style.risk_reward;
            let own = match look.r_amount {
                Some(amount) => format!(", 1R = {}", trimmed(amount)),
                None => String::new(),
            };
            let pnl = match look.pnl {
                Some(display) => format!(", P&L {}", display.key()),
                None => String::new(),
            };
            format!(
                "{}:{}{own}{pnl}, reward {}, risk {}",
                trimmed(look.reward),
                trimmed(look.risk),
                look.reward_colour.spell(),
                look.risk_colour.spell()
            )
        }
    }
}

/// A pattern in a look said in words: nothing for solid.
fn pattern_words(pattern: LineStyle) -> String {
    match pattern {
        LineStyle::Solid => String::new(),
        other => format!(" {}", other.label().to_lowercase()),
    }
}

/// How a configuration sets words: the ink, the size, and the face when it is
/// not the desktop's.
fn describe_text_style(style: &omacharts_engine::Style) -> String {
    let face = match style.text.family_name() {
        Some(family) => format!(", {family}"),
        None => String::new(),
    };
    format!("{} {:.0}px{face}", style.text.colour.spell(), style.text.clamped_size())
}

/// The properties a command offered for a drawing or a configuration, read
/// and checked before any is written.
struct StyleEdits {
    colour: Option<omacharts_engine::Paint>,
    /// How solid the colour, the words, a band's edges and a level are
    /// drawn, as strengths; `Some(None)` is `default`.
    colour_alpha: Option<Option<f64>>,
    text_alpha: Option<Option<f64>>,
    band_line_alpha: Option<Option<f64>>,
    level_alpha: Option<Option<f64>>,
    width: Option<f64>,
    arrow: Option<omacharts_engine::Arrow>,
    head: Option<omacharts_engine::ArrowHead>,
    border: Option<bool>,
    fill: Option<omacharts_engine::Paint>,
    alpha: Option<f64>,
    text_colour: Option<omacharts_engine::Paint>,
    /// The face: `Some(Some(family))` for one by name, `Some(None)` for the
    /// desktop's own, which `--font system` is the way to ask for.
    font: Option<Option<String>>,
    font_size: Option<f64>,
    poc: Option<omacharts_engine::Paint>,
    shape: Option<omacharts_engine::drawings::ProfileShape>,
    align: Option<omacharts_engine::drawings::ProfileAlign>,
    value_area: Option<f64>,
    transparency: Option<f64>,
    /// How solid each part of a profile is drawn, set apart from its rows';
    /// `Some(None)` follows them again.
    parts: Parts,
    /// Whether a profile sets its value area apart.
    highlight: Option<bool>,
    /// The value area's own colour; `Some(None)` gives it back the
    /// background's.
    area_paint: Option<Option<omacharts_engine::Paint>>,
    poc_width: Option<f64>,
    /// A profile's rows: `Some(None)` for automatic, as the study's.
    rows: Option<Option<usize>>,
    /// Whether a profile draws its point of control.
    show_poc: Option<bool>,
    source: Option<omacharts_engine::drawings::VwapSource>,
    /// An anchored VWAP's line pattern.
    line: Option<LineStyle>,
    /// Which of its bands are drawn, by place from the line out.
    bands: Option<Vec<usize>>,
    /// The band the `--band-*` flags change, by place, or every one.
    band: Option<usize>,
    band_deviations: Option<f64>,
    band_shaded: Option<bool>,
    band_alpha: Option<f64>,
    /// `Some(None)` for the line's own colour.
    band_colour: Option<Option<omacharts_engine::Paint>>,
    band_width: Option<f64>,
    band_style: Option<LineStyle>,
    /// Which of a retracement's levels are drawn, by ratio.
    levels: Option<Vec<f64>>,
    /// The level the `--level-*` flags change, by ratio, or every one.
    level: Option<f64>,
    /// `Some(None)` for the drawing's own colour.
    level_colour: Option<Option<omacharts_engine::Paint>>,
    level_width: Option<f64>,
    level_style: Option<LineStyle>,
    fib_labels: Option<bool>,
    price_labels: Option<bool>,
    /// The pattern a line, a box's or an ellipse's edge, or a profile's
    /// outline is drawn in.
    line_style: Option<LineStyle>,
    /// Whether a box or an ellipse is taken by its edge alone.
    edge_only: Option<bool>,
    /// A volume profile's point of control's pattern.
    poc_style: Option<LineStyle>,
    /// What a volume profile's rows measure.
    method: Option<omacharts_engine::drawings::ProfileMethod>,
    /// How a delta's sides are painted; `Some(None)` for the chart's bars'.
    colouring: Option<Option<omacharts_engine::colouring::Colouring>>,
    /// What a delta's colours are worked out from, for `custom` to start
    /// from what was drawn: loaded only when a colouring is given.
    look: Option<ColourLook>,
    /// How much of its span a volume profile's longest row reaches.
    profile_width: Option<f64>,
    /// The study's names for a profile's outline: `--outline`,
    /// `--outline-color`, `--outline-width` and `--outline-style`, the same
    /// as `--border`, `--color`, `--width` and `--line-style` on one.
    outline: Option<bool>,
    outline_colour: Option<omacharts_engine::Paint>,
    outline_width: Option<f64>,
    outline_style: Option<LineStyle>,
    /// What only a risk/reward has.
    position: PositionEdits,
}

/// A risk/reward's own properties as a command offers them.
#[derive(Default)]
struct PositionEdits {
    /// Its initial R:R, the reward and the risk.
    ratio: Option<(f64, f64)>,
    /// What 1R is worth to it; `Some(None)` for Preferences' own.
    r_amount: Option<Option<f64>>,
    /// How its P&L is written; `Some(None)` for the charts' way.
    pnl: Option<Option<omacharts_engine::drawings::PnlDisplay>>,
    reward_colour: Option<omacharts_engine::Paint>,
    risk_colour: Option<omacharts_engine::Paint>,
    /// How solid each zone is filled, as strengths.
    reward_alpha: Option<f64>,
    risk_alpha: Option<f64>,
}

impl PositionEdits {
    fn read(
        m: &clap::ArgMatches,
        paint: &dyn Fn(&str) -> Result<Option<omacharts_engine::Paint>, Fault>,
    ) -> Result<PositionEdits, Fault> {
        use omacharts_engine::drawings::{PnlDisplay, MAX_R_AMOUNT, MAX_R_MULTIPLE, MIN_R_AMOUNT, MIN_R_MULTIPLE};
        let r_amount = match arg(m, "r-amount") {
            None => None,
            Some(text) if text.eq_ignore_ascii_case("settings") => Some(None),
            // Read as Preferences' own is: a positive number and nothing
            // else.
            Some(text) => match crate::trading::chart_pnl::parse_amount(text) {
                Ok(amount) if (MIN_R_AMOUNT..=MAX_R_AMOUNT).contains(&amount) => Some(Some(amount)),
                _ => {
                    return Err(Fault::usage(format!(
                        "{text:?} is not what 1R is worth; use a positive number, such as 500, or `settings` for Preferences' own"
                    )))
                }
            },
        };
        let pnl = match arg(m, "pnl") {
            None => None,
            Some(text) if text.eq_ignore_ascii_case("default") => Some(None),
            Some(text) => Some(Some(PnlDisplay::from_key(text).ok_or_else(|| {
                Fault::usage(format!("{text:?} is not a way to show a risk/reward's P&L; use default, money, r, ticks or hidden"))
            })?)),
        };
        let ratio = match arg(m, "ratio") {
            None => None,
            Some(text) => {
                let read = text.split_once(':').and_then(|(reward, risk)| {
                    let (reward, risk) = (reward.trim().parse::<f64>().ok()?, risk.trim().parse::<f64>().ok()?);
                    let fits = |n: f64| (MIN_R_MULTIPLE..=MAX_R_MULTIPLE).contains(&n);
                    (fits(reward) && fits(risk)).then_some((reward, risk))
                });
                Some(read.ok_or_else(|| {
                    Fault::usage(format!(
                        "{text:?} is not an R:R; give the reward and the risk with a colon between, such as 2:1 or 3:1.5"
                    ))
                })?)
            }
        };
        Ok(PositionEdits {
            ratio,
            r_amount,
            pnl,
            reward_colour: paint("reward-color")?,
            risk_colour: paint("risk-color")?,
            reward_alpha: bounded(m, "reward-transparency", 0.0, 1.0)?.map(|clear| 1.0 - clear),
            risk_alpha: bounded(m, "risk-transparency", 0.0, 1.0)?.map(|clear| 1.0 - clear),
        })
    }

    fn is_empty(&self) -> bool {
        self.ratio.is_none()
            && self.r_amount.is_none()
            && self.pnl.is_none()
            && self.reward_colour.is_none()
            && self.risk_colour.is_none()
            && self.reward_alpha.is_none()
            && self.risk_alpha.is_none()
    }

    fn apply(&self, look: &mut omacharts_engine::drawings::RiskRewardLook) {
        if let Some((reward, risk)) = self.ratio {
            (look.reward, look.risk) = (reward, risk);
        }
        if let Some(r_amount) = self.r_amount {
            look.r_amount = r_amount;
        }
        if let Some(pnl) = self.pnl {
            look.pnl = pnl;
        }
        if let Some(colour) = &self.reward_colour {
            look.reward_colour = colour.clone();
        }
        if let Some(colour) = &self.risk_colour {
            look.risk_colour = colour.clone();
        }
        if let Some(alpha) = self.reward_alpha {
            look.reward_alpha = alpha;
        }
        if let Some(alpha) = self.risk_alpha {
            look.risk_alpha = alpha;
        }
    }
}

impl StyleEdits {
    fn read(m: &clap::ArgMatches) -> Result<StyleEdits, Fault> {
        use omacharts_engine::drawings::{Arrow, ArrowHead, Paint, MAX_WIDTH, MIN_WIDTH};
        let paint = |id: &str| -> Result<Option<Paint>, Fault> {
            let Some(text) = arg(m, id) else { return Ok(None) };
            Paint::parse(text).map(Some).ok_or_else(|| {
                Fault::usage(format!(
                    "{text:?} is not a drawing colour; try up, down, blue, amber, violet, teal, orange, cyan, ink — or #rrggbb"
                ))
            })
        };
        // From nothing, which only an anchored VWAP takes — `check` says so
        // once the kind is known — since its line, like the study's, can be
        // left out to show only its bands.
        let width = match number(m, "width")? {
            None => None,
            Some(w) if (0.0..=MAX_WIDTH).contains(&w) && (w == 0.0 || w >= MIN_WIDTH) => Some(w),
            Some(w) => {
                return Err(Fault::usage(format!(
                    "--width is {w}, which is outside {MIN_WIDTH} to {MAX_WIDTH}"
                )))
            }
        };
        let arrow = match arg(m, "arrow") {
            None => None,
            Some(text) => Some(
                Arrow::from_key(text)
                    .ok_or_else(|| Fault::usage(format!("{text:?} is not an arrow; try none, end, start or both")))?,
            ),
        };
        let head = match arg(m, "head") {
            None => None,
            Some(text) => Some(
                ArrowHead::from_key(text)
                    .ok_or_else(|| Fault::usage(format!("{text:?} is not an arrowhead; try filled, open or barb")))?,
            ),
        };
        let border = match arg(m, "border").map(String::as_str) {
            None => None,
            Some("on") => Some(true),
            Some("off") => Some(false),
            Some(other) => return Err(Fault::usage(format!("--border is on or off, not {other:?}"))),
        };
        let font = arg(m, "font").map(|family| match family.eq_ignore_ascii_case("system") {
            true => None,
            false => Some(family.to_string()),
        });
        let shape = match arg(m, "profile-style") {
            None => None,
            Some(text) => Some(omacharts_engine::drawings::ProfileShape::from_key(text).ok_or_else(|| {
                Fault::usage(format!("{text:?} is not a profile style; use filled or outline"))
            })?),
        };
        let align = match arg(m, "align") {
            None => None,
            Some(text) => Some(omacharts_engine::drawings::ProfileAlign::from_key(text).ok_or_else(|| {
                Fault::usage(format!("{text:?} is not an alignment; use left or right"))
            })?),
        };
        let source = match arg(m, "source") {
            None => None,
            Some(text) => Some(omacharts_engine::drawings::VwapSource::from_key(text).ok_or_else(|| {
                Fault::usage(format!("{text:?} is not a price source; use hlc3, hl2, ohlc4 or close"))
            })?),
        };
        let pattern = |id: &str| -> Result<Option<LineStyle>, Fault> {
            use LineStyle;
            let Some(text) = arg(m, id) else { return Ok(None) };
            LineStyle::ALL
                .into_iter()
                .find(|style| style.label().eq_ignore_ascii_case(text))
                .map(Some)
                .ok_or_else(|| Fault::usage(format!("--{id} is solid, dashed or dotted, not {text:?}")))
        };
        let bands = match arg(m, "bands") {
            None => None,
            Some(text) => Some(read_bands(text)?),
        };
        let band = match arg(m, "band") {
            None => None,
            Some(text) => Some(read_bands(text).ok().filter(|at| at.len() == 1).map(|at| at[0]).ok_or_else(|| {
                Fault::usage(format!("--band is 1, 2 or 3, not {text:?}"))
            })?),
        };
        let band_colour = match arg(m, "band-color") {
            None => None,
            Some(text) if text.eq_ignore_ascii_case("line") => Some(None),
            Some(_) => Some(paint("band-color")?),
        };
        let band_shaded = match arg(m, "band-shaded").map(String::as_str) {
            None => None,
            Some("on") => Some(true),
            Some("off") => Some(false),
            Some(other) => return Err(Fault::usage(format!("--band-shaded is on or off, not {other:?}"))),
        };
        let band_deviations = bounded(
            m,
            "band-deviations",
            omacharts_engine::drawings::MIN_VWAP_DEVIATIONS,
            omacharts_engine::drawings::MAX_VWAP_DEVIATIONS,
        )?;
        // One multiple for one band: the three sit at different ones on
        // purpose, as the study's do.
        if band_deviations.is_some() && band.is_none() {
            return Err(Fault::usage("--band-deviations needs --band: the three bands sit at different multiples".into()));
        }
        let levels = match arg(m, "levels") {
            None => None,
            Some(text) => Some(read_fib_levels(text)?),
        };
        let level = match arg(m, "level") {
            None => None,
            Some(text) => Some(read_fib_level(text).ok_or_else(|| {
                Fault::usage(format!("--level is one of 0, 0.236, 0.382, 0.5, 0.618, 0.786 and 1, not {text:?}"))
            })?),
        };
        let level_colour = match arg(m, "level-color") {
            None => None,
            Some(text) if text.eq_ignore_ascii_case("drawing") => Some(None),
            Some(_) => Some(paint("level-color")?),
        };
        let switch = |id: &str| match arg(m, id).map(String::as_str) {
            None => Ok(None),
            Some("on") => Ok(Some(true)),
            Some("off") => Ok(Some(false)),
            Some(other) => Err(Fault::usage(format!("--{id} is on or off, not {other:?}"))),
        };
        let area_paint = match arg(m, "value-area-color").map(String::as_str) {
            Some("none") => Some(None),
            _ => paint("value-area-color")?.map(Some),
        };
        let method = match arg(m, "profile-method") {
            None => None,
            Some(text) => Some(omacharts_engine::drawings::ProfileMethod::from_key(text).ok_or_else(|| {
                Fault::usage(format!("{text:?} is not a calculation method; use total or delta"))
            })?),
        };
        let colouring = match arg(m, "colouring").map(String::as_str) {
            None => None,
            Some("chart" | "default") => Some(None),
            Some(text) => Some(Some(
                omacharts_engine::colouring::Colouring::from_key(text)
                    .ok_or_else(|| Fault::usage(format!("{text:?} is not a bar colouring")))?,
            )),
        };
        Ok(StyleEdits {
            method,
            colouring,
            look: None,
            profile_width: bounded(
                m,
                "profile-width",
                omacharts_engine::indicators::profile::MIN_WIDTH,
                omacharts_engine::indicators::profile::MAX_WIDTH,
            )?,
            outline: switch("outline")?,
            outline_colour: paint("outline-color")?,
            outline_width: bounded(m, "outline-width", MIN_WIDTH, MAX_WIDTH)?,
            outline_style: pattern("outline-style")?,
            line_style: pattern("line-style")?,
            edge_only: switch("select-by-border")?,
            poc_style: pattern("poc-style")?,
            levels,
            level,
            level_colour,
            level_width: bounded(m, "level-width", MIN_WIDTH, MAX_WIDTH)?,
            level_style: pattern("level-style")?,
            fib_labels: switch("fib-labels")?,
            price_labels: switch("price-labels")?,
            source,
            line: pattern("style")?,
            bands,
            band,
            band_deviations,
            band_shaded,
            band_alpha: bounded(m, "band-alpha", MIN_FILL_ALPHA, MAX_FILL_ALPHA)?,
            band_colour,
            band_width: bounded(m, "band-width", 0.0, MAX_WIDTH)?,
            band_style: pattern("band-style")?,
            poc: paint("poc-color")?,
            shape,
            align,
            value_area: bounded(m, "value-area", 0.1, 1.0)?,
            transparency: bounded(m, "transparency", 0.0, 1.0)?,
            parts: Parts::of(m)?,
            highlight: switch("highlight-value-area")?,
            area_paint,
            poc_width: bounded(m, "poc-width", MIN_WIDTH, MAX_WIDTH)?,
            rows: match arg(m, "rows") {
                None => None,
                Some(text) if text.eq_ignore_ascii_case("auto") => Some(None),
                Some(text) => Some(Some(text.parse::<usize>().map_err(|_| {
                    Fault::usage(format!(
                        "{text:?} is not a row count; use a number or `auto`"
                    ))
                })?)),
            },
            show_poc: switch("poc")?,
            position: PositionEdits::read(m, &paint)?,
            colour: paint("color")?,
            colour_alpha: Parts::part(m, "color-transparency")?,
            text_alpha: Parts::part(m, "text-transparency")?,
            band_line_alpha: Parts::part(m, "band-transparency")?,
            level_alpha: Parts::part(m, "level-transparency")?,
            width,
            arrow,
            head,
            border,
            fill: paint("fill")?,
            alpha: bounded(m, "alpha", MIN_FILL_ALPHA, MAX_FILL_ALPHA)?,
            text_colour: paint("text-color")?,
            font,
            font_size: bounded(
                m,
                "font-size",
                omacharts_engine::drawings::MIN_TEXT_SIZE,
                omacharts_engine::drawings::MAX_TEXT_SIZE,
            )?,
        })
    }

    fn is_empty(&self) -> bool {
        self.colour.is_none()
            && self.colour_alpha.is_none()
            && self.text_alpha.is_none()
            && self.width.is_none()
            && self.arrow.is_none()
            && self.head.is_none()
            && self.border.is_none()
            && self.fill.is_none()
            && self.alpha.is_none()
            && self.text_colour.is_none()
            && self.font.is_none()
            && self.font_size.is_none()
            && self.poc.is_none()
            && self.shape.is_none()
            && self.align.is_none()
            && self.value_area.is_none()
            && self.transparency.is_none()
            && self.parts.is_empty()
            && self.highlight.is_none()
            && self.area_paint.is_none()
            && self.poc_width.is_none()
            && self.rows.is_none()
            && self.show_poc.is_none()
            && self.source.is_none()
            && self.line.is_none()
            && self.bands.is_none()
            && self.band.is_none()
            && !self.edits_a_band()
            && self.levels.is_none()
            && self.level.is_none()
            && !self.edits_a_level()
            && self.fib_labels.is_none()
            && self.price_labels.is_none()
            && self.line_style.is_none()
            && self.edge_only.is_none()
            && self.poc_style.is_none()
            && !self.edits_a_profile_only()
            && self.position.is_empty()
    }

    /// Whether anything is said that only a volume profile drawing has a
    /// use for: what it measures, how a delta is painted, how far its rows
    /// reach, and the study's names for its outline.
    fn edits_a_profile_only(&self) -> bool {
        self.method.is_some()
            || self.colouring.is_some()
            || self.profile_width.is_some()
            || self.outline.is_some()
            || self.outline_colour.is_some()
            || self.outline_width.is_some()
            || self.outline_style.is_some()
    }

    /// Whether anything is said about the look of a retracement's level, as
    /// opposed to which are drawn.
    fn edits_a_level(&self) -> bool {
        self.level_colour.is_some()
            || self.level_alpha.is_some()
            || self.level_width.is_some()
            || self.level_style.is_some()
    }

    /// Whether anything is said about the look of a band, as opposed to
    /// which are drawn.
    fn edits_a_band(&self) -> bool {
        self.band_deviations.is_some()
            || self.band_shaded.is_some()
            || self.band_alpha.is_some()
            || self.band_line_alpha.is_some()
            || self.band_colour.is_some()
            || self.band_width.is_some()
            || self.band_style.is_some()
    }

    /// Refuse what this kind has not got rather than store it where nothing
    /// reads it: a line of no width is a line nobody can find, except on an
    /// anchored VWAP, whose bands are still there to see.
    fn check(&self, kind: omacharts_engine::DrawingKind) -> Result<(), Fault> {
        // A profile's parts have their own; words have --text-transparency.
        if self.colour_alpha.is_some()
            && matches!(kind, omacharts_engine::DrawingKind::Profile | omacharts_engine::DrawingKind::Text)
        {
            return Err(Fault::usage(format!(
                "--color-transparency is a line's or an edge's; a {} has none",
                kind.label().to_lowercase()
            )));
        }
        if self.width == Some(0.0) && kind != omacharts_engine::DrawingKind::Vwap {
            return Err(Fault::usage(format!(
                "--width 0 leaves only an anchored VWAP's bands; a {} needs {} to {}",
                kind.label().to_lowercase(),
                omacharts_engine::drawings::MIN_WIDTH,
                omacharts_engine::drawings::MAX_WIDTH
            )));
        }
        let vwap_only = self.source.is_some() || self.line.is_some() || self.bands.is_some() || self.band.is_some() || self.edits_a_band();
        if vwap_only && kind != omacharts_engine::DrawingKind::Vwap {
            return Err(Fault::usage(format!(
                "--source, --style and the --band flags are an anchored VWAP's; a {} has none",
                kind.label().to_lowercase()
            )));
        }
        if self.band.is_some() && !self.edits_a_band() {
            return Err(Fault::usage(
                "--band says which band the --band-* flags change; give one of them too".into(),
            ));
        }
        let fib_only = self.levels.is_some() || self.level.is_some() || self.edits_a_level()
            || self.fib_labels.is_some()
            || self.price_labels.is_some();
        if fib_only && kind != omacharts_engine::DrawingKind::Fib {
            return Err(Fault::usage(format!(
                "--levels, --fib-labels, --price-labels and the --level flags are a Fibonacci retracement's; a {} has none",
                kind.label().to_lowercase()
            )));
        }
        if self.level.is_some() && !self.edits_a_level() {
            return Err(Fault::usage(
                "--level says which level the --level-* flags change; give one of them too".into(),
            ));
        }
        use omacharts_engine::DrawingKind as K;
        if !self.position.is_empty() && kind != K::RiskReward {
            return Err(Fault::usage(format!(
                "--ratio, --r-amount, --pnl and the --reward- and --risk- colour flags are a risk/reward's; a {} has none",
                kind.label().to_lowercase()
            )));
        }
        let stroked = matches!(
            kind,
            K::Line | K::Horizontal | K::Arrow | K::Zigzag | K::Rect | K::Ellipse | K::Profile | K::Vwap | K::RiskReward
        );
        if self.line_style.is_some() && !stroked {
            let instead = match kind {
                K::Fib => "; its levels' is --level-style",
                _ => "",
            };
            return Err(Fault::usage(format!(
                "--line-style is a line's, a box's or an ellipse's edge, a profile's outline, an anchored VWAP's line or a risk/reward's entry; a {} has none{instead}",
                kind.label().to_lowercase()
            )));
        }
        if self.edge_only.is_some() && !matches!(kind, K::Rect | K::Ellipse) {
            return Err(Fault::usage(format!(
                "--select-by-border is a rectangle's or an ellipse's; a {} is taken by what is drawn already",
                kind.label().to_lowercase()
            )));
        }
        if self.poc_style.is_some() && kind != K::Profile {
            return Err(Fault::usage(format!(
                "--poc-style is a volume profile's; a {} has no point of control",
                kind.label().to_lowercase()
            )));
        }
        if self.edits_a_profile_only() && kind != K::Profile {
            return Err(Fault::usage(format!(
                "--profile-method, --colouring, --profile-width and the --outline flags are a volume profile's; a {} has none",
                kind.label().to_lowercase()
            )));
        }
        // Two names for one thing, given two answers.
        for (study, given, drawing, other) in [
            ("outline", self.outline.is_some(), "border", self.border.is_some()),
            ("outline-color", self.outline_colour.is_some(), "color", self.colour.is_some()),
            ("outline-width", self.outline_width.is_some(), "width", self.width.is_some()),
            ("outline-style", self.outline_style.is_some(), "line-style", self.line_style.is_some()),
        ] {
            if given && other {
                return Err(Fault::usage(format!("--{study} and --{drawing} are the same on a volume profile; give one")));
            }
        }
        Ok(())
    }

    fn apply(&self, kind: omacharts_engine::DrawingKind, style: &mut omacharts_engine::Style) {
        self.position.apply(&mut style.risk_reward);
        if let Some(colour) = &self.colour {
            style.colour = colour.clone();
        }
        if let Some(alpha) = self.colour_alpha {
            style.colour_alpha = alpha;
        }
        if let Some(alpha) = self.text_alpha {
            style.text.alpha = alpha;
        }
        if let Some(width) = self.width {
            // A retracement's thickness is its levels'.
            match kind {
                omacharts_engine::DrawingKind::Fib => style.fib.set_width(width),
                _ => style.width = width,
            }
        }
        if let Some(shown) = &self.levels {
            for level in style.fib.levels.iter_mut() {
                level.enabled = shown.iter().any(|ratio| omacharts_engine::drawings::same_ratio(*ratio, level.ratio));
            }
        }
        for level in style.fib.levels.iter_mut() {
            if self.level.is_some_and(|only| !omacharts_engine::drawings::same_ratio(only, level.ratio)) {
                continue;
            }
            if let Some(colour) = &self.level_colour {
                level.colour = colour.clone();
            }
            if let Some(alpha) = self.level_alpha {
                level.alpha = alpha;
            }
            if let Some(width) = self.level_width {
                level.stroke.width = width;
            }
            if let Some(pattern) = self.level_style {
                level.stroke.style = pattern;
            }
        }
        if let Some(on) = self.fib_labels {
            style.fib.fib_labels = on;
        }
        if let Some(on) = self.price_labels {
            style.fib.price_labels = on;
        }
        if let Some(arrow) = self.arrow {
            style.arrow = arrow;
        }
        if let Some(head) = self.head {
            style.head = head;
        }
        if let Some(border) = self.border {
            style.border = border;
        }
        if let Some(pattern) = self.line_style {
            style.line_style = pattern;
        }
        if let Some(on) = self.edge_only {
            style.edge_only = on;
        }
        if let Some(pattern) = self.poc_style {
            style.profile.poc_style = pattern;
        }
        if let Some(fill) = &self.fill {
            style.fill = fill.clone();
        }
        if let Some(alpha) = self.alpha {
            style.alpha = alpha;
        }
        if let Some(colour) = &self.text_colour {
            style.text.colour = colour.clone();
        }
        if let Some(font) = &self.font {
            style.text.family = font.clone();
        }
        if let Some(size) = self.font_size {
            style.text.size = size;
        }
        if let Some(poc) = &self.poc {
            style.profile.poc = poc.clone();
        }
        if let Some(shape) = self.shape {
            style.profile.shape = shape;
        }
        if let Some(align) = self.align {
            style.profile.align = align;
        }
        if let Some(share) = self.value_area {
            style.profile.value_area = share;
        }
        if let Some(clear) = self.transparency {
            style.set_profile_alpha(1.0 - clear);
        }
        let look = &mut style.profile;
        for (part, field) in [
            (self.parts.value_area, &mut look.value_area_alpha),
            (self.parts.outside, &mut look.outside_alpha),
            (self.parts.outline, &mut look.outline_alpha),
            (self.parts.poc, &mut look.poc_alpha),
        ] {
            if let Some(alpha) = part {
                *field = alpha;
            }
        }
        if let Some(on) = self.highlight {
            style.profile.highlight = on;
        }
        if let Some(paint) = &self.area_paint {
            style.profile.value_area_paint = paint.clone();
        }
        if let Some(width) = self.poc_width {
            style.profile.poc_width = width;
        }
        if let Some(rows) = self.rows {
            style.profile.rows = rows;
        }
        if let Some(on) = self.show_poc {
            style.profile.show_poc = on;
        }
        if let Some(method) = self.method {
            style.profile.method = method;
        }
        if let Some(colouring) = self.colouring {
            let drawn = self.look.as_ref().map(|look| look.profile_drawn(&style.profile)).unwrap_or_default();
            style.profile.colours_mut().pick(colouring, &drawn);
        }
        if let Some(share) = self.profile_width {
            style.profile.width = share;
        }
        if let Some(on) = self.outline {
            style.border = on;
        }
        if let Some(colour) = &self.outline_colour {
            style.colour = colour.clone();
        }
        if let Some(width) = self.outline_width {
            style.width = width;
        }
        if let Some(pattern) = self.outline_style {
            style.line_style = pattern;
        }
        if let Some(source) = self.source {
            style.vwap.source = source;
        }
        // --line-style is every line's pattern, an anchored VWAP's too;
        // --style, its older name there, is still read.
        let vwap_line = match kind {
            omacharts_engine::DrawingKind::Vwap => self.line.or(self.line_style),
            _ => self.line,
        };
        if let Some(line) = vwap_line {
            style.vwap.line = line;
        }
        if let Some(shown) = &self.bands {
            for (at, band) in style.vwap.bands.iter_mut().enumerate() {
                band.enabled = shown.contains(&at);
            }
        }
        for (at, band) in style.vwap.bands.iter_mut().enumerate() {
            if self.band.is_some_and(|only| only != at) {
                continue;
            }
            if let Some(deviations) = self.band_deviations {
                band.deviations = deviations;
            }
            if let Some(fill) = self.band_shaded {
                band.fill = fill;
            }
            if let Some(alpha) = self.band_alpha {
                band.fill_alpha = alpha;
            }
            if let Some(alpha) = self.band_line_alpha {
                band.line_alpha = alpha;
            }
            if let Some(colour) = &self.band_colour {
                band.colour = colour.clone();
            }
            if let Some(width) = self.band_width {
                band.stroke.width = width;
            }
            if let Some(style) = self.band_style {
                band.stroke.style = style;
            }
        }
    }
}

/// What a command said about the words themselves, as opposed to how they are
/// set.
///
/// Apart from [`StyleEdits`] because they are not a style: a configuration
/// says how words are set and never which words, so `--text` edits the
/// drawing and must not take it off the configuration it follows the way
/// `--text-color` does.
struct TextEdits {
    words: Option<String>,
    at: Option<omacharts_engine::Place>,
}

impl TextEdits {
    fn read(m: &clap::ArgMatches) -> Result<TextEdits, Fault> {
        let at = match arg(m, "text-at") {
            None => None,
            Some(text) => Some(omacharts_engine::Place::from_key(text).ok_or_else(|| {
                Fault::usage(format!(
                    "{text:?} is not a place; try center, top, bottom, left, right, or a corner like top-left"
                ))
            })?),
        };
        Ok(TextEdits { words: arg(m, "text").cloned(), at })
    }

    fn is_empty(&self) -> bool {
        self.words.is_none() && self.at.is_none()
    }

    /// Put them on the drawing. The runs are read back out of the one string
    /// a terminal can hand over: `**bold**`, `*italic*`, `***both***`, which
    /// is how emphasis survives a flag.
    fn apply(&self, drawing: &mut omacharts_engine::Drawing) {
        let mut text = drawing.text.clone();
        if let Some(words) = &self.words {
            text.spans = omacharts_engine::drawings::Text::from_markup(words).spans;
        }
        if let Some(at) = self.at {
            text.at = at;
        }
        drawing.set_text(text);
    }
}

/// A switch, as a command line says it back.
fn on_off(on: bool) -> &'static str {
    match on {
        true => "on",
        false => "off",
    }
}

/// A moment as a person would write it, in the chart's clock: the date alone
/// when it is midnight there, the minute otherwise.
fn spell_moment(ts: i64, zone: Tz) -> String {
    use chrono::TimeZone;
    match zone.timestamp_opt(ts, 0).single() {
        Some(at) if at.format("%H:%M").to_string() == "00:00" => at.format("%Y-%m-%d").to_string(),
        Some(at) => at.format("%Y-%m-%dT%H:%M").to_string(),
        None => ts.to_string(),
    }
}

/// `WHEN,PRICE` as an anchor. The moment is a date, a date and time — both
/// read in the chart's clock, which is the one its axis is labelled in — or
/// unix seconds; the price is a number.
fn anchor(m: &clap::ArgMatches, id: &str, zone: Tz) -> Result<Option<omacharts_engine::Anchor>, Fault> {
    match arg(m, id) {
        None => Ok(None),
        Some(text) => read_anchor(text, id, zone).map(Some),
    }
}

/// The same, for a flag that may be given more than once: a zig-zag's
/// corners, in the order they were typed.
fn anchors(m: &clap::ArgMatches, id: &str, zone: Tz) -> Result<Vec<omacharts_engine::Anchor>, Fault> {
    m.get_many::<String>(id)
        .into_iter()
        .flatten()
        .map(|text| read_anchor(text, id, zone))
        .collect()
}

/// The clock a chart of this symbol reads, as the settings say.
///
/// The whole inventory is read only when each chart keeps its exchange's
/// clock, which is the one case where which instrument it is matters.
fn chart_zone(store: &Store, symbol: &str, suffix: Option<&str>) -> Tz {
    let zone = crate::clock::zone(store);
    if zone != omacharts_engine::clock::ChartZone::Exchange {
        return zone.for_instrument(None);
    }
    let index = crate::inventory::everything();
    zone.for_instrument(index.find(symbol, suffix))
}

fn read_anchor(text: &str, id: &str, zone: Tz) -> Result<omacharts_engine::Anchor, Fault> {
    let bad = || Fault::usage(format!("--{id} takes WHEN,PRICE — like 2026-09-01,180.5 or 2026-09-01T14:30,180.5 — not {text:?}"));
    let (when, price) = text.rsplit_once(',').ok_or_else(bad)?;
    let price: f64 = price.trim().parse().map_err(|_| bad())?;
    let ts = read_when(when, id, zone).map_err(|_| bad())?;
    Ok(omacharts_engine::Anchor::new(ts, price))
}

/// A moment as a command types it: unix seconds, a day, or a day and a time
/// in the chart's clock.
fn read_when(text: &str, id: &str, zone: Tz) -> Result<i64, Fault> {
    use chrono::{NaiveDate, NaiveDateTime, TimeZone};
    let bad = || Fault::usage(format!("--{id} takes a moment like 2026-09-01 or 2026-09-01T14:30, not {text:?}"));
    let when = text.trim();
    if let Ok(seconds) = when.parse::<i64>() {
        Ok(seconds)
    } else if let Ok(at) = NaiveDateTime::parse_from_str(when, "%Y-%m-%dT%H:%M") {
        Ok(zone.from_local_datetime(&at).earliest().ok_or_else(bad)?.timestamp())
    } else if let Ok(day) = NaiveDate::parse_from_str(when, "%Y-%m-%d") {
        let at = day.and_hms_opt(0, 0, 0).ok_or_else(bad)?;
        Ok(zone.from_local_datetime(&at).earliest().ok_or_else(bad)?.timestamp())
    } else {
        Err(bad())
    }
}

/// Does this stored indicator have that kind?
///
/// `Params` is tagged by kind and the kind is also its own field, and a value
/// written by an older build may carry only one of them.
fn is_kind(stored: &Value, kind: IndicatorKind) -> bool {
    stored["kind"].as_str() == Some(kind.key())
        || stored["params"]["kind"].as_str() == Some(kind.key())
}

/// How a chart is named back to somebody who did not name it.
fn chart_label(book: &Value, pane: u32) -> String {
    let Some(found) = charts::panes(book).iter().find(|p| p["id"].as_u64() == Some(pane as u64))
    else {
        return format!("chart {pane}");
    };
    let at = charts::position_of(book, pane).map(|at| format!("pos:{at} ")).unwrap_or_default();
    format!(
        "{at}{} {}",
        spell(found["symbol"].as_str().unwrap_or("?"), found["suffix"].as_str()),
        found["timeframe"].as_str().unwrap_or("")
    )
}

/// The chartbook already showing `watchlist`, if it is not the one at `besides`.
///
/// A list belongs to one book. Which list the rail shows is written down
/// against whichever book was saved last, so two books claiming one would
/// fight over it — the window heals that by falling the shown book back to the
/// default, and a command that could cause it in the first place is worth
/// refusing instead.
///
/// The default watchlist is nobody's: it is the one that cannot be deleted and
/// where every fallback lands, so a rule that let one book keep it would leave
/// a second book with nowhere to be.
fn book_using(workspace: &Workspace, besides: usize, watchlist: i64) -> Option<String> {
    if watchlist == DEFAULT_WATCHLIST {
        return None;
    }
    (0..workspace.books().len())
        .filter(|at| *at != besides)
        .find(|at| workspace.books()[*at]["watchlist"].as_i64() == Some(watchlist))
        .map(|at| workspace.name_of(at))
}

/// Which watchlist a chartbook shows, where a person reads it.
///
/// Empty for a book written before the rail belonged to one: those fall back
/// to whatever the window was last showing, and naming a list they do not
/// actually hold would be a worse answer than naming none.
fn rail_label(store: &Store, book: &Value) -> String {
    let Some(id) = book["watchlist"].as_i64() else { return String::new() };
    match store.watchlists().into_iter().find(|(found, _)| *found == id) {
        Some((_, name)) => format!("watchlist {name:?}"),
        None => String::new(),
    }
}

fn describe_indicator(stored: &Value) -> String {
    let kind = stored["kind"].as_str().unwrap_or("?");
    // The indicators of time are described by what they cover rather than by
    // lengths, and the engine already says that the way the legend does.
    if let Some(found) = IndicatorKind::ALL.into_iter().find(|k| k.key() == kind)
        && found.category() == omacharts_engine::indicators::Category::Time
        && let Ok(indicator) = serde_json::from_value::<Indicator>(stored.clone())
    {
        return indicator.label();
    }
    let mut text = IndicatorKind::ALL
        .into_iter()
        .find(|k| k.key() == kind)
        .map(|k| k.short_name().to_string())
        .unwrap_or_else(|| kind.to_string());
    let mut lengths: Vec<String> = ["period", "fast", "slow", "signal", "k_smooth", "d_period"]
        .iter()
        .filter_map(|key| stored["params"][key].as_u64().map(|n| n.to_string()))
        .collect();
    // A Bollinger's multiple says as much about it as its period does, so it
    // goes in the same brackets. Only a Bollinger's: a VWAP's three bands sit
    // at three different multiples and none of them is the indicator's.
    if kind == IndicatorKind::Bollinger.key()
        && let Some(deviations) = stored["params"]["bands"]
            .as_array()
            .and_then(|bands| bands.first())
            .and_then(|band| band["deviations"].as_f64())
    {
        lengths.push(deviations.to_string());
    }
    if !lengths.is_empty() {
        text.push_str(&format!("({})", lengths.join(",")));
    }
    if let Some(reset) = stored["params"]["reset"].as_str() {
        text.push_str(&format!(" · {reset}"));
    }
    text
}

/// What a study's colours are worked out from on the command line, as the
/// chart works them out: the theme, the chart's colouring and whether
/// it is worn swapped, and the chart's bars for Default.
struct ColourLook {
    theme: omacharts_engine::theme::Theme,
    house: omacharts_engine::BarColouring,
    swapped: bool,
    scheme: omacharts_engine::BarScheme,
}

impl ColourLook {
    fn load(store: &Store) -> ColourLook {
        let theming = crate::theming::Theming::load(store);
        ColourLook { theme: theming.theme(), house: theming.colouring(), swapped: theming.swapped(), scheme: theming.bar_scheme() }
    }

    /// As `chart` wears its bars: its own colouring, swapped or not, which
    /// its studies' Default and presets follow.
    fn worn_by(mut self, chart: &Value) -> ColourLook {
        let look = stored_look(chart);
        self.house = look.colouring;
        self.swapped = look.swapped;
        self.scheme = look.colouring.scheme(&self.theme).worn(look.swapped, look.hollow_up);
        self
    }

    /// The colours a profile drawing's delta is drawn in now.
    fn profile_drawn(&self, look: &omacharts_engine::drawings::ProfileLook) -> Vec<String> {
        use omacharts_engine::colouring;
        let (up, down) = crate::ui::chart::delta_colours(colouring::base(look.colouring), &self.theme, self.house, self.swapped);
        let own = [look.buy_color.as_ref(), look.sell_color.as_ref()];
        let custom = colouring::is_custom(look.colouring, &own);
        vec![
            colouring::drawn(custom, own[0], &up, &self.theme).into_owned(),
            colouring::drawn(custom, own[1], &down, &self.theme).into_owned(),
        ]
    }

    /// The colour each of `indicator`'s roles is drawn in now.
    fn drawn(&self, indicator: &Indicator) -> Vec<String> {
        use omacharts_engine::colouring;
        if indicator.kind == IndicatorKind::Volume {
            let (up, down) = crate::ui::chart::volume_colours(indicator, &self.theme, &self.scheme, self.swapped);
            return vec![up, down];
        }
        let Some((chosen, own)) = indicator.params.colours() else { return Vec::new() };
        let (up, down) = crate::ui::chart::delta_colours(colouring::base(chosen), &self.theme, self.house, self.swapped);
        let custom = colouring::is_custom(chosen, &own);
        vec![
            colouring::drawn(custom, own[0], &up, &self.theme).into_owned(),
            colouring::drawn(custom, own[1], &down, &self.theme).into_owned(),
        ]
    }
}

/// Every parameter a command offered, read and checked before one is written.
struct Edits {
    period: Option<u64>,
    deviations: Option<f64>,
    fast: Option<u64>,
    slow: Option<u64>,
    signal: Option<u64>,
    signal_color: Option<ColorChoice>,
    k_smooth: Option<u64>,
    d_period: Option<u64>,
    d_color: Option<ColorChoice>,
    /// `Some(None)` is `never`, which only a cumulative delta takes.
    anchor: Option<Option<Reset>>,
    cvd_style: Option<omacharts_engine::indicators::cvd::Style>,
    rows: Option<Option<u64>>,
    /// A market profile's TPO period, in minutes.
    tpo_minutes: Option<u32>,
    /// A market profile's row height in ticks; `Some(None)` is `auto`.
    row_ticks: Option<Option<u32>>,
    tpo_style: Option<omacharts_engine::indicators::market::Style>,
    /// Whether a market profile marks its open and its close.
    open_close: Option<bool>,
    /// Whether a market profile always draws its newest profile expanded.
    expand_last: Option<bool>,
    /// Their colours; `Some(None)` is `none`, the theme's.
    open_color: Option<Option<ColorChoice>>,
    close_color: Option<Option<ColorChoice>>,
    /// How solid they are drawn, as `Parts` are; `Some(None)` is `default`.
    open_alpha: Option<Option<f64>>,
    close_alpha: Option<Option<f64>>,
    value_area: Option<f64>,
    /// Whether a volume profile sets its value area apart.
    highlight: Option<bool>,
    /// A volume profile's value area colour; `Some(None)` is `none`, the
    /// rows' own.
    value_area_color: Option<Option<ColorChoice>>,
    poc_color: Option<ColorChoice>,
    profile_style: Option<omacharts_engine::indicators::profile::Style>,
    align: Option<omacharts_engine::indicators::profile::Align>,
    profile_width: Option<f64>,
    profile_method: Option<omacharts_engine::indicators::profile::Method>,
    outline: Option<bool>,
    poc: Option<bool>,
    last_only: Option<bool>,
    outline_color: Option<ColorChoice>,
    outline_width: Option<f64>,
    poc_width: Option<f64>,
    outline_style: Option<LineStyle>,
    poc_style: Option<LineStyle>,
    signal_style: Option<LineStyle>,
    d_style: Option<LineStyle>,
    /// How much of the chart shows through a line, or a volume or market
    /// profile's rows: 0 solid.
    transparency: Option<f64>,
    /// How solid each part of a profile is drawn, set apart from its rows';
    /// `Some(None)` follows them again.
    parts: Parts,
    /// How solid a second line, a band's edges and volume's bars are
    /// drawn, as `parts` are; `Some(None)` is `default`.
    signal_alpha: Option<Option<f64>>,
    d_alpha: Option<Option<f64>>,
    band_line_alpha: Option<Option<f64>>,
    up_alpha: Option<Option<f64>>,
    down_alpha: Option<Option<f64>>,
    up_color: Option<ColorChoice>,
    down_color: Option<ColorChoice>,
    /// `Some(None)` puts a study back on the chart's own colouring; `custom` is each
    /// colour the study's own.
    colouring: Option<Option<omacharts_engine::colouring::Colouring>>,
    opacity: Option<f64>,
    color: Option<ColorChoice>,
    width: Option<f64>,
    style: Option<LineStyle>,
    height: Option<f64>,
    overbought: Option<f64>,
    oversold: Option<f64>,
    bands: Option<Vec<usize>>,
    band_alpha: Option<f64>,
    /// Session Times' ranges, counted from one as a command names them.
    add_range: Option<Preset>,
    remove_range: Option<usize>,
    range: Option<usize>,
    name: Option<String>,
    from: Option<u32>,
    to: Option<u32>,
    /// `Some(None)` puts a range back on the chart's own clock.
    zone: Option<Option<String>>,
    shade_alpha: Option<f64>,
    visible: Option<bool>,
    legend: Option<bool>,
    /// The order flow indicators' buying and selling colours; `Some(None)`
    /// is `none`, the colouring's own.
    buy_color: Option<Option<ColorChoice>>,
    sell_color: Option<Option<ColorChoice>>,
    /// The theme and the colourings a study's colours are worked out from,
    /// for a colour given over a preset: loaded only when one is.
    look: Option<ColourLook>,
    /// How solid each is drawn, as `Parts` are; `Some(None)` is `default`.
    buy_alpha: Option<Option<f64>>,
    sell_alpha: Option<Option<f64>>,
    /// The bar width a footprint is drawn from, in pixels.
    /// Whether a footprint's rows are filled by their strength.
    intensity: Option<bool>,
    /// Whether a footprint's rows have their figures written in them.
    numbers: Option<bool>,
    /// A footprint's volume profile: on or off, its colour (`Some(None)`
    /// for its default), how solid (`Some(None)` for its default), and
    /// whether its totals are written.
    profile: Option<bool>,
    profile_color: Option<Option<ColorChoice>>,
    profile_alpha: Option<Option<f64>>,
    profile_numbers: Option<bool>,
    /// The sizes a large order is bigger than, in and out of regular hours.
    rth_threshold: Option<u64>,
    eth_threshold: Option<u64>,
    /// What a large order's bubble is sized against.
    size_against: Option<omacharts_engine::indicators::flow::Compare>,
    /// Whether prints of one moment and one side are one order.
    combine: Option<bool>,
}

/// `on` or `off`, as a switch flag is given.
fn switch(m: &clap::ArgMatches, id: &str) -> Result<Option<bool>, Fault> {
    match arg(m, id).map(String::as_str) {
        None => Ok(None),
        Some("on") => Ok(Some(true)),
        Some("off") => Ok(Some(false)),
        Some(other) => Err(Fault::usage(format!("--{id} is on or off, not {other:?}"))),
    }
}

/// A large order's threshold: a whole number of contracts, nought or more.
fn threshold(m: &clap::ArgMatches, id: &str) -> Result<Option<u64>, Fault> {
    let Some(text) = arg(m, id) else { return Ok(None) };
    let most = crate::ui::chart_settings::LARGE_MAX_THRESHOLD;
    match text.parse::<u64>() {
        Ok(size) if size <= most => Ok(Some(size)),
        _ => Err(Fault::usage(format!("--{id} takes a whole number of contracts from 0 to {most}, not {text:?}"))),
    }
}

/// A time of day as `--from` or `--to` was given it.
fn time_of_day(m: &clap::ArgMatches, id: &str) -> Result<Option<u32>, Fault> {
    match arg(m, id) {
        None => Ok(None),
        Some(text) => omacharts_engine::clock::parse_time(text).map(Some).ok_or_else(|| {
            Fault::usage(format!("--{id} takes a time of day such as 9am, 09:30 or 2130, not {text:?}"))
        }),
    }
}

/// A line's pattern as `--style` and its kin are given it.
fn line_style(m: &clap::ArgMatches, id: &str) -> Result<Option<LineStyle>, Fault> {
    match arg(m, id) {
        None => Ok(None),
        Some(text) => LineStyle::ALL
            .into_iter()
            .find(|s| serde_json::to_value(s).ok().as_ref().and_then(Value::as_str) == Some(text.as_str()))
            .map(Some)
            .ok_or_else(|| Fault::usage(format!("--{id} is solid, dashed or dotted, not {text:?}"))),
    }
}

/// A range's place in the list, from one, as a command counts.
fn place(m: &clap::ArgMatches, id: &str) -> Result<Option<usize>, Fault> {
    match arg(m, id) {
        None => Ok(None),
        Some(text) => match text.parse::<usize>() {
            Ok(n) if n >= 1 => Ok(Some(n - 1)),
            _ => Err(Fault::usage(format!("--{id} takes a range's number, from 1, not {text:?}"))),
        },
    }
}

impl Edits {
    fn read(m: &clap::ArgMatches) -> Result<Edits, Fault> {
        Ok(Edits {
            period: count(m, "period")?,
            // Nought is a band on the line, which is a real if useless answer,
            // so the floor is nought and not the engine's own. The ceiling is
            // the engine's, as the height's and the shading's are.
            //
            // Adding nought turns a negative nought into a positive one.
            // `-0.0` is inside the range and is the same band as `0.0`, but it
            // is written down as it was given and comes back out in the
            // indicator's own name, so a chart ends up labelled `BB(20,-0)`.
            deviations: bounded(m, "deviations", 0.0, MAX_DEVIATIONS)?.map(|wanted| wanted + 0.0),
            fast: count(m, "fast")?,
            slow: count(m, "slow")?,
            signal: count(m, "signal")?,
            signal_color: colour(m, "signal-color")?,
            k_smooth: count(m, "k-smooth")?,
            d_period: count(m, "d-period")?,
            d_color: colour(m, "d-color")?,
            anchor: match arg(m, "anchor").map(String::as_str) {
                None => None,
                Some("never") => Some(None),
                Some(text) => Some(Some(Reset::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not an anchor; try session or week"))
                })?)),
            },
            cvd_style: match arg(m, "cvd-style") {
                None => None,
                Some(text) => Some(omacharts_engine::indicators::cvd::Style::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not a cumulative delta style; use candles or line"))
                })?),
            },
            rows: match arg(m, "rows") {
                None => None,
                Some(text) if text.eq_ignore_ascii_case("auto") => Some(None),
                Some(text) => Some(Some(text.parse::<u64>().map_err(|_| {
                    Fault::usage(format!("{text:?} is not a row count; use a number or `auto`"))
                })?)),
            },
            tpo_minutes: match arg(m, "tpo-minutes") {
                None => None,
                Some(text) => {
                    use omacharts_engine::indicators::market::{MAX_MINUTES, MIN_MINUTES};
                    Some(text.parse::<u32>().ok().filter(|n| (MIN_MINUTES..=MAX_MINUTES).contains(n)).ok_or_else(|| {
                        Fault::usage(format!("--tpo-minutes takes minutes from {MIN_MINUTES} to {MAX_MINUTES}, not {text:?}"))
                    })?)
                }
            },
            row_ticks: match arg(m, "row-ticks") {
                None => None,
                Some(text) if text.eq_ignore_ascii_case("auto") => Some(None),
                Some(text) => {
                    use omacharts_engine::indicators::market::MAX_ROW_TICKS;
                    Some(Some(text.parse::<u32>().ok().filter(|n| (1..=MAX_ROW_TICKS).contains(n)).ok_or_else(|| {
                        Fault::usage(format!("--row-ticks takes ticks from 1 to {MAX_ROW_TICKS}, or `auto`, not {text:?}"))
                    })?))
                }
            },
            tpo_style: match arg(m, "tpo-style") {
                None => None,
                Some(text) => Some(omacharts_engine::indicators::market::Style::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not a market profile style; use letters or blocks"))
                })?),
            },
            open_close: match arg(m, "open-close").map(String::as_str) {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Fault::usage(format!("--open-close is on or off, not {other:?}"))),
            },
            expand_last: match arg(m, "expand-last").map(String::as_str) {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Fault::usage(format!("--expand-last is on or off, not {other:?}"))),
            },
            open_color: match arg(m, "open-color").map(String::as_str) {
                Some("none") => Some(None),
                _ => colour(m, "open-color")?.map(Some),
            },
            close_color: match arg(m, "close-color").map(String::as_str) {
                Some("none") => Some(None),
                _ => colour(m, "close-color")?.map(Some),
            },
            open_alpha: Parts::part(m, "open-transparency")?,
            close_alpha: Parts::part(m, "close-transparency")?,
            value_area: bounded(m, "value-area", 0.0, 1.0)?,
            highlight: match arg(m, "highlight-value-area").map(String::as_str) {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Fault::usage(format!("--highlight-value-area is on or off, not {other:?}"))),
            },
            value_area_color: match arg(m, "value-area-color").map(String::as_str) {
                Some("none") => Some(None),
                _ => colour(m, "value-area-color")?.map(Some),
            },
            poc_color: colour(m, "poc-color")?,
            outline: match arg(m, "outline").map(String::as_str) {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Fault::usage(format!("--outline is on or off, not {other:?}"))),
            },
            poc: match arg(m, "poc").map(String::as_str) {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Fault::usage(format!("--poc is on or off, not {other:?}"))),
            },
            last_only: match arg(m, "last-only").map(String::as_str) {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Fault::usage(format!("--last-only is on or off, not {other:?}"))),
            },
            outline_color: colour(m, "outline-color")?,
            outline_width: bounded(m, "outline-width", MIN_OUTLINE_WIDTH, MAX_OUTLINE_WIDTH)?,
            poc_width: bounded(m, "poc-width", MIN_OUTLINE_WIDTH, MAX_OUTLINE_WIDTH)?,
            outline_style: line_style(m, "outline-style")?,
            poc_style: line_style(m, "poc-style")?,
            signal_style: line_style(m, "signal-style")?,
            d_style: line_style(m, "d-style")?,
            transparency: bounded(m, "transparency", 0.0, 1.0)?,
            parts: Parts::of(m)?,
            signal_alpha: Parts::part(m, "signal-transparency")?,
            d_alpha: Parts::part(m, "d-transparency")?,
            band_line_alpha: Parts::part(m, "band-transparency")?,
            up_alpha: Parts::part(m, "up-transparency")?,
            down_alpha: Parts::part(m, "down-transparency")?,
            profile_style: match arg(m, "profile-style") {
                None => None,
                Some(text) => Some(omacharts_engine::indicators::profile::Style::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not a profile style; use filled or outline"))
                })?),
            },
            align: match arg(m, "align") {
                None => None,
                Some(text) => Some(omacharts_engine::indicators::profile::Align::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not an alignment; use left or right"))
                })?),
            },
            profile_width: bounded(
                m,
                "profile-width",
                omacharts_engine::indicators::profile::MIN_WIDTH,
                omacharts_engine::indicators::profile::MAX_WIDTH,
            )?,
            profile_method: match arg(m, "profile-method") {
                None => None,
                Some(text) => Some(omacharts_engine::indicators::profile::Method::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not a calculation method; use total or delta"))
                })?),
            },
            up_color: colour(m, "up-color")?,
            down_color: colour(m, "down-color")?,
            colouring: match arg(m, "colouring").map(String::as_str) {
                None => None,
                Some("chart" | "default") => Some(None),
                Some(text) => Some(Some(omacharts_engine::colouring::Colouring::from_key(text).ok_or_else(
                    || Fault::usage(format!("{text:?} is not a bar colouring")),
                )?)),
            },
            opacity: bounded(m, "opacity", omacharts_engine::indicators::MIN_VOLUME_OPACITY, 1.0)?,
            color: colour(m, "color")?,
            width: number(m, "width")?,
            // --line-style, as on a drawing; --style, the older name, too.
            style: match arg(m, "line-style").or_else(|| arg(m, "style")) {
                None => None,
                Some(text) => Some(
                    LineStyle::ALL
                        .into_iter()
                        .find(|s| serde_json::to_value(s).ok().as_ref().and_then(Value::as_str) == Some(text.as_str()))
                        .ok_or_else(|| Fault::usage(format!("{text:?} is not a line style")))?,
                ),
            },
            // The range the engine clamps to rather than a wider one of our own:
            // a height it quietly brings back reads as the command having
            // worked, and the number it was given is not the one on screen.
            height: bounded(m, "height", MIN_PANE_SHARE, MAX_PANE_SHARE)?,
            // The strip runs 0 to 100 and a level is drawn across it; one
            // past either end is a line nowhere on the chart.
            overbought: bounded(m, "overbought", 0.0, 100.0)?,
            oversold: bounded(m, "oversold", 0.0, 100.0)?,
            bands: match arg(m, "bands") {
                None => None,
                Some(text) if text.eq_ignore_ascii_case("none") => Some(Vec::new()),
                Some(text) => Some(
                    text.split(',')
                        .map(|part| {
                            part.trim().parse::<usize>().ok().filter(|n| (1..=3).contains(n)).map(|n| n - 1)
                        })
                        .collect::<Option<Vec<usize>>>()
                        .ok_or_else(|| {
                            Fault::usage(format!("{text:?} is not a band list; try 1,2 or none"))
                        })?,
                ),
            },
            // The engine's own ends rather than a narrower pair of our own,
            // for the same reason as the height above: a figure it would
            // quietly bring back reads as the command having worked.
            band_alpha: bounded(m, "band-alpha", MIN_FILL_ALPHA, MAX_FILL_ALPHA)?,
            add_range: match arg(m, "add-range") {
                None => None,
                Some(text) => Some(Preset::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not a range; try eth, rth, london or custom"))
                })?),
            },
            remove_range: place(m, "remove-range")?,
            range: place(m, "range")?,
            shade_alpha: bounded(m, "shade-alpha", MIN_ALPHA, MAX_ALPHA)?,
            name: arg(m, "name").map(|n| n.trim().to_string()),
            from: time_of_day(m, "from")?,
            to: time_of_day(m, "to")?,
            zone: match arg(m, "zone") {
                None => None,
                Some(text) if text.eq_ignore_ascii_case("chart") => Some(None),
                Some(text) => Some(Some(
                    text.parse::<chrono_tz::Tz>()
                        .map_err(|_| {
                            Fault::usage(format!(
                                "{text:?} is not a time zone; use an IANA name such as Europe/London, or `chart`"
                            ))
                        })?
                        .name()
                        .to_string(),
                )),
            },
            visible: arg(m, "visible").map(|v| v == "on"),
            legend: arg(m, "legend").map(|v| v == "on"),
            buy_color: match arg(m, "buy-color").map(String::as_str) {
                Some("none") => Some(None),
                _ => colour(m, "buy-color")?.map(Some),
            },
            sell_color: match arg(m, "sell-color").map(String::as_str) {
                Some("none") => Some(None),
                _ => colour(m, "sell-color")?.map(Some),
            },
            look: None,
            buy_alpha: Parts::part(m, "buy-transparency")?,
            sell_alpha: Parts::part(m, "sell-transparency")?,
            intensity: switch(m, "intensity")?,
            numbers: switch(m, "numbers")?,
            profile: switch(m, "profile")?,
            profile_color: match arg(m, "profile-color").map(String::as_str) {
                Some("default") => Some(None),
                _ => colour(m, "profile-color")?.map(Some),
            },
            profile_alpha: Parts::part(m, "profile-transparency")?,
            profile_numbers: switch(m, "profile-numbers")?,
            rth_threshold: threshold(m, "rth-threshold")?,
            eth_threshold: threshold(m, "eth-threshold")?,
            size_against: match arg(m, "size-against") {
                None => None,
                Some(text) => Some(omacharts_engine::indicators::flow::Compare::from_key(text).ok_or_else(|| {
                    Fault::usage(format!("{text:?} is not what a bubble or a footprint is sized against; use visible, session or hours"))
                })?),
            },
            combine: switch(m, "combine")?,
        })
    }

    fn is_empty(&self) -> bool {
        self.period.is_none()
            && self.deviations.is_none()
            && self.fast.is_none()
            && self.slow.is_none()
            && self.signal.is_none()
            && self.signal_color.is_none()
            && self.k_smooth.is_none()
            && self.d_period.is_none()
            && self.d_color.is_none()
            && self.anchor.is_none()
            && self.cvd_style.is_none()
            && self.rows.is_none()
            && self.tpo_minutes.is_none()
            && self.row_ticks.is_none()
            && self.tpo_style.is_none()
            && self.open_close.is_none()
            && self.expand_last.is_none()
            && self.open_color.is_none()
            && self.close_color.is_none()
            && self.open_alpha.is_none()
            && self.close_alpha.is_none()
            && self.value_area.is_none()
            && self.highlight.is_none()
            && self.value_area_color.is_none()
            && self.poc_color.is_none()
            && self.profile_style.is_none()
            && self.align.is_none()
            && self.profile_width.is_none()
            && self.profile_method.is_none()
            && self.outline.is_none()
            && self.last_only.is_none()
            && self.outline_color.is_none()
            && self.outline_width.is_none()
            && self.poc_width.is_none()
            && self.outline_style.is_none()
            && self.poc_style.is_none()
            && self.signal_style.is_none()
            && self.d_style.is_none()
            && self.transparency.is_none()
            && self.parts.is_empty()
            && self.signal_alpha.is_none()
            && self.d_alpha.is_none()
            && self.band_line_alpha.is_none()
            && self.up_alpha.is_none()
            && self.down_alpha.is_none()
            && self.poc.is_none()
            && self.up_color.is_none()
            && self.down_color.is_none()
            && self.colouring.is_none()
            && self.opacity.is_none()
            && self.color.is_none()
            && self.width.is_none()
            && self.style.is_none()
            && self.height.is_none()
            && self.overbought.is_none()
            && self.oversold.is_none()
            && self.bands.is_none()
            && self.band_alpha.is_none()
            && self.add_range.is_none()
            && self.remove_range.is_none()
            && self.range.is_none()
            && self.shade_alpha.is_none()
            && self.name.is_none()
            && self.from.is_none()
            && self.to.is_none()
            && self.zone.is_none()
            && self.visible.is_none()
            && self.legend.is_none()
            && self.buy_color.is_none()
            && self.sell_color.is_none()
            && self.buy_alpha.is_none()
            && self.sell_alpha.is_none()
            && self.intensity.is_none()
            && self.numbers.is_none()
            && self.profile.is_none()
            && self.profile_color.is_none()
            && self.profile_alpha.is_none()
            && self.profile_numbers.is_none()
            && self.rth_threshold.is_none()
            && self.eth_threshold.is_none()
            && self.size_against.is_none()
            && self.combine.is_none()
    }

    /// Whether a colouring or a colour of a study painted in one was given:
    /// what needs [`ColourLook`] to be worked out.
    fn touches_colours(&self) -> bool {
        self.colouring.is_some()
            || self.up_color.is_some()
            || self.down_color.is_some()
            || self.buy_color.is_some()
            || self.sell_color.is_some()
    }

    /// The colouring, and each role's colour, of a study painted in a
    /// colouring, through the one model the settings dialog uses
    /// ([`omacharts_engine::colouring`]): a preset lets every colour go and
    /// is drawn as it is; `custom` starts each colour at the one it was
    /// drawn in; and a colour given over a preset makes it Custom, the
    /// other colours kept as they were drawn, so it refines rather than
    /// starts over. `none` lets a colour's own go, the colouring as it is.
    fn apply_colours(&self, stored: &mut Value, kind: IndicatorKind) -> Result<(), Fault> {
        if !self.touches_colours() {
            return Ok(());
        }
        let refuse = |what: &str| Fault::usage(format!("{} has no {what}", kind.short_name()));
        let ups = matches!(kind, IndicatorKind::Volume | IndicatorKind::Cvd);
        let sides = matches!(
            kind,
            IndicatorKind::VolumeProfile | IndicatorKind::VolumeDelta | IndicatorKind::Footprint | IndicatorKind::LargeOrders
        );
        if !ups && !sides {
            return Err(refuse(match () {
                _ if self.colouring.is_some() => "colouring",
                _ if self.up_color.is_some() || self.down_color.is_some() => "rising or falling colour",
                _ => "buying or selling colour",
            }));
        }
        let roles: [Option<Option<ColorChoice>>; 2] = match ups {
            true => {
                if self.buy_color.is_some() || self.sell_color.is_some() {
                    return Err(Fault::usage(format!(
                        "{} has no buying or selling colour; use --up-color and --down-color",
                        kind.short_name()
                    )));
                }
                [self.up_color.clone().map(Some), self.down_color.clone().map(Some)]
            }
            false => {
                if self.up_color.is_some() || self.down_color.is_some() {
                    return Err(Fault::usage(format!(
                        "{} has no rising or falling colour; use --buy-color and --sell-color",
                        kind.short_name()
                    )));
                }
                [self.buy_color.clone(), self.sell_color.clone()]
            }
        };
        let look = self.look.as_ref().ok_or_else(|| Fault::new(super::EXIT_ERROR, "no theme to work colours out from".into()))?;
        let mut indicator: Indicator =
            serde_json::from_value(stored.clone()).map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
        if let Some(chosen) = self.colouring {
            let drawn = look.drawn(&indicator);
            if let Some(mut colours) = indicator.params.colours_mut() {
                colours.pick(chosen, &drawn);
            }
        }
        for (role, given) in roles.into_iter().enumerate() {
            let Some(given) = given else { continue };
            let drawn = look.drawn(&indicator);
            if let Some(mut colours) = indicator.params.colours_mut() {
                match given {
                    Some(choice) => colours.set_colour(role, Some(choice), &drawn),
                    // The colour's own let go, the colouring left as it is.
                    None => {
                        if let Some(colour) = colours.colours.get_mut(role) {
                            **colour = None;
                        }
                    }
                }
            }
        }
        *stored = to_value(&indicator)?;
        Ok(())
    }

    /// The flags only the order flow indicators take: their colours, and
    /// what each one has of its own.
    fn apply_flow(&self, params: &mut Value, kind: IndicatorKind) -> Result<(), Fault> {
        let refuse = |what: &str| Fault::usage(format!("{} has no {what}", kind.short_name()));
        let flow = matches!(kind, IndicatorKind::VolumeDelta | IndicatorKind::Footprint | IndicatorKind::LargeOrders);
        for (alpha, key, what) in
            [(self.buy_alpha, "buy_alpha", "buying transparency"), (self.sell_alpha, "sell_alpha", "selling transparency")]
        {
            if let Some(alpha) = alpha {
                if !flow {
                    return Err(refuse(what));
                }
                match alpha {
                    Some(alpha) => params["inks"][key] = json!(alpha),
                    None => {
                        if let Some(inks) = params["inks"].as_object_mut() {
                            inks.remove(key);
                        }
                    }
                }
            }
        }
        if let Some(on) = self.intensity {
            match kind == IndicatorKind::Footprint {
                true => params["intensity"] = json!(on),
                false => return Err(refuse("intensity")),
            }
        }
        if let Some(on) = self.numbers {
            match kind == IndicatorKind::Footprint {
                true => params["numbers"] = json!(on),
                false => return Err(refuse("numbers")),
            }
        }
        let profiled = self.profile.is_some() || self.profile_color.is_some() || self.profile_alpha.is_some() || self.profile_numbers.is_some();
        if profiled {
            if kind != IndicatorKind::Footprint {
                return Err(refuse("volume profile of its own; --profile and the --profile-* flags are a footprint's"));
            }
            if !params["profile"].is_object() {
                params["profile"] = json!({});
            }
            let profile = &mut params["profile"];
            if let Some(on) = self.profile {
                profile["on"] = json!(on);
            }
            if let Some(on) = self.profile_numbers {
                profile["numbers"] = json!(on);
            }
            for (key, value) in [
                ("colour", self.profile_color.as_ref().map(|c| c.as_ref().map(to_value).transpose()).transpose()?),
                ("alpha", self.profile_alpha.map(|a| a.map(|a| json!(a)))),
            ] {
                match value {
                    None => {}
                    Some(Some(value)) => profile[key] = value,
                    Some(None) => {
                        if let Some(object) = profile.as_object_mut() {
                            object.remove(key);
                        }
                    }
                }
            }
        }
        for (size, key, what) in
            [(self.rth_threshold, "regular", "RTH threshold"), (self.eth_threshold, "extended", "ETH threshold")]
        {
            if let Some(size) = size {
                match kind == IndicatorKind::LargeOrders {
                    true => params[key] = json!(size),
                    false => return Err(refuse(what)),
                }
            }
        }
        if let Some(compare) = self.size_against {
            match kind {
                IndicatorKind::LargeOrders => params["compare"] = json!(compare.key()),
                IndicatorKind::Footprint if compare.is_footprint_default() => {
                    if let Some(params) = params.as_object_mut() {
                        params.remove("compare");
                    }
                }
                IndicatorKind::Footprint => params["compare"] = json!(compare.key()),
                _ => return Err(refuse("sizing against the biggest; --size-against is large orders' and a footprint's")),
            }
        }
        if let Some(on) = self.combine {
            match kind == IndicatorKind::LargeOrders {
                true => params["combine"] = json!(on),
                false => return Err(refuse("combining of prints")),
            }
        }
        if flow
            && params["inks"].as_object().is_some_and(|inks| inks.is_empty())
            && let Some(params) = params.as_object_mut()
        {
            params.remove("inks");
        }
        Ok(())
    }

    /// Write what was given, and refuse what this indicator has no use for.
    ///
    /// Silently ignoring `--period` on a volume profile would read as the
    /// command having worked, which is the one thing a caller that cannot see
    /// the screen must never be told.
    fn apply(&self, stored: &mut Value, kind: IndicatorKind) -> Result<(), Fault> {
        let params = &mut stored["params"];
        let refuse = |what: &str| {
            Fault::usage(format!("{} has no {what}", kind.short_name()))
        };

        if let Some(period) = self.period {
            match params.get("period").is_some() {
                true => params["period"] = json!(period),
                false => return Err(refuse("period")),
            }
        }
        // The quick average has to stay quicker than the slow one: equal
        // lengths measure nothing, and the wrong way round is the line upside
        // down. Whichever of the two the command left out is the one already
        // on the chart. Checked before either is written, so a refusal leaves
        // the chart as it was.
        if self.fast.is_some() || self.slow.is_some() {
            let quick = self.fast.or_else(|| params["fast"].as_u64());
            let slower = self.slow.or_else(|| params["slow"].as_u64());
            if let (Some(quick), Some(slower)) = (quick, slower)
                && quick >= slower
            {
                return Err(Fault::usage(format!(
                    "--fast {quick} is not below --slow {slower}"
                )));
            }
        }
        if let Some(bars) = self.fast {
            match params.get("fast").is_some() {
                true => params["fast"] = json!(bars),
                false => return Err(refuse("fast average")),
            }
        }
        if let Some(bars) = self.slow {
            match params.get("slow").is_some() {
                true => params["slow"] = json!(bars),
                false => return Err(refuse("slow average")),
            }
        }
        if let Some(bars) = self.signal {
            match params.get("signal").is_some() {
                true => params["signal"] = json!(bars),
                false => return Err(refuse("signal line")),
            }
        }
        if let Some(colour) = &self.signal_color {
            match kind == IndicatorKind::Macd {
                true => params["signal_color"] = to_value(colour)?,
                false => return Err(refuse("signal line")),
            }
        }
        if let Some(bars) = self.k_smooth {
            match params.get("k_smooth").is_some() {
                true => params["k_smooth"] = json!(bars),
                false => return Err(refuse("%K smoothing")),
            }
        }
        if let Some(bars) = self.d_period {
            match params.get("d_period").is_some() {
                true => params["d_period"] = json!(bars),
                false => return Err(refuse("%D smoothing")),
            }
        }
        if let Some(colour) = &self.d_color {
            match kind == IndicatorKind::Stochastic {
                true => params["d_color"] = to_value(colour)?,
                false => return Err(refuse("%D line")),
            }
        }
        if let Some(pattern) = self.signal_style {
            match kind == IndicatorKind::Macd {
                true => params["signal_style"] = to_value(&pattern)?,
                false => return Err(refuse("signal line")),
            }
        }
        if let Some(pattern) = self.d_style {
            match kind == IndicatorKind::Stochastic {
                true => params["d_style"] = to_value(&pattern)?,
                false => return Err(refuse("%D line")),
            }
        }
        if let Some(anchor) = self.anchor {
            match (params.get("reset").is_some(), anchor) {
                (false, _) => return Err(refuse("anchor")),
                (true, Some(anchor)) => params["reset"] = json!(anchor.key()),
                (true, None) if kind == IndicatorKind::Cvd => params["reset"] = Value::Null,
                (true, None) => {
                    return Err(Fault::usage(format!(
                        "{} always resets; never is a cumulative delta's",
                        kind.short_name()
                    )));
                }
            }
        }
        if let Some(style) = self.cvd_style {
            match kind == IndicatorKind::Cvd {
                true => params["style"] = json!(style.key()),
                false => return Err(refuse("cumulative delta style")),
            }
        }
        if let Some(minutes) = self.tpo_minutes {
            match kind == IndicatorKind::MarketProfile {
                true => params["minutes"] = json!(minutes),
                false => return Err(refuse("TPO period")),
            }
        }
        if let Some(ticks) = self.row_ticks {
            match matches!(kind, IndicatorKind::MarketProfile | IndicatorKind::Footprint) {
                true => params["row_ticks"] = json!(ticks),
                false => return Err(refuse("row height in ticks")),
            }
        }
        if let Some(style) = self.tpo_style {
            match kind == IndicatorKind::MarketProfile {
                true => params["style"] = json!(style.key()),
                false => return Err(refuse("market profile style")),
            }
        }
        if let Some(on) = self.open_close {
            match kind == IndicatorKind::MarketProfile {
                true => params["open_close"] = json!(on),
                false => return Err(refuse("open and close marks")),
            }
        }
        if let Some(on) = self.expand_last {
            match kind == IndicatorKind::MarketProfile {
                // Off is the default, and not written, as the app leaves it.
                true if on => params["expand_last"] = json!(true),
                true => {
                    if let Some(params) = params.as_object_mut() {
                        params.remove("expand_last");
                    }
                }
                false => return Err(refuse("expanded last profile")),
            }
        }
        for (alpha, key, what) in [
            (self.open_alpha, "open_alpha", "open transparency"),
            (self.close_alpha, "close_alpha", "close transparency"),
        ] {
            if let Some(alpha) = alpha {
                match kind == IndicatorKind::MarketProfile {
                    true => params[key] = json!(alpha),
                    false => return Err(refuse(what)),
                }
            }
        }
        for (choice, key, what) in [
            (&self.open_color, "open_color", "open colour"),
            (&self.close_color, "close_color", "close colour"),
        ] {
            if let Some(choice) = choice {
                match kind == IndicatorKind::MarketProfile {
                    true => params[key] = to_value(choice)?,
                    false => return Err(refuse(what)),
                }
            }
        }
        if let Some(rows) = self.rows {
            match kind == IndicatorKind::VolumeProfile {
                true => params["rows"] = json!(rows),
                false => return Err(refuse("rows")),
            }
        }
        if let Some(share) = self.value_area {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["value_area"] = json!(share),
                false => return Err(refuse("value area")),
            }
        }
        if let Some(colour) = &self.poc_color {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["poc_color"] = to_value(colour)?,
                false => return Err(refuse("point of control")),
            }
        }
        if let Some(on) = self.last_only {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["last_only"] = json!(on),
                false => return Err(refuse("last period")),
            }
        }
        if let Some(style) = self.profile_style {
            match kind == IndicatorKind::VolumeProfile {
                true => params["style"] = json!(style.key()),
                false => return Err(refuse("profile style")),
            }
        }
        if let Some(align) = self.align {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["align"] = json!(align.key()),
                false => return Err(refuse("alignment")),
            }
        }
        if let Some(share) = self.profile_width {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["width"] = json!(share),
                false => return Err(refuse("profile width")),
            }
        }
        if let Some(method) = self.profile_method {
            match kind == IndicatorKind::VolumeProfile {
                true => params["method"] = json!(method.key()),
                false => return Err(refuse("calculation method")),
            }
        }
        if let Some(on) = self.outline {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["outline"] = json!(on),
                false => return Err(refuse("outline")),
            }
        }
        if let Some(on) = self.poc {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["poc"] = json!(on),
                false => return Err(refuse("point of control")),
            }
        }
        if let Some(on) = self.last_only {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["last_only"] = json!(on),
                false => return Err(refuse("last period")),
            }
        }
        if let Some(colour) = &self.outline_color {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["outline_color"] = to_value(colour)?,
                false => return Err(refuse("outline")),
            }
        }
        for (pattern, key, what) in [
            (self.outline_style, "outline_style", "outline"),
            (self.poc_style, "poc_style", "point of control"),
        ] {
            if let Some(pattern) = pattern {
                match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                    true => params[key] = to_value(&pattern)?,
                    false => return Err(refuse(what)),
                }
            }
        }
        if let Some(clear) = self.transparency {
            match kind {
                IndicatorKind::VolumeProfile => {
                    // The strength it is drawn at, from solid at 0 to gone at
                    // 1; a fade saved by an older build is let go of.
                    params["alpha"] = json!(1.0 - clear);
                    params["opacity"] = json!(omacharts_engine::indicators::profile::opaque());
                }
                IndicatorKind::MarketProfile => params["alpha"] = json!(1.0 - clear),
                // Volume has --opacity, and session shading --shade-alpha.
                IndicatorKind::Volume | IndicatorKind::SessionTimes => return Err(refuse("transparency")),
                // A line's: on the indicator beside its colour, written
                // below with it.
                _ => {}
            }
        }
        for (alpha, key, what, kinds) in [
            (self.signal_alpha, "signal_alpha", "signal line", kind == IndicatorKind::Macd),
            (self.d_alpha, "d_alpha", "%D line", kind == IndicatorKind::Stochastic),
            (self.up_alpha, "up_alpha", "up bars' transparency", kind == IndicatorKind::Volume),
            (self.down_alpha, "down_alpha", "down bars' transparency", kind == IndicatorKind::Volume),
        ] {
            if let Some(alpha) = alpha {
                match kinds {
                    true => params[key] = json!(alpha),
                    false => return Err(refuse(what)),
                }
            }
        }
        let profiles = matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile);
        for (part, key, what, kinds) in [
            (self.parts.value_area, "value_area_alpha", "value area transparency", profiles),
            (self.parts.outside, "outside_alpha", "outside transparency", profiles),
            (self.parts.outline, "outline_alpha", "outline transparency", profiles),
            (self.parts.poc, "poc_alpha", "point of control transparency", profiles),
        ] {
            if let Some(alpha) = part {
                match kinds {
                    true => params[key] = json!(alpha),
                    false => return Err(refuse(what)),
                }
            }
        }
        if let Some(on) = self.highlight {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["highlight"] = json!(on),
                false => return Err(refuse("value area highlight")),
            }
        }
        if let Some(choice) = &self.value_area_color {
            match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                true => params["value_area_color"] = to_value(choice)?,
                false => return Err(refuse("value area colour")),
            }
        }
        for (width, key, what) in [
            (self.outline_width, "outline_width", "outline thickness"),
            (self.poc_width, "poc_width", "point of control thickness"),
        ] {
            if let Some(width) = width {
                match matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile) {
                    true => params[key] = json!(width),
                    false => return Err(refuse(what)),
                }
            }
        }
        if let Some(opacity) = self.opacity {
            match kind == IndicatorKind::Volume {
                // Both, so the bars' own strengths go, unless this command
                // sets one of them again.
                true => {
                    params["opacity"] = json!(opacity);
                    for (key, own) in [("up_alpha", self.up_alpha), ("down_alpha", self.down_alpha)] {
                        if own.is_none()
                            && let Some(params) = params.as_object_mut()
                        {
                            params.remove(key);
                        }
                    }
                }
                false => return Err(refuse("opacity")),
            }
        }
        // The pair may not cross: a band whose floor is above its ceiling is
        // not a band. Whichever of the two the command left out is the one
        // already on the chart, and the one given has to clear it. Checked
        // before either is written, so a refusal leaves the chart as it was.
        if self.overbought.is_some() || self.oversold.is_some() {
            let ceiling = self.overbought.or(params["overbought"].as_f64());
            let floor = self.oversold.or(params["oversold"].as_f64());
            if let (Some(ceiling), Some(floor)) = (ceiling, floor)
                && floor >= ceiling
            {
                return Err(Fault::usage(format!(
                    "oversold {floor} is not below overbought {ceiling}"
                )));
            }
        }
        if let Some(level) = self.overbought {
            match params.get("overbought").is_some() {
                true => params["overbought"] = json!(level),
                false => return Err(refuse("overbought level")),
            }
        }
        if let Some(level) = self.oversold {
            match params.get("oversold").is_some() {
                true => params["oversold"] = json!(level),
                false => return Err(refuse("oversold level")),
            }
        }
        if let Some(height) = self.height {
            match params.get("height").is_some() {
                true => params["height"] = json!(height),
                false => return Err(refuse("pane height")),
            }
        }
        // A VWAP and a Bollinger both carry bands, in the same shape, so both
        // answer to the same flags. Anything else has none.
        if self.bands.is_some()
            || self.band_alpha.is_some()
            || self.band_line_alpha.is_some()
            || self.deviations.is_some()
        {
            let what = match self.deviations.is_some() {
                true => "deviations",
                false => "bands",
            };
            let Some(bands) = params["bands"].as_array_mut() else {
                return Err(refuse(what));
            };
            // Naming a band this indicator has not got would otherwise read as
            // having switched something on: a Bollinger has one, and `--bands
            // 2` on it would quietly switch its only band off.
            if let Some(wanted) = &self.bands
                && let Some(past) = wanted.iter().find(|at| **at >= bands.len())
            {
                return Err(Fault::usage(format!(
                    "{} has {} band{}, so {} is not one of them",
                    kind.short_name(),
                    bands.len(),
                    if bands.len() == 1 { "" } else { "s" },
                    past + 1
                )));
            }
            // One multiple for one band. A VWAP's three sit at different ones
            // on purpose, and a single figure cannot say which it means.
            if self.deviations.is_some() && kind != IndicatorKind::Bollinger {
                return Err(Fault::usage(format!(
                    "--deviations sets the one band a Bollinger has; {} has {} of them",
                    kind.short_name(),
                    bands.len()
                )));
            }
            for (at, band) in bands.iter_mut().enumerate() {
                if let Some(wanted) = &self.bands {
                    band["enabled"] = json!(wanted.contains(&at));
                }
                if let Some(alpha) = self.band_alpha {
                    band["fill_alpha"] = json!(alpha);
                }
                if let Some(alpha) = self.band_line_alpha {
                    band["line_alpha"] = json!(alpha);
                }
                if let Some(deviations) = self.deviations {
                    band["deviations"] = json!(deviations);
                }
            }
        }

        self.apply_colours(stored, kind)?;
        self.apply_flow(&mut stored["params"], kind)?;
        self.apply_ranges(stored, kind)?;

        // The order flow indicators have no line: what paints them is
        // their colouring and their sides' colours.
        if matches!(kind, IndicatorKind::VolumeDelta | IndicatorKind::Footprint | IndicatorKind::LargeOrders) {
            let what = match () {
                _ if self.color.is_some() => Some("line colour; use --buy-color and --sell-color"),
                _ if self.transparency.is_some() => Some("line transparency; use --buy-transparency and --sell-transparency"),
                _ if self.width.is_some() || self.style.is_some() => Some("line"),
                _ => None,
            };
            if let Some(what) = what {
                return Err(Fault::usage(format!("{} has no {what}", kind.short_name())));
            }
        }

        // Session Times has no colour of its own: each range carries one,
        // and `--color` went to them above.
        if let Some(colour) = &self.color
            && kind != IndicatorKind::SessionTimes
        {
            stored["color"] = to_value(colour)?;
        }
        if let Some(clear) = self.transparency
            && !matches!(kind, IndicatorKind::VolumeProfile | IndicatorKind::MarketProfile)
        {
            stored["alpha"] = json!(1.0 - clear);
        }
        if let Some(width) = self.width {
            stored["stroke"]["width"] = json!(width.max(0.0));
        }
        if let Some(style) = self.style {
            stored["stroke"]["style"] = to_value(&style)?;
        }
        if stored["stroke"].is_null() {
            stored["stroke"] = to_value(&Stroke::default())?;
        }
        if let Some(visible) = self.visible {
            stored["visible"] = json!(visible);
        }
        if let Some(listed) = self.legend {
            stored["in_legend"] = json!(listed);
        }
        Ok(())
    }
}

impl Edits {
    /// The flags only Session Times takes: its ranges, and what each one is.
    ///
    /// In the order a person would do it: take a range away, add one, then
    /// set what was asked on the range named with `--range` — or on the one
    /// just added, which is what somebody adding a range and naming it in
    /// the same breath means.
    fn apply_ranges(&self, stored: &mut Value, kind: IndicatorKind) -> Result<(), Fault> {
        // A colour on Session Times is a range's: it has no line of its own
        // to give one to, and dropping it would read as having worked.
        let coloured = self.color.is_some() && kind == IndicatorKind::SessionTimes;
        let edits_a_range = self.name.is_some()
            || self.from.is_some()
            || self.to.is_some()
            || self.zone.is_some()
            || self.shade_alpha.is_some()
            || coloured;
        let touches = self.add_range.is_some() || self.remove_range.is_some() || self.range.is_some();
        if !(touches || edits_a_range) {
            return Ok(());
        }
        if kind != IndicatorKind::SessionTimes {
            let what = match touches {
                true => "ranges",
                false if self.shade_alpha.is_some() => "shading",
                false => "hours",
            };
            return Err(Fault::usage(format!("{} has no {what}", kind.short_name())));
        }
        let mut ranges: Vec<TimeRange> = serde_json::from_value(stored["params"]["ranges"].clone())
            .map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
        let numbered = |at: usize, ranges: &[TimeRange]| match at < ranges.len() {
            true => Ok(at),
            false => Err(Fault::usage(format!(
                "there is no range {}; this has {} (see `chart indicator list`)",
                at + 1,
                ranges.len()
            ))),
        };
        if let Some(at) = self.remove_range {
            let at = numbered(at, &ranges)?;
            ranges.remove(at);
        }
        let mut target = match self.range {
            Some(at) => Some(numbered(at, &ranges)?),
            None => None,
        };
        if ranges.is_empty() && self.add_range.is_none() && edits_a_range {
            return Err(Fault::usage(
                "Session Times has no ranges to change; add one with --add-range".into(),
            ));
        }
        if let Some(preset) = self.add_range {
            if preset.is_among(&ranges) {
                return Err(Fault::usage(format!(
                    "{} is already shaded; a second would shade the same bars twice",
                    preset.range().name
                )));
            }
            ranges.push(preset.range());
            target = target.or(Some(ranges.len() - 1));
        }
        // With one range there is no question which is meant; with more,
        // only the shading may go on all of them at once.
        let target = match target {
            Some(at) => Some(at),
            None if ranges.len() == 1 => Some(0),
            None if self.name.is_some() || self.from.is_some() || self.to.is_some() || self.zone.is_some() => {
                return Err(Fault::usage(format!(
                    "this has {} ranges; say which with --range N",
                    ranges.len()
                )));
            }
            None => None,
        };
        let colour = self.color.clone();
        let alpha = self.shade_alpha;
        let indexes: Vec<usize> = match target {
            Some(at) => vec![at],
            None => (0..ranges.len()).collect(),
        };
        for at in indexes {
            let Some(range) = ranges.get_mut(at) else { continue };
            if let Some(name) = &self.name {
                range.name = name.clone();
            }
            if self.from.is_some() || self.to.is_some() || self.zone.is_some() {
                let Hours::Clock { from, to, zone } = &mut range.hours else {
                    return Err(Fault::usage(format!(
                        "{} follows the instrument's exchange, so it has no hours of its own",
                        range.name
                    )));
                };
                *from = self.from.unwrap_or(*from);
                *to = self.to.unwrap_or(*to);
                if let Some(wanted) = &self.zone {
                    *zone = wanted.clone();
                }
            }
            if let Some(colour) = &colour {
                range.color = Some(colour.clone());
            }
            if let Some(alpha) = alpha {
                range.alpha = alpha;
            }
        }
        stored["params"]["ranges"] = to_value(&ranges)?;
        Ok(())
    }
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, Fault> {
    serde_json::to_value(value).map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))
}

/// A length in bars: a whole number of them, and at least one.
///
/// Not `number(...) as u64`, which is how `--period -5` used to come out as a
/// period of one — a float cast to an unsigned integer saturates at nought,
/// and the floor that followed turned it into a figure nobody asked for. A
/// caller that cannot see the screen has to be told instead.
fn count(m: &clap::ArgMatches, id: &str) -> Result<Option<u64>, Fault> {
    let Some(text) = arg(m, id) else { return Ok(None) };
    match text.parse::<u64>() {
        Ok(bars) if bars >= 1 => Ok(Some(bars)),
        _ => Err(Fault::usage(format!(
            "--{id} takes a whole number of bars, one or more, not {text:?}"
        ))),
    }
}

fn number(m: &clap::ArgMatches, id: &str) -> Result<Option<f64>, Fault> {
    match arg(m, id) {
        None => Ok(None),
        Some(text) => text
            .parse::<f64>()
            .map(Some)
            .map_err(|_| Fault::usage(format!("--{id} takes a number, not {text:?}"))),
    }
}

/// An anchored VWAP's bands as a command types them, as the study's are:
/// by place from the line out, `1,2`, or `none`. Handed back from zero.
fn read_bands(text: &str) -> Result<Vec<usize>, Fault> {
    use omacharts_engine::drawings::VWAP_BAND_COUNT;
    if text.trim().eq_ignore_ascii_case("none") || text.trim().is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(|part| {
            part.trim()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=VWAP_BAND_COUNT).contains(n))
                .map(|n| n - 1)
                .ok_or_else(|| Fault::usage(format!("--bands takes 1, 2 and 3, comma-separated, or none — not {part:?}")))
        })
        .collect()
}

/// One of a retracement's ratios as a command types it: `0.618`, or the
/// percentage, `61.8`. Only the seven it draws.
fn read_fib_level(text: &str) -> Option<f64> {
    use omacharts_engine::drawings::{same_ratio, FIB_RATIOS};
    // A ratio, 0.618; a percentage, 61.8 or 61.8%. A number past 1 can only
    // be a percentage, and one with a % sign always is, so 1% is not 100%.
    let text = text.trim();
    let (number, percent) = match text.strip_suffix('%') {
        Some(number) => (number.trim(), true),
        None => (text, false),
    };
    let value: f64 = number.parse().ok()?;
    let ratio = if percent || value > 1.0 { value / 100.0 } else { value };
    FIB_RATIOS.into_iter().find(|r| same_ratio(*r, ratio))
}

/// Which of a retracement's levels are drawn, as a command types them:
/// ratios, comma-separated, `all`, or `none`.
fn read_fib_levels(text: &str) -> Result<Vec<f64>, Fault> {
    use omacharts_engine::drawings::FIB_RATIOS;
    match text.trim().to_lowercase().as_str() {
        "none" | "" => return Ok(Vec::new()),
        "all" => return Ok(FIB_RATIOS.to_vec()),
        _ => {}
    }
    text.split(',')
        .map(|part| {
            read_fib_level(part).ok_or_else(|| {
                Fault::usage(format!(
                    "--levels takes any of 0, 0.236, 0.382, 0.5, 0.618, 0.786 and 1, comma-separated, all, or none — not {part:?}"
                ))
            })
        })
        .collect()
}

/// How solid each part of a profile is drawn, from the transparency flags
/// that set it apart from its rows': 0-1 as `--transparency` is, or
/// `default` to follow the rows again. Held as strengths.
#[derive(Default)]
struct Parts {
    value_area: Option<Option<f64>>,
    outside: Option<Option<f64>>,
    outline: Option<Option<f64>>,
    poc: Option<Option<f64>>,
}

impl Parts {
    /// A part's `--*-transparency`, as the strength it is drawn at;
    /// `Some(None)` is `default`.
    fn part(m: &clap::ArgMatches, id: &str) -> Result<Option<Option<f64>>, Fault> {
        match arg(m, id).map(String::as_str) {
            Some("default") => Ok(Some(None)),
            _ => Ok(bounded(m, id, 0.0, 1.0)?.map(|clear| Some(1.0 - clear))),
        }
    }

    fn of(m: &clap::ArgMatches) -> Result<Parts, Fault> {
        let part = |id: &str| Parts::part(m, id);
        Ok(Parts {
            value_area: part("value-area-transparency")?,
            outside: part("outside-transparency")?,
            outline: part("outline-transparency")?,
            poc: part("poc-transparency")?,
        })
    }

    fn is_empty(&self) -> bool {
        self.value_area.is_none() && self.outside.is_none() && self.outline.is_none() && self.poc.is_none()
    }
}

fn bounded(m: &clap::ArgMatches, id: &str, low: f64, high: f64) -> Result<Option<f64>, Fault> {
    match number(m, id)? {
        None => Ok(None),
        Some(value) if (low..=high).contains(&value) => Ok(Some(value)),
        Some(value) => Err(Fault::usage(format!(
            "--{id} is {value}, which is outside {low} to {high}"
        ))),
    }
}

/// A palette name, or a hex the theme will never touch.
///
/// Both, because the app keeps them apart: a swatch is re-resolved whenever
/// the theme changes and a hex is not, so taking only hex would opt every
/// scripted indicator out of following the desktop.
fn colour(m: &clap::ArgMatches, id: &str) -> Result<Option<ColorChoice>, Fault> {
    let Some(text) = arg(m, id) else { return Ok(None) };
    if let Some(hex) = text.strip_prefix('#') {
        let valid = matches!(hex.len(), 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit());
        return match valid {
            true => Ok(Some(ColorChoice::Fixed { hex: format!("#{}", hex.to_lowercase()) })),
            false => Err(Fault::usage(format!("{text:?} is not a colour; try #rrggbb"))),
        };
    }
    PALETTE_NAMES
        .iter()
        .find(|name| name.eq_ignore_ascii_case(text))
        .map(|name| Some(ColorChoice::swatch(name)))
        .ok_or_else(|| {
            Fault::usage(format!(
                "{text:?} is not a palette colour; try {} — or #rrggbb for one the theme will not change",
                PALETTE_NAMES.join(", ")
            ))
        })
}

/// A thickness for OHLC bars, in whole pixels from 1 to 4.
fn parse_thickness(text: &str, what: &str) -> Result<u8, Fault> {
    use crate::chart_defaults::{MAX_OHLC_THICKNESS, MIN_OHLC_THICKNESS};
    text.trim()
        .parse::<u8>()
        .ok()
        .filter(|n| (MIN_OHLC_THICKNESS..=MAX_OHLC_THICKNESS).contains(n))
        .ok_or_else(|| {
            Fault::usage(format!(
                "{what} is a whole number of pixels from {MIN_OHLC_THICKNESS} to {MAX_OHLC_THICKNESS}, not {text:?}"
            ))
        })
}

/// The style a chart's bars are drawn in, or `none` while they are hidden.
fn shown_style(pane: &Value) -> &str {
    match pane["bars_hidden"].as_bool().unwrap_or(false) {
        true => "none",
        false => pane["bar_style"].as_str().unwrap_or(""),
    }
}

/// What `chart set` changes about how a chart trades, checked before
/// anything is written: the account, by key and name, or the default
/// again; the symbol traded instead, or none; the quantity picked.
struct ChartTrading {
    account: Option<Option<(String, String)>>,
    /// The feed it is drawn from, by id, or none to follow its account's
    /// own and else the order; and what to say about it.
    feed: Option<(Option<String>, String)>,
    symbol: Option<Option<(String, Option<String>)>>,
    size: Option<crate::trading::sizes::Picked>,
}

fn chart_trading(store: &Store, m: &clap::ArgMatches, book: &Value, pane: u32) -> Result<ChartTrading, Fault> {
    let stored = charts::panes(book).iter().find(|chart| chart["id"].as_u64() == Some(pane.into()));
    let account = match arg(m, "account") {
        None => None,
        Some(text) if text.eq_ignore_ascii_case("default") => Some(None),
        Some(text) => {
            let view = crate::trading::View::load(store);
            let account = super::trading::find_account(&view, text)?;
            Some(Some((account.key(), view.account_name(account))))
        }
    };
    let feed = chart_feed(store, m, stored, &account)?;
    let wants_symbol = arg(m, "trading-symbol");
    let quantity = arg(m, "quantity");
    if wants_symbol.is_none() && quantity.is_none() {
        return Ok(ChartTrading { account, feed, symbol: None, size: None });
    }
    // What the chart charts, as the symbol or the trading symbol is judged
    // against: what `--symbol` makes it, if it is changing too.
    let index = crate::inventory::everything();
    let (symbol, suffix) = match arg(m, "symbol") {
        Some(text) => listing(&index, text, arg(m, "suffix").map(|s| s.to_uppercase())),
        None => (
            stored.and_then(|chart| chart["symbol"].as_str()).unwrap_or("").to_string(),
            stored.and_then(|chart| chart["suffix"].as_str()).map(String::from),
        ),
    };
    let charted = index.resolve(&symbol, suffix.as_deref());
    let symbol = match wants_symbol {
        None => None,
        Some(text) if text.eq_ignore_ascii_case("none") || text.is_empty() => Some(None),
        Some(text) => {
            let (traded, traded_suffix) = listing(&index, text, None);
            let instrument = index.resolve(&traded, traded_suffix.as_deref()).ok_or_else(|| {
                Fault::not_found(format!("no instrument called {}; try `omacharts symbol search {traded}`", spell(&traded, traded_suffix.as_deref())))
            })?;
            if !charted.as_ref().is_some_and(|charted| charted.tracks(&instrument)) {
                return Err(Fault::refused(format!(
                    "{} does not move with {}: a chart trades the other size of what it charts, MES on ES",
                    instrument.display_symbol(),
                    spell(&symbol, suffix.as_deref())
                )));
            }
            Some(Some((instrument.symbol.clone(), instrument.suffix.clone())))
        }
    };
    let size = match quantity {
        None => None,
        Some(text) => {
            let n = text.trim().parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(|| {
                Fault::usage(format!("--quantity is a whole number above 0, not {text:?}"))
            })?;
            // What the chart trades once this command is done.
            let traded = match &symbol {
                Some(Some((traded, traded_suffix))) => index.resolve(traded, traded_suffix.as_deref()),
                Some(None) => charted.clone(),
                None => stored
                    .and_then(|chart| chart["trading_symbol"].as_str())
                    .and_then(|traded| index.resolve(traded, stored.and_then(|chart| chart["trading_suffix"].as_str())))
                    .or_else(|| charted.clone()),
            };
            let traded = traded.ok_or_else(|| Fault::refused("this chart charts nothing to trade".into()))?;
            Some(super::trading::picked(store, &traded, n)?)
        }
    };
    Ok(ChartTrading { account, feed, symbol, size })
}

/// What `chart set` makes of the feed a chart is drawn from, its `source`:
/// the one `--feed` names, on the order, or none for `default`; else, for
/// an `--account` of another login, what the window's account picker makes
/// of it ([`crate::trading::feed_after_switch`]): that login's own feed
/// when it serves the chart, the feed on screen kept otherwise. `None`
/// leaves it as it is.
fn chart_feed(
    store: &Store,
    m: &clap::ArgMatches,
    stored: Option<&Value>,
    account: &Option<Option<(String, String)>>,
) -> Result<Option<(Option<String>, String)>, Fault> {
    let wanted = arg(m, "feed");
    if wanted.is_none() && account.is_none() {
        return Ok(None);
    }
    let feeds = crate::feeds::ordered(store);
    if let Some(text) = wanted {
        if text.eq_ignore_ascii_case("default") {
            return Ok(Some((None, "data from its account's own feed, else the order".to_string())));
        }
        let named = omacharts_engine::providers::listed(text).map(|feed| feed.id);
        let found = feeds.iter().find(|provider| {
            provider.id().eq_ignore_ascii_case(text) || provider.label().eq_ignore_ascii_case(text) || Some(provider.id()) == named
        });
        return match found {
            Some(provider) => Ok(Some((Some(provider.id().to_string()), format!("data from {}", provider.label())))),
            None => {
                let on: Vec<String> = feeds.iter().map(|provider| format!("{} ({})", provider.label(), provider.id())).collect();
                Err(Fault::not_found(format!("no data feed called {text:?} on the order, which has {}", on.join(", "))))
            }
        };
    }
    let Some(stored) = stored else { return Ok(None) };
    let index = crate::inventory::everything();
    let (symbol, suffix) = match arg(m, "symbol") {
        Some(text) => listing(&index, text, arg(m, "suffix").map(|s| s.to_uppercase())),
        None => (stored["symbol"].as_str().unwrap_or("").to_string(), stored["suffix"].as_str().map(String::from)),
    };
    let Some(instrument) = index.resolve(&symbol, suffix.as_deref()) else { return Ok(None) };
    let view = crate::trading::View::load(store);
    let before = view.account_of(stored["account"].as_str());
    let after = match account {
        Some(Some((key, _))) => view.account_of(Some(key)),
        _ => view.account_of(None),
    };
    let chosen = stored["source"].as_str().map(|id| crate::feeds::current_id(store, id));
    // As the window would draw it with every feed signed in: this process
    // signs in to none.
    let every = || feeds.iter().map(|provider| (provider.as_ref(), true));
    let pointed = crate::trading::feed_of(&view, before, chosen.as_deref(), every(), &instrument);
    let at = match omacharts_engine::providers::route_chosen(every(), pointed, &instrument) {
        Some(omacharts_engine::providers::Chosen::Route(route)) => Some(route.at),
        Some(omacharts_engine::providers::Chosen::Refused { at, .. } | omacharts_engine::providers::Chosen::Missing { at }) => Some(at),
        None => None,
    };
    let in_force = at.and_then(|at| feeds.get(at)).map(|provider| provider.id());
    let next = crate::trading::feed_after_switch(
        &view,
        before,
        after,
        chosen.as_deref(),
        in_force,
        feeds.iter().map(|provider| provider.as_ref()),
        &instrument,
    );
    if next == chosen {
        return Ok(None);
    }
    let label_of = |id: Option<&str>| id.and_then(|id| feeds.iter().find(|provider| provider.id() == id)).map(|provider| provider.label());
    let said = match &next {
        Some(id) => format!("data kept on {}", label_of(Some(id)).unwrap_or(id)),
        None => {
            let own = crate::trading::own_feed(&view, after, every(), &instrument);
            format!("data from {}", label_of(own).unwrap_or("the order"))
        }
    };
    Ok(Some((next, said)))
}

fn pane_json(pane: &Value) -> String {
    json!({
        "id": pane["id"],
        // Null for a chart nobody titled.
        "title": pane["title"].as_str().filter(|title| !title.is_empty()),
        "symbol": pane["symbol"],
        "suffix": pane["suffix"],
        "display": spell(pane["symbol"].as_str().unwrap_or(""), pane["suffix"].as_str()),
        "resolution": pane["timeframe"],
        "style": shown_style(pane),
        // The style hidden bars come back in, so `none` above does not lose it.
        "bar_style": pane["bar_style"],
        "bars": !pane["bars_hidden"].as_bool().unwrap_or(false),
        "colouring": pane["colouring"],
        "hollow_up": stored_look(pane).hollow_up,
        // Missing from a chart stored before OHLC bars could be thicker.
        "ohlc_thickness": pane["ohlc_thickness"].as_u64().unwrap_or(crate::chart_defaults::DEFAULT_OHLC_THICKNESS.into()),
        "swapped": stored_look(pane).swapped,
        "session": pane["session"],
        // Missing from a chart stored before there was a choice, which is
        // drawn as the default says.
        "continuous": pane["continuous"].as_str().map_or_else(|| json!(null), |join| json!(join)),
        "grid": pane["show_grid"],
        // Missing from a chart stored before it was remembered, and every one
        // of those was fitting itself.
        "auto_scale": pane["auto_scale"].as_bool().unwrap_or(true),
        // Likewise linear, before an axis could be anything else.
        "log_scale": pane["log_scale"].as_bool().unwrap_or(false),
        // And shown, before they could all be hidden at once.
        "indicators_shown": pane["indicators_shown"].as_bool().unwrap_or(true),
        "drawings_shown": pane["drawings_shown"].as_bool().unwrap_or(true),
        // And with its legend, before it could be turned off.
        "legend": pane["shows_legend"].as_bool().unwrap_or(true),
        // The link group, as `--link` spells it: unlinked, or its number.
        "link": pane.group().key(),
        "shows_drawings": charts::shows_drawings(pane).any(),
        "show_drawings": charts::shows_drawings(pane).key(),
        "sends_drawings": pane["sends_drawings"].as_bool().unwrap_or(true),
        "indicators": pane["indicators"]
            .as_array()
            .map(|all| all.iter().filter_map(|i| i["kind"].as_str()).collect::<Vec<_>>())
            .unwrap_or_default(),
        // The chart template by id, as `template list` names it; none before
        // there were templates.
        "template": pane["template"],
        // The markets compared with it, in the order they were added; empty
        // for a chart that compares nothing.
        "compare": stored_compare(pane).symbols.iter().map(|c| c.spelled()).collect::<Vec<_>>(),
        // How it trades: on the default account while it has none of its
        // own, what it charts while it trades nothing else, and the
        // quantity its Qty shows when one was picked.
        "account": pane["account"],
        // The feed picked for it, by id; null while it follows its
        // account's own feed and else the order.
        "feed": pane["source"],
        "trading_symbol": pane["trading_symbol"].as_str().map(|symbol| spell(symbol, pane["trading_suffix"].as_str())),
        "quantity": pane["trading_size"]["size"],
        // The order template its orders are bracketed with, by id; null for
        // none.
        "order_template": pane["order_template"],
        "shows_fills": pane["shows_fills"].as_bool().unwrap_or(false),
    })
    .to_string()
}

// -- chart templates ------------------------------------------------------

/// Named sets of indicators that charts share. See [`crate::templates`].
///
/// A template is a setting and the charts using it are in the arrangement, so
/// a verb that changes one writes both: the charts on a template keep a copy
/// of what it holds, which is what every other command reading a chart's
/// indicators reads, and what a chart keeps when it lets go.
fn template_verb(
    store: &Store,
    verb: &str,
    m: &clap::ArgMatches,
    as_json: bool,
) -> Result<String, Fault> {
    let text = match verb {
        "list" => return template_list(store, &Workspace::load(store), as_json),
        "indicator" => return template_indicator(store, m, as_json, &mut Workspace::load(store)),
        "default" => return template_default(store, m, as_json),
        "create" if flag(m, "from-chart") => return template_from_chart(store, m, as_json),
        "create" => {
            if arg(m, "book").is_some() || arg(m, "chart").is_some() {
                return Err(Fault::usage("--book and --chart name the chart for --from-chart".into()));
            }
            let name = template_name(m, "NAME")?;
            let made = crate::templates::create(store, &name);
            format!("created chart template {name:?} (id:{})", made.id)
        }
        "rename" => {
            let template = find_template(store, required(m, "TEMPLATE")?)?;
            let name = template_name(m, "NAME")?;
            crate::templates::rename(store, template.id, &name);
            format!("renamed chart template {:?} to {name:?}", template.name)
        }
        "delete" => {
            let template = find_template(store, required(m, "TEMPLATE")?)?;
            crate::templates::delete(store, template.id);
            // Nothing disappears from a chart: each one keeps what the
            // template was showing it, as its own.
            let mut workspace = Workspace::load(store);
            let kept = follow_template(&mut workspace, template.id, None);
            workspace.save(store);
            match kept {
                0 => format!("deleted chart template {:?}", template.name),
                1 => format!(
                    "deleted chart template {:?}; the chart using it keeps its indicators as its own",
                    template.name
                ),
                n => format!(
                    "deleted chart template {:?}; the {n} charts using it keep their indicators as their own",
                    template.name
                ),
            }
        }
        other => return Err(Fault::usage(format!("no such command: template {other}"))),
    };
    said(as_json, json!({"message": text}), text)
}

/// `template create --from-chart`: what a chart shows, kept as a new template
/// the chart is then on. A chart with no indicators has nothing to keep, and
/// says so rather than making an empty template `create` alone would make.
fn template_from_chart(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let name = template_name(m, "NAME")?;
    let mut workspace = Workspace::load(store);
    let at = workspace.resolve(arg(m, "book").map(String::as_str))?;
    let book = workspace.book(at)?.clone();
    let pane = charts::resolve_pane(&book, arg(m, "chart").map(String::as_str))?;
    let label = chart_label(&book, pane);
    let chart = charts::panes_mut(workspace.book_mut(at)?)?
        .iter_mut()
        .find(|p| p["id"].as_u64() == Some(u64::from(pane)))
        .ok_or_else(|| Fault::not_found(format!("no chart {pane} in this chartbook")))?;
    let indicators: Vec<omacharts_engine::Indicator> =
        serde_json::from_value(chart["indicators"].clone()).unwrap_or_default();
    if indicators.is_empty() {
        return Err(Fault::refused(format!(
            "{label} has no indicators to make a template from; \
             `omacharts template create {name}` makes an empty one"
        )));
    }
    let count = indicators.len();
    let made = crate::templates::create_from(store, &name, indicators);
    chart["template"] = json!(made.id);
    workspace.save(store);
    let text = format!(
        "created chart template {name:?} (id:{}) from {} on {label} in {:?}, and put the chart on it",
        made.id,
        match count {
            1 => "the indicator".to_string(),
            n => format!("the {n} indicators"),
        },
        workspace.name_of(at),
    );
    said(as_json, json!({"message": text, "template": made.id, "chart": pane}), text)
}

/// Chartbook templates, from `chartbook template`. See [`crate::book_templates`].
///
/// A chartbook on one carries every change to its arrangement into it as it
/// is written down — [`Workspace::save`] does that for every command — so
/// there is nothing here for saving into the template a book is already on,
/// and `save` only ever makes a new one.
fn book_template_verb(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
    selector: Option<&str>,
) -> Result<String, Fault> {
    use crate::book_templates as bt;
    let action = required(m, "ACTION")?.as_str();
    let templates = bt::all(store);
    let named = || {
        arg(m, "TEMPLATE")
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| Fault::usage(format!("`chartbook template {action}` needs a TEMPLATE")))
    };
    let found = |selector: &str| find_book_template(store, selector);

    let (text, value) = match action {
        "list" => return Ok(book_template_list(&templates, workspace, as_json)),
        "save" => {
            let at = workspace.resolve(selector)?;
            let book = workspace.name_of(at);
            let shape = bt::capture(workspace.book(at)?).ok_or_else(|| {
                Fault::new(super::EXIT_ERROR, format!("chartbook {book:?} names a chart it does not have"))
            })?;
            let wanted = named()?;
            // Only ever a new one: replacing a template would change every
            // chartbook on it, which a word like "save" does not say.
            if let Some(why) = bt::refused_name(&templates, wanted, None) {
                return Err(Fault::usage(why));
            }
            let id = bt::create(store, wanted, shape.clone()).id;
            bt::set_link(workspace.book_mut(at)?, Some(id));
            (
                format!(
                    "saved chartbook {book:?} as new chartbook template {wanted:?} ({})",
                    charts_counted(shape.panes.len()),
                ),
                json!({"template": id, "chartbook": book}),
            )
        }
        "apply" => {
            let at = workspace.resolve(selector)?;
            let book = workspace.name_of(at);
            let wanted = named()?;
            if wanted.eq_ignore_ascii_case(crate::chart_defaults::NO_TEMPLATE) {
                bt::set_link(workspace.book_mut(at)?, None);
                (
                    format!("chartbook {book:?} is on no chartbook template; it keeps its layout and indicators"),
                    json!({"template": null, "chartbook": book}),
                )
            } else {
                let chosen = found(wanted)?;
                let charts = crate::templates::all(store);
                let mut next = workspace.next_pane();
                let group = links::list_group(store, workspace.book(at)?);
                let shows = workspace.group_shows(group, None);
                let target = workspace.book_mut(at)?;
                if !bt::apply(target, &chosen.shape, &charts, &mut next, None, group, shows.as_ref()) {
                    return Err(Fault::new(
                        super::EXIT_ERROR,
                        format!("chartbook template {:?} or chartbook {book:?} is not an arrangement", chosen.name),
                    ));
                }
                bt::set_link(target, Some(chosen.id));
                (
                    format!(
                        "applied chartbook template {:?} to chartbook {book:?}: {}",
                        chosen.name,
                        charts_counted(chosen.shape.panes.len())
                    ),
                    json!({"template": chosen.id, "chartbook": book}),
                )
            }
        }
        "rename" => {
            let template = found(named()?)?;
            let name = arg(m, "NAME").map(|n| n.trim()).filter(|n| !n.is_empty()).ok_or_else(|| {
                Fault::usage("`chartbook template rename` needs a TEMPLATE and a NAME".into())
            })?;
            if let Some(why) = bt::refused_name(&templates, name, Some(template.id)) {
                return Err(Fault::usage(why));
            }
            bt::rename(store, template.id, name);
            (
                format!("renamed chartbook template {:?} to {name:?}", template.name),
                json!({"template": template.id, "name": name}),
            )
        }
        "delete" => {
            let template = found(named()?)?;
            bt::delete(store, template.id);
            let kept = bt::unlink(workspace.books_mut(), template.id);
            let tail = match kept {
                0 => String::new(),
                1 => "; the chartbook on it keeps its layout and indicators".to_string(),
                n => format!("; the {n} chartbooks on it keep their layout and indicators"),
            };
            (
                format!("deleted chartbook template {:?}{tail}", template.name),
                json!({"template": template.id, "chartbooks": kept}),
            )
        }
        other => return Err(Fault::usage(format!("no such action: chartbook template {other}"))),
    };
    workspace.save(store);
    let mut value = value;
    value["message"] = json!(text);
    said(as_json, value, text)
}

fn charts_counted(count: usize) -> String {
    match count {
        1 => "1 chart".to_string(),
        n => format!("{n} charts"),
    }
}

/// The chartbook template a selector names, or why there is none.
fn find_book_template(store: &Store, selector: &str) -> Result<crate::book_templates::BookTemplate, Fault> {
    use crate::book_templates::{self as bt, Lookup};
    let all = bt::all(store);
    match bt::find(&all, selector) {
        Lookup::Found(found) => Ok(found.clone()),
        Lookup::Missing => Err(Fault::not_found(format!(
            "no chartbook template called {selector:?}; see `omacharts chartbook template list`"
        ))),
        Lookup::Ambiguous(ids) => Err(Fault::ambiguous(format!(
            "{} chartbook templates are called {selector:?}; use {}",
            ids.len(),
            ids.iter().map(|id| format!("id:{id}")).collect::<Vec<_>>().join(" or ")
        ))),
    }
}

/// Every chartbook template, how many charts it lays out and how many
/// chartbooks are on it; * marks the open chartbook's.
fn book_template_list(
    templates: &[crate::book_templates::BookTemplate],
    workspace: &Workspace,
    as_json: bool,
) -> String {
    use crate::book_templates as bt;
    let open = workspace.books().get(workspace.active()).and_then(bt::linked);
    if as_json {
        let rows = templates
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "name": t.name,
                    "charts": t.shape.panes.len(),
                    "chartbooks": bt::usage(workspace.books(), t.id),
                    "open": open == Some(t.id),
                })
                .to_string()
            })
            .collect();
        return wrap_list("book_templates", rows);
    }
    if templates.is_empty() {
        return "no chartbook templates; save one with `omacharts chartbook template save NAME`\n"
            .into();
    }
    templates
        .iter()
        .map(|t| {
            let books = match bt::usage(workspace.books(), t.id) {
                1 => "1 chartbook".to_string(),
                n => format!("{n} chartbooks"),
            };
            format!(
                "{}{:<5} {:<20} {:<9} {books}",
                if open == Some(t.id) { "* " } else { "  " },
                format!("id:{}", t.id),
                t.name,
                charts_counted(t.shape.panes.len()),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// A name as typed, refusing a blank one: a template nobody can name is one
/// nobody can pick again.
fn template_name(m: &clap::ArgMatches, id: &str) -> Result<String, Fault> {
    let name = required(m, id)?.trim();
    if name.is_empty() {
        return Err(Fault::usage("a chart template needs a name".into()));
    }
    Ok(name.to_string())
}

/// Bring every chart on template `id` up to date: showing `indicators`, or,
/// with none, letting go of a template that has gone. How many there were.
fn follow_template(workspace: &mut Workspace, id: u32, indicators: Option<&Value>) -> usize {
    let mut count = 0;
    workspace.each_pane_mut(|pane| {
        if pane["template"].as_u64() != Some(u64::from(id)) {
            return;
        }
        count += 1;
        match indicators {
            Some(indicators) => pane["indicators"] = indicators.clone(),
            None => pane["template"] = Value::Null,
        }
    });
    count
}

/// How many charts, in every chartbook, are on template `id`.
fn charts_on(workspace: &Workspace, id: u32) -> usize {
    workspace
        .books()
        .iter()
        .flat_map(charts::panes)
        .filter(|pane| pane["template"].as_u64() == Some(u64::from(id)))
        .count()
}

fn template_list(store: &Store, workspace: &Workspace, as_json: bool) -> Result<String, Fault> {
    let default = ChartDefaults::load(store).template;
    let templates = crate::templates::all(store);
    if as_json {
        let rows = templates
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "name": t.name,
                    "indicators": t.indicators.iter().map(Indicator::label).collect::<Vec<_>>(),
                    "charts": charts_on(workspace, t.id),
                    "default": default == Some(t.id),
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("templates", rows));
    }
    if templates.is_empty() {
        return Ok("no chart templates; make one with `omacharts template create NAME`\n".into());
    }
    Ok(templates
        .iter()
        .map(|t| {
            let shows = match t.indicators.is_empty() {
                true => "no indicators".to_string(),
                false => t.indicators.iter().map(Indicator::label).collect::<Vec<_>>().join(", "),
            };
            let charts = match charts_on(workspace, t.id) {
                1 => "1 chart".to_string(),
                n => format!("{n} charts"),
            };
            format!(
                "{}{:<5} {:<20} {:<9} {shows}",
                if default == Some(t.id) { "* " } else { "  " },
                format!("id:{}", t.id),
                t.name,
                charts,
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

/// `chart indicator`, for a template: the same actions and flags, and every
/// chart on the template follows.
fn template_indicator(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    workspace: &mut Workspace,
) -> Result<String, Fault> {
    let action = required(m, "ACTION")?.as_str();
    let template = find_template(store, required(m, "TEMPLATE")?)?;
    let mut list: Vec<Value> =
        template.indicators.iter().map(to_value).collect::<Result<_, _>>()?;
    if action == "list" {
        return Ok(list_indicators(&list, json!({"template": template.name}), as_json));
    }

    let wanted = wanted_indicator(m, None, 0)?;
    let kind = wanted_kind(m, action, &list, wanted, &format!("chart template {:?}", template.name))?;
    let mut edits = Edits::read(m)?;
    if edits.touches_colours() {
        edits.look = Some(ColourLook::load(store));
    }
    let text = edit_indicators(wanted, action, kind, &edits, &mut list, "this chart template")
        .map_err(|why| refused_on(why, kind, &given_settings(m)))?;
    let indicators: Vec<Indicator> = serde_json::from_value(Value::Array(list))
        .map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
    crate::templates::set_indicators(store, template.id, indicators.clone());
    let following = follow_template(workspace, template.id, Some(&to_value(&indicators)?));
    workspace.save(store);

    let text = match following {
        0 => format!("{text} in chart template {:?}", template.name),
        1 => format!("{text} in chart template {:?}, and on the chart using it", template.name),
        n => format!("{text} in chart template {:?}, and on the {n} charts using it", template.name),
    };
    said(as_json, json!({"template": template.id, "message": text, "charts": following}), text)
}

/// What a new chart opens with, read or chosen.
fn template_default(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let Some(selector) = arg(m, "TEMPLATE") else {
        let current = ChartDefaults::load(store)
            .template
            .and_then(|id| crate::templates::get(store, id));
        let text = match &current {
            Some(t) => format!("new charts open with chart template {:?}", t.name),
            None => "new charts open with no chart template".to_string(),
        };
        return said(as_json, json!({"template": current.map(|t| t.name)}), text);
    };
    let (value, text) = default_template(store, selector)?;
    store.set_setting(crate::chart_defaults::SETTING_TEMPLATE, &value);
    said(as_json, json!({"template": value}), text)
}

/// What to store for "new charts open with `selector`", and how to say so.
///
/// Shared by `template default` and `config set chart_template`, so that the
/// setting only ever holds an id that names a template, or `none`: a name
/// stored there would read as no template at all, and look as though it
/// worked.
fn default_template(store: &Store, selector: &str) -> Result<(String, String), Fault> {
    if selector.eq_ignore_ascii_case(crate::chart_defaults::NO_TEMPLATE) {
        return Ok((
            crate::chart_defaults::NO_TEMPLATE.to_string(),
            "new charts open with no chart template".to_string(),
        ));
    }
    let template = find_template(store, selector)?;
    Ok((
        template.id.to_string(),
        format!("new charts open with chart template {:?}", template.name),
    ))
}

// -- what is open ---------------------------------------------------------

/// The live picture, in one call.
///
/// One command rather than `chartbook current` and `chart current`, so the
/// answer cannot disagree with itself because something moved between two
/// reads. Everything it names is spelled the way the other verbs accept it,
/// so a snapshot composes into the next command without translation.
fn status(store: &Store, window_open: bool, as_json: bool) -> Result<String, Fault> {
    let workspace = Workspace::load(store);
    let at = workspace.active().min(workspace.books().len().saturating_sub(1));
    let book = workspace.books().get(at).cloned().unwrap_or_else(|| json!({}));
    let focused = book["focused"].as_u64().unwrap_or(0) as u32;
    let order = charts::leaves(&book["layout"]);
    let position = order.iter().position(|id| *id == focused);

    let charts_json: Vec<String> = order
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let pane = charts::panes(&book).iter().find(|p| p["id"].as_u64() == Some(*id as u64))?;
            Some(format!(
                "{{\"position\":{i},\"target\":\"pos:{i}\",\"focused\":{},\"chart\":{}}}",
                Some(*id) == Some(focused),
                pane_json(pane)
            ))
        })
        .collect();

    if as_json {
        return Ok(format!(
            "{{\"windowOpen\":{window_open},\"chartbook\":{},\"target\":{},\"watchlist\":{},\
             \"sidebar\":{},\"drawingTools\":{},\"focusedPosition\":{},\"charts\":[{}]}}\n",
            super::json_string(&workspace.name_of(at)),
            super::json_string(&format!("id:{at}")),
            book["watchlist"],
            sidebar_of(store, &book),
            tools_out(store),
            match position {
                Some(at) => at.to_string(),
                None => "null".to_string(),
            },
            charts_json.join(",")
        ));
    }

    let mut out = match window_open {
        true => String::new(),
        false => "nothing is open; this is what was stored when the window last closed\n\n"
            .to_string(),
    };
    // Nothing arranged at all is not a chartbook with nothing in it, and
    // naming one that does not exist would be an answer a caller acts on.
    if workspace.books().is_empty() {
        out.push_str("no chartbooks yet; open the app once, or create one\n");
        return Ok(out);
    }
    out.push_str(&format!("chartbook  {} (id:{at})\n", workspace.name_of(at)));
    out.push_str(&format!(
        "sidebar {}, drawing tools {}\n",
        switch_word(sidebar_of(store, &book)),
        switch_word(tools_out(store)),
    ));
    for (i, id) in order.iter().enumerate() {
        let Some(pane) = charts::panes(&book).iter().find(|p| p["id"].as_u64() == Some(*id as u64))
        else {
            continue;
        };
        out.push_str(&format!(
            "{} pos:{i}  {:<10} {:<5} {}\n",
            if *id == focused { "*" } else { " " },
            spell(pane["symbol"].as_str().unwrap_or("?"), pane["suffix"].as_str()),
            pane["timeframe"].as_str().unwrap_or(""),
            group_label(pane.group()),
        ));
    }
    Ok(out)
}

/// Whether a pointer on a chart draws a line on the other charts of the same
/// symbol.
///
/// One setting for the whole app rather than one per chart, which is why it
/// reads and writes a setting rather than a pane. The same key the
/// preferences' switch writes, so `config set sync_crosshair` reaches it too.
fn crosshair(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    const KEY: &str = "sync_crosshair";
    let Some(state) = arg(m, "STATE") else {
        let on = store.setting_bool(KEY, true);
        return match as_json {
            true => Ok(format!("{}\n", json!({"crosshairSync": on}))),
            false => Ok(format!("{}\n", if on { "on" } else { "off" })),
        };
    };
    let on = state == "on";
    store.set_setting_bool(KEY, on);
    said(
        as_json,
        json!({"crosshairSync": on}),
        format!("crosshair syncing across charts of the same symbol is {state}"),
    )
}

fn switch_word(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// Whether a stored chartbook shows the sidebar. A book written before it
/// remembered opens as the window's own setting says, as the window does.
fn sidebar_of(store: &Store, book: &Value) -> bool {
    book["sidebar_shown"].as_bool().unwrap_or_else(|| {
        let window = crate::windows::entry(store, charts::target(store));
        crate::windows::flag(store, window.as_ref(), SHOW_WATCHLIST, true)
    })
}

/// Whether the drawing tools are out in the window a command acts on, as it
/// last wrote down.
fn tools_out(store: &Store) -> bool {
    let window = crate::windows::entry(store, charts::target(store));
    crate::windows::flag(store, window.as_ref(), SHOW_DRAWING_TOOLS, false)
}

/// Whether the drawing tools are out down the left of the window.
///
/// One setting for the window rather than one per chartbook, as the key
/// keeps it. With a window, the window puts them out or away, as the key
/// does, and writes the setting doing it.
fn drawing_tools(store: &Store, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    let Some(state) = arg(m, "STATE") else {
        if let Some(live) = live {
            live.flush_workspace();
        }
        let on = tools_out(store);
        return match as_json {
            true => Ok(format!("{}\n", json!({"drawingTools": on}))),
            false => Ok(format!("{}\n", switch_word(on))),
        };
    };
    let on = state == "on";
    match live {
        Some(live) => live.show_drawing_tools(on),
        None => {
            store.set_setting_bool(SHOW_DRAWING_TOOLS, on);
            crate::windows::update(store, charts::target(store), |window| window[SHOW_DRAWING_TOOLS] = json!(on));
        }
    }
    said(
        as_json,
        json!({"drawingTools": on}),
        format!("the drawing tools are {}", if on { "out" } else { "put away" }),
    )
}

/// Whether a chartbook shows the sidebar, its watchlist down the right.
///
/// Kept with each chartbook, as the corner button keeps it. The open one is
/// shown or hidden by the window, through that button; another is written
/// down for when it is next opened.
fn chartbook_sidebar(store: &Store, m: &clap::ArgMatches, as_json: bool, live: Option<&dyn Live>) -> Result<String, Fault> {
    let mut workspace = Workspace::load(store);
    let at = workspace.resolve(arg(m, "book").map(String::as_str))?;
    let name = workspace.name_of(at);
    let Some(state) = arg(m, "STATE") else {
        let on = sidebar_of(store, workspace.book(at)?);
        return match as_json {
            true => Ok(format!("{}\n", json!({"chartbook": name, "sidebar": on}))),
            false => Ok(format!("{}\n", switch_word(on))),
        };
    };
    let on = state == "on";
    match live {
        Some(live) if at == workspace.active() => live.show_sidebar(on),
        _ => {
            workspace.book_mut(at)?["sidebar_shown"] = json!(on);
            workspace.save(store);
            // The window holds every chartbook it has, and would write the
            // old answer back over this one at its next save.
            if let Some(live) = live {
                live.reload_workspace();
            }
        }
    }
    said(
        as_json,
        json!({"chartbook": name, "sidebar": on}),
        format!("chartbook {name:?} {} the sidebar", if on { "shows" } else { "hides" }),
    )
}

// -- settings and cache ---------------------------------------------------

/// Which feeds there are, which is stored, and which this process is using.
///
/// The three can differ: a launch given `--provider` is using one while
/// another is stored, and that is worth seeing at a glance rather than
/// being a thing somebody discovers from a chart.
fn provider_list(store: &Store, as_json: bool) -> Result<String, Fault> {
    crate::feeds::remember_logins(store);
    let stored = crate::feeds::stored(store).id;
    let in_use = crate::feeds::in_use(store).id;
    if as_json {
        let rows = providers::offered()
            .map(|feed| {
                json!({
                    "id": feed.id,
                    "label": feed.label,
                    "serves": feed.serves,
                    "freshness": providers::freshness(feed.id),
                    "delivery": providers::built_or_default(feed.id).delivery().word(),
                    "stored": feed.id == stored,
                    "inUse": feed.id == in_use,
                    "needsSignIn": feed.needs_sign_in(),
                    "experimental": feed.experimental,
                    "session": providers::standing_line(feed.id),
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("providers", rows));
    }
    // A login's feed is called by more than a word, `rithmic@<login>`, and
    // the column is as wide as the widest name so the labels line up.
    let width = providers::offered().map(|feed| feed.id.chars().count()).max().unwrap_or(0).max(8);
    Ok(providers::offered()
        .map(|feed| {
            let mut note = match (feed.id == stored, feed.id == in_use) {
                (true, true) => "in use".to_string(),
                (true, false) => "stored, not in use".to_string(),
                (false, true) => "in use, not stored".to_string(),
                (false, false) => String::new(),
            };
            if let Some(standing) = providers::standing_line(feed.id) {
                if !note.is_empty() {
                    note.push_str(" · ");
                }
                note.push_str(&lowered(&standing));
            }
            // The word rides with what the feed serves rather than with
            // the note beside it: it is a fact about the feed, true whether
            // or not this machine is using it.
            let mut serves = providers::described(feed);
            if feed.experimental {
                serves.push_str(" · experimental");
            }
            format!("{:<width$} {} · {}{}", feed.id, feed.label, serves, suffixed(&note))
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

/// A line with its first letter lowered, to sit inside another: what it
/// names keeps its own spelling.
fn lowered(line: &str) -> String {
    let mut chars = line.chars();
    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

fn suffixed(note: &str) -> String {
    match note.is_empty() {
        true => String::new(),
        false => format!("   ({note})"),
    }
}

/// The chosen feed in detail: is it ready, if not what is missing, how it
/// delivers bars, and what is being streamed right now.
///
/// The settings panel says none of this in words — it offers one action,
/// and which one it is says whether a session exists — so this is where the
/// session, the files it lives in and the state of every subscription are
/// spelled out for somebody who needs them.
fn provider_status(store: &Store, live: Option<&dyn Live>, as_json: bool) -> Result<String, Fault> {
    crate::feeds::remember_logins(store);
    let stored = crate::feeds::stored(store);
    let in_use = crate::feeds::in_use(store);
    let access = providers::access(in_use.id);
    let browser = providers::can_sign_in(in_use.id);
    let places = providers::places(in_use.id);
    let delivery = providers::built_or_default(in_use.id).delivery();
    let streaming = live.map(|live| live.streaming());

    if as_json {
        return Ok(format!(
            "{}\n",
            json!({
                "id": in_use.id,
                "label": in_use.label,
                "serves": in_use.serves,
                "freshness": providers::freshness(in_use.id),
                "delivery": delivery.word(),
                "subscriptions": streaming.as_deref().map(|reports| {
                    reports.iter().map(subscription_json).collect::<Vec<_>>()
                }),
                "stored": stored.id,
                "forThisLaunch": crate::feeds::for_this_launch().map(|feed| feed.id),
                "needsSignIn": in_use.needs_sign_in(),
                "ready": access.as_ref().map(|access| access.ready()).unwrap_or(true),
                "session": providers::standing_line(in_use.id),
                "browser": browser.as_ref().ok(),
                "cannotSignIn": browser.as_ref().err(),
                "files": places
                    .iter()
                    .map(|(what, path)| json!({"what": what, "path": path}))
                    .collect::<Vec<_>>(),
            })
        ));
    }

    let mut out = format!("{} · {}\n", in_use.label, providers::described(in_use));
    if stored.id != in_use.id {
        out.push_str(&format!(
            "in use in the open window; {} is stored\n",
            stored.label
        ));
    }
    match &access {
        None => out.push_str("nothing to sign in to; it works as it is\n"),
        Some(access) => {
            out.push_str(&format!("{}\n", providers::standing_line(in_use.id).unwrap_or_else(|| access.line())));
            if !access.ready() {
                out.push_str("charts will be empty until you sign in: omacharts provider login\n");
            }
        }
    }
    if let Err(why) = &browser
        && in_use.needs_sign_in()
    {
        out.push_str(&format!("{why}\n"));
    }
    for (what, path) in places {
        out.push_str(&format!("{}: {path}\n", what.to_lowercase()));
    }
    for line in streaming_lines(delivery, streaming.as_deref()) {
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// How bars reach a chart, and — for a feed that streams — what the window
/// holds a subscription to right now.
///
/// Honest about what has and has not arrived. A subscription that is open
/// with nothing ticked says so, rather than implying data is flowing: with
/// the market shut that is the normal state of a live chart, and the one
/// thing somebody checking whether streaming works needs to be told.
fn streaming_lines(delivery: omacharts_engine::Delivery, streaming: Option<&[crate::live::Report]>) -> Vec<String> {
    use omacharts_engine::Delivery;
    let mut lines = Vec::new();
    match delivery {
        Delivery::Polled => {
            lines.push("delivery: polled — charts are refetched on a timer".into());
            return lines;
        }
        Delivery::Streamed => {
            lines.push(
                "delivery: streamed — bars arrive as they print, and nothing fetches on a timer"
                    .into(),
            );
        }
    }
    match streaming {
        None => lines.push("no window is open, so nothing is subscribed".into()),
        Some([]) => lines.push("nothing is being streamed: no chart is showing this feed".into()),
        Some(reports) => {
            lines.push(format!(
                "streaming {} series:",
                reports.len()
            ));
            for report in reports {
                lines.push(format!("  {}", subscription_line(report)));
            }
        }
    }
    lines
}

/// One subscription, in one line.
fn subscription_line(report: &crate::live::Report) -> String {
    use crate::live::ReportState;

    let charts = match report.charts {
        1 => "1 chart".to_string(),
        n => format!("{n} charts"),
    };
    let mut line = format!("{} {} · {charts}", report.symbol, report.native.key());
    match &report.state {
        ReportState::Opening => line.push_str(" · waiting for the first snapshot"),
        ReportState::Live => {
            line.push_str(&format!(" · {} bars", report.bars));
            if let Some(ts) = report.last_bar {
                line.push_str(&format!(" · last bar {}", when(ts)));
            }
            match report.updated_ago {
                Some(ago) => line.push_str(&format!(" · updated {} ago", ago_text(ago))),
                None => line.push_str(" · nothing has arrived since the snapshot"),
            }
        }
        ReportState::Lost { why, retrying } => {
            line.push_str(&format!(" · lost: {}", why.message()));
            line.push_str(if *retrying { " · retrying" } else { " · not retrying" });
        }
    }
    line
}

fn subscription_json(report: &crate::live::Report) -> serde_json::Value {
    use crate::live::ReportState;

    let (state, why, retrying) = match &report.state {
        ReportState::Opening => ("opening", None, None),
        ReportState::Live => ("live", None, None),
        ReportState::Lost { why, retrying } => ("lost", Some(why.message()), Some(*retrying)),
    };
    json!({
        "symbol": report.symbol,
        "resolution": report.native.key(),
        "charts": report.charts,
        "bars": report.bars,
        "lastBar": report.last_bar,
        "updatedSecondsAgo": report.updated_ago.map(|ago| ago.as_secs()),
        "state": state,
        "why": why,
        "retrying": retrying,
    })
}

/// A unix second as a clock time in the local zone, which is where the
/// person reading it is sitting.
fn when(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|utc| chrono::DateTime::<chrono::Local>::from(utc).format("%H:%M").to_string())
        .unwrap_or_else(|| ts.to_string())
}

fn ago_text(ago: std::time::Duration) -> String {
    let secs = ago.as_secs();
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3_600 {
        format!("{} min", secs / 60)
    } else {
        format!("{} h", secs / 3_600)
    }
}

/// Sign in to a feed, in a browser the person drives themselves.
///
/// Runs in the terminal it was typed in — see `spec::IN_THE_CALLER` — and
/// blocks for as long as the sign-in takes, printing what the browser is
/// doing to stderr as it goes. The lines go to stderr rather than into the
/// result because they are progress rather than an answer: `--json` stays
/// one object on stdout, which is what something parsing this needs.
fn provider_login(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    crate::feeds::remember_logins(store);
    let feed = named_or_chosen(store, m)?;
    if !feed.needs_sign_in() {
        return Err(Fault::refused(format!(
            "{} needs no signing in; it works as it is",
            feed.label
        )));
    }
    let with = providers::can_sign_in(feed.id).map_err(|why| Fault::new(super::EXIT_ERROR, why))?;

    // A browser sign-in is one the person drives; a form's is a check of
    // what is saved, which the window's session then signs in with.
    match feed.setup.map(|setup| setup.how()) {
        Some(providers::How::Browser) => eprintln!("a browser is opening at {}; sign in there", feed.label),
        _ => eprintln!("checking the {} login: {with}", feed.label),
    }
    providers::sign_in(feed.id, |line| eprintln!("{line}"))
        .map_err(|error| Fault::new(super::EXIT_ERROR, error))?;

    let access = providers::standing_line(feed.id);
    said(
        as_json,
        json!({"id": feed.id, "session": access}),
        format!("signed in to {}", feed.label),
    )
}

fn provider_logout(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let feed = named_or_chosen(store, m)?;
    if !feed.needs_sign_in() {
        return Err(Fault::refused(format!(
            "{} has nothing saved to forget",
            feed.label
        )));
    }
    // Saying what was there beats "ok": somebody signing out twice should
    // be able to tell the difference.
    crate::feeds::remember_logins(store);
    let had = providers::access(feed.id).is_some_and(|access| !matches!(access, providers::Access::Missing));
    providers::sign_out(feed.id).map_err(|error| Fault::new(super::EXIT_ERROR, error))?;
    crate::feeds::forget_login(store, feed.id);
    said(
        as_json,
        json!({"id": feed.id, "forgotten": had}),
        match had {
            true => format!("forgot the saved {} session", feed.label),
            false => format!("no saved {} session to forget", feed.label),
        },
    )
}

/// Set up a feed the app keeps the setup of — a folder on this disk, say —
/// with `KEY=VALUE`s on top of what it had, or with what it finds on this
/// machine when given none, and add it to the feeds. A value that makes it
/// unusable is refused and nothing is kept; one that leaves it only half
/// set up is kept, and said so.
fn provider_setup(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let name = required(m, "NAME")?;
    let feed = providers::listed(name)
        .ok_or_else(|| Fault::not_found(format!("no such data feed: {name:?}; the feeds are {}", feed_names())))?;
    let Some(setup) = feed.setup.filter(|_| crate::feeds::kept_here(feed)) else {
        return Err(Fault::refused(format!(
            "{} is not set up here: {}",
            feed.label,
            match feed.needs_sign_in() {
                true => "sign in to it with `omacharts provider login`",
                false => "it works as it is",
            }
        )));
    };
    let given: Vec<String> = m.get_many::<String>("VALUE").map(|values| values.cloned().collect()).unwrap_or_default();
    let before = crate::feeds::setup_of(store, feed.id);
    let mut saved = before.clone();
    for value in &given {
        let Some((key, value)) = value.split_once('=') else {
            return Err(Fault::usage(format!("{value:?} is not KEY=VALUE")));
        };
        let Some(field) = setup.fields().iter().find(|field| field.key.eq_ignore_ascii_case(key.trim())) else {
            let keys: Vec<&str> = setup.fields().iter().map(|field| field.key).collect();
            return Err(Fault::usage(format!("{} has no {key:?}; it takes {}", feed.label, keys.join(", "))));
        };
        saved = saved.with(field.key, value);
    }
    if given.is_empty() {
        saved = setup.found().ok_or_else(|| {
            Fault::new(super::EXIT_ERROR, format!("{} was not found on this machine; say where it is", feed.label))
        })?;
    }
    // Tried before it is kept: a value that cannot work goes back to what
    // was there.
    setup.remember(saved.clone());
    if let providers::Access::Expired(problem) = setup.access() {
        setup.remember(before);
        return Err(Fault::new(super::EXIT_ERROR, format!("{}: {problem}", feed.label)));
    }
    crate::feeds::set_up(store, feed, saved.clone());
    crate::feeds::add_feed(store, feed.id);
    let standing = providers::standing_line(feed.id).unwrap_or_default();
    let values: Vec<String> = saved.values.iter().map(|(key, value)| format!("{key}={value}")).collect();
    said(
        as_json,
        json!({"id": feed.id, "values": saved.values, "ready": setup.access().ready(), "session": standing}),
        format!("set up {}: {} · {}", feed.label, values.join(" "), lowered(&standing)),
    )
}

/// The feed a command named, or the one in use.
fn named_or_chosen(
    store: &Store,
    m: &clap::ArgMatches,
) -> Result<&'static providers::Listed, Fault> {
    match arg(m, "NAME") {
        Some(name) => providers::listed(name).ok_or_else(|| {
            Fault::not_found(format!(
                "no such data feed: {name:?}; the feeds are {}",
                feed_names()
            ))
        }),
        None => Ok(crate::feeds::in_use(store)),
    }
}

fn feed_names() -> String {
    providers::offered().map(|feed| feed.id).collect::<Vec<_>>().join(", ")
}

/// Every feature flag and whether it is on, as the settings say: what a
/// window open on them has switched on too.
fn features_list(store: &Store, as_json: bool) -> Result<String, Fault> {
    let flags = crate::features::FLAGS;
    if as_json {
        let rows = flags
            .iter()
            .map(|flag| {
                json!({
                    "name": flag.name,
                    "on": crate::features::stored(store, flag.feature),
                    "default": flag.default,
                    "description": flag.about,
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("features", rows));
    }
    let width = flags.iter().map(|flag| flag.name.len()).max().unwrap_or(0);
    Ok(flags
        .iter()
        .map(|flag| {
            let state = if crate::features::stored(store, flag.feature) { "on" } else { "off" };
            format!("{:<width$} {state:<4} {}\n", flag.name, flag.about)
        })
        .collect())
}

/// Switch a feature flag, and have an open window put in or take out what
/// it switches, at once.
fn features_set(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    on: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let name = required(m, "FEATURE")?;
    let Some(flag) = crate::features::named(name) else {
        let known: Vec<&str> = crate::features::FLAGS.iter().map(|flag| flag.name).collect();
        return Err(Fault::not_found(format!("no feature called {name:?}; the features are {}", known.join(", "))));
    };
    let changed = crate::features::set(store, flag.feature, on);
    if changed && let Some(live) = live {
        live.adopt_features();
    }
    let state = if on { "on" } else { "off" };
    let text = match changed {
        true => format!("{} is {state}", flag.name),
        false => format!("{} was already {state}", flag.name),
    };
    said(as_json, json!({"name": flag.name, "on": on, "changed": changed}), text)
}

fn config_list(store: &Store, as_json: bool) -> Result<String, Fault> {
    // The feature flags are not listed: they are `features`' to show.
    let settings: Vec<(String, String)> =
        store.settings().into_iter().filter(|(key, _)| !key.starts_with(crate::features::PREFIX)).collect();
    if as_json {
        let rows = settings
            .iter()
            .map(|(k, v)| json!({"key": k, "value": v}).to_string())
            .collect();
        return Ok(wrap_list("settings", rows));
    }
    Ok(settings
        .iter()
        .map(|(k, v)| format!("{k:<24} {}", truncate(v, 60)))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

fn config_get(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let key = required(m, "KEY")?;
    // What dictation tells the agent is empty until somebody writes in it,
    // and empty is an answer, not something missing.
    // And so is the model dictation asks an agent for: empty is its own.
    let unset = (key == crate::dictation::CONTEXT || model_agent(key).is_some()).then(String::new);
    let value = store
        .setting(key)
        .or(unset)
        .ok_or_else(|| Fault::not_found(format!("{key:?} has never been set")))?;
    match as_json {
        true => Ok(format!("{}\n", json!({"key": key, "value": value}))),
        false => Ok(format!("{value}\n")),
    }
}

fn config_set(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let key = required(m, "KEY")?;
    let value = required(m, "VALUE")?;

    // `config set` writes any setting by name, and that is the point of it.
    // The feed is the one value naming something from a closed set, where a
    // misspelling is not stored nonsense but a silent fall back to Yahoo —
    // somebody who typed `thinkorswimm` would chart from the wrong source
    // and be told it worked. So this one is checked, and stored canonically
    // so that `TOS` and `tos` are the same choice rather than two.
    // The header too, so a typo is refused here rather than read back later
    // as a header missing a part. Either section, and a part placed in one
    // leaves the other, as it does in the preferences.
    if let Some(section) = crate::header::Section::ALL.into_iter().find(|section| section.setting() == key) {
        let parts = crate::header::parse(value).map_err(Fault::usage)?;
        let value = crate::header::spell(&parts);
        let mut header = crate::header::load(store);
        header.set(section, parts);
        crate::header::save(store, &header);
        let text = match section {
            crate::header::Section::Left => format!("every chart's header shows {value}"),
            crate::header::Section::Center => format!("every chart's header shows {value} in the center"),
            crate::header::Section::Right => format!("every chart's header shows {value} on the right"),
        };
        return said(as_json, json!({"key": key, "value": value}), text);
    }
    // The templates themselves are a document `template` keeps, with the
    // charts on them holding copies; written raw, the charts would not follow.
    // The clock every chart reads: a zone nobody has heard of would be read
    // back as New York with nothing said, so it is refused here.
    if key == crate::clock::SETTING_ZONE {
        let zone = crate::clock::parse_zone(value).map_err(Fault::usage)?;
        crate::clock::save_zone(store, zone);
        let text = match zone {
            omacharts_engine::clock::ChartZone::Exchange => {
                "each chart reads the time in its own exchange's time zone".to_string()
            }
            _ => format!("charts read the time in {}", zone.label()),
        };
        return said(as_json, json!({"key": key, "value": zone.key()}), text);
    }
    if key == crate::clock::SETTING_FORMAT {
        let format = crate::clock::parse_format(value).map_err(Fault::usage)?;
        crate::clock::save_format(store, format);
        let text = format!("charts write times as {}", format.label());
        return said(as_json, json!({"key": key, "value": format.key()}), text);
    }
    // A sensitivity out of range would be read back clamped, which is not
    // what was asked for, so it is refused here.
    if key == crate::zoom::SETTING {
        let percent = crate::zoom::parse(value).map_err(Fault::usage)?;
        crate::zoom::save(store, percent);
        let text = format!("charts zoom at {percent}% sensitivity");
        return said(as_json, json!({"key": key, "value": percent.to_string()}), text);
    }
    // How the charts write P&L, and what 1R is worth: either read back as
    // money or as 500 when it is nonsense, so nonsense is refused here.
    if key == chart_pnl::DISPLAY {
        let display = chart_pnl::parse_display(value).map_err(Fault::usage)?;
        chart_pnl::save_display(store, display);
        let text = match display {
            chart_pnl::Display::Money => "charts show P&L as money".to_string(),
            chart_pnl::Display::Risk => format!(
                "charts show P&L in R, 1R being {}",
                chart_pnl::amount_text(chart_pnl::r_amount(store))
            ),
        };
        return said(as_json, json!({"key": key, "value": display.key()}), text);
    }
    if key == chart_pnl::R_AMOUNT {
        let amount = chart_pnl::parse_amount(value).map_err(Fault::usage)?;
        chart_pnl::save_amount(store, amount);
        let amount = chart_pnl::amount_text(amount);
        let text = format!("1R is {amount}");
        return said(as_json, json!({"key": key, "value": amount}), text);
    }
    // Read back clamped, so a figure out of range is refused rather than
    // stored as something else.
    if key == crate::chart_defaults::SETTING_OHLC_THICKNESS {
        let thickness = parse_thickness(value, key)?;
        store.set_setting(key, &thickness.to_string());
        let text = format!("new charts draw OHLC bars {thickness}px wide");
        return said(as_json, json!({"key": key, "value": thickness.to_string()}), text);
    }
    if key == crate::chart_defaults::SETTING_CONTINUOUS {
        let join = omacharts_engine::continuous::Adjustment::from_key(value)
            .ok_or_else(|| Fault::usage(format!("{value:?} is not back-adjusted or as-traded")))?;
        store.set_setting(key, join.key());
        let text = format!("new charts join a futures root's months {}", join.label().to_lowercase());
        return said(as_json, json!({"key": key, "value": join.key()}), text);
    }
    if key == crate::templates::SETTING {
        return Err(Fault::usage(
            "chart templates are changed with `omacharts template …`, not `config set`".into(),
        ));
    }
    if key == crate::chart_defaults::SETTING_TEMPLATE {
        let (value, text) = default_template(store, value)?;
        store.set_setting(key, &value);
        return said(as_json, json!({"key": key, "value": value}), text);
    }
    // One feed, as there used to be: it goes on top of the order, and the
    // order is what is stored. Said back as what was asked for.
    if key == crate::feeds::ONE_FEED {
        let feed = providers::listed(value).ok_or_else(|| {
            Fault::usage(format!("no such data feed: {value:?}; the feeds are {}", feed_names()))
        })?;
        crate::feeds::put_on_top(store, feed);
        let text = format!("set {key} to {}", feed.id);
        return said(as_json, json!({"key": key, "value": feed.id}), text);
    }
    // The order itself: a list of feeds this build knows, Yahoo included
    // where it goes, and left out to chart without it.
    if key == crate::feeds::SETTING {
        let order: Vec<String> = serde_json::from_str(value).map_err(|_| {
            let example = providers::offered().map(|feed| feed.id).find(|id| *id != providers::DEFAULT);
            let example = example.unwrap_or(providers::DEFAULT);
            Fault::usage(format!("{key} is a JSON list of feeds, such as [\"{example}\"]"))
        })?;
        if let Some(unknown) = order.iter().find(|id| providers::listed(id).is_none()) {
            return Err(Fault::usage(format!(
                "no such data feed: {unknown:?}; the feeds are {}",
                feed_names()
            )));
        }
        crate::feeds::save_order(store, &order);
        let stored = crate::feeds::stored_order(store);
        let text = format!("set {key} to {}", serde_json::to_string(&stored).unwrap_or_default());
        return said(as_json, json!({"key": key, "value": stored}), text);
    }
    // The model dictation asks an agent for, kept per agent: only for the
    // agents dictation runs itself, and empty for the agent's own.
    if let Some(agent) = key.strip_prefix(crate::dictation::agent::MODEL_PREFIX) {
        let agent = model_agent(key).ok_or_else(|| {
            let known: Vec<String> =
                crate::dictation::agent::Agent::ALL.iter().map(|agent| agent.id().to_string()).collect();
            Fault::usage(format!(
                "dictation does not choose a model for {agent:?}; it does for {}",
                known.join(", ")
            ))
        })?;
        let value = value.trim().to_string();
        store.set_setting(&crate::dictation::agent::model_setting(agent), &value);
        let text = match value.is_empty() {
            true => format!("dictation lets {} use its default model", agent.label()),
            false => format!("dictation asks {} for {value}", agent.label()),
        };
        return said(as_json, json!({"key": key, "value": value}), text);
    }
    // Prose, said back as what was stored rather than echoed whole: it can
    // run to paragraphs. Empty clears it.
    if key == crate::dictation::CONTEXT {
        let value = value.trim().to_string();
        store.set_setting(key, &value);
        let text = match value.is_empty() {
            true => "dictation sends the agent no extra context".to_string(),
            false => format!("dictation sends the agent {} characters of extra context", value.chars().count()),
        };
        return said(as_json, json!({"key": key, "value": value}), text);
    }
    let value = value.to_string();

    store.set_setting(key, &value);
    said(as_json, json!({"key": key, "value": value}), format!("set {key} to {value}"))
}

/// The agent an `agent_model.<agent>` setting is for, when dictation runs it.
fn model_agent(key: &str) -> Option<crate::dictation::agent::Agent> {
    key.strip_prefix(crate::dictation::agent::MODEL_PREFIX).and_then(crate::dictation::agent::Agent::named)
}

/// Where the scheme to go back to when the colour is put back is remembered.
///
/// Monochrome is a scheme like any other, so choosing it without
/// writing this down would throw away a palette somebody had picked and leave
/// them on the default when they changed their mind.
const COLOURED_BARS: &str = "coloured_bar_scheme";

/// Which palette every chart paints from, vivid, soft, quiet or monochrome,
/// asked the way people arrive at it, and the two switches worn over it.
///
/// `config set bar_scheme theme-mono` reaches the same scheme, and is not the
/// same command: it does not remember what to go back to, so putting the
/// colour back lands on the default rather than on the scheme that was in use.
///
/// `coloured`, `hollow` and `red-up` are what a released version took, when
/// a hollow rise and the colours the other way round were schemes of their
/// own; a script written then still works. `coloured` is `vivid`, and the
/// other two are `vivid` with that switch on, on every chart, which
/// `chart set --hollow-up`, `chart set --swap-colours` and `config set` do
/// one at a time.
fn config_bars(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    // Spelled as a palette, whatever an older version wrote: a scheme id
    // that is not one names colours that now live in a theme, or a look that
    // is now a switch.
    let colouring = |id: Option<String>| {
        omacharts_engine::BarColouring::from_key(id.as_deref().unwrap_or(""))
            .unwrap_or_default()
            .key()
            .to_string()
    };
    let current = colouring(store.setting(crate::theming::SETTING_BARS));
    let worn = crate::chart_defaults::stored_colouring(store);
    let answer = |scheme: &str, hollow_up: bool, swapped: bool| {
        let mut text = spell_bars(scheme).to_string();
        if hollow_up {
            text.push_str(", hollow");
        }
        if swapped {
            text.push_str(", swapped");
        }
        text
    };
    let Some(state) = arg(m, "STATE") else {
        return match as_json {
            true => Ok(format!(
                "{}\n",
                json!({"bars": spell_bars(&current), "scheme": current, "hollow_up": worn.hollow_up, "swapped": worn.swapped})
            )),
            false => Ok(format!("{}\n", answer(&current, worn.hollow_up, worn.swapped))),
        };
    };
    let state = state.as_str();

    let scheme = match state {
        "monochrome" => THEME_MONO_ID.to_string(),
        "soft" => THEME_SOFT_ID.to_string(),
        "quiet" => THEME_QUIET_ID.to_string(),
        // "vivid", and "coloured", "hollow" and "red-up" with it: stay on the
        // palette in use if it already carries the direction in colour, and
        // otherwise go back to the one it was left from.
        _ if spell_bars(&current) == "vivid" => current.clone(),
        _ => colouring(store.setting(COLOURED_BARS)),
    };
    let hollow = state == "hollow";
    let turn_round = state == "red-up";
    let was = scheme == current && (!hollow || worn.hollow_up) && (!turn_round || worn.swapped);
    // Leaving a palette somebody picked: remember it to come back to.
    if scheme != current && spell_bars(&current) == "vivid" {
        store.set_setting(COLOURED_BARS, &current);
    }
    store.set_setting(crate::theming::SETTING_BARS, &scheme);
    // Charts are painted one by one now, so the question asked of the whole
    // app is answered on every chart as well as for the next one — what
    // "Apply to all charts" does with the same choice in the preferences.
    let mut workspace = charts::Workspace::load(store);
    workspace.set_on_every_pane("colouring", json!(scheme));
    if hollow {
        store.set_setting_bool(crate::chart_defaults::SETTING_HOLLOW_UP, true);
        workspace.set_on_every_pane("hollow_up", json!(true));
    }
    if turn_round {
        store.set_setting_bool(crate::chart_defaults::SETTING_SWAP_COLOURS, true);
        workspace.set_on_every_pane("swapped", json!(true));
    }
    workspace.save(store);
    if let Some(live) = live {
        live.adopt_theming();
    }
    let text = match (state, was) {
        // Said rather than silently done, because "it was already monochrome"
        // and "it is monochrome now" are different answers to somebody
        // checking their own work.
        (_, true) => format!("bars were already {state}"),
        ("monochrome", _) => "bars are monochrome; the colours are remembered".to_string(),
        ("soft", _) => "bars carry their direction in two soft colours, a slate and a sand".to_string(),
        ("quiet", _) => "bars carry their direction in two greys".to_string(),
        ("hollow", _) => format!("rising bars are hollow, in the {scheme:?} scheme"),
        ("red-up", _) => format!("rising bars are red and falling bars green, in the {scheme:?} scheme"),
        _ => format!("bars carry their direction in colour again, in the {scheme:?} scheme"),
    };
    let (hollow_up, swapped) = (worn.hollow_up || hollow, worn.swapped || turn_round);
    said(as_json, json!({"bars": state, "scheme": scheme, "hollow_up": hollow_up, "swapped": swapped}), text)
}

/// `config themes`: every theme on offer, as Preferences › Theme lists them
/// — the desktop's first, followed as it changes, then the shipped ones,
/// every Omarchy theme installed, and the user's own — the one in use
/// marked. The ids are what `config set theme` takes.
fn config_themes(store: &Store, as_json: bool) -> Result<String, Fault> {
    use omacharts_engine::theme::{Mode, Source, OMARCHY_ID};
    let theming = crate::theming::Theming::load(store);
    let active = theming.theme().id;
    let kind = |theme: &omacharts_engine::theme::Theme| match theme.source {
        _ if theme.id == OMARCHY_ID => "system",
        Source::BuiltIn => "shipped",
        Source::Custom => "custom",
        Source::Omarchy => "installed",
    };
    let mode = |mode: Mode| match mode {
        Mode::Dark => "dark",
        Mode::Light => "light",
    };
    let themes = theming.themes();
    if as_json {
        let rows = themes
            .iter()
            .map(|theme| {
                json!({
                    "id": theme.id,
                    "name": theme.name,
                    "mode": mode(theme.mode),
                    "kind": kind(theme),
                    "follows_desktop": theme.id == OMARCHY_ID,
                    "active": theme.id == active,
                })
                .to_string()
            })
            .collect();
        return Ok(wrap_list("themes", rows));
    }
    let width = themes.iter().map(|theme| theme.id.chars().count()).max().unwrap_or(0);
    let lines: Vec<String> = themes
        .iter()
        .map(|theme| {
            let follows = match theme.id == OMARCHY_ID {
                true => ", follows the desktop",
                false => "",
            };
            format!(
                "{}{:<width$}  {} ({}, {}{follows})",
                if theme.id == active { "* " } else { "  " },
                theme.id,
                theme.name,
                kind(theme),
                mode(theme.mode),
            )
        })
        .collect();
    Ok(lines.join("\n") + "\n")
}

/// Which of the four answers a scheme is.
fn spell_bars(scheme: &str) -> &'static str {
    match scheme {
        THEME_MONO_ID => "monochrome",
        THEME_SOFT_ID => "soft",
        THEME_QUIET_ID => "quiet",
        _ => "vivid",
    }
}

/// The palette a stored chart paints from and the switches it wears: what
/// it says, or, from before they were switches, whether its colouring was a
/// scheme an older version wrote for the look.
fn stored_look(pane: &Value) -> omacharts_engine::theme::StoredColouring {
    let written = pane["colouring"]
        .as_str()
        .and_then(omacharts_engine::BarColouring::from_stored)
        .unwrap_or_default();
    omacharts_engine::theme::StoredColouring {
        colouring: written.colouring,
        hollow_up: pane["hollow_up"].as_bool().unwrap_or(written.hollow_up),
        swapped: pane["swapped"].as_bool().unwrap_or(written.swapped),
    }
}

/// The widget in the Omarchy bar.
///
/// These three reach into `~/.config/omarchy` rather than the database or the
/// arrangement, which is why they neither flush nor refresh a window that is
/// open, and why a desktop with no bar is reported rather than refused: having
/// no Omarchy shell is a fact about the machine, not a command that went
/// wrong. The switch in Preferences writes the same two things.
fn plugin_status(home: &std::path::Path, as_json: bool) -> Result<String, Fault> {
    let where_at = crate::bar_plugin::location(home);
    let at = where_at.display();
    let (available, installed) =
        (crate::bar_plugin::available(home), crate::bar_plugin::installed(home));
    match as_json {
        true => Ok(format!(
            "{}\n",
            json!({
                "id": crate::bar_plugin::PLUGIN_ID,
                "omarchy": available,
                "installed": installed,
                "path": where_at,
            })
        )),
        false => Ok(match (available, installed) {
            (false, _) => format!("no Omarchy bar on this desktop; nothing in {at}\n"),
            (true, true) => format!("in the bar, from {at}\n"),
            (true, false) => format!("not in the bar; it would go in {at}\n"),
        }),
    }
}

fn plugin_install(home: &std::path::Path, as_json: bool) -> Result<String, Fault> {
    if !crate::bar_plugin::available(home) {
        return said(
            as_json,
            json!({"omarchy": false, "installed": false}),
            "no Omarchy bar on this desktop, so there is nowhere to put the widget".to_string(),
        );
    }
    // Already in the bar means bring it up to date rather than write it again:
    // a widget installed once and never touched runs whichever version shipped
    // the day the switch was flicked.
    let already = crate::bar_plugin::installed(home);
    let done = match already {
        true => crate::bar_plugin::refresh(home),
        false => crate::bar_plugin::install(home),
    };
    done.map_err(|e| Fault::new(super::EXIT_ERROR, e))?;
    let at = crate::bar_plugin::location(home);
    said(
        as_json,
        json!({"omarchy": true, "installed": true, "updated": already, "path": at}),
        match already {
            true => format!("already in the bar; brought it up to date in {}", at.display()),
            false => format!("installed in the bar, in {}", at.display()),
        },
    )
}

fn plugin_uninstall(home: &std::path::Path, as_json: bool) -> Result<String, Fault> {
    // Idempotent on purpose: a script that takes the widget out should not
    // have to ask first, and "it was already gone" is the outcome it wanted.
    if !crate::bar_plugin::installed(home) {
        return said(
            as_json,
            json!({"installed": false, "removed": false}),
            "not in the bar, so there was nothing to remove".to_string(),
        );
    }
    crate::bar_plugin::remove(home).map_err(|e| Fault::new(super::EXIT_ERROR, e))?;
    said(as_json, json!({"installed": false, "removed": true}), "taken out of the bar".to_string())
}

fn cache_status(store: &Store, as_json: bool) -> Result<String, Fault> {
    let (used, limit, series) = (store.used_bytes(), store.cache_limit(), store.cached_series());
    if limit == crate::cache::UNLIMITED {
        return match as_json {
            true => Ok(format!(
                "{}\n",
                json!({"series": series, "usedBytes": used, "limitBytes": null, "percent": null})
            )),
            false => Ok(format!("{series} series · {} · no limit\n", bytes(used))),
        };
    }
    let share = if limit > 0 { used as f64 / limit as f64 * 100.0 } else { 0.0 };
    match as_json {
        true => Ok(format!(
            "{}\n",
            json!({"series": series, "usedBytes": used, "limitBytes": limit, "percent": share.round()})
        )),
        false => Ok(format!(
            "{series} series · {} of {} · {}%\n",
            bytes(used),
            bytes(limit),
            share.round()
        )),
    }
}

fn cache_clear(store: &Store, as_json: bool) -> Result<String, Fault> {
    let series = store.cached_series();
    store
        .clear_market_data()
        .map_err(|e| Fault::new(super::EXIT_ERROR, e.to_string()))?;
    said(as_json, json!({"cleared": series}), format!("cleared {series} cached series"))
}

fn cache_limit(store: &Store, m: &clap::ArgMatches, as_json: bool) -> Result<String, Fault> {
    let Some(text) = arg(m, "SIZE") else {
        let limit = store.cache_limit();
        return match (as_json, limit == crate::cache::UNLIMITED) {
            (true, true) => Ok(format!("{}\n", json!({"limitBytes": null}))),
            (true, false) => Ok(format!("{}\n", json!({"limitBytes": limit}))),
            (false, true) => Ok("unlimited\n".to_string()),
            (false, false) => Ok(format!("{}\n", bytes(limit))),
        };
    };
    if text.trim().eq_ignore_ascii_case("unlimited") {
        store.set_cache_limit(crate::cache::UNLIMITED);
        return said(as_json, json!({"limitBytes": null}), "the cache will keep everything".to_string());
    }
    let parsed = parse_bytes(text)
        .ok_or_else(|| Fault::usage(format!("{text:?} is not a size; try 512MB, 2GB or unlimited")))?;
    store.set_cache_limit(parsed);
    said(
        as_json,
        json!({"limitBytes": parsed}),
        format!("the cache will be pruned back under {}", bytes(parsed)),
    )
}

fn backup_fault(error: crate::backup::Error) -> Fault {
    Fault::new(super::EXIT_ERROR, error.to_string())
}

fn backup_json(backup: &crate::backup::Backup) -> Value {
    json!({
        "name": backup.name,
        "takenAt": backup.taken.to_rfc3339(),
        "bytes": backup.bytes,
        "schema": backup.schema,
    })
}

fn backup_list(store: &Store, as_json: bool) -> Result<String, Fault> {
    let settings = store.path().ok_or_else(|| backup_fault(crate::backup::Error::NoFile))?;
    let backups = crate::backup::list(settings);
    if as_json {
        return Ok(format!(
            "{}\n",
            json!({
                "folder": crate::backup::dir(settings).to_string_lossy(),
                "backups": backups.iter().map(backup_json).collect::<Vec<_>>(),
            })
        ));
    }
    if backups.is_empty() {
        return Ok("no backups yet; one is taken when the window opens\n".to_string());
    }
    let mut out = String::new();
    for backup in &backups {
        out.push_str(&format!(
            "{}  {}  {:>8}  schema {}\n",
            backup.name,
            crate::backup::local_stamp(backup.taken),
            crate::ui::preferences::describe_bytes(backup.bytes as i64),
            backup.schema.map(|v| v.to_string()).unwrap_or_else(|| "?".to_string()),
        ));
    }
    Ok(out)
}

fn backup_create(store: &Store, as_json: bool) -> Result<String, Fault> {
    let (backup, fresh) = crate::backup::take(store).map_err(backup_fault)?;
    let mut value = backup_json(&backup);
    value["new"] = json!(fresh);
    said(
        as_json,
        value,
        match fresh {
            true => format!(
                "backed up the settings to {} ({})",
                backup.name,
                crate::ui::preferences::describe_bytes(backup.bytes as i64)
            ),
            false => format!("nothing changed since {}, so nothing new was kept", backup.name),
        },
    )
}

fn backup_restore(
    store: &Store,
    m: &clap::ArgMatches,
    as_json: bool,
    live: Option<&dyn Live>,
) -> Result<String, Fault> {
    let name = required(m, "NAME")?;
    // A file is a file brought from elsewhere; anything else names a backup.
    // A relative path was made absolute where it was typed — see
    // `cli::caller_paths` — so by here it is either a full path or a name.
    let path = match name.strip_prefix("~/") {
        Some(rest) => crate::store::home().join(rest),
        None => std::path::PathBuf::from(name),
    };
    // One of this machine's own backups, however it was named, is restored
    // as that backup: everything in it, this machine's settings included.
    let own = store
        .path()
        .map(crate::backup::dir)
        .zip(path.parent())
        .is_some_and(|(folder, parent)| {
            folder.canonicalize().ok() == parent.canonicalize().ok() && parent.exists()
        });
    let restored = match (path.is_file() || name.contains('/')) && !own {
        true => crate::backup::restore_file(store, &path),
        false => crate::backup::restore(
            store,
            path.file_name().and_then(|n| n.to_str()).unwrap_or(name),
        ),
    }
    .map_err(backup_fault)?;
    // The window holds the theme, the feed and the rail in memory. The
    // arrangement is reloaded after this returns, like any command that
    // writes it.
    if let Some(live) = live {
        live.adopt_theming();
        live.adopt_feed();
        live.adopt_zoom();
        live.adopt_pnl();
        live.reload_watchlists();
    }
    said(
        as_json,
        json!({"restored": backup_json(&restored.from), "kept": backup_json(&restored.kept)}),
        format!(
            "restored the settings from {} ({}); what they replaced is kept as {}",
            restored.from.name,
            crate::backup::local_stamp(restored.from.taken),
            restored.kept.name,
        ),
    )
}

// -- shared -------------------------------------------------------------

/// `update check` and `update download`: ask GitHub now, whenever the last
/// check was, and with `download` put a newer release in place for the next
/// launch.
///
/// Only an installed omacharts updates. Anything else — a build in
/// `target/`, the tests — is refused before anything is asked for, which is
/// also what keeps the example run by the tests off the network.
fn update_now(as_json: bool, download: bool) -> Result<String, Fault> {
    use crate::update::{self, Checked, Shelf, Version};
    let origin = updating_origin()?;
    if update::updates_off() {
        return Err(Fault::new(
            super::EXIT_REFUSED,
            format!("updates are switched off for this launch by {}", update::NO_UPDATE_ENV),
        ));
    }
    let shelf = Shelf::new(update::shelf_dir());
    let running = Version::running();
    let installed = || update::installed_version(origin);
    let checked = update::check(&update::GitHub::new(), &shelf, running, &installed, download)
        .map_err(|failure| Fault::new(super::EXIT_ERROR, format!("update: {failure}")))?;
    let installed = installed();
    let ready = checked.restart_brings(running, installed);
    let (latest, text) = match checked {
        Checked::UpToDate { latest } => (latest, format!("up to date · {} is the newest release", latest.max(running))),
        Checked::Available { latest } => (latest, format!("{latest} is available · `omacharts update download` gets it")),
        Checked::Publishing { latest } => (latest, format!("{latest} is being published · not yet downloadable")),
        Checked::Ready { latest, .. } => (
            latest,
            match ready {
                Some(version) => format!("{version} is ready · the next launch uses it"),
                None => format!("up to date · {} is the newest release", latest.max(running)),
            },
        ),
        Checked::Overtaken { version } => (version, format!("up to date · {installed} was installed meanwhile")),
    };
    said(
        as_json,
        json!({
            "running": running.to_string(),
            "installed": installed.to_string(),
            "latest": latest.to_string(),
            "ready": ready.map(|version| version.to_string()),
            "available": matches!(checked, Checked::Available { .. }),
        }),
        text,
    )
}

/// The installed omacharts this process came from, for a command that
/// changes what it runs. Refused for anything else — a build in `target/`,
/// the tests — which is also what keeps the example run by the tests off the
/// network, and refused as root: a download made as root would be root's,
/// in whichever home `sudo -E` kept, and no launch of theirs could tidy it.
fn updating_origin() -> Result<&'static crate::update::Origin, Fault> {
    use crate::update;
    if update::as_root() {
        return Err(Fault::new(super::EXIT_REFUSED, "updates are never made as root; run this as yourself".to_string()));
    }
    update::origin().ok_or_else(|| {
        Fault::new(
            super::EXIT_REFUSED,
            format!("only the installed omacharts updates itself, {}; this one is not", update::INSTALLED_AT),
        )
    })
}

/// `update reset`: back to the installed version, and nothing given up on.
fn update_reset(as_json: bool, all: bool) -> Result<String, Fault> {
    use crate::update::{self, Shelf};
    let origin = updating_origin()?;
    let shelf = Shelf::new(update::shelf_dir());
    let installed = update::installed_version(origin);
    let removed = shelf
        .reset(installed, all)
        .map_err(|error| Fault::new(super::EXIT_ERROR, format!("update reset: {error}")))?;
    let kept = shelf.newest_ready();
    let text = match kept {
        Some(version) => format!(
            "removed {removed} · kept {version}, which has run and may have migrated the settings; \
             `omacharts update reset --all` removes it too"
        ),
        None => format!("removed {removed} · the next launch runs {installed}"),
    };
    said(
        as_json,
        json!({ "removed": removed, "kept": kept.map(|version| version.to_string()), "installed": installed.to_string() }),
        text,
    )
}

/// Say what happened, in whichever form was asked for.
///
/// A mutation that printed nothing would leave a caller that cannot look at
/// the screen with no way to tell a success from a no-op but to go and ask.
pub(super) fn said(as_json: bool, value: Value, text: String) -> Result<String, Fault> {
    match as_json {
        true => Ok(format!("{value}\n")),
        false => Ok(format!("{text}\n")),
    }
}

pub(super) fn wrap_list(name: &str, rows: Vec<String>) -> String {
    format!("{{\"{name}\":[{}]}}\n", rows.join(","))
}

/// Read an argument that this verb may not have.
///
/// Clap panics when asked for an id the subcommand never defined, and the
/// arms below are shared between verbs that take a chartbook and verbs that
/// do not. Asking politely is the difference between a missing flag and a
/// crash.
pub(super) fn arg<'a>(m: &'a clap::ArgMatches, id: &str) -> Option<&'a String> {
    m.try_get_one::<String>(id).ok().flatten()
}

/// An argument the table marks required, as a failure rather than a crash.
///
/// Clap has already refused a command that left one out, so nothing here
/// means this arm and the table disagree about the argument's name — which is
/// how `chart focus` shipped looking for an `ID` the table calls `CHART`. That
/// was an `expect`, and a panic in a command runs inside the window, where it
/// crosses GLib's C trampoline and aborts the process rather than unwinding:
/// the arrangement on screen is gone, from a bug in a command that could have
/// just failed.
pub(super) fn required<'a>(m: &'a clap::ArgMatches, id: &str) -> Result<&'a String, Fault> {
    arg(m, id).ok_or_else(|| {
        Fault::new(
            super::EXIT_ERROR,
            format!("this build cannot read its own {id} argument, which is a bug in it"),
        )
    })
}

pub(super) fn flag(m: &clap::ArgMatches, id: &str) -> bool {
    m.try_get_one::<bool>(id).ok().flatten().copied().unwrap_or(false)
}

/// A ticker as typed, and the venue suffix it was given or spelled with.
///
/// `--suffix TW` and `2330.TW` say the same thing, and people type the second
/// because it is what every chart and every quote page shows. A dot that is
/// not a venue — `BRK.B` — is part of the ticker, and so is one the inventory
/// lists whole: `FTSEMIB.MI` is an index, not a Milan listing.
fn listing(
    index: &omacharts_engine::SearchIndex,
    symbol: &str,
    suffix: Option<String>,
) -> (String, Option<String>) {
    let symbol = symbol.to_uppercase();
    // A formula carries its legs' suffixes inside it: `GC/SAN.MC` is one
    // symbol, not `GC/SAN` in Madrid, and `SPY-SAP.DE` not `SPY-SAP` there.
    if suffix.is_some()
        || index.find(&symbol, None).is_some()
        || omacharts_engine::formula::looks_like(&symbol)
        || (symbol.contains('-') && index.resolve(&symbol, None).is_some())
    {
        return (symbol, suffix);
    }
    // A dated contract however it was typed, ESH27 or ES H7, as the exchange
    // spells it: ESH7.
    if let Some((root, month)) = omacharts_engine::contracts::parse(&symbol, omacharts_engine::contracts::today())
        && index.find(&root, None).is_some_and(|i| i.kind == omacharts_engine::InstrumentKind::FutureRoot)
    {
        return (omacharts_engine::contracts::symbol(&root, month), None);
    }
    match omacharts_engine::symbols::split_suffix(&symbol) {
        (ticker, Some(venue)) => (ticker.to_string(), Some(venue.to_string())),
        _ => (symbol, None),
    }
}

/// How an instrument is written where a person reads it.
pub fn spell(symbol: &str, suffix: Option<&str>) -> String {
    match suffix.filter(|s| !s.is_empty()) {
        Some(suffix) => format!("{symbol}.{suffix}"),
        None => symbol.to_string(),
    }
}

fn truncate(text: &str, width: usize) -> String {
    match text.chars().count() > width {
        false => text.to_string(),
        true => text.chars().take(width - 1).collect::<String>() + "…",
    }
}

fn bytes(count: i64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let n = count as f64;
    if n >= GB {
        format!("{:.1} GB", n / GB)
    } else {
        format!("{:.0} MB", n / MB)
    }
}

fn parse_bytes(text: &str) -> Option<i64> {
    let cleaned = text.trim().to_uppercase().replace(' ', "");
    let (number, scale) = if let Some(rest) = cleaned.strip_suffix("GB") {
        (rest, 1024.0 * 1024.0 * 1024.0)
    } else if let Some(rest) = cleaned.strip_suffix("MB") {
        (rest, 1024.0 * 1024.0)
    } else if let Some(rest) = cleaned.strip_suffix('B') {
        (rest, 1.0)
    } else {
        (cleaned.as_str(), 1.0)
    };
    let value: f64 = number.parse().ok()?;
    (value > 0.0).then_some((value * scale) as i64)
}

fn completions(shell: &str) -> String {
    super::completions::script(shell)
}

fn man_page() -> String {
    super::completions::man()
}

/// The agents, or the one directory, a `skill` verb acts on.
///
/// Reads the selection off the command line and leaves every decision about
/// what it means to `super::skill`, which owns the list of agents.
fn chosen_agents(m: &clap::ArgMatches) -> Vec<super::skill::Agent> {
    let selected: Vec<&str> = super::skill::KNOWN
        .iter()
        .filter(|known| flag(m, known.flag))
        .map(|known| known.flag)
        .collect();
    super::skill::chosen(&selected, arg(m, "to").map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An indicator written as a line of text is the one `chart indicator
    /// add` makes of the same words, and each setting the line reads is
    /// taken by exactly the indicators the command takes it for: one
    /// reading of the settings, whichever way they are given.
    #[test]
    fn a_written_indicator_is_the_one_the_command_adds() {
        use omacharts_engine::indicators::written;
        let mut parser = parser::command_for(&["omacharts".into(), "chart".into()]);
        for line in [
            "sma --period 200",
            "ema --period 21",
            "vwap --anchor week --bands 1,3",
            "bollinger --period 30 --deviations 2.5 --bands none",
            "macd --fast 30 --slow 40 --signal 5",
            "stochastic --period 21 --k-smooth 5 --d-period 4",
            "rsi --period 9",
            "atr --period 20",
            "market_profile --tpo-minutes 15 --row-ticks 4 --value-area 0.8 --anchor week",
            "volume_profile --rows 40 --value-area 0.6 --profile-method delta --anchor month",
            "cvd --anchor never",
            "footprint --row-ticks 2",
            "large_orders --rth-threshold 100 --eth-threshold 30 --combine off",
        ] {
            let written = written::parse(line).unwrap();
            let mut words: Vec<String> = ["omacharts", "chart", "indicator", "add"].map(String::from).to_vec();
            words.extend(line.split_whitespace().map(String::from));
            let m = parser.try_get_matches_from_mut(&words).unwrap();
            let m = m.subcommand_matches("chart").and_then(|m| m.subcommand_matches("indicator")).unwrap();
            let kind = indicator_kind(m, "add").unwrap();
            let mut added = serde_json::to_value(Indicator::new(1, kind)).unwrap();
            Edits::read(m).unwrap().apply(&mut added, kind).unwrap();
            let added: Indicator = serde_json::from_value(added).unwrap();
            assert_eq!(written, added, "{line}");
        }

        for setting in written::SETTINGS {
            let flag = super::super::spec::INDICATOR_FLAGS.iter().find(|flag| flag.long == *setting).unwrap();
            let (_, takes) = indicator_flag_kinds().iter().find(|(long, _)| long == setting).unwrap();
            for kind in IndicatorKind::ALL {
                let line = format!("{} --{setting} {}", kind.key(), sample(flag));
                assert_eq!(written::parse(&line).is_ok(), takes.contains(&kind), "{line}");
            }
        }
    }

    fn run(line: &str, store: &Store) -> Outcome {
        let args: Vec<String> =
            std::iter::once("omacharts".to_string()).chain(line.split_whitespace().map(String::from)).collect();
        dispatch(&args, store, None, &super::super::Here)
    }

    /// A company that listed this morning: no listing has it, the feed does,
    /// and every command that names it asks the feed rather than refusing.
    /// The feed is `inventory::testing::Newly`, which a test build asks
    /// instead of the real ones.
    #[test]
    fn a_ticker_no_listing_has_is_asked_of_the_feed() {
        let store = bare();
        run("chartbook create Main --symbol SPY --switch", &store);

        let search = json_of(&run("symbol search zqnew --json", &store));
        assert_eq!(search["symbols"][0]["symbol"], "ZQNEW", "{search}");
        assert_eq!(search["symbols"][0]["name"], "Zq Newly Listed, Inc.");

        let shown = run("symbol show ZQNEW", &store);
        assert_eq!(shown.code, 0, "{}", shown.err);
        assert!(shown.out.contains("Zq Newly Listed, Inc."), "{}", shown.out);
        assert!(shown.out.contains("NasdaqGS"), "{}", shown.out);

        let set = run("chart set --book Main --symbol zqnew", &store);
        assert_eq!(set.code, 0, "{}", set.err);
        assert!(set.out.contains("ZQNEW"), "{}", set.out);

        let added = run("watchlist add Default ZQFND", &store);
        assert_eq!(added.code, 0, "{}", added.err);

        // A feed that does not know it either: refused, saying who was asked.
        let refused = run("chart set --book Main --symbol zzzqx", &store);
        assert_eq!(refused.code, super::super::EXIT_NOT_FOUND);
        assert!(refused.err.contains("no instrument called ZZZQX"), "{}", refused.err);
        assert!(refused.err.contains("Test Feed does not know ZZZQX"), "{}", refused.err);
        assert!(refused.err.contains("omacharts symbol search ZZZQX"), "{}", refused.err);
        // A word a listed name answers to is a name, not asked about.
        assert!(!crate::inventory::names_it("Antero Resources", "ant"));
        assert!(crate::inventory::names_it("NVIDIA Corporation", "nvidia"));

        // And a search adds nothing for it, as before.
        assert_eq!(run("symbol search ZZZQX", &store).code, super::super::EXIT_NOT_FOUND);
    }

    /// `symbol refresh` never reaches GitHub from a test, and failing to
    /// reach anything is an error that says search is unharmed.
    #[test]
    fn a_refresh_that_reaches_nothing_says_search_is_unharmed() {
        let out = run("symbol refresh", &bare());
        assert_eq!(out.code, super::super::EXIT_ERROR);
        assert!(out.err.contains("search keeps the listings it had"), "{}", out.err);
        assert!(super::super::runs_in_the_caller(&["omacharts".into(), "symbol".into(), "refresh".into()]));
        assert!(super::super::tells_the_window(&["omacharts".into(), "symbol".into(), "refresh".into()]));
        assert_eq!(run("symbol reload", &bare()).out, "", "silent: refresh has had its say");
    }

    /// A store whose new charts open with nothing on them, said outright.
    ///
    /// A fresh profile's charts open on none already; this names none as
    /// the choice, which the tests below count indicators from.
    /// A store with nothing chosen, and the default list linked to no
    /// group, so the charts the tests make move one at a time unless a test
    /// links them: the link groups' own tests say so where they do.
    fn bare() -> Store {
        let store = Store::memory().unwrap();
        store.set_setting(
            crate::chart_defaults::SETTING_TEMPLATE,
            crate::chart_defaults::NO_TEMPLATE,
        );
        store.set_watchlist_group(crate::store::DEFAULT_WATCHLIST, LinkGroup::Unlinked);
        store
    }

    /// A store whose new charts open on the "Default" chart template,
    /// holding volume, as somebody who chose it has them — which the
    /// template tests below are about.
    fn on_default() -> Store {
        let store = Store::memory().unwrap();
        let default = crate::templates::all(&store)[0].id;
        store.set_setting(crate::chart_defaults::SETTING_TEMPLATE, &default.to_string());
        store
    }

    fn json_of(out: &Outcome) -> Value {
        assert_eq!(out.code, 0, "{}", out.err);
        serde_json::from_str(&out.out).unwrap()
    }

    /// A new chart, of a new chartbook or a split's other half from
    /// nothing, opens on no template; chosen as the default, a template is
    /// what it opens on.
    #[test]
    fn a_new_chart_opens_on_no_template_unless_one_was_chosen() {
        let store = Store::memory().unwrap();
        run("chartbook create Macro --switch", &store);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(listed["indicators"], json!([]));
        let charts = Workspace::load(&store);
        assert_eq!(charts::panes(&charts.books()[0])[0]["template"], Value::Null);

        let store = on_default();
        run("chartbook create Macro --switch", &store);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(listed["indicators"][0]["kind"], "volume");
        let charts = Workspace::load(&store);
        let default = crate::templates::all(&store)[0].id;
        assert_eq!(charts::panes(&charts.books()[0])[0]["template"], json!(default));
    }

    /// Order templates made, listed, put in order and removed from the
    /// command line, and a chart put on one by name and off it with none.
    #[test]
    fn order_templates_are_set_listed_moved_and_removed() {
        let store = Store::memory().unwrap();
        assert!(run("trading templates", &store).out.contains("no order templates"));
        let out = run("trading templates set Scalp --target 8t --stop 4t", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.starts_with("Scalp: +8t"), "{}", out.out);
        let out = run("trading templates set Runner --target 1r@1/2 --target 2r --stop 0.5r --json", &store);
        let listed = json_of(&out);
        let runner = &listed["templates"][1];
        assert_eq!((runner["name"].as_str(), runner["key"].as_str()), (Some("Runner"), Some("Ctrl+Shift+2")));
        assert_eq!(runner["targets"][0], json!({"mode": "r", "value": 1.0, "quantity": "1/2"}));
        assert_eq!(runner["targets"][1]["quantity"], "rest", "the last takes the rest");
        assert_eq!(runner["stops"][0], json!({"mode": "r", "value": 0.5, "quantity": "all"}), "a multiple of R, never money");
        assert_eq!(runner["summary"], "+1R 1/2 · +2R rest | −0.5R");
        let out = run("trading templates set Ladder --target 8t --target 16t@2 --target 40t", &store);
        assert!(out.out.starts_with("Ladder: +8t ×1 · +16t ×2 · +40t rest"), "1 contract without an @: {}", out.out);
        assert_eq!(run("trading templates remove Ladder", &store).code, 0);
        // Half off at 1.5R, the other half left without a target.
        let out = run("trading templates set Half --target 1.5r@1/2 --stop 1r --json", &store);
        let half = &json_of(&out)["templates"][2];
        assert_eq!(half["summary"], "+1.5R 1/2 | −1R");
        assert_eq!(half["targets"][0], json!({"mode": "r", "value": 1.5, "quantity": "1/2"}));
        assert_eq!(half["stops"][0]["quantity"], "all");
        assert_eq!(run("trading templates remove Half", &store).code, 0);
        for money in ["--target $250r", "--stop $500r"] {
            assert_ne!(run(&format!("trading templates set Runner {money}"), &store).code, 0, "{money}: R in money");
        }
        assert_ne!(run("trading templates set Swing", &store).code, 0, "a new template with no exits");
        assert_eq!(run("trading templates set Runner --rename Scalp", &store).code, super::super::EXIT_REFUSED);

        assert_eq!(run("trading templates move Runner 1", &store).code, 0);
        let names: Vec<String> = json_of(&run("trading templates list --json", &store))["templates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["Runner", "Scalp"]);

        run("chartbook create Desk --switch", &store);
        assert_eq!(run("chart set --book Desk --order-template scalp", &store).code, 0);
        let chart = json_of(&run("chart list --book Desk --json", &store))["charts"][0].clone();
        let id = json_of(&run("trading templates --json", &store))["templates"][1]["id"].clone();
        assert_eq!(chart["order_template"], id);
        assert_eq!(run("chart set --book Desk --order-template Nope", &store).code, super::super::EXIT_NOT_FOUND);
        assert_eq!(run("chart set --book Desk --order-template none", &store).code, 0);
        assert_eq!(json_of(&run("chart list --book Desk --json", &store))["charts"][0]["order_template"], Value::Null);

        assert_eq!(run("trading templates remove scalp", &store).code, 0);
        assert_eq!(run("trading templates remove scalp", &store).code, super::super::EXIT_NOT_FOUND);
    }

    #[test]
    fn templates_are_listed_made_renamed_and_deleted() {
        let store = on_default();
        assert_eq!(run("template create Swing", &store).code, 0);
        assert_eq!(run("template rename swing Swing2", &store).code, 0);
        let listed = json_of(&run("template list --json", &store));
        let names: Vec<&str> =
            listed["templates"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, ["Default", "Swing2"]);
        assert_eq!(listed["templates"][0]["default"], true);
        assert_eq!(listed["templates"][0]["indicators"][0], "Volume");

        assert_eq!(run("template delete Swing2", &store).code, 0);
        assert_eq!(run("template delete Swing2", &store).code, super::super::EXIT_NOT_FOUND);
        assert_ne!(run("template create", &store).code, 0, "a template with no name");
    }

    /// A chart's indicators kept as a new template, which the chart is then
    /// on; and nothing made from a chart that has none.
    #[test]
    fn a_template_is_made_from_what_a_chart_shows() {
        let store = Store::memory().unwrap();
        run("chartbook create Macro --switch", &store);
        let out = run("template create Bare --from-chart", &store);
        assert_eq!(out.code, super::super::EXIT_NO_WINDOW, "answered from storage with no window");

        run("chart set --book Macro --template none", &store);
        let out = run("template create Bare --from-chart --book Macro", &store);
        assert_ne!(out.code, 0, "made a template from a chart with no indicators");
        assert!(out.err.contains("no indicators"), "{}", out.err);

        assert_eq!(run("chart indicator add rsi --book Macro --period 9", &store).code, 0);
        let out = run("template create Swing --from-chart --book Macro --json", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let id = json_of(&out)["template"].as_u64().unwrap();

        let listed = json_of(&run("template list --json", &store));
        let swing = listed["templates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Swing")
            .unwrap()
            .clone();
        assert_eq!(swing["indicators"][0], "RSI 9");
        let workspace = Workspace::load(&store);
        let at = workspace.find("Macro").unwrap();
        assert_eq!(charts::panes(&workspace.books()[at])[0]["template"].as_u64(), Some(id));

        assert_ne!(run("template create Loose --chart 0", &store).code, 0, "--chart without --from-chart");
    }

    /// Changing a template changes what every chart on it shows, in every
    /// chartbook, and leaves a chart on no template alone.
    #[test]
    fn a_template_s_indicators_are_what_its_charts_show() {
        let store = on_default();
        run("chartbook create Macro --switch", &store);
        run("chart split horizontal --book Macro", &store);
        run("chartbook create Semis", &store);
        run("chart set --book Semis --template none", &store);

        let out = run("template indicator add Default rsi --period 9", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("2 charts"), "{}", out.out);

        let kinds = |book: &str| -> Vec<Vec<String>> {
            let workspace = Workspace::load(&store);
            let at = workspace.find(book).unwrap();
            charts::panes(&workspace.books()[at])
                .iter()
                .map(|p| {
                    p["indicators"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|i| i["kind"].as_str().unwrap().to_string())
                        .collect()
                })
                .collect()
        };
        assert_eq!(
            kinds("Macro"),
            vec![vec!["volume", "session_times", "rsi"], vec!["volume", "session_times", "rsi"]]
        );
        assert_eq!(kinds("Semis"), vec![Vec::<String>::new()], "a chart on none followed anyway");

        run("template indicator set Default rsi --period 21", &store);
        run("template indicator remove Default volume", &store);
        run("template indicator remove Default session_times", &store);
        let held = json_of(&run("template indicator list Default --json", &store));
        assert_eq!(held["indicators"][0]["params"]["period"], 21);
        assert_eq!(kinds("Macro"), vec![vec!["rsi"], vec!["rsi"]]);
    }

    /// `--id` from `indicator list` says which indicator on its own: no
    /// kind is needed to set or remove it, on a chart or a template, and a
    /// kind that is not the id's is refused rather than read as another.
    #[test]
    fn an_indicator_is_set_and_removed_by_its_id_alone() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart set --book Macro --template none", &store);
        run("chart indicator add sma --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);
        let ids = |line: &str| -> Vec<(u64, String)> {
            json_of(&run(line, &store))["indicators"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| (i["id"].as_u64().unwrap(), i["kind"].as_str().unwrap().to_string()))
                .collect()
        };
        assert_eq!(ids("chart indicator list --book Macro --json"), [(1, "sma".into()), (2, "rsi".into())]);

        let out = run("chart indicator set --book Macro --id 2 --period 21", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let out = run("chart indicator remove --book Macro sma --id 2", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert!(out.err.contains("indicator 2 is RSI, not SMA"), "{}", out.err);
        let out = run("chart indicator remove --book Macro --id 9", &store);
        assert_eq!(out.code, super::super::EXIT_NOT_FOUND, "{}", out.err);
        let out = run("chart indicator remove --book Macro --id 2", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(ids("chart indicator list --book Macro --json"), [(1, "sma".into())]);

        // A template's the same.
        run("template indicator add Default rsi", &store);
        let held = ids("template indicator list Default --json");
        let (rsi, _) = held.iter().find(|(_, kind)| kind == "rsi").unwrap().clone();
        let out = run(&format!("template indicator set Default --id {rsi} --period 9"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let out = run(&format!("template indicator remove Default volume --id {rsi}"), &store);
        assert_eq!(out.code, super::super::EXIT_USAGE, "{}", out.err);
        let out = run(&format!("template indicator remove Default --id {rsi}"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(!ids("template indicator list Default --json").iter().any(|(_, kind)| kind == "rsi"));
    }

    #[test]
    fn a_chart_switches_onto_a_template_and_onto_none() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add sma --book Macro", &store);

        // Onto it: the chart's own indicators give way to the template's.
        let out = run("chart set --book Macro --template Default", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(listed["indicators"].as_array().unwrap().len(), 2);
        assert_eq!(listed["indicators"][0]["kind"], "volume");
        assert_eq!(listed["indicators"][1]["kind"], "session_times");

        // Onto none: the empty set, and no longer following.
        let out = run("chart set --book Macro --template none", &store);
        assert!(out.out.contains("no indicators"), "{}", out.out);
        run("template indicator add Default rsi", &store);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(listed["indicators"].as_array().unwrap().len(), 0, "{listed}");

        assert_eq!(
            run("chart set --book Macro --template Nothing", &store).code,
            super::super::EXIT_NOT_FOUND
        );
    }

    /// Adding to a chart on a template adds to the template, as the window
    /// does: both charts on it take the indicator, and the reply says so.
    #[test]
    fn adding_to_a_chart_on_a_template_changes_the_template() {
        let store = on_default();
        run("chartbook create Macro --switch", &store);
        run("chart split horizontal --book Macro", &store);
        let out = run("chart indicator add sma --book Macro --chart pos:0", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("in chart template \"Default\", and on the other chart using it"), "{}", out.out);

        let workspace = Workspace::load(&store);
        let panes = charts::panes(&workspace.books()[0]);
        assert!(panes[0]["template"].is_number(), "still on the template");
        assert_eq!(panes[0]["indicators"].as_array().unwrap().len(), 3, "the template's two, and the SMA");
        assert_eq!(panes[1]["indicators"].as_array().unwrap().len(), 3, "the other chart follows");
        assert_eq!(crate::templates::all(&store)[0].indicators.len(), 3);

        // And a second Session Times is refused rather than shaded twice.
        let refused = run("chart indicator add session_times --book Macro --chart pos:0", &store);
        assert_eq!(refused.code, super::super::EXIT_USAGE);
        assert!(refused.err.contains("already has Session Times"), "{}", refused.err);
    }

    /// A chart draws one footprint, the first: the author's second, with its
    /// volume profile on, was never drawn. A second is refused, with the
    /// command that changes the one there.
    #[test]
    fn a_second_footprint_is_refused() {
        let store = on_default();
        run("chartbook create Flow --switch", &store);
        let out = run("chart indicator add footprint --book Flow", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let refused = run("chart indicator add footprint --book Flow", &store);
        assert_eq!(refused.code, super::super::EXIT_USAGE);
        assert!(refused.err.contains("already has a Footprint") && refused.err.contains("indicator set footprint"), "{}", refused.err);
        let workspace = Workspace::load(&store);
        let panes = charts::panes(&workspace.books()[0]);
        let footprints = panes[0]["indicators"].as_array().unwrap().iter().filter(|i| i["kind"] == "footprint").count();
        assert_eq!(footprints, 1);
    }

    /// Nothing disappears from a chart when its template goes.
    #[test]
    fn deleting_a_template_leaves_its_charts_a_copy() {
        let store = on_default();
        run("chartbook create Macro --switch", &store);
        run("template indicator add Default ema", &store);
        let out = run("template delete Default", &store);
        assert!(out.out.contains("keeps its indicators"), "{}", out.out);

        let workspace = Workspace::load(&store);
        let pane = &charts::panes(&workspace.books()[0])[0];
        assert_eq!(pane["template"], Value::Null);
        assert_eq!(pane["indicators"].as_array().unwrap().len(), 3);
        assert_eq!(ChartDefaults::load(&store).template, None);
    }

    /// `provider setup` knows no Sierra Chart while its flag is off. On, a
    /// folder that is not Sierra Chart's is refused and nothing is kept; one
    /// that is is kept, added to the feeds, and listed as set up.
    #[test]
    fn a_feed_set_up_from_a_terminal_is_kept_and_added() {
        let store = Store::memory().unwrap();
        assert_eq!(run("provider setup sierra port=11099", &store).code, crate::cli::EXIT_NOT_FOUND, "behind its flag");
        crate::features::force(crate::features::Feature::Sierra, true);
        let root = std::env::temp_dir().join(format!("omacharts-cli-sierra-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Data")).unwrap();
        let refused = run(&format!("provider setup sierra folder={}", root.display()), &store);
        assert_eq!(refused.code, crate::cli::EXIT_ERROR, "{}", refused.out);
        assert!(refused.err.contains("Sierra Chart"), "{}", refused.err);
        assert_eq!(store.setting(crate::feeds::SETUPS), None, "nothing kept");
        std::fs::write(root.join("Sierra4.config"), b"").unwrap();
        let kept = run(&format!("provider setup sierra folder={} port=11100", root.display()), &store);
        assert_eq!(kept.code, 0, "{}", kept.err);
        assert!(kept.out.starts_with("set up Sierra Chart: "), "{}", kept.out);
        let saved = crate::feeds::setup_of(&store, "sierra");
        assert_eq!(saved.value("port"), Some("11100"));
        assert_eq!(crate::feeds::stored_order(&store), vec!["sierra", "yahoo"]);
        assert_eq!(run("provider setup sierra colour=blue", &store).code, EXIT_USAGE);
        assert_eq!(run("provider setup yahoo", &store).code, crate::cli::EXIT_REFUSED);
        crate::features::force(crate::features::Feature::Sierra, false);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_header_is_one_setting_and_a_typo_is_refused() {
        let store = bare();
        use crate::header::{Header, Part};
        let corner = vec![Part::Account, Part::DayPnl, Part::Trade, Part::Size, Part::OrderTemplate, Part::Position, Part::Total, Part::Settings, Part::Maximize, Part::Link];
        assert_eq!(crate::header::load(&store), Header::standard());
        let out = run("config set chart_header change,symbol,template", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(out.out, "every chart's header shows change,symbol,template\n");
        assert_eq!(run("config set chart_header symbol,price", &store).code, EXIT_USAGE);
        assert_eq!(
            crate::header::load(&store),
            Header { left: vec![Part::Change, Part::Symbol, Part::Template], center: vec![Part::Title], right: corner.clone() }
        );
        // The title put on the left leaves the center; the stripe put in
        // the center leaves the left.
        assert_eq!(run("config set chart_header symbol,stripe,title", &store).code, 0);
        assert_eq!(
            crate::header::load(&store),
            Header { left: vec![Part::Symbol, Part::Stripe, Part::Title], center: Vec::new(), right: corner.clone() }
        );
        assert_eq!(run("config set chart_header symbol,stripe", &store).code, 0);
        let out = run("config set chart_header_center stripe", &store);
        assert_eq!(out.out, "every chart's header shows stripe in the center\n");
        assert_eq!(
            crate::header::load(&store),
            Header { left: vec![Part::Symbol], center: vec![Part::Stripe], right: corner.clone() }
        );
        assert_eq!(run("config set chart_header_center stripe,banana", &store).code, EXIT_USAGE);
        // The right is a section like the others, and the corner's controls
        // parts like the others.
        let out = run("config set chart_header_right link,settings", &store);
        assert_eq!(out.out, "every chart's header shows link,settings on the right\n");
        assert_eq!(crate::header::load(&store).right, vec![Part::Link, Part::Settings]);
        assert_eq!(run("config set chart_header settings,symbol", &store).code, 0);
        assert_eq!(crate::header::load(&store).right, vec![Part::Link]);
        // Not a chart's to have: there is no flag for it any more.
        assert_eq!(run("chart set --header symbol", &store).code, EXIT_USAGE);
    }

    #[test]
    fn the_default_template_is_read_and_chosen_by_name() {
        let store = on_default();
        run("template create Swing", &store);
        assert!(run("template default", &store).out.contains("\"Default\""));
        assert_eq!(run("template default swing", &store).code, 0);
        let swing = crate::templates::all(&store)[1].id;
        assert_eq!(ChartDefaults::load(&store).template, Some(swing));

        // `config set` reaches the same setting, and stores an id or none.
        assert_eq!(run("config set chart_template none", &store).code, 0);
        assert_eq!(store.setting("chart_template").as_deref(), Some("none"));
        assert_eq!(run("config set chart_template Default", &store).code, 0);
        assert_eq!(ChartDefaults::load(&store).template, Some(crate::templates::all(&store)[0].id));
        assert_eq!(
            run("config set chart_template Nope", &store).code,
            super::super::EXIT_NOT_FOUND,
            "a name that is no template was stored"
        );
    }

    /// A caller who piped this text in, whatever path they named.
    struct Piped(String);

    impl Caller for Piped {
        fn read(&self, _path: &str) -> Result<String, Fault> {
            Ok(self.0.clone())
        }
    }

    fn import(file: &str, flags: &str, store: &Store) -> Outcome {
        let args: Vec<String> = ["omacharts", "watchlist", "import", "-"]
            .into_iter()
            .map(String::from)
            .chain(flags.split_whitespace().map(String::from))
            .collect();
        dispatch(&args, store, None, &Piped(file.to_string()))
    }

    /// A machine with a bit of everything an export has to carry.
    fn exporting() -> Store {
        let store = bare();
        run("watchlist add Default SPY QQQ", &store);
        run("watchlist rename Default Mine", &store);
        run("watchlist create Semis", &store);
        run("watchlist add Semis NVDA AMD", &store);
        run("section create Semis Memory", &store);
        run("watchlist add Semis MU --section Memory", &store);
        run("watchlist add Semis 2330 --suffix TW --section Memory", &store);
        // One symbol in two sections, which a list may hold on purpose.
        run("watchlist add Semis NVDA --section Memory", &store);
        store
    }

    #[test]
    fn an_export_imported_on_another_machine_comes_back_the_same() {
        let file = run("watchlist export", &exporting()).out;
        let elsewhere = bare();
        let out = import(&file, "", &elsewhere);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("Semis: created, 5 symbols in 1 section"), "{}", out.out);
        // Into the default list, whatever either side calls it, and under the
        // name it has here — even when the file replaces it.
        assert!(out.out.contains("Default: added 2 symbols"), "{}", out.out);
        assert_eq!(run("watchlist export", &elsewhere).out.replace("Default", "Mine"), file);
        assert!(import(&file, "--replace", &elsewhere).out.contains("Default: replaced"));
        assert!(run("watchlist list", &elsewhere).out.contains("Default"));
        assert_eq!(run("watchlist export", &elsewhere).out.replace("Default", "Mine"), file);
    }

    #[test]
    fn importing_the_same_file_twice_changes_nothing_the_second_time() {
        let file = run("watchlist export", &exporting()).out;
        let elsewhere = bare();
        import(&file, "", &elsewhere);
        let before = run("watchlist export", &elsewhere).out;
        let again = import(&file, "", &elsewhere);
        assert!(again.out.lines().all(|line| line.ends_with("already up to date")), "{}", again.out);
        assert_eq!(run("watchlist export", &elsewhere).out, before);
    }

    #[test]
    fn a_merge_only_adds_and_a_replace_makes_it_match() {
        let file = run("watchlist export Semis", &exporting()).out;
        let elsewhere = bare();
        run("watchlist create Semis", &elsewhere);
        run("watchlist add Semis INTC NVDA", &elsewhere);
        run("watchlist create Other", &elsewhere);

        let merged = import(&file, "", &elsewhere);
        // NVDA was already here, so it is not added to Memory as well.
        assert!(merged.out.contains("Semis: added 3 symbols and 1 section"), "{}", merged.out);
        let semis = run("watchlist show Semis", &elsewhere).out;
        // What was here stays, first; what was missing goes after it.
        assert!(semis.find("INTC").unwrap() < semis.find("AMD").unwrap(), "{semis}");

        let replaced = import(&file, "--replace", &elsewhere);
        assert!(replaced.out.contains("Semis: replaced"), "{}", replaced.out);
        assert!(!run("watchlist show Semis", &elsewhere).out.contains("INTC"));
        // A list the file does not name is never touched.
        assert!(run("watchlist list", &elsewhere).out.contains("Other"));
    }

    #[test]
    fn a_file_that_is_not_an_export_changes_nothing() {
        let store = exporting();
        let before = run("watchlist export", &store).out;
        for bad in [
            "not json",
            r#"{"omacharts": "chartbooks", "version": 1, "watchlists": []}"#,
            r#"{"omacharts": "watchlists", "version": 99, "watchlists": []}"#,
            r#"{"omacharts": "watchlists", "version": 1, "watchlists": [
                {"name": "A", "sections": []}, {"name": "a", "sections": []}]}"#,
        ] {
            let out = import(bad, "", &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{bad}: {}", out.err);
        }
        assert_eq!(run("watchlist export", &store).out, before);
    }

    /// A file exported while lists drove the nine link groups says which one
    /// each drove. A file carries a list's symbols, not how this machine's
    /// charts are linked, so the field is read past rather than refused, and
    /// nothing is written for it: the list goes beside the one on screen,
    /// as one made here does.
    #[test]
    fn a_file_that_names_a_link_group_imports_as_one_that_does_not() {
        let file = r#"{"omacharts": "watchlists", "version": 1, "watchlists": [
            {"name": "FX", "link": 3, "sections": [{"symbols": ["SPY"]}]}]}"#;
        let store = bare();
        let out = import(file, "", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(!out.out.contains("link"), "{}", out.out);
        let (fx, _) = super::find_list(&store, "FX").unwrap();
        assert_eq!(store.watchlist_group(fx), LinkGroup::Unlinked, "beside the default, on none");
        assert!(!run("watchlist export FX", &store).out.contains("link"));
    }

    /// Commands read a chart stored by an older version on the group the
    /// window puts it on, so a terminal and the window agree about one row:
    /// the nine groups straight in, a Follow chart on Group 1 and the other
    /// modes on none.
    #[test]
    fn a_chart_stored_by_an_older_version_lists_on_its_group() {
        let store = bare();
        let pane = |id: u32, link: &str| {
            format!(
                r#"{{"id":{id},"symbol":"SPY","timeframe":"1D","indicators":[],
                    "bar_style":"candles","session":"extended","show_grid":true,
                    {link}}}"#
            )
        };
        store.set_setting(
            "workspace",
            &format!(
                r#"{{"books":[{{"name":"Old","layout":{{"split":{{"horizontal":true,"ratio":0.5,
                    "first":{{"leaf":1}},"second":{{"split":{{"horizontal":true,"ratio":0.5,
                    "first":{{"leaf":2}},"second":{{"split":{{"horizontal":true,"ratio":0.5,
                    "first":{{"leaf":3}},"second":{{"leaf":4}}}}}}}}}}}}}},"focused":1,"watchlist":1,
                    "panes":[{},{},{},{}]}}],"active":0}}"#,
                pane(1, r#""linked":1"#),
                pane(2, r#""linked":4"#),
                pane(3, r#""link":"follow""#),
                pane(4, r#""link":"pinned""#)
            ),
        );
        let listed = run("chart list --book Old --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let links: Vec<&str> = (0..4).map(|n| parsed["charts"][n]["link"].as_str().unwrap()).collect();
        assert_eq!(links, ["1", "4", "1", "unlinked"], "{}", listed.out);
    }

    #[test]
    fn a_watchlist_can_be_made_filled_and_read_back() {
        let store = bare();
        assert_eq!(run("watchlist create Semis", &store).code, 0);
        let added = run("watchlist add Semis NVDA AMD AVGO", &store);
        assert_eq!(added.code, 0, "{}", added.err);
        assert!(added.out.contains("added 3"), "{}", added.out);

        let shown = run("watchlist show Semis --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        let symbols = parsed["sections"][0]["symbols"].as_array().unwrap();
        assert_eq!(symbols.len(), 3);
    }

    /// The order the sections come back in, as the rail would draw them.
    fn order_of(store: &Store, list: &str) -> Vec<String> {
        let shown = run(&format!("watchlist show {list} --json"), store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        parsed["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|section| match section["root"].as_bool() {
                Some(true) => "(no section)".to_string(),
                _ => section["name"].as_str().unwrap().to_string(),
            })
            .collect()
    }

    /// Dragging a section header in the rail, from a terminal. The symbols are
    /// positioned inside their section, so they go where it goes.
    #[test]
    fn sections_can_be_reordered_and_take_their_symbols_with_them() {
        let store = bare();
        run("section create Default Energy", &store);
        run("section create Default Metals", &store);
        run("watchlist add Default CL --section Energy", &store);
        run("watchlist add Default GC --section Metals", &store);
        assert_eq!(order_of(&store, "Default"), vec!["Energy", "Metals"]);

        let moved = run("section order Default Metals Energy", &store);
        assert_eq!(moved.code, 0, "{}", moved.err);
        assert!(moved.out.contains("Metals, Energy"), "{}", moved.out);
        assert_eq!(order_of(&store, "Default"), vec!["Metals", "Energy"]);

        let shown = run("watchlist show Default --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        assert_eq!(parsed["sections"][0]["symbols"][0]["symbol"], "GC");
        assert_eq!(parsed["sections"][1]["symbols"][0]["symbol"], "CL");
    }

    /// Naming one section is the whole gesture of "put this one first", so the
    /// rest have to keep the order they were in rather than fall into whatever
    /// order the ids happen to be.
    #[test]
    fn sections_left_out_of_an_order_keep_theirs_behind_the_ones_named() {
        let store = bare();
        for name in ["Energy", "Metals", "Crypto"] {
            run(&format!("section create Default {name}"), &store);
        }

        assert_eq!(run("section order Default Crypto", &store).code, 0);
        assert_eq!(order_of(&store, "Default"), vec!["Crypto", "Energy", "Metals"]);
    }

    /// The nameless bucket is always the first row in the rail, and there is
    /// no header to drag it by. A command that quietly gave it a position
    /// would put the loose symbols somewhere no gesture can.
    #[test]
    fn the_section_holding_loose_symbols_cannot_be_ordered() {
        let store = bare();
        run("watchlist add Default SPY", &store);
        run("section create Default Energy", &store);
        let root = run("section list Default --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&root.out).unwrap();
        let root_id = parsed["sections"][0]["id"].as_i64().unwrap();

        let refused = run(&format!("section order Default id:{root_id}"), &store);
        assert_eq!(refused.code, super::super::EXIT_REFUSED, "{}", refused.out);
        assert_eq!(order_of(&store, "Default"), vec!["(no section)", "Energy"]);
    }

    /// Naming a section twice is a line that cannot mean one thing, and
    /// guessing which of the two places was meant is worse than refusing.
    #[test]
    fn an_order_that_names_a_section_twice_is_refused() {
        let store = bare();
        run("section create Default Energy", &store);
        run("section create Default Metals", &store);
        assert_eq!(
            run("section order Default Energy Energy", &store).code,
            super::super::EXIT_USAGE
        );
        assert_eq!(run("section order Default Nope", &store).code, super::super::EXIT_NOT_FOUND);
    }

    /// Dragging a symbol between sections, from a terminal.
    #[test]
    fn a_symbol_moves_between_sections_and_says_where_it_went() {
        let store = bare();
        run("section create Default Energy", &store);
        run("watchlist add Default CL NG --section Energy", &store);
        run("watchlist add Default SPY", &store);

        let moved = run("watchlist move Default SPY --section Energy", &store);
        assert_eq!(moved.code, 0, "{}", moved.err);
        assert!(moved.out.contains("(no section)"), "{}", moved.out);
        assert!(moved.out.contains("Energy"), "{}", moved.out);

        let shown = run("watchlist show Default --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        let energy = &parsed["sections"][0];
        assert_eq!(energy["name"], "Energy", "the root is empty now and is not shown");
        let symbols: Vec<&str> = energy["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["symbol"].as_str().unwrap())
            .collect();
        assert_eq!(symbols, vec!["CL", "NG", "SPY"], "landed at the end");
    }

    /// Reordering inside one section, which is the other half of what dragging
    /// a row does and needs no destination section at all.
    #[test]
    fn a_symbol_moves_in_front_of_another_in_its_own_section() {
        let store = bare();
        run("section create Default Energy", &store);
        run("watchlist add Default CL NG BZ --section Energy", &store);

        let moved = run("watchlist move Default BZ --before CL", &store);
        assert_eq!(moved.code, 0, "{}", moved.err);

        let shown = run("watchlist show Default --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        let symbols: Vec<&str> = parsed["sections"][0]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["symbol"].as_str().unwrap())
            .collect();
        assert_eq!(symbols, vec!["BZ", "CL", "NG"]);
    }

    /// A move needs somewhere to go. Without a section or a neighbour the
    /// command would be a no-op reported as a success, which is the one answer
    /// a caller cannot act on.
    #[test]
    fn moving_a_symbol_nowhere_is_a_usage_error() {
        let store = bare();
        run("watchlist add Default SPY", &store);
        assert_eq!(run("watchlist move Default SPY", &store).code, super::super::EXIT_USAGE);
        assert_eq!(
            run("watchlist move Default NVDA --before SPY", &store).code,
            super::super::EXIT_NOT_FOUND
        );
    }

    /// One watchlist can hold the same symbol in two sections, and nothing on
    /// the command line says which one the caller was looking at. The rail has
    /// a pointer; this has to ask.
    #[test]
    fn a_symbol_in_two_sections_has_to_be_taken_out_of_the_one_named() {
        let store = bare();
        run("section create Default Energy", &store);
        run("section create Default Majors", &store);
        run("watchlist add Default CL --section Energy", &store);
        run("watchlist add Default CL --section Majors", &store);

        let refused = run("watchlist move Default CL --section Majors", &store);
        assert_eq!(refused.code, super::super::EXIT_AMBIGUOUS, "{}", refused.err);
        assert!(refused.err.contains("--from"), "{}", refused.err);

        let moved = run("watchlist move Default CL --from Energy --section Majors", &store);
        assert_eq!(moved.code, 0, "{}", moved.err);
        let shown = run("watchlist show Default --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        assert_eq!(parsed["sections"][0]["name"], "Energy");
        assert!(parsed["sections"][0]["symbols"].as_array().unwrap().is_empty(), "taken out of it");
        assert_eq!(parsed["sections"][1]["symbols"][0]["symbol"], "CL", "and still in the other");
    }

    /// An agent reads the code, not the sentence. A name that does not exist
    /// has to be distinguishable from a command that was spelled wrongly.
    #[test]
    fn naming_something_that_does_not_exist_says_so_in_the_exit_code() {
        let store = bare();
        assert_eq!(run("watchlist show Nope", &store).code, super::super::EXIT_NOT_FOUND);
        assert_eq!(run("watchlist frobnicate", &store).code, super::super::EXIT_USAGE);
    }

    #[test]
    fn the_watchlist_the_bar_widget_shows_cannot_be_deleted() {
        let store = bare();
        let refused = run("watchlist delete id:1", &store);
        assert_eq!(refused.code, super::super::EXIT_REFUSED);
        assert!(refused.err.contains("rename"), "{}", refused.err);
    }

    #[test]
    fn adding_the_same_symbol_twice_is_not_an_error() {
        let store = bare();
        run("watchlist create Semis", &store);
        assert_eq!(run("watchlist add Semis NVDA", &store).code, 0);
        assert_eq!(run("watchlist add Semis NVDA", &store).code, 0);
        let shown = run("watchlist show Semis --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        assert_eq!(parsed["sections"][0]["symbols"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_taiwan_listing_can_be_named_with_its_venue_or_with_the_flag() {
        let store = bare();
        run("watchlist create Taiwan", &store);
        let out = run("watchlist add Taiwan 2330.TW 6488.TWO", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(run("watchlist add Taiwan 2454 --suffix TW", &store).code, 0);

        let shown = run("watchlist show Taiwan --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&shown.out).unwrap();
        let stored: Vec<(String, String)> = parsed["sections"][0]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["symbol"].as_str().unwrap().into(), e["suffix"].as_str().unwrap().into()))
            .collect();
        assert_eq!(
            stored,
            [("2330", "TW"), ("6488", "TWO"), ("2454", "TW")]
                .map(|(a, b)| (a.to_string(), b.to_string())),
            "the ticker and the venue are stored apart, however they were typed"
        );
    }

    #[test]
    fn a_taiwan_listing_shows_both_its_names() {
        let store = bare();
        let out = run("symbol show 2330.TW --json", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        assert_eq!(parsed["local_name"], "台積電");
        assert_eq!(parsed["exchange"], "TWSE");
        assert_eq!(parsed["currency"], "TWD");

        let found = run("symbol search 台積電 --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&found.out).unwrap();
        assert_eq!(parsed["symbols"][0]["display"], "2330.TW", "{}", found.out);
    }

    #[test]
    fn a_dot_that_is_not_a_venue_stays_in_the_ticker() {
        let store = bare();
        // FTSEMIB.MI is an index whose canonical symbol has the dot in it.
        let out = run("symbol show FTSEMIB.MI --json", &store);
        assert_eq!(out.code, 0, "{}", out.err);
    }

    #[test]
    fn a_ticker_nobody_lists_is_refused_rather_than_stored() {
        let store = bare();
        run("watchlist create Semis", &store);
        let out = run("watchlist add Semis NOTATICKER", &store);
        assert_eq!(out.code, super::super::EXIT_NOT_FOUND);
    }

    #[test]
    fn a_section_can_become_a_watchlist_carrying_its_symbols() {
        let store = bare();
        run("section create id:1 Energy", &store);
        run("watchlist add id:1 CL --section Energy", &store);
        let out = run("section promote id:1 Energy", &store);
        assert_eq!(out.code, 0, "{}", out.err);

        let listed = run("watchlist list --json", &store);
        assert!(listed.out.contains("Energy"), "{}", listed.out);
        assert!(!run("section list id:1 --json", &store).out.contains("Energy"));
    }

    #[test]
    fn a_chartbook_can_be_created_split_and_read_back() {
        let store = bare();
        assert_eq!(run("chartbook create Macro --symbol SPY --switch", &store).code, 0);
        let split = run("chart split horizontal --book Macro", &store);
        assert_eq!(split.code, 0, "{}", split.err);

        let listed = run("chart list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["charts"].as_array().unwrap().len(), 2);
    }

    /// `chart split` gives the new chart what the old one trades with, as
    /// splitting in the window does: its account, what it trades instead
    /// and at what size, and whether it marks its fills.
    #[test]
    fn a_split_chart_keeps_what_it_trades_with() {
        let store = bare();
        ok("chartbook create Desk --symbol ES --switch", &store);
        let mut workspace = Workspace::load(&store);
        let at = workspace.find("Desk").unwrap();
        let pane = charts::panes_mut(workspace.book_mut(at).unwrap()).unwrap().first_mut().unwrap();
        pane["account"] = json!("login/952");
        pane["trading_symbol"] = json!("MES");
        pane["trading_size"] = json!({"template": "Default", "size": 2, "contract": "MES"});
        pane["shows_fills"] = json!(true);
        workspace.save(&store);

        ok("chart split horizontal --book Desk", &store);
        let panes = panes_of(&store, "Desk");
        assert_eq!(panes.len(), 2);
        for key in ["account", "trading_symbol", "trading_size", "shows_fills"] {
            assert_eq!(panes[1][key], panes[0][key], "{key}");
        }
    }

    fn ok(line: &str, store: &Store) -> String {
        let out = run(line, store);
        assert_eq!(out.code, 0, "{line}: {}", out.err);
        out.out
    }

    /// A book's charts, in layout order.
    fn panes_of(store: &Store, book: &str) -> Vec<Value> {
        let workspace = Workspace::load(store);
        let at = workspace.find(book).unwrap();
        let book = &workspace.books()[at];
        charts::leaves(&book["layout"])
            .iter()
            .map(|id| {
                charts::panes(book).iter().find(|p| p["id"].as_u64() == Some(u64::from(*id))).unwrap().clone()
            })
            .collect()
    }

    fn symbols_of(store: &Store, book: &str) -> Vec<String> {
        panes_of(store, book).iter().map(|p| p["symbol"].as_str().unwrap().to_string()).collect()
    }

    fn swing(store: &Store) -> Value {
        json!(find_template(store, "Swing").unwrap().id)
    }

    /// Two by two, with an RSI on the first chart and a chart template on
    /// the second: the mixed book the chartbook templates are for.
    fn grid_book(store: &Store, name: &str, symbol: &str) {
        ok(&format!("chartbook create {name} --symbol {symbol}"), store);
        ok(&format!("chart split horizontal --book {name} --chart pos:0"), store);
        ok(&format!("chart split vertical --book {name} --chart pos:0"), store);
        ok(&format!("chart split vertical --book {name} --chart pos:2"), store);
        ok(&format!("chart indicator add rsi --book {name} --chart pos:0"), store);
        ok("template create Swing", store);
        ok("template indicator add Swing macd", store);
        ok(&format!("chart set --book {name} --chart pos:1 --template Swing"), store);
        ok(&format!("chart set --book {name} --chart pos:2 --resolution 1h"), store);
    }

    #[test]
    fn a_chartbook_is_saved_as_a_template_and_applied_to_another() {
        let store = bare();
        grid_book(&store, "Grid", "SPY");
        ok("chartbook create Other --symbol QQQ", &store);
        assert!(ok("chartbook template save Corners --book Grid", &store).contains("4 charts"));

        let listed = json_of(&run("chartbook template list --json", &store));
        assert_eq!(listed["book_templates"][0]["chartbooks"], 1);
        assert_eq!(listed["book_templates"][0]["charts"], 4);

        ok("chartbook template apply Corners --book Other", &store);
        assert_eq!(symbols_of(&store, "Other"), ["QQQ"; 4], "the chartbook lost its symbol");
        assert_eq!(panes_of(&store, "Other")[1]["template"], swing(&store));
        assert_eq!(panes_of(&store, "Other")[2]["timeframe"], "1h", "the resolution was not taken");
        assert_eq!(panes_of(&store, "Other")[0]["timeframe"], "1D");
        let first = json_of(&run("chart indicator list --book Other --chart pos:0 --json", &store));
        assert_eq!(first["indicators"][0]["kind"], "rsi");
        let listed = json_of(&run("chartbook template list --json", &store));
        assert_eq!(listed["book_templates"][0]["chartbooks"], 2);
    }

    /// A change to a chartbook on a template reaches the template and every
    /// other chartbook on it, whether or not it is the one open.
    #[test]
    fn a_change_to_a_chartbook_on_a_template_reaches_the_others_on_it() {
        let store = bare();
        grid_book(&store, "Grid", "SPY");
        ok("chartbook template save Corners --book Grid", &store);
        ok("chartbook create Other --symbol QQQ", &store);
        ok("chartbook template apply Corners --book Other", &store);
        ok("chartbook create Loose --symbol IWM", &store);
        ok("chartbook switch Grid", &store);

        // The open book closes a chart; the closed one follows, by position.
        ok("chart close --book Grid --chart pos:3", &store);
        assert_eq!(symbols_of(&store, "Other").len(), 3);
        // A closed book is changed in turn, and the open one follows.
        ok("chart indicator add atr --book Other --chart pos:2", &store);
        let atr = json_of(&run("chart indicator list --book Grid --chart pos:2 --json", &store));
        assert_eq!(atr["indicators"][0]["kind"], "atr");
        let templates = crate::book_templates::all(&store);
        assert_eq!(templates[0].shape.panes.len(), 3);
        assert_eq!(templates[0].shape.panes[2].indicators[0].kind, IndicatorKind::Atr);
        // A resolution goes to the same position, from the open book and to it.
        ok("chart set --book Grid --chart pos:1 --resolution 15m", &store);
        assert_eq!(panes_of(&store, "Other")[1]["timeframe"], "15m");
        ok("chart set --book Other --chart pos:0 --resolution 1W", &store);
        assert_eq!(panes_of(&store, "Grid")[0]["timeframe"], "1W");
        assert_eq!(panes_of(&store, "Loose")[0]["timeframe"], "1D");
        // A symbol is the book's own.
        ok("chart set --book Grid --chart pos:0 --symbol AAPL", &store);
        assert_eq!(symbols_of(&store, "Other")[0], "QQQ");
        // And a book on none is left alone.
        assert_eq!(symbols_of(&store, "Loose"), ["IWM"]);
    }

    #[test]
    fn a_chartbook_can_be_made_on_a_template() {
        let store = bare();
        grid_book(&store, "Grid", "SPY");
        ok("chartbook template save Corners --book Grid", &store);
        let made = ok("chartbook create Oil --symbol CL --template corners", &store);
        assert!(made.contains("on chartbook template \"Corners\": 4 charts"), "{made}");
        assert_eq!(symbols_of(&store, "Oil"), ["CL"; 4]);
        assert_eq!(panes_of(&store, "Oil")[1]["template"], swing(&store));
        assert_eq!(panes_of(&store, "Oil")[2]["timeframe"], "1h");
        let listed = json_of(&run("chartbook template list --json", &store));
        assert_eq!(listed["book_templates"][0]["chartbooks"], 2);
        // And it is on it: a change there reaches the book it came from.
        ok("chart close --book Oil --chart pos:3", &store);
        assert_eq!(symbols_of(&store, "Grid").len(), 3);

        let missing = run("chartbook create Gas --template Nope", &store);
        assert_eq!(missing.code, super::super::EXIT_NOT_FOUND);
        assert!(Workspace::load(&store).find("Gas").is_err(), "a refused create made a book");
    }

    #[test]
    fn saving_only_ever_makes_a_new_template() {
        let store = bare();
        grid_book(&store, "Grid", "SPY");
        ok("chartbook create One --symbol QQQ", &store);
        ok("chartbook template save Solo --book One", &store);
        ok("chartbook create Two --symbol IWM", &store);
        ok("chartbook template apply Solo --book Two", &store);

        for line in [
            "chartbook template save solo --book Grid",
            "chartbook template save Solo --book One",
            "chartbook template save id:1 --book Grid",
            "chartbook template save None --book Grid",
        ] {
            let refused = run(line, &store);
            assert_eq!(refused.code, EXIT_USAGE, "{line}: {}", refused.err);
        }
        assert!(run("chartbook template save SOLO --book Grid", &store).err.contains("already a chartbook template"));
        assert_eq!(symbols_of(&store, "Two").len(), 1, "a refused save changed a book on the template");
        assert_eq!(crate::book_templates::all(&store)[0].shape.panes.len(), 1);

        assert!(ok("chartbook template save Corners --book Grid", &store).contains("new chartbook template"));
        assert_eq!(crate::book_templates::all(&store).len(), 2);
        assert_eq!(symbols_of(&store, "Two").len(), 1);
    }

    #[test]
    fn a_chartbook_template_is_renamed_let_go_of_and_deleted() {
        let store = bare();
        grid_book(&store, "Grid", "SPY");
        ok("chartbook template save Corners --book Grid", &store);
        ok("chartbook create Other --symbol QQQ", &store);
        ok("chartbook template apply Corners --book Other", &store);

        // A name another template has, or one a selector reads as something
        // else, is refused; a template's own name in another case is not.
        ok("chartbook create Spare --symbol IWM", &store);
        ok("chartbook template save Solo --book Spare", &store);
        for line in ["chartbook template rename Corners solo", "chartbook template rename Corners none"] {
            assert_eq!(run(line, &store).code, EXIT_USAGE, "{line}");
        }
        ok("chartbook template rename Corners CORNERS", &store);
        ok("chartbook template delete Solo", &store);
        ok("chartbook delete Spare", &store);
        ok("chartbook template rename Corners Quarters", &store);
        assert!(ok("chartbook template list", &store).contains("Quarters"));
        assert_eq!(run("chartbook template rename Corners X", &store).code, super::super::EXIT_NOT_FOUND);
        assert_eq!(run("chartbook template apply id:99 --book Grid", &store).code, super::super::EXIT_NOT_FOUND);

        // None lets go and keeps everything; a change stops travelling.
        ok("chartbook template apply none --book Other", &store);
        assert_eq!(symbols_of(&store, "Other").len(), 4);
        ok("chart close --book Other --chart pos:0", &store);
        assert_eq!(symbols_of(&store, "Grid").len(), 4);

        let gone = ok("chartbook template delete Quarters", &store);
        assert!(gone.contains("the chartbook on it keeps"), "{gone}");
        assert!(crate::book_templates::all(&store).is_empty());
        assert_eq!(symbols_of(&store, "Grid").len(), 4);
        ok("chart close --book Grid --chart pos:0", &store);
        assert_eq!(symbols_of(&store, "Other").len(), 3);
        assert!(Workspace::load(&store).books().iter().all(|b| crate::book_templates::linked(b).is_none()));
    }

    #[test]
    fn a_duplicate_is_a_copy_beside_the_original_on_the_same_template() {
        let store = bare();
        ok("watchlist create Semis", &store);
        grid_book(&store, "Grid", "SPY");
        ok("chartbook watchlist Grid Semis", &store);
        ok("chartbook create Last --symbol IWM", &store);
        ok("chartbook template save Corners --book Grid", &store);
        ok("chartbook duplicate Grid --name Copy --switch", &store);

        let workspace = Workspace::load(&store);
        assert_eq!(workspace.name_of(1), "Copy", "the copy is not beside the original");
        assert_eq!(workspace.active(), 1);
        assert_eq!(symbols_of(&store, "Copy"), symbols_of(&store, "Grid"));
        assert_eq!(panes_of(&store, "Copy")[1]["template"], swing(&store));
        assert_eq!(panes_of(&store, "Copy")[0]["indicators"][0]["kind"], "rsi");
        assert_eq!(workspace.books()[1]["watchlist"], json!(DEFAULT_WATCHLIST), "two books on one watchlist");
        assert_eq!(crate::book_templates::linked(&workspace.books()[1]), crate::book_templates::linked(&workspace.books()[0]));
        // Its charts are its own.
        let ids = |at: usize| charts::leaves(&workspace.books()[at]["layout"]);
        assert!(ids(1).iter().all(|id| !ids(0).contains(id)));
        let uids = |at: usize| -> Vec<Value> { charts::panes(&workspace.books()[at]).iter().map(|p| p["drawing_uid"].clone()).collect() };
        assert!(uids(1).iter().all(|uid| !uids(0).contains(uid)));
        // And being on the template, a change to it travels.
        ok("chart close --book Copy --chart pos:0", &store);
        assert_eq!(symbols_of(&store, "Grid").len(), 3);
        // The default name.
        ok("chartbook duplicate Last", &store);
        let workspace = Workspace::load(&store);
        assert_eq!(workspace.find("Last copy").unwrap(), workspace.find("Last").unwrap() + 1);
    }

    /// A chartbook made from a terminal starts the way one made in the window
    /// does: its chart on the group of the list beside it, showing what that
    /// group shows; with the list on none, on none.
    #[test]
    fn a_new_chartbooks_chart_goes_on_the_group_of_its_list() {
        let store = bare();
        let link = |book: &str| json_of(&run(&format!("chart list --book {book} --json"), &store))["charts"][0]["link"].clone();
        let symbol = |book: &str| json_of(&run(&format!("chart list --book {book} --json"), &store))["charts"][0]["symbol"].clone();
        ok("chartbook create Macro --symbol SPY --switch", &store);
        assert_eq!(link("Macro"), "unlinked");

        ok("watchlist link Default 2", &store);
        ok("chartbook create Trading --symbol ES", &store);
        assert_eq!(link("Trading"), "2");
        // Given no symbol, what the group shows.
        let made = ok("chartbook create Structure", &store);
        assert!(made.contains("showing ES, on Group 2"), "{made}");
        assert_eq!(symbol("Structure"), "ES");
        // Given another symbol, on none rather than moving the group.
        let made = ok("chartbook create Metals --symbol GC", &store);
        assert!(made.contains("unlinked: Group 2 shows ES"), "{made}");
        assert_eq!(link("Metals"), "unlinked");
        assert_eq!(symbol("Trading"), "ES");
    }

    #[test]
    fn the_last_chart_in_a_chartbook_cannot_be_closed() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        assert_eq!(run("chart close --book Macro", &store).code, super::super::EXIT_REFUSED);
    }

    #[test]
    fn a_charts_symbol_and_resolution_can_be_set_together() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let set = run("chart set --book Macro --symbol NVDA --resolution 1h --style ohlc", &store);
        assert_eq!(set.code, 0, "{}", set.err);

        let listed = run("chart list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["charts"][0]["symbol"], "NVDA");
        assert_eq!(parsed["charts"][0]["resolution"], "1h");
    }

    #[test]
    fn a_chart_can_be_drawn_as_a_line_and_new_charts_can_start_as_one() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let set = run("chart set --book Macro --style line", &store);
        assert_eq!(set.code, 0, "{}", set.err);
        let listed = run("chart list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["charts"][0]["style"], "line");
        assert_eq!(parsed["charts"][0]["bar_style"], "line");

        assert_eq!(run("config set bar_style line", &store).code, 0);
        assert_eq!(crate::chart_defaults::ChartDefaults::load(&store).bar_style, BarStyle::Line);
    }

    /// Heikin Ashi is a style like the others to a command: set on a
    /// chart, kept through its bars being hidden, a default for new
    /// charts, and hollow as candles are.
    #[test]
    fn a_chart_can_be_drawn_as_heikin_ashi_candles() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let chart = |store: &Store| -> serde_json::Value {
            let listed = run("chart list --book Macro --json", store);
            serde_json::from_str::<serde_json::Value>(&listed.out).unwrap()["charts"][0].clone()
        };
        let set = run("chart set --book Macro --style heikin-ashi --hollow-up on", &store);
        assert_eq!(set.code, 0, "{}", set.err);
        assert!(set.out.contains("style heikin-ashi"), "{}", set.out);
        assert_eq!(chart(&store)["style"], "heikin-ashi");
        assert_eq!(chart(&store)["hollow_up"], true);

        assert_eq!(run("chart set --book Macro --bars off", &store).code, 0);
        assert_eq!((chart(&store)["style"].clone(), chart(&store)["bar_style"].clone()), (json!("none"), json!("heikin-ashi")));
        assert_eq!(run("chart set --book Macro --bars on", &store).code, 0);
        assert_eq!(chart(&store)["style"], "heikin-ashi");

        assert_eq!(run("chart set --book Macro --style heikinashi", &store).code, EXIT_USAGE);
        assert_eq!(run("config set bar_style heikin-ashi", &store).code, 0);
        assert_eq!(crate::chart_defaults::ChartDefaults::load(&store).bar_style, BarStyle::HeikinAshi);
    }

    /// Hiding the bars is a look at what is under them, so it must not cost
    /// the style they come back in.
    #[test]
    fn hidden_bars_come_back_in_the_style_they_had() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let chart = |store: &Store| -> serde_json::Value {
            let listed = run("chart list --book Macro --json", store);
            serde_json::from_str::<serde_json::Value>(&listed.out).unwrap()["charts"][0].clone()
        };
        assert_eq!(run("chart set --book Macro --style ohlc", &store).code, 0);

        assert_eq!(run("chart set --book Macro --style none", &store).code, 0);
        assert_eq!(chart(&store)["style"], "none");
        assert_eq!(chart(&store)["bar_style"], "ohlc");
        assert_eq!(chart(&store)["bars"], false);

        let shown = run("chart set --book Macro --bars on", &store);
        assert_eq!(shown.code, 0, "{}", shown.err);
        assert_eq!(chart(&store)["style"], "ohlc");
        assert_eq!(chart(&store)["bars"], true);

        assert_eq!(run("chart set --book Macro --bars off", &store).code, 0);
        assert_eq!(chart(&store)["style"], "none");
        assert_eq!(run("chart set --book Macro --style candles", &store).code, 0);
        assert_eq!(chart(&store)["style"], "candles", "choosing a style shows the bars");

        // Two flags that agree are one change, and said once.
        let both = run("chart set --book Macro --style none --bars off", &store);
        assert_eq!(both.code, 0, "{}", both.err);
        assert_eq!(both.out.matches("bars hidden").count(), 1, "{}", both.out);
    }

    #[test]
    fn a_style_and_the_bars_saying_opposite_things_are_refused() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        for both in ["--style candles --bars off", "--style none --bars on"] {
            let out = run(&format!("chart set --book Macro {both}"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{both}");
        }
    }

    /// A command that half-worked is worse than one that refused: the caller
    /// has no way to tell which half.
    #[test]
    fn one_bad_value_leaves_the_chart_exactly_as_it_was() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let out = run("chart set --book Macro --symbol NVDA --resolution nonsense", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);

        let listed = run("chart list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["charts"][0]["symbol"], "SPY", "the symbol must not have moved");
    }

    /// Whether the price axis fits itself is stored with the chart, like the
    /// gridlines, and a command can hold it still or let it go.
    #[test]
    fn a_charts_price_scale_can_be_held_and_released_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let charts = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(charts(&store)["charts"][0]["auto_scale"], true, "fits itself to begin with");

        let held = run("chart set --book Macro --auto-scale off", &store);
        assert_eq!(held.code, 0, "{}", held.err);
        assert!(held.out.contains("auto-scale off"), "{}", held.out);
        assert_eq!(charts(&store)["charts"][0]["auto_scale"], false);

        run("chart set --book Macro --auto-scale on", &store);
        assert_eq!(charts(&store)["charts"][0]["auto_scale"], true);
    }

    /// The prices a held scale was left at go with letting go of it, so a
    /// later hold starts from a fit rather than from a window long gone.
    #[test]
    fn letting_go_of_a_price_scale_from_a_command_forgets_its_prices() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let stored = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&crate::windows::first_workspace(store).unwrap()).unwrap()
        };
        let mut workspace = stored(&store);
        workspace["books"][0]["panes"][0]["auto_scale"] = serde_json::json!(false);
        workspace["books"][0]["panes"][0]["price_window"] = serde_json::json!([410.0, 450.0]);
        crate::windows::set_first_workspace(&store, &workspace.to_string());

        run("chart set --book Macro --log-scale on", &store);
        assert_eq!(stored(&store)["books"][0]["panes"][0]["price_window"][1], 450.0, "kept while held");

        run("chart set --book Macro --auto-scale on", &store);
        assert!(stored(&store)["books"][0]["panes"][0].get("price_window").is_none());
    }

    /// A log axis is stored with the chart and reported back, and a chart
    /// stored before there was one is linear.
    #[test]
    fn a_charts_price_axis_can_be_made_logarithmic_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let charts = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(charts(&store)["charts"][0]["log_scale"], false, "linear to begin with");

        let log = run("chart set --book Macro --log-scale on", &store);
        assert_eq!(log.code, 0, "{}", log.err);
        assert!(log.out.contains("log scale on"), "{}", log.out);
        assert_eq!(charts(&store)["charts"][0]["log_scale"], true);
        assert_eq!(charts(&store)["charts"][0]["auto_scale"], true, "and still fits itself");

        run("chart set --book Macro --log-scale off", &store);
        assert_eq!(charts(&store)["charts"][0]["log_scale"], false);
    }

    /// Hiding every indicator is stored with the chart and reported back,
    /// leaves the indicators themselves alone, and a chart stored before it
    /// could be shows them.
    #[test]
    fn a_charts_indicators_can_all_be_hidden_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        run("chart indicator add --book Macro rsi", &store);
        let charts = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(charts(&store)["charts"][0]["indicators_shown"], true, "shown to begin with");

        let off = run("chart set --book Macro --indicators off", &store);
        assert_eq!(off.code, 0, "{}", off.err);
        assert!(off.out.contains("indicators hidden"), "{}", off.out);
        assert_eq!(charts(&store)["charts"][0]["indicators_shown"], false);
        assert_eq!(charts(&store)["charts"][0]["indicators"], serde_json::json!(["rsi"]), "kept");

        run("chart set --book Macro --indicators on", &store);
        assert_eq!(charts(&store)["charts"][0]["indicators_shown"], true);
    }

    /// Markets are compared, listed, coloured, pinned, drawn as lines and
    /// taken off from the command line, and each change is written down
    /// with the chart and said back about the chart it reached.
    #[test]
    fn markets_are_compared_from_the_command_line() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let compare = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart compare list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(compare(&store)["compare"], serde_json::json!([]), "nothing compared to begin with");

        let added = run("chart compare add --book Macro GC nq BTC-USD", &store);
        assert_eq!(added.code, 0, "{}", added.err);
        assert!(added.out.contains("compared GC, NQ, BTC on pos:0 SPY 1D"), "{}", added.out);
        let listed = compare(&store);
        let symbols: Vec<&str> = listed["compare"].as_array().unwrap().iter().map(|c| c["symbol"].as_str().unwrap()).collect();
        assert_eq!(symbols, ["GC", "NQ", "BTC"], "BTC-USD is the coin the listings call BTC");
        assert_eq!(listed["from"], serde_json::Value::Null);
        assert_eq!(listed["lines_only"], false);

        let again = run("chart compare add --book Macro GC", &store);
        assert_eq!(again.code, 0, "{}", again.err);
        assert!(again.out.contains("GC was compared already"), "{}", again.out);
        assert_eq!(compare(&store)["compare"].as_array().unwrap().len(), 3, "not twice");

        let set = run("chart compare set --book Macro --from 2026-01-02 --lines-only on", &store);
        assert_eq!(set.code, 0, "{}", set.err);
        assert!(set.out.contains("from 2026-01-02, lines only"), "{}", set.out);
        let listed = compare(&store);
        assert!(listed["from"].as_i64().is_some());
        assert_eq!(listed["lines_only"], true);

        let coloured = run("chart compare set --book Macro GC --color Rose", &store);
        assert_eq!(coloured.code, 0, "{}", coloured.err);
        assert_eq!(compare(&store)["compare"][0]["color"], "Rose");

        run("chart compare set --book Macro --from left", &store);
        assert_eq!(compare(&store)["from"], serde_json::Value::Null, "back to the left edge");

        let removed = run("chart compare remove --book Macro NQ", &store);
        assert_eq!(removed.code, 0, "{}", removed.err);
        let charts: serde_json::Value =
            serde_json::from_str(&run("chart list --book Macro --json", &store).out).unwrap();
        assert_eq!(charts["charts"][0]["compare"], serde_json::json!(["GC", "BTC"]));

        let cleared = run("chart compare clear --book Macro", &store);
        assert_eq!(cleared.code, 0, "{}", cleared.err);
        let listed = compare(&store);
        assert_eq!(listed["compare"], serde_json::json!([]));
        assert_eq!(listed["lines_only"], false, "lines only goes with the last market");
    }

    /// What cannot be compared is refused before anything is written: a
    /// market nobody lists, the chart's own symbol, settings with nothing
    /// to set them on, and a market that is not there to take off.
    #[test]
    fn a_comparison_that_cannot_be_made_changes_nothing() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let refused = |line: &str, code: u8, words: &str| {
            let outcome = run(line, &store);
            assert_eq!(outcome.code, code, "{line}: {}", outcome.err);
            assert!(outcome.err.contains(words), "{line}: {}", outcome.err);
        };
        refused("chart compare add --book Macro GC ZZZZQ", 3, "no instrument called ZZZZQ");
        refused("chart compare add --book Macro SPY", 5, "compare it with another market");
        refused("chart compare set --book Macro --lines-only on", 5, "compares nothing");
        refused("chart compare add --book Macro", 2, "say which markets");
        run("chart compare add --book Macro GC", &store);
        refused("chart compare remove --book Macro NQ", 3, "does not compare NQ");
        refused("chart compare set --book Macro NQ --color Rose", 3, "does not compare NQ");
        refused("chart compare set --book Macro --from yesterday", 2, "--from takes a moment");
        let listed: serde_json::Value =
            serde_json::from_str(&run("chart compare list --book Macro --json", &store).out).unwrap();
        let symbols: Vec<&str> = listed["compare"].as_array().unwrap().iter().map(|c| c["symbol"].as_str().unwrap()).collect();
        assert_eq!(symbols, ["GC"], "the refused GC ZZZZQ added neither");
    }

    /// The legend is on for a new chart unless the default says otherwise,
    /// `config set` is that default, and `chart set --legend` is one chart's
    /// own answer, which wins over it. Each indicator's own switch is left
    /// alone either way.
    #[test]
    fn a_charts_legend_follows_the_default_until_a_command_sets_its_own() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        run("chart indicator add --book Macro rsi", &store);
        let charts = |store: &Store, book: &str| -> serde_json::Value {
            serde_json::from_str(&run(&format!("chart list --book {book} --json"), store).out).unwrap()
        };
        assert_eq!(charts(&store, "Macro")["charts"][0]["legend"], true, "on to begin with");

        let off = run("chart set --book Macro --legend off", &store);
        assert_eq!(off.code, 0, "{}", off.err);
        assert!(off.out.contains("legend hidden"), "{}", off.out);
        assert_eq!(charts(&store, "Macro")["charts"][0]["legend"], false);
        let listed: serde_json::Value =
            serde_json::from_str(&run("chart indicator list --book Macro --json", &store).out).unwrap();
        assert_eq!(listed["indicators"][0]["in_legend"], true, "the indicator's own switch kept");

        let set = run("config set chart_shows_legend off", &store);
        assert_eq!(set.code, 0, "{}", set.err);
        assert!(!crate::chart_defaults::ChartDefaults::load(&store).shows_legend);
        run("chartbook create Energy --symbol CL", &store);
        assert_eq!(charts(&store, "Energy")["charts"][0]["legend"], false, "a new chart opens on the default");
        let on = run("chart set --book Energy --legend on", &store);
        assert_eq!(on.code, 0, "{}", on.err);
        assert_eq!(charts(&store, "Energy")["charts"][0]["legend"], true, "its own answer wins");
        assert!(!crate::chart_defaults::ChartDefaults::load(&store).shows_legend, "the default left alone");

        let bad = run("chart set --book Macro --legend maybe", &store);
        assert_ne!(bad.code, 0);
    }

    /// Hiding a chart's drawings is stored with it and reported back, keeps
    /// every drawing, and a chart stored before it could be shows them.
    #[test]
    fn a_charts_drawings_can_all_be_hidden_from_a_command() {
        let store = Store::memory().unwrap();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let charts = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(charts(&store)["charts"][0]["drawings_shown"], true, "shown to begin with");

        let off = run("chart set --book Macro --drawings off", &store);
        assert_eq!(off.code, 0, "{}", off.err);
        assert!(off.out.contains("drawings hidden"), "{}", off.out);
        assert_eq!(charts(&store)["charts"][0]["drawings_shown"], false);

        run("chart set --book Macro --drawings on", &store);
        assert_eq!(charts(&store)["charts"][0]["drawings_shown"], true);
    }

    /// A chart stored before the price scale was remembered says nothing
    /// about it, and is reported as fitting itself rather than as `null`.
    #[test]
    fn a_chart_stored_before_the_price_scale_was_remembered_is_reported_as_fitting_itself() {
        let store = bare();
        store.set_setting(
            "workspace",
            r#"{"books":[{"name":"Old","layout":{"leaf":1},"focused":1,
                "panes":[{"id":1,"symbol":"SPY","timeframe":"1D","indicators":[],
                          "bar_style":"candles","session":"extended","show_grid":true,"linked":0}]}],
               "active":0}"#,
        );
        let listed = run("chart list --book Old --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["charts"][0]["auto_scale"], true);
    }

    /// The window writes down which chart fills it. Closing that chart from
    /// a terminal takes the note with it; closing any other leaves it alone.
    #[test]
    fn closing_the_chart_that_filled_the_window_forgets_the_fill() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        run("chart split horizontal --book Macro", &store);
        run("chart split horizontal --book Macro", &store);
        let stored = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&crate::windows::first_workspace(store).unwrap()).unwrap()
        };
        let mut workspace = stored(&store);
        workspace["books"][0]["maximized"] = serde_json::json!(2);
        crate::windows::set_first_workspace(&store, &workspace.to_string());

        run("chart close --book Macro --chart 3", &store);
        assert_eq!(stored(&store)["books"][0]["maximized"], 2, "another chart went, not this one");

        run("chart close --book Macro --chart 2", &store);
        assert!(stored(&store)["books"][0]["maximized"].is_null());
    }

    /// The widget on somebody's bar is running the old spelling right now,
    /// and it updates on a timer. Growing subcommands under `watchlist` must
    /// not answer it with a usage error.
    #[test]
    fn the_bar_widgets_own_command_still_means_what_it_did() {
        let store = bare();
        // Without `--refresh`, which would go to the network: this is about
        // the shape of the answer, not about fetching one.
        let out = run("watchlist", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        assert!(parsed["sections"].is_array(), "the bare form must answer with the feed");
    }

    /// The whole point of the implicit default is "the chart in front of me".
    /// With nothing in front of anybody, answering from what was stored when
    /// the window last closed would be indistinguishable from answering
    /// correctly — and an agent would act on it.
    #[test]
    fn asking_for_the_focused_chart_with_nothing_open_says_so() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add rsi", &store);
        assert_eq!(out.code, super::super::EXIT_NO_WINDOW);
        assert!(out.err.contains("name one, or start Omacharts"), "{}", out.err);
    }

    /// --line-style names a line's pattern on a study as on a drawing, an
    /// anchored VWAP's line too, and --style, its older name on both, still
    /// works.
    #[test]
    fn line_style_is_one_name_on_studies_and_drawings_and_style_still_works() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        for words in [
            "chart indicator add sma --book Macro --line-style dotted",
            "chart indicator add ema --book Macro --style dashed",
            "chart drawing add avwap --book Macro --from 2026-10-14,0 --line-style dotted",
            "chart drawing add avwap --book Macro --from 2026-10-15,0 --style dashed",
        ] {
            let out = run(words, &store);
            assert_eq!(out.code, 0, "{words}: {}", out.err);
        }
        let studies = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(studies["indicators"][0]["stroke"]["style"], "dotted");
        assert_eq!(studies["indicators"][1]["stroke"]["style"], "dashed");
        let drawings = json_of(&run("chart drawing list --book Macro --json", &store));
        assert_eq!(drawings["drawings"][0]["style"]["vwap"]["style"], "dotted");
        assert_eq!(drawings["drawings"][1]["style"]["vwap"]["style"], "dashed");

        let set = run("chart indicator set sma --book Macro --line-style solid", &store);
        assert_eq!(set.code, 0, "{}", set.err);
        let studies = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(studies["indicators"][0]["stroke"]["style"], "solid");
        let fib = run("chart drawing add fib --book Macro --from 2026-10-01,100 --to 2026-10-14,200 --line-style dashed", &store);
        assert_ne!(fib.code, 0, "a retracement's levels have --level-style");
        assert!(fib.err.contains("--level-style"), "{}", fib.err);
    }

    #[test]
    fn an_indicator_carries_the_parameters_it_was_given() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run(
            "chart indicator add sma --book Macro --period 200 --color Amber --style dashed --width 2",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let sma = &parsed["indicators"][0];
        assert_eq!(sma["params"]["period"], 200);
        assert_eq!(sma["color"]["name"], "Amber", "a swatch, so it follows the theme");
        assert_eq!(sma["stroke"]["style"], "dashed");
        assert_eq!(sma["stroke"]["width"], 2.0);
    }

    /// A hex is the colour somebody picked and is never re-resolved; a name is
    /// the theme's and is. Both have to arrive as what they are.
    #[test]
    fn a_colour_is_either_the_themes_or_the_users_and_the_two_stay_apart() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add ema --book Macro --color #ff8800", &store);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["indicators"][0]["color"]["hex"], "#ff8800");

        let bad = run("chart indicator add rsi --book Macro --color Chartreuse", &store);
        assert_eq!(bad.code, super::super::EXIT_USAGE);
        assert!(bad.err.contains("Blue"), "the error has to name the palette: {}", bad.err);
        assert!(bad.err.contains("Neutral"), "the error has to name the neutral too: {}", bad.err);
    }

    /// The neutral is a palette name like the rest: stored as the name, so
    /// it is worked out again from whichever theme is showing.
    #[test]
    fn the_neutral_is_set_by_name_and_stored_as_one() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let added = run("chart indicator add ema --book Macro --color neutral", &store);
        assert_eq!(added.code, 0, "{}", added.err);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["indicators"][0]["color"]["kind"], "swatch");
        assert_eq!(parsed["indicators"][0]["color"]["name"], "Neutral");
    }

    #[test]
    fn the_volume_profile_takes_auto_rows_and_its_own_two_colours() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run(
            "chart indicator add volume_profile --book Macro --rows auto --anchor week \
             --color Violet --poc-color Amber",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let vp = &parsed["indicators"][0];
        assert!(vp["params"]["rows"].is_null(), "auto is stored as no number at all");
        assert_eq!(vp["params"]["reset"], "week");
        assert_eq!(vp["params"]["poc_color"]["name"], "Amber");
    }

    #[test]
    fn volume_takes_an_opacity_within_its_range_and_nothing_else_does() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);
        let opacity = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["opacity"].as_f64()
        };
        assert_eq!(opacity(&store), Some(0.85), "a new volume pane is drawn at 85%");

        let out = run("chart indicator set volume --book Macro --opacity 1", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(opacity(&store), Some(1.0));

        for refused in ["chart indicator set volume --book Macro --opacity -0.1", "chart indicator set volume --book Macro --opacity 1.5"] {
            let out = run(refused, &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{refused}");
        }
        assert_eq!(opacity(&store), Some(1.0), "a refused opacity leaves the one there");
        let out = run("chart indicator set rsi --book Macro --opacity 0.5", &store);
        assert_ne!(out.code, 0, "an RSI has no bars to make solid");
    }


    #[test]
    fn a_market_profile_takes_its_period_rows_and_style_and_shares_the_volume_profiles_flags() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run(
            "chart indicator add market_profile --book Macro --tpo-minutes 15 --row-ticks 4 --tpo-style blocks \
             --align right --profile-width 0.3 --value-area 0.6 --poc off --highlight-value-area off \
             --value-area-color Teal --poc-color Amber --anchor week",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let params = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"].clone()
        };
        let stored = params(&store);
        assert_eq!(stored["minutes"], 15);
        assert_eq!(stored["row_ticks"], 4);
        assert_eq!(stored["style"], "blocks");
        assert_eq!(stored["align"], "right");
        assert_eq!(stored["width"], 0.3);
        assert_eq!(stored["value_area"], 0.6);
        assert_eq!(stored["poc"], false);
        assert_eq!(stored["highlight"], false);
        assert_eq!(stored["reset"], "week");
        assert!(stored["value_area_color"].is_object() || stored["value_area_color"].is_string());

        let out = run("chart indicator set market_profile --book Macro --row-ticks auto --tpo-style letters", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(params(&store)["row_ticks"].is_null());
        assert_eq!(params(&store)["style"], "letters");

        for refused in [
            "chart indicator set market_profile --book Macro --tpo-minutes 0",
            "chart indicator set market_profile --book Macro --tpo-minutes 2000",
            "chart indicator set market_profile --book Macro --row-ticks 0",
            "chart indicator set market_profile --book Macro --tpo-style dots",
            "chart indicator set market_profile --book Macro --rows 40",
            "chart indicator set market_profile --book Macro --profile-method delta",
        ] {
            let out = run(refused, &store);
            assert_ne!(out.code, 0, "{refused}");
        }
        run("chart indicator add volume_profile --book Macro", &store);
        let out = run("chart indicator set volume_profile --book Macro --tpo-minutes 30", &store);
        assert_ne!(out.code, 0, "a volume profile has no TPO period");
    }

    /// The open and close marks are on until turned off, their colours the
    /// theme's until chosen, and `none` hands a colour back to it; their
    /// transparency is solid until set, and `default` hands it back.
    #[test]
    fn a_market_profile_marks_its_open_and_close_in_colours_of_their_own() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add market_profile --book Macro", &store);
        let params = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"].clone()
        };
        let stored = params(&store);
        assert_eq!(stored["open_close"], true, "on for a new market profile");
        assert!(stored["open_color"].is_null() && stored["close_color"].is_null(), "{stored}");

        let out = run(
            "chart indicator set market_profile --book Macro --open-close on --open-color Teal --close-color #aa5e57 --open-transparency 0.25 --close-transparency 0.5",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let stored = params(&store);
        assert_eq!(stored["open_close"], true);
        assert_eq!(stored["open_alpha"], 0.75, "{stored}");
        assert_eq!(stored["close_alpha"], 0.5, "{stored}");
        let out = run("chart indicator set market_profile --book Macro --open-transparency default", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(params(&store)["open_alpha"].is_null());
        assert_eq!(stored["open_color"]["name"], "Teal", "{stored}");
        assert_eq!(stored["close_color"]["hex"], "#aa5e57", "{stored}");

        let out = run("chart indicator set market_profile --book Macro --open-color none --open-close off", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let stored = params(&store);
        assert_eq!(stored["open_close"], false);
        assert!(stored["open_color"].is_null(), "{stored}");
        assert_eq!(stored["close_color"]["hex"], "#aa5e57", "kept while off");

        // The newest profile expanded, its TPOs over time: off until set.
        assert!(stored["expand_last"].is_null(), "{stored}");
        let out = run(
            "chart indicator set market_profile --book Macro --expand-last on",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(params(&store)["expand_last"], true);
        let out = run(
            "chart indicator set market_profile --book Macro --expand-last off",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(
            params(&store)["expand_last"].is_null(),
            "off is the default, not written"
        );
        run("chart indicator add volume_profile --book Macro", &store);
        let out = run(
            "chart indicator set volume_profile --book Macro --expand-last on",
            &store,
        );
        assert_ne!(out.code, 0, "a volume profile has no TPOs to expand");

        for refused in [
            "chart indicator set market_profile --book Macro --open-close maybe",
            "chart indicator set market_profile --book Macro --open-color nonsense",
        ] {
            assert_ne!(run(refused, &store).code, 0, "{refused}");
        }
        run("chart indicator add volume_profile --book Macro", &store);
        for refused in [
            "chart indicator set volume_profile --book Macro --open-close on",
            "chart indicator set volume_profile --book Macro --close-color Rose",
            "chart indicator set volume_profile --book Macro --open-transparency 0.5",
        ] {
            assert_ne!(run(refused, &store).code, 0, "a volume profile has no TPO periods: {refused}");
        }
    }

    #[test]
    fn a_volume_profile_takes_a_width_within_its_range_and_nothing_else_does() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume_profile --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);
        let width = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["width"].as_f64()
        };
        assert_eq!(width(&store), Some(omacharts_engine::indicators::profile::DEFAULT_WIDTH));

        let out = run("chart indicator set volume_profile --book Macro --align right --profile-width 0.6", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(width(&store), Some(0.6));

        for refused in [
            "chart indicator set volume_profile --book Macro --profile-width 0.05",
            "chart indicator set volume_profile --book Macro --profile-width 1.5",
        ] {
            let out = run(refused, &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{refused}");
        }
        assert_eq!(width(&store), Some(0.6), "a refused width leaves the one there");
        let out = run("chart indicator set rsi --book Macro --profile-width 0.5", &store);
        assert_ne!(out.code, 0, "an RSI has no profile to widen");
    }

    #[test]
    fn a_volume_profile_measures_the_total_until_told_to_measure_the_delta() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume_profile --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);
        let method = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["method"].as_str().map(str::to_string)
        };
        assert_eq!(method(&store).as_deref(), Some("total"));

        let out = run("chart indicator set volume_profile --book Macro --profile-method delta", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(method(&store).as_deref(), Some("delta"));

        let out = run("chart indicator set volume_profile --book Macro --profile-method net", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert_eq!(method(&store).as_deref(), Some("delta"), "a refused method leaves the one there");
        let out = run("chart indicator set rsi --book Macro --profile-method delta", &store);
        assert_ne!(out.code, 0, "an RSI has no rows to measure");
    }

    /// A volume profile draws its point of control until a command turns it
    /// off, on either method, and something else has none to turn off.
    #[test]
    fn a_volume_profile_s_point_of_control_can_be_turned_off_and_on() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume_profile --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);
        let poc = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["poc"].as_bool()
        };
        assert_eq!(poc(&store), Some(true), "drawn to begin with");
        for (word, method) in [("off", "total"), ("on", "delta"), ("off", "delta")] {
            let out = run(&format!("chart indicator set volume_profile --book Macro --profile-method {method} --poc {word}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(poc(&store), Some(word == "on"), "{word} on {method}");
        }
        let out = run("chart indicator set volume_profile --book Macro --poc on", &store);
        assert_eq!(out.code, 0, "alone, too: {}", out.err);
        assert_eq!(poc(&store), Some(true));
        run("chart indicator set volume_profile --book Macro --poc off", &store);
        let out = run("chart indicator set volume_profile --book Macro --poc maybe", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert_eq!(poc(&store), Some(false), "a refusal leaves it as it was");
        let out = run("chart indicator set rsi --book Macro --poc off", &store);
        assert_ne!(out.code, 0, "an RSI has no point of control");
    }

    /// A volume profile draws every period until a command shows it in the
    /// last only, and something else has no periods to leave out.
    #[test]
    fn a_volume_profile_can_be_shown_in_its_last_period_only() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume_profile --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);
        let last_only = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["last_only"].as_bool()
        };
        assert_eq!(last_only(&store), Some(false), "every period to begin with");
        for word in ["on", "off", "on"] {
            let out = run(&format!("chart indicator set volume_profile --book Macro --last-only {word}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(last_only(&store), Some(word == "on"), "{word}");
        }
        let out = run("chart indicator set volume_profile --book Macro --last-only maybe", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert_eq!(last_only(&store), Some(true), "a refusal leaves it as it was");
        let out = run("chart indicator set rsi --book Macro --last-only on", &store);
        assert_ne!(out.code, 0, "an RSI has no periods");
    }

    /// A volume profile's delta follows the chart's bars until a command
    /// picks a preset, and `default` or `chart` puts it back; a word that
    /// is no colouring is refused and leaves it as it was.
    /// Every study painted in a colouring takes `--colouring custom`, each
    /// colour starting at the one it was drawn in; a colour given over a
    /// preset makes it Custom, the other colour kept as drawn; and a preset
    /// lets the colours go. The JSON says `custom` and gives the colours.
    #[test]
    fn every_study_with_a_colouring_takes_custom_from_a_command() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let studies = [
            ("volume", "", ["up_color", "down_color"], "--up-color"),
            ("cvd", "", ["up_color", "down_color"], "--up-color"),
            ("volume_profile", " --profile-method delta", ["buy_color", "sell_color"], "--buy-color"),
            ("volume_delta", "", ["buy", "sell"], "--buy-color"),
            ("footprint", "", ["buy", "sell"], "--buy-color"),
            ("large_orders", "", ["buy", "sell"], "--buy-color"),
        ];
        for (key, extra, roles, flag) in studies {
            let out = run(&format!("chart indicator add {key} --book Macro{extra}"), &store);
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            // What a study keeps its colouring and colours in.
            let held = |store: &Store| {
                let out = run("chart indicator list --book Macro --json", store);
                let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
                let study = parsed["indicators"].as_array().and_then(|all| all.iter().find(|i| i["kind"] == key).cloned()).unwrap();
                let params = study["params"].clone();
                match params.get("inks") {
                    Some(inks) if !inks.is_null() => inks.clone(),
                    _ if roles[0] == "buy" => serde_json::Value::Null,
                    _ => params,
                }
            };
            let set = |words: &str| {
                let out = run(&format!("chart indicator set {key} --book Macro {words}"), &store);
                assert_eq!(out.code, 0, "{key} {words}: {}", out.err);
                held(&store)
            };
            let hex = |held: &serde_json::Value, role: &str| held[role]["hex"].as_str().map(str::to_string);

            let quiet = set("--colouring theme-quiet");
            assert_eq!(quiet["colouring"], "theme-quiet", "{key}");
            assert!(quiet[roles[0]].is_null() && quiet[roles[1]].is_null(), "{key}: a preset has no colours: {quiet}");

            let custom = set("--colouring custom");
            assert_eq!(custom["colouring"], "custom", "{key}: {custom}");
            let seeded = (hex(&custom, roles[0]), hex(&custom, roles[1]));
            assert!(seeded.0.is_some() && seeded.1.is_some(), "{key}: started at what was drawn: {custom}");

            let preset = set("--colouring theme-quiet");
            assert_eq!(preset["colouring"], "theme-quiet", "{key}");
            assert!(preset[roles[0]].is_null() && preset[roles[1]].is_null(), "{key}: the preset again lets them go");

            let refined = set(&format!("{flag} #112233"));
            assert_eq!(refined["colouring"], "custom", "{key}: a colour over a preset is Custom: {refined}");
            assert_eq!(hex(&refined, roles[0]).as_deref(), Some("#112233"), "{key}");
            assert_eq!(hex(&refined, roles[1]), seeded.1, "{key}: the other colour as the preset drew it");
        }
    }

    #[test]
    fn a_volume_profile_takes_a_colouring_of_its_own_and_gives_it_back() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume_profile --book Macro", &store);
        let colouring = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["colouring"].as_str().map(str::to_string)
        };
        assert_eq!(colouring(&store), None, "the chart's bars' to begin with");

        let out = run("chart indicator set volume_profile --book Macro --colouring theme-quiet", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(colouring(&store).as_deref(), Some("theme-quiet"));

        let out = run("chart indicator set volume_profile --book Macro --colouring loud", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert_eq!(colouring(&store).as_deref(), Some("theme-quiet"), "a refusal leaves it as it was");

        // Default, or chart: the one value set every study takes.
        for back in ["default", "chart"] {
            run("chart indicator set volume_profile --book Macro --colouring theme-quiet", &store);
            let out = run(&format!("chart indicator set volume_profile --book Macro --colouring {back}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(colouring(&store), None, "{back}");
        }

    }

    /// Volume's Colouring is the delta profile's: `default`, and `chart` as
    /// it was spelled before, keep it painted as the chart paints its
    /// candles, and the four colourings are its own, Monochrome among them;
    /// a word that is no colouring is refused.
    /// What `surface --json` and `chart indicator kinds` say a flag sets
    /// is what the command takes: every setting flag is some kind's, and a
    /// flag given to a kind it is not for is refused naming the kinds it is.
    #[test]
    fn every_indicator_flag_says_which_kinds_it_sets() {
        for (flag, kinds) in indicator_flag_kinds() {
            assert!(!kinds.is_empty(), "--{flag} sets no indicator: give `sample` a value it takes");
        }
        let kinds_of = |flag: &str| {
            indicator_flag_kinds().iter().find(|(long, _)| *long == flag).map(|(_, kinds)| kinds.clone()).unwrap_or_default()
        };
        assert!(kinds_of("period").contains(&IndicatorKind::Sma) && !kinds_of("period").contains(&IndicatorKind::Volume));
        assert_eq!(kinds_of("rth-threshold"), vec![IndicatorKind::LargeOrders]);

        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add volume --book Macro --period 5", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert!(out.err.contains("--period is for sma, ema"), "{}", out.err);

        let out = run("chart indicator kinds --json", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        let kinds = listed["kinds"].as_array().unwrap();
        assert_eq!(kinds.len(), IndicatorKind::ALL.len());
        let footprint = kinds.iter().find(|kind| kind["kind"] == "footprint").unwrap();
        assert_eq!(footprint["needs"], "volume at price");
        assert!(footprint["flags"].as_array().unwrap().iter().any(|flag| flag == "numbers"), "{footprint}");
        assert_eq!(footprint["defaults"]["numbers"], true, "{footprint}");

        let surface: serde_json::Value = serde_json::from_str(&super::super::parser::surface_json()).unwrap();
        assert_eq!(surface["indicators"], listed["kinds"]);
        let verb = surface["commands"].as_array().unwrap().iter().find(|verb| verb["command"] == "chart indicator").unwrap();
        let period = verb["flags"].as_array().unwrap().iter().find(|flag| flag["name"] == "period").unwrap();
        assert!(period["appliesTo"].as_array().unwrap().iter().any(|kind| kind == "stochastic"), "{period}");
    }

    #[test]
    fn volume_takes_the_delta_profiles_colourings() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add volume --book Macro", &store);
        let colouring = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"]["colouring"].as_str().map(str::to_string)
        };
        assert_eq!(colouring(&store), None, "the chart's own to begin with");

        let out = run("chart indicator set volume --book Macro --colouring theme-soft", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(colouring(&store).as_deref(), Some("theme-soft"));

        let out = run("chart indicator set volume --book Macro --colouring loud", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert_eq!(colouring(&store).as_deref(), Some("theme-soft"), "a refusal leaves it as it was");

        for back in ["default", "chart"] {
            run("chart indicator set volume --book Macro --colouring theme-quiet", &store);
            let out = run(&format!("chart indicator set volume --book Macro --colouring {back}"), &store);
            assert_eq!(out.code, 0, "{back}: {}", out.err);
            assert_eq!(colouring(&store), None, "{back}");
        }
    }

    /// Monochrome is offered wherever a colouring is: every indicator with a
    /// colouring and a volume profile drawing take it, by either spelling,
    /// write it down by its scheme id, and give it back to `default`.
    #[test]
    fn every_colouring_flag_takes_monochrome() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let read = |store: &Store, at: usize| -> serde_json::Value {
            let out = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
            let params = &parsed["indicators"][at]["params"];
            match params.get("inks") {
                Some(inks) => inks["colouring"].clone(),
                None => params["colouring"].clone(),
            }
        };
        let kinds = ["volume", "volume_profile", "cvd", "volume_delta", "footprint", "large_orders"];
        for (at, kind) in kinds.iter().enumerate() {
            assert_eq!(run(&format!("chart indicator add {kind} --book Macro"), &store).code, 0, "{kind}");
            for word in ["monochrome", "theme-mono"] {
                let out = run(&format!("chart indicator set {kind} --book Macro --colouring {word}"), &store);
                assert_eq!(out.code, 0, "{kind} {word}: {}", out.err);
                assert_eq!(read(&store, at), "theme-mono", "{kind} {word}");
            }
            let out = run(&format!("chart indicator set {kind} --book Macro --colouring default"), &store);
            assert_eq!(out.code, 0, "{kind}: {}", out.err);
            assert!(read(&store, at).is_null(), "{kind}");
        }
    }

    /// Every setting of the order flow indicators is a flag, read back as it
    /// was given, and refused on any indicator that has no such setting.
    #[test]
    fn the_order_flow_indicators_are_set_up_from_commands() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let listed = |store: &Store, key: &str| {
            let out = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
            parsed["indicators"]
                .as_array()
                .and_then(|all| all.iter().find(|i| i["kind"] == key).cloned())
                .unwrap_or(serde_json::Value::Null)
        };
        for key in ["volume_delta", "footprint", "large_orders"] {
            let out = run(&format!("chart indicator add {key} --book Macro"), &store);
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            assert_eq!(listed(&store, key)["kind"], key);
        }
        let fp = listed(&store, "footprint");
        assert!(fp["params"].get("zoom").is_none(), "shown once its rows fit, never from a set width");
        assert_eq!(fp["params"]["intensity"], true);
        assert_eq!(fp["params"]["numbers"], true);
        assert!(fp["params"]["row_ticks"].is_null(), "automatic rows unless set");
        let large = listed(&store, "large_orders");
        assert_eq!((large["params"]["regular"].as_u64(), large["params"]["extended"].as_u64()), (Some(50), Some(20)));
        assert_eq!(large["params"]["compare"], "session");
        assert_eq!(large["params"]["combine"], true);

        // The colours every one of the three takes.
        for key in ["volume_delta", "footprint", "large_orders"] {
            let out = run(
                &format!(
                    "chart indicator set {key} --book Macro --colouring theme-soft --buy-color Teal --sell-color #aa2233 \
                     --buy-transparency 0.25 --sell-transparency 0.5"
                ),
                &store,
            );
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            let inks = &listed(&store, key)["params"]["inks"];
            assert_eq!(inks["colouring"], "custom", "{key}: a colour over a preset makes it Custom: {inks}");
            assert_eq!(inks["buy"]["name"], "Teal", "{key}: {inks}");
            assert_eq!(inks["sell"]["hex"], "#aa2233", "{key}: {inks}");
            assert_eq!((inks["buy_alpha"].as_f64(), inks["sell_alpha"].as_f64()), (Some(0.75), Some(0.5)));
            let out = run(
                &format!(
                    "chart indicator set {key} --book Macro --colouring default --buy-color none --sell-color none \
                     --buy-transparency default --sell-transparency default"
                ),
                &store,
            );
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            assert!(listed(&store, key)["params"]["inks"].is_null(), "{key}: back to nothing written");
            for refused in [
                                "--colouring vivid",
                "--color Teal",
                "--transparency 0.3",
                "--width 2",
                "--buy-transparency 2",
            ] {
                let out = run(&format!("chart indicator set {key} --book Macro {refused}"), &store);
                assert_ne!(out.code, 0, "{key} {refused}");
            }
        }

        let out = run("chart indicator set volume_delta --book Macro --height 0.3", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(listed(&store, "volume_delta")["params"]["height"], 0.3);

        let out = run("chart indicator set footprint --book Macro --intensity off", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let fp = listed(&store, "footprint");
        assert_eq!(fp["params"]["intensity"].as_bool(), Some(false));
        assert!(fp["params"].get("zoom").is_none(), "no width to show from: it is worked out");
        for (ticks, read) in [("4", Some(4)), ("auto", None)] {
            let out = run(&format!("chart indicator set footprint --book Macro --row-ticks {ticks}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(listed(&store, "footprint")["params"]["row_ticks"].as_u64(), read);
        }
        for (numbers, read) in [("off", false), ("on", true)] {
            let out = run(&format!("chart indicator set footprint --book Macro --numbers {numbers}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(listed(&store, "footprint")["params"]["numbers"].as_bool(), Some(read));
        }

        // Its volume profile: off and not written until a flag sets it, each
        // flag read back, `default` putting colour and strength back.
        assert!(listed(&store, "footprint")["params"].get("profile").is_none(), "off, nothing written");
        let out = run(
            "chart indicator set footprint --book Macro --profile on --profile-color violet --profile-transparency 0.4 --profile-numbers off",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let profile = listed(&store, "footprint")["params"]["profile"].clone();
        assert_eq!(profile["on"], true, "{profile}");
        assert_eq!(profile["numbers"], false, "{profile}");
        assert_eq!(profile["colour"]["name"], "Violet", "{profile}");
        assert!((profile["alpha"].as_f64().unwrap() - 0.6).abs() < 1e-9, "{profile}");
        let out = run("chart indicator set footprint --book Macro --profile-color default --profile-transparency default --profile-numbers on", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let profile = listed(&store, "footprint")["params"]["profile"].clone();
        assert!(profile.get("colour").is_none() && profile.get("alpha").is_none(), "{profile}");
        assert_eq!((profile["on"].as_bool(), profile["numbers"].as_bool()), (Some(true), Some(true)));
        let out = run("chart indicator set footprint --book Macro --profile off", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(listed(&store, "footprint")["params"]["profile"]["on"], false, "off again");
        for refused in ["footprint --profile maybe", "footprint --profile-transparency 2", "footprint --profile-color loud", "volume_delta --profile on"] {
            let out = run(&format!("chart indicator set {refused} --book Macro"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{refused}");
        }

        // A footprint's rows are sized against what a bubble can be, the
        // biggest on screen unless told, which is not written down.
        assert!(listed(&store, "footprint")["params"].get("compare").is_none());
        for against in ["session", "hours"] {
            let out = run(&format!("chart indicator set footprint --book Macro --size-against {against}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(listed(&store, "footprint")["params"]["compare"], against);
        }
        let out = run("chart indicator set footprint --book Macro --size-against visible", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(listed(&store, "footprint")["params"].get("compare").is_none(), "back to its own");
        let out = run("chart indicator set volume_delta --book Macro --size-against session", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE, "a volume delta sizes nothing against anything");

        let out = run(
            "chart indicator set large_orders --book Macro --rth-threshold 75 --eth-threshold 0 --size-against hours --combine off",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let large = listed(&store, "large_orders");
        assert_eq!((large["params"]["regular"].as_u64(), large["params"]["extended"].as_u64()), (Some(75), Some(0)));
        assert_eq!((large["params"]["compare"].as_str(), large["params"]["combine"].as_bool()), (Some("hours"), Some(false)));
        for against in ["visible", "session"] {
            let out = run(&format!("chart indicator set large_orders --book Macro --size-against {against}"), &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert_eq!(listed(&store, "large_orders")["params"]["compare"], against);
        }

        for refused in [
            "chart indicator set footprint --book Macro --show-from 10",
            "chart indicator set footprint --book Macro --intensity maybe",
            "chart indicator set footprint --book Macro --rth-threshold 5",
            "chart indicator set footprint --book Macro --height 0.3",
            "chart indicator set volume_delta --book Macro --intensity on",
            "chart indicator set footprint --book Macro --numbers maybe",
            "chart indicator set footprint --book Macro --row-ticks 0",
            "chart indicator set large_orders --book Macro --row-ticks 4",
            "chart indicator set large_orders --book Macro --numbers off",
            "chart indicator set large_orders --book Macro --rth-threshold -1",
            "chart indicator set large_orders --book Macro --eth-threshold 2.5",
            "chart indicator set large_orders --book Macro --size-against week",
            "chart indicator set footprint --book Macro --size-against week",
            "chart indicator set large_orders --book Macro --show-from 100",
            "chart indicator set cvd --book Macro --buy-color Teal",
        ] {
            let out = run(refused, &store);
            assert_ne!(out.code, 0, "{refused}");
        }
        assert_eq!(listed(&store, "large_orders")["params"]["regular"], 75, "a refusal leaves the chart as it was");

        // Hidden, shown and taken away, as any indicator is.
        for key in ["volume_delta", "footprint", "large_orders"] {
            let out = run(&format!("chart indicator set {key} --book Macro --visible off --legend off"), &store);
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            assert_eq!(listed(&store, key)["visible"], false);
            let out = run(&format!("chart indicator set {key} --book Macro --visible on"), &store);
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            assert_eq!(listed(&store, key)["visible"], true);
            let out = run(&format!("chart indicator remove {key} --book Macro"), &store);
            assert_eq!(out.code, 0, "{key}: {}", out.err);
            assert!(listed(&store, key).is_null(), "{key} removed");
        }
    }

    /// A cumulative delta starts on the session, as candles, in the
    /// chart's bars' colouring, and every one of those is a flag:
    /// `never` makes it one running sum, which nothing else takes.
    #[test]
    fn a_cumulative_delta_is_set_up_from_a_command() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add cvd --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let params = |store: &Store| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][0]["params"].clone()
        };
        let made = params(&store);
        assert_eq!(made["kind"], "cvd");
        assert_eq!(made["reset"], "session");
        assert_eq!(made["style"], "candles");
        assert!(made.get("colouring").is_none(), "Preferences' colouring");

        let out = run(
            "chart indicator set cvd --book Macro --anchor never --cvd-style line --colouring theme-quiet --height 0.3",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let set = params(&store);
        assert!(set["reset"].is_null(), "never: {set}");
        assert_eq!(set["style"], "line");
        assert_eq!(set["colouring"], "theme-quiet");
        assert_eq!(set["height"], 0.3);

        let out = run("chart indicator set cvd --book Macro --anchor week", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(params(&store)["reset"], "week");

        for refused in ["--colouring loud", "--rows 20", "--period 9"] {
            let out = run(&format!("chart indicator set cvd --book Macro {refused}"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{refused}");
        }
        assert_eq!(params(&store)["colouring"], "theme-quiet", "a refusal leaves it as it was");

        run("chart indicator add vwap --book Macro", &store);
        let out = run("chart indicator set vwap --book Macro --anchor never", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE, "a VWAP always resets");
        let out = run("chart indicator set vwap --book Macro --cvd-style line", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
    }

    #[test]
    fn a_bollinger_takes_a_period_and_a_multiple() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add bollinger --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("BB(20,2)"), "{}", out.out);

        let out = run(
            "chart indicator set bollinger --book Macro --period 10 --deviations 2.5 \
             --band-alpha 0.3",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let bollinger = &parsed["indicators"][0]["params"];
        assert_eq!(bollinger["period"], 10);
        assert_eq!(bollinger["bands"][0]["deviations"], 2.5);
        assert_eq!(bollinger["bands"][0]["fill_alpha"], 0.3);
        assert_eq!(bollinger["bands"][0]["enabled"], true, "a band is what it is for");
    }

    /// A VWAP's three bands and a Bollinger's one are the same thing, so the
    /// same flags reach both — and naming a band an indicator has not got is
    /// refused rather than quietly switching off the one it has.
    #[test]
    fn the_band_flags_reach_both_indicators_that_have_bands_and_nothing_else() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add bollinger --book Macro", &store);
        run("chart indicator add vwap --book Macro", &store);
        run("chart indicator add rsi --book Macro", &store);

        assert_eq!(run("chart indicator set vwap --book Macro --bands 1,3", &store).code, 0);
        assert_eq!(run("chart indicator set bollinger --book Macro --bands none", &store).code, 0);

        let refused = run("chart indicator set bollinger --book Macro --bands 2", &store);
        assert_eq!(refused.code, super::super::EXIT_USAGE);
        assert!(refused.err.contains("has 1 band"), "{}", refused.err);

        // One figure cannot say which of three bands it means.
        let refused = run("chart indicator set vwap --book Macro --deviations 2", &store);
        assert_eq!(refused.code, super::super::EXIT_USAGE);
        assert!(refused.err.contains("has 3 of them"), "{}", refused.err);

        let refused = run("chart indicator set rsi --book Macro --bands 1", &store);
        assert_eq!(refused.code, super::super::EXIT_USAGE);
        assert!(refused.err.contains("no bands"), "{}", refused.err);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let vwap = &parsed["indicators"][1]["params"]["bands"];
        assert_eq!(vwap[0]["enabled"], true);
        assert_eq!(vwap[1]["enabled"], false);
        assert_eq!(vwap[2]["enabled"], true);
        assert_eq!(parsed["indicators"][0]["params"]["bands"][0]["enabled"], false);
    }

    #[test]
    fn a_macd_takes_three_lengths_and_a_colour_for_its_signal() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add macd --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("MACD(12,26,9)"), "{}", out.out);

        let out = run(
            "chart indicator set macd --book Macro --fast 5 --slow 35 --signal 5 \
             --signal-color Amber --height 0.3",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let macd = &parsed["indicators"][0]["params"];
        assert_eq!(macd["fast"], 5);
        assert_eq!(macd["slow"], 35);
        assert_eq!(macd["signal"], 5);
        assert_eq!(macd["height"], 0.3);
        assert_eq!(macd["signal_color"]["name"], "Amber");

        run("chart indicator add rsi --book Macro", &store);
        assert_ne!(run("chart indicator set rsi --book Macro --fast 5", &store).code, 0);
        assert_ne!(run("chart indicator set rsi --book Macro --signal-color Amber", &store).code, 0);
    }

    /// A quick average no quicker than the slow one measures nothing, or
    /// measures it upside down. Either way the chart is left as it was.
    #[test]
    fn a_macd_whose_averages_are_the_wrong_way_round_is_refused() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add macd --book Macro", &store);

        for args in ["--fast 26", "--slow 12", "--fast 30 --slow 10", "--fast 9 --slow 9"] {
            let out = run(&format!("chart indicator set macd --book Macro {args}"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{args}: {}", out.err);
            assert!(out.err.contains("not below"), "{args}: {}", out.err);
        }

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["indicators"][0]["params"]["fast"], 12, "nothing was written");
        assert_eq!(parsed["indicators"][0]["params"]["slow"], 26);

        // Moving both at once past where either was is fine, as it is for the
        // overbought and oversold pair: only the pair it ends up with is
        // judged.
        let out = run("chart indicator set macd --book Macro --fast 30 --slow 60", &store);
        assert_eq!(out.code, 0, "{}", out.err);
    }

    /// A length is a whole number of bars and at least one of them. A float
    /// cast to an unsigned integer saturates at nought, so `--period -5` used
    /// to be floored into a period of one and reported as having worked.
    #[test]
    fn a_length_that_is_not_a_number_of_bars_is_refused_rather_than_floored() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add bollinger --book Macro", &store);
        run("chart indicator add macd --book Macro", &store);
        run("chart indicator add sma --book Macro", &store);

        for (kind, flag) in [
            ("bollinger", "--period"),
            ("sma", "--period"),
            ("macd", "--fast"),
            ("macd", "--slow"),
            ("macd", "--signal"),
        ] {
            for value in ["0", "-5", "1.5", "lots"] {
                let out =
                    run(&format!("chart indicator set {kind} --book Macro {flag} {value}"), &store);
                assert_eq!(out.code, super::super::EXIT_USAGE, "{flag} {value}: {}", out.err);
                assert!(out.err.contains("whole number of bars"), "{flag} {value}: {}", out.err);
            }
        }

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["indicators"][0]["params"]["period"], 20, "nothing was written");
        assert_eq!(parsed["indicators"][2]["params"]["period"], 50);
    }

    /// Nought deviations is a band on the line, which is useless and defined;
    /// a negative one and one past the engine's own end are neither.
    #[test]
    fn a_band_width_outside_what_a_band_can_be_is_refused() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add bollinger --book Macro", &store);

        assert_eq!(run("chart indicator set bollinger --book Macro --deviations 0", &store).code, 0);

        // A negative nought is the same band as a nought and is inside the
        // range, so it is not refused — but it is written down as it was
        // given, and the indicator's own name is built from what is written
        // down. "BB(20,-0)" is a chart labelled with a figure nobody typed.
        let out = run("chart indicator set bollinger --book Macro --deviations -0.0", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("BB(20,0)"), "{}", out.out);
        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let stored = &parsed["indicators"][0]["params"]["bands"][0]["deviations"];
        assert_eq!(stored.as_f64().map(f64::is_sign_positive), Some(true), "{stored}");

        for value in ["-2", "51", "wide"] {
            let out =
                run(&format!("chart indicator set bollinger --book Macro --deviations {value}"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{value}: {}", out.err);
        }
    }

    /// Session Times is a list of ranges: added by name, changed by number,
    /// taken away by number, and a colour goes to the range it is said of.
    #[test]
    fn session_times_holds_ranges_added_changed_and_removed_by_number() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add session_times --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("Sessions · ETH"), "{}", out.out);

        let out = run(
            "chart indicator set session_times --book Macro --add-range london --color Blue --shade-alpha 0.1",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let out = run(
            "chart indicator set session_times --book Macro --add-range custom --name Lunch --from 12pm --to 1:30pm",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let ranges = &parsed["indicators"][0]["params"]["ranges"];
        assert_eq!(ranges[0]["hours"]["type"], "eth");
        assert!(ranges[0]["color"].is_null(), "ETH kept its muted default");
        assert_eq!(ranges[1]["name"], "London");
        assert_eq!(ranges[1]["hours"]["zone"], "Europe/London");
        assert_eq!(ranges[1]["color"]["name"], "Blue");
        assert_eq!(ranges[1]["alpha"], 0.1);
        assert_eq!(ranges[2]["name"], "Lunch");
        assert_eq!(ranges[2]["hours"], serde_json::json!({"type": "clock", "from": 720, "to": 810}));

        let out = run("chart indicator set session_times --book Macro --range 3 --zone Europe/Madrid", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let out = run("chart indicator set session_times --book Macro --remove-range 2", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let ranges = &parsed["indicators"][0]["params"]["ranges"];
        assert_eq!(ranges.as_array().map(Vec::len), Some(2));
        assert_eq!(ranges[1]["hours"]["zone"], "Europe/Madrid");

        for (line, says) in [
            ("--from 25:00", "time of day"),
            ("--from 9am", "say which with --range"),
            ("--range 1 --from 9am", "no hours of its own"),
            ("--range 9 --shade-alpha 0.1", "no range 9"),
            ("--add-range tokyo", "invalid value"),
            ("--add-range eth", "already shaded"),
            ("--range 2 --zone Mars/Olympus", "not a time zone"),
        ] {
            let out = run(&format!("chart indicator set session_times --book Macro {line}"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{line}");
            assert!(out.err.contains(says), "{line}: {}", out.err);
        }
        let refused = run("chart indicator add sma --book Macro --add-range eth", &store);
        assert_eq!(refused.code, super::super::EXIT_USAGE);
    }

    /// Session shading starts out of the legend and everything else in it,
    /// and either can be switched.
    #[test]
    fn an_indicator_can_be_left_out_of_the_legend() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add sma --book Macro", &store);
        run("chart indicator add session_times --book Macro", &store);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(listed["indicators"][0]["in_legend"], true);
        assert_eq!(listed["indicators"][1]["in_legend"], false);
        let out = run("chart indicator set sma --book Macro --legend off", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        run("chart indicator set session_times --book Macro --legend on", &store);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert_eq!(listed["indicators"][0]["in_legend"], false);
        assert_eq!(listed["indicators"][1]["in_legend"], true);
    }

    /// The clock every chart reads is a setting, checked as it is written.
    #[test]
    fn the_charts_time_zone_and_format_are_checked_settings() {
        let store = bare();
        let out = run("config set chart_time_zone Europe/London", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("London"), "{}", out.out);
        assert_eq!(run("config set chart_time_zone exchange", &store).code, 0);
        let bad = run("config set chart_time_zone London", &store);
        assert_eq!(bad.code, super::super::EXIT_USAGE);
        assert!(bad.err.contains("IANA"), "{}", bad.err);
        assert_eq!(run("config set time_format 12h", &store).code, 0);
        assert_eq!(run("config set time_format 13h", &store).code, super::super::EXIT_USAGE);
        assert_eq!(run("config get time_format", &store).out.trim(), "12h");
    }

    /// How the charts write P&L, and what 1R is worth, are settings checked
    /// as they are written: money or r, and a positive number, never blank.
    #[test]
    fn showing_pnl_in_r_is_a_checked_setting() {
        let store = bare();
        let out = run("config set pnl_display r", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("in R, 1R being 500"), "{}", out.out);
        assert_eq!(run("config get pnl_display", &store).out.trim(), "r");
        assert_eq!(run("config set pnl_display R", &store).code, 0);
        assert_eq!(run("config set pnl_display risk", &store).code, super::super::EXIT_USAGE);
        let out = run("config set pnl_r_amount 262.5", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(out.out.trim(), "1R is 262.5");
        assert_eq!(crate::trading::chart_pnl::load(&store), crate::trading::chart_pnl::ChartPnl::R(262.5));
        for refused in ["0", "-500", "abc", "nan"] {
            let bad = run(&format!("config set pnl_r_amount -- {refused}"), &store);
            assert_eq!(bad.code, super::super::EXIT_USAGE, "{refused}");
            assert!(bad.err.contains("positive number"), "{}", bad.err);
        }
        let blank: Vec<String> = ["omacharts", "config", "set", "pnl_r_amount", ""].map(String::from).to_vec();
        assert_eq!(dispatch(&blank, &store, None, &super::super::Here).code, super::super::EXIT_USAGE);
        assert_eq!(run("config get pnl_r_amount", &store).out.trim(), "262.5", "kept through the refusals");
        assert_eq!(run("config set pnl_display money", &store).code, 0);
        assert_eq!(crate::trading::chart_pnl::load(&store), crate::trading::chart_pnl::ChartPnl::Money);
    }

    /// What dictation tells the agent besides the words: empty until it is
    /// written, written whole, read back whole, and cleared by an empty one.
    #[test]
    fn the_agent_context_is_set_and_read_like_any_setting() {
        let store = bare();
        assert_eq!(run("config get agent_context", &store).out, "\n");
        assert_eq!(run("config get agent_context --json", &store).out.trim(), r#"{"key":"agent_context","value":""}"#);
        let set: Vec<String> = ["omacharts", "config", "set", "agent_context", "Use Sonnet.\nKeep it brief."]
            .map(String::from)
            .to_vec();
        let out = dispatch(&set, &store, None, &super::super::Here);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(out.out.trim(), "dictation sends the agent 26 characters of extra context");
        assert_eq!(run("config get agent_context", &store).out, "Use Sonnet.\nKeep it brief.\n");
        let json: serde_json::Value = serde_json::from_str(&run("config get agent_context --json", &store).out).unwrap();
        assert_eq!(json["value"], "Use Sonnet.\nKeep it brief.");
        let clear: Vec<String> = ["omacharts", "config", "set", "agent_context", ""].map(String::from).to_vec();
        let out = dispatch(&clear, &store, None, &super::super::Here);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(out.out.trim(), "dictation sends the agent no extra context");
        assert_eq!(run("config get agent_context", &store).out, "\n");
    }

    /// The model dictation asks each agent for: the agent's own until one
    /// is set, kept per agent, and refused for an agent it does not run.
    #[test]
    fn the_agent_model_is_set_and_read_per_agent() {
        let store = bare();
        assert_eq!(run("config get agent_model.claude", &store).out, "\n");
        assert_eq!(
            run("config get agent_model.claude --json", &store).out.trim(),
            r#"{"key":"agent_model.claude","value":""}"#
        );
        let out = run("config set agent_model.claude opus", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(out.out.trim(), "dictation asks Claude Code for opus");
        assert_eq!(run("config get agent_model.claude", &store).out, "opus\n");
        assert_eq!(run("config get agent_model.codex", &store).out, "\n");
        let json: serde_json::Value =
            serde_json::from_str(&run("config set agent_model.codex gpt-5.5 --json", &store).out).unwrap();
        assert_eq!(json, serde_json::json!({"key": "agent_model.codex", "value": "gpt-5.5"}));
        let clear: Vec<String> = ["omacharts", "config", "set", "agent_model.claude", ""].map(String::from).to_vec();
        let out = dispatch(&clear, &store, None, &super::super::Here);
        assert_eq!(out.out.trim(), "dictation lets Claude Code use its default model");
        assert_eq!(run("config get agent_model.claude", &store).out, "\n");
        let refused = run("config set agent_model.pi big", &store);
        assert_eq!(refused.code, crate::cli::EXIT_USAGE, "{}", refused.out);
        assert!(refused.err.contains("cursor-agent"), "{}", refused.err);
    }

    /// `config themes` lists every theme `config set theme` takes, the
    /// user's own included, with the one in use marked; and a theme set
    /// from a terminal reaches the open window at once.
    #[test]
    fn the_themes_are_listed_and_one_set_reaches_the_window() {
        let store = bare();
        let mine = omacharts_engine::theme::builtin_themes()[0].duplicate("custom-mine", "Mine");
        store.save_theme(&mine);
        let listed: Value = serde_json::from_str(&run("config themes --json", &store).out).unwrap();
        let themes = listed["themes"].as_array().unwrap();
        let ids: Vec<&str> = themes.iter().map(|theme| theme["id"].as_str().unwrap()).collect();
        for id in ["midnight", "carbon", "paper", "daylight", "custom-mine"] {
            assert!(ids.contains(&id), "{id} in {ids:?}");
        }
        let active: Vec<&str> = themes.iter().filter(|t| t["active"] == true).map(|t| t["id"].as_str().unwrap()).collect();
        assert_eq!(active, ["midnight"], "the default without Omarchy");
        let paper = themes.iter().find(|theme| theme["id"] == "paper").unwrap();
        assert_eq!((&paper["mode"], &paper["kind"], &paper["follows_desktop"]), (&json!("light"), &json!("shipped"), &json!(false)));
        assert_eq!(themes.iter().find(|theme| theme["id"] == "custom-mine").unwrap()["kind"], "custom");

        let window = Watching::default();
        let args: Vec<String> = ["omacharts", "config", "set", "theme", "custom-mine"].map(String::from).to_vec();
        let outcome = dispatch(&args, &store, Some(&window), &super::super::Here);
        assert_eq!(outcome.code, 0, "{}", outcome.err);
        assert!(window.0.borrow().contains(&"theming"), "{:?}", window.0.borrow());
        let text = run("config themes", &store).out;
        let marked: Vec<&str> = text.lines().filter(|line| line.starts_with("* ")).collect();
        assert_eq!(marked.len(), 1, "{text}");
        assert!(marked[0].starts_with("* custom-mine") && marked[0].contains("Mine (custom, dark)"), "{text}");
    }

    /// Quietly ignoring a parameter the indicator has no use for would read
    /// as the command having worked.
    #[test]
    fn a_parameter_an_indicator_has_no_use_for_is_refused() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add volume --book Macro --period 50", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert!(out.err.contains("no period"), "{}", out.err);
    }

    #[test]
    fn an_indicator_already_on_a_chart_can_be_reconfigured() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add rsi --book Macro", &store);
        let out = run("chart indicator set rsi --book Macro --period 21 --overbought 80", &store);
        assert_eq!(out.code, 0, "{}", out.err);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["indicators"][0]["params"]["period"], 21);
        assert_eq!(parsed["indicators"][0]["params"]["overbought"], 80.0);
    }

    #[test]
    fn a_stochastic_takes_its_smoothings_and_a_d_colour_and_nothing_else_does() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let out = run("chart indicator add stochastic --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("Stoch(14,3,3)"), "{}", out.out);

        let out = run(
            "chart indicator set stochastic --book Macro --period 5 --k-smooth 1 \
             --d-period 5 --overbought 85 --d-color Amber",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let stoch = &parsed["indicators"][0]["params"];
        assert_eq!(stoch["period"], 5);
        assert_eq!(stoch["k_smooth"], 1);
        assert_eq!(stoch["d_period"], 5);
        assert_eq!(stoch["overbought"], 85.0);
        assert_eq!(stoch["d_color"]["name"], "Amber");

        run("chart indicator add rsi --book Macro", &store);
        let refused = run("chart indicator set rsi --book Macro --d-period 5", &store);
        assert_ne!(refused.code, 0);
    }

    /// A level off the strip, or a floor at or above its ceiling, is a band
    /// the chart cannot draw. The command says so and stores nothing, on an
    /// indicator being added as much as on one being changed.
    #[test]
    fn a_level_off_the_strip_or_a_crossed_pair_is_refused() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add rsi --book Macro", &store);
        for args in [
            "--overbought 120",
            "--oversold -5",
            "--oversold 75",
            "--overbought 25",
            "--overbought 60 --oversold 60",
        ] {
            let out = run(&format!("chart indicator set rsi --book Macro {args}"), &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{args}: {}", out.err);
        }
        let out = run("chart indicator add stochastic --book Macro --overbought 20 --oversold 80", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE, "{}", out.err);
        assert!(out.err.contains("not below"), "{}", out.err);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let indicators = parsed["indicators"].as_array().unwrap();
        assert_eq!(indicators.len(), 1, "the refused stochastic was not added");
        assert_eq!(indicators[0]["params"]["overbought"], 70.0);
        assert_eq!(indicators[0]["params"]["oversold"], 30.0);

        // Moving both at once past where either was is fine: only the pair
        // the chart ends up with is judged.
        let out = run("chart indicator set rsi --book Macro --overbought 25 --oversold 10", &store);
        assert_eq!(out.code, 0, "{}", out.err);
    }

    #[test]
    fn vwap_bands_can_be_turned_on_and_shaded() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add vwap --book Macro --anchor month --bands 1,2 --band-alpha 0.3", &store);

        let listed = run("chart indicator list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let bands = parsed["indicators"][0]["params"]["bands"].as_array().unwrap();
        assert_eq!(bands[0]["enabled"], true);
        assert_eq!(bands[1]["enabled"], true);
        assert_eq!(bands[2]["enabled"], false);
        assert_eq!(bands[0]["fill_alpha"], 0.3);
    }

    /// The flag takes the whole of what an alpha is, and the figure it is
    /// given is the figure stored — the help says 0-1 and means it.
    #[test]
    fn shading_can_be_asked_for_clear_or_solid() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chart indicator add vwap --book Macro --bands 1", &store);

        for wanted in ["0", "1"] {
            let out = run(
                &format!("chart indicator set vwap --book Macro --band-alpha {wanted}"),
                &store,
            );
            assert_eq!(out.code, 0, "{}", out.err);

            let listed = run("chart indicator list --book Macro --json", &store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            let bands = parsed["indicators"][0]["params"]["bands"].as_array().unwrap();
            assert_eq!(bands[0]["fill_alpha"], wanted.parse::<f64>().unwrap());
        }

        // Wider is not anything-goes: past either end, and anything that is
        // not a figure at all, is still refused rather than quietly brought
        // back to the nearest end.
        for refused in ["1.2", "-0.1", "nan", "inf"] {
            let out = run(
                &format!("chart indicator set vwap --book Macro --band-alpha {refused}"),
                &store,
            );
            assert_ne!(out.code, 0, "--band-alpha {refused} was accepted");
        }
    }

    /// A command that resolved its own target has to say which one it found,
    /// or nobody can catch it reaching the wrong chart.
    #[test]
    fn a_command_names_the_chart_it_acted_on() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        let out = run("chart indicator add rsi --book Macro", &store);
        assert!(out.out.contains("AAPL"), "{}", out.out);
        assert!(out.out.contains("Macro"), "{}", out.out);
    }

    #[test]
    fn status_says_whether_anything_is_actually_open() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        let out = run("status show --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        assert_eq!(parsed["windowOpen"], false, "nothing is running in a test");
        assert_eq!(parsed["chartbook"], "Macro");
        assert_eq!(parsed["charts"][0]["target"], "pos:0", "spelled as the other verbs take it");
    }

    #[test]
    fn crosshair_syncing_can_be_read_and_set() {
        let store = bare();
        assert_eq!(run("chart crosshair off", &store).code, 0);
        assert_eq!(run("chart crosshair", &store).out.trim(), "off");
        assert_eq!(run("chart crosshair on", &store).code, 0);
        assert_eq!(run("chart crosshair", &store).out.trim(), "on");
    }

    /// The drawing tools are one setting for the window, the one its key
    /// writes, read back the way the crosshair's is.
    #[test]
    fn the_drawing_tools_can_be_read_and_set() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        assert_eq!(run("chart drawing-tools", &store).out.trim(), "off", "put away out of the box");
        assert_eq!(run("chart drawing-tools on", &store).code, 0);
        assert_eq!(run("chart drawing-tools", &store).out.trim(), "on");
        assert!(store.setting_bool(SHOW_DRAWING_TOOLS, false));
        let status: Value = serde_json::from_str(&run("status show --json", &store).out).unwrap();
        assert_eq!(status["drawingTools"], json!(true));
        assert_eq!(run("chart drawing-tools off", &store).code, 0);
        assert_eq!(run("chart drawing-tools --json", &store).out.trim(), r#"{"drawingTools":false}"#);
    }

    /// Whether the sidebar is out is kept with each chartbook, and read
    /// back wherever a chartbook is described.
    #[test]
    fn a_chartbooks_sidebar_can_be_read_and_set() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chartbook create Rates", &store);
        assert_eq!(run("chartbook sidebar --book Macro", &store).out.trim(), "on", "out out of the box");
        assert_eq!(run("chartbook sidebar off --book Rates", &store).code, 0);
        assert_eq!(run("chartbook sidebar --book Rates", &store).out.trim(), "off");
        assert_eq!(run("chartbook sidebar --book Macro", &store).out.trim(), "on", "one chartbook's alone");

        let shown: Value = serde_json::from_str(&run("chartbook show Rates --json", &store).out).unwrap();
        assert_eq!(shown["sidebar"], json!(false));
        let listed: Value = serde_json::from_str(&run("chartbook list --json", &store).out).unwrap();
        let sidebars: Vec<&Value> = listed["chartbooks"].as_array().unwrap().iter().map(|b| &b["sidebar"]).collect();
        assert_eq!(sidebars, vec![&json!(true), &json!(false)]);
        let status: Value = serde_json::from_str(&run("status show --json", &store).out).unwrap();
        assert_eq!(status["sidebar"], json!(true), "the open chartbook's");

        // "The open one" needs a window to be open in.
        assert_eq!(run("chartbook sidebar off", &store).code, crate::cli::EXIT_NO_WINDOW);
    }

    /// With a window open, the open chartbook's sidebar and the drawing
    /// tools are put out or away by the window, as a click would, and
    /// nothing is rebuilt after it. Another chartbook's is written down, and
    /// the window reads it back so its next save keeps it.
    #[test]
    fn the_window_shows_and_hides_its_sidebars_itself() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        run("chartbook create Rates", &store);
        let line = |text: &str| -> Vec<String> {
            std::iter::once("omacharts".to_string()).chain(text.split_whitespace().map(String::from)).collect()
        };

        let window = Watching::default();
        assert_eq!(dispatch(&line("chartbook sidebar off"), &store, Some(&window), &super::super::Here).code, 0);
        assert_eq!(*window.0.borrow(), vec!["flush", "sidebar off"]);

        let window = Watching::default();
        assert_eq!(dispatch(&line("chartbook sidebar off --book Rates"), &store, Some(&window), &super::super::Here).code, 0);
        assert_eq!(*window.0.borrow(), vec!["flush", "workspace"]);
        assert_eq!(run("chartbook sidebar --book Rates", &store).out.trim(), "off");

        let window = Watching::default();
        assert_eq!(dispatch(&line("chart drawing-tools on"), &store, Some(&window), &super::super::Here).code, 0);
        assert_eq!(*window.0.borrow(), vec!["tools on"]);
    }

    #[test]
    fn sizes_are_read_the_way_people_write_them() {
        assert_eq!(parse_bytes("1GB"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_bytes("512 MB"), Some(512 * 1024 * 1024));
        assert_eq!(parse_bytes("nonsense"), None);
        assert_eq!(parse_bytes("0"), None, "a cache of nothing is not a limit");
    }

    /// A chart's title is its own: set, listed, cleared with a blank one,
    /// and not handed on to the half a split makes.
    #[test]
    fn a_chart_is_titled_by_a_command_and_untitled_by_a_blank_one() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        let listed = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(listed(&store)["charts"][0]["title"], Value::Null);
        let args: Vec<String> = ["omacharts", "chart", "set", "--book", "Macro", "--title", "  Rates   desk "]
            .into_iter()
            .map(String::from)
            .collect();
        let out = dispatch(&args, &store, None, &super::super::Here);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("title \"Rates desk\""), "{}", out.out);
        assert_eq!(listed(&store)["charts"][0]["title"], "Rates desk");
        let text = run("chart list --book Macro", &store).out;
        assert!(text.contains("\"Rates desk\""), "{text}");

        assert_eq!(run("chart split horizontal --book Macro", &store).code, 0);
        let charts = listed(&store)["charts"].clone();
        assert_eq!(charts.as_array().map(Vec::len), Some(2));
        assert_eq!(charts.as_array().unwrap().iter().filter(|c| c["title"] == "Rates desk").count(), 1);

        let args: Vec<String> =
            ["omacharts", "chart", "set", "--book", "Macro", "--chart", "pos:0", "--title", ""].into_iter().map(String::from).collect();
        let out = dispatch(&args, &store, None, &super::super::Here);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("untitled"), "{}", out.out);
        assert!(listed(&store)["charts"].as_array().unwrap().iter().all(|c| c["title"].is_null()));
    }

    /// How thick OHLC bars are drawn is a chart's own, from one pixel to
    /// four, and a default for new charts; a chart written before it could
    /// be reads as two. A figure out of range is refused, not clamped.
    #[test]
    fn ohlc_thickness_is_set_on_a_chart_and_as_a_default_within_its_range() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        let listed = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        assert_eq!(listed(&store)["charts"][0]["ohlc_thickness"], json!(2));
        let out = run("chart set --book Macro --style ohlc --thickness 3", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("OHLC bars 3px"), "{}", out.out);
        assert_eq!(listed(&store)["charts"][0]["ohlc_thickness"], json!(3));
        for wrong in ["0", "5", "1.5", "thick"] {
            let out = run(&format!("chart set --book Macro --thickness {wrong}"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{wrong}");
            assert_eq!(run(&format!("config set ohlc_thickness {wrong}"), &store).code, crate::cli::EXIT_USAGE, "{wrong}");
        }
        assert_eq!(listed(&store)["charts"][0]["ohlc_thickness"], json!(3));
        assert_eq!(run("config set ohlc_thickness 4", &store).code, 0);
        assert_eq!(crate::chart_defaults::ChartDefaults::load(&store).ohlc_thickness, 4);
    }

    /// `red-up` and `hollow` are what a script wrote when those looks were
    /// schemes of their own: each still reaches every chart, as vivid bars
    /// with that switch on, and the answer says so.
    #[test]
    fn red_up_and_hollow_are_still_answered_as_vivid_bars_with_the_switch_on_everywhere() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split horizontal --book Macro", &store);
        let out = run("config bars red-up", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(run("config bars", &store).out.trim(), "vivid, swapped");
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme");
        assert_eq!(run("config get swap_colours", &store).out.trim(), "1");
        assert_eq!(run("config bars hollow", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "vivid, hollow, swapped");
        assert_eq!(run("config get hollow_up", &store).out.trim(), "1");
        let read: serde_json::Value = serde_json::from_str(&run("config bars --json", &store).out).unwrap();
        assert_eq!((&read["bars"], &read["hollow_up"], &read["swapped"]), (&json!("vivid"), &json!(true), &json!(true)));
        let listed: serde_json::Value = serde_json::from_str(&run("chart list --book Macro --json", &store).out).unwrap();
        for chart in listed["charts"].as_array().unwrap() {
            assert_eq!((&chart["colouring"], &chart["hollow_up"], &chart["swapped"]), (&json!("theme"), &json!(true), &json!(true)));
        }
        assert_eq!(run("config bars red-up", &store).out.trim(), "bars were already red-up");
        assert_eq!(run("config bars hollow", &store).out.trim(), "bars were already hollow");

        // The switches stay on through the other answers: they are switches
        // over the palette, not palettes; and the palette remembered is
        // still the one somebody picked.
        assert_eq!(run("config bars monochrome", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "monochrome, hollow, swapped");
        assert_eq!(run("config bars coloured", &store).code, 0);
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme");
        assert_eq!(run("config set swap_colours off", &store).code, 0);
        assert_eq!(run("config set hollow_up off", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "vivid");
        // An older version's setting reads the same way.
        store.set_setting(crate::theming::SETTING_BARS, omacharts_engine::theme::THEME_RED_UP_ID);
        assert_eq!(run("config bars", &store).out.trim(), "vivid, swapped");
        store.set_setting(crate::theming::SETTING_BARS, omacharts_engine::theme::THEME_HOLLOW_ID);
        assert_eq!(run("config bars", &store).out.trim(), "vivid, hollow");
    }

    #[test]
    fn a_chart_wears_the_two_switches_on_its_own() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split horizontal --book Macro", &store);
        let out = run("chart set --book Macro --chart pos:1 --swap-colours on --hollow-up on", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("swapped") && out.out.contains("hollow"), "{}", out.out);
        let listed = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&run("chart list --book Macro --json", store).out).unwrap()
        };
        let charts = listed(&store);
        assert_eq!((&charts["charts"][0]["swapped"], &charts["charts"][0]["hollow_up"]), (&json!(false), &json!(false)));
        assert_eq!((&charts["charts"][1]["swapped"], &charts["charts"][1]["hollow_up"]), (&json!(true), &json!(true)));
        assert_eq!(run("chart set --book Macro --chart pos:1 --swap-colours off --hollow-up off", &store).code, 0);
        let charts = listed(&store);
        assert_eq!((&charts["charts"][1]["swapped"], &charts["charts"][1]["hollow_up"]), (&json!(false), &json!(false)));
        assert_ne!(run("chart set --book Macro --chart pos:1 --swap-colours sideways", &store).code, 0);
        assert_ne!(run("chart set --book Macro --chart pos:1 --hollow-up maybe", &store).code, 0);

        // The schemes a released version offered for the looks are the
        // palette with that switch on, for this chart.
        assert_eq!(run("chart set --book Macro --chart pos:0 --colouring theme-hollow", &store).code, 0);
        assert_eq!(run("chart set --book Macro --chart pos:1 --colouring theme-red-up", &store).code, 0);
        let charts = listed(&store);
        assert_eq!((&charts["charts"][0]["colouring"], &charts["charts"][0]["hollow_up"]), (&json!("theme"), &json!(true)));
        assert_eq!((&charts["charts"][1]["colouring"], &charts["charts"][1]["swapped"]), (&json!("theme"), &json!(true)));
        // And a chart stored by that version, which named the look as its
        // colouring, is read the same way.
        let mut workspace = charts::Workspace::load(&store);
        workspace.set_on_every_pane("colouring", json!("theme-hollow"));
        workspace.each_pane_mut(|pane| {
            if let Some(pane) = pane.as_object_mut() {
                pane.remove("hollow_up");
            }
        });
        workspace.save(&store);
        assert_eq!(listed(&store)["charts"][0]["hollow_up"], true);
    }

    #[test]
    fn bars_can_be_soft_or_quiet_on_every_chart_and_get_the_colour_back() {
        let store = bare();
        assert_eq!(run("config bars soft", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "soft");
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme-soft");
        assert_eq!(run("config bars quiet", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "quiet");
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme-quiet");
        assert_eq!(run("config bars vivid", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "vivid");
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme");
    }

    #[test]
    fn bars_can_lose_their_colour_and_get_the_same_scheme_back() {
        let store = bare();
        run("config set bar_scheme theme-soft", &store);
        assert_eq!(run("config bars", &store).out.trim(), "soft");

        assert_eq!(run("config bars monochrome", &store).code, 0);
        assert_eq!(run("config bars", &store).out.trim(), "monochrome");
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme-mono");

        // Soft carries the direction in colour, so it is what comes back.
        assert_eq!(run("config bars coloured", &store).code, 0);
        assert_eq!(
            run("config get bar_scheme", &store).out.trim(),
            "theme",
            "coloured is vivid, whatever palette was left"
        );
        run("config set bar_scheme theme", &store);
        assert_eq!(run("config bars quiet", &store).code, 0);
        assert_eq!(run("config bars vivid", &store).code, 0);
        assert_eq!(run("config get bar_scheme", &store).out.trim(), "theme");
    }

    #[test]
    fn a_chart_is_focused_by_its_position_as_well_as_by_its_id() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split horizontal --book Macro", &store);
        run("chart set --book Macro --chart pos:1 --symbol NVDA", &store);

        let out = run("chart focus pos:0 --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("pos:0"), "it has to name what it focused: {}", out.out);
        assert!(out.out.contains("AAPL"), "{}", out.out);

        let listed = run("chart list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["charts"][0]["id"], 1);
    }

    /// Joining a group takes the symbol the group shows, from any chartbook.
    /// A group nobody is in yet keeps the symbol of the chart that joins.
    #[test]
    fn a_chart_joining_a_group_takes_what_the_group_shows() {
        let store = bare();
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        ok("chart split horizontal --book Macro", &store);
        ok("chart set --book Macro --chart pos:1 --symbol NVDA", &store);
        ok("chartbook create Chips --symbol MU", &store);

        let first = ok("chart set --book Chips --chart pos:0 --link 3", &store);
        assert!(!first.contains("now showing"), "a group of one keeps its symbol: {first}");
        let joined = ok("chart set --book Macro --chart pos:1 --link 3", &store);
        assert!(joined.contains("on Group 3, now showing MU"), "it has to say what it took: {joined}");
        let macro_book = json_of(&run("chart list --book Macro --json", &store));
        assert_eq!(macro_book["charts"][1]["symbol"], "MU");
        assert_eq!(macro_book["charts"][1]["link"], "3");
        assert_eq!(macro_book["charts"][0]["symbol"], "AAPL", "a chart on none is left alone");
    }

    /// A symbol given to a chart in a group moves the whole group, in every
    /// chartbook; given alongside joining one, the group moves to it.
    #[test]
    fn a_group_moves_together_in_every_chartbook() {
        let store = bare();
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        ok("chart split horizontal --book Macro", &store);
        ok("chartbook create Chips --symbol MU", &store);
        ok("chart set --book Macro --chart pos:0 --link 1", &store);
        ok("chart set --book Chips --chart pos:0 --link 1", &store);

        let moved = ok("chart set --book Macro --chart pos:0 --symbol NVDA", &store);
        assert!(moved.contains("1 other chart in Group 1 now shows NVDA"), "{moved}");
        assert_eq!(symbols_of(&store, "Chips"), ["NVDA"]);
        assert_eq!(symbols_of(&store, "Macro")[1], "AAPL", "the chart on none stayed");

        let led = ok("chart set --book Macro --chart pos:1 --symbol AMD --link 1", &store);
        assert!(led.contains("2 other charts in Group 1 now show AMD"), "{led}");
        assert_eq!(symbols_of(&store, "Chips"), ["AMD"]);
        assert_eq!(symbols_of(&store, "Macro"), ["AMD", "AMD"]);
    }

    /// Re-stating the group a chart is on moves nothing, and leaving one
    /// leaves the charts still in it as they were.
    #[test]
    fn re_stating_or_leaving_a_group_moves_nobody() {
        let store = bare();
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        ok("chart split horizontal --book Macro", &store);
        ok("chart set --book Macro --chart pos:0 --link 4", &store);
        ok("chart set --book Macro --chart pos:1 --link 4", &store);
        ok("chart set --book Macro --chart pos:1 --link unlinked --symbol TSM", &store);
        assert_eq!(symbols_of(&store, "Macro"), ["AAPL", "TSM"]);
        ok("chart set --book Macro --chart pos:0 --link 4", &store);
        assert_eq!(symbols_of(&store, "Macro"), ["AAPL", "TSM"]);
        let listed = run("chart list --book Macro", &store);
        assert!(listed.out.contains("Group 4") && listed.out.contains("unlinked"), "{}", listed.out);
    }

    /// Every group a command sets is the one it reads back, and a group that
    /// does not exist is refused.
    #[test]
    fn a_charts_group_can_be_set_and_read_back() {
        let store = bare();
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        for (given, read) in [("1", "1"), ("10", "10"), ("unlinked", "unlinked")] {
            ok(&format!("chart set --book Macro --chart pos:0 --link {given}"), &store);
            let listed = json_of(&run("chart list --book Macro --json", &store));
            assert_eq!(listed["charts"][0]["link"], read);
        }
        for refused in ["11", "follow", "0"] {
            assert_ne!(run(&format!("chart set --book Macro --chart pos:0 --link {refused}"), &store).code, 0, "{refused}");
        }
    }

    /// A split goes on the group of the list beside the book, or with that
    /// list on none, on the group of the chart it was split from.
    #[test]
    fn a_split_goes_on_the_lists_group_or_on_its_sources() {
        let store = bare();
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        ok("chart set --book Macro --chart pos:0 --link 5", &store);
        ok("chart split horizontal --book Macro", &store);
        let listed = json_of(&run("chart list --book Macro --json", &store));
        assert_eq!(listed["charts"][1]["link"], "5", "the source's group");

        ok("chartbook create Chips --symbol MU", &store);
        ok("chart set --book Chips --chart pos:0 --link 2", &store);
        ok("watchlist link Default 2", &store);
        let split = ok("chart split horizontal --book Macro --chart pos:0", &store);
        assert!(split.contains("on Group 2 showing MU"), "{split}");
        // Listed as written down, the newest last.
        let listed = json_of(&run("chart list --book Macro --json", &store));
        assert_eq!(listed["charts"][2]["link"], "2");
        assert_eq!(listed["charts"][2]["symbol"], "MU");
    }

    /// Every chart in a chartbook onto one group: to its symbol when it has
    /// charts elsewhere, and to the focused chart's when it has none.
    #[test]
    fn a_chartbook_is_linked_to_a_group_in_one_step() {
        let store = bare();
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        ok("chart split horizontal --book Macro", &store);
        ok("chart set --book Macro --chart pos:1 --symbol NVDA", &store);
        ok("chartbook create Chips --symbol MU", &store);

        let linked = ok("chartbook link 2 Chips", &store);
        assert_eq!(linked, "linked every chart in \"Chips\" to Group 2, showing MU\n");
        let linked = ok("chartbook link 2 Macro", &store);
        assert!(linked.contains("showing MU"), "{linked}");
        assert_eq!(symbols_of(&store, "Macro"), ["MU", "MU"]);
        ok("chartbook link unlinked Macro", &store);
        let listed = json_of(&run("chart list --book Macro --json", &store));
        assert_eq!(listed["charts"][0]["link"], "unlinked");
        assert_eq!(symbols_of(&store, "Macro"), ["MU", "MU"], "unlinking moves nothing");
    }

    /// A watchlist is linked to a group or to none, and `links` lists every
    /// group in use with what it shows and who is in it.
    #[test]
    fn links_lists_every_group_in_use() {
        let store = bare();
        assert!(ok("links", &store).contains("no link groups in use"));
        ok("chartbook create Macro --symbol AAPL --switch", &store);
        ok("chart split horizontal --book Macro", &store);
        ok("chartbook link 3 Macro", &store);
        let said = ok("watchlist link Default 3", &store);
        assert!(said.contains("\"Default\" is linked to Group 3"), "{said}");
        // Made beside the list the chartbook on screen shows, on its group.
        let made = ok("watchlist create Semis", &store);
        assert!(made.ends_with("linked to Group 3\n"), "{made}");

        let listed = ok("links", &store);
        assert!(listed.starts_with("Group 3  Violet #"), "{listed}");
        assert!(listed.contains("AAPL") && listed.contains("Macro: pos:0 pos:1") && listed.contains("\"Default\""), "{listed}");
        let parsed = json_of(&run("links list --json", &store));
        assert_eq!(parsed["groups"][0]["group"], 3);
        assert_eq!(parsed["groups"][0]["symbol"], "AAPL");
        assert_eq!(parsed["groups"][0]["charts"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["groups"][0]["watchlists"][0], "Default");
        assert_eq!(parsed["groups"][0]["watchlists"][1], "Semis");
        ok("watchlist link Default unlinked", &store);
        assert_eq!(json_of(&run("links list --json", &store))["groups"][0]["watchlists"], json!(["Semis"]));
    }

    /// Which list the rail shows is written down against whichever book was
    /// saved last, so two books claiming one would fight over it. The window
    /// heals that on display; refusing it is better than relying on the heal.
    #[test]
    fn a_watchlist_one_chartbook_shows_is_not_handed_to_a_second() {
        let store = bare();
        run("watchlist create Semis", &store);
        run("chartbook create Chips --watchlist Semis --switch", &store);
        run("chartbook create Macro --symbol AAPL", &store);

        let refused = run("chartbook watchlist Macro Semis", &store);
        assert_eq!(refused.code, super::super::EXIT_REFUSED);
        assert!(refused.err.contains("Chips"), "it has to name the holder: {}", refused.err);

        let creating = run("chartbook create Again --watchlist Semis", &store);
        assert_eq!(creating.code, super::super::EXIT_REFUSED, "{}", creating.out);

        assert_eq!(
            run("chartbook watchlist Chips Semis", &store).code,
            0,
            "the book that already shows it is not another book"
        );
    }

    /// The default watchlist is where every fallback lands, so it is nobody's
    /// and every book may show it.
    #[test]
    fn the_default_watchlist_is_not_spoken_for_by_the_book_that_shows_it() {
        let store = bare();
        run("chartbook create Chips --watchlist Default --switch", &store);
        run("chartbook create Macro --symbol AAPL", &store);
        assert_eq!(run("chartbook watchlist Macro Default", &store).code, 0);
    }

    /// `config set workspace` can put anything at all in the row the
    /// arrangement is read back out of, and a command that found something
    /// unexpected there used to abort the window rather than fail.
    #[test]
    fn an_arrangement_that_is_not_one_fails_the_command_and_nothing_else() {
        let store = bare();
        store.set_setting(
            "workspace",
            r#"{"books":[{"name":"Odd","layout":{"leaf":1},"focused":1}],"active":0}"#,
        );
        for line in ["chart split horizontal --book Odd", "chart close --book Odd", "chart list --book Odd"] {
            let outcome = run(line, &store);
            assert_ne!(outcome.code, super::super::EXIT_BUG, "{line}: {}", outcome.err);
        }
    }

    /// A caller whose home is a fresh directory of its own.
    ///
    /// For running commands as written: `plugin install` and `uninstall` edit
    /// `~/.config/omarchy`, and against the real home a test run took the
    /// widget out of the bar of whoever ran the suite.
    struct ScratchHome(std::path::PathBuf);

    impl ScratchHome {
        fn new() -> ScratchHome {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let at = std::env::temp_dir().join(format!(
                "omacharts-home-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            // Drop clears it, but a run that was killed never drops, and a pid
            // comes round again. A widget left there would make `install` an
            // update, and an update asks the live shell to reload its plugins.
            let _ = std::fs::remove_dir_all(&at);
            ScratchHome(at)
        }
    }

    impl Caller for ScratchHome {
        fn read(&self, path: &str) -> Result<String, Fault> {
            super::super::Here.read(path)
        }
        fn home(&self) -> std::path::PathBuf {
            self.0.clone()
        }
    }

    impl Drop for ScratchHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The widget goes in, and comes out, of the home the caller names and no
    /// other — which is what lets the examples run without reaching the bar
    /// of whoever is running them.
    #[test]
    fn the_plugin_is_installed_under_the_callers_home() {
        let home = ScratchHome::new();
        let config = home.0.join(".config/omarchy");
        std::fs::create_dir_all(config.join("plugins")).unwrap();
        std::fs::write(config.join("shell.json"), r#"{"bar": {"layout": {"right": []}}}"#)
            .unwrap();
        let store = bare();
        let plugin = |verb: &str| {
            let args: Vec<String> =
                ["omacharts", "plugin", verb].into_iter().map(String::from).collect();
            dispatch(&args, &store, None, &home)
        };
        let widget = crate::bar_plugin::location(&home.0);

        assert_eq!(plugin("install").code, super::super::EXIT_OK);
        assert!(widget.join("Service.qml").is_file(), "written under the scratch home");
        let shell = std::fs::read_to_string(config.join("shell.json")).unwrap();
        assert!(shell.contains(crate::bar_plugin::PLUGIN_ID), "{shell}");

        assert_eq!(plugin("uninstall").code, super::super::EXIT_OK);
        assert!(!widget.exists(), "and taken out of it again");
    }

    /// Where a window would be, so the verbs that default to the focused chart
    /// run rather than refusing. Nothing to flush or redraw: the store is the
    /// only thing a test has.
    struct NoWindow;

    impl Live for NoWindow {
        fn measurement_zone(&self) -> chrono_tz::Tz { chrono_tz::America::New_York }
        fn measure(
            &self,
            anchors: Option<(omacharts_engine::Anchor, omacharts_engine::Anchor)>,
        ) -> Result<(String, Option<omacharts_engine::measurement::Measurement>), Fault> {
            Ok((
                "pos:0 SPY 1D in Main".into(),
                anchors
                    .map(|(a, b)| omacharts_engine::measurement::Measurement::between(a, b, &[], None)),
            ))
        }
        /// A zoom remembered by nobody: the span it was asked for comes back
        /// as the view, and a step back has none to take.
        fn zoom(&self, span: Option<crate::cli::ZoomSpan>) -> Result<crate::cli::Zoomed, Fault> {
            Ok(crate::cli::Zoomed {
                chart: "pos:0 SPY 1D in Main".into(),
                changed: span.is_some(),
                view: span.map(|(from, to, prices)| {
                    let (low, high) = prices.unwrap_or((90.0, 110.0));
                    (from, to, low, high)
                }),
                back: usize::from(span.is_some()),
            })
        }
        /// Two sessions, so there is one to merge into the other: a flat
        /// one, and one with two shelves and a thin stretch between them.
        fn profiles(&self, _id: Option<u32>) -> Result<(String, Vec<(omacharts_engine::indicators::Profile, bool)>), Fault> {
            use omacharts_engine::indicators::profile::compute;
            let day = 86_400;
            let bar = |at: i64, low: f64, high: f64, volume: f64| omacharts_engine::Bar { ts: 1_793_836_800 + at, open: low, high, low, close: high, volume };
            let mut bars: Vec<omacharts_engine::Bar> = (0..2).map(|i| bar(i * 3600, 99.0, 101.0, 10.0)).collect();
            for (hour, (low, high, volume)) in [(99.0, 100.0, 100.0), (99.0, 100.0, 100.0), (100.0, 105.0, 5.0), (104.0, 105.0, 60.0)].into_iter().enumerate() {
                bars.push(bar(day + hour as i64 * 3600, low, high, volume));
            }
            let profiles = compute(&bars, omacharts_engine::Reset::Session, 0, Some(20), 0.7, None, &[]);
            Ok(("pos:0 SPY 1h in Main".into(), profiles.into_iter().map(|p| (p, true)).collect()))
        }
        fn profile(&self, _id: Option<u32>, _ts: i64, _merge: bool) -> Result<String, Fault> {
            Ok("pos:0 SPY 1h in Main".into())
        }
        fn expand_profile(
            &self,
            _id: Option<u32>,
            _ts: i64,
            _expand: bool,
        ) -> Result<String, Fault> {
            Ok("pos:0 SPY 1h in Main".into())
        }
        fn flush_workspace(&self) {}
        fn reload_workspace(&self) {}
        fn reload_watchlists(&self) {}
        fn adopt_theming(&self) {}
        fn warm(&self, _instruments: &[omacharts_engine::Instrument]) {}
        fn warm_closes(&self, _batches: Vec<Vec<crate::loader::Listing>>) {}

        /// No window means no index to borrow, so whoever needs one builds it.
        fn symbols(&self) -> Option<std::rc::Rc<omacharts_engine::SearchIndex>> {
            None
        }

        /// A test has no pixels. The other methods stand in for a window; this
        /// one stands in for there being nothing on screen to photograph,
        /// which is a refusal and not a usage error.
        fn screenshot(
            &self,
            _whole_book: bool,
            _into: Option<&std::path::Path>,
            _clipboard: bool,
        ) -> Result<(String, std::path::PathBuf), Fault> {
            Err(Fault::new(crate::cli::EXIT_ERROR, "a test has nothing on screen".to_string()))
        }
    }

    #[test]
    fn ruler_requires_live_chart_and_validates_before_changing_it() {
        let store = seeded();
        let invoke = |tail: &[&str], live: Option<&dyn Live>| {
            let args = ["omacharts", "chart", "measure"]
                .into_iter()
                .chain(tail.iter().copied())
                .map(str::to_string)
                .collect::<Vec<_>>();
            dispatch(&args, &store, live, &super::super::Here)
        };
        let valid = ["--from", "100,100", "--to", "200,110", "--json"];
        assert_eq!(invoke(&valid, None).code, crate::cli::EXIT_NO_WINDOW);
        let result = invoke(&valid, Some(&NoWindow));
        assert_eq!(result.code, 0, "{}", result.err);
        let value: Value = serde_json::from_str(&result.out).unwrap();
        assert_eq!(value["measurement"]["price_change"], 10.0);
        assert_eq!(value["measurement"]["percent_change"], 10.0);
        assert_eq!(value["measurement"]["elapsed_seconds"], 100);
        assert!(value["chart"].as_str().unwrap().contains("pos:0"));
        let timed = invoke(&["--from", "2026-09-01T09:30,100", "--to", "2026-09-01T10:30,110", "--json"], Some(&NoWindow));
        assert_eq!(timed.code, 0, "{}", timed.err);
        let timed: Value = serde_json::from_str(&timed.out).unwrap();
        let expected = chrono::DateTime::parse_from_rfc3339("2026-09-01T13:30:00Z").unwrap().timestamp();
        assert_eq!(timed["measurement"]["from"]["ts"], expected, "read the anchors in the focused chart's clock");
        assert_eq!(timed["measurement"]["elapsed_seconds"], 3600);
        for bad in [
            vec![],
            vec!["--from", "100,100"],
            vec!["--from", "100,NaN", "--to", "200,110"],
            vec!["--from", "9223372036854775807,100", "--to", "200,110"],
            vec!["--clear", "--from", "100,100", "--to", "200,110"],
        ] {
            assert_eq!(invoke(&bad, Some(&NoWindow)).code, crate::cli::EXIT_USAGE);
        }
        assert_eq!(invoke(&["--clear"], Some(&NoWindow)).code, 0);
    }

    #[test]
    fn a_zoom_needs_a_window_and_a_whole_box_or_back_alone() {
        let store = seeded();
        let invoke = |tail: &[&str], live: Option<&dyn Live>| {
            let args = ["omacharts", "chart", "zoom"]
                .into_iter()
                .chain(tail.iter().copied())
                .map(str::to_string)
                .collect::<Vec<_>>();
            dispatch(&args, &store, live, &super::super::Here)
        };
        let boxed = ["--from", "2026-09-01", "--to", "2026-09-19", "--low", "180", "--high", "195.5", "--json"];
        assert_eq!(invoke(&boxed, None).code, crate::cli::EXIT_NO_WINDOW);
        assert_eq!(invoke(&["back"], None).code, crate::cli::EXIT_NO_WINDOW);

        let result = invoke(&boxed, Some(&NoWindow));
        assert_eq!(result.code, 0, "{}", result.err);
        let value: Value = serde_json::from_str(&result.out).unwrap();
        let midnight = chrono::DateTime::parse_from_rfc3339("2026-09-01T04:00:00Z").unwrap().timestamp();
        assert_eq!(value["from"], midnight, "read in the focused chart's clock");
        assert_eq!((value["low"].as_f64(), value["high"].as_f64()), (Some(180.0), Some(195.5)));
        assert_eq!(value["changed"], true);

        let text = invoke(&boxed[..8], Some(&NoWindow));
        assert_eq!(text.out.trim(), "zoomed pos:0 SPY 1D in Main to 2026-09-01 to 2026-09-19, prices 180 to 195.5");
        // Time alone leaves the scale as it is.
        assert_eq!(invoke(&boxed[..4], Some(&NoWindow)).code, 0);

        let back = invoke(&["back"], Some(&NoWindow));
        assert_eq!(back.code, 0, "{}", back.err);
        assert_eq!(back.out.trim(), "no zoom to go back from on pos:0 SPY 1D in Main");

        for bad in [
            vec![],
            vec!["--from", "2026-09-01"],
            vec!["--from", "2026-09-01", "--to", "2026-09-19", "--low", "180"],
            vec!["--from", "2026-09-01", "--to", "2026-09-19", "--low", "195", "--high", "180"],
            vec!["--from", "2026-09-01", "--to", "2026-09-19", "--low", "NaN", "--high", "180"],
            vec!["--from", "soon", "--to", "2026-09-19"],
            vec!["back", "--from", "2026-09-01"],
            vec!["forward"],
        ] {
            assert_eq!(invoke(&bad, Some(&NoWindow)).code, crate::cli::EXIT_USAGE, "{bad:?}");
        }
    }

    /// A market profile is expanded and collapsed at a moment inside it,
    /// on the chart on screen.
    #[test]
    fn a_market_profile_is_expanded_and_collapsed_from_a_terminal() {
        let store = seeded();
        let invoke = |tail: &str, live: Option<&dyn Live>| {
            let args: Vec<String> = ["omacharts", "chart", "profile"]
                .into_iter()
                .map(str::to_string)
                .chain(tail.split_whitespace().map(str::to_string))
                .collect();
            dispatch(&args, &store, live, &super::super::Here)
        };
        for (action, said) in [
            ("expand", "expanded the market profile"),
            ("collapse", "collapsed the market profile"),
        ] {
            let out = invoke(
                &format!("{action} --at 2026-09-01T10:00 --json"),
                Some(&NoWindow),
            );
            assert_eq!(out.code, 0, "{}", out.err);
            let value: Value = serde_json::from_str(&out.out).unwrap();
            assert_eq!(value["action"], action);
            let plain = invoke(&format!("{action} --at 2026-09-01T10:00"), Some(&NoWindow));
            assert!(plain.out.starts_with(said), "{}", plain.out);
            assert_eq!(
                invoke(&format!("{action} --at 2026-09-01"), None).code,
                crate::cli::EXIT_NO_WINDOW
            );
            assert_eq!(
                invoke(action, Some(&NoWindow)).code,
                crate::cli::EXIT_USAGE,
                "which one, with --at"
            );
        }
        assert_eq!(
            invoke("unfold --at 2026-09-01", Some(&NoWindow)).code,
            crate::cli::EXIT_USAGE
        );
    }

    #[test]
    fn a_profile_lists_its_rows_and_nodes_on_request() {
        let store = seeded();
        let invoke = |tail: &str| {
            let args: Vec<String> = ["omacharts", "chart", "profile", "list"]
                .into_iter()
                .map(str::to_string)
                .chain(tail.split_whitespace().map(str::to_string))
                .collect();
            dispatch(&args, &store, Some(&NoWindow), &super::super::Here)
        };
        let plain: Value = serde_json::from_str(&invoke("--json").out).unwrap();
        let first = &plain["profiles"][1];
        assert!(first.get("rows").is_none() && first.get("hvn").is_none(), "the default stays as it was: {first}");

        let full = invoke("--last --rows --nodes --json");
        assert_eq!(full.code, 0, "{}", full.err);
        let full: Value = serde_json::from_str(&full.out).unwrap();
        let profiles = full["profiles"].as_array().unwrap();
        assert_eq!(profiles.len(), 1, "--last keeps only the newest");
        let profile = &profiles[0];
        assert_eq!(profile["rows"].as_array().unwrap().len(), 20, "the rows the study was set to");
        assert_eq!(profile["rows"][0][0], 99.0, "a row is named by its low");
        assert_eq!(profile["row_height"], 0.3);
        let hvn: Vec<f64> = profile["hvn"].as_array().unwrap().iter().map(|n| n["price"].as_f64().unwrap()).collect();
        assert_eq!(hvn.len(), 2, "two shelves: {profile}");
        assert!(hvn[0] < 100.0 && hvn[1] >= 104.0, "{hvn:?}");
        assert_eq!(profile["hvn"][0]["strength"], 1.0, "the bigger shelf is the point of control's");
        let lvn = profile["lvn"].as_array().unwrap();
        assert_eq!(lvn.len(), 1);
        let valley = lvn[0]["price"].as_f64().unwrap();
        assert!(valley > 100.0 && valley < 104.0, "{valley}");

        let text = invoke("--last --nodes");
        assert_eq!(text.code, 0, "{}", text.err);
        let lines: Vec<&str> = text.out.lines().collect();
        assert_eq!(lines.len(), 4, "{}", text.out);
        assert!(lines[2].trim_start().starts_with("hvn 99"), "{}", text.out);
        assert!(lines[3].trim_start().starts_with("lvn 10"), "{}", text.out);
        let flat = invoke("--nodes");
        assert!(flat.out.contains("hvn none"), "a flat profile has no nodes: {}", flat.out);

        let rows = invoke("--last --rows");
        assert!(rows.out.contains("rows of 0.3, price volume:\n   99 "), "{}", rows.out);
    }

    /// Every example in the table is a command that runs.
    ///
    /// Examples are what an agent copies, so one that cannot be parsed is
    /// worse than no example at all — it is an instruction to try something
    /// that can only fail. A sibling test checks each example names its own
    /// command; this one runs it, which is the only way to catch an argument
    /// the table describes and the arm never reads.
    ///
    /// Against a seeded store with a window standing in, so the implicit
    /// "the chart I am looking at" resolves instead of refusing. A usage error
    /// is the failure: anything else is this store not happening to hold what
    /// the example names, which is not what is being tested.
    #[test]
    fn every_example_in_the_table_is_a_command_that_runs() {
        // `plugin install` and `uninstall` write under the caller's home, and
        // `skill install` is pointed into it below.
        let home = ScratchHome::new();
        for noun in super::super::spec::SURFACE {
            for verb in noun.verbs {
                // The one example that would go to the network. Its shape is
                // covered by `the_bar_widgets_own_command_still_means_what_it_did`.
                if (noun.name, verb.name) == ("watchlist", "feed") {
                    continue;
                }
                let store = seeded();
                let mut args: Vec<String> =
                    verb.example.split_whitespace().map(String::from).collect();
                // A verb that writes outside the database is told where to
                // write. `skill install` is the case: running the tests must
                // not install a skill into the configuration of whoever is
                // running them, and the example is run rather than skipped
                // because what this test is for — an argument the table
                // describes and the arm never reads — is exactly as worth
                // catching there as anywhere else.
                // Only `skill`'s `--to` is a place on disk; a drawing's
                // `--to` is the other end of a line.
                if noun.name == "skill" && verb.flags.iter().any(|flag| flag.long == "to") {
                    args.push("--to".to_string());
                    args.push(home.0.join("skills").join(verb.name).to_string_lossy().into_owned());
                }
                let outcome = dispatch(&args, &store, Some(&NoWindow), &home);
                assert_ne!(
                    outcome.code,
                    super::super::EXIT_USAGE,
                    "{:?} is not a command this parser accepts: {}",
                    verb.example,
                    outcome.err
                );
            }
        }
    }

    /// A volume profile drawing takes the study's own properties from a
    /// command, as its properties dialog gives them.
    #[test]
    fn a_profile_drawing_is_set_up_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let out = run(
            "chart drawing add profile --book Macro --from 2026-10-14,1 --to 2026-10-21,1 \
             --profile-style outline --align right --poc-color amber --value-area 0.6",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let profile = &listed["drawings"][0]["style"]["profile"];
        assert_eq!(profile["style"], "outline");
        assert_eq!(profile["align"], "right");
        assert_eq!(profile["poc_color"], "amber");
        assert_eq!(profile["value_area"], 0.6);
        assert!((profile["transparency"].as_f64().unwrap() - 0.7).abs() < 1e-9, "as it always looked: {profile}");
        assert_eq!(profile["highlight_value_area"], true);
        assert!(profile["value_area_color"].is_null(), "{profile}");

        let out = run(
            "chart drawing add profile --book Macro --from 2026-10-14,1 --to 2026-10-21,1 \
             --transparency 0 --highlight-value-area off --value-area-color ink",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let profile = &listed["drawings"][1]["style"]["profile"];
        assert_eq!(profile["transparency"], 0.0, "0 is its background solid: {profile}");
        assert_eq!(profile["highlight_value_area"], false);
        assert_eq!(profile["value_area_color"], "ink");

        let bad = run("chart drawing add profile --book Macro --from 2026-10-14,1 --to 2026-10-21,1 --align up", &store);
        assert_eq!(bad.code, crate::cli::EXIT_USAGE, "{}", bad.err);
        let configured = run("chart drawing configure profile --config 2 --profile-style outline", &store);
        assert_eq!(configured.code, 0, "{}", configured.err);
    }

    /// Each part of a profile is made more or less transparent on its own by
    /// a flag named as its row is, on a volume profile study, a market
    /// profile and a drawing alike, and `default` sets it following the
    /// rows' again, or a market profile's outline its own.
    #[test]
    fn a_profiles_parts_are_made_transparent_one_by_one() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        run("chart indicator add volume_profile --book Macro", &store);
        run("chart indicator add market_profile --book Macro", &store);
        let params = |store: &Store, at: usize| {
            let listed = run("chart indicator list --book Macro --json", store);
            let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
            parsed["indicators"][at]["params"].clone()
        };
        let near = |value: &serde_json::Value, want: f64| (value.as_f64().unwrap_or(f64::NAN) - want).abs() < 1e-9;
        let parts = ["value_area_alpha", "outside_alpha", "outline_alpha", "poc_alpha"];
        for at in [0, 1] {
            let stored = params(&store, at);
            assert!(parts.iter().all(|part| stored.get(part).is_none()), "unset, and not written: {stored}");
        }

        let all = "--value-area-transparency 0.2 --outside-transparency 0.9 --poc-transparency 0.5";
        let out = run(&format!("chart indicator set volume_profile --book Macro {all} --outline-transparency 0.4"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let stored = params(&store, 0);
        for (part, want) in parts.iter().zip([0.8, 0.1, 0.6, 0.5]) {
            assert!(near(&stored[part], want), "{part}: {stored}");
        }
        let out = run("chart indicator set volume_profile --book Macro --outside-transparency default", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let stored = params(&store, 0);
        assert!(stored["outside_alpha"].is_null(), "following the rows again: {stored}");
        assert!(near(&stored["value_area_alpha"], 0.8), "the rest kept: {stored}");

        let out = run(&format!("chart indicator set market_profile --book Macro {all} --transparency 0.3 --last-only on"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let stored = params(&store, 1);
        assert!(near(&stored["alpha"], 0.7), "{stored}");
        assert_eq!(stored["last_only"], true, "{stored}");
        for (part, want) in parts.iter().zip([0.8, 0.1, f64::NAN, 0.5]) {
            assert!(want.is_nan() || near(&stored[part], want), "{part}: {stored}");
        }
        let out = run(
            "chart indicator set market_profile --book Macro --outline on --outline-transparency 0.4 --outline-width 2 --outline-style dashed --poc-width 3 --poc-style dotted",
            &store,
        );
        assert_eq!(out.code, 0, "a market profile's outline and point of control, as a volume profile's: {}", out.err);
        let stored = params(&store, 1);
        assert!(near(&stored["outline_alpha"], 0.6), "{stored}");
        assert_eq!(stored["outline"], true, "{stored}");
        assert!(stored["outline_style"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("dashed")), "{stored}");
        assert!(stored["poc_style"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("dotted")), "{stored}");
        assert!(near(&stored["outline_width"], 2.0) && near(&stored["poc_width"], 3.0), "{stored}");
        let out = run("chart indicator set market_profile --book Macro --poc-transparency 2", &store);
        assert_eq!(out.code, crate::cli::EXIT_USAGE, "{}", out.err);

        let span = "--book Macro --from 2026-10-14,1 --to 2026-10-21,1";
        let out = run(&format!("chart drawing add profile {span} {all} --outline-transparency 0.4"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let profile = &listed["drawings"][0]["style"]["profile"];
        for (key, want) in [
            ("value_area_transparency", 0.2),
            ("outside_transparency", 0.9),
            ("outline_transparency", 0.4),
            ("poc_transparency", 0.5),
        ] {
            assert!(near(&profile[key], want), "{key}: {profile}");
        }
        let id = listed["drawings"][0]["id"].as_i64().unwrap();
        let out = run(&format!("chart drawing set --book Macro --id {id} --poc-transparency default"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let profile = &listed["drawings"][0]["style"]["profile"];
        let designed = 1.0 - omacharts_engine::drawings::PROFILE_POC_ALPHA;
        assert!(near(&profile["poc_transparency"], designed), "its own again: {profile}");
    }

    /// A volume profile drawing measures, colours and reaches as the study
    /// does, set by the study's own flags and read back by its own names;
    /// and the study's names for its outline are the drawing's own.
    #[test]
    fn a_profile_drawing_measures_a_delta_by_the_studys_flags() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let span = "--book Macro --from 2026-10-14,1 --to 2026-10-21,1";
        let plain = run(&format!("chart drawing add profile {span}"), &store);
        assert_eq!(plain.code, 0, "{}", plain.err);
        let out = run(
            &format!(
                "chart drawing add profile {span} --profile-method delta --colouring theme-soft --profile-width 0.4 \
                 --outline on --outline-color amber --outline-width 2 --outline-style dashed"
            ),
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let first = &listed["drawings"][0]["style"]["profile"];
        assert_eq!(first["method"], "total", "as it always was: {first}");
        assert!(first["colouring"].is_null(), "{first}");
        assert_eq!(first["width"], 1.0, "the whole span: {first}");
        let style = &listed["drawings"][1]["style"];
        assert_eq!(style["profile"]["method"], "delta");
        assert_eq!(style["profile"]["colouring"], "theme-soft");
        assert_eq!(style["profile"]["width"], 0.4);
        assert_eq!(style["border"], true);
        assert_eq!(style["color"], "amber", "{style}");
        assert_eq!(style["width"], 2.0);
        assert_eq!(style["line_style"], "dashed");

        let id = listed["drawings"][1]["id"].as_i64().unwrap();
        let mono = run(&format!("chart drawing set --book Macro --id {id} --colouring monochrome"), &store);
        assert_eq!(mono.code, 0, "{}", mono.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        assert_eq!(listed["drawings"][1]["style"]["profile"]["colouring"], "theme-mono", "Monochrome, as a study's");
        let set = run(&format!("chart drawing set --book Macro --id {id} --profile-method total --colouring default"), &store);
        assert_eq!(set.code, 0, "{}", set.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        assert_eq!(listed["drawings"][1]["style"]["profile"]["method"], "total");
        assert!(listed["drawings"][1]["style"]["profile"]["colouring"].is_null());

        let configured = run("chart drawing configure profile --config 3 --profile-method delta --profile-width 0.5", &store);
        assert_eq!(configured.code, 0, "{}", configured.err);
        let configs = run("chart drawing configs profile", &store);
        assert!(configs.out.contains("delta") && configs.out.contains("50% wide"), "{}", configs.out);

        for bad in [
            "profile --profile-method both",
            "profile --colouring vivid",
            "profile --profile-width 2",
            "profile --outline-color amber --color ink",
            "rect --profile-method delta",
            "line --colouring theme",
            "rect --outline-width 2",
        ] {
            let out = run(&format!("chart drawing add {bad} {span}"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad} was taken: {}", out.out);
        }
    }

    /// A line's, a box's and an ellipse's pattern, a box taken by its edge
    /// alone, and a profile drawing's outline and point of control patterns
    /// are set from a command, read back, and refused on what has none.
    #[test]
    fn line_styles_and_select_by_border_are_set_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let add = |words: &str| {
            let out = run(&format!("chart drawing add {words} --book Macro --from 2026-10-01,100 --to 2026-10-14,200"), &store);
            assert_eq!(out.code, 0, "{words}: {}", out.err);
        };
        add("line --line-style dashed");
        add("rect --border off --line-style dotted --select-by-border on");
        add("ellipse --line-style dashed");
        add("profile --line-style dotted --poc-style dashed");
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let style = |n: usize| listed["drawings"][n]["style"].clone();
        assert_eq!(style(0)["line_style"], "dashed");
        assert_eq!(style(0)["select_by_border"], false, "off unless set");
        assert_eq!(style(1)["line_style"], "dotted");
        assert_eq!(style(1)["border"], false);
        assert_eq!(style(1)["select_by_border"], true);
        assert_eq!(style(2)["line_style"], "dashed");
        assert_eq!(style(3)["line_style"], "dotted");
        assert_eq!(style(3)["profile"]["poc_style"], "dashed");

        let id = listed["drawings"][1]["id"].as_i64().unwrap();
        let set = run(&format!("chart drawing set --book Macro --id {id} --select-by-border off --line-style solid"), &store);
        assert_eq!(set.code, 0, "{}", set.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        assert_eq!(listed["drawings"][1]["style"]["select_by_border"], false);
        assert_eq!(listed["drawings"][1]["style"]["line_style"], "solid");

        for bad in [
            "text --line-style dashed",
            "line --select-by-border on",
            "rect --poc-style dotted",
            "line --line-style wavy",
        ] {
            let out = run(&format!("chart drawing add {bad} --book Macro --from 2026-10-01,100 --to 2026-10-14,200"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad} was taken: {}", out.out);
        }

        let configured = run("chart drawing configure rect --config 4 --select-by-border on --line-style dashed", &store);
        assert_eq!(configured.code, 0, "{}", configured.err);
        let configs = run("chart drawing configs rect", &store);
        assert!(configs.out.contains("selected by its border"), "{}", configs.out);
    }

    /// A volume profile's outline and point of control patterns and its
    /// transparency, and the MACD's signal and the stochastic's %D patterns,
    /// are set from a command, and refused by every other indicator.
    #[test]
    fn indicator_line_styles_and_a_profile_s_transparency_are_set_from_a_command() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        for kind in ["volume_profile", "macd", "stochastic", "rsi", "session_times"] {
            let out = run(&format!("chart indicator add {kind} --book Macro"), &store);
            assert_eq!(out.code, 0, "{kind}: {}", out.err);
        }
        for words in [
            "volume_profile --outline-style dotted --poc-style dashed --transparency 0.3",
            "volume_profile --highlight-value-area off --value-area-color Neutral",
            "macd --signal-style dashed",
            "stochastic --d-style dotted",
        ] {
            let out = run(&format!("chart indicator set {words} --book Macro"), &store);
            assert_eq!(out.code, 0, "{words}: {}", out.err);
        }
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        let params = |n: usize| listed["indicators"][n]["params"].clone();
        assert_eq!(params(0)["outline_style"], "dotted");
        assert_eq!(params(0)["poc_style"], "dashed");
        // 0.3 of the chart showing through is 0.7 of the colour, solid at 0.
        assert!((params(0)["alpha"].as_f64().unwrap() - 0.7).abs() < 1e-9, "{}", params(0));
        assert_eq!(params(0)["opacity"], 1.0, "no older fade is kept: {}", params(0));
        assert_eq!(params(0)["highlight"], false);
        assert_eq!(params(0)["value_area_color"]["name"], "Neutral", "{}", params(0));
        let out = run("chart indicator set volume_profile --value-area-color none --book Macro", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert!(listed["indicators"][0]["params"]["value_area_color"].is_null(), "{}", listed["indicators"][0]);
        assert_eq!(params(1)["signal_style"], "dashed");
        assert_eq!(params(2)["d_style"], "dotted");

        for bad in [
            "rsi --signal-style dashed",
            "rsi --d-style dashed",
            "macd --outline-style dotted",
            "session_times --transparency 0.5",
            "volume_profile --transparency 1.5",
            "rsi --highlight-value-area off",
            "volume_profile --highlight-value-area maybe",
            "rsi --value-area-color Blue",
            "volume_profile --value-area-color nonsense",
            "macd --signal-style wavy",
        ] {
            let out = run(&format!("chart indicator set {bad} --book Macro"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad} was taken: {}", out.out);
        }
    }

    /// Every study colour's transparency is set from a command beside it:
    /// a line's on --transparency, a second line's, a band's edges' and
    /// each direction of volume's on their own, `default` hands each back,
    /// and an indicator without that colour refuses it.
    #[test]
    fn every_study_colour_takes_its_transparency_from_a_command() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        for kind in ["sma", "macd", "stochastic", "bollinger", "volume"] {
            let out = run(&format!("chart indicator add {kind} --book Macro"), &store);
            assert_eq!(out.code, 0, "{kind}: {}", out.err);
        }
        for words in [
            "sma --transparency 0.25",
            "macd --transparency 0.5 --signal-transparency 0.75",
            "stochastic --d-transparency 0.4",
            "bollinger --band-transparency 0.6",
            "volume --up-transparency 0.1 --down-transparency 0.3",
        ] {
            let out = run(&format!("chart indicator set {words} --book Macro"), &store);
            assert_eq!(out.code, 0, "{words}: {}", out.err);
        }
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        let near = |value: &Value, want: f64| value.as_f64().is_some_and(|v| (v - want).abs() < 1e-9);
        let of = |n: usize| listed["indicators"][n].clone();
        assert!(near(&of(0)["alpha"], 0.75), "{}", of(0));
        assert!(near(&of(1)["alpha"], 0.5), "{}", of(1));
        assert!(near(&of(1)["params"]["signal_alpha"], 0.25), "{}", of(1));
        assert!(near(&of(2)["params"]["d_alpha"], 0.6), "{}", of(2));
        assert!(near(&of(3)["params"]["bands"][0]["line_alpha"], 0.4), "{}", of(3));
        assert!(near(&of(4)["params"]["up_alpha"], 0.9), "{}", of(4));
        assert!(near(&of(4)["params"]["down_alpha"], 0.7), "{}", of(4));

        // `default` follows the line again, and --opacity is both bars'.
        for words in ["macd --signal-transparency default", "volume --opacity 0.5"] {
            let out = run(&format!("chart indicator set {words} --book Macro"), &store);
            assert_eq!(out.code, 0, "{words}: {}", out.err);
        }
        let listed = json_of(&run("chart indicator list --book Macro --json", &store));
        assert!(listed["indicators"][1]["params"]["signal_alpha"].is_null(), "{}", listed["indicators"][1]);
        let volume = &listed["indicators"][4]["params"];
        assert!(volume["up_alpha"].is_null() && volume["down_alpha"].is_null(), "{volume}");
        assert_eq!(volume["opacity"], 0.5);

        for bad in [
            "sma --signal-transparency 0.5",
            "sma --d-transparency 0.5",
            "sma --band-transparency 0.5",
            "sma --up-transparency 0.5",
            "volume --transparency 0.5",
            "sma --transparency 1.5",
            "macd --signal-transparency -1",
        ] {
            let out = run(&format!("chart indicator set {bad} --book Macro"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad} was taken: {}", out.out);
        }
    }

    /// A drawing's colour, its words, an anchored VWAP band's edges and a
    /// retracement level each take a transparency from a command, on a
    /// configuration as on one drawing; the JSON says each as drawn, and
    /// `default` hands back the kind's own.
    #[test]
    fn every_drawing_colour_takes_its_transparency_from_a_command() {
        let store = bare();
        run("chartbook create Macro --switch", &store);
        let near = |value: &Value, want: f64| value.as_f64().is_some_and(|v| (v - want).abs() < 1e-9);
        let span = "--from 2026-09-01,180 --to 2026-09-19,192";
        let added = |kind: &str| {
            let out = run(&format!("chart drawing add {kind} {span} --book Macro"), &store);
            assert_eq!(out.code, 0, "{kind}: {}", out.err);
            let listed = json_of(&run("chart drawing list --book Macro --json", &store));
            listed["drawings"].as_array().unwrap().iter().filter_map(|d| d["id"].as_u64()).max().expect("an id")
        };
        let style = |id: u64| {
            let listed = json_of(&run("chart drawing list --book Macro --json", &store));
            let drawing = listed["drawings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["id"].as_u64() == Some(id))
                .cloned()
                .expect("the drawing");
            drawing["style"].clone()
        };
        let set = |words: String| {
            let out = run(&format!("chart drawing set --book Macro {words}"), &store);
            assert_eq!(out.code, 0, "{words}: {}", out.err);
        };

        let rect = added("rect");
        assert!(near(&style(rect)["color_transparency"], 0.65), "a box's edge as it always looked: {}", style(rect));
        set(format!("--id {rect} --color-transparency 0.2 --text-transparency 0.5"));
        assert!(near(&style(rect)["color_transparency"], 0.2), "{}", style(rect));
        assert!(near(&style(rect)["text_transparency"], 0.5), "{}", style(rect));
        set(format!("--id {rect} --color-transparency default"));
        assert!(near(&style(rect)["color_transparency"], 0.65), "its own again: {}", style(rect));

        let vwap = added("vwap");
        set(format!("--id {vwap} --band 2 --band-transparency 0.4"));
        let bands = style(vwap)["vwap"]["bands"].clone();
        assert!(near(&bands[1]["transparency"], 0.4), "{bands}");
        assert!(near(&bands[0]["transparency"], 0.0), "only the band named: {bands}");

        let fib = added("fib");
        assert!(near(&style(fib)["fib"]["levels"][0]["transparency"], 0.3), "{}", style(fib));
        set(format!("--id {fib} --level 0.618 --level-transparency 0"));
        let levels = style(fib)["fib"]["levels"].clone();
        let at = |ratio: f64| levels.as_array().unwrap().iter().find(|l| near(&l["level"], ratio)).cloned().unwrap();
        assert!(near(&at(0.618)["transparency"], 0.0), "{levels}");
        assert!(near(&at(0.5)["transparency"], 0.3), "{levels}");

        // A configuration carries them as one drawing does.
        let out = run("chart drawing configure line --config 3 --color-transparency 0.5 --json", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(near(&json_of(&out)["style"]["color_transparency"], 0.5), "{}", out.out);
        let line = added("line --config 3");
        assert!(near(&style(line)["color_transparency"], 0.5), "a drawing follows it: {}", style(line));

        for bad in [
            format!("--id {rect} --color-transparency 2"),
            format!("--id {rect} --band-transparency 0.5"),
            format!("--id {rect} --level-transparency 0.5"),
        ] {
            let out = run(&format!("chart drawing set --book Macro {bad}"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad} was taken: {}", out.out);
        }
    }

    /// A risk/reward is an entry, a stop and a target, the target where an
    /// initial R:R or a price puts it; once drawn each moves on its own.
    /// What 1R is worth to it, how its P&L is written and its two colours
    /// are set from a command as its properties set them, on a drawing and
    /// on a configuration, and refused on any other kind.
    #[test]
    fn a_risk_reward_is_set_up_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let out = run("chart drawing add rr --book Macro --from 2026-10-01,100 --to 2026-10-14,95", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("rr  2026-10-01 100.00 → 2026-10-14 95.00  configuration 1"), "{}", out.out);
        let first = || json_of(&run("chart drawing list --book Macro --json", &store))["drawings"][0].clone();
        let drawing = first();
        assert_eq!(drawing["kind"], "rr");
        assert_eq!(drawing["position"], json!({"side": "long", "entry": 100.0, "stop": 95.0, "target": 110.0, "ratio": "2:1"}));
        let look = &drawing["style"]["rr"];
        assert_eq!(look["ratio"], "2:1", "the reward first");
        assert_eq!((&look["r_amount"], &look["pnl"]), (&serde_json::Value::Null, &serde_json::Value::Null), "Preferences' until said");
        assert_eq!((&look["reward_color"], &look["risk_color"]), (&json!("up"), &json!("down")));
        let id = drawing["id"].as_i64().unwrap();
        let set = |flags: &str| run(&format!("chart drawing set --book Macro --id {id} {flags}"), &store);

        // Another configuration's look, and the same prices: it is drawn.
        assert_eq!(set("--config 2").code, 0);
        assert_eq!(first()["style"]["rr"]["ratio"], "4:2");
        assert_eq!(first()["position"]["target"], 110.0);

        // Its own value of 1R and way of writing P&L.
        let out = set("--r-amount 250 --pnl r --reward-color teal --risk-transparency 0.5");
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("4:2, 1R = 250, P&L r, reward teal, risk down"), "{}", out.out);
        let drawing = first();
        let look = &drawing["style"]["rr"];
        assert_eq!((&look["r_amount"], &look["pnl"]), (&json!(250.0), &json!("r")));
        assert_eq!((&look["reward_color"], &look["risk_transparency"]), (&json!("teal"), &json!(0.5)));
        assert_eq!(drawing["position"]["target"], 110.0);
        assert_eq!(drawing["config"], serde_json::Value::Null, "a look of its own");
        for (flag, shown) in [("hidden", json!("hidden")), ("money", json!("money")), ("default", serde_json::Value::Null)] {
            assert_eq!(set(&format!("--pnl {flag}")).code, 0);
            assert_eq!(first()["style"]["rr"]["pnl"], shown, "--pnl {flag}");
        }
        assert_eq!(set("--r-amount settings").code, 0);
        assert_eq!(first()["style"]["rr"]["r_amount"], serde_json::Value::Null);

        // The target and the entry move on their own, and the ratio is what
        // they make; a side mirrors the stop and the target.
        assert_eq!(set("--target 120").code, 0);
        assert_eq!(first()["position"]["ratio"], "4:1");
        assert_eq!(set("--from 2026-10-01,105").code, 0);
        assert_eq!(first()["position"], json!({"side": "long", "entry": 105.0, "stop": 95.0, "target": 120.0, "ratio": "1.5:1"}));
        assert_eq!(set("--from 2026-10-01,100").code, 0);
        assert_eq!(set("--side short").code, 0);
        assert_eq!(first()["position"], json!({"side": "short", "entry": 100.0, "stop": 105.0, "target": 80.0, "ratio": "4:1"}));
        assert_eq!(set("--to 2026-10-20,104 --color amber --line-style dashed --width 2").code, 0);
        assert_eq!(first()["position"]["stop"], 104.0);
        assert_eq!(first()["style"]["line_style"], "dashed");

        // A short straight from the anchors, with its target given.
        let short = run("chart drawing add rr --book Macro --from 2026-10-01,50 --to 2026-10-14,52 --target 45", &store);
        assert_eq!(short.code, 0, "{}", short.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let short = listed["drawings"].as_array().unwrap().iter().find(|d| d["from"]["price"] == 50.0).unwrap().clone();
        assert_eq!(short["position"], json!({"side": "short", "entry": 50.0, "stop": 52.0, "target": 45.0, "ratio": "2.5:1"}));
        assert_eq!(short["style"]["rr"]["ratio"], "2:1", "its look's as it was");
        // And one put down at an R:R of its own.
        let wide = run("chart drawing add rr --book Macro --from 2026-10-01,30 --to 2026-10-14,28 --ratio 3:1 --json", &store);
        assert_eq!(wide.code, 0, "{}", wide.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let wide = listed["drawings"].as_array().unwrap().iter().find(|d| d["from"]["price"] == 30.0).unwrap().clone();
        assert_eq!(wide["position"]["target"], 36.0);
        assert_eq!(wide["style"]["rr"]["ratio"], "3:1");

        for bad in [
            "--target 110",
            "--ratio 2:1",
            "--side sideways",
            "--from 2026-10-01,70",
            "--r-amount -5",
            "--r-amount nothing",
            "--pnl loud",
            "--to 2026-10-20,100",
            "--text hello",
            "--levels 0.5",
        ] {
            let out = set(bad);
            assert_eq!(out.code, EXIT_USAGE, "{bad}: {}", out.out);
        }
        let no_stop = run("chart drawing add rr --book Macro --from 2026-10-01,100 --to 2026-10-14,100", &store);
        assert_eq!(no_stop.code, EXIT_USAGE, "{}", no_stop.out);
        for flags in ["--ratio 2:1", "--pnl hidden", "--target 300", "--side long", "--reward-color teal"] {
            let other = run(&format!("chart drawing add line --book Macro --from 2026-10-01,100 --to 2026-10-14,200 {flags}"), &store);
            assert_eq!(other.code, EXIT_USAGE, "{flags}: {}", other.out);
            assert!(other.err.contains("risk/reward"), "{}", other.err);
        }

        let both = run("chart drawing add rr --book Macro --from 2026-10-01,30 --to 2026-10-14,28 --ratio 3:1 --target 40", &store);
        assert_eq!(both.code, EXIT_USAGE, "{}", both.out);
        for bad in ["3", "3:0", "a:1", "3:1:1", "-2:1"] {
            let out = run(&format!("chart drawing add rr --book Macro --from 2026-10-01,30 --to 2026-10-14,28 --ratio {bad}"), &store);
            assert_eq!(out.code, EXIT_USAGE, "--ratio {bad}: {}", out.out);
        }

        // The nine: one look, the initial R:R doubling; one of them set.
        let configs = run("chart drawing configs rr", &store);
        assert_eq!(configs.code, 0, "{}", configs.err);
        assert!(configs.out.contains("2:1") && configs.out.contains("512:256"), "{}", configs.out);
        let out = run("chart drawing configure rr --config 3 --ratio 5:1 --pnl hidden --r-amount 100", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let third = store.drawing_configurations().of(omacharts_engine::DrawingKind::RiskReward, 3).risk_reward.clone();
        assert_eq!((third.risk, third.reward, third.r_amount), (1.0, 5.0, Some(100.0)));
        assert_eq!(third.pnl, Some(omacharts_engine::drawings::PnlDisplay::Hidden));
        let out = run("chart drawing configure rr --config 3 --target 5", &store);
        assert_eq!(out.code, EXIT_USAGE, "{}", out.out);
    }

    /// A risk/reward writes money and R as the rest of the app writes
    /// them: the engine's two formatters and the app's give the same words.
    #[test]
    fn a_risk_reward_writes_money_and_r_as_the_app_does() {
        use crate::trading::chart_pnl;
        use omacharts_engine::risk_reward::{money_text, r_text};
        for value in [0.0, 125.0, -3.94, 1250.5, -100_000.0, 0.004, -0.006, 0.125, 62.5, 15_349.999] {
            for currency in [None, Some("USD"), Some("EUR")] {
                assert_eq!(money_text(value, currency), crate::trading::pnl_text(value, currency), "{value} {currency:?}");
            }
            for r in [500.0, 250.0, 33.0] {
                assert_eq!(r_text(value, r), chart_pnl::r_text(value, r), "{value} over {r}");
            }
        }
        assert_eq!(omacharts_engine::risk_reward::DEFAULT_R_AMOUNT, chart_pnl::DEFAULT_R);
        for display in chart_pnl::Display::ALL {
            let ours = omacharts_engine::drawings::PnlDisplay::from_key(display.key()).expect("the same key");
            assert_eq!(ours.label(), display.label());
        }
    }

    /// A retracement spans two anchors, takes which levels it draws, each
    /// level's colour, thickness and pattern, and its labels from a command
    /// as its properties dialog gives them, and refuses what is not one of
    /// its seven levels.
    #[test]
    fn a_fib_retracement_is_set_up_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let out = run(
            "chart drawing add fib --book Macro --from 2026-10-01,100 --to 2026-10-14,200 --levels 0,0.382,0.5,0.618,1 --fib-labels off",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("fib  2026-10-01 100.00 → 2026-10-14 200.00"), "{}", out.out);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let drawing = &listed["drawings"][0];
        assert_eq!(drawing["kind"], "fib");
        let fib = &drawing["style"]["fib"];
        assert_eq!((&fib["fib_labels"], &fib["price_labels"]), (&json!(false), &json!(false)));
        let enabled: Vec<f64> = fib["levels"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|level| level["enabled"] == true)
            .map(|level| level["level"].as_f64().unwrap())
            .collect();
        assert_eq!(enabled, [0.0, 0.382, 0.5, 0.618, 1.0]);

        let id = drawing["id"].as_i64().unwrap();
        let set = run(
            &format!("chart drawing set --book Macro --id {id} --level 61.8 --level-color amber --level-width 2.5 --level-style dashed --price-labels on"),
            &store,
        );
        assert_eq!(set.code, 0, "{}", set.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let fib = &listed["drawings"][0]["style"]["fib"];
        let golden = &fib["levels"][4];
        assert_eq!(golden["level"], 0.618);
        assert_eq!(golden["color"], "amber");
        assert_eq!(golden["width"], 2.5);
        assert_eq!(golden["style"], "dashed");
        assert_eq!(fib["levels"][3]["color"], serde_json::Value::Null, "only the one level changed");
        assert!(listed["drawings"][0]["style"]["width"].is_null(), "the levels are no longer one thickness");
        assert_eq!((&fib["fib_labels"], &fib["price_labels"]), (&json!(false), &json!(true)), "one switch, not both");

        // Every level at once, and back to the drawing's colour.
        let all = run(&format!("chart drawing set --book Macro --id {id} --width 2 --level-color drawing"), &store);
        assert_eq!(all.code, 0, "{}", all.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let levels = listed["drawings"][0]["style"]["fib"]["levels"].as_array().unwrap().clone();
        assert!(levels.iter().all(|level| level["width"] == 2.0 && level["color"].is_null()), "{levels:?}");
        assert_eq!(listed["drawings"][0]["style"]["width"], 2.0, "the thickness the levels share");

        for bad in ["--levels 0.3", "--levels 1%", "--level 0.7 --level-width 2", "--level 0.5", "--fib-labels maybe", "--text hello", "--source close"] {
            let out = run(&format!("chart drawing add fib --book Macro --from 2026-10-01,100 --to 2026-10-14,200 {bad}"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad}: {}", out.err);
        }
        let other = run("chart drawing add line --book Macro --from 2026-10-01,100 --to 2026-10-14,200 --price-labels on", &store);
        assert_eq!(other.code, crate::cli::EXIT_USAGE, "a line has no level labels");
        let configured = run("chart drawing configure fib --config 3 --levels all --level 0 --level-style dotted", &store);
        assert_eq!(configured.code, 0, "{}", configured.err);
        let configs = run("chart drawing configs fib", &store);
        assert!(configs.out.contains("fib 1  ink, 1px, every level, ratio labels"), "{}", configs.out);
        assert!(configs.out.contains("fib 9  ink, 1px, levels 0% 38.2% 50% 61.8% 100%"), "{}", configs.out);
        let percents = run("chart drawing configure fib --config 5 --levels 0%,50%,61.8,100%", &store);
        assert_eq!(percents.code, 0, "{}", percents.err);
        let configs = run("chart drawing configs fib", &store);
        assert!(configs.out.contains("levels 0% 50% 61.8% 100%"), "{}", configs.out);
        assert!(configs.out.contains("fib 3  blue") && configs.out.contains("(edited)"), "{}", configs.out);
    }

    /// An anchored VWAP is one moment, and takes every property its dialog
    /// offers from a command: the study's, by the study's names.
    #[test]
    fn an_anchored_vwap_is_set_up_from_a_command() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let out = run(
            "chart drawing add avwap --book Macro --from 2026-10-14,0 --source close --style dashed --bands 3,1",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("avwap  from 2026-10-14"), "{}", out.out);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let drawing = &listed["drawings"][0];
        assert_eq!(drawing["kind"], "avwap");
        assert_eq!(drawing["from"]["ts"], drawing["to"]["ts"], "one anchor");
        let vwap = &drawing["style"]["vwap"];
        assert_eq!(vwap["source"], "close");
        assert_eq!(vwap["style"], "dashed");
        let shown: Vec<bool> = (0..3).map(|n| vwap["bands"][n]["enabled"].as_bool().unwrap()).collect();
        assert_eq!(shown, [true, false, true], "by place, as the study's");
        assert_eq!(vwap["bands"][1]["deviations"], 1.5, "the study's multiples");

        // A band's own look, by --band; every band's without it.
        let id = drawing["id"].as_i64().unwrap();
        let set = run(
            &format!(
                "chart drawing set --book Macro --id {id} --from 2026-10-16,0 --band 2 --band-deviations 2.5 \
                 --band-shaded on --band-color violet --band-width 2.5 --band-style dotted"
            ),
            &store,
        );
        assert_eq!(set.code, 0, "{}", set.err);
        let every = run(&format!("chart drawing set --book Macro --id {id} --band-alpha 0.3 --width 0"), &store);
        assert_eq!(every.code, 0, "{}", every.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let drawing = &listed["drawings"][0];
        assert_eq!(drawing["from"]["when"], "2026-10-16");
        assert_eq!(drawing["to"]["when"], "2026-10-16", "its second anchor went with the first");
        assert_eq!(drawing["style"]["width"], 0.0, "only its bands");
        let band = &drawing["style"]["vwap"]["bands"][1];
        assert_eq!(band["deviations"], 2.5);
        assert_eq!(band["shaded"], true);
        assert_eq!(band["color"], "violet");
        assert_eq!(band["width"], 2.5);
        assert_eq!(band["style"], "dotted");
        for n in 0..3 {
            assert_eq!(drawing["style"]["vwap"]["bands"][n]["band_alpha"], 0.3, "band {}", n + 1);
        }
        assert_eq!(drawing["style"]["vwap"]["bands"][0]["deviations"], 1.0, "only the band named");
        let back = run(&format!("chart drawing set --book Macro --id {id} --band 2 --band-color line --bands none"), &store);
        assert_eq!(back.code, 0, "{}", back.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        assert_eq!(listed["drawings"][0]["style"]["vwap"]["bands"][1]["color"], Value::Null);
        assert_eq!(listed["drawings"][0]["style"]["vwap"]["bands"][1]["enabled"], false);

        for bad in [
            "--bands 4",
            "--source vwap",
            "--text hello",
            "--band-deviations 2",
            "--band 2 --band-deviations 7",
            "--band 2",
            "--band-style wavy",
        ] {
            let out = run(&format!("chart drawing add avwap --book Macro --from 2026-10-14,0 {bad}"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad}: {}", out.err);
        }
        // Only an anchored VWAP has them, and only it can have no line.
        for bad in ["--bands 1", "--style dashed", "--width 0"] {
            let out = run(&format!("chart drawing add line --book Macro --from 2026-10-14,1 --to 2026-10-16,2 {bad}"), &store);
            assert_eq!(out.code, crate::cli::EXIT_USAGE, "{bad}: {}", out.err);
        }
        let needs = run("chart drawing add avwap --book Macro", &store);
        assert_eq!(needs.code, crate::cli::EXIT_USAGE);
    }

    /// Every property of an anchored VWAP is part of its configuration, so
    /// a drawing that follows one wears its bands.
    #[test]
    fn an_anchored_vwap_configuration_carries_its_bands() {
        let store = bare();
        run("chartbook create Macro --symbol SPY --switch", &store);
        let configured = run(
            "chart drawing configure avwap --config 3 --bands 1,2,3 --band 3 --band-color amber --style dotted",
            &store,
        );
        assert_eq!(configured.code, 0, "{}", configured.err);
        assert!(configured.out.contains("bands ±1σ ±1.5σ ±2σ"), "{}", configured.out);
        let added = run("chart drawing add avwap --book Macro --from 2026-10-14,0 --config 3", &store);
        assert_eq!(added.code, 0, "{}", added.err);
        let listed = json_of(&run("chart drawing list --book Macro --json", &store));
        let vwap = &listed["drawings"][0]["style"]["vwap"];
        assert_eq!(vwap["style"], "dotted");
        assert!((0..3).all(|n| vwap["bands"][n]["enabled"] == true), "{vwap}");
        assert_eq!(vwap["bands"][2]["color"], "amber");
    }

    /// A drawing belongs to the symbol: added through one chart, it is listed
    /// through any chart showing that symbol that shares it, and absent from
    /// a chart that shows another.
    #[test]
    fn a_drawing_is_on_the_symbol_not_the_chart() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split vertical --book Macro", &store);
        run("chart set --book Macro --chart pos:1 --symbol NVDA", &store);

        let out = run(
            "chart drawing add line --book Macro --chart pos:0 --from 2026-09-01,180.5 --to 2026-09-19,192 --config 4",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("drew #1 line"), "{}", out.out);
        assert!(out.out.contains("configuration 4"), "{}", out.out);
        assert!(out.out.contains("pos:0 AAPL"), "{}", out.out);

        let on_aapl = run("chart drawing list --book Macro --chart pos:0 --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&on_aapl.out).unwrap();
        assert_eq!(parsed["drawings"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["drawings"][0]["kind"], "line");
        assert_eq!(parsed["drawings"][0]["config"], 4);
        assert_eq!(parsed["drawings"][0]["style"]["color"], "amber");
        assert_eq!(parsed["drawings"][0]["scope"], "shared");
        assert_eq!(parsed["drawings"][0]["from"]["price"], 180.5);
        assert_eq!(parsed["drawings"][0]["from"]["when"], "2026-09-01");

        let on_nvda = run("chart drawing list --book Macro --chart pos:1 --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&on_nvda.out).unwrap();
        assert!(parsed["drawings"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_drawing_named_by_id_and_another_kind_is_refused() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart drawing add rect --book Macro --from 2026-09-01,180 --to 2026-09-19,192", &store);
        let out = run("chart drawing set line --book Macro --id 1 --fill ink", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        assert!(out.err.contains("drawing 1 is rect, not line"), "{}", out.err);
        let out = run("chart drawing remove line --book Macro --id 1", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE);
        let out = run("chart drawing remove rect --book Macro --id 1", &store);
        assert_eq!(out.code, 0, "{}", out.err);
    }

    #[test]
    fn a_drawing_can_be_moved_restyled_and_removed() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart drawing add rect --book Macro --from 2026-09-01,180 --to 2026-09-19,192", &store);
        run("chart drawing add line --book Macro --from 2026-09-01,100 --to 2026-09-19,110", &store);

        // A property set by hand takes the drawing off its configuration.
        let out = run("chart drawing set --book Macro --id 1 --fill ink --alpha 0.3 --to 2026-09-30T14:30,195", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["drawings"][0]["config"], serde_json::Value::Null);
        assert_eq!(parsed["drawings"][0]["style"]["fill"], "ink");
        assert_eq!(parsed["drawings"][0]["style"]["alpha"], 0.3);
        assert_eq!(parsed["drawings"][0]["to"]["price"], 195.0);
        assert_eq!(parsed["drawings"][0]["to"]["when"], "2026-09-30T14:30");

        // And a configuration puts it back on one.
        run("chart drawing set --book Macro --id 1 --config 2", &store);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["drawings"][0]["config"], 2);
        assert_eq!(parsed["drawings"][0]["style"]["fill"], "down");

        let out = run("chart drawing remove --book Macro --id 1", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["drawings"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["drawings"][0]["id"], 2);

        let out = run("chart drawing clear --book Macro", &store);
        assert!(out.out.contains("removed 1 drawing"), "{}", out.out);
        let listed = run("chart drawing list --book Macro", &store);
        assert!(listed.out.starts_with("nothing drawn on AAPL"), "{}", listed.out);
    }

    /// Turning sending off takes back what this chart sent, and turning it
    /// on sends back what it kept — its own either way, never another
    /// chart's.
    #[test]
    fn sending_takes_back_only_this_chart_s_own() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split vertical --book Macro", &store);
        run("chart set --book Macro --chart pos:1 --symbol AAPL", &store);

        run("chart drawing add line --book Macro --chart pos:0 --from 2026-09-01,100 --to 2026-09-19,110", &store);
        run("chart drawing add rect --book Macro --chart pos:1 --from 2026-09-01,120 --to 2026-09-19,130", &store);

        let seen = |chart: &str| -> Vec<String> {
            let out = run(&format!("chart drawing list --book Macro --chart {chart} --json"), &store);
            let parsed: serde_json::Value = serde_json::from_str(&out.out).unwrap();
            parsed["drawings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d["kind"].as_str().unwrap().to_string())
                .collect()
        };

        // Both send, so both see both.
        assert_eq!(seen("pos:0"), vec!["line", "rect"]);
        assert_eq!(seen("pos:1"), vec!["line", "rect"]);

        // The second stops sending: it keeps its rectangle and the first
        // stops seeing it, while the first's line is untouched.
        run("chart set --book Macro --chart pos:1 --send-drawings off", &store);
        assert_eq!(seen("pos:0"), vec!["line"], "the first chart kept seeing what the second took back");
        assert_eq!(seen("pos:1"), vec!["line", "rect"], "the second lost its own");

        // And sending again puts it back.
        run("chart set --book Macro --chart pos:1 --send-drawings on", &store);
        assert_eq!(seen("pos:0"), vec!["line", "rect"]);
        assert_eq!(seen("pos:1"), vec!["line", "rect"]);
    }

    /// The two switches decide what a chart sees and where what is drawn
    /// on it goes; a drawing that is not sent lives with the chart and has
    /// a negative id.
    #[test]
    fn the_two_switches_decide_what_a_chart_sees_and_sends() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split vertical --book Macro", &store);
        run("chart set --book Macro --chart pos:1 --symbol AAPL --send-drawings off", &store);

        run("chart drawing add line --book Macro --chart pos:0 --from 2026-09-01,100 --to 2026-09-19,110", &store);
        run("chart drawing add line --book Macro --chart pos:1 --from 2026-09-01,120 --to 2026-09-19,130", &store);

        // The first chart sends, so its line is the symbol's; the second
        // does not, so its line is its own.
        let sending = run("chart drawing list --book Macro --chart pos:0 --json", &store);
        let sending: serde_json::Value = serde_json::from_str(&sending.out).unwrap();
        assert_eq!(sending["shows_drawings"], true);
        assert_eq!(sending["sends_drawings"], true);
        let scopes: Vec<&str> =
            sending["drawings"].as_array().unwrap().iter().map(|d| d["scope"].as_str().unwrap()).collect();
        assert_eq!(scopes, vec!["shared"], "a chart sees the symbol's, not another chart's own");

        // The second sees the symbol's as well as its own, since it still
        // shows what others send.
        let keeping = run("chart drawing list --book Macro --chart pos:1 --json", &store);
        let keeping: serde_json::Value = serde_json::from_str(&keeping.out).unwrap();
        assert_eq!(keeping["sends_drawings"], false);
        let mut scopes: Vec<&str> =
            keeping["drawings"].as_array().unwrap().iter().map(|d| d["scope"].as_str().unwrap()).collect();
        scopes.sort();
        assert_eq!(scopes, vec!["local", "shared"]);
        let local =
            keeping["drawings"].as_array().unwrap().iter().find(|d| d["scope"] == "local").unwrap();
        assert!(local["id"].as_i64().unwrap() < 0, "a drawing a chart kept is numbered below the store's");

        // Stop showing what others send and only its own is left.
        run("chart set --book Macro --chart pos:1 --show-drawings off", &store);
        let alone = run("chart drawing list --book Macro --chart pos:1 --json", &store);
        let alone: serde_json::Value = serde_json::from_str(&alone.out).unwrap();
        assert_eq!(alone["shows_drawings"], false);
        let scopes: Vec<&str> =
            alone["drawings"].as_array().unwrap().iter().map(|d| d["scope"].as_str().unwrap()).collect();
        assert_eq!(scopes, vec!["local"]);

        // A drawing a chart kept is removed through it, like any other.
        let id = local["id"].as_i64().unwrap();
        let out = run(&format!("chart drawing remove --book Macro --chart pos:1 --id {id}"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let alone = run("chart drawing list --book Macro --chart pos:1 --json", &store);
        let alone: serde_json::Value = serde_json::from_str(&alone.out).unwrap();
        assert!(alone["drawings"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_configuration_moves_the_drawings_that_follow_it() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart drawing add line --book Macro --from 2026-09-01,100 --to 2026-09-19,110 --config 3", &store);
        run("chart drawing add line --book Macro --from 2026-09-01,120 --to 2026-09-19,130 --config 3 --width 4", &store);

        let out = run("chart drawing configure line --config 3 --color teal --arrow end", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let follows = &parsed["drawings"][0];
        let own = &parsed["drawings"][1];
        assert_eq!(follows["style"]["color"], "teal");
        assert_eq!(follows["style"]["arrow"], "end");
        assert_eq!(own["style"]["color"], "blue", "a look of its own is not the configuration's");
        assert_eq!(own["style"]["width"], 4.0);

        let configs = run("chart drawing configs line --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&configs.out).unwrap();
        let third = &parsed["configurations"][2];
        assert_eq!(third["config"], 3);
        assert_eq!(third["default"], false);

        run("chart drawing reset-configs line", &store);
        let configs = run("chart drawing configs line --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&configs.out).unwrap();
        assert_eq!(parsed["configurations"][2]["default"], true);
        assert_eq!(parsed["configurations"][2]["style"]["color"], "blue");
        assert_eq!(parsed["configurations"].as_array().unwrap().len(), 9);
    }

    /// A zig-zag is the one kind that is not two anchors, so it is the one
    /// kind `--from` and `--to` cannot describe.
    #[test]
    fn a_zigzag_is_drawn_through_its_corners() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        let out = run(
            "chart drawing add zigzag --book Macro --point 2026-09-01,100 --point 2026-09-05,120 --point 2026-09-09,110",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);

        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let corners = parsed["drawings"][0]["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 3);
        assert_eq!(corners[1]["price"], 120.0);
        // Its ends are the first and the last of them, which is what
        // everything that only wants a drawing's span reads.
        assert_eq!(parsed["drawings"][0]["from"]["price"], 100.0);
        assert_eq!(parsed["drawings"][0]["to"]["price"], 110.0);

        let out = run(
            "chart drawing set --book Macro --id 1 --point 2026-09-01,100 --point 2026-09-05,130 --point 2026-09-09,105 --point 2026-09-12,140",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["drawings"][0]["corners"].as_array().unwrap().len(), 4);
        assert_eq!(parsed["drawings"][0]["to"]["price"], 140.0);

        // A kind with no corners of its own says so rather than dropping
        // them, and a single corner is not a drawing.
        for bad in [
            "chart drawing add rect --book Macro --point 2026-09-01,100 --point 2026-09-05,120",
            "chart drawing add zigzag --book Macro --point 2026-09-01,100",
            "chart drawing set --book Macro --id 1 --point oops,100 --point 2026-09-05,120",
        ] {
            let out = run(bad, &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{bad}: {}", out.out);
        }
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert_eq!(parsed["drawings"].as_array().unwrap().len(), 1, "nothing else was drawn");
        assert_eq!(parsed["drawings"][0]["corners"].as_array().unwrap().len(), 4, "and nothing moved");
        assert!(parsed["drawings"][0]["corners"].is_array());

        // Every other kind has none, rather than a copy of its two ends.
        run("chart drawing add line --book Macro --from 2026-09-01,100 --to 2026-09-19,110", &store);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert!(parsed["drawings"][1]["corners"].is_null(), "{}", listed.out);
    }

    /// Emphasis has to arrive as characters, because a terminal has no
    /// Ctrl+B — and it goes back out the same way, so a label can be read off
    /// one drawing and put on another without going through the runs by hand.
    #[test]
    fn a_label_keeps_its_bold_through_a_terminal() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        let out = run(
            "chart drawing add rect --book Macro --from 2026-09-01,180 --to 2026-09-19,192 --text buy-**the**-dip --text-at top",
            &store,
        );
        assert_eq!(out.code, 0, "{}", out.err);
        assert!(out.out.contains("buy-**the**-dip"), "{}", out.out);

        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        let text = &parsed["drawings"][0]["text"];
        assert_eq!(text["words"], "buy-the-dip", "the characters, with the asterisks gone");
        assert_eq!(text["markup"], "buy-**the**-dip");
        assert_eq!(text["at"], "top");
        let spans = text["spans"].as_array().unwrap();
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1]["text"], "the");
        assert_eq!(spans[1]["bold"], true);
        assert_eq!(spans[1]["italic"], false);

        // What is in a configuration is how words are set, never which
        // words, so a label is not carried off onto one.
        let out = run("chart drawing configure --config 1 rect --text nope", &store);
        assert_eq!(out.code, super::super::EXIT_USAGE, "{}", out.out);
    }

    /// One bad value refuses the whole command, and names what was wrong.
    #[test]
    fn a_bad_anchor_or_colour_leaves_the_drawings_as_they_were() {
        let store = bare();
        run("chartbook create Macro --symbol AAPL --switch", &store);
        for bad in [
            "chart drawing add line --book Macro --from yesterday,180 --to 2026-09-19,192",
            "chart drawing add line --book Macro --from 2026-09-01,180 --to 2026-09-19,192 --color red",
            "chart drawing add line --book Macro --from 2026-09-01,180 --to 2026-09-19,192 --config 12",
            "chart drawing add line --book Macro --from 2026-09-01,180 --to 2026-09-19,192 --scope group-0",
            "chart drawing add line --book Macro --from 2026-09-01,180",
            "chart drawing add --book Macro --from 2026-09-01,180 --to 2026-09-19,192",
            "chart drawing set --book Macro --id 1",
            "chart drawing remove --book Macro",
            "chart drawing configure --config 1 --color teal",
        ] {
            let out = run(bad, &store);
            assert_eq!(out.code, super::super::EXIT_USAGE, "{bad}: {}", out.err);
        }
        let out = run("chart drawing remove --book Macro --id 9", &store);
        assert_eq!(out.code, super::super::EXIT_NOT_FOUND, "{}", out.err);
        let listed = run("chart drawing list --book Macro --json", &store);
        let parsed: serde_json::Value = serde_json::from_str(&listed.out).unwrap();
        assert!(parsed["drawings"].as_array().unwrap().is_empty());
    }

    /// A store holding what the examples name.
    fn seeded() -> Store {
        let store = bare();
        run("watchlist create Semis", &store);
        run("watchlist add Semis NVDA AMD AVGO TSM MU", &store);
        run("section create Default Energy", &store);
        run("section create Default Metals", &store);
        run("section create Semis Energy", &store);
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split horizontal --book Macro", &store);
        run("chartbook create Semis --watchlist Semis --symbol NVDA", &store);
        run("chart indicator add rsi --book Macro", &store);
        store
    }

    /// A command line split the way a shell splits it: on spaces, except
    /// inside quotes.
    ///
    /// `split_whitespace` was enough while every value was one word, and
    /// stopped being enough the moment a drawing could carry a label —
    /// `--text "gap fills here"` is three arguments to a naive splitter and
    /// fails as one. What a skill shows has to be what somebody can paste,
    /// so the test reads it the way their shell will.
    fn words_of(line: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quote: Option<char> = None;
        let mut started = false;
        for c in line.chars() {
            match (quote, c) {
                (Some(open), c) if c == open => quote = None,
                (Some(_), c) => word.push(c),
                (None, '"') | (None, '\'') => {
                    quote = Some(c);
                    // An empty pair of quotes is an empty argument, which is
                    // how a label is taken off again.
                    started = true;
                }
                (None, c) if c.is_whitespace() => {
                    if started || !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                        started = false;
                    }
                }
                (None, c) => word.push(c),
            }
        }
        if started || !word.is_empty() {
            words.push(word);
        }
        words
    }

    #[test]
    fn a_quoted_value_is_one_argument() {
        assert_eq!(words_of("a b"), vec!["a", "b"]);
        assert_eq!(words_of("--text \"two words\""), vec!["--text", "two words"]);
        assert_eq!(words_of("--text \"\""), vec!["--text", ""]);
        assert_eq!(words_of("  spaced   out  "), vec!["spaced", "out"]);
        assert_eq!(words_of("--text 'single quoted'"), vec!["--text", "single quoted"]);
    }

    /// Every command in the agent skill is a command that runs.
    ///
    /// This is the condition the skill ships on. `agents/skills/omacharts`
    /// is prose, and prose about a generated surface rots — a skill that has
    /// drifted is worse than no skill, because it is confidently wrong and the
    /// agent reading it has no way to tell. The surface has
    /// `every_example_in_the_table_is_a_command_that_runs` holding it honest,
    /// so the skill gets the same treatment, out of the same file the plugin
    /// installs.
    ///
    /// Held to a higher bar than the table's own examples: each fenced block is
    /// run as a block, in order, against one store, and every line has to
    /// succeed outright rather than merely parse. A workflow is the thing the
    /// skill is for, and "these six commands in this order" is a claim that can
    /// be false while all six parse — `chart set --chart pos:1` after a split
    /// that never made a `pos:1` is exactly that.
    #[test]
    fn every_command_in_the_agent_skill_is_a_command_that_runs() {
        const SKILL: &str = include_str!("../../agents/skills/omacharts/SKILL.md");

        let blocks = omacharts_commands_in(SKILL);
        assert!(blocks.len() >= 4, "no commands found in the skill: is it still a markdown file?");

        // A workflow that ever puts the widget in the bar does it here.
        let home = ScratchHome::new();
        for block in &blocks {
            // One store per block. Each is a recipe somebody starts from
            // wherever they are, not a continuation of the one above it.
            let store = skill_seed();
            for line in block {
                let args: Vec<String> = std::iter::once("omacharts".to_string())
                    .chain(words_of(line))
                    .collect();
                let outcome = dispatch(&args, &store, Some(&NoWindow), &home);
                assert_eq!(
                    outcome.code,
                    super::super::EXIT_OK,
                    "the skill says {line:?}, and that does not work: {}{}",
                    outcome.err,
                    outcome.out
                );
            }
        }
    }

    /// The `omacharts` lines of each fenced code block, block by block.
    ///
    /// Prose around them is left alone: the skill is written for somebody to
    /// read, and only what it puts in a fence is something it is telling an
    /// agent to type.
    fn omacharts_commands_in(markdown: &str) -> Vec<Vec<String>> {
        let mut blocks: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        let mut fenced = false;
        for line in markdown.lines() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                if !fenced && !current.is_empty() {
                    blocks.push(std::mem::take(&mut current));
                }
                continue;
            }
            if let Some(rest) = line.trim().strip_prefix("omacharts ").filter(|_| fenced) {
                current.push(rest.to_string());
            }
        }
        blocks
    }

    /// A store the skill's own workflows start from: one chartbook of two
    /// charts, and a watchlist no chartbook has claimed.
    ///
    /// Deliberately not `seeded()`. That one hands the Semis watchlist to a
    /// Semis chartbook, and a watchlist belongs to one chartbook — so the
    /// skill's "build a chartbook around this list" would be refused for a
    /// reason that is about the fixture rather than about the skill.
    fn skill_seed() -> Store {
        let store = bare();
        run("watchlist create Semis", &store);
        run("watchlist add Semis NVDA AMD AVGO TSM MU", &store);
        run("chartbook create Macro --symbol AAPL --switch", &store);
        run("chart split horizontal --book Macro", &store);
        store
    }

    /// A window that writes down what it was asked to do.
    #[derive(Default)]
    struct Watching(std::cell::RefCell<Vec<&'static str>>);

    impl Live for Watching {
        fn flush_workspace(&self) {
            self.0.borrow_mut().push("flush");
        }
        fn reload_workspace(&self) {
            self.0.borrow_mut().push("workspace");
        }
        fn reload_watchlists(&self) {
            self.0.borrow_mut().push("watchlists");
        }
        fn adopt_theming(&self) {
            self.0.borrow_mut().push("theming");
        }
        fn adopt_feed(&self) {
            self.0.borrow_mut().push("feed");
        }
        fn adopt_features(&self) {
            self.0.borrow_mut().push("features");
        }
        fn show_sidebar(&self, shown: bool) {
            self.0.borrow_mut().push(if shown { "sidebar on" } else { "sidebar off" });
        }
        fn show_drawing_tools(&self, shown: bool) {
            self.0.borrow_mut().push(if shown { "tools on" } else { "tools off" });
        }
        fn warm(&self, _instruments: &[omacharts_engine::Instrument]) {}
        fn warm_closes(&self, _batches: Vec<Vec<crate::loader::Listing>>) {}
        fn symbols(&self) -> Option<std::rc::Rc<omacharts_engine::SearchIndex>> {
            None
        }
        fn screenshot(
            &self,
            _whole_book: bool,
            _into: Option<&std::path::Path>,
            _clipboard: bool,
        ) -> Result<(String, std::path::PathBuf), Fault> {
            Err(Fault::new(crate::cli::EXIT_ERROR, "nothing on screen".to_string()))
        }
    }

    /// A restore typed at a terminal while the window is open lands in the
    /// window at once: what is on screen is saved first, so it is in the
    /// backup the restore keeps, and everything read out of the settings is
    /// read again afterwards.
    #[test]
    fn a_restore_reaches_the_window_that_is_open() {
        let dir = std::env::temp_dir().join(format!("omacharts-backup-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_at(&dir.join("omacharts.db")).unwrap();

        assert_eq!(run("backup create", &store).code, 0);
        let listed: Value = serde_json::from_str(&run("backup list --json", &store).out).unwrap();
        let name = listed["backups"][0]["name"].as_str().unwrap().to_string();
        assert_eq!(listed["backups"][0]["schema"], json!(crate::migrations::LATEST));
        // Out of the way of the backup the restore takes, which would
        // otherwise land in the same second and replace it.
        let backups = dir.join("backups");
        std::fs::rename(backups.join(&name), backups.join("settings-20000101-000000.db")).unwrap();
        run("watchlist create Later", &store);

        let window = Watching::default();
        let args: Vec<String> = ["omacharts", "backup", "restore", "settings-20000101-000000"]
            .map(String::from)
            .to_vec();
        let outcome = dispatch(&args, &store, Some(&window), &super::super::Here);
        assert_eq!(outcome.code, 0, "{}", outcome.err);
        assert!(outcome.out.contains("what they replaced is kept as settings-"), "{}", outcome.out);
        assert_eq!(*window.0.borrow(), vec!["flush", "theming", "feed", "watchlists", "workspace"]);
        assert!(!run("watchlist list", &store).out.contains("Later"));

        let unknown = run("backup restore settings-nope", &store);
        assert_eq!(unknown.code, crate::cli::EXIT_ERROR);
        assert!(unknown.err.contains("backup list"), "{}", unknown.err);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `features` lists the flags, every one off on a fresh profile, and
    /// switches one by name; a name nobody knows is not found.
    #[test]
    fn features_are_listed_and_switched_by_name() {
        let store = bare();
        // The first flag, by what the table calls it: no feed is named here.
        let (name, feature) = (crate::features::FLAGS[0].name, crate::features::FLAGS[0].feature);
        for line in ["features", "features list"] {
            let out = run(line, &store);
            assert_eq!(out.code, 0, "{}", out.err);
            assert!(out.out.starts_with(name), "{}", out.out);
            assert!(out.out.lines().next().unwrap().contains(" off "), "{}", out.out);
        }
        let listed = json_of(&run("features list --json", &store));
        assert_eq!(listed["features"][0]["name"], name);
        assert_eq!(listed["features"][0]["on"], false);
        assert_eq!(listed["features"][0]["default"], false);

        let out = run(&format!("features enable {name}"), &store);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(out.out, format!("{name} is on\n"));
        assert!(crate::features::stored(&store, feature));
        assert_eq!(run(&format!("features enable {name}"), &store).out, format!("{name} was already on\n"));
        assert_eq!(json_of(&run("features list --json", &store))["features"][0]["on"], true);
        let out = json_of(&run(&format!("features disable {name} --json"), &store));
        assert_eq!(out, json!({"name": name, "on": false, "changed": true}));
        assert!(!crate::features::stored(&store, feature));

        for line in ["features enable bananas", "features disable bananas"] {
            let out = run(line, &store);
            assert_eq!(out.code, crate::cli::EXIT_NOT_FOUND, "{line}: {}", out.err);
            assert!(out.err.contains(name), "{}", out.err);
        }
        // Kept out of `config list`, which is not where they are shown.
        run(&format!("features enable {name}"), &store);
        assert!(!run("config list", &store).out.contains("feature."));
        crate::features::force(feature, false);
    }

    /// Switched with a window open, the window is told, so what the flag
    /// switches comes and goes in it at once; switched to what it already
    /// was, nothing.
    #[test]
    fn switching_a_feature_reaches_the_window_that_is_open() {
        let store = bare();
        let window = Watching::default();
        let name = crate::features::FLAGS[0].name;
        let args = |verb: &str| ["omacharts", "features", verb, name].map(String::from).to_vec();
        assert_eq!(dispatch(&args("enable"), &store, Some(&window), &super::super::Here).code, 0);
        assert_eq!(dispatch(&args("enable"), &store, Some(&window), &super::super::Here).code, 0);
        assert_eq!(dispatch(&args("disable"), &store, Some(&window), &super::super::Here).code, 0);
        assert_eq!(*window.0.borrow(), vec!["features", "features"]);
    }

    /// The flags are not advertised: no `--help`, no `surface --json`, no
    /// completions and no man page name them, though the parser takes them.
    #[test]
    fn features_are_accepted_and_listed_nowhere() {
        let store = bare();
        let help = run("--help", &store).out;
        assert!(!help.contains("features"), "{help}");
        let surface = run("surface --json", &store).out;
        assert!(!surface.contains("features"), "{surface}");
        for shell in ["bash", "zsh", "fish"] {
            let script = run(&format!("surface --completions {shell}"), &store).out;
            assert!(!script.contains("features"), "{shell}");
        }
        assert!(!run("surface --man", &store).out.contains("features"));
        assert!(crate::cli::is_command(&["omacharts".into(), "features".into()]));
        assert_eq!(run("features list", &store).code, 0);
    }

    /// With no window, what the store keeps of Trading is read and
    /// changed, and everything a session does is refused as needing the
    /// window: nothing is signed in without one.
    #[test]
    fn trading_without_a_window_is_the_store_s_and_orders_need_one() {
        use crate::trading::{self, fake::Kept};
        let store = bare();
        assert!(run("trading logins", &store).out.contains("no trading services yet"));
        let typed = trading::Typed {
            service: "fake".into(),
            name: "Practice".into(),
            user: "someone".into(),
            password: String::new(),
            values: Vec::new(),
        };
        let id = trading::add_login(&store, &Kept::default(), &typed).unwrap();
        let account = |number: &str| trading::Account {
            login: id.clone(),
            id: number.into(),
            name: None,
            currency: Some("USD".into()),
            balance: Some(50_000.0),
        };
        trading::cache_accounts(&store, &id, vec![account("A-1"), account("A-2")]);

        let logins = json_of(&run("trading logins --json", &store));
        assert_eq!(logins["logins"][0]["name"], "Practice", "{logins}");
        assert_eq!(logins["logins"][0]["live"], false, "{logins}");
        assert!(logins["services"].as_array().unwrap().iter().any(|service| service["id"] == "fake"), "{logins}");

        let accounts = json_of(&run("trading accounts --json", &store));
        assert_eq!(accounts["accounts"][0]["balance"], 50_000.0, "{accounts}");
        assert_eq!(accounts["accounts"][0]["default"], true, "{accounts}");
        assert_eq!(run("trading default A-2", &store).code, 0);
        let accounts = json_of(&run("trading accounts --json", &store));
        assert_eq!(accounts["accounts"][1]["default"], true, "{accounts}");
        // By its login's name and its number, as the help says, in any case.
        assert_eq!(run("trading default practice/a-1", &store).code, 0);
        let accounts = json_of(&run("trading accounts --json", &store));
        assert_eq!(accounts["accounts"][0]["default"], true, "{accounts}");
        // And by the key the JSON gives.
        let key = accounts["accounts"][1]["account"].as_str().expect("a key").to_string();
        assert_eq!(run(&format!("trading default {key}"), &store).code, 0, "{key}");
        assert_eq!(json_of(&run("trading accounts --json", &store))["accounts"][1]["default"], true);
        assert_eq!(run("trading default Practice/A-9", &store).code, crate::cli::EXIT_NOT_FOUND);
        assert_eq!(run("trading default nope", &store).code, crate::cli::EXIT_NOT_FOUND);

        for line in [
            "trading positions",
            "trading orders",
            "trading buy",
            "trading sell --limit 7600",
            "trading exit --stop 7590",
            "trading modify B1 --price 7600",
            "trading cancel --all",
            "trading flatten",
            "trading sign-in Practice",
            "trading login fake",
        ] {
            assert_eq!(run(line, &store).code, crate::cli::EXIT_NO_WINDOW, "{line}");
        }
        assert_eq!(run("trading buy --limit 1 --stop 2", &store).code, crate::cli::EXIT_USAGE);
        assert_eq!(run("trading exit", &store).code, crate::cli::EXIT_USAGE);
        assert_eq!(run("trading login nope", &store).code, crate::cli::EXIT_NOT_FOUND);

        // The quantities a chart's Qty offers.
        let out = run("trading quantities set Micros 1,2,5,10 --symbols MES,MNQ", &store);
        assert_eq!(out.code, 0, "{}", out.err);
        let listed = json_of(&run("trading quantities list --json", &store));
        let micros = &listed["templates"][2];
        assert_eq!(micros["quantities"], json!([1, 2, 5, 10]), "{listed}");
        assert_eq!(micros["symbols"], json!(["MES", "MNQ"]), "{listed}");
        assert_eq!(run("trading quantities set Micros 0", &store).code, crate::cli::EXIT_USAGE);
        assert_eq!(run("trading quantities remove Micros", &store).code, 0);
        assert_eq!(json_of(&run("trading quantities --json", &store))["templates"].as_array().unwrap().len(), 2);

        assert_eq!(run("trading sign-out Practice", &store).code, 0);
        assert!(trading::logins(&store)[0].signed_out);
        assert_eq!(run("trading remove Practice", &store).code, 0);
        assert!(trading::logins(&store).is_empty());
    }
}
