// SPDX-License-Identifier: MPL-2.0
//! Headless Sony `PlayStation` runs and field captures (U5), card import (P10).
//!
//! # Used in
//!
//! `top-run --psx` on the retail board selected by the firmware.
//!
//! # Overview
//!
//! Power on a normal session with two fresh, volatile cards. Compare runs by
//! their per-field VID2 and AUD1 digests and final machine hash. Optional files
//! show the session's picture and sound at the same cuts.
//!
//! # Register / port map
//!
//! No direct bus access. Ports 1 and 2 select the two digital pads. Each
//! `--pad` replaces the held levels of one pad before the numbered field.
//!
//! # Behaviour and quirks
//!
//! 1. The disc's licence selects a firmware region unless overridden. Without
//!    either, use North America. The selected image must pass the runtime's
//!    identity check. High confidence, launch contract \[1].
//! 2. A field ends where the GPU says it ends, even across a mode change.
//!    Save each sampled field at native row count with parity in the log.
//!    Stereo PCM runs continuously at 48 kHz after conversion from the SPU's
//!    44.1 kHz. High confidence, machine and session contracts \[2]\[3].
//! 3. An optional `PS-X EXE` enters at a caller-selected cut via the debugger
//!    \[4]. The caller allows time for firmware initialisation. No automatic
//!    kernel detection or firmware substitution. High confidence, X8 contract.
//! 4. Host choice: zero-based fields, P6 pictures from field zero at the
//!    requested interval, signed little-endian 16-bit stereo in `audio.s16le`.
//!    The last state row marks a successful run.
//! 5. `--import-card` runs separately, without starting a console. It writes
//!    one new unit in the chosen saves directory and prints its id (ADR-0070
//!    §2.6). Normal runs still use volatile cards.
//!
//! # Known unknowns
//!
//! U-4520 and U-4570 apply to the underlying video timing. The runner adds
//! no timing model.
//!
//! # References
//!
//! 1. `crates/top-runtime/src/launch/psx.rs:5-18,67-74,142-168,279-328`.
//! 2. `crates/top-machine-psx/src/lib.rs:76-86`, ADR-0053 section 2.
//! 3. `crates/top-session/src/psx/mod.rs:280-341,519-543` and
//!    `crates/top-session/src/psx/present.rs:104-161`.
//! 4. `crates/top-machine-psx/src/debug/executable.rs:8-46`.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};
use top_content::{
    DiscFamily, DiscIdentification, ImportOptions, StreamOptions, identify_disc,
    playstation_lead_in, stream_disc,
};
use top_core::CdToc;
use top_host_api::{
    CoreSession, DeviceInput, DevicePath, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind,
    PsxProbeExt, RunControl, RunOutcome, VideoOut, controls::ControlKind,
};
use top_runtime::{
    launch::psx::{
        ConsoleRegion, PsxStart, chosen_region, disc_region, import_card, resolve_firmware,
    },
    save_units::Choice,
};
use top_session::{PsxSession, psx::PAD_CONTROLS};

use super::{Audio, pce::write_ppm};

#[cfg(test)]
mod tests;

pub(super) const USAGE: &str = "top-run --psx (IMAGE | --empty) FIELDS (--bios FILE | --bios-dir DIR) [--region japan|usa|europe]
         [--exe FIELD FILE] [--pad FIELD:PORT:KEY+KEY]... [--capture NEW_DIR [--every N]]
         Fields start at 0. Ports are 1 and 2. An empty key list releases the pad.
         Capture writes PPM fields from 0 every N fields (default 1) and continuous 48 kHz stereo audio.s16le.
       top-run --psx --import-card FILE --saves DIR
         Import a whole card (raw, MEM, PSX or GME) as a new unit and print its id.";

enum Firmware {
    File(PathBuf),
    Folder(PathBuf),
}

struct Options {
    disc: Option<PathBuf>,
    fields: u64,
    firmware: Firmware,
    region: Option<ConsoleRegion>,
    executable: Option<(u64, PathBuf)>,
    pads: BTreeMap<(u64, u32), u32>,
    capture: Option<PathBuf>,
    every: NonZeroU64,
}

