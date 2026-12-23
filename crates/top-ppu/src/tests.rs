// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use top_bus::av::{
    Aperture, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId, SourceLine,
    SourceSpan, Span,
};
use top_state::{Pod, Put, StateError};
use top_time::NesTimingProfile;

use crate::{
    ArrayPpuBus, DotClass, DotEvent, ExtraSprites, FLAG_NMI_LOW, FLAG_VBLANK, NESV_MAGIC,
    NESV_VERSION, NesVideoEvidence, NesVideoMetadata, Ppu, PpuBus, PpuRevision, PpuState,
    carrier_phase_at_dot, decode_dot_code, dots_until_next_frame_cut, encode_dot_code,
    encode_pixel_code, nesv_digest, normalize_emphasis, palette_index, write_nesv,
};

struct VecPut(Vec<u8>);

impl Put for VecPut {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct RecordingBus {
    inner: ArrayPpuBus,
    observed: Vec<u16>,
    reads: Vec<u16>,
}

impl RecordingBus {
    fn new() -> Self {
        Self {
            inner: ArrayPpuBus::new(),
            observed: Vec::new(),
            reads: Vec::new(),
        }
    }
}

impl PpuBus for RecordingBus {
    fn observe_addr(&mut self, addr14: u16) {
        self.observed.push(addr14 & 0x3fff);
        self.inner.observe_addr(addr14);
    }

    fn read_vram(&mut self, addr14: u16) -> u8 {
        self.reads.push(addr14 & 0x3fff);
        self.inner.read_vram(addr14)
    }

    fn write_vram(&mut self, addr14: u16, value: u8) {
        self.inner.write_vram(addr14, value);
    }

    fn read_oam(&self, index: u8) -> u8 {
        self.inner.read_oam(index)
    }

    fn write_oam(&mut self, index: u8, value: u8) {
        self.inner.write_oam(index, value);
    }

    fn read_palette(&self, index: usize) -> u8 {
        self.inner.read_palette(index)
    }

    fn write_palette(&mut self, index: usize, value: u8) {
        self.inner.write_palette(index, value);
    }
}

struct DotCapture {
    dots: Vec<(u16, PixelCode)>,
}

impl DotCapture {
    fn new() -> Self {
        Self { dots: Vec::new() }
    }
}

impl FrameSink for DotCapture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        assert!(codes.iter().all(|code| code.0 & 0xf000_0000 == 0));
        for &code in codes {
            self.dots.push((span.raster, code));
        }
    }
}

fn ready_state() -> PpuState {
    let mut state = PpuState::cold();
    state.flags = 0; // Warm-up complete.
    state
}

fn step_dots(
    state: &mut PpuState,
    rev: PpuRevision,
    start_tick: &mut u64,
    count: u32,
    bus: &mut impl PpuBus,
    sink: &mut impl FrameSink,
) -> Option<DotEvent> {
    let mut last = None;
    let step = rev.dot_ticks();
    for _ in 0..count {
        last = Some(Ppu::tick_dot(state, rev, *start_tick, bus, sink));
        *start_tick += step;
    }
    last
}

fn setup_bg_test_bus() -> ArrayPpuBus {
    let mut bus = ArrayPpuBus::new();
    // Place tile 1 at nametable (0, 0) and tile 2 at (1, 0).
    bus.ciram[0] = 1;
    bus.ciram[1] = 2;
    // Attribute byte for top-left 4x4 cell ($23C0): quadrant 0 = palette 2 (bits 1:0 = 0b10).
    bus.ciram[0x03c0] = 0x02;
    // Tile 1 row 0: plane0 = 0b1010_0000, plane1 = 0b1100_0000 -> pixels [3, 2, 1, 0, 0, 0, 0, 0].
    bus.chr[16] = 0b1010_0000;
    bus.chr[24] = 0b1100_0000;
    // Tile 2 row 0: plane0 = 0b1000_0000, plane1 = 0b0000_0000 -> pixel 0 = 1.
    bus.chr[32] = 0b1000_0000;
    bus.chr[40] = 0b0000_0000;
    // Palette 0 backdrop = 0x0F; BG palette 2 entries 1,2,3 = 0x11, 0x22, 0x33.
    bus.palette[0] = 0x0f;
    bus.palette[9] = 0x11;
    bus.palette[10] = 0x22;
    bus.palette[11] = 0x33;
    bus
}

#[test]
fn bg_pipeline_tile_attribute_and_fine_x() {
    let mut bus = setup_bg_test_bus();

    // Case 1: fine_x = 0, left-8 BG visible (PPUMASK = $0A).
    let mut state = ready_state();
    state.line = 261;
    state.dot = 321;
    state.mask = 0x0a;
    state.v = 0x0000;
    let mut tick = 0u64;
    let mut cap = DotCapture::new();
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        30,
        &mut bus,
        &mut cap,
    );
    let line0: Vec<u8> = cap.dots[21..30]
        .iter()
        .map(|&(_, c)| u8::try_from(c.0 & 0x3f).unwrap_or(0))
        .collect();
    assert_eq!(
        line0,
        [0x33, 0x22, 0x11, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x11]
    );

    // Case 2: fine_x = 1 shifts pixels left by 1.
    let mut state_fx = ready_state();
    state_fx.line = 261;
    state_fx.dot = 321;
    state_fx.mask = 0x0a;
    state_fx.fine_x = 1;
    let mut tick_fx = 0u64;
    let mut cap_fx = DotCapture::new();
    step_dots(
        &mut state_fx,
        PpuRevision::Rp2c02g,
        &mut tick_fx,
        30,
        &mut bus,
        &mut cap_fx,
    );
    let line0_fx: Vec<u8> = cap_fx.dots[21..29]
        .iter()
        .map(|&(_, c)| u8::try_from(c.0 & 0x3f).unwrap_or(0))
        .collect();
    assert_eq!(line0_fx, [0x22, 0x11, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x11]);
}

