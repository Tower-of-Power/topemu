// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket workloads for `top-bench` (ADR-0011, ADR-0019).
//!
//! `ngpc` and `ngp` run the synthetic Pocket Color and Pocket fixture on the
//! test-only boot contract (`firmware/ngp-testboot`). The fixture is
//! project-authored and built here from bytes, so no ROM, BIOS or dump exists in
//! the tree. Its main program uses only the store, no-operation and jump
//! encodings that the core's own tests already check against the assembled
//! images (`testroms/ngp/verify.py`):
//!
//! 1. It sets the stack, turns the watchdog off, copies an 11-byte Z80 program
//!    into the shared RAM and opens the sound gate, so both CPUs run.
//! 2. It selects the PSG source and loads one tile, eight map entries, one
//!    sprite and three palette entries, so the K2GE has content to composite.
//! 3. It loops forever over a body that writes the PSG and DAC ports, four
//!    K2GE scroll registers and four work-RAM bytes, padded with no-operations.
//!    The Z80 loop meanwhile counts up through the PSG's two ports.
//!
//! The fixture reaches every stage row except micro-DMA: it programs no DMA
//! channel, so the MCU row measures the timers, serial, ADC and watchdog step
//! only. Interrupts stay masked, as in the boot stub.
//!
//! Stages (the same names as the performance panel):
//!
//! | Stage | Work unit | Covers |
//! |---|---|---|
//! | TLCS-900/H | instructions retired | CPU transitions and main-bus accesses |
//! | Z80 | instructions retired | sound CPU, shared RAM arbitration |
//! | K2GE rendering | lines drawn | line render and sprite snapshot |
//! | T6W28 / DACs | native visits (192 kHz) | PSG step and source observation |
//! | Pocket mixer | pairs emitted (48 kHz) | scale, round and push |
//! | MCU peripherals | device updates | timers, serial, ADC, watchdog, micro-DMA |
//! | Scheduler / bus | — | event selection, receipts, RTC, flash, board |
//! | Presentation | — | digests and picture conversion in the session |
//!
//! Each pass boots a fresh machine and warms it up, so the three passes cover
//! the same interval without a saved slot. Savestates are not involved.
use super::{Options, Report, Sink, USAGE, save_and_compare, stage_table};
use sha1::{Digest, Sha1};
use std::{
    env,
    num::NonZeroU64,
    time::{Duration, Instant},
};
use top_core::{
    System,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::performance::{self, Measurement, Stage};
use top_session::{FrameDigests, NgpSession};

/// The stage rows of a Pocket report, in display order.
pub const STAGES: [Stage; 8] = [
    Stage::Tlcs900,
    Stage::Z80,
    Stage::K2geRender,
    Stage::T6w28,
    Stage::NgpMix,
    Stage::NgpMcu,
    Stage::Scheduler,
    Stage::Presentation,
];

/// Whether `workload` names a Pocket row.
pub fn is_workload(workload: &str) -> bool {
    matches!(workload, "ngp" | "ngpc")
}

/// The Z80 program, at the bottom of the sound CPU's map. It loads `$90`, then
/// writes the counter to both PSG ports forever, one higher each time round.
const SOUND: [u8; 11] = [
    0x3e, 0x90, // LD A,$90
    0x32, 0x00, 0x40, // LD ($4000),A
    0x3c, // INC A
    0x32, 0x01, 0x40, // LD ($4001),A
    0x18, 0xf7, // JR -9 (back to the first store)
];

/// `LD (#16 address),#imm8`.
fn store(code: &mut Vec<u8>, address: u16, value: u8) {
    let [low, high] = address.to_le_bytes();
    code.extend_from_slice(&[0xf1, low, high, 0x00, value]);
}

/// The main program, which the boot contract starts at the first BIOS byte.
fn main_program() -> Vec<u8> {
    let mut code = vec![
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0xf1, 0x6e, 0x00, 0x00, 0x04, // LD (006Eh),#04h  (WDMOD: watchdog off)
        0xf1, 0x6f, 0x00, 0x00, 0xb1, // LD (006Fh),#B1h  (WDCR: disable code)
    ];
    for (offset, &byte) in (0..).zip(&SOUND) {
        store(&mut code, 0x7000 + offset, byte);
    }
    store(&mut code, 0x00b8, 0x55); // select the PSG as the audio source
    store(&mut code, 0x00b9, 0x55); // open the sound gate
    // Video content: three plane 1 palette entries (low bytes), tile 1 as a
    // four-shade ramp, eight map entries naming it and one sprite at depth 3.
    for (address, value) in [(0x8282, 0xf0), (0x8284, 0x0f), (0x8286, 0xff)] {
        store(&mut code, address, value);
    }
    for row in 0..16 {
        store(&mut code, 0xa010 + row, 0x1b);
    }
    for entry in 0..8 {
        store(&mut code, 0x9000 + 2 * entry, 0x01);
    }
    for (address, value) in [
        (0x8800, 0x01),
        (0x8801, 0x18),
        (0x8802, 0x40),
        (0x8803, 0x40),
    ] {
        store(&mut code, address, value);
    }
    let start = code.len();
    // Audio ports: the PSG latch and data bytes of both sides, then both DACs.
    for (address, value) in [
        (0x00a1, 0x83),
        (0x00a1, 0x00),
        (0x00a0, 0xa7),
        (0x00a0, 0x00),
        (0x00a1, 0x90),
        (0x00a0, 0x9a),
        (0x00a2, 0x80),
        (0x00a3, 0x7f),
    ] {
        store(&mut code, address, value);
    }
    // K2GE scroll registers, then work RAM.
    for (address, value) in [
        (0x8032, 0x03),
        (0x8033, 0x02),
        (0x8034, 0x05),
        (0x8035, 0x01),
    ] {
        store(&mut code, address, value);
    }
    for n in 0..4 {
        store(&mut code, 0x4000 + n, 0xa0 + u8::try_from(n).unwrap());
    }
    code.extend_from_slice(&[0x00; 40]); // NOP
    let back = i8::try_from(-isize::try_from(code.len() - start + 2).unwrap())
        .expect("the loop fits a short jump");
    code.extend_from_slice(&[0x68, back.to_le_bytes()[0]]); // JR T,start
    code
}

/// The paired BIOS and cartridge images of the synthetic fixture.
fn images() -> (Vec<u8>, Vec<u8>) {
    let main = main_program();
    let mut bios = vec![0; BIOS_LEN];
    bios[..main.len()].copy_from_slice(&main);
    bios[0xff00..0xff04].copy_from_slice(&0xff_0000_u32.to_le_bytes());
    let mut cart = vec![0; 0x8_0000];
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040_u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU BENCH");
    (bios, cart)
}

fn sha1_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn model(workload: &str) -> Model {
    if workload == "ngp" {
        Model::Ngp
    } else {
        Model::Ngpc
    }
}

fn boot(workload: &str) -> Result<NgpSession, String> {
    let (bios, cart) = images();
    let system = System::ngp_testboot(model(workload), bios.into(), cart.into(), NonZeroU64::MIN)
        .map_err(|e| format!("fixture: {e:?}"))?;
    Ok(NgpSession::from_system(system))
}

/// Run one field with video and PCM delivery, as the frontend does. Returns
/// the output width.
fn field(session: &mut NgpSession) -> Result<u32, String> {
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    match session.run_frame(control, &mut out) {
        RunOutcome::FrameDone => {}
        RunOutcome::Stopped(reason) => {
            return Err(format!("machine stopped at {:?}", reason.cut));
        }
    }
    let VideoOut::Software(frame) = out.video else {
        return Err("missing software field".into());
    };
    std::hint::black_box(frame.pixels);
    Ok(frame.width)
}

fn run_fields(session: &mut NgpSession, fields: u32) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..fields {
        width = field(session)?;
    }
    Ok(width)
}

