// SPDX-License-Identifier: MPL-2.0
use std::sync::Arc;

use top_state::{Stateful, file::Directory};
use top_systems::{
    Play, RunOutcome, Time,
    hyperscan::{
        BEHAVIOUR_EPOCH, DiscSet, FillProfile, HyperScanExt, HyperScanSystem, MACHINE_TAG, Machine,
        PowerOn, Setup,
    },
};

use super::common::INSTANCE;

fn sleep_rom() -> Arc<[u8]> {
    let mut rom = vec![0_u8; 64];
    let payload: u32 = 0x0c00_00c4;
    let encoded = 0x8000_8000 | ((payload & !0x7fff) << 1) | (payload & 0x7fff);
    rom[..4].copy_from_slice(&encoded.to_le_bytes());
    rom.into()
}

#[test]
fn hyperscan_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"HSCN");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"HSBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 1);
    let table = Machine::resource_table();
    assert!(table.closed(1));
    assert_eq!(table.fingerprint(), 0x619a_ba3b_77e4_5526);

    for (internal_rom, expected_fp) in [
        (None, 0xf9e3_0f5e_d179_a21d_ca25_e9c8_7b4d_f98b_u128),
        (
            Some(Arc::from(vec![0xaa_u8; 32])),
            0x81f3_82ae_8c6c_4a67_6155_5304_4798_73ad_u128,
        ),
    ] {
        let boot = || {
            HyperScanSystem::power_on(
                Setup {
                    parallel_rom: sleep_rom(),
                    internal_rom: internal_rom.clone(),
                    discs: DiscSet::default(),
                    power: PowerOn {
                        seed: 0,
                        profile: FillProfile::Zeros,
                    },
                },
                INSTANCE,
            )
            .unwrap()
            .unwrap()
        };
        let mut system = boot();
        assert_eq!(
            u128::from_be_bytes(system.machine().identity().fingerprint),
            expected_fp
        );
        let at = Time::hyperscan(12_345);
        let mut recovery = system.slot();
        assert_eq!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.hyperscan_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.hyperscan_save_file(&mut file, &mut scratch).unwrap();
        let mut restored = boot();
        restored
            .hyperscan_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(restored.cut(), at);
        let mut second = vec![0; bytes];
        let written = restored
            .hyperscan_save_file(&mut second, &mut scratch)
            .unwrap();
        assert_eq!(file[..length], second[..written]);
    }
}
