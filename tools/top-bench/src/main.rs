// SPDX-License-Identifier: MPL-2.0
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::BTreeMap,
    env, fs,
    hint::black_box,
    num::NonZeroU64,
    path::{Path, PathBuf},
};
use top_content::Family;
use top_core::{Board, MdOptions, System, cartridge::Format};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::performance::{self, Stage};
use top_session::DebugSession;

mod a5200;
mod a7800;
mod a8;
mod bench;
mod coleco;
mod dc;
mod family;
#[path = "../../../crates/top-core/tests/support/mod.rs"]
mod fixture;
mod gb;
mod gba;
mod intv;
mod jag;
mod lynx;
mod marty;
mod mcd;
mod n64;
mod nes;
mod ngcd;
mod ngp;
mod odyssey2;
mod psx;
mod snes;
mod tdo;
mod vb;
mod wswan;

const USAGE: &str = "top-bench [idle|dual|mcd-rotation-default|mcd-rotation-native|mcd-rotation-2x|mcd-rotation-4x|gb|channelf|coleco-ntsc|coleco-pal|coleco-sgm-ntsc|coleco-sgm-pal|intv-ntsc|intv-pal|intv-ecs-ntsc|gba-idle|gba-light|gba-heavy|gba-literal|gba-rom|gba-bios|lynx|marty|dc|a5200-blank|a5200-wide|a5200-midline|a7800-dma|a8-blank|a8-spin|a8-wide|ngp|ngpc|ngcd-rewind|n64-rewind|nes-idle-nrom|nes-scroll-sprites-midframe|nes-heavy-oam-dmc-dma|nes-mmc3-a12|nes-mmc3-a12-exp-audio|odyssey2|videopac-plus|psx|snes-light-lorom|snes-hdma-heavy|snes-sa1|snes-superfx|snes-dsp1|tdo-cel|tdo-dspp|jag-arbiter|jag-gpu-sram|jag-op|jag-blitter|jag-fifo|vb-idle|vb-typical|vb-heavy|vb-heavy-colour|wswan|wswan-color|SHA1|bench:MACHINE+MACHINE...] [--warmup FIELDS] [--fields FIELDS] [--json FILE] [--compare BASELINE] [--threshold PERCENT] [--wall-only] [--exhaustive]\nA Game Boy Advance cartridge row also takes the suffix -desktop.\nMachines of a bench: idle, dual, gb, a7800-dma, SHA1\nBench option: --early-starts\nA cartridge SHA1 of a declared family takes --family KEY and --bios-dir DIR\nNGCD rewind disc mode: --disc IMAGE --bios SYSTEM --zoom ZOOM [--input FIELD:PAD:START]...\nSNES options: --snes-export FILE, --snes-hold";
#[allow(clippy::struct_excessive_bools)] // Independent switches of the command line.
struct Options {
    workload: String,
    warmup: u32,
    fields: u32,
    json: Option<PathBuf>,
    baseline: Option<PathBuf>,
    threshold: f64,
    wall_only: bool,
    exhaustive: bool,
    snes_export: Option<PathBuf>,
    snes_hold: bool,
    /// Run a bench with early starts (ADR-0040 §2.12.1).
    early_starts: bool,
    /// Runs the cartridge of the workload on a declared family.
    family: Option<Family>,
    firmware: Option<std::path::PathBuf>,
}
impl Options {
    fn parse() -> Result<(Self, ngcd::Media), String> {
        Self::parse_args(env::args().skip(1))
    }

