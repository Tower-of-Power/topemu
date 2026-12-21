// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;
use top_state::Pod;

use crate::{
    BgLayerView, BgTileFormat, LayerMask, Ppu, PpuCore, PpuProfile, PpuRam, Raster,
    SNES_PRESENT_WIDTH, TileBpp, TilemapEntry, TimedWrite, WindowLogic,
    color::{
        PRESENTATION_LUT_VERSION, SNES_PPU_SOURCE_ID, canonical_pixel_code, direct_color_bgr555,
        expand_span_to_row_512, pixel_bgr555, pixel_brightness, pixel_is_blank, pixel_to_rgb8,
        scale_bgr555,
    },
    ppu::PixelSink,
    view::{
        bg_pixel_bgr555, bg_tile_format, decode_mode7_tile, decode_tile_2bpp, decode_tile_4bpp,
        decode_tile_8bpp, decode_tile_entry_pixel, decode_tile_pixel, palette_bgr555, palette_rgb8,
        palette_scaled_5bit, render_presentation_line_rgb8,
    },
};

#[derive(Default, Debug, Eq, PartialEq)]
struct PixelLog {
    pixels: Vec<(u16, u64, u32, u32)>,
}

impl PixelSink for PixelLog {
    fn pixel(&mut self, raster: u16, master: u64, code: u32) {
        self.pixels.push((raster, master, 4, code));
    }

    fn pixel_with_period(&mut self, raster: u16, master: u64, period: u32, code: u32) {
        self.pixels.push((raster, master, period, code));
    }
}

impl PixelLog {
    fn line_codes(&self, v: u16) -> Vec<u32> {
        self.pixels
            .iter()
            .filter(|&&(line, _, _, _)| line == v)
            .map(|&(_, _, _, code)| code)
            .collect()
    }

