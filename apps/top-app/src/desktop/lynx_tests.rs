// SPDX-License-Identifier: MPL-2.0
// Atari Lynx desktop integration tests: av_info-driven window rotation,
// explicit raw .lyx geometry dialog cancellation preserving running state,
// and missing lynx-boot firmware refusal pointing to Settings → BIOS.

#[test]
fn lynx_rotation_av_info_resizes_and_restores_window() {
    use top_host_api::AvInfo;
    let ratio = |n, d| Ratio {
        numerator: n,
        denominator: std::num::NonZeroU64::new(d).unwrap(),
    };
    let landscape = AvInfo {
        width: 160,
        height: 102,
        max_width: 160,
        max_height: 160,
        aspect: ratio(80, 51),
        fps: ratio(60, 1),
        sample_rate: ratio(48_000, 1),
    };
    let portrait = AvInfo {
        width: 102,
        height: 160,
        aspect: ratio(51, 80),
        ..landscape
    };

    let mut saved = None;
    // Landscape session on landscape window does not resize.
    assert_eq!(
        target_window_size([1280, 720], Some(landscape), &mut saved),
        None
    );
    assert_eq!(saved, None);

    // Rotating to portrait av_info (102x160) remembers landscape and flips window.
    assert_eq!(
        target_window_size([1280, 720], Some(portrait), &mut saved),
        Some([720, 1280])
    );
    assert_eq!(saved, Some([1280, 720]));

    // Staying portrait on the resized portrait window is a no-op.
    assert_eq!(
        target_window_size([720, 1280], Some(portrait), &mut saved),
        None
    );
    assert_eq!(saved, Some([1280, 720]));

    // Returning to landscape av_info (160x102) restores the remembered landscape size.
    assert_eq!(
        target_window_size([720, 1280], Some(landscape), &mut saved),
        Some([1280, 720])
    );
    assert_eq!(saved, None);

    // Closing a portrait session (av_info = None) also restores landscape.
    assert_eq!(
        target_window_size([1280, 720], Some(portrait), &mut saved),
        Some([720, 1280])
    );
    assert_eq!(
        target_window_size([720, 1280], None, &mut saved),
        Some([1280, 720])
    );
    assert_eq!(saved, None);
}

#[test]
fn cancelling_lynx_geometry_dialog_preserves_running_session() {
    let scratch = Scratch::new("lynx-geometry-cancel");
    let mut app = desktop(&scratch.0.join("config"));
    let running_rom = write(&scratch.0, "running.bin", &counter(b'R'));
    app.open(&running_rom).unwrap();
    settle(&mut app);
    let running_key = game(&mut app).key.clone();
    let running_source = game(&mut app).source.clone();

    let raw = vec![0x42u8; 512 * 1024];
    let ambiguous = write(&scratch.0, "ambiguous.lyx", &raw);
    app.open(&ambiguous).unwrap();
    assert!(app.lynx_geometry_prompt.is_some());
    assert!(app.ui_owns_input());
    assert!(app.host_overlay_open());

    // Render one pass so the modal registers, then cancel via Escape.
    pass(&mut app, Vec::new());
    let escape = [true, false].map(|pressed| top_ui::UiEvent::Key {
        key: top_ui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: top_ui::Modifiers::NONE,
    });
    pass(&mut app, escape.to_vec());

    assert!(app.lynx_geometry_prompt.is_none());
    assert_eq!(game(&mut app).key, running_key);
    assert_eq!(game(&mut app).source, running_source);
    app.close().unwrap();
}

#[test]
fn missing_lynx_boot_rom_refusal_preserves_running_session_and_points_to_bios() {
    let scratch = Scratch::new("lynx-missing-boot");
    let mut app = desktop(&scratch.0.join("config"));
    let running_rom = write(&scratch.0, "running.bin", &counter(b'M'));
    app.open(&running_rom).unwrap();
    settle(&mut app);
    let running_key = game(&mut app).key.clone();

    let mut lnx = vec![0u8; 64 + 64 * 1024];
    lnx[0..4].copy_from_slice(b"LYNX");
    lnx[4..6].copy_from_slice(&256u16.to_le_bytes());
    lnx[8..10].copy_from_slice(&1u16.to_le_bytes());
    let cart = write(&scratch.0, "stock.lnx", &lnx);

    app.open(&cart).unwrap();
    let dialog = app
        .dialog
        .as_ref()
        .expect("missing lynx-boot should open a refusal dialog");
    assert!(matches!(
        dialog.cartridge_action,
        Some((_, _, CartridgeChoice::Bios(top_ui::game_list::System::Lynx)))
    ));
    assert_eq!(game(&mut app).key, running_key);
    app.close().unwrap();
}
