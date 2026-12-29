// SPDX-License-Identifier: MPL-2.0
//! Comprehensive pixel-exact parity tests for Dreamcast `GPU-03` (translucent
//! auto-sort & pre-sort), `GPU-04` (modifier volumes with cheap shadow &
//! two-volume parameters), `GPU-05` (fog, blend modes, secondary accumulator,
//! colour clamp), and `GPU-06` (RTT pack-to-VRAM, scaler/interlace, `fb_concat`
//! readout, and surgical `GpuTextureAtlas` invalidation).

use top_pvr2::frame::render;
use top_pvr2::readout::{Output, read_line_with};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2_format::VramGeometry;
use top_pvr2_format::param::{IspTspWord, TextureControl, TspWord};
use top_pvr2_format::texture::{SIZE, twiddled_index, view32_to_view64};

use super::*;
use crate::compare::{CompareMask, ParityReport, compare_rgba8};
use crate::draw3d::{GpuDraw3dBackend, InternalScale, SoftwareFallbackBackend};

const REGIONS: u32 = 0x0010_0000;
const LISTS: u32 = 0x0011_0000;
const FRAME: u32 = 0x0020_0000;
const FRAME_FIELD2: u32 = 0x0024_0000;
const RTT_WIDE_ADDR: u32 = 0x0104_0000; // bit 24 = 1 -> wide VRAM 0x0004_0000
const RTT_TEX_OFFSET: u32 = 0x0004_0000;

const OPAQUE: usize = 0;
const OPAQUE_MOD: usize = 1;
const TRANSLUCENT: usize = 2;
const TRANSLUCENT_MOD: usize = 3;
const PUNCH_THROUGH: usize = 4;

// ISP/TSP bits.
const GREATER: u32 = 4 << 29;
const GREATER_OR_EQUAL: u32 = 6 << 29;
const ALWAYS: u32 = 7 << 29;
const VOL_NORMAL: u32 = 0;
const VOL_INSIDE_LAST: u32 = 1 << 29;
const VOL_OUTSIDE_LAST: u32 = 2 << 29;
const CULL_SMALL: u32 = 1 << 27;
const Z_WRITE_DISABLE: u32 = 1 << 26;
const TEXTURED: u32 = 1 << 25;
const OFFSET: u32 = 1 << 24;

// TSP blend factor bits (Zero = 0 for both src and dst).
const SRC_ONE: u32 = 1 << 29;
const SRC_OTHER: u32 = 2 << 29;
const SRC_INV_OTHER: u32 = 3 << 29;
const SRC_ALPHA: u32 = 4 << 29;
const SRC_DST_ALPHA: u32 = 6 << 29;
const DST_ONE: u32 = 1 << 26;
const DST_OTHER: u32 = 2 << 26;
const DST_INV_OTHER: u32 = 3 << 26;
const DST_INV_SRC_ALPHA: u32 = 5 << 26;
const DST_INV_DST_ALPHA: u32 = 7 << 26;
const SRC_SELECT: u32 = 1 << 25;
const DST_SELECT: u32 = 1 << 24;

// TSP fog, clamp, alpha, shading bits (LookUpTable fog = 0).
const FOG_VERTEX: u32 = 1 << 22;
const NO_FOG: u32 = 2 << 22;
const FOG_TABLE2: u32 = 3 << 22;
const COLOUR_CLAMP: u32 = 1 << 21;
const USE_ALPHA: u32 = 1 << 20;
const SHADE_MODULATE: u32 = 1 << 6;
const SHADE_MODULATE_ALPHA: u32 = 3 << 6;

const REPLACE: u32 = SRC_ONE | NO_FOG;
const ALPHA_BLEND: u32 = SRC_ALPHA | DST_INV_SRC_ALPHA | NO_FOG | USE_ALPHA;
const ADDITIVE_BLEND: u32 = SRC_ONE | DST_ONE | NO_FOG | USE_ALPHA;

// Texture control bits (ARGB1555 = 0).
const RASTER: u32 = 1 << 26;
const RGB565: u32 = 1 << 27;
const ARGB4444: u32 = 2 << 27;

const fn tex_size(u_code: u32, v_code: u32) -> u32 {
    ((u_code & 7) << 3) | (v_code & 7)
}

