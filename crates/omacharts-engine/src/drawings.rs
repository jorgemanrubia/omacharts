//! The colours a drawing can wear, built from the theme the chart is wearing.
//!
//! A drawing preset is a role the theme fills, not a hex. The app already
//! works this way for everything else that sits on a chart — candles come
//! from [`theme_bars`], indicator colours from the theme's named swatches —
//! and a drawing saved as *Amber* should be amber on Nord and amber on Paper,
//! the way an Amber indicator is. The alternative, nine fixed hexes, was
//! measured and lost: the best fixed seven over the twenty-six shipped themes
//! land within 0.08 ΔE of a candle colour thirteen times and manage 3.1:1
//! contrast at worst, where these manage 3.7:1 and never touch a candle.
//!
//! Nine roles, the same for a line and a box so preset four is amber whether
//! it is drawn as either. **Up** and **Down** are the theme's own candle
//! colours, to the byte. **Blue, Amber, Violet, Teal, Orange, Cyan** are the
//! theme's swatches in the order indicators already get them, each placed at
//! a drawing's contrast and clear of everything placed before it. **Ink** is
//! the chart's text colour with the tint taken out: a neutral that claims
//! nothing.
//!
//! The rules and every number are in `doc/themes/drawings.html`, drawn over
//! candles on every theme, by `examples/drawing_sheet.rs`.

use serde::{Deserialize, Serialize};

use crate::theme::{ContrastBand, Oklch, Theme, contrast_ratio, delta_e, held_to, mix, theme_bars};

/// One of the nine, in the order the picker shows them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Up,
    Down,
    Blue,
    Amber,
    Violet,
    Teal,
    Orange,
    Cyan,
    Ink,
}

impl Preset {
    pub const ALL: [Preset; 9] = [
        Preset::Up,
        Preset::Down,
        Preset::Blue,
        Preset::Amber,
        Preset::Violet,
        Preset::Teal,
        Preset::Orange,
        Preset::Cyan,
        Preset::Ink,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Up => "Up",
            Preset::Down => "Down",
            Preset::Blue => "Blue",
            Preset::Amber => "Amber",
            Preset::Violet => "Violet",
            Preset::Teal => "Teal",
            Preset::Orange => "Orange",
            Preset::Cyan => "Cyan",
            Preset::Ink => "Ink",
        }
    }

    /// The swatch this preset starts from, for the six that start from one.
    pub fn swatch(self) -> Option<&'static str> {
        match self {
            Preset::Blue => Some("Blue"),
            Preset::Amber => Some("Amber"),
            Preset::Violet => Some("Violet"),
            Preset::Teal => Some("Teal"),
            Preset::Orange => Some("Orange"),
            Preset::Cyan => Some("Cyan"),
            Preset::Up | Preset::Down | Preset::Ink => None,
        }
    }

    /// Up and Down are the candles' colours and are never moved.
    pub fn is_direction(self) -> bool {
        matches!(self, Preset::Up | Preset::Down)
    }
}

/// How much of the colour a rectangle's or an ellipse's fill gets, over
/// whatever is under it, unless somebody chose another.
///
/// It was [`FIRST_FILL_ALPHA`], the alpha the VWAP bands shade with, and a
/// region laid over a session read as a heavy, muddy block that washed the
/// bars out: on a dark theme a sixth of a saturated colour is most of what
/// separates a candle from the ground. At this strength the bars and the
/// lines under a box keep nearly all of their contrast on every theme, and
/// the region is still a region: its faintest tint, over every theme and
/// colour, still makes the 1.08:1 against the ground that the chart's own
/// grid makes, and the border is a clearer step up from its own fill than
/// it was. Any lower and the faintest pair, Carbon's Down, is fainter than
/// the grid. Nothing a drawing paints is opaque.
pub const FILL_ALPHA: f64 = 0.13;

/// The fill as it first shipped. Kept to recognise a stored configuration
/// nobody changed, so it can be read as today's, and for a line's style,
/// which carries a fill it never paints.
pub const FIRST_FILL_ALPHA: f64 = 0.16;

/// How much of the colour a rectangle's border gets.
///
/// The border is the edge of the shape, not a line drawn around it. At this
/// strength it has, as drawn, the weight of an axis line — the quietest line
/// the chart draws that is still a line — and is just a visible step up from
/// its own fill on every theme. One notch lower the faintest edges fall out
/// of the axis band and the step from fill to edge stops being seen. What it
/// costs is the border as an identifier: the nine presets are told apart by
/// hue, never by their edges.
pub const BORDER_ALPHA: f64 = 0.35;

/// The border's width, in pixels. A hairline, like the chart's own.
pub const BORDER_WIDTH: f64 = 1.0;

/// A drawing is something the user put there and means to see, so it is held
/// above the indicator palette's 3.2:1. The ceiling is no ceiling: a line is
/// not a field of candles, and White's ink is black.
pub const DRAWING_CONTRAST: ContrastBand = ContrastBand::new(4.0, 21.0);

/// The indicator palette's own floor, which a swatch falls back to when the
/// drawing floor would cost more than [`REACH`]: faithful beats loud.
pub const PALETTE_CONTRAST: f64 = 3.2;

/// What a drawing's text is held to, against whatever it is actually sitting
/// on.
///
/// Higher than [`DRAWING_CONTRAST`], and for a reason: a line is a stroke
/// several pixels wide that the eye finds at 4:1, while text is a mesh of
/// hairlines at the size the chart's own labels use and falls apart there.
/// 4.5:1 is the floor that small text is readable at, and the only number in
/// this file taken from outside it. A drawing's colour is not: the same amber
/// that is a good amber line is an unreadable amber word.
///
/// There is no ceiling for the same reason the drawing band has none, and the
/// floor is a floor rather than a target: a colour already clear of it is
/// left exactly where the palette put it, so Amber text on an amber box is
/// the box's amber wherever that is readable, and only moves when it is not.
pub const TEXT_CONTRAST: ContrastBand = ContrastBand::new(4.5, 21.0);

/// Text is held higher than a stroke is. Checked here rather than in a test,
/// because it is a relation between two constants and the compiler can hold
/// it: lowering the text floor under the drawing floor stops the build.
const _: () = assert!(TEXT_CONTRAST.floor > DRAWING_CONTRAST.floor);

/// The default size of a drawing's text, in pixels.
///
/// The chart sets its axis labels at 11 and its symbol at 13, and a drawing's
/// words started there — which was reasoning from the furniture and wrong.
/// A label is not furniture: it is the one thing on the chart somebody put
/// there on purpose, usually to be seen from across a desk, and at the size
/// of an axis label it reads as another tick. Clearly above everything the
/// chart writes for itself, and still a note on a level rather than a
/// headline.
pub const TEXT_SIZE: f64 = 18.0;

/// How small and how large the font may be set, by the dialog, the keyboard
/// or the terminal. Below the floor the hairlines close up at any weight;
/// above the ceiling a drawing is a banner.
pub const MIN_TEXT_SIZE: f64 = 6.0;
pub const MAX_TEXT_SIZE: f64 = 96.0;

/// How thin and how thick a stroke may be set: a line's thickness, and a
/// box's or an ellipse's edge.
///
/// Below the floor a line is not a line on any display; above the ceiling it
/// is a band. Named here rather than written out at each of the three places
/// that enforce it — the dialog's spin, the terminal's check, and the key
/// that steps it — because three copies of a range is two chances to
/// disagree.
pub const MIN_WIDTH: f64 = 0.5;
pub const MAX_WIDTH: f64 = 12.0;

/// A step of the width keys, and of the dialog's spin: half a pixel, which
/// is the smallest change that shows on a hairline.
pub const WIDTH_STEP: f64 = 0.5;

/// The four widths a menu offers, for the hand that wants a thickness
/// rather than a number.
///
/// The first two are the ones the app already ships: a box's edge is drawn
/// at 1 and a line at 1.5, so picking from this row can always get back to
/// how a drawing started. The other two step up by about half again each
/// time, which is the smallest ratio at which two strokes beside each other
/// are plainly different. Four, because the row sits in a menu beside the
/// arrowheads and has to fit the same width — and because the number box in
/// the properties is there for anybody who wants 3.5.
pub const WIDTHS: [f64; 4] = [BORDER_WIDTH, DEFAULT_WIDTH, 2.5, 4.0];

/// A step of Ctrl+= and Ctrl+-, in pixels. One pixel is a change nobody can
/// see and ten overshoots everything; a chart's own type ladder runs 10, 11,
/// 13, so the step is the ladder's.
pub const TEXT_SIZE_STEP: f64 = 1.0;

/// Text's colour on this theme, over the ground it will actually be drawn on.
///
/// The ground matters, which is why this takes one. The same Amber word is
/// readable on the chart's background and marginal on an amber box's fill,
/// and the caller is the only one who knows which of those it is about: the
/// chart composites the fill before it sets any text. Pass what the eye will
/// see behind the glyphs — [`fill_over`] of a filled figure, the chart's
/// background otherwise.
pub fn text_colour(paint: &Paint, theme: &Theme, ground: &str) -> String {
    held_to(&paint.hex(theme), ground, TEXT_CONTRAST, None)
}

/// The ground a drawing's text is read against, given the drawing's own look.
///
/// Inside a filled box or ellipse it is the fill as composited; everywhere
/// else — a line, an unfilled figure, a word on its own — it is the chart's
/// background. The candles under it are not counted: they move, and a colour
/// that followed them would never hold still.
pub fn text_ground(kind: Kind, style: &Style, theme: &Theme) -> String {
    let bg = &theme.ui.background;
    match kind.is_bounded() && style.alpha > 0.0 {
        true => mix(&style.fill.hex(theme), bg, 1.0 - style.alpha),
        false => bg.clone(),
    }
}

/// How far in lightness a preset may travel from the swatch it came from
/// before the swatch's own lightness is the better answer. The palette
/// generator's own reach.
const REACH: f64 = 0.12;

/// Below this a colour has no hue anyone could name, which is what Ink wants.
const INK_CHROMA: f64 = 0.03;

/// How different two presets have to look, and how far one must sit from a
/// candle colour: the distance at which two lines that cross are told apart.
pub const MIN_SEPARATION: f64 = 0.08;

/// How far a preset must sit from the grid, the axis and the crosshair.
pub const MIN_FROM_FURNITURE: f64 = 0.06;

/// The crosshair is drawn dashed at this alpha, and that is what a drawing
/// has to be told apart from, not the hex it is drawn with.
pub const CROSSHAIR_ALPHA: f64 = 0.55;

/// A step of the lightness walk.
const STEP: f64 = 0.005;

/// The nine presets for a theme, in [`Preset::ALL`] order.
///
/// Resolved together because each is placed clear of the ones before it, so
/// asking for one means placing all nine; it is nine short walks and nothing
/// a caller should cache.
pub fn palette(theme: &Theme) -> Vec<(Preset, String)> {
    let bars = theme_bars(theme);
    let ui = &theme.ui;
    let mut placed: Vec<(Preset, String)> = Vec::with_capacity(Preset::ALL.len());
    for preset in Preset::ALL {
        let hex = match preset {
            Preset::Up => bars.up.clone(),
            Preset::Down => bars.down.clone(),
            Preset::Ink => {
                // De-tint first. `held_to` with a chroma cap does that and
                // keeps the lightness when the contrast is already fine,
                // which for a text colour it always is.
                let ink = held_to(&ui.text, &ui.background, DRAWING_CONTRAST, Some(INK_CHROMA));
                place(&ink, theme, &placed)
            }
            swatch => {
                let name = swatch
                    .swatch()
                    .expect("the six colour presets start from a swatch");
                let start = theme
                    .swatch(name)
                    .map(|s| s.hex.clone())
                    .unwrap_or(ui.accent.clone());
                place(&start, theme, &placed)
            }
        };
        placed.push((preset, hex));
    }
    placed
}

/// One preset's colour on a theme.
pub fn colour(theme: &Theme, preset: Preset) -> String {
    palette(theme)
        .into_iter()
        .find(|(p, _)| *p == preset)
        .map(|(_, hex)| hex)
        .expect("every preset is placed")
}

/// A rectangle's fill and border, as the chart composites them over its
/// background: for previews and tests. The chart itself paints the colour at
/// the alpha, over whatever is there.
pub fn fill_over(hex: &str, ground: &str) -> String {
    mix(hex, ground, 1.0 - FILL_ALPHA)
}

pub fn border_over(hex: &str, ground: &str) -> String {
    mix(hex, ground, 1.0 - BORDER_ALPHA)
}

/// Clear of everything placed before it, and of the furniture as drawn.
fn clear(hex: &str, theme: &Theme, placed: &[(Preset, String)]) -> bool {
    let ui = &theme.ui;
    let crosshair = mix(&ui.crosshair, &ui.background, 1.0 - CROSSHAIR_ALPHA);
    placed
        .iter()
        .all(|(_, other)| delta_e(hex, other) >= MIN_SEPARATION)
        && [&ui.grid, &ui.axis, &crosshair]
            .iter()
            .all(|f| delta_e(hex, f) >= MIN_FROM_FURNITURE)
}

/// Where a swatch lands as a drawing colour.
///
/// The smallest move in lightness, from the swatch itself, that clears the
/// drawing floor and everything already placed; the swatch's own lightness is
/// a legitimate answer and the first one tried, so most presets are the
/// swatch to the byte. When nothing within reach qualifies, the palette's own
/// floor is tried within the same reach, because a slightly quieter orange
/// is a better orange than a peach: Gruvbox's Orange stays at 3.7:1 since
/// every orange at 4:1 that is not Gruvbox's red candle is one. Only when
/// neither works does the walk go wherever it must; no shipped theme gets
/// there.
fn place(origin: &str, theme: &Theme, placed: &[(Preset, String)]) -> String {
    let bg = &theme.ui.background;
    let ok = |c: &str, floor: f64| contrast_ratio(c, bg) >= floor && clear(c, theme, placed);
    walk(origin, REACH, |c| ok(c, DRAWING_CONTRAST.floor))
        .or_else(|| walk(origin, REACH, |c| ok(c, PALETTE_CONTRAST)))
        .or_else(|| walk(origin, 1.0, |c| ok(c, DRAWING_CONTRAST.floor)))
        .unwrap_or_else(|| origin.to_string())
}

/// Nearest first, both directions at each distance, up to `reach` in
/// lightness. Hue and chroma never move.
fn walk(origin: &str, reach: f64, ok: impl Fn(&str) -> bool) -> Option<String> {
    if ok(origin) {
        return Some(origin.to_string());
    }
    let base = Oklch::of(origin)?;
    let mut step = STEP;
    while step <= reach {
        for away in [1.0, -1.0] {
            let l = base.l + away * step;
            if (0.2..=0.97).contains(&l) {
                let candidate = base.with_lightness(l).hex();
                if ok(&candidate) {
                    return Some(candidate);
                }
            }
        }
        step += STEP;
    }
    None
}

// ---------------------------------------------------------------------------
// What a drawing is
// ---------------------------------------------------------------------------

/// A point on the chart a drawing is pinned to: a moment and a price.
///
/// Time and price rather than a bar index and a pixel, because a drawing
/// has to survive everything the chart does around it. Scroll, and it stays
/// on the bars it was drawn on; zoom, and it stretches with them; switch
/// the resolution, and a line through two daily closes still passes through
/// the same two moments on the hourly chart. The moment is the bar's own
/// timestamp, so a drawing dropped on a candle lands exactly on it.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Anchor {
    pub ts: i64,
    pub price: f64,
}

impl Anchor {
    pub fn new(ts: i64, price: f64) -> Anchor {
        Anchor { ts, price }
    }
}

/// The kinds of drawing. All of them are two anchors; what differs is what
/// is drawn between them — and, for text, that the second anchor is the
/// first, because a word sits at a point rather than spanning two.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A straight line from one anchor to the other.
    Line,
    /// A line held level: a price, drawn across the span its two anchors
    /// mark out. Both ends are at the same price and no gesture can put them
    /// anywhere else, which is the whole of what it is for — a level read
    /// off a chart is a number, and a support line that came out a tenth of
    /// a percent out of true is a lie you cannot see.
    Horizontal,
    /// A run of joined segments, with as many corners as the hand puts in.
    /// The only kind that is not two anchors: its points are its own, and
    /// `from` and `to` are kept as the first and the last so that
    /// everything which only wants the span of a drawing goes on working.
    Zigzag,
    /// The same line, pointing: an arrowhead where it ends. Its own kind
    /// rather than a line that happens to be configured with one, so that
    /// the tool is a tool and its nine configurations are about arrows —
    /// reaching for an arrow and then setting a line's arrow property is
    /// two steps to say one thing.
    Arrow,
    /// A box with the two anchors at opposite corners.
    Rect,
    /// An ellipse inscribed in the box the two anchors make. Dragged to
    /// whatever shape the hand wants, round only when the hand makes it
    /// round: the same freedom a box has, which is what the drawing tools
    /// in a slide editor give and what anybody reaching for "a circle on
    /// this chart" actually wants.
    Ellipse,
    /// Words on the chart, at the first anchor. The only kind whose size
    /// comes from what it says rather than from where its anchors are.
    Text,
    /// A volume profile of the bars between its two anchors: a composite of
    /// whatever span the hand dragged across. Only the times of its anchors
    /// mean anything; how tall it is comes from the bars it covers. It is
    /// not moved whole, since a profile somewhere else is a different
    /// profile: its two edges change the span instead.
    Profile,
    /// A VWAP anchored at a bar: the volume-weighted average price from that
    /// bar to the last one on the chart, growing as bars arrive. One anchor,
    /// like a word, and only its moment means anything; the line's height
    /// comes from the bars. Moved by its anchor alone, since moved whole it
    /// would be a VWAP from another bar.
    Vwap,
    /// A Fibonacci retracement: a level at each of the ratios between its
    /// two anchors' prices, drawn across the span they mark out. Dragged
    /// from where a swing starts to where it ends, so 0 is the end and 1
    /// the start, and a level reads as how far the move has been given
    /// back. Moved whole, since unlike the two above it is drawn through
    /// its anchors' prices.
    Fib,
    /// A trade laid out before it is taken: an entry, a stop on one side of
    /// it and a target on the other, across a span of bars. The first
    /// anchor is where it starts and the entry's price; the second where it
    /// ends and the stop's. The target is not kept: it is as far past the
    /// entry as the stop is short of it, times the reward over the risk its
    /// look carries, so a stop moved takes the target with it and the trade
    /// keeps its shape. Long with the stop under the entry, short with it
    /// over. See [`RiskRewardLook`].
    #[serde(rename = "rr")]
    RiskReward,
}

impl Kind {
    /// Every kind, in the order the tools are offered: the plain line
    /// first, then the two that are a line with one thing added, then the
    /// shapes, then the words, then the two that are read off the bars: the
    /// profile, and the anchored VWAP under it; then the retracement, under
    /// the VWAP; and last, apart from the rest, the one that lays out a
    /// trade rather than marking the chart.
    pub const ALL: [Kind; 11] = [
        Kind::Line,
        Kind::Horizontal,
        Kind::Arrow,
        Kind::Zigzag,
        Kind::Rect,
        Kind::Ellipse,
        Kind::Text,
        Kind::Profile,
        Kind::Vwap,
        Kind::Fib,
        Kind::RiskReward,
    ];

    /// The kinds that are a shape, which is every kind that can carry text
    /// of its own.
    pub const FIGURES: [Kind; 6] =
        [Kind::Line, Kind::Horizontal, Kind::Arrow, Kind::Zigzag, Kind::Rect, Kind::Ellipse];

    /// Whether this kind is a stroke rather than a shape with an inside.
    pub fn is_line(self) -> bool {
        matches!(self, Kind::Line | Kind::Horizontal | Kind::Arrow | Kind::Zigzag)
    }

    /// Whether it is laid down a point at a time rather than in one gesture.
    pub fn is_path(self) -> bool {
        self == Kind::Zigzag
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Line => "Line",
            Kind::Horizontal => "Horizontal line",
            Kind::Arrow => "Arrow",
            Kind::Zigzag => "Zig-zag",
            Kind::Rect => "Rectangle",
            Kind::Ellipse => "Circle",
            Kind::Text => "Text",
            Kind::Profile => "Volume profile",
            Kind::Vwap => "Anchored VWAP",
            Kind::Fib => "Fib retracement",
            Kind::RiskReward => "Risk/reward",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Line => "line",
            Kind::Horizontal => "hline",
            Kind::Arrow => "arrow",
            Kind::Zigzag => "zigzag",
            Kind::Rect => "rect",
            Kind::Ellipse => "ellipse",
            Kind::Text => "text",
            Kind::Profile => "profile",
            Kind::Vwap => "avwap",
            Kind::Fib => "fib",
            Kind::RiskReward => "rr",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        Kind::ALL
            .into_iter()
            .find(|k| k.key().eq_ignore_ascii_case(key))
            // "circle" is what the tool is called, so it is what somebody
            // types; the shape it draws is an ellipse. "horizontal" is what
            // the tool is called, and "hline" what it is quickest to type.
            .or_else(|| key.eq_ignore_ascii_case("circle").then_some(Kind::Ellipse))
            .or_else(|| {
                ["horizontal", "horizontal-line", "level"]
                    .iter()
                    .any(|name| key.eq_ignore_ascii_case(name))
                    .then_some(Kind::Horizontal)
            })
            .or_else(|| {
                ["vp"]
                    .iter()
                    .any(|name| key.eq_ignore_ascii_case(name))
                    .then_some(Kind::Profile)
            })
            .or_else(|| {
                ["vwap", "anchored-vwap"]
                    .iter()
                    .any(|name| key.eq_ignore_ascii_case(name))
                    .then_some(Kind::Vwap)
            })
            .or_else(|| {
                ["fibonacci", "retracement", "fib-retracement"]
                    .iter()
                    .any(|name| key.eq_ignore_ascii_case(name))
                    .then_some(Kind::Fib)
            })
            .or_else(|| {
                ["risk-reward", "riskreward", "risk/reward", "position"]
                    .iter()
                    .any(|name| key.eq_ignore_ascii_case(name))
                    .then_some(Kind::RiskReward)
            })
    }

    /// Whether this kind has an inside: a fill, and room for text in it.
    pub fn is_bounded(self) -> bool {
        matches!(self, Kind::Rect | Kind::Ellipse)
    }

    /// Whether it is painted under the bars rather than over them. A profile
    /// is shading, as the study's profiles and a band's fill are, and a
    /// shade over the candles hides what it describes; everything else is
    /// a mark on the chart, and goes on top.
    pub fn under_bars(self) -> bool {
        self == Kind::Profile
    }

    /// Whether it can carry words: the text itself, and every figure. A
    /// profile cannot, since it is read for its rows and has no inside free
    /// of them. Nor a retracement or a risk/reward, which write their own.
    pub fn takes_text(self) -> bool {
        !self.reads_bars() && !matches!(self, Kind::Fib | Kind::RiskReward)
    }

    /// Whether it lays out a trade: an entry, a stop and a target.
    pub fn is_position(self) -> bool {
        self == Kind::RiskReward
    }

    /// Whether what it draws is worked out from the bars it covers rather
    /// than drawn through its anchors' prices: the profile and the anchored
    /// VWAP. Neither is moved whole, since moved it would describe other
    /// bars; its anchors are what change what it covers.
    pub fn reads_bars(self) -> bool {
        matches!(self, Kind::Profile | Kind::Vwap)
    }

    /// Whether it is pinned at one point rather than spanning two: words,
    /// and the anchored VWAP, whose second anchor is its first.
    pub fn one_anchor(self) -> bool {
        matches!(self, Kind::Text | Kind::Vwap)
    }

    /// Whether the drawing is the text itself, rather than a shape that may
    /// carry some.
    pub fn is_text(self) -> bool {
        self == Kind::Text
    }
}

/// What a drawing is painted with: one of the nine roles the theme fills, or
/// a colour of the user's own that the theme never touches.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Paint {
    Preset { preset: Preset },
    Fixed { hex: String },
}

impl Paint {
    pub fn preset(preset: Preset) -> Paint {
        Paint::Preset { preset }
    }

    pub fn fixed(hex: &str) -> Paint {
        Paint::Fixed { hex: hex.to_string() }
    }

    /// The colour on this theme.
    pub fn hex(&self, theme: &Theme) -> String {
        match self {
            Paint::Preset { preset } => colour(theme, *preset),
            Paint::Fixed { hex } => hex.clone(),
        }
    }

    /// How it is written on a command line and said back: a preset's name
    /// in lower case, or the hex.
    pub fn spell(&self) -> String {
        match self {
            Paint::Preset { preset } => preset.name().to_lowercase(),
            Paint::Fixed { hex } => hex.clone(),
        }
    }

    /// The reverse: a preset's name, or `#rrggbb`.
    pub fn parse(text: &str) -> Option<Paint> {
        if let Some(hex) = text.strip_prefix('#') {
            let valid = hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit());
            return valid.then(|| Paint::fixed(&format!("#{}", hex.to_lowercase())));
        }
        Preset::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(text))
            .map(Paint::preset)
    }
}

/// Where a drawing's text sits against the drawing.
///
/// A nine-cell grid, which is both what the dialog shows as a picture and
/// everything the five named places can mean: *centre* is centred on both
/// axes, *top* is centred across and against the top, and the corners are
/// the pairs. Inside the figure in every case, inset by a hair, the way text
/// in a shape works in a slide editor — a label that floated outside the box
/// it belongs to would have to be dragged back to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Place {
    /// Reading order, which is the order the grid is drawn in.
    pub const ALL: [Place; 9] = [
        Place::TopLeft,
        Place::Top,
        Place::TopRight,
        Place::Left,
        Place::Center,
        Place::Right,
        Place::BottomLeft,
        Place::Bottom,
        Place::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Place::TopLeft => "Top left",
            Place::Top => "Top",
            Place::TopRight => "Top right",
            Place::Left => "Left",
            Place::Center => "Centre",
            Place::Right => "Right",
            Place::BottomLeft => "Bottom left",
            Place::Bottom => "Bottom",
            Place::BottomRight => "Bottom right",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Place::TopLeft => "top-left",
            Place::Top => "top",
            Place::TopRight => "top-right",
            Place::Left => "left",
            Place::Center => "center",
            Place::Right => "right",
            Place::BottomLeft => "bottom-left",
            Place::Bottom => "bottom",
            Place::BottomRight => "bottom-right",
        }
    }

    pub fn from_key(key: &str) -> Option<Place> {
        let key = key.replace('_', "-");
        Place::ALL
            .into_iter()
            .find(|p| p.key().eq_ignore_ascii_case(&key))
            .or_else(|| key.eq_ignore_ascii_case("centre").then_some(Place::Center))
    }

    /// How far along each axis, 0 to 1: left to right, and top to bottom.
    pub fn fractions(self) -> (f64, f64) {
        let across = match self {
            Place::TopLeft | Place::Left | Place::BottomLeft => 0.0,
            Place::Top | Place::Center | Place::Bottom => 0.5,
            Place::TopRight | Place::Right | Place::BottomRight => 1.0,
        };
        let down = match self {
            Place::TopLeft | Place::Top | Place::TopRight => 0.0,
            Place::Left | Place::Center | Place::Right => 0.5,
            Place::BottomLeft | Place::Bottom | Place::BottomRight => 1.0,
        };
        (across, down)
    }

    /// How the lines of a multi-line label line up with each other, which
    /// follows where the block sits: a block against the left edge reads
    /// ragged-right, one against the right edge ragged-left, a centred one
    /// centred.
    pub fn alignment(self) -> Align {
        let across = self.fractions().0;
        if across == 0.0 {
            Align::Start
        } else if across == 1.0 {
            Align::End
        } else {
            Align::Center
        }
    }
}

/// Which edge the lines of a label are flush with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
}

/// A run of characters that share a weight and a slope.
///
/// Rich text, kept as the spans it is rather than as markup: a string with
/// tags in it would have to be escaped, parsed and validated at every
/// boundary — the store, the terminal, the editor — and one malformed tag
/// would take a drawing with it. Spans cannot be malformed. Bold and italic
/// are all there is for now, which is what a note on a chart needs; a third
/// attribute is a field here and a key in the editor and nothing else.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

fn is_true(flag: &bool) -> bool {
    *flag
}

impl Span {
    pub fn plain(text: &str) -> Span {
        Span { text: text.to_string(), bold: false, italic: false }
    }

    /// Whether two spans differ in anything but their characters, and so
    /// cannot be run together.
    pub fn same_style(&self, other: &Span) -> bool {
        self.bold == other.bold && self.italic == other.italic
    }
}

/// What a drawing says, and where.
///
/// Every kind can have one: the text kind *is* its text, and a line, a box
/// or an ellipse carries one as a label. Empty is the normal state for a
/// figure and means it has nothing to say, which is not the same as having
/// an empty line of text — a figure with no text draws none, and takes no
/// room for it.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Text {
    /// The content, as the runs it is made of. Newlines live in the runs.
    #[serde(default)]
    pub spans: Vec<Span>,
    /// Where it sits against the drawing.
    #[serde(default)]
    pub at: Place,
}

impl Text {
    pub fn plain(text: &str) -> Text {
        Text { spans: vec![Span::plain(text)], at: Place::default() }.tidied()
    }