    fn line_samples(&self, v: u16) -> Vec<(u64, u32, u32)> {
        self.pixels
            .iter()
            .filter(|&&(line, _, _, _)| line == v)
            .map(|&(_, master, period, code)| (master, period, code))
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
#[allow(clippy::too_many_lines)]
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
        set_oam_sprite(&mut rect, i, 0, 224, 0, 0, false);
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

fn fill_solid_8bpp_tile(ppu: &mut Ppu, char_base: u16, tile: u16, color: u8) {
    let base = char_base + tile * 32;
    for pair in 0..4_u16 {
        let shift = pair * 2;
        let p0 = if (color >> shift) & 1 != 0 {
            0xff
        } else {
            0x00
        };
        let p1 = if (color >> (shift + 1)) & 1 != 0 {
            0xff
        } else {
            0x00
        };
        let word = u16::from_le_bytes([p0, p1]);
        for row in 0..8_u16 {
            write_vram_word(ppu, base + pair * 8 + row, word);
        }
    }
}

fn write_m7_pair(ppu: &mut Ppu, reg: u16, value: i16) {
    let [lo, hi] = value.to_le_bytes();
    write_reg(ppu, reg, lo);
    write_reg(ppu, reg, hi);
}

#[test]
fn modes_2_3_4_direct_color_and_offset_per_tile() {
    // 1. Mode 2: 4bpp BG1/BG2 + BG3 H and V offset-per-tile.
    let mut m2 = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_4bpp_tile(&mut m2, 0x2000, 1, 1); // Red
    fill_solid_4bpp_tile(&mut m2, 0x2000, 2, 2); // Green
    fill_solid_4bpp_tile(&mut m2, 0x2000, 3, 3); // Blue
    fill_solid_4bpp_tile(&mut m2, 0x2000, 4, 4); // Yellow
    m2.ram.write_cgram_word(1, 0x001f);
    m2.ram.write_cgram_word(2, 0x03e0);
    m2.ram.write_cgram_word(3, 0x7c00);
    m2.ram.write_cgram_word(4, 0x03ff);

    // BG1 map at 0x0000: row 0 has tile 1 at cols 0..3, tile 2 at col 5; row 2 col 1 has tile 3.
    write_vram_word(&mut m2, 0x0000, 1);
    write_vram_word(&mut m2, 0x0001, 1);
    write_vram_word(&mut m2, 0x0005, 2);
    write_vram_word(&mut m2, 0x0041, 3); // map_y=2, map_x=1
    // BG2 map at 0x0400: row 0 col 0 = tile 4 (low prio).
    write_vram_word(&mut m2, 0x0400, 4);
    // BG3 OPT map at 0x0800:
    // Group 0 fetches OH/OV for group 1 (x=8..15):
    //   OH (row 0, col 0) = 0x2020 (bit 13 = BG1 enable, H offset = 32 -> col 1+4 = 5 -> tile 2).
    //   OV (row 1, col 0 = 0x0820) = 0x0000 (disabled).
    // Group 1 fetches OH/OV for group 2 (x=16..23):
    //   OH (row 0, col 1) = 0x0000 (disabled).
    //   OV (row 1, col 1 = 0x0821) = 0x2010 (bit 13 = BG1 enable, V offset = 16 -> map_y=2).
    // Put tile 3 at map_y=2, map_x=2 as well (0x0042).
    write_vram_word(&mut m2, 0x0042, 3);
    write_vram_word(&mut m2, 0x0800, 0x2020);
    write_vram_word(&mut m2, 0x0820, 0x0000);
    write_vram_word(&mut m2, 0x0801, 0x0000);
    write_vram_word(&mut m2, 0x0821, 0x200f); // V=1 + 15 = 16 -> map_y=2

    write_reg(&mut m2, 0x2105, 0x02); // Mode 2
    write_reg(&mut m2, 0x2107, 0x00); // BG1 map 0x0000
    write_reg(&mut m2, 0x2108, 0x04); // BG2 map 0x0400
    write_reg(&mut m2, 0x2109, 0x08); // BG3 OPT map 0x0800
    write_reg(&mut m2, 0x210b, 0x22); // BG1/BG2 char base 0x2000
    write_reg(&mut m2, 0x210e, 0xff); // BG1 VOFS = -1 (row 0 at V=1)
    write_reg(&mut m2, 0x210e, 0x03);
    write_reg(&mut m2, 0x212c, 0x01); // BG1 main
    write_reg(&mut m2, 0x2100, 0x0f);

    let mut log2 = PixelLog::default();
    m2.advance_catch_up_to(1364 * 2, &mut log2);
    let line2 = log2.line_codes(1);
    assert!(line2[0..8].iter().all(|&c| pixel_bgr555(c) == 0x001f)); // Group 0: normal scroll
    assert!(line2[8..16].iter().all(|&c| pixel_bgr555(c) == 0x03e0)); // Group 1: H OPT -> tile 2
    assert!(line2[16..24].iter().all(|&c| pixel_bgr555(c) == 0x7c00)); // Group 2: V OPT -> tile 3

    // 2. Mode 3: 8bpp BG1 indexed + 8bpp direct color (CGWSEL.0) + transparency before conversion.
    let mut m3 = Ppu::new(PpuProfile::ntsc_baseline());
    let dc_idx = 0b11_101_011_u8; // BB=3, GGG=5, RRR=3
    fill_solid_8bpp_tile(&mut m3, 0x2000, 1, dc_idx);
    fill_solid_8bpp_tile(&mut m3, 0x2000, 2, 0); // Transparent index 0
    assert_eq!(decode_tile_8bpp(m3.ram.vram(), 0x2000, 1), [[dc_idx; 8]; 8]);
    // Palette 5 (bgr = 101) at col 0 (tile 1) and col 1 (transparent tile 2).
    write_vram_word(&mut m3, 0x0000, (5 << 10) | 1);
    write_vram_word(&mut m3, 0x0001, (5 << 10) | 2);
    m3.ram.write_cgram_word(0, 0x0007); // Backdrop
    m3.ram.write_cgram_word(dc_idx, 0x1234); // Indexed CGRAM entry

    write_reg(&mut m3, 0x2105, 0x03); // Mode 3
    write_reg(&mut m3, 0x2107, 0x00);
    write_reg(&mut m3, 0x210b, 0x02);
    write_reg(&mut m3, 0x210e, 0xff);
    write_reg(&mut m3, 0x210e, 0x03);
    write_reg(&mut m3, 0x212c, 0x01);
    write_reg(&mut m3, 0x2130, 0x00); // Direct color OFF
    write_reg(&mut m3, 0x2100, 0x0f);

    let mut log3 = PixelLog::default();
    m3.advance_catch_up_to(1364 * 2, &mut log3);
    assert_eq!(pixel_bgr555(log3.line_codes(1)[0]), 0x1234);
    assert_eq!(pixel_bgr555(log3.line_codes(1)[8]), 0x0007);

    // Enable direct color (CGWSEL.0 = 1) for V=2.
    write_reg(&mut m3, 0x2130, 0x01);
    m3.advance_catch_up_to(1364 * 3, &mut log3);
    let expected_dc = direct_color_bgr555(dc_idx, 5);
    assert_eq!(expected_dc, 0x728e);
    assert_eq!(pixel_bgr555(log3.line_codes(2)[0]), expected_dc);
    // Index 0 remains transparent even with nonzero palette bits.
    assert_eq!(pixel_bgr555(log3.line_codes(2)[8]), 0x0007);

    // 3. Mode 4: single-word OPT (bit 15 = 0 -> H, bit 15 = 1 -> V).
    let mut m4 = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_8bpp_tile(&mut m4, 0x2000, 1, 1);
    fill_solid_8bpp_tile(&mut m4, 0x2000, 2, 2);
    fill_solid_8bpp_tile(&mut m4, 0x2000, 3, 3);
    m4.ram.write_cgram_word(1, 0x001f);
    m4.ram.write_cgram_word(2, 0x03e0);
    m4.ram.write_cgram_word(3, 0x7c00);
    write_vram_word(&mut m4, 0x0000, 1);
    write_vram_word(&mut m4, 0x0003, 2); // H OPT target for group 1 (col 1 + 2 = 3)
    write_vram_word(&mut m4, 0x0022, 3); // V OPT target for group 2 (row 1, col 2)
    // BG3 OPT at 0x0800:
    // col 0 (for group 1): bit 15 = 0 (H), bit 13 = BG1, offset 16 (2 tiles) -> 0x2010.
    // col 1 (for group 2): bit 15 = 1 (V), bit 13 = BG1, offset 7 (V=1+7=8 -> row 1) -> 0xA007.
    write_vram_word(&mut m4, 0x0800, 0x2010);
    write_vram_word(&mut m4, 0x0801, 0xa007);

    write_reg(&mut m4, 0x2105, 0x04); // Mode 4
    write_reg(&mut m4, 0x2107, 0x00);
    write_reg(&mut m4, 0x2109, 0x08);
    write_reg(&mut m4, 0x210b, 0x02);
    write_reg(&mut m4, 0x210e, 0xff);
    write_reg(&mut m4, 0x210e, 0x03);
    write_reg(&mut m4, 0x212c, 0x01);
    write_reg(&mut m4, 0x2100, 0x0f);

    let mut log4 = PixelLog::default();
    m4.advance_catch_up_to(1364 * 2, &mut log4);
    let line4 = log4.line_codes(1);
    assert!(line4[0..8].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    assert!(line4[8..16].iter().all(|&c| pixel_bgr555(c) == 0x03e0));
    assert!(line4[16..24].iter().all(|&c| pixel_bgr555(c) == 0x7c00));
}

#[test]
fn modes_5_6_hires_opt_and_interlace() {
    // 1. Mode 5: 16px-wide hires tiles with even (sub) / odd (main) interleaving + H-flip + interlace.
    let mut m5 = Ppu::new(PpuProfile::ntsc_baseline());
    // Tile 0 (left 8 hires px): even bits (7,5,3,1 -> 0xAA) = color 1 (red), odd bits (0x55) = color 2 (blue).
    // Tile 1 (right 8 hires px): solid color 3 (green) on row 0, color 4 (yellow) on row 1.
    for row in 0..8_u16 {
        let p0 = if row & 1 == 0 { 0xaa } else { 0x55 };
        let p1 = if row & 1 == 0 { 0x55 } else { 0xaa };
        write_vram_word(&mut m5, 0x2000 + row, u16::from_le_bytes([p0, p1]));
        write_vram_word(&mut m5, 0x2000 + 8 + row, 0x0000);
    }
    // Tile 1: row 0 = color 3, row 1 = color 4.
    write_vram_word(&mut m5, 0x2010, 0xffff); // row 0 planes 0-1 -> color 3
    write_vram_word(&mut m5, 0x2018, 0x0000);
    write_vram_word(&mut m5, 0x2011, 0x0000);
    write_vram_word(&mut m5, 0x2019, 0x00ff); // row 1 plane 2 -> color 4

    m5.ram.write_cgram_word(1, 0x001f); // Red
    m5.ram.write_cgram_word(2, 0x7c00); // Blue
    m5.ram.write_cgram_word(3, 0x03e0); // Green
    m5.ram.write_cgram_word(4, 0x03ff); // Yellow

    // Map col 0 = tile 0 (normal), col 1 = tile 0 with H-flip (0x4000).
    write_vram_word(&mut m5, 0x0000, 0x0000);
    write_vram_word(&mut m5, 0x0001, 0x4000);

    write_reg(&mut m5, 0x2105, 0x05); // Mode 5
    write_reg(&mut m5, 0x2107, 0x00);
    write_reg(&mut m5, 0x210b, 0x02);
    write_reg(&mut m5, 0x210e, 0xfe); // VOFS = -2 -> with interlace 2*V+field: V=1 F0 -> row 0, F1 -> row 1
    write_reg(&mut m5, 0x210e, 0x03);
    write_reg(&mut m5, 0x212c, 0x01); // BG1 main
    write_reg(&mut m5, 0x212d, 0x01); // BG1 sub
    write_reg(&mut m5, 0x2133, 0x01); // Screen interlace ON
    write_reg(&mut m5, 0x2100, 0x0f);

    // Run through Field 0 V=1 (263 lines in Field 0 = 358_732 clocks) + Field 1 V=1.
    let mut log5 = PixelLog::default();
    m5.advance_catch_up_to(1364 * 2, &mut log5);
    let f0_samples = log5.line_samples(1);
    assert_eq!(f0_samples.len(), 512);
    // Exact sub/main timestamps and period=2 for x=0: t=1364+92 and t=1364+94.
    assert_eq!(f0_samples[0].0, 1364 + 92);
    assert_eq!(f0_samples[0].1, 2);
    assert_eq!(f0_samples[1].0, 1364 + 94);
    assert_eq!(f0_samples[1].1, 2);
    // First 8 hires px (tile 0 row 0): alternating Red (even/sub), Blue (odd/main).
    assert_eq!(pixel_bgr555(f0_samples[0].2), 0x001f);
    assert_eq!(pixel_bgr555(f0_samples[1].2), 0x7c00);
    // Next 8 hires px (tile 1 row 0): Green (Field 0 reads even row 0!).
    assert_eq!(pixel_bgr555(f0_samples[8].2), 0x03e0);
    // Col 1 (hires px 16..32) has H-flip: first half is tile 1 (Green), second half is flipped tile 0 (Blue/Red).
    assert_eq!(pixel_bgr555(f0_samples[16].2), 0x03e0);
    assert_eq!(pixel_bgr555(f0_samples[24].2), 0x7c00);
    assert_eq!(pixel_bgr555(f0_samples[25].2), 0x001f);

    // Advance into Field 1 V=1 (Field 0 = 358_732 clocks).
    let mut log5_f1 = PixelLog::default();
    m5.advance_catch_up_to(358_732, &mut ());
    m5.advance_catch_up_to(358_732 + 1364 * 2, &mut log5_f1);
    let f1_samples = log5_f1.line_samples(1);
    assert_eq!(f1_samples.len(), 512);
    // Field 1 addresses 2*1 + 1 + (-2) = row 1 -> tile 0 swapped (Blue/Red), tile 1 is Yellow!
    assert_eq!(pixel_bgr555(f1_samples[0].2), 0x7c00);
    assert_eq!(pixel_bgr555(f1_samples[1].2), 0x001f);
    assert_eq!(pixel_bgr555(f1_samples[8].2), 0x03ff);

    // 2. Mode 6: 4bpp hires BG1 + OPT (doubled-coordinate H replacement per spec §5, BG2 ignored).
    let mut m6 = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_4bpp_tile(&mut m6, 0x2000, 0, 1); // Tile 0/1 = Red
    fill_solid_4bpp_tile(&mut m6, 0x2000, 1, 1);
    fill_solid_4bpp_tile(&mut m6, 0x2000, 2, 2); // Tile 2/3 = Green
    fill_solid_4bpp_tile(&mut m6, 0x2000, 3, 2);
    m6.ram.write_cgram_word(1, 0x001f);
    m6.ram.write_cgram_word(2, 0x03e0);
    write_vram_word(&mut m6, 0x0000, 0);
    write_vram_word(&mut m6, 0x0001, 0);
    write_vram_word(&mut m6, 0x0002, 2); // Map col 2 = Green
    // BG3 OPT at 0x0800 col 0 (for group 1): 0x2010 -> doubled (16 + 16) >> 1 = 16 -> map col 2!
    write_vram_word(&mut m6, 0x0800, 0x2010);

    write_reg(&mut m6, 0x2105, 0x06); // Mode 6
    write_reg(&mut m6, 0x2107, 0x00);
    write_reg(&mut m6, 0x2109, 0x08);
    write_reg(&mut m6, 0x210b, 0x02);
    write_reg(&mut m6, 0x210e, 0xff);
    write_reg(&mut m6, 0x210e, 0x03);
    write_reg(&mut m6, 0x212c, 0x03); // Enable BG1 + BG2 (BG2 must not render in Mode 6)
    write_reg(&mut m6, 0x212d, 0x03);
    write_reg(&mut m6, 0x2100, 0x0f);

    let mut log6 = PixelLog::default();
    m6.advance_catch_up_to(1364 * 2, &mut log6);
    let line6 = log6.line_codes(1);
    assert_eq!(line6.len(), 512);
    assert!(line6[0..16].iter().all(|&c| pixel_bgr555(c) == 0x001f)); // Group 0: col 0 (Red)
    assert!(line6[16..32].iter().all(|&c| pixel_bgr555(c) == 0x03e0)); // Group 1: Mode 6 H OPT -> col 2 (Green)
}

#[test]
#[allow(clippy::too_many_lines)]
fn mode7_fixture6_precision_clipping_extbg_and_flip_cut_invariance() {
    // Part A: Fixture 6 precision boundary: V=1, A=85, B=1, C=D=0, H=1024 -> x=3 is X=0, x=4 is X=1.
    let mut m7 = Ppu::new(PpuProfile::ntsc_baseline());
    // Mode 7 map entry (0, 0) = tile 1; tile 1 row 0 pixels: x=0 -> color 1, x=1 -> color 2.
    m7.ram.write_vram_low(0, 1);
    m7.ram.write_vram_high(64, 1); // Tile 1, (0, 0) = index 1
    m7.ram.write_vram_high(65, 2); // Tile 1, (1, 0) = index 2
    assert_eq!(decode_mode7_tile(m7.ram.vram(), 1)[0][0], 1);
    assert_eq!(decode_mode7_tile(m7.ram.vram(), 1)[0][1], 2);
    // Tile 0 (for M7SEL=$C0 outside fill): (7, 1) = index 3.
    m7.ram.write_vram_high(8 + 7, 3);
    // Map entry (127, 0) (wrapped X=1023, Y=1 -> map_x=127, map_y=0): tile 2, (7, 1) = index 4.
    m7.ram.write_vram_low(127, 2);
    m7.ram.write_vram_high(2 * 64 + 8 + 7, 4);
    m7.ram.write_cgram_word(0, 0x0001); // Backdrop
    m7.ram.write_cgram_word(1, 0x001f); // Red
    m7.ram.write_cgram_word(2, 0x03e0); // Green
    m7.ram.write_cgram_word(3, 0x7c00); // Blue
    m7.ram.write_cgram_word(4, 0x03ff); // Yellow

    write_reg(&mut m7, 0x2105, 0x07); // Mode 7
    write_reg(&mut m7, 0x211a, 0x00); // Wrap
    write_m7_pair(&mut m7, 0x211b, 85); // M7A = 85
    write_m7_pair(&mut m7, 0x211c, 1); // M7B = 1 (1 * y rounds down to 0 mod 64)
    write_m7_pair(&mut m7, 0x211d, 0);
    write_m7_pair(&mut m7, 0x211e, 0);
    write_m7_pair(&mut m7, 0x211f, 0);
    write_m7_pair(&mut m7, 0x2120, 0);
    write_m7_pair(&mut m7, 0x210d, 1024); // H offset = 1024 -> clipped dx = 0
    write_m7_pair(&mut m7, 0x210e, 0);
    write_reg(&mut m7, 0x212c, 0x01);
    write_reg(&mut m7, 0x2100, 0x0f);

    let mut log = PixelLog::default();
    m7.advance_catch_up_to(1364 * 2, &mut log);
    let line1 = log.line_codes(1);
    assert_eq!(pixel_bgr555(line1[3]), 0x001f, "x=3 samples source X=0");
    assert_eq!(pixel_bgr555(line1[4]), 0x03e0, "x=4 samples source X=1");

    // Part B: A=256, B=0, H=-1 -> x=0 samples source -1, x=1 samples source 0.
    // Test all three M7SEL[7:6] outside-map behaviors.
    for (m7sel, expect_x0) in [
        (0x00_u8, 0x03ff_u16), // Wrap: X=-1 -> 1023 -> tile 2 (7,1) = Yellow
        (0x80_u8, 0x0001_u16), // Transparent outside -> Backdrop
        (0xc0_u8, 0x7c00_u16), // Tile 0 fill: (7,1) = Blue
    ] {
        let mut clip_ppu = Ppu::new(PpuProfile::ntsc_baseline());
        clip_ppu.ram.write_vram_low(0, 1);
        clip_ppu.ram.write_vram_high(64 + 8, 1); // Tile 1 (0, 1) = Red
        clip_ppu.ram.write_vram_high(8 + 7, 3); // Tile 0 (7, 1) = Blue
        clip_ppu.ram.write_vram_low(127, 2);
        clip_ppu.ram.write_vram_high(2 * 64 + 8 + 7, 4); // Tile 2 (7, 1) = Yellow
        clip_ppu.ram.write_cgram_word(0, 0x0001);
        clip_ppu.ram.write_cgram_word(1, 0x001f);
        clip_ppu.ram.write_cgram_word(3, 0x7c00);
        clip_ppu.ram.write_cgram_word(4, 0x03ff);

        write_reg(&mut clip_ppu, 0x2105, 0x07);
        write_reg(&mut clip_ppu, 0x211a, m7sel);
        write_m7_pair(&mut clip_ppu, 0x211b, 256); // M7A = 1.0
        write_m7_pair(&mut clip_ppu, 0x211c, 0);
        write_m7_pair(&mut clip_ppu, 0x211d, 0);
        write_m7_pair(&mut clip_ppu, 0x211e, 256); // M7D = 1.0 (so V=1 -> Y=1)
        write_m7_pair(&mut clip_ppu, 0x211f, 0);
        write_m7_pair(&mut clip_ppu, 0x2120, 0);
        write_m7_pair(&mut clip_ppu, 0x210d, -1); // H=-1
        write_m7_pair(&mut clip_ppu, 0x210e, 0);
        write_reg(&mut clip_ppu, 0x212c, 0x01);
        write_reg(&mut clip_ppu, 0x2100, 0x0f);

        let mut clog = PixelLog::default();
        clip_ppu.advance_catch_up_to(1364 * 2, &mut clog);
        let l = clog.line_codes(1);
        assert_eq!(pixel_bgr555(l[0]), expect_x0, "M7SEL={m7sel:#04x} x=0");
        assert_eq!(pixel_bgr555(l[1]), 0x001f, "M7SEL={m7sel:#04x} x=1");
    }

    // Part C: EXTBG ($81 -> BG2 index $01 high priority beats BG1 $81; $01 -> BG1 beats BG2 low prio)
    // plus full-line H/V flip cut invariance across a mid-line serialized cut!
    let make_extbg = || {
        let mut p = Ppu::new(PpuProfile::ntsc_baseline());
        // Tile 0: pixel (0, 0) = 0x81, pixel (1, 0) = 0x01, pixel (2, 0) = 0x80 (BG2 transparent, BG1 opaque).
        for i in 0..16_384_u16 {
            p.ram.write_vram_low(i, 0);
        }
        p.ram.write_vram_high(0, 0x81);
        p.ram.write_vram_high(1, 0x01);
        p.ram.write_vram_high(2, 0x80);
        // Also populate (7, 7) for flipped checks.
        p.ram.write_vram_high(7 * 8 + 7, 0x81);
        p.ram.write_cgram_word(0x01, 0x03e0); // Green (BG2 index $01)
        p.ram.write_cgram_word(0x80, 0x7c1f); // Magenta (BG1 index $80)
        p.ram.write_cgram_word(0x81, 0x001f); // Red (BG1 index $81)

        write_reg(&mut p, 0x2105, 0x07);
        write_reg(&mut p, 0x211a, 0x03); // Both H-flip and V-flip ON
        write_m7_pair(&mut p, 0x211b, 256);
        write_m7_pair(&mut p, 0x211c, 0);
        write_m7_pair(&mut p, 0x211d, 0);
        write_m7_pair(&mut p, 0x211e, 256);
        write_m7_pair(&mut p, 0x211f, 0);
        write_m7_pair(&mut p, 0x2120, 0);
        write_m7_pair(&mut p, 0x210d, 0);
        write_m7_pair(&mut p, 0x210e, -254); // With V=1 -> y_eff = 254; dy = -254 -> Y = 0!
        write_reg(&mut p, 0x2133, 0x40); // EXTBG ON
        write_reg(&mut p, 0x212c, 0x03); // BG1 + BG2
        write_reg(&mut p, 0x2100, 0x0f);
        p
    };

    let mut full = make_extbg();
    let mut full_log = PixelLog::default();
    full.advance_catch_up_to(1364 * 2, &mut full_log);

    // Cut mid-line at H=100 (t=1364+400), restore via Pod serialization, finish line.
    let mut split = make_extbg();
    let mut split_log = PixelLog::default();
    split.advance_catch_up_to(1364 + 400, &mut split_log);
    let mut restored = clone_ppu(&split);
    restored.advance_catch_up_to(1364 * 2, &mut split_log);

    assert_eq!(restored.core, full.core);
    assert_eq!(split_log, full_log);

    // With H-flip, x=255 maps to x_eff=0 (src_x=0 -> byte 0x81 -> BG2 high prio Green beats BG1 Red!),
    // x=254 maps to x_eff=1 (src_x=1 -> byte 0x01 -> BG1 beats BG2 low prio, both index $01 -> Green),
    // x=253 maps to x_eff=2 (src_x=2 -> byte 0x80 -> BG2 transparent, BG1 $80 -> Magenta!).
    let ext_line = full_log.line_codes(1);
    assert_eq!(pixel_bgr555(ext_line[255]), 0x03e0);
    assert_eq!(pixel_bgr555(ext_line[253]), 0x7c1f);

    // Verify Mode 7 direct color (CGWSEL.0 = 1) uses palette 0.
    let mut dc7 = Ppu::new(PpuProfile::ntsc_baseline());
    dc7.ram.write_vram_high(0, 0b11_101_011);
    write_reg(&mut dc7, 0x2105, 0x07);
    write_m7_pair(&mut dc7, 0x211b, 256);
    write_m7_pair(&mut dc7, 0x211e, 256);
    write_m7_pair(&mut dc7, 0x210e, -1);
    write_reg(&mut dc7, 0x2130, 0x01); // Direct color ON
    write_reg(&mut dc7, 0x212c, 0x01);
    write_reg(&mut dc7, 0x2100, 0x0f);
    let mut dc7_log = PixelLog::default();
    dc7.advance_catch_up_to(1364 * 2, &mut dc7_log);
    assert_eq!(
        pixel_bgr555(dc7_log.line_codes(1)[0]),
        direct_color_bgr555(0b11_101_011, 0)
    );
}

#[test]
fn mosaic_horizontal_vertical_reload_and_hires() {
    // 1. Horizontal & vertical 2x2 mosaic + mid-frame off->on counter reload on V=3.
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Tile 1: row 0 pixels alternating colors 1,2,1,2...; row 1 solid color 3; row 2 solid color 1; row 3 solid color 2.
    write_vram_word(&mut ppu, 0x2008, 0x55aa); // row 0: alternating 1 (Red), 2 (Green)
    write_vram_word(&mut ppu, 0x2009, 0xffff); // row 1: color 3 (Blue)
    write_vram_word(&mut ppu, 0x200a, 0x55aa); // row 2: alternating 1 (Red), 2 (Green)
    write_vram_word(&mut ppu, 0x200b, 0xff00); // row 3: color 2 (Green)
    write_vram_word(&mut ppu, 0x200c, 0xffff); // row 4: color 3 (Blue)
    for col in 0..32_u16 {
        write_vram_word(&mut ppu, col, 1);
    }
    ppu.ram.write_cgram_word(1, 0x001f); // Red
    ppu.ram.write_cgram_word(2, 0x03e0); // Green
    ppu.ram.write_cgram_word(3, 0x7c00); // Blue

    write_reg(&mut ppu, 0x2105, 0x00); // Mode 0
    write_reg(&mut ppu, 0x2107, 0x00);
    write_reg(&mut ppu, 0x210b, 0x02);
    write_reg(&mut ppu, 0x210e, 0xff); // VOFS = -1 so V=1..5 read tile rows 0..4
    write_reg(&mut ppu, 0x210e, 0x03);
    write_reg(&mut ppu, 0x212c, 0x01);
    write_reg(&mut ppu, 0x2106, 0x00); // Mosaic initially OFF
    write_reg(&mut ppu, 0x2100, 0x0f);

    let mut log = PixelLog::default();
    // V=1 (row 0, unmosaicked) and V=2 (row 1, unmosaicked).
    ppu.advance_catch_up_to(1364 * 3, &mut log);
    assert_eq!(pixel_bgr555(log.line_codes(1)[0]), 0x001f);
    assert_eq!(pixel_bgr555(log.line_codes(1)[1]), 0x03e0);
    assert_eq!(pixel_bgr555(log.line_codes(2)[0]), 0x7c00);

    // At V=3 H=0 (after begin_line V=3), turn mosaic ON ($11 = size 2, BG1 enabled) -> restarts at V=3!
    ppu.apply_timed_write(
        TimedWrite {
            master: 1364 * 3 + 1,
            register: 0x2106,
            value: 0x11,
        },
        &mut log,
    );
    ppu.advance_catch_up_to(1364 * 6, &mut log);
    // V=3 uses row 2 with 2x2 mosaic (x=0,1 both Red!), V=4 repeats row 2 (Red!), V=5 advances to row 4 (Blue!).
    assert_eq!(pixel_bgr555(log.line_codes(3)[0]), 0x001f);
    assert_eq!(pixel_bgr555(log.line_codes(3)[1]), 0x001f);
    assert_eq!(pixel_bgr555(log.line_codes(4)[0]), 0x001f);
    assert_eq!(pixel_bgr555(log.line_codes(4)[1]), 0x001f);
    assert_eq!(pixel_bgr555(log.line_codes(5)[0]), 0x7c00);

    // 2. Hires Mode 5 mosaic repeats the even (sub) sample across both sub and main!
    let mut hm = Ppu::new(PpuProfile::ntsc_baseline());
    for row in 0..8_u16 {
        write_vram_word(&mut hm, 0x2000 + row, 0x55aa); // Even px = 1 (Red), odd px = 2 (Blue)
    }
    hm.ram.write_cgram_word(1, 0x001f);
    hm.ram.write_cgram_word(2, 0x7c00);
    write_reg(&mut hm, 0x2105, 0x05); // Mode 5
    write_reg(&mut hm, 0x210b, 0x02);
    write_reg(&mut hm, 0x210e, 0xff);
    write_reg(&mut hm, 0x210e, 0x03);
    write_reg(&mut hm, 0x2106, 0x11); // Size 2, BG1 mosaic ON
    write_reg(&mut hm, 0x212c, 0x01);
    write_reg(&mut hm, 0x212d, 0x01);
    write_reg(&mut hm, 0x2100, 0x0f);
    let mut hlog = PixelLog::default();
    hm.advance_catch_up_to(1364 * 2, &mut hlog);
    let hline = hlog.line_codes(1);
    assert_eq!(hline.len(), 512);
    // First 4 hires samples (2 logical dots) all repeat the even sample (Red)!
    assert!(hline[0..4].iter().all(|&c| pixel_bgr555(c) == 0x001f));
}

#[test]
#[allow(clippy::too_many_lines)]
fn windows_and_color_math_matrix() {
    // 1. Dual windows W1/W2, invert, OR/AND/XOR/XNOR, and TMW layer masking.
    // W1 = [10, 30], W2 = [20, 40]:
    //   x=5 (0,0), x=15 (1,0), x=25 (1,1), x=35 (0,1), x=45 (0,0).
    let expected_mask = [
        (0u8, [false, true, true, true, false]),   // OR
        (1u8, [false, false, true, false, false]), // AND
        (2u8, [false, true, false, true, false]),  // XOR
        (3u8, [true, false, true, false, true]),   // XNOR
    ];
    for (logic, masked) in expected_mask {
        let mut p = Ppu::new(PpuProfile::ntsc_baseline());
        fill_solid_2bpp_tile(&mut p, 0x2000, 1, 1);
        for col in 0..32_u16 {
            write_vram_word(&mut p, col, 1);
        }
        p.ram.write_cgram_word(0, 0x0000); // Backdrop = Black
        p.ram.write_cgram_word(1, 0x001f); // BG1 = Red
        write_reg(&mut p, 0x2105, 0x00);
        write_reg(&mut p, 0x210b, 0x02);
        write_reg(&mut p, 0x210e, 0xff);
        write_reg(&mut p, 0x210e, 0x03);
        write_reg(&mut p, 0x2123, 0x0a); // BG1: W1 enable (bit 1) + W2 enable (bit 3)
        write_reg(&mut p, 0x2126, 10);
        write_reg(&mut p, 0x2127, 30);
        write_reg(&mut p, 0x2128, 20);
        write_reg(&mut p, 0x2129, 40);
        write_reg(&mut p, 0x212a, logic); // BG1 logic
        write_reg(&mut p, 0x212c, 0x01); // TM = BG1
        write_reg(&mut p, 0x212e, 0x01); // TMW = BG1
        write_reg(&mut p, 0x2100, 0x0f);

        let mut log = PixelLog::default();
        p.advance_catch_up_to(1364 * 2, &mut log);
        let line = log.line_codes(1);
        for (&x, &is_masked) in [5usize, 15, 25, 35, 45].iter().zip(&masked) {
            let expected = if is_masked { 0x0000 } else { 0x001f };
            assert_eq!(pixel_bgr555(line[x]), expected, "logic={logic} x={x}");
        }
    }

    // 2. Color math: add/sub, saturation, half-add unbounded sum, sub-to-fixed fallback half
    //    suppression, clip-to-black modes 2 vs 3 half rules, and OBJ palette 0-3 vs 4-7 eligibility.
    let run_math = |cgwsel: u8, cgadsub: u8, ts: u8, obj_pal: u8| -> u16 {
        let mut p = Ppu::new(PpuProfile::ntsc_baseline());
        fill_solid_4bpp_tile(&mut p, 0x0000, 1, 1); // Sprite tile 1 = color 1
        fill_solid_2bpp_tile(&mut p, 0x2000, 1, 1); // BG2 sub tile 1 = color 1
        for col in 0..32_u16 {
            write_vram_word(&mut p, 0x0400 + col, 1);
        }
        // Main OBJ color: R=20, G=10, B=31 -> (31<<10)|(10<<5)|20 = 0x7d54.
        let main_c = (31u16 << 10) | (10u16 << 5) | 0x14;
        // Sub BG2 color: R=10, G=30, B=31 -> (31<<10)|(30<<5)|10 = 0x7fca.
        let sub_c = (31u16 << 10) | (30u16 << 5) | 0x0a;
        p.ram.write_cgram_word(0x80 | (obj_pal << 4) | 1, main_c);
        p.ram.write_cgram_word(32 + 1, sub_c); // Mode 0 BG2 pal 0 color 1

        for i in 0..128_u8 {
            set_oam_sprite(&mut p, i, 0, 240, 0, 0, false);
        }
        set_oam_sprite(&mut p, 0, 0, 0, 1, 0x30 | (obj_pal << 1), false);

        write_reg(&mut p, 0x2101, 0x00);
        write_reg(&mut p, 0x2105, 0x00); // Mode 0
        write_reg(&mut p, 0x2108, 0x04); // BG2 map 0x0400
        write_reg(&mut p, 0x210b, 0x20); // BG2 char 0x2000
        write_reg(&mut p, 0x2110, 0xff);
        write_reg(&mut p, 0x2110, 0x03);
        // Color window: W1 = [0, 10] enabled on color window (high nibble of $2125 = 0x20).
        write_reg(&mut p, 0x2125, 0x20);
        write_reg(&mut p, 0x2126, 0);
        write_reg(&mut p, 0x2127, 10);
        // Fixed color = (R=6, G=8, B=10) written independently via $2132.
        write_reg(&mut p, 0x2132, 0x20 | 6);
        write_reg(&mut p, 0x2132, 0x40 | 8);
        write_reg(&mut p, 0x2132, 0x80 | 0x0a);
        write_reg(&mut p, 0x212c, 0x10); // TM = OBJ
        write_reg(&mut p, 0x212d, ts); // TS = BG2 (0x02) or empty (0x00)
        write_reg(&mut p, 0x2130, cgwsel);
        write_reg(&mut p, 0x2131, cgadsub);
        write_reg(&mut p, 0x2100, 0x0f);

        let mut log = PixelLog::default();
        p.advance_catch_up_to(1364 * 2, &mut log);
        pixel_bgr555(log.line_codes(1)[0])
    };

    let bgr = |r: u16, g: u16, b: u16| (b << 10) | (g << 5) | r;

    // OBJ palette 3 is EXEMPT from color math even with CGADSUB.4 = 1!
    assert_eq!(run_math(0x02, 0x10, 0x02, 3), bgr(20, 10, 31));
    // OBJ palette 4 IS eligible: sub-screen add -> (30, 31, 31).
    assert_eq!(run_math(0x02, 0x10, 0x02, 4), bgr(30, 31, 31));
    // Half add divides unbounded sum before clamp -> ((20+10)/2=15, (10+30)/2=20, (31+31)/2=31).
    assert_eq!(run_math(0x02, 0x50, 0x02, 4), bgr(15, 20, 31));
    // Sub without half -> (20-10=10, 0, 0); half sub -> (5, 0, 0).
    assert_eq!(run_math(0x02, 0x90, 0x02, 4), bgr(10, 0, 0));
    assert_eq!(run_math(0x02, 0xd0, 0x02, 4), bgr(5, 0, 0));
    // Sub-to-fixed fallback (CGWSEL.1=1, TS=0) SUPPRESSES half: (20+6=26, 10+8=18, 31+10->31).
    assert_eq!(run_math(0x02, 0x50, 0x00, 4), bgr(26, 18, 31));
    // Direct fixed color (CGWSEL.1=0) KEEPS half: ((20+6)/2=13, (10+8)/2=9, (31+10)/2=20).
    assert_eq!(run_math(0x00, 0x50, 0x00, 4), bgr(13, 9, 20));
    // Clip-to-black mode 2 (inside W1) SUPPRESSES half: (0+10=10, 0+30=30, 0+31=31).
    assert_eq!(run_math(0x82, 0x50, 0x02, 4), bgr(10, 30, 31));
    // Clip-to-black mode 3 (unconditional, Mesen2 baseline) PRESERVES half: (5, 15, 15).
    assert_eq!(run_math(0xc2, 0x50, 0x02, 4), bgr(5, 15, 15));
    // Prevent math mode 2 (inside W1): returns unmodified main (20, 10, 31).
    assert_eq!(run_math(0x22, 0x10, 0x02, 4), bgr(20, 10, 31));

    // 3. Pseudo-hires color math (sub pairs with prev_main, preserved across a mid-line cut).
    let make_ph = || {
        let mut p = Ppu::new(PpuProfile::ntsc_baseline());
        fill_solid_2bpp_tile(&mut p, 0x2000, 1, 1);
        for col in 0..32_u16 {
            write_vram_word(&mut p, col, 1);
            write_vram_word(&mut p, 0x0400 + col, 1);
        }
        p.ram.write_cgram_word(1, bgr(20, 0, 0)); // BG1 main = Red(20)
        p.ram.write_cgram_word(33, bgr(0, 0, 20)); // BG2 sub = Blue(20)
        write_reg(&mut p, 0x2105, 0x00);
        write_reg(&mut p, 0x2107, 0x00);
        write_reg(&mut p, 0x2108, 0x04);
        write_reg(&mut p, 0x210b, 0x22);
        write_reg(&mut p, 0x210e, 0xff);
        write_reg(&mut p, 0x210e, 0x03);
        write_reg(&mut p, 0x2110, 0xff);
        write_reg(&mut p, 0x2110, 0x03);
        write_reg(&mut p, 0x212c, 0x01); // TM = BG1
        write_reg(&mut p, 0x212d, 0x02); // TS = BG2
        write_reg(&mut p, 0x2130, 0x02); // Sub-screen math
        write_reg(&mut p, 0x2131, 0x41); // Half add on BG1
        write_reg(&mut p, 0x2133, 0x08); // Pseudo-hires ON
        write_reg(&mut p, 0x2100, 0x0f);
        p
    };
    let mut ph_full = make_ph();
    let mut ph_full_log = PixelLog::default();
    ph_full.advance_catch_up_to(1364 * 2, &mut ph_full_log);
    let ph_line = ph_full_log.line_codes(1);
    assert_eq!(ph_line.len(), 512);
    // x=0: sub has prev_main_eligible=false -> raw Blue(20); main mixes Red(20)+Blue(20)/2 = (10,0,10).
    assert_eq!(pixel_bgr555(ph_line[0]), bgr(0, 0, 20));
    assert_eq!(pixel_bgr555(ph_line[1]), bgr(10, 0, 10));
    // x=1: sub mixes Blue(20)+prev_main Red(20)/2 = (10,0,10); main = (10,0,10).
    assert_eq!(pixel_bgr555(ph_line[2]), bgr(10, 0, 10));
    assert_eq!(pixel_bgr555(ph_line[3]), bgr(10, 0, 10));

    // Cut mid-dot between sub(1) at t=1364+96 and main(1) at t=1364+98 -> identical output!
    let mut ph_split = make_ph();
    let mut ph_split_log = PixelLog::default();
    ph_split.advance_catch_up_to(1364 + 97, &mut ph_split_log);
    let mut ph_restored = clone_ppu(&ph_split);
    ph_restored.advance_catch_up_to(1364 * 2, &mut ph_split_log);
    assert_eq!(ph_restored.core, ph_full.core);
    assert_eq!(ph_split_log, ph_full_log);
}

#[test]
#[allow(clippy::too_many_lines)]
fn fixture7_mixed_256_512_obj_interlace_overscan_and_fixture8_counters() {
    // 1. Fixture 7: mixed low-res, Mode 5, pseudo-hires, and mid-line pseudo-hires switch at H=100.
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Mode 0 BG1 tile 1 (at 0x2000): solid color 1.
    fill_solid_2bpp_tile(&mut ppu, 0x2000, 1, 1);
    // Mode 5 BG1 tile 2 (at 0x3000): even px = color 1 (Red), odd px = color 2 (Blue) in 4bpp.
    for t in 2..=3_u16 {
        for row in 0..8_u16 {
            write_vram_word(&mut ppu, 0x3000 + t * 16 + row, 0x55aa);
            write_vram_word(&mut ppu, 0x3000 + t * 16 + 8 + row, 0x0000);
        }
    }
    for col in 0..32_u16 {
        write_vram_word(&mut ppu, col, 1); // Map A: tile 1
        write_vram_word(&mut ppu, 0x0400 + col, 2); // Map B: tile 2
    }
    // CGRAM: 1=Red, 2=Blue, 3=Green (use pal 0 color 1 = Green on line 1, Red on line 2, etc.)
    ppu.ram.write_cgram_word(1, 0x001f); // Red (Mode 5 even, BG1)
    ppu.ram.write_cgram_word(2, 0x7c00); // Blue (Mode 5 odd)
    ppu.ram.write_cgram_word(33, 0x001f); // Mode 0 BG2 color 1 = Red (sub)
    ppu.ram.write_cgram_word(5, 0x03e0); // Mode 0 BG1 pal 1 color 1 = Green
    ppu.ram.write_cgram_word(9, 0x7c00); // Mode 0 BG1 pal 2 color 1 = Blue
    // Map C (0x0800): pal 1 tile 1 (Green); Map D (0x0C00): pal 2 tile 1 (Blue).
    for col in 0..32_u16 {
        write_vram_word(&mut ppu, 0x0800 + col, (1 << 10) | 1);
        write_vram_word(&mut ppu, 0x0c00 + col, (2 << 10) | 1);
    }

    // Line 1: Mode 0 solid Green (low-res 256).
    write_reg(&mut ppu, 0x2105, 0x00);
    write_reg(&mut ppu, 0x2107, 0x08); // BG1 = Map C (Green)
    write_reg(&mut ppu, 0x2108, 0x00); // BG2 = Map A (Red on Mode 0 BG2)
    write_reg(&mut ppu, 0x210b, 0x22);
    write_reg(&mut ppu, 0x210e, 0xff);
    write_reg(&mut ppu, 0x210e, 0x03);
    write_reg(&mut ppu, 0x2110, 0xff);
    write_reg(&mut ppu, 0x2110, 0x03);
    write_reg(&mut ppu, 0x212c, 0x01);
    write_reg(&mut ppu, 0x212d, 0x00);
    write_reg(&mut ppu, 0x2100, 0x0f);

    let mut log = PixelLog::default();
    ppu.advance_catch_up_to(1364 * 2, &mut log);

    // Line 2: Mode 5 (Red even / Blue odd).
    write_reg(&mut ppu, 0x2105, 0x05);
    write_reg(&mut ppu, 0x2107, 0x04); // Map B (tile 2)
    write_reg(&mut ppu, 0x210b, 0x03); // BG1 char 0x3000
    write_reg(&mut ppu, 0x212c, 0x01);
    write_reg(&mut ppu, 0x212d, 0x01);
    ppu.advance_catch_up_to(1364 * 3, &mut log);

    // Line 3: Pseudo-hires (Red on sub BG2, Blue on main BG1).
    write_reg(&mut ppu, 0x2105, 0x00);
    write_reg(&mut ppu, 0x2107, 0x0c); // Map D (Blue)
    write_reg(&mut ppu, 0x210b, 0x22);
    write_reg(&mut ppu, 0x212c, 0x01); // Main = BG1 (Blue)
    write_reg(&mut ppu, 0x212d, 0x02); // Sub = BG2 (Red)
    write_reg(&mut ppu, 0x2133, 0x08); // Pseudo-hires ON
    ppu.advance_catch_up_to(1364 * 4, &mut log);

    // Line 4: Start low-res, switch pseudo-hires ON at H=100!
    write_reg(&mut ppu, 0x2133, 0x00);
    ppu.apply_timed_write(
        TimedWrite {
            master: 1364 * 4 + 100 * 4,
            register: 0x2133,
            value: 0x08,
        },
        &mut log,
    );
    ppu.advance_catch_up_to(1364 * 5, &mut log);

    // Verify all 4 lines and 512-wide expansion!
    let l1 = log.line_samples(1);
    assert_eq!(l1.len(), 256);
    assert!(
        l1.iter()
            .all(|&(_, per, c)| per == 4 && pixel_bgr555(c) == 0x03e0)
    );

    let l2 = log.line_samples(2);
    assert_eq!(l2.len(), 512);
    assert_eq!(pixel_bgr555(l2[0].2), 0x001f);
    assert_eq!(pixel_bgr555(l2[1].2), 0x7c00);

    let l3 = log.line_samples(3);
    assert_eq!(l3.len(), 512);
    assert_eq!(pixel_bgr555(l3[0].2), 0x001f);
    assert_eq!(pixel_bgr555(l3[1].2), 0x7c00);

    // Line 4: 79 low-res samples (x=0..=78, Blue) + 177*2=354 hires samples (Red/Blue).
    let l4 = log.line_samples(4);
    assert_eq!(l4.len(), 79 + 354);
    let mut row512 = [[0u8; 3]; 512];
    let lo_codes: Vec<u32> = l4[..79].iter().map(|&(_, _, c)| c).collect();
    let hi_codes: Vec<u32> = l4[79..].iter().map(|&(_, _, c)| c).collect();
    expand_span_to_row_512(&mut row512, 92, 4, &lo_codes);
    expand_span_to_row_512(&mut row512, 408, 2, &hi_codes);
    // First 79 dots duplicated -> 158 Blue pixels; then 354 alternating Red/Blue pixels!
    assert!(row512[..158].iter().all(|&rgb| rgb == [0, 0, 255]));
    assert_eq!(row512[158], [255, 0, 0]);
    assert_eq!(row512[159], [0, 0, 255]);
    assert_eq!(row512[510], [255, 0, 0]);
    assert_eq!(row512[511], [0, 0, 255]);

    // 2. OBJ interlace (SETINI.1): 8x8 sprite evaluates as 4 lines tall and reads row 2*dy + field.
    let mut oi = Ppu::new(PpuProfile::ntsc_baseline());
    // Tile 0: row 0 = color 1 (Red), row 1 = color 2 (Green).
    write_vram_word(&mut oi, 0, 0x00ff);
    write_vram_word(&mut oi, 1, 0xff00);
    oi.ram.write_cgram_word(129, 0x001f);
    oi.ram.write_cgram_word(130, 0x03e0);
    for i in 0..128_u8 {
        set_oam_sprite(&mut oi, i, 0, 240, 0, 0, false);
    }
    set_oam_sprite(&mut oi, 0, 0, 0, 0, 0x30, false);
    write_reg(&mut oi, 0x2101, 0x00);
    write_reg(&mut oi, 0x212c, 0x10);
    write_reg(&mut oi, 0x2133, 0x03); // Screen + OBJ interlace ON
    write_reg(&mut oi, 0x2100, 0x0f);
    let mut oi_f0 = PixelLog::default();
    oi.advance_catch_up_to(1364 * 2, &mut oi_f0);
    assert_eq!(pixel_bgr555(oi_f0.line_codes(1)[0]), 0x001f); // Field 0 -> row 0 (Red)
    oi.advance_catch_up_to(358_732, &mut ());
    let mut oi_f1 = PixelLog::default();
    oi.advance_catch_up_to(358_732 + 1364 * 2, &mut oi_f1);
    assert_eq!(pixel_bgr555(oi_f1.line_codes(1)[0]), 0x03e0); // Field 1 -> row 1 (Green)

    // 3. Overscan (SETINI.2): 239 visible lines (V=1..=239) when latched at end of V=0.
    let mut ov = Ppu::new(PpuProfile::ntsc_baseline());
    ov.ram.write_cgram_word(0, 0x03e0);
    write_reg(&mut ov, 0x2133, 0x04); // Overscan ON
    write_reg(&mut ov, 0x2100, 0x0f);
    let mut ov_log = PixelLog::default();
    ov.advance_catch_up_to(357_368, &mut ov_log);
    assert_eq!(ov_log.line_codes(225).len(), 256);
    assert_eq!(ov_log.line_codes(239).len(), 256);
    assert_eq!(ov_log.line_codes(240).len(), 0);

    // 4. Fixture 8: NTSC short line (1360 clocks on Field 1 V=240 -> 357_364 field clocks),
    //    PAL interlace long line (H=340), H read phase preserved across re-latch, STAT78 resets both phases.
    let mut ntsc = Ppu::new(PpuProfile::ntsc_baseline());
    ntsc.advance_catch_up_to(357_368 + 240 * 1364 + 1360, &mut ());
    assert_eq!(
        (
            ntsc.raster.v,
            ntsc.raster.h,
            ntsc.raster.short_line,
            ntsc.raster.dot()
        ),
        (240, 1359, true, 339)
    );
    ntsc.advance_catch_up_to(357_368 + 357_364, &mut ());
    assert_eq!(
        (ntsc.raster.v, ntsc.raster.h, ntsc.raster.field),
        (261, 1363, true)
    );
    // Re-latch after reading H low keeps H read phase at high; STAT78 resets both to low.
    let _ = ntsc.read_at(357_368 + 357_364, 0x2137, 0, true, &mut ());
    let _ = ntsc.read_at(357_368 + 357_364, 0x213c, 0, true, &mut ()); // H low -> phase=high
    let _ = ntsc.read_at(357_368 + 357_364, 0x2137, 0, true, &mut ()); // Re-latch preserves phase
    assert!(ntsc.raster.h_high);
    let _ = ntsc.read_at(357_368 + 357_364, 0x213f, 0, true, &mut ()); // STAT78 resets both
    assert!(!ntsc.raster.h_high && !ntsc.raster.v_high);

    let mut pal = Ppu::new(PpuProfile::pal_baseline());
    write_reg(&mut pal, 0x2133, 0x01); // PAL interlace
    // Field 0 = 426_932; Field 1 V=311 starts at 426_932 + 311 * 1364, H=340 is at clock 1364..1367.
    let pal_h340 = 426_932 + 311 * 1364 + 1365;
    pal.advance_catch_up_to(pal_h340 + 1, &mut ());
    assert_eq!(pal.raster.v, 311);
    assert_eq!(pal.raster.dot(), 340);
    pal.advance_catch_up_to(426_932 + 425_572, &mut ());
    assert_eq!(
        (pal.raster.v, pal.raster.h, pal.raster.field),
        (311, 1367, true)
    );
}

#[test]
fn catch_up_matches_exact_across_ppu2_modes_hires_math_and_interlace() {
    let build = || {
        let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
        // Mode 5 hires tile + Mode 7 VRAM + windows + color math + mosaic.
        for row in 0..8_u16 {
            write_vram_word(&mut ppu, 0x2000 + row, 0x55aa);
            write_vram_word(&mut ppu, 0x2008 + row, 0x33cc);
        }
        for i in 0..256_u16 {
            ppu.ram.write_vram_low(i, 0);
            ppu.ram.write_vram_high(i, (i & 0xff).to_le_bytes()[0]);
        }
        for i in 0..=255_u8 {
            ppu.ram
                .write_cgram_word(i, (u16::from(i).wrapping_mul(193)) & 0x7fff);
        }
        write_reg(&mut ppu, 0x2105, 0x05); // Start in Mode 5 hires
        write_reg(&mut ppu, 0x210b, 0x22);
        write_reg(&mut ppu, 0x2123, 0x22);
        write_reg(&mut ppu, 0x2125, 0x20);
        write_reg(&mut ppu, 0x2126, 20);
        write_reg(&mut ppu, 0x2127, 120);
        write_reg(&mut ppu, 0x212c, 0x03);
        write_reg(&mut ppu, 0x212d, 0x03);
        write_reg(&mut ppu, 0x212e, 0x01);
        write_reg(&mut ppu, 0x2130, 0x82);
        write_reg(&mut ppu, 0x2131, 0x43);
        write_reg(&mut ppu, 0x2132, 0xe0 | 0x0c);
        write_reg(&mut ppu, 0x2133, 0x09); // Interlace + pseudo-hires
        write_reg(&mut ppu, 0x2100, 0x0f);
        ppu
    };

    let mut exact = build();
    let mut catchup = build();
    let mut exact_log = PixelLog::default();
    let mut catchup_log = PixelLog::default();

    // Irregular cuts including mid-dot hires clocks (93, 95, 409) and mid-line mode switch to Mode 7 EXTBG.
    let cuts = [91, 1364 + 93, 1364 + 95, 1364 + 409, 1364 * 2 + 50];
    for cut in cuts {
        exact.advance_exact_to(cut, &mut exact_log);
        catchup.advance_catch_up_to(cut, &mut catchup_log);
        assert_eq!(exact.raster, catchup.raster);
        assert_eq!(exact.core, catchup.core);
        assert_eq!(exact.master, catchup.master);
        assert_eq!(exact.line_start, catchup.line_start);
    }

    // Switch to Mode 7 + EXTBG + mosaic + flips for line 3.
    for ppu in [&mut exact, &mut catchup] {
        write_reg(ppu, 0x2105, 0x07);
        write_reg(ppu, 0x211a, 0xc3);
        write_m7_pair(ppu, 0x211b, 200);
        write_m7_pair(ppu, 0x211c, 30);
        write_m7_pair(ppu, 0x211d, -30);
        write_m7_pair(ppu, 0x211e, 200);
        write_reg(ppu, 0x2106, 0x11);
        write_reg(ppu, 0x2133, 0x41); // EXTBG + interlace
    }
    for cut in [1364 * 3 + 100, 1364 * 4] {
        exact.advance_exact_to(cut, &mut exact_log);
        catchup.advance_catch_up_to(cut, &mut catchup_log);
        assert_eq!(exact.raster, catchup.raster);
        assert_eq!(exact.core, catchup.core);
    }
    assert_eq!(exact_log, catchup_log);
}

#[test]
#[allow(clippy::too_many_lines)]
fn viewer_tilemap_geometries_and_layouts_modes_0_to_7() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Mode 0..6 expected formats across BG1..BG4.
    let expected: [[BgTileFormat; 4]; 8] = [
        [
            BgTileFormat::Bpp2,
            BgTileFormat::Bpp2,
            BgTileFormat::Bpp2,
            BgTileFormat::Bpp2,
        ],
        [
            BgTileFormat::Bpp4,
            BgTileFormat::Bpp4,
            BgTileFormat::Bpp2,
            BgTileFormat::Unused,
        ],
        [
            BgTileFormat::Bpp4,
            BgTileFormat::Bpp4,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
        ],
        [
            BgTileFormat::Bpp8,
            BgTileFormat::Bpp4,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
        ],
        [
            BgTileFormat::Bpp8,
            BgTileFormat::Bpp2,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
        ],
        [
            BgTileFormat::Bpp4,
            BgTileFormat::Bpp2,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
        ],
        [
            BgTileFormat::Bpp4,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
        ],
        [
            BgTileFormat::Mode7,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
            BgTileFormat::Unused,
        ],
    ];
    for (mode, formats) in expected.iter().enumerate() {
        let mode_u8 = u8::try_from(mode).unwrap();
        write_reg(&mut ppu, 0x2105, mode_u8);
        for (bg, &fmt) in formats.iter().enumerate() {
            assert_eq!(bg_tile_format(mode_u8, bg, false), fmt);
            let geom = ppu.core.tilemap_geometry(ppu.raster, bg).unwrap();
            assert_eq!(geom.format, fmt);
        }
    }
    assert_eq!(bg_tile_format(7, 1, true), BgTileFormat::Mode7ExtBg);

    // 64x64 layout + 16x16 large tiles on BG1 in Mode 1.
    write_reg(&mut ppu, 0x2105, 0x11); // Mode 1, BG1 16x16
    write_reg(&mut ppu, 0x2107, 0x13); // Map base $1000, wide + tall (64x64)
    let geom = ppu.core.tilemap_geometry(ppu.raster, 0).unwrap();
    assert_eq!(
        (
            geom.tiles_x,
            geom.tiles_y,
            geom.tile_width,
            geom.tile_height,
            geom.pixel_width,
            geom.pixel_height
        ),
        (64, 64, 16, 16, 1024, 1024)
    );
    // Write distinct tile IDs into all four 32x32 screens of the 64x64 map.
    write_vram_word(&mut ppu, 0x1000, 0x0011); // (0, 0)
    write_vram_word(&mut ppu, 0x1400, 0x4022); // (32, 0) hflip
    write_vram_word(&mut ppu, 0x1800, 0x8033); // (0, 32) vflip
    write_vram_word(&mut ppu, 0x1c00, 0xe444); // (32, 32) prio+hflip+vflip+pal1
    assert_eq!(
        ppu.core.tilemap_entry(&ppu.ram, 0, 0, 0).unwrap().tile,
        0x011
    );
    let q1 = ppu.core.tilemap_entry(&ppu.ram, 0, 32, 0).unwrap();
    assert_eq!((q1.tile, q1.hflip, q1.vflip), (0x022, true, false));
    let q2 = ppu.core.tilemap_entry(&ppu.ram, 0, 0, 32).unwrap();
    assert_eq!((q2.tile, q2.hflip, q2.vflip), (0x033, false, true));
    let q3 = ppu.core.tilemap_entry(&ppu.ram, 0, 32, 32).unwrap();
    assert_eq!(
        (q3.tile, q3.palette, q3.priority, q3.hflip, q3.vflip),
        (0x044, 1, true, true, true)
    );
    assert_eq!(ppu.core.tilemap_entry(&ppu.ram, 0, 64, 0), None);

    // Mode 5 uses 16x8 tiles when large_tiles=false and 16x16 when large_tiles=true.
    write_reg(&mut ppu, 0x2105, 0x05);
    let m5_small = ppu.core.tilemap_geometry(ppu.raster, 0).unwrap();
    assert_eq!((m5_small.tile_width, m5_small.tile_height), (16, 8));
    write_reg(&mut ppu, 0x2105, 0x15);
    let m5_large = ppu.core.tilemap_geometry(ppu.raster, 0).unwrap();
    assert_eq!((m5_large.tile_width, m5_large.tile_height), (16, 16));

    // Mode 7 128x128 tilemap + EXTBG.
    write_reg(&mut ppu, 0x2105, 0x07);
    write_reg(&mut ppu, 0x2133, 0x40); // EXTBG
    ppu.ram.write_vram_low((5_u16 << 7) | 0x0c, 0xab);
    assert_eq!(ppu.core.mode7_tilemap_entry(&ppu.ram, 12, 5), Some(0xab));
    assert_eq!(ppu.core.mode7_tilemap_entry(&ppu.ram, 128, 0), None);
    let m7_bg1 = ppu.core.tilemap_geometry(ppu.raster, 0).unwrap();
    let m7_bg2 = ppu.core.tilemap_geometry(ppu.raster, 1).unwrap();
    assert_eq!(
        (m7_bg1.tiles_x, m7_bg1.tiles_y, m7_bg1.pixel_width),
        (128, 128, 1024)
    );
    assert_eq!(m7_bg2.format, BgTileFormat::Mode7ExtBg);
}

#[test]
#[allow(clippy::too_many_lines)]
fn viewer_tile_decoding_2_4_8bpp_mode7_and_16x16_flips() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_2bpp_tile(&mut ppu, 0x0000, 1, 3);
    fill_solid_4bpp_tile(&mut ppu, 0x1000, 2, 11);
    fill_solid_8bpp_tile(&mut ppu, 0x2000, 3, 0xa5);
    // Distinct Mode 7 tile 4: pixel (x, y) = y * 8 + x + 1.
    for row in 0..8_u16 {
        for col in 0..8_u16 {
            let val = (row * 8 + col + 1).to_le_bytes()[0];
            ppu.ram.write_vram_high(4 * 64 + row * 8 + col, val);
        }
    }

    let t2 = decode_tile_2bpp(ppu.ram.vram(), 0x0000, 1);
    let t4 = decode_tile_4bpp(ppu.ram.vram(), 0x1000, 2);
    let t8 = decode_tile_8bpp(ppu.ram.vram(), 0x2000, 3);
    let tm7 = decode_mode7_tile(ppu.ram.vram(), 4);
    for row in 0..8_u8 {
        for col in 0..8_u8 {
            assert_eq!(
                decode_tile_pixel(ppu.ram.vram(), 0x0000, 1, TileBpp::Bpp2, col, row),
                t2[usize::from(row)][usize::from(col)]
            );
            assert_eq!(
                decode_tile_pixel(ppu.ram.vram(), 0x1000, 2, TileBpp::Bpp4, col, row),
                t4[usize::from(row)][usize::from(col)]
            );
            assert_eq!(
                decode_tile_pixel(ppu.ram.vram(), 0x2000, 3, TileBpp::Bpp8, col, row),
                t8[usize::from(row)][usize::from(col)]
            );
            assert_eq!(tm7[usize::from(row)][usize::from(col)], row * 8 + col + 1);
        }
    }

    // 16x16 subtile layout (+1 right, +16 down) with hflip and vflip.
    fill_solid_4bpp_tile(&mut ppu, 0x3000, 0x00, 1); // TL
    fill_solid_4bpp_tile(&mut ppu, 0x3000, 0x01, 2); // TR
    fill_solid_4bpp_tile(&mut ppu, 0x3000, 0x10, 3); // BL
    fill_solid_4bpp_tile(&mut ppu, 0x3000, 0x11, 4); // BR
    let entry_flip = TilemapEntry {
        tile: 0,
        palette: 0,
        priority: false,
        hflip: true,
        vflip: true,
    };
    assert_eq!(
        decode_tile_entry_pixel(
            ppu.ram.vram(),
            0x3000,
            entry_flip,
            TileBpp::Bpp4,
            16,
            16,
            0,
            0
        ),
        4
    );
    assert_eq!(
        decode_tile_entry_pixel(
            ppu.ram.vram(),
            0x3000,
            entry_flip,
            TileBpp::Bpp4,
            16,
            16,
            15,
            0
        ),
        3
    );
    assert_eq!(
        decode_tile_entry_pixel(
            ppu.ram.vram(),
            0x3000,
            entry_flip,
            TileBpp::Bpp4,
            16,
            16,
            0,
            15
        ),
        2
    );
    assert_eq!(
        decode_tile_entry_pixel(
            ppu.ram.vram(),
            0x3000,
            entry_flip,
            TileBpp::Bpp4,
            16,
            16,
            15,
            15
        ),
        1
    );

    // BG color resolution: Mode 0 per-BG bank, 8bpp direct color, and Mode 7 EXTBG.
    ppu.ram.write_cgram_word(32 + 4 + 2, 0x03e0); // Mode 0 BG2 pal 1 color 2
    ppu.ram.write_cgram_word(0x25, 0x7c00);
    assert_eq!(
        bg_pixel_bgr555(ppu.ram.cgram(), 0, 1, false, 1, 2),
        Some(0x03e0)
    );
    assert_eq!(bg_pixel_bgr555(ppu.ram.cgram(), 0, 1, false, 1, 0), None);
    assert_eq!(
        bg_pixel_bgr555(ppu.ram.cgram(), 3, 0, true, 5, 0x49),
        Some(direct_color_bgr555(0x49, 5))
    );
    assert_eq!(
        bg_pixel_bgr555(ppu.ram.cgram(), 7, 1, false, 0, 0x80 | 0x25),
        Some(0x7c00)
    );
    assert_eq!(bg_pixel_bgr555(ppu.ram.cgram(), 7, 1, false, 0, 0x80), None);
}

#[test]
fn viewer_mode7_and_window_inspectors() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    write_reg(&mut ppu, 0x2105, 0x07);
    write_reg(&mut ppu, 0x211a, 0xc3); // Tile 0 fill + H/V flip
    write_m7_pair(&mut ppu, 0x211b, 0x0200); // M7A = +512
    write_m7_pair(&mut ppu, 0x211c, -0x0300); // M7B = -768 (high byte = -3)
    write_m7_pair(&mut ppu, 0x211d, 0x0080); // M7C = +128
    write_m7_pair(&mut ppu, 0x211e, 0x0100); // M7D = +256
    write_m7_pair(&mut ppu, 0x211f, 128);
    write_m7_pair(&mut ppu, 0x2120, -64);
    write_m7_pair(&mut ppu, 0x210d, 12);
    write_m7_pair(&mut ppu, 0x210e, -8);
    write_reg(&mut ppu, 0x2133, 0x40); // EXTBG