#[test]
fn bg_pipeline_left_clip_and_greyscale() {
    let mut bus = setup_bg_test_bus();

    // Left-8 BG clip (PPUMASK = $08) masks x=0..=7 to backdrop, x=8 shows tile 2.
    let mut state_clip = ready_state();
    state_clip.line = 261;
    state_clip.dot = 321;
    state_clip.mask = 0x08;
    let mut tick_clip = 0u64;
    let mut cap_clip = DotCapture::new();
    step_dots(
        &mut state_clip,
        PpuRevision::Rp2c02g,
        &mut tick_clip,
        30,
        &mut bus,
        &mut cap_clip,
    );
    let line0_clip: Vec<u8> = cap_clip.dots[21..30]
        .iter()
        .map(|&(_, c)| u8::try_from(c.0 & 0x3f).unwrap_or(0))
        .collect();
    assert_eq!(
        line0_clip,
        [0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x11]
    );

    // Greyscale (PPUMASK.0 = 1) masks output with 0x30 without mutating palette RAM.
    let mut state_gray = ready_state();
    state_gray.line = 261;
    state_gray.dot = 321;
    state_gray.mask = 0x0b;
    let mut tick_gray = 0u64;
    let mut cap_gray = DotCapture::new();
    step_dots(
        &mut state_gray,
        PpuRevision::Rp2c02g,
        &mut tick_gray,
        24,
        &mut bus,
        &mut cap_gray,
    );
    let line0_gray: Vec<u8> = cap_gray.dots[21..24]
        .iter()
        .map(|&(_, c)| u8::try_from(c.0 & 0x3f).unwrap_or(0))
        .collect();
    assert_eq!(line0_gray, [0x30, 0x20, 0x10]);
    assert_eq!(bus.palette[11], 0x33);
}

#[test]
fn sprite_evaluation_and_hardware_diagonal_overflow_bug() {
    // Part A: 9 sprites on line 10 -> genuine overflow latches at dot 130.
    let mut bus = ArrayPpuBus::new();
    for sprite in 0..9usize {
        bus.oam[sprite * 4] = 10; // Y = 10 -> in range on line 10
    }
    let mut state = ready_state();
    state.line = 10;
    state.dot = 0;
    state.mask = 0x18;
    let mut tick = 0u64;
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        130,
        &mut bus,
        &mut (),
    );
    assert!(
        !state.sprite_overflow(),
        "dot 129 must not latch overflow yet"
    );
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        1,
        &mut bus,
        &mut (),
    );
    assert!(
        state.sprite_overflow(),
        "dot 130 latches overflow for 9th sprite"
    );

    // Part B: Hardware diagonal n/m bug (S-NES-PPU §7):
    // Sprites 0..=7 match Y=10. Sprite 8 misses (Y=200 -> n=9, m=1).
    // Sprite 9 has Y=200 (would miss!), but its TILE byte (m=1) is 10 -> false overflow!
    let mut diag_bus = ArrayPpuBus::new();
    for sprite in 0..8usize {
        diag_bus.oam[sprite * 4] = 10;
    }
    for sprite in 8..64usize {
        diag_bus.oam[sprite * 4] = 200;
    }
    diag_bus.oam[9 * 4 + 1] = 10; // Tile byte of sprite 9 equals 10!

    let mut diag_state = ready_state();
    diag_state.line = 10;
    diag_state.dot = 0;
    diag_state.mask = 0x18;
    let mut diag_tick = 0u64;
    step_dots(
        &mut diag_state,
        PpuRevision::Rp2c02g,
        &mut diag_tick,
        133,
        &mut diag_bus,
        &mut (),
    );
    assert!(
        diag_state.sprite_overflow(),
        "diagonal n/m walk must test sprite 9 tile byte as Y and set overflow"
    );
}

fn setup_hit_bus(
    spr_y: u8,
    spr_tile: u8,
    spr_attr: u8,
    spr_x: u8,
    bg_row_byte: u8,
    spr_row_byte: u8,
    tall: bool,
) -> ArrayPpuBus {
    let mut bus = ArrayPpuBus::new();
    for tile in &mut bus.ciram[0..128] {
        *tile = 1;
    }
    for row in 0..8usize {
        bus.chr[16 + row] = bg_row_byte;
    }
    let base = if tall {
        usize::from(spr_tile & 0xfe) * 16 + usize::from(spr_tile & 1) * 0x1000
    } else {
        usize::from(spr_tile) * 16
    };
    for row in 0..8usize {
        bus.chr[base + row] = spr_row_byte;
        if tall {
            bus.chr[base + 16 + row] = spr_row_byte;
        }
    }
    bus.oam[0] = spr_y;
    bus.oam[1] = spr_tile;
    bus.oam[2] = spr_attr;
    bus.oam[3] = spr_x;
    for s in 1..64usize {
        bus.oam[s * 4] = 0xff;
    }
    bus.palette[0] = 0x0f;
    bus.palette[1] = 0x12;
    bus.palette[0x11] = 0x25;
    bus
}

