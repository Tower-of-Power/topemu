// SPDX-License-Identifier: MPL-2.0
//! Command lists written from the VDP1 User's Manual (ST-013-R3-061694).

use super::draw::Step;
use super::*;

const END: u16 = 0x8000;

/// Table words with the lower right system clipping corner of 320 x 224.
pub(super) const CLIP_320: [u16; 16] = [9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 319, 223, 0, 0, 0, 0];

pub(super) fn put(chip: &mut Vdp1, address: u32, words: &[u16]) {
    for (at, word) in (address..).step_by(2).zip(words) {
        assert!(chip.write_vram(at, &word.to_be_bytes()));
    }
}

/// Load the tables from address 0, an END after them, and run the list.
pub(super) fn run(chip: &mut Vdp1, tables: &[[u16; 16]]) {
    let mut address = 0;
    for table in tables {
        put(chip, address, table);
        address += 0x20;
    }
    put(chip, address, &[END]);
    chip.write(reg::PTMR, 1);
    for _ in 0..=tables.len() {
        chip.step_list();
    }
    assert!(!chip.state().drawing);
}

/// A normal sprite of 8 x `height` pixels at (`x`, `y`), pattern at `1000h`.
pub(super) fn sprite(ctrl: u16, pmod: u16, colr: u16, height: u16, x: u16, y: u16) -> [u16; 16] {
    let mut table = [0; 16];
    table[0] = ctrl;
    table[2] = pmod;
    table[3] = colr;
    table[4] = 0x1000 / 8;
    table[5] = 1 << 8 | height;
    table[6] = x;
    table[7] = y;
    table
}

/// `COUNT` 16-bit pixels of the draw buffer from (`x`, `y`).
pub(super) fn pixels<const COUNT: usize>(chip: &Vdp1, x: usize, y: usize) -> [u16; COUNT] {
    let row = &chip.draw_buffer()[y * 1024 + x * 2..];
    core::array::from_fn(|at| u16::from_be_bytes([row[at * 2], row[at * 2 + 1]]))
}

#[test]
fn the_walk_follows_every_jump_mode() {
    let mut chip = Vdp1::new(Config);
    // 00: skip next. 20: skip assign to 80. 80: skip call to 100.
    // 100: skip return to A0. A0: end.
    put(&mut chip, 0x00, &[0x4000]);
    put(&mut chip, 0x20, &[0x5000, 0x80 / 8]);
    put(&mut chip, 0x80, &[0x6000, 0x100 / 8]);
    put(&mut chip, 0x100, &[0x7000]);
    put(&mut chip, 0xA0, &[END]);
    assert_eq!(chip.step_list(), Step::Idle);
    chip.write(reg::PTMR, 1);
    for address in [0x00, 0x20, 0x80, 0x100] {
        assert_eq!(chip.step_list(), Step::Skipped);
        assert_eq!(chip.read(reg::COPR), Some(address / 8));
        assert_eq!(chip.read(reg::EDSR), Some(0));
    }
    assert_eq!(chip.step_list(), Step::Ended);
    assert_eq!(chip.read(reg::COPR), Some(0xA0 / 8));
    assert_eq!(chip.read(reg::EDSR), Some(edsr::CEF));
    assert_eq!(chip.step_list(), Step::Idle);
}

#[test]
fn a_frame_change_moves_the_end_flag_and_the_last_address() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0, &[0x4000]);
    put(&mut chip, 0x20, &[END]);
    chip.write(reg::PTMR, 2);
    chip.change_frame();
    assert_eq!(chip.state().draw_buffer, 1);
    chip.step_list();
    chip.step_list();
    chip.change_frame();
    assert_eq!(chip.read(reg::EDSR), Some(edsr::BEF));
    assert_eq!(chip.read(reg::LOPR), Some(4));
    // The list started again and did not reach its end in this frame.
    chip.step_list();
    chip.change_frame();
    assert_eq!(chip.read(reg::EDSR), Some(0));
    assert_eq!(chip.read(reg::LOPR), Some(0));
}

#[test]
fn a_write_to_endr_stops_the_list_without_the_end_flag() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0, &[0x4000]);
    chip.write(reg::PTMR, 1);
    chip.step_list();
    chip.write(reg::ENDR, 0);
    assert_eq!(chip.step_list(), Step::Idle);
    assert_eq!(chip.read(reg::EDSR), Some(0));
}

#[test]
fn a_bank_sprite_skips_transparent_pixels_and_stops_at_the_second_end_code() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x1000, &[0x10F2, 0xF345]);
    run(&mut chip, &[CLIP_320, sprite(0, 0, 0x1230, 1, 4, 2)]);
    assert_eq!(pixels::<8>(&chip, 4, 2), [0x1231, 0, 0, 0x1232, 0, 0, 0, 0]);
    // ECD and SPD: every code is a colour.
    run(&mut chip, &[CLIP_320, sprite(0, 0x00C0, 0x1230, 1, 4, 2)]);
    assert_eq!(
        pixels::<8>(&chip, 4, 2),
        [
            0x1231, 0x1230, 0x123F, 0x1232, 0x123F, 0x1233, 0x1234, 0x1235
        ]
    );
}

