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
    float source_row = uv.y * float(textureSize(Source, 0).y);
    float brightness = mix(1.0, 0.5, step(0.5, fract(source_row)));
    color = vec4(texture(Source, uv).rgb * brightness, 1.0);
}