/// How a pass observes the interval.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Mode {
    /// No hooks: whole-run host instructions and time.
    Plain,
    /// Exclusive per-stage host instructions from the PMU.
    Counted,
    /// Exclusive per-stage wall time, sampled unless `--exhaustive`.
    Timing,
}

struct Pass {
    sample: Measurement,
    elapsed: Duration,
    width: u32,
    ticks: u64,
    state: u64,
    digests: Option<FrameDigests>,
}

/// Boot a fresh machine, warm it up and observe the next `--fields` fields.
fn pass(opts: &Options, mode: Mode) -> Result<Pass, String> {
    let mut session = boot(&opts.workload)?;
    run_fields(&mut session, opts.warmup)?;
    let start = session.cut().edge;
    let begin = Instant::now();
    let (width, sample) = match mode {
        Mode::Plain => performance::measure(!opts.wall_only, Stage::Presentation, |_| {
            run_fields(&mut session, opts.fields)
        }),
        Mode::Counted | Mode::Timing => {
            let run = |hooks| {
                session.set_profiling(Some(hooks));
                let result = run_fields(&mut session, opts.fields);
                session.set_profiling(None);
                result
            };
            if mode == Mode::Counted || opts.exhaustive {
                performance::measure(mode == Mode::Counted, Stage::Presentation, run)
            } else {
                performance::measure_sampled(Stage::Presentation, run)
            }
        }
    };
    let elapsed = begin.elapsed();
    Ok(Pass {
        sample,
        elapsed,
        width: width?,
        ticks: session.cut().edge - start,
        state: session.state_hash().map_err(|e| format!("{e:?}"))?,
        digests: session.digests(),
    })
}

