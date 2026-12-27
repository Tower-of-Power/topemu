// SPDX-License-Identifier: MPL-2.0
#[test]
fn screenshot_action_saves_the_native_md_pixels() {
    let scratch = Scratch::new("desktop-native-screenshot");
    let mut cart = synthetic_cartridge();
    let mut pc = 0x200;
    for (address, value) in [
        (0xc0_0004_u32, 0x8104_u16), // Mode 5, display off
        (0xc0_0004, 0x8c81),         // H40
        (0xc0_0004, 0xc002),         // CRAM write, palette entry 1
        (0xc0_0004, 0x0000),
        (0xc0_0000, 0x000e), // Red
        (0xc0_0004, 0x8701), // Use palette entry 1 as backdrop
        (0xc0_0004, 0x8144), // Display on
    ] {
        cart[pc..pc + 2].copy_from_slice(&0x33fc_u16.to_be_bytes()); // move.w #imm,abs.l
        cart[pc + 2..pc + 4].copy_from_slice(&value.to_be_bytes());
        cart[pc + 4..pc + 8].copy_from_slice(&address.to_be_bytes());
        pc += 8;
    }
    cart[pc..pc + 2].copy_from_slice(&[0x60, 0xfe]); // bra.s *
    let path = write(&scratch.0, "backdrop.bin", &cart);
    let mut app = desktop(&scratch.0.join("config"));
    app.open(&path).unwrap();
    command(&mut game(&mut app).core, Command::Pause);
    for _ in 0..3 {
        command(&mut game(&mut app).core, Command::RunField);
        assert!(app.refresh_game().0);
    }

    let size = [640, 480];
    let ui = top_ui::UiBridge::default().run(
        top_ui::UiInput {
            time: 0.,
            size,
            scale: 1.,
            focused: true,
        },
        vec![],
        |_| {},
    );
    app.presenter
        .draw(size, None, ui, Vsync::Off, None, None)
        .unwrap();
    let f12 = [true, false].map(|pressed| top_ui::UiEvent::Key {
        key: top_ui::Key::F12,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: top_ui::Modifiers::NONE,
    });
    let (_, commands) = pass(&mut app, f12.into());
    assert_eq!(commands, [ShellCommand::Screenshot]);
    app.game_command(commands[0]).unwrap();

    let saved = fs::File::open(app.screenshot_file.as_ref().unwrap()).unwrap();
    let mut reader = png::Decoder::new(io::BufReader::new(saved))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    let picture = app.presenter.picture.as_ref().unwrap();
    let source = picture.as_frame();
    assert_eq!(source.format, top_host_api::PixelFormat::Xrgb8888);
    let geometry = picture.gun_geometry.unwrap();
    assert_eq!([info.width, info.height], geometry.beam.map(u32::from));
    assert_eq!([info.width, info.height], [320, 224]);
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert!(reader.info().pixel_dims.is_none());

    let [left, top, width, height] = geometry.active;
    assert_eq!(height, info.height);
    let dots_per_pixel = width / info.width;
    assert_eq!(width, dots_per_pixel * info.width);
    let mut expected = Vec::new();
    for y in top..top + height {
        for x in 0..info.width {
            let offset = (y * source.pitch + (left + x * dots_per_pixel) * 4) as usize;
            let [_, r, g, b] =
                u32::from_ne_bytes(source.pixels[offset..offset + 4].try_into().unwrap())
                    .to_be_bytes();
            expected.extend([r, g, b]);
        }
    }
    assert!(
        expected
            .as_chunks::<3>()
            .0
            .iter()
            .any(|&[r, g, b]| r > g && r > b)
    );
    assert_eq!(rgb, expected);
    app.close().unwrap();
}

#[test]
fn enabling_the_neo_geo_crop_leaves_the_running_mega_drive_picture_alone() {
    let scratch = Scratch::new("desktop-neogeo-crop");
    let rom = write(&scratch.0, "test.bin", &counter(b'P'));
    let mut app = desktop(&scratch.0.join("config"));
    app.open(&rom).unwrap();
    app.apply(SettingsChange {
        game: None,
        key: top_session::NEOGEO_CROP_304_KEY.into(),
        value: Some("on".into()),
        apply: ApplySetting::Stored,
    })
    .unwrap();
    // The presenter draws before the next layout pass can reapply the settings.
    assert!(!app.presenter.neogeo_crop_304);
    // A previous game's crop must also be cleared before the next game draws.
    app.presenter.neogeo_crop_304 = true;
    app.close().unwrap();
    assert!(!app.presenter.neogeo_crop_304);
}

