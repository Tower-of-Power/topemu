// SPDX-License-Identifier: MPL-2.0
use super::{Options, Report, Row, Sink, save_and_compare};
use sha1::{Digest, Sha1};
use std::{collections::BTreeMap, env, hint::black_box, num::NonZeroU64};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::{
    gb::launch_headless,
    performance::{self, Stage},
};
use top_session::GbSession;

const TARGET: f64 = 20.0;
// A synthetic JP $0100 loop, starting at deterministic handover with IRQs
// disabled. Every instruction retires in four normal-speed M-cycles.
const INSN_TICKS: u64 = 4 * 16;
const WIDTH: u32 = 160;

pub(super) fn cartridge() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x00, 0x01]);
    // ROM-only, 32 KiB, no cartridge RAM. Calculate the header complement.
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    rom
}

fn fields(session: &mut GbSession, count: u32) -> Result<(), String> {
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..count {
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if session.run_frame(ctl, &mut output) != RunOutcome::FrameDone {
            return Err("Game Boy benchmark did not complete its frame".into());
        }
        let VideoOut::Software(frame) = output.video else {
            return Err("Game Boy benchmark did not produce software video".into());
        };
        black_box(frame.pixels);
    }
    Ok(())
}

pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rom = cartridge();
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let mut session = launch_headless(rom, None, NonZeroU64::MIN)?;
    fields(&mut session, opts.warmup)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (result, sample) =
        performance::measure(!opts.wall_only, root, |_| fields(&mut session, opts.fields));
    result?;
    let end = session.cut().edge;
    let ticks = end - start;
    let hz = GbSession::ticks_per_second().get();
    // Retirement at a cut is still pending. Subtract the counts strictly
    // before each endpoint to count exactly the instructions in the window.
    let retired = end.saturating_sub(1) / INSN_TICKS - start.saturating_sub(1) / INSN_TICKS;
    let wall = sample.wall[root as usize].as_secs_f64();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let normalized = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    #[allow(clippy::cast_precision_loss)]
    let throughput = ticks as f64 / hz as f64 / wall;
    println!(
        "Game Boy: {retired} SM83 instructions retired, {throughput:.2}× real time (target {TARGET:.0}×)"
    );
    let milliseconds_per_field = wall * 1000.0 / f64::from(opts.fields);
    let row = Row {
        instructions_per_second: normalized,
        host_instructions,
        work: retired,
        milliseconds_per_field,
        budget: None,
    };
    let report = Report {
        version: 1,
        target: format!("{}-{}", env::consts::ARCH, env::consts::OS),
        cpu,
        sha1,
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: WIDTH,
        vdp_columns: 0,
        state: session
            .state_hash()
            .map_err(|error| format!("Game Boy state: {error:?}"))?,
        plain_instructions_per_second: normalized,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([("game-boy-session".into(), row)]),
    };
    save_and_compare(&report, opts)
}
