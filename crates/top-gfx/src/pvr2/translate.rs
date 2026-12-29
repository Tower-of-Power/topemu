// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` snapshot to `DrawList` translator (`GPU-01`)
//!
//! ## Overview
//!
//! Translates an immutable [`top_pvr2::scene::Snapshot`] (region array, object
//! lists, stored parameters, background plane, and clip/alpha/cull registers)
//! into a validated [`crate::draw3d::DrawList`] covering opaque and
//! punch-through geometry (`GPU-01`) together with deterministic texture
//! bindings from [`super::atlas::GpuTextureAtlas`] (`GPU-02`).
//!
//! `top-pvr2` remains completely untouched; this translator lives strictly in
//! the host graphics layer (`top-gfx`) and introduces zero state into
//! `top-core` or `top-state` (`ADR-0096` §§1, 3).
//!
//! ## Register summary
//!
//! | Register | Use in `GPU-01` |
//! |---|---|
//! | `REGION_BASE`, `FPU_PARAM_CFG[21]` | Type 1 (5-word) vs Type 2 (6-word) region array walk |
//! | `PARAM_BASE` | Base address for stored polygon/sprite parameter blocks |
//! | `ISP_BACKGND_T`, `ISP_BACKGND_D` | Background plane colour/shading and initial `1/W` depth (`& !0xF`) |
//! | `FPU_CULL_VAL` | Determinant area threshold for `CullMode::{Small, Negative, Positive}` |
//! | `HALF_OFFSET[1:0]` | Independent ISP (`[0]`) coverage and TSP (`[1]`) shading half-pixel offsets |
//! | `PT_ALPHA_REF[7:0]` | Punch-through alpha threshold (`alpha >= ref` passes and writes depth) |
//! | `FB_X_CLIP`, `FB_Y_CLIP` | Hardware inclusive pixel clip window |
//!
//! ## Behaviour and quirks
//!
//! 1. **Per-tile clipping preserves TA user tile clips.** Each region entry is
//!    clipped to its 32×32 tile rectangle intersected with `FB_X_CLIP`,
//!    `FB_Y_CLIP`, and any caller-supplied `user_clip`, so primitives binned
//!    into only selected tiles never bleed into neighbouring tiles.
//! 2. **Strip parity and culling (`FPU_CULL_VAL`).** Odd triangles of a strip
//!    swap vertices `(1, 2)` when emitting indices so hardware `CullMode::Front`
//!    and `CullMode::Back` match `top_pvr2::setup::Setup::new` determinant sign
//!    conventions; degenerate and sub-`FPU_CULL_VAL` primitives are culled
//!    using exact `top_pvr2::number::Real` arithmetic.
//! 3. **Quads derive corner 3 from corners 0..=2.** Matching `PowerVR2`
//!    hardware (`crates/top-pvr2/src/params.rs` quirk 6), a quad's fourth
//!    vertex contributes only `(X, Y)`; its `1/W` and UV are evaluated
//!    unclamped on the plane through corners `(0, 1, 2)`. Because
//!    [`Vertex3d::base_color`] and [`Vertex3d::offset_color`] are ABI-fixed
//!    `[u8; 4]` (`size_of::<Vertex3d>() == 28`, `ADR-0096` §1), extrapolated
//!    corner-3 colours (and vertex colours shifted for split
//!    `HALF_OFFSET[1] != HALF_OFFSET[0]`) clamp to `0..=255` at vertex
//!    boundaries; arbitrary out-of-gamut colour-plane extrapolation is left to
//!    dedicated plane-equation GPU shaders (`GPU-05+`).
//! 4. **Background plane & revisited tiles.** Flat untextured backgrounds use
//!    `DrawList::clear_color` / `clear_depth` on a tile's first visit; any
//!    revisited tile with `RegionControl::keep_z() == false` (and every
//!    non-flat/textured background tile) emits a tile-clipped background quad
//!    with `DepthCompare::Always` and `depth_write = true` to reset both colour
//!    and `ISP_BACKGND_D & !0xF`. Because `Vertex3d` carries one `position[2]`
//!    slot (`bg_depth` for the depth buffer), tilted perspective background
//!    planes evaluate exact corner colours/UVs at tile corners using the
//!    background triangle's own `1/W` plane and interpolate linearly across the
//!    tile quad.
//! 5. **Punch-through ignores ISP depth compare and Z-write disable.** Every
//!    punch-through draw uses [`DepthCompare::GreaterOrEqual`],
//!    `depth_write = true`, [`BlendState::REPLACE`], and
//!    `alpha_ref = PT_ALPHA_REF & 0xFF` (`crates/top-pvr2/src/passes.rs`
//!    quirks 1, 3).
//! 6. **Play-only internal scale guard.** Scales above [`InternalScale::NATIVE`]
//!    are rejected when `TranslateConfig::exact_profile` is `true`
//!    (`ADR-0096` §3).
//! 7. **Translucent & modifier-volume lists.** Reserved for `GPU-03` and
//!    `GPU-04`; non-empty translucent or modifier-volume list pointers are
//!    counted in [`TranslateStats`] and skipped cleanly.
//!
//! ## Known unknowns
//!
//! - `U-5223` (ISP/TSP internal precision)
//! - `U-5238` (exact edge coverage tie-breaking)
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
//! 8. `crates/top-pvr2/src/frame.rs:1-258`

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;

