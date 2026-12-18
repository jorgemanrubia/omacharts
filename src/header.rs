//! What a chart's header shows: the line at its top-left, the row centred
//! across its top, the corner at its top-right, and in what order.
//!
//! One for the whole app, every chart in every chartbook showing the same
//! header, so that changing it changes all of them at once. Each part is in
//! the header once, in one section of the three. Until somebody chooses, each
//! is where [`Part::home`] puts it, which is how every chart looked before
//! there was a choice.

use crate::store::Store;

/// What the header shows on the left: the line it always had, so a header
/// stored before there were sections is read as this one.
pub const SETTING: &str = "chart_header";
/// What the header shows centred across the chart's top.
pub const CENTER_SETTING: &str = "chart_header_center";
/// What the header shows in the chart's top-right corner.
pub const RIGHT_SETTING: &str = "chart_header_right";
/// Every part the build that last saved the header knew of, so that a part
/// it did not know is not taken for one somebody removed.
pub const KNOWN_SETTING: &str = "chart_header_known";

/// The parts added since headers were stored, each with the one it follows.
/// A header saved before its part existed gains it after that one, in its
/// section, which is where it showed before it was a part of its own: the
/// order template beside the quantity, the total that was the bracketed end
/// of the position. One without that part gains nothing, as nothing of it
/// showed.
const GAINED: [(Part, Part); 2] = [(Part::OrderTemplate, Part::Size), (Part::Total, Part::Position)];

/// Where on a chart's top a part is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Left,
    Center,
    Right,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Left, Section::Center, Section::Right];

    /// The setting it is stored in.
    pub fn setting(self) -> &'static str {
        match self {
            Section::Left => SETTING,
            Section::Center => CENTER_SETTING,
            Section::Right => RIGHT_SETTING,
        }
    }

    /// How the preferences name it.
    pub fn title(self) -> &'static str {
        match self {
            Section::Left => "Left",
            Section::Center => "Center",
            Section::Right => "Right",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Symbol,
    Resolution,
    /// The day's move, as a percentage, in the chart's own up and down colours.
    Change,
    /// The name of the chart template the chart is on; nothing when it is on
    /// none.
    Template,
    /// Which trading account the chart is on. Nothing at all while there
    /// is at most one account to be on.
    Account,
    /// A dot in the colour of the chart's data feed's connection, which
    /// names the feed and says how it stands when hovered, and offers the
    /// other feeds when there are any. Nothing at all with Yahoo alone:
    /// nothing to choose, and nothing to connect to.
    Feed,
    /// The account's P&L for the day, closed and open: "Day P&L +$1,250.00".
    /// Nothing at all unless the chart has an account to trade on, or
    /// while its trading service has not said.
    DayPnl,
    /// Buy and Sell, at the market, for the chart's quantity: what Ctrl+B
    /// and Ctrl+S do. Nothing at all unless the chart has an account to
    /// trade on.
    Trade,
    /// How many an order from the chart is for, "Qty 2". Nothing at all
    /// unless the chart has an account to trade on.
    Size,
    /// The order template the chart's orders are bracketed with: its icon
    /// alone while it is on none, and its name beside it once one is
    /// picked. Nothing at all unless the chart has an account to trade on.
    OrderTemplate,
    /// The position the chart trades, its size signed: "+2", "-1". Nothing
    /// at all unless the chart's account holds a position in what it
    /// trades.
    Position,
    /// That position's open P&L, the word quiet and the money in the profit
    /// or loss colour: "Pos P&L +$125.00", "Pos P&L -0.50R". Nothing at all
    /// until the trading service has said it.
    Total,
    /// The preset resolutions as a row of buttons, on the focused chart only.
    Stripe,
    /// The chart title, given in its menu, its settings or with
    /// `chart set --title`. Clicked, it is edited where it stands. On a chart
    /// with none it is blank until the pointer is on it.
    Title,
    /// The gear that opens the chart's settings.
    Settings,
    /// The infinity sign that says whether the chart is linked to the
    /// window's symbol.
    Link,
    /// The corner that grows the chart to fill the window, with a second
    /// chart on screen: last, at the chart's very corner.
    Maximize,
}

impl Part {
    pub const ALL: [Part; 17] = [
        Part::Symbol,
        Part::Resolution,
        Part::Change,
        Part::Template,
        Part::Title,
        Part::Account,
        Part::Feed,
        Part::DayPnl,
        Part::Trade,
        Part::Size,
        Part::OrderTemplate,
        Part::Position,
        Part::Total,
        Part::Stripe,
        Part::Settings,
        Part::Link,
        Part::Maximize,
    ];

