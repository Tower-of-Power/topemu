// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_content::{
    Family, Source,
    snes::{SnesLoadOptions, SnesLoaderKind},
};
use top_host_api::{HostEvent, HostEventKind, OptionSet};
use top_runtime::{RuntimeSession, snes::resolve_snes_for_loader};
use top_session::{
    SNES_BOARD_KEY, SNES_DUAL_JUSTIFIER, SNES_IPL_KEY, SNES_JOYPAD, SNES_JUSTIFIER, SNES_MOUSE,
    SNES_MULTITAP, SNES_PORT1_KEY, SNES_PORT2_KEY, SNES_REGION_KEY, SNES_RUN_AHEAD_KEY,
    SNES_SUPER_SCOPE,
};
use top_ui::{
    CursorIcon, Key, Modifiers, UiEvent,
    accesskit::{Action, ActionRequest, TreeId},
    game_list::System,
};

fn synthetic_snes_lorom(destination: u8, sram: bool) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    // Reset entry at $00:8000: SEI; STP
    rom[0] = 0x78;
    rom[1] = 0xdb;
    // Internal LoROM header at $007FC0
    rom[0x7FC0..0x7FD5].copy_from_slice(b"TOPEMU DESKTOP SNES  ");
    rom[0x7FD5] = 0x20; // LoROM SlowROM
    rom[0x7FD6] = if sram { 0x02 } else { 0x00 };
    rom[0x7FD7] = 0x05; // 32 KiB
    rom[0x7FD8] = if sram { 0x03 } else { 0x00 }; // 8 KiB SRAM when enabled
    rom[0x7FD9] = destination;
    rom[0x7FDC..0x7FDE].copy_from_slice(&0xAA55u16.to_le_bytes());
    rom[0x7FDE..0x7FE0].copy_from_slice(&0x55AAu16.to_le_bytes());
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    rom
}

fn with_zero_smc_header(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 512];
    out.extend_from_slice(raw);
    out
}

fn with_swc_header(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 512];
    let blocks = u16::try_from(raw.len() / 8192).expect("blocks");
    out[0..2].copy_from_slice(&blocks.to_le_bytes());
    out[8..11].copy_from_slice(&[0xaa, 0xbb, 0x04]);
    out.extend_from_slice(raw);
    out
}

fn with_fig_header(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 512];
    let blocks = u16::try_from(raw.len() / 8192).expect("blocks");
    out[0..2].copy_from_slice(&blocks.to_le_bytes());
    out[4..6].copy_from_slice(&[0x77, 0x83]);
    out.extend_from_slice(raw);
    out
}

#[test]
fn snes_library_scan_identifies_all_extensions_and_canonical_hashes() {
    let scratch = Scratch::new("snes-library");
    let raw = synthetic_snes_lorom(0x01, true);
    let smc = with_zero_smc_header(&raw);
    let swc = with_swc_header(&raw);
    let fig = with_fig_header(&raw);

    let media = scratch.0.join("media");
    fs::create_dir(&media).unwrap();
    let sfc_path = write(&media, "alpha.sfc", &raw);
    let smc_path = write(&media, "beta.smc", &smc);
    let swc_path = write(&media, "gamma.swc", &swc);
    let fig_path = write(&media, "delta.fig", &fig);

    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.content_paths.push(media);
    app.scan();
    wait_for("SNES library scan", || app.library.poll());
    app.publish_library();

    let listed = app.library.listed();
    assert_eq!(listed.len(), 4);
    for (_, entry) in &listed {
        assert_eq!(entry.family, Some(Family::Snes));
    }
    assert_eq!(Family::Snes.system(), System::Snes);

    let expected_sha1 = crate::games_index::rom_sha1(&raw);
    for (path, bytes) in [
        (sfc_path, raw),
        (smc_path, smc),
        (swc_path, swc),
        (fig_path, fig),
    ] {
        let staged = crate::launch::stage_bytes(
            &app.config.settings,
            &app.folders,
            Source::file(&path),
            bytes,
            None,
        )
        .unwrap();
        assert_eq!(staged.family, Family::Snes);
        assert_eq!(staged.rom_sha1().as_deref(), Some(&*expected_sha1));
    }
}

