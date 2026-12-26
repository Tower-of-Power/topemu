fn write_test_sheet(dir: &Path) -> PathBuf {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0, 255]).unwrap();
    }
    write(dir, "sheet.png", &png)
}

/// Each side of a split screen shows the sheet of its own game, from its own
/// settings, and nothing reaches the pictures themselves (ADR-0074).
#[test]
fn a_screen_overlay_belongs_to_one_game() {
    use top_ui::screen_overlay::{Overlays, ScreenOverlayAction};

    let scratch = Scratch::new("desktop-screen-overlay");
    let mut app = compared(&scratch);
    let keys = [
        game(&mut app).key.clone(),
        app.compare.as_ref().unwrap().running().key.clone(),
    ];
    let file = write_test_sheet(&scratch.0);
    let shown = |app: &mut Desktop| {
        app.present_screen_overlays();
        app.presenter.sheets.each_ref().map(Option::is_some)
    };
    assert_eq!(shown(&mut app), [false, false]);
    app.choose_overlay(&keys[1], 2, &file);
    assert_eq!(shown(&mut app), [false, true]);
    app.choose_overlay(&keys[0], 0, &file);
    assert_eq!(shown(&mut app), [true, true]);

    // The window edits the side that is played.
    app.toggle_screen_overlay();
    let mut overlays = app.screen_overlay_model().unwrap();
    assert_eq!(overlays.shown, Some(0));
    overlays.shown = None;
    app.handle_screen_overlay(ScreenOverlayAction::Change {
        overlays: Box::new(overlays),
        settled: true,
    });
    assert_eq!(shown(&mut app), [false, true]);
    // The choice is on disk.
    let saved = ConfigFile::open(scratch.0.join("config/config.toml")).unwrap();
    let options = |key: &str| Overlays::read(&saved.settings.game_options[key]);
    assert_eq!(options(&keys[0]).shown, None);
    assert!(options(&keys[0]).slots[0].is_some());
    assert_eq!(
        options(&keys[1]).drawn().unwrap().file,
        file.to_str().unwrap()
    );

    // A file that cannot be read shows nothing and stops nothing.
    let broken = write(&scratch.0, "broken.png", b"not a picture");
    app.choose_overlay(&keys[0], 0, &broken);
    assert_eq!(shown(&mut app), [false, true]);
    pass(&mut app, Vec::new());

    // A game with nothing left has no entry in the settings.
    app.handle_screen_overlay(ScreenOverlayAction::Change {
        overlays: Box::default(),
        settled: true,
    });
    assert!(!app.config.settings.game_options.contains_key(&keys[0]));
    app.close().unwrap();
    assert!(!app.screen_overlay.is_open());
}