    fn parse_args(args: impl Iterator<Item = String>) -> Result<(Self, ngcd::Media), String> {
        let mut media = ngcd::Media::default();
        let mut explicit_warmup = false;
        let mut result = Self {
            workload: "dual".into(),
            warmup: 120,
            fields: 6,
            json: None,
            baseline: None,
            threshold: 3.0,
            wall_only: false,
            exhaustive: false,
            snes_export: None,
            snes_hold: false,
            early_starts: false,
            family: None,
            firmware: None,
        };
        let mut args = args.peekable();
        if args.peek().is_some_and(|s| !s.starts_with('-')) {
            result.workload = args.next().unwrap();
        }
        if result.workload == "dc" {
            result.warmup = 2;
        } else if result.workload == "n64-rewind" {
            result.warmup = 4;
            result.fields = 1_200;
        } else if result.workload == "ngcd-rewind" {
            result.fields = ngcd::FIELDS;
        }
        while let Some(key) = args.next() {
            if result.workload == "ngcd-rewind"
                && matches!(key.as_str(), "--disc" | "--bios" | "--zoom" | "--input")
            {
                media.add(&key, args.next().ok_or(USAGE)?)?;
                continue;
            }
            if matches!(
                result.workload.as_str(),
                "ngcd-rewind" | "n64-rewind" | "dc"
            ) && !matches!(
                key.as_str(),
                "--fields" | "--warmup" | "--json" | "--wall-only"
            ) {
                return Err(format!("unsupported {} option: {key}", result.workload));
            }
            if key == "--wall-only" {
                result.wall_only = true;
                continue;
            }
            if key == "--exhaustive" {
                result.exhaustive = true;
                continue;
            }
            if key == "--snes-hold" {
                result.snes_hold = true;
                continue;
            }
            if key == "--early-starts" {
                result.early_starts = true;
                continue;
            }
            let value = args.next().ok_or(USAGE)?;
            match key.as_str() {
                "--warmup" => {
                    result.warmup = value.parse().map_err(|_| USAGE)?;
                    explicit_warmup = true;
                }
                "--fields" => result.fields = value.parse().map_err(|_| USAGE)?,
                "--json" => result.json = Some(value.into()),
                "--snes-export" => result.snes_export = Some(value.into()),
                "--compare" => result.baseline = Some(value.into()),
                "--family" => result.family = Some(top_runtime::tool::family(&value)?),
                "--bios-dir" => result.firmware = Some(value.into()),
                "--threshold" => result.threshold = value.parse().map_err(|_| USAGE)?,
                _ => return Err(USAGE.into()),
            }
        }
        if !media.synthetic() && !explicit_warmup {
            result.warmup = 5_400;
        }
        if result.warmup == 0
            || result.fields == 0
            || !result.threshold.is_finite()
            || result.threshold < 0.
        {
            return Err(USAGE.into());
        }
        media.validate(result.warmup)?;
        Ok((result, media))
    }
}

fn cartridge(workload: &str) -> Result<Vec<u8>, String> {
    if matches!(workload, "dual" | "idle") {
        let mut rom = fixture::header();
        if workload == "dual" {
            fixture::sound_boot(&mut rom, &[0x21, 0, 0x10, 0x34, 0x18, 0xfd]);
            fixture::emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);
        } else {
            fixture::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
        }
        return Ok(rom);
    }
    if workload.len() != 40 || !workload.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(USAGE.into());
    }
    let dir = env::var_os("TOP_BENCH_CORPUS")
        .ok_or("set TOP_BENCH_CORPUS to a directory of SHA1.bin files")?;
    let hash = workload.to_ascii_lowercase();
    let rom = fs::read(Path::new(&dir).join(format!("{hash}.bin"))).map_err(|e| e.to_string())?;
    if format!("{:x}", Sha1::digest(&rom)) != hash {
        return Err("corpus SHA-1 mismatch".into());
    }
    Ok(rom)
}

#[cfg(target_os = "linux")]
fn pin() -> Result<Option<usize>, String> {
    let status = fs::read_to_string("/proc/thread-self/status").map_err(|e| e.to_string())?;
    let cpu: usize = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))
        .and_then(|list| list.trim().split([',', '-']).next())
        .and_then(|first| first.parse().ok())
        .ok_or("cannot read CPU affinity")?;
    let result = std::process::Command::new("taskset")
        .args(["-pc", &cpu.to_string(), &std::process::id().to_string()])
        .output()
        .map_err(|e| format!("taskset: {e}"))?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).into_owned());
    }
    Ok(Some(cpu))
}