    /// Whether there is anything to draw.
    pub fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.text.is_empty())
    }

    /// The characters, with the styling dropped: what the terminal prints
    /// and what a plain editor shows.
    pub fn plain_text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }

    /// The same text with empty runs dropped and neighbours that share a
    /// style run together, so the spans never grow from editing alone.
    pub fn tidied(mut self) -> Text {
        self.spans.retain(|s| !s.text.is_empty());
        let mut runs: Vec<Span> = Vec::with_capacity(self.spans.len());
        for span in self.spans {
            match runs.last_mut() {
                Some(last) if last.same_style(&span) => last.text.push_str(&span.text),
                _ => runs.push(span),
            }
        }
        self.spans = runs;
        self
    }

    /// How many lines it is, which is what a figure needs to leave room for.
    pub fn lines(&self) -> usize {
        self.plain_text().lines().count().max(1)
    }

    /// Words with `**bold**` and `*italic*` in them, read into runs.
    ///
    /// Emphasis has to arrive as characters from a terminal, which has no
    /// Ctrl+B, and these are the characters everybody already types for it.
    /// `***both***` is both. An asterisk that is only an asterisk is written
    /// `\\*`, and so is a backslash before one.
    ///
    /// A delimiter with nothing closing it is characters where it stands
    /// rather than an error: a label reading `up 3*` is a label somebody
    /// meant, and refusing it would be refusing the commoner case to serve
    /// the rarer one.
    pub fn from_markup(words: &str) -> Text {
        Text { spans: read_markup(words), at: Place::default() }.tidied()
    }

    /// The same text written back out that way, so what a listing prints can
    /// be handed straight to `--text` and come back the same runs.
    pub fn markup(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            let fence = fence(span.bold, span.italic);
            out.push_str(fence);
            for ch in span.text.chars() {
                if matches!(ch, '*' | '\\') {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push_str(fence);
        }
        out
    }
}

/// The asterisks that stand for a style, and nothing for no style.
fn fence(bold: bool, italic: bool) -> &'static str {
    match (bold, italic) {
        (true, true) => "***",
        (true, false) => "**",
        (false, true) => "*",
        (false, false) => "",
    }
}

/// A piece of marked-up text: characters, or a run of asterisks that may or
/// may not turn out to be a delimiter.
enum Mark {
    Chars(String),
    Run(usize),
}

/// What a run of asterisks turned out to be.
#[derive(Clone, Copy)]
enum Step {
    /// A delimiter this long, turning its styling on or off.
    Turn(usize),
    /// Not a delimiter after all: this many asterisks, as characters.
    Plain(usize),
}

/// Read marked-up words into runs.
///
/// Two passes, because whether a run of asterisks is a delimiter cannot be
/// known where it stands — only once something has or has not closed it.
fn read_markup(words: &str) -> Vec<Span> {
    let marks = scan_marks(words);
    let steps = resolve_runs(&marks);
    let mut spans: Vec<Span> = Vec::new();
    let (mut bold, mut italic) = (false, false);
    let mut run = 0;
    for mark in &marks {
        match mark {
            Mark::Chars(text) => spans.push(Span { text: text.clone(), bold, italic }),
            Mark::Run(_) => {
                for step in &steps[run] {
                    match *step {
                        Step::Turn(2) => bold = !bold,
                        Step::Turn(1) => italic = !italic,
                        // Three or more is both, so `***x***` is bold italic
                        // and a longer run is not a third thing.
                        Step::Turn(_) => {
                            bold = !bold;
                            italic = !italic;
                        }
                        Step::Plain(n) => {
                            spans.push(Span { text: "*".repeat(n), bold, italic })
                        }
                    }
                }
                run += 1;
            }
        }
    }
    spans
}

/// Split the text into characters and runs of asterisks.
fn scan_marks(words: &str) -> Vec<Mark> {
    let mut marks: Vec<Mark> = Vec::new();
    let mut chars = words.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            // A backslash escapes an asterisk or another backslash and is a
            // backslash anywhere else, because a label is likelier to hold a
            // path than an escape nobody wrote.
            '\\' if matches!(chars.peek(), Some('*' | '\\')) => {
                let escaped = chars.next().unwrap_or('\\');
                push_char(&mut marks, escaped);
            }
            '*' => {
                let mut run = 1;
                while chars.peek() == Some(&'*') {
                    chars.next();
                    run += 1;
                }
                marks.push(Mark::Run(run));
            }
            other => push_char(&mut marks, other),
        }
    }
    marks
}

fn push_char(marks: &mut Vec<Mark>, ch: char) {
    match marks.last_mut() {
        Some(Mark::Chars(text)) => text.push(ch),
        _ => marks.push(Mark::Chars(ch.to_string())),
    }
}

/// Which runs of asterisks are delimiters, and what each one does.
///
/// A run closes what is open, innermost first, as far as it reaches, and
/// whatever is left of it opens. That is the rule that makes two emphasised
/// runs able to *touch*: a bold ending where an italic begins writes five
/// asterisks, and five asterisks close the bold and open the italic rather
/// than being five asterisks. Without it [`Text::markup`] would need
/// something between them, and there is nothing to put there.
///
/// Anything still open when the words run out was never a delimiter, so it
/// goes back to being characters in the place it stood.
fn resolve_runs(marks: &[Mark]) -> Vec<Vec<Step>> {
    let mut steps: Vec<Vec<Step>> = Vec::new();
    // What is open: how long its delimiter was, and where the step that
    // opened it is, in case nothing ever closes it.
    let mut open: Vec<(usize, usize, usize)> = Vec::new();
    for mark in marks {
        let Mark::Run(mut left) = *mark else { continue };
        let at = steps.len();
        let mut mine: Vec<Step> = Vec::new();
        while left > 0 {
            match open.last() {
                Some(&(len, _, _)) if len <= left => {
                    open.pop();
                    mine.push(Step::Turn(len));
                    left -= len;
                }
                _ => {
                    open.push((left, at, mine.len()));
                    mine.push(Step::Turn(left));
                    left = 0;
                }
            }
        }
        steps.push(mine);
    }
    for (len, at, slot) in open {
        steps[at][slot] = Step::Plain(len);
    }
    steps
}

/// The shape of an arrowhead: a filled triangle, an open chevron, or a
/// swept barb.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArrowHead {
    #[default]
    Filled,
    Open,
    Barb,
}

impl ArrowHead {
    pub const ALL: [ArrowHead; 3] = [ArrowHead::Filled, ArrowHead::Open, ArrowHead::Barb];

    pub fn label(self) -> &'static str {
        match self {
            ArrowHead::Filled => "Filled",
            ArrowHead::Open => "Open",
            ArrowHead::Barb => "Barb",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ArrowHead::Filled => "filled",
            ArrowHead::Open => "open",
            ArrowHead::Barb => "barb",
        }
    }

    pub fn from_key(key: &str) -> Option<ArrowHead> {
        ArrowHead::ALL.into_iter().find(|h| h.key().eq_ignore_ascii_case(key))
    }
}

/// Which end of a line wears an arrowhead.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arrow {
    #[default]
    None,
    End,
    Start,
    Both,
}

impl Arrow {
    pub const ALL: [Arrow; 4] = [Arrow::None, Arrow::End, Arrow::Start, Arrow::Both];

    pub fn label(self) -> &'static str {
        match self {
            Arrow::None => "None",
            Arrow::End => "At the end",
            Arrow::Start => "At the start",
            Arrow::Both => "Both ends",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Arrow::None => "none",
            Arrow::End => "end",
            Arrow::Start => "start",
            Arrow::Both => "both",
        }
    }

    pub fn from_key(key: &str) -> Option<Arrow> {
        Arrow::ALL.into_iter().find(|a| a.key().eq_ignore_ascii_case(key))
    }

    pub fn at_end(self) -> bool {
        matches!(self, Arrow::End | Arrow::Both)
    }

    pub fn at_start(self) -> bool {
        matches!(self, Arrow::Start | Arrow::Both)
    }
}

/// Everything about how a drawing looks.
///
/// One struct for both kinds, so a configuration and a drawing's own
/// properties are the same thing and a dialog edits one of them with one
/// set of rows. A line reads `colour`, `width` and `arrow`; a rectangle
/// reads `border`, `width` and `colour` for its edge, and `fill` and `alpha`
/// for what is inside it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Style {
    /// A line's colour; a rectangle's edge.
    pub colour: Paint,
    /// How solid `colour` is drawn, nought to one. Unset, as each kind was
    /// drawn before it could be set: a line solid, a box's or an ellipse's
    /// edge at [`BORDER_ALPHA`], a retracement's levels at [`FIB_ALPHA`].
    /// A volume profile's outline has its own, [`ProfileLook::outline_alpha`].
    /// See [`Style::colour_strength`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour_alpha: Option<f64>,
    /// A line's thickness; a rectangle's edge, when it has one.
    pub width: f64,
    #[serde(default)]
    pub arrow: Arrow,
    /// The shape of the arrowhead, where there is one.
    #[serde(default)]
    pub head: ArrowHead,
    /// How a line, or a shape's edge, is drawn: solid, dashed or dotted.
    /// Left out of what is stored while it is solid, so a drawing written
    /// before it could be chosen reads back the same.
    #[serde(default, skip_serializing_if = "LineStyle::is_solid")]
    pub line_style: LineStyle,
    /// Whether a rectangle has an edge at all.
    #[serde(default = "Style::default_border")]
    pub border: bool,
    /// Whether a box or an ellipse is taken hold of by its edge alone, so
    /// what is inside it — the crosshair, a pan, another drawing, a new one
    /// being placed — belongs to the chart under it. For a large region
    /// laid over the bars, which would otherwise swallow every click made
    /// in it. The edge is still there to take when it is not drawn.
    #[serde(default, skip_serializing_if = "is_false")]
    pub edge_only: bool,
    /// What a rectangle is filled with.
    #[serde(default = "Style::default_fill")]
    pub fill: Paint,
    /// How much of the fill shows: 0 is nothing, 1 is solid. The
    /// transparency level, the other way up.
    #[serde(default = "Style::default_alpha")]
    pub alpha: f64,
    /// How the drawing's words are set, whether it is the text itself or a
    /// figure carrying a label. Part of the configuration, so a box saved as
    /// *Amber* labels itself in the amber that reads on amber; what the words
    /// actually say never is.
    #[serde(default)]
    pub text: TextStyle,
    /// What only a volume profile has. Left out of every other kind's
    /// stored style, which would only ever carry the defaults.
    #[serde(default, skip_serializing_if = "ProfileLook::is_default")]
    pub profile: ProfileLook,
    /// What only an anchored VWAP has, left out of every other kind's the
    /// same way.
    #[serde(default, skip_serializing_if = "VwapLook::is_default")]
    pub vwap: VwapLook,
    /// What only a Fibonacci retracement has: its levels and their labels.
    #[serde(default, skip_serializing_if = "FibLook::is_default")]
    pub fib: FibLook,
    /// What only a risk/reward has: its risk and its reward, what 1R is
    /// worth to it, how it writes its P&L, and its two zones' colours.
    #[serde(default, skip_serializing_if = "RiskRewardLook::is_default")]
    pub risk_reward: RiskRewardLook,
}

/// An anchored VWAP's own properties: the study's, as one drawing carries
/// them. The line is the drawing's colour at its width, drawn in `line`'s
/// pattern; the price it weights and the three bands round it are here.
///
/// All of it is part of the style, so all of it is part of a configuration:
/// a look saved as configuration N brings its bands back with it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct VwapLook {
    #[serde(default)]
    pub source: VwapSource,
    #[serde(default)]
    pub line: LineStyle,
    /// Always the study's three, innermost first, each switched on or off
    /// rather than added or taken away, so a band keeps its look while it
    /// is hidden.
    #[serde(default = "vwap_bands", deserialize_with = "stored_vwap_bands")]
    pub bands: Vec<VwapBand>,
}

impl Default for VwapLook {
    fn default() -> VwapLook {
        VwapLook { source: VwapSource::default(), line: LineStyle::default(), bands: vwap_bands() }
    }
}

impl VwapLook {
    fn is_default(&self) -> bool {
        *self == VwapLook::default()
    }

    /// The bands that are drawn.
    pub fn shown(&self) -> impl Iterator<Item = &VwapBand> {
        self.bands.iter().filter(|band| band.enabled)
    }
}

/// One band round an anchored VWAP: the study's band, in a drawing's paint.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct VwapBand {
    /// Standard deviations from the line.
    pub deviations: f64,
    pub enabled: bool,
    /// `None` is the line's own colour, and follows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Paint>,
    /// Shade the area between this band's edges.
    pub fill: bool,
    /// How much of the colour that shading gets.
    pub fill_alpha: f64,
    /// Its two edges. A width of zero draws none, which is how the inner
    /// band is a shade with no outline.
    pub stroke: Stroke,
    /// How solid its edges are drawn. Unset, solid, as the study's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_alpha: Option<f64>,
}

impl VwapBand {
    /// How solid its edges are drawn.
    pub fn edge_alpha(&self) -> f64 {
        strength_or(self.line_alpha, 1.0)
    }

    /// The colour it is drawn in, under a line of `line`.
    pub fn paint<'a>(&'a self, line: &'a Paint) -> &'a Paint {
        self.colour.as_ref().unwrap_or(line)
    }
}

/// The study's three bands, as it ships them and off: the drawing's are
/// read from the same list, so the two cannot come to disagree.
pub fn vwap_bands() -> Vec<VwapBand> {
    crate::indicators::vwap::default_bands()
        .into_iter()
        .map(|band| VwapBand {
            deviations: band.deviations,
            enabled: band.enabled,
            colour: None,
            fill: band.fill,
            fill_alpha: band.alpha(),
            stroke: band.stroke,
            line_alpha: band.line_alpha,
        })
        .collect()
}

/// The bands as stored, or the study's three when what is stored is not a
/// list of them: the first builds of the anchored VWAP kept only the
/// multiples that were on, and a drawing saved by one should open rather
/// than fail.
fn stored_vwap_bands<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<VwapBand>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Bands(Vec<VwapBand>),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Stored::deserialize(from)? {
        Stored::Bands(bands) if bands.len() == VWAP_BAND_COUNT => bands,
        _ => vwap_bands(),
    })
}

/// How many bands an anchored VWAP has: the study's three.
pub const VWAP_BAND_COUNT: usize = 3;

/// How near and how far a band may be set, in standard deviations: the
/// study's dialog's ends, in tenths.
pub const MIN_VWAP_DEVIATIONS: f64 = 0.1;
pub const MAX_VWAP_DEVIATIONS: f64 = 6.0;

pub use crate::indicators::{strength_or, LineStyle, Stroke};
pub use crate::indicators::vwap::Source as VwapSource;

/// The ratios a Fibonacci retracement draws a level at, from the end of the
/// swing back to its start: the seven every charting tool ships with.
pub const FIB_RATIOS: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

/// How much of its colour a retracement's level gets. Seven lines across a
/// swing at full strength are a cage over the candles; at this one they are
/// read as levels, the candles stay in front, and a theme's text colour
/// becomes the soft grey the default is meant to be rather than white or
/// black. The edge of a box is drawn at a strength of its own for the same
/// reason.
pub const FIB_ALPHA: f64 = 0.7;

/// And the line from the swing's start to its end, which says which way
/// it was drawn and carries its grips: a guide, quieter than any level.
pub const FIB_TREND_ALPHA: f64 = 0.4;

/// The size a level's label is set at, in pixels: the chart's axis labels'
/// own, since a ratio and a price are read the way the axis is.
pub const FIB_LABEL_SIZE: f64 = 11.0;

/// The thickness a level is drawn at when nobody chose one: a hairline.
pub const FIB_WIDTH: f64 = 1.0;

/// A Fibonacci retracement's own properties: its seven levels and what
/// their labels say.
///
/// All of it is part of the style, so all of it is part of a configuration:
/// a look saved as configuration N brings every level's colour, thickness
/// and pattern back with it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(from = "StoredFibLook")]
pub struct FibLook {
    /// Always the seven of [`FIB_RATIOS`], in that order, each switched on
    /// or off rather than added or taken away, so a level keeps its look
    /// while it is hidden.
    pub levels: Vec<FibLevel>,
    /// Whether each level is labelled with its ratio, 0.618.
    pub fib_labels: bool,
    /// Whether each level is labelled with its price. Off unless asked for:
    /// the price axis already reads a level's price, and seven of them
    /// crowd a short swing.
    pub price_labels: bool,
}

impl Default for FibLook {
    fn default() -> FibLook {
        FibLook { levels: fib_levels(), fib_labels: true, price_labels: false }
    }
}

/// A retracement's look as stored, read the way it was written before the
/// labels were two: one `labels` switch said both, ratio and price, so it
/// sets both when the two are not there.
#[derive(Deserialize)]
struct StoredFibLook {
    #[serde(default = "fib_levels", deserialize_with = "stored_fib_levels")]
    levels: Vec<FibLevel>,
    #[serde(default)]
    fib_labels: Option<bool>,
    #[serde(default)]
    price_labels: Option<bool>,
    #[serde(default)]
    labels: Option<bool>,
}

impl From<StoredFibLook> for FibLook {
    fn from(stored: StoredFibLook) -> FibLook {
        let shipped = FibLook::default();
        FibLook {
            levels: stored.levels,
            fib_labels: stored.fib_labels.or(stored.labels).unwrap_or(shipped.fib_labels),
            price_labels: stored.price_labels.or(stored.labels).unwrap_or(shipped.price_labels),
        }
    }
}

impl FibLook {
    /// Whether any label is drawn.
    pub fn labelled(&self) -> bool {
        self.fib_labels || self.price_labels
    }

    fn is_default(&self) -> bool {
        *self == FibLook::default()
    }

    /// The levels that are drawn.
    pub fn enabled(&self) -> impl Iterator<Item = &FibLevel> {
        self.levels.iter().filter(|level| level.enabled)
    }

    /// The thickness every level shares, or `None` when they differ.
    pub fn width(&self) -> Option<f64> {
        let first = self.levels.first()?.stroke.width;
        self.levels.iter().all(|level| level.stroke.width == first).then_some(first)
    }

    /// Every level at one thickness: what a thickness picked for the whole
    /// drawing means.
    pub fn set_width(&mut self, width: f64) {
        for level in self.levels.iter_mut() {
            level.stroke.width = width;
        }
    }

    /// The level at a ratio, to change it.
    pub fn level_mut(&mut self, ratio: f64) -> Option<&mut FibLevel> {
        self.levels.iter_mut().find(|level| same_ratio(level.ratio, ratio))
    }
}

/// One level of a retracement.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct FibLevel {
    pub ratio: f64,
    pub enabled: bool,
    /// `None` is the drawing's own colour, and follows it: one colour for
    /// every level is the default, and changing it changes them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Paint>,
    pub stroke: Stroke,
    /// How solid it is drawn. `None` is the drawing's own, and follows it:
    /// see [`Style::level_strength`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
}

impl FibLevel {
    pub fn new(ratio: f64) -> FibLevel {
        FibLevel { ratio, enabled: true, colour: None, stroke: Stroke::new(FIB_WIDTH, LineStyle::Solid), alpha: None }
    }

    /// The colour it is drawn in, on a drawing of `colour`.
    pub fn paint<'a>(&'a self, colour: &'a Paint) -> &'a Paint {
        self.colour.as_ref().unwrap_or(colour)
    }

    /// Its price on a swing from `start` to `end`: the end at 0 and the
    /// start at 1, whichever way the swing went.
    pub fn price(&self, start: f64, end: f64) -> f64 {
        end + (start - end) * self.ratio
    }

    /// The ratio as it is written on the chart and typed on a command line:
    /// `0`, `0.236`, `0.5`, `1`.
    pub fn name(&self) -> String {
        fib_ratio_name(self.ratio)
    }
}

/// A ratio as a level is labelled: a percentage, with its decimal only
/// where it has one, so 61.8% and 50% rather than 0.618 and 50.0%.
pub fn fib_ratio_name(ratio: f64) -> String {
    let text = format!("{:.1}", ratio * 100.0);
    let text = text.strip_suffix(".0").unwrap_or(&text);
    match text {
        "-0" => "0%".to_string(),
        other => format!("{other}%"),
    }
}

/// Two ratios are the same level when they agree to the third place, which
/// is as far as any of the seven is written.
pub fn same_ratio(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.0005
}

/// The seven levels, every one on, solid, a hairline, in the drawing's
/// colour.
pub fn fib_levels() -> Vec<FibLevel> {
    FIB_RATIOS.into_iter().map(FibLevel::new).collect()
}

/// The levels as stored, or the seven as shipped when what is stored is not
/// the seven: a store written by some later build with other ratios should
/// open rather than fail.
fn stored_fib_levels<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<FibLevel>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Levels(Vec<FibLevel>),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Stored::deserialize(from)? {
        Stored::Levels(levels)
            if levels.len() == FIB_RATIOS.len()
                && levels.iter().zip(FIB_RATIOS).all(|(level, ratio)| same_ratio(level.ratio, ratio)) =>
        {
            levels
        }
        _ => fib_levels(),
    })
}

/// A volume profile drawing's own properties: the study's, as one drawing
/// carries them. The rows are the drawing's fill, the value area at its
/// alpha and the rest at [`PROFILE_ROW_SHARE`] of it while the value area is
/// highlighted, or all at its alpha when not; the edge round them is its
/// colour.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ProfileLook {
    /// The line across the busiest price.
    pub poc: Paint,
    /// Solid rows, or only their outline.
    #[serde(default)]
    pub shape: ProfileShape,
    /// The edge of the span the rows grow from.
    #[serde(default)]
    pub align: ProfileAlign,
    /// Fraction of the volume the value area covers.
    pub value_area: f64,
    /// Rows to divide the span into, or `None` for the instrument's own
    /// increment, as the study does.
    #[serde(default)]
    pub rows: Option<usize>,
    /// A fade over the drawing's `alpha`, from before the Transparency row
    /// set the alpha itself: 1 draws the alpha as it is. A drawing stored
    /// with one is drawn as it was; the row folds it into the alpha on the
    /// next change. The point of control keeps its own strength, being the
    /// line the profile is read by. See [`Style::profile_alpha`].
    #[serde(default = "ProfileLook::opaque")]
    pub opacity: f64,
    /// Whether the value area is set apart from the other rows. Off, every
    /// row is drawn alike. Missing, it is, as every profile was.
    #[serde(default = "ProfileLook::shown", skip_serializing_if = "is_true")]
    pub highlight: bool,
    /// The value area's own colour, while it is highlighted. Unset is the
    /// drawing's fill, the same colour stronger, as it always was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_area_paint: Option<Paint>,
    /// Whether the point of control is drawn. Missing, it is, as every
    /// profile's was.
    #[serde(default = "ProfileLook::shown", skip_serializing_if = "is_true")]
    pub show_poc: bool,
    /// The point of control's thickness. The outline's is the drawing's
    /// own `width`.
    #[serde(default = "ProfileLook::poc_default")]
    pub poc_width: f64,
    /// The point of control's pattern. The outline's is the drawing's own
    /// `line_style`.
    #[serde(default, skip_serializing_if = "LineStyle::is_solid")]
    pub poc_style: LineStyle,
    /// What each row measures, as the study's: all the volume at its price,
    /// or the ask volume less the bid volume there, which only a feed with
    /// volume at price can say. Missing, the total it always was.
    #[serde(default, skip_serializing_if = "is_total")]
    pub method: ProfileMethod,
    /// The colouring a delta's bought and sold rows are painted in, as the
    /// study's: unset, the chart's bars' colouring, following it as it
    /// changes; set, one of [`DELTA_COLOURINGS`] of its own, or Custom
    /// (see [`crate::colouring`]). A total is in the drawing's background
    /// and pays this no mind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colouring: Option<crate::colouring::Colouring>,
    /// A delta's bought and sold rows' own colours, while Custom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_color: Option<crate::theme::ColorChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_color: Option<crate::theme::ColorChoice>,
    /// How much of the span the longest row reaches, as a share, as the
    /// study's Width is of its period. Missing, the whole span, edge to
    /// edge, as every profile drawing was drawn before it could be chosen.
    #[serde(default = "ProfileLook::whole_span", skip_serializing_if = "ProfileLook::is_whole_span")]
    pub width: f64,
    /// How solid the value area's rows, the rows outside it, the outline
    /// and the point of control are drawn, each set apart from the
    /// drawing's alpha, as the study's are. Unset, each follows it as it
    /// always did. See [`crate::indicators::profile::Strengths`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_area_alpha: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside_alpha: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_alpha: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poc_alpha: Option<f64>,
}

fn is_total(method: &ProfileMethod) -> bool {
    *method == ProfileMethod::Total
}

impl ProfileLook {
    /// A delta's colours, the way every study's are changed: see
    /// [`crate::colouring`]. How solid they are is the drawing's own.
    pub fn colours_mut(&mut self) -> crate::colouring::ColoursMut<'_> {
        crate::colouring::ColoursMut {
            colouring: &mut self.colouring,
            labels: &crate::indicators::FLOW_ROLES,
            colours: vec![&mut self.buy_color, &mut self.sell_color],
            alphas: Vec::new(),
            opacity: None,
        }
    }

    fn opaque() -> f64 {
        1.0
    }

    fn poc_default() -> f64 {
        DEFAULT_WIDTH
    }

    fn shown() -> bool {
        true
    }

    fn whole_span() -> f64 {
        crate::indicators::profile::MAX_WIDTH
    }

    fn is_whole_span(width: &f64) -> bool {
        *width == ProfileLook::whole_span()
    }

    fn is_default(&self) -> bool {
        *self == ProfileLook::default()
    }

    /// How much of its span the longest row reaches, inside the study's
    /// range.
    pub fn drawn_width(&self) -> f64 {
        crate::indicators::profile::drawn_width(self.width)
    }
}

impl Default for ProfileLook {
    fn default() -> ProfileLook {
        ProfileLook {
            poc: Paint::preset(Preset::Ink),
            shape: ProfileShape::Filled,
            align: ProfileAlign::Left,
            value_area: 0.70,
            rows: None,
            opacity: 1.0,
            highlight: true,
            value_area_paint: None,
            show_poc: true,
            poc_width: DEFAULT_WIDTH,
            poc_style: LineStyle::Solid,
            method: ProfileMethod::Total,
            colouring: None,
            buy_color: None,
            sell_color: None,
            width: ProfileLook::whole_span(),
            value_area_alpha: None,
            outside_alpha: None,
            outline_alpha: None,
            poc_alpha: None,
        }
    }
}

pub use crate::indicators::profile::{
    Align as ProfileAlign, Method as ProfileMethod, Style as ProfileShape, DELTA_COLOURINGS,
};

/// The value area's fill: the study's own. A drawing over a study is already
/// on top, and being louder would only cost the candles under it — at 0.36
/// the up and down bodies under a fill fall below 0.06 ΔE apart.
pub const PROFILE_ALPHA: f64 = crate::indicators::profile::DESIGNED_ALPHA;

/// The rows outside the value area, as a share of its alpha: the study's
/// 0.14 to its 0.30.
pub const PROFILE_ROW_SHARE: f64 = crate::indicators::profile::OUTSIDE_SHARE;

/// The hairline around a filled profile's silhouette, the drawing's and the
/// study's alike. Soft on purpose: 0.55 read as a box drawn round the rows
/// on a light theme, and 0.45 is the lowest that is still a rim on every
/// shipped theme, 1.59:1 on the chart and 0.05 ΔE off its own fill at worst,
/// and stays one at 20% transparency.
pub const PROFILE_EDGE_ALPHA: f64 = 0.45;

/// The point of control's strength, the study's. Its width is its own,
/// [`ProfileLook::poc_width`], a stroke where the study's is a hairline.
pub const PROFILE_POC_ALPHA: f64 = 0.9;

/// How a drawing's text is set: its colour, its face and its size.
///
/// Three properties and no more, because they are the three that change how
/// a chart reads. The weight and the slope are not here: those belong to a
/// run of characters inside the text, not to every drawing that follows a
/// configuration, and live on [`Span`].
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TextStyle {
    /// The ink. Held to [`TEXT_CONTRAST`] against whatever it is drawn on,
    /// so a preset that is a fine line colour is still readable as a word.
    pub colour: Paint,
    /// The face, by family name. `None` is the system's own font, which is
    /// what the rest of the window is set in and the right default: a chart
    /// annotated in the desktop's font looks like part of the desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The size in pixels, to match the chart's own type rather than the
    /// printer's points.
    #[serde(default = "TextStyle::default_size")]
    pub size: f64,
    /// How solid the words are drawn, nought to one. Unset, solid, as all
    /// words were before it could be set. See [`TextStyle::strength`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
}

impl Default for TextStyle {
    fn default() -> TextStyle {
        TextStyle::of(Preset::Ink)
    }
}

impl TextStyle {
    /// The text of a drawing in a preset: the preset's own colour, at the
    /// chart's reading size, in the system's font.
    ///
    /// The preset's own colour rather than a neutral, because a label belongs
    /// to the figure it is on and saying so in its colour is what makes a
    /// chart of four boxes readable. It is only *held* to the text floor at
    /// paint time, against the ground it lands on, so where the preset is
    /// already readable the word is the figure's colour exactly.
    pub fn of(preset: Preset) -> TextStyle {
        TextStyle { colour: Paint::preset(preset), family: None, size: TEXT_SIZE, alpha: None }
    }