fn pad(text: &str) -> Option<((u64, u32), u32)> {
    let (field, rest) = text.split_once(':')?;
    let (port, keys) = rest.split_once(':')?;
    let port = match port {
        "1" => 0,
        "2" => 1,
        _ => return None,
    };
    let mut actions = 0;
    if !keys.is_empty() {
        for key in keys.split('+') {
            let control = PAD_CONTROLS.controls.iter().find(|c| c.key == key)?;
            let ControlKind::Action { bit, .. } = control.kind else {
                return None;
            };
            actions |= 1 << bit;
        }
    }
    Some(((field.parse().ok()?, port), actions))
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, &'static str> {
        let image = args.next().ok_or(USAGE)?;
        if image != "--empty" && image.as_encoded_bytes().starts_with(b"--") {
            return Err(USAGE);
        }
        let disc = (image != "--empty").then(|| PathBuf::from(image));
        let number = |arg: OsString| arg.to_str()?.parse::<u64>().ok();
        let fields = args
            .next()
            .and_then(number)
            .filter(|&n| n > 0)
            .ok_or(USAGE)?;
        let mut firmware = None;
        let mut region = None;
        let mut executable = None;
        let mut pads = BTreeMap::new();
        let mut capture = None;
        let mut every = None;
        while let Some(flag) = args.next() {
            let value = args.next().ok_or(USAGE)?;
            if value.as_encoded_bytes().starts_with(b"--") {
                return Err(USAGE);
            }
            match flag.to_str() {
                Some("--bios") if firmware.is_none() => {
                    firmware = Some(Firmware::File(value.into()));
                }
                Some("--bios-dir") if firmware.is_none() => {
                    firmware = Some(Firmware::Folder(value.into()));
                }
                Some("--region") if region.is_none() => {
                    region = Some(chosen_region(value.to_str()).ok_or(USAGE)?);
                }
                Some("--exe") if executable.is_none() => {
                    let field = number(value).filter(|&n| n < fields).ok_or(USAGE)?;
                    let path = args
                        .next()
                        .filter(|s| !s.as_encoded_bytes().starts_with(b"--"))
                        .ok_or(USAGE)?;
                    executable = Some((field, path.into()));
                }
                Some("--pad") => {
                    let (at, actions) = value.to_str().and_then(pad).ok_or(USAGE)?;
                    if at.0 >= fields || pads.insert(at, actions).is_some() {
                        return Err(
                            "Supply at most one pad state per port and field within the run.",
                        );
                    }
                }
                Some("--capture") if capture.is_none() => capture = Some(value.into()),
                Some("--every") if every.is_none() => {
                    every = Some(number(value).and_then(NonZeroU64::new).ok_or(USAGE)?);
                }
                _ => return Err(USAGE),
            }
        }
        if every.is_some() && capture.is_none() {
            return Err(USAGE);
        }
        Ok(Self {
            disc,
            fields,
            firmware: firmware.ok_or(USAGE)?,
            region,
            executable,
            pads,
            capture,
            every: every.unwrap_or(NonZeroU64::MIN),
        })
    }

    fn start(&self) -> Result<PsxStart, String> {
        let disc = self.disc.as_deref().map(open_disc).transpose()?;
        let region = self
            .region
            .or_else(|| disc.as_ref().and_then(disc_region))
            .unwrap_or(ConsoleRegion::NorthAmerica);
        let firmware = match &self.firmware {
            Firmware::File(path) => resolve_firmware(region, Some(path), Path::new("")),
            Firmware::Folder(dir) => resolve_firmware(region, None, dir),
        }
        .map_err(|error| error.to_string())?;
        Ok(PsxStart {
            firmware,
            discs: disc.into_iter().collect(),
            initial: 0,
            saves: None,
            cards: [Choice::Default; 2],
        })
    }

    fn before_field(
        &self,
        session: &mut PsxSession,
        index: u64,
        log: &mut impl Write,
    ) -> io::Result<()> {
        if let Some((_, path)) = self.executable.as_ref().filter(|(at, _)| *at == index) {
            // One header sector and at most one physical RAM. Keep one
            // extra byte so an oversized file cannot become a valid prefix.
            let mut image = Vec::new();
            File::open(path)?
                .take(0x20_0000 + 0x800 + 1)
                .read_to_end(&mut image)?;
            session.load_psx_executable(&image, "").map_err(|error| {
                io::Error::other(format!("PS-X EXE at field {index}: {error:?}"))
            })?;
            writeln!(
                log,
                "psx exe_field={index} exe_sha256={:x}",
                Sha256::digest(&image)
            )?;
        }
        for port in 0..2 {
            if let Some(&actions) = self.pads.get(&(index, port)) {
                let input = DeviceInput {
                    actions,
                    ..DeviceInput::default()
                };
                let path = DevicePath::port(port);
                session
                    .push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::Device { path, input },
                    })
                    .map_err(|error| {
                        io::Error::other(format!("Pad at field {index}: {error:?}"))
                    })?;
            }
        }
        Ok(())
    }
}

fn open_disc(path: &Path) -> Result<CdToc, String> {
    let disc = stream_disc(path, &ImportOptions::new(), &StreamOptions::default())
        .map_err(|error| error.to_string())?;
    let evidence = identify_disc(Some(&disc)).map_err(|error| error.to_string())?;
    match evidence.identification {
        DiscIdentification::Identified(family) if family != DiscFamily::PlayStation => {
            return Err(format!(
                "Expected a PlayStation disc, found {}.",
                family.label()
            ));
        }
        DiscIdentification::Ambiguous { candidates }
            if !candidates.contains(DiscFamily::PlayStation) =>
        {
            return Err("The disc signatures exclude PlayStation.".into());
        }
        // Explicit selection also allows audio CDs and unrecognised homebrew.
        _ => {}
    }
    let lead = playstation_lead_in(disc.toc()).map_err(|error| error.to_string())?;
    Ok(disc.into_parts().0.with_lead_in(lead))
}

