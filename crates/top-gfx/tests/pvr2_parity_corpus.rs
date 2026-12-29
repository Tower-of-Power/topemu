// SPDX-License-Identifier: MPL-2.0
//! Integration tests for Dreamcast `GPU-07` (Play-only internal resolution
//! scaling, never `Exact`) and `GPU-08` (per-feature pixel equality corpus
//! against `top-pvr2`), plus regression tests for PR #5097 follow-up fixes.

#![forbid(unsafe_code)]

use top_gfx::Rect;
use top_gfx::compare::{CompareMask, compare_rgba8};
use top_gfx::draw3d::{
    BlendState, Draw3dError, DrawCommand, DrawListBuilder, DrawPassKind, ExecutionProfile,
    GpuDraw3dBackend, InternalScale, MetalDeviceCapabilities, MetalFallbackReason, NullMetalProbe,
    ReadbackFrame, ResolutionScale, SoftwareFallbackBackend, StaticMetalProbe, TargetDesc,
    Vertex3d,
};
use top_gfx::pvr2::{
    CorpusFallbackStatus, GpuTextureAtlas, Pvr2RenderOptions, RttConfig, RttReadback,
    RttReadbackError, TranslateConfig, TranslateError, run_pvr2_parity_corpus,
    run_pvr2_parity_corpus_with_probe,
};
use top_pvr2::frame::render;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::texture::PixelFormat;
use top_pvr2_format::VramGeometry;
use top_pvr2_format::param::{IspTspWord, TextureControl, TspWord};
use top_pvr2_format::texture::{SIZE, level_byte_offset, twiddled_index, view32_to_view64};

const REGIONS: u32 = 0x0010_0000;
const LISTS: u32 = 0x0011_0000;
const FRAME: u32 = 0x0020_0000;
const RTT_WIDE_ADDR: u32 = 0x0104_0000;
const RTT_TEX_OFFSET: u32 = 0x0004_0000;

const OPAQUE: usize = 0;
const OPAQUE_MOD: usize = 1;
const TRANSLUCENT: usize = 2;
const PUNCH_THROUGH: usize = 4;

const GREATER_OR_EQUAL: u32 = 6 << 29;
const ALWAYS: u32 = 7 << 29;
const VOL_NORMAL: u32 = 0;
const VOL_INSIDE_LAST: u32 = 1 << 29;
const TEXTURED: u32 = 1 << 25;

const SRC_ONE: u32 = 1 << 29;
const SRC_ALPHA: u32 = 4 << 29;
const DST_INV_SRC_ALPHA: u32 = 5 << 26;
const NO_FOG: u32 = 2 << 22;
const USE_ALPHA: u32 = 1 << 20;
const MIP_D_ONE: u32 = 4 << 8;
const SHADE_MODULATE_ALPHA: u32 = 3 << 6;

const REPLACE: u32 = SRC_ONE | NO_FOG;
const ALPHA_BLEND: u32 = SRC_ALPHA | DST_INV_SRC_ALPHA | NO_FOG | USE_ALPHA;

const RASTER: u32 = 1 << 26;
const ARGB4444: u32 = 2 << 27;
const MIP_MAPPED: u32 = 1 << 31;

const fn tex_size(u_code: u32, v_code: u32) -> u32 {
    ((u_code & 7) << 3) | (v_code & 7)
}

fn boxed_u32_array<const N: usize>() -> Box<[u32; N]> {
    let slice = vec![0_u32; N].into_boxed_slice();
    match Box::<[u32; N]>::try_from(slice) {
        Ok(arr) => arr,
        Err(_) => unreachable!("vec length matches N"),
    }
}

struct MiniScene {
    memory: Vec<u8>,
    palette: Box<[u32; 1024]>,
    fog_table: Box<[u32; 128]>,
    registers: Registers,
    param_end: u32,
    tiles: Vec<[Vec<u32>; 5]>,
    tile_cols: u32,
}

