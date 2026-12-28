// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful,
    file::{Compatibility, Directory, FileMachine},
    xxh64,
};
use top_systems::{
    Play, RunOutcome, System, Time,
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
    assert_eq!(BEHAVIOUR_EPOCH, 21);
    let rom = test_rom();
    let ids = [Area::Japan, Area::EuropePal].map(|area| {
        let mut system = boot(area, &rom);
        let mut recovery = system.slot();
        // More than three lines.
        let at = Time::saturn(400_000_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        check_counter(system.machine());
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.saturn_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.saturn_save_file(&mut file, &mut scratch).unwrap();
        let report = boot(area, &rom)
            .saturn_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(report.compatibility, Compatibility::Exact);
        (
            [
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
            ]
            .map(|epoch| {
                u128::from_be_bytes(system.machine().prior_file_fingerprint(epoch).unwrap())
            }),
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
                    [
                        0xb123_b3eb_7df0_0c53_7753_5966_5b4e_0d30,
                        0xe723_c949_ca0f_fc0a_5e10_f2fe_2b06_5ff6,
                        0x7adc_3d29_610b_d9f3_bc78_d323_1eec_3246,
                        0xa1a3_7cf9_d414_1f01_d8be_c0e8_09fb_5eab,
                        0x1fe1_1ee8_2981_1f6a_3c19_8652_e10c_c1f1,
                        0x9d76_c810_b719_5ebb_8463_1a8a_e142_1353,
                        0xb549_cd96_2a68_ee35_d073_cbeb_b44f_ab0b,
                        0x00f5_77d9_dca2_e93d_1ebc_30f9_367f_c325,
                        0xab31_6cd2_3a8a_b5fc_7dc7_a5e1_542c_3410,
                        0xa6cc_d761_dfd7_1d07_ebdb_5dae_c309_f4d6,
                        0x5821_75b4_af16_3dd0_b4ae_89b7_02a9_6bc4,
                        0x2d03_38ae_329d_5676_b3af_d024_a453_94e2,
                        0x428d_372c_d6f4_d359_f1c9_e312_508e_8534,
                        0x4c3d_c096_c238_fe93_32ad_2d0b_02d8_817d,
                        0x5685_2fd4_9962_6850_9464_ae69_6710_96f7,
                        0xefe0_100e_baec_6ae7_b3fa_84a5_6096_3470,
                        0x74cb_a95f_355f_b178_f172_0beb_336c_2b33,
                        0x328c_ceb1_ba1a_f560_87f1_64bf_a489_c422,
                        0x6c77_aa45_7ccd_f9cb_83a3_93a0_79a3_099b,
                        0xaacc_bc4f_393a_cc56_d971_bbea_f8f5_3bb1,
                    ],
                    0x025a_a41f_0e57_3762_5965_1868_d30b_9ab3,
                    0x63be_ede7_20b3_5adb,
                ),
                (
                    [
                        0xb179_5476_e824_b545_2215_1919_5716_0091,
                        0x77e8_7a7b_8f34_87c9_b409_0ffc_f87e_b12d,
                        0xe820_df8f_ffab_a815_5366_a540_f5df_7515,
                        0xfb2e_5324_6766_a1d1_8bd3_a8ca_7b5d_bee9,
                        0xcbef_0bfe_5742_2744_8529_919f_476f_92d5,
                        0xe26e_b5f2_620f_06d1_3505_166b_a413_074c,
                        0x5a21_d6fe_c2a7_8954_e011_3a57_4264_cfec,
                        0x70a1_1b44_b12f_dd76_67df_a5a9_0cfd_14b9,
                        0xc84a_d7c7_49a1_e513_219d_14a4_1985_d98a,
                        0x64b0_13f8_72d0_77e5_a92a_0962_6542_4357,
                        0x135a_b5ba_0a67_6bd9_0e4f_813f_dd13_5e8a,
                        0x89db_f3ce_0acf_76ad_9e41_5eea_1f15_fa17,
                        0xa801_4d25_99db_2b70_1c7f_d122_e4aa_1660,
                        0x8afa_09c6_f6f2_69ee_15ee_5237_055a_465c,
                        0x6b04_68aa_344a_8c33_771c_5b77_6838_891e,
                        0xe6c9_c0b2_3acb_70d8_3dfe_2df1_ea90_13e0,
                        0xde8f_0354_af98_5b10_b3ff_3b5e_eaf1_35fe,
                        0xf2b8_183f_20bf_85fb_3bdd_711b_131c_3709,
                        0x185b_ed88_0e6f_7efb_7979_7a69_f85c_249a,
                        0x0ebc_26a4_5ef3_4830_6007_6304_bbba_68f7,
                    ],
                    0x8e6e_a805_49e2_1ca7_b21e_3ea7_380f_0de2,
                    0xa1cb_5ce1_b5e1_534d,
                ),
            ]
        )
    );
}

fn boot(area: Area, rom: &[u8]) -> System<Saturn> {
    let launch = Launch {
        profile: Profile { area },
        boot_rom: rom,
        start: Start {
            now: CivilTime::Y2000,
            away: None,
            kept: None,
        },
        backup: None,
    };
    Saturn::power_on(launch, INSTANCE).unwrap()
}

fn check_counter(machine: &Machine) {
    let mut count = 0;
    machine.blocks(|block| {
        if (block.id().path, block.id().key) == ([0; 4], 2) {
            count = u32::from_be_bytes(block.bytes()[0x10..0x14].try_into().unwrap());
        }
    });
    assert!((100..10_000).contains(&count), "{count} rounds");
}

fn test_rom() -> Vec<u8> {
    let mut rom = vec![0; 0x8_0000];
    // The entry and the stack.
    rom[..8].copy_from_slice(&[0, 0, 4, 0, 6, 0, 0x20, 0]);
    for (bytes, word) in rom[0x400..].chunks_exact_mut(2).zip(PROGRAM) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    rom
}
