// SPDX-License-Identifier: MPL-2.0
//! NAOMI 16 MiB CLX2 VRAM end-to-end renderer tests: texture sampling above
//! 8 MiB up to the final byte at `0x00FF_FFFF` (direct, twiddled, VQ, small-VQ
//! wrap, palette4/8, stride, YUV422, bump map, 11-level mip chain, bilinear &
//! two-pass trilinear), OPB/region walks above 8 MiB, render-to-framebuffer &
//! render-to-texture above 8 MiB (including 16 MiB wrap keeping bit 24 intact),
//! and scanout readout above 8 MiB, alongside Dreamcast 8 MiB wrap verification.

use top_pvr2::VramGeometry;
use top_pvr2::frame::{render, render_with, write_tile_with};
use top_pvr2::number::Real;
use top_pvr2::readout::{Output, read_line, read_line_with};
use top_pvr2::scene::{ListPointer, ObjectEntry, Registers, Snapshot};
use top_pvr2::series::{Canvas, Series};
use top_pvr2::texture::{MipSelection, Texture, bump_colour};
use top_pvr2_format::param::{TextureControl, TspWord};
use top_pvr2_format::region::RegionControl;
use top_pvr2_format::texture::{
    MAX_MIP_LOG2, NAOMI_SIZE, PixelFormat, SIZE, VQ_CODEBOOK_BYTES, level_byte_offset,
    twiddled_index, vq_codebook_offset,
};

const REPLACE: u32 = 1 << 29;
const NO_FOG: u32 = 2 << 22;
const TEXTURED: u32 = 1 << 25;
const BILINEAR: u32 = 1 << 13;
const TRILINEAR_A: u32 = 2 << 13;
const TRILINEAR_B: u32 = 3 << 13;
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
const TYPE_2: u32 = 1 << 21;

struct Bench16 {
    memory: Vec<u8>,
    palette: [u32; 1024],
    fog_table: [u32; 128],
    registers: Registers,
}

impl Bench16 {
    fn new() -> Self {
        Self {
            memory: vec![0; NAOMI_SIZE as usize],
            palette: [0; 1024],
            fog_table: [0; 128],
            registers: Registers::default(),
        }
    }

    fn write_u16_wide(&mut self, offset: u32, word: u16) {
        let [lo, hi] = word.to_le_bytes();
        self.memory[VramGeometry::NAOMI.place_wide(offset)] = lo;
        self.memory[VramGeometry::NAOMI.place_wide(offset.wrapping_add(1))] = hi;
    }

    fn write_words_narrow(&mut self, address: u32, words: &[u32]) {
        for (addr, word) in (address..).step_by(4).zip(words) {
            let place = VramGeometry::NAOMI.place_narrow(addr);
            self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
        }
    }

    fn write_vq_entry16(&mut self, base: u32, code: u32, texels: [u16; 4]) {
        let entry = base.wrapping_add(vq_codebook_offset(code));
        for (slot, word) in texels.into_iter().enumerate() {
            let off = u32::try_from(slot).unwrap() * 2;
            self.write_u16_wide(entry.wrapping_add(off), word);
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot::with_geometry(
            &self.memory,
            &self.palette,
            &self.fog_table,
            self.registers,
            VramGeometry::NAOMI,
        )
    }

    fn snapshot_dc(&self) -> Snapshot<'_> {
        Snapshot::with_geometry(
            &self.memory,
            &self.palette,
            &self.fog_table,
            self.registers,
            VramGeometry::DREAMCAST,
        )
    }
}