#[test]
fn opening_a_game_restores_its_saved_shader_and_accepts_changes() {
    let scratch = Scratch::new("desktop-saved-shader");
    let cart = counter(b'S');
    let rom = write(&scratch.0, "test.bin", &cart);
    let root = scratch.0.join("config");
    let change = |value: Option<&str>| SettingsChange {
        game: Some(game_key(&cart)),
        key: SHADER_KEY.into(),
        value: value.map(str::to_owned),
        apply: ApplySetting::Stored,
    };
    {
        let mut app = desktop(&root);
        app.config
            .settings
            .options
            .insert(SHADER_KEY.into(), "scanlines".into());
        app.apply(change(Some("scale4x"))).unwrap();
        app.config.save().unwrap();
    }

    let mut app = desktop(&root);
    app.open(&rom).unwrap();
    assert_eq!(app.shader, Some("scale4x"));
    assert!(!app.laid_out);
    app.apply(change(Some("off"))).unwrap();
    assert_eq!(app.shader, None);
    app.apply(change(None)).unwrap();
    assert_eq!(app.shader, Some("scanlines"));
    app.close().unwrap();
}

/// A system's global entry (#1223) refreshes a running game of that system
/// live; another system's entry, 32X CD's and Neo Geo CD's among them,
/// leaves it alone; the game's own `shader` wins over both and "Use
/// global" (removal) falls back through the system entry to the legacy one.
#[test]
fn a_system_shader_edit_refreshes_only_a_running_game_of_that_system() {
    use crate::shading::shader_key;
    use top_ui::game_list::System;
    let scratch = Scratch::new("desktop-system-shader");
    let cart = counter(b'P');
    let rom = write(&scratch.0, "test.bin", &cart);
    let key = game_key(&cart);
    let global = |entry: &str, value: Option<&str>| SettingsChange {
        game: None,
        key: entry.into(),
        value: value.map(str::to_owned),
        apply: ApplySetting::Stored,
    };
    let per_game = |value: Option<&str>| SettingsChange {
        game: Some(key.clone()),
        key: SHADER_KEY.into(),
        value: value.map(str::to_owned),
        apply: ApplySetting::Stored,
    };
    let md = shader_key(System::MegaDrive);
    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert(SHADER_KEY.into(), "scanlines".into());
    app.open(&rom).unwrap();
    assert_eq!(
        super::settings_ui::running_system(app.game.as_ref().unwrap()),
        System::MegaDrive
    );
    assert_eq!(app.shader, Some("scanlines"));

    for other in [
        System::NeoGeoCd,
        System::X32Cd,
        System::S32x,
        System::MegaCd,
    ] {
        app.apply(global(shader_key(other), Some("scale4x")))
            .unwrap();
        assert_eq!(app.shader, Some("scanlines"), "{other:?}");
    }
    app.apply(global(md, Some("scale2x"))).unwrap();
    assert_eq!(app.shader, Some("scale2x"));
    // An explicit off at the system layer stays off.
    app.apply(global(md, Some("off"))).unwrap();
    assert_eq!(app.shader, None);

    app.apply(per_game(Some("scale4x"))).unwrap();
    assert_eq!(app.shader, Some("scale4x"));
    assert_eq!(
        app.config.settings.game_options[&key]
            .get(SHADER_KEY)
            .map(String::as_str),
        Some("scale4x")
    );
    app.apply(global(md, Some("scale2x"))).unwrap();
    assert_eq!(app.shader, Some("scale4x"), "the game's override wins");
    app.apply(per_game(Some("off"))).unwrap();
    assert_eq!(app.shader, None, "an explicit game off stays off");

    app.apply(per_game(None)).unwrap();
    assert_eq!(app.shader, Some("scale2x"));
    app.apply(global(md, None)).unwrap();
    assert_eq!(app.shader, Some("scanlines"));
    assert_eq!(
        app.config
            .settings
            .options
            .get(SHADER_KEY)
            .map(String::as_str),
        Some("scanlines"),
        "no migration pass rewrites the legacy entry"
    );
    app.close().unwrap();
}