#[derive(Clone, Copy)]
struct TwoVolQuad {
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

#[derive(Clone, Copy)]
struct TexQuad {
    isp: u32,
    tsp: u32,
    tex: u32,
    rect: [u16; 4],
    z: f32,
    base: u32,
    offset: Option<u32>,
}

struct TestScene {
    memory: Vec<u8>,
    palette: [u32; 1024],
    fog_table: [u32; 128],
    registers: Registers,
    param_end: u32,
    tile_cols: u32,
    tile_rows: u32,
    tiles: Vec<[Vec<u32>; 5]>,
    pre_sort_tiles: Vec<bool>,
}

impl TestScene {
    fn new(tile_cols: u32, tile_rows: u32, bg_depth: f32, bg_colour: u32) -> Self {
        let count = (tile_cols * tile_rows) as usize;
        let mut scene = Self {
            memory: vec![0; SIZE as usize],
            palette: [0; 1024],
            fog_table: [0; 128],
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
                write_start: [FRAME, FRAME_FIELD2],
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
        let max_x = u16::try_from(tile_cols * 32).unwrap();
        let max_y = u16::try_from(tile_rows * 32).unwrap();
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
        let max_x = u16::try_from(self.tile_cols * 32).unwrap();
        let max_y = u16::try_from(self.tile_rows * 32).unwrap();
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
        let shadow_bit = u32::from(shadow) << 24;
        0xA020_0000 | shadow_bit | start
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
        let shadow_bit = u32::from(shadow) << 24;
        0x8020_0000 | shadow_bit | start
    }

    fn store_two_volume_quad(&mut self, desc: TwoVolQuad) -> u32 {
        let [x0, y0, x1, y1] = desc.rect.map(f32::from);
        let mut words = vec![desc.isp, desc.tsp0, desc.tex0, desc.tsp1, desc.tex1];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, desc.z].map(f32::to_bits));
            words.push(desc.base0);
            words.push(desc.base1);
        }
        let start = self.append_params(&words);
        // Quad array, count=1, shadow=1, skip=1.
        0xA120_0000 | start
    }

    fn store_textured_quad(&mut self, desc: TexQuad) -> u32 {
        let [x0, y0, x1, y1] = desc.rect.map(f32::from);
        let skip = if desc.offset.is_some() { 4_u32 } else { 3_u32 };
        let mut words = vec![desc.isp, desc.tsp, desc.tex];
        for (x, y, u, v) in [
            (x0, y0, 0.0_f32, 0.0_f32),
            (x1, y0, 1.0, 0.0),
            (x1, y1, 1.0, 1.0),
            (x0, y1, 0.0, 1.0),
        ] {
            words.extend([x, y, desc.z, u, v].map(f32::to_bits));
            words.push(desc.base);
            if let Some(off) = desc.offset {
                words.push(off);
            }
        }
        let start = self.append_params(&words);
        0xA000_0000 | (skip << 21) | start
    }

    fn store_modifier_tri(&mut self, isp: u32, corners: [(f32, f32); 3], z: f32) -> u32 {
        let mut words = vec![isp, 0, 0];
        for (x, y) in corners {
            words.extend([x, y, z].map(f32::to_bits));
        }
        let start = self.append_params(&words);
        // Triangle array, count=1, skip=0.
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
        let type2 = self.registers.region_type2();
        let entry_bytes = if type2 { 24_u32 } else { 20_u32 };
        let list_count = if type2 { 5_usize } else { 4_usize };
        let tiles = self.tiles.clone();
        let total = tiles.len();
        let mut region_addr = REGIONS;
        let mut list_addr = LISTS;

        for (idx, lists) in tiles.into_iter().enumerate() {
            let tx = u32::try_from(idx).unwrap() % self.tile_cols;
            let ty = u32::try_from(idx).unwrap() / self.tile_cols;
            let last = if idx + 1 == total { 1 << 31 } else { 0 };
            let pre_sort = if type2 && self.pre_sort_tiles[idx] {
                1 << 29
            } else {
                0
            };
            self.put_word(region_addr, last | pre_sort | (ty << 8) | (tx << 2));
            for (slot, items) in lists.into_iter().take(list_count).enumerate() {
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
            region_addr += entry_bytes;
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
    let stride_bytes = snapshot.registers.write_stride * 8;
    let mut rgba8 = Vec::with_capacity((width * height * 4) as usize);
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

fn verify_exact_parity(scene: &TestScene, width: u32, height: u32, label: &str) {
    let snap = scene.snapshot();
    let expected = render_pvr2_rgba8(&snap, width, height);
    let (translated, atlas) = translate_snapshot(&snap, TranslateConfig::native(width, height))
        .unwrap_or_else(|err| panic!("{label}: translation failed: {err}"));
    let mut backend = SoftwareFallbackBackend::default();
    let actual = if atlas.is_empty() {
        backend.submit_and_readback(&translated.draw_list)
    } else {
        backend.submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
    }
    .unwrap_or_else(|err| panic!("{label}: backend failed: {err}"));
    let diff = compare_rgba8(&expected, &actual.rgba8, width, height, CompareMask::Full).unwrap();
    assert!(diff.is_full_frame_exact(), "{label} diverged: {diff:?}");
}

// ---------------------------------------------------------------------------
// GPU-03: Auto-sorted & pre-sorted translucent lists, depth ties, occlusion,
// punch-through equal-depth exclusion, Type 1 vs Type 2 sort selection.
// ---------------------------------------------------------------------------

fn build_translucent_autosort_vs_presort_scene() -> TestScene {
    // Tile 0 (x=0..32): Auto-sorted translucent with out-of-order depths,
    // equal-depth tie-breaking, opaque occlusion, and punch-through interaction.
    // Tile 1 (x=32..64): Pre-sorted (submission-order) translucent honoring
    // own depth compare & Z_WRITE_DISABLE.
    let mut scene = TestScene::new(2, 1, 0.25, 0xFF10_2030);
    scene.pre_sort_tiles[0] = false;
    scene.pre_sort_tiles[1] = true;

    // Tile 0 opaque blocker at z = 0.6 in [16..30, 16..30].
    let blocker = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [16, 16, 30, 30],
        0.6,
        0xFF30_4050,
        false,
    );
    scene.push_tile(0, OPAQUE, blocker);

    // Tile 0 punch-through quad at z = 0.55 in [0..16, 16..32].
    let pt_quad = scene.store_flat_quad(
        0,
        REPLACE | USE_ALPHA,
        [0, 16, 16, 32],
        0.55,
        0xC020_8040,
        false,
    );
    scene.push_tile(0, PUNCH_THROUGH, pt_quad);

    // Tile 0 translucent submitted FRONT-FIRST (z=0.8), then MID-A (z=0.55),
    // then MID-B (z=0.55, equal depth tie -> drawn AFTER MID-A!), then BACK (z=0.4).
    // Note: MID-A and MID-B sit at exact PT depth 0.55 -> excluded over PT pixels!
    let t_front = scene.store_flat_tri(
        0,
        ALPHA_BLEND,
        [(2.0, 2.0), (24.0, 3.0), (10.0, 27.0)],
        0.8,
        0x80E0_2020,
        false,
    );
    let t_mid_first =
        scene.store_flat_quad(0, ALPHA_BLEND, [4, 4, 28, 28], 0.55, 0x8020_E020, false);
    let t_mid_second =
        scene.store_flat_quad(0, ALPHA_BLEND, [8, 8, 26, 26], 0.55, 0x8020_20E0, false);
    let t_back = scene.store_flat_quad(0, ALPHA_BLEND, [0, 0, 32, 32], 0.4, 0x80E0_E020, false);
    for entry in [t_front, t_mid_first, t_mid_second, t_back] {
        scene.push_tile(0, TRANSLUCENT, entry);
    }

    // Tile 1 pre-sorted: submitted near (z=0.8, Z_WRITE_DISABLE) then far (z=0.5)
    // then mid (z=0.65, GREATER, writes depth) then behind (z=0.6, GREATER -> fails).
    let p_near_no_z = scene.store_flat_quad(
        GREATER_OR_EQUAL | Z_WRITE_DISABLE,
        ALPHA_BLEND,
        [34, 2, 62, 30],
        0.8,
        0x80F0_4020,
        false,
    );
    let p_far = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        ALPHA_BLEND,
        [36, 4, 60, 28],
        0.5,
        0x8020_D060,
        false,
    );
    let p_mid_write = scene.store_flat_quad(
        GREATER,
        ALPHA_BLEND,
        [40, 8, 56, 24],
        0.65,
        0x8040_60F0,
        false,
    );
    let p_occluded = scene.store_flat_quad(
        GREATER,
        ALPHA_BLEND,
        [42, 10, 54, 22],
        0.6,
        0xC0FF_FF00,
        false,
    );
    for entry in [p_near_no_z, p_far, p_mid_write, p_occluded] {
        scene.push_tile(1, TRANSLUCENT, entry);
    }

    scene.finalize_regions();
    scene
}

#[test]
fn gpu03_translucent_autosort_presort_ties_and_pt_exclusion_parity() {
    let scene = build_translucent_autosort_vs_presort_scene();
    let snap = scene.snapshot();
    let (translated, _) = translate_snapshot(&snap, TranslateConfig::native(64, 32)).unwrap();
    assert_eq!(translated.stats.translucent_autosort_regions, 1);
    assert_eq!(translated.stats.translucent_presort_regions, 1);
    assert_eq!(translated.stats.translucent_primitives, 8);
    assert!(translated.draw_list.uses_per_pixel_translucent_sort());
    verify_exact_parity(&scene, 64, 32, "gpu03_autosort_vs_presort");
}

#[test]
fn gpu03_type1_region_isp_feed_cfg_presort_toggle_parity() {
    for feed_presort in [0_u32, 1_u32] {
        let mut scene = TestScene::new(1, 1, 0.25, 0xFF18_2838);
        scene.registers.param_config = 0; // Type 1 (5-word region array)
        scene.registers.feed_config = feed_presort;
        let q_near = scene.store_flat_quad(
            GREATER_OR_EQUAL,
            ALPHA_BLEND,
            [4, 4, 28, 28],
            0.8,
            0x80E0_3030,
            false,
        );
        let q_far = scene.store_flat_quad(
            GREATER_OR_EQUAL,
            ALPHA_BLEND,
            [8, 8, 24, 24],
            0.5,
            0x8030_30E0,
            false,
        );
        scene.push_all(TRANSLUCENT, q_near);
        scene.push_all(TRANSLUCENT, q_far);
        scene.finalize_regions();
        verify_exact_parity(&scene, 32, 32, "gpu03_type1_feed_cfg");
    }
}

// ---------------------------------------------------------------------------
// GPU-04: Opaque + translucent modifier volumes (cheap shadow FPU_SHAD_SCALE,
// two-volume inside/outside params, exclusion volumes, culled last triangle).
// ---------------------------------------------------------------------------

fn build_modifier_cheap_shadow_scene() -> TestScene {
    let mut scene = TestScene::new(2, 1, 0.25, 0xFF20_3040);
    // Cheap shadow mode: bit 8 = 1, intensity = 0x80 (128/256 = 0.5x).
    scene.registers.shadow_scale = 0x0180;
    scene.registers.cull = 4.0_f32.to_bits();

    // Tile 0: Opaque shadow-affected quad + inclusion volume + exclusion volume
    // + second inclusion volume whose closing triangle is culled by FPU_CULL_VAL.
    let op_quad = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [2, 2, 30, 30],
        0.5,
        0xFFE0_A060,
        true,
    );
    let op_unshadowed = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE,
        [22, 22, 30, 30],
        0.6,
        0xFF40_C0E0,
        false,
    );
    scene.push_tile(0, OPAQUE, op_quad);
    scene.push_tile(0, OPAQUE, op_unshadowed);

    // Inclusion volume covering [4..28, 4..27] at z=0.8 (dx=24 even, dy=23 odd ->
    // no pixel centre sits on the shared diagonal, avoiding U-5238 edge ties).
    let inc_t0 = scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (28.0, 4.0), (28.0, 27.0)], 0.8);
    let inc_t1 = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(4.0, 4.0), (28.0, 27.0), (4.0, 27.0)],
        0.8,
    );
    // Exclusion volume covering [4..28, 4..19] (dx=24 even, dy=15 odd):
    // `inside &= odd` keeps [4..28, 4..19] inside and clears [4..28, 19..27].
    let exc_t0 =
        scene.store_modifier_tri(VOL_NORMAL, [(4.0, 4.0), (28.0, 4.0), (28.0, 19.0)], 0.85);
    let exc_t1 = scene.store_modifier_tri(
        VOL_OUTSIDE_LAST,
        [(4.0, 4.0), (28.0, 19.0), (4.0, 19.0)],
        0.85,
    );
    // Second inclusion volume covering [4..12, 22..27] (dx=8 even, dy=5 odd) whose
    // InsideLast triangle is tiny (< FPU_CULL_VAL = 4.0) and culled, verifying closing commit!
    let culled_v0 =
        scene.store_modifier_tri(VOL_NORMAL, [(4.0, 22.0), (12.0, 22.0), (12.0, 27.0)], 0.9);
    let culled_last = scene.store_modifier_tri(
        VOL_INSIDE_LAST | CULL_SMALL,
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)],
        0.9,
    );
    for entry in [inc_t0, inc_t1, exc_t0, exc_t1, culled_v0, culled_last] {
        scene.push_tile(0, OPAQUE_MOD, entry);
    }

    // Tile 1: Two auto-sorted translucent layers at z=0.45 and z=0.75 with a
    // translucent modifier volume at z=0.6 (in front of z=0.45, BEHIND z=0.75!).
    // So layer 0 (z=0.45) IS shadowed, while layer 1 (z=0.75) is NOT shadowed!
    let tr_back = scene.store_flat_quad(0, ALPHA_BLEND, [34, 4, 62, 28], 0.45, 0xA0E0_4040, true);
    let tr_front = scene.store_flat_quad(0, ALPHA_BLEND, [40, 8, 56, 24], 0.75, 0x8040_E040, true);
    scene.push_tile(1, TRANSLUCENT, tr_back);
    scene.push_tile(1, TRANSLUCENT, tr_front);

    let tmod_0 =
        scene.store_modifier_tri(VOL_NORMAL, [(36.0, 4.0), (60.0, 4.0), (60.0, 27.0)], 0.6);
    let tmod_1 = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(36.0, 4.0), (60.0, 27.0), (36.0, 27.0)],
        0.6,
    );
    scene.push_tile(1, TRANSLUCENT_MOD, tmod_0);
    scene.push_tile(1, TRANSLUCENT_MOD, tmod_1);

    scene.finalize_regions();
    scene
}

