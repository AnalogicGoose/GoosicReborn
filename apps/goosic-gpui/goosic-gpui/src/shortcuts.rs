//! The keys that work anywhere in the window. They are Windows' on Windows and Linux, and the
//! Mac's own on the Mac (UI_DESIGN.md, keyboard).

use goosic_gpui_kit::system;
use std::sync::OnceLock;

use gpui::{Keystroke, OperatingSystem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Toggle,
    Next,
    Previous,
    /// Ten seconds on, or back.
    Forward,
    Backward,
    Louder,
    Quieter,
    Mute,
    Shuffle,
    Repeat,
    Like,
    Search,
    QuickActions,
    Find,
    Lyrics,
    UpNext,
    MiniPlayer,
    FullPlayer,
    FullScreen,
    Sidebar,
    Settings,
    Back,
}

impl Shortcut {
    /// Whether what it does is seen in the main window, which may be put away.
    pub fn shows_the_window(self) -> bool {
        use Shortcut::*;
        matches!(
            self,
            Search
                | QuickActions
                | Find
                | Lyrics
                | UpNext
                | FullPlayer
                | FullScreen
                | Sidebar
                | Settings
        )
    }
}

/// How a menu writes the shortcut `key` makes with the main modifier.
pub fn hint(key: &str) -> String {
    if system::mac() {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

// The window dispatcher and the shortcut finder use the same keys. "secondary" is resolved by
// GPUI to Command on macOS and Control elsewhere. A missing entry is deliberately not a shortcut.
fn window_bindings(mac: bool) -> &'static [(Shortcut, Keystroke)] {
    use Shortcut::*;
    static MAC: OnceLock<Vec<(Shortcut, Keystroke)>> = OnceLock::new();
    static PC: OnceLock<Vec<(Shortcut, Keystroke)>> = OnceLock::new();
    let os = if mac {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Windows
    };
    let cache = if mac { &MAC } else { &PC };
    cache.get_or_init(|| {
        [
            (Toggle, "space"),
            (Forward, "shift-right"),
            (Backward, "shift-left"),
            (Next, "secondary-right"),
            (Previous, "secondary-left"),
            (Louder, "secondary-up"),
            (Quieter, "secondary-down"),
            (MiniPlayer, if mac { "cmd-alt-m" } else { "ctrl-shift-m" }),
            (Shuffle, "secondary-s"),
            (Repeat, "secondary-r"),
            (Like, "alt-shift-b"),
            (Search, "secondary-f"),
            (QuickActions, "secondary-k"),
            (Find, if mac { "cmd-shift-f" } else { "ctrl-alt-f" }),
            (Lyrics, if mac { "cmd-alt-l" } else { "ctrl-l" }),
            (UpNext, if mac { "cmd-alt-u" } else { "ctrl-q" }),
            (Sidebar, "secondary-b"),
            (Settings, "secondary-,"),
            (Back, if mac { "cmd-[" } else { "alt-left" }),
            (FullScreen, "f11"),
        ]
        .into_iter()
        .chain((!mac).then_some((Mute, "ctrl-m")))
        .chain((!mac).then_some((FullPlayer, "ctrl-shift-f")))
        .map(|(action, keys)| {
            (
                action,
                Keystroke::parse_with_os(keys, os).expect("static window binding"),
            )
        })
        .collect()
    })
}

/// This exception is delivered by the Mac's native menu, not the shell's raw key handler.
pub const MAC_FULL_PLAYER_KEYS: &str = "ctrl-cmd-shift-f";

/// The actual direct key, if this platform has one. Command-M belongs to Minimize on macOS.
pub fn direct_key(action: Shortcut, mac: bool) -> Option<&'static Keystroke> {
    if mac && action == Shortcut::FullPlayer {
        static KEY: OnceLock<Keystroke> = OnceLock::new();
        return Some(
            KEY.get_or_init(|| {
                Keystroke::parse(MAC_FULL_PLAYER_KEYS).expect("native menu binding")
            }),
        );
    }
    window_bindings(mac)
        .iter()
        .find(|(a, _)| *a == action)
        .map(|(_, key)| key)
}

/// How a menu writes Alt with an arrow key: the Option sign and the arrow on the Mac, as its own
/// menus do, and the key names elsewhere.
pub fn alt_hint(up: bool) -> &'static str {
    match (system::mac(), up) {
        (true, true) => "⌥↑",
        (true, false) => "⌥↓",
        (false, true) => "Alt+Up",
        (false, false) => "Alt+Down",
    }
}

/// `typing` is while a field has the keyboard, whose own keys come first. `control` is while a
/// button has it, which Space presses; a song's row leaves Space to the window.
pub fn shortcut(key: &Keystroke, mac: bool, typing: bool, control: bool) -> Option<Shortcut> {
    use Shortcut::*;
    // Preserve the native function modifier and the produced character exactly as before: only
    // the physical key and four window modifiers take part in matching.
    let held = &key.modifiers;
    let (action, _) = window_bindings(mac).iter().find(|(_, bound)| {
        bound.key == key.key
            && held.platform == bound.modifiers.platform
            && held.control == bound.modifiers.control
            && held.alt == bound.modifiers.alt
            && held.shift == bound.modifiers.shift
    })?;
    match action {
        Toggle if typing || control => None,
        Forward | Backward | Next | Previous | Louder | Quieter if typing => None,
        Back if !mac && typing => None,
        _ => Some(*action),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(keys: &'static str, mac: bool, typing: bool) -> Option<Shortcut> {
        shortcut(&Keystroke::parse(keys).unwrap(), mac, typing, false)
    }

    #[test]
    fn each_system_has_its_own_keys() {
        assert_eq!(pressed("ctrl-right", false, false), Some(Shortcut::Next));
        assert_eq!(pressed("cmd-right", true, false), Some(Shortcut::Next));
        assert_eq!(pressed("ctrl-right", true, false), None);
        assert_eq!(pressed("ctrl-l", false, false), Some(Shortcut::Lyrics));
        assert_eq!(pressed("cmd-alt-l", true, false), Some(Shortcut::Lyrics));
        assert_eq!(pressed("alt-left", false, false), Some(Shortcut::Back));
        assert_eq!(pressed("f11", false, false), Some(Shortcut::FullScreen));
        // Quitting is the Mac's.
        assert_eq!(pressed("cmd-q", true, false), None);
        assert_eq!(pressed("cmd-k", true, true), Some(Shortcut::QuickActions));
        assert_eq!(pressed("ctrl-k", false, true), Some(Shortcut::QuickActions));
    }

    #[test]
    fn a_menu_writes_alt_with_an_arrow_the_systems_way() {
        let (up, down) = (alt_hint(true), alt_hint(false));
        if cfg!(target_os = "macos") {
            assert_eq!((up, down), ("⌥↑", "⌥↓"));
        } else {
            assert_eq!((up, down), ("Alt+Up", "Alt+Down"));
        }
    }

    #[test]
    fn a_field_keeps_the_keys_that_edit_it() {
        for keys in ["space", "shift-left", "ctrl-left", "ctrl-up", "alt-left"] {
            assert_eq!(pressed(keys, false, true), None, "{keys}");
        }
        assert_eq!(pressed("ctrl-f", false, true), Some(Shortcut::Search));
    }

    #[test]
    fn space_presses_the_button_that_has_the_keyboard() {
        let space = Keystroke::parse("space").unwrap();
        assert_eq!(shortcut(&space, false, false, true), None);
        assert_eq!(
            shortcut(&space, false, false, false),
            Some(Shortcut::Toggle)
        );
    }
}
