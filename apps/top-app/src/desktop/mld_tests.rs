// SPDX-License-Identifier: MPL-2.0
use super::{
    movie_tests::{answered, mode, saved},
    *,
};
use std::sync::atomic::AtomicBool;
use top_host_api::{FrameRef, HostEvent, HostEventKind, PixelFormat};
use top_mmi_synth::{MmiSpec, write_mmi_to_path};
use top_runtime::movie::{MovieMode, Record};

fn fixture(path: &Path) {
    let mut spec = MmiSpec::two_side_reversed_cav_clv();
    spec.archive.non_video_compression = Some(top_mmi_synth::zip64::CompressionMethod::Deflate);
    for side in &mut spec.sides {
        side.video.vbi_overrides.clear();
        side.video.stop_active_pictures.clear();
    }
    write_mmi_to_path(path, &spec).unwrap();
}

fn mld_scratch() -> tempfile::TempDir {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace.join("target"), |path| workspace.join(path));
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

#[test]
fn mld_library_metadata_and_firmware_refusal() {
    let root = mld_scratch();
    let path = root.path().join("file name.MMI");
    let mut spec = MmiSpec::compact_cav();
    "LaserDisc library fixture".clone_into(&mut spec.title);
    spec.catalog_id = Some("TOP-LD-01".into());
    "LD".clone_into(&mut spec.system);
    write_mmi_to_path(&path, &spec).unwrap();
    write(root.path(), "archive.mmi", b"unrecognized container");

    let scanned =
        crate::library::scan(&[root.path().to_path_buf()], &AtomicBool::new(false)).unwrap();
    let [row] = &scanned.games[..] else {
        panic!("expected one MMI")
    };
    assert_eq!(row.source.path, path);
    assert_eq!(row.disc, Some(crate::library::ListedDisc::MegaLd));
    assert_eq!(
        row.details.header_name.as_deref(),
        Some(spec.title.as_str())
    );
    assert_eq!(row.details.code.as_deref(), Some("TOP-LD-01"));
    assert_eq!(row.region.as_deref(), Some("USA"));
    let cached = serde_json::to_string(row).unwrap();
    assert_eq!(
        serde_json::from_str::<crate::library::Listed>(&cached).unwrap(),
        *row
    );

    let data = root.path().join("data");
    let mut app = desktop(&data);
    app.config.settings.add_content_path(root.path().to_owned());
    app.scan();
    wait_for("Mega LD library scan", || {
        app.poll_choices();
        !app.library.scanning()
    });
    let (id, _) = app
        .library
        .listed()
        .into_iter()
        .find(|(_, game)| game.source.path == path)
        .unwrap();
    app.shell.library.view.system = top_ui::game_list::System::MegaLd;
    let (frame, _) = pass(&mut app, Vec::new());
    assert!(app.shell.library.visible_games().contains(&id));
    assert!(
        frame
            .accessibility
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| { node.label() == Some(spec.title.as_str()) })
    );
    assert!(!data.join("Cache/mega-ld").exists());

    let source = top_content::Source::file(&path);
    let refused = app.stage(&source).err().unwrap();
    assert!(refused.problem.firmware);
    assert!(refused.problem.detail.contains("Sega PAC BIOS · USA"));
    assert!(!data.join("Cache/mega-ld").exists());

    let wrong = write(root.path(), "wrong.bin", &vec![0; top_core::CD_BIOS_LEN]);
    crate::bios::set_path(&mut app.config.settings, "pac_us", wrong.to_str());
    app.bios
        .refresh(&app.config.settings, app.folders.default_bios());
    let refused = app.stage(&source).err().unwrap();
    assert!(
        refused
            .problem
            .detail
            .contains("Unrecognized Sega PAC BIOS (SHA-1")
    );
    let row = app
        .bios
        .page
        .rows
        .iter()
        .find(|row| row.key == "pac_us")
        .unwrap();
    assert!(row.warning && row.status.contains("Unrecognized Sega PAC BIOS"));

    "Updated LaserDisc library metadata".clone_into(&mut spec.title);
    write_mmi_to_path(&path, &spec).unwrap();
    app.scan();
    wait_for("incremental Mega LD scan", || {
        app.poll_choices();
        !app.library.scanning()
    });
    let updated = app.library.game_of(id).unwrap();
    assert_eq!(
        updated.details.header_name.as_deref(),
        Some(spec.title.as_str())
    );
}

