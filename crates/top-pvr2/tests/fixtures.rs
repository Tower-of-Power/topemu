// SPDX-License-Identifier: MPL-2.0
//! Specification picture fixtures and reference comparison harness (`PVR-24`),
//! plus the `FAST-PATHS.md` exact-vs-cached equivalence gate for `PVR-23`.
//!
//! Every fixture is project-authored from Sega's *Dreamcast / `Dev.Box` System
//! Architecture* (zero external or copyrighted assets). Each fixture compares
//! rendered pixels pixel-for-pixel and by deterministic `FNV-1a` 64-bit digest
//! against its analytical reference frame, and verifies 100% byte-for-byte
//! equality between uncached [`top_pvr2::frame::render`] and cached
//! [`top_pvr2::frame::render_cached`].

use std::fmt;

use top_pvr2::cache::TextureCache;
use top_pvr2::frame::{render, render_cached};
use top_pvr2::readout::{Output, read_line};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2_format::texture::{
    PixelFormat, SIZE, VQ_CODEBOOK_BYTES, level_byte_offset, twiddled_index, view32_to_view64,
    vq_codebook_offset,
};

const REGIONS: u32 = 0x0010_0000;
const LISTS: u32 = 0x0011_0000;
const FRAME: u32 = 0x0020_0000;
const RTT_ADDR: u32 = 0x0040_0000;

const OPAQUE: usize = 0;
const OPAQUE_VOLUME: usize = 1;
const TRANSLUCENT: usize = 2;
const PUNCH_THROUGH: usize = 4;

const LESS: u32 = 1 << 29;
const GREATER: u32 = 4 << 29;
const GREATER_OR_EQUAL: u32 = 6 << 29;
const ALWAYS: u32 = 7 << 29;
const INSIDE_LAST: u32 = 1 << 29;
const OUTSIDE_LAST: u32 = 2 << 29;
const TEXTURED: u32 = 1 << 25;
const OFFSET: u32 = 1 << 24;
const SHADOW: u32 = 1 << 24;

const SRC_ONE: u32 = 1 << 29;
const SRC_ALPHA: u32 = 4 << 29;
const DST_ONE: u32 = 1 << 26;
const DST_INV_SRC_ALPHA: u32 = 5 << 26;
const FOG_TABLE: u32 = 0;
const FOG_VERTEX: u32 = 1 << 22;
const NO_FOG: u32 = 2 << 22;
const FOG_TABLE2: u32 = 3 << 22;
const COLOUR_CLAMP: u32 = 1 << 21;
const USE_ALPHA: u32 = 1 << 20;
const FLIP_U: u32 = 1 << 18;
const FLIP_V: u32 = 1 << 17;
const CLAMP_U: u32 = 1 << 16;
const CLAMP_V: u32 = 1 << 15;
const BILINEAR: u32 = 1 << 13;
const TRILINEAR_A: u32 = 2 << 13;
const TRILINEAR_B: u32 = 3 << 13;
const SHADE_MODULATE: u32 = 1 << 6;
const SHADE_MODULATE_ALPHA: u32 = 3 << 6;

const REPLACE: u32 = SRC_ONE | NO_FOG;
const ADD: u32 = SRC_ONE | DST_ONE | NO_FOG;
const ALPHA_BLEND: u32 = SRC_ALPHA | DST_INV_SRC_ALPHA | NO_FOG | USE_ALPHA;

const RASTER: u32 = 1 << 26;
const STRIDE: u32 = 1 << 25;
const RGB565: u32 = 1 << 27;
const ARGB4444: u32 = 2 << 27;
const YUV422: u32 = 3 << 27;
const BUMP_MAP: u32 = 4 << 27;
const PALETTE4: u32 = 5 << 27;
const PALETTE8: u32 = 6 << 27;
const VQ: u32 = 1 << 30;
const MIP_MAPPED: u32 = 1 << 31;

// Recorded deterministic FNV-1a 64-bit digests for the 9 specification fixtures.
const DIGEST_OPAQUE_DEPTH: u64 = 0xA552_F6DD_B07E_C6A5;
const DIGEST_PUNCH_THROUGH: u64 = 0x7E37_C12B_F0B5_AC25;
const DIGEST_TRANSLUCENT_BLENDING: u64 = 0xDC11_B145_D2EE_1B25;
const DIGEST_MODIFIER_VOLUMES: u64 = 0x97B7_BDE1_D6E4_D325;
const DIGEST_TWO_VOLUME: u64 = 0x6264_FBB7_294D_0325;
const DIGEST_ALL_TEX_FORMATS: u64 = 0x8DBF_8701_413B_D2A5;
const DIGEST_FILTERING_MIP: u64 = 0x915C_ECFA_7D93_B325;
const DIGEST_FOG_AND_CLAMP: u64 = 0x88BE_4F81_CC57_BF25;
const DIGEST_RTT_RGB555: u64 = 0x02CB_6334_2C1B_F325;
const DIGEST_RTT_RGB565: u64 = 0x3259_D12B_316E_9325;
const DIGEST_RTT_RGB888: u64 = 0x3259_D12B_316E_9325;
const DIGEST_RTT_ARGB8888: u64 = 0x3259_D12B_316E_9325;

const FNV_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01B3;

const fn d_adjust(value: u32) -> u32 {
    (value & 0x0F) << 8
}

const fn tex_size(u_code: u32, v_code: u32) -> u32 {
    ((u_code & 7) << 3) | (v_code & 7)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn frame_digest(pixels: &[[u8; 4]]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for pixel in pixels {
        for &byte in pixel {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

/// Diagnostic report produced when a rendered fixture diverges from its
/// recorded reference frame.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FrameMismatch {
    fixture: &'static str,
    first_x: u32,
    first_y: u32,
    expected_pixel: [u8; 4],
    actual_pixel: [u8; 4],
    diff_count: usize,
    expected_digest: u64,
    actual_digest: u64,
}

impl fmt::Display for FrameMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "fixture '{}' mismatch: {} differing pixel(s), first at ({}, {}): expected {:02X?}, actual {:02X?} (digest expected {:016X}, actual {:016X})",
            self.fixture,
            self.diff_count,
            self.first_x,
            self.first_y,
            self.expected_pixel,
            self.actual_pixel,
            self.expected_digest,
            self.actual_digest
        )
    }
}

