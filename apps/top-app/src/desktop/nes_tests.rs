// SPDX-License-Identifier: MPL-2.0
//! Desktop integration tests for NES / Famicom (`#690`):
//! single `"NES / Famicom"` library entry with console & region badges,
//! staged loader + typed ambiguity dialog preserving running sessions on cancel,
//! live-applying settings (palette/`.pal`, 8-line default crop, NTSC filter,
//! region, power-on RAM, input mapping), and session+runtime ADR-0005 integrity
//! gate enforcement.

use super::*;
use crate::GameRuntime;
use top_content::{Family, Source};
use top_host_api::{HostEvent, HostEventKind, OptionSet};
use top_runtime::nes::{NesBoardAmbiguity, NesBoardChoice};
use top_session::{
    NES_ASPECT_KEY, NES_CONSOLE_KEY, NES_EXPANSION_AUDIO_MOD_KEY, NES_JOYPAD, NES_NTSC_FILTER_KEY,
    NES_OVERSCAN_CROP_KEY, NES_PALETTE_FILE_KEY, NES_PALETTE_KEY, NES_PORT1_KEY, NES_PORT2_KEY,
    NES_POWER_ON_RAM_KEY, NES_REGION_KEY, NES_RUN_AHEAD_KEY, NES_ZAPPER,
};
use top_ui::{Key, Modifiers, UiEvent, game_list::System};

fn synthetic_nes_rom(
    mapper: u8,
    prg_banks: u8,
    chr_banks: u8,
    nes2: bool,
    timing: u8,
    expansion_device: u8,
) -> Vec<u8> {
    let mut rom =
        vec![0xeau8; 16 + usize::from(prg_banks) * 16_384 + usize::from(chr_banks) * 8_192];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = prg_banks;
    rom[5] = chr_banks;
    rom[6] = (mapper & 0x0f) << 4;
    rom[7] = (mapper & 0xf0) | if nes2 { 0x08 } else { 0x00 };
    if nes2 {
        rom[12] = timing;
        rom[15] = expansion_device;
    }
    let prg_len = usize::from(prg_banks) * 16_384;
    rom[16] = 0x4c;
    rom[17] = 0x00;
    rom[18] = 0xc0;
    rom[16 + prg_len - 4] = 0x00;
    rom[16 + prg_len - 3] = 0xc0;
    rom
}

#[test]
fn nes_library_entry_and_console_region_badges() {
    let scratch = Scratch::new("nes-library-badges");
    let media = scratch.0.join("media");
    fs::create_dir(&media).unwrap();

    // One NROM (NTSC NES-001), one MMC1 (PAL NES), one MMC3 (Famicom), one Dendy.
    let nrom = synthetic_nes_rom(0, 1, 1, true, 0, 0);
    let mmc1_pal = synthetic_nes_rom(1, 2, 1, true, 1, 0);
    let mmc3_fc = synthetic_nes_rom(4, 2, 1, true, 0, 0x03); // Famicom-only expansion device
    let dendy = synthetic_nes_rom(0, 1, 1, true, 3, 0);

    let _ = write(&media, "demo_nrom.nes", &nrom);
    let _ = write(&media, "demo_mmc1_pal.nes", &mmc1_pal);
    let _ = write(&media, "demo_mmc3_fc.nes", &mmc3_fc);
    let _ = write(&media, "demo_dendy.nes", &dendy);

    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.content_paths.push(media);
    app.scan();
    wait_for("NES library scan", || app.library.poll());
    app.publish_library();

    let listed = app.library.listed();
    assert_eq!(listed.len(), 4);
    for (_, entry) in &listed {
        assert_eq!(entry.family, Some(Family::Nes));
    }

    // Single library shelf "NES / Famicom" with original "NES" mark (zero trade dress).
    assert_eq!(Family::Nes.system(), System::Nes);
    assert_eq!(System::Nes.info().short, "NES / Famicom");
    assert_eq!(System::Nes.info().mark, "NES");

    let by_name = |name: &str| {
        listed
            .iter()
            .find(|(_, e)| e.source.path.file_name().and_then(|n| n.to_str()) == Some(name))
            .unwrap()
            .1
    };
    assert_eq!(
        by_name("demo_nrom.nes").details.console_badge.as_deref(),
        Some("NES-001")
    );
    assert_eq!(by_name("demo_nrom.nes").region.as_deref(), Some("NTSC"));
    assert_eq!(
        by_name("demo_mmc1_pal.nes")
            .details
            .console_badge
            .as_deref(),
        Some("PAL NES")
    );
    assert_eq!(by_name("demo_mmc1_pal.nes").region.as_deref(), Some("PAL"));
    assert_eq!(
        by_name("demo_mmc3_fc.nes").details.console_badge.as_deref(),
        Some("Famicom")
    );
    assert_eq!(
        by_name("demo_dendy.nes").details.console_badge.as_deref(),
        Some("Dendy")
    );
    assert_eq!(by_name("demo_dendy.nes").region.as_deref(), Some("Dendy"));
}