#[test]
fn extra_sprites_show_what_the_eight_sprite_limit_drops() {
    let mut bus = ArrayPpuBus::new();
    // Tile 0 (background) and tile 1 (sprites) are solid colour 1.
    bus.chr[..8].fill(0xff);
    bus.chr[16..24].fill(0xff);
    bus.palette[0x15] = 0x2a;
    bus.oam.fill(0xff);
    // Eleven sprites start on line 11, side by side from x = 16.
    for sprite in 0..11u8 {
        let x = 16 + sprite * 8;
        // Sprite 9 is behind the background. Sprite 10 is under sprite 0.
        let (attr, x) = match sprite {
            8 => (0x01, x),
            9 => (0x21, x),
            10 => (0x01, 16),
            _ => (0x00, x),
        };
        let base = usize::from(sprite) * 4;
        bus.oam[base..base + 4].copy_from_slice(&[10, 1, attr, x]);
    }
    for (background, expected) in [(0x00, 80..96), (0x08, 80..88)] {
        let mut state = ready_state();
        state.line = 10;
        state.mask = 0x10 | background;
        let mut extra = ExtraSprites::new();
        let mut shown = Vec::new();
        while state.line < 13 {
            let (line, dot) = (state.line, state.dot);
            let pixel = extra.before_dot(&state, PpuRevision::Rp2c02g, |i| bus.palette[i]);
            if let Some(code) = pixel {
                assert_eq!(code, encode_pixel_code(0x2a, 0, DotClass::ActiveDriven));
                shown.push((line, dot - 1));
            }
            Ppu::tick_dot(&mut state, PpuRevision::Rp2c02g, 0, &mut bus, &mut ());
            extra.after_dot(
                &state,
                |index| bus.oam[usize::from(index)],
                |addr| bus.chr[usize::from(addr)],
            );
        }
        let expected: Vec<(u16, u16)> = [11, 12]
            .into_iter()
            .flat_map(|line| expected.clone().map(move |x| (line, x)))
            .collect();
        assert_eq!(shown, expected);
    }
}

#[test]
fn sprite0_hit_timing_x255_and_left_clip() {
    // 1. Basic hit at x=0 on line 1 (Y=0): pixel x=0 evaluates at dot 1, latches at dot 2.
    let mut bus = setup_hit_bus(0, 2, 0x00, 0, 0x80, 0x80, false);
    let mut state = ready_state();
    state.mask = 0x1e;
    let mut tick = 0u64;
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        343,
        &mut bus,
        &mut (),
    );
    assert!(
        !state.sprite0_hit(),
        "dot 1 schedules hit; dot 2 latches it"
    );
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        1,
        &mut bus,
        &mut (),
    );
    assert!(state.sprite0_hit(), "dot 2 must latch sprite-0 hit for x=0");

    // 2. x=255 NEVER triggers sprite-0 hit.
    let mut bus_255 = setup_hit_bus(0, 2, 0x00, 255, 0x01, 0x80, false);
    let mut state_255 = ready_state();
    state_255.mask = 0x1e;
    let mut tick_255 = 0u64;
    step_dots(
        &mut state_255,
        PpuRevision::Rp2c02g,
        &mut tick_255,
        341 * 2,
        &mut bus_255,
        &mut (),
    );
    assert!(
        !state_255.sprite0_hit(),
        "x=255 must never trigger sprite-0 hit"
    );

    // 3. Left-8 clip suppresses sprite-0 hit when either left-8 bit is clear.
    for mask in [0x18u8, 0x1a, 0x1c] {
        let mut bus_clip = setup_hit_bus(0, 2, 0x00, 0, 0x80, 0x80, false);
        let mut st = ready_state();
        st.mask = mask;
        let mut tk = 0u64;
        step_dots(
            &mut st,
            PpuRevision::Rp2c02g,
            &mut tk,
            341 * 2,
            &mut bus_clip,
            &mut (),
        );
        assert!(!st.sprite0_hit(), "mask {mask:#04x} must clip x=0 hit");
    }
}

#[test]
fn sprite0_hit_8x16_flip_and_behind_bg_priority() {
    // 1. 8x16 sprite with vertical + horizontal flip hits on bottom tile bit 0.
    let mut bus_tall = setup_hit_bus(0, 2, 0xc0, 8, 0x01, 0x80, true);
    for row in 0..8usize {
        bus_tall.chr[32 + row] = 0x00;
    }
    let mut state_tall = ready_state();
    state_tall.ctrl = 0x20;
    state_tall.mask = 0x1e;
    let mut tick_tall = 0u64;
    step_dots(
        &mut state_tall,
        PpuRevision::Rp2c02g,
        &mut tick_tall,
        341 * 2,
        &mut bus_tall,
        &mut (),
    );
    assert!(
        state_tall.sprite0_hit(),
        "8x16 V+H-flipped sprite must hit via bottom tile bit 0"
    );

    // 2. Behind-BG sprite 0 still triggers hit AND blocks front-priority sprite 1.
    let mut bus_prio = setup_hit_bus(0, 2, 0x20, 8, 0x80, 0x80, false);
    bus_prio.oam[4] = 0;
    bus_prio.oam[5] = 2;
    bus_prio.oam[6] = 0x01;
    bus_prio.oam[7] = 8;
    bus_prio.palette[0x15] = 0x37;
    let mut state_prio = ready_state();
    state_prio.mask = 0x1e;
    let mut tick_prio = 0u64;
    let mut cap = DotCapture::new();
    step_dots(
        &mut state_prio,
        PpuRevision::Rp2c02g,
        &mut tick_prio,
        341 + 20,
        &mut bus_prio,
        &mut cap,
    );
    assert!(state_prio.sprite0_hit());
    // Line 1 dot 9 is x=8 (index 341 + 9): BG color 0x12 wins over behind-BG sprite 0,
    // and sprite 0 prevents front-priority sprite 1 (0x37) from winning!
    let px = u8::try_from(cap.dots[341 + 9].1.0 & 0x3f).unwrap_or(0);
    assert_eq!(px, 0x12);
}

