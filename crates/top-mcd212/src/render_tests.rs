// SPDX-License-Identifier: MPL-2.0
//! Tests of the line renderer against the published formats and equations.

use crate::Mcd212;
use crate::beam::Line;
use crate::program::Area;
use crate::regs::{self, Channel};
use crate::render::{EXTERNAL_VIDEO, LINE_PIXELS, Region, regions};

const DCR1: u32 = 0x004f_fff2;
const BLACK: u32 = 0x0010_1010;
/// Weights at their maximum still scale by 63/64 (U-4622).
const FULL: u8 = 63;

/// Coding codes: plane B in bits 11-8, plane A in 3-0.
const A_CLUT8: u32 = 0x01;
const A_CLUT7: u32 = 0x03;
const A_CLUT77: u32 = 0x04;
const A_DYUV: u32 = 0x05;
const A_CLUT4: u32 = 0x0b;
const B_CLUT7: u32 = 0x300;
const B_RGB555: u32 = 0x100;

/// Transparency codes: never, for both planes.
const OPAQUE: u32 = 0x0808;
/// Plane B always transparent, plane A never.
const ONLY_A: u32 = 0x0008;
const ONLY_B: u32 = 0x0800;

struct Fixture {
    chip: Mcd212,
}

impl Fixture {
    /// 30 MHz, 50 Hz, display on, no control programs, full weights, a table
    /// whose entry `n` is a colour made from `n`.
    fn new(coding: u32, transparency: u32) -> Self {
        Self::with_format(regs::DCR_CF, 0, coding, transparency)
    }

    fn with_format(dcr1: u16, csr1: u16, coding: u32, transparency: u32) -> Self {
        let mut chip = Mcd212::new();
        chip.write_word(DCR1, dcr1 | regs::DCR_DE);
        chip.write_word(0x004f_fff0, csr1);
        let mut fixture = Self { chip };
        for entry in 0..=u8::MAX {
            fixture.one(0xc300_0000 | u32::from(entry >> 6));
            let code = 0x80 | u32::from(entry & 0x3f);
            fixture.one((code << 24) | color(entry));
        }
        fixture.one(0xc000_0000 | coding);
        fixture.one(0xc100_0000 | transparency);
        fixture.one(0xdb00_0000 | u32::from(FULL));
        fixture.two(0xdc00_0000 | u32::from(FULL));
        while !matches!(fixture.chip.line(), Line::Active(_)) {
            fixture.next_line();
        }
        fixture
    }

    fn one(&mut self, word: u32) {
        self.chip.execute(Channel::One, Area::Dca, word);
    }

    fn two(&mut self, word: u32) {
        self.chip.execute(Channel::Two, Area::Dca, word);
    }

    fn next_line(&mut self) {
        let left = self.chip.clk_to_line();
        self.chip.advance(left, |_, _| 0);
    }

    fn draw(&mut self, fetch: impl Fn(Channel, u32) -> u8) -> [u32; LINE_PIXELS] {
        let mut out = [0; LINE_PIXELS];
        let width = self.chip.draw_line(fetch, &mut out);
        assert!(width.is_some());
        out
    }
}

/// Table entry `n`: distinct, and exact in six bits.
fn color(entry: u8) -> u32 {
    let entry = u32::from(entry);
    0x0000_4040 | ((entry & 0xf0) << 16) | ((entry & 0x0f) << 10) | ((entry & 0x80) >> 2)
}

/// The colour after the weight `weight` of one plane over black.
fn weighed(color: u32, weight: u8) -> u32 {
    let [_, r, g, b] = color.to_be_bytes();
    let scale = |c: u8| {
        let value = (i32::from(c) - 16) * i32::from(weight);
        u8::try_from(value.div_euclid(64) + 16).expect("a level")
    };
    u32::from_be_bytes([0, scale(r), scale(g), scale(b)])
}

fn shown(entry: u8) -> u32 {
    weighed(color(entry), FULL)
}

