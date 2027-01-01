// SPDX-License-Identifier: MPL-2.0
//! Original programs and graphics. Offsets, orders and weights are
//! single-source expectations, as qualified in `lib.rs` and `m52.rs`.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_time::Time;

use crate::{
    Board, Event, FRAME_TICKS, Inputs, LINE_TICKS, RegionError, Regions, Scalars,
    Video::M52,
    m52::CONTROL,
    map::FLIP,
    samples,
    sound::{Layout, MAX_COUNT, Snapshot, SoundBoard},
    sound_cycles,
    tests::program,
};

const WIDTH: usize = 240;
const HEIGHT: usize = 252;
const BLACK: [u8; 3] = [0; 3];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
/// Start of vertical blanking.
const BLANK: u64 = 274 * LINE_TICKS;

/// The Z80 halts at once and the sound CPU plays a tone.
fn regions() -> Regions {
    let mut main = vec![0; 0x4000];
    main[0] = 0x76;
    let mut proms = vec![0; 0x340];
    proms[..4].copy_from_slice(&[0xc0, 0x07, 0x38, 0xff]);
    // Each background colour is its own number.
    for (colour, entry) in (0..32).zip(&mut proms[0x200..0x220]) {
        *entry = colour;
    }
    proms[0x220..0x224].copy_from_slice(&[0, 0x07, 0x38, 0xc0]);
    // Sprite colour 0 shows pen n in colour n, sprite colour 1 is all green.
    for (pen, entry) in (0..8).zip(&mut proms[0x240..]) {
        *entry = pen & 3;
    }
    proms[0x248..0x250].fill(2);
    Regions {
        main: main.into(),
        sound: program(0x10).into(),
        text: vec![0; 0x2000].into(),
        sprites: vec![0; 0x2000].into(),
        backgrounds: vec![0; 0x3000].into(),
        proms: proms.into(),
    }
}

fn boot(mut regions: Regions, code: &[u8]) -> Board {
    regions.main[..code.len()].copy_from_slice(code);
    let mut board = Board::new(M52, regions, [0xfe, 0xfd]).unwrap();
    board.hw.regs.video[CONTROL] = 0x20;
    board
}

fn run(board: &mut Board, ticks: u64) {
    board.advance(ticks, |_, _| {});
}

/// Show the next complete picture.
fn show(board: &mut Board) {
    run(board, FRAME_TICKS);
}

fn pixel(board: &Board, x: usize, y: usize) -> [u8; 3] {
    let at = (y * WIDTH + x) * 3;
    board.frame_rgb()[at..at + 3].try_into().unwrap()
}

#[test]
fn the_program_reads_contacts_switches_and_the_scroll_check() {
    let mut code = vec![];
    for port in 0..5 {
        // LD A,(D000+n); LD (E000+n),A
        code.extend([0x3a, port, 0xd0, 0x32, port, 0xe0]);
    }
    code.push(0x76);
    let mut board = boot(regions(), &code);
    board.set_inputs(Inputs {
        ports: [1, 2, 0x80],
    });
    run(&mut board, 4_000);
    assert_eq!(
        board.hw.work.bytes()[..5],
        [0xfe, 0xfd, 0x7f, 0xfe, 0xfd],
        "a closed contact pulls its bit down"
    );
    for (x, check) in [(0, 0), (0x7f, 7), (0xff, 6), (0x85, 3)] {
        board.hw.output(0x40, x);
        assert_eq!([0x8800, 0x8fff].map(|at| board.hw.read(at)), [check; 2]);
    }
    // Mirrors of the text and work RAM end at their own block.
    assert!(!board.hw.write(0xe7ff, 9));
    assert!(!board.hw.write(0x87ff, 8));
    assert_eq!(
        [0xe7ff, 0x87ff, 0xe800].map(|at| board.hw.read(at)),
        [9, 8, 0xff]
    );
    assert!(!board.hw.write(0, 1));
    assert_eq!(board.hw.read(0), 0x3a);
}

#[test]
fn blanking_interrupts_once_and_waits_for_the_acknowledge() {
    // LD SP,E800; IM 1; EI; HALT; JR to the HALT.
    let mut regions = regions();
    regions.main[0x38..0x3e].copy_from_slice(&[0x21, 0x10, 0xe0, 0x34, 0xfb, 0xc9]);
    let code = [0x31, 0, 0xe8, 0xed, 0x56, 0xfb, 0x76, 0x18, 0xfd];
    let mut board = boot(regions, &code);
    run(&mut board, BLANK);
    assert!(board.hw.regs.irq);
    assert_eq!(board.hw.read(0xe010), 0);
    for count in 1..4 {
        run(&mut board, 400);
        assert!(!board.hw.regs.irq);
        assert_eq!(board.hw.read(0xe010), count);
        run(&mut board, FRAME_TICKS - 400);
    }
    // A program that never enables interrupts leaves the request up.
    let mut board = boot(self::regions(), &[0xf3, 0x76]);
    run(&mut board, 3 * FRAME_TICKS);
    assert!(board.hw.regs.irq);
}

