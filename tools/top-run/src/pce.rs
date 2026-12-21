// SPDX-License-Identifier: MPL-2.0
//! Headless `HuCard` launch and canonical A/V capture.

use std::{
    ffi::OsString,
    io::Write as _,
    num::NonZeroU64,
    path::{Path, PathBuf},
};
use top_core::pce::PceRegion;
use top_host_api::{ExecutionPhase, FrameOutputs, FrameRef, RunControl, RunOutcome, VideoOut};
use top_runtime::{
    PceLaunchOptions, PceSession, PceViewport, PreparedPce, atomic_replace,
    content::PceEncoding,
    performance::{self, Stage},
};

pub(super) const USAGE: &str = "top-run --pce IMAGE.pce FIELDS [--region jp|us] [--encoding cpu|reversed] [--full-raster] [--frame-out PATH.ppm] [--audio-out PATH.wav] [--measure]";

#[derive(Default)]
struct Options {
    launch: PceLaunchOptions,
    viewport: PceViewport,
    frame: Option<PathBuf>,
    audio: Option<PathBuf>,
    measure: bool,
}

pub(super) fn dispatch(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let image = PathBuf::from(args.next().ok_or(USAGE)?);
    let fields = args
        .next()
        .and_then(|n| n.to_str()?.parse::<u64>().ok())
        .filter(|&n| n != 0)
        .ok_or(USAGE)?;
    let mut options = Options::default();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--region") if options.launch.region.is_none() => {
                options.launch.region = Some(
                    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                        Some("jp") => PceRegion::Japan,
                        Some("us") => PceRegion::UnitedStates,
                        _ => return Err(USAGE.into()),
                    },
                );
            }
            Some("--encoding") if options.launch.card.encoding.is_none() => {
                options.launch.card.encoding = Some(
                    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                        Some("cpu") => PceEncoding::CpuOrder,
                        Some("reversed") => PceEncoding::BitReversed,
                        _ => return Err(USAGE.into()),
                    },
                );
            }
            Some("--frame-out") if options.frame.is_none() => {
                options.frame = Some(args.next().ok_or(USAGE)?.into())
            }
            Some("--audio-out") if options.audio.is_none() => {
                options.audio = Some(args.next().ok_or(USAGE)?.into())
            }
            Some("--full-raster") => options.viewport = PceViewport::FullRaster,
            Some("--measure") => options.measure = true,
            _ => return Err(USAGE.into()),
        }
    }
    if options.frame.is_some() && options.frame == options.audio {
        return Err("The frame and audio outputs need separate paths.".into());
    }
    let content = PreparedPce::from_path(&image, options.launch, &[])
        .map_err(|error| format!("{}: {error}", image.display()))?;
    let mut session = content
        .boot(NonZeroU64::MIN)
        .map_err(|error| format!("PC Engine launch: {error:?}"))?;
    session.set_viewport(options.viewport);
    if options.measure {
        let (result, meter) = performance::measure_sampled(Stage::Presentation, |callbacks| {
            session.set_profiling(Some(callbacks));
            let result = run(&mut session, fields, &options);
            session.set_profiling(None);
            result
        });
        result?;
        for stage in performance::PCE_STAGES {
            println!(
                "{} work={} wall_ns={}",
                stage.label(),
                meter.work[stage as usize],
                meter.wall[stage as usize].as_nanos()
            );
        }
        Ok(())
    } else {
        run(&mut session, fields, &options)
    }
}

struct DiscardEffects;

impl top_host_api::EffectSink for DiscardEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn run(session: &mut PceSession, fields: u64, options: &Options) -> Result<(), String> {
    let mut audio = super::Audio::default();
    let mut effects = DiscardEffects;
    for index in 0..fields {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        let ctl = RunControl {
            video: options.frame.is_some() && index == fields - 1,
            audio: options.audio.is_some(),
            audio_never_needed: options.audio.is_none(),
            phase: ExecutionPhase::Retained,
        };
        let stop = top_host_api::CoreSession::run_frame(session, ctl, &mut out);
        if stop != RunOutcome::FrameDone {
            return Err(format!("PC Engine field {index}: {stop:?}"));
        }
        if let Some(path) = options.frame.as_ref().filter(|_| ctl.video) {
            let VideoOut::Software(frame) = out.video else {
                return Err("No PC Engine frame produced".into());
            };
            write_ppm(path, frame)?;
        }
    }
    if let Some(path) = &options.audio {
        write_wav(path, &audio.frames)?;
    }
    let cut = session.cut().edge;
    let hash = session
        .state_hash()
        .map_err(|error| format!("PC Engine state: {error:?}"))?;
    let digest = session
        .digests()
        .ok_or("No complete PC Engine field produced")?;
    println!(
        "pce fields={fields} cut={cut} state={hash:016x} vid2={:016x} aud1={:016x}",
        digest.vid2, digest.aud1
    );
    Ok(())
}

fn write_output(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_replace(path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn write_ppm(path: &Path, frame: FrameRef<'_>) -> Result<(), String> {
    let mut bytes = Vec::new();
    write!(bytes, "P6\n{} {}\n255\n", frame.width, frame.height)
        .map_err(|error| error.to_string())?;
    for row in 0..frame.height as usize {
        let start = row * frame.pitch as usize;
        for pixel in frame.pixels[start..start + frame.width as usize * 4].chunks_exact(4) {
            let word = u32::from_ne_bytes(pixel.try_into().expect("XRGB8888 pixel"));
            bytes.extend_from_slice(&word.to_be_bytes()[1..]);
        }
    }
    write_output(path, &bytes)
}

fn write_wav(path: &Path, frames: &[[i16; 2]]) -> Result<(), String> {
    const RATE: u32 = 48_000;
    let len = u32::try_from(frames.len())
        .ok()
        .and_then(|len| len.checked_mul(4))
        .filter(|&len| len <= u32::MAX - 36)
        .ok_or("PCM exceeds the WAV size limit")?;
    let mut bytes = Vec::with_capacity(44 + len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(len + 36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(4 * RATE).to_le_bytes());
    bytes.extend_from_slice(b"\x04\0\x10\0data");
    bytes.extend_from_slice(&len.to_le_bytes());
    for &[left, right] in frames {
        bytes.extend_from_slice(&left.to_le_bytes());
        bytes.extend_from_slice(&right.to_le_bytes());
    }
    write_output(path, &bytes)
}
