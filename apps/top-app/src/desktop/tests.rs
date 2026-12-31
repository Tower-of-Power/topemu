// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{
    game_key,
    launch::tests::{Scratch, command, state, with_sram},
    load_error::tests::synthetic_cartridge,
    shading::SHADER_KEY,
};
use std::{fs, thread};
use top_runtime::{Command, Event};
use top_session::Format;
use top_ui::settings::{ApplySetting, FolderEdit, SettingsEdit};

// Keep the existing libtest paths for filters and automation.
include!("test_support.rs");
include!("presentation_tests.rs");
include!("game_switch_tests.rs");
include!("hack_browser_tests.rs");
include!("disc_tests.rs");
include!("mdplus_tests.rs");
include!("disc_x32_tests.rs");
include!("launch_feedback_tests.rs");
include!("controls_tests.rs");
include!("declared_controls_tests.rs");
include!("library_view_tests.rs");
include!("performance_tests.rs");
include!("settings_ui_tests.rs");
include!("slots_tests.rs");
include!("attached_tests.rs");
include!("playback_tests.rs");
include!("data_folders_tests.rs");
include!("sms_gg_tests.rs");

#[path = "game_clock_tests.rs"]
mod game_clock;
#[path = "memory_cards_tests.rs"]
mod memory_cards;
#[path = "mld_tests.rs"]
mod mld;
#[path = "movie_tests.rs"]
mod movie_tests;
#[path = "nes_tests.rs"]
mod nes;
#[path = "ngcd_tests.rs"]
mod ngcd;
#[path = "pcfx_tests.rs"]
mod pcfx;
#[path = "settings_sidebar_tests.rs"]
mod settings_sidebar;
#[path = "slowdown_tests.rs"]
mod slowdown_tests;
#[path = "snes_tests.rs"]
mod snes;
#[path = "wswan_tests.rs"]
mod wswan;
include!("guest_tests.rs");
include!("session_flow_tests.rs");
include!("living_room_tests.rs");
include!("lynx_tests.rs");
include!("locked_tests.rs");
include!("screen_overlay_tests.rs");

#[test]
fn palette_notice_is_once_per_session_and_preserves_pending_confirmations() {
    for occupied in [false, true] {
        let scratch = Scratch::new("palette-notice");
        let mut app = desktop(&scratch.0.join("config"));
        let rom = write(&scratch.0, "game.bin", &counter(b'A'));
        app.open(&rom).unwrap();
        settle(&mut app);
        app.notice = occupied.then(|| ("Screenshot saved".into(), f64::MAX));
        app.screenshot_file = occupied.then(|| scratch.0.join("saved.png"));
        for tag in [10001, 10002] {
            game(&mut app).pending.insert(tag, Pending::Palette(true));
            app.event(Event::Command {
                tag,
                result: Ok(top_runtime::Reply::Done),
            });
            if occupied {
                assert_eq!(app.notice.as_ref().unwrap().0, "Screenshot saved");
                assert!(app.screenshot_file.is_some());
            } else if tag == 10001 {
                assert_eq!(app.notice.as_ref().unwrap().0, "Session debug-modified");
                app.notice = None;
            } else {
                assert!(app.notice.is_none());
            }
        }
        app.close().unwrap();
    }
}

#[test]
fn palette_preview_is_discarded_before_a_field_step() {
    let scratch = Scratch::new("palette-step");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'P'));
    app.open(&rom).unwrap();
    settle(&mut app);
    app.presenter.preview.set(Some(
        top_host_api::FrameRef {
            pixels: &[0; 4],
            width: 1,
            height: 1,
            pitch: 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 1,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        }
        .into(),
    ));
    assert!(app.presenter.preview.is_some());
    app.debug(debugger::Command::Step(top_host_api::StepUnit::Field))
        .unwrap();
    assert!(app.presenter.preview.is_none());
    app.close().unwrap();
}

