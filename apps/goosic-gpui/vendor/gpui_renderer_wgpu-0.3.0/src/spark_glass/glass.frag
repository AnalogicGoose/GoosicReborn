#version 100
precision highp float;

// Réplica del componente de Figma "Liquid Glass - Regular - Large", que está
// dividido en dos capas apiladas:
//
//   1. "Fill + Shadow" (abajo): sombra proyectada, contorno fino y el tinte,
//      blanco (variante "Regular") o negro (variante "Dark").
//   2. "Glass Effect" (arriba): efecto GLASS de Figma (refracción, profundidad,
//      dispersión, frost, luz) y dos inner shadows que iluminan los bordes
//      superior e inferior. Su relleno blanco en Multiply no altera el color.

varying vec2 v_px;

uniform sampler2D u_scene;      // escena + cristales anteriores, resolución completa
uniform sampler2D u_scene_blur; // stack acumulado a media resolución, sigma = frost / 2
uniform sampler2D u_scene_soft; // el fondo tan suave como un panel muestra su detalle
uniform sampler2D u_stack_mask; // cobertura y transición interna con frost
uniform vec2 u_resolution;

// Forma
uniform vec2 u_center;
uniform vec2 u_size;
uniform float u_radius;
uniform float u_smoothing; // corner smoothing de Figma (0 = circular, 0.6 = iOS)

// Capa "Glass Effect"
uniform float u_refraction;      // 0..1
uniform float u_depth;           // px: hasta dónde entra la curvatura del borde
uniform float u_dispersion;      // 0..1
uniform float u_frost;           // px: radio de desenfoque
uniform float u_light_intensity; // 0..1
uniform float u_light_angle;     // grados
uniform float u_splay;           // 0..1: cuánto se abre el brillo hacia dentro

// Capa "Fill + Shadow"
uniform float u_tint_mode; // 0 = tinte blanco (Liquid Glass Light), 1 = negro (Dark)
uniform float u_tint;      // multiplica la opacidad de los rellenos del tinte (1 = Figma)
uniform float u_shadow;    // multiplica la opacidad de la sombra (1 = Figma)

// Phase 8.5/8.8 (docs/SparkGlass_ROADMAP.md): color grade + adaptive knobs.
// All four are no-ops at their `preset()` defaults (1, 0, 1, 0, 0), so a
// surface that never sets them renders exactly as before this stage existed.
uniform float u_saturation;       // 1 = no change
uniform float u_brightness;       // 0 = no change
uniform float u_contrast;         // 1 = no change
uniform float u_clear_dimming;    // 0 = no local dimming (Clear Material Dimming, 8.8)
uniform float u_adaptive_response; // 0 = no backdrop-adaptive rim boost (8.5)
uniform float u_ambient_reflection; // 0 = rim glow color is fixed, not sampled from the backdrop (8.5)

// Phase 9.5 (docs/SparkGlass_ROADMAP.md): "Interaction Illumination" — a
// surface's edge glows while it's being touched/dragged/pressed. 0 (Idle,
// see glass.rs's interaction_energy()) is a no-op.
uniform float u_interaction;

// The share of the backdrop that shows through the frost with its detail.
uniform float u_detail;
// 1 in a window that is not the active one.
uniform float u_inactive;
// 1 for the glass of iOS 26, lit from a corner and without a dark ring.
uniform float u_classic;
uniform vec4 u_control_tone;
uniform vec4 u_panel_tone;
uniform vec4 u_tone_ends;
uniform float u_opacity; // GOOSIC-SPIKE: a surface fades in and out as a whole

// Phase 9.3 (docs/SparkGlass_ROADMAP.md): "Shared/Merged SDF" — blends
// this surface's SDF with a nearby GlassGroup member's (glass.rs's
// GlassScene::merge_partner picks which one and how strongly) so two
// close glass surfaces become one continuous shape instead of two
// overlapping ones with a visible seam. u_merge = 0 (every surface's
// default when it has no close-enough group neighbor) is a true no-op —
// merged_sd_shape() below returns exactly sd_shape() unchanged, and none
// of the other u_merge_* uniforms are read.
uniform float u_merge;
uniform vec2 u_merge_center;
uniform vec2 u_merge_size;
uniform float u_merge_radius;
uniform float u_merge_smoothing;
// GOOSIC-SPIKE: how far apart, in px, the two still reach for each other. Closer than half of it they
// are joined by a neck; at 0 they only touch.
uniform float u_merge_melt;

// GOOSIC-SPIKE: the shape this pixel belongs to. See find_shape().
vec2 g_center;
vec2 g_size;
float g_radius;
float g_smoothing;
float g_merge;

const vec3 INTERACTION_GLOW_COLOR = vec3(1.0, 0.98, 0.9); // warm white — reads as "lit", not "tinted"

// Calibrated directly against shipping macOS 27.3 Native Apple Liquid Glass
// (SwiftUI `.glassEffect(.regular)` and `.glassEffect(.clear)` in Light & Dark).
// Drop shadow fitted to native captures: the shape pushed 16 px down and
// blurred by about 6.5% of its short side. Large Regular panels cast a broad
// shadow, compact controls a faint one; Clear casts none.
const float PANEL_LIGHT_SHADOW_OPACITY = 0.121;
const float PANEL_DARK_SHADOW_OPACITY = 0.181;
const float CONTROL_SHADOW_OPACITY = 0.0126;
const float PANEL_SHADOW_SIGMA = 33.5;
const float CONTROL_SHADOW_SIGMA = 5.3;
const float SHADOW_OFFSET = 16.0;

