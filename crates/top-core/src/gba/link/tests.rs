// SPDX-License-Identifier: MPL-2.0
//! Synthetic cable vectors from the SIO specification. All times are
//! independent oscillator-cycle expectations on the 375-edge board grid.

use alloc::{vec, vec::Vec};

use super::*;
use crate::gba::{
    GbaContent, GbaEntry, GbaFirmwareSource, board::Mutation, resolve_gba_firmware,
    tests::fixture_config,
};

fn cut(cycle: u64) -> GbaCut {
    GbaCut::new(board::reference(cycle))
}

fn after(cycle: u64) -> GbaCut {
    GbaCut::new(cut(cycle).edge() + 1)
}

fn link(count: usize, cold_receiver: bool) -> System<GbaLink> {
    let (boot, bios) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::Intro, None).unwrap();
    let mut system = System::new_gba_link(GbaLinkConfig {
        instance: NonZeroU64::MIN,
        topology: if count == 2 {
            GbaLinkTopology::Crossed
        } else {
            GbaLinkTopology::Chain
        },
        seats: (0..count)
            .map(|i| {
                let mut config = fixture_config(vec![0; 4].into_boxed_slice(), boot, bios.clone());
                if i == 1 && cold_receiver {
                    config.identity.content = GbaContent::NoPak;
                    config.rom = Vec::new().into_boxed_slice();
                }
                config
            })
            .collect(),
    })
    .unwrap();
    for (i, seat) in system.machine.sys.seats.iter_mut().enumerate() {
        if i != 1 || !cold_receiver {
            seat.bios.fill(0);
        }
    }
    system
}

fn write(system: &mut System<GbaLink>, i: usize, cycle: u64, offset: u32, size: Size, value: u32) {
    let mutation = &mut system.machine.sys.seats[i].board.mutation;
    assert!(mutation.is_none());
    *mutation = Some(Mutation {
        edge: cut(cycle).edge(),
        address: 0x0400_0000 + offset,
        size,
        value,
    });
}

fn read(system: &System<GbaLink>, i: usize, offset: u32, size: Size) -> u32 {
    system
        .gba_link_peek(seat_id(i), 0x0400_0000 + offset, size)
        .unwrap()
}

fn run(system: &mut System<GbaLink>, cut: GbaCut) {
    system.run_gba_link(cut, &mut ()).unwrap();
}

fn write_control(system: &mut System<GbaLink>, i: usize, cycle: u64, control: u16) {
    write(system, i, cycle, 0x128, Size::Word, u32::from(control));
}

#[test]
fn normal8_and_normal32_crossed_data_and_exclusive_completion() {
    // At 2 Mbit/s the 32-bit round takes 256 cycles. The slow byte round
    // takes 512. The 8-bit path must preserve the send register's upper lane.
    for (mode, size, offset, cycles, words) in [
        (0, Size::Word, 0x12a, 512, [0x12a5, 0x563c]),
        (0x1002, Size::Long, 0x120, 256, [0x0123_4567, 0x89ab_cdef]),
    ] {
        let mut system = link(2, false);
        for i in 0..2 {
            write_control(&mut system, i, 0, mode);
        }
        run(&mut system, after(0));
        for (i, value) in words.into_iter().enumerate() {
            write(&mut system, i, 2, offset, size, value);
        }
        run(&mut system, after(2));
        write_control(&mut system, 1, 3, mode | 0x4080);
        run(&mut system, after(3));
        assert_eq!(read(&system, 1, offset, size), words[1]);
        write_control(&mut system, 0, 4, mode | 0x4081);
        run(&mut system, cut(4 + cycles));
        assert_eq!(read(&system, 0, 0x128, Size::Word) & 0x80, 0x80);
        assert_eq!(read(&system, 1, 0x128, Size::Word) & 0x80, 0x80);
        run(&mut system, after(4 + cycles));
        let expected = if size == Size::Long {
            [words[1], words[0]]
        } else {
            [0x123c, 0x56a5]
        };
        for (i, word) in expected.into_iter().enumerate() {
            assert_eq!(read(&system, i, offset, size), word);
            assert_eq!(read(&system, i, 0x128, Size::Word) & 0x80, 0);
            assert_eq!(read(&system, i, 0x202, Size::Word) & 0x80, 0);
        }
        run(&mut system, after(5 + cycles));
        for i in 0..2 {
            assert_eq!(read(&system, i, 0x202, Size::Word) & 0x80, 0x80);
        }
    }
}

fn start_multi(system: &mut System<GbaLink>, words: &[u16]) {
    for (i, word) in words.iter().enumerate() {
        let control = if i == 1 { 0x2003 } else { 0x6003 };
        write(
            system,
            i,
            1,
            0x128,
            Size::Long,
            (u32::from(*word) << 16) | control,
        );
    }
    run(system, after(1));
    assert_eq!(read(system, 0, 0x128, Size::Byte) & 0x0c, 0x08);
    assert_eq!(read(system, 1, 0x128, Size::Byte) & 0x0c, 0x0c);
    write(system, 0, 4, 0x128, Size::Byte, 0x83);
    run(system, after(4));
    assert_eq!(read(system, 0, 0x128, Size::Byte) & 0x80, 0x80);
    assert_eq!(read(system, 1, 0x128, Size::Byte) & 0x80, 0);
    run(system, after(7));
    assert_eq!(read(system, 1, 0x128, Size::Byte) & 0x80, 0x80);
}

