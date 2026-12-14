//! Starting Goosic when the listener signs in, as Launch at startup does on Windows and Open at
//! login on the Mac.
//!
//! A launch at sign-in carries `--background`: Goosic starts with its window hidden, ready for the
//! media keys and the status icon, and the next launch shows the window. Inside the Flatpak the
//! Background portal writes and removes the autostart entry, since the sandbox cannot reach
//! `~/.config/autostart`; the portal cannot be asked what it holds, so the choice is also kept in
//! Goosic's own configuration. A native install writes the XDG autostart entry itself, and that
//! file is the source of truth, so removing it in the desktop's own settings is reflected here. A
//! build run from a Cargo target directory is not offered the choice: it moves, and an entry
//! pointing at a build that is gone is the kind of leftover nobody can find.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::background::{read_response, request_path, Permission};

/// The argument a launch at sign-in carries.
pub const BACKGROUND_ARGUMENT: &str = "background";

/// The command the Flatpak's manifest installs.
const FLATPAK_COMMAND: &str = "goosic-linux";

fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Whether this copy can start at sign-in: `None` when it cannot, otherwise whether it does.
pub fn state() -> Option<bool> {
    if in_flatpak() {
        return Some(read_flatpak_preference());
    }
    let exe = installed_executable()?;
    let text = std::fs::read_to_string(entry_path()).ok();
    Some(text.is_some_and(|text| text == desktop_entry(&exe)))
}

/// Turns starting at sign-in on or off. Returns the reason when it could not be changed.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if in_flatpak() {
        write_flatpak_preference(enabled);
        // The window's close behaviour keeps the answer from launch; this request only moves the
        // login item.
        request_background(enabled, |_| {});
        return Ok(());
    }
    let exe = installed_executable()
        .ok_or_else(|| "Only an installed Goosic can start at login.".to_owned())?;
    let path = entry_path();
    let result = if enabled {
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, desktop_entry(&exe)))
    } else {
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    };
    result.map_err(|_| "Goosic couldn’t change its login item.".to_owned())
}

/// Asks the Background portal to let Goosic keep running with no window, and whether it starts at
/// sign-in, and tells `on_answer` what the portal said: `Pending` once asked, then its answer, or
/// `Unavailable` when there is no portal to ask. Outside a Flatpak there is nothing to ask, and
/// `on_answer` is not called: a native process is not ended for having closed its window, and its
/// autostart entry is its own to write.
pub fn request_background(autostart: bool, on_answer: impl Fn(Permission) + 'static) {
    if !in_flatpak() {
        return;
    }
    let Ok(connection) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        on_answer(Permission::Unavailable);
        return;
    };
    let Some(sender) = connection.unique_name() else {
        on_answer(Permission::Unavailable);
        return;
    };
    let on_answer = Rc::new(on_answer);
    on_answer(Permission::Pending);
    // The answer arrives on a path named by this token, so it is subscribed to before asking.
    let token = format!("goosic{}", std::process::id());
    let path = request_path(&sender, &token);
    let subscription: Rc<RefCell<Option<gio::SignalSubscription>>> = Rc::default();
    {
        let on_answer = Rc::clone(&on_answer);
        let held = Rc::clone(&subscription);
        let id = connection.subscribe_to_signal(
            Some("org.freedesktop.portal.Desktop"),
            Some("org.freedesktop.portal.Request"),
            Some("Response"),
            Some(&path),
            None,
            gio::DBusSignalFlags::NO_MATCH_RULE,
            move |signal| {
                let answer = read_response(signal.parameters);
                eprintln!("goosic: the Background portal answered {answer:?}");
                on_answer(answer);
                // One answer per request; dropping the subscription unsubscribes.
                held.borrow_mut().take();
            },
        );
        *subscription.borrow_mut() = Some(id);
    }
    let options = glib::VariantDict::new(None);
    options.insert_value("handle_token", &token.to_variant());
    options.insert_value(
        "reason",
        &"Goosic keeps playing when its window is closed, and can start when you sign in."
            .to_variant(),
    );
    options.insert_value("autostart", &autostart.to_variant());
    options.insert_value(
        "commandline",
        &vec![
            FLATPAK_COMMAND.to_owned(),
            format!("--{BACKGROUND_ARGUMENT}"),
        ]
        .to_variant(),
    );
    let parameters = glib::Variant::tuple_from_iter(["".to_variant(), options.end()]);
    connection.call(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Background",
        "RequestBackground",
        Some(&parameters),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        None::<&gio::Cancellable>,
        move |result| {
            if let Err(error) = result {
                eprintln!("goosic: the Background portal is unavailable: {error}");
                on_answer(Permission::Unavailable);
                subscription.borrow_mut().take();
            }
        },
    );
}

/// The running executable, when it is an installed one rather than a build in a Cargo target
/// directory.
fn installed_executable() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    is_installed(&exe).then_some(exe)
}

fn is_installed(exe: &Path) -> bool {
    !exe.components()
        .any(|part| part.as_os_str() == "target" || part.as_os_str() == "deps")
}

fn entry_path() -> PathBuf {
    glib::user_config_dir()
        .join("autostart")
        .join(format!("{}.desktop", crate::APP_ID))
}

/// The XDG autostart entry for `exe`.
fn desktop_entry(exe: &Path) -> String {
    let exe = exe.to_string_lossy();
    // The Exec key quotes a path with spaces; a backslash or quote inside it is escaped.
    let quoted = if exe.contains([' ', '"', '\\', '\'', '$', '`']) {
        format!(
            "\"{}\"",
            exe.replace('\\', "\\\\\\\\")
                .replace('"', "\\\\\"")
                .replace('$', "\\\\$")
                .replace('`', "\\\\`")
        )
    } else {
        exe.into_owned()
    };
    format!(
        "[Desktop Entry]\nType=Application\nName=Goosic\nComment=Start Goosic quietly when you sign in\n\
         Exec={quoted} --{BACKGROUND_ARGUMENT}\nIcon={}\nTerminal=false\nNoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
        crate::APP_ID
    )
}

fn flatpak_preference_path() -> PathBuf {
    glib::user_config_dir()
        .join("goosic")
        .join("launch_at_login")
}

fn read_flatpak_preference() -> bool {
    std::fs::read_to_string(flatpak_preference_path()).is_ok_and(|text| text.trim() == "1")
}

fn write_flatpak_preference(enabled: bool) {
    let path = flatpak_preference_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, if enabled { "1\n" } else { "0\n" });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_in_a_target_directory_is_not_offered_a_login_item() {
        assert!(is_installed(Path::new("/usr/bin/goosic-linux")));
        assert!(is_installed(Path::new("/opt/Goosic/goosic-linux")));
        assert!(!is_installed(Path::new(
            "/home/me/goosic/target/debug/goosic-linux"
        )));
    }

    #[test]
    fn the_entry_starts_quietly_and_quotes_a_path_with_spaces() {
        let plain = desktop_entry(Path::new("/usr/bin/goosic-linux"));
        assert!(plain.contains("\nExec=/usr/bin/goosic-linux --background\n"));
        assert!(plain.contains("\nIcon=io.github.analogicgoose.Goosic\n"));
        assert!(plain.starts_with("[Desktop Entry]\nType=Application\n"));
        let spaced = desktop_entry(Path::new("/opt/My Apps/goosic-linux"));
        assert!(spaced.contains("\nExec=\"/opt/My Apps/goosic-linux\" --background\n"));
    }
}
