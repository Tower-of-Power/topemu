// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` per-feature pixel equality verification corpus (`GPU-08`)
//!
//! ## Overview
//!
//! Deterministic verification suite comparing the `top-pvr2` software
//! reference against the `top-gfx` `PowerVR2` translator, [`GpuTextureAtlas`],
//! [`RttReadback`], and `Draw3d` execution path at `InternalScale::NATIVE`
//! (`1x`) across every `PowerVR2` rendering feature (`ADR-0096` §4, Dreamcast
//! Plan D8, ticket `GPU-08`).
//!
//! Each scene renders identically constructed `PowerVR2` state through both
//! `top_pvr2::frame::render` and `top-gfx`, compares the full RGBA8 output via
//! [`crate::compare::compare_rgba8`], records negotiation/fallback status via
//! [`MetalBackendPlan`], and aggregates verdicts into a [`CorpusReport`]
//! backed by [`ParityReport`].
//!
//! ## Covered features
//!
//! 1. Opaque flat + Gouraud triangles/quads/strips + background plane
//! 2. Punch-through with `PT_ALPHA_REF` + blending enabled
//! 3. Textures (`ARGB1555`, `RGB565`, `ARGB4444`, `PAL4`, `PAL8`, `VQ`
//!    twiddled, `YUV422`, strided non-twiddled, mip-mapped LOD selection)
//! 4. Texture addressing & filtering (U/V `Clamp`, `Flip`, `Repeat`, `Point`
//!    & `Bilinear`, offset colour, `ignore_texture_alpha`)
//! 5. Translucent list: pre-sort (submission order) & auto-sort (per-pixel
//!    multi-layer depth sorting)
//! 6. Modifier volumes: opaque & translucent volumes, cheap-shadow mode, and
//!    two-volume `INSIDE`/`OUTSIDE` shading
//! 7. Fog: all 4 modes (`LookUpTable`, `PerVertex`, `LookUpTable2`, `NoFog`)
//! 8. Blend modes & secondary accumulation: all 8 source & destination blend
//!    factors + secondary accumulator + offset colour
//! 9. Colour clamp (`CLAMP_MIN` / `CLAMP_MAX`, normal & inverted bounds)
//! 10. Render-to-texture (RTT) multi-pass: Pass 1 pack to wide VRAM with
//!     dither + `SCALER_CTL`/`Y_COEFF` filter + surgical atlas invalidation,
//!     then Pass 2 sampling the RTT texture
//! 11. Combined multi-feature scene exercising opaque, textured, Gouraud,
//!     punch-through, translucent auto-sort, modifier volumes, fog, and colour
//!     clamp together
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md` (§§3–4)
//! 2. `docs/research/dc/plan.md` (decision D8, tickets `GPU-07` and `GPU-08`)

#![forbid(unsafe_code)]

use std::fmt;

use top_pvr2::frame::render;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::texture::PixelFormat;
use top_pvr2_format::VramGeometry;
use top_pvr2_format::param::{IspTspWord, TextureControl, TspWord};
use top_pvr2_format::texture::{
    SIZE, VQ_CODEBOOK_BYTES, level_byte_offset, twiddled_index, view32_to_view64,
    vq_codebook_offset,
};

use crate::compare::{CompareMask, FrameDiff, ParityReport, compare_rgba8};
use crate::draw3d::{
    BackendKind, ExecutionProfile, MetalBackendPlan, MetalFallbackReason, MetalPipelineSpec,
    MetalProbe, NullMetalProbe, SoftwareFallbackBackend,
};
use crate::pvr2::atlas::GpuTextureAtlas;
use crate::pvr2::options::{Pvr2RenderOptions, Pvr2VramRenderError};
use crate::pvr2::translate::{TranslateConfig, TranslateStats, translate_snapshot_with_atlas};

const REGIONS: u32 = 0x0010_0000;
const LISTS: u32 = 0x0011_0000;
const FRAME: u32 = 0x0020_0000;
const RTT_WIDE_ADDR: u32 = 0x0104_0000;
const RTT_TEX_OFFSET: u32 = 0x0004_0000;

const OPAQUE: usize = 0;
const OPAQUE_MOD: usize = 1;
const TRANSLUCENT: usize = 2;
const TRANSLUCENT_MOD: usize = 3;
const PUNCH_THROUGH: usize = 4;

// ISP/TSP instruction bits.
const LESS: u32 = 1 << 29;
const GREATER: u32 = 4 << 29;
const GREATER_OR_EQUAL: u32 = 6 << 29;
const ALWAYS: u32 = 7 << 29;
const VOL_NORMAL: u32 = 0;
const VOL_INSIDE_LAST: u32 = 1 << 29;
const VOL_OUTSIDE_LAST: u32 = 2 << 29;
const CULL_SMALL: u32 = 1 << 27;
const CULL_NEG: u32 = 2 << 27;
const Z_WRITE_DISABLE: u32 = 1 << 26;
const TEXTURED: u32 = 1 << 25;
const OFFSET: u32 = 1 << 24;
const GOURAUD: u32 = 1 << 23;

// All 8 TSP source blend factor codes (`0..=7`).
const SRC_ZERO: u32 = 0;
const SRC_ONE: u32 = 1 << 29;
const SRC_OTHER: u32 = 2 << 29;
const SRC_INV_OTHER: u32 = 3 << 29;
const SRC_ALPHA: u32 = 4 << 29;
const SRC_INV_SRC_ALPHA: u32 = 5 << 29;
const SRC_DST_ALPHA: u32 = 6 << 29;
const SRC_INV_DST_ALPHA: u32 = 7 << 29;

// All 8 TSP destination blend factor codes (`0..=7`).
const DST_ZERO: u32 = 0;
const DST_ONE: u32 = 1 << 26;
const DST_OTHER: u32 = 2 << 26;
const DST_INV_OTHER: u32 = 3 << 26;
const DST_SRC_ALPHA: u32 = 4 << 26;
const DST_INV_SRC_ALPHA: u32 = 5 << 26;
const DST_DST_ALPHA: u32 = 6 << 26;
const DST_INV_DST_ALPHA: u32 = 7 << 26;

const SRC_SELECT: u32 = 1 << 25;
const DST_SELECT: u32 = 1 << 24;

// TSP fog, clamp, alpha, address, filter, and shading bits.
const FOG_VERTEX: u32 = 1 << 22;
const NO_FOG: u32 = 2 << 22;
const FOG_TABLE2: u32 = 3 << 22;
const COLOUR_CLAMP: u32 = 1 << 21;
const USE_ALPHA: u32 = 1 << 20;
const IGNORE_TEX_ALPHA: u32 = 1 << 19;
const FLIP_U: u32 = 1 << 18;
const FLIP_V: u32 = 1 << 17;
const CLAMP_U: u32 = 1 << 16;
const CLAMP_V: u32 = 1 << 15;
const BILINEAR: u32 = 1 << 13;
const MIP_D_ONE: u32 = 4 << 8;
const SHADE_MODULATE: u32 = 1 << 6;
const SHADE_MODULATE_ALPHA: u32 = 3 << 6;

const REPLACE: u32 = SRC_ONE | NO_FOG;
const ALPHA_BLEND: u32 = SRC_ALPHA | DST_INV_SRC_ALPHA | NO_FOG | USE_ALPHA;
const ADDITIVE_BLEND: u32 = SRC_ONE | DST_ONE | NO_FOG | USE_ALPHA;

// Texture control word bits (ARGB1555 = 0).
const RASTER: u32 = 1 << 26;
const STRIDE: u32 = 1 << 25;
const RGB565: u32 = 1 << 27;
const ARGB4444: u32 = 2 << 27;
const YUV422: u32 = 3 << 27;
const PALETTE4: u32 = 5 << 27;
const PALETTE8: u32 = 6 << 27;
const VQ: u32 = 1 << 30;
const MIP_MAPPED: u32 = 1 << 31;

const fn tex_size(u_code: u32, v_code: u32) -> u32 {
    ((u_code & 7) << 3) | (v_code & 7)
}

/// Execution and fallback status recorded for one corpus scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorpusFallbackStatus {
    /// Executed directly on a negotiated hardware GPU backend.
    NativeGpu(BackendKind),
    /// Negotiated against Metal and fell back deterministically to software.
    SoftwareFallback(MetalFallbackReason),
    /// Executed directly on [`SoftwareFallbackBackend`] without negotiation.
    DirectSoftware,
}

impl fmt::Display for CorpusFallbackStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NativeGpu(kind) => write!(f, "native-gpu({kind:?})"),
            Self::SoftwareFallback(reason) => write!(f, "software-fallback({reason:?})"),
            Self::DirectSoftware => f.write_str("direct-software"),
        }
    }
}

/// Verification verdict for one named `PowerVR2` feature scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusEntry {
    /// Stable feature scene identifier.
    pub name: String,
    /// Deterministic full-frame RGBA8 comparison against `top-pvr2`.
    pub diff: FrameDiff,
    /// Backend negotiation / fallback status observed for this scene.
    pub fallback_status: CorpusFallbackStatus,
    /// Translator diagnostics emitted for this scene (Pass 2 for RTT scenes).
    pub translate_stats: TranslateStats,
    /// For multi-pass RTT scenes, whether Pass 1 packed VRAM matched `top-pvr2`
    /// byte-for-byte (`None` for single-pass scenes). For a renderer that
    /// writes the memory itself ([`run_pvr2_parity_corpus_on`]), whether all of
    /// the memory matched after every pass of the scene.
    pub rtt_vram_exact: Option<bool>,
}

impl CorpusEntry {
    /// Return `true` when full-frame pixel comparison (and Pass 1 RTT VRAM
    /// bytes, if applicable) matched `top-pvr2` bit-for-bit.
    #[must_use]
    pub const fn is_exact(&self) -> bool {
        self.diff.is_full_frame_exact() && !matches!(self.rtt_vram_exact, Some(false))
    }

    /// Return `true` when execution used a software fallback path.
    #[must_use]
    pub const fn used_fallback(&self) -> bool {
        !matches!(self.fallback_status, CorpusFallbackStatus::NativeGpu(_))
    }
}

/// Aggregated `GPU-08` per-feature pixel equality verification report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CorpusReport {
    entries: Vec<CorpusEntry>,
    parity: ParityReport,
}

impl CorpusReport {
    /// Create an empty corpus report.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            parity: ParityReport::new(),
        }
    }

    /// Append one scene's verification result to the report.
    pub fn record(&mut self, entry: CorpusEntry) {
        self.parity.record(entry.name.clone(), entry.diff);
        self.entries.push(entry);
    }

    /// All recorded corpus entries in deterministic execution order.
    #[must_use]
    pub fn entries(&self) -> &[CorpusEntry] {
        &self.entries
    }

    /// Underlying [`ParityReport`] aggregating every scene's [`FrameDiff`].
    #[must_use]
    pub const fn parity_report(&self) -> &ParityReport {
        &self.parity
    }

    /// Total number of verified corpus scenes.
    #[must_use]
    pub fn total_scenes(&self) -> usize {
        self.entries.len()
    }

    /// Number of corpus scenes achieving exact bit-for-bit parity.
    #[must_use]
    pub fn exact_scenes(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_exact()).count()
    }

    /// Number of corpus scenes with any pixel or RTT VRAM mismatch.
    #[must_use]
    pub fn failing_scenes(&self) -> usize {
        self.total_scenes() - self.exact_scenes()
    }

    /// Number of corpus scenes executed via software fallback.
    #[must_use]
    pub fn fallback_scenes(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.used_fallback())
            .count()
    }

    /// Return `true` when at least one scene ran and every scene matched
    /// `top-pvr2` bit-for-bit across the full frame (and RTT VRAM).
    #[must_use]
    pub fn all_exact(&self) -> bool {
        !self.entries.is_empty()
            && self.parity.all_exact()
            && self.entries.iter().all(CorpusEntry::is_exact)
    }

    /// Render a deterministic human-readable multi-line report summary.
    #[must_use]
    pub fn format_summary(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for CorpusReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "CorpusReport: {}/{} exact ({} failing, {} fallback)",
            self.exact_scenes(),
            self.total_scenes(),
            self.failing_scenes(),
            self.fallback_scenes()
        )?;
        for entry in &self.entries {
            let verdict = if entry.is_exact() { "PASS" } else { "FAIL" };
            let rtt_tag = match entry.rtt_vram_exact {
                Some(true) => " [rtt-vram=exact]",
                Some(false) => " [rtt-vram=MISMATCH]",
                None => "",
            };
            if let Some(first) = entry.diff.first_mismatch {
                writeln!(
                    f,
                    "  [{verdict}] {} ({}){rtt_tag}: {}/{} px differ, max_diff={}, first=({}, {})",
                    entry.name,
                    entry.fallback_status,
                    entry.diff.differing_pixels,
                    entry.diff.pixels_compared,
                    entry.diff.max_channel_diff,
                    first.x,
                    first.y
                )?;
            } else {
                writeln!(
                    f,
                    "  [{verdict}] {} ({}){rtt_tag}: 0/{} px differ, max_diff=0",
                    entry.name, entry.fallback_status, entry.diff.pixels_compared
                )?;
            }
        }
        Ok(())
    }
}

/// Run the full `GPU-08` per-feature `PowerVR2` parity corpus at native `1x`
/// using [`NullMetalProbe`] and [`SoftwareFallbackBackend`].
///
/// # Errors
///
/// Returns [`Pvr2VramRenderError`] if any corpus scene fails translation,
/// execution, or RTT writeback.
pub fn run_pvr2_parity_corpus() -> Result<CorpusReport, Pvr2VramRenderError> {
    run_pvr2_parity_corpus_with_probe(&NullMetalProbe)
}

struct SinglePassSpec {
    name: &'static str,
    width: u32,
    height: u32,
    build: fn() -> CorpusScene,
}

const SINGLE_PASS_CORPUS: [SinglePassSpec; 10] = [
    SinglePassSpec {
        name: "opaque_flat_gouraud_strips_and_bg",
        width: 64,
        height: 32,
        build: build_opaque_flat_gouraud_strips_and_bg,
    },
    SinglePassSpec {
        name: "punch_through_alpha_ref_with_blend",
        width: 32,
        height: 32,
        build: build_punch_through_with_blend,
    },
    SinglePassSpec {
        name: "textures_formats_and_mipmap",
        width: 64,
        height: 32,
        build: build_textures_formats_and_mipmap,
    },
    SinglePassSpec {
        name: "textures_addressing_and_filtering",
        width: 64,
        height: 32,
        build: build_textures_addressing_and_filtering,
    },
    SinglePassSpec {
        name: "translucent_presort_and_autosort",
        width: 64,
        height: 32,
        build: build_translucent_presort_and_autosort,
    },
    SinglePassSpec {
        name: "modifier_volumes_cheap_shadow",
        width: 64,
        height: 32,
        build: build_modifier_volumes_cheap_shadow,
    },
    SinglePassSpec {
        name: "modifier_volumes_two_volume",
        width: 64,
        height: 64,
        build: build_modifier_volumes_two_volume,
    },
    SinglePassSpec {
        name: "fog_all_four_modes",
        width: 64,
        height: 32,
        build: build_fog_all_four_modes,
    },
    SinglePassSpec {
        name: "blend_all_factors_secondary_accum_and_offset",
        width: 64,
        height: 64,
        build: build_blend_all_factors_and_offset,
    },
    SinglePassSpec {
        name: "colour_clamp_min_max",
        width: 32,
        height: 32,
        build: build_colour_clamp_scene,
    },
];

/// Run the full `GPU-08` per-feature `PowerVR2` parity corpus at native `1x`,
/// negotiating each scene's [`MetalPipelineSpec`] against `probe` to record
/// its [`CorpusFallbackStatus`].
///
/// Because `top-gfx` contains no live Metal device executor (that lives in the
/// host device crate), execution uses [`SoftwareFallbackBackend`] and records
/// [`CorpusFallbackStatus::SoftwareFallback`] or
/// [`CorpusFallbackStatus::DirectSoftware`] honestly.
///
/// # Errors
///
/// Returns [`Pvr2VramRenderError`] if any corpus scene fails translation,
/// execution, or RTT writeback.
pub fn run_pvr2_parity_corpus_with_probe(
    probe: &dyn MetalProbe,
) -> Result<CorpusReport, Pvr2VramRenderError> {
    run_with_workers(probe, 1)
}

fn run_with_workers(
    probe: &dyn MetalProbe,
    workers: usize,
) -> Result<CorpusReport, Pvr2VramRenderError> {
    let mut report = CorpusReport::new();
    let mut backend = SoftwareFallbackBackend::default().with_tile_workers(workers);

    for spec in SINGLE_PASS_CORPUS {
        let scene = (spec.build)();
        let entry = execute_single_pass_case(
            spec.name,
            &scene,
            [spec.width, spec.height],
            probe,
            &mut backend,
        )?;
        report.record(entry);
    }

    let rtt_entry = execute_rtt_multipass_case(probe, &mut backend)?;
    report.record(rtt_entry);

    let combined_scene = build_combined_multi_feature_scene();
    let combined_entry = execute_single_pass_case(
        "combined_multi_feature_scene",
        &combined_scene,
        [64, 32],
        probe,
        &mut backend,
    )?;
    report.record(combined_entry);

    Ok(report)
}

/// Run the same corpus on a renderer that takes the [`Snapshot`] and writes the
/// frame buffer into the memory, like [`top_pvr2::frame::render`].
///
/// `draw` gets each snapshot with a copy of its memory and says how it drew the
/// frame. Each scene compares all of the memory as well as the picture. The
/// second pass of the render-to-texture scene samples what the renderer wrote
/// in the first one.
///
/// # Panics
///
/// When `draw` panics.
pub fn run_pvr2_parity_corpus_on(
    mut draw: impl FnMut(&Snapshot<'_>, &mut [u8]) -> CorpusFallbackStatus,
) -> CorpusReport {
    let mut verify = |name: &str, scene: &CorpusScene, [width, height]: [u32; 2]| {
        let snapshot = scene.snapshot();
        let mut expected = scene.memory.clone();
        render(&snapshot, &mut expected);
        let mut actual = scene.memory.clone();
        let fallback_status = draw(&snapshot, &mut actual);
        let diff = compare_rgba8(
            &frame_rgba8(&snapshot, &expected, width, height),
            &frame_rgba8(&snapshot, &actual, width, height),
            width,
            height,
            CompareMask::Full,
        )
        .expect("corpus dimensions and RGBA8 buffer lengths match");
        let entry = CorpusEntry {
            name: name.to_owned(),
            diff,
            fallback_status,
            translate_stats: TranslateStats::default(),
            rtt_vram_exact: Some(expected == actual),
        };
        (entry, actual)
    };

    let mut report = CorpusReport::new();
    for spec in SINGLE_PASS_CORPUS {
        let (entry, _) = verify(spec.name, &(spec.build)(), [spec.width, spec.height]);
        report.record(entry);
    }
    // The first pass writes a texture, not a picture at the frame address.
    let name = "rtt_multipass_dither_filter_and_invalidation";
    let (first, written) = verify(name, &build_rtt_pass1_dither_filter_scene(), [32, 32]);
    let (mut second, _) = verify(name, &build_rtt_pass2_sample_scene(&written), [32, 32]);
    second.rtt_vram_exact = Some(first.is_exact() && second.is_exact());
    if first.used_fallback() {
        second.fallback_status = first.fallback_status;
    }
    report.record(second);
    let (combined, _) = verify(
        "combined_multi_feature_scene",
        &build_combined_multi_feature_scene(),
        [64, 32],
    );
    report.record(combined);
    report
}

fn negotiate_status(
    probe: &dyn MetalProbe,
    spec: MetalPipelineSpec,
    profile: ExecutionProfile,
) -> CorpusFallbackStatus {
    let plan = MetalBackendPlan::negotiate_for_profile(probe, spec, profile);
    match plan.fallback_reason {
        Some(reason) => CorpusFallbackStatus::SoftwareFallback(reason),
        None => CorpusFallbackStatus::DirectSoftware,
    }
}

fn execute_single_pass_case(
    name: &'static str,
    scene: &CorpusScene,
    size: [u32; 2],
    probe: &dyn MetalProbe,
    backend: &mut SoftwareFallbackBackend,
) -> Result<CorpusEntry, Pvr2VramRenderError> {
    let snap = scene.snapshot();
    let expected = render_pvr2_rgba8(&snap, size[0], size[1]);

    let mut atlas = GpuTextureAtlas::new();
    let options = Pvr2RenderOptions::exact();
    let output = options.render_snapshot(&snap, size, &mut atlas, backend)?;
    let pipeline = MetalPipelineSpec::for_draw_list(
        &output.translated.draw_list,
        output
            .translated
            .draw_list
            .uses_per_pixel_translucent_sort(),
        false,
    )?;
    let fallback_status = negotiate_status(probe, pipeline, ExecutionProfile::Play);

    let diff = compare_rgba8(
        &expected,
        &output.frame.rgba8,
        size[0],
        size[1],
        CompareMask::Full,
    )
    .expect("corpus dimensions and RGBA8 buffer lengths match");

    Ok(CorpusEntry {
        name: name.to_owned(),
        diff,
        fallback_status,
        translate_stats: output.translated.stats,
        rtt_vram_exact: None,
    })
}

fn execute_rtt_multipass_case(
    probe: &dyn MetalProbe,
    backend: &mut SoftwareFallbackBackend,
) -> Result<CorpusEntry, Pvr2VramRenderError> {
    let first_pass = build_rtt_pass1_dither_filter_scene();
    let first_snap = first_pass.snapshot();

    let mut atlas = GpuTextureAtlas::new();
    // Pre-populate both an unrelated texture and a stale RTT texture binding
    // to verify surgical VRAM invalidation after Pass 1 writeback.
    let unrelated_ctrl = TextureControl(ARGB4444 | (0x0001_0000 / 8));
    let unrelated_bind = atlas.bind_texture(
        &first_snap,
        IspTspWord(TEXTURED),
        TspWord(REPLACE),
        unrelated_ctrl,
    );
    let rtt_ctrl = TextureControl(RASTER | ARGB4444 | (RTT_TEX_OFFSET / 8));
    let rtt_tsp = TspWord(REPLACE | SHADE_MODULATE_ALPHA | tex_size(2, 2));
    let stale_bind = atlas.bind_texture(&first_snap, IspTspWord(TEXTURED), rtt_tsp, rtt_ctrl);

    let mut ref_vram = first_pass.memory.clone();
    render(&first_snap, &mut ref_vram);

    let mut gpu_vram = first_pass.memory.clone();
    let wb_out = Pvr2RenderOptions::exact().render_to_vram(
        &first_snap,
        [32, 64],
        VramGeometry::DREAMCAST,
        &mut gpu_vram,
        &mut atlas,
        backend,
    )?;

    let vram_exact = gpu_vram == ref_vram
        && atlas.binding(stale_bind.texture_id).is_none()
        && atlas.binding(unrelated_bind.texture_id).is_some()
        && !wb_out.writeback.invalidated_ranges.is_empty();

    let second_pass = build_rtt_pass2_sample_scene(&gpu_vram);
    let second_snap = second_pass.snapshot();
    let expected_second = render_pvr2_rgba8(&second_snap, 32, 32);

    let translated_second =
        translate_snapshot_with_atlas(&second_snap, TranslateConfig::native(32, 32), &mut atlas)?;
    let fresh_ok = atlas
        .binding(stale_bind.texture_id)
        .is_some_and(|b| b.invalidation.revision > stale_bind.invalidation.revision);
    let actual_second =
        backend.submit_and_readback_with_textures(&translated_second.draw_list, Some(&atlas))?;

    let pipeline = MetalPipelineSpec::for_draw_list(&translated_second.draw_list, false, true)?;
    let fallback_status = negotiate_status(probe, pipeline, ExecutionProfile::Play);

    let diff = compare_rgba8(
        &expected_second,
        &actual_second.rgba8,
        32,
        32,
        CompareMask::Full,
    )
    .expect("RTT Pass 2 dimensions and RGBA8 buffer lengths match");

    Ok(CorpusEntry {
        name: "rtt_multipass_dither_filter_and_invalidation".to_owned(),
        diff,
        fallback_status,
        translate_stats: translated_second.stats,
        rtt_vram_exact: Some(vram_exact && fresh_ok),
    })
}

// ---------------------------------------------------------------------------
// Deterministic scene builder (heap-backed palette & fog table — zero large
// stack arrays).
// ---------------------------------------------------------------------------

fn boxed_u32_array<const N: usize>() -> Box<[u32; N]> {
    let slice = vec![0_u32; N].into_boxed_slice();
    match Box::<[u32; N]>::try_from(slice) {
        Ok(arr) => arr,
        Err(_) => unreachable!("vec length matches const generic N"),
    }
}

#[derive(Clone, Copy)]
struct TexQuadSpec {
    isp: u32,
    tsp: u32,
    tex: u32,
    rect: [u16; 4],
    uv: [f32; 4],
    z: f32,
    base: u32,
    offset: Option<u32>,
    shadow: bool,
}

#[derive(Clone, Copy)]
struct TwoVolQuadSpec {
    isp: u32,
    tsp0: u32,
    tex0: u32,
    tsp1: u32,
    tex1: u32,
    rect: [u16; 4],
    z: f32,
    base0: u32,
    base1: u32,
}

struct CorpusScene {
    memory: Vec<u8>,
    palette: Box<[u32; 1024]>,
    fog_table: Box<[u32; 128]>,
    registers: Registers,
    param_end: u32,
    tile_cols: u32,
    tile_rows: u32,
    tiles: Vec<[Vec<u32>; 5]>,
    pre_sort_tiles: Vec<bool>,
}

impl CorpusScene {
    fn new(tile_cols: u32, tile_rows: u32, bg_depth: f32, bg_colour: u32) -> Self {
        let count = (tile_cols * tile_rows) as usize;
        let mut scene = Self {
            memory: vec![0; SIZE as usize],
            palette: boxed_u32_array::<1024>(),
            fog_table: boxed_u32_array::<128>(),
            registers: Registers {
                region_base: REGIONS,
                param_config: 1 << 21, // Type 2 (6 words)
                background_tag: 1 << 24,
                background_depth: bg_depth.to_bits(),
                half_offset: 3, // ISP + TSP pixel centres
                alpha_reference: 0x80,
                clamp_min: 0x0000_0000,
                clamp_max: 0xFFFF_FFFF,
                write_control: 6, // ARGB8888
                write_stride: tile_cols * 16,
                write_start: [FRAME, 0],
                clip_x: 0x07FF_0000,
                clip_y: 0x03FF_0000,
                ..Registers::default()
            },
            param_end: 0,
            tile_cols,
            tile_rows,
            tiles: (0..count).map(|_| [const { Vec::new() }; 5]).collect(),
            pre_sort_tiles: vec![false; count],
        };
        let max_x = u16::try_from(tile_cols * 32).unwrap_or(u16::MAX);
        let max_y = u16::try_from(tile_rows * 32).unwrap_or(u16::MAX);
        let _ = scene.store_flat_quad(0, REPLACE, [0, 0, max_x, max_y], bg_depth, bg_colour, false);
        scene
    }

    fn put_word(&mut self, addr32: u32, word: u32) {
        let place = view32_to_view64(addr32) as usize;
        self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }

    fn put_wide_u16(&mut self, offset: u32, word: u16) {
        let [lo, hi] = word.to_le_bytes();
        self.memory[(offset & (SIZE - 1)) as usize] = lo;
        self.memory[(offset.wrapping_add(1) & (SIZE - 1)) as usize] = hi;
    }

    fn put_wide_u8(&mut self, offset: u32, byte: u8) {
        self.memory[(offset & (SIZE - 1)) as usize] = byte;
    }

    fn append_params(&mut self, words: &[u32]) -> u32 {
        let start_word = self.param_end / 4;
        for &word in words {
            self.put_word(self.param_end, word);
            self.param_end += 4;
        }
        start_word
    }

    fn set_background_flat(&mut self, isp: u32, tsp: u32, bg_depth: f32, colour: u32) {
        self.param_end = 0;
        let max_x = u16::try_from(self.tile_cols * 32).unwrap_or(u16::MAX);
        let max_y = u16::try_from(self.tile_rows * 32).unwrap_or(u16::MAX);
        self.registers.background_depth = bg_depth.to_bits();
        let _ = self.store_flat_quad(isp, tsp, [0, 0, max_x, max_y], bg_depth, colour, false);
    }

    fn store_flat_quad(
        &mut self,
        isp: u32,
        tsp: u32,
        rect: [u16; 4],
        z: f32,
        colour: u32,
        shadow: bool,
    ) -> u32 {
        let [x0, y0, x1, y1] = rect.map(f32::from);
        let mut words = vec![isp, tsp, 0];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        let start = self.append_params(&words);
        0xA020_0000 | (u32::from(shadow) << 24) | start
    }

    fn store_flat_tri(
        &mut self,
        isp: u32,
        tsp: u32,
        corners: [(f32, f32); 3],
        z: f32,
        colour: u32,
        shadow: bool,
    ) -> u32 {
        let mut words = vec![isp, tsp, 0];
        for (x, y) in corners {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        let start = self.append_params(&words);
        0x8020_0000 | (u32::from(shadow) << 24) | start
    }

    fn store_gouraud_tri(
        &mut self,
        isp: u32,
        tsp: u32,
        verts: [(f32, f32, f32, u32); 3],
        shadow: bool,
    ) -> u32 {
        let mut words = vec![isp | GOURAUD, tsp, 0];
        for (x, y, z, col) in verts {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(col);
        }
        let start = self.append_params(&words);
        0x8020_0000 | (u32::from(shadow) << 24) | start
    }

    fn store_strip(
        &mut self,
        isp: u32,
        tsp: u32,
        mask: u32,
        verts: &[(f32, f32, f32, u32)],
    ) -> u32 {
        let mut words = vec![isp, tsp, 0];
        for &(x, y, z, col) in verts {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(col);
        }
        let start = self.append_params(&words);
        ((mask & 0x3F) << 25) | (1 << 21) | start
    }

    fn store_textured_quad(&mut self, desc: TexQuadSpec) -> u32 {
        let [x0, y0, x1, y1] = desc.rect.map(f32::from);
        let [u0, v0, u1, v1] = desc.uv;
        let skip = if desc.offset.is_some() { 4_u32 } else { 3_u32 };
        let mut words = vec![desc.isp, desc.tsp, desc.tex];
        for (x, y, u, v) in [
            (x0, y0, u0, v0),
            (x1, y0, u1, v0),
            (x1, y1, u1, v1),
            (x0, y1, u0, v1),
        ] {
            words.extend([x, y, desc.z, u, v].map(f32::to_bits));
            words.push(desc.base);
            if let Some(off) = desc.offset {
                words.push(off);
            }
        }
        let start = self.append_params(&words);
        0xA000_0000 | (u32::from(desc.shadow) << 24) | (skip << 21) | start
    }

    fn store_two_volume_quad(&mut self, desc: TwoVolQuadSpec) -> u32 {
        let [x0, y0, x1, y1] = desc.rect.map(f32::from);
        let mut words = vec![desc.isp, desc.tsp0, desc.tex0, desc.tsp1, desc.tex1];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, desc.z].map(f32::to_bits));
            words.push(desc.base0);
            words.push(desc.base1);
        }
        let start = self.append_params(&words);
        0xA120_0000 | start
    }

    fn store_modifier_tri(&mut self, isp: u32, corners: [(f32, f32); 3], z: f32) -> u32 {
        let mut words = vec![isp, 0, 0];
        for (x, y) in corners {
            words.extend([x, y, z].map(f32::to_bits));
        }
        let start = self.append_params(&words);
        0x8000_0000 | start
    }

    fn push_all(&mut self, list: usize, entry: u32) {
        for lists in &mut self.tiles {
            lists[list].push(entry);
        }
    }

    fn push_tile(&mut self, tile_idx: usize, list: usize, entry: u32) {
        self.tiles[tile_idx][list].push(entry);
    }

    fn finalize_regions(&mut self) {
        let tiles = self.tiles.clone();
        let total = tiles.len();
        let mut region_addr = REGIONS;
        let mut list_addr = LISTS;
        for (idx, lists) in tiles.into_iter().enumerate() {
            let idx_u32 = u32::try_from(idx).unwrap_or(0);
            let tx = idx_u32 % self.tile_cols;
            let ty = idx_u32 / self.tile_cols;
            let last = if idx + 1 == total { 1 << 31 } else { 0 };
            let pre_sort = if self.pre_sort_tiles[idx] { 1 << 29 } else { 0 };
            self.put_word(region_addr, last | pre_sort | (ty << 8) | (tx << 2));
            for (slot, items) in lists.into_iter().enumerate() {
                let slot_addr = region_addr + 4 + 4 * u32::try_from(slot).unwrap_or(0);
                if items.is_empty() {
                    self.put_word(slot_addr, 1 << 31);
                } else {
                    self.put_word(slot_addr, list_addr);
                    for word in items {
                        self.put_word(list_addr, word);
                        list_addr += 4;
                    }
                    self.put_word(list_addr, 0xF000_0000);
                    list_addr += 4;
                }
            }
            region_addr += 24;
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            memory: &self.memory,
            palette: &self.palette,
            fog_table: &self.fog_table,
            registers: self.registers,
        }
    }
}

fn render_pvr2_rgba8(snapshot: &Snapshot<'_>, width: u32, height: u32) -> Vec<u8> {
    let mut out_mem = snapshot.memory.to_vec();
    render(snapshot, &mut out_mem);
    frame_rgba8(snapshot, &out_mem, width, height)
}

/// The picture of a corpus scene in `out_mem`, as RGBA8.
fn frame_rgba8(snapshot: &Snapshot<'_>, out_mem: &[u8], width: u32, height: u32) -> Vec<u8> {
    let stride_bytes = snapshot.registers.write_stride * 8;
    let mut rgba8 = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for py in 0..height {
        for px in 0..width {
            let addr = FRAME + py * stride_bytes + px * 4;
            let place = view32_to_view64(addr) as usize;
            rgba8.extend_from_slice(&[
                out_mem[place + 2],
                out_mem[place + 1],
                out_mem[place],
                out_mem[place + 3],
            ]);
        }
    }
    rgba8
}

fn populate_fog_table(scene: &mut CorpusScene) {
    scene.registers.fog_table_colour = 0x00D0_E0F0;
    scene.registers.fog_vertex_colour = 0x00F0_8020;
    scene.registers.fog_density = 0x0000_8002; // density = 4.0
    for (idx, entry) in scene.fog_table.iter_mut().enumerate() {
        let this = u32::try_from((idx * 2).min(255)).unwrap_or(255);
        let next = u32::try_from((idx * 2 + 1).min(255)).unwrap_or(255);
        *entry = (this << 8) | next;
    }
}

// ---------------------------------------------------------------------------
// Corpus Scene 1: Opaque flat + Gouraud triangles/quads/strips + background.
// ---------------------------------------------------------------------------

fn build_opaque_flat_gouraud_strips_and_bg() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF00_0000);
    scene.registers.cull = 8.0_f32.to_bits();
    // Gouraud background plane across 64x32 with exact even per-pixel slopes
    // (dR/dx = 2.0, dG/dy = 2.0 -> every pixel centre lands on an exact integer).
    scene.param_end = 0;
    let _ = scene.store_gouraud_tri(
        0,
        REPLACE,
        [
            (0.0, 0.0, 0.25, 0xFF00_0040),
            (64.0, 0.0, 0.25, 0xFF80_0040),
            (0.0, 32.0, 0.25, 0xFF00_4040),
        ],
        false,
    );

    let strip = scene.store_strip(
        GREATER_OR_EQUAL | CULL_NEG,
        REPLACE,
        0b11_0000,
        &[
            (2.0, 2.0, 0.6, 0xFFE0_3020),
            (18.0, 2.0, 0.6, 0xFFE0_3020),
            (2.0, 18.0, 0.6, 0xFFE0_3020),
            (18.0, 18.0, 0.6, 0xFFE0_3020),
        ],
    );
    let culled_back = scene.store_flat_tri(
        ALWAYS | CULL_NEG,
        REPLACE,
        [(0.0, 0.0), (0.0, 32.0), (32.0, 0.0)],
        0.95,
        0xFFFF_00FF,
        false,
    );
    let culled_small = scene.store_flat_tri(
        ALWAYS | CULL_SMALL,
        REPLACE,
        [(1.0, 1.0), (3.0, 1.0), (1.0, 2.0)],
        0.95,
        0xFFFF_FFFF,
        false,
    );
    let flat_quad =
        scene.store_flat_quad(GREATER, REPLACE, [12, 12, 28, 28], 0.6, 0xFF20_D040, false);
    let no_zwrite = scene.store_flat_quad(
        GREATER_OR_EQUAL | Z_WRITE_DISABLE,
        REPLACE,
        [34, 2, 62, 18],
        0.75,
        0xFF30_50F0,
        false,
    );
    let behind_less =
        scene.store_flat_quad(LESS, REPLACE, [38, 6, 46, 14], 0.5, 0xFFF0_C010, false);
    let gouraud = scene.store_gouraud_tri(
        GREATER_OR_EQUAL,
        REPLACE,
        [
            (36.0, 12.0, 0.85, 0xFFE0_0000),
            (52.0, 12.0, 0.85, 0xFF00_E000),
            (52.0, 28.0, 0.85, 0xFF00_00E0),
        ],
        false,
    );

    for entry in [
        strip,
        culled_back,
        culled_small,
        flat_quad,
        no_zwrite,
        behind_less,
        gouraud,
    ] {
        scene.push_all(OPAQUE, entry);
    }
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 2: Punch-through with PT_ALPHA_REF + blending enabled.
// ---------------------------------------------------------------------------

fn build_punch_through_with_blend() -> CorpusScene {
    let mut scene = CorpusScene::new(1, 1, 0.25, 0xFF10_2030);
    scene.registers.alpha_reference = 0x80;
    let tex_base = 0x0001_0000_u32;
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            // Checkerboard: 0x92E4 (alpha 0x99 >= 0x80 passes), 0x4F00 (alpha 0x44 fails).
            let word = if (tx ^ ty) & 1 == 0 { 0x92E4 } else { 0x4F00 };
            scene.put_wide_u16(tex_base + 2 * twiddled_index(tx, ty, 3, 3), word);
        }
    }

    let backdrop =
        scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 32, 32], 0.375, 0xFF20_3050, false);
    scene.push_all(OPAQUE, backdrop);

    // Textured punch-through with ALPHA_BLEND enabled (regression for fix #1:
    // visible PT pixels must force alpha=255 before blending!).
    let pt_tex_blend = scene.store_textured_quad(TexQuadSpec {
        isp: TEXTURED,
        tsp: ALPHA_BLEND,
        tex: ARGB4444 | (tex_base / 8),
        rect: [0, 0, 16, 32],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.75,
        base: 0xFFFF_FFFF,
        offset: None,
        shadow: false,
    });
    // Untextured punch-through with alpha == PT_ALPHA_REF (0x80) and ALPHA_BLEND enabled.
    let pt_flat_blend =
        scene.store_flat_quad(0, ALPHA_BLEND, [12, 4, 30, 26], 0.6, 0x80E0_6020, false);
    // Untextured punch-through with alpha < PT_ALPHA_REF (0x7F) -> discarded.
    let pt_discard =
        scene.store_flat_quad(0, ALPHA_BLEND, [16, 0, 32, 16], 0.9, 0x7FFF_FFFF, false);
    for entry in [pt_tex_blend, pt_flat_blend, pt_discard] {
        scene.push_all(PUNCH_THROUGH, entry);
    }
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 3: All texture formats + mip-map LOD level selection.
// ---------------------------------------------------------------------------

fn populate_format_textures(scene: &mut CorpusScene) {
    scene.registers.palette_control = 3; // ARGB8888
    scene.registers.texture_control = 2; // stride = 64 texels
    scene.palette[3 * 16 + 2] = 0xFF12_A0F0;
    scene.palette[3 * 16 + 9] = 0xFFE8_4411;
    scene.palette[256 + 10] = 0xFF33_CC66;
    scene.palette[256 + 200] = 0xFFCC_3399;

    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            // ARGB1555 raster (0x10000), RGB565 twiddled (0x20000), ARGB4444 twiddled (0x90000).
            let w1555 = if tx < 4 { 0xFC00 } else { 0x83E0 };
            scene.put_wide_u16(0x0001_0000 + 2 * (ty * 8 + tx), w1555);
            let tw = twiddled_index(tx, ty, 3, 3);
            let w565 = if ty < 4 { 0x001F } else { 0xFFE0 };
            scene.put_wide_u16(0x0002_0000 + 2 * tw, w565);
            let w4444 = if (tx + ty) & 1 == 0 { 0xF94C } else { 0xF4C9 };
            scene.put_wide_u16(0x0009_0000 + 2 * tw, w4444);
            // PAL8 twiddled (0x40000).
            scene.put_wide_u8(0x0004_0000 + tw, if tx < 4 { 10 } else { 200 });
            // Strided ARGB4444 (0x60000, stride 64).
            let wstr = if ty < 4 { 0xF842 } else { 0xF248 };
            scene.put_wide_u16(0x0006_0000 + 2 * (ty * 64 + tx), wstr);
            // YUV422 twiddled (0x70000).
            let yuv = if ty < 4 {
                u16::from_le_bytes([128, if tx & 1 == 0 { 200 } else { 100 }])
            } else if tx & 1 == 0 {
                u16::from_le_bytes([192, 128])
            } else {
                u16::from_le_bytes([64, 160])
            };
            scene.put_wide_u16(0x0007_0000 + 2 * tw, yuv);
        }
    }

    // PAL4 twiddled bank 3 (0x30000).
    let mut pal4 = [0_u8; 32];
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let idx = twiddled_index(tx, ty, 3, 3);
            let nib = if (tx + ty) & 1 == 0 { 2_u8 } else { 9_u8 };
            pal4[(idx >> 1) as usize] |= nib << (4 * (idx & 1));
        }
    }
    for (i, &byte) in pal4.iter().enumerate() {
        scene.put_wide_u8(0x0003_0000 + u32::try_from(i).unwrap_or(0), byte);
    }

    // VQ twiddled ARGB4444 (0x50000).
    let cb = 0x0005_0000 + vq_codebook_offset(7);
    for (slot, word) in [0xFA24_u16, 0xF2A4, 0xF24A, 0xFAA2].into_iter().enumerate() {
        scene.put_wide_u16(cb + u32::try_from(slot).unwrap_or(0) * 2, word);
    }
    for idx in 0..16_u32 {
        scene.put_wide_u8(0x0005_0000 + VQ_CODEBOOK_BYTES + idx, 7);
    }

    // Mip-mapped 16x16 ARGB4444 (0x80000): distinct colour per level.
    for (log_side, word) in [
        (4_u32, 0xF48C_u16), // level 0 (16x16)
        (3, 0xF0F0),         // level 1 (8x8)
        (2, 0xF00F),         // level 2 (4x4)
        (1, 0xFFF0),         // level 3 (2x2)
        (0, 0xFFFF),         // level 4 (1x1)
    ] {
        let side = 1_u32 << log_side;
        let off = 0x0008_0000 + level_byte_offset(log_side, PixelFormat::Argb4444);
        for idx in 0..(side * side) {
            scene.put_wide_u16(off + 2 * idx, word);
        }
    }
}

fn build_textures_formats_and_mipmap() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF00_0000);
    populate_format_textures(&mut scene);
    let mip_tex = MIP_MAPPED | ARGB4444 | (0x0008_0000 / 8);
    let mip_tsp = REPLACE | MIP_D_ONE | tex_size(1, 1);

    let quads: [([u16; 4], u32, u32); 10] = [
        ([0, 0, 16, 16], REPLACE, RASTER | (0x0001_0000 / 8)),
        ([16, 0, 32, 16], REPLACE, RGB565 | (0x0002_0000 / 8)),
        (
            [32, 0, 48, 16],
            REPLACE,
            PALETTE4 | (3 << 21) | (0x0003_0000 / 8),
        ),
        (
            [48, 0, 64, 16],
            REPLACE,
            PALETTE8 | (1 << 25) | (0x0004_0000 / 8),
        ),
        ([0, 16, 16, 32], REPLACE, VQ | ARGB4444 | (0x0005_0000 / 8)),
        (
            [16, 16, 32, 32],
            REPLACE,
            RASTER | STRIDE | ARGB4444 | (0x0006_0000 / 8),
        ),
        ([32, 16, 48, 32], REPLACE, YUV422 | (0x0007_0000 / 8)),
        // Minified 16x16 mip-mapped texture onto 8x8 -> selects mip level 1!
        ([48, 16, 56, 24], mip_tsp, mip_tex),
        // Minified 16x16 mip-mapped texture onto 4x4 -> selects mip level 2!
        ([56, 16, 60, 20], mip_tsp, mip_tex),
        // Twiddled ARGB4444 non-mipmapped.
        ([48, 24, 64, 32], REPLACE, ARGB4444 | (0x0009_0000 / 8)),
    ];
    for (rect, tsp, tex) in quads {
        let entry = scene.store_textured_quad(TexQuadSpec {
            isp: ALWAYS | TEXTURED,
            tsp,
            tex,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
            shadow: false,
        });
        scene.push_all(OPAQUE, entry);
    }
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 4: U/V clamp/flip/repeat + nearest & bilinear filtering.
// ---------------------------------------------------------------------------

struct AddressingQuad {
    rect: [u16; 4],
    isp: u32,
    tsp: u32,
    uv: [f32; 4],
    base: u32,
    offset: Option<u32>,
}

fn build_textures_addressing_and_filtering() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF00_0000);
    scene.registers.half_offset = 7; // ISP + TSP pixel centres + texel centre
    // Non-opaque ARGB4444 texels (alpha nibble 0x7 -> 0x77) so IGNORE_TEX_ALPHA
    // produces a genuinely distinct alpha channel (0xFF vs 0x77).
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let word = match (tx < 4, ty < 4) {
                (true, true) => 0x7F00,
                (false, true) => 0x70F0,
                (true, false) => 0x700F,
                (false, false) => 0x7FF0,
            };
            scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), word);
        }
    }
    let tex = ARGB4444 | (0x0001_0000 / 8);

    let quads = [
        // Repeat U/V + Nearest (Point).
        AddressingQuad {
            rect: [0, 0, 16, 32],
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE,
            uv: [0.0, 0.0, 2.0, 2.0],
            base: 0xFFFF_FFFF,
            offset: None,
        },
        // Clamp U/V + Bilinear.
        AddressingQuad {
            rect: [16, 0, 32, 32],
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE | CLAMP_U | CLAMP_V | BILINEAR,
            uv: [0.0, 0.0, 2.0, 2.0],
            base: 0xFFFF_FFFF,
            offset: None,
        },
        // Flip (Mirror) U/V + Nearest.
        AddressingQuad {
            rect: [32, 0, 48, 32],
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE | FLIP_U | FLIP_V,
            uv: [0.0, 0.0, 2.0, 2.0],
            base: 0xFFFF_FFFF,
            offset: None,
        },
        // Clamp U + Repeat V + Bilinear + Modulate + Offset + IgnoreTextureAlpha.
        AddressingQuad {
            rect: [48, 0, 64, 32],
            isp: ALWAYS | TEXTURED | OFFSET,
            tsp: REPLACE | SHADE_MODULATE | IGNORE_TEX_ALPHA | CLAMP_U | BILINEAR,
            uv: [0.0, 0.0, 2.0, 2.0],
            base: 0xFF80_8080,
            offset: Some(0x0010_2030),
        },
    ];

    for quad in quads {
        let entry = scene.store_textured_quad(TexQuadSpec {
            isp: quad.isp,
            tsp: quad.tsp,
            tex,
            rect: quad.rect,
            uv: quad.uv,
            z: 0.5,
            base: quad.base,
            offset: quad.offset,
            shadow: false,
        });
        scene.push_all(OPAQUE, entry);
    }
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 5: Translucent pre-sort (submission order) & auto-sort.
// ---------------------------------------------------------------------------

fn build_translucent_presort_and_autosort() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF10_2030);
    scene.pre_sort_tiles[0] = false; // Auto-sort
    scene.pre_sort_tiles[1] = true; // Pre-sort

    let blocker = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [16, 16, 30, 30],
        0.6,
        0xFF30_4050,
        false,
    );
    scene.push_tile(0, OPAQUE, blocker);

    let pt = scene.store_flat_quad(
        0,
        REPLACE | USE_ALPHA,
        [0, 16, 16, 32],
        0.55,
        0xC020_8040,
        false,
    );
    scene.push_tile(0, PUNCH_THROUGH, pt);

    let front = scene.store_flat_tri(
        0,
        ALPHA_BLEND,
        [(2.0, 2.0), (24.0, 3.0), (10.0, 27.0)],
        0.8,
        0x80E0_2020,
        false,
    );
    let mid_first = scene.store_flat_quad(0, ALPHA_BLEND, [4, 4, 28, 28], 0.55, 0x8020_E020, false);
    let mid_second =
        scene.store_flat_quad(0, ALPHA_BLEND, [8, 8, 26, 26], 0.55, 0x8020_20E0, false);
    let back = scene.store_flat_quad(0, ALPHA_BLEND, [0, 0, 32, 32], 0.4, 0x80E0_E020, false);
    for entry in [front, mid_first, mid_second, back] {
        scene.push_tile(0, TRANSLUCENT, entry);
    }

    let pre_near_noz = scene.store_flat_quad(
        GREATER_OR_EQUAL | Z_WRITE_DISABLE,
        ALPHA_BLEND,
        [34, 2, 62, 30],
        0.8,
        0x80F0_4020,
        false,
    );
    let pre_far = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        ALPHA_BLEND,
        [36, 4, 60, 28],
        0.5,
        0x8020_D060,
        false,
    );
    let pre_mid = scene.store_flat_quad(
        GREATER,
        ALPHA_BLEND,
        [40, 8, 56, 24],
        0.65,
        0x8040_60F0,
        false,
    );
    let pre_behind = scene.store_flat_quad(
        GREATER,
        ALPHA_BLEND,
        [42, 10, 54, 22],
        0.6,
        0xC0FF_FF00,
        false,
    );
    for entry in [pre_near_noz, pre_far, pre_mid, pre_behind] {
        scene.push_tile(1, TRANSLUCENT, entry);
    }
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 6: Modifier volumes — opaque & translucent, cheap-shadow &
// two-volume (INSIDE / OUTSIDE).
// ---------------------------------------------------------------------------

fn build_modifier_volumes_cheap_shadow() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF20_3040);
    // Cheap shadow mode: bit 8 = 1, intensity = 0x80 (0.5x).
    scene.registers.shadow_scale = 0x0180;
    scene.registers.cull = 4.0_f32.to_bits();

    // Tile 0: Opaque shadow-affected quad + inclusion + exclusion + culled closing tri.
    let op_shadowed = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [2, 2, 30, 30],
        0.5,
        0xFFE0_A060,
        true,
    );
    let op_plain = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [22, 22, 30, 30],
        0.625,
        0xFF40_C0E0,
        false,
    );
    scene.push_tile(0, OPAQUE, op_shadowed);
    scene.push_tile(0, OPAQUE, op_plain);

    let inc_a = scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (28.0, 4.0), (28.0, 27.0)], 0.75);
    let inc_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(4.0, 4.0), (28.0, 27.0), (4.0, 27.0)],
        0.75,
    );
    let exc_a =
        scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (28.0, 4.0), (28.0, 19.0)], 0.875);
    let exc_b = scene.store_modifier_tri(
        VOL_OUTSIDE_LAST,
        [(4.0, 4.0), (28.0, 19.0), (4.0, 19.0)],
        0.875,
    );
    let small_v0 =
        scene.store_modifier_tri(VOL_NORMAL, [(4.0, 22.0), (12.0, 22.0), (12.0, 27.0)], 0.875);
    let culled_close = scene.store_modifier_tri(
        VOL_INSIDE_LAST | CULL_SMALL,
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)],
        0.875,
    );
    for entry in [inc_a, inc_b, exc_a, exc_b, small_v0, culled_close] {
        scene.push_tile(0, OPAQUE_MOD, entry);
    }

    // Tile 1: Translucent two-layer cheap shadow (volume at 0.625 between 0.4375 & 0.75).
    let tr_back = scene.store_flat_quad(0, ALPHA_BLEND, [34, 4, 62, 28], 0.4375, 0xA0E0_4040, true);
    let tr_front = scene.store_flat_quad(0, ALPHA_BLEND, [40, 8, 56, 24], 0.75, 0x8040_E040, true);
    scene.push_tile(1, TRANSLUCENT, tr_back);
    scene.push_tile(1, TRANSLUCENT, tr_front);
    let tmod_a =
        scene.store_modifier_tri(VOL_NORMAL, [(36.0, 4.0), (60.0, 4.0), (60.0, 27.0)], 0.625);
    let tmod_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(36.0, 4.0), (60.0, 27.0), (36.0, 27.0)],
        0.625,
    );
    scene.push_tile(1, TRANSLUCENT_MOD, tmod_a);
    scene.push_tile(1, TRANSLUCENT_MOD, tmod_b);

    scene.finalize_regions();
    scene
}

fn build_modifier_volumes_two_volume() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 2, 0.25, 0xFF10_1820);
    scene.registers.shadow_scale = 0x0000; // Two-volume mode

    // Tile 0 (0..32, 0..32): Opaque two-volume quad with inclusion + exclusion.
    let op_two_vol = scene.store_two_volume_quad(TwoVolQuadSpec {
        isp: GREATER_OR_EQUAL,
        tsp0: REPLACE,
        tex0: 0,
        tsp1: REPLACE,
        tex1: 0,
        rect: [2, 2, 30, 30],
        z: 0.5,
        base0: 0xFFD0_2020,
        base1: 0xFF20_F0F0,
    });
    scene.push_tile(0, OPAQUE, op_two_vol);
    let inc_a = scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (28.0, 4.0), (28.0, 27.0)], 0.8);
    let inc_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(4.0, 4.0), (28.0, 27.0), (4.0, 27.0)],
        0.8,
    );
    let exc_a = scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (28.0, 4.0), (28.0, 17.0)], 0.85);
    let exc_b = scene.store_modifier_tri(
        VOL_OUTSIDE_LAST,
        [(4.0, 4.0), (28.0, 17.0), (4.0, 17.0)],
        0.85,
    );
    for entry in [inc_a, inc_b, exc_a, exc_b] {
        scene.push_tile(0, OPAQUE_MOD, entry);
    }

    populate_modifier_translucent_tiles(&mut scene);
    scene.finalize_regions();
    scene
}

fn populate_modifier_translucent_tiles(scene: &mut CorpusScene) {
    // Tile 1 (32..64, 0..32): Translucent two-volume quad (Area 0 alpha yellow,
    // Area 1 additive magenta) with translucent modifier volume.
    let tr_two_vol = scene.store_two_volume_quad(TwoVolQuadSpec {
        isp: 0,
        tsp0: ALPHA_BLEND,
        tex0: 0,
        tsp1: ADDITIVE_BLEND,
        tex1: 0,
        rect: [34, 2, 62, 30],
        z: 0.5,
        base0: 0x80E0_D020,
        base1: 0xFF80_1090,
    });
    scene.push_tile(1, TRANSLUCENT, tr_two_vol);
    let tmod_a =
        scene.store_modifier_tri(VOL_NORMAL, [(40.0, 6.0), (56.0, 6.0), (56.0, 25.0)], 0.75);
    let tmod_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(40.0, 6.0), (56.0, 25.0), (40.0, 25.0)],
        0.75,
    );
    scene.push_tile(1, TRANSLUCENT_MOD, tmod_a);
    scene.push_tile(1, TRANSLUCENT_MOD, tmod_b);

    // Tile 2 (0..32, 32..64): Two-layer translucent with volume between layers.
    let tr_back = scene.store_two_volume_quad(TwoVolQuadSpec {
        isp: 0,
        tsp0: ALPHA_BLEND,
        tex0: 0,
        tsp1: ALPHA_BLEND,
        tex1: 0,
        rect: [2, 34, 30, 62],
        z: 0.4375,
        base0: 0xA0E0_3030,
        base1: 0xA020_E0E0,
    });
    let tr_front = scene.store_two_volume_quad(TwoVolQuadSpec {
        isp: 0,
        tsp0: ALPHA_BLEND,
        tex0: 0,
        tsp1: ALPHA_BLEND,
        tex1: 0,
        rect: [8, 40, 24, 56],
        z: 0.75,
        base0: 0x8040_E040,
        base1: 0x80FF_FF00,
    });
    scene.push_tile(2, TRANSLUCENT, tr_back);
    scene.push_tile(2, TRANSLUCENT, tr_front);
    let mid_vol_a =
        scene.store_modifier_tri(VOL_NORMAL, [(4.0, 36.0), (28.0, 36.0), (28.0, 59.0)], 0.625);
    let mid_vol_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(4.0, 36.0), (28.0, 59.0), (4.0, 59.0)],
        0.625,
    );
    scene.push_tile(2, TRANSLUCENT_MOD, mid_vol_a);
    scene.push_tile(2, TRANSLUCENT_MOD, mid_vol_b);

    // Tile 3 (32..64, 32..64): Unshadowed opaque control quad (shadow = false).
    let unshadowed = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [36, 36, 60, 60],
        0.5,
        0xFF50_90D0,
        false,
    );
    scene.push_tile(3, OPAQUE, unshadowed);
}

// ---------------------------------------------------------------------------
// Corpus Scene 7: All 4 fog modes (LookUp, PerVertex, LookUp2, Disable).
// ---------------------------------------------------------------------------

fn build_fog_all_four_modes() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF10_2030);
    populate_fog_table(&mut scene);

    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xFFFF);
        }
    }
    let white_tex = ARGB4444 | (0x0001_0000 / 8);

    let fog_disable =
        scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 16, 32], 0.5, 0xFFE0_3020, false);
    let fog_lookup =
        scene.store_flat_quad(ALWAYS, SRC_ONE, [16, 0, 32, 32], 0.75, 0xFFE0_3020, false);
    let fog_per_vertex = scene.store_textured_quad(TexQuadSpec {
        isp: ALWAYS | TEXTURED | OFFSET,
        tsp: SRC_ONE | FOG_VERTEX | SHADE_MODULATE,
        tex: white_tex,
        rect: [32, 0, 48, 32],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.5,
        base: 0xFF20_A040,
        offset: Some(0xA010_0804),
        shadow: false,
    });
    let fog2_backdrop =
        scene.store_flat_quad(ALWAYS, REPLACE, [48, 0, 64, 32], 0.4, 0xFF20_C040, false);
    let fog_lookup2 = scene.store_flat_quad(
        0,
        SRC_ALPHA | DST_INV_SRC_ALPHA | FOG_TABLE2 | USE_ALPHA,
        [48, 0, 64, 32],
        0.9,
        0xFF10_1010,
        false,
    );

    for entry in [fog_disable, fog_lookup, fog_per_vertex, fog2_backdrop] {
        scene.push_all(OPAQUE, entry);
    }
    scene.push_all(TRANSLUCENT, fog_lookup2);
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 8: All 8 src & dst blend factors + secondary accum + offset.
// ---------------------------------------------------------------------------

fn build_blend_all_factors_and_offset() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 2, 0.25, 0xFF20_4060);
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xF8A6);
        }
    }
    let tex = ARGB4444 | (0x0001_0000 / 8);

    // Tile 0 & Tile 1: backdrop with non-trivial alpha 0x60 so DstAlpha/InvDstAlpha differ.
    let backdrop = scene.store_flat_quad(
        ALWAYS,
        REPLACE | USE_ALPHA,
        [0, 0, 64, 32],
        0.4,
        0x6080_A0C0,
        false,
    );
    scene.push_tile(0, OPAQUE, backdrop);
    scene.push_tile(1, OPAQUE, backdrop);

    // Exercise ALL 8 source factors and ALL 8 destination factors across 8 patches:
    let blend_patches: [([u16; 4], u32, u32); 8] = [
        ([0, 0, 16, 16], SRC_ZERO | DST_ZERO, 0x80E0_4020),
        ([16, 0, 32, 16], SRC_ONE | DST_ONE, 0x8040_6080),
        ([0, 16, 16, 32], SRC_OTHER | DST_OTHER, 0x80C0_6040),
        ([16, 16, 32, 32], SRC_INV_OTHER | DST_INV_OTHER, 0x8040_90E0),
        ([32, 0, 48, 16], SRC_ALPHA | DST_SRC_ALPHA, 0x90D0_5030),
        (
            [48, 0, 64, 16],
            SRC_INV_SRC_ALPHA | DST_INV_SRC_ALPHA,
            0x9030_90D0,
        ),
        ([32, 16, 48, 32], SRC_DST_ALPHA | DST_DST_ALPHA, 0xA0E0_3050),
        (
            [48, 16, 64, 32],
            SRC_INV_DST_ALPHA | DST_INV_DST_ALPHA,
            0xA050_E030,
        ),
    ];
    for (idx, (rect, factors, col)) in blend_patches.into_iter().enumerate() {
        let entry = scene.store_flat_quad(0, factors | NO_FOG | USE_ALPHA, rect, 0.625, col, false);
        let tile = usize::from(idx >= 4);
        scene.push_tile(tile, TRANSLUCENT, entry);
    }

    populate_secondary_and_offset_tiles(&mut scene, tex);
    scene.finalize_regions();
    scene
}

fn populate_secondary_and_offset_tiles(scene: &mut CorpusScene, tex: u32) {
    // Tile 2 (0..32, 32..64): Secondary accumulation buffer write (DST_SELECT)
    // followed by read (SRC_SELECT).
    let to_sec = scene.store_flat_quad(
        ALWAYS,
        SRC_ONE | DST_SELECT | NO_FOG | USE_ALPHA,
        [0, 32, 32, 64],
        0.5,
        0x90D0_5030,
        false,
    );
    scene.push_tile(2, OPAQUE, to_sec);
    let primary_base =
        scene.store_flat_quad(0, REPLACE, [0, 32, 32, 64], 0.625, 0xFF20_40A0, false);
    let from_sec = scene.store_flat_quad(
        0,
        SRC_ALPHA | DST_INV_SRC_ALPHA | SRC_SELECT | NO_FOG | USE_ALPHA,
        [0, 32, 32, 64],
        0.75,
        0xFF00_0000,
        false,
    );
    scene.push_tile(2, TRANSLUCENT, primary_base);
    scene.push_tile(2, TRANSLUCENT, from_sec);

    // Tile 3 (32..64, 32..64): Textured + Offset specular colour.
    let offset_quad = scene.store_textured_quad(TexQuadSpec {
        isp: ALWAYS | TEXTURED | OFFSET,
        tsp: REPLACE | SHADE_MODULATE,
        tex,
        rect: [34, 34, 62, 62],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.625,
        base: 0xFF90_A0B0,
        offset: Some(0x0040_3020),
        shadow: false,
    });
    scene.push_tile(3, OPAQUE, offset_quad);
}

// ---------------------------------------------------------------------------
// Corpus Scene 9: Colour clamp (CLAMP_MIN / CLAMP_MAX).
// ---------------------------------------------------------------------------

fn build_colour_clamp_scene() -> CorpusScene {
    let mut scene = CorpusScene::new(1, 1, 0.25, 0xFF00_0000);
    // Normal bounds on A/R/G; inverted bounds on B (min=0xB0 > max=0x60 -> min wins!).
    scene.registers.clamp_min = 0x4020_30B0;
    scene.registers.clamp_max = 0xD0C0_A060;
    scene.set_background_flat(0, REPLACE | COLOUR_CLAMP | USE_ALPHA, 0.25, 0x2010_E080);

    let clamped = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | COLOUR_CLAMP | USE_ALPHA,
        [4, 4, 28, 16],
        0.5,
        0xF0F0_10FF,
        false,
    );
    let unclamped = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [4, 18, 28, 30],
        0.5,
        0xF0F0_1020,
        false,
    );
    scene.push_all(OPAQUE, clamped);
    scene.push_all(OPAQUE, unclamped);
    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// Corpus Scene 10: Multi-pass RTT (dither + Y_COEFF filter + invalidation).
// ---------------------------------------------------------------------------

fn build_rtt_pass1_dither_filter_scene() -> CorpusScene {
    // 32x64 source reduced 2:1 vertically via SCALER_CTL=0x800 & Y_COEFF=0x8040
    // with 4x4 Bayer dithering into 32x32 ARGB4444 wide VRAM at 0x0004_0000.
    let mut pass = CorpusScene::new(1, 2, 0.25, 0x8013_3779);
    pass.registers.write_control = 2 | (1 << 3); // ARGB4444 + fb_dither
    pass.registers.write_stride = 8; // 64 bytes/row = 32 px * 2 bytes
    pass.registers.write_start = [RTT_WIDE_ADDR, 0];
    pass.registers.scaler = 0x0000_0800; // 2.0 vertical step -> 64 -> 32 lines
    pass.registers.y_coeff = 0x0000_8040; // middle=128/256, outer=64/256

    // Unrelated resident texture at 0x0001_0000.
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            pass.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xF0F0);
        }
    }
    // Stale pattern in RTT destination region prior to Pass 1 writeback.
    for offset in (0..32 * 32 * 2_u32).step_by(2) {
        pass.put_wide_u16(RTT_TEX_OFFSET + offset, 0xAAAA);
    }

    let upper = pass.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [2, 2, 30, 30],
        0.6,
        0xFFE7_5B3D,
        false,
    );
    let lower = pass.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [4, 34, 28, 62],
        0.7,
        0xB03B_C5F1,
        false,
    );
    pass.push_all(OPAQUE, upper);
    pass.push_all(OPAQUE, lower);
    pass.finalize_regions();
    pass
}

fn build_rtt_pass2_sample_scene(vram_after_pass1: &[u8]) -> CorpusScene {
    let mut pass = CorpusScene::new(1, 1, 0.25, 0xFF00_0000);
    let rtt_bytes = 32 * 32 * 2_usize;
    let start = RTT_TEX_OFFSET as usize;
    pass.memory[start..start + rtt_bytes]
        .copy_from_slice(&vram_after_pass1[start..start + rtt_bytes]);

    let sample_quad = pass.store_textured_quad(TexQuadSpec {
        isp: ALWAYS | TEXTURED,
        tsp: REPLACE | SHADE_MODULATE_ALPHA | tex_size(2, 2),
        tex: RASTER | ARGB4444 | (RTT_TEX_OFFSET / 8),
        rect: [0, 0, 32, 32],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.5,
        base: 0xFFFF_FFFF,
        offset: None,
        shadow: false,
    });
    pass.push_all(OPAQUE, sample_quad);
    pass.finalize_regions();
    pass
}

// ---------------------------------------------------------------------------
// Corpus Scene 11: Combined multi-feature scene (opaque + textured + Gouraud
// + punch-through + translucent auto-sort + modifier volumes + fog + clamp).
// ---------------------------------------------------------------------------

fn build_combined_multi_feature_scene() -> CorpusScene {
    let mut scene = CorpusScene::new(2, 1, 0.25, 0xFF18_2838);
    scene.registers.alpha_reference = 0x80;
    scene.registers.shadow_scale = 0x0180; // Cheap shadow 0.5x
    scene.registers.clamp_min = 0x2018_2028;
    scene.registers.clamp_max = 0xF0E8_E0D8;
    populate_fog_table(&mut scene);

    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let tw = twiddled_index(tx, ty, 3, 3);
            let pt_word = if (tx ^ ty) & 1 == 0 { 0xA4E8 } else { 0x4F00 };
            scene.put_wide_u16(0x0001_0000 + 2 * tw, pt_word);
            let op_word = if tx < 4 { 0xF800 } else { 0x07E0 };
            scene.put_wide_u16(0x0002_0000 + 2 * tw, op_word);
        }
    }

    // Opaque textured + colour-clamped + shadow-enabled backdrop.
    let op_tex = scene.store_textured_quad(TexQuadSpec {
        isp: GREATER_OR_EQUAL | TEXTURED,
        tsp: REPLACE | SHADE_MODULATE | COLOUR_CLAMP,
        tex: RGB565 | (0x0002_0000 / 8),
        rect: [2, 2, 62, 30],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.4375,
        base: 0xFFD0_D0D0,
        offset: None,
        shadow: true,
    });
    // Opaque Gouraud + LookUpTable fogged + shadow-enabled triangle.
    let op_gouraud_fog = scene.store_gouraud_tri(
        GREATER_OR_EQUAL,
        SRC_ONE, // LookUpTable fog
        [
            (4.0, 4.0, 0.5, 0xFFE0_2020),
            (20.0, 4.0, 0.5, 0xFF20_E020),
            (4.0, 20.0, 0.5, 0xFF20_20E0),
        ],
        true,
    );
    scene.push_all(OPAQUE, op_tex);
    scene.push_all(OPAQUE, op_gouraud_fog);

    populate_combined_pt_translucent_and_volumes(&mut scene);
    scene.finalize_regions();
    scene
}

fn populate_combined_pt_translucent_and_volumes(scene: &mut CorpusScene) {
    // Punch-through textured with PT_ALPHA_REF + blending enabled + shadow.
    let pt_quad = scene.store_textured_quad(TexQuadSpec {
        isp: TEXTURED,
        tsp: ALPHA_BLEND | SHADE_MODULATE,
        tex: ARGB4444 | (0x0001_0000 / 8),
        rect: [16, 6, 48, 26],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.625,
        base: 0xFFFF_FFFF,
        offset: None,
        shadow: true,
    });
    scene.push_all(PUNCH_THROUGH, pt_quad);

    // Opaque modifier volume casting cheap shadow over opaque & punch-through.
    let omod_a =
        scene.store_modifier_tri(VOL_NORMAL, [(8.0, 8.0), (56.0, 8.0), (56.0, 23.0)], 0.875);
    let omod_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(8.0, 8.0), (56.0, 23.0), (8.0, 23.0)],
        0.875,
    );
    scene.push_all(OPAQUE_MOD, omod_a);
    scene.push_all(OPAQUE_MOD, omod_b);

    // Auto-sorted translucent: front submitted first (z=0.75, clamped), back
    // submitted second (z=0.5625, table-fogged).
    let tr_front = scene.store_flat_quad(
        0,
        ALPHA_BLEND | COLOUR_CLAMP,
        [20, 4, 58, 28],
        0.75,
        0x80F0_40C0,
        true,
    );
    let tr_back = scene.store_flat_quad(
        0,
        SRC_ALPHA | DST_INV_SRC_ALPHA | USE_ALPHA, // LookUpTable fog
        [6, 4, 44, 28],
        0.5625,
        0x9040_C0F0,
        true,
    );
    scene.push_all(TRANSLUCENT, tr_front);
    scene.push_all(TRANSLUCENT, tr_back);

    // Translucent modifier volume at z=0.6875 (shadows tr_back, not tr_front!).
    let tmod_a = scene.store_modifier_tri(
        VOL_NORMAL,
        [(12.0, 10.0), (52.0, 10.0), (52.0, 25.0)],
        0.6875,
    );
    let tmod_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(12.0, 10.0), (52.0, 25.0), (12.0, 25.0)],
        0.6875,
    );
    scene.push_all(TRANSLUCENT_MOD, tmod_a);
    scene.push_all(TRANSLUCENT_MOD, tmod_b);
}

#[test]
fn worker_bands_match_the_same_reference_including_rtt() {
    for workers in [1, 2, 3, 4] {
        let report = run_with_workers(&NullMetalProbe, workers).unwrap();
        assert_eq!(report.total_scenes(), 12);
        assert!(
            report.parity_report().all_exact() && report.all_exact(),
            "{workers}: {report}"
        );
    }
}

#[test]
fn hot_frames_reuse_all_levels_until_their_vram_page_changes() {
    let mut scene = build_textures_formats_and_mipmap();
    let mut atlas = GpuTextureAtlas::new();
    let config = TranslateConfig::native(64, 32);
    let bind = |scene: &CorpusScene, atlas: &mut GpuTextureAtlas| {
        translate_snapshot_with_atlas(&scene.snapshot(), config, atlas).unwrap();
    };
    bind(&scene, &mut atlas);
    let cold = atlas.stats();
    assert_eq!(cold.mip_chains, 1);
    assert!(cold.mip_levels_uploaded > 1);
    assert_eq!(cold.uploaded_bytes, cold.rgba_bytes as u64);
    for _ in 0..32 {
        bind(&scene, &mut atlas);
    }
    let hot = atlas.stats();
    assert_eq!(hot.texture_decodes, cold.texture_decodes);
    assert!(hot.texture_hits >= 32 * cold.texture_decodes);
    assert_eq!(hot.uploaded_bytes, cold.uploaded_bytes);
    let touched = 0x0008_0000 + level_byte_offset(4, PixelFormat::Argb4444);
    scene.put_wide_u16(touched, 0xF123);
    atlas.invalidate_vram_range(touched, 2);
    assert_eq!(atlas.stats().invalidations, 1);
    assert!(atlas.stats().rgba_bytes < cold.rgba_bytes);
    bind(&scene, &mut atlas);
    let fresh = atlas.stats();
    assert_eq!(fresh.texture_decodes, cold.texture_decodes + 1);
    assert_eq!(fresh.mip_chains, 2);
    let mip = atlas.entries().find(|entry| entry.mip_levels > 1).unwrap();
    assert_eq!(mip.pixel(0, 0), Some([0x11, 0x22, 0x33, 0xff]));
    assert_eq!(fresh.rgba_bytes, cold.rgba_bytes);
    atlas.invalidate_all();
    assert_eq!(atlas.stats().rgba_bytes, 0);
}

/// Frozen 640×480 workload for the Dreamcast speed census. One textured
/// quad per tile, alternating raster, twiddled and mipmapped materials.
pub struct CensusScene(CorpusScene);

impl CensusScene {
    pub const SIZE: [u32; 2] = [640, 480];

    #[must_use]
    pub fn textured() -> Self {
        let mut scene = CorpusScene::new(20, 15, 0.25, 0xff00_0000);
        populate_format_textures(&mut scene);
        let materials = [
            (REPLACE, RASTER | (0x0001_0000 / 8)),
            (REPLACE, RGB565 | (0x0002_0000 / 8)),
            (
                REPLACE | MIP_D_ONE | tex_size(1, 1),
                MIP_MAPPED | ARGB4444 | (0x0008_0000 / 8),
            ),
        ];
        for y in 0..15_u16 {
            for x in 0..20_u16 {
                let (tsp, tex) = materials[usize::from((x + y) % 3)];
                let entry = scene.store_textured_quad(TexQuadSpec {
                    isp: ALWAYS | TEXTURED,
                    tsp,
                    tex,
                    rect: [32 * x, 32 * y, 32 * x + 32, 32 * y + 32],
                    uv: [0., 0., 1., 1.],
                    z: 0.5,
                    base: 0xffff_ffff,
                    offset: None,
                    shadow: false,
                });
                scene.push_tile(usize::from(20 * y + x), OPAQUE, entry);
            }
        }
        scene.finalize_regions();
        Self(scene)
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot<'_> {
        self.0.snapshot()
    }

    /// Render via the hardware model and unpack the native framebuffer.
    #[must_use]
    pub fn exact(&self) -> Vec<u8> {
        render_pvr2_rgba8(&self.snapshot(), Self::SIZE[0], Self::SIZE[1])
    }
}

#[test]
fn measured_tiles_match_the_model_and_do_not_leak_instrumentation() {
    let scene = CensusScene::textured();
    let mut atlas = GpuTextureAtlas::new();
    let (frame, report) = super::RendererBudgetReport::measure(
        &scene.snapshot(),
        CensusScene::SIZE,
        Pvr2RenderOptions::play_factor(1).unwrap(),
        &mut atlas,
        4,
    )
    .unwrap();
    assert!(atlas.binding_time.is_none());
    assert_eq!(report.passes, 300);
    assert_eq!(report.cache.texture_decodes, 3);
    assert_eq!(report.cache.mip_chains, 1);
    let diff = compare_rgba8(&scene.exact(), &frame.rgba8, 640, 480, CompareMask::Full).unwrap();
    assert!(diff.is_full_frame_exact(), "{diff:?}");
}
