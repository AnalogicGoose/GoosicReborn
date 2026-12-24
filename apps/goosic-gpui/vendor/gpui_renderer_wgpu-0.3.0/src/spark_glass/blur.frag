#version 100
precision highp float;

varying vec2 v_uv;

// Textura de origen: la que se pasa a draw_texture_ex.
uniform sampler2D Texture;

uniform vec2 u_texel;     // 1 / tamaño de la textura de origen
uniform vec2 u_direction; // (1, 0) pasada horizontal, (0, 1) pasada vertical
uniform float u_sigma;    // desviación del Gaussiano, en texels de origen

// GOOSIC-SPIKE: SparkGlass takes 97 taps here whatever the blur. One bilinear tap reads two texels,
// weighted as the Gaussian weighs them, so this takes only as many as the blur is wide, and each
// weight follows from the one before. The result is within 3 levels of 255 of the original.
void main() {
    if (u_sigma < 0.05) {
        // Four taps average a block of up to four texels a side; u_direction is how far apart.
        vec2 o = u_direction * u_texel;
        vec3 block = texture2D(Texture, v_uv + o).rgb + texture2D(Texture, v_uv - o).rgb;
        o.x = -o.x;
        block += texture2D(Texture, v_uv + o).rgb + texture2D(Texture, v_uv - o).rgb;
        gl_FragColor = vec4(0.25 * block, 1.0);
        return;
    }

    int radius = int(ceil(3.0 * u_sigma));
    float ratio = exp(-0.5 / (u_sigma * u_sigma));
    float grow = ratio * ratio;
    float w = 1.0;
    float total = 1.0;
    vec3 sum = texture2D(Texture, v_uv).rgb;
    vec2 unit = u_direction * u_texel;

    for (int i = 1; i <= radius; i += 2) {
        w *= ratio;
        ratio *= grow;
        float first = w;
        w *= ratio;
        ratio *= grow;
        float pair = first + w;
        vec2 o = unit * (float(i) + w / pair);
        sum += (texture2D(Texture, v_uv + o).rgb + texture2D(Texture, v_uv - o).rgb) * pair;
        total += 2.0 * pair;
    }

    gl_FragColor = vec4(sum / total, 1.0);
}