#[test]
fn ntsc_odd_frame_skip_vs_disabled_and_pal_dendy_never_skip() {
    let mut bus = ArrayPpuBus::new();

    // NTSC odd frame with rendering enabled skips (261, 340): 89,341 dots.
    let mut ntsc = ready_state();
    ntsc.frame_count = 1;
    ntsc.line = 261;
    ntsc.dot = 339;
    ntsc.mask = 0x08;
    let ev = Ppu::tick_dot(&mut ntsc, PpuRevision::Rp2c02g, 0, &mut bus, &mut ());
    assert!(ev.odd_frame_skipped);
    assert_eq!((ntsc.line, ntsc.dot, ntsc.frame_count), (0, 0, 2));
    assert!(ntsc.last_frame_short());

    // NTSC odd frame with rendering disabled retains (261, 340): 89,342 dots.
    let mut ntsc_off = ready_state();
    ntsc_off.frame_count = 1;
    ntsc_off.line = 261;
    ntsc_off.dot = 339;
    ntsc_off.mask = 0x00;
    let ev_off = Ppu::tick_dot(&mut ntsc_off, PpuRevision::Rp2c02g, 0, &mut bus, &mut ());
    assert!(!ev_off.odd_frame_skipped);
    assert_eq!((ntsc_off.line, ntsc_off.dot), (261, 340));

    // PAL and Dendy never skip even on odd rendering frames.
    for rev in [PpuRevision::Rp2c07, PpuRevision::Ua6538] {
        let mut st = ready_state();
        st.frame_count = 1;
        st.line = 311;
        st.dot = 339;
        st.mask = 0x18;
        let ev_pal = Ppu::tick_dot(&mut st, rev, 0, &mut bus, &mut ());
        assert!(!ev_pal.odd_frame_skipped);
        assert_eq!((st.line, st.dot), (311, 340));
    }
}

#[test]
fn ppudata_read_buffer_6dot_inhibition_palette_mirrors_and_open_bus_decay() {
    let mut bus = RecordingBus::new();
    let mut state = ready_state();
    let rev = PpuRevision::Rp2c02g;

    // Palette mirrors: $3F10/$3F14/$3F18/$3F1C alias $3F00/$3F04/$3F08/$3F0C.
    assert_eq!(palette_index(0x3f10), 0x00);
    assert_eq!(palette_index(0x3f14), 0x04);
    assert_eq!(palette_index(0x3f18), 0x08);
    assert_eq!(palette_index(0x3f1c), 0x0c);

    // Seed nametable byte under $3F05 ($2F05 -> horizontal mirror offset 0x0705).
    bus.inner.ciram[0x0705] = 0xab;
    // Write $3F15 = 0x29 via $2006/$2007 (does NOT issue external /WR!).
    Ppu::write_reg(&mut state, 0x2006, 0x3f, rev, &mut bus);
    Ppu::write_reg(&mut state, 0x2006, 0x05, rev, &mut bus);
    let mut tick = 0u64;
    step_dots(&mut state, rev, &mut tick, 3, &mut bus, &mut ());
    assert_eq!(state.v, 0x3f05);
    Ppu::write_reg(&mut state, 0x2007, 0x29, rev, &mut bus);
    assert_eq!(
        bus.inner.write_count, 0,
        "palette write must omit external /WR"
    );
    assert_eq!(bus.inner.palette[5], 0x29);

    // Read $3F05: returns palette 0x29 + latch bits 7:6, keeps raw $3F05 visible on bus,
    // and refills read_buffer from underlying nametable ($AB).
    Ppu::write_reg(&mut state, 0x2002, 0xc0, rev, &mut bus); // set latch top bits = 11
    state.v = 0x3f05;
    bus.reads.clear();
    let pal = Ppu::read_reg(&mut state, 0x2007, rev, &mut bus);
    assert_eq!(pal, 0xc0 | 0x29);
    assert_eq!(bus.reads, [0x3f05]);
    assert_eq!(state.read_buffer, 0xab);
    assert_eq!(state.v, 0x3f06);

    // Immediate second $2007 read within 6 dots is inhibited and returns open bus.
    let inhibited = Ppu::read_reg(&mut state, 0x2007, rev, &mut bus);
    assert_eq!(inhibited, 0xc0 | 0x29);
    assert_eq!(state.v, 0x3f06, "inhibited read must not increment v");
    assert_eq!(
        bus.reads.len(),
        1,
        "inhibited read must not strobe external bus"
    );

    // Advance 6 dots -> cooldown expires and next read succeeds.
    step_dots(&mut state, rev, &mut tick, 6, &mut bus, &mut ());
    state.v = 0x2000;
    let buffered = Ppu::read_reg(&mut state, 0x2007, rev, &mut bus);
    assert_eq!(buffered, 0xab);
    assert_eq!(state.v, 0x2001);

    // Open-bus decay: refresh all bits on frame 0; on frame 3 still alive, frame 4 decays to 0.
    state.frame_count = 0;
    Ppu::write_reg(&mut state, 0x2002, 0x55, rev, &mut bus);
    assert_eq!(Ppu::read_reg(&mut state, 0x2000, rev, &mut bus), 0x55);
    state.frame_count = 3;
    assert_eq!(Ppu::read_reg(&mut state, 0x2000, rev, &mut bus), 0x55);
    // Refresh only bits 7:5 via $2002 read on frame 3; bits 4:0 stay aged at frame 0.
    state.flags = FLAG_VBLANK;
    let _ = Ppu::read_reg(&mut state, 0x2002, rev, &mut bus);
    state.frame_count = 4;
    // Bit 7 (refreshed at frame 3) survives; bits 4:0 (refreshed at frame 0) decay!
    assert_eq!(Ppu::read_reg(&mut state, 0x2000, rev, &mut bus), 0x80);
}