fn build_modifier_two_volume_scene() -> TestScene {
    let mut scene = TestScene::new(2, 1, 0.25, 0xFF10_1820);
    // Two-volume mode: FPU_SHAD_SCALE bit 8 == 0!
    scene.registers.shadow_scale = 0x0000;

    // Tile 0: Opaque two-volume quad (Area 0 = red, Area 1 = bright cyan).
    let op_2v = scene.store_two_volume_quad(TwoVolQuad {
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
    scene.push_tile(0, OPAQUE, op_2v);
    let m0 = scene.store_modifier_tri(VOL_NORMAL, [(8.0, 8.0), (24.0, 8.0), (24.0, 23.0)], 0.8);
    let m1 = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(8.0, 8.0), (24.0, 23.0), (8.0, 23.0)],
        0.8,
    );
    scene.push_tile(0, OPAQUE_MOD, m0);
    scene.push_tile(0, OPAQUE_MOD, m1);

    // Tile 1: Translucent two-volume quad (Area 0 = alpha-blended yellow,
    // Area 1 = additive magenta!) evaluated against translucent modifier volume.
    let tr_2v = scene.store_two_volume_quad(TwoVolQuad {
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
    scene.push_tile(1, TRANSLUCENT, tr_2v);
    let tm0 = scene.store_modifier_tri(VOL_NORMAL, [(40.0, 6.0), (56.0, 6.0), (56.0, 25.0)], 0.75);
    let tm1 = scene.store_modifier_tri(
        VOL_INSIDE_LAST,
        [(40.0, 6.0), (56.0, 25.0), (40.0, 25.0)],
        0.75,
    );
    scene.push_tile(1, TRANSLUCENT_MOD, tm0);
    scene.push_tile(1, TRANSLUCENT_MOD, tm1);

    scene.finalize_regions();
    scene
}

#[test]
fn gpu04_modifier_volumes_cheap_shadow_and_two_volume_exact_parity() {
    let cheap = build_modifier_cheap_shadow_scene();
    verify_exact_parity(&cheap, 64, 32, "gpu04_cheap_shadow");

    let two_vol = build_modifier_two_volume_scene();
    let snap = two_vol.snapshot();
    let (translated, _) = translate_snapshot(&snap, TranslateConfig::native(64, 32)).unwrap();
    assert_eq!(translated.draw_list.inside_variants().len(), 2);
    assert_eq!(translated.stats.opaque_modifier_primitives, 2);
    assert_eq!(translated.stats.translucent_modifier_primitives, 2);
    verify_exact_parity(&two_vol, 64, 32, "gpu04_two_volume");
}

// ---------------------------------------------------------------------------
// GPU-05: All 4 fog modes, all 8 blend factors, secondary accumulation buffer,
// and FOG_CLAMP_MIN / FOG_CLAMP_MAX on primitives & background.
// ---------------------------------------------------------------------------

fn build_all_fog_modes_scene() -> TestScene {
    let mut scene = TestScene::new(2, 1, 0.25, 0xFF10_2030);
    scene.registers.fog_table_colour = 0x00D0_E0F0;
    scene.registers.fog_vertex_colour = 0x00F0_8020;
    // Density = mantissa 0x80 (= 128 * 2^-7 = 1.0) * 2^2 = 4.0 -> depth * 4.0.
    scene.registers.fog_density = 0x0000_8002;
    for (idx, entry) in scene.fog_table.iter_mut().enumerate() {
        let this = u32::try_from((idx * 2).min(255)).unwrap();
        let next = u32::try_from((idx * 2 + 1).min(255)).unwrap();
        *entry = (this << 8) | next;
    }

    // Simple 8x8 white twiddled texture at 0x0001_0000 for PerVertex fog (requires TEXTURED | OFFSET).
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xFFFF);
        }
    }
    let tex = ARGB4444 | (0x0001_0000 / 8);

    // Quad 0: NoFog.
    let q_none = scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 16, 32], 0.5, 0xFFE0_3020, false);
    // Quad 1: LookUpTable fog (bits 23:22 == 0) at depth 0.75 (0.75 * 4 = 3.0).
    let q_table_fog =
        scene.store_flat_quad(ALWAYS, SRC_ONE, [16, 0, 32, 32], 0.75, 0xFFE0_3020, false);
    // Quad 2: PerVertex fog using offset alpha 0xA0 + specular RGB 0x10_08_04.
    let q_vert = scene.store_textured_quad(TexQuad {
        isp: ALWAYS | TEXTURED | OFFSET,
        tsp: SRC_ONE | FOG_VERTEX | SHADE_MODULATE,
        tex,
        rect: [32, 0, 48, 32],
        z: 0.5,
        base: 0xFF20_A040,
        offset: Some(0xA010_0804),
    });
    // Quad 3: LookUpTable2 (replaces RGB with FOG_COL_RAM and alpha with fog table)
    // blended via SrcAlpha / InvSrcAlpha over opaque green base!
    let q_mode_three_backdrop =
        scene.store_flat_quad(ALWAYS, REPLACE, [48, 0, 64, 32], 0.4, 0xFF20_C040, false);
    let q_fog_mode_three = scene.store_flat_quad(
        0,
        SRC_ALPHA | DST_INV_SRC_ALPHA | FOG_TABLE2 | USE_ALPHA,
        [48, 0, 64, 32],
        0.9,
        0xFF10_1010,
        false,
    );

    for entry in [q_none, q_table_fog, q_vert, q_mode_three_backdrop] {
        scene.push_all(OPAQUE, entry);
    }
    scene.push_all(TRANSLUCENT, q_fog_mode_three);
    scene.finalize_regions();
    scene
}

