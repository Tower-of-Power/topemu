// SPDX-License-Identifier: MPL-2.0
//! Synthetic Jaguar workloads on the board's own reset path. All guest bytes
//! are project-authored. No console, CD or wave ROM is read.
//!
//! A slice that lands the OP, blitter or Jerry audio adds its program in
//! [`Workload::program`], which is the only hook.

use std::{
    collections::BTreeMap,
    env, fs,
    hint::black_box,
    num::NonZeroU64,
    time::{Duration, Instant},
};

use serde::Serialize;
use sha1::{Digest, Sha1};
use top_core::{
    Inspect, Play, RunOutcome, System, TableKind,
    jag::{BUS_MASTERS, BusOccupancy, Firmware, Jag},
};
use top_runtime::performance::{self, Stage};

use super::{Options, Report, Row, compare};

/// The host class that owns the thresholds below. Not chosen yet.
const REFERENCE_HOST_CLASS: Option<&str> = None;
/// The protocol that pinned values belong to.
const PINNED_WARMUP: u32 = 120;
const PINNED_FIELDS: u32 = 6;

#[derive(Clone, Copy, Debug)]
pub(super) enum Workload {
    Arbiter,
    GpuSram,
    ObjectList,
    Blitter,
    Fifo,
}

/// Values that only a release run on the reference host can give. `None` is
/// reported as "to pin" and checks nothing.
struct Pins {
    /// Final state hash after the pinned protocol.
    state: Option<u64>,
    /// Ceiling on host instructions per emulated second.
    max_instructions_per_second: Option<u64>,
}

struct Program {
    /// Console ROM image from offset 0.
    console: Vec<u8>,
    /// DRAM longwords that the guest must keep changing.
    progress: &'static [usize],
    pins: Pins,
}

impl Workload {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "jag-arbiter" => Some(Self::Arbiter),
            "jag-gpu-sram" => Some(Self::GpuSram),
            "jag-op" => Some(Self::ObjectList),
            "jag-blitter" => Some(Self::Blitter),
            "jag-fifo" => Some(Self::Fifo),
            _ => None,
        }
    }

    /// The program for this workload, or the issue that has to land first.
    fn program(self) -> Result<Program, u32> {
        let unpinned = Pins {
            state: None,
            max_instructions_per_second: None,
        };
        match self {
            Self::Arbiter => Ok(Program {
                console: console(true),
                progress: &[CPU_PROGRESS, GPU_PROGRESS],
                pins: unpinned,
            }),
            Self::GpuSram => Ok(Program {
                console: console(false),
                progress: &[GPU_PROGRESS],
                pins: unpinned,
            }),
            Self::ObjectList => Err(607),
            Self::Blitter => Err(619),
            Self::Fifo => Err(635),
        }
    }
}

const CPU_PROGRESS: usize = 0x1000;
const GPU_PROGRESS: usize = 0x3000;
const GPU_SOURCE: u32 = 0x4000;
const SRAM: u32 = 0x00f0_3000;
const SRAM_SCRATCH: u32 = 0x00f0_3800;
/// The reset-locked GPU starts at `$FF0008`, which reads this console offset.
const GPU_BOOT: usize = 0x1_0008;

// JRISC opcode numbers.
const ADD: u16 = 0;
const ADDQ: u16 = 2;
const ADDQT: u16 = 3;
const SUBQ: u16 = 6;
const MOVEI: u16 = 38;
const LOAD: u16 = 41;
const STORE: u16 = 47;
const JUMP: u16 = 52;
const JR: u16 = 53;
const NOP: u16 = 57 << 10;
/// Condition code "not equal". Zero is "always".
const NE: u16 = 1;

/// `a` is the first operand field (source or address), `b` the second.
const fn ins(op: u16, a: u16, b: u16) -> u16 {
    (op << 10) | (a << 5) | b
}

fn movei(words: &mut Vec<u16>, register: u16, value: u32) {
    let [a, b, c, d] = value.to_be_bytes();
    words.extend([
        ins(MOVEI, 0, register),
        u16::from_be_bytes([c, d]),
        u16::from_be_bytes([a, b]),
    ]);
}

/// Append a relative branch to word index `target`, with its delay slot.
fn jr(words: &mut Vec<u16>, condition: u16, target: usize) {
    let offset = target.wrapping_sub(words.len() + 1);
    let field = u16::try_from(offset & 31).expect("five bits");
    words.extend([ins(JR, field, condition), NOP]);
}

