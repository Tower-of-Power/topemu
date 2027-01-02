// SPDX-License-Identifier: MPL-2.0
//! What PS4 has of its own: the addresses of its devices, two heads that
//! share a beam, four players, sample pages and a speaker for each head.

use super::{
    BLANK, COUNT, Program, RAM, THROUGH, VIDEO, compare, compare_samples, difference, log, long,
    open, ps5, restored, same, serial_at, sound, ticks,
};
use crate::{
    Board, BoardKind, Contacts, Event, Harness, Irq, Profile, Raster, Region, StateError, Stateful,
};
use alloc::{boxed::Box, vec, vec::Vec};
use ps5::{copied, copy};
use top_bus::{Bus, CycleKind, Hold, Size};
use top_ymf278b::{WaveBus, Ymf278b};

const INPUTS4: u32 = 0x0580_0000;
const BANKS: u32 = 0x0580_0008;
const PADS: u32 = VIDEO + 0x3fe0;
const MIB: usize = 1 << 20;

fn ps4() -> Program {
    Program::on(Profile::HOTDEBUT)
}

#[test]
fn reads_find_the_devices_of_this_board() {
    const AT: [u32; 12] = [
        INPUTS4,
        INPUTS4 + 4,
        PADS,
        0x0200_0000,
        0x021f_fffc,
        VIDEO + 0x100,
        // Page 1 of the graphics, then the interrupt control.
        VIDEO + 0x6004,
        VIDEO + 0x3fe4,
        // The banks cannot be read, and the rest has nobody.
        BANKS,
        VIDEO + 0x3800,
        VIDEO + 0x8000,
        0x0220_0000,
    ];
    let program = || {
        let mut p = ps4();
        p.region = Region::from_pads(2).unwrap();
        let mut auxiliary = vec![0_u8; 2 * MIB];
        auxiliary[..4].copy_from_slice(&[1, 2, 3, 4]);
        auxiliary[2 * MIB - 4..].copy_from_slice(&[5, 6, 7, 8]);
        p.auxiliary = auxiliary.into();
        let mut graphics = vec![0_u8; 0x4000];
        graphics[0x2004..0x2008].copy_from_slice(&[9, 10, 11, 12]);
        p.graphics = graphics.into();
        p.bus();
        p.store(VIDEO + THROUGH + 0x100, Size::Long, 0x1122_3344);
        p.store(VIDEO + THROUGH + 0x3fec, Size::Long, 1);
        for (to, address) in (COUNT..).step_by(4).zip(AT) {
            copy(&mut p, address, to);
        }
        p.sleep();
        p
    };
    let closed = Contacts::ANSWERS[1][0] | Contacts::START_PS4[3] | Contacts::COIN_4;
    let (board, _) = compare(program, 14_000, 1, |board| {
        board.set_contacts(Contacts { closed });
    });
    assert_eq!(
        copied(&board, 12),
        [
            0xfdff_fff7,
            0xff7f_ffff,
            0x0012_0000,
            0x0102_0304,
            0x0506_0708,
            0x1122_3344,
            0x090a_0b0c,
            0,
            0,
            0,
            0,
            0
        ]
    );
    let counters = board.counters();
    assert_eq!((counters.feeds, counters.unmapped), (0, 8));
}

#[test]
fn four_players_reach_their_own_bytes() {
    let program = || {
        let mut p = ps4();
        p.bus();
        for (register, value) in [(2, INPUTS4), (3, COUNT), (4, INPUTS4 + 4), (5, COUNT + 4)] {
            p.load(register, value);
        }
        p.ops(&[0x6022, 0x2302, 0x6042, 0x2502, 0xaffa, 9]);
        p
    };
    for player in 0..4 {
        let mut closed = Contacts::START_PS4[player] | Contacts::COIN_3;
        for answer in [0, 3] {
            closed |= Contacts::ANSWERS[answer][player];
        }
        let (board, _) = compare(program, 3000, 1000, |board| {
            board.set_contacts(Contacts { closed });
        });
        let mut bytes = [0xff; 8];
        bytes[[0, 1, 4, 5][player]] = 0x76;
        bytes[3] = 0xfb;
        let found: Vec<u8> = copied(&board, 2)
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        assert_eq!(found, bytes, "{player}");
        assert_eq!(long(board.work_ram(), COUNT), open(closed & 0xffff_ffff));
    }
}