#[test]
fn a_command_reaches_the_sound_board_and_samples_keep_their_count() {
    let code = [0x3e, 0x23, 0x32, 0, 0xd0, 0x3e, 0xa3, 0x32, 4, 0xd0, 0x76];
    let mut board = boot(regions(), &code);
    // The first command interrupts, and the second one ends the request.
    run(&mut board, 40);
    assert_eq!(board.sound().cpu().ram()[2], 0);
    let mut count = 0;
    let mut peak = 0;
    for ticks in [1, 5, 122, 7, 377, BLANK - 552, 384, FRAME_TICKS] {
        let mut last = board.tick();
        board.advance(ticks, |tick, event| {
            assert!(tick >= last);
            last = tick;
            if let Event::Mono(sample) = event {
                count += 1;
                peak = peak.max(sample);
            }
        });
        assert!(last <= board.tick());
        assert_eq!(count, samples(board.tick()));
    }
    assert_eq!(board.sound().cpu().ram()[1], 0xa3);
    assert!(peak > 1_000);
    assert_eq!(samples(6_144_000), 47_999);
    assert_eq!(samples(6_144_000 + 7), 48_000);
}

#[test]
fn text_is_opaque_at_the_top_and_scrolls_at_the_bottom() {
    let mut regions = regions();
    // One pixel: pen 1 in character 1 and pen 2 in character 257.
    regions.text[8] = 0x80;
    regions.text[0x1000 + 257 * 8] = 0x80;
    let mut board = boot(regions, &[0x76]);
    for row in [1, 7, 23, 24] {
        board.hw.write(0x8000 + row * 32 + 1, 1);
    }
    board.hw.write(0x8400 + 24 * 32 + 1, 0x80);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 2), RED);
    assert_eq!(pixel(&board, 1, 2), BLUE);
    assert_eq!(pixel(&board, 239, 49), BLUE);
    assert_eq!(pixel(&board, 0, 50), RED);
    assert_eq!(pixel(&board, 1, 50), BLACK);
    assert_eq!(pixel(&board, 0, 178), RED);
    assert_eq!(pixel(&board, 0, 186), GREEN);
    board.hw.output(0x1f, 5);
    show(&mut board);
    assert_eq!(pixel(&board, 0, 178), RED);
    assert_eq!(pixel(&board, 0, 186), BLACK);
    assert_eq!(pixel(&board, 5, 186), GREEN);
}

#[test]
fn backgrounds_follow_their_control_and_fill_what_is_below() {
    let mut regions = regions();
    // Pen 1 in the mountains and the hills, pen 2 in the city.
    regions.backgrounds[0] = 0x80;
    regions.backgrounds[0x1000] = 0x80;
    regions.backgrounds[0x2000] = 0x08;
    let mut board = boot(regions, &[0x76]);
    for (port, value) in [(0x40, 112), (0x60, 70), (0x80, 62), (0xa0, 70)] {
        board.hw.output(port, value);
    }
    let mountain = [151, 0, 0];
    // Control, then the pixels of the mountains, near image and lower part.
    for (control, far, near, fill) in [
        (0, mountain, [33, 0, 0], [104, 0, 0]),
        (2, mountain, [71, 71, 0], [104, 71, 0]),
        (6, mountain, BLACK, [151, 33, 0]),
        (0x10, BLACK, [33, 0, 0], [104, 0, 0]),
        (0x20, BLACK, BLACK, BLACK),
    ] {
        board.hw.output(0xc0, control);
        show(&mut board);
        assert_eq!(pixel(&board, 50, 64), far, "{control:x}");
        assert_eq!(pixel(&board, 100, 64), near, "{control:x}");
        assert_eq!(pixel(&board, 51, 64), BLACK);
        assert_eq!(pixel(&board, 0, 127), BLACK);
        assert_eq!(pixel(&board, 0, 128), fill, "{control:x}");
    }
    // The fill goes down to the two lines that the top of the text covers.
    board.hw.output(0xc0, 0x10);
    board.hw.output(0x60, 0);
    show(&mut board);
    assert_eq!(pixel(&board, 9, 249), [104, 0, 0]);
    assert_eq!(pixel(&board, 9, 250), BLUE);
}