fn compare_frames(
    fixture: &'static str,
    width: u32,
    height: u32,
    expected: &[[u8; 4]],
    actual: &[[u8; 4]],
    expected_digest: u64,
) -> Result<(), FrameMismatch> {
    let expected_len = (width * height) as usize;
    assert_eq!(expected.len(), expected_len, "{fixture}: expected size");
    assert_eq!(actual.len(), expected_len, "{fixture}: actual size");
    assert_eq!(
        frame_digest(expected),
        expected_digest,
        "{fixture}: recorded digest out of sync with reference generator"
    );

    let actual_digest = frame_digest(actual);
    let mut first: Option<(u32, u32, [u8; 4], [u8; 4])> = None;
    let mut diff_count = 0_usize;
    for (idx, (&exp, &act)) in expected.iter().zip(actual).enumerate() {
        if exp != act {
            diff_count += 1;
            if first.is_none() {
                let pos = u32::try_from(idx).unwrap();
                first = Some((pos % width, pos / width, exp, act));
            }
        }
    }
    if let Some((first_x, first_y, expected_pixel, actual_pixel)) = first {
        return Err(FrameMismatch {
            fixture,
            first_x,
            first_y,
            expected_pixel,
            actual_pixel,
            diff_count,
            expected_digest,
            actual_digest,
        });
    }
    if actual_digest != expected_digest {
        return Err(FrameMismatch {
            fixture,
            first_x: 0,
            first_y: 0,
            expected_pixel: expected[0],
            actual_pixel: actual[0],
            diff_count: 0,
            expected_digest,
            actual_digest,
        });
    }
    Ok(())
}

// Analytical pixel arithmetic mirroring top-pvr2/src/shade.rs and texture.rs.
fn scaled(value: u8, factor: u8) -> u32 {
    let f = u32::from(factor);
    u32::from(value) * (f + (f >> 7))
}

fn sat_u8(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(0xFF)
}

fn product(value: u8, factor: u8) -> u8 {
    sat_u8(scaled(value, factor) >> 8)
}

fn mix(one: u8, other: u8, factor: u8) -> u8 {
    sat_u8((scaled(one, factor) + scaled(other, !factor)) >> 8)
}

fn blend_alpha(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    core::array::from_fn(|c| sat_u8((scaled(src[c], src[0]) + scaled(dst[c], !src[0])) >> 8))
}

fn blend_add(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    core::array::from_fn(|c| sat_u8((scaled(src[c], 0xFF) + scaled(dst[c], 0xFF)) >> 8))
}

fn yuv_ref(y: u8, u: u8, v: u8) -> [u8; 4] {
    let y = i32::from(y);
    let u = i32::from(u) - 128;
    let v = i32::from(v) - 128;
    let clamp = |val: i32| u8::try_from(val.clamp(0, 255)).unwrap_or(0xFF);
    [
        0xFF,
        clamp(y + 11 * v / 8),
        clamp(y - (11 * u + 22 * v) / 32),
        clamp(y + 55 * u / 32),
    ]
}

fn argb4444_rep(word: u16) -> [u8; 4] {
    [12_u32, 8, 4, 0].map(|shift| {
        let nibble = ((u32::from(word) >> shift) & 0x0F).to_le_bytes()[0];
        (nibble << 4) | nibble
    })
}

#[derive(Clone, Copy)]
struct TexturedQuad {
    isp: u32,
    tsp: u32,
    tex: u32,
    rect: [u16; 4],
    uv: [f32; 4],
    z: f32,
    base: u32,
    offset: Option<u32>,
}

#[derive(Clone, Copy)]
struct ExpectedFrame<'a> {
    name: &'static str,
    width: u32,
    height: u32,
    pixels: &'a [[u8; 4]],
    digest: u64,
}

/// Minimal synthetic scene builder targeting 1 or 2 horizontal 32x32 tiles.
struct SceneBuilder {
    memory: Vec<u8>,
    palette: [u32; 1024],
    fog_table: [u32; 128],
    registers: Registers,
    param_end: u32,
    tiles: Vec<([Vec<u32>; 5], bool)>,
}

