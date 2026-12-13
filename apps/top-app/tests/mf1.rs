// SPDX-License-Identifier: MPL-2.0
#[path = "../src/test_profile.rs"]
mod test_profile;

use std::{fs, num::NonZeroU64, path::PathBuf, process::Command};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, PcmBatch, Probe, RunControl, RunOutcome, StepUnit, VideoOut,
};
use top_session::{DebugSession, Format, M68K, M68K_SPACE, MdSettings};

struct Discard;
impl AudioSink for Discard {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
struct Frame {
    edge: u64,
    vid2: Option<String>,
    aud1: Option<String>,
    stop_rules: Vec<u64>,
    field_finalized: bool,
}

#[derive(Deserialize)]
struct Transcript {
    frames: Vec<Frame>,
    screenshots: Vec<String>,
    warnings: Vec<String>,
    frame_pumps: usize,
    event_stalls: usize,
    window_attempts: usize,
    audio_device_attempts: usize,
    sdl_windows: usize,
}

fn direct(session: &mut DebugSession) -> Frame {
    let outcome = session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        },
    );
    let (stop_rules, field_finalized) = match outcome {
        RunOutcome::FrameDone => (Vec::new(), true),
        RunOutcome::Stopped(stop) => {
            assert!(stop.device_errors.is_empty(), "{stop:?}");
            (
                stop.stops.into_iter().map(|hit| hit.rule_id).collect(),
                stop.field_finalized,
            )
        }
    };
    Frame {
        edge: session.cut().edge,
        vid2: session
            .digests()
            .map(|digest| format!("{:016x}", digest.vid2)),
        aud1: session
            .digests()
            .map(|digest| format!("{:016x}", digest.aud1)),
        stop_rules,
        field_finalized,
    }
}

fn pad(session: &mut DebugSession, buttons: u16) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .unwrap();
}

#[test]
#[ignore = "assembles the repository's original cartridge; run tools/frontend-mf1.sh"]
fn mf1() {
    let work = PathBuf::from(std::env::var_os("TOP_MF1_FIXTURE").expect("fixture directory"));
    let script = work.join("s.json");
    fs::write(&script, include_bytes!("s.json")).unwrap();
    fs::write(
        work.join("config.toml"),
        "version = 99\n[options]\nfuture = 1\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .args(["--headless", "--script"])
        .arg(&script)
        .env("SDL_VIDEO_DRIVER", "dummy")
        .env("SDL_AUDIO_DRIVER", "dummy")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Transcript = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (
            actual.window_attempts,
            actual.audio_device_attempts,
            actual.sdl_windows
        ),
        (0, 0, 0)
    );
    assert_eq!(actual.frame_pumps, actual.frames.len());
    assert_eq!(
        actual.event_stalls, 0,
        "the core waited for an undrained queue"
    );
    assert_eq!(actual.warnings.len(), 2);

    let expected = session_path(&work);
    assert_eq!(actual.frames.len(), expected.len());
    for (index, (actual, expected)) in actual.frames.iter().zip(&expected).enumerate() {
        assert_eq!(actual, expected, "frame {index}");
    }
    let screenshot = fs::read(work.join("actual.ppm")).unwrap();
    let digest = format!("{:x}", Sha256::digest(&screenshot));
    assert_eq!(actual.screenshots, [digest.as_str()]);
    assert_eq!(digest, include_str!("screenshot.sha256").trim());
    println!(
        "M-F1 matched {} session cuts, one reference screenshot and its save thumbnail; {} frame drains with zero event-queue stalls; zero window and audio-device attempts and no SDL window",
        actual.frames.len(),
        actual.frame_pumps
    );
}

