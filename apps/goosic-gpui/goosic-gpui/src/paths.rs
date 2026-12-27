//! Where the shell finds the two programs it starts.
//!
//! An installed shell runs them from beside its own executable, found by path and never on
//! `PATH`, as the GTK shell runs `goosic-service`. A development build falls back to the
//! repository's build folders. An environment variable overrides both, for tests.

use std::ffi::OsString;
use std::path::PathBuf;

fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn beside_this_program(name: &str) -> Option<PathBuf> {
    let path = std::env::current_exe()
        .ok()?
        .parent()?
        .join(executable(name));
    path.is_file().then_some(path)
}

/// `goosic-service`: `GOOSIC_SERVICE_PATH`, then beside this program, then the root
/// workspace's release build.
pub fn service() -> OsString {
    std::env::var_os("GOOSIC_SERVICE_PATH")
        .or_else(|| beside_this_program("goosic-service").map(Into::into))
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../target/release")
                .join(executable("goosic-service"))
                .into()
        })
}

/// `goosic-web-host`: `GOOSIC_WEB_HOST_PATH`, then beside this program. It is a member of this
/// workspace, so a development build puts it there already; failing that, the release build.
pub fn web_host() -> OsString {
    std::env::var_os("GOOSIC_WEB_HOST_PATH")
        .or_else(|| beside_this_program("goosic-web-host").map(Into::into))
        .unwrap_or_else(|| {
            // Never a bare name, which the system would look up on `PATH`.
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../target/release")
                .join(executable("goosic-web-host"))
                .into()
        })
}

/// The folder the service keeps its settings in, by the same rule (`SettingsStore::default_path`).
pub fn settings_folder() -> Option<PathBuf> {
    let home = || folder_from("HOME");
    let base = if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        folder_from("APPDATA")?
    } else {
        folder_from("XDG_CONFIG_HOME").or_else(|| Some(home()?.join(".config")))?
    };
    Some(base.join("goosic"))
}

/// A folder the environment names, or `None` when the variable is unset, empty or relative. The XDG
/// base directory rules say to ignore such a value, and a relative one would put files in whatever
/// folder the program was started from. `goosic-service` reads its folders the same way.
pub fn folder_from(variable: &str) -> Option<PathBuf> {
    absolute(std::env::var_os(variable))
}

fn absolute(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// Where the log is written: the system's own place for one, or beside the settings.
pub fn log_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(folder_from("HOME")?.join("Library/Logs/Goosic"));
    }
    Some(settings_folder()?.join("logs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_or_relative_folder_in_the_environment_is_ignored() {
        assert_eq!(absolute(None), None);
        assert_eq!(absolute(Some("".into())), None);
        assert_eq!(absolute(Some("config".into())), None);
        let folder = std::env::temp_dir();
        assert_eq!(absolute(Some(folder.clone().into())), Some(folder));
    }
}
