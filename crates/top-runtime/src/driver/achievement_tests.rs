// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{
    AchievementHook, AudioConfig, Command, CommandError, PlaybackConfig, Reply,
    config::{Config, ConfigFile, RetroAchievementsConfig},
    tests::{Scratch, VirtualClock, mars},
};
use std::num::{NonZeroU8, NonZeroU64};
use top_host_api::{
    AchievementConsole, AchievementMemory, CoreSession, DebugError, FrameOutputs, HostEvent,
    HostEventKind, ResetKind, RunControl, RunOutcome, StateError, StopReason, Time,
};
use top_session::{DebugSession, EffectJournal, GuardError};

#[derive(Default)]
struct HookState {
    confirmed_frames: usize,
    hosted_confirmed_frames: usize,
    last_console: Option<AchievementConsole>,
    probe_addr: u32,
    last_byte: Option<u8>,
    last_hosted_region_byte: Option<u8>,
    last_hosted_system_byte: Option<u8>,
    idle_calls: usize,
    reset_calls: usize,
    media_changes: Vec<u32>,
    pause_result: Option<u32>,
    pause_queries: usize,
    hardcore: bool,
    progress_saved: usize,
    progress_payload: Option<Vec<u8>>,
    progress_loaded: Vec<Vec<u8>>,
}

struct FakeHook(Arc<Mutex<HookState>>);

impl AchievementHook for FakeHook {
    fn on_confirmed_frame(&mut self, memory: &dyn AchievementMemory) {
        let mut state = self.0.lock().unwrap();
        state.confirmed_frames += 1;
        state.last_console = memory.achievement_console();
        state.last_byte = memory.read_achievement_byte(state.probe_addr);
    }

    fn on_hosted_confirmed_frame(&mut self, memory: &top_libretro_host::HostedMemoryView<'_>) {
        let mut state = self.0.lock().unwrap();
        state.hosted_confirmed_frames += 1;
        state.last_hosted_region_byte = memory
            .regions
            .first()
            .and_then(|region| region.data.first().copied());
        state.last_hosted_system_byte = memory.system_ram.first().copied();
    }

    fn on_idle(&mut self) {
        self.0.lock().unwrap().idle_calls += 1;
    }

    fn on_reset(&mut self) {
        self.0.lock().unwrap().reset_calls += 1;
    }

    fn on_media_changed(&mut self, disc_index: u32) {
        self.0.lock().unwrap().media_changes.push(disc_index);
    }

    fn can_pause(&mut self) -> Result<(), u32> {
        let mut state = self.0.lock().unwrap();
        state.pause_queries += 1;
        state.pause_result.map_or(Ok(()), Err)
    }

    fn is_hardcore(&self) -> bool {
        self.0.lock().unwrap().hardcore
    }

    fn serialize_progress(&mut self) -> Option<Vec<u8>> {
        let mut state = self.0.lock().unwrap();
        state.progress_saved += 1;
        state.progress_payload.clone()
    }

    fn deserialize_progress(&mut self, bytes: &[u8]) {
        self.0.lock().unwrap().progress_loaded.push(bytes.to_vec());
    }
}

struct RunAheadNative {
    native: DebugSession,
    depth: NonZeroU8,
}

impl RuntimeSession for RunAheadNative {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.native
    }

    fn achievement_memory(&self) -> Option<&dyn AchievementMemory> {
        Some(&self.native)
    }

    fn presenter_session(&mut self) -> Option<&mut DebugSession> {
        Some(&mut self.native)
    }

    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut EffectJournal,
        index: u64,
        control: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.native
            .run_native_field(Some(self.depth), journal, index, control, out)
    }

    fn cut(&self) -> Time {
        self.native.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.native.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.native.slot_ready()
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.native.save_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.native
            .load_slot(bytes)
            .map(|_| ())
            .map_err(GuardError::Load)
    }
}

struct MediaFixture {
    core: top_test_pattern::TestPatternSession,
    stop_mid_field: bool,
}

