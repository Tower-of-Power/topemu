// SPDX-License-Identifier: MPL-2.0
//! Cartridge-only adapter sweep. Captures and BIOS paths remain private.
use std::{fs, num::NonZeroU64, path::Path};

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_core::{Board, HackId, MdOptions, S32xFirmware, cartridge::Format};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_session::MdSettings;

use super::Settings;

struct Effects;
impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn retro_buttons(mask: u16) -> u16 {
    use top_core::buttons as b;
    [
        b::B,
        b::A,
        b::MODE,
        b::START,
        b::UP,
        b::DOWN,
        b::LEFT,
        b::RIGHT,
        b::C,
        b::Y,
        b::X,
        b::Z,
    ]
    .iter()
    .enumerate()
    .fold(0, |result, (bit, button)| {
        result | if mask & button != 0 { 1 << bit } else { 0 }
    })
}

#[derive(Default)]
struct Audio(u16);
impl top_host_api::AudioSink for Audio {
    fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
        for sample in batch.frames.iter().flatten() {
            self.0 = self.0.max(sample.unsigned_abs());
        }
    }
}

#[derive(Default, Serialize)]
struct Pass {
    status: &'static str,
    fields: u64,
    faults: Vec<Value>,
    video_digests: Vec<Option<String>>,
    picture_digests: Vec<Option<String>>,
    aud1: Option<String>,
    pcm_peak: u16,
    first_picture_field: Option<u64>,
    last_picture_field: Option<u64>,
    fired_hypotheses: Vec<String>,
    capture: Option<String>,
    capture_field: Option<u64>,
    host_seconds: f64,
    incomplete_fields: Vec<u64>,
}

fn firmware(paths: &[std::path::PathBuf; 3]) -> Result<S32xFirmware, String> {
    fn read<const N: usize>(path: &Path) -> Result<Box<[u8; N]>, String> {
        fs::read(path)
            .map_err(|e| e.to_string())?
            .into_boxed_slice()
            .try_into()
            .map_err(|_| format!("32X BIOS must be {N} bytes"))
    }
    Ok(S32xFirmware {
        overlay: read(&paths[0])?,
        master: read(&paths[1])?,
        slave: read(&paths[2])?,
    })
}

