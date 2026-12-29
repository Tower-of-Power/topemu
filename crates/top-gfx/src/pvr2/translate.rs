// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` snapshot to `DrawList` translator (`GPU-01`, `GPU-03`–`GPU-05`)
//!
//! ## Overview
//!
//! Translates an immutable [`top_pvr2::scene::Snapshot`] (region array, all
//! five object lists, stored parameters, background plane, fog table, colour
//! clamp, modifier volumes, and clip/alpha/cull registers) into a validated
//! [`crate::draw3d::DrawList`] together with deterministic texture bindings
//! from [`super::atlas::GpuTextureAtlas`] (`GPU-02`).
//!
//! - `GPU-01`: Opaque & punch-through lists, strips/arrays/quads, flat &
//!   Gouraud shading, all 8 ISP depth compare modes, `FPU_CULL_VAL`,
//!   `PT_ALPHA_REF`, background plane, tile / `FB_X_CLIP` / `FB_Y_CLIP` / user
//!   clip rects, and Play-only `InternalScale` guards.
//! - `GPU-03`: Auto-sorted per-pixel translucent lists (`FPU_PARAM_CFG` /
//!   `ISP_FEED_CFG` / `region.pre_sort == false`) and submission-order
//!   pre-sorted translucent lists, plus secondary accumulation buffer
//!   (`src_select` / `dst_select`) and punch-through equal-depth exclusion.
//! - `GPU-04`: Opaque & translucent modifier volume lists (`Normal`,
//!   `InsideLast`, `OutsideLast`), cheap-shadow intensity scaling
//!   (`FPU_SHAD_SCALE`), and full two-volume Area-0 / Area-1 parameters.
//! - `GPU-05`: All 4 fog modes (`NoFog`, `LookUpTable`, `PerVertex`,
//!   `LookUpTable2`), all 8 source & destination TSP blend factors with
//!   primary/secondary accumulation buffers, and `FOG_CLAMP_MIN..=MAX`.
//!
//! `top-pvr2` remains completely untouched; this translator lives strictly in
//! the host graphics layer (`top-gfx`) and introduces zero state into
//! `top-core` or `top-state` (`ADR-0096` §§1, 3).
//!
//! ## Register summary
//!
//! | Register | Use in translator |
//! |---|---|
//! | `REGION_BASE`, `FPU_PARAM_CFG[21]` | Type 1 (5-word) vs Type 2 (6-word) region array walk |
//! | `ISP_FEED_CFG[0]`, `RegionControl[29]` | Translucent pre-sort vs per-pixel auto-sort selection |
//! | `PARAM_BASE` | Base address for stored polygon/sprite/volume parameter blocks |
//! | `ISP_BACKGND_T`, `ISP_BACKGND_D` | Background plane colour/shading and initial `1/W` depth (`& !0xF`) |
//! | `FPU_CULL_VAL` | Determinant area threshold for `CullMode::{Small, Negative, Positive}` |
//! | `FPU_SHAD_SCALE` | Two-volume (`bit 8 == 0`) vs cheap-shadow (`bits 7:0` / 256) mode |
//! | `HALF_OFFSET[1:0]` | Independent ISP (`[0]`) coverage and TSP (`[1]`) shading half-pixel offsets |
//! | `PT_ALPHA_REF[7:0]` | Punch-through alpha threshold (`alpha >= ref` passes and writes depth) |
//! | `FOG_TABLE`, `FOG_DENSITY`, `FOG_COL_RAM`, `FOG_COL_VERT` | All 4 `PowerVR2` fog modes |
//! | `FOG_CLAMP_MIN`, `FOG_CLAMP_MAX` | Per-channel colour clamp applied before fog |
//! | `FB_X_CLIP`, `FB_Y_CLIP`, `SCALER_CTL` | Hardware pixel clip window (post-scaler when scaler is active) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Per-tile deferred passes (`TilePassDesc`).** Each region-array entry
//!    emits a [`TilePassDesc`] carrying its clip rect, `keep_z`,
//!    `keep_accumulators`, `flush`, `clear_background`, and
//!    [`TranslucentSortMode`]. This matches `PowerVR2`'s deferred TBDR
//!    visibility-before-shading pipeline (`crates/top-pvr2/src/series.rs:284-322`),
//!    so non-replace opaque blends, opaque modifier volumes, and multi-pass
//!    same-tile continuations (`no_flush` / `keep_z`) match `top-pvr2` pixel
//!    for pixel.
//! 2. **Strip parity and culling (`FPU_CULL_VAL`).** Odd triangles of a strip
//!    swap vertices `(1, 2)` when emitting indices so hardware `CullMode::Front`
//!    and `CullMode::Back` match `top_pvr2::setup::Setup::new` determinant sign
//!    conventions; degenerate and sub-`FPU_CULL_VAL` primitives are culled
//!    using exact `top_pvr2::number::Real` arithmetic.
//! 3. **Modifier volume closing commits survive culling.** When a volume's
//!    `InsideLast` or `OutsideLast` triangle is culled, a degenerate closing
//!    command is still emitted so the `inside |= odd` / `inside &= odd` commit
//!    and parity reset execute (`crates/top-pvr2/src/passes.rs:108-124`).
//! 4. **Pre-sorted translucent ignores modifier volumes.** When
//!    `snapshot.pre_sorted(&region)` is `true`, translucent primitives use
//!    their own `ISP.depth_compare` and `!ISP.z_write_disable`, and
//!    `region.lists[3]` (translucent modifier volumes) is skipped
//!    (`crates/top-pvr2/src/passes.rs` quirk 7).
//! 5. **Quads derive corner 3 from corners 0..=2.** Matching `PowerVR2`
//!    hardware (`crates/top-pvr2/src/params.rs` quirk 6), a quad's fourth
//!    vertex contributes only `(X, Y)`; its `1/W`, colour, and UV are evaluated
//!    on the plane through corners `(0, 1, 2)` for both Area 0 and Area 1.
//! 6. **Active scaler defers `FB_X_CLIP`/`FB_Y_CLIP` to `RttReadback`.** When
//!    `SCALER_CTL` enables horizontal or vertical scaling, clip limits apply in
//!    post-scaler coordinates (`crates/top-pvr2/src/scale.rs` quirk 5), so the
//!    translator renders unclipped source tiles for `RttReadback` to scale and
//!    clip.
//! 7. **Play-only internal scale guard.** Scales above [`InternalScale::NATIVE`]
//!    are rejected when `TranslateConfig::exact_profile` is `true`
//!    (`ADR-0096` §3).
//!
//! ## Known unknowns
//!
//! - `U-5223` (ISP/TSP internal precision)
//! - `U-5238` (exact edge coverage tie-breaking)
//! - `U-5240` (exclusion volumes and sorted translucent depth writes)
//! - `U-5243` (tile accumulation buffer initial state)
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md`
//! 2. `crates/top-pvr2/src/scene.rs:1-311`
//! 3. `crates/top-pvr2/src/params.rs:1-333`
//! 4. `crates/top-pvr2/src/setup.rs:1-231`
//! 5. `crates/top-pvr2/src/isp.rs:1-189`
//! 6. `crates/top-pvr2/src/passes.rs:1-343`
//! 7. `crates/top-pvr2/src/shade.rs:1-551`
//! 8. `crates/top-pvr2/src/series.rs:1-324`
//! 9. `crates/top-pvr2/src/frame.rs:1-258`

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;

use top_pvr2::number::Real;
use top_pvr2::params::Primitive;
use top_pvr2::scene::{ListPointer, RegionEntry, Registers, Snapshot, TILE_PIXELS};
use top_pvr2::setup::Plane;
use top_pvr2_format::param::{
    BlendFactor as Pvr2BlendFactor, CullMode as Pvr2CullMode, DepthCompare as Pvr2DepthCompare,
    FogMode as Pvr2FogMode, TspWord, VolumeInstruction,
};
use top_pvr2_format::texture::PixelFormat as Pvr2PixelFormat;
use top_pvr2_format::{bit, bits};

use crate::Rect;
use crate::draw3d::{
    BlendFactor, BlendState, CullMode, DepthCompare, Draw3dError, DrawCommand, DrawList,
    DrawListBuilder, DrawPassKind, EdgeRule, ExecutionProfile, FogMode3d, FogState,
    InsideShadeSpec, InternalScale, ModifierEffect, ModifierVolumeOp, ModifierVolumeTarget,
    TargetDesc, TargetPixelFormat, TilePassDesc, TranslucentSortMode, Vertex3d,
};
use crate::pvr2::atlas::GpuTextureAtlas;
use crate::pvr2::rtt::RttConfig;

/// Errors returned while translating a `PowerVR2` [`Snapshot`] into a
/// [`DrawList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateError {
    /// Internal resolution scaling above `1x` was requested under `Exact`.
    ScaleForbiddenInExact(InternalScale),
    /// Internal resolution scaling above `1x` was requested under a non-`Play`
    /// profile such as [`ExecutionProfile::Fast`] (`ADR-0096` §3.3).
    ScaleRequiresPlayProfile {
        scale: InternalScale,
        profile: ExecutionProfile,
    },
    /// Caller-supplied user clip rectangle is empty or exceeds target bounds.
    InvalidUserClip { clip: Rect, width: u32, height: u32 },
    /// Snapshot uses an unmodeled `PowerVR2` feature that requires falling back
    /// to `top-pvr2`.
    UnsupportedFeature(&'static str),
    /// Underlying `DrawList` construction or validation failed.
    DrawList(Draw3dError),
}

impl fmt::Display for TranslateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ScaleForbiddenInExact(scale) => write!(
                f,
                "internal scale {scale} is forbidden under ExecutionProfile::Exact (requires 1x)"
            ),
            Self::ScaleRequiresPlayProfile { scale, profile } => write!(
                f,
                "internal scale {scale} requires ExecutionProfile::Play (rejected in `{}` profile; requires 1x)",
                profile.key()
            ),
            Self::InvalidUserClip {
                clip,
                width,
                height,
            } => write!(
                f,
                "user clip rect ({}, {} + {}x{}) is invalid for target {width}x{height}",
                clip.x, clip.y, clip.width, clip.height
            ),
            Self::UnsupportedFeature(feature) => {
                write!(f, "unsupported PowerVR2 GPU feature: {feature}")
            }
            Self::DrawList(err) => write!(f, "draw list validation failed: {err}"),
        }
    }
}

