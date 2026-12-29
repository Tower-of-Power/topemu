// SPDX-License-Identifier: MPL-2.0
//! Backend-neutral 3D draw-path contract and Metal pipeline bridge (ADR-0096).
//!
//! ## Overview
//!
//! Console 3D renderers (starting with Sega Dreamcast `PowerVR2` in `GPU-01..08`,
//! and extensible to N64, `PlayStation`, Saturn, NAOMI, and Atomiswave) submit
//! immutable per-frame [`DrawList`] snapshots to a [`GpuDraw3dBackend`] and
//! receive a tightly packed RGBA8 [`ReadbackFrame`]. Host GPU state never enters
//! `top-core` or `top-state` savestates.
//!
//! ## Conventions
//!
//! - **Coordinates:** screen-space pixels with `(0, 0)` at top-left, `+X` right,
//!   `+Y` down. Pixel centres sit at `(x + 0.5, y + 0.5)`.
//! - **Depth:** `Vertex3d::position[2]` stores `1/W` (reciprocal depth, larger
//!   is nearer on `PowerVR2`) or normalized depth per the command's
//!   [`DepthCompare`] function.
//! - **Internal resolution:** [`InternalScale`] is validated to `1..=8`.
//!   `ExecutionProfile::Exact` permits only [`InternalScale::NATIVE`] (`1x`) on
//!   the software reference model; higher scales are Play-only enhancements and
//!   are never persisted in savestate identity (ADR-0060 §5, ADR-0076 §2).
//! - **Metal bridge:** `top-gfx` enforces `#![forbid(unsafe_code)]` and compiles
//!   without macOS frameworks on every platform. This module defines the
//!   pure-data [`MetalPipelineSpec`], [`MetalBackendPlan`], [`MetalProbe`],
//!   [`NullMetalProbe`], and deterministic [`SoftwareFallbackBackend`] so both
//!   macOS and Linux CI validate pipeline negotiation and fallback behaviour.
//!
//! ## References
//!
//! - `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md`
//! - `docs/adr/0060-dreamcast-family.md` (§5, correction)
//! - `docs/adr/0076-execution-profiles-and-downgrade.md`
//! - `docs/research/dc/pvr2-rounding-and-sorting.md` (R-03)

#![forbid(unsafe_code)]

use std::fmt;

use crate::{PixelFormat, Rect};

/// Validated integer internal resolution multiplier in `1..=8`.
///
/// Only [`Self::NATIVE`] (`1x`) is compatible with `Exact` parity verification.
/// Higher multipliers (`2x..=8x`) are strictly `Play`-only visual enhancements
/// and are never serialized into savestate identity (ADR-0096 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InternalScale(u8);

impl InternalScale {
    /// Minimum valid internal scale (`1x`).
    pub const MIN: u8 = 1;
    /// Maximum valid internal scale (`8x`).
    pub const MAX: u8 = 8;
    /// Native `1x` resolution required for `Exact` parity verification.
    pub const NATIVE: Self = Self(Self::MIN);

    /// Construct a validated internal scale in `1..=8`.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InvalidScale`] when `factor` is outside `1..=8`.
    pub const fn new(factor: u8) -> Result<Self, Draw3dError> {
        if matches!(factor, Self::MIN..=Self::MAX) {
            Ok(Self(factor))
        } else {
            Err(Draw3dError::InvalidScale(factor))
        }
    }

    /// Return the integer scale multiplier (`1..=8`).
    #[must_use]
    pub const fn factor(self) -> u8 {
        self.0
    }

    /// Return `true` when this scale is permitted for `Exact` pixel-parity
    /// verification (`1x` only).
    #[must_use]
    pub const fn is_exact_compatible(self) -> bool {
        self.0 == Self::MIN
    }

    /// Multiply a native pixel dimension by this scale factor with overflow
    /// checking.
    #[must_use]
    pub fn scale_dimension(self, base: u32) -> Option<u32> {
        base.checked_mul(u32::from(self.0))
    }
}

impl Default for InternalScale {
    fn default() -> Self {
        Self::NATIVE
    }
}

impl fmt::Display for InternalScale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x", self.0)
    }
}

/// Colour format of an offscreen 3D render target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TargetPixelFormat {
    /// 8-bit per channel RGBA (`[R, G, B, A]`).
    #[default]
    Rgba8888,
    /// 8-bit per channel RGB with ignored alpha (`0x00RRGGBB`).
    Xrgb8888,
    /// Packed 16-bit `RGB565`.
    Rgb565,
    /// Packed 16-bit `ARGB1555` (1-bit alpha via `fb_alpha_threshold` on `PowerVR2`).
    Argb1555,
}

impl TargetPixelFormat {
    /// Packed storage size of one pixel in bytes.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8888 | Self::Xrgb8888 => 4,
            Self::Rgb565 | Self::Argb1555 => 2,
        }
    }
}

impl From<PixelFormat> for TargetPixelFormat {
    fn from(format: PixelFormat) -> Self {
        match format {
            PixelFormat::Rgb1555 => Self::Argb1555,
            PixelFormat::Xrgb8888 => Self::Xrgb8888,
            PixelFormat::Rgb565 => Self::Rgb565,
        }
    }
}

/// Dimensions, internal resolution scale, and colour format of a 3D render target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetDesc {
    /// Native target width in pixels.
    pub width: u32,
    /// Native target height in pixels.
    pub height: u32,
    /// Internal resolution multiplier (`1..=8`).
    pub scale: InternalScale,
    /// Target colour format.
    pub pixel_format: TargetPixelFormat,
}

impl TargetDesc {
    /// Construct a target description.
    #[must_use]
    pub const fn new(
        width: u32,
        height: u32,
        scale: InternalScale,
        pixel_format: TargetPixelFormat,
    ) -> Self {
        Self {
            width,
            height,
            scale,
            pixel_format,
        }
    }

    /// Construct a native `1x` RGBA8 target description.
    #[must_use]
    pub const fn native_rgba8(width: u32, height: u32) -> Self {
        Self::new(
            width,
            height,
            InternalScale::NATIVE,
            TargetPixelFormat::Rgba8888,
        )
    }

    /// Return the scaled `(width, height)` in rendered pixels after validation.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InvalidTargetDimensions`] when either native
    /// dimension is zero, or [`Draw3dError::TargetSizeOverflow`] when scaling or
    /// byte-count calculation overflows.
    pub fn scaled_dimensions(self) -> Result<(u32, u32), Draw3dError> {
        if self.width == 0 || self.height == 0 {
            return Err(Draw3dError::InvalidTargetDimensions {
                width: self.width,
                height: self.height,
            });
        }
        let scaled_width =
            self.scale
                .scale_dimension(self.width)
                .ok_or(Draw3dError::TargetSizeOverflow {
                    width: self.width,
                    height: self.height,
                    scale: self.scale.factor(),
                })?;
        let scaled_height =
            self.scale
                .scale_dimension(self.height)
                .ok_or(Draw3dError::TargetSizeOverflow {
                    width: self.width,
                    height: self.height,
                    scale: self.scale.factor(),
                })?;
        let _ = checked_rgba8_bytes(
            scaled_width,
            scaled_height,
            self.width,
            self.height,
            self.scale.factor(),
        )?;
        Ok((scaled_width, scaled_height))
    }

    /// Validate that the target has non-zero, non-overflowing dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InvalidTargetDimensions`] or
    /// [`Draw3dError::TargetSizeOverflow`].
    pub fn validate(self) -> Result<(), Draw3dError> {
        self.scaled_dimensions().map(|_| ())
    }
}

/// Source or destination colour blending factor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlendFactor {
    Zero,
    One,
    SrcAlpha,
    OneMinusSrcAlpha,
    DstAlpha,
    OneMinusDstAlpha,
    SrcColor,
    OneMinusSrcColor,
    DstColor,
    OneMinusDstColor,
}

/// Per-command colour blend configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlendState {
    pub enabled: bool,
    pub src_factor: BlendFactor,
    pub dst_factor: BlendFactor,
}

impl BlendState {
    /// Blending disabled (`src` replaces `dst`).
    pub const REPLACE: Self = Self {
        enabled: false,
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::Zero,
    };
    /// Standard straight-alpha blend (`src * src.a + dst * (1 - src.a)`).
    pub const ALPHA: Self = Self {
        enabled: true,
        src_factor: BlendFactor::SrcAlpha,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
    };
    /// Premultiplied-alpha blend (`src + dst * (1 - src.a)`).
    pub const PREMULTIPLIED: Self = Self {
        enabled: true,
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
    };
    /// Additive blend (`src + dst`).
    pub const ADDITIVE: Self = Self {
        enabled: true,
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
    };
}

impl Default for BlendState {
    fn default() -> Self {
        Self::REPLACE
    }
}

/// Depth buffer comparison predicate.
///
/// Covers all eight `PowerVR2` ISP depth compare modes as well as standard 3D
/// graphics APIs. On `PowerVR2`, depth stores reciprocal `1/W` where larger
/// values are nearer (`GreaterOrEqual` is the standard opaque test).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DepthCompare {
    Never,
    Less,
    Equal,
    LessOrEqual,
    Greater,
    NotEqual,
    #[default]
    GreaterOrEqual,
    Always,
}

impl DepthCompare {
    /// Evaluate whether `incoming` passes the depth test against `stored`.
    #[must_use]
    #[allow(clippy::float_cmp)] // Hardware depth compare predicates include exact equality.
    pub fn passes(self, incoming: f32, stored: f32) -> bool {
        match self {
            Self::Never => false,
            Self::Less => incoming < stored,
            Self::Equal => incoming == stored,
            Self::LessOrEqual => incoming <= stored,
            Self::Greater => incoming > stored,
            Self::NotEqual => incoming != stored,
            Self::GreaterOrEqual => incoming >= stored,
            Self::Always => true,
        }
    }
}

/// Polygon face culling mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CullMode {
    #[default]
    None,
    Front,
    Back,
}

/// Logical 3D render pass category matching `PowerVR2` ISP/TSP passes and
/// general 3D console pipelines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrawPassKind {
    Opaque,
    PunchThrough,
    Translucent,
    ModifierVolume,
}

/// Per-vertex 3D input layout shared across backends.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex3d {
    /// Screen-space `(x, y)` in native target pixels and depth (`1/W` or `z`).
    pub position: [f32; 3],
    /// Texture coordinates `(u, v)`.
    pub uv: [f32; 2],
    /// Base RGBA8 vertex colour.
    pub base_color: [u8; 4],
    /// Offset / specular RGBA8 vertex colour (used by `PowerVR2` TSP and fog).
    pub offset_color: [u8; 4],
}

const _: () = assert!(size_of::<Vertex3d>() == 28);

impl Vertex3d {
    /// Construct an untextured vertex with zero offset colour.
    #[must_use]
    pub const fn colored(x: f32, y: f32, z: f32, base_color: [u8; 4]) -> Self {
        Self {
            position: [x, y, z],
            uv: [0.0, 0.0],
            base_color,
            offset_color: [0, 0, 0, 0],
        }
    }