#[test]
fn snes_settings_live_port_swaps_and_next_start_machine_settings() {
    let scratch = Scratch::new("snes-settings");
    let raw = synthetic_snes_lorom(0x01, true);
    let path = write(&scratch.0, "settings.sfc", &raw);
    let key = game_key(&raw);

    let mut app = desktop(&scratch.0.join("config"));
    let schema = app.options.for_system(System::Snes).schema();
    for load_key in [
        SNES_REGION_KEY,
        SNES_BOARD_KEY,
        SNES_IPL_KEY,
        top_runtime::snes::SNES_RTC_KEY,
    ] {
        let def = schema
            .iter()
            .find(|def| def.key == load_key)
            .unwrap_or_else(|| panic!("missing option {load_key}"));
        assert!(
            def.takes_effect_on_load,
            "{load_key} must require next boot"
        );
    }
    for live_key in [
        SNES_PORT1_KEY,
        SNES_PORT2_KEY,
        SNES_RUN_AHEAD_KEY,
        SHADER_KEY,
    ] {
        let def = schema
            .iter()
            .find(|def| def.key == live_key)
            .unwrap_or_else(|| panic!("missing option {live_key}"));
        assert!(!def.takes_effect_on_load, "{live_key} must apply live");
    }

    app.open(&path).unwrap();
    barrier(&mut app);
    assert_eq!(game(&mut app).family, Family::Snes);
    assert_eq!(
        game(&mut app).core.runtime.status().port_two_device,
        Some(SNES_JOYPAD)
    );

    for (port_key, value, expected) in [
        (SNES_PORT1_KEY, "mouse", SNES_MOUSE),
        (SNES_PORT2_KEY, "mouse", SNES_MOUSE),
        (SNES_PORT2_KEY, "super-scope", SNES_SUPER_SCOPE),
        (SNES_PORT2_KEY, "justifier", SNES_JUSTIFIER),
        (SNES_PORT2_KEY, "dual-justifier", SNES_DUAL_JUSTIFIER),
        (SNES_PORT2_KEY, "multitap", SNES_MULTITAP),
        (SNES_PORT2_KEY, "pad", SNES_JOYPAD),
        (SNES_PORT1_KEY, "pad", SNES_JOYPAD),
    ] {
        app.apply(SettingsChange {
            game: Some(key.clone()),
            key: port_key.into(),
            value: Some(value.into()),
            apply: ApplySetting::Live(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: port_key.into(),
                    value: value.into(),
                },
            }),
        })
        .unwrap();
        barrier(&mut app);
        let running = game(&mut app);
        assert_eq!(running.key, key);
        let status = running.core.runtime.status();
        let actual = if port_key == SNES_PORT1_KEY {
            status.port_one_device
        } else {
            status.port_two_device
        };
        assert_eq!(actual, Some(expected));
    }

    // Machine-defining board change persists for the next boot.
    app.apply(SettingsChange {
        game: Some(key.clone()),
        key: SNES_BOARD_KEY.into(),
        value: Some("pal-3chip-213".into()),
        apply: ApplySetting::NextStart,
    })
    .unwrap();
    assert_eq!(
        app.config
            .settings
            .game_options
            .get(&key)
            .and_then(|opts| opts.get(SNES_BOARD_KEY))
            .map(String::as_str),
        Some("pal-3chip-213")
    );
    app.close().unwrap();

    // Next boot applies the selected named board row.
    app.open(&path).unwrap();
    assert!(game(&mut app).board.short.contains("pal-3chip-213"));
    assert!(game(&mut app).board.full.contains("PAL"));
    app.close().unwrap();
}

