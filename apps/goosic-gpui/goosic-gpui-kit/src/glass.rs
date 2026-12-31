//! Glass behind any element. Put `glass_surface(Glass::…, &theme)` first among an element's
//! children and make the element `relative`: the glass is painted before its content, so the
//! content sits on it.
//!
//! The glass is SparkGlass, drawn by the GPUI fork's glass pass (vendor/gpui_renderer_wgpu-0.3.0
//! /src/glass.rs) from SparkGlass's own material for the surface's size, the display's scale and the
//! system's settings. Under reduced transparency it is a solid surface instead, as UI_DESIGN.md
//! asks: the content stays readable and nothing shows through. In Performance mode it is a tint
//! that lets a little through, which costs no more than any other rectangle.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::*, px, quad, AnyElement, App, BorderStyle, Bounds, BoxShadow,
    Corners, Div, GlassDrop, GlassParams, Global, Hsla, Pixels, Size, Window, WindowId,
};
#[cfg(test)]
use spark_glass::Generation;
use spark_glass::Look;

use crate::tokens::{Glass, Theme};

/// The hairline round a surface. Docked, a column has one only where it meets the page.
fn column_edge(surface: Glass, theme: &Theme) -> Option<Div> {
    // One that floats has the edge of its own glass.
    if theme.columns_float() {
        return None;
    }
    let edge = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .border_color(theme.colors.glass_border);
    match surface {
        Glass::Sidebar => Some(edge.border_r_1()),
        Glass::SidePanel => Some(edge.border_l_1()),
        _ => None,
    }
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
        classic: built.classic,
        softness: built.softness,
        tone: built.tone.uniforms(),
        button: matches!(surface, Glass::Capsule | Glass::Control),
        sidebar_page: None,
        joins: false,
        opacity: built.opacity,
    };
    (
        params,
        surface.solid_radius().unwrap_or_default().max(px(radius)),
    )
}

/// How far inside its column a docked sidebar or side panel is drawn, and so must be what it holds.
pub fn column_inset(theme: &Theme) -> Pixels {
    if !theme.columns_float() {
        return px(0.);
    }
    let look = Look {
        generation: theme.glass_generation,
        ..Default::default()
    };
    let column = Bounds::new(Default::default(), gpui::size(px(200.), px(800.)));
    placed(Glass::Sidebar, &look, column).origin.x
}

/// Where the glass of a `surface` that fills these bounds is.
fn placed(surface: Glass, look: &Look, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let (at, size) = (bounds.origin, bounds.size);
    let bounds = [at.x, at.y, size.width, size.height].map(f32::from);
    let [x, y, width, height] = surface.material().placed(bounds, look).map(px);
    Bounds::new(point(x, y), gpui::size(width, height))
}

pub fn glass_surface(surface: Glass, theme: &Theme) -> AnyElement {
    glass_with(surface, None, None, theme)
}

/// The same with a corner of its own, for a surface that fills a window the system rounds.
pub fn glass_surface_rounded(surface: Glass, corner: Pixels, theme: &Theme) -> AnyElement {
    glass_with(surface, Some(corner), None, theme)
}

/// A drop of glass that comes out of a surface: where it is, how round, and how far the two reach
/// for each other. The surface and its drop each hold it. What paints is the surface, both at once
/// while they touch, because two glasses cannot run into each other.
///
/// Apart they are two glasses. A glass softens what lies beneath it more the larger it is, and one
/// made of both would soften the player whenever its menu was open.
/// macOS makes that change in one step, so a drop has to let go while it is small: see
/// `return_menu.rs`.
#[derive(Clone, Default)]
pub struct GlassJoin(Rc<Cell<Option<(Bounds<Pixels>, Pixels, Pixels)>>>);

