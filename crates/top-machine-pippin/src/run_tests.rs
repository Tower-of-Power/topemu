// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, saved states and refusals.

use alloc::vec;
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_pippin::model::Model;
use top_state::{Slot, file::Directory};
use top_time::{PippinTimebase, Time, civil::CivilTime};

use crate::{
    Launch, Machine, Pippin, PippinExt, PowerOnError,
    tests::{Program, RESET, hash, run_to, with_channel_interrupt},
};

const CORE: u64 = PippinTimebase::CORE_CLOCK;
const LOOP: u32 = 0x4800_0000;

/// After the set-up: `lmw`, `stmw`, `dcbz`, a reservation, a DMA command
/// with its interrupt, and a string store that leaves the mapped block and
/// takes a translation miss.
fn busy() -> Program {
    let mut program = with_channel_interrupt();
    program
        .set(1, 0x3000)
        .words(&[
            0xBB81_0000, // lmw r28, 0(r1)
            0xBF81_0010, // stmw r28, 16(r1)
            0x7C00_0FEC, // dcbz 0, r1
            0x7CA0_0828, // lwarx r5, 0, r1
        ])
        .start_channel()
        .word(0x7CA0_092D) // stwcx. r5, 0, r1
        // The first 128 KiB, through a block register, for data only.
        .set(2, 0x0000_0003)
        .set(3, 0x0000_0002)
        .words(&[0x7C58_83A6, 0x7C79_83A6]) // mtspr DBAT0U, r2; DBAT0L, r3
        .set(1, 0x0001_FFFC)
        .set(4, 0x0000_8050)
        .words(&[0x7C80_0124, 0x7CA1_45AA, LOOP]); // mtmsr r4; stswi r5, r1, 8
    // The handler of the miss.
    program.go(0xFFF0_1200).word(LOOP);
    program
}

fn power_on(program: &Program) -> System<Pippin> {
    Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap()
}

/// ADR-0058, acceptance tests: a cut at every core clock of the
/// instructions with several parts, of an exception entry and of a DMA
/// command.
#[test]
fn a_restored_run_is_the_same_run() {
    let program = busy();
    let mut plain = program.machine();
    let mut first = None;
    while plain.cpu().reg.pc != 0xFFF0_1200 {
        plain.advance().unwrap();
        if first.is_none() && !plain.cpu().at_boundary() && plain.cpu().reg.gpr[1] == 0x3000 {
            first = Some(plain.clock());
        }
        assert!(plain.clock() < 5_000);
    }
    let first = first.unwrap() - 4;
    let end = plain.clock() + 20;
    assert!(end - first > 60 && end - first < 600);
    // The string store has moved the bytes inside the block and faulted.
    assert_eq!(plain.cpu().reg.dmiss, 0x0002_0000);
    plain.run(end - plain.clock()).unwrap();

    let mut system = power_on(&program);
    let mut start: Slot<Machine> = system.slot();
    let mut kept: Slot<Machine> = system.slot();
    run_to(&mut system, first);
    system.save(&mut start).unwrap();
    run_to(&mut system, end);
    let expected = hash(&mut system);
    assert_eq!(system.machine().clock(), plain.clock());
    assert_eq!(system.machine().cpu(), plain.cpu());

    for cut in first..end {
        system.load(&mut start).unwrap();
        run_to(&mut system, cut);
        system.save(&mut kept).unwrap();
        system.load(&mut start).unwrap();
        system.load(&mut kept).unwrap();
        assert_eq!(system.cut(), Time::pippin(cut * CORE));
        run_to(&mut system, end);
        assert_eq!(system.machine().cpu(), plain.cpu(), "cut at {cut}");
        if cut % 8 == 0 {
            assert_eq!(hash(&mut system), expected, "cut at {cut}");
        }
    }
}

#[test]
fn a_state_file_opens_inside_an_instruction() {
    let program = busy();
    let mut system = power_on(&program);
    let mut clock = 0;
    while system.machine().cpu().at_boundary() || system.machine().cpu().reg.gpr[1] != 0x3000 {
        clock += 1;
        run_to(&mut system, clock);
    }
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.pippin_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.pippin_save_file(&mut file, &mut scratch).unwrap();
    run_to(&mut system, clock + 200);

    let mut fresh = power_on(&program);
    let mut directory = Directory::new(entries);
    fresh
        .pippin_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::pippin(clock * CORE));
    run_to(&mut fresh, clock + 200);
    assert_eq!(hash(&mut fresh), hash(&mut system));

    // Another ROM is another machine.
    let mut other = power_on(Program::new().word(LOOP));
    assert!(
        other
            .pippin_load_file(&file[..length], &mut scratch, &mut directory)
            .is_err()
    );
}