#[test]
fn a_column_of_both_panels_is_read_at_once() {
    let profile = Profile::new(BoardKind::Ps4, Raster::Dual224, Harness::MahjongMatrix).unwrap();
    let program = || {
        let mut p = Program::on(profile);
        p.bus();
        for (select, to) in [1, 8, 0xff, 0].into_iter().zip((COUNT..).step_by(8)) {
            p.store(BANKS + THROUGH + 2, Size::Byte, select);
            copy(&mut p, INPUTS4, to);
            copy(&mut p, INPUTS4 + 4, to + 4);
        }
        p.sleep();
        p
    };
    // Keys A and B on the first panel, H on the second one.
    let closed = Contacts::panel(3) | Contacts::panel(1 << 7) << 32;
    let (board, _) = compare(program, 10_000, 1, |board| {
        board.set_contacts(Contacts { closed });
    });
    let first = |i: usize| copied(&board, 8)[i] >> 24;
    assert_eq!([first(0), first(1)], [0xfe, 0xff]);
    assert_eq!(first(3), 0xfd);
    assert_eq!([first(6), first(7)], [0xff; 2]);
    // Every column at once shows every held row.
    assert_eq!(first(4) | first(5), 0xff);
    assert!(first(4) != 0xff && first(5) != 0xff);
}

#[test]
fn each_field_asks_once_for_level_4_until_its_own_byte_releases_it() {
    let program = |value: u32| {
        move || {
            let mut p = ps4();
            p.bus();
            p.interrupts();
            p.load(8, value);
            p.sleep();
            p
        }
    };
    let (board, trace) = compare(program(0), 3 * BLANK + 3000, 1000, |_| {});
    assert_eq!(log(&board), [4; 3]);
    let blanks = trace
        .iter()
        .filter(|(_, event)| *event == Event::VerticalBlank)
        .count();
    assert_eq!((blanks, board.counters().interrupts), (3, 3));
    assert!(!board.pending().has(Irq::VerticalBlank));
    for value in [0x40, 0x80, 0xc0] {
        let (board, _) = compare(program(value), BLANK + 3000, 1000, |_| {});
        assert!(log(&board).len() > 4, "{value:x}");
        assert!(board.pending().has(Irq::VerticalBlank));
    }
}

/// Both heads show the same object. Head 0 is darker, and the colour changes
/// all the time.
pub(super) fn busy() -> Program {
    let mut p = ps4();
    p.graphics = vec![0x11; 0x1_0000].into();
    p.bus();
    p.interrupts();
    for (offset, value) in [
        (0, 0xe000_f000),
        (4, 0),
        (0x2c04, 0x0000_6000),
        (0x3ff0, 0x40),
    ] {
        p.store(VIDEO + THROUGH + offset, Size::Long, value);
    }
    p.load(1, VIDEO + THROUGH + 0x4000 + 0x11 * 4);
    p.load(3, 0);
    // r0 = r3 << 8, store it, add 3 to r3 and again.
    p.ops(&[0x6033, 0x4018, 0x2102, 0x7303, 0xaffa, 9]);
    p
}

#[test]
fn a_colour_changes_at_the_same_dot_on_both_heads() {
    let (board, _) = compare(busy, 2 * BLANK + 10, 1000, |_| {});
    let dim = |part: u8| u8::try_from(u32::from(part) * 63 / 127).unwrap();
    let mut colours = 0;
    let mut before = [0; 3];
    assert_eq!(board.frame_rgb().len(), 640 * 240 * 3);
    for (line, row) in board.frame_rgb().chunks_exact(640 * 3).enumerate() {
        let (left, right) = row.split_at(320 * 3);
        for (at, (dark, full)) in left.chunks_exact(3).zip(right.chunks_exact(3)).enumerate() {
            assert_eq!(dark, [full[0], full[1], full[2]].map(dim), "{line} {at}");
            assert_eq!(full == [0; 3], at >= 256, "{line} {at}");
            if at < 256 && full != before {
                before.copy_from_slice(full);
                colours += 1;
            }
        }
    }
    assert!(colours > 5_000, "{colours}");
}

