//! Keep the registration tied to the watcher that actually accepted it. The watcher may appear
//! later than the tray item or restart while Goosic is in the background.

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
