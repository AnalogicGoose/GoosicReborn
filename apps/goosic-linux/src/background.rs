//! Running with the window closed.
//!
//! Closing Goosic's window hides it and keeps the music playing; quitting is explicit — Ctrl+Q, the
//! status icon's menu, or a media panel's Quit. The first time the window goes away the desktop is
//! told so, because a player that keeps sounding after its window disappears is otherwise a player
//! nobody can find. While music is audible the session is asked not to suspend, and asked again as
//! soon as it is not, so a paused Goosic never keeps a laptop awake. Inside a Flatpak the Background
//! portal is asked for permission to keep running, which is what stops the sandbox from counting a
//! windowless app as finished; `autostart` makes that request. Its answer is read rather than
//! assumed: if the desktop refuses, closing the window minimises it instead of hiding it, because a
//! hidden window the desktop may end at any moment would cut the music off with nothing left on
//! screen to bring it back.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

/// What the Background portal said about running with no window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Not in a Flatpak, so there is nobody to ask and nothing ends a windowless process.
    NotSandboxed,
    /// Asked, and no answer yet. Treated as granted: the request is made at launch, long before a
    /// person closes the window, and refusing to hide on a slow portal would be worse.
    Pending,
    Granted,
    Denied,
    /// The portal is missing or failed; the sandbox may still allow it.
    Unavailable,
}

/// What closing the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    Hide,
    Minimize,
}

/// Hiding is safe unless the desktop said it will not let a windowless Goosic run.
pub fn close_action(permission: Permission) -> CloseAction {
    match permission {
        Permission::Denied => CloseAction::Minimize,
        _ => CloseAction::Hide,
    }
}

/// Reads a portal `Response`: `(u response, a{sv} results)`. Code 0 with `background: true` is a
/// grant; code 1 is the person declining; anything else is the portal giving up.
pub fn read_response(parameters: &glib::Variant) -> Permission {
    if parameters.type_().as_str() != "(ua{sv})" {
        return Permission::Unavailable;
    }
    let Some(code) = parameters.child_value(0).get::<u32>() else {
        return Permission::Unavailable;
    };
    let results = glib::VariantDict::new(Some(&parameters.child_value(1)));
    match code {
        0 => match results.lookup::<bool>("background") {
            Ok(Some(true)) => Permission::Granted,
            Ok(Some(false)) => Permission::Denied,
            _ => Permission::Unavailable,
        },
        1 => Permission::Denied,
        _ => Permission::Unavailable,
    }
}

/// The object path the portal will answer on for `token`, known before asking so the answer cannot
/// arrive before anyone is listening for it. `sender` is the connection's unique name.
pub fn request_path(sender: &str, token: &str) -> String {
    let sender = sender.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

pub struct Background {
    /// Keeps the application running while no window is shown.
    _hold: gio::ApplicationHoldGuard,
    announced: Cell<bool>,
    permission: Rc<Cell<Permission>>,
    /// The session's inhibition cookie while music is audible, or 0.
    inhibit: Cell<u32>,
    app: glib::WeakRef<gtk::Application>,
    window: RefCell<Option<glib::WeakRef<gtk::ApplicationWindow>>>,
}

impl Background {
    pub fn start(app: &gtk::Application, window: &gtk::ApplicationWindow) -> Rc<Background> {
        let quit = gio::SimpleAction::new("quit", None);
        {
            let app = app.downgrade();
            quit.connect_activate(move |_, _| {
                if let Some(app) = app.upgrade() {
                    app.quit();
                }
            });
        }
        app.add_action(&quit);
        app.set_accels_for_action("app.quit", &["<Control>q"]);
        app.set_accels_for_action("window.close", &["<Control>w"]);

        let background = Rc::new(Background {
            _hold: app.hold(),
            announced: Cell::new(false),
            permission: Rc::new(Cell::new(Permission::NotSandboxed)),
            inhibit: Cell::new(0),
            app: app.downgrade(),
            window: RefCell::new(Some(window.downgrade())),
        });
        let weak = Rc::downgrade(&background);
        window.connect_close_request(move |window| {
            let Some(background) = weak.upgrade() else {
                window.set_visible(false);
                return glib::Propagation::Stop;
            };
            match close_action(background.permission.get()) {
                CloseAction::Hide => {
                    window.set_visible(false);
                    background.announce_once();
                }
                CloseAction::Minimize => {
                    window.minimize();
                    background.announce_refusal_once();
                }
            }
            glib::Propagation::Stop
        });
        // Asking again with the stored choice keeps the portal from undoing Launch at login.
        let permission = Rc::clone(&background.permission);
        crate::autostart::request_background(
            crate::autostart::state().unwrap_or(false),
            move |answer| permission.set(answer),
        );
        background
    }

    fn announce_refusal_once(&self) {
        if self.announced.replace(true) {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let notification = gio::Notification::new("Goosic stays open to keep playing");
        notification.set_body(Some(
            "This desktop does not allow Goosic to run in the background, so closing the window \
             minimises it. Quit from the status icon or with Ctrl+Q.",
        ));
        app.send_notification(Some("background"), &notification);
    }

    fn announce_once(&self) {
        if self.announced.replace(true) {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let notification = gio::Notification::new("Goosic is still running");
        notification.set_body(Some(
            "Closing the window keeps the music playing. Open Goosic again to bring it back, or \
             quit from the status icon or with Ctrl+Q.",
        ));
        app.send_notification(Some("background"), &notification);
    }

    /// Keeps the session awake while music plays, and lets it sleep as soon as it does not.
    pub fn set_audible(&self, audible: bool) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let cookie = self.inhibit.get();
        if audible && cookie == 0 {
            let window = self
                .window
                .borrow()
                .as_ref()
                .and_then(glib::WeakRef::upgrade);
            let cookie = app.inhibit(
                window.as_ref(),
                gtk::ApplicationInhibitFlags::SUSPEND,
                Some("Playing music"),
            );
            self.inhibit.set(cookie);
        } else if !audible && cookie != 0 {
            app.uninhibit(cookie);
            self.inhibit.set(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(code: u32, background: Option<bool>) -> glib::Variant {
        let results = glib::VariantDict::new(None);
        if let Some(background) = background {
            results.insert_value("background", &background.to_variant());
            results.insert_value("autostart", &false.to_variant());
        }
        glib::Variant::tuple_from_iter([code.to_variant(), results.end()])
    }

    #[test]
    fn the_portal_answer_is_read_not_assumed() {
        assert_eq!(read_response(&response(0, Some(true))), Permission::Granted);
        assert_eq!(read_response(&response(0, Some(false))), Permission::Denied);
        assert_eq!(read_response(&response(1, None)), Permission::Denied);
        assert_eq!(read_response(&response(2, None)), Permission::Unavailable);
        assert_eq!(read_response(&response(0, None)), Permission::Unavailable);
        assert_eq!(
            read_response(&"nonsense".to_variant()),
            Permission::Unavailable
        );
    }

    #[test]
    fn a_refused_background_minimises_instead_of_hiding_a_playing_window() {
        assert_eq!(close_action(Permission::Denied), CloseAction::Minimize);
        for hides in [
            Permission::NotSandboxed,
            Permission::Pending,
            Permission::Granted,
            Permission::Unavailable,
        ] {
            assert_eq!(close_action(hides), CloseAction::Hide, "{hides:?}");
        }
    }

    #[test]
    fn the_answer_path_is_known_before_asking() {
        assert_eq!(
            request_path(":1.42", "goosic7"),
            "/org/freedesktop/portal/desktop/request/1_42/goosic7"
        );
    }
}
