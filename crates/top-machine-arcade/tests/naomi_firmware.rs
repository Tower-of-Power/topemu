// SPDX-License-Identifier: MPL-2.0
//! Optional NAOMI runs with real media. They read unpacked files and select
//! each file by its hash:
//! - `TOP_NAOMI_FIRMWARE_DIR` has the files of the `naomi` and `mie` sets, for
//!   a boot with an empty cartridge connector.
//! - `TOP_NAOMI_VIRNBA_DIR` has the files of the `virnba` set too, for a boot
//!   with that cartridge.

use core::num::NonZeroU64;
use std::{
    collections::BTreeSet,
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write},
};

use top_core::{Play, RunOutcome, System};
use top_machine_arcade::{
    Arcade, ArcadeExt, ArcadeMachine, GameDef, LoadedRegions, REGISTRY, RomSetDef, Sink,
    assemble_regions,
    drivers::naomi::{Cabinet, NAOMI, NO_CARTRIDGE, Saves},
    romset::naomi::{CART_SERIAL, cartridges},
};
use top_time::Time;

const FIRMWARE: &str = "TOP_NAOMI_FIRMWARE_DIR";
const VIRNBA: &str = "TOP_NAOMI_VIRNBA_DIR";
const VIRNBA_GAME: GameDef = cartridges::VIRNBA.game;
const SECOND: u64 = 529_200_000_000;

/// The different frames that have more than one colour, by their hash.
#[derive(Default)]
struct Pictures(BTreeSet<u64>);

impl Sink for Pictures {
    fn frame(&mut self, _: u64, pixels: &[u32]) {
        if pixels.windows(2).any(|pair| pair[0] != pair[1]) {
            let mut hash = DefaultHasher::new();
            pixels.hash(&mut hash);
            self.0.insert(hash.finish());
        }
    }
    fn audio(&mut self, _: u64, _: [i16; 2]) {}
}

/// Assembles `set` from the directory in `variable`, or reports the skip.
fn media(variable: &str, set: &'static RomSetDef) -> Option<LoadedRegions> {
    let Some(directory) = env::var_os(variable) else {
        eprintln!("SKIP: {variable} is not set");
        return None;
    };
    let files: Vec<(String, Vec<u8>)> = fs::read_dir(directory)
        .expect("read media directory")
        .map(|entry| entry.expect("media directory entry").path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(path).expect("read media file"))
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let layout = REGISTRY.resolve(set).unwrap();
    Some(assemble_regions(&layout, files.as_slice()).expect("every file of the set"))
}

/// SW1 with all switches off, which selects the 31 kHz monitor.
const SW1_OFF: u8 = 0x0F;

/// Runs the cabinet for `seconds` and returns the pictures that it showed.
fn boot(
    game: &'static GameDef,
    regions: &LoadedRegions,
    saves: Saves<'_>,
    seconds: u64,
) -> (System<Arcade>, BTreeSet<u64>) {
    let mut system = Arcade::from_naomi(game, regions, SW1_OFF, saves, NonZeroU64::MIN).unwrap();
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
    let Some(regions) = media(FIRMWARE, &NAOMI) else {
        return;
    };
    let (_, pictures) = boot(&NO_CARTRIDGE, &regions, Saves::default(), 5);
    assert!(!pictures.is_empty(), "the firmware showed no picture");

    // What the firmware does with an erased EEPROM is not known, so this part
    // only reports it.
    let erased = [0xFF; 128];
    let saves = Saves {
        eeprom_main: Some(&erased),
        ..Saves::default()
    };
    let (system, pictures) = boot(&NO_CARTRIDGE, &regions, saves, 5);
    let written = cabinet(&system).eeprom_main() != erased;
    writeln!(
        io::stderr(),
        "erased mainboard EEPROM: {} pictures, written by the firmware: {written}",
        pictures.len()
    )
    .unwrap();
}

#[test]
fn virnba_shows_what_an_empty_connector_does_not() {
    let Some(regions) = media(VIRNBA, VIRNBA_GAME.set) else {
        return;
    };
    let firmware = media(VIRNBA, &NAOMI).unwrap();
    let (_, without) = boot(&NO_CARTRIDGE, &firmware, Saves::default(), 20);
    let (system, with) = boot(&VIRNBA_GAME, &regions, Saves::default(), 20);

    let cabinet = cabinet(&system);
    let image = regions.get(CART_SERIAL).unwrap();
    writeln!(
        io::stderr(),
        "{} pictures, {} of them new; cartridge {:?}; serial memory changed: {}",
        with.len(),
        with.difference(&without).count(),
        cabinet.cartridge().state(),
        cabinet.cart_serial().unwrap()[..image.len()] != *image,
    )
    .unwrap();
    assert!(
        with.difference(&without).next().is_some(),
        "the cartridge changed nothing on the screen"
    );
}
