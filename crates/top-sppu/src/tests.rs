// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;
use top_state::Pod;

use crate::{
    BgLayerView, Ppu, PpuCore, PpuProfile, PpuRam, Raster, TimedWrite,
    color::{
        PRESENTATION_LUT_VERSION, SNES_PPU_SOURCE_ID, canonical_pixel_code, pixel_bgr555,
        pixel_brightness, pixel_is_blank, pixel_to_rgb8, scale_bgr555,
    },
    ppu::PixelSink,
    view::{decode_tile_2bpp, decode_tile_4bpp, palette_bgr555, palette_rgb8, palette_scaled_5bit},
};

#[derive(Default, Debug, Eq, PartialEq)]
struct PixelLog {
    pixels: Vec<(u16, u64, u32)>,
}

impl PixelSink for PixelLog {
    fn pixel(&mut self, raster: u16, master: u64, code: u32) {
        self.pixels.push((raster, master, code));
    }
}

impl PixelLog {
    fn line_codes(&self, v: u16) -> Vec<u32> {
        self.pixels
            .iter()
            .filter(|&&(line, _, _)| line == v)
            .map(|&(_, _, code)| code)
            .collect()
    }
}

struct VecPut(Vec<u8>);

impl top_state::Put for VecPut {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn clone_ppu(src: &Ppu) -> Ppu {
    let mut raster_bytes = VecPut(Vec::new());
    src.raster.put(&mut raster_bytes);
    let mut core_bytes = VecPut(Vec::new());
    src.core.put(&mut core_bytes);

    let mut raster = Raster::default();
    let mut r_slice = raster_bytes.0.as_slice();
    raster.get(&mut r_slice).unwrap();
    assert!(r_slice.is_empty());

    let mut core = PpuCore::default();
    let mut c_slice = core_bytes.0.as_slice();
    core.get(&mut c_slice).unwrap();
    assert!(c_slice.is_empty());

    assert!(raster.valid(src.profile.pal));
    assert!(core.valid());

    let mut ram = PpuRam::default();
    let _ = ram.vram_block_mut().write(0, src.ram.vram());
    let _ = ram.cgram_block_mut().write(0, src.ram.cgram());
    let _ = ram.oam_block_mut().write(0, src.ram.oam());