impl MiniScene {
    fn new(tile_cols: u32, tile_rows: u32, bg_colour: u32) -> Self {
        let count = (tile_cols * tile_rows) as usize;
        let mut scene = Self {
            memory: vec![0; SIZE as usize],
            palette: boxed_u32_array::<1024>(),
            fog_table: boxed_u32_array::<128>(),
            registers: Registers {
                region_base: REGIONS,
                param_config: 1 << 21,
                background_tag: 1 << 24,
                background_depth: 0.25_f32.to_bits(),
                half_offset: 3,
                alpha_reference: 0x80,
                clamp_min: 0,
                clamp_max: 0xFFFF_FFFF,
                write_control: 6,
                write_stride: tile_cols * 16,
                write_start: [FRAME, 0],
                clip_x: 0x07FF_0000,
                clip_y: 0x03FF_0000,
                ..Registers::default()
            },
            param_end: 0,
            tiles: (0..count).map(|_| [const { Vec::new() }; 5]).collect(),
            tile_cols,
        };
        let max_x = u16::try_from(tile_cols * 32).unwrap();
        let max_y = u16::try_from(tile_rows * 32).unwrap();
        let _ = scene.store_flat_quad(0, REPLACE, [0, 0, max_x, max_y], 0.25, bg_colour, false);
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

    fn append_params(&mut self, words: &[u32]) -> u32 {
        let start = self.param_end / 4;
        for &word in words {
            self.put_word(self.param_end, word);
            self.param_end += 4;
        }
        start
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

    fn store_textured_quad(&mut self, isp: u32, tsp: u32, tex: u32, rect: [u16; 4], z: f32) -> u32 {
        let [x0, y0, x1, y1] = rect.map(f32::from);
        let mut words = vec![isp, tsp, tex];
        for (x, y, u, v) in [
            (x0, y0, 0.0_f32, 0.0_f32),
            (x1, y0, 1.0, 0.0),
            (x1, y1, 1.0, 1.0),
            (x0, y1, 0.0, 1.0),
        ] {
            words.extend([x, y, z, u, v].map(f32::to_bits));
            words.push(0xFFFF_FFFF);
        }
        let start = self.append_params(&words);
        0xA060_0000 | start
    }

    fn store_textured_tri(
        &mut self,
        isp: u32,
        tsp: u32,
        tex: u32,
        verts: [(f32, f32, f32, f32, f32); 3],
    ) -> u32 {
        let mut words = vec![isp, tsp, tex];
        for (x, y, z, u, v) in verts {
            words.extend([x, y, z, u, v].map(f32::to_bits));
            words.push(0xFFFF_FFFF);
        }
        let start = self.append_params(&words);
        0x8060_0000 | start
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

    fn finalize_regions(&mut self) {
        let tiles = self.tiles.clone();
        let total = tiles.len();
        let mut region_addr = REGIONS;
        let mut list_addr = LISTS;
        for (idx, lists) in tiles.into_iter().enumerate() {
            let idx_u32 = u32::try_from(idx).unwrap();
            let tx = idx_u32 % self.tile_cols;
            let ty = idx_u32 / self.tile_cols;
            let last = if idx + 1 == total { 1 << 31 } else { 0 };
            self.put_word(region_addr, last | (ty << 8) | (tx << 2));
            for (slot, items) in lists.into_iter().enumerate() {
                let slot_addr = region_addr + 4 + 4 * u32::try_from(slot).unwrap();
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

fn build_scaling_and_mipmap_scene() -> MiniScene {
    let mut scene = MiniScene::new(1, 1, 0xFF10_2030);
    scene.registers.shadow_scale = 0x0180; // Cheap shadow 0.5x

    // Mip-mapped 16x16 ARGB4444 texture at 0x0002_0000: distinct colour per level.
    for (log_side, word) in [
        (4_u32, 0xF48C_u16), // level 0 (16x16)
        (3, 0xF0F0),         // level 1 (8x8) -> green [0, 255, 0, 255]
        (2, 0xF00F),         // level 2 (4x4) -> blue [0, 0, 255, 255]
        (1, 0xFFF0),         // level 3 (2x2)
        (0, 0xFFFF),         // level 4 (1x1)
    ] {
        let side = 1_u32 << log_side;
        let off = 0x0002_0000 + level_byte_offset(log_side, PixelFormat::Argb4444);
        for idx in 0..(side * side) {
            scene.put_wide_u16(off + 2 * idx, word);
        }
    }

    // Opaque shadow-enabled quad in [2..14, 2..14].
    let solid = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [2, 2, 14, 14],
        0.5,
        0xFFE0_6020,
        true,
    );
    // Minified 16x16 mipmapped texture on 8x8 quad [16..24, 2..10] -> level 1 green.
    let mip_lvl1 = scene.store_textured_quad(
        ALWAYS | TEXTURED,
        REPLACE | MIP_D_ONE | tex_size(1, 1),
        MIP_MAPPED | ARGB4444 | (0x0002_0000 / 8),
        [16, 2, 24, 10],
        0.5,
    );
    // Minified 16x16 mipmapped texture on 4x4 quad [26..30, 2..6] -> level 2 blue.
    let mip_lvl2 = scene.store_textured_quad(
        ALWAYS | TEXTURED,
        REPLACE | MIP_D_ONE | tex_size(1, 1),
        MIP_MAPPED | ARGB4444 | (0x0002_0000 / 8),
        [26, 2, 30, 6],
        0.5,
    );
    scene.push_all(OPAQUE, solid);
    scene.push_all(OPAQUE, mip_lvl1);
    scene.push_all(OPAQUE, mip_lvl2);

    // Punch-through quad with ALPHA_BLEND in [2..12, 16..26].
    let pt = scene.store_flat_quad(0, ALPHA_BLEND, [2, 16, 12, 26], 0.625, 0x9040_A0E0, false);
    scene.push_all(PUNCH_THROUGH, pt);

    // Opaque modifier volume covering [4..12, 4..11] (even dx=8, odd dy=7).
    let mod_a = scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (12.0, 4.0), (12.0, 11.0)], 0.75);
    let mod_b = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(4.0, 4.0), (12.0, 11.0), (4.0, 11.0)],
        0.75,
    );
    scene.push_all(OPAQUE_MOD, mod_a);
    scene.push_all(OPAQUE_MOD, mod_b);

    // Two auto-sorted translucent layers over [16..30, 16..30].
    let tr_front = scene.store_flat_quad(0, ALPHA_BLEND, [18, 18, 28, 28], 0.8, 0x80F0_2020, false);
    let tr_back = scene.store_flat_quad(0, ALPHA_BLEND, [16, 16, 30, 30], 0.5, 0x8020_F020, false);
    scene.push_all(TRANSLUCENT, tr_front);
    scene.push_all(TRANSLUCENT, tr_back);

    scene.finalize_regions();
    scene
}

// ---------------------------------------------------------------------------
// GPU-08: Per-feature pixel equality verification corpus against `top-pvr2`.
// ---------------------------------------------------------------------------

#[test]
fn gpu08_full_pvr2_feature_parity_corpus_is_bit_for_bit_exact() {
    let report = run_pvr2_parity_corpus().expect("corpus executes without error");

    assert_eq!(report.total_scenes(), 12);
    assert_eq!(report.exact_scenes(), 12);
    assert_eq!(report.failing_scenes(), 0);
    assert_eq!(report.fallback_scenes(), 12);
    assert!(
        report.parity_report().all_exact(),
        "ParityReport failed:\n{}",
        report.parity_report()
    );
    assert!(
        report.all_exact(),
        "CorpusReport failed:\n{}",
        report.format_summary()
    );

    for entry in report.entries() {
        assert!(
            entry.is_exact(),
            "scene {} diverged: {:?}",
            entry.name,
            entry.diff
        );
        assert!(entry.diff.full_frame);
        assert_eq!(entry.diff.differing_pixels, 0);
        assert_eq!(entry.diff.max_channel_diff, 0);
        assert_eq!(
            entry.fallback_status,
            CorpusFallbackStatus::SoftwareFallback(MetalFallbackReason::NoMetalDevice)
        );
    }

    let summary = report.format_summary();
    assert!(summary.contains("CorpusReport: 12/12 exact (0 failing, 12 fallback)"));
    assert!(summary.contains("punch_through_alpha_ref_with_blend"));
    assert!(summary.contains("rtt_multipass_dither_filter_and_invalidation"));
    assert!(summary.contains("[rtt-vram=exact]"));
    assert!(summary.contains("combined_multi_feature_scene"));

    // Verify Apple Silicon probe reports DirectSoftware honestly (no live Metal
    // device executor inside `top-gfx`) while still achieving 12/12 exact parity.
    let probe = StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE);
    let probed_report = run_pvr2_parity_corpus_with_probe(&probe).unwrap();
    assert!(probed_report.all_exact());
    assert!(
        probed_report
            .entries()
            .iter()
            .all(|e| e.fallback_status == CorpusFallbackStatus::DirectSoftware)
    );
    assert!(
        run_pvr2_parity_corpus_with_probe(&NullMetalProbe)
            .unwrap()
            .all_exact()
    );
}

// ---------------------------------------------------------------------------
// GPU-07: Play-only internal resolution option (never Exact).
// ---------------------------------------------------------------------------

#[test]
fn gpu07_non_play_profiles_strictly_reject_any_scale_above_1x() {
    assert_eq!(Pvr2RenderOptions::default(), Pvr2RenderOptions::exact());
    assert!(Pvr2RenderOptions::exact().is_exact_profile());
    assert!(!Pvr2RenderOptions::exact().is_enhancement());
    assert!(Pvr2RenderOptions::new(ExecutionProfile::Fast, ResolutionScale::NATIVE).is_ok());
    assert!(
        TranslateConfig::for_profile(32, 32, ExecutionProfile::Fast, ResolutionScale::NATIVE)
            .is_ok()
    );

    for factor in 2..=8_u8 {
        let scale = ResolutionScale::new(factor).unwrap();
        assert_eq!(
            Pvr2RenderOptions::new(ExecutionProfile::Exact, scale),
            Err(TranslateError::ScaleForbiddenInExact(scale))
        );
        assert_eq!(
            Pvr2RenderOptions::for_profile_and_factor(ExecutionProfile::Exact, factor),
            Err(TranslateError::ScaleForbiddenInExact(scale))
        );
        assert_eq!(
            TranslateConfig::for_profile(32, 32, ExecutionProfile::Exact, scale),
            Err(TranslateError::ScaleForbiddenInExact(scale))
        );
        assert_eq!(
            Pvr2RenderOptions::new(ExecutionProfile::Fast, scale),
            Err(TranslateError::ScaleRequiresPlayProfile {
                scale,
                profile: ExecutionProfile::Fast,
            })
        );
        assert_eq!(
            Pvr2RenderOptions::for_profile_and_factor(ExecutionProfile::Fast, factor),
            Err(TranslateError::ScaleRequiresPlayProfile {
                scale,
                profile: ExecutionProfile::Fast,
            })
        );
        assert_eq!(
            TranslateConfig::for_profile(32, 32, ExecutionProfile::Fast, scale),
            Err(TranslateError::ScaleRequiresPlayProfile {
                scale,
                profile: ExecutionProfile::Fast,
            })
        );

        let play_opts = Pvr2RenderOptions::for_profile_and_factor(ExecutionProfile::Play, factor)
            .expect("Play permits 2x..=8x");
        assert!(!play_opts.is_exact_profile());
        assert!(play_opts.is_enhancement());
        assert_eq!(play_opts.resolution_scale(), scale);
    }

    assert_eq!(
        Pvr2RenderOptions::play_factor(0),
        Err(TranslateError::DrawList(Draw3dError::InvalidScale(0)))
    );
    assert_eq!(
        Pvr2RenderOptions::play_factor(9),
        Err(TranslateError::DrawList(Draw3dError::InvalidScale(9)))
    );
    assert_eq!(
        Pvr2RenderOptions::parse_scale_key("1x"),
        Some(InternalScale::NATIVE)
    );
    assert_eq!(
        Pvr2RenderOptions::parse_scale_key("4x"),
        InternalScale::new(4).ok()
    );
    assert_eq!(Pvr2RenderOptions::parse_scale_key("9x"), None);
    assert_eq!(Pvr2RenderOptions::parse_scale_key("2X"), None);
}

#[test]
fn gpu07_play_2x_and_4x_scaling_preserves_coverage_clip_and_mipmap_lod() {
    let scene = build_scaling_and_mipmap_scene();
    let snap = scene.snapshot();
    let mut atlas = GpuTextureAtlas::new();
    let mut backend = SoftwareFallbackBackend::default();

    let native_out = Pvr2RenderOptions::exact()
        .render_snapshot(&snap, [32, 32], &mut atlas, &mut backend)
        .unwrap();
    assert_eq!((native_out.frame.width, native_out.frame.height), (32, 32));
    // Verify native mipmap LOD selection first: level 1 = green, level 2 = blue.
    assert_eq!(native_out.frame.pixel(20, 6), Some([0, 255, 0, 255]));
    assert_eq!(native_out.frame.pixel(28, 4), Some([0, 0, 255, 255]));

    for factor in [2_u8, 4_u8] {
        let opts = Pvr2RenderOptions::play_factor(factor).unwrap();
        let scaled_out = opts
            .render_snapshot(&snap, [32, 32], &mut atlas, &mut backend)
            .unwrap();
        let f = u32::from(factor);
        assert_eq!(
            (scaled_out.frame.width, scaled_out.frame.height),
            (32 * f, 32 * f)
        );

        // Check every interior subpixel of key axis-aligned feature regions matches 1x:
        // - Unshadowed opaque quad at native (3, 3)
        // - Shadowed opaque quad inside modifier volume at native (6, 6)
        // - Mip level 1 quad at native (20, 6) -> STILL level 1 green [0, 255, 0, 255]!
        // - Mip level 2 quad at native (28, 4) -> STILL level 2 blue [0, 0, 255, 255]!
        // - Punch-through with blend at native (6, 20) -> alpha forced to 255!
        // - Auto-sorted 2-layer translucent overlap at native (22, 22)
        // - Background at native (0, 0)
        for (nx, ny) in [
            (0_u32, 0_u32),
            (3, 3),
            (6, 6),
            (20, 6),
            (28, 4),
            (6, 20),
            (22, 22),
        ] {
            let expected_px = native_out.frame.pixel(nx, ny).unwrap();
            for sy in 0..f {
                for sx in 0..f {
                    assert_eq!(
                        scaled_out.frame.pixel(nx * f + sx, ny * f + sy),
                        Some(expected_px),
                        "scale {factor}x diverged at native ({nx}, {ny}) sub ({sx}, {sy})"
                    );
                }
            }
        }
    }

    // Verify user clip rect scales cleanly at 2x.
    let clip = Rect {
        x: 2,
        y: 2,
        width: 12,
        height: 12,
    };
    let clipped_2x = Pvr2RenderOptions::play_factor(2)
        .unwrap()
        .with_user_clip(clip)
        .render_snapshot(&snap, [32, 32], &mut atlas, &mut backend)
        .unwrap();
    assert_eq!((clipped_2x.frame.width, clipped_2x.frame.height), (64, 64));
    // Outside scaled clip (native x=1 -> scaled x=2,3) stays clear colour.
    assert_eq!(clipped_2x.frame.pixel(2, 4), Some([0x10, 0x20, 0x30, 0xFF]));
    // Inside scaled clip (native x=3, y=3 -> scaled 6,6) draws opaque quad.
    assert_eq!(clipped_2x.frame.pixel(6, 6), Some([0xE0, 0x60, 0x20, 0xFF]));
}

#[test]
fn gpu07_upscaled_rtt_readback_downsamples_cleanly_to_native_vram() {
    let mut pass1 = MiniScene::new(1, 1, 0x8020_4060);
    pass1.registers.write_control = 2 | (1 << 3); // ARGB4444 + fb_dither
    pass1.registers.write_stride = 8;
    pass1.registers.write_start = [RTT_WIDE_ADDR, 0];

    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            pass1.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xF0F0);
        }
    }
    let quad_a = pass1.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [4, 4, 20, 28],
        0.5,
        0xFFE8_4828,
        false,
    );
    let quad_b = pass1.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [12, 8, 28, 24],
        0.75,
        0xA020_E090,
        false,
    );
    pass1.push_all(OPAQUE, quad_a);
    pass1.push_all(OPAQUE, quad_b);
    pass1.finalize_regions();

    let snap1 = pass1.snapshot();
    let mut ref_vram = pass1.memory.clone();
    render(&snap1, &mut ref_vram);

    let mut backend = SoftwareFallbackBackend::default();
    for factor in [2_u8, 4_u8] {
        let mut atlas = GpuTextureAtlas::new();
        let stale = atlas.bind_texture(
            &snap1,
            IspTspWord(TEXTURED),
            TspWord(REPLACE | SHADE_MODULATE_ALPHA | tex_size(2, 2)),
            TextureControl(RASTER | ARGB4444 | (RTT_TEX_OFFSET / 8)),
        );
        let unrelated = atlas.bind_texture(
            &snap1,
            IspTspWord(TEXTURED),
            TspWord(REPLACE),
            TextureControl(ARGB4444 | (0x0001_0000 / 8)),
        );

        let mut gpu_vram = pass1.memory.clone();
        let opts = Pvr2RenderOptions::play_factor(factor).unwrap();
        let out = opts
            .render_to_vram(
                &snap1,
                [32, 32],
                VramGeometry::DREAMCAST,
                &mut gpu_vram,
                &mut atlas,
                &mut backend,
            )
            .unwrap();
        let f = u32::from(factor);
        assert_eq!((out.frame.width, out.frame.height), (32 * f, 32 * f));
        assert_eq!(out.writeback.pixels_written, 32 * 32);
        assert_eq!(
            gpu_vram, ref_vram,
            "scale {factor}x upscaled RTT writeback diverged from native top-pvr2 VRAM"
        );
        assert!(atlas.binding(stale.texture_id).is_none());
        assert!(atlas.binding(unrelated.texture_id).is_some());

        // Direct downsample_to_native helper returns exact 32x32 frame.
        let downsampled =
            RttReadback::downsample_to_native(&out.frame, opts.resolution_scale()).unwrap();
        assert_eq!((downsampled.width, downsampled.height), (32, 32));
        let native_out = Pvr2RenderOptions::exact()
            .render_snapshot(&snap1, [32, 32], &mut atlas, &mut backend)
            .unwrap();
        let diff = compare_rgba8(
            &native_out.frame.rgba8,
            &downsampled.rgba8,
            32,
            32,
            CompareMask::Full,
        )
        .unwrap();
        assert!(diff.is_full_frame_exact());
    }
}