    let m7 = ppu.core.mode7_view(ppu.raster);
    assert_eq!((m7.m7a, m7.m7b, m7.m7c, m7.m7d), (512, -768, 128, 256));
    assert_eq!((m7.m7x, m7.m7y, m7.hofs, m7.vofs), (128, -64, 12, -8));
    assert_eq!(
        (m7.hflip, m7.vflip, m7.screen_over, m7.extbg),
        (true, true, 3, true)
    );
    assert_eq!(m7.product, 512 * -3);

    // Windows: W1=[10, 40], W2=[30, 60]; BG1=OR, BG2=AND, BG3=XOR, BG4=XNOR.
    write_reg(&mut ppu, 0x2126, 10);
    write_reg(&mut ppu, 0x2127, 40);
    write_reg(&mut ppu, 0x2128, 30);
    write_reg(&mut ppu, 0x2129, 60);
    write_reg(&mut ppu, 0x2123, 0xaa); // BG1 & BG2: W1+W2 enable, uninverted
    write_reg(&mut ppu, 0x2124, 0xaa); // BG3 & BG4: W1+W2 enable, uninverted
    write_reg(&mut ppu, 0x2125, 0x23); // OBJ: W1 inv+en; Color: W1 en
    write_reg(&mut ppu, 0x212a, 0xe4); // BG1=00(OR), BG2=01(AND), BG3=10(XOR), BG4=11(XNOR)
    write_reg(&mut ppu, 0x212e, 0x15); // TMW: BG1, BG3, OBJ
    write_reg(&mut ppu, 0x212f, 0x0a); // TSW: BG2, BG4
    write_reg(&mut ppu, 0x2130, 0x93); // clip=2 (inside), prevent=1 (outside), subscreen+direct
    write_reg(&mut ppu, 0x2131, 0xc3); // subtract + half + BG1/BG2
    write_reg(&mut ppu, 0x2132, 0x20 | 0x0a); // R=10
    write_reg(&mut ppu, 0x2132, 0x40 | 0x14); // G=20
    write_reg(&mut ppu, 0x2132, 0x80 | 0x1e); // B=30

