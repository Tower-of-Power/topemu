// SPDX-License-Identifier: MPL-2.0
//! The devices that PS5 has at other addresses than PS3-V1. Each one must
//! answer at its own address and no longer at the old one.

use super::{
    BLANK, COUNT, Program, SERIAL, THROUGH, VIDEO, compare, log, long, restored, same, serial_at,
    sound, ticks,
};
use crate::{Board, Contacts, Irq, Profile, Region};
use alloc::{vec, vec::Vec};
use top_bus::{Bus, Hold, Size};

pub(super) const VIDEO5: u32 = 0x0400_0000;
pub(super) const SOUND5: u32 = 0x0310_0000;
pub(super) const INPUTS5: u32 = 0x0300_0000;
const AUXILIARY5: u32 = 0x0500_0000;
const CONTROL: u32 = 0x5_ffdd;

fn ps5() -> Program {
    Program::on(Profile::GUNBIRD2)
}

/// Copy the long at each address to the work RAM.
fn copies(p: &mut Program, addresses: &[u32]) {
    for (to, &address) in (COUNT..).step_by(4).zip(addresses) {
        copy(p, address, to);
    }
}

pub(super) fn copy(p: &mut Program, from: u32, to: u32) {
    p.load(1, from);
    p.ops(&[0x6212]);
    p.load(1, to);
    p.ops(&[0x2122]);
}

pub(super) fn copied(board: &Board, count: u32) -> Vec<u32> {
    (0..count)
        .map(|i| long(board.work_ram(), COUNT + 4 * i))
        .collect()
}

#[test]
fn reads_find_the_devices_at_their_new_addresses_alone() {
    const AT: [u32; 14] = [
        INPUTS5,
        INPUTS5 + 4,
        AUXILIARY5,
        AUXILIARY5 + 0x7_fffc,
        VIDEO5 + 0x100,
        // Tile 0 through the graphics window, then the interrupt control.
        VIDEO5 + 0x6_0000,
        VIDEO5 + CONTROL - 1,
        // Where PS3-V1 has them, and the ends of the new ranges.
        0x0580_0000,
        0x0580_0004,
        0x0200_0000,
        VIDEO + 0x100,
        VIDEO + 0x6_0000,
        INPUTS5 + 8,
        AUXILIARY5 + 0x8_0000,
    ];
    let count = u32::try_from(AT.len()).unwrap();
    for (pads, port) in [(0, 0x1000_0000), (1, 0x1100_0000), (2, 0x1200_0000)] {
        let program = || {
            let mut p = ps5();
            p.region = Region::from_pads(pads).unwrap();
            let mut auxiliary = vec![0_u8; 0x8_0000];
            auxiliary[..4].copy_from_slice(&[1, 2, 3, 4]);
            auxiliary[0x7_fffc..].copy_from_slice(&[5, 6, 7, 8]);
            p.auxiliary = auxiliary.into();
            p.bus();
            p.store(VIDEO5 + THROUGH + 0x100, Size::Long, 0x1122_3344);
            p.store(VIDEO + THROUGH + 0x100, Size::Long, 0xdead_beef);
            copies(&mut p, &AT);
            p.sleep();
            p
        };
        let closed = Contacts::LEFT[0] | Contacts::BUTTON_2[0] | Contacts::COIN_2;
        let (board, _) = compare(program, 12_000, 1, |board| {
            board.set_contacts(Contacts { closed });
        });
        let mut expected = vec![
            0xebff_fffd,
            port,
            0x0102_0304,
            0x0506_0708,
            0x1122_3344,
            0x1111_1111,
        ];
        expected.resize(AT.len(), 0);
        assert_eq!(copied(&board, count), expected);
        assert_eq!(long(board.video_banks(), 0x100), 0x1122_3344);
        assert_eq!(board.counters().feeds, 0);
    }
}

#[test]
fn the_sound_chip_moved() {
    let program = |port: u32| {
        move || {
            let mut p = ps5();
            p.bus();
            p.store(port + THROUGH, Size::Byte, 0x20);
            p.store(port + THROUGH + 1, Size::Byte, 0x5a);
            p.sleep();
            p
        }
    };
    for (port, answers) in [(SOUND5, true), (0x0500_0000, false)] {
        let (board, _) = compare(program(port), 4000, 1000, |_| {});
        assert_eq!(sound::marked(&board), answers, "{port:08x}");
    }
}

#[test]
fn only_the_new_interrupt_control_releases_vertical_blank() {
    let program = |control: u32| {
        move || {
            let mut p = ps5();
            p.bus();
            p.interrupts();
            p.load(9, control + CONTROL + THROUGH);
            p.sleep();
            p
        }
    };
    let (board, _) = compare(program(VIDEO5), BLANK + 3000, 1000, |_| {});
    assert_eq!(log(&board), [4]);
    assert!(!board.pending().has(Irq::VerticalBlank));
    let (board, _) = compare(program(VIDEO), BLANK + 3000, 1000, |_| {});
    let log = log(&board);
    assert!(log.len() > 4 && log.iter().all(|&level| level == 4));
    assert!(board.pending().has(Irq::VerticalBlank));
}

#[test]
fn the_eeprom_moved_and_a_state_keeps_the_board() {
    let (board, _) = compare(|| serial_at(ps5(), INPUTS5 + 4), 80_000, 1000, |_| {});
    assert_eq!(board.eeprom()[5], 0x5a);
    assert_eq!(long(board.work_ram(), COUNT), 1);
    let mut old = serial_at(ps5(), SERIAL).board();
    old.run_to(ticks(80_000));
    assert!(old.eeprom().iter().all(|&cell| cell == 0xff));

    let program = || serial_at(ps5(), INPUTS5 + 4);
    let mut whole = program().board();
    whole.run_to(ticks(30_000));
    let mut other = restored(&whole, program);
    for board in [&mut whole, &mut other] {
        board.run_to(ticks(80_000));
    }
    assert_eq!(other.eeprom()[5], 0x5a);
    same(&other, &whole);
}

/// The CPU may skip a wait on memory alone.
#[test]
fn the_bus_vouches_for_the_memories_of_this_board() {
    let mut p = ps5();
    p.bus();
    p.sleep();
    let mut board = p.board();
    board.run_to(ticks(1000));
    let at = board.io.regs.free * crate::clock::LOCAL + 1000;
    let ask = |addr| board.io.holds_until(at, addr, Size::Long, Hold::Read);
    for addr in [0, AUXILIARY5, AUXILIARY5 + 0x7_fffc, 0x0600_0000] {
        assert_eq!(ask(addr), u64::MAX, "{addr:08x}");
    }
    for addr in [
        0x0200_0000,
        INPUTS5,
        SOUND5,
        VIDEO5,
        VIDEO5 + 0x6_0000,
        AUXILIARY5 + 0x8_0000,
        AUXILIARY5 + THROUGH,
    ] {
        assert_eq!(ask(addr), 0, "{addr:08x}");
    }
}
