//! What the command line can do, written down once.
//!
//! The parser, `--help`, the JSON surface, the shell completions and the man
//! page are all built from the table below rather than maintained beside each
//! other. A description of a parser that lives apart from the parser is wrong
//! by the second release, and the whole point of this CLI is that something
//! which cannot ask questions can rely on what it is told.
//!
//! Adding a command means adding a [`Verb`] here and an arm in
//! [`crate::cli::exec`]. Nothing else has to be touched, and nothing else is
//! allowed to describe the surface.

/// A positional argument.
pub struct Arg {
    pub name: &'static str,
    pub help: &'static str,
    pub required: bool,
    /// Takes the rest of the line, like a list of symbols.
    pub many: bool,
    /// The only values accepted, when there is a fixed set. Empty otherwise.
    pub values: &'static [&'static str],
}

impl Arg {
    const fn req(name: &'static str, help: &'static str) -> Arg {
        Arg { name, help, required: true, many: false, values: &[] }
    }
    const fn opt(name: &'static str, help: &'static str) -> Arg {
        Arg { name, help, required: false, many: false, values: &[] }
    }
    const fn many(name: &'static str, help: &'static str) -> Arg {
        Arg { name, help, required: true, many: true, values: &[] }
    }
    /// Takes the rest of the line, or nothing at all.
    const fn any(name: &'static str, help: &'static str) -> Arg {
        Arg { name, help, required: false, many: true, values: &[] }
    }
    const fn of(mut self, values: &'static [&'static str]) -> Arg {
        self.values = values;
        self
    }
}

/// A named option. A `value` of `None` is a switch.
pub struct Flag {
    pub long: &'static str,
    pub value: Option<&'static str>,
    pub help: &'static str,
    pub values: &'static [&'static str],
    /// Whether giving it more than once means more than one of something.
    ///
    /// Part of the table rather than a thing the arm works out, because it
    /// is part of the surface: the completions, the man page and
    /// `surface --json` all have to be able to say that a flag repeats, and
    /// they can only say what is written here.
    pub many: bool,
}

impl Flag {
    const fn switch(long: &'static str, help: &'static str) -> Flag {
        Flag { long, value: None, help, values: &[], many: false }
    }
    const fn valued(long: &'static str, value: &'static str, help: &'static str) -> Flag {
        Flag { long, value: Some(value), help, values: &[], many: false }
    }
    const fn of(mut self, values: &'static [&'static str]) -> Flag {
        self.values = values;
        self
    }
    /// Once per thing, in the order they are given.
    const fn repeating(mut self) -> Flag {
        self.many = true;
        self
    }
}

/// An option to the launch itself rather than to a command.
///
/// Here because this file is the only place allowed to describe the surface,
/// and a launch option is part of it: it appears in `--help`, in the
/// completions, in the man page and in `surface --json` because it is in this
/// table, and for no other reason. The alternative is what this replaced — an
/// environment variable, which no help output can list and no completion can
/// offer, and which an agent therefore cannot find.
///
/// There are no switches here, only options that take a value, because the
/// one thing a launch option has ever been needed for is naming something.
pub struct Launch {
    pub long: &'static str,
    pub value: &'static str,
    pub help: &'static str,
    /// The values it accepts, when they are a fixed set this file knows. Some
    /// are not: the feeds come from the engine's catalogue, so they are read
    /// from there by [`launch_values`] rather than copied into a second list
    /// that can disagree with the first.
    pub values: &'static [&'static str],
}

pub const LAUNCH: &[Launch] = &[
    Launch {
        long: "provider",
        value: "NAME",
        help: "chart from this data feed for this launch, whatever is stored; \
               `config set provider` changes the stored default",
        values: &[],
    },
    Launch {
        long: "window",
        value: "WINDOW",
        help: "the window a command acts on, or a symbol opens in, by its title or id; \
               the one used last otherwise. `omacharts windows` lists them",
        values: &[],
    },
    Launch {
        long: "desk",
        value: "DESK",
        help: "the desk of that window a command acts on, on screen or not, or a symbol opens in, \
               by its name or id; the one on screen otherwise. `omacharts desks` lists them",
        values: &[],
    },
    Launch {
        long: "watchlist",
        value: "LIST",
        help: "show this watchlist, switching to the chartbook showing it, and \
               open the symbol in it; a name or id:N",
        values: &[],
    },
    Launch {
        long: "trading-host",
        value: "HOST",
        help: "trade through this computer until the app is quit: a login on this \
               computer is reached there instead, over ssh",
        values: &[],
    },
];

/// Everything `--long` accepts, including the sets this table defers on.
pub fn launch_values(long: &str) -> Vec<&'static str> {
    match long {
        "provider" => omacharts_engine::providers::offered().map(|feed| feed.id).collect(),
        _ => LAUNCH
            .iter()
            .find(|option| option.long == long)
            .map(|option| option.values.to_vec())
            .unwrap_or_default(),
    }
}

pub struct Verb {
    pub name: &'static str,
    pub about: &'static str,
    pub args: &'static [Arg],
    pub flags: &'static [Flag],
    /// One real invocation. Examples are what an agent copies, so every verb
    /// has one and it has to be a command that works as written.
    pub example: &'static str,
    /// Offers `--json`.
    pub json: bool,
    /// Changes something. A window that is open has to be told, which is what
    /// [`crate::cli::Live`] is for — and it is why this flag exists here
    /// rather than being inferred from the verb's name.
    pub writes: bool,
    /// Reads or writes the stored arrangement of charts rather than the
    /// database tables, so a running window has to flush it first.
    pub workspace: bool,
}

pub struct Noun {
    pub name: &'static str,
    pub about: &'static str,
    /// Runs in the process it was typed in, window or no window.
    ///
    /// Everything else goes to the window when there is one, so that a
    /// watchlist created in a terminal appears in the rail at once. These are
    /// the commands that would answer the wrong question there: `skill` reads
    /// the agent variables the caller was given and resolves a relative
    /// `--to` against the directory the caller was in, neither of which the
    /// window shares. They also touch no database, which is why
    /// [`crate::cli::runs_in_the_caller`] is what decides whether one is
    /// opened — a verb needing the store cannot be marked this way.
    pub local: bool,
    pub verbs: &'static [Verb],
}

/// The verbs that run in the process they were typed in, whatever is open.
///
/// [`Noun::local`] says the same thing for a whole noun, and most of the
/// reasons are a noun's: `skill` describes the caller's machine. These two
/// are a verb's own, and the reason is different — a sign-in sits in a
/// browser window waiting for a person to type a password and read a code
/// off their phone, and a command handed to the window runs *inside* its
/// main loop. That is ten minutes of frozen application, with the browser
/// it is waiting for sitting on top of it. `logout` joins it so that the
/// pair behave alike, and because neither touches the database.
///
/// A table rather than a field on every verb: forty verbs saying "no" to
/// make two say "yes" is a worse description of the surface than one list
/// of the exceptions with the reason written on it.
///
/// `symbol refresh` is a download, and the same reasoning holds at a smaller
/// size: a few seconds on a good line, the timeout on a bad one, and none of
/// it the window's main loop's to sit through. It reads no database either.
/// An open window is then told to read the file again, which is
/// `symbol reload` ([`HIDDEN_VERBS`]).
pub const IN_THE_CALLER: &[(&str, &str)] =
    &[("provider", "login"), ("provider", "logout"), ("symbol", "refresh")];

/// The groups that answer with no verb, and the verb they answer as:
/// `omacharts windows` is `omacharts windows list`. The verb is listed as
/// usual; this only lets the group stand alone, for the one question it is
/// asked most.
pub const BARE: &[(&str, &str)] = &[("windows", "list"), ("desks", "list")];

/// The groups the parser accepts and no listing shows: not `--help`, not
/// `surface --json`, not the completions, the man page or the skill, all of
/// which are built from [`SURFACE`] alone. For what is switched on to try
/// before it is offered to everybody, and so must not be advertised; see
/// [`crate::features`].
pub const HIDDEN: &[Noun] = &[Noun {
    name: "features",
    about: "Experimental parts of the app, switched on or off",
    local: false,
    verbs: &[
        Verb {
            name: "list",
            about: "Every feature flag, and whether it is on",
            args: &[],
            flags: &[],
            example: "omacharts features list",
            json: true,
            writes: false,
            workspace: false,
        },
        Verb {
            name: "enable",
            about: "Switch a feature on, in an open window at once",
            args: &[Arg::req("FEATURE", "a feature's name, from `features list`")],
            flags: &[],
            example: "omacharts features enable sierra",
            json: true,
            writes: false,
            workspace: false,
        },
        Verb {
            name: "disable",
            about: "Switch a feature off, in an open window at once",
            args: &[Arg::req("FEATURE", "a feature's name, from `features list`")],
            flags: &[],
            example: "omacharts features disable sierra",
            json: true,
            writes: false,
            workspace: false,
        },
    ],
}];

/// Verbs of listed groups that the parser accepts and no listing shows, as
/// [`HIDDEN`] does for whole groups: for a verb only an experimental part
/// of the app has a use for.
pub const HIDDEN_VERBS: &[(&str, Verb)] = &[
    // Not experimental: the second half of `symbol refresh`, which downloads
    // in the process it was typed in and then hands this to an open window
    // so it searches what was downloaded. Nothing for a person to type.
    (
        "symbol",
        Verb {
            name: "reload",
            about: "Read the US listings from disk again, in an open window",
            args: &[],
            flags: &[],
            example: "omacharts symbol reload",
            json: true,
            writes: false,
            workspace: false,
        },
    ),
    // Trading for an agent, behind the `agent-trading` feature flag: the
    // stream of order, position and P&L changes, and the price alerts said
    // in it.
    (
        "trading",
        Verb {
            name: "watch",
            about: "Stream every order, position and P&L change, one line each, until the window goes away",
            args: &[],
            flags: &[Flag::valued(
                "pnl-every",
                "SECONDS",
                "say P&L at most this often (default 5; 0 never)",
            )],
            example: "omacharts trading watch --json",
            json: true,
            writes: false,
            workspace: false,
        },
    ),
    (
        "trading",
        Verb {
            name: "alert",
            about: "A price alert on what a chart charts, said once by `trading watch` and `trading wait` when the price crosses it; with no price, the alerts",
            args: &[Arg::opt("PRICE", "the price")],
            flags: &[
                Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                Flag::valued("chart", "CHART", CHART_SELECTOR),
                Flag::valued("remove", "ID", "take an alert off"),
                Flag::switch("clear", "take every alert off"),
            ],
            example: "omacharts trading alert 7620.5 --chart pos:0",
            json: true,
            writes: false,
            workspace: true,
        },
    ),
];

/// Flags of listed verbs that the parser accepts and no listing shows, by
/// noun and verb: as [`HIDDEN_VERBS`], for what is behind a feature flag.
/// A bracket's exits on an order, behind `agent-trading`.
pub const HIDDEN_FLAGS: &[(&str, &str, Flag)] = &[
    // Who is reading a stream, by its name on the session bus: put on the
    // line by the process it was typed in, so the window stops the moment
    // that process goes rather than writing to nobody until --for.
    (
        "chart",
        "stream",
        Flag::valued("caller", "NAME", "the reading process's name on the session bus"),
    ),
    (
        "trading",
        "buy",
        Flag::valued("target", "PRICE", BRACKET_TARGET),
    ),
    (
        "trading",
        "buy",
        Flag::valued("stop-loss", "PRICE", BRACKET_STOP),
    ),
    (
        "trading",
        "sell",
        Flag::valued("target", "PRICE", BRACKET_TARGET),
    ),
    (
        "trading",
        "sell",
        Flag::valued("stop-loss", "PRICE", BRACKET_STOP),
    ),
];

const BRACKET_TARGET: &str = "a target sent with the order as one bracket: a price, or points from the fill, +6 for a buy and -6 for a sell";
const BRACKET_STOP: &str = "a stop-loss sent with the order as one bracket: a price, or points from the fill, -4 for a buy and +4 for a sell";

const SNAPSHOT_FLAGS: &[Flag] = &[
    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
    Flag::valued("chart", "CHART", CHART_SELECTOR),
    Flag::valued("bars", "N", "how many of the last bars (default 12)"),
    Flag::valued(
        "since",
        "TOKEN",
        "only what changed since the snapshot that gave this token: newer bars and the events since",
    ),
];

const WAIT_FLAGS: &[Flag] = &[
    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
    Flag::valued("chart", "CHART", CHART_SELECTOR),
    Flag::valued(
        "bars",
        "N",
        "how many of the last bars the snapshot shows (default 12)",
    ),
    Flag::valued(
        "since",
        "TOKEN",
        "what happened since the snapshot that gave this token counts: if anything did, it answers at once",
    ),
    Flag::valued("timeout", "SECONDS", "the longest to wait (default 30)"),
    Flag::valued(
        "cross",
        "PRICE",
        "wake when the chart's price crosses this; once per price",
    )
    .repeating(),
    Flag::switch("bar-close", "wake when the chart's bar closes"),
];

/// How a watchlist, section or chartbook is named on the command line.
pub const SELECTOR: &str =
    "a name, case-insensitive, or `id:N` when two of them share one";

/// How a chart template is named on the command line.
pub const TEMPLATE_SELECTOR: &str =
    "a chart template's name, case-insensitive, or `id:N` when two of them share one";

/// How a chartbook template is named on the command line.
pub const BOOK_TEMPLATE_SELECTOR: &str =
    "a chartbook template's name, case-insensitive, or `id:N` when two of them share one; \
     for save, a name no chartbook template has yet";