#[test]
fn textures_above_8_mib_up_to_final_byte_all_formats() {
    let mut bench = Bench16::new();
    bench.registers.palette_control = 3; // ARGB8888 palette entries
    bench.registers.texture_control = 2; // stride = 64 texels

    // 1. Direct raster ARGB4444 at 0x0080_1000 and reaching the final byte 0x00FF_FFFF.
    // Put a different sentinel at 0x0000_1000 so Dreamcast wrapping is distinguishable.
    bench.write_u16_wide(0x0000_1000, 0xF00F); // blue at 0x0000_1000
    bench.write_u16_wide(0x0080_1000, 0xFF00); // red at 8 MiB + 0x1000
    // 8×8 raster ARGB4444 ending at 0x00FF_FFFF: base = 0x0100_0000 - 128 = 0x00FF_FF80.
    let end_raster = 0x00FF_FF80_u32;
    bench.write_u16_wide(0x00FF_FFFE, 0xF0F0); // (7, 7) at 0x00FF_FFFE..=0x00FF_FFFF (green)

    // 2. Twiddled RGB565 at 0x0090_0000.
    let twid_base = 0x0090_0000_u32;
    bench.write_u16_wide(twid_base + 2 * twiddled_index(3, 5, 3, 3), 0xF800);

    // 3. Palette4 and Palette8 above 8 MiB (at 0x00A0_0000 and 0x00A1_0000).
    let pal4_base = 0x00A0_0000_u32;
    let pal8_base = 0x00A1_0000_u32;
    bench.palette[7 * 16 + 0xB] = 0xFF12_3456;
    bench.palette[2 * 256 + 0x7E] = 0xFFAB_CDEF;
    // Twiddled texel (0, 1) has index 1 -> high nibble of byte 0 for 4bpp.
    bench.memory[pal4_base as usize] = 0xB0;
    bench.memory[(pal8_base + twiddled_index(2, 3, 3, 3)) as usize] = 0x7E;

    // 4. VQ ARGB4444 above 8 MiB (at 0x00B0_0000).
    let vq_high = 0x00B0_0000_u32;
    bench.write_vq_entry16(vq_high, 42, [0xF123, 0xF456, 0xF789, 0xFABC]);
    bench.memory[(vq_high + VQ_CODEBOOK_BYTES) as usize] = 42;

    // 5. YUV422 above 8 MiB (at 0x00C0_0000) and BumpMap above 8 MiB (at 0x00C1_0000).
    let yuv_base = 0x00C0_0000_u32;
    bench.write_u16_wide(yuv_base, u16::from_le_bytes([128, 200])); // (0,0) Y=200 U=128
    bench.write_u16_wide(yuv_base + 4, u16::from_le_bytes([128, 100])); // (1,0) Y=100 V=128
    let bump_base = 0x00C1_0000_u32;
    bench.write_u16_wide(bump_base, u16::from_le_bytes([40, 255])); // S=255 (flat), R=40

    let scene = bench.snapshot();
    assert_eq!(scene.geometry(), VramGeometry::NAOMI);
    let dc_scene = bench.snapshot_dc();
    assert_eq!(dc_scene.geometry(), VramGeometry::DREAMCAST);

    // Direct raster at 8 MiB + 0x1000 reads red on NAOMI, wraps to blue at 0x1000 on Dreamcast.
    let raster_8m_ctrl = TextureControl(RASTER | ARGB4444 | (0x0080_1000 / 8));
    let raster_naomi = Texture::new(&scene, TspWord(0), raster_8m_ctrl);
    let raster_dc = Texture::new(&dc_scene, TspWord(0), raster_8m_ctrl);
    assert_eq!(raster_naomi.texel(0, 0), [0xF0, 0xF0, 0x00, 0x00]);
    assert_eq!(raster_dc.texel(0, 0), [0xF0, 0x00, 0x00, 0xF0]);

    // Direct raster reaching final byte 0x00FF_FFFF.
    let end_tex = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(RASTER | ARGB4444 | (end_raster / 8)),
    );
    assert_eq!(end_tex.texel(7, 7), [0xF0, 0x00, 0xF0, 0x00]);

    // Twiddled RGB565 above 8 MiB.
    let twid = Texture::new(&scene, TspWord(0), TextureControl(RGB565 | (twid_base / 8)));
    assert_eq!(twid.texel(3, 5), [0xFF, 0xFF, 0x00, 0x00]);

    // Palette4 and Palette8 above 8 MiB.
    let pal4 = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(PALETTE4 | (7 << 21) | (pal4_base / 8)),
    );
    assert_eq!(pal4.texel(0, 1), [0xFF, 0x12, 0x34, 0x56]);
    let pal8 = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(PALETTE8 | (2 << 25) | (pal8_base / 8)),
    );
    assert_eq!(pal8.texel(2, 3), [0xFF, 0xAB, 0xCD, 0xEF]);

    // VQ above 8 MiB.
    let vq = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(VQ | ARGB4444 | (vq_high / 8)),
    );
    assert_eq!(vq.texel(0, 0), [0xFF, 0x11, 0x22, 0x33]);
    assert_eq!(vq.texel(1, 1), [0xFF, 0xAA, 0xBB, 0xCC]);

    // YUV422 and BumpMap above 8 MiB.
    let yuv = Texture::new(&scene, TspWord(0), TextureControl(YUV422 | (yuv_base / 8)));
    assert_eq!(yuv.texel(0, 0), [0xFF, 200, 200, 200]);
    assert_eq!(yuv.texel(1, 0), [0xFF, 100, 100, 100]);

    let bump = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(BUMP_MAP | (bump_base / 8)),
    );
    assert_eq!(bump.bump_angles(0, 0), (255, 40));
    let offset = [20, 150, 80, 40];
    assert_eq!(
        bump.sample_bump(Real::ZERO, Real::ZERO, offset),
        bump_colour(255, 40, offset)
    );
}

