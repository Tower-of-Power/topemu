// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::library::ListedDisc;
use std::sync::atomic::AtomicBool;
use top_content::DiscFamily;

#[path = "../../../../testroms/ngcd/boot_volume.rs"]
mod boot_volume;

#[test]
fn library_and_open_share_disc_evidence_and_explicit_retry() {
    let scratch = Scratch::new("ngcd-disc-evidence");
    let mut sectors = boot_volume::boot_volume();
    let ngcd = write(&scratch.0, "One.iso", sectors.as_flattened());
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    let dual = write(&scratch.0, "Both.iso", sectors.as_flattened());
    sectors[boot_volume::IPL].fill(0);
    let sega = write(&scratch.0, "Sega.iso", sectors.as_flattened());
    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    assert_eq!(scan.games.len(), 3);
    assert!(
        scan.games
            .iter()
            .any(|row| row.source.path == sega && row.disc == Some(ListedDisc::MegaCd))
    );
    let listed = scan
        .games
        .iter()
        .find(|row| row.source.path == ngcd)
        .unwrap();
    assert_eq!(listed.disc, Some(ListedDisc::NeoGeoCd));
    assert!(
        scan.games
            .iter()
            .any(|row| row.source.path == dual && row.disc == Some(ListedDisc::Ambiguous))
    );

    let mut app = desktop(&scratch.0.join("config"));
    let refusal = app.stage(top_content::Source::file(&ngcd)).err().unwrap();
    assert!(
        refusal
            .key
            .as_deref()
            .is_some_and(|key| key.starts_with("ngcd-disc-"))
    );
    assert!(refusal.problem.summary.contains("TOP-SP1"));
    let refusal = app.stage(top_content::Source::file(&sega)).err().unwrap();
    assert!(!refusal.problem.firmware);
    assert!(refusal.problem.summary.contains("Mega CD"));
    app.open(&dual).unwrap();
    let (source, imported, problem) = app.disc_prompt.take().unwrap();
    assert!(problem.summary.contains("both Sega and Neo Geo CD"));
    app.request_ngcd(Some((source, imported, DiscFamily::NeoGeoCd)));
    wait_for("explicitly selected disc", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(app.disc_prompt.is_none());
    assert!(app.dialog.as_ref().unwrap().lines[0].contains("TOP-SP1"));
}

fn write_opera_test_label(sector: &mut [u8; 2048], total_blocks: u32, root_block: u32) {
    use top_content::operafs;

    sector.fill(0);
    sector[0x00] = operafs::LABEL_RECORD_TYPE;
    sector[0x01..0x06].copy_from_slice(&operafs::LABEL_SYNC);
    sector[0x06] = operafs::LABEL_VERSION;
    sector[0x28..0x2E].copy_from_slice(b"CD-ROM");
    sector[0x48..0x4C].copy_from_slice(&0x003D_0003_u32.to_be_bytes());
    sector[0x4C..0x50].copy_from_slice(&operafs::VOLUME_BLOCK_BYTES.to_be_bytes());
    sector[0x50..0x54].copy_from_slice(&total_blocks.to_be_bytes());
    sector[0x54..0x58].copy_from_slice(&1_u32.to_be_bytes());
    sector[0x58..0x5C].copy_from_slice(&1_u32.to_be_bytes());
    sector[0x5C..0x60].copy_from_slice(&operafs::VOLUME_BLOCK_BYTES.to_be_bytes());
    sector[0x60..0x64].copy_from_slice(&0_u32.to_be_bytes());
    sector[0x64..0x68].copy_from_slice(&root_block.to_be_bytes());
}

fn write_opera_empty_root(sector: &mut [u8; 2048]) {
    let header_len = u32::try_from(top_content::operafs::DIR_HEADER_BYTES).unwrap();
    sector.fill(0);
    sector[0x00..0x04].copy_from_slice(&(-1_i32).to_be_bytes());
    sector[0x04..0x08].copy_from_slice(&(-1_i32).to_be_bytes());
    sector[0x0C..0x10].copy_from_slice(&header_len.to_be_bytes());
    sector[0x10..0x14].copy_from_slice(&header_len.to_be_bytes());
}

#[test]
fn tdo_and_three_way_ambiguity_surface_cleanly_in_library_and_open() {
    let scratch = Scratch::new("tdo-three-way-ambiguity");

    let mut tdo_sectors = vec![[0u8; 2048]; 16];
    write_opera_test_label(&mut tdo_sectors[0], 16, 1);
    write_opera_empty_root(&mut tdo_sectors[1]);
    let tdo_iso = write(&scratch.0, "Opera.iso", tdo_sectors.as_flattened());
    write(&scratch.0, "track.bin", tdo_sectors.as_flattened());
    let tdo_cue = write(
        &scratch.0,
        "Second Opera.cue",
        b"FILE \"track.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    );

    let mut triple_sectors = boot_volume::boot_volume();
    triple_sectors.resize(240, [0u8; 2048]);
    triple_sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    write_opera_test_label(&mut triple_sectors[225], 240, 226);
    write_opera_empty_root(&mut triple_sectors[226]);
    let triple_iso = write(&scratch.0, "Triple.iso", triple_sectors.as_flattened());

    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    assert!(
        scan.games
            .iter()
            .any(|row| row.source.path == tdo_iso && row.disc == Some(ListedDisc::Tdo))
    );
    assert!(
        scan.games
            .iter()
            .any(|row| row.source.path == triple_iso && row.disc == Some(ListedDisc::Ambiguous))
    );

    let mut app = desktop(&scratch.0.join("config"));
    let tdo_refusal = app
        .stage(top_content::Source::file(&tdo_iso))
        .err()
        .unwrap();
    assert_eq!(
        tdo_refusal.problem.firmware_system,
        Some(top_ui::game_list::System::Tdo)
    );
    assert!(tdo_refusal.problem.summary.contains("3DO System ROM1"));
    for (path, title) in [(&tdo_iso, "Opera"), (&tdo_cue, "Second Opera")] {
        let row = scan
            .games
            .iter()
            .find(|row| &row.source.path == path)
            .unwrap();
        assert_eq!(row.disc, Some(ListedDisc::Tdo));
        assert_eq!(row.title(), title);
        assert_eq!(row.details.header_name.as_deref(), Some("CD-ROM"));
    }
    let game_key = tdo_refusal.key.as_deref().unwrap();
    assert!(crate::launch::tdo::game_key(game_key));
    let probe = crate::launch::ngcd::probe(
        &tdo_iso,
        &top_content::ImportOptions::new(),
        &crate::launch::ngcd::stream_options(&app.folders, &app.config.settings),
    )
    .unwrap();
    assert_eq!(crate::launch::tdo::disc_key(&probe.disc), game_key);

    app.open(&triple_iso).unwrap();
    let (source, imported, problem) = app.disc_prompt.take().unwrap();
    assert!(problem.summary.contains("Sega, Neo Geo CD, and 3DO"));
    app.request_ngcd(Some((source, imported, DiscFamily::Tdo)));
    wait_for("explicit 3DO selection refusal", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(app.disc_prompt.is_none());
    assert!(app.dialog.as_ref().unwrap().lines[0].contains("3DO System ROM1"));
}

#[test]
fn x32cd_refusal_retries_an_ambiguous_disc_as_mega_cd_and_saves_the_choice() {
    use crate::disc_target::Member;

    let scratch = Scratch::new("x32cd-refusal-retry");
    let mut sectors = boot_volume::boot_volume();
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    sectors[0][0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    let dual = write(&scratch.0, "Both.iso", sectors.as_flattened());
    let config_dir = scratch.0.join("config");
    let mut app = desktop(&config_dir);

    app.open(&dual).unwrap();
    let choose_sega = |app: &mut Desktop| {
        let (source, imported, _) = app.disc_prompt.take().unwrap();
        app.request_ngcd(Some((source, imported, DiscFamily::Sega)));
        wait_for("32X CD refusal", || {
            app.poll_load();
            app.loading.is_none()
        });
    };
    choose_sega(&mut app);
    let dialog = app.dialog.as_ref().unwrap();
    assert_eq!(
        dialog.lines[0],
        "Choose Mega CD BIOS · USA in Settings → BIOS."
    );
    assert!(dialog.mega_cd_retry.is_none());

    let cd_bios = write(&scratch.0, "cd-bios.bin", &[0]);
    crate::bios::set_path(&mut app.config.settings, "mega_cd_usa", cd_bios.to_str());
    app.open(&dual).unwrap();
    choose_sega(&mut app);
    let dialog = app.dialog.as_ref().unwrap();
    assert!(dialog.lines[0].contains("could not use the selected Mega CD BIOS"));
    assert!(dialog.mega_cd_retry.is_none());

    fs::write(&cd_bios, crate::launch::no_disc_tests::stand_in()).unwrap();
    app.open(&dual).unwrap();
    choose_sega(&mut app);
    let dialog = app.dialog.as_ref().unwrap();
    assert!(dialog.mega_cd_retry.is_some());
    assert_eq!(
        dialog.lines[1],
        "Starting as Mega CD also saves it as the system for this disc or playlist."
    );

    let mut time = 0.;
    render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    let tree = render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    render_ngcd_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Start as Mega CD"),
        None,
    );
    wait_for("Mega CD retry", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(app.disc_prompt.is_none());
    assert!(app.dialog.is_none());
    assert!(!game(&mut app).cd.as_ref().unwrap().x32cd);
    let member = Member::new(
        &fs::canonicalize(&dual).unwrap(),
        Some(top_content::SegaDiscTargetHint::X32Cd),
    );
    assert!(!member.is_32x_cd(&app.config.settings));
    drop(app);
    let reopened = desktop(&config_dir);
    assert!(!member.is_32x_cd(&reopened.config.settings));
}

fn render_ngcd_ui(
    app: &mut Desktop,
    time: &mut f64,
    events: Vec<top_ui::UiEvent>,
    picture: Option<&str>,
) -> top_ui::accesskit::TreeUpdate {
    let size = [1152, 720];
    let (mut frame, _, _) = app.layout(
        top_ui::UiInput {
            time: *time,
            size,
            scale: 1.,
            focused: true,
        },
        false,
        events,
    );
    *time += 0.1;
    let tree = frame.accessibility.take().unwrap();
    frame.textures.clear();
    if let Some((name, dir)) = picture
        .zip(std::env::var_os("TOP_NGCD_UI_DUMP").or_else(|| std::env::var_os("TOP_UI_DUMP")))
    {
        let mut reference = Presenter::new(top_gfx::reference::Reference::default());
        app.bridge.reset_device(&mut reference.painter);
        let (frame, _, _) = app.layout(
            top_ui::UiInput {
                time: *time,
                size,
                scale: 1.,
                focused: true,
            },
            false,
            Vec::new(),
        );
        *time += 0.1;
        reference
            .draw(size, None, frame, Vsync::Off, None, None)
            .unwrap();
        fs::write(
            PathBuf::from(dir).join(name),
            reference.screenshot_png().unwrap(),
        )
        .unwrap();
    }
    tree
}

#[test]
fn ngcd_settings_and_firmware_refusal_render_offscreen() {
    let root = Scratch::new("ngcd-settings");
    let mut app = desktop(&root.0);
    app.audience = Audience::Developer;
    let mut time = 0.;
    let tree = render_ngcd_ui(&mut app, &mut time, Vec::new(), None::<&str>);
    render_ngcd_ui(&mut app, &mut time, sms_ui_click(&tree, "Settings"), None);
    let tree = render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    render_ngcd_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Open settings…"),
        None,
    );
    // The window's pages follow the click. egui measures them on the first
    // pass and shows them on the second.
    render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    let tree = render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    render_ngcd_ui(&mut app, &mut time, sms_ui_click(&tree, "Neo Geo CD"), None);
    let tree = render_ngcd_ui(
        &mut app,
        &mut time,
        Vec::new(),
        Some("neo-geo-cd-settings.png"),
    );
    for label in [
        "Console model",
        "BIOS",
        "Region",
        "Run-ahead",
        "CD speed",
        "Copy protection",
    ] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label().or(node.value()) == Some(label)),
            "{label}"
        );
    }

    let mut app = desktop(&root.0);
    let mut sectors = boot_volume::boot_volume();
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    let dual = write(&root.0, "Both.iso", sectors.as_flattened());
    app.open(&dual).unwrap();
    render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    let tree = render_ngcd_ui(
        &mut app,
        &mut time,
        Vec::new(),
        Some("neo-geo-cd-choose-system.png"),
    );
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Neo Geo CD"))
    );

    let mut app = desktop(&root.0);
    app.request_ngcd(None);
    wait_for("missing player firmware", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(app.game.is_none());
    render_ngcd_ui(&mut app, &mut time, Vec::new(), None);
    let tree = render_ngcd_ui(
        &mut app,
        &mut time,
        Vec::new(),
        Some("neo-geo-cd-missing-bios.png"),
    );
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Open BIOS settings"))
    );
}

