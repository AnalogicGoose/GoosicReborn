//! The keys that work anywhere in the window. They are Windows' on Windows and Linux, and the
//! Mac's own on the Mac (UI_DESIGN.md, keyboard).

use gpui::Keystroke;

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
            Search | Find | Lyrics | UpNext | FullPlayer | FullScreen | Sidebar | Settings
        )
    }
}

/// How a menu writes the shortcut `key` makes with the main modifier.
pub fn hint(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// How a menu writes Alt with an arrow key: the Option sign and the arrow on the Mac, as its own
/// menus do, and the key names elsewhere.
pub fn alt_hint(up: bool) -> &'static str {
    match (cfg!(target_os = "macos"), up) {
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
    let held = &key.modifiers;
    let main = if mac { held.platform } else { held.control };
    let other = if mac { held.control } else { held.platform };
    let (alt, shift) = (held.alt, held.shift);
    if other {
        return None;
    }
    let name = key.key.as_str();
    Some(match (name, main, alt, shift) {
        ("space", false, false, false) if !typing && !control => Toggle,
        ("right", false, false, true) if !typing => Forward,
        ("left", false, false, true) if !typing => Backward,
        ("right", true, false, false) if !typing => Next,
        ("left", true, false, false) if !typing => Previous,
        ("up", true, false, false) if !typing => Louder,
        ("down", true, false, false) if !typing => Quieter,
        ("m", true, false, false) if !mac => Mute,
        ("m", true, true, false) if mac => MiniPlayer,
        ("m", true, false, true) if !mac => MiniPlayer,
        ("s", true, false, false) => Shuffle,
        ("r", true, false, false) => Repeat,
        ("b", false, true, true) => Like,
        ("f", true, false, false) => Search,
        ("f", true, false, true) if mac => Find,
        ("f", true, true, false) if !mac => Find,
        ("f", true, false, true) if !mac => FullPlayer,
        ("l", true, false, false) if !mac => Lyrics,
        ("l", true, true, false) if mac => Lyrics,
        ("q", true, false, false) if !mac => UpNext,
        ("u", true, true, false) if mac => UpNext,
        ("b", true, false, false) => Sidebar,
        (",", true, false, false) => Settings,
        ("[", true, false, false) if mac => Back,
        ("left", false, true, false) if !mac && !typing => Back,
        ("f11", false, false, false) => FullScreen,
        _ => return None,
    })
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