fn capture(path: &Path, frame: top_host_api::FrameRef<'_>) -> Result<(), String> {
    if path.is_symlink() {
        return Err("refusing symlink capture".into());
    }
    let mut rgb = Vec::new();
    for row in frame
        .pixels
        .chunks_exact(frame.pitch as usize)
        .take(frame.height as usize)
    {
        for pixel in row[..frame.width as usize * 4].chunks_exact(4) {
            let [_, r, g, b] = u32::from_ne_bytes(pixel.try_into().unwrap()).to_be_bytes();
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    let mut file = fs::OpenOptions::new();
    file.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        file.mode(0o600);
    }
    let mut encoder = png::Encoder::new(
        file.open(path).map_err(|e| e.to_string())?,
        frame.width,
        frame.height,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut png| png.write_image_data(&rgb))
        .map_err(|e| e.to_string())
}

fn load(
    image: &[u8],
    settings: &Settings,
    strict: bool,
) -> Result<top_session::NativeSession<top_core::S32x>, String> {
    let mut config = MdSettings::new(
        Board {
            pal: settings.pal,
            overseas: !settings.japan,
            ..Board::EARLY_NTSC
        },
        MdOptions {
            strict_video: strict,
            ..MdOptions::default()
        },
    );
    config.add_s32x_hacks();
    let mut session = config
        .load_s32x(
            image,
            Format::Auto,
            Box::new([]),
            firmware(
                settings
                    .s32x_bios
                    .as_ref()
                    .ok_or("--32x-bios requires M68000, master and slave files")?,
            )?,
            NonZeroU64::MIN,
            None,
        )
        .map_err(|e| format!("{e:?}"))?;
    session.set_dac_profile(top_session::MEASURED);
    Ok(session)
}

fn script(settings: &Settings) -> Vec<super::Change> {
    if settings.script == super::default_script() {
        [(300, 128), (306, 0), (900, 128), (906, 0)]
            .into_iter()
            .map(|(field, buttons)| super::Change {
                field,
                port: 0,
                buttons,
            })
            .collect()
    } else {
        settings.script.clone()
    }
}

// Uniform backgrounds do not by themselves establish image signal.
fn picture_signal(frame: top_host_api::FrameRef<'_>) -> bool {
    let mut first = None;
    frame
        .pixels
        .chunks_exact(frame.pitch as usize)
        .take(frame.height as usize)
        .any(|row| {
            row[..frame.width as usize * 4].chunks_exact(4).any(|p| {
                let color = u32::from_ne_bytes(p.try_into().unwrap()) & 0x00ff_ffff;
                color != *first.get_or_insert(color)
            })
        })
}

#[derive(Default)]
struct State(Vec<u8>);
impl top_host_api::StateSink for State {
    fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

type Session = top_session::NativeSession<top_core::S32x>;

struct NativePicture {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    pitch: u32,
    format: top_host_api::PixelFormat,
    aspect: top_host_api::Ratio,
}
impl NativePicture {
    fn write(&self, path: &Path) -> Result<(), String> {
        capture(
            path,
            top_host_api::FrameRef {
                pixels: &self.pixels,
                width: self.width,
                height: self.height,
                pitch: self.pitch,
                format: self.format,
                aspect: self.aspect,
                field: None,
            },
        )
    }
}

struct Observation {
    vid2: Option<String>,
    aud1: Option<String>,
    picture_digest: Option<String>,
    picture: bool,
    peak: u16,
    native: Option<NativePicture>,
}

fn step(
    session: &mut Session,
    index: u64,
    script: &[super::Change],
    omit: bool,
    retain: bool,
) -> Result<Observation, Value> {
    for change in script.iter().filter(|c| c.field == index && !omit) {
        session
            .sample_pad(u32::from(change.port), retro_buttons(change.buttons))
            .map_err(|e| json!({"input_error":format!("{e:?}")}))?;
    }
    let mut audio = Audio::default();
    if let RunOutcome::Stopped(stop) = session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut Effects,
        },
    ) {
        return Err(
            json!({"tick":stop.cut.edge,"device_errors":stop.device_errors.iter().map(|fault| json!({"source":fault.source.0,"code":fault.code,"diagnostics":fault.diagnostics.iter().map(|d| format!("{d:?}")).collect::<Vec<_>>()})).collect::<Vec<_>>(),"debug_stops":stop.stops.len()}),
        );
    }
    let digest = session.digests();
    let mut observation = Observation {
        vid2: digest.map(|d| format!("{:016x}", d.vid2)),
        aud1: digest.map(|d| format!("{:016x}", d.aud1)),
        picture_digest: None,
        picture: false,
        peak: audio.0,
        native: None,
    };
    if let Some(frame) = session.native_composite() {
        observation.picture = picture_signal(frame);
        if digest.is_some() && frame.field.is_some_and(|info| info.complete) {
            observation.picture_digest = Some(format!("{:x}", Sha256::digest(frame.pixels)));
            observation.native = retain.then(|| NativePicture {
                pixels: frame.pixels.to_vec(),
                width: frame.width,
                height: frame.height,
                pitch: frame.pitch,
                format: frame.format,
                aspect: frame.aspect,
            });
        }
    }
    Ok(observation)
}

#[derive(Serialize)]
struct Probe {
    field: u64,
    snapshot_tick: u64,
    restored_tick: u64,
    control_status: &'static str,
    control_picture_digests: Vec<Option<String>>,
    faults: Vec<Value>,
    picture_changed: bool,
}

fn branch(
    session: &mut Session,
    index: u64,
    script: &[super::Change],
    fields: u64,
) -> Result<Probe, String> {
    use top_host_api::{StateContext, StateSource};
    let mut state = State::default();
    let at = session.cut();
    session
        .save_state(StateContext::SameInstance, &mut state)
        .map_err(|e| format!("save branch: {e:?}"))?;
    let mut probe = Probe {
        field: index,
        snapshot_tick: at.edge,
        restored_tick: 0,
        control_status: "completed",
        control_picture_digests: Vec::new(),
        faults: Vec::new(),
        picture_changed: false,
    };
    for field in index..fields.min(index + 60) {
        match step(session, field, script, field == index, false) {
            Ok(observed) => probe.control_picture_digests.push(observed.picture_digest),
            Err(fault) => {
                probe.faults.push(fault);
                probe.control_status = "stopped";
                break;
            }
        }
    }
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&state.0))
        .map_err(|e| format!("restore branch: {e:?}"))?;
    probe.restored_tick = session.cut().edge;
    if session.cut() != at {
        return Err("branch did not restore the machine cut".into());
    }
    Ok(probe)
}

fn different(control: Option<&str>, main: Option<&str>) -> bool {
    control
        .zip(main)
        .is_some_and(|(control, main)| control != main)
}

fn state(pass: &Pass, probes: &[Probe]) -> &'static str {
    if pass.first_picture_field.is_none() {
        "nothing"
    } else if probes.iter().any(|p| p.picture_changed) {
        "intro"
    } else {
        "loads"
    }
}

