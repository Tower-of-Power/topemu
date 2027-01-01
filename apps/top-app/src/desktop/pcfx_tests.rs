// SPDX-License-Identifier: MPL-2.0
use super::{
    movie_tests::{answered, disc_state, mode, reproduces, run_fields, saved},
    *,
};
use crate::{launch::pcfx as console, library::ListedDisc};
use std::sync::atomic::AtomicBool;
use top_content::{DiscFamily, PcfxBoard};
use top_runtime::movie::{MovieMode, MovieStart};
use top_session::{PcfxBiosError, PcfxBiosRevision, PcfxSaveStore, pcfx_backup_filename};
use top_ui::shell::{DiscKind, MovieOffer};

#[path = "../../../../testroms/pcfx/v810.rs"]
mod v810;

fn finish_request(app: &mut Desktop) {
    wait_for("PC-FX preparation", || {
        app.poll_load();
        app.loading.is_none()
    });
}

fn bios_dialog(app: &mut Desktop, expected: &str) -> Dialog {
    let dialog = app.dialog.take().expect("firmware refusal");
    assert!(matches!(
        dialog.cartridge_action,
        Some((_, _, CartridgeChoice::Bios(top_ui::game_list::System::Pcfx)))
    ));
    let problem = &dialog.failure.as_ref().unwrap().problem;
    assert_eq!(problem.log_kind(), expected);
    assert_eq!(dialog.lines[0], problem.summary);
    dialog
}

#[test]
fn bios_refusals_preserve_the_running_game_and_follow_the_interface_language() {
    let scratch = Scratch::new("pcfx-refusal");
    let mut app = desktop(&scratch.0.join("config"));
    let first = write(&scratch.0, "running.bin", &counter(b'A'));
    app.open(&first).unwrap();
    let before = settle(&mut app);
    let id = game(&mut app).id;
    let short = write(&scratch.0, "short.rom", &[0; 16]);
    let unknown = write(&scratch.0, "unknown.rom", &vec![0; v810::BOOT_SIZE]);
    let absent = scratch.0.join("absent.rom");
    let locales = ["en-US", "pt-BR", "es", "de", "ja"].map(top_i18n::LocaleSnapshot::for_tag);
    for (path, expected) in [
        (None, "pcfx-bios-missing"),
        (Some(&short), "pcfx-bios-size"),
        (Some(&unknown), "pcfx-bios-unknown"),
        (Some(&absent), "pcfx-bios-unreadable"),
    ] {
        crate::bios::set_path(
            &mut app.config.settings,
            console::BIOS,
            path.map(|path| path.to_str().unwrap()),
        );
        app.request_pcfx();
        finish_request(&mut app);
        let dialog = bios_dialog(&mut app, expected);
        if let Some(path) = path {
            assert!(
                dialog
                    .detail
                    .as_ref()
                    .unwrap()
                    .contains(path.to_str().unwrap())
            );
        }
        for locale in &locales {
            let (_, lines) = top_i18n::with_locale(locale, || dialog.text());
            if let Some(path) = path {
                let reason = console::inspect(path, PcfxBoard::Console).unwrap_err();
                assert_eq!(lines[0], reason.text(locale));
            } else {
                assert_eq!(lines[0], locale.t(expected));
            }
        }
        assert_kept(&mut app, id, &before);
    }

    // The core identifies these only by retail digests.
    for (board, error, expected) in [
        (
            PcfxBoard::Console,
            PcfxBiosError::FxgaBoard,
            "pcfx-bios-fxga",
        ),
        (
            PcfxBoard::Fxga,
            PcfxBiosError::ProfileMismatch,
            "pcfx-fxga-console",
        ),
        (
            PcfxBoard::Console,
            PcfxBiosError::Unqualified(PcfxBiosRevision::V101),
            "pcfx-bios-unqualified",
        ),
    ] {
        app.refused(console::tests::refused_bios(board, error));
        let dialog = bios_dialog(&mut app, expected);
        for locale in &locales {
            let (_, lines) = top_i18n::with_locale(locale, || dialog.text());
            assert_eq!(lines[0], locale.t(expected));
        }
        assert_kept(&mut app, id, &before);
    }
    app.close().unwrap();
}