impl AchievementMemory for MediaFixture {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::MasterSystem)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        if address != 0 || out.is_empty() {
            return 0;
        }
        out[0] = 0x5a;
        1
    }
}

impl RuntimeSession for MediaFixture {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.core
    }

    fn achievement_memory(&self) -> Option<&dyn AchievementMemory> {
        Some(self)
    }

    fn run_field<'frame>(
        &'frame mut self,
        _journal: &mut EffectJournal,
        _index: u64,
        _control: RunControl,
        _out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        if self.stop_mid_field {
            RunOutcome::Stopped(StopReason {
                cut: Time::md(0),
                stops: Vec::new(),
                device_errors: Vec::new(),
                step_pending: false,
                field_target: Time::md(0),
                field_finalized: false,
            })
        } else {
            RunOutcome::FrameDone
        }
    }

    fn cut(&self) -> Time {
        Time::md(0)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::MIN
    }
}

fn driver_with<S: RuntimeSession + 'static>(
    clock: &VirtualClock,
    session: S,
    state: Arc<Mutex<HookState>>,
) -> Driver<'_> {
    let (_commands, inbox) = mpsc::channel();
    let (outbox, _events) = crate::events::channel();
    let (video, _frames) = crate::video::frames();
    let (driver, _pause) = setup(
        clock,
        Ok(None),
        |_| Ok(session),
        Endpoints {
            input: None,
            inbox,
            outbox,
            video,
            status: Arc::default(),
            playback: PlaybackConfig::default(),
            meganet_server: None,
            achievement_hook: Some(Box::new(FakeHook(state))),
            content: Vec::new(),
        },
        Box::<crate::NullAudioDevice>::default(),
        AudioConfig::default(),
    )
    .unwrap();
    driver
}

#[test]
fn confirmed_frame_ticks_once_with_run_ahead_and_skips_mid_field_stop() {
    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState::default()));
    let mut driver = driver_with(
        &clock,
        RunAheadNative {
            native: crate::tests::native(None),
            depth: NonZeroU8::new(2).unwrap(),
        },
        Arc::clone(&state),
    );
    driver.command(Command::RunField).unwrap();
    {
        let hook = state.lock().unwrap();
        assert_eq!(hook.confirmed_frames, 1);
        assert_eq!(hook.last_console, Some(AchievementConsole::MegaDrive));
        assert!(hook.last_byte.is_some());
    }
    driver.command(Command::RunField).unwrap();
    assert_eq!(state.lock().unwrap().confirmed_frames, 2);

    let mid_state = Arc::new(Mutex::new(HookState::default()));
    let mut mid_driver = driver_with(
        &clock,
        MediaFixture {
            core: top_test_pattern::TestPatternSession::new(),
            stop_mid_field: true,
        },
        Arc::clone(&mid_state),
    );
    mid_driver.run(false);
    assert_eq!(mid_state.lock().unwrap().confirmed_frames, 0);
}

#[test]
fn idle_reset_and_media_changed_callbacks_fire_deterministically() {
    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState::default()));
    let mut driver = driver_with(
        &clock,
        MediaFixture {
            core: top_test_pattern::TestPatternSession::new(),
            stop_mid_field: false,
        },
        Arc::clone(&state),
    );
    // First paused poll arms the deadline without firing immediately.
    assert_eq!(
        driver.poll_achievements_idle(clock.now()),
        Some(ACHIEVEMENT_IDLE_INTERVAL)
    );
    assert_eq!(state.lock().unwrap().idle_calls, 0);

    clock.advance(ACHIEVEMENT_IDLE_INTERVAL);
    assert!(driver.poll_achievements_idle(clock.now()).is_some());
    assert_eq!(state.lock().unwrap().idle_calls, 1);

    // While running, idle polling stays disabled.
    driver.command(Command::Resume).unwrap();
    assert_eq!(driver.poll_achievements_idle(clock.now()), None);
    clock.advance(ACHIEVEMENT_IDLE_INTERVAL * 2);
    assert_eq!(driver.poll_achievements_idle(clock.now()), None);
    assert_eq!(state.lock().unwrap().idle_calls, 1);

    driver
        .command(Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        }))
        .unwrap();
    driver
        .command(Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::DiscIndex(2),
        }))
        .unwrap();
    driver.run(false);
    let hook = state.lock().unwrap();
    assert_eq!(hook.reset_calls, 1);
    assert_eq!(hook.media_changes, [2]);
    assert_eq!(hook.confirmed_frames, 1);
    assert_eq!(hook.last_console, Some(AchievementConsole::MasterSystem));
    assert_eq!(hook.last_byte, Some(0x5a));
}