    let win = ppu.core.window_view();
    assert_eq!((win.wh0, win.wh1, win.wh2, win.wh3), (10, 40, 30, 60));
    assert_eq!(win.bg[0].logic, WindowLogic::Or);
    assert_eq!(win.bg[1].logic, WindowLogic::And);
    assert_eq!(win.bg[2].logic, WindowLogic::Xor);
    assert_eq!(win.bg[3].logic, WindowLogic::Xnor);
    assert!(win.bg[0].main_mask && !win.bg[0].sub_mask);
    assert!(!win.bg[1].main_mask && win.bg[1].sub_mask);
    assert!(win.obj.w1_enable && win.obj.w1_invert && win.obj.main_mask);
    assert_eq!(
        (
            win.clip_to_black,
            win.prevent_math,
            win.add_subscreen,
            win.direct_color,
            win.subtract,
            win.half_color,
            win.math_layers,
            win.fixed_color_r,
            win.fixed_color_g,
            win.fixed_color_b
        ),
        (2, 1, true, true, true, true, 0x03, 10, 20, 30)
    );
    // At x=35 (inside both W1 and W2): OR=true, AND=true, XOR=false, XNOR=true.
    assert!(ppu.core.window_eval(0, 35));
    assert!(ppu.core.window_eval(1, 35));
    assert!(!ppu.core.window_eval(2, 35));
    assert!(ppu.core.window_eval(3, 35));
    // At x=20 (inside W1 only): OR=true, AND=false, XOR=true, XNOR=false.
    assert!(ppu.core.window_eval(0, 20));
    assert!(!ppu.core.window_eval(1, 20));
    assert!(ppu.core.window_eval(2, 20));
    assert!(!ppu.core.window_eval(3, 20));
}