#[test]
fn mixed_cue_chd_and_huexe_select_the_matching_bios_and_settings() {
    let scratch = Scratch::new("pcfx-disc");
    let mut blocks = [[0; 2048]; 4];
    let marker = b"PC-FX:Hu_CD-ROM";
    blocks[0][..marker.len()].copy_from_slice(marker);
    blocks[1][0x20] = 2;
    blocks[1][0x24] = 1;
    let [cue, chd] = write_disc_formats(&scratch.0, "Mixed", &[None, Some(&blocks), None]);
    let program = write(
        &scratch.0,
        "Card.ex",
        &v810::huexe_image(0x1000, 4, &[0; 4]),
    );
    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    let app = desktop(&scratch.0.join("config"));
    for (path, expected) in [
        (cue, "pcfx-bios-missing"),
        (chd, "pcfx-bios-missing"),
        (program, "pcfx-fxga-missing"),
    ] {
        let row = scan
            .games
            .iter()
            .find(|row| row.source.path == path)
            .unwrap();
        assert_eq!(row.disc, Some(ListedDisc::PcFx));
        let refusal = app.stage(&row.source).err().unwrap();
        assert!(refusal.disc_choice.is_none());
        assert!(refusal.problem.firmware);
        assert_eq!(refusal.problem.log_kind(), expected);
        let (settings, _) = crate::launch::settings_key(
            &app.config.settings,
            &app.folders,
            row.source.clone(),
            row.disc,
        )
        .unwrap();
        assert_eq!(refusal.key, Some(settings.key));
    }
}

#[test]
fn audio_cd_can_be_opened_explicitly_as_pcfx() {
    let scratch = Scratch::new("pcfx-audio");
    let [cue, _] = write_disc_formats(&scratch.0, "Audio", &[None]);
    let mut app = desktop(&scratch.0.join("config"));
    app.open(&cue).unwrap();
    let (source, imported, _) = app.disc_prompt.take().unwrap();
    app.request_ngcd(Some((source, imported, DiscFamily::PcFx)));
    finish_request(&mut app);
    assert!(app.disc_prompt.is_none());
    bios_dialog(&mut app, "pcfx-bios-missing");
}

/// Open both backup write gates, increment one low-lane cell in each
/// store by a different amount, then spin at a known breakpoint.
fn backup_image() -> (Vec<u8>, u32) {
    let mut asm = v810::Asm::new();
    asm.op16(0x10, 3, 2);
    asm.op32(0x3c, 0, 2, 0x0c80);
    for (base, delta) in [(0xe000, 1), (0xe800, 2)] {
        asm.op32(0x2f, 0, 1, base); // MOVHI
        asm.op32(0x30, 1, 2, 0x2000); // LD.B
        asm.op32(0x29, 2, 2, delta); // ADDI
        asm.op32(0x34, 1, 2, 0x2000); // ST.B
    }
    let pc = v810::BOOT_BASE + u32::try_from(asm.offset()).unwrap();
    asm.branch(5, 0);
    (v810::boot_image(&asm.finish()), pc)
}

fn boot(app: &mut Desktop) -> u32 {
    let (image, pc) = backup_image();
    let staged = console::tests::synthetic(&app.config.settings, &app.folders, image);
    app.switch(staged, None, None).unwrap();
    assert!(app.dialog.is_none());
    let core = &mut game(app).core;
    command(core, Command::Pause);
    command(core, Command::RunField);
    pc
}

