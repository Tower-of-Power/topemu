// SPDX-License-Identifier: MPL-2.0
//! Structure checks worked by hand from the register and word maps in
//! lib.rs.

extern crate std;

use std::{vec, vec::Vec};

use crate::{
    background::{Backdrop, Cell, Source, colour_stack, foreground_background},
    compose::{Graphics, card_row},
    decode::{self, Target},
    object,
    registers::{DISPLAY_ENABLE, HORIZONTAL_DELAY, Mode, Registers, VERTICAL_DELAY},
    sequencer::{FrameState, Tick},
    timing::{Timing, Window},
};

#[test]
fn unimplemented_bits_read_as_one() {
    let registers = Registers::COLD;
    assert_eq!(registers.peek(0x00), 0x3800);
    assert_eq!(registers.peek(0x10), 0x0000);
    assert_eq!(registers.peek(0x20), 0x3fff);
    assert_eq!(registers.peek(0x32), 0x3ffc);
}

#[test]
fn writes_keep_only_implemented_bits() {
    let mut registers = Registers::COLD;
    registers.write(0x28, 0xffff);
    assert_eq!(registers.raw[0x28], 0x000f);
    assert_eq!(registers.peek(0x28), 0x3fff);
    assert_eq!(registers.validate(), Ok(()));
}

#[test]
fn strobes_act_by_access_direction() {
    let mut registers = Registers::COLD;
    registers.write(0x20, 0);
    assert!(registers.display_enable);
    registers.write(0x21, 0);
    assert_eq!(registers.mode, Mode::ForegroundBackground);
    assert_eq!(registers.read(0x21), 0x3fff);
    assert_eq!(registers.mode, Mode::ColourStack);
}

#[test]
fn an_object_never_reports_itself() {
    let mut registers = Registers::COLD;
    registers.collide(2, 0x03ff);
    assert_eq!(registers.raw[0x1a], 0x03fb);
}

#[test]
fn address_aliases() {
    assert_eq!(decode::read(0x0021), Some(Target::Register(0x21)));
    assert_eq!(decode::read(0x0061), Some(Target::Register(0x21)));
    assert_eq!(decode::read(0x4021), Some(Target::ModeStrobe));
    assert_eq!(decode::read(0x4000), None);
    assert_eq!(decode::read(0x3000), Some(Target::Grom(0)));
    assert_eq!(decode::read(0x3a05), Some(Target::Gram(5)));
    assert_eq!(decode::write(0x4028), Some(Target::Register(0x28)));
    assert_eq!(decode::write(0x0068), None);
    assert_eq!(decode::write(0x3800), Some(Target::Gram(0)));
    assert_eq!(decode::write(0x7805), Some(Target::Gram(5)));
    assert_eq!(decode::write(0xf9ff), Some(Target::Gram(0x01ff)));
    assert_eq!(decode::write(0x3000), None);
}

#[test]
fn colour_stack_words() {
    assert_eq!(
        colour_stack(0x0000),
        Cell::Card {
            source: Source::Grom,
            index: 0,
            foreground: 0,
            backdrop: Backdrop::Stack { advance: false },
        }
    );
    assert_eq!(
        colour_stack(0x2807),
        Cell::Card {
            source: Source::Gram,
            index: 0,
            foreground: 7,
            backdrop: Backdrop::Stack { advance: true },
        }
    );
    assert_eq!(colour_stack(0x168f), Cell::Squares([7, 1, 2, 3]));
    assert_eq!(colour_stack(0x368f), Cell::Squares([7, 1, 2, 7]));
}

#[test]
fn foreground_background_word() {
    assert_eq!(
        foreground_background(0x3e2a),
        Cell::Card {
            source: Source::Gram,
            index: 5,
            foreground: 2,
            backdrop: Backdrop::Colour(15),
        }
    );
}

#[test]
fn an_object_never_stores_its_own_collision() {
    let mut registers = Registers::COLD;
    registers.write(0x1a, 0xffff);
    assert_eq!(registers.raw[0x1a], 0x03fb);
    assert_eq!(registers.peek(0x1a), 0x3ffb);
    registers.write(0x1a, 0);
    registers.collide(2, 0x0104);
    assert_eq!(registers.peek(0x1a), 0x3d00);
    assert_eq!(registers.validate(), Ok(()));
}

#[test]
fn a_closed_register_read_returns_address_bits() {
    assert_eq!(Registers::closed_read(0x0000), 0x0000);
    assert_eq!(Registers::closed_read(0x002b), 0x000a);
    assert_eq!(Registers::closed_read(0x007f), 0x000e);
}

const TIMING: Timing = Timing::NTSC;

