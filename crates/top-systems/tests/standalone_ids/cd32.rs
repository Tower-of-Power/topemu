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

/// Synthetic reset vectors, one all-zero ORI.B #0,D0, then STOP #$2700.
fn launch(standard: Standard) -> Launch {
    let mut kickstart = vec![0; ROM_BYTES];
    kickstart[..8].copy_from_slice(&[0, 0x10, 0, 0, 0, 0xF8, 1, 0]);
    kickstart[0x104..0x108].copy_from_slice(&0x4E72_2700_u32.to_be_bytes());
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
    assert_eq!((BEHAVIOUR_EPOCH, TIE_REVISION), (7, 1));
    let ids = [Standard::Pal, Standard::Ntsc].map(|standard| {
        let boot = || Cd32::power_on(launch(standard), INSTANCE).unwrap();
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::cd32(100_000_000);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        assert!(system.machine().cpu().registers.stopped);
        assert_eq!(system.machine().cpu().registers.pc, 0x00F8_0108);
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
                    168_562_757_466_860_210_418_943_752_297_155_566_982,
                    7_431_999_442_967_034_376
                ),
                (
                    8_185_648_630_639_127_013_367_807_996_267_138_979,
                    14_848_984_508_775_606_972
                ),
            ]
        )
    );
}
