// SPDX-License-Identifier: MPL-2.0
use super::common::INSTANCE;
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    arcade::{
        Arcade, ArcadeExt, ArcadeMachine, BoardId, MACHINE_TAG, REGISTRY, assemble_regions,
        test_board,
    },
};

#[test]
fn arcade_tables_identities_and_files() {
    let layout = REGISTRY
        .resolve(REGISTRY.game("test_board").unwrap().set)
        .unwrap();
    let regions = assemble_regions(&layout, &[][..]).unwrap();
    let boot = || Arcade::power_on(BoardId::TestBoard, &regions, 0, None, INSTANCE).unwrap();
    assert_eq!(MACHINE_TAG, *b"ARCD");
    assert_eq!(
        (ArcadeMachine::CHUNK, ArcadeMachine::VERSION),
        (*b"ARC0", 1)
    );
    assert_eq!(test_board::EPOCH, 1);
    let mut system = boot();
    let mut recovery = system.slot();
    let at = Time::arcade(843);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut restored = boot();
    restored
        .arcade_load_file(&file[..length], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), at);
    assert_eq!(
        (
            ArcadeMachine::resource_table().fingerprint(),
            u128::from_be_bytes(system.arcade_fingerprint()),
            xxh64(0, &file[..length])
        ),
        (
            0x0e3e_aaf9_949c_945e,
            0x4d78_4584_b621_a880_1962_16c3_3592_d684,
            0xbdbb_aa35_6591_c8f7
        )
    );
}

/// Populate the physical sockets with synthetic zeroes using the same
/// region declarations as the actual set. No member hashes are bypassed
/// in the production registry.
pub(super) fn blank_regions(
    set: &top_systems::arcade::RomSetDef,
) -> top_systems::arcade::LoadedRegions {
    use top_systems::arcade::RomSetDef;
    let regions = set
        .regions
        .iter()
        .copied()
        .map(|mut r| {
            r.erased = 0;
            r
        })
        .collect::<Vec<_>>();
    let blank = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        ..RomSetDef::empty("blank")
    }));
    assemble_regions(&REGISTRY.resolve(blank).unwrap(), &[][..]).unwrap()
}

#[test]
fn cps1_arcade_identity_and_all_three_switch_banks() {
    use top_systems::arcade::{CabinetInput, CabinetSwitches, PlayerInput};
    let game = REGISTRY.game("ffight").unwrap();
    assert_eq!(game.driver.board_id as u16, 2);
    assert_eq!(game.driver.epoch, 2);
    assert_eq!(game.driver.dips.len(), 3);
    for bank in game.driver.dips {
        assert_eq!(bank.pack(&[]), Some(255));
        assert_eq!(bank.pack(&[("sw1", "on"), ("sw8", "on")]), Some(126));
        assert!((0..=255).all(|n| bank.accepts(n)));
    }
    let regions = blank_regions(game.set);
    let boot = |dips: &[u8]| Arcade::from_game(game, &regions, dips, None, INSTANCE);
    assert!(boot(&[255; 2]).is_err());
    let mut system = boot(&[255; 3]).unwrap();
    assert_eq!(
        u128::from_be_bytes(system.arcade_fingerprint()),
        0x73c7_96a6_6949_e51d_e244_3e94_12c1_9c23
    );
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = PlayerInput::LEFT | PlayerInput::BUTTONS;
    input.players[1].bits = PlayerInput::UP | PlayerInput::START;
    input.switches.bits =
        CabinetSwitches::COIN2 | CabinetSwitches::SERVICE1 | CabinetSwitches::TEST;
    system.arcade_set_inputs(input).unwrap();
    assert_eq!(system.machine().inputs(), input);
    assert!(system.machine().nvram().is_empty());
    let mut recovery = system.slot();
    let at = Time::arcade(239 * 1024 + 313);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    for dips in [[254, 255, 255], [255, 254, 255], [255, 255, 254]] {
        let mut other = boot(&dips).unwrap();
        assert!(
            other
                .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
                .is_err()
        );
        assert_eq!(other.cut(), Time::arcade(0));
    }
    let mut restored = boot(&[255; 3]).unwrap();
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), at);
    assert_eq!(restored.machine().inputs(), input);
    let mut second = vec![0; size];
    let used = restored
        .arcade_save_file(&mut second, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..len], second[..used]);
}

#[test]
fn arcade_frogger_board_and_dual_cpu_file_identity() {
    use top_systems::arcade::frogger;
    let game = REGISTRY.game("frogger_diag").unwrap();
    assert_eq!(game.driver.board_id as u16, 3);
    assert_eq!(game.driver.epoch, 1);
    let [main, sound] = frogger::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[("main", main.as_slice()), ("sound", sound.as_slice())][..],
    )
    .unwrap();
    let boot = || Arcade::from_game(game, &regions, &[0x15], None, INSTANCE).unwrap();
    let mut system = boot();
    let mut recovery = system.slot();
    let cut = Time::arcade(51_239);
    assert_eq!(
        system.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut restored = boot();
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(
        (
            u128::from_be_bytes(restored.arcade_fingerprint()),
            xxh64(0, &file[..len])
        ),
        (
            0x05cd_77cb_24b0_5e0f_0f59_b07a_d3e3_e51d,
            0xa2a5_4332_ea31_20dd
        )
    );
}