#[test]
fn viewer_presentation_layer_mask_hides_layers_without_mutating_ppu() {
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    // Mode 0: BG1 tile 1 (color 1 -> red), BG2 tile 1 (color 1 -> green), OBJ 0 (color 1 -> blue), backdrop white.
    fill_solid_2bpp_tile(&mut ppu, 0x1000, 1, 1);
    fill_solid_4bpp_tile(&mut ppu, 0x2000, 1, 1);
    write_vram_word(&mut ppu, 0x0000, 0x0001); // BG1 map at $0000
    write_vram_word(&mut ppu, 0x0400, 0x0001); // BG2 map at $0400
    ppu.ram.write_cgram_word(0, 0x7fff); // Backdrop white
    ppu.ram.write_cgram_word(1, 0x001f); // BG1 red
    ppu.ram.write_cgram_word(33, 0x03e0); // BG2 green (Mode 0 bank 1)
    ppu.ram.write_cgram_word(0x81, 0x7c00); // OBJ pal 0 color 1 blue
    set_oam_sprite(&mut ppu, 0, 0, 0, 1, 0x30, false); // Priority 3, Y=0 -> visible on line 1

    write_reg(&mut ppu, 0x2101, 0x01); // OBJ char base $2000, 8x8/16x16
    write_reg(&mut ppu, 0x2105, 0x00); // Mode 0
    write_reg(&mut ppu, 0x2107, 0x00); // BG1 map $0000
    write_reg(&mut ppu, 0x2108, 0x04); // BG2 map $0400
    write_reg(&mut ppu, 0x210b, 0x11); // BG1/BG2 char base $1000
    write_reg(&mut ppu, 0x212c, 0x13); // Main: BG1, BG2, OBJ
    write_reg(&mut ppu, 0x2100, 0x0f); // Brightness 15

    let before_core = ppu.core;
    let mut row = [[0u8; 3]; SNES_PRESENT_WIDTH];

    render_presentation_line_rgb8(&ppu.core, ppu.raster, &ppu.ram, 1, LayerMask::ALL, &mut row);
    assert_eq!(row[0], [0, 0, 255]); // OBJ wins at priority 3

    let hide_obj = LayerMask::ALL.with_layer(LayerMask::OBJ, false, false);
    render_presentation_line_rgb8(&ppu.core, ppu.raster, &ppu.ram, 1, hide_obj, &mut row);
    assert_eq!(row[0], [255, 0, 0]); // BG1 wins when OBJ hidden

    let hide_obj_bg1 = hide_obj.with_layer(LayerMask::BG1, false, false);
    render_presentation_line_rgb8(&ppu.core, ppu.raster, &ppu.ram, 1, hide_obj_bg1, &mut row);
    assert_eq!(row[0], [0, 255, 0]); // BG2 wins when OBJ+BG1 hidden

    render_presentation_line_rgb8(
        &ppu.core,
        ppu.raster,
        &ppu.ram,
        1,
        LayerMask::NONE,
        &mut row,
    );
    assert_eq!(row[0], [255, 255, 255]); // Backdrop when all hidden

    // Presentation-only layer mask never mutates PpuCore (including cgram_internal_addr).
    assert_eq!(ppu.core, before_core);
}