fn positional(system: &System<GbaLink>) -> Vec<u8> {
    let mut bytes = vec![0; system.gba_link_positional_size()];
    system
        .save_gba_link_positional(&mut bytes, &mut system.gba_link_scratch())
        .unwrap();
    bytes
}

#[test]
fn multiplayer_order_and_atomic_midround_restore() {
    for (count, budget) in [(2, 5755), (3, 8376), (4, 10_486)] {
        let words = [0x1234, 0x5678, 0x9abc, 0xdef0];
        let mut system = link(count, false);
        start_multi(&mut system, &words[..count]);
        run(&mut system, cut(3000));
        let mut slot = system.gba_link_slot();
        system.save_gba_link_slot(&mut slot).unwrap();
        let mid = positional(&system);
        let mut tools = system.gba_link_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = system.save_gba_link_file(&mut file, &mut tools).unwrap();

        let end = after(5 + budget);
        run(&mut system, cut(4 + budget));
        assert_eq!(read(&system, 0, 0x128, Size::Byte) & 0x80, 0x80);
        run(&mut system, end);
        for i in 0..count {
            assert_eq!(read(&system, i, 0x128, Size::Byte) & 0xf0, (i as u32) << 4);
            for (j, word) in words.into_iter().enumerate() {
                let expect = if j < count { word } else { u16::MAX };
                assert_eq!(
                    read(&system, i, 0x120 + 2 * j as u32, Size::Word),
                    u32::from(expect),
                );
            }
            assert_eq!(
                read(&system, i, 0x202, Size::Byte) & 0x80,
                if i == 1 { 0 } else { 0x80 }
            );
        }
        let expected = positional(&system);

        system.load_gba_link_slot(&mut slot).unwrap();
        assert_eq!(positional(&system), mid);
        let m = &mut system.machine.sys;
        while m.next() < end.edge() {
            m.step::<true>(m.next(), &mut ());
        }
        system.machine.set_cut(end.into());
        assert_eq!(positional(&system), expected);

        let mut scratch = system.gba_link_scratch();
        system.load_gba_link_positional(&mid, &mut scratch).unwrap();
        run(&mut system, end);
        assert_eq!(positional(&system), expected);
        system.load_gba_link_file(&file[..len], &mut tools).unwrap();
        run(&mut system, end);
        assert_eq!(positional(&system), expected);
    }
}

#[test]
fn gpio_falling_si_wakes_only_the_stopped_seat() {
    let mut system = link(2, false);
    write(&mut system, 0, 1, 0x134, Size::Word, 0x8088);
    write(&mut system, 1, 1, 0x134, Size::Word, 0x8100);
    run(&mut system, after(1));
    write(&mut system, 1, 2, 0x200, Size::Word, 0x80);
    run(&mut system, after(2));
    write(&mut system, 1, 8, 0x301, Size::Byte, 0x80);
    run(&mut system, after(8));
    assert!(system.machine.sys.seats[1].firmware.power.stopped);
    assert_eq!(read(&system, 1, 0x134, Size::Word) & 4, 4);
    write(&mut system, 0, 100, 0x134, Size::Byte, 0x80);
    run(&mut system, cut(100));
    assert_eq!(system.machine.sys.seats[1].board.tick, 9);
    run(&mut system, after(100));
    assert!(!system.machine.sys.seats[1].firmware.power.stopped);
    assert_eq!(system.machine.sys.seats[1].board.tick, 9);
    assert_eq!(read(&system, 1, 0x134, Size::Word) & 4, 0);
    run(&mut system, after(102));
    assert_eq!(system.machine.sys.seats[1].board.tick, 11);
    assert_eq!(read(&system, 1, 0x202, Size::Byte), 0x80);
    assert_eq!(read(&system, 0, 0x202, Size::Byte), 0);

    write(&mut system, 1, 103, 0x202, Size::Byte, 0x80);
    write(&mut system, 0, 103, 0x134, Size::Byte, 0x80);
    run(&mut system, after(104));
    assert_eq!(read(&system, 1, 0x202, Size::Byte), 0);
}

#[test]
fn cartridge_less_receiver_executes_bios_and_arms_the_cable() {
    let mut system = link(2, true);
    assert_eq!(system.gba_link_identities()[1].content, GbaContent::NoPak);
    assert_eq!(system.gba_link_backup(SeatId(1)), None);
    assert_eq!(
        system.gba_link_peek(SeatId(1), 0x0200_0000, Size::Long),
        Some(0)
    );

    // The open BIOS polls Normal32 first. Leave the external clock absent
    // through reset and check that actual BIOS instructions armed the port.
    run(&mut system, cut(20_000));
    let seat = &system.machine.sys.seats[1];
    assert!(seat.cpu.snapshot().execute_address < 0x4000);
    assert_eq!(read(&system, 1, 0x128, Size::Word) & 0x3081, 0x1080);

    write_control(&mut system, 0, 20_000, 0x1000);
    run(&mut system, after(20_000));
    write(&mut system, 0, 20_001, 0x120, Size::Long, 0x0123_4567);
    run(&mut system, after(20_001));
    write_control(&mut system, 0, 20_002, 0x1083);
    run(&mut system, after(20_258));
    assert_eq!(read(&system, 1, 0x120, Size::Long), 0x0123_4567);
    assert_eq!(read(&system, 1, 0x128, Size::Word) & 0x80, 0);
}
