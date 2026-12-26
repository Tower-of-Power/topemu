// SPDX-License-Identifier: MPL-2.0
#version 450
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 pixel;
layout(set = 2, binding = 0) uniform sampler2D picture;
layout(std140, set = 3, binding = 0) uniform Display {
    // HdrParams::shader_uniforms(), then the platform white scale and PQ flag.
    vec4 curve;
    vec4 luminance;
    vec4 srgb;
    vec4 pq;
    vec4 limits;
    vec4 rec2020[3];
    vec4 outputMode;
};

vec3 decode(vec3 rgb) {
    vec3 high = pow((rgb + srgb.z) / (1.0 + srgb.z), vec3(srgb.w));
    return mix(high, rgb / srgb.y, lessThanEqual(rgb, vec3(srgb.x)));
}

vec3 expand(vec3 light, float coverage) {
    float y = dot(light, luminance.xyz);
    if (y <= curve.x || coverage <= 0.0) return light;
    float extra = curve.y * smoothstep(curve.x, 1.0, y) * coverage;
    return light + (light / max(light.r, max(light.g, light.b))) * extra;
}

vec3 encode(vec3 light) {
    float peak = max(light.r, max(light.g, light.b));
    if (peak > curve.z) light *= curve.z / peak;
    if (outputMode.y == 0.0) return light * outputMode.x;

    vec3 wide = vec3(dot(rec2020[0].xyz, light),
                     dot(rec2020[1].xyz, light),
                     dot(rec2020[2].xyz, light));
    vec3 nits = wide * curve.w;
    vec3 u = pow(clamp(nits / limits.y, 0.0, 1.0), vec3(pq.x));
    vec3 signal = pow((pq.z + pq.w * u) / (1.0 + limits.x * u), vec3(pq.y));
    return mix(vec3(0.0), signal, greaterThan(nits, vec3(0.0)));
}

void main() {
    // The opaque game writes zero alpha. Premultiplied meshes accumulate UI
    // coverage in that channel, so an opaque menu stays at SDR white.
    vec4 sampleColor = texture(picture, uv);
    vec3 light = expand(decode(sampleColor.rgb), 1.0 - sampleColor.a);
    pixel = vec4(encode(light), 1.0);
}
