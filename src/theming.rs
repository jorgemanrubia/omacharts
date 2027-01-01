//! Choosing a theme and a bar scheme, and making the whole app wear them.
//!
//! On Omarchy the desktop theme is the default for both, and it is followed
//! live: the palette is re-read on a timer and the app repaints when it
//! changes. Everything is overridable in settings, and a custom theme is just
//! a palette somebody saved.
//!
//! "The whole app" is meant literally. The theme's colours are pushed into
//! libadwaita's own named colours, so headers, popovers, lists, dialogs and
//! the chart all come from one palette rather than the chart being a themed
//! island in a default-grey window.

use std::path::PathBuf;

use std::fmt::Write as _;

use omacharts_engine::frame::{GUTTER_WIDTH, RING_WIDTH};
use omacharts_engine::theme::{
    builtin_themes, BarColouring, BarScheme, Mode, Theme, FALLBACK_THEME_ID, OMARCHY_ID,
    THEME_BARS_ID,
};
use omacharts_engine::Ink;
use omacharts_engine::omarchy;

use crate::store::{home, Store};
#[cfg(test)]
use crate::ui::colors;

pub const SETTING_THEME: &str = "theme";
pub const SETTING_BARS: &str = "bar_scheme";

pub struct Theming {
    home: PathBuf,
    /// Rebuilt from the desktop whenever its fingerprint moves.
    omarchy: Option<Theme>,
    omarchy_fingerprint: Option<String>,
    builtin_themes: Vec<Theme>,
    /// Every Omarchy theme installed, each fixed rather than following.
    installed_themes: Vec<Theme>,
    custom_themes: Vec<Theme>,
    theme_id: String,
    scheme_id: String,
    /// The two switches new charts wear over the scheme, up and down
    /// swapped and a hollow rise: the defaults the preferences hold, which
    /// the watchlist, the stylesheet and the bar widget follow, since they
    /// have no chart of their own to follow.
    swapped: bool,
    hollow_up: bool,
    provider: Option<gtk::CssProvider>,
}

impl Theming {
    pub fn load(store: &Store) -> Theming {
        let home = home();
        let omarchy = omarchy::current(&home);
        let omarchy_fingerprint = omarchy::fingerprint(&home);

        // Omarchy's theme is the default when the desktop has one, so a fresh
        // install already matches everything else on screen.
        let default_theme = if omarchy.is_some() { OMARCHY_ID } else { FALLBACK_THEME_ID };

        // The scheme id is kept as written, since an id from before colours
        // lived in themes names a custom scheme to carry over; the switches
        // it implies are read off the same read, not three more.
        let scheme_id = store.setting(SETTING_BARS);
        let look = crate::chart_defaults::stored_colouring_of(store, scheme_id.as_deref());
        let theming = Theming {
            theme_id: store.setting(SETTING_THEME).unwrap_or_else(|| default_theme.to_string()),
            scheme_id: scheme_id.unwrap_or_else(|| THEME_BARS_ID.to_string()),
            swapped: look.swapped,
            hollow_up: look.hollow_up,
            omarchy,
            omarchy_fingerprint,
            builtin_themes: builtin_themes(),
            installed_themes: omarchy::installed(&home),
            custom_themes: store.custom_themes(),
            home,
            provider: None,
        };
        theming
    }

    /// Bar schemes used to carry colours of their own; now a theme does. A
    /// scheme in use whose colours are not the theme's — the blue and orange
    /// one, the classic pair, one somebody made — becomes a copy of the theme
    /// wearing them, so nobody opens the app to different candles. Once: the
    /// setting then names a colouring, and this finds nothing to do.
    ///
    /// Run by the window as it opens, not by every reader: a command that only
    /// asks for colours should not write a theme.
    pub fn carry_over_candle_colours(&mut self, store: &Store) {
        let Some(bars) = legacy_bar_colours(&self.scheme_id)
            .or_else(|| store.legacy_bar_scheme(&self.scheme_id))
        else {
            return;
        };
        self.adopt_legacy_colours(bars, store);
    }

    /// `bars`, from before candle colours belonged to themes, as a theme
    /// wearing them. A scheme with no up body was the hollow look, which is
    /// a switch of the chart's now, worn over the theme's own colours.
    fn adopt_legacy_colours(&mut self, bars: BarScheme, store: &Store) {
        let base = self.theme();
        let name = format!("{} with {}", base.name, bars.name);
        let id = format!("custom-{}", self.scheme_id);
        let hollow = bars.up_fill.len() == 9 && bars.up_fill.ends_with("00");
        let mut theme = base.duplicate(id.clone(), name);
        theme.bars = Some(omacharts_engine::BarScheme { mono: String::new(), ..bars });
        store.save_theme(&theme);
        self.custom_themes = store.custom_themes();
        self.select_theme(&id, store);
        self.select_bar_scheme(BarColouring::Vivid.key(), store);
        if hollow {
            self.hollow_up = true;
            store.set_setting_bool(crate::chart_defaults::SETTING_HOLLOW_UP, true);
        }
    }

    pub fn omarchy_available(&self) -> bool {
        self.omarchy.is_some()
    }

    /// Every theme on offer: the desktop's, then ours, then every Omarchy
    /// theme installed, then the user's.
    pub fn themes(&self) -> Vec<&Theme> {
        self.omarchy
            .iter()
            .chain(self.builtin_themes.iter())
            .chain(self.installed_themes.iter())
            .chain(self.custom_themes.iter())
            .collect()
    }

    /// Every bar scheme on offer. The first is built from the active theme, so
    /// candles match the desktop without the user choosing anything.
    /// The active theme, owned.
    ///
    /// A theme can vanish — Omarchy uninstalled, a custom one deleted from
    /// another window — so this falls back rather than refusing to draw.
    pub fn theme(&self) -> Theme {
        let themes = self.themes();
        themes
            .iter()
            .find(|t| t.id == self.theme_id)
            .or_else(|| themes.first())
            .map(|t| (*t).clone())
            .unwrap_or_else(|| self.builtin_themes[0].clone())
    }

    /// What new charts paint their bars in, and what the watchlist and the
    /// bar widget say up and down in: which palette, Vivid, Soft, Quiet or
    /// Monochrome.
    pub fn colouring(&self) -> omacharts_engine::BarColouring {
        omacharts_engine::BarColouring::from_key(&self.scheme_id).unwrap_or_default()
    }

    /// Whether new charts wear their colouring the other way round, up and
    /// down exchanged.
    pub fn swapped(&self) -> bool {
        self.swapped
    }

    pub fn bar_scheme(&self) -> BarScheme {
        self.bar_scheme_for(&self.theme())
    }

    fn bar_scheme_for(&self, theme: &Theme) -> BarScheme {
        BarColouring::from_key(&self.scheme_id).unwrap_or_default().scheme(theme).worn(self.swapped, self.hollow_up)
    }

    /// The ink the bar widget writes in.
    ///
    /// The desktop's theme, because the widget is drawn on the desktop's
    /// surfaces rather than the window's, with the bar scheme chosen here, so
    /// the panel says up the way the charts do — red, if that is what was
    /// picked. A scheme built from a theme is built from the desktop's: "the
    /// theme's colours" in the bar means the theme the bar is wearing. With
    /// no Omarchy theme there is no bar to draw in, and the window's theme
    /// stands in.
    pub fn bar_widget_ink(&self) -> Ink {
        let theme = self.omarchy.clone().unwrap_or_else(|| self.theme());
        theme.ink(&self.bar_scheme_for(&theme))
    }