#[test]
fn stride_and_small_vq_wrap_across_16_mib_boundary() {
    // 1. Stride RGB565 wrapping across 16 MiB boundary.
    let mut stride_bench = Bench16::new();
    stride_bench.registers.texture_control = 2; // stride = 64 texels (128 bytes/row)
    let stride_base = 0x00FF_FFF8_u32;
    stride_bench.write_u16_wide(0x00FF_FFF8, 0xF800); // (0, 0) red
    stride_bench.write_u16_wide(0x00FF_FFFE, 0x07E0); // (3, 0) green at final byte 0x00FF_FFFF
    stride_bench.write_u16_wide(0x0000_0000, 0x001F); // (4, 0) wraps to byte 0 (blue)
    stride_bench.write_u16_wide(120, 0xFFFF); // (0, 1) at (0x00FF_FFF8 + 128) & 0x00FF_FFFF = 120
    let stride_scene = stride_bench.snapshot();
    let stride_tex = Texture::new(
        &stride_scene,
        TspWord(0),
        TextureControl(RASTER | STRIDE | RGB565 | (stride_base / 8)),
    );
    assert_eq!(stride_tex.texel(0, 0), [0xFF, 0xF8, 0x00, 0x00]);
    assert_eq!(stride_tex.texel(3, 0), [0xFF, 0x00, 0xFC, 0x00]);
    assert_eq!(stride_tex.texel(4, 0), [0xFF, 0x00, 0x00, 0xF8]);
    assert_eq!(stride_tex.texel(0, 1), [0xFF, 0xF8, 0xFC, 0xF8]);

    // 2. Small VQ wrapping across 16 MiB boundary: codebook entry 239 occupies
    //    the final 8 bytes (0x00FF_FFF8..=0x00FF_FFFF), entry 240 wraps to 0.
    let mut vq_bench = Bench16::new();
    let small_vq_base = 0x0080_u32.wrapping_sub(VQ_CODEBOOK_BYTES) & (NAOMI_SIZE - 1);
    assert_eq!(small_vq_base, 0x00FF_F880);
    vq_bench.write_vq_entry16(small_vq_base, 239, [0xFA00, 0xF0B0, 0xF00C, 0xFDDD]);
    vq_bench.write_vq_entry16(small_vq_base, 240, [0xF100, 0xF020, 0xF003, 0xF444]);
    vq_bench.memory[0x0080] = 239;
    vq_bench.memory[0x0081] = 240;
    let vq_scene = vq_bench.snapshot();
    let small_vq = Texture::new(
        &vq_scene,
        TspWord(0),
        TextureControl(VQ | ARGB4444 | (small_vq_base / 8)),
    );
    assert_eq!(small_vq.texel(0, 0), [0xFF, 0xAA, 0x00, 0x00]);
    assert_eq!(small_vq.texel(1, 1), [0xFF, 0xDD, 0xDD, 0xDD]);
    assert_eq!(small_vq.texel(0, 2), [0xFF, 0x11, 0x00, 0x00]);
    assert_eq!(small_vq.texel(1, 3), [0xFF, 0x44, 0x44, 0x44]);
}