/// Runs from the start of a frame to the start of the next. The processor
/// answers the row request `late_row` after `late_by` cycles and every other
/// request at once. Returns the start of each bus request with its length
/// and the table rows copied.
fn run_frame(
    frame: &mut FrameState,
    registers: &mut Registers,
    late: Option<(u8, u8)>,
) -> (Vec<(u32, u32)>, Vec<u8>) {
    let mut requests = Vec::new();
    let mut rows = Vec::new();
    loop {
        let before = frame.bus_request();
        let tick = frame.tick(&TIMING, registers);
        if tick == Tick::FrameStart {
            return (requests, rows);
        }
        if let Tick::CopyRow(row) = tick {
            rows.push(row);
        }
        if frame.bus_request() {
            if !before {
                requests.push((frame.cycle, 0));
            }
            requests.last_mut().unwrap().1 += 1;
            let wait = match late {
                Some((row, wait)) if row == frame.row && !rows.is_empty() => wait,
                _ => 0,
            };
            if frame.request_age == wait {
                frame.grant_bus(&TIMING);
            }
        }
        assert_eq!(frame.validate(&TIMING), Ok(()));
    }
}

fn enabled_frame() -> (FrameState, Registers) {
    let mut registers = Registers::COLD;
    registers.write(DISPLAY_ENABLE, 0);
    (FrameState::COLD, registers)
}

#[test]
fn the_schedule_fills_the_frame() {
    assert_eq!(TIMING.cycles_per_frame(), 14_934);
    assert_eq!(TIMING.cycles_per_row(), 912);
    assert_eq!(TIMING.first_row_request(0, 0), 3916);
    assert_eq!(TIMING.first_row_request(3, 7), 3916 + 3 + 798);
    assert_eq!(Timing::PAL.cycles_per_frame(), 19_968);
}

#[test]
fn one_bus_request_per_card_row() {
    let (mut frame, mut registers) = enabled_frame();
    let (requests, rows) = run_frame(&mut frame, &mut registers, None);
    let mut expected = vec![(3796, 68)];
    expected.extend((0..12).map(|row| (3916 + 912 * row, 108)));
    expected.push((14_860, 38));
    assert_eq!(requests, expected);
    assert_eq!(rows, (0..12).collect::<Vec<u8>>());
    let stolen: u32 = requests.iter().map(|request| request.1).sum();
    assert_eq!(stolen, 1402);
}

#[test]
fn a_vertical_delay_moves_the_rows_and_drops_the_last_request() {
    let (mut frame, mut registers) = enabled_frame();
    registers.write(HORIZONTAL_DELAY, 5);
    registers.write(VERTICAL_DELAY, 2);
    let (requests, rows) = run_frame(&mut frame, &mut registers, None);
    assert_eq!(requests.len(), 13);
    assert_eq!(requests[1], (3916 + 5 + 228, 108));
    assert_eq!(rows.len(), 12);
    let stolen: u32 = requests.iter().map(|request| request.1).sum();
    assert_eq!(stolen, 1364);
}

#[test]
fn a_late_grant_repeats_the_row() {
    for (wait, repeats) in [(68, false), (69, true), (200, true)] {
        let (mut frame, mut registers) = enabled_frame();
        let (requests, rows) = run_frame(&mut frame, &mut registers, Some((4, wait)));
        let expected = if repeats {
            vec![0, 1, 2, 3, 4, 4, 5, 6, 7, 8, 9, 10]
        } else {
            (0..12).collect()
        };
        assert_eq!(rows, expected, "grant after {wait}");
        assert_eq!(requests.len(), 14);
    }
}

#[test]
fn windows_of_a_frame_with_a_picture() {
    let (mut frame, mut registers) = enabled_frame();
    let mut changes = vec![(0, frame.window(&TIMING))];
    while frame.tick(&TIMING, &mut registers) != Tick::FrameStart {
        let window = frame.window(&TIMING);
        if changes.last().unwrap().1 != window {
            changes.push((frame.cycle, window));
        }
    }
    assert_eq!(
        changes,
        [
            (0, Window::Registers),
            (2900, Window::Graphics),
            (3796, Window::Display),
        ]
    );
    // The next window waits for the acknowledge.
    assert!(frame.interrupt);
    assert_eq!(frame.window(&TIMING), Window::Display);
    frame.acknowledge_interrupt();
    assert!(!frame.interrupt);
    assert_eq!(frame.window(&TIMING), Window::Registers);
}

#[test]
fn without_the_strobe_nothing_closes_and_nothing_is_requested() {
    let mut frame = FrameState::COLD;
    let mut registers = Registers::COLD;
    loop {
        // A strobe after the register window does not count, not even for
        // the next frame.
        if frame.cycle == 5000 {
            registers.write(DISPLAY_ENABLE, 0);
        }
        assert_eq!(frame.interrupt, frame.cycle < 2920);
        assert_eq!(frame.window(&TIMING), Window::Registers);
        assert!(!frame.bus_request());
        if frame.tick(&TIMING, &mut registers) == Tick::FrameStart {
            break;
        }
    }
    assert!(!registers.display_enable);
    assert_eq!(frame.window(&TIMING), Window::Registers);
}

