// SPDX-License-Identifier: MPL-2.0
//! Hand-derived witnesses for the `HuC6261` specification.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{FrameSink, Parity, PixelCode, Span};
use top_state::{
    Form, MachineIdentity, Scratch, Slot, StateError, Stateful, Synced, decode, encode, load, save,
    size_bound,
};

use super::{mixer::vdc_select, *};

const AR: u32 = 0x300;
const DATA: u32 = 0x304;

const BG: u16 = 1 << 8;
const SPRITE: u16 = 1 << 9;
const BMG0: u16 = 1 << 10;
const RAINBOW: u16 = 1 << 14;
const ALL: u16 = CR_PLANE_ENABLES;

const NO_KING: KingPixel = KingPixel::Transparent;
const NO_RAINBOW: RainbowPixel = RainbowPixel::Transparent;
const NO_VDC: VdcPixel = VdcPixel::TRANSPARENT;
const KING2: KingPixel = KingPixel::Indexed {
    bg: KingBg::Bg0,
    index: 2,
};
const RAIN3: RainbowPixel = RainbowPixel::Indexed(3);
const BG1: VdcPixel = VdcPixel::new(false, 1);
const SPR4: VdcPixel = VdcPixel::new(true, 4);

/// A grey of luma `y`.
const fn grey(y: u8) -> Yuv {
    Yuv::new(y, 0x80, 0x80)
}

fn set(chip: &mut Huc6261, register: u16, value: u16) {
    chip.write(AR, register);
    chip.write(DATA, value);
}

fn palette(chip: &mut Huc6261, index: u16, entry: u16) {
    set(chip, 0x01, index);
    set(chip, 0x02, entry);
}

/// Entries 0..=4 are greys of luma `0x0A`, `0x11`, `0x22`, `0x33`, `0x44`; all
/// planes are on, at priority 0.
fn greys() -> Huc6261 {
    let mut chip = Huc6261::new();
    for (index, entry) in (0..).zip([0x0A88, 0x1188, 0x2288, 0x3388, 0x4488]) {
        palette(&mut chip, index, entry);
    }
    set(&mut chip, 0x00, ALL);
    chip
}

/// Step until `event` is reached, delivering empty dots. Returns the clocks.
fn run_to(chip: &mut Huc6261, event: impl Fn(&Huc6261, LineEvent) -> bool) -> u64 {
    let mut clocks = 0;
    loop {
        let edges = chip.step();
        clocks += u64::from(edges.clocks);
        if edges.dot {
            chip.vdc_dot(NO_VDC, NO_VDC);
        }
        if edges.line.is_some_and(|line| event(chip, line)) {
            return clocks;
        }
    }
}

/// Reach a visible line whose first dot comes after its start, so that the
/// caller supplies every dot.
fn to_visible_start(chip: &mut Huc6261) {
    run_to(chip, |chip, line| {
        line == LineEvent::Start && chip.visible_raster() && chip.debug_view().vdc_dots == 0
    });
}

fn to_field(chip: &mut Huc6261) {
    run_to(chip, |_, line| line == LineEvent::Raster(0));
}

fn load_uniform(chip: &mut Huc6261, king: KingPixel, rainbow: RainbowPixel) {
    chip.load_layers(&[king; 256], &[rainbow; 256]);
}

/// Run to clock 1024, taking dot `n` of the line from `dots(n)`.
fn finish_line(chip: &mut Huc6261, dots: impl Fn(u16) -> (VdcPixel, VdcPixel)) {
    loop {
        let edges = chip.step();
        if edges.dot {
            let (lower, upper) = dots(chip.debug_view().vdc_dots);
            chip.vdc_dot(lower, upper);
        }
        if edges.line == Some(LineEvent::HBlank) {
            return;
        }
    }
}

fn mixed(chip: &Huc6261) -> Vec<Yuv> {
    let mut out = [Yuv::BLACK; MAX_LINE_SAMPLES];
    let format = chip.mix_line(&mut out);
    out[..usize::from(format.samples)].to_vec()
}

