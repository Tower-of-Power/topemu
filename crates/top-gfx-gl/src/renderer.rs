// SPDX-License-Identifier: MPL-2.0
#[cfg(target_os = "linux")]
use crate::egl::{Context, Display, EglDevice};
use crate::{
    InitError,
    shader::{ActiveShader, Shader, output_image},
};
use glow::HasContext;
#[cfg(target_os = "linux")]
use std::rc::Rc;
use std::{
    collections::HashMap,
    ffi::{CStr, c_void},
    mem::size_of_val,
    sync::Arc,
};
use top_gfx::{
    Affinity, BackendCaps, Blend, Filter, FrameCtx, FrameParams, FrameRef, GfxBackend, GfxError,
    HwLease, ImageInfo, PixelFormat, PresentFeedback, PresentRequest, ReadTarget, Rect, Rotation,
    Sampler, ShaderChain, ShaderRuntime, SourceRef, SurfaceConfig, SurfaceEvent, SurfaceRetired,
    SyncedPresent, TexDesc, TexId, Vertex2D, Vsync, Wrap,
};

use top_shader::{Size, gl::GLImage};

const VERTEX_SHADER: &str = r"#version 330 core
layout(location = 0) in vec2 pos;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
uniform ivec2 target_size;
out vec2 texcoord;
out vec4 tint;
void main() {
    gl_Position = vec4(pos / vec2(target_size) * vec2(2, -2) + vec2(-1, 1), 0, 1);
    texcoord = uv;
    tint = color;
}
";

const FRAGMENT_SHADER: &str = r"#version 330 core
uniform sampler2D image;
uniform ivec2 target_size;
uniform uvec4 source_rect;
uniform int rotation;
in vec2 texcoord;
in vec4 tint;
out vec4 fragment;

// Sample texel centres with integer arithmetic so interpolation precision
// cannot change the chosen texel at an exact boundary.
uint point_sample(uint pixel, uint span, uint count, bool reversed) {
    uint center = 2u * pixel + 1u;
    if (span > 0x7fffffffu || center > 0xffffffffu / count) {
        float uv = (float(pixel) + 0.5) / float(span);
        return min(uint((reversed ? 1.0 - uv : uv) * float(count)), count - 1u);
    }
    uint divisor = 2u * span;
    uint product = center * count;
    uint index = product / divisor;
    return reversed ? count - index - uint(product % divisor != 0u) : index;
}

void main() {
    if (rotation < 0) {
        fragment = texture(image, texcoord) * tint;
        return;
    }
    uvec2 offset = uvec2(uint(gl_FragCoord.x), uint(target_size.y) - 1u - uint(gl_FragCoord.y))
                 - source_rect.xy;
    uvec2 span = source_rect.zw;
    if ((rotation & 1) != 0) {
        offset = offset.yx;
        span = span.yx;
    }
    uvec2 size = uvec2(textureSize(image, 0));
    uint u = point_sample(offset.x, span.x, size.x, rotation == 1 || rotation == 2);
    uint v = point_sample(offset.y, span.y, size.y, rotation == 2 || rotation == 3);
    fragment = vec4(texelFetch(image, ivec2(u, v), 0).rgb, 1);
}
";

const POINT: Sampler = Sampler {
    min: Filter::Nearest,
    mag: Filter::Nearest,
    wrap: Wrap::Clamp,
};
const QUAD_INDICES: &[u32] = &[0, 1, 2, 0, 2, 3];
type ResetStatus = unsafe extern "system" fn() -> u32;
type GetQueryObject = unsafe extern "system" fn(u32, u32, *mut u64);

struct Target {
    fbo: glow::Framebuffer,
    color: glow::Renderbuffer,
    size: [i32; 2],
}

/// SDL's pixel size determines the layout and the source framebuffer.
/// A separately measured drawable can change size before SDL catches up.
fn window_destination(
    source: [i32; 2],
    drawable: Option<[i32; 2]>,
) -> Result<[i32; 2], SurfaceEvent> {
    let destination = drawable.unwrap_or(source);
    if destination.iter().any(|&n| n <= 0) {
        return Err(SurfaceEvent::Occluded);
    }
    Ok(destination)
}

struct Texture {
    name: glow::Texture,
    size: [u32; 2],
}

/// An OpenGL 3.3 core context that the shell created on its own window
/// (ADR-0014 §5: the shell owns the window; a backend draws on what it is
/// given). The backend draws into its framebuffer object as it does off
/// screen, then copies that to the window's default framebuffer and asks
/// for a swap. The context is current on one thread at a time: the shell
/// may build a preset on another thread, where the context has no surface,
/// and hand the backend over ([`GlBackend::detach`]).
pub trait WindowContext: Send + Sync {
    /// Make the context current on this thread: with the window on the
    /// thread that presents, without a surface on any other.
    ///
    /// # Errors
    /// The window system refused.
    fn make_current(&self) -> Result<(), String>;
    /// Leave the context current on no thread, and release the thread's
    /// window-system state with it where the context is not on the window.
    ///
    /// # Errors
    /// The release could not be confirmed.
    fn release(&self) -> Result<(), String>;
    /// A GL entry point, or null.
    fn proc_address(&self, name: &CStr) -> *const c_void;
    /// Show the default framebuffer.
    ///
    /// # Errors
    /// The window system did not swap: nothing was presented.
    fn swap(&self) -> Result<(), String>;
    /// Ask that a swap wait for `interval` display refreshes; zero waits for
    /// none. Returns the interval in force afterwards, which can be another
    /// one, or `None` when the window system cannot say. The context is
    /// current with the window.
    fn set_swap_interval(&self, _interval: i32) -> Option<i32> {
        None
    }
}

/// Where a device's context comes from.
#[derive(Clone)]
enum Origin {
    #[cfg(target_os = "linux")]
    Egl(Rc<Display>),
    Window(Arc<dyn WindowContext>),
}

impl Origin {
    #[cfg_attr(target_os = "macos", allow(clippy::unnecessary_wraps))] // EGL is Linux-only.
    fn window(&self) -> Option<&Arc<dyn WindowContext>> {
        match self {
            Self::Window(window) => Some(window),
            #[cfg(target_os = "linux")]
            Self::Egl(_) => None,
        }
    }
}

/// The context a device draws with.
enum Binding {
    #[cfg(target_os = "linux")]
    Egl(Context),
    Window(Arc<dyn WindowContext>),
}

impl Binding {
    fn new(origin: &Origin) -> Result<Self, InitError> {
        match origin {
            #[cfg(target_os = "linux")]
            Origin::Egl(display) => Ok(Self::Egl(Context::new(Rc::clone(display))?)),
            Origin::Window(window) => {
                window.make_current().map_err(InitError)?;
                Ok(Self::Window(Arc::clone(window)))
            }
        }
    }

    fn make_current(&self) -> Result<(), InitError> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Egl(context) => context.make_current(),
            Self::Window(window) => window.make_current().map_err(InitError),
        }
    }

    fn timer_query(&self) -> Result<GetQueryObject, InitError> {
        // glow 0.17 selects its EXT getters if the unrelated GL 4.5
        // GetQueryBufferObjectiv is absent. Apple's 4.1 driver exports
        // the core getter, which can read availability and elapsed time.
        let proc = self.proc(c"glGetQueryObjectui64v");
        if proc.is_null() {
            return Err(InitError("OpenGL has no 64-bit timer query result".into()));
        }
        // SAFETY: this is the GL 3.3 core signature, used only with this context current.
        Ok(unsafe { std::mem::transmute::<*const c_void, GetQueryObject>(proc) })
    }

    fn proc(&self, name: &CStr) -> *const c_void {
        match self {
            #[cfg(target_os = "linux")]
            Self::Egl(context) => context.proc(name),
            Self::Window(window) => window.proc_address(name),
        }
    }
}

