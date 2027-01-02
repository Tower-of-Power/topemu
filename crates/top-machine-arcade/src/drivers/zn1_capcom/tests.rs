// SPDX-License-Identifier: MPL-2.0
//! The cabinet with the programs of [`sets::DIAGNOSTIC`]. Their module says
//! what they do in each field and what they leave in RAM.

use super::*;
use crate::{
    Arcade, ArcadeExt, ArcadeMachine, REGISTRY, assemble_regions,
    tests::{Output, run},
};
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_arcade_psx::security::SecurityChip;
use top_core::System;
use top_state::file::Directory;
use top_time::Time;

/// Every switch off.
const OFF: u8 = 0x0f;
const MICROSECOND: u64 = GRID_HZ / 1_000_000;

fn regions() -> LoadedRegions {
    let members = sets::diagnostic_members();
    let files: Vec<_> = members
        .iter()
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();
    assemble_regions(&REGISTRY.resolve(DIAGNOSTIC.set).unwrap(), &files[..]).unwrap()
}

fn start(
    regions: &LoadedRegions,
    dips: u8,
    kept: Option<&[u8]>,
) -> Result<System<Arcade>, StateError> {
    Arcade::from_game(&DIAGNOSTIC, regions, &[dips], kept, NonZeroU64::MIN)
}

fn boot(regions: &LoadedRegions) -> System<Arcade> {
    start(regions, OFF, None).unwrap()
}

fn cabinet(system: &System<Arcade>) -> &Cabinet {
    let ArcadeMachine::Zn1Capcom(cabinet) = system.machine() else {
        panic!("wrong board")
    };
    cabinet
}

fn ram<const N: usize>(system: &System<Arcade>, at: usize) -> [u8; N] {
    cabinet(system).board.ram()[at..at + N].try_into().unwrap()
}

fn word(system: &System<Arcade>, at: usize) -> u32 {
    u32::from_le_bytes(ram(system, at))
}

fn held() -> CabinetInput {
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::UP | Player::START | 0x090;
    held.players[1].bits = Player::LEFT | 0x200;
    held.switches.bits = Switch::TEST | Switch::COIN2;
    held
}

/// A state file, and the places that its directory needs.
fn save(system: &System<Arcade>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    file.truncate(length);
    (file, count)
}

/// What a security chip with this key sends back, lowest bit first.
fn answers(key: u8, sent: [u8; 2]) -> [u8; 2] {
    let cipher = Cipher::new([key; 8]);
    let mut chip = SecurityChip::new();
    chip.select(true);
    sent.map(|byte| {
        (0..8).fold(0, |answer, bit| {
            chip.fall();
            let level = u8::from(chip.output());
            chip.rise(&cipher, (byte >> bit) & 1 != 0);
            answer | level << bit
        })
    })
}

#[test]
fn a_program_reaches_every_device_of_both_boards() {
    let regions = regions();
    let mut system = start(&regions, 0b1101, None).unwrap();
    system.arcade_set_inputs(held()).unwrap();
    let output = run(&mut system, FIELD + 2_000 * MICROSECOND);

    // Code on the game board, and the country program.
    assert_eq!([word(&system, 0x200), word(&system, 0x204)], [0x5a42, 0xc7]);
    let [a, b] = answers(0x5a, [0, 0xa5]);
    let [c, d] = answers(0x3c, [0, 0xa5]);
    assert_eq!(ram(&system, 0x208), [a, b, c, d]);
    assert_eq!([word(&system, 0x210), word(&system, 0x214)], [1, 1]);
    // Contacts and kicks are active low. Player 1 holds buttons 1 and 4, and
    // player 2 button 6.
    assert_eq!(ram(&system, 0x220), [0xee, 0xfb, 0xfe, 0xde, 0xfe, 0xfb]);
    // One byte follows the operator switches.
    assert_eq!(ram(&system, 0x228), [0x1d, 0]);
    assert_eq!(&system.machine().nvram()[4..7], &[0xff, 1, 0xff]);

    // The command is at the speaker. The main processor reads open lines at
    // the latch, also after the Z80 has answered.
    assert_eq!(word(&system, 0x22c), u32::MAX);
    assert_eq!(output.samples.last().unwrap().1, [0x0101, 0]);
    let ticks: Vec<u64> = output.samples.iter().map(|sample| sample.0).collect();
    let made = cabinet(&system).board.edge().div_ceil(TIME.host_sample());
    let expected: Vec<u64> = (0..made).map(|index| index * TIME.host_sample()).collect();
    assert_eq!(ticks, expected);
}

