//! Durable preferences for the Goosic shell.
//!
//! The store is deliberately small and typed: the shell asks Rust what the preferences are and
//! tells Rust when they change, so persistence works the same way on every platform and the
//! shell stays a renderer.
//!
//! Legacy values are kept verbatim alongside the typed preferences. Nothing the previous app
//! stored is renamed or discarded, so an import stays reversible — with one exception, stated
//! plainly: credentials are never carried over. See [`legacy`].

pub mod legacy;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub use legacy::LegacyPreferences;

/// The document format version. A newer document is refused rather than misread.
pub const DOCUMENT_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("settings file could not be read: {0}")]
    Unreadable(#[source] std::io::Error),
    #[error("settings file could not be written: {0}")]
    Unwritable(#[source] std::io::Error),
    #[error("settings file is not valid JSON: {0}")]
    Malformed(String),
    #[error("settings file was written by a newer version ({0})")]
    TooNew(u32),
    #[error("no settings location is available on this platform")]
    NoLocation,
    #[error("legacy store could not be read: {0}")]
    LegacyUnreadable(#[source] std::io::Error),
    #[error("legacy store could not be queried: {0}")]
    LegacyQuery(String),
    #[error("no legacy Goosic preferences were found")]
    NoLegacyStore,
}

impl SettingsError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unreadable(_) | Self::Unwritable(_) => "settingsIoError",
            Self::Malformed(_) => "settingsMalformed",
            Self::TooNew(_) => "settingsTooNew",
            Self::NoLocation => "settingsNoLocation",
            Self::LegacyUnreadable(_) | Self::LegacyQuery(_) => "legacyUnreadable",
            Self::NoLegacyStore => "legacyNotFound",
        }
    }
}

/// The preferences this build actually acts on.
///
/// Anything the previous app stored that has no home here yet is preserved in
/// [`SettingsDocument::legacy`] rather than being invented into this struct.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    /// `system`, `light`, or `dark`.
    pub theme: String,
    pub volume: f64,
    pub muted: bool,
    pub autoplay: bool,
    pub last_route: String,
    pub queue_visible: bool,
    pub shuffle: bool,
    /// `off`, `all`, or `one`.
    pub repeat_mode: String,
    /// Draw the playing track's artwork, blurred, behind the content.
    pub artwork_background: bool,
    /// Leave explicit tracks out of shelves, searches, and lists.
    pub hide_explicit: bool,
    /// `home`, `library`, `liked`, or `last` (which reopens `last_route`).
    pub start_page: String,
    /// Skip decorative motion.
    pub reduce_motion: bool,
    /// `stable`, or `experimental` to be offered pre-releases too.
    pub update_channel: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            volume: 1.0,
            muted: false,
            autoplay: true,
            last_route: "home".into(),
            queue_visible: false,
            shuffle: false,
            repeat_mode: "off".into(),
            artwork_background: true,
            hide_explicit: false,
            start_page: "home".into(),
            reduce_motion: false,
            update_channel: "stable".into(),
        }
    }
}

impl Preferences {
    /// Brings a decoded document back into range.
    ///
    /// A settings file is user-editable and may also come from an older build, so values are
    /// corrected here rather than trusted.
    pub fn sanitized(mut self) -> Self {
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = "system".into();
        }
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if self.last_route.trim().is_empty() {
            self.last_route = "home".into();
        }
        if !matches!(self.repeat_mode.as_str(), "off" | "all" | "one") {
            self.repeat_mode = "off".into();
        }
        if !matches!(
            self.start_page.as_str(),
            "home" | "library" | "liked" | "last"
        ) {
            self.start_page = "home".into();
        }
        if !matches!(self.update_channel.as_str(), "stable" | "experimental") {
            self.update_channel = "stable".into();
        }
        self
    }
}

pub use goosic_protocol::PreferencesPatch;

