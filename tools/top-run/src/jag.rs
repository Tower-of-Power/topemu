// SPDX-License-Identifier: MPL-2.0
//! Headless Jaguar and Jaguar CD runs through the desktop's session, with
//! scripted input, digests and optional pictures, sound and saves.

use std::{
    ffi::OsString,
    fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest as _, Sha256};
use top_core::{
    CdMedia, Exec, Inspect, Play, Rewind, Silent, System, TableKind,
    av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span},
    jag::{
        Board, Cartridge, CartridgeFormat, Console, Executable, Expansion, Firmware, Jag,
        JagMachine, JagOptions, JagStandard, MemoryTrack, Profile, SaveKind, Sideload,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CoreSession, ExecutionPhase, FrameOutputs,
    HostEvent, HostEventKind, JagDeviceCapture, JagVideoRequest, Probe, Rule, RuleAction,
    RuleSelector, RunControl, RunOutcome, SourceId, StateContext, StateError, StateSink,
    StateSource, StepUnit, VideoOut,
};
use top_session::{
    M68K, M68K_SPACE,
    jag::{DSP, DSP_SPACE, GPU, GPU_SPACE, JagSession},
};

use super::pce::{write_output, write_ppm, write_wav};

pub(super) const USAGE: &str = "top-run --jag FIELDS [--boot FILE] --wave FILE [--cart FILE | --headerless FILE] [--cd-bios FILE [--disc FILE]] [--memory-track FILE] [--model k|m|stub93|stub94|topemu] [--developer] [--pal]\n         [--pad FIELD:KEY+KEY]... [--shots DIR] [--every N] [--audio-out PATH.wav] [--saves DIR] [--reload FIELD] [--state-in FILE] [--state-out FILE] [--probe] [--video] [--turns [--play-fallback-stats | --blitter-fallback-stats]] [--peek 68000|gpu|dsp:ADDRESS:LENGTH]... [--list 68000|gpu|dsp:ADDRESS:ROWS]...\n         [--watch 68000|gpu|dsp:ADDRESS]... [--trace 68000|gpu|dsp[@PC]:STEPS] | [--exact]\n         --headerless takes a cartridge image without its first 8 KiB: a cartridge on topemu, an upload on a Stubulator\n         keys: up down left right a b c option pause 0-9 star hash; an empty list releases everything";

const KEYS: [(&str, u16); 9] = [
    ("b", 1),
    ("c", 1 << 1),
    ("option", 1 << 2),
    ("pause", 1 << 3),
    ("up", 1 << 4),
    ("down", 1 << 5),
    ("left", 1 << 6),
    ("right", 1 << 7),
    ("a", 1 << 8),
];
/// Keypad rows from the top, left column first.
const KEYPAD: [[&str; 3]; 4] = [
    ["1", "2", "3"],
    ["4", "5", "6"],
    ["7", "8", "9"],
    ["star", "0", "hash"],
];

#[derive(Clone, Copy)]
struct Input {
    field: u64,
    buttons: u16,
    rows: [u8; 4],
}

