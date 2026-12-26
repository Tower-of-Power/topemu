// SPDX-License-Identifier: MPL-2.0
//! The desktop's presenters under its own loop, measured without showing a
//! window (review of reference 337). The real runtime plays the repository's
//! `frontend.s` cartridge with timer pacing, null audio and the synthetic
//! DAC; the shell lays out at the desktop's default 1152×720. The window is
//! a hidden one on SDL's `offscreen` driver: an EGL pbuffer that no display
//! shows, so a swap waits for no vblank. Off draws through SDL's renderer
//! on it, a preset through the `gl` presenter, as the desktop does.
//!
//! ```text
//! make -C testroms CROSS=<m68k-elf-> OUT=<dir> <dir>/frontend.bin
//! TOP_SHADER_BENCH_ROM=<dir>/frontend.bin [LIBGL_ALWAYS_SOFTWARE=1] \
//!   cargo test --release -p top-app --bins shading_bench -- --ignored --nocapture
//! ```
//!
//! A field is **dropped** when the core produced it and it never reached
//! the screen: the presenter was not ready to take it before the next one.
// A report of counts and times: the casts lose nothing that is printed.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
use std::{
    path::Path,
    time::{Duration, Instant},
};

use top_gfx::{GfxBackend, OwnedFrame, SurfaceConfig, Vsync};
use top_gfx_sdl::SdlBackend;
use top_platform_sdl::create_canvas;
use top_runtime::{AudioConfig, Command, MonotonicClock, NullAudioDevice, Runtime, RuntimeOptions};
use top_ui::{
    UiBridge, UiInput,
    game_list::GameId,
    shell::{RunningGame, Shell, ShellModel},
};

use crate::{
    GameRuntime,
    desktop::gl::{Drawn, GlScreen, window_tests::offscreen},
    native,
    presenter::{Presenter, shell_status},
    test_profile::SYNTHETIC,
};

const SIZE: [u32; 2] = [1152, 720];
const WARM: Duration = Duration::from_secs(3);
const MEASURE: Duration = Duration::from_secs(6);
const FIELD: Duration = Duration::from_micros(16_683);

struct Row {
    draw: (f64, f64),
    speed: f64,
    fps: f64,
    produced: u64,
    dropped: u64,
    stage: String,
}

fn percentile(samples: &mut [f64], p: f64) -> f64 {
    if samples.is_empty() {
        return f64::NAN;
    }
    samples.sort_by(f64::total_cmp);
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

fn spawn(rom: &[u8]) -> GameRuntime {
    let bytes = rom.to_vec();
    let mut game = GameRuntime::new(
        Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| {
                let mut session = native(
                    &top_session::MdSettings::default(),
                    &bytes,
                    &crate::bios::MdFirmware::default(),
                    None,
                )?;
                session.set_dac_profile(SYNTHETIC);
                Ok(session)
            },
        )
        .unwrap(),
    );
    game.send(Command::Resume).unwrap();
    game
}