/// Applies a patch to preferences. Absent fields are left as they are.
fn apply_patch(patch: PreferencesPatch, preferences: &mut Preferences) {
    if let Some(theme) = patch.theme {
        preferences.theme = theme;
    }
    if let Some(volume) = patch.volume {
        preferences.volume = volume;
    }
    if let Some(muted) = patch.muted {
        preferences.muted = muted;
    }
    if let Some(autoplay) = patch.autoplay {
        preferences.autoplay = autoplay;
    }
    if let Some(route) = patch.last_route {
        preferences.last_route = route;
    }
    if let Some(visible) = patch.queue_visible {
        preferences.queue_visible = visible;
    }
    if let Some(shuffle) = patch.shuffle {
        preferences.shuffle = shuffle;
    }
    if let Some(mode) = patch.repeat_mode {
        preferences.repeat_mode = mode;
    }
    if let Some(enabled) = patch.artwork_background {
        preferences.artwork_background = enabled;
    }
    if let Some(hidden) = patch.hide_explicit {
        preferences.hide_explicit = hidden;
    }
    if let Some(page) = patch.start_page {
        preferences.start_page = page;
    }
    if let Some(reduced) = patch.reduce_motion {
        preferences.reduce_motion = reduced;
    }
    if let Some(channel) = patch.update_channel {
        preferences.update_channel = channel;
    }
}

/// What is written to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDocument {
    pub version: u32,
    #[serde(default)]
    pub preferences: Preferences,
    /// Legacy preference documents, under their original key names, exactly as stored — minus
    /// credentials. Keeping them makes the import reversible and means a later build can adopt
    /// a setting this one has no home for.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub legacy: serde_json::Map<String, Value>,
    /// Where the legacy values came from, if they were ever imported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<String>,
}

impl Default for SettingsDocument {
    fn default() -> Self {
        Self {
            version: DOCUMENT_VERSION,
            preferences: Preferences::default(),
            legacy: serde_json::Map::new(),
            imported_from: None,
        }
    }
}

/// The settings file, and the in-memory document it holds.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    document: SettingsDocument,
}

impl SettingsStore {
    /// The per-user settings file for this platform.
    pub fn default_path() -> Result<PathBuf, SettingsError> {
        let base = if cfg!(target_os = "macos") {
            folder_from(std::env::var_os("HOME"))
                .map(|home| home.join("Library/Application Support"))
        } else if cfg!(target_os = "windows") {
            folder_from(std::env::var_os("APPDATA"))
        } else {
            folder_from(std::env::var_os("XDG_CONFIG_HOME"))
                .or_else(|| folder_from(std::env::var_os("HOME")).map(|home| home.join(".config")))
        };
        base.map(|base| base.join("goosic").join("settings.json"))
            .ok_or(SettingsError::NoLocation)
    }