struct Device {
    shader: Option<ActiveShader>,
    dither: Option<Result<crate::dither::Pass, GfxError>>,
    shader_output: GLImage,
    context: Binding,
    gl: Arc<glow::Context>,
    reset_status: Option<ResetStatus>,
    get_query_object: GetQueryObject,
    lost: bool,
    renderer: String,
    max_texture: u32,
    max_target: [u32; 2],
    program: glow::Program,
    target_size: glow::UniformLocation,
    source_rect: glow::UniformLocation,
    rotation: glow::UniformLocation,
    vao: glow::VertexArray,
    vertices: glow::Buffer,
    indices: glow::Buffer,
    source: glow::Texture,
    source_size: [i32; 2],
    staging: Vec<u8>,
    target: Option<Target>,
    textures: HashMap<TexId, Texture>,
    /// Timer queries of whole frames, oldest first, and the open one.
    timers: std::collections::VecDeque<glow::Query>,
    timing: Option<glow::Query>,
    gpu_time: Option<std::time::Duration>,
}

impl Device {
    /// Time the frame on the GPU, from `begin_frame` to the end of
    /// `end_frame`. A frame `prepare` left open is closed first.
    fn start_timer(&mut self) {
        self.stop_timer();
        // SAFETY: the caller made this context current.
        unsafe {
            if let Ok(query) = self.gl.create_query() {
                self.gl.begin_query(glow::TIME_ELAPSED, query);
                self.timing = Some(query);
            }
        }
    }

    fn stop_timer(&mut self) {
        let Some(query) = self.timing.take() else {
            return;
        };
        // SAFETY: the caller made this context current; the query is active.
        unsafe {
            self.gl.end_query(glow::TIME_ELAPSED);
            self.timers.push_back(query);
            // Keep a few frames in flight; a driver that never answers
            // loses the oldest.
            if self.timers.len() > 8
                && let Some(old) = self.timers.pop_front()
            {
                self.gl.delete_query(old);
            }
        }
    }

    /// Copy the finished frame to the window's back buffer. `absent` is the
    /// error without a target.
    fn copy_to_window(
        &self,
        absent: SurfaceEvent,
        drawable: Option<[i32; 2]>,
    ) -> Result<(), SurfaceEvent> {
        let target = self.target.as_ref().ok_or(absent)?;
        let [w, h] = target.size;
        let [width, height] = window_destination(target.size, drawable)?;
        // SAFETY: The window's context is current; the target is its own
        // framebuffer object, and framebuffer 0 is the window's. Both
        // keep GL's bottom-up rows, so the copy needs no flip.
        let (complete, error) = unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
            gl.disable(glow::SCISSOR_TEST);
            let complete =
                gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            if complete {
                gl.blit_framebuffer(
                    0,
                    0,
                    w,
                    h,
                    0,
                    0,
                    width,
                    height,
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
            }
            (complete, gl.get_error())
        };
        if self.is_lost(error) {
            return Err(SurfaceEvent::DeviceLost);
        }
        if error != glow::NO_ERROR {
            return Err(SurfaceEvent::Lost);
        }
        // A measured drawable can disappear between update and blit.
        // Other window systems report an absent surface through swap.
        if drawable.is_some() && !complete {
            return Err(SurfaceEvent::Occluded);
        }
        Ok(())
    }

    /// Read finished timer queries without waiting; keep the newest time.
    fn poll_timers(&mut self) {
        // SAFETY: the caller made this context current; the queries are its own.
        unsafe {
            while let Some(&query) = self.timers.front() {
                let mut available = 0;
                (self.get_query_object)(
                    query.0.get(),
                    glow::QUERY_RESULT_AVAILABLE,
                    &raw mut available,
                );
                if available == 0 {
                    break;
                }
                let mut nanos = 0;
                (self.get_query_object)(query.0.get(), glow::QUERY_RESULT, &raw mut nanos);
                self.gpu_time = Some(std::time::Duration::from_nanos(nanos));
                self.timers.pop_front();
                self.gl.delete_query(query);
            }
        }
    }

