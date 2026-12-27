//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod agents;
pub mod bubble;
pub mod builds;
pub mod calc;
pub mod codes;
pub mod commands;
pub mod config;
pub mod convert;
pub mod date;
pub mod downloads;
pub mod edit;
pub mod feeds;
pub mod forms;
pub mod i18n;
pub mod ics;
pub mod layout;
pub mod looks;
pub mod lyrics;
pub mod private;
pub mod qr;
pub mod quickadd;
pub mod reading;
pub mod release;
pub mod removal;
pub mod scenes;
pub mod search;
pub mod sessions;
pub mod space;
pub mod stash;
pub mod store;
pub mod tasks;
pub mod toast;
pub mod tray_menu;
pub mod usage;
pub mod work;

pub use smooth_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "Smooth";