    fn default_size() -> f64 {
        TEXT_SIZE
    }

    /// How solid the words are drawn.
    pub fn strength(&self) -> f64 {
        strength_or(self.alpha, 1.0)
    }

    /// The family as a font system wants it: the name, or nothing at all for
    /// the system's own.
    pub fn family_name(&self) -> Option<&str> {
        self.family.as_deref().filter(|name| !name.trim().is_empty())
    }

    /// The size, kept inside what can be drawn.
    pub fn clamped_size(&self) -> f64 {
        self.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
    }
}

/// How solid a risk/reward's zones are filled until told otherwise: enough
/// to say which is which at a glance, and little enough that the candles the
/// trade is laid over still read through both.
pub const RISK_REWARD_FILL_ALPHA: f64 = 0.16;

/// How solid a risk/reward's entry line is drawn until told otherwise.
pub const RISK_REWARD_LINE_ALPHA: f64 = 1.0;

/// How solid the stop's and the target's edges are drawn, against the fills
/// they close: the zone's own colour, strong enough to be a line.
pub const RISK_REWARD_EDGE_ALPHA: f64 = 0.45;

/// A risk/reward's entry line, in pixels, until told otherwise.
pub const RISK_REWARD_WIDTH: f64 = 1.5;

/// The size a risk/reward's figures are set at, in pixels.
pub const RISK_REWARD_LABEL_SIZE: f64 = 11.0;

/// The least and the most a risk/reward stakes or makes, in R. The least is
/// a hundredth, which is also the step a target dragged by hand lands on.
pub const MIN_R_MULTIPLE: f64 = 0.01;
pub const MAX_R_MULTIPLE: f64 = 10_000.0;

/// The least and the most 1R is worth to a risk/reward that says so itself:
/// the bounds Preferences keeps for everybody's.
pub const MIN_R_AMOUNT: f64 = 0.01;
pub const MAX_R_AMOUNT: f64 = 1_000_000_000.0;

/// How a risk/reward writes what its stop loses and its target makes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PnlDisplay {
    /// "-$500.00", as the account's books would say it.
    #[serde(rename = "money")]
    Money,
    /// "-1.00R", the money divided by what 1R is worth.
    #[serde(rename = "r")]
    Risk,
    /// "16 ticks", how far the stop and the target are from the entry:
    /// in ticks where a tick is known, as a percent of the entry where not.
    #[serde(rename = "ticks")]
    Ticks,
    /// Not at all.
    #[serde(rename = "hidden")]
    Hidden,
}

impl PnlDisplay {
    pub const ALL: [PnlDisplay; 4] = [PnlDisplay::Money, PnlDisplay::Risk, PnlDisplay::Ticks, PnlDisplay::Hidden];

    /// The two the charts' own P&L setting has, under the names it gives
    /// them, and the one only a drawing has.
    pub fn key(self) -> &'static str {
        match self {
            PnlDisplay::Money => "money",
            PnlDisplay::Risk => "r",
            PnlDisplay::Ticks => "ticks",
            PnlDisplay::Hidden => "hidden",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PnlDisplay::Money => "Money",
            PnlDisplay::Risk => "Risk (R)",
            PnlDisplay::Ticks => "Ticks",
            PnlDisplay::Hidden => "Hidden",
        }
    }

    pub fn from_key(key: &str) -> Option<PnlDisplay> {
        PnlDisplay::ALL.into_iter().find(|display| display.key().eq_ignore_ascii_case(key))
    }
}

/// A risk/reward's own properties.
///
/// `reward` and `risk` are its initial R:R, written reward first as the
/// drawing's own figure is: the shape a new one is put down in, its target
/// `reward / risk` times as far from the entry as its stop. Once down a
/// drawing's prices are its own, so a change to them here moves nothing
/// already drawn.
///
/// All of it is part of the style, so all of it is part of a configuration.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RiskRewardLook {
    /// The initial R:R's risk.
    pub risk: f64,
    /// The initial R:R's reward.
    pub reward: f64,
    /// What 1R is worth to this drawing, in the account's currency. `None`
    /// for what the app's own setting says, which is where it starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r_amount: Option<f64>,
    /// How its P&L is written. `None` for the way the charts write theirs,
    /// money or R as the app's setting says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pnl: Option<PnlDisplay>,
    /// The reward zone's colour, and the target's.
    pub reward_colour: Paint,
    /// The risk zone's colour, and the stop's.
    pub risk_colour: Paint,
    /// How solid each zone is filled: 0 is nothing, 1 the colour itself.
    pub reward_alpha: f64,
    pub risk_alpha: f64,
}

impl Default for RiskRewardLook {
    fn default() -> RiskRewardLook {
        RiskRewardLook {
            risk: 1.0,
            reward: 2.0,
            r_amount: None,
            pnl: None,
            reward_colour: Paint::preset(Preset::Up),
            risk_colour: Paint::preset(Preset::Down),
            reward_alpha: RISK_REWARD_FILL_ALPHA,
            risk_alpha: RISK_REWARD_FILL_ALPHA,
        }
    }
}

impl RiskRewardLook {
    fn is_default(&self) -> bool {
        *self == RiskRewardLook::default()
    }

    /// What it stakes, held to what can be drawn: never nought, which would
    /// put the target nowhere.
    pub fn staked(&self) -> f64 {
        held_multiple(self.risk)
    }

    /// What it makes, held the same way.
    pub fn made(&self) -> f64 {
        held_multiple(self.reward)
    }

    /// How many times further than the stop the target stands from the
    /// entry: 2 for 2:1.
    pub fn ratio(&self) -> f64 {
        self.made() / self.staked()
    }
}

fn held_multiple(multiple: f64) -> f64 {
    match multiple.is_finite() {
        true => multiple.clamp(MIN_R_MULTIPLE, MAX_R_MULTIPLE),
        false => 1.0,
    }
}

impl Style {
    /// The configuration a line starts from: a preset's colour at the
    /// chart's default stroke, no arrow.
    pub fn line(preset: Preset) -> Style {
        Style {
            colour: Paint::preset(preset),
            colour_alpha: None,
            width: DEFAULT_WIDTH,
            arrow: Arrow::None,
            head: ArrowHead::Filled,
            line_style: LineStyle::Solid,
            border: true,
            edge_only: false,
            fill: Paint::preset(preset),
            // A line fills nothing. Kept at the strength a box was first
            // filled at, so a line's configuration nobody touched still
            // reads as the one that shipped.
            alpha: FIRST_FILL_ALPHA,
            text: TextStyle::of(preset),
            profile: ProfileLook::default(),
            vwap: VwapLook::default(),
            fib: FibLook::default(),
            risk_reward: RiskRewardLook::default(),
        }
    }

    /// The configuration a rectangle starts from: a preset's colour as a
    /// translucent fill under a hairline edge of the same colour, the pair
    /// measured over every theme.
    pub fn rect(preset: Preset) -> Style {
        Style {
            colour: Paint::preset(preset),
            colour_alpha: None,
            width: BORDER_WIDTH,
            arrow: Arrow::None,
            head: ArrowHead::Filled,
            line_style: LineStyle::Solid,
            border: true,
            edge_only: false,
            fill: Paint::preset(preset),
            alpha: FILL_ALPHA,
            text: TextStyle::of(preset),
            profile: ProfileLook::default(),
            vwap: VwapLook::default(),
            fib: FibLook::default(),
            risk_reward: RiskRewardLook::default(),
        }
    }

    /// An arrow is a line that points: the same stroke, with an open head
    /// where it ends. Open rather than filled, because a filled triangle at
    /// a line's own weight reads as a blob on a chart, and because the
    /// filled one is what a line configured by hand already gets.
    pub fn arrow(preset: Preset) -> Style {
        Style { arrow: Arrow::End, head: ArrowHead::Open, ..Style::line(preset) }
    }

    /// A level is a line, and looks like one.
    pub fn horizontal(preset: Preset) -> Style {
        Style::line(preset)
    }

    /// A zig-zag is a line that turns corners, and it points: a run of
    /// swings is read in the direction it was drawn, so the head says which
    /// way that was. Every arrow setting is still a setting — it is the
    /// same `arrow` and `head` every stroke has — this is only where it
    /// starts.
    pub fn zigzag(preset: Preset) -> Style {
        Style::arrow(preset)
    }

    /// An ellipse starts from exactly what a box does. The two are the same
    /// drawing with a different outline, they share the nine presets, and a
    /// preset that was measured over every theme as a fill under a hairline
    /// is measured for both.
    pub fn ellipse(preset: Preset) -> Style {
        Style::rect(preset)
    }

    /// Text starts from the same preset, and nothing a shape has.
    ///
    /// No border, no fill: a word on a chart is the word. The rest of the
    /// fields are still here and still the preset's, so a text drawing
    /// switched to a box later is a box in the same colour rather than a
    /// box in nothing.
    pub fn text(preset: Preset) -> Style {
        Style { border: false, alpha: 0.0, ..Style::rect(preset) }
    }

    /// How solid `colour` is drawn on a drawing of `kind`: its own
    /// strength, or what that kind was always drawn at.
    pub fn colour_strength(&self, kind: Kind) -> f64 {
        let designed = match kind {
            Kind::Rect | Kind::Ellipse => BORDER_ALPHA,
            Kind::Fib => FIB_ALPHA,
            Kind::RiskReward => RISK_REWARD_LINE_ALPHA,
            _ => 1.0,
        };
        strength_or(self.colour_alpha, designed)
    }

    /// How solid a retracement's level is drawn: its own strength, or the
    /// drawing's.
    pub fn level_strength(&self, level: &FibLevel) -> f64 {
        strength_or(level.alpha, self.colour_strength(Kind::Fib))
    }

    /// The line from a retracement's start to its end: as much quieter than
    /// its levels as [`FIB_TREND_ALPHA`] is than [`FIB_ALPHA`].
    pub fn fib_trend_strength(&self) -> f64 {
        self.colour_strength(Kind::Fib) * FIB_TREND_ALPHA / FIB_ALPHA
    }

    /// How solid a volume profile's value area is drawn: its alpha, faded
    /// by any opacity it was stored with. The Transparency row is one minus
    /// this.
    pub fn profile_alpha(&self) -> f64 {
        crate::indicators::profile::drawn_alpha(self.alpha, self.profile.opacity)
    }

    /// How solid each part of a volume profile drawing is drawn.
    pub fn profile_strengths(&self) -> crate::indicators::profile::Strengths {
        let look = &self.profile;
        let set = crate::indicators::profile::Alphas {
            value_area: look.value_area_alpha,
            outside: look.outside_alpha,
            outline: look.outline_alpha,
            poc: look.poc_alpha,
        };
        crate::indicators::profile::Strengths::drawing(self.profile_alpha(), &set)
    }

    /// Set how solid a volume profile's value area is drawn, the old fade
    /// folded away: 0 is nothing and 1 the colour itself.
    pub fn set_profile_alpha(&mut self, alpha: f64) {
        self.alpha = alpha.clamp(0.0, 1.0);
        self.profile.opacity = 1.0;
    }

    /// A volume profile starts from the box's look, with what only a
    /// profile has: filled rows growing from the left, under a point of
    /// control in Ink.
    pub fn profile(preset: Preset) -> Style {
        Style::profile_shaped(preset, ProfileShape::Filled, ProfileAlign::Left)
    }

    /// The same profile as its outline alone.
    pub fn profile_outline(preset: Preset) -> Style {
        Style::profile_shaped(preset, ProfileShape::Outline, ProfileAlign::Left)
    }

    /// Volume profile configuration `n`, 1 to 9, as shipped.
    ///
    /// Not the nine presets in order, as every other kind is. A profile
    /// says nothing about direction, and Up and Down filled in green and red
    /// read as buying and selling, so the nine leave the candles' colours
    /// out, and Teal and Orange with them, which sit next to green and red
    /// on enough themes to be taken for them. What is left is four colours,
    /// filled from 1 to 4 and as outlines in the same order from 5 to 8,
    /// all growing from the left as the study does. Cool and warm take
    /// turns, so neighbours stand apart, and Blue, the colour a chart's
    /// first indicators take, comes last. The ninth is Ink, the theme's text
    /// as a grey, as an
    /// outline growing from the right: the one neutral, and the one on the
    /// other side.
    pub fn profile_configuration(n: u8) -> Style {
        match n.clamp(1, CONFIGURATIONS) {
            n @ 1..=4 => Style::profile(PROFILE_COLOURS[n as usize - 1]),
            n @ 5..=8 => Style::profile_outline(PROFILE_COLOURS[n as usize - 5]),
            _ => Style::profile_shaped(Preset::Ink, ProfileShape::Outline, ProfileAlign::Right),
        }
    }

    fn profile_shaped(preset: Preset, shape: ProfileShape, align: ProfileAlign) -> Style {
        // A filled profile's outline is a hairline round its rows; an
        // outline is the whole of the drawing, at a line's weight.
        let width = match shape {
            ProfileShape::Filled => BORDER_WIDTH,
            ProfileShape::Outline => DEFAULT_WIDTH,
        };
        Style {
            width,
            alpha: PROFILE_ALPHA,
            // Filled rows go without an edge until one is asked for; the
            // outline style is nothing but one.
            border: false,
            profile: ProfileLook { shape, align, ..ProfileLook::default() },
            ..Style::rect(preset)
        }
    }

    /// Volume profile configuration `n` as it shipped before the nine were
    /// taken off the candles' colours: the nine presets in order, set apart
    /// by form and side. Kept only to recognise a stored configuration
    /// nobody changed, so it can be read as today's.
    fn profile_as_first_shipped(n: u8) -> Style {
        let preset = Preset::ALL[(n.clamp(1, CONFIGURATIONS) - 1) as usize];
        let (shape, align) = match preset {
            Preset::Up | Preset::Down | Preset::Ink => (ProfileShape::Filled, ProfileAlign::Left),
            Preset::Blue | Preset::Cyan => (ProfileShape::Outline, ProfileAlign::Left),
            Preset::Amber | Preset::Violet | Preset::Orange => (ProfileShape::Filled, ProfileAlign::Right),
            Preset::Teal => (ProfileShape::Outline, ProfileAlign::Right),
        };
        Style::profile_shaped(preset, shape, align)
    }

    /// An anchored VWAP is a line, and starts as one: the preset's colour
    /// at the chart's stroke, with no bands.
    pub fn vwap(preset: Preset) -> Style {
        Style::line(preset)
    }

    /// A Fibonacci retracement in one colour: every level in the preset's
    /// colour, a solid hairline, labelled.
    pub fn fib(preset: Preset) -> Style {
        Style { width: FIB_WIDTH, ..Style::line(preset) }
    }

    /// The nine retracement configurations.
    ///
    /// One colour each and no fills, so a retracement is a set of levels
    /// rather than a rainbow. Not the nine presets in order, as the other
    /// kinds are: those start with Up and Down, and a retracement is not up
    /// or down, it is a ruler laid over a move either way. So the first is
    /// Ink — the chart's own text colour with the tint taken out, drawn at
    /// [`FIB_ALPHA`], a soft grey on a dark theme and on a light one — with
    /// the levels told apart by pattern: the swing's ends solid, the half
    /// dashed, the rest dotted, so the eye finds the frame and the middle
    /// before the ratios between. The second is the same Ink with every
    /// level solid. Three to eight
    /// are the colour presets in the places every other kind has them, so
    /// configuration four is amber here as it is everywhere. The ninth is
    /// Ink at the five levels most people read, without 0.236 and 0.786.
    pub fn fib_configurations() -> Vec<Style> {
        let graded = {
            let mut style = Style::fib(Preset::Ink);
            for level in style.fib.levels.iter_mut() {
                level.stroke.style = match level.ratio {
                    r if same_ratio(r, 0.0) || same_ratio(r, 1.0) => LineStyle::Solid,
                    r if same_ratio(r, 0.5) => LineStyle::Dashed,
                    _ => LineStyle::Dotted,
                };
            }
            style
        };
        let sparse = {
            let mut style = Style::fib(Preset::Ink);
            for level in style.fib.levels.iter_mut() {
                level.enabled = !(same_ratio(level.ratio, 0.236) || same_ratio(level.ratio, 0.786));
            }
            style
        };
        let mut nine = vec![graded, Style::fib(Preset::Ink)];
        nine.extend(
            [Preset::Blue, Preset::Amber, Preset::Violet, Preset::Teal, Preset::Orange, Preset::Cyan]
                .map(Style::fib),
        );
        nine.push(sparse);
        nine
    }

    /// Risk/reward configuration `n`, 1 to 9, as shipped.
    ///
    /// Not the nine presets in order, as most kinds are: its colours say
    /// which zone is the reward and which the risk, and a risk/reward in
    /// amber would say neither. So all nine look alike — the reward in the
    /// theme's up colour, the risk in its down colour, the entry in Ink —
    /// and differ in their initial R:R, reward first: the first is 2:1, and
    /// each one after doubles both, 4:2, 8:4, up to 512:256.
    pub fn risk_reward(n: u8) -> Style {
        let risk = f64::from(1u32 << (n.clamp(1, CONFIGURATIONS) - 1));
        Style {
            width: RISK_REWARD_WIDTH,
            risk_reward: RiskRewardLook { risk, reward: risk * 2.0, ..RiskRewardLook::default() },
            ..Style::line(Preset::Ink)
        }
    }

    /// The configuration this kind starts from.
    pub fn of(kind: Kind, preset: Preset) -> Style {
        match kind {
            Kind::Line => Style::line(preset),
            Kind::Horizontal => Style::horizontal(preset),
            Kind::Arrow => Style::arrow(preset),
            Kind::Zigzag => Style::zigzag(preset),
            Kind::Rect => Style::rect(preset),
            Kind::Ellipse => Style::ellipse(preset),
            Kind::Text => Style::text(preset),
            Kind::Profile => Style::profile(preset),
            Kind::Vwap => Style::vwap(preset),
            Kind::Fib => Style::fib(preset),
            // Its nine are its own, and none of them is a preset's.
            Kind::RiskReward => Style::risk_reward(1),
        }
    }

    fn default_border() -> bool {
        true
    }

    fn default_fill() -> Paint {
        Paint::preset(Preset::Blue)
    }

    fn default_alpha() -> f64 {
        FILL_ALPHA
    }
}

/// The nine configurations of each kind.
///
/// Editable, stored as one setting, and every drawing that follows
/// configuration N looks like N as it is now — change N and they all change,
/// which is the point of a configuration over a copy. The defaults are the
/// nine presets in order, so configuration 1 is Up and 2 is Down, as the
/// brief asks, for every kind but the volume profile, whose nine are its own
/// ([`Style::profile_configuration`]).
///
/// One list per kind, and every list is nine long. A kind added later reads
/// back as absent from anything already written down, which [`list`] treats
/// as "the defaults" — so a store written before the ellipse and the text
/// existed opens with their nine as shipped rather than with none.
///
/// [`list`]: Configurations::list
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Configurations {
    pub line: Vec<Style>,
    #[serde(deserialize_with = "renewed_fills")]
    pub rect: Vec<Style>,
    #[serde(default, deserialize_with = "renewed_fills")]
    pub ellipse: Vec<Style>,
    #[serde(default)]
    pub text: Vec<Style>,
    #[serde(default)]
    pub arrow: Vec<Style>,
    #[serde(default)]
    pub horizontal: Vec<Style>,
    #[serde(default)]
    pub zigzag: Vec<Style>,
    #[serde(default, deserialize_with = "renewed_profiles")]
    pub profile: Vec<Style>,
    #[serde(default)]
    pub vwap: Vec<Style>,
    #[serde(default)]
    pub fib: Vec<Style>,
    #[serde(default)]
    pub risk_reward: Vec<Style>,
}

/// How many configurations each kind has.
pub const CONFIGURATIONS: u8 = 9;

/// The volume profile's four colours, in the order configurations 1 to 4
/// fill them and 5 to 8 outline them.
pub const PROFILE_COLOURS: [Preset; 4] = [Preset::Violet, Preset::Amber, Preset::Cyan, Preset::Blue];

/// Stored volume profile configurations, with every one still as it first
/// shipped read as it ships now. One somebody changed is theirs and is kept
/// exactly; one nobody touched was only ever the default, and the default
/// moved.
fn renewed_profiles<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Style>, D::Error> {
    let mut stored = Vec::<Style>::deserialize(deserializer)?;
    for (at, style) in stored.iter_mut().enumerate().take(CONFIGURATIONS as usize) {
        let n = at as u8 + 1;
        if *style == Style::profile_as_first_shipped(n) {
            *style = Style::profile_configuration(n);
        }
    }
    Ok(stored)
}

/// Stored box and ellipse configurations, with every one still as it first
/// shipped — filled at [`FIRST_FILL_ALPHA`] — read as it ships now, at
/// [`FILL_ALPHA`]. The two kinds start from the same nine looks, so one test
/// serves both. One somebody changed is theirs and is kept exactly, its
/// fill's strength included: only the default moved.
fn renewed_fills<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Style>, D::Error> {
    let mut stored = Vec::<Style>::deserialize(deserializer)?;
    for (style, preset) in stored.iter_mut().zip(Preset::ALL) {
        let first = Style { alpha: FIRST_FILL_ALPHA, ..Style::rect(preset) };
        if *style == first {
            *style = Style::rect(preset);
        }
    }
    Ok(stored)
}

impl Default for Configurations {
    fn default() -> Configurations {
        let nine = |make: fn(Preset) -> Style| Preset::ALL.into_iter().map(make).collect();
        Configurations {
            line: nine(Style::line),
            horizontal: nine(Style::horizontal),
            zigzag: nine(Style::zigzag),
            arrow: nine(Style::arrow),
            rect: nine(Style::rect),
            ellipse: nine(Style::ellipse),
            text: nine(Style::text),
            profile: (1..=CONFIGURATIONS).map(Style::profile_configuration).collect(),
            vwap: nine(Style::vwap),
            fib: Style::fib_configurations(),
            risk_reward: (1..=CONFIGURATIONS).map(Style::risk_reward).collect(),
        }
    }
}

impl Configurations {
    /// Configuration `n`, 1 to 9, of a kind. Out of range falls back to the
    /// first, because a number nobody can reach from the keyboard is not a
    /// configuration.
    pub fn of(&self, kind: Kind, n: u8) -> &Style {
        let list = self.list(kind);
        list.get(n.clamp(1, CONFIGURATIONS) as usize - 1).unwrap_or(&list[0])
    }

    pub fn set(&mut self, kind: Kind, n: u8, style: Style) {
        let at = n.clamp(1, CONFIGURATIONS) as usize - 1;
        // A list that was never written — a kind this store predates — is
        // filled in from the defaults first, or the write would land in an
        // empty vector and vanish.
        if self.stored(kind).len() < CONFIGURATIONS as usize {
            let fresh = Configurations::default().stored_owned(kind);
            *self.stored_mut(kind) = fresh;
        }
        if let Some(slot) = self.stored_mut(kind).get_mut(at) {
            *slot = style;
        }
    }

    /// Put one kind's nine back to what shipped.
    pub fn reset(&mut self, kind: Kind) {
        let fresh = Configurations::default().stored_owned(kind);
        *self.stored_mut(kind) = fresh;
    }

    pub fn list(&self, kind: Kind) -> &[Style] {
        let list = self.stored(kind);
        // A stored list that is short — written by a build with fewer, or
        // with none because the kind did not exist — is read as if it were
        // the defaults.
        if list.len() >= CONFIGURATIONS as usize {
            list
        } else {
            DEFAULTS.get_or_init(Configurations::default).stored(kind)
        }
    }

    /// Whether configuration `n` of a kind is as shipped.
    pub fn is_default(&self, kind: Kind, n: u8) -> bool {
        DEFAULTS.get_or_init(Configurations::default).of(kind, n) == self.of(kind, n)
    }

    /// The list exactly as stored, short or empty included.
    fn stored(&self, kind: Kind) -> &[Style] {
        match kind {
            Kind::Line => &self.line,
            Kind::Horizontal => &self.horizontal,
            Kind::Zigzag => &self.zigzag,
            Kind::Arrow => &self.arrow,
            Kind::Rect => &self.rect,
            Kind::Ellipse => &self.ellipse,
            Kind::Text => &self.text,
            Kind::Profile => &self.profile,
            Kind::Vwap => &self.vwap,
            Kind::Fib => &self.fib,
            Kind::RiskReward => &self.risk_reward,
        }
    }

    fn stored_mut(&mut self, kind: Kind) -> &mut Vec<Style> {
        match kind {
            Kind::Line => &mut self.line,
            Kind::Horizontal => &mut self.horizontal,
            Kind::Zigzag => &mut self.zigzag,
            Kind::Arrow => &mut self.arrow,
            Kind::Rect => &mut self.rect,
            Kind::Ellipse => &mut self.ellipse,
            Kind::Text => &mut self.text,
            Kind::Profile => &mut self.profile,
            Kind::Vwap => &mut self.vwap,
            Kind::Fib => &mut self.fib,
            Kind::RiskReward => &mut self.risk_reward,
        }
    }

    fn stored_owned(&self, kind: Kind) -> Vec<Style> {
        self.stored(kind).to_vec()
    }
}

static DEFAULTS: std::sync::OnceLock<Configurations> = std::sync::OnceLock::new();

/// Whether a drawing belongs to the symbol or to the chart it was drawn on.
///
/// Two answers, and there were four: a drawing used to be able to belong to
/// one of nine numbered groups as well, with each chart choosing a group to
/// draw into and to read from. That bought a kind of sharing nobody asked
/// twice for and cost a question — *which group?* — on every drawing, every
/// chart and every command. What is left is the distinction that was doing
/// the work: a drawing is the symbol's, or it is this chart's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scope {
    /// Drawn on a chart that does not send, and stays with it.
    Local,
    /// The symbol's, and on every chart of it that shows what others send.
    #[default]
    Shared,
}

impl Scope {
    pub fn key(self) -> &'static str {
        match self {
            Scope::Local => "local",
            Scope::Shared => "shared",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Scope::Local => "This chart only",
            Scope::Shared => "Every chart of the symbol",
        }
    }

    pub fn from_key(key: &str) -> Option<Scope> {
        match key.to_lowercase().as_str() {
            "local" => Some(Scope::Local),
            // "global" is what shared drawings were written down as, and a
            // "group-N" is one that belonged to a group that no longer
            // exists. Both were drawings somebody meant to share, so both
            // come back shared rather than quietly becoming private to
            // whichever chart happens to open first.
            "shared" | "global" => Some(Scope::Shared),
            other => other.starts_with("group-").then_some(Scope::Shared),
        }
    }

    pub fn all() -> [Scope; 2] {
        [Scope::Shared, Scope::Local]
    }
}

impl Serialize for Scope {
    fn serialize<S: serde::Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for Scope {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Scope, D::Error> {
        let key = String::deserialize(input)?;
        Ok(Scope::from_key(&key).unwrap_or_default())
    }
}

/// Something a person drew on a symbol's chart.
///
/// Its look is either a configuration it follows — change the configuration
/// and the drawing changes — or, once a property has been set by hand, its
/// own. Its scope says who else sees it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Drawing {
    /// The row id in the store for a shared drawing; a negative number for
    /// a drawing local to a chart, which lives with the chart; zero until it
    /// has been written down anywhere.
    #[serde(default)]
    pub id: i64,
    pub kind: Kind,
    pub from: Anchor,
    pub to: Anchor,
    /// The configuration, 1 to 9, this follows. `None` once a property was
    /// set by hand, at which point `style` is the look.
    #[serde(default = "Drawing::default_config")]
    pub config: Option<u8>,
    /// The look set by hand. Ignored while `config` is some.
    #[serde(default)]
    pub style: Option<Style>,
    /// Which chart drew it, for a drawing that is the symbol's.
    ///
    /// A chart that stops sending has to take back the drawings it sent,
    /// and "the ones it sent" is a question nothing could answer: a shared
    /// drawing sits with the symbol, and the symbol does not remember who
    /// put it there. So it is written down. A chart not shown other charts'
    /// drawings reads it too, to keep showing its own. A drawing written
    /// before charts had names has none — which means no chart claims it,
    /// no chart can withdraw it, and every chart counts it as another's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The corners of a zig-zag, first to last, and empty for every other
    /// kind.
    ///
    /// `from` and `to` are kept as the first and the last of these, so a
    /// zig-zag still answers every question that is about the span of a
    /// drawing — where it starts, where it ends, how to shift it — without
    /// each of those having to know this field exists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Anchor>,
    /// The configuration this was following when a property was first set
    /// by hand, for a drawing that has its own look now.
    ///
    /// Kept because losing it loses the one thing that makes "Custom"
    /// legible: a drawing whose look is its own came from somewhere, and
    /// *where* is what somebody needs to know both to put it back and to
    /// decide which of the nine to write it over. Nothing reads it to draw
    /// anything — it is a note about where this look started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_from: Option<u8>,
    #[serde(default)]
    pub scope: Scope,
    /// Where it sits among the others: higher is nearer the front. All of
    /// them sit over the candles; this only orders drawings among
    /// themselves, for "bring to front" and "send to back".
    #[serde(default)]
    pub order: i64,
    /// What it says. The whole of a text drawing; a label on any other kind,
    /// and empty on most of those. Never part of a configuration — a
    /// configuration says how words are set, never which words — so it sits
    /// here beside the anchors rather than in [`Style`].
    #[serde(default, skip_serializing_if = "Text::is_empty")]
    pub text: Text,
    /// A risk/reward's target price. Its entry and its stop are its two
    /// anchors' prices, and once it is down the three are each its own:
    /// the ratio it shows is whatever they make. `None` on every other
    /// kind, and on a risk/reward written before it kept its target,
    /// which stands where its look's ratio put it then
    /// ([`Drawing::target_price`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
}

