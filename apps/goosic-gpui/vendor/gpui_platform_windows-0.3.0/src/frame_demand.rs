//! GOOSIC-SPIKE: lets the vsync thread sleep while no window has anything to draw.
//!
//! GPUI asks for a frame through `schedule_frame` and `frame_waker` whenever a window needs one.
//! Upstream ignores both on Windows and invalidates every window at every vsync instead, so an
//! idle window woke two threads sixty to two hundred and forty times a second.

use std::{
    sync::{Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How long vsync goes on after a request. An animation asks again at each frame, and falling
/// asleep in between would only cost a wakeup more.
pub(crate) const LINGER: Duration = Duration::from_millis(100);

/// A finger that rests on a trackpad sends no message when it starts to move: Direct Manipulation
/// reports that only as it is polled, so a touch keeps vsync going for a while.
pub(crate) const TOUCH_LINGER: Duration = Duration::from_secs(5);

/// How often sleeping windows are looked at all the same. Cloaking and a lost device send no
/// message, and a request that went missing is served no later than this.
pub(crate) const IDLE_POLL: Duration = Duration::from_millis(250);

pub(crate) struct FrameDemand {
    until: Mutex<Option<Instant>>,
    asked: Condvar,
}

impl FrameDemand {
    pub(crate) fn new() -> Self {
        Self {
            until: Mutex::new(None),
            asked: Condvar::new(),
        }
    }

    pub(crate) fn ask(&self) {
        self.ask_for(LINGER);
    }

    pub(crate) fn ask_for(&self, linger: Duration) {
        let now = Instant::now();
        let mut until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
        let asleep = until.is_none_or(|until| until <= now);
        *until = (*until).max(Some(now + linger));
        drop(until);
        if asleep {
            self.asked.notify_all();
        }
    }

    /// Waits until a window wants a frame, or for one [`IDLE_POLL`]. Returns whether one does.
    pub(crate) fn wait(&self) -> bool {
        let wanted = |until: &Option<Instant>| until.is_some_and(|until| until > Instant::now());
        let until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
        let (until, _) = self
            .asked
            .wait_timeout_while(until, IDLE_POLL, |until| !wanted(until))
            .unwrap_or_else(PoisonError::into_inner);
        wanted(&until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn sleeps_until_asked_and_then_again() {
        let demand = Arc::new(FrameDemand::new());
        let start = Instant::now();
        assert!(!demand.wait());
        assert!(start.elapsed() >= IDLE_POLL);

        demand.ask();
        let start = Instant::now();
        assert!(demand.wait());
        assert!(start.elapsed() < IDLE_POLL / 2);
        std::thread::sleep(LINGER);
        assert!(!demand.wait());
    }

    #[test]
    fn a_request_wakes_a_sleeping_thread_at_once() {
        let demand = Arc::new(FrameDemand::new());
        let asks = demand.clone();
        let start = Instant::now();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(IDLE_POLL / 5);
            asks.ask();
        });
        assert!(demand.wait());
        assert!(start.elapsed() < IDLE_POLL);
        thread.join().unwrap();
    }

    #[test]
    fn a_short_request_does_not_cut_a_long_one_short() {
        let demand = FrameDemand::new();
        demand.ask_for(LINGER * 4);
        demand.ask();
        std::thread::sleep(LINGER * 2);
        assert!(demand.wait());
    }
}