// ---------------------------------------------------------------------------
// PR #5097 follow-up fix regressions (public API surface).
// ---------------------------------------------------------------------------

#[test]
fn pr5097_followup_fixes_y_coeff_bounds_and_immediate_pt_blend() {
    // Fix #2: RttConfig::validate rejects y_coeff_middle > 0xFF and y_coeff_outer > 0xFF.
    let base_cfg = RttConfig::from_registers(&Registers::default());
    assert_eq!(base_cfg.validate(), Ok(()));

    let bad_middle = RttConfig {
        y_coeff_middle: 0x100,
        ..base_cfg
    };
    assert!(matches!(
        bad_middle.validate(),
        Err(RttReadbackError::InvalidConfig(_))
    ));

    let bad_outer = RttConfig {
        y_coeff_outer: 0x100,
        ..base_cfg
    };
    assert!(matches!(
        bad_outer.validate(),
        Err(RttReadbackError::InvalidConfig(_))
    ));

    let mut vram = vec![0x3C_u8; SIZE as usize];
    let frame = ReadbackFrame::filled(4, 4, [10, 20, 30, 255]).unwrap();
    assert!(matches!(
        RttReadback::from_config(bad_middle).write_to_vram(
            &frame,
            InternalScale::NATIVE,
            VramGeometry::DREAMCAST,
            &mut vram,
        ),
        Err(RttReadbackError::InvalidConfig(_))
    ));
    assert!(vram.iter().all(|&b| b == 0x3C));

    // Fix #1: Immediate-path PunchThrough with BlendState::ALPHA forces alpha=255.
    let mut builder =
        DrawListBuilder::new(TargetDesc::native_rgba8(4, 4)).clear_color([10, 20, 30, 255]);
    let v0 = builder
        .push_vertex(Vertex3d::colored(0.0, 0.0, 0.8, [180, 90, 45, 0x80]))
        .unwrap();
    let v1 = builder
        .push_vertex(Vertex3d::colored(4.0, 0.0, 0.8, [180, 90, 45, 0x80]))
        .unwrap();
    let v2 = builder
        .push_vertex(Vertex3d::colored(4.0, 4.0, 0.8, [180, 90, 45, 0x80]))
        .unwrap();
    let v3 = builder
        .push_vertex(Vertex3d::colored(0.0, 4.0, 0.8, [180, 90, 45, 0x80]))
        .unwrap();
    let first = builder.push_triangle(v0, v1, v2).unwrap();
    let _ = builder.push_triangle(v0, v2, v3).unwrap();
    builder.push_command(DrawCommand {
        pass: DrawPassKind::PunchThrough,
        blend: BlendState::ALPHA,
        alpha_ref: 0x80,
        ..DrawCommand::basic(DrawPassKind::PunchThrough, first, 6)
    });
    let list = builder.build().unwrap();
    let mut backend = SoftwareFallbackBackend::default();
    let rendered = backend.submit_and_readback(&list).unwrap();
    assert_eq!(rendered.pixel(2, 2), Some([180, 90, 45, 255]));
}