#[test]
fn rg_emphasis_normalization_and_dot257_scroll_collision() {
    // RP2C02G: PPUMASK bit 5 = R, bit 6 = G, bit 7 = B.
    assert_eq!(normalize_emphasis(0x20, PpuRevision::Rp2c02g), 0b001); // R
    assert_eq!(normalize_emphasis(0x40, PpuRevision::Rp2c02g), 0b010); // G
    assert_eq!(normalize_emphasis(0x80, PpuRevision::Rp2c02g), 0b100); // B

    // RP2C07 and UA6538 swap R and G: bit 5 = G, bit 6 = R, bit 7 = B.
    for rev in [PpuRevision::Rp2c07, PpuRevision::Ua6538] {
        assert_eq!(normalize_emphasis(0x20, rev), 0b010); // G
        assert_eq!(normalize_emphasis(0x40, rev), 0b001); // R
        assert_eq!(normalize_emphasis(0x80, rev), 0b100); // B
    }

    // Delayed 2nd $2006 write colliding with dot 257 horizontal reload ANDs v & pending_v.
    let mut bus = ArrayPpuBus::new();
    let mut state = ready_state();
    state.line = 10;
    state.dot = 255;
    state.mask = 0x08;
    state.v = 0x2015;
    state.t = 0x2015;
    // 2nd $2006 write sets pending_v = 0x230F with 3-dot delay -> matures on dot 257!
    Ppu::write_reg(&mut state, 0x2006, 0x23, PpuRevision::Rp2c02g, &mut bus);
    Ppu::write_reg(&mut state, 0x2006, 0x0f, PpuRevision::Rp2c02g, &mut bus);
    let mut tick = 0u64;
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        3,
        &mut bus,
        &mut (),
    );
    assert_eq!(state.v_update_delay, 0);
    // At dot 257, horizontal copy loaded t's horizontal bits (0x000F) while vertical came
    // from dot-256 increment of 0x2015 (fine Y = 1 -> 0x300F), ANDed with pending_v 0x230F:
    assert_eq!(state.v, 0x300f & 0x230f);
    assert_eq!(state.t, state.v);
}