use top_pvr2::number::Real;
use top_pvr2::params::Primitive;
use top_pvr2::scene::{ListPointer, Registers, Snapshot, TILE_PIXELS};
use top_pvr2::setup::Plane;
use top_pvr2_format::param::{
    BlendFactor as Pvr2BlendFactor, CullMode as Pvr2CullMode, DepthCompare as Pvr2DepthCompare,
    FogMode as Pvr2FogMode, TspWord,
};
use top_pvr2_format::{bit, bits};

use crate::Rect;
use crate::draw3d::{
    BlendState, CullMode, DepthCompare, Draw3dError, DrawCommand, DrawList, DrawListBuilder,
    DrawPassKind, InternalScale, TargetDesc, TargetPixelFormat, Vertex3d,
};
use crate::pvr2::atlas::GpuTextureAtlas;

/// Errors returned while translating a `PowerVR2` [`Snapshot`] into a
/// [`DrawList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateError {
    /// Internal resolution scaling above `1x` was requested under `Exact`.
    ScaleForbiddenInExact(InternalScale),
    /// Caller-supplied user clip rectangle is empty or exceeds target bounds.
    InvalidUserClip { clip: Rect, width: u32, height: u32 },
    /// Snapshot uses a `PowerVR2` feature outside `GPU-01`/`GPU-02` scope that
    /// requires falling back to `top-pvr2`.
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
        Self::DrawList(err)
    }
}

/// Configuration for translating a `PowerVR2` [`Snapshot`] into a [`DrawList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranslateConfig {
    /// Native render target width in pixels (must be non-zero).
    pub width: u32,
    /// Native render target height in pixels (must be non-zero).
    pub height: u32,
    /// Internal resolution scale (`1x` for `Exact`, `1x..=8x` for `Play`).
    pub scale: InternalScale,
    /// Render target pixel format (defaults to [`TargetPixelFormat::Rgba8888`]).
    pub pixel_format: TargetPixelFormat,
    /// When `true` (`ExecutionProfile::Exact`), any scale above `1x` is
    /// rejected (`ADR-0096` §3).
    pub exact_profile: bool,
    /// Optional explicit user clip rectangle in native target pixels,
    /// intersected with each region tile and `FB_X_CLIP`/`FB_Y_CLIP`.
    pub user_clip: Option<Rect>,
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
        }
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

/// Diagnostic counters collected during one snapshot translation pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranslateStats {
    pub regions_visited: u32,
    pub regions_clipped_out: u32,
    pub opaque_primitives: u32,
    pub punch_through_primitives: u32,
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
/// [`GpuTextureAtlas`] with any textures referenced by opaque or punch-through
/// geometry.
///
/// # Errors
///
/// Returns [`TranslateError`] if `config` violates `Exact`-profile scale rules,
/// specifies an invalid target or user clip rectangle, or produces an invalid
/// draw list.
pub fn translate_snapshot(
    snapshot: &Snapshot<'_>,
    config: TranslateConfig,
) -> Result<(TranslatedFrame, GpuTextureAtlas), TranslateError> {
    let mut atlas = GpuTextureAtlas::new();
    let frame = translate_snapshot_with_atlas(snapshot, config, &mut atlas)?;
    Ok((frame, atlas))
}