fn sprite(board: &mut Board, slot: usize, bytes: [u8; 4]) {
    for (at, byte) in (0xc800 + slot * 4..).zip(bytes) {
        board.hw.write(at, byte);
    }
}

fn sprite_board() -> Board {
    let mut regions = regions();
    // Sprite 1 has pen 2 at the top left and pen 1 at the bottom right.
    regions.sprites[32] = 0x80;
    regions.sprites[0x1000 + 63] = 1;
    // Sprite 2 is solid.
    regions.sprites[64..96].fill(0xff);
    regions.sprites[0x1040..0x1060].fill(0xff);
    boot(regions, &[0x76])
}

#[test]
fn sprites_flip_clip_and_keep_their_order() {
    const GREEN: [u8; 3] = [0, 200, 0];
    const BLUE: [u8; 3] = [0, 0, 200];
    const RED: [u8; 3] = [193, 0, 0];
    let mut board = sprite_board();
    for (attribute, green, blue) in [
        (0, (100, 100), (115, 115)),
        (0x40, (115, 100), (100, 115)),
        (0x80, (100, 115), (115, 100)),
        (0xc0, (115, 115), (100, 100)),
    ] {
        sprite(&mut board, 0, [135, attribute, 1, 107]);
        show(&mut board);
        assert_eq!(pixel(&board, green.0, green.1), GREEN);
        assert_eq!(pixel(&board, blue.0, blue.1), BLUE);
        assert_eq!(pixel(&board, 101, 101), BLACK);
    }
    sprite(&mut board, 0, [135, 0, 2, 107]);
    sprite(&mut board, 1, [135, 1, 2, 111]);
    sprite(&mut board, 2, [135, 0, 2, 0]);
    sprite(&mut board, 3, [135, 0, 2, 240]);
    show(&mut board);
    // The first of a group is in front of the second.
    assert_eq!(pixel(&board, 115, 100), RED);
    assert_eq!(pixel(&board, 116, 100), GREEN);
    assert_eq!(pixel(&board, 8, 100), RED);
    assert_eq!(pixel(&board, 9, 100), BLACK);
    assert_eq!(pixel(&board, 232, 100), BLACK);
    assert_eq!(pixel(&board, 233, 100), RED);
    // The next group is in front of both.
    sprite(&mut board, 16, [135, 1, 2, 107]);
    show(&mut board);
    assert_eq!(pixel(&board, 100, 100), GREEN);
    // The table has 64 entries.
    sprite(&mut board, 64, [100, 0, 2, 107]);
    show(&mut board);
    assert_eq!(pixel(&board, 100, 140), BLACK);
}

#[test]
fn a_flip_mirrors_the_picture_and_moves_sprites_by_two_lines() {
    let mut board = sprite_board();
    sprite(&mut board, 0, [135, 0, 1, 107]);
    board.hw.write(0xd001, 0);
    show(&mut board);
    let upright = board.frame_rgb().to_vec();
    board.hw.write(0xd001, 1);
    show(&mut board);
    assert_eq!(pixel(&board, 139, 153), [0, 200, 0]);
    assert_eq!(pixel(&board, 124, 138), [0, 0, 200]);
    // The opaque text is an exact mirror image.
    assert_eq!(upright[..3], BLUE);
    assert_eq!(pixel(&board, WIDTH - 1, HEIGHT - 50), BLUE);
    assert_eq!(pixel(&board, WIDTH - 1, HEIGHT - 51), BLACK);
    // The DIP switch turns the same picture again.
    board.hw.dips[1] = 0xfc;
    board.hw.write(0xd7fd, 1);
    show(&mut board);
    assert_eq!(board.frame_rgb(), upright);
}

/// A command, then work RAM traffic for ever.
fn busy() -> Board {
    let code = [
        0x3e, 0x23, 0x32, 0, 0xd0, 0x3a, 0, 0xe0, 0x3c, 0x32, 0, 0xe0, 0x32, 1, 0x80, 0x18, 0xf4,
    ];
    boot(regions(), &code)
}

fn machine() -> Synced<Board> {
    synced(busy())
}