// Rim light fitted to native captures at 2x of eight shapes, 44 to 440 pt: a crisp line in the
// outer 1.5 px or so, over a glow that fades inward. Lengths are device px at u_depth = 30 and
// scale with depth. Native draws a straight run that squarely faces the light at full strength and
// a curve at a share of it, CURVE, that falls as |ny|^FALLOFF while the edge turns away; the dark
// ring outside the edge is built the same way, a quarter turn round.
const float RIM_LINE_WIDTH = 1.498;
const float RIM_LINE_SOFT = 0.899;
const float STRAIGHT_FALLOFF = 133.0;
// Regular glass from LARGE_SIDE pt up has a fainter line than Clear or a small control, and its
// curves keep far less of the glow. Lists are (Clear, small Regular, large Regular).
const vec2 LARGE_SIDE = vec2(58.0, 66.0);
const vec3 RIM_LINE = vec3(0.1494, 0.181, 0.140);
const vec3 RIM_LINE_CURVE = vec3(0.581, 0.644, 0.712);
const vec3 RIM_LINE_FALLOFF = vec3(1.34, 1.55, 1.55);
const vec3 RIM_GLOW = vec3(0.1040, 0.0704, 0.0704);
const vec3 RIM_GLOW_SPAN = vec3(3.55, 4.3, 4.3);
const vec3 RIM_GLOW_CURVE = vec3(0.711, 0.964, 0.30);
const vec3 RIM_GLOW_FALLOFF = vec3(4.73, 6.6, 1.85);
// The continuous corner of a card stays lit almost all the way round, more so on a larger one.
const float RIM_CORNER_CURVE = 0.72;
const vec2 RIM_CORNER_FALLOFF = vec2(0.64, 0.16); // at the two sides below
const vec2 RIM_CORNER_SIDE = vec2(90.0, 190.0);

// Regular controls are shaded inside, relative to their core: darker in a
// band under the lit edge and toward the ends, a touch brighter across the
// lower half. Distances are in px at the calibration scale; the lower band
// is placed in half-heights so it has no seam on the medial axis.
const float BODY_TOP = 0.0130;
const float BODY_TOP_AT = 21.9;
const float BODY_TOP_WIDTH = 10.6;
const float BODY_ENDS = 0.0164;
const float BODY_ENDS_AT = 20.4;
const float BODY_ENDS_SOFT = 16.3;
const float BODY_ENDS_FALLOFF = 1.83;
const float BODY_LOWER = -0.0078;
const float BODY_LOWER_AT = 0.39;
const float BODY_LOWER_WIDTH = 0.44;
const float BODY_DARK_SCALE = 1.09;
// Regular adds the rim light at a fixed strength, tinted toward the colour
// underneath (each P3 channel scaled by 1 + 1.8 x its chroma); Clear scales
// it with the brightness of each channel (see clear_rim_gain).
const float REGULAR_RIM_GAIN = 0.97;
// Regular rim light takes on colour: Light from the glass itself, Dark from
// the frosted backdrop just outside the edge (a reflection), sampled
// RIM_REFLECT_REACH px beyond the edge along the normal.
const vec2 REGULAR_RIM_CHROMA = vec2(1.8, 1.95);   // (Light, Dark)
const float RIM_REFLECT_REACH = 32.0;
// How far the glass bends the detail beneath it, `d` px from its edge at the calibration scale:
// LENS.x * size * pow(1 - d / LENS.y, LENS.z) / (1 + LENS.w * d). `size` and, below LENS_FULL_SIDE
// points, the reach LENS.y grow with the narrow side. Fitted to macOS 27.3.1 over backdrops that
// brighten by one level a pixel, for sides of 32 to 300 points.
const vec4 LENS = vec4(99.0, 40.2, 1.35, 0.0786);
const vec2 LENS_FULL_SIDE = vec2(58.6, 86.0);           // (Clear, Regular)
const vec2 CLEAR_LENS_SIZE = vec2(0.487, 0.0102);       // at 44 points, and for each point more
const vec2 REGULAR_LENS_SIZE = vec2(0.342, 0.0100);
// From 58 to 66 points, Regular also starts to lean toward the middle of the surface.
const float LENS_LEAN = 0.46;
const vec2 LEAN_SIDE = vec2(58.0, 66.0);
// The frost hardly bends, at any size: px at the edge, easing to none over the bezel.
const float FROST_LENS = 5.0;
// Regular shows the detail that is lighter than its frost in Light, and darker in Dark. Of the
// other kind it shows this much.
const float WEAK_DETAIL = 0.28;
// Detail is sharp up to the first of these sides, in points, and soft from the second.
const vec2 SOFT_SIDE = vec2(68.0, 92.0);
const float CLEAR_RIM_CHROMA = 0.2;

// Dark ring: a stroke about a pixel wide just outside the edge, with a tent profile. Its strength
// is a + b t for a backdrop of brightness t. It is drawn on the sides the light does not face;
// Regular Light also draws a fainter one, HAIRLINE, on the sides it does.
const float RING_CENTER = 0.413;
const float RING_OUTER = 1.098; // from the centre to where the stroke ends, each way
const float RING_INNER = 0.80;
const vec2 RING_CLEAR = vec2(0.786, -0.514);
const vec2 RING_LIGHT = vec2(0.738, -0.459);
const vec2 RING_DARK = vec2(0.537, 0.146);
const vec2 LIGHT_HAIRLINE = vec2(0.256, -0.161);
const vec3 RING_CURVE = vec3(0.770, 0.713, 0.513);  // (small or Clear, large Regular, card corner)
const vec3 RING_FALLOFF = vec3(2.533, 1.161, 0.447);
const vec3 HAIRLINE_CURVE = vec3(0.830, 1.0, 0.491);
const vec3 HAIRLINE_FALLOFF = vec3(2.23, 4.24, 1.436);
const float RING_REACH = 2.4;

