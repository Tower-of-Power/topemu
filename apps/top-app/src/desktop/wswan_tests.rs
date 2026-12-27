// SPDX-License-Identifier: MPL-2.0
//! Library, handheld presentation and docked settings without a window.

use super::*;
use top_host_api::wswan::{Orientation, Output};
use top_session::wswan::{ORIENTATION_KEY, OUTPUT_KEY};
use top_ui::game_list::System;

fn cartridge(colour: bool, icons: u8) -> Vec<u8> {
    let mut rom = vec![0; 0x1_0000];
    rom[..5].copy_from_slice(&[0xb0, icons, 0xe6, 0x15, 0xf4]);
    rom[0xfff0..0xfff5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]);
    rom[0xfff7] = u8::from(colour);
    rom[0xfffc] = 4;
    rom
}

fn picture(app: &mut Desktop, vertical: bool) -> Vec<u8> {
    let status = game(app).core.runtime.status();
    let scan = status.av_info.unwrap();
    assert_eq!([scan.width, scan.height], [224, 144]);
    let (size, aspect) = if vertical {
        ([144, 224], [9, 14])
    } else {
        ([224, 144], [14, 9])
    };
    let window = window_geometry(&status).unwrap();
    assert_eq!([window.width, window.height], size);
    let video = app.presenter.game_video().unwrap();
    assert_eq!(video.native_height, size[1]);
    assert_eq!(
        [video.aspect.numerator, video.aspect.denominator.get()],
        aspect
    );
    let png = app.presenter.capture_png().unwrap();
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; decoder.output_buffer_size().unwrap()];
    let frame = decoder.next_frame(&mut rgb).unwrap();
    assert_eq!([frame.width, frame.height], size);
    rgb
}

#[test]
fn wswan_library_launches_both_extensions_and_follows_the_game_panel() {
    let scratch = Scratch::new("wswan-library");
    let mut app = desktop(&scratch.0.join("config"));
    let folder = scratch.0.join("games");
    fs::create_dir_all(&folder).unwrap();
    app.config.settings.add_content_path(folder.clone());
    for (name, colour, icons, model) in [
        ("Mono.ws", false, 4, "WonderSwan"),
        ("Colour.wsc", true, 0x2a, "WonderSwan Color"),
    ] {
        let rom = cartridge(colour, icons);
        let path = write(&folder, name, &rom);
        rescan(&mut app);
        let id = app
            .library
            .listed()
            .into_iter()
            .find(|(_, entry)| entry.source.path == path)
            .unwrap()
            .0;
        app.launch(id);
        wait_for("cartridge load", || {
            app.poll_choices();
            app.loading.is_none()
        });
        assert!(app.dialog.is_none());
        let running = game(&mut app);
        assert_eq!(running.family, top_content::Family::Wswan);
        assert_eq!(running.key, game_key(&rom));
        assert_eq!(running.board.full, model);
        settle(&mut app);
        app.refresh_game();
        let panel = game(&mut app).core.runtime.status().wswan_panel.unwrap();
        assert_eq!(panel.circles, icons >> 3);
        assert_eq!(panel.vertical, icons & 2 != 0);
        assert_eq!(panel.horizontal, icons & 4 != 0);
        assert_eq!(panel.output, Output::Headphones);
        picture(&mut app, panel.vertical);
        assert_eq!(app.console_rows()[0].name, "Sound");
        assert!(app.start_buttons().is_none());
        app.close().unwrap();
    }
}

fn choose(app: &mut Desktop, time: &mut f64, tab: &str, name: &str, value: &str) {
    let tree = sms_ui(app, time, vec![], None);
    let click = settings_sidebar::click_system_tab(&tree, tab);
    sms_ui(app, time, vec![click], None);
    let page = sms_ui(app, time, vec![], None);
    sms_ui(app, time, sms_ui_click(&page, name), None);
    let menu = sms_ui(app, time, vec![], None);
    let (_, _, mut changes) = app.layout(
        top_ui::UiInput {
            time: *time,
            size: [1152, 720],
            scale: 1.,
            focused: true,
        },
        false,
        sms_ui_click(&menu, value),
    );
    *time += 0.1;
    assert_eq!(changes.len(), 1);
    let change = changes.pop().unwrap();
    assert!(matches!(
        (tab, &change.apply),
        ("Video", ApplySetting::FinalPresentation(_)) | ("Audio", ApplySetting::Live(_))
    ));
    app.apply(change).unwrap();
    barrier(app);
    app.refresh_game();
}

fn assert_left_turn(normal: &[u8], turned: &[u8]) {
    // The test program writes a different shade in each half of the scan.
    let normal = normal.as_chunks::<3>().0;
    let pixel = |x, y| normal[y * 224 + x];
    assert_ne!(pixel(80, 36), pixel(80, 108));
    for (index, &rgb) in turned.as_chunks::<3>().0.iter().enumerate() {
        assert_eq!(rgb, pixel(223 - index / 144, index % 144));
    }
}

