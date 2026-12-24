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
        // Whole or not at all: half an account file would read as a broken one.
        let partial = to.with_extension("partial");
        std::fs::copy(&from, &partial)?;
        crate::files::sync(&std::fs::File::options().write(true).open(&partial)?)?;
        std::fs::rename(partial, to)?;
    }
    Ok(())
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
        performance_mode: theirs.efficiency_mode,
        close_to_tray: theirs.close_to_tray.unwrap_or(true),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!kept.performance_mode);
        assert!(from_windows(br#"{"efficiencyMode":true}"#).performance_mode);
        let off = from_windows(br#"{"closeToTray":false}"#);
        assert!(!off.close_to_tray);
        assert_eq!(from_windows(b"{"), Default::default());
    }
}