/// The low byte of an address, for tests that look at the byte order.
fn ramp(_: Channel, address: u32) -> u8 {
    address.to_be_bytes()[3]
}

#[test]
fn table_entries_are_distinct() {
    for a in 0..=u8::MAX {
        for b in 0..a {
            assert_ne!(color(a), color(b), "{a} {b}");
        }
    }
}

#[test]
fn clut_methods_and_their_banks() {
    /// The table entry that a coded byte selects.
    type Entry = fn(u8) -> u8;
    let cases: [(u32, u32, Entry); 5] = [
        (A_CLUT8, ONLY_A, |byte| byte),
        (A_CLUT7, ONLY_A, |byte| byte & 0x7f),
        (A_CLUT77, ONLY_A, |byte| byte & 0x7f),
        (A_CLUT77 | 0x40_0000, ONLY_A, |byte| byte | 0x80),
        (B_CLUT7, ONLY_B, |byte| byte | 0x80),
    ];
    for (coding, transparency, entry) in cases {
        let out = Fixture::new(coding, transparency).draw(ramp);
        for (byte, pair) in (0..384_u32).zip(out.chunks_exact(2)) {
            let expected = shown(entry(ramp(Channel::One, byte)));
            assert_eq!(pair, [expected; 2], "{coding:x} {byte}");
        }
    }
}

#[test]
fn clut4_shows_two_pixels_per_byte() {
    for (coding, transparency, base) in [(A_CLUT4, ONLY_A, 0), (0xb00, ONLY_B, 0x80)] {
        let out = Fixture::new(coding, transparency).draw(|_, _| 0x5a);
        for pair in out.chunks_exact(2) {
            assert_eq!(pair, [shown(base | 5), shown(base | 0xa)]);
        }
    }
}

#[test]
fn address_counters_run_on_and_restart_each_field() {
    let mut fixture = Fixture::new(A_CLUT8, ONLY_A);
    fixture.chip.write_word(0x004f_fff4, 0x1000);
    let first = |fixture: &mut Fixture| {
        let seen = core::cell::Cell::new(None);
        fixture.draw(|_, address| {
            if seen.get().is_none() {
                seen.set(Some(address));
            }
            0
        });
        seen.get()
    };
    // The write takes effect with the next field.
    assert_eq!(first(&mut fixture), Some(0));
    fixture.next_line();
    assert_eq!(first(&mut fixture), Some(384));
    fixture.next_line();
    fixture.one(0x4000_2001);
    assert_eq!(first(&mut fixture), Some(0x2001));
    fixture.next_line();
    assert_eq!(first(&mut fixture), Some(0x2001 + 384));
    fixture.chip.write_word(0x004f_fff4, 0x1000);
    fixture.next_line();
    while fixture.chip.line() != Line::Active(0) {
        fixture.next_line();
    }
    assert_eq!(first(&mut fixture), Some(0x1000));
}

/// Runs of both methods: a program of bytes and the pixels it gives.
fn run_length(coding: u32, bytes: &[u8]) -> ([u32; LINE_PIXELS], u32) {
    let mut fixture = Fixture::new(coding, ONLY_A);
    fixture.chip.write_word(0x004f_fff8, 0x0200);
    let last = core::cell::Cell::new(0);
    let out = fixture.draw(|_, address| {
        last.set(address);
        bytes[address as usize]
    });
    (out, last.get())
}

#[test]
fn rl7_runs() {
    let (out, last) = run_length(A_CLUT7, &[0x05, 0x86, 3, 0x07, 0x88, 0]);
    let expected = [5, 6, 6, 6, 7].map(shown);
    for (pair, color) in out.chunks_exact(2).zip(expected) {
        assert_eq!(pair, [color; 2]);
    }
    assert!(out[10..].iter().all(|&pixel| pixel == shown(8)));
    assert_eq!(last, 5);
}

