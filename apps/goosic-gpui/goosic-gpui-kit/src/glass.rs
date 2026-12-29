//! Glass behind any element. Put `glass_surface(Glass::…, &theme)` first among an element's
//! children and make the element `relative`: the glass is painted before its content, so the
//! content sits on it.
//!
//! The glass is SparkGlass, drawn by the GPUI fork's glass pass (vendor/gpui_renderer_wgpu-0.3.0
//! /src/glass.rs) from SparkGlass's own presets, built at the display's scale the way the GTK
//! shell builds them. Under reduced transparency it is a solid surface instead, as UI_DESIGN.md
//! asks: the content stays readable and nothing shows through. In Performance mode it is a tint
//! that lets a little through, which costs no more than any other rectangle.

use std::collections::HashSet;

use gpui::{
    canvas, div, point, prelude::*, px, quad, AnyElement, App, BorderStyle, BoxShadow, Corners,
    GlassParams, Global, Pixels, Window, WindowId,
};
use spark_glass::{glam::vec2, interaction_energy};

use crate::tokens::{Glass, Theme};

/// How far the sidebar softens what lies beneath it, in points.
const SIDEBAR_BLUR: f32 = 14.5;

/// What a position of the Liquid Glass slider does to regular glass.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grade {
    /// How much of the sharp backdrop shows through the frost, against SparkGlass's own share.
    detail: f32,
    contrast: f32,
    brightness: f32,
}

/// Slider positions 0, 0.25, 0.5, 0.75 and 1, fitted on 2026-12-20 to macOS 27.3's own glass: a
/// 740 by 68 `.glassEffect(.regular)` in a focused window over black, white, grey, red and fine
/// stripes. SparkGlass's regular glass is Apple's middle position, so the slider is not its
/// `tint`, which leads to the different `.clear` glass. In dark the clear half only lets more
/// detail through and the tinted half darkens; in light the tone lifts all the way along.
type Stops = [(f32, f32, f32); 5];
const DARK_STOPS: Stops = [
    (2.35, 1., 0.),
    (1.6, 1., 0.),
    (0.93, 1., 0.),
    (0.45, 0.731, -0.115),
    (0., 0.485, -0.192),
];
const LIGHT_STOPS: Stops = [
    (2.35, 1.27, -0.127),
    (1.6, 1.144, -0.066),
    (0.93, 1., 0.),
    (0.45, 0.824, 0.094),
    (0., 0.631, 0.188),
];

fn grade(dark: bool, slider: f32) -> Grade {
    let stops = if dark { DARK_STOPS } else { LIGHT_STOPS };
    let at = slider.clamp(0., 1.) * (stops.len() - 1) as f32;
    let first = (at as usize).min(stops.len() - 2);
    let (from, to, part) = (stops[first], stops[first + 1], at - first as f32);
    let between = |from: f32, to: f32| from + (to - from) * part;
    Grade {
        detail: between(from.0, to.0),
        contrast: between(from.1, to.1),
        brightness: between(from.2, to.2),
    }
}

/// The sidebar's material (vendor/gpui_renderer_wgpu-0.3.0/src/sidebar.frag). It is not regular
/// glass: what lies beneath it becomes soft colour, and the covers beside it glow into its edge.
fn sidebar_surface(surface: Glass, theme: &Theme) -> AnyElement {
    let docked = matches!(surface, Glass::Sidebar | Glass::SidePanel);
    let radius = surface.solid_radius().unwrap_or(px(0.)).max(px(0.5));
    let page = gpui::Rgba::from(theme.colors.background);
    let dark = theme.dark;
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let params = GlassParams {
                        frost: SIDEBAR_BLUR * window.scale_factor(),
                        dark_tint: dark,
                        shadow: if docked { 0. } else { 1. },
                        tint: 1.,
                        sidebar_page: Some([page.r, page.g, page.b]),
                        opacity: 1.,
                        ..Default::default()
                    };
                    window.paint_glass(bounds, radius, params);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child({
            let edge = div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .border_color(theme.colors.glass_border);
            if surface == Glass::SidePanel {
                edge.border_l_1()
            } else if docked {
                edge.border_r_1()
            } else {
                edge.border_1().rounded(radius)
            }
        })
        .into_any_element()
}

/// The windows the desktop shows through.
#[derive(Default)]
struct SeeThrough(HashSet<WindowId>);

impl Global for SeeThrough {}

/// Says whether the desktop shows through `window`. The glass of a menu bends the page beneath it,
/// and where the page is half the desktop, which no window can read, it would come out dark with a
/// black rim. Such a window's menus and tooltips are a plain tint, as in Performance mode.
pub fn set_see_through(window: &Window, see_through: bool, cx: &mut App) {
    let windows = &mut cx.default_global::<SeeThrough>().0;
    let id = window.window_handle().window_id();
    if see_through {
        windows.insert(id);
    } else {
        windows.remove(&id);
    }
}

fn is_see_through(window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id();
    cx.try_global::<SeeThrough>()
        .is_some_and(|windows| windows.0.contains(&id))
}

pub fn glass_surface(surface: Glass, theme: &Theme) -> AnyElement {
    glass_with(surface, None, theme)
}

/// The same with a corner of its own, for a surface that fills a window the system rounds.
pub fn glass_surface_rounded(surface: Glass, corner: Pixels, theme: &Theme) -> AnyElement {
    glass_with(surface, Some(corner), theme)
}

