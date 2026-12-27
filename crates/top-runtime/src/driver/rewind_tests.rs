// SPDX-License-Identifier: MPL-2.0
//! Rewind stays on after the calls that drop a session's history.
use super::*;
use crate::{
    launch::gb::{
        BootSource, DEFAULT_CUSTOM_PALETTE, FIXED_CLOCK, GbDesktop, GbLaunchParams, GbPresentation,
        GbProfile, inspect_cartridge, tests::synthetic_rom,
    },
    tests::VirtualClock,
};
use std::cell::Cell;
use top_cheats::{Patch, Patches, Support};
use top_host_api::{StateContext, StateSink, StateSource, Time, WorkspaceCommand};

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
    };
    GbDesktop::open(params, rom, None, FIXED_CLOCK).unwrap()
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
fn n64_rewind_stops_at_a_controller_pak_change_while_paused() {
    use top_session::n64::{N64_NO_PAK, N64_NOTHING, N64_PORT_KEYS, card_medium};

    let clock = VirtualClock::default();
    let mut driver = driver_of(
        &clock,
        PlaybackConfig::default(),
        crate::launch::n64::tests::game,
    );
    assert_eq!(driver.status.rewind_state, RewindState::OffByDefault);
    driver
        .command(Command::SetPlayback(PlaybackConfig {
            rewind_enabled: Some(true),
            ..PlaybackConfig::default()
        }))
        .unwrap();
    let option = |value: &str| {
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: N64_PORT_KEYS[0].into(),
                value: value.into(),
            },
        })
    };
    for remove in [
        option("controller"),
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Attach {
                path: card_medium(0).at,
                device: N64_NO_PAK,
            },
        }),
        Command::SetPortDevice {
            port: 0,
            device: N64_NOTHING,
        },
    ] {
        driver.command(option("controller-pak")).unwrap();
        driver.command(Command::RunField).unwrap();
        assert!(driver.status.paused);
        assert_eq!(driver.status.rewind_fields, 1);
        driver.command(Command::RewindHold(true)).unwrap();
        // Selecting the same device leaves the hold and history alone.
        driver.command(option("controller-pak")).unwrap();
        assert!(driver.status.rewinding);
        assert_eq!(driver.status.rewind_fields, 1);
        driver.command(remove).unwrap();
        assert!(!driver.status.rewinding);
        assert_eq!(driver.status.rewind_state, RewindState::On);
        assert_eq!(driver.status.rewind_fields, 0);
        // Only the opening cut with the new devices survives.
        assert_eq!(driver.status.rewind_storage.0, 1);
    }
    driver.command(Command::RunField).unwrap();
    driver.command(Command::Rewind { fields: 1 }).unwrap();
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

fn atari_5200() -> top_session::A5200Session {
    use top_core::a5200::{Config, FirmwareRole};
    use top_session::A5200Seed;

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
}

