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
        0xa1a3_b6f1_5c49_dab4_f9a6_ee32_f3cb_4eab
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
fn model1_diagnostic_identities_and_fitted_chip_paths() {
    use top_systems::arcade::drivers::model1::{DRIVER, FIGHTING, RACING};

    assert_eq!(DRIVER.board_id as u16, 7);
    assert_eq!(BoardId::Model1.key(), "model1");
    assert_eq!(DRIVER.epoch, 1);
    assert_eq!(DRIVER.clock.numerator.get(), 80_000_000);
    assert_eq!(DRIVER.screen.refresh.denominator.get(), 1_390_720);
    assert_eq!(DRIVER.nvram[0].length, 65_536);
    assert_eq!(DRIVER.nvram[1].length, 128);
    for (game, fingerprint, link) in [
        (&RACING, 0x6671_420c_3282_91e6_0493_c771_5ce2_b998, true),
        (&FIGHTING, 0x6e8b_225b_3957_8bb3_857a_ccf6_daa4_9d9a, false),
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
