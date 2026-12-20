//! A quiet desktop notification naming the song that just started, as the Windows app sends.
//!
//! It is off unless the listener turns it on, and it is sent only while Goosic's window is not
//! the one in front: someone looking at the player already knows. Each notification replaces the
//! last rather than stacking, through one fixed id. It goes through `GNotification`, which reaches
//! the desktop's notification server directly or through the portal inside the Flatpak. Clicking
//! it activates Goosic, which brings the window back.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use gtk::gio;
use gtk::prelude::*;

/// The id each notification replaces.
const NOTIFICATION_ID: &str = "now-playing";

pub struct NowPlayingNotifier {
    enabled: Cell<bool>,
    /// The song last announced, so a pause, a seek or a redraw never announces it again.
    last: RefCell<Option<String>>,
}

impl NowPlayingNotifier {
    pub fn start() -> Self {
        Self {
            enabled: Cell::new(read_enabled_preference()),
            last: RefCell::default(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.get()
    }

    pub fn set_enabled(&self, app: Option<&gtk::Application>, enabled: bool) {
        if self.enabled.replace(enabled) == enabled {
            return;
        }
        write_enabled_preference(enabled);
        if !enabled {
            if let Some(app) = app {
                app.withdraw_notification(NOTIFICATION_ID);
            }
        }
    }

    /// Announces `video_id` once, when it is confirmed playing and the window is not in front.
    /// A song that starts while the window is in front is remembered, so it is not announced
    /// later when the listener switches away.
    pub fn song_started(
        &self,
        app: Option<&gtk::Application>,
        window_in_front: bool,
        video_id: &str,
        title: &str,
        byline: &str,
    ) {
        if !should_announce(
            self.enabled.get(),
            window_in_front,
            self.last.borrow().as_deref(),
            video_id,
        ) {
            if self.last.borrow().as_deref() != Some(video_id) {
                self.last.replace(Some(video_id.to_owned()));
            }
            return;
        }
        self.last.replace(Some(video_id.to_owned()));
        let Some(app) = app else {
            return;
        };
        let notification = gio::Notification::new(title);
        if !byline.is_empty() {
            notification.set_body(Some(byline));
        }
        notification.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
        notification.set_category(Some("x-gnome.music"));
        app.send_notification(Some(NOTIFICATION_ID), &notification);
    }
}

/// Whether a song confirmed playing should be announced now.
fn should_announce(
    enabled: bool,
    window_in_front: bool,
    last: Option<&str>,
    video_id: &str,
) -> bool {
    enabled && !window_in_front && last != Some(video_id)
}

fn preference_path() -> PathBuf {
    gtk::glib::user_config_dir()
        .join("goosic")
        .join("now_playing_notifications")
}

fn read_enabled_preference() -> bool {
    std::fs::read_to_string(preference_path())
        .map(|text| text.trim() == "1")
        .unwrap_or(false)
}

fn write_enabled_preference(enabled: bool) {
    let path = preference_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, if enabled { "1\n" } else { "0\n" });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_announced_once_and_only_from_the_background() {
        assert!(should_announce(true, false, None, "a"));
        assert!(!should_announce(false, false, None, "a"), "off by default");
        assert!(
            !should_announce(true, true, None, "a"),
            "the window is in front"
        );
        assert!(
            !should_announce(true, false, Some("a"), "a"),
            "already announced"
        );
        assert!(should_announce(true, false, Some("a"), "b"));
    }
}
