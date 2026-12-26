// SPDX-License-Identifier: MPL-2.0
//! NES / Famicom performance budget measurement for `top-bench` (ADR-0029 §10).
//!
//! Drives `top_core::System<Nes>` directly across the matched synthetic
//! scenes from ADR-0029 §10.1 (`nes-idle-nrom`,
//! `nes-scroll-sprites-midframe`, `nes-heavy-oam-dmc-dma`, `nes-mmc3-a12`, and
//! `nes-mmc3-a12-exp-audio`).
//!
//! All three required execution modes are measured from the same warmed-up
//! `Slot<NesMachine>` checkpoint:
//! 1. `nes-play` — `Play` (debugger off) capturing full-raster `NESV` v1 video
//!    through `FieldWriter` + `nesv_digest` while the core runs the exact Ricoh
//!    DAC and 48 kHz resampler on every APU edge.
//! 2. `nes-inspect-trace` — `Inspect` trace-only (`stopping = false`) using one
//!    non-generic `NesBenchObserver`.
//! 3. `nes-inspect-armed-miss` — `Inspect` armed-miss (`stopping = true`) using
//!    the same `NesBenchObserver` with an unreachable PC breakpoint and write
//!    watchpoint so `System<Nes>` compiles at most one observed scheduler
//!    instantiation (ADR-0029 §8, `CONTRIBUTING.md`).
//!
//! A separate deterministic replay from the identical warmed-up slot drives
//! `nes_run_until_audio` across the exact measured frame cuts to verify
//! canonical 48 kHz `AUD1` PCM output and bit-identical final state hash.

mod fixture;

use super::{Options, Report, Row, save_and_compare};
use std::{collections::BTreeMap, env, fmt, hint::black_box, num::NonZeroU64};
use top_core::nes::prelude::*;
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Reservation, Rewind, RuleMatch,
    RunOutcome, System, TableKind, Time,
    av::{
        Aperture, AudioSink, FieldInfo, FieldWriter, Parity, PcmBatch, PixelCode,
        SourceId as AvSourceId, SourceLine, SourceSpan, audio_digest,
    },
    nes::{Nes, NesConfig, NesConsoleProfile, NesFrameWorkspace, PpuRevision, nesv_digest},
};
use top_runtime::performance::{self, Stage};

// Exact NTSC half-master clock ratio and frame bounds (ADR-0029 §2.2).
const NTSC_HZ_NUM: u64 = 472_500_000;
const NTSC_HZ_DEN: u64 = 11;
const NTSC_FULL_FRAME_TICKS: u64 = 714_736;
const FRAME_HORIZON_SLACK: u64 = 1_000;
const ACTIVE_WIDTH: u32 = 256;
const AUDIO_SAMPLE_RATE: u32 = 48_000;

// Arena capacities for one full-raster NTSC field (341 × 262 dots).
const VIDEO_ARENA_LINES: usize = 320;
const VIDEO_ARENA_SPANS: usize = 640;
const VIDEO_ARENA_CODES: usize = 341 * 320;

// ADR-0029 §10.1 ratio ceilings relative to `Play` retired host instructions/emu-s.
const TRACE_RATIO_CEILING: f64 = 2.5;
const ARMED_MISS_RATIO_CEILING: f64 = 2.2;

// Unreachable addresses in NROM without PRG-RAM used for armed-miss probes.
const ARMED_MISS_PC: u32 = 0x7fff;
const ARMED_MISS_WRITE_ADDR: u32 = 0x5fff;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scenario {
    IdleNrom,
    ScrollSpritesMidframe,
    HeavyOamDmcDma,
    Mmc3A12,
    Mmc3A12ExpAudio,
}