#[test]
fn event_viewer_detaches_on_close() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let rom = write(dir.path(), "Counter.bin", &counter(b'E'));
    app.open(&rom).unwrap();
    app.events.open = true;
    app.refresh_game();
    barrier(&mut app);
    command(&mut game(&mut app).core, Command::Pause);
    command(&mut game(&mut app).core, Command::RunField);
    wait_for("paused retained event packet", || {
        app.refresh_game();
        game(&mut app)
            .event_feed
            .as_ref()
            .and_then(super::events::Reader::latest)
            .is_some_and(|p| !p.records.is_empty())
    });
    let epoch = game(&mut app)
        .core
        .runtime
        .status()
        .event_version
        .unwrap()
        .0;
    app.events.open = false;
    app.refresh_game();
    barrier(&mut app);
    assert!(game(&mut app).core.runtime.status().event_version.is_none());
    assert!(
        game(&mut app)
            .core
            .runtime
            .read_events()
            .unwrap()
            .recv()
            .unwrap()
            .is_none()
    );
    app.events.open = true;
    app.refresh_game();
    barrier(&mut app);
    assert!(
        game(&mut app)
            .core
            .runtime
            .status()
            .event_version
            .unwrap()
            .0
            > epoch
    );
    command(&mut game(&mut app).core, Command::SetIntegrityMode(true));
    app.refresh_game();
    barrier(&mut app);
    assert!(app.events.open);
    assert!(game(&mut app).core.runtime.status().event_version.is_none());
    pass(&mut app, vec![]);
    let (frame, _) = pass(&mut app, vec![]);
    assert!(frame.accessibility.unwrap().nodes.iter().any(|(_, node)| {
        node.label().or(node.value()) == Some("Capture suspended in integrity mode.")
    }));
    app.close().unwrap();
}

#[test]
fn general_preload_toggle_persists_for_the_next_launch() {
    let scratch = Scratch::new("preload-setting");
    let config = scratch.0.join("config");
    let mut app = desktop(&config);
    pass(&mut app, Vec::new());
    for name in ["Open settings", "General", "Preload game into RAM"] {
        pass(&mut app, Vec::new());
        let tree = pass(&mut app, Vec::new()).0.accessibility.unwrap();
        pass(&mut app, sms_ui_click(&tree, name));
        // A layout pass only queues edits. Dispatch them as the desktop does.
        let edits = app.settings_window.take_edits();
        app.settings_edits(edits);
    }
    assert!(app.config.settings.preload_game_in_ram);
    let saved = ConfigFile::open(config.join("config.toml")).unwrap();
    assert!(saved.settings.preload_game_in_ram);
}