/// Mix the next visible line with the same pixels everywhere.
fn uniform(
    chip: &mut Huc6261,
    king: KingPixel,
    rainbow: RainbowPixel,
    lower: VdcPixel,
    upper: VdcPixel,
) -> Yuv {
    to_visible_start(chip);
    load_uniform(chip, king, rainbow);
    finish_line(chip, |_| (lower, upper));
    let samples = mixed(chip);
    assert!(samples.iter().all(|&s| s == samples[0]));
    samples[0]
}

// ---- Ports and palette ----

#[test]
fn reset_values_and_register_masks() {
    let mut chip = Huc6261::new();
    assert_eq!(chip.read(AR), 0);
    assert_eq!(chip.peek_register(0x0F), 0xFFFF);
    for index in 0..512 {
        assert_eq!(chip.peek_palette(index), 0);
    }
    let masks: [(u16, u16); 20] = [
        (0x00, 0xFFFF),
        (0x01, 0x01FF),
        (0x04, 0xFFFF),
        (0x05, 0xFFFF),
        (0x06, 0xFFFF),
        (0x07, 0x00FF),
        (0x08, 0x0777),
        (0x09, 0x7777),
        (0x0A, 0xFFFF),
        (0x0B, 0xFFFF),
        (0x0C, 0xFFFF),
        (0x0D, 0xFFFF),
        (0x0E, 0xFFFF),
        (0x0F, 0xFFFF),
        (0x10, 0x0FFF),
        (0x11, 0x0FFF),
        (0x12, 0x0FFF),
        (0x13, 0x0FFF),
        (0x14, 0x0FFF),
        (0x15, 0x0FFF),
    ];
    for (register, mask) in masks {
        set(&mut chip, register, 0xFFFF);
        assert_eq!(chip.read(DATA), mask, "register {register:#x}");
    }
    for register in 0x16..0x20 {
        set(&mut chip, register, 0xFFFF);
        assert_eq!(chip.read(DATA), 0);
    }
    // AR keeps five bits and shows in the status.
    chip.write(AR, 0x25);
    assert_eq!(chip.read(AR) & 0x1F, 5);
}

#[test]
fn palette_address_and_read_latch() {
    let mut chip = Huc6261::new();
    set(&mut chip, 0x01, 0);
    set(&mut chip, 0x02, 0x1111);
    chip.write(DATA, 0x2222);
    assert_eq!(chip.peek_register(0x01), 2);
    assert_eq!(chip.peek_register(0x03), 0x2222);

    set(&mut chip, 0x01, 0);
    chip.write(AR, 0x02);
    assert_eq!(chip.read(DATA), 0);
    assert_eq!(chip.peek_register(0x01), 0);

    chip.write(AR, 0x03);
    chip.write(DATA, 0xBEEF);
    assert_eq!(chip.peek(DATA), 0x1111);
    assert_eq!(chip.peek(DATA), 0x1111);
    assert_eq!(chip.read(DATA), 0x1111);
    assert_eq!(chip.read(DATA), 0x2222);
    assert_eq!(chip.peek_register(0x01), 2);

    palette(&mut chip, 511, 0x3333);
    assert_eq!(chip.peek_register(0x01), 0);
    assert_eq!(chip.peek_palette(511), 0x3333);
    assert_eq!(chip.peek_palette(1023), 0x3333);
}

#[test]
fn peeks_and_views_change_nothing() {
    let mut chip = greys();
    to_visible_start(&mut chip);
    chip.write(AR, 0x03);
    let before = chip.s;
    let _ = (chip.peek(AR), chip.peek(DATA), chip.debug_view());
    let _ = (chip.peek_palette(1), chip.peek_vdc_dot(0), mixed(&chip));
    assert_eq!(chip.s, before);
}

// ---- Timing ----

#[test]
fn power_on_phases() {
    let mut chip = Huc6261::new();
    assert_eq!((chip.line_clock(), chip.raster()), (1071, 0));
    assert!(chip.hsync() && chip.vsync() && !chip.odd_field());
    assert_eq!(chip.field_lines(), 263);
    let mut clocks = run_to(&mut chip, |_, line| line == LineEvent::Raster(1));
    assert_eq!(clocks, 1);
    clocks += run_to(&mut chip, |_, line| line == LineEvent::Start);
    assert_eq!(clocks, 294);
    clocks += run_to(&mut chip, |_, line| line == LineEvent::Raster(0));
    assert_eq!(clocks, 357_631);
}