#[test]
fn viewer_oam_eval_range_over_and_time_over() {
    // 1. 33 8x8 sprites on Y=0 -> range_overflow=true, count=32, time_overflow=false.
    let mut ppu = Ppu::new(PpuProfile::ntsc_baseline());
    write_reg(&mut ppu, 0x2101, 0x00); // 8x8 / 16x16
    for i in 0..33_u8 {
        set_oam_sprite(&mut ppu, i, i16::from(i) * 4, 0, i, 0x30, false);
    }
    write_reg(&mut ppu, 0x2100, 0x0f);
    ppu.advance_catch_up_to(1364, &mut ());
    let eval = ppu.core.evaluated_sprites();
    assert_eq!(eval.count, 32);
    assert!(eval.range_overflow);
    assert!(!eval.time_overflow);
    assert_eq!(eval.fetched_tiles, 32);

    // 2. Five 64x64 sprites on Y=0 (40 tiles) -> time_overflow=true, fetched_tiles=34, range_overflow=false.
    let mut ppu2 = Ppu::new(PpuProfile::ntsc_baseline());
    write_reg(&mut ppu2, 0x2101, 0x40); // 8x8 / 64x64
    for i in 0..128_u8 {
        set_oam_sprite(&mut ppu2, i, 0, 192, 0, 0, false);
    }
    for i in 0..5_u8 {
        set_oam_sprite(&mut ppu2, i, i16::from(i) * 32, 0, i, 0x30, true);
    }
    write_reg(&mut ppu2, 0x2100, 0x0f);
    ppu2.advance_catch_up_to(1364, &mut ());
    let eval2 = ppu2.core.evaluated_sprites();
    assert_eq!(eval2.count, 5);
    assert!(!eval2.range_overflow);
    assert!(eval2.time_overflow);
    assert_eq!(eval2.fetched_tiles, 34);
}

