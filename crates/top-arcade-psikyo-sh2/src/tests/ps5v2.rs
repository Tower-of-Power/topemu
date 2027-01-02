// SPDX-License-Identifier: MPL-2.0
//! What PS5V2 adds to PS5: graphics with empty sockets, and for TGM2 a
//! raster of its own on a grid twice as fine and sticks with a gate.

use super::{
    COUNT, Program, THROUGH, compare, log, long, mixed_on, one_colour_on, open, ps5, sound,
};
use crate::{Board, Clock, Contacts, Event, Irq, Profile, panel};
use alloc::{vec, vec::Vec};
use ps5::{INPUTS5, SOUND5, VIDEO5};
use top_bus::Size;

const GRID: Clock = Clock::new(Profile::TGM2.raster());
/// Clocks and ticks of a field of 443 by 262 dots, eight crystal cycles each.
const CLOCKS: u64 = 464_264;
const FIELD: u64 = CLOCKS * 14;

pub(super) fn mixed() -> Program {
    mixed_on(Profile::TGM2)
}

pub(super) fn sounds() -> Program {
    sound::sounds_at(Program::on(Profile::TGM2), SOUND5 + THROUGH)
}

#[test]
fn the_window_shows_the_chips_and_nothing_in_the_empty_sockets() {
    const PAGE: usize = 0x2_0000;
    // The first chips sit at 4 MiB and the last ones end at 44 MiB.
    const PAGES: [u32; 6] = [0, 31, 32, 351, 352, 0xfff];
    let mut p = Program::on(Profile::DRAGNBLZ);
    let mut graphics = vec![0_u8; 352 * PAGE];
    for page in [32_u8, 33, 255] {
        let at = usize::from(page) * PAGE;
        graphics[at..at + 4].copy_from_slice(&[0x5a, 0, 0, page]);
        graphics[at + PAGE - 4..at + PAGE].copy_from_slice(&[0xa5, 0, 0, page]);
    }
    let last = 351 * PAGE;
    graphics[last..last + 4].copy_from_slice(&[1, 2, 3, 4]);
    graphics[last + PAGE - 4..].copy_from_slice(&[5, 6, 7, 8]);
    p.graphics = graphics.into();
    p.bus();
    let mut to = COUNT;
    for page in PAGES {
        p.store(VIDEO5 + THROUGH + 0x5_fff0, Size::Long, page);
        for offset in [0x6_0000, 0x7_fffc] {
            ps5::copy(&mut p, VIDEO5 + offset, to);
            to += 4;
        }
    }
    p.sleep();
    let mut board = p.board();
    board.run_to(7 * 20_000);
    assert_eq!(
        ps5::copied(&board, 12),
        [
            0,
            0,
            0,
            0,
            0x5a00_0020,
            0xa500_0020,
            0x0102_0304,
            0x0506_0708,
            0,
            0,
            0,
            0
        ]
    );
}

#[test]
fn a_busy_program_matches_the_oracle_for_two_fields_of_tgm2() {
    let (board, trace) = compare(mixed, 2 * CLOCKS + 3000, 1000, |_| {});
    assert_eq!(long(board.video_banks(), 0x100), 0x1000);
    let log = log(&board);
    assert!(log.contains(&4) && log.contains(&72));
    let blanks = trace
        .iter()
        .filter(|(_, event)| *event == Event::VerticalBlank)
        .map(|&(tick, _)| tick);
    assert!(blanks.eq([FIELD, 2 * FIELD]));
}

#[test]
fn a_field_of_tgm2_lasts_464264_clocks_whatever_the_cuts() {
    const FIELDS: u64 = 50;
    let end = FIELDS * FIELD + GRID.tick_of_clock(1000);
    for cuts in [
        &[1, 5, 13, 701, 21, 40_000, 3_250_001][..],
        &[6_499_695],
        &[FIELD],
    ] {
        let mut p = Program::on(Profile::TGM2);
        p.bus();
        p.interrupts();
        p.sleep();
        let mut board = p.board();
        board.record(true);
        for cut in cuts.iter().cycle() {
            if board.tick() == end {
                break;
            }
            board.run_to((board.tick() + cut).min(end));
        }
        let blanks: Vec<u64> = board
            .take_trace()
            .into_iter()
            .filter(|&(_, event)| event == Event::VerticalBlank)
            .map(|(tick, _)| tick)
            .collect();
        let expected: Vec<u64> = (1..=FIELDS).map(|n| n * FIELD).collect();
        assert_eq!(blanks, expected, "{cuts:?}");
        assert_eq!(log(&board), [4; 50]);
        assert!(!board.pending().has(Irq::VerticalBlank));
    }
}

