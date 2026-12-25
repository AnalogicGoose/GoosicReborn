//! Presentation-only identity fence for asynchronous artwork. A failed picture is
//! terminal for that attempt, not for the whole session. No clock- or frame-driven retry.

#[derive(Clone, PartialEq, Eq)]
pub struct Scope {
    profile: Option<String>,
    blocked: bool,
}

impl Scope {
    pub fn new(profile: Option<&str>, blocked: bool) -> Self {
        Self {
            profile: profile.map(str::to_owned),
            blocked,
        }
    }

    pub fn allowed(&self) -> bool {
        !self.blocked
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    Track(u64),
    Page(String),
}

#[derive(Default)]
pub struct Attempt {
    context: Option<(Scope, Request)>,
    failed: bool,
    serial: u64,
}

impl Attempt {
    /// True means the old visual source must be dropped. A new account or blocked
    /// session always clears it; a new deliberate request retries an explicit failure
    /// without needlessly reloading a successful unchanged cover.
    pub fn context(&mut self, scope: Scope, request: Request) -> bool {
        let reset = self.context.as_ref().is_none_or(|(old, _)| old != &scope);
        let retry = self.failed
            && self
                .context
                .as_ref()
                .is_some_and(|(_, old)| old != &request);
        self.context = Some((scope, request));
        if reset || retry {
            self.source_changed();
        }
        reset || retry
    }

    pub fn source_changed(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.failed = false;
    }

    pub fn fail(&mut self) {
        self.failed = true;
    }
    pub fn failed(&self) -> bool {
        self.failed
    }
    pub fn serial(&self) -> u64 {
        self.serial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_terminal_until_a_deliberate_new_request_or_source() {
        let mut attempt = Attempt::default();
        let guest = Scope::new(None, false);
        assert!(attempt.context(guest.clone(), Request::Track(1)));
        let first = attempt.serial();
        attempt.fail();
        for _ in 0..100 {
            assert!(!attempt.context(guest.clone(), Request::Track(1)));
            assert!(attempt.failed() && attempt.serial() == first);
        }
        assert!(attempt.context(guest.clone(), Request::Track(2)));
        assert!(!attempt.failed() && attempt.serial() != first);
        let second = attempt.serial();
        assert!(!attempt.context(guest.clone(), Request::Track(3)));
        assert_eq!(attempt.serial(), second); // same successful art stays held
        attempt.fail();
        attempt.source_changed(); // different URL, even with the same request
        assert!(!attempt.failed() && attempt.serial() != second);
    }

    #[test]
    fn account_boundary_retires_even_the_same_url_and_request() {
        let mut attempt = Attempt::default();
        let a = Scope::new(Some("synthetic-a"), false);
        let switching = Scope::new(Some("synthetic-a"), true);
        let b = Scope::new(Some("synthetic-b"), false);
        assert!(a.allowed() && !switching.allowed());
        assert!(attempt.context(a, Request::Page("example".into())));
        let first = attempt.serial();
        assert!(attempt.context(switching.clone(), Request::Page("example".into())));
        assert_ne!(attempt.serial(), first);
        assert!(!attempt.context(switching, Request::Page("example".into())));
        assert!(attempt.context(b, Request::Page("example".into())));
    }
}