impl GlassJoin {
    /// The drop, filling the element this is put in. Like [`glass_surface`], it goes first.
    ///
    /// While the gap between the two is under half of `melt` a neck joins them.
    pub fn drop(&self, corner: Pixels, melt: Pixels, theme: &Theme) -> AnyElement {
        if theme.reduce_transparency || theme.performance {
            return glass_surface_rounded(Glass::PlayerPill, corner, theme);
        }
        let place = self.0.clone();
        let fill = theme.colors.glass_solid;
        let plain = fill.opacity(Glass::PlayerPill.plain_opacity());
        let rim = theme.colors.glass_border;
        canvas(
            // Every element is placed before any is painted, so the surface finds it.
            move |bounds, _, _| place.set(Some((bounds, corner, melt))),
            move |bounds, _, window, cx| {
                if is_see_through(window, cx) {
                    paint_plain(bounds, corner, plain, rim, window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }
}

/// [`glass_surface`] for a surface that a drop comes out of.
pub fn glass_surface_joined(surface: Glass, join: &GlassJoin, theme: &Theme) -> AnyElement {
    glass_with(surface, None, Some(join.clone()), theme)
}

/// A [`glass_surface`] on its way somewhere: `place` is given where it rests and how round it is
/// there, and says where it is now and how round. It is painted there without anything being laid
/// out again, and may reach past the element it is put in.
pub fn glass_surface_moving(
    surface: Glass,
    theme: &Theme,
    place: impl Fn(Bounds<Pixels>, Pixels, &Window) -> (Bounds<Pixels>, Pixels) + 'static,
) -> AnyElement {
    let theme = theme.clone();
    let look = Look {
        dark: theme.dark,
        slider: theme.glass_tint,
        contrast: theme.increase_contrast,
        inactive: false,
        generation: theme.glass_generation,
    };
    canvas(
        |_, _, _| {},
        move |rest, _, window, cx| {
            let look = Look {
                inactive: is_unlit(window, cx),
                ..look
            };
            let scale = window.scale_factor();
            let round = glass_params(surface, &look, rest.size, scale).1;
            let (bounds, radius) = place(rest, round, window);
            let rim = theme.colors.glass_border;
            let mut fill = theme.colors.glass_solid;
            if theme.reduce_transparency || theme.performance {
                if !theme.reduce_transparency {
                    fill.a *= surface.plain_opacity();
                }
                window.paint_quad(quad(bounds, radius, fill, px(1.), rim, BorderStyle::Solid));
            } else if is_see_through(window, cx) {
                paint_plain(
                    bounds,
                    radius,
                    fill.opacity(surface.plain_opacity()),
                    rim,
                    window,
                );
            } else {
                let mut params = glass_params(surface, &look, bounds.size, scale).0;
                // As with a drop, a round end is a plain arc.
                if surface == Glass::Card {
                    params.smoothing *= squareness(bounds.size, radius);
                }
                window.paint_glass(bounds, radius.max(px(0.5)), params);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// Whether a surface and a drop that reaches `melt` for it are one liquid: they overlap, or a neck
/// joins them. Each is given with how round it is, as round ends are further apart than their
/// bounds.
fn touch(surface: (Bounds<Pixels>, Pixels), drop: (Bounds<Pixels>, Pixels), melt: Pixels) -> bool {
    let round = |(bounds, radius): (Bounds<Pixels>, Pixels)| {
        radius
            .min(bounds.size.width / 2.)
            .min(bounds.size.height / 2.)
    };
    let radii = round(surface) + round(drop);
    let (surface, drop) = (surface.0.inset(round(surface)), drop.0.inset(round(drop)));
    let across = (drop.left() - surface.right()).max(surface.left() - drop.right());
    let down = (drop.top() - surface.bottom()).max(surface.top() - drop.bottom());
    let (across, down) = (f32::from(across).max(0.), f32::from(down).max(0.));
    let gap = across.hypot(down) - f32::from(radii);
    gap <= 0. || gap < f32::from(melt) / 2.
}

/// 0 where the ends are round, and 1 from corners half as large on.
fn squareness(size: Size<Pixels>, corner: Pixels) -> f32 {
    let round = f32::from(size.width.min(size.height)) / 2.;
    ((1. - f32::from(corner) / round.max(f32::EPSILON)) / 0.45).clamp(0., 1.)
}

/// The tint a surface is where the desktop shows through the window.
fn paint_plain(bounds: Bounds<Pixels>, round: Pixels, fill: Hsla, rim: Hsla, window: &mut Window) {
    let corners = Corners::all(round);
    let shadow = BoxShadow {
        color: gpui::black().opacity(0.24),
        offset: point(px(0.), px(4.)),
        blur_radius: px(16.),
        spread_radius: px(0.),
        inset: false,
    };
    window.paint_drop_shadows(bounds, corners, &[shadow]);
    window.paint_quad(quad(bounds, corners, fill, px(1.), rim, BorderStyle::Solid));
}

fn glass_with(
    surface: Glass,
    corner: Option<Pixels>,
    join: Option<GlassJoin>,
    theme: &Theme,
) -> AnyElement {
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
    let design_radius = corner.or(surface.solid_radius());
    let look = Look {
        dark: theme.dark,
        slider: theme.glass_tint,
        contrast: theme.increase_contrast,
        inactive: false,
        generation: theme.glass_generation,
    };
    let button = matches!(surface, Glass::Capsule | Glass::Control);
    let plain = theme.colors.glass_solid.opacity(surface.plain_opacity());
    let rim = theme.colors.glass_border;
    let glass = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            if !button && is_see_through(window, cx) {
                let round = design_radius.unwrap_or(bounds.size.height / 2.);
                paint_plain(bounds, round, plain, rim, window);
                return;
            }
            let look = Look {
                inactive: is_unlit(window, cx),
                ..look
            };
            let bounds = placed(surface, &look, bounds);
            let scale = window.scale_factor();
            let (mut params, radius) = glass_params(surface, &look, bounds.size, scale);
            params.joins = join.is_some();
            let drop = join.as_ref().and_then(|join| join.0.get());
            let drop = drop.map(|(shape, corner_radius, melt)| {
                let mut own = glass_params(surface, &look, shape.size, scale).0;
                // A round end is a plain arc, and a card's corners are not: they would square it off.
                own.smoothing *= squareness(shape.size, corner_radius);
                let drop = GlassDrop {
                    shape,
                    corner_radius,
                    smoothing: own.smoothing,
                    melt,
                };
                (drop, own)
            });
            let radius = corner.unwrap_or(radius).max(px(0.5));
            // A development switch for measuring the shell without its glass pass.
            if std::env::var_os("GOOSIC_SPIKE_NO_GLASS").is_some() {
                return;
            }
            let (joined, apart) = match drop {
                Some((drop, own)) => {
                    let end = (drop.shape, drop.corner_radius);
                    match touch((bounds, radius), end, drop.melt) {
                        true => (Some(drop), None),
                        false => (None, Some((end, own))),
                    }
                }
                None => (None, None),
            };
            window.paint_joined_glass(bounds, radius, params, joined);
            if let Some(((shape, round), own)) = apart {
                window.paint_glass(shape, round.max(px(0.5)), own);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    match column_edge(surface, theme) {
        Some(edge) => div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(glass)
            .child(edge)
            .into_any_element(),
        None => glass.into_any_element(),
    }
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
            ..Default::default()
        };
        glass_params(surface, &look, size(px(200.), px(44.)), 2.).0
    }

    #[test]
    fn two_glasses_are_one_only_while_they_touch() {
        let at = |x: f32, y: f32, width: f32, height: f32| {
            Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
        };
        let player = (at(100., 700., 600., 56.), px(28.));
        let menu = |bottom: f32| (at(40., bottom - 300., 240., 300.), px(24.));
        // Open above the player it is a glass of its own, and in the way of it they are one.
        assert!(!touch(player, menu(692.), px(0.)));
        assert!(touch(player, menu(710.), px(0.)));
        // A neck reaches for half of the distance.
        assert!(touch(player, menu(692.), px(18.)));
        assert!(!touch(player, menu(692.), px(14.)));
        // Round ends whose bounds are 4 apart both ways are further from each other than that.
        let circle = (at(40., 640., 56., 56.), px(28.));
        assert!(!touch(player, circle, px(40.)));
        assert!(touch(player, circle, px(60.)));
    }

    #[test]
    fn glass_follows_the_slider_and_the_contrast() {
        for surface in [
            Glass::Card,
            Glass::PlayerPill,
            Glass::ClearCapsule,
            Glass::Sidebar,
            Glass::SidebarOverlay,
            Glass::SidePanel,
        ] {
            let middle = params(surface, 0.5, false);
            for (slider, contrast) in [(0., false), (1., false), (0.5, true)] {
                assert_ne!(params(surface, slider, contrast), middle, "{surface:?}");
            }
        }
    }

    #[test]
    fn the_glass_of_ios_26_is_lit_from_a_corner_and_its_columns_float() {
        let mut theme = Theme::new(false);
        let column = Bounds::new(point(px(0.), px(0.)), size(px(212.), px(800.)));
        for generation in Generation::ALL {
            theme.glass_generation = generation;
            let look = Look {
                generation,
                ..Default::default()
            };
            let old = generation != Generation::Os27;
            assert_eq!(theme.columns_float(), old);
            for surface in [Glass::Sidebar, Glass::SidePanel] {
                assert_eq!(column_edge(surface, &theme).is_none(), old);
                let (params, radius) = glass_params(surface, &look, column.size, 2.);
                assert_eq!(params.classic, old);
                assert_eq!(params.light_angle == 0., !old);
                assert_eq!(radius > px(1.), old, "{surface:?}");
                let inset = if old { px(8.) } else { px(0.) };
                assert_eq!(placed(surface, &look, column), column.inset(inset));
            }
            assert_eq!(placed(Glass::Card, &look, column), column);
        }
        // Drawn solid, it is a plain column again.
        theme.reduce_transparency = true;
        assert!(!theme.columns_float() && column_edge(Glass::Sidebar, &theme).is_some());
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
