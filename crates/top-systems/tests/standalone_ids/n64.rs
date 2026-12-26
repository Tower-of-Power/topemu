// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful, Synced,
    file::{self, Compatibility, Directory, FileMachine, Identity},
    xxh64,
};
use top_systems::{
    Play, RunOutcome, System, Time,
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

fn run(system: &mut System<N64>) {
    let mut recovery = system.slot();
    let at = Time::n64(100_000_000);
    assert!(matches!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(reached) if reached == at
    ));
    assert_eq!(system.machine().stop(), None);
    assert!(system.machine().cpu().registers.gpr[10] > 100);
}

/// This program stays in signal memory and never touches CP0. The timing
/// correction leaves its state unchanged, so we can reproduce the original
/// files byte for byte and check migration against the epoch 1 witnesses.
fn epoch_one(standard: Standard, current: &[u8]) -> (u128, u64) {
    let machine = Machine::new(launch(standard)).unwrap();
    let mut identity = machine.identity();
    identity.behaviour_epoch = 1;
    identity.fingerprint = machine.prior_file_fingerprint(1).unwrap();
    let mut state = Synced::new(machine, INSTANCE, &identity).unwrap();
    state.set_cut(Time::n64(0));
    let mut old = System::<N64>::from_synced(state);
    run(&mut old);
    let mut scratch = old.state_scratch();
    let (bytes, entries) = old.n64_file_requirements(&mut scratch).unwrap();
    let mut data = vec![0; bytes];
    let length = old.machine().config().with_file_identity(|id| {
        let prior = Identity { release: 1, ..*id };
        file::encode(old.state(), &prior, &mut data, &mut scratch).unwrap()
    });
    let digest = xxh64(0, &data[..length]);
    let mut fresh = N64::power_on(launch(standard), INSTANCE).unwrap();
    let report = fresh
        .n64_load_file(&data[..length], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(report.compatibility, Compatibility::Migrated);
    let length = fresh.n64_save_file(&mut data, &mut scratch).unwrap();
    // Report the first mismatch without printing either state file.
    assert_eq!(current.len(), length);
    let mismatch = current
        .iter()
        .zip(&data[..length])
        .position(|(a, b)| a != b);
    assert_eq!(mismatch, None, "{standard:?} first differing byte");
    (u128::from_be_bytes(identity.fingerprint), digest)
}

#[test]
fn n64_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"N64C");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"N6BD", 3));
    assert_eq!(BEHAVIOUR_EPOCH, 2);
    let ids = [Standard::Ntsc, Standard::Pal, Standard::Mpal].map(|standard| {
        let boot = || N64::power_on(launch(standard), INSTANCE).unwrap();
        let mut system = boot();
        run(&mut system);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.n64_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.n64_save_file(&mut file, &mut scratch).unwrap();
        let report = boot()
            .n64_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(report.compatibility, Compatibility::Exact);
        let fingerprint = u128::from_be_bytes(system.machine().identity().fingerprint);
        let digest = xxh64(0, &file[..length]);
        (epoch_one(standard, &file[..length]), (fingerprint, digest))
    });
    let original = ids.map(|(old, _)| old);
    assert_eq!(
        (Machine::resource_table().fingerprint(), original),
        (
            0x4071_6356_b400_102f,
            [
                (
                    0xc606_ab48_4ec7_6cc0_6802_5f14_153d_acb2,
                    0x552a_8d9b_33e1_2c8e
                ),
                (
                    0x1b6b_9743_5262_d9dd_081e_682f_8af2_12ac,
                    0x7e1c_31ce_b532_190b
                ),
                (
                    0x7283_4375_4ed9_2168_283a_811f_12b9_9d59,
                    0x8768_c9a8_db0a_90ba
                ),
            ]
        )
    );
    assert_eq!(
        ids.map(|(_, current)| current),
        [
            (
                0x1aac_1eb6_d398_5317_5f34_044b_4c87_e7df,
                0x2e28_94de_1410_2db0
            ),
            (
                0x4a43_5bb4_e0fe_0d41_9d06_7ea4_6bb8_1261,
                0x8e5a_b9b8_7b66_040c
            ),
            (
                0x055a_54ca_9c21_8892_6c2d_c2bb_611f_c30c,
                0x724a_c428_54b4_a9b4
            ),
        ]
    );
}