#[test]
fn internal_backup_and_fxbmp_export_separately_and_reopen() {
    let scratch = Scratch::new("pcfx-backups");
    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert(top_session::PCFX_FXBMP_KEY.into(), "on".into());
    for power_on in 1..=2 {
        boot(&mut app);
        let id = game(&mut app).id;
        let internal = game(&mut app).files.save.clone();
        let card = internal.with_file_name(pcfx_backup_filename(PcfxSaveStore::FxBmp));
        for path in [&internal, &card] {
            assert!(app.bram_choice(id, true, path.clone()).is_err());
            assert!(app.pcfx_card_choice(id, path.clone()).is_err());
        }
        let first = scratch.0.join("internal-copy.bkp");
        let second = scratch.0.join("card-copy.bkp");
        app.bram_choice(id, true, first.clone()).unwrap();
        pump(&mut app);
        assert_eq!(
            app.notice.as_ref().unwrap().0,
            app.bridge.locale().t("pcfx-exported-internal")
        );
        app.pcfx_card_choice(id, second.clone()).unwrap();
        pump(&mut app);
        assert_eq!(
            app.notice.as_ref().unwrap().0,
            app.bridge.locale().t("pcfx-exported-card")
        );
        app.close().unwrap();
        for (store, live, copy, delta) in [
            (PcfxSaveStore::Internal, internal, first, 1),
            (PcfxSaveStore::FxBmp, card, second, 2),
        ] {
            let bytes = fs::read(copy).unwrap();
            assert_eq!(bytes.len(), store.capacity());
            assert_eq!(bytes[4096], power_on * delta);
            assert_eq!(bytes, fs::read(live).unwrap());
        }
    }
}

#[test]
fn live_ports_reset_without_restarting_and_unfitted_card_cannot_export() {
    use top_host_api::{HostEvent, HostEventKind};
    use top_runtime::input::Profile;
    use top_ui::settings::{BindingEdit, SettingsChange};

    let scratch = Scratch::new("pcfx-controls");
    let mut app = desktop(&scratch.0.join("config"));
    boot(&mut app);
    let id = game(&mut app).id;
    let key = game(&mut app).key.clone();
    let cut = game(&mut app).core.runtime.status().cut;
    let file = scratch.0.join("absent.bkp");
    app.pcfx_card_choice(id, file.clone()).unwrap();
    pump(&mut app);
    assert!(!file.exists());
    open_sms_game_settings(&mut app, &key);
    assert_eq!(app.selected_layout(), Layout::PcFx);
    let profiles = app.compatible_profiles();
    assert!(profiles.contains(&Profile::PcfxPad));
    assert!(profiles.contains(&Profile::PcfxMouse));
    let page = app.controls_page();
    assert_eq!(page.options.len(), 2);
    assert!(!page.ports[0].rows.is_empty());
    assert!(page.ports[1].rows.is_empty());
    let port = console::PORTS[1];
    app.apply(SettingsChange {
        game: Some(key),
        key: port.into(),
        value: Some("mouse".into()),
        apply: ApplySetting::Live(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: port.into(),
                value: "mouse".into(),
            },
        }),
    })
    .unwrap();
    barrier(&mut app);
    assert_eq!(
        game(&mut app).core.runtime.status().port_two_device,
        Some(top_session::PCFX_MOUSE)
    );
    app.binding_edit(BindingEdit::ResetGame);
    barrier(&mut app);
    let running = game(&mut app);
    assert_eq!(running.id, id);
    let status = running.core.runtime.status();
    assert_eq!(status.port_one_device, Some(top_session::PCFX_PAD));
    assert_eq!(status.port_two_device, Some(0));
    assert_eq!(status.cut, cut);
    app.close().unwrap();
}

#[test]
fn slot_round_trip_and_v810_instruction_breakpoint() {
    use top_host_api::{Rule, RuleSelector, StopDetail};

    let scratch = Scratch::new("pcfx-debugger");
    let mut app = desktop(&scratch.0.join("config"));
    let pc = boot(&mut app);
    let cut = game(&mut app).core.runtime.status().cut;
    let slot = SlotNumber::new(1).unwrap();
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    pump(&mut app);
    assert!(game(&mut app).slot_path(slot).is_file());
    command(&mut game(&mut app).core, Command::RunField);
    assert_ne!(game(&mut app).core.runtime.status().cut, cut);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    pump(&mut app);
    assert_eq!(game(&mut app).core.runtime.status().cut, cut);

    app.audience = Audience::Developer;
    app.debug(debugger::Command::SetRule(Rule {
        source: top_session::PCFX_V810,
        selector: RuleSelector::Instruction { pc },
    }))
    .unwrap();
    pump(&mut app);
    app.game_command(ShellCommand::Continue).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    wait_for("V810 breakpoint", || {
        pump(&mut app);
        assert!(std::time::Instant::now() < deadline, "no V810 stop");
        game(&mut app).stop.is_some()
    });
    let stop = game(&mut app).stop.as_ref().unwrap();
    assert!(stop.stops.iter().any(|hit| {
        hit.source == top_session::PCFX_V810 && hit.detail == StopDetail::Instruction { pc }
    }));
    app.close().unwrap();
}

