// SPDX-License-Identifier: MPL-2.0
//! Original graphics on an M58. Offsets and orders are single-source
//! expectations, as qualified in `m58.rs`.

use alloc::vec;
use top_state::{Form, Scratch, StateError, Stateful, decode};

use crate::{
    Board, FRAME_TICKS, LINE_TICKS, RegionError, Regions,
    Video::{M52, M58},
    board_tests::{record, save, synced},
    tests::program,
};

const BLACK: [u8; 3] = [0; 3];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const SPRITE_RED: [u8; 3] = [193, 0, 0];
const SPRITE_GREEN: [u8; 3] = [0, 200, 0];

fn regions() -> Regions {
    let mut main = vec![0; 0x6000];
    main[0] = 0x76;
    let mut text = vec![0; 0x6000];
    // Tile 257 has pen 4 at the top left, and tile 2 is all pen 1.
    text[0x4000 + 257 * 8] = 0x80;
    text[16..24].fill(0xff);
    let mut sprites = vec![0; 0xc000];
    // Pen 4 at the top left of block 1, pen 1 at the bottom right of 65.
    sprites[0x8000 + 32] = 0x80;
    sprites[65 * 32 + 31] = 1;
    // Block 2 is solid.
    sprites[64..96].fill(0xff);
    let mut proms = vec![0; 0x520];
    // Field: pen 1 green, pen 4 red, and pen 1 of colour 1 blue.
    (proms[1], proms[0x101]) = (8, 3);
    proms[0x104] = 0x0c;
    proms[9] = 7;
    // Sprites: pen 4 red and pen 1 green.
    (proms[0x201], proms[0x202]) = (0xc0, 0x38);
    (proms[0x224], proms[0x221]) = (1, 2);
    // Pen 1 of sprite colour 1 is red.
    proms[0x229] = 1;
    // Panel: pen 2 red and pen 1 blue for lines 16–19.
    proms[0x420 + 18] = 0x0c;
    proms[0x320 + 17] = 7;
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
    let mut board = Board::new(M58, regions, [0xff, 0xfd]).unwrap();
    board.hw.write(0xa800, 1);
    board
}

fn show(board: &mut Board) {
    board.advance(FRAME_TICKS, |_, _| {});
}

fn pixel(board: &Board, x: usize, y: usize) -> [u8; 3] {
    let at = (y * 256 + x) * 3;
    board.frame_rgb()[at..at + 3].try_into().unwrap()
}

fn put(board: &mut Board, at: usize, bytes: &[u8]) {
    for (at, &byte) in (at..).zip(bytes) {
        assert!(!board.hw.write(at, byte));
    }
}

#[test]
fn the_field_joins_two_halves_and_wraps() {
    let mut board = boot(&[0x76]);
    assert_eq!(board.frame_rgb().len(), 256 * 224 * 3);
    // Row 2 of the left half, then of the right half.
    put(&mut board, 0x8080, &[1, 0x40, 2, 0x01]);
    put(&mut board, 0x8880, &[2, 0]);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 0), RED);
    assert_eq!(pixel(&board, 1, 0), BLACK);
    assert_eq!(pixel(&board, 8, 0), BLUE);
    assert_eq!(pixel(&board, 15, 7), BLUE);
    assert_eq!(pixel(&board, 16, 0), BLACK);
    put(&mut board, 0x8081, &[0x60]);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 0), BLACK);
    assert_eq!(pixel(&board, 7, 0), RED);
    // The right half comes in, 3 lines lower. Then the left one again.
    put(&mut board, 0xa000, &[250]);
    put(&mut board, 0xa400, &[0xfd]);
    show(&mut board);
    assert_eq!(pixel(&board, 5, 3), BLACK);
    assert_eq!(pixel(&board, 6, 3), GREEN);
    assert_eq!(pixel(&board, 6, 2), BLACK);
    put(&mut board, 0xa200, &[1]);
    show(&mut board);
    assert_eq!(pixel(&board, 6, 3), BLACK);
    assert_eq!(pixel(&board, 13, 3), RED);
    // The program can read the field back, but not the panel.
    put(&mut board, 0x9000, &[5]);
    assert_eq!([0x8080, 0x9000].map(|at| board.hw.read(at)), [1, 0xff]);
}