/// How a chart is named on the command line.
///
/// Position, not identity, is the stable way to point at one. Rebuilding an
/// arrangement hands out fresh pane ids in layout order, so an id read before
/// a rebuild names a different chart afterwards — `pos:0` is the first chart
/// in the arrangement whatever the ids happen to be this time round.
/// What `trading buy` and `trading sell` take.
const ORDER_FLAGS: &[Flag] = &[
    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
    Flag::valued("chart", "CHART", CHART_SELECTOR),
    Flag::valued("limit", "PRICE", "a limit order at this price, rather than at the market"),
    Flag::valued("stop", "PRICE", "a stop order at this price, rather than at the market"),
    Flag::valued("quantity", "N", "how many contracts or shares, any whole number above 0 (default: what the chart's Qty shows)"),
    Flag::valued(
        "template",
        "TEMPLATE",
        "the order template it is bracketed with, by name or id:N, or `none` (default: the chart's)",
    ),
];

pub const CHART_SELECTOR: &str =
    "`pos:N`, counting from 0 in layout order, or a raw id from `chart list` \
     — prefer the position, which survives the window rebuilding";

/// The palette a chart paints its bars from, spelled as the scheme ids the
/// settings store, plus the two a released version offered for a hollow
/// rise and for red up, which are Vivid with that switch on.
const COLOURINGS: &[&str] =
    &["theme", "theme-soft", "theme-quiet", "theme-mono", "theme-hollow", "theme-red-up"];
const STYLES: &[&str] = &["candles", "heikin-ashi", "ohlc", "line", "none"];
const SESSIONS: &[&str] = &["regular", "extended"];
const CONTINUOUS: &[&str] = &["back-adjusted", "as-traded"];
const SPLITS: &[&str] = &["horizontal", "vertical"];
const CHART_SIDES: &[&str] = &["above", "below", "left", "right"];
const KINDS: &[&str] = &[
    "volume", "sma", "ema", "vwap", "bollinger", "volume_profile", "market_profile", "rsi", "macd", "atr",
    "stochastic", "session_times", "cvd", "volume_delta", "footprint", "large_orders",
];
/// What a large order's bubble is sized against.
const SIZE_AGAINST: &[&str] = &["visible", "session", "hours"];
/// The ranges Session Times offers ready made, and `custom`.
const RANGE_PRESETS: &[&str] = &["eth", "rth", "asia", "london", "new_york", "custom"];
/// What VWAP, a volume profile and a cumulative delta reset on, and
/// `never`, which only a cumulative delta takes: one running sum.
const ANCHORS: &[&str] = &["session", "week", "month", "quarter", "year", "never"];
const CVD_STYLES: &[&str] = &["candles", "line"];
const LINE_STYLES: &[&str] = &["solid", "dashed", "dotted"];
const PROFILE_STYLES: &[&str] = &["filled", "outline"];
const PROFILE_ALIGNS: &[&str] = &["left", "right"];
const TPO_STYLES: &[&str] = &["letters", "blocks"];
const PROFILE_METHODS: &[&str] = &["total", "delta"];
const VWAP_SOURCES: &[&str] = &["hlc3", "hl2", "ohlc4", "close"];
const SWITCHES: &[&str] = &["on", "off"];
/// Which other charts' drawings a chart shows; `on` and `off` are what the
/// switch it was took, read as `all` and `none`.
const SHOW_DRAWINGS: &[&str] = &["none", "chartbook", "all", "on", "off"];
/// The answers `config bars` gives and takes. `coloured`, `hollow` and
/// `red-up` are what a released version took: `coloured` is `vivid`, and the
/// other two are `vivid` with that switch on, on every chart.
const COLOURING: &[&str] = &["vivid", "soft", "quiet", "monochrome", "coloured", "hollow", "red-up"];
/// What a volume pane's bars may be painted from: the chart's own colouring
/// (`default`, or `chart` as a released version spelled it), or one of the
/// four colourings, Monochrome as one colour for both sides (`monochrome`
/// is `theme-mono`); and a delta volume profile's two sides, a cumulative
/// delta's and the order flow indicators': the colouring chosen in
/// Preferences, or one of the same four; and `custom`, each colour its own.
const VOLUME_COLOURINGS: &[&str] = &["default", "chart", "theme", "theme-soft", "theme-quiet", "theme-mono", "monochrome", "custom"];
const SORT_COLUMNS: &[&str] = &["symbol", "last", "change", "change_pct", "none"];
/// The kinds a drawing comes in, plus the one alias.
///
/// `circle` is offered as well as `ellipse` because the tool is called a
/// circle everywhere a person meets it — the button, its tooltip, the chart's
/// menu — and somebody who has read that and types it should not be refused
/// by a list that does not contain the word they were shown. Clap checks this
/// list before the parser sees anything, so an alias the engine understands
/// and the table does not is an alias nobody can use.
const DRAWING_KINDS: &[&str] =
    &["line", "hline", "arrow", "zigzag", "rect", "ellipse", "circle", "text", "profile", "vp", "avwap", "vwap", "fib", "fibonacci", "retracement", "fib-retracement", "rr", "risk-reward", "position"];
/// The side of a risk/reward.
const SIDES: &[&str] = &["long", "short"];
/// How a risk/reward writes its P&L: the charts' two ways, neither, or
/// whichever of the two the charts are set to.
const POSITION_PNL: &[&str] = &["default", "money", "r", "ticks", "hidden"];
/// Where a figure's label sits in it.
const PLACES: &[&str] = &[
    "center", "top", "bottom", "left", "right", "top-left", "top-right", "bottom-left",
    "bottom-right",
];
const ARROWS: &[&str] = &["none", "end", "start", "both"];
/// The shapes an arrowhead comes in.
const HEADS: &[&str] = &["filled", "open", "barb"];
/// Who else sees a drawing: the symbol's charts, or only the one it was
/// drawn on.
const SCOPES: &[&str] = &["shared", "local"];
/// How a drawing's anchor is written: a moment and a price.
const ANCHOR: &str = "WHEN,PRICE — a date `2026-09-01`, a moment `2026-09-01T14:30`, or unix seconds; then the price";
/// How a zig-zag's corners are written: one `--point` each, in order.
///
/// Its own flag rather than a list in one, because a corner is already a
/// pair with a comma in it and a list of pairs in one value is a thing
/// nobody can read back. Every other kind is `--from` and `--to`, which a
/// zig-zag keeps as its first corner and its last.
const POINT: &str =
    "a zig-zag's corner, once per corner and in order (two at least); \
     the same WHEN,PRICE as --from";

/// How a colour is written on the command line.
///
/// Both forms, because the app itself keeps them apart: a named swatch is
/// re-resolved every time the theme changes, and a hex is the one the user
/// picked and is never touched again. Offering only hex would quietly opt
/// every scripted indicator out of following the desktop's theme.
/// Where `skill install` writes, and how to send it somewhere else.
///
/// A flag rather than only an environment variable because a project's own
/// `.claude/skills` is a real place to want it, and because a test has to be
/// able to install the skill without writing into the configuration of
/// whoever is running the tests.
pub const SKILLS_DIR: &str =
    "one skills directory to use instead of any agent's own; \
     each agent is found through its own variable otherwise";

/// The three `skill` verbs take the same flags, so they are written once.
///
/// One per agent, plus the explicit directory. Every agent in
/// `cli::skill::KNOWN` has to appear here or nobody can ask for it by name, and
/// `every_agent_has_a_flag_that_selects_it` is what fails when one does not.
const AGENT_FLAGS: &[Flag] = &[
    Flag::switch("claude", "just Claude, whether or not it looks installed"),
    Flag::switch("codex", "just Codex, whether or not it looks installed"),
    Flag::valued("to", "DIR", SKILLS_DIR),
];

pub const COLOUR: &str =
    "a palette name — Blue, Amber, Violet, Teal, Rose, Green, Orange, Cyan, Neutral — \
     which follows the theme, or #rrggbb, which does not";