#[test]
fn irem_m52_board_and_file_identity() {
    use top_systems::arcade::irem_m52;
    let game = REGISTRY.game("m52_diag").unwrap();
    assert_eq!(game.driver.board_id as u16, 13);
    assert_eq!(game.driver.board_id.key(), "irem_m52");
    assert_eq!(game.driver.epoch, 1);
    let [main, sound, vector, colour] = irem_m52::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[
            ("main", main.as_slice()),
            ("sound", sound.as_slice()),
            ("vector", vector.as_slice()),
            ("colour", colour.as_slice()),
        ][..],
    )
    .unwrap();
    let boot = || Arcade::from_game(game, &regions, &[0xfe, 0xfd], None, INSTANCE).unwrap();
    let mut system = boot();
    let mut recovery = system.slot();
    let cut = Time::arcade(51_239);
    assert_eq!(
        system.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut restored = boot();
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(
        format!(
            "{:032x} {:016x}",
            u128::from_be_bytes(restored.arcade_fingerprint()),
            xxh64(0, &file[..len])
        ),
        "db6ea31d96279de3578134d539a074bd e089ba2af3b8b1d6"
    );
}

#[test]
fn atari_system_2_board_and_file_identity() {
    use top_systems::arcade::atarisy2;
    let game = REGISTRY.game("atarisy2_diag").unwrap();
    assert_eq!(game.driver.board_id as u16, 14);
    assert_eq!(game.driver.board_id.key(), "atari_system2");
    assert_eq!(game.driver.epoch, 1);
    let programs = atarisy2::diagnostic_programs();
    let [a, b, c, d] = programs.each_ref().map(Vec::as_slice);
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[("boot", a), ("main", b), ("sound", c), ("vectors", d)][..],
    )
    .unwrap();
    let boot = || Arcade::from_game(game, &regions, &[0, 0xc0], None, INSTANCE).unwrap();
    let mut system = boot();
    let mut recovery = system.slot();
    let cut = Time::arcade(51_234_567);
    assert_eq!(
        system.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut restored = boot();
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(
        format!(
            "{:032x} {:016x}",
            u128::from_be_bytes(restored.arcade_fingerprint()),
            xxh64(0, &file[..len])
        ),
        "a7b8f68867fb9494631a0ac783b5a241 9f98cbd91abe72b3"
    );
}

#[test]
fn cps2_arcade_identity_directory_and_resumed_file() {
    use top_systems::arcade::romset::cps2;
    let game = REGISTRY.game("cps2_test").unwrap();
    let regions = cps2::diagnostic_regions(&REGISTRY).unwrap();
    assert_eq!(game.driver.board_id as u16, 4);
    assert_eq!(game.driver.board_id.key(), "cps2");
    assert_eq!(game.driver.epoch, 1);
    let boot = || Arcade::from_game(game, &regions, &[], None, INSTANCE).unwrap();
    let mut live = boot();
    assert_eq!(
        u128::from_be_bytes(live.arcade_fingerprint()),
        0xa204_4a8e_3267_67be_17b6_5f5a_3312_a107
    );
    let mut recovery = live.slot();
    let at = Time::arcade(170 * 15_360 + 3);
    assert_eq!(
        live.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let mut scratch = live.state_scratch();
    let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
    // IDEN, eight scalar instances and eleven memory blocks.
    assert_eq!(count, 20);
    let mut file = vec![0; size];
    let len = live.arcade_save_file(&mut file, &mut scratch, &[]).unwrap();
    file.truncate(len);
    let mut directory = Directory::new(count);
    let mut restored = boot();
    restored
        .arcade_load_file(&file, &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(restored.cut(), at);
    let mut second = vec![0; size];
    let used = restored
        .arcade_save_file(&mut second, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..], second[..used]);

    // File format v2. Pin every active path and version separately from
    // the payload, so a misplaced or duplicate device is easy to identify.
    let mut offset = 22;
    let mut scalars = Vec::new();
    let mut blocks = Vec::new();
    let mut video = None;
    while offset < len {
        let header = &file[offset..offset + 23];
        let tag: [u8; 4] = header[..4].try_into().unwrap();
        let path: [u8; 4] = header[4..8].try_into().unwrap();
        let version = u16::from_be_bytes(header[9..11].try_into().unwrap());
        let length = u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
        let end = offset + 23 + length;
        if tag == *b"AC2V" {
            video = Some((offset, end));
        }
        match header[8] {
            1 => scalars.push((tag, path, version)),
            2 => {
                assert_eq!(&tag[..3], b"MEM");
                assert_eq!(path, [1, 0, 0, 0]);
                blocks.push(tag[3]);
            }
            _ => assert!(tag == *b"IDEN" || tag == *b"END "),
        }
        offset = end + 8;
    }
    assert_eq!(offset, len);
    assert_eq!(
        scalars,
        [
            (*b"ARC0", [0; 4], 1),
            (*b"AC2B", [1, 0, 0, 0], 1),
            (*b"AC2V", [2, 0, 0, 0], 1),
            (*b"M68K", [3, 0, 0, 0], 4),
            (*b"Z80 ", [4, 0, 0, 0], 4),
            (*b"DS16", [5, 0, 0, 0], 1),
            (*b"QSND", [6, 0, 0, 0], 1),
            (*b"E93C", [7, 0, 0, 0], 1),
        ]
    );
    assert_eq!(blocks, (1..=11).collect::<Vec<_>>());

    // A valid checksum cannot make a foreign instance part of this cabinet.
    let (start, end) = video.unwrap();
    file[start + 4] = 9;
    let checksum = xxh64(0, &file[start..end]);
    file[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
    assert!(
        restored
            .arcade_load_file(&file, &mut scratch, &mut directory)
            .is_err()
    );
    let used = restored
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..used], second[..used]);
}

