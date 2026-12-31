//! Which system's ways the interface follows. That is the system it runs on, except on a Mac where a
//! developer has asked to see the Windows shell (Settings, debug mode).

use std::cell::Cell;

thread_local! {
    // Everything that asks is drawn on the main thread.
    static WINDOWS_PREVIEW: Cell<bool> = const { Cell::new(false) };
}

/// Whether the window's buttons, the keys, the typeface and the layout round them are the Mac's.
pub fn mac() -> bool {
    cfg!(target_os = "macos") && !previews_windows()
}

/// Whether a Mac is showing what Windows would.
pub fn previews_windows() -> bool {
    WINDOWS_PREVIEW.get()
}

/// Shows on a Mac what Windows would, or stops. It does nothing on another system.
pub fn preview_windows(on: bool) {
    let on = on && cfg!(target_os = "macos");
    WINDOWS_PREVIEW.set(on);
    gpui::hold_off_native_glass(on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mac_previews_windows() {
        assert_eq!(mac(), cfg!(target_os = "macos"));
        preview_windows(true);
        assert!(!mac());
        assert_eq!(previews_windows(), cfg!(target_os = "macos"));
        preview_windows(false);
        assert_eq!(mac(), cfg!(target_os = "macos"));
    }
}
