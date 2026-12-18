//! Link groups: which charts share a symbol, and which charts a click in a
//! chartbook's rail moves.
//!
//! Numbered, coloured groups, the way trading platforms have long done it.
//! Charts in one group always show one symbol: change any of them and the
//! rest follow, wherever they are. A rail linked to a group sends its
//! clicks to that group, and a chart on no group changes only when somebody
//! changes that chart.
//!
//! The group is identity and the colour is only how it is recognised. The
//! colour comes from the theme and changes when the theme does, while "these
//! two charts are Group 3" has to stay true across a theme switch, a restart
//! and a palette somebody edited. So nothing stores a colour:
//! [`LinkGroup::colour`] resolves one each time it is asked, the bargain
//! [`ColorChoice`](crate::theme::ColorChoice) strikes for indicators.

use std::fmt;

use serde::de::Visitor;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::theme::{delta_e, held_to, ContrastBand, Oklch, Theme, NEUTRAL};

/// How many groups there are. Ten: the number row reaches nine of them,
/// and the tenth is in the picker and on Ctrl+L.
pub const GROUP_COUNT: u8 = 10;

/// What each group wears, Group 1 first.
///
/// The six hues of [`SWATCH_SEQUENCE`](crate::theme::SWATCH_SEQUENCE) come
/// first, so somebody using the groups in order gets the colours chosen to
/// stay apart. Then Green and Rose, which are the candles' up and down: a
/// dot in either reads for a moment as a chart that is up or down, which is
/// fine to choose and bad to be handed first. Then the theme's neutral, and
/// last a grey, which are the two colours with no hue of their own.
pub const GROUP_SWATCHES: [&str; GROUP_COUNT as usize] =
    ["Blue", "Amber", "Violet", "Teal", "Orange", "Cyan", "Green", "Rose", NEUTRAL, GREY];

/// The name of the last group's colour, which no palette carries: worked out
/// from the theme, as the neutral is.
pub const GREY: &str = "Grey";

/// What the grey is held to against the chart: WCAG's floor for a graphic
/// that carries meaning, and no real ceiling, since a dot you asked to see
/// cannot be too easy to see.
const GREY_CONTRAST: ContrastBand = ContrastBand::new(3.0, 21.0);

/// Which charts a chart shares its symbol with, or which charts a watchlist
/// moves.
///
/// `Unlinked` is its own state rather than an eleventh group: a chart on no
/// group never moves because of another chart or a list, and a group of one
/// quietly gains a member the moment a second chart joins it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub enum LinkGroup {
    #[default]
    Unlinked,
    /// 1 through [`GROUP_COUNT`]. Made through [`LinkGroup::numbered`], which
    /// is the only thing that can promise that.
    Group(u8),
}

/// Every choice a picker offers, in its order: the way out first, then the
/// groups. Ctrl+L walks the same order.
pub const ALL: [LinkGroup; 1 + GROUP_COUNT as usize] = [
    LinkGroup::Unlinked,
    LinkGroup::Group(1),
    LinkGroup::Group(2),
    LinkGroup::Group(3),
    LinkGroup::Group(4),
    LinkGroup::Group(5),
    LinkGroup::Group(6),
    LinkGroup::Group(7),
    LinkGroup::Group(8),
    LinkGroup::Group(9),
    LinkGroup::Group(10),
];

impl LinkGroup {
    /// A group by number, and `Unlinked` for 0 and anything past the last.
    ///
    /// Lenient rather than fallible on purpose: this is reached from stored
    /// state, and a number from a version with more groups should cost a
    /// chart its link, not cost somebody their layout.
    pub fn numbered(n: u8) -> LinkGroup {
        match n {
            1..=GROUP_COUNT => LinkGroup::Group(n),
            _ => LinkGroup::Unlinked,
        }
    }

    /// Its number, 0 for `Unlinked`: how it is written down.
    pub fn number(self) -> u8 {
        match self {
            LinkGroup::Unlinked => 0,
            LinkGroup::Group(n) => n,
        }
    }

    pub fn is_linked(self) -> bool {
        matches!(self, LinkGroup::Group(_))
    }

    /// The group after this one, or before it when `back`, round the
    /// picker's order: what Ctrl+L and Ctrl+Shift+L do.
    pub fn cycled(self, back: bool) -> LinkGroup {
        let at = ALL.iter().position(|group| *group == self).unwrap_or(0);
        let step = if back { ALL.len() - 1 } else { 1 };
        ALL[(at + step) % ALL.len()]
    }

