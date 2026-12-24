//! Settings command handling.
//!
//! Preferences live in Rust for the same reason playback authority does: the shell is a
//! renderer, and persistence should not be reimplemented per platform.

use std::path::{Path, PathBuf};

use goosic_protocol::{ErrorObject, RequestPayload, ResponseEnvelope, ResponsePayload};
use goosic_settings::{legacy, SettingsError, SettingsStore};

/// The settings store plus the legacy location, resolved once for the process lifetime.
pub struct Settings {
    store: Option<SettingsStore>,
    /// Why the store is unavailable, when it is. Reported instead of silently defaulting.
    unavailable: Option<SettingsError>,
    legacy_path: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl Settings {
    pub fn new() -> Self {
        let store = SettingsStore::default_path().and_then(|path| open(&path));
        Self::holding(store, legacy::default_store_path())
    }

    /// Opens a store at an explicit path. Used by tests, which must not touch the real file.
    pub fn at(path: PathBuf, legacy_path: Option<PathBuf>) -> Self {
        Self::holding(open(&path), legacy_path)
    }

    fn holding(store: Result<SettingsStore, SettingsError>, legacy_path: Option<PathBuf>) -> Self {
        match store {
            Ok(store) => Self {
                store: Some(store),
                unavailable: None,
                legacy_path,
            },
            Err(error) => Self {
                store: None,
                unavailable: Some(error),
                legacy_path,
            },
        }
    }

    fn legacy_available(&self) -> bool {
        self.legacy_path.as_ref().is_some_and(|path| path.is_file())
    }

    fn snapshot_response(&self, request_id: String) -> ResponseEnvelope {
        match &self.store {
            Some(store) => ResponseEnvelope::success(
                request_id,
                ResponsePayload {
                    settings: Some(store.snapshot(self.legacy_available())),
                    ..Default::default()
                },
            ),
            None => self.unavailable_response(request_id),
        }
    }

    fn unavailable_response(&self, request_id: String) -> ResponseEnvelope {
        let (code, message) = match &self.unavailable {
            Some(error) => (error.code(), error.to_string()),
            None => ("settingsUnavailable", "settings are not available".into()),
        };
        failure(request_id, code, message)
    }
}

/// Opens the store, putting a damaged file aside so that settings are kept again. What was in it
/// stays beside the new one for the person to recover, in place of one put aside before. A file
/// that cannot be moved stays where it is and is refused, as a newer Goosic's or one that could not
/// be read always is: neither of those is damaged.
fn open(path: &Path) -> Result<SettingsStore, SettingsError> {
    let store = SettingsStore::open(path.to_owned());
    let Err(damage @ SettingsError::Malformed(_)) = &store else {
        return store;
    };
    let aside = path.with_file_name("settings.damaged.json");
    if let Err(error) = std::fs::rename(path, &aside) {
        eprintln!("goosic-service: {damage}; it could not be put aside: {error}");
        return store;
    }
    eprintln!("goosic-service: {damage}; it is now settings.damaged.json");
    SettingsStore::open(path.to_owned())
}

fn failure(request_id: String, code: &str, message: String) -> ResponseEnvelope {
    ResponseEnvelope::failure(
        request_id,
        ErrorObject {
            code: code.to_owned(),
            message,
        },
    )
}

/// Handles every `settings.*` command. Returns `None` when the command is not one of them.
pub fn handle(
    settings: &mut Settings,
    command: &str,
    request_id: &str,
    payload: &RequestPayload,
) -> Option<ResponseEnvelope> {
    let id = request_id.to_owned();
    Some(match command {
        "settings.get" => settings.snapshot_response(id),
        "settings.set" => {
            let Some(patch) = payload.preferences.clone() else {
                return Some(failure(
                    id,
                    "invalidRequest",
                    "settings.set requires preferences".into(),
                ));
            };
            let legacy_available = settings.legacy_available();
            let Some(store) = settings.store.as_mut() else {
                return Some(settings.unavailable_response(id));
            };
            match store.update(patch) {
                Ok(_) => ResponseEnvelope::success(
                    id,
                    ResponsePayload {
                        settings: Some(store.snapshot(legacy_available)),
                        ..Default::default()
                    },
                ),
                Err(error) => failure(id, error.code(), error.to_string()),
            }
        }
        "settings.importLegacy" => {
            let Some(legacy_path) = settings.legacy_path.clone() else {
                return Some(failure(
                    id,
                    "legacyNotFound",
                    "no legacy Goosic store exists on this platform".into(),
                ));
            };
            let legacy_available = legacy_path.is_file();
            let Some(store) = settings.store.as_mut() else {
                return Some(settings.unavailable_response(id));
            };
            match store.import_legacy(&legacy_path) {
                Ok(_) => ResponseEnvelope::success(
                    id,
                    ResponsePayload {
                        message: Some(format!(
                            "Imported preferences from {}",
                            legacy_path.display()
                        )),
                        settings: Some(store.snapshot(legacy_available)),
                        ..Default::default()
                    },
                ),
                Err(error) => failure(id, error.code(), error.to_string()),
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::PreferencesPatch;

    fn settings(directory: &Path) -> Settings {
        Settings::at(directory.join("settings.json"), None)
    }

    #[test]
    fn non_settings_commands_are_not_claimed() {
        let directory =
            std::env::temp_dir().join(format!("goosic-settings-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut store = settings(&directory);
        assert!(handle(
            &mut store,
            "playback.claim",
            "1",
            &RequestPayload::default()
        )
        .is_none());
        assert!(handle(
            &mut store,
            "catalog.search",
            "1",
            &RequestPayload::default()
        )
        .is_none());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn get_returns_defaults_and_set_persists() {
        let directory =
            std::env::temp_dir().join(format!("goosic-settings-set-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut store = settings(&directory);

        let initial = handle(&mut store, "settings.get", "1", &RequestPayload::default()).unwrap();
        let snapshot = initial.payload.unwrap().settings.unwrap();
        assert_eq!(snapshot.volume, 1.0);
        assert!(!snapshot.imported_from_legacy);
        assert!(!snapshot.legacy_available);

        let updated = handle(
            &mut store,
            "settings.set",
            "2",
            &RequestPayload {
                preferences: Some(PreferencesPatch {
                    volume: Some(0.3),
                    last_route: Some("explore".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let snapshot = updated.payload.unwrap().settings.unwrap();
        assert_eq!(snapshot.volume, 0.3);
        assert_eq!(snapshot.last_route, "explore");

        let reopened = settings(&directory);
        assert_eq!(reopened.store.unwrap().preferences().volume, 0.3);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn set_without_preferences_is_rejected() {
        let directory =
            std::env::temp_dir().join(format!("goosic-settings-empty-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut store = settings(&directory);
        let response = handle(&mut store, "settings.set", "1", &RequestPayload::default()).unwrap();
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "invalidRequest");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn importing_without_a_legacy_store_says_so() {
        let directory =
            std::env::temp_dir().join(format!("goosic-settings-nolegacy-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut store = settings(&directory);
        let response = handle(
            &mut store,
            "settings.importLegacy",
            "1",
            &RequestPayload::default(),
        )
        .unwrap();
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "legacyNotFound");
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn error_code(response: &ResponseEnvelope) -> Option<String> {
        response.error.as_ref().map(|error| error.code.clone())
    }

    fn volume_patch(volume: f64) -> RequestPayload {
        RequestPayload {
            preferences: Some(PreferencesPatch {
                volume: Some(volume),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// No system puts a file in a folder's place.
    fn block_putting_aside(directory: &Path) {
        std::fs::create_dir(directory.join("settings.damaged.json")).unwrap();
    }

    #[test]
    fn a_malformed_store_is_reported_on_every_command_instead_of_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, b"{ this is not json").unwrap();
        block_putting_aside(directory.path());
        let mut store = Settings::at(path.clone(), None);
        for (command, payload) in [
            ("settings.get", RequestPayload::default()),
            ("settings.set", volume_patch(0.2)),
        ] {
            let response = handle(&mut store, command, "1", &payload).unwrap();
            assert_eq!(
                error_code(&response).as_deref(),
                Some("settingsMalformed"),
                "{command} must not answer with defaults over a broken file"
            );
            assert!(response
                .payload
                .is_none_or(|payload| payload.settings.is_none()));
        }
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"{ this is not json",
            "a broken store is left for the person to recover, never overwritten"
        );
    }

    #[test]
    fn importing_into_an_unavailable_store_reports_the_store_not_the_import() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, b"[]").unwrap();
        block_putting_aside(directory.path());
        let legacy = directory.path().join("legacy.sqlite");
        let mut store = Settings::at(path, Some(legacy));
        let response = handle(
            &mut store,
            "settings.importLegacy",
            "1",
            &RequestPayload::default(),
        )
        .unwrap();
        assert_eq!(error_code(&response).as_deref(), Some("settingsMalformed"));
    }

    #[test]
    fn a_missing_legacy_file_is_an_error_and_not_an_empty_import() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Settings::at(
            directory.path().join("settings.json"),
            Some(directory.path().join("missing.sqlite")),
        );
        let snapshot = handle(&mut store, "settings.get", "1", &RequestPayload::default())
            .unwrap()
            .payload
            .unwrap()
            .settings
            .unwrap();
        assert!(!snapshot.legacy_available);
        let response = handle(
            &mut store,
            "settings.importLegacy",
            "2",
            &RequestPayload::default(),
        )
        .unwrap();
        assert!(response.error.is_some(), "{response:?}");
        assert!(response
            .payload
            .is_none_or(|payload| payload.message.is_none()));
    }

    #[test]
    fn the_response_echoes_the_request_id() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = settings(directory.path());
        let response = handle(
            &mut store,
            "settings.get",
            "req-42",
            &RequestPayload::default(),
        )
        .unwrap();
        assert_eq!(response.request_id, "req-42");
    }

    #[test]
    fn a_saved_value_survives_reopening_the_store() {
        let directory = tempfile::tempdir().unwrap();
        let mut first = settings(directory.path());
        handle(&mut first, "settings.set", "1", &volume_patch(0.42)).unwrap();
        drop(first);
        let mut second = settings(directory.path());
        let snapshot = handle(&mut second, "settings.get", "2", &RequestPayload::default())
            .unwrap()
            .payload
            .unwrap()
            .settings
            .unwrap();
        assert_eq!(snapshot.volume, 0.42);
    }

    fn set_volume(store: &mut Settings, volume: f64) -> ResponseEnvelope {
        let payload = RequestPayload {
            preferences: Some(goosic_protocol::PreferencesPatch {
                volume: Some(volume),
                ..Default::default()
            }),
            ..Default::default()
        };
        handle(store, "settings.set", "1", &payload).unwrap()
    }

    fn empty_directory(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    /// Half a file must not end the settings for good. What was there is kept beside the new one.
    #[test]
    fn settings_are_kept_again_after_a_damaged_file_which_is_put_aside() {
        let directory = empty_directory("goosic-settings-damaged");
        let damaged = r#"{"version":1,"preferences":{"theme":"dark","vol"#;
        std::fs::write(directory.join("settings.json"), damaged).unwrap();

        let answer = set_volume(&mut settings(&directory), 0.25);
        assert!(answer.ok, "nothing is remembered: {:?}", answer.error);
        let kept = SettingsStore::open(directory.join("settings.json")).unwrap();
        assert_eq!(kept.preferences().volume, 0.25);
        let put_aside = std::fs::read_dir(&directory)
            .unwrap()
            .filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok())
            .any(|text| text == damaged);
        assert!(put_aside, "the damaged file was thrown away");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_damaged_file_takes_the_place_of_one_put_aside_before() {
        let directory = tempfile::tempdir().unwrap();
        let aside = directory.path().join("settings.damaged.json");
        std::fs::write(&aside, "older").unwrap();
        std::fs::write(directory.path().join("settings.json"), "{ newer").unwrap();
        assert!(set_volume(&mut settings(directory.path()), 0.25).ok);
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ newer");
    }

    /// The lost file may have said that the old app's preferences were already brought over.
    #[test]
    fn the_import_is_offered_again_after_starting_over() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"version":1,"importedFrom":"old","preferences":3}"#,
        )
        .unwrap();
        let legacy = directory.path().join("legacy.sqlite");
        std::fs::write(&legacy, "").unwrap();
        let mut store = Settings::at(path, Some(legacy));
        let payload = RequestPayload::default();
        let answer = handle(&mut store, "settings.get", "1", &payload).unwrap();
        let snapshot = answer.payload.unwrap().settings.expect("starts over");
        assert!(snapshot.legacy_available && !snapshot.imported_from_legacy);
    }

    /// What could not be read may be whole, so it is left alone. A folder in its place is such a
    /// file on every system.
    #[test]
    fn a_file_that_cannot_be_read_is_not_put_aside() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("settings.json")).unwrap();
        let answer = set_volume(&mut settings(directory.path()), 0.25);
        assert_eq!(error_code(&answer).as_deref(), Some("settingsIoError"));
        assert!(directory.path().join("settings.json").is_dir());
        assert!(!directory.path().join("settings.damaged.json").exists());
    }

    /// A newer Goosic's file is whole. Going back to this one must not cost the listener it.
    #[test]
    fn a_newer_settings_file_is_neither_replaced_nor_put_aside() {
        let directory = empty_directory("goosic-settings-newer");
        let newer = r#"{"version":99,"preferences":{}}"#;
        std::fs::write(directory.join("settings.json"), newer).unwrap();

        assert!(!set_volume(&mut settings(&directory), 0.25).ok);
        let names: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
        assert_eq!(
            std::fs::read_to_string(directory.join("settings.json")).unwrap(),
            newer
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
}
