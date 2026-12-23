// SPDX-License-Identifier: MPL-2.0
//! Rewind stays on after the calls that drop a session's history.
use super::*;
use crate::{
    launch::gb::{
        BootSource, DEFAULT_CUSTOM_PALETTE, GbDesktop, GbLaunchParams, GbPresentation, GbProfile,
        inspect_cartridge, tests::synthetic_rom,
    },
    tests::VirtualClock,
};
use top_cheats::{Patch, Patches, Support};
use top_host_api::{AddressSpace, WorkspaceCommand};

fn game_boy() -> GbDesktop {
    let rom = synthetic_rom("REWINDTEST", 0x80, false, 0x03, 0x02);
    let summary = inspect_cartridge(&rom, Some("gbc"), true).unwrap();
    let params = GbLaunchParams {
        profile: GbProfile::DEFAULT_CGB,
        seed: top_core::gb::GbConfig::cgb_handover().seed,
        boot: BootSource::DeterministicHandover,
        board: summary.board_profile(),
        presentation: GbPresentation::default(),
        custom_palette: DEFAULT_CUSTOM_PALETTE,
        palette_auto: true,
        run_ahead: 0,
        use_host_rtc_epoch: false,
    };
    GbDesktop::open(params, rom, None, None).unwrap()
}

fn driver(clock: &VirtualClock, playback: PlaybackConfig) -> Driver<'_> {
    let (_commands, inbox) = mpsc::channel();
    let (outbox, _events) = crate::events::channel();
    let (video, _frames) = crate::video::frames();
    let (driver, _) = setup(
        clock,
        Ok(None),
        |_| Ok(game_boy()),
        Endpoints {
            input: None,
            inbox,
            outbox,
            video,
            status: Arc::default(),
            playback,
            meganet_server: None,
            achievement_hook: None,
        },
        Box::<crate::NullAudioDevice>::default(),
        AudioConfig::default(),
    )
    .unwrap();
    driver
}

fn run_fields(driver: &mut Driver<'_>) {
    for _ in 0..4 {
        driver.command(Command::RunField).unwrap();
    }
}

/// Run some fields and go back over two of them.
fn assert_rewinds(driver: &mut Driver<'_>) {
    run_fields(driver);
    let fields = driver.status.rewind_fields;
    assert!(fields >= 3, "only {fields} fields to go back");
    let cut = driver.session.cut();
    driver.command(Command::Rewind { fields: 2 }).unwrap();
    assert!(driver.session.cut().edge < cut.edge);
}

fn set_cheats(driver: &mut Driver<'_>, patches: Patches) {
    assert!(matches!(
        driver.command(Command::SetCheats(patches)).unwrap(),
        Reply::Cheats(Support::FULL)
    ));
}

#[test]
fn a_game_boy_rewinds_after_a_cheat_set_and_after_a_load() {
    let ram = Patches::from_patches([Patch::RamByte {
        address: 0xc000,
        value: 5,
    }]);
    // The host sends a set at every start, with no cheat on in most games.
    for patches in [Patches::default(), ram] {
        let clock = VirtualClock::default();
        let mut driver = driver(&clock, PlaybackConfig::default());
        set_cheats(&mut driver, patches);
        assert_rewinds(&mut driver);

        let label = "slot".into();
        let Reply::State(slot) = driver.command(Command::Save { label }).unwrap() else {
            panic!("a save did not return bytes")
        };
        run_fields(&mut driver);
        driver.command(Command::Load(slot)).unwrap();
        assert_eq!(driver.status.rewind_fields, 0);
        assert_rewinds(&mut driver);
    }
}

#[test]
fn a_game_boy_rewinds_after_a_debugger_edit() {
    let clock = VirtualClock::default();
    let mut driver = driver(&clock, PlaybackConfig::default());
    run_fields(&mut driver);
    // The console's work RAM.
    let edit = WorkspaceCommand::Write(AddressSpace(4), 0x10, vec![5]);
    driver.command(Command::Workspace(edit)).unwrap();
    assert_eq!(driver.status.rewind_fields, 0);
    assert_rewinds(&mut driver);
}

#[test]
fn a_cheat_set_does_not_turn_rewind_on() {
    let clock = VirtualClock::default();
    let playback = PlaybackConfig {
        rewind_enabled: false,
        ..PlaybackConfig::default()
    };
    let mut driver = driver(&clock, playback);
    set_cheats(&mut driver, Patches::default());
    run_fields(&mut driver);
    assert_eq!(driver.status.rewind_fields, 0);
}
