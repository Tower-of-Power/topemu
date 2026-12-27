// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    tvboy::{
        BEHAVIOUR_EPOCH, Cartridge, CharacterRows, Firmware, MACHINE_TAG, MASK_LEN, Machine, TvBoy,
        TvBoyExt, Variant,
    },
};

use super::common::INSTANCE;

#[test]
fn tvboy_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"TVBY");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"TVBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 1);
    let ids = [Variant::Mc6801U4, Variant::Hd6801V0P].map(|part| {
        let boot = || {
            let mut rom = vec![0; 4096];
            // Store a marker in common RAM and loop.
            rom[..6].copy_from_slice(&[0x86, 0x55, 0x97, 0x80, 0x20, 0xfe]);
            rom[4094] = 0xf0;
            let slot = Cartridge::new(rom.into(), part).unwrap();
            let mask = Firmware::new(&[0; MASK_LEN], CharacterRows::blank());
            TvBoy::power_on(slot, &mask, INSTANCE).unwrap()
        };
        let mut system = boot();
        let mut recovery = system.slot();
        // Just after AS on the high reset vector byte.
        assert!(matches!(
            system.run_until(&mut Play, Time::pcfx(1), &mut recovery),
            RunOutcome::Reached(time) if time == Time::pcfx(1)
        ));
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.tvboy_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.tvboy_save_file(&mut file, &mut scratch).unwrap();
        let mut restored = boot();
        restored
            .tvboy_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert!(matches!(
            restored.run_until(&mut Play, Time::pcfx(300_000), &mut recovery),
            RunOutcome::Reached(_)
        ));
        assert_eq!(restored.machine().board().peek(0x80), 0x55);
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            0x8d19_e026_c506_4edb,
            [
                (
                    0x7ba3_45b3_4c3f_c13a_f65d_247f_4666_9d11,
                    0x6bde_35fe_18a6_f80d
                ),
                (
                    0x0aaa_58c0_bfc6_3b4e_af31_87f6_c034_0d28,
                    0x9e24_212f_ac1f_2e09
                ),
            ]
        )
    );
}