fn build_blend_and_secondary_accum_scene() -> TestScene {
    let mut scene = TestScene::new(2, 1, 0.25, 0xFF30_6090);
    populate_blend_tile0(&mut scene);
    populate_blend_tile1(&mut scene);
    scene.finalize_regions();
    scene
}

fn populate_blend_tile0(scene: &mut TestScene) {
    // Src=Zero, Dst=Zero, NoFog.
    let op_zero = scene.store_flat_quad(ALWAYS, NO_FOG, [0, 0, 16, 16], 0.5, 0xFFE0_4020, false);
    let op_add = scene.store_flat_quad(
        ALWAYS,
        SRC_ONE | DST_ONE | NO_FOG,
        [16, 0, 32, 16],
        0.5,
        0xFF40_80C0,
        false,
    );
    let op_to_sec = scene.store_flat_quad(
        ALWAYS,
        SRC_ONE | DST_SELECT | NO_FOG | USE_ALPHA,
        [0, 16, 32, 32],
        0.5,
        0x90D0_5030,
        false,
    );
    scene.push_tile(0, OPAQUE, op_zero);
    scene.push_tile(0, OPAQUE, op_add);
    scene.push_tile(0, OPAQUE, op_to_sec);

    let tr_base = scene.store_flat_quad(0, REPLACE, [0, 16, 32, 32], 0.6, 0xFF20_40A0, false);
    let tr_from_sec = scene.store_flat_quad(
        0,
        SRC_ALPHA | DST_INV_SRC_ALPHA | SRC_SELECT | NO_FOG | USE_ALPHA,
        [0, 16, 32, 32],
        0.7,
        0xFF00_0000,
        false,
    );
    scene.push_tile(0, TRANSLUCENT, tr_base);
    scene.push_tile(0, TRANSLUCENT, tr_from_sec);
}