#[test]
fn private_ngcd_desktop_smoke() {
    let Some(disc) = std::env::var_os("TOP_NGCD_SMOKE_DISC").map(PathBuf::from) else {
        return;
    };
    let bios = std::env::var("TOP_NGCD_SMOKE_BIOS").unwrap();
    let smoke_dir = std::env::var_os("TOP_NGCD_SMOKE_DIR")
        .map(PathBuf::from)
        .unwrap();
    let root = Scratch::new("ngcd-smoke");
    let mut app = desktop_with_input(&root.0, smoke_pad());
    app.config
        .settings
        .bios
        .insert("folder".into(), bios.into());
    app.config
        .settings
        .options
        .insert("ngcd_model".into(), "front".into());
    app.config
        .settings
        .options
        .insert("rewind_enabled".into(), "false".into());
    app.config
        .settings
        .content_paths
        .push(disc.parent().unwrap().into());
    app.config.settings.bios.insert(
        "ngcd-zoom".into(),
        root.0
            .join("missing/000-lo.lo")
            .display()
            .to_string()
            .into(),
    );
    let refusal = app.stage(top_content::Source::file(&disc)).err().unwrap();
    assert!(refusal.problem.summary.contains("000-lo.lo"));
    app.config.settings.bios.remove("ngcd-zoom");
    app.request_ngcd(None);
    wait_for("empty Neo Geo CD player", || {
        app.poll_load();
        app.loading.is_none()
    });
    let player = app.game.as_mut().expect("empty player");
    assert!(player.ngcd && player.no_disc);
    let card = player.files.save.clone();
    command(&mut player.core, Command::UserPause);
    command(&mut player.core, Command::RunField);
    assert_eq!(player.core.runtime.status().cd_tray.unwrap().image_count, 0);
    app.close().unwrap();
    app.scan();
    wait_for("Neo Geo CD library scan", || {
        app.poll_choices();
        !app.library.scanning()
    });
    app.shell.library.view.system = top_ui::game_list::System::NeoGeoCd;
    let (id, row) = app
        .library
        .listed()
        .into_iter()
        .find(|(_, row)| row.source.path == disc)
        .unwrap();
    assert!(matches!(row.disc, Some(ListedDisc::NeoGeoCd)));
    pass_smoke(&mut app);
    assert!(app.shell.library.visible_games().contains(&id));
    app.launch(id);
    wait_for("Neo Geo CD launch", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(
        app.game.as_ref().is_some_and(|game| game.ngcd),
        "{:?}",
        app.dialog.as_ref().map(|d| &d.lines)
    );
    assert_eq!(app.game.as_ref().unwrap().files.save, card);
    command(&mut app.game.as_mut().unwrap().core, Command::UserPause);
    let field_ticks = top_core::ngcd::NgcdTimebase::FIELD;
    for target in [1340, 2080, 2550, 2800, 2880, 3000] {
        let running = app.game.as_mut().unwrap();
        let current = running.core.runtime.status().cut.edge / field_ticks;
        for _ in current..target {
            command(&mut running.core, Command::RunField);
        }
        let status = running.core.runtime.status();
        assert_eq!(status.cut.edge / field_ticks, target);
        eprintln!("NGCD smoke: field {target}, digests {:?}", status.digests);
        assert!(status.slot_ready && status.digests.is_some());
        app.refresh_game();
        fs::write(
            smoke_dir.join(format!("field-{target}.png")),
            app.presenter.capture_png().unwrap(),
        )
        .unwrap();
    }
    let running = app.game.as_mut().unwrap();
    let state_bytes = state(&mut running.core);
    command(&mut running.core, Command::RunField);
    command(&mut running.core, Command::Load(state_bytes));
    assert_eq!(running.core.runtime.status().cut.edge / field_ticks, 3000);
    assert!(running.files.save.with_extension("srm.lock").exists());
    app.close().unwrap();
}

fn smoke_pad() -> input::ScriptedInput {
    let start = input::Control::Gamepad(0, input::Button::Start);
    let fire = input::Control::Gamepad(0, input::Button::B);
    let left = input::Control::Gamepad(0, input::Button::Left);
    let mut pad = input::ScriptedInput::default();
    for (field, control, pressed) in [
        (550, start, true),
        (556, start, false),
        (850, start, true),
        (856, start, false),
        (1800, start, true),
        (1806, start, false),
        (2050, start, true),
        (2056, start, false),
        (2200, fire, true),
        (2206, fire, false),
        (2320, fire, true),
        (2326, fire, false),
        (2440, fire, true),
        (2446, fire, false),
        (2560, fire, true),
        (2566, fire, false),
        (2680, fire, true),
        (2686, fire, false),
        (2810, left, true),
        (2840, left, false),
        (2850, fire, true),
        (2856, fire, false),
        (2940, fire, true),
        (2946, fire, false),
    ] {
        pad.push(field, input::ControlChange { control, pressed });
    }
    pad
}

fn pass_smoke<I: input::InputProvider + Clone + 'static>(app: &mut Desktop<I>) {
    let (mut frame, _, _) = app.layout(
        top_ui::UiInput {
            size: [1152, 720],
            scale: 1.,
            time: 0.,
            focused: true,
        },
        false,
        Vec::new(),
    );
    frame.textures.clear();
}