    fn new(origin: &Origin) -> Result<Self, InitError> {
        let context = Binding::new(origin)?;
        // SAFETY: The context is current and supplies GL entry points for
        // itself. If setup fails, dropping an EGL context frees every GL
        // object created so far; a window's context is dropped by its shell.
        unsafe {
            let gl = glow::Context::from_loader_function_cstr(|name| context.proc(name));
            let version = gl.version();
            if version.is_embedded
                || (version.major, version.minor) < (3, 3)
                || gl
                    .get_parameter_i32(glow::CONTEXT_PROFILE_MASK)
                    .unsigned_abs()
                    & glow::CONTEXT_CORE_PROFILE_BIT
                    == 0
            {
                return Err(InitError(format!("GL 3.3 core required, got {version:?}")));
            }
            let get_query_object = context.timer_query()?;
            let reset_proc = if (version.major, version.minor) >= (4, 5)
                || gl.supported_extensions().contains("GL_KHR_robustness")
            {
                context.proc(c"glGetGraphicsResetStatus")
            } else if gl.supported_extensions().contains("GL_ARB_robustness") {
                context.proc(c"glGetGraphicsResetStatusARB")
            } else {
                std::ptr::null()
            };
            let reset_status = (!reset_proc.is_null())
                .then(|| std::mem::transmute::<*const c_void, ResetStatus>(reset_proc));
            let renderer = gl.get_parameter_string(glow::RENDERER);
            let max_texture = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE).unsigned_abs();
            let max_renderbuffer = gl
                .get_parameter_i32(glow::MAX_RENDERBUFFER_SIZE)
                .unsigned_abs();
            let mut viewport = [0; 2];
            gl.get_parameter_i32_slice(glow::MAX_VIEWPORT_DIMS, &mut viewport);
            let max_target = viewport.map(|dim| dim.unsigned_abs().min(max_renderbuffer));
            let program = build_program(&gl, VERTEX_SHADER, FRAGMENT_SHADER)?;
            let uniform = |name: &str| {
                gl.get_uniform_location(program, name)
                    .ok_or_else(|| InitError(format!("missing {name} uniform")))
            };
            let target_size = uniform("target_size")?;
            let source_rect = uniform("source_rect")?;
            let rotation = uniform("rotation")?;
            let vao = gl.create_vertex_array().map_err(InitError)?;
            let vertices = gl.create_buffer().map_err(InitError)?;
            let indices = gl.create_buffer().map_err(InitError)?;
            let source = gl.create_texture().map_err(InitError)?;

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            for (index, size, kind, normalized, offset) in [
                (0, 2, glow::FLOAT, false, 0),
                (1, 2, glow::FLOAT, false, 8),
                (2, 4, glow::UNSIGNED_BYTE, true, 16),
            ] {
                gl.enable_vertex_attrib_array(index);
                gl.vertex_attrib_pointer_f32(index, size, kind, normalized, 20, offset);
            }

            // Preserve encoded colour values, including alpha-zero additive colours.
            gl.disable(glow::FRAMEBUFFER_SRGB);
            gl.disable(glow::DITHER);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(source));
            set_sampler(&gl, POINT);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_SWIZZLE_A, 1);
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                return Err(InitError(format!("initialising GL state: {error:#06x}")));
            }

            Ok(Self {
                shader: None,
                dither: None,
                shader_output: GLImage::default(),
                context,
                gl: Arc::new(gl),
                reset_status,
                get_query_object,
                lost: false,
                renderer,
                max_texture,
                max_target,
                program,
                target_size,
                source_rect,
                rotation,
                vao,
                vertices,
                indices,
                source,
                source_size: [0; 2],
                staging: Vec::new(),
                target: None,
                textures: HashMap::new(),
                timers: std::collections::VecDeque::new(),
                timing: None,
                gpu_time: None,
            })
        }
    }

    fn is_lost(&self, error: u32) -> bool {
        // SAFETY: The caller has made this context current. The entry point
        // has the specified GL signature and is queried only when supported.
        self.lost
            || error == glow::CONTEXT_LOST
            || self
                .reset_status
                .is_some_and(|get| unsafe { get() != glow::NO_ERROR })
    }

    fn allocate_target(&self, size: [i32; 2]) -> Result<Target, GfxError> {
        // SAFETY: The context is current, dimensions validated, and both
        // objects are owned by this context.
        unsafe {
            let gl = &self.gl;
            let fbo = gl
                .create_framebuffer()
                .map_err(|_| GfxError::InvalidRegion)?;
            let Ok(color) = gl.create_renderbuffer() else {
                gl.delete_framebuffer(fbo);
                return Err(GfxError::InvalidRegion);
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, size[0], size[1]);
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::RENDERBUFFER,
                Some(color),
            );
            let target = Target { fbo, color, size };
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                self.delete_target(&target);
                return Err(GfxError::InvalidRegion);
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0., 0., 0., 0.);
            gl.clear(glow::COLOR_BUFFER_BIT);
            Ok(target)
        }
    }

    fn delete_target(&self, target: &Target) {
        // SAFETY: The current context owns both objects. Every drawing and
        // read-back operation explicitly binds its target before using it.
        unsafe {
            self.gl.delete_framebuffer(target.fbo);
            self.gl.delete_renderbuffer(target.color);
        }
    }

    fn target(&self, frame: &FrameCtx) -> Result<&Target, GfxError> {
        self.target
            .as_ref()
            .filter(|target| target.size.map(i32::unsigned_abs) == frame.size)
            .ok_or(GfxError::InvalidFrame)
    }

    #[allow(clippy::too_many_arguments)] // One draw call and its state.
    fn draw(
        &mut self,
        texture: glow::Texture,
        verts: &[Vertex2D],
        indices: &[u32],
        clip: Rect,
        blend: Blend,
        rotation: Option<Rotation>,
    ) -> Result<(), GfxError> {
        let target = self.target.as_ref().ok_or(GfxError::InvalidFrame)?;
        let count = i32::try_from(indices.len()).map_err(|_| GfxError::InvalidFrame)?;
        let [w, h] = target.size.map(i32::unsigned_abs);
        let x0 = clip.x.min(w);
        let y0 = clip.y.min(h);
        let x1 = clip.x.saturating_add(clip.width).min(w);
        let y1 = clip.y.saturating_add(clip.height).min(h);
        if count == 0 || x0 == x1 || y0 == y1 {
            return Ok(());
        }
        // SAFETY: The context is current, and all objects were created there.
        // Vertex2D is repr(C), its 20 bytes (four f32s and four u8s) have no
        // padding, and both byte slices borrow the original live arrays.
        unsafe {
            let vertices = std::slice::from_raw_parts(verts.as_ptr().cast(), size_of_val(verts));
            let elements =
                std::slice::from_raw_parts(indices.as_ptr().cast(), size_of_val(indices));
            let gl = &self.gl;
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.fbo));
            gl.viewport(0, 0, target.size[0], target.size[1]);
            gl.enable(glow::SCISSOR_TEST);
            let [x, y, width, height] =
                [x0, h - y1, x1 - x0, y1 - y0].map(|n| i32::try_from(n).unwrap());
            gl.scissor(x, y, width, height);
            if rotation.is_some() {
                gl.disable(glow::BLEND);
            } else {
                gl.enable(glow::BLEND);
                match blend {
                    Blend::Premultiplied => {
                        gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                    }
                    Blend::Multiply => gl.blend_func_separate(
                        glow::DST_COLOR,
                        glow::ONE_MINUS_SRC_ALPHA,
                        glow::ZERO,
                        glow::ONE,
                    ),
                }
            }
            gl.use_program(Some(self.program));
            gl.uniform_2_i32(Some(&self.target_size), target.size[0], target.size[1]);
            gl.uniform_1_i32(Some(&self.rotation), rotation.map_or(-1, |r| r as i32));
            if rotation.is_some() {
                gl.uniform_4_u32(
                    Some(&self.source_rect),
                    clip.x,
                    clip.y,
                    clip.width,
                    clip.height,
                );
            }
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vertices));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, vertices, glow::STREAM_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, elements, glow::STREAM_DRAW);
            // A failed buffer allocation can leave an older, smaller buffer
            // in place. Do not issue an indexed draw in that case.
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                self.lost = self.is_lost(error);
                return Err(GfxError::InvalidFrame);
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.draw_elements(glow::TRIANGLES, count, glow::UNSIGNED_INT, 0);
        }
        Ok(())
    }

    fn filter_source(
        &mut self,
        shader: &mut Shader,
        src: FrameRef<'_>,
        dst: Rect,
        rotation: Rotation,
    ) -> Option<glow::Texture> {
        let mut size = [dst.width, dst.height];
        if matches!(rotation, Rotation::R90 | Rotation::R270) {
            size.swap(0, 1);
        }
        if let Some(scale) = shader.preset.scale() {
            size = [src.width, src.height].map(|n| n.saturating_mul(scale));
        }
        let Some(size) = dimensions(size, [self.max_texture; 2]) else {
            shader.report("the shader output is larger than the device supports");
            return None;
        };

        // SAFETY: with_device made the owning context current and all the
        // images and the chain belong to it.
        unsafe {
            let gl = &self.gl;
            if self
                .shader
                .as_ref()
                .is_none_or(|active| active.preset != shader.preset)
            {
                self.shader = Some(ActiveShader::new(gl, shader.preset.clone()));
            }
            let active = self.shader.as_mut().unwrap();
            if active.failure().is_none() {
                // librashader uses mipmap-capable samplers even for a
                // single-level input. Advertise the actual level range.
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.source));
                let last_level = if active.mipmap_input {
                    i32::try_from(src.width.max(src.height).ilog2()).unwrap()
                } else {
                    0
                };
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, last_level);
                match output_image(gl, &mut self.shader_output, size) {
                    Ok(()) => active.render(
                        GLImage {
                            handle: Some(self.source),
                            format: glow::RGBA8,
                            size: Size {
                                width: src.width,
                                height: src.height,
                            },
                        },
                        &self.shader_output,
                    ),
                    Err(error) => active.reject(error),
                }
            }

            // Restore the texture unit and encoded colour path used by UI and
            // the direct blit, including when chain creation or drawing failed.
            gl.active_texture(glow::TEXTURE0);
            gl.bind_sampler(0, None);
            gl.disable(glow::FRAMEBUFFER_SRGB);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                self.lost = self.is_lost(error);
                self.shader
                    .as_mut()
                    .unwrap()
                    .reject(format!("OpenGL error {error:#06x}"));
                // A failed pass can set multiple error flags. Clear them
                // before trying the direct blit on a live context.
                if !self.lost {
                    loop {
                        let error = gl.get_error();
                        self.lost = self.is_lost(error);
                        if self.lost || error == glow::NO_ERROR {
                            break;
                        }
                    }
                }
            }
        }

        if let Some(error) = self.shader.as_ref().and_then(ActiveShader::failure) {
            shader.report(error);
            None
        } else {
            shader.drew();
            self.shader_output.handle
        }
    }

    /// Optional enhancement failures never break source presentation or a preset.
    fn dither_source(&mut self, settings: top_gfx::dither::Dither) -> glow::Texture {
        if settings.mode == top_gfx::dither::Mode::Off
            || !settings.fits(self.source_size[0].unsigned_abs())
        {
            return self.source;
        }
        // SAFETY: with_device bound the owning context.
        let pass = self
            .dither
            .get_or_insert_with(|| unsafe { crate::dither::Pass::new(&self.gl) });
        let Ok(pass) = pass else {
            return self.source;
        };
        // SAFETY: source, VAO and pass belong to this current context.
        match unsafe { pass.render(&self.gl, self.source, self.vao, self.source_size, settings) } {
            Ok(texture) => texture,
            Err(error) => {
                if let Some(Ok(mut pass)) = self.dither.take() {
                    // SAFETY: the same owning context is still current.
                    unsafe {
                        pass.destroy(&self.gl);
                    }
                }
                self.dither = Some(Err(error));
                self.source
            }
        }
    }

    fn upload_source(&mut self, src: FrameRef<'_>) -> Result<(), GfxError> {
        let size = dimensions([src.width, src.height], [self.max_texture; 2])
            .ok_or(GfxError::InvalidFrame)?;
        let (format, kind, bpp) = match src.format {
            PixelFormat::Rgb1555 => (glow::BGRA, glow::UNSIGNED_SHORT_1_5_5_5_REV, 2),
            PixelFormat::Rgb565 => (glow::RGB, glow::UNSIGNED_SHORT_5_6_5, 2),
            PixelFormat::Xrgb8888 => (glow::BGRA, glow::UNSIGNED_INT_8_8_8_8_REV, 4),
        };
        let row = (src.width as usize)
            .checked_mul(bpp)
            .ok_or(GfxError::InvalidFrame)?;
        let pitch = src.pitch as usize;
        let length = (src.height as usize - 1)
            .checked_mul(pitch)
            .and_then(|n| n.checked_add(row))
            .ok_or(GfxError::InvalidFrame)?;
        if pitch < row || length > src.pixels.len() {
            return Err(GfxError::InvalidFrame);
        }
        let (unpack_row, bytes) = if pitch % bpp == 0 && i32::try_from(pitch / bpp).is_ok() {
            (i32::try_from(pitch / bpp).unwrap(), &src.pixels[..length])
        } else {
            // GL_UNPACK_ROW_LENGTH is in pixels. Repack a non-pixel-aligned pitch.
            self.staging.clear();
            self.staging
                .try_reserve(
                    row.checked_mul(src.height as usize)
                        .ok_or(GfxError::InvalidFrame)?,
                )
                .map_err(|_| GfxError::InvalidFrame)?;
            for data in src.pixels[..length].chunks(pitch) {
                self.staging.extend_from_slice(&data[..row]);
            }
            (0, self.staging.as_slice())
        };
        let data = glow::PixelUnpackData::Slice(Some(bytes));
        // SAFETY: We validated size and the complete row layout, including
        // the final active row. No pixel-unpack buffer is bound.
        unsafe {
            let gl = &self.gl;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.source));
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, unpack_row);
            if self.source_size == size {
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    size[0],
                    size[1],
                    format,
                    kind,
                    data,
                );
            } else {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    rgba8(),
                    size[0],
                    size[1],
                    0,
                    format,
                    kind,
                    data,
                );
            }
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            // Commit the size only after allocation/upload succeeded.
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                self.lost = self.is_lost(error);
                return Err(GfxError::InvalidFrame);
            }
        }
        self.source_size = size;
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Some(Ok(mut pass)) = self.dither.take()
            && self.context.make_current().is_ok()
        {
            // SAFETY: retirement rebound the owning context.
            unsafe {
                pass.destroy(&self.gl);
            }
        }
        if let Some(chain) = self.shader.take() {
            if self.context.make_current().is_ok() {
                drop(chain);
            } else {
                // librashader's destructor calls GL. When EGL cannot bind
                // this context, deleting names could affect another device.
                // Destroying the EGL context still releases its GPU storage.
                std::mem::forget(chain);
            }
        }
    }
}