fn populate_blend_tile1(scene: &mut TestScene) {
    let t1_base = scene.store_flat_quad(
        ALWAYS,
        REPLACE | USE_ALPHA,
        [32, 0, 64, 32],
        0.4,
        0x6080_A0C0,
        false,
    );
    scene.push_tile(1, OPAQUE, t1_base);

    let b_other = scene.store_flat_quad(
        0,
        SRC_OTHER | DST_INV_OTHER | NO_FOG | USE_ALPHA,
        [32, 0, 48, 16],
        0.6,
        0x80C0_6040,
        false,
    );
    let b_inv_other = scene.store_flat_quad(
        0,
        SRC_INV_OTHER | DST_OTHER | NO_FOG | USE_ALPHA,
        [48, 0, 64, 16],
        0.6,
        0x8040_90E0,
        false,
    );
    let b_dst_alpha = scene.store_flat_quad(
        0,
        SRC_DST_ALPHA | DST_INV_DST_ALPHA | NO_FOG | USE_ALPHA,
        [32, 16, 48, 32],
        0.6,
        0xA0E0_3050,
        false,
    );
    let b_add = scene.store_flat_quad(0, ADDITIVE_BLEND, [48, 16, 64, 32], 0.6, 0xFF90_8070, false);
    for entry in [b_other, b_inv_other, b_dst_alpha, b_add] {
        scene.push_tile(1, TRANSLUCENT, entry);
    }
}

fn build_colour_clamp_scene() -> TestScene {
    let mut scene = TestScene::new(1, 1, 0.25, 0xFF00_0000);
    // Test normal range on R/G, and inverted bounds (min > max -> min wins!) on B.
    scene.registers.clamp_min = 0x4020_30B0; // A=0x40, R=0x20, G=0x30, B=0xB0
    scene.registers.clamp_max = 0xD0C0_A060; // A=0xD0, R=0xC0, G=0xA0, B=0x60 (< 0xB0!)

    // Clamped background!
    scene.set_background_flat(0, REPLACE | COLOUR_CLAMP | USE_ALPHA, 0.25, 0x2010_E080);

    // Clamped opaque quad.
    let q_clamped = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | COLOUR_CLAMP | USE_ALPHA,
        [4, 4, 28, 16],
        0.5,
        0xF0F0_10FF,
        false,
    );
    // Unclamped opaque quad (colour_clamp bit clear -> untouched).
    let q_unclamped = scene.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [4, 18, 28, 30],
        0.5,
        0xF0F0_1020,
        false,
    );
    scene.push_all(OPAQUE, q_clamped);
    scene.push_all(OPAQUE, q_unclamped);
    scene.finalize_regions();
    scene
}