#[test]
fn dither_settings_are_per_system_and_game_and_never_reach_the_core() {
    use crate::shading::{DITHER_32X, DITHER_MD, DITHER_SMS};
    use top_gfx::dither::Mode;
    let scratch = Scratch::new("desktop-dither");
    let cart = counter(b'D');
    let rom = write(&scratch.0, "test.bin", &cart);
    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert(DITHER_MD.into(), "blend".into());
    app.config
        .settings
        .options
        .insert(DITHER_SMS.into(), "smart".into());
    app.config
        .settings
        .options
        .insert(DITHER_32X.into(), "off".into());
    let change = |value: Option<&str>| SettingsChange {
        game: Some(game_key(&cart)),
        key: DITHER_MD.into(),
        value: value.map(str::to_owned),
        apply: ApplySetting::Stored,
    };
    app.open(&rom).unwrap();
    assert_eq!(app.presenter.dither, Mode::Blend);
    app.apply(change(Some("smart"))).unwrap();
    assert_eq!(app.presenter.dither, Mode::Smart);
    app.config.save().unwrap();
    app.apply(change(None)).unwrap();
    assert_eq!(app.presenter.dither, Mode::Blend);
    assert_eq!(
        crate::shading::dither_chosen(
            &app.config.settings,
            None,
            Some(top_content::Family::MasterSystem)
        ),
        Mode::Smart
    );
    assert_eq!(
        crate::shading::dither_chosen(&app.config.settings, None, Some(top_content::Family::S32x)),
        Mode::Off
    );
    app.close().unwrap();
}

/// The two fields of a still 3DO screen hold different rows: one the lines of
/// the source, the other each line blended with the one above it. Shown one at
/// a time in the same place, the screen shakes. In the wrong order, the rows of
/// a smooth picture go up and down.
#[test]
fn a_still_3do_screen_is_one_steady_and_smooth_picture_by_default() {
    const SOURCE: [u8; 6] = [10, 20, 60, 100, 80, 30];
    use top_gfx::deinterlace::Deinterlacer;
    use top_host_api::{Aperture, FieldInfo, Parity, Time, VideoStandard};
    const PITCH: u32 = 8;
    let mode = crate::shading::interlace_chosen(
        &top_runtime::config::Config::default(),
        None,
        Some(top_ui::game_list::System::Tdo),
    );
    let offered = crate::launch::tdo::options()
        .into_iter()
        .find(|option| option.key == crate::shading::INTERLACE_TDO)
        .unwrap();
    assert_eq!(
        top_gfx::deinterlace::Interlace::from(Some(offered.default.as_str())),
        mode
    );

    let mut deinterlacer = Deinterlacer::default();
    let mut show = |index: u64| {
        // `top-session` reports the blended field as the upper one (U-1043).
        let blended = index % 2 == 1;
        let info = FieldInfo {
            index,
            start: Time::tdo(index),
            end: Time::tdo(index + 1),
            parity: if blended { Parity::Even } else { Parity::Odd },
            aligned: true,
            start_cut: None,
            complete: true,
            standard: VideoStandard::Ntsc,
            aperture: Aperture::FullRaster,
        };
        let rows: Vec<u8> = (0..SOURCE.len())
            .map(|row| {
                let above = SOURCE[row.saturating_sub(1)];
                if blended {
                    above.midpoint(SOURCE[row])
                } else {
                    SOURCE[row]
                }
            })
            .flat_map(|level| [level; PITCH as usize])
            .collect();
        let field = top_gfx::FrameRef {
            pixels: &rows,
            width: PITCH / 4,
            height: 6,
            pitch: PITCH,
            format: top_gfx::PixelFormat::Xrgb8888,
            aspect: top_gfx::Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: Some(&info),
        };
        deinterlacer.deinterlace(field, mode).pixels.to_vec()
    };
    show(0);
    let still = show(1);
    for index in 2..6 {
        assert_eq!(show(index), still, "field {index}");
    }
    // The sum of the steps between neighbouring rows: the added rows lie
    // between the lines of the source, so they add nothing to it.
    let steps = |rows: &[u8]| -> u32 {
        rows.windows(2)
            .map(|pair| u32::from(pair[0].abs_diff(pair[1])))
            .sum()
    };
    let woven: Vec<u8> = still.chunks(PITCH as usize).map(|row| row[0]).collect();
    assert_eq!(woven.len(), 2 * SOURCE.len());
    assert_eq!(steps(&woven), steps(&SOURCE), "{woven:?}");
}

