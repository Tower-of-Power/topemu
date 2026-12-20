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

void main() {
    vec2 cell = uv * vec2(textureSize(Source, 0));
    vec2 footprint = fwidth(cell);
    vec2 distance_to_edge = min(fract(cell), 1.0 - fract(cell));
    vec2 interior = smoothstep(vec2(0.0), max(footprint, vec2(0.08)), distance_to_edge);
    float strength = 1.0 - smoothstep(0.3, 0.6, max(footprint.x, footprint.y));
    float brightness = mix(1.0, mix(0.72, 1.0, interior.x * interior.y), strength);
    color = vec4(texture(Source, uv).rgb * brightness, 1.0);
}