impl SceneBuilder {
    fn new(tile_count: usize, bg_depth: f32, bg_colour: u32) -> Self {
        let width_tiles = u32::try_from(tile_count).unwrap();
        let mut builder = Self {
            memory: vec![0; SIZE as usize],
            palette: [0; 1024],
            fog_table: [0; 128],
            registers: Registers {
                region_base: REGIONS,
                param_config: 1 << 21, // Type 2 (6 words)
                background_tag: 1 << 24,
                background_depth: bg_depth.to_bits(),
                half_offset: 3, // ISP + TSP pixel centres, zero texel offset
                alpha_reference: 0xFF,
                write_control: 6, // ARGB8888
                write_stride: width_tiles * 16,
                write_start: [FRAME, 0],
                clip_x: 0x07FF_0000,
                clip_y: 0x03FF_0000,
                ..Registers::default()
            },
            param_end: 0,
            tiles: (0..tile_count)
                .map(|_| ([const { Vec::new() }; 5], false))
                .collect(),
        };
        let max_x = u16::try_from(width_tiles * 32).unwrap();
        let _ = builder.store_flat_quad(0, REPLACE, [0, 0, max_x, 32], bg_depth, bg_colour);
        builder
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

    fn store_flat_quad(&mut self, isp: u32, tsp: u32, rect: [u16; 4], z: f32, colour: u32) -> u32 {
        let [x0, y0, x1, y1] = rect.map(f32::from);
        let mut words = vec![isp & !SHADOW, tsp, 0];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        let start = self.append_params(&words);
        0xA020_0000 | (isp & SHADOW) | start
    }

    fn store_flat_tri(
        &mut self,
        isp: u32,
        tsp: u32,
        corners: [(f32, f32); 3],
        z: f32,
        colour: u32,
    ) -> u32 {
        let mut words = vec![isp & !SHADOW, tsp, 0];
        for (x, y) in corners {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        let start = self.append_params(&words);
        0x8020_0000 | (isp & SHADOW) | start
    }

    fn store_textured_quad(&mut self, quad: TexturedQuad) -> u32 {
        let [x0, y0, x1, y1] = quad.rect.map(f32::from);
        let [u0, v0, u1, v1] = quad.uv;
        let skip = if quad.offset.is_some() { 4_u32 } else { 3_u32 };
        let mut words = vec![quad.isp & !SHADOW, quad.tsp, quad.tex];
        for (x, y, u, v) in [
            (x0, y0, u0, v0),
            (x1, y0, u1, v0),
            (x1, y1, u1, v1),
            (x0, y1, u0, v1),
        ] {
            words.extend([x, y, quad.z, u, v].map(f32::to_bits));
            words.push(quad.base);
            if let Some(off) = quad.offset {
                words.push(off);
            }
        }
        let start = self.append_params(&words);
        0xA000_0000 | (quad.isp & SHADOW) | (skip << 21) | start
    }

    fn push_all(&mut self, list: usize, entry: u32) {
        for (lists, _) in &mut self.tiles {
            lists[list].push(entry);
        }
    }

    fn push_tile(&mut self, tile_x: usize, list: usize, entry: u32) {
        self.tiles[tile_x].0[list].push(entry);
    }

    fn finalize_regions(&mut self) {
        let tiles = self.tiles.clone();
        let count = tiles.len();
        let mut region_addr = REGIONS;
        let mut list_addr = LISTS;
        for (tile_idx, (lists, pre_sort_flag)) in tiles.into_iter().enumerate() {
            let last = if tile_idx + 1 == count { 1 << 31 } else { 0 };
            let pre_sort = if pre_sort_flag { 1 << 29 } else { 0 };
            let tx = u32::try_from(tile_idx).unwrap();
            self.put_word(region_addr, last | pre_sort | (tx << 2));
            for (list_idx, items) in lists.into_iter().enumerate() {
                let slot_addr = region_addr + 4 + 4 * u32::try_from(list_idx).unwrap();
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

fn read_argb8888_frame(memory: &[u8], width: u32, height: u32, stride_bytes: u32) -> Vec<[u8; 4]> {
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let addr = FRAME + y * stride_bytes + x * 4;
            let place = view32_to_view64(addr) as usize;
            let [b, g, r, a] = [
                memory[place],
                memory[place + 1],
                memory[place + 2],
                memory[place + 3],
            ];
            pixels.push([a, r, g, b]);
        }
    }
    pixels
}

fn assert_vram_equal(label: &str, exact: &[u8], cached: &[u8]) {
    assert_eq!(exact.len(), cached.len(), "{label}: VRAM length mismatch");
    if let Some((offset, (&exp, &act))) = exact
        .iter()
        .zip(cached)
        .enumerate()
        .find(|(_, (a, b))| a != b)
    {
        panic!(
            "{label}: cached VRAM diverged from exact oracle at byte offset 0x{offset:06X}: expected 0x{exp:02X}, actual 0x{act:02X}"
        );
    }
}

/// Renders `scene` through BOTH the uncached exact renderer and `cache`,
/// verifies exact pixels and recorded `FNV-1a` 64-bit digest, and asserts 100%
/// VRAM byte equality (`FAST-PATHS.md`).
fn run_fixture_and_verify(
    scene: &mut SceneBuilder,
    expected: ExpectedFrame<'_>,
    cache: &mut TextureCache,
) {
    scene.finalize_regions();
    let snap = scene.snapshot();
    let mut exact_mem = scene.memory.clone();
    let mut cached_mem = scene.memory.clone();

    render(&snap, &mut exact_mem);
    render_cached(&snap, &mut cached_mem, cache);

    let stride_bytes = scene.registers.write_stride * 8;
    let exact_pixels =
        read_argb8888_frame(&exact_mem, expected.width, expected.height, stride_bytes);
    let cached_pixels =
        read_argb8888_frame(&cached_mem, expected.width, expected.height, stride_bytes);

    compare_frames(
        expected.name,
        expected.width,
        expected.height,
        expected.pixels,
        &exact_pixels,
        expected.digest,
    )
    .unwrap_or_else(|err| panic!("exact oracle failed: {err}"));
    compare_frames(
        expected.name,
        expected.width,
        expected.height,
        expected.pixels,
        &cached_pixels,
        expected.digest,
    )
    .unwrap_or_else(|err| panic!("cached render failed: {err}"));
    assert_vram_equal(expected.name, &exact_mem, &cached_mem);
}

#[test]
fn comparison_harness_reports_first_mismatch_coordinates() {
    let expected = vec![[0xFF, 0x10, 0x20, 0x30]; 16 * 16];
    let digest = frame_digest(&expected);
    assert_eq!(
        fnv1a_64(&[0xFF, 0x10, 0x20, 0x30]),
        frame_digest(&[[0xFF, 0x10, 0x20, 0x30]])
    );
    let mut mutated = expected.clone();
    mutated[7 * 16 + 5] = [0xFF, 0xAA, 0xBB, 0xCC];
    let err = compare_frames("synthetic_mismatch", 16, 16, &expected, &mutated, digest)
        .expect_err("must report mismatch");
    assert_eq!(err.first_x, 5);
    assert_eq!(err.first_y, 7);
    assert_eq!(err.diff_count, 1);
    assert_eq!(err.expected_pixel, [0xFF, 0x10, 0x20, 0x30]);
    assert_eq!(err.actual_pixel, [0xFF, 0xAA, 0xBB, 0xCC]);
    assert!(err.to_string().contains("(5, 7)"));
}

#[test]
fn fixture_01_opaque_depth_sort_and_equal_depth_tie_break() {
    let mut scene = SceneBuilder::new(1, 0.25, 0xFF10_2030);
    let tri_a = scene.store_flat_tri(
        GREATER_OR_EQUAL,
        REPLACE,
        [(0.0, 0.0), (32.0, 0.0), (0.0, 32.0)],
        0.5,
        0xFFE0_2020,
    );
    let tri_b = scene.store_flat_tri(
        GREATER_OR_EQUAL,
        REPLACE,
        [(16.0, 0.0), (32.0, 0.0), (32.0, 32.0)],
        0.75,
        0xFF20_E020,
    );
    let quad_c =
        scene.store_flat_quad(GREATER_OR_EQUAL, REPLACE, [0, 16, 16, 32], 0.5, 0xFF20_40F0);
    let quad_d = scene.store_flat_quad(GREATER, REPLACE, [8, 8, 28, 28], 0.5, 0xFFF0_E010);
    for entry in [tri_a, tri_b, quad_c, quad_d] {
        scene.push_all(OPAQUE, entry);
    }

    let mut expected = Vec::with_capacity(32 * 32);
    for y in 0..32_u32 {
        for x in 0..32_u32 {
            let mut colour = [0xFF, 0x10, 0x20, 0x30];
            let mut depth = 1_u32; // 0.25 -> 1, 0.5 -> 2, 0.75 -> 3
            if x + y <= 31 && 2 >= depth {
                colour = [0xFF, 0xE0, 0x20, 0x20];
                depth = 2;
            }
            if 2 * x >= 32 + y && 3 >= depth {
                colour = [0xFF, 0x20, 0xE0, 0x20];
                depth = 3;
            }
            if x < 16 && y >= 16 && 2 >= depth {
                colour = [0xFF, 0x20, 0x40, 0xF0];
                depth = 2;
            }
            if (8..28).contains(&x) && (8..28).contains(&y) && 2 > depth {
                colour = [0xFF, 0xF0, 0xE0, 0x10];
            }
            expected.push(colour);
        }
    }

    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "01_opaque_depth",
            width: 32,
            height: 32,
            pixels: &expected,
            digest: DIGEST_OPAQUE_DEPTH,
        },
        &mut cache,
    );
}

#[test]
fn fixture_02_punch_through_alpha_test_and_threshold() {
    let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
    scene.registers.alpha_reference = 0x80;
    let tex_base = 0x0001_0000_u32;
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let word = if (tx ^ ty) & 1 == 0 { 0xF2E4 } else { 0x4F00 };
            scene.put_wide_u16(tex_base + 2 * twiddled_index(tx, ty, 3, 3), word);
        }
    }