#[test]
fn diagnostic_log_records_a_synthetic_md_run() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let rom = write(dir.path(), "Synthetic MD (USA).md", &counter(b'L'));
    let mut app = desktop(&config);
    assert!(!app.config.settings.save_diagnostic_logs);
    app.settings_edit(SettingsEdit::SaveDiagnosticLogs(true), &[]);
    assert!(
        ConfigFile::open(config.join("config.toml"))
            .unwrap()
            .settings
            .save_diagnostic_logs
    );
    let earliest = std::time::SystemTime::now();
    app.open(&rom).unwrap();
    settle(&mut app);
    let directory = app.diagnostic_directory();
    let path = game(&mut app).diagnostic_run.path.clone().unwrap();
    let runtime_source = app.game.as_ref().unwrap().locator.file().unwrap().clone();
    let id = app.library.id_for(&runtime_source);
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        app.report_logs.filename(
            id,
            &runtime_source,
            app.game.as_ref().and_then(Running::report_log)
        ),
        Some(name.clone()),
    );
    let home = std::env::home_dir().unwrap();
    app.notify(
        format!("State loaded from {}", home.join("example.state").display()),
        1.,
    );
    if let Some(account) = home.file_name() {
        app.notify(
            format!("Loaded /run/media/{}/Game.md", account.to_string_lossy()),
            1.,
        );
    }
    app.close().unwrap();
    // One run log, beside the launch log that records its request.
    let launches = directory.join(crate::diagnostic_log::LAUNCH_LOG);
    assert!(
        fs::read_to_string(&launches)
            .unwrap()
            .contains("Launch started: ")
    );
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
    let stamp: u64 = name
        .strip_prefix("Synthetic MD (USA) ")
        .unwrap()
        .strip_suffix(".log")
        .unwrap()
        .parse()
        .unwrap();
    let secs =
        |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert!((secs(earliest)..=secs(std::time::SystemTime::now())).contains(&stamp));
    let log = fs::read_to_string(&path).unwrap();
    for field in [
        "App version:",
        "Git commit:",
        "OS / architecture:",
        "CPU:",
        "GPU backend:",
        "Audio device / backend:",
        "System: Mega Drive",
        "Title: Synthetic MD (USA)",
        "Region:",
        "Content SHA-1:",
        "Disc track layout:",
        "BIOS / firmware:",
        "Board:",
        "Behaviour epoch:",
        "Active settings:",
        "Controllers per port:",
        "Run summary (closed)",
        "Logged duration:",
        "Average emulation speed:",
        "Audio underruns:",
        "Audio frames dropped, queue full:",
        "Dropped frames:",
        "Duplicated frames:",
        "State loaded from ~",
    ] {
        assert!(log.contains(field), "missing {field}: {log}");
    }
    assert!(!log.contains("Execution profile:"));
    assert!(log.contains(&crate::games_index::rom_sha1(&counter(b'L'))));
    if home.file_name().is_some() {
        assert!(log.contains("/run/media/<user>"));
    }
    assert!(!log.contains(home.to_str().unwrap()));
    let mut restarted = desktop(&config);
    let id = restarted.library.id_for(&runtime_source);
    assert_eq!(
        restarted.report_logs.filename(id, &runtime_source, None),
        Some(name)
    );
}

#[test]
fn diagnostic_logging_applies_live_and_reuses_the_current_run_file() {
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "Live.md", &counter(b'L'));
    let mut app = desktop(&dir.path().join("config"));
    let directory = app.diagnostic_directory();
    let salt = dir.path().join("config/.diagnostic-log-key");
    app.open(&rom).unwrap();
    settle(&mut app);
    assert!(!directory.exists());
    assert!(!salt.exists());
    app.close().unwrap();
    assert!(!directory.exists());

    app.open(&rom).unwrap();
    settle(&mut app);
    app.settings_edit(SettingsEdit::SaveDiagnosticLogs(true), &[]);
    assert_eq!(fs::metadata(salt).unwrap().len(), 32);
    app.notify("First logged notice".into(), 1.);
    app.settings_edit(SettingsEdit::SaveDiagnosticLogs(false), &[]);
    let path = game(&mut app).diagnostic_run.path.clone().unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("Run summary (logging turned off)")
    );
    app.notify("Logging disabled notice".into(), 1.);
    app.settings_edit(SettingsEdit::SaveDiagnosticLogs(true), &[]);
    app.notify("Second logged notice".into(), 1.);
    app.close().unwrap();
    assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
    let log = fs::read_to_string(path).unwrap();
    assert!(log.contains("First logged notice"));
    assert!(log.contains("Second logged notice"));
    assert!(!log.contains("Logging disabled notice"));
    assert_eq!(log.matches("Run summary").count(), 1);
}

#[test]
fn debugger_gdb_binds_loopback_and_stops_on_desktop_integrity() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let rom = write(dir.path(), "Counter.bin", &counter(b'E'));
    app.open(&rom).unwrap();
    settle(&mut app);
    app.debug(debugger::Command::StartGdb {
        port: 0,
        allow_writes: false,
    })
    .unwrap();
    barrier(&mut app);
    let addr = game(&mut app).core.runtime.status().gdb_addr.unwrap();
    assert!(addr.ip().is_loopback());
    app.game_command(ShellCommand::SetIntegrityMode(true))
        .unwrap();
    barrier(&mut app);
    pump(&mut app);
    barrier(&mut app);
    let status = game(&mut app).core.runtime.status();
    assert!(status.integrity);
    assert!(status.gdb_addr.is_none());
    let _released = std::net::TcpListener::bind(addr).unwrap();
    app.close().unwrap();
}