#[test]
fn system32_board_six_identities_and_cabinet_files() {
    use top_systems::arcade::{CabinetInput, CabinetSwitches, PlayerInput};

    assert_eq!(BoardId::System32 as u16, 6);
    assert_eq!(BoardId::System32.key(), "system32");
    for (name, expected) in [
        ("radm", 0x7ede_9d00_9f57_9226_da2f_83d6_eeb0_6c0e),
        ("spidman", 0x7df9_ebdd_1fb5_b5f8_1ff6_37fc_5b60_5cc9),
        ("spidmanu", 0x3303_b78f_a819_3578_321c_29c2_e78e_4e34),
        ("holo", 0xb9c9_de25_b1af_85a7_580e_0767_982c_9377),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::System32);
        assert_eq!(game.driver.epoch, 3);
        assert_eq!(game.driver.dips.len(), 1);
        let bank = &game.driver.dips[0];
        assert_eq!(bank.pack(&[]), Some(15));
        assert_eq!(bank.pack(&[("sw2", "on")]), Some(13));
        assert!((0..=255).all(|n| bank.accepts(n) == (n < 16)));
        let regions = blank_regions(game.set);
        let boot = |dips: u8, kept: Option<&[u8]>| {
            Arcade::from_game(game, &regions, &[dips], kept, INSTANCE)
        };
        assert!(boot(16, None).is_err());
        let mut system = boot(15, None).unwrap();
        assert_eq!(u128::from_be_bytes(system.arcade_fingerprint()), expected);
        let erased = if name == "radm" { 0 } else { 255 };
        assert_eq!(system.machine().nvram(), &[erased; 128]);
        let mut held = CabinetInput::IDLE;
        held.switches.bits = CabinetSwitches::COIN1 | CabinetSwitches::SERVICE2;
        held.players[0].bits = PlayerInput::START | (1 << 4);
        system.arcade_set_inputs(held).unwrap();
        let mut slot = system.slot();
        let at = Time::arcade(1579);
        assert_eq!(
            system.run_until(&mut Play, at, &mut slot),
            RunOutcome::Reached(at)
        );
        let mut scratch = system.state_scratch();
        let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = system
            .arcade_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        let mut dir = Directory::new(count);
        let mut other = boot(14, None).unwrap();
        assert!(
            other
                .arcade_load_file(&file[..len], &mut scratch, &mut dir)
                .is_err()
        );
        assert_eq!(other.cut(), Time::arcade(0));
        let mut restored = boot(15, Some(&[0x5a; 128])).unwrap();
        assert_eq!(restored.arcade_fingerprint(), system.arcade_fingerprint());
        assert_eq!(restored.machine().nvram(), &[0x5a; 128]);
        restored
            .arcade_load_file(&file[..len], &mut scratch, &mut dir)
            .unwrap();
        assert_eq!(restored.cut(), at);
        assert_eq!(restored.machine().inputs(), held);
        assert_eq!(restored.machine().nvram(), &[erased; 128]);
        let mut second = vec![0; size];
        let used = restored
            .arcade_save_file(&mut second, &mut scratch, &[])
            .unwrap();
        assert_eq!(file[..len], second[..used]);
    }
}

