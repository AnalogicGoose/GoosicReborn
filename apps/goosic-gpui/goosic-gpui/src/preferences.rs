//! What this shell remembers on this computer that the service has no setting for, as the Mac keeps
//! it in its defaults and WinUI in `ShellPreferences`. It sits beside the service's settings file.
//!
//! An inaccessible file uses session-only defaults, a setting that cannot be read is its default,
//! and a file that cannot be written is only forgotten when Goosic quits: nothing here is worth
//! stopping a listener for.

use std::path::{Path, PathBuf};

use crate::full_player::FullPane;
use crate::lyric_text_size::LyricTextSize;
use goosic_gpui_kit::tokens::Generation;
use goosic_shell_support::{sidebar_pins::SidebarPins, sidebar_visibility::SidebarVisibility};
use gpui::{App, Global};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::power::PowerSource;

/// Performance mode: explicit On/Off, or the platform’s automatic power policy.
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
            Self::Auto => source.auto_performance(),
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

/// Whose Liquid Glass Goosic draws.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GlassStyle {
    /// That of iOS 27 and macOS 27, with its slider.
    #[default]
    Os27,
    Os26Clear,
    Os26Tinted,
}

impl GlassStyle {
    pub fn generation(self) -> Generation {
        match self {
            Self::Os27 => Generation::Os27,
            Self::Os26Clear => Generation::Os26Clear,
            Self::Os26Tinted => Generation::Os26Tinted,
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

fn default_announcements() -> bool {
    true
}

fn default_close_to_tray() -> bool {
    true
}

fn default_photo_background() -> bool {
    true
}

fn default_mini_large_artwork() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub recent_searches: Vec<String>,
    pub hidden_sidebar_items: SidebarVisibility,
    pub sidebar_playlist_pins: SidebarPins,
    /// The Library is by title, rather than as the service has it.
    pub library_by_title: bool,
    /// What the full player was left showing. The name before it was a setting's, whose Artwork
    /// and Lyrics still say how the listener wants it.
    #[serde(alias = "fullPlayerStart")]
    pub full_player_pane: FullPane,
    /// On-device lyric sizing for all presentations. Does not change app or system text.
    pub lyric_text_size: LyricTextSize,
    /// The Liquid Glass slider, from clear (0) to tinted (1). Nothing until it is moved.
    pub glass_tint: Option<f32>,
    /// Whose glass it is. The slider is that of iOS 27.
    pub glass_style: GlassStyle,
    /// Glass is drawn solid.
    pub reduce_transparency: bool,
    /// Glass is a plain tint, and decoration that only costs power is left out.
    pub performance_mode: PerformanceMode,
    /// Preferred graphics processor (applied on restart).
    pub graphics: GpuChoice,
    /// Technical detail in Settings and in the player.
    pub debug_mode: bool,
    /// On a Mac in debug mode, the shell is drawn and works as it does on Windows.
    pub windows_preview: bool,
    /// The playing song is shown on the listener's Discord profile.
    pub discord_status: bool,
    /// Closing the main window on Windows and Linux keeps Goosic playing in the background.
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
    /// The mini player's width and height when it was last sized, which decide its form too.
    /// Without a pane under it, which is not there when it opens.
    pub mini_size: Option<(f32, f32)>,
    /// Whether an earlier version showed the large cover, for a size nobody has chosen yet.
    #[serde(default = "default_mini_large_artwork")]
    pub mini_large_artwork: bool,
    /// The listener's photo is behind the pages, when there is one.
    #[serde(default = "default_photo_background")]
    pub photo_background: bool,
    /// How far the photo is dimmed. Nothing until the slider is moved: the photo decides.
    pub photo_dim: Option<f32>,
    /// How far the photo is blurred, from not at all to the most there is.
    pub photo_blur: f32,
    /// Frame only personal browsing photos; missing or invalid values preserve the old Fill.
    pub photo_framing: crate::backgrounds::PhotoFraming,
    /// The last packaged version whose What's New dialog the listener has seen.
    pub last_seen_version: Option<String>,
    /// The last year whose Christmas greeting opened by itself.
    pub greeted_christmas: Option<i32>,
    /// Announcements are shown as cards.
    #[serde(default = "default_announcements")]
    pub announcements: bool,
    /// "Who's listening?" is asked each time Goosic opens.
    pub ask_who: bool,
    /// The announcements already shown, newest last.
    pub seen_announcements: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            recent_searches: Vec::new(),
            hidden_sidebar_items: Default::default(),
            sidebar_playlist_pins: Default::default(),
            library_by_title: false,
            full_player_pane: FullPane::Lyrics,
            lyric_text_size: LyricTextSize::Standard,
            glass_tint: None,
            glass_style: GlassStyle::default(),
            reduce_transparency: false,
            performance_mode: PerformanceMode::Auto,
            graphics: GpuChoice::Auto,
            debug_mode: false,
            windows_preview: false,
            discord_status: false,
            close_to_tray: default_close_to_tray(),
            mini_size: None,
            mini_large_artwork: default_mini_large_artwork(),
            photo_background: default_photo_background(),
            photo_dim: None,
            photo_blur: 0.,
            photo_framing: Default::default(),
            last_seen_version: None,
            greeted_christmas: None,
            announcements: default_announcements(),
            ask_who: false,
            seen_announcements: Vec::new(),
        }
    }
}