#[test]
fn object_fields() {
    let decoded = object::decode(0x0714, 0x0f9e, 0x3800 | (9 << 3) | 5);
    assert_eq!(decoded.x, 20);
    assert!(decoded.interacts && decoded.visible && decoded.double_width);
    assert_eq!(decoded.y, 30);
    assert!(decoded.tall && decoded.mirror_x && decoded.mirror_y);
    assert_eq!(decoded.height_shift, 3);
    assert_eq!(decoded.source, Source::Gram);
    assert_eq!(decoded.card, 9);
    assert_eq!(decoded.foreground, 13);
    assert!(decoded.behind);
}

/// GROM card 1 is a diagonal, GROM card 255 is solid; GRAM card 2 has only
/// its leftmost pixels set.
fn graphics(grom: &mut [u8; 2048], gram: &mut [u8; 512]) {
    for line in 0..8 {
        grom[8 + line] = 0x80 >> line;
        grom[255 * 8 + line] = 0xff;
        gram[16 + line] = 0x80;
    }
}

#[test]
fn colour_stack_row_advances_before_drawing_and_wraps() {
    let (mut grom, mut gram) = ([0; 2048], [0; 512]);
    graphics(&mut grom, &mut gram);
    let memories = Graphics {
        grom: &grom,
        gram: &gram,
    };
    let mut registers = Registers::COLD;
    for (index, colour) in (0x28..0x2c).zip([10, 11, 12, 13]) {
        registers.write(index, colour);
    }
    let mut words = [0u16; 20];
    words[0] = 0x0008 | 2; // GROM card 1, foreground 2
    words[1] = 0x2008 | 3; // the same, advance
    words[2] = 0x3800 | (2 << 3) | 5; // GRAM card 2, foreground 13, advance
    words[3] = 0x07f8 | 1; // GROM card 255, foreground 1
    let mut stack = 3;
    let row = card_row(&words, &registers, &mut stack, memories);
    assert_eq!(row.colours[0][..8], [2, 13, 13, 13, 13, 13, 13, 13]);
    assert_eq!(row.colours[7][..8], [13, 13, 13, 13, 13, 13, 13, 2]);
    assert_eq!(row.colours[1][8..16], [10, 3, 10, 10, 10, 10, 10, 10]);
    assert_eq!(row.colours[4][16..24], [13, 11, 11, 11, 11, 11, 11, 11]);
    assert_eq!(row.colours[4][24..32], [1; 8]);
    assert_eq!(row.colours[4][32..], [11; 128]);
    assert_eq!(row.set[1][..5], [0x40, 0x40, 0x80, 0xff, 0]);
    // The position carries over to the next row.
    assert_eq!(stack, 1);
}

#[test]
fn squares_show_the_stack_colour_for_seven_and_do_not_advance() {
    let memories = Graphics {
        grom: &[],
        gram: &[],
    };
    let mut registers = Registers::COLD;
    registers.write(0x28, 9);
    let mut words = [0u16; 20];
    // Top left 0, top right 7, bottom left 3, bottom right 5 (bit 13 set).
    words[0] = 0x3000 | (1 << 9) | (3 << 6) | (7 << 3);
    let mut stack = 0;
    let row = card_row(&words, &registers, &mut stack, memories);
    assert_eq!(row.colours[3][..8], [0, 0, 0, 0, 9, 9, 9, 9]);
    assert_eq!(row.colours[4][..8], [3, 3, 3, 3, 5, 5, 5, 5]);
    assert_eq!((row.set[3][0], row.set[4][0]), (0xf0, 0xff));
    assert_eq!(stack, 0);
}

#[test]
fn foreground_background_row_takes_both_colours_from_the_word() {
    let (mut grom, mut gram) = ([0; 2048], [0; 512]);
    graphics(&mut grom, &mut gram);
    let memories = Graphics {
        grom: &grom,
        gram: &gram,
    };
    let mut registers = Registers::COLD;
    registers.write(0x21, 0);
    let mut words = [0u16; 20];
    words[0] = 0x1000 | 0x0008 | 6; // GROM card 1, background 8
    words[1] = 0x2000 | 0x0800 | (2 << 3) | 1; // GRAM card 2, background 4
    let mut stack = 2;
    let row = card_row(&words, &registers, &mut stack, memories);
    assert_eq!(row.colours[0][..8], [6, 8, 8, 8, 8, 8, 8, 8]);
    assert_eq!(row.colours[0][8..16], [1, 4, 4, 4, 4, 4, 4, 4]);
    assert_eq!(stack, 2);
}
