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

/// Two screens of an arcade cabinet next to each other, and one of them
/// alone. Neither turns the window, and both keep their shape in it.
#[test]
fn a_cabinet_with_two_screens_fits_an_upright_and_a_turned_window() {
    use top_gfx::{Rect, Rotation, Scaling, viewport};
    let ratio = |n, d| Ratio {
        numerator: n,
        denominator: std::num::NonZeroU64::new(d).unwrap(),
    };
    let rect = |x, y, width, height| Rect {
        x,
        y,
        width,
        height,
    };
    let window = [1280, 720];
    for (width, aspect, upright, turned) in [
        (
            640,
            ratio(8, 3),
            rect(0, 120, 1280, 480),
            rect(505, 0, 270, 720),
        ),
        (
            320,
            ratio(4, 3),
            rect(160, 0, 960, 720),
            rect(370, 0, 540, 720),
        ),
    ] {
        for height in [224, 240] {
            let shown = top_host_api::AvInfo {
                width,
                height,
                max_width: 640,
                max_height: height,
                aspect,
                fps: ratio(60, 1),
                sample_rate: ratio(44_100, 1),
            };
            let mut saved = None;
            assert_eq!(target_window_size(window, Some(shown), &mut saved), None);
            assert_eq!(saved, None);
        }
        let fit = |rotation| viewport(window, aspect, rotation, Scaling::Fit);
        assert_eq!(fit(Rotation::R0), upright);
        assert_eq!(fit(Rotation::R90), turned);
    }
}

#[test]
fn cancelling_lynx_geometry_dialog_preserves_running_session() {
    let scratch = Scratch::new("lynx-geometry-cancel");
    let mut app = desktop(&scratch.0.join("config"));
    let running_rom = write(&scratch.0, "running.bin", &counter(b'R'));
    app.open(&running_rom).unwrap();
    settle(&mut app);
    let running_key = game(&mut app).key.clone();
    let running_source = game(&mut app).locator.clone();

    let raw = vec![0xa5u8; 512 * 1024];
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
    assert_eq!(game(&mut app).locator, running_source);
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

#[test]
fn lynx_link_seat_count_clamps_and_updates_focus() {
    use top_session::LynxSeat;

    let mut desk = lynx_link::LinkDesk::default();
    assert_eq!(desk.seat_count(), 2);
    assert_eq!(desk.audio_focus(), LynxSeat::A);
    assert_eq!(desk.arrangement(), lynx_link::ScreenArrangement::Grid);

    desk.set_seat_count(1);
    assert_eq!(desk.seat_count(), 2);
    desk.set_seat_count(99);
    assert_eq!(desk.seat_count(), 8);

    assert!(desk.apply_focus_shortcut(lynx_link::FocusShortcut::Seat(LynxSeat::H)));
    assert_eq!(desk.audio_focus(), LynxSeat::H);

    // Shrinking seat count clamps audio focus inside the remaining active seats.
    desk.set_seat_count(4);
    assert_eq!(desk.seat_count(), 4);
    assert_eq!(desk.audio_focus(), LynxSeat::D);
}

#[test]
fn lynx_link_controller_routing_maps_all_eight_seats() {
    use top_runtime::input::{Button, Control};
    use top_session::LynxSeat;

    let mut desk = lynx_link::LinkDesk::default();
    desk.set_seat_count(8);
    assert_eq!(
        desk.controller(LynxSeat::A),
        lynx_link::SeatController::PadAndKeyboard1(0)
    );
    assert_eq!(
        desk.controller(LynxSeat::B),
        lynx_link::SeatController::PadAndKeyboard2(1)
    );
    assert_eq!(
        desk.controller(LynxSeat::H),
        lynx_link::SeatController::Pad(7)
    );

    desk.set_controller(LynxSeat::C, lynx_link::SeatController::Keyboard3);
    desk.set_controller(LynxSeat::D, lynx_link::SeatController::None);
    let bindings = desk.seat_bindings();

    // Seat A receives both Gamepad 0 and Keyboard 1 (Enter -> Start).
    assert!(bindings.iter().any(|b| {
        b.seat == 0 && b.button == Button::A && b.control == Control::Gamepad(0, Button::A)
    }));
    assert!(
        bindings.iter().any(|b| {
            b.seat == 0 && b.button == Button::Start && b.control == Control::Key(0x28)
        })
    );
    // Seat B receives Keyboard 2 (I -> Up).
    assert!(
        bindings
            .iter()
            .any(|b| { b.seat == 1 && b.button == Button::Up && b.control == Control::Key(0x0c) })
    );
    // Seat C receives Keyboard 3 (Numpad 8 -> Up).
    assert!(
        bindings
            .iter()
            .any(|b| { b.seat == 2 && b.button == Button::Up && b.control == Control::Key(0x60) })
    );
    // Seat D has no controller assigned.
    assert!(!bindings.iter().any(|b| b.seat == 3));
    // Seat H receives Gamepad 7.
    assert!(bindings.iter().any(|b| {
        b.seat == 7 && b.button == Button::L && b.control == Control::Gamepad(7, Button::L)
    }));
}

#[test]
fn lynx_link_grid_and_per_seat_window_layout_respect_rotation() {
    use top_content::lynx::Rotation;
    use top_gfx::{FrameRef, PixelFormat};
    use top_session::{LynxSeat, lynx_link_grid_layout};

    assert_eq!(
        lynx_link::seat_window_initial_size(Rotation::None),
        [480, 306]
    );
    assert_eq!(
        lynx_link::seat_window_initial_size(Rotation::Cw90),
        [306, 480]
    );
    assert_eq!(
        lynx_link::seat_window_initial_size(Rotation::Ccw90),
        [306, 480]
    );
    assert_eq!(
        lynx_link::seat_window_title(LynxSeat::B, LynxSeat::B),
        "Atari Lynx — Seat B (Audio)"
    );
    assert_eq!(
        lynx_link::seat_window_title(LynxSeat::B, LynxSeat::A),
        "Atari Lynx — Seat B"
    );

    let rotations = [Rotation::None, Rotation::Cw90, Rotation::Ccw90];
    let layout = lynx_link_grid_layout(&rotations);
    assert_eq!((layout.columns, layout.rows), (2, 2));
    let pitch = layout.width * 4;
    let mut pixels = vec![0u8; usize::try_from(pitch * layout.height).unwrap()];
    // Paint a sentinel pixel at the top-left of Seat B (portrait 102x160).
    let seat_b = layout.seats[1];
    let offset = usize::try_from(seat_b.y * pitch + seat_b.x * 4).unwrap();
    pixels[offset..offset + 4].copy_from_slice(&0x0012_3456u32.to_ne_bytes());

    let composite = FrameRef {
        pixels: &pixels,
        width: layout.width,
        height: layout.height,
        pitch,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: u64::from(layout.width),
            denominator: std::num::NonZeroU64::new(u64::from(layout.height)).unwrap(),
        },
        field: None,
    };
    let sub = lynx_link::slice_seat_frame(composite, seat_b).expect("valid seat slice");
    assert_eq!((sub.width, sub.height, sub.pitch), (102, 160, pitch));
    assert_eq!(&sub.pixels[..4], &0x0012_3456u32.to_ne_bytes());

    let mut desk = lynx_link::LinkDesk::default();
    desk.set_arrangement(lynx_link::ScreenArrangement::SeparateWindows);
    assert_eq!(
        desk.arrangement(),
        lynx_link::ScreenArrangement::SeparateWindows
    );
}

