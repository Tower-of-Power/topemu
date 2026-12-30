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
//! The optional parallel path partitions the serial `run_tile_pass` model
//! by output rows. Tile passes read immutable inputs and earlier values of
//! the same pixel only. Each worker therefore runs all overlapping passes
//! in order. Immediate draws and the default single worker stay serial.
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

use std::cmp::Ordering;
use std::fmt;

pub use top_host_api::ExecutionProfile;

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

    /// Return `true` when this scale is allowed under `profile`.
    ///
    /// Per `ADR-0096` §3.3, internal resolution scaling above `1x` is a
    /// `Play`-only enhancement: [`ExecutionProfile::Play`] allows `1x..=8x`,
    /// while [`ExecutionProfile::Exact`] and [`ExecutionProfile::Fast`] allow
    /// only [`Self::NATIVE`] (`1x`).
    #[must_use]
    pub const fn is_allowed_in_profile(self, profile: ExecutionProfile) -> bool {
        matches!(profile, ExecutionProfile::Play) || self.is_exact_compatible()
    }

    /// Validate that this scale is permitted under `profile`, returning an
    /// explicit error rather than clamping or downgrading.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::ScaleRequiresPlayProfile`] when `profile` is not
    /// [`ExecutionProfile::Play`] and `self` exceeds `1x`.
    pub const fn validate_for_profile(
        self,
        profile: ExecutionProfile,
    ) -> Result<Self, Draw3dError> {
        if self.is_allowed_in_profile(profile) {
            Ok(self)
        } else {
            Err(Draw3dError::ScaleRequiresPlayProfile {
                scale: self,
                profile,
            })
        }
    }

    /// Multiply a native pixel dimension by this scale factor with overflow
    /// checking.
    #[must_use]
    pub fn scale_dimension(self, base: u32) -> Option<u32> {
        base.checked_mul(u32::from(self.0))
    }
}

/// Alias for [`InternalScale`] used by frontend internal-resolution options
/// (`GPU-07`, `DESK-04`).
pub type ResolutionScale = InternalScale;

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
    /// Read blend source from the secondary accumulation buffer instead of the
    /// shaded fragment colour (`PowerVR2` `TSP[25]`).
    pub src_select_secondary: bool,
    /// Write blend output to the secondary accumulation buffer instead of the
    /// primary accumulation buffer (`PowerVR2` `TSP[24]`).
    pub dst_select_secondary: bool,
}

impl BlendState {
    /// Blending disabled (`src` replaces `dst`).
    pub const REPLACE: Self = Self {
        enabled: false,
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::Zero,
        src_select_secondary: false,
        dst_select_secondary: false,
    };
    /// Standard straight-alpha blend (`src * src.a + dst * (1 - src.a)`).
    pub const ALPHA: Self = Self {
        enabled: true,
        src_factor: BlendFactor::SrcAlpha,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        src_select_secondary: false,
        dst_select_secondary: false,
    };
    /// Premultiplied-alpha blend (`src + dst * (1 - src.a)`).
    pub const PREMULTIPLIED: Self = Self {
        enabled: true,
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        src_select_secondary: false,
        dst_select_secondary: false,
    };
    /// Additive blend (`src + dst`).
    pub const ADDITIVE: Self = Self {
        enabled: true,
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
        src_select_secondary: false,
        dst_select_secondary: false,
    };

    /// Select primary vs secondary accumulation buffers for blend source and
    /// destination (`PowerVR2` `TSP[25:24]`).
    #[must_use]
    pub const fn with_accumulators(mut self, src_secondary: bool, dst_secondary: bool) -> Self {
        self.src_select_secondary = src_secondary;
        self.dst_select_secondary = dst_secondary;
        if src_secondary || dst_secondary {
            self.enabled = true;
        }
        self
    }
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

/// Edge tie-breaking rule when a pixel centre sits exactly on a triangle edge
/// (`edge_fn == 0`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EdgeRule {
    /// Standard top-left fill rule (excludes bottom and right edges so shared
    /// edges between adjacent triangles are covered once).
    #[default]
    TopLeft,
    /// Inclusive edge coverage (`>= 0` on exterior edges), matching `top-pvr2`
    /// (`crates/top-pvr2/src/setup.rs:181-184`, `U-5238`).
    Inclusive,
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

/// Per-command fog equation (`PowerVR2` `TSP[23:22]`, `GPU-05`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FogMode3d {
    /// Fog disabled.
    #[default]
    NoFog,
    /// `FOG_TABLE` indexed by `1/W * FOG_DENSITY`, mixed towards `FOG_COL_RAM`.
    LookUpTable,
    /// Vertex offset alpha mixed towards `FOG_COL_VERT` (no-op without offset).
    PerVertex,
    /// `FOG_TABLE` alpha replaces fragment alpha and `FOG_COL_RAM` replaces RGB.
    LookUpTable2,
}

/// Translucent pass ordering mode (`GPU-03`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TranslucentSortMode {
    /// Blend translucent primitives in submission order using each command's
    /// `depth_compare` and `depth_write` (pre-sort mode; ignores volumes).
    #[default]
    SubmissionOrder,
    /// Sort translucent fragments per pixel back-to-front by `(depth, order)`
    /// against opaque/punch-through depth with per-layer modifier volumes.
    PerPixelAutoSort,
}

/// Stencil operation applied by a [`DrawPassKind::ModifierVolume`] command
/// (`GPU-04`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModifierVolumeOp {
    /// Non-closing volume triangle: toggles per-pixel parity on `z >= depth`.
    #[default]
    Normal,
    /// Closing triangle of an inclusion volume: toggles parity, then commits
    /// `inside |= parity; parity = false`.
    IncludeLast,
    /// Closing triangle of an exclusion volume: toggles parity, then commits
    /// `inside &= parity; parity = false`.
    ExcludeLast,
}

/// Which geometry pass a [`DrawPassKind::ModifierVolume`] command affects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModifierVolumeTarget {
    /// Applies to opaque and punch-through surfaces in the current tile pass.
    #[default]
    Opaque,
    /// Applies per sorted layer to auto-sorted translucent surfaces.
    Translucent,
}

/// How modifier-volume area-1 coverage modifies a shaded primitive (`GPU-04`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModifierEffect {
    /// Primitive ignores modifier volumes.
    #[default]
    None,
    /// Cheap-shadow mode (`FPU_SHAD_SCALE[8] == 1`): scale base RGBA and offset
    /// RGB by `shadow_scale_intensity / 256` inside area 1.
    CheapShadow,
    /// Two-volume parameter selection (`FPU_SHAD_SCALE[8] == 0`): shade with
    /// [`DrawList::inside_variants`] entry at this index inside area 1.
    TwoVolume(u32),
}

/// Area-1 shading and blending parameters for a two-volume primitive (`GPU-04`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsideShadeSpec {
    /// Starting offset in [`DrawList::inside_indices`] for the parallel Area-1
    /// triangles (must match the owning command's `index_count`).
    pub first_index: u32,
    /// Area-1 colour blending state (including accumulation buffer selection).
    pub blend: BlendState,
    /// Optional Area-1 texture binding id.
    pub texture_id: Option<u64>,
    /// Area-1 fog mode.
    pub fog: FogMode3d,
    /// Whether Area-1 applies `clamp_min..=clamp_max` before fog.
    pub color_clamp: bool,
    /// Whether Area-1 uses vertex/base alpha (`false` forces base alpha `255`).
    pub use_alpha: bool,
    /// Whether Area-1 carries a vertex offset colour (specular + vertex fog).
    pub has_offset: bool,
}

/// Per-frame fog colours, density, and optional 128-entry lookup table (`GPU-05`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FogState {
    /// `FOG_COL_RAM` as RGBA8 (`[R, G, B, A]`).
    pub table_color: [u8; 4],
    /// `FOG_COL_VERT` as RGBA8 (`[R, G, B, A]`).
    pub vertex_color: [u8; 4],
    /// Raw `FOG_DENSITY` register (byte 0 = signed exponent, byte 1 = unsigned mantissa).
    pub density: u32,
    /// Optional 128-entry `FOG_TABLE` (low 16 bits of each register: `[next, this]`).
    pub table: Option<Box<[u16; 128]>>,
}

/// Deferred per-tile render pass grouping a slice of [`DrawList::commands`]
/// matching one `PowerVR2` region-array entry (`GPU-03`–`GPU-05`).
#[allow(clippy::struct_excessive_bools)] // Independent PowerVR2 region-control flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TilePassDesc {
    /// Native-pixel clip rectangle of this tile pass.
    pub clip: Rect,
    /// Keep depth buffer and punch-through markers from the previous pass.
    pub keep_z: bool,
    /// Keep primary and secondary accumulation buffers from the previous pass.
    pub keep_accumulators: bool,
    /// Flush primary accumulation buffer to the output frame at pass end.
    pub flush: bool,
    /// Initialize tile visibility with `DrawList::clear_color` when `!keep_z`.
    pub clear_background: bool,
    /// Translucent list ordering mode for this tile pass.
    pub translucent_sort: TranslucentSortMode,
    /// First index in [`DrawList::commands`] belonging to this tile pass.
    pub first_command: u32,
    /// Number of consecutive commands belonging to this tile pass.
    pub command_count: u32,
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
#[allow(clippy::struct_excessive_bools)] // Independent per-command pipeline flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawCommand {
    /// Pass category (`Opaque`, `PunchThrough`, `Translucent`, `ModifierVolume`).
    pub pass: DrawPassKind,
    /// Colour blending state (including accumulation buffer selection).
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
    /// Per-command fog equation (`GPU-05`).
    pub fog: FogMode3d,
    /// Whether `clamp_min..=clamp_max` clamping runs before fog (`GPU-05`).
    pub color_clamp: bool,
    /// Whether base alpha comes from vertex data (`false` forces `255` even
    /// under cheap shadow darkening).
    pub use_alpha: bool,
    /// Whether vertices carry a valid offset colour (specular + `PerVertex` fog).
    pub has_offset: bool,
    /// Translucent ordering mode (`SubmissionOrder` vs `PerPixelAutoSort`).
    pub translucent_sort: TranslucentSortMode,
    /// Modifier-volume stencil operation (only used by `ModifierVolume` pass).
    pub modifier_op: ModifierVolumeOp,
    /// Modifier-volume target pass (`Opaque` vs `Translucent`).
    pub modifier_target: ModifierVolumeTarget,
    /// Modifier-volume area-1 shading effect (`None`, `CheapShadow`, `TwoVolume`).
    pub modifier_effect: ModifierEffect,
    /// When `true`, consecutive triangle pairs (`index_count % 6 == 0`) encode
    /// split quads whose shared interior diagonal uses top-left tie-breaking
    /// even under [`EdgeRule::Inclusive`] so translucent quads are never
    /// double-blended along their interior diagonal.
    pub is_quad_pairs: bool,
}

impl DrawCommand {
    /// Construct a default unclipped, unfogged draw command for `pass`.
    #[must_use]
    pub const fn basic(pass: DrawPassKind, first_index: u32, index_count: u32) -> Self {
        Self {
            pass,
            blend: BlendState::REPLACE,
            depth_compare: DepthCompare::GreaterOrEqual,
            depth_write: true,
            cull: CullMode::None,
            first_index,
            index_count,
            texture_id: None,
            clip: None,
            alpha_ref: 0,
            fog: FogMode3d::NoFog,
            color_clamp: false,
            use_alpha: true,
            has_offset: false,
            translucent_sort: TranslucentSortMode::SubmissionOrder,
            modifier_op: ModifierVolumeOp::Normal,
            modifier_target: ModifierVolumeTarget::Opaque,
            modifier_effect: ModifierEffect::None,
            is_quad_pairs: false,
        }
    }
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

/// Immutable RGBA8 mip-map sub-level payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MipLevelRef<'a> {
    pub width: u32,
    pub height: u32,
    /// Tightly packed row-major RGBA8 texels (`width * height * 4` bytes).
    pub rgba8: &'a [u8],
}