pub fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    if opts.workload != "ngp" && opts.workload != "ngpc" {
        return Err(USAGE.into());
    }
    let plain = pass(opts, Mode::Plain)?;
    let counted = if opts.wall_only {
        None
    } else {
        Some(pass(opts, Mode::Counted)?)
    };
    let timing = pass(opts, Mode::Timing)?;
    for other in counted.iter().chain([&timing]) {
        if (other.state, other.digests, other.width, other.ticks)
            != (plain.state, plain.digests, plain.width, plain.ticks)
        {
            return Err("profiled replay diverged from plain Play".into());
        }
    }
    if counted
        .as_ref()
        .is_some_and(|counted| counted.sample.work != timing.sample.work)
    {
        return Err("work changed across identical replays".into());
    }
    let hz = NgpSession::ticks_per_second().get();
    let ticks = plain.ticks;
    let per_second =
        |count: u64| u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).unwrap();
    let mut sample = timing.sample;
    sample.instructions = counted.and_then(|counted| counted.sample.instructions);
    let fields = f64::from(opts.fields);
    let plain_instructions_per_second = plain
        .sample
        .instructions
        .map(|n| per_second(n[Stage::Presentation as usize]));
    let plain_ms_per_field =
        plain.sample.wall[Stage::Presentation as usize].as_secs_f64() * 1000. / fields;
    let profiled_ms_per_field = timing.elapsed.as_secs_f64() * 1000. / fields;
    println!(
        "Plain Play  {} host instr/emu s · {plain_ms_per_field:.3} ms/field",
        plain_instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string())
    );
    println!("Profiled Play (wall hooks)  {profiled_ms_per_field:.3} ms/field");
    let stages = stage_table(&sample, opts.fields, per_second, STAGES);
    let (bios, cart) = images();
    let report = Report {
        version: 1,
        target: format!("{}-{}", env::consts::ARCH, env::consts::OS),
        cpu,
        sha1: sha1_hex(&cart),
        firmware_sha1: Some(sha1_hex(&bios)),
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: plain.width,
        vdp_columns: 0,
        state: plain.state,
        plain_instructions_per_second,
        plain_ms_per_field,
        profiled_ms_per_field: Some(profiled_ms_per_field),
        stages,
    };
    println!(
        "{} fields after {} warm-up · {} · {} resolved pixels · cartridge SHA-1 {}",
        report.fields, report.warmup, opts.workload, report.width, report.sha1
    );
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_images_have_the_boot_contract_shape() {
        let (bios, cart) = images();
        assert_eq!(bios.len(), BIOS_LEN);
        assert_eq!(cart.len(), 0x8_0000);
        assert_eq!(bios[0xff00..0xff04], [0, 0, 0xff, 0]);
        let main = main_program();
        assert!(main.len() < 0xff00, "the program stays below the vector");
        // The program ends in the backward `JR T` of the loop.
        assert_eq!(main[main.len() - 2], 0x68);
        assert!(main[main.len() - 1] >= 0x80, "a backward displacement");
    }

    #[test]
    fn the_stage_rows_are_distinct() {
        let mut labels = std::collections::BTreeSet::new();
        for stage in STAGES {
            assert!(labels.insert(stage.label()), "{}", stage.label());
        }
    }

    #[test]
    fn profiling_preserves_every_field_and_reaches_every_stage_row() {
        for workload in ["ngpc", "ngp"] {
            let mut plain = boot(workload).unwrap();
            let mut profiled = boot(workload).unwrap();
            // Let the main program finish its setup and the Z80 start.
            run_fields(&mut plain, 4).unwrap();
            run_fields(&mut profiled, 4).unwrap();
            let mut work = [0_u64; performance::STAGES];
            for _ in 0..3 {
                field(&mut plain).unwrap();
                let ((), sample) = performance::measure_sampled(Stage::Presentation, |hooks| {
                    profiled.set_profiling(Some(hooks));
                    field(&mut profiled).unwrap();
                    profiled.set_profiling(None);
                });
                for (total, n) in work.iter_mut().zip(sample.work) {
                    *total += n;
                }
                assert!(plain.digests().is_some(), "{workload}");
                assert_eq!(plain.digests(), profiled.digests(), "{workload}");
                assert_eq!(plain.cut(), profiled.cut(), "{workload}");
                assert_eq!(
                    plain.state_hash().unwrap(),
                    profiled.state_hash().unwrap(),
                    "{workload}"
                );
            }
            for stage in [
                Stage::Tlcs900,
                Stage::Z80,
                Stage::K2geRender,
                Stage::T6w28,
                Stage::NgpMix,
                Stage::NgpMcu,
            ] {
                assert!(work[stage as usize] > 0, "{workload}: {}", stage.label());
            }
            // 152 visible lines per field, drawn once each.
            assert!(
                work[Stage::K2geRender as usize].abs_diff(3 * 152) <= 3,
                "{workload}: {}",
                work[Stage::K2geRender as usize]
            );
            // Four native visits feed each 48 kHz pair.
            assert!(
                work[Stage::T6w28 as usize].abs_diff(4 * work[Stage::NgpMix as usize]) <= 8,
                "{workload}"
            );
        }
    }
}