// In a window that is not the active one (u_inactive) no light falls on the glass. What is left of
// its edge is a stroke in the pixel outside it, all the way round: full where the edge faces a side,
// this share of it where it faces up or down (Clear, Regular). It darkens the frost, or the glass
// where that is darker, by a + b t for a brightness t.
const float OUTLINE_PEAK = 0.92; // `edge_tent` at the centre of that pixel
const vec2 OUTLINE_TOP = vec2(0.0, 0.667);
const vec2 OUTLINE_CLEAR = vec2(0.734, -0.494);
const vec2 OUTLINE_REGULAR = vec2(0.5625, -0.3745);

// The glass of iOS 26 (u_classic), read off Apple's design kit for it and screenshots of iOS 26.1.
// Its light comes from a corner (u_light_angle is -45), so opposite corners are lit and the other two
// are not. It is one crisp line with no glow, and no dark ring runs outside the edge. The line keeps
// its strength within some 45 degrees of the light and is gone by 70.
const float CLASSIC_LINE = 0.28;
const vec2 CLASSIC_LINE_WIDTH = vec2(1.2, 2.2);  // px where it starts to fade, and where it is gone
const vec2 CLASSIC_FACING = vec2(0.35, 0.95);
const vec2 CLASSIC_CLEAR_GAIN = vec2(0.3, 1.4);  // Clear's line takes the colour beneath: a + b c
// A panel is a little darker in a band inside its edge: how much, and the px over which that ends.
const vec3 CLASSIC_BAND = vec3(0.026, 12.0, 26.0);
const vec2 CLASSIC_BAND_SIDE = vec2(64.0, 100.0);
const float CLASSIC_BAND_RIGHT = 0.7;  // how much weaker it is on the right

// Share of the softened backdrop kept under the frost, fitted to native
// captures. The slider decides it (u_detail); a Regular panel keeps none.
const float SOFT_TAP = 0.65;

// ---------------------------------------------------------------------------
// Utilidades
// ---------------------------------------------------------------------------

// Rectángulo redondeado con esquinas continuas. El corner smoothing de Figma
// empieza la curva antes (radio * (1 + smoothing)) y la aplana en la diagonal;
// una superelipse con ese radio y exponente 2 + 2.4 * smoothing conserva el
// mismo punto medio de la esquina que el arco circular original.
// Capsule join: the circular cap eases into the straight rail over
// JOIN_WIDTH * r, starting JOIN_EASE * JOIN_WIDTH * r from the rail.
const float JOIN_WIDTH = 0.56;
// Share of the flattened-path chord the fill follows; measured with the edge
// light separated from coverage on five grey backdrops.
const float JOIN_CHORD_DEPTH = 0.5;
const float JOIN_EASE = 0.31;

float sd_shape_ex(vec2 p, vec2 half_size, float radius, float smoothing) {
    float r = clamp(radius * (1.0 + smoothing), 0.0, min(half_size.x, half_size.y));
    float n = 2.0 + 2.4 * smoothing;
    vec2 q = abs(p) - half_size + r;
    // Ease the join between the straight rail and the circular cap.
    // A hard max creates a sudden kink in the reflected image.
    if (r > 0.0 && radius >= min(half_size.x, half_size.y)) {
        float join = min(JOIN_WIDTH * r, abs(half_size.x - half_size.y));
        if (join > 0.0) {
            bool horizontal = half_size.x > half_size.y;
            float along = horizontal ? q.x : q.y;
            float h = max(join - abs(along), 0.0);
            float cap = max(along, 0.0) + JOIN_EASE * h * h / join;
            return length(vec2(cap, horizontal ? q.y : q.x)) - r;
        }
    }
    vec2 c = max(q, 0.0) / max(r, 1e-3);
    float corner = pow(pow(c.x, n) + pow(c.y, n), 1.0 / n) * r;
    return min(max(q.x, q.y), 0.0) + corner - r;
}

// This surface's own shape, using its own u_smoothing — every call site in
// this file went through this one function until Phase 9.3 added
// merged_sd_shape() below; kept as a thin wrapper so nothing else has to
// change.
float sd_shape(vec2 p, vec2 half_size, float radius) {
    return sd_shape_ex(p, half_size, radius, g_smoothing);
}

// GOOSIC-SPIKE: how far a pixel at these distances from the two shapes belongs to the second.
float merge_share(float sd_a, float sd_b) {
    if (u_merge_melt < 1e-3) {
        return sd_b < sd_a ? 1.0 : 0.0;
    }
    return 1.0 - clamp(0.5 + 0.5 * (sd_b - sd_a) / u_merge_melt, 0.0, 1.0);
}

// Phase 9.3 — Shared/Merged SDF. Drop-in replacement for sd_shape() used
// everywhere in this file: at u_merge = 0 this returns exactly
// sd_shape(p, half_size, radius) (`h` collapses `merged` to `sd_a`, then
// `mix(sd_a, merged, 0.0)` returns `sd_a` unchanged), so every caller —
// coverage, the surface normal, the outline ring, the drop shadow, the
// inner-glow rim — automatically follows the merged silhouette once a
// host sets u_merge > 0, without each needing its own merge-aware logic.
// `p` may already carry a per-effect offset/spread (e.g. layer_outline's
// ring variants) — `p + u_center - u_merge_center` re-expresses that same
// local offset relative to shape B's own center, so the blend is
// consistent across every variant this function gets called with.
float merged_sd_shape(vec2 p, vec2 half_size, float radius) {
    if (u_merge <= 0.0) {
        return sd_shape(p, half_size, radius);
    }
    // GOOSIC-SPIKE: `p` is measured from the shape this pixel takes its size from, which can lie
    // between the two, so both are found from where they are.
    vec2 at = p + g_center;
    float sd_a = sd_shape_ex(at - u_center, u_size * 0.5, u_radius, u_smoothing);
    float sd_b = sd_shape_ex(at - u_merge_center, u_merge_size * 0.5, u_merge_radius, u_merge_smoothing);
    float h = merge_share(sd_a, sd_b);
    return mix(sd_a, sd_b, h) - u_merge_melt * h * (1.0 - h);
}