    /// The name of the colour it wears, for a group.
    pub fn swatch(self) -> Option<&'static str> {
        match self {
            LinkGroup::Unlinked => None,
            LinkGroup::Group(n) => GROUP_SWATCHES.get(usize::from(n).wrapping_sub(1)).copied(),
        }
    }

    /// The colour to draw this group in, against `theme`, and nothing for
    /// `Unlinked`.
    ///
    /// A theme missing a swatch falls back to its accent, as a
    /// [`ColorChoice`](crate::theme::ColorChoice) does: a group with no
    /// colour at all would be a group nobody can see a chart is in.
    pub fn colour(self, theme: &Theme) -> Option<String> {
        let name = self.swatch()?;
        Some(match name {
            NEUTRAL => theme.neutral(),
            GREY => grey(theme),
            name => muted(&palette(name, theme), theme, strength(theme)),
        })
    }

    /// How a command spells it: `unlinked`, or the group's number.
    pub fn key(self) -> String {
        match self {
            LinkGroup::Unlinked => "unlinked".to_string(),
            LinkGroup::Group(n) => n.to_string(),
        }
    }

    /// Read what a command was given: `unlinked` (or `none`, or 0), a number
    /// from 1 to 10, or `group 3` as the picker writes it. `None` for
    /// anything else, so a typo is refused rather than unlinking a chart.
    pub fn from_key(key: &str) -> Option<LinkGroup> {
        let key = key.trim().to_ascii_lowercase();
        if matches!(key.as_str(), "unlinked" | "none" | "0") {
            return Some(LinkGroup::Unlinked);
        }
        let number = key.strip_prefix("group").unwrap_or(&key).trim();
        match number.parse::<u8>() {
            Ok(n) if (1..=GROUP_COUNT).contains(&n) => Some(LinkGroup::Group(n)),
            _ => None,
        }
    }

    /// What a menu row calls it.
    ///
    /// By number rather than by colour, because the number is what stays
    /// true: the colour is today's theme's answer, and a picker offering
    /// "Amber" would be naming the swatch rather than the group.
    pub fn label(self) -> String {
        match self {
            LinkGroup::Unlinked => "Unlinked".to_string(),
            LinkGroup::Group(n) => format!("Group {n}"),
        }
    }
}

/// What a chart is linked to: a group, or none, as a rail can be, or the
/// group its chartbook's rail is on.
///
/// `Watchlist` is a choice of its own rather than the rail's group copied in,
/// because it goes on following the rail: link the rail to Group 2 and every
/// chart on Watchlist is in Group 2, taking its symbol, and with the rail on
/// none they are on none until it has a group again. So it is written down
/// as itself, and [`ChartLink::resolved`] says which group it means each time
/// it is asked. A rail cannot be on Watchlist: it is what Watchlist follows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ChartLink {
    Group(LinkGroup),
    Watchlist,
}

impl Default for ChartLink {
    fn default() -> ChartLink {
        ChartLink::Group(LinkGroup::Unlinked)
    }
}

impl From<LinkGroup> for ChartLink {
    fn from(group: LinkGroup) -> ChartLink {
        ChartLink::Group(group)
    }
}

/// Every choice a chart's picker offers, in its order: the way out, then
/// the rail's group, then the groups. Ctrl+L walks the same order.
pub const CHART_LINKS: [ChartLink; 2 + GROUP_COUNT as usize] = {
    let mut all = [ChartLink::Watchlist; 2 + GROUP_COUNT as usize];
    all[0] = ChartLink::Group(LinkGroup::Unlinked);
    let mut n = 1;
    while n <= GROUP_COUNT {
        all[1 + n as usize] = ChartLink::Group(LinkGroup::Group(n));
        n += 1;
    }
    all
};

impl ChartLink {
    /// The group it puts a chart in, for a chart whose chartbook's rail is
    /// on `rail`.
    pub fn resolved(self, rail: LinkGroup) -> LinkGroup {
        match self {
            ChartLink::Group(group) => group,
            ChartLink::Watchlist => rail,
        }
    }

    /// The group it names itself, and nothing for `Watchlist`.
    pub fn group(self) -> Option<LinkGroup> {
        match self {
            ChartLink::Group(group) => Some(group),
            ChartLink::Watchlist => None,
        }
    }

    pub fn is_watchlist(self) -> bool {
        self == ChartLink::Watchlist
    }