#[test]
fn tgm2_shows_240_lines_after_22_blank_ones() {
    const DOT: u64 = 8 * 7;
    const LINE: u64 = 443 * DOT;
    let mut p = one_colour_on(Profile::TGM2);
    p.store(VIDEO5 + THROUGH + 0x4_0004, Size::Long, 0xffff_ff00);
    p.sleep();
    let mut board = p.board();
    let lit = |board: &Board| {
        let dots = board.frame_rgb().chunks_exact(3);
        dots.filter(|rgb| **rgb == [0xff; 3]).count()
    };
    let start = 22 * LINE;
    for (tick, dots) in [
        (start, 0),
        (start + 1, 1),
        (start + DOT, 1),
        (start + DOT + 1, 2),
        (start + 320 * DOT, 320),
        (start + LINE, 320),
        (start + LINE + 1, 321),
        (FIELD, 320 * 240),
    ] {
        board.run_to(tick);
        assert_eq!(lit(&board), dots, "tick {tick}");
    }
    assert_eq!(board.frame_rgb().len(), 320 * 240 * 3);
}

#[test]
fn a_stick_with_a_gate_reaches_the_port_with_one_direction() {
    let program = || {
        let mut p = Program::on(Profile::TGM2);
        p.bus();
        p.load(2, INPUTS5);
        p.load(3, COUNT);
        p.ops(&[0x6022, 0x2302, 0xaffc, 9]);
        p
    };
    let right = Contacts::RIGHT[0];
    let down = Contacts::DOWN[0];
    let rest = Contacts::BUTTON_3[0] | Contacts::UP[1] | Contacts::COIN_1;
    // Left and right at once, and up and down at once.
    let (board, _) = compare(program, 3000, 1000, |board| {
        board.set_contacts(Contacts {
            closed: Contacts::LEFT[0] | right | rest | Contacts::DOWN[1],
        });
    });
    let closed = Contacts::LEFT[0] | Contacts::DOWN[1] | rest & !Contacts::UP[1];
    assert_eq!(long(board.work_ram(), COUNT), open(closed));

    let mut board = program().board();
    let mut end = 1000;
    for (asked, closed) in [
        (right, right),
        (right | down, right),
        (right | down, right),
        (down, down),
        (right | down, down),
        (0, 0),
    ] {
        board.set_contacts(Contacts {
            closed: asked | rest,
        });
        end += 500;
        board.run_to(GRID.tick_of_clock(end));
        assert_eq!(
            long(board.work_ram(), COUNT),
            open(closed | rest),
            "{asked:x}"
        );
    }
}

#[test]
fn a_panel_key_reaches_the_port_as_a_row_and_a_column() {
    let program = || {
        let mut p = Program::on(Profile::MJGTASTE);
        p.bus();
        p.load(2, INPUTS5);
        p.load(3, COUNT);
        p.ops(&[0x6022, 0x2302, 0xaffc, 9]);
        p
    };
    // Key G and the first coin. A stick has no wire in this cabinet.
    let (board, _) = compare(program, 3000, 1000, |board| {
        board.set_contacts(Contacts {
            closed: Contacts::panel(1 << 6) | Contacts::UP[0] | Contacts::COIN_1,
        });
    });
    assert_eq!(long(board.work_ram(), COUNT), 0xbfef_fffe);

    // Start, then Start with Reach, then nothing.
    let mut board = program().board();
    let mut end = 1000;
    for (keys, value) in [
        (panel::START, 0xfb7f_ffff),
        (panel::START | 1 << 17, 0xf33f_ffff),
        (0, 0xffff_ffff),
    ] {
        board.set_contacts(Contacts {
            closed: Contacts::panel(keys),
        });
        end += 500;
        board.run_to(GRID.tick_of_clock(end));
        assert_eq!(long(board.work_ram(), COUNT), value, "{keys:x}");
    }
}
