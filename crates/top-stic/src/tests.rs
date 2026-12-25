// SPDX-License-Identifier: MPL-2.0
//! Structure checks worked by hand from the register and word maps in
//! lib.rs.

extern crate std;

use std::{vec, vec::Vec};

use crate::{
    background::{Backdrop, Cell, Source, colour_stack, foreground_background},
    compose::{Graphics, WIDTH, card_row},
    decode::{self, Target},
    object,
    picture::{self, HEIGHT},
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
/// and the table row each card row of the picture shows.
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
        if tick == (Tick::FrameStart { shown: true }) {
            return (requests, rows);
        }
        if let Tick::DrawRow { copy } = tick {
            assert_eq!(usize::from(frame.row), rows.len());
            rows.push(copy.unwrap_or_else(|| *rows.last().unwrap()));
        }
        if frame.bus_request() {
            if !before {
                requests.push((frame.cycle, 0));
            }
            requests.last_mut().unwrap().1 += 1;
            let wait = match late {
                Some((row, wait)) if usize::from(row) == rows.len() && requests.len() > 1 => wait,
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
    assert_eq!(TIMING.first_row_request(0, 0), 3939);
    assert_eq!(TIMING.first_row_request(3, 7), 3939 + 798);
    // The delay is in pixels, four to a cycle.
    assert_eq!(TIMING.first_row_request(4, 0), 3940);
    assert_eq!(Timing::PAL.cycles_per_frame(), 19_968);
}

#[test]
fn one_bus_request_per_card_row() {
    let (mut frame, mut registers) = enabled_frame();
    let (requests, rows) = run_frame(&mut frame, &mut registers, None);
    let mut expected = vec![(3796, 57)];
    expected.extend((0..12).map(|row| (3939 + 912 * row, 110)));
    expected.push((14_883, 44));
    assert_eq!(requests, expected);
    assert_eq!(rows, (0..12).collect::<Vec<u8>>());
    let stolen: u32 = requests.iter().map(|request| request.1).sum();
    assert_eq!(stolen, 1421);
}

#[test]
fn a_vertical_delay_moves_the_rows_and_drops_the_last_request() {
    let (mut frame, mut registers) = enabled_frame();
    registers.write(HORIZONTAL_DELAY, 5);
    registers.write(VERTICAL_DELAY, 2);
    let (requests, rows) = run_frame(&mut frame, &mut registers, None);
    assert_eq!(requests.len(), 13);
    assert_eq!(requests[1], (3939 + 1 + 228, 110));
    assert_eq!(rows.len(), 12);
    let stolen: u32 = requests.iter().map(|request| request.1).sum();
    assert_eq!(stolen, 1377);
}

#[test]
fn a_late_grant_shows_the_row_before_again() {
    for (wait, repeats) in [(68, false), (69, true), (200, true)] {
        let (mut frame, mut registers) = enabled_frame();
        let (requests, rows) = run_frame(&mut frame, &mut registers, Some((4, wait)));
        let expected = if repeats {
            vec![0, 1, 2, 3, 3, 4, 5, 6, 7, 8, 9, 10]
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
    while frame.tick(&TIMING, &mut registers) != (Tick::FrameStart { shown: true }) {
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
        assert_eq!(frame.interrupt, frame.cycle < 2907);
        assert_eq!(frame.window(&TIMING), Window::Registers);
        assert!(!frame.bus_request());
        if frame.tick(&TIMING, &mut registers) == (Tick::FrameStart { shown: false }) {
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
fn graphics(fixed: &mut [u8; 2048], loaded: &mut [u8; 512]) {
    for line in 0..8 {
        fixed[8 + line] = 0x80 >> line;
        fixed[255 * 8 + line] = 0xff;
        loaded[16 + line] = 0x80;
    }
}

#[test]
fn colour_stack_row_advances_before_drawing_and_wraps() {
    let (mut fixed, mut loaded) = ([0; 2048], [0; 512]);
    graphics(&mut fixed, &mut loaded);
    let memories = Graphics {
        grom: &fixed,
        gram: &loaded,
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
    let (mut fixed, mut loaded) = ([0; 2048], [0; 512]);
    graphics(&mut fixed, &mut loaded);
    let memories = Graphics {
        grom: &fixed,
        gram: &loaded,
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

/// A solid eight by eight picture in GRAM card 0, one pixel at the top left
/// of GRAM card 1, blank GROM.
fn draw(registers: &mut Registers, words: &[u16; 240]) -> Vec<[u8; WIDTH]> {
    let mut gram = [0u8; 512];
    gram[..8].fill(0xff);
    gram[8] = 0x80;
    let graphics = Graphics {
        grom: &[],
        gram: &gram,
    };
    let mut frame = FrameState::COLD;
    let mut picture = vec![[0x55; WIDTH]; HEIGHT];
    let mut next = 0;
    for (row, line) in (0u8..).zip(words.chunks_exact(20)) {
        frame.row = row;
        frame.row_buffer.copy_from_slice(line);
        let drawn = frame.draw_row(registers, graphics, &mut picture);
        assert_eq!(drawn.start, next, "every line once and in order");
        next = drawn.end;
    }
    assert_eq!(next, HEIGHT);
    assert!(picture.iter().flatten().all(|colour| *colour < 16));
    picture
}

const GRAM_SOLID: u16 = 0x0800;
const GRAM_DOT: u16 = 0x0808;
const VISIBLE: u16 = 0x0200;
const INTERACTS: u16 = 0x0100;
/// Stack colours 1 to 4, border 9.
fn coloured() -> Registers {
    let mut registers = Registers::COLD;
    for (index, colour) in (0x28..0x2d).zip([1, 2, 3, 4, 9]) {
        registers.write(index, colour);
    }
    registers
}

/// The pixels of a colour, as (first line, last line, first x, last x).
fn extent(picture: &[[u8; WIDTH]], colour: u8) -> Option<(usize, usize, usize, usize)> {
    let mut found: Option<(usize, usize, usize, usize)> = None;
    for (y, line) in picture.iter().enumerate() {
        for x in (0..WIDTH).filter(|x| line[*x] == colour) {
            let (top, _, left, right) = found.unwrap_or((y, y, x, x));
            found = Some((top, y, left.min(x), right.max(x)));
        }
    }
    found
}

#[test]
fn objects_are_placed_sized_and_clipped() {
    let mut registers = coloured();
    // Normal size: eight scan lines at (12, 10).
    registers.write(0x00, VISIBLE + 20);
    registers.write(0x08, 18);
    registers.write(0x10, GRAM_SOLID | 6);
    // Double width and eight times the height, partly above and left.
    registers.write(0x01, VISIBLE | 0x0400 | 2);
    registers.write(0x09, 0x0300 | 4);
    registers.write(0x11, GRAM_SOLID | 5);
    // At X = 0 an object is off.
    registers.write(0x02, VISIBLE);
    registers.write(0x12, GRAM_SOLID | 7);
    let picture = draw(&mut registers, &[0; 240]);
    assert_eq!(extent(&picture, 6), Some((20, 27, 12, 19)));
    assert_eq!(extent(&picture, 5), Some((0, 55, 0, 9)));
    assert_eq!(extent(&picture, 7), None);
    // Column 159 belongs to the border.
    assert_eq!(extent(&picture, 9), Some((0, 191, 159, 159)));
}

#[test]
fn objects_mirror_and_join_two_cards() {
    let mut registers = coloured();
    // Sixteen rows from card 1: the even card comes first, so the dot is
    // on row 8. Mirrored both ways it is on row 7 at the right.
    registers.write(0x00, VISIBLE | 8);
    registers.write(0x08, 0x0080 | 8);
    registers.write(0x10, GRAM_DOT | 6);
    let picture = draw(&mut registers, &[0; 240]);
    assert_eq!(extent(&picture, 6), Some((0, 8, 0, 7)));
    assert_eq!(picture[8][..2], [6, 1]);
    registers.write(0x08, 0x0c80 | 8);
    let picture = draw(&mut registers, &[0; 240]);
    assert_eq!(extent(&picture, 6), Some((7, 15, 0, 7)));
    assert_eq!(picture[7][..8], [1, 1, 1, 1, 1, 1, 1, 6]);
}

#[test]
fn the_lowest_object_wins_and_then_yields_to_the_background() {
    let mut registers = coloured();
    for object in 0..2 {
        registers.write(object, VISIBLE | 8);
        registers.write(8 + object, 0x0100 | 8);
    }
    registers.write(0x10, GRAM_SOLID | 0x2000 | 5);
    registers.write(0x11, GRAM_SOLID | 6);
    let mut words = [0; 240];
    words[0] = GRAM_DOT | 7;
    let picture = draw(&mut registers, &words);
    // The set pixel shows the background, not the object below.
    assert_eq!(picture[0][..3], [7, 5, 5]);
    assert_eq!(picture[2][..3], [5, 5, 5]);
    assert_eq!(extent(&picture, 6), None);
}

#[test]
fn delays_move_everything_and_uncover_the_last_backdrop() {
    let mut registers = coloured();
    registers.write(HORIZONTAL_DELAY, 3);
    registers.write(VERTICAL_DELAY, 2);
    registers.write(0x00, VISIBLE | 8);
    registers.write(0x08, 8);
    registers.write(0x10, GRAM_SOLID | 6);
    let mut words = [0; 240];
    words[20] = 0x2000; // The second row advances to colour 2.
    words[25] = GRAM_SOLID | 7;
    let picture = draw(&mut registers, &words);
    assert_eq!(extent(&picture, 6), Some((4, 11, 3, 10)));
    assert_eq!(extent(&picture, 7), Some((20, 35, 43, 50)));
    // Above the cards: the colour carried in. On the first line of the
    // second row the strip still shows the row before.
    assert_eq!(picture[3][0], 0);
    assert_eq!(picture[4][..3], [0; 3]);
    assert_eq!(picture[5][..3], [1; 3]);
    assert_eq!(picture[20][..4], [1, 1, 1, 2]);
    assert_eq!(picture[21][..4], [2; 4]);
}

#[test]
fn every_vertical_delay_draws_every_line_once() {
    for delay in 0..8 {
        let mut registers = coloured();
        registers.write(VERTICAL_DELAY, delay);
        draw(&mut registers, &[0; 240]);
    }
}

#[test]
fn border_extension_hides_the_first_column_and_row() {
    let mut registers = coloured();
    registers.write(0x32, 3);
    let picture = draw(&mut registers, &[0; 240]);
    assert_eq!(picture[15], [9; WIDTH]);
    assert_eq!(picture[16][..9], [9, 9, 9, 9, 9, 9, 9, 9, 1]);
    assert_eq!(picture[16][159], 9);
}

#[test]
fn collisions_between_objects_need_a_common_pixel_and_both_bits() {
    let place = |second: u16, bits: u16| {
        let mut registers = coloured();
        registers.write(0x02, INTERACTS + 50);
        registers.write(0x0a, 40);
        registers.write(0x12, GRAM_SOLID);
        registers.write(0x05, bits | second);
        registers.write(0x0d, 40);
        registers.write(0x15, GRAM_SOLID);
        draw(&mut registers, &[0; 240]);
        (registers.raw[0x1a], registers.raw[0x1d])
    };
    assert_eq!(place(57, INTERACTS), (1 << 5, 1 << 2));
    assert_eq!(place(43, INTERACTS), (1 << 5, 1 << 2));
    assert_eq!(place(58, INTERACTS), (0, 0));
    assert_eq!(place(57, VISIBLE), (0, 0));
}

#[test]
fn collisions_with_the_background_and_the_border() {
    let place = |x: u16, y: u16, extension: u16| {
        let mut registers = coloured();
        registers.write(0x32, extension);
        registers.write(0x00, INTERACTS | x);
        registers.write(0x08, y);
        registers.write(0x10, GRAM_SOLID);
        let mut words = [0; 240];
        words[21] = GRAM_SOLID;
        draw(&mut registers, &words);
        registers.raw[0x18]
    };
    // The set card covers x 8..=15 and lines 16..=31.
    assert_eq!(place(9, 16, 0), 0x0100);
    assert_eq!(place(8, 16, 0), 0);
    assert_eq!(place(16, 13, 0), 0x0100);
    assert_eq!(place(16, 12, 0), 0);
    // The border starts one pixel outside the displayed area.
    assert_eq!(place(7, 40, 0), 0x0200);
    assert_eq!(place(159, 40, 0), 0);
    assert_eq!(place(160, 40, 0), 0x0200);
    assert_eq!(place(168, 40, 0), 0);
    assert_eq!(place(100, 7, 0), 0x0200);
    assert_eq!(place(100, 8, 0), 0);
    assert_eq!(place(100, 100, 0), 0);
    assert_eq!(place(100, 101, 0), 0x0200);
    // A border extension counts as border.
    assert_eq!(place(8, 40, 1), 0x0200);
    assert_eq!(place(100, 15, 2), 0x0200);
    assert_eq!(place(100, 16, 2), 0);
}

#[test]
fn a_frame_without_a_picture_is_all_border() {
    let mut screen = vec![[0; WIDTH]; HEIGHT];
    picture::blank(&coloured(), &mut screen);
    assert!(screen.iter().flatten().all(|colour| *colour == 9));
}