/// Mip-map LOD selection parameters matching `PowerVR2` `TSP`/`ISP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MipmapParams3d {
    /// Total number of stored mip-map levels (`1` = non-mipmapped).
    pub levels: u32,
    /// `TSP[11:8]` unsigned 2.2 fixed-point `D` adjust (`4` = `1.0`).
    pub d_adjust: u8,
    /// `ISP/TSP[20]` (`dcalc_ctrl`): exact max-axis length vs determinant area.
    pub dcalc_exact: bool,
    /// `PowerVR2` two-pass trilinear weighting: `None` for single-level
    /// `Point`/`Bilinear`, `Some(false)` for `TrilinearA`, `Some(true)` for
    /// `TrilinearB`.
    pub trilinear_pass_b: Option<bool>,
}

/// Read-only texture binding table queried by [`SoftwareFallbackBackend`] when
/// a [`DrawCommand`] references `texture_id: Some(id)`.
pub trait TextureBindingLookup: Sync {
    /// Resolve `texture_id` to an immutable RGBA8 texture and sampler descriptor.
    fn lookup_texture(&self, texture_id: u64) -> Option<BoundTextureRef<'_>>;

    /// Optional mip-map LOD parameters for `texture_id`.
    fn lookup_mipmap_params(&self, _texture_id: u64) -> Option<MipmapParams3d> {
        None
    }

    /// Optional mip-map sub-level RGBA8 payload (`0` = base, `1..levels` =
    /// smaller levels) for `texture_id`.
    fn lookup_mip_level(&self, _texture_id: u64, _level: u32) -> Option<MipLevelRef<'_>> {
        None
    }
}

