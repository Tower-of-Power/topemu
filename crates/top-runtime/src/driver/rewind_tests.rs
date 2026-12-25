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
use std::cell::Cell;
use top_cheats::{Patch, Patches, Support};
use top_host_api::WorkspaceCommand;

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

fn driver(clock: &dyn Clock, playback: PlaybackConfig) -> Driver<'_> {
    driver_of(clock, playback, game_boy)
}

fn driver_of<S: RuntimeSession + 'static>(
    clock: &dyn Clock,
    playback: PlaybackConfig,
    create: fn() -> S,
) -> Driver<'_> {
    let (_commands, inbox) = mpsc::channel();
    let (outbox, _events) = crate::events::channel();
    let (video, _frames) = crate::video::frames();
    let (driver, _) = setup(
        clock,
        Ok(None),
        |_| Ok(create()),
        Endpoints {
            input: None,
            inbox,
            outbox,
            video,
            status: Arc::default(),
            playback,
            meganet_server: None,
            achievement_hook: None,
            content: Vec::new(),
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
    let edit = WorkspaceCommand::Write(top_session::gb::GB_WRAM, 0x10, vec![5]);
    driver.command(Command::Workspace(edit)).unwrap();
    assert_eq!(driver.status.rewind_fields, 0);
    assert_rewinds(&mut driver);
}

#[test]
fn a_cheat_set_does_not_turn_rewind_on() {
    let clock = VirtualClock::default();
    let playback = PlaybackConfig {
        rewind_enabled: Some(false),
        ..PlaybackConfig::default()
    };
    let mut driver = driver(&clock, playback);
    set_cheats(&mut driver, Patches::default());
    run_fields(&mut driver);
    assert_eq!(driver.status.rewind_fields, 0);
}

#[test]
fn rewind_memory_applies_while_the_game_runs() {
    let clock = VirtualClock::default();
    let wide = PlaybackConfig::default();
    let mut driver = driver(&clock, wide);
    run_fields(&mut driver);
    assert_eq!(driver.status.rewind_state, RewindState::On);

    // No room for one second: rewind stops and frees its memory.
    let narrow = PlaybackConfig {
        rewind_bytes: 1,
        ..wide
    };
    driver.command(Command::SetPlayback(narrow)).unwrap();
    run_fields(&mut driver);
    assert_eq!(driver.status.rewind_state, RewindState::StoppedForMemory);
    assert_eq!(driver.status.rewind_storage, (0, 0));
    assert_eq!(driver.status.rewind_fields, 0);

    // It does not start again by itself, also not at a load.
    let label = "slot".into();
    let Reply::State(slot) = driver.command(Command::Save { label }).unwrap() else {
        panic!("a save did not return bytes")
    };
    driver.command(Command::Load(slot)).unwrap();
    run_fields(&mut driver);
    assert_eq!(driver.status.rewind_state, RewindState::StoppedForMemory);

    driver.command(Command::SetPlayback(wide)).unwrap();
    assert_eq!(driver.status.rewind_state, RewindState::On);
    assert_rewinds(&mut driver);
}

/// This session keeps its cuts inside its own run.
#[test]
fn an_atari_5200_without_room_for_one_second_stops_rewind() {
    use top_core::a5200::{Config, FirmwareRole};
    use top_session::A5200Seed;

    let clock = VirtualClock::default();
    let wide = PlaybackConfig::default();
    let mut driver = driver_of(&clock, wide, || {
        let mut image = [0; 4096];
        // SEI; INC $80; JMP to the INC.
        image[..6].copy_from_slice(&[0x78, 0xe6, 0x80, 0x4c, 0x01, 0xb0]);
        let mut bios = [0; 2048];
        bios[0x7fa..].copy_from_slice(&[0, 0xb0, 0, 0xb0, 0, 0xb0]);
        crate::launch::a5200::boot_session(
            &image,
            None,
            Config::default(),
            FirmwareRole::Testboot,
            Some(&bios),
            A5200Seed::Default,
            std::num::NonZeroU64::MIN,
        )
        .unwrap()
    });
    run_fields(&mut driver);
    run_fields(&mut driver);
    let (cuts, bytes) = driver.status.rewind_storage;
    assert!(cuts > 4);

    // Room for some cuts, but not for a second.
    let narrow = PlaybackConfig {
        rewind_bytes: bytes - 1,
        ..wide
    };
    driver.command(Command::SetPlayback(narrow)).unwrap();
    assert!(driver.status.rewind_storage.0 > 1);
    for _ in 0..4 {
        run_fields(&mut driver);
    }
    assert_eq!(driver.status.rewind_state, RewindState::StoppedForMemory);
    assert_eq!(driver.status.rewind_storage, (0, 0));
}

/// A clock on which everything between two looks takes five milliseconds.
#[derive(Default)]
struct SlowClock(Cell<Duration>);

impl Clock for SlowClock {
    fn now(&self) -> Duration {
        self.0.set(self.0.get() + Duration::from_millis(5));
        self.0.get()
    }

    fn wait_until(&self, deadline: Duration) {
        self.0.set(self.0.get().max(deadline));
    }
}

#[test]
fn slow_captures_are_spaced_until_a_setting_changes() {
    let clock = SlowClock::default();
    let wide = PlaybackConfig::default();
    // A Mega Drive that runs BRA.S to itself.
    let mut driver = driver_of(&clock, wide, || crate::tests::native_running(&[0x60, 0xfe]));
    for _ in 0..60 {
        run_fields(&mut driver);
    }
    assert_eq!(driver.status.rewind_state, RewindState::On);
    assert_eq!(driver.status.rewind_spacing, 2);
    let cuts = driver.status.rewind_storage.0;
    run_fields(&mut driver);
    assert_eq!(driver.status.rewind_storage.0, cuts + 2);

    let shorter = PlaybackConfig {
        rewind_seconds: 5,
        ..wide
    };
    driver.command(Command::SetPlayback(shorter)).unwrap();
    assert_eq!(driver.status.rewind_spacing, 1);
}

/// The captures inside its own run cannot be spaced, so the seconds must not be
/// counted as if they were.
#[test]
fn a_game_boy_keeps_every_field_however_slow_the_clock() {
    let clock = SlowClock::default();
    let mut driver = driver(&clock, PlaybackConfig::default());
    for _ in 0..61 {
        run_fields(&mut driver);
    }
    assert_eq!(driver.status.rewind_state, RewindState::On);
    assert_eq!(driver.status.rewind_spacing, 1);
    assert_eq!(driver.status.rewind_storage.0, 245);
}

/// The old cuts of a history that is short of memory are four fields apart.
/// The picture then moves less often, and not faster.
#[test]
fn a_held_rewind_keeps_its_speed_over_joined_cuts() {
    let clock = VirtualClock::default();
    let wide = PlaybackConfig::default();
    let mut driver = driver(&clock, wide);
    for _ in 0..200 {
        driver.command(Command::RunField).unwrap();
        // The worker joins the records in its own time.
        std::thread::sleep(Duration::from_millis(1));
    }
    let fields = driver.status.rewind_fields;
    let narrow = PlaybackConfig {
        rewind_bytes: driver.status.rewind_storage.1 - 1,
        ..wide
    };
    driver.command(Command::SetPlayback(narrow)).unwrap();
    assert_eq!(driver.status.rewind_fields, fields, "a shorter history");

    // Nobody reads the events.
    driver.io.outbox.closer().close();
    driver.command(Command::RewindHold(true)).unwrap();
    let mut steps = Vec::new();
    while driver.status.rewind_fields != 0 {
        let now = clock.now();
        let before = driver.status.rewind_fields;
        driver.rewind_tick(now);
        assert!(driver.status.rewinding, "stopped {before} fields back");
        let step = before - driver.status.rewind_fields;
        let due = driver.status.deadline.unwrap();
        assert_eq!(
            due.checked_sub(now).unwrap(),
            driver.field_period * u32::try_from(step).unwrap()
        );
        clock.wait_until(due);
        steps.push(step);
    }
    assert!(steps[..120].iter().all(|&step| step == 1));
    assert!(steps.contains(&4), "no joined cut");
}