#[test]
fn an_atari_5200_without_room_for_one_second_stops_rewind() {
    let clock = VirtualClock::default();
    let wide = PlaybackConfig::default();
    let mut driver = driver_of(&clock, wide, atari_5200);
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

#[test]
fn a_game_boy_with_slow_captures_keeps_every_second_field() {
    let clock = SlowClock::default();
    let mut driver = driver(&clock, PlaybackConfig::default());
    for _ in 0..61 {
        run_fields(&mut driver);
    }
    assert_eq!(driver.status.rewind_state, RewindState::On);
    assert_eq!(driver.status.rewind_spacing, 2);
    // The cut at the start, 240 fields and every second one of four.
    assert_eq!(driver.status.rewind_storage.0, 243);
}

struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn cut_and_state(driver: &mut Driver<'_>) -> (Time, u64) {
    let state = match driver.session.mld() {
        Some(mld) => mld.checkpoint().unwrap().state,
        None => driver.session.state_hash().unwrap(),
    };
    (driver.session.cut(), state)
}

/// A history that keeps every field leads back to the states of a run without
/// one.
fn assert_leads_back<S: RuntimeSession + 'static>(create: fn() -> S) {
    let clock = VirtualClock::default();
    let on = PlaybackConfig::default();
    let off = PlaybackConfig {
        rewind_enabled: Some(false),
        ..on
    };
    let mut plain = driver_of(&clock, off, create);
    let mut driver = driver_of(&clock, on, create);
    let mut seen = vec![cut_and_state(&mut plain)];
    for field in 1..=8 {
        plain.command(Command::RunField).unwrap();
        let want = cut_and_state(&mut plain);
        driver.command(Command::RunField).unwrap();
        assert_eq!(cut_and_state(&mut driver), want);
        seen.push(want);
        assert_eq!(driver.status.rewind_fields, field);
    }
    for (fields, landing) in [(3, 5), (1, 4), (4, 0)] {
        driver.command(Command::Rewind { fields }).unwrap();
        assert_eq!(cut_and_state(&mut driver), seen[landing]);
    }
    for want in &seen[1..] {
        driver.command(Command::RunField).unwrap();
        assert_eq!(cut_and_state(&mut driver), *want);
    }

    // One field played after going back, and one step back from it.
    driver.command(Command::Rewind { fields: 3 }).unwrap();
    driver.command(Command::RunField).unwrap();
    driver.command(Command::Rewind { fields: 1 }).unwrap();
    assert_eq!(cut_and_state(&mut driver), seen[5]);

    // The same after a load in the middle of the history.
    driver.command(Command::RunField).unwrap();
    let mut saved = Bytes(Vec::new());
    let core = driver.session.core();
    core.save_state(StateContext::File, &mut saved).unwrap();
    run_fields(&mut driver);
    // The slot of a player is refused for the Mega LD, so load without one.
    let source = StateSource::Bytes(&saved.0);
    let core = driver.session.core();
    core.load_state(StateContext::File, source).unwrap();
    driver.after_load();
    assert_eq!(cut_and_state(&mut driver), seen[6]);
    assert_eq!(driver.status.rewind_fields, 0);
    driver.command(Command::RunField).unwrap();
    driver.command(Command::Rewind { fields: 1 }).unwrap();
    assert_eq!(cut_and_state(&mut driver), seen[6]);
}

/// Slow captures are spaced to every second field, to every fourth, and then
/// stop. No field between two kept ones enters the history.
fn assert_gives_way<S: RuntimeSession + 'static>(create: fn() -> S) {
    let clock = SlowClock::default();
    let mut driver = driver_of(&clock, PlaybackConfig::default(), create);
    for (every, then) in [(1, 2), (2, 4), (4, 0)] {
        assert_eq!(driver.status.rewind_spacing, every);
        let mut kept = Vec::new();
        for field in 1..=2 * every {
            let before = driver.status.rewind_storage.0;
            driver.command(Command::RunField).unwrap();
            let new = driver.status.rewind_storage.0 - before;
            assert_eq!(new, usize::from(field % every == 0), "{field} of {every}");
            if new == 1 {
                kept.push(cut_and_state(&mut driver));
            }
        }
        driver.command(Command::Rewind { fields: 1 }).unwrap();
        assert_eq!(cut_and_state(&mut driver), kept[0]);

        driver.rewind_guard.nearly_slow();
        for _ in 0..every {
            driver.command(Command::RunField).unwrap();
        }
        assert_eq!(driver.status.rewind_spacing, then);
    }
    assert_eq!(driver.status.rewind_state, RewindState::StoppedForTime);
    driver.command(Command::RunField).unwrap();
    assert_eq!(driver.status.rewind_storage, (0, 0));
}

// These three once kept the cut of each field inside their own run, each at
// another place: around the run, after it, and in the code that a debugger run
// shares.
#[test]
fn a_mega_ld_history_leads_back_and_gives_way() {
    assert_leads_back(crate::mld::tests::playing);
    assert_gives_way(crate::mld::tests::playing);
}

#[test]
fn an_atari_5200_history_leads_back_and_gives_way() {
    assert_leads_back(atari_5200);
    assert_gives_way(atari_5200);
}

#[test]
fn a_game_boy_history_leads_back_and_gives_way() {
    assert_leads_back(game_boy);
    assert_gives_way(game_boy);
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