    /// Opens the store at `path`, creating nothing until something is saved.
    pub fn open(path: PathBuf) -> Result<Self, SettingsError> {
        let document = match std::fs::read(&path) {
            // What a power cut can leave of a file that never reached the disk: nothing, or on
            // NTFS its length in zeros. There is nothing in it to protect or to misread.
            Ok(bytes) if bytes.iter().all(|byte| *byte == 0) => SettingsDocument::default(),
            Ok(bytes) => {
                // The version is read from a permissive envelope first. A document from a newer
                // build may have a shape this one cannot decode at all, and "too new" is a far
                // more useful thing to report than "malformed".
                let envelope: Value = serde_json::from_slice(&bytes)
                    .map_err(|error| SettingsError::Malformed(error.to_string()))?;
                let version = envelope
                    .get("version")
                    .and_then(Value::as_u64)
                    .unwrap_or(DOCUMENT_VERSION as u64);
                if version > DOCUMENT_VERSION as u64 {
                    return Err(SettingsError::TooNew(version.min(u32::MAX as u64) as u32));
                }
                let document: SettingsDocument = serde_json::from_value(envelope)
                    .map_err(|error| SettingsError::Malformed(error.to_string()))?;
                SettingsDocument {
                    preferences: document.preferences.sanitized(),
                    ..document
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                SettingsDocument::default()
            }
            Err(error) => return Err(SettingsError::Unreadable(error)),
        };
        Ok(Self { path, document })
    }

    pub fn document(&self) -> &SettingsDocument {
        &self.document
    }

    pub fn preferences(&self) -> &Preferences {
        &self.document.preferences
    }

    pub fn has_imported(&self) -> bool {
        self.document.imported_from.is_some()
    }

    /// The preferences as the protocol carries them.
    pub fn snapshot(&self, legacy_available: bool) -> goosic_protocol::SettingsSnapshot {
        let preferences = &self.document.preferences;
        goosic_protocol::SettingsSnapshot {
            theme: preferences.theme.clone(),
            volume: preferences.volume,
            muted: preferences.muted,
            autoplay: preferences.autoplay,
            last_route: preferences.last_route.clone(),
            queue_visible: preferences.queue_visible,
            shuffle: preferences.shuffle,
            repeat_mode: preferences.repeat_mode.clone(),
            artwork_background: preferences.artwork_background,
            hide_explicit: preferences.hide_explicit,
            start_page: preferences.start_page.clone(),
            reduce_motion: preferences.reduce_motion,
            update_channel: preferences.update_channel.clone(),
            imported_from_legacy: self.has_imported(),
            legacy_available,
        }
    }

    /// Applies a patch and writes the result.
    pub fn update(&mut self, patch: PreferencesPatch) -> Result<&Preferences, SettingsError> {
        apply_patch(patch, &mut self.document.preferences);
        self.document.preferences = self.document.preferences.clone().sanitized();
        self.save()?;
        Ok(&self.document.preferences)
    }

    /// Imports preferences from a legacy store.
    ///
    /// Legacy documents are kept verbatim under their original key names, and the values this
    /// build understands are adopted. Nothing is written unless the whole import succeeds, and
    /// the legacy store itself is never modified.
    pub fn import_legacy(&mut self, database: &Path) -> Result<&Preferences, SettingsError> {
        let legacy = LegacyPreferences::read(database)?;
        if legacy.is_empty() {
            return Err(SettingsError::NoLegacyStore);
        }

        let mut preferences = self.document.preferences.clone();
        if let Some(theme) = legacy.string("ytm-theme") {
            preferences.theme = theme.to_owned();
        }
        if let Some(playback) = legacy.state("ytm-playback") {
            if let Some(volume) = playback.get("volume").and_then(Value::as_f64) {
                preferences.volume = volume;
            }
            if let Some(muted) = playback.get("muted").and_then(Value::as_bool) {
                preferences.muted = muted;
            }
            // The legacy "auto radio" setting is the same intent as autoplay: keep going when a
            // track finishes.
            if let Some(auto) = playback.get("autoRadio").and_then(Value::as_bool) {
                preferences.autoplay = auto;
            }
            if let Some(shuffle) = playback.get("shuffle").and_then(Value::as_bool) {
                preferences.shuffle = shuffle;
            }
            // The legacy store spells this the same way, so an unrecognized value is corrected
            // by `sanitized` rather than trusted.
            if let Some(mode) = playback.get("repeat").and_then(Value::as_str) {
                preferences.repeat_mode = mode.to_owned();
            }
        }

        let mut kept = serde_json::Map::new();
        for (key, value) in &legacy.values {
            kept.insert(key.clone(), value.clone());
        }

        self.document.preferences = preferences.sanitized();
        self.document.legacy = kept;
        self.document.imported_from = Some(database.display().to_string());
        self.save()?;
        Ok(&self.document.preferences)
    }

    /// Writes the document atomically, so an interrupted write cannot truncate the settings. It is
    /// on the disk before it takes the old one's place, or a power cut could leave it empty there.
    fn save(&self) -> Result<(), SettingsError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(SettingsError::Unwritable)?;
        }
        let encoded = serde_json::to_vec_pretty(&self.document)
            .map_err(|error| SettingsError::Unwritable(std::io::Error::other(error)))?;
        // Two Goosics can be open, a beta beside the stable one. Were they to write one temporary
        // file, either could put the other's half into place, and that reads as damaged.
        static WRITTEN: AtomicU64 = AtomicU64::new(0);
        let temporary = self.path.with_extension(format!(
            "json.{}-{}.tmp",
            std::process::id(),
            WRITTEN.fetch_add(1, Ordering::Relaxed)
        ));
        write(&temporary, &encoded)
            .and_then(|()| std::fs::rename(&temporary, &self.path))
            .map_err(|error| {
                let _ = std::fs::remove_file(&temporary);
                SettingsError::Unwritable(error)
            })
    }
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    sync(&file)
}

