// SPDX-License-Identifier: MPL-2.0
use super::{arcade::blank_regions, common::INSTANCE};
use top_state::{Stateful, file::Directory};
use top_systems::{
    Play, RunOutcome, Time,
    arcade::{Arcade, ArcadeExt, REGISTRY as CABINETS},
    cps_changer::{
        CpsChanger, CpsChangerExt, FRAME_TICKS, MACHINE_TAG, Machine, Output, Pad, REGISTRY,
    },
};

#[test]
fn changer_identity_pad_and_cross_family_state_rejection() {
    let game = REGISTRY.game("sfzch").unwrap();
    assert_eq!(game.driver.epoch, 2);
    let regions = blank_regions(game.set);
    let boot = || CpsChanger::from_game(game, &regions, INSTANCE).unwrap();
    let mut system = boot();
    assert_eq!(
        u128::from_be_bytes(system.changer_fingerprint()),
        0x0049_4f19_a7ad_8a66_fc9a_8a9b_4de4_c6f3
    );
    let pads = [
        Pad {
            actions: 16,
            select: true,
            ..Pad::IDLE
        },
        Pad {
            actions: 32,
            start: true,
            ..Pad::IDLE
        },
    ];
    system.changer_set_inputs(pads).unwrap();
    let mut recovery = system.slot();
    let at = Time::arcade(239 * 1024 + 513);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let mut scratch = system.state_scratch();
    let (size, count) = system.changer_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .changer_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut restored = boot();
    restored
        .changer_load_file(&file[..len], &mut scratch, &mut Directory::new(count))
        .unwrap();
    assert_eq!(restored.machine().pads(), pads);
    let end = Time::arcade(FRAME_TICKS);
    let finish = |s: &mut top_systems::System<CpsChanger>| {
        let mut slot = s.slot();
        let mut audio = Vec::new();
        let mut frame = None;
        let result =
            s.run_changer_with_output(&mut Play, end, &mut slot, |tick, event| match event {
                Output::Sample(sample) => audio.push((tick, sample)),
                Output::Frame(pixels) => frame = Some((tick, pixels.to_vec())),
            });
        assert_eq!(result, RunOutcome::Reached(end));
        let (tick, pixels) = frame.unwrap();
        assert_eq!((tick, pixels.len()), (FRAME_TICKS - 1, 384 * 224));
        assert!(!audio.is_empty());
        let mut bytes = vec![0; s.changer_positional_len()];
        s.changer_encode(&mut bytes, &mut s.state_scratch())
            .unwrap();
        (audio, pixels, bytes)
    };
    assert_eq!(finish(&mut system), finish(&mut restored));
    let cabinet = CABINETS.game("ffight").unwrap();
    assert!(CpsChanger::from_game(cabinet, &regions, INSTANCE).is_err());
    assert!(Arcade::from_game(game, &regions, &[], None, INSTANCE).is_err());
    let mut arcade = Arcade::from_game(
        cabinet,
        &blank_regions(cabinet.set),
        &[255; 3],
        None,
        INSTANCE,
    )
    .unwrap();
    let mut other = arcade.state_scratch();
    assert!(
        arcade
            .arcade_load_file(&file[..len], &mut other, &mut Directory::new(count + 1))
            .is_err()
    );
    assert_eq!(arcade.cut(), Time::arcade(0));
    let (size, count) = arcade.arcade_file_requirements(&mut other).unwrap();
    let mut cabinet_file = vec![0; size];
    let len = arcade
        .arcade_save_file(&mut cabinet_file, &mut other, &[])
        .unwrap();
    assert!(
        system
            .changer_load_file(
                &cabinet_file[..len],
                &mut scratch,
                &mut Directory::new(count)
            )
            .is_err()
    );
    assert_eq!(system.cut(), end);
}

#[test]
fn separate_registries_and_home_table() {
    assert_eq!(REGISTRY.games.len(), 1);
    assert!(CABINETS.game("sfzch").is_none());
    for name in ["ffight", "sf2", "sf2ee", "sf2ue", "sf2ce"] {
        assert!(CABINETS.game(name).is_some());
        assert!(REGISTRY.game(name).is_none());
    }
    assert_eq!(
        (MACHINE_TAG, Machine::CHUNK, Machine::VERSION),
        (*b"CPSC", *b"CPSC", 1)
    );
    assert_eq!(
        Machine::resource_table().fingerprint(),
        0xa0cb_9b4d_502b_3373
    );
}