#[test]
fn mip_chain_bilinear_and_trilinear_above_8_mib() {
    let mut bench = Bench16::new();
    // Place a full 11-level (1024×1024) 16-bit ARGB4444 mip chain starting at
    // 0x0080_0000 (occupying ~2.67 MiB cleanly inside the upper 8 MiB!).
    let mip_base = 0x0080_0000_u32;
    for log2_side in 0..=MAX_MIP_LOG2 {
        let marker = u16::try_from(log2_side + 1).unwrap();
        let off = mip_base + level_byte_offset(log2_side, PixelFormat::Argb4444);
        let word = 0xF000 | (marker << 8) | (marker << 4) | marker;
        bench.write_u16_wide(off, word);
        if log2_side >= 1 {
            // Fill all four corners of the 2×2 origin block so bilinear is exact.
            for slot in 1..4_u32 {
                bench.write_u16_wide(off + 2 * slot, word);
            }
        }
    }

    let scene = bench.snapshot();
    let ctrl = TextureControl(MIP_MAPPED | ARGB4444 | (mip_base / 8));
    let full = Texture::new(&scene, TspWord((7 << 3) | BILINEAR), ctrl);
    assert_eq!(full.levels(), 11);
    for level in 0..11_u32 {
        let log2_side = MAX_MIP_LOG2 - level;
        let c = u8::try_from((log2_side + 1) * 0x11).unwrap();
        assert_eq!(
            full.sample_level(Real::ZERO, Real::ZERO, level),
            [0xFF, c, c, c],
            "level {level}"
        );
    }

    // Two-pass trilinear blend (50/50 between level 0 = 0xBB and level 1 = 0xAA).
    let pass_a = Texture::new(&scene, TspWord((7 << 3) | TRILINEAR_A), ctrl);
    let pass_b = Texture::new(&scene, TspWord((7 << 3) | TRILINEAR_B), ctrl);
    let sel = MipSelection {
        level: 0,
        fraction: 128,
    };
    let ca = pass_a.sample_mip(Real::ZERO, Real::ZERO, sel);
    let cb = pass_b.sample_mip(Real::ZERO, Real::ZERO, sel);
    let combined: [u8; 4] = core::array::from_fn(|i| ca[i].saturating_add(cb[i]));
    assert_eq!(combined, [0xFE, 0xB2, 0xB2, 0xB2]);
}

#[test]
fn region_and_opb_walks_above_8_mib_and_16_mib_walk_limit() {
    const REGIONS: u32 = 0x00C0_0000;
    const LIST_A: u32 = 0x0080_0100;
    const LIST_B: u32 = 0x00FF_FFC0;
    const PARAM_BASE: u32 = 0x00F0_0000;
    const EMPTY: u32 = 0x8000_0000;
    const END: u32 = 0xF000_0000;

    let mut bench = Bench16::new();

    // Region type 2 at 0x00C0_0000 pointing to OPB at 0x0080_0100, which links
    // across the 12 MiB bank boundary to 0x00FF_FFC0.
    bench.write_words_narrow(REGIONS, &[0x8000_0308, LIST_A, EMPTY, EMPTY, EMPTY, EMPTY]);
    bench.write_words_narrow(LIST_A, &[0x8020_0010, 0xE000_0000 | LIST_B]);
    bench.write_words_narrow(LIST_B, &[0xA020_0020, END]);
    // Parameter block at PARAM_BASE + 0x40 = 0x00F0_0040.
    bench.write_words_narrow(
        PARAM_BASE + 0x40,
        &[
            0xE000_0000,
            0x11,
            0,
            0.0_f32.to_bits(),
            0.0_f32.to_bits(),
            1.0_f32.to_bits(),
            0xDEAD_BEEF,
            1.0_f32.to_bits(),
            0.0_f32.to_bits(),
            1.0_f32.to_bits(),
            0xDEAD_BEEF,
            0.0_f32.to_bits(),
            1.0_f32.to_bits(),
            1.0_f32.to_bits(),
            0xDEAD_BEEF,
        ],
    );
    bench.registers = Registers {
        region_base: REGIONS,
        param_base: PARAM_BASE,
        param_config: TYPE_2,
        ..Registers::default()
    };

    let scene = bench.snapshot();
    let regions: Vec<_> = scene.regions().collect();
    assert_eq!(regions.len(), 1);
    assert_eq!(
        (regions[0].control.tile_x(), regions[0].control.tile_y()),
        (2, 3)
    );
    let objs: Vec<_> = scene.objects(regions[0].lists[0]).collect();
    assert_eq!(objs, [0x8020_0010, 0xA020_0020].map(ObjectEntry::parse));
    let tri = scene.primitives(objs[0]).next().expect("triangle");
    assert_eq!(tri.vertices[0].areas[0].base, 0xDEAD_BEEF);

    // Unterminated loop caps at 0x0040_0000 words on 16 MiB NAOMI (2× Dreamcast).
    let mut loop_bench = Bench16::new();
    let loop_list = 0x0090_0000_u32;
    loop_bench.write_words_narrow(loop_list, &[0x8020_0000, 0xE000_0000 | loop_list]);
    let naomi_count = loop_bench
        .snapshot()
        .objects(ListPointer(loop_list))
        .count();
    assert_eq!(naomi_count, 0x20_0000);
    // Dreamcast slice caps at 0x0020_0000 words (0x10_0000 entries).
    let mut dc_loop = vec![0_u8; SIZE as usize];
    let p0 = VramGeometry::DREAMCAST.place_narrow(0x0010_0000);
    dc_loop[p0..p0 + 4].copy_from_slice(&0x8020_0000_u32.to_le_bytes());
    let p1 = VramGeometry::DREAMCAST.place_narrow(0x0010_0004);
    dc_loop[p1..p1 + 4].copy_from_slice(&(0xE000_0000_u32 | 0x0010_0000).to_le_bytes());
    let dc_snap = Snapshot::with_geometry(
        &dc_loop,
        &[0; 1024],
        &[0; 128],
        Registers::default(),
        VramGeometry::DREAMCAST,
    );
    assert_eq!(dc_snap.objects(ListPointer(0x0010_0000)).count(), 0x10_0000);
}

