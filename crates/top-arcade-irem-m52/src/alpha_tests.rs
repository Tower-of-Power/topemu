// SPDX-License-Identifier: MPL-2.0
//! Original graphics on the board of Alpha One. Offsets and orders are
//! single-source expectations, as qualified in `m52.rs`.

use alloc::vec;
use top_state::{Form, Scratch, StateError, Stateful, decode};

use crate::{
    Board, FRAME_TICKS, LINE_TICKS, RegionError, Regions,
    Video::{Alpha, M52},
    board_tests::{record, save, synced},
    tests::program,
};

const BLACK: [u8; 3] = [0; 3];
const TEXT: [u8; 3] = [255, 0, 0];
const RED: [u8; 3] = [193, 0, 0];
const GREEN: [u8; 3] = [0, 200, 0];
const BLUE: [u8; 3] = [0, 0, 200];

fn regions() -> Regions {
    let mut main = vec![0; 0x7000];
    (main[0], main[0x6fff]) = (0x76, 0x5a);
    let mut text = vec![0; 0x2000];
    text[8] = 0x80;
    let mut sprites = vec![0; 0x3000];
    // Sprite 1 has pens 2, 1 and 4 at the left of its first three rows.
    (sprites[32], sprites[0x1021], sprites[0x2022]) = (0x80, 0x80, 0x80);
    let mut backgrounds = vec![0; 0x4000];
    // Pen 1 at the left of the last line, and of the first line of the other.
    backgrounds[127 * 64] = 0x80;
    backgrounds[0x2000] = 0x80;
    let mut proms = vec![0; 0x340];
    proms[1] = 7;
    for (colour, entry) in (0..32).zip(&mut proms[0x200..0x220]) {
        *entry = colour;
    }
    proms[0x221..0x224].copy_from_slice(&[0x07, 0x38, 0xc0]);
    (proms[0x241], proms[0x242], proms[0x244]) = (1, 2, 3);
    Regions {
        main: main.into(),
        sound: program(0x10).into(),
        text: text.into(),
        sprites: sprites.into(),
        backgrounds: backgrounds.into(),
        proms: proms.into(),
    }
}

fn boot(code: &[u8]) -> Board {
    let mut regions = regions();
    regions.main[..code.len()].copy_from_slice(code);
    let mut board = Board::new(Alpha, regions, [0xee, 0]).unwrap();
    board.hw.output(0xc0, 0x20);
    board
}

fn show(board: &mut Board) {
    board.advance(FRAME_TICKS, |_, _| {});
}

fn pixel(board: &Board, x: usize, y: usize) -> [u8; 3] {
    let at = (y * 240 + x) * 3;
    board.frame_rgb()[at..at + 3].try_into().unwrap()
}

fn put(board: &mut Board, at: usize, bytes: &[u8]) {
    for (at, &byte) in (at..).zip(bytes) {
        assert!(!board.hw.write(at, byte));
    }
}

#[test]
fn the_program_and_the_work_ram_are_larger() {
    let mut board = boot(&[0x76]);
    put(&mut board, 0xe000, &[1]);
    put(&mut board, 0xefff, &[2]);
    put(&mut board, 0xf000, &[3]);
    let read = [0x6fff, 0x7107, 0xe000, 0xefff, 0xf000, 0xc800];
    let read = read.map(|at| board.hw.read(at));
    assert_eq!(read, [0x5a, 0, 1, 2, 0xff, 0xff]);
    board.hw.output(0x40, 0x85);
    assert_eq!(board.hw.read(0x8800), 3);
    board.advance(272 * LINE_TICKS - 1, |_, _| {});
    assert!(!board.hw.regs.irq);
    board.advance(1, |_, _| {});
    assert!(board.hw.regs.irq);
}

#[test]
fn only_the_first_quarter_of_the_text_stays() {
    let mut board = boot(&[0x76]);
    for row in [0, 7, 8, 31] {
        put(&mut board, 0x8000 + row * 32 + 1, &[1]);
    }
    board.hw.output(0, 5);
    show(&mut board);
    for (row, column) in [(0, 0), (56, 0), (64, 5), (248, 5)] {
        assert_eq!(pixel(&board, column, row), TEXT);
        assert_eq!(pixel(&board, 5 - column, row), BLACK);
    }
}