#[test]
fn line_events_status_and_sync_levels() {
    let mut chip = Huc6261::new();
    run_to(&mut chip, |chip, line| {
        line == LineEvent::Start && chip.raster() == 21
    });
    assert_eq!(chip.status() >> 15, 0);
    to_visible_start(&mut chip);
    assert_eq!(chip.raster(), 22);
    assert_eq!(chip.status(), 0x8000 | (22 << 5));
    assert!(!chip.hsync() && !chip.vsync());
    let mut events = Vec::new();
    let mut at = 0;
    while events.len() < 4 {
        let edges = chip.step();
        at += edges.clocks;
        if let Some(line) = edges.line {
            events.push((at, line, chip.hsync(), chip.status() >> 15));
        }
    }
    assert_eq!(
        events,
        [
            (1024, LineEvent::HBlank, true, 0),
            (1072, LineEvent::Raster(23), true, 0),
            (1237, LineEvent::HsyncEnd, false, 0),
            (1365, LineEvent::Start, false, 1),
        ]
    );
    run_to(&mut chip, |_, line| line == LineEvent::Raster(3));
    assert!(!chip.vsync());
    run_to(&mut chip, |chip, line| {
        line == LineEvent::Start && chip.raster() == 262
    });
    assert_eq!(chip.status(), 262 << 5);
}

#[test]
fn dot_clock_changes_on_the_next_line() {
    let mut chip = Huc6261::new();
    to_visible_start(&mut chip);
    set(&mut chip, 0x00, CR_DOT_CLOCK_7MHZ);
    assert_eq!(chip.dot_divider(), 4);
    finish_line(&mut chip, |_| (NO_VDC, NO_VDC));
    assert_eq!(chip.debug_view().vdc_dots, 256);

    run_to(&mut chip, |_, line| line == LineEvent::Start);
    assert_eq!(chip.dot_divider(), 3);
    finish_line(&mut chip, |_| (NO_VDC, NO_VDC));
    let dots = chip.debug_view().vdc_dots;
    assert!(dots == 341 || dots == 342);
    let end = run_to(&mut chip, |_, line| line == LineEvent::HsyncEnd);
    assert_eq!((end, chip.line_clock()), (1227 - 1024, 1227));

    // 1365 is a multiple of 3, so the phase then holds from line to line.
    run_to(&mut chip, |_, line| line == LineEvent::Start);
    finish_line(&mut chip, |_| (NO_VDC, NO_VDC));
    let held = chip.debug_view().vdc_dots;
    run_to(&mut chip, |_, line| line == LineEvent::Start);
    finish_line(&mut chip, |_| (NO_VDC, NO_VDC));
    assert_eq!(chip.debug_view().vdc_dots, held);
}

#[test]
fn field_length_is_sampled_at_raster_zero() {
    let mut chip = Huc6261::new();
    to_field(&mut chip);
    set(&mut chip, 0x00, 1);
    assert_eq!(chip.field_lines(), 263);
    assert_eq!(
        run_to(&mut chip, |_, l| l == LineEvent::Raster(0)),
        263 * 1365
    );
    assert!(chip.odd_field() && !chip.interlaced());
    assert_eq!(chip.parity(), Parity::Progressive);
    assert_eq!(
        run_to(&mut chip, |_, l| l == LineEvent::Raster(0)),
        262 * 1365
    );
    set(&mut chip, 0x00, 0);
    assert_eq!(chip.field_lines(), 262);
    to_field(&mut chip);
    assert!(!chip.odd_field());
}

#[test]
fn interlace_alternates_from_the_short_field() {
    for dcc in [2, 3] {
        let mut chip = Huc6261::new();
        set(&mut chip, 0x00, dcc);
        for (odd, lines, parity, top) in [
            (true, 262, Parity::Odd, 1),
            (false, 263, Parity::Even, 0),
            (true, 262, Parity::Odd, 1),
        ] {
            to_field(&mut chip);
            assert_eq!((chip.odd_field(), chip.field_lines()), (odd, lines));
            assert_eq!(chip.status() & 0x4000 != 0, odd);
            assert_eq!((chip.parity(), chip.picture_row()), (parity, None));
            run_to(&mut chip, |chip, line| {
                line == LineEvent::Start && chip.visible_raster()
            });
            assert_eq!(chip.picture_row(), Some(top));
            run_to(&mut chip, |chip, line| {
                line == LineEvent::Start && chip.raster() == 261
            });
            assert_eq!(chip.picture_row(), Some(478 + top));
        }
    }
}

