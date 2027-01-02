// SPDX-License-Identifier: MPL-2.0
//! Synthetic PS3-V1 cabinet, and what the sets of PS5 and PS5V2 change. See
//! `romset::psikyo_sh2::diagnostic_program`.

use super::{Arcade, ArcadeExt, NonZeroU64, Output, Player, REGISTRY, Switch, run};
use crate::{
    ArcadeMachine, BoardId, CabinetInput, GameDef, LoadedRegions, RegionId, RomRegion, RomSetDef,
    ScreenOrientation, assemble_regions,
    drivers::psikyo_sh2::{
        DIAGNOSTIC, GUNBIRD2_DRIVER, LANDSCAPE, S1945II, S1945III_DRIVER, TGM2_DRIVER, wiring,
    },
    romset::psikyo_sh2::{DIAGNOSTIC as DIAGNOSTIC_SET, diagnostic_program},
};
use alloc::{vec, vec::Vec};
use top_arcade_psikyo_sh2::{Profile, Region};
use top_core::System;
use top_state::{StateError, Stateful, file::Directory};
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
fn every_set_fills_its_sockets_and_has_its_monitor() {
    use ScreenOrientation::{Rot0, Rot90};
    // Own sockets, all sockets, graphics without a socket, monitor.
    for (name, own, all, empty, monitor) in [
        ("s1945ii", 12, 12, 0, Rot90),
        ("soldivid", 9, 9, 0x200_0000, Rot0),
        ("soldividk", 2, 9, 0x200_0000, Rot0),
        ("daraku", 19, 19, 0, Rot0),
        ("sbomber", 14, 14, 0, Rot90),
        ("sbombera", 2, 14, 0, Rot90),
        ("gunbird2", 13, 13, 0, Rot90),
        ("gunbird2a", 3, 13, 0, Rot90),
        ("s1945iii", 13, 13, 0, Rot90),
        ("dragnblz", 24, 24, 0x40_0000, Rot90),
        ("gnbarich", 12, 12, 0x1c0_0000, Rot90),
        ("tgm2", 20, 20, 0xc0_0000, Rot0),
        ("tgm2p", 3, 20, 0xc0_0000, Rot0),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::PsikyoSh2, "{name}");
        assert_eq!(game.driver.screen.orientation, monitor, "{name}");
        assert_eq!(game.set.entries.len(), own, "{name}");
        let layout = REGISTRY.resolve(game.set).unwrap();
        assert_eq!(layout.loads().len(), all, "{name}");
        let parent = game.set.parent.map(|name| REGISTRY.game(name).unwrap());
        for region in parent.unwrap_or(game).set.regions {
            let sockets = layout.loads().iter().map(|load| load.entry);
            let filled: usize = sockets
                .filter(|entry| entry.region == region.id)
                .map(|entry| entry.length)
                .sum();
            let empty = match region.id {
                RegionId::Graphics => empty,
                // No image of this EEPROM is published.
                RegionId::NvramDefault if name.starts_with("soldivid") => region.length,
                _ => 0,
            };
            assert_eq!(filled + empty, region.length, "{name} {:?}", region.id);
        }
    }
}

