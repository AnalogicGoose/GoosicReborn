#version 100
// GOOSIC-SPIKE: the sidebar's own material, which is not Regular glass. Fitted on 2026-12-20 to
// macOS 27.3's sidebar in a focused window. It has no lens, no rim light and no sharp detail.
// What lies beneath it becomes soft colour, and where nothing but the plain page lies beneath,
// the colour of what stands beside it glows in from the edge. The Liquid Glass slider leaves it
// alone, as it does on macOS.
precision highp float;

varying vec2 v_px;

uniform sampler2D u_near; // the frame, blurred by 14.5 points
uniform sampler2D u_wide; // the frame, blurred by 60 points: the glow
uniform vec2 u_center;
uniform vec2 u_size;
uniform float u_radius;
uniform float u_scale;  // device pixels in a point
uniform float u_shadow; // 0 for a sidebar docked to the window's edge
uniform float u_dark;
uniform float u_opacity;
uniform vec4 u_page;    // the plain page, whose colour is not glow

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

// T = a.x + a.y l + a.z l^2 + chroma (b.x + b.y l), over encoded sRGB.
const vec3 DARK_A = vec3(0.1074, 0.3597, 0.0182);
const vec2 DARK_B = vec2(0.4558, 0.2953);
const vec3 LIGHT_A = vec3(0.5354, 0.5348, -0.1410);
const vec2 LIGHT_B = vec2(0.9430, -0.4916);
// How much of the glow's brightness and of its colour arrives.
const vec2 DARK_GLOW = vec2(0.531, 0.788);
const vec2 LIGHT_GLOW = vec2(0.367, 0.805);

float shape(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    float sd = shape(v_px - u_center, u_size * 0.5, u_radius);
    float coverage = clamp(0.5 - sd, 0.0, 1.0);
    float d = max(sd, 0.0) / (12.0 * u_scale);
    float shadow = u_shadow * 0.22 * exp(-d * d);
    if (coverage <= 0.0) {
        gl_FragColor = vec4(0.0, 0.0, 0.0, shadow * u_opacity);
        return;
    }

    vec2 uv = v_px / u_ndc_size;
    vec3 near = texture2D(u_near, uv).rgb;
    vec3 beside = texture2D(u_wide, uv).rgb - u_page.rgb;
    float beside_l = dot(beside, LUMA);
    vec2 strength = mix(LIGHT_GLOW, DARK_GLOW, u_dark);
    vec3 glow = strength.x * beside_l + strength.y * (beside - beside_l);
    vec3 apart = abs(near - u_page.rgb);
    float covered = smoothstep(0.02, 0.3, max(apart.r, max(apart.g, apart.b)));
    vec3 col = near + (1.0 - covered) * glow;

    vec3 a = mix(LIGHT_A, DARK_A, u_dark);
    vec2 b = mix(LIGHT_B, DARK_B, u_dark);
    float l = dot(col, LUMA);
    col = a.x + l * (a.y + a.z * l) + (col - l) * (b.x + b.y * l);
    // The shadow under the edge is black: with the glass's own colour it is a bright line around it.
    float alpha = mix(shadow, 1.0, coverage);
    gl_FragColor = vec4(clamp(col, 0.0, 1.0) * coverage / max(alpha, 1e-4), alpha * u_opacity);
}
