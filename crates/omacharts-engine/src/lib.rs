//! Everything omacharts knows that is not a widget.
//!
//! This crate links neither GTK nor SQLite. The app owns storage and drawing;
//! the engine owns themes, bars, the symbol index and the data providers. That
//! split keeps the parts that deserve tests testable without a display, and
//! keeps the provider boundary honest.

pub mod bars;
pub mod clock;
pub mod colouring;
pub mod compare;
pub mod continuous;
pub mod contracts;
pub mod drawings;
pub mod exchanges;
pub mod formula;
pub mod frame;
pub mod heikin_ashi;
pub mod indicators;
pub mod ladders;
/// The indicator arithmetic, for the chart to draw from without a
/// dependency of its own.
pub use omacharts_studies as studies;
pub mod ink;
pub mod link;
pub mod log;
pub mod measurement;
pub mod omarchy;
pub mod palette;
pub mod progress;
pub mod provider;
pub mod refresh;
pub mod risk_reward;
pub mod session;
pub mod folders;
pub mod specs;
#[cfg(feature = "feeds")]
pub mod providers;
pub mod range;
pub mod stream;
pub mod trade_bars;
pub mod symbols;
pub mod ticks;
pub mod theme;

pub use bars::{
    bucket_of, drawable, drawable_from, grouped_decimals, on_tick, price_decimals, repair_continuous_opens, resample,
    tick_of, Bar, BarKind, BarStyle, Grid, Timeframe,
};
pub use indicators::{palette_colors, Indicator, Kind as IndicatorKind, Output, Params, Reset};
pub use link::{ChartLink, LinkGroup};
pub use provider::{
    Capability, Closes, Delivery, Described, FetchFailure, LadderSink, LadderUpdate, Ladders, Pacing, PrintSink, Provider,
    ProviderError, SharedCooldown,
    Sink, Stream, Subscription, Update,
};
pub use range::Range;
pub use session::Session;
pub use symbols::{Instrument, InstrumentKind, SearchHit, SearchIndex};
pub use drawings::{
    Align, Anchor, Arrow, ArrowHead, Configurations, Drawing, Grip, Kind as DrawingKind, Paint, Place,
    Preset, Projected, Scope, Span, Style, Text as DrawingText, TextStyle,
};
pub use frame::Frame;
pub use ink::{Ink, Tag};
pub use theme::{
    editable_bars, editable_trading, theme_bars, theme_trading, BarColouring, TradingColour, TradingColours, TradingLine, TradingLook, BarScheme, BarSlot, ColorChoice, Direction, Mode, Source, Swatch, Theme,
    UiColors, UiSlot,
};