impl Scenario {
    #[must_use]
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "nes-idle-nrom" => Some(Self::IdleNrom),
            "nes-scroll-sprites-midframe" => Some(Self::ScrollSpritesMidframe),
            "nes-heavy-oam-dmc-dma" => Some(Self::HeavyOamDmcDma),
            "nes-mmc3-a12" => Some(Self::Mmc3A12),
            "nes-mmc3-a12-exp-audio" => Some(Self::Mmc3A12ExpAudio),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::IdleNrom => "nes-idle-nrom",
            Self::ScrollSpritesMidframe => "nes-scroll-sprites-midframe",
            Self::HeavyOamDmcDma => "nes-heavy-oam-dmc-dma",
            Self::Mmc3A12 => "nes-mmc3-a12",
            Self::Mmc3A12ExpAudio => "nes-mmc3-a12-exp-audio",
        }
    }

    const fn target_realtime(self) -> f64 {
        match self {
            Self::IdleNrom => 20.0,
            Self::ScrollSpritesMidframe | Self::HeavyOamDmcDma => 15.0,
            Self::Mmc3A12 | Self::Mmc3A12ExpAudio => 12.0,
        }
    }

    const fn fixture_scene(self) -> fixture::Scene {
        match self {
            Self::IdleNrom => fixture::Scene::IdleNrom,
            Self::ScrollSpritesMidframe => fixture::Scene::ScrollSpritesMidframe,
            Self::HeavyOamDmcDma => fixture::Scene::HeavyOamDmcDma,
            Self::Mmc3A12 => fixture::Scene::Mmc3A12,
            Self::Mmc3A12ExpAudio => fixture::Scene::Mmc3A12ExpAudio,
        }
    }

    const fn console_config(self) -> NesConfig {
        match self {
            Self::Mmc3A12ExpAudio => NesConfig::new(NesConsoleProfile::FamicomRf),
            Self::IdleNrom | Self::ScrollSpritesMidframe | Self::HeavyOamDmcDma | Self::Mmc3A12 => {
                NesConfig::ntsc()
            }
        }
    }
}

#[derive(Debug)]
pub(super) enum Error {
    Bench(String),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bench(message) => out.write_str(message),
        }
    }
}

/// Reusable `FieldWriter` backing buffers for canonical `NESV` v1 capture.
struct VideoArenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl VideoArenas {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); VIDEO_ARENA_LINES],
            spans: vec![SourceSpan::default(); VIDEO_ARENA_SPANS],
            codes: vec![PixelCode(0); VIDEO_ARENA_CODES],
        }
    }
}

/// Canonical 48 kHz stereo PCM collector for `AUD1` digest verification.
#[derive(Default)]
struct PcmCollector {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
    rate_mismatch: bool,
}

impl PcmCollector {
    fn clear(&mut self) {
        self.first = None;
        self.frames.clear();
        self.rate_mismatch = false;
    }
}

impl AudioSink for PcmCollector {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if batch.rate != AUDIO_SAMPLE_RATE {
            self.rate_mismatch = true;
        }
        if self.first.is_none() && !batch.frames.is_empty() {
            self.first = Some(batch.first);
        }
        self.frames.extend_from_slice(batch.frames);
    }
}

/// Single non-generic observer driving both `Inspect` trace-only and `Inspect`
/// armed-miss measurements so `System<Nes>` emits only one observed scheduler
/// instantiation.
#[derive(Clone)]
struct NesBenchObserver {
    armed_pc: Option<u32>,
    armed_write_addr: Option<u32>,
    cycles: u64,
    instructions: u64,
    probes: u64,
}

impl NesBenchObserver {
    const fn trace_only() -> Self {
        Self {
            armed_pc: None,
            armed_write_addr: None,
            cycles: 0,
            instructions: 0,
            probes: 0,
        }
    }

    const fn armed_miss() -> Self {
        Self {
            armed_pc: Some(ARMED_MISS_PC),
            armed_write_addr: Some(ARMED_MISS_WRITE_ADDR),
            cycles: 0,
            instructions: 0,
            probes: 0,
        }
    }
}

impl Rewind for NesBenchObserver {
    type Mark = (u64, u64, u64);

    fn mark(&mut self) -> Self::Mark {
        (self.cycles, self.instructions, self.probes)
    }

    fn rewind(&mut self, &(cycles, instructions, probes): &Self::Mark) {
        self.cycles = cycles;
        self.instructions = instructions;
        self.probes = probes;
    }
}

impl Observer for NesBenchObserver {
    type Reason = Vec<RuleMatch<&'static str>>;
    const ENABLED: bool = true;

    fn event(&mut self, _master: u8, _event: &Event) {
        self.cycles = self.cycles.wrapping_add(1);
    }

    fn apply(&mut self, _resource: u16, _event: &Apply) {}

