// SPDX-License-Identifier: MPL-2.0
//! Synthetic cable vectors from the SIO specification. All times are
//! independent oscillator-cycle expectations on the 375-edge board grid.

use alloc::{vec, vec::Vec};

use super::*;
use crate::gba::{
    GbaContent, GbaEntry, GbaFirmwareSource, GbaLinkStateExt,
    board::Mutation,
    resolve_gba_firmware,
    tests::{
        fixture_config,
        quiet::{Random, SERIAL_IO, program},
    },
};

fn cut(cycle: u64) -> GbaCut {
    GbaCut::new(board::reference(cycle))
}

fn after(cycle: u64) -> GbaCut {
    GbaCut::new(cut(cycle).edge() + 1)
}

/// Prepare a cable fixture directly, without a debugger history entry.
fn setup<T>(system: &mut System<GbaLink>, op: impl FnOnce(&mut GbaLinkMachine) -> T) -> T {
    system.access(&OWNER).with_auxiliary(op)
}

/// Every edge through the full same-edge order.
fn step_to<const REVERSE: bool>(
    system: &mut System<GbaLink>,
    to: GbaCut,
    out: &mut dyn GbaLinkOutput,
) {
    let mut access = system.access(&OWNER);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    loop {
        let edge = machine.next();
        if edge >= to.edge() {
            break;
        }
        machine.step::<REVERSE>(edge, out);
    }
    pass.commit(to.into());
}

fn link(count: usize) -> System<GbaLink> {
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
            .map(|_| fixture_config(vec![0; 4].into_boxed_slice(), boot, bios.clone()))
            .collect(),
    })
    .unwrap();
    setup(&mut system, |m| {
        for seat in &mut m.seats {
            seat.bios.fill(0);
        }
    });
    system
}

