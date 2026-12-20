// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::vec::Vec;
use top_bus::av::{FrameSink, PixelCode, Span};
use top_state::{Pod, Put, StateError, Stateful};

use crate::{
    GB_PIXEL_BLANK, GbPpu, LCDC_BG_ENABLE, LCDC_ENABLE, LCDC_OBJ_ENABLE, LCDC_OBJ_TALL,
    LCDC_TILE_UNSIGNED, LCDC_WIN_ENABLE, LCDC_WIN_MAP, OamCorruptionKind, PpuModel,
    STAT_HBLANK_INT, STAT_LYC_INT, STAT_OAM_INT, SlicePpuBus, dmg_shade_pixel, oam,
};

#[derive(Default)]
struct CaptureSink {
    pixels: Vec<(u16, u64, PixelCode)>,
}

impl FrameSink for CaptureSink {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for (i, &code) in codes.iter().enumerate() {
            let start = span.start + u64::try_from(i).unwrap_or(0) * u64::from(span.period);
            self.pixels.push((span.raster, start, code));
        }
    }
}

struct VecBuf(Vec<u8>);

impl Put for VecBuf {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn run_dots(ppu: &mut GbPpu, vram: &[u8], oam_mem: &[u8], count: usize) -> CaptureSink {
    let bus = SlicePpuBus { vram, oam: oam_mem };
    let mut sink = CaptureSink::default();
    for _ in 0..count {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
        let _ = ppu.flush_irqs();
    }
    sink
}

/// Start a fresh DMG PPU at visible line 1, dot 0 (steady state, not first startup line).
fn steady_dmg_line1(lcdc: u8) -> GbPpu {
    GbPpu::handover(
        PpuModel::DmgB,
        lcdc,
        0x00,
        1,
        0,
        0x00,
        0xe4, // identity shade mapping: 0->0, 1->1, 2->2, 3->3
        [0xe4, 0x1b],
    )
}

fn fill_solid_tile(vram: &mut [u8], tile_index: usize, color: u8) {
    let lo = if (color & 1) != 0 { 0xff } else { 0x00 };
    let hi = if (color & 2) != 0 { 0xff } else { 0x00 };
    let base = tile_index * 16;
    for row in 0..8 {
        vram[base + row * 2] = lo;
        vram[base + row * 2 + 1] = hi;
    }
}

fn put_oam_sprite(oam_mem: &mut [u8], idx: usize, y: u8, x: u8, tile: u8, flags: u8) {
    let base = idx * 4;
    oam_mem[base] = y;
    oam_mem[base + 1] = x;
    oam_mem[base + 2] = tile;
    oam_mem[base + 3] = flags;
}

// ===========================================================================
// 1. Exact Mode-3 Length Table: SCX, Window, Sprites, X=0, X=167, Same-X
// ===========================================================================

#[test]
fn mode3_length_exact_for_all_scx_fine_values() {
    let vram = [0u8; 0x2000];
    let oam_mem = [0u8; 160];
    for scx in 0u8..16 {
        let mut ppu = steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE);
        ppu.write_scx(scx);
        let sink = run_dots(&mut ppu, &vram, &oam_mem, 456);
        let expected = 172 + u16::from(scx & 7);
        let got = ppu.last_mode3_length();
        assert_eq!(got, expected, "SCX={scx}: expected {expected}, got {got}");
        assert_eq!(sink.pixels.len(), 160);
    }
}

#[test]
fn mode3_length_exact_for_single_sprite_across_all_tile_phases() {
    let vram = [0u8; 0x2000];
    for phase in 0u8..8 {
        let mut oam_mem = [0u8; 160];
        // Line 1: sprite Y=17 covers screen line 1; X = 8 + phase lands at tile pixel `phase`.
        put_oam_sprite(&mut oam_mem, 0, 17, 8 + phase, 0, 0);
        let mut ppu =
            steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
        let _ = run_dots(&mut ppu, &vram, &oam_mem, 456);
        let expected = 172 + 6 + u16::from(5_u8.saturating_sub(phase));
        let got = ppu.last_mode3_length();
        assert_eq!(
            got, expected,
            "phase={phase}: expected {expected}, got {got}"
        );
    }
}