    let base_quad = scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 32, 32], 0.375, 0xFF20_2040);
    scene.push_all(OPAQUE, base_quad);
    let pt_tex = scene.store_textured_quad(TexturedQuad {
        isp: TEXTURED,
        tsp: REPLACE,
        tex: ARGB4444 | (tex_base / 8),
        rect: [0, 0, 16, 32],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.75,
        base: 0xFFFF_FFFF,
        offset: None,
    });
    let pt_mid = scene.store_flat_quad(0, REPLACE | USE_ALPHA, [0, 0, 32, 24], 0.5, 0x80E0_6010);
    let pt_fail =
        scene.store_flat_quad(0, REPLACE | USE_ALPHA, [16, 0, 32, 16], 0.875, 0x7FFF_FFFF);
    for entry in [pt_tex, pt_mid, pt_fail] {
        scene.push_all(PUNCH_THROUGH, entry);
    }

    let mut expected = Vec::with_capacity(32 * 32);
    for y in 0..32_u32 {
        for x in 0..32_u32 {
            let (tx, ty) = (x / 2, y / 4);
            let colour = if x < 16 && (tx ^ ty) & 1 == 0 {
                [0xFF, 0x22, 0xEE, 0x44]
            } else if y < 24 {
                [0xFF, 0xE0, 0x60, 0x10]
            } else {
                [0xFF, 0x20, 0x20, 0x40]
            };
            expected.push(colour);
        }
    }

    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "02_punch_through",
            width: 32,
            height: 32,
            pixels: &expected,
            digest: DIGEST_PUNCH_THROUGH,
        },
        &mut cache,
    );
    assert!(cache.stats().hits > 0);
}

#[test]
fn fixture_03_translucent_sorted_and_presorted_blending() {
    let mut scene = SceneBuilder::new(2, 0.125, 0xFF00_0000);
    scene.tiles[1].1 = true; // Tile 1 uses pre-sorted submission order

    // Tile 0: auto-sorted translucent + equal-depth tie-break + Alpha & Add blends.
    let bg0 = scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 32, 32], 0.25, 0xFF10_2030);
    scene.push_tile(0, OPAQUE, bg0);
    let t0_front = scene.store_flat_quad(0, ALPHA_BLEND, [0, 0, 32, 32], 0.75, 0x8000_00FF);
    let t0_mid = scene.store_flat_quad(0, ALPHA_BLEND, [0, 0, 16, 32], 0.5, 0x80FF_0000);
    let t0_tie = scene.store_flat_quad(0, ADD, [0, 16, 32, 32], 0.5, 0x0000_4000);
    for entry in [t0_front, t0_mid, t0_tie] {
        scene.push_tile(0, TRANSLUCENT, entry);
    }

    // Tile 1: pre-sorted submission order using polygon Z-compare.
    let bg1 = scene.store_flat_quad(ALWAYS, REPLACE, [32, 0, 64, 32], 0.25, 0xFF10_1010);
    scene.push_tile(1, OPAQUE, bg1);
    let t1_a = scene.store_flat_quad(ALWAYS, ADD, [32, 0, 64, 32], 0.75, 0x0020_0000);
    let t1_b = scene.store_flat_quad(LESS, ADD, [32, 0, 48, 32], 0.5, 0x0000_4000);
    let t1_c = scene.store_flat_quad(LESS, ADD, [32, 0, 64, 32], 0.6, 0x0000_0080);
    for entry in [t1_a, t1_b, t1_c] {
        scene.push_tile(1, TRANSLUCENT, entry);
    }

    let mut expected = Vec::with_capacity(64 * 32);
    for y in 0..32_u32 {
        for x in 0..64_u32 {
            let colour = if x < 32 {
                let mut cur = [0xFF, 0x10, 0x20, 0x30];
                if x < 16 {
                    cur = blend_alpha([0x80, 0xFF, 0x00, 0x00], cur);
                }
                if y >= 16 {
                    cur = blend_add([0x00, 0x00, 0x40, 0x00], cur);
                }
                blend_alpha([0x80, 0x00, 0x00, 0xFF], cur)
            } else {
                let mut cur = blend_add([0x00, 0x20, 0x00, 0x00], [0xFF, 0x10, 0x10, 0x10]);
                if x < 48 {
                    cur = blend_add([0x00, 0x00, 0x40, 0x00], cur);
                } else {
                    cur = blend_add([0x00, 0x00, 0x00, 0x80], cur);
                }
                cur
            };
            expected.push(colour);
        }
    }

    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "03_translucent_blending",
            width: 64,
            height: 32,
            pixels: &expected,
            digest: DIGEST_TRANSLUCENT_BLENDING,
        },
        &mut cache,
    );
}