/// The one copy every screen reads, and the file it is kept in.
#[derive(Default)]
pub struct Kept {
    preferences: Preferences,
    path: Option<PathBuf>,
    storage_unavailable: bool,
}

impl Kept {
    fn unavailable() -> Self {
        Self {
            storage_unavailable: true,
            ..Self::default()
        }
    }
}

impl Global for Kept {}

impl Preferences {
    pub fn install(cx: &mut App) {
        cx.set_global(Self::load_kept(path(), Self::first));
    }

    /// Reads the saved preferences without an [`App`], for startup renderer configuration.
    pub fn peek() -> Self {
        Self::load_kept(path(), Self::first).preferences
    }

    /// The first ones, kept nowhere.
    #[cfg(test)]
    pub fn hold(cx: &mut App) {
        cx.set_global(Kept {
            preferences: Self::default(),
            path: None,
            storage_unavailable: false,
        });
    }

    pub fn get(cx: &App) -> &Self {
        &cx.global::<Kept>().preferences
    }

    /// A failed read leaves device preferences session-only until a restart.
    pub fn storage_unavailable(cx: &App) -> bool {
        cx.global::<Kept>().storage_unavailable
    }

    /// Changes them, and writes them down.
    pub fn change(cx: &mut App, change: impl FnOnce(&mut Self)) {
        let kept = cx.global_mut::<Kept>();
        change(&mut kept.preferences);
        kept.preferences.save(kept.path.as_deref());
    }

    /// Only a missing GPUI file is a first install. A read error is not permission to
    /// reinstate an old Discord opt-in or search history, or overwrite current settings.
    fn load_kept(path: Option<PathBuf>, first: impl FnOnce() -> Self) -> Kept {
        let Some(path) = path else {
            return Kept::unavailable();
        };
        let preferences = match std::fs::read(&path) {
            Ok(bytes) => Self::read(&bytes),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && definitely_missing(&path) =>
            {
                first()
            }
            Err(error) => {
                log::warn!(
                    "Shell preferences could not be read ({:?}); changes are session-only until restart.",
                    error.kind()
                );
                return Kept::unavailable();
            }
        };
        Kept {
            preferences,
            path: Some(path),
            storage_unavailable: false,
        }
    }