#[test]
fn cps3_arcade_identity_and_file_restore_bind_the_mounted_lanes() {
    use top_systems::arcade::{CabinetInput, CabinetSwitches, PlayerInput, drivers::cps3};
    let game = REGISTRY.game("cps3_test").unwrap();
    assert_eq!((BoardId::Cps3 as u16, BoardId::Cps3.key()), (5, "cps3"));
    assert_eq!(game.driver.board_id, BoardId::Cps3);
    assert_eq!(game.driver.epoch, 2);
    let regions = assemble_regions(&REGISTRY.resolve(game.set).unwrap(), &[][..]).unwrap();
    let boot = |battery: Option<&[u8]>| Arcade::from_game(game, &regions, &[], battery, INSTANCE);
    assert!(boot(Some(&[0; 127])).is_err());
    let mut system = boot(None).unwrap();
    let mut other = boot(Some(&[0x5a; 128])).unwrap();
    assert_eq!(system.arcade_fingerprint(), other.arcade_fingerprint());
    assert_eq!(
        u128::from_be_bytes(system.arcade_fingerprint()),
        0xe3f5_e92b_edb3_75f6_4c63_7481_7691_bc62
    );
    let mut input = CabinetInput::IDLE;
    input.players[0].bits = PlayerInput::LEFT | PlayerInput::BUTTONS;
    input.players[1].bits = PlayerInput::START;
    input.switches.bits = CabinetSwitches::COIN2 | CabinetSwitches::SERVICE1;
    system.arcade_set_inputs(input).unwrap();
    let mut recovery = system.slot();
    let cut = Time::arcade(314_219);
    assert_eq!(
        system.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    file.truncate(len);
    for chunk in [b"ARC0", b"AC3B", b"SH2 ", b"AC3V", b"AC3A", b"AC3F"] {
        assert!(file.windows(4).any(|tag| tag == chunk));
    }
    let mut dir = Directory::new(count);
    other
        .arcade_load_file(&file, &mut scratch, &mut dir)
        .unwrap();
    assert_eq!(other.cut(), cut);
    assert_eq!(other.machine().inputs(), input);
    assert_eq!(other.machine().frame_rgb(), system.machine().frame_rgb());
    assert_eq!(other.machine().nvram(), system.machine().nvram());
    let foreign = blank_regions(game.set);
    let mut wrong = Arcade::from_game(game, &foreign, &[], None, INSTANCE).unwrap();
    assert_ne!(wrong.arcade_fingerprint(), system.arcade_fingerprint());
    assert!(
        wrong
            .arcade_load_file(&file, &mut scratch, &mut dir)
            .is_err()
    );
    assert_eq!(wrong.cut(), Time::arcade(0));
    assert_eq!(wrong.machine().nvram(), &[0; 128]);
    let ArcadeMachine::Cps3(board) = system.machine() else {
        unreachable!()
    };
    let patch = board.simms();
    assert!(
        Arcade::from_cps3(
            game,
            &foreign,
            cps3::Saves {
                simms: Some(&patch),
                ..Default::default()
            },
            None,
            INSTANCE,
        )
        .is_err()
    );
}

#[test]
fn model1_diagnostic_identities_and_fitted_chip_paths() {
    use top_systems::arcade::drivers::model1::{DRIVER, FIGHTING, RACING};

    assert_eq!(DRIVER.board_id as u16, 7);
    assert_eq!(BoardId::Model1.key(), "model1");
    assert_eq!(DRIVER.epoch, 3);
    assert_eq!(DRIVER.clock.numerator.get(), 80_000_000);
    assert_eq!(DRIVER.screen.refresh.denominator.get(), 1_390_720);
    assert_eq!(DRIVER.nvram[0].length, 65_536);
    assert_eq!(DRIVER.nvram[1].length, 128);
    for (game, fingerprint, link) in [
        (&RACING, 0xaaa0_bb6f_fa3e_ff8c_0b0b_fd3d_aa24_fedb, true),
        (&FIGHTING, 0xc173_f9f9_4f24_b2eb_aa68_3e45_cb77_fbca, false),
    ] {
        let regions = blank_regions(game.set);
        let system = Arcade::from_game(game, &regions, &[255; 3], None, INSTANCE).unwrap();
        assert_eq!(
            u128::from_be_bytes(system.arcade_fingerprint()),
            fingerprint
        );
        assert_eq!(system.machine().identity().continuations.len(), 2);
        let (_, cache) = system.hash_tools();
        let paths = &cache.tree().scalars;
        assert_eq!(paths.len(), 20 + usize::from(link));
        assert!(paths.windows(2).all(|p| p[0].0 < p[1].0));
        assert_eq!(
            paths
                .iter()
                .any(|(path, tag, _)| *path == [1, 5, 0, 0] && tag == b"AM1L"),
            link
        );
        for (index, tag) in (2_u8..).zip([
            *b"V60 ", *b"MB86", *b"MB86", *b"MB86", *b"MB86", *b"MB86", *b"M68K", *b"MPCM",
            *b"MPCM", *b"OPN2", *b"I825", *b"I825", *b"Z80 ", *b"E93C",
        ]) {
            assert!(
                paths
                    .iter()
                    .any(|(path, id, _)| *path == [index, 0, 0, 0] && *id == tag)
            );
        }
    }
}

#[test]
fn model1_mid_instruction_file_binds_all_banks_and_preserves_both_saves() {
    use top_systems::arcade::drivers::model1::RACING;

    let regions = blank_regions(RACING.set);
    let boot = |banks: &[u8], battery: Option<&[u8]>, eeprom: Option<&[u8]>| {
        Arcade::from_game_with_eeprom(&RACING, &regions, banks, battery, eeprom, INSTANCE)
    };
    let dips = [0x12, 0x34, 0x56];
    let axes = [0x81, 0x3f, 0xa5];
    assert!(boot(&dips[..2], None, None).is_err());
    let battery = vec![0x4d; 0x1_0000];
    let mut system = boot(&dips, Some(&battery), Some(&[0x38; 128])).unwrap();
    system.arcade_set_driving_inputs(axes).unwrap();
    let mut slot = system.slot();
    let at = Time::arcade(24_537);
    assert_eq!(
        system.run_until(&mut Play, at, &mut slot),
        RunOutcome::Reached(at)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut directory = Directory::new(count);
    for i in 0..3 {
        let mut changed = dips;
        changed[i] ^= 1;
        let mut other = boot(&changed, None, None).unwrap();
        assert!(
            other
                .arcade_load_file(&file[..len], &mut scratch, &mut directory)
                .is_err()
        );
        assert_eq!(other.cut(), Time::arcade(0));
        assert_eq!(other.machine().eeprom().unwrap(), &[0; 128]);
    }
    let mut restored = boot(&dips, None, None).unwrap();
    assert_eq!(restored.arcade_fingerprint(), system.arcade_fingerprint());
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(restored.cut(), at);
    assert_eq!(restored.machine().nvram(), battery.as_slice());
    assert_eq!(restored.machine().eeprom().unwrap(), &[0x38; 128]);
    let ArcadeMachine::Model1(cabinet) = restored.machine() else {
        panic!("wrong driver")
    };
    assert_eq!(cabinet.driving_inputs(), Some(axes));
    let mut second = vec![0; size];
    let used = restored
        .arcade_save_file(&mut second, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..len], second[..used]);
}

#[test]
fn cps1_sf2m7_state_preserves_board_identity_even_with_identical_media() {
    let regions = blank_regions(REGISTRY.game("sf2m7").unwrap().set);
    let boot = |name| {
        Arcade::from_game(
            REGISTRY.game(name).unwrap(),
            &regions,
            &[255; 3],
            None,
            INSTANCE,
        )
        .unwrap()
    };
    let system = boot("sf2m7");
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut same = boot("sf2m7");
    same.arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(system.arcade_fingerprint(), same.arcade_fingerprint());
    for name in ["sf2ce", "sf2m4", "sf2rb"] {
        let mut other = boot(name);
        assert_ne!(system.arcade_fingerprint(), other.arcade_fingerprint());
        assert!(
            other
                .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
                .is_err()
        );
    }
}

fn assert_atomiswave_v2_directory(file: &[u8]) {
    let mut offset = 22;
    let mut scalars = Vec::new();
    let mut blocks = Vec::new();
    while offset < file.len() {
        let header = &file[offset..offset + 23];
        let tag: [u8; 4] = header[..4].try_into().unwrap();
        let path: [u8; 4] = header[4..8].try_into().unwrap();
        let version = u16::from_be_bytes(header[9..11].try_into().unwrap());
        let chunk_len = u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
        let end = offset + 23 + chunk_len;
        match header[8] {
            1 => scalars.push((tag, path, version)),
            2 => {
                assert_eq!(&tag[..3], b"MEM");
                blocks.push((path, tag[3]));
            }
            _ => assert!(tag == *b"IDEN" || tag == *b"END "),
        }
        offset = end + 8;
    }
    assert_eq!(offset, file.len());
    assert_eq!(
        scalars,
        [
            (*b"ARC0", [0, 0, 0, 0], 1),
            (*b"AAWB", [1, 0, 0, 0], 1),
            (*b"AAWS", [2, 0, 0, 0], 1),
            (*b"AAWH", [3, 0, 0, 0], 1),
            (*b"AAWA", [4, 0, 0, 0], 1),
            (*b"AR60", [4, 1, 0, 0], 1),
            (*b"AAWC", [5, 0, 0, 0], 1),
            (*b"AAWF", [6, 0, 0, 0], 1),
            (*b"AAWM", [7, 0, 0, 0], 1),
            (*b"AAWR", [9, 0, 0, 0], 1),
        ]
    );
    assert_eq!(
        blocks,
        [
            ([0, 0, 0, 0], 1),
            ([1, 0, 0, 0], 1),
            ([2, 0, 0, 0], 1),
            ([6, 0, 0, 0], 1),
            ([6, 0, 0, 0], 2),
        ]
    );
}

#[test]
fn atomiswave_board_eight_identity_chunks_and_file_restore() {
    use top_systems::arcade::{
        CabinetInput, CabinetSwitches, PlayerInput,
        romset::atomiswave::{DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES},
    };

    let game = REGISTRY.game("aw_diag").unwrap();
    assert_eq!(
        (BoardId::Atomiswave as u16, BoardId::Atomiswave.key()),
        (8, "atomiswave")
    );
    assert_eq!(game.driver.board_id, BoardId::Atomiswave);
    assert_eq!(game.driver.epoch, 5);
    assert_eq!(game.driver.clock.numerator.get(), 529_200_000_000);
    assert_eq!(game.driver.dips.len(), 1);
    assert_eq!(game.driver.nvram.len(), 2);
    assert_eq!(game.driver.nvram[0].length, 131_072);
    assert_eq!(game.driver.nvram[1].length, 131_072);

    let bank = &game.driver.dips[0];
    assert_eq!(bank.pack(&[]), Some(1));
    assert_eq!(bank.pack(&[("sw1", "15khz")]), Some(0));
    assert_eq!(bank.pack(&[("sw2", "on")]), Some(3));
    assert!((0..=255).all(|n| bank.accepts(n) == (n < 4)));

    let layout = REGISTRY.resolve(game.set).unwrap();
    let regions = assemble_regions(
        &layout,
        &[
            ("awbios_diag.ic23", DIAGNOSTIC_BIOS_BYTES),
            ("aw_diag.prog", DIAGNOSTIC_CART_BYTES),
        ][..],
    )
    .unwrap();
    let boot = |dips: u8, sram: Option<&[u8]>| {
        Arcade::power_on(BoardId::Atomiswave, &regions, dips, sram, INSTANCE)
    };
    assert!(boot(4, None).is_err());
    assert!(boot(0, Some(&[0; 128])).is_err());

    let mut live = boot(0, None).unwrap();
    let via_game = Arcade::from_game(game, &regions, &[0], None, INSTANCE).unwrap();
    assert_eq!(live.arcade_fingerprint(), via_game.arcade_fingerprint());
    assert_eq!(live.machine().nvram().len(), 131_072);

    let mut held = CabinetInput::IDLE;
    held.players[0].bits = PlayerInput::START | (1 << 4) | (1 << 6); // Start + Push 1 + C
    held.switches.bits = CabinetSwitches::COIN1 | CabinetSwitches::SERVICE1 | CabinetSwitches::TEST;
    live.arcade_set_inputs(held).unwrap();

    let mut slot = live.slot();
    let cut = Time::arcade(12_345_678);
    assert_eq!(
        live.run_until(&mut Play, cut, &mut slot),
        RunOutcome::Reached(cut)
    );

    let mut scratch = live.state_scratch();
    let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
    assert_eq!(count, 16);
    let mut file = vec![0u8; size];
    let len = live.arcade_save_file(&mut file, &mut scratch, &[]).unwrap();
    file.truncate(len);
    assert_atomiswave_v2_directory(&file);

    let mut dir = Directory::new(count);
    let mut wrong_dip = boot(1, None).unwrap();
    assert_ne!(wrong_dip.arcade_fingerprint(), live.arcade_fingerprint());
    assert!(
        wrong_dip
            .arcade_load_file(&file, &mut scratch, &mut dir)
            .is_err()
    );
    assert_eq!(wrong_dip.cut(), Time::arcade(0));

    let dirty_sram = vec![0x5Au8; 131_072];
    let mut restored = boot(0, Some(&dirty_sram)).unwrap();
    assert_eq!(restored.arcade_fingerprint(), live.arcade_fingerprint());
    restored
        .arcade_load_file(&file, &mut scratch, &mut dir)
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(restored.machine().inputs(), held);
    assert_eq!(restored.machine().nvram(), live.machine().nvram());

    let mut second = vec![0u8; size];
    let used = restored
        .arcade_save_file(&mut second, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..], second[..used]);
}