    /// The section it is in until somebody places it, or `None` for a part
    /// that is only there once somebody adds it. The day's move follows the
    /// resolution, the last word of the line saying what the chart is of.
    /// The feed is at home on the left because it costs nothing: with one feed it draws nothing and
    /// takes no room. The account, the day's P&L, Buy, Sell, the quantity
    /// and the position held lead the corner, the account first, saying what the rest
    /// trade on, ahead of the three controls that always stood in it, in
    /// the order they stood; with one account the account draws nothing,
    /// and without an account to trade on, none of them does. The chart's title
    /// has the center, where the resolutions stripe stood before there were
    /// titles: the resolution beside the symbol already offers every one.
    pub fn home(self) -> Option<Section> {
        match self {
            Part::Title => Some(Section::Center),
            Part::Symbol => Some(Section::Left),
            Part::Resolution => Some(Section::Left),
            Part::Change => Some(Section::Left),
            Part::Template => None,
            Part::Account => Some(Section::Right),
            Part::Feed => Some(Section::Left),
            Part::DayPnl => Some(Section::Right),
            Part::Trade => Some(Section::Right),
            Part::Size => Some(Section::Right),
            Part::OrderTemplate => Some(Section::Right),
            Part::Position => Some(Section::Right),
            Part::Total => Some(Section::Right),
            Part::Stripe => None,
            Part::Settings => Some(Section::Right),
            Part::Maximize => Some(Section::Right),
            Part::Link => Some(Section::Right),
        }
    }

    /// How it is written down and typed.
    pub fn key(self) -> &'static str {
        match self {
            Part::Symbol => "symbol",
            Part::Resolution => "resolution",
            Part::Change => "change",
            Part::Template => "template",
            Part::Account => "account",
            Part::Feed => "feed",
            Part::DayPnl => "day_pnl",
            Part::Trade => "trade",
            Part::Size => "size",
            Part::OrderTemplate => "order_template",
            Part::Position => "position",
            Part::Total => "total",
            Part::Stripe => "stripe",
            Part::Title => "title",
            Part::Settings => "settings",
            Part::Maximize => "maximize",
            Part::Link => "link",
        }
    }

    pub fn from_key(key: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|part| part.key() == key)
    }

    /// How a list of them names it.
    pub fn label(self) -> &'static str {
        match self {
            Part::Symbol => "Symbol",
            Part::Resolution => "Resolution",
            Part::Change => "Daily change",
            Part::Template => "Chart template",
            Part::Account => "Account",
            Part::Feed => "Data feed",
            Part::DayPnl => "Day P&L",
            Part::Trade => "Buy/Sell",
            Part::Size => "Quantity",
            Part::OrderTemplate => "Order template",
            Part::Position => "Current position",
            Part::Total => "Position P&L",
            Part::Stripe => "Resolutions stripe",
            Part::Title => "Chart title",
            Part::Settings => "Chart settings",
            Part::Maximize => "Maximize",
            Part::Link => "Link",
        }
    }
}

/// The whole header: what each section shows, in order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Header {
    pub left: Vec<Part>,
    pub center: Vec<Part>,
    pub right: Vec<Part>,
}

impl Header {
    /// What a chart shows when nobody has chosen.
    pub fn standard() -> Header {
        Header {
            left: standard(Section::Left),
            center: standard(Section::Center),
            right: standard(Section::Right),
        }
    }

    pub fn section(&self, section: Section) -> &[Part] {
        match section {
            Section::Left => &self.left,
            Section::Center => &self.center,
            Section::Right => &self.right,
        }
    }

    fn section_mut(&mut self, section: Section) -> &mut Vec<Part> {
        match section {
            Section::Left => &mut self.left,
            Section::Center => &mut self.center,
            Section::Right => &mut self.right,
        }
    }

    pub fn contains(&self, part: Part) -> bool {
        Section::ALL.into_iter().any(|section| self.section(section).contains(&part))
    }

    /// Put `parts` in `section`, taking each out of the others: a part is
    /// in the header once, wherever it was put last.
    pub fn set(&mut self, section: Section, parts: Vec<Part>) {
        for other in Section::ALL.into_iter().filter(|other| *other != section) {
            self.section_mut(other).retain(|part| !parts.contains(part));
        }
        *self.section_mut(section) = parts;
    }
}