    fn reserve(&mut self, _resource: u16, _reservation: &Reservation) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.probes = self.probes.wrapping_add(1);
        match *event {
            ProbeEvent::Insn { pc, .. } => {
                self.instructions = self.instructions.wrapping_add(1);
                if !resumed && self.armed_pc == Some(pc) {
                    return Flow::Stop(vec![RuleMatch {
                        rule_id: 1,
                        reason: "pc-breakpoint",
                    }]);
                }
            }
            ProbeEvent::Before { addr, kind, .. }
                if kind.is_write() && !resumed && self.armed_write_addr == Some(addr) =>
            {
                return Flow::Stop(vec![RuleMatch {
                    rule_id: 2,
                    reason: "write-watchpoint",
                }]);
            }
            _ => {}
        }
        Flow::Continue
    }
}

struct ModeSample {
    host_instructions: Option<u64>,
    ips: Option<u64>,
    wall_secs: f64,
    ms_per_field: f64,
    work: u64,
}

struct PlaySummary {
    sample: ModeSample,
    frame_cuts: Vec<Time>,
    nesv_fold: u64,
    end_cut: Time,
    state_hash: u64,
}

struct AudioSummary {
    aud1_fold: u64,
    pcm_frames: u64,
    non_silent: bool,
}

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    format!("{:x}", Sha1::digest(bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn normalize_ips(host_instructions: u64, ticks: u64) -> Option<u64> {
    if ticks == 0 {
        return None;
    }
    let num = u128::from(host_instructions).checked_mul(u128::from(NTSC_HZ_NUM))?;
    let den = u128::from(ticks).checked_mul(u128::from(NTSC_HZ_DEN))?;
    u64::try_from(num / den).ok()
}

#[allow(
    clippy::cast_precision_loss,
    reason = "report throughput arithmetic converts u64 ticks to f64"
)]
fn emulated_seconds(ticks: u64) -> f64 {
    (ticks as f64 * NTSC_HZ_DEN as f64) / NTSC_HZ_NUM as f64
}

#[allow(
    clippy::cast_precision_loss,
    reason = "report ratio arithmetic converts u64 rates to f64"
)]
fn ratio(numerator: u64, denominator: u64) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

fn state_hash(sys: &mut System<Nes>) -> Result<u64, Error> {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache)
        .map_err(|err| Error::Bench(format!("NES state hash: {err:?}")))
}

fn run_one_video_frame(
    sys: &mut System<Nes>,
    frame_index: u64,
    ws: &mut NesFrameWorkspace<'_>,
    arenas: &mut VideoArenas,
) -> Result<(Time, u64), Error> {
    let start = sys.cut();
    let horizon = Time::nes(start.edge + NTSC_FULL_FRAME_TICKS + FRAME_HORIZON_SLACK);
    let mut writer = FieldWriter::new(&mut arenas.lines, &mut arenas.spans, &mut arenas.codes);
    let run = sys.nes_run_frame_video(&mut Play, horizon, ws, &mut writer);
    if !run.frame_cut {
        return Err(Error::Bench(
            "NES Play frame did not reach VBlank frame cut".into(),
        ));
    }
    let end = match run.outcome {
        RunOutcome::Reached(cut) => cut,
        other => {
            return Err(Error::Bench(format!(
                "unexpected NES Play frame outcome: {other:?}"
            )));
        }
    };
    let meta = sys.nes_video_metadata();
    let rev = PpuRevision::from_timing(meta.timing);
    let parity = if (sys.raster_position().frame & 1) == 0 {
        Parity::Even
    } else {
        Parity::Odd
    };
    let info = FieldInfo {
        index: frame_index,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: rev.video_standard(),
        start: start.edge,
        end: end.edge,
        parity,
        aligned: true,
        start_cut: None,
    };
    let field = writer.finish_source(info, AvSourceId::NesPpu, start.edge);
    let digest = nesv_digest(&field, meta)
        .ok_or_else(|| Error::Bench("failed to encode canonical NESV v1 digest".into()))?;
    black_box(digest);
    Ok((end, digest))
}

