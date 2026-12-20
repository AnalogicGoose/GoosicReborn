//! A SparkGlass background for any element: put `glass(preset, dark)` first among its children,
//! and make the element `relative`, so the glass is painted before (beneath) its content.

use gpui::{canvas, prelude::*, px, GlassParams};
use spark_glass::{glam::vec2, interaction_energy, GlassPreset};

pub fn glass(preset: GlassPreset, dark: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let width = f32::from(bounds.size.width) * scale;
            let height = f32::from(bounds.size.height) * scale;
            // Same call the GTK shell makes: one preset, built at the display's scale.
            let surface =
                preset.build_surface(0, vec2(0., 0.), vec2(width, height), dark, 1.0, scale);
            let params = GlassParams {
                smoothing: surface.geometry.smoothing(),
                refraction: surface.optics.refraction_strength,
                depth: surface.optics.depth,
                dispersion: surface.optics.dispersion,
                frost: surface.material.frost_radius,
                light_intensity: surface.lighting.intensity,
                light_angle: surface.lighting.angle_degrees,
                splay: surface.lighting.splay,
                dark_tint: surface.material.dark_tint,
                tint: surface.material.tint_opacity,
                shadow: surface.lighting.shadow_strength,
                saturation: surface.material.saturation,
                brightness: surface.material.brightness,
                contrast: surface.material.contrast,
                clear_dimming: surface.material.clear_dimming,
                adaptive_response: surface.material.adaptive_response,
                ambient_reflection: surface.material.ambient_reflection,
                interaction: interaction_energy(surface.interaction),
            };
            // GOOSIC_SPIKE_NO_GLASS measures the shell without the glass pass.
            if std::env::var_os("GOOSIC_SPIKE_NO_GLASS").is_none() {
                window.paint_glass(bounds, px(surface.geometry.radius() / scale), params);
            }
        },
    )
    .absolute()
    .size_full()
}
