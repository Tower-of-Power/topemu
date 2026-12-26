// SPDX-License-Identifier: MPL-2.0
#version 450
layout(location = 0) out vec2 uv;

void main() {
    // One oversized triangle. SDL's top-left texture origin maps to NDC (-1, 1).
    uv = vec2((gl_VertexIndex << 1) & 2, gl_VertexIndex & 2);
    gl_Position = vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}
