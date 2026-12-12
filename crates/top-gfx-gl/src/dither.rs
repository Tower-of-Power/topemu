// SPDX-License-Identifier: MPL-2.0
//! Native-resolution prepass. Integer colour decisions match the CPU fallback.
use glow::HasContext;
use top_gfx::{
    GfxError,
    dither::{Dither, Mode},
};
use top_shader::gl::GLImage;

const VERTEX: &str = r"#version 330 core
void main() {
    vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(p * 2.0 - 1.0, 0, 1);
}
";
const FRAGMENT: &str = r"#version 330 core
uniform sampler2D image;
uniform int mode;
uniform int panes;
uniform ivec3 pixel_steps;
uniform int row_step;
out vec4 fragment;
ivec3 read_at(int x, int y) {
    return ivec3(round(texelFetch(image, ivec2(x, y), 0).rgb * 255.0));
}
bool confirmed(int start, int y, int step, int height, ivec3 a, ivec3 b) {
    for (int i = 2; i < 6; i++) {
        if (any(notEqual(read_at(start + i * step, y), (i % 2 == 0) ? a : b))) return false;
    }
    for (int dy = -1; dy <= 1; dy += 2) {
        int other = y + dy * row_step;
        if (other < 0 || other >= height) continue;
        ivec3 r = read_at(start, other);
        if (any(notEqual(r, a)) && any(notEqual(r, b))) continue;
        ivec3 s = all(equal(r, a)) ? b : a;
        bool matches = true;
        for (int i = 1; i < 6; i++) {
            matches = matches && all(equal(read_at(start + i * step, other), (i % 2 == 0) ? r : s));
        }
        if (matches) return true;
    }
    return false;
}
void main() {
    ivec2 size = textureSize(image, 0);
    ivec2 p = ivec2(gl_FragCoord.xy);
    int width = size.x / panes;
    int begin = p.x / width * width;
    int end = begin + width;
    int step = clamp(pixel_steps[min(p.x / width, 2)], 1, width);
    ivec3 c = read_at(p.x, p.y);
    if (mode == 1) {
        c = (read_at(max(p.x - step, begin), p.y) + 2 * c
            + read_at(min(p.x + step, end - 1), p.y) + 2) / 4;
    } else if (width / step >= 6) {
        // Every six-sample window in this lane that contains this sample.
        // Earliest confirmed start wins, exactly as the CPU's rolling mask.
        for (int back = 5; back >= 0; back--) {
            int start = p.x - back * step;
            if (start < begin || start + 5 * step >= end) continue;
            ivec3 a = read_at(start, p.y);
            ivec3 b = read_at(start + step, p.y);
            if (any(notEqual(a, b)) && confirmed(start, p.y, step, size.y, a, b)) {
                c = (a + b + 1) / 2;
                break;
            }
        }
    }
    fragment = vec4(vec3(c) / 255.0, 1);
}
";

pub(crate) struct Pass {
    program: glow::Program,
    mode: glow::UniformLocation,
    panes: glow::UniformLocation,
    pixel_steps: glow::UniformLocation,
    row_step: glow::UniformLocation,
    image: GLImage,
    fbo: glow::Framebuffer,
}
impl Pass {
    /// The caller must own the current GL context.
    pub unsafe fn new(gl: &glow::Context) -> Result<Self, GfxError> {
        // SAFETY: all resources are created in the caller's current context.
        unsafe {
            let program = crate::renderer::build_program(gl, VERTEX, FRAGMENT)
                .map_err(|_| GfxError::Unsupported)?;
            let result = (|| {
                Ok(Self {
                    program,
                    mode: gl
                        .get_uniform_location(program, "mode")
                        .ok_or(GfxError::Unsupported)?,
                    panes: gl
                        .get_uniform_location(program, "panes")
                        .ok_or(GfxError::Unsupported)?,
                    pixel_steps: gl
                        .get_uniform_location(program, "pixel_steps")
                        .ok_or(GfxError::Unsupported)?,
                    row_step: gl
                        .get_uniform_location(program, "row_step")
                        .ok_or(GfxError::Unsupported)?,
                    image: GLImage::default(),
                    fbo: gl.create_framebuffer().map_err(|_| GfxError::Unsupported)?,
                })
            })();
            if result.is_err() {
                gl.delete_program(program);
            }
            result
        }
    }

    /// Resources and source must belong to the caller's current GL context.
    pub unsafe fn render(
        &mut self,
        gl: &glow::Context,
        source: glow::Texture,
        vao: glow::VertexArray,
        size: [i32; 2],
        settings: Dither,
    ) -> Result<glow::Texture, GfxError> {
        // SAFETY: the owning context is current; input and output are distinct.
        unsafe {
            crate::shader::output_image(gl, &mut self.image, size)
                .map_err(|_| GfxError::InvalidFrame)?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                self.image.handle,
                0,
            );
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                return Err(GfxError::InvalidFrame);
            }
            gl.viewport(0, 0, size[0], size[1]);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.disable(glow::FRAMEBUFFER_SRGB);
            gl.bind_vertex_array(Some(vao));
            gl.use_program(Some(self.program));
            gl.uniform_1_i32(
                Some(&self.mode),
                if settings.mode == Mode::Blend { 1 } else { 2 },
            );
            gl.uniform_1_i32(
                Some(&self.panes),
                i32::try_from(settings.panes).map_err(|_| GfxError::InvalidFrame)?,
            );
            let steps = settings
                .pixel_steps
                .map(|step| i32::try_from(step).unwrap_or(i32::MAX).max(1).min(size[0]));
            gl.uniform_3_i32(Some(&self.pixel_steps), steps[0], steps[1], steps[2]);
            gl.uniform_1_i32(
                Some(&self.row_step),
                i32::try_from(settings.row_step.max(1))
                    .unwrap_or(i32::MAX)
                    .min(size[1]),
            );
            gl.active_texture(glow::TEXTURE0);
            gl.bind_sampler(0, None);
            gl.bind_texture(glow::TEXTURE_2D, Some(source));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            if gl.get_error() != glow::NO_ERROR {
                return Err(GfxError::InvalidFrame);
            }
            self.image.handle.ok_or(GfxError::InvalidFrame)
        }
    }

    pub unsafe fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: only called after rebinding the owning context at retirement.
        unsafe {
            gl.delete_program(self.program);
            gl.delete_framebuffer(self.fbo);
            if let Some(texture) = self.image.handle.take() {
                gl.delete_texture(texture);
            }
        }
    }
}