/// Translate `snapshot` into a validated [`DrawList`], binding any referenced
/// textures through the caller's persistent host [`GpuTextureAtlas`].
///
/// # Errors
///
/// Returns [`TranslateError`] if `config` violates `Exact`-profile scale rules,
/// specifies an invalid target or user clip rectangle, or produces an invalid
/// draw list.
pub fn translate_snapshot_with_atlas(
    snapshot: &Snapshot<'_>,
    config: TranslateConfig,
    atlas: &mut GpuTextureAtlas,
) -> Result<TranslatedFrame, TranslateError> {
    if config.exact_profile && !config.scale.is_exact_compatible() {
        return Err(TranslateError::ScaleForbiddenInExact(config.scale));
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

    // Release pins from any previous frame; all textures bound during this
    // translation stay pinned in `atlas` until the next `begin_frame` call.
    atlas.begin_frame();

    let fb_clip = fb_clip_rect(&snapshot.registers, config.width, config.height);
    let global_clip = match (fb_clip, config.user_clip) {
        (Some(fb), Some(user)) => intersect_rect(fb, user),
        (Some(fb), None) => Some(fb),
        (None, _) => None,
    };

    let bg_depth = background_depth(&snapshot.registers);
    let bg = snapshot.background();
    ensure_supported_tsp(bg.material.tsp[0], &snapshot.registers)?;
    let bg_flat_untextured = !bg.material.isp.texture() && !bg.material.isp.gouraud();
    let clear_color = if bg_flat_untextured {
        argb_u32_to_rgba8(bg.vertices[2].areas[0].base, bg.material.tsp[0].use_alpha())
    } else {
        [0, 0, 0, 255]
    };

    let builder = DrawListBuilder::new(target)
        .clear_color(clear_color)
        .clear_depth(bg_depth);
    let mut batcher = CommandBatcher::new(builder);
    let mut stats = TranslateStats::default();
    let offsets = SampleOffsets::from_half_offset(snapshot.registers.half_offset);
    let alpha_ref = snapshot.registers.alpha_reference.to_le_bytes()[0];
    let mut visited_tiles = BTreeSet::new();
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
        translate_region(
            snapshot,
            region,
            global_clip,
            &bg,
            bg_flat_untextured,
            bg_depth,
            offsets,
            alpha_ref,
            &mut visited_tiles,
            atlas,
            &mut batcher,
            &mut stats,
        )?;
        prev_tile = Some(tile_coord);
        prev_no_flush = region.control.no_flush();
    }

    let draw_list = batcher.finish(&mut stats)?;
    Ok(TranslatedFrame { draw_list, stats })
}

/// Pixel sampling shifts derived from `HALF_OFFSET[1:0]`.
#[derive(Clone, Copy, Debug)]
struct SampleOffsets {
    /// Added to vertex `(x, y)` so `draw3d` pixel centres `(x + 0.5, y + 0.5)`
    /// evaluate ISP edges and depth at `(x + isp_half, y + isp_half)`.
    isp_shift: f32,
    /// Subtracted from background tile corners so plane evaluation matches TSP
    /// `(x + tsp_half, y + tsp_half)`.
    tsp_shift: f32,
    /// `tsp_half - isp_half` (`0.0`, `-0.5`, or `+0.5`).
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

#[allow(clippy::too_many_arguments)]
fn translate_region(
    snapshot: &Snapshot<'_>,
    region: top_pvr2::scene::RegionEntry,
    global_clip: Option<Rect>,
    bg: &Primitive,
    bg_flat_untextured: bool,
    bg_depth: f32,
    offsets: SampleOffsets,
    alpha_ref: u8,
    visited_tiles: &mut BTreeSet<(u32, u32)>,
    atlas: &mut GpuTextureAtlas,
    batcher: &mut CommandBatcher,
    stats: &mut TranslateStats,
) -> Result<(), TranslateError> {
    stats.regions_visited += 1;
    if region.lists[1].address().is_some() {
        stats.modifier_volume_lists_skipped += 1;
    }
    if region.lists[2].address().is_some() {
        stats.translucent_lists_skipped += 1;
    }
    if region.lists[3].address().is_some() {
        stats.modifier_volume_lists_skipped += 1;
    }

    let tile_coord = (region.control.tile_x(), region.control.tile_y());
    let tile_rect = Rect {
        x: tile_coord.0 * TILE_PIXELS,
        y: tile_coord.1 * TILE_PIXELS,
        width: TILE_PIXELS,
        height: TILE_PIXELS,
    };
    let Some(effective_clip) = global_clip.and_then(|clip| intersect_rect(tile_rect, clip)) else {
        stats.regions_clipped_out += 1;
        return Ok(());
    };

    let revisited = !visited_tiles.insert(tile_coord);
    if !region.control.keep_z() && (!bg_flat_untextured || revisited) {
        emit_background_quad(
            snapshot,
            bg,
            bg_depth,
            effective_clip,
            offsets.tsp_shift,
            atlas,
            batcher,
            stats,
        )?;
    }

    emit_object_list(
        snapshot,
        region.lists[0],
        DrawPassKind::Opaque,
        effective_clip,
        offsets,
        0,
        atlas,
        batcher,
        stats,
    )?;

    emit_object_list(
        snapshot,
        region.lists[4],
        DrawPassKind::PunchThrough,
        effective_clip,
        offsets,
        alpha_ref,
        atlas,
        batcher,
        stats,
    )
}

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
}

