// SPDX-License-Identifier: MPL-2.0
#[test]
fn database_browser_golden_and_verified_ips_boot() {
    let scratch = Scratch::new("hack-browser");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    app.folder_edit(FolderEdit::OnlineDatabase(false), &[]);
    let base = synthetic_cartridge();
    let result = crate::games_index::tests::fixture(&root.join("Cache/games"), &base);
    let source = write(&scratch.0, "Color Quest.bin", &base);
    app.open(&source).unwrap();
    app.find_hacks(None).unwrap();
    wait_for("cached hacks", || {
        app.poll_hacks();
        app.hack_browser.as_ref().unwrap().ready()
    });
    wait_for("fixture screenshot", || {
        app.poll_hacks();
        !app.hack_browser.as_ref().unwrap().view.pictures.is_empty()
    });
    let mut presenter = Presenter::new(top_gfx::reference::Reference::default());
    let size = [1152, 720];
    let mut hashes = Vec::new();
    for (index, name) in [(0, "hack-browser-compatible.png"), (1, "hack-browser.png")] {
        if index == 1 {
            app.hack_browser.as_mut().unwrap().select_incompatible();
        }
        for i in 0..4 {
            let frame = app.bridge.run(
                top_ui::UiInput {
                    time: f64::from(i + 4 * index) * 0.1,
                    size,
                    scale: 1.,
                    focused: true,
                },
                Vec::new(),
                |ui| {
                    app.hack_browser.as_mut().unwrap().show(ui);
                },
            );
            presenter
                .draw(size, None, frame, Vsync::Off, None, None)
                .unwrap();
        }
        let png = presenter.screenshot_png().unwrap();
        if let Some(dir) = std::env::var_os("TOP_UI_DUMP") {
            fs::write(PathBuf::from(dir).join(name), &png).unwrap();
        }
        hashes.push(crate::game_key(&png));
    }
    assert_eq!(
        hashes,
        [
            crate::game_key(include_bytes!("../../tests/hack-browser-compatible.png")),
            crate::game_key(include_bytes!("../../tests/hack-browser.png"))
        ]
    );
    app.hack_browser.as_ref().unwrap().request_play();
    wait_for("patched game", || {
        app.poll_hacks();
        app.game.as_ref().unwrap().key == game_key(&result)
    });
    barrier(&mut app);
    assert_eq!(game(&mut app).title, "Arcade colors");
    assert_eq!(game(&mut app).patched.as_deref(), Some(&result));
    assert_eq!(fs::read(source).unwrap(), base);
    app.close().unwrap();
}