#[test]
fn nes_ambiguous_board_modal_preserves_running_session_on_cancel_and_launches_on_choice() {
    let scratch = Scratch::new("nes-ambiguity");
    let mut app = desktop(&scratch.0.join("config"));

    // Start a clean NROM game first.
    let nrom = synthetic_nes_rom(0, 1, 1, true, 0, 0);
    let running_path = write(&scratch.0, "running.nes", &nrom);
    app.open(&running_path).unwrap();
    settle(&mut app);
    let running_key = game(&mut app).key.clone();
    assert_eq!(game(&mut app).family, Family::Nes);

    // Open an ambiguous legacy iNES 1.0 Mapper 34 ROM -> typed ambiguity modal.
    let m34 = synthetic_nes_rom(34, 2, 0, false, 0, 0);
    let m34_key = game_key(&m34);
    let m34_path = write(&scratch.0, "ambiguous_m34.nes", &m34);
    app.open(&m34_path).unwrap();
    let prompt = app
        .nes_board_prompt
        .as_ref()
        .expect("legacy mapper 34 must prompt for explicit board choice");
    assert!(matches!(
        prompt.1.ambiguity,
        NesBoardAmbiguity::LegacyMapper34 { .. }
    ));
    assert!(app.ui_owns_input());
    assert!(app.host_overlay_open());

    // Cancel via Escape -> preserves the running NROM game untouched.
    pass(&mut app, Vec::new());
    let escape = [true, false].map(|pressed| UiEvent::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    pass(&mut app, escape.to_vec());
    assert!(app.nes_board_prompt.is_none());
    assert_eq!(game(&mut app).key, running_key);

    // Choosing BNROM persists config.game_boards[key] and stages cleanly.
    app.apply_nes_board_choice(&Source::file(&m34_path), &m34_key, NesBoardChoice::Bnrom);
    assert_eq!(
        app.config
            .settings
            .game_boards
            .get(&m34_key)
            .map(String::as_str),
        Some("bnrom")
    );
    let staged = crate::launch::stage_bytes(
        &app.config.settings,
        &app.folders,
        Source::file(&m34_path),
        m34,
        None,
    )
    .unwrap();
    assert_eq!(staged.family, Family::Nes);
    assert!(staged.board.short.contains("BNROM"));
    app.close().unwrap();
}

#[test]
fn nes_live_settings_crop_default_pal_import_and_input_mapping() {
    let scratch = Scratch::new("nes-live-settings");
    let nrom = synthetic_nes_rom(0, 1, 1, true, 0, 0);
    let path = write(&scratch.0, "live.nes", &nrom);
    let key = game_key(&nrom);
    let pal_path = write(&scratch.0, "custom.pal", &[0x44u8; 192]);

    let mut app = desktop(&scratch.0.join("config"));
    let schema = app.options.for_system(System::Nes).schema();
    for live_key in [
        NES_PALETTE_KEY,
        NES_OVERSCAN_CROP_KEY,
        NES_NTSC_FILTER_KEY,
        NES_ASPECT_KEY,
        NES_REGION_KEY,
        NES_CONSOLE_KEY,
        NES_POWER_ON_RAM_KEY,
        NES_RUN_AHEAD_KEY,
        NES_PORT1_KEY,
        NES_PORT2_KEY,
        SHADER_KEY,
    ] {
        let def = schema
            .iter()
            .find(|def| def.key == live_key)
            .unwrap_or_else(|| panic!("missing NES option {live_key}"));
        assert!(!def.takes_effect_on_load, "{live_key} must apply live");
    }
    let crop_def = schema
        .iter()
        .find(|def| def.key == NES_OVERSCAN_CROP_KEY)
        .unwrap();
    assert_eq!(crop_def.default, "ntsc-8");

    // Verify dedicated 2-port NES / Famicom input mapping & profile.
    assert_eq!(
        app.options.resolve(System::Nes).1.layout,
        top_runtime::input::Layout::Nes
    );
    assert_eq!(
        top_runtime::input::Profile::attached(
            top_runtime::input::Layout::Nes,
            Some(NES_JOYPAD),
            false
        ),
        Some(top_runtime::input::Profile::NesPad)
    );

    app.open(&path).unwrap();
    barrier(&mut app);
    assert_eq!(game(&mut app).family, Family::Nes);
    assert_eq!(
        game(&mut app).core.runtime.status().port_one_device,
        Some(NES_JOYPAD)
    );
    assert_eq!(
        game(&mut app).core.runtime.status().port_two_device,
        Some(NES_JOYPAD)
    );

    // Live overscan crop, NTSC filter, palette/.pal import, region, and power-on RAM.
    for (opt_key, value) in [
        (NES_OVERSCAN_CROP_KEY, "off"),
        (NES_NTSC_FILTER_KEY, "composite"),
        (NES_PALETTE_KEY, "pal-v1"),
        (NES_REGION_KEY, "pal"),
        (NES_POWER_ON_RAM_KEY, "all-ff"),
    ] {
        app.apply(SettingsChange {
            game: Some(key.clone()),
            key: opt_key.into(),
            value: Some(value.into()),
            apply: ApplySetting::Live(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: opt_key.into(),
                    value: value.into(),
                },
            }),
        })
        .unwrap();
    }
    // Live .pal import via NES_PALETTE_FILE_KEY sends validated bytes to running session.
    app.apply(SettingsChange {
        game: Some(key.clone()),
        key: NES_PALETTE_FILE_KEY.into(),
        value: Some(pal_path.display().to_string()),
        apply: ApplySetting::NextStart,
    })
    .unwrap();
    barrier(&mut app);
    assert_eq!(game(&mut app).key, key);
    app.close().unwrap();
}