#[test]
fn mode3_length_x0_x167_x168_same_x_and_ten_sprite_limit() {
    let vram = [0u8; 0x2000];

    // Raw X=0: first takes 11 dots, second same-X takes 6 dots.
    let mut oam_x0 = [0u8; 160];
    put_oam_sprite(&mut oam_x0, 0, 17, 0, 0, 0);
    let mut ppu1 =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    let _ = run_dots(&mut ppu1, &vram, &oam_x0, 456);
    assert_eq!(ppu1.last_mode3_length(), 172 + 11);

    put_oam_sprite(&mut oam_x0, 1, 17, 0, 0, 0);
    let mut ppu2 =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    let _ = run_dots(&mut ppu2, &vram, &oam_x0, 456);
    assert_eq!(ppu2.last_mode3_length(), 172 + 11 + 6);

    // Raw X=167 fetches before pixel 159 (cursor=159 -> phase 7 -> +6 dots).
    let mut oam_167 = [0u8; 160];
    put_oam_sprite(&mut oam_167, 0, 17, 167, 0, 0);
    let mut ppu_167 =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    let _ = run_dots(&mut ppu_167, &vram, &oam_167, 456);
    assert_eq!(ppu_167.last_mode3_length(), 172 + 6);

    // Raw X=168 never fetches (+0 dots), yet still occupies a mode-2 OAM slot!
    let mut oam_168 = [0u8; 160];
    for idx in 0..10 {
        put_oam_sprite(&mut oam_168, idx, 17, 168, 0, 0);
    }
    // 11th sprite at X=8 must be ignored because 10 X=168 sprites filled the line buffer!
    put_oam_sprite(&mut oam_168, 10, 17, 8, 0, 0);
    let mut ppu_168 =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    let _ = run_dots(&mut ppu_168, &vram, &oam_168, 456);
    assert_eq!(ppu_168.oam_line.count, 10);
    assert_eq!(ppu_168.last_mode3_length(), 172);
}

#[test]
fn mode3_dmg_mid_fetch_lcdc1_abort_vs_cgb() {
    let vram = [0u8; 0x2000];
    let mut oam_mem = [0u8; 160];
    put_oam_sprite(&mut oam_mem, 0, 17, 8, 1, 0); // phase 0 -> normally +11 dots

    // Disable LCDC.1 after 2 wait dots into the X=8 sprite fetch on DMG -> aborts cleanly!
    let mut dmg =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    let bus = SlicePpuBus {
        vram: &vram,
        oam: &oam_mem,
    };
    let mut sink = CaptureSink::default();
    // Dot 84 = mode 3 start; dot 97 = cursor 0 (starts X=8 OBJ WaitBg); run to dot 99 then clear LCDC.1.
    for _ in 0..99 {
        let at = dmg.next_dot_at;
        dmg.step_dot(at, &bus, &mut sink);
    }
    let at = dmg.next_dot_at;
    let _ = dmg.write_lcdc(
        LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
        at,
        &mut sink,
    );
    for _ in 99..456 {
        let at = dmg.next_dot_at;
        dmg.step_dot(at, &bus, &mut sink);
    }
    // Aborted mid-WaitBg: total length is strictly less than full 183, and > 172 (elapsed wait charged).
    let len = dmg.last_mode3_length();
    assert!(
        len > 172 && len < 183,
        "expected partial DMG abort stall, got {len}"
    );

    // On CGB-family silicon, clearing LCDC.1 does NOT abort OBJ service (R-PPU §2).
    let mut cgb = GbPpu::handover(
        PpuModel::CgbE,
        LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE,
        0x00,
        1,
        0,
        0x00,
        0xe4,
        [0x00, 0x00],
    );
    let mut cgb_sink = CaptureSink::default();
    for _ in 0..99 {
        let at = cgb.next_dot_at;
        cgb.step_dot(at, &bus, &mut cgb_sink);
    }
    let at_cgb = cgb.next_dot_at;
    let _ = cgb.write_lcdc(
        LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
        at_cgb,
        &mut cgb_sink,
    );
    for _ in 99..456 {
        let at = cgb.next_dot_at;
        cgb.step_dot(at, &bus, &mut cgb_sink);
    }
    assert_eq!(cgb.last_mode3_length(), 183);
}