#[test]
fn gpu08_sloped_depth_nonzero_tsp_delta_mipmap_lod_exact_parity() {
    let mut scene = MiniScene::new(1, 1, 0xFF10_2030);
    // ISP pixel centre (0.5), TSP pixel corner (0.0) -> tsp_delta = -0.5.
    scene.registers.half_offset = 1;

    // 16x16 mip-mapped ARGB4444 texture with distinct solid colour per mip level.
    for (log_side, word) in [
        (4_u32, 0xF48C_u16), // level 0 (16x16)
        (3, 0xF0F0),         // level 1 (8x8)
        (2, 0xF00F),         // level 2 (4x4)
        (1, 0xFFF0),         // level 3 (2x2)
        (0, 0xFFFF),         // level 4 (1x1)
    ] {
        let side = 1_u32 << log_side;
        let off = 0x0002_0000 + level_byte_offset(log_side, PixelFormat::Argb4444);
        for idx in 0..(side * side) {
            scene.put_wide_u16(off + 2 * idx, word);
        }
    }

    // Sloped-depth triangle (z = 0.25, 1.0, 0.5) spanning mip levels 0, 1, and 2.
    let tri = scene.store_textured_tri(
        ALWAYS | TEXTURED,
        REPLACE | MIP_D_ONE | tex_size(1, 1),
        MIP_MAPPED | ARGB4444 | (0x0002_0000 / 8),
        [
            (0.0, 0.0, 0.25, 0.0, 0.0),
            (16.0, 0.0, 1.0, 2.0, 0.0),
            (0.0, 16.0, 0.5, 0.0, 2.0),
        ],
    );
    scene.push_all(OPAQUE, tri);
    scene.finalize_regions();

    let snap = scene.snapshot();
    let mut ref_mem = scene.memory.clone();
    render(&snap, &mut ref_mem);
    let stride_bytes = snap.registers.write_stride * 8;
    let mut expected = Vec::with_capacity(32 * 32 * 4);
    for py in 0..32_u32 {
        for px in 0..32_u32 {
            let place = view32_to_view64(FRAME + py * stride_bytes + px * 4) as usize;
            expected.extend_from_slice(&[
                ref_mem[place + 2],
                ref_mem[place + 1],
                ref_mem[place],
                ref_mem[place + 3],
            ]);
        }
    }

    let mut atlas = GpuTextureAtlas::new();
    let mut backend = SoftwareFallbackBackend::default();
    let actual = Pvr2RenderOptions::exact()
        .render_snapshot(&snap, [32, 32], &mut atlas, &mut backend)
        .unwrap();

    // Confirm multiple mip levels were actually produced across the sloped triangle.
    assert!(
        actual
            .frame
            .rgba8
            .chunks_exact(4)
            .any(|px| px == [0x44, 0x88, 0xCC, 0xFF])
    );
    assert!(
        actual
            .frame
            .rgba8
            .chunks_exact(4)
            .any(|px| px == [0x00, 0xFF, 0x00, 0xFF])
    );
    assert!(
        actual
            .frame
            .rgba8
            .chunks_exact(4)
            .any(|px| px == [0x00, 0x00, 0xFF, 0xFF])
    );

    let diff = compare_rgba8(&expected, &actual.frame.rgba8, 32, 32, CompareMask::Full).unwrap();
    assert!(
        diff.is_full_frame_exact(),
        "sloped-depth nonzero tsp_delta mipmap LOD diverged: {diff:?}"
    );
}