/// The loop that runs from GPU SRAM. `contend` makes every iteration use the
/// main bus. Otherwise only one store in 256 iterations leaves the GPU.
fn gpu_loop(contend: bool) -> Vec<u16> {
    let mut code = Vec::new();
    movei(&mut code, 0, u32::try_from(GPU_PROGRESS).expect("DRAM"));
    movei(&mut code, 3, SRAM_SCRATCH);
    movei(&mut code, 6, GPU_SOURCE);
    let outer = code.len();
    movei(&mut code, 2, 256);
    let inner = code.len();
    code.push(ins(ADDQ, 1, 1));
    if contend {
        code.extend([ins(STORE, 0, 1), ins(LOAD, 6, 4)]);
    } else {
        code.extend([ins(STORE, 3, 1), ins(LOAD, 3, 4)]);
    }
    code.extend([ins(ADD, 4, 5), ins(SUBQ, 1, 2)]);
    jr(&mut code, NE, inner);
    code.push(ins(STORE, 0, 1));
    jr(&mut code, 0, outer);
    code
}

/// Console ROM code that copies `program` into SRAM and jumps to it.
fn gpu_boot(program: &[u16]) -> Vec<u16> {
    let mut code = Vec::new();
    movei(&mut code, 11, SRAM);
    for pair in program.chunks(2) {
        let low = pair.get(1).copied().unwrap_or(NOP);
        movei(&mut code, 10, (u32::from(pair[0]) << 16) | u32::from(low));
        code.extend([ins(STORE, 11, 10), ins(ADDQT, 4, 11)]);
    }
    movei(&mut code, 12, SRAM);
    code.extend([ins(JUMP, 12, 0), NOP, NOP]);
    code
}

fn console(cpu_traffic: bool) -> Vec<u8> {
    fn put(rom: &mut [u8], at: usize, words: &[u16]) {
        for (dst, word) in rom[at..].chunks_exact_mut(2).zip(words) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
    }
    let mut rom = vec![0xff; 0x2_0000];
    // Initial SSP $200000 and PC $E00100.
    put(&mut rom, 0, &[0x0020, 0x0000, 0x00e0, 0x0100]);
    let mut cpu = vec![
        0x33fc, 0x0019, 0x00f0, 0x0000, // MEMCON1: ROMHI.
        0x33fc, 0x140c, 0x00f0, 0x0002, // MEMCON2: 64-bit DRAM, refresh on.
        0x33fc, 0x0001, 0x00f0, 0x2116, // G_CTRL: GO.
    ];
    if cpu_traffic {
        cpu.extend([
            0x5279, 0x0000, 0x1000, // addq.w #1,CPU_PROGRESS
            0x23f9, 0x0000, 0x2000, 0x0000, 0x2004, // move.l $2000,$2004
            0x60ee, // bra.s to the addq
        ]);
    } else {
        cpu.extend([0x4e72, 0x2700, 0x60fa]); // stop #$2700; bra.s
    }
    put(&mut rom, 0x100, &cpu);
    put(&mut rom, GPU_BOOT, &gpu_boot(&gpu_loop(cpu_traffic)));
    rom
}

/// A measured value, or the words "to pin".
#[derive(Serialize)]
#[serde(untagged)]
enum Pin<T> {
    Value(T),
    Unpinned(&'static str),
}

impl<T> From<Option<T>> for Pin<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Unpinned("to pin"), Self::Value)
    }
}

/// Costs of stopping to save, kept out of the Play row.
#[derive(Serialize)]
struct StopSave {
    save: f64,
    load: f64,
    file: f64,
}

#[derive(Serialize)]
struct BusRow {
    transfers: u64,
    busy_ticks: u64,
    wait_ticks: u64,
    busy_percent: f64,
}

#[derive(Serialize)]
struct JagReport {
    #[serde(flatten)]
    base: Report,
    workload: String,
    release_build: bool,
    reference_host_class: Pin<&'static str>,
    emulated_seconds: f64,
    pinned_state: Pin<u64>,
    max_instructions_per_second: Pin<u64>,
    /// Mean milliseconds per operation.
    stop_save_ms: StopSave,
    bus: BTreeMap<&'static str, BusRow>,
}

struct Machine {
    system: System<Jag>,
    field: u64,
}