// ---- Selection, priority and latching ----

#[test]
fn vdc_selection_and_256_colour_combine() {
    let a = VdcPixel::new(false, 0x25);
    let sprite = VdcPixel::new(true, 0x83);
    let tile = VdcPixel::new(false, 0x83);
    let both = CR_BG_COMBINE | CR_SPRITE_COMBINE;
    for (cr, lower, upper, expected) in [
        (0, a, sprite, Some(sprite)),
        (
            CR_SPRITE_COMBINE,
            a,
            sprite,
            Some(VdcPixel::new(true, 0x53)),
        ),
        (CR_BG_COMBINE, a, sprite, Some(sprite)),
        (CR_BG_COMBINE, a, tile, Some(VdcPixel::new(false, 0x53))),
        (CR_SPRITE_COMBINE, a, tile, Some(tile)),
        (both, a, VdcPixel::new(true, 0x80), Some(a)),
        (
            both,
            a,
            VdcPixel::new(true, 0x73),
            Some(VdcPixel::new(true, 0x73)),
        ),
        (
            both,
            VdcPixel::new(false, 0x20),
            sprite,
            Some(VdcPixel::new(true, 0x03)),
        ),
        (0, a, NO_VDC, Some(a)),
        (
            0,
            VdcPixel::new(false, 0x30),
            VdcPixel::new(true, 0x40),
            None,
        ),
    ] {
        assert_eq!(vdc_select(cr, lower, upper), expected, "{cr:#x} {upper:?}");
    }
}

#[test]
fn backdrop_needs_an_enabled_plane() {
    let mut chip = greys();
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, NO_VDC, NO_VDC),
        grey(0x0A)
    );
    set(&mut chip, 0x00, 0);
    assert_eq!(uniform(&mut chip, KING2, RAIN3, BG1, NO_VDC), Yuv::BLACK);
}

#[test]
fn priority_and_tie_order() {
    let mut chip = greys();
    // All 0: RAINBOW over the VDC over KING.
    assert_eq!(uniform(&mut chip, KING2, RAIN3, BG1, NO_VDC), grey(0x33));
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, BG1, NO_VDC),
        grey(0x11)
    );
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, SPR4),
        grey(0x44)
    );
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, NO_VDC),
        grey(0x22)
    );
    // Sprite 1 goes over RAINBOW 0; the background keeps 0.
    set(&mut chip, 0x08, 0x0010);
    assert_eq!(uniform(&mut chip, KING2, RAIN3, NO_VDC, SPR4), grey(0x44));
    assert_eq!(uniform(&mut chip, KING2, RAIN3, BG1, NO_VDC), grey(0x33));
    // BMG0 7 is over all.
    set(&mut chip, 0x09, 0x0007);
    assert_eq!(uniform(&mut chip, KING2, RAIN3, NO_VDC, SPR4), grey(0x22));
}

#[test]
fn disabled_planes_are_hidden_and_reveal_nothing_behind_their_chip() {
    let mut chip = greys();
    set(&mut chip, 0x00, ALL & !SPRITE);
    // The sprite of B hid A's background inside the VDC selection.
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, BG1, SPR4),
        grey(0x0A)
    );
    assert_eq!(uniform(&mut chip, KING2, NO_RAINBOW, BG1, SPR4), grey(0x22));
    set(&mut chip, 0x00, ALL & !BMG0);
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, NO_VDC),
        grey(0x0A)
    );
    set(&mut chip, 0x00, ALL & !(RAINBOW | BG));
    assert_eq!(uniform(&mut chip, KING2, RAIN3, BG1, NO_VDC), grey(0x22));
}