#[test]
fn snes_firmware_panel_defaults_to_open_ipl_and_refuses_missing_stock_ipl() {
    let scratch = Scratch::new("snes-firmware");
    let raw = synthetic_snes_lorom(0x01, false);
    let path = write(&scratch.0, "firmware.sfc", &raw);
    let mut app = desktop(&scratch.0.join("config"));

    let bios = crate::bios::scoped_page(&app.bios.page, System::Snes);
    // A Game Boy game can boot on the Super Game Boy, so its two program BIOS
    // slots are listed with the console, after the IPL and optional like it.
    let keys: Vec<_> = bios.rows.iter().map(|row| row.key).collect();
    assert_eq!(
        keys,
        [
            top_content::firmware::snes::STOCK_IPL_ID,
            top_content::firmware::snes::SGB1_BIOS_ID,
            top_content::firmware::snes::SGB2_BIOS_ID,
            "snes-cx4",
            "snes-dsp1",
            "snes-dsp1b",
            "snes-dsp2",
            "snes-dsp3",
            "snes-dsp4",
            "snes-st010",
            "snes-st011",
        ]
    );
    assert!(bios.rows.iter().all(|row| !row.warning));
    assert!(bios.rows[0].status.contains("Built-in open IPL"));

    // Default Open IPL boots cleanly with no stock IPL installed.
    app.open(&path).unwrap();
    assert!(game(&mut app).board.full.contains("Open IPL"));
    app.close().unwrap();

    // Explicitly requesting Stock IPL when absent produces a firmware refusal.
    app.config
        .settings
        .options
        .insert(SNES_IPL_KEY.into(), "stock-ipl".into());
    let refusal = crate::launch::stage_bytes(
        &app.config.settings,
        &app.folders,
        Source::file(&path),
        raw,
        None,
    )
    .err()
    .expect("missing stock IPL must refuse");
    assert!(refusal.problem.firmware);
    assert_eq!(refusal.problem.firmware_system, Some(System::Snes));
    assert!(refusal.problem.summary.contains("Settings → BIOS"));
}

#[test]
fn a_super_fx_cartridge_starts_and_a_cx4_is_refused_until_its_file_is_there() {
    let scratch = Scratch::new("snes-chips");
    let mut app = desktop(&scratch.0.join("config"));
    let mut raw = synthetic_snes_lorom(0x01, false);
    raw.resize(0x10_0000, 0);
    raw[0x7FD6] = 0x15;
    let path = write(&scratch.0, "super-fx.sfc", &raw);
    app.open(&path).unwrap();
    assert!(game(&mut app).board.full.contains("Super FX"));
    app.close().unwrap();

    raw.resize(0x20_0000, 0);
    raw[0x7FBF] = 0x10;
    raw[0x7FD6] = 0xF3;
    let path = write(&scratch.0, "cx4.sfc", &raw);
    let refusal = |app: &Desktop| {
        crate::launch::stage_bytes(
            &app.config.settings,
            &app.folders,
            Source::file(&path),
            raw.clone(),
            None,
        )
        .err()
        .expect("a Cx4 without its data ROM must be refused")
        .problem
    };
    let problem = refusal(&app);
    assert!(problem.firmware);
    assert_eq!(problem.firmware_system, Some(System::Snes));
    assert!(problem.summary.contains("cx4.data.rom"));

    // A file with the name and other content is named as wrong, on the page
    // and at the start.
    let bios = scratch.0.join("bios");
    std::fs::create_dir_all(&bios).unwrap();
    std::fs::write(bios.join("cx4.data.rom"), [0; 3072]).unwrap();
    crate::bios::set_path(
        &mut app.config.settings,
        crate::bios::FOLDER,
        Some(bios.to_str().unwrap()),
    );
    assert!(
        refusal(&app)
            .summary
            .contains("cx4.data.rom is not a verified")
    );
    let page = crate::bios::page(&app.config.settings, &bios);
    let row = page.rows.iter().find(|row| row.key == "snes-cx4").unwrap();
    assert!(row.warning && row.status.contains("not a verified"));
}