#[test]
fn nes_live_zapper_hot_plug_without_restart() {
    let scratch = Scratch::new("nes-zapper-hot-plug");
    let nrom = synthetic_nes_rom(0, 1, 1, true, 0, 0);
    let path = write(&scratch.0, "zapper.nes", &nrom);
    let key = game_key(&nrom);

    let mut app = desktop(&scratch.0.join("config"));
    app.open(&path).unwrap();
    barrier(&mut app);
    assert_eq!(
        game(&mut app).core.runtime.status().port_two_device,
        Some(NES_JOYPAD)
    );

    for (value, expected) in [("zapper", NES_ZAPPER), ("pad", NES_JOYPAD)] {
        app.apply(SettingsChange {
            game: Some(key.clone()),
            key: NES_PORT2_KEY.into(),
            value: Some(value.into()),
            apply: ApplySetting::Live(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: NES_PORT2_KEY.into(),
                    value: value.into(),
                },
            }),
        })
        .unwrap();
        barrier(&mut app);
        assert_eq!(
            game(&mut app).core.runtime.status().port_two_device,
            Some(expected)
        );
    }
    assert_eq!(game(&mut app).key, key);
    app.close().unwrap();
}

fn send_command_result(
    game: &mut GameRuntime,
    cmd: Command,
) -> Result<top_runtime::Reply, top_runtime::CommandError> {
    let tag = game.send(cmd).unwrap();
    loop {
        let event = game
            .runtime
            .events()
            .recv()
            .expect("core thread closed before replying");
        if let top_runtime::Event::Command { tag: t, result } = event
            && t == tag
        {
            return result;
        }
    }
}

#[test]
fn nes_desktop_integrity_refuses_non_stock_mod_and_headless_shares_staged_loader() {
    let scratch = Scratch::new("nes-integrity-headless");
    let nrom = synthetic_nes_rom(0, 1, 1, true, 0, 0);
    let mmc1 = synthetic_nes_rom(1, 2, 1, true, 0, 0);
    let mmc3 = synthetic_nes_rom(4, 2, 1, true, 0, 0);
    let path = write(&scratch.0, "modded.nes", &nrom);

    // Desktop session booted with non-stock NES-001 expansion audio mod refuses integrity mode.
    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert(NES_EXPANSION_AUDIO_MOD_KEY.into(), "nes001-mod".into());
    app.open(&path).unwrap();
    barrier(&mut app);
    let result = send_command_result(&mut game(&mut app).core, Command::SetIntegrityMode(true));
    assert!(
        result.is_err(),
        "non-stock NES mod must refuse integrity mode"
    );
    app.close().unwrap();

    // Headless launcher opens NROM, MMC1, and MMC3 through the exact same staged loader.
    let config = top_runtime::config::Config::default();
    for (name, bytes) in [("nrom", nrom), ("mmc1", mmc1), ("mmc3", mmc3)] {
        let key = game_key(&bytes);
        let session = crate::launch::nes::headless_session(&config, &key, &bytes)
            .unwrap_or_else(|err| panic!("headless {name} failed: {err}"));
        assert_eq!(session.value(NES_OVERSCAN_CROP_KEY), Some("ntsc-8"));
    }
}

