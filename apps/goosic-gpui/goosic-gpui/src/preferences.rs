//! What this shell remembers on this computer that the service has no setting for, as the Mac keeps
//! it in its defaults and WinUI in `ShellPreferences`. It sits beside the service's settings file.
//!
//! A file that cannot be read starts over, a setting that cannot be read is its default, and a
//! file that cannot be written is only forgotten when Goosic quits: nothing here is worth stopping
//! a listener for.

use std::path::{Path, PathBuf};

use crate::workspace_layout::WorkspaceLayout;
use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

fn default_close_to_tray() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub recent_searches: Vec<String>,
    /// Presentation only. Missing or unrecognized values return to Standard.
    pub workspace_layout: WorkspaceLayout,
    /// The Liquid Glass slider, from clear (0) to tinted (1). Nothing until it is moved.
    pub glass_tint: Option<f32>,
    /// Glass is drawn solid.
    pub reduce_transparency: bool,
    /// Glass is a plain tint, and decoration that only costs power is left out.
    pub performance_mode: bool,
    /// Technical detail in Settings and in the player.
    pub debug_mode: bool,
    /// The playing song is shown on the listener's Discord profile.
    pub discord_status: bool,
    /// Closing the main window on Windows and Linux keeps Goosic playing in the background.
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
    /// The last packaged version whose What's New dialog the listener has seen.
    pub last_seen_version: Option<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            recent_searches: Vec::new(),
            workspace_layout: WorkspaceLayout::Standard,
            glass_tint: None,
            reduce_transparency: false,
            performance_mode: false,
            debug_mode: false,
            discord_status: false,
            close_to_tray: default_close_to_tray(),
            last_seen_version: None,
        }
    }
}

/// The one copy every screen reads, and the file it is kept in.
pub struct Kept {
    preferences: Preferences,
    path: Option<PathBuf>,
}

impl Global for Kept {}

impl Preferences {
    pub fn install(cx: &mut App) {
        let path = path();
        let preferences = Self::load(path.as_deref());
        cx.set_global(Kept { preferences, path });
    }

    /// The first ones, kept nowhere.
    #[cfg(test)]
    pub fn hold(cx: &mut App) {
        cx.set_global(Kept {
            preferences: Self::default(),
            path: None,
        });
    }

    pub fn get(cx: &App) -> &Self {
        &cx.global::<Kept>().preferences
    }

    /// Changes them, and writes them down.
    pub fn change(cx: &mut App, change: impl FnOnce(&mut Self)) {
        let kept = cx.global_mut::<Kept>();
        change(&mut kept.preferences);
        kept.preferences.save(kept.path.as_deref());
    }

    fn load(path: Option<&Path>) -> Self {
        let Some(bytes) = path.and_then(|path| std::fs::read(path).ok()) else {
            return Self::first();
        };
        Self::read(&bytes)
    }

    /// A setting kept in a shape this build does not know, as a newer one may, costs only itself.
    fn read(bytes: &[u8]) -> Self {
        let mut kept: Map<String, Value> = serde_json::from_slice(bytes).unwrap_or_default();
        kept.retain(|name, value| {
            let alone = Map::from_iter([(name.clone(), value.clone())]);
            Self::deserialize(Value::Object(alone)).is_ok()
        });
        Self::deserialize(Value::Object(kept)).unwrap_or_default()
    }

    /// Before this shell has kept anything: what the native app it replaces kept.
    fn first() -> Self {
        #[cfg(not(test))]
        return crate::former::preferences();
        #[cfg(test)]
        Self::default()
    }

    fn save(&self, path: Option<&Path>) {
        let Some(path) = path else { return };
        match serde_json::to_vec_pretty(self) {
            Ok(bytes) => crate::files::save(path.to_owned(), bytes),
            Err(error) => log::warn!("shell preferences were not saved: {error}"),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(crate::paths::settings_folder()?.join("gpui-shell.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_back_and_a_broken_file_starts_over() {
        let folder = std::env::temp_dir().join(format!("goosic-gpui-{}", uuid::Uuid::new_v4()));
        let path = folder.join("shell.json");
        let kept = Preferences {
            recent_searches: vec!["one".into(), "two".into()],
            workspace_layout: WorkspaceLayout::Compact,
            glass_tint: Some(0.25),
            close_to_tray: false,
            last_seen_version: Some("0.5.0-beta.2".into()),
            ..Default::default()
        };
        assert!(Preferences::default().close_to_tray);
        assert_eq!(Preferences::load(Some(&path)), Preferences::default());
        kept.save(Some(&path));
        crate::files::finish();
        assert_eq!(Preferences::load(Some(&path)), kept);
        std::fs::write(&path, br#"{"debugMode":true}"#).unwrap();
        let legacy = Preferences::load(Some(&path));
        assert!(legacy.debug_mode && legacy.close_to_tray);
        assert_eq!(legacy.workspace_layout, WorkspaceLayout::Standard);
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(Preferences::load(Some(&path)), Preferences::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A later build may keep a setting in another shape, as Performance mode is about to be, and
    /// going back to this one must cost that setting alone.
    #[test]
    fn a_setting_of_another_shape_leaves_the_others_as_they_were() {
        let folder = std::env::temp_dir().join(format!("goosic-gpui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("shell.json");
        std::fs::write(
            &path,
            br#"{"recentSearches":["one"],"glassTint":0.25,"reduceTransparency":true,
                "performanceMode":"auto","graphics":"auto","workspaceLayout":"unknown","debugMode":true,"discordStatus":true,
                "closeToTray":false,"lastSeenVersion":"0.5.0-beta.2"}"#,
        )
        .unwrap();
        let read = Preferences::load(Some(&path));
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(
            read,
            Preferences {
                recent_searches: vec!["one".into()],
                workspace_layout: WorkspaceLayout::Standard,
                glass_tint: Some(0.25),
                reduce_transparency: true,
                performance_mode: false,
                debug_mode: true,
                discord_status: true,
                close_to_tray: false,
                last_seen_version: Some("0.5.0-beta.2".into()),
            }
        );
    }
}
