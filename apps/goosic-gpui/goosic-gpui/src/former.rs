//! What the native app this shell replaces left on this computer: SwiftUI on a Mac, WinUI on
//! Windows, and the GTK Flatpak on Linux. An update puts this shell in that app's place, so a
//! listener's queue, preferences and accounts have to be there when it first opens. All of it is
//! read, and none of it is changed.
//!
//! The sign-ins themselves live in the web engine's own folders, which only the web host opens
//! (`goosic-web-host/src/former.rs`). On a Mac and on Windows the service kept its files where it
//! still does, so only Linux, whose Flatpak had a home of its own, has those to bring over.

#[cfg(any(target_os = "linux", test))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(any(target_os = "linux", test))]
const FLATPAK: &str = ".var/app/io.github.analogicgoose.Goosic";

/// The queue the native app was playing from, which the same shared rules wrote.
pub fn queue() -> Option<String> {
    std::fs::read_to_string(queue_path()?).ok()
}

#[cfg(target_os = "macos")]
fn queue_path() -> Option<PathBuf> {
    Some(
        crate::paths::settings_folder()?
            .with_file_name("Goosic")
            .join("queue.json"),
    )
}

#[cfg(windows)]
fn queue_path() -> Option<PathBuf> {
    Some(windows_folder()?.join("queue.json"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn queue_path() -> Option<PathBuf> {
    Some(flatpak()?.join("data/goosic/queue.json"))
}

#[cfg(windows)]
fn windows_folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Goosic"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn flatpak() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(FLATPAK))
}

/// The Flatpak's accounts and settings, put where the service looks for them before it starts.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn bring_over() {
    let (Some(flatpak), Some(ours)) = (flatpak(), crate::paths::settings_folder()) else {
        return;
    };
    if let Err(error) = bring(&flatpak.join("config/goosic"), &ours) {
        log::warn!("the Flatpak's accounts were not brought over: {error}");
    }
}

/// A file that is already there is this shell's own, and is never replaced. Nor is a damaged one the
/// service put aside: the settings started over then, and the Flatpak's are older than what was lost.
#[cfg(any(target_os = "linux", test))]
fn bring(theirs: &Path, ours: &Path) -> std::io::Result<()> {
    for name in ["accounts.json", "settings.json"] {
        let (from, to) = (theirs.join(name), ours.join(name));
        let started_over = name == "settings.json" && ours.join("settings.damaged.json").exists();
        if to.exists() || started_over || !from.is_file() {
            continue;
        }
        std::fs::create_dir_all(ours)?;
        copy_absent(&from, &to)?;
    }
    Ok(())
}

/// A read-only legacy source can still be copied. Keep the staging handle writable until
/// its complete contents are synced, and publish without replacing another process's
/// destination. A failed copy leaves only our temporary name to clean up.
#[cfg(any(target_os = "linux", test))]
fn copy_absent(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let partial = to.with_extension(format!("partial-{}", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&partial)?;
    let written = std::io::copy(&mut source, &mut file).and_then(|_| crate::files::sync(&file));
    drop(file);
    let result = written.and_then(|()| match std::fs::hard_link(&partial, to) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    });
    let cleanup = std::fs::remove_file(&partial);
    result.and(cleanup)
}

/// The preferences of the native app that this shell also has.
#[cfg(target_os = "macos")]
#[cfg(not(test))]
pub fn preferences() -> crate::preferences::Preferences {
    crate::mac::swift_preferences()
}

#[cfg(all(windows, not(test)))]
pub fn preferences() -> crate::preferences::Preferences {
    windows_folder()
        .and_then(|folder| std::fs::read(folder.join("windows-shell.json")).ok())
        .map(|bytes| from_windows(&bytes))
        .unwrap_or_default()
}

#[cfg(all(not(any(windows, target_os = "macos")), not(test)))]
pub fn preferences() -> crate::preferences::Preferences {
    let on = |name: &str| {
        flatpak().is_some_and(|flatpak| switched_on(&flatpak.join("config/goosic").join(name)))
    };
    crate::preferences::Preferences {
        discord_status: on("discord_presence"),
        debug_mode: on("debug_mode"),
        ..Default::default()
    }
}

/// The GTK shell kept a switch as a file that says 1.
#[cfg(any(target_os = "linux", test))]
fn switched_on(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.trim() == "1")
}