impl Input {
    fn parse(text: &str) -> Option<Self> {
        let (field, keys) = text.split_once(':')?;
        let mut input = Self {
            field: field.parse().ok()?,
            buttons: 0,
            rows: [0; 4],
        };
        for key in keys.split('+').filter(|key| !key.is_empty()) {
            if let Some((_, bit)) = KEYS.iter().find(|(name, _)| *name == key) {
                input.buttons |= bit;
            } else {
                let (row, column) = KEYPAD.iter().enumerate().find_map(|(row, names)| {
                    Some((row, names.iter().position(|name| *name == key)?))
                })?;
                input.rows[row] |= 1 << column;
            }
        }
        Some(input)
    }
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent command-line switches.
struct Options {
    fields: u64,
    boot: Option<PathBuf>,
    wave: Option<PathBuf>,
    cart: Option<PathBuf>,
    headerless: Option<PathBuf>,
    cd_bios: Option<PathBuf>,
    disc: Option<PathBuf>,
    memory_track: Option<PathBuf>,
    console: Option<Console>,
    developer: bool,
    pal: bool,
    inputs: Vec<Input>,
    shots: Option<PathBuf>,
    every: Option<u64>,
    audio: Option<PathBuf>,
    saves: Option<PathBuf>,
    reload: Option<u64>,
    state_in: Option<PathBuf>,
    state_out: Option<PathBuf>,
    probe: bool,
    video: bool,
    peeks: Vec<Range>,
    lists: Vec<Range>,
    watches: Vec<(SourceId, AddressSpace, u64)>,
    trace: Option<Trace>,
    exact: bool,
    turns: bool,
    #[cfg(feature = "jag-play-stats")]
    fallback_report: Option<FallbackReport>,
}

#[cfg(feature = "jag-play-stats")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum FallbackReport {
    Blitter,
    All,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut out = Self {
            fields: args
                .next()
                .and_then(|n| n.to_str()?.parse().ok())
                .ok_or(USAGE)?,
            ..Self::default()
        };
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or(USAGE)?;
            match flag {
                "--developer" => out.developer = true,
                "--pal" => out.pal = true,
                "--exact" => out.exact = true,
                "--turns" => out.turns = true,
                #[cfg(feature = "jag-play-stats")]
                "--blitter-fallback-stats" => out.fallback_report = Some(FallbackReport::Blitter),
                #[cfg(feature = "jag-play-stats")]
                "--play-fallback-stats" => out.fallback_report = Some(FallbackReport::All),
                #[cfg(not(feature = "jag-play-stats"))]
                "--play-fallback-stats" | "--blitter-fallback-stats" => {
                    return Err(format!("{flag} requires the jag-play-stats feature"));
                }
                "--probe" => out.probe = true,
                "--video" => out.video = true,
                _ => {
                    let value = args.next().ok_or(USAGE)?;
                    let number = || value.to_str()?.parse::<u64>().ok().filter(|&n| n > 0);
                    match flag {
                        "--boot" => out.boot = Some(value.into()),
                        "--wave" => out.wave = Some(value.into()),
                        "--cart" => out.cart = Some(value.into()),
                        "--headerless" => out.headerless = Some(value.into()),
                        "--cd-bios" => out.cd_bios = Some(value.into()),
                        "--disc" => out.disc = Some(value.into()),
                        "--memory-track" => out.memory_track = Some(value.into()),
                        "--shots" => out.shots = Some(value.into()),
                        "--audio-out" => out.audio = Some(value.into()),
                        "--state-in" => out.state_in = Some(value.into()),
                        "--state-out" => out.state_out = Some(value.into()),
                        "--peek" => {
                            out.peeks
                                .push(value.to_str().and_then(peek_range).ok_or(USAGE)?);
                        }
                        "--list" => {
                            out.lists
                                .push(value.to_str().and_then(peek_range).ok_or(USAGE)?);
                        }
                        "--watch" => out
                            .watches
                            .push(value.to_str().and_then(watch).ok_or(USAGE)?),
                        "--trace" => {
                            out.trace = Some(value.to_str().and_then(Trace::parse).ok_or(USAGE)?);
                        }
                        "--saves" => out.saves = Some(value.into()),
                        "--every" => out.every = Some(number().ok_or(USAGE)?),
                        "--reload" => out.reload = Some(number().ok_or(USAGE)?),
                        "--pad" => out
                            .inputs
                            .push(value.to_str().and_then(Input::parse).ok_or(USAGE)?),
                        "--model" => {
                            out.console = Some(match value.to_str() {
                                Some("k") => Console::SeriesK,
                                Some("m") => Console::ModelM,
                                Some("stub93") => Console::Stubulator93,
                                Some("stub94") => Console::Stubulator94,
                                Some("topemu") => Console::TopEmu,
                                _ => return Err(USAGE.into()),
                            });
                        }
                        _ => return Err(USAGE.into()),
                    }
                }
            }
        }
        if out.memory_track.is_some() && (out.cart.is_some() || out.cd_bios.is_none())
            || out.disc.is_some() && out.cd_bios.is_none()
            || out.headerless.is_some()
                && (out.cart.is_some() || out.cd_bios.is_some() || out.exact)
        {
            return Err(USAGE.into());
        }
        if out.exact && out.turns {
            return Err(
                "--turns selects the Play profile and cannot be combined with --exact".into(),
            );
        }
        if out.turns && (out.probe || out.video || !out.watches.is_empty() || out.trace.is_some()) {
            return Err("timing observation requires the Exact Jaguar profile".into());
        }
        #[cfg(feature = "jag-play-stats")]
        if out.fallback_report.is_some() && !out.turns {
            return Err("fallback statistics require --turns".into());
        }
        out.inputs.sort_by_key(|input| input.field);
        Ok(out)
    }

    fn firmware(&self) -> Result<Firmware, String> {
        let file = |path: &Option<PathBuf>| path.as_deref().map(read).transpose();
        let profile = Profile {
            region: if self.pal {
                JagStandard::Pal
            } else {
                JagStandard::Ntsc
            },
            board: if self.cd_bios.is_some() {
                Board::Cd
            } else {
                Board::default()
            },
        };
        let expansion = if self.developer {
            Expansion::Developer
        } else {
            Expansion::Retail
        };
        let firmware = Firmware::resolve(
            profile,
            self.console.unwrap_or(Console::SeriesK),
            expansion,
            file(&self.boot)?.as_deref(),
            file(&self.wave)?.as_deref(),
            file(&self.cd_bios)?.as_deref(),
        )
        .map_err(|error| format!("Jaguar firmware: {error:?}"))?;
        Ok(if self.memory_track.is_some() {
            firmware.with_memory_track(MemoryTrack::At29c010)
        } else {
            firmware
        })
    }

    fn executable(&self) -> Result<Option<Executable>, String> {
        self.headerless
            .as_deref()
            .map(|path| {
                Executable::headerless(&read(path)?)
                    .map_err(|error| format!("{}: {error}", path.display()))
            })
            .transpose()
    }

    fn cartridge(&self) -> Result<Option<Cartridge>, String> {
        if let Some(executable) = self.executable()? {
            return Ok(executable.cartridge());
        }
        self.cart
            .as_deref()
            .or(self.memory_track.as_deref())
            .map(|path| {
                Cartridge::parse(&read(path)?, CartridgeFormat::J64)
                    .map_err(|error| format!("{}: {error:?}", path.display()))
            })
            .transpose()
    }

    fn discs(&self) -> Result<Arc<[CdMedia]>, String> {
        let Some(path) = &self.disc else {
            return Ok(Arc::from([]));
        };
        let disc = top_content::stream_disc(
            path,
            &top_content::ImportOptions::new(),
            &top_content::StreamOptions::default(),
        )
        .map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Arc::from([disc.into_parts().0]))
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Everything the guest shows and plays, as one running digest each.
#[derive(Default)]
struct Digests {
    video: Sha256,
    audio: Sha256,
}