#[test]
fn interlace_follows_the_running_system_and_changes_live() {
    use crate::shading::{INTERLACE_PSX, INTERLACE_SNES, INTERLACE_TDO, interlace_chosen};
    use top_gfx::deinterlace::Interlace;
    use top_ui::game_list::System;
    let scratch = Scratch::new("desktop-interlace");
    let cart = counter(b'I');
    let rom = write(&scratch.0, "test.bin", &cart);
    let mut app = desktop(&scratch.0.join("config"));
    app.open(&rom).unwrap();
    assert_eq!(app.presenter.interlace, Interlace::Bob);
    app.apply(SettingsChange {
        game: Some(game_key(&cart)),
        key: top_session::INTERLACE_KEY.into(),
        value: Some("weave".into()),
        apply: ApplySetting::Stored,
    })
    .unwrap();
    assert_eq!(app.presenter.interlace_shown(), Interlace::Weave);
    app.presenter.compare_active = true;
    assert_eq!(app.presenter.interlace_shown(), Interlace::Single);

    let config = &mut app.config.settings;
    let chosen = |config: &_, system| interlace_chosen(config, None, Some(system));
    assert_eq!(chosen(config, System::Tdo), Interlace::Weave);
    assert_eq!(chosen(config, System::Snes), Interlace::Weave);
    assert_eq!(chosen(config, System::Psx), Interlace::Bob);
    config.options.insert(INTERLACE_PSX.into(), "weave".into());
    assert_eq!(chosen(config, System::Psx), Interlace::Weave);
    config.options.insert(INTERLACE_TDO.into(), "bob".into());
    assert_eq!(chosen(config, System::Tdo), Interlace::Bob);
    config
        .options
        .insert(INTERLACE_SNES.into(), "single".into());
    assert_eq!(chosen(config, System::Snes), Interlace::Single);
    assert_eq!(chosen(config, System::MegaCd), Interlace::Bob);
    app.close().unwrap();
}

#[test]
fn game_only_defers_desktop_dialogs_without_capturing_input() {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};
    let scratch = Scratch::new("desktop-obs");
    let path = write(&scratch.0, "capture.bin", &synthetic_cartridge());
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
            vec![top_ui::UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
    }
    app.about();
    let (frame, _) = pass(&mut app, vec![]);
    assert!(app.shell.game_only());
    assert!(frame.meshes.is_empty());
    assert_eq!(frame.cursor_icon, top_ui::CursorIcon::None);
    assert!(!app.ui_owns_input());
    assert!(app.dialog.is_some());
    let escape = [true, false].map(|pressed| top_ui::UiEvent::Key {
        key: top_ui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: top_ui::Modifiers::NONE,
    });
    let (restored, _) = pass(&mut app, escape.into());
    assert!(!app.shell.game_only());
    assert!(!restored.meshes.is_empty());
    assert!(app.dialog.is_some());
    app.close().unwrap();
}

#[test]
fn video_page_names_the_renderer_and_why_vsync_is_not_locking() {
    use super::presentation::{renderer_label, vsync_note};
    let sdl = renderer_label(false, None, Some("metal"));
    assert!(sdl.starts_with("SDL (metal)"), "{sdl}");
    assert!(sdl.contains("OpenGL while a shader preset is on"), "{sdl}");
    let gl = renderer_label(true, None, None);
    assert!(gl.starts_with("OpenGL"), "{gl}");
    let fallback = renderer_label(false, Some("crt-royale"), Some("opengl"));
    assert!(fallback.starts_with("SDL (opengl)"), "{fallback}");
    assert!(fallback.contains("crt-royale is off"), "{fallback}");
    assert!(renderer_label(false, None, None).starts_with("SDL (SDL)"));

    assert!(vsync_note(false, true, true).is_none());
    assert!(vsync_note(true, false, false).is_none());
    assert!(vsync_note(true, true, false).unwrap().contains("timer"));
    assert!(
        vsync_note(true, false, true)
            .unwrap()
            .contains("did not accept VSync")
    );
}