#[test]
fn palette_offsets_per_plane() {
    let mut chip = greys();
    set(&mut chip, 0x04, 0x2010);
    set(&mut chip, 0x05, 0x4030);
    set(&mut chip, 0x06, 0x6050);
    set(&mut chip, 0x07, 0x0070);
    for (entry, y) in [
        (1 + 0x20, 1),
        (4 + 0x40, 2),
        (2 + 0x60, 3),
        (2 + 0x80, 4),
        (2 + 0xA0, 5),
        (2 + 0xC0, 6),
        (3 + 0xE0, 7),
    ] {
        palette(&mut chip, entry, u16::from_le_bytes([0x88, y]));
    }
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, BG1, NO_VDC),
        grey(1)
    );
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, NO_VDC, SPR4),
        grey(2)
    );
    for (bg, y) in [
        (KingBg::Bg0, 3),
        (KingBg::Bg1, 4),
        (KingBg::Bg2, 5),
        (KingBg::Bg3, 6),
    ] {
        let king = KingPixel::Indexed { bg, index: 2 };
        assert_eq!(
            uniform(&mut chip, king, NO_RAINBOW, NO_VDC, NO_VDC),
            grey(y)
        );
    }
    assert_eq!(uniform(&mut chip, NO_KING, RAIN3, NO_VDC, NO_VDC), grey(7));
    // The address wraps at 512: 4 + 2 * 0xFF = 514.
    set(&mut chip, 0x04, 0xFF00);
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, NO_VDC, SPR4),
        grey(0x22)
    );
}

#[test]
fn layer_lookups_happen_at_clock_zero_and_vdc_lookups_at_1024() {
    let mut chip = greys();
    to_visible_start(&mut chip);
    load_uniform(&mut chip, KING2, NO_RAINBOW);
    palette(&mut chip, 2, 0x9988);
    palette(&mut chip, 1, 0x7788);
    // Dots 0..128 are transparent, so KING shows through them.
    finish_line(&mut chip, |n| (if n < 128 { NO_VDC } else { BG1 }, NO_VDC));
    let line = mixed(&chip);
    assert_eq!((line[0], line[255]), (grey(0x22), grey(0x77)));
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, NO_VDC),
        grey(0x99)
    );
}

#[test]
fn registers_taken_at_clock_zero_and_at_1024() {
    let mut chip = greys();
    palette(&mut chip, 0x21, 0x5588);
    to_visible_start(&mut chip);
    load_uniform(&mut chip, KING2, NO_RAINBOW);
    // CPO1 and the combine bits are read at 1024; enables and priorities were
    // read at 0.
    set(&mut chip, 0x04, 0x0010);
    set(&mut chip, 0x00, 0);
    set(&mut chip, 0x09, 0x0007);
    finish_line(&mut chip, |_| (BG1, NO_VDC));
    assert_eq!(mixed(&chip)[0], grey(0x55));
    assert_eq!(chip.debug_view().latched.pri[1], 0);
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, BG1, NO_VDC),
        Yuv::BLACK
    );

    let mut chip = greys();
    palette(&mut chip, 0x13, 0x6688);
    to_visible_start(&mut chip);
    set(&mut chip, 0x00, ALL | CR_BG_COMBINE);
    finish_line(&mut chip, |_| (BG1, VdcPixel::new(false, 0x83)));
    // (1 << 4) | 3 = 0x13.
    assert_eq!(mixed(&chip)[0], grey(0x66));
}

// ---- Chroma key ----