// ===========================================================================
// 2. Window Trigger, Internal Row Counter, WX=0 and WX=166 Quirks
// ===========================================================================

#[test]
fn window_trigger_timing_wx0_wx166_and_retrigger() {
    let mut vram = [0u8; 0x2000];
    fill_solid_tile(&mut vram, 1, 1);
    fill_solid_tile(&mut vram, 2, 3);
    // BG map ($9800): tile 1; Window map ($9C00): tile 2.
    for cell in &mut vram[0x1800..0x1c00] {
        *cell = 1;
    }
    for cell in &mut vram[0x1c00..0x2000] {
        *cell = 2;
    }
    let oam_mem = [0u8; 160];

    // Stable window at WX=7, WY=1 adds exactly 6 dots (172 -> 178) and outputs shade 3.
    let mut ppu = steady_dmg_line1(
        LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
    );
    ppu.write_wy(1);
    ppu.write_wx(7);
    let sink = run_dots(&mut ppu, &vram, &oam_mem, 456);
    assert_eq!(ppu.last_mode3_length(), 178);
    assert_eq!(ppu.window_line(), 0);
    assert_eq!(sink.pixels.len(), 160);
    assert!(sink.pixels.iter().all(|&(_, _, c)| c == dmg_shade_pixel(3)));

    // WX=0 with SCX=0 triggers at cursor=-7 and costs 178 dots; with SCX=3 charges extra DMG W dot.
    let mut wx0_s0 = steady_dmg_line1(
        LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
    );
    wx0_s0.write_wy(1);
    wx0_s0.write_wx(0);
    let _ = run_dots(&mut wx0_s0, &vram, &oam_mem, 456);
    assert_eq!(wx0_s0.last_mode3_length(), 178);
    assert_eq!(wx0_s0.window_line(), 0);

    let mut wx0_s3 = steady_dmg_line1(
        LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
    );
    wx0_s3.write_wy(1);
    wx0_s3.write_wx(0);
    wx0_s3.write_scx(3);
    let _ = run_dots(&mut wx0_s3, &vram, &oam_mem, 456);
    assert!(wx0_s3.last_mode3_length() > 175);
    assert_eq!(wx0_s3.window_line(), 0);

    // WX=166 triggers at x=159, increments win_line, and arms next line window on DMG.
    let mut wx166 = steady_dmg_line1(
        LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
    );
    wx166.write_wy(1);
    wx166.write_wx(166);
    let _ = run_dots(&mut wx166, &vram, &oam_mem, 456);
    assert_eq!(wx166.window_line(), 0);
    assert_eq!(wx166.last_mode3_length(), 178);
    let sink2 = run_dots(&mut wx166, &vram, &oam_mem, 456);
    assert_eq!(wx166.window_line(), 1);
    assert!(
        sink2
            .pixels
            .iter()
            .any(|&(_, _, c)| c == dmg_shade_pixel(3))
    );

    // WX=167 never triggers and leaves win_line at -1.
    let mut wx167 = steady_dmg_line1(
        LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE,
    );
    wx167.write_wy(1);
    wx167.write_wx(167);
    let _ = run_dots(&mut wx167, &vram, &oam_mem, 456);
    assert_eq!(wx167.window_line(), -1);
    assert_eq!(wx167.last_mode3_length(), 172);
}

// ===========================================================================
// 3. Mid-Mode-3 Live Writes (BGP/LCDC.0 DMG OR-glitch, SCX, SCY, OBJ Priority)
// ===========================================================================

