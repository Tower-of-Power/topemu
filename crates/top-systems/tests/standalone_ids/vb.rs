// SPDX-License-Identifier: MPL-2.0
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    vb::{BEHAVIOUR_EPOCH, CLOCK, MACHINE_TAG, VirtualBoy, VirtualBoyExt, machine::Machine},
};

use super::common::INSTANCE;

/// Count in work RAM and in register 29, forever.
const PROGRAM: [u16; 7] = [
    0xbc20, 0x0500, // MOVHI 0x0500, r0, r1
    0x44c1, // ADD 1, r6
    0xdcc1, 0x0000, // ST.W r6, 0[r1]
    0x70dd, // LDSR r6, 29
    0x8bf8, // BR -8
];
/// MOVHI 0x0700, r0, r31; JMP [r31]
const RESET: [u16; 3] = [0xbfe0, 0x0700, 0x181f];

#[test]
fn vb_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"VBOY");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"VBBD", 1));
    assert_eq!(BEHAVIOUR_EPOCH, 1);
    // No battery RAM, and the size used when the pak is not identified.
    let ids = [Some(0), None].map(|ram_bytes| {
        let boot = || {
            let mut rom = vec![0; 0x400].into_boxed_slice();
            for (at, code) in [(0, &PROGRAM[..]), (0x3f0, &RESET[..])] {
                for (bytes, word) in rom[at..].chunks_exact_mut(2).zip(code) {
                    bytes.copy_from_slice(&word.to_le_bytes());
                }
            }
            VirtualBoy::power_on(rom, ram_bytes, INSTANCE).unwrap()
        };
        let mut system = boot();
        let mut recovery = system.slot();
        let at = Time::pcfx(20_000 * CLOCK);
        assert!(matches!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(reached) if reached == at
        ));
        assert!(system.machine().cpu().system_register(29) > 100);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.vb_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.vb_save_file(&mut file, &mut scratch).unwrap();
        boot()
            .vb_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        (
            u128::from_be_bytes(system.machine().identity().fingerprint),
            xxh64(0, &file[..length]),
        )
    });
    assert_eq!(
        (Machine::resource_table().fingerprint(), ids),
        (
            0x1792_01e3_9b9e_552b,
            [
                (
                    0x0674_f029_f7e3_0d08_11d9_3eb7_e7f5_064a,
                    0x28e9_6777_0769_cc7c
                ),
                (
                    0x01db_8d90_17d6_6d32_1f0f_b47b_5f41_8aca,
                    0x490a_2acb_e0c7_b4fd
                )
            ]
        )
    );
}