/// Waits until the disk has the file. A file system that has no such thing still keeps settings.
/// The GPUI shell's `files.rs` does the same for its own.
fn sync(file: &std::fs::File) -> std::io::Result<()> {
    match file.sync_all() {
        Err(error) if cannot_sync(&error) => Ok(()),
        result => result,
    }
}

/// A Mac asks the disk itself, and a home folder on a server can answer that with "not a terminal",
/// which Rust has no kind for. The number means something else on Windows.
fn cannot_sync(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{InvalidInput, Unsupported};
    const ENOTTY: i32 = 25;
    matches!(error.kind(), Unsupported | InvalidInput)
        || cfg!(unix) && error.raw_os_error() == Some(ENOTTY)
}

/// A folder named by the environment, or `None` when the variable is unset, empty or relative. The
/// XDG base directory rules say to ignore such a value, and a relative one would put the file in
/// whatever folder the program was started from.
fn folder_from(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_or_relative_folder_in_the_environment_is_ignored() {
        assert_eq!(folder_from(None), None);
        assert_eq!(folder_from(Some("".into())), None);
        assert_eq!(folder_from(Some("config".into())), None);
        let absolute = std::env::temp_dir();
        assert_eq!(folder_from(Some(absolute.clone().into())), Some(absolute));
    }

    fn store(directory: &Path) -> SettingsStore {
        SettingsStore::open(directory.join("settings.json")).unwrap()
    }

    #[test]
    fn a_missing_file_opens_as_defaults_and_writes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let opened = SettingsStore::open(path.clone()).unwrap();
        assert_eq!(opened.preferences(), &Preferences::default());
        assert!(!path.exists(), "opening must not create the file");
    }

    #[test]
    fn an_update_round_trips_through_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let mut first = store(directory.path());
        first
            .update(PreferencesPatch {
                volume: Some(0.25),
                muted: Some(true),
                last_route: Some("charts".into()),
                ..Default::default()
            })
            .unwrap();

        let second = store(directory.path());
        assert_eq!(second.preferences().volume, 0.25);
        assert!(second.preferences().muted);
        assert_eq!(second.preferences().last_route, "charts");
        assert!(second.preferences().autoplay, "untouched fields survive");
    }

    #[test]
    fn the_artwork_background_is_on_until_turned_off_and_then_stays_off() {
        let directory = tempfile::tempdir().unwrap();
        let mut first = store(directory.path());
        assert!(first.snapshot(false).artwork_background);
        first
            .update(PreferencesPatch {
                artwork_background: Some(false),
                ..Default::default()
            })
            .unwrap();

        let second = store(directory.path());
        assert!(!second.preferences().artwork_background);
        assert!(!second.snapshot(false).artwork_background);
    }

    #[test]
    fn listening_preferences_persist_and_an_unknown_start_page_falls_back_to_home() {
        let directory = tempfile::tempdir().unwrap();
        let mut first = store(directory.path());
        let fresh = first.snapshot(false);
        assert!(!fresh.hide_explicit && !fresh.reduce_motion);
        assert_eq!(fresh.update_channel, "stable");
        assert_eq!(fresh.start_page, "home");
        first
            .update(PreferencesPatch {
                hide_explicit: Some(true),
                start_page: Some("liked".into()),
                reduce_motion: Some(true),
                update_channel: Some("experimental".into()),
                ..Default::default()
            })
            .unwrap();

        let mut second = store(directory.path());
        let snapshot = second.snapshot(false);
        assert!(snapshot.hide_explicit && snapshot.reduce_motion);
        assert_eq!(snapshot.start_page, "liked");
        assert_eq!(snapshot.update_channel, "experimental");

        second
            .update(PreferencesPatch {
                start_page: Some("somewhere".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(second.preferences().start_page, "home");
    }

    #[test]
    fn a_settings_file_from_before_the_artwork_background_still_opens() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("settings.json"),
            r#"{"version":1,"preferences":{"theme":"dark","shuffle":true}}"#,
        )
        .unwrap();
        let opened = store(directory.path());
        assert!(opened.preferences().shuffle);
        assert!(
            opened.preferences().artwork_background,
            "someone upgrading gets the new default"
        );
    }

    #[test]
    fn out_of_range_values_are_corrected_rather_than_trusted() {
        let directory = tempfile::tempdir().unwrap();
        let mut opened = store(directory.path());
        let corrected = opened
            .update(PreferencesPatch {
                volume: Some(9.0),
                theme: Some("neon".into()),
                last_route: Some("   ".into()),
                ..Default::default()
            })
            .unwrap()
            .clone();
        assert_eq!(corrected.volume, 1.0);
        assert_eq!(corrected.theme, "system");
        assert_eq!(corrected.last_route, "home");
    }

    #[test]
    fn a_hand_edited_file_with_an_impossible_volume_is_corrected_on_open() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"version":1,"preferences":{"theme":"dark","volume":-4.0,"muted":false,"autoplay":true,"lastRoute":"home","queueVisible":false}}"#,
        )
        .unwrap();
        let opened = SettingsStore::open(path).unwrap();
        assert_eq!(opened.preferences().volume, 0.0);
        assert_eq!(opened.preferences().theme, "dark");
    }

    #[test]
    fn a_newer_document_is_refused_rather_than_misread() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, r#"{"version":99,"preferences":{}}"#).unwrap();
        let error = SettingsStore::open(path).map(|_| ()).unwrap_err();
        assert!(matches!(error, SettingsError::TooNew(99)));
    }

    #[test]
    fn a_corrupt_file_is_reported_and_not_silently_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, "not json at all").unwrap();
        let error = SettingsStore::open(path.clone()).unwrap_err();
        assert_eq!(error.code(), "settingsMalformed");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json at all");
    }

    /// What a power cut can leave of a file that was renamed before it reached the disk: nothing,
    /// or on NTFS the right length in zeros. There is nothing in either to protect.
    #[test]
    fn a_file_with_nothing_in_it_opens_as_defaults_and_is_written_again() {
        for left in [&b""[..], &[0; 512][..]] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("settings.json");
            std::fs::write(&path, left).unwrap();
            let mut opened = SettingsStore::open(path)
                .unwrap_or_else(|error| panic!("{} bytes of nothing: {error}", left.len()));
            assert_eq!(opened.preferences(), &Preferences::default());
            opened
                .update(PreferencesPatch {
                    volume: Some(0.25),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(store(directory.path()).preferences().volume, 0.25);
        }
    }

    /// Another Goosic's half-written file would be put into place as this one's, and the next to
    /// open it would find it damaged.
    #[test]
    fn saving_leaves_alone_what_another_goosic_is_writing() {
        let directory = tempfile::tempdir().unwrap();
        let theirs = directory.path().join("settings.json.tmp");
        std::fs::write(&theirs, "half").unwrap();
        store(directory.path())
            .update(PreferencesPatch::default())
            .unwrap();
        assert_eq!(std::fs::read_to_string(theirs).unwrap(), "half");
        let files = std::fs::read_dir(directory.path()).unwrap().count();
        assert_eq!(files, 2, "nothing half written is left behind");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_system_that_cannot_sync_still_keeps_settings() {
        let cannot = std::fs::File::open("/dev/null").unwrap();
        assert!(cannot.sync_all().is_err());
        assert!(sync(&cannot).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_that_fails_is_not_one_that_cannot_sync() {
        let answers = |code| cannot_sync(&std::io::Error::from_raw_os_error(code));
        assert!(answers(25), "a Mac's home folder on a server");
        assert!(!answers(5), "a failing disk");
        assert!(!answers(28), "a full disk");
    }

    fn legacy_database(directory: &Path) -> PathBuf {
        let path = directory.join("localstorage.sqlite3");
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute("CREATE TABLE ItemTable (key TEXT UNIQUE, value BLOB)", [])
            .unwrap();
        let utf16 =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        for (key, value) in [
            ("ytm-theme", utf16("dark")),
            (
                "ytm-playback",
                utf16(
                    r#"{"state":{"volume":0.4,"muted":true,"autoRadio":false,"shuffle":true,"repeat":"all"},"version":2}"#,
                ),
            ),
            (
                "ytm-layout",
                utf16(r#"{"state":{"mode":"bottom","floatingPinned":false},"version":0}"#),
            ),
            (
                "ytm-settings",
                utf16(
                    r#"{"state":{"closeAction":"tray","lastfmSessionKey":"secret"},"version":3}"#,
                ),
            ),
        ] {
            connection
                .execute(
                    "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                    (key, value),
                )
                .unwrap();
        }
        path
    }

    #[test]
    fn importing_adopts_understood_values_and_keeps_the_rest_verbatim() {
        let directory = tempfile::tempdir().unwrap();
        let legacy = legacy_database(directory.path());
        let mut opened = store(directory.path());
        let imported = opened.import_legacy(&legacy).unwrap().clone();

        assert_eq!(imported.theme, "dark");
        assert_eq!(imported.volume, 0.4);
        assert!(imported.muted);
        assert!(!imported.autoplay, "legacy auto-radio maps onto autoplay");

        let kept = &opened.document().legacy;
        assert_eq!(kept["ytm-layout"]["state"]["mode"], "bottom");
        assert!(opened.has_imported());
    }

    #[test]
    fn shuffle_and_repeat_come_across_from_the_legacy_playback_document() {
        let directory = tempfile::tempdir().unwrap();
        let legacy = legacy_database(directory.path());
        let mut opened = store(directory.path());
        let imported = opened.import_legacy(&legacy).unwrap().clone();
        assert!(imported.shuffle);
        assert_eq!(imported.repeat_mode, "all");
    }

    #[test]
    fn an_unrecognized_repeat_mode_is_corrected_rather_than_trusted() {
        let directory = tempfile::tempdir().unwrap();
        let mut opened = store(directory.path());
        let corrected = opened
            .update(PreferencesPatch {
                repeat_mode: Some("sideways".into()),
                ..Default::default()
            })
            .unwrap()
            .clone();
        assert_eq!(corrected.repeat_mode, "off");
    }

    #[test]
    fn every_repeat_mode_the_shell_can_set_survives_a_round_trip() {
        for mode in ["off", "all", "one"] {
            let directory = tempfile::tempdir().unwrap();
            let mut opened = store(directory.path());
            opened
                .update(PreferencesPatch {
                    repeat_mode: Some(mode.into()),
                    shuffle: Some(true),
                    ..Default::default()
                })
                .unwrap();
            let reopened = store(directory.path());
            assert_eq!(reopened.preferences().repeat_mode, mode);
            assert!(reopened.preferences().shuffle);
        }
    }

    #[test]
    fn an_import_never_carries_a_credential_into_the_settings_file() {
        let directory = tempfile::tempdir().unwrap();
        let legacy = legacy_database(directory.path());
        let mut opened = store(directory.path());
        opened.import_legacy(&legacy).unwrap();

        let written = std::fs::read_to_string(directory.path().join("settings.json")).unwrap();
        assert!(written.contains("closeAction"), "preferences are kept");
        assert!(
            !written.contains("lastfmSessionKey") && !written.contains("secret"),
            "a session key must never reach the settings file: {written}"
        );
    }

    #[test]
    fn importing_from_a_store_without_goosic_keys_reports_that_rather_than_writing_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("empty.sqlite3");
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute("CREATE TABLE ItemTable (key TEXT UNIQUE, value BLOB)", [])
            .unwrap();
        let mut opened = store(directory.path());
        let error = opened.import_legacy(&path).map(|_| ()).unwrap_err();
        assert!(matches!(error, SettingsError::NoLegacyStore));
        assert!(!directory.path().join("settings.json").exists());
    }
}