    #[cfg(test)]
    fn load(path: Option<&Path>) -> Self {
        Self::load_kept(path.map(Path::to_path_buf), Self::first).preferences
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

/// A missing file may have missing parent directories, but ENOENT can also hide
/// a dangling symlink farther up the path. Only migrate if the nearest existing
/// ancestor actually resolves to a directory.
fn definitely_missing(path: &Path) -> bool {
    for (depth, ancestor) in path.ancestors().enumerate() {
        let ancestor = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        match ancestor.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(_) if depth > 0 => return ancestor.metadata().is_ok_and(|meta| meta.is_dir()),
            _ => return false,
        }
    }
    false
}

fn path() -> Option<PathBuf> {
    Some(crate::paths::settings_folder()?.join("gpui-shell.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_framing_round_trips_and_migrates_without_resetting_other_preferences() {
        use crate::backgrounds::PhotoFraming;
        for bytes in [
            br#"{"debugMode":true}"#.as_slice(),
            br#"{"photoFraming":"future","debugMode":true}"#.as_slice(),
            br#"{"photoFraming":null,"debugMode":true}"#.as_slice(),
        ] {
            let prefs = Preferences::read(bytes);
            assert_eq!(prefs.photo_framing, PhotoFraming::Fill);
            assert!(prefs.debug_mode);
        }
        let prefs = Preferences {
            photo_framing: PhotoFraming::Fit,
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&prefs).unwrap();
        assert_eq!(Preferences::read(&bytes), prefs);
    }

    #[test]
    fn the_full_player_takes_over_the_opening_view_an_earlier_version_kept() {
        for (old, pane) in [
            ("lastView", FullPane::Lyrics),
            ("artwork", FullPane::Artwork),
            ("lyrics", FullPane::Lyrics),
        ] {
            let kept = format!(r#"{{"debugMode":true,"fullPlayerStart":"{old}"}}"#);
            let read = Preferences::read(kept.as_bytes());
            assert_eq!(read.full_player_pane, pane);
            assert!(read.debug_mode);
            let saved = serde_json::to_vec(&read).unwrap();
            assert_eq!(Preferences::read(&saved), read);
        }
    }

    #[test]
    fn lyric_text_size_is_local_durable_and_unknown_values_leave_other_settings_alone() {
        for old in [
            r#"{"debugMode":true}"#,
            r#"{"debugMode":true,"lyricTextSize":"future"}"#,
        ] {
            let read = Preferences::read(old.as_bytes());
            assert_eq!(read.lyric_text_size, LyricTextSize::Standard);
            assert!(read.debug_mode);
        }
        for size in LyricTextSize::CHOICES {
            let saved = Preferences {
                lyric_text_size: size,
                ..Default::default()
            };
            let bytes = serde_json::to_vec(&saved).unwrap();
            assert_eq!(Preferences::read(&bytes).lyric_text_size, size);
        }
    }

    #[test]
    fn a_read_error_never_reimports_or_overwrites_existing_preferences() {
        let folder =
            std::env::temp_dir().join(format!("goosic-pref-read-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("gpui-shell.json");
        let old = || Preferences {
            discord_status: true,
            recent_searches: vec!["synthetic earlier search".into()],
            ..Default::default()
        };
        let missing = Preferences::load_kept(Some(path.clone()), old);
        assert!(missing.preferences.discord_status);
        assert_eq!(missing.path.as_ref(), Some(&path));
        assert!(!missing.storage_unavailable);
        // A directory in place of the file gives a deterministic, non-NotFound I/O error,
        // including when CI runs with permissions to read everything.
        std::fs::create_dir(&path).unwrap();
        let blocked = Preferences::load_kept(Some(path.clone()), || panic!("not a first launch"));
        assert_eq!(blocked.preferences, Preferences::default());
        assert!(
            blocked.path.is_none(),
            "must not write defaults over an unreadable file"
        );
        assert!(blocked.storage_unavailable);
        let unknown = Preferences::load_kept(None, || panic!("location unknown"));
        assert!(unknown.path.is_none());
        assert!(unknown.storage_unavailable);
        assert!(!unknown.preferences.discord_status);
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, br#"{"discordStatus":false,"debugMode":true}"#).unwrap();
        let restored = Preferences::load_kept(Some(path.clone()), || panic!("already configured"));
        assert!(!restored.preferences.discord_status && restored.preferences.debug_mode);
        assert_eq!(restored.path.as_ref(), Some(&path));
        assert!(!restored.storage_unavailable);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn new_parent_directories_still_allow_first_launch_migration() {
        let folder = std::env::temp_dir().join(format!("goosic-pref-new-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("new").join("goosic").join("gpui-shell.json");
        let kept = Preferences::load_kept(Some(path.clone()), || Preferences {
            discord_status: true,
            ..Default::default()
        });
        assert!(kept.preferences.discord_status);
        assert_eq!(kept.path.as_ref(), Some(&path));
        assert!(!kept.storage_unavailable);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_settings_ancestor_never_reimports_or_overwrites() {
        let folder =
            std::env::temp_dir().join(format!("goosic-pref-link-{}", uuid::Uuid::new_v4()));
        let backing = folder.join("backing");
        let parked = folder.join("parked");
        let link = folder.join("settings");
        let path = link.join("goosic").join("gpui-shell.json");
        std::fs::create_dir_all(backing.join("goosic")).unwrap();
        let original = br#"{"discordStatus":false,"debugMode":true}"#;
        std::fs::write(backing.join("goosic").join("gpui-shell.json"), original).unwrap();
        std::os::unix::fs::symlink(&backing, &link).unwrap();

        // A reachable symlink to a directory is not itself an error.
        let new = link.join("new").join("gpui-shell.json");
        let first = Preferences::load_kept(Some(new.clone()), || Preferences {
            discord_status: true,
            ..Default::default()
        });
        assert!(first.preferences.discord_status);
        assert_eq!(first.path.as_ref(), Some(&new));
        assert!(!first.storage_unavailable);

        // The old data is temporarily unreachable; even lstat on the file returns ENOENT.
        std::fs::rename(&backing, &parked).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            path.symlink_metadata().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        let mut blocked =
            Preferences::load_kept(Some(path.clone()), || panic!("not a new install"));
        assert_eq!(blocked.preferences, Preferences::default());
        assert!(blocked.path.is_none());
        assert!(blocked.storage_unavailable);

        // Access returns, but an unrelated preference change cannot overwrite the old data.
        std::fs::rename(&parked, &backing).unwrap();
        blocked.preferences.glass_tint = Some(0.25);
        blocked.preferences.save(blocked.path.as_deref());
        crate::files::finish();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let recovered = Preferences::load_kept(Some(path.clone()), || panic!("already configured"));
        assert!(!recovered.preferences.discord_status && recovered.preferences.debug_mode);
        assert_eq!(recovered.path.as_ref(), Some(&path));
        assert!(!recovered.storage_unavailable);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_saved_is_read_back_and_a_broken_file_starts_over() {
        let folder = std::env::temp_dir().join(format!("goosic-gpui-{}", uuid::Uuid::new_v4()));
        let path = folder.join("shell.json");
        let kept = Preferences {
            recent_searches: vec!["one".into(), "two".into()],
            library_by_title: true,
            full_player_pane: FullPane::UpNext,
            glass_tint: Some(0.25),
            glass_style: GlassStyle::Os26Tinted,
            close_to_tray: false,
            last_seen_version: Some("0.5.0-beta.2".into()),
            greeted_christmas: Some(2026),
            hidden_sidebar_items: {
                let mut v = SidebarVisibility::default();
                v.set_shown(
                    goosic_shell_support::sidebar_visibility::SidebarDestination::History,
                    false,
                );
                v
            },
            sidebar_playlist_pins: {
                let mut p = SidebarPins::default();
                p.set(uuid::Uuid::from_u128(7), "PL_fixture", true);
                p
            },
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
        assert!(!legacy.library_by_title);
        assert_eq!(legacy.full_player_pane, FullPane::Lyrics);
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
            br#"{"recentSearches":["one"],"glassTint":0.25,"glassStyle":"os99","reduceTransparency":true,
                "performanceMode":"auto","graphics":"auto","workspaceLayout":"unknown","fullPlayerStart":"unknown","debugMode":true,"discordStatus":true,
                "closeToTray":false,"lastSeenVersion":"0.5.0-beta.2","greetedChristmas":2026}"#,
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
                hidden_sidebar_items: Default::default(),
                sidebar_playlist_pins: Default::default(),
                library_by_title: false,
                full_player_pane: FullPane::Lyrics,
                lyric_text_size: LyricTextSize::Standard,
                glass_tint: Some(0.25),
                glass_style: GlassStyle::Os27,
                reduce_transparency: true,
                performance_mode: PerformanceMode::Auto,
                graphics: GpuChoice::Auto,
                debug_mode: true,
                windows_preview: false,
                discord_status: true,
                close_to_tray: false,
                mini_size: None,
                mini_large_artwork: true,
                photo_background: true,
                photo_dim: None,
                photo_blur: 0.,
                photo_framing: crate::backgrounds::PhotoFraming::Fill,
                last_seen_version: Some("0.5.0-beta.2".into()),
                greeted_christmas: Some(2026),
                announcements: true,
                ask_who: false,
                seen_announcements: Vec::new(),
            }
        );
        assert_eq!(bad_mode.performance_mode, PerformanceMode::Auto);
        assert!(bad_mode.debug_mode && !bad_mode.close_to_tray);
    }

    #[test]
    fn a_pinned_gpu_survives_legacy_performance_migration() {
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
                "performanceMode":legacy, "graphics":gpu
            });
            std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
            let prefs = Preferences::load(Some(&path));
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
            assert_eq!(saved["performanceMode"], canonical);
            assert_eq!(saved["graphics"], gpu);
            assert_eq!(Preferences::load(Some(&path)), prefs);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_removed_layout_preserves_pinned_gpu_and_explicit_performance_choice() {
        let prefs = Preferences::read(
            br#"{"workspaceLayout":"compact","performanceMode":false,
                 "graphics":{"mode":"device","vendorId":32902,"deviceId":1234}}"#,
        );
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
