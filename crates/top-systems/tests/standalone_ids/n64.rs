// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    n64::{
        BEHAVIOUR_EPOCH, Boot, Cic, Launch, MACHINE_TAG, Machine, N64, N64Ext, SaveKind, Standard,
    },
};

use super::common::INSTANCE;

/// Counts in data memory and in register 10, forever.
const PROGRAM: [u32; 5] = [
    0x3c09_a400, // LUI t1, 0xa400
    0x254a_0001, // ADDIU t2, t2, 1
    0x1000_fffe, // BEQ r0, r0, to the addition
    0xad2a_0000, // SW t2, 0(t1)
    0,
];

fn launch(standard: Standard) -> Launch {
    let mut cartridge = vec![0; 0x1000];
    for (bytes, word) in cartridge[0x40..].chunks_exact_mut(4).zip(PROGRAM) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Launch {
        standard,
        expansion_pak: false,
        boot: Boot::Direct,
        cartridge: cartridge.into(),
        chip: Some(Cic::Nus6102),
        save: SaveKind::Sram,
        clock: false,
        clock_start: top_systems::n64::CivilTime::Y2000,
        clock_away: None,
    }
}

#[test]
fn n64_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"N64C");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"N6BD", 2));
    assert_eq!(BEHAVIOUR_EPOCH, 1);
    let ids = [Standard::Ntsc, Standard::Pal, Standard::Mpal].map(|standard| {
        let boot = || N64::power_on(launch(standard), INSTANCE).unwrap();
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::n64(100_000_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        assert_eq!(system.machine().stop(), None);
        assert!(system.machine().cpu().registers.gpr[10] > 100);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.n64_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.n64_save_file(&mut file, &mut scratch).unwrap();
        boot()
            .n64_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            0x4071_6356_b400_102f,
            [
                (
                    0xc606_ab48_4ec7_6cc0_6802_5f14_153d_acb2,
                    0x7dd2_d6e0_59cb_a9af
                ),
                (
                    0x1b6b_9743_5262_d9dd_081e_682f_8af2_12ac,
                    0x7a93_faff_e35f_6eb3
                ),
                (
                    0x7283_4375_4ed9_2168_283a_811f_12b9_9d59,
                    0x5558_f300_1424_6771
                ),
            ]
        )
    );
}