impl Digests {
    fn line(&self) -> String {
        let hex = |hash: &Sha256| format!("{:x}", hash.clone().finalize())[..32].to_owned();
        format!("video={} audio={}", hex(&self.video), hex(&self.audio))
    }
}

#[derive(Default)]
struct Sound {
    digest: Sha256,
    keep: bool,
    frames: Vec<[i16; 2]>,
    peak: u16,
}

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
        for frame in batch.frames {
            for sample in frame {
                self.digest.update(sample.to_le_bytes());
                self.peak = self.peak.max(sample.unsigned_abs());
            }
        }
        if self.keep {
            self.frames.extend_from_slice(batch.frames);
        }
    }
}

struct Effects;
impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

#[derive(Default)]
struct Bytes(Vec<u8>);
impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

const fn save_name(kind: SaveKind) -> &'static str {
    match kind {
        SaveKind::Cartridge => "cartridge-eeprom.bin",
        SaveKind::CdUnit => "cd-eeprom.bin",
        SaveKind::MemoryTrack => "memory-track.bin",
    }
}

fn boot(options: &Options) -> Result<JagSession, String> {
    let firmware = options.firmware()?;
    let label = ("Jaguar", &std::array::from_fn(|_| String::new()));
    let machine = JagOptions {
        execution: if options.turns {
            top_core::jag::ExecutionProfile::Play
        } else {
            top_core::jag::ExecutionProfile::Exact
        },
        ..JagOptions::default()
    };
    let upload = options
        .executable()?
        .filter(|_| options.console != Some(Console::TopEmu));
    if let Some(executable) = upload {
        let sideload =
            Sideload::qualified(&firmware, executable).map_err(|error| error.to_string())?;
        JagSession::boot_sideload(firmware, sideload, 0, NonZeroU64::MIN, label, machine)
    } else {
        JagSession::boot_with_options(
            firmware,
            options.cartridge()?,
            options.discs()?,
            0,
            NonZeroU64::MIN,
            label,
            machine,
        )
    }
    .map_err(|error| error.to_string())
}

pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let options = Options::parse(args)?;
    if options.exact {
        return compare(&options);
    }
    let mut session = boot(&options)?;
    if let Some(dir) = &options.saves {
        for kind in SaveKind::ALL {
            let path = dir.join(save_name(kind));
            if session.save_len(kind).is_some() && path.exists() {
                session
                    .initialize_save(kind, &read(&path)?)
                    .map_err(|error| format!("{}: {error:?}", path.display()))?;
            }
        }
    }
    if let Some(dir) = &options.shots {
        fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    if let Some(path) = &options.state_in {
        session
            .load_state(
                StateContext::File,
                StateSource::Bytes(&super::state_file(path)?),
            )
            .map_err(|error| format!("{}: {error:?}", path.display()))?;
    }
    if options.probe {
        session
            .set_jag_faults(true)
            .map_err(|error| format!("guest faults: {error:?}"))?;
        if options.cd_bios.is_some() {
            session
                .set_jag_device_capture(Some(JagDeviceCapture::Cd))
                .map_err(|error| format!("CD history: {error:?}"))?;
        }
    }
    if options.video {
        session
            .set_jag_video(true)
            .map_err(|error| format!("video record: {error:?}"))?;
    }
    for &(source, space, address) in &options.watches {
        session
            .set_rule(Rule {
                source,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(space),
                    addresses: address..=address,
                    kind: AccessKind::Write,
                    lanes: 0,
                    phase: AccessPhase::Post,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                },
            })
            .map_err(|error| format!("watch: {error:?}"))?;
    }
    #[cfg(feature = "jag-play-stats")]
    if options.fallback_report.is_some() {
        session.start_play_fallback_stats();
    }
    play(&options, &mut session)?;
    #[cfg(feature = "jag-play-stats")]
    if let Some(report) = options.fallback_report {
        print_fallback_stats(&session, report);
    }
    if let Some(trace) = options.trace {
        trace.run(&mut session)?;
    }
    if let Some(path) = &options.state_out {
        write_output(path, &state(&mut session)?)?;
    }
    if let Some(dir) = &options.saves {
        fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        for kind in SaveKind::ALL {
            if let Some(image) = session.save_offer(kind) {
                println!("save {} generation={}", save_name(kind), image.generation);
                write_output(&dir.join(save_name(kind)), image.bytes)?;
            }
        }
    }
    Ok(())
}