#[test]
fn lynx_link_audio_focus_shortcut_cycles_and_jumps_cleanly() {
    use top_session::LynxSeat;
    use top_ui::{Key, Modifiers, UiEvent};

    let key = |key, modifiers| UiEvent::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };

    assert_eq!(
        lynx_link::audio_focus_shortcut(&key(Key::F6, Modifiers::NONE), 4),
        Some(lynx_link::FocusShortcut::Next)
    );
    assert_eq!(
        lynx_link::audio_focus_shortcut(&key(Key::F6, Modifiers::SHIFT), 4),
        Some(lynx_link::FocusShortcut::Previous)
    );
    assert_eq!(
        lynx_link::audio_focus_shortcut(&key(Key::Num3, Modifiers::ALT), 4),
        Some(lynx_link::FocusShortcut::Seat(LynxSeat::C))
    );
    // Out-of-range seat jump is ignored.
    assert_eq!(
        lynx_link::audio_focus_shortcut(&key(Key::Num5, Modifiers::ALT), 4),
        None
    );

    let mut desk = lynx_link::LinkDesk::default();
    desk.set_seat_count(3);
    assert_eq!(desk.audio_focus(), LynxSeat::A);
    assert!(desk.apply_focus_shortcut(lynx_link::FocusShortcut::Next));
    assert_eq!(desk.audio_focus(), LynxSeat::B);
    assert!(desk.apply_focus_shortcut(lynx_link::FocusShortcut::Next));
    assert_eq!(desk.audio_focus(), LynxSeat::C);
    assert!(desk.apply_focus_shortcut(lynx_link::FocusShortcut::Next));
    assert_eq!(desk.audio_focus(), LynxSeat::A);
    assert!(desk.apply_focus_shortcut(lynx_link::FocusShortcut::Previous));
    assert_eq!(desk.audio_focus(), LynxSeat::C);
    assert!(desk.apply_focus_shortcut(lynx_link::FocusShortcut::Seat(LynxSeat::B)));
    assert_eq!(desk.audio_focus(), LynxSeat::B);
}