fn classify(pass: &Pass, settings: &Settings) -> &'static str {
    match pass.status {
        "load_error" => "load_error",
        "stopped" => "device_stop",
        "host_failure" => "host_failure",
        "branch_state_error" => "state_error",
        "completed" if !pass.incomplete_fields.is_empty() => "incomplete_output",
        "completed" if pass.first_picture_field.is_none() => "no_picture",
        "completed" if pass.pcm_peak < settings.silent_below => "silent",
        "completed" => "ok",
        _ => "run_error",
    }
}

fn report(normal: &Pass, strict: &Pass, probes: &[Probe], settings: &Settings) -> Value {
    json!({"normal":normal,"strict":strict,"class":classify(normal,settings),"state":state(normal,probes),"start_probes":probes,"boot":normal.fields>0,"image_signal":normal.first_picture_field.is_some(),"audio_signal":normal.pcm_peak>=settings.silent_below})
}

fn checkpoint(path: &Path, report: &Value) -> Result<(), String> {
    let next = path.with_extension("next");
    if next.is_symlink() || path.is_symlink() {
        return Err("refusing symlink progress output".into());
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    serde_json::to_writer(options.open(&next).map_err(|e| e.to_string())?, report)
        .map_err(|e| e.to_string())?;
    fs::rename(next, path).map_err(|e| e.to_string())
}

fn fired(session: &Session, pass: &mut Pass) {
    pass.fired_hypotheses.clear();
    for (id, name) in [
        (HackId::X32PreEnableComm, "HACK-0018"),
        (HackId::X32ResetEnable, "HACK-0019"),
    ] {
        if session.fired_boot_hacks() & top_core::VideoHacks::STRICT.with(id, true).bits() != 0 {
            pass.fired_hypotheses.push(name.into());
        }
    }
}

#[allow(clippy::too_many_lines)] // One field transaction owns capture, branches, and progress checkpoints.
fn run(
    image: &[u8],
    settings: &Settings,
    strict: bool,
    output: Option<(&Path, &str, &Pass)>,
) -> Result<(Pass, Vec<Probe>), String> {
    let mut session = match load(image, settings, strict) {
        Ok(session) => session,
        Err(error) => {
            return Ok((
                Pass {
                    status: "load_error",
                    faults: vec![json!({"reason":error})],
                    ..Pass::default()
                },
                Vec::new(),
            ));
        }
    };
    let mut pass = Pass {
        status: "completed",
        ..Pass::default()
    };
    let mut probes: Vec<Probe> = Vec::new();
    let script = script(settings);
    let mut last = None;
    let budget = if strict {
        settings.fields.min(60)
    } else {
        settings.fields
    };
    let paths = output.map(|(dir, hash, _)| {
        (
            dir.join(format!("{hash}-native.png")),
            dir.join(format!("{hash}-progress.json")),
        )
    });
    for index in 0..budget {
        if !strict && index >= 1200 && !probes.iter().any(|p| p.picture_changed) {
            break;
        }
        if !strict
            && [300, 900].contains(&index)
            && script
                .iter()
                .any(|c| c.field == index && c.port == 0 && c.buttons & 128 != 0)
        {
            match branch(&mut session, index, &script, budget) {
                Ok(probe) => probes.push(probe),
                Err(error) => {
                    pass.status = "branch_state_error";
                    pass.faults
                        .push(json!({"field":index,"branch_state_error":error}));
                    break;
                }
            }
        }
        let started = std::time::Instant::now();
        let observed = step(&mut session, index, &script, false, output.is_some());
        pass.host_seconds += started.elapsed().as_secs_f64();
        match observed {
            Ok(observed) => {
                pass.fields += 1;
                if observed.picture {
                    pass.first_picture_field.get_or_insert(pass.fields);
                    pass.last_picture_field = Some(pass.fields);
                }
                for probe in &mut probes {
                    if let Some(offset) = index
                        .checked_sub(probe.field)
                        .and_then(|n| usize::try_from(n).ok())
                    {
                        probe.picture_changed |= probe
                            .control_picture_digests
                            .get(offset)
                            .is_some_and(|control| {
                                different(control.as_deref(), observed.picture_digest.as_deref())
                            });
                    }
                }
                pass.pcm_peak = pass.pcm_peak.max(observed.peak);
                if observed.aud1.is_some() {
                    pass.aud1 = observed.aud1;
                }
                if observed.vid2.is_none() {
                    pass.incomplete_fields.push(pass.fields);
                }
                pass.video_digests.push(observed.vid2);
                pass.picture_digests.push(observed.picture_digest);
                if observed.native.is_some() {
                    pass.capture_field = Some(pass.fields);
                    last = observed.native;
                }
            }
            Err(fault) => {
                pass.status = if fault.get("device_errors").is_some() {
                    "stopped"
                } else {
                    "host_failure"
                };
                pass.faults.push(fault);
                break;
            }
        }
        if let (Some((_, hash, strict_pass)), Some((capture, progress))) = (output, paths.as_ref())
        {
            if pass.fields % 60 == 0 {
                fired(&session, &mut pass);
                if let Some(last) = &last {
                    last.write(capture)?;
                    pass.capture = capture
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned());
                }
                checkpoint(progress, &report(&pass, strict_pass, &probes, settings))?;
                eprintln!("{hash} normal field {}", pass.fields);
            }
        }
    }
    if pass.status != "branch_state_error" {
        fired(&session, &mut pass);
    }
    if let Some((capture, _)) = &paths {
        if let Some(last) = last {
            last.write(capture)?;
            pass.capture = capture
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
        }
    }
    Ok((pass, probes))
}