fn assert_naomi_v2_directory(file: &[u8]) {
    let mut offset = 22;
    let mut scalars = Vec::new();
    let mut blocks = Vec::new();
    while offset < file.len() {
        let header = &file[offset..offset + 23];
        let tag: [u8; 4] = header[..4].try_into().unwrap();
        let path: [u8; 4] = header[4..8].try_into().unwrap();
        let version = u16::from_be_bytes(header[9..11].try_into().unwrap());
        let chunk_len = u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
        let end = offset + 23 + chunk_len;
        match header[8] {
            1 => scalars.push((tag, path, version)),
            2 => {
                assert_eq!(&tag[..3], b"MEM");
                blocks.push((path, tag[3]));
            }
            _ => assert!(tag == *b"IDEN" || tag == *b"END "),
        }
        offset = end + 8;
    }
    assert_eq!(offset, file.len());
    assert_eq!(
        scalars,
        [
            (*b"ARC0", [0, 0, 0, 0], 1),
            (*b"ANMB", [1, 0, 0, 0], 2),
            (*b"ANMS", [3, 0, 0, 0], 1),
            (*b"ANMH", [4, 0, 0, 0], 1),
            (*b"ANMA", [5, 0, 0, 0], 1),
            (*b"AR60", [5, 0, 1, 0], 1),
            (*b"ANMR", [5, 0, 2, 0], 1),
            (*b"ANMC", [6, 0, 0, 0], 1),
            (*b"X76F", [6, 0, 1, 0], 1),
            (*b"5881", [6, 0, 2, 0], 1),
            (*b"ANME", [8, 0, 0, 0], 2),
            (*b"ANMM", [8, 0, 1, 0], 3),
            (*b"Z80 ", [8, 0, 2, 0], 4),
        ]
    );
    assert_eq!(
        blocks,
        [
            ([0, 0, 0, 0], 1),
            ([1, 0, 0, 0], 1),
            ([2, 0, 0, 0], 1),
            ([2, 0, 0, 0], 2),
            ([8, 0, 0, 0], 1),
            ([8, 0, 1, 0], 1),
            ([8, 0, 3, 0], 1),
            ([8, 0, 3, 0], 2),
        ]
    );
}