#[test]
fn rl7_run_past_the_line_is_cut() {
    // 255 + 255 pixels on a line of 384: the next line starts after them.
    let (out, last) = run_length(A_CLUT7, &[0x81, 255, 0x82, 255, 0x03]);
    assert_eq!(out[509], shown(1));
    assert_eq!(out[510], shown(2));
    assert_eq!(out[767], shown(2));
    assert_eq!(last, 3);
}

#[test]
fn rl3_runs_on_pairs() {
    let (out, _) = run_length(A_CLUT4, &[0x2b, 0xc5, 2, 0x91, 0]);
    let expected = [2, 3, 4, 5, 4, 5, 1, 1].map(shown);
    assert_eq!(out[..8], expected);
}

#[test]
fn mosaic_file_repeats_bytes() {
    for (code, factor) in [(0_u16, 2_usize), (1, 4), (2, 8), (3, 16)] {
        for coding in [A_CLUT8, A_CLUT4] {
            let mut fixture = Fixture::new(coding, ONLY_A);
            fixture.chip.write_word(0x004f_fff8, 0x0300 | (code << 10));
            let out = fixture.draw(ramp);
            for (byte, group) in (0_u8..).zip(out.chunks(factor * 2)) {
                let pair = if coding == A_CLUT8 {
                    [shown(byte); 2]
                } else {
                    [shown(byte >> 4), shown(byte & 0xf)]
                };
                assert!(group.chunks_exact(2).all(|shown| shown == pair));
            }
        }
    }
}

#[test]
fn dyuv_deltas_and_interpolation() {
    let mut fixture = Fixture::new(A_DYUV, ONLY_A);
    fixture.one(0xca64_8080);
    // dU = 4, dY = 1, dV = 0, dY = 4; then dU = -4, the rest zero.
    let out = fixture.draw(|_, address| match address {
        0 => 0x21,
        1 => 0x02,
        2 => 0xe0,
        _ => 0,
    });
    let pixel = |y: i32, u: i32| {
        let level = |value: i32| u8::try_from(value & !1).expect("a level");
        let rgb = [
            level(y),
            level(y + (-86 * (u - 128)).div_euclid(256)),
            level(y + (444 * (u - 128)).div_euclid(256)),
        ];
        weighed(u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]), FULL)
    };
    // U: 132, then the mean of 132 and 128, then 128 to the end.
    let expected = [pixel(101, 132), pixel(105, 130), pixel(105, 128)];
    for (pair, expected) in out.chunks_exact(2).zip(expected) {
        assert_eq!(pair, [expected; 2]);
    }
    assert_eq!(out[767], pixel(105, 128));
}

#[test]
fn rgb555_takes_a_byte_from_each_channel() {
    let mut fixture = Fixture::new(B_RGB555 | A_CLUT8, ONLY_B);
    let out = fixture.draw(|channel, address| match (channel, address & 1) {
        (Channel::One, 0) => 0x7c,
        (Channel::Two, 1) => 0x1f,
        _ => 0,
    });
    let red = weighed(0x00f8_0000, FULL);
    let blue = weighed(0x0000_00f8, FULL);
    assert_eq!(out[..4], [red, red, blue, blue]);
}

#[test]
fn rgb555_transparency_bit() {
    // Plane A is off and disabled; plane B hides where the bit is 1.
    let mut fixture = Fixture::new(B_RGB555, 0x0200);
    fixture.one(0xd800_000f);
    let out = fixture.draw(|channel, address| match channel {
        Channel::One if address & 1 == 0 => 0x80,
        _ => 0,
    });
    assert_eq!(out[0], 0x00e6_e6e6);
    assert_eq!(out[2], weighed(0, FULL));
}

