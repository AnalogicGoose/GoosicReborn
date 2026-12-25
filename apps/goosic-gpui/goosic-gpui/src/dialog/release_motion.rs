//! A layered entrance for the artwork of the selected stable release. The reader, its scroll
//! handles, accessible text and controls never participate in the animation.

mod timeline;

use std::time::Instant;

use goosic_gpui_kit::Theme;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, relative, App, Div, IntoElement, Window,
};

use timeline::Timeline;

pub(super) use timeline::Reveal;

/// Call once per Changelog render, including for an experimental or empty selection (`None`).
/// One state and at most one next-frame request serve the entire visible presentation. No timer
/// or task survives the dialog; a delayed frame samples elapsed time rather than counting ticks.
pub(super) fn reveal(
    stable_version: Option<&str>,
    has_art: bool,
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
        timeline.sample(stable_version, has_art, enabled, Instant::now())
    });
    if needs_frame {
        window.request_animation_frame();
    }
    paint
}

/// The silhouette grows into its resting frame as the light follows it. The frame supplied by
/// the caller never moves or resizes, and the art keeps its aspect ratio. The initial vertical
/// bias is a fraction of the available inset, so even a small icon is never clipped by motion.
/// The light is an ordinary clipped GPUI gradient, not a blur pass or a repeating effect.
pub(super) fn hero(reveal: &Reveal, image: impl IntoElement, theme: &Theme) -> Div {
    let (left, top) = reveal.plate_inset();
    let plate = div()
        .absolute()
        .top(relative(top))
        .left(relative(left))
        .w(relative(reveal.art_scale))
        .h(relative(reveal.art_scale))
        .overflow_hidden()
        .opacity(reveal.art_opacity)
        .child(image)
        .when(reveal.light_opacity > 0., |plate| {
            let light =
                gpui::white().opacity(reveal.light_opacity * if theme.dark { 1. } else { 0.8 });
            let clear = light.opacity(0.);
            // Two halves of the same moving highlight, transparent on both outside edges.
            plate.child(
                div()
                    .absolute()
                    .top_0()
                    .left(relative(reveal.light_position - 0.16))
                    .h_full()
                    .w(relative(0.32))
                    .flex()
                    .child(div().h_full().w(relative(0.5)).bg(linear_gradient(
                        90.,
                        linear_color_stop(clear, 0.),
                        linear_color_stop(light, 1.),
                    )))
                    .child(div().h_full().w(relative(0.5)).bg(linear_gradient(
                        90.,
                        linear_color_stop(light, 0.),
                        linear_color_stop(clear, 1.),
                    ))),
            )
        });
    div().size_full().relative().child(plate)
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