// GOOSIC-SPIKE: takes this pixel's size, corner and centre from the shape it belongs to, and where
// the two melt together from a blend in step with the outline's, as SparkGlass's `lens.hlsl` does.
void find_shape() {
    g_center = u_center;
    g_size = u_size;
    g_radius = u_radius;
    g_smoothing = u_smoothing;
    g_merge = 0.0;
    if (u_merge <= 0.0) {
        return;
    }
    float sd_a = sd_shape_ex(v_px - u_center, u_size * 0.5, u_radius, u_smoothing);
    float sd_b = sd_shape_ex(v_px - u_merge_center, u_merge_size * 0.5, u_merge_radius, u_merge_smoothing);
    float share = merge_share(sd_a, sd_b);
    g_center = mix(u_center, u_merge_center, share);
    g_size = mix(u_size, u_merge_size, share);
    g_radius = mix(u_radius, u_merge_radius, share);
    g_smoothing = mix(u_smoothing, u_merge_smoothing, share);
    // Leaves out the corner corrections made for a single shape.
    g_merge = share > 0.0 && share < 1.0 ? 1.0 : 0.0;
}

// Native draws the capsule from a flattened path. Where the eased join
// leaves the rail, its edge is a straight chord, up to 0.3 px inside our
// curve. Returns the distance to add to the SDF so coverage and the outline
// ring follow that chord; refraction, normals and the rim light stay on the
// smooth shape.
// Apple's continuous corner (the iOS squircle, smoothing 0.6) runs up to
// 0.013 radius outside the superellipse used for it, in two humps either side
// of the diagonal. CORNER_GAP is that normal offset as a cosine series in four
// times the angle around the corner centre, in units of the corner radius.
const float CORNER_GAP_MEAN = 0.005115;
const vec4 CORNER_GAP = vec4(-0.003482, -0.003651, 0.003215, -0.000968);
const float CORNER_GAP_SMOOTHING = 0.6;

// Correction from the superellipse corner distance to the continuous corner's
// true distance. It normalises the superellipse gradient, which is up to 13%
// short on the diagonal and so widens the anti-aliased edge, then adds the gap.
float corner_fix(vec2 p, vec2 half_size, float radius, float smoothing) {
    float short_side = min(half_size.x, half_size.y);
    float r = clamp(radius * (1.0 + smoothing), 0.0, short_side);
    if (g_merge > 0.0 || r <= 0.0 || radius >= short_side) return 0.0;
    vec2 q = abs(p) - half_size + r;
    if (q.x <= 0.0 || q.y <= 0.0) return 0.0;
    float n = 2.0 + 2.4 * smoothing;
    vec2 c = q / r;
    float norm = pow(pow(c.x, n) + pow(c.y, n), 1.0 / n);
    float sd = (norm - 1.0) * r;
    vec2 g = pow(c, vec2(n - 1.0)) / pow(norm, n - 1.0);
    float sd_true = sd / max(length(g), 1e-3);
    vec2 dir = normalize(q);
    float c4 = 2.0 * pow(dir.y * dir.y - dir.x * dir.x, 2.0) - 1.0;
    float c8 = 2.0 * c4 * c4 - 1.0;
    float c12 = 2.0 * c4 * c8 - c4;
    float c16 = 2.0 * c4 * c12 - c8;
    float gap = CORNER_GAP_MEAN + dot(CORNER_GAP, vec4(c4, c8, c12, c16));
    float amount = clamp(smoothing / CORNER_GAP_SMOOTHING, 0.0, 1.0);
    return sd_true - sd - amount * radius * gap;
}

float join_chord(vec2 p, vec2 half_size, float radius) {
    float short_side = min(half_size.x, half_size.y);
    if (g_merge > 0.0 || radius < short_side) {
        return 0.0;
    }
    float r = short_side;
    float join = min(JOIN_WIDTH * r, abs(half_size.x - half_size.y));
    vec2 q = abs(p) - half_size + r;
    float along = half_size.x > half_size.y ? q.x : q.y;
    if (join <= 0.0 || along >= 0.0 || along <= -join) {
        return 0.0;
    }
    float h = join + along;
    float cap = JOIN_EASE * h * h / join;
    float end = JOIN_EASE * join;
    float dip_curve = r - sqrt(r * r - cap * cap);
    float dip_end = r - sqrt(r * r - end * end);
    return dip_end * h / join - dip_curve;
}

float erf_approx(float x) {
    return sign(x) * sqrt(1.0 - exp(-1.2732395 * x * x));
}

// Cobertura de una forma desenfocada con un Gaussiano de desviación `sigma`.
float blurred_coverage(float sd, float sigma) {
    return 0.5 - 0.5 * erf_approx(sd / (max(sigma, 1e-3) * 1.41421356));
}

float hard_coverage(float sd) {
    return clamp(0.5 - sd, 0.0, 1.0);
}

vec2 screen_uv(vec2 px) {
    vec2 uv = clamp(px / u_resolution, 0.0, 1.0);
    uv.y = 1.0 - uv.y;
    return uv;
}