/// What `section` shows when nobody has chosen: the parts at home in it, in
/// the order [`Part::ALL`] lists them, except that the data feed leads the
/// left, its dot standing over the legend's dots.
pub fn standard(section: Section) -> Vec<Part> {
    let mut parts: Vec<Part> = Part::ALL.into_iter().filter(|part| part.home() == Some(section)).collect();
    if let Some(at) = parts.iter().position(|part| *part == Part::Feed) {
        let feed = parts.remove(at);
        parts.insert(0, feed);
    }
    parts
}

/// The parts named in `keys`, in order, skipping any this build does not
/// know — a header written by a newer build keeps what this one can show
/// rather than losing the whole arrangement it was stored in.
pub fn from_keys<S: AsRef<str>>(keys: &[S]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for part in keys.iter().filter_map(|key| Part::from_key(key.as_ref())) {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts
}

pub fn keys(parts: &[Part]) -> Vec<String> {
    parts.iter().map(|part| part.key().to_string()).collect()
}

/// `symbol,resolution,change`, as typed; `none` for an empty section.
///
/// Refuses a name it does not know and a part named twice, rather than
/// dropping either: a header that came out different from the one typed would
/// look as though the command worked.
pub fn parse(text: &str) -> Result<Vec<Part>, String> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    let mut parts = Vec::new();
    for key in text.split(',').map(|key| key.trim().to_lowercase()) {
        let Some(part) = Part::from_key(&key) else {
            return Err(format!(
                "{key:?} is not part of a header; try {}",
                Part::ALL.into_iter().map(Part::key).collect::<Vec<_>>().join(", ")
            ));
        };
        if parts.contains(&part) {
            return Err(format!("{key} is named twice"));
        }
        parts.push(part);
    }
    Ok(parts)
}

/// The way [`parse`] reads it.
pub fn spell(parts: &[Part]) -> String {
    match parts.is_empty() {
        true => "none".to_string(),
        false => keys(parts).join(","),
    }
}

/// The header that shipped while the day's P&L ended the left, as
/// Preferences wrote it out once anybody touched it or restored it: read as
/// [`Header::standard`], so a header that was only ever the standard one
/// follows the standard to the P&L's place on the right.
const BEFORE_PNL_MOVED: [(&str, &str); 3] = [
    (SETTING, "feed,symbol,resolution,account,day_pnl"),
    (CENTER_SETTING, "stripe"),
    (RIGHT_SETTING, "trade,size,settings,maximize,link"),
];

/// The header that shipped before charts had titles, with the resolutions
/// stripe in the center, as Preferences wrote it out once anybody touched it
/// or restored it: read as [`Header::standard`] too, so a header that was
/// only ever the standard one gets the title where the stripe was. One that
/// differs from it in anything is somebody's, and kept.
const BEFORE_TITLES: [(&str, &str); 3] = [
    (SETTING, "feed,symbol,resolution,account"),
    (CENTER_SETTING, "stripe"),
    (RIGHT_SETTING, "day_pnl,trade,size,settings,maximize,link"),
];

/// The header that shipped while the account ended the left, as
/// Preferences wrote it out: read as [`Header::standard`] too, so a header
/// that was only ever the standard one gets the account at the head of the
/// right, ahead of the P&L.
const BEFORE_ACCOUNT_MOVED: [(&str, &str); 3] = [
    (SETTING, "feed,symbol,resolution,account"),
    (CENTER_SETTING, "title"),
    (RIGHT_SETTING, "day_pnl,trade,size,settings,maximize,link"),
];

/// The header that shipped before the day's move was in it, as
/// Preferences wrote it out: read as [`Header::standard`] too, so a header
/// that was only ever the standard one gets the move after the resolution.
/// A left of anybody's own was written without it, and is kept so.
const BEFORE_CHANGE: [(&str, &str); 3] = [
    (SETTING, "feed,symbol,resolution"),
    (CENTER_SETTING, "title"),
    (RIGHT_SETTING, "account,day_pnl,trade,size,settings,maximize,link"),
];

/// The header that shipped before the position held was in it, as
/// Preferences wrote it out: read as [`Header::standard`] too, so a header
/// that was only ever the standard one gets the position after the
/// quantity. One of anybody's own is kept without it.
const BEFORE_POSITION: [(&str, &str); 3] = [
    (SETTING, "feed,symbol,resolution,change"),
    (CENTER_SETTING, "title"),
    (RIGHT_SETTING, "account,day_pnl,trade,size,settings,maximize,link"),
];

