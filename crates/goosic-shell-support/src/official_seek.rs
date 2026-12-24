//! Per-document seek state. Only validated observer samples update the seekable range.
use crate::{bridge, playback};
use goosic_protocol::Owner;

#[derive(Default)]
pub struct OfficialSeek {
    content_duration: Option<f64>,
    resume: Option<f64>,
}

impl OfficialSeek {
    pub fn new(start_position: f64) -> Self {
        Self {
            resume: (start_position.is_finite() && start_position > 0.).then_some(start_position),
            ..Self::default()
        }
    }

    /// The start position still to be taken up, for a load that replaces this one.
    pub fn pending(&self) -> f64 {
        self.resume.unwrap_or(0.)
    }

    /// Defer a start position through pre-roll, metadata loading, and buffering.
    /// Only the observer reports where a request actually landed.
    pub fn observe(&mut self, event: &bridge::BridgeEvent) -> Option<String> {
        self.content_duration = playback::is_seekable(
            event.duration,
            Owner::OfficialWebView,
            event.is_advertisement,
        )
        .then_some(event.duration);
        if event.state != "playing" || event.buffering.unwrap_or(false) {
            return None;
        }
        if self.resume? >= self.content_duration? {
            self.resume = None;
            return None;
        }
        self.request(&event.video_id, self.resume?)
    }

    /// A successful listener request supersedes a pending resume.
    pub fn request(&mut self, video_id: &str, position: f64) -> Option<String> {
        if !bridge::is_valid_video_id(video_id) || position < 0. {
            return None;
        }
        let target = playback::clamp_seek(position, self.content_duration?)?;
        self.resume = None;
        let seek = include_str!("official_seek.js");
        Some(format!("({seek})(\"{video_id}\", {target})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> bridge::BridgeEvent {
        bridge::BridgeEvent {
            version: bridge::EVENT_VERSION,
            token: String::new(),
            generation: 1,
            video_id: "abcdefghijk".into(),
            sequence: 1,
            state: "playing".into(),
            current_time: 0.,
            duration: 120.,
            is_advertisement: false,
            volume: 0.5,
            muted: false,
            buffering: None,
            sampled_at: None,
        }
    }

    #[test]
    fn resume_waits_for_content_and_runs_once() {
        let mut seek = OfficialSeek::new(32.);
        let mut event = sample();
        assert!(seek.request(&event.video_id, 1.).is_none());
        event.is_advertisement = true;
        assert!(seek.observe(&event).is_none());
        assert!(seek.request(&event.video_id, 1.).is_none());
        assert_eq!(seek.pending(), 32.);
        event.is_advertisement = false;
        event.buffering = Some(true);
        assert!(seek.observe(&event).is_none());
        event.buffering = Some(false);
        assert!(seek.observe(&event).unwrap().ends_with(", 32)"));
        assert_eq!(seek.pending(), 0.);
        assert!(seek.observe(&event).is_none());
        event.is_advertisement = true;
        assert!(seek.observe(&event).is_none());
        assert!(seek.request(&event.video_id, 55.).is_none());
    }

    /// The page can put another version of the song in its place, and a seek to the end of a shorter
    /// one would end it at once.
    #[test]
    fn a_resume_past_the_end_starts_the_song_over() {
        let mut seek = OfficialSeek::new(130.);
        assert!(seek.observe(&sample()).is_none());
        assert_eq!(seek.pending(), 0.);
    }

    #[test]
    fn manual_seek_replaces_resume_and_requires_a_duration() {
        let mut seek = OfficialSeek::new(30.);
        let mut event = sample();
        event.duration = 0.;
        assert!(seek.observe(&event).is_none());
        event.duration = 70.;
        event.state = "paused".into();
        assert!(seek.observe(&event).is_none());
        assert!(seek
            .request(&event.video_id, 100.)
            .unwrap()
            .ends_with(", 70)"));
        event.state = "playing".into();
        assert!(seek.observe(&event).is_none());
    }
}