#[allow(clippy::too_many_lines)]
fn measure(rom: &[u8], preset: &'static str, window: &top_platform_sdl::Window) -> Row {
    let mut sdl = Presenter::new(SdlBackend::default());
    let mut gl = None;
    if preset == "off" {
        sdl.backend
            .attach_window(create_canvas(window, None).unwrap());
        sdl.backend
            .configure_surface(&SurfaceConfig { size: SIZE })
            .unwrap();
    } else {
        // As the desktop: SDL's canvas has had the window first.
        drop(create_canvas(window, None).unwrap());
        gl = Some(GlScreen::start(window, preset, SIZE).unwrap());
    }
    let mut game = spawn(rom);
    let mut bridge = UiBridge::default();
    let mut shell = Shell::default();
    let start = Instant::now();
    let mut measuring: Option<(Instant, u64, u64)> = None;
    let (mut draws, mut taken, mut samples) = (0u64, 0u64, Vec::new());
    let mut stage = String::new();
    loop {
        let now = Instant::now();
        if measuring.is_none() && now.duration_since(start) >= WARM {
            measuring = Some((now, taken, game.runtime.status().dropped_frames));
        }
        if let Some((since, ..)) = measuring
            && now.duration_since(since) >= MEASURE
        {
            break;
        }
        let mut events = Vec::new();
        game.drain(&mut events);
        let (new, ticket) = sdl.take(&mut game.frames);
        if new {
            // A retry still consumed a field the core produced. Only the
            // presentation rate and draw times exclude that field.
            taken += 1;
            let status = game.runtime.status();
            let slots = [None; 10];
            let model = ShellModel {
                game: Some(RunningGame {
                    id: GameId(1),
                    paused: status.paused,
                    slot_ready: status.slot_ready,
                    debug_stop: false,
                    video: sdl.game_video(),
                    slots: &slots,
                }),
                status: shell_status(&status, AudioConfig::default(), "bench", &[]),
                ..ShellModel::default()
            };
            let mut rect = None;
            let frame = bridge.run(
                UiInput {
                    size: SIZE,
                    scale: 1.,
                    time: now.duration_since(start).as_secs_f64(),
                    focused: true,
                },
                Vec::new(),
                |ui| rect = shell.show(ui, model).video_rect,
            );
            let painting = Instant::now();
            let feedback = if let Some(screen) = &mut gl {
                let source = sdl.picture.as_ref().map(OwnedFrame::as_frame);
                match screen.draw(SIZE, rect, frame, None, source, FIELD) {
                    Drawn::Retry => None,
                    Drawn::Shown { feedback, notice } => {
                        if let Some(notice) = notice {
                            stage = notice;
                        }
                        Some(feedback)
                    }
                    Drawn::Stop(message) => {
                        stage = format!(
                            "fell back after {taken} fields, {:.2} s: {message}",
                            start.elapsed().as_secs_f64()
                        );
                        break;
                    }
                }
            } else {
                Some(sdl.draw(SIZE, rect, frame, Vsync::Off, None, None).unwrap())
            };
            if measuring.is_some() && feedback.is_some() {
                samples.push(painting.elapsed().as_secs_f64() * 1000.);
                draws += 1;
            }
            if let Some(ticket) = ticket {
                game.runtime
                    .presented(ticket, feedback.unwrap_or_default())
                    .unwrap();
            }
        }
        // The desktop's own cadence with timer pacing.
        std::thread::sleep(Duration::from_millis(4));
    }
    let status = game.runtime.status();
    let (since, from, mailbox) = measuring.unwrap_or((start, 0, 0));
    let elapsed = since.elapsed().as_secs_f64();
    let dropped = status.dropped_frames - mailbox;
    let produced = taken - from + dropped;
    let rate = status.content_rate.map_or(f64::NAN, |rate| {
        rate.numerator as f64 / rate.denominator.get() as f64
    });
    if stage.is_empty() {
        stage = gl.as_ref().map_or_else(
            || sdl.backend.renderer_name().unwrap_or("SDL").to_owned(),
            |screen| screen.driver.clone(),
        );
    }
    drop(gl);
    sdl.backend.retire_surface();
    game.runtime.shutdown().unwrap();
    Row {
        draw: (
            percentile(&mut samples, 0.5),
            percentile(&mut samples, 0.95),
        ),
        speed: produced as f64 / elapsed / rate,
        fps: draws as f64 / elapsed,
        produced,
        dropped,
        stage,
    }
}

#[test]
#[ignore = "a timed measurement; needs TOP_SHADER_BENCH_ROM, see the module notes"]
fn shading_bench() {
    let rom = std::fs::read(Path::new(
        &std::env::var_os("TOP_SHADER_BENCH_ROM").expect("TOP_SHADER_BENCH_ROM"),
    ))
    .unwrap();
    let presets = std::env::var("TOP_SHADER_BENCH_PRESETS")
        .unwrap_or_else(|_| "off,scanlines,crt-beam,scale2x,scale4x".into());
    let (_sdl, _video, window) = offscreen(SIZE).unwrap();
    println!(
        "| Preset | Draw p50 / p95 (ms) | Emulated speed | Presented fps | Fields produced | Fields dropped | Presenter |"
    );
    println!("|---|---:|---:|---:|---:|---:|---|");
    for name in presets.split(',') {
        let preset: &'static str = match name {
            "off" => "off",
            "scanlines" => "scanlines",
            "crt-beam" => "crt-beam",
            "scale2x" => "scale2x",
            "scale4x" => "scale4x",
            other => panic!("unknown preset {other}"),
        };
        let row = measure(&rom, preset, &window);
        println!(
            "| {preset} | {:.2} / {:.2} | {:.3}× | {:.2} | {} | {} | {} |",
            row.draw.0, row.draw.1, row.speed, row.fps, row.produced, row.dropped, row.stage,
        );
    }
}
