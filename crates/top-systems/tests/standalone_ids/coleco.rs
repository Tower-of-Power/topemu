// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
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
    assert_eq!(BEHAVIOUR_EPOCH, 2);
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
                    0x2777_65ba_2932_6133
                ),
                (
                    0x2215_26a6_9a6f_5fdb_a784_f6ff_e4d0_16be,
                    0xe08b_255f_0bd7_1551
                ),
                (
                    0xcd0e_7dda_a4c1_a284_2073_55a7_c614_8beb,
                    0xcc42_04a7_cb51_ea4d
                )
            ]
        )
    );
}
