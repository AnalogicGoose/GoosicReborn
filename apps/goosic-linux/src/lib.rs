//! Goosic for Linux: a GTK 4 shell over the Rust playback authority.
//!
//! The shell renders and asks; `goosic-service` decides. Everything this program decides that has
//! no machine in it comes from `goosic-shell-support`, and everything it knows about GTK stays
//! here. See `docs/LINUX_SHELL.md` for why it is built this way.

#[macro_use]
mod diagnostics;
mod appearance_settings;
mod artwork;
pub mod autostart;
mod backdrop;
mod background;
pub mod bridge;
pub mod cover;
pub mod discord;
mod field;
mod full_player;
mod glass;
#[cfg(test)]
mod glass_bench;
pub mod layout;
mod liquid_glass;
mod login_host;
pub mod lyrics;
mod max_width;
mod mini_player;
mod mpris;
mod now_playing;
pub mod official_host;
mod page_cache;
mod page_toolbar;
pub mod pages;
mod personal_host;
pub mod playback;
mod player_bar;
pub mod service;
pub mod shell;
mod side_panels;
pub mod sidebar_prefs;
#[rustfmt::skip]
mod spark_glass;
mod status_icon;
mod system_sleep;
pub mod theme;
mod ui;
pub mod updater;
mod web_profile;

/// The application ID. It makes a second launch activate the running instance instead of starting
/// another, and it is how the desktop, its portals and the media panel recognise this program.
pub const APP_ID: &str = "io.github.analogicgoose.Goosic";