#[test]
fn chroma_key_covers_direct_rainbow_at_5_mhz() {
    let direct = |y, u, v| RainbowPixel::Direct(Yuv::new(y, u, v));
    let mut chip = greys();
    let show = |chip: &mut Huc6261, pixel| uniform(chip, NO_KING, pixel, NO_VDC, NO_VDC);
    // After reset exactly 00 00 00 is keyed.
    assert_eq!(show(&mut chip, direct(0, 0, 0)), grey(0x0A));
    assert_eq!(show(&mut chip, direct(0, 0, 1)), Yuv::new(0, 0, 1));

    set(&mut chip, 0x0A, 0x6040);
    set(&mut chip, 0x0B, 0x9070);
    set(&mut chip, 0x0C, 0x9070);
    assert_eq!(show(&mut chip, direct(0x40, 0x70, 0x90)), grey(0x0A));
    assert_eq!(show(&mut chip, direct(0x60, 0x90, 0x70)), grey(0x0A));
    for (y, u, v) in [
        (0x3F, 0x80, 0x80),
        (0x61, 0x80, 0x80),
        (0x50, 0x6F, 0x80),
        (0x50, 0x80, 0x91),
    ] {
        assert_eq!(show(&mut chip, direct(y, u, v)), Yuv::new(y, u, v));
    }
    // A palette pixel of a keyed colour stays.
    palette(&mut chip, 3, 0x5088);
    assert_eq!(show(&mut chip, RAIN3), grey(0x50));
    // Maximum below minimum in one range disables the key.
    set(&mut chip, 0x0C, 0x7090);
    assert_eq!(show(&mut chip, direct(0x50, 0x80, 0x80)), grey(0x50));
    set(&mut chip, 0x0C, 0x9070);
    set(&mut chip, 0x00, ALL | CR_DOT_CLOCK_7MHZ);
    assert_eq!(show(&mut chip, direct(0x50, 0x80, 0x80)), grey(0x50));
}

// ---- Cellophane ----

/// `0xC8A6` is Y 200, U 0xA0, V 0x60; `0x646B` is Y 100, U 0x60, V 0xB0.
const UPPER: Yuv = Yuv::new(200, 0xA0, 0x60);
const LOWER: Yuv = Yuv::new(100, 0x60, 0xB0);
/// `UPPER` over `LOWER` with `1A = 0x537`, `1B = 0x351`:
/// Y = 200*5/8 + 100*3/8, U = 32*3/8 - 32*5/8 + 128, V = -32*7/8 + 48/8 + 128.
const BLENDED: Yuv = Yuv::new(162, 120, 106);

fn cellophane(ble: u16) -> Huc6261 {
    let mut chip = greys();
    palette(&mut chip, 1, 0xC8A6);
    palette(&mut chip, 2, 0x646B);
    set(&mut chip, 0x10, 0x537);
    set(&mut chip, 0x11, 0x351);
    set(&mut chip, 0x0E, ble);
    chip
}

#[test]
fn blend_arithmetic() {
    let a = Yuv::new(200, 168, 108);
    let b = Yuv::new(100, 98, 178);
    // Each quotient truncates toward zero: -150/8 = -18, -140/8 = -17.
    assert_eq!(Yuv::blend(a, b, 0x537, 0x351), Yuv::new(162, 125, 117));
    // Coefficients above 8 keep the low byte of the product.
    let wrapped = Yuv::blend(Yuv::new(200, 255, 0), b, 0xFFC, 0);
    assert_eq!(wrapped, Yuv::new(119, 110, 192));
    let high = Yuv::new(200, 255, 255);
    assert_eq!(
        Yuv::blend(high, high, 0x888, 0x888),
        Yuv::new(255, 255, 255)
    );
    let low = Yuv::new(0, 0, 0);
    assert_eq!(Yuv::blend(low, low, 0x888, 0x888), low);
}

#[test]
fn normal_cellophane_needs_a_plane_below() {
    let mut chip = cellophane(0x0001);
    assert_eq!(uniform(&mut chip, KING2, NO_RAINBOW, BG1, NO_VDC), BLENDED);
    assert_eq!(uniform(&mut chip, NO_KING, NO_RAINBOW, BG1, NO_VDC), UPPER);
    // Bit 15 alone does nothing.
    set(&mut chip, 0x0E, BLE_FRONT | 0x0001);
    assert_eq!(uniform(&mut chip, KING2, NO_RAINBOW, BG1, NO_VDC), BLENDED);
    assert_eq!(uniform(&mut chip, NO_KING, NO_RAINBOW, BG1, NO_VDC), UPPER);
}

#[test]
fn blends_chain_upwards() {
    // RAINBOW uses pair 2, half and half.
    let mut chip = cellophane(0x2001);
    palette(&mut chip, 3, 0x2888);
    set(&mut chip, 0x12, 0x444);
    set(&mut chip, 0x13, 0x444);
    // Over (162, 120, 106): Y 20 + 81, U -4 + 128, V -11 + 128.
    assert_eq!(
        uniform(&mut chip, KING2, RAIN3, BG1, NO_VDC),
        Yuv::new(101, 124, 117)
    );
}