#[test]
fn the_direction_bits_mirror_the_pattern() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x1000, &[0x1234, 0x5678, 0x9ABC, 0xDE11]);
    run(&mut chip, &[CLIP_320, sprite(0x30, 0, 0, 2, 0, 0)]);
    assert_eq!(pixels::<8>(&chip, 0, 0), [1, 1, 14, 13, 12, 11, 10, 9]);
    assert_eq!(pixels::<8>(&chip, 0, 1), [8, 7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn each_colour_mode_forms_its_colour() {
    let first = |mode: u16, colr: u16, pattern: u16| {
        let mut chip = Vdp1::new(Config);
        put(&mut chip, 0x1000, &[pattern]);
        put(&mut chip, 0x2000, &[0, 0, 0, 0x7C1F]);
        run(&mut chip, &[CLIP_320, sprite(0, mode << 3, colr, 1, 0, 0)]);
        pixels::<1>(&chip, 0, 0)[0]
    };
    assert_eq!(first(0, 0xFFFF, 0x3000), 0xFFF3);
    assert_eq!(first(1, 0x2000 / 8, 0x3000), 0x7C1F);
    assert_eq!(first(2, 0x1000, 0xC500), 0x1005);
    assert_eq!(first(3, 0x1000, 0xC500), 0x1045);
    assert_eq!(first(4, 0x1000, 0xC500), 0x10C5);
    assert_eq!(first(5, 0, 0x801F), 0x801F);
    assert_eq!(first(5, 0, 0x7FFF), 0);
    assert_eq!(first(6, 0, 0x1234), 0);
}

#[test]
fn local_coordinates_move_parts_and_clipping_cuts_them() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x1000, &[0x1111, 0x1111]);
    let mut local = [0; 16];
    local[0] = 10;
    local[6] = 316;
    local[7] = 0xFFFF;
    // Two lines from y = -1: only the second is on the screen.
    run(&mut chip, &[CLIP_320, local, sprite(0, 0xC0, 0, 2, 0, 0)]);
    assert_eq!(pixels::<6>(&chip, 316, 0), [0; 6]);
    put(&mut chip, 0x1000, &[0x1111, 0x1111, 0x2222, 0x2222]);
    run(&mut chip, &[CLIP_320, local, sprite(0, 0xC0, 0, 2, 0, 0)]);
    assert_eq!(pixels::<6>(&chip, 316, 0), [2, 2, 2, 2, 0, 0]);
}

#[test]
fn user_clipping_draws_inside_or_outside_its_rectangle() {
    let mut user = [0; 16];
    user[0] = 8;
    user[6] = 2;
    user[10] = 4;
    user[11] = 10;
    let draw = |pmod: u16| {
        let mut chip = Vdp1::new(Config);
        put(&mut chip, 0x1000, &[0x1111, 0x1111]);
        run(&mut chip, &[CLIP_320, user, sprite(0, pmod, 0, 1, 0, 0)]);
        pixels::<8>(&chip, 0, 0)
    };
    assert_eq!(draw(0), [1; 8]);
    assert_eq!(draw(0x0400), [0, 0, 1, 1, 1, 0, 0, 0]);
    assert_eq!(draw(0x0600), [1, 1, 0, 0, 0, 1, 1, 1]);
}

#[test]
fn mesh_draws_even_coordinate_sums_and_msb_on_keeps_the_colour() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x1000, &[0x1111, 0x1111, 0x1111, 0x1111]);
    run(&mut chip, &[CLIP_320, sprite(0, 0x0100, 0, 2, 0, 0)]);
    assert_eq!(pixels::<4>(&chip, 0, 0), [1, 0, 1, 0]);
    assert_eq!(pixels::<4>(&chip, 0, 1), [0, 1, 0, 1]);
    run(&mut chip, &[CLIP_320, sprite(0, 0x8000, 0, 1, 0, 0)]);
    assert_eq!(pixels::<4>(&chip, 0, 0), [0x8001, 0x8000, 0x8001, 0x8000]);
}

#[test]
fn an_8_bit_frame_buffer_takes_the_low_byte() {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::TVMR, 1);
    put(&mut chip, 0x1000, &[0x1234, 0x5678]);
    run(&mut chip, &[CLIP_320, sprite(0, 0, 0xABC0, 1, 2, 1)]);
    assert_eq!(
        &chip.draw_buffer()[1024 + 2..][..8],
        [0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8]
    );
}

#[test]
fn a_nested_call_keeps_the_first_return_address() {
    let mut chip = Vdp1::new(Config);
    // 00: call 40. 40: call 80. 80: return to 20. 20: return, no call is open.
    // The commands draw nothing: all have the skip bit.
    put(&mut chip, 0x00, &[0x6000, 0x40 / 8]);
    put(&mut chip, 0x40, &[0x6000, 0x80 / 8]);
    put(&mut chip, 0x80, &[0x7000]);
    put(&mut chip, 0x20, &[0x7000]);
    chip.write(reg::PTMR, 1);
    let walk: [u16; 5] = core::array::from_fn(|_| {
        chip.step_list();
        chip.state().copr * 8
    });
    assert_eq!(walk, [0x00, 0x40, 0x80, 0x20, 0x40]);
}