#[test]
fn stars_have_128_lines_and_no_colour_below() {
    let mut board = boot(&[0x76]);
    for (port, value) in [(0x40, 112), (0x60, 70), (0x80, 62), (0xa0, 70)] {
        board.hw.output(port, value);
    }
    let (far, near) = ([151, 0, 0], [33, 0, 0]);
    for (control, colours) in [
        (0, [far, near]),
        (0x10, [BLACK, near]),
        // There is no city.
        (2, [far, BLACK]),
        (0x20, [BLACK; 2]),
    ] {
        board.hw.output(0xc0, control);
        show(&mut board);
        let seen = [pixel(&board, 50, 197), pixel(&board, 100, 70)];
        assert_eq!(seen, colours, "{control:x}");
        for line in [134, 196, 198, 255] {
            assert_eq!(pixel(&board, 50, line), BLACK);
        }
    }
}

#[test]
fn sprites_have_three_planes_and_a_longer_table() {
    let mut board = boot(&[0x76]);
    // Colour bits 4 and 5 have no function.
    put(&mut board, 0xc800, &[141, 0x30, 1, 107]);
    put(&mut board, 0xc9fc, &[141, 0, 1, 157]);
    put(&mut board, 0xca00, &[141, 0, 1, 207]);
    put(&mut board, 0xd001, &[0]);
    show(&mut board);
    for x in [100, 150] {
        let seen = [100, 101, 102, 103].map(|y| pixel(&board, x, y));
        assert_eq!(seen, [GREEN, BLUE, RED, BLACK]);
    }
    assert_eq!(pixel(&board, 200, 100), BLACK);
    put(&mut board, 0xd001, &[1]);
    show(&mut board);
    let seen = [157, 156, 155].map(|y| pixel(&board, 139, y));
    assert_eq!(seen, [GREEN, BLUE, RED]);
}

#[test]
fn the_last_80_sprites_are_one_group() {
    // The first entry of each pair is one line above the other.
    for (upper, lower, seen) in [
        (0xc800, 0xc804, BLUE),
        (0xc800, 0xc840, GREEN),
        (0xc8a4, 0xc924, GREEN),
        (0xc8c4, 0xc924, BLUE),
        (0xc924, 0xc8c4, GREEN),
    ] {
        let mut board = boot(&[0x76]);
        put(&mut board, upper, &[141, 0, 1, 107]);
        put(&mut board, lower, &[140, 0, 1, 107]);
        show(&mut board);
        assert_eq!(pixel(&board, 100, 101), seen, "{upper:x} {lower:x}");
    }
}

#[test]
fn a_cut_resumes_and_other_boards_refuse_the_state() {
    // A command, then work RAM, the text scroll and a cell for ever.
    let code = [
        0x3e, 0x23, 0x32, 0, 0xd0, 0x3a, 0, 0xe8, 0x3c, 0x32, 0, 0xe8, 0xd3, 0, 0x32, 1, 0x81,
        0x18, 0xf2,
    ];
    let mut live = synced(boot(&code));
    for cut in [411, 100 * LINE_TICKS + 29, FRAME_TICKS + 1] {
        let ticks = cut - live.sys.tick();
        live.sys.advance(ticks, |_, _| {});
        let mut copy = synced(boot(&code));
        let mut scratch = Scratch::new(copy.sys.scalars());
        decode(&mut copy, Form::Positional, &save(&mut live), &mut scratch).unwrap();
        assert_eq!(record(&mut live.sys, 1_300), record(&mut copy.sys, 1_300));
        assert_eq!(save(&mut live), save(&mut copy));
    }
    let scroll = live.sys.hw.regs.video[0];
    live.sys.reset();
    assert_eq!(live.sys.hw.regs.video, [scroll, 0, 0, 0, 0, 0, 0]);
    assert_eq!(live.sys.config().fitted(), Ok(Alpha));
    assert!(!Alpha.holds_interrupt());

    let fit = |video, program, sprites, backgrounds| {
        let mut regions = regions();
        regions.main = vec![0; program].into();
        regions.sprites = vec![0; sprites].into();
        regions.backgrounds = vec![0; backgrounds].into();
        Board::new(video, regions, [0xee, 0])
    };
    let other = fit(M52, 0x4000, 0x2000, 0x3000).unwrap();
    assert_eq!(
        Board::validate(&live.sys.scalars(), other.config()),
        Err(StateError::Identity)
    );
    for (sprites, backgrounds, error) in [
        (0x2000, 0x4000, RegionError::Sprites),
        (0x3000, 0x3000, RegionError::Backgrounds),
    ] {
        let board = fit(Alpha, 0x7000, sprites, backgrounds);
        assert_eq!(board.err(), Some(error));
    }
}