    pub fn theme_id(&self) -> &str {
        &self.theme_id
    }

    pub fn scheme_id(&self) -> &str {
        &self.scheme_id
    }

    pub fn select_theme(&mut self, id: &str, store: &Store) {
        self.theme_id = id.to_string();
        store.set_setting(SETTING_THEME, id);
    }

    pub fn select_bar_scheme(&mut self, id: &str, store: &Store) {
        self.scheme_id = id.to_string();
        store.set_setting(SETTING_BARS, id);
    }

    pub fn reload_custom(&mut self, store: &Store) {
        self.custom_themes = store.custom_themes();
    }

    /// Re-read which theme and bar scheme are chosen, for a choice made
    /// outside this process.
    ///
    /// A command from a terminal writes the setting and nothing else; the
    /// window is still wearing whatever it started in, and would write its own
    /// choice back over the new one the next time anything touched it.
    pub fn reload_selection(&mut self, store: &Store) {
        let default_theme = if self.omarchy.is_some() { OMARCHY_ID } else { FALLBACK_THEME_ID };
        self.theme_id = store.setting(SETTING_THEME).unwrap_or_else(|| default_theme.to_string());
        self.scheme_id =
            store.setting(SETTING_BARS).unwrap_or_else(|| THEME_BARS_ID.to_string());
        let look = crate::chart_defaults::stored_colouring(store);
        self.swapped = look.swapped;
        self.hollow_up = look.hollow_up;
        self.reload_custom(store);
    }

    /// Re-read the desktop palette. `true` when something moved and the app
    /// should restyle and repaint.
    ///
    /// Called on a timer rather than from a file watch because Omarchy swaps a
    /// symlinked directory, which is exactly where watches miss changes.
    pub fn poll_omarchy(&mut self) -> bool {
        let fingerprint = omarchy::fingerprint(&self.home);
        if fingerprint == self.omarchy_fingerprint {
            return false;
        }
        self.omarchy_fingerprint = fingerprint;
        self.omarchy = omarchy::current(&self.home);
        true
    }

    /// Push the active theme into libadwaita's named colours.
    pub fn apply(&mut self) {
        let theme = self.theme();

        adw::StyleManager::default().set_color_scheme(match theme.mode {
            Mode::Dark => adw::ColorScheme::ForceDark,
            Mode::Light => adw::ColorScheme::ForceLight,
        });

        let mut css = stylesheet(&theme, &self.bar_scheme());
        css.push_str(&trading_css(&theme, self.swapped()));
        let provider = self.provider.get_or_insert_with(|| {
            let provider = gtk::CssProvider::new();
            if let Some(display) = gtk::gdk::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    // Above the platform stylesheet, so our named colours win.
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
                );
            }
            provider
        });
        provider.load_from_data(&css);
    }
}

/// The two fixed schemes whose colours were not the theme's, as they shipped.
fn legacy_bar_colours(id: &str) -> Option<BarScheme> {
    let (name, up, down) = match id {
        "classic" => ("Classic", "#3fb950", "#f85149"),
        "accessible" => ("Blue / Orange", "#4493f8", "#ff9b50"),
        _ => return None,
    };
    Some(BarScheme {
        id: id.to_string(),
        name: name.to_string(),
        source: omacharts_engine::theme::Source::Custom,
        up: up.to_string(),
        up_fill: up.to_string(),
        down: down.to_string(),
        down_fill: down.to_string(),
        volume_up: up.to_string(),
        volume_down: down.to_string(),
        neutral: "#8b949e".to_string(),
        mono: String::new(),
    })
}

/// How far in from its left edge the window's corner starts its buttons:
/// the `padding-left` of `.window-corner` below, which is what centres the
/// pair on the axis's column, and what the rail's + is placed by. The two
/// change together.
pub(crate) const CORNER_PAD_START: i32 = 8;

/// How far down the window's corner stands its buttons: the `margin-top`
/// and `padding-top` of `.window-corner` below, 2 + 8. The rail's + stands
/// at the same height, beside the toggle. The two change together.
pub(crate) const CORNER_BUTTON_TOP: i32 = 10;

/// How wide a glyph button along the top of the window is: 22 and 2 of
/// padding each side, in the one box they all share below.
pub(crate) const GLYPH_BUTTON: i32 = 26;

/// The trading look's colours as named colours, and the classes written
/// in them; the chart crate's, so a program embedding the chart has them too.
pub use omacharts_chart::theming::trading_css;