vec2 shape_normal(vec2 p, vec2 half_size) {
    vec2 e = vec2(0.5, 0.0);
    vec2 n2 = vec2(
        merged_sd_shape(p + e.xy, half_size, g_radius) - merged_sd_shape(p - e.xy, half_size, g_radius),
        merged_sd_shape(p + e.yx, half_size, g_radius) - merged_sd_shape(p - e.yx, half_size, g_radius)
    );
    float n2_len = length(n2);
    return n2_len > 1e-5 ? n2 / n2_len : vec2(0.0);
}

float regular_amount() {
    return clamp((u_tint - 0.15) / 0.85, 0.0, 1.0);
}

// The calibration ran at u_depth = 30 on a 2x display; px-sized details
// (rim line, ring) scale with depth so HiDPI hosts keep the same look.
float calibration_scale() {
    return u_depth > 0.0 ? u_depth / 30.0 : 1.0;
}

vec3 sample_dispersed(sampler2D tex, vec2 px, vec2 offset) {
    float spread = 0.12 * u_dispersion;
    return vec3(
        texture2D(tex, screen_uv(px + offset * (1.0 - spread))).r,
        texture2D(tex, screen_uv(px + offset)).g,
        texture2D(tex, screen_uv(px + offset * (1.0 + spread))).b
    );
}

// Native glass keeps a lightly softened copy of the backdrop (roughly a
// 0.8 px Gaussian) under its broad frost. Four bilinear taps on a diagonal
// give that softness without an extra blur pass.
vec3 sample_soft(vec2 px, vec2 offset) {
    vec2 a = vec2(SOFT_TAP, SOFT_TAP);
    vec2 b = vec2(SOFT_TAP, -SOFT_TAP);
    return 0.25 * (
        sample_dispersed(u_scene, px + a, offset) + sample_dispersed(u_scene, px - a, offset) +
        sample_dispersed(u_scene, px + b, offset) + sample_dispersed(u_scene, px - b, offset)
    );
}

// ---------------------------------------------------------------------------
// Capa 1: "Fill + Shadow"
// ---------------------------------------------------------------------------

// How much of a panel a surface is, by its narrow side in points: none up to `from`, all at `full`.
const float CONTROL_SIDE = 64.0;
float panel_share(float from, float full) {
    float side = 0.5 * min(g_size.x, g_size.y) / calibration_scale();
    return clamp((side - from) / max(full - from, 1.0), 0.0, 1.0);
}

// How far the detail beneath the glass moves, by the distance from the edge (see `LENS`).
float lens(float d) {
    float side = 0.5 * min(g_size.x, g_size.y) / calibration_scale();
    vec2 growth = mix(CLEAR_LENS_SIZE, REGULAR_LENS_SIZE, regular_amount());
    float full_side = mix(LENS_FULL_SIDE.x, LENS_FULL_SIDE.y, regular_amount());
    float reach = LENS.y * min(side / full_side, 1.0);
    return LENS.x * clamp(growth.x + growth.y * (side - 44.0), 0.05, 1.0)
        * pow(max(1.0 - d / reach, 0.0), LENS.z) / (1.0 + LENS.w * d);
}

// Sizes are compared at the calibration scale, like the compact factor in
// layer_glass: 0 for a 640x498 panel, 1 for a 380x88 control.
float compact_amount() {
    return 1.0 - smoothstep(88.0, 498.0, min(g_size.x, g_size.y) / calibration_scale());
}

float layer_shadow(vec2 p, vec2 half_size, float coverage) {
    float reg_amt = regular_amount();
    float compact = compact_amount();
    float scale = calibration_scale();
    float panel = mix(PANEL_LIGHT_SHADOW_OPACITY, PANEL_DARK_SHADOW_OPACITY, u_tint_mode);
    float opacity = reg_amt * mix(panel, CONTROL_SHADOW_OPACITY, compact);
    float sigma = mix(PANEL_SHADOW_SIGMA, CONTROL_SHADOW_SIGMA, compact) * scale;
    float sd = merged_sd_shape(p - vec2(0.0, SHADOW_OFFSET * scale), half_size, g_radius);
    return u_shadow * opacity * blurred_coverage(sd, sigma) * (1.0 - coverage);
}

// How far this is a Regular surface too tall to be lit like a small control.
float large_regular() {
    return regular_amount() * panel_share(LARGE_SIDE.x, LARGE_SIDE.y);
}

// 1 for a card's continuous corners, 0 for a circular arc.
float continuous_corner() {
    return clamp(g_smoothing / CORNER_GAP_SMOOTHING, 0.0, 1.0);
}

// Strength of an edge line where the edge faces it by `facing`: full on a straight run squarely
// facing it, `curve` of that at the start of a curve, less as the curve turns away.
float edge_strength(float facing, float curve, float falloff) {
    return mix(curve * pow(facing, falloff), 1.0, pow(facing, STRAIGHT_FALLOFF));
}

float by_size(vec3 value) {
    return mix(value.x, mix(value.y, value.z, panel_share(LARGE_SIDE.x, LARGE_SIDE.y)), regular_amount());
}

float by_kind(vec3 value) {
    return mix(mix(value.x, value.y, large_regular()), value.z, continuous_corner());
}

// The profile across the edge of the stroke just outside it.
float edge_tent(float sd) {
    float s = sd / calibration_scale();
    // On a display of one pixel a point the lines are thinner than a pixel, which would break them
    // up on a curve: they stay as wide as at 2x there and get fainter instead.
    float thin = min(calibration_scale(), 1.0);
    float reach = s > RING_CENTER ? RING_OUTER : RING_INNER;
    return thin * clamp(1.0 - thin * abs(s - RING_CENTER) / reach, 0.0, 1.0);
}

