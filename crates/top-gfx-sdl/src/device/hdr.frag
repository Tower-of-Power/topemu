// SPDX-License-Identifier: MPL-2.0
#version 450
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 pixel;
layout(set = 2, binding = 0) uniform sampler2D picture;
layout(std140, set = 3, binding = 0) uniform Display {
    // HdrParams::shader_uniforms(), (game white, PQ flag, UI white), viewports.
    vec4 curve;
    vec4 luminance;
    vec4 srgb;
    vec4 pq;
    vec4 limits;
    vec4 rec2020[3];
    vec4 gamutFloor;
    vec4 outputMode;
    vec4 games[2];
};

vec3 decode(vec3 rgb) {
    vec3 high = pow((rgb + srgb.z) / (1.0 + srgb.z), vec3(srgb.w));
    // Keep code 255 exact even with approximate shader division and pow.
    high = mix(high, vec3(1.0), equal(rgb, vec3(1.0)));
    return mix(high, rgb / srgb.y, lessThanEqual(rgb, vec3(srgb.x)));
}

vec3 expand(vec3 light) {
    if (curve.y == 0.0) return light;
    float peak = max(light.r, max(light.g, light.b));
    float dark = 1.0 - peak;
    float base = 1.0 - limits.z * dark * dark;
    float drive = peak - luminance.w * (peak - dot(luminance.xyz, light));
    if (drive <= curve.x) return light * base;

    float t = min((drive - curve.x) / (1.0 - curve.x), 1.0);
    float highlight = t * t * t;
    float target = peak * base + curve.y * highlight;
    vec3 unit = light / peak;
    float saturation = 1.0 - min(unit.r, min(unit.g, unit.b));
    float stretch = min(limits.w * saturation * highlight, dot(gamutFloor.xyz, unit));
    return (unit + (unit - 1.0) * stretch) * target;
}

vec3 encode(vec3 light, bool game) {
    float peak = max(light.r, max(light.g, light.b));
    if (peak > curve.z) light = (light / peak) * curve.z;
    if (outputMode.y == 0.0) return light * (game ? outputMode.x : outputMode.z);

    vec3 wide = vec3(dot(rec2020[0].xyz, light),
                     dot(rec2020[1].xyz, light),
                     dot(rec2020[2].xyz, light));
    vec3 nits = wide * curve.w;
    vec3 u = pow(clamp(nits / limits.y, 0.0, 1.0), vec3(pq.x));
    vec3 signal = pow((pq.z + pq.w * u) / (1.0 + limits.x * u), vec3(pq.y));
    return mix(vec3(0.0), signal, greaterThan(nits, vec3(0.0)));
}

bool inside(vec2 p, vec4 rect) {
    return all(greaterThanEqual(p, rect.xy)) && all(lessThan(p, rect.zw));
}

void main() {
    // Test the same unfiltered texel we read, even during a drawable resize.
    ivec2 size = textureSize(picture, 0);
    ivec2 p = clamp(ivec2(uv * vec2(size)), ivec2(0), size - 1);
    vec4 sampleColor = texelFetch(picture, p, 0);
    bool game = sampleColor.a == 1.0 &&
                (inside(vec2(p), games[0]) || inside(vec2(p), games[1]));
    vec3 light = decode(sampleColor.rgb);
    if (game) light = expand(light);
    pixel = vec4(encode(light, game), 1.0);
}