fn write(system: &mut System<GbaLink>, i: usize, cycle: u64, offset: u32, size: Size, value: u32) {
    setup(system, |m| {
        let mutation = &mut m.seats[i].board.mutation;
        assert!(mutation.is_none());
        *mutation = Some(Mutation {
            edge: cut(cycle).edge(),
            address: 0x0400_0000 + offset,
            size,
            value,
        });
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
    // takes 512. The clock starts six cycles late. The 8-bit path must preserve the send register's upper lane.
    for (mode, size, offset, cycles, words) in [
        (0, Size::Word, 0x12a, 518, [0x12a5, 0x563c]),
        (0x1002, Size::Long, 0x120, 262, [0x0123_4567, 0x89ab_cdef]),
    ] {
        let mut system = link(2);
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
    assert_eq!(read(system, 0, 0x128, Size::Word) & 0x300c, 0x2008);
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
        let mut system = link(count);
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
            assert_eq!(
                read(&system, i, 0x128, Size::Byte) & 0xf0,
                u32::from(seat_id(i).0) << 4
            );
            for (j, word) in words.into_iter().enumerate() {
                let expect = if j < count { word } else { u16::MAX };
                assert_eq!(
                    read(&system, i, 0x120 + 2 * u32::from(seat_id(j).0), Size::Word),
                    u32::from(expect),
                );
            }
            assert_eq!(
                read(&system, i, 0x202, Size::Byte) & 0x80,
                if i == 1 { 0 } else { 0x80 }
            );
        }
        let expected = positional(&system);
        assert!(
            system
                .load_gba_link_file(&file[..len - 1], &mut tools)
                .is_err()
        );
        assert_eq!(positional(&system), expected);

        system.load_gba_link_slot(&mut slot).unwrap();
        assert_eq!(positional(&system), mid);
        step_to::<true>(&mut system, end, &mut ());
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
    let mut system = link(2);
    write(&mut system, 0, 1, 0x134, Size::Word, 0xbe88);
    write(&mut system, 1, 1, 0x134, Size::Word, 0x8100);
    run(&mut system, after(1));
    assert_eq!(read(&system, 0, 0x134, Size::Word) & 0x3e00, 0);
    write(&mut system, 1, 2, 0x200, Size::Word, 0x80);
    run(&mut system, after(2));
    write(&mut system, 1, 8, 0x301, Size::Byte, 0x80);
    run(&mut system, after(8));
    assert!(system.machine().seats[1].firmware.power.stopped);
    assert_eq!(read(&system, 1, 0x134, Size::Word) & 4, 4);
    write(&mut system, 0, 100, 0x134, Size::Byte, 0x80);
    run(&mut system, cut(100));
    assert_eq!(system.machine().seats[1].board.tick, 9);
    run(&mut system, after(100));
    assert!(!system.machine().seats[1].firmware.power.stopped);
    assert_eq!(system.machine().seats[1].board.tick, 9);
    assert_eq!(read(&system, 1, 0x134, Size::Word) & 4, 0);
    run(&mut system, after(102));
    assert_eq!(system.machine().seats[1].board.tick, 11);
    assert_eq!(read(&system, 1, 0x202, Size::Byte), 0x80);
    assert_eq!(read(&system, 0, 0x202, Size::Byte), 0);

    write(&mut system, 1, 103, 0x202, Size::Byte, 0x80);
    write(&mut system, 0, 103, 0x134, Size::Byte, 0x80);
    run(&mut system, after(104));
    assert_eq!(read(&system, 1, 0x202, Size::Byte), 0);
}

const PARAM: u32 = 0x0200_2000;
const PAYLOAD: u32 = 0x0200_1000;
const ENTRY: u32 = 0x0200_00c0;
const SPIN: u32 = 0xeaff_fffe;

fn wait_receiver(system: &mut System<GbaLink>, cycle: &mut u64) {
    // The guest must rearm between rounds. The upper bound allows for the
    // BIOS's startup and its polling/response work.
    for _ in 0..128 {
        if read(system, 1, 0x128, Size::Word) & 0x3081 == 0x1080 {
            return;
        }
        *cycle += 256;
        run(system, after(*cycle));
    }
    panic!("empty-slot BIOS did not arm Normal32");
}

fn exchange(system: &mut System<GbaLink>, cycle: &mut u64, word: u16) -> u16 {
    wait_receiver(system, cycle);
    *cycle += 1;
    write(system, 0, *cycle, 0x120, Size::Long, u32::from(word));
    run(system, after(*cycle));
    *cycle += 1;
    write_control(system, 0, *cycle, 0x1081);
    *cycle += 2054;
    run(system, after(*cycle));
    crate::gba::board::low_halfword(read(system, 0, 0x120, Size::Long) >> 16)
}

fn send_header(system: &mut System<GbaLink>, cycle: &mut u64, header: &[u16]) {
    // The caller-owned discovery and header sequence from the open BIOS
    // spec. SWI 25 owns the payload transfer on the sender.
    assert_eq!(exchange(system, cycle, 0x6200), 0);
    for _ in 0..16 {
        assert_eq!(exchange(system, cycle, 0x6200), 0x7202);
    }
    assert_eq!(exchange(system, cycle, 0x6102), 0x7202);
    for (index, word) in (0u16..).zip(header) {
        assert_eq!(exchange(system, cycle, *word), ((0x60 - index) << 8) | 2);
    }
    assert_eq!(exchange(system, cycle, 0x6200), 0x0002);
    assert_eq!(exchange(system, cycle, 0x6202), 0x7202);
    assert_eq!(exchange(system, cycle, 0x6381), 0x7202);
    assert_eq!(exchange(system, cycle, 0x6381), 0x735a);
    assert_eq!(exchange(system, cycle, 0x6469), 0x735a);
}

#[test]
fn single_pak_boots_downloaded_code_through_guest_bios() {
    let (sender_boot, bios) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
    let (receiver_boot, receiver_bios) =
        resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::Intro, None).unwrap();
    let rom = [
        0xe59f_0014, // ldr r0, =PARAM
        0xe590_2048, // ldr r2, [r0, #0x48]
        0xe352_0000, // cmp r2, #0
        0x0aff_fffc, // beq to poll
        0xe3a0_1000, // mov r1, #0 (slow Normal32)
        0xef25_0000, // swi MultiBoot
        SPIN,
        PARAM,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let mut receiver = fixture_config(Vec::new().into_boxed_slice(), receiver_boot, receiver_bios);
    receiver.identity.content = GbaContent::NoPak;
    let mut system = System::new_gba_link(GbaLinkConfig {
        instance: NonZeroU64::MIN,
        topology: GbaLinkTopology::Crossed,
        seats: vec![fixture_config(rom, sender_boot, bios), receiver],
    })
    .unwrap();
    assert_eq!(system.gba_link_identities()[1].content, GbaContent::NoPak);
    assert_eq!(system.gba_link_backup(SeatId(1)), None);
    assert_eq!(system.gba_link_peek(SeatId(1), ENTRY, Size::Long), Some(0));

    write_control(&mut system, 0, 10, 0x1000);
    let mut cycle = 20_000;
    run(&mut system, after(cycle));
    let header: Vec<u16> = (0..0x60).map(|i| 0x1100 ^ (i * 19)).collect();
    send_header(&mut system, &mut cycle, &header);
    let mut params = [0; 0x4c];
    params[0x14] = 0x69;
    params[0x19..0x1c].copy_from_slice(&[0x5a, 0xff, 0xff]);
    params[0x1c] = 0x81;
    params[0x1e] = 2;
    params[0x20..0x24].copy_from_slice(&PAYLOAD.to_le_bytes());
    params[0x24..0x28].copy_from_slice(&(PAYLOAD + 0x100).to_le_bytes());
    params[0x48] = 1; // release the caller's poll loop
    let mut payload = [0; 0x100];
    let mark = 0xe3a0_8042u32; // mov r8, #0x42
    // The BIOS writes mode and slot metadata at ENTRY+4. Skip this word
    // and loop at ENTRY+8 after executing a register sentinel.
    payload[..4].copy_from_slice(&0xea00_0000u32.to_le_bytes());
    payload[8..12].copy_from_slice(&mark.to_le_bytes());
    payload[12..16].copy_from_slice(&SPIN.to_le_bytes());
    setup(&mut system, |m| {
        let sender = &mut m.seats[0];
        assert!(sender.ewram.write(0x1000, &payload));
        assert!(sender.ewram.write(0x2000, &params));
    });

    // The sender first waits 1/16 s (README note 15), 1,048,576 cycles.
    run(&mut system, cut(cycle + 1_500_000));
    let sender = system.machine().seats[0].cpu.snapshot();
    let receiver = system.machine().seats[1].cpu.snapshot();
    assert_eq!(sender.execute_address, 0x0800_0018);
    assert_eq!(sender.architecture.r[0], 0);
    assert_eq!(receiver.execute_address, ENTRY + 12);
    assert_eq!(receiver.architecture.r[8], 0x42);
    assert_eq!(
        system.gba_link_peek(SeatId(1), ENTRY + 4, Size::Word),
        Some(0x0102)
    );
}

fn keypad_stop(system: &mut System<GbaLink>, start: u64) {
    write(system, 1, start, 0x200, Size::Word, 1 << 12);
    run(system, after(start));
    write(system, 1, start + 1, 0x132, Size::Word, 0x4001);
    run(system, after(start + 1));
    write(system, 1, start + 2, 0x301, Size::Byte, 0x80);
    run(system, after(start + 2));
    assert!(system.machine().seats[1].firmware.power.stopped);
}

fn wake_keypad(system: &mut System<GbaLink>, cycle: u64) {
    system
        .queue_gba_link_input(GbaInputEvent {
            at: cut(cycle),
            seat: SeatId(1),
            seq: 0,
            input: crate::gba::GbaInput::Keys(crate::gba::KeyMask::new(1).unwrap()),
        })
        .unwrap();
    run(system, after(cycle + 2));
    assert!(!system.machine().seats[1].firmware.power.stopped);
}

#[test]
fn stopped_normal_receiver_tracks_pins_without_shifting() {
    let mut system = link(2);
    write(&mut system, 1, 1, 0x12a, Size::Word, 0x56a5);
    run(&mut system, after(1));
    write_control(&mut system, 1, 2, 0x4082);
    run(&mut system, after(2));
    keypad_stop(&mut system, 3);

    write(&mut system, 0, 10, 0x12a, Size::Word, 0x003c);
    run(&mut system, after(10));
    write_control(&mut system, 0, 11, 0x0083);
    run(&mut system, after(21)); // first falling SC at 11 + 6 + 4
    assert_eq!(read(&system, 1, 0x134, Size::Byte) & 1, 0);
    run(&mut system, after(81)); // last rising SC at 11 + 6 + 64
    assert_eq!(read(&system, 1, 0x134, Size::Byte) & 1, 1);
    assert_eq!(read(&system, 1, 0x128, Size::Byte) & 0x80, 0x80);
    assert_eq!(read(&system, 1, 0x12a, Size::Word), 0x56a5);

    wake_keypad(&mut system, 100);
    assert_eq!(read(&system, 1, 0x202, Size::Byte), 0);
    write(&mut system, 0, 103, 0x12a, Size::Word, 0x003c);
    run(&mut system, after(103));
    write_control(&mut system, 0, 104, 0x0083);
    run(&mut system, after(175));
    assert_eq!(read(&system, 0, 0x12a, Size::Word), 0xa5);
    assert_eq!(read(&system, 1, 0x12a, Size::Word), 0x563c);
    assert_eq!(read(&system, 1, 0x202, Size::Byte), 0x80);
}

#[test]
fn stopped_multiplayer_child_reports_the_abort_after_resume() {
    let mut system = link(2);
    start_multi(&mut system, &[0x1234, 0x5678]);
    keypad_stop(&mut system, 58);

    run(&mut system, after(62));
    assert_eq!(read(&system, 0, 0x128, Size::Byte) & 0xc0, 0x40);
    assert_eq!(read(&system, 0, 0x202, Size::Byte), 0x80);
    assert_eq!(read(&system, 1, 0x128, Size::Byte) & 0xc0, 0x80);
    assert_eq!(read(&system, 1, 0x120, Size::Word), 0xffff);
    let mut slot = system.gba_link_slot();
    system.save_gba_link_slot(&mut slot).unwrap();

    for _ in 0..2 {
        wake_keypad(&mut system, 100);
        assert_eq!(read(&system, 1, 0x128, Size::Byte) & 0xf0, 0x50);
        assert_eq!(read(&system, 1, 0x120, Size::Word), 0xffff);
        system.load_gba_link_slot(&mut slot).unwrap();
    }
}

#[derive(Default, PartialEq, Eq)]
struct Pictures([Vec<(u16, u64, u32)>; MAX_SEATS]);

impl GbaLinkOutput for Pictures {
    fn span(&mut self, seat: SeatId, span: Span, codes: &[PixelCode]) {
        self.0[usize::from(seat.0)]
            .extend(codes.iter().map(|code| (span.raster, span.start, code.0)));
    }
}

#[test]
fn seats_that_run_ahead_leave_the_state_of_lockstep() {
    for seed in 1..=8_u32 {
        let count = 2 + seed as usize % 3;
        let mounted = || {
            let mut system = link(count);
            setup(&mut system, |m| {
                for (i, seat) in (1..).zip(&mut m.seats) {
                    // Different programs, so that the seats drift apart.
                    let rom = program(seed.wrapping_mul(0x9e37_79b9) ^ i, SERIAL_IO);
                    let rom = rom.iter().flat_map(|half| half.to_le_bytes()).collect();
                    let config = fixture_config(rom, seat.identity.boot, seat.bios.clone());
                    *seat = Machine::mount(config, seat.fingerprint).unwrap();
                    seat.seed_rom_fixture(false, (seed ^ i) & 1 != 0);
                    // The IRQ vector returns at once: SUBS PC, LR, #4.
                    seat.bios[0x18..0x1c].copy_from_slice(&0xe25e_f004_u32.to_le_bytes());
                }
            });
            system
        };
        let (mut ahead, mut lockstep) = (mounted(), mounted());
        let mut random = Random(seed);
        let mut pictures = [Pictures::default(), Pictures::default()];
        let mut cycle = 0;
        while cycle < 16_000 {
            cycle += 1 + u64::from(random.next() % 3000);
            let to = GbaCut::new(cut(cycle).edge() + u64::from(random.next() % 3));
            ahead.run_gba_link(to, &mut pictures[0]).unwrap();
            step_to::<false>(&mut lockstep, to, &mut pictures[1]);
            assert!(
                positional(&ahead) == positional(&lockstep),
                "{seed}: {cycle}"
            );
        }
        assert!(pictures[0] == pictures[1], "{seed}");
    }
}

mod wireless;
