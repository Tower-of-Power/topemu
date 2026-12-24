// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    cd32::{
        BEHAVIOUR_EPOCH, Cd32, Cd32Ext, Launch, MACHINE_TAG, Machine, Standard, TIE_REVISION,
        firmware::ROM_BYTES,
    },
};

use super::common::INSTANCE;

/// A Kickstart ROM with its two reset vectors, and an empty extended ROM.
fn launch(standard: Standard) -> Launch {
    let mut kickstart = vec![0; ROM_BYTES];
    kickstart[..8].copy_from_slice(&[0, 0x10, 0, 0, 0, 0xF8, 1, 0]);
    Launch {
        standard,
        kickstart: kickstart.into(),
        extended: vec![0; ROM_BYTES].into(),
    }
}

#[test]
fn cd32_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"CD32");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"C3BD", 1));
    assert_eq!((BEHAVIOUR_EPOCH, TIE_REVISION), (1, 1));
    let ids = [Standard::Pal, Standard::Ntsc].map(|standard| {
        let boot = || Cd32::power_on(launch(standard), INSTANCE).unwrap();
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::cd32(100_000_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        assert_eq!(system.machine().cpu().registers.pc, 0x00F8_0100);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.cd32_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.cd32_save_file(&mut file, &mut scratch).unwrap();
        boot()
            .cd32_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            9_918_858_809_441_157_371,
            [
                (
                    138_618_276_292_016_340_330_612_951_915_173_347_253,
                    706_109_793_390_209_252
                ),
                (
                    300_264_092_741_598_759_441_049_044_563_740_729_194,
                    6_744_651_274_355_545_342
                ),
            ]
        )
    );
}