impl std::error::Error for TranslateError {}

impl From<Draw3dError> for TranslateError {
    fn from(err: Draw3dError) -> Self {
        match err {
            Draw3dError::ScaleRequiresPlayProfile {
                scale,
                profile: ExecutionProfile::Exact,
            } => Self::ScaleForbiddenInExact(scale),
            Draw3dError::ScaleRequiresPlayProfile { scale, profile } => {
                Self::ScaleRequiresPlayProfile { scale, profile }
            }
            other => Self::DrawList(other),
        }
    }
}

/// Configuration for translating a `PowerVR2` [`Snapshot`] into a [`DrawList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranslateConfig {
    /// Native render target width in pixels (must be non-zero).
    pub width: u32,
    /// Native render target height in pixels (must be non-zero).
    pub height: u32,
    /// Internal resolution scale (`1x` for `Exact`/`Fast`, `1x..=8x` for `Play`).
    pub scale: InternalScale,
    /// Render target pixel format (defaults to [`TargetPixelFormat::Rgba8888`]).
    pub pixel_format: TargetPixelFormat,
    /// When `true` (`ExecutionProfile::Exact`), any scale above `1x` is
    /// rejected (`ADR-0096` §3).
    pub exact_profile: bool,
    /// Optional explicit user clip rectangle in native target pixels,
    /// intersected with each region tile and `FB_X_CLIP`/`FB_Y_CLIP`.
    pub user_clip: Option<Rect>,
    execution_profile: ExecutionProfile,
}

