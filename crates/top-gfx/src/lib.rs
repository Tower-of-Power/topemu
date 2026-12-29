// SPDX-License-Identifier: MPL-2.0
//! Presentation primitives shared by the shell, painter and headless reference.
//!
//! Every backend follows the same conventions. The reference rasteriser and
//! the scenes in [`scenes`] pin them:
//!
//! - **Coordinates.** Physical pixels. The origin is the target's top-left
//!   corner and y grows downwards. A pixel is sampled at its centre.
//! - **Colour.** Textures, vertex colours and read-backs are 8-bit sRGB
//!   with premultiplied alpha. A mesh blends as `src + dst * (1 - src.a)`
//!   on the encoded values, or as [`Blend::Multiply`] says. A backend
//!   neither linearises nor un-premultiplies, so an additive colour (zero
//!   alpha, non-zero colour) survives (ADR-0006 §3.4).
//! - **Rows.** Uploads and read-backs are tightly packed, top row first.
//! - **Rotation** is counter-clockwise, as libretro counts it ([`Rotation`]).

pub mod compare;
pub mod deinterlace;
pub mod dither;
pub mod draw3d;
mod frame;
pub mod hdr;
mod light;
pub mod pvr2;
pub mod reference;
pub mod refresh;
pub mod scenes;
mod viewport;
pub use frame::*;
pub use light::{LIGHT_SURFACE, light_at};
pub use refresh::{RefreshPredictor, SyncedPresent};
pub use viewport::*;

pub use top_host_api::{FrameRef, HwFrame, PixelFormat, Ratio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GfxError {
    Unsupported,
    InvalidRegion,
    UnknownTexture,
    InvalidFrame,
}
impl std::fmt::Display for GfxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "the backend does not support this operation",
            Self::InvalidRegion => "the region or buffer does not fit the texture or target",
            Self::UnknownTexture => "no texture has this id",
            Self::InvalidFrame => "the frame, mesh or surface cannot be drawn",
        })
    }
}
impl std::error::Error for GfxError {}
/// Which resources an explicitly invalidated backend loses.
#[derive(Clone, Copy, Debug)]
pub enum Loss {
    Surface,
    Device,
}

/// Why a frame could not start or end. `Occluded` is a surface of zero
/// size. After `Lost` or `Outdated` the shell configures the surface again.
/// `DeviceLost` also retires every texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceEvent {
    Lost,
    Outdated,
    Occluded,
    DeviceLost,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affinity {
    Main,
    Core,
    Free,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vsync {
    On,
    Off,
    Adaptive,
}
#[allow(clippy::struct_excessive_bools)] // Independently qualified backend capabilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCaps {
    pub affinity: Affinity,
    pub present: bool,
    pub ui: bool,
    pub shaders: bool,
    pub vsync: &'static [Vsync],
    pub vrr: bool,
    pub tearing: bool,
    pub low_latency_swap: bool,
    pub gpu_sync: bool,
    pub timing: bool,
    pub hdr: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceConfig {
    /// Physical pixels.
    pub size: [u32; 2],
}
/// The acknowledgement of ADR-0006 §2.5: the window may now be destroyed.
#[derive(Debug)]
pub struct SurfaceRetired;
/// One frame in progress, from `begin_frame` to `end_frame`.
#[derive(Debug)]
pub struct FrameCtx {
    /// The target in physical pixels.
    pub size: [u32; 2],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Linear,
    Nearest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    Clamp,
    Repeat,
    Mirror,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub min: Filter,
    pub mag: Filter,
    pub wrap: Wrap,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexDesc {
    pub size: [u32; 2],
    pub sampler: Sampler,
}
/// egui's vertex layout (ADR-0006 §3.4). `pos` is in physical pixels, `uv`
/// is normalised with (0, 0) at the texture's top-left, and `color` is
/// premultiplied sRGBA.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex2D {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}
const _: () = assert!(size_of::<Vertex2D>() == 20);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    /// `src + dst * (1 - src.a)` on the encoded values.
    Premultiplied,
    /// `dst * (src + 1 - src.a)` on the encoded values: `src` is a tinted
    /// film in front of the target, and `src.a` says how much of it there
    /// is (ADR-0074). The target keeps its own alpha. Zero alpha with zero
    /// colour changes nothing.
    Multiply,
}
#[derive(Clone, Copy, Debug)]
pub enum SourceRef<'a> {
    Software(FrameRef<'a>),
    Hardware(&'a HwLease),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameParams {
    pub rotation: Rotation,
    pub dither: dither::Dither,
    /// What the source shows, from [`Picture::content`]. A backend may show
    /// its copy of an earlier draw with the same identity, layout and
    /// parameters. `None` makes it read the source on every draw.
    pub content: Option<Content>,
}
pub trait ShaderChain: 'static {
    /// Lets the drawing backend identify its own chain without exposing GPU handles.
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any;
}
pub trait ShaderRuntime {
    /// Selects a Slang file to load on the context that draws with this chain.
    fn create_chain(&mut self, path: &std::path::Path) -> Box<dyn ShaderChain>;
}
pub trait HwContextProvider {}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentRequest {
    pub vsync: Vsync,
}
/// Absolute timestamps use the same monotonic origin as the pacing clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentFeedback {
    /// Host monotonic timestamp of the presentation, when available.
    pub presented_ns: Option<u64>,
    /// Estimate of the next vblank for this presentation cadence. Never a
    /// swap's return plus a period: a presenter without a timestamp leaves
    /// it empty, or fills it from a cadence it has validated
    /// ([`refresh::RefreshPredictor`]).
    pub next_vblank_ns: Option<u64>,
    /// Work after submission, excluding time spent waiting for vblank.
    pub gpu_ns: Option<u64>,
    /// Host timestamp before entering the backend's final present call.
    /// The shell fills this in using the runtime clock.
    pub submitted_ns: Option<u64>,
}
#[derive(Clone, Copy, Debug)]
pub enum ReadTarget<'a> {
    /// The target as the last frame left it: the source and the meshes.
    Composed,
    Hardware(&'a HwLease),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    pub size: [u32; 2],
}