struct Sink;
impl top_host_api::AudioSink for Sink {
    fn push(&mut self, pcm: top_host_api::PcmBatch<'_>) {
        black_box(pcm.frames);
    }
}
impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}
fn field(session: &mut DebugSession) -> Result<u32, String> {
    Ok(frame(session)?.width)
}

fn frame(session: &mut impl CoreSession) -> Result<top_host_api::FrameRef<'_>, String> {
    frame_with_audio(session, &mut Sink)
}

fn frame_with_audio<'a>(
    session: &'a mut impl CoreSession,
    audio: &mut dyn top_host_api::AudioSink,
) -> Result<top_host_api::FrameRef<'a>, String> {
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut Sink,
    };
    if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut out) {
        return Err(format!("machine stopped at {:?}", reason.cut));
    }
    let VideoOut::Software(frame) = out.video else {
        return Err("missing software field".into());
    };
    black_box(frame.pixels);
    Ok(frame)
}

#[derive(Serialize, Deserialize)]
struct Report {
    version: u8,
    target: String,
    cpu: Option<usize>,
    sha1: String,
    firmware_sha1: Option<String>,
    warmup: u32,
    fields: u32,
    ticks: u64,
    hz: u64,
    width: u32,
    vdp_columns: u8,
    state: u64,
    plain_instructions_per_second: Option<u64>,
    plain_ms_per_field: f64,
    #[serde(default)]
    profiled_ms_per_field: Option<f64>,
    stages: BTreeMap<String, Row>,
}
#[derive(Serialize, Deserialize)]
struct Row {
    instructions_per_second: Option<u64>,
    host_instructions: Option<u64>,
    work: u64,
    milliseconds_per_field: f64,
    budget: Option<u64>,
}

#[allow(clippy::cast_precision_loss)]
fn regressed(actual: u64, base: u64, threshold: f64) -> bool {
    actual as f64 > base as f64 * (1. + threshold / 100.)
}