struct CommandBatcher {
    builder: DrawListBuilder,
    active: Option<(BatchKey, u32, u32)>,
}

impl CommandBatcher {
    const fn new(builder: DrawListBuilder) -> Self {
        Self {
            builder,
            active: None,
        }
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
        if let Some((active_key, active_first, active_count)) = self.active {
            if active_key == key && active_first.checked_add(active_count) == Some(first) {
                self.active = Some((active_key, active_first, active_count + 3));
                return Ok(());
            }
            self.flush(stats);
        }
        self.active = Some((key, first, 3));
        Ok(())
    }

    fn flush(&mut self, stats: &mut TranslateStats) {
        if let Some((key, first_index, index_count)) = self.active.take() {
            self.builder.push_command(DrawCommand {
                pass: key.pass,
                blend: key.blend,
                depth_compare: key.depth_compare,
                depth_write: key.depth_write,
                cull: key.cull,
                first_index,
                index_count,
                texture_id: key.texture_id,
                clip: key.clip,
                alpha_ref: key.alpha_ref,
            });
            stats.commands_emitted += 1;
            if key.texture_id.is_some() {
                stats.textured_commands += 1;
            }
        }
    }

    fn finish(mut self, stats: &mut TranslateStats) -> Result<DrawList, Draw3dError> {
        self.flush(stats);
        self.builder.build()
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_object_list(
    snapshot: &Snapshot<'_>,
    list: ListPointer,
    pass: DrawPassKind,
    clip: Rect,
    offsets: SampleOffsets,
    alpha_ref: u8,
    atlas: &mut GpuTextureAtlas,
    batcher: &mut CommandBatcher,
    stats: &mut TranslateStats,
) -> Result<(), TranslateError> {
    if list.address().is_none() {
        return Ok(());
    }
    for object in snapshot.objects(list) {
        for primitive in snapshot.primitives(object) {
            emit_primitive(
                snapshot, &primitive, pass, clip, offsets, alpha_ref, atlas, batcher, stats,
            )?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_primitive(
    snapshot: &Snapshot<'_>,
    primitive: &Primitive,
    pass: DrawPassKind,
    clip: Rect,
    offsets: SampleOffsets,
    alpha_ref: u8,
    atlas: &mut GpuTextureAtlas,
    batcher: &mut CommandBatcher,
    stats: &mut TranslateStats,
) -> Result<(), TranslateError> {
    let isp = primitive.material.isp;
    let tsp = primitive.material.tsp[0];
    let Some(area) = surviving_area(primitive, &snapshot.registers) else {
        stats.primitives_culled += 1;
        return Ok(());
    };
    ensure_supported_tsp(tsp, &snapshot.registers)?;

    let Some(first_three) = build_first_three_vertices(primitive, offsets) else {
        stats.primitives_culled += 1;
        return Ok(());
    };

    let fourth = if primitive.quad {
        let Some(vertex) = build_fourth_quad_vertex(primitive, &first_three, offsets) else {
            stats.primitives_culled += 1;
            return Ok(());
        };
        Some(vertex)
    } else {
        None
    };

    let texture_id = if isp.texture() {
        let binding = atlas.bind_texture(snapshot, isp, tsp, primitive.material.texture[0]);
        Some(binding.texture_id)
    } else {
        None
    };

    let (depth_compare, depth_write) = if pass == DrawPassKind::PunchThrough {
        (DepthCompare::GreaterOrEqual, true)
    } else {
        (
            map_depth_compare(isp.depth_compare()),
            !isp.z_write_disable(),
        )
    };

    let key = BatchKey {
        pass,
        blend: BlendState::REPLACE,
        depth_compare,
        depth_write,
        cull: map_cull_mode(isp.cull_mode()),
        texture_id,
        clip: Some(clip),
        alpha_ref: if pass == DrawPassKind::PunchThrough {
            alpha_ref
        } else {
            0
        },
    };

    let i0 = batcher.push_vertex(first_three[0])?;
    let i1 = batcher.push_vertex(first_three[1])?;
    let i2 = batcher.push_vertex(first_three[2])?;
    if primitive.odd {
        batcher.push_triangle(key, i0, i2, i1, stats)?;
    } else {
        batcher.push_triangle(key, i0, i1, i2, stats)?;
    }

    if let Some(v3) = fourth {
        let i3 = batcher.push_vertex(v3)?;
        let tri2_area = screen_area(first_three[0], first_three[2], v3);
        let flip_second =
            (primitive.odd && tri2_area * area > 0.0) || (!primitive.odd && tri2_area * area < 0.0);
        if flip_second {
            batcher.push_triangle(key, i0, i3, i2, stats)?;
        } else {
            batcher.push_triangle(key, i0, i2, i3, stats)?;
        }
    }

    match pass {
        DrawPassKind::Opaque => stats.opaque_primitives += 1,
        DrawPassKind::PunchThrough => stats.punch_through_primitives += 1,
        DrawPassKind::Translucent | DrawPassKind::ModifierVolume => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::cast_precision_loss)]
fn emit_background_quad(
    snapshot: &Snapshot<'_>,
    bg: &Primitive,
    bg_depth: f32,
    clip: Rect,
    tsp_shift: f32,
    atlas: &mut GpuTextureAtlas,
    batcher: &mut CommandBatcher,
    stats: &mut TranslateStats,
) -> Result<(), Draw3dError> {
    let isp = bg.material.isp;
    let tsp = bg.material.tsp[0];
    let texture_id = if isp.texture() {
        let binding = atlas.bind_texture(snapshot, isp, tsp, bg.material.texture[0]);
        Some(binding.texture_id)
    } else {
        None
    };

    let x0 = clip.x as f32;
    let y0 = clip.y as f32;
    let x1 = clip.x.saturating_add(clip.width) as f32;
    let y1 = clip.y.saturating_add(clip.height) as f32;

    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let verts = corners
        .map(|(px, py)| evaluate_background_vertex(bg, px, py, bg_depth, tsp_shift, isp.texture()));

    let key = BatchKey {
        pass: DrawPassKind::Opaque,
        blend: BlendState::REPLACE,
        depth_compare: DepthCompare::Always,
        depth_write: true,
        cull: CullMode::None,
        texture_id,
        clip: Some(clip),
        alpha_ref: 0,
    };

    let i0 = batcher.push_vertex(verts[0])?;
    let i1 = batcher.push_vertex(verts[1])?;
    let i2 = batcher.push_vertex(verts[2])?;
    let i3 = batcher.push_vertex(verts[3])?;
    batcher.push_triangle(key, i0, i1, i2, stats)?;
    batcher.push_triangle(key, i0, i2, i3, stats)?;
    stats.background_draws += 1;
    Ok(())
}

fn evaluate_background_vertex(
    bg: &Primitive,
    screen_x: f32,
    screen_y: f32,
    bg_depth: f32,
    tsp_shift: f32,
    textured: bool,
) -> Vertex3d {
    let isp = bg.material.isp;
    let tsp = bg.material.tsp[0];
    let use_alpha = tsp.use_alpha();
    let has_offset = textured && isp.offset();
    let flat_base = argb_u32_to_rgba8(bg.vertices[2].areas[0].base, use_alpha);
    let flat_offset = if has_offset {
        argb_u32_to_rgba8(bg.vertices[2].areas[0].offset, true)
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
            argb_u32_to_rgba8(bg.vertices[0].areas[0].base, use_alpha),
            argb_u32_to_rgba8(bg.vertices[1].areas[0].base, use_alpha),
            argb_u32_to_rgba8(bg.vertices[2].areas[0].base, use_alpha),
        ];
        eval_plane_rgba([a, b, c], depths, colours, sample_pt, eval_z)
    } else {
        flat_base
    };

    let offset_color = if has_offset && isp.gouraud() {
        let colours = [
            argb_u32_to_rgba8(bg.vertices[0].areas[0].offset, true),
            argb_u32_to_rgba8(bg.vertices[1].areas[0].offset, true),
            argb_u32_to_rgba8(bg.vertices[2].areas[0].offset, true),
        ];
        eval_plane_rgba([a, b, c], depths, colours, sample_pt, eval_z)
    } else {
        flat_offset
    };

    let uv = if textured {
        let uvs = [
            bg.vertices[0].areas[0].uv,
            bg.vertices[1].areas[0].uv,
            bg.vertices[2].areas[0].uv,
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

fn build_first_three_vertices(
    primitive: &Primitive,
    offsets: SampleOffsets,
) -> Option<[Vertex3d; 3]> {
    let isp = primitive.material.isp;
    let tsp = primitive.material.tsp[0];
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
            vertex.areas[0]
        } else {
            primitive.vertices[2].areas[0]
        };
        let base_color = argb_u32_to_rgba8(color_src.base, use_alpha);
        let offset_color = if has_offset {
            argb_u32_to_rgba8(color_src.offset, true)
        } else {
            [0, 0, 0, 0]
        };
        let uv = if textured {
            [
                real_finite_or_zero(vertex.areas[0].uv[0]),
                real_finite_or_zero(vertex.areas[0].uv[1]),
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

    // When HALF_OFFSET[1] (TSP) differs from HALF_OFFSET[0] (ISP), evaluate
    // Gouraud/UV planes shifted by `tsp_delta = tsp_half - isp_half` so
    // sampling at the ISP position matches `top-pvr2`'s TSP sample point.
    if offsets.tsp_delta != Real::ZERO && (gouraud || textured) {
        apply_tsp_sample_delta(primitive, offsets.tsp_delta, &mut out);
    }
    Some(out)
}

fn apply_tsp_sample_delta(primitive: &Primitive, delta: Real, out: &mut [Vertex3d; 3]) {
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
        primitive.vertices[0].areas[0].uv,
        primitive.vertices[1].areas[0].uv,
        primitive.vertices[2].areas[0].uv,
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
    first_three: &[Vertex3d; 3],
    offsets: SampleOffsets,
) -> Option<Vertex3d> {
    let isp = primitive.material.isp;
    let tsp = primitive.material.tsp[0];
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
            argb_u32_to_rgba8(primitive.vertices[0].areas[0].base, use_alpha),
            argb_u32_to_rgba8(primitive.vertices[1].areas[0].base, use_alpha),
            argb_u32_to_rgba8(primitive.vertices[2].areas[0].base, use_alpha),
        ];
        eval_plane_rgba(corners, depths, raw_base, d_tsp, z_tsp)
    } else {
        first_three[2].base_color
    };

    let offset_color = if has_offset && gouraud {
        let raw_offset = [
            argb_u32_to_rgba8(primitive.vertices[0].areas[0].offset, true),
            argb_u32_to_rgba8(primitive.vertices[1].areas[0].offset, true),
            argb_u32_to_rgba8(primitive.vertices[2].areas[0].offset, true),
        ];
        eval_plane_rgba(corners, depths, raw_offset, d_tsp, z_tsp)
    } else if has_offset {
        first_three[2].offset_color
    } else {
        [0, 0, 0, 0]
    };

    let uv = if textured {
        let uvs = [
            primitive.vertices[0].areas[0].uv,
            primitive.vertices[1].areas[0].uv,
            primitive.vertices[2].areas[0].uv,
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

const fn argb_u32_to_rgba8(word: u32, use_alpha: bool) -> [u8; 4] {
    let [a, r, g, b] = word.to_be_bytes();
    [r, g, b, if use_alpha { a } else { 0xFF }]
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

fn ensure_supported_tsp(tsp: TspWord, registers: &Registers) -> Result<(), TranslateError> {
    if tsp.src_factor() != Pvr2BlendFactor::One
        || tsp.dst_factor() != Pvr2BlendFactor::Zero
        || tsp.src_select()
        || tsp.dst_select()
    {
        return Err(TranslateError::UnsupportedFeature(
            "opaque TSP blend factors",
        ));
    }
    if tsp.fog() != Pvr2FogMode::NoFog {
        return Err(TranslateError::UnsupportedFeature("fog mode"));
    }
    if tsp.colour_clamp() && (registers.clamp_min != 0 || registers.clamp_max != 0xFFFF_FFFF) {
        return Err(TranslateError::UnsupportedFeature("colour clamp"));
    }
    Ok(())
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
