// SPDX-License-Identifier: MPL-2.0
#[test]
fn performance_panel_follows_the_live_game() {
    let scratch = Scratch::new("performance");
    let mut app = desktop(&scratch.0.join("config"));
    assert!(!app.shell.library.view.performance);
    let dump = std::env::var_os("TOP_UI_DUMP").map(PathBuf::from);
    let rom = dump
        .as_ref()
        .and_then(|_| std::env::var_os("TOP_MD_TESTROM_DIR"))
        .map_or_else(
            || write(&scratch.0, "Counter.bin", &counter(b'P')),
            |p| PathBuf::from(p).join("refresh.bin"),
        );
    app.open(&rom).unwrap();
    // The headless harness supplies no audio device. Dismiss its startup
    // toast so the captured view shows the game and performance panel.
    app.notice = None;
    app.shell.library.view.performance = true;
    app.save_library_view();
    let wanted = if dump.is_some() { 60 } else { 1 };
    let mut fields = 0;
    wait_for("live performance sample", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events {
            if matches!(event, Event::Performance(_)) {
                fields += 1;
            }
            app.event(event);
        }
        app.refresh_game();
        fields >= wanted && app.presenter.picture.is_some()
    });
    capture_performance_panel(&mut app, dump.map(|dir| dir.join("perf-panel-md.png")));
    app.shell.library.view.performance = false;
    app.save_library_view();
    assert!(app.performance.is_none());
    app.close().unwrap();
}

fn capture_performance_panel(
    app: &mut Desktop<impl input::InputProvider + Clone + 'static>,
    png: Option<PathBuf>,
) {
    use top_runtime::performance::{Stage, measure};

    let input = top_ui::UiInput {
        time: 0.,
        size: [1280, 900],
        scale: 1.,
        focused: true,
    };
    let mut reference = Presenter::new(top_gfx::reference::Reference::default());
    app.audience = Audience::Developer;
    for step in 0..3 {
        let ((), sample) = measure(false, Stage::Ui, |h| {
            reference.profiling = Some(h);
            app.presenter.profiling = Some(h);
            let (frame, output, _) = app.layout(
                top_ui::UiInput {
                    time: f64::from(step) / 60.,
                    ..input
                },
                false,
                Vec::new(),
            );
            app.presenter.profiling = None;
            let rect = output.video_rect.unwrap();
            assert!(rect.x + rect.width < input.size[0]);
            reference
                .draw(
                    input.size,
                    Some(rect),
                    frame,
                    Vsync::Off,
                    None,
                    app.presenter
                        .picture
                        .as_ref()
                        .map(top_gfx::OwnedFrame::as_frame),
                )
                .unwrap();
            reference.profiling = None;
        });
        app.performance.as_mut().unwrap().painted(sample);
    }
    if let Some(path) = png {
        fs::write(path, reference.screenshot_png().unwrap()).unwrap();
    }
    for (time, fullscreen) in [(0.1, true), (0.2, false)] {
        let (mut frame, output, _) =
            app.layout(top_ui::UiInput { time, ..input }, fullscreen, vec![]);
        frame.textures.clear();
        let rect = output.video_rect.unwrap();
        let centered = (2 * rect.x + rect.width).abs_diff(input.size[0]) <= 1;
        assert_eq!(centered, fullscreen);
        assert!(app.shell.library.view.performance);
    }
}

fn ngcd_performance_input() -> input::ScriptedInput {
    let control = input::Control::Gamepad(0, input::Button::Start);
    let mut pad = input::ScriptedInput::default();
    for field in [550, 850, 1200] {
        pad.push(
            field,
            input::ControlChange {
                control,
                pressed: true,
            },
        );
        pad.push(
            field + 6,
            input::ControlChange {
                control,
                pressed: false,
            },
        );
    }
    pad
}