/// The header that shipped before charts had an order template, as
/// Preferences wrote it out: read as [`Header::standard`] too. One of
/// anybody's own gains the template after the quantity, and the total after
/// the position, through [`GAINED`].
const BEFORE_ORDER_TEMPLATE: [(&str, &str); 3] = [
    (SETTING, "feed,symbol,resolution,change"),
    (CENTER_SETTING, "title"),
    (RIGHT_SETTING, "account,day_pnl,trade,size,position,settings,maximize,link"),
];

/// Whether what is stored is `old`, a standard header of an earlier build:
/// some section written, and every written one as it shipped.
fn stored_as(store: &Store, old: &[(&str, &str)]) -> bool {
    old.iter().any(|(key, _)| store.setting(key).is_some())
        && old.iter().all(|(key, value)| store.setting(key).is_none_or(|text| text == *value))
}

/// The header every chart shows.
///
/// Read leniently, where [`parse`] is strict: a part only a newer build knows
/// is left out rather than costing the whole line, since the settings may
/// have been written by one. A section never stored is its standard one,
/// which is what keeps a header stored before there were sections as it was:
/// its line is the left, the stripe stays in the center, and the controls
/// stay in the corner. A part stored in two sections is in the first of
/// them, the left being the section that was always there.
pub fn load(store: &Store) -> Header {
    let pnl_moved = BEFORE_PNL_MOVED.iter().all(|(key, value)| store.setting(key).is_none_or(|text| text == *value))
        && store.setting(SETTING).is_some();
    if pnl_moved || stored_as(store, &BEFORE_TITLES) || stored_as(store, &BEFORE_ACCOUNT_MOVED)
        || stored_as(store, &BEFORE_CHANGE)
        || stored_as(store, &BEFORE_POSITION)
        || stored_as(store, &BEFORE_ORDER_TEMPLATE)
    {
        return Header::standard();
    }
    let mut header = Header { left: Vec::new(), center: Vec::new(), right: Vec::new() };
    let mut placed: Vec<Part> = Vec::new();
    for section in Section::ALL {
        let mut parts = load_section(store, section);
        parts.retain(|part| !placed.contains(part));
        placed.extend(parts.iter().copied());
        *header.section_mut(section) = parts;
    }
    // A left written before the account moved to the right said where the
    // account was, or that it was not wanted: the standard right does not
    // bring it back.
    if store.setting(SETTING).is_some() && store.setting(RIGHT_SETTING).is_none() {
        header.right.retain(|part| *part != Part::Account);
    }
    // And the other way: a right written with the left never stored is
    // beside the standard left, which held the account when the right did
    // not. Every header written since writes the left too, so the account
    // was shown, and stays: where the standard has it now, leading the right.
    if store.setting(SETTING).is_none() && store.setting(RIGHT_SETTING).is_some() && !placed.contains(&Part::Account) {
        header.right.insert(0, Part::Account);
    }
    gain(&mut header, &known(store));
    maximize_last(&mut header);
    header
}

/// Maximize is the chart's very corner. Builds before stood the link after
/// it, and every header they wrote out has the two together in that order:
/// read back, they swap, so that the link sits inside the corner as it does
/// now. The two anywhere else are where somebody put them.
fn maximize_last(header: &mut Header) {
    for section in Section::ALL {
        let parts = header.section_mut(section);
        if let Some(at) = parts.windows(2).position(|pair| pair == [Part::Maximize, Part::Link]) {
            parts.swap(at, at + 1);
        }
    }
}

/// The parts the build that last saved the header knew; none of those in
/// [`GAINED`] for one that saved it before they existed.
fn known(store: &Store) -> Vec<Part> {
    store.setting(KNOWN_SETTING).map(|text| from_keys(&text.split(',').map(str::trim).collect::<Vec<_>>())).unwrap_or_default()
}

/// Give `header` each part in [`GAINED`] the build that saved it did not
/// know, after the one it follows.
fn gain(header: &mut Header, known: &[Part]) {
    for (part, after) in GAINED {
        if known.contains(&part) || header.contains(part) {
            continue;
        }
        for section in Section::ALL {
            let parts = header.section_mut(section);
            if let Some(at) = parts.iter().position(|placed| *placed == after) {
                parts.insert(at + 1, part);
                break;
            }
        }
    }
}

