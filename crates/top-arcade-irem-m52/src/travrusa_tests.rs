// SPDX-License-Identifier: MPL-2.0
//! Original graphics on the board of Traverse USA. Offsets and orders are
//! single-source expectations, as qualified in `travrusa.rs`.

use alloc::vec;
use top_state::{Form, Scratch, StateError, Stateful, decode};

use crate::{
    Board, FRAME_TICKS, LINE_TICKS, RegionError, Regions, Video,
    Video::{ShotRider, ShotRiderBootleg, Traverse},
    board_tests::{record, save, synced},
    tests::program,
};

const BLACK: [u8; 3] = [0; 3];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
/// Start of vertical blanking.
const BLANK: u64 = 256 * LINE_TICKS;

fn regions() -> Regions {
    let mut main = vec![0; 0x8000];
    main[0] = 0x76;
    let mut text = vec![0; 0x6000];
    // Tile 257 has pen 4 at the top left. Tile 2 is all pen 1, tile 3 is all
    // pen 6.
    text[0x4000 + 257 * 8] = 0x80;
    text[16..24].fill(0xff);
    text[0x2018..0x2020].fill(0xff);
    text[0x4018..0x4020].fill(0xff);
    let mut sprites = vec![0; 0x6000];
    // Sprite 1 has pen 4 at the top left and pen 1 in the first column of
    // byte 16, which is the upper right or the lower left.
    sprites[0x4000 + 32] = 0x80;
    sprites[32 + 16] = 0x80;
    // Sprite 2 is solid.
    sprites[64..96].fill(0xff);
    let mut proms = vec![0; 0x320];
    // Road: pen 1 green, pen 4 red, pen 1 of colour 1 blue and pen 6 of
    // colour 15 red.
    (proms[1], proms[4], proms[9], proms[0x7e]) = (0x38, 0xc0, 7, 0xc0);
    // Sprites: pen 4 red, pen 1 green, and pen 1 of colour 1 blue.
    (proms[0x201], proms[0x202], proms[0x203]) = (0xc0, 0x38, 7);
    (proms[0x224], proms[0x221], proms[0x229]) = (1, 2, 3);
    Regions {
        main: main.into(),
        sound: program(0x10).into(),
        text: text.into(),
        sprites: sprites.into(),
        backgrounds: [].into(),
        proms: proms.into(),
    }
}

fn boot(video: Video, code: &[u8]) -> Board {
    let mut regions = regions();
    regions.main[..code.len()].copy_from_slice(code);
    Board::new(video, regions, [0xff, 0xfd]).unwrap()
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
fn the_road_scrolls_and_the_instruments_stay() {
    let mut board = boot(Traverse, &[0x76]);
    assert_eq!(board.frame_rgb().len(), 240 * 256 * 3);
    // The first visible cell of lines 0 and 192.
    put(&mut board, 0x8002, &[1, 0x40, 2, 0x01]);
    put(&mut board, 0x8c02, &[1, 0x70, 1, 0x50, 1, 0x60]);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 0), RED);
    assert_eq!(pixel(&board, 1, 0), BLACK);
    assert_eq!(pixel(&board, 8, 0), BLUE);
    assert_eq!(pixel(&board, 15, 7), BLUE);
    assert_eq!(pixel(&board, 16, 0), BLACK);
    assert_eq!(pixel(&board, 7, 199), RED);
    assert_eq!(pixel(&board, 0, 192), BLACK);
    // Bit 4 alone turns a cell upside down and bit 5 alone exchanges its sides.
    assert_eq!(pixel(&board, 8, 199), RED);
    assert_eq!(pixel(&board, 23, 192), RED);
    // Three pixels to the left of the wrap.
    put(&mut board, 0x9000, &[253]);
    put(&mut board, 0xa000, &[0xff]);
    show(&mut board);
    assert_eq!(pixel(&board, 3, 0), RED);
    assert_eq!(pixel(&board, 7, 199), RED);
    put(&mut board, 0xa000, &[0]);
    show(&mut board);
    assert_eq!(pixel(&board, 3, 0), BLACK);
    assert_eq!([0x8003, 0x9000].map(|at| board.hw.read(at)), [0x40, 0xff]);
}