/// Put drawings in the order they are painted: back to front, and the older
/// first among equals.
pub fn sort_for_painting(drawings: &mut [Drawing]) {
    drawings.sort_by(|a, b| a.order.cmp(&b.order).then(a.id.abs().cmp(&b.id.abs())));
}

impl Drawing {
    /// Whether the chart named `uid` made this. A drawing with no origin was
    /// made by no chart anybody can name, so no chart claims it.
    pub fn made_by(&self, uid: &str) -> bool {
        !uid.is_empty() && self.origin.as_deref() == Some(uid)
    }

    /// Whether a chart named `uid` sees this shared drawing: the ones it
    /// sent itself always, and of other charts' what `shows` lets through,
    /// `book` naming the charts of its own chartbook.
    pub fn seen_by(&self, uid: &str, shows: ShowDrawings, book: &[String]) -> bool {
        self.made_by(uid)
            || match shows {
                ShowDrawings::Hide => false,
                ShowDrawings::Chartbook => self.origin.as_ref().is_some_and(|origin| book.contains(origin)),
                ShowDrawings::All => true,
            }
    }
}

/// Which other charts' drawings of its symbol a chart shows: none, those of
/// the charts in its own chartbook, or every chart's, in any chartbook.
/// A chart's own are shown whichever.
///
/// Every chart showed every other's, or none, before a chartbook could be
/// chosen: on is [`ShowDrawings::All`], off [`ShowDrawings::Hide`]
/// ([`ShowDrawings::from_switch`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowDrawings {
    #[serde(rename = "none")]
    Hide,
    Chartbook,
    #[default]
    All,
}

impl ShowDrawings {
    pub const ALL: [ShowDrawings; 3] = [ShowDrawings::Hide, ShowDrawings::Chartbook, ShowDrawings::All];

    /// The row it is chosen in, "Drawings from other charts", says it so.
    pub fn label(self) -> &'static str {
        match self {
            ShowDrawings::Hide => "Hide",
            ShowDrawings::Chartbook => "This chartbook",
            ShowDrawings::All => "All chartbooks",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ShowDrawings::Hide => "none",
            ShowDrawings::Chartbook => "chartbook",
            ShowDrawings::All => "all",
        }
    }

    pub fn from_key(key: &str) -> Option<ShowDrawings> {
        ShowDrawings::ALL.into_iter().find(|shows| shows.key() == key)
    }

    /// What the switch it replaced meant: on showed every other chart's
    /// drawings, in any chartbook, and off none.
    pub fn from_switch(on: bool) -> ShowDrawings {
        match on {
            true => ShowDrawings::All,
            false => ShowDrawings::Hide,
        }
    }

    /// Whether any other chart's drawings are shown: the switch's answer,
    /// for what reads only that.
    pub fn any(self) -> bool {
        self != ShowDrawings::Hide
    }
}

/// What one chart sees, painting order: the symbol's shared drawings that
/// [`Drawing::seen_by`] lets through, and the chart's own local ones always.
///
/// "Drawings from other charts" set to Hide hides other charts' work, and
/// This chartbook hides that of the charts in other chartbooks, never the
/// chart's own. A chart sends what it draws by default, so its own
/// drawings sit with the symbol beside everybody else's, and only the origin
/// tells them apart. A drawing with no origin, written before charts had
/// names, belongs to no chart: it counts as another chart's, and is hidden
/// with them. Claiming it for every chart would put it back on each chart
/// somebody had asked to keep clean, and sending works the same way — no
/// chart can withdraw it either.
pub fn seen_by(shared: &[Drawing], own: &[Drawing], uid: &str, shows: ShowDrawings, book: &[String]) -> Vec<Drawing> {
    let mut all: Vec<Drawing> = shared.iter().filter(|d| d.seen_by(uid, shows, book)).cloned().collect();
    all.extend(own.iter().cloned());
    sort_for_painting(&mut all);
    all
}

/// The width a line is drawn at when nobody chose one: the chart's own
/// default stroke.
pub const DEFAULT_WIDTH: f64 = 1.5;

impl Drawing {
    pub fn new(kind: Kind, from: Anchor, to: Anchor) -> Drawing {
        Drawing {
            id: 0,
            kind,
            from,
            to,
            config: Some(1),
            style: None,
            points: Vec::new(),
            origin: None,
            started_from: None,
            scope: Scope::Shared,
            order: 0,
            text: Text::default(),
            target: None,
        }
    }

    /// A zig-zag beginning at one point, with a second following the hand.
    pub fn zigzag_from(at: Anchor) -> Drawing {
        let mut drawing = Drawing::new(Kind::Zigzag, at, at);
        drawing.points = vec![at, at];
        drawing
    }

    /// The corners it is drawn through: its own for a zig-zag, its two
    /// anchors for everything else.
    pub fn corners(&self) -> Vec<Anchor> {
        match self.kind.is_path() && self.points.len() >= 2 {
            true => self.points.clone(),
            false => vec![self.from, self.to],
        }
    }

    /// Put another corner on the end, for the next click of a zig-zag.
    pub fn add_corner(&mut self, at: Anchor) {
        if !self.kind.is_path() {
            return;
        }
        self.points.push(at);
        self.settle();
    }

    /// Move the corner the hand is on — the last, while one is being laid
    /// down.
    pub fn move_last_corner(&mut self, at: Anchor) {
        if let Some(last) = self.points.last_mut() {
            *last = at;
        }
        self.settle();
    }

    /// Drop the corner that was only following the hand, at the end of
    /// laying one down. Says whether what is left is still a drawing.
    pub fn finish_path(&mut self) -> bool {
        if !self.kind.is_path() {
            return true;
        }
        self.points.pop();
        self.settle();
        self.points.len() >= 2
    }

    /// Put a path on a run of corners already known, which is how one
    /// arrives from a terminal: there is no hand to follow, only a list.
    /// Says whether what it was given is a drawing.
    pub fn set_corners(&mut self, corners: Vec<Anchor>) -> bool {
        if !self.kind.is_path() || corners.len() < 2 {
            return false;
        }
        self.points = corners;
        self.settle();
        true
    }

    /// Keep `from` and `to` on the ends of the path.
    fn settle(&mut self) {
        if let (Some(first), Some(last)) = (self.points.first(), self.points.last()) {
            self.from = *first;
            self.to = *last;
        }
    }

    /// A text drawing at one point, saying nothing yet: what a click with the
    /// text tool makes, before anything is typed into it.
    pub fn text_at(at: Anchor) -> Drawing {
        Drawing::new(Kind::Text, at, at)
    }

    /// Whether there is anything to draw as words.
    pub fn has_text(&self) -> bool {
        !self.text.is_empty()
    }

    /// Set what it says, tidying the runs. The text is not a style, so this
    /// does not take the drawing off its configuration the way
    /// [`edit_style`] does: a labelled amber box still follows amber.
    ///
    /// [`edit_style`]: Drawing::edit_style
    pub fn set_text(&mut self, text: Text) {
        self.text = text.tidied();
    }

    fn default_config() -> Option<u8> {
        Some(1)
    }

    /// How it looks: the configuration it follows, or its own look.
    pub fn style<'a>(&'a self, configs: &'a Configurations) -> &'a Style {
        match (self.config, &self.style) {
            (None, Some(own)) => own,
            (Some(n), _) => configs.of(self.kind, n),
            (None, None) => configs.of(self.kind, 1),
        }
    }

    /// Change a property by hand: the drawing stops following its
    /// configuration and keeps its own look from here on.
    pub fn edit_style(&mut self, configs: &Configurations, edit: impl FnOnce(&mut Style)) {
        let mut own = self.style(configs).clone();
        edit(&mut own);
        // Only on the way out of following one. A drawing already wearing
        // its own look keeps the number it originally left, however many
        // times it is edited after that.
        if let Some(following) = self.config {
            self.started_from = Some(following);
        }
        self.config = None;
        self.style = Some(own);
    }

    /// Follow configuration `n` again.
    pub fn follow(&mut self, n: u8) {
        self.config = Some(n.clamp(1, CONFIGURATIONS));
        self.style = None;
        // Following again, so there is no look of its own to have come from.
        self.started_from = None;
    }

    /// Whether this drawing lives with the chart it was drawn on rather
    /// than with the symbol.
    pub fn is_local(&self) -> bool {
        self.scope == Scope::Local
    }

    /// The anchor a grip stands for, to move it, for the grips that are an
    /// anchor. A rectangle's other two corners are half of each.
    pub fn anchor_mut(&mut self, grip: Grip) -> Option<&mut Anchor> {
        match grip {
            Grip::From => Some(&mut self.from),
            Grip::To => Some(&mut self.to),
            // Half of one anchor each, so there is no whole anchor to hand
            // back; `move_grip` is the way to move them.
            Grip::Top | Grip::Bottom | Grip::Left | Grip::Right => None,
            Grip::FromTo | Grip::ToFrom | Grip::Body | Grip::Entry => None,
            Grip::Corner(n) => self.points.get_mut(n),
        }
    }

    /// Move the grip in hand, and say which grip the hand holds now.
    ///
    /// An edge pulled past the one facing it becomes that side: hold a box's
    /// left edge, drag it right past the right edge, and the hand now holds
    /// the right edge, so the box grows rightward under it. Without the swap
    /// the next motion asked afresh which anchor was on the left, got the
    /// one that had stood still, and the two edges leapfrogged: the box slid
    /// along instead of growing. A box one column wide could not be widened
    /// rightward at all, since both its side grips sit on one spot and the
    /// left one is found first.
    pub fn drag_grip(&mut self, grip: Grip, at: Anchor) -> Grip {
        // A profile's corners are its two edges: dragged past the other one,
        // the hand holds the matching corner on the far side.
        if self.kind == Kind::Profile {
            let Some(side) = profile_side(grip) else { return grip };
            let held = self.drag_grip_edge(side, at);
            return match held == side {
                true => grip,
                false => mirrored(grip),
            };
        }
        self.drag_grip_edge(grip, at)
    }

    fn drag_grip_edge(&mut self, grip: Grip, at: Anchor) -> Grip {
        self.move_grip(grip, at);
        let (earlier, later) = (self.from.ts.min(self.to.ts), self.from.ts.max(self.to.ts));
        let (lower, higher) = (self.from.price.min(self.to.price), self.from.price.max(self.to.price));
        match grip {
            Grip::Left if at.ts > earlier => Grip::Right,
            Grip::Right if at.ts < later => Grip::Left,
            Grip::Top if at.price < higher => Grip::Bottom,
            Grip::Bottom if at.price > lower => Grip::Top,
            grip => grip,
        }
    }

    /// Put the grip where the hand is.
    pub fn move_grip(&mut self, grip: Grip, at: Anchor) {
        // A text drawing is one point wearing two anchors, so whichever is
        // moved both go: nothing reads the second, and letting them drift
        // apart would leave a drawing whose box depends on which grip was
        // last dragged.
        // An anchored VWAP is the same: one anchor, and its grip moves it.
        if self.kind.one_anchor() {
            self.from = at;
            self.to = at;
            return;
        }
        // A level stays level. Whichever end is dragged carries the price
        // for both, so pulling an end up moves the line and pulling it
        // sideways changes how far it reaches — and nothing anybody can do
        // with a pointer leaves it sloping by a pixel.
        if self.kind == Kind::Horizontal {
            match grip {
                Grip::To | Grip::ToFrom => self.to.ts = at.ts,
                _ => self.from.ts = at.ts,
            }
            self.from.price = at.price;
            self.to.price = at.price;
            return;
        }
        // A risk/reward is a box with its entry across it: see
        // [`Drawing::drag_position_grip`].
        if self.kind.is_position() {
            self.drag_position_grip(grip, at, 0.0);
            return;
        }
        // Whichever corner of a profile, its edge on that side.
        let grip = match self.kind {
            Kind::Profile => match profile_side(grip) {
                Some(side) => side,
                None => return,
            },
            _ => grip,
        };
        if let Grip::Corner(n) = grip {
            if let Some(corner) = self.points.get_mut(n) {
                *corner = at;
            }
            self.settle();
            return;
        }
        match grip {
            Grip::From => self.from = at,
            Grip::To => self.to = at,
            Grip::FromTo => {
                self.from.ts = at.ts;
                self.to.price = at.price;
            }
            Grip::ToFrom => {
                self.to.ts = at.ts;
                self.from.price = at.price;
            }
            // One edge, which is one field of one anchor: whichever of the
            // two is on that side.
            Grip::Top | Grip::Bottom => {
                let top = self.from.price >= self.to.price;
                let anchor = match (grip == Grip::Top) == top {
                    true => &mut self.from,
                    false => &mut self.to,
                };
                anchor.price = at.price;
            }
            Grip::Left | Grip::Right => {
                let left = self.from.ts <= self.to.ts;
                let anchor = match (grip == Grip::Left) == left {
                    true => &mut self.from,
                    false => &mut self.to,
                };
                anchor.ts = at.ts;
            }
            // Answered above, before the kinds that have fixed ends.
            Grip::Corner(_) | Grip::Body | Grip::Entry => {}
        }
    }

    /// Shift the whole drawing by a span of time and a difference in price.
    /// A volume profile stays where it is: moved, it would be a profile of
    /// other bars, which is a change of span its edges are for.
    pub fn shift(&mut self, by_ts: i64, by_price: f64) {
        if self.kind.reads_bars() {
            return;
        }
        for anchor in [&mut self.from, &mut self.to] {
            anchor.ts += by_ts;
            anchor.price += by_price;
        }
        for anchor in self.points.iter_mut() {
            anchor.ts += by_ts;
            anchor.price += by_price;
        }
        if let Some(target) = self.target.as_mut() {
            *target += by_price;
        }
    }

    /// The grips this drawing wears when selected.
    pub fn grips(&self) -> Vec<Grip> {
        // One per corner, however many there are: a zig-zag with no grip on
        // the corner you want to move is a zig-zag you have to redraw.
        if self.kind.is_path() {
            return (0..self.points.len()).map(Grip::Corner).collect();
        }
        self.fixed_grips().to_vec()
    }

    fn fixed_grips(&self) -> &'static [Grip] {
        match self.kind {
            Kind::Line | Kind::Horizontal | Kind::Arrow => &[Grip::From, Grip::To],
            // The ellipse is dragged by the corners of the box it is drawn
            // in, exactly as the box is, which is what lets it be shaped to
            // anything rather than held round.
            // The four corners, which move two edges at once, and the
            // middle of each edge, which moves one.
            Kind::Rect | Kind::Ellipse => &[
                Grip::From,
                Grip::To,
                Grip::FromTo,
                Grip::ToFrom,
                Grip::Top,
                Grip::Bottom,
                Grip::Left,
                Grip::Right,
            ],
            // None. A word's size is its font size, set from the keyboard or
            // its properties, and a grip on its corner would promise a
            // stretch that is not on offer.
            Kind::Text => &[],
            // A grip at each corner, where a hand looks for one, but all
            // four move only the edge they are on: the span is all a profile
            // has to change. Nothing moves its prices; those are the bars'.
            Kind::Profile => &[Grip::From, Grip::FromTo, Grip::ToFrom, Grip::To],
            // The anchor, on the bar the line starts from: dragged to
            // another bar, the VWAP starts from that one.
            Kind::Vwap => &[Grip::From],
            // The swing's two ends, which are its two anchors.
            Kind::Fib => &[Grip::From, Grip::To],
            // A box's eight, as a rectangle wears them, and one in the
            // middle of the entry line.
            Kind::RiskReward => &[
                Grip::From,
                Grip::ToFrom,
                Grip::FromTo,
                Grip::To,
                Grip::Top,
                Grip::Bottom,
                Grip::Left,
                Grip::Right,
                Grip::Entry,
            ],
            // Answered above, where the number of them is known.
            Kind::Zigzag => &[],
        }
    }
}

/// A risk/reward: the trade it lays out, and how a hand reshapes it.
///
/// Its entry is `from`'s price and its stop `to`'s, its target its own
/// [`Drawing::target`], and it runs from the earlier anchor's moment to the
/// later one's. Its look's ratio says where the target goes while it is
/// being put down, and nothing after: once down, each of the three prices
/// and both of its ends move on their own.
impl Drawing {
    /// Whether it is long: the stop under the entry. A stop on the entry
    /// is no trade at all, and reads as long until the hand moves it.
    pub fn is_long(&self) -> bool {
        self.to.price <= self.from.price
    }

    /// The price its target stands at: its own, or for one written before
    /// it kept one, where its look's ratio put it, as far past the entry as
    /// the stop is short of it, times the reward over the risk.
    pub fn target_price(&self, look: &RiskRewardLook) -> f64 {
        self.target.unwrap_or_else(|| crate::risk_reward::target(self.from.price, self.to.price, look.ratio()))
    }

    /// Give one written before it kept its target the target its look gave
    /// it, so that from here on it is its own and a change to the look
    /// moves nothing.
    pub fn settle_target(&mut self, configs: &Configurations) {
        if self.kind.is_position() && self.target.is_none() {
            self.target = Some(self.target_price(&self.style(configs).risk_reward));
        }
    }

    /// Aim one being put down: the stop, and the target where `ratio`, the
    /// reward over the risk, puts it. The stop never sits on the entry,
    /// where it would risk nothing.
    pub fn aim_at(&mut self, stop: f64, ratio: f64) {
        if stop != self.from.price {
            self.to.price = stop;
        }
        self.target = Some(crate::risk_reward::target(self.from.price, self.to.price, ratio));
    }

    /// Where a risk/reward being dragged out is aimed: the hand is on its
    /// stop, as a trader draws the risk first, so below the entry is a long
    /// and above it a short; the target is where the look's initial ratio
    /// puts it, and the trade runs to the hand's moment.
    pub fn aim_position(&mut self, at: Anchor, ratio: f64) {
        self.to.ts = at.ts;
        self.aim_at(at.price, ratio);
    }

    /// Give a risk/reward a side: its stop and its target go to the same
    /// distances on the other side of the entry when they are on the wrong
    /// one.
    pub fn set_long(&mut self, long: bool) {
        if self.is_long() != long {
            let entry = self.from.price;
            self.to.price = entry + (entry - self.to.price);
            self.target = self.target.map(|target| entry + (entry - target));
        }
    }

    /// Its prices top to bottom on the chart: the upper edge, the entry and
    /// the lower edge, with the target taken as its look's for one written
    /// before it kept its own.
    fn position_prices(&self) -> (f64, f64, f64) {
        let target = self.target.unwrap_or_else(|| {
            crate::risk_reward::target(self.from.price, self.to.price, RiskRewardLook::default().ratio())
        });
        let (stop, entry) = (self.to.price, self.from.price);
        (stop.max(target), entry, stop.min(target))
    }

    /// Put its upper or lower edge at a price: whichever of the stop and
    /// the target that edge is. Never onto the entry or past it: held
    /// `step` short of it, so the box never turns over and a long stays a
    /// long.
    fn set_position_edge(&mut self, upper: bool, price: f64, step: f64) {
        let entry = self.from.price;
        let price = match upper {
            true => price.max(entry + step),
            false => price.min(entry - step),
        };
        if price == entry {
            return;
        }
        let long = self.is_long();
        // A long's stop is its lower edge and its target the upper.
        let stop_edge = upper != long;
        match stop_edge {
            true => self.to.price = price,
            false => self.target = Some(price),
        }
    }

    /// Put its start or its end at a moment, never past the other.
    fn set_position_side(&mut self, left: bool, ts: i64) {
        let from_left = self.from.ts <= self.to.ts;
        let (left_end, right_end) = match from_left {
            true => (&mut self.from, &mut self.to),
            false => (&mut self.to, &mut self.from),
        };
        match left {
            true if ts < right_end.ts => left_end.ts = ts,
            false if ts > left_end.ts => right_end.ts = ts,
            _ => {}
        }
    }

    /// Move a risk/reward's grip and say which grip the hand holds now,
    /// which for a risk/reward is always the one it took: nothing it can do
    /// turns the box over. Every other kind goes through
    /// [`Drawing::drag_grip`], untouched.
    ///
    /// Its grips are a rectangle's eight and one on the entry, and each
    /// moves only what it sits on. The upper and lower edges move only
    /// their own price, the target's or the stop's, and nothing follows
    /// them; the left and right only when it starts or ends; a corner both
    /// of its edges. The entry's grip moves the entry between the stop and
    /// the target, which changes the ratio and leaves the box as tall as it
    /// was. No edge crosses the entry and the entry crosses neither edge:
    /// each stops `step` short, a tick where the market has one.
    pub fn drag_position_grip(&mut self, grip: Grip, at: Anchor, step: f64) -> Grip {
        if !self.kind.is_position() {
            return self.drag_grip(grip, at);
        }
        if self.target.is_none() {
            let (top, _, bottom) = self.position_prices();
            self.target = Some(if self.is_long() { top } else { bottom });
        }
        let step = step.max(0.0);
        // The corners as they sit on screen: `From` the upper left,
        // `ToFrom` the upper right, `FromTo` the lower left and `To` the
        // lower right.
        let (upper, lower, left, right) = match grip {
            Grip::From => (true, false, true, false),
            Grip::ToFrom => (true, false, false, true),
            Grip::FromTo => (false, true, true, false),
            Grip::To => (false, true, false, true),
            Grip::Top => (true, false, false, false),
            Grip::Bottom => (false, true, false, false),
            Grip::Left => (false, false, true, false),
            Grip::Right => (false, false, false, true),
            Grip::Entry => {
                let (top, _, bottom) = self.position_prices();
                let held = at.price.clamp(bottom + step, top - step);
                if held > bottom && held < top {
                    self.from.price = held;
                }
                return grip;
            }
            _ => return grip,
        };
        if upper || lower {
            self.set_position_edge(upper, at.price, step);
        }
        if left || right {
            self.set_position_side(left, at.ts);
        }
        grip
    }
}

/// The edge of a profile a corner grip moves: the left two its start, the
/// right two its end.
fn profile_side(grip: Grip) -> Option<Grip> {
    match grip {
        Grip::From | Grip::FromTo | Grip::Left => Some(Grip::Left),
        Grip::To | Grip::ToFrom | Grip::Right => Some(Grip::Right),
        _ => None,
    }
}

/// The corner across from it on the other edge, at the same height.
fn mirrored(grip: Grip) -> Grip {
    match grip {
        Grip::From => Grip::ToFrom,
        Grip::ToFrom => Grip::From,
        Grip::FromTo => Grip::To,
        Grip::To => Grip::FromTo,
        grip => grip,
    }
}

/// What part of a drawing the pointer is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grip {
    From,
    To,
    /// A rectangle's corner at `from`'s moment and `to`'s price.
    FromTo,
    /// And the one at `to`'s moment and `from`'s price.
    ToFrom,
    /// The middle of one of a box's four edges: drag it and only that edge
    /// moves, so the shape changes in one direction and holds still in the
    /// other.
    ///
    /// Named for where they sit on screen rather than for an anchor, since
    /// which anchor is the top one depends on which way the box was drawn
    /// and nobody dragging its top edge is thinking about that.
    Top,
    Bottom,
    Left,
    Right,
    /// The middle of a risk/reward's entry line: drag it and the entry
    /// moves between the stop and the target, the box holding still.
    Entry,
    /// One corner of a zig-zag, by its place in the run.
    Corner(usize),
    /// The line itself, or the inside of the box: drag to move the whole
    /// thing.
    Body,
}

/// How near the pointer has to be, in pixels, to pick a line or an edge.
pub const PICK_REACH: f64 = 6.0;
/// And to pick a grip, which is a smaller target and worth more.
pub const GRIP_REACH: f64 = 8.0;

/// A drawing projected onto the screen: its two anchors as pixels.
///
/// The chart does the projecting, since only it knows where a moment and a
/// price are on screen; everything about hitting the result is geometry and
/// lives here, where it can be tested without a window.
#[derive(Clone, PartialEq, Debug)]
pub struct Projected {
    pub kind: Kind,
    pub from: (f64, f64),
    pub to: (f64, f64),
    /// A zig-zag's corners in pixels, and empty for every other kind, which
    /// is why this is a plain list rather than an option: "no corners of its
    /// own" and "two anchors" are the same thing to everything below.
    pub corners: Vec<(f64, f64)>,
    /// The box a drawing's words fill, in pixels, for the kinds whose size
    /// is their text: measured by the chart, which is the only place that
    /// can measure text, and `None` until it has.
    ///
    /// A text drawing with no box has no size — nothing to hit and nothing
    /// to select — which is the right answer for a word nobody has laid out
    /// yet, and a state that lasts exactly one frame.
    pub words: Option<(f64, f64, f64, f64)>,
    /// A retracement's levels that are drawn, as heights on screen, and
    /// empty for every other kind. Worked out by the chart, which is the
    /// only one that knows whether its price scale is linear: on a log
    /// scale the levels are not evenly spaced between the anchors.
    pub levels: Vec<f64>,
    /// Whether only the edge of a box or an ellipse is something to take
    /// hold of, its inside being the chart's: [`Style::edge_only`].
    pub edge_only: bool,
}

impl Projected {
    pub fn new(kind: Kind, from: (f64, f64), to: (f64, f64)) -> Projected {
        Projected { kind, from, to, corners: Vec::new(), words: None, levels: Vec::new(), edge_only: false }
    }

    /// The same projection, taken hold of by its edge alone when `on` and
    /// it is a box or an ellipse. Every other kind is a line, or is read
    /// off the bars, and is all edge already.
    pub fn with_edge_only(self, on: bool) -> Projected {
        let edge_only = on && matches!(self.kind, Kind::Rect | Kind::Ellipse);
        Projected { edge_only, ..self }
    }

    /// A retracement's projection: its two ends, and its levels' heights.
    pub fn with_levels(self, levels: Vec<f64>) -> Projected {
        Projected { levels, ..self }
    }

    /// A retracement's levels as segments across the span its ends mark
    /// out.
    pub fn level_segments(&self) -> Vec<((f64, f64), (f64, f64))> {
        let (left, right) = ordered(self.from.0, self.to.0);
        self.levels.iter().map(|y| ((left, *y), (right, *y))).collect()
    }

    /// A projection through a run of corners: the first and the last are
    /// also its two ends, so everything that only wants those goes on
    /// working.
    pub fn through(kind: Kind, corners: Vec<(f64, f64)>) -> Projected {
        let from = corners.first().copied().unwrap_or((0.0, 0.0));
        let to = corners.last().copied().unwrap_or(from);
        Projected { kind, from, to, corners, words: None, levels: Vec::new(), edge_only: false }
    }

    /// The same projection, told where its words landed.
    pub fn with_words(self, words: (f64, f64, f64, f64)) -> Projected {
        Projected { words: Some(words), ..self }
    }

    /// The segments it is drawn as, end to end.
    pub fn segments(&self) -> Vec<((f64, f64), (f64, f64))> {
        match self.corners.len() >= 2 {
            true => self.corners.windows(2).map(|pair| (pair[0], pair[1])).collect(),
            false => vec![(self.from, self.to)],
        }
    }