#[test]
fn auto_hdr_edits_persist_while_the_headless_video_page_reports_sdr() {
    use top_gfx::hdr::{AutoHdrMode, HdrSettings};
    use top_ui::settings::HdrEdit;
    let scratch = Scratch::new("desktop-auto-hdr");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let defaults = app.video_page();
    assert_eq!(defaults.hdr, HdrSettings::default());
    assert!(defaults.hdr_note.is_none());
    app.settings_edits(vec![
        SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Balanced)),
        SettingsEdit::Hdr(HdrEdit::PaperWhite(Some(220))),
        SettingsEdit::Hdr(HdrEdit::Peak(Some(1000))),
    ]);
    let requested = HdrSettings {
        mode: AutoHdrMode::Balanced,
        paper_white_nits: Some(220),
        peak_nits: Some(1000),
    };
    assert!(!app.presenter.backend.sync_hdr(requested).unwrap());
    let page = app.video_page();
    assert_eq!(page.hdr, requested);
    assert!(page.hdr_note.unwrap().contains("SDR"));
    let reopened = ConfigFile::open(root.join("config.toml")).unwrap();
    assert_eq!(reopened.settings.hdr_settings(), requested);
    drop(reopened);

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        app.shader = Some("crt-beam");
        assert!(app.video_page().hdr_note.unwrap().contains("OpenGL"));
        app.shader_off = Some(("crt-beam", "Unavailable".into()));
        assert!(!app.video_page().hdr_note.unwrap().contains("OpenGL"));
        assert_eq!(app.video_page().hdr, requested);
    }
    app.settings_edit(SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Off)), &[]);
    let page = app.video_page();
    assert!(page.hdr_note.is_none());
    assert_eq!(page.hdr.paper_white_nits, Some(220));
    assert_eq!(page.hdr.peak_nits, Some(1000));
}

#[test]
fn game_hdr_follows_switches_library_reopen_and_reset() {
    use top_gfx::hdr::{AutoHdrMode, HdrSettings};
    use top_ui::settings::HdrEdit;
    let scratch = Scratch::new("desktop-game-hdr");
    let root = scratch.0.join("config");
    let first = counter(b'A');
    let second = counter(b'B');
    let one = write(&scratch.0, "one.bin", &first);
    let two = write(&scratch.0, "two.bin", &second);
    let key = game_key(&first);
    let other = game_key(&second);
    let change = |game: &str, edit, inherit| SettingsEdit::GameHdr {
        game: game.to_owned(),
        edit,
        inherit,
    };
    let mut app = desktop(&root);
    app.settings_edits(vec![
        SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Balanced)),
        SettingsEdit::Hdr(HdrEdit::PaperWhite(Some(220))),
        SettingsEdit::Hdr(HdrEdit::Peak(Some(1000))),
    ]);
    let global = app.display_hdr();
    app.open(&one).unwrap();
    pump(&mut app);
    assert_eq!(app.display_hdr(), global);
    let before = settle(&mut app);
    let id = game(&mut app).id;
    let edits = [
        HdrEdit::Mode(AutoHdrMode::Vivid),
        HdrEdit::PaperWhite(Some(350)),
        HdrEdit::Peak(Some(300)),
    ];
    app.settings_edits(edits.map(|edit| change(&key, edit, false)).into());
    let bright = HdrSettings {
        mode: AutoHdrMode::Vivid,
        paper_white_nits: Some(350),
        peak_nits: Some(300),
    };
    assert_eq!(app.display_hdr(), bright);
    assert!(
        app.hdr_output_note()
            .unwrap()
            .contains("higher than paper white")
    );
    app.settings_edits(vec![
        change(&other, HdrEdit::Mode(AutoHdrMode::Off), false),
        change(&other, HdrEdit::Peak(None), false),
    ]);
    assert_kept(&mut app, id, &before);
    assert_eq!(app.display_hdr(), bright);
    app.session_command(ShellCommand::BackToLibrary).unwrap();
    assert_eq!(app.display_hdr(), global);
    assert!(app.hdr_output_note().unwrap().contains("unavailable"));
    app.session_command(ShellCommand::ReturnToGame).unwrap();
    assert_eq!(app.display_hdr(), bright);
    app.open(&two).unwrap();
    let dim = HdrSettings {
        mode: AutoHdrMode::Off,
        peak_nits: None,
        ..global
    };
    assert_eq!(app.display_hdr(), dim);
    assert!(app.hdr_output_note().is_none());
    app.close().unwrap();
    assert_eq!(app.display_hdr(), global);
    drop(app);

    let mut app = desktop(&root);
    assert_eq!(app.display_hdr(), global);
    app.open(&two).unwrap();
    assert_eq!(app.display_hdr(), dim);
    app.open(&one).unwrap();
    assert_eq!(app.display_hdr(), bright);
    assert!(!app.presenter.backend.sync_hdr(app.display_hdr()).unwrap());
    app.settings_edits(edits.map(|edit| change(&key, edit, true)).into());
    assert_eq!(app.display_hdr(), global);
    assert!(!app.config.settings.game_options.contains_key(&key));
    app.close().unwrap();
    let saved = ConfigFile::open(root.join("config.toml")).unwrap();
    assert_eq!(saved.settings.hdr_settings_for(Some(&key)), global);
    assert_eq!(saved.settings.hdr_settings_for(Some(&other)), dim);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn game_shader_releases_hdr_to_the_library_and_resumes_with_the_game() {
    use top_gfx::hdr::AutoHdrMode;
    let scratch = Scratch::new("desktop-hdr-shader");
    let mut app = flow_running(&scratch, b'G');
    app.config.settings.auto_hdr = AutoHdrMode::Subtle;
    let key = game(&mut app).key.clone();
    app.apply(SettingsChange {
        game: Some(key),
        key: SHADER_KEY.into(),
        value: Some("scanlines".into()),
        apply: ApplySetting::Stored,
    })
    .unwrap();
    assert!(app.hdr_output_note().unwrap().contains("OpenGL"));
    app.session_command(ShellCommand::BackToLibrary).unwrap();
    pump(&mut app);
    assert!(!app.hdr_output_note().unwrap().contains("OpenGL"));
    app.session_command(ShellCommand::ReturnToGame).unwrap();
    pump(&mut app);
    assert!(app.hdr_output_note().unwrap().contains("OpenGL"));
    app.close().unwrap();
    assert!(!app.hdr_output_note().unwrap().contains("OpenGL"));
}