#[test]
fn a_field_cut_in_the_middle_goes_on_with_both_heads() {
    let end = ticks(2 * BLANK + 10);
    let mut whole = busy().board();
    whole.run_to(end);
    for middle in [BLANK + 100_000, BLANK + 300_001] {
        let mut board = busy().board();
        board.set_balanced(true);
        board.run_to(ticks(middle) + 3);
        let mut other = restored(&board, busy);
        same(&other, &board);
        other.run_to(end);
        same(&other, &whole);
    }
}

/// Pages and columns after each write to the selectors.
#[test]
fn each_selector_follows_its_own_nibble() {
    const WRITES: [(u32, Size, u32, [u8; 4], u8); 8] = [
        (0, Size::Long, 0x7654_1200, [4, 5, 6, 7], 0x12),
        (0, Size::Byte, 0x21, [4, 5, 1, 2], 0x12),
        (1, Size::Byte, 0x30, [0, 3, 1, 2], 0x12),
        // Eight pages are fitted, so 8, 9 and F do nothing.
        (0, Size::Word, 0x8f49, [0, 4, 1, 2], 0x12),
        (2, Size::Byte, 0x5a, [0, 4, 1, 2], 0x5a),
        (2, Size::Word, 0x0f77, [0, 4, 1, 2], 0x0f),
        (3, Size::Byte, 0xff, [0, 4, 1, 2], 0x0f),
        (0, Size::Word, 0x3210, [0, 1, 2, 3], 0x0f),
    ];
    for count in 0..=WRITES.len() {
        let mut p = ps4();
        p.samples = vec![0; 7 * MIB + 1].into();
        p.bus();
        for &(at, size, value, ..) in &WRITES[..count] {
            p.store(BANKS + THROUGH + at, size, value);
        }
        p.sleep();
        let mut board = p.board();
        board.run_to(ticks(10_000));
        let expected = WRITES[..count]
            .last()
            .map_or(([0, 1, 2, 3], 0), |&(.., pages, select)| (pages, select));
        let regs = &board.io.regs;
        assert_eq!((regs.pages, regs.select), expected, "after {count}");
    }
}

/// Window 0 with one of two pages.
struct Banked {
    bytes: Box<[u8]>,
    page: usize,
}

impl WaveBus for Banked {
    fn read(&mut self, address: u32) -> u8 {
        let at = self.page * MIB + address as usize;
        self.bytes.get(at).copied().unwrap_or(0)
    }
}

/// The ROM of `sound` twice, with another loop in the second page.
fn pages() -> Box<[u8]> {
    let page = sound::rom();
    let mut rom = vec![0; MIB];
    rom[..page.len()].copy_from_slice(&page);
    rom.extend(page.iter().map(|byte| byte ^ 0x80));
    rom.into()
}

/// A voice on one side plays while window 0 goes from page to page.
pub(super) fn voices() -> Program {
    let mut p = ps4();
    p.samples = pages();
    p.bus();
    sound::voice(&mut p, sound::PORTS, 0x87);
    p.load(2, BANKS + THROUGH + 1);
    p.ops(&[0xe000]);
    let start = p.pc;
    // Store r0, change its page, wait.
    p.ops(&[0x2200, 0xca01, 0xe37f]);
    let wait = p.pc;
    p.ops(&[0x4310]);
    p.back(wait, false);
    p.back(start, true);
    p
}