fn assert_naomi_driver_metadata(game: &top_systems::arcade::GameDef) {
    assert_eq!((BoardId::Naomi as u16, BoardId::Naomi.key()), (9, "naomi"));
    assert_eq!(game.driver.board_id, BoardId::Naomi);
    assert_eq!(game.driver.epoch, 15);
    assert_eq!(game.driver.clock.numerator.get(), 529_200_000_000);
    assert_eq!(game.driver.dips.len(), 1);
    assert_eq!(game.driver.nvram.len(), 3);
    assert_eq!(game.driver.nvram[0].length, 32_768);
    assert_eq!(game.driver.nvram[1].length, 128);
    assert_eq!(game.driver.nvram[2].length, 128);
    let bank = &game.driver.dips[0];
    assert_eq!(bank.pack(&[]), Some(15));
    assert_eq!(bank.pack(&[("sw1_1", "15khz")]), Some(14));
    assert_eq!(bank.pack(&[("sw1_4", "on")]), Some(7));
    assert!((0..=255).all(|n| bank.accepts(n) == (n < 16)));
}

#[test]
fn naomi_board_nine_identity_chunks_and_file_restore() {
    use top_systems::arcade::{
        CabinetInput, CabinetSwitches, PlayerInput,
        drivers::naomi,
        romset::naomi::{DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES, DIAGNOSTIC_MIE_BYTES},
    };

    let game = REGISTRY.game("naomi_diag").unwrap();
    assert_naomi_driver_metadata(game);

    let layout = REGISTRY.resolve(game.set).unwrap();
    let regions = assemble_regions(
        &layout,
        &[
            ("naomi_diag.ic27", DIAGNOSTIC_BIOS_BYTES),
            ("naomi_diag.mie", DIAGNOSTIC_MIE_BYTES),
            ("naomi_diag.cart", DIAGNOSTIC_CART_BYTES),
        ][..],
    )
    .unwrap();
    let boot = |dips: u8, sram: Option<&[u8]>| {
        Arcade::power_on(BoardId::Naomi, &regions, dips, sram, INSTANCE)
    };
    assert!(boot(16, None).is_err());
    assert!(boot(1, Some(&[0; 128])).is_err());

    let mut live = boot(1, None).unwrap();
    let via_game = Arcade::from_game(game, &regions, &[1], None, INSTANCE).unwrap();
    assert_eq!(live.arcade_fingerprint(), via_game.arcade_fingerprint());
    assert_eq!(live.machine().nvram().len(), 32_768);
    assert_eq!(live.machine().eeprom().unwrap().len(), 128);

    let mut held = CabinetInput::IDLE;
    held.players[0].bits = PlayerInput::START | (1 << 4) | (1 << 5);
    held.switches.bits = CabinetSwitches::COIN1 | CabinetSwitches::SERVICE1 | CabinetSwitches::TEST;
    live.arcade_set_inputs(held).unwrap();

    let mut slot = live.slot();
    let cut = Time::arcade(12_345_678);
    assert_eq!(
        live.run_until(&mut Play, cut, &mut slot),
        RunOutcome::Reached(cut)
    );

    let mut scratch = live.state_scratch();
    let (size, count) = live.arcade_file_requirements(&mut scratch).unwrap();
    assert_eq!(count, 22);
    let mut file = vec![0u8; size];
    let len = live.arcade_save_file(&mut file, &mut scratch, &[]).unwrap();
    file.truncate(len);
    assert_naomi_v2_directory(&file);

    let mut dir = Directory::new(count);
    let mut wrong_dip = boot(0, None).unwrap();
    assert_ne!(wrong_dip.arcade_fingerprint(), live.arcade_fingerprint());
    assert!(
        wrong_dip
            .arcade_load_file(&file, &mut scratch, &mut dir)
            .is_err()
    );
    assert_eq!(wrong_dip.cut(), Time::arcade(0));

    let dirty_sram = vec![0x5Au8; 32_768];
    let dirty_main = [0xA5u8; 128];
    let dirty_mie = [0x3Cu8; 128];
    let mut restored = Arcade::from_naomi(
        game,
        &regions,
        1,
        naomi::Saves {
            sram: Some(&dirty_sram),
            eeprom_main: Some(&dirty_main),
            eeprom_mie: Some(&dirty_mie),
            ..naomi::Saves::default()
        },
        INSTANCE,
    )
    .unwrap();
    assert_eq!(restored.arcade_fingerprint(), live.arcade_fingerprint());
    restored
        .arcade_load_file(&file, &mut scratch, &mut dir)
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(restored.machine().inputs(), held);
    assert_eq!(restored.machine().nvram(), live.machine().nvram());
    assert_eq!(restored.machine().eeprom(), live.machine().eeprom());

    let mut second = vec![0u8; size];
    let used = restored
        .arcade_save_file(&mut second, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..], second[..used]);
}