#[test]
fn sprite_bank_without_its_spbl_bit_is_opaque() {
    let mut chip = cellophane(0x0004);
    palette(&mut chip, 0x24, 0xC8A6);
    let sprite = VdcPixel::new(true, 0x24);
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, sprite),
        BLENDED
    );
    set(&mut chip, 0x0F, !(1 << 2));
    assert_eq!(uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, sprite), UPPER);
}

#[test]
fn back_cellophane_uses_the_fixed_colour_as_base() {
    let mut chip = cellophane(BLE_FIXED_COLOR | 0x0001);
    set(&mut chip, 0x0D, 0x646B);
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, BG1, NO_VDC),
        BLENDED
    );
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, NO_VDC, NO_VDC),
        LOWER
    );
    // A plane that does not blend replaces the base.
    let king = KingPixel::Indexed {
        bg: KingBg::Bg0,
        index: 3,
    };
    assert_eq!(
        uniform(&mut chip, king, NO_RAINBOW, NO_VDC, NO_VDC),
        grey(0x33)
    );
}

#[test]
fn front_cellophane_blends_the_fixed_colour_over_everything() {
    let mut chip = cellophane(BLE_FIXED_COLOR | BLE_FRONT);
    set(&mut chip, 0x0D, 0xC8A6);
    assert_eq!(
        uniform(&mut chip, KING2, NO_RAINBOW, NO_VDC, NO_VDC),
        BLENDED
    );
    // Over 00 80 80, not palette[0]: Y 125, U 12 + 128, V -28 + 128.
    assert_eq!(
        uniform(&mut chip, NO_KING, NO_RAINBOW, NO_VDC, NO_VDC),
        Yuv::new(125, 140, 100)
    );
}

#[test]
fn nothing_blends_at_7_mhz() {
    for ble in [
        0x0001,
        BLE_FIXED_COLOR | 0x0001,
        BLE_FIXED_COLOR | BLE_FRONT,
    ] {
        let mut chip = cellophane(ble);
        set(&mut chip, 0x00, ALL | CR_DOT_CLOCK_7MHZ);
        assert_eq!(uniform(&mut chip, KING2, NO_RAINBOW, BG1, NO_VDC), UPPER);
        assert_eq!(
            uniform(&mut chip, NO_KING, NO_RAINBOW, NO_VDC, NO_VDC),
            grey(0x0A)
        );
    }
}

// ---- Output ----

#[test]
fn seven_mhz_samples_dots_by_three_and_layers_by_four() {
    let mut chip = greys();
    set(&mut chip, 0x00, ALL | CR_DOT_CLOCK_7MHZ);
    to_visible_start(&mut chip);
    finish_line(&mut chip, |n| (if n % 2 == 0 { BG1 } else { SPR4 }, NO_VDC));
    let line = mixed(&chip);
    assert_eq!(line.len(), 1024);
    assert_eq!(line[..3], [grey(0x11); 3]);
    assert_eq!(line[3..6], [grey(0x44); 3]);
    assert_eq!(line[6], grey(0x11));
    // Dot 341 may arrive after clock 1024; dot 340 then lasts to the end.
    let last = if chip.debug_view().vdc_dots == 342 {
        0x44
    } else {
        0x11
    };
    assert_eq!(line[1023], grey(last));

    to_visible_start(&mut chip);
    let mut king = [NO_KING; 256];
    king[0] = KING2;
    king[1] = KingPixel::Indexed {
        bg: KingBg::Bg0,
        index: 3,
    };
    chip.load_layers(&king, &[NO_RAINBOW; 256]);
    finish_line(&mut chip, |_| (NO_VDC, NO_VDC));
    let line = mixed(&chip);
    assert_eq!(line[..4], [grey(0x22); 4]);
    assert_eq!(line[4..8], [grey(0x33); 4]);
    assert_eq!(line[8], grey(0x0A));
}

#[derive(Default)]
struct Spans(Vec<(u16, u64, u64, usize, PixelCode)>);

impl FrameSink for Spans {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0
            .push((span.raster, span.start, span.period, codes.len(), codes[0]));
    }
}