fn synthetic_fds_disk(sides: usize, headered: bool) -> Vec<u8> {
    const SIDE_LEN: usize = 65_500;
    let offset = if headered { 16 } else { 0 };
    let mut image = vec![0u8; offset + sides * SIDE_LEN];
    if headered {
        image[..4].copy_from_slice(b"FDS\x1a");
        image[4] = u8::try_from(sides).expect("bounded FDS sides");
    }
    for (index, side) in image[offset..]
        .as_chunks_mut::<SIDE_LEN>()
        .0
        .iter_mut()
        .enumerate()
    {
        side[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        side[16] = u8::try_from(index).expect("bounded FDS side index");
        side[56] = 2;
    }
    image
}

fn synthetic_qd_disk(sides: usize) -> Vec<u8> {
    const SIDE_LEN: usize = 65_536;
    let mut image = vec![0u8; sides * SIDE_LEN];
    for (index, side) in image.as_chunks_mut::<SIDE_LEN>().0.iter_mut().enumerate() {
        side[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        side[16] = u8::try_from(index).expect("bounded QD side index");
        side[58] = 2;
    }
    image
}

fn synthetic_fds_bios() -> ([u8; top_runtime::nes::FDS_BIOS_LEN], [u8; 32]) {
    use sha2::{Digest, Sha256};

    let mut bios = [0u8; top_runtime::nes::FDS_BIOS_LEN];
    // Minimal 6502 reset loop at $E000 (`JMP $E000`) with NMI/RESET/IRQ vectors -> $E000.
    bios[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
    bios[top_runtime::nes::FDS_BIOS_LEN - 6..]
        .copy_from_slice(&[0x00, 0xe0, 0x00, 0xe0, 0x00, 0xe0]);
    let sha256: [u8; 32] = Sha256::digest(bios).into();
    (bios, sha256)
}

#[test]
fn fds_library_entry_separates_fds_and_qd_from_nes_with_original_badge() {
    let scratch = Scratch::new("fds-library-entry");
    let media = scratch.0.join("media");
    fs::create_dir(&media).unwrap();

    let nrom = synthetic_nes_rom(0, 1, 1, true, 0, 0);
    let fds_headered = synthetic_fds_disk(2, true);
    let fds_headerless = synthetic_fds_disk(2, false);
    let qd = synthetic_qd_disk(1);

    let _ = write(&media, "cart.nes", &nrom);
    let _ = write(&media, "disk_headered.fds", &fds_headered);
    let _ = write(&media, "disk_headerless.fds", &fds_headerless);
    let _ = write(&media, "disk_quick.qd", &qd);

    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.content_paths.push(media);
    app.scan();
    wait_for("FDS library scan", || app.library.poll());
    app.publish_library();

    let listed = app.library.listed();
    assert_eq!(listed.len(), 4);
    let by_name = |name: &str| {
        listed
            .iter()
            .find(|(_, e)| e.source.path.file_name().and_then(|n| n.to_str()) == Some(name))
            .unwrap()
            .1
    };

    assert_eq!(by_name("cart.nes").family, Some(Family::Nes));
    for name in ["disk_headered.fds", "disk_headerless.fds", "disk_quick.qd"] {
        let entry = by_name(name);
        assert_eq!(entry.family, Some(Family::Fds), "{name}");
        assert_eq!(entry.details.console_badge.as_deref(), Some("Famicom"));
        assert_eq!(entry.region.as_deref(), Some("NTSC"));
    }

    assert_eq!(Family::Fds.system(), System::Fds);
    assert_eq!(System::Fds.info().short, "Famicom Disk System");
    assert_eq!(System::Fds.info().mark, "FDS");
    assert_eq!(
        app.options.resolve(System::Fds).1.layout,
        top_runtime::input::Layout::Nes
    );

    let bios = crate::bios::scoped_page(&app.bios.page, System::Fds);
    assert_eq!(bios.rows.len(), 1);
    assert_eq!(bios.rows[0].key, top_runtime::nes::FDS_BIOS_ID);
    assert_eq!(bios.rows[0].label, "Famicom Disk System BIOS");
}

#[test]
fn fds_bios_diagnostics_report_missing_wrong_size_and_unverified_hash() {
    use crate::load_error::ProblemKind;
    use top_runtime::nes::{FdsFirmwareError, FdsLoadError};

    let scratch = Scratch::new("fds-bios-diagnostics");
    let mut app = desktop(&scratch.0.join("config"));

    // Start a running NES game to verify FDS BIOS refusals preserve it.
    let running_path = write(
        &scratch.0,
        "running.nes",
        &synthetic_nes_rom(0, 1, 1, true, 0, 0),
    );
    app.open(&running_path).unwrap();
    settle(&mut app);
    let running_key = game(&mut app).key.clone();

    let disk_bytes = synthetic_fds_disk(2, true);
    let disk_path = write(&scratch.0, "game.fds", &disk_bytes);

    // 1. Missing BIOS: desktop refusal preserves running session and points to Settings -> BIOS (FDS).
    app.open(&disk_path).unwrap();
    let dialog = app
        .dialog
        .as_ref()
        .expect("missing FDS BIOS must open refusal dialog");
    assert!(matches!(
        dialog.cartridge_action,
        Some((_, _, CartridgeChoice::Bios(System::Fds)))
    ));
    assert_eq!(game(&mut app).key, running_key);

    let missing = crate::launch::stage_bytes(
        &app.config.settings,
        &app.folders,
        Source::file(&disk_path),
        disk_bytes.clone(),
        None,
    )
    .err()
    .expect("missing FDS BIOS must refuse");
    assert!(missing.problem.firmware);
    assert_eq!(missing.problem.firmware_system, Some(System::Fds));
    assert!(matches!(
        missing.problem.kind,
        ProblemKind::FdsFirmware(FdsFirmwareError::Missing {
            cause: FdsLoadError::MissingBios
        })
    ));

    // 2. Wrong-size BIOS: reports typed BiosSize with exact byte count.
    let short_bios = write(&scratch.0, "short_fds.rom", &[0x11u8; 4096]);
    crate::bios::set_path(
        &mut app.config.settings,
        top_runtime::nes::FDS_BIOS_ID,
        short_bios.to_str(),
    );
    let wrong_size = crate::launch::stage_bytes(
        &app.config.settings,
        &app.folders,
        Source::file(&disk_path),
        disk_bytes.clone(),
        None,
    )
    .err()
    .expect("wrong-size FDS BIOS must refuse");
    assert!(wrong_size.problem.firmware);
    assert_eq!(wrong_size.problem.firmware_system, Some(System::Fds));
    assert!(matches!(
        wrong_size.problem.kind,
        ProblemKind::FdsFirmware(FdsFirmwareError::WrongSize {
            found: 4096,
            cause: FdsLoadError::BiosSize,
            ..
        })
    ));

    // 3. Unverified 8,192-byte BIOS: reports typed UnverifiedBios.
    let (synthetic_bios, _) = synthetic_fds_bios();
    let unverified_bios = write(&scratch.0, "unverified_fds.rom", &synthetic_bios);
    crate::bios::set_path(
        &mut app.config.settings,
        top_runtime::nes::FDS_BIOS_ID,
        unverified_bios.to_str(),
    );
    let unverified = crate::launch::stage_bytes(
        &app.config.settings,
        &app.folders,
        Source::file(&disk_path),
        disk_bytes,
        None,
    )
    .err()
    .expect("unverified FDS BIOS must refuse");
    assert!(unverified.problem.firmware);
    assert_eq!(unverified.problem.firmware_system, Some(System::Fds));
    assert!(matches!(
        unverified.problem.kind,
        ProblemKind::FdsFirmware(FdsFirmwareError::UnverifiedHash {
            cause: FdsLoadError::UnverifiedBios,
            ..
        })
    ));
    app.close().unwrap();
}

/// A disk with the BIOS of the project instead of the one of the adapter.
fn stage_synthetic_disk(app: &mut Desktop, dir: &Path, disk: &[u8]) -> crate::launch::Staged {
    let (bios, bios_sha256) = synthetic_fds_bios();
    let bios_path = write(dir, "synthetic_fds_bios.rom", &bios);
    crate::bios::set_path(
        &mut app.config.settings,
        top_runtime::nes::FDS_BIOS_ID,
        bios_path.to_str(),
    );
    let disk_path = write(dir, "two_sides.fds", disk);
    crate::launch::nes::stage_fds_for_test(
        &app.config.settings,
        &app.folders,
        Source::file(&disk_path),
        game_key(disk),
        disk.to_vec(),
        bios_sha256,
    )
    .expect("synthetic FDS disk should stage cleanly with matching BIOS")
}

/// A player turns the disk over while a movie records.
#[test]
fn a_movie_of_a_disk_holds_its_side_changes() {
    use super::movie_tests::{answered, mode, saved};
    use top_runtime::movie::{MovieMode, Record};

    let scratch = Scratch::new("fds-movie");
    let mut app = desktop(&scratch.0.join("config"));
    let disk = synthetic_fds_disk(2, true);
    let staged = stage_synthetic_disk(&mut app, &scratch.0, &disk);
    app.switch(staged, None, None).unwrap();
    barrier(&mut app);
    app.toggle_movie().unwrap();
    answered(&mut app);
    assert_eq!(mode(&mut app), Some(MovieMode::Recording));
    for change in [
        ShellCommand::CdTray(true),
        ShellCommand::CdDisc(1),
        ShellCommand::CdTray(false),
    ] {
        app.game_command(change).unwrap();
        barrier(&mut app);
    }
    let movie = saved(&mut app);
    // A field that ran before the first change put the pads in the log too.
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
    app.close().unwrap();
}

#[test]
fn fds_disk_side_selection_eject_swap_and_insert_update_desktop_state() {
    let scratch = Scratch::new("fds-disk-sides");
    let mut app = desktop(&scratch.0.join("config"));
    let disk_bytes = synthetic_fds_disk(2, true);
    let disk_path = scratch.0.join("two_sides.fds");
    let key = game_key(&disk_bytes);
    let staged = stage_synthetic_disk(&mut app, &scratch.0, &disk_bytes);
    assert_eq!(staged.family, Family::Fds);
    assert_eq!(
        staged.fds_titles(),
        Some(&["Side A".into(), "Side B".into()][..])
    );

    app.switch(staged, None, None).unwrap();
    barrier(&mut app);

    assert_eq!(game(&mut app).family, Family::Fds);
    assert_eq!(settings_ui::running_system(game(&mut app)), System::Fds);
    {
        let cd = game(&mut app)
            .cd
            .as_ref()
            .expect("FDS session must expose Disk control state");
        assert_eq!(cd.reading.kind, top_ui::shell::DiscKind::Fds);
        assert_eq!(cd.reading.titles, vec!["Side A", "Side B"]);
    }
    assert_eq!(
        game(&mut app)
            .core
            .runtime
            .status()
            .cd_tray
            .map(top_runtime::CdTrayStatus::state),
        Some((false, 2, 0))
    );

    // Eject -> select Side B -> insert Side B through desktop ShellCommands.
    for (command, expected) in [
        (ShellCommand::CdTray(true), (true, 2, 0)),
        (ShellCommand::CdDisc(1), (true, 2, 1)),
        (ShellCommand::CdTray(false), (false, 2, 1)),
    ] {
        app.game_command(command).unwrap();
        barrier(&mut app);
        assert_eq!(
            game(&mut app)
                .core
                .runtime
                .status()
                .cd_tray
                .map(top_runtime::CdTrayStatus::state),
            Some(expected)
        );
    }

    // Advance one frame and confirm Side B stays inserted and base .fds file stays immutable.
    let _ = send_command_result(&mut game(&mut app).core, Command::Pause).unwrap();
    let _ = send_command_result(&mut game(&mut app).core, Command::RunField).unwrap();
    assert_eq!(
        game(&mut app)
            .core
            .runtime
            .status()
            .cd_tray
            .map(top_runtime::CdTrayStatus::state),
        Some((false, 2, 1))
    );
    assert_eq!(fs::read(&disk_path).unwrap(), disk_bytes);
    assert!(
        game(&mut app)
            .files
            .save
            .ends_with(format!("fds-{key}.fdsd"))
    );
    app.close().unwrap();
}