/// Optional local check against the published games pilot. Reads the owner's file in place.
#[test]
#[ignore = "requires TOP_HACK_BASE and access to the games database"]
fn online_hack_pilot() {
    let source = PathBuf::from(std::env::var_os("TOP_HACK_BASE").expect("set TOP_HACK_BASE"));
    let scratch = Scratch::new("online-pilot");
    let mut app = desktop(&scratch.0);
    app.folder_edit(FolderEdit::OnlineDatabase(true), &[]);
    app.open(&source).unwrap();
    let before = game(&mut app).id;
    app.find_hacks(None).unwrap();
    wait_for("pilot lookup", || {
        app.poll_hacks();
        app.hack_browser.as_ref().unwrap().ready()
    });
    wait_for("pilot screenshots", || {
        app.poll_hacks();
        app.hack_browser.as_ref().unwrap().view.pictures.len() == 2
    });
    let pictures = &app.hack_browser.as_ref().unwrap().view.pictures;
    assert!(
        pictures
            .iter()
            .all(|p| matches!(p, top_ui::hacks::Picture::Image { .. }))
    );
    let cache = crate::games_index::Cache::new(
        scratch.0.join("Cache/games"),
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let clean = "a5aad1d108046d9388e33247610dafb4c6516e0b";
    let family = crate::games_index::lookup(&cache, "md", clean).unwrap();
    assert!(
        family
            .iter()
            .any(|h| h.name == "Street Fighter II Remastered" && h.base.sha1 != clean)
    );
    app.hack_browser.as_ref().unwrap().request_play();
    wait_for("pilot boot", || {
        app.poll_hacks();
        game(&mut app).id != before
    });
    barrier(&mut app);
    let game = game(&mut app);
    assert_eq!(
        crate::games_index::tests::hash(game.patched.as_ref().unwrap()),
        "a91d435642f708eaac5fc597e945c936193d29b1"
    );
    assert_eq!(game.title, "Street Fighter II Remastered");
    app.close().unwrap();
}

#[test]
fn library_hack_opens_at_the_chosen_entry_after_browser_sorting() {
    let scratch = Scratch::new("library-hack-selection");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    app.folder_edit(FolderEdit::OnlineDatabase(false), &[]);
    let base = synthetic_cartridge();
    crate::games_index::tests::fixture(&root.join("Cache/games"), &base);
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    write(&roms, "Color Quest.md", &base);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    let id = app.library.listed()[0].0;
    let mut alternate = None;
    wait_for("the library's alternate hack", || {
        app.poll_choices();
        alternate = app.shell.library.database_game(id).and_then(|game| {
            game.hacks.iter().position(|hack| hack.id == "alternate")
        });
        alternate.is_some()
    });
    app.find_library_hack(id, alternate.unwrap()).unwrap();
    wait_for("the selected hack", || {
        app.poll_hacks();
        app.hack_browser.as_ref().unwrap().ready()
    });
    // The browser puts the exact dump first, then the alternate dump.
    assert_eq!(app.hack_browser.as_ref().unwrap().view.selected, 1);
}

#[test]
fn a_local_patch_file_starts_the_game_under_its_own_identity() {
    let scratch = Scratch::new("patch-file");
    let mut app = desktop(&scratch.0.join("config"));
    let base = synthetic_cartridge();
    let source = write(&scratch.0, "Color Quest.md", &base);
    let ips = write(&scratch.0, "Red quest.ips", b"PATCH\x00\x01\x70\x00\x01ZEOF");
    let mut result = base.clone();
    result[0x170] = b'Z';

    app.open(&source).unwrap();
    let original = game(&mut app).files.clone();
    app.apply_patch_file(None, &ips);
    barrier(&mut app);
    let running = game(&mut app);
    assert_eq!(running.title, "Red quest");
    assert_eq!(running.key, game_key(&result));
    assert_eq!(running.patched.as_deref(), Some(&result));
    assert_ne!(running.files.save, original.save);
    assert_ne!(running.files.slots, original.slots);
    let notice = &app.notice.as_ref().unwrap().0;
    assert_eq!(notice, &top_i18n::t!("shell-notice-patch-unchecked"));

    // The patch would leave the running image as it is, and the other file is
    // no patch. Neither stops the game.
    let text = write(&scratch.0, "readme.ips", b"not a patch");
    for refused in [&ips, &text] {
        let before = game(&mut app).id;
        app.apply_patch_file(None, refused);
        assert_eq!(game(&mut app).id, before);
        assert_eq!(game(&mut app).key, game_key(&result));
    }
    assert_eq!(fs::read(&source).unwrap(), base);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 4);
    app.close().unwrap();
}

fn rom_overlay(folder: &Path, name: &str, base: &[u8], at: usize, byte: u8) {
    let path = folder.join(name);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("data.bin"), [byte]).unwrap();
    let sha1 = crate::games_index::rom_sha1(base);
    fs::write(
        path.join("pack.toml"),
        format!(
            "format = 1\nkind = \"overlay\"\n[pack]\nid = \"{name}\"\nname = \"{name}\"\n\
             version = \"1\"\n[[game]]\nrom-sha1 = \"{sha1}\"\n[overlay]\nform = \"bytes\"\n\
             [[bytes]]\nat = {at}\nfile = \"data.bin\"\n"
        ),
    )
    .unwrap();
}

