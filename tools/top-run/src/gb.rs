// SPDX-License-Identifier: MPL-2.0
use std::{ffi::OsString, fs, num::NonZeroU64, path::PathBuf};
use top_core::gb::{BootSource, GbConfig, GbProfile};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
    clock::{ClockChoice, HostInstant},
};
use top_runtime::{
    gb::{GbSaveStore, headless_config, launch_headless},
    launch::gb::FIXED_CLOCK,
};

pub(super) const USAGE: &str = "top-run --gb ROM FRAMES [--model dmg|mgb|cgb|agb] [--boot FILE] [--epoch SECONDS] [--save-profile DIR | --import-sav FILE] [--export-sav FILE]";

#[derive(Default)]
struct Options {
    model: Option<GbProfile>,
    boot: Option<PathBuf>,
    epoch: Option<u64>,
    save_profile: Option<PathBuf>,
    import: Option<PathBuf>,
    export: Option<PathBuf>,
}

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

pub(super) fn dispatch(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let path = PathBuf::from(args.next().ok_or(USAGE)?);
    let count = args
        .next()
        .and_then(|value| value.to_str()?.parse::<u64>().ok())
        .filter(|&value| value != 0)
        .ok_or(USAGE)?;
    let opts = parse(args)?;
    let config = boot_config(&opts)?;
    let rom = super::read(&path)?;
    let mut session = launch_headless(rom, config, NonZeroU64::MIN)?;
    // Two runs without a given time are equal (ADR-0069 S11).
    let clock = opts.epoch.map_or(FIXED_CLOCK, |utc| {
        ClockChoice::Host(HostInstant {
            utc,
            offset_seconds: 0,
        })
    });
    let store = if let Some(profile) = opts.save_profile {
        GbSaveStore::open(&profile, &mut session, clock)
            .map_err(|error| error.to_string())?
            .map(|(store, report)| {
                if let Some(report) = report {
                    warn_import(report);
                }
                store
            })
    } else {
        None
    };
    if let Some(import) = opts.import {
        let bytes = super::read(&import)?;
        let report = session
            .import_save(&bytes, clock)
            .map_err(|error| format!("Game Boy save: {error:?}"))?;
        warn_import(report);
    }
    run_frames(&mut session, count)?;
    if let Some(store) = store {
        store
            .flush(&mut session)
            .map_err(|error| error.to_string())?;
    }
    if let Some(export) = opts.export {
        let bytes = session
            .export_save(opts.epoch)
            .map_err(|error| format!("Game Boy save: {error:?}"))?
            .ok_or("cartridge has no battery save")?;
        top_runtime::atomic_replace(&export, &bytes).map_err(|error| error.to_string())?;
    }
    let cut = session.cut().edge;
    let state = session
        .state_hash()
        .map_err(|error| format!("Game Boy state: {error:?}"))?;
    if let Some(digests) = session.digests() {
        let (vid2, aud1) = (digests.vid2, digests.aud1);
        println!("gb cut={cut} state={state:016x} vid2={vid2:016x} aud1={aud1:016x}");
    } else {
        println!("gb cut={cut} state={state:016x}");
    }
    Ok(())
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut opts = Options::default();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(USAGE)?;
        match flag.to_str() {
            Some("--model") => {
                opts.model = Some(match value.to_str() {
                    Some("dmg") => GbProfile::DEFAULT_DMG,
                    Some("mgb") => GbProfile::Mgb,
                    Some("cgb") => GbProfile::DEFAULT_CGB,
                    Some("agb") => GbProfile::Agb,
                    _ => return Err(USAGE.into()),
                });
            }
            Some("--boot") => opts.boot = Some(value.into()),
            Some("--epoch") => {
                opts.epoch = Some(
                    value
                        .to_str()
                        .and_then(|text| text.parse().ok())
                        .ok_or(USAGE)?,
                );
            }
            Some("--save-profile") => opts.save_profile = Some(value.into()),
            Some("--import-sav") => opts.import = Some(value.into()),
            Some("--export-sav") => opts.export = Some(value.into()),
            _ => return Err(USAGE.into()),
        }
    }
    if opts.save_profile.is_some() && opts.import.is_some()
        || opts.boot.is_some() && opts.model.is_none()
        || opts.import.is_some() && opts.import == opts.export
    {
        return Err(USAGE.into());
    }
    Ok(opts)
}

fn boot_config(opts: &Options) -> Result<Option<GbConfig>, String> {
    let Some(profile) = opts.model else {
        return Ok(None);
    };
    let boot = if let Some(path) = &opts.boot {
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        BootSource::Official(bytes.into_boxed_slice())
    } else {
        BootSource::DeterministicHandover
    };
    Ok(Some(headless_config(profile, boot)))
}

fn warn_import(report: top_core::gb::DurableImport) {
    if let Some(warning) = report.warning {
        eprintln!("Game Boy RTC import: {warning:?}");
    }
    let sram = report.sram;
    if sram.missing_bytes != 0 || sram.surplus_bytes != 0 {
        eprintln!("Game Boy SRAM import: {sram:?}");
    }
}

fn run_frames(session: &mut top_session::GbSession, count: u64) -> Result<(), String> {
    let control = RunControl {
        video: false,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..count {
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut outputs) {
            return Err(format!("Game Boy stopped at {:?}", reason.cut));
        }
    }
    Ok(())
}