// Disjoint narrow and wide regions in the upper 8 MiB of 16 MiB VRAM:
// narrow 0x0080_0000 -> wide 0x0080_0000 (REGIONS)
// narrow 0x0081_0000 -> wide 0x0082_0000 (LIST)
// narrow 0x0090_0000 -> wide 0x00A0_0000 (PARAMS)
// wide   0x00C0_0000                     (TEX_SRC)
// wide   0x00D0_0000                     (RTT_DST)
// narrow 0x00B0_0000 -> wide 0x00E0_0000 (FB_DST)
// narrow 0x00B8_0000 -> wide 0x00F0_0000 (FIELD2_DST)
const SCENE_REGIONS: u32 = 0x0080_0000;
const SCENE_LIST: u32 = 0x0081_0000;
const SCENE_PARAMS: u32 = 0x0090_0000;
const SCENE_TEX_SRC: u32 = 0x00C0_0000;
const SCENE_RTT_DST: u32 = 0x00D0_0000;
const SCENE_FB_DST: u32 = 0x00B0_0000;
const SCENE_FIELD2_DST: u32 = 0x00B8_0000;

fn build_upper_vram_scene() -> Bench16 {
    const EMPTY: u32 = 1 << 31;
    let mut bench = Bench16::new();
    // Source texture at 0x00C0_0000: 8×8 raster RGB565 filled with bright cyan (0x07FF).
    for i in 0..64_u32 {
        bench.write_u16_wide(SCENE_TEX_SRC + 2 * i, 0x07FF);
    }

    let f = f32::to_bits;
    bench.write_words_narrow(
        SCENE_PARAMS,
        &[
            0,
            REPLACE | NO_FOG,
            0,
            f(0.0),
            f(0.0),
            f(0.5),
            0xFF00_0000,
            f(64.0),
            f(0.0),
            f(0.5),
            0xFF00_0000,
            f(0.0),
            f(64.0),
            f(0.5),
            0xFF00_0000,
        ],
    );
    bench.write_words_narrow(
        SCENE_PARAMS + 0x100,
        &[
            (7 << 29) | TEXTURED,
            REPLACE | NO_FOG,
            RASTER | RGB565 | (SCENE_TEX_SRC / 8),
            f(0.0),
            f(0.0),
            f(1.0),
            f(0.0),
            f(0.0),
            0xFFFF_FFFF,
            f(64.0),
            f(0.0),
            f(1.0),
            f(1.0),
            f(0.0),
            0xFFFF_FFFF,
            f(0.0),
            f(64.0),
            f(1.0),
            f(0.0),
            f(1.0),
            0xFFFF_FFFF,
        ],
    );
    bench.write_words_narrow(
        SCENE_LIST,
        &[(4 << 29) | (3 << 21) | (0x100 / 4), 0xF000_0000],
    );
    bench.write_words_narrow(SCENE_REGIONS, &[EMPTY, SCENE_LIST, EMPTY, EMPTY, EMPTY]);
    bench.registers = Registers {
        param_base: SCENE_PARAMS,
        region_base: SCENE_REGIONS,
        background_tag: 1 << 24,
        write_control: 1, // RGB565
        write_stride: 8,  // 64 bytes = 32 pixels
        write_start: [(1 << 24) | SCENE_RTT_DST, 0],
        clip_x: 31 << 16,
        clip_y: 31 << 16,
        ..Registers::default()
    };
    bench
}