pub(crate) fn synced(board: Board) -> Synced<Board> {
    Synced::new(
        board,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [5; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

pub(crate) fn save(board: &mut Synced<Board>) -> Vec<u8> {
    board.set_cut(Time::arcade(board.sys.tick()));
    let mut data = vec![0; size_bound(board)];
    let mut scratch = Scratch::new(board.sys.scalars());
    encode(board, Form::Positional, &mut data, &mut scratch).unwrap();
    data
}

pub(crate) fn record(board: &mut Board, ticks: u64) -> Vec<(u64, i16)> {
    let mut out = Vec::new();
    board.advance(ticks, |at, event| {
        out.push(match event {
            Event::Mono(sample) => (at, sample),
            Event::Frame(rgb) => (
                at,
                rgb.iter().fold(0, |sum: i16, &v| {
                    sum.wrapping_mul(31).wrapping_add(v.into())
                }),
            ),
        });
    });
    out
}

#[test]
fn slices_do_not_change_the_result() {
    let mut whole = machine();
    let mut parts = machine();
    let total = FRAME_TICKS + 5_000;
    let expected = record(&mut whole.sys, total);
    let mut events = Vec::new();
    let mut step = 1;
    while parts.sys.tick() < total {
        let ticks = step.min(total - parts.sys.tick());
        events.extend(record(&mut parts.sys, ticks));
        step = step * 5 % 1_021;
    }
    assert_eq!(events, expected);
    assert_eq!(save(&mut parts), save(&mut whole));
}

#[test]
fn a_saved_board_goes_on_from_any_cut() {
    for cut in [
        3,
        155,
        411,
        100 * LINE_TICKS + 29,
        BLANK - 1,
        BLANK,
        FRAME_TICKS + 1,
    ] {
        let mut live = machine();
        run(&mut live.sys, cut);
        let mut copy = machine();
        let mut scratch = Scratch::new(copy.sys.scalars());
        decode(&mut copy, Form::Positional, &save(&mut live), &mut scratch).unwrap();
        assert_eq!(record(&mut live.sys, 1_300), record(&mut copy.sys, 1_300));
        assert_eq!(save(&mut live), save(&mut copy));
    }
}

#[test]
fn reset_keeps_the_clock_the_ram_and_the_text_scroll() {
    let mut board = busy();
    board.hw.output(0, 9);
    board.hw.output(0x40, 7);
    run(&mut board, 10_001);
    let count = board.hw.read(0xe000);
    board.reset();
    assert_eq!(board.tick(), 10_001);
    assert_eq!(board.hw.regs.video, [9, 0, 0, 0, 0, 0, 0]);
    assert_eq!(board.hw.read(0xe000), count);
    Board::validate(&board.scalars(), board.config()).unwrap();
    run(&mut board, 1_000);
    assert_ne!(board.hw.read(0xe000), count);
}

#[test]
fn bad_sockets_and_states_are_refused() {
    let mut short = regions();
    short.proms = vec![0; 0x33f].into();
    assert_eq!(
        Board::new(M52, short, [0; 2]).err(),
        Some(RegionError::Proms)
    );
    let mut short = regions();
    short.main = vec![0; 0x2000].into();
    assert_eq!(
        Board::new(M52, short, [0; 2]).err(),
        Some(RegionError::Main)
    );

    let mut board = busy();
    for _ in 0..1_500 {
        run(&mut board, 1);
        Board::validate(&board.scalars(), board.config()).unwrap();
    }
    while board.hw.regs.bus.pending_effect().is_none() {
        run(&mut board, 1);
    }
    let invalid = |change: fn(&mut Scalars)| {
        let mut state = board.scalars();
        change(&mut state);
        assert_eq!(
            Board::validate(&state, board.config()),
            Err(StateError::InvalidScalar)
        );
    };
    invalid(|state| state.regs.video[FLIP] = 2);
    invalid(|state| state.regs.tick += LINE_TICKS);
    let other = Board::new(M52, regions(), [0xfe, 0xfc]).unwrap();
    assert_eq!(
        Board::validate(&board.scalars(), other.config()),
        Err(StateError::Identity)
    );
}

#[test]
fn a_board_at_the_tick_limit_is_refused() {
    let at = |tick| {
        let mut board = busy();
        board.hw.regs.tick = tick;
        board.reset();
        let sound = Snapshot::at(sound_cycles(tick));
        board.sound = SoundBoard::from_snapshot(Layout::Small, &sound).unwrap();
        board
    };
    let check = |board: &Board| Board::validate(&board.scalars(), board.config());
    let mut board = at(MAX_COUNT - 1);
    assert_eq!(check(&board), Ok(()));
    run(&mut board, FRAME_TICKS);
    assert_eq!(board.tick(), MAX_COUNT - 1 + FRAME_TICKS);
    // Everything else in these states agrees with the tick.
    assert_eq!(check(&board), Err(StateError::InvalidScalar));
    assert_eq!(check(&at(MAX_COUNT)), Err(StateError::InvalidScalar));
}
