// SPDX-License-Identifier: MPL-2.0
//! Synthetic Jaguar workloads on the board's own reset path. All guest bytes
//! are project-authored. No console, CD or wave ROM is read.
//!
//! Each workload's program comes from [`Workload::program`].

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
    jag::{BUS_MASTERS, BusOccupancy, ExecutionProfile, Firmware, Jag, JagOptions},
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

    fn program(self) -> Program {
        let guest = match self {
            Self::Arbiter => Guest::Arbiter,
            Self::GpuSram => Guest::GpuSram,
            Self::ObjectList => Guest::ObjectList,
            Self::Blitter => Guest::Blitter,
            Self::Fifo => Guest::Audio,
        };
        let progress: &[usize] = match self {
            Self::Arbiter => &[CPU_PROGRESS, GPU_PROGRESS],
            Self::GpuSram => &[GPU_PROGRESS],
            Self::ObjectList => &[CPU_PROGRESS],
            Self::Blitter => &[BLIT_DESTINATION as usize],
            Self::Fifo => &[DSP_PROGRESS],
        };
        Program {
            console: console(guest),
            progress,
            pins: Pins {
                state: None,
                max_instructions_per_second: None,
            },
        }
    }
}

const CPU_PROGRESS: usize = 0x1000;
const GPU_PROGRESS: usize = 0x3000;
const DSP_PROGRESS: usize = 0x3000;
const GPU_SOURCE: u32 = 0x4000;
const DSP_SOURCE: u32 = 0x4000;
const DSP_SRAM: u32 = 0x00f1_b000;
/// Jerry's left and right serial transmit registers.
const LTXD: u32 = 0x00f1_a148;
const RTXD: u32 = 0x00f1_a14c;
const SRAM: u32 = 0x00f0_3000;
const SRAM_SCRATCH: u32 = 0x00f0_3800;
/// The Object Processor list: one full-screen 16-bit bitmap and a stop.
const LIST: u32 = 0x5000;
const BITMAP: u32 = 0x1_0000;
const BLIT_SOURCE: u32 = 0x2_0000;
const BLIT_DESTINATION: u32 = 0x4_0000;

// JRISC opcode numbers.
const ADD: u16 = 0;
const ADDQ: u16 = 2;
const SUBQ: u16 = 6;
const MOVEI: u16 = 38;
const LOAD: u16 = 41;
const STORE: u16 = 47;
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

/// The DSP loop: one DRAM sample read, both transmit registers and a DRAM
/// progress store per iteration.
fn dsp_loop() -> Vec<u16> {
    let mut code = Vec::new();
    movei(&mut code, 0, u32::try_from(DSP_PROGRESS).expect("DRAM"));
    movei(&mut code, 1, DSP_SOURCE);
    movei(&mut code, 2, LTXD);
    movei(&mut code, 3, RTXD);
    let top = code.len();
    code.extend([
        ins(ADDQ, 1, 4),
        ins(LOAD, 1, 5),
        ins(ADD, 4, 5),
        ins(STORE, 2, 5),
        ins(STORE, 3, 5),
        ins(STORE, 0, 4),
    ]);
    jr(&mut code, 0, top);
    code
}