#[cfg(feature = "jag-play-stats")]
fn print_fallback_stats(session: &JagSession, report: FallbackReport) {
    let Some(stats) = session.play_fallback_stats() else {
        return;
    };
    let blitter = stats.blitter;
    for (cause, count) in [
        ("collision_stop", blitter.collision_stop),
        ("zero_outer_count", blitter.zero_outer_count),
        ("iteration_limit", blitter.iteration_limit),
        ("bus_target", blitter.bus_target),
    ] {
        println!(
            "blitter_fallback cause={cause} commands={} system_ticks={}",
            count.commands, count.system_ticks
        );
    }
    if report == FallbackReport::All {
        let op = stats.object_processor;
        let cpu = stats.cpu;
        for (cause, passes) in [
            ("bus_unavailable", op.bus_unavailable),
            ("no_hdb_budget", op.no_hdb_budget),
            ("bus_target", op.bus_target),
            ("hdb_budget", op.hdb_budget),
        ] {
            println!("op_fallback cause={cause} passes={passes}");
        }
        for (cpu, cause, edges) in [
            ("68000", "bus", cpu.m68k_bus),
            ("68000", "sideload", cpu.m68k_sideload),
            ("gpu", "pipeline", cpu.gpu_pipeline),
            ("dsp", "pipeline", cpu.dsp_pipeline),
            ("gpu", "edge", cpu.gpu_edge),
            ("dsp", "edge", cpu.dsp_edge),
        ] {
            println!("cpu_fallback cpu={cpu} cause={cause} system_edges={edges}");
        }
        let edges = stats.edges;
        for (cause, count) in [
            ("video", edges.video),
            ("peripheral", edges.peripheral),
            ("bus", edges.bus),
            ("actor", edges.actor),
        ] {
            println!("play_edge cause={cause} edges={count}");
        }
        let stops = stats.stops;
        for (cause, count) in [
            ("limit", stops.limit),
            ("code", stops.code),
            ("control", stops.control),
            ("local_device", stops.local_device),
            ("external", stops.external),
            ("interrupt", stops.interrupt),
        ] {
            println!("play_batch_stop cause={cause} batches={count}");
        }
    }
}

fn play(options: &Options, session: &mut JagSession) -> Result<(), String> {
    let mut inputs = options.inputs.iter().peekable();
    let mut video = Sha256::new();
    let mut sound = Sound {
        keep: options.audio.is_some(),
        ..Sound::default()
    };
    let started = std::time::Instant::now();
    let every = options.every.unwrap_or(options.fields);
    for field in 1..=options.fields {
        while let Some(input) = inputs.next_if(|input| input.field <= field) {
            for kind in [
                HostEventKind::Pad {
                    port: 0,
                    buttons: input.buttons,
                },
                HostEventKind::AtariKeypad {
                    port: 0,
                    rows: input.rows,
                },
            ] {
                session
                    .push_event(HostEvent { at: None, kind })
                    .map_err(|error| format!("input at field {field}: {error:?}"))?;
            }
        }
        let control = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let outcome = loop {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut sound,
                effects: &mut Effects,
            };
            let outcome = session.run_frame(control, &mut out);
            if let VideoOut::Software(frame) = out.video {
                video.update(frame.width.to_le_bytes());
                video.update(frame.height.to_le_bytes());
                video.update(frame.pixels);
                if (field % every == 0 || field == options.fields)
                    && let Some(dir) = &options.shots
                {
                    write_ppm(&dir.join(format!("{field:06}.ppm")), frame)?;
                }
            }
            match &outcome {
                RunOutcome::Stopped(stop) if !options.watches.is_empty() => {
                    for hit in &stop.stops {
                        println!("field={field} stop {hit:?}");
                    }
                }
                _ => break outcome,
            }
        };
        if outcome != RunOutcome::FrameDone {
            return Err(format!("stopped in field {field}: {outcome:?}"));
        }
        for diagnostic in session.take_guest_diagnostics() {
            println!("field={field} guest {diagnostic:?}");
        }
        if options.reload == Some(field) {
            reload(session)?;
            println!("field={field} state saved and reloaded");
        }
        if field % every == 0 || field == options.fields {
            let digests = Digests {
                video: video.clone(),
                audio: sound.digest.clone(),
            };
            println!(
                "field={field} cut={} peak={} {}",
                session.cut().edge,
                sound.peak,
                digests.line()
            );
            sound.peak = 0;
            if options.probe
                || options.video
                || !options.peeks.is_empty()
                || !options.lists.is_empty()
            {
                describe(session, options);
            }
        }
    }
    let speed = started.elapsed();
    eprintln!(
        "{} fields in {:.1} s ({:.1} fields/s)",
        options.fields,
        speed.as_secs_f64(),
        f64::from(u32::try_from(options.fields).unwrap_or(u32::MAX)) / speed.as_secs_f64()
    );
    if let Some(path) = &options.audio {
        write_wav(path, &sound.frames)?;
    }
    Ok(())
}

fn state(session: &mut JagSession) -> Result<Vec<u8>, String> {
    let mut bytes = Bytes::default();
    session
        .save_state(StateContext::File, &mut bytes)
        .map_err(|error| format!("save state: {error:?}"))?;
    Ok(bytes.0)
}

