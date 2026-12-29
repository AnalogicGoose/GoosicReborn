//! Glass behind any element. Put `glass_surface(Glass::…, &theme)` first among an element's
//! children and make the element `relative`: the glass is painted before its content, so the
//! content sits on it.
//!
//! The glass is SparkGlass, drawn by the GPUI fork's glass pass (vendor/gpui_renderer_wgpu-0.3.0
//! /src/glass.rs) from SparkGlass's own material for the surface's size, the display's scale and the
//! system's settings. Under reduced transparency it is a solid surface instead, as UI_DESIGN.md
//! asks: the content stays readable and nothing shows through. In Performance mode it is a tint
//! that lets a little through, which costs no more than any other rectangle.

use std::collections::HashSet;

use gpui::{
    canvas, div, point, prelude::*, px, quad, AnyElement, App, BorderStyle, BoxShadow, Corners,
    GlassParams, Global, Pixels, Size, Window, WindowId,
};
use spark_glass::Look;

use crate::tokens::{Glass, Theme};

/// How far the sidebar softens what lies beneath it, in points.
const SIDEBAR_BLUR: f32 = 14.5;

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

/// The windows whose glass keeps its light while another window is the active one.
#[derive(Default)]
struct KeptLit(HashSet<WindowId>);

impl Global for KeptLit {}

/// Says whether the glass of `window` keeps its light while another window is the active one. A menu
/// with a window of its own and the window it belongs to are in use together, but only one of them
/// can be active, and on X11 and Wayland that is never the menu.
pub fn keep_glass_lit(window: &Window, lit: bool, cx: &mut App) {
    let windows = &mut cx.default_global::<KeptLit>().0;
    let id = window.window_handle().window_id();
    if lit {
        windows.insert(id);
    } else {
        windows.remove(&id);
    }
}

/// Whether the glass of `window` is that of a window nobody is using, as macOS draws it.
fn is_unlit(window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id();
    !window.is_window_active()
        && !cx
            .try_global::<KeptLit>()
            .is_some_and(|windows| windows.0.contains(&id))
}

/// SparkGlass's material for a `surface` of this size on a display of this `scale`, and its corner
/// radius.
fn glass_params(
    surface: Glass,
    look: &Look,
    size: Size<Pixels>,
    scale: f32,
) -> (GlassParams, Pixels) {
    let points = [size.width.into(), size.height.into()];
    let (built, radius) = surface.material().params(points, scale, look);
    let params = GlassParams {
        smoothing: built.smoothing,
        refraction: built.refraction,
        depth: built.depth,
        dispersion: built.dispersion,
        frost: built.frost,
        light_intensity: built.light_intensity,
        light_angle: built.light_angle,
        splay: built.splay,
        dark_tint: built.dark_tint,
        tint: built.tint,
        shadow: built.shadow,
        saturation: built.saturation,
        brightness: built.brightness,
        contrast: built.contrast,
        clear_dimming: built.clear_dimming,
        adaptive_response: built.adaptive_response,
        ambient_reflection: built.ambient_reflection,
        interaction: built.interaction,
        detail: built.detail,
        inactive: built.inactive,
        softness: built.softness,
        tone: built.tone.uniforms(),
        button: matches!(surface, Glass::Capsule | Glass::Control),
        sidebar_page: None,
        opacity: built.opacity,
    };
    (
        params,
        surface.solid_radius().unwrap_or_default().max(px(radius)),
    )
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
    let design_radius = corner.or(surface.solid_radius());
    let look = Look {
        dark: theme.dark,
        slider: theme.glass_tint,
        contrast: theme.increase_contrast,
        inactive: false,
    };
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
            let look = Look {
                inactive: is_unlit(window, cx),
                ..look
            };
            let (params, radius) = glass_params(surface, &look, bounds.size, window.scale_factor());
            let radius = corner.unwrap_or(radius).max(px(0.5));
            // A development switch for measuring the shell without its glass pass.
            if std::env::var_os("GOOSIC_SPIKE_NO_GLASS").is_none() {
                window.paint_glass(bounds, radius, params);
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
    use gpui::size;

    fn params(surface: Glass, slider: f32, contrast: bool) -> GlassParams {
        let look = Look {
            dark: true,
            slider,
            contrast,
            inactive: false,
        };
        glass_params(surface, &look, size(px(200.), px(44.)), 2.).0
    }

    #[test]
    fn glass_follows_the_slider_and_the_contrast() {
        for surface in [Glass::Card, Glass::PlayerPill, Glass::ClearCapsule] {
            let middle = params(surface, 0.5, false);
            for (slider, contrast) in [(0., false), (1., false), (0.5, true)] {
                assert_ne!(params(surface, slider, contrast), middle, "{surface:?}");
            }
        }
    }

    #[test]
    fn glass_loses_its_light_in_a_window_that_is_not_the_active_one() {
        for surface in [Glass::Card, Glass::PlayerPill, Glass::ClearCapsule] {
            let params = |inactive| {
                let look = Look {
                    dark: true,
                    slider: 0.5,
                    inactive,
                    ..Default::default()
                };
                glass_params(surface, &look, size(px(200.), px(44.)), 2.).0
            };
            let (active, inactive) = (params(false), params(true));
            assert!(!active.inactive && active.light_intensity > 0.);
            assert!(inactive.inactive && inactive.light_intensity == 0.);
            assert_ne!(active.tone, inactive.tone, "{surface:?}");
        }
    }

    #[gpui::test]
    fn a_menu_and_its_window_keep_their_light_together(cx: &mut gpui::TestAppContext) {
        let window = cx.add_empty_window();
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        assert!(!window.update(|window, cx| is_unlit(window, cx)));

        window.deactivate_window();
        assert!(window.update(|window, cx| is_unlit(window, cx)));

        window.update(|window, cx| keep_glass_lit(window, true, cx));
        assert!(!window.update(|window, cx| is_unlit(window, cx)));

        window.update(|window, cx| keep_glass_lit(window, false, cx));
        assert!(window.update(|window, cx| is_unlit(window, cx)));
    }

    #[test]
    fn every_surface_keeps_the_designs_radius() {
        let look = Look {
            dark: false,
            slider: 0.5,
            ..Default::default()
        };
        for surface in [
            Glass::PlayerPill,
            Glass::PlayerStacked,
            Glass::Search,
            Glass::Card,
        ] {
            let (_, radius) = glass_params(surface, &look, size(px(300.), px(20.)), 1.);
            assert!(
                radius >= surface.solid_radius().unwrap(),
                "{surface:?}: {radius:?}"
            );
        }
    }
}
