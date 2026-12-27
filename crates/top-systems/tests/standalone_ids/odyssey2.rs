// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    odyssey2::{BEHAVIOUR_EPOCH, CharacterRom, MACHINE_TAG, Machine, Model, Odyssey2, Odyssey2Ext},
};

use super::common::INSTANCE;

/// Count into the colour and the volume, forever.
const PROGRAM: [u8; 17] = [
    0x23, 0xb7, 0x39, // video chip selected
    0x23, 0xff, 0xb8, 0xa7, 0x90, // shift register
    0x17, 0xb8, 0xa3, 0x90, // $08: colour
    0xb8, 0xaa, 0x90, // sound
    0x04, 0x08,
];

#[test]
fn odyssey2_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"ODY2");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"O2BD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 1);
    let ids = [
        Model::Odyssey2,
        Model::VideopacG7000,
        Model::PhilipsC52,
        Model::OdysseyBrazil,
    ]
    .map(|model| {
        let boot = || {
            let mut firmware = Box::new([0; 1024]);
            firmware[..PROGRAM.len()].copy_from_slice(&PROGRAM);
            Odyssey2::power_on(model, firmware, CharacterRom([0x5a; 512]), None, INSTANCE).unwrap()
        };
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::odyssey2(900_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.odyssey2_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.odyssey2_save_file(&mut file, &mut scratch).unwrap();
        boot()
            .odyssey2_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        Machine::resource_table().fingerprint(),
        0x6a74_0581_5755_b5a0
    );
    assert_eq!(
        ids,
        [
            (
                0x8acc_c270_2cc0_61cd_9ba6_8d81_65f0_1fb1,
                0x3e74_6f5c_4a26_fdb2
            ),
            (
                0x4a70_501c_028e_11fc_e3b8_17aa_d4db_2343,
                0xd575_84a4_8437_1603
            ),
            (
                0x6d1a_5bcf_baca_d991_be3c_e733_ae6b_6c25,
                0xc3dd_038b_526e_0805
            ),
            (
                0x5b28_f731_c0b6_0387_f8d7_904b_c690_655b,
                0xce6c_3d71_4339_54ab
            ),
        ]
    );
}

#[test]
fn odyssey2_videopac_plus_identities_and_files() {
    use top_systems::odyssey2::{PlusModel, ef934x};

    let ids = [PlusModel::VideopacG7400, PlusModel::Jopac].map(|model| {
        let boot = || {
            Odyssey2::power_on_plus(
                model,
                Box::new([0; 1024]),
                CharacterRom([0; 512]),
                ef934x::CharacterRom::EMPTY,
                None,
                INSTANCE,
            )
            .unwrap()
        };
        let system = boot();
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.odyssey2_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.odyssey2_save_file(&mut file, &mut scratch).unwrap();
        let mut restored = boot();
        restored
            .odyssey2_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(system.machine().scalars(), restored.machine().scalars());
        u128::from_be_bytes(system.machine().identity().fingerprint)
    });
    assert_eq!(
        ids,
        [
            0x8ac3_b8a1_1a70_02d2_aecf_0122_5727_cadf,
            0x9630_b04c_fc6d_f460_cc57_479c_3d40_9a9f,
        ]
    );
}
