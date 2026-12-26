// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, cuts and saved states.

use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_saturn::map::{BACKUP_RAM_BYTES, BOOT_ROM_BYTES};
use top_saturn::profile::Profile;
use top_smpc::Area;
use top_smpc::rtc::Start;
use top_state::{StateHash, file::Directory};
use top_time::Time;

use crate::machine::{BootRomSize, ROOM};
use crate::machine_tests::{START, rom, transfer_rom};
use crate::{FirmwareError, FirmwareGroup, Launch, Model, PowerOnError, Saturn, SaturnExt};

const fn launch(rom: &[u8]) -> Launch<'_> {
    const JAPAN: Profile = Profile { area: Area::Japan };
    const FIRST: Start = START;
    Launch {
        profile: JAPAN,
        boot_rom: rom,
        start: FIRST,
        backup: None,
    }
}

fn power_on(rom: &[u8]) -> System<Saturn> {
    Saturn::power_on(launch(rom), NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Saturn>, edge: u64) {
    let mut recovery = system.slot();
    let at = Time::saturn(edge);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    assert!(system.machine().now().edge >= edge);
}

fn hash(system: &mut System<Saturn>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn line(system: &System<Saturn>) -> u64 {
    system.machine().devices.time.line()
}

/// A cut inside a long transfer does not run the rest of it, and a run in
/// many parts, each from a restored state, is the same run.
#[test]
fn a_restored_run_is_the_same_run() {
    let rom = transfer_rom();
    let mut whole = power_on(&rom);
    let line = line(&whole);
    let end = 12 * line;
    run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let mut parts = power_on(&rom);
    let mut kept = parts.slot();
    let mut inside = 0;
    for part in 1..=60 {
        run_to(&mut parts, end / 60 * part);
        inside += u32::from(parts.machine().devices.hw.board.dma_at.is_some());
        let ahead = parts.machine().now().edge - parts.cut().edge;
        assert!(ahead < line, "a run went {ahead} ticks past its cut");
        parts.save(&mut kept).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert!(inside > 5, "{inside} cuts inside the transfer");
    run_to(&mut parts, end);
    assert!(hash(&mut parts) == expected, "the runs differ");
}

#[test]
fn a_state_file_opens_in_a_new_console_with_the_same_boot_rom() {
    let rom = transfer_rom();
    let mut system = power_on(&rom);
    let line = line(&system);
    system.saturn_set_pad(1, 0x0100).unwrap();
    run_to(&mut system, 3 * line + 17);
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.saturn_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.saturn_save_file(&mut file, &mut scratch).unwrap();
    run_to(&mut system, 6 * line);

    let mut fresh = power_on(&rom);
    let mut directory = Directory::new(entries);
    fresh
        .saturn_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::saturn(3 * line + 17));
    run_to(&mut fresh, 6 * line);
    assert!(hash(&mut fresh) == hash(&mut system), "the runs differ");

    // Another boot ROM and another area are other machines.
    let mut other = rom.clone();
    other[0x7_FFFF] = 1;
    let area = Area::Korea;
    let korea = Launch {
        profile: Profile { area },
        ..launch(&rom)
    };
    for launch in [launch(&other), korea] {
        let mut other = Saturn::power_on(launch, NonZeroU64::MIN).unwrap();
        let before = hash(&mut other);
        assert!(
            other
                .saturn_load_file(&file[..length], &mut scratch, &mut directory)
                .is_err()
        );
        assert!(hash(&mut other) == before, "a refused file left a trace");
    }
}

#[test]
fn a_target_without_room_before_the_horizon_is_refused() {
    let mut system = power_on(&rom(false, |_| {}));
    let mut recovery = system.slot();
    let time = system.machine().devices.time;
    let room = 2 * ROOM * time.line();
    for edge in [time.horizon() - room, time.horizon(), u64::MAX] {
        let outcome = system.run_until(&mut Play, Time::saturn(edge), &mut recovery);
        assert_eq!(outcome, RunOutcome::InvalidTarget);
    }
    let outcome = system.run_until(&mut Play, Time::pippin(1), &mut recovery);
    assert_eq!(outcome, RunOutcome::InvalidTarget);
    assert_eq!(system.cut(), Time::saturn(0));
}

#[test]
fn console_launch_checks_the_model_before_power_on() {
    let rom = transfer_rom();
    let short = &rom[1..];
    for (model, image, error) in [
        (
            Model::Victor,
            None,
            FirmwareError::Missing(FirmwareGroup::VSaturn),
        ),
        (
            Model::Sega(Area::Japan),
            Some(short),
            FirmwareError::Size(short.len()),
        ),
        (
            Model::Sega(Area::EuropePal),
            Some(rom.as_slice()),
            FirmwareError::Unknown(FirmwareGroup::Overseas),
        ),
    ] {
        let result = Saturn::power_on_console(model, image, START, None, NonZeroU64::MIN);
        assert_eq!(result.err(), Some(PowerOnError::Firmware(error)));
    }
}

#[test]
fn a_launch_checks_its_files_and_keeps_the_backup_memory() {
    let rom = vec![0; BOOT_ROM_BYTES as usize];
    let start = |launch| Saturn::power_on(launch, NonZeroU64::MIN);
    let none = start(launch(&[]));
    assert_eq!(none.err(), Some(PowerOnError::BootRom(BootRomSize)));
    let file: Vec<u8> = (0..=255).cycle().take(BACKUP_RAM_BYTES as usize).collect();
    let with = |file| {
        start(Launch {
            backup: Some(file),
            ..launch(&rom)
        })
    };
    assert_eq!(with(&file[1..]).err(), Some(PowerOnError::BackupSize));
    assert_eq!(with(&file).ok().unwrap().saturn_backup(), &file[..]);
}