#[test]
fn pixel_hold_counts_pixels_of_the_plane() {
    // Three normal pixels are six positions, three CLUT4 pixels are three.
    for (coding, positions) in [(A_CLUT8, 6), (A_CLUT4, 3)] {
        let plain = Fixture::new(coding, ONLY_A).draw(ramp);
        let mut fixture = Fixture::new(coding, ONLY_A);
        fixture.one(0xd980_0003);
        let held = fixture.draw(ramp);
        for (x, &pixel) in held.iter().enumerate() {
            assert_eq!(pixel, plain[x - x % positions], "{x}");
        }
        // Without the enable bit, or with the reserved 0, nothing is held.
        for word in [0xd900_0003, 0xd980_0000, 0xd980_0001] {
            fixture = Fixture::new(coding, ONLY_A);
            fixture.one(word);
            assert_eq!(fixture.draw(ramp), plain);
        }
    }
}

#[test]
fn colour_key_shows_the_plane_behind() {
    let mut fixture = Fixture::new(A_CLUT7 | B_CLUT7, 0x0801);
    fixture.one(0xc400_0000 | color(3));
    let out = fixture.draw(|channel, address| match channel {
        Channel::One => 2 + (address & 1) as u8,
        Channel::Two => 9,
    });
    // Opaque pixels of both planes are added, transparent ones are black.
    assert_eq!(out[2], shown(0x89));
    let sum = |shift: u32| {
        let part = |color: u32| (color >> shift) & 0xff;
        (part(shown(2)) + part(shown(0x89)) - 16).min(255) << shift
    };
    assert_eq!(out[0], sum(16) | sum(8) | sum(0));
}

#[test]
fn front_plane_hides_the_other_without_mixing() {
    let picture = |channel: Channel, _: u32| if channel == Channel::One { 2 } else { 9 };
    for (order, front) in [(0, 2), (1, 0x89)] {
        let mut fixture = Fixture::new(A_CLUT7 | B_CLUT7, 0x80_0000 | OPAQUE);
        fixture.one(0xc200_0000 | order);
        assert!(fixture.draw(picture).iter().all(|&p| p == shown(front)));
    }
    // A transparent front plane shows the back one.
    let mut fixture = Fixture::new(A_CLUT7 | B_CLUT7, 0x80_0000 | ONLY_B);
    assert!(fixture.draw(picture).iter().all(|&p| p == shown(0x89)));
}

#[test]
fn weights_zero_and_middle() {
    for weight in [0, 32] {
        let mut fixture = Fixture::new(A_CLUT8, ONLY_A);
        fixture.one(0xdb00_0000 | u32::from(weight));
        let out = fixture.draw(|_, _| 0x37);
        assert_eq!(out, [weighed(color(0x37), weight); LINE_PIXELS]);
        assert_eq!(weight == 0, out[0] == BLACK);
    }
}

#[test]
fn backdrop_ignores_weights_and_marks_external_video() {
    let mut fixture = Fixture::new(0, 0);
    fixture.one(0xd800_0003);
    assert_eq!(fixture.draw(ramp), [0x0010_7a7a; LINE_PIXELS]);
    fixture.one(0xc004_0000);
    let marked = 0x0010_7a7a | EXTERNAL_VIDEO;
    assert_eq!(fixture.draw(ramp), [marked; LINE_PIXELS]);
    // A plane that is off but not transparent is black, not backdrop.
    fixture.one(0xc100_0008);
    assert_eq!(fixture.draw(ramp), [BLACK; LINE_PIXELS]);
}

/// The regions of a line for a set of matte registers.
fn regions_of(coding: u32, mattes: &[(u32, u32)]) -> ([Region; 9], usize) {
    let mut fixture = Fixture::new(coding, OPAQUE);
    for &(index, matte) in mattes {
        fixture.one(((0xd0 + index) << 24) | matte);
    }
    let mut found = [Region {
        end: 0,
        flags: [false; 2],
        weights: [0; 2],
    }; 9];
    let mut count = 0;
    regions(fixture.chip.state(), LINE_PIXELS, |region| {
        found[count] = region;
        count += 1;
    });
    (found, count)
}