#[test]
fn mld_preflight_checks_firmware_before_side_payloads_and_staging() {
    let root = mld_scratch();
    let path = root.path().join("broken.mmi");
    top_mmi_synth::write_broken_mmi_to_path(
        &path,
        &MmiSpec::compact_cav(),
        &top_mmi_synth::broken::BrokenVariant::CompressedRawVideo,
    )
    .unwrap();

    let data = root.path().join("data");
    let app = desktop(&data);
    let source = top_content::Source::file(&path);
    let missing = app.stage(&source).err().unwrap().problem;
    assert!(missing.firmware);
    assert!(!data.join("Cache/mega-ld").exists());

    let stage_authored = || {
        crate::launch::mld::stage_authored(&app.config.settings, &app.folders, &source, None)
            .err()
            .unwrap()
            .problem
    };
    let cache = data.join("Cache");
    fs::create_dir_all(&cache).unwrap();
    let blocked = write(&cache, "mega-ld", b"blocked staging directory");
    let staging = stage_authored();
    assert_eq!(
        staging.summary,
        "Could not prepare the Mega LD cache folder."
    );
    assert!(!staging.detail.is_empty());

    fs::remove_file(blocked).unwrap();
    let invalid = stage_authored();
    assert_eq!(invalid.summary, "This Mega LD image could not be opened.");
    assert!(invalid.detail.contains("RawVideo"), "{}", invalid.detail);
}

fn mld_reply<T>(reply: io::Result<top_runtime::mld::Reply<T>>) -> T {
    reply
        .unwrap()
        .recv()
        .expect("core thread closed before answering MLD command")
        .unwrap()
}

fn check_replay(runtime: &top_runtime::Runtime, evidence: Option<top_session::mld::Evidence>) {
    let identity = mld_reply(runtime.with_mld(|session| session.replay_identity()));
    let checkpoint = mld_reply(runtime.mld_checkpoint()).unwrap();
    assert_eq!(checkpoint.evidence, evidence);
    assert!(mld_reply(runtime.check_mld_replay(identity, checkpoint)).is_ok());
    let mut mismatched = checkpoint;
    mismatched.state ^= 1;
    assert!(mld_reply(runtime.check_mld_replay(identity, mismatched)).is_err());
}

fn flip_side(app: &mut Desktop) {
    let runtime = &game(app).core.runtime;
    assert_eq!(runtime.status().cd_tray.unwrap().state(), (false, 2, 0));
    for (command, tray) in [
        (ShellCommand::CdTray(true), (true, 2, 0)),
        (ShellCommand::CdDisc(1), (true, 2, 1)),
        (ShellCommand::CdTray(false), (false, 2, 1)),
    ] {
        app.game_command(command).unwrap();
        barrier(app);
        assert_eq!(
            game(app).core.runtime.status().cd_tray.unwrap().state(),
            tray
        );
    }
}

/// Flip the side in a recording, which has the change.
fn records_side_change(app: &mut Desktop) {
    app.toggle_movie().unwrap();
    answered(app);
    assert_eq!(mode(app), Some(MovieMode::Recording));
    flip_side(app);
    command(&mut game(app).core, Command::RunField);
    let movie = saved(app);
    let changes: Vec<_> = (movie.log.records().iter())
        .filter_map(|record| match record {
            Record::Input { event, .. } => Some(event.kind.clone()),
            _ => None,
        })
        .filter(|kind| !matches!(kind, HostEventKind::Pad { .. }))
        .collect();
    assert_eq!(
        changes,
        [
            HostEventKind::DiscEjected(true),
            HostEventKind::DiscIndex(1),
            HostEventKind::DiscEjected(false),
        ]
    );
}

fn laserdisc_picture(picture: FrameRef<'_>) -> bool {
    assert_eq!(picture.format, PixelFormat::Xrgb8888);
    assert!(matches!(picture.width, 1280 | 1495));
    let center = (picture.height / 2 * picture.pitch + picture.width / 2 * 4) as usize;
    let [_, r, _, b] =
        u32::from_ne_bytes(picture.pixels[center..center + 4].try_into().unwrap()).to_be_bytes();
    // Field A and B use different active-region background colors.
    matches!((r, b), (24, 180) | (200, 24))
}

