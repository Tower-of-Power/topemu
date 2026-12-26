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
fn system32_board_six_identities_and_cabinet_files() {
    use top_systems::arcade::{CabinetInput, CabinetSwitches, PlayerInput};

    assert_eq!(BoardId::System32 as u16, 6);
    assert_eq!(BoardId::System32.key(), "system32");
    for (name, expected) in [
        ("radm", 0x8c4f_3e2d_11f6_9db6_a181_1b1a_d09d_1f88),
        ("spidman", 0x6c0c_a3a1_f224_1a71_7f75_22fa_0e2c_e1ae),
        ("spidmanu", 0xa0f3_4d85_ac3c_465f_df96_10ef_19ec_3208),
        ("holo", 0xd78b_c488_8f76_022e_01dd_e10d_c841_d67a),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(game.driver.board_id, BoardId::System32);
        assert_eq!(game.driver.epoch, 1);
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
