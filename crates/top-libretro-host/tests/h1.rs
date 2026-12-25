// SPDX-License-Identifier: MPL-2.0
#![cfg(any(unix, windows))]

use std::{
    env,
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use top_host_api::{
    AudioSink, ControlError, CoreSession, DevicePath, Effect, EffectKind, EffectSink,
    ExecutionPhase, FrameOutputs, GunInput, HostEvent, HostEventKind, Level, Message, MessageLevel,
    MessageTarget, MessageType, PcmBatch, PortSet, RumbleMotor, RunControl, RunOutcome,
    StateContext, StateError, StateSink, StateSource, StateToken, VideoOut,
};
use top_libretro_host::{
    BundledProvider, Content, CoreCatalog, CoreInfoFile, CoreProvider, DlProvider, HostConfig,
    LibretroSession, LoadError, SerializationQuirks, probe_info,
};

const OPTIONS_V0: u8 = 1;
const OPTIONS_V1: u8 = 2;
const OPTIONS_V2: u8 = 3;
const VARIABLE_SIZE: u8 = 4;
const SINGLE_SESSION: u8 = 5;
const INCOMPLETE: u8 = 6;
const MUST_INITIALIZE: u8 = 7;
const VFS: u8 = 8;
const HARDWARE: u8 = 9;
const SPARSE_PORTS: u8 = 10;
const MEMORY_MAP: u8 = 11;
#[cfg(unix)]
const VFS_SYMLINK: u8 = 12;

fn test_lock() -> MutexGuard<'static, ()> {
    static IMAGES: Mutex<()> = Mutex::new(());
    IMAGES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env::var_os("TOP_H1_CORE").expect("run tools/libretro-fixtures.py"))
}

fn load(mode: Option<u8>, config: HostConfig) -> Result<LibretroSession, LoadError> {
    let content = mode.map_or(Content::NoGame, |mode| Content::Data {
        path: None,
        bytes: vec![mode],
    });
    // SAFETY: the gate supplies the in-tree C fixture. All calls are synchronous
    // and the test holds the image lock for the session's lifetime.
    unsafe { LibretroSession::load(&fixture_path(), content, config) }
}

fn open(mode: u8) -> LibretroSession {
    load(Some(mode), HostConfig::default()).unwrap()
}

fn frontend() -> LibretroSession {
    load(
        None,
        HostConfig {
            username: Some(CString::from(c"Fixture Player")),
            ..HostConfig::default()
        },
    )
    .unwrap()
}

struct NoAudio;

impl AudioSink for NoAudio {
    fn push(&mut self, _: PcmBatch<'_>) {
        panic!("H1 fixture does not produce audio");
    }
}

#[derive(Default)]
struct Effects(Vec<Effect>);

impl EffectSink for Effects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

fn run(session: &mut LibretroSession, phase: ExecutionPhase) -> Vec<Effect> {
    let mut effects = Effects::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut NoAudio,
        effects: &mut effects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    assert!(matches!(out.video, VideoOut::Software(_)));
    assert!(
        session.diagnostics().is_empty(),
        "{:?}",
        session.diagnostics()
    );
    effects.0
}

fn push(session: &mut LibretroSession, kind: HostEventKind) {
    session.push_event(HostEvent { at: None, kind }).unwrap();
}