fn session_path(work: &std::path::Path) -> Vec<Frame> {
    let rom = fs::read(work.join("frontend.bin")).unwrap();
    let symbols = fs::read(work.join("frontend.elf")).unwrap();
    let mut session = MdSettings::default()
        .load(&rom, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
        .unwrap();
    session.set_dac_profile(test_profile::SYNTHETIC);
    assert!(
        session
            .symbols()
            .add_elf("frontend.elf", &symbols)
            .unwrap()
            .is_empty()
    );
    let mut expected = Vec::new();
    for field in 0..300 {
        match field {
            20 | 250 => pad(&mut session, 16),
            75 => pad(&mut session, 32),
            150 => pad(&mut session, 0),
            _ => {}
        }
        let frame = direct(&mut session);
        assert!(frame.stop_rules.is_empty());
        expected.push(frame);
        if matches!(field, 18 | 22) {
            let mut sampled = [0];
            session.peek(M68K_SPACE, 0x00ff_0000, &mut sampled).unwrap();
            assert_eq!(sampled[0], u8::from(field != 18), "guest sampled its pad");
        }
    }
    assert_ne!(
        expected[18].vid2, expected[22].vid2,
        "scripted pad reached the game's display"
    );
    let save = session.save_slot("Script save").unwrap();
    assert_eq!(
        fs::read(work.join("slot.topstate")).unwrap(),
        save,
        "slot and resolved thumbnail"
    );
    pad(&mut session, 64);
    expected.extend((0..4).map(|_| direct(&mut session)));
    session.load_slot(&save).unwrap();
    session.pause().unwrap();
    let frame_step = session.step(StepUnit::Field).unwrap();
    let stepped = direct(&mut session);
    assert!(stepped.field_finalized);
    assert_eq!(stepped.stop_rules, [frame_step]);
    expected.push(stepped);
    let rule = session.break_at_label("m68k:sample_pad").unwrap();
    for _ in 0..3 {
        let frame = direct(&mut session);
        let hit = frame.stop_rules == [rule];
        expected.push(frame);
        if hit {
            break;
        }
    }
    assert_eq!(expected.last().unwrap().stop_rules, [rule]);
    let instruction = session
        .step(StepUnit::Instruction { master: M68K })
        .unwrap();
    let stepped = direct(&mut session);
    assert_eq!(stepped.stop_rules, [instruction]);
    assert!(stepped.edge > expected.last().unwrap().edge);
    expected.push(stepped);
    session.clear_rule(rule).unwrap();
    expected.extend((0..3).map(|_| direct(&mut session)));

    expected
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and the F18 fixture directory"]
fn shader_vid2() {
    use serde_json::json;

    let work = PathBuf::from(std::env::var_os("TOP_F18_FIXTURE").expect("fixture directory"));
    let src = include_str!("../../../crates/top-shader/presets/scanlines.slang");
    fs::write(work.join("valid.slang"), src).unwrap();
    fs::write(
        work.join("invalid.slang"),
        src.replace("vec4(texture", "nonsense(texture"),
    )
    .unwrap();
    fs::write(work.join("malformed.slangp"), "shaders = broken\n").unwrap();
    fs::write(
        work.join("compile.slangp"),
        "shaders = 1\nshader0 = invalid.slang\n",
    )
    .unwrap();
    fs::write(
        work.join("missing.slangp"),
        "shaders = 1\nshader0 = valid.slang\ntextures = Missing\nMissing = absent.png\n",
    )
    .unwrap();
    fs::write(
        work.join("valid.slangp"),
        "shaders = 1\nshader0 = valid.slang\nfilter_linear0 = false\nwrap_mode0 = clamp_to_edge\n",
    )
    .unwrap();

    let (baseline, _) = run_shader_script(&work, &json!({}));
    let (built_in, stderr) =
        run_shader_script(&work, &json!({"shader": {"built_in": "scanlines"}}));
    assert!(!stderr.contains("shader preset"), "{stderr}");
    assert_eq!(built_in.frames, baseline.frames, "built-in VID2 / AUD1");
    assert_ne!(
        built_in.screenshots, baseline.screenshots,
        "game shader must affect presentation"
    );
    let (file, stderr) = run_shader_script(&work, &json!({"shader": {"file": "valid.slangp"}}));
    assert!(!stderr.contains("shader preset"), "{stderr}");
    assert_eq!(file.frames, baseline.frames, "loaded preset VID2 / AUD1");
    assert_eq!(
        file.screenshots, built_in.screenshots,
        "file and built-in Slang"
    );

    for (name, reason) in [
        ("malformed.slangp", "preset parse error"),
        ("compile.slangp", "shader compile error"),
        ("missing.slangp", "absent.png"),
    ] {
        let (actual, stderr) = run_shader_script(&work, &json!({"shader": {"file": name}}));
        assert!(
            stderr.contains("topemu: shader preset")
                && stderr.contains(name)
                && stderr.contains(reason),
            "{stderr}"
        );
        assert_eq!(
            actual.screenshots, baseline.screenshots,
            "{name}: game and UI"
        );
        assert_eq!(actual.frames, baseline.frames, "{name}: session digests");
        println!("{name}: direct game picture and UI kept");
    }
    println!(
        "VID2 and AUD1 matched across all {} cuts in each run",
        baseline.frames.len()
    );
}

#[cfg(target_os = "linux")]
fn run_shader_script(work: &std::path::Path, opengl: &serde_json::Value) -> (Transcript, String) {
    use serde_json::json;

    let script_path = work.join("shader.json");
    let script = json!({
        "synthetic_dac": true,
        "opengl": opengl,
        "commands": [
            {"op": "open", "rom": "frontend.bin"},
            {"op": "play", "fields": 4},
            {"op": "screenshot", "path": "shader.ppm"},
            {"op": "quit"}
        ]
    });
    fs::write(&script_path, serde_json::to_vec(&script).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .args(["--headless", "--script"])
        .arg(&script_path)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    let driver = if std::env::var_os("TOP_GL_RENDER_NODE").is_some() {
        "Radeon"
    } else {
        "llvmpipe"
    };
    assert!(
        stderr
            .lines()
            .any(|line| line.starts_with("topemu: OpenGL renderer: ") && line.contains(driver)),
        "{stderr}"
    );
    let transcript: Transcript = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (
            transcript.window_attempts,
            transcript.audio_device_attempts,
            transcript.sdl_windows
        ),
        (0, 0, 0)
    );
    assert_eq!(transcript.frames.len(), 4);
    assert!(transcript.frames.iter().all(|frame| frame.vid2.is_some()));
    (transcript, stderr)
}