#[test]
fn a_sprite_has_two_blocks_and_the_first_is_in_front() {
    let mut board = boot(&[0x76]);
    for (attribute, red, green) in [
        (0, (40, 100), (55, 131)),
        (0x40, (55, 100), (40, 131)),
        (0x80, (40, 131), (55, 100)),
        (0xc0, (55, 131), (40, 100)),
    ] {
        // Bit 6 of the code has no effect.
        for code in [1, 0x41] {
            put(&mut board, 0xc820, &[110, attribute, code, 40]);
            show(&mut board);
            assert_eq!(pixel(&board, red.0, red.1), SPRITE_RED);
            assert_eq!(pixel(&board, green.0, green.1), SPRITE_GREEN);
            assert_eq!(pixel(&board, 41, 101), BLACK);
        }
    }
    put(&mut board, 0xc820, &[110, 0x20, 1, 40]);
    show(&mut board);
    assert_eq!(pixel(&board, 40, 100), BLACK);
    put(
        &mut board,
        0xc820,
        &[110, 0, 2, 40, 110, 1, 2, 44, 110, 0, 2, 250],
    );
    show(&mut board);
    assert_eq!(pixel(&board, 55, 100), SPRITE_GREEN);
    assert_eq!(pixel(&board, 56, 100), SPRITE_RED);
    assert_eq!(pixel(&board, 255, 100), SPRITE_GREEN);
    assert_eq!(pixel(&board, 0, 100), BLACK);
    assert_eq!(board.hw.read(0xc822), 2);
}

#[test]
fn the_panel_covers_the_right_edge_until_it_is_hidden() {
    let mut board = boot(&[0x76]);
    // `boot` hides the panel.
    put(&mut board, 0xa800, &[0]);
    // Green cells below the panel, and a sprite.
    for cell in 0..32 {
        put(&mut board, 0x8080 + cell * 2, &[2, 0]);
    }
    put(&mut board, 0xc820, &[210, 1, 2, 204]);
    put(&mut board, 0x9103, &[0x10]);
    put(&mut board, 0x910e, &[0x08]);
    // The two columns before the edge, and the last one, are not visible.
    put(&mut board, 0x9101, &[0xff, 0xff]);
    put(&mut board, 0x910f, &[0xff]);
    show(&mut board);
    assert_eq!(pixel(&board, 203, 0), GREEN);
    assert_eq!(pixel(&board, 207, 0), SPRITE_RED);
    assert_eq!(pixel(&board, 208, 0), RED);
    assert_eq!(pixel(&board, 209, 0), BLACK);
    assert_eq!(pixel(&board, 254, 0), BLACK);
    assert_eq!(pixel(&board, 255, 0), BLUE);
    put(&mut board, 0xa800, &[1]);
    show(&mut board);
    assert_eq!(pixel(&board, 208, 0), SPRITE_RED);
    assert_eq!(pixel(&board, 255, 0), GREEN);
    // A flip is the mirror image, with the panel at the left.
    put(&mut board, 0xa800, &[0]);
    put(&mut board, 0xd001, &[1]);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 223), BLUE);
    assert_eq!(pixel(&board, 47, 223), RED);
    assert_eq!(pixel(&board, 52, 223), GREEN);
}

#[test]
fn the_large_sound_board_answers_and_a_saved_board_goes_on() {
    // A command, then work RAM and field traffic for ever.
    let code = [
        0x3e, 0x23, 0x32, 0, 0xd0, 0x3a, 0, 0xef, 0x3c, 0x32, 0, 0xef, 0x32, 1, 0x80, 0x18, 0xf4,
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
    assert_eq!(live.sys.sound().cpu().ram()[1], 0x23);
    assert_ne!(live.sys.hw.read(0xef00), 0);
}

#[test]
fn reset_keeps_the_field_and_each_board_refuses_the_other() {
    let mut board = boot(&[0x76]);
    put(&mut board, 0xa000, &[7]);
    put(&mut board, 0xd001, &[1]);
    board.reset();
    assert_eq!(board.hw.regs.video, [7, 0, 0, 1, 0, 0, 0]);
    Board::validate(&board.scalars(), board.config()).unwrap();
    assert_eq!(
        Board::new(M52, regions(), [0; 2]).err(),
        Some(RegionError::Main)
    );
    let mut images = regions();
    images.backgrounds = vec![0; 0x3000].into();
    assert_eq!(
        Board::new(M58, images, [0; 2]).err(),
        Some(RegionError::Backgrounds)
    );
    let other = Board::new(M58, regions(), [0xff, 0xfc]).unwrap();
    assert_eq!(
        Board::validate(&board.scalars(), other.config()),
        Err(StateError::Identity)
    );
}

#[test]
fn a_tied_contact_reads_low_and_is_not_a_held_input() {
    let mut board = boot(&[0x76]);
    assert_eq!(board.hw.read(0xd001), 0xff);
    board.tie_low(1, 0x10);
    assert_eq!(board.hw.read(0xd001), 0xef);
    assert_eq!(board.hw.read(0xd002), 0xff);
    assert!(board.scalars().holds(crate::Inputs::default()));
}