fn compare(old: &Report, now: &Report, threshold: f64) -> Result<(), String> {
    if (
        old.version,
        &old.target,
        old.cpu,
        &old.sha1,
        &old.firmware_sha1,
        old.warmup,
        old.fields,
        old.ticks,
        old.hz,
        old.state,
    ) != (
        now.version,
        &now.target,
        now.cpu,
        &now.sha1,
        &now.firmware_sha1,
        now.warmup,
        now.fields,
        now.ticks,
        now.hz,
        now.state,
    ) || old.stages.keys().ne(now.stages.keys())
    {
        return Err("incompatible baseline, workload or final state".into());
    }
    let mut failures = Vec::new();
    // Plain Play runs without hooks, so its total can grow while every
    // instrumented row holds. Some workloads never measure it.
    if let Some(base) = old.plain_instructions_per_second {
        let actual = now
            .plain_instructions_per_second
            .ok_or("run lacks plain retired instructions")?;
        if regressed(actual, base, threshold) {
            failures.push(format!(
                "Plain Play: {actual} (baseline {base}, threshold {threshold}%)"
            ));
        }
    }
    for (name, row) in &now.stages {
        let baseline = &old.stages[name];
        let base = baseline
            .instructions_per_second
            .ok_or("baseline lacks retired instructions")?;
        let actual = row
            .instructions_per_second
            .ok_or("run lacks retired instructions")?;
        if regressed(actual, base, threshold) || baseline.budget.is_some_and(|limit| actual > limit)
        {
            failures.push(format!(
                "{name}: {actual} (baseline {base}, threshold {threshold}%, budget {:?})",
                baseline.budget
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

fn load(workload: &str) -> Result<(DebugSession, String, Option<String>), String> {
    let rom = cartridge(workload)?;
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let mut firmware_sha1 = None;
    let system = if matches!(workload, "idle" | "dual") {
        fixture::machine(Board::EARLY_NTSC, &rom, 1)
    } else {
        let firmware = env::var_os("TOP_BENCH_SVP_IROM")
            .map(fs::read)
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        if !firmware.is_empty() {
            firmware_sha1 = Some(format!("{:x}", Sha1::digest(&firmware)));
        }
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Auto,
            Box::new([]),
            &firmware,
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .map_err(|e| format!("cartridge: {e:?}"))?
    };
    Ok((DebugSession::new(system), sha1, firmware_sha1))
}

fn run_fields(s: &mut DebugSession, fields: u32) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..fields {
        width = field(s)?;
    }
    Ok::<_, String>(width)
}

fn stage_table(
    sample: &performance::Measurement,
    fields: u32,
    per_second: impl Fn(u64) -> u64,
    stages_shown: impl IntoIterator<Item = Stage>,
) -> BTreeMap<String, Row> {
    let mut stages = BTreeMap::new();
    println!(
        "{:<24} {:>18} {:>13} {:>10}",
        "Stage", "host instr/emu s", "work/window", "ms/field"
    );
    for stage in stages_shown {
        let i = stage as usize;
        let rate = sample.instructions.map(|n| per_second(n[i]));
        let ms = sample.wall[i].as_secs_f64() * 1000. / f64::from(fields);
        println!(
            "{:<24} {:>18} {:>13} {:>10.3}",
            stage.label(),
            rate.map_or_else(|| "unavailable".into(), |n| n.to_string()),
            sample.work[i],
            ms
        );
        stages.insert(
            stage.label().into(),
            Row {
                instructions_per_second: rate,
                host_instructions: sample.instructions.map(|n| n[i]),
                milliseconds_per_field: ms,
                work: sample.work[i],
                budget: None,
            },
        );
    }
    stages
}

/// The 32X-only sampled stages and the Pocket stages are absent from an MD row.
fn md_row(stage: Stage) -> bool {
    !matches!(
        stage,
        Stage::XPrefix
            | Stage::XScan
            | Stage::Tlcs900
            | Stage::NgpMcu
            | Stage::K2geRender
            | Stage::T6w28
            | Stage::NgpMix
    )
}

fn run() -> Result<(), String> {
    let (opts, media) = Options::parse()?;
    // Tile workers inherit affinity. Run the scaling census before pinning.
    if opts.workload == "dc" {
        return dc::run(&dc::Options {
            warmup: opts.warmup,
            fields: opts.fields,
            json: opts.json,
        });
    }
    let snes = snes::Scenario::parse(&opts.workload);
    if snes.is_none() && (opts.snes_export.is_some() || opts.snes_hold) {
        return Err(USAGE.into());
    }
    if let Some(scenario) = snes {
        return snes::run(scenario, &opts).map_err(|error| error.to_string());
    }
    #[cfg(target_os = "linux")]
    let cpu = pin()?;
    #[cfg(not(target_os = "linux"))]
    let cpu = None;
    if opts.workload == "n64-rewind" {
        return n64::run(&opts, cpu);
    }
    if opts.workload == "ngcd-rewind" {
        return ngcd::run(&opts, &media, cpu);
    }
    if let Some(family) = opts.family {
        return family::run(family, &opts, cpu);
    }
    if opts.workload == "channelf" {
        return family::channelf(&opts, cpu);
    }
    if let Some(config) = coleco::config(&opts.workload) {
        return coleco::run(config, &opts, cpu);
    }
    if let Some(workload) = intv::Workload::parse(&opts.workload) {
        return intv::run(workload, &opts, cpu);
    }
    if let Some(model) = wswan::model(&opts.workload) {
        return wswan::run(model, &opts, cpu);
    }
    if opts.workload == "marty" {
        return marty::run(&opts, cpu);
    }
    if opts.workload == "psx" {
        return psx::run(&opts, cpu);
    }
    if let Some(workload) = odyssey2::Workload::parse(&opts.workload) {
        return odyssey2::run(workload, &opts, cpu);
    }
    if let Some(names) = bench::seats(&opts.workload) {
        return bench::run(&names, &opts, cpu);
    }
    if let Some(workload) = a8::Workload::parse(&opts.workload) {
        return a8::run(workload, &opts, cpu);
    }
    if let Some(workload) = a5200::Workload::parse(&opts.workload) {
        return a5200::run(workload, &opts, cpu);
    }
    if let Some(scenario) = nes::Scenario::parse(&opts.workload) {
        return nes::run(scenario, &opts, cpu).map_err(|error| error.to_string());
    }
    if let Some(scene) = tdo::Scene::parse(&opts.workload) {
        return tdo::run(scene, &opts, cpu);
    }
    if let Some(workload) = jag::Workload::parse(&opts.workload) {
        return jag::run(workload, &opts, cpu);
    }
    if let Some(workload) = vb::Workload::parse(&opts.workload) {
        return vb::run(workload, &opts, cpu);
    }
    if let Some(detail) = opts.workload.strip_prefix("mcd-rotation-") {
        return mcd::run(detail, &opts, cpu);
    }
    if opts.workload == "gb" {
        gb::run(&opts, cpu)
    } else if gba::is_workload(&opts.workload) {
        gba::run(&opts, cpu)
    } else if opts.workload == "lynx" {
        lynx::run(&opts, cpu)
    } else if opts.workload == "a7800-dma" {
        a7800::run(&opts, cpu)
    } else if ngp::is_workload(&opts.workload) {
        ngp::run(&opts, cpu)
    } else {
        run_md(&opts, cpu)
    }
}

fn run_md(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let (mut session, sha1, firmware_sha1) = load(&opts.workload)?;
    run_fields(&mut session, opts.warmup)?;
    let saved = session
        .save_slot("benchmark start")
        .map_err(|e| format!("save start: {e:?}"))?;
    let start = session.cut().edge;
    let hz = session.ticks_per_second().get();
    let (width, control) = performance::measure(!opts.wall_only, Stage::Presentation, |_| {
        run_fields(&mut session, opts.fields)
    });
    let width = width?;
    let state = session.state_hash().map_err(|e| format!("{e:?}"))?;
    let digests = session.digests();
    let mut capture = |instructions| {
        session
            .load_slot(&saved)
            .map_err(|e| format!("restore start: {e:?}"))?;
        let start = std::time::Instant::now();
        let run = |hooks| {
            session.set_profiling(Some(hooks));
            let result = run_fields(&mut session, opts.fields);
            session.set_profiling(None);
            result
        };
        let (measured_width, sample) = if instructions || opts.exhaustive {
            performance::measure(instructions, Stage::Presentation, run)
        } else {
            performance::measure_sampled(Stage::Presentation, run)
        };
        let elapsed = start.elapsed();
        if measured_width? != width
            || session.digests() != digests
            || session.state_hash().map_err(|e| format!("{e:?}"))? != state
        {
            return Err("profiled replay diverged from plain Play".to_owned());
        }
        Ok((sample, elapsed))
    };
    let counted = if opts.wall_only {
        None
    } else {
        Some(capture(true)?.0)
    };
    let (timing, elapsed) = capture(false)?;
    let profiled_ms_per_field = elapsed.as_secs_f64() * 1000. / f64::from(opts.fields);
    if counted
        .as_ref()
        .is_some_and(|sample| sample.work != timing.work)
    {
        return Err("work changed across identical replays".into());
    }
    let mut sample = timing;
    sample.instructions = counted.and_then(|sample| sample.instructions);
    let ticks = session.cut().edge - start;
    let per_second =
        |count: u64| u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).unwrap();
    let plain_instructions_per_second = control
        .instructions
        .map(|n| per_second(n[Stage::Presentation as usize]));
    let plain_ms_per_field =
        control.wall[Stage::Presentation as usize].as_secs_f64() * 1000. / f64::from(opts.fields);
    println!(
        "Plain Play  {} host instr/emu s · {plain_ms_per_field:.3} ms/field",
        plain_instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string())
    );
    println!("Profiled Play (wall hooks)  {profiled_ms_per_field:.3} ms/field");
    let stages = stage_table(
        &sample,
        opts.fields,
        per_second,
        Stage::ALL.into_iter().filter(|&stage| md_row(stage)),
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", env::consts::ARCH, env::consts::OS),
        cpu,
        sha1,
        firmware_sha1,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width,
        vdp_columns: session.video_columns(),
        state,
        plain_instructions_per_second,
        plain_ms_per_field,
        profiled_ms_per_field: Some(profiled_ms_per_field),
        stages,
    };
    println!(
        "{} fields after {} warm-up · H{} · {} resolved pixels · SHA-1 {}",
        report.fields, report.warmup, report.vdp_columns, report.width, report.sha1
    );
    save_and_compare(&report, opts)
}

fn save_and_compare(report: &Report, opts: &Options) -> Result<(), String> {
    let comparison = opts
        .baseline
        .as_ref()
        .map(|path| -> Result<(), String> {
            let old = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            compare(&old, report, opts.threshold)
        })
        .transpose();
    if let Some(path) = &opts.json {
        fs::write(
            path,
            serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    comparison.map(|_| ())
}
fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(plain: Option<u64>) -> Report {
        Report {
            version: 1,
            target: String::new(),
            cpu: None,
            sha1: String::new(),
            firmware_sha1: None,
            warmup: 1,
            fields: 1,
            ticks: 1,
            hz: 1,
            width: 0,
            vdp_columns: 0,
            state: 0,
            plain_instructions_per_second: plain,
            plain_ms_per_field: 0.,
            profiled_ms_per_field: None,
            stages: BTreeMap::new(),
        }
    }

    #[test]
    fn compare_checks_the_plain_rate() {
        let base = report(Some(1000));
        assert!(compare(&base, &report(Some(1020)), 3.).is_ok());
        let error = compare(&base, &report(Some(1040)), 3.).unwrap_err();
        assert!(error.starts_with("Plain Play: 1040 (baseline 1000"));
        assert!(compare(&base, &report(None), 3.).is_err());
        assert!(compare(&report(None), &report(Some(1040)), 3.).is_ok());
    }

    #[test]
    fn profiling_preserves_every_field_and_counts_replayable_work() {
        let rom = cartridge("dual").unwrap();
        let create = || DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        let mut plain = create();
        let mut traced = create();
        let mut replay = create();
        let mut exhaustive = create();
        for _ in 0..3 {
            field(&mut plain).unwrap();
            let measure_field = |s: &mut DebugSession| {
                performance::measure_sampled(Stage::Presentation, |h| {
                    s.set_profiling(Some(h));
                    field(s).unwrap();
                    s.set_profiling(None);
                })
                .1
            };
            let data = measure_field(&mut traced);
            assert_eq!(data.work, measure_field(&mut replay).work);
            let ((), exact) = performance::measure(false, Stage::Presentation, |hooks| {
                exhaustive.set_profiling(Some(hooks));
                field(&mut exhaustive).unwrap();
                exhaustive.set_profiling(None);
            });
            assert_eq!(data.work, exact.work);
            assert_eq!(exhaustive.digests(), traced.digests());
            assert_eq!(
                exhaustive.state_hash().unwrap(),
                traced.state_hash().unwrap()
            );
            for stage in [
                Stage::M68000,
                Stage::Z80,
                Stage::Video,
                Stage::Vdp,
                Stage::Mix,
                Stage::Fm,
                Stage::Psg,
                Stage::Scheduler,
            ] {
                assert!(data.work[stage as usize] > 0, "{stage:?}");
                assert!(
                    data.wall[stage as usize] > std::time::Duration::ZERO,
                    "{stage:?}"
                );
            }
            assert!(plain.digests().is_some());
            assert_eq!(plain.digests(), traced.digests());
            assert_eq!(plain.surface_digest(), traced.surface_digest());
            assert_eq!(plain.cut(), traced.cut());
            assert_eq!(plain.state_hash().unwrap(), traced.state_hash().unwrap());
        }
    }
}