struct Effects;

impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

struct Capture<'a> {
    dir: &'a Path,
    audio: BufWriter<File>,
}

impl<'a> Capture<'a> {
    fn create(dir: &'a Path) -> io::Result<Self> {
        fs::create_dir(dir).map_err(|error| {
            io::Error::new(error.kind(), format!("Capture {}: {error}", dir.display()))
        })?;
        let audio = BufWriter::new(File::create_new(dir.join("audio.s16le"))?);
        Ok(Self { dir, audio })
    }

    fn record(
        &mut self,
        picture: Option<u64>,
        frame: top_host_api::FrameRef<'_>,
        samples: &[[i16; 2]],
    ) -> io::Result<()> {
        if let Some(index) = picture {
            let path = self.dir.join(format!("field-{index:06}.ppm"));
            write_ppm(&path, frame).map_err(io::Error::other)?;
        }
        write_pcm(&mut self.audio, samples)
    }
}

fn write_pcm(out: &mut impl Write, samples: &[[i16; 2]]) -> io::Result<()> {
    for sample in samples.iter().flatten() {
        out.write_all(&sample.to_le_bytes())?;
    }
    Ok(())
}

fn run(session: &mut PsxSession, options: &Options, log: &mut impl Write) -> io::Result<()> {
    let mut capture = options
        .capture
        .as_deref()
        .map(Capture::create)
        .transpose()?;
    let mut audio = Audio::default();
    let mut next = 0;
    for index in 0..options.fields {
        options.before_field(session, index, log)?;
        audio.frames.clear();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut Effects,
        };
        let control = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut out) {
            return Err(io::Error::other(format!(
                "Stopped at field {index}: {reason:?}"
            )));
        }
        let incomplete = || io::Error::other(format!("Incomplete PlayStation field {index}"));
        let VideoOut::Software(frame) = out.video else {
            return Err(incomplete());
        };
        let info = *frame.field.ok_or_else(incomplete)?;
        let (width, height) = (frame.width, frame.height);
        if !info.complete || audio.frames.is_empty() || audio.first != next {
            return Err(incomplete());
        }
        if let Some(capture) = &mut capture {
            let picture = index.is_multiple_of(options.every.get()).then_some(index);
            capture.record(picture, frame, &audio.frames)?;
        }
        let digest = session.digests().ok_or_else(incomplete)?;
        let samples = audio.frames.len();
        writeln!(
            log,
            "psx field={index} start={} end={} parity={:?} size={width}x{height} first={next} samples={samples} vid2={:016x} aud1={:016x}",
            info.start.edge, info.end.edge, info.parity, digest.vid2, digest.aud1,
        )?;
        next += samples as u64;
    }
    if let Some(mut capture) = capture {
        capture.audio.flush()?;
    }
    let state = session
        .state_hash()
        .map_err(|error| io::Error::other(format!("PlayStation state: {error:?}")))?;
    writeln!(
        log,
        "psx fields={} cut={} state={state:016x}",
        options.fields,
        session.cut().edge
    )
}

fn launch(start: &PsxStart, options: &Options, log: &mut impl Write) -> io::Result<()> {
    let mut console = start.open()?;
    let hash = Sha256::digest(&start.firmware.bytes);
    write!(
        log,
        "psx ticks_per_second={} bios_sha256={hash:x} disc=",
        console.session.ticks_per_second()
    )?;
    if let Some(disc) = start.discs.first() {
        let fingerprint = disc
            .fingerprint()
            .ok_or_else(|| io::Error::other("Missing disc identity"))?;
        for byte in fingerprint {
            write!(log, "{byte:02x}")?;
        }
        writeln!(log)?;
    } else {
        writeln!(log, "empty")?;
    }
    run(&mut console.session, options, log)
}

pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let mut args = args.peekable();
    if args.next_if(|arg| arg == "--import-card").is_some() {
        let path = |arg: &OsString| !arg.as_encoded_bytes().starts_with(b"--") && !arg.is_empty();
        let source = args.next().filter(path).ok_or(USAGE)?;
        args.next_if(|arg| arg == "--saves").ok_or(USAGE)?;
        let saves = args.next().filter(path).ok_or(USAGE)?;
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        let id = import_card(Path::new(&saves), Path::new(&source))
            .map_err(|error| error.to_string())?;
        let id = u128::from_be_bytes(id);
        return writeln!(io::stdout().lock(), "psx card={id:032x}")
            .map_err(|error| error.to_string());
    }
    let options = Options::parse(args)?;
    launch(&options.start()?, &options, &mut io::stdout().lock()).map_err(|error| error.to_string())
}