#[test]
fn auto_hdr_status_follows_the_output_headroom_and_peak_limit() {
    use super::presentation::hdr_note;
    use top_gfx::hdr::{AutoHdrMode, HdrOutputSpace, HdrSettings};
    use top_gfx_sdl::HdrStatus;
    let mut settings = HdrSettings {
        mode: AutoHdrMode::Vivid,
        ..HdrSettings::default()
    };
    for (output, label) in [
        (HdrOutputSpace::ExtendedLinear, "linear"),
        (HdrOutputSpace::Hdr10Pq, "HDR10"),
    ] {
        let status = HdrStatus {
            output,
            headroom: 3.25,
        };
        let note = hdr_note(settings, false, status).unwrap();
        assert!(note.contains(label) && note.contains("3.25"), "{note}");
    }
    settings.peak_nits = Some(203);
    let note = hdr_note(settings, false, HdrStatus::default()).unwrap();
    assert!(
        note.contains("SDR") && note.contains("paper white"),
        "{note}"
    );
}

#[test]
fn the_custom_shader_file_persists_and_its_error_reaches_the_video_page() {
    use crate::shading::CUSTOM;
    let scratch = Scratch::new("desktop-custom-shader");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let file = |page: top_ui::settings::VideoPage| page.shader_file.unwrap();
    assert!(file(app.video_page()).path.is_none());

    let preset = scratch.0.join("mine.slangp");
    app.set_shader_file(Some(preset.clone()));
    assert_eq!(
        file(app.video_page()).path,
        Some(preset.display().to_string())
    );
    let reopened = ConfigFile::open(root.join("config.toml")).unwrap();
    assert_eq!(reopened.settings.shader_file.as_ref(), Some(&preset));
    drop(reopened);

    // A preset that was turned off says why, and only for this choice.
    app.shader_off = Some(("scale4x", "Too slow.".into()));
    assert!(file(app.video_page()).error.is_none());
    app.shader_off = Some((CUSTOM, "Line 3 is wrong.".into()));
    assert_eq!(
        file(app.video_page()).error.as_deref(),
        Some("Line 3 is wrong.")
    );

    // Choosing a file, the same one too, tries again.
    app.set_shader_file(Some(preset));
    assert!(app.shader_off.is_none());
    app.settings_edit(SettingsEdit::ClearShaderFile, &[]);
    assert!(file(app.video_page()).path.is_none());
}