    /// Where a grip is on screen.
    pub fn grip(&self, grip: Grip) -> Option<(f64, f64)> {
        if let Grip::Corner(n) = grip {
            return match self.kind {
                Kind::Vwap => None,
                _ => self.corners.get(n).copied(),
            };
        }
        match (self.kind, grip) {
            (Kind::Text, _) => None,
            // A box's corners and the middles of its edges, as they sit on
            // screen, and the middle of its entry line. `from` is the entry
            // at its start, `to` the stop at its end, and its one level the
            // target. A zone too short to keep an edge's grip clear of the
            // entry's goes without it, so the hand never takes one for the
            // other: its corners still move that edge.
            (Kind::RiskReward, grip) => {
                let (left, top, w, h) = self.bounds();
                let (right, bottom, middle) = (left + w, top + h, left + w / 2.0);
                let clear = |edge: f64| (edge - self.from.1).abs() >= 2.0 * GRIP_REACH;
                match grip {
                    Grip::From => Some((left, top)),
                    Grip::ToFrom => Some((right, top)),
                    Grip::FromTo => Some((left, bottom)),
                    Grip::To => Some((right, bottom)),
                    Grip::Top => clear(top).then_some((middle, top)),
                    Grip::Bottom => clear(bottom).then_some((middle, bottom)),
                    Grip::Left => Some((left, top + h / 2.0)),
                    Grip::Right => Some((right, top + h / 2.0)),
                    Grip::Entry => Some((middle, self.from.1)),
                    _ => None,
                }
            }
            // The corners of the box it fills, the left two on its start and
            // the right two on its end, wherever its anchors are.
            (Kind::Profile, Grip::From | Grip::FromTo | Grip::ToFrom | Grip::To) => {
                let (left, top, w, h) = self.bounds();
                Some(match grip {
                    Grip::From => (left, top),
                    Grip::FromTo => (left, top + h),
                    Grip::ToFrom => (left + w, top),
                    _ => (left + w, top + h),
                })
            }
            (Kind::Profile, _) => None,
            // Its anchor, where the line starts. The rest of the line is
            // its corners, and none of them is a grip.
            (Kind::Vwap, Grip::From) => Some(self.from),
            (Kind::Vwap, _) => None,
            (_, Grip::From) => Some(self.from),
            (_, Grip::To) => Some(self.to),
            (Kind::Rect | Kind::Ellipse, Grip::FromTo) => Some((self.from.0, self.to.1)),
            (Kind::Rect | Kind::Ellipse, Grip::ToFrom) => Some((self.to.0, self.from.1)),
            (Kind::Rect | Kind::Ellipse, edge) => {
                let (left, top, w, h) = self.bounds();
                let (mid_x, mid_y) = (left + w / 2.0, top + h / 2.0);
                match edge {
                    Grip::Top => Some((mid_x, top)),
                    Grip::Bottom => Some((mid_x, top + h)),
                    Grip::Left => Some((left, mid_y)),
                    Grip::Right => Some((left + w, mid_y)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What the pointer at (`x`, `y`) is on, if anything. Grips win over the
    /// body, because a grip sits on the body and is the harder target.
    pub fn hit(&self, x: f64, y: f64) -> Option<Grip> {
        let corners = (0..self.corners.len()).map(Grip::Corner);
        // A drawing with points of its own is held by them and only them.
        // `from` sits on the first of them, so trying it first answered
        // `From` for the first point — and moving `from` moves nothing that
        // is drawn.
        let fixed: &[Grip] = match self.corners.is_empty() {
            // The line a VWAP is drawn as is points worked out from the
            // bars, not corners anybody put there; its anchor is its grip.
            _ if self.kind == Kind::Vwap => &[Grip::From],
            true => &[
                Grip::From,
                Grip::To,
                Grip::FromTo,
                Grip::ToFrom,
                Grip::Top,
                Grip::Bottom,
                Grip::Left,
                Grip::Right,
                Grip::Entry,
            ],
            false => &[],
        };
        for grip in fixed.iter().copied().chain(corners) {
            if let Some(at) = self.grip(grip)
                && distance(at, (x, y)) <= GRIP_REACH
            {
                return Some(grip);
            }
        }
        self.on_body(x, y, PICK_REACH).then_some(Grip::Body)
    }

    /// Whether the pointer is within `reach` of any part of it, grips and
    /// words included. What lies under a drawing keeps clear of it by more
    /// than the drawing's own reach, so a near miss on a drawing is never
    /// taken as a hit on whatever is under it.
    pub fn near(&self, x: f64, y: f64, reach: f64) -> bool {
        let corners = (0..self.corners.len()).map(Grip::Corner);
        let fixed = [Grip::From, Grip::To, Grip::FromTo, Grip::ToFrom];
        let grips = fixed.into_iter().chain(corners).filter_map(|grip| self.grip(grip));
        let reach_grip = reach.max(GRIP_REACH);
        grips.into_iter().any(|at| distance(at, (x, y)) <= reach_grip) || self.on_body(x, y, reach)
    }

    /// Whether the pointer is on the drawing itself, or its words, within
    /// `reach`.
    fn on_body(&self, x: f64, y: f64, reach: f64) -> bool {
        // A label is part of the drawing it is on. Clicking the words picks
        // the drawing — which on a box or an ellipse happens anyway, since
        // the words are inside the shape, but on a line they can sit well
        // clear of the stroke and used to be the one part of a drawing you
        // could not take hold of.
        //
        // Not on a figure taken by its edge alone: its words are inside
        // it, and inside it is the chart's.
        if !self.edge_only && self.words.is_some_and(|box_| within(box_, (x, y), reach)) {
            return true;
        }
        if self.edge_only {
            return self.on_edge(x, y, reach);
        }
        match self.kind {
            // Every kind that is a stroke is picked the same way: near the
            // segment. What differs between them is what is drawn on it, not
            // where it is.
            Kind::Line | Kind::Horizontal | Kind::Arrow | Kind::Zigzag | Kind::Vwap => self
                .segments()
                .iter()
                .any(|(a, b)| distance_to_segment((x, y), *a, *b) <= reach),
            // Any of its levels, or the line from the swing's start to its
            // end: what is drawn, and not the empty space between levels,
            // which belongs to the candles there.
            Kind::Fib => self
                .level_segments()
                .iter()
                .chain(std::iter::once(&(self.from, self.to)))
                .any(|(a, b)| distance_to_segment((x, y), *a, *b) <= reach),
            // Its span and the prices it reached, which the chart puts in
            // its anchors when it projects it.
            Kind::Rect | Kind::Profile => {
                let (left, right) = ordered(self.from.0, self.to.0);
                let (top, bottom) = ordered(self.from.1, self.to.1);
                (left - reach..=right + reach).contains(&x) && (top - reach..=bottom + reach).contains(&y)
            }
            // Both zones, from the stop to the target.
            Kind::RiskReward => within(self.bounds(), (x, y), reach),
            // The ellipse itself, not the box it is drawn in: the empty
            // corners belong to whatever is under them, which is the whole
            // reason to reach for an ellipse over a box.
            Kind::Ellipse => inside_ellipse((x, y), self.bounds(), reach),
            // A word is hit on the box its glyphs fill. The box is generous
            // by the same reach every other kind is, since a word is a
            // scatter of thin strokes and aiming between two of them is not
            // a miss.
            // Nothing but its words, which were tried above.
            Kind::Text => false,
        }
    }

    /// Whether the pointer is within `reach` of a box's or an ellipse's
    /// outline, either side of it: the band a figure taken by its edge
    /// alone is taken by. Drawn or not, since a border turned off is still
    /// where the figure ends. A figure too small to have an inside past the
    /// reach is all edge.
    fn on_edge(&self, x: f64, y: f64, reach: f64) -> bool {
        let (left, top, w, h) = self.bounds();
        match self.kind {
            Kind::Ellipse => {
                inside_ellipse((x, y), (left, top, w, h), reach)
                    && !inside_ellipse((x, y), (left, top, w, h), -reach)
            }
            _ => {
                let outer = within((left, top, w, h), (x, y), reach);
                let inner = w > 2.0 * reach
                    && h > 2.0 * reach
                    && (left + reach < x && x < left + w - reach)
                    && (top + reach < y && y < top + h - reach);
                outer && !inner
            }
        }
    }

    /// Whether any of the drawing lies inside a box: the box a hand drags
    /// out to select what it touches. A line counts when the segment
    /// crosses the box, not when its own bounding box does, so a long
    /// diagonal is not taken by a box in the empty corner beside it.
    pub fn touches(&self, (left, top, width, height): (f64, f64, f64, f64)) -> bool {
        let (right, bottom) = (left + width, top + height);
        let overlaps = |(l, t, w, h): (f64, f64, f64, f64)| {
            l <= right && l + w >= left && t <= bottom && t + h >= top
        };
        // A figure taken by its edge alone is not taken by a box dragged
        // wholly inside it, which is a hand selecting what is in there.
        if self.edge_only {
            let (l, t, w, h) = self.bounds();
            let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
            let inside = match self.kind {
                Kind::Ellipse => corners.iter().all(|at| inside_ellipse(*at, (l, t, w, h), 0.0)),
                _ => l < left && right < l + w && t < top && bottom < t + h,
            };
            return overlaps((l, t, w, h)) && !inside;
        }
        // A box dragged over a drawing's label takes the drawing, for the
        // same reason clicking the label does.
        if self.words.is_some_and(overlaps) {
            return true;
        }
        match self.kind {
            Kind::Line | Kind::Horizontal | Kind::Arrow | Kind::Zigzag | Kind::Vwap => self
                .segments()
                .iter()
                .any(|(a, b)| segment_meets_box(*a, *b, left, top, right, bottom)),
            Kind::Fib => self
                .level_segments()
                .iter()
                .chain(std::iter::once(&(self.from, self.to)))
                .any(|(a, b)| segment_meets_box(*a, *b, left, top, right, bottom)),
            // The box the shape fills. A dragged selection is a rough
            // gesture over a region, not a click: catching an ellipse whose
            // bounding box the hand swept is what the hand meant.
            Kind::Rect | Kind::Ellipse | Kind::Profile | Kind::RiskReward => overlaps(self.bounds()),
            Kind::Text => false,
        }
    }

    /// The drawing's box as (left, top, width, height), for drawing it and
    /// for placing text in it. For a text drawing it is the words' own box,
    /// and an empty box at the anchor until they have been measured.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        if self.kind.is_text() {
            return self.words.unwrap_or((self.from.0, self.from.1, 0.0, 0.0));
        }
        // Every corner, not only the ends: a zig-zag's box is the box round
        // all of it, which is what a label on one is placed against.
        let mut left = self.from.0.min(self.to.0);
        let mut right = self.from.0.max(self.to.0);
        let mut top = self.from.1.min(self.to.1);
        let mut bottom = self.from.1.max(self.to.1);
        for (x, y) in &self.corners {
            left = left.min(*x);
            right = right.max(*x);
            top = top.min(*y);
            bottom = bottom.max(*y);
        }
        // A risk/reward reaches to its target, which is its one level: the
        // other side of the entry from the stop its anchors end at.
        if self.kind.is_position() {
            for y in &self.levels {
                top = top.min(*y);
                bottom = bottom.max(*y);
            }
        }
        (left, top, right - left, bottom - top)
    }

    /// The box a label is placed against, on a chart whose plot runs from
    /// `left` to `right`: for a line, the box round the part of it that is
    /// on screen; for every other kind, [`bounds`](Self::bounds).
    ///
    /// A line is as long as the time its anchors span, and the same span is
    /// a few candles on one chart and thousands on another. A label placed
    /// against the whole of it sits at the middle or an end of that span, so
    /// a level drawn on an hourly chart carried its words with it to a
    /// two-minute chart — somewhere days off screen, while the line itself
    /// ran right across the plot. Placed against what is on screen, the
    /// words go wherever the line shows. A line wholly on screen gets the
    /// box it always had, and one wholly off it keeps that too, since there
    /// is nothing to put the words beside.
    pub fn label_bounds(&self, left: f64, right: f64) -> (f64, f64, f64, f64) {
        if !self.kind.is_line() || right <= left {
            return self.bounds();
        }
        let mut seen: Option<(f64, f64, f64, f64)> = None;
        for (a, b) in self.segments() {
            let Some((p, q)) = clip_across(a, b, left, right) else { continue };
            let (x0, x1) = ordered(p.0, q.0);
            let (y0, y1) = ordered(p.1, q.1);
            seen = Some(match seen {
                None => (x0, y0, x1, y1),
                Some((l, t, r, b)) => (l.min(x0), t.min(y0), r.max(x1), b.max(y1)),
            });
        }
        match seen {
            Some((l, t, r, b)) => (l, t, r - l, b - t),
            None => self.bounds(),
        }
    }
}

/// The part of the segment `a`–`b` between `left` and `right`, or `None`
/// when none of it is.
fn clip_across(a: (f64, f64), b: (f64, f64), left: f64, right: f64) -> Option<((f64, f64), (f64, f64))> {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    if b.0 < left || a.0 > right {
        return None;
    }
    // Only asked about an edge the segment crosses, so it is never upright.
    let at = |x: f64| (x, a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0));
    let start = if a.0 < left { at(left) } else { a };
    let end = if b.0 > right { at(right) } else { b };
    Some((start, end))
}

/// Whether a point is in the ellipse inscribed in `bounds`, allowing `reach`
/// pixels of slack all round so the outline is as easy to pick as a line is.
///
/// The slack is applied to the radii rather than to the answer, which is why
/// it is not simply a distance: an ellipse has no single distance to a
/// point, and growing the shape by the reach is both the cheap way and the
/// one that behaves at the ends of a very flat ellipse.
/// Whether a point is in a box, with `reach` pixels of slack all round.
fn within((left, top, w, h): (f64, f64, f64, f64), (x, y): (f64, f64), reach: f64) -> bool {
    (left - reach..=left + w + reach).contains(&x) && (top - reach..=top + h + reach).contains(&y)
}

fn inside_ellipse(point: (f64, f64), bounds: (f64, f64, f64, f64), reach: f64) -> bool {
    let (left, top, width, height) = bounds;
    let (rx, ry) = (width / 2.0 + reach, height / 2.0 + reach);
    if rx <= 0.0 || ry <= 0.0 {
        return false;
    }
    let (cx, cy) = (left + width / 2.0, top + height / 2.0);
    let (dx, dy) = ((point.0 - cx) / rx, (point.1 - cy) / ry);
    dx * dx + dy * dy <= 1.0
}

/// How far a label is held off the edge of the figure it is in, in pixels.
///
/// Enough that the glyphs are not touching the border, little enough that a
/// label in the corner of a small box still reads as being in that corner.
pub const TEXT_INSET: f64 = 4.0;

/// Where the top-left of a block of text goes, given the figure's box on
/// screen and how big the block is.
///
/// Geometry rather than drawing, so the placement can be tested without a
/// font: the chart measures the block and asks where to put it.
///
/// Each kind places text the way that kind wants it:
///
/// - A **box** holds it inside, inset from the edge, which is what text in a
///   shape means everywhere else.
/// - An **ellipse** holds it inside the curve, not inside the corner of the
///   box the curve is drawn in — a label placed at the top-left of an
///   ellipse's bounding box is outside the ellipse. The corners and edges
///   are placed in the largest rectangle the ellipse contains; the centre,
///   which is in the ellipse by definition, uses the whole box.
/// - A **line** has no inside, so the block goes against the segment's box
///   and clear of the stroke: above it for the top row, below for the
///   bottom, and just above the line for the middle one, since a label
///   written across a trendline hides the trendline.
/// - **Text** is its own block: the anchor is its top-left, because a word
///   typed on a chart grows right and down from where the caret was.
pub fn text_origin(
    kind: Kind,
    bounds: (f64, f64, f64, f64),
    (block_w, block_h): (f64, f64),
    at: Place,
) -> (f64, f64) {
    let (left, top, width, height) = bounds;
    if kind.is_text() {
        return (left, top);
    }
    let (across, down) = at.fractions();
    if kind.is_line() {
        let x = left + across * width - across * block_w;
        // Above the box for the top row, below it for the bottom, and
        // clear of the stroke for the middle.
        let y = if down == 0.0 {
            top - block_h - TEXT_INSET
        } else if down == 1.0 {
            top + height + TEXT_INSET
        } else {
            top + height / 2.0 - block_h - TEXT_INSET
        };
        return (x, y);
    }
    // The box the block is placed in: the figure's, pulled in by the inset,
    // and pulled in further for an ellipse's corners and edges so the words
    // stay under the curve.
    let (mut box_w, mut box_h) = (width, height);
    if kind == Kind::Ellipse && !(across == 0.5 && down == 0.5) {
        // The largest rectangle inside an ellipse has sides the axes over
        // root two.
        const INSCRIBED: f64 = std::f64::consts::FRAC_1_SQRT_2;
        box_w *= INSCRIBED;
        box_h *= INSCRIBED;
    }
    let (box_x, box_y) = (left + (width - box_w) / 2.0, top + (height - box_h) / 2.0);
    let inner_w = (box_w - 2.0 * TEXT_INSET).max(0.0);
    let inner_h = (box_h - 2.0 * TEXT_INSET).max(0.0);
    let x = box_x + TEXT_INSET + across * (inner_w - block_w);
    let y = box_y + TEXT_INSET + down * (inner_h - block_h);
    (x, y)
}

fn ordered(a: f64, b: f64) -> (f64, f64) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Whether the segment `a`–`b` passes through the box, by clipping it to
/// the box's four edges (Liang–Barsky): what is left of the segment after
/// the four cuts is inside, and nothing left means it missed.
fn segment_meets_box(a: (f64, f64), b: (f64, f64), left: f64, top: f64, right: f64, bottom: f64) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut enter, mut leave) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - left), (dx, right - a.0), (-dy, a.1 - top), (dy, bottom - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
            continue;
        }
        let t = q / p;
        if p < 0.0 {
            if t > leave {
                return false;
            }
            enter = enter.max(t);
        } else {
            if t < enter {
                return false;
            }
            leave = leave.min(t);
        }
    }
    true
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// How far `p` is from the segment `a`–`b`.
pub fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length2 = dx * dx + dy * dy;
    if length2 == 0.0 {
        return distance(p, a);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length2).clamp(0.0, 1.0);
    distance(p, (a.0 + t * dx, a.1 + t * dy))
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    /// A box takes a line it crosses and leaves one whose bounding box it
    /// only shares a corner of; a rectangle counts as soon as they overlap.
    #[test]
    fn a_box_takes_what_it_touches() {
        let diagonal = Projected::new(Kind::Line, (0.0, 0.0), (100.0, 100.0));
        assert!(diagonal.touches((40.0, 40.0, 20.0, 20.0)));
        assert!(diagonal.touches((90.0, 50.0, 30.0, 60.0)));
        assert!(!diagonal.touches((60.0, 0.0, 30.0, 30.0)));
        assert!(!diagonal.touches((120.0, 120.0, 10.0, 10.0)));
        let flat = Projected::new(Kind::Line, (10.0, 50.0), (90.0, 50.0));
        assert!(flat.touches((0.0, 40.0, 20.0, 20.0)));
        assert!(!flat.touches((0.0, 60.0, 200.0, 20.0)));
        let rect = Projected::new(Kind::Rect, (10.0, 10.0), (50.0, 50.0));
        assert!(rect.touches((45.0, 45.0, 20.0, 20.0)));
        assert!(rect.touches((20.0, 20.0, 5.0, 5.0)));
        assert!(!rect.touches((51.0, 0.0, 20.0, 20.0)));
    }

    fn line() -> Projected {
        Projected::new(Kind::Line, (100.0, 100.0), (300.0, 200.0))
    }

    fn rect() -> Projected {
        Projected::new(Kind::Rect, (300.0, 200.0), (100.0, 100.0))
    }

    #[test]
    fn an_anchor_is_picked_before_the_body_under_it() {
        assert_eq!(line().hit(102.0, 101.0), Some(Grip::From));
        assert_eq!(line().hit(297.0, 203.0), Some(Grip::To));
        assert_eq!(rect().hit(101.0, 101.0), Some(Grip::To));
    }

    /// A rectangle has four corners to take hold of, and a line only its
    /// two ends.
    #[test]
    fn a_box_has_four_corners_and_a_line_two_ends() {
        assert_eq!(rect().hit(300.0, 100.0), Some(Grip::FromTo));
        assert_eq!(rect().hit(100.0, 200.0), Some(Grip::ToFrom));
        assert_eq!(line().grip(Grip::FromTo), None);
        let mut drawing = Drawing::new(Kind::Rect, Anchor::new(10, 5.0), Anchor::new(20, 1.0));
        drawing.move_grip(Grip::FromTo, Anchor::new(12, 0.5));
        assert_eq!((drawing.from, drawing.to), (Anchor::new(12, 5.0), Anchor::new(20, 0.5)));
        drawing.move_grip(Grip::ToFrom, Anchor::new(25, 6.0));
        assert_eq!((drawing.from, drawing.to), (Anchor::new(12, 6.0), Anchor::new(25, 0.5)));
    }

    #[test]
    fn a_line_is_picked_near_it_and_not_away_from_it() {
        // The midpoint, and a few pixels off it.
        assert_eq!(line().hit(200.0, 150.0), Some(Grip::Body));
        assert_eq!(line().hit(200.0, 154.0), Some(Grip::Body));
        assert_eq!(line().hit(200.0, 170.0), None);
        // Beyond either end is not on the line.
        assert_eq!(line().hit(60.0, 80.0), None);
    }

    #[test]
    fn a_box_is_picked_anywhere_inside_it_whichever_way_it_was_drawn() {
        assert_eq!(rect().hit(200.0, 150.0), Some(Grip::Body));
        assert_eq!(rect().hit(150.0, 120.0), Some(Grip::Body));
        assert_eq!(rect().hit(50.0, 150.0), None);
        assert_eq!(rect().bounds(), (100.0, 100.0, 200.0, 100.0));
    }

    #[test]
    fn a_drawing_round_trips_through_json_and_fills_in_what_an_old_one_lacks() {
        let mut drawing = Drawing::new(Kind::Rect, Anchor::new(1_700_000_000, 101.5), Anchor::new(1_700_086_400, 99.0));
        drawing.follow(4);
        drawing.scope = Scope::Local;
        let json = serde_json::to_string(&drawing).unwrap();
        assert!(json.contains("\"scope\":\"local\""), "{json}");
        assert_eq!(serde_json::from_str::<Drawing>(&json).unwrap(), drawing);

        let bare = r#"{"kind":"line","from":{"ts":1,"price":2.0},"to":{"ts":3,"price":4.0}}"#;
        let old: Drawing = serde_json::from_str(bare).unwrap();
        assert_eq!(old.config, Some(1));
        assert_eq!(old.style, None);
        assert_eq!(old.scope, Scope::Shared);
        assert_eq!(old.id, 0);
    }

    #[test]
    fn shifting_moves_both_anchors_together() {
        let mut drawing = Drawing::new(Kind::Line, Anchor::new(10, 1.0), Anchor::new(20, 2.0));
        drawing.shift(5, 0.5);
        assert_eq!((drawing.from, drawing.to), (Anchor::new(15, 1.5), Anchor::new(25, 2.5)));
        *drawing.anchor_mut(Grip::To).unwrap() = Anchor::new(30, 3.0);
        assert_eq!(drawing.to, Anchor::new(30, 3.0));
        assert!(drawing.anchor_mut(Grip::Body).is_none());
    }

    /// A drawing follows its configuration until a property is set by
    /// hand, and then keeps its own look whatever the configuration does.
    #[test]
    fn a_drawing_follows_its_configuration_until_edited() {
        let mut configs = Configurations::default();
        let mut drawing = Drawing::new(Kind::Line, Anchor::new(1, 1.0), Anchor::new(2, 2.0));
        drawing.follow(4);
        assert_eq!(drawing.style(&configs).colour, Paint::preset(Preset::Amber));

        configs.set(Kind::Line, 4, Style { width: 4.0, ..Style::line(Preset::Teal) });
        assert_eq!(drawing.style(&configs).colour, Paint::preset(Preset::Teal));
        assert_eq!(drawing.style(&configs).width, 4.0);
        assert!(!configs.is_default(Kind::Line, 4));

        drawing.edit_style(&configs, |s| s.arrow = Arrow::End);
        assert_eq!(drawing.config, None);
        configs.reset(Kind::Line);
        assert!(configs.is_default(Kind::Line, 4));
        let own = drawing.style(&configs);
        assert_eq!((own.colour.clone(), own.width, own.arrow), (Paint::preset(Preset::Teal), 4.0, Arrow::End));
    }

    #[test]
    fn the_default_configurations_are_the_nine_presets_in_order() {
        let configs = Configurations::default();
        for (n, preset) in Preset::ALL.into_iter().enumerate() {
            let n = n as u8 + 1;
            assert_eq!(configs.of(Kind::Line, n).colour, Paint::preset(preset));
            assert_eq!(configs.of(Kind::Rect, n).fill, Paint::preset(preset));
            assert_eq!(configs.of(Kind::Rect, n).alpha, FILL_ALPHA);
            assert_eq!(configs.of(Kind::Line, n).arrow, Arrow::None);
            assert_eq!(configs.of(Kind::Line, n).width, DEFAULT_WIDTH);
        }
        assert_eq!(configs.of(Kind::Line, 1).colour, Paint::preset(Preset::Up));
        assert_eq!(configs.of(Kind::Rect, 2).fill, Paint::preset(Preset::Down));
        // Out of range is the first, never a panic.
        assert_eq!(configs.of(Kind::Rect, 0), configs.of(Kind::Rect, 1));
        assert_eq!(configs.of(Kind::Rect, 40), configs.of(Kind::Rect, 9));
    }

    /// Two scopes, and the words every old one was written down as still
    /// read: a drawing somebody meant to share comes back shared rather
    /// than quietly becoming private to whichever chart opens first.
    #[test]
    fn a_scope_is_spelled_the_way_it_is_written_down() {
        for scope in Scope::all() {
            assert_eq!(Scope::from_key(scope.key()), Some(scope));
            let json = serde_json::to_string(&scope).unwrap();
            assert_eq!(serde_json::from_str::<Scope>(&json).unwrap(), scope);
        }
        // What the groups left behind.
        assert_eq!(Scope::from_key("global"), Some(Scope::Shared));
        assert_eq!(Scope::from_key("group-3"), Some(Scope::Shared));
        assert_eq!(Scope::from_key("group-nonsense"), Some(Scope::Shared));
        assert_eq!(Scope::from_key("LOCAL"), Some(Scope::Local));
        assert_eq!(Scope::from_key("whatever"), None);
        // And a drawing written down with one of them reads back shared.
        let old = r#"{"kind":"line","from":{"ts":1,"price":2.0},"to":{"ts":3,"price":4.0},"scope":"group-7"}"#;
        assert_eq!(serde_json::from_str::<Drawing>(old).unwrap().scope, Scope::Shared);
    }

    /// The switch it replaced reads back as what it did: on showed every
    /// chart's, off none; and each choice writes its key.
    #[test]
    fn showing_drawings_reads_from_the_switch_it_replaced() {
        assert_eq!(ShowDrawings::from_switch(true), ShowDrawings::All);
        assert_eq!(ShowDrawings::from_switch(false), ShowDrawings::Hide);
        assert_eq!(ShowDrawings::default(), ShowDrawings::All);
        for shows in ShowDrawings::ALL {
            assert_eq!(ShowDrawings::from_key(shows.key()), Some(shows));
            assert_eq!(serde_json::to_string(&shows).unwrap(), format!("\"{}\"", shows.key()));
        }
        assert_eq!(ShowDrawings::ALL.map(ShowDrawings::label), ["Hide", "This chartbook", "All chartbooks"]);
    }

    /// A chart not shown other charts' drawings keeps the ones it sent
    /// itself and its local ones; a drawing with no origin, from before
    /// charts had names, is nobody's and goes with the others. Shown
    /// everything, it sees everything, in painting order.
    #[test]
    fn a_chart_sees_its_own_drawings_whatever_it_is_shown_of_others() {
        let at = |id: i64, origin: Option<&str>| {
            let mut d = Drawing::new(Kind::Line, Anchor::new(1, 1.0), Anchor::new(2, 2.0));
            d.id = id;
            d.origin = origin.map(str::to_string);
            d
        };
        let shared = vec![at(1, Some("mine")), at(2, Some("theirs")), at(3, None)];
        let mut local = at(-1, Some("mine"));
        local.scope = Scope::Local;
        let ids = |seen: Vec<Drawing>| seen.iter().map(|d| d.id).collect::<Vec<_>>();
        let book = ["mine".to_string(), "beside".to_string()];
        let shared = [shared, vec![at(4, Some("beside"))]].concat();
        assert_eq!(ids(seen_by(&shared, &[local.clone()], "mine", ShowDrawings::Hide, &book)), vec![1, -1]);
        assert_eq!(ids(seen_by(&shared, &[local.clone()], "mine", ShowDrawings::Chartbook, &book)), vec![1, -1, 4]);
        assert_eq!(ids(seen_by(&shared, &[local.clone()], "mine", ShowDrawings::All, &book)), vec![1, -1, 2, 3, 4]);
        // A chart with no name yet claims nothing, even the drawings that
        // have none either.
        assert_eq!(ids(seen_by(&shared, &[], "", ShowDrawings::Hide, &[])), Vec::<i64>::new());
        // And an old drawing with no origin still reads.
        let old = r#"{"kind":"horizontal","from":{"ts":1,"price":2.0},"to":{"ts":3,"price":2.0}}"#;
        assert_eq!(serde_json::from_str::<Drawing>(old).unwrap().origin, None);
    }

    /// A line's label is placed against the part of it on screen: one that
    /// runs off both sides centres its words on the plot, one wholly on
    /// screen keeps its own box, and one wholly off it keeps that too.
    #[test]
    fn a_line_s_label_is_placed_against_the_part_of_it_on_screen() {
        // A level from far left of the plot to far right of it.
        let wide = Projected::new(Kind::Horizontal, (-5000.0, 100.0), (9000.0, 100.0));
        assert_eq!(wide.label_bounds(50.0, 850.0), (50.0, 100.0, 800.0, 0.0));
        let (x, _) = text_origin(Kind::Horizontal, wide.label_bounds(50.0, 850.0), (80.0, 16.0), Place::Center);
        assert_eq!(x, 410.0, "centred on the plot");
        // Its whole box would have put the words thousands of pixels away.
        let (far, _) = text_origin(Kind::Horizontal, wide.bounds(), (80.0, 16.0), Place::Center);
        assert!(far > 850.0);
        // A sloped line cut at both edges, its heights where it is cut.
        let slope = Projected::new(Kind::Line, (0.0, 0.0), (1000.0, 1000.0));
        assert_eq!(slope.label_bounds(100.0, 400.0), (100.0, 100.0, 300.0, 300.0));
        // Wholly on screen, and wholly off it: the box it always had.
        let inside = Projected::new(Kind::Line, (200.0, 50.0), (300.0, 80.0));
        assert_eq!(inside.label_bounds(50.0, 850.0), inside.bounds());
        let off = Projected::new(Kind::Line, (-900.0, 50.0), (-300.0, 80.0));
        assert_eq!(off.label_bounds(50.0, 850.0), off.bounds());
        // A zig-zag's box is round the parts of its legs on screen.
        let path = Projected::through(Kind::Zigzag, vec![(-100.0, 0.0), (100.0, 200.0), (1000.0, 50.0)]);
        let (left, top, _, height) = path.label_bounds(0.0, 500.0);
        assert_eq!((left, top), (0.0, 100.0));
        assert!(height > 0.0);
        // A box is a box: placed against all of it, as ever.
        let rect = Projected::new(Kind::Rect, (-500.0, 0.0), (500.0, 100.0));
        assert_eq!(rect.label_bounds(0.0, 200.0), rect.bounds());
    }

    #[test]
    fn paint_is_spelled_the_way_it_is_typed() {
        assert_eq!(Paint::parse("amber"), Some(Paint::preset(Preset::Amber)));
        assert_eq!(Paint::parse("#FFaa00"), Some(Paint::fixed("#ffaa00")));
        assert_eq!(Paint::parse("#fa0"), None);
        assert_eq!(Paint::parse("red"), None);
        assert_eq!(Paint::preset(Preset::Ink).spell(), "ink");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every drawing configuration stored before its colours carried an
    /// opacity reads back with none set, drawn at its kind's own strength
    /// as before; one nobody changed writes none, and one set comes back.
    #[test]
    fn a_style_stored_before_its_colours_had_an_opacity_reads_as_it_was_drawn() {
        for kind in Kind::ALL {
            let fresh = Style::of(kind, Preset::Blue);
            let written = serde_json::to_string(&fresh).unwrap();
            for key in ["colour_alpha", "line_alpha"] {
                assert!(!written.contains(&format!("\"{key}\"")), "{kind:?} wrote {key}: {written}");
            }
            let read: Style = serde_json::from_str(&written).unwrap();
            assert_eq!(read, fresh, "{kind:?}");
            let designed = match kind {
                Kind::Rect | Kind::Ellipse => BORDER_ALPHA,
                Kind::Fib => FIB_ALPHA,
                Kind::RiskReward => RISK_REWARD_LINE_ALPHA,
                _ => 1.0,
            };
            assert_eq!(read.colour_strength(kind), designed, "{kind:?}");
            assert_eq!(read.text.strength(), 1.0, "{kind:?}");
            assert!((read.fib_trend_strength() - FIB_TREND_ALPHA).abs() < 1e-9, "{kind:?}");
            for level in &read.fib.levels {
                assert_eq!(read.level_strength(level), FIB_ALPHA, "{kind:?}: a level as the retracement's");
            }
        }
        let mut set = Style::of(Kind::Vwap, Preset::Blue);
        set.colour_alpha = Some(0.5);
        set.text.alpha = Some(0.25);
        set.vwap.bands[1].line_alpha = Some(0.4);
        set.fib.levels[2].alpha = Some(0.1);
        let read: Style = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!(read.colour_strength(Kind::Vwap), 0.5);
        assert_eq!(read.text.strength(), 0.25);
        assert_eq!(read.vwap.bands[1].edge_alpha(), 0.4);
        assert_eq!(read.vwap.bands[0].edge_alpha(), 1.0);
        assert_eq!(read.level_strength(&read.fib.levels[2]), 0.1);
    }

    /// A profile drawing, a volume profile study and a market profile
    /// stored before each part's transparency could be set read back with
    /// none set apart, so each is drawn as it was; and one nobody changed is
    /// still stored without them.
    #[test]
    fn a_profile_stored_before_its_parts_had_transparencies_reads_as_it_was() {
        use crate::indicators::{Indicator, Params};
        let written = serde_json::to_string(&ProfileLook::default()).unwrap();
        assert!(!written.contains("_alpha"), "{written}");
        // What was written before: the same keys, none of them a part's.
        let look: ProfileLook = serde_json::from_str(&written).expect("an old look");
        let parts = [look.value_area_alpha, look.outside_alpha, look.outline_alpha, look.poc_alpha];
        assert_eq!(parts, [None; 4]);

        let study = r#"{"id": 1, "kind": "volume_profile", "color": null, "visible": true,
            "params": {"kind": "volume_profile", "reset": "session", "rows": null, "value_area": 0.7,
                       "poc_color": null, "alpha": 0.5}}"#;
        let indicator: Indicator = serde_json::from_str(study).expect("an old study");
        let Params::VolumeProfile { value_area_alpha, outside_alpha, outline_alpha, poc_alpha, alpha, .. } = indicator.params
        else {
            panic!("a volume profile")
        };
        assert_eq!([value_area_alpha, outside_alpha, outline_alpha, poc_alpha], [None; 4]);
        assert_eq!(alpha, 0.5);

        let market = r#"{"id": 2, "kind": "market_profile", "color": null, "visible": true,
            "params": {"kind": "market_profile", "reset": "session"}}"#;
        let indicator: Indicator = serde_json::from_str(market).expect("a market profile");
        let Params::MarketProfile { alpha, value_area_alpha, outside_alpha, poc_alpha, last_only, .. } = &indicator.params
        else {
            panic!("a market profile")
        };
        assert_eq!([*alpha, *value_area_alpha, *outside_alpha, *poc_alpha], [None; 4]);
        assert!(!last_only);
        let written = serde_json::to_string(&indicator).unwrap();
        assert!(!written.contains("alpha") && !written.contains("last_only"), "{written}");
    }

    /// A profile drawing stored before its rows and its point of control
    /// could be set reads back automatic, with the point of control drawn,
    /// and a look nobody changed is still stored without either.
    #[test]
    fn a_profile_stored_before_rows_and_the_point_of_control_reads_as_it_was() {
        let mut old = serde_json::to_value(ProfileLook {
            value_area: 0.6,
            ..ProfileLook::default()
        })
        .unwrap();
        let fields = old.as_object_mut().expect("an object");
        fields.remove("rows");
        fields.remove("show_poc");
        let look: ProfileLook = serde_json::from_value(old).expect("an old profile look");
        assert_eq!(look.rows, None);
        assert!(look.show_poc);
        assert_eq!(
            look,
            ProfileLook {
                value_area: 0.6,
                ..ProfileLook::default()
            }
        );
        let stored = serde_json::to_string(&ProfileLook::default()).expect("stored");
        assert!(!stored.contains("show_poc"), "{stored}");
        let hidden = ProfileLook {
            show_poc: false,
            rows: Some(120),
            ..ProfileLook::default()
        };
        let back: ProfileLook =
            serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
        assert_eq!(back, hidden);
    }

    /// A profile drawing stored before it could measure a delta or be
    /// drawn narrower than its span reads back a total over the whole span,
    /// as it was drawn, and one nobody changed is stored without any of the
    /// three; a delta, its colouring and its width come back as they went.
    #[test]
    fn a_profile_stored_before_its_method_and_width_reads_as_a_total_over_its_span() {
        let stored = serde_json::to_string(&ProfileLook::default()).expect("stored");
        for field in ["method", "colouring", "width"] {
            assert!(!stored.contains(&format!("\"{field}\"")), "{stored}");
        }
        let look: ProfileLook = serde_json::from_str(&stored).expect("an old profile look");
        assert_eq!(look.method, ProfileMethod::Total);
        assert_eq!(look.colouring, None);
        assert_eq!(look.drawn_width(), 1.0);

        let delta = ProfileLook {
            method: ProfileMethod::Delta,
            colouring: Some(crate::colouring::Colouring::Scheme(crate::theme::BarColouring::Soft)),
            width: 0.4,
            ..ProfileLook::default()
        };
        let back: ProfileLook = serde_json::from_str(&serde_json::to_string(&delta).unwrap()).unwrap();
        assert_eq!(back, delta);
    }
    use crate::omarchy;
    use crate::theme::builtin_themes;
    use std::collections::HashMap;
    use std::path::Path;

    /// Every theme the app can wear: the Omarchy fixtures through the same
    /// derivation the app runs, and the built-ins.
    pub(super) fn every_theme() -> Vec<Theme> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/omarchy");
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("fixtures directory") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            let text = std::fs::read_to_string(&path).expect("read fixture");
            let keys: HashMap<String, String> = omarchy::parse(&text);
            out.push(omarchy::derive(&keys, &name));
        }
        out.extend(builtin_themes());
        assert!(out.len() >= 26, "the fixtures went missing");
        out
    }

    #[test]
    fn up_and_down_are_the_candles_to_the_byte() {
        for theme in every_theme() {
            let bars = theme_bars(&theme);
            assert_eq!(colour(&theme, Preset::Up), bars.up, "{}", theme.name);
            assert_eq!(colour(&theme, Preset::Down), bars.down, "{}", theme.name);
        }
    }

    /// Two presets that look alike are two drawings the user cannot tell
    /// apart, and a preset that looks like a candle reads as price action.
    #[test]
    fn no_two_presets_look_alike_and_none_looks_like_a_candle() {
        for theme in every_theme() {
            let palette = palette(&theme);
            for (i, (a, hex_a)) in palette.iter().enumerate() {
                for (b, hex_b) in &palette[i + 1..] {
                    let d = delta_e(hex_a, hex_b);
                    assert!(
                        d >= MIN_SEPARATION,
                        "{}: {} {hex_a} reads as {} {hex_b} ({d:.3})",
                        theme.name,
                        a.name(),
                        b.name()
                    );
                }
            }
        }
    }

    #[test]
    fn every_preset_can_be_seen_on_its_chart() {
        for theme in every_theme() {
            for (preset, hex) in palette(&theme) {
                let floor = if preset.is_direction() {
                    3.0
                } else {
                    PALETTE_CONTRAST
                };
                let ratio = contrast_ratio(&hex, &theme.ui.background);
                assert!(
                    ratio >= floor,
                    "{}: {} {hex} is {ratio:.2}:1",
                    theme.name,
                    preset.name()
                );
            }
        }
    }

    /// Most presets reach the drawing floor; the ones that do not took the
    /// faithful tier on purpose, and there are few of them.
    #[test]
    fn nearly_every_colour_preset_reaches_the_drawing_floor() {
        let mut quiet = Vec::new();
        for theme in every_theme() {
            for (preset, hex) in palette(&theme) {
                if !preset.is_direction()
                    && contrast_ratio(&hex, &theme.ui.background) < DRAWING_CONTRAST.floor
                {
                    quiet.push(format!("{} {}", theme.name, preset.name()));
                }
            }
        }
        assert!(
            quiet.len() <= 3,
            "too many presets below {}:1: {quiet:?}",
            DRAWING_CONTRAST.floor
        );
    }

    #[test]
    fn no_colour_preset_can_be_mistaken_for_the_furniture() {
        for theme in every_theme() {
            let ui = &theme.ui;
            let crosshair = mix(&ui.crosshair, &ui.background, 1.0 - CROSSHAIR_ALPHA);
            for (preset, hex) in palette(&theme) {
                if preset.is_direction() {
                    continue;
                }
                for (what, f) in [
                    ("grid", &ui.grid),
                    ("axis", &ui.axis),
                    ("crosshair", &crosshair),
                ] {
                    let d = delta_e(&hex, f);
                    assert!(
                        d >= MIN_FROM_FURNITURE,
                        "{}: {} {hex} sits on the {what} ({d:.3})",
                        theme.name,
                        preset.name()
                    );
                }
            }
        }
    }

    /// A preset keeps the hue the name promises: a drawing saved as Amber is
    /// amber on every theme, which is the whole point of storing a role.
    #[test]
    fn a_placed_preset_keeps_its_swatch_hue() {
        for theme in every_theme() {
            for (preset, hex) in palette(&theme) {
                let Some(name) = preset.swatch() else {
                    continue;
                };
                let swatch = theme.swatch(name).unwrap();
                let (a, b) = (Oklch::of(&hex).unwrap(), Oklch::of(&swatch.hex).unwrap());
                if a.c > 0.01 && b.c > 0.01 {
                    let gap = crate::theme::hue_gap(a.h, b.h);
                    assert!(
                        gap < 2.0,
                        "{}: {} turned from {} to {hex} ({gap:.1}°)",
                        theme.name,
                        preset.name(),
                        swatch.hex
                    );
                }
            }
        }
    }

    #[test]
    fn ink_is_a_neutral() {
        for theme in every_theme() {
            let ink = Oklch::of(&colour(&theme, Preset::Ink)).unwrap();
            assert!(
                ink.c <= INK_CHROMA + 0.005,
                "{}: ink has a hue ({:.3})",
                theme.name,
                ink.c
            );
        }
    }

    /// The fill goes over the candles, and they must still read through it:
    /// up from down, on every theme.
    #[test]
    fn candles_still_read_through_a_fill() {
        for theme in every_theme() {
            let bars = theme_bars(&theme);
            for (preset, hex) in palette(&theme) {
                let up = fill_over(&hex, &bars.up);
                let down = fill_over(&hex, &bars.down);
                let d = delta_e(&up, &down);
                assert!(
                    d >= 0.06,
                    "{}: under a {} fill up and down read as one ({d:.3})",
                    theme.name,
                    preset.name()
                );
            }
        }
    }

    /// The fill is felt and the border is an edge: neither fainter than the
    /// chart's own grid, neither louder than its axis.
    #[test]
    fn a_fill_is_felt_and_a_border_is_an_edge() {
        for theme in every_theme() {
            let bg = &theme.ui.background;
            for (preset, hex) in palette(&theme) {
                let fill = contrast_ratio(&fill_over(&hex, bg), bg);
                assert!(
                    (1.08..=2.2).contains(&fill),
                    "{}: {} fill is {fill:.2}:1",
                    theme.name,
                    preset.name()
                );
                let border = contrast_ratio(&border_over(&hex, bg), bg);
                assert!(
                    border >= 1.35,
                    "{}: {} border is {border:.2}:1",
                    theme.name,
                    preset.name()
                );
                let step = delta_e(&border_over(&hex, bg), &fill_over(&hex, bg));
                assert!(
                    step >= 0.06,
                    "{}: {} border is not a step up from its fill ({step:.3})",
                    theme.name,
                    preset.name()
                );
            }
        }
    }

    #[test]
    fn presets_round_trip_through_serde() {
        for preset in Preset::ALL {
            let json = serde_json::to_string(&preset).unwrap();
            assert_eq!(serde_json::from_str::<Preset>(&json).unwrap(), preset);
        }
        assert_eq!(serde_json::to_string(&Preset::Ink).unwrap(), "\"ink\"");
    }
}