#[test]
fn only_visible_rasters_are_emitted() {
    const TAG: u32 = 20 << 24;
    for (cr, samples, period) in [(0, 256, 4928), (CR_DOT_CLOCK_7MHZ, 1024, 1232)] {
        let mut chip = greys();
        set(&mut chip, 0x00, ALL | cr);
        to_field(&mut chip);
        let mut sink = Spans::default();
        loop {
            run_to(&mut chip, |_, line| line == LineEvent::HBlank);
            let origin = u64::from(chip.raster()) * 1_681_680;
            assert!(chip.emit_line(TAG, origin, 1232, &mut ()).is_none());
            let format = chip.emit_line(TAG, origin, 1232, &mut sink);
            assert_eq!(format.is_some(), chip.visible_raster());
            if chip.raster() == 262 {
                break;
            }
        }
        assert_eq!(sink.0.len(), 240);
        for (raster, span) in (22..).zip(&sink.0) {
            let code = PixelCode(TAG | 0x000A_8080);
            let origin = u64::from(raster) * 1_681_680;
            assert_eq!(*span, (raster, origin, period, samples, code));
        }
    }
}

#[test]
fn yuv_to_rgb() {
    assert_eq!(grey(77).to_rgb(), [77; 3]);
    assert_eq!(Yuv::new(100, 128, 255).to_rgb(), [244, 27, 100]);
    assert_eq!(Yuv::new(100, 255, 128).to_rgb(), [100, 50, 255]);
    assert_eq!(Yuv::new(200, 0, 0).to_rgb(), [55, 255, 0]);
}

// ---- State ----

fn synced(instance: u64) -> Synced<Huc6261> {
    Synced::new(
        Huc6261::new(),
        NonZeroU64::new(instance).unwrap(),
        &MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

#[test]
fn state_round_trips_inside_a_line() {
    let mut machine = synced(1);
    let chip = &mut machine.sys;
    palette(chip, 1, 0xC8A6);
    palette(chip, 2, 0x646B);
    set(chip, 0x00, ALL);
    set(chip, 0x0E, 0x0001);
    set(chip, 0x10, 0x537);
    set(chip, 0x11, 0x351);
    to_visible_start(chip);
    load_uniform(chip, KING2, NO_RAINBOW);
    while chip.debug_view().vdc_dots < 100 {
        if chip.step().dot {
            chip.vdc_dot(BG1, NO_VDC);
        }
    }

    let mut slot = Slot::new(&machine, Huc6261State::RESET);
    save(&mut machine, &mut slot).unwrap();
    let mut bytes = vec![0; size_bound(&machine)];
    let mut scratch = Scratch::new(Huc6261State::RESET);
    encode(&machine, Form::Positional, &mut bytes, &mut scratch).unwrap();
    let view = machine.sys.debug_view();

    let finish = |chip: &mut Huc6261| {
        finish_line(chip, |_| (BG1, NO_VDC));
        mixed(chip)
    };
    let expected = finish(&mut machine.sys);
    assert_eq!(expected[0], BLENDED);

    machine.sys.reset();
    load(&mut machine, &mut slot).unwrap();
    assert_eq!(machine.sys.debug_view(), view);
    assert_eq!(finish(&mut machine.sys), expected);

    let mut other = synced(2);
    decode(&mut other, Form::Positional, &bytes, &mut scratch).unwrap();
    assert_eq!(other.sys.debug_view(), view);
    assert_eq!(finish(&mut other.sys), expected);
}

#[test]
fn impossible_scalars_are_rejected() {
    let good = Huc6261State::RESET;
    assert_eq!(Huc6261::validate(&good, &()), Ok(()));
    let mut short = good;
    short.odd_field = true;
    short.raster = 262;
    let mut stuck = good;
    stuck.dot_countdown = 0;
    let mut wide = good;
    wide.regs.pri[0] = 0x0888;
    for bad in [short, stuck, wide] {
        assert_eq!(Huc6261::validate(&bad, &()), Err(StateError::InvalidScalar));
    }
}

#[test]
fn reset_clears_state_and_palette() {
    let mut chip = greys();
    to_visible_start(&mut chip);
    chip.reset();
    assert_eq!(chip.s, Huc6261State::RESET);
    assert_eq!(chip.peek_palette(1), 0);
}