fn assert_status(session: &mut LibretroSession, names: &[&str]) {
    let status = session.save_ram().unwrap();
    for (index, name) in names.iter().enumerate() {
        assert_eq!(status[index], 1, "{name}");
    }
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn options_v0_and_v1_supply_schema_and_defaults() {
    let _test = test_lock();
    for (mode, default, label) in [(OPTIONS_V0, "off", "off"), (OPTIONS_V1, "on", "Disabled")] {
        let mut session = open(mode);
        let options = session.options();
        assert!(options.categories().is_empty());
        let [definition] = options.schema() else {
            panic!("expected a single option");
        };
        assert_eq!(definition.key, "h1_mode");
        assert_eq!(definition.label, "Fixture mode");
        assert_eq!(definition.default, default);
        assert!(definition.category.is_none());
        assert_eq!(definition.values.len(), 2);
        assert_eq!(definition.values[0].key, "off");
        assert_eq!(definition.values[0].label, label);
        assert_eq!(definition.values[1].key, "on");
        assert_eq!(options.value("h1_mode"), Some(default));
        assert!(session.diagnostics().is_empty());
    }
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn options_v2_updates_visibility_and_accepts_core_mutation() {
    let _test = test_lock();
    let mut session = open(OPTIONS_V2);
    let options = session.options();
    let [category] = options.categories() else {
        panic!("expected a single category");
    };
    assert_eq!(category.key, "fixture");
    assert_eq!(category.label, "Fixture");
    assert_eq!(options.schema().len(), 2);
    assert_eq!(options.schema()[1].key, "h1_detail");
    assert_eq!(options.schema()[1].category.as_deref(), Some("fixture"));
    assert_eq!(options.value("h1_mode"), Some("off"));
    assert!(!session.is_option_visible("h1_detail"));
    assert!(!session.refresh_option_display());

    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    assert_status(
        &mut session,
        &["SET_VARIABLE", "GET_VARIABLE", "updated", "update cleared"],
    );
    assert_eq!(session.options().value("h1_mode"), Some("on"));
    assert!(session.refresh_option_display());
    assert!(session.is_option_visible("h1_detail"));

    push(
        &mut session,
        HostEventKind::Option {
            key: "h1_mode".into(),
            value: "off".into(),
        },
    );
    assert_eq!(session.options().value("h1_mode"), Some("off"));
    assert!(!session.is_option_visible("h1_detail"));
    assert!(session.diagnostics().is_empty());
}

#[derive(Default)]
struct Saved(Vec<u8>);

impl StateSink for Saved {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn save(session: &mut LibretroSession, context: StateContext) -> Vec<u8> {
    let mut saved = Saved::default();
    assert_eq!(
        session.save_state(context, &mut saved),
        Ok(StateToken::Unmanaged)
    );
    saved.0
}

fn restore(session: &mut LibretroSession, context: StateContext, bytes: &[u8]) {
    session
        .load_state(context, StateSource::Bytes(bytes))
        .unwrap();
    assert_eq!(save(session, context), bytes);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn variable_state_size_tracks_each_frame_and_restores_older_size() {
    let _test = test_lock();
    let mut session = open(VARIABLE_SIZE);
    assert!(session.serialization_quirks().core_variable_size);
    assert!(session.can_save_to_file());
    assert!(session.can_rewind());
    assert!(session.can_run_ahead());
    assert_eq!(save(&mut session, StateContext::File), [0; 4]);
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    let larger = save(&mut session, StateContext::File);
    assert_eq!(larger, [1, 0, 0, 0, 0, 0, 0, 0]);
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    assert_eq!(save(&mut session, StateContext::File), [2, 0, 0, 0]);
    restore(&mut session, StateContext::File, &larger);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn single_session_blocks_file_io_but_allows_local_restore() {
    let _test = test_lock();
    let mut session = open(SINGLE_SESSION);
    assert!(session.serialization_quirks().single_session);
    assert!(!session.can_save_to_file());
    assert!(session.can_rewind());
    assert!(session.can_run_ahead());
    let saved = save(&mut session, StateContext::SameInstance);
    assert_eq!(
        session.save_state(StateContext::File, &mut Saved::default()),
        Err(StateError::Unsupported)
    );
    assert_eq!(
        session.load_state(StateContext::File, StateSource::Bytes(&saved)),
        Err(StateError::Unsupported)
    );
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    assert_eq!(save(&mut session, StateContext::SameInstance), [1, 0, 0, 0]);
    restore(&mut session, StateContext::SameInstance, &saved);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn incomplete_state_supports_file_and_inexact_rewind() {
    let _test = test_lock();
    let mut session = open(INCOMPLETE);
    assert!(session.serialization_quirks().incomplete);
    assert!(session.can_save_to_file());
    assert!(session.can_rewind());
    assert!(session.rewind_inexact());
    assert!(!session.can_run_ahead());
    let saved = save(&mut session, StateContext::File);
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    restore(&mut session, StateContext::File, &saved);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn must_initialize_retries_state_size_after_the_first_frame() {
    let _test = test_lock();
    let mut session = open(MUST_INITIALIZE);
    assert_eq!(
        session.serialization_quirks(),
        SerializationQuirks {
            must_initialize: true,
            ..SerializationQuirks::default()
        }
    );
    assert!(!session.can_save_to_file());
    assert!(!session.can_rewind());
    assert!(!session.can_run_ahead());
    assert_eq!(
        session.state_size(StateContext::File),
        Err(StateError::Unsupported)
    );
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    assert!(session.can_save_to_file());
    assert!(session.can_rewind());
    assert!(session.can_run_ahead());
    assert_eq!(save(&mut session, StateContext::File), [1, 0, 0, 0]);
}

fn expected_levels(strong: u16, weak: u16, led_on: bool) -> [Level; 3] {
    [
        Level::Rumble {
            at: DevicePath::port(0),
            motor: RumbleMotor::Strong,
            strength: strong,
        },
        Level::Rumble {
            at: DevicePath::port(0),
            motor: RumbleMotor::Weak,
            strength: weak,
        },
        Level::Led {
            index: 2,
            on: led_on,
        },
    ]
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn rotation_messages_and_levels_follow_frame_boundaries() {
    let _test = test_lock();
    let mut session = frontend();
    assert_eq!(session.rotation(), 1);
    let load_messages = session.messages();
    let [legacy, extended] = load_messages.as_slice() else {
        panic!("expected two load-time messages");
    };
    assert_eq!((legacy.text.as_str(), legacy.duration), ("H1 load", 1920));
    assert_eq!(
        (extended.text.as_str(), extended.duration),
        ("H1 extended load", 725)
    );

    let effects = run(&mut session, ExecutionPhase::Retained);
    let [legacy, extended] = effects.as_slice() else {
        panic!("expected two run-time effects");
    };
    assert_eq!((legacy.time.edge, legacy.ordinal), (0, 0));
    assert_eq!((extended.time.edge, extended.ordinal), (0, 1));
    assert_eq!(
        legacy.kind,
        EffectKind::Message(Message {
            text: "H1 run".into(),
            duration_ms: 2000,
            priority: 0,
            level: MessageLevel::Info,
            target: MessageTarget::Osd,
            kind: MessageType::Notification,
            progress: -1,
        })
    );
    assert_eq!(
        extended.kind,
        EffectKind::Message(Message {
            text: "H1 extended run".into(),
            duration_ms: 725,
            priority: 3,
            level: MessageLevel::Warn,
            target: MessageTarget::All,
            kind: MessageType::Progress,
            progress: 42,
        })
    );
    assert_eq!(session.rotation(), 2);
    let active = expected_levels(500, 250, true);
    assert_eq!(session.levels(), Some(active.as_slice()));
    assert_eq!(session.led_state(2), 7);

    assert_eq!(session.messages().len(), 4);
    assert!(run(&mut session, ExecutionPhase::Speculative).is_empty());
    assert_eq!(session.messages().len(), 4);
    assert_eq!(session.levels(), Some(active.as_slice()));
    assert_eq!(session.led_state(2), 7);
    assert_eq!(run(&mut session, ExecutionPhase::Retained)[0].time.edge, 1);
    assert_eq!(session.messages().len(), 6);
    assert_eq!(session.rotation(), 3);
    assert_eq!(
        session.levels(),
        Some(expected_levels(0, 0, false).as_slice())
    );
    assert_eq!(session.led_state(2), 0);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn frame_callbacks_extended_input_sram_and_cheats() {
    let _test = test_lock();
    let mut session = frontend();
    assert!(session.send_key(true, 97, u32::from('A'), 1)); // RETROK_a, RETROKMOD_SHIFT
    session.set_analog(0, 0, -1234, 4321).unwrap();
    session.set_pointer(0, -111, 222, true).unwrap();
    push(
        &mut session,
        HostEventKind::Mouse {
            port: 0,
            dx: 12,
            dy: 7,
            buttons: 1,
        },
    );
    push(
        &mut session,
        HostEventKind::Gun {
            port: 0,
            secondary: false,
            input: GunInput {
                x: 1,
                y: 0,
                offscreen: false,
                buttons: 1,
            },
        },
    );
    let mut saved = [0; 32];
    saved[30] = 0xa5;
    assert!(session.load_save_ram(&saved));
    assert_eq!(session.save_ram(), Some(saved.as_slice()));
    assert!(session.cheat_set(3, true, "FIXTURE"));
    assert_eq!(session.save_ram().unwrap()[31], 0x5a);
    assert!(session.cheat_set(3, false, "FIXTURE"));
    assert_eq!(session.save_ram().unwrap()[31], 0);
    assert!(session.cheat_set(3, true, "FIXTURE"));
    session.cheat_reset();
    assert_eq!(session.save_ram().unwrap()[31], 0);

    assert_eq!(run(&mut session, ExecutionPhase::Retained).len(), 2);
    assert_status(
        &mut session,
        &[
            "rotation and message callbacks",
            "frame time",
            "keyboard",
            "analog stick",
            "mouse motion and button",
            "lightgun",
            "pointer",
            "perf",
            "rumble",
        ],
    );
    assert_eq!(session.save_ram().unwrap()[9], 0xa6); // The core read the imported byte.
    assert_eq!(session.save_ram().unwrap()[10], 1, "username");

    assert!(session.send_key(false, 97, u32::from('A'), 1));
    assert_eq!(run(&mut session, ExecutionPhase::Retained).len(), 2);
    let status = session.save_ram().unwrap();
    assert_eq!(status[1], 1, "frame time callback repeated");
    assert_eq!(status[2], 2, "key-up reached the core");
    assert_eq!(status[4], 1, "relative mouse motion was cleared");
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn disk_control_v1_reads_metadata_and_swaps_an_ejected_disc() {
    let _test = test_lock();
    let mut session = frontend();
    assert_eq!(session.disc_path(0).as_deref(), Some("side-a.fixture"));
    assert_eq!(session.disc_path(1).as_deref(), Some("side-b.fixture"));
    assert_eq!(session.disc_label(0).as_deref(), Some("Side A"));
    assert_eq!(session.disc_label(1).as_deref(), Some("Side B"));
    assert_eq!(session.disc_label(2), None);
    assert_eq!(session.disc_path(2), None);

    let media = session.media().unwrap();
    assert_eq!(media.image_count(), 2);
    assert_eq!(media.image_index(), 0);
    assert!(!media.ejected());
    assert_eq!(media.set_image_index(1), Err(ControlError::Refused));
    media.set_ejected(true).unwrap();
    assert!(media.ejected());
    assert_eq!(media.set_image_index(2), Err(ControlError::Refused));
    media.set_image_index(1).unwrap();
    media.set_ejected(false).unwrap();
    assert!(!media.ejected());
    assert_eq!(media.image_index(), 1);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn vfs_v3_round_trip_stays_in_the_save_directory() {
    let _test = test_lock();
    let save = tempfile::tempdir().unwrap();
    let path = CString::new(save.path().as_os_str().as_encoded_bytes()).unwrap();
    let mut session = load(
        Some(VFS),
        HostConfig {
            save_directory: Some(path),
            ..HostConfig::default()
        },
    )
    .unwrap();
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    assert_status(
        &mut session,
        &[
            "save directory",
            "mkdir",
            "mkdir child",
            "open",
            "get path",
            "write",
            "flush",
            "stat written file",
            "seek returned position 2",
            "tell",
            "read at position 2",
            "truncate",
            "size after truncate",
            "close",
            "opendir",
            "readdir and file name/type",
            "readdir and child name/type",
            "closedir",
            "rename",
            "stat after rename",
            "remove",
            "stat after remove",
        ],
    );
    let dir = save.path().join("h1-vfs");
    assert!(dir.join("child").is_dir());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn probe_info_and_hardware_render_refusal_name_the_requested_api() {
    let _test = test_lock();
    // SAFETY: TOP_H1_CORE names the same trusted fixture used by load().
    let info = unsafe { probe_info(&fixture_path()) }.unwrap();
    assert_eq!(info.name, "H1 fixture");
    assert_eq!(info.version, "1");
    assert_eq!(info.content_types, ["fixture", "h1"]);
    assert!(matches!(load(Some(HARDWARE), HostConfig::default()),
        Err(LoadError::HardwareRenderUnsupported(api)) if api == "OpenGL Core 3.3"));
    // The failed load deinitialized the image and released its lease.
    let session = frontend();
    assert_eq!(session.info().name, info.name);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn analog_port_allows_joypad_button_and_mask_queries() {
    const RETRO_DEVICE_NONE: u32 = 0;
    const RETRO_DEVICE_ANALOG: u32 = 5;
    const BUTTON_START: u16 = 1 << 3;
    const BUTTON_A: u16 = 1 << 8;
    let _test = test_lock();
    let mut session = frontend();
    let buttons = BUTTON_A | BUTTON_START;

    session.set_device(0, RETRO_DEVICE_ANALOG).unwrap();
    push(&mut session, HostEventKind::Pad { port: 0, buttons });
    let _ = run(&mut session, ExecutionPhase::Retained);
    let status = session.save_ram().unwrap();
    assert_eq!(status[11], 1, "RETRO_DEVICE_ID_JOYPAD_A under ANALOG");
    assert_eq!(u16::from_le_bytes([status[12], status[13]]), buttons);

    session.set_device(0, RETRO_DEVICE_NONE).unwrap();
    let _ = run(&mut session, ExecutionPhase::Retained);
    let status = session.save_ram().unwrap();
    assert_eq!(status[11], 0, "JOYPAD_A must stay 0 under NONE");
    assert_eq!(u16::from_le_bytes([status[12], status[13]]), 0);
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn sparse_controller_info_bootstraps_through_highest_populated_port() {
    let _test = test_lock();
    let mut session = open(SPARSE_PORTS);
    // h1_core.c asserts ports == 7 (ports 0, 1, and 2 initialized) during retro_run.
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
}

#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn hosted_memory_view_exposes_memory_map_and_raw_ram() {
    let _test = test_lock();
    let mut session = open(MEMORY_MAP);
    let view = session.hosted_memory_view();
    assert_eq!(view.regions.len(), 2);
    assert_eq!(view.regions[0].start, 0x00ff_0000);
    assert_eq!(view.regions[0].offset, 0);
    assert_eq!(view.regions[0].len, 8);
    assert_eq!(view.regions[0].addrspace, "wram");
    assert_eq!(
        view.regions[0].data,
        &[0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b]
    );
    assert!(view.regions[1].data.is_empty());
    assert_eq!(view.regions[1].len, 0);
    assert_eq!(view.regions[1].addrspace, "null");
    let expected_sys: Vec<u8> = (0x10u8..0x20u8).collect();
    assert_eq!(view.system_ram, expected_sys.as_slice());
    assert_eq!(view.save_ram.len(), 32);
}

#[cfg(unix)]
#[test]
#[ignore = "requires the C fixture built by tools/libretro-fixtures.py"]
fn vfs_dirent_is_dir_follows_symlinks() {
    let _test = test_lock();
    let save = tempfile::tempdir().unwrap();
    let real_dir = save.path().join("real_dir");
    let real_file = save.path().join("real_file");
    fs::create_dir(&real_dir).unwrap();
    fs::write(&real_file, b"ok").unwrap();
    std::os::unix::fs::symlink(&real_dir, save.path().join("link_to_dir")).unwrap();
    std::os::unix::fs::symlink(&real_file, save.path().join("link_to_file")).unwrap();
    std::os::unix::fs::symlink(
        save.path().join("missing_target"),
        save.path().join("dangling_link"),
    )
    .unwrap();

    let path = CString::new(save.path().as_os_str().as_encoded_bytes()).unwrap();
    let mut session = load(
        Some(VFS_SYMLINK),
        HostConfig {
            save_directory: Some(path),
            ..HostConfig::default()
        },
    )
    .unwrap();
    assert!(run(&mut session, ExecutionPhase::Retained).is_empty());
    let status = session.save_ram().unwrap();
    assert_eq!((status[0], status[1]), (1, 1), "symlink to dir");
    assert_eq!((status[2], status[3]), (1, 0), "symlink to file");
    assert_eq!((status[4], status[5]), (1, 0), "dangling symlink");
}

fn placeholder_core(dir: &Path, id: &str) -> PathBuf {
    let path = dir.join(format!("{id}{}", CoreCatalog::platform_core_extension()));
    fs::write(&path, []).unwrap();
    path
}

#[test]
fn catalog_projects_info_metadata_without_loading_libraries() {
    let root = tempfile::tempdir().unwrap();
    let cores = root.path().join("Cores");
    let info_dir = root.path().join("info");
    fs::create_dir(&cores).unwrap();
    fs::create_dir(&info_dir).unwrap();
    let library = placeholder_core(&cores, "sample_libretro");
    let info_file = info_dir.join("sample_libretro.info");
    fs::write(
        &info_file,
        concat!(
            "display_name = \"Fixture catalog entry\"\n",
            "supported_extensions = \".H1|fixture|h1\"\n",
            "supports_no_game = true\n",
            "firmware_count = 1\n",
            "firmware0_path = \"fixture.dat\"\n",
            "firmware0_opt = false\n",
        ),
    )
    .unwrap();

    let info = CoreInfoFile::load(&info_file).unwrap();
    assert_eq!(info.display_name.as_deref(), Some("Fixture catalog entry"));
    assert_eq!(info.supported_extensions, ["h1", "fixture"]);
    assert_eq!(info.supports_no_game, Some(true));
    assert_eq!(info.firmware.len(), 1);
    assert_eq!(info.firmware[0].path, "fixture.dat");
    assert!(!info.firmware[0].optional);

    let catalog = CoreCatalog::scan(&[cores.clone(), cores]);
    let entry = catalog.core_by_path(&library).unwrap();
    assert_eq!(entry.id, "sample_libretro");
    assert_eq!(entry.display_name, "Fixture catalog entry");
    assert!(entry.has_info && entry.supports_no_game);
    assert_eq!(entry.firmware, info.firmware);
    assert_eq!(catalog.cores_for_extension(".H1"), [entry]);
    assert!(catalog.cores_for_extension("absent").is_empty());
}

#[test]
fn providers_resolve_core_ids_in_their_own_directories() {
    let external = tempfile::tempdir().unwrap();
    let bundled = tempfile::tempdir().unwrap();
    let mut dl_provider = DlProvider::new(vec![external.path().to_owned()]);
    let external_core = placeholder_core(external.path(), "outside_libretro");
    assert!(dl_provider.resolve("outside_libretro").is_none());
    dl_provider.rescan();

    let bundled_core = placeholder_core(bundled.path(), "inside_libretro");
    let bundled_provider = BundledProvider::new(bundled.path().to_owned());
    let providers: [(&dyn CoreProvider, &str, PathBuf, &str); 2] = [
        (
            &dl_provider,
            "outside_libretro",
            external_core,
            "inside_libretro",
        ),
        (
            &bundled_provider,
            "inside_libretro",
            bundled_core,
            "outside_libretro",
        ),
    ];
    for (provider, id, path, other) in providers {
        let list = provider.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert_eq!(provider.resolve(id), Some(path));
        assert!(provider.resolve(other).is_none());
    }
}