impl Machine {
    fn new(console: &[u8]) -> Result<Self, String> {
        let system =
            System::<Jag>::jag_power_on(Firmware::synthetic(console), None, 0, NonZeroU64::MIN)
                .map_err(|error| error.to_string())?;
        // One NTSC field period in reference ticks.
        let field = system.jag_timebase().ticks_per_second() * 1001 / 60_000;
        Ok(Self { system, field })
    }

    fn run(&mut self, fields: u32, occupancy: Option<&mut BusOccupancy>) -> Result<(), String> {
        let mut recovery = self.system.slot();
        let mut traced = occupancy
            .as_ref()
            .map(|counts| Inspect::trace(**counts, TableKind::Exact));
        for _ in 0..fields {
            let mut target = self.system.cut();
            target.edge += self.field;
            let reached = match &mut traced {
                Some(exec) => matches!(
                    self.system.run_until(exec, target, &mut recovery),
                    RunOutcome::Reached(at) if at == target
                ),
                None => matches!(
                    self.system.run_until(&mut Play, target, &mut recovery),
                    RunOutcome::Reached(at) if at == target
                ),
            };
            if !reached {
                return Err("Jaguar run did not reach its target".into());
            }
        }
        if let (Some(counts), Some(exec)) = (occupancy, traced) {
            *counts = exec.obs;
        }
        Ok(())
    }

    fn state(&mut self) -> Result<u64, String> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(|error| format!("{error:?}"))
    }

    fn longword(&self, at: usize) -> [u8; 4] {
        let mut word = [0; 4];
        word.copy_from_slice(&self.system.jag_dram()[at..at + 4]);
        word
    }

    fn stop_save(&mut self, repeats: u32) -> Result<StopSave, String> {
        let mut slot = self.system.slot();
        let mut tools = self
            .system
            .jag_file_tools()
            .map_err(|error| format!("{error:?}"))?;
        let mut image = vec![0; tools.bound];
        let mut total = [Duration::ZERO; 3];
        for _ in 0..repeats {
            let start = Instant::now();
            self.system
                .save(&mut slot)
                .map_err(|error| format!("{error:?}"))?;
            total[0] += start.elapsed();
            let start = Instant::now();
            self.system
                .load(&mut slot)
                .map_err(|error| format!("{error:?}"))?;
            total[1] += start.elapsed();
            let start = Instant::now();
            let len = self
                .system
                .jag_save_file(&mut image, &mut tools)
                .map_err(|error| format!("{error:?}"))?;
            total[2] += start.elapsed();
            black_box(&image[..len]);
        }
        let [save, load, file] = total.map(|time| time.as_secs_f64() * 1000.0 / f64::from(repeats));
        Ok(StopSave { save, load, file })
    }
}

