//! One Goosic at a time on Windows and Linux; the Mac sees to it itself.
//!
//! Two copies would write the same queue and settings over each other. The one that is running
//! holds a lock the system lets go of however it ends, so a crash never keeps Goosic from opening.
//! Another copy leaves a request beside the lock; the first takes it, comes forward, and that is how
//! the other knows that it may leave.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, App};

const LOOK_EVERY: Duration = Duration::from_millis(700);
/// Longer than an update takes to hand over from the copy it replaces.
const WAIT: Duration = Duration::from_secs(5);

/// Held for as long as this copy runs.
pub struct Held {
    _lock: File,
    request: PathBuf,
}

impl Held {
    /// Whether another copy has asked since the last time. It borrows all of this on purpose: a task
    /// that read only the path would capture only the path, and let go of the lock.
    fn asked(&self) -> bool {
        std::fs::remove_file(&self.request).is_ok()
    }
}

/// `None` when another copy is running, and has been asked to come forward. A folder that cannot be
/// written holds nobody back: better two copies than none.
pub fn hold() -> Option<Option<Held>> {
    let Some(folder) = crate::paths::settings_folder() else {
        return Some(None);
    };
    if std::fs::create_dir_all(&folder).is_err() {
        return Some(None);
    }
    hold_in(&folder, WAIT)
}

fn hold_in(folder: &Path, wait: Duration) -> Option<Option<Held>> {
    let request = folder.join("gpui-show");
    let Ok(lock) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(folder.join("gpui.lock"))
    else {
        return Some(None);
    };
    let started = Instant::now();
    let mut asked = false;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                let _ = std::fs::remove_file(&request);
                return Some(Some(Held {
                    _lock: lock,
                    request,
                }));
            }
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(error)) => {
                log::warn!("cannot tell whether Goosic is already open: {error}");
                return Some(None);
            }
        }
        if !asked {
            asked = std::fs::write(&request, []).is_ok();
        } else if !request.exists() {
            return None;
        }
        // One that is closing for an update takes no requests, and its lock is free in a moment.
        if started.elapsed() > wait {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Brings `window` forward whenever another copy asks.
pub fn answer(held: Held, window: AnyWindowHandle, cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(LOOK_EVERY).await;
        if !held.asked() {
            continue;
        }
        let shown = window.update(cx, |_, window, cx| {
            window.activate_window();
            cx.activate(true);
        });
        if shown.is_err() {
            return;
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("goosic-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_second_copy_asks_the_first_and_leaves() {
        let folder = folder("second");
        let first = hold_in(&folder, WAIT).unwrap().unwrap();
        let theirs = folder.clone();
        let second = std::thread::spawn(move || hold_in(&theirs, WAIT).is_none());
        while std::fs::remove_file(&first.request).is_err() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(second.join().unwrap());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    fn the_lock_is_held_while_requests_are_answered(cx: &mut gpui::TestAppContext) {
        let folder = folder("answering");
        let first = hold_in(&folder, WAIT).unwrap().unwrap();
        let request = first.request.clone();
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update(|cx| answer(first, window.into(), cx));
        for _ in 0..2 {
            std::fs::write(&request, []).unwrap();
            cx.executor().advance_clock(LOOK_EVERY * 2);
            cx.run_until_parked();
            assert!(!request.exists());
            assert!(hold_in(&folder, Duration::ZERO).is_none());
            let _ = std::fs::remove_file(&request);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_copy_that_closes_hands_over() {
        let folder = folder("handover");
        let first = hold_in(&folder, WAIT).unwrap().unwrap();
        let theirs = folder.clone();
        let second = std::thread::spawn(move || hold_in(&theirs, WAIT).flatten().is_some());
        while !first.request.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(first);
        assert!(second.join().unwrap());
        assert!(!folder.join("gpui-show").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