    Ppu {
        raster,
        core,
        ram,
        profile: src.profile,
        master: src.master,
        line_start: src.line_start,
    }
}

fn write_vram_word(ppu: &mut Ppu, word_addr: u16, word: u16) {
    let [lo, hi] = word.to_le_bytes();
    ppu.ram.write_vram_low(word_addr, lo);
    ppu.ram.write_vram_high(word_addr, hi);
}

fn fill_solid_2bpp_tile(ppu: &mut Ppu, char_base: u16, tile: u16, color: u8) {
    let p0 = if color & 1 != 0 { 0xff } else { 0x00 };
    let p1 = if color & 2 != 0 { 0xff } else { 0x00 };
    let word = u16::from_le_bytes([p0, p1]);
    let base = char_base + tile * 8;
    for row in 0..8_u16 {
        write_vram_word(ppu, base + row, word);
    }
}

fn fill_solid_4bpp_tile(ppu: &mut Ppu, char_base: u16, tile: u16, color: u8) {
    let p0 = if color & 1 != 0 { 0xff } else { 0x00 };
    let p1 = if color & 2 != 0 { 0xff } else { 0x00 };
    let p2 = if color & 4 != 0 { 0xff } else { 0x00 };
    let p3 = if color & 8 != 0 { 0xff } else { 0x00 };
    let w01 = u16::from_le_bytes([p0, p1]);
    let w23 = u16::from_le_bytes([p2, p3]);
    let base = char_base + tile * 16;
    for row in 0..8_u16 {
        write_vram_word(ppu, base + row, w01);
        write_vram_word(ppu, base + 8 + row, w23);
    }
}

fn set_oam_sprite(ppu: &mut Ppu, entry: u8, x: i16, y: u8, tile: u8, attr: u8, large: bool) {
    let low = usize::from(entry) * 4;
    let x_lo = x.to_le_bytes()[0];
    let x_hi = u8::from(x < 0);
    ppu.ram.write_oam_byte(low, x_lo);
    ppu.ram.write_oam_byte(low + 1, y);
    ppu.ram.write_oam_byte(low + 2, tile);
    ppu.ram.write_oam_byte(low + 3, attr);

    let hi_addr = 0x200 + usize::from(entry >> 2);
    let shift = (entry & 3) * 2;
    let mask = !(0x03u8 << shift);
    let bits = (x_hi | (u8::from(large) << 1)) << shift;
    let old = ppu.ram.read_oam_byte(hi_addr);
    ppu.ram.write_oam_byte(hi_addr, (old & mask) | bits);
}

fn write_reg(ppu: &mut Ppu, reg: u16, value: u8) {
    ppu.core.write(&mut ppu.raster, &mut ppu.ram, reg, value);
}

#[test]
fn gate1_cut_at_fetch_boundary_mode0_and_mode1() {
    // Fixture 1 part A: Mode 0 BG1SC write at H=10 vs H=11 on V=1.
    let run_mode0 = |write_dot: u16, cut_at: Option<u64>| {
        let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
        // Tile 1 = color 1 (red), tile 2 = color 2 (green) at char base 0x2000.
        fill_solid_2bpp_tile(&mut ppu, 0x2000, 1, 1);
        fill_solid_2bpp_tile(&mut ppu, 0x2000, 2, 2);
        // Map A at 0x0000 uses tile 1; Map B at 0x0400 uses tile 2.
        for col in 0..32_u16 {
            write_vram_word(&mut ppu, col, 1);
            write_vram_word(&mut ppu, 0x0400 + col, 2);
        }
        ppu.ram.write_cgram_word(1, 0x001f); // Red
        ppu.ram.write_cgram_word(2, 0x03e0); // Green

        write_reg(&mut ppu, 0x2105, 0x00); // Mode 0
        write_reg(&mut ppu, 0x2107, 0x00); // BG1SC -> 0x0000
        write_reg(&mut ppu, 0x210b, 0x02); // BG1 char base -> 0x2000
        write_reg(&mut ppu, 0x210e, 0xff); // VOFS = -1 so V=1 reads row 0
        write_reg(&mut ppu, 0x210e, 0x03);
        write_reg(&mut ppu, 0x212c, 0x01); // Enable BG1 on main screen
        write_reg(&mut ppu, 0x2100, 0x0f); // Unblank, brightness 15

        let write_master = 1364 + u64::from(write_dot) * 4;
        let end_master = 1364 * 2;
        let mut log = PixelLog::default();

        if let Some(cut) = cut_at.filter(|&c| c <= write_master) {
            ppu.advance_catch_up_to(cut, &mut log);
            let mut restored = clone_ppu(&ppu);
            restored.apply_timed_write(
                TimedWrite {
                    master: write_master,
                    register: 0x2107,
                    value: 0x04,
                },
                &mut log,
            );
            restored.advance_catch_up_to(end_master, &mut log);
            return (restored.core, log);
        }
        ppu.apply_timed_write(
            TimedWrite {
                master: write_master,
                register: 0x2107,
                value: 0x04,
            },
            &mut log,
        );
        ppu.advance_catch_up_to(end_master, &mut log);
        (ppu.core, log)
    };

    let (core_h10, log_h10) = run_mode0(10, None);
    let (core_h10_cut, log_h10_cut) = run_mode0(10, Some(1364 + 40));
    assert_eq!(core_h10, core_h10_cut);
    assert_eq!(log_h10, log_h10_cut);

    let (core_h11, log_h11) = run_mode0(11, None);
    let (core_h11_cut, log_h11_cut) = run_mode0(11, Some(1364 + 44));
    assert_eq!(core_h11, core_h11_cut);
    assert_eq!(log_h11, log_h11_cut);

    let line10 = log_h10.line_codes(1);
    let line11 = log_h11.line_codes(1);
    assert_eq!(line10.len(), 256);
    assert_eq!(line11.len(), 256);
    // Group 0 (x=0..8): old map (red = 0x001f) in both.
    assert!(line10[0..8].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    assert!(line11[0..8].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    // Group 1 (x=8..16): new map (green = 0x03e0) at H=10, old map (red) at H=11.
    assert!(line10[8..16].iter().all(|&c| pixel_bgr555(c) == 0x03e0));
    assert!(line11[8..16].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    // Group 2 (x=16..24): new map (green) in both.
    assert!(line10[16..24].iter().all(|&c| pixel_bgr555(c) == 0x03e0));
    assert!(line11[16..24].iter().all(|&c| pixel_bgr555(c) == 0x03e0));

    // Fixture 1 part B: Mode 1 BG12NBA change at H=14 splits P1.0 and P1.1 -> index 5.
    let run_mode1 = |cut_between_planes: bool| {
        let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
        // Old char base 0x2000: tile 1 has plane 0 = 0xFF (color 1).
        fill_solid_4bpp_tile(&mut ppu, 0x2000, 1, 1);
        // New char base 0x3000: tile 1 has plane 2 = 0xFF (color 4).
        fill_solid_4bpp_tile(&mut ppu, 0x3000, 1, 4);
        for col in 0..32_u16 {
            write_vram_word(&mut ppu, col, 1);
        }
        ppu.ram.write_cgram_word(1, 0x001f); // Color 1: Red
        ppu.ram.write_cgram_word(4, 0x03e0); // Color 4: Green
        ppu.ram.write_cgram_word(5, 0x7c1f); // Color 5: Magenta (old plane 0 | new plane 2)

        write_reg(&mut ppu, 0x2105, 0x01); // Mode 1
        write_reg(&mut ppu, 0x2107, 0x00); // BG1SC -> 0x0000
        write_reg(&mut ppu, 0x210b, 0x02); // BG1 char base -> 0x2000
        write_reg(&mut ppu, 0x210e, 0xff);
        write_reg(&mut ppu, 0x210e, 0x03);
        write_reg(&mut ppu, 0x212c, 0x01);
        write_reg(&mut ppu, 0x2100, 0x0f);

        let write_master = 1364 + 14 * 4; // H=14 (P1.0 just ran, P1.1 at H=15)
        let mut log = PixelLog::default();
        ppu.apply_timed_write(
            TimedWrite {
                master: write_master,
                register: 0x210b,
                value: 0x03, // New BG1 char base -> 0x3000
            },
            &mut log,
        );
        if cut_between_planes {
            let mut restored = clone_ppu(&ppu);
            restored.advance_catch_up_to(1364 * 2, &mut log);
            return (restored.core, log);
        }
        ppu.advance_catch_up_to(1364 * 2, &mut log);
        (ppu.core, log)
    };

    let (m1_full, log_m1_full) = run_mode1(false);
    let (m1_cut, log_m1_cut) = run_mode1(true);
    assert_eq!(m1_full, m1_cut);
    assert_eq!(log_m1_full, log_m1_cut);
    let line = log_m1_full.line_codes(1);
    assert!(line[0..8].iter().all(|&c| pixel_bgr555(c) == 0x001f)); // Group 0: index 1
    assert!(line[8..16].iter().all(|&c| pixel_bgr555(c) == 0x7c1f)); // Group 1: index 5!
    assert!(line[16..24].iter().all(|&c| pixel_bgr555(c) == 0x03e0)); // Group 2: index 4
}

#[test]
fn gate2_stop_during_sprite_eval_and_34_sliver_overflow() {
    // Fixture 2 part A: 33 8x8 sprites in range on V=0 (for V=1).
    let setup_33 = || {
        let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
        // Tile 0: transparent, Tile 1: color 1, Tile 2: color 2.
        fill_solid_4bpp_tile(&mut ppu, 0x0000, 0, 0);
        fill_solid_4bpp_tile(&mut ppu, 0x0000, 1, 1);
        fill_solid_4bpp_tile(&mut ppu, 0x0000, 2, 2);
        ppu.ram.write_cgram_word(129, 0x001f); // OBJ palette 0 color 1 = Red
        ppu.ram.write_cgram_word(130, 0x03e0); // OBJ palette 0 color 2 = Green

        // Hide all 128 sprites offscreen vertically first.
        for i in 0..128_u8 {
            set_oam_sprite(&mut ppu, i, 0, 240, 0, 0, false);
        }
        // Entry 0: transparent at x=10; Entry 1: red at x=10; Entry 2..32: green at x=10.
        set_oam_sprite(&mut ppu, 0, 10, 0, 0, 0x30, false);
        set_oam_sprite(&mut ppu, 1, 10, 0, 1, 0x30, false);
        for i in 2..33_u8 {
            set_oam_sprite(&mut ppu, i, 10, 0, 2, 0x30, false);
        }
        write_reg(&mut ppu, 0x2101, 0x00); // 8x8 / 16x16, base 0
        write_reg(&mut ppu, 0x212c, 0x10); // Enable OBJ
        write_reg(&mut ppu, 0x2100, 0x0f);
        ppu
    };

    // Uninterrupted run through V=1.
    let mut continuous = setup_33();
    let mut cont_log = PixelLog::default();
    continuous.advance_catch_up_to(1364 * 2, &mut cont_log);
    assert!(continuous.core.obj_range_overflow());
    assert!(!continuous.core.obj_time_overflow());

    // Cut after H=64 (master 257) and before H=65 (master 260): candidate 33 sampled.
    let mut split = setup_33();
    let mut split_log = PixelLog::default();
    split.advance_catch_up_to(257, &mut split_log);
    assert_eq!(split.peek(0x213e, 0) & 0x40, 0, "STAT77.6 clear at H=64");
    assert_eq!(split.core.evaluated_sprites().count, 32);

    // Restore from serialized cut and advance past H=65 (master 261).
    let mut restored = clone_ppu(&split);
    restored.advance_catch_up_to(261, &mut split_log);
    assert_ne!(restored.peek(0x213e, 0) & 0x40, 0, "STAT77.6 set at H=65");

    restored.advance_catch_up_to(1364 * 2, &mut split_log);
    assert_eq!(restored.core, continuous.core);
    assert_eq!(split_log, cont_log);
    // Entry 0 is transparent, so Entry 1 (red = 0x001f) wins over Entries 2..31!
    let line = split_log.line_codes(1);
    assert!(line[10..18].iter().all(|&c| pixel_bgr555(c) == 0x001f));

    // Fixture 2 part B: five 64-wide sprites (40 tiles) -> 34 tiles fetched, autonomous STAT77.7.
    let mut ppu40 = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_4bpp_tile(&mut ppu40, 0x0000, 0, 1);
    ppu40.ram.write_cgram_word(129, 0x7c00); // Blue
    for i in 0..128_u8 {
        set_oam_sprite(&mut ppu40, i, 0, 240, 0, 0, false);
    }
    // Five large (64x64) sprites: 5 * 8 = 40 tiles.
    for i in 0..5_u8 {
        set_oam_sprite(&mut ppu40, i, i16::from(i) * 32, 0, 0, 0x30, true);
    }
    write_reg(&mut ppu40, 0x2101, 0x40); // OBSEL size pair 2: 8x8 / 64x64
    write_reg(&mut ppu40, 0x212c, 0x10);
    write_reg(&mut ppu40, 0x2100, 0x0f);

    // Run through V=0 without touching any PPU port during fetch.
    ppu40.advance_catch_up_to(1364, &mut ());
    assert!(!ppu40.core.obj_range_overflow());
    assert!(ppu40.core.obj_time_overflow());
    assert_eq!(ppu40.core.evaluated_sprites().fetched_tiles, 34);
    assert_ne!(ppu40.peek(0x213e, 0) & 0x80, 0);
}

#[test]
fn gate3_restore_across_midline_palette_write() {
    // Fixture 3: backdrop only, CGADD=$37, stage low at H=99, cut before high at H=100.
    let setup = || {
        let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
        ppu.ram.write_cgram_word(0, 0x001f); // Initial backdrop: Red
        ppu.ram.write_cgram_word(0x37, 0x1234); // Sentinel at $37
        write_reg(&mut ppu, 0x212c, 0x00); // Backdrop only
        write_reg(&mut ppu, 0x2100, 0x0f);
        ppu
    };

    let t_cgadd = 1364 + 98 * 4;
    let t_low = 1364 + 99 * 4;
    let t_high = 1364 + 100 * 4;
    let t_end = 1364 * 2;

    // Continuous run.
    let mut continuous = setup();
    let mut cont_log = PixelLog::default();
    continuous.apply_timed_write(
        TimedWrite {
            master: t_cgadd,
            register: 0x2121,
            value: 0x37,
        },
        &mut cont_log,
    );
    continuous.apply_timed_write(
        TimedWrite {
            master: t_low,
            register: 0x2122,
            value: 0x00, // Low byte of blue ($7C00)
        },
        &mut cont_log,
    );
    continuous.apply_timed_write(
        TimedWrite {
            master: t_high,
            register: 0x2122,
            value: 0x7c, // High byte of blue ($7C00)
        },
        &mut cont_log,
    );
    continuous.advance_catch_up_to(t_end, &mut cont_log);

    // Cut right after staging the low byte at H=99, before the high byte at H=100.
    let mut split = setup();
    let mut split_log = PixelLog::default();
    split.apply_timed_write(
        TimedWrite {
            master: t_cgadd,
            register: 0x2121,
            value: 0x37,
        },
        &mut split_log,
    );
    split.apply_timed_write(
        TimedWrite {
            master: t_low,
            register: 0x2122,
            value: 0x00,
        },
        &mut split_log,
    );
    let mut restored = clone_ppu(&split);
    restored.apply_timed_write(
        TimedWrite {
            master: t_high,
            register: 0x2122,
            value: 0x7c,
        },
        &mut split_log,
    );
    restored.advance_catch_up_to(t_end, &mut split_log);

    assert_eq!(restored.core, continuous.core);
    assert_eq!(restored.ram.cgram(), continuous.ram.cgram());
    assert_eq!(split_log, cont_log);

    // Verify exact Fixture 3 expectations.
    assert_eq!(restored.ram.read_cgram_word(0), 0x7c00, "index 0 committed");
    assert_eq!(
        restored.ram.read_cgram_word(0x37),
        0x1234,
        "$37 sentinel untouched"
    );
    assert_eq!(restored.core.cgadd(), 0x38, "CGADD advanced $37 -> $38");

    let line = split_log.line_codes(1);
    assert_eq!(line.len(), 256);
    assert!(line[..=78].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    assert!(line[79..].iter().all(|&c| pixel_bgr555(c) == 0x7c00));
}

#[test]
fn contended_vram_cgram_oam_fixture4() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Set sentinels in force blank.
    write_reg(&mut ppu, 0x2115, 0x00); // Increment on low byte, step 1
    write_reg(&mut ppu, 0x2116, 0x40);
    write_reg(&mut ppu, 0x2117, 0x00);
    write_reg(&mut ppu, 0x2118, 0xaa);
    write_reg(&mut ppu, 0x2116, 0x40);
    write_reg(&mut ppu, 0x2117, 0x00);
    assert_eq!(ppu.ram.read_vram_word(0x0040), 0x00aa);

    // Put recognizable bytes in OAM entry 20 ($050) and entry 0 ($000).
    ppu.ram.write_oam_byte(0x000, 0x11);
    ppu.ram.write_oam_byte(0x001, 0x22);
    ppu.ram.write_oam_byte(0x050, 0x5c);
    ppu.ram.write_oam_byte(0x205, 0x00);
    write_reg(&mut ppu, 0x2102, 0x00); // CPU OAM word address = 0
    write_reg(&mut ppu, 0x2103, 0x00); // Rotation OFF

    // Unblank and advance to H=40 (master 160) on V=0.
    write_reg(&mut ppu, 0x2100, 0x0f);
    ppu.apply_timed_write(
        TimedWrite {
            master: 160,
            register: 0x2118,
            value: 0x55,
        },
        &mut (),
    );
    // VRAM write blocked, VMADD incremented 0x0040 -> 0x0041.
    assert_eq!(ppu.core.vram_addr(), 0x0041);
    assert_eq!(ppu.ram.read_vram_word(0x0040), 0x00aa);

    // At H=40 after entry 20's position read: $2138 reads $050, $2104 writes $205.
    let oam_read = ppu.read_at(160, 0x2138, 0, true, &mut ());
    assert_eq!(oam_read, 0x5c);
    write_reg(&mut ppu, 0x2104, 0xa5);
    assert_eq!(ppu.ram.read_oam_byte(0x205), 0xa5);
    assert_eq!(ppu.ram.read_oam_byte(0x000), 0x11);
    assert_eq!(ppu.ram.read_oam_byte(0x001), 0x22);

    // Repeat VRAM/OAM writes in force blank: pair latches and normal addressing work.
    write_reg(&mut ppu, 0x2100, 0x80);
    write_reg(&mut ppu, 0x2102, 0x00);
    write_reg(&mut ppu, 0x2103, 0x00);
    write_reg(&mut ppu, 0x2104, 0x33); // Even: latched only
    assert_eq!(ppu.ram.read_oam_byte(0x000), 0x11);
    write_reg(&mut ppu, 0x2104, 0x44); // Odd: commits pair (0x33, 0x44)
    assert_eq!(ppu.ram.read_oam_byte(0x000), 0x33);
    assert_eq!(ppu.ram.read_oam_byte(0x001), 0x44);

    // VRAM remap 8-bit rotation (VMAIN.3:2 = 1) and prefetch readback.
    write_reg(&mut ppu, 0x2115, 0x84); // Inc on high, 8-bit remap, step 1
    write_reg(&mut ppu, 0x2116, 0x21); // 0x0021 -> rotated low 8 bits: ((1<<3)|(1)) = 0x09
    write_reg(&mut ppu, 0x2117, 0x00);
    write_reg(&mut ppu, 0x2118, 0xde);
    write_reg(&mut ppu, 0x2119, 0xad);
    assert_eq!(ppu.ram.read_vram_word(0x0009), 0xadde);
    write_reg(&mut ppu, 0x2116, 0x21);
    write_reg(&mut ppu, 0x2117, 0x00);
    assert_eq!(ppu.read_at(161, 0x2139, 0, true, &mut ()), 0xde);
    assert_eq!(ppu.read_at(161, 0x213a, 0, true, &mut ()), 0xad);
}

#[test]
fn modes_0_1_tile_geometry_scroll_flip_and_priorities() {
    // Mode 1 BG3 priority boost + 16x16 flipped tile + fine H scroll.
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // BG1 4bpp tile 1 at 0x2000 (color 1 = Red), BG3 2bpp tile 1 at 0x4000 (color 1 = Blue).
    fill_solid_4bpp_tile(&mut ppu, 0x2000, 1, 1);
    fill_solid_2bpp_tile(&mut ppu, 0x4000, 1, 1);
    // For 16x16 test on BG2 at 0x3000: tile 0x11 (tx=1, ty=1) = color 2 (Green).
    fill_solid_4bpp_tile(&mut ppu, 0x3000, 0x11, 2);

    // BG1 map at 0x0000: high-priority tile 1.
    write_vram_word(&mut ppu, 0x0000, 0x2001);
    // BG2 map at 0x0400: 16x16 entry tile 0 with H-flip & V-flip (0xC000) so (0,0) picks (tx=1,ty=1)=0x11.
    write_vram_word(&mut ppu, 0x0400, 0xc000);
    // BG3 map at 0x0800: high-priority tile 1 (0x2001).
    write_vram_word(&mut ppu, 0x0800, 0x2001);

    ppu.ram.write_cgram_word(1, 0x001f); // Red (BG1 & BG3 color 1)
    ppu.ram.write_cgram_word(2, 0x03e0); // Green (BG2 color 2)
    ppu.ram.write_cgram_word(5, 0x7c00); // Blue (BG3 palette 1 color 1)
    // Put BG3 on palette 1 -> CGRAM 1*4+1 = 5 (Blue).
    write_vram_word(&mut ppu, 0x0800, 0x2401);

    write_reg(&mut ppu, 0x2107, 0x00); // BG1SC 0x0000
    write_reg(&mut ppu, 0x2108, 0x04); // BG2SC 0x0400
    write_reg(&mut ppu, 0x2109, 0x08); // BG3SC 0x0800
    write_reg(&mut ppu, 0x210b, 0x32); // BG1=0x2000, BG2=0x3000
    write_reg(&mut ppu, 0x210c, 0x04); // BG3=0x4000
    // Set VOFS = -1 for BG1, BG2, BG3 so V=1 displays row 0.
    for reg in [0x210e, 0x2110, 0x2112] {
        write_reg(&mut ppu, reg, 0xff);
        write_reg(&mut ppu, reg, 0x03);
    }

    // 1. Mode 1 WITHOUT BG3 boost: BG1+ (red) beats BG3+ (blue).
    write_reg(&mut ppu, 0x2105, 0x21); // Mode 1, BG2 large (16x16), BG3 boost OFF
    write_reg(&mut ppu, 0x212c, 0x07); // BG1 + BG2 + BG3
    write_reg(&mut ppu, 0x2100, 0x0f);
    let mut log = PixelLog::default();
    ppu.advance_catch_up_to(1364 * 2, &mut log);
    assert_eq!(pixel_bgr555(log.line_codes(1)[0]), 0x001f);

    // 2. Turn ON BG3 boost (0x29) before V=2: BG3+ (blue) beats BG1+ (red).
    write_reg(&mut ppu, 0x2105, 0x29);
    ppu.advance_catch_up_to(1364 * 3, &mut log);
    assert_eq!(pixel_bgr555(log.line_codes(2)[0]), 0x7c00);

    // 3. Disable BG1 & BG3 so BG2 16x16 H+V flipped tile shows Green on V=3 (row 2 of tile 0x11).
    write_reg(&mut ppu, 0x212c, 0x02);
    ppu.advance_catch_up_to(1364 * 4, &mut log);
    assert_eq!(pixel_bgr555(log.line_codes(3)[0]), 0x03e0);
}

#[test]
fn sprites_sizes_rotation_and_x_minus_256() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Verify all 8 OBSEL size pairs via sprite_entry viewer.
    let expected_sizes = [
        ((8, 8), (16, 16)),
        ((8, 8), (32, 32)),
        ((8, 8), (64, 64)),
        ((16, 16), (32, 32)),
        ((16, 16), (64, 64)),
        ((32, 32), (64, 64)),
        ((16, 32), (32, 64)),
        ((16, 32), (32, 32)),
    ];
    set_oam_sprite(&mut ppu, 0, 16, 0, 0, 0, false);
    set_oam_sprite(&mut ppu, 1, 32, 0, 0, 0, true);
    for (idx, &(small, large)) in expected_sizes.iter().enumerate() {
        let obsel = u8::try_from(idx).unwrap() << 5;
        write_reg(&mut ppu, 0x2101, obsel);
        let s0 = ppu.core.sprite_entry(&ppu.ram, 0).unwrap();
        let s1 = ppu.core.sprite_entry(&ppu.ram, 1).unwrap();
        assert_eq!((s0.width, s0.height), small);
        assert_eq!((s1.width, s1.height), large);
    }

    // Priority rotation: sprite 0 (red) and sprite 4 (green) overlap at x=20.
    // With OAMADD word=8 (byte=16 -> entry 4) and rotation enabled, sprite 4 wins!
    fill_solid_4bpp_tile(&mut ppu, 0x0000, 1, 1);
    fill_solid_4bpp_tile(&mut ppu, 0x0000, 2, 2);
    ppu.ram.write_cgram_word(129, 0x001f); // Red
    ppu.ram.write_cgram_word(130, 0x03e0); // Green
    for i in 0..128_u8 {
        set_oam_sprite(&mut ppu, i, 0, 240, 0, 0, false);
    }
    set_oam_sprite(&mut ppu, 0, 20, 0, 1, 0x30, false);
    set_oam_sprite(&mut ppu, 4, 20, 0, 2, 0x30, false);
    // Also put an X=-256 sprite at entry 10: must be selected without drawing.
    set_oam_sprite(&mut ppu, 10, -256, 0, 1, 0x30, false);

    write_reg(&mut ppu, 0x2101, 0x00);
    write_reg(&mut ppu, 0x2102, 0x08); // Word 8 -> byte 16 -> entry 4
    write_reg(&mut ppu, 0x2103, 0x80); // Rotation ON
    write_reg(&mut ppu, 0x212c, 0x10);
    write_reg(&mut ppu, 0x2100, 0x0f);

    let mut log = PixelLog::default();
    ppu.advance_catch_up_to(1364 * 2, &mut log);
    let eval = ppu.core.evaluated_sprites();
    // On V=1 (evaluating for V=2): sprite 4, 10, 0 are selected in rotated order.
    assert_eq!(eval.count, 3);
    assert_eq!(&eval.entries[..3], &[4, 10, 0]);
    let line = log.line_codes(1);
    assert_eq!(pixel_bgr555(line[20]), 0x03e0, "rotated entry 4 wins");
    assert_eq!(pixel_bgr555(line[0]), 0x0000, "X=-256 does not draw");

    // Rectangular 16x32 V-flip (OBSEL pair 6 small = 16x32) reverses rows within
    // each 16x16 square half (row 0 maps to row 15, row 16 maps to row 31).
    let mut rect = Ppu::new(PpuProfile::ntsc_baseline());
    // Tile 0x10 row 7 = color 1 (red) -> row 15 of top 16x16 half.
    write_vram_word(&mut rect, 0x10 * 16 + 7, 0x00ff);
    // Tile 0x30 row 7 = color 2 (green) -> row 31 of bottom 16x16 half.
    write_vram_word(&mut rect, 0x30 * 16 + 7, 0xff00);
    rect.ram.write_cgram_word(129, 0x001f); // Red
    rect.ram.write_cgram_word(130, 0x03e0); // Green
    for i in 0..128_u8 {
        set_oam_sprite(&mut rect, i, 0, 240, 0, 0, false);
    }
    // Small sprite (16x32) at (8, 0), tile 0, V-flip set (0x80 | 0x30 = 0xB0).
    set_oam_sprite(&mut rect, 0, 8, 0, 0, 0xb0, false);
    write_reg(&mut rect, 0x2101, 6 << 5); // OBSEL 6: 16x32 / 32x64
    write_reg(&mut rect, 0x212c, 0x10);
    write_reg(&mut rect, 0x2100, 0x0f);
    let mut rlog = PixelLog::default();
    // Run through V=17 (V=0 primes V=1 -> row 0 flipped to 15; V=16 primes V=17 -> row 16 flipped to 31).
    rect.advance_catch_up_to(1364 * 18, &mut rlog);
    assert_eq!(pixel_bgr555(rlog.line_codes(1)[8]), 0x001f);
    assert_eq!(pixel_bgr555(rlog.line_codes(17)[8]), 0x03e0);
}

#[test]
fn blank_brightness_lut_open_bus_and_external_latch() {
    assert_eq!(PRESENTATION_LUT_VERSION, 1);
    // Fixture 5 math: $7FFF at brightness 5 -> channel 10 on all three channels.
    assert_eq!(scale_bgr555(0x7fff, 15), (31, 31, 31));
    assert_eq!(scale_bgr555(0x7fff, 5), (10, 10, 10));
    let full_white = canonical_pixel_code(0x7fff, 15);
    let dim_white = canonical_pixel_code(0x7fff, 5);
    assert_eq!(full_white >> 24, SNES_PPU_SOURCE_ID);
    assert_eq!(pixel_brightness(dim_white), 5);
    assert!(!pixel_is_blank(dim_white));
    assert_eq!(pixel_to_rgb8(full_white), [255, 255, 255]);
    assert_eq!(pixel_to_rgb8(dim_white), [82, 82, 82]);

    // Force blank emits SOURCE_BLANK and black RGB8.
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    ppu.ram.write_cgram_word(0, 0x7fff);
    write_reg(&mut ppu, 0x2100, 0x8f); // Force blank ON despite brightness 15
    let mut log = PixelLog::default();
    ppu.advance_catch_up_to(1364 * 2, &mut log);
    let line = log.line_codes(1);
    assert_eq!(line.len(), 256);
    assert!(line.iter().all(|&c| pixel_is_blank(c)));
    assert_eq!(pixel_to_rgb8(line[0]), [0, 0, 0]);

    // PPU1 vs PPU2 open bus independence and write-only readback.
    write_reg(&mut ppu, 0x211b, 0x00);
    write_reg(&mut ppu, 0x211b, 0x12); // M7A = 0x1200
    write_reg(&mut ppu, 0x211c, 0x00);
    write_reg(&mut ppu, 0x211c, 0x03); // M7B_hi = 3 -> product = 0x3600
    assert_eq!(ppu.read_at(1364 * 2, 0x2135, 0x99, true, &mut ()), 0x36);
    // $2104 returns PPU1 open bus (0x36); $2100 returns CPU open bus (0x99).
    assert_eq!(ppu.peek(0x2104, 0x99), 0x36);
    assert_eq!(ppu.peek(0x2100, 0x99), 0x99);

    // Autonomous external beam latch across a cut without any CPU read at the edge.
    let mut ext = Ppu::new(PpuProfile::ntsc_baseline());
    assert!(ext.core.schedule_external_latch(2, 400)); // V=2, H=100
    ext.advance_catch_up_to(1364 * 2 + 200, &mut ());
    assert_eq!(ext.peek(0x213f, 0) & 0x40, 0);
    let mut restored = clone_ppu(&ext);
    restored.advance_catch_up_to(1364 * 3, &mut ());
    assert_ne!(restored.peek(0x213f, 0) & 0x40, 0);
    assert_eq!(restored.read_at(1364 * 3, 0x213c, 0, true, &mut ()), 100);
    assert_eq!(restored.read_at(1364 * 3, 0x213d, 0, true, &mut ()), 2);
}

#[test]
fn read_only_viewers_have_zero_side_effects() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_2bpp_tile(&mut ppu, 0x1000, 3, 2);
    fill_solid_4bpp_tile(&mut ppu, 0x2000, 5, 11);
    write_vram_word(&mut ppu, 0x0400 + 32 + 2, 0xe805); // tile 5, pal 2, prio, hflip, vflip
    ppu.ram.write_cgram_word(7, 0x7c1f);
    write_reg(&mut ppu, 0x2107, 0x04); // BG1SC = 0x0400
    write_reg(&mut ppu, 0x210b, 0x02); // BG1 char base = 0x2000
    write_reg(&mut ppu, 0x212c, 0x01);

    let before_core = ppu.core;
    let before_raster = ppu.raster;

    let t2 = decode_tile_2bpp(ppu.ram.vram(), 0x1000, 3);
    assert_eq!(t2, [[2; 8]; 8]);
    let t4 = decode_tile_4bpp(ppu.ram.vram(), 0x2000, 5);
    assert_eq!(t4, [[11; 8]; 8]);
    assert_eq!(
        ppu.core.bg_layer(0),
        Some(BgLayerView {
            map_base_word: 0x0400,
            char_base_word: 0x2000,
            wide: false,
            tall: false,
            large_tiles: false,
            hofs: 0,
            vofs: 0,
            main_enabled: true,
            sub_enabled: false,
        })
    );
    let entry = ppu.core.tilemap_entry(&ppu.ram, 0, 2, 1).unwrap();
    assert_eq!(entry.tile, 5);
    assert_eq!(entry.palette, 2);
    assert!(entry.priority && entry.hflip && entry.vflip);
    let pal = palette_bgr555(ppu.ram.cgram());
    assert_eq!(pal[7], 0x7c1f);
    let rgb = palette_rgb8(ppu.ram.cgram(), 15);
    assert_eq!(rgb[7], [255, 0, 255]);
    assert_eq!(palette_scaled_5bit(ppu.ram.cgram(), 7, 5), (10, 0, 10));

    assert_eq!(ppu.core, before_core);
    assert_eq!(ppu.raster, before_raster);
}

#[test]
fn catch_up_matches_exact_bit_for_bit() {
    let build = || {
        let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
        fill_solid_4bpp_tile(&mut ppu, 0x2000, 1, 3);
        fill_solid_4bpp_tile(&mut ppu, 0x0000, 2, 6);
        for i in 0..1024_u16 {
            write_vram_word(&mut ppu, i, 1);
        }
        ppu.ram.write_cgram_word(3, 0x03e0);
        ppu.ram.write_cgram_word(134, 0x001f);
        for i in 0..128_u8 {
            set_oam_sprite(&mut ppu, i, 0, 240, 0, 0, false);
        }
        for i in 0..8_u8 {
            set_oam_sprite(&mut ppu, i, i16::from(i) * 24, 0, 2, 0x30, false);
        }
        write_reg(&mut ppu, 0x2105, 0x01);
        write_reg(&mut ppu, 0x210b, 0x02);
        write_reg(&mut ppu, 0x212c, 0x11);
        write_reg(&mut ppu, 0x2100, 0x0f);
        ppu
    };

    let mut exact = build();
    let mut catchup = build();
    let mut exact_log = PixelLog::default();
    let mut catchup_log = PixelLog::default();

    // Advance across multiple lines, including mid-line irregular targets and VBlank wrap.
    let targets = [137, 1364 + 43, 1364 + 400, 1364 * 4 + 17, 357_368 + 1500];
    for target in targets {
        exact.advance_exact_to(target, &mut exact_log);
        catchup.advance_catch_up_to(target, &mut catchup_log);
        assert_eq!(exact.raster, catchup.raster);
        assert_eq!(exact.core, catchup.core);
        assert_eq!(exact.master, catchup.master);
        assert_eq!(exact.line_start, catchup.line_start);
    }
    assert_eq!(exact_log, catchup_log);
}
