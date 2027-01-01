// SPDX-License-Identifier: MPL-2.0
//! Synthetic PS3-V1 cabinet. See `romset::psikyo_sh2::diagnostic_program`.

use super::{Arcade, ArcadeExt, NonZeroU64, Output, Player, REGISTRY, Switch, run};
use crate::{
    ArcadeMachine, BoardId, CabinetInput, LoadedRegions, assemble_regions,
    drivers::psikyo_sh2::{DIAGNOSTIC, S1945II},
    romset::psikyo_sh2::diagnostic_program,
};
use alloc::{vec, vec::Vec};
use top_core::System;
use top_state::{StateError, file::Directory};
use top_time::Time;

const JAPAN: u8 = 0;
const WORLD: u8 = 1;
/// Ticks just after the first and the second picture.
const FIELDS: [u64; 2] = [3_340_908, 6_681_815];

fn regions() -> LoadedRegions {
    let program = diagnostic_program();
    let layout = REGISTRY.resolve(DIAGNOSTIC.set).unwrap();
    assemble_regions(&layout, &[("program", program.as_slice())][..]).unwrap()
}

fn start(dips: &[u8], kept: Option<&[u8]>) -> Result<System<Arcade>, StateError> {
    Arcade::from_game(&DIAGNOSTIC, &regions(), dips, kept, NonZeroU64::MIN)
}

fn boot(kept: Option<&[u8]>) -> System<Arcade> {
    start(&[WORLD], kept).unwrap()
}

/// What the program last read from both longs of the input port.
fn port(system: &System<Arcade>) -> [u32; 2] {
    let ArcadeMachine::PsikyoSh2(cabinet) = system.machine() else {
        panic!("wrong board")
    };
    let ram = cabinet.board.work_ram();
    [0, 4].map(|at| u32::from_be_bytes(ram[at..at + 4].try_into().unwrap()))
}

fn held() -> CabinetInput {
    let mut held = CabinetInput::IDLE;
    held.players[0].bits = Player::UP | Player::START;
    held.players[1].bits = Player::LEFT | 0x30;
    held.switches.bits = Switch::COIN1 | Switch::TEST;
    held
}

#[test]
fn the_set_resolves_and_only_its_own_sockets_start_it() {
    let game = REGISTRY.game("s1945ii").unwrap();
    assert_eq!(game.driver.board_id, BoardId::PsikyoSh2);
    assert_eq!(
        (BoardId::PsikyoSh2 as u16, BoardId::PsikyoSh2.key()),
        (15, "psikyo_sh2")
    );
    assert_eq!(REGISTRY.resolve(game.set).unwrap().loads().len(), 12);
    let regions = regions();
    let foreign = Arcade::from_game(&S1945II, &regions, &[WORLD], None, NonZeroU64::MIN);
    assert!(foreign.is_err());
    assert!(start(&[], None).is_err());
    assert!(start(&[2], None).is_err());
    assert!(start(&[WORLD, 0], None).is_err());
}

#[test]
fn a_kept_eeprom_goes_before_the_factory_image() {
    assert_eq!(boot(None).machine().nvram(), &[0xa5; 256]);
    assert_eq!(boot(Some(&[0x3c; 256])).machine().nvram(), &[0x3c; 256]);
    for length in [0, 128, 255, 257] {
        assert!(start(&[WORLD], Some(&vec![0; length])).is_err(), "{length}");
    }
}

#[test]
fn two_fields_have_their_pictures_and_silence_at_48_khz() {
    let mut system = boot(None);
    system.arcade_set_inputs(held()).unwrap();
    let out = run(&mut system, FIELDS[1]);
    let at: Vec<u64> = out.frames.iter().map(|frame| frame.0).collect();
    assert_eq!(at, FIELDS.map(|end| end - 1));
    let pixels = &out.frames[1].1;
    assert_eq!(pixels.len(), 320 * 224);
    for (i, &pixel) in pixels.iter().enumerate() {
        let marker = i % 320 < 16 && i / 320 < 16;
        let expected = if marker { 0xff7e_e3ff } else { 0xff00_0000 };
        assert_eq!(pixel, expected, "dot {i}");
    }
    let rgb = system.machine().frame_rgb().unwrap();
    assert_eq!(&rgb[45..51], &[0x7e, 0xe3, 0xff, 0, 0, 0]);
    // The end of sample 1600 is the cut.
    assert_eq!(out.samples.len(), 1599);
    assert!(out.samples.iter().all(|&(_, sample)| sample == [0; 2]));
    // Sample n ends at n * 4176.13 ticks.
    assert_eq!(
        [0, 1, 1598].map(|n| out.samples[n].0),
        [4176, 8352, 6_677_638]
    );
}