pub(crate) unsafe fn build_program(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, InitError> {
    // SAFETY: The caller owns the current context. Only freshly created GL
    // names are used, and the context cleans them up if compilation fails.
    unsafe {
        let program = gl.create_program().map_err(InitError)?;
        let result = (|| {
            for (stage, source) in [
                (glow::VERTEX_SHADER, vertex),
                (glow::FRAGMENT_SHADER, fragment),
            ] {
                let shader = gl.create_shader(stage).map_err(InitError)?;
                gl.shader_source(shader, source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    let error = InitError(gl.get_shader_info_log(shader));
                    gl.delete_shader(shader);
                    return Err(error);
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(InitError(gl.get_program_info_log(program)));
            }
            Ok(program)
        })();
        if result.is_err() {
            gl.delete_program(program);
        }
        result
    }
}

unsafe fn set_sampler(gl: &glow::Context, sampler: Sampler) {
    let filter = |f| match f {
        Filter::Nearest => glow::NEAREST,
        Filter::Linear => glow::LINEAR,
    };
    let wrap = match sampler.wrap {
        Wrap::Clamp => glow::CLAMP_TO_EDGE,
        Wrap::Repeat => glow::REPEAT,
        Wrap::Mirror => glow::MIRRORED_REPEAT,
    };
    // SAFETY: The caller has a current context and a bound 2D texture.
    unsafe {
        for (name, value) in [
            (glow::TEXTURE_MIN_FILTER, filter(sampler.min)),
            (glow::TEXTURE_MAG_FILTER, filter(sampler.mag)),
            (glow::TEXTURE_WRAP_S, wrap),
            (glow::TEXTURE_WRAP_T, wrap),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, i32::try_from(value).unwrap());
        }
    }
}

fn dimensions(size: [u32; 2], caps: [u32; 2]) -> Option<[i32; 2]> {
    let [w, h] = size;
    (w > 0 && h > 0 && w <= caps[0] && h <= caps[1])
        .then(|| [i32::try_from(w).unwrap(), i32::try_from(h).unwrap()])
}

fn rgba8() -> i32 {
    i32::try_from(glow::RGBA8).unwrap()
}

#[allow(clippy::cast_precision_loss)]
fn f32_dim(n: u32) -> f32 {
    n as f32
}

/// Owns a thread-bound context and a GL framebuffer object. Off screen the
/// context is a private EGL one with no window surface; on a window
/// ([`GlBackend::on_window`]) it is the shell's, and a frame ends with a
/// copy to the window and a swap.
pub struct GlBackend {
    origin: Origin,
    device: Option<Device>,
    surface_event: SurfaceEvent,
    next_id: u64,
    swap_error: Option<String>,
    drawable_size: Option<[i32; 2]>,
    /// Refreshes per picture that the shell asked for; zero is none.
    vsync_request: u32,
    /// What serves that request: the swap interval, and the swaps per
    /// picture. `None` when it was refused.
    vsync: Option<(i32, u32)>,
    /// The window's swap interval, if known.
    active_interval: Option<i32>,
    /// The swap plan of the last presentation, if it was synchronized.
    synced: Option<SyncedPresent>,
}

impl GlBackend {
    /// Creates a surfaceless context on the selected EGL platform.
    ///
    /// # Errors
    /// EGL or GL setup fails, or the requested render node is unavailable.
    #[cfg(target_os = "linux")]
    pub fn new(device: &EglDevice) -> Result<Self, InitError> {
        let origin = Origin::Egl(Display::new(device)?);
        Ok(Self {
            device: Some(Device::new(&origin)?),
            origin,
            surface_event: SurfaceEvent::Lost,
            next_id: 0,
            swap_error: None,
            drawable_size: None,
            vsync_request: 0,
            vsync: None,
            active_interval: None,
            synced: None,
        })
    }

    /// Draws on the shell's window through its current GL 3.3 core
    /// context, and presents with its swap.
    ///
    /// # Errors
    /// The context is not GL 3.3 core, or setup fails.
    pub fn on_window(window: Arc<dyn WindowContext>) -> Result<Self, InitError> {
        let origin = Origin::Window(window);
        Ok(Self {
            device: Some(Device::new(&origin)?),
            origin,
            surface_event: SurfaceEvent::Lost,
            next_id: 0,
            swap_error: None,
            drawable_size: None,
            vsync_request: 0,
            vsync: None,
            active_interval: None,
            synced: None,
        })
    }

    /// Set the window's backing pixels for the next presentation only.
    /// Cocoa measures these independently. Leave this unset on SDL/EGL
    /// windows where the configured surface already gives the blit size.
    /// An empty drawable still accepts composition and UI texture updates,
    /// but ends the frame with [`SurfaceEvent::Occluded`] before swapping.
    pub fn set_drawable_size(&mut self, size: [i32; 2]) {
        self.drawable_size = Some(size);
    }

    /// Why the last window swap failed, once.
    pub fn take_swap_error(&mut self) -> Option<String> {
        self.swap_error.take()
    }

    /// Select how many refreshes a synchronized picture stays on the window,
    /// zero for none, and tell whether the window can do it. Where only
    /// interval one is granted, the same picture is swapped once for each
    /// refresh.
    pub fn prepare_vsync(&mut self, interval: u32) -> bool {
        if self.vsync_request != interval {
            self.vsync_request = interval;
            self.vsync = self.negotiate_vsync(interval);
        }
        self.vsync.is_some()
    }

    fn negotiate_vsync(&mut self, interval: u32) -> Option<(i32, u32)> {
        let wanted = i32::try_from(interval).ok().filter(|&n| n > 0)?;
        let window = Arc::clone(self.origin.window()?);
        // The interval belongs to the context that is current.
        self.activate().ok()?;
        self.active_interval = window.set_swap_interval(wanted);
        if self.active_interval == Some(wanted) {
            return Some((wanted, 1));
        }
        if self.active_interval != Some(1) {
            self.active_interval = window.set_swap_interval(1);
        }
        if self.active_interval == Some(1) {
            return Some((1, interval));
        }
        self.active_interval = window.set_swap_interval(0);
        None
    }

    /// Build `chain` for `source` at `size` without presenting: the preset
    /// compiles here, so that the first presented frame does not. The
    /// framebuffer object is drawn; the window is not touched.
    ///
    /// # Errors
    /// The device is lost, or the draw fails. A preset that fails to build
    /// is not an error: `chain` reports it, as it would in a draw.
    pub fn prepare(
        &mut self,
        chain: &mut Shader,
        source: FrameRef<'_>,
        size: [u32; 2],
    ) -> Result<(), GfxError> {
        self.configure_surface(&SurfaceConfig { size })?;
        let mut frame = self.begin_frame().map_err(|_| GfxError::InvalidFrame)?;
        let dst = Rect {
            x: 0,
            y: 0,
            width: size[0],
            height: size[1],
        };
        let result = self.draw_source(
            &mut frame,
            SourceRef::Software(source),
            dst,
            Some(chain),
            &FrameParams::default(),
        );
        // Wait for the build here, on the thread that prepares.
        if let Some(device) = &self.device {
            // SAFETY: draw_source left the context current on this thread.
            unsafe { device.gl.finish() };
        }
        result
    }

    /// The GPU time of a recent whole frame: the game through its preset,
    /// the UI, and the copy to the window. A synchronized frame leaves the
    /// copy out, because the window's next buffer can come only with a
    /// refresh, and that wait is not the preset's cost. Measured with GL timer queries
    /// and read without waiting. A busy CPU does not lengthen it on a GPU,
    /// which lets a shell tell a slow GPU from a busy host; on a software
    /// renderer the CPU is the GPU, and it counts.
    pub fn frame_gpu_time(&mut self) -> Option<std::time::Duration> {
        let device = self.activate().ok()?;
        device.poll_timers();
        device.gpu_time.take()
    }

    /// Leave the context current on no thread and wrap the backend so that
    /// another thread can take it ([`Detached::attach`]). Only a backend on
    /// a window detaches: an EGL backend is bound to its thread.
    ///
    /// # Errors
    /// Returns the backend unchanged if it is not on a window.
    pub fn detach(self) -> Result<Detached, Box<Self>> {
        let Some(window) = self.origin.window() else {
            return Err(Box::new(self));
        };
        // The thread that detaches confirms the release itself, if it must.
        let _ = window.release();
        Ok(Detached(self))
    }

    /// The current device's `GL_RENDERER`, absent after device loss.
    #[must_use]
    pub fn renderer(&self) -> Option<&str> {
        self.device.as_ref().map(|d| d.renderer.as_str())
    }

    fn lose_device(&mut self) {
        // Destroying the context releases all its names, including the FBO.
        self.device = None;
        self.surface_event = SurfaceEvent::DeviceLost;
        self.vsync_request = 0;
        self.vsync = None;
        self.active_interval = None;
        self.synced = None;
    }

    fn activate(&mut self) -> Result<&mut Device, SurfaceEvent> {
        let Some(device) = &self.device else {
            return Err(SurfaceEvent::DeviceLost);
        };
        if device.context.make_current().is_err() || device.is_lost(glow::NO_ERROR) {
            self.lose_device();
            return Err(SurfaceEvent::DeviceLost);
        }
        Ok(self.device.as_mut().unwrap())
    }

    fn with_device<T>(
        &mut self,
        op: impl FnOnce(&mut Device) -> Result<T, GfxError>,
    ) -> Result<T, GfxError> {
        let device = self.activate().map_err(|_| GfxError::InvalidFrame)?;
        let result = op(device);
        // SAFETY: activate made the private context current.
        let error = unsafe { device.gl.get_error() };
        if device.is_lost(error) {
            self.lose_device();
            return Err(GfxError::InvalidFrame);
        }
        if error == glow::NO_ERROR {
            result
        } else {
            Err(GfxError::InvalidFrame)
        }
    }
}

/// A window backend whose context is current on no thread, on its way to
/// the thread that will draw with it.
pub struct Detached(GlBackend);

// SAFETY: a window backend shares nothing outside itself: its context
// handle is the `Send + Sync` `WindowContext`, its GL names are plain
// integers, and every reference count it holds (the context's `Arc`, the
// preset chain's own) belongs to it alone. `detach` released the context,
// so no thread has it current while the value moves.
unsafe impl Send for Detached {}

impl Detached {
    /// Make the context current on this thread and take the backend back.
    ///
    /// # Errors
    /// The window system refused; the backend is dropped.
    pub fn attach(self) -> Result<GlBackend, InitError> {
        if let Some(window) = self.0.origin.window() {
            window.make_current().map_err(InitError)?;
        }
        Ok(self.0)
    }
}

impl ShaderRuntime for GlBackend {
    fn create_chain(&mut self, path: &std::path::Path) -> Box<dyn ShaderChain> {
        Box::new(Shader::new(top_shader::Preset::File(path.into())))
    }
}

impl GfxBackend for GlBackend {
    fn synced_present(&self) -> Option<SyncedPresent> {
        self.synced
    }

    fn caps(&self) -> BackendCaps {
        let window = matches!(self.origin, Origin::Window(_));
        BackendCaps {
            // A window's swaps belong to the thread that owns the window.
            affinity: if window {
                Affinity::Main
            } else {
                Affinity::Free
            },
            present: window,
            ui: true,
            shaders: true,
            // Whether the window grants an interval is asked when one is
            // wanted (`prepare_vsync`).
            vsync: if window {
                &[Vsync::Off, Vsync::On]
            } else {
                &[]
            },
            vrr: false,
            tearing: false,
            low_latency_swap: false,
            gpu_sync: false,
            timing: false,
            hdr: false,
        }
    }

    fn shader_runtime(&mut self) -> Option<&mut dyn ShaderRuntime> {
        Some(self)
    }

    fn configure_surface(&mut self, cfg: &SurfaceConfig) -> Result<(), GfxError> {
        if self.device.is_none() {
            self.device = Some(Device::new(&self.origin).map_err(|_| GfxError::InvalidFrame)?);
        }
        let empty = cfg.size.contains(&0);
        self.with_device(|device| {
            let target = if empty {
                None
            } else {
                let size =
                    dimensions(cfg.size, device.max_target).ok_or(GfxError::InvalidRegion)?;
                if device.target.as_ref().is_some_and(|t| t.size == size) {
                    return Ok(());
                }
                Some(device.allocate_target(size)?)
            };
            if let Some(old) = std::mem::replace(&mut device.target, target) {
                device.delete_target(&old);
            }
            Ok(())
        })?;
        self.surface_event = if empty {
            SurfaceEvent::Occluded
        } else {
            SurfaceEvent::Lost
        };
        Ok(())
    }

    fn retire_surface(&mut self) -> SurfaceRetired {
        if let Ok(device) = self.activate() {
            if let Some(target) = device.target.take() {
                device.delete_target(&target);
            }
            self.surface_event = SurfaceEvent::Lost;
        }
        SurfaceRetired
    }

    fn tex_create(&mut self, desc: &TexDesc) -> Result<TexId, GfxError> {
        let id = TexId(self.next_id.checked_add(1).ok_or(GfxError::InvalidRegion)?);
        self.with_device(|device| {
            let [w, h] =
                dimensions(desc.size, [device.max_texture; 2]).ok_or(GfxError::InvalidRegion)?;
            let length = rgba_len(desc.size)?;
            let mut zeroes = Vec::new();
            zeroes
                .try_reserve_exact(length)
                .map_err(|_| GfxError::InvalidRegion)?;
            zeroes.resize(length, 0);
            // SAFETY: The context is current, dimensions validated, and
            // zeroes holds all bytes required by the upload.
            unsafe {
                let gl = &device.gl;
                let name = gl.create_texture().map_err(|_| GfxError::InvalidRegion)?;
                gl.bind_texture(glow::TEXTURE_2D, Some(name));
                set_sampler(gl, desc.sampler);
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    rgba8(),
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&zeroes)),
                );
                device.textures.insert(
                    id,
                    Texture {
                        name,
                        size: desc.size,
                    },
                );
            }
            Ok(())
        })
        .inspect_err(|_| self.tex_free(id))?;
        self.next_id = id.0;
        Ok(id)
    }

    fn tex_update(
        &mut self,
        id: TexId,
        region: Rect,
        pixels: &[[u8; 4]],
        sampler: Sampler,
    ) -> Result<(), GfxError> {
        self.with_device(|device| {
            let texture = device.textures.get(&id).ok_or(GfxError::UnknownTexture)?;
            let [tex_width, tex_height] = texture.size;
            if region.x > tex_width
                || region.y > tex_height
                || region.width > tex_width - region.x
                || region.height > tex_height - region.y
                || u64::from(region.width) * u64::from(region.height) != pixels.len() as u64
            {
                return Err(GfxError::InvalidRegion);
            }
            // SAFETY: The context and texture are live. Bounds and the
            // byte count for the tightly packed upload have been checked.
            unsafe {
                let gl = &device.gl;
                gl.bind_texture(glow::TEXTURE_2D, Some(texture.name));
                if !pixels.is_empty() {
                    let [x, y, w, h] = [region.x, region.y, region.width, region.height]
                        .map(|n| i32::try_from(n).unwrap());
                    gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        x,
                        y,
                        w,
                        h,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(pixels.as_flattened())),
                    );
                }
                set_sampler(gl, sampler);
            }
            Ok(())
        })
    }

    fn tex_free(&mut self, id: TexId) {
        if let Ok(device) = self.activate() {
            if let Some(tex) = device.textures.remove(&id) {
                // SAFETY: The current context owns the texture.
                unsafe { device.gl.delete_texture(tex.name) };
            }
        }
    }

    fn hw_release(&mut self, _: HwLease) {}

    fn begin_frame(&mut self) -> Result<FrameCtx, SurfaceEvent> {
        let absent = self.surface_event;
        let device = self.activate()?;
        device.target.as_ref().ok_or(absent)?;
        device.start_timer();
        let target = device.target.as_ref().ok_or(absent)?;
        // SAFETY: This target belongs to the current context.
        let error = unsafe {
            let gl = &device.gl;
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.fbo));
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0., 0., 0., 1.);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.get_error()
        };
        if device.is_lost(error) {
            self.lose_device();
            return Err(SurfaceEvent::DeviceLost);
        }
        if error != glow::NO_ERROR {
            return Err(SurfaceEvent::Lost);
        }
        Ok(FrameCtx {
            size: target.size.map(i32::unsigned_abs),
        })
    }

    fn draw_source(
        &mut self,
        frame: &mut FrameCtx,
        src: SourceRef<'_>,
        dst: Rect,
        chain: Option<&mut dyn ShaderChain>,
        params: &FrameParams,
    ) -> Result<(), GfxError> {
        let SourceRef::Software(src) = src else {
            return Err(GfxError::Unsupported);
        };
        let shader = chain
            .map(|chain| {
                chain
                    .as_any_mut()
                    .downcast_mut::<Shader>()
                    .ok_or(GfxError::Unsupported)
            })
            .transpose()?;
        self.with_device(|device| {
            device.target(frame)?;
            device.upload_source(src)?;
            let original = device.source;
            device.source = device.dither_source(params.dither);
            let [w, h] = frame.size;
            let [x, y, right, bottom] = [
                dst.x.min(w),
                dst.y.min(h),
                dst.x.saturating_add(dst.width).min(w),
                dst.y.saturating_add(dst.height).min(h),
            ]
            .map(f32_dim);
            let verts = [[x, y], [right, y], [right, bottom], [x, bottom]].map(|pos| Vertex2D {
                pos,
                uv: [0.; 2],
                color: [255; 4],
            });
            let texture = if let Some(shader) = shader.filter(|_| right > x && bottom > y) {
                device
                    .filter_source(shader, src, dst, params.rotation)
                    .unwrap_or(device.source)
            } else {
                device.shader = None;
                device.source
            };
            if device.lost {
                device.source = original;
                return Err(GfxError::InvalidFrame);
            }
            let result = device.draw(
                texture,
                &verts,
                QUAD_INDICES,
                dst,
                Blend::Premultiplied,
                Some(params.rotation),
            );
            device.source = original;
            result
        })
    }

    fn draw_mesh(
        &mut self,
        frame: &mut FrameCtx,
        id: TexId,
        verts: &[Vertex2D],
        indices: &[u32],
        clip: Rect,
        blend: Blend,
    ) -> Result<(), GfxError> {
        if indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= verts.len()) {
            return Err(GfxError::InvalidFrame);
        }
        self.with_device(|device| {
            let texture = device.textures.get(&id).ok_or(GfxError::UnknownTexture)?;
            device.target(frame)?;
            device.draw(texture.name, verts, indices, clip, blend, None)
        })
    }

    fn end_frame(
        &mut self,
        frame: FrameCtx,
        request: PresentRequest,
    ) -> Result<PresentFeedback, SurfaceEvent> {
        let absent = self.surface_event;
        // Said again only by a presentation that ends synchronized.
        self.synced = None;
        let drawable = self.drawable_size.take();
        let synchronized = self.vsync.filter(|_| request.vsync == Vsync::On);
        let (interval, swaps) = synchronized.unwrap_or((0, 1));
        let device = self.activate()?;
        if device.target.is_none() {
            return Err(absent);
        }
        device.target(&frame).map_err(|_| SurfaceEvent::Outdated)?;
        let window = match &device.context {
            Binding::Window(window) => Some(Arc::clone(window)),
            #[cfg(target_os = "linux")]
            Binding::Egl(_) => None,
        };
        if let Some(window) = window {
            let device = self.device.as_mut().ok_or(SurfaceEvent::DeviceLost)?;
            if self.active_interval != Some(interval) {
                // One that is refused here still shows the picture. The
                // runtime notices swaps that do not wait, and goes back to
                // its timer.
                self.active_interval = window.set_swap_interval(interval);
            }
            if synchronized.is_some() {
                device.stop_timer();
            }
            // The back buffer is undefined after a swap, so each one gets
            // its own copy.
            for _ in 0..swaps {
                if let Err(error) = device.copy_to_window(absent, drawable) {
                    device.stop_timer();
                    if error == SurfaceEvent::DeviceLost {
                        self.lose_device();
                    }
                    return Err(error);
                }
                device.stop_timer();
                // A swap that fails presents nothing (review of reference 337).
                if let Err(error) = window.swap() {
                    self.swap_error = Some(error);
                    return Err(SurfaceEvent::Lost);
                }
            }
            // The plan alone, and only with its interval in force: a swap's
            // return is not a scanout time. A shell validates a cadence
            // from the plan before it estimates anything
            // (`top_gfx::refresh`).
            let in_force = self.active_interval;
            self.synced = synchronized
                .filter(|&(interval, _)| in_force == Some(interval))
                .and_then(|(interval, swaps)| {
                    let interval = u32::try_from(interval).ok()?;
                    Some(SyncedPresent { interval, swaps })
                });
        } else {
            device.stop_timer();
        }
        Ok(PresentFeedback::default())
    }

    fn read_back(&mut self, target: ReadTarget<'_>, out: &mut [u8]) -> Result<ImageInfo, GfxError> {
        if !matches!(target, ReadTarget::Composed) {
            return Err(GfxError::Unsupported);
        }
        self.with_device(|device| {
            let target = device.target.as_ref().ok_or(GfxError::InvalidFrame)?;
            let [w, h] = target.size;
            let size = target.size.map(i32::unsigned_abs);
            let data = out
                .get_mut(..rgba_len(size)?)
                .ok_or(GfxError::InvalidRegion)?;
            // SAFETY: The target belongs to the current context. data holds
            // the entire tightly packed result, and no pack buffer is bound.
            unsafe {
                let gl = &device.gl;
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target.fbo));
                gl.read_pixels(
                    0,
                    0,
                    w,
                    h,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::Slice(Some(data)),
                );
            }
            let row = size[0] as usize * 4;
            for y in 0..size[1] as usize / 2 {
                let (top, bottom) = data.split_at_mut((size[1] as usize - 1 - y) * row);
                top[y * row..(y + 1) * row].swap_with_slice(&mut bottom[..row]);
            }
            Ok(ImageInfo { size })
        })
    }
}

