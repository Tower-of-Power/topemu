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
                    0xea92_f0e0_adde_d458_b732_fa3e_82e5_9b7b,
                    0x7a97_b367_3328_78bf
                ),
                (
                    0x53af_2dab_8261_db68_684f_83d5_7377_3f09,
                    0x890d_8743_a899_b17d
                ),
                (
                    0x4d0c_7753_241e_3837_8690_3f1f_d617_a1e9,
                    0xfbd3_99b8_4226_ccbd
                )
            ]
        )
    );
}
