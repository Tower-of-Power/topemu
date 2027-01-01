// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful,
    file::{Directory, FileMachine},
    xxh64,
};
use top_systems::{
    Play, RunOutcome, Time,
    coleco::{
        BEHAVIOUR_EPOCH, BoardChoice, BoardKind, BoardProfile, Cartridge, Coleco, ColecoExt,
        Config, EepromPart, Expansion, MACHINE_TAG, Machine, Model, VideoStandard,
    },
};

use super::common::INSTANCE;

/// Count in RAM and at the sound chip, forever.
const PROGRAM: [u8; 12] = [
    0x21, 0x00, 0x70, // LD HL,$7000
    0x36, 0x00, // LD (HL),0
    0x34, // $05: INC (HL)
    0x7e, // LD A,(HL)
    0xd3, 0xff, // OUT ($FF),A
    0xc3, 0x05, 0x00, // JP $0005
];

#[test]
fn coleco_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"CLCO");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"CLBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 3);
    let ids = [
        (VideoStandard::Ntsc, Expansion::None, false),
        (VideoStandard::Ntsc, Expansion::SuperGameModule, true),
        (VideoStandard::Pal, Expansion::None, false),
    ]
    .map(|(video, expansion, game)| {
        let boot = || {
            let mut firmware = vec![0; 0x2000];
            firmware[..PROGRAM.len()].copy_from_slice(&PROGRAM);
            let config = Config {
                profile: BoardProfile::new(Model::ColecoVision, video),
                expansion,
                ..Config::default()
            };
            let cartridge = if game {
                let board = BoardChoice {
                    kind: BoardKind::Activision,
                    eeprom: Some(EepromPart::C24c08),
                };
                Cartridge::from_image(vec![0x5a; 0x1_0000].into(), Some(board)).unwrap()
            } else {
                Cartridge::Empty
            };
            Coleco::power_on(config, Some(firmware.into()), cartridge, INSTANCE).unwrap()
        };
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::md(300_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        assert!(system.machine().board().memory().read_ram(0) > 50);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.coleco_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.coleco_save_file(&mut file, &mut scratch).unwrap();
        boot()
            .coleco_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
            u128::from_be_bytes(system.machine().prior_file_fingerprint(2).unwrap()),
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            0x381a_2b47_2eab_30b7,
            [
                (
                    0x14bf_d35b_0ad3_f15f_894d_5dc4_00a7_737d,
                    0x3863_f0c4_586d_0307_5745_3570_9314_2e4e,
                    0x65cc_fcdb_7277_10f5
                ),
                (
                    0x2215_26a6_9a6f_5fdb_a784_f6ff_e4d0_16be,
                    0x25bd_ef46_e5cf_3f4e_8877_28a0_3d8f_3724,
                    0x6b66_fe3f_4482_da3b
                ),
                (
                    0xcd0e_7dda_a4c1_a284_2073_55a7_c614_8beb,
                    0x1acb_f1a1_3170_2679_aae0_8a3e_c0df_1881,
                    0x06b0_8954_ff3d_0002
                )
            ]
        )
    );
}

#[test]
fn em1_has_a_distinct_identity_and_the_2600_bus_trace() {
    use super::common::{KINDS, run};
    use top_systems::{
        a2600::{A2600, A2600StateExt, Config as Module},
        coleco::em1::{ExpansionModule1, PATH},
    };

    // Same cartridge and mid-WSYNC cut as a2600_tables_files_and_probes.
    let mut rom = vec![0xea; 4096];
    rom[..9].copy_from_slice(&[0xa9, 0, 0x85, 2, 0xa5, 0x80, 0x4c, 0, 0xf0]);
    rom[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    let module = Module::default();
    let mut stock = A2600::power_on(module, rom.clone().into(), INSTANCE).unwrap();
    let boot = |seed_delta: u64| {
        let mut host = Config {
            expansion: Expansion::Module1,
            ..Config::default()
        };
        host.power.seed ^= seed_delta;
        ExpansionModule1::power_on(
            host,
            Some(vec![0; 8192].into()),
            module,
            rom.clone().into(),
            INSTANCE,
        )
        .unwrap()
        .into_parts()
    };
    assert_eq!(PATH, [5, 2, 0, 0]);
    let ids = KINDS.map(|kind| {
        let (host, mut unit) = boot(0);
        let fingerprint = unit.state().identity_fingerprint();
        assert_ne!(fingerprint, stock.state().identity_fingerprint());
        assert_ne!(fingerprint, host.identity().fingerprint);
        assert_eq!(unit.state().schema_digest(), stock.state().schema_digest());
        assert_eq!(run(&mut unit, kind, 1), 0x207a_d990_533a_09b6);
        let mut slot = unit.slot();
        unit.save(&mut slot).unwrap();
        assert_eq!(stock.load(&mut slot), Err(top_state::StateError::Identity));
        let mut tools = unit.a2600_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = unit.a2600_save_file(&mut file, &mut tools).unwrap();
        let bytes = &file[..length];
        assert!(stock.a2600_load_file(bytes, &mut tools).is_err());
        // Same media and module, different power-on seed on the cold host.
        let (_, mut other) = boot(1);
        assert_eq!(other.load(&mut slot), Err(top_state::StateError::Identity));
        let mut positional = vec![0; unit.a2600_positional_len()];
        let mut scratch = unit.state_scratch();
        unit.a2600_encode(&mut positional, &mut scratch).unwrap();
        assert_eq!(
            other.a2600_decode(&positional, &mut scratch),
            Err(top_state::StateError::Identity)
        );
        assert!(matches!(
            other.a2600_load_file(bytes, &mut tools),
            Err(top_state::file::Error::Identity("cartridge host"))
        ));
        let (_, mut restored) = boot(0);
        restored.a2600_load_file(bytes, &mut tools).unwrap();
        assert_eq!(restored.cut(), unit.cut());
        (u128::from_be_bytes(fingerprint), xxh64(0, bytes))
    });
    let expected = (
        0x5429_cffb_17c7_4176_8be6_70d0_fc8f_d979,
        0x44cd_43cd_3fce_f959,
    );
    assert_eq!(ids, [expected; 3]);
}