fn measure_play(
    sys: &mut System<Nes>,
    opts: &Options,
    arenas: &mut VideoArenas,
) -> Result<PlaySummary, Error> {
    let start_edge = sys.cut().edge;
    let start_m2 = sys.m2_cycle();
    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let mut frame_cuts = Vec::with_capacity(usize::try_from(opts.fields).unwrap_or(0));
    let mut nesv_fold = 0_u64;

    let (result, measurement) = performance::measure(
        !opts.wall_only,
        Stage::Presentation,
        |_| -> Result<(), Error> {
            for idx in 0..u64::from(opts.fields) {
                let (cut, digest) = run_one_video_frame(sys, idx, &mut ws, arenas)?;
                frame_cuts.push(cut);
                nesv_fold = nesv_fold.rotate_left(7) ^ digest;
            }
            Ok(())
        },
    );
    result?;

    let end_cut = sys.cut();
    let ticks = end_cut.edge - start_edge;
    let wall_secs = measurement.wall[Stage::Presentation as usize].as_secs_f64();
    let host_instructions = measurement
        .instructions
        .map(|counts| counts[Stage::Presentation as usize]);
    let ips = host_instructions.and_then(|count| normalize_ips(count, ticks));
    let ms_per_field = wall_secs * 1000.0 / f64::from(opts.fields);

    Ok(PlaySummary {
        sample: ModeSample {
            host_instructions,
            ips,
            wall_secs,
            ms_per_field,
            work: sys.m2_cycle().wrapping_sub(start_m2),
        },
        frame_cuts,
        nesv_fold,
        end_cut,
        state_hash: state_hash(sys)?,
    })
}

fn verify_audio_replay(
    sys: &mut System<Nes>,
    frame_cuts: &[Time],
    expected_end: Time,
    expected_hash: u64,
) -> Result<AudioSummary, Error> {
    let mut pcm = PcmCollector::default();
    let mut aud1_fold = 0_u64;
    let mut pcm_frames = 0_u64;
    let mut non_silent = false;

    for &cut in frame_cuts {
        pcm.clear();
        let outcome = sys.nes_run_until_audio(&mut Play, cut, &mut pcm);
        if outcome != RunOutcome::Reached(cut) {
            return Err(Error::Bench(format!(
                "NES AUD1 replay stopped unexpectedly: {outcome:?}"
            )));
        }
        if pcm.rate_mismatch || pcm.frames.is_empty() {
            return Err(Error::Bench(
                "NES AUD1 replay produced missing or non-48 kHz PCM".into(),
            ));
        }
        let first = pcm.first.unwrap_or(0);
        let digest = audio_digest(first, &pcm.frames)
            .ok_or_else(|| Error::Bench("failed to encode canonical AUD1 digest".into()))?;
        black_box(digest);
        aud1_fold = aud1_fold.rotate_left(7) ^ digest;
        pcm_frames = pcm_frames.saturating_add(u64::try_from(pcm.frames.len()).unwrap_or(0));
        non_silent |= pcm.frames.iter().any(|&[l, r]| l != 0 || r != 0);
    }

    if sys.cut() != expected_end || state_hash(sys)? != expected_hash {
        return Err(Error::Bench(
            "NES AUD1 replay diverged from plain Play".into(),
        ));
    }

    Ok(AudioSummary {
        aud1_fold,
        pcm_frames,
        non_silent,
    })
}

fn measure_inspect_trace(
    sys: &mut System<Nes>,
    opts: &Options,
    frame_cuts: &[Time],
    expected_end: Time,
    expected_hash: u64,
) -> Result<ModeSample, Error> {
    let start_edge = sys.cut().edge;
    let mut exec = Inspect::trace(NesBenchObserver::trace_only(), TableKind::Exact);
    let mut recovery = sys.slot();

    let (result, measurement) = performance::measure(
        !opts.wall_only,
        Stage::Presentation,
        |_| -> Result<(), Error> {
            for &cut in frame_cuts {
                let outcome = sys.run_until(&mut exec, cut, &mut recovery);
                if outcome != RunOutcome::Reached(cut) {
                    return Err(Error::Bench(format!(
                        "NES Inspect trace-only stopped unexpectedly: {outcome:?}"
                    )));
                }
            }
            Ok(())
        },
    );
    result?;

    if sys.cut() != expected_end || state_hash(sys)? != expected_hash {
        return Err(Error::Bench(
            "NES Inspect trace-only diverged from plain Play".into(),
        ));
    }
    let ticks = sys.cut().edge - start_edge;
    let wall_secs = measurement.wall[Stage::Presentation as usize].as_secs_f64();
    let host_instructions = measurement
        .instructions
        .map(|counts| counts[Stage::Presentation as usize]);
    let ips = host_instructions.and_then(|count| normalize_ips(count, ticks));
    let ms_per_field = wall_secs * 1000.0 / f64::from(opts.fields);

    Ok(ModeSample {
        host_instructions,
        ips,
        wall_secs,
        ms_per_field,
        work: exec.obs.instructions,
    })
}