#[test]
fn the_vsync_toggle_persists_and_reaches_the_video_page() {
    let scratch = Scratch::new("desktop-vsync-toggle");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let page = app.video_page();
    assert!(page.vsync);
    assert!(page.renderer.starts_with("SDL"), "{}", page.renderer);
    app.vsync_refused = true;
    assert!(app.video_page().vsync_note.is_some());

    app.settings_edit(SettingsEdit::Vsync(false), &[]);
    assert!(!app.config.settings.vsync);
    assert!(!app.vsync_refused);
    let page = app.video_page();
    assert!(!page.vsync);
    assert!(page.vsync_note.is_none());
    let reopened = ConfigFile::open(root.join("config.toml")).unwrap();
    assert!(!reopened.settings.vsync);
    drop(reopened);

    app.settings_edit(SettingsEdit::Vsync(true), &[]);
    let reopened = ConfigFile::open(root.join("config.toml")).unwrap();
    assert!(reopened.settings.vsync);
}

#[test]
fn audio_output_edits_persist_and_reopen_the_output_at_once() {
    let scratch = Scratch::new("desktop-audio-output-edits");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let page = app.audio_output_page();
    assert!(page.driver.is_empty());
    assert!(page.device.is_empty());
    assert_eq!(page.latency_ms, 0);
    assert_eq!(page.latency_choices, super::audio::LATENCY_CHOICES);
    assert!(page.buffer_frames.is_none());

    app.settings_edit(SettingsEdit::AudioDevice("USB Headset".into()), &[]);
    // No game plays, so nothing reopens now; the next stream opens it.
    assert!(
        app.notice
            .as_ref()
            .is_none_or(|notice| !notice.0.contains("could not be reopened"))
    );
    app.settings_edit(SettingsEdit::AudioLatency(40), &[]);
    app.settings_edit(SettingsEdit::AudioDriver("pulseaudio".into()), &[]);
    let reopened = ConfigFile::open(root.join("config.toml")).unwrap();
    assert_eq!(reopened.settings.audio_device, "USB Headset");
    assert_eq!(reopened.settings.audio_latency_ms, 40);
    assert_eq!(reopened.settings.audio_driver, "pulseaudio");
    let page = app.audio_output_page();
    assert_eq!(page.device, "USB Headset");
    assert_eq!(page.latency_ms, 40);
    assert_eq!(page.driver, "pulseaudio");

    // Back to automatic: the keys leave the file.
    app.settings_edit(SettingsEdit::AudioDevice(String::new()), &[]);
    app.settings_edit(SettingsEdit::AudioLatency(0), &[]);
    app.settings_edit(SettingsEdit::AudioDriver(String::new()), &[]);
    let text = fs::read_to_string(root.join("config.toml")).unwrap();
    for key in ["audio_device", "audio_latency_ms", "audio_driver"] {
        assert!(!text.contains(key), "{key}: {text}");
    }
}

/// A host whose event pump publishes a number, and that records the number
/// each field latched.
#[derive(Clone, Default)]
struct PumpedInput {
    published: std::sync::Arc<std::sync::atomic::AtomicU64>,
    latched: std::sync::Arc<std::sync::Mutex<Vec<u64>>>,
}

impl PumpedInput {
    fn publish(&self, pump: u64) {
        self.published
            .store(pump, std::sync::atomic::Ordering::SeqCst);
    }
    fn latched(&self) -> Vec<u64> {
        self.latched.lock().unwrap().clone()
    }
}

impl input::InputProvider for PumpedInput {
    fn poll(&mut self, _: u64, _: &mut dyn FnMut(input::ControlChange)) {
        let pump = self.published.load(std::sync::atomic::Ordering::SeqCst);
        self.latched.lock().unwrap().push(pump);
    }
}

const TEST_REFRESH: Ratio = Ratio {
    numerator: 60,
    denominator: std::num::NonZeroU64::MIN,
};