    /// The choice after this one, or before it when `back`, round the
    /// picker's order: what Ctrl+L and Ctrl+Shift+L do to a chart.
    pub fn cycled(self, back: bool) -> ChartLink {
        let at = CHART_LINKS.iter().position(|link| *link == self).unwrap_or(0);
        let step = if back { CHART_LINKS.len() - 1 } else { 1 };
        CHART_LINKS[(at + step) % CHART_LINKS.len()]
    }

    /// How a command spells it: `watchlist`, or as [`LinkGroup::key`].
    pub fn key(self) -> String {
        match self {
            ChartLink::Group(group) => group.key(),
            ChartLink::Watchlist => WATCHLIST.to_string(),
        }
    }

    /// Read what a command was given: `watchlist`, or anything
    /// [`LinkGroup::from_key`] reads.
    pub fn from_key(key: &str) -> Option<ChartLink> {
        match key.trim().eq_ignore_ascii_case(WATCHLIST) {
            true => Some(ChartLink::Watchlist),
            false => LinkGroup::from_key(key).map(ChartLink::Group),
        }
    }

    /// What a menu row calls it.
    pub fn label(self) -> String {
        match self {
            ChartLink::Group(group) => group.label(),
            ChartLink::Watchlist => "Watchlist".to_string(),
        }
    }

    /// What a listing calls it, with the group it means now: "Watchlist
    /// (Group 2)", or "Watchlist (Unlinked)" while the rail is on none.
    pub fn described(self, rail: LinkGroup) -> String {
        match self {
            ChartLink::Group(group) => group.label(),
            ChartLink::Watchlist => format!("Watchlist ({})", rail.label()),
        }
    }
}

/// How `Watchlist` is spelt, on the command line and when written down.
const WATCHLIST: &str = "watchlist";

impl fmt::Display for ChartLink {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// How much of a palette colour's chroma a group keeps, and how far its
/// lightness is drawn towards the chart's ground, on a dark chart and on a
/// light one. A light theme's palette is already darker and quieter, and
/// muting it as far as a dark one's brings its teal onto the grey and its
/// orange onto the amber.
const MUTED_DARK: (f64, f64) = (0.6, 0.12);
const MUTED_LIGHT: (f64, f64) = (0.85, 0.0);

/// A palette colour, quietened for a group: the same hue, less of it, and on
/// a dark chart a step towards the ground. The chain is furniture in a
/// corner, and the palette at full strength is the strength of a line on the
/// chart; a group has only to be told from the other groups, not to compete
/// with the drawing.
fn muted(hex: &str, theme: &Theme, (chroma, towards): (f64, f64)) -> String {
    let (Some(colour), Some(ground)) = (Oklch::of(hex), Oklch::of(&theme.ui.background)) else {
        return hex.to_string();
    };
    Oklch { l: colour.l + (ground.l - colour.l) * towards, c: colour.c * chroma, h: colour.h }.hex()
}

/// A palette colour by name, or the accent for a theme missing it.
fn palette(name: &str, theme: &Theme) -> String {
    theme.swatch(name).map(|swatch| swatch.hex.clone()).unwrap_or_else(|| theme.ui.accent.clone())
}

/// How far a theme's groups are muted: as far as [`MUTED_DARK`] or
/// [`MUTED_LIGHT`] says, unless that brings two groups so close they read as
/// one — a palette whose teal and green are near neighbours, as
/// Catppuccin's are. Then a little less, a step at a time, until every
/// group stands apart again. Telling the groups apart is the point; the
/// quiet is only how they wear it.
fn strength(theme: &Theme) -> (f64, f64) {
    let dark = Oklch::of(&theme.ui.background).is_none_or(|ground| ground.l < 0.5);
    let (mut chroma, mut towards) = if dark { MUTED_DARK } else { MUTED_LIGHT };
    loop {
        let colours: Vec<String> = GROUP_SWATCHES
            .iter()
            .map(|name| match *name {
                NEUTRAL => theme.neutral(),
                GREY => grey(theme),
                name => muted(&palette(name, theme), theme, (chroma, towards)),
            })
            .collect();
        let apart = colours
            .iter()
            .enumerate()
            .all(|(i, a)| colours[i + 1..].iter().all(|b| delta_e(a, b) > DISTINCT));
        if apart || chroma >= 1.0 {
            return (chroma, towards);
        }
        chroma = (chroma + 0.05).min(1.0);
        towards = (towards - 0.02).max(0.0);
    }
}

/// Two groups closer than this read as one colour: where `delta_e` puts two
/// lines the eye takes for the same, with a little room above it.
const DISTINCT: f64 = 0.065;

/// The last group's colour: a grey halfway in lightness between the chart's
/// ground and the neutral, with no hue at all.
///
/// Halfway rather than the theme's muted text, which some themes make
/// nearly white and others give a lavender or a taupe: the one reads as the
/// neutral beside it, the other as one of the coloured groups. Halfway is as
/// far from both ends as a grey can stand, and with no chroma it is never
/// taken for a hue.
fn grey(theme: &Theme) -> String {
    let ground = Oklch::of(&theme.ui.background).map_or(0.0, |ground| ground.l);
    let neutral = Oklch::of(&theme.neutral()).map_or(1.0, |neutral| neutral.l);
    let grey = Oklch { l: (ground + neutral) / 2.0, c: 0.0, h: 0.0 }.hex();
    held_to(&grey, &theme.ui.background, GREY_CONTRAST, Some(0.0))
}

impl fmt::Display for LinkGroup {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.label())
    }
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