fn rgba_len(size: [u32; 2]) -> Result<usize, GfxError> {
    (size[0] as usize)
        .checked_mul(size[1] as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(GfxError::InvalidRegion)
}

#[cfg(all(test, target_os = "linux"))]
impl GlBackend {
    pub(crate) fn gl_version(&self) -> String {
        let device = self.device.as_ref().unwrap();
        device.context.make_current().unwrap();
        // SAFETY: The private context is current.
        unsafe { device.gl.get_parameter_string(glow::VERSION) }
    }

    pub(crate) fn refuse_dither(&mut self) {
        self.device.as_mut().unwrap().dither = Some(Err(GfxError::Unsupported));
    }

    pub(crate) fn inject_reset(&mut self) {
        unsafe extern "system" fn reset() -> u32 {
            glow::UNKNOWN_CONTEXT_RESET
        }
        self.device.as_mut().unwrap().reset_status = Some(reset);
    }

    /// Deletes the shader output texture but keeps its name and size, so the
    /// next pass draws into a dead texture and fails at draw time.
    pub(crate) fn break_shader_output(&mut self) {
        let device = self.device.as_mut().unwrap();
        device.context.make_current().unwrap();
        // SAFETY: The private context is current and owns the texture.
        unsafe {
            device
                .gl
                .delete_texture(device.shader_output.handle.unwrap());
        }
    }
}

#[test]
fn window_blit_covers_the_drawable_across_scale_and_space_changes() {
    let sdl = [1440, 900];
    assert_eq!(window_destination(sdl, None), Ok(sdl));
    for pixels in [sdl, [2880, 1800], [720, 450], [2560, 1440]] {
        assert_eq!(window_destination(sdl, Some(pixels)), Ok(pixels));
    }
    for empty in [[0, 900], [1440, 0], [0, 0]] {
        assert_eq!(
            window_destination(sdl, Some(empty)),
            Err(SurfaceEvent::Occluded)
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod window_tests {
    use super::{Context, Display, GlBackend, WindowContext};
    use crate::{BuiltIn, EglDevice, Preset, Shader};
    use std::{
        ffi::{CStr, c_void},
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering},
        },
    };
    use top_gfx::{
        FrameParams, FrameRef, GfxBackend, PixelFormat, PresentRequest, Ratio, Rect, SourceRef,
        SurfaceConfig, SurfaceEvent, SyncedPresent, Vsync,
    };

    /// A window context made of the crate's own surfaceless EGL context:
    /// framebuffer 0 is incomplete, so the copy is a no-op, and a swap is
    /// counted or refused on demand.
    struct Fake {
        context: Context,
        swaps: AtomicU32,
        refuse: AtomicBool,
        /// The largest swap interval it grants. Negative: it cannot say.
        most: AtomicI32,
        interval: AtomicI32,
    }
    // SAFETY: test-only; one thread uses it.
    unsafe impl Send for Fake {}
    // SAFETY: as above.
    unsafe impl Sync for Fake {}
    impl WindowContext for Fake {
        fn make_current(&self) -> Result<(), String> {
            self.context
                .make_current()
                .map_err(|error| error.to_string())
        }
        fn release(&self) -> Result<(), String> {
            Ok(())
        }
        fn proc_address(&self, name: &CStr) -> *const c_void {
            self.context.proc(name)
        }
        fn swap(&self) -> Result<(), String> {
            if self.refuse.load(Ordering::Relaxed) {
                Err("The specified window has not been made current".into())
            } else {
                self.swaps.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }
        fn set_swap_interval(&self, interval: i32) -> Option<i32> {
            let granted = interval.min(self.most.load(Ordering::Relaxed));
            if granted < 0 {
                return None;
            }
            self.interval.store(granted, Ordering::Relaxed);
            Some(granted)
        }
    }

    fn fake() -> Option<Arc<Fake>> {
        let display = Display::new(&EglDevice::Surfaceless).ok()?;
        Some(Arc::new(Fake {
            context: Context::new(display).ok()?,
            swaps: AtomicU32::new(0),
            refuse: AtomicBool::new(false),
            most: AtomicI32::new(4),
            interval: AtomicI32::new(0),
        }))
    }

    fn frame(backend: &mut GlBackend) -> Result<(), SurfaceEvent> {
        frame_with(backend, Vsync::Off)
    }

    fn frame_with(backend: &mut GlBackend, vsync: Vsync) -> Result<(), SurfaceEvent> {
        let ctx = backend.begin_frame()?;
        backend.end_frame(ctx, PresentRequest { vsync })?;
        Ok(())
    }

    #[test]
    fn an_empty_drawable_skips_swap_and_retries_the_next_frame() {
        let window = fake().expect("surfaceless EGL");
        let mut backend = GlBackend::on_window(window.clone()).unwrap();
        backend
            .configure_surface(&SurfaceConfig { size: [16, 16] })
            .unwrap();
        assert!(backend.prepare_vsync(1));
        frame_with(&mut backend, Vsync::On).unwrap();
        assert!(backend.synced_present().is_some());

        window.refuse.store(true, Ordering::Relaxed);
        // The fake has no framebuffer zero, so a positive measurement
        // also exercises losing the drawable after the size was read.
        for size in [[0, 16], [16, 16]] {
            backend.set_drawable_size(size);
            assert_eq!(
                frame_with(&mut backend, Vsync::On),
                Err(SurfaceEvent::Occluded)
            );
            assert_eq!(backend.synced_present(), None);
            assert_eq!(backend.take_swap_error(), None);
            assert_eq!(window.swaps.load(Ordering::Relaxed), 1);
        }

        window.refuse.store(false, Ordering::Relaxed);
        frame_with(&mut backend, Vsync::On).unwrap();
        assert!(backend.synced_present().is_some());
        assert_eq!(window.swaps.load(Ordering::Relaxed), 2);
    }

    /// Presentation is checked apart from composition: a frame swaps once,
    /// and a refused swap is a failed frame with its reason (review of reference 337).
    #[test]
    fn a_window_frame_swaps_and_a_refused_swap_fails() {
        let Some(window) = fake() else {
            eprintln!("skipped: no surfaceless EGL");
            return;
        };
        let mut backend = GlBackend::on_window(window.clone()).unwrap();
        assert!(backend.caps().present);
        backend
            .configure_surface(&SurfaceConfig { size: [16, 16] })
            .unwrap();
        frame(&mut backend).unwrap();
        assert_eq!(window.swaps.load(Ordering::Relaxed), 1);
        assert_eq!(backend.take_swap_error(), None);
        window.refuse.store(true, Ordering::Relaxed);
        assert_eq!(frame(&mut backend), Err(SurfaceEvent::Lost));
        assert_eq!(
            backend.take_swap_error().as_deref(),
            Some("The specified window has not been made current")
        );
        assert_eq!(window.swaps.load(Ordering::Relaxed), 1);
    }

    /// The interval in force is read back. A window that grants only one
    /// refresh gets one swap for each, and one that grants none is left to
    /// the timer.
    #[test]
    fn a_synchronized_picture_stays_for_the_refreshes_it_was_asked_for() {
        // Asked, granted at most: accepted, interval in force, swaps.
        for (asked, most, accepted, interval, swaps) in [
            (1, 4, true, 1, 1),
            (2, 4, true, 2, 1),
            (2, 1, true, 1, 2),
            (1, 0, false, 0, 1),
            (2, 0, false, 0, 1),
            (1, -1, false, 0, 1),
        ] {
            let Some(window) = fake() else {
                eprintln!("skipped: no surfaceless EGL");
                return;
            };
            window.most.store(most, Ordering::Relaxed);
            let case = format!("asked {asked}, at most {most}");
            let mut backend = GlBackend::on_window(window.clone()).unwrap();
            assert!(backend.caps().vsync.contains(&Vsync::On));
            backend
                .configure_surface(&SurfaceConfig { size: [16, 16] })
                .unwrap();
            assert_eq!(backend.prepare_vsync(asked), accepted, "{case}");
            assert_eq!(backend.prepare_vsync(asked), accepted, "asked again");
            frame_with(&mut backend, Vsync::On).unwrap();
            assert_eq!(window.interval.load(Ordering::Relaxed), interval, "{case}");
            assert_eq!(window.swaps.load(Ordering::Relaxed), swaps, "{case}");
            // The plan is said for a shell that validates its cadence, and
            // only when the picture was synchronized.
            let plan = accepted.then(|| SyncedPresent {
                interval: u32::try_from(interval).unwrap(),
                swaps,
            });
            assert_eq!(backend.synced_present(), plan, "{case}");

            // A picture on the timer does not wait; the next one locks again.
            frame(&mut backend).unwrap();
            assert_eq!(backend.synced_present(), None, "{case}");
            assert_eq!(window.interval.load(Ordering::Relaxed), 0, "{case}");
            assert_eq!(window.swaps.load(Ordering::Relaxed), swaps + 1, "{case}");
            frame_with(&mut backend, Vsync::On).unwrap();
            assert_eq!(window.interval.load(Ordering::Relaxed), interval, "{case}");

            assert!(!backend.prepare_vsync(0), "{case}");
            frame_with(&mut backend, Vsync::On).unwrap();
            assert_eq!(window.interval.load(Ordering::Relaxed), 0, "{case}");
        }
    }

    /// A preset built by `prepare` draws its first frame with no build, and
    /// its passes' GPU time comes back from the timer queries.
    #[test]
    fn prepare_builds_the_preset_and_the_gpu_time_is_measured() {
        let Some(window) = fake() else {
            eprintln!("skipped: no surfaceless EGL");
            return;
        };
        let mut backend = GlBackend::on_window(window).unwrap();
        let pixels = vec![0x80u8; 16 * 12 * 4];
        let source = FrameRef {
            pixels: &pixels,
            width: 16,
            height: 12,
            pitch: 64,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        let mut chain = Shader::new(Preset::BuiltIn(BuiltIn::Scanlines));
        backend.prepare(&mut chain, source, [32, 24]).unwrap();
        assert_eq!(chain.failure(), None);
        let mut time = None;
        for _ in 0..4 {
            let mut ctx = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut ctx,
                    SourceRef::Software(source),
                    Rect {
                        x: 0,
                        y: 0,
                        width: 32,
                        height: 24,
                    },
                    Some(&mut chain),
                    &FrameParams::default(),
                )
                .unwrap();
            backend
                .end_frame(ctx, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            if let Some(device) = &backend.device {
                // SAFETY: the backend's context is current here.
                unsafe { glow::HasContext::finish(&*device.gl) };
            }
            time = time.or(backend.frame_gpu_time());
        }
        assert!(time.is_some(), "no timer query result");
    }
}