fn line_rgb8(log: &PixelLog, v: u16, line_start: u64) -> [[u8; 3]; SNES_PRESENT_WIDTH] {
    let mut row = [[0u8; 3]; SNES_PRESENT_WIDTH];
    for (master, period, code) in log.line_samples(v) {
        let start_clock = u32::try_from(master - line_start).unwrap();
        expand_span_to_row_512(&mut row, start_clock, period, &[code]);
    }
    row
}

#[test]
fn viewer_presentation_mode2_opt_and_layer_mask_match_ppu() {
    let mut m2 = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_4bpp_tile(&mut m2, 0x2000, 1, 1); // Red
    fill_solid_4bpp_tile(&mut m2, 0x2000, 2, 2); // Green
    fill_solid_4bpp_tile(&mut m2, 0x2000, 3, 3); // Blue
    fill_solid_4bpp_tile(&mut m2, 0x2000, 4, 4); // Yellow
    fill_solid_4bpp_tile(&mut m2, 0x2000, 5, 5); // Cyan
    m2.ram.write_cgram_word(0, 0x7c1f); // Backdrop magenta
    m2.ram.write_cgram_word(1, 0x001f); // Red
    m2.ram.write_cgram_word(2, 0x03e0); // Green
    m2.ram.write_cgram_word(3, 0x7c00); // Blue
    m2.ram.write_cgram_word(4, 0x03ff); // Yellow
    m2.ram.write_cgram_word(5, 0x7fe0); // Cyan

    for col in 0..4_u16 {
        write_vram_word(&mut m2, col, 1);
    }
    write_vram_word(&mut m2, 0x0005, 2); // Group 1 H OPT target: col 1 + 4 = 5
    write_vram_word(&mut m2, 0x0042, 3); // Group 2 V OPT target: row 2, col 2
    for col in 0..4_u16 {
        write_vram_word(&mut m2, 0x0400 + col, 4);
    }
    write_vram_word(&mut m2, 0x0404, 5); // BG2 group 2 H OPT target: col 2 + 2 = 4

    // BG3 OPT table at $0800:
    // opt_group 0 (for group 1): BG1 H offset = +32 ($2020), V disabled.
    // opt_group 1 (for group 2): BG2 H offset = +16 ($4010), BG1 V offset = 15 -> row 2 ($200F).
    write_vram_word(&mut m2, 0x0800, 0x2020);
    write_vram_word(&mut m2, 0x0820, 0x0000);
    write_vram_word(&mut m2, 0x0801, 0x4010);
    write_vram_word(&mut m2, 0x0821, 0x200f);

    write_reg(&mut m2, 0x2105, 0x02); // Mode 2
    write_reg(&mut m2, 0x2107, 0x00); // BG1 map $0000
    write_reg(&mut m2, 0x2108, 0x04); // BG2 map $0400
    write_reg(&mut m2, 0x2109, 0x08); // BG3 OPT map $0800
    write_reg(&mut m2, 0x210b, 0x22); // BG1/BG2 char base $2000
    write_reg(&mut m2, 0x210d, 0x03); // BG1 HOFS = 3
    write_reg(&mut m2, 0x210d, 0x00);
    write_reg(&mut m2, 0x210e, 0xff); // BG1 VOFS = -1
    write_reg(&mut m2, 0x210e, 0x03);
    write_reg(&mut m2, 0x210f, 0x05); // BG2 HOFS = 5
    write_reg(&mut m2, 0x210f, 0x00);
    write_reg(&mut m2, 0x2110, 0xff); // BG2 VOFS = -1
    write_reg(&mut m2, 0x2110, 0x03);
    write_reg(&mut m2, 0x212c, 0x03); // BG1 + BG2 main
    write_reg(&mut m2, 0x2100, 0x0f);

    let mut log = PixelLog::default();
    m2.advance_catch_up_to(1364 * 2, &mut log);
    let expected = line_rgb8(&log, 1, 1364);

    let mut actual = [[0u8; 3]; SNES_PRESENT_WIDTH];
    render_presentation_line_rgb8(&m2.core, m2.raster, &m2.ram, 1, LayerMask::ALL, &mut actual);
    assert_eq!(actual, expected);
    // Group 0 (x=0..4) normal red, group 1 (x=5..12) H-OPT green, group 2 (x=13..20) V-OPT blue.
    assert_eq!(actual[0], [255, 0, 0]);
    assert_eq!(actual[10], [0, 255, 0]);
    assert_eq!(actual[26], [0, 0, 255]);

    // Hide BG1 -> BG2 revealed, including BG2's own H-OPT shift on group 2 (x=11..18 -> half 22..37).
    let hide_bg1 = LayerMask::ALL.with_layer(LayerMask::BG1, false, false);
    render_presentation_line_rgb8(&m2.core, m2.raster, &m2.ram, 1, hide_bg1, &mut actual);
    assert_eq!(actual[0], [255, 255, 0]); // Yellow
    assert_eq!(actual[22], [0, 255, 255]); // Cyan

    let hide_both = hide_bg1.with_layer(LayerMask::BG2, false, false);
    render_presentation_line_rgb8(&m2.core, m2.raster, &m2.ram, 1, hide_both, &mut actual);
    assert!(actual.iter().all(|&px| px == [255, 0, 255]));
}

