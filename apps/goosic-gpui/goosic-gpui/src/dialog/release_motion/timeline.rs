//! A single clock for the silhouette, light and first chapter. Switching versions replaces that
//! clock; ordinary scroll, playback notifications and redraws leave it alone. Only the selected
//! version is retained.

use std::time::Instant;

use goosic_gpui_kit::{motion::arrival_delay, Motion};

/// Apply only to the decoration *inside* its clipping frame, not to text or the scroll content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reveal {
    pub(crate) art_opacity: f32,
    pub(crate) art_rise_px: f32,
    pub(crate) art_scale: f32,
    pub(crate) light_position: f32,
    pub(crate) light_opacity: f32,
    pub(crate) chapter_opacity: f32,
    pub(crate) chapter_rise_px: f32,
    pub(crate) chapter_width: f32,
}

impl Reveal {
    const STILL: Self = Self {
        art_opacity: 1.,
        art_rise_px: 0.,
        art_scale: 1.,
        light_position: 1.16,
        light_opacity: 0.,
        chapter_opacity: 1.,
        chapter_rise_px: 0.,
        chapter_width: 1.,
    };

    /// Left and top in frame fractions; the lower resting bias uses only the spare inset.
    pub(super) fn plate_inset(&self) -> (f32, f32) {
        let spare = 1. - self.art_scale;
        (spare / 2., spare * (0.5 + self.art_rise_px / 32.))
    }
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
        has_art: bool,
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
        // Start with the expanding silhouette and a change of light. The image is already
        // legible. The rule follows, as if it were unfolding from the presentation above it.
        // Use the shared kit's curves, with no new spring or compositor dependency.
        let art = has_art
            .then(|| Motion::PageArrival.progress(elapsed))
            .flatten();
        let shape = has_art
            .then(|| Motion::PanelSwap.progress(elapsed))
            .flatten();
        let light = has_art
            .then(|| Motion::Backdrop.progress(elapsed))
            .flatten();
        let chapter = Motion::PageArrival.progress(elapsed.saturating_sub(arrival_delay(3)));
        if art.is_none() && shape.is_none() && light.is_none() && chapter.is_none() {
            self.started = None;
            return (Reveal::STILL, false);
        }
        let art = art.unwrap_or(1.);
        let shape = shape.unwrap_or(1.);
        let light = light.unwrap_or(1.);
        let chapter = chapter.unwrap_or(1.);
        (
            Reveal {
                art_opacity: 0.62 + 0.38 * art,
                art_rise_px: 8. * (1. - art),
                art_scale: 0.88 + 0.12 * shape,
                light_position: -0.16 + 1.32 * light,
                // The moving highlight fades in and disappears completely, rather than resetting
                // to its start. It is removed from the tree after this one bounded entrance.
                light_opacity: 0.18 * 4. * light * (1. - light),
                chapter_opacity: 0.35 + 0.65 * chapter,
                chapter_rise_px: 2. * (1. - chapter),
                chapter_width: 0.2 + 0.8 * chapter,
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
        let mut sample = |offset| clock.sample(Some("1.0.0"), true, true, start + offset);
        let (first, running) = sample(Duration::ZERO);
        assert!(running && first.art_opacity > 0. && first.chapter_opacity > 0.);
        let (early, running) = sample(arrival_delay(1));
        assert!(running && early.art_rise_px < first.art_rise_px);
        assert_eq!(early.chapter_rise_px, first.chapter_rise_px);
        let (late, running) = sample(Motion::PageArrival.settles());
        assert!(running && late.chapter_rise_px < early.chapter_rise_px);
        assert_eq!(late.art_rise_px, 0.);
        let end = Motion::Backdrop.settles();
        assert_eq!(sample(end), (Reveal::STILL, false));
        assert_eq!(sample(end + end), (Reveal::STILL, false));
    }

    #[test]
    fn redraw_does_not_restart_but_a_different_stable_release_does() {
        let mut clock = Timeline::default();
        let start = Instant::now();
        let initial = clock.sample(Some("1.0.0"), true, true, start);
        let later = start + arrival_delay(1);
        assert_ne!(clock.sample(Some("1.0.0"), true, true, later), initial);
        assert_eq!(clock.sample(Some("1.0.1"), true, true, later), initial);
    }

    #[test]
    fn the_plain_reader_never_schedules_or_keeps_a_previous_version_alive() {
        let mut clock = Timeline::default();
        let start = Instant::now();
        let initial = clock.sample(Some("1.0.0"), true, true, start);
        assert!(initial.1);
        assert_eq!(
            clock.sample(None, false, true, start),
            (Reveal::STILL, false)
        );
        assert_eq!(
            clock.sample(None, false, true, start),
            (Reveal::STILL, false)
        );
        assert_eq!(clock.sample(Some("1.0.0"), true, true, start), initial);
    }

    #[test]
    fn cancellation_is_final_for_the_selection_including_if_it_started_hidden() {
        let now = Instant::now();
        for initially_enabled in [true, false] {
            let mut clock = Timeline::default();
            assert_eq!(
                clock.sample(Some("1.0.0"), true, initially_enabled, now).1,
                initially_enabled
            );
            assert_eq!(
                clock.sample(Some("1.0.0"), true, false, now),
                (Reveal::STILL, false)
            );
            assert_eq!(
                clock.sample(Some("1.0.0"), true, true, now),
                (Reveal::STILL, false)
            );
            assert!(clock.sample(Some("1.0.1"), true, true, now).1);
        }
    }

    #[test]
    fn a_frame_delivered_after_sleep_does_not_restart_or_request_catchup() {
        let mut clock = Timeline::default();
        let now = Instant::now();
        assert!(clock.sample(Some("1.0.0"), true, true, now).1);
        let after_sleep = now + Duration::from_secs(86_400);
        assert_eq!(
            clock.sample(Some("1.0.0"), true, true, after_sleep),
            (Reveal::STILL, false)
        );
    }

    #[test]
    fn the_morph_and_highlight_follow_one_bounded_timeline_without_geometry_overshoot() {
        let mut clock = Timeline::default();
        let start = Instant::now();
        let mut previous = Reveal {
            art_scale: 0.,
            light_position: -1.,
            ..Reveal::STILL
        };
        let mut saw_light = false;
        let end = Motion::Backdrop.settles();
        for millis in 0..=end.as_millis() as u64 {
            let (paint, running) = clock.sample(
                Some("1.0.0"),
                true,
                true,
                start + Duration::from_millis(millis),
            );
            assert!((0.88..=1.).contains(&paint.art_scale));
            assert!(paint.art_scale >= previous.art_scale);
            let (left, top) = paint.plate_inset();
            assert!(left >= 0. && top >= 0.);
            assert!(left + paint.art_scale <= 1. && top + paint.art_scale <= 1.);
            assert!((0. ..=1.).contains(&paint.art_opacity));
            assert!((0. ..=0.18).contains(&paint.light_opacity));
            assert!(paint.light_position >= previous.light_position - 0.000_001);
            assert!((0.2..=1.).contains(&paint.chapter_width));
            if running && paint.light_opacity > 0. {
                saw_light = true;
            }
            previous = paint;
        }
        assert!(saw_light);
        assert_eq!(previous, Reveal::STILL);
        assert_eq!(
            clock.sample(Some("1.0.0"), true, true, start + end * 2),
            (Reveal::STILL, false)
        );
    }

    #[test]
    fn text_only_stable_release_settles_earlier_without_work_for_missing_art() {
        let now = Instant::now();
        let mut clock = Timeline::default();
        let (first, running) = clock.sample(Some("1.0.0"), false, true, now);
        assert!(running);
        assert_eq!(first.art_scale, 1.);
        assert_eq!(first.art_opacity, 1.);
        assert_eq!(first.light_opacity, 0.);
        let settle = arrival_delay(3) + Motion::PageArrival.settles();
        assert!(settle < Motion::Backdrop.settles());
        assert_eq!(
            clock.sample(Some("1.0.0"), false, true, now + settle),
            (Reveal::STILL, false)
        );
    }
}
