//! Pausing when the computer goes to sleep.
//!
//! WebKit treats system sleep as an interruption of the page's media and resumes whatever was
//! playing when the machine wakes, so a song left playing at lid close starts again on its own.
//! macOS and Windows pause when the system announces sleep, as the listener's own pause, so waking
//! is silent until someone presses Play. On Linux the announcement is logind's `PrepareForSleep`
//! signal on the system bus, sent with `true` before sleeping and `false` after waking.
//!
//! That pause is a request to the page with only a moment before the machine sleeps, so it does
//! not always land, and a Bluetooth headset that reconnects on wake can send Play over MPRIS. So
//! the wake is reported too, and the shell keeps the song held after it (`SleepHold` in
//! `goosic-shell-support`): a song the page starts by itself is paused again, and a Play from the
//! desktop's media controls waits out a short grace. Goosic's own Play always plays.
//!
//! Keeping the session awake while music plays (see `background`) stops an idle suspend, not a
//! lid close or a suspend the listener chose, which is what this covers. Without a system bus,
//! such as a sandbox that may not reach logind, playback still works; the machine just resumes
//! where it left off.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use gtk::{gio, glib};

/// Holds logind's subscription for as long as the shell runs.
pub struct SystemSleep {
    _subscription: Rc<RefCell<Option<gio::SignalSubscription>>>,
}

impl SystemSleep {
    /// Calls `on_change(true)` each time the system is about to sleep and `on_change(false)` when
    /// it wakes. The bus is reached asynchronously, so startup never waits on it.
    pub fn watch(on_change: impl Fn(bool) + 'static) -> SystemSleep {
        let subscription = Rc::new(RefCell::new(None));
        let holder = subscription.clone();
        gio::bus_get(gio::BusType::System, gio::Cancellable::NONE, move |bus| {
            let connection = match bus {
                Ok(connection) => connection,
                Err(error) => {
                    diag!("goosic: no system bus, so sleep will not pause playback: {error}");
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
                    if let Some(entering) = sleep_announcement(signal.parameters) {
                        on_change(entering);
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

/// Whether a `PrepareForSleep` signal announces sleep (`true`) or the wake that follows it
/// (`false`). Anything not in logind's shape is neither.
pub fn sleep_announcement(parameters: &glib::Variant) -> Option<bool> {
    parameters.get::<(bool,)>().map(|(entering,)| entering)
}

/// Seconds on a clock that only moves forward, for the sleep hold's grace after waking.
pub fn hold_clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::prelude::ToVariant;

    #[test]
    fn sleep_and_wake_are_told_apart() {
        assert_eq!(sleep_announcement(&(true,).to_variant()), Some(true));
        assert_eq!(
            sleep_announcement(&(false,).to_variant()),
            Some(false),
            "waking up"
        );
        assert_eq!(
            sleep_announcement(&"true".to_variant()),
            None,
            "not logind's shape"
        );
    }

    #[test]
    fn the_hold_clock_never_goes_back() {
        let first = hold_clock();
        assert!(hold_clock() >= first);
    }
}