struct HostedFixture {
    core: top_test_pattern::TestPatternSession,
    region_data: [u8; 4],
    system_ram: [u8; 4],
    stop_mid_field: bool,
}

impl RuntimeSession for HostedFixture {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.core
    }

    fn hosted_achievement_memory(&mut self) -> Option<top_libretro_host::HostedMemoryView<'_>> {
        Some(top_libretro_host::HostedMemoryView {
            regions: vec![top_libretro_host::MemoryRegionView {
                flags: 1 << 2,
                offset: 0,
                start: 0x00ff_0000,
                select: 0,
                disconnect: 0,
                len: self.region_data.len(),
                data: &self.region_data,
                addrspace: "WRAM",
            }],
            system_ram: &self.system_ram,
            save_ram: &[],
        })
    }

    fn run_field<'frame>(
        &'frame mut self,
        _journal: &mut EffectJournal,
        _index: u64,
        _control: RunControl,
        _out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        if self.stop_mid_field {
            RunOutcome::Stopped(StopReason {
                cut: Time::md(0),
                stops: Vec::new(),
                device_errors: Vec::new(),
                step_pending: false,
                field_target: Time::md(0),
                field_finalized: false,
            })
        } else {
            RunOutcome::FrameDone
        }
    }

    fn cut(&self) -> Time {
        Time::md(0)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::MIN
    }
}

#[test]
fn hosted_confirmed_frame_fires_once_and_skips_mid_field_stop() {
    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState::default()));
    let mut driver = driver_with(
        &clock,
        HostedFixture {
            core: top_test_pattern::TestPatternSession::new(),
            region_data: [0x3c, 0x4d, 0x5e, 0x6f],
            system_ram: [0x91, 0x92, 0x93, 0x94],
            stop_mid_field: false,
        },
        Arc::clone(&state),
    );
    driver.command(Command::Resume).unwrap();
    driver.run(false);
    {
        let hook = state.lock().unwrap();
        assert_eq!(hook.confirmed_frames, 0);
        assert_eq!(hook.hosted_confirmed_frames, 1);
        assert_eq!(hook.last_hosted_region_byte, Some(0x3c));
        assert_eq!(hook.last_hosted_system_byte, Some(0x91));
    }

    let mid_state = Arc::new(Mutex::new(HookState::default()));
    let mut mid_driver = driver_with(
        &clock,
        HostedFixture {
            core: top_test_pattern::TestPatternSession::new(),
            region_data: [0xaa; 4],
            system_ram: [0xbb; 4],
            stop_mid_field: true,
        },
        Arc::clone(&mid_state),
    );
    mid_driver.command(Command::Resume).unwrap();
    mid_driver.run(false);
    assert_eq!(mid_state.lock().unwrap().hosted_confirmed_frames, 0);
}

