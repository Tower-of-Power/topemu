// SPDX-License-Identifier: MPL-2.0
//! Original graphics on an M57. Offsets and orders are single-source
//! expectations, as qualified in `m57.rs`.

use alloc::vec;
use top_state::{Form, Scratch, StateError, Stateful, decode};

use crate::{
    Board, FRAME_TICKS, LINE_TICKS, RegionError, Regions,
    Video::{M57, Traverse},
    board_tests::{record, save, synced},
    tests::program,
};

const BLACK: [u8; 3] = [0; 3];
/// Without its lowest bit, red does not reach the full level.
const RED: [u8; 3] = [222, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn regions() -> Regions {
    let mut main = vec![0; 0x8000];
    main[0] = 0x76;
    let mut text = vec![0; 0x6000];
    // Tile 257 has pen 4 at the top left, and tile 2 is all pen 1.
    text[0x4000 + 257 * 8] = 0x80;
    text[16..24].fill(0xff);
    let mut sprites = vec![0; 0xc000];
    // Pen 4 at the top left of block 1, pen 1 at the bottom right of 65.
    sprites[32] = 0x80;
    sprites[0x8000 + 65 * 32 + 31] = 1;
    // Block 386 is solid, and it is the upper half of sprite 2 in bank 3.
    sprites[0x8000 + 386 * 32..][..32].fill(0xff);
    let mut proms = vec![0; 0x320];
    // Sea: pen 1 green, pen 4 red, and pen 1 of colour 1 blue.
    (proms[1], proms[0x101]) = (8, 3);
    proms[0x104] = 0x0c;
    proms[9] = 7;
    // Sprites: pen 4 red, pen 1 green, and pen 1 of colour 1 blue.
    (proms[0x201], proms[0x202], proms[0x203]) = (0xc0, 0x38, 7);
    (proms[0x224], proms[0x221], proms[0x229]) = (0x0e, 0x0d, 0x0c);
    Regions {
        main: main.into(),
        sound: program(0x10).into(),
        text: text.into(),
        sprites: sprites.into(),
        backgrounds: [].into(),
        proms: proms.into(),
    }
}

fn boot(code: &[u8]) -> Board {
    let mut regions = regions();
    regions.main[..code.len()].copy_from_slice(code);
    Board::new(M57, regions, [0xff, 0xfd]).unwrap()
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

/// The address of a cell of the sea.
fn cell(row: usize, column: usize) -> usize {
    0x8000 + (row * 32 + column) * 2
}

#[test]
fn the_sky_stays_the_coast_wraps_and_the_sea_bends() {
    let mut board = boot(&[0x76]);
    assert_eq!(board.frame_rgb().len(), 240 * 240 * 3);
    put(
        &mut board,
        cell(1, 1),
        &[0x40, 1, 0x70, 1, 1, 2, 0x50, 1, 0x60, 1],
    );
    put(&mut board, cell(8, 1), &[0x40, 1]);
    put(&mut board, cell(16, 1), &[0x40, 1]);
    put(&mut board, cell(16, 30), &[0, 2]);
    // No line uses the offsets of lines 0–63 and 65–127.
    put(&mut board, 0x9000, &[9; 0x40]);
    put(&mut board, 0x9041, &[9; 0x3f]);
    put(&mut board, 0x9040, &[250]);
    // Lines 128 and 129.
    put(&mut board, 0x9080, &[0xfd, 0]);
    put(&mut board, 0x9180, &[0xff, 1]);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 0), RED);
    assert_eq!(pixel(&board, 1, 0), BLACK);
    assert_eq!(pixel(&board, 15, 7), RED);
    assert_eq!(pixel(&board, 16, 0), BLUE);
    // Bit 4 alone turns a cell upside down and bit 5 alone exchanges its sides.
    assert_eq!(pixel(&board, 24, 7), RED);
    assert_eq!(pixel(&board, 39, 0), RED);
    // Six pixels to the right, with a wrap.
    assert_eq!(pixel(&board, 6, 56), RED);
    assert_eq!(pixel(&board, 0, 56), BLACK);
    // Three pixels to the right, where the first one repeats.
    for x in 0..=3 {
        assert_eq!(pixel(&board, x, 120), RED);
    }
    assert_eq!(pixel(&board, 4, 120), BLACK);
    assert_eq!(pixel(&board, 234, 120), BLACK);
    assert_eq!(pixel(&board, 235, 120), GREEN);
    // Far to the left, the last pixel fills the line.
    assert_eq!(pixel(&board, 0, 121), GREEN);
    assert_eq!(pixel(&board, 239, 121), GREEN);
    assert_eq!(pixel(&board, 0, 122), BLACK);
    assert_eq!(pixel(&board, 232, 122), GREEN);
    let read = [0x8042, 0x9180, 0x9200, 0xc820, 0xe800];
    let read = read.map(|at| board.hw.read(at));
    assert_eq!(read, [0x40, 0xff, 0xff, 0xff, 0xff]);
}