fn load_section(store: &Store, section: Section) -> Vec<Part> {
    match store.setting(section.setting()) {
        None => standard(section),
        Some(text) if text.trim().eq_ignore_ascii_case("none") => Vec::new(),
        Some(text) => from_keys(&text.split(',').map(str::trim).collect::<Vec<_>>()),
    }
}

pub fn save(store: &Store, header: &Header) {
    store.set_setting(SETTING, &spell(&header.left));
    store.set_setting(CENTER_SETTING, &spell(&header.center));
    store.set_setting(RIGHT_SETTING, &spell(&header.right));
    store.set_setting(KNOWN_SETTING, &keys(&Part::ALL).join(","));
}

/// A day's move as the header writes it: `+1.25%`.
pub fn change_text(change_pct: f64) -> String {
    format!("{change_pct:+.2}%")
}

/// The colour a day's move is written in: the theme's own up and down,
/// its palette's green and rose unless somebody set its candles by hand,
/// turned round only on a chart whose rises are red. Not the chart's bar
/// colouring: Monochrome candles still have a green rise here. A move of
/// exactly nothing has none, and is written in the header's own text.
pub fn change_colour(theme: &omacharts_engine::Theme, swapped: bool, change: f64) -> Option<String> {
    use omacharts_engine::Direction;
    let bars = omacharts_engine::theme::theme_bars(theme);
    let (up, down) = if swapped { (bars.down, bars.up) } else { (bars.up, bars.down) };
    match Direction::of_change(change) {
        Direction::Up => Some(up),
        Direction::Down => Some(down),
        Direction::Flat => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_is_typed_and_written_the_same_way() {
        let parts = parse("Symbol, change,template").unwrap();
        assert_eq!(parts, vec![Part::Symbol, Part::Change, Part::Template]);
        assert_eq!(spell(&parts), "symbol,change,template");
        assert_eq!(parse("stripe").unwrap(), vec![Part::Stripe]);
        assert_eq!(parse("none").unwrap(), Vec::new());
        assert_eq!(spell(&[]), "none");
        assert!(parse("symbol,price").is_err());
        assert!(parse("symbol,symbol").is_err());
    }

    #[test]
    fn what_is_saved_is_what_every_chart_shows() {
        let store = Store::memory().unwrap();
        assert_eq!(load(&store), Header::standard());
        let header =
            Header { left: vec![Part::Change, Part::Symbol], center: vec![Part::Stripe], right: vec![Part::Settings] };
        save(&store, &header);
        assert_eq!(load(&store), header);
        let empty = Header { left: Vec::new(), center: Vec::new(), right: Vec::new() };
        save(&store, &empty);
        assert_eq!(load(&store), empty);
    }

    /// Out of the box the left is the data feed's dot and then the line
    /// every chart always had, ending on the day's move; the center the chart's title, and the right
    /// the day's P&L, Buy, Sell and the quantity ahead of the three
    /// controls that always stood in its corner, in their order. The
    /// stripe is only there once somebody adds it.
    #[test]
    fn the_standard_header_is_the_line_the_title_and_the_corner() {
        let header = Header::standard();
        assert_eq!(header.left, vec![Part::Feed, Part::Symbol, Part::Resolution, Part::Change]);
        assert_eq!(header.center, vec![Part::Title]);
        assert!(!header.contains(Part::Stripe));
        assert_eq!(
            header.right,
            vec![Part::Account, Part::DayPnl, Part::Trade, Part::Size, Part::OrderTemplate, Part::Position, Part::Total, Part::Settings, Part::Link, Part::Maximize]
        );
    }

    /// A header saved as the one that shipped with the account at the end
    /// of the left is the standard one now, the account leading the right;
    /// one that differs from it in anything is kept as it was saved.
    #[test]
    fn the_old_standard_header_moves_the_account_to_the_right() {
        let store = Store::memory().unwrap();
        for (key, value) in BEFORE_ACCOUNT_MOVED {
            store.set_setting(key, value);
        }
        assert_eq!(load(&store), Header::standard());
        assert_eq!(load(&store).right[0], Part::Account);
        store.set_setting(SETTING, "symbol,feed,resolution,account");
        let kept = load(&store);
        assert_eq!(kept.left, vec![Part::Symbol, Part::Feed, Part::Resolution, Part::Account]);
        assert_eq!(kept.right, vec![Part::DayPnl, Part::Trade, Part::Size, Part::OrderTemplate, Part::Settings, Part::Link, Part::Maximize]);
        store.set_setting(SETTING, "feed,symbol,resolution,account");
        store.set_setting(RIGHT_SETTING, "trade,day_pnl,size,settings,maximize,link");
        assert_eq!(load(&store).left, vec![Part::Feed, Part::Symbol, Part::Resolution, Part::Account], "a right of its own");
    }

    /// A right of somebody's own stored with no left, from when the
    /// standard left held the account: the account is still in the header,
    /// leading the right as the standard has it now, and never twice.
    #[test]
    fn a_right_stored_alone_keeps_the_account() {
        let store = Store::memory().unwrap();
        store.set_setting(RIGHT_SETTING, "trade,size,settings,link");
        let header = load(&store);
        assert_eq!(header.left, standard(Section::Left));
        assert_eq!(header.right, vec![Part::Account, Part::Trade, Part::Size, Part::OrderTemplate, Part::Settings, Part::Link]);
        store.set_setting(RIGHT_SETTING, "trade,account,link");
        assert_eq!(load(&store).right, vec![Part::Trade, Part::Account, Part::Link], "where it was put");
        store.set_setting(CENTER_SETTING, "title,account");
        store.set_setting(RIGHT_SETTING, "trade,link");
        assert_eq!(load(&store).right, vec![Part::Trade, Part::Link], "in the center already");
        // Written whole, as every header is now, it is as it was written.
        save(&store, &Header { left: vec![Part::Symbol], center: Vec::new(), right: vec![Part::Link] });
        assert_eq!(load(&store).right, vec![Part::Link]);
    }

    /// A header saved as the one that shipped before the day's move was in
    /// it is the standard one now, the move after the resolution, whether
    /// all of it was written down or some; a left of anybody's own, or a
    /// header that differs in anything, is kept as it was saved, without it.
    #[test]
    fn the_old_standard_header_gains_the_day_s_move() {
        let store = Store::memory().unwrap();
        for (key, value) in BEFORE_CHANGE {
            store.set_setting(key, value);
        }
        assert_eq!(load(&store), Header::standard());
        assert_eq!(load(&store).left, vec![Part::Feed, Part::Symbol, Part::Resolution, Part::Change]);
        store.remove_setting(CENTER_SETTING);
        assert_eq!(load(&store), Header::standard());

        store.set_setting(SETTING, "symbol,resolution");
        assert_eq!(load(&store).left, vec![Part::Symbol, Part::Resolution], "a left of its own");
        assert!(!load(&store).contains(Part::Change));

        store.set_setting(SETTING, "feed,symbol,resolution");
        store.set_setting(RIGHT_SETTING, "settings,maximize,link");
        assert_eq!(load(&store).left, vec![Part::Feed, Part::Symbol, Part::Resolution], "a right of its own");
        assert!(!load(&store).contains(Part::Change));
    }

    /// A header saved as the one that shipped before the position held was
    /// in it is the standard one now, the position after the quantity and
    /// ahead of the controls, whether all of it was written down or some; a
    /// header of anybody's own is kept as it was saved, without it.
    #[test]
    fn the_old_standard_header_gains_the_current_position() {
        let store = Store::memory().unwrap();
        for (key, value) in BEFORE_POSITION {
            store.set_setting(key, value);
        }
        assert_eq!(load(&store), Header::standard());
        assert_eq!(
            load(&store).right,
            vec![Part::Account, Part::DayPnl, Part::Trade, Part::Size, Part::OrderTemplate, Part::Position, Part::Total, Part::Settings, Part::Link, Part::Maximize]
        );
        store.remove_setting(CENTER_SETTING);
        assert_eq!(load(&store), Header::standard());

        store.set_setting(RIGHT_SETTING, "day_pnl,account,trade,size,settings,maximize,link");
        let kept = load(&store);
        assert_eq!(kept.right, vec![Part::DayPnl, Part::Account, Part::Trade, Part::Size, Part::OrderTemplate, Part::Settings, Part::Link, Part::Maximize]);
        assert!(!kept.contains(Part::Position), "a right of its own");

        store.set_setting(RIGHT_SETTING, "account,day_pnl,trade,size,settings,maximize,link");
        store.set_setting(SETTING, "symbol,resolution");
        assert!(!load(&store).contains(Part::Position), "a left of its own");

        // Typed and named like the other parts.
        assert_eq!(parse("position,size"), Ok(vec![Part::Position, Part::Size]));
        assert_eq!(Part::Position.label(), "Current position");
    }

    /// A header saved as the one that shipped before charts had an order
    /// template is the standard one now. One of anybody's own gains the
    /// template right after the quantity and the total right after the
    /// position, where each showed before it was a part of its own, so
    /// nothing moves; one without the quantity or the position gains nothing
    /// for it.
    #[test]
    fn a_header_saved_before_the_order_template_and_the_total_gains_them_where_they_showed() {
        let store = Store::memory().unwrap();
        for (key, value) in BEFORE_ORDER_TEMPLATE {
            store.set_setting(key, value);
        }
        assert_eq!(load(&store), Header::standard());
        store.set_setting(RIGHT_SETTING, "account,day_pnl,size,settings,maximize,link");
        assert_eq!(
            load(&store).right,
            vec![Part::Account, Part::DayPnl, Part::Size, Part::OrderTemplate, Part::Settings, Part::Link, Part::Maximize]
        );
        store.set_setting(RIGHT_SETTING, "position,trade,size,link");
        assert_eq!(
            load(&store).right,
            vec![Part::Position, Part::Total, Part::Trade, Part::Size, Part::OrderTemplate, Part::Link]
        );
        store.set_setting(SETTING, "symbol,size");
        assert_eq!(load(&store).left, vec![Part::Symbol, Part::Size, Part::OrderTemplate], "beside the quantity, wherever it is");
        assert_eq!(load(&store).right, vec![Part::Position, Part::Total, Part::Trade, Part::Link]);
        store.set_setting(SETTING, "symbol");
        store.set_setting(RIGHT_SETTING, "settings,link");
        let without = load(&store);
        assert!(!without.contains(Part::OrderTemplate) && !without.contains(Part::Total), "{without:?}");
        assert_eq!(parse("order_template,total"), Ok(vec![Part::OrderTemplate, Part::Total]));
        assert_eq!(Part::OrderTemplate.label(), "Order template");
        assert_eq!(Part::Total.label(), "Position P&L");
        assert_eq!(Part::DayPnl.label(), "Day P&L");
        assert_eq!(Part::Trade.label(), "Buy/Sell");
    }

    /// Once a build that knows them has saved the header, a part taken out
    /// stays out: the order template, the total and Buy/Sell come and go
    /// like any other part.
    #[test]
    fn a_part_taken_out_stays_out() {
        let store = Store::memory().unwrap();
        let mut header = Header::standard();
        header.right.retain(|part| ![Part::OrderTemplate, Part::Total, Part::Trade].contains(part));
        save(&store, &header);
        assert_eq!(load(&store), header);
        header.right.insert(0, Part::Total);
        header.left.push(Part::Trade);
        save(&store, &header);
        assert_eq!(load(&store), header);
    }

    /// A header saved as the one that shipped with the P&L at the end of
    /// the left is the standard one now, P&L on the right; one that differs
    /// from it in anything is kept as it was saved.
    #[test]
    fn the_old_standard_header_follows_the_p_l_to_the_right() {
        let store = Store::memory().unwrap();
        for (key, value) in BEFORE_PNL_MOVED {
            store.set_setting(key, value);
        }
        assert_eq!(load(&store), Header::standard());
        store.remove_setting(CENTER_SETTING);
        assert_eq!(load(&store), Header::standard());
        store.set_setting(CENTER_SETTING, "none");
        assert_eq!(load(&store).left, vec![Part::Feed, Part::Symbol, Part::Resolution, Part::Account, Part::DayPnl]);
        assert_eq!(load(&store).center, Vec::new());
    }

    /// A header saved as the one that shipped before there were titles,
    /// the stripe in the center, is the standard one now, the title where
    /// the stripe was, whether all of it was written down or some; one that
    /// differs from it in anything is kept as it was saved, stripe and all.
    #[test]
    fn the_old_standard_header_gives_the_center_to_the_title() {
        let store = Store::memory().unwrap();
        for (key, value) in BEFORE_TITLES {
            store.set_setting(key, value);
        }
        assert_eq!(load(&store), Header::standard());
        store.remove_setting(SETTING);
        assert_eq!(load(&store), Header::standard());
        store.set_setting(SETTING, "symbol,resolution");
        let kept = load(&store);
        assert_eq!(kept.left, vec![Part::Symbol, Part::Resolution]);
        assert_eq!(kept.center, vec![Part::Stripe]);
        assert!(!kept.contains(Part::Title));
    }

    /// A header stored before there were sections keeps its line on the
    /// left, and has the standard center and the controls in the corner.
    #[test]
    fn a_header_stored_before_sections_is_unchanged() {
        let store = Store::memory().unwrap();
        store.set_setting(SETTING, "change,symbol,account");
        assert_eq!(
            load(&store),
            Header {
                left: vec![Part::Change, Part::Symbol, Part::Account],
                center: vec![Part::Title],
                right: vec![Part::DayPnl, Part::Trade, Part::Size, Part::OrderTemplate, Part::Position, Part::Total, Part::Settings, Part::Link, Part::Maximize],
            }
        );
        store.set_setting(SETTING, "none");
        assert_eq!(load(&store).left, Vec::new());
        assert_eq!(load(&store).center, vec![Part::Title]);
    }

    /// Placing a part in one section takes it out of the others; and a
    /// part stored in two, which only a hand-written setting can do, is
    /// shown once, in the first of them.
    #[test]
    fn a_part_is_in_the_header_once() {
        let corner = vec![Part::Account, Part::DayPnl, Part::Trade, Part::Size, Part::OrderTemplate, Part::Position, Part::Total, Part::Settings, Part::Link, Part::Maximize];
        let mut header = Header::standard();
        header.set(Section::Left, vec![Part::Symbol, Part::Stripe]);
        assert_eq!(header, Header { left: vec![Part::Symbol, Part::Stripe], center: vec![Part::Title], right: corner.clone() });
        header.set(Section::Center, vec![Part::Symbol]);
        assert_eq!(header, Header { left: vec![Part::Stripe], center: vec![Part::Symbol], right: corner.clone() });
        header.set(Section::Right, vec![Part::Stripe, Part::Settings]);
        assert_eq!(
            header,
            Header { left: Vec::new(), center: vec![Part::Symbol], right: vec![Part::Stripe, Part::Settings] }
        );

        let store = Store::memory().unwrap();
        store.set_setting(SETTING, "symbol,stripe");
        store.set_setting(CENTER_SETTING, "stripe,change,settings");
        store.set_setting(RIGHT_SETTING, "settings,change,link");
        assert_eq!(
            load(&store),
            Header { left: vec![Part::Symbol, Part::Stripe], center: vec![Part::Change, Part::Settings], right: vec![Part::Link] }
        );
    }

    /// The corner's controls are parts like the others: typed by name,
    /// placed in any section, and taken out.
    #[test]
    fn the_corner_s_controls_are_parts() {
        assert_eq!(parse("settings,maximize,link").unwrap(), vec![Part::Settings, Part::Maximize, Part::Link]);
        assert_eq!(parse("feed,account").unwrap(), vec![Part::Feed, Part::Account]);
        let store = Store::memory().unwrap();
        store.set_setting(RIGHT_SETTING, "none");
        store.set_setting(SETTING, "settings,symbol");
        let header = load(&store);
        assert_eq!(header.right, Vec::new());
        assert_eq!(header.left, vec![Part::Settings, Part::Symbol]);
        assert!(!header.contains(Part::Maximize));
    }

    /// A newer build's part is dropped, not the header: the rest still shows.
    #[test]
    fn a_part_this_build_does_not_know_is_left_out() {
        assert_eq!(from_keys(&["symbol", "volume", "symbol", "change"]), vec![Part::Symbol, Part::Change]);
        let store = Store::memory().unwrap();
        store.set_setting(SETTING, "volume,change,symbol");
        assert_eq!(load(&store).left, vec![Part::Change, Part::Symbol]);
    }

    /// Green up and red down, from the palette, whatever the chart's own
    /// bar colouring; red up turns them round; nothing at all is the text.
    #[test]
    fn a_change_is_coloured_from_the_palette() {
        let theme = omacharts_engine::theme::builtin_themes().remove(0);
        let green = theme.swatch("Green").unwrap().hex.clone();
        let rose = theme.swatch("Rose").unwrap().hex.clone();
        assert_eq!(change_colour(&theme, false, 0.01), Some(green.clone()), "a cent up");
        assert_eq!(change_colour(&theme, false, -0.01), Some(rose.clone()), "a cent down");
        assert_eq!(change_colour(&theme, false, 0.0), None);
        assert_eq!(change_colour(&theme, true, 1.0), Some(rose));
        assert_eq!(change_colour(&theme, true, -1.0), Some(green));
    }

    #[test]
    fn a_change_reads_with_its_sign() {
        assert_eq!(change_text(-1.0), "-1.00%");
        assert_eq!(change_text(0.256), "+0.26%");
    }
}