    /// Return `true` when all floating-point coordinates are finite (no `NaN`
    /// or infinity).
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.position[0].is_finite()
            && self.position[1].is_finite()
            && self.position[2].is_finite()
            && self.uv[0].is_finite()
            && self.uv[1].is_finite()
    }
}

/// One indexed triangle-list draw call inside a [`DrawList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawCommand {
    /// Pass category (`Opaque`, `PunchThrough`, `Translucent`, `ModifierVolume`).
    pub pass: DrawPassKind,
    /// Colour blending state.
    pub blend: BlendState,
    /// Depth buffer comparison predicate.
    pub depth_compare: DepthCompare,
    /// Whether passing fragments update the depth buffer.
    pub depth_write: bool,
    /// Polygon face culling mode.
    pub cull: CullMode,
    /// Starting element offset in [`DrawList::indices`].
    pub first_index: u32,
    /// Number of indices to draw (must be a non-zero multiple of 3).
    pub index_count: u32,
    /// Optional opaque texture binding id (`None` for untextured draws).
    pub texture_id: Option<u64>,
    /// Optional pixel scissor clip rectangle in native target coordinates.
    pub clip: Option<Rect>,
    /// Alpha reference threshold (`0..=255`) for [`DrawPassKind::PunchThrough`]
    /// (`alpha >= alpha_ref` passes).
    pub alpha_ref: u8,
}

/// Texture coordinate addressing along one axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureAddressMode {
    #[default]
    Repeat,
    Clamp,
    Mirror,
}

/// Texture magnification/minification filter mode for 3D draw commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureFilter3d {
    #[default]
    Point,
    Bilinear,
    Trilinear,
}

/// How sampled texels combine with interpolated vertex base and offset colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureCombineMode {
    /// Output `texel.rgb + offset.rgb`, alpha `texel.a` (`PowerVR2` Decal).
    Decal,
    /// Output `texel.rgb * base.rgb + offset.rgb`, alpha `texel.a` (`PowerVR2` Modulate).
    #[default]
    Modulate,
    /// Output `lerp(base.rgb, texel.rgb, texel.a) + offset.rgb`, alpha `base.a`
    /// (`PowerVR2` `DecalAlpha`).
    DecalAlpha,
    /// Output `texel.rgb * base.rgb + offset.rgb`, alpha `texel.a * base.a`
    /// (`PowerVR2` `ModulateAlpha`).
    ModulateAlpha,
}

/// Sampler and combine state bound to a [`DrawCommand::texture_id`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextureSampler3d {
    pub address_u: TextureAddressMode,
    pub address_v: TextureAddressMode,
    pub filter: TextureFilter3d,
    pub combine: TextureCombineMode,
    pub ignore_texture_alpha: bool,
    /// Subtract `127/256` texel before truncation (`PowerVR2` `HALF_OFFSET` bit 2).
    pub half_texel_offset: bool,
}

/// Immutable RGBA8 texture payload bound to a `texture_id` for CPU reference
/// evaluation or host GPU upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundTextureRef<'a> {
    pub width: u32,
    pub height: u32,
    /// Tightly packed row-major RGBA8 texels (`width * height * 4` bytes).
    pub rgba8: &'a [u8],
    pub sampler: TextureSampler3d,
}

/// Read-only texture binding table queried by [`SoftwareFallbackBackend`] when
/// a [`DrawCommand`] references `texture_id: Some(id)`.
pub trait TextureBindingLookup {
    /// Resolve `texture_id` to an immutable RGBA8 texture and sampler descriptor.
    fn lookup_texture(&self, texture_id: u64) -> Option<BoundTextureRef<'_>>;
}

/// Errors returned by 3D draw-path validation, negotiation, or execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw3dError {
    /// Requested internal scale is outside `1..=8`.
    InvalidScale(u8),
    /// Render target has zero width or height.
    InvalidTargetDimensions { width: u32, height: u32 },
    /// Scaled target dimensions or buffer size overflowed.
    TargetSizeOverflow { width: u32, height: u32, scale: u8 },
    /// Clear depth is `NaN` or infinite.
    NonFiniteClearDepth,
    /// Vertex contains a `NaN` or infinite floating-point coordinate.
    NonFiniteVertex { vertex_index: usize },
    /// Command index count is zero or not a multiple of 3.
    InvalidIndexCount { command_index: usize, count: u32 },
    /// Command index slice extends past `DrawList::indices`.
    IndexRangeOutOfBounds {
        command_index: usize,
        end: usize,
        available: usize,
    },
    /// Referenced vertex index exceeds `DrawList::vertices`.
    VertexIndexOutOfBounds {
        command_index: usize,
        vertex_index: u32,
        available: usize,
    },
    /// Command clip rectangle is empty or extends outside the native target.
    InvalidClipRect { command_index: usize },
    /// Readback pixel buffer length does not match `width * height * 4`.
    InvalidReadbackLength { expected: usize, actual: usize },
    /// Referenced texture id is missing from the bound texture table.
    UnknownTexture { texture_id: u64 },
    /// Bound texture has zero dimensions or a mismatched RGBA8 buffer length.
    InvalidTextureData { texture_id: u64 },
    /// Backend does not support the requested internal resolution scale.
    UnsupportedScale {
        requested: InternalScale,
        max_supported: InternalScale,
    },
    /// Scaled target dimension exceeds the backend's maximum surface size.
    TargetExceedsBackendLimit { requested: u32, max_supported: u32 },
    /// Backend does not support a pass present in the draw list.
    UnsupportedPass(DrawPassKind),
    /// Backend does not support the requested target pixel format.
    UnsupportedPixelFormat(TargetPixelFormat),
    /// Backend does not support a feature required by the draw list or pipeline.
    UnsupportedFeature(&'static str),
    /// Backend is unavailable on the current host or lacks a live executor.
    BackendUnavailable(&'static str),
    /// Underlying graphics device was lost and must be reinitialized.
    DeviceLost,
}

impl fmt::Display for Draw3dError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidScale(factor) => write!(
                f,
                "invalid internal scale {factor}: expected {}..={}",
                InternalScale::MIN,
                InternalScale::MAX
            ),
            Self::InvalidTargetDimensions { width, height } => {
                write!(f, "invalid target dimensions {width}x{height}")
            }
            Self::TargetSizeOverflow {
                width,
                height,
                scale,
            } => write!(
                f,
                "target size {width}x{height} at {scale}x overflows buffer bounds"
            ),
            Self::NonFiniteClearDepth => f.write_str("clear depth must be finite"),
            Self::NonFiniteVertex { vertex_index } => {
                write!(f, "vertex {vertex_index} has non-finite coordinates")
            }
            Self::InvalidIndexCount {
                command_index,
                count,
            } => write!(
                f,
                "command {command_index} has invalid triangle index count {count}"
            ),
            Self::IndexRangeOutOfBounds {
                command_index,
                end,
                available,
            } => write!(
                f,
                "command {command_index} index range end {end} exceeds {available} indices"
            ),
            Self::VertexIndexOutOfBounds {
                command_index,
                vertex_index,
                available,
            } => write!(
                f,
                "command {command_index} references vertex {vertex_index} out of {available}"
            ),
            Self::InvalidClipRect { command_index } => {
                write!(f, "command {command_index} has an invalid clip rectangle")
            }
            Self::InvalidReadbackLength { expected, actual } => write!(
                f,
                "readback buffer length {actual} does not match expected {expected} bytes"
            ),
            Self::UnknownTexture { texture_id } => {
                write!(f, "no texture is bound for id {texture_id}")
            }
            Self::InvalidTextureData { texture_id } => {
                write!(
                    f,
                    "bound texture {texture_id} has invalid dimensions or byte length"
                )
            }
            Self::UnsupportedScale {
                requested,
                max_supported,
            } => write!(
                f,
                "requested scale {requested} exceeds backend maximum {max_supported}"
            ),
            Self::TargetExceedsBackendLimit {
                requested,
                max_supported,
            } => write!(
                f,
                "scaled target dimension {requested} exceeds backend maximum {max_supported}"
            ),
            Self::UnsupportedPass(pass) => write!(f, "backend does not support pass {pass:?}"),
            Self::UnsupportedPixelFormat(format) => {
                write!(f, "backend does not support target pixel format {format:?}")
            }
            Self::UnsupportedFeature(feature) => write!(f, "backend does not support {feature}"),
            Self::BackendUnavailable(reason) => write!(f, "3D backend unavailable: {reason}"),
            Self::DeviceLost => f.write_str("3D graphics device was lost"),
        }
    }
}

impl std::error::Error for Draw3dError {}

/// Validated, immutable per-frame 3D command buffer submitted to a
/// [`GpuDraw3dBackend`].
#[derive(Clone, Debug, PartialEq)]
pub struct DrawList {
    target: TargetDesc,
    clear_color: [u8; 4],
    clear_depth: f32,
    vertices: Vec<Vertex3d>,
    indices: Vec<u32>,
    commands: Vec<DrawCommand>,
}

impl DrawList {
    /// Construct and validate an immutable per-frame draw list.
    ///
    /// # Errors
    ///
    /// Returns a [`Draw3dError`] if the target description, clear depth,
    /// vertices, index ranges, vertex indices, or clip rectangles fail
    /// validation.
    pub fn new(
        target: TargetDesc,
        clear_color: [u8; 4],
        clear_depth: f32,
        vertices: Vec<Vertex3d>,
        indices: Vec<u32>,
        commands: Vec<DrawCommand>,
    ) -> Result<Self, Draw3dError> {
        let list = Self {
            target,
            clear_color,
            clear_depth,
            vertices,
            indices,
            commands,
        };
        list.validate()?;
        Ok(list)
    }

    /// Re-verify all draw-list invariants.
    ///
    /// # Errors
    ///
    /// Returns a [`Draw3dError`] describing the first violated invariant.
    pub fn validate(&self) -> Result<(), Draw3dError> {
        self.target.validate()?;
        if !self.clear_depth.is_finite() {
            return Err(Draw3dError::NonFiniteClearDepth);
        }
        for (vertex_index, vertex) in self.vertices.iter().enumerate() {
            if !vertex.is_finite() {
                return Err(Draw3dError::NonFiniteVertex { vertex_index });
            }
        }
        for (command_index, cmd) in self.commands.iter().enumerate() {
            self.validate_command(command_index, *cmd)?;
        }
        Ok(())
    }