#[test]
fn gpu05_fog_blend_secondary_accum_and_colour_clamp_exact_parity() {
    let fog = build_all_fog_modes_scene();
    verify_exact_parity(&fog, 64, 32, "gpu05_all_fog_modes");

    let blend = build_blend_and_secondary_accum_scene();
    verify_exact_parity(&blend, 64, 32, "gpu05_blend_and_secondary_accum");

    let clamp = build_colour_clamp_scene();
    verify_exact_parity(&clamp, 32, 32, "gpu05_colour_clamp");
}

#[test]
fn gpu05_half_offset_split_table_fog_and_rtt_validation_guards() {
    // Sloped-depth triangle with HALF_OFFSET = 1 (ISP pixel centre 0.5, TSP corner 0.0)
    // and LookUpTable fog: fog depth must evaluate at the TSP sample point!
    let mut scene = TestScene::new(1, 1, 0.25, 0xFF10_2030);
    scene.registers.half_offset = 1;
    scene.registers.fog_table_colour = 0x00E0_F0FF;
    scene.registers.fog_density = 0x0000_8002; // density = 4.0
    for (idx, entry) in scene.fog_table.iter_mut().enumerate() {
        let this = u32::try_from((idx * 2).min(255)).unwrap();
        let next = u32::try_from((idx * 2 + 1).min(255)).unwrap();
        *entry = (this << 8) | next;
    }
    let mut words = vec![ALWAYS, SRC_ONE, 0];
    for (x, y, z) in [
        (0.0_f32, 0.0_f32, 0.25_f32),
        (32.0, 0.0, 1.0),
        (32.0, 32.0, 0.25),
    ] {
        words.extend([x, y, z].map(f32::to_bits));
        words.push(0xFFD0_4020);
    }
    let start = scene.append_params(&words);
    scene.push_all(OPAQUE, 0x8020_0000 | start);
    scene.finalize_regions();
    verify_exact_parity(&scene, 32, 32, "gpu05_half_offset1_table_fog");

    // Verify RttReadback rejects oversized readout dimensions, mismatched frame buffers,
    // and unaligned explicit RttConfig before mutating VRAM.
    let mut vram = vec![0x5A_u8; SIZE as usize];
    assert_eq!(
        RttReadback::read_framebuffer_rgba8(
            &vram,
            0,
            0,
            0,
            0x8000_0000,
            0x4000_0000,
            VramGeometry::DREAMCAST,
        ),
        Err(RttReadbackError::InvalidFrameDimensions {
            width: 0x8000_0000,
            height: 0x4000_0000,
        })
    );

    let short_frame = crate::draw3d::ReadbackFrame {
        width: 4,
        height: 4,
        rgba8: vec![0; 8],
    };
    let valid_rtt = RttReadback::from_registers(&scene.registers);
    assert_eq!(
        valid_rtt.write_to_vram(
            &short_frame,
            InternalScale::NATIVE,
            VramGeometry::DREAMCAST,
            &mut vram,
        ),
        Err(RttReadbackError::InvalidFrameBufferLength {
            expected: 64,
            actual: 8,
        })
    );

    let mut bad_cfg = RttConfig::from_registers(&scene.registers);
    bad_cfg.base_address = 0x007F_FFFF;
    let full_frame = crate::draw3d::ReadbackFrame::filled(4, 4, [1, 2, 3, 255]).unwrap();
    assert!(matches!(
        RttReadback::from_config(bad_cfg).write_to_vram(
            &full_frame,
            InternalScale::NATIVE,
            VramGeometry::DREAMCAST,
            &mut vram,
        ),
        Err(RttReadbackError::InvalidConfig(_))
    ));
    // VRAM must remain completely untouched after rejected writes.
    assert!(vram.iter().all(|&byte| byte == 0x5A));
}

// ---------------------------------------------------------------------------
// GPU-06: Render to texture (RTT) pack-to-VRAM, surgical TextureAtlas
// invalidation, Pass 2 sampling rendered RTT texture, scaler/interlace,
// dither/kval/alpha_threshold, and FB_R_CTRL (fb_concat) readout.
// ---------------------------------------------------------------------------

fn build_rtt_pass1_scene(fb_w_ctrl: u32, stride_8b: u32) -> TestScene {
    let mut pass1 = TestScene::new(1, 1, 0.25, 0x4020_4080);
    pass1.registers.write_control = fb_w_ctrl;
    pass1.registers.write_stride = stride_8b;
    pass1.registers.write_start = [RTT_WIDE_ADDR, 0];

    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            pass1.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xF0F0);
        }
    }
    for offset in (0..32 * 32 * 2_u32).step_by(2) {
        pass1.put_wide_u16(RTT_TEX_OFFSET + offset, 0xAAAA);
    }
    let q1 = pass1.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [2, 2, 18, 28],
        0.6,
        0xFFE8_4828,
        false,
    );
    let q2 = pass1.store_flat_quad(
        GREATER_OR_EQUAL,
        REPLACE | USE_ALPHA,
        [14, 6, 30, 30],
        0.7,
        0x6020_E090,
        false,
    );
    pass1.push_all(OPAQUE, q1);
    pass1.push_all(OPAQUE, q2);
    pass1.finalize_regions();
    pass1
}

