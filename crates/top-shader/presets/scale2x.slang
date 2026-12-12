#version 450
// SPDX-License-Identifier: MPL-2.0
#pragma stage vertex
layout(location = 0) in vec4 Position;
layout(location = 1) in vec2 TexCoord;
layout(location = 0) out vec2 uv;
layout(push_constant) uniform VertexData { mat4 MVP; } vertex_data;
void main() {
    gl_Position = vertex_data.MVP * Position;
    uv = TexCoord;
}

#pragma stage fragment
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 color;
layout(set = 0, binding = 1) uniform sampler2D Source;

// Apply Scale2x (https://www.scale2x.it/algorithm) by reflecting the
// neighbourhood around the output quadrant, so every quadrant shares a rule.
vec3 pixel(ivec2 position, ivec2 last) {
    return texelFetch(Source, clamp(position, ivec2(0), last), 0).rgb;
}

void main() {
    ivec2 last = textureSize(Source, 0) - 1;
    vec2 position = uv * vec2(last + 1);
    ivec2 center = ivec2(position);
    ivec2 side = ivec2(step(vec2(0.5), fract(position))) * 2 - 1;
    ivec2 horizontal = ivec2(side.x, 0);
    ivec2 vertical = ivec2(0, side.y);
    vec3 a = pixel(center + horizontal, last);
    vec3 b = pixel(center + vertical, last);
    bool round_corner = a == b
        && a != pixel(center - horizontal, last)
        && b != pixel(center - vertical, last);
    color = vec4(round_corner ? a : pixel(center, last), 1.0);
}