#[test]
fn ngcd_universe_card_prep_guards_and_completion_notices() {
    use top_content::firmware::ngcd::{Board, Profile, Region};

    let root = Scratch::new("ngcd-card-prep");
    let saves = root.0.join("saves");
    let cdz_jp = Profile {
        board: Board::Cdz,
        region: Region::Japan,
    };
    assert!(top_runtime::ngcd_card_is_blank(&saves, cdz_jp).unwrap());

    let mut prepared = [0u8; top_core::ngcd::CARD_LEN];
    prepared[2] = 0x02;
    let card_path =
        top_runtime::save_prepared_ngcd_card_if_blank(&saves, cdz_jp, &prepared).unwrap();
    assert_eq!(
        card_path.file_name().and_then(|name| name.to_str()),
        Some("ngcd-cdz-jp.srm")
    );
    assert!(!top_runtime::ngcd_card_is_blank(&saves, cdz_jp).unwrap());
    let refused =
        top_runtime::save_prepared_ngcd_card_if_blank(&saves, cdz_jp, &prepared).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);

    let mut app = desktop(&root.0.join("config"));
    app.config
        .settings
        .options
        .insert("ngcd_model".into(), "cdz".into());
    app.config
        .settings
        .options
        .insert("ngcd_bios".into(), "universe".into());
    let bios_dir = root.0.join("empty-bios");
    fs::create_dir_all(&bios_dir).unwrap();
    let staged = launch::ngcd::stage_universe_card_prep(
        &app.config.settings,
        "",
        &bios_dir,
        root.0.join("fresh-saves"),
    );
    assert!(staged.is_err());

    // Refuse duplicate start while a preparation job is in flight.
    let (tx, rx) = mpsc::channel();
    app.ngcd_card_prep = Some(rx);
    app.settings_edit(SettingsEdit::PrepareNgcdUniverseCard, &[]);
    assert!(
        app.notice
            .as_ref()
            .is_some_and(|(msg, _)| msg.contains("already in progress"))
    );

    // Delivering success clears the job and reports the prepared card name.
    tx.send(Ok(card_path)).unwrap();
    assert!(app.poll_choices());
    assert!(app.ngcd_card_prep.is_none());
    assert!(app.notice.as_ref().is_some_and(|(msg, _)| {
        msg.contains("ngcd-cdz-jp.srm") && msg.contains("Universe BIOS on CDZ")
    }));

    // Delivering an error clears the job and reports the failure message.
    let (tx, rx) = mpsc::channel();
    app.ngcd_card_prep = Some(rx);
    tx.send(Err("card was modified".into())).unwrap();
    assert!(app.poll_choices());
    assert!(app.ngcd_card_prep.is_none());
    assert!(
        app.notice
            .as_ref()
            .is_some_and(|(msg, _)| msg.contains("card was modified"))
    );

    // Dropping the worker channel clears the job and reports an unexpected stop.
    let (tx, rx) = mpsc::channel();
    app.ngcd_card_prep = Some(rx);
    drop(tx);
    assert!(app.poll_choices());
    assert!(app.ngcd_card_prep.is_none());
    assert!(
        app.notice
            .as_ref()
            .is_some_and(|(msg, _)| msg.contains("stopped unexpectedly"))
    );
}