#[test]
fn a_sprite_mirrors_clips_and_goes_behind_the_tunnel() {
    let mut board = boot(Traverse, &[0x76]);
    for (attribute, red, green) in [
        (0, (32, 100), (40, 100)),
        (0x40, (47, 100), (39, 100)),
        (0x80, (32, 115), (40, 115)),
        (0xc0, (47, 115), (39, 115)),
    ] {
        put(&mut board, 0xc800, &[140, attribute, 1, 40]);
        show(&mut board);
        assert_eq!(pixel(&board, red.0, red.1), RED);
        assert_eq!(pixel(&board, green.0, green.1), GREEN);
        assert_eq!(pixel(&board, 34, 101), BLACK);
    }
    // The first sprite is in front, and a sprite ends at line 191.
    put(
        &mut board,
        0xc800,
        &[140, 0, 2, 40, 140, 1, 2, 44, 50, 0, 2, 250],
    );
    // The last table entry. It comes back at the left edge.
    put(&mut board, 0xc9fc, &[50, 1, 2, 252]);
    // A tunnel over the first sprite, and the same pen in another colour.
    put(&mut board, 0x8000 + (13 * 64 + 5) * 2, &[3, 0x0f, 3, 0]);
    show(&mut board);
    assert_eq!(pixel(&board, 47, 100), GREEN);
    assert_eq!(pixel(&board, 48, 100), BLUE);
    assert_eq!(pixel(&board, 239, 191), BLACK);
    assert_eq!(pixel(&board, 3, 190), BLUE);
    assert_eq!(pixel(&board, 4, 190), BLACK);
    assert_eq!(pixel(&board, 32, 103), GREEN);
    assert_eq!(pixel(&board, 32, 104), RED);
    assert_eq!(pixel(&board, 40, 104), GREEN);
    put(&mut board, 0xc808, &[50, 0, 2, 246, 50, 1, 2, 0]);
    show(&mut board);
    assert_eq!(pixel(&board, 238, 191), GREEN);
    assert_eq!(pixel(&board, 238, 192), BLACK);
    assert_eq!(pixel(&board, 7, 191), BLUE);
    assert_eq!(pixel(&board, 8, 191), BLACK);
    // A flip is the mirror image.
    put(&mut board, 0xd001, &[1]);
    show(&mut board);
    assert_eq!(pixel(&board, 1, 64), GREEN);
    assert_eq!(pixel(&board, 1, 63), BLACK);
    assert_eq!(pixel(&board, 207, 151), RED);
}

#[test]
fn shot_rider_has_its_own_sprite_order_colours_and_port() {
    let mut board = boot(ShotRiderBootleg, &[0x76]);
    put(&mut board, 0xc800, &[140, 0, 1, 40]);
    put(&mut board, 0x8002, &[2, 0]);
    show(&mut board);
    assert_eq!(pixel(&board, 32, 100), RED);
    assert_eq!(pixel(&board, 32, 108), GREEN);
    assert_eq!(pixel(&board, 40, 100), BLACK);
    assert_eq!(pixel(&board, 0, 0), GREEN);
    assert_eq!([0x11, 0x10].map(|port| board.hw.input(port)), [0x88, 0xff]);

    let mut regions = regions();
    // Red and the high green bits, then blue and the low green bit.
    (regions.proms[1], regions.proms[0x101]) = (0x0f, 0x0f);
    (regions.proms[9], regions.proms[0x109]) = (0x01, 0x08);
    let mut board = Board::new(ShotRider, regions, [0xff; 2]).unwrap();
    put(&mut board, 0xc800, &[140, 0, 1, 40]);
    put(&mut board, 0x8002, &[2, 0, 2, 1]);
    show(&mut board);
    // Without its lowest bit, red does not reach the full level.
    assert_eq!(pixel(&board, 0, 0), [222, 255, 255]);
    assert_eq!(pixel(&board, 8, 0), [0, 104, 0]);
    assert_eq!(pixel(&board, 32, 100), [222, 0, 0]);
    assert_eq!(board.hw.input(0x11), 0xff);
}