#[cfg(test)]
mod ellipse_tests {
    use super::*;

    fn ellipse(from: (f64, f64), to: (f64, f64)) -> Projected {
        Projected::new(Kind::Ellipse, from, to)
    }

    /// The point of reaching for an ellipse over a box is that its corners
    /// are not part of it: a click in one belongs to whatever is underneath.
    #[test]
    fn an_ellipse_is_picked_on_the_curve_and_not_in_the_corners() {
        let oval = ellipse((0.0, 0.0), (200.0, 100.0));
        assert_eq!(oval.hit(100.0, 50.0), Some(Grip::Body), "the middle missed");
        // The ends of the two axes are where the edge grips sit, so they
        // answer as those rather than as the shape.
        assert_eq!(oval.hit(4.0, 50.0), Some(Grip::Left));
        assert_eq!(oval.hit(100.0, 4.0), Some(Grip::Top));
        // The curve between them is the shape.
        let quarter = std::f64::consts::FRAC_1_SQRT_2;
        let on_curve = (100.0 + 100.0 * quarter, 50.0 - 50.0 * quarter);
        assert_eq!(oval.hit(on_curve.0, on_curve.1), Some(Grip::Body), "the curve missed");
        // The bounding box's corners, which are well outside the curve.
        for corner in [(0.0, 0.0), (200.0, 0.0), (0.0, 100.0), (200.0, 100.0)] {
            // The corners are also where two grips sit, and a grip is a hit.
            // Step a little inside the box and away from both.
            let (x, y) = (
                corner.0 + if corner.0 == 0.0 { 14.0 } else { -14.0 },
                corner.1 + if corner.1 == 0.0 { 9.0 } else { -9.0 },
            );
            assert_eq!(oval.hit(x, y), None, "the corner at {corner:?} was taken");
        }
    }

    /// An ellipse is dragged by the corners of the box it is drawn in, the
    /// same four a box has, which is what lets it be shaped freely.
    #[test]
    fn an_ellipse_wears_a_box_s_four_grips() {
        let drawing = Drawing::new(Kind::Ellipse, Anchor::new(0, 1.0), Anchor::new(10, 2.0));
        assert_eq!(drawing.grips(), Drawing::new(Kind::Rect, Anchor::new(0, 1.0), Anchor::new(10, 2.0)).grips());
        let oval = ellipse((0.0, 0.0), (200.0, 100.0));
        assert_eq!(oval.grip(Grip::FromTo), Some((0.0, 100.0)));
        assert_eq!(oval.grip(Grip::ToFrom), Some((200.0, 0.0)));
    }

    /// Drawn backwards — the hand went right to left — and it is the same
    /// ellipse.
    #[test]
    fn an_ellipse_is_the_same_drawn_either_way() {
        let forward = ellipse((0.0, 0.0), (200.0, 100.0));
        let backward = ellipse((200.0, 100.0), (0.0, 0.0));
        assert_eq!(forward.bounds(), backward.bounds());
        assert_eq!(backward.hit(100.0, 50.0), Some(Grip::Body));
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;

    fn words(text: &str) -> Text {
        Text::plain(text)
    }

    /// Runs that share a style are one run, and empty runs are not runs at
    /// all: editing must not grow the spans without changing the text.
    #[test]
    fn tidying_runs_neighbours_together_and_drops_the_empty() {
        let text = Text {
            spans: vec![
                Span::plain("Held "),
                Span::plain(""),
                Span::plain("at "),
                Span { text: "192".into(), bold: true, italic: false },
                Span { text: "".into(), bold: true, italic: false },
            ],
            at: Place::Center,
        }
        .tidied();
        assert_eq!(text.spans.len(), 2, "{:?}", text.spans);
        assert_eq!(text.spans[0], Span::plain("Held at "));
        assert_eq!(text.plain_text(), "Held at 192");
    }

    /// A figure with nothing typed into it has nothing to draw, which is not
    /// the same as having an empty line.
    #[test]
    fn text_is_empty_until_something_is_typed() {
        assert!(Text::default().is_empty());
        assert!(words("").is_empty());
        assert!(!words(" ").is_empty(), "a space is something");
    }

    /// The text never rides on a configuration: two drawings following the
    /// same number say different things.
    #[test]
    fn what_a_drawing_says_is_not_part_of_its_configuration() {
        let configs = Configurations::default();
        let mut a = Drawing::new(Kind::Rect, Anchor::new(0, 1.0), Anchor::new(10, 2.0));
        let mut b = a.clone();
        a.set_text(words("support"));
        b.set_text(words("resistance"));
        assert_eq!(a.config, Some(1), "saying something took the drawing off its configuration");
        assert_eq!(a.style(&configs), b.style(&configs));
        assert_ne!(a.text, b.text);
    }

    /// A word has no grips: its size is its font size, and a grip on its
    /// corner would promise a stretch that is not on offer.
    #[test]
    fn a_text_drawing_has_nothing_to_drag_but_itself() {
        let drawing = Drawing::text_at(Anchor::new(0, 1.0));
        assert!(drawing.grips().is_empty());
        let projected = Projected::new(Kind::Text, (50.0, 50.0), (50.0, 50.0));
        assert_eq!(projected.grip(Grip::From), None);
        // And nothing to hit until the words have been measured.
        assert_eq!(projected.hit(50.0, 50.0), None);
        let measured = projected.with_words((50.0, 50.0, 60.0, 16.0));
        assert_eq!(measured.hit(60.0, 55.0), Some(Grip::Body));
        assert_eq!(measured.hit(200.0, 55.0), None);
    }

    /// Both anchors follow, whichever is moved, so the box a word is hit on
    /// never depends on which grip was dragged last.
    #[test]
    fn moving_a_word_moves_both_its_anchors() {
        let mut drawing = Drawing::text_at(Anchor::new(100, 5.0));
        drawing.move_grip(Grip::To, Anchor::new(200, 9.0));
        assert_eq!(drawing.from, drawing.to);
        assert_eq!(drawing.from, Anchor::new(200, 9.0));
    }

    /// The nine places, in a box: each lands the block against the edges its
    /// name says, inside the figure.
    #[test]
    fn the_nine_places_put_a_block_where_they_say() {
        let bounds = (0.0, 0.0, 200.0, 100.0);
        let block = (40.0, 20.0);
        let at = |place| text_origin(Kind::Rect, bounds, block, place);
        assert_eq!(at(Place::TopLeft), (TEXT_INSET, TEXT_INSET));
        let (x, y) = at(Place::Center);
        assert!((x - 80.0).abs() < 0.01 && (y - 40.0).abs() < 0.01, "centre landed at {x},{y}");
        let (x, y) = at(Place::BottomRight);
        assert!(
            (x - (200.0 - TEXT_INSET - 40.0)).abs() < 0.01
                && (y - (100.0 - TEXT_INSET - 20.0)).abs() < 0.01,
            "bottom right landed at {x},{y}"
        );
        // Top is centred across and against the top; left is centred down
        // and against the left.
        assert_eq!(at(Place::Top).1, TEXT_INSET);
        assert_eq!(at(Place::Left).0, TEXT_INSET);
        assert!((at(Place::Top).0 - 80.0).abs() < 0.01);
    }

    /// A label in the corner of an ellipse goes under the curve, not into
    /// the corner of the box the curve is drawn in — which is outside it.
    #[test]
    fn an_ellipse_keeps_its_corner_labels_under_the_curve() {
        let bounds = (0.0, 0.0, 200.0, 100.0);
        let block = (30.0, 14.0);
        let in_box = text_origin(Kind::Rect, bounds, block, Place::TopLeft);
        let in_oval = text_origin(Kind::Ellipse, bounds, block, Place::TopLeft);
        assert!(in_oval.0 > in_box.0 && in_oval.1 > in_box.1, "{in_oval:?} was not pulled in from {in_box:?}");
        // And the block's own corner is inside the ellipse.
        let corner = (in_oval.0, in_oval.1);
        assert!(
            inside_ellipse(corner, bounds, 0.0),
            "the label's corner at {corner:?} fell outside the curve"
        );
        // The centre is in the ellipse by definition, so it uses the whole
        // box and lands where a box would put it.
        assert_eq!(
            text_origin(Kind::Ellipse, bounds, block, Place::Center),
            text_origin(Kind::Rect, bounds, block, Place::Center)
        );
    }

    /// A label on a line goes clear of the stroke: a note written across a
    /// trendline hides the trendline.
    #[test]
    fn a_label_on_a_line_sits_off_the_line() {
        // A flat line: its box has no height at all.
        let bounds = (0.0, 50.0, 200.0, 0.0);
        let block = (40.0, 20.0);
        let (_, y) = text_origin(Kind::Line, bounds, block, Place::Center);
        assert!(y + block.1 <= 50.0, "the label at {y} crossed the line at 50");
        let (_, below) = text_origin(Kind::Line, bounds, block, Place::Bottom);
        assert!(below >= 50.0, "the bottom label at {below} crossed the line at 50");
    }

    /// A word hangs from its anchor by the top-left corner: typing on a
    /// chart grows right and down from where the caret was.
    #[test]
    fn a_word_hangs_from_the_caret() {
        let bounds = (120.0, 80.0, 0.0, 0.0);
        for place in Place::ALL {
            assert_eq!(text_origin(Kind::Text, bounds, (50.0, 16.0), place), (120.0, 80.0));
        }
    }

    /// Text is held higher than a line is, and against what it actually
    /// lands on: inside a filled box that is the composited fill, not the
    /// chart's background.
    #[test]
    fn a_label_is_held_to_the_ground_it_lands_on() {
        let theme = crate::theme::builtin_themes()[0].clone();
        let mut style = Style::rect(Preset::Amber);
        let on_fill = text_ground(Kind::Rect, &style, &theme);
        assert_ne!(on_fill, theme.ui.background, "a filled box read as bare background");
        // With nothing shown of the fill there is nothing but the background.
        style.alpha = 0.0;
        assert_eq!(text_ground(Kind::Rect, &style, &theme), theme.ui.background);
        // And a line has no inside at all.
        assert_eq!(
            text_ground(Kind::Line, &Style::line(Preset::Amber), &theme),
            theme.ui.background
        );
    }

    /// Every preset's text clears the floor on every shipped theme, over the
    /// ground it is actually drawn on — which is the whole promise of the
    /// text band.
    #[test]
    fn every_preset_s_text_is_readable_on_every_theme() {
        for theme in super::tests::every_theme() {
            for kind in Kind::ALL {
                for preset in Preset::ALL {
                    let style = Style::of(kind, preset);
                    let ground = text_ground(kind, &style, &theme);
                    let ink = text_colour(&style.text.colour, &theme, &ground);
                    let ratio = contrast_ratio(&ink, &ground);
                    assert!(
                        ratio >= TEXT_CONTRAST.floor - 0.01,
                        "{} {} text is {ratio:.2}:1 on {}",
                        kind.key(),
                        preset.name(),
                        theme.name
                    );
                }
            }
        }
    }

    fn runs(words: &str) -> Vec<(String, bool, bool)> {
        Text::from_markup(words)
            .spans
            .into_iter()
            .map(|s| (s.text, s.bold, s.italic))
            .collect()
    }

    #[test]
    fn asterisks_say_bold_and_italic() {
        assert_eq!(
            runs("buy **the** dip"),
            vec![
                ("buy ".into(), false, false),
                ("the".into(), true, false),
                (" dip".into(), false, false),
            ]
        );
        assert_eq!(runs("*maybe*"), vec![("maybe".into(), false, true)]);
        assert_eq!(runs("***both***"), vec![("both".into(), true, true)]);
    }

    /// The common reason somebody types an asterisk and means one.
    #[test]
    fn a_lone_asterisk_is_an_asterisk() {
        assert_eq!(runs("up 3*"), vec![("up 3*".into(), false, false)]);
        assert_eq!(runs("2 * 3 = 6"), vec![("2 * 3 = 6".into(), false, false)]);
        assert_eq!(runs(r"a \*star\* here"), vec![("a *star* here".into(), false, false)]);
    }

    /// Nothing here can be malformed, so every string is some text — the
    /// point of reading runs rather than refusing them.
    #[test]
    fn no_string_is_refused() {
        for words in ["", "*", "**", "***", "****", "*a**b", "**a*b", r"\\", r"\", "a*"] {
            let text = Text::from_markup(words);
            assert!(
                text.spans.iter().all(|s| !s.text.is_empty()),
                "{words:?} left an empty run"
            );
        }
    }

    /// What a listing prints, `--text` takes back. Every pair of styles,
    /// including two emphasised runs that touch, which is the case the
    /// asterisks have to be counted carefully for.
    #[test]
    fn marked_up_text_goes_out_and_comes_back() {
        let styles = [(false, false), (true, false), (false, true), (true, true)];
        for first in styles {
            for second in styles {
                if first == second {
                    continue;
                }
                let text = Text {
                    spans: vec![
                        Span { text: "ab".into(), bold: first.0, italic: first.1 },
                        Span { text: "cd".into(), bold: second.0, italic: second.1 },
                    ],
                    at: Place::default(),
                };
                let written = text.markup();
                assert_eq!(
                    Text::from_markup(&written).spans,
                    text.spans,
                    "{written:?} did not come back as it went out"
                );
            }
        }
    }
}

#[cfg(test)]
mod configuration_tests {
    use super::*;

    /// A store written before a kind existed has no list for it, and must
    /// open on that kind's defaults rather than on nothing.
    #[test]
    fn a_kind_the_stored_settings_predate_reads_as_shipped() {
        let json = r#"{"line":[],"rect":[]}"#;
        let configs: Configurations = serde_json::from_str(json).unwrap();
        for n in 1..=CONFIGURATIONS {
            assert_eq!(configs.of(Kind::Ellipse, n), Configurations::default().of(Kind::Ellipse, n));
            assert_eq!(configs.of(Kind::Text, n), Configurations::default().of(Kind::Text, n));
            assert!(configs.is_default(Kind::Text, n));
        }
    }

