//! Pausing when the computer goes to sleep.
//!
//! WebKit treats system sleep as an interruption of the page's media and resumes whatever was
//! playing when the machine wakes, so a song left playing at lid close starts again on its own.
//! macOS and Windows pause when the system announces sleep, as the listener's own pause, so waking
//! is silent until someone presses Play. On Linux the announcement is logind's `PrepareForSleep`
//! signal on the system bus, sent with `true` before sleeping and `false` after waking.
//!
//! Keeping the session awake while music plays (see `background`) stops an idle suspend, not a
//! lid close or a suspend the listener chose, which is what this covers. Without a system bus,
//! such as a sandbox that may not reach logind, playback still works; the machine just resumes
//! where it left off.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::{gio, glib};

/// Holds logind's subscription for as long as the shell runs.
pub struct SystemSleep {
    _subscription: Rc<RefCell<Option<gio::SignalSubscription>>>,
}

impl SystemSleep {
    /// Calls `on_sleep` each time the system is about to sleep. The bus is reached
    /// asynchronously, so startup never waits on it.
    pub fn watch(on_sleep: impl Fn() + 'static) -> SystemSleep {
        let subscription = Rc::new(RefCell::new(None));
        let holder = subscription.clone();
        gio::bus_get(gio::BusType::System, gio::Cancellable::NONE, move |bus| {
            let connection = match bus {
                Ok(connection) => connection,
                Err(error) => {
                    eprintln!("goosic: no system bus, so sleep will not pause playback: {error}");
                    return;
                }
            };
            let watched = connection.subscribe_to_signal(
                Some("org.freedesktop.login1"),
                Some("org.freedesktop.login1.Manager"),
                Some("PrepareForSleep"),
                Some("/org/freedesktop/login1"),
                None,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if is_entering_sleep(signal.parameters) {
                        on_sleep();
                    }
                },
            );
            *holder.borrow_mut() = Some(watched);
        });
        SystemSleep {
            _subscription: subscription,
        }
    }
}

/// Whether a `PrepareForSleep` signal announces sleep, as opposed to the wake that follows it.
pub fn is_entering_sleep(parameters: &glib::Variant) -> bool {
    parameters
        .get::<(bool,)>()
        .is_some_and(|(entering,)| entering)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::prelude::ToVariant;

    #[test]
    fn only_the_announcement_before_sleep_pauses() {
        assert!(is_entering_sleep(&(true,).to_variant()));
        assert!(!is_entering_sleep(&(false,).to_variant()), "waking up");
        assert!(
            !is_entering_sleep(&"true".to_variant()),
            "not logind's shape"
        );
    }
}