#[test]
fn wswan_sidebar_turns_the_paused_picture_and_controls_and_switches_the_jack() {
    let scratch = Scratch::new("wswan-sidebar");
    let mut app = desktop(&scratch.0.join("config"));
    let mut rom = cartridge(false, 4);
    // Read the line number, select shade 7 before line 72, else shade 0.
    rom[4..16].copy_from_slice(&[0xe4, 2, 0x3c, 72, 0x18, 0xc0, 0x24, 7, 0xe6, 1, 0xeb, 0xf4]);
    let path = write(&scratch.0, "test.ws", &rom);
    app.open(&path).unwrap();
    let before = settle(&mut app);
    app.refresh_game();
    let id = game(&mut app).id;
    let key = game(&mut app).key.clone();
    open_sms_game_settings(&mut app, &key);
    app.refresh_cartridge_page();
    let mut time = 0.;
    sms_ui(&mut app, &mut time, vec![], None);
    let scan = picture(&mut app, false);
    let normal = app.controls_page();
    assert_eq!(normal.ports[0].title, "Keys · Horizontal");
    choose(&mut app, &mut time, "Video", "Orientation", "Vertical");
    assert_kept(&mut app, id, &before);
    assert_left_turn(&scan, &picture(&mut app, true));
    let mut saved = None;
    let status = game(&mut app).core.runtime.status();
    assert_eq!(
        status.wswan_panel.unwrap().orientation,
        Orientation::Vertical
    );
    assert_eq!(
        target_window_size([1280, 720], window_geometry(&status), &mut saved),
        Some([720, 1280])
    );
    let turned = app.controls_page();
    assert_eq!(turned.ports[0].title, "Keys · Vertical");
    let rows = &turned.ports[0].rows;
    assert_eq!(rows.len(), 11);
    for (index, other) in [7, 6, 4, 5, 3, 2, 0, 1, 8, 9, 10].into_iter().enumerate() {
        let original = &normal.ports[0].rows[index];
        assert_eq!(original.action, rows[index].action);
        assert_eq!(original.keyboard, rows[other].keyboard);
        assert_eq!(original.controller, rows[other].controller);
    }
    choose(&mut app, &mut time, "Video", "Orientation", "Automatic");
    assert_kept(&mut app, id, &before);
    assert_eq!(picture(&mut app, false), scan);
    let status = game(&mut app).core.runtime.status();
    assert_eq!(
        target_window_size([720, 1280], window_geometry(&status), &mut saved),
        Some([1280, 720])
    );
    for (value, output) in [
        ("Speaker", Output::Speaker),
        ("Headphones", Output::Headphones),
    ] {
        choose(&mut app, &mut time, "Audio", "Sound output", value);
        let status = game(&mut app).core.runtime.status();
        assert_eq!(status.wswan_panel.unwrap().output, output);
        assert_eq!(status.cut, before.1);
        assert_eq!(game(&mut app).id, id);
        let settings = &app.config.settings.game_options[&key];
        assert_eq!(settings[OUTPUT_KEY], value.to_ascii_lowercase());
        assert_eq!(settings[ORIENTATION_KEY], "auto");
    }
    app.close().unwrap();
}

#[test]
fn wswan_global_controls_preview_keeps_its_grip_while_a_game_turns() {
    let scratch = Scratch::new("wswan-global-controls");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = cartridge(false, 2);
    let key = game_key(&rom);
    let path = write(&scratch.0, "portrait.ws", &rom);
    let settings = &mut app.config.settings;
    settings
        .options
        .insert(ORIENTATION_KEY.into(), "horizontal".into());
    settings
        .game_options
        .entry(key.clone())
        .or_default()
        .insert(ORIENTATION_KEY.into(), "auto".into());
    app.open(&path).unwrap();
    let before = settle(&mut app);
    assert!(before.1.edge > 0);
    let panel = game(&mut app).core.runtime.status().wswan_panel.unwrap();
    assert!(panel.vertical);
    assert_eq!(panel.orientation, Orientation::Vertical);
    let id = game(&mut app).id;
    app.refresh_game();
    open_sms_game_settings(&mut app, &key);
    let live = app.controls_page();
    assert_eq!(live.ports[0].title, "Keys · Vertical");
    open_system_controls(&mut app, System::Wswan);
    let global = app.controls_page();
    assert_eq!(global.ports[0].title, "Keys · Horizontal");
    let up = &global.ports[0].rows[0];
    let turned = &live.ports[0].rows[7];
    assert_eq!(up.keyboard, turned.keyboard);
    assert_eq!(up.controller, turned.controller);
    picture(&mut app, true);
    assert_kept(&mut app, id, &before);
    app.close().unwrap();
}

#[test]
fn wswan_settings_and_both_control_previews_follow_the_interface_language() {
    use top_ui::settings::option_text::{option_help, option_label, value_label};

    let scratch = Scratch::new("wswan-strings");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Wswan);
    for tag in ["en-US", "pt-BR", "es", "de", "ja"] {
        let locale = top_i18n::LocaleSnapshot::for_tag(tag);
        app.bridge.set_locale(locale.clone());
        let options = app.options.for_system(System::Wswan);
        let () = top_i18n::with_locale(&locale, || {
            for (key, tab) in [(ORIENTATION_KEY, "video"), (OUTPUT_KEY, "audio")] {
                let row = options.schema().iter().find(|row| row.key == key).unwrap();
                assert_eq!(row.category.as_deref(), Some(tab));
                let id = format!("option-{}", key.replace('.', "-"));
                assert_eq!(option_label(Some(options), row), locale.t(&id));
                let help = locale.t(&format!("{id}.help"));
                assert_eq!(option_help(Some(options), row), Some(help));
                for choice in &row.values {
                    let text = locale.t(&format!("{id}-{}", choice.key));
                    assert_eq!(value_label(Some(options), row, choice), text);
                }
            }
        });
        for grip in ["horizontal", "vertical"] {
            app.config
                .settings
                .options
                .insert(ORIENTATION_KEY.into(), grip.into());
            let page = app.controls_page();
            let title = locale.t(&format!("controls-wswan-{grip}"));
            assert_eq!(page.ports[0].title, title);
            assert_eq!(
                page.ports[1].rows[0].action,
                locale.t("control-wswan-console-sound")
            );
        }
    }
}
