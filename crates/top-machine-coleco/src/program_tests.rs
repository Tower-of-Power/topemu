// SPDX-License-Identifier: MPL-2.0
//! The test cartridges of `testroms/coleco`, run as built. Each program lists
//! what it saw in RAM and on the screen.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_coleco::{memory::FIRMWARE_LEN, timing};
use top_core::{Play, RunOutcome, System};
use top_time::Time;

use super::*;

const IMAGES: &str = include_str!("../../../testroms/coleco/images.txt");

const MEASURED: u8 = 0;
const AS_EXPECTED: u8 = 1;

/// The bytes of one cartridge in the listing.
fn cartridge(name: &str) -> Cartridge {
    let hex = |text| usize::from_str_radix(text, 16).unwrap();
    let mut lines = IMAGES
        .lines()
        .skip_while(|line| line.split(' ').nth(1) != Some(name) || !line.starts_with("image "));
    let size = lines.next().unwrap().split(' ').nth(2).unwrap();
    let mut rom = vec![0xff; hex(size)];
    for line in lines.take_while(|line| !line.starts_with("image ")) {
        let (at, row) = line.split_once(' ').unwrap();
        for (cell, pair) in rom[hex(at)..].iter_mut().zip(row.as_bytes().chunks(2)) {
            *cell = u8::try_from(hex(core::str::from_utf8(pair).unwrap())).unwrap();
        }
    }
    Cartridge::from_image(rom.into(), None).unwrap()
}

/// In place of the console's ROM: go to the start address in the header, and
/// pass both interrupts on to the header's jumps.
fn firmware() -> Firmware {
    let mut rom = vec![0; FIRMWARE_LEN];
    for (at, code) in [
        // LD SP,$73B9; LD HL,($800A); JP (HL)
        (0x00, &[0x31, 0xb9, 0x73, 0x2a, 0x0a, 0x80, 0xe9][..]),
        (0x38, &[0xc3, 0x1e, 0x80]),
        (0x66, &[0xc3, 0x21, 0x80]),
    ] {
        rom[at..at + code.len()].copy_from_slice(code);
    }
    rom.into()
}

fn insert(name: &str, config: Config) -> System<Coleco> {
    Coleco::power_on(config, Some(firmware()), cartridge(name), NonZeroU64::MIN).unwrap()
}

/// Run until the program stops; its verdict and its list.
fn finish(system: &mut System<Coleco>, fields: u64) -> (u8, Vec<u8>) {
    let ram = |system: &System<Coleco>, offset| system.machine().board().memory().read_ram(offset);
    let mut recovery = system.slot();
    for field in 1..=fields {
        let at = Time::md(field * VideoStandard::Ntsc.field_ticks());
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        if ram(system, 0) == 0xa5 {
            let count = u16::from(ram(system, 2));
            let list: Vec<_> = (0..count).map(|at| ram(system, 0x10 + at)).collect();
            // The first row of the screen: two digits and a blank for each.
            let row = system.machine().board().video().vram()[0x1844..].chunks(3);
            for (cells, &byte) in row.zip(&list).take(8) {
                assert_eq!(cells, [byte >> 4, byte & 15, 16]);
            }
            return (ram(system, 1), list);
        }
    }
    panic!("the program did not stop in {fields} fields");
}

fn push(system: &mut System<Coleco>, tick: u64, change: ControllerChange) {
    let connector = ControllerPort::One;
    system
        .coleco_push_inputs(&[(Time::md(tick), ControllerInput { connector, change })])
        .unwrap();
}

#[test]
fn the_board_decodes_as_the_program_expects() {
    let mut system = insert("decode", Config::default());
    let list = vec![8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x5a];
    assert_eq!(finish(&mut system, 4), (AS_EXPECTED, list));
}

#[test]
fn each_strobe_selects_its_half_of_the_controllers() {
    let mut system = insert("controls", Config::default());
    let mut hand = HandController::RELEASED;
    hand.set_direction(Direction::Up, true);
    hand.set_left_fire(true);
    hand.set_key(Key::Digit1, true);
    let levels = ControllerLevels {
        hand,
        ..ControllerLevels::default()
    };
    let field = VideoStandard::Ntsc.field_ticks();
    push(&mut system, field, ControllerChange::Levels(levels));
    let list = vec![0x3e, 0x7d, 0x3e, 0x7d, 0x7f, 0x7f];
    assert_eq!(finish(&mut system, 6), (AS_EXPECTED, list));
}

#[test]
fn each_encoder_pulse_interrupts_once_and_shows_its_way() {
    let config = Config {
        controllers: ControllerBay::Separate([
            PortDevice::SuperAction(SuperAction::RELEASED),
            PortDevice::Empty,
        ]),
        ..Config::default()
    };
    // D5 is low for one way of turning and high for the other.
    // At 300 pulses a second, D7 is low again before the next one.
    let low = [1200, -1200].map(|speed| {
        let mut system = insert("spinner", config);
        push(&mut system, 1_000_000, ControllerChange::Speed(speed));
        let (verdict, list) = finish(&mut system, 10);
        assert_eq!((verdict, &list[..3]), (AS_EXPECTED, &[16; 3][..]));
        assert_eq!(list[4], 0, "D7 stays high");
        list[3]
    });
    assert!(low == [0, 16] || low == [16, 0], "{low:?}");
}

#[test]
fn the_bank_latches_select_what_the_programs_expect() {
    let mut mega = insert("banks", Config::default());
    let (verdict, list) = finish(&mut mega, 4);
    assert_eq!(verdict, AS_EXPECTED, "{list:?}");
    // Here a write selects (U-4004).
    assert_eq!((list.len(), list[19]), (20, 2));

    let mut activision = insert("activision", Config::default());
    let list = vec![2, 2, 3, 1, 0];
    assert_eq!(finish(&mut activision, 4), (AS_EXPECTED, list));
}

#[test]
fn a_program_detects_the_super_game_module() {
    for (expansion, list) in [
        (Expansion::None, vec![0, 0, 0, 1, 0xff]),
        (Expansion::SuperGameModule, vec![0, 1, 1, 1, 0x55]),
    ] {
        let config = Config {
            expansion,
            ..Config::default()
        };
        let mut system = insert("module", config);
        assert_eq!(finish(&mut system, 4), (AS_EXPECTED, list));
    }
}

/// The arithmetic of `testroms/coleco/README.md`, in hundredths of a clock.
#[test]
fn a_program_measures_the_sound_chip_stall() {
    // Of each field, the frame interrupt takes the first 92 clocks.
    let field = VideoStandard::Ntsc.field_ticks() / u64::from(timing::CPU_TICKS) - 92;
    let mut system = insert("stall", Config::default());
    let (verdict, list) = finish(&mut system, 110);
    assert_eq!((verdict, list.len()), (MEASURED, 6));
    let [nop, undecoded, sound] = [0, 2, 4].map(|at| {
        let turns = u64::from(u16::from_le_bytes([list[at], list[at + 1]]));
        // The rest of a turn takes 28 clocks.
        (3200 * field / turns - 2800) / 16
    });
    for (measured, clocks) in [(nop, 5), (undecoded, 12), (sound, 12 + 32)] {
        assert!(measured.abs_diff(clocks * 100) < 5, "{measured} {clocks}");
    }
}
