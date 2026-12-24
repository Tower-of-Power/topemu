// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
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
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"SABD", 4));
    assert_eq!(BEHAVIOUR_EPOCH, 1);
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
        boot()
            .saturn_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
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
                    0xb62c_34db_8967_ada1_d085_3f0d_08b2_f7ff,
                    0xa8f0_fde8_56b2_64d2
                ),
                (
                    0xb92e_f931_83a0_8cf8_da6c_a5ed_8eed_8db7,
                    0xdd37_325c_ea06_9dab
                )
            ]
        )
    );
}