#[test]
fn hardcore_enforces_pause_rate_limit_run_field_load_and_rewind_while_allowing_save() {
    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState {
        pause_result: Some(42),
        hardcore: false,
        progress_payload: Some(vec![1, 2, 3, 4]),
        ..HookState::default()
    }));
    let mut driver = driver_with(&clock, crate::tests::native(None), Arc::clone(&state));
    driver.command(Command::RunField).unwrap();
    let Reply::State(saved_before) = driver
        .command(Command::Save {
            label: "before".into(),
        })
        .unwrap()
    else {
        panic!("expected saved bytes");
    };
    state.lock().unwrap().hardcore = true;
    driver.command(Command::SetIntegrityMode(true)).unwrap();
    driver.debug_status();
    assert!(driver.status.integrity);

    // Save remains allowed under integrity mode and carries no authority.
    let Reply::State(saved_during) = driver
        .command(Command::Save {
            label: "hardcore".into(),
        })
        .unwrap()
    else {
        panic!("save must remain allowed under integrity mode");
    };
    assert!(!saved_during.is_empty());

    // Load, undo load, rewind, step, and single-frame advance are refused.
    assert!(matches!(
        driver.command(Command::Load(saved_before)),
        Err(CommandError::Load(GuardError::Load(StateError::Refused)))
    ));
    assert!(matches!(
        driver.command(Command::UndoLoad),
        Err(CommandError::State(StateError::Refused))
    ));
    assert!(matches!(
        driver.command(Command::RewindHold(true)),
        Err(CommandError::State(StateError::Refused))
    ));
    assert!(matches!(
        driver.command(Command::Rewind { fields: 1 }),
        Err(CommandError::State(StateError::Refused))
    ));
    assert!(matches!(
        driver.command(Command::RunField),
        Err(CommandError::Debug(DebugError::Refused))
    ));
    assert!(matches!(
        driver.command(Command::Step(top_host_api::StepUnit::Instruction {
            master: top_session::M68K,
        })),
        Err(CommandError::Debug(DebugError::Refused))
    ));

    // Pause rate-limit refuses pause without dropping integrity or pausing.
    driver.command(Command::Resume).unwrap();
    assert!(matches!(
        driver.command(Command::UserPause),
        Err(CommandError::PauseRateLimited {
            frames_remaining: 42
        })
    ));
    assert!(!driver.status.paused);
    driver.debug_status();
    assert!(driver.status.integrity);
    assert!(state.lock().unwrap().hardcore);
    assert_eq!(state.lock().unwrap().pause_queries, 1);

    // Sidecar progress hooks are suppressed under Hardcore.
    assert_eq!(driver.serialize_achievement_progress(), None);
    driver.deserialize_achievement_progress(&[9, 8, 7]);
    assert!(state.lock().unwrap().progress_loaded.is_empty());

    // Once allowed by the hook, UserPause succeeds while keeping integrity active.
    state.lock().unwrap().pause_result = None;
    assert!(matches!(
        driver.command(Command::UserPause),
        Ok(Reply::Paused(_))
    ));
    assert!(driver.status.paused);
    driver.debug_status();
    assert!(driver.status.integrity);
    assert_eq!(state.lock().unwrap().pause_queries, 2);
}

#[test]
fn psx_confirmed_hook_reads_cheats_and_hardcore_refuses_both_install_paths() {
    use top_cheats::{Patch, Patches, Support};

    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState {
        hardcore: true,
        ..HookState::default()
    }));
    let mut driver = driver_with(
        &clock,
        crate::launch::psx::tests::session(),
        Arc::clone(&state),
    );
    let patch = Patch::RamByte {
        address: 0,
        value: 0x5a,
    };
    let patches = Patches::from_patches([patch]);
    let before = driver.session.state_hash().unwrap();
    assert!(matches!(
        driver.command(Command::SetCheats(patches.clone())),
        Ok(Reply::Cheats(Support::NONE))
    ));
    let event = HostEvent {
        at: None,
        kind: HostEventKind::Cheats {
            codes: vec![patch.to_string()],
        },
    };
    assert!(matches!(
        driver.command(Command::Input(event)),
        Err(CommandError::Input(EventError::Refused))
    ));
    driver.command(Command::Pause).unwrap();
    assert!(matches!(
        driver.command(Command::Workspace(top_host_api::WorkspaceCommand::Write(
            top_host_api::AddressSpace(1),
            0,
            vec![0x99],
        ))),
        Err(CommandError::Debug(DebugError::Refused))
    ));
    assert!(driver.session.enabled_cheats().unwrap().is_empty());
    assert_eq!(driver.session.state_hash().unwrap(), before);
    driver.debug_status();
    assert!(!driver.status.debug_modified);
    assert!(driver.integrity_active());

    state.lock().unwrap().hardcore = false;
    assert!(matches!(
        driver.command(Command::SetCheats(patches.clone())),
        Ok(Reply::Cheats(Support {
            ram: true,
            rom: false
        }))
    ));
    assert_eq!(driver.session.enabled_cheats(), Some(&patches));
    driver.debug_status();
    assert!(driver.status.debug_modified);
    assert!(admit_hardcore(&mut *driver.session, &[]).is_err());
    let memory = driver.session.achievement_memory().unwrap();
    assert_eq!(memory.achievement_console(), None);
    assert_eq!(memory.achievement_map_id(), Some(12));
    assert_eq!(memory.read_achievement_byte(0), Some(0));
    driver.command(Command::RunField).unwrap();
    let hook = state.lock().unwrap();
    assert_eq!(hook.confirmed_frames, 1);
    assert_eq!(hook.last_byte, Some(0x5a));
}