#[test]
fn fixture_04_modifier_volumes_inclusion_exclusion_and_cheap_shadow() {
    let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
    scene.registers.shadow_scale = (1 << 8) | 0x80; // Cheap shadow 50%

    let quad_shadowed =
        scene.store_flat_quad(ALWAYS | SHADOW, REPLACE, [0, 0, 24, 32], 0.5, 0xFFC0_8040);
    let quad_plain = scene.store_flat_quad(ALWAYS, REPLACE, [24, 0, 32, 32], 0.5, 0xFFC0_8040);
    scene.push_all(OPAQUE, quad_shadowed);
    scene.push_all(OPAQUE, quad_plain);

    let inc_front = scene.store_flat_quad(0, 0, [4, 0, 28, 32], 0.75, 0);
    let inc_back = scene.store_flat_quad(INSIDE_LAST, 0, [4, 0, 28, 32], 0.375, 0);
    let exc_box = scene.store_flat_quad(OUTSIDE_LAST, 0, [0, 8, 20, 24], 0.875, 0);
    for entry in [inc_front, inc_back, exc_box] {
        scene.push_all(OPAQUE_VOLUME, entry);
    }

    let mut expected = Vec::with_capacity(32 * 32);
    for y in 0..32_u32 {
        for x in 0..32_u32 {
            let inside = (4..20).contains(&x) && (8..24).contains(&y);
            let colour = if x < 24 && inside {
                [0xFF, 0x60, 0x40, 0x20]
            } else {
                [0xFF, 0xC0, 0x80, 0x40]
            };
            expected.push(colour);
        }
    }

    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "04_modifier_volumes",
            width: 32,
            height: 32,
            pixels: &expected,
            digest: DIGEST_MODIFIER_VOLUMES,
        },
        &mut cache,
    );
}

#[test]
fn fixture_05_two_volume_polygon_distinct_textures_and_shading() {
    let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
    scene.registers.shadow_scale = 0; // Two-volume parameter selection mode

    let outside_tex = 0x0001_0000_u32;
    let inside_tex = 0x0002_0000_u32;
    for idx in 0..64_u32 {
        scene.put_wide_u16(outside_tex + 2 * idx, 0x83FF); // ARGB1555 cyan
        scene.put_wide_u16(inside_tex + 2 * idx, 0xF81F); // RGB565 magenta
    }

    // Two-volume quad: 5 header words + 4 vertices * (3 + 2 * 3) words.
    let mut words = vec![
        ALWAYS | TEXTURED,
        REPLACE,
        outside_tex / 8,
        REPLACE | SHADE_MODULATE,
        RGB565 | (inside_tex / 8),
    ];
    for (x, y, u, v) in [
        (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32),
        (32.0, 0.0, 1.0, 0.0),
        (32.0, 32.0, 1.0, 1.0),
        (0.0, 32.0, 0.0, 1.0),
    ] {
        words.extend([x, y, 0.5].map(f32::to_bits));
        words.extend([u.to_bits(), v.to_bits(), 0xFFFF_FFFF]);
        words.extend([u.to_bits(), v.to_bits(), 0xFF80_FF80]);
    }
    let start = scene.append_params(&words);
    scene.push_all(OPAQUE, 0xA000_0000 | SHADOW | (3 << 21) | start);

    let vol_front = scene.store_flat_quad(0, 0, [8, 8, 24, 24], 0.75, 0);
    let vol_back = scene.store_flat_quad(INSIDE_LAST, 0, [8, 8, 24, 24], 0.25, 0);
    scene.push_all(OPAQUE_VOLUME, vol_front);
    scene.push_all(OPAQUE_VOLUME, vol_back);

    let mut expected = Vec::with_capacity(32 * 32);
    for y in 0..32_u32 {
        for x in 0..32_u32 {
            let colour = if (8..24).contains(&x) && (8..24).contains(&y) {
                [0xFF, product(0xFF, 0x80), 0x00, product(0xFF, 0x80)]
            } else {
                [0xFF, 0x00, 0xFF, 0xFF]
            };
            expected.push(colour);
        }
    }

    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "05_two_volume",
            width: 32,
            height: 32,
            pixels: &expected,
            digest: DIGEST_TWO_VOLUME,
        },
        &mut cache,
    );
    assert_eq!(cache.len(), 2);
}

fn populate_all_eight_textures(scene: &mut SceneBuilder) {
    scene.registers.palette_control = 3; // ARGB8888
    scene.registers.texture_control = 2; // stride = 64 texels
    scene.palette[3 * 16 + 2] = 0xFF12_A0F0;
    scene.palette[3 * 16 + 9] = 0xFFE8_4411;
    scene.palette[256 + 10] = 0xFF33_CC66;
    scene.palette[256 + 200] = 0xFFCC_3399;

    // Q0: Direct raster ARGB1555 (0x10000); Q1: Twiddled RGB565 (0x20000).
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let w0 = if tx < 4 { 0xFC00 } else { 0x83E0 };
            scene.put_wide_u16(0x0001_0000 + 2 * (ty * 8 + tx), w0);
            let w1 = if ty < 4 { 0x001F } else { 0xFFE0 };
            scene.put_wide_u16(0x0002_0000 + 2 * twiddled_index(tx, ty, 3, 3), w1);
        }
    }
    // Q2: Palette4 bank 3 (0x30000); Q3: Palette8 bank 1 (0x40000).
    let mut pal4_bytes = [0_u8; 32];
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let idx = twiddled_index(tx, ty, 3, 3);
            let nib = if (tx + ty) & 1 == 0 { 2_u8 } else { 9_u8 };
            pal4_bytes[(idx >> 1) as usize] |= nib << (4 * (idx & 1));
            scene.put_wide_u8(0x0004_0000 + idx, if tx < 4 { 10 } else { 200 });
        }
    }
    for (i, &byte) in pal4_bytes.iter().enumerate() {
        scene.put_wide_u8(0x0003_0000 + u32::try_from(i).unwrap(), byte);
    }
    // Q4: VQ ARGB4444 (0x50000); Q5: Stride ARGB4444 (0x60000).
    let cb = 0x0005_0000 + vq_codebook_offset(7);
    for (slot, word) in [0xFA24_u16, 0xF2A4, 0xF24A, 0xFAA2].into_iter().enumerate() {
        scene.put_wide_u16(cb + u32::try_from(slot).unwrap() * 2, word);
    }
    for idx in 0..16_u32 {
        scene.put_wide_u8(0x0005_0000 + VQ_CODEBOOK_BYTES + idx, 7);
    }
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let word = if ty < 4 { 0xF842 } else { 0xF248 };
            scene.put_wide_u16(0x0006_0000 + 2 * (ty * 64 + tx), word);
        }
    }
    // Q6: YUV422 twiddled (0x70000); Q7: BumpMap twiddled (0x80000).
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let yuv = if ty < 4 {
                if tx & 1 == 0 {
                    u16::from_le_bytes([128, 200])
                } else {
                    u16::from_le_bytes([128, 100])
                }
            } else if tx & 1 == 0 {
                u16::from_le_bytes([192, 128])
            } else {
                u16::from_le_bytes([64, 160])
            };
            scene.put_wide_u16(0x0007_0000 + 2 * twiddled_index(tx, ty, 3, 3), yuv);
            let bump = u16::from_le_bytes([0, if tx < 4 { 255 } else { 0 }]);
            scene.put_wide_u16(0x0008_0000 + 2 * twiddled_index(tx, ty, 3, 3), bump);
        }
    }
}