/// Wait for the next picture that the core wants acknowledged. The core is
/// parked when this returns.
fn next_ticket(app: &mut Desktop<PumpedInput>) -> u64 {
    let mut ticket = None;
    wait_for("a synchronized field", || {
        ticket = app.refresh_game().1;
        ticket.is_some()
    });
    ticket.unwrap()
}

#[test]
fn input_pumped_after_a_swap_reaches_the_very_next_field() {
    let scratch = Scratch::new("desktop-held-present");
    let rom = write(&scratch.0, "test.bin", &synthetic_cartridge());
    let input = PumpedInput::default();
    let mut app = desktop_with_input(&scratch.0.join("config"), input.clone());
    app.open(&rom).unwrap();
    app.set_refresh(Some(TEST_REFRESH)).unwrap();

    let mut ticket = next_ticket(&mut app);
    for pump in 1..=5 {
        let before = input.latched();
        // The swap returned. The core stays parked until the next pump.
        app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
        assert!(app.holds_present());
        barrier(&mut app);
        assert_eq!(input.latched(), before, "latched before the pump");

        input.publish(pump);
        app.release_present(&[]);
        assert!(!app.holds_present());
        let acknowledged = ticket;
        ticket = next_ticket(&mut app);
        let mut expected = before;
        expected.push(pump);
        assert_eq!(input.latched(), expected, "one field, with this pump");

        // Nothing is left to release, and a second acknowledgement of the
        // same picture does not start a field.
        app.release_present(&[]);
        game(&mut app)
            .core
            .runtime
            .presented(acknowledged, top_gfx::PresentFeedback::default())
            .unwrap();
        barrier(&mut app);
        assert_eq!(input.latched(), expected);
    }

    // A picture of a game on the timer has nothing to hold.
    app.hold_present(None, top_gfx::PresentFeedback::default());
    assert!(!app.holds_present());
    // Quitting with the core parked on a held picture still closes it.
    app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
    app.close().unwrap();
    app.release_present(&[]);
}

#[test]
fn a_held_present_never_stalls_the_core_or_reaches_another_game() {
    let scratch = Scratch::new("desktop-held-present-paths");
    let first = write(&scratch.0, "first.bin", &synthetic_cartridge());
    let second = write(&scratch.0, "second.bin", &counter(b'H'));
    let input = PumpedInput::default();
    let mut app = desktop_with_input(&scratch.0.join("config"), input.clone());
    app.open(&first).unwrap();
    app.set_refresh(Some(TEST_REFRESH)).unwrap();

    // The refresh is withdrawn (minimized window, lost renderer, a shader
    // preset, compare): the timer runs without the acknowledgement.
    let ticket = next_ticket(&mut app);
    app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
    app.set_refresh(None).unwrap();
    let fields = input.latched().len();
    wait_for("fields on the timer", || input.latched().len() > fields + 2);
    // Back in sync before the stale one goes out: it starts nothing.
    app.set_refresh(Some(TEST_REFRESH)).unwrap();
    let ticket = next_ticket(&mut app);
    let parked = input.latched();
    app.release_present(&[]);
    barrier(&mut app);
    assert_eq!(input.latched(), parked);

    // A pause between the swap and the pump, then a resume after it.
    app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
    command(&mut game(&mut app).core, Command::Pause);
    app.release_present(&[]);
    command(&mut game(&mut app).core, Command::Resume);
    let ticket = next_ticket(&mut app);
    // Both between the swap and the pump.
    app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
    command(&mut game(&mut app).core, Command::Pause);
    command(&mut game(&mut app).core, Command::Resume);
    let ticket = next_ticket(&mut app);
    app.release_present(&[]);

    // Another game starts between the swap and the pump. Its own first
    // ticket is not the one that was held.
    app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
    app.open(&second).unwrap();
    app.set_refresh(Some(TEST_REFRESH)).unwrap();
    let ticket = next_ticket(&mut app);
    let parked = input.latched();
    app.release_present(&[]);
    barrier(&mut app);
    assert_eq!(input.latched(), parked);
    app.hold_present(Some(ticket), top_gfx::PresentFeedback::default());
    app.release_present(&[]);
    next_ticket(&mut app);
    assert_eq!(input.latched().len(), parked.len() + 1);
    app.close().unwrap();
}