#[test]
fn an_endless_list_runs_until_it_is_stopped() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0, &[0x5000, 0]);
    chip.write(reg::PTMR, 1);
    for _ in 0..10_000 {
        assert_eq!(chip.step_list(), Step::Skipped);
    }
    chip.change_frame();
    assert_eq!(chip.step_list(), Step::Idle);
    assert_eq!(chip.read(reg::EDSR), Some(0));
    chip.write(reg::PTMR, 1);
    assert_eq!(chip.step_list(), Step::Skipped);
    chip.write(reg::ENDR, 0);
    assert_eq!(chip.step_list(), Step::Idle);
}

#[test]
fn every_clip_edge_belongs_to_the_drawn_part() {
    // Draw a solid 8 x 8 sprite and check a 32 x 16 area against a rule.
    let check = |pmod: u16, x: u16, y: u16, drawn: fn(usize, usize) -> bool| {
        let mut chip = Vdp1::new(Config);
        put(&mut chip, 0x1000, &[0x1111; 16]);
        let mut system = CLIP_320;
        system[10..12].copy_from_slice(&[20, 10]);
        let mut user = [0; 16];
        user[0] = 8;
        user[6..8].copy_from_slice(&[2, 1]);
        user[10..12].copy_from_slice(&[5, 3]);
        run(&mut chip, &[system, user, sprite(0, pmod, 0, 8, x, y)]);
        for row in 0..16 {
            let expected: [u16; 32] = core::array::from_fn(|at| u16::from(drawn(at, row)));
            assert_eq!(pixels::<32>(&chip, 0, row), expected, "line {row}");
        }
    };
    // The lower right corner of system clipping is 20, 10.
    check(0, 16, 8, |x, y| {
        (16..=20).contains(&x) && (8..=10).contains(&y)
    });
    // The upper left corner is 0, 0: the sprite starts at -4, -4.
    check(0, 0xFFFC, 0xFFFC, |x, y| x < 4 && y < 4);
    // User clipping from 2, 1 to 5, 3, inside and outside.
    check(0x0400, 0, 0, |x, y| {
        (2..=5).contains(&x) && (1..=3).contains(&y)
    });
    check(0x0600, 0, 0, |x, y| {
        x < 8 && y < 8 && !((2..=5).contains(&x) && (1..=3).contains(&y))
    });
}

#[test]
fn end_codes_and_transparency_work_in_each_colour_mode() {
    // Pattern values 1, end, 2, 0, end, 3, 0, 0.
    let nibbles: &[u16] = &[0x1F20, 0xF300];
    let bytes: &[u16] = &[0x01FF, 0x0200, 0xFF03, 0];
    let words: &[u16] = &[0x8001, 0x7FFF, 0x8002, 0, 0x7FFF, 0x8003, 0, 0];
    // Mode, colour word, pattern, colours of 1, 2, 3, 0 and the end code.
    let cases = [
        (0, 0x1000, nibbles, [0x1001, 0x1002, 0x1003, 0x1000, 0x100F]),
        (1, 0x0400, nibbles, [0x4001, 0x4002, 0x4003, 0x4000, 0x400F]),
        (2, 0x1000, bytes, [0x1001, 0x1002, 0x1003, 0x1000, 0x103F]),
        (3, 0x1000, bytes, [0x1001, 0x1002, 0x1003, 0x1000, 0x107F]),
        (4, 0x1000, bytes, [0x1001, 0x1002, 0x1003, 0x1000, 0x10FF]),
        (5, 0, words, [0x8001, 0x8002, 0x8003, 0, 0x7FFF]),
    ];
    let table: [u16; 16] = core::array::from_fn(|at| 0x4000 + u16::try_from(at).unwrap_or(0));
    for (mode, colr, pattern, [one, two, three, zero, end]) in cases {
        let draw = |pmod: u16| {
            let mut chip = Vdp1::new(Config);
            put(&mut chip, 0x1000, pattern);
            put(&mut chip, 0x2000, &table);
            run(
                &mut chip,
                &[CLIP_320, sprite(0, pmod | mode << 3, colr, 1, 0, 0)],
            );
            pixels::<8>(&chip, 0, 0)
        };
        // The part ends at the second end code; an end code is not drawn.
        assert_eq!(draw(0), [one, 0, two, 0, 0, 0, 0, 0], "mode {mode}");
        let opaque = draw(pmod::TRANSPARENT_OFF);
        assert_eq!(opaque, [one, 0, two, zero, 0, 0, 0, 0], "mode {mode}");
        let no_end = draw(pmod::END_CODE_OFF);
        assert_eq!(no_end, [one, end, two, 0, end, three, 0, 0], "mode {mode}");
        let all = draw(pmod::END_CODE_OFF | pmod::TRANSPARENT_OFF);
        assert_eq!(
            all,
            [one, end, two, zero, end, three, zero, zero],
            "mode {mode}"
        );
    }
}