/// Matte fields: operation, flag select, weight, position.
const fn matte(op: u32, flag: u32, weight: u32, x: u32) -> u32 {
    (op << 20) | (flag << 16) | (weight << 10) | x
}

const fn region(end: usize, flags: [bool; 2], weights: [u8; 2]) -> Region {
    Region {
        end,
        flags,
        weights,
    }
}

#[test]
fn every_matte_operation() {
    let mattes = [
        (0, matte(9, 0, 1, 10)),
        (1, matte(9, 1, 2, 20)),
        (2, matte(8, 0, 3, 30)),
        (3, matte(4, 0, 4, 40)),
        (4, matte(6, 0, 5, 50)),
        (5, matte(0xc, 1, 6, 60)),
        (6, matte(0xf, 0, 7, 70)),
        (7, matte(0xe, 0, 8, 80)),
    ];
    let expected = [
        region(10, [false, false], [63, 63]),
        region(20, [true, false], [63, 63]),
        region(30, [true, true], [63, 63]),
        region(40, [false, true], [63, 63]),
        region(50, [false, true], [4, 63]),
        region(60, [false, true], [4, 5]),
        region(70, [false, false], [6, 5]),
        region(80, [true, false], [6, 7]),
        region(768, [false, false], [6, 8]),
    ];
    assert_eq!(regions_of(0, &mattes), (expected, 9));
}

#[test]
fn split_mattes_act_together_and_ignore_the_flag_bit() {
    let mattes = [
        (0, matte(9, 1, 0, 100)),
        (4, matte(9, 0, 0, 100)),
        (5, matte(8, 0, 0, 200)),
    ];
    let (found, count) = regions_of(0x08_0000, &mattes);
    let expected = [
        region(100, [false, false], [63, 63]),
        region(200, [true, true], [63, 63]),
        region(768, [true, false], [63, 63]),
    ];
    assert_eq!(found[..count], expected);
}

#[test]
fn a_matte_out_of_order_or_an_end_stops_the_sequence() {
    let set = matte(9, 0, 0, 100);
    for second in [matte(8, 0, 0, 100), matte(8, 0, 0, 50), matte(0, 0, 0, 200)] {
        let mattes = [(0, set), (1, second), (2, matte(8, 0, 0, 300))];
        let (found, count) = regions_of(0, &mattes);
        let expected = [
            region(100, [false; 2], [63, 63]),
            region(768, [true, false], [63, 63]),
        ];
        assert_eq!(found[..count], expected);
    }
}

#[test]
fn a_matte_at_the_left_edge_leaves_no_empty_region() {
    let (found, count) = regions_of(0, &[(0, matte(9, 0, 0, 0))]);
    assert_eq!(found[..count], [region(768, [true, false], [63, 63])]);
}

#[test]
fn a_matte_cuts_a_hole_in_a_plane() {
    // Plane A is transparent inside flag 0; the backdrop is blue.
    let mut fixture = Fixture::new(A_CLUT8, 0x0003);
    fixture.one(0xd800_0009);
    fixture.one(0xd000_0000 | matte(9, 0, 0, 101));
    fixture.one(0xd100_0000 | matte(8, 0, 0, 303));
    let out = fixture.draw(|_, _| 1);
    for (x, &pixel) in out.iter().enumerate() {
        let hole = (101..303).contains(&x);
        assert_eq!(pixel, if hole { 0x0010_10e6 } else { shown(1) }, "{x}");
    }
}