type Range = (SourceId, AddressSpace, u64, usize);

fn cpu(name: &str) -> Option<(SourceId, AddressSpace)> {
    Some(match name {
        "68000" => (M68K, M68K_SPACE),
        "gpu" => (GPU, GPU_SPACE),
        "dsp" => (DSP, DSP_SPACE),
        _ => return None,
    })
}

/// `CPU:ADDRESS:LENGTH`, with a hexadecimal address.
fn peek_range(text: &str) -> Option<Range> {
    let (range, len) = text.rsplit_once(':')?;
    let (source, space, address) = watch(range)?;
    Some((source, space, address, len.parse().ok()?))
}

/// `CPU:ADDRESS`, with a hexadecimal address.
fn watch(text: &str) -> Option<(SourceId, AddressSpace, u64)> {
    let (name, address) = text.split_once(':')?;
    let (source, space) = cpu(name)?;
    Some((source, space, u64::from_str_radix(address, 16).ok()?))
}

/// One processor followed instruction by instruction after the run.
#[derive(Clone, Copy)]
struct Trace {
    source: SourceId,
    from: Option<u32>,
    steps: u32,
}

impl Trace {
    fn parse(text: &str) -> Option<Self> {
        let (target, steps) = text.split_once(':')?;
        let (name, from) = target.split_once('@').unzip();
        Some(Self {
            source: cpu(name.unwrap_or(target))?.0,
            from: match from {
                Some(pc) => Some(u32::from_str_radix(pc, 16).ok()?),
                None => None,
            },
            steps: steps.parse().ok()?,
        })
    }

    /// Print each instruction with the registers it changed.
    fn run(self, session: &mut JagSession) -> Result<(), String> {
        let resume = |session: &mut JagSession| loop {
            let outcome = session.run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Sound::default(),
                    effects: &mut Effects,
                },
            );
            if outcome != RunOutcome::FrameDone {
                break;
            }
        };
        let failed = |error| format!("trace: {error:?}");
        if let Some(pc) = self.from {
            let rule = session
                .set_rule(Rule {
                    source: self.source,
                    selector: RuleSelector::Instruction { pc },
                })
                .map_err(failed)?;
            resume(session);
            session.clear_rule(rule).map_err(failed)?;
        }
        let mut before = session.registers(self.source).map_err(failed)?;
        for _ in 0..self.steps {
            let pc = session.location(self.source).map_err(failed)?.pc;
            let text = session
                .listing(self.source, pc, 1)
                .ok()
                .and_then(|rows| rows.first().map(|row| row.text.clone()))
                .unwrap_or_default();
            session
                .step(StepUnit::Instruction {
                    master: self.source,
                })
                .map_err(failed)?;
            resume(session);
            let after = session.registers(self.source).map_err(failed)?;
            let changed: Vec<_> = before
                .iter()
                .zip(&after)
                .filter(|(old, new)| old.value != new.value && new.name != "PC")
                .map(|(_, new)| format!("{}={:x}", new.name, new.value))
                .collect();
            println!(
                "{} {pc:06x} {text:<40} {}",
                session.cut().edge,
                changed.join(" ")
            );
            before = after;
        }
        Ok(())
    }
}