fn play_side(app: &mut Desktop) -> bool {
    let mut showed_laserdisc = false;
    for _ in 0..36 {
        game(app).core.send(Command::RunField).unwrap();
        barrier(app);
        let mut events = Vec::new();
        game(app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
        app.refresh_game();
        if !showed_laserdisc
            && app
                .presenter
                .picture
                .as_ref()
                .is_some_and(|picture| laserdisc_picture(picture.as_frame()))
            && game(app)
                .core
                .runtime
                .status()
                .mld
                .unwrap()
                .decode
                .prefetch_hits
                > 0
        {
            showed_laserdisc = true;
            app.notice = None;
            if let Some(dir) = std::env::var_os("TOP_UI_DUMP") {
                capture_performance_panel(
                    app,
                    Some(PathBuf::from(dir).join("mega-ld-playing.png")),
                );
            }
        }
    }

    showed_laserdisc
}

#[test]
fn mld_headless_desktop_reaches_laserdisc_video() {
    let root = mld_scratch();
    let path = root.path().join("LaserDisc fixture.mmi");
    fixture(&path);
    let mut app = desktop(&root.path().join("data"));
    app.config.settings.save_diagnostic_logs = true;
    app.shell.library.view.performance = true;
    app.save_library_view();
    let staged = crate::launch::mld::stage_authored(
        &app.config.settings,
        &app.folders,
        &top_content::Source::file(&path),
        None,
    )
    .unwrap();
    app.finish_open(Ok(staged)).unwrap();
    let running = game(&mut app);
    assert!(!running.no_disc);
    command(&mut running.core, Command::UserPause);
    let showed_laserdisc = play_side(&mut app);

    let running = game(&mut app);
    let status = running.core.runtime.status();
    let mld = status.mld.unwrap();
    let decode = mld.decode;
    assert!(status.digests.is_none());
    assert!(mld.evidence.unwrap().complete());
    assert!(mld.fault.is_none());
    assert!(
        decode.requests > 0 && decode.prefetch_hits > 0,
        "{decode:?}"
    );
    eprintln!(
        "Mega LD playing synthetic side: {} misses / {} picture requests, {} prefetch hits, {:.2}% miss rate",
        decode.misses,
        decode.requests,
        decode.prefetch_hits,
        100. * f64::from(u32::try_from(decode.misses).unwrap())
            / f64::from(u32::try_from(decode.requests).unwrap())
    );
    check_replay(&running.core.runtime, mld.evidence);

    assert!(
        showed_laserdisc,
        "the desktop picture should contain LaserDisc pixels"
    );
    let panel = app
        .performance
        .as_ref()
        .unwrap()
        .view_for_game(app.game.as_ref().unwrap(), &status);
    assert!(
        panel
            .mld
            .is_some_and(|mld| mld.core_ms.is_some() && mld.compositor_p95_ms.is_some())
    );
    records_side_change(&mut app);
    let running = game(&mut app);
    command(
        &mut running.core,
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_aperture".into(),
                value: "active".into(),
            },
        }),
    );
    command(&mut running.core, Command::RunField);
    app.refresh_game();
    assert_eq!(
        app.presenter.picture.as_ref().unwrap().as_frame().height,
        224
    );
    app.close().unwrap();

    let staged = crate::launch::mld::stage_authored(
        &app.config.settings,
        &app.folders,
        &top_content::Source::file(crate::launch::mld::PLAYER),
        Some(top_session::CdRegion::Usa),
    )
    .unwrap();
    app.finish_open(Ok(staged)).unwrap();
    let player = game(&mut app);
    command(&mut player.core, Command::UserPause);
    command(&mut player.core, Command::RunField);
    assert!(player.no_disc);
    assert_eq!(
        player.core.runtime.status().cd_tray.unwrap().state(),
        (false, 0, 0)
    );
    assert!(player.core.runtime.status().mld.unwrap().fault.is_none());
    app.close().unwrap();
}

#[test]
fn nec_pac_fixture_uses_the_ld_rom2_library_and_bios_route() {
    let root = mld_scratch();
    let path = root.path().join("nec.mmi");
    let spec = MmiSpec::ldrom2();
    write_mmi_to_path(&path, &spec).unwrap();
    let scanned =
        crate::library::scan(&[root.path().to_path_buf()], &AtomicBool::new(false)).unwrap();
    let [row] = &scanned.games[..] else {
        panic!("expected one MMI");
    };
    assert_eq!(row.disc, Some(crate::library::ListedDisc::PceLd));
    assert_eq!(row.title(), spec.title);

    let data = root.path().join("data");
    let app = desktop(&data);
    let source = top_content::Source::file(&path);
    let refusal = app.stage(source).err().unwrap();
    assert!(refusal.problem.firmware);
    assert_eq!(
        refusal.problem.firmware_system,
        Some(top_ui::game_list::System::PcEngineLd)
    );
    assert!(!data.join("Cache/ld-rom2").exists());
}