    fn validate_command(&self, command_index: usize, cmd: DrawCommand) -> Result<(), Draw3dError> {
        if cmd.index_count == 0 || cmd.index_count % 3 != 0 {
            return Err(Draw3dError::InvalidIndexCount {
                command_index,
                count: cmd.index_count,
            });
        }
        let start =
            usize::try_from(cmd.first_index).map_err(|_| Draw3dError::IndexRangeOutOfBounds {
                command_index,
                end: usize::MAX,
                available: self.indices.len(),
            })?;
        let count =
            usize::try_from(cmd.index_count).map_err(|_| Draw3dError::IndexRangeOutOfBounds {
                command_index,
                end: usize::MAX,
                available: self.indices.len(),
            })?;
        let end = start
            .checked_add(count)
            .ok_or(Draw3dError::IndexRangeOutOfBounds {
                command_index,
                end: usize::MAX,
                available: self.indices.len(),
            })?;
        if end > self.indices.len() {
            return Err(Draw3dError::IndexRangeOutOfBounds {
                command_index,
                end,
                available: self.indices.len(),
            });
        }
        let available = self.vertices.len();
        for &vertex_index in &self.indices[start..end] {
            let idx =
                usize::try_from(vertex_index).map_err(|_| Draw3dError::VertexIndexOutOfBounds {
                    command_index,
                    vertex_index,
                    available,
                })?;
            if idx >= available {
                return Err(Draw3dError::VertexIndexOutOfBounds {
                    command_index,
                    vertex_index,
                    available,
                });
            }
        }
        if let Some(clip) = cmd.clip {
            let right = clip.x.checked_add(clip.width);
            let bottom = clip.y.checked_add(clip.height);
            let valid = clip.width > 0
                && clip.height > 0
                && right.is_some_and(|r| r <= self.target.width)
                && bottom.is_some_and(|b| b <= self.target.height);
            if !valid {
                return Err(Draw3dError::InvalidClipRect { command_index });
            }
        }
        Ok(())
    }

    /// Target descriptor for this frame.
    #[must_use]
    pub const fn target(&self) -> TargetDesc {
        self.target
    }

    /// RGBA8 background clear colour.
    #[must_use]
    pub const fn clear_color(&self) -> [u8; 4] {
        self.clear_color
    }

    /// Depth buffer clear value.
    #[must_use]
    pub const fn clear_depth(&self) -> f32 {
        self.clear_depth
    }

    /// Immutable vertex buffer.
    #[must_use]
    pub fn vertices(&self) -> &[Vertex3d] {
        &self.vertices
    }

    /// Immutable index buffer.
    #[must_use]
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// Immutable ordered draw commands.
    #[must_use]
    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    /// Return `true` when at least one command belongs to `pass`.
    #[must_use]
    pub fn has_pass(&self, pass: DrawPassKind) -> bool {
        self.commands.iter().any(|cmd| cmd.pass == pass)
    }
}

/// Ergonomic builder for constructing a validated [`DrawList`].
#[derive(Clone, Debug)]
pub struct DrawListBuilder {
    target: TargetDesc,
    clear_color: [u8; 4],
    clear_depth: f32,
    vertices: Vec<Vertex3d>,
    indices: Vec<u32>,
    commands: Vec<DrawCommand>,
}

impl DrawListBuilder {
    /// Start a new draw list for `target`, cleared to opaque black and depth `0.0`.
    #[must_use]
    pub const fn new(target: TargetDesc) -> Self {
        Self {
            target,
            clear_color: [0, 0, 0, 255],
            clear_depth: 0.0,
            vertices: Vec::new(),
            indices: Vec::new(),
            commands: Vec::new(),
        }
    }

    /// Override the RGBA8 clear colour.
    #[must_use]
    pub const fn clear_color(mut self, color: [u8; 4]) -> Self {
        self.clear_color = color;
        self
    }

    /// Override the depth clear value.
    #[must_use]
    pub const fn clear_depth(mut self, depth: f32) -> Self {
        self.clear_depth = depth;
        self
    }

    /// Append a vertex and return its index.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::VertexIndexOutOfBounds`] if the vertex buffer
    /// exceeds `u32::MAX` entries.
    pub fn push_vertex(&mut self, vertex: Vertex3d) -> Result<u32, Draw3dError> {
        let index = u32::try_from(self.vertices.len()).map_err(|_| {
            Draw3dError::VertexIndexOutOfBounds {
                command_index: self.commands.len(),
                vertex_index: u32::MAX,
                available: self.vertices.len(),
            }
        })?;
        self.vertices.push(vertex);
        Ok(index)
    }

    /// Append three triangle indices and return the starting index offset.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::IndexRangeOutOfBounds`] if the index buffer
    /// exceeds `u32::MAX` entries.
    pub fn push_triangle(&mut self, a: u32, b: u32, c: u32) -> Result<u32, Draw3dError> {
        let first =
            u32::try_from(self.indices.len()).map_err(|_| Draw3dError::IndexRangeOutOfBounds {
                command_index: self.commands.len(),
                end: self.indices.len(),
                available: self.indices.len(),
            })?;
        self.indices.extend_from_slice(&[a, b, c]);
        Ok(first)
    }

    /// Append a draw command.
    pub fn push_command(&mut self, command: DrawCommand) {
        self.commands.push(command);
    }

    /// Validate and freeze the builder into an immutable [`DrawList`].
    ///
    /// # Errors
    ///
    /// Returns any validation [`Draw3dError`] reported by [`DrawList::new`].
    pub fn build(self) -> Result<DrawList, Draw3dError> {
        DrawList::new(
            self.target,
            self.clear_color,
            self.clear_depth,
            self.vertices,
            self.indices,
            self.commands,
        )
    }
}

/// Tightly packed, top-row-first RGBA8 frame returned by a 3D backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadbackFrame {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

impl ReadbackFrame {
    /// Construct a validated tightly packed RGBA8 readback frame.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InvalidTargetDimensions`],
    /// [`Draw3dError::TargetSizeOverflow`], or
    /// [`Draw3dError::InvalidReadbackLength`].
    pub fn new(width: u32, height: u32, rgba8: Vec<u8>) -> Result<Self, Draw3dError> {
        let expected = expected_rgba8_len(width, height)?;
        if rgba8.len() != expected {
            return Err(Draw3dError::InvalidReadbackLength {
                expected,
                actual: rgba8.len(),
            });
        }
        Ok(Self {
            width,
            height,
            rgba8,
        })
    }

    /// Allocate a frame filled with a single uniform RGBA8 colour.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InvalidTargetDimensions`] or
    /// [`Draw3dError::TargetSizeOverflow`].
    pub fn filled(width: u32, height: u32, color: [u8; 4]) -> Result<Self, Draw3dError> {
        let expected = expected_rgba8_len(width, height)?;
        let mut rgba8 = Vec::with_capacity(expected);
        for _ in 0..(expected / 4) {
            rgba8.extend_from_slice(&color);
        }
        Ok(Self {
            width,
            height,
            rgba8,
        })
    }

    /// Return the RGBA8 pixel at `(x, y)`, or `None` when out of bounds.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = usize::try_from(
            u64::from(y)
                .checked_mul(u64::from(self.width))?
                .checked_add(u64::from(x))?
                .checked_mul(4)?,
        )
        .ok()?;
        let slice = self.rgba8.get(offset..offset + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }
}

fn checked_rgba8_bytes(
    scaled_width: u32,
    scaled_height: u32,
    report_width: u32,
    report_height: u32,
    scale: u8,
) -> Result<usize, Draw3dError> {
    let overflow = Draw3dError::TargetSizeOverflow {
        width: report_width,
        height: report_height,
        scale,
    };
    let bytes = u64::from(scaled_width)
        .checked_mul(u64::from(scaled_height))
        .and_then(|px| px.checked_mul(4))
        .ok_or(overflow)?;
    isize::try_from(bytes).map_err(|_| overflow)?;
    usize::try_from(bytes).map_err(|_| overflow)
}

fn expected_rgba8_len(width: u32, height: u32) -> Result<usize, Draw3dError> {
    if width == 0 || height == 0 {
        return Err(Draw3dError::InvalidTargetDimensions { width, height });
    }
    checked_rgba8_bytes(width, height, width, height, 1)
}

/// Host 3D backend family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BackendKind {
    SoftwareReference,
    Metal,
    Vulkan,
    OpenGl,
}

/// Capabilities reported by a [`GpuDraw3dBackend`].
#[allow(clippy::struct_excessive_bools)] // Independent hardware capability flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCaps {
    pub kind: BackendKind,
    pub max_scale: InternalScale,
    pub max_target_dim: u32,
    pub supports_modifier_volumes: bool,
    pub supports_per_pixel_sort: bool,
    pub supports_rtt_readback: bool,
    pub exact_pvr2_parity: bool,
}

impl BackendCaps {
    /// Verify that this backend can render `target`.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::UnsupportedScale`] or
    /// [`Draw3dError::TargetExceedsBackendLimit`] (or target validation errors).
    pub fn check_target(self, target: TargetDesc) -> Result<(u32, u32), Draw3dError> {
        let (scaled_width, scaled_height) = target.scaled_dimensions()?;
        if target.scale > self.max_scale {
            return Err(Draw3dError::UnsupportedScale {
                requested: target.scale,
                max_supported: self.max_scale,
            });
        }
        let max_dim = scaled_width.max(scaled_height);
        if max_dim > self.max_target_dim {
            return Err(Draw3dError::TargetExceedsBackendLimit {
                requested: max_dim,
                max_supported: self.max_target_dim,
            });
        }
        Ok((scaled_width, scaled_height))
    }
}

/// Backend-neutral 3D renderer interface (ADR-0096 §1).
pub trait GpuDraw3dBackend {
    /// Return the static capabilities of this backend.
    fn caps(&self) -> BackendCaps;

    /// Execute `list` and synchronously read back the rendered RGBA8 frame.
    ///
    /// # Errors
    ///
    /// Returns a [`Draw3dError`] if `list` fails validation, exceeds backend
    /// capabilities, or if the underlying graphics device fails.
    fn submit_and_readback(&mut self, list: &DrawList) -> Result<ReadbackFrame, Draw3dError>;
}

/// Metal shader stage categories for exact `PowerVR2` rendering (`GPU-01..06`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MetalStageKind {
    Opaque,
    ModifierVolume,
    PunchThrough,
    TranslucentSubmissionOrder,
    TranslucentPerPixelSort,
    RenderToTextureReadback,
}

/// Pure-data MSL shader-stage descriptor for the Metal backend bridge.
#[allow(clippy::struct_excessive_bools)] // Independent pipeline stage toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MetalShaderStageDesc {
    pub stage: MetalStageKind,
    pub pass: DrawPassKind,
    pub vertex_entry: &'static str,
    pub fragment_entry: &'static str,
    pub uses_depth_test: bool,
    pub uses_stencil_volume: bool,
    pub uses_imageblock_oit: bool,
    pub requires_readback_blit: bool,
}