// Dark ring around the edge, applied to the composited pixel.
float layer_ring(float sd, vec2 nr, vec3 backdrop) {
    float reg_amt = regular_amount();
    float t = dot(backdrop, vec3(0.2126, 0.7152, 0.0722));
    float tent = edge_tent(sd);
    vec2 strength = mix(RING_CLEAR, mix(RING_LIGHT, RING_DARK, u_tint_mode), reg_amt);
    float ring = max(strength.x + strength.y * t, 0.0)
        * edge_strength(abs(nr.x), by_kind(RING_CURVE), by_kind(RING_FALLOFF));
    float hairline = reg_amt * (1.0 - u_tint_mode) * max(LIGHT_HAIRLINE.x + LIGHT_HAIRLINE.y * t, 0.0)
        * edge_strength(abs(nr.y), by_kind(HAIRLINE_CURVE), by_kind(HAIRLINE_FALLOFF));
    return clamp(tent * (ring + hairline), 0.0, 1.0);
}

vec3 adjust_saturation(vec3 col, float sat) {
    float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    return mix(vec3(luma), col, sat);
}

// Native glass applies its tint to Display P3-encoded values. Both spaces
// share the sRGB transfer curve and D65 white, so neutral greys are the same
// in each; only saturated colours differ. GLSL matrices are column-major.
const mat3 SRGB_TO_P3 = mat3(
    0.822463, 0.033197, 0.017085,
    0.177537, 0.966803, 0.072401,
    0.0, 0.0, 0.910515
);
const mat3 P3_TO_SRGB = mat3(
    1.22494, -0.04206, -0.01964,
    -0.22494, 1.04206, -0.07864,
    0.0, 0.0, 1.09828
);
const vec3 LUMA_709 = vec3(0.2126, 0.7152, 0.0722);

vec3 decode_srgb(vec3 c) {
    c = max(c, 0.0);
    return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(0.04045, c));
}

vec3 encode_srgb(vec3 l) {
    l = max(l, 0.0);
    return mix(12.92 * l, 1.055 * pow(l, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, l));
}

// The tint curve, in P3-encoded values with l the Rec. 709 luma:
// T = c0 + c1 l + c2 l^2 + chroma (c3 + c4 l). The host gives one for a control and one for a panel,
// because Apple's change with the slider and the system's contrast (src/tone.rs). c0 to c3 are
// u_control_tone and u_panel_tone; u_tone_ends holds both c4 and the size at which a panel's applies.

vec3 srgb_to_p3(vec3 c) {
    return encode_srgb(SRGB_TO_P3 * decode_srgb(c));
}

vec3 p3_to_srgb(vec3 c) {
    return clamp(encode_srgb(P3_TO_SRGB * decode_srgb(clamp(c, 0.0, 1.0))), 0.0, 1.0);
}

// Native composites the glass over the backdrop before anything is clipped,
// so a rim light brighter than white still brightens a partly covered edge
// pixel. The colour is converted inside the P3 gamut, as native clips it,
// and only each channel's overshoot past white is carried on to main().
vec3 p3_to_srgb_ext(vec3 c) {
    return p3_to_srgb(c) + max(c - 1.0, 0.0);
}

// The luma at which the toe of iOS 26's dark controls (u_tone_ends.w) has faded out.
const float TOE = 0.45;

// Returns the tinted colour still P3-encoded, so the rim light can be added
// in the same space before the single conversion back to sRGB.
vec3 layer_tint_p3(vec3 col) {
    float panel = panel_share(CONTROL_SIDE, u_tone_ends.z);
    vec4 tone = mix(u_control_tone, u_panel_tone, panel);
    float vivid = mix(u_tone_ends.x, u_tone_ends.y, panel);
    vec3 p3 = srgb_to_p3(col);
    float l = dot(p3, LUMA_709);
    vec3 tinted = tone.x + l * (tone.y + tone.z * l) + (p3 - l) * (tone.w + vivid * l);
    // A dark control of iOS 26 stays level with a dark page.
    float dark_page = max(1.0 - l / TOE, 0.0);
    tinted -= u_classic * (1.0 - panel) * u_tone_ends.w * l * dark_page * dark_page;
    return clamp(tinted, 0.0, 1.0);
}

// Clear's rim light grows with the brightness underneath up to mid-tones,
// then backs off as the channel nears white. Per channel, P3-encoded.
vec3 clear_rim_gain(vec3 p3) {
    return (1.376 + 2.427 * p3) * (1.0 - smoothstep(0.654, 1.0, p3));
}

// The edge of glass in a window that is not the active one, over the composited pixel. Like the tint
// it works on P3-encoded values, on what the glass blurs and not on the backdrop itself.
vec3 layer_inactive_outline(vec3 col, float sd, vec2 nr) {
    float stroke = min(edge_tent(sd) / OUTLINE_PEAK, 1.0)
        * mix(mix(OUTLINE_TOP.x, OUTLINE_TOP.y, regular_amount()), 1.0, nr.x * nr.x);
    vec3 frost = texture2D(u_scene_blur, screen_uv(v_px)).rgb;
    vec3 darker = min(srgb_to_p3(frost), layer_tint_p3(frost));
    vec2 strength = mix(OUTLINE_CLEAR, OUTLINE_REGULAR, regular_amount());
    return mix(col, p3_to_srgb(darker * (1.0 - max(strength.x + strength.y * darker, 0.0))), stroke);
}

// ---------------------------------------------------------------------------
// Capa 2: "Glass Effect"
// ---------------------------------------------------------------------------