fn verify_rtt_format_roundtrip(
    name: &str,
    fb_w_ctrl: u32,
    stride_8b: u32,
    tex_fmt_bits: Option<u32>,
    backend: &mut SoftwareFallbackBackend,
    report: &mut ParityReport,
) {
    let pass1 = build_rtt_pass1_scene(fb_w_ctrl, stride_8b);
    let snap1 = pass1.snapshot();

    let mut atlas = GpuTextureAtlas::new();
    let unrelated_ctrl = TextureControl(ARGB4444 | (0x0001_0000 / 8));
    let unrelated_binding = atlas.bind_texture(
        &snap1,
        IspTspWord(TEXTURED),
        TspWord(REPLACE),
        unrelated_ctrl,
    );
    let stale_rtt_ctrl =
        TextureControl(RASTER | tex_fmt_bits.unwrap_or(ARGB4444) | (RTT_TEX_OFFSET / 8));
    let stale_rtt_tsp = TspWord(REPLACE | SHADE_MODULATE_ALPHA | tex_size(2, 2));
    let stale_binding =
        atlas.bind_texture(&snap1, IspTspWord(TEXTURED), stale_rtt_tsp, stale_rtt_ctrl);
    assert_eq!(atlas.texture_count(), 2);

    let mut ref_vram = pass1.memory.clone();
    render(&snap1, &mut ref_vram);

    let translated1 =
        translate_snapshot_with_atlas(&snap1, TranslateConfig::native(32, 32), &mut atlas).unwrap();
    let frame1 = backend
        .submit_and_readback_with_textures(&translated1.draw_list, Some(&atlas))
        .unwrap();

    let mut gpu_vram = pass1.memory.clone();
    let wb_report = RttReadback::from_registers(&snap1.registers)
        .write_to_vram_and_invalidate(
            &frame1,
            InternalScale::NATIVE,
            VramGeometry::DREAMCAST,
            &mut gpu_vram,
            &mut atlas,
        )
        .unwrap();
    assert!(wb_report.wide_path);
    assert_eq!(wb_report.pixels_written, 32 * 32);
    assert!(!wb_report.invalidated_ranges.is_empty());
    assert_eq!(
        gpu_vram, ref_vram,
        "gpu06 RTT format {name} VRAM bytes diverged from top-pvr2"
    );
    assert!(atlas.binding(stale_binding.texture_id).is_none());
    assert!(atlas.binding(unrelated_binding.texture_id).is_some());

    if let Some(fmt_bits) = tex_fmt_bits {
        verify_rtt_pass2_sampling(
            name,
            fmt_bits,
            &gpu_vram,
            stale_binding,
            &mut atlas,
            backend,
            report,
        );
    }
}

fn verify_rtt_pass2_sampling(
    name: &str,
    fmt_bits: u32,
    gpu_vram: &[u8],
    stale_binding: GpuTextureBinding,
    atlas: &mut GpuTextureAtlas,
    backend: &mut SoftwareFallbackBackend,
    report: &mut ParityReport,
) {
    let mut pass2 = TestScene::new(1, 1, 0.25, 0xFF00_0000);
    let rtt_bytes = 32 * 32 * 2_usize;
    let start = RTT_TEX_OFFSET as usize;
    pass2.memory[start..start + rtt_bytes].copy_from_slice(&gpu_vram[start..start + rtt_bytes]);
    let sample_quad = pass2.store_textured_quad(TexQuad {
        isp: ALWAYS | TEXTURED,
        tsp: REPLACE | SHADE_MODULATE_ALPHA | tex_size(2, 2),
        tex: RASTER | fmt_bits | (RTT_TEX_OFFSET / 8),
        rect: [0, 0, 32, 32],
        z: 0.5,
        base: 0xFFFF_FFFF,
        offset: None,
    });
    pass2.push_all(OPAQUE, sample_quad);
    pass2.finalize_regions();

    let snap2 = pass2.snapshot();
    let expected2 = render_pvr2_rgba8(&snap2, 32, 32);

    let translated2 =
        translate_snapshot_with_atlas(&snap2, TranslateConfig::native(32, 32), atlas).unwrap();
    let fresh_binding = atlas
        .binding(stale_binding.texture_id)
        .expect("Pass 2 re-decoded the invalidated RTT texture");
    assert!(fresh_binding.invalidation.revision > stale_binding.invalidation.revision);

    let actual2 = backend
        .submit_and_readback_with_textures(&translated2.draw_list, Some(atlas))
        .unwrap();
    let diff = compare_rgba8(&expected2, &actual2.rgba8, 32, 32, CompareMask::Full).unwrap();
    report.record(format!("gpu06_rtt_pass2_{name}"), diff);
}

#[test]
fn gpu06_rtt_end_to_end_pack_invalidate_and_second_pass_sampling_parity() {
    let formats: [(&str, u32, u32, Option<u32>); 4] = [
        ("rgb565", 1, 8, Some(RGB565)),
        ("argb4444", 2, 8, Some(ARGB4444)),
        ("argb1555", 3 | (0x80 << 16), 8, Some(0)),
        ("argb8888", 6, 16, None),
    ];
    let mut report = ParityReport::new();
    let mut backend = SoftwareFallbackBackend::default();
    for (name, fb_w_ctrl, stride_8b, tex_fmt_bits) in formats {
        verify_rtt_format_roundtrip(
            name,
            fb_w_ctrl,
            stride_8b,
            tex_fmt_bits,
            &mut backend,
            &mut report,
        );
    }
    assert_eq!(report.total_features(), 3);
    assert!(report.all_exact(), "gpu06 RTT parity failed:\n{report}");
}

