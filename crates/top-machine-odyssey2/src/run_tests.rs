// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel, checked against its plain run loop and
//! across cuts, with small programs of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_i8244::CHARACTER_ROM_LEN;
use top_state::{StateHash, file::Directory};
use top_time::Time;

use crate::{
    Cartridge, CharacterRom, Firmware, Key, Machine, Model, Odyssey2, Odyssey2Ext, Sink, stick,
};

struct Quiet;

impl Sink for Quiet {
    fn half_dot(&mut self, _: u64, _: u16, _: u16, _: Option<u8>) {}
}

/// Interrupts and T1 counting are on. The main loop moves a byte between
/// the RAM, the video chip and the cartridge latch, and changes the
/// background colour, the sound and port 1.
pub(crate) fn busy_firmware() -> Box<Firmware> {
    let handler: &[u8] = &[
        0xd5, // SEL RB1
        0xaf, // MOV R7,A
        0x09, 0xad, // MOV R5,P1: what the main loop selected
        0x23, 0xb7, 0x39, // video chip selected
        0xb8, 0xa1, 0x80, // MOVX A,@$A1: releases the interrupt
        0x1e, // INC R6
        0xfd, 0x39, // P1 as before
        0xff, // MOV A,R7
        0x93, // RETR
    ];
    let main: &[u8] = &[
        0x05, 0x45, // $20: EN I; STRT CNT
        0x23, 0xb7, 0x39, // $22: video chip selected
        0xb8, 0xaa, 0x23, 0xa8, 0x90, // $25: sound on, volume 8
        0xb8, 0xa7, 0x42, 0x90, // $2A: shift register from the counter
        0xb8, 0xa3, 0x42, 0x90, // $2E: colour from the line counter
        0x23, 0xaf, 0x39, // $32: RAM selected
        0xb8, 0x05, 0x80, 0x17, 0x90, // $35: count at RAM 5
        0xb8, 0x80, 0x90, // $3A: cartridge latch
        0xf4, 0x00, // $3D: CALL $700
        0x23, 0xf3, 0x39, 0x0a, 0xad, // $3F: scanner; IN A,P2; MOV R5,A
        0x04, 0x22, // $44: loop
    ];
    let mut image = Box::new([0; 1024]);
    // JMP $020; interrupt vector: JMP $010.
    for (at, bytes) in [
        (0, [0x04, 0x20].as_slice()),
        (3, &[0x04, 0x10]),
        (0x10, handler),
        (0x20, main),
    ] {
        image[at..at + bytes.len()].copy_from_slice(bytes);
    }
    image
}

/// 16 KiB of banks whose code at `$700` is `MOV R4,#bank; RET`.
pub(crate) fn banks() -> Cartridge {
    let mut dump = vec![0; 0x4000];
    for (number, bank) in (0..).zip(dump.chunks_exact_mut(0x800)) {
        for page in bank.chunks_exact_mut(0x100) {
            page[..3].copy_from_slice(&[0xbc, number, 0x83]);
        }
    }
    Cartridge::from_dump(dump).unwrap()
}

pub(crate) fn characters() -> CharacterRom {
    CharacterRom([0x5a; CHARACTER_ROM_LEN])
}

pub(crate) fn power_on(model: Model) -> System<Odyssey2> {
    Odyssey2::power_on(
        model,
        busy_firmware(),
        characters(),
        Some(banks()),
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// Runs to the first cut at or after a tick and returns it.
pub(crate) fn run_to(system: &mut System<Odyssey2>, tick: u64) -> u64 {
    let cycle = system.machine().timebase().machine_cycle();
    let cut = Time::odyssey2(tick.next_multiple_of(cycle));
    let mut recovery = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, Time::odyssey2(tick), &mut recovery),
        RunOutcome::Reached(at) if at == cut
    ));
    assert_eq!(system.cut(), cut);
    cut.edge
}