fn midway_identity_fixture(
    name: &str,
) -> (
    &'static top_systems::arcade::GameDef,
    top_systems::arcade::LoadedRegions,
) {
    use top_systems::arcade::{
        GameDef, LoadOp, RegionId, RomEntry, RomFlags, RomSetDef, Signature,
        romset::midway::{PIC, PIC_LEN},
    };
    let game = REGISTRY.game(name).unwrap();
    // Blank socket geometry is sufficient for a power-on identity. Give
    // the synthetic PIC its own audited member under a separate set name.
    let mut regions = game.set.regions.to_vec();
    for r in &mut regions {
        if r.id != PIC {
            r.length = 8;
        }
        r.erased = 0;
    }
    let bytes = [0; PIC_LEN];
    let entries = if regions.iter().any(|r| r.id == PIC) {
        let sig = Signature::of(&bytes);
        vec![RomEntry {
            name: "test_pic",
            region: RegionId::Other(64),
            offset: 0,
            length: PIC_LEN,
            op: LoadOp::Raw,
            sha1: sig.sha1,
            crc32: sig.crc32,
            flags: RomFlags::NONE,
        }]
    } else {
        Vec::new()
    };
    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        ..RomSetDef::empty("midway_blank")
    }));
    let fixture = Box::leak(Box::new(GameDef {
        driver: game.driver,
        title: "Midway test",
        set,
    }));
    let layout = REGISTRY.resolve(set).unwrap();
    (
        fixture,
        assemble_regions(&layout, &[("test_pic", bytes.as_slice())][..]).unwrap(),
    )
}