/// Canonical MSL stage table for exact `PowerVR2` passes (ADR-0096 §2.3).
pub const METAL_PVR2_STAGE_TABLE: [MetalShaderStageDesc; 6] = [
    MetalShaderStageDesc {
        stage: MetalStageKind::Opaque,
        pass: DrawPassKind::Opaque,
        vertex_entry: "pvr2_opaque_vs",
        fragment_entry: "pvr2_opaque_fs",
        uses_depth_test: true,
        uses_stencil_volume: false,
        uses_imageblock_oit: false,
        requires_readback_blit: false,
    },
    MetalShaderStageDesc {
        stage: MetalStageKind::ModifierVolume,
        pass: DrawPassKind::ModifierVolume,
        vertex_entry: "pvr2_modifier_vs",
        fragment_entry: "pvr2_modifier_fs",
        uses_depth_test: true,
        uses_stencil_volume: true,
        uses_imageblock_oit: false,
        requires_readback_blit: false,
    },
    MetalShaderStageDesc {
        stage: MetalStageKind::PunchThrough,
        pass: DrawPassKind::PunchThrough,
        vertex_entry: "pvr2_punch_through_vs",
        fragment_entry: "pvr2_punch_through_fs",
        uses_depth_test: true,
        uses_stencil_volume: false,
        uses_imageblock_oit: false,
        requires_readback_blit: false,
    },
    MetalShaderStageDesc {
        stage: MetalStageKind::TranslucentSubmissionOrder,
        pass: DrawPassKind::Translucent,
        vertex_entry: "pvr2_translucent_presort_vs",
        fragment_entry: "pvr2_translucent_presort_fs",
        uses_depth_test: true,
        uses_stencil_volume: false,
        uses_imageblock_oit: false,
        requires_readback_blit: false,
    },
    MetalShaderStageDesc {
        stage: MetalStageKind::TranslucentPerPixelSort,
        pass: DrawPassKind::Translucent,
        vertex_entry: "pvr2_translucent_oit_vs",
        fragment_entry: "pvr2_translucent_oit_fs",
        uses_depth_test: true,
        uses_stencil_volume: false,
        uses_imageblock_oit: true,
        requires_readback_blit: false,
    },
    MetalShaderStageDesc {
        stage: MetalStageKind::RenderToTextureReadback,
        pass: DrawPassKind::Opaque,
        vertex_entry: "pvr2_rtt_pack_vs",
        fragment_entry: "pvr2_rtt_pack_fs",
        uses_depth_test: false,
        uses_stencil_volume: false,
        uses_imageblock_oit: false,
        requires_readback_blit: true,
    },
];

/// Look up the canonical MSL stage descriptor for a [`MetalStageKind`].
#[must_use]
pub const fn metal_stage_desc(stage: MetalStageKind) -> MetalShaderStageDesc {
    match stage {
        MetalStageKind::Opaque => METAL_PVR2_STAGE_TABLE[0],
        MetalStageKind::ModifierVolume => METAL_PVR2_STAGE_TABLE[1],
        MetalStageKind::PunchThrough => METAL_PVR2_STAGE_TABLE[2],
        MetalStageKind::TranslucentSubmissionOrder => METAL_PVR2_STAGE_TABLE[3],
        MetalStageKind::TranslucentPerPixelSort => METAL_PVR2_STAGE_TABLE[4],
        MetalStageKind::RenderToTextureReadback => METAL_PVR2_STAGE_TABLE[5],
    }
}

/// Pure-data Metal pipeline specification for one render target and feature set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetalPipelineSpec {
    pub target: TargetDesc,
    pub per_pixel_translucent_sort: bool,
    pub modifier_volumes: bool,
    pub rtt_readback: bool,
    pub stages: Vec<MetalShaderStageDesc>,
}

impl MetalPipelineSpec {
    /// Build the full exact `PowerVR2` Metal pipeline specification for `target`.
    ///
    /// # Errors
    ///
    /// Returns target validation errors from [`TargetDesc::validate`].
    pub fn for_pvr2_exact(target: TargetDesc) -> Result<Self, Draw3dError> {
        target.validate()?;
        Ok(Self {
            target,
            per_pixel_translucent_sort: true,
            modifier_volumes: true,
            rtt_readback: true,
            stages: vec![
                metal_stage_desc(MetalStageKind::Opaque),
                metal_stage_desc(MetalStageKind::ModifierVolume),
                metal_stage_desc(MetalStageKind::PunchThrough),
                metal_stage_desc(MetalStageKind::TranslucentPerPixelSort),
                metal_stage_desc(MetalStageKind::RenderToTextureReadback),
            ],
        })
    }

    /// Derive a minimal ordered Metal pipeline specification from `list`.
    ///
    /// # Errors
    ///
    /// Returns any validation error from [`DrawList::validate`].
    pub fn for_draw_list(
        list: &DrawList,
        per_pixel_translucent_sort: bool,
        rtt_readback: bool,
    ) -> Result<Self, Draw3dError> {
        list.validate()?;
        let has_opaque = list.has_pass(DrawPassKind::Opaque);
        let has_modifier = list.has_pass(DrawPassKind::ModifierVolume);
        let has_punch_through = list.has_pass(DrawPassKind::PunchThrough);
        let has_translucent = list.has_pass(DrawPassKind::Translucent);

        let mut stages = Vec::new();
        if has_opaque {
            stages.push(metal_stage_desc(MetalStageKind::Opaque));
        }
        if has_modifier {
            stages.push(metal_stage_desc(MetalStageKind::ModifierVolume));
        }
        if has_punch_through {
            stages.push(metal_stage_desc(MetalStageKind::PunchThrough));
        }
        if has_translucent {
            let kind = if per_pixel_translucent_sort {
                MetalStageKind::TranslucentPerPixelSort
            } else {
                MetalStageKind::TranslucentSubmissionOrder
            };
            stages.push(metal_stage_desc(kind));
        }
        if rtt_readback {
            stages.push(metal_stage_desc(MetalStageKind::RenderToTextureReadback));
        }

        Ok(Self {
            target: list.target(),
            per_pixel_translucent_sort: has_translucent && per_pixel_translucent_sort,
            modifier_volumes: has_modifier,
            rtt_readback,
            stages,
        })
    }
}

/// Probed capabilities of a host Metal device (pure data, cross-platform).
#[allow(clippy::struct_excessive_bools)] // Independent Metal device feature bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetalDeviceCapabilities {
    pub available: bool,
    pub apple_silicon_tile_memory: bool,
    pub programmable_blending: bool,
    pub float32_depth_stencil: bool,
    pub max_texture_dim: u32,
    pub max_scale: InternalScale,
    pub device_name: &'static str,
}

impl MetalDeviceCapabilities {
    /// Unavailable placeholder returned on non-macOS hosts or headless CI.
    pub const UNAVAILABLE: Self = Self {
        available: false,
        apple_silicon_tile_memory: false,
        programmable_blending: false,
        float32_depth_stencil: false,
        max_texture_dim: 0,
        max_scale: InternalScale::NATIVE,
        device_name: "unavailable",
    };

    /// Reference Apple Silicon capability profile (e.g. M1/M2/M3/M4 family).
    pub const APPLE_SILICON_REFERENCE: Self = Self {
        available: true,
        apple_silicon_tile_memory: true,
        programmable_blending: true,
        float32_depth_stencil: true,
        max_texture_dim: 16_384,
        max_scale: InternalScale(InternalScale::MAX),
        device_name: "Apple Silicon (reference profile)",
    };
}

/// Platform-neutral probe trait for querying host Metal capabilities.
pub trait MetalProbe {
    /// Return the probed capabilities of the host Metal device.
    fn probe(&self) -> MetalDeviceCapabilities;
}

/// Deterministic probe that always reports no Metal device available.
///
/// Used on Linux/Windows builds, headless CI, and fallback verification tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullMetalProbe;

impl MetalProbe for NullMetalProbe {
    fn probe(&self) -> MetalDeviceCapabilities {
        MetalDeviceCapabilities::UNAVAILABLE
    }
}

/// Deterministic probe returning a fixed [`MetalDeviceCapabilities`] snapshot.
#[derive(Clone, Copy, Debug)]
pub struct StaticMetalProbe(pub MetalDeviceCapabilities);

impl MetalProbe for StaticMetalProbe {
    fn probe(&self) -> MetalDeviceCapabilities {
        self.0
    }
}

/// Explicit reason why Metal negotiation selected the software reference path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetalFallbackReason {
    /// `ExecutionProfile::Exact` mandates the software reference model.
    ExactProfileRequiresSoftware,
    /// Pipeline target description has invalid or overflowing dimensions.
    InvalidTarget,
    /// No Metal device is available on this host.
    NoMetalDevice,
    /// Device lacks 32-bit float depth + stencil support required for `1/W` ISP
    /// and modifier volumes.
    MissingFloat32DepthStencil,
    /// Device lacks tile memory / imageblock programmable blending needed for
    /// exact per-pixel translucent sorting.
    MissingTileMemoryForPerPixelSort,
    /// Requested internal scale exceeds the device limit.
    ScaleExceedsDeviceLimit {
        requested: InternalScale,
        max: InternalScale,
    },
    /// Scaled render target exceeds the device's maximum texture dimension.
    TargetExceedsDeviceLimit { requested: u32, max: u32 },
}

/// Result of negotiating a [`MetalPipelineSpec`] against a [`MetalProbe`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetalBackendPlan {
    pub selected_backend: BackendKind,
    pub pipeline: MetalPipelineSpec,
    pub fallback_reason: Option<MetalFallbackReason>,
    pub device_name: &'static str,
}

impl MetalBackendPlan {
    /// Negotiate whether `pipeline` can run on Metal or must fall back to
    /// [`BackendKind::SoftwareReference`].
    ///
    /// When `exact_profile` is `true`, negotiation always selects
    /// [`BackendKind::SoftwareReference`] (ADR-0060 §5, ADR-0076 §2).
    #[must_use]
    pub fn negotiate(
        probe: &dyn MetalProbe,
        pipeline: MetalPipelineSpec,
        exact_profile: bool,
    ) -> Self {
        let caps = probe.probe();
        if exact_profile {
            return Self::fallback(
                pipeline,
                MetalFallbackReason::ExactProfileRequiresSoftware,
                caps.device_name,
            );
        }
        if !caps.available {
            return Self::fallback(
                pipeline,
                MetalFallbackReason::NoMetalDevice,
                caps.device_name,
            );
        }
        if !caps.float32_depth_stencil {
            return Self::fallback(
                pipeline,
                MetalFallbackReason::MissingFloat32DepthStencil,
                caps.device_name,
            );
        }
        if pipeline.per_pixel_translucent_sort
            && !(caps.apple_silicon_tile_memory && caps.programmable_blending)
        {
            return Self::fallback(
                pipeline,
                MetalFallbackReason::MissingTileMemoryForPerPixelSort,
                caps.device_name,
            );
        }
        if pipeline.target.scale > caps.max_scale {
            let requested = pipeline.target.scale;
            return Self::fallback(
                pipeline,
                MetalFallbackReason::ScaleExceedsDeviceLimit {
                    requested,
                    max: caps.max_scale,
                },
                caps.device_name,
            );
        }
        let Ok((scaled_width, scaled_height)) = pipeline.target.scaled_dimensions() else {
            return Self::fallback(
                pipeline,
                MetalFallbackReason::InvalidTarget,
                caps.device_name,
            );
        };
        let max_dim = scaled_width.max(scaled_height);
        if max_dim > caps.max_texture_dim {
            return Self::fallback(
                pipeline,
                MetalFallbackReason::TargetExceedsDeviceLimit {
                    requested: max_dim,
                    max: caps.max_texture_dim,
                },
                caps.device_name,
            );
        }
        Self {
            selected_backend: BackendKind::Metal,
            pipeline,
            fallback_reason: None,
            device_name: caps.device_name,
        }
    }