pub(crate) fn hash(system: &mut System<Odyssey2>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

pub(crate) fn save_file(system: &System<Odyssey2>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.odyssey2_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.odyssey2_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    (file, entries)
}

#[test]
fn the_kernel_run_equals_the_plain_loop_wherever_it_stops() {
    for model in [Model::Odyssey2, Model::VideopacG7000, Model::PhilipsC52] {
        let mut plain = Machine::new(model, busy_firmware(), characters(), Some(banks()));
        let mut system = power_on(model);
        let field = plain.timebase().field();
        // Steps that share no factor with a machine cycle.
        let mut tick = 0;
        let mut counts = Vec::new();
        while tick < 2 * field {
            tick += 9_973;
            let cut = run_to(&mut system, tick);
            plain.run_until(tick, &mut Quiet);
            assert_eq!(plain.now(), cut);
            assert_eq!(system.machine().scalars(), plain.scalars());
            counts.push(plain.external_ram().read(5).unwrap());
        }
        // The program did what it is for: one interrupt per field, and a
        // main loop that keeps counting.
        assert_eq!(plain.cpu().registers().ram[24 + 6], 2);
        counts.dedup();
        assert!(counts.len() > 50);
    }
}

/// Saves at a cut, by slot and by file, and compares both continuations
/// with the run that never stopped.
pub(crate) fn check_cut(
    boot: impl Fn() -> System<Odyssey2>,
    cut: u64,
    end: u64,
    expected: StateHash,
) {
    let mut system = boot();
    let cut = run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let (file, entries) = save_file(&system);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(hash(&mut system), at_cut);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "slot at {cut}");

    let mut fresh = boot();
    let mut scratch = fresh.state_scratch();
    let mut directory = Directory::new(entries);
    fresh
        .odyssey2_load_file(&file, &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::odyssey2(cut));
    run_to(&mut fresh, end);
    assert_eq!(hash(&mut fresh), expected, "file at {cut}");
}

#[test]
fn every_cycle_around_an_interrupt_restores_identically() {
    for model in [Model::Odyssey2, Model::VideopacG7000] {
        let mut whole = power_on(model);
        let grid = whole.machine().timebase();
        let cycle = grid.machine_cycle();
        // The interrupt comes at the end of line 242.
        let start = 242 * grid.line();
        let end = start + 200 * cycle;
        // The window holds an interrupt entry and both halves of a MOVX.
        let mut probe = power_on(model);
        let (mut entries, mut split) = (0, 0);
        run_to(&mut probe, start);
        for step in 0..120 {
            run_to(&mut probe, start + step * cycle);
            let cpu = probe.machine().cpu().registers();
            entries += usize::from(cpu.phase == top_mcs48::Phase::Entry);
            split += usize::from(
                cpu.phase == top_mcs48::Phase::Second && matches!(cpu.opcode, 0x80 | 0x90),
            );
        }
        assert!(entries == 1 && split > 1);

        run_to(&mut whole, end);
        let expected = hash(&mut whole);
        for step in 0..120 {
            check_cut(|| power_on(model), start + step * cycle, end, expected);
        }
    }
}

#[test]
fn input_and_reset_act_at_the_cut() {
    let mut system = power_on(Model::Odyssey2);
    let cut = run_to(&mut system, 100_000);
    system.odyssey2_set_joystick(0, stick::UP).unwrap();
    // Row 3 is selected by the port 2 latch, which stays all ones: no row.
    system.odyssey2_set_key(Key::Space, true).unwrap();
    let with_input = hash(&mut system);
    system.odyssey2_set_key(Key::Space, false).unwrap();
    assert_ne!(hash(&mut system), with_input);

    system.odyssey2_reset().unwrap();
    assert_eq!(system.cut(), Time::odyssey2(cut));
    let machine = system.machine();
    assert_eq!(machine.cpu().registers().pc, 0);
    assert!(machine.external_ram().read(5).unwrap() > 0);
    // A state saved right after the key restores.
    let (file, entries) = save_file(&system);
    let after = hash(&mut system);
    let mut fresh = power_on(Model::Odyssey2);
    let mut scratch = fresh.state_scratch();
    fresh
        .odyssey2_load_file(&file, &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(hash(&mut fresh), after);
}

#[test]
fn a_file_of_another_console_is_refused() {
    let system = power_on(Model::Odyssey2);
    let (file, entries) = save_file(&system);
    let mut other = power_on(Model::OdysseyBrazil);
    let before = hash(&mut other);
    let mut scratch = other.state_scratch();
    assert!(
        other
            .odyssey2_load_file(&file, &mut scratch, &mut Directory::new(entries))
            .is_err()
    );
    assert_eq!(hash(&mut other), before);
}

#[test]
fn a_target_in_another_domain_is_refused() {
    let mut system = power_on(Model::Odyssey2);
    let mut recovery = system.slot();
    for target in [Time::md(60), Time::odyssey2(u64::MAX)] {
        assert!(matches!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::InvalidTarget
        ));
    }
}