#[path = "../../../../testroms/disc/chd_fixture.rs"]
mod chd_fixture;

fn write_disc_formats(
    dir: &Path,
    name: &str,
    tracks: &[Option<&[[u8; 2048]]>],
) -> [std::path::PathBuf; 2] {
    use std::fmt::Write as _;

    const UNIT: usize = 2448;
    let mut cue_text = String::new();
    let mut metadata = Vec::new();
    let mut chd_data = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        let number = index + 1;
        let member = format!("{name}-{number}.bin");
        let (cue_kind, chd_kind, frames) = if let Some(data) = track {
            write(dir, &member, data.as_flattened());
            for block in *data {
                chd_data.extend_from_slice(block);
                chd_data.resize(chd_data.len() + UNIT - 2048, 0);
            }
            ("MODE1/2048", "MODE1", data.len())
        } else {
            write(dir, &member, &[0; 2352 * 4]);
            chd_data.resize(chd_data.len() + UNIT * 4, 0);
            ("AUDIO", "AUDIO", 4)
        };
        let padding = frames.next_multiple_of(4) - frames;
        chd_data.resize(chd_data.len() + padding * UNIT, 0);
        writeln!(
            cue_text,
            "FILE \"{member}\" BINARY\nTRACK {number:02} {cue_kind}\nINDEX 01 00:00:00",
        )
        .unwrap();
        metadata.push(format!(
            "TRACK:{number} TYPE:{chd_kind} SUBTYPE:NONE FRAMES:{frames} PREGAP:0 PGTYPE:{chd_kind} PGSUB:NONE POSTGAP:0"
        ));
    }
    let cue = write(dir, &format!("{name}.cue"), cue_text.as_bytes());
    let chd = dir.join(format!("{name}.chd"));
    let metadata = metadata.iter().map(String::as_str).collect::<Vec<_>>();
    chd_fixture::synthetic_with_data(&chd, &metadata, &chd_data);
    [cue, chd]
}