#[test]
fn mid_mode3_bgp_and_lcdc0_dmg_or_glitches_and_priority() {
    let mut vram = [0u8; 0x2000];
    fill_solid_tile(&mut vram, 1, 1); // BG color 1
    fill_solid_tile(&mut vram, 2, 2); // OBJ color 2
    for cell in &mut vram[0x1800..0x1c00] {
        *cell = 1;
    }
    let mut oam_mem = [0u8; 160];
    // Sprite at x=24 (screen x=16), behind BG (flags=$80), OBP1 ($10).
    put_oam_sprite(&mut oam_mem, 0, 17, 24, 2, 0x90);

    let mut ppu =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    ppu.bgp = 0x04; // color 1 -> shade 1
    ppu.obp1 = 0x30; // color 2 -> shade 3
    let bus = SlicePpuBus {
        vram: &vram,
        oam: &oam_mem,
    };
    let mut sink = CaptureSink::default();

    // Advance into Mode 3 until 8 pixels emitted, then change BGP from $04 to $08:
    // DMG transient old|new = $0C -> color 1 briefly maps to shade 3 for 1 dot, then shade 2!
    while sink.pixels.len() < 8 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    ppu.write_bgp(0x08);
    while sink.pixels.len() < 12 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    assert_eq!(sink.pixels[7].2, dmg_shade_pixel(1));
    assert_eq!(sink.pixels[8].2, dmg_shade_pixel(3)); // 1-dot old|new OR glitch!
    assert_eq!(sink.pixels[9].2, dmg_shade_pixel(2)); // steady new BGP!

    // Finish line: behind-BG sprite at x=16 is hidden by BG color 1!
    while ppu.line == 1 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    assert_eq!(sink.pixels[16].2, dmg_shade_pixel(2));

    // With LCDC.0 = 0 (BG forced to color 0 on DMG), the behind-BG sprite becomes visible!
    let mut ppu_nobg = steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE);
    ppu_nobg.bgp = 0x00;
    ppu_nobg.obp1 = 0x30;
    let sink_nobg = run_dots(&mut ppu_nobg, &vram, &oam_mem, 456);
    assert_eq!(sink_nobg.pixels[16].2, dmg_shade_pixel(3));
}

#[test]
fn tall_8x16_sprite_vertical_flip_and_x_priority() {
    let mut vram = [0u8; 0x2000];
    fill_solid_tile(&mut vram, 2, 1); // top half of 8x16 pair (tile 2)
    fill_solid_tile(&mut vram, 3, 3); // bottom half of 8x16 pair (tile 3)
    let mut oam_mem = [0u8; 160];
    // Sprite at line 1 (Y=17, row 0 of 16), Y-flipped ($40) -> reads bottom half (tile 3, shade 3)!
    // Tile index 3 has bit 0 ignored in 8x16 mode (pair 2 & 3).
    put_oam_sprite(&mut oam_mem, 0, 17, 16, 3, 0x40);
    // Second sprite at lower X (X=12) but higher OAM index (1) wins over X=16 on DMG!
    put_oam_sprite(&mut oam_mem, 1, 17, 12, 2, 0x00);

    let mut ppu = steady_dmg_line1(
        LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_TALL | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE,
    );
    let sink = run_dots(&mut ppu, &vram, &oam_mem, 456);
    // Screen x=8..12 is overlap of sprite 1 (X=12, color 1) and sprite 0 (X=16, color 3): X=12 wins!
    assert_eq!(sink.pixels[8].2, dmg_shade_pixel(1));
    // Screen x=12..16 is sprite 0 alone (Y-flipped row 0 -> tile 3, color 3)!
    assert_eq!(sink.pixels[12].2, dmg_shade_pixel(3));
}

// ===========================================================================
// 4. STAT OR-Gate, DMG STAT-Write Bug, Fine LY/144+5, and Line-153 Quirk
// ===========================================================================