fn measure_inspect_armed_miss(
    sys: &mut System<Nes>,
    opts: &Options,
    expected_end: Time,
    expected_hash: u64,
) -> Result<ModeSample, Error> {
    let start_edge = sys.cut().edge;
    let mut exec = Inspect::trace(NesBenchObserver::armed_miss(), TableKind::Exact);
    exec.stopping = true;
    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };

    let (result, measurement) = performance::measure(
        !opts.wall_only,
        Stage::Presentation,
        |_| -> Result<(), Error> {
            for _ in 0..opts.fields {
                let horizon =
                    Time::nes(sys.cut().edge + NTSC_FULL_FRAME_TICKS + FRAME_HORIZON_SLACK);
                let run = sys.nes_run_frame_stoppable(&mut exec, horizon, &mut ws, None, None);
                if !run.frame_cut || !matches!(run.outcome, RunOutcome::Reached(_)) {
                    return Err(Error::Bench(format!(
                        "NES Inspect armed-miss stopped unexpectedly: {run:?}"
                    )));
                }
            }
            Ok(())
        },
    );
    result?;

    if sys.cut() != expected_end || state_hash(sys)? != expected_hash {
        return Err(Error::Bench(
            "NES Inspect armed-miss diverged from plain Play".into(),
        ));
    }
    let ticks = sys.cut().edge - start_edge;
    let wall_secs = measurement.wall[Stage::Presentation as usize].as_secs_f64();
    let host_instructions = measurement
        .instructions
        .map(|counts| counts[Stage::Presentation as usize]);
    let ips = host_instructions.and_then(|count| normalize_ips(count, ticks));
    let ms_per_field = wall_secs * 1000.0 / f64::from(opts.fields);

    Ok(ModeSample {
        host_instructions,
        ips,
        wall_secs,
        ms_per_field,
        work: exec.obs.instructions,
    })
}

fn format_ips(ips: Option<u64>) -> String {
    ips.map_or_else(|| "unavailable".into(), |value| value.to_string())
}

fn format_ratio(value: Option<f64>, limit: f64) -> String {
    value.map_or_else(
        || format!("n/a (budget <= {limit:.1}x)"),
        |r| {
            let status = if r <= limit { "PASS" } else { "FAIL" };
            format!("{r:.3}x (budget <= {limit:.1}x, {status})")
        },
    )
}

struct RunSummary<'a> {
    scenario: Scenario,
    opts: &'a Options,
    sha256: &'a str,
    ticks: u64,
    play: &'a PlaySummary,
    audio: &'a AudioSummary,
    trace: &'a ModeSample,
    armed: &'a ModeSample,
}

fn print_summary(summary: &RunSummary<'_>) {
    let emu_secs = emulated_seconds(summary.ticks);
    let throughput = if summary.play.sample.wall_secs > 0.0 {
        emu_secs / summary.play.sample.wall_secs
    } else {
        0.0
    };
    let target_x = summary.scenario.target_realtime();
    let play_status = if throughput >= target_x {
        "PASS"
    } else {
        "FAIL"
    };
    let trace_ratio = summary
        .trace
        .ips
        .zip(summary.play.sample.ips)
        .and_then(|(t, p)| ratio(t, p));
    let armed_ratio = summary
        .armed
        .ips
        .zip(summary.play.sample.ips)
        .and_then(|(a, p)| ratio(a, p));

    println!(
        "NES {} · {} fields after {} warm-up · {} ticks ({emu_secs:.4} emu s) · SHA-256 {}",
        summary.scenario.name(),
        summary.opts.fields,
        summary.opts.warmup,
        summary.ticks,
        summary.sha256
    );
    println!(
        "  {:<24} {:>18} {:>10}  detail",
        "Mode", "host instr/emu s", "ms/field"
    );
    println!(
        "  {:<24} {:>18} {:>10.3}  {throughput:.2}x real time (target >= {target_x:.0}x, {play_status}) · {} M2 cyc",
        "nes-play",
        format_ips(summary.play.sample.ips),
        summary.play.sample.ms_per_field,
        summary.play.sample.work
    );
    println!(
        "  {:<24} {:>18} {:>10.3}  {} · {} insns",
        "nes-inspect-trace",
        format_ips(summary.trace.ips),
        summary.trace.ms_per_field,
        format_ratio(trace_ratio, TRACE_RATIO_CEILING),
        summary.trace.work
    );
    println!(
        "  {:<24} {:>18} {:>10.3}  {} · {} insns",
        "nes-inspect-armed-miss",
        format_ips(summary.armed.ips),
        summary.armed.ms_per_field,
        format_ratio(armed_ratio, ARMED_MISS_RATIO_CEILING),
        summary.armed.work
    );
    println!(
        "  Evidence: NESV v1 {:016x} · AUD1 {:016x} ({} 48 kHz frames, non-silent={}) · state {:016x}",
        summary.play.nesv_fold,
        summary.audio.aud1_fold,
        summary.audio.pcm_frames,
        summary.audio.non_silent,
        summary.play.state_hash
    );
}