/// Written as its number, 0 for `Unlinked`.
impl Serialize for LinkGroup {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.number())
    }
}

/// Read from its number, and from everything a chart was written with
/// before.
///
/// - **A number** is a group: the nine groups of the oldest layouts are read
///   straight in, and a number past the last is `Unlinked`.
/// - **`true`**, the single link of a layout older still, is Group 1, and
///   `false` is `Unlinked`.
/// - **A link mode.** `"follow"` followed the watchlist, and every watchlist
///   comes forward on Group 1, so it goes there too. `"focus"` and
///   `"pinned"`, and any other word, are `Unlinked`.
///
/// Lenient rather than fallible, because this is read out of the stored
/// arrangement: a value it does not know should cost a chart its link, not
/// cost the user their workspace.
impl<'de> Deserialize<'de> for LinkGroup {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<LinkGroup, D::Error> {
        deserializer.deserialize_any(LinkGroupVisitor)
    }
}

struct LinkGroupVisitor;

impl Visitor<'_> for LinkGroupVisitor {
    type Value = LinkGroup;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a link group from 0 to 10")
    }

    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<LinkGroup, E> {
        Ok(match key.trim().to_ascii_lowercase().as_str() {
            "follow" => LinkGroup::Group(1),
            other => LinkGroup::from_key(other).unwrap_or_default(),
        })
    }

    fn visit_bool<E: serde::de::Error>(self, linked: bool) -> Result<LinkGroup, E> {
        Ok(if linked { LinkGroup::Group(1) } else { LinkGroup::Unlinked })
    }

    fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<LinkGroup, E> {
        Ok(LinkGroup::numbered(u8::try_from(n).unwrap_or(0)))
    }

    fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<LinkGroup, E> {
        Ok(LinkGroup::numbered(u8::try_from(n).unwrap_or(0)))
    }

    fn visit_f64<E: serde::de::Error>(self, n: f64) -> Result<LinkGroup, E> {
        // JSON has one kind of number, and a written 3 can come back as 3.0.
        Ok(match n.fract() == 0.0 && (0.0..=255.0).contains(&n) {
            true => LinkGroup::numbered(n as u8),
            false => LinkGroup::Unlinked,
        })
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<LinkGroup, E> {
        Ok(LinkGroup::Unlinked)
    }
}

/// A group as its number, as [`LinkGroup`] is written, and `Watchlist` as
/// the word.
impl Serialize for ChartLink {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ChartLink::Group(group) => group.serialize(serializer),
            ChartLink::Watchlist => serializer.serialize_str(WATCHLIST),
        }
    }
}

/// `"watchlist"`, and otherwise everything [`LinkGroup`] reads, as leniently.
impl<'de> Deserialize<'de> for ChartLink {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<ChartLink, D::Error> {
        deserializer.deserialize_any(ChartLinkVisitor)
    }
}

struct ChartLinkVisitor;