#[test]
fn stat_fine_vblank_144_plus_5_and_line_153_quirk() {
    let vram = [0u8; 0x2000];
    let oam_mem = [0u8; 160];
    let bus = SlicePpuBus {
        vram: &vram,
        oam: &oam_mem,
    };
    let mut sink = CaptureSink::default();

    // Start at line 143, dot 455 (last dot before line 144).
    let mut ppu = GbPpu::handover(
        PpuModel::DmgB,
        LCDC_ENABLE | LCDC_BG_ENABLE,
        STAT_OAM_INT, // enable OAM STAT to observe line-144 OAM pulse!
        143,
        455,
        153,
        0xe4,
        [0xff, 0xff],
    );

    // Step dot 455 -> now at line 144, dot 0.
    let at0 = ppu.next_dot_at;
    ppu.step_dot(at0, &bus, &mut sink);
    let _ = ppu.flush_irqs();
    assert_eq!((ppu.line, ppu.dot), (144, 0));

    let mut vblank_at_dot = None;
    let mut oam_stat_at_dot = None;
    for d in 0u16..10 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
        let (vb, st) = ppu.flush_irqs();
        if vb {
            vblank_at_dot = Some(d);
        }
        if st {
            oam_stat_at_dot = Some(d);
        }
        if d < 2 {
            assert_eq!(ppu.read_ly(), 143);
        } else {
            assert_eq!(ppu.read_ly(), 144);
        }
        if d < 5 {
            assert_eq!(ppu.read_stat(false) & 0x03, 0);
        } else {
            assert_eq!(ppu.read_stat(false) & 0x03, 1);
        }
    }
    assert_eq!(vblank_at_dot, Some(5));
    assert_eq!(oam_stat_at_dot, Some(2));

    // Advance to line 153, dot 0 and verify the exact line-153 LY & LYC=153/0 schedule!
    while ppu.line != 153 || ppu.dot != 0 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
        let _ = ppu.flush_irqs();
    }
    ppu.write_lyc(153);
    let _ = ppu.flush_irqs();

    let mut ly_seq = Vec::new();
    let mut lyc153_seq = Vec::new();
    for _ in 0..14 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
        let _ = ppu.flush_irqs();
        ly_seq.push(ppu.read_ly());
        lyc153_seq.push((ppu.read_stat(false) & 0x04) != 0);
    }
    // Dots 0..1: LY=152; dots 2..5: LY=153; dots 6+: LY=0.
    assert_eq!(&ly_seq[0..2], &[152, 152]);
    assert_eq!(&ly_seq[2..6], &[153, 153, 153, 153]);
    assert_eq!(&ly_seq[6..14], &[0, 0, 0, 0, 0, 0, 0, 0]);
    // Comparator compares 153 ONLY on dots 6..7 on DMG normal speed!
    assert!(!lyc153_seq[5]);
    assert!(lyc153_seq[6]);
    assert!(lyc153_seq[7]);
    assert!(!lyc153_seq[8]);
    assert!(!lyc153_seq[12]);
}

#[test]
fn stat_or_gate_blocking_and_dmg_write_bug() {
    let mut ppu = GbPpu::handover(
        PpuModel::DmgB,
        LCDC_ENABLE | LCDC_BG_ENABLE,
        0x00,
        0,
        260, // HBlank (mode 0), LY == LYC == 0
        0,
        0xe4,
        [0xff, 0xff],
    );
    // DMG STAT write of 0x00 still fires STAT IRQ transiently because HBlank/LYC is active!
    ppu.write_stat(0x00);
    let (_, irq_bug) = ppu.flush_irqs();
    assert!(irq_bug);
    assert!(!ppu.stat_wire);

    // Enable HBlank -> wire goes high, fires IRQ.
    ppu.write_stat(STAT_HBLANK_INT);
    let (_, irq_hb) = ppu.flush_irqs();
    assert!(irq_hb);
    assert!(ppu.stat_wire);

    // Enabling LYC=0 while wire is already high MUST be blocked by the OR-gate!
    ppu.write_stat(STAT_HBLANK_INT | STAT_LYC_INT);
    let (_, irq_blocked) = ppu.flush_irqs();
    assert!(!irq_blocked);
    assert!(ppu.stat_wire);
}

// ===========================================================================
// 5. LCD Off/On, First Startup Line (449 dots, mode 3 at 78, mode 0 at 250)
// ===========================================================================

