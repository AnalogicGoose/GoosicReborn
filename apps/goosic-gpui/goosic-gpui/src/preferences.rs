//! What this shell remembers on this computer that the service has no setting for, as the Mac keeps
//! it in its defaults and WinUI in `ShellPreferences`. It sits beside the service's settings file.
//!
//! A file that cannot be read starts over, a setting that cannot be read is its default, and a
//! file that cannot be written is only forgotten when Goosic quits: nothing here is worth stopping
//! a listener for.

use std::path::{Path, PathBuf};

use crate::workspace_layout::WorkspaceLayout;
use gpui::{App, Global};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::power::PowerSource;

/// Whether Performance mode is always on, always off, or active automatically on battery.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PerformanceMode {
    #[default]
    Auto,
    Off,
    On,
}

impl PerformanceMode {
    pub fn is_active(self, source: PowerSource) -> bool {
        match self {
            Self::Auto => source == PowerSource::Battery,
            Self::Off => false,
            Self::On => true,
        }
    }
}

impl<'de> Deserialize<'de> for PerformanceMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            // Preserve the boolean preference written by 0.5.0-beta.2 and earlier.
            Raw::Bool(true) => Ok(Self::On),
            Raw::Bool(false) => Ok(Self::Off),
            Raw::Text(text) => match text.trim().to_ascii_lowercase().as_str() {
                "auto" => Ok(Self::Auto),
                "off" => Ok(Self::Off),
                "on" => Ok(Self::On),
                other => Err(serde::de::Error::unknown_variant(
                    other,
                    &["auto", "off", "on"],
                )),
            },
        }
    }
}

/// Which physical GPU Goosic should prefer when opening its renderer.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum GpuChoice {
    #[default]
    Auto,
    #[serde(rename_all = "camelCase")]
    Device { vendor_id: u32, device_id: u32 },
}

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
    pub performance_mode: PerformanceMode,
    /// Preferred graphics processor (applied on restart).
    pub graphics: GpuChoice,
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
            performance_mode: PerformanceMode::Auto,
            graphics: GpuChoice::Auto,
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

    /// Reads the saved preferences without an [`App`], for startup renderer configuration.
    pub fn peek() -> Self {
        Self::load(path().as_deref())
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

    /// A later build may keep a setting in another shape, and going back to this one must cost
    /// that setting alone.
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
        std::fs::write(
            &path,
            br#"{"performanceMode":42,"debugMode":true,"closeToTray":false}"#,
        )
        .unwrap();
        let bad_mode = Preferences::load(Some(&path));
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(
            read,
            Preferences {
                recent_searches: vec!["one".into()],
                workspace_layout: WorkspaceLayout::Standard,
                glass_tint: Some(0.25),
                reduce_transparency: true,
                performance_mode: PerformanceMode::Auto,
                graphics: GpuChoice::Auto,
                debug_mode: true,
                discord_status: true,
                close_to_tray: false,
                last_seen_version: Some("0.5.0-beta.2".into()),
            }
        );
        assert_eq!(bad_mode.performance_mode, PerformanceMode::Auto);
        assert!(bad_mode.debug_mode && !bad_mode.close_to_tray);
    }

    #[test]
    fn compact_layout_and_pinned_gpu_survive_legacy_performance_migration() {
        let folder = std::env::temp_dir().join(format!("goosic-gpui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("shell.json");
        let gpu = serde_json::json!({"mode":"device", "vendorId":4318, "deviceId":10336});
        for (legacy, canonical, mode) in [
            (serde_json::json!(false), "off", PerformanceMode::Off),
            (serde_json::json!(true), "on", PerformanceMode::On),
            (serde_json::json!("Auto"), "auto", PerformanceMode::Auto),
        ] {
            let original = serde_json::json!({
                "workspaceLayout":"compact", "performanceMode":legacy, "graphics":gpu
            });
            std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
            let prefs = Preferences::load(Some(&path));
            assert_eq!(prefs.workspace_layout, WorkspaceLayout::Compact);
            assert_eq!(prefs.performance_mode, mode);
            assert_eq!(
                prefs.graphics,
                GpuChoice::Device {
                    vendor_id: 4318,
                    device_id: 10336
                }
            );
            prefs.save(Some(&path));
            crate::files::finish();
            let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["workspaceLayout"], "compact");
            assert_eq!(saved["performanceMode"], canonical);
            assert_eq!(saved["graphics"], gpu);
            assert_eq!(Preferences::load(Some(&path)), prefs);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn unknown_layout_preserves_pinned_gpu_and_explicit_performance_choice() {
        let prefs = Preferences::read(
            br#"{"workspaceLayout":"future","performanceMode":false,
                 "graphics":{"mode":"device","vendorId":32902,"deviceId":1234}}"#,
        );
        assert_eq!(prefs.workspace_layout, WorkspaceLayout::Standard);
        assert_eq!(prefs.performance_mode, PerformanceMode::Off);
        assert_eq!(
            prefs.graphics,
            GpuChoice::Device {
                vendor_id: 32902,
                device_id: 1234
            }
        );
    }

    #[test]
    fn performance_mode_reads_legacy_booleans_and_defaults_to_auto() {
        let plain: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(plain.performance_mode, PerformanceMode::Auto);
        assert_eq!(plain.graphics, GpuChoice::Auto);

        let on: Preferences = serde_json::from_str(r#"{"performanceMode":true}"#).unwrap();
        assert_eq!(on.performance_mode, PerformanceMode::On);

        let off: Preferences = serde_json::from_str(r#"{"performanceMode":false}"#).unwrap();
        assert_eq!(off.performance_mode, PerformanceMode::Off);

        let saved = Preferences {
            performance_mode: PerformanceMode::On,
            graphics: GpuChoice::Device {
                vendor_id: 0x10de,
                device_id: 0x2860,
            },
            ..Default::default()
        };
        let encoded = serde_json::to_string(&saved).unwrap();
        let decoded: Preferences = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, saved);
    }
}
