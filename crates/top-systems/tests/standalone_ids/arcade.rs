// SPDX-License-Identifier: MPL-2.0
use super::common::INSTANCE;
use top_state::{Stateful, file::Directory, xxh64};
use top_systems::{
    Play, RunOutcome, Time,
    arcade::{
        Arcade, ArcadeExt, ArcadeMachine, BoardId, MACHINE_TAG, REGISTRY, assemble_regions,
        test_board,
    },
};

#[test]
fn arcade_tables_identities_and_files() {
    let layout = REGISTRY
        .resolve(REGISTRY.game("test_board").unwrap().set)
        .unwrap();
    let regions = assemble_regions(&layout, &[][..]).unwrap();
    let boot = || Arcade::power_on(BoardId::TestBoard, &regions, 0, None, INSTANCE).unwrap();
    assert_eq!(MACHINE_TAG, *b"ARCD");
    assert_eq!(
        (ArcadeMachine::CHUNK, ArcadeMachine::VERSION),
        (*b"ARC0", 1)
    );
    assert_eq!(test_board::EPOCH, 1);
    let mut system = boot();
    let mut recovery = system.slot();
    let at = Time::arcade(843);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut restored = boot();
    restored
        .arcade_load_file(&file[..length], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.cut(), at);
    assert_eq!(
        (
            ArcadeMachine::resource_table().fingerprint(),
            u128::from_be_bytes(system.arcade_fingerprint()),
            xxh64(0, &file[..length])
        ),
        (
            0x0e3e_aaf9_949c_945e,
            0x4d78_4584_b621_a880_1962_16c3_3592_d684,
            0xbdbb_aa35_6591_c8f7
        )
    );
}