#[test]
fn blanking_vs_backdrop_vs_border_gray_and_pal_black_border_gate() {
    let mut bus = ArrayPpuBus::new();
    bus.palette[0] = 0x16;
    bus.palette[5] = 0x2b;

    // 1. NTSC picture line 10 with forced blank and v = $3F05 drives palette[5] as BackdropDriven!
    let mut ntsc = ready_state();
    ntsc.line = 10;
    ntsc.dot = 0;
    ntsc.mask = 0x00; // forced blank
    ntsc.v = 0x3f05;
    let mut tick = 0u64;
    let mut cap = DotCapture::new();
    step_dots(
        &mut ntsc,
        PpuRevision::Rp2c02g,
        &mut tick,
        341,
        &mut bus,
        &mut cap,
    );

    // Dot 0: left border backdrop (palette 0 = 0x16, NES_BACKDROP, !SOURCE_BLANK).
    assert_eq!(
        cap.dots[0].1,
        encode_pixel_code(0x16, 0, DotClass::BackdropDriven)
    );
    assert_eq!(cap.dots[0].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_ne!(cap.dots[0].1.0 & PixelCode::NES_BACKDROP, 0);
    // Dot 1: forced blank picture aperture drives palette[5] = 0x2B as BackdropDriven.
    assert_eq!(
        cap.dots[1].1,
        encode_pixel_code(0x2b, 0, DotClass::BackdropDriven)
    );
    // Dot 257: right border backdrop.
    assert_eq!(
        cap.dots[257].1,
        encode_pixel_code(0x16, 0, DotClass::BackdropDriven)
    );
    // Dot 280: HSync blanking (SOURCE_BLANK set, NES_BACKDROP clear).
    assert_eq!(cap.dots[280].1, encode_pixel_code(0, 0, DotClass::Blanking));
    assert_ne!(cap.dots[280].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_eq!(cap.dots[280].1.0 & PixelCode::NES_BACKDROP, 0);
    // Dot 326: one-dot grayscale backdrop pulse (0x16 & 0x30 = 0x10, NES_BORDER_GRAY set).
    assert_eq!(
        cap.dots[326].1,
        encode_pixel_code(0x10, 0, DotClass::GrayscaleBorderPulse)
    );
    assert_ne!(cap.dots[326].1.0 & PixelCode::NES_BORDER_GRAY, 0);
    // Dot 327: left border for next line.
    assert_eq!(
        cap.dots[327].1,
        encode_pixel_code(0x16, 0, DotClass::BackdropDriven)
    );

    // 2. PAL RP2C07 masks line 0 and outer 2 pixels on each side (dots 1..=2, 255..=256)
    // as Blanking while still allowing active picture on lines 1..=239 dots 3..=254.
    let mut pal = ready_state();
    pal.line = 0;
    pal.dot = 0;
    pal.mask = 0x0a;
    let mut pal_tick = 0u64;
    let mut pal_cap = DotCapture::new();
    step_dots(
        &mut pal,
        PpuRevision::Rp2c07,
        &mut pal_tick,
        341 * 2,
        &mut bus,
        &mut pal_cap,
    );
    // Every dot on line 0 is blanked on RP2C07.
    assert!(
        pal_cap.dots[..341]
            .iter()
            .all(|&(_, code)| (code.0 & PixelCode::SOURCE_BLANK) != 0)
    );
    // Line 1: dots 1, 2, 255, 256 are blanked; dots 3 and 254 are ActiveDriven.
    assert_ne!(pal_cap.dots[341 + 1].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_ne!(pal_cap.dots[341 + 2].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_eq!(pal_cap.dots[341 + 3].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_eq!(pal_cap.dots[341 + 254].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_ne!(pal_cap.dots[341 + 255].1.0 & PixelCode::SOURCE_BLANK, 0);
    assert_ne!(pal_cap.dots[341 + 256].1.0 & PixelCode::SOURCE_BLANK, 0);
}

#[test]
fn nesv_v1_encoding_determinism_and_carrier_phase_reconstruction() {
    // Verify dot_code round-trip across all 4 dot classes.
    for class in [
        DotClass::ActiveDriven,
        DotClass::BackdropDriven,
        DotClass::Blanking,
        DotClass::GrayscaleBorderPulse,
    ] {
        let code = encode_pixel_code(0x2a, 0b101, class);
        let packed = encode_dot_code(code);
        let decoded = decode_dot_code(packed).expect("valid v1 dot_code");
        match class {
            DotClass::Blanking => assert_eq!(decoded, (0, 0, DotClass::Blanking)),
            DotClass::GrayscaleBorderPulse => {
                assert_eq!(decoded, (0x20, 0b101, DotClass::GrayscaleBorderPulse));
            }
            other => assert_eq!(decoded, (0x2a, 0b101, other)),
        }
    }
    assert_eq!(decode_dot_code(0x8000), None);

    // Emit 2 scanlines through FieldWriter and check exact NESV v1 header & digest.
    let mut bus = ArrayPpuBus::new();
    bus.palette[0] = 0x0d;
    let mut state = ready_state();
    state.line = 0;
    state.dot = 0;
    state.mask = 0x1e;

    let mut lines = vec![SourceLine::default(); 4];
    let mut spans = vec![SourceSpan::default(); 8];
    let mut codes = vec![PixelCode(0); 341 * 2];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut tick = 0u64;
    step_dots(
        &mut state,
        PpuRevision::Rp2c02g,
        &mut tick,
        341 * 2,
        &mut bus,
        &mut writer,
    );

    let info = FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: PpuRevision::Rp2c02g.video_standard(),
        start: 0,
        end: tick,
        parity: Parity::Even,
        aligned: true,
        start_cut: None,
    };
    let field = writer.finish_source(info, SourceId::NesPpu, 0);
    let meta = NesVideoMetadata {
        timing: NesTimingProfile::Ntsc,
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    let mut raw = VecPut(Vec::new());
    write_nesv(&field, meta, &mut raw).expect("NESV v1 encode");
    assert_eq!(&raw.0[0..4], &NESV_MAGIC);
    assert_eq!(raw.0[4], NESV_VERSION);
    assert_eq!(raw.0[5], NesTimingProfile::Ntsc as u8);
    assert_eq!(raw.0[6], 1); // Parity::Even
    assert_eq!(raw.0[7], 1); // aligned
    assert_eq!(raw.0[8], 0); // short_frame
    assert_eq!(raw.0[9], 0); // phase_origin_mod12
    assert_eq!(raw.0[10], 0); // pal_v_polarity
    // Two line headers, each with one u32 start, period and count.
    assert_eq!(raw.0.len(), 15 + 2 * (6 + 12 + 341 * 2));
    assert_eq!(&raw.0[21..33], &[0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 1, 85]);

    let digest = nesv_digest(&field, meta).expect("NESV digest");
    let evidence = NesVideoEvidence::from_field(&field, meta).expect("NESV summary");
    assert_eq!(evidence.digest, digest);
    assert_eq!(evidence.lines, 2);
    assert_eq!(evidence.dots, 682);

    // Changing phase_origin_mod12 changes the canonical digest.
    let mut shifted_meta = meta;
    shifted_meta.phase_origin_mod12 = 4;
    assert_ne!(nesv_digest(&field, shifted_meta), Some(digest));
}

#[test]
fn carrier_phase_zero_array_reconstruction_matches_ntsc_and_pal() {
    let mut bus = ArrayPpuBus::new();
    let mut ntsc_st = ready_state();
    let mut ntsc_tick = 0u64;
    let ntsc_meta = NesVideoMetadata {
        timing: NesTimingProfile::Ntsc,
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    for line in 0..5u16 {
        for dot in [0u16, 1, 100, 340] {
            let target_dots = u32::from(line) * 341 + u32::from(dot);
            let cur_dots = u32::from(ntsc_st.line) * 341 + u32::from(ntsc_st.dot);
            step_dots(
                &mut ntsc_st,
                PpuRevision::Rp2c02g,
                &mut ntsc_tick,
                target_dots - cur_dots,
                &mut bus,
                &mut (),
            );
            let (reconstructed, _) = carrier_phase_at_dot(ntsc_meta, line, dot, 0);
            assert_eq!(reconstructed, ntsc_st.phase_mod12);
        }
    }

    // PAL 6-line repeating carrier pattern: (0, 11, 4, 3, 8, 7, 0).
    let pal_meta = NesVideoMetadata {
        timing: NesTimingProfile::Pal,
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    let pal_phases: Vec<u8> = (0..7u16)
        .map(|line| carrier_phase_at_dot(pal_meta, line, 0, 0).0)
        .collect();
    assert_eq!(pal_phases, [0, 11, 4, 3, 8, 7, 0]);
}

#[test]
fn state_pod_round_trip_validation_and_split_restore_identity() {
    let mut bus_a = ArrayPpuBus::new();
    bus_a.ciram[0] = 3;
    bus_a.chr[48] = 0b1101_0011;
    bus_a.palette[0] = 0x0f;
    bus_a.palette[1] = 0x21;
    bus_a.oam[0] = 2;
    bus_a.oam[1] = 3;
    bus_a.oam[3] = 12;
    let mut bus_b = bus_a.clone();

    let mut uninterrupted = ready_state();
    uninterrupted.mask = 0x1e;
    let mut tick_u = 0u64;
    let mut cap_u = DotCapture::new();
    step_dots(
        &mut uninterrupted,
        PpuRevision::Rp2c02g,
        &mut tick_u,
        1_200,
        &mut bus_a,
        &mut cap_u,
    );

    // Split mid-scanline at dot 517, serialize via Pod, decode, validate, restore, continue.
    let mut split = ready_state();
    split.mask = 0x1e;
    let mut tick_s = 0u64;
    let mut cap_s = DotCapture::new();
    step_dots(
        &mut split,
        PpuRevision::Rp2c02g,
        &mut tick_s,
        517,
        &mut bus_b,
        &mut cap_s,
    );

    let mut encoded = VecPut(Vec::new());
    split.put(&mut encoded);
    assert_eq!(encoded.0.len(), PpuState::WIRE_LEN);

    let mut restored = PpuState::cold();
    let mut slice = encoded.0.as_slice();
    restored.get(&mut slice).expect("Pod decode");
    assert!(slice.is_empty());
    restored
        .validate(NesTimingProfile::Ntsc)
        .expect("validated PpuState");
    assert_eq!(restored.digest(), split.digest());

    step_dots(
        &mut restored,
        PpuRevision::Rp2c02g,
        &mut tick_s,
        1_200 - 517,
        &mut bus_b,
        &mut cap_s,
    );

    assert_eq!(restored, uninterrupted);
    assert_eq!(cap_s.dots, cap_u.dots);

    // Invalid scalar rejection.
    let mut bad = restored;
    bad.phase_mod12 = 12;
    assert_eq!(
        bad.validate(NesTimingProfile::Ntsc),
        Err(StateError::InvalidScalar)
    );
    let mut bad_nmi = restored;
    bad_nmi.flags = FLAG_NMI_LOW | 0x80;
    assert_eq!(
        bad_nmi.validate(NesTimingProfile::Ntsc),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn pal_rp2c07_forced_oam_refresh_window_265_to_310_and_warmup_release() {
    let rev = PpuRevision::Rp2c07;
    assert_eq!(rev.lines_per_frame(), 312);
    assert_eq!(rev.vblank_start_line(), 241);
    assert_eq!(rev.pre_render_line(), 311);
    assert!(!rev.has_odd_frame_skip());
    assert!(rev.has_forced_oam_refresh());
    assert!(rev.swaps_rg_emphasis());

    let mut bus = ArrayPpuBus::new();
    bus.oam[0] = 0x11;
    bus.oam[1] = 0x22;
    bus.oam[2] = 0x33;
    bus.oam[3] = 0x44;

    let mut state = ready_state();
    state.line = 264;
    state.dot = 339;
    state.mask = 0x00; // Rendering disabled: PAL still forces OAM refresh on lines 265..=310.
    let mut tick = 0u64;

    // Step through (264, 339) and (264, 340): still in clean VBlank OAM window before line 265.
    step_dots(&mut state, rev, &mut tick, 2, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (265, 0));
    Ppu::write_reg(&mut state, 0x2003, 0x00, rev, &mut bus);
    assert_eq!(Ppu::read_reg(&mut state, 0x2004, rev, &mut bus), 0x11);
    Ppu::write_reg(&mut state, 0x2004, 0xaa, rev, &mut bus);
    assert_eq!(bus.oam[0], 0xaa);
    assert_eq!(state.oam_addr, 1);

    // Executing (265, 0) enters the RP2C07 forced OAM refresh window.
    step_dots(&mut state, rev, &mut tick, 1, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (265, 1));
    assert_eq!(Ppu::read_reg(&mut state, 0x2004, rev, &mut bus), 0xff);
    Ppu::write_reg(&mut state, 0x2004, 0xbb, rev, &mut bus);
    assert_eq!(bus.oam[1], 0x22, "forced refresh must ignore $2004 writes");
    assert_eq!(
        state.oam_addr, 5,
        "forced refresh write adds 4 while preserving low 2 bits"
    );

    // Step through the final dot of line 310 (265..=310 = 46 lines -> 46 * 341 - 1 dots).
    step_dots(&mut state, rev, &mut tick, 46 * 341 - 1, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (311, 0));
    assert_eq!(Ppu::read_reg(&mut state, 0x2004, rev, &mut bus), 0xff);
    Ppu::write_reg(&mut state, 0x2004, 0xbb, rev, &mut bus);
    assert_eq!(bus.oam[1], 0x22);
    assert_eq!(state.oam_addr, 9);

    // Executing pre-render (311, 0) exits forced refresh; with rendering off $2004 works again.
    step_dots(&mut state, rev, &mut tick, 1, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (311, 1));
    Ppu::write_reg(&mut state, 0x2003, 0x01, rev, &mut bus);
    assert_eq!(Ppu::read_reg(&mut state, 0x2004, rev, &mut bus), 0x22);
    Ppu::write_reg(&mut state, 0x2004, 0xcc, rev, &mut bus);
    assert_eq!(bus.oam[1], 0xcc);
    assert_eq!(state.oam_addr, 2);

    // Warm-up write inhibition releases on PAL pre-render dot (311, 0).
    let mut cold = PpuState::cold();
    cold.line = 311;
    cold.dot = 0;
    assert!(cold.in_warm_up());
    let _ = Ppu::tick_dot(&mut cold, rev, 0, &mut bus, &mut ());
    assert!(!cold.in_warm_up());
}

#[test]
fn dendy_ua6538_post_render_vblank_291_no_forced_oam_refresh_and_suppression() {
    let rev = PpuRevision::Ua6538;
    assert_eq!(rev.lines_per_frame(), 312);
    assert_eq!(rev.vblank_start_line(), 291);
    assert_eq!(rev.pre_render_line(), 311);
    assert!(!rev.has_odd_frame_skip());
    assert!(!rev.has_forced_oam_refresh());
    assert!(rev.swaps_rg_emphasis());

    let mut bus = ArrayPpuBus::new();
    let mut state = ready_state();
    assert_eq!(
        dots_until_next_frame_cut(&state, NesTimingProfile::Dendy),
        291 * 341 + 1
    );

    // Start at post-render line 240 with NMI enabled and rendering off.
    state.line = 240;
    state.dot = 0;
    state.ctrl = 0x80;
    state.mask = 0x00;
    let mut tick = 0u64;

    // Past line 241 dot 2 (where NTSC/PAL set VBlank + NMI): Dendy stays in post-render.
    step_dots(&mut state, rev, &mut tick, 344, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (241, 3));
    assert!(!state.vblank());
    assert!(!state.nmi_low());

    // Line 265 (inside RP2C07 forced refresh): Dendy has NO forced OAM refresh and NO VBlank.
    step_dots(&mut state, rev, &mut tick, 24 * 341 + 7, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (265, 10));
    assert!(!state.vblank());
    Ppu::write_reg(&mut state, 0x2003, 0x00, rev, &mut bus);
    Ppu::write_reg(&mut state, 0x2004, 0x5a, rev, &mut bus);
    assert_eq!(bus.oam[0], 0x5a);
    assert_eq!(state.oam_addr, 1);
    Ppu::write_reg(&mut state, 0x2003, 0x00, rev, &mut bus);
    assert_eq!(Ppu::read_reg(&mut state, 0x2004, rev, &mut bus), 0x5a);

    // Advance to (291, 1): VBlank sets on (291, 1) and /NMI asserts on (291, 2).
    step_dots(&mut state, rev, &mut tick, 26 * 341 - 9, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (291, 1));
    assert!(!state.vblank());
    let ev_vbl = Ppu::tick_dot(&mut state, rev, tick, &mut bus, &mut ());
    tick += rev.dot_ticks();
    assert!(ev_vbl.frame_cut);
    assert!(state.vblank());
    assert!(!state.nmi_low());
    let _ = Ppu::tick_dot(&mut state, rev, tick, &mut bus, &mut ());
    tick += rev.dot_ticks();
    assert!(state.vblank());
    assert!(state.nmi_low());

    // Advance to pre-render (311, 1): clears VBlank and /NMI.
    step_dots(&mut state, rev, &mut tick, 20 * 341 - 2, &mut bus, &mut ());
    assert_eq!((state.line, state.dot), (311, 1));
    assert!(state.vblank());
    let _ = Ppu::tick_dot(&mut state, rev, tick, &mut bus, &mut ());
    assert!(!state.vblank());
    assert!(!state.nmi_low());

    // $2002 dot-0 suppression race applies at Dendy's VBlank line 291.
    let mut sup = ready_state();
    sup.ctrl = 0x80;
    sup.line = 291;
    sup.dot = 0;
    let _ = Ppu::tick_dot(&mut sup, rev, 0, &mut bus, &mut ());
    assert_eq!(Ppu::read_reg(&mut sup, 0x2002, rev, &mut bus) & 0x80, 0);
    let _ = Ppu::tick_dot(&mut sup, rev, 10, &mut bus, &mut ());
    let _ = Ppu::tick_dot(&mut sup, rev, 20, &mut bus, &mut ());
    assert!(!sup.vblank());
    assert!(!sup.nmi_low());
}

#[test]
fn pal_and_dendy_emphasis_swap_and_black_border_gate_preserves_sprite0_hit() {
    for rev in [PpuRevision::Rp2c07, PpuRevision::Ua6538] {
        for (mask_emph, expected_rgb) in [(0x40u8, 0b001u32), (0x20u8, 0b010u32)] {
            let mut bus = setup_hit_bus(0, 2, 0x00, 0, 0x80, 0x80, false);
            let mut state = ready_state();
            state.mask = 0x1e | mask_emph;
            let mut tick = 0u64;
            let mut cap = DotCapture::new();
            step_dots(&mut state, rev, &mut tick, 341 * 2, &mut bus, &mut cap);

            // Sprite-0 hit at x=0 (dot 1) still latches despite RP2C07/UA6538 black-border gate.
            assert!(
                state.sprite0_hit(),
                "{rev:?} must evaluate sprite-0 hit independently of black-border scanout gate"
            );
            assert_ne!(cap.dots[341 + 1].1.0 & PixelCode::SOURCE_BLANK, 0);
            let active_dot = cap.dots[341 + 3].1;
            assert_eq!(active_dot.0 & PixelCode::SOURCE_BLANK, 0);
            assert_eq!((active_dot.0 >> 6) & 0x07, expected_rgb);
        }
    }
}

#[test]
fn pal_and_dendy_312_line_odd_frame_preserves_carrier_phase_and_v_polarity() {
    let mut bus = ArrayPpuBus::new();
    for rev in [PpuRevision::Rp2c07, PpuRevision::Ua6538] {
        let mut state = ready_state();
        state.frame_count = 1;
        state.mask = 0x18;
        let mut tick = 0u64;
        step_dots(&mut state, rev, &mut tick, 341 * 312, &mut bus, &mut ());

        assert_eq!((state.line, state.dot, state.frame_count), (0, 0, 2));
        assert!(!state.last_frame_short());
        assert_eq!(state.phase_mod12, 0);
        assert!(!state.pal_v_polarity());

        let meta = NesVideoMetadata {
            timing: rev.timing(),
            short_frame: false,
            phase_origin_mod12: 0,
            pal_v_polarity: false,
        };
        assert_eq!(carrier_phase_at_dot(meta, 312, 0, 0), (0, false));
    }
}
