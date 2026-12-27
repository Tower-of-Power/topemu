// SPDX-License-Identifier: MPL-2.0
//! SDL GPU owns the window. An offscreen SDL renderer on that same device
//! draws the usual encoded SDR scene. Its target stays on the GPU and is
//! sampled by one full-screen pass directly into the negotiated swapchain.
//! See `docs/research/auto-hdr.md` and SDL 3.4.22 SDL_render.h:356-400,916.
use super::{Device, Result, Texture};
use crate::hdr::{Mapping, Uniforms};
use sdl3::{
    gpu::{self, PresentMode, ShaderFormat, ShaderStage, SwapchainComposition, TextureFormat},
    video::Window,
};
use sdl3_sys::everything::{
    SDL_CreateGPURenderer, SDL_DestroyRenderer, SDL_GPUTexture, SDL_GPUTextureSamplerBinding,
    SDL_GetBooleanProperty, SDL_GetDisplayForWindow, SDL_GetFloatProperty, SDL_GetPointerProperty,
    SDL_GetTextureProperties, SDL_GetWindowProperties, SDL_PROP_TEXTURE_GPU_TEXTURE_POINTER,
    SDL_PROP_WINDOW_HDR_ENABLED_BOOLEAN, SDL_PROP_WINDOW_HDR_HEADROOM_FLOAT,
    SDL_PROP_WINDOW_SDR_WHITE_LEVEL_FLOAT, SDL_ReleaseWindowFromGPUDevice, SDL_RenderPresent,
    SDL_Renderer, SDL_WindowSupportsGPUPresentMode, SDL_WindowSupportsGPUSwapchainComposition,
};
use std::{
    cell::Cell,
    ptr::NonNull,
    time::{Duration, Instant},
};
use top_gfx::{
    GfxError, PresentTiming, Rect, SurfaceEvent,
    hdr::{HdrOutputSpace, HdrSettings},
};

#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(crate) fn mapping(window: &Window, settings: HdrSettings) -> Option<Mapping> {
    // SAFETY: SDL's main thread owns the live window and its property set.
    unsafe {
        let props = SDL_GetWindowProperties(window.raw());
        if !SDL_GetBooleanProperty(props, SDL_PROP_WINDOW_HDR_ENABLED_BOOLEAN, false) {
            return None;
        }
        Mapping::resolve(
            settings,
            SDL_GetDisplayForWindow(window.raw()).0,
            SDL_GetFloatProperty(props, SDL_PROP_WINDOW_SDR_WHITE_LEVEL_FLOAT, 0.0),
            SDL_GetFloatProperty(props, SDL_PROP_WINDOW_HDR_HEADROOM_FLOAT, 1.0),
            cfg!(target_os = "macos"),
        )
    }
}

#[derive(Clone, Copy)]
struct Output {
    space: HdrOutputSpace,
    composition: SwapchainComposition,
    format: TextureFormat,
}

const OUTPUTS: [Output; 2] = [
    Output {
        space: HdrOutputSpace::ExtendedLinear,
        composition: SwapchainComposition::HdrExtendedLinear,
        format: TextureFormat::R16g16b16a16Float,
    },
    Output {
        space: HdrOutputSpace::Hdr10Pq,
        composition: SwapchainComposition::Hdr10St2084,
        format: TextureFormat::R10g10b10a2Unorm,
    },
];

fn choose_output<T>(mut prepare: impl FnMut(Output) -> Option<T>) -> Option<(Output, T)> {
    OUTPUTS
        .into_iter()
        .find_map(|output| prepare(output).map(|pass| (output, pass)))
}

/// Every exit after a successful claim releases the window, including a
/// rejected format, a shader error and a failed renderer allocation.
struct Claim {
    gpu: gpu::Device,
    window: Window,
}

impl Drop for Claim {
    fn drop(&mut self) {
        // SAFETY: both handles are live, and this is the unique claim.
        unsafe { SDL_ReleaseWindowFromGPUDevice(self.gpu.raw(), self.window.raw()) }
    }
}

impl Claim {
    fn unthrottled(&self) -> PresentMode {
        [PresentMode::Immediate, PresentMode::Mailbox]
            .into_iter()
            .find(|&mode| {
                // SAFETY: the query requires this device's claimed window.
                unsafe {
                    SDL_WindowSupportsGPUPresentMode(
                        self.gpu.raw(),
                        self.window.raw(),
                        sdl3_sys::gpu::SDL_GPUPresentMode(mode as i32),
                    )
                }
            })
            .unwrap_or(PresentMode::Vsync)
    }

    fn configure(&self, output: Output, mode: PresentMode) -> bool {
        self.gpu
            .set_swapchain_parameters(&self.window, mode, output.composition)
            .is_ok()
            && self.gpu.get_swapchain_texture_format(&self.window) == output.format
    }