#[test]
fn intv_confirmed_hook_reads_cheats_and_hardcore_refuses_both_install_paths() {
    use top_cheats::{Patch, Patches, Support};

    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState {
        hardcore: true,
        probe_addr: 0x0480, // Scratch RAM $0100 in Console 45 RA map (0x80 + 0x100 * 4).
        ..HookState::default()
    }));
    let mut driver = driver_with(
        &clock,
        crate::launch::intv::tests::session(false),
        Arc::clone(&state),
    );
    let patch = Patch::RamByte {
        address: 0x0100,
        value: 0x5a,
    };
    let patches = Patches::from_patches([patch]);
    let before = driver.session.state_hash().unwrap();
    assert!(matches!(
        driver.command(Command::SetCheats(patches.clone())),
        Ok(Reply::Cheats(Support::NONE))
    ));
    let event = HostEvent {
        at: None,
        kind: HostEventKind::Cheats {
            codes: vec![patch.to_string()],
        },
    };
    assert!(matches!(
        driver.command(Command::Input(event)),
        Err(CommandError::Input(EventError::Refused))
    ));
    driver.command(Command::Pause).unwrap();
    assert!(matches!(
        driver.command(Command::Workspace(top_host_api::WorkspaceCommand::Write(
            top_host_api::AddressSpace(3),
            0,
            vec![0x99],
        ))),
        Err(CommandError::Debug(DebugError::Refused))
    ));
    assert!(driver.session.enabled_cheats().unwrap().is_empty());
    assert_eq!(driver.session.state_hash().unwrap(), before);
    driver.debug_status();
    assert!(!driver.status.debug_modified);
    assert!(driver.integrity_active());

    state.lock().unwrap().hardcore = false;
    assert!(matches!(
        driver.command(Command::SetCheats(patches.clone())),
        Ok(Reply::Cheats(Support {
            ram: true,
            rom: false
        }))
    ));
    assert_eq!(driver.session.enabled_cheats(), Some(&patches));
    driver.debug_status();
    assert!(driver.status.debug_modified);
    assert!(admit_hardcore(&mut *driver.session, &[]).is_err());
    let memory = driver.session.achievement_memory().unwrap();
    assert_eq!(memory.achievement_console(), None);
    assert_eq!(memory.achievement_map_id(), Some(45));
    assert_eq!(memory.read_achievement_byte(0x0480), Some(0));
    driver.command(Command::RunField).unwrap();
    let hook = state.lock().unwrap();
    assert_eq!(hook.confirmed_frames, 1);
    assert_eq!(hook.last_byte, Some(0x5a));
}

