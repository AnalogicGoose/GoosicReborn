//! Read-only descriptions of real desktop bindings. Searching a chord only selects an action;
//! it neither synthesizes keyboard input nor creates an app/global shortcut.
use super::Action;
use crate::shortcuts::direct_key;
use gpui::{Keystroke, OperatingSystem};

pub(super) fn direct(action: Action, mac: bool) -> Option<&'static Keystroke> {
    match action {
        Action::Key(key) => direct_key(key, mac),
        Action::Focus(_) | Action::Sleep(_) => None,
    }
}

/// The same binding in desktop notation and in words for assistive technology.
pub(super) fn hint(key: &Keystroke, mac: bool) -> (String, String) {
    let held = &key.modifiers;
    let mut symbols = Vec::new();
    let mut words = Vec::new();
    for (on, symbol, word) in [
        (held.control, if mac { "⌃" } else { "Ctrl" }, "Control"),
        (
            held.alt,
            if mac { "⌥" } else { "Alt" },
            if mac { "Option" } else { "Alt" },
        ),
        (held.shift, if mac { "⇧" } else { "Shift" }, "Shift"),
        (held.platform, "⌘", "Command"),
    ] {
        if on {
            symbols.push(symbol);
            words.push(word);
        }
    }
    let letter = key.key.to_ascii_uppercase();
    let (symbol, word) = match key.key.as_str() {
        "space" => ("Space", "Space"),
        "left" => ("←", "Left arrow"),
        "right" => ("→", "Right arrow"),
        "," => (",", "Comma"),
        _ => (letter.as_str(), letter.as_str()),
    };
    symbols.push(symbol);
    words.push(word);
    (symbols.join(if mac { "" } else { "+" }), words.join(" + "))
}

/// Accept the printed chord, its spoken form, or a usual abbreviation. Modifiers must match
/// exactly: finding Ctrl+F must never also select Ctrl+Shift+F.
pub(super) fn parse_query(query: &str, mac: bool) -> Option<Keystroke> {
    if query.is_empty() || query.len() > 96 {
        return None;
    }
    let expanded = query
        .to_lowercase()
        .replace('⌘', " cmd ")
        .replace('⌥', " alt ")
        .replace('⌃', " ctrl ")
        .replace('⇧', " shift ")
        .replace('←', " left ")
        .replace('→', " right ")
        .replace(['+', '-'], " ");
    let tokens: Vec<_> = expanded
        .split_whitespace()
        .filter_map(|word| match word {
            "command" => Some("cmd"),
            "control" => Some("ctrl"),
            "option" => Some("alt"),
            "comma" => Some(","),
            "arrow" => None,
            other => Some(other),
        })
        .collect();
    let (last, modifiers) = tokens.split_last()?;
    if !(last.len() == 1 || matches!(*last, "space" | "left" | "right"))
        || !modifiers
            .iter()
            .all(|part| matches!(*part, "cmd" | "ctrl" | "shift" | "alt"))
    {
        return None;
    }
    let os = if mac {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Windows
    };
    Keystroke::parse_with_os(&tokens.join("-"), os).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{shortcut, Shortcut::*};

    #[test]
    fn every_displayed_chord_and_its_description_find_the_actual_key() {
        for mac in [false, true] {
            for entry in super::super::ENTRIES {
                let Some(key) = direct(entry.action, mac) else {
                    continue;
                };
                let (label, spoken) = hint(key, mac);
                assert_eq!(parse_query(&label, mac).as_ref(), Some(key), "{label}");
                assert_eq!(parse_query(&spoken, mac).as_ref(), Some(key), "{spoken}");
                if !(mac && entry.action == Action::Key(FullPlayer)) {
                    assert_eq!(
                        shortcut(key, mac, false, false).map(Action::Key),
                        Some(entry.action)
                    );
                }
            }
        }
        assert_eq!(hint(direct_key(UpNext, true).unwrap(), true).0, "⌥⌘U");
        assert_eq!(hint(direct_key(UpNext, false).unwrap(), false).0, "Ctrl+Q");
        assert!(
            direct_key(Mute, true).is_none(),
            "Command-M minimizes on Mac"
        );
        assert_ne!(
            parse_query("Control F", false),
            parse_query("Control Shift F", false)
        );
    }
}
