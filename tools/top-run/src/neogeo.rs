// SPDX-License-Identifier: MPL-2.0
//! Headless Neo Geo AES/MVS cartridge runner using `NeoGeoSession`
//! (F-NG-SESSION, #897).
//!
//! Loads a prepared image (`TOPNGPI\0`) through `top_runtime::content` and
//! stock firmware from `--bios-dir` (matched strictly by SHA-1), runs the
//! requested number of fields, and prints per-field digests plus the final
//! state hash.

use std::{ffi::OsString, path::PathBuf};

use top_content::firmware::neogeo::Row;
use top_content::neogeo::qualify::{FirmwarePool, board_of, core_firmware};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
    RunOutcome, StateContext, StateSink, StateSource, VideoOut,
};
use top_session::NeoGeoSession;

pub(super) const USAGE: &str = "top-run --neogeo PREPARED_IMAGE FIELDS --bios-dir DIR [--bios-sha1 SHA1] [--board mvs|aes] [--state-out PATH] [--state-in PATH]";

struct Options {
    image: PathBuf,
    fields: u64,
    bios_dir: PathBuf,
    bios_sha1: Option<String>,
    row: Row,
    state_out: Option<PathBuf>,
    state_in: Option<PathBuf>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let image = PathBuf::from(args.next().ok_or(USAGE)?);
        let fields = args
            .next()
            .and_then(|arg| arg.to_str()?.parse().ok())
            .ok_or(USAGE)?;
        let mut bios_dir = None;
        let mut bios_sha1 = None;
        let mut row = Row::MvsGame;
        let mut state_out = None;
        let mut state_in = None;
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--bios-dir") => {
                    bios_dir = Some(PathBuf::from(args.next().ok_or(USAGE)?));
                }
                Some("--bios-sha1") => {
                    bios_sha1 = Some(
                        args.next()
                            .ok_or(USAGE)?
                            .to_str()
                            .ok_or(USAGE)?
                            .to_ascii_lowercase(),
                    );
                }
                Some("--board") => match args.next().ok_or(USAGE)?.to_str() {
                    Some("mvs") => row = Row::MvsGame,
                    Some("aes") => row = Row::Aes,
                    _ => return Err(USAGE.into()),
                },
                Some("--state-out") => {
                    state_out = Some(PathBuf::from(args.next().ok_or(USAGE)?));
                }
                Some("--state-in") => {
                    state_in = Some(PathBuf::from(args.next().ok_or(USAGE)?));
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(Self {
            image,
            fields,
            bios_dir: bios_dir.ok_or(USAGE)?,
            bios_sha1,
            row,
            state_out,
            state_in,
        })
    }
}

struct SilentAudio;

impl AudioSink for SilentAudio {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct DropEffects;

impl EffectSink for DropEffects {
    fn stage(&mut self, _: Effect) {}
}

struct BytesSink(Vec<u8>);

impl StateSink for BytesSink {
    fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let opts = Options::parse(args)?;
    let board = board_of(opts.row);
    let pool = FirmwarePool::scan(&opts.bios_dir)
        .map_err(|err| format!("{}: {err}", opts.bios_dir.display()))?;
    let resolved = match &opts.bios_sha1 {
        Some(sha1) => pool.resolve_by_bios_sha1(opts.row, sha1)?,
        None => pool.resolve_default(opts.row)?,
    };
    let firmware = core_firmware(board, &resolved)?;
    let prepared = top_runtime::content::load_neogeo_prepared(&opts.image)
        .map_err(|err| format!("{}: {err}", opts.image.display()))?;
    let cartridge = prepared.to_core_cartridge(None);
    let mut session = NeoGeoSession::boot(board, firmware, Some(cartridge))
        .map_err(|err| format!("Neo Geo boot failed: {err:?}"))?;

    if let Some(path) = &opts.state_in {
        let bytes = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
        session
            .load_state(StateContext::File, StateSource::Bytes(&bytes))
            .map_err(|err| format!("load state failed: {err:?}"))?;
    }

    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut audio = SilentAudio;
    let mut effects = DropEffects;
    for field in 0..opts.fields {
        let outcome = {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut effects,
            };
            session.run_frame(ctl, &mut out)
        };
        if outcome != RunOutcome::FrameDone {
            return Err(format!("stopped on field {field}: {outcome:?}"));
        }
        if let Some(digests) = session.digests() {
            println!(
                "neogeo field={field} cut={} vid2={:016x} aud1={:016x}",
                session.cut().edge,
                digests.vid2,
                digests.aud1
            );
        }
    }

    if let Some(path) = &opts.state_out {
        let mut sink = BytesSink(Vec::new());
        session
            .save_state(StateContext::File, &mut sink)
            .map_err(|err| format!("save state failed: {err:?}"))?;
        std::fs::write(path, &sink.0).map_err(|err| format!("{}: {err}", path.display()))?;
    }

    let hash = session
        .state_hash()
        .map_err(|err| format!("state hash failed: {err:?}"))?;
    println!(
        "neogeo board={board:?} cut={} state={hash:016x}",
        session.cut().edge
    );
    Ok(())
}