#[test]
fn lcd_off_on_first_line_timing_and_suppressed_first_frame() {
    let mut vram = [0u8; 0x2000];
    fill_solid_tile(&mut vram, 0, 3);
    let mut oam_mem = [0u8; 160];
    // Sprite on line 0 must be skipped on the first startup line (no OAM search)!
    put_oam_sprite(&mut oam_mem, 0, 16, 8, 0, 0);

    let mut ppu = GbPpu::cold(PpuModel::DmgB, 0xff, 0xff);
    let mut sink = CaptureSink::default();
    assert!(!ppu.lcd_enabled());
    assert!(ppu.vram_read_open() && ppu.oam_write_open());

    // Enable LCD at tick 100.
    assert_eq!(
        ppu.write_lcdc(
            LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE,
            100,
            &mut sink
        ),
        Some(true)
    );
    ppu.bgp = 0xe4;
    assert!(ppu.suppressed_first_frame());
    assert!(ppu.first_line_after_enable());
    assert_eq!(ppu.line_dots(), 449); // 1 DMG startup dot + 448 scheduled dots

    let bus = SlicePpuBus {
        vram: &vram,
        oam: &oam_mem,
    };
    let mut mode3_sdot = None;
    let mut mode0_sdot = None;
    for d in 0u16..449 {
        let at = ppu.next_dot_at;
        let prev_mode = ppu.read_stat(false) & 0x03;
        ppu.step_dot(at, &bus, &mut sink);
        let _ = ppu.flush_irqs();
        let cur_mode = ppu.read_stat(false) & 0x03;
        if prev_mode == 0 && cur_mode == 3 {
            mode3_sdot = Some(d.saturating_sub(1));
        }
        if prev_mode == 3 && cur_mode == 0 {
            mode0_sdot = Some(d.saturating_sub(1));
        }
    }
    assert_eq!(mode3_sdot, Some(78));
    assert_eq!(mode0_sdot, Some(250));
    assert_eq!(ppu.last_mode3_length(), 172); // OAM search omitted -> sprite skipped!
    assert_eq!(sink.pixels.len(), 160);
    assert!(sink.pixels.iter().all(|&(_, _, c)| c == GB_PIXEL_BLANK));
    assert!(!ppu.first_line_after_enable());
    assert_eq!((ppu.line, ppu.dot), (1, 0));

    // Finish suppressed frame 0 to line 144 dot 0, then verify frame 1 emits drawn shade 3!
    while ppu.line < 144 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
        let _ = ppu.flush_irqs();
    }
    assert!(sink.pixels.iter().all(|&(_, _, c)| c == GB_PIXEL_BLANK));
    let at_vb = ppu.next_dot_at;
    ppu.step_dot(at_vb, &bus, &mut sink);
    assert!(!ppu.suppressed_first_frame());

    // Advance through VBlank into line 0 of frame 1.
    while ppu.line != 0 || ppu.dot != 0 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
        let _ = ppu.flush_irqs();
    }
    let sink_f1 = run_dots(&mut ppu, &vram, &oam_mem, 456);
    assert_eq!(sink_f1.pixels.len(), 160);
    assert!(
        sink_f1
            .pixels
            .iter()
            .all(|&(_, _, c)| c == dmg_shade_pixel(3))
    );
    assert_eq!(ppu.last_mode3_length(), 183); // Frame 1 line 0 runs OAM search and fetches X=8 sprite!
}