// Additive blur booster for glass-on-glass overlap: two sequential Gaussian
// passes of radius sigma only combine in quadrature (sqrt(2) * sigma). Where
// `stack_response > 0`, sampling an 8-tap wide ring on the already-smooth
// `u_scene_blur` adds the missing variance so overlapping glass achieves true
// additive blur radius (sigma_1 + sigma_2).
vec3 sample_blurred_additive(vec2 px, vec2 offset, float stack_response) {
    vec3 center = sample_dispersed(u_scene_blur, px, offset);
    if (stack_response <= 0.005 || u_frost <= 0.25) {
        return center;
    }
    float r = u_frost * 0.95 * stack_response;
    float d = r * 0.70710678;
    vec3 ring =
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(r, 0.0))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(-r, 0.0))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(0.0, r))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(0.0, -r))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(d, d))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(-d, d))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(d, -d))).rgb +
        texture2D(u_scene_blur, screen_uv(px + offset + vec2(-d, -d))).rgb;
    return mix(center, (center * 2.0 + ring) / 10.0, stack_response);
}

float body_shading(vec2 p, vec2 half_size, float d, vec2 nr, float ca, float sa) {
    float top = BODY_TOP * exp(-pow((d - BODY_TOP_AT) / BODY_TOP_WIDTH, 2.0)) * max(-nr.y, 0.0);
    float ends = BODY_ENDS
        * (1.0 - smoothstep(BODY_ENDS_AT - BODY_ENDS_SOFT, BODY_ENDS_AT + BODY_ENDS_SOFT, d))
        * pow(abs(nr.x), BODY_ENDS_FALLOFF);
    float across = -sa * p.x + ca * p.y;
    float extent = abs(sa) * half_size.x + abs(ca) * half_size.y;
    float v = across / max(extent, 1.0);
    float lower = BODY_LOWER * exp(-pow((v - BODY_LOWER_AT) / BODY_LOWER_WIDTH, 2.0));
    return top + ends + lower;
}

// Native fills the capsule's shoulder from a shallower edge than the one its
// rim light fades with: the fill follows half the flattened-path chord, the
// light the whole chord. main() sets this to the light's coverage over the
// fill's, so the light ends up weighted by its own coverage.
float g_light_scale = 1.0;