#[test]
fn pce_disc_scan_and_launch_match_resident_cue_streaming_cue_and_chd() {
    use top_content::{DiscIdentification, ImportOptions};

    let scratch = Scratch::new("pce-disc-evidence");
    let mut pce = [[0; 2048]; 4];
    pce[1][32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let mut wrong = pce;
    wrong[1][32] = b'p';
    let mut sega = [[0; 2048]; 4];
    sega[0][..14].copy_from_slice(b"SEGADISCSYSTEM");

    let cases: [(_, &[_], _, _); 6] = [
        (
            "Mixed",
            &[None, Some(pce.as_slice())],
            DiscIdentification::Identified(DiscFamily::PceCd),
            Some(ListedDisc::PceCd),
        ),
        (
            "Later",
            &[
                Some(sega.as_slice()),
                Some(wrong.as_slice()),
                Some(pce.as_slice()),
            ],
            DiscIdentification::Identified(DiscFamily::PceCd),
            Some(ListedDisc::PceCd),
        ),
        ("Audio", &[None], DiscIdentification::AudioOnly, None),
        (
            "Short",
            &[None, Some(&pce[..1])],
            DiscIdentification::Unidentified,
            None,
        ),
        (
            "Malformed",
            &[None, Some(wrong.as_slice())],
            DiscIdentification::Unidentified,
            None,
        ),
        (
            "Bounded",
            &[Some(&sega[..1]), Some(&pce[1..2])],
            DiscIdentification::Unidentified,
            None,
        ),
    ];
    let fixtures = cases.map(|(name, tracks, identification, listed)| {
        (
            write_disc_formats(&scratch.0, name, tracks),
            identification,
            listed,
        )
    });
    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    let app = desktop(&scratch.0.join("config"));
    let options = ImportOptions::new();
    assert_eq!(
        top_content::identify_disc(None).unwrap().identification,
        DiscIdentification::Empty,
    );
    for ([cue, chd], identification, listed) in fixtures {
        let resident = top_content::import_cue(&cue, &options).unwrap();
        if cue.ends_with("Mixed.cue") {
            let hash = sha1::digest::Output::<sha1::Sha1>::from(resident.pce_cd_sha1().unwrap());
            assert_eq!(
                format!("{hash:x}"),
                "c26684172a170ac39a580c75a84b93664500a785"
            );
        }
        let evidence = top_content::identify_disc(Some(&resident)).unwrap();
        assert_eq!(evidence.identification, identification);
        for path in [cue, chd] {
            let scanned = scan.games.iter().find(|row| row.source.path == path);
            assert_eq!(scanned.and_then(|row| row.disc), listed, "{path:?}");
            let probe = top_content::probe_disc_file(&path, &options).unwrap();
            assert_eq!(probe.evidence, evidence, "{path:?}");
            let refusal = app.stage(top_content::Source::file(&path)).err().unwrap();
            if identification == DiscIdentification::Identified(DiscFamily::PceCd) {
                // No System Card is at hand, so the disc asks for one.
                assert!(refusal.problem.firmware, "{}", refusal.problem.summary);
                assert!(refusal.disc_choice.is_none());
                let hash =
                    sha1::digest::Output::<sha1::Sha1>::from(resident.pce_cd_sha1().unwrap());
                assert_eq!(refusal.key, Some(format!("pcecd-{hash:x}")));
            } else {
                assert_eq!(refusal.disc_choice.unwrap().probe.evidence, evidence);
            }
        }
    }

    for path in write_disc_formats(&scratch.0, "Empty", &[Some(&[])]) {
        assert!(top_content::probe_disc_file(&path, &options).is_err());
        let refusal = app.stage(top_content::Source::file(&path)).err().unwrap();
        assert!(refusal.disc_choice.is_none());
    }
}

#[test]
fn four_way_disc_collision_lists_every_candidate_and_retries_as_pce() {
    use top_content::{DiscCandidates, DiscIdentification};

    let scratch = Scratch::new("pce-four-way-ambiguity");
    let mut sectors = boot_volume::boot_volume();
    sectors.resize(240, [0; 2048]);
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    sectors[1][32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    write_opera_test_label(&mut sectors[225], 240, 226);
    write_opera_empty_root(&mut sectors[226]);
    let paths = write_disc_formats(&scratch.0, "Collision", &[Some(&sectors)]);
    let candidates = DiscCandidates::from_slice(&[
        DiscFamily::Sega,
        DiscFamily::NeoGeoCd,
        DiscFamily::Tdo,
        DiscFamily::PceCd,
    ]);
    let expected = DiscIdentification::Ambiguous { candidates };
    let resident = top_content::import_cue(&paths[0], &top_content::ImportOptions::new()).unwrap();
    assert_eq!(
        top_content::identify_disc(Some(&resident))
            .unwrap()
            .identification,
        expected
    );
    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    let app = desktop(&scratch.0.join("config"));
    for path in paths {
        assert!(
            scan.games
                .iter()
                .any(|row| row.source.path == path && row.disc == Some(ListedDisc::Ambiguous))
        );
        let source = top_content::Source::file(path);
        let identities = || {
            let folder = crate::launch::ngcd::stream_options(&app.folders, &app.config.settings);
            std::fs::read_dir(folder.cache_dir.unwrap()).map_or(0, Iterator::count)
        };
        let hashed = identities();
        let refusal = app.stage(&source).err().unwrap();
        // The question comes from bounded reads; the image is not hashed yet.
        assert_eq!(identities(), hashed);
        for candidate in &candidates {
            assert!(refusal.problem.summary.contains(candidate.label()));
        }
        let choice = refusal.disc_choice.map(|choice| *choice).unwrap();
        assert_eq!(choice.probe.evidence.identification, expected);
        let refusal = crate::launch::stage_selected_disc(
            &app.config.settings,
            &app.folders,
            &source,
            Some(choice),
            DiscFamily::PceCd,
            &crate::load_trace::Trace::default(),
        )
        .err()
        .unwrap();
        assert!(refusal.problem.firmware, "{}", refusal.problem.summary);
        assert!(identities() > hashed);
    }
}

/// #2130. The dialog edits the entry the launch reads.
#[test]
fn library_settings_are_stored_under_the_key_the_launch_reads() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    fs::create_dir(&roms).unwrap();
    let mut neo = vec![0; 4096 + 0x2_0000];
    neo[..4].copy_from_slice(b"NEO\x01");
    neo[4..8].copy_from_slice(&0x2_0000_u32.to_le_bytes());
    let mut opera = vec![[0; 2048]; 16];
    write_opera_test_label(&mut opera[0], 16, 1);
    write_opera_empty_root(&mut opera[1]);
    let mut pce = [[0; 2048]; 4];
    pce[1][32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let [pce_cue, _] = write_disc_formats(&roms, "pce", &[None, Some(pce.as_slice())]);
    let ngcd = boot_volume::boot_volume();
    let cases = [
        (write(&roms, "set.neo", &neo), None),
        (write(&roms, "md.md", &synthetic_cartridge()), None),
        (write(&roms, "sms.sms", &eight_bit_cart(4, &[0x76])), None),
        (write(&roms, "raw.a26", &[0xea; 4096]), None),
        (write(&roms, "raw.a52", &[0xea; 0x4000]), None),
        (write(&roms, "raw.pce", &[0xea; 0x2000]), None),
        (
            write(&roms, "ngcd.iso", ngcd.as_flattened()),
            Some(ListedDisc::NeoGeoCd),
        ),
        (
            write(&roms, "tdo.iso", opera.as_flattened()),
            Some(ListedDisc::Tdo),
        ),
        (pce_cue, Some(ListedDisc::PceCd)),
        (write(&roms, "demo.ex", b"HuEXE001"), Some(ListedDisc::PcFx)),
    ];
    let app = desktop(&dir.path().join("config"));
    for (path, disc) in cases {
        let source = top_content::Source::file(&path);
        let launched = match app.stage(&source) {
            Ok(staged) => Some(staged.key),
            Err(refusal) => refusal.key,
        };
        let (console, _) =
            crate::launch::settings_key(&app.config.settings, &app.folders, source, disc).unwrap();
        assert_eq!(Some(console.key), launched, "{}", path.display());
    }
}

#[test]
fn an_unreadable_3do_directory_is_explained_once() {
    let scratch = Scratch::new("tdo-repeated-reason");
    let mut sectors = vec![[0; 2048]; 240];
    // Two label copies, and a root whose header points past its block.
    write_opera_test_label(&mut sectors[0], 240, 1);
    write_opera_test_label(&mut sectors[225], 240, 1);
    write_opera_empty_root(&mut sectors[1]);
    sectors[1][0x0c..0x10].copy_from_slice(&u32::MAX.to_be_bytes());
    let [cue, _] = write_disc_formats(&scratch.0, "Broken", &[Some(&sectors)]);
    let app = desktop(&scratch.0.join("config"));
    let refusal = app.stage(top_content::Source::file(cue)).err().unwrap();
    let choice = refusal.disc_choice.unwrap();
    assert_eq!(choice.probe.evidence.opera.diagnostics.len(), 2);
    assert_eq!(
        refusal.problem.detail,
        "The 3DO file list on this disc could not be read.\n\
         3DO Opera directory block 0 has a malformed header."
    );
}
