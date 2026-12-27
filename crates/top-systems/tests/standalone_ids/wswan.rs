// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    wswan::{
        BEHAVIOUR_EPOCH, Cartridge, MACHINE_TAG, Machine, Mapper, Model, SaveType, Wswan, WswanExt,
    },
};

use super::common::INSTANCE;

/// Counts in the internal RAM and in AX, forever:
/// INC AX; MOV [0x2000], AX; OUT 0x01, AL; JMP to the start.
const PROGRAM: [u8; 9] = [0x40, 0x36, 0xA3, 0x00, 0x20, 0xE6, 0x01, 0xEB, 0xF7];
/// JMP F000:0000
const RESET: [u8; 5] = [0xEA, 0x00, 0x00, 0x00, 0xF0];

#[test]
fn wswan_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"WSWN");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"WSBD", 2));
    assert_eq!(BEHAVIOUR_EPOCH, 4);
    let ids = [
        (Model::Aswan, Mapper::Bandai2001),
        (Model::Sphinx, Mapper::Bandai2003),
        (Model::Sphinx2, Mapper::Bandai2003),
        (Model::Aswan, Mapper::Karnak),
    ]
    .map(|(model, mapper)| {
        let boot = || {
            let mut rom = vec![0; 0x1_0000].into_boxed_slice();
            rom[..PROGRAM.len()].copy_from_slice(&PROGRAM);
            rom[0xFFF0..][..RESET.len()].copy_from_slice(&RESET);
            let cartridge = Cartridge::new(rom, mapper, SaveType::Ram { bytes: 0x8000 });
            Wswan::power_on(model, cartridge, None, INSTANCE).unwrap()
        };
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::ngp(200_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        assert!(system.machine().board.ram.bytes()[0x2001] > 1);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.wswan_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system
            .wswan_save_file(&mut file, &mut scratch, &[])
            .unwrap();
        boot()
            .wswan_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            0x7a6c_ef72_8c57_ef26,
            [
                (
                    0xa6c4_8a3a_f3bc_1d24_802b_ab3e_02cb_4a54,
                    0x4bee_7157_fadf_040b,
                ),
                (
                    0x6dfe_de41_5449_a4dc_7b70_9fbe_557d_c7be,
                    0x5874_2acd_83a1_e940,
                ),
                (
                    0x505f_6a9b_4e2a_61e8_8de2_4fab_70fc_ca67,
                    0xfe63_6967_518f_b89d,
                ),
                (
                    0x0adb_84b1_aff9_54c2_ed67_780d_4cea_d70b,
                    0x6622_5512_6797_c471,
                ),
            ],
        )
    );
}