#[test]
fn the_library_lists_and_starts_the_variants_that_packs_make() {
    use top_ui::{
        UiEvent,
        accesskit::{Action, ActionRequest, Role, TreeId},
        game_list::SidebarData,
    };

    let scratch = Scratch::new("pack-variants");
    let mut app = desktop(&scratch.0.join("config"));
    let base = synthetic_cartridge();
    let mut middle = base.clone();
    middle[0x170] = b'X';
    let mut result = middle.clone();
    result[0x171] = b'Y';
    let packs = app.folders.path(DataFolder::Packs, &app.config.settings);
    rom_overlay(&packs, "first", &base, 0x170, b'X');
    rom_overlay(&packs, "second", &middle, 0x171, b'Y');
    // Leads back to the base, so it makes no variant.
    rom_overlay(&packs, "undo", &middle, 0x170, base[0x170]);
    // Past the end of the ROM.
    rom_overlay(&packs, "wrong", &base, base.len(), b'Z');
    fs::create_dir(packs.join("broken")).unwrap();
    fs::write(packs.join("broken/pack.toml"), "format = 1\n").unwrap();
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    let rom = write(&roms, "Color Quest.md", &base);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    let id = app.library.listed()[0].0;

    let source = app.library.source_of(id).unwrap().clone();
    let facts = super::variants::read(&app.config.settings, &source, &packs, Vec::new());
    let listed: Vec<Vec<_>> = facts
        .variants
        .iter()
        .map(|variant| variant.links.iter().map(|link| link.name.as_str()).collect())
        .collect();
    assert_eq!(listed, [vec!["first"], vec!["first", "second"], vec!["wrong"]]);
    let chain = &facts.variants[1];
    assert_eq!(chain.base, crate::games_index::rom_sha1(&base));
    assert_eq!(chain.result, Ok(crate::games_index::rom_sha1(&result)));
    assert!(chain.links.iter().all(|link| link.digest.is_some()));
    assert!(facts.variants[2].result.is_err());
    assert_eq!(facts.refused_packs.len(), 1);
    assert_eq!(facts.refused_packs[0].name, "broken");

    let click = |app: &mut Desktop, role: Role, label: &str| {
        let nodes = pass(app, Vec::new()).0.accessibility.unwrap().nodes;
        let target_node = nodes
            .into_iter()
            .find(|(_, node)| node.role() == role && node.label() == Some(label))?
            .0;
        let click = UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node,
            target_tree: TreeId::ROOT,
            data: None,
        });
        Some(pass(app, vec![click]).1)
    };
    let tab = top_i18n::t!("library-rom-hacks-title");
    click(&mut app, Role::Tab, &tab).expect("the ROM hacks tab");
    let request = Some((id, SidebarData::Variants));
    assert_eq!(app.shell.library.details_request(), request);
    let mut commands = Vec::new();
    wait_for("the variants in the sidebar", || {
        app.poll_choices();
        click(&mut app, Role::Button, "first + second")
            .map(|sent| commands = sent)
            .is_some()
    });
    assert_eq!(commands, [ShellCommand::PlayVariant(id, 1)]);

    app.play_variant(id, 1).unwrap();
    wait_for("the variant", || {
        app.poll_patch_file();
        app.game.is_some()
    });
    barrier(&mut app);
    let running = game(&mut app);
    assert_eq!(running.title, "first + second");
    assert_eq!(running.key, game_key(&result));
    assert_eq!(running.patched.as_deref(), Some(&result));

    // A refused variant leaves the running game alone.
    app.play_variant(id, 2).unwrap();
    wait_for("the refusal", || app.poll_patch_file());
    assert_eq!(game(&mut app).key, game_key(&result));
    assert_eq!(fs::read(rom).unwrap(), base);
    app.close().unwrap();
}

#[test]
fn a_pack_from_elsewhere_is_remembered_for_its_game() {
    let scratch = Scratch::new("added-pack");
    let mut app = desktop(&scratch.0.join("config"));
    let base = synthetic_cartridge();
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    write(&roms, "Color Quest.md", &base);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    let id = app.library.listed()[0].0;
    let source = app.library.source_of(id).unwrap().clone();
    let root = app.folders.path(DataFolder::Packs, &app.config.settings);
    let elsewhere = scratch.0.join("elsewhere");
    rom_overlay(&elsewhere, "mine", &base, 0x170, b'X');
    rom_overlay(&elsewhere, "other", b"another ROM", 0, b'X');

    let key = game_key(&base);
    // The dialog gives the manifest of a folder; adding it twice keeps one.
    for file in ["mine/pack.toml", "other/pack.toml", "mine/pack.toml"] {
        app.add_pack(&key, elsewhere.join(file)).unwrap();
    }
    app.add_pack(&key, elsewhere.join("gone.zip")).unwrap();
    let added = super::variants::added(&app.config.settings, &key);
    let expected = ["mine", "other", "gone.zip"].map(|name| elsewhere.join(name));
    assert_eq!(added, expected);

    let facts = super::variants::read(&app.config.settings, &source, &root, added);
    assert!(facts.accepts_packs && facts.refused_packs.is_empty());
    assert_eq!(facts.variants.len(), 1);
    assert_eq!(facts.variants[0].links[0].path, expected[0]);
    let faults: Vec<_> = facts.added_packs.iter().map(|pack| pack.fault.is_some()).collect();
    assert_eq!(faults, [false, true, true]);
}