/// Errors returned by 3D draw-path validation, negotiation, or execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw3dError {
    /// Requested internal scale is outside `1..=8`.
    InvalidScale(u8),
    /// Internal resolution scaling above `1x` is only permitted in
    /// [`ExecutionProfile::Play`] (`ADR-0096` §3.3).
    ScaleRequiresPlayProfile {
        scale: InternalScale,
        profile: ExecutionProfile,
    },
    /// Render target has zero width or height.
    InvalidTargetDimensions { width: u32, height: u32 },
    /// Scaled target dimensions or buffer size overflowed.
    TargetSizeOverflow { width: u32, height: u32, scale: u8 },
    /// Clear depth is `NaN` or infinite.
    NonFiniteClearDepth,
    /// Shading sample delta is `NaN` or infinite.
    NonFiniteShadeSampleDelta,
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
    /// Two-volume modifier variant index is out of bounds.
    InvalidInsideVariant {
        command_index: usize,
        variant_index: u32,
        available: usize,
    },
    /// Two-volume Area-1 index range extends past `DrawList::inside_indices`.
    InsideIndexRangeOutOfBounds {
        variant_index: usize,
        end: usize,
        available: usize,
    },
    /// Tile pass clip rectangle or command range is invalid.
    InvalidTilePass { pass_index: usize },
    /// Cheap-shadow intensity exceeds `256` (`1.0` in 1/256 units).
    InvalidShadowScale(u16),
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
    #[allow(clippy::too_many_lines)] // Exhaustive formatting of every Draw3dError variant.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidScale(factor) => write!(
                f,
                "invalid internal scale {factor}: expected {}..={}",
                InternalScale::MIN,
                InternalScale::MAX
            ),
            Self::ScaleRequiresPlayProfile { scale, profile } => write!(
                f,
                "internal scale {scale} requires ExecutionProfile::Play (rejected in `{}` profile; requires 1x)",
                profile.key()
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
            Self::NonFiniteShadeSampleDelta => f.write_str("shading sample delta must be finite"),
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
            Self::InvalidInsideVariant {
                command_index,
                variant_index,
                available,
            } => write!(
                f,
                "command {command_index} references inside variant {variant_index} out of {available}"
            ),
            Self::InsideIndexRangeOutOfBounds {
                variant_index,
                end,
                available,
            } => write!(
                f,
                "inside variant {variant_index} index range end {end} exceeds {available} indices"
            ),
            Self::InvalidTilePass { pass_index } => {
                write!(
                    f,
                    "tile pass {pass_index} has an invalid clip or command range"
                )
            }
            Self::InvalidShadowScale(scale) => {
                write!(
                    f,
                    "invalid shadow scale intensity {scale}: expected 0..=256"
                )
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
    shade_sample_delta: [f32; 2],
    edge_rule: EdgeRule,
    clamp_min: [u8; 4],
    clamp_max: [u8; 4],
    fog: FogState,
    shadow_scale_intensity: u16,
    vertices: Vec<Vertex3d>,
    indices: Vec<u32>,
    inside_indices: Vec<u32>,
    inside_variants: Vec<InsideShadeSpec>,
    commands: Vec<DrawCommand>,
    tile_passes: Vec<TilePassDesc>,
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
            shade_sample_delta: [0.0, 0.0],
            edge_rule: EdgeRule::TopLeft,
            clamp_min: [0, 0, 0, 0],
            clamp_max: [255, 255, 255, 255],
            fog: FogState::default(),
            shadow_scale_intensity: 256,
            vertices,
            indices,
            inside_indices: Vec::new(),
            inside_variants: Vec::new(),
            commands,
            tile_passes: Vec::new(),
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
        if !(self.shade_sample_delta[0].is_finite() && self.shade_sample_delta[1].is_finite()) {
            return Err(Draw3dError::NonFiniteShadeSampleDelta);
        }
        if self.shadow_scale_intensity > 256 {
            return Err(Draw3dError::InvalidShadowScale(self.shadow_scale_intensity));
        }
        for (vertex_index, vertex) in self.vertices.iter().enumerate() {
            if !vertex.is_finite() {
                return Err(Draw3dError::NonFiniteVertex { vertex_index });
            }
        }
        let available = self.vertices.len();
        for &vertex_index in &self.inside_indices {
            let idx =
                usize::try_from(vertex_index).map_err(|_| Draw3dError::VertexIndexOutOfBounds {
                    command_index: 0,
                    vertex_index,
                    available,
                })?;
            if idx >= available {
                return Err(Draw3dError::VertexIndexOutOfBounds {
                    command_index: 0,
                    vertex_index,
                    available,
                });
            }
        }
        for (command_index, cmd) in self.commands.iter().enumerate() {
            self.validate_command(command_index, *cmd)?;
        }
        for (pass_index, tile_pass) in self.tile_passes.iter().enumerate() {
            self.validate_tile_pass(pass_index, *tile_pass)?;
        }
        Ok(())
    }

    fn validate_command(&self, command_index: usize, cmd: DrawCommand) -> Result<(), Draw3dError> {
        let index_multiple = if cmd.is_quad_pairs { 6 } else { 3 };
        if cmd.index_count == 0 || cmd.index_count % index_multiple != 0 {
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
            if !self.is_valid_clip(clip) {
                return Err(Draw3dError::InvalidClipRect { command_index });
            }
        }
        if let ModifierEffect::TwoVolume(variant_index) = cmd.modifier_effect {
            self.validate_inside_variant(command_index, variant_index, count)?;
        }
        Ok(())
    }

    fn validate_inside_variant(
        &self,
        command_index: usize,
        variant_index: u32,
        count: usize,
    ) -> Result<(), Draw3dError> {
        let v_idx =
            usize::try_from(variant_index).map_err(|_| Draw3dError::InvalidInsideVariant {
                command_index,
                variant_index,
                available: self.inside_variants.len(),
            })?;
        let variant =
            self.inside_variants
                .get(v_idx)
                .copied()
                .ok_or(Draw3dError::InvalidInsideVariant {
                    command_index,
                    variant_index,
                    available: self.inside_variants.len(),
                })?;
        let v_start = usize::try_from(variant.first_index).map_err(|_| {
            Draw3dError::InsideIndexRangeOutOfBounds {
                variant_index: v_idx,
                end: usize::MAX,
                available: self.inside_indices.len(),
            }
        })?;
        let v_end = v_start
            .checked_add(count)
            .ok_or(Draw3dError::InsideIndexRangeOutOfBounds {
                variant_index: v_idx,
                end: usize::MAX,
                available: self.inside_indices.len(),
            })?;
        if v_end > self.inside_indices.len() {
            return Err(Draw3dError::InsideIndexRangeOutOfBounds {
                variant_index: v_idx,
                end: v_end,
                available: self.inside_indices.len(),
            });
        }
        Ok(())
    }

    fn validate_tile_pass(
        &self,
        pass_index: usize,
        tile_pass: TilePassDesc,
    ) -> Result<(), Draw3dError> {
        if !self.is_valid_clip(tile_pass.clip) {
            return Err(Draw3dError::InvalidTilePass { pass_index });
        }
        let first = usize::try_from(tile_pass.first_command)
            .map_err(|_| Draw3dError::InvalidTilePass { pass_index })?;
        let count = usize::try_from(tile_pass.command_count)
            .map_err(|_| Draw3dError::InvalidTilePass { pass_index })?;
        let end = first
            .checked_add(count)
            .ok_or(Draw3dError::InvalidTilePass { pass_index })?;
        if end > self.commands.len() {
            return Err(Draw3dError::InvalidTilePass { pass_index });
        }
        Ok(())
    }

    fn is_valid_clip(&self, clip: Rect) -> bool {
        let right = clip.x.checked_add(clip.width);
        let bottom = clip.y.checked_add(clip.height);
        clip.width > 0
            && clip.height > 0
            && right.is_some_and(|r| r <= self.target.width)
            && bottom.is_some_and(|b| b <= self.target.height)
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

    /// Per-pixel TSP-vs-ISP sampling offset (`tsp_half - isp_half`) applied
    /// when evaluating shading/fog depth independently of ISP coverage.
    #[must_use]
    pub const fn shade_sample_delta(&self) -> [f32; 2] {
        self.shade_sample_delta
    }

    /// Edge tie-breaking rule applied when rasterizing triangles.
    #[must_use]
    pub const fn edge_rule(&self) -> EdgeRule {
        self.edge_rule
    }

    /// Per-channel colour clamp lower bound (`FOG_CLAMP_MIN` as RGBA8).
    #[must_use]
    pub const fn clamp_min(&self) -> [u8; 4] {
        self.clamp_min
    }

    /// Per-channel colour clamp upper bound (`FOG_CLAMP_MAX` as RGBA8).
    #[must_use]
    pub const fn clamp_max(&self) -> [u8; 4] {
        self.clamp_max
    }

    /// Per-frame fog colours, density, and optional lookup table.
    #[must_use]
    pub const fn fog(&self) -> &FogState {
        &self.fog
    }

    /// Cheap-shadow intensity factor in `1/256` units (`0..=256`, `256` = unscaled).
    #[must_use]
    pub const fn shadow_scale_intensity(&self) -> u16 {
        self.shadow_scale_intensity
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

    /// Immutable Area-1 index buffer for two-volume modifier primitives.
    #[must_use]
    pub fn inside_indices(&self) -> &[u32] {
        &self.inside_indices
    }

    /// Immutable Area-1 shading/blending specs for two-volume modifier primitives.
    #[must_use]
    pub fn inside_variants(&self) -> &[InsideShadeSpec] {
        &self.inside_variants
    }

    /// Immutable ordered draw commands.
    #[must_use]
    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    /// Optional deferred per-tile render pass descriptors (`PowerVR2` regions).
    #[must_use]
    pub fn tile_passes(&self) -> &[TilePassDesc] {
        &self.tile_passes
    }

    /// Return `true` when at least one command belongs to `pass`.
    #[must_use]
    pub fn has_pass(&self, pass: DrawPassKind) -> bool {
        self.commands.iter().any(|cmd| cmd.pass == pass)
    }

    /// Return `true` when any tile pass or translucent command requests
    /// per-pixel translucent sorting.
    #[must_use]
    pub fn uses_per_pixel_translucent_sort(&self) -> bool {
        self.tile_passes
            .iter()
            .any(|pass| pass.translucent_sort == TranslucentSortMode::PerPixelAutoSort)
            || self.commands.iter().any(|cmd| {
                cmd.pass == DrawPassKind::Translucent
                    && cmd.translucent_sort == TranslucentSortMode::PerPixelAutoSort
            })
    }
}

/// Ergonomic builder for constructing a validated [`DrawList`].
#[derive(Clone, Debug)]
pub struct DrawListBuilder {
    target: TargetDesc,
    clear_color: [u8; 4],
    clear_depth: f32,
    shade_sample_delta: [f32; 2],
    edge_rule: EdgeRule,
    clamp_min: [u8; 4],
    clamp_max: [u8; 4],
    fog: FogState,
    shadow_scale_intensity: u16,
    vertices: Vec<Vertex3d>,
    indices: Vec<u32>,
    inside_indices: Vec<u32>,
    inside_variants: Vec<InsideShadeSpec>,
    commands: Vec<DrawCommand>,
    tile_passes: Vec<TilePassDesc>,
}

impl DrawListBuilder {
    /// Start a new draw list for `target`, cleared to opaque black and depth `0.0`.
    #[must_use]
    pub const fn new(target: TargetDesc) -> Self {
        Self {
            target,
            clear_color: [0, 0, 0, 255],
            clear_depth: 0.0,
            shade_sample_delta: [0.0, 0.0],
            edge_rule: EdgeRule::TopLeft,
            clamp_min: [0, 0, 0, 0],
            clamp_max: [255, 255, 255, 255],
            fog: FogState {
                table_color: [0, 0, 0, 0],
                vertex_color: [0, 0, 0, 0],
                density: 0,
                table: None,
            },
            shadow_scale_intensity: 256,
            vertices: Vec::new(),
            indices: Vec::new(),
            inside_indices: Vec::new(),
            inside_variants: Vec::new(),
            commands: Vec::new(),
            tile_passes: Vec::new(),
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

    /// Set the TSP-vs-ISP shading/fog sample delta in native pixels.
    #[must_use]
    pub const fn shade_sample_delta(mut self, delta: [f32; 2]) -> Self {
        self.shade_sample_delta = delta;
        self
    }

    /// Set the edge tie-breaking rule for triangle rasterization.
    #[must_use]
    pub const fn edge_rule(mut self, edge_rule: EdgeRule) -> Self {
        self.edge_rule = edge_rule;
        self
    }

    /// Set the RGBA8 per-channel colour clamp bounds (`FOG_CLAMP_MIN`, `FOG_CLAMP_MAX`).
    #[must_use]
    pub const fn clamp_range(mut self, min: [u8; 4], max: [u8; 4]) -> Self {
        self.clamp_min = min;
        self.clamp_max = max;
        self
    }

    /// Set per-frame fog colours, density, and optional lookup table.
    #[must_use]
    pub fn fog_state(mut self, fog: FogState) -> Self {
        self.fog = fog;
        self
    }

    /// Set the cheap-shadow intensity multiplier in `1/256` units (`0..=256`).
    #[must_use]
    pub const fn shadow_scale_intensity(mut self, intensity: u16) -> Self {
        self.shadow_scale_intensity = intensity;
        self
    }

    /// Update the per-frame fog state in place.
    pub fn set_fog_state(&mut self, fog: FogState) {
        self.fog = fog;
    }

    /// Current number of commands pushed so far.
    #[must_use]
    pub fn command_count(&self) -> u32 {
        u32::try_from(self.commands.len()).unwrap_or(u32::MAX)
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

    /// Append three Area-1 triangle indices for a two-volume primitive and
    /// return the starting index offset in `inside_indices`.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InsideIndexRangeOutOfBounds`] if `inside_indices`
    /// exceeds `u32::MAX` entries.
    pub fn push_inside_triangle(&mut self, a: u32, b: u32, c: u32) -> Result<u32, Draw3dError> {
        let first = u32::try_from(self.inside_indices.len()).map_err(|_| {
            Draw3dError::InsideIndexRangeOutOfBounds {
                variant_index: self.inside_variants.len(),
                end: self.inside_indices.len(),
                available: self.inside_indices.len(),
            }
        })?;
        self.inside_indices.extend_from_slice(&[a, b, c]);
        Ok(first)
    }

    /// Append an [`InsideShadeSpec`] and return its variant index.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::InvalidInsideVariant`] if the variant table
    /// exceeds `u32::MAX` entries.
    pub fn push_inside_variant(&mut self, spec: InsideShadeSpec) -> Result<u32, Draw3dError> {
        let index = u32::try_from(self.inside_variants.len()).map_err(|_| {
            Draw3dError::InvalidInsideVariant {
                command_index: self.commands.len(),
                variant_index: u32::MAX,
                available: self.inside_variants.len(),
            }
        })?;
        self.inside_variants.push(spec);
        Ok(index)
    }

    /// Append a draw command.
    pub fn push_command(&mut self, command: DrawCommand) {
        self.commands.push(command);
    }

    /// Append a deferred per-tile render pass descriptor.
    pub fn push_tile_pass(&mut self, tile_pass: TilePassDesc) {
        self.tile_passes.push(tile_pass);
    }

    /// Validate and freeze the builder into an immutable [`DrawList`].
    ///
    /// # Errors
    ///
    /// Returns any validation [`Draw3dError`] reported by [`DrawList::validate`].
    pub fn build(self) -> Result<DrawList, Draw3dError> {
        let list = DrawList {
            target: self.target,
            clear_color: self.clear_color,
            clear_depth: self.clear_depth,
            shade_sample_delta: self.shade_sample_delta,
            edge_rule: self.edge_rule,
            clamp_min: self.clamp_min,
            clamp_max: self.clamp_max,
            fog: self.fog,
            shadow_scale_intensity: self.shadow_scale_intensity,
            vertices: self.vertices,
            indices: self.indices,
            inside_indices: self.inside_indices,
            inside_variants: self.inside_variants,
            commands: self.commands,
            tile_passes: self.tile_passes,
        };
        list.validate()?;
        Ok(list)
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
    /// [`BackendKind::SoftwareReference`] for `profile`.
    #[must_use]
    pub fn negotiate_for_profile(
        probe: &dyn MetalProbe,
        pipeline: MetalPipelineSpec,
        profile: ExecutionProfile,
    ) -> Self {
        Self::negotiate(probe, pipeline, matches!(profile, ExecutionProfile::Exact))
    }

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

/// Deterministic CPU reference implementation of [`GpuDraw3dBackend`].
///
/// Supports opaque, punch-through (`PT_ALPHA_REF`), submission-order and
/// per-pixel depth-sorted translucent passes (`GPU-03`), inclusion/exclusion
/// modifier volumes with cheap-shadow (`FPU_SHAD_SCALE`) and two-volume
/// Area-1 shading (`GPU-04`), all four `PowerVR2` fog modes, all blend factors
/// with primary/secondary accumulation buffers, and `FOG_CLAMP_MIN..=MAX`
/// colour clamping (`GPU-05`). Explicitly rejects unsupported features (such as
/// non-`Rgba8888` target formats, textured draws without a bound texture table,
/// or missing fog lookup tables) rather than silently dropping them.
#[derive(Clone, Copy, Debug)]
pub struct SoftwareFallbackBackend {
    tile_workers: usize,
    max_scale: InternalScale,
    max_target_dim: u32,
}

impl SoftwareFallbackBackend {
    /// Default maximum target dimension (`8192x8192`, covering `640x480` up to `8x`).
    pub const DEFAULT_MAX_TARGET_DIM: u32 = 8192;

    /// Construct a software fallback backend with explicit limits.
    #[must_use]
    pub const fn new(max_scale: InternalScale, max_target_dim: u32) -> Self {
        Self {
            tile_workers: 1,
            max_scale,
            max_target_dim,
        }
    }

    /// Split tile passes among up to 64 workers including the calling thread.
    /// One (the default) and zero both select serial execution.
    #[must_use]
    pub fn with_tile_workers(mut self, workers: usize) -> Self {
        self.tile_workers = workers.clamp(1, 64);
        self
    }

    /// Execute `list` with an optional texture binding table and synchronously
    /// read back the rendered RGBA8 frame.
    ///
    /// When `textures` is `None`, any command or two-volume variant with
    /// `texture_id: Some(_)` or any non-zero vertex offset colour is explicitly
    /// rejected with [`Draw3dError::UnsupportedFeature`]. When `textures` is
    /// `Some(_)`, every referenced `texture_id` must resolve to a valid RGBA8
    /// texture.
    ///
    /// # Errors
    ///
    /// Returns a [`Draw3dError`] if `list` fails validation, exceeds backend
    /// limits, uses an unsupported format or missing fog table, or references
    /// an unknown or malformed texture.
    pub fn submit_and_readback_with_textures(
        &mut self,
        list: &DrawList,
        textures: Option<&dyn TextureBindingLookup>,
    ) -> Result<ReadbackFrame, Draw3dError> {
        let (width, height) = self.validate_submission(list, textures)?;
        let ctx = RenderCtx {
            list,
            textures,
            width,
            height,
            scale_factor: list.target().scale.factor(),
            scale: f64::from(list.target().scale.factor()),
            first_row: 0,
            perspective_color: textures.is_some() || !list.tile_passes().is_empty(),
        };
        if list.tile_passes().is_empty() {
            execute_immediate(&ctx)
        } else {
            execute_tile_passes(&ctx, self.tile_workers)
        }
    }

    fn validate_submission(
        self,
        list: &DrawList,
        textures: Option<&dyn TextureBindingLookup>,
    ) -> Result<(u32, u32), Draw3dError> {
        list.validate()?;
        let (width, height) = self.caps().check_target(list.target())?;
        if list.target().pixel_format != TargetPixelFormat::Rgba8888 {
            return Err(Draw3dError::UnsupportedPixelFormat(
                list.target().pixel_format,
            ));
        }
        let mut needs_fog_table = false;
        let has_tile_passes = !list.tile_passes().is_empty();
        for &cmd in list.commands() {
            if !has_tile_passes && cmd.pass == DrawPassKind::ModifierVolume {
                return Err(Draw3dError::UnsupportedFeature(
                    "modifier volumes require tile passes",
                ));
            }
            validate_texture_id(cmd.texture_id, textures)?;
            if matches!(cmd.fog, FogMode3d::LookUpTable | FogMode3d::LookUpTable2) {
                needs_fog_table = true;
            }
        }
        for &variant in list.inside_variants() {
            validate_texture_id(variant.texture_id, textures)?;
            if matches!(
                variant.fog,
                FogMode3d::LookUpTable | FogMode3d::LookUpTable2
            ) {
                needs_fog_table = true;
            }
        }
        if needs_fog_table && list.fog().table.is_none() {
            return Err(Draw3dError::UnsupportedFeature("fog lookup table missing"));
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
        Ok((width, height))
    }
}

fn validate_texture_id(
    texture_id: Option<u64>,
    textures: Option<&dyn TextureBindingLookup>,
) -> Result<(), Draw3dError> {
    let Some(texture_id) = texture_id else {
        return Ok(());
    };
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
    Ok(())
}

impl Default for SoftwareFallbackBackend {
    fn default() -> Self {
        Self {
            tile_workers: 1,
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
            supports_modifier_volumes: true,
            supports_per_pixel_sort: true,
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
    /// Negotiate a bridge from `probe`, `pipeline`, and `profile`.
    #[must_use]
    pub fn negotiate_for_profile(
        probe: &dyn MetalProbe,
        pipeline: MetalPipelineSpec,
        profile: ExecutionProfile,
    ) -> Self {
        Self::negotiate(probe, pipeline, matches!(profile, ExecutionProfile::Exact))
    }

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

    /// Execute `list` with an optional texture binding table through the
    /// negotiated fallback backend.
    ///
    /// # Errors
    ///
    /// Returns [`Draw3dError::BackendUnavailable`] when Metal was negotiated
    /// without a live device executor, or any error from
    /// [`SoftwareFallbackBackend::submit_and_readback_with_textures`].
    pub fn submit_and_readback_with_textures(
        &mut self,
        list: &DrawList,
        textures: Option<&dyn TextureBindingLookup>,
    ) -> Result<ReadbackFrame, Draw3dError> {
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
        self.software
            .submit_and_readback_with_textures(list, textures)
    }
}

impl GpuDraw3dBackend for MetalFallbackBridge {
    fn caps(&self) -> BackendCaps {
        self.software.caps()
    }

    fn submit_and_readback(&mut self, list: &DrawList) -> Result<ReadbackFrame, Draw3dError> {
        self.submit_and_readback_with_textures(list, None)
    }
}

#[derive(Clone, Copy)]
struct RenderCtx<'a> {
    first_row: u32,
    list: &'a DrawList,
    textures: Option<&'a dyn TextureBindingLookup>,
    width: u32,
    height: u32,
    scale_factor: u8,
    scale: f64,
    perspective_color: bool,
}

impl RenderCtx<'_> {
    fn command_clip(&self, clip: Option<Rect>) -> (u32, u32, u32, u32) {
        scaled_clip_bounds(clip, self.scale_factor, self.width, self.height)
    }

    fn triangle_verts(&self, index_offset: usize, use_inside: bool) -> [Vertex3d; 3] {
        let indices = if use_inside {
            self.list.inside_indices()
        } else {
            self.list.indices()
        };
        let verts = self.list.vertices();
        [
            verts[indices[index_offset] as usize],
            verts[indices[index_offset + 1] as usize],
            verts[indices[index_offset + 2] as usize],
        ]
    }

    fn triangle_edge_inclusive(
        &self,
        cmd: DrawCommand,
        tri_offset: usize,
        force_inclusive: bool,
    ) -> [bool; 3] {
        let base_inclusive = force_inclusive || self.list.edge_rule() == EdgeRule::Inclusive;
        if !base_inclusive || !cmd.is_quad_pairs {
            return [base_inclusive; 3];
        }
        let start = usize::try_from(cmd.first_index).unwrap_or(0);
        let pair_start = start + (tri_offset / 6) * 6;
        let is_first = (tri_offset / 3) % 2 == 0;
        let indices = self.list.indices();
        let tri_off = start + tri_offset;
        let sib_off = if is_first { pair_start + 3 } else { pair_start };
        let tri = [indices[tri_off], indices[tri_off + 1], indices[tri_off + 2]];
        let sibling = [indices[sib_off], indices[sib_off + 1], indices[sib_off + 2]];
        shared_diagonal_edge_mask(tri, sibling)
    }
}

#[derive(Clone, Copy)]
enum DeferredHit {
    None,
    ClearColor,
    Triangle { cmd_idx: u32, tri_offset: u32 },
}

#[derive(Clone, Copy)]
struct SortedFragment {
    depth: f32,
    order: u32,
    cmd_idx: u32,
    tri_offset: u32,
}

struct FrameBuffers {
    primary: Vec<[u8; 4]>,
    secondary: Vec<[u8; 4]>,
    depth: Vec<f32>,
    punched: Vec<bool>,
}

fn execute_immediate(ctx: &RenderCtx<'_>) -> Result<ReadbackFrame, Draw3dError> {
    let pixel_count = expected_rgba8_len(ctx.width, ctx.height)? / 4;
    let mut bufs = FrameBuffers {
        primary: vec![ctx.list.clear_color(); pixel_count],
        secondary: vec![[0, 0, 0, 0]; pixel_count],
        depth: vec![ctx.list.clear_depth(); pixel_count],
        punched: vec![false; pixel_count],
    };
    let full_clip = (0, 0, ctx.width, ctx.height);

    let commands = ctx.list.commands();
    let mut idx = 0;
    while idx < commands.len() {
        let cmd = commands[idx];
        match cmd.pass {
            DrawPassKind::Opaque | DrawPassKind::PunchThrough => {
                execute_immediate_opaque_or_pt(ctx, idx, &mut bufs);
                idx += 1;
            }
            DrawPassKind::ModifierVolume => {
                return Err(Draw3dError::UnsupportedFeature(
                    "modifier volumes require tile passes",
                ));
            }
            DrawPassKind::Translucent
                if cmd.translucent_sort == TranslucentSortMode::PerPixelAutoSort =>
            {
                let start = idx;
                while idx < commands.len()
                    && commands[idx].pass == DrawPassKind::Translucent
                    && commands[idx].translucent_sort == TranslucentSortMode::PerPixelAutoSort
                {
                    idx += 1;
                }
                let trans_indices: Vec<usize> = (start..idx).collect();
                rasterize_tile_translucent_autosort(ctx, &trans_indices, &[], full_clip, &mut bufs);
            }
            DrawPassKind::Translucent => {
                rasterize_tile_translucent_presort(ctx, idx, full_clip, &mut bufs);
                idx += 1;
            }
        }
    }

    let mut rgba8 = Vec::with_capacity(pixel_count * 4);
    for px in &bufs.primary {
        rgba8.extend_from_slice(px);
    }
    ReadbackFrame::new(ctx.width, ctx.height, rgba8)
}

fn execute_immediate_opaque_or_pt(ctx: &RenderCtx<'_>, cmd_idx: usize, bufs: &mut FrameBuffers) {
    let cmd = ctx.list.commands()[cmd_idx];
    let clip = ctx.command_clip(cmd.clip);
    let start = usize::try_from(cmd.first_index).unwrap_or(0);
    let count = usize::try_from(cmd.index_count).unwrap_or(0);
    let stride = ctx.width as usize;

    for tri_offset in (0..count).step_by(3) {
        let verts = ctx.triangle_verts(start + tri_offset, false);
        let edge_inclusive = ctx.triangle_edge_inclusive(cmd, tri_offset, false);
        for_each_covered_pixel_with_edges(
            verts,
            ctx.scale,
            clip,
            cmd.cull,
            edge_inclusive,
            |px, py, z| {
                let global_idx = (py as usize) * stride + (px as usize);
                if !cmd.depth_compare.passes(z, bufs.depth[global_idx]) {
                    return;
                }
                let (mut color, blend) = shade_triangle_at(ctx, cmd_idx, tri_offset, px, py, false);
                if cmd.pass == DrawPassKind::PunchThrough {
                    if color[3] < cmd.alpha_ref {
                        return;
                    }
                    bufs.punched[global_idx] = true;
                    color[3] = 255;
                }
                if cmd.depth_write {
                    bufs.depth[global_idx] = z;
                }
                apply_blend_accumulators(
                    color,
                    &mut bufs.primary[global_idx],
                    &mut bufs.secondary[global_idx],
                    blend,
                );
            },
        );
    }
}

// Each pixel depends only on earlier passes at the same coordinate. A band
// owns all four buffers for its rows and visits overlapping/continuation
// passes in submission order. Only storage indices are local to the band.
// Sampling, edges and interpolation always use absolute pixel coordinates.
fn execute_tile_passes(ctx: &RenderCtx<'_>, workers: usize) -> Result<ReadbackFrame, Draw3dError> {
    let mut frame = ReadbackFrame::filled(ctx.width, ctx.height, ctx.list.clear_color())?;
    let workers = workers.min(ctx.height as usize);
    if workers == 1 {
        render_band(ctx, ctx.height, &mut frame.rgba8);
    } else {
        std::thread::scope(|scope| {
            let mut remaining = frame.rgba8.as_mut_slice();
            let mut first_row = 0;
            for i in 1..=workers {
                let end = u32::try_from(ctx.height as usize * i / workers).unwrap_or(ctx.height);
                let bytes = (end - first_row) as usize * ctx.width as usize * 4;
                let (pixels, rest) = remaining.split_at_mut(bytes);
                remaining = rest;
                let band = RenderCtx { first_row, ..*ctx };
                if i == workers {
                    render_band(&band, end, pixels);
                } else {
                    scope.spawn(move || render_band(&band, end, pixels));
                }
                first_row = end;
            }
        });
    }
    Ok(frame)
}

fn render_band(ctx: &RenderCtx<'_>, end: u32, pixels: &mut [u8]) {
    let pixel_count = pixels.len() / 4;
    let mut bufs = FrameBuffers {
        primary: vec![[0, 0, 0, 0]; pixel_count],
        secondary: vec![[0, 0, 0, 0]; pixel_count],
        depth: vec![ctx.list.clear_depth(); pixel_count],
        punched: vec![false; pixel_count],
    };

    for &tile_pass in ctx.list.tile_passes() {
        let clip = ctx.command_clip(Some(tile_pass.clip));
        let clip = (clip.0, clip.1.max(ctx.first_row), clip.2, clip.3.min(end));
        if clip.1 < clip.3 {
            run_tile_pass(ctx, tile_pass, clip, &mut bufs, pixels);
        }
    }
}

fn run_tile_pass(
    ctx: &RenderCtx<'_>,
    tile_pass: TilePassDesc,
    tile_clip: (u32, u32, u32, u32),
    bufs: &mut FrameBuffers,
    frame: &mut [u8],
) {
    let (x0, y0, x1, y1) = tile_clip;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let tw = (x1 - x0) as usize;
    let th = (y1 - y0) as usize;
    let stride = ctx.width as usize;

    reset_tile_buffers(ctx, tile_pass, tile_clip, bufs);

    let init_hit = if !tile_pass.keep_z && tile_pass.clear_background {
        DeferredHit::ClearColor
    } else {
        DeferredHit::None
    };
    let mut vis = vec![init_hit; tw * th];

    let first = usize::try_from(tile_pass.first_command).unwrap_or(0);
    let count = usize::try_from(tile_pass.command_count).unwrap_or(0);
    let pass_range = first..first + count;

    let mut pt_cmds = Vec::new();
    let mut opaque_mod_cmds = Vec::new();
    let mut trans_cmds = Vec::new();
    let mut trans_mod_cmds = Vec::new();

    for cmd_idx in pass_range {
        let cmd = ctx.list.commands()[cmd_idx];
        match cmd.pass {
            DrawPassKind::Opaque => {
                rasterize_tile_opaque(ctx, cmd_idx, tile_clip, &mut vis, &mut bufs.depth);
            }
            DrawPassKind::PunchThrough => pt_cmds.push(cmd_idx),
            DrawPassKind::Translucent => trans_cmds.push(cmd_idx),
            DrawPassKind::ModifierVolume => match cmd.modifier_target {
                ModifierVolumeTarget::Opaque => opaque_mod_cmds.push(cmd_idx),
                ModifierVolumeTarget::Translucent => trans_mod_cmds.push(cmd_idx),
            },
        }
    }

    if !pt_cmds.is_empty() {
        rasterize_tile_punch_through(ctx, &pt_cmds, tile_clip, &mut vis, bufs);
    }

    let opaque_inside = if opaque_mod_cmds.is_empty() {
        Vec::new()
    } else {
        eval_modifier_volumes(ctx, &opaque_mod_cmds, tile_clip, |local_idx| {
            let lx = local_idx % tw;
            let ly = local_idx / tw;
            let global_idx = ((y0 - ctx.first_row) as usize + ly) * stride + (x0 as usize) + lx;
            Some(bufs.depth[global_idx])
        })
    };

    shade_tile_deferred(ctx, tile_clip, &vis, &opaque_inside, bufs);

    if !trans_cmds.is_empty() {
        match tile_pass.translucent_sort {
            TranslucentSortMode::SubmissionOrder => {
                for &cmd_idx in &trans_cmds {
                    rasterize_tile_translucent_presort(ctx, cmd_idx, tile_clip, bufs);
                }
            }
            TranslucentSortMode::PerPixelAutoSort => {
                rasterize_tile_translucent_autosort(
                    ctx,
                    &trans_cmds,
                    &trans_mod_cmds,
                    tile_clip,
                    bufs,
                );
            }
        }
    }

    if tile_pass.flush {
        flush_tile_primary(ctx, tile_clip, &bufs.primary, frame);
    }
}

fn flush_tile_primary(
    ctx: &RenderCtx<'_>,
    tile_clip: (u32, u32, u32, u32),
    primary: &[[u8; 4]],
    frame: &mut [u8],
) {
    let (x0, y0, x1, y1) = tile_clip;
    let stride = ctx.width as usize;
    for py in y0..y1 {
        for px in x0..x1 {
            let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
            let byte_idx = global_idx * 4;
            frame[byte_idx..byte_idx + 4].copy_from_slice(&primary[global_idx]);
        }
    }
}

fn reset_tile_buffers(
    ctx: &RenderCtx<'_>,
    tile_pass: TilePassDesc,
    tile_clip: (u32, u32, u32, u32),
    bufs: &mut FrameBuffers,
) {
    let (x0, y0, x1, y1) = tile_clip;
    let stride = ctx.width as usize;
    let clear_depth = ctx.list.clear_depth();
    for py in y0..y1 {
        let row_base = (py - ctx.first_row) as usize * stride;
        for px in x0..x1 {
            let global_idx = row_base + (px as usize);
            if !tile_pass.keep_accumulators {
                bufs.primary[global_idx] = [0, 0, 0, 0];
                bufs.secondary[global_idx] = [0, 0, 0, 0];
            }
            if !tile_pass.keep_z {
                bufs.depth[global_idx] = clear_depth;
                bufs.punched[global_idx] = false;
            }
        }
    }
}

fn rasterize_tile_opaque(
    ctx: &RenderCtx<'_>,
    cmd_idx: usize,
    tile_clip: (u32, u32, u32, u32),
    vis: &mut [DeferredHit],
    depth_buf: &mut [f32],
) {
    let cmd = ctx.list.commands()[cmd_idx];
    let clip = intersect_bounds(tile_clip, ctx.command_clip(cmd.clip));
    let start = usize::try_from(cmd.first_index).unwrap_or(0);
    let count = usize::try_from(cmd.index_count).unwrap_or(0);
    let (left, top, right, _) = tile_clip;
    let tw = (right - left) as usize;
    let stride = ctx.width as usize;
    let cmd_u32 = u32::try_from(cmd_idx).unwrap_or(0);

    for tri_offset in (0..count).step_by(3) {
        let tri_u32 = u32::try_from(tri_offset).unwrap_or(0);
        let verts = ctx.triangle_verts(start + tri_offset, false);
        let edge_inclusive = ctx.triangle_edge_inclusive(cmd, tri_offset, false);
        for_each_covered_pixel_with_edges(
            verts,
            ctx.scale,
            clip,
            cmd.cull,
            edge_inclusive,
            |px, py, z| {
                let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
                if cmd.depth_compare.passes(z, depth_buf[global_idx]) {
                    let local_idx = ((py - top) as usize) * tw + ((px - left) as usize);
                    vis[local_idx] = DeferredHit::Triangle {
                        cmd_idx: cmd_u32,
                        tri_offset: tri_u32,
                    };
                    if cmd.depth_write {
                        depth_buf[global_idx] = z;
                    }
                }
            },
        );
    }
}

fn rasterize_tile_punch_through(
    ctx: &RenderCtx<'_>,
    pt_cmds: &[usize],
    tile_clip: (u32, u32, u32, u32),
    vis: &mut [DeferredHit],
    bufs: &mut FrameBuffers,
) {
    let (left, top, right, bottom) = tile_clip;
    let tw = (right - left) as usize;
    let th = (bottom - top) as usize;
    let stride = ctx.width as usize;

    let mut buckets: Vec<Vec<SortedFragment>> = vec![Vec::new(); tw * th];
    let mut order = 0_u32;

    for &cmd_idx in pt_cmds {
        let cmd = ctx.list.commands()[cmd_idx];
        let clip = intersect_bounds(tile_clip, ctx.command_clip(cmd.clip));
        let start = usize::try_from(cmd.first_index).unwrap_or(0);
        let count = usize::try_from(cmd.index_count).unwrap_or(0);
        let cmd_u32 = u32::try_from(cmd_idx).unwrap_or(0);

        for tri_offset in (0..count).step_by(3) {
            let tri_u32 = u32::try_from(tri_offset).unwrap_or(0);
            let current_order = order;
            order = order.wrapping_add(1);
            let verts = ctx.triangle_verts(start + tri_offset, false);
            let edge_inclusive = ctx.triangle_edge_inclusive(cmd, tri_offset, false);
            for_each_covered_pixel_with_edges(
                verts,
                ctx.scale,
                clip,
                cmd.cull,
                edge_inclusive,
                |px, py, z| {
                    let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
                    if z >= bufs.depth[global_idx] {
                        let local_idx = ((py - top) as usize) * tw + ((px - left) as usize);
                        buckets[local_idx].push(SortedFragment {
                            depth: z,
                            order: current_order,
                            cmd_idx: cmd_u32,
                            tri_offset: tri_u32,
                        });
                    }
                },
            );
        }
    }

    for (local_idx, frags) in buckets.iter_mut().enumerate() {
        if frags.is_empty() {
            continue;
        }
        // Front-to-back: larger depth first; ties broken by later list order first.
        frags.sort_by(|a, b| {
            b.depth
                .partial_cmp(&a.depth)
                .unwrap_or(Ordering::Equal)
                .then_with(|| b.order.cmp(&a.order))
        });
        let px = left + u32::try_from(local_idx % tw).unwrap_or(0);
        let py = top + u32::try_from(local_idx / tw).unwrap_or(0);
        let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
        for &frag in &*frags {
            let cmd_idx = frag.cmd_idx as usize;
            let tri_offset = frag.tri_offset as usize;
            let cmd = ctx.list.commands()[cmd_idx];
            // PowerVR2 punch-through alpha test always evaluates Area 0 (inside = false).
            let (shaded, _) = shade_triangle_at(ctx, cmd_idx, tri_offset, px, py, false);
            if shaded[3] >= cmd.alpha_ref {
                bufs.depth[global_idx] = frag.depth;
                bufs.punched[global_idx] = true;
                vis[local_idx] = DeferredHit::Triangle {
                    cmd_idx: frag.cmd_idx,
                    tri_offset: frag.tri_offset,
                };
                break;
            }
        }
    }
}

fn eval_modifier_volumes(
    ctx: &RenderCtx<'_>,
    mod_cmds: &[usize],
    tile_clip: (u32, u32, u32, u32),
    target_depth: impl Fn(usize) -> Option<f32>,
) -> Vec<bool> {
    let (x0, y0, x1, y1) = tile_clip;
    let count = ((x1 - x0) as usize) * ((y1 - y0) as usize);
    let mut inside = vec![false; count];
    let mut odd = vec![false; count];
    for &cmd_idx in mod_cmds {
        let cmd = ctx.list.commands()[cmd_idx];
        apply_modifier_command(ctx, cmd, tile_clip, &mut inside, &mut odd, &target_depth);
    }
    inside
}

fn apply_modifier_command(
    ctx: &RenderCtx<'_>,
    cmd: DrawCommand,
    tile_clip: (u32, u32, u32, u32),
    inside: &mut [bool],
    odd: &mut [bool],
    target_depth: impl Fn(usize) -> Option<f32>,
) {
    let clip = intersect_bounds(tile_clip, ctx.command_clip(cmd.clip));
    let start = usize::try_from(cmd.first_index).unwrap_or(0);
    let count = usize::try_from(cmd.index_count).unwrap_or(0);
    let (left, top, right, _) = tile_clip;
    let tw = (right - left) as usize;

    for tri_offset in (0..count).step_by(3) {
        let verts = ctx.triangle_verts(start + tri_offset, false);
        let edge_inclusive = ctx.triangle_edge_inclusive(cmd, tri_offset, true);
        // Modifier volumes match `top-pvr2` inclusive (`>= 0`) edge coverage so
        // samples on shared diagonals between separate triangles toggle parity
        // twice and cancel (U-5238), while split modifier quads cover their
        // interior diagonal once.
        for_each_covered_pixel_with_edges(
            verts,
            ctx.scale,
            clip,
            cmd.cull,
            edge_inclusive,
            |px, py, z| {
                let local_idx = ((py - top) as usize) * tw + ((px - left) as usize);
                if target_depth(local_idx).is_some_and(|pixel_z| z >= pixel_z) {
                    odd[local_idx] = !odd[local_idx];
                }
            },
        );
    }

    match cmd.modifier_op {
        ModifierVolumeOp::Normal => {}
        ModifierVolumeOp::IncludeLast => {
            for (flag, parity) in inside.iter_mut().zip(odd.iter_mut()) {
                *flag |= *parity;
                *parity = false;
            }
        }
        ModifierVolumeOp::ExcludeLast => {
            for (flag, parity) in inside.iter_mut().zip(odd.iter_mut()) {
                *flag &= *parity;
                *parity = false;
            }
        }
    }
}

fn shade_tile_deferred(
    ctx: &RenderCtx<'_>,
    tile_clip: (u32, u32, u32, u32),
    vis: &[DeferredHit],
    opaque_inside: &[bool],
    bufs: &mut FrameBuffers,
) {
    let (left, top, right, bottom) = tile_clip;
    let tw = (right - left) as usize;
    let stride = ctx.width as usize;
    let clear_color = ctx.list.clear_color();

    for py in top..bottom {
        let local_row = ((py - top) as usize) * tw;
        let global_row = (py - ctx.first_row) as usize * stride;
        for px in left..right {
            let local_idx = local_row + ((px - left) as usize);
            let global_idx = global_row + (px as usize);
            match vis[local_idx] {
                DeferredHit::None => {}
                DeferredHit::ClearColor => {
                    bufs.primary[global_idx] = clear_color;
                }
                DeferredHit::Triangle {
                    cmd_idx,
                    tri_offset,
                } => {
                    let is_inside = opaque_inside.get(local_idx).copied().unwrap_or(false);
                    let (mut color, blend) = shade_triangle_at(
                        ctx,
                        cmd_idx as usize,
                        tri_offset as usize,
                        px,
                        py,
                        is_inside,
                    );
                    if bufs.punched[global_idx] {
                        color[3] = 255;
                    }
                    apply_blend_accumulators(
                        color,
                        &mut bufs.primary[global_idx],
                        &mut bufs.secondary[global_idx],
                        blend,
                    );
                }
            }
        }
    }
}

fn rasterize_tile_translucent_presort(
    ctx: &RenderCtx<'_>,
    cmd_idx: usize,
    tile_clip: (u32, u32, u32, u32),
    bufs: &mut FrameBuffers,
) {
    let cmd = ctx.list.commands()[cmd_idx];
    let clip = intersect_bounds(tile_clip, ctx.command_clip(cmd.clip));
    let start = usize::try_from(cmd.first_index).unwrap_or(0);
    let count = usize::try_from(cmd.index_count).unwrap_or(0);
    let stride = ctx.width as usize;

    for tri_offset in (0..count).step_by(3) {
        let verts = ctx.triangle_verts(start + tri_offset, false);
        let edge_inclusive = ctx.triangle_edge_inclusive(cmd, tri_offset, false);
        for_each_covered_pixel_with_edges(
            verts,
            ctx.scale,
            clip,
            cmd.cull,
            edge_inclusive,
            |px, py, z| {
                let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
                if !cmd.depth_compare.passes(z, bufs.depth[global_idx]) {
                    return;
                }
                if cmd.depth_write {
                    bufs.depth[global_idx] = z;
                }
                let (color, blend) = shade_triangle_at(ctx, cmd_idx, tri_offset, px, py, false);
                apply_blend_accumulators(
                    color,
                    &mut bufs.primary[global_idx],
                    &mut bufs.secondary[global_idx],
                    blend,
                );
            },
        );
    }
}

fn rasterize_tile_translucent_autosort(
    ctx: &RenderCtx<'_>,
    trans_cmds: &[usize],
    trans_mod_cmds: &[usize],
    tile_clip: (u32, u32, u32, u32),
    bufs: &mut FrameBuffers,
) {
    let (left, top, right, _) = tile_clip;
    let tw = (right - left) as usize;
    let stride = ctx.width as usize;
    let (buckets, max_layers) = collect_sorted_translucent(ctx, trans_cmds, tile_clip, bufs);

    for layer in 0..max_layers {
        let layer_inside = if trans_mod_cmds.is_empty() {
            Vec::new()
        } else {
            eval_modifier_volumes(ctx, trans_mod_cmds, tile_clip, |local_idx| {
                buckets[local_idx].get(layer).map(|frag| frag.depth)
            })
        };
        for (local_idx, frags) in buckets.iter().enumerate() {
            let Some(&frag) = frags.get(layer) else {
                continue;
            };
            let px = left + u32::try_from(local_idx % tw).unwrap_or(0);
            let py = top + u32::try_from(local_idx / tw).unwrap_or(0);
            let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
            let is_inside = layer_inside.get(local_idx).copied().unwrap_or(false);
            let (color, blend) = shade_triangle_at(
                ctx,
                frag.cmd_idx as usize,
                frag.tri_offset as usize,
                px,
                py,
                is_inside,
            );
            apply_blend_accumulators(
                color,
                &mut bufs.primary[global_idx],
                &mut bufs.secondary[global_idx],
                blend,
            );
        }
    }
}

fn collect_sorted_translucent(
    ctx: &RenderCtx<'_>,
    trans_cmds: &[usize],
    tile_clip: (u32, u32, u32, u32),
    bufs: &FrameBuffers,
) -> (Vec<Vec<SortedFragment>>, usize) {
    let (left, top, right, bottom) = tile_clip;
    let tw = (right - left) as usize;
    let th = (bottom - top) as usize;
    let stride = ctx.width as usize;

    let mut buckets: Vec<Vec<SortedFragment>> = vec![Vec::new(); tw * th];
    let mut order = 0_u32;

    for &cmd_idx in trans_cmds {
        let cmd = ctx.list.commands()[cmd_idx];
        let clip = intersect_bounds(tile_clip, ctx.command_clip(cmd.clip));
        let start = usize::try_from(cmd.first_index).unwrap_or(0);
        let count = usize::try_from(cmd.index_count).unwrap_or(0);
        let cmd_u32 = u32::try_from(cmd_idx).unwrap_or(0);

        for tri_offset in (0..count).step_by(3) {
            let tri_u32 = u32::try_from(tri_offset).unwrap_or(0);
            let current_order = order;
            order = order.wrapping_add(1);
            let verts = ctx.triangle_verts(start + tri_offset, false);
            let edge_inclusive = ctx.triangle_edge_inclusive(cmd, tri_offset, false);
            for_each_covered_pixel_with_edges(
                verts,
                ctx.scale,
                clip,
                cmd.cull,
                edge_inclusive,
                |px, py, z| {
                    let global_idx = (py - ctx.first_row) as usize * stride + (px as usize);
                    // PowerVR2 quirk 5: translucent at exact depth of a punched pixel is skipped.
                    let visible = if bufs.punched[global_idx] {
                        z > bufs.depth[global_idx]
                    } else {
                        z >= bufs.depth[global_idx]
                    };
                    if visible {
                        let local_idx = ((py - top) as usize) * tw + ((px - left) as usize);
                        buckets[local_idx].push(SortedFragment {
                            depth: z,
                            order: current_order,
                            cmd_idx: cmd_u32,
                            tri_offset: tri_u32,
                        });
                    }
                },
            );
        }
    }

    let mut max_layers = 0_usize;
    for frags in &mut buckets {
        if frags.is_empty() {
            continue;
        }
        // Back-to-front: smaller depth first; ties broken by earlier list order first.
        frags.sort_by(|a, b| {
            a.depth
                .partial_cmp(&b.depth)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.order.cmp(&b.order))
        });
        if frags.len() > max_layers {
            max_layers = frags.len();
        }
    }
    (buckets, max_layers)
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

fn intersect_bounds(a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)) -> (u32, u32, u32, u32) {
    let min_x = a.0.max(b.0);
    let min_y = a.1.max(b.1);
    let max_x = a.2.min(b.2).max(min_x);
    let max_y = a.3.min(b.3).max(min_y);
    (min_x, min_y, max_x, max_y)
}

fn edge_fn(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn shared_diagonal_edge_mask(tri: [u32; 3], sibling: [u32; 3]) -> [bool; 3] {
    let mut mask = [true; 3];
    let mut unique_slot = None;
    let mut unique_count = 0_u8;
    for (slot, &idx) in tri.iter().enumerate() {
        if !sibling.contains(&idx) {
            unique_slot = Some(slot);
            unique_count += 1;
        }
    }
    if unique_count == 1 {
        if let Some(slot) = unique_slot {
            mask[slot] = false;
        }
    }
    mask
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]
fn for_each_covered_pixel_with_edges(
    mut verts: [Vertex3d; 3],
    scale: f64,
    clip: (u32, u32, u32, u32),
    cull: CullMode,
    mut edge_inclusive: [bool; 3],
    mut visit: impl FnMut(u32, u32, f32),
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
    let culled = match cull {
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
        edge_inclusive.swap(1, 2);
        area = -area;
    }
    let edges = [(1, 2), (2, 0), (0, 1)];
    let top_left = edges
        .map(|(i, j)| pts[j][1] < pts[i][1] || (pts[j][1] == pts[i][1] && pts[j][0] > pts[i][0]));
    let (start_x, start_y, end_x, end_y) = triangle_bounds(pts, clip);
    let depths = verts.map(|v| f64::from(v.position[2]));

    for py in start_y..end_y {
        for px in start_x..end_x {
            let sample = [f64::from(px) + 0.5, f64::from(py) + 0.5];
            let weights = edges.map(|(i, j)| edge_fn(pts[i], pts[j], sample));
            let outside = (0..3).any(|i| {
                weights[i] < 0.0 || (weights[i] == 0.0 && !edge_inclusive[i] && !top_left[i])
            });
            if outside {
                continue;
            }
            let z = ((weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2])
                / area) as f32;
            visit(px, py, z);
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn eval_triangle_depth_at(
    mut verts: [Vertex3d; 3],
    scale: f64,
    sample_x: f64,
    sample_y: f64,
) -> f32 {
    let mut pts = verts.map(|v| {
        [
            f64::from(v.position[0]) * scale,
            f64::from(v.position[1]) * scale,
        ]
    });
    let mut area = edge_fn(pts[0], pts[1], pts[2]);
    if area < 0.0 {
        verts.swap(1, 2);
        pts.swap(1, 2);
        area = -area;
    }
    let edges = [(1, 2), (2, 0), (0, 1)];
    let sample = [sample_x, sample_y];
    let weights = edges.map(|(i, j)| edge_fn(pts[i], pts[j], sample));
    let depths = verts.map(|v| f64::from(v.position[2]));
    ((weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2]) / area) as f32
}

struct TriangleEval {
    verts: [Vertex3d; 3],
    depths: [f64; 3],
    weights: [f64; 3],
    area: f64,
    depth: f32,
}

#[allow(clippy::cast_possible_truncation, clippy::float_cmp)]
fn eval_triangle_at(mut verts: [Vertex3d; 3], scale: f64, px: u32, py: u32) -> TriangleEval {
    let mut pts = verts.map(|v| {
        [
            f64::from(v.position[0]) * scale,
            f64::from(v.position[1]) * scale,
        ]
    });
    let mut area = edge_fn(pts[0], pts[1], pts[2]);
    if area < 0.0 {
        verts.swap(1, 2);
        pts.swap(1, 2);
        area = -area;
    }
    let edges = [(1, 2), (2, 0), (0, 1)];
    let sample = [f64::from(px) + 0.5, f64::from(py) + 0.5];
    let weights = edges.map(|(i, j)| edge_fn(pts[i], pts[j], sample));
    let depths = verts.map(|v| f64::from(v.position[2]));
    let depth =
        ((weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2]) / area) as f32;
    TriangleEval {
        verts,
        depths,
        weights,
        area,
        depth,
    }
}

struct ActiveShadeParams {
    verts: [Vertex3d; 3],
    texture_id: Option<u64>,
    blend: BlendState,
    fog_mode: FogMode3d,
    color_clamp: bool,
    use_alpha: bool,
    has_offset: bool,
    intensity: u16,
}

fn select_shade_params(
    ctx: &RenderCtx<'_>,
    cmd_idx: usize,
    tri_offset: usize,
    inside: bool,
) -> ActiveShadeParams {
    let cmd = ctx.list.commands()[cmd_idx];
    match (inside, cmd.modifier_effect) {
        (true, ModifierEffect::TwoVolume(variant_idx)) => {
            let variant = ctx.list.inside_variants()[variant_idx as usize];
            let v_start = usize::try_from(variant.first_index).unwrap_or(0);
            ActiveShadeParams {
                verts: ctx.triangle_verts(v_start + tri_offset, true),
                texture_id: variant.texture_id,
                blend: variant.blend,
                fog_mode: variant.fog,
                color_clamp: variant.color_clamp,
                use_alpha: variant.use_alpha,
                has_offset: variant.has_offset,
                intensity: 256,
            }
        }
        (true, ModifierEffect::CheapShadow) => {
            let start = usize::try_from(cmd.first_index).unwrap_or(0);
            ActiveShadeParams {
                verts: ctx.triangle_verts(start + tri_offset, false),
                texture_id: cmd.texture_id,
                blend: cmd.blend,
                fog_mode: cmd.fog,
                color_clamp: cmd.color_clamp,
                use_alpha: cmd.use_alpha,
                has_offset: cmd.has_offset,
                intensity: ctx.list.shadow_scale_intensity(),
            }
        }
        _ => {
            let start = usize::try_from(cmd.first_index).unwrap_or(0);
            ActiveShadeParams {
                verts: ctx.triangle_verts(start + tri_offset, false),
                texture_id: cmd.texture_id,
                blend: cmd.blend,
                fog_mode: cmd.fog,
                color_clamp: cmd.color_clamp,
                use_alpha: cmd.use_alpha,
                has_offset: cmd.has_offset,
                intensity: 256,
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn compute_tsp_depths(eval: &TriangleEval, delta: [f32; 2]) -> ([f32; 3], [f64; 3], f32) {
    let raw_depths = eval.verts.map(|v| v.position[2]);
    if delta[0].to_bits() == 0 && delta[1].to_bits() == 0 {
        return (raw_depths, eval.depths, eval.depth);
    }
    let corners = eval.verts.map(|v| [v.position[0], v.position[1]]);
    let z_deriv = plane_derivatives(corners, raw_depths);
    let z_shift = z_deriv[0] * delta[0] + z_deriv[1] * delta[1];
    if !z_shift.is_finite() {
        return (raw_depths, eval.depths, eval.depth);
    }
    let tsp_depths = raw_depths.map(|z| z + z_shift);
    let tsp_depths_f64 = tsp_depths.map(f64::from);
    let tsp_depth = ((eval.weights[0] * tsp_depths_f64[0]
        + eval.weights[1] * tsp_depths_f64[1]
        + eval.weights[2] * tsp_depths_f64[2])
        / eval.area) as f32;
    (tsp_depths, tsp_depths_f64, tsp_depth)
}

fn eval_fog_depth(
    ctx: &RenderCtx<'_>,
    params: &ActiveShadeParams,
    eval_depth: f32,
    px: u32,
    py: u32,
) -> f32 {
    if !matches!(
        params.fog_mode,
        FogMode3d::LookUpTable | FogMode3d::LookUpTable2
    ) {
        return eval_depth;
    }
    let delta = ctx.list.shade_sample_delta();
    if delta[0].to_bits() == 0 && delta[1].to_bits() == 0 {
        eval_depth
    } else {
        eval_triangle_depth_at(
            params.verts,
            ctx.scale,
            f64::from(px) + 0.5 + f64::from(delta[0]) * ctx.scale,
            f64::from(py) + 0.5 + f64::from(delta[1]) * ctx.scale,
        )
    }
}

fn shade_triangle_at(
    ctx: &RenderCtx<'_>,
    cmd_idx: usize,
    tri_offset: usize,
    px: u32,
    py: u32,
    inside: bool,
) -> ([u8; 4], BlendState) {
    let params = select_shade_params(ctx, cmd_idx, tri_offset, inside);
    let eval = eval_triangle_at(params.verts, ctx.scale, px, py);
    let (tsp_depths_f32, tsp_depths_f64, tsp_depth) =
        compute_tsp_depths(&eval, ctx.list.shade_sample_delta());
    let base_colors = eval.verts.map(|v| v.base_color);
    let offset_colors = eval.verts.map(|v| v.offset_color);
    let uvs = eval.verts.map(|v| v.uv);

    let mut base = interpolate_rgba(
        base_colors,
        tsp_depths_f64,
        eval.weights,
        eval.area,
        ctx.perspective_color,
    );
    if params.intensity < 256 {
        base = base.map(|ch| darken_channel(ch, params.intensity));
    }
    if !params.use_alpha {
        base[3] = 0xFF;
    }

    let offset = if params.has_offset {
        let raw = interpolate_rgba(
            offset_colors,
            tsp_depths_f64,
            eval.weights,
            eval.area,
            ctx.perspective_color,
        );
        if params.intensity < 256 {
            [
                darken_channel(raw[0], params.intensity),
                darken_channel(raw[1], params.intensity),
                darken_channel(raw[2], params.intensity),
                raw[3],
            ]
        } else {
            raw
        }
    } else {
        [0, 0, 0, 0]
    };

    let bound = params.texture_id.and_then(|id| {
        ctx.textures
            .and_then(|store| store.lookup_texture(id).map(|tex| (id, tex)))
    });
    let mut color = if let Some((tex_id, tex)) = bound {
        let uv = interpolate_uv(uvs, tsp_depths_f64, eval.weights, eval.area);
        let texel = sample_bound_texture_with_mip(
            ctx,
            tex_id,
            tex,
            eval.verts,
            tsp_depths_f32,
            uv,
            tsp_depth,
        );
        combine_texel_rgba(tex.sampler.combine, base, texel, offset)
    } else {
        base
    };

    if params.color_clamp {
        color = apply_color_clamp(color, ctx.list.clamp_min(), ctx.list.clamp_max());
    }
    let offset_alpha = params.has_offset.then_some(offset[3]);
    let fog_depth = eval_fog_depth(ctx, &params, eval.depth, px, py);
    color = apply_fog(
        params.fog_mode,
        color,
        fog_depth,
        offset_alpha,
        ctx.list.fog(),
    );

    (color, params.blend)
}

fn darken_channel(value: u8, intensity: u16) -> u8 {
    u8::try_from((u32::from(value) * u32::from(intensity)) >> 8).unwrap_or(0xFF)
}

fn apply_color_clamp(color: [u8; 4], clamp_min: [u8; 4], clamp_max: [u8; 4]) -> [u8; 4] {
    // PowerVR2 quirk: lower limit wins when clamp_min > clamp_max.
    std::array::from_fn(|ch| color[ch].min(clamp_max[ch]).max(clamp_min[ch]))
}

const fn f32_power_of_two(exponent: i32) -> f32 {
    let place = exponent + 126;
    f32::from_bits(if place >= 0 {
        (place.unsigned_abs() + 1) << 23
    } else {
        0x0080_0000 >> place.unsigned_abs()
    })
}

fn eval_fog_table(fog: &FogState, depth: f32) -> u8 {
    let Some(table) = fog.table.as_deref() else {
        return 0;
    };
    let [exp_byte, mantissa, ..] = fog.density.to_le_bytes();
    let exponent = i32::from(i8::from_le_bytes([exp_byte]));
    let density = f32::from(mantissa) * f32_power_of_two(-7) * f32_power_of_two(exponent);
    let below_256 = f32::from_bits(0x437F_FFFF);
    let scaled = depth * density;
    let clamped_low = if scaled > 1.0_f32 { scaled } else { 1.0_f32 };
    let clamped = if below_256 < clamped_low {
        below_256
    } else {
        clamped_low
    };
    let word = clamped.to_bits();
    let exp_low3 = (word >> 23) & 7;
    let mant_hi4 = (word >> 19) & 0xF;
    let index = (((exp_low3 + 1) & 7) << 4) | mant_hi4;
    let [next, this] = table[index as usize].to_le_bytes();
    let frac = ((word >> 11) & 0xFF).to_le_bytes()[0];
    pvr2_mix(next, this, frac)
}

fn apply_fog(
    mode: FogMode3d,
    color: [u8; 4],
    depth: f32,
    offset_alpha: Option<u8>,
    fog: &FogState,
) -> [u8; 4] {
    let towards = |target: [u8; 4], factor: u8| {
        [
            pvr2_mix(target[0], color[0], factor),
            pvr2_mix(target[1], color[1], factor),
            pvr2_mix(target[2], color[2], factor),
            color[3],
        ]
    };
    match (mode, offset_alpha) {
        (FogMode3d::NoFog, _) | (FogMode3d::PerVertex, None) => color,
        (FogMode3d::PerVertex, Some(alpha)) => towards(fog.vertex_color, alpha),
        (FogMode3d::LookUpTable, _) => towards(fog.table_color, eval_fog_table(fog, depth)),
        (FogMode3d::LookUpTable2, _) => [
            fog.table_color[0],
            fog.table_color[1],
            fog.table_color[2],
            eval_fog_table(fog, depth),
        ],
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

#[allow(clippy::float_cmp)]
fn plane_derivatives(corners: [[f32; 2]; 3], values: [f32; 3]) -> [f32; 2] {
    let [a, b, c] = corners;
    let first = [b[0] - a[0], b[1] - a[1]];
    let second = [c[0] - a[0], c[1] - a[1]];
    let area = first[0] * second[1] - second[0] * first[1];
    if area == 0.0 || !area.is_finite() {
        return [0.0, 0.0];
    }
    let rise1 = values[1] - values[0];
    let rise2 = values[2] - values[0];
    let dx = (rise1 * second[1] - rise2 * first[1]) / area;
    let dy = (rise2 * first[0] - rise1 * second[0]) / area;
    [dx, dy]
}

/// Evaluate mip-map LOD level and trilinear blend fraction in **native** target
/// pixel coordinates using perspective-consistent TSP vertex depths so internal
/// resolution scaling (`2x..=8x`) and nonzero `shade_sample_delta` preserve
/// native texel density (`GPU-07`, `ADR-0096` §3).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp
)]
fn eval_mip_selection(
    verts: [Vertex3d; 3],
    tsp_depths: [f32; 3],
    tex_width: u32,
    tex_height: u32,
    uv: [f64; 2],
    depth: f32,
    params: MipmapParams3d,
) -> (u32, u8) {
    let adjust = u32::from(params.d_adjust & 0xF);
    if params.levels <= 1 || adjust == 0 || depth == 0.0 || !depth.is_finite() {
        return (0, 0);
    }
    let corners = verts.map(|v| [v.position[0], v.position[1]]);
    let dims = [tex_width as f32, tex_height as f32];
    let z_deriv = plane_derivatives(corners, tsp_depths);
    let jac: [[f32; 2]; 2] = std::array::from_fn(|axis| {
        let vals = [
            verts[0].uv[axis] * dims[axis] * tsp_depths[0],
            verts[1].uv[axis] * dims[axis] * tsp_depths[1],
            verts[2].uv[axis] * dims[axis] * tsp_depths[2],
        ];
        let p_deriv = plane_derivatives(corners, vals);
        let coord = (uv[axis] as f32) * dims[axis];
        [
            (p_deriv[0] - coord * z_deriv[0]) / depth,
            (p_deriv[1] - coord * z_deriv[1]) / depth,
        ]
    });

    let d_sq = if params.dcalc_exact {
        let along_x = jac[0][0] * jac[0][0] + jac[1][0] * jac[1][0];
        let along_y = jac[0][1] * jac[0][1] + jac[1][1] * jac[1][1];
        if along_x.is_nan() || along_y.is_nan() {
            0.0_f32
        } else {
            along_x.max(along_y)
        }
    } else {
        (jac[0][0] * jac[1][1] - jac[0][1] * jac[1][0]).abs()
    };

    let adjust_sq = u16::try_from(adjust * adjust).unwrap_or(225);
    let scale_sq = f32::from(adjust_sq) * f32_power_of_two(-4);
    let adj_sq = d_sq * scale_sq;
    if adj_sq.is_nan() || adj_sq <= 1.0_f32 {
        return (0, 0);
    }
    let max_level = params.levels - 1;
    let raw = adj_sq.to_bits();
    let raw_exp = (raw >> 23) & 0xFF;
    if raw_exp == 0xFF {
        return (max_level, 0);
    }
    let unbiased = raw_exp - 127;
    let level = unbiased >> 1;
    if level >= max_level {
        return (max_level, 0);
    }
    let odd = unbiased & 1;
    let sig = 0x0080_0000_u64 | u64::from(raw & 0x007F_FFFF);
    let root = (sig << (9 + odd)).isqrt();
    let frac_q16 = root.saturating_sub(65_536);
    let fraction = u8::try_from(frac_q16 >> 8).unwrap_or(0xFF);
    (level, fraction)
}

fn sample_bound_texture_with_mip(
    ctx: &RenderCtx<'_>,
    texture_id: u64,
    tex: BoundTextureRef<'_>,
    verts: [Vertex3d; 3],
    tsp_depths: [f32; 3],
    uv: [f64; 2],
    depth: f32,
) -> [u8; 4] {
    let Some(store) = ctx.textures else {
        return sample_bound_texture(tex, uv);
    };
    let Some(mip_params) = store.lookup_mipmap_params(texture_id) else {
        return sample_bound_texture(tex, uv);
    };
    if mip_params.levels <= 1 {
        return sample_bound_texture(tex, uv);
    }
    let (level, fraction) = eval_mip_selection(
        verts, tsp_depths, tex.width, tex.height, uv, depth, mip_params,
    );
    let max_level = mip_params.levels - 1;
    let (target_level, weight, force_bilinear) = match mip_params.trilinear_pass_b {
        None => (level.min(max_level), 256_u32, false),
        Some(false) => (level.min(max_level), 256 - u32::from(fraction), true),
        Some(true) => {
            let weight = u32::from(fraction);
            if weight == 0 {
                return [0, 0, 0, 0];
            }
            (level.saturating_add(1).min(max_level), weight, true)
        }
    };
    let mut effective_tex = if target_level == 0 {
        tex
    } else if let Some(mip_ref) = store.lookup_mip_level(texture_id, target_level) {
        let valid_mip = mip_ref.width > 0
            && mip_ref.height > 0
            && (mip_ref.width as usize)
                .checked_mul(mip_ref.height as usize)
                .and_then(|px| px.checked_mul(4))
                == Some(mip_ref.rgba8.len());
        if valid_mip {
            BoundTextureRef {
                width: mip_ref.width,
                height: mip_ref.height,
                rgba8: mip_ref.rgba8,
                sampler: tex.sampler,
            }
        } else {
            tex
        }
    } else {
        tex
    };
    if force_bilinear {
        effective_tex.sampler.filter = TextureFilter3d::Bilinear;
    }
    let sampled = sample_bound_texture(effective_tex, uv);
    if weight == 256 {
        sampled
    } else {
        sampled.map(|ch| u8::try_from((u32::from(ch) * weight) >> 8).unwrap_or(0xFF))
    }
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

fn blend_factor_u8(factor: BlendFactor, src: [u8; 4], dst: [u8; 4], ch: usize) -> u8 {
    match factor {
        BlendFactor::Zero => 0,
        BlendFactor::One => 0xFF,
        BlendFactor::SrcAlpha => src[3],
        BlendFactor::OneMinusSrcAlpha => !src[3],
        BlendFactor::DstAlpha => dst[3],
        BlendFactor::OneMinusDstAlpha => !dst[3],
        BlendFactor::SrcColor => src[ch],
        BlendFactor::OneMinusSrcColor => !src[ch],
        BlendFactor::DstColor => dst[ch],
        BlendFactor::OneMinusDstColor => !dst[ch],
    }
}

fn apply_blend_accumulators(
    fragment: [u8; 4],
    primary: &mut [u8; 4],
    secondary: &mut [u8; 4],
    state: BlendState,
) {
    let source = if state.src_select_secondary {
        *secondary
    } else {
        fragment
    };
    let target = if state.dst_select_secondary {
        secondary
    } else {
        primary
    };
    if !state.enabled {
        *target = source;
        return;
    }
    let destination = *target;
    *target = std::array::from_fn(|ch| {
        let src_w = blend_factor_u8(state.src_factor, source, destination, ch);
        let dst_w = blend_factor_u8(state.dst_factor, source, destination, ch);
        let sum = pvr2_scaled(source[ch], src_w) + pvr2_scaled(destination[ch], dst_w);
        u8::try_from(sum >> 8).unwrap_or(0xFF)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_triangle_command(first_index: u32, index_count: u32) -> DrawCommand {
        DrawCommand::basic(DrawPassKind::Opaque, first_index, index_count)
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
        assert!(caps.supports_modifier_volumes);
        assert!(caps.supports_per_pixel_sort);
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

        // Missing fog lookup table for LookUpTable fog mode.
        let target = TargetDesc::native_rgba8(4, 4);
        let mut fog_builder = DrawListBuilder::new(target);
        let v0 = fog_builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let v1 = fog_builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let v2 = fog_builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let first = fog_builder.push_triangle(v0, v1, v2).unwrap();
        fog_builder.push_command(DrawCommand {
            fog: FogMode3d::LookUpTable,
            ..sample_triangle_command(first, 3)
        });
        assert_eq!(
            backend.submit_and_readback(&fog_builder.build().unwrap()),
            Err(Draw3dError::UnsupportedFeature("fog lookup table missing"))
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
    fn metal_bridge_executes_per_pixel_sort_on_software_fallback() {
        let target = TargetDesc::native_rgba8(4, 4);
        let list = full_screen_list(target, [10, 20, 30, 255]);
        let spec = MetalPipelineSpec::for_pvr2_exact(target).unwrap();
        let mut bridge = MetalFallbackBridge::negotiate(&NullMetalProbe, spec, false);
        assert!(!bridge.plan().uses_metal());
        let frame = bridge.submit_and_readback(&list).unwrap();
        assert_eq!(frame.pixel(0, 0), Some([10, 20, 30, 255]));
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

    #[test]
    fn immediate_path_rejects_modifier_volumes_without_tile_passes() {
        let target = TargetDesc::native_rgba8(4, 4);
        let mut builder = DrawListBuilder::new(target);
        let v0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let v1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let v2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 1.0, [255, 255, 255, 255]))
            .unwrap();
        let first = builder.push_triangle(v0, v1, v2).unwrap();
        builder.push_command(DrawCommand {
            pass: DrawPassKind::ModifierVolume,
            modifier_op: ModifierVolumeOp::IncludeLast,
            ..sample_triangle_command(first, 3)
        });
        let list = builder.build().unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        assert_eq!(
            backend.submit_and_readback(&list),
            Err(Draw3dError::UnsupportedFeature(
                "modifier volumes require tile passes"
            ))
        );
    }

    #[test]
    fn use_alpha_false_forces_opaque_alpha_even_at_full_intensity() {
        let target = TargetDesc::native_rgba8(4, 4);
        let mut builder = DrawListBuilder::new(target).shadow_scale_intensity(256);
        let v0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 0.5, [100, 120, 140, 40]))
            .unwrap();
        let v1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.5, [100, 120, 140, 40]))
            .unwrap();
        let v2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 0.5, [100, 120, 140, 40]))
            .unwrap();
        let first = builder.push_triangle(v0, v1, v2).unwrap();
        builder.push_command(DrawCommand {
            use_alpha: false,
            ..sample_triangle_command(first, 3)
        });
        let list = builder.build().unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        let frame = backend.submit_and_readback(&list).unwrap();
        assert_eq!(frame.pixel(2, 1), Some([100, 120, 140, 255]));
    }

    #[test]
    fn modifier_volumes_use_inclusive_edges_on_shared_diagonal() {
        let target = TargetDesc::native_rgba8(4, 4);
        let mut builder = DrawListBuilder::new(target)
            .clear_color([0, 0, 0, 255])
            .clear_depth(0.1)
            .shadow_scale_intensity(128);
        // Opaque quad covering 4x4 at z = 0.5 with CheapShadow.
        let q0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 0.5, [200, 100, 80, 255]))
            .unwrap();
        let q1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.5, [200, 100, 80, 255]))
            .unwrap();
        let q2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 0.5, [200, 100, 80, 255]))
            .unwrap();
        let q3 = builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 0.5, [200, 100, 80, 255]))
            .unwrap();
        let quad_first = builder.push_triangle(q0, q1, q2).unwrap();
        let _ = builder.push_triangle(q0, q2, q3).unwrap();
        builder.push_command(DrawCommand {
            modifier_effect: ModifierEffect::CheapShadow,
            ..sample_triangle_command(quad_first, 6)
        });

        // Two diagonal-splitting modifier triangles covering (0,0)..(4,4) at z = 0.8.
        let m0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 0.8, [0, 0, 0, 0]))
            .unwrap();
        let m1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.8, [0, 0, 0, 0]))
            .unwrap();
        let m2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 0.8, [0, 0, 0, 0]))
            .unwrap();
        let m3 = builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 0.8, [0, 0, 0, 0]))
            .unwrap();
        let mod_t0 = builder.push_triangle(m0, m1, m2).unwrap();
        builder.push_command(DrawCommand {
            pass: DrawPassKind::ModifierVolume,
            modifier_op: ModifierVolumeOp::Normal,
            ..sample_triangle_command(mod_t0, 3)
        });
        let mod_t1 = builder.push_triangle(m0, m2, m3).unwrap();
        builder.push_command(DrawCommand {
            pass: DrawPassKind::ModifierVolume,
            modifier_op: ModifierVolumeOp::IncludeLast,
            ..sample_triangle_command(mod_t1, 3)
        });

        builder.push_tile_pass(TilePassDesc {
            clip: Rect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            keep_z: false,
            keep_accumulators: false,
            flush: true,
            clear_background: true,
            translucent_sort: TranslucentSortMode::PerPixelAutoSort,
            first_command: 0,
            command_count: 3,
        });

        let list = builder.build().unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        let frame = backend.submit_and_readback(&list).unwrap();
        // Off-diagonal pixels are inside once -> darkened to 0.5x ([100, 50, 40, 127]).
        assert_eq!(frame.pixel(3, 0), Some([100, 50, 40, 127]));
        assert_eq!(frame.pixel(0, 3), Some([100, 50, 40, 127]));
        // Diagonal pixels sit on both edges -> toggled twice -> outside ([200, 100, 80, 255]).
        assert_eq!(frame.pixel(1, 1), Some([200, 100, 80, 255]));
        assert_eq!(frame.pixel(2, 2), Some([200, 100, 80, 255]));
    }

    #[test]
    fn immediate_punch_through_with_blending_forces_opaque_alpha() {
        let target = TargetDesc::native_rgba8(4, 4);
        let mut builder = DrawListBuilder::new(target).clear_color([20, 40, 60, 255]);
        let v0 = builder
            .push_vertex(Vertex3d::colored(0.0, 0.0, 0.8, [200, 100, 50, 0x90]))
            .unwrap();
        let v1 = builder
            .push_vertex(Vertex3d::colored(4.0, 0.0, 0.8, [200, 100, 50, 0x90]))
            .unwrap();
        let v2 = builder
            .push_vertex(Vertex3d::colored(4.0, 4.0, 0.8, [200, 100, 50, 0x90]))
            .unwrap();
        let v3 = builder
            .push_vertex(Vertex3d::colored(0.0, 4.0, 0.8, [200, 100, 50, 0x90]))
            .unwrap();
        let first = builder.push_triangle(v0, v1, v2).unwrap();
        let _ = builder.push_triangle(v0, v2, v3).unwrap();
        builder.push_command(DrawCommand {
            pass: DrawPassKind::PunchThrough,
            blend: BlendState::ALPHA,
            alpha_ref: 0x80,
            ..sample_triangle_command(first, 6)
        });
        let list = builder.build().unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        let frame = backend.submit_and_readback(&list).unwrap();
        // Visible punch-through pixels must unconditionally force alpha = 255
        // before blending, so SRC_ALPHA / ONE_MINUS_SRC_ALPHA writes full RGB + A=255.
        assert_eq!(frame.pixel(1, 1), Some([200, 100, 50, 255]));
    }

    #[test]
    fn internal_scale_profile_validation_rejects_non_play_scaled() {
        let scale2 = ResolutionScale::new(2).unwrap();
        assert_eq!(
            ResolutionScale::NATIVE.validate_for_profile(ExecutionProfile::Exact),
            Ok(ResolutionScale::NATIVE)
        );
        assert_eq!(
            ResolutionScale::NATIVE.validate_for_profile(ExecutionProfile::Fast),
            Ok(ResolutionScale::NATIVE)
        );
        assert_eq!(
            scale2.validate_for_profile(ExecutionProfile::Exact),
            Err(Draw3dError::ScaleRequiresPlayProfile {
                scale: scale2,
                profile: ExecutionProfile::Exact,
            })
        );
        assert_eq!(
            scale2.validate_for_profile(ExecutionProfile::Fast),
            Err(Draw3dError::ScaleRequiresPlayProfile {
                scale: scale2,
                profile: ExecutionProfile::Fast,
            })
        );
        assert_eq!(
            scale2.validate_for_profile(ExecutionProfile::Play),
            Ok(scale2)
        );
        assert!(ResolutionScale::NATIVE.is_allowed_in_profile(ExecutionProfile::Exact));
        assert!(ResolutionScale::NATIVE.is_allowed_in_profile(ExecutionProfile::Fast));
        assert!(!scale2.is_allowed_in_profile(ExecutionProfile::Exact));
        assert!(!scale2.is_allowed_in_profile(ExecutionProfile::Fast));
        assert!(scale2.is_allowed_in_profile(ExecutionProfile::Play));

        let spec = MetalPipelineSpec::for_pvr2_exact(TargetDesc::native_rgba8(640, 480)).unwrap();
        let exact_plan = MetalBackendPlan::negotiate_for_profile(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            spec.clone(),
            ExecutionProfile::Exact,
        );
        assert_eq!(
            exact_plan.fallback_reason,
            Some(MetalFallbackReason::ExactProfileRequiresSoftware)
        );
        let play_plan = MetalBackendPlan::negotiate_for_profile(
            &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            spec,
            ExecutionProfile::Play,
        );
        assert!(play_plan.uses_metal());
    }
}