#[test]
fn each_contact_pulls_its_own_line_low() {
    let mut system = boot(None);
    let mut now = 600_000;
    run(&mut system, now);
    assert_eq!(port(&system), [u32::MAX, 0x1100_0000]);
    let keys = [
        (Player::UP, 0x80),
        (Player::DOWN, 0x40),
        (Player::RIGHT, 0x20),
        (Player::LEFT, 0x10),
        (0x10, 0x08),
        (0x20, 0x04),
        (Player::START, 0x01),
    ];
    let mut cases = Vec::new();
    for (bit, line) in keys {
        for (player, shift) in [(0, 24), (1, 16)] {
            let mut input = CabinetInput::IDLE;
            input.players[player].bits = bit;
            cases.push((input, line << shift));
        }
    }
    for (bit, line) in [
        (Switch::COIN1, 0x01),
        (Switch::COIN2, 0x02),
        (Switch::SERVICE1, 0x10),
        (Switch::TEST, 0x20),
    ] {
        let mut input = CabinetInput::IDLE;
        input.switches.bits = bit;
        cases.push((input, line));
    }
    for (input, line) in cases {
        system.arcade_set_inputs(input).unwrap();
        assert_eq!(system.machine().inputs(), input);
        now += 20_000;
        run(&mut system, now);
        assert_eq!(port(&system)[0], !line, "{input:?}");
    }
    // The harness has no wire for a third button or a third player.
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = 0x40;
    input.players[2].bits = Player::UP;
    system.arcade_set_inputs(input).unwrap();
    assert_eq!(system.machine().inputs(), CabinetInput::IDLE);
    run(&mut system, now + 20_000);
    assert_eq!(port(&system)[0], u32::MAX);
}

#[test]
fn the_region_reaches_the_port_and_the_identity() {
    let mut japan = start(&[JAPAN], None).unwrap();
    run(&mut japan, 600_000);
    assert_eq!(port(&japan)[1], 0x1000_0000);
    let mut world = boot(Some(&[0; 256]));
    assert_eq!(
        world.arcade_fingerprint(),
        boot(None).arcade_fingerprint(),
        "saved settings are no identity"
    );
    assert_ne!(world.arcade_fingerprint(), japan.arcade_fingerprint());
    let mut scratch = japan.state_scratch();
    let mut image = vec![0; japan.arcade_positional_len()];
    japan.arcade_encode(&mut image, &mut scratch).unwrap();
    assert!(world.arcade_decode(&image, &mut scratch).is_err());
    assert_eq!(world.cut(), Time::arcade(0));
}

#[test]
fn a_cut_while_the_eeprom_programs_resumes_from_both_state_forms() {
    const CUT: u64 = 200_000;
    let rest = |system: &mut System<Arcade>| -> Output {
        let mut split = run(system, FIELDS[0] - 1);
        assert!(split.frames.is_empty());
        let tail = run(system, FIELDS[1]);
        split.frames.extend(tail.frames);
        split.samples.extend(tail.samples);
        split
    };
    let mut system = boot(None);
    system.arcade_set_inputs(held()).unwrap();
    let first = run(&mut system, CUT);
    assert!(first.frames.is_empty());
    assert_eq!(system.machine().nvram(), &[0xa5; 256]);
    let mut scratch = system.state_scratch();
    let mut rewind = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut rewind, &mut scratch).unwrap();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();

    let expected = rest(&mut system);
    let mut written = [0xa5; 256];
    written[5] = 0x5a;
    assert_eq!(system.machine().nvram(), &written);
    let mut whole = boot(None);
    whole.arcade_set_inputs(held()).unwrap();
    let output = run(&mut whole, FIELDS[1]);
    assert_eq!(output.frames, expected.frames);
    assert_eq!(output.samples[..first.samples.len()], first.samples);
    assert_eq!(output.samples[first.samples.len()..], expected.samples);

    system.arcade_decode(&rewind, &mut scratch).unwrap();
    assert_eq!(system.machine().nvram(), &[0xa5; 256]);
    assert_eq!(rest(&mut system), expected);
    let mut restored = boot(Some(&[0; 256]));
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), Time::arcade(CUT));
    assert_eq!(restored.machine().inputs(), held());
    assert_eq!(restored.machine().nvram(), &[0xa5; 256]);
    assert_eq!(rest(&mut restored), expected);
    assert_eq!(restored.machine().nvram(), &written);
}

#[test]
fn a_reset_starts_the_program_again_and_keeps_the_eeprom() {
    let mut system = boot(None);
    run(&mut system, 600_000);
    let mut written = [0xa5; 256];
    written[5] = 0x5a;
    assert_eq!(system.machine().nvram(), &written);
    let mut held = CabinetInput::IDLE;
    held.switches.bits = Switch::COIN2;
    system.arcade_set_inputs(held).unwrap();
    system.arcade_reset().unwrap();
    assert_eq!(system.machine().nvram(), &written);
    assert_eq!(system.machine().inputs(), held);
    // The program sets up the board before it reads the port.
    run(&mut system, 601_000);
    assert_eq!(port(&system)[0], u32::MAX);
    run(&mut system, 1_200_000);
    assert_eq!(port(&system)[0], !2);
}