/// WinUI's `windows-shell.json`. Its glass slider has another scale and is left alone.
#[cfg(any(windows, test))]
fn from_windows(bytes: &[u8]) -> crate::preferences::Preferences {
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct Theirs {
        recent_searches: Vec<String>,
        discord_status: bool,
        debug_mode: bool,
        efficiency_mode: bool,
        close_to_tray: Option<bool>,
    }
    let theirs: Theirs = serde_json::from_slice(bytes).unwrap_or_default();
    crate::preferences::Preferences {
        recent_searches: theirs.recent_searches,
        discord_status: theirs.discord_status,
        debug_mode: theirs.debug_mode,
        performance_mode: if theirs.efficiency_mode {
            crate::preferences::PerformanceMode::On
        } else {
            crate::preferences::PerformanceMode::Auto
        },
        close_to_tray: theirs.close_to_tray.unwrap_or(true),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn read_only_legacy_accounts_are_copied_without_changing_the_source() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("goosic-former-{}", uuid::Uuid::new_v4()));
        let (theirs, ours) = (home.join("theirs"), home.join("ours"));
        std::fs::create_dir_all(&theirs).unwrap();
        let source = theirs.join("accounts.json");
        std::fs::write(&source, b"synthetic metadata").unwrap();
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o400)).unwrap();
        let result = bring(&theirs, &ours);
        let saved = std::fs::read(ours.join("accounts.json"));
        let source_bytes = std::fs::read(&source).unwrap();
        let saved_mode = std::fs::metadata(ours.join("accounts.json"))
            .map(|meta| meta.permissions().mode() & 0o777);
        let mode = std::fs::metadata(&source).unwrap().permissions().mode() & 0o777;
        let count = std::fs::read_dir(&ours).unwrap().count();
        std::fs::remove_dir_all(home).unwrap();
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(saved.unwrap(), b"synthetic metadata");
        assert_eq!(source_bytes, b"synthetic metadata");
        assert_eq!(mode, 0o400);
        assert_eq!(saved_mode.unwrap(), 0o600);
        assert_eq!(count, 1, "no unfinished stage");
    }

    #[test]
    fn a_destination_that_appeared_during_adoption_is_never_replaced() {
        let home = std::env::temp_dir().join(format!("goosic-former-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        let (source, destination) = (home.join("legacy.json"), home.join("accounts.json"));
        let foreign_stage = destination.with_extension("partial");
        std::fs::write(&source, b"legacy").unwrap();
        std::fs::write(&destination, b"current").unwrap();
        std::fs::write(&foreign_stage, b"other writer").unwrap();
        // Bypass the initial existence check to model an intervening writer.
        copy_absent(&source, &destination).unwrap();
        let saved = std::fs::read(&destination).unwrap();
        let foreign = std::fs::read(&foreign_stage).unwrap();
        let count = std::fs::read_dir(&home).unwrap().count();
        std::fs::remove_dir_all(home).unwrap();
        assert_eq!(saved, b"current");
        assert_eq!(foreign, b"other writer");
        assert_eq!(count, 3);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_failed_stream_copy_leaves_no_destination_or_stage() {
        let home = std::env::temp_dir().join(format!("goosic-former-{}", uuid::Uuid::new_v4()));
        let (source, destination) = (home.join("directory"), home.join("accounts.json"));
        std::fs::create_dir_all(&source).unwrap();
        let foreign = destination.with_extension("partial");
        std::fs::write(&foreign, b"other writer").unwrap();
        // Opening a directory succeeds on Linux, but reading its bytes fails after stage creation.
        let result = copy_absent(&source, &destination);
        let untouched = std::fs::read(&foreign).unwrap();
        let count = std::fs::read_dir(&home).unwrap().count();
        let exists = destination.exists();
        std::fs::remove_dir_all(home).unwrap();
        assert!(result.is_err());
        assert!(!exists);
        assert_eq!(untouched, b"other writer");
        assert_eq!(count, 2);
    }

    #[test]
    fn the_flatpaks_accounts_come_over_once_and_replace_nothing() {
        let home = std::env::temp_dir().join(format!("goosic-former-{}", uuid::Uuid::new_v4()));
        let theirs = home.join(FLATPAK).join("config/goosic");
        let ours = home.join(".config/goosic");
        assert!(bring(&theirs, &ours).is_ok(), "no Flatpak is no error");
        assert!(!ours.exists());

        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("accounts.json"), b"theirs").unwrap();
        std::fs::write(theirs.join("settings.json"), b"theirs").unwrap();
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::write(ours.join("settings.json"), b"ours").unwrap();
        bring(&theirs, &ours).unwrap();
        let read = |name: &str| std::fs::read(ours.join(name)).unwrap();
        assert_eq!(read("accounts.json"), b"theirs");
        assert_eq!(read("settings.json"), b"ours");
        assert!(theirs.join("accounts.json").exists(), "read, never moved");

        std::fs::write(theirs.join("discord_presence"), b"1\n").unwrap();
        assert!(switched_on(&theirs.join("discord_presence")));
        assert!(!switched_on(&theirs.join("absent")));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Nothing may have been chosen since, so there may be no new file yet.
    #[test]
    fn settings_that_started_over_do_not_become_the_flatpaks() {
        let home = std::env::temp_dir().join(format!("goosic-former-{}", uuid::Uuid::new_v4()));
        let (theirs, ours) = (home.join("theirs"), home.join("ours"));
        for folder in [&theirs, &ours] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(theirs.join("accounts.json"), b"theirs").unwrap();
        std::fs::write(theirs.join("settings.json"), b"theirs").unwrap();
        std::fs::write(ours.join("settings.damaged.json"), b"{").unwrap();
        bring(&theirs, &ours).unwrap();
        let brought = ["accounts.json", "settings.json"].map(|name| ours.join(name).exists());
        std::fs::remove_dir_all(home).unwrap();
        assert_eq!(brought, [true, false]);
    }

    #[test]
    fn winuis_preferences_are_read_and_a_broken_file_is_none() {
        let kept = br#"{"recentSearches":["one"],"discordStatus":true,"window":{"x":1},
            "materialTransparency":40}"#;
        let kept = from_windows(kept);
        assert_eq!(kept.recent_searches, ["one"]);
        assert!(kept.discord_status && !kept.debug_mode && kept.close_to_tray);
        assert_eq!(
            kept.performance_mode,
            crate::preferences::PerformanceMode::Auto
        );
        assert_eq!(
            from_windows(br#"{"efficiencyMode":true}"#).performance_mode,
            crate::preferences::PerformanceMode::On
        );
        let off = from_windows(br#"{"closeToTray":false}"#);
        assert!(!off.close_to_tray);
        assert_eq!(from_windows(b"{"), Default::default());
    }
}