#[test]
fn blanking_holds_the_interrupt_until_it_ends() {
    // LD SP,F000; IM 1; EI; HALT; JR to the HALT. The handler counts.
    let code = [0x31, 0, 0xf0, 0xed, 0x56, 0xfb, 0x76, 0x18, 0xfd];
    let count = |video| {
        let mut regions = regions();
        regions.main[..code.len()].copy_from_slice(&code);
        regions.main[0x38..0x3e].copy_from_slice(&[0x21, 0x10, 0xe0, 0x34, 0xfb, 0xc9]);
        let mut board = Board::new(video, regions, [0xff; 2]).unwrap();
        board.advance(BLANK, |_, _| {});
        assert!(board.hw.regs.irq);
        board.advance(26 * LINE_TICKS, |_, _| {});
        assert!(!board.hw.regs.irq);
        let count = board.hw.read(0xe010);
        board.advance(BLANK, |_, _| {});
        assert!(board.hw.read(0xe010).wrapping_sub(count) <= 1);
        count
    };
    // 4992 clocks of the Z80 hold more than one pass of 48 or 52 clocks.
    let slow = count(Traverse);
    assert!((90..=110).contains(&slow), "{slow}");
    let fast = count(ShotRider);
    assert!((180..=210).contains(&fast), "{fast}");
}

#[test]
fn the_fast_clock_keeps_its_count_in_any_slice() {
    for tick in [0, 1, 127, 128, 384, FRAME_TICKS * 1_000 + 77] {
        let clock = ShotRider.clock(tick);
        assert_eq!(clock, (tick * 125).div_ceil(128));
        assert!(ShotRider.tick(clock) >= tick);
        assert!(clock == 0 || ShotRider.tick(clock - 1) < tick);
    }
    // A command, then work RAM and road traffic for ever.
    let code = [
        0x3e, 0x23, 0x32, 0, 0xd0, 0x3a, 0, 0xef, 0x3c, 0x32, 0, 0xef, 0x32, 1, 0x80, 0x18, 0xf4,
    ];
    let mut live = synced(boot(ShotRider, &code));
    for cut in [411, 100 * LINE_TICKS + 29, FRAME_TICKS + 1] {
        let ticks = cut - live.sys.tick();
        live.sys.advance(ticks, |_, _| {});
        let mut copy = synced(boot(ShotRider, &code));
        let mut scratch = Scratch::new(copy.sys.scalars());
        decode(&mut copy, Form::Positional, &save(&mut live), &mut scratch).unwrap();
        assert_eq!(record(&mut live.sys, 1_300), record(&mut copy.sys, 1_300));
        assert_eq!(save(&mut live), save(&mut copy));
    }
    assert_eq!(live.sys.sound().cpu().ram()[1], 0x23);
}

#[test]
fn reset_keeps_the_road_and_each_board_refuses_the_other() {
    let mut board = boot(ShotRider, &[0x76]);
    show(&mut board);
    put(&mut board, 0x9000, &[7]);
    put(&mut board, 0xa000, &[1]);
    put(&mut board, 0xd001, &[1]);
    board.reset();
    assert_eq!(board.hw.regs.video, [7, 1, 0, 0, 0, 0, 0]);
    Board::validate(&board.scalars(), board.config()).unwrap();
    for video in [Traverse, ShotRiderBootleg] {
        let other = boot(video, &[0x76]);
        assert_eq!(other.config().fitted(), Ok(video));
        assert_eq!(
            Board::validate(&board.scalars(), other.config()),
            Err(StateError::Identity)
        );
    }
    let mut images = regions();
    images.sprites = vec![0; 0xc000].into();
    assert_eq!(
        Board::new(Traverse, images, [0; 2]).err(),
        Some(RegionError::Sprites)
    );
}
