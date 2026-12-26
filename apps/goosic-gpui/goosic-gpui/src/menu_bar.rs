//! The Mac's menu bar: the system's own commands, and what the player and the window can do, with
//! the keys `shortcuts.rs` gives them. The keys are bound here as well, because a menu shows only
//! what is bound; a text field's own keys still come first, being nearer the keyboard.

use goosic_gpui_kit::text_field::edit;
use goosic_shell_support::navigation::RepeatMode;
use gpui::{actions, Action, App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType};

use crate::mac;
use crate::shortcuts::Shortcut;

/// A command the main window carries out, wherever the keyboard is.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = goosic, no_json)]
pub struct Press(pub Shortcut);

actions!(
    goosic,
    [
        About,
        CheckForUpdates,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        Minimize,
        Zoom,
        CloseWindow
    ]
);

const PRESSES: [(&str, Shortcut); 14] = [
    ("cmd-right", Shortcut::Next),
    ("cmd-left", Shortcut::Previous),
    ("cmd-s", Shortcut::Shuffle),
    ("cmd-r", Shortcut::Repeat),
    ("alt-shift-b", Shortcut::Like),
    ("cmd-f", Shortcut::Search),
    ("cmd-shift-f", Shortcut::Find),
    ("cmd-alt-l", Shortcut::Lyrics),
    ("cmd-alt-u", Shortcut::UpNext),
    ("cmd-alt-m", Shortcut::MiniPlayer),
    ("cmd-b", Shortcut::Sidebar),
    ("cmd-,", Shortcut::Settings),
    // These two are the Mac's alone, with Control held as well.
    (crate::shortcuts::MAC_FULL_PLAYER_KEYS, Shortcut::FullPlayer),
    ("ctrl-cmd-f", Shortcut::FullScreen),
];

/// What a title, a tick or a greyed command depends on.
#[derive(PartialEq)]
pub struct Shown {
    pub playing: bool,
    pub can_toggle: bool,
    pub can_skip: bool,
    pub has_song: bool,
    pub can_like: bool,
    pub liked: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
}

pub fn install(cx: &mut App) {
    cx.bind_keys(PRESSES.map(|(keys, pressed)| KeyBinding::new(keys, Press(pressed), None)));
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    cx.on_action(|_: &About, cx| cx.spawn(async |_| mac::about()).detach());
    cx.on_action(|_: &CheckForUpdates, _| mac::check_for_updates());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Minimize, cx| ask_window(mac::Ask::Minimize, cx));
    cx.on_action(|_: &Zoom, cx| ask_window(mac::Ask::Zoom, cx));
    cx.on_action(|_: &CloseWindow, cx| ask_window(mac::Ask::Close, cx));
}

/// AppKit answers by calling the window back, which GPUI can only take between its own turns. Asked
/// any sooner, the main window gets no say and closes for good, and the app quits with it.
fn ask_window(ask: mac::Ask, cx: &App) {
    cx.spawn(async move |_| mac::key_window(ask)).detach();
}

fn press(name: &'static str, pressed: Shortcut) -> MenuItem {
    MenuItem::action(name, Press(pressed))
}

pub fn show(shown: &Shown, cx: &App) {
    let mut goosic = vec![MenuItem::action("About Goosic", About)];
    if mac::updates_itself() {
        goosic.push(MenuItem::action("Check for Updates…", CheckForUpdates));
    }
    goosic.extend([
        MenuItem::separator(),
        press("Settings…", Shortcut::Settings),
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action("Hide Goosic", Hide),
        MenuItem::action("Hide Others", HideOthers),
        MenuItem::action("Show All", ShowAll),
        MenuItem::separator(),
        MenuItem::action("Quit Goosic", Quit),
    ]);
    let play = if shown.playing { "Pause" } else { "Play" };
    let like = if shown.liked {
        "Remove from Liked Music"
    } else {
        "Like"
    };
    let repeat = match shown.repeat {
        RepeatMode::Off => "Repeat",
        RepeatMode::All => "Repeat All",
        RepeatMode::One => "Repeat One",
    };
    cx.set_menus([
        Menu::new("Goosic").items(goosic),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", edit::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", edit::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", edit::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", edit::SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            press("Search", Shortcut::Search),
            press("Find in Playlist", Shortcut::Find),
        ]),
        Menu::new("View").items([
            press("Show or Hide Sidebar", Shortcut::Sidebar),
            press("Lyrics", Shortcut::Lyrics),
            press("Up Next", Shortcut::UpNext),
            MenuItem::separator(),
            // AppKit adds its own Enter Full Screen below.
            press("Full-Screen Player", Shortcut::FullPlayer).disabled(!shown.has_song),
        ]),
        Menu::new("Controls").items([
            press(play, Shortcut::Toggle).disabled(!shown.can_toggle),
            press("Next", Shortcut::Next).disabled(!shown.can_skip),
            press("Previous", Shortcut::Previous).disabled(!shown.can_skip),
            MenuItem::separator(),
            press(like, Shortcut::Like).disabled(!shown.can_like),
            press("Shuffle", Shortcut::Shuffle).checked(shown.shuffle),
            press(repeat, Shortcut::Repeat).checked(shown.repeat != RepeatMode::Off),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Close", CloseWindow),
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::separator(),
            press("Mini Player", Shortcut::MiniPlayer),
        ]),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::shortcut;
    use gpui::Keystroke;

    #[test]
    fn a_menu_shows_the_keys_that_work() {
        for (keys, pressed) in PRESSES {
            let key = Keystroke::parse(keys).unwrap();
            if !key.modifiers.control {
                assert_eq!(shortcut(&key, true, false, false), Some(pressed), "{keys}");
            }
        }
    }
}
