// SPDX-License-Identifier: MPL-2.0
//! Retained Atari 7800 fields with synthetic MARIA DMA, banked ROM and TIA sound.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use top_core::a7800::Config;
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::performance::{self, Stage};
use top_session::A7800Session;

use super::{Options, Report, Row, Sink, save_and_compare};

fn fields(session: &mut A7800Session, count: u32) -> Result<(), String> {
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..count {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if session.run_frame(ctl, &mut out) != RunOutcome::FrameDone {
            return Err(format!(
                "Atari 7800 benchmark stopped: {:?}",
                session.last_board_stop()
            ));
        }
        let VideoOut::Software(frame) = out.video else {
            return Err("Atari 7800 benchmark did not produce video".into());
        };
        black_box(frame.pixels);
        black_box(session.digests().ok_or("missing Atari 7800 field digest")?);
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only reporting of measured performance.
pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let mut session = A7800Session::dma_fixture(Config::default(), NonZeroU64::MIN)
        .map_err(|error| error.to_string())?;
    fields(&mut session, opts.warmup)?;
    let start = session.cut().edge;
    let (result, meter) = performance::measure(!opts.wall_only, Stage::Presentation, |_| {
        fields(&mut session, opts.fields)
    });
    result?;
    let wall = meter.wall[Stage::Presentation as usize].as_secs_f64();
    let ticks = session.cut().edge - start;
    let hz = session.ticks_per_second();
    let emulated_seconds = ticks as f64 / hz as f64;
    let multiple = emulated_seconds / wall;
    let instructions = meter.instructions.map(|n| n[Stage::Presentation as usize]);
    let ips = instructions
        .map(|n| (u128::from(n) * u128::from(hz)) / u128::from(ticks))
        .and_then(|n| u64::try_from(n).ok());
    let per_field = wall * 1000.0 / f64::from(opts.fields);
    let host = std::process::Command::new("hostname")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok());
    let host = host.as_deref().map_or("unknown", str::trim);
    println!(
        "a7800-dma host={host} thread=main cpu={cpu:?} ticks={ticks} host_instructions={instructions:?} wall={wall:.6}s throughput={multiple:.2}x (target 10x)"
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: format!("{:x}", sha1::Sha1::digest(b"A780 DMA fixture v1")),
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: session.av_info().width,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: ips,
        plain_ms_per_field: per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(
            "Atari 7800 MARIA DMA and A/V".into(),
            Row {
                instructions_per_second: ips,
                host_instructions: instructions,
                work: ticks,
                milliseconds_per_field: per_field,
                budget: None,
            },
        )]),
    };
    save_and_compare(&report, opts)
}

use sha1::Digest as _;