fn expected_all_eight_textures() -> Vec<[u8; 4]> {
    let vq_cb = [0xFA24_u16, 0xF2A4, 0xF24A, 0xFAA2].map(argb4444_rep);
    let mut expected = Vec::with_capacity(64 * 32);
    for y in 0..32_u32 {
        for x in 0..64_u32 {
            let (qx, qy) = (x / 16, y / 16);
            let (tx, ty) = ((x % 16) / 2, (y % 16) / 2);
            let colour = match qy * 4 + qx {
                0 if tx < 4 => [0xFF, 0xF8, 0x00, 0x00],
                0 => [0xFF, 0x00, 0xF8, 0x00],
                1 if ty < 4 => [0xFF, 0x00, 0x00, 0xFF],
                1 => [0xFF, 0xFF, 0xFF, 0x00],
                2 if (tx + ty) & 1 == 0 => [0xFF, 0x12, 0xA0, 0xF0],
                2 => [0xFF, 0xE8, 0x44, 0x11],
                3 if tx < 4 => [0xFF, 0x33, 0xCC, 0x66],
                3 => [0xFF, 0xCC, 0x33, 0x99],
                4 => vq_cb[(((tx & 1) << 1) | (ty & 1)) as usize],
                5 if ty < 4 => [0xF0, 0x80, 0x40, 0x20],
                5 => [0xF0, 0x20, 0x40, 0x80],
                6 if ty < 4 => yuv_ref(if tx & 1 == 0 { 200 } else { 100 }, 128, 128),
                6 => yuv_ref(if tx & 1 == 0 { 128 } else { 160 }, 192, 64),
                _ => {
                    let intensity = if tx < 4 { 200 } else { 120 };
                    [
                        product(intensity, 255),
                        product(255, 255),
                        product(255, 128),
                        product(255, 64),
                    ]
                }
            };
            expected.push(colour);
        }
    }
    expected
}

fn add_all_eight_quads(scene: &mut SceneBuilder) {
    let basic_quads: [([u16; 4], u32); 7] = [
        ([0, 0, 16, 16], RASTER | (0x0001_0000 / 8)),
        ([16, 0, 32, 16], RGB565 | (0x0002_0000 / 8)),
        ([32, 0, 48, 16], PALETTE4 | (3 << 21) | (0x0003_0000 / 8)),
        ([48, 0, 64, 16], PALETTE8 | (1 << 25) | (0x0004_0000 / 8)),
        ([0, 16, 16, 32], VQ | ARGB4444 | (0x0005_0000 / 8)),
        (
            [16, 16, 32, 32],
            RASTER | STRIDE | ARGB4444 | (0x0006_0000 / 8),
        ),
        ([32, 16, 48, 32], YUV422 | (0x0007_0000 / 8)),
    ];
    for (rect, tex) in basic_quads {
        let entry = scene.store_textured_quad(TexturedQuad {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE,
            tex,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        scene.push_all(OPAQUE, entry);
    }
    let bump = scene.store_textured_quad(TexturedQuad {
        isp: ALWAYS | TEXTURED | OFFSET,
        tsp: REPLACE | SHADE_MODULATE_ALPHA | USE_ALPHA,
        tex: BUMP_MAP | (0x0008_0000 / 8),
        rect: [48, 16, 64, 32],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 0.5,
        base: 0xFFFF_8040,
        offset: Some(0x14B4_6400),
    });
    scene.push_all(OPAQUE, bump);
}

#[test]
fn fixture_06_all_eight_texture_formats() {
    let mut scene = SceneBuilder::new(2, 0.25, 0xFF00_0000);
    populate_all_eight_textures(&mut scene);
    add_all_eight_quads(&mut scene);

    let expected = expected_all_eight_textures();
    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "06_all_tex_formats",
            width: 64,
            height: 32,
            pixels: &expected,
            digest: DIGEST_ALL_TEX_FORMATS,
        },
        &mut cache,
    );
    assert_eq!(cache.len(), 8);
}

fn populate_filtering_textures(scene: &mut SceneBuilder) {
    // 8x8 twiddled ARGB4444 pattern at 0x10000: left half red, right half blue.
    for ty in 0..8_u32 {
        for tx in 0..8_u32 {
            let word = if tx < 4 { 0xFF00 } else { 0xF00F };
            scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), word);
        }
    }
    // 16x16 mip-mapped ARGB4444 chain at 0x20000: level 0 red, level 1 green, etc.
    for (log_side, word) in [
        (4_u32, 0xFF00_u16),
        (3, 0xF0F0),
        (2, 0xF00F),
        (1, 0xFFF0),
        (0, 0xFFFF),
    ] {
        let side = 1_u32 << log_side;
        let off = 0x0002_0000 + level_byte_offset(log_side, PixelFormat::Argb4444);
        for idx in 0..(side * side) {
            scene.put_wide_u16(off + 2 * idx, word);
        }
    }
}

fn expected_filtering_frame() -> Vec<[u8; 4]> {
    let mut expected = Vec::with_capacity(64 * 32);
    for _y in 0..32_u32 {
        for x in 0..64_u32 {
            let colour = if x < 16 {
                if (x % 8) < 4 {
                    [0xFF, 0xFF, 0, 0]
                } else {
                    [0xFF, 0, 0, 0xFF]
                }
            } else if x < 32 {
                match x - 16 {
                    0..=2 => [0xFF, 0xFF, 0, 0],
                    3 => [0xFF, 127, 0, 127],
                    _ => [0xFF, 0, 0, 0xFF],
                }
            } else if x < 48 {
                let lx = x - 32;
                let tx = if lx & 8 != 0 { !lx & 7 } else { lx & 7 };
                if tx < 4 {
                    [0xFF, 0xFF, 0, 0]
                } else {
                    [0xFF, 0, 0, 0xFF]
                }
            } else {
                [254, 127, 127, 0]
            };
            expected.push(colour);
        }
    }
    expected
}