#[test]
fn a_run_in_parts_is_the_same_run() {
    let regions = regions();
    let end = 3 * FIELD + FIELD / 3;
    let mut whole = boot(&regions);
    whole.arcade_set_inputs(held()).unwrap();
    let expected = run(&mut whole, end);
    assert_eq!(expected.frames.len(), 3);

    let mut parts = boot(&regions);
    parts.arcade_set_inputs(held()).unwrap();
    let mut output = Output::default();
    // From less than one instruction to a part of a field.
    let steps = [1, 40_009, 1_000_003, 90_000_049, 700_000_001];
    let mut at = 0;
    for step in steps.into_iter().cycle() {
        at = (at + step).min(end);
        let part = run(&mut parts, at);
        output.frames.extend(part.frames);
        output.samples.extend(part.samples);
        if at == end {
            break;
        }
    }
    assert!(output == expected, "picture or sound");
    assert!(save(&parts) == save(&whole), "state");
}

type Condition = fn(&Cabinet) -> bool;

#[test]
fn a_state_resumes_while_each_late_device_is_busy() {
    let regions = regions();
    let mut live = boot(&regions);
    let conditions: [(&str, Condition); 3] = [
        ("controller", |c| {
            c.board.endpoint.motherboard.wait().is_some()
        }),
        ("byte", |c| c.scalars().byte_moves()),
        ("EEPROM", |c| c.scalars().eeprom_writes()),
    ];
    // The work of a field begins with the vertical blank.
    let mut at = FIELD - 10 * TIME.line();
    run(&mut live, at);
    for (name, busy) in conditions {
        let limit = at + 1_000 * MICROSECOND;
        while !busy(cabinet(&live)) {
            at += 9 * MICROSECOND;
            assert!(at < limit, "{name}");
            run(&mut live, at);
        }
        let (file, count) = save(&live);
        let mut copy = boot(&regions);
        let mut scratch = copy.state_scratch();
        copy.arcade_load_file(&file, &mut scratch, &mut Directory::new(count))
            .unwrap();
        assert!(save(&copy).0 == file, "{name}");

        let mut original = boot(&regions);
        run(&mut original, at);
        let end = at + 2 * FIELD;
        let (expected, output) = (run(&mut original, end), run(&mut copy, end));
        assert!(output.samples == expected.samples, "{name}");
        // The first picture may come from the video memory at the load.
        assert!(output.frames[1] == expected.frames[1], "{name}");
        assert!(save(&copy) == save(&original), "{name}");
    }
}

#[test]
fn an_eeprom_write_cannot_end_later_than_one_that_starts_now() {
    let regions = regions();
    let mut system = boot(&regions);
    run(&mut system, FIELD);
    let cabinet = cabinet(&system);
    let now = cabinet.board.edge();
    let config = Config {
        harness: cabinet.harness,
        sound: *cabinet.board.endpoint.sound.config(),
    };
    let cut = Time::arcade(FIELD);
    let mut scalars = cabinet.scalars();
    for (ticks, accepted) in [(EEPROM_WRITE, true), (EEPROM_WRITE + 1, false)] {
        let mut chip = Eeprom::new(EEPROM_ID, ticks, &[0xff; EEPROM_LEN]);
        chip.write(now, 0, 1);
        scalars.set_eeprom(&chip);
        assert_eq!(scalars.validate_cut(&config, cut).is_ok(), accepted);
    }
}