#[test]
fn a_dsp_cartridge_is_refused_with_the_name_of_its_chip_and_files() {
    let scratch = Scratch::new("snes-dsp");
    let app = desktop(&scratch.0.join("config"));
    for (title, kind, chip, files) in [
        (
            b"TOPEMU DSP TEST      ",
            0x03,
            "DSP-1B",
            "Put dsp1b.rom (8,192 bytes), or dsp1b.program.rom",
        ),
        (
            b"DUNGEON MASTER       ",
            0x05,
            "DSP-2",
            "Put dsp2.rom (8,192 bytes), or dsp2.program.rom",
        ),
    ] {
        let mut raw = synthetic_snes_lorom(0x01, false);
        raw[0x7FC0..0x7FD5].copy_from_slice(title);
        raw[0x7FD6] = kind;
        let path = write(&scratch.0, "dsp.sfc", &raw);
        let source = Source::file(&path);
        let board = crate::launch::snes::describe_board_short(&source, &raw).unwrap();
        assert!(board.starts_with(&format!("LoROM + {chip} (")), "{board}");

        let problem =
            crate::launch::stage_bytes(&app.config.settings, &app.folders, source, raw, None)
                .err()
                .expect("a DSP without its ROMs must be refused")
                .problem;
        assert!(problem.firmware);
        assert_eq!(problem.firmware_system, Some(System::Snes));
        let summary = &problem.summary;
        assert!(summary.contains(&format!("the {chip} chip")), "{summary}");
        assert!(summary.contains(files), "{summary}");
    }
}

#[test]
fn snes_obs_game_only_mode_hides_ui_and_restores_on_escape() {
    let scratch = Scratch::new("snes-obs");
    let path = write(
        &scratch.0,
        "capture.sfc",
        &synthetic_snes_lorom(0x01, false),
    );
    let mut app = desktop(&scratch.0.join("config"));
    app.open(&path).unwrap();
    command(&mut game(&mut app).core, Command::Pause);
    for label in ["View", "Hide interface (for capture)"] {
        let (frame, _) = pass(&mut app, vec![]);
        let target_node = frame
            .accessibility
            .unwrap()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap()
            .0;
        pass(
            &mut app,
            vec![UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
    }
    let (frame, _) = pass(&mut app, vec![]);
    assert!(app.shell.game_only());
    assert!(frame.meshes.is_empty());
    assert_eq!(frame.cursor_icon, CursorIcon::None);
    assert!(!app.ui_owns_input());

    let escape = [true, false].map(|pressed| UiEvent::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    let (restored, _) = pass(&mut app, escape.into());
    assert!(!app.shell.game_only());
    assert!(!restored.meshes.is_empty());
    app.close().unwrap();
}

#[test]
fn snes_desktop_and_headless_load_parity() {
    let scratch = Scratch::new("snes-parity");
    let raw = synthetic_snes_lorom(0x02, true); // PAL destination
    let smc = with_zero_smc_header(&raw);
    let path = write(&scratch.0, "parity.smc", &smc);
    let key = game_key(&smc);

    let opts = SnesLoadOptions {
        file_name: Some("parity.smc".into()),
        ..SnesLoadOptions::default()
    };
    let desktop_resolved = resolve_snes_for_loader(&smc, &opts, SnesLoaderKind::Desktop).unwrap();
    let headless_resolved = resolve_snes_for_loader(&smc, &opts, SnesLoaderKind::Headless).unwrap();
    assert_eq!(desktop_resolved, headless_resolved);
    assert_eq!(desktop_resolved.rom.as_ref(), raw.as_slice());

    let mut config = top_runtime::config::Config::default();
    config
        .options
        .insert(SNES_PORT2_KEY.into(), "multitap".into());

    let headless = crate::launch::snes::headless_session(&config, &path, &key, &smc).unwrap();
    assert_eq!(headless.value(SNES_BOARD_KEY), Some("pal-3chip-213"));
    assert_eq!(headless.value(SNES_IPL_KEY), Some("open-ipl"));
    assert_eq!(headless.port_two_device(), Some(SNES_MULTITAP));

    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert(SNES_PORT2_KEY.into(), "multitap".into());
    app.open(&path).unwrap();
    barrier(&mut app);
    assert!(game(&mut app).board.short.contains("pal-3chip-213"));
    assert_eq!(
        game(&mut app).core.runtime.status().port_two_device,
        Some(SNES_MULTITAP)
    );
    app.close().unwrap();
}
