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

// Decode at input size, before the beam pass interpolates the RGBA16F image.
void main() {
    vec3 code = texture(Source, uv).rgb;
    vec3 light = mix(pow((code + 0.055) / 1.055, vec3(2.4)),
                     code / 12.92, lessThanEqual(code, vec3(0.04045)));
    color = vec4(light, 1.0);
}