/// Everything `chart indicator` takes, and `template indicator` after the
/// first two: one list, so the two verbs cannot come to accept different
/// flags for the same parameter. The chartbook and the chart come first so a
/// template's verb can leave them off — it has no chart to name.
pub const INDICATOR_FLAGS: &[Flag] = &[
    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
    Flag::valued("chart", "CHART", CHART_SELECTOR),
    Flag::valued("id", "N", "which one, from `indicator list`: remove and set then need no KIND; `selected` for the one selected in the window"),
    Flag::switch("selected", "with list: only what is selected in the window"),
    Flag::valued("period", "N", "bars averaged: SMA, EMA, RSI, ATR, Bollinger; the stochastic's %K length"),
    Flag::valued("deviations", "F", "standard deviations the Bollinger bands sit at, 0-50"),
    Flag::valued("fast", "N", "bars the MACD's quick average covers"),
    Flag::valued("slow", "N", "bars the MACD's slow average covers; above --fast"),
    Flag::valued("signal", "N", "bars the MACD line is averaged over"),
    Flag::valued("signal-color", "COLOUR", "the MACD's signal line"),
    Flag::valued("signal-transparency", "F", "how much of the chart shows through the MACD's signal line, 0-1, or `default` to follow --transparency"),
    Flag::valued("signal-style", "STYLE", "how the MACD's signal line is drawn (default: as the MACD line)").of(LINE_STYLES),
    Flag::valued("k-smooth", "N", "bars the stochastic's %K is smoothed over"),
    Flag::valued("d-period", "N", "bars the stochastic's %D averages %K over"),
    Flag::valued("anchor", "WHEN", "what VWAP, the volume and market profiles and a cumulative delta reset on; never, a cumulative delta's alone, sums the whole history")
        .of(ANCHORS),
    Flag::valued("cvd-style", "HOW", "a cumulative delta drawn as candles of its running sum, or as a line").of(CVD_STYLES),
    Flag::valued("rows", "N", "volume profile rows, or `auto` to follow the instrument's own increment"),
    Flag::valued("tpo-minutes", "N", "how long a market profile's TPO periods are, 1-1440 minutes (default 30)"),
    Flag::valued("row-ticks", "N", "how many ticks tall a market profile's or a footprint's rows are, 1-10000, or `auto`: for a market profile the smallest round height that keeps a typical period within 60 rows, for a footprint a compact line's worth at the chart's price scale"),
    Flag::valued("tpo-style", "HOW", "a market profile's TPOs drawn as their periods' letters, or as blocks").of(TPO_STYLES),
    Flag::valued("open-close", "BOOL", "whether a market profile marks its open and its close: an arrow beside the TPO at its first bar's opening price and one beside the TPO at its last bar's closing price (on unless set off)").of(SWITCHES),
    Flag::valued("expand-last", "BOOL", "whether a market profile always draws its newest profile, the one forming, expanded: its TPOs laid out over time, a column for each TPO period at its bars (off unless set); `chart profile expand` expands any one").of(SWITCHES),
    Flag::valued("open-color", "COLOUR", "a market profile's open arrow, while marked; none gives back the theme's, a muted up colour"),
    Flag::valued("close-color", "COLOUR", "a market profile's close arrow, while marked; none gives back the theme's, a muted down colour"),
    Flag::valued("open-transparency", "F", "how much of the chart shows through a market profile's open arrow, 0-1, or `default` for solid"),
    Flag::valued("close-transparency", "F", "the same for a market profile's close arrow"),
    Flag::valued("value-area", "F", "the share of volume, or of a market profile's TPOs, the value area covers, 0-1"),
    Flag::valued("poc-color", "COLOUR", "the volume or market profile's point of control"),
    Flag::valued("profile-style", "HOW", "volume profile rows filled, or only their outline").of(PROFILE_STYLES),
    Flag::valued("align", "EDGE", "the edge of its period a volume or market profile grows from; right mirrors it. Each profile keeps its own, beside a market profile of the same period too: grown apart, the two are drawn back to back").of(PROFILE_ALIGNS),
    Flag::valued("profile-width", "F", "how much of its period a volume or market profile's longest row reaches, 0.1-1; of the space past the last bar for the live session aligned right. Profiles on one edge share their period side by side"),
    Flag::valued("profile-method", "WHAT", "what a volume profile's rows measure: all the volume at each price, or the ask volume less the bid volume, which needs a feed with volume at price").of(PROFILE_METHODS),
    Flag::valued("outline", "BOOL", "whether a filled volume profile, or a market profile's TPOs, wear an outline").of(SWITCHES),
    Flag::valued("poc", "BOOL", "whether a volume or market profile draws its point of control").of(SWITCHES),
    Flag::valued("last-only", "BOOL", "whether a volume or market profile draws only its newest period").of(SWITCHES),
    Flag::valued("outline-color", "COLOUR", "a volume or market profile's outline"),
    Flag::valued("outline-width", "F", "a volume or market profile's outline thickness in pixels"),
    Flag::valued("outline-style", "STYLE", "how a volume or market profile's outline is drawn").of(LINE_STYLES),
    Flag::valued("poc-width", "F", "a volume or market profile's point of control thickness in pixels (a market profile's is 2 unless set)"),
    Flag::valued("poc-style", "STYLE", "how a volume or market profile's point of control is drawn").of(LINE_STYLES),
    Flag::valued("transparency", "F", "how much of the chart shows through the line, or a volume or market profile's rows, 0-1: 0 is its colour solid, 1 invisible (default 0 for a line, 0.7 for a volume profile's rows and 0.05 for a market profile's letters)"),
    Flag::valued("value-area-transparency", "F", "the same for a volume or market profile's value area alone, while it is highlighted, or `default` to follow --transparency"),
    Flag::valued("outside-transparency", "F", "the same for the rows outside a volume or market profile's value area, while it is highlighted, or `default` to follow --transparency"),
    Flag::valued("outline-transparency", "F", "the same for a volume or market profile's outline, or `default` for its own (a market profile's is solid)"),
    Flag::valued("poc-transparency", "F", "the same for a volume or market profile's point of control, or `default` for its own"),
    Flag::valued("highlight-value-area", "BOOL", "whether a volume or market profile sets its value area apart from its other rows (on unless set); off draws every row alike").of(SWITCHES),
    Flag::valued("value-area-color", "COLOUR", "a volume or market profile's value area, while it is set apart; none gives it back the rows' own colour"),
    Flag::valued("up-color", "COLOUR", "volume bars of a rising session, or a cumulative delta's rises; given over a preset, it makes the colouring custom"),
    Flag::valued("down-color", "COLOUR", "volume bars of a falling session, or a cumulative delta's falls; given over a preset, it makes the colouring custom"),
    Flag::valued("up-transparency", "F", "how much of the chart shows through volume bars of a rising session, 0-1, or `default` to follow --opacity"),
    Flag::valued("down-transparency", "F", "the same for volume bars of a falling session"),
    Flag::valued("colouring", "COLOURING", "how a study painted in a colouring paints its two colours — volume bars, a cumulative delta's rises and falls, a delta volume profile's bought and sold rows, the buying and selling of a volume delta, a footprint or large orders: as the chart's bars (default, or chart), or in theme, theme-soft, theme-quiet or theme-mono (monochrome: one colour for both), worn swapped when the chart's bars are; custom paints each colour its own, starting from what was drawn, and a preset lets those colours go").of(VOLUME_COLOURINGS),
    Flag::valued("opacity", "F", "how solid volume bars are drawn, rising and falling alike, 0-1; 1 is fully opaque"),
    Flag::valued("d-color", "COLOUR", "the stochastic's %D line"),
    Flag::valued("d-transparency", "F", "how much of the chart shows through the stochastic's %D line, 0-1, or `default` to follow --transparency"),
    Flag::valued("d-style", "STYLE", "how the stochastic's %D line is drawn (default: as %K)").of(LINE_STYLES),
    Flag::valued("color", "COLOUR", "the line, the volume profile's background, the market profile's letters and blocks, or a Session Times range's shading"),
    Flag::valued("width", "F", "line thickness; 0 draws no line at all"),
    Flag::valued("line-style", "STYLE", "how the line is drawn").of(LINE_STYLES),
    Flag::valued("style", "STYLE", "the older name of --line-style").of(LINE_STYLES),
    Flag::valued("height", "F", "share of the chart a pane takes, 0.05-0.95: volume, cumulative delta, volume delta, RSI, MACD, ATR, stochastic"),
    Flag::valued("overbought", "F", "the RSI or stochastic level drawn across the top, 0-100"),
    Flag::valued("oversold", "F", "the RSI or stochastic level drawn across the bottom, 0-100 and below overbought"),
    Flag::valued("bands", "LIST", "which bands are drawn: 1,2,3 for a VWAP, 1 or none for a Bollinger"),
    Flag::valued("band-alpha", "F", "how solid a band's shading is, 0-1"),
    Flag::valued("band-transparency", "F", "how much of the chart shows through a band's edges, 0-1, or `default` for solid"),
    Flag::valued("add-range", "RANGE", "Session Times: add a range, and set what follows on it").of(RANGE_PRESETS),
    Flag::valued("remove-range", "N", "Session Times: take away the range with this number, from 1"),
    Flag::valued("range", "N", "Session Times: which range the flags that follow change, from 1"),
    Flag::valued("name", "TEXT", "a range's name"),
    Flag::valued("from", "TIME", "where a range starts, in the chart's time zone unless --zone: 9am, 09:30, 2130"),
    Flag::valued("to", "TIME", "where a range ends; before --from runs past midnight"),
    Flag::valued("zone", "ZONE", "the clock a range keeps: an IANA name, or `chart` for the chart's own"),
    Flag::valued("shade-alpha", "F", "how solid a range's shading is, 0-1; every range, unless one is named"),
    Flag::valued("buy-color", "COLOUR", "buying in a delta volume profile, a volume delta, a footprint or large orders; given over a preset, it makes the colouring custom, selling kept as drawn; none lets it go"),
    Flag::valued("sell-color", "COLOUR", "selling in a delta volume profile, a volume delta, a footprint or large orders; given over a preset, it makes the colouring custom, buying kept as drawn; none lets it go"),
    Flag::valued("buy-transparency", "F", "how much of the chart shows through buying in a volume delta, a footprint or large orders, 0-1, or `default` for its own (0 for a volume delta, 0.15 for a footprint's strongest row, 0.65 for bubbles)"),
    Flag::valued("sell-transparency", "F", "the same for selling"),
    Flag::valued("intensity", "BOOL", "whether a footprint's rows are filled more solidly the bigger their delta against the biggest row they are sized against, --size-against (on unless set off); off fills every row alike").of(SWITCHES),
    Flag::valued("numbers", "BOOL", "whether a footprint writes each row's delta in it (on unless set off); off draws the rows alone").of(SWITCHES),
    Flag::valued("profile", "BOOL", "whether a footprint draws each bar's volume profile at its left, everything traded at each row's prices, the narrow bar and the delta rows moved right of it (off unless set on)").of(SWITCHES),
    Flag::valued("profile-color", "COLOUR", "a footprint's volume profile's colour, or `default` for the theme's blue"),
    Flag::valued("profile-transparency", "F", "how much of the chart shows through a footprint's volume profile, 0-1, or `default` (0.45 at its strongest row)"),
    Flag::valued("profile-numbers", "BOOL", "whether a footprint's volume profile writes each row's total in it (on unless set off)").of(SWITCHES),
    Flag::valued("rth-threshold", "N", "the size, in contracts, an order in regular hours has to be bigger than to be a large order (default 50)"),
    Flag::valued("eth-threshold", "N", "the same outside regular hours (default 20)"),
    Flag::valued("size-against", "WHAT", "what a large order's bubble, or a footprint's rows, are sized against: the biggest on screen, the session's, or the session's regular or extended hours' (default session for large orders, visible for a footprint)").of(SIZE_AGAINST),
    Flag::valued("combine", "BOOL", "whether prints of one moment and one side count as one large order, their sizes added (on unless set off)").of(SWITCHES),
    Flag::valued("visible", "BOOL", "draw it at all").of(SWITCHES),
    Flag::valued("legend", "BOOL", "name it in the chart's legend; off by default for session_times").of(SWITCHES),
];