    fn negotiate(&self) -> Option<(Output, Pass)> {
        let mode = self.unthrottled();
        choose_output(|output| {
            // SAFETY: the window was claimed before querying composition.
            let supported = unsafe {
                SDL_WindowSupportsGPUSwapchainComposition(
                    self.gpu.raw(),
                    self.window.raw(),
                    sdl3_sys::gpu::SDL_GPUSwapchainComposition(output.composition as i32),
                )
            };
            if !supported || !self.configure(output, mode) {
                return None;
            }
            Pass::new(&self.gpu, output.format).ok()
        })
    }
}

struct Offscreen(NonNull<SDL_Renderer>);

impl Offscreen {
    fn new(gpu: &gpu::Device) -> Result<Self> {
        // SAFETY: null window requests an offscreen renderer. It borrows
        // the GPU device until SDL_DestroyRenderer and never claims a window.
        let raw = unsafe { SDL_CreateGPURenderer(gpu.raw(), std::ptr::null_mut()) };
        Ok(Self(NonNull::new(raw).ok_or(GfxError::Unsupported)?))
    }

    fn submit(
        &self,
        texture: NonNull<sdl3_sys::render::SDL_Texture>,
    ) -> std::result::Result<NonNull<SDL_GPUTexture>, SurfaceEvent> {
        // SAFETY: finish offscreen rendering before sampling its live target.
        // The property is a borrowed GPU texture, valid until the SDL texture
        // is destroyed. Both are on the same GPU device as the pass.
        unsafe {
            if !SDL_RenderPresent(self.0.as_ptr()) {
                return Err(SurfaceEvent::DeviceLost);
            }
            let props = SDL_GetTextureProperties(texture.as_ptr());
            NonNull::new(
                SDL_GetPointerProperty(
                    props,
                    SDL_PROP_TEXTURE_GPU_TEXTURE_POINTER,
                    std::ptr::null_mut(),
                )
                .cast::<SDL_GPUTexture>(),
            )
            .ok_or(SurfaceEvent::DeviceLost)
        }
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        // SAFETY: SDL textures retain Device. The claim outlives the renderer.
        unsafe { SDL_DestroyRenderer(self.0.as_ptr()) }
    }
}

pub(crate) struct HdrDevice {
    renderer: Offscreen,
    output: Output,
    mapping: Cell<Mapping>,
    pass: Pass,
    // Drop the pipeline and sampler before destroying their device.
    claim: Claim,
}

impl Device {
    pub(crate) fn hdr(window: &Window, mapping: Mapping) -> Result<Self> {
        let gpu = gpu::Device::new(
            window.subsystem(),
            ShaderFormat::MSL | ShaderFormat::SPIRV,
            false,
        )
        .and_then(|gpu| gpu.with_window(window))
        .map_err(|_| GfxError::Unsupported)?;
        let claim = Claim {
            gpu,
            window: window.clone(),
        };
        let (output, pass) = claim.negotiate().ok_or(GfxError::Unsupported)?;
        Ok(Self::Hdr(Box::new(HdrDevice {
            renderer: Offscreen::new(&claim.gpu)?,
            output,
            mapping: Cell::new(mapping),
            pass,
            claim,
        })))
    }
}

fn timed<T>(total: Option<&mut Duration>, work: impl FnOnce() -> T) -> T {
    let Some(total) = total else {
        return work();
    };
    let start = Instant::now();
    let result = work();
    *total += start.elapsed();
    result
}

impl HdrDevice {
    pub fn window(&self) -> &Window {
        &self.claim.window
    }

    pub fn renderer(&self) -> *mut SDL_Renderer {
        self.renderer.0.as_ptr()
    }

    pub fn mapping(&self) -> Mapping {
        self.mapping.get()
    }

    pub fn update(&self, mapping: Mapping) -> bool {
        self.mapping.replace(mapping) != mapping
    }

    pub fn output(&self) -> HdrOutputSpace {
        self.output.space
    }

    pub fn set_vsync(&self, interval: i32) -> bool {
        let mode = match interval {
            0 => self.claim.unthrottled(),
            1 => PresentMode::Vsync,
            _ => return false,
        };
        self.claim.configure(self.output, mode)
    }