#[test]
fn fixture_07_filtering_point_bilinear_trilinear_wrap_clamp_flip() {
    let mut scene = SceneBuilder::new(2, 0.25, 0xFF00_0000);
    populate_filtering_textures(&mut scene);

    let pat_tex = ARGB4444 | (0x0001_0000 / 8);
    let mip_tex = MIP_MAPPED | ARGB4444 | (0x0002_0000 / 8);
    let strips = [
        (
            0_usize,
            OPAQUE,
            ALWAYS | TEXTURED,
            REPLACE,
            pat_tex,
            [0, 0, 16, 32],
            [0.0, 0.0, 2.0, 1.0],
        ),
        (
            0,
            OPAQUE,
            ALWAYS | TEXTURED,
            REPLACE | BILINEAR | CLAMP_U | CLAMP_V,
            pat_tex,
            [16, 0, 32, 32],
            [0.0, 0.0, 2.0, 1.0],
        ),
        (
            1,
            OPAQUE,
            ALWAYS | TEXTURED,
            REPLACE | FLIP_U | FLIP_V,
            pat_tex,
            [32, 0, 48, 32],
            [0.0, 0.0, 2.0, 1.0],
        ),
        (
            1,
            OPAQUE,
            ALWAYS | TEXTURED,
            REPLACE | TRILINEAR_A | d_adjust(6) | tex_size(1, 1),
            mip_tex,
            [48, 0, 64, 32],
            [0.0, 0.0, 1.0, 2.0],
        ),
        (
            1,
            TRANSLUCENT,
            TEXTURED,
            ADD | TRILINEAR_B | d_adjust(6) | tex_size(1, 1),
            mip_tex,
            [48, 0, 64, 32],
            [0.0, 0.0, 1.0, 2.0],
        ),
    ];
    for (tile_x, list, isp, tsp, tex, rect, uv) in strips {
        let entry = scene.store_textured_quad(TexturedQuad {
            isp,
            tsp,
            tex,
            rect,
            uv,
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        scene.push_tile(tile_x, list, entry);
    }

    let expected = expected_filtering_frame();
    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "07_filtering_mip",
            width: 64,
            height: 32,
            pixels: &expected,
            digest: DIGEST_FILTERING_MIP,
        },
        &mut cache,
    );
    // Pattern texture (shared across strips 0, 1, 2!) + mip levels 0 and 1.
    assert_eq!(cache.len(), 3);
}

#[test]
fn fixture_08_fog_table_vertex_second_pass_and_colour_clamp() {
    let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
    scene.registers.fog_table_colour = 0x0010_40C0;
    scene.registers.fog_vertex_colour = 0x00C0_2010;
    scene.registers.fog_density = 0x8000;
    scene.registers.clamp_min = 0x0020_2020;
    scene.registers.clamp_max = 0xFFDF_C0A0;
    scene.fog_table[0] = 0x0000_8080;

    // Solid green 8x8 twiddled RGB565 texture at 0x10000 for vertex fog quadrant.
    for idx in 0..64_u32 {
        scene.put_wide_u16(0x0001_0000 + 2 * idx, 0x07E0);
    }

    let q_table = scene.store_flat_quad(
        ALWAYS,
        SRC_ONE | FOG_TABLE,
        [0, 0, 16, 16],
        1.0,
        0xFFFF_0000,
    );
    let q_vertex = scene.store_textured_quad(TexturedQuad {
        isp: ALWAYS | TEXTURED | OFFSET,
        tsp: SRC_ONE | FOG_VERTEX,
        tex: RGB565 | (0x0001_0000 / 8),
        rect: [16, 0, 32, 16],
        uv: [0.0, 0.0, 1.0, 1.0],
        z: 1.0,
        base: 0xFFFF_FFFF,
        offset: Some(0x8000_0000),
    });
    let q_second = scene.store_flat_quad(
        ALWAYS,
        SRC_ONE | FOG_TABLE2,
        [0, 16, 16, 32],
        1.0,
        0xFFFF_FFFF,
    );
    let q_clamp = scene.store_flat_quad(
        ALWAYS,
        REPLACE | COLOUR_CLAMP,
        [16, 16, 32, 32],
        1.0,
        0xFFF0_10F0,
    );
    for entry in [q_table, q_vertex, q_second, q_clamp] {
        scene.push_all(OPAQUE, entry);
    }

    let mut expected = Vec::with_capacity(32 * 32);
    for y in 0..32_u32 {
        for x in 0..32_u32 {
            let colour = match (x < 16, y < 16) {
                (true, true) => [
                    0xFF,
                    mix(0x10, 0xFF, 0x80),
                    mix(0x40, 0x00, 0x80),
                    mix(0xC0, 0x00, 0x80),
                ],
                (false, true) => [
                    0xFF,
                    mix(0xC0, 0x00, 0x80),
                    mix(0x20, 0xFF, 0x80),
                    mix(0x10, 0x00, 0x80),
                ],
                (true, false) => [0x80, 0x10, 0x40, 0xC0],
                (false, false) => [0xFF, 0xDF, 0x20, 0xA0],
            };
            expected.push(colour);
        }
    }

    let mut cache = TextureCache::new();
    run_fixture_and_verify(
        &mut scene,
        ExpectedFrame {
            name: "08_fog_and_clamp",
            width: 32,
            height: 32,
            pixels: &expected,
            digest: DIGEST_FOG_AND_CLAMP,
        },
        &mut cache,
    );
}

fn expected_rtt_readout(green_555: bool) -> Vec<[u8; 4]> {
    let mut pixels = Vec::with_capacity(32 * 32);
    for y in 0..32_u32 {
        for x in 0..32_u32 {
            let (tx, ty) = (x / 2, y / 2);
            let rgb = match (tx < 8, ty < 8) {
                (true, true) => [0xF8, 0x00, 0x00],
                (false, true) => [0x00, if green_555 { 0xF8 } else { 0xFC }, 0x00],
                (true, false) => [0x00, 0x00, 0xF8],
                (false, false) => [0xE0, 0xA0, 0x30],
            };
            pixels.push([0xFF, rgb[0], rgb[1], rgb[2]]);
        }
    }
    pixels
}