    const fn fallback(
        pipeline: MetalPipelineSpec,
        reason: MetalFallbackReason,
        device_name: &'static str,
    ) -> Self {
        Self {
            selected_backend: BackendKind::SoftwareReference,
            pipeline,
            fallback_reason: Some(reason),
            device_name,
        }
    }

    /// Return `true` when Metal was selected with no fallback.
    #[must_use]
    pub const fn uses_metal(&self) -> bool {
        matches!(self.selected_backend, BackendKind::Metal)
    }
}

/// Deterministic CPU bring-up fallback implementation of [`GpuDraw3dBackend`].
///
/// Handles untextured `Rgba8888` opaque, punch-through, and submission-order
/// translucent draws for cross-platform contract verification (`K-07`). It
/// explicitly rejects unsupported features (modifier volumes, textured draws,
/// non-zero vertex offset colours, and non-`Rgba8888` target formats) rather
/// than silently dropping them; full `PowerVR2` parity lives in `top-pvr2`.
#[derive(Clone, Copy, Debug)]
pub struct SoftwareFallbackBackend {
    max_scale: InternalScale,
    max_target_dim: u32,
}

impl SoftwareFallbackBackend {
    /// Default maximum target dimension (`4096x4096`).
    pub const DEFAULT_MAX_TARGET_DIM: u32 = 4096;

    /// Construct a software fallback backend with explicit limits.
    #[must_use]
    pub const fn new(max_scale: InternalScale, max_target_dim: u32) -> Self {
        Self {
            max_scale,
            max_target_dim,
        }
    }

    /// Execute `list` with an optional texture binding table and synchronously
    /// read back the rendered RGBA8 frame.
    ///
    /// When `textures` is `None`, any command with `texture_id: Some(_)` or any
    /// non-zero vertex offset colour is explicitly rejected with
    /// [`Draw3dError::UnsupportedFeature`]. When `textures` is `Some(_)`, every
    /// referenced `texture_id` must resolve to a valid RGBA8 texture.
    ///
    /// # Errors
    ///
    /// Returns a [`Draw3dError`] if `list` fails validation, exceeds backend
    /// limits, uses an unsupported pass/format, or references an unknown or
    /// malformed texture.
    pub fn submit_and_readback_with_textures(
        &mut self,
        list: &DrawList,
        textures: Option<&dyn TextureBindingLookup>,
    ) -> Result<ReadbackFrame, Draw3dError> {
        list.validate()?;
        let (width, height) = self.caps().check_target(list.target())?;
        if list.target().pixel_format != TargetPixelFormat::Rgba8888 {
            return Err(Draw3dError::UnsupportedPixelFormat(
                list.target().pixel_format,
            ));
        }
        for &cmd in list.commands() {
            if cmd.pass == DrawPassKind::ModifierVolume {
                return Err(Draw3dError::UnsupportedPass(cmd.pass));
            }
            if let Some(texture_id) = cmd.texture_id {
                let Some(store) = textures else {
                    return Err(Draw3dError::UnsupportedFeature("textured draws"));
                };
                let bound = store
                    .lookup_texture(texture_id)
                    .ok_or(Draw3dError::UnknownTexture { texture_id })?;
                let expected = expected_rgba8_len(bound.width, bound.height)
                    .map_err(|_| Draw3dError::InvalidTextureData { texture_id })?;
                if bound.rgba8.len() != expected {
                    return Err(Draw3dError::InvalidTextureData { texture_id });
                }
            }
        }
        if textures.is_none()
            && list
                .vertices()
                .iter()
                .any(|v| v.offset_color != [0, 0, 0, 0])
        {
            return Err(Draw3dError::UnsupportedFeature(
                "non-zero vertex offset colour",
            ));
        }
        let mut frame = ReadbackFrame::filled(width, height, list.clear_color())?;
        let pixel_count = frame.rgba8.len() / 4;
        let mut depth_buf = vec![list.clear_depth(); pixel_count];
        let scale = f64::from(list.target().scale.factor());

        for &cmd in list.commands() {
            let start = usize::try_from(cmd.first_index).unwrap_or(0);
            let count = usize::try_from(cmd.index_count).unwrap_or(0);
            let indices = &list.indices()[start..start + count];
            let clip = scaled_clip_bounds(cmd.clip, list.target().scale.factor(), width, height);
            let bound = cmd
                .texture_id
                .and_then(|id| textures.and_then(|store| store.lookup_texture(id)));
            for tri in indices.chunks_exact(3) {
                let verts = [
                    list.vertices()[tri[0] as usize],
                    list.vertices()[tri[1] as usize],
                    list.vertices()[tri[2] as usize],
                ];
                rasterize_triangle(
                    &mut frame,
                    &mut depth_buf,
                    verts,
                    scale,
                    clip,
                    cmd,
                    bound,
                    textures.is_some(),
                );
            }
        }
        Ok(frame)
    }
}

impl Default for SoftwareFallbackBackend {
    fn default() -> Self {
        Self {
            max_scale: InternalScale(InternalScale::MAX),
            max_target_dim: Self::DEFAULT_MAX_TARGET_DIM,
        }
    }
}

impl GpuDraw3dBackend for SoftwareFallbackBackend {
    fn caps(&self) -> BackendCaps {
        BackendCaps {
            kind: BackendKind::SoftwareReference,
            max_scale: self.max_scale,
            max_target_dim: self.max_target_dim,
            supports_modifier_volumes: false,
            supports_per_pixel_sort: false,
            supports_rtt_readback: true,
            exact_pvr2_parity: false,
        }
    }

    fn submit_and_readback(&mut self, list: &DrawList) -> Result<ReadbackFrame, Draw3dError> {
        self.submit_and_readback_with_textures(list, None)
    }
}

/// Bridge that pairs a negotiated [`MetalBackendPlan`] with a deterministic
/// [`SoftwareFallbackBackend`] when Metal is unavailable or disallowed.
#[derive(Debug)]
pub struct MetalFallbackBridge {
    plan: MetalBackendPlan,
    software: SoftwareFallbackBackend,
}

impl MetalFallbackBridge {
    /// Negotiate a bridge from `probe` and `pipeline`.
    ///
    /// When `exact_profile` is `true`, the fallback backend is capped at
    /// [`InternalScale::NATIVE`] (`1x`) so scaled draw lists are rejected.
    #[must_use]
    pub fn negotiate(
        probe: &dyn MetalProbe,
        pipeline: MetalPipelineSpec,
        exact_profile: bool,
    ) -> Self {
        let plan = MetalBackendPlan::negotiate(probe, pipeline, exact_profile);
        let software = if exact_profile {
            SoftwareFallbackBackend::new(
                InternalScale::NATIVE,
                SoftwareFallbackBackend::DEFAULT_MAX_TARGET_DIM,
            )
        } else {
            SoftwareFallbackBackend::default()
        };
        Self { plan, software }
    }

    /// Return the negotiated backend plan.
    #[must_use]
    pub const fn plan(&self) -> &MetalBackendPlan {
        &self.plan
    }
}

impl GpuDraw3dBackend for MetalFallbackBridge {
    fn caps(&self) -> BackendCaps {
        self.software.caps()
    }

    fn submit_and_readback(&mut self, list: &DrawList) -> Result<ReadbackFrame, Draw3dError> {
        if self.plan.uses_metal() {
            return Err(Draw3dError::BackendUnavailable(
                "live Metal execution requires the host top-gfx-metal device crate",
            ));
        }
        if self.plan.pipeline.per_pixel_translucent_sort
            && !self.software.caps().supports_per_pixel_sort
        {
            return Err(Draw3dError::UnsupportedFeature(
                "per-pixel translucent sorting",
            ));
        }
        self.software.submit_and_readback(list)
    }
}

fn scaled_clip_bounds(
    clip: Option<Rect>,
    scale: u8,
    width: u32,
    height: u32,
) -> (u32, u32, u32, u32) {
    if let Some(rect) = clip {
        let factor = u32::from(scale);
        let min_x = rect.x.saturating_mul(factor).min(width);
        let min_y = rect.y.saturating_mul(factor).min(height);
        let max_x = rect
            .x
            .saturating_add(rect.width)
            .saturating_mul(factor)
            .min(width);
        let max_y = rect
            .y
            .saturating_add(rect.height)
            .saturating_mul(factor)
            .min(height);
        (min_x, min_y, max_x, max_y)
    } else {
        (0, 0, width, height)
    }
}