#[allow(clippy::cast_precision_loss)]
fn bus_rows(counts: &BusOccupancy, ticks: u64) -> BTreeMap<&'static str, BusRow> {
    BUS_MASTERS
        .into_iter()
        .zip(counts.masters)
        .map(|(name, row)| {
            let busy_percent = row.busy as f64 * 100.0 / ticks as f64;
            (
                name,
                BusRow {
                    transfers: row.transfers,
                    busy_ticks: row.busy,
                    wait_ticks: row.wait,
                    busy_percent,
                },
            )
        })
        .collect()
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn run(workload: Workload, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let program = workload.program().map_err(|issue| {
        format!(
            "{}: not available until Tower-of-Power/topemu#{issue} lands",
            opts.workload
        )
    })?;
    let sha1 = format!("{:x}", Sha1::digest(&program.console));
    let mut machine = Machine::new(&program.console)?;
    machine.run(opts.warmup, None)?;
    let mut start_state = machine.system.slot();
    machine
        .system
        .save(&mut start_state)
        .map_err(|error| format!("{error:?}"))?;
    let start = machine.system.cut().edge;
    let before: Vec<_> = program
        .progress
        .iter()
        .map(|&at| machine.longword(at))
        .collect();

    let root = Stage::Presentation;
    let (ran, sample) =
        performance::measure(!opts.wall_only, root, |_| machine.run(opts.fields, None));
    ran?;
    if program
        .progress
        .iter()
        .zip(before)
        .any(|(&at, old)| machine.longword(at) == old)
    {
        return Err(format!(
            "{}: the guest stopped making progress",
            opts.workload
        ));
    }
    let ticks = machine.system.cut().edge - start;
    let hz = machine.system.jag_timebase().ticks_per_second();
    let state = machine.state()?;

    // Observed replay of the same interval, outside the Play measurement.
    machine
        .system
        .load(&mut start_state)
        .map_err(|error| format!("{error:?}"))?;
    let mut counts = BusOccupancy::default();
    machine.run(opts.fields, Some(&mut counts))?;
    if machine.state()? != state {
        return Err("observed replay diverged from plain Play".into());
    }
    let stop_save = machine.stop_save(opts.fields)?;

    let wall = sample.wall[root as usize].as_secs_f64();
    let milliseconds_per_field = wall * 1000.0 / f64::from(opts.fields);
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let rate = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    let pins = program.pins;
    let pinned_protocol = opts.warmup == PINNED_WARMUP && opts.fields == PINNED_FIELDS;
    let row = Row {
        instructions_per_second: rate,
        host_instructions,
        work: u64::from(opts.fields),
        milliseconds_per_field,
        budget: pins.max_instructions_per_second,
    };
    let report = JagReport {
        base: Report {
            version: 1,
            target: format!("{}-{}", env::consts::ARCH, env::consts::OS),
            cpu,
            sha1: sha1.clone(),
            firmware_sha1: Some(sha1),
            warmup: opts.warmup,
            fields: opts.fields,
            ticks,
            hz,
            width: 0,
            vdp_columns: 0,
            state,
            plain_instructions_per_second: rate,
            plain_ms_per_field: milliseconds_per_field,
            profiled_ms_per_field: None,
            stages: BTreeMap::from([("jag-play".into(), row)]),
        },
        workload: opts.workload.clone(),
        release_build: !cfg!(debug_assertions),
        reference_host_class: REFERENCE_HOST_CLASS.into(),
        emulated_seconds: ticks as f64 / hz as f64,
        pinned_state: pins.state.into(),
        max_instructions_per_second: pins.max_instructions_per_second.into(),
        stop_save_ms: stop_save,
        bus: bus_rows(&counts, ticks),
    };
    let pins = pinned_protocol.then_some((pins, rate));
    publish(&report, opts, pins)
}

/// Write the report, then check it against the pins and the baseline.
fn publish(
    report: &JagReport,
    opts: &Options,
    pins: Option<(Pins, Option<u64>)>,
) -> Result<(), String> {
    let json = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
    println!("{json}");
    if let Some(path) = &opts.json {
        fs::write(path, &json).map_err(|error| error.to_string())?;
    }
    if let Some((pins, rate)) = pins {
        let state = report.base.state;
        if pins.state.is_some_and(|pin| pin != state) {
            return Err(format!("state {state:016x} differs from the pinned digest"));
        }
        if let (Some(limit), Some(actual)) = (pins.max_instructions_per_second, rate)
            && actual > limit
        {
            return Err(format!(
                "{actual} host instr/emu s exceeds the pinned {limit}"
            ));
        }
    }
    if let Some(path) = &opts.baseline {
        let old = serde_json::from_slice(&fs::read(path).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
        compare(&old, &report.base, opts.threshold)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_slices_report_their_issue() {
        for (name, issue) in [("jag-op", 607), ("jag-blitter", 619), ("jag-fifo", 635)] {
            let workload = Workload::parse(name).unwrap();
            assert_eq!(workload.program().err(), Some(issue), "{name}");
        }
    }

    #[test]
    fn synthetic_workloads_progress_and_replay_under_observation() {
        for name in ["jag-arbiter", "jag-gpu-sram"] {
            let program = Workload::parse(name).unwrap().program().ok().unwrap();
            let mut plain = Machine::new(&program.console).unwrap();
            let mut observed = Machine::new(&program.console).unwrap();
            plain.run(4, None).unwrap();
            observed.run(4, None).unwrap();
            let before: Vec<_> = program
                .progress
                .iter()
                .map(|&at| plain.longword(at))
                .collect();
            let mut counts = BusOccupancy::default();
            plain.run(2, None).unwrap();
            observed.run(2, Some(&mut counts)).unwrap();
            for (&at, old) in program.progress.iter().zip(before) {
                assert_ne!(plain.longword(at), old, "{name} at {at:#x}");
            }
            assert_eq!(plain.state().unwrap(), observed.state().unwrap());
            // GPU and refresh run in both. The stopped 68000 runs in one.
            assert!(counts.masters[1].transfers > 0, "{name}");
            assert!(counts.masters[5].transfers > 0, "{name}");
            assert_eq!(counts.masters[0].transfers > 0, name == "jag-arbiter");
        }
    }
}
