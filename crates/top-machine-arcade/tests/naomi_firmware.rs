// SPDX-License-Identifier: MPL-2.0
//! Optional NAOMI firmware boot with an empty cartridge connector. Provide the
//! unpacked files of the `naomi` and `mie` sets together in
//! `TOP_NAOMI_FIRMWARE_DIR`. The recipe selects each file by its hash.

use core::num::NonZeroU64;
use std::{
    env, fs,
    io::{self, Write},
};

use top_core::{Play, RunOutcome, System};
use top_machine_arcade::{
    Arcade, ArcadeExt, ArcadeMachine, LoadedRegions, REGISTRY, Sink, assemble_regions,
    drivers::naomi::{Cabinet, NAOMI, NO_CARTRIDGE, Saves},
};
use top_time::Time;

const FIRMWARE: &str = "TOP_NAOMI_FIRMWARE_DIR";
const SECOND: u64 = 529_200_000_000;

/// Counts the frames that have more than one colour.
#[derive(Default)]
struct Pictures(usize);

impl Sink for Pictures {
    fn frame(&mut self, _: u64, pixels: &[u32]) {
        if pixels.windows(2).any(|pair| pair[0] != pair[1]) {
            self.0 += 1;
        }
    }
    fn audio(&mut self, _: u64, _: [i16; 2]) {}
}

/// Runs the firmware for `seconds` and returns the pictures that it showed.
fn boot(regions: &LoadedRegions, saves: Saves<'_>, seconds: u64) -> (System<Arcade>, usize) {
    let mut system = Arcade::from_naomi(&NO_CARTRIDGE, regions, 1, saves, NonZeroU64::MIN).unwrap();
    let mut pictures = Pictures::default();
    let mut slot = system.slot();
    let target = Time::arcade(seconds * SECOND);
    assert_eq!(
        system.run_arcade_with_output(&mut Play, target, &mut slot, &mut pictures),
        RunOutcome::Reached(target)
    );
    (system, pictures.0)
}

fn cabinet(system: &System<Arcade>) -> &Cabinet {
    let ArcadeMachine::Naomi(cabinet) = system.machine() else {
        panic!("expected the NAOMI");
    };
    cabinet
}

#[test]
fn firmware_shows_a_picture_without_a_cartridge() {
    let Some(directory) = env::var_os(FIRMWARE) else {
        writeln!(io::stderr(), "SKIP: {FIRMWARE} is not set").unwrap();
        return;
    };
    let files: Vec<(String, Vec<u8>)> = fs::read_dir(directory)
        .expect("read firmware directory")
        .map(|entry| entry.expect("firmware directory entry").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(path).expect("read firmware file"))
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let layout = REGISTRY.resolve(&NAOMI).unwrap();
    let regions = assemble_regions(&layout, files.as_slice()).expect("the naomi and mie sets");

    let (_, pictures) = boot(&regions, Saves::default(), 5);
    assert_ne!(pictures, 0, "the firmware showed no picture");

    // What the firmware does with an erased EEPROM is not known, so this part
    // only reports it.
    let erased = [0xFF; 128];
    let saves = Saves {
        eeprom_main: Some(&erased),
        ..Saves::default()
    };
    let (system, pictures) = boot(&regions, saves, 5);
    let written = cabinet(&system).eeprom_main() != erased;
    writeln!(
        io::stderr(),
        "erased mainboard EEPROM: {pictures} pictures, written by the firmware: {written}"
    )
    .unwrap();
}