// `outline` is the distance to the outline the fill follows.
vec3 layer_glass(vec2 p, vec2 half_size, float sd, float outline, vec2 n2) {
    float dist = max(-sd, 0.0);
    float bezel = max(min(u_depth * 1.07, min(half_size.x, half_size.y)), 1.0);
    float t = clamp(dist / bezel, 0.0, 1.0);

    float scale = calibration_scale();
    float compact = compact_amount();

    float glass_below_coverage = texture2D(u_stack_mask, screen_uv(v_px)).r;
    float stack_response = smoothstep(0.0, 1.0, glass_below_coverage);
    float reg_amt = regular_amount();

    // `u_refraction` is 2 for Goosic's glass, for which the lens was measured.
    vec2 middle = p / half_size;
    float lean = LENS_LEAN * reg_amt * panel_share(LEAN_SIDE.x, LEAN_SIDE.y);
    vec2 toward = normalize(n2 + lean * (middle - n2 * dot(middle, n2)) + vec2(0.0, 1e-6));
    vec2 offset = -toward * (lens(dist / scale) * scale * u_refraction * 0.5);
    vec2 frost_offset = -n2 * (FROST_LENS * (1.0 - t) * scale);

    vec3 soft = sample_soft(v_px, offset);
    // Without the light every size is soft.
    float softened = reg_amt * max(max(panel_share(SOFT_SIDE.x, SOFT_SIDE.y), u_inactive), u_classic);
    if (softened > 0.0) {
        vec3 softer = texture2D(u_scene_soft, screen_uv(v_px + offset)).rgb;
        soft = mix(soft, softer, softened);
    }
    // Clear glass has a frost only toward the tinted end of the slider.
    float frosted = max(reg_amt, smoothstep(2.0, 10.0, u_frost / scale));
    vec3 blurred = sample_blurred_additive(v_px, mix(offset, frost_offset, frosted), stack_response);
    float effective_frost = u_frost * (1.0 + stack_response);
    float frost = clamp(effective_frost / 2.0, 0.0, 1.0);

    // The frost alone loses the fine structure native glass keeps, so a share of the softened
    // backdrop shows through. Glass seen through glass stays diffuse.
    vec3 finer = soft - blurred;
    vec3 favoured = step(0.0, finer * mix(1.0, -1.0, u_tint_mode));
    float other = mix(u_detail, WEAK_DETAIL * pow(u_detail, 2.5), reg_amt * (1.0 - u_classic));
    vec3 share = mix(vec3(other), vec3(u_detail), favoured) * (1.0 - stack_response);
    vec3 col = blurred + finer * mix(vec3(1.0), share, frost);

    float local_busyness = clamp(length(soft - blurred) * 2.0, 0.0, 1.0) * u_adaptive_response;

    vec3 tinted = layer_tint_p3(col);

    // Rim light, added in P3 like the tint. The light angle rotates the
    // normal, so 0 degrees lights the top and bottom edges.
    float light_scale = u_light_intensity * 4.0;
    float angle = radians(u_light_angle);
    float ca = cos(angle);
    float sa = sin(angle);
    vec2 nr = vec2(ca * n2.x + sa * n2.y, -sa * n2.x + ca * n2.y);
    float facing = abs(nr.y);
    // Measured from the true outline: the superellipse's own distance is short on a corner's
    // diagonal, which would widen the line there.
    float d = max(-outline, 0.0) / scale;
    float x = clamp((d - (RIM_LINE_WIDTH - RIM_LINE_SOFT)) / (2.0 * RIM_LINE_SOFT), 0.0, 1.0);
    float corner = continuous_corner();
    float corner_falloff = mix(RIM_CORNER_FALLOFF.x, RIM_CORNER_FALLOFF.y,
        panel_share(RIM_CORNER_SIDE.x, RIM_CORNER_SIDE.y));
    float line_curve = by_size(RIM_LINE_CURVE) * mix(1.0, RIM_CORNER_CURVE, corner);
    float line_falloff = mix(by_size(RIM_LINE_FALLOFF), corner_falloff, corner);
    float glow_curve = by_size(RIM_GLOW_CURVE);
    float glow_falloff = mix(by_size(RIM_GLOW_FALLOFF), RIM_GLOW_FALLOFF.z, corner);
    float line = by_size(RIM_LINE) * (1.0 - x * x * (3.0 - 2.0 * x))
        * edge_strength(facing, line_curve, line_falloff);
    float glow = by_size(RIM_GLOW) * exp(-d / by_size(RIM_GLOW_SPAN))
        * edge_strength(facing, glow_curve, glow_falloff);
    vec3 reflected = srgb_to_p3(texture2D(u_scene_blur, screen_uv(v_px + n2 * (dist + RIM_REFLECT_REACH * scale))).rgb);
    vec3 rim_source = mix(tinted, reflected, reg_amt * u_tint_mode);
    vec3 rim_chroma = rim_source - dot(rim_source, LUMA_709);
    vec3 clear_gain = clear_rim_gain(tinted) * max(1.0 + CLEAR_RIM_CHROMA * rim_chroma, 0.0);
    float regular_chroma = mix(REGULAR_RIM_CHROMA.x, REGULAR_RIM_CHROMA.y, u_tint_mode);
    vec3 regular_gain = REGULAR_RIM_GAIN * max(1.0 + regular_chroma * rim_chroma, 0.0);
    vec3 gain = mix(clear_gain, regular_gain, reg_amt);
    float shade = body_shading(p, half_size, d, nr, ca, sa) * mix(1.0, BODY_DARK_SCALE, u_tint_mode);
    float band = CLASSIC_BAND.x * (1.0 - smoothstep(CLASSIC_BAND.y, CLASSIC_BAND.z, d))
        * panel_share(CLASSIC_BAND_SIDE.x, CLASSIC_BAND_SIDE.y)
        * (1.0 - CLASSIC_BAND_RIGHT * max(n2.x, 0.0));
    tinted *= 1.0 - reg_amt * mix(compact * shade, band, u_classic) * (1.0 - u_inactive);
    if (u_classic > 0.5) {
        line = CLASSIC_LINE * (1.0 - smoothstep(CLASSIC_LINE_WIDTH.x, CLASSIC_LINE_WIDTH.y, d))
            * smoothstep(CLASSIC_FACING.x, CLASSIC_FACING.y, facing);
        glow = 0.0;
        gain = mix(CLASSIC_CLEAR_GAIN.x + CLASSIC_CLEAR_GAIN.y * tinted, vec3(1.0), reg_amt);
    }
    float strength = light_scale * (1.0 + 0.25 * local_busyness);
    col = p3_to_srgb_ext(tinted + g_light_scale * strength * gain * (line + glow));

    // Preserve Apple's rich stacked vibrancy when frosted glass overlaps frosted glass.
    col = max(adjust_saturation(col, mix(1.0, 1.28, stack_response * reg_amt)), 0.0);

    float local_luma = dot(col, vec3(0.299, 0.587, 0.114));
    col *= 1.0 - u_clear_dimming * local_luma * 0.5;

    float ambient_band = 1.0 - smoothstep(0.0, bezel * 0.45, dist);
    vec3 ambient_color = texture2D(u_scene_blur, screen_uv(v_px + n2 * bezel * 1.2)).rgb;
    col = mix(col, ambient_color, ambient_band * u_ambient_reflection * 0.6);

    float interaction_band = 1.0 - smoothstep(0.0, bezel * 0.5, dist);
    col += u_interaction * interaction_band * INTERACTION_GLOW_COLOR * 0.18;

    float gray = dot(col, vec3(0.299, 0.587, 0.114));
    col = mix(vec3(gray), col, u_saturation);
    col = (col - 0.5) * u_contrast + 0.5 + u_brightness;

    return max(col, 0.0);
}

void main() {
    find_shape();
    vec2 half_size = g_size * 0.5;
    vec2 p = v_px - g_center;
    float sd = merged_sd_shape(p, half_size, g_radius);
    float chord = join_chord(p, half_size, g_radius);
    float sd_fill = sd + corner_fix(p, half_size, g_radius, g_smoothing);
    float sd_edge = sd_fill + JOIN_CHORD_DEPTH * chord;
    float coverage = hard_coverage(sd_edge);
    g_light_scale = coverage > 0.0 ? hard_coverage(sd_fill + chord) / coverage : 1.0;

    float shadow = layer_shadow(p, half_size, coverage);

    float ring_reach = hard_coverage(sd_edge - RING_REACH * max(calibration_scale(), 1.0));
    if (ring_reach <= 0.0) {
        if (shadow < 0.002) {
            discard;
        }
        gl_FragColor = vec4(0.0, 0.0, 0.0, shadow * u_opacity);
        return;
    }

    vec2 n2 = shape_normal(p, half_size);
    vec3 backdrop = texture2D(u_scene, screen_uv(v_px)).rgb * (1.0 - shadow);
    float angle = radians(u_light_angle);
    vec2 nr = vec2(cos(angle) * n2.x + sin(angle) * n2.y, -sin(angle) * n2.x + cos(angle) * n2.y);
    vec3 col = backdrop;
    if (coverage > 0.0) {
        col = mix(backdrop, layer_glass(p, half_size, sd, sd_fill, n2), coverage);
    }
    if (u_inactive > 0.5) {
        col = layer_inactive_outline(col, sd_fill + chord, nr);
    } else {
        col *= 1.0 - (1.0 - u_classic) * layer_ring(sd_fill + chord, nr, backdrop);
    }
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), u_opacity);
}
