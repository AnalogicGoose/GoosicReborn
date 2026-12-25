//! A single clock for both pieces. Switching versions replaces the clock; ordinary scroll,
//! playback notifications and redraws leave it alone. Only the selected version is retained.

use std::time::Instant;

use goosic_gpui_kit::{motion::arrival_delay, Motion};

/// Apply only to the decoration *inside* its clipping frame, not to text or the scroll content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reveal {
    pub(crate) art_opacity: f32,
    pub(crate) art_rise_px: f32,
    pub(crate) chapter_opacity: f32,
    pub(crate) chapter_rise_px: f32,
}

impl Reveal {
    const STILL: Self = Self {
        art_opacity: 1.,
        art_rise_px: 0.,
        chapter_opacity: 1.,
        chapter_rise_px: 0.,
    };
}

#[derive(Default)]
pub(super) struct Timeline {
    version: Option<Box<str>>,
    started: Option<Instant>,
}

impl Timeline {
    pub(super) fn sample(
        &mut self,
        version: Option<&str>,
        enabled: bool,
        now: Instant,
    ) -> (Reveal, bool) {
        if version != self.version.as_deref() {
            self.version = version.map(Box::from);
            self.started = (enabled && version.is_some()).then_some(now);
        }
        // Remember the selection, but consume its entrance. Returning to the window or switching
        // a preference back must not suddenly move a picture the listener was already reading.
        if !enabled {
            self.started = None;
        }
        let Some(started) = self.started else {
            return (Reveal::STILL, false);
        };
        let elapsed = now.saturating_duration_since(started);
        let motion = Motion::PageArrival;
        let art = motion.progress(elapsed);
        let chapter = motion.progress(elapsed.saturating_sub(arrival_delay(2)));
        if art.is_none() && chapter.is_none() {
            self.started = None;
            return (Reveal::STILL, false);
        }
        let art = art.unwrap_or(1.);
        let chapter = chapter.unwrap_or(1.);
        // Both pieces already exist on the first frame. A small rise and a change of light,
        // rather than a blank slide or a growing layout box.
        (
            Reveal {
                art_opacity: 0.76 + 0.24 * art,
                art_rise_px: 8. * (1. - art),
                chapter_opacity: 0.68 + 0.32 * chapter,
                chapter_rise_px: 4. * (1. - chapter),
            },
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn hero_leads_the_chapter_then_the_whole_presentation_goes_idle() {
        let mut clock = Timeline::default();
        let start = Instant::now();
        let mut sample = |offset| clock.sample(Some("1.0.0"), true, start + offset);
        let (first, running) = sample(Duration::ZERO);
        assert!(running && first.art_opacity > 0. && first.chapter_opacity > 0.);
        let (early, running) = sample(arrival_delay(1));
        assert!(running && early.art_rise_px < first.art_rise_px);
        assert_eq!(early.chapter_rise_px, first.chapter_rise_px);
        let (late, running) = sample(Motion::PageArrival.settles());
        assert!(running && late.chapter_rise_px < early.chapter_rise_px);
        assert_eq!(late.art_rise_px, 0.);
        let end = Motion::PageArrival.settles() + arrival_delay(2);
        assert_eq!(sample(end), (Reveal::STILL, false));
        assert_eq!(sample(end + end), (Reveal::STILL, false));
    }

    #[test]
    fn redraw_does_not_restart_but_a_different_stable_release_does() {
        let mut clock = Timeline::default();
        let start = Instant::now();
        let initial = clock.sample(Some("1.0.0"), true, start);
        let later = start + arrival_delay(1);
        assert_ne!(clock.sample(Some("1.0.0"), true, later), initial);
        assert_eq!(clock.sample(Some("1.0.1"), true, later), initial);
    }

    #[test]
    fn the_plain_reader_never_schedules_or_keeps_a_previous_version_alive() {
        let mut clock = Timeline::default();
        let start = Instant::now();
        let initial = clock.sample(Some("1.0.0"), true, start);
        assert!(initial.1);
        assert_eq!(clock.sample(None, true, start), (Reveal::STILL, false));
        assert_eq!(clock.sample(None, true, start), (Reveal::STILL, false));
        assert_eq!(clock.sample(Some("1.0.0"), true, start), initial);
    }

    #[test]
    fn cancellation_is_final_for_the_selection_including_if_it_started_hidden() {
        let now = Instant::now();
        for initially_enabled in [true, false] {
            let mut clock = Timeline::default();
            assert_eq!(
                clock.sample(Some("1.0.0"), initially_enabled, now).1,
                initially_enabled
            );
            assert_eq!(
                clock.sample(Some("1.0.0"), false, now),
                (Reveal::STILL, false)
            );
            assert_eq!(
                clock.sample(Some("1.0.0"), true, now),
                (Reveal::STILL, false)
            );
            assert!(clock.sample(Some("1.0.1"), true, now).1);
        }
    }

    #[test]
    fn a_frame_delivered_after_sleep_does_not_restart_or_request_catchup() {
        let mut clock = Timeline::default();
        let now = Instant::now();
        assert!(clock.sample(Some("1.0.0"), true, now).1);
        let after_sleep = now + Duration::from_secs(86_400);
        assert_eq!(
            clock.sample(Some("1.0.0"), true, after_sleep),
            (Reveal::STILL, false)
        );
    }
}