#[test]
fn hook_only_hardcore_propagates_to_status_integrity() {
    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState {
        hardcore: true,
        pause_result: Some(15),
        ..HookState::default()
    }));
    let mut driver = driver_with(
        &clock,
        MediaFixture {
            core: top_test_pattern::TestPatternSession::new(),
            stop_mid_field: false,
        },
        Arc::clone(&state),
    );
    assert!(driver.status.integrity);
    driver.command(Command::Resume).unwrap();
    assert!(matches!(
        driver.command(Command::UserPause),
        Err(CommandError::PauseRateLimited {
            frames_remaining: 15
        })
    ));
    assert!(!driver.status.paused);
    driver.debug_status();
    assert!(driver.status.integrity);
}

#[test]
fn softcore_progress_sidecar_hooks_do_not_alter_savestate_bytes() {
    let clock = VirtualClock::default();
    let state = Arc::new(Mutex::new(HookState {
        hardcore: false,
        progress_payload: Some(vec![0xaa, 0xbb, 0xcc]),
        ..HookState::default()
    }));
    let mut driver = driver_with(&clock, crate::tests::native(None), Arc::clone(&state));
    driver.command(Command::RunField).unwrap();

    let Reply::State(first) = driver
        .command(Command::Save {
            label: "softcore".into(),
        })
        .unwrap()
    else {
        panic!("expected savestate bytes");
    };
    let sidecar = driver.serialize_achievement_progress();
    assert_eq!(sidecar.as_deref(), Some([0xaa, 0xbb, 0xcc].as_slice()));
    let Reply::State(second) = driver
        .command(Command::Save {
            label: "softcore".into(),
        })
        .unwrap()
    else {
        panic!("expected savestate bytes");
    };
    assert_eq!(first, second);

    driver.deserialize_achievement_progress(&[0x11, 0x22]);
    let hook = state.lock().unwrap();
    assert_eq!(hook.progress_saved, 1);
    assert_eq!(hook.progress_loaded, [vec![0x11, 0x22]]);
}

#[test]
fn retroachievements_config_round_trips_comments_and_unknown_keys_without_password() {
    let defaults = RetroAchievementsConfig::default();
    assert!(!defaults.enabled);
    assert!(defaults.hardcore);
    assert!(defaults.username.is_empty());
    assert!(defaults.token.is_empty());
    assert!(!defaults.unofficial);
    assert!(!defaults.encore);
    assert!(!defaults.spectator);
    assert!(defaults.notifications);
    assert!(defaults.challenge_indicators);
    assert!(defaults.progress_indicators);
    assert!(defaults.leaderboard_trackers);
    assert!(defaults.rich_presence);
    assert!(defaults.extra.is_empty());

    let encoded = toml::to_string(&Config::default()).unwrap();
    assert!(!encoded.contains("password"));

    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    // Leading comment and unknown key inside [retroachievements].
    let source = r#"# User settings.
version = 1

# Keep this achievement comment.
[retroachievements]
enabled = false
hardcore = true
username = "player1"
token = "tok_secret_value" # token comment
future_setting = "kept"
"#;
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(file.settings.retroachievements.username, "player1");
    assert_eq!(file.settings.retroachievements.token, "tok_secret_value");
    assert_eq!(
        file.settings.retroachievements.extra["future_setting"].as_str(),
        Some("kept")
    );
    let debug = format!("{:?}", file.settings.retroachievements);
    assert!(!debug.contains("tok_secret_value"));
    assert!(debug.contains("[REDACTED]"));

    file.settings.retroachievements.enabled = true;
    file.settings.retroachievements.unofficial = true;
    file.save().unwrap();

    let saved_text = std::fs::read_to_string(&path).unwrap();
    assert!(saved_text.contains("# Keep this achievement comment."));
    assert!(saved_text.contains("# token comment"));
    assert!(saved_text.contains("future_setting = \"kept\""));
    assert!(!saved_text.contains("password"));

    drop(file);
    let reopened = ConfigFile::open(path).unwrap();
    assert!(reopened.settings.retroachievements.enabled);
    assert!(reopened.settings.retroachievements.unofficial);
    assert!(reopened.settings.retroachievements.hardcore);
    assert_eq!(reopened.settings.retroachievements.username, "player1");
    assert_eq!(
        reopened.settings.retroachievements.token,
        "tok_secret_value"
    );
    assert_eq!(
        reopened.settings.retroachievements.extra["future_setting"].as_str(),
        Some("kept")
    );

    // An older config without [retroachievements] stays clean on unrelated edits.
    let legacy_path = scratch.0.join("legacy.toml");
    std::fs::write(&legacy_path, "version = 1\n").unwrap();
    let mut legacy = ConfigFile::open(legacy_path.clone()).unwrap();
    legacy.settings.save_diagnostic_logs = true;
    legacy.save().unwrap();
    let legacy_text = std::fs::read_to_string(&legacy_path).unwrap();
    assert!(!legacy_text.contains("[retroachievements]"));
}

