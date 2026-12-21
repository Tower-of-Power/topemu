// SPDX-License-Identifier: MPL-2.0
use std::{
    fs,
    path::Path,
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::{Key, Modifiers, Painter, UiEvent, UiInput, shell::ShellCommand};

use super::*;
use crate::{desktop::settings_ui, launch::tests::Scratch, load_error::tests::synthetic_cartridge};

fn compatible_cart() -> Vec<u8> {
    let mut cart = synthetic_cartridge();
    // Independently constructed header with key AB6348E9. The checksum
    // is an input to the fingerprint and need not match this synthetic ROM.
    cart[0x100..0x200].fill(0);
    cart[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    cart[0x120..0x122].copy_from_slice(&0xacc8_u16.to_be_bytes());
    cart[0x180..0x18e].copy_from_slice(b"GM T-012340-00");
    cart[0x18e..0x190].copy_from_slice(&0x2e8b_u16.to_be_bytes());
    cart
}

#[test]
fn xband_library_classifies_normalized_headers_and_remembers_an_exact_member() {
    let scratch = Scratch::new("xband-choices");
    let known = scratch.0.join("Known only by its header.md");
    let other = scratch.0.join("Mortal Kombat (World).md");
    fs::write(&known, compatible_cart()).unwrap();
    fs::write(&other, synthetic_cartridge()).unwrap();
    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    let rows = scan.games.into_iter().map(|row| Row {
        source: row.source,
        compatible: row.xband_compatible,
        incompatible_board: None,
    });
    let game = Source::file(other);
    let member = Source::archive_member(known.clone(), 42, "Games/A.md".into());
    let mut config = Config::default();
    let modem = Source::file("Modem.md");
    let other_modem = Source::file("Other modem.md");
    assert!(
        remember(
            &mut config,
            "another-modem",
            Family::MegaDrive,
            &other_modem,
            &member
        )
        .unwrap()
    );
    assert!(remember(&mut config, "this-modem", Family::MegaDrive, &modem, &game).unwrap());
    let document = toml::to_string(&config).unwrap();
    let mut config: Config = toml::from_str(&document).unwrap();
    assert_eq!(remembered(&config, "another-modem"), Some(member));
    assert_eq!(
        recent(&config)
            .map(|(source, family, _)| (source, family))
            .collect::<Vec<_>>(),
        [
            (other_modem, Family::MegaDrive),
            (modem.clone(), Family::MegaDrive)
        ]
    );
    forget_recent(&mut config, &modem);
    assert_eq!(recent(&config).count(), 1);
    assert_eq!(remembered(&config, "this-modem"), Some(game.clone()));
    let prompt = Prompt::new(
        Family::MegaDrive,
        modem,
        None,
        remembered(&config, "this-modem"),
        None,
        rows,
    );
    assert_eq!(prompt.sources, [Source::file(known), game]);
    assert!(prompt.candidates[0].compatible);
    assert!(!prompt.candidates[1].compatible);
}

#[test]
fn xband_archive_and_file_choices_are_checked_before_selection() {
    use std::io::Write as _;

    let scratch = Scratch::new("xband-validate");
    let archive = scratch.0.join("game.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    zip.start_file("New name.md", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&compatible_cart()).unwrap();
    zip.finish().unwrap();
    let stale = Source::archive_member(archive.clone(), 0, "Previous name.md".into());
    let mut prompt = Prompt::new(
        Family::MegaDrive,
        Source::file("Modem.md"),
        None,
        None,
        None,
        [Row {
            source: stale.clone(),
            compatible: true,
            incompatible_board: None,
        }],
    );
    validate_pick(&mut prompt, stale, false);
    assert!(prompt.sources.is_empty());

    let invalid = scratch.0.join("invalid.md");
    fs::write(&invalid, b"not a cartridge").unwrap();
    validate_pick(&mut prompt, Source::file(invalid), true);
    assert!(
        matches!(&prompt.picker.validation, Some(Validation::Refused(reason))
        if reason.contains("Choose a Mega Drive cartridge"))
    );
    assert!(prompt.sources.is_empty());

    let huge = scratch.0.join("disc.bin");
    fs::File::create(&huge)
        .unwrap()
        .set_len(33 * 1024 * 1024 + 1)
        .unwrap();
    validate_pick(&mut prompt, Source::file(huge), true);
    assert!(
        matches!(&prompt.picker.validation, Some(Validation::Refused(reason))
        if reason.contains("Oversized cartridge"))
    );
    assert!(prompt.sources.is_empty());

    validate_pick(&mut prompt, Source::file(archive), true);
    assert!(prompt.picker.validation.is_none());
    assert!(prompt.candidates[0].compatible);
    assert_eq!(
        prompt.sources[0].member.as_ref().unwrap().name(),
        "New name.md"
    );
}

fn validate_pick(prompt: &mut Prompt, source: Source, explicit: bool) {
    prompt.validate(source, explicit).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !prompt.poll_validation() {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
}

#[test]
fn xband_remembered_validation_preserves_a_new_selection_after_rescan() {
    let first = Source::file("First.md");
    let selected = Source::file("Selected.md");
    let remembered = Source::archive_member("Remembered.zip".into(), 0, "Game.md".into());
    let rows = [
        Row {
            source: first.clone(),
            compatible: false,
            incompatible_board: None,
        },
        Row {
            source: selected.clone(),
            compatible: false,
            incompatible_board: None,
        },
    ];
    let mut prompt = Prompt::new(
        Family::MegaDrive,
        Source::file("Modem.md"),
        None,
        None,
        None,
        rows.clone(),
    );
    let (send, receive) = mpsc::channel();
    prompt.validation = Some(ValidationWork {
        receive,
        source: remembered.clone(),
        explicit: false,
        selection: Some(first),
    });
    prompt.picker.select(1);
    prompt.replace_rows(
        [Row {
            source: Source::file("Added.md"),
            compatible: false,
            incompatible_board: None,
        }]
        .into_iter()
        .chain(rows),
        Some(&selected),
    );
    send.send(Ok((remembered.clone(), true))).unwrap();
    assert!(prompt.poll_validation());
    assert_eq!(prompt.selected_source(), Some(&selected));
    assert_eq!(
        prompt.extra,
        Some(Row {
            source: remembered,
            compatible: true,
            incompatible_board: None,
        })
    );
}

#[test]
fn xband_remembered_validation_keeps_search_text_when_selecting_remembered_game() {
    use top_ui::{
        UiBridge,
        accesskit::{Action, ActionRequest, Role, TreeId},
    };

    let first = Source::file("First.md");
    let other = Source::file("Match.md");
    let remembered = Source::archive_member("Remembered.zip".into(), 0, "Game.md".into());
    let mut prompt = Prompt::new(
        Family::MegaDrive,
        Source::file("Modem.md"),
        None,
        None,
        None,
        [
            Row {
                source: first.clone(),
                compatible: false,
                incompatible_board: None,
            },
            Row {
                source: other,
                compatible: false,
                incompatible_board: None,
            },
        ],
    );
    let (send, receive) = mpsc::channel();
    prompt.validation = Some(ValidationWork {
        receive,
        source: remembered.clone(),
        explicit: false,
        selection: Some(first),
    });

    let mut bridge = UiBridge::default();
    let mut tick = 0.0;
    let mut draw = |prompt: &mut Prompt, events: Vec<UiEvent>| {
        tick += 0.1;
        let mut frame = bridge.run(
            UiInput {
                size: [720, 480],
                scale: 1.,
                time: tick,
                focused: true,
            },
            events,
            |ui| {
                let _ = prompt.show(ui);
            },
        );
        frame.textures.clear();
        frame
    };
    draw(&mut prompt, vec![]);
    let frame = draw(&mut prompt, vec![]);
    let tree = frame.accessibility.unwrap();
    let (search_id, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::TextInput
                && node.labelled_by().iter().any(|id| {
                    tree.nodes.iter().any(|(other, label)| {
                        other == id && label.value() == Some("Search other games")
                    })
                })
        })
        .expect("search field must have an accessible label");
    draw(
        &mut prompt,
        vec![UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: *search_id,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    draw(&mut prompt, vec![UiEvent::Text("Match".into())]);
    assert_eq!(prompt.picker.search(), "Match");

    send.send(Ok((remembered.clone(), true))).unwrap();
    assert!(prompt.poll_validation());
    assert_eq!(prompt.selected_source(), Some(&remembered));
    assert_eq!(prompt.picker.search(), "Match");
}

#[test]
#[ignore = "requires the private modem image in TOP_XBAND_ROM"]
fn xband_desktop_starts_and_restarts_the_selected_pair() {
    let Some(modem) = std::env::var_os("TOP_XBAND_ROM") else {
        eprintln!("skipped: supply the private modem image with TOP_XBAND_ROM");
        return;
    };
    let scratch = Scratch::new("xband-desktop");
    let library = scratch.0.join("library");
    fs::create_dir(&library).unwrap();
    let modem = copy_game(Path::new(&modem), &library);
    let other = library.join("Test Cartridge.md");
    fs::write(&other, synthetic_cartridge()).unwrap();
    let selected = copy_compatible_game(&library);
    let mut app = Desktop::new(
        top_runtime::config::ConfigFile::open(scratch.0.join("config.toml")).unwrap(),
        crate::folders::Folders::legacy(scratch.0.clone()),
        top_gfx_sdl::SdlBackend::default(),
        Err("no audio in tests".into()),
        top_platform_sdl::SdlInput::default(),
    );
    app.config.settings.content_paths.push(library);
    app.scan();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.library.poll() {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    app.publish_library();
    let row = app
        .library
        .listed()
        .into_iter()
        .find(|(_, row)| row.details.xband)
        .unwrap()
        .0;
    app.launch(row);
    finish(&mut app);
    assert!(app.game.is_none());
    assert!(app.ui_owns_input());
    assert_eq!(
        app.xband_prompt
            .as_ref()
            .unwrap()
            .candidates
            .iter()
            .filter(|row| row.compatible)
            .count(),
        if std::env::var_os("TOP_XBAND_FIXTURES").is_some() {
            3
        } else {
            1
        }
    );

    let mut render = Render::new();
    render.capture(&mut app, "insert-game.png");
    let answer = render.key(&mut app, Key::Enter).unwrap();
    let Answer::Start(index) = answer else {
        panic!("expected Start, got {answer:?}")
    };
    assert_eq!(
        app.xband_prompt.as_ref().unwrap().sources[index].path,
        selected
    );
    app.start_xband_choice(index);
    finish(&mut app);
    let running = app.game.as_ref().unwrap();
    let first = running.id;
    let key = running.key.clone();
    let first_slot = running.xband.as_ref().unwrap().slot_dir.clone();
    assert_eq!(running.xband.as_ref().unwrap().game.path, selected);
    app.save_config();
    assert_eq!(
        remembered(&app.config.settings, &key).unwrap().path,
        selected
    );

    // Reopening via Start File offers the previously selected game.
    app.game_picker_choice(Ok(Some(modem.clone()))).unwrap();
    finish(&mut app);
    assert_eq!(app.game.as_ref().unwrap().id, first);
    render.settle(&mut app);
    assert_eq!(render.key(&mut app, Key::Escape), Some(Answer::Cancel));
    app.xband_prompt = None;
    restart_from_settings(&mut app, &mut render, &other, first);
    let running = app.game.as_ref().unwrap();
    assert_ne!(running.id, first);
    assert_eq!(running.xband.as_ref().unwrap().game.path, other);
    assert_ne!(running.xband.as_ref().unwrap().slot_dir, first_slot);

    app.library.forget(modem.parent().unwrap(), &[]);
    app.publish_library();
    let (&recent, source) = app.recent_xband.iter().next().unwrap();
    assert_eq!(source.path, modem);
    app.launch(recent);
    finish(&mut app);
    render.settle(&mut app);
    let Some(Answer::Start(index)) = render.key(&mut app, Key::Enter) else {
        panic!("recent XBAND did not preselect the last game");
    };
    assert_eq!(app.xband_prompt.take().unwrap().sources[index].path, other);

    app.close().unwrap();
}

fn restart_from_settings(
    app: &mut Desktop,
    render: &mut Render,
    other: &Path,
    first: top_ui::game_list::GameId,
) {
    // The Settings page opens Cartridge for the running peripheral.
    let mut opener_bridge = top_ui::UiBridge::default();
    let mut opener_frame = opener_bridge.run(Render::input(), [], |ui| {
        let output = top_ui::shell::ShellOutput {
            settings_opener: Some(ui.button("Game Settings")),
            commands: vec![ShellCommand::OpenGameSettings],
            ..Default::default()
        };
        settings_ui::open_settings(
            &mut app.settings_window,
            &output,
            app.game.as_ref(),
            app.shell.library.view.system,
        );
    });
    opener_frame.textures.clear();
    app.refresh_cartridge_page();
    assert!(app.cartridge_page.as_ref().unwrap().2.xband.is_some());
    app.notice = None;
    render.capture(app, "game-settings.png");
    app.settings_edits(vec![top_ui::settings::SettingsEdit::ChangeXbandGame]);
    assert!(app.xband_prompt.as_ref().unwrap().mounted.is_some());
    render.settle(app);
    assert_eq!(
        render.key(app, Key::Enter),
        None,
        "the current pair needs no restart"
    );
    app.xband_prompt
        .as_mut()
        .unwrap()
        .select(&Source::file(other), false);
    assert_eq!(app.game.as_ref().unwrap().id, first);
    render.capture(app, "restart-with-game.png");
    let answer = render.key(app, Key::Enter).unwrap();
    let Answer::Start(index) = answer else {
        panic!("expected restart, got {answer:?}")
    };
    app.start_xband_choice(index);
    finish(app);
}

fn copy_compatible_game(library: &Path) -> PathBuf {
    if let Some(fixtures) = std::env::var_os("TOP_XBAND_FIXTURES") {
        let fixtures = Path::new(&fixtures);
        for title in [
            "NBA Jam (USA, Europe).md",
            "NBA Jam (USA, Europe) (Rev 1).md",
        ] {
            copy_game(&fixtures.join(title), library);
        }
        copy_game(&fixtures.join("Mortal Kombat (World).md"), library)
    } else {
        let selected = library.join("Compatible Fixture.md");
        fs::write(&selected, compatible_cart()).unwrap();
        selected
    }
}

fn copy_game(source: &Path, directory: &Path) -> PathBuf {
    let destination = directory.join(source.file_name().unwrap());
    fs::copy(source, &destination).unwrap();
    destination
}

fn finish(app: &mut Desktop) {
    app.loading.as_mut().unwrap().wait_until_prepared();
    assert!(app.poll_load());
}

struct Render {
    output: Option<PathBuf>,
    backend: Reference,
    painter: Painter,
    textures: top_ui::TexturesDelta,
}

impl Render {
    const SIZE: [u32; 2] = [1000, 670];

    fn new() -> Self {
        let output = std::env::var_os("TOP_XBAND_REVIEW_PNGS").map(PathBuf::from);
        let mut backend = Reference::default();
        if let Some(path) = &output {
            fs::create_dir_all(path).unwrap();
            backend
                .configure_surface(&SurfaceConfig { size: Self::SIZE })
                .unwrap();
        }
        Self {
            output,
            backend,
            painter: Painter::default(),
            textures: top_ui::TexturesDelta::default(),
        }
    }

    fn input() -> UiInput {
        UiInput {
            size: Self::SIZE,
            scale: 1.,
            time: 1.,
            focused: true,
        }
    }

    fn pass(&mut self, app: &mut Desktop, events: Vec<UiEvent>, paint: bool) -> Option<Answer> {
        let (mut ui, shell, _) = app.layout(Self::input(), false, events);
        if self.output.is_some() {
            self.textures.append(ui.textures);
        } else {
            ui.textures.clear();
        }
        if paint && self.output.is_some() {
            let mut frame = self.backend.begin_frame().unwrap();
            self.painter
                .paint(
                    &mut self.backend,
                    &mut frame,
                    ui.pixels_per_point,
                    std::mem::take(&mut self.textures),
                    &ui.meshes,
                    |_| {},
                )
                .unwrap();
            self.backend
                .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                .unwrap();
        }
        shell
            .commands
            .into_iter()
            .find_map(|command| match command {
                ShellCommand::XbandPicker(answer) => Some(answer),
                _ => None,
            })
    }

    fn settle(&mut self, app: &mut Desktop) {
        for _ in 0..3 {
            self.pass(app, vec![], false);
        }
    }

    fn key(&mut self, app: &mut Desktop, key: Key) -> Option<Answer> {
        self.pass(
            app,
            [true, false]
                .map(|pressed| UiEvent::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .into(),
            false,
        )
    }

    fn capture(&mut self, app: &mut Desktop, name: &str) {
        self.settle(app);
        self.pass(app, vec![], true);
        if let Some(directory) = &self.output {
            let [w, h] = Self::SIZE;
            let mut pixels = vec![0; (w * h * 4) as usize];
            self.backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
            let mut encoder =
                png::Encoder::new(fs::File::create(directory.join(name)).unwrap(), w, h);
            encoder.set_color(png::ColorType::Rgba);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pixels)
                .unwrap();
        }
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        self.textures.clear();
    }
}

fn synthetic_snes_rom(title: &[u8; 21], map_mode: u8, cart_type: u8, sram_exp: u8) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0] = 0x78; // SEI
    rom[1] = 0xdb; // STP
    let base = 0x7FC0;
    rom[base..base + 21].copy_from_slice(title);
    rom[base + 0x15] = map_mode;
    rom[base + 0x16] = cart_type;
    rom[base + 0x17] = 0x05;
    rom[base + 0x18] = sram_exp;
    rom[base + 0x3C..base + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
    rom[base + 0x1C..base + 0x20].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
    let mut sum: u16 = 0;
    for &byte in &rom {
        sum = sum.wrapping_add(u16::from(byte));
    }
    let complement = sum ^ 0xFFFF;
    rom[base + 0x1C..base + 0x1E].copy_from_slice(&complement.to_le_bytes());
    rom[base + 0x1E..base + 0x20].copy_from_slice(&sum.to_le_bytes());
    rom
}

#[test]
fn snes_xband_library_ordering_coprocessor_flags_and_validation() {
    let scratch = Scratch::new("snes-xband-choices");
    let compatible_rom = synthetic_snes_rom(b"SNES XBAND COMPAT    ", 0x20, 0x02, 0x03);
    let other_rom = synthetic_snes_rom(b"SNES XBAND OTHER     ", 0x20, 0x00, 0x00);
    let sa1_rom = synthetic_snes_rom(b"SNES XBAND SA1 GAME  ", 0x23, 0x35, 0x03);

    let compat_fp =
        top_content::snes::snes_xband_header_fingerprint(&compatible_rom, false).unwrap();
    let mut synth_modem = vec![0u8; 0x1000];
    synth_modem[0x200..0x202].copy_from_slice(&compat_fp.0.to_le_bytes());
    synth_modem[0x202..0x204].copy_from_slice(&compat_fp.1.to_le_bytes());
    let fingerprints = Arc::new(SnesXbandFingerprints::from_modem(&synth_modem, None));

    let compat_path = scratch.0.join("Z Compatible.sfc");
    let other_path = scratch.0.join("A Plain Game.sfc");
    let sa1_path = scratch.0.join("B SA1 Game.sfc");
    fs::write(&compat_path, &compatible_rom).unwrap();
    fs::write(&other_path, &other_rom).unwrap();
    fs::write(&sa1_path, &sa1_rom).unwrap();

    let scan =
        crate::library::scan(std::slice::from_ref(&scratch.0), &AtomicBool::new(false)).unwrap();
    assert_eq!(scan.games.len(), 3);
    let matched = fingerprints.match_candidates(
        scan.games
            .iter()
            .filter(|row| row.snes_xband_incompatible_board.is_none())
            .filter_map(|row| row.snes_xband_fingerprint),
    );
    let rows = scan.games.into_iter().map(|row| {
        let incompatible_board = row.snes_xband_incompatible_board;
        let compatible = incompatible_board.is_none()
            && row
                .snes_xband_fingerprint
                .is_some_and(|fp| matched.contains(&fp));
        Row {
            source: row.source,
            compatible,
            incompatible_board,
        }
    });
    let mut prompt = Prompt::new(
        Family::Snes,
        Source::file("XBAND (USA).sfc"),
        Some(fingerprints),
        None,
        None,
        rows,
    );
    // Compatible game first, then other plain game, then incompatible SA-1 board last.
    assert_eq!(
        prompt.sources,
        [
            Source::file(compat_path.clone()),
            Source::file(other_path),
            Source::file(sa1_path.clone()),
        ]
    );
    assert!(prompt.candidates[0].compatible);
    assert_eq!(prompt.candidates[0].incompatible_board, None);
    assert!(!prompt.candidates[1].compatible);
    assert_eq!(prompt.candidates[1].incompatible_board, None);
    assert!(!prompt.candidates[2].compatible);
    assert_eq!(
        prompt.candidates[2].incompatible_board.as_deref(),
        Some("SA-1")
    );

    // Explicit file validation refuses incompatible coprocessor boards and accepts plain SNES games.
    validate_pick(&mut prompt, Source::file(sa1_path), true);
    assert!(matches!(
        &prompt.picker.validation,
        Some(Validation::Refused(reason)) if reason.contains("SA-1")
    ));
    validate_pick(&mut prompt, Source::file(compat_path), true);
    assert!(prompt.picker.validation.is_none());
    assert!(prompt.candidates[0].compatible);
}

#[test]
fn snes_xband_per_modem_persistence_keeps_family_and_separate_choices() {
    let scratch = Scratch::new("snes-xband-persist");
    let us_game = scratch.0.join("Mario Kart (USA).sfc");
    let jp_game = scratch.0.join("Panel de Pon (Japan).sfc");
    let md_game = scratch.0.join("Mortal Kombat.md");
    for path in [&us_game, &jp_game, &md_game] {
        fs::write(path, [0u8; 16]).unwrap();
    }
    let us_modem = Source::file("XBAND (USA) (v1.0.1).sfc");
    let jp_modem = Source::file("XBAND (Japan).sfc");
    let md_modem = Source::file("XBAND (USA).md");
    let mut config = Config::default();

    assert!(
        remember(
            &mut config,
            "snes-us-key",
            Family::Snes,
            &us_modem,
            &Source::file(&us_game),
        )
        .unwrap()
    );
    assert!(
        remember(
            &mut config,
            "snes-jp-key",
            Family::Snes,
            &jp_modem,
            &Source::file(&jp_game),
        )
        .unwrap()
    );
    assert!(
        remember(
            &mut config,
            "md-us-key",
            Family::MegaDrive,
            &md_modem,
            &Source::file(&md_game),
        )
        .unwrap()
    );

    let document = toml::to_string(&config).unwrap();
    let mut reloaded: Config = toml::from_str(&document).unwrap();
    assert_eq!(
        remembered(&reloaded, "snes-us-key"),
        Some(Source::file(&us_game))
    );
    assert_eq!(
        remembered(&reloaded, "snes-jp-key"),
        Some(Source::file(&jp_game))
    );
    assert_eq!(
        remembered(&reloaded, "md-us-key"),
        Some(Source::file(&md_game))
    );

    let recents: Vec<_> = recent(&reloaded)
        .map(|(source, family, _)| (source, family))
        .collect();
    assert!(recents.contains(&(us_modem.clone(), Family::Snes)));
    assert!(recents.contains(&(jp_modem.clone(), Family::Snes)));
    assert!(recents.contains(&(md_modem, Family::MegaDrive)));

    // Forgetting recent only clears last_launch while keeping remembered game choice.
    assert!(forget_recent(&mut reloaded, &us_modem));
    assert_eq!(
        remembered(&reloaded, "snes-us-key"),
        Some(Source::file(&us_game))
    );
    assert!(recent(&reloaded).all(|(source, _, _)| source != us_modem));
}