    /// And a write to such a list lands rather than vanishing into an empty
    /// vector.
    #[test]
    fn writing_a_configuration_of_a_fresh_kind_sticks() {
        let mut configs: Configurations = serde_json::from_str(r#"{"line":[],"rect":[]}"#).unwrap();
        let mut style = Style::text(Preset::Cyan);
        style.text.size = 31.0;
        configs.set(Kind::Text, 4, style.clone());
        assert_eq!(configs.of(Kind::Text, 4), &style);
        assert!(!configs.is_default(Kind::Text, 4));
        // The rest of the nine are still as shipped.
        assert!(configs.is_default(Kind::Text, 5));
        configs.reset(Kind::Text);
        assert!(configs.is_default(Kind::Text, 4));
    }

    /// Nine of every kind, named by the preset of that number, so Alt+4 is
    /// amber whichever tool is in hand. A volume profile has nine of its
    /// own, and a retracement keeps three to eight with neutrals where the
    /// others have Up and Down; a risk/reward's nine are one look at nine
    /// sizes. Their own tests say why.
    #[test]
    fn the_nine_are_the_nine_presets_for_every_kind() {
        let configs = Configurations::default();
        for kind in Kind::ALL {
            assert_eq!(configs.list(kind).len(), CONFIGURATIONS as usize);
            for (at, preset) in Preset::ALL.into_iter().enumerate() {
                if matches!(kind, Kind::Profile | Kind::RiskReward) || (kind == Kind::Fib && !(3..=8).contains(&(at + 1))) {
                    continue;
                }
                assert_eq!(configs.of(kind, at as u8 + 1), &Style::of(kind, preset));
            }
        }
    }

    /// The names a command line uses round-trip, and "circle" is taken for
    /// the ellipse because that is what the tool is called.
    #[test]
    fn every_kind_is_spelled_and_read_back() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_key(kind.key()), Some(kind));
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<Kind>(&json).unwrap(), kind);
        }
        assert_eq!(Kind::from_key("circle"), Some(Kind::Ellipse));
        assert_eq!(Kind::from_key("CIRCLE"), Some(Kind::Ellipse));
        assert_eq!(Kind::from_key("blob"), None);
    }

    /// A drawing written down before text existed reads back with none, and
    /// one with nothing to say does not write the field at all.
    #[test]
    fn a_drawing_without_text_round_trips_without_it() {
        let drawing = Drawing::new(Kind::Rect, Anchor::new(1, 1.0), Anchor::new(2, 2.0));
        let json = serde_json::to_string(&drawing).unwrap();
        assert!(!json.contains("text"), "{json}");
        assert_eq!(serde_json::from_str::<Drawing>(&json).unwrap(), drawing);

        let mut labelled = drawing.clone();
        labelled.set_text(Text { spans: vec![Span { text: "hi".into(), bold: true, italic: false }], at: Place::Top });
        let json = serde_json::to_string(&labelled).unwrap();
        assert_eq!(serde_json::from_str::<Drawing>(&json).unwrap(), labelled);
    }

    /// The places a command line writes round-trip too, British spelling
    /// included.
    #[test]
    fn every_place_is_spelled_and_read_back() {
        for place in Place::ALL {
            assert_eq!(Place::from_key(place.key()), Some(place));
            let json = serde_json::to_string(&place).unwrap();
            assert_eq!(serde_json::from_str::<Place>(&json).unwrap(), place);
        }
        assert_eq!(Place::from_key("centre"), Some(Place::Center));
        assert_eq!(Place::from_key("top_left"), Some(Place::TopLeft));
    }
}

#[cfg(test)]
mod stroke_tests {
    use super::*;

    /// A level stays level, however it is dragged: the whole point of the
    /// kind is that a price read off it is the price.
    #[test]
    fn a_horizontal_line_cannot_be_made_to_slope() {
        let mut level = Drawing::new(Kind::Horizontal, Anchor::new(0, 100.0), Anchor::new(10, 100.0));
        // Pull the right end up and away: it carries the whole line with it.
        level.move_grip(Grip::To, Anchor::new(20, 140.0));
        assert_eq!(level.from.price, level.to.price);
        assert_eq!(level.to.price, 140.0);
        assert_eq!(level.from.ts, 0, "the end that was not dragged moved in time");
        assert_eq!(level.to.ts, 20);
        // And the other end, the same way.
        level.move_grip(Grip::From, Anchor::new(-5, 90.0));
        assert_eq!(level.from.price, level.to.price);
        assert_eq!(level.to.ts, 20);
        // Shifting the whole thing keeps it level too.
        level.shift(3, -10.0);
        assert_eq!(level.from.price, level.to.price);
    }

    /// An arrow is a line that points, and is one everywhere it matters:
    /// picked like a line, dragged like a line, labelled like a line.
    #[test]
    fn an_arrow_is_a_line_that_points() {
        let arrow = Style::arrow(Preset::Blue);
        assert_eq!(arrow.arrow, Arrow::End);
        assert_eq!(arrow.head, ArrowHead::ALL[1]);
        assert_eq!(Style { arrow: Arrow::None, head: ArrowHead::Filled, ..arrow.clone() }, Style::line(Preset::Blue));

        let drawing = Drawing::new(Kind::Arrow, Anchor::new(0, 1.0), Anchor::new(10, 2.0));
        assert_eq!(drawing.grips(), vec![Grip::From, Grip::To]);
        let projected = Projected::new(Kind::Arrow, (0.0, 0.0), (100.0, 100.0));
        assert_eq!(projected.hit(50.0, 50.0), Some(Grip::Body));
        assert_eq!(projected.hit(10.0, 90.0), None);
    }

    /// Every kind that is a stroke says so, and no kind that is not does.
    #[test]
    fn the_strokes_know_they_are_strokes() {
        for kind in Kind::ALL {
            let stroke =
                matches!(kind, Kind::Line | Kind::Horizontal | Kind::Arrow | Kind::Zigzag);
            assert_eq!(kind.is_line(), stroke, "{}", kind.key());
            assert!(!(kind.is_line() && kind.is_bounded()), "{}", kind.key());
        }
    }

    /// A label is part of the drawing it is on: clicking the words takes
    /// hold of it, which on a line is the only way to reach them.
    #[test]
    fn a_label_is_part_of_what_it_labels() {
        // A flat line across the middle, with its words well above it.
        let line = Projected::new(Kind::Line, (0.0, 100.0), (200.0, 100.0))
            .with_words((80.0, 40.0, 50.0, 18.0));
        assert_eq!(line.hit(100.0, 48.0), Some(Grip::Body), "the words were not part of it");
        assert_eq!(line.hit(100.0, 100.0), Some(Grip::Body), "the stroke stopped answering");
        assert_eq!(line.hit(190.0, 48.0), None, "beside the words is not on them");
        // And a box dragged over only the words takes it.
        assert!(line.touches((70.0, 30.0, 20.0, 20.0)));
    }
}

#[cfg(test)]
mod started_from_tests {
    use super::*;

    fn amber_box() -> (Configurations, Drawing) {
        let configs = Configurations::default();
        let mut drawing = Drawing::new(Kind::Rect, Anchor::new(0, 1.0), Anchor::new(10, 2.0));
        drawing.follow(4);
        (configs, drawing)
    }

    /// A drawing that leaves its configuration remembers which one it left.
    #[test]
    fn a_custom_look_remembers_where_it_started() {
        let (configs, mut drawing) = amber_box();
        assert_eq!(drawing.started_from, None, "a drawing that follows one has not left one");
        drawing.edit_style(&configs, |style| style.width = 3.0);
        assert_eq!(drawing.config, None);
        assert_eq!(drawing.started_from, Some(4));
    }

    /// And goes on remembering the one it left, not the last edit.
    #[test]
    fn editing_again_does_not_move_where_it_started() {
        let (configs, mut drawing) = amber_box();
        drawing.edit_style(&configs, |style| style.width = 3.0);
        drawing.edit_style(&configs, |style| style.width = 5.0);
        drawing.edit_style(&configs, |style| style.alpha = 0.5);
        assert_eq!(drawing.started_from, Some(4));
    }

    /// Following one again is a fresh start: there is no look of its own
    /// left to have come from.
    #[test]
    fn following_again_forgets_it() {
        let (configs, mut drawing) = amber_box();
        drawing.edit_style(&configs, |style| style.width = 3.0);
        drawing.follow(7);
        assert_eq!(drawing.started_from, None);
        drawing.edit_style(&configs, |style| style.width = 3.0);
        assert_eq!(drawing.started_from, Some(7));
    }

    /// It survives being written down, and costs nothing on a drawing that
    /// never left a configuration.
    #[test]
    fn it_round_trips_and_is_not_written_when_there_is_none() {
        let (configs, mut drawing) = amber_box();
        let json = serde_json::to_string(&drawing).unwrap();
        assert!(!json.contains("started_from"), "{json}");
        drawing.edit_style(&configs, |style| style.width = 3.0);
        let json = serde_json::to_string(&drawing).unwrap();
        assert!(json.contains("started_from"), "{json}");
        assert_eq!(serde_json::from_str::<Drawing>(&json).unwrap(), drawing);
    }
}

#[cfg(test)]
mod zigzag_tests {
    use super::*;

    fn at(ts: i64, price: f64) -> Anchor {
        Anchor::new(ts, price)
    }

    /// The gesture, as the chart performs it: a press starts it, every
    /// press after that pins the corner the hand is on and starts another
    /// following it, and finishing drops the one still following.
    fn drawn_through(corners: &[Anchor]) -> Drawing {
        let mut path = Drawing::zigzag_from(corners[0]);
        for corner in &corners[1..] {
            path.move_last_corner(*corner);
            path.add_corner(*corner);
        }
        path.finish_path();
        path
    }

    /// Laid down a corner at a time: the last one follows the hand until
    /// the next click pins it.
    #[test]
    fn a_zigzag_grows_a_corner_at_a_time() {
        let mut path = Drawing::zigzag_from(at(0, 100.0));
        assert_eq!(path.points.len(), 2, "it starts with the corner and the one following");
        path.move_last_corner(at(5, 120.0));
        path.add_corner(at(5, 120.0));
        path.move_last_corner(at(9, 90.0));
        assert_eq!(path.points.len(), 3);
        // The ends follow the path, so everything that wants a span works.
        assert_eq!(path.from, at(0, 100.0));
        assert_eq!(path.to, at(9, 90.0), "the end is the corner under the hand");
    }

    /// Finishing drops the corner that was only following the hand, and
    /// says whether what is left is a drawing at all.
    #[test]
    fn finishing_drops_the_corner_under_the_hand() {
        let path = drawn_through(&[at(0, 100.0), at(5, 120.0)]);
        assert_eq!(path.points, vec![at(0, 100.0), at(5, 120.0)]);
        assert_eq!(path.to, at(5, 120.0));

        // One click and nothing else is not: the second corner was never
        // anywhere but under the hand.
        let mut barely = Drawing::zigzag_from(at(0, 100.0));
        assert!(!barely.finish_path());
    }

    /// A grip on every corner, and moving one moves only that one.
    #[test]
    fn every_corner_has_a_grip_of_its_own() {
        let mut path = drawn_through(&[at(0, 100.0), at(5, 120.0), at(9, 90.0)]);
        assert_eq!(path.grips(), vec![Grip::Corner(0), Grip::Corner(1), Grip::Corner(2)]);
        path.move_grip(Grip::Corner(1), at(6, 130.0));
        assert_eq!(path.points[1], at(6, 130.0));
        assert_eq!(path.points[0], at(0, 100.0));
        // Moving an end carries the drawing's own end with it.
        path.move_grip(Grip::Corner(0), at(-2, 95.0));
        assert_eq!(path.from, at(-2, 95.0));
    }

    /// Picked anywhere along it, not only on the straight line between its
    /// ends — which for a zig-zag passes through nothing.
    #[test]
    fn a_zigzag_is_picked_on_any_of_its_segments() {
        let path = Projected::through(
            Kind::Zigzag,
            vec![(0.0, 0.0), (50.0, 100.0), (100.0, 0.0)],
        );
        assert_eq!(path.hit(25.0, 50.0), Some(Grip::Body), "the first leg missed");
        assert_eq!(path.hit(75.0, 50.0), Some(Grip::Body), "the second leg missed");
        // The straight line between the two ends runs along y = 0, where
        // there is nothing drawn but the ends themselves.
        assert_eq!(path.hit(50.0, 2.0), None, "it was picked where nothing is drawn");
        // Its box is the box round all of it, not round its ends.
        assert_eq!(path.bounds(), (0.0, 0.0, 100.0, 100.0));
        // And a box over the peak takes it.
        assert!(path.touches((40.0, 80.0, 20.0, 20.0)));
    }

    /// Its first corner is a corner: `from` sits on the same spot, and
    /// answering that grip dragged an anchor nothing is drawn from.
    #[test]
    fn a_zigzag_is_held_by_its_first_corner() {
        let path = Projected::through(
            Kind::Zigzag,
            vec![(0.0, 0.0), (50.0, 100.0), (100.0, 0.0)],
        );
        assert_eq!(path.hit(1.0, 1.0), Some(Grip::Corner(0)));
        assert_eq!(path.hit(99.0, 1.0), Some(Grip::Corner(2)));
    }

    /// The whole of it moves together.
    #[test]
    fn shifting_moves_every_corner() {
        let mut path = drawn_through(&[at(0, 100.0), at(5, 120.0)]);
        path.shift(10, -5.0);
        assert_eq!(path.points, vec![at(10, 95.0), at(15, 115.0)]);
        assert_eq!(path.from, at(10, 95.0));
    }

    /// It points where it was drawn, out of the box.
    #[test]
    fn a_zigzag_ships_pointing() {
        let style = Style::zigzag(Preset::Blue);
        assert_eq!(style.arrow, Arrow::End);
        assert_eq!(style.head, ArrowHead::ALL[1]);
    }

    #[test]
    fn a_path_can_be_given_its_corners_whole() {
        let corners = vec![Anchor::new(0, 100.0), Anchor::new(5, 120.0), Anchor::new(9, 110.0)];
        let mut path = Drawing::new(Kind::Zigzag, corners[0], corners[0]);
        assert!(path.set_corners(corners.clone()));
        assert_eq!(path.corners(), corners);
        assert_eq!(path.from, corners[0], "the ends follow the path");
        assert_eq!(path.to, corners[2]);
        assert!(!path.set_corners(vec![Anchor::new(0, 1.0)]), "one corner is not a drawing");
        let mut box_ = Drawing::new(Kind::Rect, corners[0], corners[1]);
        assert!(!box_.set_corners(corners), "only a path has corners of its own");
    }
}

#[cfg(test)]
mod edge_grip_tests {
    use super::*;

    fn boxed() -> Drawing {
        Drawing::new(Kind::Rect, Anchor::new(0, 100.0), Anchor::new(10, 80.0))
    }

    /// A box and an ellipse wear eight: four corners and the middle of each
    /// edge.
    #[test]
    fn a_bounded_figure_wears_eight_grips() {
        for kind in [Kind::Rect, Kind::Ellipse] {
            let drawing = Drawing::new(kind, Anchor::new(0, 1.0), Anchor::new(10, 2.0));
            assert_eq!(drawing.grips().len(), 8, "{}", kind.key());
        }
        let projected = Projected::new(Kind::Rect, (0.0, 0.0), (200.0, 100.0));
        assert_eq!(projected.grip(Grip::Top), Some((100.0, 0.0)));
        assert_eq!(projected.grip(Grip::Bottom), Some((100.0, 100.0)));
        assert_eq!(projected.grip(Grip::Left), Some((0.0, 50.0)));
        assert_eq!(projected.grip(Grip::Right), Some((200.0, 50.0)));
        // A stroke has none of them.
        let line = Projected::new(Kind::Line, (0.0, 0.0), (200.0, 100.0));
        assert_eq!(line.grip(Grip::Top), None);
    }

    /// An edge moves in one direction and holds still in the other.
    #[test]
    fn an_edge_grip_moves_one_side_only() {
        let mut drawing = boxed();
        // `from` is the higher price, so it is the top edge.
        drawing.move_grip(Grip::Top, Anchor::new(999, 120.0));
        assert_eq!(drawing.from, Anchor::new(0, 120.0), "the top edge took the moment too");
        assert_eq!(drawing.to, Anchor::new(10, 80.0), "the bottom edge moved");

        drawing.move_grip(Grip::Bottom, Anchor::new(999, 60.0));
        assert_eq!(drawing.to, Anchor::new(10, 60.0));
        assert_eq!(drawing.from, Anchor::new(0, 120.0));

        // `from` is the earlier moment, so it is the left edge.
        drawing.move_grip(Grip::Left, Anchor::new(-5, 999.0));
        assert_eq!(drawing.from, Anchor::new(-5, 120.0), "the left edge took the price too");
        drawing.move_grip(Grip::Right, Anchor::new(20, 999.0));
        assert_eq!(drawing.to, Anchor::new(20, 60.0));
    }

    /// Which anchor is on which side follows the shape, not the order it
    /// was drawn in: a box dragged out right-to-left has its edges where
    /// they look.
    #[test]
    fn the_edges_are_where_they_look_however_it_was_drawn() {
        let mut backwards = Drawing::new(Kind::Rect, Anchor::new(10, 80.0), Anchor::new(0, 100.0));
        backwards.move_grip(Grip::Top, Anchor::new(999, 120.0));
        // `to` carries the higher price here, so that is what moved.
        assert_eq!(backwards.to, Anchor::new(0, 120.0));
        assert_eq!(backwards.from, Anchor::new(10, 80.0));
        backwards.move_grip(Grip::Left, Anchor::new(-5, 999.0));
        assert_eq!(backwards.to, Anchor::new(-5, 120.0), "the earlier anchor is the left edge");
    }

    /// An edge dragged past the opposite one becomes that side, so the box
    /// grows the way the hand goes instead of sliding along under it.
    #[test]
    fn an_edge_dragged_past_the_other_becomes_that_side() {
        // One column wide: both side grips on one spot, and Left is found
        // first.
        let mut thin = Drawing::new(Kind::Rect, Anchor::new(10, 100.0), Anchor::new(10, 80.0));
        let mut grip = Grip::Left;
        for ts in [12, 15, 20] {
            grip = thin.drag_grip(grip, Anchor::new(ts, 999.0));
        }
        assert_eq!(grip, Grip::Right);
        let (left, right) = (thin.from.ts.min(thin.to.ts), thin.from.ts.max(thin.to.ts));
        assert_eq!((left, right), (10, 20), "the far side stayed put and the box grew rightward");

        // And back over again, the same in price.
        let mut drawing = boxed();
        let mut grip = Grip::Top;
        for price in [90.0, 70.0, 50.0] {
            grip = drawing.drag_grip(grip, Anchor::new(999, price));
        }
        assert_eq!(grip, Grip::Bottom);
        let mut prices = [drawing.from.price, drawing.to.price];
        prices.sort_by(f64::total_cmp);
        assert_eq!(prices, [50.0, 80.0]);
    }

    #[test]
    fn a_profile_is_resized_by_its_edges_and_never_moved_whole() {
        let mut drawing = Drawing::new(Kind::Profile, Anchor::new(100, 10.0), Anchor::new(200, 10.0));
        assert_eq!(drawing.grips(), vec![Grip::From, Grip::FromTo, Grip::ToFrom, Grip::To]);
        // A top corner moves only the time of its edge.
        drawing.move_grip(Grip::From, Anchor::new(50, 99.0));
        assert_eq!((drawing.from.ts, drawing.from.price), (50, 10.0));
        drawing.move_grip(Grip::From, Anchor::new(100, 99.0));
        drawing.shift(50, 1.0);
        assert_eq!((drawing.from.ts, drawing.to.ts), (100, 200), "not moved whole");
        drawing.move_grip(Grip::Right, Anchor::new(300, 0.0));
        assert_eq!((drawing.from.ts, drawing.to.ts), (100, 300));
        assert!(!Kind::Profile.takes_text());
        assert_eq!(Kind::from_key("vp"), Some(Kind::Profile));
    }

    #[test]
    fn an_anchored_vwap_is_one_anchor_moved_by_its_grip_alone() {
        let mut drawing = Drawing::new(Kind::Vwap, Anchor::new(100, 10.0), Anchor::new(100, 10.0));
        assert_eq!(drawing.grips(), vec![Grip::From]);
        // Its grip takes both anchors to the bar it is dropped on.
        drawing.drag_grip(Grip::From, Anchor::new(300, 42.0));
        assert_eq!((drawing.from.ts, drawing.to.ts), (300, 300));
        // Moved whole it would be a VWAP from another bar, so it is not.
        drawing.shift(50, 1.0);
        assert_eq!((drawing.from.ts, drawing.from.price), (300, 42.0), "not moved whole");
        assert!(!Kind::Vwap.takes_text());
        assert!(Kind::Vwap.one_anchor() && Kind::Vwap.reads_bars());
        for key in ["avwap", "vwap", "anchored-vwap", "AVWAP"] {
            assert_eq!(Kind::from_key(key), Some(Kind::Vwap), "{key}");
        }
        // Offered straight after the profile: its button is the one under it.
        let at = Kind::ALL.iter().position(|k| *k == Kind::Vwap).unwrap();
        assert_eq!(Kind::ALL[at - 1], Kind::Profile);
    }

    /// The line it is drawn as is points worked out from the bars, and none
    /// of them is a grip: only the anchor is, and the line is its body.
    #[test]
    fn an_anchored_vwap_is_held_by_its_anchor_and_picked_on_its_line() {
        let line = vec![(10.0, 50.0), (20.0, 40.0), (30.0, 45.0)];
        let projected = Projected { from: (10.0, 50.0), ..Projected::through(Kind::Vwap, line) };
        assert_eq!(projected.hit(10.0, 50.0), Some(Grip::From));
        assert_eq!(projected.hit(30.0, 45.0), Some(Grip::Body), "the last point is no grip");
        assert_eq!(projected.grip(Grip::Corner(1)), None);
        assert_eq!(projected.hit(25.0, 42.5), Some(Grip::Body));
        assert_eq!(projected.hit(25.0, 80.0), None);
        assert!(projected.touches((18.0, 35.0, 4.0, 10.0)));
    }

    /// Its properties are the study's, with the study's defaults: a solid
    /// line, and three bands at 1, 1.5 and 2 deviations, all off, the first
    /// shaded with no outline, the second dashed, the third plain.
    #[test]
    fn an_anchored_vwap_starts_with_the_studys_properties() {
        let configs = Configurations::default();
        assert!((1..=9).all(|n| configs.of(Kind::Vwap, n).vwap == VwapLook::default()));
        assert_eq!(configs.of(Kind::Vwap, 1).colour, Paint::preset(Preset::Up));
        assert_eq!(configs.of(Kind::Vwap, 1).width, 1.5, "the study's thickness");
        let look = VwapLook::default();
        assert_eq!(look.line, LineStyle::Solid);
        assert_eq!(look.shown().count(), 0, "no band drawn until asked");
        let study = crate::indicators::vwap::default_bands();
        assert_eq!(look.bands.len(), study.len());
        for (band, theirs) in look.bands.iter().zip(&study) {
            assert_eq!(band.deviations, theirs.deviations);
            assert_eq!((band.fill, band.stroke), (theirs.fill, theirs.stroke));
            assert_eq!(band.fill_alpha, theirs.alpha());
            assert_eq!(band.colour, None, "the line's colour");
        }
        assert_eq!(look.bands[1].paint(&Paint::preset(Preset::Amber)), &Paint::preset(Preset::Amber));
    }

    /// Every property it has is in its style, so a configuration saved from
    /// one brings all of it back, bands and their looks included, through
    /// the store.
    #[test]
    fn a_configuration_saved_with_bands_brings_them_back() {
        let mut style = Style::vwap(Preset::Amber);
        style.width = 2.5;
        style.vwap.source = VwapSource::Close;
        style.vwap.line = LineStyle::Dotted;
        style.vwap.bands[0].enabled = true;
        style.vwap.bands[2] = VwapBand {
            deviations: 2.5,
            enabled: true,
            colour: Some(Paint::preset(Preset::Violet)),
            fill: true,
            fill_alpha: 0.3,
            stroke: Stroke::new(2.5, LineStyle::Dashed),
            line_alpha: Some(0.6),
        };
        let mut configs = Configurations::default();
        configs.set(Kind::Vwap, 7, style.clone());
        let stored = serde_json::to_string(&configs).unwrap();
        let read: Configurations = serde_json::from_str(&stored).unwrap();
        assert_eq!(read.of(Kind::Vwap, 7), &style);
        assert!(!read.is_default(Kind::Vwap, 7));

        // A drawing following it wears all of it.
        let mut drawing = Drawing::new(Kind::Vwap, Anchor::new(100, 0.0), Anchor::new(100, 0.0));
        drawing.follow(7);
        assert_eq!(drawing.style(&read), &style);

        // A line's stored style says nothing about a VWAP.
        let plain = serde_json::to_value(Style::line(Preset::Up)).unwrap();
        assert!(plain.get("vwap").is_none(), "{plain}");
    }

    /// The first builds kept only the multiples of the bands that were on.
    /// A style saved by one opens, with the study's bands.
    #[test]
    fn an_anchored_vwap_saved_with_band_multiples_opens_with_the_studys_bands() {
        let mut stored = serde_json::to_value(Style::vwap(Preset::Teal)).unwrap();
        stored["vwap"] = serde_json::json!({ "source": "close", "bands": [1.0, 2.0] });
        let style: Style = serde_json::from_value(stored).unwrap();
        assert_eq!(style.vwap.source, VwapSource::Close);
        assert_eq!(style.vwap.bands, vwap_bands());
    }

    /// A store written before the anchored VWAP existed has no list for it,
    /// and opens with its nine as shipped.
    #[test]
    fn configurations_written_before_the_anchored_vwap_read_its_defaults() {
        let mut stored = serde_json::to_value(Configurations::default()).unwrap();
        stored.as_object_mut().unwrap().remove("vwap");
        let configs: Configurations = serde_json::from_value(stored).unwrap();
        assert_eq!(configs.list(Kind::Vwap).len(), CONFIGURATIONS as usize);
        assert!(configs.is_default(Kind::Vwap, 4));
    }

    /// A retracement is two anchors, moved whole and by either end, and the
    /// tool is offered straight after the anchored VWAP.
    #[test]
    fn a_retracement_is_two_ends_moved_whole_or_by_either() {
        let mut drawing = Drawing::new(Kind::Fib, Anchor::new(100, 10.0), Anchor::new(300, 20.0));
        assert_eq!(drawing.grips(), vec![Grip::From, Grip::To]);
        drawing.drag_grip(Grip::To, Anchor::new(400, 30.0));
        assert_eq!((drawing.to.ts, drawing.to.price), (400, 30.0));
        assert_eq!((drawing.from.ts, drawing.from.price), (100, 10.0), "the other end stays");
        drawing.shift(50, 1.0);
        assert_eq!((drawing.from.ts, drawing.from.price, drawing.to.price), (150, 11.0, 31.0));
        assert!(!Kind::Fib.takes_text() && !Kind::Fib.reads_bars() && !Kind::Fib.one_anchor());
        for key in ["fib", "FIB", "fibonacci", "retracement", "fib-retracement"] {
            assert_eq!(Kind::from_key(key), Some(Kind::Fib), "{key}");
        }
        assert_eq!(Kind::ALL[Kind::ALL.len() - 3..], [Kind::Vwap, Kind::Fib, Kind::RiskReward]);
    }

    /// A risk/reward is an entry, a stop and a target, each its own: long
    /// with the stop under the entry, short with it over, the last tool of
    /// all, and no carrier of words. One written before it kept its target
    /// has the one its look gave it.
    #[test]
    fn a_risk_reward_is_an_entry_a_stop_and_a_target() {
        let configs = Configurations::default();
        let mut drawing = Drawing::new(Kind::RiskReward, Anchor::new(100, 50.0), Anchor::new(300, 45.0));
        let look = |d: &Drawing| d.style(&configs).risk_reward.clone();
        assert!(drawing.is_long());
        assert_eq!(drawing.target_price(&look(&drawing)), 60.0, "as its look puts it, with none of its own");
        drawing.settle_target(&configs);
        assert_eq!(drawing.target, Some(60.0));
        // Its own from then on: a look that changes moves nothing.
        drawing.edit_style(&configs, |style| style.risk_reward.reward = 5.0);
        assert_eq!(drawing.target_price(&look(&drawing)), 60.0);
        // Written before it kept one, it reads that way, and is written
        // the same once it has.
        let mut stored = serde_json::to_value(Drawing::new(Kind::RiskReward, Anchor::new(1, 50.0), Anchor::new(2, 45.0))).unwrap();
        assert!(stored.get("target").is_none());
        stored.as_object_mut().unwrap().remove("target");
        let mut read: Drawing = serde_json::from_value(stored).unwrap();
        read.settle_target(&configs);
        assert_eq!(read.target, Some(60.0));
        let again: Drawing = serde_json::from_str(&serde_json::to_string(&read).unwrap()).unwrap();
        assert_eq!(again.target, Some(60.0));
        assert!(!serde_json::to_string(&Drawing::new(Kind::Rect, Anchor::new(1, 1.0), Anchor::new(2, 2.0))).unwrap().contains("target"));
        // Moved whole, all three go.
        drawing.shift(20, 1.0);
        assert_eq!((drawing.from.price, drawing.to.price, drawing.target), (51.0, 46.0, Some(61.0)));

        assert!(Kind::RiskReward.is_position() && !Kind::RiskReward.takes_text());
        assert!(!Kind::RiskReward.reads_bars() && !Kind::RiskReward.one_anchor() && !Kind::RiskReward.is_line());
        for key in ["rr", "RR", "risk-reward", "riskreward", "risk/reward", "position"] {
            assert_eq!(Kind::from_key(key), Some(Kind::RiskReward), "{key}");
        }
        assert_eq!(serde_json::to_string(&Kind::RiskReward).unwrap(), "\"rr\"", "stored under the name it is typed by");
    }