fn mode_row(sample: &ModeSample) -> Row {
    Row {
        instructions_per_second: sample.ips,
        host_instructions: sample.host_instructions,
        work: sample.work,
        milliseconds_per_field: sample.ms_per_field,
        budget: None,
    }
}

pub(super) fn run(scenario: Scenario, opts: &Options, cpu: Option<usize>) -> Result<(), Error> {
    let scene = scenario.fixture_scene();
    let rom = fixture::cartridge(scene);
    let sha1 = sha1_hex(&rom);
    let sha256 = sha256_hex(&rom);

    let mut sys =
        System::<Nes>::nes_power_on_ines(scenario.console_config(), &rom, NonZeroU64::MIN)
            .map_err(|err| Error::Bench(format!("NES power-on: {err}")))?;
    let mut arenas = VideoArenas::new();
    {
        let mut rec = sys.slot();
        let mut eq = sys.slot();
        let mut ws = NesFrameWorkspace {
            recovery: &mut rec,
            equality: &mut eq,
        };
        for idx in 0..u64::from(opts.warmup) {
            let _ = run_one_video_frame(&mut sys, idx, &mut ws, &mut arenas)?;
        }
    }
    if opts.warmup >= fixture::MIN_WARMUP_FRAMES
        && sys.peek_cpu(fixture::READY_MARKER_ADDR) != fixture::READY_MARKER_VALUE
    {
        return Err(Error::Bench(format!(
            "NES fixture {} did not finish initialization during {} warm-up fields",
            scenario.name(),
            opts.warmup
        )));
    }

    let mut checkpoint = sys.slot();
    sys.save(&mut checkpoint)
        .map_err(|err| Error::Bench(format!("NES save warmup slot: {err:?}")))?;
    let start_edge = sys.cut().edge;

    let play = measure_play(&mut sys, opts, &mut arenas)?;

    sys.load(&mut checkpoint)
        .map_err(|err| Error::Bench(format!("NES restore slot for AUD1: {err:?}")))?;
    let audio = verify_audio_replay(&mut sys, &play.frame_cuts, play.end_cut, play.state_hash)?;

    sys.load(&mut checkpoint)
        .map_err(|err| Error::Bench(format!("NES restore slot for Inspect trace: {err:?}")))?;
    let trace = measure_inspect_trace(
        &mut sys,
        opts,
        &play.frame_cuts,
        play.end_cut,
        play.state_hash,
    )?;

    sys.load(&mut checkpoint)
        .map_err(|err| Error::Bench(format!("NES restore slot for Inspect armed-miss: {err:?}")))?;
    let armed = measure_inspect_armed_miss(&mut sys, opts, play.end_cut, play.state_hash)?;

    let ticks = play.end_cut.edge - start_edge;
    print_summary(&RunSummary {
        scenario,
        opts,
        sha256: &sha256,
        ticks,
        play: &play,
        audio: &audio,
        trace: &trace,
        armed: &armed,
    });

    let report = Report {
        version: 1,
        target: format!("{}-{}", env::consts::ARCH, env::consts::OS),
        cpu,
        sha1,
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz: NTSC_HZ_NUM / NTSC_HZ_DEN,
        width: ACTIVE_WIDTH,
        vdp_columns: 0,
        state: play.state_hash,
        plain_instructions_per_second: play.sample.ips,
        plain_ms_per_field: play.sample.ms_per_field,
        profiled_ms_per_field: Some(trace.ms_per_field),
        stages: BTreeMap::from([
            ("nes-play".into(), mode_row(&play.sample)),
            ("nes-inspect-trace".into(), mode_row(&trace)),
            ("nes-inspect-armed-miss".into(), mode_row(&armed)),
        ]),
    };
    save_and_compare(&report, opts).map_err(Error::Bench)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_opts(workload: &str, warmup: u32, fields: u32) -> Options {
        Options {
            workload: workload.into(),
            warmup,
            fields,
            json: None,
            baseline: None,
            threshold: 3.0,
            wall_only: true,
            exhaustive: false,
            snes_export: None,
            snes_hold: false,
            early_starts: false,
            family: None,
            firmware: None,
        }
    }

    #[test]
    fn scenario_parsing_covers_all_five_scenes() {
        assert_eq!(Scenario::parse("nes-idle-nrom"), Some(Scenario::IdleNrom));
        assert_eq!(
            Scenario::parse("nes-scroll-sprites-midframe"),
            Some(Scenario::ScrollSpritesMidframe)
        );
        assert_eq!(
            Scenario::parse("nes-heavy-oam-dmc-dma"),
            Some(Scenario::HeavyOamDmcDma)
        );
        assert_eq!(Scenario::parse("nes-mmc3-a12"), Some(Scenario::Mmc3A12));
        assert_eq!(
            Scenario::parse("nes-mmc3-a12-exp-audio"),
            Some(Scenario::Mmc3A12ExpAudio)
        );
        assert_eq!(Scenario::parse("nes-unknown"), None);
    }

    #[test]
    fn all_nes_scenes_match_across_play_audio_trace_and_armed_miss() {
        for scenario in [
            Scenario::IdleNrom,
            Scenario::ScrollSpritesMidframe,
            Scenario::HeavyOamDmcDma,
            Scenario::Mmc3A12,
            Scenario::Mmc3A12ExpAudio,
        ] {
            let scene = scenario.fixture_scene();
            let rom = fixture::cartridge(scene);
            let mut sys =
                System::<Nes>::nes_power_on_ines(scenario.console_config(), &rom, NonZeroU64::MIN)
                    .expect("NES fixture boots");
            let mut arenas = VideoArenas::new();
            {
                let mut rec = sys.slot();
                let mut eq = sys.slot();
                let mut ws = NesFrameWorkspace {
                    recovery: &mut rec,
                    equality: &mut eq,
                };
                for idx in 0..u64::from(fixture::MIN_WARMUP_FRAMES) {
                    let _ = run_one_video_frame(&mut sys, idx, &mut ws, &mut arenas).unwrap();
                }
            }
            assert_eq!(
                sys.peek_cpu(fixture::READY_MARKER_ADDR),
                fixture::READY_MARKER_VALUE,
                "{}",
                scenario.name()
            );

            let mut checkpoint = sys.slot();
            sys.save(&mut checkpoint).unwrap();
            let opts = test_opts(scenario.name(), fixture::MIN_WARMUP_FRAMES, 3);

            let play = measure_play(&mut sys, &opts, &mut arenas).unwrap();
            assert_eq!(play.frame_cuts.len(), 3);
            if scenario == Scenario::ScrollSpritesMidframe {
                assert!(sys.peek_cpu(fixture::SCROLL_X_ADDR) >= 3);
            }
            if matches!(scenario, Scenario::Mmc3A12 | Scenario::Mmc3A12ExpAudio) {
                assert!(
                    sys.peek_cpu(fixture::IRQ_COUNT_ADDR) > 0,
                    "{} must trigger scanline IRQs",
                    scenario.name()
                );
            }

            sys.load(&mut checkpoint).unwrap();
            let audio =
                verify_audio_replay(&mut sys, &play.frame_cuts, play.end_cut, play.state_hash)
                    .unwrap();
            assert!(audio.pcm_frames >= 3 * 790);
            if matches!(
                scenario,
                Scenario::HeavyOamDmcDma | Scenario::Mmc3A12 | Scenario::Mmc3A12ExpAudio
            ) {
                assert!(
                    audio.non_silent,
                    "{} must emit non-silent PCM",
                    scenario.name()
                );
            }

            sys.load(&mut checkpoint).unwrap();
            let trace = measure_inspect_trace(
                &mut sys,
                &opts,
                &play.frame_cuts,
                play.end_cut,
                play.state_hash,
            )
            .unwrap();
            assert!(trace.work > 0);

            sys.load(&mut checkpoint).unwrap();
            let armed =
                measure_inspect_armed_miss(&mut sys, &opts, play.end_cut, play.state_hash).unwrap();
            assert_eq!(armed.work, trace.work);
        }
    }
}