/// Print every processor's registers and the next instructions, the CD unit
/// and the requested memory.
fn describe(session: &JagSession, options: &Options) {
    for cpu in session.cpus() {
        let registers = session.registers(cpu.source).unwrap_or_default();
        let line: Vec<_> = registers
            .iter()
            .map(|register| format!("{}={:x}", register.name, register.value))
            .collect();
        println!("  {}: {}", cpu.name, line.join(" "));
        if let Ok(at) = session.location(cpu.source) {
            for row in session.listing(cpu.source, at.pc, 6).unwrap_or_default() {
                println!("    {:06x} {}", row.pc, row.text);
            }
        }
    }
    if options.video
        && let Ok(view) = session.jag_video_view(JagVideoRequest::default())
    {
        println!("  video {:x?}", view.registers);
        for line in &view.lines {
            println!(
                "  line vc={} olp={:x} {:x?}",
                line.vc, line.olp, line.objects
            );
        }
        for blit in &view.blits.blits {
            println!(
                "  blit vc={} reads={} writes={} {:x?}",
                blit.vc, blit.reads, blit.writes, blit.registers
            );
        }
    }
    if let Some(cd) = session.jag_cd_view() {
        println!("  {cd:?}");
    }
    for &(source, _, address, rows) in &options.lists {
        let start = u32::try_from(address).unwrap_or(u32::MAX);
        for row in session.listing(source, start, rows).unwrap_or_default() {
            println!("    {:06x} {}", row.pc, row.text);
        }
    }
    for &(_, space, address, len) in &options.peeks {
        let mut bytes = vec![0; len];
        match session.peek(space, address, &mut bytes) {
            Ok(()) => {
                for (row, chunk) in bytes.chunks(16).enumerate() {
                    let hex: Vec<_> = chunk.iter().map(|byte| format!("{byte:02x}")).collect();
                    println!("  {:06x} {}", address + 16 * row as u64, hex.join(" "));
                }
            }
            Err(error) => println!("  {address:06x} {error:?}"),
        }
    }
}

/// Save a File state, load it back and require the same bytes again.
fn reload(session: &mut JagSession) -> Result<(), String> {
    let saved = state(session)?;
    session
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .map_err(|error| format!("load state: {error:?}"))?;
    if state(session)? == saved {
        Ok(())
    } else {
        Err("the reloaded state differs from the saved one".into())
    }
}

/// The native spans and samples of one field, before presentation.
impl FrameSink for Digests {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.video.update(span.raster.to_le_bytes());
        self.video.update(span.start.to_le_bytes());
        self.video.update(span.period.to_le_bytes());
        for code in codes {
            self.video.update(code.0.to_le_bytes());
        }
    }
}

#[derive(Default)]
struct Pcm(Sha256);
impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.update(batch.first.to_le_bytes());
        for sample in batch.frames.iter().flatten() {
            self.0.update(sample.to_le_bytes());
        }
    }
}

struct Lane {
    system: System<Jag>,
    slot: top_core::Slot<JagMachine>,
    digests: Digests,
    pcm: Pcm,
}

impl Lane {
    fn new(options: &Options) -> Result<Self, String> {
        let system = System::jag_power_on_with_options(
            options.firmware()?,
            options.cartridge()?,
            options.discs()?,
            0,
            NonZeroU64::MIN,
            JagOptions::default(),
        )
        .map_err(|error| format!("{error:?}"))?;
        Ok(Self {
            slot: system.slot(),
            system,
            digests: Digests::default(),
            pcm: Pcm::default(),
        })
    }

    /// Run one field and describe everything it produced.
    fn field<X: Exec>(&mut self, exec: &mut X) -> Result<(String, u64), String>
    where
        X::Obs: Rewind,
    {
        let target = self.system.jag_field_candidate();
        let outcome = self.system.jag_run_until_av(
            exec,
            target,
            &mut self.slot,
            &mut self.digests,
            &mut self.pcm,
        );
        if !matches!(outcome, top_core::RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("the machine stopped before {}", target.edge));
        }
        self.digests.audio = self.pcm.0.clone();
        let (mut scratch, mut cache) = self.system.hash_tools();
        let state = self
            .system
            .state_hash(&mut scratch, &mut cache)
            .map_err(|error| format!("state hash: {error:?}"))?;
        Ok((self.digests.line(), state))
    }
}

/// Run Play and Exact side by side and stop at the first difference.
fn compare(options: &Options) -> Result<(), String> {
    let mut play = Lane::new(options)?;
    let mut exact = Lane::new(options)?;
    let mut trace = Inspect::trace(Silent, TableKind::Exact);
    let mut last = Default::default();
    for field in 1..=options.fields {
        last = play.field(&mut Play)?;
        let reference = exact.field(&mut trace)?;
        if last != reference {
            return Err(format!(
                "Play and Exact differ in field {field}: {last:?} against {reference:?}"
            ));
        }
    }
    println!(
        "play=exact fields={} state={:016x} {}",
        options.fields, last.1, last.0
    );
    Ok(())
}