#[test]
fn a_tall_sprite_mirrors_clips_and_keeps_its_order() {
    let mut board = boot(&[0x76]);
    // Line 100 is row 92 of the picture.
    for (attribute, red, green) in [
        (0, (32, 92), (47, 123)),
        (0x40, (47, 92), (32, 123)),
        (0x80, (32, 123), (47, 92)),
        (0xc0, (47, 123), (32, 92)),
    ] {
        put(&mut board, 0xc820, &[124, attribute, 1, 40]);
        show(&mut board);
        assert_eq!(pixel(&board, red.0, red.1), RED);
        assert_eq!(pixel(&board, green.0, green.1), GREEN);
        assert_eq!(pixel(&board, 40, 100), BLACK);
    }
    // Code bit 6 has no function, and the first sprite is in front.
    put(
        &mut board,
        0xc820,
        &[124, 0x20, 0xc2, 40, 124, 0x21, 0x82, 44],
    );
    // The last table entry stays at the right edge. The one before it is
    // below the picture.
    put(
        &mut board,
        0xc8f8,
        &[193, 0x20, 0x82, 90, 192, 0x21, 0x82, 246],
    );
    show(&mut board);
    assert_eq!(pixel(&board, 47, 107), GREEN);
    assert_eq!(pixel(&board, 48, 107), BLUE);
    assert_eq!(pixel(&board, 40, 108), BLACK);
    assert_eq!(pixel(&board, 237, 24), BLACK);
    assert_eq!(pixel(&board, 238, 24), BLUE);
    assert_eq!(pixel(&board, 239, 39), BLUE);
    assert_eq!(pixel(&board, 0, 24), BLACK);
    assert_eq!(pixel(&board, 84, 0), BLACK);
    // A flip is the mirror image.
    put(&mut board, 0xd001, &[1]);
    show(&mut board);
    assert_eq!(pixel(&board, 1, 215), BLUE);
    assert_eq!(pixel(&board, 2, 215), BLACK);
    assert_eq!(pixel(&board, 192, 132), GREEN);
}

#[test]
fn a_cut_resumes_in_any_slice() {
    // A command, then work RAM, a line offset and a sprite for ever.
    let code = [
        0x3e, 0x23, 0x32, 0, 0xd0, 0x3a, 0, 0xe7, 0x3c, 0x32, 0, 0xe7, 0x32, 0x80, 0x90, 0x32,
        0x23, 0xc8, 0x18, 0xf1,
    ];
    let mut live = synced(boot(&code));
    put(&mut live.sys, cell(16, 1), &[0x40, 1]);
    put(&mut live.sys, 0xc820, &[124, 0x20, 0x82]);
    for cut in [411, 100 * LINE_TICKS + 29, FRAME_TICKS + 1] {
        let ticks = cut - live.sys.tick();
        live.sys.advance(ticks, |_, _| {});
        let mut copy = synced(boot(&code));
        let mut scratch = Scratch::new(copy.sys.scalars());
        decode(&mut copy, Form::Positional, &save(&mut live), &mut scratch).unwrap();
        assert_eq!(record(&mut live.sys, 1_300), record(&mut copy.sys, 1_300));
        assert_eq!(save(&mut live), save(&mut copy));
    }
    assert_eq!(live.sys.sound().cpu().ram()[1], 0x23);
}

#[test]
fn reset_keeps_the_sea_and_the_board_refuses_other_sockets() {
    assert!(!M57.holds_interrupt());
    let mut board = boot(&[0x76]);
    show(&mut board);
    put(&mut board, 0x9040, &[7]);
    put(&mut board, 0xd001, &[1]);
    board.reset();
    assert_eq!(board.hw.regs.video, [0; 7]);
    assert_eq!(board.hw.read(0x9040), 7);
    assert_eq!(board.config().fitted(), Ok(M57));
    Board::validate(&board.scalars(), board.config()).unwrap();
    let mut small = regions();
    small.sprites = vec![0; 0x6000].into();
    let other = Board::new(Traverse, small, [0xff, 0xfd]).unwrap();
    assert_eq!(
        Board::validate(&board.scalars(), other.config()),
        Err(StateError::Identity)
    );
    let mut images = regions();
    images.proms = vec![0; 0x520].into();
    assert_eq!(
        Board::new(M57, images, [0; 2]).err(),
        Some(RegionError::Proms)
    );
}