/// ADR-0058, acceptance tests: the run ends at the clock of the refused
/// access, with the machine as it was there.
#[test]
fn a_refusal_ends_the_run_at_its_clock() {
    let mut program = Program::new();
    // lis r1, 0xF200; addi r2, 0, 7; lwz r3, 4(r1)
    program.words(&[0x3C20_F200, 0x3840_0007, 0x8061_0004]);
    let mut system = power_on(&program);
    let mut recovery = system.slot();
    let far = Time::pippin(1_000 * CORE);
    let outcome = system.run_until(&mut Play, far, &mut recovery);
    // Two clocks, then the fetch of the load.
    let expected = RunOutcome::UnknownHardware {
        cut: Time::pippin(3 * CORE),
        evidence: "Pippin expansion bus I/O space is not modelled",
    };
    assert_eq!(outcome, expected);
    let refused = system.pippin_refused().unwrap();
    assert_eq!((refused.pc, refused.clock), (RESET + 8, 3));

    let mut same = power_on(&program);
    run_to(&mut same, 3);
    assert_eq!(hash(&mut system), hash(&mut same));
    assert_eq!(same.pippin_refused(), None);
    // Going on gives the same end, and a reset clears it.
    let again = system.run_until(&mut Play, far, &mut recovery);
    assert_eq!(again, expected);
    system.pippin_reset(&mut ()).unwrap();
    assert_eq!(system.pippin_refused(), None);
    assert_eq!(system.machine().cpu().reg.pc, RESET);
}

#[test]
fn a_cut_is_a_core_clock_before_the_horizon() {
    let mut system = power_on(Program::new().word(LOOP));
    let mut recovery = system.slot();
    let outcome = system.run_until(&mut Play, Time::pippin(CORE + 1), &mut recovery);
    assert_eq!(outcome, RunOutcome::Reached(Time::pippin(2 * CORE)));
    for edge in [PippinTimebase::HORIZON, u64::MAX] {
        let outcome = system.run_until(&mut Play, Time::pippin(edge), &mut recovery);
        assert_eq!(outcome, RunOutcome::InvalidTarget);
    }
    assert_eq!(system.cut(), Time::pippin(2 * CORE));
}

#[test]
fn a_console_without_a_rom_does_not_start() {
    let empty = Launch::new(Model::Atmark, vec![].into(), CivilTime::Y2000);
    let none = Pippin::power_on(empty, NonZeroU64::MIN);
    assert_eq!(
        none.err(),
        Some(PowerOnError::Build(crate::BuildError::RomSize))
    );
}

#[test]
fn old_port_files_keep_applejack_motion_and_an_empty_second_port() {
    use crate::applejack::{Input, Unit, switch};
    use top_state::{file::Compatibility, xxh64};

    let program = busy();
    let mut system = power_on(&program);
    assert!(system.pippin_plug(0, Unit::AppleJack).unwrap());
    let input = Input {
        switches: switch::RED,
        right: 73,
        down: -5,
    };
    assert!(system.pippin_input(0, input).unwrap());
    let expected = hash(&mut system);
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.pippin_file_requirements(&mut scratch).unwrap();
    let mut image = vec![0; bytes];
    let length = system.pippin_save_file(&mut image, &mut scratch).unwrap();
    image.truncate(length);

    // Rebuild both PNPT chunks with the v1 fields only (File §§2 and 4).
    // Remove the optional devices, keeping the original per-port link seeds.
    let mut at = 22;
    let mut count = 0;
    while at < image.len() {
        let start = at + 23;
        let len = u32::from_be_bytes(image[at + 19..start].try_into().unwrap()) as usize;
        let end = start + len;
        if &image[at..at + 4] == b"PNPT" {
            let second = start + 7 + 1;
            let unit = u32::from_be_bytes(image[second + 3..second + 7].try_into().unwrap());
            let old = 15 + unit;
            let sum = start + old as usize;
            image[at + 9..at + 11].copy_from_slice(&1_u16.to_be_bytes());
            image[at + 11..at + 19].copy_from_slice(&0x30bf_f673_73ae_e88e_u64.to_be_bytes());
            image[at + 19..start].copy_from_slice(&old.to_be_bytes());
            image.drain(sum..end);
            let digest = xxh64(0, &image[at..sum]);
            image[sum..sum + 8].copy_from_slice(&digest.to_be_bytes());
            at = sum + 8;
            count += 1;
        } else {
            at = end + 8;
        }
    }
    assert_eq!(count, 2);
    assert!(system.pippin_plug(0, Unit::Mouse).unwrap());
    assert!(system.pippin_plug(1, Unit::Keyboard).unwrap());
    let report = system
        .pippin_load_file(&image, &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    assert_eq!(hash(&mut system), expected);
}