pub fn sweep(
    image: &[u8],
    settings: &Settings,
    output: &Path,
    hash: &str,
) -> Result<Value, String> {
    if settings.s32x_bios.is_none() {
        return Ok(
            json!({"class":"unavailable_bios","state":"nothing","normal":{"status":"unavailable_bios","fields":0},"strict":{"status":"not_applicable"}}),
        );
    }
    let (strict, _) = run(image, settings, true, None)?;
    let (normal, probes) = run(image, settings, false, Some((output, hash, &strict)))?;
    let result = report(&normal, &strict, &probes, settings);
    checkpoint(&output.join(format!("{hash}-progress.json")), &result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absent_or_incomplete_pictures_never_prove_an_input_response() {
        assert!(!different(None, None));
        assert!(!different(Some("a"), None));
        assert!(!different(None, Some("a")));
        assert!(!different(Some("a"), Some("a")));
        assert!(different(Some("a"), Some("b")));
    }

    #[test]
    fn md_start_maps_to_the_native_retro_pad_start_bit() {
        assert_eq!(retro_buttons(top_core::buttons::START), 1 << 3);
        assert_eq!(retro_buttons(0), 0);
    }
    #[test]
    fn intro_requires_a_picture_and_an_observed_branch_response() {
        let mut pass = Pass::default();
        let probe = Probe {
            field: 300,
            snapshot_tick: 1,
            restored_tick: 1,
            control_status: "completed",
            control_picture_digests: Vec::new(),
            faults: Vec::new(),
            picture_changed: true,
        };
        assert_eq!(state(&pass, &[probe]), "nothing");
        pass.first_picture_field = Some(1);
        assert_eq!(state(&pass, &[]), "loads");
        let probe = Probe {
            field: 300,
            snapshot_tick: 1,
            restored_tick: 1,
            control_status: "completed",
            control_picture_digests: Vec::new(),
            faults: Vec::new(),
            picture_changed: true,
        };
        assert_eq!(state(&pass, &[probe]), "intro");
    }
}

#[cfg(test)]
mod branch_tests {
    use super::*;

    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn control_branch_restores_the_original_cut_and_native_picture() {
        let scratch =
            Scratch(std::env::temp_dir().join(format!("top-32x-branch-{}", std::process::id())));
        fs::create_dir(&scratch.0).unwrap();
        let mut image = vec![0; 0x8000];
        image[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0x00, 0, 0, 2, 0]);
        image[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        image[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
        let paths = [
            scratch.0.join("overlay.bin"),
            scratch.0.join("master.bin"),
            scratch.0.join("slave.bin"),
        ];
        fs::write(&paths[0], &image[..256]).unwrap();
        fs::write(&paths[1], [0; 2048]).unwrap();
        fs::write(&paths[2], [0; 1024]).unwrap();
        let script = vec![
            super::super::Change {
                field: 0,
                port: 0,
                buttons: 128,
            },
            super::super::Change {
                field: 1,
                port: 0,
                buttons: 0,
            },
        ];
        let settings = Settings {
            fields: 2,
            stuck_fields: 1,
            black_fields: 1,
            silent_below: 32,
            pal: false,
            japan: false,
            bios_boot: false,
            wall_time: false,
            script: script.clone(),
            s32x_bios: Some(paths),
        };
        let mut session = load(&image, &settings, false).unwrap();
        let at = session.cut();
        let probe = branch(&mut session, 0, &script, 2).unwrap();
        assert_eq!(session.cut(), at);
        assert_eq!(probe.control_status, "completed");
        assert_eq!(probe.control_picture_digests.len(), 2);
        let first = step(&mut session, 0, &script, false, false)
            .unwrap_or_else(|_| panic!("normal branch stopped"));
        assert_eq!(
            session.pad_buttons(top_core::PortId::One),
            Some(top_core::buttons::START)
        );
        assert!(first.picture_digest.is_some());
        assert_eq!(first.picture_digest, probe.control_picture_digests[0]);
        let second = step(&mut session, 1, &script, false, false)
            .unwrap_or_else(|_| panic!("normal branch stopped"));
        assert_eq!(second.picture_digest, probe.control_picture_digests[1]);
    }
}