#[test]
fn cooperative_mars_boards_reject_integrity_commands_without_closing_the_gate() {
    use top_core::{CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, S32xCdFirmware};
    use top_session::{Format, MdSettings, X32CD_PROFILE_KEY};

    fn check(session: impl RuntimeSession + 'static) {
        let clock = VirtualClock::default();
        let mut driver = driver_with(&clock, session, Arc::default());
        let cut = driver.session.cut();
        assert!(driver.session.core().local_play_only());
        assert!(matches!(
            driver.command(Command::SetIntegrityMode(true)),
            Err(CommandError::Debug(DebugError::IntegrityOption(
                top_session::execution::EXACT_REQUIRED
            )))
        ));
        assert_eq!(
            driver.session.set_integrity_mode(true),
            Err(DebugError::IntegrityOption(
                top_session::execution::EXACT_REQUIRED
            ))
        );
        assert!(!driver.session.debugger_status().0);
        assert!(!driver.integrity_active());
        assert_eq!(driver.session.cut(), cut);
    }

    let mut settings = MdSettings::default();
    check(
        settings
            .load_s32x_profile::<false>(
                &mars::cartridge(),
                Format::Raw,
                Box::default(),
                mars::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap(),
    );
    settings.add_x32cd_options();
    settings.select(X32CD_PROFILE_KEY, "play").unwrap();
    let firmware = S32xCdFirmware {
        cd: CdBios::new(
            vec![0; CD_BIOS_LEN].into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap(),
        adapter: mars::firmware(),
    };
    check(
        settings
            .load_x32cd_disc(firmware, Vec::new(), None, NonZeroU64::MIN)
            .unwrap(),
    );
}

#[test]
fn every_profile_ticks_softcore_but_only_exact_may_enter_hardcore() {
    use top_host_api::{ExecutionIdentity, ExecutionProfile, ExecutionReport};
    let clock = VirtualClock::default();
    for report in [
        Some(ExecutionReport::EXACT),
        Some(ExecutionReport {
            selected: ExecutionProfile::Play,
            identity: ExecutionIdentity::Exact,
        }),
        Some(ExecutionReport {
            selected: ExecutionProfile::Fast,
            identity: ExecutionIdentity::Scheduled {
                tag: "fixture-fast",
                version: 1,
                parameters: Vec::new(),
                data: Vec::new(),
            },
        }),
        None,
    ] {
        let state = Arc::new(Mutex::new(HookState::default()));
        let mut driver = driver_with(
            &clock,
            MediaFixture {
                core: top_test_pattern::TestPatternSession::new().with_execution(report.clone()),
                stop_mid_field: false,
            },
            Arc::clone(&state),
        );
        let exact = report == Some(ExecutionReport::EXACT);
        if !exact {
            assert!(matches!(
                driver.command(Command::SetIntegrityMode(true)),
                Err(CommandError::Debug(DebugError::IntegrityOption(
                    top_session::execution::EXACT_REQUIRED
                )))
            ));
            assert!(driver.movie.fresh);
            assert!(!driver.integrity_active());
        }
        driver.run(false);
        assert_eq!(state.lock().unwrap().confirmed_frames, 1);
        state.lock().unwrap().hardcore = true;
        driver.run(false);
        assert_eq!(
            state.lock().unwrap().confirmed_frames,
            1 + usize::from(exact)
        );
    }
}
