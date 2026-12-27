// SPDX-License-Identifier: MPL-2.0
//! Stores issued by the cartridge meet the VDG at actual dot edges.

use alloc::vec::Vec;
use top_mc6847::{
    ACTIVE_END_DOT, ACTIVE_END_LINE, ACTIVE_START_DOT, ACTIVE_START_LINE, Colour, DOTS_PER_FIELD,
    Mode, ModePins,
};

use super::*;

const FIRST: u64 = ACTIVE_START_LINE as u64 * LINE_TICKS + ACTIVE_START_DOT as u64 * DOT_TICKS;

fn pixel(b: &mut Board, at: u64) -> Colour {
    run(b, at);
    let mut colour = None;
    b.run_until(at + 1, |_, output| {
        if let Output::Dot(dot) = output {
            colour = Some(dot.colour);
        }
    })
    .unwrap();
    colour.unwrap()
}

#[test]
fn latch_swaps_gm_bits_and_never_enables_gm2_or_inv() {
    for (latch, mode) in [
        (0, Mode::AlphanumericInternal),
        (4, Mode::AlphanumericExternal),
        (8, Mode::Semigraphics4),
        (12, Mode::Semigraphics6),
        (16, Mode::Cg1),
        (17, Mode::Cg2),
        (18, Mode::Rg1),
        (19, Mode::Rg2),
    ] {
        for css in [false, true] {
            let value = 0xc0 | latch | (u8::from(css) << 5);
            let mut b = board(Mc6801U4, &[0x86, 0xff, 0x97, 5, 0x86, value, 0xb7, 0x20, 0]);
            run(&mut b, 13 * E_TICKS);
            assert_eq!(b.vdg().pins(), ModePins::from_mode(mode, css, false));
        }
    }
}

#[test]
fn both_parts_draw_cg2_from_first_and_last_shared_bytes() {
    for part in PARTS {
        for (latch, first, last) in [
            (0x11, Colour::Blue, Colour::Red),
            (0x31, Colour::Magenta, Colour::Orange),
        ] {
            let mut b = board(
                part,
                &[
                    0x86, 0xff, 0x97, 5, 0x86, latch, 0xb7, 0x20, 0, // P4 and CG2
                    0x86, 0x80, 0xb7, 0x10, 0, 0x86, 3, 0xb7, 0x17, 0xff,
                ],
            );
            let mut dots = 0;
            let mut fetches = 0;
            let mut endpoints = [0; 2];
            b.run_until(FIELD_TICKS, |tick, output| {
                if let Output::Dot(dot) = output {
                    assert_eq!(tick, u64::from(dots) * DOT_TICKS);
                    dots += 1;
                    fetches += u32::from(dot.fetched);
                    if dot.line == ACTIVE_START_LINE && dot.dot == ACTIVE_START_DOT {
                        assert_eq!(dot.colour, first);
                        endpoints[0] += 1;
                    }
                    if dot.line == ACTIVE_END_LINE - 1 && dot.dot == ACTIVE_END_DOT - 1 {
                        assert_eq!(dot.colour, last);
                        endpoints[1] += 1;
                    }
                }
            })
            .unwrap();
            assert_eq!(endpoints, [1, 1]);
            assert_eq!(dots, DOTS_PER_FIELD);
            assert_eq!(fetches, 192 * 32);
            assert_eq!((b.vdg().line(), b.vdg().dot()), (0, 0));
            assert_eq!(b.mcu().counter(), 14_934);
        }
    }
}

#[test]
fn text_samples_inversion_per_byte_and_ignores_dd7_for_mode_selection() {
    let slot = cartridge(
        Hd6801V0P,
        &[
            0x86, 0xff, 0x97, 5, 0x86, 0x81, 0xb7, 0x10, 0, 0x86, 0x41, 0xb7, 0x10, 1,
        ],
    );
    let mut glyphs = CharacterRows::blank();
    glyphs.set_glyph(1, [0x10, 0, 0, 0, 0, 0, 0]);
    let mut b = Board::new(slot, glyphs);
    let row = FIRST + 3 * LINE_TICKS;
    for (x, expected) in [
        (0, Colour::DarkGreen),
        (2, Colour::Green),
        (8, Colour::Green),
        (10, Colour::DarkGreen),
        (16, Colour::DarkGreen),
    ] {
        assert_eq!(pixel(&mut b, row + x * DOT_TICKS), expected);
    }
}

#[test]
fn external_text_and_semigraphics_use_the_unmodified_display_byte() {
    for (latch, data, first, last) in [
        (4, 0x80, Colour::Green, Colour::DarkGreen),
        (8, 0x58, Colour::Cyan, Colour::Black),
        (0x2c, 0xa0, Colour::Magenta, Colour::Black),
    ] {
        let mut b = board(
            Mc6801U4,
            &[
                0x86, 0xff, 0x97, 5, 0x86, latch, 0xb7, 0x20, 0, 0x86, data, 0xb7, 0x10, 0,
            ],
        );
        assert_eq!(pixel(&mut b, FIRST), first);
        assert_eq!(pixel(&mut b, FIRST + 7 * DOT_TICKS), last);
    }
}

// Reset vector, P4 setup, mode write, LDAA and STAA take 19 E cycles.
// A two-cycle NOP and a three-cycle branch to the next byte place the
// falling E edge on either side of the first CG2 prefetch, or exactly on it.
fn timed_store(cycle: usize, address: u16, data: u8) -> Board {
    let mut code = Vec::from([0x86, 0xff, 0x97, 5, 0x86, 0x11, 0xb7, 0x20, 0]);
    let mut delay = cycle - 19;
    if delay % 2 != 0 {
        code.extend([0x20, 0]);
        delay -= 3;
    }
    code.resize(code.len() + delay / 2, 1);
    let [high, low] = address.to_be_bytes();
    code.extend([0x86, data, 0xb7, high, low]);
    board(Mc6801U4, &code)
}

#[test]
fn fetch_precedes_a_tied_store_and_repeated_lines_refetch_ram() {
    let fetch = FIRST - 8 * DOT_TICKS;
    assert_eq!(fetch, 1436 * E_TICKS - CLOCK_TICKS);
    for (cycle, expected) in [
        (1435, Colour::Red),
        (1436, Colour::Green),
        (1437, Colour::Green),
    ] {
        let mut b = timed_store(cycle, 0x1000, 0xc0);
        let edge = u64::try_from(cycle).unwrap() * E_TICKS - CLOCK_TICKS;
        run(&mut b, edge);
        assert_eq!(b.pending_address(), Some(0x1000));
        assert_eq!(b.vram()[0], 0);
        assert_eq!(pixel(&mut b, FIRST), expected);
        assert_eq!(b.vram()[0], 0xc0);
        assert_eq!(pixel(&mut b, FIRST + LINE_TICKS), Colour::Red);
    }
}

#[test]
fn coincident_latch_write_changes_the_next_fetch_only() {
    let mut b = timed_store(1436, 0x2000, 0x31);
    assert_eq!(pixel(&mut b, FIRST), Colour::Green);
    assert_eq!(pixel(&mut b, FIRST + 8 * DOT_TICKS), Colour::Buff);
}