#[test]
fn render_to_framebuffer_and_render_to_texture_and_scanout_above_8_mib() {
    let bench = build_upper_vram_scene();

    // Pass 1: render-to-texture (bit 24 set) at 0x01D0_0000 (wide offset 0x00D0_0000) in RGB565.
    let snap1 = bench.snapshot();
    let mut output = bench.memory.clone();
    render(&snap1, &mut output);
    let rtt_word = u16::from_le_bytes([
        output[SCENE_RTT_DST as usize],
        output[SCENE_RTT_DST as usize + 1],
    ]);
    assert_eq!(rtt_word, 0x07FF);
    assert_eq!(output[(SCENE_RTT_DST - SIZE) as usize], 0);

    // Sample the rendered texture back directly from 0x00D0_0000.
    let snap_rtt = Snapshot::with_geometry(
        &output,
        &bench.palette,
        &bench.fog_table,
        bench.registers,
        VramGeometry::NAOMI,
    );
    let rtt_tex = Texture::new(
        &snap_rtt,
        TspWord((2 << 3) | 2),
        TextureControl(RASTER | RGB565 | (SCENE_RTT_DST / 8)),
    );
    assert_eq!(rtt_tex.texel(0, 0), [0xFF, 0x00, 0xFC, 0xF8]);

    // Pass 2: render to narrow display framebuffer above 8 MiB using Series::for_snapshot.
    let mut fb_regs = bench.registers;
    fb_regs.write_start = [SCENE_FB_DST, 0];
    let snap2 = Snapshot::with_geometry(
        &output,
        &bench.palette,
        &bench.fog_table,
        fb_regs,
        VramGeometry::NAOMI,
    );
    let mut fb_mem = output.clone();
    let mut series = Series::for_snapshot(&snap2);
    assert_eq!(series.geometry(), VramGeometry::NAOMI);
    let mut canvas = Canvas::default();
    while !series
        .deal(&snap2, core::slice::from_mut(&mut canvas))
        .is_empty()
    {
        canvas.draw(&snap2);
        series.collect(&snap2, core::slice::from_mut(&mut canvas), &mut fb_mem);
    }
    let cyan = Output {
        colour: [0x00, 0xFC, 0xF8],
        chroma: true,
    };
    let black = Output {
        colour: [0, 0, 0],
        chroma: true,
    };
    let mut line = [Output::default(); 4];
    read_line(&fb_mem, 1 << 2, SCENE_FB_DST, &mut line);
    assert_eq!(line, [cyan; 4]);
    // Low 8 MiB mirror was untouched.
    let mut low_line = [Output::default(); 2];
    read_line_with(
        &fb_mem,
        1 << 2,
        SCENE_FB_DST - SIZE,
        &mut low_line,
        VramGeometry::NAOMI,
    );
    assert_eq!(low_line, [black; 2]);

    // Explicit render_with produces an identical buffer.
    let mut fb_mem2 = output.clone();
    render_with(&snap2, &mut fb_mem2, VramGeometry::NAOMI);
    assert_eq!(fb_mem2, fb_mem);

    // Interlaced Type-B second field (FB_W_SOF2) above 8 MiB.
    let mut field2_regs = fb_regs;
    field2_regs.scaler = (1 << 18) | (1 << 17) | 0x0800;
    field2_regs.y_coeff = 0x8040;
    field2_regs.write_start = [SCENE_FB_DST, SCENE_FIELD2_DST];
    let snap_field2 = Snapshot::with_geometry(
        &output,
        &bench.palette,
        &bench.fog_table,
        field2_regs,
        VramGeometry::NAOMI,
    );
    let mut field2_mem = vec![0_u8; NAOMI_SIZE as usize];
    render(&snap_field2, &mut field2_mem);
    let mut field2_line = [Output::default(); 2];
    read_line(&field2_mem, 1 << 2, SCENE_FIELD2_DST, &mut field2_line);
    assert_eq!(field2_line, [cyan; 2]);
    let mut field1_check = [Output::default(); 2];
    read_line(&field2_mem, 1 << 2, SCENE_FB_DST, &mut field1_check);
    assert_eq!(field1_check, [black; 2]);
}