pub const SURFACE: &[Noun] = &[
    Noun {
        name: "status",
        about: "What the app has open right now",
        local: false,
        verbs: &[Verb {
            name: "show",
            about: "The open chartbook, the focused chart, and what else is arranged around it",
            args: &[],
            flags: &[],
            example: "omacharts status show --json",
            json: true,
            writes: false,
            workspace: true,
        }],
    },
    Noun {
        name: "windows",
        about: "The windows: each a collection of desks, showing one at a time. What is said of a window here, its symbol, \
                linked charts, feeds and account, is that desk's",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every window: its id, its title, which is its symbol unless it was given one \
                        (custom), how many of its charts are linked to that symbol, the chartbook it shows, the data feeds it charts from, the \
                        account it trades in, and which was used last, which is the one a command acts \
                        on; `omacharts windows` alone does the same",
                args: &[],
                flags: &[],
                example: "omacharts windows list --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "new",
                about: "Open a copy of a window, as New window does: the same chartbooks, symbols, \
                        rail and symbol of its own, which from then on moves on its own. Of the window \
                        used last, or the one --window names",
                args: &[],
                flags: &[],
                example: "omacharts windows new",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "symbol",
                about: "Set a desk's symbol, as a click in its sidebar does: every linked chart in \
                        every chartbook of the desk shows it, and the window is titled by it; no \
                        other window is touched. Of the window used last, or the one --window names",
                args: &[
                    Arg::req("SYMBOL", "the ticker, or the ticker and its venue: SAP DE and SAP.DE are one"),
                    Arg::opt("SUFFIX", "the venue suffix for a listing abroad, such as DE"),
                ],
                flags: &[],
                example: "omacharts windows symbol NQ",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "link",
                about: "Link every chart in every chartbook of a desk, each taking the desk's \
                        symbol, or unlink them all, each keeping what it shows",
                args: &[Arg::req("STATE", "on to link every chart, off to unlink them").of(SWITCHES)],
                flags: &[],
                example: "omacharts windows link on",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "rename",
                about: "Give a window a title of its own, as Rename window… does: it is called that \
                        whatever it charts. An empty or missing title takes it away, and the window is \
                        named after its symbol again. Of the window used last, or the one --window names",
                args: &[Arg::opt("TITLE", "the window's title; \"\" or nothing for its symbol")],
                flags: &[],
                example: "omacharts windows rename Metals",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "close",
                about: "Close a window and forget it, as Close window does: it does not come back next launch",
                args: &[Arg::req("WINDOW", "the window, by its title or id")],
                flags: &[],
                example: "omacharts windows close Metals",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "focus",
                about: "Raise a window, which makes it the one used last",
                args: &[Arg::req("WINDOW", "the window, by its title or id")],
                flags: &[],
                example: "omacharts windows focus 1",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "desks",
        about: "The desks of a window, tabs along its top: each a collection of chartbooks with a sidebar, \
                feeds, trading account and symbol of its own, one on screen at a time",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every desk of the window used last, or the one --window names, in the order of the tabs: its id, its name, which is its symbol unless it was given one (custom), its symbol, how many chartbooks it has, and which is on screen; --json adds the chartbook it shows, its linked charts, its feeds and its account; `omacharts desks` alone does the same",
                args: &[],
                flags: &[],
                example: "omacharts desks list --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "new",
                about: "Open a fresh desk beside the one on screen and show it, as New desk does: one chartbook of one chart, on the same symbol, feeds and account",
                args: &[Arg::opt("NAME", "what to call it; its symbol when left out")],
                flags: &[],
                example: "omacharts desks new Metals",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "duplicate",
                about: "Copy a desk into one beside it and show the copy, as Duplicate desk does: the same chartbooks, charts, indicators, sidebar, feeds and account, which from then on are its own",
                args: &[
                    Arg::opt("DESK", "the desk, by its name or id; the one on screen when left out"),
                    Arg::opt("NAME", "what to call the copy; the desk's name and \"copy\" when left out"),
                ],
                flags: &[],
                example: "omacharts desks duplicate Index Tech",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "show",
                about: "Put a desk on screen, as a click on its tab does",
                args: &[Arg::req("DESK", "the desk, by its name or id")],
                flags: &[],
                example: "omacharts desks show 1",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "rename",
                about: "Give a desk a name, which it is called whatever it charts. An empty or missing name takes it away, and the desk is named after its symbol again",
                args: &[Arg::req("DESK", "the desk, by its name or id"), Arg::opt("NAME", "the desk's name; \"\" or nothing for its symbol")],
                flags: &[],
                example: "omacharts desks rename 1 Index",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "symbol",
                about: "Set a desk's symbol, as a click in its sidebar does: every linked chart in every chartbook of it shows it, and no other desk is touched. Of the desk on screen, or the one --desk names",
                args: &[
                    Arg::req("SYMBOL", "the ticker, or the ticker and its venue: SAP DE and SAP.DE are one"),
                    Arg::opt("SUFFIX", "the venue suffix for a listing abroad, such as DE"),
                ],
                flags: &[],
                example: "omacharts desks symbol GC",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "link",
                about: "Link every chart in every chartbook of a desk, each taking the desk's symbol, or unlink them all, each keeping what it shows. Of the desk on screen, or the one --desk names",
                args: &[Arg::req("STATE", "on to link every chart, off to unlink them").of(SWITCHES)],
                flags: &[],
                example: "omacharts desks link on",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "move",
                about: "Put a desk at another place in the row of tabs",
                args: &[Arg::req("DESK", "the desk, by its name or id"), Arg::req("POSITION", "which tab it becomes, 1 being the first")],
                flags: &[],
                example: "omacharts desks move Metals 1",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "close",
                about: "Close a desk and its chartbooks, as Close desk does. `desks reopen` brings it back. The only desk of a window is refused",
                args: &[Arg::req("DESK", "the desk, by its name or id")],
                flags: &[],
                example: "omacharts desks close Metals",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "reopen",
                about: "Bring back the desk closed last, as it was, as Ctrl+Z does; again, the one closed before it. Needs the window it was closed in, still open",
                args: &[],
                flags: &[],
                example: "omacharts desks reopen",
                json: true,
                writes: true,
                workspace: true,
            },
        ],
    },
    Noun {
        name: "symbol",
        about: "Search the instrument inventory",
        local: false,
        verbs: &[
            Verb {
                name: "search",
                about: "Find instruments matching a query, best first",
                args: &[Arg::req("QUERY", "what to look for: a ticker or part of a name")],
                flags: &[Flag::valued("limit", "N", "how many to show (default 10)")],
                example: "omacharts symbol search semiconductor --limit 5",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "show",
                about: "Everything known about one instrument",
                args: &[
                    Arg::req("SYMBOL", "the ticker, or the ticker and its venue: SAP DE and SAP.DE are one; or arithmetic on symbols, GC/SI or TNX-FVX"),
                    Arg::opt("SUFFIX", "the venue suffix for a listing abroad, such as DE"),
                ],
                flags: &[],
                example: "omacharts symbol show SAP DE",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "contracts",
                about: "The dated contracts of a futures root, soonest first, with the front month marked",
                args: &[Arg::req("ROOT", "a futures root, such as ES")],
                flags: &[],
                example: "omacharts symbol contracts ES",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "quote",
                about: "The last price of one instrument, from a chart of it on screen when there is one, else as last fetched; no feed here gives a bid or an ask, so they are null",
                args: &[
                    Arg::req(
                        "SYMBOL",
                        "the ticker, or the ticker and its venue: SAP DE and SAP.DE are one",
                    ),
                    Arg::opt(
                        "SUFFIX",
                        "the venue suffix for a listing abroad, such as DE",
                    ),
                ],
                flags: &[],
                example: "omacharts symbol quote ES",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "refresh",
                about: "Fetch the newest US listings now rather than at the daily check, and say when they \
                        were built and how many there are. An open window searches them at once",
                args: &[],
                flags: &[],
                example: "omacharts symbol refresh",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "watchlist",
        about: "Watchlists and the symbols in them",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every watchlist, in the order the app shows them",
                args: &[],
                flags: &[],
                example: "omacharts watchlist list --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "show",
                about: "One watchlist's sections and symbols",
                args: &[Arg::opt("LIST", SELECTOR)],
                flags: &[],
                example: "omacharts watchlist show Semis",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "create",
                about: "Make an empty watchlist",
                args: &[Arg::req("NAME", "what to call it")],
                flags: &[],
                example: "omacharts watchlist create Semis",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "rename",
                about: "Give a watchlist a different name",
                args: &[Arg::req("LIST", SELECTOR), Arg::req("NAME", "the new name")],
                flags: &[],
                example: "omacharts watchlist rename Semis Semiconductors",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "delete",
                about: "Remove a watchlist and everything in it",
                args: &[Arg::req("LIST", SELECTOR)],
                flags: &[],
                example: "omacharts watchlist delete Semis",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "add",
                about: "Put symbols in a watchlist",
                args: &[Arg::req("LIST", SELECTOR), Arg::many("SYMBOL", "one or more tickers, such as NVDA, 2330.TW, the ratio GC/SI or the spread TNX-FVX")],
                flags: &[
                    Flag::valued("section", "NAME", "put them in this section rather than at the top"),
                    Flag::valued("suffix", "S", "venue suffix, applied to every symbol given"),
                ],
                example: "omacharts watchlist add Semis NVDA AMD AVGO TSM MU",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "remove",
                about: "Take symbols out of a watchlist",
                args: &[Arg::req("LIST", SELECTOR), Arg::many("SYMBOL", "one or more tickers, such as NVDA or 2330.TW")],
                flags: &[
                    Flag::valued("section", "NAME", "only from this section"),
                    Flag::valued("suffix", "S", "venue suffix, applied to every symbol given"),
                ],
                example: "omacharts watchlist remove Semis MU",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "move",
                about: "Move a symbol into another section, or to another place in its own",
                args: &[
                    Arg::req("LIST", SELECTOR),
                    Arg::req("SYMBOL", "the ticker to move"),
                ],
                flags: &[
                    Flag::valued(
                        "section",
                        "SECTION",
                        "the section to move it into (default: leave it in the one it is in)",
                    ),
                    Flag::valued(
                        "before",
                        "SYMBOL",
                        "land in front of this symbol rather than at the end",
                    ),
                    Flag::valued(
                        "from",
                        "SECTION",
                        "which section to take it out of, when it is in more than one",
                    ),
                    Flag::valued("suffix", "S", "venue suffix of the symbol being moved"),
                ],
                example: "omacharts watchlist move Semis MU --section Energy",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "sort",
                about: "How a watchlist is sorted within each section, as its headers sort it",
                args: &[
                    Arg::req("LIST", SELECTOR),
                    Arg::opt("COLUMN", "a column, or `none` for its own order; omit to read it")
                        .of(SORT_COLUMNS),
                ],
                flags: &[Flag::switch("descending", "high to low, or Z to A")],
                example: "omacharts watchlist sort Semis change_pct --descending",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "export",
                about: "Write watchlists out as a file another machine can import",
                args: &[Arg::any("LIST", "only these watchlists (default: every one)")],
                flags: &[],
                example: "omacharts watchlist export",
                json: false,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "import",
                about: "Bring in watchlists exported elsewhere, adding what is missing",
                args: &[Arg::req("FILE", "a file from `watchlist export`, or `-` for stdin")],
                flags: &[Flag::switch(
                    "replace",
                    "make each imported watchlist exactly as exported, instead of adding to it",
                )],
                example: "omacharts watchlist import watchlists.json",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "feed",
                about: "The default watchlist with quotes, as the bar widget reads it",
                args: &[],
                flags: &[Flag::switch("refresh", "fetch quotes that have gone stale first")],
                example: "omacharts watchlist feed --refresh",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "section",
        about: "The named groups inside a watchlist",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "The sections of one watchlist",
                args: &[Arg::opt("LIST", SELECTOR)],
                flags: &[],
                example: "omacharts section list Default",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "create",
                about: "Add a section to a watchlist",
                args: &[Arg::req("LIST", SELECTOR), Arg::req("NAME", "what to call it")],
                flags: &[],
                example: "omacharts section create Default Energy",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "rename",
                about: "Give a section a different name",
                args: &[
                    Arg::req("LIST", SELECTOR),
                    Arg::req("SECTION", SELECTOR),
                    Arg::req("NAME", "the new name"),
                ],
                example: "omacharts section rename Default Energy Oil",
                flags: &[],
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "delete",
                about: "Remove a section and the symbols in it",
                args: &[Arg::req("LIST", SELECTOR), Arg::req("SECTION", SELECTOR)],
                flags: &[],
                example: "omacharts section delete Default Energy",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "promote",
                about: "Turn a section into a watchlist of its own",
                args: &[Arg::req("LIST", SELECTOR), Arg::req("SECTION", SELECTOR)],
                flags: &[],
                example: "omacharts section promote Default Energy",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "order",
                about: "Put a watchlist's sections in this order",
                args: &[
                    Arg::req("LIST", SELECTOR),
                    Arg::many(
                        "SECTION",
                        "the sections, first to last; any left out keep their order behind them",
                    ),
                ],
                flags: &[],
                example: "omacharts section order Default Metals Energy",
                json: true,
                writes: true,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "chartbook",
        about: "Saved arrangements of charts",
        local: false,
        verbs: &[
            Verb {
                name: "screenshot",
                about: "Save a PNG of the open chartbook: every chart, as laid out",
                args: &[],
                flags: &[
                    Flag::valued(
                        "output",
                        "PATH",
                        "the file to write, or a folder to name it in \
                         (default: the configured folder)",
                    ),
                    Flag::switch("clipboard", "also copy the image, as the window's own key does"),
                ],
                example: "omacharts chartbook screenshot --output /tmp/book.png",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "list",
                about: "Every chartbook, and which one is open",
                args: &[],
                flags: &[],
                example: "omacharts chartbook list --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "show",
                about: "One chartbook: its charts, their symbols and its watchlist",
                args: &[Arg::opt("BOOK", SELECTOR)],
                flags: &[],
                example: "omacharts chartbook show Macro",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "create",
                about: "Make a chartbook holding one chart, or built from a chartbook template",
                args: &[Arg::req("NAME", "what to call it")],
                flags: &[
                    Flag::valued("watchlist", "LIST", "the watchlist it shows (default: the current one)"),
                    Flag::valued("symbol", "SYMBOL", "what its first chart opens on"),
                    Flag::valued(
                        "template",
                        "TEMPLATE",
                        "a chartbook template to build it from and keep it on; every chart opens on --symbol",
                    ),
                    Flag::switch("switch", "make it the open chartbook"),
                ],
                example: "omacharts chartbook create Semis --watchlist Semis --symbol NVDA --switch",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "rename",
                about: "Give a chartbook a different name",
                args: &[Arg::req("BOOK", SELECTOR), Arg::req("NAME", "the new name")],
                flags: &[],
                example: "omacharts chartbook rename Macro Rates",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "delete",
                about: "Remove a chartbook and its charts",
                args: &[Arg::req("BOOK", SELECTOR)],
                flags: &[],
                example: "omacharts chartbook delete Semis",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "switch",
                about: "Open a chartbook",
                args: &[Arg::req("BOOK", SELECTOR)],
                flags: &[],
                example: "omacharts chartbook switch Macro",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "watchlist",
                about: "Choose which watchlist a chartbook shows",
                args: &[Arg::req("BOOK", SELECTOR), Arg::req("LIST", SELECTOR)],
                flags: &[],
                example: "omacharts chartbook watchlist Semis Semis",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "link",
                about: "Link every chart in a chartbook, each taking the desk's symbol, or unlink \
                        them all, each keeping what it shows; as Link all charts and Unlink all charts \
                        on its tab do",
                args: &[
                    Arg::req("STATE", "on to link every chart, off to unlink them").of(SWITCHES),
                    Arg::opt("BOOK", SELECTOR),
                ],
                flags: &[],
                example: "omacharts chartbook link off Scalping",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "duplicate",
                about: "Copy a chartbook, charts, settings, drawings and chartbook template and all, \
                        next to it; the copy shows the default watchlist",
                args: &[Arg::opt("BOOK", SELECTOR)],
                flags: &[
                    Flag::valued("name", "NAME", "what to call the copy (default: the name and \"copy\")"),
                    Flag::switch("switch", "make the copy the open chartbook"),
                ],
                example: "omacharts chartbook duplicate --name \"Macro 2\" --switch",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "sidebar",
                about: "Whether a chartbook shows the sidebar, its watchlist down the right; \
                        the corner button and Ctrl+Shift+B do the same",
                args: &[Arg::opt("STATE", "omit to read it").of(SWITCHES)],
                flags: &[Flag::valued("book", "BOOK", "which chartbook (default: the open one)")],
                example: "omacharts chartbook sidebar off",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "template",
                about: "Chartbook templates: a chartbook's layout and what each chart draws, under \
                        a name; every change to a chartbook on one reaches the others on it",
                args: &[
                    Arg::req("ACTION", "list them; save the chartbook as a new one; apply one, or \
                                        `none` to let go of it; rename or delete one")
                        .of(&["list", "save", "apply", "rename", "delete"]),
                    Arg::opt("TEMPLATE", BOOK_TEMPLATE_SELECTOR),
                    Arg::opt("NAME", "the new name, for rename"),
                ],
                flags: &[Flag::valued("book", "BOOK", "which chartbook (default: the open one)")],
                example: "omacharts chartbook template save Grid",
                json: true,
                writes: true,
                workspace: true,
            },
        ],
    },
    Noun {
        name: "chart",
        about: "The charts inside a chartbook",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "The charts in a chartbook, with the ids the other verbs take",
                args: &[],
                flags: &[Flag::valued("book", "BOOK", "which chartbook (default: the open one)")],
                example: "omacharts chart list --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "bars",
                about: "A chart's last bars as it holds them on screen, oldest first: time, open, high, low, close and volume",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued(
                        "last",
                        "N",
                        "how many bars, the newest of them (default 20)",
                    ),
                    Flag::switch("heikin-ashi", "as Heikin Ashi candles, the way a chart of that style draws them, in place of the real bars"),
                ],
                example: "omacharts chart bars --chart pos:0 --last 50 --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "values",
                about: "A chart's indicators in numbers, as drawn: with no bars named, each one's latest — a line's value, a VWAP's and its bands', a volume profile's point of control and value area, the newest bar's footprint and large orders — and the chart's levels; with --last, --from or --visible, every one of those bars' readings, in the field names of the omacharts-studies type the indicator reads as (value; line, signal and histogram; k and d; center and bands; open, high, low and close of a delta), whole periods' profiles, each bar's footprint row by row, and each large order",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("indicator", "KIND", "only indicators of this kind; once per kind. footprint reads the chart's volume at price whether a footprint is drawn or not").of(KINDS).repeating(),
                    Flag::valued("id", "N", "only the indicator with this id, from `chart indicator list`; once per indicator").repeating(),
                    Flag::valued("last", "N", "every reading of the last N bars, the forming one among them, 1-10000"),
                    Flag::valued("from", "WHEN", "every reading from this bar, 2026-09-01 or 2026-09-01T14:30 in the chart's clock, or unix seconds"),
                    Flag::valued("to", "WHEN", "with --from: up to this moment, not including it (default: the newest bar)"),
                    Flag::switch("visible", "every reading of the bars on screen"),
                    Flag::valued("row-ticks", "auto|N", "ticks a footprint's rows hold; auto, the default, is the step it draws"),
                    Flag::switch("footprint", "the same as --indicator footprint"),
                ],
                example: "omacharts chart values --chart pos:0 --indicator footprint --last 5 --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "context",
                about: "Everything the open chartbook's charts hold over a stretch of time, as one JSON object for an agent to read: a note, the range, and for each chart its settings, bars, indicator readings, drawings, fills and compared markets. The chart it was asked on is marked as selected, and a chart with longer bars than it brings a screenful of them, with those in the range told apart. The time range tool (Ctrl+Shift+C) copies the same",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one, the only one whose charts hold their bars)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("from", "WHEN", "where the range starts, 2026-09-01 or 2026-09-01T14:30 in the chart's clock, or unix seconds; always needed"),
                    Flag::valued("to", "WHEN", "where it ends, not including that moment (default: the end of the newest bar)"),
                    Flag::valued("note", "TEXT", "what to say about it, carried in the JSON"),
                    Flag::switch("clipboard", "put it on the clipboard too"),
                ],
                example: "omacharts chart context --from 2026-09-01T09:30 --to 2026-09-01T10:30 --note why-the-turn",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "stream",
                about: "A chart's indicators as the market moves, one JSON object a line: a snapshot of the newest bar's readings, then an update each time the bar changes, at most every --every milliseconds, and a close with the final readings of each bar as it closes. The readings are those of `chart values --last 1`, in the same field names. Reads what the chart has already worked out, drawing nothing; runs until --count, --for, the window closing or the reader going away",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("indicator", "KIND", "only indicators of this kind; once per kind. footprint reads the chart's volume at price whether a footprint is drawn or not").of(KINDS).repeating(),
                    Flag::valued("id", "N", "only the indicator with this id, from `chart indicator list`; once per indicator").repeating(),
                    Flag::valued("row-ticks", "auto|N", "ticks a footprint's rows hold; auto, the default, is the step it draws"),
                    Flag::switch("footprint", "the same as --indicator footprint"),
                    Flag::valued("every", "MS", "an update at most this often, in milliseconds (default 250; 0 every change). A close is never held back"),
                    Flag::valued("count", "N", "stop after this many updates and closes"),
                    Flag::valued("for", "SECONDS", "stop after this long"),
                ],
                example: "omacharts chart stream --chart pos:0 --indicator vwap --indicator footprint --every 0",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "split",
                about: "Divide a chart in two, copying what it shows",
                args: &[Arg::req("DIRECTION", "which way to divide it").of(SPLITS)],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                ],
                example: "omacharts chart split horizontal",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "close",
                about: "Remove a chart, giving its space to its neighbour",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                ],
                example: "omacharts chart close --chart 2",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "move",
                about: "Put a chart on a side of another, dividing that one for it, or along a side of the whole layout, as dragging it by its symbol does",
                args: &[
                    Arg::req("SIDE", "which side of the target it goes on").of(CHART_SIDES),
                    Arg::req("TARGET", "the chart it goes beside, `pos:N` or an id, or `layout` for a side of all the charts"),
                ],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                ],
                example: "omacharts chart move below pos:0 --chart pos:1",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "swap",
                about: "Trade the places of two charts, as dropping one in the middle of the other does",
                args: &[Arg::req("TARGET", "the chart it trades places with, `pos:N` or an id")],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                ],
                example: "omacharts chart swap pos:1 --chart pos:0",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "focus",
                about: "Make a chart the one the keyboard and the menus act on",
                args: &[Arg::req("CHART", CHART_SELECTOR)],
                flags: &[Flag::valued("book", "BOOK", "which chartbook (default: the open one)")],
                example: "omacharts chart focus 2",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "range",
                about: "Go to a date and keep the window, or show a span or a custom range, on the focused chart, as Go to (Ctrl+G) does",
                args: &[Arg::req("RANGE", "a date, which keeps the window (oct 22, 2026/10/22, yesterday, last fri, 3 weeks ago); a span back from today (6m, 3w, ytd, 2025, 2025/03, all); or a custom range, two ends joined by : or .. with either end optional (3 weeks ago:, oct 1:oct 22, 2025:, and -6m:-1m after --). One with a space in it goes in quotes")],
                flags: &[Flag::valued("resolution", "TF", "show it at this resolution of time whether or not it fits, such as 1W")],
                example: "omacharts chart range ytd",
                json: false,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "set",
                about: "Change what a chart shows",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("title", "TITLE", "the chart title, shown in its header; \"\" for none"),
                    Flag::valued("symbol", "SYMBOL", "the instrument to chart, such as AAPL, 2330.TW, the ratio GC/SI, the spread TNX-FVX or any arithmetic, (SPY+QQQ)/2"),
                    Flag::valued("suffix", "S", "its venue suffix, for a listing abroad"),
                    Flag::valued("resolution", "TF", "such as 5m, 1h, 1D, 1W, or 100v and 8r for volume and range bars"),
                    Flag::valued("style", "STYLE", "how bars are drawn, or `none` to hide them").of(STYLES),
                    Flag::valued("thickness", "PX", "how many pixels wide OHLC bars are drawn, from 1 to 4"),
                    Flag::valued(
                        "bars",
                        "BOOL",
                        "hide the bars, or show them again in the style they had",
                    )
                    .of(SWITCHES),
                    Flag::valued("colouring", "COLOURING", "which of the theme's palettes the bars are painted from").of(COLOURINGS),
                    Flag::valued("hollow-up", "BOOL", "draw a rising body as an outline").of(SWITCHES),
                    Flag::valued("swap-colours", "BOOL", "swap the colouring's up and down, red for a rise")
                        .of(SWITCHES),
                    Flag::valued("session", "SESSION", "which hours to include").of(SESSIONS),
                    Flag::valued(
                        "continuous",
                        "JOIN",
                        "how a futures root's months are joined at the rolls, on a feed that stitches them",
                    )
                    .of(CONTINUOUS),
                    Flag::valued(
                        "link",
                        "BOOL",
                        "linked to the desk's symbol, which every linked chart in the window shows: on takes \
                         it, and --symbol on a linked chart moves the window and every linked chart in it; \
                         off keeps what the chart shows, and changes only with --symbol",
                    )
                    .of(SWITCHES),
                    Flag::valued("grid", "BOOL", "draw the grid").of(&["on", "off"]),
                    Flag::valued(
                        "show-drawings",
                        "WHICH",
                        "drawings from other charts of its symbol: none (Hide), chartbook (This chartbook: the charts in its own chartbook) or all (All chartbooks); on and off are all and none",
                    )
                    .of(SHOW_DRAWINGS),
                    Flag::valued("send-drawings", "BOOL", "whether what is drawn here goes to the symbol's other charts")
                        .of(SWITCHES),
                    Flag::valued("auto-scale", "BOOL", "fit the price axis to the visible bars, or hold it still")
                        .of(&["on", "off"]),
                    Flag::valued("log-scale", "BOOL", "draw the price axis logarithmic, or linear")
                        .of(&["on", "off"]),
                    Flag::valued("indicators", "BOOL", "draw the chart's indicators, or hide them all")
                        .of(&["on", "off"]),
                    Flag::valued("legend", "BOOL", "show the legend naming the chart's indicators, or none of it")
                        .of(SWITCHES),
                    Flag::valued("drawings", "BOOL", "draw the chart's drawings, its own and the shared, or hide them all")
                        .of(&["on", "off"]),
                    Flag::valued(
                        "template",
                        "TEMPLATE",
                        "show a chart template's indicators in place of the chart's own, or \
                         `none` for no indicators at all; a name or id:N",
                    ),
                    Flag::valued(
                        "feed",
                        "FEED",
                        "the data feed it is drawn from, by id or name as `provider list` gives them, or `default` \
                         to follow its account's own feed and else the order",
                    ),
                    Flag::valued(
                        "account",
                        "ACCOUNT",
                        "the trading account its orders go to, or `default`; its name, its number or login/number. \
                         An account of another login brings that login's own data feed, when it serves the chart",
                    ),
                    Flag::valued("quantity", "N", "what its orders are for: one of the quantities its Qty offers"),
                    Flag::valued(
                        "order-template",
                        "TEMPLATE",
                        "the order template its orders are bracketed with, by name or id:N, or `none`",
                    ),
                    Flag::valued(
                        "trading-symbol",
                        "SYMBOL",
                        "trade this instead of what it charts, MES on an ES chart, or `none`",
                    ),
                    Flag::valued("show-fills", "BOOL", "mark the account's fills on it").of(SWITCHES),
                ],
                example: "omacharts chart set --symbol NVDA --resolution 1h --style candles",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "indicator",
                about: "Add, remove, list or reconfigure a chart's indicators",
                args: &[
                    Arg::req("ACTION", "what to do; kinds lists every kind there is, with the flags that set it and its defaults").of(&["list", "add", "remove", "set", "kinds"]),
                    Arg::opt("KIND", "the indicator: for add, and for remove and set without --id").of(KINDS),
                ],
                flags: INDICATOR_FLAGS,
                example: "omacharts chart indicator add sma --period 200 --color Amber --style dashed",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "compare",
                about: "Compare other markets with a chart's own, as lines in percent from one bar; list, add or remove them, or say where they are measured from",
                args: &[
                    Arg::req("ACTION", "what to do").of(&["list", "add", "remove", "set", "clear"]),
                    Arg::any("SYMBOL", "the markets, for add and remove: tickers such as GC, NQ or BTC-USD"),
                ],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued(
                        "from",
                        "WHEN",
                        "the bar every line is 0% at: a date `2026-01-02`, a moment `2026-01-02T14:30`, \
                         unix seconds, or `left` for the first bar on screen, which follows scrolling",
                    ),
                    Flag::valued("lines-only", "BOOL", "draw the chart's own bars as a line like the others")
                        .of(&["on", "off"]),
                    Flag::valued("color", "COLOUR", "the colour of the markets named: a palette name, #rrggbb, or `auto` for the theme's next"),
                ],
                example: "omacharts chart compare add GC NQ BTC-USD --from 2026-01-02",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "screenshot",
                about: "Save a PNG of the focused chart, as it looks on screen",
                args: &[],
                flags: &[
                    Flag::valued(
                        "output",
                        "PATH",
                        "the file to write, or a folder to name it in \
                         (default: the configured folder)",
                    ),
                    Flag::switch("clipboard", "also copy the image, as the window's own key does"),
                ],
                example: "omacharts chart screenshot --output /tmp/chart.png",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "drawing",
                about: "Draw a line, a box, a circle, words or a trade's risk and reward on the chart's symbol; label any of them; list, move, restyle or remove what is drawn; edit the nine configurations",
                args: &[
                    Arg::req("ACTION", "what to do")
                        .of(&["list", "add", "set", "remove", "clear", "configs", "configure", "reset-configs"]),
                    Arg::opt("KIND", "a line or a box between two anchors, a circle in the box they make, a volume profile of the bars between them, words at the first, an anchored VWAP from the first, a Fibonacci retracement of the swing from the first to the second, or a risk/reward (rr) entered at the first and stopped at the second's price")
                        .of(DRAWING_KINDS),
                ],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("id", "N", "which drawing, from `drawing list`; for set and remove, which then need no KIND. `selected` for the one selected in the window"),
                    Flag::switch("selected", "with list: only what is selected in the window"),
                    Flag::valued("from", "ANCHOR", ANCHOR),
                    Flag::valued("to", "ANCHOR", ANCHOR),
                    Flag::valued("point", "ANCHOR", POINT).repeating(),
                    Flag::valued("config", "N", "the configuration, 1-9, a drawing follows, or the one to configure"),
                    Flag::valued("color", "COLOUR", "a line's colour, a box's edge, or a risk/reward's entry: a preset name or #rrggbb"),
                    Flag::valued("color-transparency", "F", "how much of the chart shows through a line, a box's edge or an anchored VWAP's line, 0-1, or `default` for its own (solid for a line, 0.65 for a box's edge, 0.3 for a retracement's levels)"),
                    Flag::valued("width", "F", "a line's thickness in pixels, or a box's edge, or every level of a retracement; 0 leaves an anchored VWAP only its bands"),
                    Flag::valued("arrow", "WHERE", "which ends of a line wear an arrowhead").of(ARROWS),
                    Flag::valued("head", "SHAPE", "the arrowhead's shape").of(HEADS),
                    Flag::valued("border", "BOOL", "whether a box or an ellipse has an edge, or a filled volume profile an outline").of(SWITCHES),
                    Flag::valued("line-style", "STYLE", "how a line, a box's or an ellipse's edge, a volume profile's outline or an anchored VWAP's line is drawn").of(LINE_STYLES),
                    Flag::valued("select-by-border", "BOOL", "whether a box or an ellipse is selected by its border alone, leaving clicks inside it to the chart (off unless set)").of(SWITCHES),
                    Flag::valued("fill", "COLOUR", "what a box is filled with: a preset name or #rrggbb"),
                    Flag::valued("alpha", "F", "how much of a box's fill shows, 0-1"),
                    Flag::valued("scope", "SCOPE", "who else sees it (default: shared, unless the chart does not send)")
                        .of(SCOPES),
                    Flag::valued("order", "WHERE", "bring it to the front or send it to the back").of(&["front", "back"]),
                    Flag::valued("text", "WORDS", "what it says: the whole of a text drawing, a label on any other kind; empty takes the label off. `**bold**`, `*italic*` and `***both***` are read as emphasis, and `\\*` is an asterisk"),
                    Flag::valued("text-at", "WHERE", "where a figure's label sits in it").of(PLACES),
                    Flag::valued("text-color", "COLOUR", "the words' colour: a preset name or #rrggbb"),
                    Flag::valued("text-transparency", "F", "how much of the chart shows through the words, 0-1, or `default` for solid"),
                    Flag::valued("font", "FAMILY", "the words' font family; `system` for the desktop's own"),
                    Flag::valued("font-size", "F", "the words' size in pixels"),
                    Flag::valued("poc-color", "COLOUR", "a volume profile's point of control: a preset name or #rrggbb"),
                    Flag::valued("profile-style", "HOW", "a volume profile's rows filled, or only their outline").of(PROFILE_STYLES),
                    Flag::valued("align", "EDGE", "the edge of its span a volume profile grows from").of(PROFILE_ALIGNS),
                    Flag::valued("value-area", "F", "the share of a volume profile's volume its value area holds, 0.1-1"),
                    Flag::valued("transparency", "F", "how much of the chart shows through a volume profile's rows and outline, 0-1: 0 is its rows solid, 1 invisible (default 0.7)"),
                    Flag::valued("value-area-transparency", "F", "the same for a volume profile's value area alone, while it is highlighted, or `default` to follow --transparency"),
                    Flag::valued("outside-transparency", "F", "the same for the rows outside a volume profile's value area, while it is highlighted, or `default` to follow --transparency"),
                    Flag::valued("outline-transparency", "F", "the same for a volume profile's outline, or `default` to follow --transparency"),
                    Flag::valued("poc-transparency", "F", "the same for a volume profile's point of control, or `default` for its own"),
                    Flag::valued("highlight-value-area", "BOOL", "whether a volume profile sets its value area apart from its other rows (on unless set); off draws every row alike").of(SWITCHES),
                    Flag::valued("value-area-color", "COLOUR", "a volume profile's value area, while it is set apart: a preset name, #rrggbb, or none for its rows' own"),
                    Flag::valued("poc-width", "F", "a volume profile's point of control thickness in pixels; --width is its outline's"),
                    Flag::valued("poc-style", "STYLE", "how a volume profile's point of control is drawn").of(LINE_STYLES),
                    Flag::valued("poc", "BOOL", "whether a volume profile draws its point of control (on unless set)").of(SWITCHES),
                    Flag::valued("rows", "N", "volume profile rows, 4-800, or `auto` to follow the instrument's own increment, as the study does"),
                    Flag::valued("profile-method", "WHAT", "what a volume profile's rows measure: all the volume at each price, or the ask volume less the bid volume, which needs a feed with volume at price").of(PROFILE_METHODS),
                    Flag::valued("colouring", "COLOURING", "how a delta volume profile's bought and sold rows are painted: as the chart's bars (default, or chart), or theme, theme-soft, theme-quiet or theme-mono, or custom, each its own, starting from what was drawn").of(VOLUME_COLOURINGS),
                    Flag::valued("profile-width", "F", "how much of its span a volume profile's longest row reaches, 0.1-1 (default 1, the whole span)"),
                    Flag::valued("outline", "BOOL", "whether a filled volume profile wears an outline, as --border").of(SWITCHES),
                    Flag::valued("outline-color", "COLOUR", "a volume profile's outline, as --color: a preset name or #rrggbb"),
                    Flag::valued("outline-width", "F", "a volume profile's outline thickness in pixels, as --width"),
                    Flag::valued("outline-style", "STYLE", "how a volume profile's outline is drawn, as --line-style").of(LINE_STYLES),
                    Flag::valued("source", "PRICE", "the price an anchored VWAP weights by volume").of(VWAP_SOURCES),
                    Flag::valued("style", "STYLE", "the older name of --line-style on an anchored VWAP").of(LINE_STYLES),
                    Flag::valued("bands", "LIST", "which of an anchored VWAP's bands are drawn: any of 1, 2 and 3, comma-separated, or none"),
                    Flag::valued("band", "N", "the anchored VWAP band, 1-3, the --band-* flags change (default: every one)"),
                    Flag::valued("band-deviations", "F", "how far out the --band sits, in standard deviations, 0.1-6"),
                    Flag::valued("band-shaded", "BOOL", "whether a band shades the area between its edges").of(SWITCHES),
                    Flag::valued("band-alpha", "F", "how solid a band's shading is, 0-1"),
                    Flag::valued("band-color", "COLOUR", "a band's colour: a preset name, #rrggbb, or `line` for the line's own"),
                    Flag::valued("band-transparency", "F", "how much of the chart shows through a band's edges, 0-1, or `default` for solid"),
                    Flag::valued("band-width", "F", "the thickness of a band's edges in pixels; 0 draws none"),
                    Flag::valued("band-style", "STYLE", "how a band's edges are drawn").of(LINE_STYLES),
                    Flag::valued("levels", "LIST", "which of a Fibonacci retracement's levels are drawn: any of 0, 0.236, 0.382, 0.5, 0.618, 0.786 and 1, or the same as percentages (61.8%), comma-separated, all, or none"),
                    Flag::valued("level", "RATIO", "the retracement level, such as 0.618, the --level-* flags change (default: every one)"),
                    Flag::valued("level-color", "COLOUR", "a level's colour: a preset name, #rrggbb, or `drawing` for the drawing's own"),
                    Flag::valued("level-transparency", "F", "how much of the chart shows through a level, 0-1, or `default` to follow --color-transparency"),
                    Flag::valued("level-width", "F", "a level's thickness in pixels"),
                    Flag::valued("level-style", "STYLE", "how a level is drawn").of(LINE_STYLES),
                    Flag::valued("fib-labels", "BOOL", "whether a retracement's levels are labelled with their ratio, as 61.8% (on unless set)").of(SWITCHES),
                    Flag::valued("price-labels", "BOOL", "whether a retracement's levels are labelled with their price (off unless set)").of(SWITCHES),
                    Flag::valued("ratio", "REWARD:RISK", "the initial R:R a risk/reward is put down in, reward first (2:1 unless set): a new one's target stands reward/risk times as far from the entry as its stop. Not on `set`: one already drawn keeps its own prices"),
                    Flag::valued("target", "PRICE", "a risk/reward's target as a price, in place of --ratio when it is added; `set` moves it there"),
                    Flag::valued("side", "SIDE", "a risk/reward long or short: its stop and its target are mirrored across the entry when they are on the wrong side").of(SIDES),
                    Flag::valued("r-amount", "AMOUNT", "what 1R is worth to a risk/reward, or `settings` for the value of 1R in Preferences (the default)"),
                    Flag::valued("pnl", "HOW", "how a risk/reward writes what it loses and makes: as money, in R, as the ticks to its stop and target, hidden, or `default` for the way the charts show P&L").of(POSITION_PNL),
                    Flag::valued("reward-color", "COLOUR", "a risk/reward's reward zone: a preset name or #rrggbb (up unless set)"),
                    Flag::valued("risk-color", "COLOUR", "a risk/reward's risk zone: a preset name or #rrggbb (down unless set)"),
                    Flag::valued("reward-transparency", "F", "how much of the chart shows through a risk/reward's reward zone, 0-1 (default 0.84)"),
                    Flag::valued("risk-transparency", "F", "how much of the chart shows through a risk/reward's risk zone, 0-1 (default 0.84)"),
                ],
                example: "omacharts chart drawing add line --from 2026-09-01,180.5 --to 2026-09-19,192 --config 4",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "measure",
                about: "Show a temporary price/time measurement on the focused chart, or clear it; requires a window",
                args: &[],
                flags: &[
                    Flag::valued("from", "ANCHOR", ANCHOR),
                    Flag::valued("to", "ANCHOR", ANCHOR),
                    Flag::switch("clear", "clear the temporary measurement"),
                ],
                example: "omacharts chart measure --from 2026-09-01,180.5 --to 2026-09-19,192",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "zoom",
                about: "Zoom the focused chart to a box of time and prices, as the Zoom tool (Alt+Z) does: the bars from --from to --to fill it and the price scale holds --low to --high, autoscale off; or, with back, return to the view before the last zoom (Alt+Shift+Z); requires a window",
                args: &[Arg::opt("ACTION", "back: the view before the last zoom, one zoom at a time").of(&["back"])],
                flags: &[
                    Flag::valued("from", "WHEN", "the first bar shown: 2026-09-01 or 2026-09-01T14:30 in the chart's clock, or unix seconds"),
                    Flag::valued("to", "WHEN", "the last bar shown; required with --from"),
                    Flag::valued("low", "PRICE", "the price at the bottom of the scale; with --high, or neither, which leaves the scale as it is"),
                    Flag::valued("high", "PRICE", "the price at the top of the scale"),
                ],
                example: "omacharts chart zoom --from 2026-09-01 --to 2026-09-19 --low 180 --high 195",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "profile",
                about: "List the focused chart's volume or market profiles, with their rows and high- and low-volume nodes on request (a market profile's rows count TPOs and name their letters, and its TPO periods with --tpos; each profile says which profile of the study it is drawn beside pairs with it), merge one at a moment into the one before it, or split a composite back into its periods; a market profile and the volume profiles of the same period merge and split together; expand a market profile at a moment, its TPOs laid out over time, a column for each TPO period at its bars, or collapse it back into a stack; requires a window",
                args: &[Arg::req("ACTION", "what to do").of(&["list", "merge", "split", "expand", "collapse"])],
                flags: &[
                    Flag::switch("on-screen", "for list: only the profiles on screen"),
                    Flag::switch("last", "for list: only the newest profile"),
                    Flag::switch("rows", "for list: each profile's rows as a price and volume table, from its lowest price; a row is named by its low"),
                    Flag::switch("nodes", "for list: each profile's high-volume nodes and the low-volume nodes between them, with the prices each spans and its strength as a share of the point of control"),
                    Flag::switch("tpos", "for list, of a market profile: each TPO period, its letter, its first and last bars' times and its high and low, and each row's letters, from its lowest price, a row named by its lowest tick; every market profile also gives its row height, whether it is expanded, and its open and close with their rows"),
                    Flag::valued("at", "WHEN", "for merge, split, expand and collapse, a moment inside the profile: 2026-09-01 or 2026-09-01T14:30, in the chart's clock"),
                    Flag::valued("id", "N", "which volume or market profile; without it, the chart's one volume profile, else its one market profile; for expand and collapse, the chart's one market profile"),
                ],
                example: "omacharts chart profile list --last --nodes --json",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "drawing-tools",
                about: "Whether the drawing tools are out down the left of the window, for every \
                        chartbook; the corner button and Ctrl+Shift+D do the same",
                args: &[Arg::opt("STATE", "omit to read it").of(SWITCHES)],
                flags: &[],
                example: "omacharts chart drawing-tools on",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "crosshair",
                about: "Whether a pointer on a chart draws a line on the other charts of the same symbol",
                args: &[Arg::opt("STATE", "omit to read it").of(SWITCHES)],
                flags: &[],
                example: "omacharts chart crosshair off",
                json: true,
                writes: true,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "template",
        about: "Chart templates: named sets of indicators that charts share",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every chart template, what it holds, and how many charts use it; \
                        * marks the one new charts open with",
                args: &[],
                flags: &[],
                example: "omacharts template list --json",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "create",
                about: "Make a chart template, empty or holding a chart's indicators",
                args: &[Arg::req("NAME", "what to call it")],
                flags: &[
                    Flag::switch(
                        "from-chart",
                        "hold the chart's indicators, and put the chart on the new template",
                    ),
                    Flag::valued("book", "BOOK", "with --from-chart, which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                ],
                example: "omacharts template create Swing --from-chart",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "rename",
                about: "Give a chart template a different name; the charts on it stay on it",
                args: &[Arg::req("TEMPLATE", TEMPLATE_SELECTOR), Arg::req("NAME", "the new name")],
                flags: &[],
                example: "omacharts template rename Default Everyday",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "delete",
                about: "Remove a chart template; the charts using it keep its indicators as their own",
                args: &[Arg::req("TEMPLATE", TEMPLATE_SELECTOR)],
                flags: &[],
                example: "omacharts template delete Default",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "indicator",
                about: "Add, remove, list or reconfigure a chart template's indicators; \
                        every chart using it follows",
                args: &[
                    Arg::req("ACTION", "what to do; kinds lists every kind there is, with the flags that set it and its defaults").of(&["list", "add", "remove", "set", "kinds"]),
                    Arg::req("TEMPLATE", TEMPLATE_SELECTOR),
                    Arg::opt("KIND", "the indicator: for add, and for remove and set without --id").of(KINDS),
                ],
                flags: INDICATOR_FLAGS.split_at(2).1,
                example: "omacharts template indicator add Default rsi --period 14",
                json: true,
                writes: true,
                workspace: true,
            },
            Verb {
                name: "default",
                about: "The chart template new charts open with",
                args: &[Arg::opt("TEMPLATE", "a name, id:N, or `none`; omit to read it")],
                flags: &[],
                example: "omacharts template default Default",
                json: true,
                writes: true,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "provider",
        about: "The data feed the charts come from",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every feed, which one is stored, and which one this process is using",
                args: &[],
                flags: &[],
                example: "omacharts provider list --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "status",
                about: "The chosen feed, and whether it is signed in and ready",
                args: &[],
                flags: &[],
                example: "omacharts provider status",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "login",
                about: "Sign in to the chosen feed, in a browser window you drive yourself",
                args: &[Arg::opt("NAME", "the feed to sign in to (default: the stored one)")],
                flags: &[],
                example: "omacharts provider login",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "logout",
                about: "Forget the saved session for a feed",
                args: &[Arg::opt("NAME", "the feed to sign out of (default: the stored one)")],
                flags: &[],
                example: "omacharts provider logout",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "setup",
                about: "Set up a feed that another program on this machine serves, and add it",
                args: &[
                    Arg::req("NAME", "the feed to set up"),
                    Arg::any("VALUE", "what it is set up with, as KEY=VALUE (default: what is found on this machine)"),
                ],
                flags: &[],
                example: "omacharts provider setup ibkr port=4002",
                json: true,
                writes: true,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "trading",
        about: "Trading services, accounts, positions and orders: what the Trading panel and a chart's orders do",
        local: false,
        verbs: &[
            Verb {
                name: "logins",
                about: "The trading services signed in to, each with its standing and its accounts",
                args: &[],
                flags: &[],
                example: "omacharts trading logins",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "login",
                about: "Add a login to a trading service: its sign-in dialog opens in the window, for the password",
                args: &[Arg::req("SERVICE", "the trading service, from `trading logins --json`'s services")],
                flags: &[],
                example: "omacharts trading login rithmic",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "sign-in",
                about: "Sign a login in again with its saved password, or open its dialog when it has none",
                args: &[Arg::req("LOGIN", "the login, by name")],
                flags: &[],
                example: "omacharts trading sign-in Acme",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "sign-out",
                about: "Sign a login out and forget its password; it stays listed",
                args: &[Arg::req("LOGIN", "the login, by name")],
                flags: &[],
                example: "omacharts trading sign-out Acme",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "remove",
                about: "Remove a login, its password, its accounts and its own data feed",
                args: &[Arg::req("LOGIN", "the login, by name")],
                flags: &[Flag::switch(
                    "with-feed",
                    "accepted for scripts written before: a login's own data feed always goes with it",
                )],
                example: "omacharts trading remove Acme",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "data",
                about: "Put this login's own data feed on top of the data feeds",
                args: &[Arg::req("LOGIN", "the login, by name")],
                flags: &[],
                example: "omacharts trading data Acme",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "sync",
                about: "Ask every signed-in login for its accounts again, and what they hold: an account opened since sign-in is listed once its login answers. Nothing signs out",
                args: &[],
                flags: &[],
                example: "omacharts trading sync",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "accounts",
                about: "Every account, with its balance, the day's and the open P&L and its limits; the default marked",
                args: &[],
                flags: &[],
                example: "omacharts trading accounts --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "default",
                about: "The account a chart trades on until it is given one of its own, in the window used \
                        last, or the one --window names, and in every window opened afterwards; the other \
                        windows keep the account they trade in",
                args: &[Arg::req("ACCOUNT", "the account: its name, its number or login/number")],
                flags: &[],
                example: "omacharts trading default 1234",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "positions",
                about: "What every account holds, with its average price and open P&L",
                args: &[],
                flags: &[],
                example: "omacharts trading positions",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "orders",
                about: "The day's orders still working, or with --all every one of them, filled and cancelled too",
                args: &[],
                flags: &[Flag::switch("all", "every order of the day, not only the open ones")],
                example: "omacharts trading orders --all",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "buy",
                about: "Buy what a chart trades, on its account: at the market, or a limit or stop order at a price",
                args: &[],
                flags: ORDER_FLAGS,
                example: "omacharts trading buy --limit 7600 --quantity 2",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "sell",
                about: "Sell what a chart trades, on its account: at the market, or a limit or stop order at a price",
                args: &[],
                flags: ORDER_FLAGS,
                example: "omacharts trading sell",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "exit",
                about: "Place a target, a stop, or both linked, for the whole of the position a chart trades",
                args: &[],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("target", "PRICE", "a limit order taking the profit at this price"),
                    Flag::valued("stop", "PRICE", "a stop order cutting the loss at this price"),
                ],
                example: "omacharts trading exit --target 7650 --stop 7590",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "modify",
                about: "Move a working order to a new price",
                args: &[Arg::req("ORDER", "the order's id, from `trading orders`")],
                flags: &[
                    Flag::valued("price", "PRICE", "where it goes"),
                    Flag::valued("account", "ACCOUNT", "the order's account, when two accounts have an order of that id"),
                ],
                example: "omacharts trading modify 1234567 --price 7620",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "cancel",
                about: "Cancel a working order, or with --all every open order on an account",
                args: &[Arg::opt("ORDER", "the order's id, from `trading orders`")],
                flags: &[
                    Flag::switch("all", "every open order on the account"),
                    Flag::valued(
                        "account",
                        "ACCOUNT",
                        "with --all, the account (default: the default account); with ORDER, the order's, when two accounts have an order of that id",
                    ),
                ],
                example: "omacharts trading cancel --all",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "bracket",
                about: "Give a working limit or stop entry an order template's exits, or take them off: it is cancelled and placed again as one bracket",
                args: &[Arg::req("ORDER", "the order's id, from `trading orders`")],
                flags: &[
                    Flag::valued("template", "TEMPLATE", "the order template, by name or id:N, or `none` for no exits"),
                    Flag::valued("account", "ACCOUNT", "the order's account, when two accounts have an order of that id"),
                ],
                example: "omacharts trading bracket 17 --template none",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "snapshot",
                about: "A chart in a few lines: the last price, the key levels and the last bars; with the `agent-trading` flag on, the chart's account, the position and the working orders too",
                args: &[],
                flags: SNAPSHOT_FLAGS,
                example: "omacharts trading snapshot --chart pos:0 --bars 12",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "wait",
                about: "Wait until a price is crossed or a bar closes, or with the `agent-trading` flag on a fill, an order or a position changing or an alert, or the time is up; then say what, and the snapshot",
                args: &[],
                flags: WAIT_FLAGS,
                example: "omacharts trading wait --timeout 30 --cross 7620 --bar-close --since 12.1794866400",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "flatten",
                about: "Close a position at the market: what a chart trades, its orders cancelled too, or a contract named",
                args: &[Arg::opt("CONTRACT", "a contract held, such as ESZ6, as `trading positions` names it")],
                flags: &[
                    Flag::valued("book", "BOOK", "which chartbook (default: the open one)"),
                    Flag::valued("chart", "CHART", CHART_SELECTOR),
                    Flag::valued("account", "ACCOUNT", "the account holding CONTRACT (default: the one that does)"),
                ],
                example: "omacharts trading flatten",
                json: true,
                writes: false,
                workspace: true,
            },
            Verb {
                name: "quantities",
                about: "The quantities a chart's Qty offers: list them, or set or remove a template of them",
                args: &[
                    Arg::opt("ACTION", "what to do (default: list)").of(&["list", "set", "remove"]),
                    Arg::opt("NAME", "the template, for set and remove"),
                    Arg::opt("QUANTITIES", "for set: such as 1,2,5,10"),
                ],
                flags: &[
                    Flag::valued("applies-to", "KIND", "what it is for, with set (default: futures)").of(&["stocks", "futures"]),
                    Flag::valued("symbols", "SYMBOLS", "only these roots or tickers, with set, such as MES,ES; \"\" for all"),
                ],
                example: "omacharts trading quantities set Micros 1,2,5,10 --symbols MES,MNQ",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "templates",
                about: "The order templates a chart brackets its orders with: list them, or set, remove or reorder one",
                args: &[
                    Arg::opt("ACTION", "what to do (default: list)").of(&["list", "set", "remove", "move"]),
                    Arg::opt("NAME", "the template, by name or id:N, for set, remove and move"),
                    Arg::opt("POSITION", "for move: where it goes, from 1, which is its Ctrl+Shift digit"),
                ],
                flags: &[
                    Flag::valued(
                        "target",
                        "EXIT",
                        "for set, a target: 8t, $250 (the whole trade's P&L there) or 2r (in multiples of the Value of 1R), then @2 contracts, a share of the position, @1/2 or @33%, or @rest; without, 1 contract, the last the rest. Once per target, or `none`",
                    )
                    .repeating(),
                    Flag::valued(
                        "stop",
                        "EXIT",
                        "for set, a stop: 8t, $250 (the whole trade's loss there) or 1r (in multiples of the Value of 1R: 0.5r risks half of it), then @2, @1/2 or @rest as for a target. Once per stop, or `none`",
                    )
                    .repeating(),
                    Flag::valued("rename", "NAME", "for set, a new name"),
                ],
                example: "omacharts trading templates set Scalp --target 1r@1/2 --target 2r --stop 1r",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "config",
        about: "Stored preferences",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every setting that has been written, and its value",
                args: &[],
                flags: &[],
                example: "omacharts config list --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "get",
                about: "One setting's value",
                args: &[Arg::req("KEY", "the setting's name, from `config list`")],
                flags: &[],
                example: "omacharts config get theme",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "set",
                about: "Write a setting",
                args: &[Arg::req("KEY", "the setting's name"), Arg::req("VALUE", "what to set it to")],
                flags: &[],
                example: "omacharts config set theme omarchy",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "themes",
                about: "Every theme `config set theme` takes, the one in use marked",
                args: &[],
                flags: &[],
                example: "omacharts config themes --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "bars",
                about: "Which palette every chart paints its bars from: vivid, soft, quiet or monochrome; and whether a rise is hollow or up and down are swapped",
                args: &[Arg::opt("STATE", "omit to read it").of(COLOURING)],
                flags: &[],
                example: "omacharts config bars monochrome",
                json: true,
                writes: true,
                workspace: true,
            },
        ],
    },
    Noun {
        name: "skill",
        about: "The agent skill that teaches an agent to drive this app",
        local: true,
        verbs: &[
            Verb {
                name: "status",
                about: "Whether the skill is installed, per agent, and the paths either end of it",
                args: &[],
                flags: AGENT_FLAGS,
                example: "omacharts skill status",
                json: true,
                // Nothing in the database and nothing on screen: these three
                // reach into an agent's configuration, which no window has to
                // hear about. `writes` would only make one rebuild for nothing.
                writes: false,
                workspace: false,
            },
            Verb {
                name: "install",
                about: "Link the skill in for whichever agents you have. Only ever when asked",
                args: &[],
                flags: AGENT_FLAGS,
                example: "omacharts skill install",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "uninstall",
                about: "Take the skill back out again, leaving nothing behind",
                args: &[],
                flags: AGENT_FLAGS,
                example: "omacharts skill uninstall",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "plugin",
        about: "The Omacharts widget in the Omarchy bar",
        local: false,
        verbs: &[
            Verb {
                name: "status",
                about: "Whether the widget is in the bar, and the folder it lives in",
                args: &[],
                flags: &[],
                example: "omacharts plugin status",
                json: true,
                // Like the skill verbs: this reaches into ~/.config/omarchy,
                // which is neither the database nor the arrangement, so a
                // window that is open has nothing to catch up on.
                writes: false,
                workspace: false,
            },
            Verb {
                name: "install",
                about: "Write the widget and add it to the bar, or bring an installed one up to date",
                args: &[],
                flags: &[],
                example: "omacharts plugin install",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "uninstall",
                about: "Take the widget out of the bar and remove its folder",
                args: &[],
                flags: &[],
                example: "omacharts plugin uninstall",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "cache",
        about: "The cached market data",
        local: false,
        verbs: &[
            Verb {
                name: "status",
                about: "How much the cache holds, against its limit",
                args: &[],
                flags: &[],
                example: "omacharts cache status --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "clear",
                about: "Throw away every cached series. Settings and watchlists stay",
                args: &[],
                flags: &[],
                example: "omacharts cache clear",
                json: true,
                writes: true,
                workspace: false,
            },
            Verb {
                name: "limit",
                about: "Read or set the size the cache is pruned back under",
                args: &[Arg::opt("SIZE", "such as 512MB or 2GB, or unlimited; omit to read it")],
                flags: &[],
                example: "omacharts cache limit 2GB",
                json: true,
                writes: true,
                workspace: false,
            },
        ],
    },
    Noun {
        name: "backup",
        about: "Copies of your settings, taken automatically, and putting one back",
        local: false,
        verbs: &[
            Verb {
                name: "list",
                about: "Every backup, newest first, with when it was taken, its size and \
                        the schema version it was written at",
                args: &[],
                flags: &[],
                example: "omacharts backup list --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "create",
                about: "Back the settings up now. Nothing new is kept if nothing changed \
                        since the newest one",
                args: &[],
                flags: &[],
                example: "omacharts backup create",
                json: true,
                writes: false,
                // So the arrangement on screen is in the copy, not the one
                // written a moment ago.
                workspace: true,
            },
            Verb {
                name: "restore",
                about: "Put a backup's settings back, at once and in an open window too. \
                        What it replaces is backed up first, so this can be undone",
                args: &[Arg::req(
                    "NAME",
                    "a backup's name from `backup list`, or a settings file from another machine",
                )],
                flags: &[],
                example: "omacharts backup restore settings-20261021-140307",
                json: true,
                writes: true,
                workspace: true,
            },
        ],
    },
    Noun {
        name: "update",
        about: "Newer releases, downloaded and used from the next launch",
        // In the process it was typed in: a download is minutes on a slow
        // line, and a command handed to the window runs inside its main loop.
        // None of its verbs reads the database.
        local: true,
        verbs: &[
            Verb {
                name: "check",
                about: "Ask GitHub for the newest release, and say whether it is newer. Downloads nothing",
                args: &[],
                flags: &[],
                example: "omacharts update check --json",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "download",
                about: "Download the newest release now, whatever Preferences says; the next launch uses it",
                args: &[],
                flags: &[],
                example: "omacharts update download",
                json: true,
                writes: false,
                workspace: false,
            },
            Verb {
                name: "reset",
                about: "Remove every download and every mark, so the next launch runs the installed version \
                        and a version given up on can be downloaded again. A newer version that has already \
                        run is kept, since it may have migrated the settings",
                args: &[],
                flags: &[Flag::switch("all", "remove that one too; the settings may need a backup put back")],
                example: "omacharts update reset",
                json: true,
                writes: false,
                workspace: false,
            },
        ],
    },
];

/// The values this table offers have to be the values the engine accepts.
///
/// Written out rather than built from the engine because a `const` cannot
/// call anything — so this is the test that keeps the two honest. Offering a
/// style that does not exist would tell an agent to try something that can
/// only ever fail.
/// Find a verb by the pair of names the parser matched.
pub fn verb(noun: &str, verb: &str) -> Option<&'static Verb> {
    let listed = SURFACE.iter().chain(HIDDEN).find(|n| n.name == noun).and_then(|n| n.verbs.iter().find(|v| v.name == verb));
    listed.or_else(|| HIDDEN_VERBS.iter().find(|(n, v)| *n == noun && v.name == verb).map(|(_, v)| v))
}

/// What a chart and a chartbook are stored with, and what reaches each one.
///
/// A field, the command that sets it, and the flag that carries it — or, where
/// the second is empty, why the field needs no command. The window's own
/// structs are private to it, so this is the one place the two lists are put
/// beside each other; see
/// `every_field_a_chart_is_stored_with_is_reachable_from_a_command`.
#[cfg(test)]
const STORED_FIELDS: &[(&str, &str, &str)] = &[
    ("id", "", "identity rather than state: a chart is named back as pos:N"),
    ("title", "chart set", "--title"),
    ("symbol", "chart set", "--symbol"),
    ("suffix", "chart set", "--suffix"),
    ("timeframe", "chart set", "--resolution"),
    ("indicators", "chart indicator", ""),
    ("bar_style", "chart set", "--style"),
    ("bars_hidden", "chart set", "--bars"),
    ("colouring", "chart set", "--colouring"),
    ("swapped", "chart set", "--swap-colours"),
    ("hollow_up", "chart set", "--hollow-up"),
    ("ohlc_thickness", "chart set", "--thickness"),
    ("session", "chart set", "--session"),
    ("continuous", "chart set", "--continuous"),
    ("show_grid", "chart set", "--grid"),
    ("linked", "chart set", "--link"),
    ("shows_drawings", "chart set", "--show-drawings"),
    ("show_drawings", "chart set", "--show-drawings"),
    ("sends_drawings", "chart set", "--send-drawings"),
    ("shows_legend", "chart set", "--legend"),
    ("drawings", "chart drawing", ""),
    (
        "drawing_uid",
        "",
        "identity rather than state: what the chart is called among the drawings it made,          minted once so that turning sending off takes back its own and nobody else's",
    ),
    ("auto_scale", "chart set", "--auto-scale"),
    (
        "price_window",
        "",
        "presentational: where a held price axis was zoomed and dragged to, remembered so a restart finds it, \
         and let go of with --auto-scale on",
    ),
    (
        "strip_windows",
        "",
        "presentational: where a strip zoomed on its own scale was left, remembered so a restart finds it, \
         and let go of by resetting the chart's view",
    ),
    ("log_scale", "chart set", "--log-scale"),
    ("template", "chart set", "--template"),
    ("indicators_shown", "chart set", "--indicators"),
    ("drawings_shown", "chart set", "--drawings"),
    ("profile_merges", "chart profile", ""),
    ("profile_expanded", "chart profile", ""),
    ("compare", "chart compare", ""),
    ("source", "chart set", "--feed"),
    ("account", "chart set", "--account"),
    ("trading_size", "chart set", "--quantity"),
    ("order_template", "chart set", "--order-template"),
    ("trading_symbol", "chart set", "--trading-symbol"),
    ("trading_suffix", "chart set", "--trading-symbol"),
    ("shows_fills", "chart set", "--show-fills"),
    ("name", "chartbook rename", ""),
    ("layout", "chart split", ""),
    ("focused", "chart focus", ""),
    ("panes", "chart list", ""),
    ("watchlist", "chartbook watchlist", ""),
    ("sidebar_shown", "chartbook sidebar", ""),
    ("sidebar_width", "", "presentational: a width is dragged, never scripted"),
    ("maximized", "", "presentational: remembered so a restart finds it, but filled with a key or the corner"),
    ("book_template", "chartbook template", ""),
];

#[cfg(test)]
mod tests {
    use super::*;
    use omacharts_engine::indicators::{
        bollinger::MAX_DEVIATIONS, LineStyle, MAX_FILL_ALPHA, MAX_PANE_SHARE, MIN_FILL_ALPHA,
        MIN_PANE_SHARE,
    };
    use omacharts_engine::{BarStyle, IndicatorKind, Reset, Session, Timeframe};

    /// The group table in `doc/cli.md` is written by hand — it is the one
    /// part of the documentation this table does not generate, because it
    /// says what each group is *for* rather than what it accepts. So it can
    /// fall behind, and it did: the `provider` group was added here and to
    /// nowhere a reader would look for a list of them.
    #[test]
    fn every_group_has_a_row_in_the_documentation() {
        let doc = include_str!("../../doc/cli.md");
        for noun in SURFACE {
            assert!(
                doc.contains(&format!("| `{}` |", noun.name)),
                "doc/cli.md has no row for the {:?} group",
                noun.name
            );
        }
    }

    #[test]
    fn the_bar_styles_on_offer_are_the_ones_that_exist() {
        let mut engine: Vec<&str> = BarStyle::ALL.iter().map(|s| s.key()).collect();
        engine.push("none");
        assert_eq!(STYLES, engine.as_slice());
    }

    #[test]
    fn the_joins_on_offer_are_the_ones_that_exist() {
        let engine: Vec<&str> = omacharts_engine::continuous::Adjustment::ALL.iter().map(|a| a.key()).collect();
        assert_eq!(CONTINUOUS, engine.as_slice());
    }

    #[test]
    fn the_sessions_on_offer_are_the_ones_that_exist() {
        let mut engine: Vec<&str> = Session::ALL.iter().map(|s| s.key()).collect();
        let mut offered = SESSIONS.to_vec();
        engine.sort_unstable();
        offered.sort_unstable();
        assert_eq!(offered, engine);
    }

    /// Every kind the table offers is one the engine reads, and every kind
    /// the engine has is one the table offers.
    ///
    /// Both directions, because they fail differently: a value in the table
    /// the engine does not know is a command that parses and then says it
    /// cannot, and a kind the engine has that the table leaves out is a
    /// drawing nobody can make from a terminal — which, in this repo, is a
    /// drawing that is not finished. The alias is allowed to be in the table
    /// and not in `ALL`; that is what it is.
    #[test]
    fn the_drawing_kinds_on_offer_are_the_ones_that_exist() {
        use omacharts_engine::drawings::Kind;
        for offered in DRAWING_KINDS {
            assert!(
                Kind::from_key(offered).is_some(),
                "the table offers {offered:?} and the engine does not read it"
            );
        }
        for kind in Kind::ALL {
            assert!(
                DRAWING_KINDS.contains(&kind.key()),
                "the engine has {:?} and the table does not offer it",
                kind.key()
            );
        }
    }

    /// The price sources an anchored VWAP offers, against the engine's.
    #[test]
    fn the_vwap_sources_on_offer_are_the_ones_that_exist() {
        use omacharts_engine::drawings::VwapSource;
        let engine: Vec<&str> = VwapSource::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(VWAP_SOURCES, engine.as_slice());
    }

    /// And the places a label can sit, the same way.
    #[test]
    fn the_places_on_offer_are_the_ones_that_exist() {
        use omacharts_engine::drawings::Place;
        let mut engine: Vec<&str> = Place::ALL.iter().map(|p| p.key()).collect();
        let mut offered = PLACES.to_vec();
        engine.sort_unstable();
        offered.sort_unstable();
        assert_eq!(offered, engine);
    }

    #[test]
    fn the_indicators_on_offer_are_the_ones_that_exist() {
        let engine: Vec<&str> = IndicatorKind::ALL.iter().map(|k| k.key()).collect();
        let mut offered = KINDS.to_vec();
        let mut engine = engine;
        offered.sort_unstable();
        engine.sort_unstable();
        assert_eq!(offered, engine);
    }

    #[test]
    fn the_session_ranges_on_offer_are_the_ones_that_exist() {
        use omacharts_engine::indicators::Preset;
        let engine: Vec<&str> = Preset::ALL.iter().map(|p| p.key()).collect();
        assert_eq!(RANGE_PRESETS.to_vec(), engine);
    }

    #[test]
    fn the_anchors_on_offer_are_the_ones_that_exist() {
        let mut engine: Vec<&str> = Reset::ALL.iter().map(|r| r.key()).collect();
        let mut offered: Vec<&str> = ANCHORS.iter().copied().filter(|a| *a != "never").collect();
        offered.sort_unstable();
        engine.sort_unstable();
        assert_eq!(offered, engine);
    }

    /// `LineStyle` is spelled by serde rather than by a `key` method, so this
    /// compares against what it actually serialises to.
    #[test]
    fn the_cumulative_delta_styles_on_offer_are_the_ones_that_exist() {
        use omacharts_engine::indicators::cvd::Style;
        let engine: Vec<&str> = Style::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(CVD_STYLES.to_vec(), engine);
    }

    #[test]
    fn the_line_styles_on_offer_are_the_ones_that_exist() {
        let engine: Vec<String> = LineStyle::ALL
            .iter()
            .map(|s| serde_json::to_string(s).unwrap().trim_matches('"').to_string())
            .collect();
        assert_eq!(LINE_STYLES.to_vec(), engine);
    }

    /// The help names the palette, and a name it offers that the theme does
    /// not carry resolves to the accent — which looks like the command was
    /// ignored rather than wrong.
    #[test]
    fn the_colours_the_help_names_are_the_ones_every_theme_carries() {
        for name in omacharts_engine::theme::PALETTE_NAMES {
            assert!(COLOUR.contains(name), "the help does not mention {name}");
        }
    }

    #[test]
    fn the_sort_columns_on_offer_are_the_rails_columns() {
        let mut rail: Vec<&str> =
            crate::ui::watchlist::Column::ALL.iter().map(|column| column.key()).collect();
        rail.push("none");
        assert_eq!(SORT_COLUMNS.to_vec(), rail);
    }

    /// A resolution is typed rather than chosen from a list — "3m" is a
    /// reasonable thing to want — so there is no set of variants to compare
    /// against here, and this checks the narrower thing that is actually true:
    /// every resolution the header strip offers is one a command accepts.
    /// Saying that plainly matters more than the test looking as strong as
    /// the ones above it.
    #[test]
    fn every_resolution_the_header_strip_offers_is_one_a_command_accepts() {
        for preset in Timeframe::PRESETS {
            assert_eq!(Timeframe::parse(&preset.key()), Some(preset), "{}", preset.key());
        }
    }

    /// Everything a chart is stored with has a command that sets it.
    ///
    /// This is the test that makes "every feature ships with its command" a
    /// thing that can fail rather than a thing people mean to do. A new piece
    /// of chart or chartbook state is a new field on one of the window's two
    /// stored structs, and a field nobody can set from a terminal fails here
    /// until either a command or a written reason exists for it.
    ///
    /// Read out of the source because both structs are private to the window.
    /// That is the limit of what this can prove: it catches a field arriving
    /// with no command, and it cannot catch a capability that changes nothing
    /// stored — an action on screen that only moves what is already there.
    #[test]
    fn every_field_a_chart_is_stored_with_is_reachable_from_a_command() {
        const WINDOW: &str = include_str!("../ui/window.rs");
        for shape in ["StoredPane", "Chartbook"] {
            let fields = fields_of(WINDOW, shape);
            assert!(!fields.is_empty(), "no {shape} to read in window.rs");
            for field in fields {
                let found = STORED_FIELDS.iter().find(|(name, ..)| *name == field);
                let Some((_, command, note)) = found else {
                    panic!(
                        "{shape}.{field} is stored with nothing in STORED_FIELDS for it: \
                         name the command that sets it, or why it needs none"
                    );
                };
                if command.is_empty() {
                    assert!(!note.is_empty(), "{shape}.{field} has no command and no reason");
                    continue;
                }
                let (noun, name) = command.split_once(' ').expect("a noun and a verb");
                let found = verb(noun, name)
                    .unwrap_or_else(|| panic!("{shape}.{field} names {command}, which is not a command"));
                if let Some(flag) = note.strip_prefix("--") {
                    assert!(
                        found.flags.iter().any(|f| f.long == flag),
                        "{shape}.{field} names `{command} {note}`, and that verb has no {note}"
                    );
                }
            }
        }
    }

    /// The field names of one struct, read out of Rust source.
    ///
    /// Enough of a parser for two plain structs of named fields and no more:
    /// anything cleverer would be a second thing to maintain, and these two
    /// are the only ones read this way.
    #[cfg(test)]
    fn fields_of(source: &str, shape: &str) -> Vec<String> {
        let start = source
            .find(&format!("struct {shape} {{"))
            .unwrap_or_else(|| panic!("no struct {shape}"));
        let body = &source[start..];
        let end = body.find("\n}").unwrap_or(body.len());
        body[..end]
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|line| !line.starts_with('#') && !line.starts_with("//"))
            .filter_map(|line| line.split_once(':'))
            .map(|(name, _)| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// The help names a range, and a number outside it is refused rather than
    /// quietly brought back — so the range named has to be the one the engine
    /// clamps to. It moved from 0.6 to 0.95 the day a pane became draggable,
    /// which is exactly the drift this notices.
    #[test]
    fn the_pane_height_the_help_names_is_the_range_the_engine_clamps_to() {
        let named = verb("chart", "indicator")
            .expect("a chart indicator verb")
            .flags
            .iter()
            .find(|flag| flag.long == "height")
            .expect("a height flag");
        let range = format!("{MIN_PANE_SHARE}-{MAX_PANE_SHARE}");
        assert!(named.help.contains(&range), "the help says {:?}, not {range}", named.help);
    }

    /// The same check for the shading, which drifted the other way: the help
    /// named 0.02-0.6 long after those stopped being the figures anybody had
    /// agreed to, because the taste they encoded was never the engine's to
    /// hold.
    #[test]
    fn the_band_shading_the_help_names_is_the_range_the_engine_clamps_to() {
        let named = verb("chart", "indicator")
            .expect("a chart indicator verb")
            .flags
            .iter()
            .find(|flag| flag.long == "band-alpha")
            .expect("a band-alpha flag");
        let range = format!("{MIN_FILL_ALPHA}-{MAX_FILL_ALPHA}");
        assert!(named.help.contains(&range), "the help says {:?}, not {range}", named.help);
    }

    /// And the same again for the Bollinger's multiple, for the same reason:
    /// the help names a range, a figure outside it is refused rather than
    /// quietly brought back, so the range named has to be the engine's.
    #[test]
    fn the_band_width_the_help_names_is_the_range_the_engine_allows() {
        let named = verb("chart", "indicator")
            .expect("a chart indicator verb")
            .flags
            .iter()
            .find(|flag| flag.long == "deviations")
            .expect("a deviations flag");
        let range = format!("0-{MAX_DEVIATIONS}");
        assert!(named.help.contains(&range), "the help says {:?}, not {range}", named.help);
    }

    #[test]
    fn no_two_commands_share_a_name() {
        for noun in SURFACE {
            let mut seen: Vec<&str> = noun.verbs.iter().map(|v| v.name).collect();
            let before = seen.len();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), before, "{} has a duplicate verb", noun.name);
        }
    }
}