fn render_rtt_source(cache: &mut TextureCache) -> Vec<u8> {
    let mut pass1 = SceneBuilder::new(1, 0.25, 0xFF00_0000);
    pass1.registers.write_control = 1; // RGB565
    pass1.registers.write_stride = 4; // 32 bytes = 16 texels
    pass1.registers.write_start = [(1 << 24) | RTT_ADDR, 0];
    pass1.registers.clip_x = 15 << 16;
    pass1.registers.clip_y = 15 << 16;
    for (rect, col) in [
        ([0, 0, 8, 8], 0xFFF8_0000),
        ([8, 0, 16, 8], 0xFF00_FC00),
        ([0, 8, 8, 16], 0xFF00_00F8),
        ([8, 8, 16, 16], 0xFFE0_A030),
    ] {
        let quad = pass1.store_flat_quad(ALWAYS, REPLACE, rect, 0.5, col);
        pass1.push_all(OPAQUE, quad);
    }
    pass1.finalize_regions();
    let mut vram_exact = pass1.memory.clone();
    let mut vram_cached = pass1.memory.clone();
    render(&pass1.snapshot(), &mut vram_exact);
    render_cached(&pass1.snapshot(), &mut vram_cached, cache);
    assert_eq!(vram_exact, vram_cached);
    cache.invalidate_vram_range(RTT_ADDR, 16 * 32);
    vram_exact
}

#[test]
fn fixture_09_render_to_texture_and_framebuffer_readout_formats() {
    let mut cache = TextureCache::new();
    let vram_rtt = render_rtt_source(&mut cache);

    let formats = [
        (
            "09_rtt_rgb555",
            0_u32,
            8_u32,
            0_u32,
            DIGEST_RTT_RGB555,
            true,
        ),
        ("09_rtt_rgb565", 1, 8, 1 << 2, DIGEST_RTT_RGB565, false),
        ("09_rtt_rgb888", 4, 12, 2 << 2, DIGEST_RTT_RGB888, false),
        (
            "09_rtt_argb8888",
            6,
            16,
            (3 << 2) | (0x80 << 8),
            DIGEST_RTT_ARGB8888,
            false,
        ),
    ];
    for (name, write_ctrl, stride_units, read_ctrl, digest, is_555) in formats {
        let mut pass2 = SceneBuilder::new(1, 0.25, 0xFF00_0000);
        pass2.memory[RTT_ADDR as usize..(RTT_ADDR as usize + 16 * 32)]
            .copy_from_slice(&vram_rtt[RTT_ADDR as usize..(RTT_ADDR as usize + 16 * 32)]);
        pass2.registers.write_control = write_ctrl;
        pass2.registers.write_stride = stride_units;
        let quad = pass2.store_textured_quad(TexturedQuad {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE | tex_size(1, 1),
            tex: RASTER | RGB565 | (RTT_ADDR / 8),
            rect: [0, 0, 32, 32],
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        pass2.push_all(OPAQUE, quad);
        pass2.finalize_regions();
        let mut out_exact = pass2.memory.clone();
        let mut out_cached = pass2.memory.clone();
        render(&pass2.snapshot(), &mut out_exact);
        render_cached(&pass2.snapshot(), &mut out_cached, &mut cache);
        assert_eq!(out_exact, out_cached, "{name}: exact vs cached mismatch");

        let mut actual = Vec::with_capacity(32 * 32);
        let mut row = [Output::default(); 32];
        for y in 0..32_u32 {
            read_line(
                &out_cached,
                read_ctrl,
                FRAME + y * stride_units * 8,
                &mut row,
            );
            for pixel in row {
                let alpha = if pixel.chroma { 0xFF } else { 0x00 };
                actual.push([alpha, pixel.colour[0], pixel.colour[1], pixel.colour[2]]);
            }
        }
        let expected = expected_rtt_readout(is_555);
        compare_frames(name, 32, 32, &expected, &actual, digest)
            .unwrap_or_else(|err| panic!("{err}"));
    }
}

#[test]
fn between_frame_vram_and_palette_invalidation_matches_exact() {
    let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
    scene.registers.palette_control = 3; // ARGB8888
    scene.palette[16 + 1] = 0xFF10_C020; // bank 1
    scene.palette[32 + 2] = 0xFF20_40E0; // bank 2

    // Direct RGB565 at 0x10000, Palette4 bank 1 at 0x20000, Palette4 bank 2 at 0x30000.
    for idx in 0..64_u32 {
        scene.put_wide_u16(0x0001_0000 + 2 * idx, 0xF800); // red
    }
    for byte_idx in 0..32_u32 {
        scene.put_wide_u8(0x0002_0000 + byte_idx, 0x11);
        scene.put_wide_u8(0x0003_0000 + byte_idx, 0x22);
    }

    let specs = [
        (RASTER | RGB565 | (0x0001_0000 / 8), [0, 0, 16, 32]),
        (PALETTE4 | (1 << 21) | (0x0002_0000 / 8), [16, 0, 32, 16]),
        (PALETTE4 | (2 << 21) | (0x0003_0000 / 8), [16, 16, 32, 32]),
    ];
    for (tex, rect) in specs {
        let entry = scene.store_textured_quad(TexturedQuad {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE,
            tex,
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        scene.push_all(OPAQUE, entry);
    }
    scene.finalize_regions();

    let mut cache = TextureCache::new();
    let assert_frame_equal = |s: &SceneBuilder, c: &mut TextureCache, label: &str| {
        let mut exact_mem = s.memory.clone();
        let mut cached_mem = s.memory.clone();
        render(&s.snapshot(), &mut exact_mem);
        render_cached(&s.snapshot(), &mut cached_mem, c);
        assert_eq!(exact_mem, cached_mem, "{label}: cached != exact");
    };

    // Frame 1: cold populate (3 misses).
    assert_frame_equal(&scene, &mut cache, "frame_1");
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.stats().misses, 3);

    // Frame 2: overwrite direct texture VRAM and invalidate surgically.
    for idx in 0..64_u32 {
        scene.put_wide_u16(0x0001_0000 + 2 * idx, 0x001F); // blue
    }
    cache.invalidate_vram_range(0x0001_0000, 128);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.stats().invalidations, 1);
    assert_frame_equal(&scene, &mut cache, "frame_2");
    assert_eq!(cache.stats().misses, 4);

    // Frame 3: overwrite palette bank 1 entry and invalidate surgically.
    scene.palette[16 + 1] = 0xFFE0_E010;
    cache.invalidate_palette_entry(16 + 1);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.stats().invalidations, 2);
    assert_frame_equal(&scene, &mut cache, "frame_3");
    assert_eq!(cache.stats().misses, 5);
}