#[test]
fn fb_write_and_readout_wrap_across_16_mib_without_flipping_path_bit() {
    let naomi = VramGeometry::NAOMI;
    let colour = [0xFF_u8, 0xAA, 0xBB, 0xCC];
    let buffers = vec![[colour, [0; 4]]; 1024];

    // 1. Render-to-texture (wide, bit 24 = 1) starting at 0x01FF_FFFC:
    //    pixel 0 lands at wide 0x00FF_FFFC..=0x00FF_FFFF;
    //    pixel 1 wraps to wide 0x0000_0000..=0x0000_0003 (must NOT switch to narrow!).
    let rtt_regs = Registers {
        write_control: 6, // ARGB8888 (4 bytes/pixel)
        write_stride: 16,
        write_start: [0x01FF_FFFC, 0],
        clip_x: 1 << 16,
        clip_y: 0,
        ..Registers::default()
    };
    let mut rtt_mem = vec![0_u8; NAOMI_SIZE as usize];
    write_tile_with(&rtt_regs, RegionControl(0), &buffers, &mut rtt_mem, naomi);
    assert_eq!(
        &rtt_mem[0x00FF_FFFC..0x0100_0000],
        &[0xCC, 0xBB, 0xAA, 0xFF]
    );
    assert_eq!(
        &rtt_mem[0x0000_0000..0x0000_0004],
        &[0xCC, 0xBB, 0xAA, 0xFF]
    );
    // Pixel 2 at wide offset 4 would be narrow 0x0040_0000; must remain untouched.
    assert_eq!(&rtt_mem[0x0000_0004..0x0000_0008], &[0; 4]);

    // 2. Display framebuffer (narrow, bit 24 = 0) starting at 0x00FF_FFFC:
    //    pixel 0 lands at narrow 0x00FF_FFFC (= wide 0x00FF_FFFC);
    //    pixel 1 wraps to narrow 0x0000_0000 (= wide 0x0000_0000);
    //    pixel 2 wraps to narrow 0x0000_0004 (= wide 0x0000_0008, proving it stayed narrow!).
    let fb_regs = Registers {
        write_control: 6, // ARGB8888
        write_stride: 16,
        write_start: [0x00FF_FFFC, 0],
        clip_x: 2 << 16,
        clip_y: 0,
        ..Registers::default()
    };
    let mut fb_mem = vec![0_u8; NAOMI_SIZE as usize];
    write_tile_with(&fb_regs, RegionControl(0), &buffers, &mut fb_mem, naomi);
    assert_eq!(&fb_mem[0x00FF_FFFC..0x0100_0000], &[0xCC, 0xBB, 0xAA, 0xFF]);
    assert_eq!(&fb_mem[0x0000_0000..0x0000_0004], &[0xCC, 0xBB, 0xAA, 0xFF]);
    assert_eq!(&fb_mem[0x0000_0004..0x0000_0008], &[0; 4]);
    assert_eq!(&fb_mem[0x0000_0008..0x0000_000C], &[0xCC, 0xBB, 0xAA, 0xFF]);

    // Scanout readout across the 16 MiB wrap reads all three pixels back identically!
    let mut line = [Output::default(); 3];
    read_line_with(&fb_mem, 3 << 2, 0x00FF_FFFC, &mut line, naomi);
    assert_eq!(
        line,
        [Output {
            colour: [0xAA, 0xBB, 0xCC],
            chroma: true
        }; 3]
    );

    // 24-bit RGB888 readout crossing the final byte 0x00FF_FFFF -> 0x0000_0000.
    let mut rgb888_mem = vec![0_u8; NAOMI_SIZE as usize];
    let bytes = [0x11_u8, 0x22, 0x33, 0x44, 0x55, 0x66];
    for (n, &b) in bytes.iter().enumerate() {
        let addr = 0x00FF_FFFE_u32.wrapping_add(u32::try_from(n).unwrap());
        rgb888_mem[naomi.place_narrow(addr)] = b;
    }
    let mut rgb_line = [Output::default(); 2];
    read_line(&rgb888_mem, 2 << 2, 0x00FF_FFFE, &mut rgb_line);
    assert_eq!(
        rgb_line,
        [
            Output {
                colour: [0x33, 0x22, 0x11],
                chroma: true
            },
            Output {
                colour: [0x66, 0x55, 0x44],
                chroma: true
            }
        ]
    );
}