#[test]
fn line_width_per_format() {
    use regs::{CSR1W_ST, DCR_CF, DCR_FD};
    // DCR1, CSR1W, width, masked, bytes read.
    let formats = [
        (DCR_CF, 0, 768, 0, 384),
        (DCR_CF, CSR1W_ST, 768, 24, 360),
        (0, 0, 720, 0, 360),
        (0, CSR1W_ST, 720, 0, 384),
        (DCR_CF | DCR_FD, CSR1W_ST, 768, 24, 360),
    ];
    for (dcr1, csr1, width, masked, bytes) in formats {
        let mut fixture = Fixture::with_format(dcr1, csr1, A_CLUT8, ONLY_A);
        let mut out = [0; LINE_PIXELS];
        let mut read = 0;
        let drawn = fixture.chip.draw_line(
            |_, _| {
                read += 1;
                7
            },
            &mut out,
        );
        assert_eq!((drawn, read), (Some(width), bytes));
        let blank = if dcr1 & DCR_FD == 0 { BLACK } else { 0 };
        assert!(out[..masked].iter().all(|&pixel| pixel == blank));
        assert!(out[width - masked..width].iter().all(|&p| p == blank));
        let picture = &out[masked..width - masked];
        assert!(picture.iter().all(|&pixel| pixel == shown(7)));
    }
}

#[test]
fn nothing_is_drawn_in_retrace_or_with_the_display_off() {
    let mut chip = Mcd212::new();
    let mut out = [1; LINE_PIXELS];
    assert_eq!(chip.draw_line(|_, _| 0, &mut out), None);
    assert_eq!(out, [1; LINE_PIXELS]);
    let mut fixture = Fixture::new(A_CLUT8, ONLY_A);
    fixture.chip.write_word(DCR1, regs::DCR_CF);
    assert_eq!(fixture.draw(|_, _| 1), [BLACK; LINE_PIXELS]);
}

/// A cursor at column 3, line 0, with the pattern of row 0 given.
fn cursor(control: u32, pattern: u32) -> Fixture {
    let mut fixture = Fixture::new(0, 0);
    fixture.one(0xcd00_0003);
    fixture.one(0xcf00_0000 | pattern);
    fixture.one(0xce80_0000 | control);
    fixture
}

#[test]
fn cursor_resolution_and_position() {
    let red = 0x00e6_1010;
    let out = cursor(0x000c, 0x8001).draw(ramp);
    let lit = |x: usize| [3, 4, 33, 34].contains(&x);
    for (x, &pixel) in out.iter().enumerate() {
        assert_eq!(pixel, if lit(x) { red } else { BLACK }, "{x}");
    }
    let out = cursor(0x800c, 0x8001).draw(ramp);
    for (x, &pixel) in out.iter().enumerate() {
        assert_eq!(pixel == red, x == 3 || x == 18, "{x}");
    }
}

#[test]
fn cursor_is_cut_at_the_right_edge_and_ends_after_sixteen_lines() {
    let mut fixture = cursor(0x800f, 0xffff);
    fixture.one(0xcd00_2000 | 0x2f8);
    // Line 0 and 1 are above the cursor; its first row is on line 2.
    for line in 0..20 {
        let out = fixture.draw(ramp);
        let lit = out.iter().filter(|&&pixel| pixel != BLACK).count();
        assert_eq!(lit, if line == 2 { 8 } else { 0 }, "{line}");
        fixture.next_line();
    }
}

#[test]
fn cursor_blink_periods() {
    /// Whether the cursor pixel shows `color` for each of the next fields.
    fn fields(control: u32, on: u32, off: u32) {
        let mut fixture = cursor(control, 0x8000);
        for field in 0..72 {
            // CON = 1 and COF = 2: on for 12 fields, off for 24.
            let expected = if field % 36 < 12 { on } else { off };
            assert_eq!(fixture.draw(ramp)[3], expected, "{field}");
            fixture.next_line();
            while fixture.chip.line() != Line::Active(0) {
                fixture.next_line();
            }
        }
    }
    let periods = (1 << 19) | (2 << 16);
    fields(periods | 0xb, 0x0010_e6e6, BLACK);
    // The complement of cyan is red, at the same intensity.
    fields(periods | 0x40_0000 | 0xb, 0x0010_e6e6, 0x00e6_1010);
    // No off period: always on.
    fields((1 << 19) | 0xb, 0x0010_e6e6, 0x0010_e6e6);
}