/// The movie has the card, the devices, the disc in the tray and the saves. A
/// playback leaves the saves of the player as they are.
#[test]
fn a_movie_plays_on_the_console_it_was_made_on() {
    let scratch = Scratch::new("pcfx-movie");
    let mut app = desktop(&scratch.0.join("config"));
    let discs = ["First", "Second"].map(|name| {
        let mut blocks = [[0; 2048]; 4];
        blocks[0][..name.len()].copy_from_slice(name.as_bytes());
        let [cue, _] = write_disc_formats(&scratch.0, name, &[Some(&blocks)]);
        cue
    });
    let stage = |app: &Desktop| {
        let (image, _) = backup_image();
        let config = &app.config.settings;
        console::tests::synthetic_discs(config, &app.folders, &discs, image)
    };
    let options = &mut app.config.settings.options;
    options.insert(top_session::PCFX_FXBMP_KEY.into(), "on".into());
    options.insert(console::PORTS[1].into(), "mouse".into());
    let staged = stage(&app);
    app.switch(staged, None, None).unwrap();
    assert!(app.dialog.is_none());
    barrier(&mut app);
    let running = game(&mut app);
    assert!(movies::can_record(running));
    assert_eq!(movies::start_offer(running), Some(MovieOffer::Ready));
    assert!(movies::can_play(running));
    let internal = running.files.save.clone();
    let card = internal.with_file_name(pcfx_backup_filename(PcfxSaveStore::FxBmp));
    run_fields(&mut app, 2);
    app.toggle_movie().unwrap();
    answered(&mut app);
    run_fields(&mut app, 2);
    let here = saved(&mut app);
    assert!(matches!(here.start, MovieStart::Cut(_)));

    let mut staged = stage(&app);
    staged.record_from_start();
    app.start_with_movie(staged, None).unwrap();
    answered(&mut app);
    assert_eq!(mode(&mut app), Some(MovieMode::Recording));
    run_fields(&mut app, 1);
    app.game_command(ShellCommand::CdTray(true)).unwrap();
    app.game_command(ShellCommand::CdDisc(0)).unwrap();
    run_fields(&mut app, 1);
    app.game_command(ShellCommand::CdTray(false)).unwrap();
    run_fields(&mut app, 3);
    let start = saved(&mut app);
    assert!(matches!(start.start, MovieStart::PowerOn { .. }));

    // The settings of the player are other ones by now.
    let options = &mut app.config.settings.options;
    options.insert(top_session::PCFX_FXBMP_KEY.into(), "off".into());
    options.insert(console::PORTS[0].into(), "mouse".into());
    options.insert(console::PORTS[1].into(), "none".into());
    for (what, movie, disc) in [("from here", here, 1), ("from power-on", start, 0)] {
        let mut staged = stage(&app);
        let folders = &app.folders;
        staged
            .set_movie(movie, &app.config.settings, folders)
            .unwrap();
        app.start_with_movie(staged, None).unwrap();
        reproduces(&mut app, what);
        assert_eq!(disc_state(&mut app), (false, 2, disc), "{what}");
        let running = game(&mut app);
        let mounted = running.cd.as_ref().unwrap();
        assert!(matches!(
            mounted.reading.kind,
            DiscKind::PcFx { fxbmp: true }
        ));
        let status = running.core.runtime.status();
        assert_eq!(status.port_one_device, Some(top_session::PCFX_PAD));
        assert_eq!(status.port_two_device, Some(top_session::PCFX_MOUSE));
        // Two starts of the player wrote to the files, and no playback did.
        for (path, value) in [(&internal, 2), (&card, 4)] {
            assert_eq!(fs::read(path).unwrap()[4096], value, "{what}");
        }
    }
    app.close().unwrap();
}
