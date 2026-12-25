//! A short entrance for the artwork of the selected stable release. The reader, its scroll
//! handles, accessible text and controls never participate in the animation.

mod timeline;

use std::time::Instant;

use goosic_gpui_kit::Theme;
use gpui::{App, Window};

use timeline::Timeline;

pub(super) use timeline::Reveal;

/// Call once per Changelog render, including for an experimental or empty selection (`None`).
/// One state and at most one next-frame request serve the entire visible presentation. No timer
/// or task survives the dialog; a delayed frame samples elapsed time rather than counting ticks.
pub(super) fn reveal(
    stable_version: Option<&str>,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Reveal {
    let enabled = accepts_motion(
        theme,
        cx.reduce_motion(),
        window.is_visible(),
        window.is_window_active(),
    );
    let timeline = window.use_keyed_state("changelog-art-reveal", cx, |_, _| Timeline::default());
    let (paint, needs_frame) = timeline.update(cx, |timeline, _| {
        timeline.sample(stable_version, enabled, Instant::now())
    });
    if needs_frame {
        window.request_animation_frame();
    }
    paint
}

fn accepts_motion(theme: &Theme, system_reduce_motion: bool, visible: bool, active: bool) -> bool {
    visible
        && active
        && !system_reduce_motion
        && !theme.reduce_motion
        && !theme.performance
        && !theme.reduce_transparency
        && !theme.increase_contrast
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_preference_or_window_restriction_disables_the_decorative_reveal() {
        let theme = Theme::new(true);
        assert!(accepts_motion(&theme, false, true, true));
        assert!(!accepts_motion(&theme, true, true, true));
        assert!(!accepts_motion(&theme, false, false, true));
        assert!(!accepts_motion(&theme, false, true, false));
        for restrict in [
            |t: &mut Theme| t.reduce_motion = true,
            |t: &mut Theme| t.performance = true,
            |t: &mut Theme| t.reduce_transparency = true,
            |t: &mut Theme| t.increase_contrast = true,
        ] {
            let mut restricted = theme.clone();
            restrict(&mut restricted);
            assert!(!accepts_motion(&restricted, false, true, true));
        }
    }
}