    pub fn present(
        &self,
        texture: &Texture,
        games: [Option<Rect>; 2],
        swaps: u32,
        mut timing: Option<&mut PresentTiming>,
    ) -> std::result::Result<bool, SurfaceEvent> {
        let source = timed(timing.as_mut().map(|t| &mut t.submit), || {
            self.renderer.submit(texture.handle)
        })?;
        let uniforms = self.mapping().uniforms(self.output(), games);
        let gpu = &self.claim.gpu;
        for _ in 0..swaps {
            let mut cmd = timed(timing.as_mut().map(|t| &mut t.encode), || {
                gpu.acquire_command_buffer()
            })
            .map_err(|_| SurfaceEvent::DeviceLost)?;
            let drawable = timing.as_mut().map(|t| t.drawable.get_or_insert_default());
            let target = match timed(drawable, || {
                cmd.wait_and_acquire_swapchain_texture(self.window())
            }) {
                Ok(Some(target)) => target,
                Ok(None) => {
                    timed(timing.as_mut().map(|t| &mut t.submit), || cmd.submit())
                        .map_err(|_| SurfaceEvent::DeviceLost)?;
                    return Ok(false);
                }
                Err(_) => {
                    cmd.cancel();
                    return Err(SurfaceEvent::DeviceLost);
                }
            };
            let drawn = timed(timing.as_mut().map(|t| &mut t.encode), || {
                self.pass.draw(gpu, &cmd, source, &target, &uniforms)
            });
            // SDL requires submission once a drawable has been acquired,
            // even if recording a render pass failed.
            timed(timing.as_mut().map(|t| &mut t.submit), || cmd.submit())
                .map_err(|_| SurfaceEvent::DeviceLost)?;
            drawn.map_err(|_| SurfaceEvent::DeviceLost)?;
        }
        Ok(true)
    }
}

struct Pass {
    pipeline: gpu::GraphicsPipeline,
    sampler: gpu::Sampler,
}

// Vulkan takes a pointer to u32 words. include_bytes! alone only guarantees
// byte alignment (SDL 3.4.22 SDL_gpu_vulkan.c:6867).
#[repr(C, align(4))]
struct Spirv<const N: usize>([u8; N]);

macro_rules! spirv {
    ($name:literal) => {{
        const LEN: usize = include_bytes!(concat!(env!("OUT_DIR"), $name)).len();
        static CODE: Spirv<LEN> = Spirv(*include_bytes!(concat!(env!("OUT_DIR"), $name)));
        &CODE.0
    }};
}

impl Pass {
    fn new(gpu: &gpu::Device, format: TextureFormat) -> std::result::Result<Self, sdl3::Error> {
        let (language, entry, vertex, fragment): (_, _, &[u8], &[u8]) =
            if gpu.get_shader_formats() & ShaderFormat::MSL == ShaderFormat::MSL {
                (
                    ShaderFormat::MSL,
                    c"hdr_main",
                    include_bytes!(concat!(env!("OUT_DIR"), "/vert.metal")),
                    include_bytes!(concat!(env!("OUT_DIR"), "/frag.metal")),
                )
            } else {
                (
                    ShaderFormat::SPIRV,
                    c"main",
                    spirv!("/vert.spv"),
                    spirv!("/frag.spv"),
                )
            };
        let vertex = gpu
            .create_shader()
            .with_code(language, vertex, ShaderStage::Vertex)
            .with_entrypoint(entry)
            .build()?;
        let fragment = gpu
            .create_shader()
            .with_code(language, fragment, ShaderStage::Fragment)
            .with_entrypoint(entry)
            .with_samplers(1)
            .with_uniform_buffers(1)
            .build()?;
        let targets = [gpu::ColorTargetDescription::new().with_format(format)];
        let pipeline = gpu
            .create_graphics_pipeline()
            .with_vertex_shader(&vertex)
            .with_fragment_shader(&fragment)
            .with_primitive_type(gpu::PrimitiveType::TriangleList)
            .with_target_info(
                gpu::GraphicsPipelineTargetInfo::new().with_color_target_descriptions(&targets),
            )
            .build()?;
        let sampler = gpu.create_sampler(
            gpu::SamplerCreateInfo::new()
                .with_address_mode_u(gpu::SamplerAddressMode::ClampToEdge)
                .with_address_mode_v(gpu::SamplerAddressMode::ClampToEdge),
        )?;
        Ok(Self { pipeline, sampler })
    }

    fn draw(
        &self,
        gpu: &gpu::Device,
        cmd: &gpu::CommandBuffer,
        source: NonNull<SDL_GPUTexture>,
        target: &gpu::Texture<'_>,
        uniforms: &Uniforms,
    ) -> std::result::Result<(), sdl3::Error> {
        let target = gpu::ColorTargetInfo::default()
            .with_texture(target)
            .with_load_op(gpu::LoadOp::DONT_CARE)
            .with_store_op(gpu::StoreOp::STORE);
        cmd.push_fragment_uniform_data(0, uniforms);
        let pass = gpu.begin_render_pass(cmd, &[target], None)?;
        pass.bind_graphics_pipeline(&self.pipeline);
        let binding = SDL_GPUTextureSamplerBinding {
            texture: source.as_ptr(),
            sampler: self.sampler.raw(),
        };
        // SAFETY: the renderer owns the borrowed source. The raw binding
        // avoids giving a second texture wrapper ownership of it. SDL reads
        // the single binding during the call.
        unsafe { sdl3_sys::gpu::SDL_BindGPUFragmentSamplers(pass.raw(), 0, &raw const binding, 1) }
        pass.draw_primitives(3, 1, 0, 0);
        gpu.end_render_pass(pass);
        Ok(())
    }
}