/// CPU call boundaries, not GPU execution durations. Drawable acquisition
/// includes encoder setup; submit may include opaque driver/vsync waits.
#[derive(Clone, Copy, Debug, Default)]
pub struct PresentTiming {
    pub drawable: Option<std::time::Duration>,
    pub encode: std::time::Duration,
    pub submit: std::time::Duration,
}

/// One presenter (ADR-0006 §3.1): it shows one image and draws clipped
/// textured triangles. The crate documentation lists the conventions that
/// every implementation shares.
///
/// The shell creates and retires surfaces on the backend's declared thread.
#[allow(clippy::missing_errors_doc)]
pub trait GfxBackend {
    fn set_timing_enabled(&mut self, _: bool) {}
    fn present_timing(&self) -> Option<PresentTiming> {
        None
    }
    /// How the last `end_frame` used the display, when that presentation
    /// was synchronized and the backend knows its swap plan. A shell feeds
    /// it to a [`refresh::RefreshPredictor`] with the time `end_frame`
    /// returned. `None` after an unsynchronized or failed presentation and
    /// from a backend that cannot say.
    fn synced_present(&self) -> Option<SyncedPresent> {
        None
    }

    fn caps(&self) -> BackendCaps;
    /// Creates or resizes the target. Textures are kept.
    fn configure_surface(&mut self, cfg: &SurfaceConfig) -> Result<(), GfxError>;
    /// Called after the last present. Textures are kept.
    fn retire_surface(&mut self) -> SurfaceRetired;
    /// The new texture is transparent black.
    fn tex_create(&mut self, desc: &TexDesc) -> Result<TexId, GfxError>;
    /// Replaces `region` with `pixels` and gives the texture `sampler`. An
    /// empty region changes the sampler alone. Either change applies to
    /// every later draw.
    fn tex_update(
        &mut self,
        id: TexId,
        region: Rect,
        pixels: &[[u8; 4]],
        sampler: Sampler,
    ) -> Result<(), GfxError>;
    /// An unknown id is ignored.
    fn tex_free(&mut self, id: TexId);
    fn hw_acquire(&mut self, _: HwFrame) -> Result<HwLease, GfxError> {
        Err(GfxError::Unsupported)
    }
    fn hw_release(&mut self, lease: HwLease);
    /// Starts a frame and clears the target to opaque black.
    fn begin_frame(&mut self) -> Result<FrameCtx, SurfaceEvent>;
    /// Shows `src` in `dst`, turned by `params.rotation`, replacing what is
    /// there. `dst` comes from [`viewport`]. Without a chain the image is
    /// point-sampled.
    fn draw_source(
        &mut self,
        frame: &mut FrameCtx,
        src: SourceRef<'_>,
        dst: Rect,
        chain: Option<&mut dyn ShaderChain>,
        params: &FrameParams,
    ) -> Result<(), GfxError>;
    /// Draws indexed triangles in the order given, with no culling, inside
    /// `clip`.
    fn draw_mesh(
        &mut self,
        frame: &mut FrameCtx,
        tex: TexId,
        verts: &[Vertex2D],
        indices: &[u32],
        clip: Rect,
        blend: Blend,
    ) -> Result<(), GfxError>;
    fn end_frame(
        &mut self,
        frame: FrameCtx,
        req: PresentRequest,
    ) -> Result<PresentFeedback, SurfaceEvent>;
    /// Copies `target` into the front of `out`, four bytes per pixel. A
    /// backend that cannot read a target answers [`GfxError::Unsupported`]
    /// and never returns a blank image.
    fn read_back(&mut self, target: ReadTarget<'_>, out: &mut [u8]) -> Result<ImageInfo, GfxError>;
    fn shader_runtime(&mut self) -> Option<&mut dyn ShaderRuntime> {
        None
    }
    fn hw_context(&mut self) -> Option<&mut dyn HwContextProvider> {
        None
    }
}