#[test]
fn every_set_has_the_board_and_buttons_of_its_title() {
    for (name, profile, buttons, banks) in [
        ("s1945ii", Profile::S1945II, 2, 1),
        ("soldividk", Profile::S1945II, 3, 1),
        ("daraku", Profile::DARAKU, 4, 1),
        ("sbombera", Profile::S1945II, 2, 1),
        ("gunbird2a", Profile::GUNBIRD2, 3, 1),
        ("s1945iii", Profile::GUNBIRD2, 3, 1),
        ("dragnblz", Profile::DRAGNBLZ, 3, 1),
        ("gnbarich", Profile::DRAGNBLZ, 1, 1),
        ("tgm2", Profile::TGM2, 3, 0),
        ("tgm2p", Profile::TGM2, 3, 0),
    ] {
        let game = REGISTRY.game(name).unwrap();
        let (board, keys) = wiring(game);
        assert_eq!((board, keys.len()), (profile, buttons), "{name}");
        assert_eq!(game.driver.dips.len(), banks, "{name}");
        let lines = game.driver.screen.visible.height;
        assert_eq!(lines, profile.raster().visible_lines(), "{name}");
    }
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

/// The diagnostic under the name of another set, so with its harness.
const fn named(set_name: &'static str, regions: &'static [RomRegion]) -> RomSetDef {
    RomSetDef {
        set_name,
        regions,
        ..DIAGNOSTIC_SET
    }
}

/// The sockets of the diagnostic, with this length for the program region.
const fn sockets(program: usize) -> [RomRegion; 4] {
    const fn region(id: RegionId, length: usize) -> RomRegion {
        RomRegion {
            id,
            length,
            erased: 0xff,
        }
    }
    [
        region(RegionId::MainCpu, program),
        region(RegionId::Graphics, 128),
        region(RegionId::Samples, 4),
        region(RegionId::NvramDefault, 0x100),
    ]
}

/// The pads of PS5 by name, and a program written for PS3-V1 that finds no
/// port where PS5 has none.
#[test]
fn gunbird_2_and_strikers_iii_run_on_ps5_with_their_own_pads() {
    static REGIONS: [RomRegion; 4] = sockets(0x18_0000);
    static GUNBIRD2: GameDef = GameDef {
        title: "A is 1",
        driver: &GUNBIRD2_DRIVER,
        set: &named("gunbird2", &REGIONS),
    };
    static S1945III: GameDef = GameDef {
        title: "A is 2",
        driver: &S1945III_DRIVER,
        set: &named("s1945iii", &REGIONS),
    };
    let program = diagnostic_program();
    for (game, [a, b]) in [(&GUNBIRD2, [1, 2]), (&S1945III, [2, 1])] {
        let layout = REGISTRY.resolve(game.set).unwrap();
        let regions = assemble_regions(&layout, &[("program", program.as_slice())][..]).unwrap();
        let bank = game.driver.dips[0];
        assert_eq!(bank.pack(&[]), Some(b), "{}", game.title);
        for (version, pads) in [("japan", 0), ("international_a", a), ("international_b", b)] {
            assert_eq!(bank.pack(&[("psikyo_region", version)]), Some(pads));
        }
        let start = |pads| Arcade::from_game(game, &regions, &[pads], None, NonZeroU64::MIN);
        assert!(start(3).is_err());
        let mut system = start(b).unwrap();
        run(&mut system, 600_000);
        assert_eq!(port(&system), [0; 2], "{}", game.title);
        let ArcadeMachine::PsikyoSh2(cabinet) = system.machine() else {
            panic!("wrong board")
        };
        assert_eq!(cabinet.board.profile(), Profile::GUNBIRD2);
        let region = cabinet.board.config().region();
        assert_eq!(Some(region), Region::from_pads(b));
        // Three buttons reach the harness and a fourth does not.
        let mut input = CabinetInput::IDLE;
        input.players[1].bits = 0xf0;
        system.arcade_set_inputs(input).unwrap();
        assert_eq!(system.machine().inputs().players[1].bits, 0x70);
    }
}

/// The raster, the sticks and the EEPROM of TGM2. The program is the one for
/// PS3-V1 again, so the picture stays black.
#[test]
fn tgm2_has_240_lines_four_way_sticks_and_no_region_switch() {
    const FIELD: u64 = 6_499_696;
    static REGIONS: [RomRegion; 4] = sockets(0x10_0000);
    static TGM2: GameDef = GameDef {
        title: "240 lines",
        driver: &TGM2_DRIVER,
        set: &named("tgm2", &REGIONS),
    };
    let program = diagnostic_program();
    let layout = REGISTRY.resolve(TGM2.set).unwrap();
    let regions = assemble_regions(&layout, &[("program", program.as_slice())][..]).unwrap();
    let start = |dips: &[u8], kept: Option<&[u8]>| {
        Arcade::from_game(&TGM2, &regions, dips, kept, NonZeroU64::MIN)
    };
    assert!(start(&[0], None).is_err());
    let mut system = start(&[], Some(&[0x3c; 256])).unwrap();

    let out = run(&mut system, 2 * FIELD);
    let at: Vec<u64> = out.frames.iter().map(|frame| frame.0).collect();
    assert_eq!(at, [FIELD - 1, 2 * FIELD - 1]);
    assert!(out.frames.iter().all(|frame| frame.1.len() == 320 * 240));
    // Sample n ends at n * 8352.27 ticks.
    assert_eq!((out.samples.len(), out.samples[0].0), (1556, 8352));

    let hold = |system: &mut System<Arcade>, bits| {
        let mut input = CabinetInput::IDLE;
        input.players[0].bits = bits;
        system.arcade_set_inputs(input).unwrap();
        system.machine().inputs().players[0].bits
    };
    assert_eq!(hold(&mut system, Player::UP | 0xf0), Player::UP | 0x70);
    assert_eq!(hold(&mut system, Player::UP | Player::RIGHT), Player::UP);
    assert_eq!(hold(&mut system, Player::RIGHT), Player::RIGHT);
    assert_eq!(hold(&mut system, Player::UP | Player::RIGHT), Player::RIGHT);

    system.arcade_reset().unwrap();
    run(&mut system, 2 * FIELD + 1_000_000);
    assert_eq!(system.machine().nvram(), &[0x3c; 256]);
    // The factory image of these sockets is erased.
    assert_eq!(start(&[], None).unwrap().machine().nvram(), &[0xff; 256]);
}

#[test]
fn sol_divide_has_three_buttons_and_daraku_four_and_a_third_rom() {
    static SMALL: [RomRegion; 4] = sockets(0x10_0000);
    static LARGE: [RomRegion; 4] = sockets(0x20_0000);
    static SOLDIVID: GameDef = GameDef {
        title: "three buttons",
        driver: &LANDSCAPE,
        set: &named("soldivid", &SMALL),
    };
    static DARAKU: GameDef = GameDef {
        title: "four buttons",
        driver: &LANDSCAPE,
        set: &named("daraku", &LARGE),
    };
    // Lines of the buttons 1 to 5 of players 1 and 2.
    let sol_divide = [
        [0x0800_0000, 0x0008_0000],
        [0x0400_0000, 0x0004_0000],
        [0x0200_0000, 0x0002_0000],
        [0; 2],
        [0; 2],
    ];
    let daraku = [
        [0x0800_0000, 0x0008_0000],
        [0x0400_0000, 0x0004_0000],
        [0x0000_8000, 0x0000_0800],
        [0x0000_4000, 0x0000_0400],
        [0; 2],
    ];
    let program = diagnostic_program();
    for (game, buttons) in [(&SOLDIVID, sol_divide), (&DARAKU, daraku)] {
        let layout = REGISTRY.resolve(game.set).unwrap();
        let regions = assemble_regions(&layout, &[("program", program.as_slice())][..]).unwrap();
        let mut system =
            Arcade::from_game(game, &regions, &[WORLD], None, NonZeroU64::MIN).unwrap();
        let mut now = 600_000;
        run(&mut system, now);
        for (button, lines) in buttons.into_iter().enumerate() {
            for (player, line) in lines.into_iter().enumerate() {
                let mut input = CabinetInput::IDLE;
                input.players[player].bits = 0x10 << button;
                system.arcade_set_inputs(input).unwrap();
                let wired = system.machine().inputs() == input;
                assert_eq!(wired, line != 0, "{} {button}", game.title);
                now += 20_000;
                run(&mut system, now);
                assert_eq!(port(&system)[0], !line, "{} {button}", game.title);
            }
        }
    }
}