impl TranslateConfig {
    /// Construct a native `1x` `Rgba8888` translation config suitable for
    /// `Exact` parity verification.
    #[must_use]
    pub const fn native(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            scale: InternalScale::NATIVE,
            pixel_format: TargetPixelFormat::Rgba8888,
            exact_profile: true,
            user_clip: None,
            execution_profile: ExecutionProfile::Exact,
        }
    }

    /// Construct a `Play`-profile translation config at internal resolution
    /// `scale` (`1x..=8x`).
    #[must_use]
    pub const fn play_scaled(width: u32, height: u32, scale: InternalScale) -> Self {
        Self {
            width,
            height,
            scale,
            pixel_format: TargetPixelFormat::Rgba8888,
            exact_profile: false,
            user_clip: None,
            execution_profile: ExecutionProfile::Play,
        }
    }

    /// Construct a validated translation config for `profile` and `scale`.
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError::ScaleForbiddenInExact`] when `profile` is
    /// [`ExecutionProfile::Exact`] and `scale > 1x`, or
    /// [`TranslateError::ScaleRequiresPlayProfile`] for any other non-`Play`
    /// profile paired with `scale > 1x` (`ADR-0096` §3.3).
    pub const fn for_profile(
        width: u32,
        height: u32,
        profile: ExecutionProfile,
        scale: InternalScale,
    ) -> Result<Self, TranslateError> {
        if !scale.is_allowed_in_profile(profile) {
            return Err(match profile {
                ExecutionProfile::Exact => TranslateError::ScaleForbiddenInExact(scale),
                other => TranslateError::ScaleRequiresPlayProfile {
                    scale,
                    profile: other,
                },
            });
        }
        Ok(Self {
            width,
            height,
            scale,
            pixel_format: TargetPixelFormat::Rgba8888,
            exact_profile: matches!(profile, ExecutionProfile::Exact),
            user_clip: None,
            execution_profile: profile,
        })
    }

    /// Return the effective [`ExecutionProfile`] enforced by this config.
    #[must_use]
    pub const fn profile(self) -> ExecutionProfile {
        if self.exact_profile {
            ExecutionProfile::Exact
        } else if matches!(self.execution_profile, ExecutionProfile::Fast) {
            ExecutionProfile::Fast
        } else {
            ExecutionProfile::Play
        }
    }

    /// Override the execution profile enforced by this config.
    #[must_use]
    pub const fn with_profile(mut self, profile: ExecutionProfile) -> Self {
        self.exact_profile = matches!(profile, ExecutionProfile::Exact);
        self.execution_profile = profile;
        self
    }

    /// Restrict emitted draw calls to `clip` (intersected with tile bounds and
    /// `FB_X_CLIP`/`FB_Y_CLIP`).
    #[must_use]
    pub const fn with_user_clip(mut self, clip: Rect) -> Self {
        self.user_clip = Some(clip);
        self
    }

    /// Override the target pixel format.
    #[must_use]
    pub const fn with_pixel_format(mut self, pixel_format: TargetPixelFormat) -> Self {
        self.pixel_format = pixel_format;
        self
    }

    /// Override whether `ExecutionProfile::Exact` scale guards are enforced.
    #[must_use]
    pub const fn with_exact_profile(mut self, exact_profile: bool) -> Self {
        self.exact_profile = exact_profile;
        self
    }
}

#[test]
fn public_exact_flag_matches_builder_without_promoting_fast() {
    for profile in [
        ExecutionProfile::Exact,
        ExecutionProfile::Play,
        ExecutionProfile::Fast,
    ] {
        let base = TranslateConfig::native(32, 32).with_profile(profile);
        let mut direct = base;
        direct.scale = InternalScale::new(2).unwrap();
        for flag in [true, false] {
            direct.exact_profile = flag;
            assert_eq!(direct.profile(), base.with_exact_profile(flag).profile());
            assert_eq!(
                validate_translate_config(direct).is_ok(),
                !flag && profile != ExecutionProfile::Fast
            );
        }
    }
}

/// Diagnostic counters collected during one snapshot translation pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranslateStats {
    pub regions_visited: u32,
    pub regions_clipped_out: u32,
    pub opaque_primitives: u32,
    pub punch_through_primitives: u32,
    pub translucent_primitives: u32,
    pub opaque_modifier_primitives: u32,
    pub translucent_modifier_primitives: u32,
    pub translucent_autosort_regions: u32,
    pub translucent_presort_regions: u32,
    pub primitives_culled: u32,
    pub triangles_emitted: u32,
    pub commands_emitted: u32,
    pub textured_commands: u32,
    pub background_draws: u32,
    pub translucent_lists_skipped: u32,
    pub modifier_volume_lists_skipped: u32,
}

/// Result of translating one `PowerVR2` snapshot into a validated [`DrawList`].
#[derive(Clone, Debug)]
pub struct TranslatedFrame {
    pub draw_list: DrawList,
    pub stats: TranslateStats,
}

/// Translate `snapshot` into a validated [`DrawList`] and populate a fresh
/// [`GpuTextureAtlas`] with all textures referenced by the scene.
///
/// # Errors
///
/// Returns [`TranslateError`] if `config` violates `Exact`-profile scale rules,
/// specifies an invalid target or user clip rectangle, uses an unsupported
/// hardware continuation, or produces an invalid draw list.
pub fn translate_snapshot(
    snapshot: &Snapshot<'_>,
    config: TranslateConfig,
) -> Result<(TranslatedFrame, GpuTextureAtlas), TranslateError> {
    let mut atlas = GpuTextureAtlas::new();
    let frame = translate_snapshot_with_atlas(snapshot, config, &mut atlas)?;
    Ok((frame, atlas))
}

fn validate_translate_config(config: TranslateConfig) -> Result<TargetDesc, TranslateError> {
    if config.exact_profile && !config.scale.is_exact_compatible() {
        return Err(TranslateError::ScaleForbiddenInExact(config.scale));
    }
    if !config.scale.is_allowed_in_profile(config.profile()) {
        return Err(TranslateError::ScaleRequiresPlayProfile {
            scale: config.scale,
            profile: config.profile(),
        });
    }
    let target = TargetDesc::new(
        config.width,
        config.height,
        config.scale,
        config.pixel_format,
    );
    target.validate()?;
    if let Some(clip) = config.user_clip {
        validate_user_clip(clip, config.width, config.height)?;
    }
    Ok(target)
}

/// Translate `snapshot` into a validated [`DrawList`], binding any referenced
/// textures through the caller's persistent host [`GpuTextureAtlas`].
///
/// # Errors
///
/// Returns [`TranslateError`] if `config` violates `Play`-only scale rules,
/// specifies an invalid target or user clip rectangle, uses an unsupported
/// hardware continuation, or produces an invalid draw list.
pub fn translate_snapshot_with_atlas(
    snapshot: &Snapshot<'_>,
    config: TranslateConfig,
    atlas: &mut GpuTextureAtlas,
) -> Result<TranslatedFrame, TranslateError> {
    let target = validate_translate_config(config)?;

    // Release pins from any previous frame; all textures bound during this
    // translation stay pinned in `atlas` until the next `begin_frame` call.
    atlas.begin_frame();

    let global_clip = compute_global_clip(&snapshot.registers, config);
    let bg_depth = background_depth(&snapshot.registers);
    let bg = snapshot.background();
    let bg_can_use_clear = background_can_use_clear(&bg, &snapshot.registers);
    let clear_color = if bg_can_use_clear {
        argb_u32_to_rgba8(bg.vertices[2].areas[0].base, bg.material.tsp[0].use_alpha())
    } else {
        [0, 0, 0, 255]
    };

    let shadow_scale_intensity = if snapshot.registers.two_volumes() {
        256_u16
    } else {
        u16::try_from(bits(snapshot.registers.shadow_scale, 0, 8)).unwrap_or(255)
    };
    let offsets = SampleOffsets::from_half_offset(snapshot.registers.half_offset);
    let tsp_delta_f32 = f32::from_bits(offsets.tsp_delta.bits());
    let builder = DrawListBuilder::new(target)
        .clear_color(clear_color)
        .clear_depth(bg_depth)
        .shade_sample_delta([tsp_delta_f32, tsp_delta_f32])
        .edge_rule(EdgeRule::Inclusive)
        .clamp_range(
            argb_u32_to_rgba8_full(snapshot.registers.clamp_min),
            argb_u32_to_rgba8_full(snapshot.registers.clamp_max),
        )
        .shadow_scale_intensity(shadow_scale_intensity);

    let mut state = TranslatorState {
        snapshot,
        global_clip,
        bg,
        bg_can_use_clear,
        bg_depth,
        offsets,
        alpha_ref: snapshot.registers.alpha_reference.to_le_bytes()[0],
        visited_tiles: BTreeSet::new(),
        atlas,
        batcher: CommandBatcher::new(builder),
        stats: TranslateStats::default(),
        uses_fog_table: false,
    };

    let mut prev_tile: Option<(u32, u32)> = None;
    let mut prev_no_flush = false;

    for region in snapshot.regions() {
        let tile_coord = (region.control.tile_x(), region.control.tile_y());
        if (prev_no_flush || region.control.keep_z())
            && prev_tile.is_some_and(|prev| prev != tile_coord)
        {
            return Err(TranslateError::UnsupportedFeature(
                "cross-coordinate tile buffer continuation",
            ));
        }
        state.translate_region(region, prev_no_flush)?;
        prev_tile = Some(tile_coord);
        prev_no_flush = region.control.no_flush();
    }

    let fog_state = build_fog_state(snapshot, state.uses_fog_table);
    state.batcher.set_fog_state(fog_state);

    let mut counters = state.stats;
    let draw_list = state.batcher.finish(&mut counters)?;
    Ok(TranslatedFrame {
        draw_list,
        stats: counters,
    })
}

fn compute_global_clip(registers: &Registers, config: TranslateConfig) -> Option<Rect> {
    let fb_clip = if RttConfig::from_registers(registers).is_scaler_identity() {
        fb_clip_rect(registers, config.width, config.height)
    } else {
        Some(Rect {
            x: 0,
            y: 0,
            width: config.width,
            height: config.height,
        })
    };
    match (fb_clip, config.user_clip) {
        (Some(fb), Some(user)) => intersect_rect(fb, user),
        (Some(fb), None) => Some(fb),
        (None, _) => None,
    }
}

fn build_fog_state(snapshot: &Snapshot<'_>, uses_fog_table: bool) -> FogState {
    let fog_table = uses_fog_table.then(|| {
        let table: [u16; 128] = std::array::from_fn(|idx| {
            let [lo, hi, ..] = snapshot.fog_table[idx].to_le_bytes();
            u16::from_le_bytes([lo, hi])
        });
        Box::new(table)
    });
    FogState {
        table_color: argb_u32_to_rgba8_full(snapshot.registers.fog_table_colour),
        vertex_color: argb_u32_to_rgba8_full(snapshot.registers.fog_vertex_colour),
        density: snapshot.registers.fog_density,
        table: fog_table,
    }
}

/// Pixel sampling shifts derived from `HALF_OFFSET[1:0]`.
#[derive(Clone, Copy, Debug)]
struct SampleOffsets {
    isp_shift: f32,
    tsp_shift: f32,
    tsp_delta: Real,
}

impl SampleOffsets {
    const fn from_half_offset(half_offset: u32) -> Self {
        let isp_center = bit(half_offset, 0);
        let tsp_center = bit(half_offset, 1);
        let isp_shift = if isp_center { 0.0_f32 } else { 0.5_f32 };
        let tsp_shift = if tsp_center { 0.0_f32 } else { 0.5_f32 };
        let delta_bits = match (isp_center, tsp_center) {
            (true, false) => 0xBF00_0000_u32,   // -0.5_f32
            (false, true) => 0x3F00_0000_u32,   // +0.5_f32
            (true, true) | (false, false) => 0, //  0.0_f32
        };
        Self {
            isp_shift,
            tsp_shift,
            tsp_delta: Real::from_bits(delta_bits),
        }
    }
}

struct TranslatorState<'a> {
    snapshot: &'a Snapshot<'a>,
    global_clip: Option<Rect>,
    bg: Primitive,
    bg_can_use_clear: bool,
    bg_depth: f32,
    offsets: SampleOffsets,
    alpha_ref: u8,
    visited_tiles: BTreeSet<(u32, u32)>,
    atlas: &'a mut GpuTextureAtlas,
    batcher: CommandBatcher,
    stats: TranslateStats,
    uses_fog_table: bool,
}

impl TranslatorState<'_> {
    fn translate_region(
        &mut self,
        region: RegionEntry,
        prev_no_flush: bool,
    ) -> Result<(), TranslateError> {
        self.stats.regions_visited += 1;
        let tile_coord = (region.control.tile_x(), region.control.tile_y());
        let tile_rect = Rect {
            x: tile_coord.0 * TILE_PIXELS,
            y: tile_coord.1 * TILE_PIXELS,
            width: TILE_PIXELS,
            height: TILE_PIXELS,
        };
        let Some(effective_clip) = self
            .global_clip
            .and_then(|clip| intersect_rect(tile_rect, clip))
        else {
            self.stats.regions_clipped_out += 1;
            return Ok(());
        };

        self.batcher.flush(&mut self.stats)?;
        let first_command = self.batcher.command_count();

        let revisited = !self.visited_tiles.insert(tile_coord);
        let keep_z = region.control.keep_z();
        let keep_accumulators = prev_no_flush || keep_z;
        let flush = !region.control.no_flush();
        let pre_sorted = self.snapshot.pre_sorted(&region);
        let translucent_sort = if pre_sorted {
            TranslucentSortMode::SubmissionOrder
        } else {
            TranslucentSortMode::PerPixelAutoSort
        };
        let clear_background = !keep_z && self.bg_can_use_clear && !revisited;

        if !keep_z && (!self.bg_can_use_clear || revisited) {
            self.emit_background_quad(effective_clip)?;
        }
        self.emit_region_lists(region, effective_clip, pre_sorted, translucent_sort)?;

        self.batcher.flush(&mut self.stats)?;
        let command_count = self.batcher.command_count() - first_command;
        self.batcher.push_tile_pass(TilePassDesc {
            clip: effective_clip,
            keep_z,
            keep_accumulators,
            flush,
            clear_background,
            translucent_sort,
            first_command,
            command_count,
        });
        Ok(())
    }

    fn emit_region_lists(
        &mut self,
        region: RegionEntry,
        effective_clip: Rect,
        pre_sorted: bool,
        translucent_sort: TranslucentSortMode,
    ) -> Result<(), TranslateError> {
        // 1. Opaque list (lists[0]).
        self.emit_object_list(
            region.lists[0],
            DrawPassKind::Opaque,
            effective_clip,
            0,
            TranslucentSortMode::SubmissionOrder,
        )?;
        // 2. Punch-through list (lists[4]).
        self.emit_object_list(
            region.lists[4],
            DrawPassKind::PunchThrough,
            effective_clip,
            self.alpha_ref,
            TranslucentSortMode::SubmissionOrder,
        )?;
        // 3. Opaque modifier volumes (lists[1], affect opaque + punch-through).
        self.emit_modifier_volume_list(
            region.lists[1],
            ModifierVolumeTarget::Opaque,
            effective_clip,
        )?;
        // 4. Translucent list (lists[2]).
        if region.lists[2].address().is_some() {
            if pre_sorted {
                self.stats.translucent_presort_regions += 1;
            } else {
                self.stats.translucent_autosort_regions += 1;
            }
            self.emit_object_list(
                region.lists[2],
                DrawPassKind::Translucent,
                effective_clip,
                0,
                translucent_sort,
            )?;
        }
        // 5. Translucent modifier volumes (lists[3], auto-sort mode only).
        if pre_sorted {
            if region.lists[3].address().is_some() {
                self.stats.modifier_volume_lists_skipped += 1;
            }
        } else {
            self.emit_modifier_volume_list(
                region.lists[3],
                ModifierVolumeTarget::Translucent,
                effective_clip,
            )?;
        }
        Ok(())
    }

    fn emit_object_list(
        &mut self,
        list: ListPointer,
        pass: DrawPassKind,
        clip: Rect,
        alpha_ref: u8,
        translucent_sort: TranslucentSortMode,
    ) -> Result<(), TranslateError> {
        if list.address().is_none() {
            return Ok(());
        }
        for object in self.snapshot.objects(list) {
            for primitive in self.snapshot.primitives(object) {
                self.emit_primitive(&primitive, pass, clip, alpha_ref, translucent_sort)?;
            }
        }
        Ok(())
    }

    fn emit_primitive(
        &mut self,
        primitive: &Primitive,
        pass: DrawPassKind,
        clip: Rect,
        alpha_ref: u8,
        translucent_sort: TranslucentSortMode,
    ) -> Result<(), TranslateError> {
        let Some(area) = surviving_area(primitive, &self.snapshot.registers) else {
            self.stats.primitives_culled += 1;
            return Ok(());
        };
        let Some(first_three) = build_first_three_vertices(primitive, 0, self.offsets) else {
            self.stats.primitives_culled += 1;
            return Ok(());
        };
        let fourth = if primitive.quad {
            let Some(v3) = build_fourth_quad_vertex(primitive, 0, &first_three, self.offsets)
            else {
                self.stats.primitives_culled += 1;
                return Ok(());
            };
            Some(v3)
        } else {
            None
        };

        let isp = primitive.material.isp;
        let primary_mat = self.bind_area_material(primitive, 0);

        let allow_volumes = !(pass == DrawPassKind::Translucent
            && translucent_sort == TranslucentSortMode::SubmissionOrder);
        let two_vol = allow_volumes && primitive.shadow && self.snapshot.registers.two_volumes();
        let cheap_shadow =
            allow_volumes && primitive.shadow && !self.snapshot.registers.two_volumes();

        let inside_payload = if two_vol {
            let Some(payload) = self.build_inside_primitive_payload(primitive) else {
                self.stats.primitives_culled += 1;
                return Ok(());
            };
            Some(payload)
        } else {
            None
        };

        let (depth_compare, depth_write) = resolve_depth_state(pass, translucent_sort, isp);
        let key = BatchKey {
            pass,
            blend: primary_mat.blend,
            depth_compare,
            depth_write,
            cull: map_cull_mode(isp.cull_mode()),
            texture_id: primary_mat.texture_id,
            clip: Some(clip),
            alpha_ref: if pass == DrawPassKind::PunchThrough {
                alpha_ref
            } else {
                0
            },
            fog: primary_mat.fog,
            color_clamp: primary_mat.color_clamp,
            use_alpha: primary_mat.use_alpha,
            has_offset: primary_mat.has_offset,
            translucent_sort,
            modifier_op: ModifierVolumeOp::Normal,
            modifier_target: ModifierVolumeTarget::Opaque,
            cheap_shadow,
            inside_material: inside_payload.as_ref().map(|(mat, _, _)| *mat),
            is_quad_pairs: fourth.is_some(),
        };

        self.emit_geometry_triangles(
            key,
            primitive.odd,
            area,
            first_three,
            fourth,
            inside_payload.map(|(_, t, f)| (t, f)),
        )?;

        match pass {
            DrawPassKind::Opaque => self.stats.opaque_primitives += 1,
            DrawPassKind::PunchThrough => self.stats.punch_through_primitives += 1,
            DrawPassKind::Translucent => self.stats.translucent_primitives += 1,
            DrawPassKind::ModifierVolume => {}
        }
        Ok(())
    }

    fn build_inside_primitive_payload(
        &mut self,
        primitive: &Primitive,
    ) -> Option<(InsideMaterialKey, [Vertex3d; 3], Option<Vertex3d>)> {
        let in_three = build_first_three_vertices(primitive, 1, self.offsets)?;
        let in_fourth = if primitive.quad {
            Some(build_fourth_quad_vertex(
                primitive,
                1,
                &in_three,
                self.offsets,
            )?)
        } else {
            None
        };
        let mat = self.bind_area_material(primitive, 1);
        Some((mat, in_three, in_fourth))
    }

    fn bind_area_material(&mut self, primitive: &Primitive, area_idx: usize) -> InsideMaterialKey {
        let isp = primitive.material.isp;
        let tsp = primitive.material.tsp[area_idx];
        let tex = primitive.material.texture[area_idx];
        let fog = map_fog_mode(tsp.fog());
        if matches!(fog, FogMode3d::LookUpTable | FogMode3d::LookUpTable2) {
            self.uses_fog_table = true;
        }
        let texture_id = if isp.texture() {
            Some(
                self.atlas
                    .bind_texture(self.snapshot, isp, tsp, tex)
                    .texture_id,
            )
        } else {
            None
        };
        let has_offset =
            isp.texture() && isp.offset() && tex.pixel_format() != Pvr2PixelFormat::BumpMap;
        InsideMaterialKey {
            blend: map_blend_state(tsp),
            texture_id,
            fog,
            color_clamp: tsp.colour_clamp(),
            use_alpha: tsp.use_alpha(),
            has_offset,
        }
    }

    fn emit_geometry_triangles(
        &mut self,
        key: BatchKey,
        odd: bool,
        area: f64,
        first_three: [Vertex3d; 3],
        fourth: Option<Vertex3d>,
        inside_verts: Option<([Vertex3d; 3], Option<Vertex3d>)>,
    ) -> Result<(), Draw3dError> {
        let i0 = self.batcher.push_vertex(first_three[0])?;
        let i1 = self.batcher.push_vertex(first_three[1])?;
        let i2 = self.batcher.push_vertex(first_three[2])?;
        let tri1 = if odd { (i0, i2, i1) } else { (i0, i1, i2) };

        if let Some((in_three, in_fourth)) = inside_verts {
            let j0 = self.batcher.push_vertex(in_three[0])?;
            let j1 = self.batcher.push_vertex(in_three[1])?;
            let j2 = self.batcher.push_vertex(in_three[2])?;
            let in_tri1 = if odd { (j0, j2, j1) } else { (j0, j1, j2) };
            self.batcher
                .push_triangle_with_inside(key, tri1, in_tri1, &mut self.stats)?;

            if let (Some(v3), Some(in_v3)) = (fourth, in_fourth) {
                let i3 = self.batcher.push_vertex(v3)?;
                let j3 = self.batcher.push_vertex(in_v3)?;
                let tri2_area = screen_area(first_three[0], first_three[2], v3);
                let flip_second =
                    (odd && tri2_area * area > 0.0) || (!odd && tri2_area * area < 0.0);
                let (tri2, in_tri2) = if flip_second {
                    ((i0, i3, i2), (j0, j3, j2))
                } else {
                    ((i0, i2, i3), (j0, j2, j3))
                };
                self.batcher
                    .push_triangle_with_inside(key, tri2, in_tri2, &mut self.stats)?;
            }
        } else {
            self.batcher
                .push_triangle(key, tri1.0, tri1.1, tri1.2, &mut self.stats)?;
            if let Some(v3) = fourth {
                let i3 = self.batcher.push_vertex(v3)?;
                let tri2_area = screen_area(first_three[0], first_three[2], v3);
                let flip_second =
                    (odd && tri2_area * area > 0.0) || (!odd && tri2_area * area < 0.0);
                if flip_second {
                    self.batcher
                        .push_triangle(key, i0, i3, i2, &mut self.stats)?;
                } else {
                    self.batcher
                        .push_triangle(key, i0, i2, i3, &mut self.stats)?;
                }
            }
        }
        Ok(())
    }

    fn emit_modifier_volume_list(
        &mut self,
        list: ListPointer,
        target: ModifierVolumeTarget,
        clip: Rect,
    ) -> Result<(), TranslateError> {
        if list.address().is_none() {
            return Ok(());
        }
        for object in self.snapshot.objects(list) {
            for primitive in self.snapshot.primitives(object) {
                self.emit_modifier_primitive(&primitive, target, clip)?;
            }
        }
        Ok(())
    }

    fn emit_modifier_primitive(
        &mut self,
        primitive: &Primitive,
        target: ModifierVolumeTarget,
        clip: Rect,
    ) -> Result<(), TranslateError> {
        let isp = primitive.material.isp;
        let vol_op = match isp.volume_instruction() {
            VolumeInstruction::Normal | VolumeInstruction::Reserved => ModifierVolumeOp::Normal,
            VolumeInstruction::InsideLast => ModifierVolumeOp::IncludeLast,
            VolumeInstruction::OutsideLast => ModifierVolumeOp::ExcludeLast,
        };
        let is_closing = vol_op != ModifierVolumeOp::Normal;

        let surviving = surviving_area(primitive, &self.snapshot.registers)
            .and_then(|area| build_modifier_vertices(primitive, self.offsets).map(|v| (area, v)));

        if let Some((area, (first_three, fourth))) = surviving {
            if is_closing {
                self.batcher.flush(&mut self.stats)?;
            }
            let key = BatchKey {
                pass: DrawPassKind::ModifierVolume,
                blend: BlendState::REPLACE,
                depth_compare: DepthCompare::GreaterOrEqual,
                depth_write: false,
                cull: map_cull_mode(isp.cull_mode()),
                texture_id: None,
                clip: Some(clip),
                alpha_ref: 0,
                fog: FogMode3d::NoFog,
                color_clamp: false,
                use_alpha: false,
                has_offset: false,
                translucent_sort: TranslucentSortMode::SubmissionOrder,
                modifier_op: vol_op,
                modifier_target: target,
                cheap_shadow: false,
                inside_material: None,
                is_quad_pairs: fourth.is_some(),
            };
            self.emit_geometry_triangles(key, primitive.odd, area, first_three, fourth, None)?;
            if is_closing {
                self.batcher.flush(&mut self.stats)?;
            }
            match target {
                ModifierVolumeTarget::Opaque => self.stats.opaque_modifier_primitives += 1,
                ModifierVolumeTarget::Translucent => {
                    self.stats.translucent_modifier_primitives += 1;
                }
            }
        } else {
            self.stats.primitives_culled += 1;
            if is_closing {
                // Closing volume instruction must still commit parity even when culled.
                self.batcher.flush(&mut self.stats)?;
                let dummy =
                    self.batcher
                        .push_vertex(Vertex3d::colored(0.0, 0.0, 0.0, [0, 0, 0, 0]))?;
                let key = BatchKey {
                    pass: DrawPassKind::ModifierVolume,
                    blend: BlendState::REPLACE,
                    depth_compare: DepthCompare::GreaterOrEqual,
                    depth_write: false,
                    cull: CullMode::None,
                    texture_id: None,
                    clip: Some(clip),
                    alpha_ref: 0,
                    fog: FogMode3d::NoFog,
                    color_clamp: false,
                    use_alpha: false,
                    has_offset: false,
                    translucent_sort: TranslucentSortMode::SubmissionOrder,
                    modifier_op: vol_op,
                    modifier_target: target,
                    cheap_shadow: false,
                    inside_material: None,
                    is_quad_pairs: false,
                };
                self.batcher
                    .push_triangle(key, dummy, dummy, dummy, &mut self.stats)?;
                self.batcher.flush(&mut self.stats)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::cast_precision_loss)]
    fn emit_background_quad(&mut self, clip: Rect) -> Result<(), Draw3dError> {
        let bg = self.bg;
        let isp = bg.material.isp;
        let tsp0 = bg.material.tsp[0];
        let tex0 = bg.material.texture[0];
        let fog0 = map_fog_mode(tsp0.fog());
        if matches!(fog0, FogMode3d::LookUpTable | FogMode3d::LookUpTable2) {
            self.uses_fog_table = true;
        }
        let texture_id0 = if isp.texture() {
            Some(
                self.atlas
                    .bind_texture(self.snapshot, isp, tsp0, tex0)
                    .texture_id,
            )
        } else {
            None
        };
        let has_offset0 =
            isp.texture() && isp.offset() && tex0.pixel_format() != Pvr2PixelFormat::BumpMap;

        let x0 = clip.x as f32;
        let y0 = clip.y as f32;
        let x1 = clip.x.saturating_add(clip.width) as f32;
        let y1 = clip.y.saturating_add(clip.height) as f32;
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let verts0 = corners.map(|(px, py)| {
            evaluate_background_vertex(&bg, 0, px, py, self.bg_depth, self.offsets.tsp_shift)
        });

        let two_vol = bg.shadow && self.snapshot.registers.two_volumes();
        let cheap_shadow = bg.shadow && !self.snapshot.registers.two_volumes();
        let inside_info = if two_vol {
            let mat = self.bind_area_material(&bg, 1);
            let verts1 = corners.map(|(px, py)| {
                evaluate_background_vertex(&bg, 1, px, py, self.bg_depth, self.offsets.tsp_shift)
            });
            Some((mat, verts1))
        } else {
            None
        };

        let key = BatchKey {
            pass: DrawPassKind::Opaque,
            blend: map_blend_state(tsp0),
            depth_compare: DepthCompare::Always,
            depth_write: true,
            cull: CullMode::None,
            texture_id: texture_id0,
            clip: Some(clip),
            alpha_ref: 0,
            fog: fog0,
            color_clamp: tsp0.colour_clamp(),
            use_alpha: tsp0.use_alpha(),
            has_offset: has_offset0,
            translucent_sort: TranslucentSortMode::SubmissionOrder,
            modifier_op: ModifierVolumeOp::Normal,
            modifier_target: ModifierVolumeTarget::Opaque,
            cheap_shadow,
            inside_material: inside_info.as_ref().map(|(mat, _)| *mat),
            is_quad_pairs: true,
        };

        let i0 = self.batcher.push_vertex(verts0[0])?;
        let i1 = self.batcher.push_vertex(verts0[1])?;
        let i2 = self.batcher.push_vertex(verts0[2])?;
        let i3 = self.batcher.push_vertex(verts0[3])?;
        if let Some((_, verts1)) = inside_info {
            let j0 = self.batcher.push_vertex(verts1[0])?;
            let j1 = self.batcher.push_vertex(verts1[1])?;
            let j2 = self.batcher.push_vertex(verts1[2])?;
            let j3 = self.batcher.push_vertex(verts1[3])?;
            self.batcher.push_triangle_with_inside(
                key,
                (i0, i1, i2),
                (j0, j1, j2),
                &mut self.stats,
            )?;
            self.batcher.push_triangle_with_inside(
                key,
                (i0, i2, i3),
                (j0, j2, j3),
                &mut self.stats,
            )?;
        } else {
            self.batcher
                .push_triangle(key, i0, i1, i2, &mut self.stats)?;
            self.batcher
                .push_triangle(key, i0, i2, i3, &mut self.stats)?;
        }
        self.stats.background_draws += 1;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct InsideMaterialKey {
    blend: BlendState,
    texture_id: Option<u64>,
    fog: FogMode3d,
    color_clamp: bool,
    use_alpha: bool,
    has_offset: bool,
}

#[allow(clippy::struct_excessive_bools)] // Mirrors DrawCommand batching state.
#[derive(Clone, Copy, PartialEq, Eq)]
struct BatchKey {
    pass: DrawPassKind,
    blend: BlendState,
    depth_compare: DepthCompare,
    depth_write: bool,
    cull: CullMode,
    texture_id: Option<u64>,
    clip: Option<Rect>,
    alpha_ref: u8,
    fog: FogMode3d,
    color_clamp: bool,
    use_alpha: bool,
    has_offset: bool,
    translucent_sort: TranslucentSortMode,
    modifier_op: ModifierVolumeOp,
    modifier_target: ModifierVolumeTarget,
    cheap_shadow: bool,
    inside_material: Option<InsideMaterialKey>,
    is_quad_pairs: bool,
}

struct ActiveBatch {
    key: BatchKey,
    first_index: u32,
    inside_first_index: Option<u32>,
    index_count: u32,
}

struct CommandBatcher {
    builder: DrawListBuilder,
    active: Option<ActiveBatch>,
}

impl CommandBatcher {
    const fn new(builder: DrawListBuilder) -> Self {
        Self {
            builder,
            active: None,
        }
    }

    fn command_count(&self) -> u32 {
        self.builder.command_count()
    }

    fn set_fog_state(&mut self, fog: FogState) {
        self.builder.set_fog_state(fog);
    }

    fn push_tile_pass(&mut self, tile_pass: TilePassDesc) {
        self.builder.push_tile_pass(tile_pass);
    }

    fn push_vertex(&mut self, vertex: Vertex3d) -> Result<u32, Draw3dError> {
        self.builder.push_vertex(vertex)
    }

    fn push_triangle(
        &mut self,
        key: BatchKey,
        a: u32,
        b: u32,
        c: u32,
        stats: &mut TranslateStats,
    ) -> Result<(), Draw3dError> {
        let first = self.builder.push_triangle(a, b, c)?;
        stats.triangles_emitted += 1;
        if let Some(active) = &mut self.active {
            if active.key == key
                && active.inside_first_index.is_none()
                && active.first_index.checked_add(active.index_count) == Some(first)
            {
                active.index_count += 3;
                return Ok(());
            }
            self.flush(stats)?;
        }
        self.active = Some(ActiveBatch {
            key,
            first_index: first,
            inside_first_index: None,
            index_count: 3,
        });
        Ok(())
    }

    fn push_triangle_with_inside(
        &mut self,
        key: BatchKey,
        primary: (u32, u32, u32),
        inside: (u32, u32, u32),
        stats: &mut TranslateStats,
    ) -> Result<(), Draw3dError> {
        let first = self
            .builder
            .push_triangle(primary.0, primary.1, primary.2)?;
        let inside_first = self
            .builder
            .push_inside_triangle(inside.0, inside.1, inside.2)?;
        stats.triangles_emitted += 1;
        if let Some(active) = &mut self.active {
            if active.key == key
                && active.first_index.checked_add(active.index_count) == Some(first)
                && active
                    .inside_first_index
                    .and_then(|base| base.checked_add(active.index_count))
                    == Some(inside_first)
            {
                active.index_count += 3;
                return Ok(());
            }
            self.flush(stats)?;
        }
        self.active = Some(ActiveBatch {
            key,
            first_index: first,
            inside_first_index: Some(inside_first),
            index_count: 3,
        });
        Ok(())
    }

    fn flush(&mut self, stats: &mut TranslateStats) -> Result<(), Draw3dError> {
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        let key = active.key;
        let modifier_effect = match (key.inside_material, active.inside_first_index) {
            (Some(mat), Some(inside_first)) => {
                let variant_idx = self.builder.push_inside_variant(InsideShadeSpec {
                    first_index: inside_first,
                    blend: mat.blend,
                    texture_id: mat.texture_id,
                    fog: mat.fog,
                    color_clamp: mat.color_clamp,
                    use_alpha: mat.use_alpha,
                    has_offset: mat.has_offset,
                })?;
                ModifierEffect::TwoVolume(variant_idx)
            }
            _ if key.cheap_shadow => ModifierEffect::CheapShadow,
            _ => ModifierEffect::None,
        };
        self.builder.push_command(DrawCommand {
            pass: key.pass,
            blend: key.blend,
            depth_compare: key.depth_compare,
            depth_write: key.depth_write,
            cull: key.cull,
            first_index: active.first_index,
            index_count: active.index_count,
            texture_id: key.texture_id,
            clip: key.clip,
            alpha_ref: key.alpha_ref,
            fog: key.fog,
            color_clamp: key.color_clamp,
            use_alpha: key.use_alpha,
            has_offset: key.has_offset,
            translucent_sort: key.translucent_sort,
            modifier_op: key.modifier_op,
            modifier_target: key.modifier_target,
            modifier_effect,
            is_quad_pairs: key.is_quad_pairs,
        });
        stats.commands_emitted += 1;
        if key.texture_id.is_some()
            || key
                .inside_material
                .is_some_and(|mat| mat.texture_id.is_some())
        {
            stats.textured_commands += 1;
        }
        Ok(())
    }

    fn finish(mut self, stats: &mut TranslateStats) -> Result<DrawList, Draw3dError> {
        self.flush(stats)?;
        self.builder.build()
    }
}

fn evaluate_background_vertex(
    bg: &Primitive,
    area_idx: usize,
    screen_x: f32,
    screen_y: f32,
    bg_depth: f32,
    tsp_shift: f32,
) -> Vertex3d {
    let isp = bg.material.isp;
    let tsp = bg.material.tsp[area_idx];
    let textured = isp.texture();
    let use_alpha = tsp.use_alpha();
    let has_offset = textured && isp.offset();
    let flat_base = argb_u32_to_rgba8(bg.vertices[2].areas[area_idx].base, use_alpha);
    let flat_offset = if has_offset {
        argb_u32_to_rgba8(bg.vertices[2].areas[area_idx].offset, true)
    } else {
        [0, 0, 0, 0]
    };

    let sample_pt = [
        Real::from_bits((screen_x - tsp_shift).to_bits()),
        Real::from_bits((screen_y - tsp_shift).to_bits()),
    ];

    let [a, b, c] = first_three_corners(bg);
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    let valid_plane = area.abs() > Real::ZERO && !area.is_nan();
    if !valid_plane {
        return Vertex3d {
            position: [screen_x, screen_y, bg_depth],
            uv: [0.0, 0.0],
            base_color: flat_base,
            offset_color: flat_offset,
        };
    }

    let depths = [
        bg.vertices[0].position[2],
        bg.vertices[1].position[2],
        bg.vertices[2].position[2],
    ];
    let depth_plane = Plane::through([a, b, c], depths);
    let eval_z = depth_plane.at(sample_pt[0], sample_pt[1]);

    let base_color = if isp.gouraud() {
        let colours = [
            argb_u32_to_rgba8(bg.vertices[0].areas[area_idx].base, use_alpha),
            argb_u32_to_rgba8(bg.vertices[1].areas[area_idx].base, use_alpha),
            argb_u32_to_rgba8(bg.vertices[2].areas[area_idx].base, use_alpha),
        ];
        eval_plane_rgba([a, b, c], depths, colours, sample_pt, eval_z)
    } else {
        flat_base
    };

    let offset_color = if has_offset && isp.gouraud() {
        let colours = [
            argb_u32_to_rgba8(bg.vertices[0].areas[area_idx].offset, true),
            argb_u32_to_rgba8(bg.vertices[1].areas[area_idx].offset, true),
            argb_u32_to_rgba8(bg.vertices[2].areas[area_idx].offset, true),
        ];
        eval_plane_rgba([a, b, c], depths, colours, sample_pt, eval_z)
    } else {
        flat_offset
    };

    let uv = if textured {
        let uvs = [
            bg.vertices[0].areas[area_idx].uv,
            bg.vertices[1].areas[area_idx].uv,
            bg.vertices[2].areas[area_idx].uv,
        ];
        eval_plane_uv([a, b, c], depths, uvs, sample_pt, eval_z)
    } else {
        [0.0, 0.0]
    };

    Vertex3d {
        position: [screen_x, screen_y, bg_depth],
        uv,
        base_color,
        offset_color,
    }
}

fn surviving_area(primitive: &Primitive, registers: &Registers) -> Option<f64> {
    let [a, b, c] = first_three_corners(primitive);
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    let size = area.abs();
    let cull_val = Real::from_bits(registers.cull);
    let turned = if primitive.odd { -area } else { area };
    let culled = match primitive.material.isp.cull_mode() {
        Pvr2CullMode::None => false,
        Pvr2CullMode::Small => size < cull_val,
        Pvr2CullMode::Negative => size < cull_val || turned < Real::ZERO,
        Pvr2CullMode::Positive => size < cull_val || turned > Real::ZERO,
    };
    if culled
        || !matches!(
            size.partial_cmp(&Real::ZERO),
            Some(core::cmp::Ordering::Greater)
        )
    {
        return None;
    }
    let area_f64 = f64::from(f32::from_bits(area.bits()));
    if area_f64.is_finite() && area_f64 != 0.0 {
        Some(area_f64)
    } else {
        None
    }
}

fn build_modifier_vertices(
    primitive: &Primitive,
    offsets: SampleOffsets,
) -> Option<([Vertex3d; 3], Option<Vertex3d>)> {
    let mut out = [Vertex3d::colored(0.0, 0.0, 0.0, [0, 0, 0, 0]); 3];
    for (vertex, slot) in primitive.vertices[..3].iter().copied().zip(&mut out) {
        let pos_x = real_coord_f32(vertex.position[0]) + offsets.isp_shift;
        let pos_y = real_coord_f32(vertex.position[1]) + offsets.isp_shift;
        let pos_z = f32::from_bits(vertex.position[2].bits());
        if !(pos_x.is_finite() && pos_y.is_finite() && pos_z.is_finite()) {
            return None;
        }
        *slot = Vertex3d::colored(pos_x, pos_y, pos_z, [0, 0, 0, 0]);
    }
    let fourth = if primitive.quad {
        let corners = first_three_corners(primitive);
        let d_real = [
            nan_to_zero_real(primitive.vertices[3].position[0]),
            nan_to_zero_real(primitive.vertices[3].position[1]),
        ];
        let pos_x = f32::from_bits(d_real[0].bits()) + offsets.isp_shift;
        let pos_y = f32::from_bits(d_real[1].bits()) + offsets.isp_shift;
        let depths = [
            primitive.vertices[0].position[2],
            primitive.vertices[1].position[2],
            primitive.vertices[2].position[2],
        ];
        let z_real = Plane::through(corners, depths).at(d_real[0], d_real[1]);
        let pos_z = f32::from_bits(z_real.bits());
        if !(pos_x.is_finite() && pos_y.is_finite() && pos_z.is_finite()) {
            return None;
        }
        Some(Vertex3d::colored(pos_x, pos_y, pos_z, [0, 0, 0, 0]))
    } else {
        None
    };
    Some((out, fourth))
}

fn build_first_three_vertices(
    primitive: &Primitive,
    area_idx: usize,
    offsets: SampleOffsets,
) -> Option<[Vertex3d; 3]> {
    let isp = primitive.material.isp;
    let tsp = primitive.material.tsp[area_idx];
    let textured = isp.texture();
    let has_offset = textured && isp.offset();
    let gouraud = isp.gouraud();
    let use_alpha = tsp.use_alpha();

    let mut out = [Vertex3d::colored(0.0, 0.0, 0.0, [0, 0, 0, 255]); 3];
    for (vertex, slot) in primitive.vertices[..3].iter().copied().zip(&mut out) {
        let pos_x = real_coord_f32(vertex.position[0]) + offsets.isp_shift;
        let pos_y = real_coord_f32(vertex.position[1]) + offsets.isp_shift;
        let pos_z = f32::from_bits(vertex.position[2].bits());
        if !(pos_x.is_finite() && pos_y.is_finite() && pos_z.is_finite()) {
            return None;
        }
        let color_src = if gouraud {
            vertex.areas[area_idx]
        } else {
            primitive.vertices[2].areas[area_idx]
        };
        let base_color = argb_u32_to_rgba8(color_src.base, use_alpha);
        let offset_color = if has_offset {
            argb_u32_to_rgba8(color_src.offset, true)
        } else {
            [0, 0, 0, 0]
        };
        let uv = if textured {
            [
                real_finite_or_zero(vertex.areas[area_idx].uv[0]),
                real_finite_or_zero(vertex.areas[area_idx].uv[1]),
            ]
        } else {
            [0.0, 0.0]
        };
        *slot = Vertex3d {
            position: [pos_x, pos_y, pos_z],
            uv,
            base_color,
            offset_color,
        };
    }

    if offsets.tsp_delta != Real::ZERO && (gouraud || textured) {
        apply_tsp_sample_delta(primitive, area_idx, offsets.tsp_delta, &mut out);
    }
    Some(out)
}

fn apply_tsp_sample_delta(
    primitive: &Primitive,
    area_idx: usize,
    delta: Real,
    out: &mut [Vertex3d; 3],
) {
    let isp = primitive.material.isp;
    let textured = isp.texture();
    let has_offset = textured && isp.offset();
    let gouraud = isp.gouraud();
    let corners = first_three_corners(primitive);
    let depths = [
        primitive.vertices[0].position[2],
        primitive.vertices[1].position[2],
        primitive.vertices[2].position[2],
    ];
    let depth_plane = Plane::through(corners, depths);
    let raw_base = [out[0].base_color, out[1].base_color, out[2].base_color];
    let raw_offset = [
        out[0].offset_color,
        out[1].offset_color,
        out[2].offset_color,
    ];
    let raw_uvs = [
        primitive.vertices[0].areas[area_idx].uv,
        primitive.vertices[1].areas[area_idx].uv,
        primitive.vertices[2].areas[area_idx].uv,
    ];

    for (corner, slot) in corners.into_iter().zip(out.iter_mut()) {
        let shifted = [corner[0] + delta, corner[1] + delta];
        let eval_z = depth_plane.at(shifted[0], shifted[1]);
        if gouraud {
            slot.base_color = eval_plane_rgba(corners, depths, raw_base, shifted, eval_z);
        }
        if has_offset && gouraud {
            slot.offset_color = eval_plane_rgba(corners, depths, raw_offset, shifted, eval_z);
        }
        if textured {
            slot.uv = eval_plane_uv(corners, depths, raw_uvs, shifted, eval_z);
        }
    }
}

fn build_fourth_quad_vertex(
    primitive: &Primitive,
    area_idx: usize,
    first_three: &[Vertex3d; 3],
    offsets: SampleOffsets,
) -> Option<Vertex3d> {
    let isp = primitive.material.isp;
    let tsp = primitive.material.tsp[area_idx];
    let textured = isp.texture();
    let has_offset = textured && isp.offset();
    let gouraud = isp.gouraud();
    let use_alpha = tsp.use_alpha();

    let corners = first_three_corners(primitive);
    let d_real = [
        nan_to_zero_real(primitive.vertices[3].position[0]),
        nan_to_zero_real(primitive.vertices[3].position[1]),
    ];
    let pos_x = f32::from_bits(d_real[0].bits()) + offsets.isp_shift;
    let pos_y = f32::from_bits(d_real[1].bits()) + offsets.isp_shift;
    if !(pos_x.is_finite() && pos_y.is_finite()) {
        return None;
    }

    let depths = [
        primitive.vertices[0].position[2],
        primitive.vertices[1].position[2],
        primitive.vertices[2].position[2],
    ];
    let depth_plane = Plane::through(corners, depths);
    let z_real = depth_plane.at(d_real[0], d_real[1]);
    let pos_z = f32::from_bits(z_real.bits());
    if !pos_z.is_finite() {
        return None;
    }

    let d_tsp = [d_real[0] + offsets.tsp_delta, d_real[1] + offsets.tsp_delta];
    let z_tsp = if offsets.tsp_delta == Real::ZERO {
        z_real
    } else {
        depth_plane.at(d_tsp[0], d_tsp[1])
    };

    let base_color = if gouraud {
        let raw_base = [
            argb_u32_to_rgba8(primitive.vertices[0].areas[area_idx].base, use_alpha),
            argb_u32_to_rgba8(primitive.vertices[1].areas[area_idx].base, use_alpha),
            argb_u32_to_rgba8(primitive.vertices[2].areas[area_idx].base, use_alpha),
        ];
        eval_plane_rgba(corners, depths, raw_base, d_tsp, z_tsp)
    } else {
        first_three[2].base_color
    };

    let offset_color = if has_offset && gouraud {
        let raw_offset = [
            argb_u32_to_rgba8(primitive.vertices[0].areas[area_idx].offset, true),
            argb_u32_to_rgba8(primitive.vertices[1].areas[area_idx].offset, true),
            argb_u32_to_rgba8(primitive.vertices[2].areas[area_idx].offset, true),
        ];
        eval_plane_rgba(corners, depths, raw_offset, d_tsp, z_tsp)
    } else if has_offset {
        first_three[2].offset_color
    } else {
        [0, 0, 0, 0]
    };

    let uv = if textured {
        let uvs = [
            primitive.vertices[0].areas[area_idx].uv,
            primitive.vertices[1].areas[area_idx].uv,
            primitive.vertices[2].areas[area_idx].uv,
        ];
        eval_plane_uv(corners, depths, uvs, d_tsp, z_tsp)
    } else {
        [0.0, 0.0]
    };

    Some(Vertex3d {
        position: [pos_x, pos_y, pos_z],
        uv,
        base_color,
        offset_color,
    })
}

fn eval_plane_rgba(
    corners: [[Real; 2]; 3],
    depths: [Real; 3],
    colors: [[u8; 4]; 3],
    point: [Real; 2],
    eval_z: Real,
) -> [u8; 4] {
    let use_perspective = eval_z != Real::ZERO && !eval_z.is_nan();
    std::array::from_fn(|ch| {
        let value = if use_perspective {
            let plane = Plane::through(
                corners,
                [
                    Real::from_whole(u32::from(colors[0][ch])) * depths[0],
                    Real::from_whole(u32::from(colors[1][ch])) * depths[1],
                    Real::from_whole(u32::from(colors[2][ch])) * depths[2],
                ],
            );
            plane.at(point[0], point[1]) / eval_z
        } else {
            let plane = Plane::through(
                corners,
                [
                    Real::from_whole(u32::from(colors[0][ch])),
                    Real::from_whole(u32::from(colors[1][ch])),
                    Real::from_whole(u32::from(colors[2][ch])),
                ],
            );
            plane.at(point[0], point[1])
        };
        if value.is_nan() || value <= Real::ZERO {
            0
        } else {
            let clamped = (value + Real::HALF).whole().min(0xFF);
            u8::try_from(clamped).unwrap_or(0xFF)
        }
    })
}

fn eval_plane_uv(
    corners: [[Real; 2]; 3],
    depths: [Real; 3],
    uvs: [[Real; 2]; 3],
    point: [Real; 2],
    eval_z: Real,
) -> [f32; 2] {
    let use_perspective = eval_z != Real::ZERO && !eval_z.is_nan();
    std::array::from_fn(|axis| {
        let val = if use_perspective {
            let plane = Plane::through(
                corners,
                [
                    uvs[0][axis] * depths[0],
                    uvs[1][axis] * depths[1],
                    uvs[2][axis] * depths[2],
                ],
            );
            plane.at(point[0], point[1]) / eval_z
        } else {
            let plane = Plane::through(corners, [uvs[0][axis], uvs[1][axis], uvs[2][axis]]);
            plane.at(point[0], point[1])
        };
        real_finite_or_zero(val)
    })
}

fn first_three_corners(primitive: &Primitive) -> [[Real; 2]; 3] {
    [
        [
            nan_to_zero_real(primitive.vertices[0].position[0]),
            nan_to_zero_real(primitive.vertices[0].position[1]),
        ],
        [
            nan_to_zero_real(primitive.vertices[1].position[0]),
            nan_to_zero_real(primitive.vertices[1].position[1]),
        ],
        [
            nan_to_zero_real(primitive.vertices[2].position[0]),
            nan_to_zero_real(primitive.vertices[2].position[1]),
        ],
    ]
}

fn screen_area(a: Vertex3d, b: Vertex3d, c: Vertex3d) -> f64 {
    let dx1 = f64::from(b.position[0]) - f64::from(a.position[0]);
    let dy1 = f64::from(b.position[1]) - f64::from(a.position[1]);
    let dx2 = f64::from(c.position[0]) - f64::from(a.position[0]);
    let dy2 = f64::from(c.position[1]) - f64::from(a.position[1]);
    dx1 * dy2 - dy1 * dx2
}

const fn nan_to_zero_real(value: Real) -> Real {
    if value.is_nan() { Real::ZERO } else { value }
}

const fn real_coord_f32(value: Real) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        f32::from_bits(value.bits())
    }
}

fn real_finite_or_zero(value: Real) -> f32 {
    let f = f32::from_bits(value.bits());
    if f.is_finite() { f } else { 0.0 }
}

fn background_depth(registers: &Registers) -> f32 {
    let raw = f32::from_bits(registers.background_depth & !0xF);
    if raw.is_finite() { raw } else { 0.0 }
}

fn background_can_use_clear(bg: &Primitive, registers: &Registers) -> bool {
    let isp = bg.material.isp;
    let tsp = bg.material.tsp[0];
    let plain_replace = tsp.src_factor() == Pvr2BlendFactor::One
        && tsp.dst_factor() == Pvr2BlendFactor::Zero
        && !tsp.src_select()
        && !tsp.dst_select();
    let no_active_clamp =
        !tsp.colour_clamp() || (registers.clamp_min == 0 && registers.clamp_max == 0xFFFF_FFFF);
    !isp.texture()
        && !isp.gouraud()
        && !bg.shadow
        && plain_replace
        && tsp.fog() == Pvr2FogMode::NoFog
        && no_active_clamp
}

const fn argb_u32_to_rgba8(word: u32, use_alpha: bool) -> [u8; 4] {
    let [a, r, g, b] = word.to_be_bytes();
    [r, g, b, if use_alpha { a } else { 0xFF }]
}

const fn argb_u32_to_rgba8_full(word: u32) -> [u8; 4] {
    let [a, r, g, b] = word.to_be_bytes();
    [r, g, b, a]
}

const fn resolve_depth_state(
    pass: DrawPassKind,
    translucent_sort: TranslucentSortMode,
    isp: top_pvr2_format::param::IspTspWord,
) -> (DepthCompare, bool) {
    match pass {
        DrawPassKind::PunchThrough => (DepthCompare::GreaterOrEqual, true),
        DrawPassKind::Translucent
            if matches!(translucent_sort, TranslucentSortMode::PerPixelAutoSort) =>
        {
            (DepthCompare::GreaterOrEqual, false)
        }
        _ => (
            map_depth_compare(isp.depth_compare()),
            !isp.z_write_disable(),
        ),
    }
}

const fn map_depth_compare(compare: Pvr2DepthCompare) -> DepthCompare {
    match compare {
        Pvr2DepthCompare::Never => DepthCompare::Never,
        Pvr2DepthCompare::Less => DepthCompare::Less,
        Pvr2DepthCompare::Equal => DepthCompare::Equal,
        Pvr2DepthCompare::LessOrEqual => DepthCompare::LessOrEqual,
        Pvr2DepthCompare::Greater => DepthCompare::Greater,
        Pvr2DepthCompare::NotEqual => DepthCompare::NotEqual,
        Pvr2DepthCompare::GreaterOrEqual => DepthCompare::GreaterOrEqual,
        Pvr2DepthCompare::Always => DepthCompare::Always,
    }
}

const fn map_cull_mode(mode: Pvr2CullMode) -> CullMode {
    match mode {
        Pvr2CullMode::None | Pvr2CullMode::Small => CullMode::None,
        Pvr2CullMode::Negative => CullMode::Back,
        Pvr2CullMode::Positive => CullMode::Front,
    }
}

const fn map_src_blend_factor(factor: Pvr2BlendFactor) -> BlendFactor {
    match factor {
        Pvr2BlendFactor::Zero => BlendFactor::Zero,
        Pvr2BlendFactor::One => BlendFactor::One,
        Pvr2BlendFactor::OtherColour => BlendFactor::DstColor,
        Pvr2BlendFactor::InverseOtherColour => BlendFactor::OneMinusDstColor,
        Pvr2BlendFactor::SrcAlpha => BlendFactor::SrcAlpha,
        Pvr2BlendFactor::InverseSrcAlpha => BlendFactor::OneMinusSrcAlpha,
        Pvr2BlendFactor::DstAlpha => BlendFactor::DstAlpha,
        Pvr2BlendFactor::InverseDstAlpha => BlendFactor::OneMinusDstAlpha,
    }
}

const fn map_dst_blend_factor(factor: Pvr2BlendFactor) -> BlendFactor {
    match factor {
        Pvr2BlendFactor::Zero => BlendFactor::Zero,
        Pvr2BlendFactor::One => BlendFactor::One,
        Pvr2BlendFactor::OtherColour => BlendFactor::SrcColor,
        Pvr2BlendFactor::InverseOtherColour => BlendFactor::OneMinusSrcColor,
        Pvr2BlendFactor::SrcAlpha => BlendFactor::SrcAlpha,
        Pvr2BlendFactor::InverseSrcAlpha => BlendFactor::OneMinusSrcAlpha,
        Pvr2BlendFactor::DstAlpha => BlendFactor::DstAlpha,
        Pvr2BlendFactor::InverseDstAlpha => BlendFactor::OneMinusDstAlpha,
    }
}

const fn map_blend_state(tsp: TspWord) -> BlendState {
    let src_factor = map_src_blend_factor(tsp.src_factor());
    let dst_factor = map_dst_blend_factor(tsp.dst_factor());
    let src_select_secondary = tsp.src_select();
    let dst_select_secondary = tsp.dst_select();
    let is_plain_replace = matches!(src_factor, BlendFactor::One)
        && matches!(dst_factor, BlendFactor::Zero)
        && !src_select_secondary
        && !dst_select_secondary;
    BlendState {
        enabled: !is_plain_replace,
        src_factor,
        dst_factor,
        src_select_secondary,
        dst_select_secondary,
    }
}

const fn map_fog_mode(mode: Pvr2FogMode) -> FogMode3d {
    match mode {
        Pvr2FogMode::NoFog => FogMode3d::NoFog,
        Pvr2FogMode::LookUpTable => FogMode3d::LookUpTable,
        Pvr2FogMode::PerVertex => FogMode3d::PerVertex,
        Pvr2FogMode::LookUpTable2 => FogMode3d::LookUpTable2,
    }
}

fn validate_user_clip(clip: Rect, width: u32, height: u32) -> Result<(), TranslateError> {
    let valid = clip.width > 0
        && clip.height > 0
        && clip.x.checked_add(clip.width).is_some_and(|r| r <= width)
        && clip.y.checked_add(clip.height).is_some_and(|b| b <= height);
    if valid {
        Ok(())
    } else {
        Err(TranslateError::InvalidUserClip {
            clip,
            width,
            height,
        })
    }
}

fn fb_clip_rect(registers: &Registers, target_width: u32, target_height: u32) -> Option<Rect> {
    let min_x = bits(registers.clip_x, 0, 11);
    let max_x = bits(registers.clip_x, 16, 11);
    let min_y = bits(registers.clip_y, 0, 10);
    let max_y = bits(registers.clip_y, 16, 10);
    if min_x > max_x || min_y > max_y || min_x >= target_width || min_y >= target_height {
        return None;
    }
    let end_x = max_x.saturating_add(1).min(target_width);
    let end_y = max_y.saturating_add(1).min(target_height);
    if end_x <= min_x || end_y <= min_y {
        return None;
    }
    Some(Rect {
        x: min_x,
        y: min_y,
        width: end_x - min_x,
        height: end_y - min_y,
    })
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.x.saturating_add(a.width).min(b.x.saturating_add(b.width));
    let y1 =
        a.y.saturating_add(a.height)
            .min(b.y.saturating_add(b.height));
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some(Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }
}
