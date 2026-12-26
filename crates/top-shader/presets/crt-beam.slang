#version 450
// SPDX-License-Identifier: MPL-2.0
// Spatial model and headroom budget in docs/research/crt-scanlines-hdr.md.
layout(push_constant) uniform Parameters {
    mat4 MVP;
    vec4 OutputSize;
} params;

#pragma stage vertex
layout(location = 0) in vec4 Position;
layout(location = 1) in vec2 TexCoord;
layout(location = 0) out vec2 uv;

void main() {
    gl_Position = params.MVP * Position;
    uv = TexCoord;
}

#pragma stage fragment
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 color;
layout(set = 0, binding = 1) uniform sampler2D Source;

float peak(vec3 light) {
    return max(light.r, max(light.g, light.b));
}

// Signed area from the centre of a unit-radius cubic spot. The plateaus
// at ±0.5 keep the integrated energy constant as the spot widens.
float area(float x) {
    float t = clamp(x, -1.0, 1.0);
    return t * (1.0 - t * t * (1.0 - 0.5 * abs(t)));
}

vec3 beam(vec3 light, float distanceY, float height) {
    float luminance = dot(light, vec3(0.2126, 0.7152, 0.0722));
    float radius = 0.52 + 0.34 * max(sqrt(luminance), 0.9 * peak(light));
    float lo = area((distanceY - 0.5 * height) / radius);
    float hi = area((distanceY + 0.5 * height) / radius);
    return light * (max(hi - lo, 0.0) / height);
}

vec3 grille(vec3 light, vec2 visible) {
    float brightest = peak(light);
    float depth = visible.x * mix(0.14, 0.028, smoothstep(0.35, 1.0, brightest));

    // Budget for the strongest stripe in all three phases. A common
    // shoulder preserves channel ratios and does not divide by black.
    float limit = brightest * (1.0 + 2.0 * depth);
    float shoulder = 0.18 * max(visible.x, visible.y);
    float excess = limit - (1.0 - shoulder);
    if (excess > 0.0) {
        light *= (1.0 - shoulder * shoulder / (shoulder + excess)) / limit;
    }
    vec3 gain = vec3(1.0 - depth);
    gain[int(gl_FragCoord.x) % 3] += 3.0 * depth;
    return light * gain;
}

void main() {
    vec2 size = vec2(textureSize(Source, 0));
    vec2 scale = params.OutputSize.xy / size;
    vec2 visible = smoothstep(vec2(2.0), vec2(4.0), scale);
    vec3 light = texture(Source, uv).rgb;
    if (visible.y > 0.0) {
        vec2 pos = uv * size;
        // Move the bilinear tap smoothly between two horizontal centres.
        float x = pos.x - 0.5;
        float sampleX = floor(x) + 0.5 + smoothstep(0.0, 1.0, fract(x));
        float row = floor(pos.y) + 0.5;
        vec3 raster = vec3(0.0);
        for (int i = -1; i <= 1; ++i) {
            float y = row + float(i);
            vec3 drive = textureLod(Source, vec2(sampleX, y) / size, 0.0).rgb;
            raster += beam(drive, pos.y - y, 1.0 / scale.y);
        }

        vec2 offset = vec2(0.65) / size;
        vec2 other = vec2(offset.x, -offset.y);
        vec3 halo = 0.25 * (texture(Source, uv + offset).rgb
                          + texture(Source, uv - offset).rgb
                          + texture(Source, uv + other).rgb
                          + texture(Source, uv - other).rgb);
        light = mix(light, mix(raster, halo, 0.04), visible.y);
    }

    light = grille(light, visible);
    vec3 code = mix(1.055 * pow(light, vec3(1.0 / 2.4)) - 0.055,
                    12.92 * light, lessThanEqual(light, vec3(0.0031308)));
    color = vec4(code, 1.0);
}