fn edge_fn(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::too_many_arguments
)]
fn rasterize_triangle(
    frame: &mut ReadbackFrame,
    depth_buf: &mut [f32],
    mut verts: [Vertex3d; 3],
    scale: f64,
    clip: (u32, u32, u32, u32),
    cmd: DrawCommand,
    bound: Option<BoundTextureRef<'_>>,
    perspective_color: bool,
) {
    let mut pts = verts.map(|v| {
        [
            f64::from(v.position[0]) * scale,
            f64::from(v.position[1]) * scale,
        ]
    });
    let mut area = edge_fn(pts[0], pts[1], pts[2]);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    let culled = match cmd.cull {
        CullMode::None => false,
        CullMode::Front => area > 0.0,
        CullMode::Back => area < 0.0,
    };
    if culled {
        return;
    }
    if area < 0.0 {
        verts.swap(1, 2);
        pts.swap(1, 2);
        area = -area;
    }
    let edges = [(1, 2), (2, 0), (0, 1)];
    let top_left = edges
        .map(|(i, j)| pts[j][1] < pts[i][1] || (pts[j][1] == pts[i][1] && pts[j][0] > pts[i][0]));
    let (start_x, start_y, end_x, end_y) = triangle_bounds(pts, clip);

    let depths = verts.map(|v| f64::from(v.position[2]));
    let base_colors = verts.map(|v| v.base_color);
    let offset_colors = verts.map(|v| v.offset_color);
    let uvs = verts.map(|v| v.uv);

    for y in start_y..end_y {
        for x in start_x..end_x {
            let sample = [f64::from(x) + 0.5, f64::from(y) + 0.5];
            let weights = edges.map(|(i, j)| edge_fn(pts[i], pts[j], sample));
            if (0..3).any(|i| weights[i] < 0.0 || (weights[i] == 0.0 && !top_left[i])) {
                continue;
            }
            let z = ((weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2])
                / area) as f32;
            let pixel_idx = (y as usize) * (frame.width as usize) + (x as usize);
            if !cmd.depth_compare.passes(z, depth_buf[pixel_idx]) {
                continue;
            }
            let Some(src) = shade_fragment(
                base_colors,
                offset_colors,
                uvs,
                depths,
                weights,
                area,
                cmd,
                bound,
                perspective_color,
            ) else {
                continue;
            };
            if cmd.depth_write {
                depth_buf[pixel_idx] = z;
            }
            let byte_idx = pixel_idx * 4;
            let dst = [
                frame.rgba8[byte_idx],
                frame.rgba8[byte_idx + 1],
                frame.rgba8[byte_idx + 2],
                frame.rgba8[byte_idx + 3],
            ];
            let blended = apply_blend(src, dst, cmd.blend);
            frame.rgba8[byte_idx..byte_idx + 4].copy_from_slice(&blended);
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn triangle_bounds(pts: [[f64; 2]; 3], clip: (u32, u32, u32, u32)) -> (u32, u32, u32, u32) {
    let (clip_min_x, clip_min_y, clip_max_x, clip_max_y) = clip;
    let min_x = pts[0][0].min(pts[1][0]).min(pts[2][0]).floor().max(0.0) as u32;
    let min_y = pts[0][1].min(pts[1][1]).min(pts[2][1]).floor().max(0.0) as u32;
    let max_x = pts[0][0].max(pts[1][0]).max(pts[2][0]).ceil().max(0.0) as u32;
    let max_y = pts[0][1].max(pts[1][1]).max(pts[2][1]).ceil().max(0.0) as u32;
    (
        min_x.max(clip_min_x),
        min_y.max(clip_min_y),
        max_x.min(clip_max_x),
        max_y.min(clip_max_y),
    )
}

#[allow(clippy::too_many_arguments)]
fn shade_fragment(
    base_colors: [[u8; 4]; 3],
    offset_colors: [[u8; 4]; 3],
    uvs: [[f32; 2]; 3],
    depths: [f64; 3],
    weights: [f64; 3],
    area: f64,
    cmd: DrawCommand,
    bound: Option<BoundTextureRef<'_>>,
    perspective_color: bool,
) -> Option<[u8; 4]> {
    let base = interpolate_rgba(base_colors, depths, weights, area, perspective_color);
    let mut src = if let Some(tex) = bound {
        let uv = interpolate_uv(uvs, depths, weights, area);
        let texel = sample_bound_texture(tex, uv);
        let offset = interpolate_rgba(offset_colors, depths, weights, area, perspective_color);
        combine_texel_rgba(tex.sampler.combine, base, texel, offset)
    } else {
        base
    };
    if cmd.pass == DrawPassKind::PunchThrough {
        if src[3] < cmd.alpha_ref {
            return None;
        }
        if !cmd.blend.enabled {
            src[3] = 255;
        }
    }
    Some(src)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]
fn interpolate_rgba(
    colors: [[u8; 4]; 3],
    depths: [f64; 3],
    weights: [f64; 3],
    area: f64,
    perspective: bool,
) -> [u8; 4] {
    let uniform_z = depths[0] == depths[1] && depths[1] == depths[2];
    let denom = if !perspective || uniform_z {
        area
    } else {
        weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2]
    };
    let use_affine = !perspective || uniform_z || denom == 0.0 || !denom.is_finite();
    std::array::from_fn(|ch| {
        let val = if use_affine {
            (weights[0] * f64::from(colors[0][ch])
                + weights[1] * f64::from(colors[1][ch])
                + weights[2] * f64::from(colors[2][ch]))
                / area
        } else {
            (weights[0] * f64::from(colors[0][ch]) * depths[0]
                + weights[1] * f64::from(colors[1][ch]) * depths[1]
                + weights[2] * f64::from(colors[2][ch]) * depths[2])
                / denom
        };
        val.round().clamp(0.0, 255.0) as u8
    })
}

#[allow(clippy::float_cmp)]
fn interpolate_uv(uvs: [[f32; 2]; 3], depths: [f64; 3], weights: [f64; 3], area: f64) -> [f64; 2] {
    let uniform_z = depths[0] == depths[1] && depths[1] == depths[2];
    let denom = if uniform_z {
        area
    } else {
        weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2]
    };
    let use_affine = uniform_z || denom == 0.0 || !denom.is_finite();
    std::array::from_fn(|axis| {
        if use_affine {
            (weights[0] * f64::from(uvs[0][axis])
                + weights[1] * f64::from(uvs[1][axis])
                + weights[2] * f64::from(uvs[2][axis]))
                / area
        } else {
            (weights[0] * f64::from(uvs[0][axis]) * depths[0]
                + weights[1] * f64::from(uvs[1][axis]) * depths[1]
                + weights[2] * f64::from(uvs[2][axis]) * depths[2])
                / denom
        }
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn fixed_texel_coord(coord: f64, size: u32, half_texel_offset: bool) -> i32 {
    let scaled = (coord as f32) * (size as f32) * 256.0_f32;
    let moved = if half_texel_offset {
        scaled - 127.0_f32
    } else {
        scaled
    };
    if moved.is_nan() {
        0
    } else {
        moved.clamp(-2_147_483_648.0_f32, 2_147_483_520.0_f32) as i32
    }
}

fn address_texel(pos: i32, size: u32, mode: TextureAddressMode) -> u32 {
    let last = size - 1;
    match mode {
        TextureAddressMode::Clamp => u32::try_from(pos).unwrap_or(0).min(last),
        TextureAddressMode::Repeat => {
            if size.is_power_of_two() {
                u32::from_ne_bytes(pos.to_ne_bytes()) & last
            } else {
                let s = i64::from(size);
                u32::try_from(i64::from(pos).rem_euclid(s)).unwrap_or(0)
            }
        }
        TextureAddressMode::Mirror => {
            if size.is_power_of_two() {
                let p = u32::from_ne_bytes(pos.to_ne_bytes());
                if p & size != 0 { !p & last } else { p & last }
            } else {
                let s = i64::from(size);
                let period = s * 2;
                let wrapped = i64::from(pos).rem_euclid(period);
                let idx = if wrapped >= s {
                    period - 1 - wrapped
                } else {
                    wrapped
                };
                u32::try_from(idx).unwrap_or(0)
            }
        }
    }
}

fn fetch_bound_rgba8(tex: BoundTextureRef<'_>, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y as usize) * (tex.width as usize) + (x as usize)) * 4;
    [
        tex.rgba8[offset],
        tex.rgba8[offset + 1],
        tex.rgba8[offset + 2],
        tex.rgba8[offset + 3],
    ]
}

fn sample_bound_texture(tex: BoundTextureRef<'_>, uv: [f64; 2]) -> [u8; 4] {
    let sampler = tex.sampler;
    let u_fixed = fixed_texel_coord(uv[0], tex.width, sampler.half_texel_offset);
    let v_fixed = fixed_texel_coord(uv[1], tex.height, sampler.half_texel_offset);
    let fetch = |dx: i32, dy: i32| {
        let tx = address_texel(
            (u_fixed >> 8).saturating_add(dx),
            tex.width,
            sampler.address_u,
        );
        let ty = address_texel(
            (v_fixed >> 8).saturating_add(dy),
            tex.height,
            sampler.address_v,
        );
        fetch_bound_rgba8(tex, tx, ty)
    };
    let mut color = match sampler.filter {
        TextureFilter3d::Point => fetch(0, 0),
        TextureFilter3d::Bilinear | TextureFilter3d::Trilinear => {
            let texels = [fetch(0, 0), fetch(1, 0), fetch(0, 1), fetch(1, 1)];
            let right = u_fixed.rem_euclid(256);
            let down = v_fixed.rem_euclid(256);
            let left = 256 - right;
            let up = 256 - down;
            let weights = [left * up, right * up, left * down, right * down];
            std::array::from_fn(|ch| {
                let sum: i32 = texels
                    .iter()
                    .zip(weights)
                    .map(|(t, w)| i32::from(t[ch]) * w)
                    .sum();
                u8::try_from((sum >> 16).clamp(0, 255)).unwrap_or(0xFF)
            })
        }
    };
    if sampler.ignore_texture_alpha {
        color[3] = 255;
    }
    color
}

fn pvr2_scaled(value: u8, factor: u8) -> u32 {
    let factor = u32::from(factor);
    u32::from(value) * (factor + (factor >> 7))
}

fn pvr2_product(value: u8, factor: u8) -> u8 {
    u8::try_from(pvr2_scaled(value, factor) >> 8).unwrap_or(0xFF)
}

fn pvr2_mix(one: u8, other: u8, factor: u8) -> u8 {
    u8::try_from((pvr2_scaled(one, factor) + pvr2_scaled(other, !factor)) >> 8).unwrap_or(0xFF)
}

fn combine_texel_rgba(
    mode: TextureCombineMode,
    base: [u8; 4],
    texel: [u8; 4],
    offset: [u8; 4],
) -> [u8; 4] {
    let alpha = match mode {
        TextureCombineMode::Decal | TextureCombineMode::Modulate => texel[3],
        TextureCombineMode::DecalAlpha => base[3],
        TextureCombineMode::ModulateAlpha => pvr2_product(texel[3], base[3]),
    };
    let channel = |idx: usize| {
        let mixed = match mode {
            TextureCombineMode::Decal => texel[idx],
            TextureCombineMode::Modulate | TextureCombineMode::ModulateAlpha => {
                pvr2_product(texel[idx], base[idx])
            }
            TextureCombineMode::DecalAlpha => pvr2_mix(texel[idx], base[idx], texel[3]),
        };
        mixed.saturating_add(offset[idx])
    };
    [channel(0), channel(1), channel(2), alpha]
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn apply_blend(src: [u8; 4], dst: [u8; 4], state: BlendState) -> [u8; 4] {
    if !state.enabled {
        return src;
    }
    let factor = |f: BlendFactor, ch: usize| -> f64 {
        match f {
            BlendFactor::Zero => 0.0,
            BlendFactor::One => 1.0,
            BlendFactor::SrcAlpha => f64::from(src[3]) / 255.0,
            BlendFactor::OneMinusSrcAlpha => 1.0 - f64::from(src[3]) / 255.0,
            BlendFactor::DstAlpha => f64::from(dst[3]) / 255.0,
            BlendFactor::OneMinusDstAlpha => 1.0 - f64::from(dst[3]) / 255.0,
            BlendFactor::SrcColor => f64::from(src[ch]) / 255.0,
            BlendFactor::OneMinusSrcColor => 1.0 - f64::from(src[ch]) / 255.0,
            BlendFactor::DstColor => f64::from(dst[ch]) / 255.0,
            BlendFactor::OneMinusDstColor => 1.0 - f64::from(dst[ch]) / 255.0,
        }
    };
    std::array::from_fn(|ch| {
        let s = f64::from(src[ch]) * factor(state.src_factor, ch);
        let d = f64::from(dst[ch]) * factor(state.dst_factor, ch);
        (s + d).round().clamp(0.0, 255.0) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_triangle_command(first_index: u32, index_count: u32) -> DrawCommand {
        DrawCommand {
            pass: DrawPassKind::Opaque,
            blend: BlendState::REPLACE,
            depth_compare: DepthCompare::GreaterOrEqual,
            depth_write: true,
            cull: CullMode::None,
            first_index,
            index_count,
            texture_id: None,
            clip: None,
            alpha_ref: 0,
        }
    }

    fn full_screen_list(target: TargetDesc, color: [u8; 4]) -> DrawList {
        let w = f32::from(u16::try_from(target.width).unwrap());
        let h = f32::from(u16::try_from(target.height).unwrap());
        let mut builder = DrawListBuilder::new(target);
        let v0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, color))
            .unwrap();
        let v1 = builder
            .push_vertex(Vertex3d::colored(w, 0.0, 1.0, color))
            .unwrap();
        let v2 = builder
            .push_vertex(Vertex3d::colored(w, h, 1.0, color))
            .unwrap();
        let v3 = builder
            .push_vertex(Vertex3d::colored(0.0, h, 1.0, color))
            .unwrap();
        let first = builder.push_triangle(v0, v1, v2).unwrap();
        let _ = builder.push_triangle(v0, v2, v3).unwrap();
        builder.push_command(sample_triangle_command(first, 6));
        builder.build().unwrap()
    }

    #[test]
    fn internal_scale_validates_bounds_and_exact_compatibility() {
        assert_eq!(InternalScale::new(0), Err(Draw3dError::InvalidScale(0)));
        assert_eq!(InternalScale::new(9), Err(Draw3dError::InvalidScale(9)));
        assert_eq!(InternalScale::new(255), Err(Draw3dError::InvalidScale(255)));

        let native = InternalScale::new(1).unwrap();
        assert_eq!(native, InternalScale::NATIVE);
        assert!(native.is_exact_compatible());
        assert_eq!(native.factor(), 1);
        assert_eq!(native.to_string(), "1x");

        for factor in 2..=8 {
            let scale = InternalScale::new(factor).unwrap();
            assert!(!scale.is_exact_compatible());
            assert_eq!(scale.factor(), factor);
            assert_eq!(scale.scale_dimension(320), Some(320 * u32::from(factor)));
        }
        assert_eq!(
            InternalScale::new(2).unwrap().scale_dimension(u32::MAX),
            None
        );
    }

    #[test]
    fn target_desc_rejects_zero_and_overflow_dimensions() {
        assert_eq!(
            TargetDesc::native_rgba8(0, 480).validate(),
            Err(Draw3dError::InvalidTargetDimensions {
                width: 0,
                height: 480,
            })
        );
        assert_eq!(
            TargetDesc::native_rgba8(640, 0).validate(),
            Err(Draw3dError::InvalidTargetDimensions {
                width: 640,
                height: 0,
            })
        );
        let overflow = TargetDesc::new(
            u32::MAX,
            4,
            InternalScale::new(2).unwrap(),
            TargetPixelFormat::Rgba8888,
        );
        assert_eq!(
            overflow.validate(),
            Err(Draw3dError::TargetSizeOverflow {
                width: u32::MAX,
                height: 4,
                scale: 2,
            })
        );
        // 0x8000_0000 * 0x4000_0000 * 4 = 2^63 (> isize::MAX on 64-bit hosts).
        let isize_overflow = TargetDesc::native_rgba8(0x8000_0000, 0x4000_0000);
        assert_eq!(
            isize_overflow.validate(),
            Err(Draw3dError::TargetSizeOverflow {
                width: 0x8000_0000,
                height: 0x4000_0000,
                scale: 1,
            })
        );
        assert_eq!(
            ReadbackFrame::filled(0x8000_0000, 0x4000_0000, [0, 0, 0, 255]),
            Err(Draw3dError::TargetSizeOverflow {
                width: 0x8000_0000,
                height: 0x4000_0000,
                scale: 1,
            })
        );
        let valid = TargetDesc::new(
            640,
            480,
            InternalScale::new(2).unwrap(),
            TargetPixelFormat::Rgb565,
        );
        assert_eq!(valid.scaled_dimensions(), Ok((1280, 960)));
        assert_eq!(
            TargetPixelFormat::from(PixelFormat::Rgb565).bytes_per_pixel(),
            2
        );
    }

    #[test]
    fn draw_list_validation_catches_malformed_inputs() {
        let target = TargetDesc::native_rgba8(16, 16);
        let valid_verts = vec![
            Vertex3d::colored(0.0, 0.0, 1.0, [255, 0, 0, 255]),
            Vertex3d::colored(8.0, 0.0, 1.0, [0, 255, 0, 255]),
            Vertex3d::colored(0.0, 8.0, 1.0, [0, 0, 255, 255]),
        ];

        assert_eq!(
            DrawList::new(target, [0, 0, 0, 255], f32::NAN, vec![], vec![], vec![]),
            Err(Draw3dError::NonFiniteClearDepth)
        );

        let mut bad_verts = valid_verts.clone();
        bad_verts[1].position[0] = f32::INFINITY;
        assert_eq!(
            DrawList::new(target, [0, 0, 0, 255], 0.0, bad_verts, vec![], vec![]),
            Err(Draw3dError::NonFiniteVertex { vertex_index: 1 })
        );

        assert_eq!(
            DrawList::new(
                target,
                [0, 0, 0, 255],
                0.0,
                valid_verts.clone(),
                vec![0, 1, 2],
                vec![sample_triangle_command(0, 2)],
            ),
            Err(Draw3dError::InvalidIndexCount {
                command_index: 0,
                count: 2,
            })
        );

        assert_eq!(
            DrawList::new(
                target,
                [0, 0, 0, 255],
                0.0,
                valid_verts.clone(),
                vec![0, 1, 2],
                vec![sample_triangle_command(3, 3)],
            ),
            Err(Draw3dError::IndexRangeOutOfBounds {
                command_index: 0,
                end: 6,
                available: 3,
            })
        );

        assert_eq!(
            DrawList::new(
                target,
                [0, 0, 0, 255],
                0.0,
                valid_verts.clone(),
                vec![0, 1, 5],
                vec![sample_triangle_command(0, 3)],
            ),
            Err(Draw3dError::VertexIndexOutOfBounds {
                command_index: 0,
                vertex_index: 5,
                available: 3,
            })
        );

        let mut bad_clip = sample_triangle_command(0, 3);
        bad_clip.clip = Some(Rect {
            x: 10,
            y: 0,
            width: 8,
            height: 8,
        });
        assert_eq!(
            DrawList::new(
                target,
                [0, 0, 0, 255],
                0.0,
                valid_verts,
                vec![0, 1, 2],
                vec![bad_clip],
            ),
            Err(Draw3dError::InvalidClipRect { command_index: 0 })
        );
    }

    #[test]
    fn metal_negotiation_respects_exact_profile_and_capabilities() {
        let target = TargetDesc::native_rgba8(640, 480);
        let spec = MetalPipelineSpec::for_pvr2_exact(target).unwrap();
        assert_eq!(spec.stages.len(), 5);

        let exact_plan = MetalBackendPlan::negotiate(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            spec.clone(),
            true,
        );
        assert!(!exact_plan.uses_metal());
        assert_eq!(exact_plan.selected_backend, BackendKind::SoftwareReference);
        assert_eq!(
            exact_plan.fallback_reason,
            Some(MetalFallbackReason::ExactProfileRequiresSoftware)
        );

        let null_plan = MetalBackendPlan::negotiate(&NullMetalProbe, spec.clone(), false);
        assert!(!null_plan.uses_metal());
        assert_eq!(
            null_plan.fallback_reason,
            Some(MetalFallbackReason::NoMetalDevice)
        );

        let no_tile_caps = MetalDeviceCapabilities {
            apple_silicon_tile_memory: false,
            ..MetalDeviceCapabilities::APPLE_SILICON_REFERENCE
        };
        let no_tile_plan =
            MetalBackendPlan::negotiate(&StaticMetalProbe(no_tile_caps), spec.clone(), false);
        assert_eq!(
            no_tile_plan.fallback_reason,
            Some(MetalFallbackReason::MissingTileMemoryForPerPixelSort)
        );

        let ok_plan = MetalBackendPlan::negotiate(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            spec,
            false,
        );
        assert!(ok_plan.uses_metal());
        assert_eq!(ok_plan.selected_backend, BackendKind::Metal);
        assert_eq!(ok_plan.fallback_reason, None);

        let invalid_spec = MetalPipelineSpec {
            target: TargetDesc::native_rgba8(0, 480),
            per_pixel_translucent_sort: false,
            modifier_volumes: false,
            rtt_readback: false,
            stages: Vec::new(),
        };
        let invalid_plan = MetalBackendPlan::negotiate(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            invalid_spec,
            false,
        );
        assert!(!invalid_plan.uses_metal());
        assert_eq!(
            invalid_plan.fallback_reason,
            Some(MetalFallbackReason::InvalidTarget)
        );
    }

    #[test]
    fn software_fallback_bridge_renders_deterministically() {
        let target = TargetDesc::new(
            4,
            4,
            InternalScale::new(2).unwrap(),
            TargetPixelFormat::Rgba8888,
        );
        let list = full_screen_list(target, [0x12, 0x34, 0x56, 0xFF]);
        let spec = MetalPipelineSpec::for_draw_list(&list, false, false).unwrap();
        assert_eq!(spec.stages.len(), 1);
        assert_eq!(spec.stages[0].stage, MetalStageKind::Opaque);

        let mut bridge = MetalFallbackBridge::negotiate(&NullMetalProbe, spec, false);
        let frame = bridge.submit_and_readback(&list).unwrap();
        assert_eq!(frame.width, 8);
        assert_eq!(frame.height, 8);
        assert_eq!(frame.pixel(0, 0), Some([0x12, 0x34, 0x56, 0xFF]));
        assert_eq!(frame.pixel(7, 7), Some([0x12, 0x34, 0x56, 0xFF]));

        let mut direct_sw = SoftwareFallbackBackend::default();
        let ref_frame = direct_sw.submit_and_readback(&list).unwrap();
        let diff = crate::compare::compare_rgba8(
            &ref_frame.rgba8,
            &frame.rgba8,
            frame.width,
            frame.height,
            crate::compare::CompareMask::Full,
        )
        .unwrap();
        assert!(diff.exact_equal());
    }

    #[test]
    fn metal_bridge_reports_unavailable_without_device_executor() {
        let target = TargetDesc::native_rgba8(4, 4);
        let list = full_screen_list(target, [255, 0, 0, 255]);
        let spec = MetalPipelineSpec::for_draw_list(&list, false, false).unwrap();
        let mut bridge = MetalFallbackBridge::negotiate(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            spec,
            false,
        );
        assert!(bridge.plan().uses_metal());
        assert!(matches!(
            bridge.submit_and_readback(&list),
            Err(Draw3dError::BackendUnavailable(_))
        ));
    }

    #[test]
    fn software_fallback_honors_depth_punch_through_and_clip() {
        let target = TargetDesc::native_rgba8(4, 4);
        let mut builder = DrawListBuilder::new(target).clear_color([0, 0, 0, 255]);
        // Far opaque red quad covering full target at depth 0.5.
        let r0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 0.5, [200, 0, 0, 255]))
            .unwrap();
        let r1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.5, [200, 0, 0, 255]))
            .unwrap();
        let r2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 0.5, [200, 0, 0, 255]))
            .unwrap();
        let r3 = builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 0.5, [200, 0, 0, 255]))
            .unwrap();
        let red_first = builder.push_triangle(r0, r1, r2).unwrap();
        let _ = builder.push_triangle(r0, r2, r3).unwrap();
        builder.push_command(sample_triangle_command(red_first, 6));

        // Near punch-through green quad with alpha below threshold -> discarded.
        let g0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, [0, 200, 0, 100]))
            .unwrap();
        let g1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 1.0, [0, 200, 0, 100]))
            .unwrap();
        let g2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 1.0, [0, 200, 0, 100]))
            .unwrap();
        let green_first = builder.push_triangle(g0, g1, g2).unwrap();
        builder.push_command(DrawCommand {
            pass: DrawPassKind::PunchThrough,
            alpha_ref: 128,
            ..sample_triangle_command(green_first, 3)
        });

        // Near blue quad clipped to top-left 2x2.
        let b0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 0.9, [0, 0, 200, 255]))
            .unwrap();
        let b1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.9, [0, 0, 200, 255]))
            .unwrap();
        let b2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 0.9, [0, 0, 200, 255]))
            .unwrap();
        let b3 = builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 0.9, [0, 0, 200, 255]))
            .unwrap();
        let blue_first = builder.push_triangle(b0, b1, b2).unwrap();
        let _ = builder.push_triangle(b0, b2, b3).unwrap();
        builder.push_command(DrawCommand {
            clip: Some(Rect {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            }),
            ..sample_triangle_command(blue_first, 6)
        });

        let list = builder.build().unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        let frame = backend.submit_and_readback(&list).unwrap();
        assert_eq!(frame.pixel(0, 0), Some([0, 0, 200, 255]));
        assert_eq!(frame.pixel(1, 1), Some([0, 0, 200, 255]));
        assert_eq!(frame.pixel(2, 2), Some([200, 0, 0, 255]));
    }

    #[test]
    fn exact_metal_bridge_rejects_scaled_draw_lists_and_reports_honest_caps() {
        let native_target = TargetDesc::native_rgba8(4, 4);
        let native_list = full_screen_list(native_target, [10, 20, 30, 255]);
        let spec = MetalPipelineSpec::for_draw_list(&native_list, false, false).unwrap();
        let mut exact_bridge = MetalFallbackBridge::negotiate(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            spec,
            true,
        );
        let caps = exact_bridge.caps();
        assert_eq!(caps.max_scale, InternalScale::NATIVE);
        assert!(!caps.supports_modifier_volumes);
        assert!(!caps.supports_per_pixel_sort);
        assert!(!caps.exact_pvr2_parity);

        let scaled_target = TargetDesc::new(
            4,
            4,
            InternalScale::new(2).unwrap(),
            TargetPixelFormat::Rgba8888,
        );
        let scaled_list = full_screen_list(scaled_target, [10, 20, 30, 255]);
        assert_eq!(
            exact_bridge.submit_and_readback(&scaled_list),
            Err(Draw3dError::UnsupportedScale {
                requested: InternalScale::new(2).unwrap(),
                max_supported: InternalScale::NATIVE,
            })
        );
    }

    #[test]
    fn software_fallback_rejects_unsupported_features_explicitly() {
        let mut backend = SoftwareFallbackBackend::default();

        // Non-RGBA8 target format.
        let rgb565_list = full_screen_list(
            TargetDesc::new(4, 4, InternalScale::NATIVE, TargetPixelFormat::Rgb565),
            [255, 255, 255, 255],
        );
        assert_eq!(
            backend.submit_and_readback(&rgb565_list),
            Err(Draw3dError::UnsupportedPixelFormat(
                TargetPixelFormat::Rgb565
            ))
        );

        // Modifier-volume pass.
        let target = TargetDesc::native_rgba8(4, 4);
        let mut mod_builder = DrawListBuilder::new(target);
        let v0 = mod_builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let v1 = mod_builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let v2 = mod_builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let first = mod_builder.push_triangle(v0, v1, v2).unwrap();
        mod_builder.push_command(DrawCommand {
            pass: DrawPassKind::ModifierVolume,
            ..sample_triangle_command(first, 3)
        });
        assert_eq!(
            backend.submit_and_readback(&mod_builder.build().unwrap()),
            Err(Draw3dError::UnsupportedPass(DrawPassKind::ModifierVolume))
        );

        // Textured draw command.
        let mut tex_builder = DrawListBuilder::new(target);
        let t0 = tex_builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let t1 = tex_builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let t2 = tex_builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let tex_first = tex_builder.push_triangle(t0, t1, t2).unwrap();
        tex_builder.push_command(DrawCommand {
            texture_id: Some(7),
            ..sample_triangle_command(tex_first, 3)
        });
        assert_eq!(
            backend.submit_and_readback(&tex_builder.build().unwrap()),
            Err(Draw3dError::UnsupportedFeature("textured draws"))
        );

        // Non-zero vertex offset colour.
        let mut off_builder = DrawListBuilder::new(target);
        let mut v_off = Vertex3d::colored(0.0, 0.0, 1.0, [255, 255, 255, 255]);
        v_off.offset_color = [1, 0, 0, 0];
        let o0 = off_builder.push_vertex(v_off).unwrap();
        let o1 = off_builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let o2 = off_builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let off_first = off_builder.push_triangle(o0, o1, o2).unwrap();
        off_builder.push_command(sample_triangle_command(off_first, 3));
        assert_eq!(
            backend.submit_and_readback(&off_builder.build().unwrap()),
            Err(Draw3dError::UnsupportedFeature(
                "non-zero vertex offset colour"
            ))
        );
    }

    #[test]
    fn metal_bridge_rejects_per_pixel_sort_on_software_fallback() {
        let target = TargetDesc::native_rgba8(4, 4);
        let list = full_screen_list(target, [10, 20, 30, 255]);
        let spec = MetalPipelineSpec::for_pvr2_exact(target).unwrap();
        let mut bridge = MetalFallbackBridge::negotiate(&NullMetalProbe, spec, false);
        assert!(!bridge.plan().uses_metal());
        assert_eq!(
            bridge.submit_and_readback(&list),
            Err(Draw3dError::UnsupportedFeature(
                "per-pixel translucent sorting"
            ))
        );
    }

    struct SingleTexture {
        id: u64,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        sampler: TextureSampler3d,
    }

    impl TextureBindingLookup for SingleTexture {
        fn lookup_texture(&self, texture_id: u64) -> Option<BoundTextureRef<'_>> {
            (texture_id == self.id).then_some(BoundTextureRef {
                width: self.width,
                height: self.height,
                rgba8: &self.rgba8,
                sampler: self.sampler,
            })
        }
    }

    fn textured_quad_list(texture_id: u64) -> DrawList {
        let mut builder = DrawListBuilder::new(TargetDesc::native_rgba8(4, 4));
        let coords = [
            (0.0, 0.0, 0.0, 0.0),
            (4.0, 0.0, 1.0, 0.0),
            (4.0, 4.0, 1.0, 1.0),
            (0.0, 4.0, 0.0, 1.0),
        ];
        let ids: Vec<u32> = coords
            .into_iter()
            .map(|(x, y, u, v)| {
                builder
                    .push_vertex(Vertex3d {
                        position: [x, y, 1.0],
                        uv: [u, v],
                        base_color: [255, 255, 255, 255],
                        offset_color: [0, 0, 0, 0],
                    })
                    .unwrap()
            })
            .collect();
        let first = builder.push_triangle(ids[0], ids[1], ids[2]).unwrap();
        let _ = builder.push_triangle(ids[0], ids[2], ids[3]).unwrap();
        builder.push_command(DrawCommand {
            texture_id: Some(texture_id),
            ..sample_triangle_command(first, 6)
        });
        builder.build().unwrap()
    }

    #[test]
    fn software_fallback_with_textures_renders_bound_and_rejects_missing() {
        let list = textured_quad_list(42);
        let mut backend = SoftwareFallbackBackend::default();
        // Unbound call must reject textured draws per PR #5087.
        assert_eq!(
            backend.submit_and_readback(&list),
            Err(Draw3dError::UnsupportedFeature("textured draws"))
        );

        let missing = SingleTexture {
            id: 99,
            width: 2,
            height: 2,
            rgba8: vec![255; 16],
            sampler: TextureSampler3d::default(),
        };
        assert_eq!(
            backend.submit_and_readback_with_textures(&list, Some(&missing)),
            Err(Draw3dError::UnknownTexture { texture_id: 42 })
        );

        let malformed = SingleTexture {
            id: 42,
            width: 2,
            height: 2,
            rgba8: vec![255; 8],
            sampler: TextureSampler3d::default(),
        };
        assert_eq!(
            backend.submit_and_readback_with_textures(&list, Some(&malformed)),
            Err(Draw3dError::InvalidTextureData { texture_id: 42 })
        );

        let valid = SingleTexture {
            id: 42,
            width: 2,
            height: 2,
            rgba8: vec![
                255, 0, 0, 255, 0, 0, 255, 255, 255, 0, 0, 255, 0, 0, 255, 255,
            ],
            sampler: TextureSampler3d {
                combine: TextureCombineMode::Decal,
                ..TextureSampler3d::default()
            },
        };
        let frame = backend
            .submit_and_readback_with_textures(&list, Some(&valid))
            .unwrap();
        assert_eq!(frame.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(3, 3), Some([0, 0, 255, 255]));
    }

    #[test]
    fn software_fallback_unbound_preserves_affine_color_with_unequal_depths() {
        struct EmptyLookup;
        impl TextureBindingLookup for EmptyLookup {
            fn lookup_texture(&self, _: u64) -> Option<BoundTextureRef<'_>> {
                None
            }
        }

        let mut builder = DrawListBuilder::new(TargetDesc::native_rgba8(4, 4));
        let v0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, [200, 0, 0, 255]))
            .unwrap();
        let v1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.25, [0, 200, 0, 255]))
            .unwrap();
        let v2 = builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 0.25, [0, 0, 200, 255]))
            .unwrap();
        let first = builder.push_triangle(v0, v1, v2).unwrap();
        builder.push_command(sample_triangle_command(first, 3));
        let list = builder.build().unwrap();

        let mut backend = SoftwareFallbackBackend::default();
        // Unbound submit_and_readback preserves affine K-07 base-colour interpolation:
        // at (1.5, 1.5), barycentric weights are (0.25, 0.375, 0.375) -> [50, 75, 75, 255].
        let affine = backend.submit_and_readback(&list).unwrap();
        assert_eq!(affine.pixel(1, 1), Some([50, 75, 75, 255]));

        // Bound submit_and_readback_with_textures uses perspective-correct 1/W interpolation:
        // denom = 7/16 -> R = round(800/7) = 114, G = B = round(300/7) = 43.
        let perspective = backend
            .submit_and_readback_with_textures(&list, Some(&EmptyLookup))
            .unwrap();
        assert_eq!(perspective.pixel(1, 1), Some([114, 43, 43, 255]));
    }
}
