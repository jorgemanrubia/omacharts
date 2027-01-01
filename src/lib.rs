//! omacharts: fast, beautiful charting software for Omarchy.
//!
//! The app half. Storage, drawing and the GTK window live here; everything
//! worth testing without a display lives in `omacharts-engine`.

pub mod backup;
pub mod book_templates;
pub mod bar_plugin;
pub mod at_price;
pub mod large_orders;
pub mod cache;
pub mod chart_defaults;
pub mod clock;
pub mod desks;
pub mod dictation;
pub mod cli;
pub mod features;
pub mod feeds;
pub mod header;
pub mod inventory;
pub mod links;
pub mod live;
pub mod loader;
pub mod log_words;
pub mod migrations;
pub mod setting_keys;
pub mod store;
pub mod templates;
pub mod theming;
pub mod launch;
pub mod listings;
pub mod trading;
pub mod update;
pub mod windows;
pub mod zoom;
pub mod ui;

/// The application id: the session bus name, the desktop file and the icon.
pub const APP_ID: &str = "com.jorgemanrubia.Omacharts";