/// The app's CSS: libadwaita's named colours, redefined from the theme, plus
/// the few classes we add ourselves.
pub fn stylesheet(theme: &Theme, scheme: &BarScheme) -> String {
    let ui = &theme.ui;
    let frame = theme.frame(scheme);

    // libadwaita's own colours, as the chart crate defines them for any
    // program embedding the chart; ours follow.
    let mut css = omacharts_chart::theming::libadwaita_colours(theme);
    css.reserve(1024);
    let mut define = |name: &str, value: &str| {
        css.push_str(&format!("@define-color {name} {value};\n"));
    };

    // Rising and falling text follows the bar scheme, so a watchlist agrees
    // with the candles beside it.
    define("omacharts_up", &scheme.up);
    define("omacharts_down", &scheme.down);
    // The palette's own red, orange and green, for anything that stands
    // for bad, pending and good rather than for down and up: the data
    // feed's dot wears them. The chart's trouble dot is the same Rose.
    let swatch = |name: &str, otherwise: &str| {
        theme.swatch(name).map(|swatch| swatch.hex.clone()).unwrap_or_else(|| otherwise.to_string())
    };
    define("omacharts_rose", &swatch("Rose", &scheme.down));
    define("omacharts_orange", &swatch("Orange", &ui.accent));
    define("omacharts_green", &swatch("Green", &scheme.up));
    // The palette's warm one, for the agent at work on a dictation: amber,
    // where Omarchy listening is blue.
    define("omacharts_amber", &swatch("Amber", &swatch("Orange", &ui.accent)));

    // The frame around tiled charts. Derived, not taken: the engine explains
    // why in `frame.rs`, and `doc/themes/frames.html` shows the result on
    // every theme.
    define("omacharts_gutter", &frame.gutter);
    define("omacharts_gutter_hover", &frame.gutter_hover);
    define("omacharts_focus", &frame.focus);
    // The chart's price-axis rule, for the corner that stands on it.
    define("omacharts_axis", &ui.axis);

    // The agent at work on a dictation: a glow up from the window's bottom
    // edge, strongest at the edge and gone before the charts' content, which
    // the code fades and breathes; red for a turn that failed. A tint on a
    // light ground carries less than light on a dark one, so it is stronger
    // there.
    let (edge, middle) = match theme.mode {
        Mode::Dark => (0.6, 0.22),
        Mode::Light => (0.9, 0.36),
    };
    for (selector, colour) in [(".agent-glow", "omacharts_amber"), (".agent-glow.failed", "omacharts_rose")] {
        let _ = writeln!(
            css,
            "{selector} {{ background-image: linear-gradient(to top, alpha(@{colour}, {edge}), alpha(@{colour}, {middle}) 35%, alpha(@{colour}, 0)); }}"
        );
    }

    css.push_str(
        "
.change-up { color: @omacharts_up; }
.change-down { color: @omacharts_down; }
.change-flat { opacity: 0.55; }

.numeric { font-feature-settings: 'tnum'; font-variant-numeric: tabular-nums; }

/* A word beside a section's title in Preferences, Beta: quiet, in the
   row's own ink, so it reads on a selected row as on any other. */
.section-tag {
  font-size: 0.7em;
  font-weight: 600;
  padding: 0 6px;
  border-radius: 999px;
  background: alpha(currentColor, 0.12);
  opacity: 0.8;
}

/* The readout above the chart. Tabular figures so values do not jitter as the
   crosshair moves. */
.readout { font-size: 0.85em; }
.readout-symbol { font-size: 1.05em; font-weight: 700; }
.delay-chip {
  font-size: 0.75em;
  padding: 1px 6px;
  border-radius: 6px;
  background: alpha(@card_fg_color, 0.08);
  opacity: 0.75;
}

/* Menus and popovers are one surface. A right-click menu and a
   popover open beside each other often enough that two looks for one kind
   of thing read as two apps. The window's own ground, a hairline edge, a
   soft shadow, and no arrow — that one is set where each popover is built,
   since GTK sizes the arrow in code — because a menu opens at the pointer
   and has nothing to point at. */
popover.menu > contents,
popover.background > contents {
  background-color: @popover_bg_color;
  border: 1px solid alpha(@window_fg_color, 0.10);
  border-radius: 10px;
  box-shadow: 0 6px 18px alpha(black, 0.35), 0 1px 3px alpha(black, 0.2);
}
popover.background:not(.menu) > contents { padding: 6px; }
popover.menu > contents > stack > box,
popover.menu > contents > scrolledwindow > viewport > stack > box { padding: 4px; }
/* A menu row is a rail row: 26px, where Adwaita's 32px and its padding made
   the chart's menu taller than a laptop's chart. The hover is the rail's
   selection, so the row under the pointer reads the way a chosen symbol
   does. */
popover.menu modelbutton {
  min-height: 26px;
  padding: 0 8px 0 6px;
  border-radius: 6px;
}
popover.menu modelbutton:hover,
popover.menu modelbutton:selected { background-color: alpha(@accent_color, 0.22); }
popover.menu modelbutton:active { background-color: alpha(@accent_color, 0.30); }
/* Sections part on a hairline, the one the settings rows use. */
popover.menu separator {
  margin: 4px 6px;
  min-height: 1px;
  background: alpha(@window_fg_color, 0.08);
}
/* The key is a reminder, not part of the name: dim, small, and in the face
   keys are written in, so a column of them lines up. */
popover.menu accelerator {
  font-family: monospace;
  font-size: 0.8em;
  color: alpha(@popover_fg_color, 0.55);
}
/* A choice is a tick in the accent, whether the item is a toggle or one of
   several: a ring beside every option in a submenu is a column of noise
   round the one that matters. */
popover.menu check:checked,
popover.menu radio:checked { color: @accent_color; }
popover.menu radio { border: none; padding: 2px; }
popover.menu radio:checked { -gtk-icon-source: -gtk-icontheme('object-select-symbolic'); }
popover.menu radio:not(:checked) { -gtk-icon-source: none; }

"
    );
    // The pickers', the strip's and the drawing tools' own, which a program
    // embedding them adds too.
    css.push_str(omacharts_widgets::STYLESHEET);
    css.push_str(
        "
/* The chain is a mark, not a button: no frame, no fill. The only time it
   wears anything is under the pointer, which is the moment you are about to
   click it. */
.legend-link,
.legend-link:hover,
.legend-link:checked {
  background: none;
  background-image: none;
  border: none;
  box-shadow: none;
  outline: none;
}
/* A row of the header's hand-built lists. */
.link-row {
  padding: 3px 10px;
  min-height: 0;
  border-radius: 5px;
  font-size: 0.9em;
}
.link-row:hover { background: alpha(currentColor, 0.09); }

/* The symbol over the chart is a button, because clicking the name of the
   thing you are looking at to change it is the shortest route there is — but
   it should read as the title it replaced until you reach for it. */
.legend-symbol {
  background: none;
  border: none;
  box-shadow: none;
  padding: 0 4px;
  min-height: 0;
}
.legend-symbol:hover { background: alpha(currentColor, 0.12); }
/* The chart's title, centred over it: the symbol's button, its words left
   undrawn while there are none, the room kept so the pointer can find it,
   and under the pointer a quiet Add title. Typed into, the entry wears no
   field: the same words, at the same weight, with a caret in them. */
.chart-title.chart-title-untitled label { opacity: 0; transition: opacity 120ms ease-out; }
.chart-title.chart-title-untitled:hover label { opacity: 0.5; font-weight: 400; }
/* Untitled, it spans the top of the chart: the words answer the pointer, not
   a wash the width of the chart. */
.chart-title.chart-title-untitled:hover { background: none; }
entry.chart-title-entry {
  background: alpha(currentColor, 0.12);
  border: none;
  box-shadow: none;
  outline: none;
  padding: 0 4px;
  min-height: 0;
  border-radius: 5px;
}
entry.chart-title-entry > text { margin: 0; }

/* The legend sits over the drawing, and the drawing is the point. The gear
   and the chain strike the maximize corner's bargain: not there until the
   pointer is on the chart. The link's infinity sign wears the gear's light
   ink: at full strength for a linked chart, barely there for an unlinked
   one. */
.legend-gear,
.chart-pane .legend-link {
  opacity: 0;
  transition: opacity 120ms ease-out;
}
.chart-pane:hover .legend-gear { opacity: 0.6; }
.chart-pane:hover .legend-link.quiet { opacity: 0.25; }
.chart-pane:hover .legend-link:not(.quiet) { opacity: 1; }
.chart-pane:hover .legend-gear:hover,
.chart-pane:hover .legend-link:hover { opacity: 1; }
/* The data feed's dot, beside the chart's name: eight pixels across, so it
   is a light and not a stray wick, in the palette's red, orange or green
   for not connected, connecting and connected. The button around it is
   the same flat button the resolution is, and with one feed to be on it
   has nothing to open and no hover to promise one. */
.feed-dot {
  min-width: 8px;
  min-height: 8px;
  border-radius: 4px;
  background: @omacharts_rose;
}
.feed-dot.connecting { background: @omacharts_orange; }
.feed-dot.connected { background: @omacharts_green; }
.feed-warning { color: @omacharts_rose; }
/* Buy and Sell in the header: the line's own flat buttons, in the trading
   colours, a word each, with the hover wash the others have. */
.trade-button { padding: 2px 6px; min-width: 0; min-height: 0; font-weight: bold; }
.feed-part > button { padding: 2px 6px; min-width: 0; }
/* First on the line, the button reaches into the legend's margin so the
   dot's centre is the legend dots' centre, and keeps only a pixel past the
   dot on its right so the symbol starts where the legend's names do: the
   dot's box, the row's gap and the name's edge of every legend row (see
   pane::legend_row), here the dot, this pixel, the line's spacing and the
   symbol button's own padding. */
.feed-part.lead { margin-left: -3px; }
.feed-part.lead > button { padding-right: 1px; }
/* With nothing to open, GTK makes the button insensitive, and an
   insensitive button is drawn faded: the dot is the same light either way,
   only without the hover. */
.feed-part.inert > button:hover { background: none; }
.feed-part.inert > button:disabled,
.feed-part.inert > button:disabled > * { opacity: 1; filter: none; }

/* A hidden layer's glyph, on every chart and in every state: a bare chart
   with nothing saying why reads as one whose data never came. */
.legend-hidden { opacity: 0.75; }
.legend-hidden:hover { opacity: 1; }

/* The maximize corner is the bargain the gear strikes: it is not there at
   all until the pointer is on the chart, which is also the only moment it
   could be clicked. Four charts with a permanent button in each
   corner is four more things between you and the prices. */
.pane-expand {
  opacity: 0;
  background: none;
  background-image: none;
  border: none;
  box-shadow: none;
  transition: opacity 120ms ease-out;
}
.chart-pane:hover .pane-expand { opacity: 0.45; }
.chart-pane:hover .pane-expand:hover { opacity: 1; }
/* All three wait for a hand on the mouse: after the keyboard moves the
   focus, the window hushes them until the pointer moves, whatever it
   happens to be resting over. */
.hushed .chart-pane:hover .legend-gear,
.hushed .chart-pane:hover .legend-gear:hover,
.hushed .chart-pane:hover .legend-link,
.hushed .chart-pane:hover .legend-link:hover,
.hushed .chart-pane:hover .pane-expand,
.hushed .chart-pane:hover .pane-expand:hover { opacity: 0; }

/* The window's own controls — the watchlist toggle and the main menu — sit
   in the top-right corner, over whatever is there, instead of on a header
   bar. A header bar is a 47px band across the whole window; it held two
   buttons, a close button the window manager already provides for, and a
   title every chart writes in its own corner, and the band cost the charts
   that height. This is the HIG's overlaid-controls pattern: controls over
   content, attached to the window's edge, quiet until the pointer is near
   them. The box is also the window's drag handle, so the blank space at its
   start is what a header bar would have offered to be grabbed by.

   Three more pixels on top than below put the buttons on the line a chart
   writes its symbol and resolutions on, rather than above it. The window
   holds the box to the price axis's width, so its left edge is the axis's
   rule; see `CORNER_WIDTH`. Inside it, the two buttons touch and stand
   centred on the axis's column, more padding at the start than at the end
   because the end has the box's margin beyond it; the start is
   `CORNER_PAD_START`, which the rail's + is placed by, and its top edge is
   `CORNER_BUTTON_TOP`.

   It stands a focus ring's width in from the window's edges: in a split the
   chart under it wears that ring, and a ground laid over the ring cut a
   notch out of the one thing saying which chart keys go to. */
.window-corner {
  margin: 2px 2px 0 0;
  padding: 8px 4px 7px 8px;
}
/* The ground the cluster stands on, for the half of the time it needs one.
   The chart draws its price axis right up into this corner — the last price is
   a filled tag, and a gridline label lands here as often as not — and two
   translucent things in the same pixels read as neither of them. Being on top
   is something a control has to look like, not only something it is.

   The chart's own colour rather than a panel colour: over an empty stretch of
   chart there is nothing to see, and where it does cover something it reads as
   the corner being cut out of the drawing rather than as a card laid on it.
   Translucent was tried first and is worse — a tenth of a filled price tag is
   a smudge under the icons, which is the same two-things-one-pixel problem in
   a quieter voice.

   Square, with the axis's rule down its left edge: it stands exactly on the
   axis's column, so the rule runs on up to the window's edge instead of
   stopping short under the buttons, and the corner reads as the top of the
   axis rather than a card laid across it.

   Only while the corner is over a chart. Over the rail there is nothing
   behind it to separate from: the rail's header has already stepped down out
   from under it, and a patch of the chart's colour there would be a square of
   the wrong grey. The window adds the class, because only it knows which. */
.window-corner.over-chart {
  background: @view_bg_color;
  box-shadow: inset 1px 0 @omacharts_axis;
}
/* While a picker dims a chart, no ground: it is the chart's colour undimmed,
   and over the shade it was a lit square in the corner. */
.picking .window-corner.over-chart { background: none; }
/* The drawing tools' toggle, in the bottom-left corner at the time axis's
   height, and the trading panel's, in the bottom-right under the prices:
   quiet while what each opens is shut, at the corners' usual strength
   while it is open, full under the pointer. It is each toggle's own state
   that says which. One rule, so the two cannot drift apart. */
button.tools-toggle:not(:checked),
button.trading-toggle:not(:checked) { opacity: 0.25; }
button.tools-toggle:hover,
button.trading-toggle:hover,
button.trading-sync:hover { opacity: 1; }
/* Quiet until the pointer is near: on the buttons rather than the box, which
   is what leaves the ground at its own strength. */
.window-corner button,
button.tools-toggle,
button.trading-toggle,
button.trading-sync {
  opacity: 0.75;
  transition: opacity 120ms ease-out;
}
.window-corner:hover button { opacity: 1; }
/* The main menu's dot: an error dismissed from the corner notice and not
   yet read in the Log. Drawn on the button rather than a widget beside it,
   so a window with nothing unread has nothing more in it. */
menubutton.main-menu.unread > button {
  opacity: 1;
  background-image: radial-gradient(circle 3px at 74% 28%, @error_color 99%, transparent 100%);
}

/* The corner notice, over the bottom-left of the charts. */
.log-notice { padding: 8px 8px 8px 14px; margin: 0 0 0 0; }
/* The Log's rows: room between them, and none taken from the text. */
.log-list > row { padding: 6px 12px; }

/* A configuration row in the drawing's menu: a menu item's own measure,
   with a picture where the glyph would be. */
.drawing-config-row { padding: 4px 10px; min-height: 0; border-radius: 6px; }
/* The arrowhead row: four pictures side by side in a menu row, the one in
   use ringed. Tight, because four of them and a key have to fit the width a
   menu item already has. */
.drawing-head-row { padding: 2px 10px; }
.drawing-head-cell { padding: 2px; min-width: 0; min-height: 0; border-radius: 5px; opacity: 0.75; }
.drawing-head-cell:hover { opacity: 1; }
.menu-choice { padding: 2px 6px; min-width: 0; min-height: 0; border-radius: 5px; font-size: 0.9em; }
",
    );
    // Typing on the chart, which the chart styles itself.
    css.push_str(omacharts_chart::STYLESHEET);
    css.push_str(
        "/* The corner sits over the rail when the rail is open, which is where the
   HIG puts a sidebar's menu (above the sidebar list), so the rail's band
   steps down out from under it. The band is the corner's height: a 26px
   button with 8px of padding above and 7px below, two pixels in from the
   window's edge, 43 in all. The step is 37 of that, to a pixel under the
   buttons.

   Under the step, the band's six pixels more, so the separator under the
   band clears the corner's hover pill and the name's descenders rather than
   touching them. The column headings used to fill this band; they are gone, and the
   band is as short as it can be without the line crowding what is above. */
.rail-header { margin-top: 37px; min-height: 6px; }

/* The two states of one mark on the heading row: where a column being
   dragged would land, and which boundary the pointer could drag to resize.
   Both are the colour the headings are written in — the window's foreground
   at the dimming Adwaita gives a `.dim-label` — so the mark belongs to the
   row rather than sitting on top of it. The hover one is the same grey,
   quieter, because it is the same thing not yet happening. */
/* The mark that says where a dragged column or symbol will land, in the
   colour the rail's own text is written in — the theme's foreground, which
   is what `window_fg_color` and `sidebar_fg_color` are both defined from —
   so it belongs to the row rather than sitting on top of it. */
.column-drop { border-radius: 1px; background: alpha(@window_fg_color, 0.42); }

/* And lying down, between the symbols, for the same reason: a line where
   the dragged one will be inserted says more than a frame round whichever
   row the pointer happens to be over, so the rows lose the frame. */
.row-drop { border-radius: 1px; background: alpha(@window_fg_color, 0.42); }
/* Nothing lights up under a drag. The row the pointer happens to be over
   is not where the thing is going — the line is — and a box drawn round it
   says otherwise, as well as giving the line an edge to look misaligned
   against. Hover only: a row that was selected before the drag stays
   selected through it. */
.dragging row:hover {
  background: none;
  background-image: none;
  box-shadow: none;
}

/* One line a symbol. Adwaita's sidebar row is 36px tall, sized for an icon
   beside a label, and a row here is one line of text; at that height a list
   of thirty did not fit on a laptop's screen. The radius comes down with the
   height, or a selected row reads as a pill. */
.navigation-sidebar > row.symbol-row,
.navigation-sidebar > row.list-row {
  min-height: 26px;
  margin-bottom: 1px;
  border-radius: 6px;
}

/* The box naming a new watchlist is the row it will become: edge to edge
   across it, its text where a list's name starts (the row's own 8px and the
   12 a list row's name stands in by). */
.navigation-sidebar > row.new-list { padding: 0; }
.navigation-sidebar > row.new-list entry { padding-left: 20px; }

/* The chart's symbol, in the accent, filled. Adwaita marks it with a tenth
   of the foreground and lays its keyboard-focus ring on top, the accent at
   half strength: on a dark theme that is a grey-blue frame round a row
   barely lighter than its neighbours. Arrows move the selection with the
   focus, so the fill already says where the keys are and the ring goes —
   except on a row the focus reached without selecting it. */
.navigation-sidebar > row.symbol-row:selected {
  background-color: alpha(@accent_color, 0.22);
}
.navigation-sidebar > row.symbol-row:selected:hover {
  background-color: alpha(@accent_color, 0.28);
}
.navigation-sidebar > row.symbol-row:selected:focus-visible {
  outline: none;
}

/* The fold arrow on a section's header, at the height of the title beside
   it, so a header is no longer the tallest row in a rail of one-line rows. */
.section-fold { min-height: 0; min-width: 0; padding: 2px 4px; }

/* The lists put in order by dragging one entry onto another — a chart's
   indicators and header, the chartbook tabs. The frame GTK draws round the
   entry under the pointer says onto this; the drop puts the dragged one
   next to it, so the frame goes and a line on the edge it will land against
   takes its place, in the accent the frame was drawn in. Inset, so it is
   drawn inside the entry and moves nothing. */
.drop-marked:drop(active) {
  outline: none;
  box-shadow: none;
  background-image: none;
}
row.drop-marked.drop-before { box-shadow: inset 0 2px @accent_bg_color; }
row.drop-marked.drop-after { box-shadow: inset 0 -2px @accent_bg_color; }
/* Square on the marked side, or a tab's rounded corners bend the line into
   a bracket. */
:not(row).drop-marked.drop-before {
  box-shadow: inset 2px 0 @accent_bg_color;
  border-top-left-radius: 0;
  border-bottom-left-radius: 0;
}
:not(row).drop-marked.drop-after {
  box-shadow: inset -2px 0 @accent_bg_color;
  border-top-right-radius: 0;
  border-bottom-right-radius: 0;
}

.symbol-row:drop(active),
.section-row:drop(active) {
  outline: none;
  box-shadow: none;
  background: none;
  background-image: none;
}

/* The tick is the whole of the answer, so the headings do not also wear the
   frame GTK draws around a drop target. Only this row: the symbols below
   keep theirs, which is how you can tell a dropped symbol will land. */
.column-headings:drop(active) {
  outline: none;
  box-shadow: none;
  background: none;
  background-image: none;
}

/* The watchlist's name, in the band the corner controls already reserved,
   after the button that steps out to every list. Bold at the rail's own size:
   it is the title of what the rail is showing. */
.rail-title { font-weight: bold; }

/* The pencil and the bin a list's row shows under the pointer, held inside
   the row's height so the row does not grow when they appear. */
button.list-row-action { min-height: 0; min-width: 0; padding: 3px; }

/* A way back to a default, without shouting about it. */
.subtle-link {
  font-size: 0.85em;
  opacity: 0.6;
  padding: 2px 6px;
  min-height: 0;
}
.subtle-link:hover { opacity: 1; }
.subtle-link:disabled { opacity: 0.25; }

/* The two offers an empty rail makes. Bigger than a row on purpose: this is
   the first thing somebody sees after making a watchlist, and it should read
   as an invitation with some presence rather than as a caption apologising
   for the space. Buttons, so the keyboard can reach them, but Adwaita draws
   button text bold and bold here would shout. Only ever opacity on the text's
   own colour, so light and dark need no separate answer. */
.rail-empty-action {
  font-weight: normal;
  font-size: 1.05em;
  opacity: 0.7;
  padding: 10px 8px;
  min-height: 0;
  background: none;
  background-image: none;
  border: none;
  box-shadow: none;
  transition: opacity 120ms ease-out;
}
/* The sentence the block is built around, at the offers' own size so it does
   not read as a footnote to them. */
.rail-empty-blurb { font-size: 1.05em; }

.rail-empty-action:hover,
.rail-empty-action:focus-visible {
  opacity: 1;
  background: alpha(currentColor, 0.10);
  border-radius: 8px;
}

/* Keys read as keys. */
.keycap {
  font-size: 0.85em;
  font-feature-settings: 'tnum';
  padding: 2px 8px;
  border-radius: 6px;
  background: alpha(@card_fg_color, 0.08);
  border: 1px solid alpha(@card_fg_color, 0.10);
}

/* The desk row, along the top, and only once there is a second desk to
   switch to. The chartbook strip's elder: the same quiet pills on the same
   ground with one hairline between them and the charts, but a size up, in
   the weight of a title, and with the only accent in either row on the desk
   you are in — the wash a selected symbol wears in the rail, ringed, because
   a desk is the bigger choice. Everything below the row belongs to that
   desk, so the row runs the window's whole width, rail included. */
.desk-bar {
  /* 3 + 22 + 3, and the hairline: 29 pixels, five more than the strip. */
  padding: 3px 4px 3px 3px;
  border-bottom: 1px solid alpha(currentColor, 0.08);
}
/* Where the row runs on past its edge, it fades into the ground rather than
   being cut: GTK's own undershoot, so nothing has to watch the scrolling. */
.desk-scroller undershoot.left,
.desk-scroller undershoot.right {
  background-size: 24px 100%;
  background-repeat: no-repeat;
}
.desk-scroller undershoot.left {
  background-image: linear-gradient(to right, @window_bg_color, alpha(@window_bg_color, 0));
  background-position: left;
}
.desk-scroller undershoot.right {
  background-image: linear-gradient(to left, @window_bg_color, alpha(@window_bg_color, 0));
  background-position: right;
}

/* One desk. The glyph buttons' box — 22 pixels, the same rounding — so the +
   beside it and the corner's buttons below are the same furniture. One
   weight whether it is the desk you are in or not, or the row would shuffle
   sideways at every switch. */
.desk-tab {
  min-height: 22px;
  padding: 0 10px;
  border-radius: 6px;
  font-size: 0.9em;
  font-weight: 600;
  transition: background-color 120ms ease-out, box-shadow 120ms ease-out;
}
/* The quiet is on the name, not the tab, so the focus ring keeps its
   strength on a desk you are not in. */
.desk-tab > .desk-name {
  opacity: 0.55;
  transition: opacity 120ms ease-out;
}
.desk-tab:hover { background-color: alpha(currentColor, 0.07); }
.desk-tab:hover > .desk-name { opacity: 0.85; }
.desk-tab:active { background-color: alpha(currentColor, 0.12); }

/* The desk you are in. */
.desk-tab.active {
  background-color: alpha(@accent_color, 0.16);
  box-shadow: inset 0 0 0 1px alpha(@accent_color, 0.38);
}
.desk-tab.active > .desk-name { opacity: 1; }
.desk-tab.active:hover { background-color: alpha(@accent_color, 0.22); }
.desk-tab.active:active { background-color: alpha(@accent_color, 0.28); }

/* Reached with Tab. Inside the pill, so the ring moves nothing and is not
   clipped by the row's edge. */
.desk-tab:focus-visible {
  outline: 2px solid alpha(@accent_color, 0.75);
  outline-offset: -2px;
}

/* The one being dragged stays where it was, faded, until it lands. Where it
   will land is `.drop-marked`'s line, as on the chartbook strip. */
.desk-tab.dragging { opacity: 0.4; }

/* Being renamed: the chart's ground under the text and a full-strength ring,
   in the pill's own box, so the row does not jump when it starts or ends. */
.desk-tab.renaming {
  background-color: @view_bg_color;
  box-shadow: inset 0 0 0 1px @accent_color;
}
.desk-rename {
  font-size: inherit;
  font-weight: inherit;
  min-height: 0;
  padding: 0;
}

/* One more desk. Past the row's end rather than inside it, so it stays put
   when the row scrolls. */
button.desk-add {
  min-width: 22px;
  min-height: 22px;
  padding: 0;
  margin-left: 4px;
  border-radius: 6px;
  -gtk-icon-size: 12px;
  opacity: 0.45;
  transition: opacity 120ms ease-out, background-color 120ms ease-out;
}
button.desk-add:hover { opacity: 1; background-color: alpha(currentColor, 0.12); }
button.desk-add:active { background-color: alpha(currentColor, 0.18); }
button.desk-add:focus-visible {
  opacity: 1;
  outline: 2px solid alpha(@accent_color, 0.75);
  outline-offset: -2px;
}

/* The main menu, at the row's far end while there is a row. In the row's own
   box rather than the corner's, which is four pixels taller, and centred over
   the watchlist toggle, which has the menu's place in the corner below. */
.desk-bar > .main-menu { margin: 0 4px 0 8px; }
.desk-bar > .main-menu > button {
  min-width: 22px;
  min-height: 22px;
  padding: 0;
  border-radius: 6px;
  opacity: 0.75;
  transition: opacity 120ms ease-out;
}
.desk-bar > .main-menu > button:hover { opacity: 1; background: alpha(currentColor, 0.12); }
.desk-bar > .main-menu > button:checked { opacity: 1; background: alpha(currentColor, 0.15); }

/* The chartbook strip, along the bottom, and only once there is a second
   book to switch to. A status line rather than a tab bar: the window manager
   puts its workspaces on a thin band at an edge and so does this, which is
   the idiom an Omarchy user reads without thinking. The bottom rather than
   the top because the top was given back to the charts when the header bar
   went, and because the time axis is already down here — the eye is not
   pulled off the prices to find it. One hairline above it, and nothing else:
   at this height a border on every side is a box, and a box is furniture. */
/* The trading panel under the charts, set like the strip: one hairline
   above it, and its tables in the rail's quiet type. */
.trading-panel {
  border-top: 1px solid alpha(currentColor, 0.08);
}
.trading-tabs {
  padding: 3px 6px;
}
.trading-table {
  padding: 4px 12px 8px 12px;
  font-size: 0.9em;
}
.trading-heading {
  opacity: 0.55;
  font-size: 0.85em;
}
.trading-table button {
  padding: 0 8px;
  min-height: 22px;
}
.chartbook-strip {
  /* No padding on the left: the first tab sits flush with the window's
     edge, the way a tab on a drawer does. */
  padding: 1px 4px 1px 0;
  border-top: 1px solid alpha(currentColor, 0.08);
}
.chartbook-tab {
  padding: 2px 10px;
  margin: 1px;
  border-radius: 5px;
  font-size: 0.82em;
  opacity: 0.45;
  transition: opacity 120ms ease-out, background-color 120ms ease-out;
}
.chartbook-tab:hover { opacity: 0.8; background: alpha(currentColor, 0.06); }
/* The one you are in is the only one at full strength, which is the whole
   job of the strip — the rest are there to say they exist. */
.chartbook-tab.active { opacity: 1; background: alpha(currentColor, 0.10); }
/* The computer trading goes through: at full strength for as long as it is
   there, and in the warning's colour while it is not. */
.trading-host { padding: 2px 8px; font-size: 0.82em; -gtk-icon-size: 12px; }
.trading-host.lost { color: @error_color; font-weight: 600; }
.chartbook-rename {
  font-size: 0.82em;
  min-height: 0;
  padding: 0 4px;
  margin: 0;
}

.legend-row { padding: 0 0 1px 1px; }
.legend-indicator { font-size: 0.78em; opacity: 0.75; }
.legend-indicator-hidden { opacity: 0.35; text-decoration: line-through; }
/* The indicator selected on the chart: its name at full strength. Its dot
   wears a ring, which the dot draws. */
.legend-row.selected .legend-indicator { opacity: 1; }
.legend-button {
  opacity: 0;
  min-width: 18px;
  min-height: 18px;
  padding: 0;
  -gtk-icon-size: 12px;
}
.legend-row:hover .legend-button { opacity: 0.55; }
.legend-button:hover { opacity: 1; }

/* Markets compared on the chart, in the order they were added: the
   symbol, then its change in figures that keep their width as they move
   under the pointer. */
.compare-legend { margin-bottom: 2px; }
.compare-symbol { font-size: 0.78em; font-weight: 600; opacity: 0.85; }
.compare-value { font-size: 0.78em; font-feature-settings: 'tnum'; opacity: 0.85; }
.compare-pin { font-size: 0.78em; opacity: 0.6; }
/* The way back from a pinned base is always there, quietly: it is the
   only sign the pin can be taken off. */
.legend-button.compare-unpin { opacity: 0.55; }
.legend-button.compare-unpin:hover { opacity: 1; }
/* Asked for and not answered yet, or answered with a failure. */
.legend-row.compare-pending { opacity: 0.45; transition: opacity 160ms ease-out; }

/* One box for every glyph button along the top of the window: a chart's
   link, gear and maximize, the window's toggle and menu, the rail's list
   button and +. They stand in a row and light under the same pointer, so
   three sizes and three corner radii in it read as three apps. 26px
   around a 16px icon, the same rounding, the same wash on hover, and a
   firmer one for the one that is on. Last in the sheet, so it settles each
   one's size whatever its own rule says. */
.window-corner button,
button.tools-toggle,
button.trading-toggle,
button.trading-sync,
.legend-link,
.legend-gear,
.pane-expand,
button.rail-switcher,
button.rail-add {
  min-width: 22px;
  min-height: 22px;
  padding: 2px;
  border-radius: 6px;
}
.window-corner button:hover,
button.tools-toggle:hover,
button.trading-toggle:hover,
button.trading-sync:hover,
.legend-link:hover,
.legend-gear:hover,
.chart-pane:hover .pane-expand:hover,
button.rail-switcher:hover,
button.rail-add:hover { background: alpha(currentColor, 0.12); }
.window-corner button:checked,
button.tools-toggle:checked,
button.trading-toggle:checked,
button.rail-switcher.open { background: alpha(currentColor, 0.15); }
.window-corner button:checked:hover,
button.tools-toggle:checked:hover,
button.trading-toggle:checked:hover,
button.rail-switcher.open:hover { background: alpha(currentColor, 0.2); }
/* At the time axis's height both corner toggles have its 24 pixels to
   stand in: no padding above or below them, so each is the glyph's 22 tall
   and clear of the axis's rule above. */
button.tools-toggle,
button.trading-toggle { padding-top: 0; padding-bottom: 0; }
",
    );

    // Tiled charts borrow the window manager's idiom, since an Omarchy user
    // reads it without thinking: panes sit on a gap, the focused one wears a
    // thin border in the accent, and nothing else is drawn.
    let _ = write!(
        css,
        "
/* The gap between two charts is the window surface showing through, the way
   the gap between two windows shows the desktop, and it is also the handle
   that resizes them. libadwaita gives a wide handle a hairline along each of
   its edges, as inset shadows in its own border colour, which under a
   chart's time axis reads as a hairline, a band and a second hairline: a
   double separator. The shadows go, so the handle is one band of one colour.
   It stays wide because the band is then the whole hit area; the narrow
   handle is grabbed through an invisible extension over the first pixels of
   the charts beside it, which is exactly where the focus ring is. */
paned.chart-split > separator {{
  min-width: {gutter}px;
  min-height: {gutter}px;
  margin: 0;
  padding: 0;
  border: none;
  box-shadow: none;
  background: @omacharts_gutter;
  transition: background-color 120ms ease-out;
}}
paned.chart-split > separator:hover,
paned.chart-split > separator:active {{ background-color: @omacharts_gutter_hover; }}

/* The focused pane is the one keys, menus and the symbol search act on, so
   with four charts open it has to be told apart at a glance: a ring inside
   its edge, in the accent's hue at a lightness the engine chooses so that it
   is seen the same amount on every theme and is never the colour of the
   axis, the crosshair or a candle. Every pane carries the border, in the
   chart's own colour when unfocused, so focus moving between panes changes a
   colour and not a layout. Only inside a split: a chart on its own has
   nothing to be told apart from. */
.chart-pane {{
  background-color: @view_bg_color;
  border: {ring}px solid transparent;
}}
.chart-split .chart-pane.focused {{ border-color: @omacharts_focus; }}
/* A chart picked up by its symbol or title fades where it stood, and gives
   its ring to the placeholder, drawn in the same colour where it will land:
   one ring on screen, and it is where the chart is going. */
.chart-split .chart-pane.lifted {{ opacity: 0.4; border-color: transparent; }}
.chart-drop {{ color: @omacharts_focus; }}
/* GTK outlines whatever a drag is over; here the placeholder already says
   where the chart is going, and a second ring round all of them says
   nothing. */
.chart-drop-host:drop(active) {{ box-shadow: none; outline: none; }}
/* In the hand, the symbol and its resolution in the header's own type, on a
   chip of the popover's ground, raised off the charts it is carried over. */
.chart-drag-chip {{
  padding: 4px 10px;
  border-radius: 6px;
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: 1px solid alpha(@window_fg_color, 0.15);
  box-shadow: 0 2px 8px alpha(black, 0.28);
  font-weight: 600;
}}
/* While a picker is open every chart fades, and the one it will change
   wears the ring twice as wide: a second ring inside the border, as an
   outline, so nothing inside the pane moves. */
.chart-split .chart-pane.picked {{
  border-color: @omacharts_focus;
  outline: {ring}px solid @omacharts_focus;
  outline-offset: -{double}px;
}}
/* The drawing tools stand beside the charts on the window's own ground,
   with the ring's width of it before the tools, which the toggle at their
   foot centres under, open or shut. Their edge against the charts is the rail's against
   them: Adwaita's paned separator, a sixth of the text colour over the
   window's ground. */
.drawing-tools {{
  background: @window_bg_color;
  padding: {ring}px 0 0 {ring}px;
  box-shadow: inset -1px 0 alpha(@window_fg_color, 0.15);
}}
",
        gutter = GUTTER_WIDTH,
        ring = RING_WIDTH,
        double = 2 * RING_WIDTH,
    );
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signed P&L is written in the trading look's profit and loss, which
    /// the switch turns round and the colouring does not.
    #[test]
    fn profit_and_loss_are_named_colours_from_the_trading_look() {
        let theme = &builtin_themes()[0];
        let bars = omacharts_engine::theme::theme_bars(theme);
        let css = trading_css(theme, false);
        assert!(css.contains(&format!("@define-color omacharts_profit {};", bars.up)), "{css}");
        assert!(css.contains(&format!("@define-color omacharts_loss {};", bars.down)), "{css}");
        assert!(css.contains(".pnl-gain { color: @omacharts_profit; }"));
        let red_up = trading_css(theme, true);
        assert!(red_up.contains(&format!("@define-color omacharts_profit {};", bars.down)), "{red_up}");
        // A side and a position are the theme's Blue and Amber, never money's
        // colours, so the header's Buy and Sell match the chart's entries.
        let (blue, amber) = (&theme.swatch("Blue").unwrap().hex, &theme.swatch("Amber").unwrap().hex);
        assert!(css.contains(&format!("@define-color omacharts_buy {blue};")), "{css}");
        assert!(css.contains(&format!("@define-color omacharts_sell {amber};")), "{css}");
        assert!(css.contains(&format!("@define-color omacharts_long {blue};")), "{css}");
        assert!(css.contains(&format!("@define-color omacharts_short {amber};")), "{css}");
        assert!(css.contains(".trade-buy { color: @omacharts_buy; }") && css.contains(".trade-short { color: @omacharts_short; }"));
    }

    #[test]
    fn the_stylesheet_redefines_the_platform_colours() {
        let theme = &builtin_themes()[0];
        let css = stylesheet(theme, &omacharts_engine::theme::theme_bars(theme));
        for name in [
            "window_bg_color",
            "view_bg_color",
            "headerbar_bg_color",
            "card_bg_color",
            "popover_bg_color",
            "accent_bg_color",
            "borders",
        ] {
            assert!(css.contains(&format!("@define-color {name} ")), "missing {name}");
        }
        assert!(css.contains(&theme.ui.background));
        assert!(css.contains(&theme.ui.accent));
        assert!(css.contains("@define-color omacharts_up "));
        assert!(css.contains("@define-color omacharts_down "));
        // The marks on the heading row are the headings' own colour rather
        // than a colour of their own.
        assert!(css.contains(".column-drop { border-radius: 1px; background: alpha(@window_fg_color"));
        // The headings carry the drop tick alone; a frame as well is noise.
        assert!(css.contains(".column-headings:drop(active)"));
        assert!(css.contains(".symbol-row:drop(active)"));
        assert!(css.contains(".section-row:drop(active)"));
        assert!(css.contains(".dragging row:hover"));
        // The drawing tools' toggle and the trading panel's are quiet
        // while what they open is shut, by one rule.
        assert!(css.contains(
            "button.tools-toggle:not(:checked),\nbutton.trading-toggle:not(:checked) { opacity: 0.25; }"
        ));
    }

    #[test]
    fn the_frame_is_styled_from_the_engines_colours_and_widths() {
        let theme = &builtin_themes()[0];
        let scheme = omacharts_engine::theme::theme_bars(theme);
        let css = stylesheet(theme, &scheme);
        let frame = theme.frame(&scheme);
        for (name, value) in [
            ("omacharts_gutter", &frame.gutter),
            ("omacharts_gutter_hover", &frame.gutter_hover),
            ("omacharts_focus", &frame.focus),
        ] {
            assert!(css.contains(&format!("@define-color {name} {value};")), "missing {name}");
        }
        assert!(css.contains(&format!("min-width: {GUTTER_WIDTH}px;")));
        assert!(css.contains(&format!("border: {RING_WIDTH}px solid transparent;")));
        // Only a split shows focus; a lone chart has nothing to be told from.
        assert!(css.contains(".chart-split .chart-pane.focused { border-color: @omacharts_focus; }"));
        // And the wide handle's two hairlines are gone.
        assert!(css.contains("box-shadow: none;"));
    }

    /// A menu and a popover are one surface, and a menu row is a rail row.
    #[test]
    fn menus_and_popovers_share_one_surface() {
        let theme = &builtin_themes()[0];
        let css = stylesheet(theme, &omacharts_engine::theme::theme_bars(theme));
        assert!(css.contains("popover.menu > contents,\npopover.background > contents {"));
        assert!(css.contains("popover.menu modelbutton {\n  min-height: 26px;"));
        assert!(css.contains("popover.menu accelerator {\n  font-family: monospace;"));
    }

    #[test]
    fn accent_text_contrasts_with_the_accent() {
        assert_eq!(colors::readable_on("#ffffff"), "#000000");
        assert_eq!(colors::readable_on("#0d1117"), "#ffffff");
    }

    #[test]
    fn omarchy_is_the_default_when_present_and_midnight_when_not() {
        // Exercised through Theming::load against a store with no settings,
        // which is the only place the choice is made.
        let store = Store::memory().unwrap();
        let theming = Theming::load(&store);
        let expected = if omarchy::available(&home()) { OMARCHY_ID } else { FALLBACK_THEME_ID };
        assert_eq!(theming.theme_id(), expected);
        assert_eq!(theming.scheme_id(), THEME_BARS_ID);
    }

    #[test]
    fn a_missing_theme_falls_back_rather_than_panicking() {
        let store = Store::memory().unwrap();
        store.set_setting(SETTING_THEME, "deleted-by-another-window");
        let theming = Theming::load(&store);
        assert!(!theming.theme().id.is_empty());
    }

    #[test]
    fn a_scheme_with_colours_of_its_own_becomes_a_theme_wearing_them() {
        let store = Store::memory().unwrap();
        store.set_setting(SETTING_BARS, "accessible");
        let mut theming = Theming::load(&store);
        theming.carry_over_candle_colours(&store);
        let theme = theming.theme();
        assert_eq!(theme.source, omacharts_engine::theme::Source::Custom);
        assert!(theme.name.ends_with("with Blue / Orange"), "{}", theme.name);
        assert_eq!(theming.bar_scheme().up, "#4493f8");
        assert_eq!(theming.scheme_id(), THEME_BARS_ID);
        // And only once: loading again finds a colouring, not a scheme.
        let mut again = Theming::load(&store);
        again.carry_over_candle_colours(&store);
        assert_eq!(again.theme().id, theme.id);
        assert_eq!(store.custom_themes().len(), 1);
    }

    #[test]
    fn schemes_written_before_colourings_come_back_painted_the_same_way() {
        let store = Store::memory().unwrap();
        for (stored, read, hollow) in [
            ("hollow", THEME_BARS_ID, true),
            ("theme-hollow", THEME_BARS_ID, true),
            ("monochrome", omacharts_engine::theme::THEME_MONO_ID, false),
            ("no-such-scheme", THEME_BARS_ID, false),
        ] {
            store.set_setting(SETTING_BARS, stored);
            let scheme = Theming::load(&store).bar_scheme();
            assert_eq!((scheme.id.as_str(), scheme.is_hollow_up()), (read, hollow), "{stored}");
        }
    }

    /// A custom scheme from before colours lived in themes becomes a theme
    /// wearing them; one whose up body was transparent was the hollow look,
    /// which comes back as the switch.
    #[test]
    fn a_legacy_scheme_with_no_up_body_carries_over_as_a_hollow_rise() {
        let store = Store::memory().unwrap();
        let mut bars = legacy_bar_colours("classic").unwrap();
        bars.up_fill = "#3fb95000".to_string();
        store.set_setting(SETTING_BARS, "classic");
        let mut theming = Theming::load(&store);
        theming.adopt_legacy_colours(bars, &store);
        assert_eq!(theming.scheme_id(), THEME_BARS_ID);
        assert_eq!(theming.colouring(), BarColouring::Vivid);
        assert!(theming.bar_scheme().is_hollow_up());
        assert!(crate::chart_defaults::stored_colouring(&store).hollow_up);
    }

    /// The turned-round scheme an older version wrote, and the switch that
    /// replaced it, both paint the theme's colours the other way round; the
    /// hollow switch leaves a rise with no body.
    #[test]
    fn the_switches_are_worn_by_the_default_scheme() {
        let store = Store::memory().unwrap();
        let plain = Theming::load(&store);
        assert!(!plain.swapped());
        let (up, down) = (plain.bar_scheme().up, plain.bar_scheme().down);

        store.set_setting(SETTING_BARS, omacharts_engine::theme::THEME_RED_UP_ID);
        let older = Theming::load(&store);
        assert!(older.swapped());
        assert_eq!(older.colouring(), BarColouring::Vivid);
        assert_eq!((&older.bar_scheme().id, &older.bar_scheme().up, &older.bar_scheme().down), (&THEME_BARS_ID.to_string(), &down, &up));

        store.set_setting(SETTING_BARS, THEME_BARS_ID);
        store.set_setting_bool(crate::chart_defaults::SETTING_SWAP_COLOURS, true);
        store.set_setting_bool(crate::chart_defaults::SETTING_HOLLOW_UP, true);
        let mut switched = Theming::load(&store);
        assert_eq!((&switched.bar_scheme().up, &switched.bar_scheme().down), (&down, &up));
        assert!(switched.bar_scheme().is_hollow_up());
        // And read again when a command changes it under a window.
        store.set_setting_bool(crate::chart_defaults::SETTING_SWAP_COLOURS, false);
        store.set_setting_bool(crate::chart_defaults::SETTING_HOLLOW_UP, false);
        switched.reload_selection(&store);
        assert!(!switched.swapped());
        assert_eq!(switched.bar_scheme().up, up);
        assert!(!switched.bar_scheme().is_hollow_up());
    }
}