#[test]
fn dmg_access_gates_and_first_released_vram_dot_aliasing() {
    let vram = [0u8; 0x2000];
    let oam_mem = [0u8; 160];
    let bus = SlicePpuBus {
        vram: &vram,
        oam: &oam_mem,
    };
    let mut sink = CaptureSink::default();
    let mut ppu = steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_BG_ENABLE);

    // Dot 0..2: VRAM and OAM open.
    assert!(ppu.vram_read_open() && ppu.oam_read_open() && ppu.oam_write_open());
    for _ in 0..3 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    // Dot 3: DMG closes OAM reads while OAM writes stay open until dot 4.
    assert!(!ppu.oam_read_open());
    assert!(ppu.oam_write_open());
    assert!(ppu.vram_read_open());

    // Advance to dot 80 (final 4 search dots): DMG closes VRAM reads early and reopens OAM writes!
    while ppu.dot < 80 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    assert!(!ppu.vram_read_open());
    assert!(ppu.vram_write_open());
    assert!(!ppu.oam_read_open());
    assert!(ppu.oam_write_open());

    // Advance into Mode 3 (dot 84..256): both VRAM and OAM closed.
    while ppu.dot < 100 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    assert!(!ppu.vram_read_open() && !ppu.vram_write_open());
    assert!(!ppu.oam_read_open() && !ppu.oam_write_open());

    // Advance to Mode 3 completion (dot 256 executes -> dot 257 is next):
    // immediately after dot 256 finishes, DMG first-released VRAM alias is active (tile 0 -> bit 12 clear).
    while ppu.mode3_end_dot == 0 {
        let at = ppu.next_dot_at;
        ppu.step_dot(at, &bus, &mut sink);
    }
    assert!(ppu.vram_read_open() && ppu.oam_read_open());
    assert_eq!(ppu.alias_cpu_vram_read(0x9800), 0x8800);

    // One dot later the release alias clears.
    let at_next = ppu.next_dot_at;
    ppu.step_dot(at_next, &bus, &mut sink);
    assert_eq!(ppu.alias_cpu_vram_read(0x9800), 0x9800);
}

// ===========================================================================
// 6. DMG/MGB OAM Corruption Patterns (Write, Read, Read+Write, Edges)
// ===========================================================================

fn seed_oam() -> [u8; 160] {
    let mut mem = [0u8; 160];
    for row in 0u8..20 {
        for word in 0u16..4 {
            let val = (u16::from(row) << 8) | (word * 0x35 + 0x11) ^ 0x00a5;
            let base = usize::from(row) * 8 + usize::from(word) * 2;
            let [lo, hi] = val.to_le_bytes();
            mem[base] = lo;
            mem[base + 1] = hi;
        }
    }
    mem
}

fn oam_word(mem: &[u8; 160], row: usize, word: usize) -> u16 {
    let base = row * 8 + word * 2;
    u16::from_le_bytes([mem[base], mem[base + 1]])
}

#[test]
fn oam_corruption_write_read_readwrite_and_mgb_distinction() {
    // 1. Interior write corruption on row 5: R[0] = majority(R[0], P[0], P[2]), R[1..3] = P[1..3].
    let mut w_oam = seed_oam();
    let r0 = oam_word(&w_oam, 5, 0);
    let p0 = oam_word(&w_oam, 4, 0);
    let p2 = oam_word(&w_oam, 4, 2);
    let expected_w = (r0 & p0) | (r0 & p2) | (p0 & p2);
    oam::corrupt_write(&mut w_oam, 5);
    assert_eq!(oam_word(&w_oam, 5, 0), expected_w);
    for w in 1..4 {
        assert_eq!(oam_word(&w_oam, 5, w), oam_word(&w_oam, 4, w));
    }

    // 2. Interior read corruption on DMG row 16 mirrors R to row 0 and copies P to Q (14) and T (12).
    let mut r16 = seed_oam();
    oam::corrupt_read(&mut r16, 16, false);
    assert_eq!(&r16[16 * 8..17 * 8], &r16[0..8]);
    assert_eq!(&r16[16 * 8..17 * 8], &r16[14 * 8..15 * 8]);
    assert_eq!(&r16[16 * 8..17 * 8], &r16[12 * 8..13 * 8]);

    // 3. MGB row 8 mirrors R to row 0, whereas DMG row 8 does NOT mirror to row 0!
    let mut dmg_r8 = seed_oam();
    let row0_orig = dmg_r8[0..8].to_vec();
    oam::corrupt_read(&mut dmg_r8, 8, false);
    assert_eq!(&dmg_r8[0..8], row0_orig.as_slice());

    let mut mgb_r8 = seed_oam();
    oam::corrupt_read(&mut mgb_r8, 8, true);
    assert_eq!(&mgb_r8[8 * 8..9 * 8], &mgb_r8[0..8]);

    // 4. Combined read+IDU write pattern runs prepass on rows 4..=18 (modifying Q=row-2)
    //    and skips prepass on row 3 (leaving row 1 untouched).
    let mut rw_mid = seed_oam();
    let row4_before = rw_mid[4 * 8..5 * 8].to_vec();
    oam::corrupt_read_write(&mut rw_mid, 6, false);
    assert_ne!(&rw_mid[4 * 8..5 * 8], row4_before.as_slice());
    assert_eq!(&rw_mid[4 * 8..5 * 8], &rw_mid[5 * 8..6 * 8]);

    let mut rw_early = seed_oam();
    let row1_before = rw_early[8..16].to_vec();
    oam::corrupt_read_write(&mut rw_early, 3, false);
    assert_eq!(&rw_early[8..16], row1_before.as_slice());

    // 5. Unified dispatcher preserves row 0 on interior calls and supports all 3 kinds.
    let mut dispatch = seed_oam();
    let orig = dispatch;
    oam::apply_corruption(&mut dispatch, 0, OamCorruptionKind::Write, false);
    assert_eq!(dispatch, orig);
}