#[test]
fn private_ngcd_performance_panel() {
    let Some(disc) = std::env::var_os("TOP_NGCD_PERF_DISC").map(PathBuf::from) else {
        return;
    };
    let scratch = Scratch::new("ngcd-performance");
    let mut app = desktop_with_input(&scratch.0, ngcd_performance_input());
    app.config.settings.bios.insert(
        "folder".into(),
        std::env::var("TOP_NGCD_PERF_BIOS").unwrap().into(),
    );
    app.config
        .settings
        .options
        .insert("ngcd_model".into(), "cdz".into());
    app.config
        .settings
        .options
        .insert("rewind_enabled".into(), "false".into());
    app.shell.library.view.performance = true;
    app.save_library_view();
    app.open(&disc).unwrap();
    wait_for("Neo Geo CD launch for performance capture", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(
        app.game.as_ref().is_some_and(|game| game.ngcd),
        "{:?}",
        app.dialog.as_ref().map(|d| &d.lines)
    );
    let period = top_core::ngcd::NgcdTimebase::FIELD;
    for target in (240..=1680).step_by(240) {
        let mut sample_wall = Vec::new();
        let mut plain_wall = Vec::new();
        wait_for("eight NGCD performance samples", || {
            let mut events = Vec::new();
            game(&mut app).core.drain(&mut events);
            for event in events {
                if let Event::Performance(field) = &event {
                    if field.stages.is_some() {
                        sample_wall.push(field.emulation);
                    } else {
                        plain_wall.push(field.emulation);
                    }
                }
                app.event(event);
            }
            app.refresh_game();
            game(&mut app).core.runtime.status().cut.edge >= target * period
                && sample_wall.len() >= 8
        });
        let game = app.game.as_ref().unwrap();
        let status = game.core.runtime.status();
        let data = app
            .performance
            .as_ref()
            .unwrap()
            .view_for_game(game, &status);
        assert_eq!(data.fields, 8);
        assert!((data.budget_ms - 16.77855).abs() < 0.00001);
        assert!(data.rows.iter().any(|r| r.name == "YM2610" && r.ms > 0.));
        assert!(data.rows.iter().any(|r| r.name == "Bus decode" && r.ms > 0.));
        assert!(!data.rows.iter().any(|r| r.name == "YM2612"));
        let mean = |fields: &[Duration]| {
            fields.iter().sum::<Duration>() / u32::try_from(fields.len()).unwrap()
        };
        eprintln!(
            "NGCD field {} · {:.3} ms budget · {:.1}% speed · audio {:?} · sampled {:?} vs plain {:?}",
            status.cut.edge / period,
            data.budget_ms,
            data.speed * 100.,
            data.audio,
            mean(&sample_wall),
            mean(&plain_wall),
        );
        for row in data.rows {
            eprintln!(
                "{:26} {:7.3} ms · {} {}",
                row.name, row.ms, row.work, row.unit
            );
        }
    }
    app.notice = None;
    app.dialog = None;
    capture_performance_panel(
        &mut app,
        std::env::var_os("TOP_UI_DUMP").map(|dir| PathBuf::from(dir).join("perf-panel-ngcd.png")),
    );
    let game = app.game.as_ref().unwrap();
    assert_eq!(
        app.performance
            .as_ref()
            .unwrap()
            .view_for_game(game, &game.core.runtime.status())
            .fields,
        8,
    );
    app.close().unwrap();
}

/// Opt-in: needs the stock BIOS folder and a cartridge, which stay outside git.
/// `TOP_UI_DUMP` names the directory that receives `perf-panel-pocket.png`.
#[test]
fn private_pocket_performance_panel() {
    let (Some(rom), Some(bios)) = (
        std::env::var_os("TOP_NGP_PERF_ROM").map(PathBuf::from),
        std::env::var("TOP_NGP_PERF_BIOS").ok(),
    ) else {
        return;
    };
    let scratch = Scratch::new("pocket-performance");
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.bios.insert("folder".into(), bios.into());
    app.config
        .settings
        .options
        .insert("rewind_enabled".into(), "false".into());
    app.shell.library.view.performance = true;
    app.save_library_view();
    app.open(&rom).unwrap();
    wait_for("Neo Geo Pocket launch for performance capture", || {
        app.poll_load();
        app.loading.is_none()
    });
    app.notice = None;
    app.dialog = None;
    let mut sampled = 0;
    wait_for("Pocket performance samples", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events {
            if matches!(&event, Event::Performance(field) if field.stages.is_some()) {
                sampled += 1;
            }
            app.event(event);
        }
        app.refresh_game();
        sampled >= 8 && app.presenter.picture.is_some()
    });
    let game = app.game.as_ref().unwrap();
    let data = app
        .performance
        .as_ref()
        .unwrap()
        .view_for_game(game, &game.core.runtime.status());
    for name in ["TLCS-900/H", "Z80", "K2GE rendering", "T6W28 / DACs"] {
        assert!(data.rows.iter().any(|r| r.name == name), "{name}");
    }
    assert!(!data.rows.iter().any(|r| r.name == "YM2612"));
    capture_performance_panel(
        &mut app,
        std::env::var_os("TOP_UI_DUMP").map(|dir| PathBuf::from(dir).join("perf-panel-pocket.png")),
    );
    app.close().unwrap();
}

#[test]
fn frame_wake_fires_on_runtime_post_and_pacing_wait_delegates_timeout() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let scratch = Scratch::new("frame-wake");
    let mut app = desktop(&scratch.0.join("config"));
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&wakes);
    app.frame_wake = Some(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));

    let ms = Duration::from_millis;
    let mut seen = Vec::new();
    app.pacing_wait(false, None, |timeout| seen.push(timeout));
    app.pacing_wait(true, None, |timeout| seen.push(timeout));
    app.pacing_wait(false, Some(ms(2)), |timeout| seen.push(timeout));
    app.pacing_wait(false, Some(ms(10)), |timeout| seen.push(timeout));
    app.pacing_wait(false, Some(Duration::ZERO), |timeout| seen.push(timeout));
    assert_eq!(seen, [ms(4), ms(1), ms(2), ms(4)]);

    let rom = write(&scratch.0, "Wake.bin", &counter(b'W'));
    app.open(&rom).unwrap();
    wait_for("first frame wake", || wakes.load(Ordering::Relaxed) >= 1);
    // The helper that builds the session wakes the loop too, so the first
    // wake can come before the first picture.
    let mut after_first = 0;
    wait_for("first picture", || {
        after_first = wakes.load(Ordering::Relaxed);
        app.refresh_game().0 && app.presenter.picture.is_some()
    });
    wait_for("next frame wake after take", || {
        wakes.load(Ordering::Relaxed) > after_first
    });
    app.close().unwrap();
}