fn glass_with(surface: Glass, corner: Option<Pixels>, theme: &Theme) -> AnyElement {
    if theme.reduce_transparency || theme.performance {
        let mut fill = theme.colors.glass_solid;
        if !theme.reduce_transparency {
            fill.a *= surface.plain_opacity();
        }
        // An absolute child with no offsets sits at its static position, inside the parent's
        // padding; pin it to the corner so the surface covers the whole element.
        let solid = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(fill)
            .border_1()
            .border_color(theme.colors.glass_border);
        return match corner.or(surface.solid_radius()) {
            Some(radius) => solid.rounded(radius),
            None => solid.rounded_full(),
        }
        .into_any_element();
    }
    if matches!(
        surface,
        Glass::Sidebar | Glass::SidebarOverlay | Glass::SidePanel
    ) {
        return sidebar_surface(surface, theme);
    }
    let preset = surface.preset();
    let design_radius = corner.or(surface.solid_radius());
    let dark = theme.dark;
    let slider = theme.glass_tint;
    let button = matches!(surface, Glass::Capsule | Glass::Control);
    let plain = theme.colors.glass_solid.opacity(surface.plain_opacity());
    let rim = theme.colors.glass_border;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            if !button && is_see_through(window, cx) {
                let round = design_radius.unwrap_or(bounds.size.height / 2.);
                let corners = Corners::all(round);
                let shadow = BoxShadow {
                    color: gpui::black().opacity(0.24),
                    offset: point(px(0.), px(4.)),
                    blur_radius: px(16.),
                    spread_radius: px(0.),
                    inset: false,
                };
                window.paint_drop_shadows(bounds, corners, &[shadow]);
                window.paint_quad(quad(
                    bounds,
                    corners,
                    plain,
                    px(1.),
                    rim,
                    BorderStyle::Solid,
                ));
                return;
            }
            let scale = window.scale_factor();
            let width = f32::from(bounds.size.width) * scale;
            let height = f32::from(bounds.size.height) * scale;
            let built =
                preset.build_surface(0, vec2(0., 0.), vec2(width, height), dark, 1.0, scale);
            // SparkGlass's square presets (the docked sidebar) have a radius of zero, which the
            // glass pass's shape does not survive: it frosts the whole margin around the surface.
            // The design's own radius is used when larger, and never less than half a point.
            let radius = corner
                .map_or(built.geometry.radius() / scale, |_| 0.)
                .max(design_radius.map(f32::from).unwrap_or(0.))
                .max(0.5);
            // Clear glass, such as a button over artwork, is another material the slider leaves alone.
            let regular = built.material.tint_opacity >= 1.;
            let grade = grade(dark, if regular { slider } else { 0.5 });
            let params = GlassParams {
                smoothing: built.geometry.smoothing(),
                refraction: built.optics.refraction_strength,
                depth: built.optics.depth,
                dispersion: built.optics.dispersion,
                frost: built.material.frost_radius,
                light_intensity: built.lighting.intensity,
                light_angle: built.lighting.angle_degrees,
                splay: built.lighting.splay,
                dark_tint: built.material.dark_tint,
                tint: built.material.tint_opacity,
                shadow: built.lighting.shadow_strength,
                saturation: built.material.saturation,
                brightness: built.material.brightness + grade.brightness,
                contrast: built.material.contrast * grade.contrast,
                clear_dimming: built.material.clear_dimming,
                adaptive_response: built.material.adaptive_response,
                ambient_reflection: built.material.ambient_reflection,
                interaction: interaction_energy(built.interaction),
                detail: if regular { grade.detail } else { 1. },
                button,
                sidebar_page: None,
                opacity: 1.,
            };
            // A development switch for measuring the shell without its glass pass.
            if std::env::var_os("GOOSIC_SPIKE_NO_GLASS").is_none() {
                window.paint_glass(bounds, px(radius), params);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SparkGlass's regular pill over a grey `l`: its shader's PILL_DARK_A and PILL_LIGHT_A.
    fn regular(dark: bool, l: f32) -> f32 {
        let (a, b, c) = if dark {
            (0.1229, 0.9813, -0.3908)
        } else {
            (0.5215, 0.5010, -0.0347)
        };
        a + b * l + c * l * l
    }

    #[test]
    fn the_slider_gives_the_tones_macos_draws() {
        // (dark, slider, what is behind, what macOS 27.3 shows), all out of 255.
        for (dark, slider, behind, shown) in [
            (true, 0., 0., 32.),
            (true, 0., 255., 181.),
            (true, 0.471, 128., 133.),
            (true, 0.75, 255., 138.),
            (true, 0.75, 128., 103.),
            (true, 1., 0., 32.),
            (true, 1., 255., 105.),
            (true, 1., 128., 82.),
            (false, 0., 0., 102.),
            (false, 0., 128., 181.),
            (false, 0.471, 0., 131.),
            (false, 0.471, 128., 195.),
            (false, 0.75, 0., 156.),
            (false, 1., 0., 179.),
            (false, 1., 128., 218.),
            (false, 1., 255., 254.),
        ] {
            let grade = grade(dark, slider);
            let tone =
                (regular(dark, behind / 255.) - 0.5) * grade.contrast + 0.5 + grade.brightness;
            assert!(
                (tone * 255. - shown).abs() < 4.,
                "dark {dark} slider {slider} over {behind}: {} not {shown}",
                tone * 255.
            );
        }
    }

    #[test]
    fn detail_fades_to_nothing_at_the_tinted_end() {
        let detail: Vec<f32> = (0..=10)
            .map(|i| grade(true, i as f32 / 10.).detail)
            .collect();
        assert!(detail.windows(2).all(|pair| pair[1] < pair[0]));
        assert_eq!(detail[10], 0.);
        assert!((grade(true, 0.471).detail - 1.).abs() < 0.02);
    }
}