fn verify_fb_concat_readout(gpu_vram: &[u8], ref_vram: &[u8], stride_8b: u32) {
    let fb_r_ctrl = (1 << 2) | (0b101 << 4); // RGB565 + fb_concat = 5
    let readout = RttReadback::read_framebuffer_rgba8(
        gpu_vram,
        fb_r_ctrl,
        FRAME,
        stride_8b * 8,
        32,
        64,
        VramGeometry::DREAMCAST,
    )
    .unwrap();
    let mut ref_line = [Output::default(); 32];
    for row in 0..64_u32 {
        read_line_with(
            ref_vram,
            fb_r_ctrl,
            FRAME + row * (stride_8b * 8),
            &mut ref_line,
            VramGeometry::DREAMCAST,
        );
        for (col, out) in ref_line.iter().enumerate() {
            let off = ((row as usize) * 32 + col) * 4;
            assert_eq!(
                &readout[off..off + 3],
                &out.colour,
                "fb_concat readout mismatch at ({col}, {row})"
            );
        }
    }
}

#[test]
fn gpu06_rtt_all_pack_formats_dither_scaler_interlace_and_fb_concat_parity() {
    let mut backend = SoftwareFallbackBackend::default();

    let cases: [(&str, u32, u32, u32, u32); 7] = [
        ("rgb0555_dither_kval", (1 << 3) | (0x80 << 8), 8, 0, 0),
        ("rgb565_dither", 1 | (1 << 3), 8, 0, 0),
        ("argb4444_dither", 2 | (1 << 3), 8, 0, 0),
        ("rgb888_24bit", 4, 12, 0, 0),
        ("argb0888_kval", 5 | (0xAB << 8), 16, 0, 0),
        ("interlace_field1_half_xy", 1, 4, 0x0003_0800, 0x8040),
        ("interlace_field2_half_y", 6, 16, 0x0006_0800, 0x8040),
    ];

    for (name, fb_w_ctrl, stride_8b, scaler_ctl, y_coeff) in cases {
        let mut scene = TestScene::new(1, 2, 0.25, 0xA013_3779);
        scene.registers.write_control = fb_w_ctrl;
        scene.registers.write_stride = stride_8b;
        scene.registers.scaler = scaler_ctl;
        scene.registers.y_coeff = y_coeff;
        let top = scene.store_flat_quad(
            GREATER_OR_EQUAL,
            REPLACE | USE_ALPHA,
            [2, 2, 30, 30],
            0.5,
            0xD5E7_9B3D,
            false,
        );
        let bot = scene.store_flat_quad(
            GREATER_OR_EQUAL,
            REPLACE | USE_ALPHA,
            [4, 34, 28, 62],
            0.5,
            0x733B_C5F1,
            false,
        );
        scene.push_all(OPAQUE, top);
        scene.push_all(OPAQUE, bot);
        scene.finalize_regions();

        let snap = scene.snapshot();
        let mut ref_vram = scene.memory.clone();
        render(&snap, &mut ref_vram);

        let (translated, _) = translate_snapshot(&snap, TranslateConfig::native(32, 64)).unwrap();
        let frame = backend.submit_and_readback(&translated.draw_list).unwrap();
        let mut gpu_vram = scene.memory.clone();
        RttReadback::from_registers(&snap.registers)
            .write_to_vram(
                &frame,
                InternalScale::NATIVE,
                VramGeometry::DREAMCAST,
                &mut gpu_vram,
            )
            .unwrap();
        assert_eq!(
            gpu_vram, ref_vram,
            "gpu06 case {name} diverged byte-for-byte from top-pvr2"
        );

        if name == "rgb565_dither" {
            verify_fb_concat_readout(&gpu_vram, &ref_vram, stride_8b);
        }
    }
}

#[test]
fn gpu03_06_combined_parity_report_verifies_all_exact() {
    struct CorpusCase {
        name: &'static str,
        build: fn() -> TestScene,
        width: u32,
        height: u32,
    }

    let cases = [
        CorpusCase {
            name: "gpu03_translucent_autosort_vs_presort",
            build: build_translucent_autosort_vs_presort_scene,
            width: 64,
            height: 32,
        },
        CorpusCase {
            name: "gpu04_modifier_cheap_shadow",
            build: build_modifier_cheap_shadow_scene,
            width: 64,
            height: 32,
        },
        CorpusCase {
            name: "gpu04_modifier_two_volume",
            build: build_modifier_two_volume_scene,
            width: 64,
            height: 32,
        },
        CorpusCase {
            name: "gpu05_all_fog_modes",
            build: build_all_fog_modes_scene,
            width: 64,
            height: 32,
        },
        CorpusCase {
            name: "gpu05_blend_and_secondary_accum",
            build: build_blend_and_secondary_accum_scene,
            width: 64,
            height: 32,
        },
        CorpusCase {
            name: "gpu05_colour_clamp",
            build: build_colour_clamp_scene,
            width: 32,
            height: 32,
        },
    ];

    let mut report = ParityReport::new();
    let mut backend = SoftwareFallbackBackend::default();

    for case in cases {
        let scene = (case.build)();
        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, case.width, case.height);
        let (translated, atlas) =
            translate_snapshot(&snap, TranslateConfig::native(case.width, case.height)).unwrap();
        let actual = if atlas.is_empty() {
            backend.submit_and_readback(&translated.draw_list).unwrap()
        } else {
            backend
                .submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
                .unwrap()
        };
        let diff = compare_rgba8(
            &expected,
            &actual.rgba8,
            case.width,
            case.height,
            CompareMask::Full,
        )
        .unwrap();
        report.record(case.name, diff);
    }

    assert_eq!(report.total_features(), 6);
    assert_eq!(report.failing_features(), 0);
    assert!(
        report.all_exact(),
        "GPU-03..06 parity report failed:\n{report}"
    );
}