impl Visitor<'_> for ChartLinkVisitor {
    type Value = ChartLink;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a link group from 0 to 10, or \"watchlist\"")
    }

    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<ChartLink, E> {
        match key.trim().eq_ignore_ascii_case(WATCHLIST) {
            true => Ok(ChartLink::Watchlist),
            false => LinkGroupVisitor.visit_str(key).map(ChartLink::Group),
        }
    }

    fn visit_bool<E: serde::de::Error>(self, linked: bool) -> Result<ChartLink, E> {
        LinkGroupVisitor.visit_bool(linked).map(ChartLink::Group)
    }

    fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<ChartLink, E> {
        LinkGroupVisitor.visit_u64(n).map(ChartLink::Group)
    }

    fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<ChartLink, E> {
        LinkGroupVisitor.visit_i64(n).map(ChartLink::Group)
    }

    fn visit_f64<E: serde::de::Error>(self, n: f64) -> Result<ChartLink, E> {
        LinkGroupVisitor.visit_f64(n).map(ChartLink::Group)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<ChartLink, E> {
        Ok(ChartLink::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{builtin_themes, delta_e, SWATCH_NAMES, SWATCH_SEQUENCE};

    #[test]
    fn every_group_survives_being_written_down() {
        for group in ALL {
            let json = serde_json::to_string(&group).unwrap();
            assert_eq!(json, group.number().to_string());
            assert_eq!(serde_json::from_str::<LinkGroup>(&json).unwrap(), group, "{json}");
            assert_eq!(LinkGroup::from_key(&group.key()), Some(group));
        }
    }

    #[test]
    fn a_layout_from_before_comes_forward() {
        // The link modes: Follow followed the list, which is on Group 1 now.
        let read = |json: &str| serde_json::from_str::<LinkGroup>(json).unwrap();
        assert_eq!(read("\"follow\""), LinkGroup::Group(1));
        assert_eq!(read("\"focus\""), LinkGroup::Unlinked);
        assert_eq!(read("\"pinned\""), LinkGroup::Unlinked);
        // The nine groups, read straight in, and the single link before them.
        assert_eq!(read("3"), LinkGroup::Group(3));
        assert_eq!(read("9"), LinkGroup::Group(9));
        assert_eq!(read("3.0"), LinkGroup::Group(3));
        assert_eq!(read("true"), LinkGroup::Group(1));
        assert_eq!(read("false"), LinkGroup::Unlinked);
    }

    #[test]
    fn a_value_this_version_does_not_know_costs_a_link_and_nothing_else() {
        for json in ["\"sideways\"", "42", "-1", "1.5", "null", "0"] {
            assert_eq!(serde_json::from_str::<LinkGroup>(json).unwrap(), LinkGroup::Unlinked, "{json}");
        }
    }

    #[test]
    fn a_command_spells_a_group_by_number_and_the_way_out_by_name() {
        assert_eq!(LinkGroup::from_key("unlinked"), Some(LinkGroup::Unlinked));
        assert_eq!(LinkGroup::from_key("None"), Some(LinkGroup::Unlinked));
        assert_eq!(LinkGroup::from_key("0"), Some(LinkGroup::Unlinked));
        assert_eq!(LinkGroup::from_key("10"), Some(LinkGroup::Group(10)));
        assert_eq!(LinkGroup::from_key("Group 4"), Some(LinkGroup::Group(4)));
        for refused in ["11", "-1", "follow", "", "one"] {
            assert_eq!(LinkGroup::from_key(refused), None, "{refused}");
        }
    }

    #[test]
    fn the_picker_offers_the_way_out_first_and_then_every_group() {
        assert_eq!(ALL[0], LinkGroup::default());
        assert_eq!(ALL.len(), 1 + usize::from(GROUP_COUNT));
        for (n, group) in ALL[1..].iter().enumerate() {
            assert_eq!(group.number(), n as u8 + 1);
        }
        assert_eq!(LinkGroup::Unlinked.label(), "Unlinked");
        assert_eq!(LinkGroup::Group(10).label(), "Group 10");
    }

    #[test]
    fn stepping_walks_every_group_and_comes_round() {
        let mut group = LinkGroup::Unlinked;
        for expected in ALL[1..].iter().chain([&LinkGroup::Unlinked]) {
            group = group.cycled(false);
            assert_eq!(group, *expected);
        }
        assert_eq!(LinkGroup::Unlinked.cycled(true), LinkGroup::Group(10));
        assert_eq!(LinkGroup::Group(1).cycled(true), LinkGroup::Unlinked);
    }

    #[test]
    fn the_hues_chosen_to_stay_apart_come_first_and_every_colour_is_used_once() {
        for (n, name) in SWATCH_SEQUENCE.iter().enumerate() {
            assert_eq!(GROUP_SWATCHES[n], *name);
        }
        assert_eq!(&GROUP_SWATCHES[SWATCH_SEQUENCE.len()..SWATCH_NAMES.len()], ["Green", "Rose"]);
        let mut seen = GROUP_SWATCHES.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), GROUP_SWATCHES.len(), "a colour is handed out twice");
    }

    #[test]
    fn unlinked_has_no_colour_to_draw() {
        assert_eq!(LinkGroup::Unlinked.colour(&builtin_themes()[0]), None);
        assert!(!LinkGroup::Unlinked.is_linked());
    }

    /// Two groups the eye reads as one colour are two groups nobody can
    /// tell apart, which is the whole affordance gone. 0.06 is where
    /// `delta_e` puts two lines that read as one.
    #[test]
    fn no_two_groups_ever_look_alike() {
        let mut tight = Vec::new();
        for theme in builtin_themes() {
            let colours: Vec<(LinkGroup, String)> =
                ALL.iter().filter_map(|g| g.colour(&theme).map(|hex| (*g, hex))).collect();
            assert_eq!(colours.len(), usize::from(GROUP_COUNT));
            for (i, (a, a_hex)) in colours.iter().enumerate() {
                for (b, b_hex) in &colours[i + 1..] {
                    if delta_e(a_hex, b_hex) <= 0.06 {
                        tight.push(format!("{}: {a} {a_hex} / {b} {b_hex}", theme.name));
                    }
                }
            }
        }
        assert!(tight.is_empty(), "these groups read as one colour: {tight:?}");
    }

    /// Every dot has to stand out from the chart it sits on, or a chart in
    /// a group looks like a chart in none.
    #[test]
    fn every_group_shows_on_the_chart_in_every_theme() {
        for theme in builtin_themes() {
            for group in &ALL[1..] {
                let hex = group.colour(&theme).unwrap();
                assert!(
                    delta_e(&hex, &theme.ui.background) > 0.1,
                    "{group} {hex} is lost on {}'s {}",
                    theme.name,
                    theme.ui.background
                );
            }
        }
    }

    #[test]
    fn a_theme_missing_a_swatch_still_shows_which_group_a_chart_is_in() {
        let mut theme = builtin_themes()[0].clone();
        theme.swatches.retain(|s| s.name != "Violet");
        assert_eq!(LinkGroup::Group(3).colour(&theme), Some(muted(&theme.ui.accent, &theme, strength(&theme))));
    }


    #[test]
    fn watchlist_is_written_as_itself_and_read_back() {
        let json = serde_json::to_string(&ChartLink::Watchlist).unwrap();
        assert_eq!(json, "\"watchlist\"");
        for link in CHART_LINKS {
            let json = serde_json::to_string(&link).unwrap();
            assert_eq!(serde_json::from_str::<ChartLink>(&json).unwrap(), link, "{json}");
            assert_eq!(ChartLink::from_key(&link.key()), Some(link));
        }
        // A rail reads the word as none: it cannot follow itself.
        assert_eq!(serde_json::from_str::<LinkGroup>("\"watchlist\"").unwrap(), LinkGroup::Unlinked);
        assert_eq!(serde_json::from_str::<ChartLink>("\"follow\"").unwrap(), ChartLink::Group(LinkGroup::Group(1)));
        assert_eq!(serde_json::from_str::<ChartLink>("null").unwrap(), ChartLink::default());
    }

    #[test]
    fn watchlist_means_the_rails_group_whatever_it_is_now() {
        assert_eq!(ChartLink::Watchlist.resolved(LinkGroup::Group(4)), LinkGroup::Group(4));
        assert_eq!(ChartLink::Watchlist.resolved(LinkGroup::Unlinked), LinkGroup::Unlinked);
        assert_eq!(ChartLink::Group(LinkGroup::Group(2)).resolved(LinkGroup::Group(4)), LinkGroup::Group(2));
        assert_eq!(ChartLink::Watchlist.described(LinkGroup::Group(4)), "Watchlist (Group 4)");
        assert_eq!(ChartLink::Watchlist.label(), "Watchlist");
    }

    #[test]
    fn a_chart_steps_from_unlinked_to_watchlist_and_on_through_the_groups() {
        assert_eq!(CHART_LINKS[0], ChartLink::default());
        assert_eq!(CHART_LINKS[1], ChartLink::Watchlist);
        assert_eq!(CHART_LINKS[2], ChartLink::Group(LinkGroup::Group(1)));
        assert_eq!(CHART_LINKS[11], ChartLink::Group(LinkGroup::Group(10)));
        assert_eq!(ChartLink::default().cycled(false), ChartLink::Watchlist);
        assert_eq!(ChartLink::Watchlist.cycled(true), ChartLink::default());
        assert_eq!(ChartLink::default().cycled(true), ChartLink::Group(LinkGroup::Group(10)));
    }
}