/// 68000 `MOVE.W #value,address`.
fn move_word(cpu: &mut Vec<u16>, value: u16, address: u32) {
    let [a, b, c, d] = address.to_be_bytes();
    cpu.extend([
        0x33fc,
        value,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

/// The high and low words of a longword, in 68000 order.
fn words(value: u32) -> [u16; 2] {
    let bytes = value.to_be_bytes();
    [
        u16::from_be_bytes([bytes[0], bytes[1]]),
        u16::from_be_bytes([bytes[2], bytes[3]]),
    ]
}

/// 68000 `MOVE.L #value,address`.
fn move_long(cpu: &mut Vec<u16>, value: u32, address: u32) {
    cpu.push(0x23fc);
    cpu.extend(words(value));
    cpu.extend(words(address));
}

/// `addq.w #1,address`.
fn count(cpu: &mut Vec<u16>, address: u32) {
    let [a, b, c, d] = address.to_be_bytes();
    cpu.extend([
        0x5279,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

/// Append a 68000 short branch to word index `target`. `opcode` holds the
/// condition byte.
fn branch(cpu: &mut Vec<u16>, opcode: u16, target: usize) {
    let words =
        isize::try_from(target).expect("index") - isize::try_from(cpu.len() + 1).expect("index");
    let bytes = i8::try_from(2 * words).expect("short branch");
    cpu.push(opcode | u16::from(bytes.to_be_bytes()[0]));
}

/// The high and low longwords of an object phrase.
fn halves(value: u64) -> (u32, u32) {
    let low = u32::try_from(value & u64::from(u32::MAX)).expect("masked");
    let high = u32::try_from(value >> 32).expect("shifted");
    (high, low)
}

/// Show a 320 by 240 bitmap. The Object Processor consumes the header as it
/// draws, so the 68000 restores it whenever it has changed.
fn object_list(cpu: &mut Vec<u16>) {
    // YPOS is the first visible half-line.
    let header =
        u64::from(BITMAP / 8) << 43 | u64::from((LIST + 16) / 8) << 24 | 240 << 14 | 38 << 3;
    // 16 bits per pixel, pitch 1, 80 phrases wide.
    let attributes: u64 = 4 << 12 | 1 << 15 | 80 << 18 | 80 << 28;
    let (high, low) = halves(header);
    for (at, value) in [(LIST, header), (LIST + 8, attributes), (LIST + 16, 4)] {
        let (high, low) = halves(value);
        move_long(cpu, high, at);
        move_long(cpu, low, at + 4);
    }
    for (value, register) in [
        (u16::try_from(LIST).expect("low list"), 0x20), // OLP
        (0, 0x22),
        (203, 0x38),    // HDB1
        (203, 0x3a),    // HDB2
        (1665, 0x3c),   // HDE
        (38, 0x46),     // VDB
        (518, 0x48),    // VDE
        (0x07ff, 0x4e), // VI: never.
        (0x06c1, 0x28), // VMODE
    ] {
        move_word(cpu, value, 0x00f0_0000 + register);
    }
    let top = cpu.len();
    let [a, b, c, d] = (LIST + 4).to_be_bytes();
    cpu.extend([
        0x2039,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]); // move.l,d0
    let [a, b, c, d] = low.to_be_bytes();
    cpu.extend([
        0x0c80,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]); // cmpi.l
    let skip = cpu.len();
    cpu.push(0);
    count(cpu, u32::try_from(CPU_PROGRESS).expect("DRAM"));
    move_long(cpu, high, LIST);
    move_long(cpu, low, LIST + 4);
    let after = cpu.len();
    cpu[skip] = 0x6700 | u16::try_from(2 * (after - skip - 1)).expect("short branch"); // beq.s
    branch(cpu, 0x6000, top);
}

/// Copy 64 lines of 320 16-bit pixels in phrase mode, over and over. The
/// first source word changes before every launch.
fn blit_loop(cpu: &mut Vec<u16>) {
    // Width 320, 16 bits per pixel, one phrase per step.
    let flags = 0x4220;
    // Back by the width, down one line.
    let step = 0x0001_fec0;
    for (register, value) in [
        (0x00, BLIT_DESTINATION),
        (0x04, flags),
        (0x10, step),
        (0x24, BLIT_SOURCE),
        (0x28, flags),
        (0x34, step),
        (0x3c, 0x0040_0140), // 64 lines of 320.
    ] {
        move_long(cpu, value, 0x00f0_2200 + register);
    }
    let top = cpu.len();
    count(cpu, BLIT_SOURCE);
    move_long(cpu, 0, 0x00f0_220c); // A1_PIXEL
    move_long(cpu, 0, 0x00f0_2230); // A2_PIXEL
    // SRCEN, UPDA1, UPDA2, LFU copy.
    move_long(cpu, 0x0180_0601, 0x00f0_2238);
    let wait = cpu.len();
    cpu.extend([0x3039, 0x00f0, 0x223a]); // move.w B_CMD low,d0
    cpu.extend([0x0800, 0x0000]); // btst #0,d0
    branch(cpu, 0x6700, wait); // beq.s
    branch(cpu, 0x6000, top);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Guest {
    Arbiter,
    GpuSram,
    ObjectList,
    Blitter,
    Audio,
}

fn console(guest: Guest) -> Vec<u8> {
    fn put(rom: &mut [u8], at: usize, words: &[u16]) {
        for (dst, word) in rom[at..].chunks_exact_mut(2).zip(words) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
    }
    let mut rom = vec![0xff; 0x2_0000];
    // Initial SSP $200000 and PC $E00100.
    put(&mut rom, 0, &[0x0020, 0x0000, 0x00e0, 0x0100]);
    let mut cpu = Vec::new();
    move_word(&mut cpu, 0x0019, 0x00f0_0000); // MEMCON1: ROMHI.
    move_word(&mut cpu, 0x140c, 0x00f0_0002); // MEMCON2: 64-bit DRAM, refresh on.
    match guest {
        Guest::Audio => {
            for (address, word) in (0..).map(|n| DSP_SRAM + 2 * n).zip(dsp_loop()) {
                move_word(&mut cpu, word, address);
            }
            move_word(&mut cpu, 0x0015, 0x00f1_a156); // SMODE: internal serial clock.
            move_word(&mut cpu, 0x0000, 0x00f1_a114); // D_CTRL high half.
            move_word(&mut cpu, 0x0001, 0x00f1_a116); // D_CTRL: GO.
        }
        Guest::Arbiter | Guest::GpuSram => {
            let mut program = gpu_loop(guest == Guest::Arbiter);
            // A host longword takes both halves.
            if program.len() % 2 != 0 {
                program.push(NOP);
            }
            for (address, word) in (0..).map(|n| SRAM + 2 * n).zip(program) {
                move_word(&mut cpu, word, address);
            }
            move_word(&mut cpu, 0x0000, 0x00f0_2114); // G_CTRL high half.
            move_word(&mut cpu, 0x0001, 0x00f0_2116); // G_CTRL: GO, at G_PC.
        }
        Guest::ObjectList => object_list(&mut cpu),
        Guest::Blitter => blit_loop(&mut cpu),
    }
    match guest {
        Guest::Arbiter => {
            count(&mut cpu, u32::try_from(CPU_PROGRESS).expect("DRAM"));
            cpu.extend([
                0x23f9, 0x0000, 0x2000, 0x0000, 0x2004, // move.l $2000,$2004
                0x60ee, // bra.s to the addq
            ]);
        }
        Guest::GpuSram | Guest::Audio => cpu.extend([0x4e72, 0x2700, 0x60fa]), // stop #$2700; bra.s
        Guest::ObjectList | Guest::Blitter => {}
    }
    put(&mut rom, 0x100, &cpu);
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
        Self::with_execution(console, ExecutionProfile::Exact)
    }

    fn with_execution(console: &[u8], execution: ExecutionProfile) -> Result<Self, String> {
        let system = System::<Jag>::jag_power_on_with_options(
            Firmware::synthetic(console),
            None,
            std::sync::Arc::from([]),
            0,
            NonZeroU64::MIN,
            JagOptions {
                execution,
                ..Default::default()
            },
        )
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
    let program = workload.program();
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
    fn sampled_scenes_attribute_active_components_and_reach_the_plain_state() {
        // Exact accepts the requested tick. Play publishes on the next
        // turn boundary, including for the warmup field.
        let next_cut = |machine: &Machine| {
            let mut requested = machine.system.cut();
            requested.edge += machine.field;
            machine.system.jag_turn_cut(requested).unwrap()
        };
        for (scene, component) in [
            (Workload::Arbiter, Stage::M68000),
            (Workload::GpuSram, Stage::JagGpu),
            (Workload::ObjectList, Stage::JagObjects),
            (Workload::Blitter, Stage::JagBlitter),
            (Workload::Fifo, Stage::JagDsp),
        ] {
            let program = scene.program();
            for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
                let mut machine = Machine::with_execution(&program.console, execution).unwrap();
                let mut slot = machine.system.slot();
                let warmup = next_cut(&machine);
                assert_eq!(
                    machine.system.run_until(&mut Play, warmup, &mut slot),
                    RunOutcome::Reached(warmup),
                    "{scene:?} {execution:?}"
                );
                let mut start = machine.system.slot();
                machine.system.save(&mut start).unwrap();
                let target = next_cut(&machine);
                assert_eq!(
                    machine
                        .system
                        .jag_run_until_av(&mut Play, target, &mut slot, &mut (), &mut ()),
                    RunOutcome::Reached(target)
                );
                let expected = machine.state().unwrap();
                machine.system.load(&mut start).unwrap();
                let (outcome, sample) =
                    performance::measure_sampled(Stage::Presentation, |hooks| {
                        machine.system.jag_run_profiled_until_av(
                            hooks,
                            target,
                            &mut slot,
                            &mut (),
                            &mut (),
                        )
                    });
                assert_eq!(outcome, RunOutcome::Reached(target));
                assert_eq!(
                    machine.state().unwrap(),
                    expected,
                    "{scene:?} {execution:?}"
                );
                assert!(
                    sample.work[component as usize] > 0,
                    "{scene:?} {execution:?}"
                );
            }
        }
    }

    #[test]
    fn synthetic_workloads_progress_and_replay_under_observation() {
        // Masters by `BUS_MASTERS` index: 68000 0, GPU 1, DSP 2, refresh 5.
        for (name, busy) in [
            ("jag-arbiter", [0, 1, 5].as_slice()),
            ("jag-gpu-sram", &[1, 5]),
            // The Object Processor is 3 and the blitter 4.
            ("jag-op", &[0, 3, 5]),
            ("jag-blitter", &[0, 4, 5]),
            ("jag-fifo", &[2, 5]),
        ] {
            let program = Workload::parse(name).unwrap().program();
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
            for &master in busy {
                assert!(counts.masters[master].transfers > 0, "{name} {master}");
            }
        }
    }
}
