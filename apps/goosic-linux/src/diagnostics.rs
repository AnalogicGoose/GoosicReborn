//! Debug mode: what Goosic says about how it works inside, kept out of sight unless asked for.
//!
//! As on the Mac, a listener sees plain messages only. With Debug mode on (Settings, Advanced) or
//! `GOOSIC_DEBUG` set in the environment, the player bar shows the technical status line and
//! Goosic writes its diagnostics to standard error. Debug mode is kept in
//! `$XDG_CONFIG_HOME/goosic/debug_mode`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

const DEBUG_FILE: &str = "debug_mode";

static DEBUG: AtomicBool = AtomicBool::new(false);
static LOADED: Once = Once::new();

/// Whether Debug mode is on, from the setting or the environment.
pub fn enabled() -> bool {
    LOADED.call_once(|| {
        let from_file =
            std::fs::read_to_string(preference_path()).is_ok_and(|text| parse_debug(&text));
        let from_env = std::env::var_os("GOOSIC_DEBUG").is_some_and(|value| value != "0");
        DEBUG.store(from_file || from_env, Ordering::Relaxed);
    });
    DEBUG.load(Ordering::Relaxed)
}

/// Turns Debug mode on or off and remembers it.
pub fn set_enabled(enabled: bool) {
    LOADED.call_once(|| {});
    DEBUG.store(enabled, Ordering::Relaxed);
    let path = preference_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, if enabled { "1\n" } else { "0\n" });
}

fn preference_path() -> PathBuf {
    gtk::glib::user_config_dir().join("goosic").join(DEBUG_FILE)
}

/// A failure as the listener reads it: one plain sentence, with the reason only in Debug mode.
pub fn failure(sentence: &str, detail: &str) -> String {
    failure_text(sentence, detail, enabled())
}

/// The same, with Debug mode given, so tests can check both forms.
pub fn failure_text(sentence: &str, detail: &str, debug: bool) -> String {
    let detail = detail.trim().trim_end_matches('.');
    if debug && !detail.is_empty() {
        format!("{sentence}: {detail}.")
    } else {
        format!("{sentence}.")
    }
}

/// Off unless the file says `1`.
fn parse_debug(text: &str) -> bool {
    text.trim() == "1"
}

/// Writes a diagnostic line to standard error, only in Debug mode.
macro_rules! diag {
    ($($arg:tt)*) => {
        if $crate::diagnostics::enabled() {
            eprintln!($($arg)*);
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_mode_is_off_unless_the_file_says_on() {
        assert!(parse_debug("1\n"));
        assert!(!parse_debug("0\n"));
        assert!(!parse_debug(""));
        assert!(!parse_debug("yes"));
    }

    #[test]
    fn failures_keep_the_reason_for_debug_mode() {
        assert_eq!(
            failure_text("Couldn't load lyrics", "timed out.", false),
            "Couldn't load lyrics."
        );
        assert_eq!(
            failure_text("Couldn't load lyrics", "timed out.", true),
            "Couldn't load lyrics: timed out."
        );
        assert_eq!(
            failure_text("Couldn't load lyrics", " ", true),
            "Couldn't load lyrics."
        );
    }
}
