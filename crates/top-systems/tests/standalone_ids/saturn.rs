// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful,
    file::{Compatibility, Directory, FileMachine},
    xxh64,
};
use top_systems::{
    Play, RunOutcome, Time,
    saturn::{
        Area, BEHAVIOUR_EPOCH, Launch, MACHINE_TAG, Profile, Saturn, SaturnExt, Start,
        machine::Machine,
    },
};
use top_time::civil::CivilTime;

use super::common::INSTANCE;

/// Count in a register and in the work RAM, for ever.
const PROGRAM: [u16; 8] = [
    0xd102, // mov.l @(8, pc), r1
    0x7001, // add #1, r0
    0x2102, // mov.l r0, @r1
    0xaffc, // bra to the addition
    0x0009, 0x0009, // nop
    0x2600, 0x0010, // the uncached address of a word in the work RAM
];

#[test]
fn saturn_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"SATN");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"SABD", 8));
    assert_eq!(BEHAVIOUR_EPOCH, 11);
    let mut rom = vec![0; 0x8_0000];
    // The entry and the stack.
    rom[..8].copy_from_slice(&[0, 0, 4, 0, 6, 0, 0x20, 0]);
    for (bytes, word) in rom[0x400..].chunks_exact_mut(2).zip(PROGRAM) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let ids = [Area::Japan, Area::EuropePal].map(|area| {
        let boot = || {
            let launch = Launch {
                profile: Profile { area },
                boot_rom: &rom,
                start: Start {
                    now: CivilTime::Y2000,
                    away: None,
                    kept: None,
                },
                backup: None,
            };
            Saturn::power_on(launch, INSTANCE).unwrap()
        };
        let mut system = boot();
        let mut recovery = system.slot();
        // More than three lines.
        let at = Time::saturn(400_000_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        let mut count = 0;
        system.machine().blocks(|block| {
            if (block.id().path, block.id().key) == ([0; 4], 2) {
                count = u32::from_be_bytes(block.bytes()[0x10..0x14].try_into().unwrap());
            }
        });
        assert!((100..10_000).contains(&count), "{count} rounds");
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.saturn_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.saturn_save_file(&mut file, &mut scratch).unwrap();
        let report = boot()
            .saturn_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(report.compatibility, Compatibility::Exact);
        (
            u128::from_be_bytes(system.machine().prior_file_fingerprint(1).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(2).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(3).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(4).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(5).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(6).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(7).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(8).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(9).unwrap()),
            u128::from_be_bytes(system.machine().prior_file_fingerprint(10).unwrap()),
            u128::from_be_bytes(system.machine().config().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            0xb2d4_7ae9_8826_509a,
            [
                (
                    0x5bbb_9edc_24c1_763d_8270_019d_e0fb_c4db,
                    0xf87b_46a4_31c9_1831_864f_267f_6979_30aa,
                    0x1270_1d8a_19ec_df34_efe9_78c3_d2df_b5f0,
                    0x0eab_b3d1_60de_6e76_79e0_7c73_4ed7_c6c3,
                    0x0ec2_ba19_8ff2_e93c_91ac_286d_98e1_248d,
                    0x7b76_224c_eee1_e549_27c1_0b27_0db2_5218,
                    0xd8ab_2dda_1a47_3778_f865_3b9e_3f2b_d049,
                    0xfa59_d2e8_72f9_e6f8_234e_2088_81a5_a658,
                    0x4698_9d4e_1d12_afb8_4bb1_f20d_d6ea_b988,
                    0xed3a_c715_f5fc_b057_e87a_7727_d4a1_3b09,
                    0xf555_8882_408e_f50e_9b4f_2b4f_7678_fa34,
                    0xc477_38f9_bda8_fb7c,
                ),
                (
                    0xce78_7e84_c504_5592_84fc_4655_e2a8_ca22,
                    0x9b68_6edc_f971_54e8_63e7_d111_edef_c3f6,
                    0x3742_954f_8b92_a206_95ce_6f89_2596_18c2,
                    0x4cde_816f_762a_642e_a9f6_1bdb_efef_196e,
                    0x1fc1_2122_4755_2c7e_e13f_54e3_c47d_4d29,
                    0x35a8_36c0_f67a_3a9b_3d4a_e721_0ad2_e153,
                    0x7753_cdfe_417b_85b3_2b14_5ef7_044f_8a99,
                    0x5535_fab6_a0eb_768a_bc98_b655_4553_5022,
                    0x59c3_8059_64c6_48cd_4f00_d1e6_027a_3dd8,
                    0x1bae_05a6_a2e2_bdcd_3f11_a7f2_0270_4441,
                    0x40cf_1bf2_1f5a_5324_164d_81c3_b272_f040,
                    0xcbc0_9b92_bf09_469d,
                ),
            ]
        )
    );
}