    /// Reshaped as a box: each edge moves only itself, a corner its two
    /// edges, and the entry's grip the entry between them. Nothing turns it
    /// over: an edge stops short of the entry, and the entry short of both.
    #[test]
    fn a_risk_reward_is_reshaped_edge_by_edge() {
        // A long: entry 50, stop 45, target 60, from 100 to 300.
        let fresh = || {
            let mut drawing = Drawing::new(Kind::RiskReward, Anchor::new(100, 50.0), Anchor::new(300, 45.0));
            drawing.target = Some(60.0);
            drawing
        };
        let prices = |d: &Drawing| (d.from.price, d.to.price, d.target.unwrap());
        let times = |d: &Drawing| (d.from.ts, d.to.ts);
        assert_eq!(
            fresh().grips(),
            vec![
                Grip::From,
                Grip::ToFrom,
                Grip::FromTo,
                Grip::To,
                Grip::Top,
                Grip::Bottom,
                Grip::Left,
                Grip::Right,
                Grip::Entry
            ]
        );

        let mut d = fresh();
        assert_eq!(d.drag_position_grip(Grip::Top, Anchor::new(999, 70.0), 0.25), Grip::Top);
        assert_eq!((prices(&d), times(&d)), ((50.0, 45.0, 70.0), (100, 300)), "the target alone");
        d.drag_position_grip(Grip::Bottom, Anchor::new(0, 40.0), 0.25);
        assert_eq!(prices(&d), (50.0, 40.0, 70.0), "the stop alone");
        d.drag_position_grip(Grip::Bottom, Anchor::new(0, 55.0), 0.25);
        assert_eq!(prices(&d), (50.0, 49.75, 70.0), "held a tick under the entry");
        assert!(d.is_long(), "still a long");
        d.drag_position_grip(Grip::Top, Anchor::new(0, 10.0), 0.25);
        assert_eq!(prices(&d), (50.0, 49.75, 50.25));

        let mut d = fresh();
        d.drag_position_grip(Grip::Right, Anchor::new(400, 0.0), 0.25);
        assert_eq!((prices(&d), times(&d)), ((50.0, 45.0, 60.0), (100, 400)), "the width alone");
        d.drag_position_grip(Grip::Left, Anchor::new(50, 99.0), 0.25);
        assert_eq!(times(&d), (50, 400));
        d.drag_position_grip(Grip::Left, Anchor::new(500, 99.0), 0.25);
        assert_eq!(times(&d), (50, 400), "never past the other side");

        // A corner: its edge's price and its side's moment.
        let mut d = fresh();
        d.drag_position_grip(Grip::To, Anchor::new(350, 42.0), 0.25);
        assert_eq!((prices(&d), times(&d)), ((50.0, 42.0, 60.0), (100, 350)));
        d.drag_position_grip(Grip::From, Anchor::new(80, 66.0), 0.25);
        assert_eq!((prices(&d), times(&d)), ((50.0, 42.0, 66.0), (80, 350)));

        // The entry between the two, which changes the ratio and not the
        // box; never onto either.
        let mut d = fresh();
        assert_eq!(d.drag_position_grip(Grip::Entry, Anchor::new(0, 55.0), 0.25), Grip::Entry);
        assert_eq!((prices(&d), times(&d)), ((55.0, 45.0, 60.0), (100, 300)));
        d.drag_position_grip(Grip::Entry, Anchor::new(0, 90.0), 0.25);
        assert_eq!(prices(&d), (59.75, 45.0, 60.0));
        d.drag_position_grip(Grip::Entry, Anchor::new(0, 0.0), 0.25);
        assert_eq!(prices(&d), (45.25, 45.0, 60.0));

        // A short is the same box the other way up: its stop is the top.
        let mut short = Drawing::new(Kind::RiskReward, Anchor::new(100, 50.0), Anchor::new(300, 55.0));
        short.target = Some(40.0);
        short.drag_position_grip(Grip::Top, Anchor::new(0, 58.0), 0.25);
        short.drag_position_grip(Grip::Bottom, Anchor::new(0, 30.0), 0.25);
        assert_eq!(prices(&short), (50.0, 58.0, 30.0));
        assert!(!short.is_long());

        // Every other kind's grips go the way they always did.
        let mut rect = Drawing::new(Kind::Rect, Anchor::new(100, 10.0), Anchor::new(300, 20.0));
        assert_eq!(rect.drag_position_grip(Grip::Left, Anchor::new(400, 0.0), 0.25), Grip::Right);
    }

    /// Dragged out, the hand is on the stop: below the entry is a long,
    /// above it a short, and the target stands the other side at the
    /// initial ratio. A side given outright mirrors the stop and the target.
    #[test]
    fn a_risk_reward_dragged_down_is_long_and_dragged_up_is_short() {
        let at = Anchor::new(100, 50.0);
        let mut drawing = Drawing::new(Kind::RiskReward, at, at);
        drawing.aim_position(Anchor::new(250, 45.0), 2.0);
        assert_eq!((drawing.is_long(), drawing.to), (true, Anchor::new(250, 45.0)), "the stop where the hand is");
        assert_eq!(drawing.target, Some(60.0));
        drawing.aim_position(Anchor::new(260, 53.0), 2.0);
        assert_eq!((drawing.is_long(), drawing.to, drawing.target), (false, Anchor::new(260, 53.0), Some(44.0)));
        // Level with the entry says neither: it stays as it was.
        drawing.aim_position(Anchor::new(270, 50.0), 2.0);
        assert_eq!(drawing.to, Anchor::new(270, 53.0));
        drawing.set_long(true);
        assert_eq!((drawing.to.price, drawing.target), (47.0, Some(56.0)));
        drawing.set_long(true);
        assert_eq!(drawing.to.price, 47.0, "already long");
    }

    /// Held by a box's eight grips and one in the middle of its entry
    /// line, and taken anywhere in either zone.
    #[test]
    fn a_risk_reward_is_taken_by_its_zones_and_held_by_nine_grips() {
        // A long: entry at 200, stop at 250 below it, target at 100 above.
        let projected = Projected::new(Kind::RiskReward, (100.0, 200.0), (300.0, 250.0)).with_levels(vec![100.0]);
        assert_eq!(projected.bounds(), (100.0, 100.0, 200.0, 150.0));
        assert_eq!(projected.hit(100.0, 100.0), Some(Grip::From), "the upper left");
        assert_eq!(projected.hit(300.0, 100.0), Some(Grip::ToFrom), "the upper right");
        assert_eq!(projected.hit(100.0, 250.0), Some(Grip::FromTo), "the lower left");
        assert_eq!(projected.hit(300.0, 250.0), Some(Grip::To), "the lower right");
        assert_eq!(projected.hit(200.0, 100.0), Some(Grip::Top));
        assert_eq!(projected.hit(200.0, 250.0), Some(Grip::Bottom));
        assert_eq!(projected.hit(100.0, 175.0), Some(Grip::Left));
        assert_eq!(projected.hit(300.0, 175.0), Some(Grip::Right));
        assert_eq!(projected.hit(200.0, 200.0), Some(Grip::Entry));
        assert_eq!(projected.hit(150.0, 130.0), Some(Grip::Body), "in the reward");
        assert_eq!(projected.hit(150.0, 230.0), Some(Grip::Body), "in the risk");
        assert_eq!(projected.hit(150.0, 80.0), None, "past the target");
        assert!(projected.touches((90.0, 90.0, 20.0, 20.0)), "a box over the reward's corner takes it");
        assert!(!projected.touches((90.0, 60.0, 20.0, 20.0)));
        assert!(projected.near(200.0, 100.0, 4.0));
        // A risk too short to hold two grips apart keeps the entry's.
        let squat = Projected::new(Kind::RiskReward, (100.0, 200.0), (300.0, 210.0)).with_levels(vec![100.0]);
        assert_eq!(squat.grip(Grip::Bottom), None);
        assert_eq!(squat.hit(200.0, 203.0), Some(Grip::Entry));
        assert_eq!(squat.hit(300.0, 210.0), Some(Grip::To), "its corner still moves the stop");
    }

    /// One look at nine sizes: the theme's up and down for the two zones
    /// on every one, and the initial R:R doubling from 2:1.
    #[test]
    fn the_nine_risk_reward_configurations_differ_only_in_what_they_stake() {
        let configs = Configurations::default();
        let stakes: Vec<(f64, f64)> = (1..=CONFIGURATIONS)
            .map(|n| {
                let look = &configs.of(Kind::RiskReward, n).risk_reward;
                (look.risk, look.reward)
            })
            .collect();
        assert_eq!(stakes[..4], [(1.0, 2.0), (2.0, 4.0), (4.0, 8.0), (8.0, 16.0)]);
        assert_eq!(stakes[8], (256.0, 512.0));
        let first = configs.of(Kind::RiskReward, 1);
        assert_eq!(first.risk_reward.reward_colour, Paint::preset(Preset::Up));
        assert_eq!(first.risk_reward.risk_colour, Paint::preset(Preset::Down));
        assert_eq!((first.risk_reward.r_amount, first.risk_reward.pnl), (None, None), "as the settings say");
        for n in 2..=CONFIGURATIONS {
            let style = configs.of(Kind::RiskReward, n);
            let same = Style { risk_reward: first.risk_reward.clone(), ..style.clone() };
            assert_eq!(&same, first, "configuration {n} looks like the first");
            assert_eq!(style.risk_reward.ratio(), 2.0, "configuration {n}");
            assert!(configs.is_default(Kind::RiskReward, n));
        }
        // Nothing of it is written into another kind's style, and a store
        // from before the kind reads with its nine as shipped.
        assert!(!serde_json::to_string(&Style::line(Preset::Blue)).unwrap().contains("risk_reward"));
        let mut before = serde_json::to_value(&configs).unwrap();
        before.as_object_mut().unwrap().remove("risk_reward");
        let read: Configurations = serde_json::from_value(before).unwrap();
        assert_eq!(read.list(Kind::RiskReward), configs.list(Kind::RiskReward));
        // A look of its own comes back as it was written.
        let own = Style {
            risk_reward: RiskRewardLook {
                risk: 1.5,
                reward: 4.5,
                r_amount: Some(250.0),
                pnl: Some(PnlDisplay::Hidden),
                risk_colour: Paint::preset(Preset::Orange),
                ..RiskRewardLook::default()
            },
            ..Style::risk_reward(1)
        };
        let written = serde_json::to_string(&own).unwrap();
        assert!(written.contains("\"pnl\":\"hidden\"") && written.contains("\"r_amount\":250.0"), "{written}");
        assert_eq!(serde_json::from_str::<Style>(&written).unwrap(), own);
        for (key, display) in
            [("money", PnlDisplay::Money), ("r", PnlDisplay::Risk), ("ticks", PnlDisplay::Ticks), ("hidden", PnlDisplay::Hidden)]
        {
            assert_eq!(PnlDisplay::from_key(key), Some(display));
            assert_eq!(display.key(), key);
        }
        assert_eq!((PnlDisplay::Money.label(), PnlDisplay::Risk.label()), ("Money", "Risk (R)"), "the app's own words");
    }

    /// Direction follows the drag: 0 is where the hand let go and 1 where it
    /// started, so a swing dragged up and one dragged down put 0.618 on
    /// opposite sides of the middle.
    #[test]
    fn a_retracements_levels_follow_the_direction_it_was_drawn() {
        let level = |ratio: f64| FibLevel::new(ratio);
        // Up from 100 to 200: 0 at the top, 0.618 well below the half.
        assert_eq!(level(0.0).price(100.0, 200.0), 200.0);
        assert_eq!(level(1.0).price(100.0, 200.0), 100.0);
        assert!((level(0.618).price(100.0, 200.0) - 138.2).abs() < 1e-9);
        // Down from 200 to 100: the same ratio, above it.
        assert!((level(0.618).price(200.0, 100.0) - 161.8).abs() < 1e-9);
        assert_eq!(level(0.5).price(200.0, 100.0), 150.0);
        let names: Vec<String> = fib_levels().iter().map(FibLevel::name).collect();
        assert_eq!(names, ["0%", "23.6%", "38.2%", "50%", "61.8%", "78.6%", "100%"]);
        assert_eq!(fib_ratio_name(1.272), "127.2%", "a level past the swing reads the same way");
        assert_eq!(fib_ratio_name(-0.0), "0%");
    }

    /// Picked on a level or on the line between its ends, held by those ends,
    /// and not picked in the empty space between two levels.
    #[test]
    fn a_retracement_is_picked_on_its_levels_and_held_by_its_ends() {
        let projected = Projected::new(Kind::Fib, (100.0, 300.0), (300.0, 100.0))
            .with_levels(vec![100.0, 150.0, 200.0, 250.0, 300.0]);
        assert_eq!(projected.hit(100.0, 300.0), Some(Grip::From));
        assert_eq!(projected.hit(300.0, 100.0), Some(Grip::To));
        assert_eq!(projected.hit(260.0, 150.0), Some(Grip::Body), "on a level");
        assert_eq!(projected.hit(200.0, 200.0), Some(Grip::Body), "on the line between the ends");
        assert_eq!(projected.hit(260.0, 175.0), None, "between two levels");
        assert_eq!(projected.hit(340.0, 150.0), None, "past the span");
        assert!(projected.touches((250.0, 240.0, 20.0, 20.0)), "a box over a level takes it");
        assert!(!projected.touches((250.0, 165.0, 20.0, 10.0)), "a box between levels does not");
    }

    /// One colour a configuration and nothing filled; none of them Up or
    /// Down; the first is Ink, drawn soft: neither black nor white, and a
    /// grey on every theme the app ships.
    #[test]
    fn the_nine_retracement_configurations_are_quiet_and_one_colour_each() {
        let configs = Configurations::default();
        assert_eq!(configs.list(Kind::Fib).len(), CONFIGURATIONS as usize);
        for n in 1..=CONFIGURATIONS {
            let style = configs.of(Kind::Fib, n);
            assert!(style.fib.levels.iter().all(|level| level.colour.is_none()), "configuration {n}");
            assert!(style.fib.fib_labels && !style.fib.price_labels, "configuration {n} labels ratios only");
            assert!(
                !matches!(style.colour, Paint::Preset { preset: Preset::Up | Preset::Down }),
                "configuration {n} says up or down"
            );
        }
        assert_eq!(configs.of(Kind::Fib, 1).colour, Paint::preset(Preset::Ink));
        assert_eq!(configs.of(Kind::Fib, 2).colour, Paint::preset(Preset::Ink));
        assert_eq!(configs.of(Kind::Fib, 4).colour, Paint::preset(Preset::Amber), "four is amber, as everywhere");
        assert_ne!(configs.of(Kind::Fib, 1), configs.of(Kind::Fib, 2));
        // The first, the one a new retracement takes, tells the levels apart
        // by pattern; the second is the same, every level solid.
        let patterns = |n: u8| -> Vec<LineStyle> {
            configs.of(Kind::Fib, n).fib.levels.iter().map(|level| level.stroke.style).collect()
        };
        use LineStyle::{Dashed, Dotted, Solid};
        assert_eq!(patterns(1), [Solid, Dotted, Dotted, Dashed, Dotted, Dotted, Solid]);
        assert_eq!(patterns(2), [Solid; 7]);
        assert_ne!(configs.of(Kind::Fib, 1), configs.of(Kind::Fib, 9));
        for theme in crate::theme::builtin_themes() {
            let bg = &theme.ui.background;
            let drawn = mix(&colour(&theme, Preset::Ink), bg, 1.0 - FIB_ALPHA);
            let ink = Oklch::of(&drawn).unwrap();
            assert!(ink.c < 0.04, "{}: {drawn} has a hue", theme.name);
            assert!((0.12..0.9).contains(&ink.l), "{}: {drawn} is black or white", theme.name);
            assert!(contrast_ratio(&drawn, bg) >= 2.5, "{}: {drawn} is lost on {bg}", theme.name);
        }
    }

    /// A line's stored style says nothing about a retracement; a
    /// retracement's reads back as written; and a store from before the
    /// kind, or with levels this build does not draw, opens with the seven.
    #[test]
    fn a_retracements_look_is_stored_and_read_back() {
        let plain = serde_json::to_value(Style::line(Preset::Up)).unwrap();
        assert!(plain.get("fib").is_none(), "{plain}");
        let mut style = Style::fib(Preset::Teal);
        style.fib.fib_labels = false;
        style.fib.price_labels = true;
        let level = style.fib.level_mut(0.618).unwrap();
        level.colour = Some(Paint::fixed("#aabbcc"));
        level.stroke = Stroke::new(2.5, LineStyle::Dashed);
        style.fib.level_mut(0.236).unwrap().enabled = false;
        let json = serde_json::to_string(&style).unwrap();
        assert_eq!(serde_json::from_str::<Style>(&json).unwrap(), style);

        let mut odd = serde_json::to_value(&style).unwrap();
        odd["fib"]["levels"] = serde_json::json!([{ "ratio": 0.5, "enabled": true, "stroke": { "width": 1.0, "style": "solid" } }]);
        let read: Style = serde_json::from_value(odd).unwrap();
        assert_eq!(read.fib.levels, fib_levels());
        assert!(!read.fib.fib_labels && read.fib.price_labels, "the rest of the look survives");

        // Before the labels were two, one switch said both.
        for (labels, both) in [(true, true), (false, false)] {
            let mut old = serde_json::to_value(&style).unwrap();
            let fib = old["fib"].as_object_mut().unwrap();
            fib.remove("fib_labels");
            fib.remove("price_labels");
            fib.insert("labels".into(), labels.into());
            let read: Style = serde_json::from_value(old).unwrap();
            assert_eq!((read.fib.fib_labels, read.fib.price_labels), (both, both), "labels: {labels}");
            assert_eq!(read.fib.levels, style.fib.levels);
        }
        let mut bare = serde_json::to_value(&style).unwrap();
        bare["fib"] = serde_json::json!({});
        let read: Style = serde_json::from_value(bare).unwrap();
        assert_eq!(read.fib, FibLook::default(), "ratios only unless told otherwise");

        let mut stored = serde_json::to_value(Configurations::default()).unwrap();
        stored.as_object_mut().unwrap().remove("fib");
        let configs: Configurations = serde_json::from_value(stored).unwrap();
        assert_eq!(configs.list(Kind::Fib).len(), CONFIGURATIONS as usize);
        assert!(configs.is_default(Kind::Fib, 2));
    }

    /// Every profile configuration is configuration 1's look in another
    /// colour: four filled, the same four as outlines in the same order, and
    /// a neutral outline from the right last.
    #[test]
    fn the_nine_profile_configurations_are_four_colours_filled_then_outlined() {
        let configs = Configurations::default();
        let profile = |n: u8| configs.of(Kind::Profile, n).clone();
        for n in 1..=4u8 {
            let (filled, outline) = (profile(n), profile(n + 4));
            assert_eq!(filled.profile.shape, ProfileShape::Filled, "configuration {n}");
            assert_eq!(outline.profile.shape, ProfileShape::Outline, "configuration {}", n + 4);
            assert_eq!(outline.colour, filled.colour, "configuration {} outlines {n}", n + 4);
            assert_eq!(filled.colour, Paint::preset(PROFILE_COLOURS[n as usize - 1]));
            for style in [&filled, &outline] {
                assert_eq!(style.profile.align, ProfileAlign::Left);
            }
            // Only the colour sets the filled ones apart from configuration 1.
            let first = profile(1);
            let recoloured = Style { colour: filled.colour.clone(), fill: filled.fill.clone(), text: filled.text.clone(), ..first };
            assert_eq!(filled, recoloured, "configuration {n} is 1 in another colour");
        }
        let ninth = profile(9);
        assert_eq!(ninth.colour, Paint::preset(Preset::Ink));
        assert_eq!((ninth.profile.shape, ninth.profile.align), (ProfileShape::Outline, ProfileAlign::Right));
        assert!((1..=9).all(|n| profile(n).profile.poc == Paint::preset(Preset::Ink)));
    }

    /// A profile says nothing about direction, so none of the nine is in the
    /// candles' colours, or in the two that pass for them on some themes.
    #[test]
    fn no_profile_configuration_is_green_or_red() {
        let configs = Configurations::default();
        let colours: Vec<_> = (1..=9).map(|n| configs.of(Kind::Profile, n).colour.clone()).collect();
        for preset in [Preset::Up, Preset::Down, Preset::Teal, Preset::Orange] {
            assert!(!colours.contains(&Paint::preset(preset)), "{} is a profile colour", preset.name());
        }
        // Four colours and a neutral.
        let unique: std::collections::BTreeSet<_> = colours.iter().map(Paint::spell).collect();
        assert_eq!(unique.len(), 5);
    }

    /// A store written before the profile's nine changed keeps every one
    /// somebody edited, and reads the ones nobody touched as they ship now.
    #[test]
    fn stored_profile_configurations_keep_edits_and_take_the_new_defaults() {
        let mut stored = Configurations {
            profile: (1..=CONFIGURATIONS).map(Style::profile_as_first_shipped).collect(),
            ..Configurations::default()
        };
        let edited = Style { width: 3.0, ..Style::profile_as_first_shipped(2) };
        stored.profile[1] = edited.clone();
        let json = serde_json::to_string(&stored).unwrap();
        let read: Configurations = serde_json::from_str(&json).unwrap();
        assert_eq!(read.of(Kind::Profile, 2), &edited, "an edit is the user's");
        for n in (1..=9).filter(|&n| n != 2) {
            assert!(read.is_default(Kind::Profile, n), "configuration {n} as it ships now");
        }
        // Other kinds are as they were.
        assert_eq!(read.of(Kind::Rect, 1), &Style::rect(Preset::Up));
    }

    /// A style written before line styles and edge-only picking existed
    /// reads back solid, bordered and taken anywhere; and one that leaves
    /// them so writes nothing for them, so it reads the same in a build
    /// from before them.
    #[test]
    fn line_style_and_edge_only_default_to_what_there_was() {
        let mut stored: serde_json::Value = serde_json::to_value(Style::rect(Preset::Blue)).unwrap();
        let fields = stored.as_object_mut().unwrap();
        assert!(!fields.contains_key("line_style") && !fields.contains_key("edge_only"), "{fields:?}");
        fields.remove("border");
        let style: Style = serde_json::from_value(stored).unwrap();
        assert_eq!(style.line_style, LineStyle::Solid);
        assert!(style.border && !style.edge_only);

        let chosen = Style { line_style: LineStyle::Dotted, edge_only: true, border: false, ..Style::rect(Preset::Blue) };
        let back: Style = serde_json::from_str(&serde_json::to_string(&chosen).unwrap()).unwrap();
        assert_eq!(back, chosen);

        let look = serde_json::to_string(&ProfileLook::default()).unwrap();
        assert!(!look.contains("poc_style"), "{look}");
        let look: ProfileLook = serde_json::from_str(&look).unwrap();
        assert_eq!(look.poc_style, LineStyle::Solid);
    }

    /// A profile drawing stored before its value area could be set apart
    /// or coloured, and faded by the opacity it had then, draws at the
    /// strength it always did, highlighted in its background's colour; and
    /// a strength set now is the strength itself, with the old fade let go.
    #[test]
    fn a_stored_profile_drawing_keeps_its_look_and_a_new_strength_is_its_own() {
        let mut stored = serde_json::to_value(Style::profile(Preset::Blue)).unwrap();
        if stored.get("profile").is_none() {
            stored["profile"] = serde_json::to_value(ProfileLook::default()).unwrap();
        }
        let look = stored["profile"].as_object_mut().unwrap();
        assert!(!look.contains_key("highlight") && !look.contains_key("value_area_paint"), "{look:?}");
        look.insert("opacity".into(), serde_json::json!(0.5));
        let style: Style = serde_json::from_value(stored).unwrap();
        assert!(style.profile.highlight && style.profile.value_area_paint.is_none());
        assert!((style.profile_alpha() - PROFILE_ALPHA * 0.5).abs() < 1e-12);
        assert_eq!(Style::profile(Preset::Blue).profile_alpha(), PROFILE_ALPHA, "a new one looks as they always did");

        let mut set = style.clone();
        set.set_profile_alpha(1.0);
        assert_eq!((set.alpha, set.profile.opacity, set.profile_alpha()), (1.0, 1.0, 1.0), "0% is solid");
        set.profile.highlight = false;
        set.profile.value_area_paint = Some(Paint::preset(Preset::Ink));
        let back: Style = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!(back, set);
    }

    /// A box's and an ellipse's fill is lighter than it first shipped, its
    /// colour and border the same; a stored configuration nobody changed
    /// takes the new fill, and one somebody did, or a drawing's own style,
    /// keeps the opacity it was given.
    #[test]
    fn the_default_fill_is_lighter_and_a_chosen_one_is_kept() {
        const { assert!(FILL_ALPHA < FIRST_FILL_ALPHA) };
        for preset in Preset::ALL {
            let style = Style::rect(preset);
            assert_eq!(style.alpha, FILL_ALPHA);
            assert_eq!(style.fill, Paint::preset(preset), "the colour is not moved");
            assert!(style.border && style.colour == Paint::preset(preset) && style.width == BORDER_WIDTH, "nor the border");
        }

        let first = |preset| Style { alpha: FIRST_FILL_ALPHA, ..Style::rect(preset) };
        let mut stored = Configurations {
            rect: Preset::ALL.into_iter().map(first).collect(),
            ellipse: Preset::ALL.into_iter().map(first).collect(),
            ..Configurations::default()
        };
        stored.rect[2] = Style { alpha: 0.4, ..first(Preset::ALL[2]) };
        stored.ellipse[4] = Style { alpha: FIRST_FILL_ALPHA, width: 3.0, ..first(Preset::ALL[4]) };
        let read: Configurations = serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
        for n in 1..=CONFIGURATIONS {
            let rect = read.of(Kind::Rect, n).alpha;
            let ellipse = read.of(Kind::Ellipse, n).alpha;
            assert_eq!(rect, if n == 3 { 0.4 } else { FILL_ALPHA }, "box {n}");
            assert_eq!(ellipse, if n == 5 { FIRST_FILL_ALPHA } else { FILL_ALPHA }, "ellipse {n}");
        }

        let mut own = Drawing::new(Kind::Rect, Anchor::new(0, 1.0), Anchor::new(60, 2.0));
        own.config = None;
        own.style = Some(first(Preset::Blue));
        let drawing: Drawing = serde_json::from_str(&serde_json::to_string(&own).unwrap()).unwrap();
        assert_eq!(drawing.style.unwrap().alpha, FIRST_FILL_ALPHA, "an explicit opacity is the user's");
    }

    fn large_box(kind: Kind) -> Projected {
        Projected::new(kind, (100.0, 100.0), (500.0, 400.0))
    }

    /// Taken by its edge alone, a large box or ellipse lets a click inside
    /// it through to the chart and is still taken on its outline, within
    /// the usual reach; off, it is taken anywhere, as it always was.
    #[test]
    fn a_figure_taken_by_its_edge_alone_is_the_charts_inside() {
        for kind in [Kind::Rect, Kind::Ellipse] {
            let anywhere = large_box(kind);
            let edge = large_box(kind).with_edge_only(true);
            assert_eq!(anywhere.hit(300.0, 250.0), Some(Grip::Body), "{kind:?} off is unchanged");
            assert_eq!(edge.hit(300.0, 250.0), None, "{kind:?}: inside is the chart's");
            assert!(!edge.near(300.0, 250.0, PICK_REACH), "{kind:?}: not even near");
            // On its outline, either side of it, inside the reach: a box's
            // top edge, an ellipse's upper left, clear of the grips.
            let (x, y) = match kind {
                Kind::Rect => (220.0, 100.0),
                _ => (300.0 - 200.0 * 0.6, 250.0 - 150.0 * 0.8),
            };
            for dy in [-(PICK_REACH - 2.0), 0.0, PICK_REACH - 2.0] {
                assert_eq!(edge.hit(x, y + dy), Some(Grip::Body), "{kind:?} at {dy}");
            }
            assert_eq!(edge.hit(x, y + PICK_REACH + 4.0), None, "{kind:?}: past the reach inside");
            assert_eq!(edge.hit(x, y - PICK_REACH - 4.0), None, "{kind:?}: past it outside");
            // Its grips are still its grips.
            assert!(edge.hit(500.0, 400.0).is_some());
        }
        // A line has no inside to give away.
        let line = Projected::new(Kind::Line, (0.0, 0.0), (100.0, 100.0)).with_edge_only(true);
        assert!(!line.edge_only);
    }

    /// A box dragged out wholly inside an edge-only figure is a hand
    /// selecting what is in there, not the figure; one across its edge
    /// takes it.
    #[test]
    fn a_selection_inside_an_edge_only_figure_leaves_it_out() {
        for kind in [Kind::Rect, Kind::Ellipse] {
            let edge = large_box(kind).with_edge_only(true);
            assert!(!edge.touches((250.0, 200.0, 100.0, 80.0)), "{kind:?}");
            assert!(large_box(kind).touches((250.0, 200.0, 100.0, 80.0)), "{kind:?} off");
            assert!(edge.touches((50.0, 200.0, 100.0, 80.0)), "{kind:?} across its edge");
        }
    }
}