#[test]
fn midway_board_ids_fingerprints_and_active_chips() {
    use top_systems::arcade::drivers::midway;
    for (id, key, n) in [
        (BoardId::MidwayYUnit, "midway_y_unit", 10),
        (BoardId::MidwayTUnit, "midway_t_unit", 11),
        (BoardId::MidwayWolfUnit, "midway_wolf_unit", 12),
    ] {
        assert_eq!((id.key(), id as u16), (key, n));
    }
    let mk3 = REGISTRY.game("mk3").unwrap();
    assert_eq!(mk3.driver.board_id, BoardId::MidwayWolfUnit);
    assert!(midway::inventory_only(mk3));
    for (name, epoch, fingerprint, chunks) in [
        (
            "mkla4",
            1,
            0x0f7a_ad2d_8ea7_b39a_8ef5_9e85_9359_483du128,
            "ARC0AMYBAMYVT340AMSAM689YM21M629AMIO",
        ),
        (
            "mk",
            1,
            0x6a61_2537_2b0b_322b_778c_1a32_27d7_5e17,
            "ARC0AMTBAMTVT340AMSAM689YM21M629AMIO",
        ),
        (
            "mk2",
            4,
            0xfb8c_111d_5118_5da8_15f4_005b_d07a_1b62,
            "ARC0AMTBAMTVT340DCS0AD21AMIO",
        ),
        (
            "umk3",
            4,
            0xf3be_f8b3_fc33_6d94_03ac_ed6f_a17d_cec9,
            "ARC0AMWBAMTVT340DCS0AD21P16CAMIO",
        ),
    ] {
        let (game, regions) = midway_identity_fixture(name);
        let dips = game
            .driver
            .dips
            .iter()
            .map(|b| b.pack(&[]).unwrap())
            .collect::<Vec<_>>();
        let system = Arcade::from_game(game, &regions, &dips, None, INSTANCE).unwrap();
        assert_eq!(game.driver.epoch, epoch, "{name}");
        assert_eq!(game.driver.next_frame(0), Some(21_935_100));
        assert_eq!(
            u128::from_be_bytes(system.arcade_fingerprint()),
            fingerprint,
            "{name}"
        );
        let mut scratch = system.state_scratch();
        let (size, _) = system.arcade_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = system
            .arcade_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        let mut tags = Vec::new();
        let mut offset = 22;
        while offset < len {
            let header = &file[offset..offset + 23];
            if header[8] == 1 {
                let unit = if &header[..4] == b"AMIO" {
                    8
                } else {
                    u8::try_from(tags.len() / 4).unwrap()
                };
                assert_eq!(header[4..8], [unit, 0, 0, 0]);
                let version = if &header[..4] == b"AD21" { 2 } else { 1 };
                assert_eq!(header[9..11], [0, version]);
                tags.extend_from_slice(&header[..4]);
            }
            offset += 31 + u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
        }
        assert_eq!(offset, len);
        assert_eq!(tags, chunks.as_bytes(), "{name}");
    }
}

#[test]
fn psikyo_board_id_fingerprints_and_chips() {
    use top_systems::arcade::{
        drivers::psikyo_sh2::{DIAGNOSTIC, S1945II},
        romset::psikyo_sh2::diagnostic_program,
    };
    assert_eq!(
        (BoardId::PsikyoSh2 as u16, BoardId::PsikyoSh2.key()),
        (15, "psikyo_sh2")
    );
    assert_eq!(S1945II.driver.board_id, BoardId::PsikyoSh2);
    assert_eq!(S1945II.driver.epoch, 2);
    assert_eq!(S1945II.driver.next_frame(0), Some(3_340_908));
    let program = diagnostic_program();
    let regions = assemble_regions(
        &REGISTRY.resolve(DIAGNOSTIC.set).unwrap(),
        &[("program", program.as_slice())][..],
    )
    .unwrap();
    let boot = |region, kept: Option<&[u8]>| {
        Arcade::from_game(&DIAGNOSTIC, &regions, &[region], kept, INSTANCE).unwrap()
    };
    for (region, fingerprint) in [
        (0, 0x44b6_97e5_85e6_802e_b6ae_e76c_9156_e870_u128),
        (1, 0x5d69_24d8_899f_e0aa_0ab6_9fbb_3a30_03a5),
    ] {
        let system = boot(region, None);
        assert_eq!(
            u128::from_be_bytes(system.arcade_fingerprint()),
            fingerprint
        );
    }

    let mut system = boot(1, None);
    let mut recovery = system.slot();
    let at = Time::arcade(200_000);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut chunks = Vec::new();
    let mut offset = 22;
    while offset < len {
        let header = &file[offset..offset + 23];
        if header[8] == 1 {
            let tag = <[u8; 4]>::try_from(&header[..4]).unwrap();
            assert_eq!(header[5..8], [0; 3]);
            chunks.push((tag, header[4], header[10]));
        }
        offset += 31 + u32::from_be_bytes(header[19..23].try_into().unwrap()) as usize;
    }
    assert_eq!(offset, len);
    assert_eq!(
        chunks,
        [
            (*b"ARC0", 0, 1),
            (*b"APSB", 1, 2),
            (*b"SH2 ", 2, 8),
            (*b"OPL4", 4, 2),
            (*b"E956", 5, 1),
            (*b"APSR", 6, 1),
        ]
    );

    let mut restored = boot(1, Some(&[0; 256]));
    restored
        .arcade_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), at);
    assert_eq!(restored.machine().nvram(), &[0xa5; 256]);
    let mut second = vec![0; size];
    let used = restored
        .arcade_save_file(&mut second, &mut scratch, &[])
        .unwrap();
    assert_eq!(file[..len], second[..used]);
}