#[test]
fn a_voice_follows_its_page_and_each_head_has_its_side() {
    const END: u64 = 300_000;
    let (board, trace, samples) = compare_samples(voices, END, 1000, |_| {});
    let mut chip = Ymf278b::new();
    let mut rom = Banked {
        bytes: pages(),
        page: 0,
    };
    let mut levels = [const { Vec::new() }; 2];
    let mut moves = 0;
    for &(tick, event) in &trace {
        let Event::Strobe {
            kind,
            address,
            data,
            ..
        } = event
        else {
            continue;
        };
        let data = data.to_le_bytes()[0];
        let clock = tick / 7;
        if address == BANKS + 1 {
            sound::collect(&mut chip, clock, &mut rom, &mut levels);
            assert_eq!(kind, CycleKind::Write);
            rom.page = usize::from(data & 15);
            moves += 1;
        } else if address & !7 == sound::PORTS - THROUGH {
            sound::collect(&mut chip, clock, &mut rom, &mut levels);
            let port = address.to_le_bytes()[0] & 7;
            if kind.is_write() {
                chip.write(port, data, &mut rom);
            } else {
                assert_eq!(chip.read(port, &mut rom), data, "tick {tick}");
            }
        }
    }
    sound::collect(&mut chip, END - 1, &mut rom, &mut levels);
    assert!(moves > 20, "{moves}");

    // Head 0 is on the left and gets the right halves.
    let [left, right] = levels.map(|side| sound::means(&side, END * 7, 7, sound::WHOLE));
    let expected: Vec<_> = right
        .iter()
        .zip(&left)
        .map(|(&(tick, [first, _]), &(_, [second, _]))| (tick, [first, second]))
        .collect();
    assert_eq!(difference(&samples, &expected), None);
    let loud = |side: usize| {
        samples
            .iter()
            .filter(|(_, both)| both[side].abs() > 500)
            .count()
    };
    let sides = [loud(0), loud(1)];
    assert!(
        sides.contains(&0) && sides.iter().sum::<usize>() > 200,
        "{sides:?}"
    );

    // The same with a restore in the middle of the voice.
    let mut half = voices().board();
    half.run_to(ticks(END / 2));
    let mut other = restored(&half, voices);
    other.run_to(ticks(END));
    same(&other, &board);
}

#[test]
fn the_eeprom_sits_in_the_second_lane() {
    let (board, _) = compare(|| serial_at(ps4(), PADS + 1), 80_000, 1000, |_| {});
    assert_eq!(board.eeprom()[5], 0x5a);
    assert_eq!(long(board.work_ram(), COUNT), 1);
}

#[test]
fn only_this_board_has_moving_selectors_in_its_states() {
    for (profile, moves) in [(Profile::HOTDEBUT, true), (Profile::GUNBIRD2, false)] {
        let mut p = Program::on(profile);
        p.sleep();
        let mut board = p.board();
        board.run_to(10_000);
        let check = |pages, select| {
            let mut state = board.scalars();
            (state.board.pages, state.board.select) = (pages, select);
            Board::validate(&state, board.config())
        };
        assert_eq!(check([0, 1, 2, 3], 0), Ok(()));
        let refused = Err(StateError::InvalidScalar);
        let moved = if moves { Ok(()) } else { refused };
        assert_eq!(check([15, 0, 0, 7], 0), moved);
        assert_eq!(check([0, 1, 2, 3], 0xff), moved);
        assert_eq!(check([0, 1, 2, 16], 0), refused);
    }
}

#[test]
fn the_bus_vouches_for_the_memories_of_this_board() {
    let mut p = ps4();
    p.bus();
    p.sleep();
    let mut board = p.board();
    board.run_to(ticks(1000));
    let at = board.io.regs.free * crate::clock::LOCAL + 1000;
    let ask = |addr| board.io.holds_until(at, addr, Size::Long, Hold::Read);
    for addr in [0, 0x0200_0000, 0x021f_fffc, RAM] {
        assert_eq!(ask(addr), u64::MAX, "{addr:08x}");
    }
    for addr in [0x0220_0000, VIDEO, VIDEO + 0x6000, INPUTS4, BANKS] {
        assert_eq!(ask(addr), 0, "{addr:08x}");
    }
}