// ===========================================================================
// 7. Mid-Line Savestate (`GBPP` v1) Round-Trip & Corrupted Snapshot Rejection
// ===========================================================================

#[test]
fn midline_savestate_roundtrip_and_corrupted_rejection() {
    let mut vram = [0u8; 0x2000];
    fill_solid_tile(&mut vram, 1, 2);
    for cell in &mut vram[0x1800..0x1c00] {
        *cell = 1;
    }
    let mut oam_mem = [0u8; 160];
    put_oam_sprite(&mut oam_mem, 0, 17, 20, 1, 0);

    let mut live =
        steady_dmg_line1(LCDC_ENABLE | LCDC_TILE_UNSIGNED | LCDC_OBJ_ENABLE | LCDC_BG_ENABLE);
    live.write_scx(5);
    // Run into the middle of Mode 3 (dot 120: active FIFO, mid-line).
    let _ = run_dots(&mut live, &vram, &oam_mem, 120);
    assert!(live.mode3.active);
    assert!(GbPpu::validate(&live, &PpuModel::DmgB).is_ok());

    // Encode Pod scalars and decode into a fresh PPU.
    let mut buf = VecBuf(Vec::new());
    live.put(&mut buf);
    assert_eq!(buf.0.len(), GbPpu::WIRE_LEN);

    let mut restored = GbPpu::cold(PpuModel::DmgB, 0xff, 0xff);
    let mut slice = buf.0.as_slice();
    restored.get(&mut slice).unwrap();
    assert!(slice.is_empty());
    assert!(GbPpu::validate(&restored, &PpuModel::DmgB).is_ok());
    assert_eq!(restored, live);

    // Continue both to end of line and verify byte-identical pixels and final state!
    let s_live = run_dots(&mut live, &vram, &oam_mem, 336);
    let s_rest = run_dots(&mut restored, &vram, &oam_mem, 336);
    assert_eq!(s_live.pixels, s_rest.pixels);
    assert_eq!(live, restored);

    // Reject invalid scalars panic-free!
    let mut bad_line = restored;
    bad_line.line = 154;
    assert_eq!(
        GbPpu::validate(&bad_line, &PpuModel::DmgB),
        Err(StateError::InvalidScalar)
    );

    let mut bad_model = restored;
    assert_eq!(
        GbPpu::validate(&bad_model, &PpuModel::Mgb),
        Err(StateError::InvalidScalar)
    );
    bad_model.mode3.bg_fifo.len = 20;
    assert_eq!(
        GbPpu::validate(&bad_model, &PpuModel::DmgB),
        Err(StateError::InvalidScalar)
    );

    let mut bad_off = GbPpu::cold(PpuModel::DmgB, 0xff, 0xff);
    bad_off.next_dot_at = 4; // invalid when LCD is off!
    assert_eq!(
        GbPpu::validate(&bad_off, &PpuModel::DmgB),
        Err(StateError::InvalidScalar)
    );
}
