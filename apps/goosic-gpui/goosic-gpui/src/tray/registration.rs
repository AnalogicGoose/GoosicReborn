//! Keep the registration tied to the watcher that actually accepted it. The watcher may appear
//! later than the tray item or restart while Goosic is in the background.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// Sleeping between watcher checks must not hold up the UI thread that joins this worker.
pub(super) fn poll_until_stopped(stop: Receiver<()>, every: Duration, mut poll: impl FnMut()) {
    while let Err(RecvTimeoutError::Timeout) = stop.recv_timeout(every) {
        if !matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            break;
        }
        poll();
    }
}

#[derive(Default)]
pub(super) struct WatcherRegistration {
    registered_owner: Option<String>,
}

impl WatcherRegistration {
    /// The current unique bus owner, and a registration attempt addressed to that exact owner.
    /// A failed call never marks an owner as registered; the next poll may retry it.
    pub(super) fn observe(&mut self, owner: Option<String>, register: impl FnOnce(&str) -> bool) {
        if owner == self.registered_owner {
            return;
        }
        self.registered_owner = None;
        if let Some(owner) = owner {
            if register(&owner) {
                self.registered_owner = Some(owner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_ends_the_wait_before_another_dbus_poll() {
        use std::sync::mpsc::channel;

        let (stop, stopped) = channel();
        let (ready, started) = channel();
        let (done, finished) = channel();
        let worker = std::thread::spawn(move || {
            ready.send(()).unwrap();
            poll_until_stopped(stopped, Duration::from_secs(60), || {
                panic!("unexpected poll")
            });
            done.send(()).unwrap();
        });
        started.recv().unwrap();
        stop.send(()).unwrap();
        finished
            .recv_timeout(Duration::from_secs(5))
            .expect("stop must wake the worker");
        worker.join().unwrap();
    }

    #[test]
    fn a_timeout_still_polls_and_a_closed_stop_channel_never_polls() {
        use std::sync::mpsc::channel;

        let (stop, stopped) = channel();
        let mut polls = 0;
        poll_until_stopped(stopped, Duration::ZERO, || {
            polls += 1;
            if polls == 2 {
                stop.send(()).unwrap();
            }
        });
        assert_eq!(polls, 2);

        let (stop, stopped) = channel();
        drop(stop);
        poll_until_stopped(stopped, Duration::ZERO, || panic!("the tray owner is gone"));
    }

    #[test]
    fn watcher_appearing_after_start_is_registered_and_retried_until_success() {
        let mut state = WatcherRegistration::default();
        let mut attempts = Vec::new();
        // No watcher at startup or after it disappears.
        state.observe(None, |_| panic!("no watcher to register with"));
        state.observe(Some(":1.10".into()), |owner| {
            attempts.push(owner.to_owned());
            false
        });
        // A failed first attempt with the same owner does not count as registration.
        state.observe(Some(":1.10".into()), |owner| {
            attempts.push(owner.to_owned());
            true
        });
        state.observe(Some(":1.10".into()), |_| panic!("already registered"));
        // A replacement is registered even though the old watcher accepted the item.
        state.observe(Some(":1.11".into()), |owner| {
            attempts.push(owner.to_owned());
            true
        });
        state.observe(Some(":1.11".into()), |_| panic!("already registered"));
        state.observe(None, |_| panic!("no watcher to register with"));
        // An observed disappearance clears old success even if that process reacquires its name.
        state.observe(Some(":1.11".into()), |owner| {
            attempts.push(owner.to_owned());
            true
        });
        assert_eq!(attempts, [":1.10", ":1.10", ":1.11", ":1.11"]);
    }

    #[test]
    fn a_replacement_that_rejects_registration_remains_pending() {
        let mut state = WatcherRegistration::default();
        state.observe(Some(":1.10".into()), |_| true);
        state.observe(Some(":1.11".into()), |_| false);
        state.observe(Some(":1.11".into()), |owner| {
            assert_eq!(owner, ":1.11");
            true
        });
        state.observe(Some(":1.11".into()), |_| panic!("already registered"));
    }
}