#[test]
fn each_picture_is_one_complete_field() {
    let mut system = boot(&regions());
    let output = run(&mut system, 7 * FIELD);
    let columns = usize::from(WIDTH) / 2;
    assert_eq!(usize::from(cabinet(&system).width()), columns);
    for (index, (tick, pixels)) in (0_u32..).zip(&output.frames) {
        assert_eq!(*tick, (u64::from(index) + 1) * FIELD - 1);
        assert_eq!(pixels.len(), usize::from(WIDTH) * usize::from(HEIGHT));
        if index == 0 {
            // The program starts in the middle of it.
            continue;
        }
        let colour = pixels[0];
        assert_eq!((colour >> 19) & 0x1f, index, "field {index}");
        assert_eq!(colour & 0xff00_ffff, 0xff00_0000, "field {index}");
        for row in pixels.chunks_exact(usize::from(WIDTH)) {
            assert!(row[..columns].iter().all(|&pixel| pixel == colour));
            assert!(row[columns..].iter().all(|&pixel| pixel == 0xff00_0000));
        }
    }
}

#[test]
fn the_eeprom_is_kept_and_has_one_length() {
    let regions = regions();
    let mut system = start(&regions, OFF, Some(&[0x3c; EEPROM_LEN])).unwrap();
    assert_eq!(system.machine().nvram(), &[0x3c; EEPROM_LEN]);
    run(&mut system, FIELD + 2_000 * MICROSECOND);
    assert_eq!(&system.machine().nvram()[4..7], &[0x3c, 1, 0x3c]);
    system.arcade_reset().unwrap();
    assert_eq!(&system.machine().nvram()[4..7], &[0x3c, 1, 0x3c]);
    for length in [0, EEPROM_LEN - 1, EEPROM_LEN + 1] {
        let kept = vec![0; length];
        assert!(start(&regions, OFF, Some(&kept)).is_err(), "{length}");
    }
    assert!(start(&regions, 0x10, None).is_err());
}

#[test]
fn each_game_connects_its_own_controls() {
    let mut all = CabinetInput::IDLE;
    for player in &mut all.players {
        player.bits = Player::MASK;
    }
    all.switches.bits = 0xff;
    // Ports of the four players, service, system, and the kicks.
    let cases = [
        (TS2, [0x7f, 0x7f, 0x70, 0x70], 0x33, [7, 7]),
        (STARGLAD, [0x3f, 0x3f, 0x30, 0x30], 0x33, [3, 3]),
        (STARGLADJ, [0x3f, 0x3f, 0x30, 0x30], 0x33, [3, 3]),
        (GLPRACR, [0x3f, 0, 0, 0], 0x11, [0, 0]),
        (GLPRACRJ, [0x3f, 0, 0, 0], 0x11, [0, 0]),
    ];
    for (game, players, system, expected) in cases {
        let (harness, profile) = cabinet_of(&game);
        let held = harness.wired(all);
        assert!(harness.wired(held) == held, "{}", game.title);
        let (cabinet, kicks) = contacts(&harness, held, Panel::default());
        assert_eq!(cabinet.players, players, "{}", game.title);
        assert_eq!([cabinet.service, cabinet.system], [3, system]);
        assert_eq!(kicks.0, expected, "{}", game.title);
        let silent = game.title.starts_with("Gallop");
        assert_eq!(profile == Profile::Empty, silent, "{}", game.title);
    }
    // Button 3 is the first kick of a cabinet with four buttons.
    let (harness, _) = cabinet_of(&STARGLAD);
    let mut third = CabinetInput::IDLE;
    third.players[0].bits = 0x040;
    let (cabinet, kicks) = contacts(&harness, harness.wired(third), Panel::default());
    assert_eq!((cabinet.players, kicks.0), ([0, 0, 0x10, 0], [1, 0]));
}

#[test]
fn both_boards_meet_at_the_speakers() {
    assert_eq!(mix([100, -100], [10, 10]), [45, -25]);
    assert_eq!(
        mix([32_767, -32_768], [32_767, -32_768]),
        [i16::MAX, i16::MIN]
    );
}