#[test]
fn viewer_presentation_mode4_single_word_opt_matches_ppu() {
    let mut m4 = Ppu::new(PpuProfile::ntsc_baseline());
    fill_solid_8bpp_tile(&mut m4, 0x2000, 1, 1);
    fill_solid_8bpp_tile(&mut m4, 0x2000, 2, 2);
    fill_solid_8bpp_tile(&mut m4, 0x2000, 3, 3);
    m4.ram.write_cgram_word(0, 0x7c1f);
    m4.ram.write_cgram_word(1, 0x001f);
    m4.ram.write_cgram_word(2, 0x03e0);
    m4.ram.write_cgram_word(3, 0x7c00);
    write_vram_word(&mut m4, 0x0000, 1);
    write_vram_word(&mut m4, 0x0003, 2); // H OPT target for group 1 (col 1 + 2 = 3)
    write_vram_word(&mut m4, 0x0022, 3); // V OPT target for group 2 (row 1, col 2)
    // Mode 4 single-word OPT: bit 15 = 0 -> H, bit 15 = 1 -> V.
    write_vram_word(&mut m4, 0x0800, 0x2010);
    write_vram_word(&mut m4, 0x0801, 0xa007);

    write_reg(&mut m4, 0x2105, 0x04); // Mode 4
    write_reg(&mut m4, 0x2107, 0x00);
    write_reg(&mut m4, 0x2109, 0x08);
    write_reg(&mut m4, 0x210b, 0x02);
    write_reg(&mut m4, 0x210d, 0x03); // BG1 HOFS = 3
    write_reg(&mut m4, 0x210d, 0x00);
    write_reg(&mut m4, 0x210e, 0xff); // BG1 VOFS = -1
    write_reg(&mut m4, 0x210e, 0x03);
    write_reg(&mut m4, 0x212c, 0x01);
    write_reg(&mut m4, 0x2100, 0x0f);

    let mut log = PixelLog::default();
    m4.advance_catch_up_to(1364 * 2, &mut log);
    let expected = line_rgb8(&log, 1, 1364);

    let mut actual = [[0u8; 3]; SNES_PRESENT_WIDTH];
    render_presentation_line_rgb8(&m4.core, m4.raster, &m4.ram, 1, LayerMask::ALL, &mut actual);
    assert_eq!(actual, expected);
    assert_eq!(actual[0], [255, 0, 0]);
    assert_eq!(actual[10], [0, 255, 0]);
    assert_eq!(actual[26], [0, 0, 255]);

    let hide_bg1 = LayerMask::ALL.with_layer(LayerMask::BG1, false, false);
    render_presentation_line_rgb8(&m4.core, m4.raster, &m4.ram, 1, hide_bg1, &mut actual);
    assert!(actual.iter().all(|&px| px == [255, 0, 255]));
}

#[test]
#[allow(clippy::too_many_lines)]
fn viewer_presentation_modes_5_6_hires_scroll_phase_and_opt_match_ppu() {
    // 1. Mode 5 hires: BG1 (4bpp) + BG2 (2bpp) with non-zero fine scroll phases (HOFS 3 and 5).
    let mut m5 = Ppu::new(PpuProfile::ntsc_baseline());
    for row in 0..8_u16 {
        let p0 = if row & 1 == 0 { 0xaa } else { 0x55 };
        let p1 = if row & 1 == 0 { 0x55 } else { 0xaa };
        write_vram_word(&mut m5, 0x2000 + row, u16::from_le_bytes([p0, p1]));
        write_vram_word(&mut m5, 0x2008 + row, 0x0000);
        write_vram_word(&mut m5, 0x3000 + row, u16::from_le_bytes([p0, p1]));
    }
    fill_solid_4bpp_tile(&mut m5, 0x2000, 1, 3); // BG1 right half green
    fill_solid_2bpp_tile(&mut m5, 0x3000, 1, 3); // BG2 right half white
    m5.ram.write_cgram_word(0, 0x0007); // Backdrop
    m5.ram.write_cgram_word(1, 0x001f); // Red
    m5.ram.write_cgram_word(2, 0x7c00); // Blue
    m5.ram.write_cgram_word(3, 0x03e0); // Green
    m5.ram.write_cgram_word(5, 0x03ff); // BG2 pal 1 color 1 yellow
    m5.ram.write_cgram_word(6, 0x7fe0); // BG2 pal 1 color 2 cyan
    m5.ram.write_cgram_word(7, 0x7fff); // BG2 pal 1 color 3 white
    write_vram_word(&mut m5, 0x0000, 0x0000);
    write_vram_word(&mut m5, 0x0001, 0x4000); // H-flip
    write_vram_word(&mut m5, 0x0400, 1 << 10); // BG2 pal 1
    write_vram_word(&mut m5, 0x0401, (1 << 10) | 0x4000);

    write_reg(&mut m5, 0x2105, 0x05); // Mode 5
    write_reg(&mut m5, 0x2107, 0x00); // BG1 map $0000
    write_reg(&mut m5, 0x2108, 0x04); // BG2 map $0400
    write_reg(&mut m5, 0x210b, 0x32); // BG1 char $2000, BG2 char $3000
    write_reg(&mut m5, 0x210d, 0x03); // BG1 HOFS = 3
    write_reg(&mut m5, 0x210d, 0x00);
    write_reg(&mut m5, 0x210e, 0xff); // BG1 VOFS = -1
    write_reg(&mut m5, 0x210e, 0x03);
    write_reg(&mut m5, 0x210f, 0x05); // BG2 HOFS = 5
    write_reg(&mut m5, 0x210f, 0x00);
    write_reg(&mut m5, 0x2110, 0xff); // BG2 VOFS = -1
    write_reg(&mut m5, 0x2110, 0x03);
    write_reg(&mut m5, 0x212c, 0x03); // BG1 + BG2 main
    write_reg(&mut m5, 0x212d, 0x03); // BG1 + BG2 sub
    write_reg(&mut m5, 0x2100, 0x0f);

    let mut m5_bg2 = clone_ppu(&m5);
    write_reg(&mut m5_bg2, 0x212c, 0x02);
    write_reg(&mut m5_bg2, 0x212d, 0x02);

    let mut log5 = PixelLog::default();
    m5.advance_catch_up_to(1364 * 2, &mut log5);
    let expected5 = line_rgb8(&log5, 1, 1364);
    let mut actual5 = [[0u8; 3]; SNES_PRESENT_WIDTH];
    render_presentation_line_rgb8(
        &m5.core,
        m5.raster,
        &m5.ram,
        1,
        LayerMask::ALL,
        &mut actual5,
    );
    assert_eq!(actual5, expected5);

    let mut log5_bg2 = PixelLog::default();
    m5_bg2.advance_catch_up_to(1364 * 2, &mut log5_bg2);
    let expected5_bg2 = line_rgb8(&log5_bg2, 1, 1364);
    let hide_bg1 = LayerMask::ALL.with_layer(LayerMask::BG1, false, false);
    render_presentation_line_rgb8(&m5.core, m5.raster, &m5.ram, 1, hide_bg1, &mut actual5);
    assert_eq!(actual5, expected5_bg2);

    // 2. Mode 6 hires + H/V OPT + non-zero fine scroll (BG1 HOFS = 5, BG2 ignored).
    let mut m6 = Ppu::new(PpuProfile::ntsc_baseline());
    // Tile 0: alternating red/blue on left half so scroll phase is exercised; tile 1: red.
    for row in 0..8_u16 {
        write_vram_word(&mut m6, 0x2000 + row, u16::from_le_bytes([0xaa, 0x55]));
        write_vram_word(&mut m6, 0x2008 + row, 0x0000);
    }
    fill_solid_4bpp_tile(&mut m6, 0x2000, 1, 1); // Red
    fill_solid_4bpp_tile(&mut m6, 0x2000, 2, 3); // Green
    fill_solid_4bpp_tile(&mut m6, 0x2000, 3, 3);
    fill_solid_4bpp_tile(&mut m6, 0x2000, 4, 2); // Blue
    fill_solid_4bpp_tile(&mut m6, 0x2000, 5, 2);
    m6.ram.write_cgram_word(0, 0x7c1f); // Backdrop magenta
    m6.ram.write_cgram_word(1, 0x001f); // Red
    m6.ram.write_cgram_word(2, 0x7c00); // Blue
    m6.ram.write_cgram_word(3, 0x03e0); // Green
    write_vram_word(&mut m6, 0x0000, 0);
    write_vram_word(&mut m6, 0x0001, 0);
    write_vram_word(&mut m6, 0x0002, 2); // Map col 2 = Green
    write_vram_word(&mut m6, 0x0042, 4); // Map row 2, col 2 = Blue
    // opt_group 0 (group 1): H OPT 0x2010 -> ((16 + 16) >> 1) = 16 -> col 2 (Green).
    // opt_group 1 (group 2): V OPT 0x200f -> 1 + 15 = 16 -> row 2 (Blue).
    write_vram_word(&mut m6, 0x0800, 0x2010);
    write_vram_word(&mut m6, 0x0821, 0x200f);

    write_reg(&mut m6, 0x2105, 0x06); // Mode 6
    write_reg(&mut m6, 0x2107, 0x00);
    write_reg(&mut m6, 0x2109, 0x08);
    write_reg(&mut m6, 0x210b, 0x02);
    write_reg(&mut m6, 0x210d, 0x05); // BG1 HOFS = 5
    write_reg(&mut m6, 0x210d, 0x00);
    write_reg(&mut m6, 0x210e, 0xff); // BG1 VOFS = -1
    write_reg(&mut m6, 0x210e, 0x03);
    write_reg(&mut m6, 0x212c, 0x03); // Enable BG1 + BG2 (BG2 ignored in Mode 6)
    write_reg(&mut m6, 0x212d, 0x03);
    write_reg(&mut m6, 0x2100, 0x0f);

    let mut log6 = PixelLog::default();
    m6.advance_catch_up_to(1364 * 2, &mut log6);
    let expected6 = line_rgb8(&log6, 1, 1364);
    let mut actual6 = [[0u8; 3]; SNES_PRESENT_WIDTH];
    render_presentation_line_rgb8(
        &m6.core,
        m6.raster,
        &m6.ram,
        1,
        LayerMask::ALL,
        &mut actual6,
    );
    assert_eq!(actual6, expected6);

    // Group 1 (x=3..10, half 6..21) -> Green; group 2 (x=11..18, half 22..37) -> Blue.
    assert_eq!(actual6[6], [0, 255, 0]);
    assert_eq!(actual6[22], [0, 0, 255]);

    render_presentation_line_rgb8(&m6.core, m6.raster, &m6.ram, 1, hide_bg1, &mut actual6);
    assert!(
        actual6
            .chunks_exact(2)
            .all(|pair| pair[0] == [0, 0, 0] && pair[1] == [255, 0, 255])
    );
}
