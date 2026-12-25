//! When the hidden pages are told that nobody sees them.
//!
//! WebView2 leaves it to the app to say so. The window around a page is never shown, but until
//! `ICoreWebView2Controller` hears that the page is hidden too it counts as seen, and may go on
//! drawing its video and animations for nobody. WKWebView and WebKitGTK look at the window
//! themselves, so there is nothing to tell them.
use std::time::{Duration, Instant};

use goosic_shell_support::bridge::BridgeEvent;

/// A page that has said nothing for this long is seen again. While a song sounds it reports twice
/// a second, on the media clock. Chromium slows the timers of a page that is hidden and silent,
/// in the end to one a minute, and a page that only waits must not look like one that died.
const UNHEARD: Duration = Duration::from_secs(5);

/// Whether the player's page counts as seen. Each answer is what to tell the engine, and only
/// when that changes.
pub struct Drawing {
    /// The engine has to be told.
    told: bool,
    /// When the page last reported, for as long as it is hidden.
    hidden: Option<Instant>,
}

impl Drawing {
    /// A new page is seen: Chromium can hold back the media of one that never was.
    pub fn new(told: bool) -> Self {
        Self { told, hidden: None }
    }

    /// The page is hidden only while the song itself is heard, and seen in every other case: an
    /// advertisement plays as it always has, and Chromium stops a hidden video without sound.
    /// `may_hide` is false while something is left to look for in the page, some of which it draws
    /// late and none of it unseen, and once the listener has asked for silence.
    pub fn report(&mut self, event: &BridgeEvent, may_hide: bool, now: Instant) -> Option<bool> {
        let song = event.state == "playing"
            && !event.is_advertisement
            && event.current_time > 0.
            && !event.muted
            && event.volume > 0.;
        if !song {
            return self.show();
        }
        let hidden = self.hidden.is_some();
        // A seek or a slow stretch hides nothing, and is no reason to show the page either.
        let waiting = event.buffering.unwrap_or(false);
        if !self.told || !hidden && (waiting || !may_hide) {
            return None;
        }
        self.hidden = Some(now);
        (!hidden).then_some(false)
    }

    /// Nobody knows what the page is doing, or it is about to be silent.
    pub fn show(&mut self) -> Option<bool> {
        self.hidden.take().map(|_| true)
    }

    /// When a page that says nothing more is seen again.
    pub fn wake(&self) -> Option<Instant> {
        self.hidden.map(|heard| heard + UNHEARD)
    }

    pub fn tick(&mut self, now: Instant) -> Option<bool> {
        self.wake().filter(|wake| now >= *wake)?;
        self.show()
    }
}

/// Passes an answer on to the engine.
pub fn tell(view: &wry::WebView, seen: Option<bool>) {
    if let Some(seen) = seen {
        // Fails only once the engine is gone, and then there is nothing left to draw.
        let _ = view.set_visible(seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> BridgeEvent {
        serde_json::from_value(serde_json::json!({
            "version": 2, "token": "private", "generation": 1, "videoId": "abcdefghijk",
            "sequence": 1, "state": "playing", "currentTime": 12.5, "duration": 200,
            "isAdvertisement": false, "volume": 0.5, "muted": false, "buffering": false
        }))
        .unwrap()
    }

    fn hidden(now: Instant) -> Drawing {
        let mut drawing = Drawing::new(true);
        assert_eq!(drawing.report(&song(), true, now), Some(false));
        drawing
    }

    /// Everything that is not the song being heard.
    fn others() -> Vec<BridgeEvent> {
        let changes: [fn(&mut BridgeEvent); 6] = [
            |event| event.is_advertisement = true,
            |event| event.state = "paused".into(),
            |event| event.state = "ended".into(),
            |event| event.current_time = 0.,
            |event| event.volume = 0.,
            |event| event.muted = true,
        ];
        let changed = |change: fn(&mut BridgeEvent)| {
            let mut event = song();
            change(&mut event);
            event
        };
        changes.into_iter().map(changed).collect()
    }

    #[test]
    fn only_the_song_being_heard_hides_the_page() {
        let now = Instant::now();
        for event in others() {
            let mut drawing = Drawing::new(true);
            assert_eq!(drawing.report(&event, true, now), None, "{event:?}");
            assert_eq!(drawing.wake(), None, "{event:?}");
        }
        hidden(now);
    }

    #[test]
    fn anything_else_shows_it_at_once_and_the_song_hides_it_again() {
        let now = Instant::now();
        for event in others() {
            let mut drawing = hidden(now);
            assert_eq!(drawing.report(&event, true, now), Some(true), "{event:?}");
            assert_eq!(drawing.report(&event, true, now), None, "{event:?}");
            assert_eq!(drawing.report(&song(), true, now), Some(false), "{event:?}");
        }
    }

    #[test]
    fn an_advertisement_is_seen_for_as_long_as_it_lasts() {
        let mut now = Instant::now();
        let mut drawing = hidden(now);
        let mut advertisement = song();
        advertisement.is_advertisement = true;
        assert_eq!(drawing.report(&advertisement, true, now), Some(true));
        for buffering in [true, false].repeat(60) {
            now += Duration::from_millis(500);
            advertisement.buffering = Some(buffering);
            assert_eq!(drawing.report(&advertisement, true, now), None);
            assert_eq!(drawing.tick(now), None);
        }
    }

    #[test]
    fn the_engine_is_told_once_and_not_for_every_report() {
        let mut now = Instant::now();
        let mut drawing = hidden(now);
        for buffering in [false, true].repeat(60) {
            now += Duration::from_millis(500);
            let mut event = song();
            event.buffering = Some(buffering);
            assert_eq!(drawing.tick(now), None);
            assert_eq!(drawing.report(&event, true, now), None);
        }
    }

    #[test]
    fn a_page_that_still_waits_or_is_not_set_up_stays_seen() {
        let now = Instant::now();
        let mut drawing = Drawing::new(true);
        let mut waiting = song();
        waiting.buffering = Some(true);
        assert_eq!(drawing.report(&waiting, true, now), None);
        assert_eq!(drawing.report(&song(), false, now), None);
        assert_eq!(drawing.report(&song(), true, now), Some(false));
    }

    #[test]
    fn a_page_that_says_nothing_is_seen_again_until_the_song_is_heard() {
        let now = Instant::now();
        let mut drawing = hidden(now);
        assert_eq!(drawing.wake(), Some(now + UNHEARD));
        assert_eq!(drawing.tick(now + UNHEARD / 2), None);
        assert_eq!(drawing.tick(now + UNHEARD), Some(true));
        assert_eq!(drawing.wake(), None, "it is asked for once");
        let later = now + UNHEARD * 2;
        assert_eq!(drawing.report(&song(), true, later), Some(false));
    }

    #[test]
    fn an_engine_that_sees_for_itself_is_told_nothing() {
        let now = Instant::now();
        let mut drawing = Drawing::new(false);
        assert_eq!(drawing.report(&song(), true, now), None);
        assert_eq!(drawing.show(), None);
        assert_eq!(drawing.wake(), None);
    }
}
