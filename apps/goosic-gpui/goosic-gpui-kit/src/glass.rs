//! Glass behind any element. Put `glass_surface(Glass::…, &theme)` first among an element's
//! children and make the element `relative`: the glass is painted before its content, so the
//! content sits on it.
//!
//! The glass is SparkGlass, drawn by the GPUI fork's glass pass (vendor/gpui_renderer_wgpu-0.3.0
//! /src/glass.rs) from SparkGlass's own presets, built at the display's scale the way the GTK
//! shell builds them. Under reduced transparency it is a solid surface instead, as UI_DESIGN.md
//! asks: the content stays readable and nothing shows through.

use gpui::{canvas, div, prelude::*, px, AnyElement, GlassParams};
use spark_glass::{glam::vec2, interaction_energy};

use crate::tokens::{Glass, Theme};

pub fn glass_surface(surface: Glass, theme: &Theme) -> AnyElement {
    if theme.reduce_transparency {
        // An absolute child with no offsets sits at its static position, inside the parent's
        // padding; pin it to the corner so the surface covers the whole element.
        let solid = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(theme.colors.glass_solid)
            .border_1()
            .border_color(theme.colors.glass_border);
        return match surface.solid_radius() {
            Some(radius) => solid.rounded(radius),
            None => solid.rounded_full(),
        }
        .into_any_element();
    }
    let preset = surface.preset();
    let design_radius = surface.solid_radius();
    let dark = theme.dark;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let width = f32::from(bounds.size.width) * scale;
            let height = f32::from(bounds.size.height) * scale;
            let built =
                preset.build_surface(0, vec2(0., 0.), vec2(width, height), dark, 1.0, scale);
            // SparkGlass's square presets (the docked sidebar) have a radius of zero, which the
            // glass pass's shape does not survive: it frosts the whole margin around the surface.
            // The design's own radius is used when larger, and never less than half a point.
            let radius = (built.geometry.radius() / scale)
                .max(design_radius.map(f32::from).unwrap_or(0.))
                .max(0.5);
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
                brightness: built.material.brightness,
                contrast: built.material.contrast,
                clear_dimming: built.material.clear_dimming,
                adaptive_response: built.material.adaptive_response,
                ambient_reflection: built.material.ambient_reflection,
                interaction: interaction_energy(built.interaction),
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
