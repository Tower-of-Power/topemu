// SPDX-License-Identifier: MPL-2.0
//! Authored Lynx sprite-chain workload, with LCD DMA, VID2 and 48 kHz PCM.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::{
    cartridge::lynx::{ResolveOptions, resolve},
    lynx::LynxConfig,
};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::performance::{self, Stage};
use top_session::{LynxInitialSaves, LynxSession};

use super::{Options, Report, Row, Sink, save_and_compare};

const LOAD: u16 = 0x0200;
const SCBS: u16 = 0x1000;
const SOURCE: u16 = 0x1800;
const VIDEO: u16 = 0x4000;

fn write(code: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
}

fn fixture() -> Vec<u8> {
    const ROWS: u16 = 56;
    const STRIDE: u16 = 17;

    let mut code = Vec::new();
    let [video_lo, video_hi] = VIDEO.to_le_bytes();
    for (address, value) in [
        (0xfc08, video_lo),
        (0xfc09, video_hi),
        (0xfd94, video_lo),
        (0xfd95, video_hi),
        (0xfda9, 0x0d),
        (0xfdb9, 0x8f),
        (0xfd20, 32),
        (0xfd23, 1),
        (0xfd24, 31),
        (0xfd25, 0x18),
        (0xfc90, 1),
    ] {
        write(&mut code, address, value);
    }
    let entry = LOAD + u16::try_from(code.len()).unwrap();
    let [scb_lo, scb_hi] = SCBS.to_le_bytes();
    for (address, value) in [
        (0xfc10, scb_lo),
        (0xfc11, scb_hi),
        (0xfd90, 0),
        (0xfc91, 1),
        (0xfd91, 0),
    ] {
        write(&mut code, address, value);
    }
    let [lo, hi] = entry.to_le_bytes();
    code.extend_from_slice(&[0x4c, lo, hi]);
    let end = SOURCE + ROWS * STRIDE + 1;
    code.resize(usize::from(end - LOAD), 0);
    for sprite in 0..24u16 {
        let address = SCBS + 16 * sprite;
        let next = if sprite == 23 { 0 } else { address + 16 };
        let [next_lo, next_hi] = next.to_le_bytes();
        let [source_lo, source_hi] = SOURCE.to_le_bytes();
        let x = u8::try_from(sprite % 8 * 18).unwrap();
        let y = u8::try_from(sprite / 8 * 20).unwrap();
        let scb = [
            0xc4, 0x98, 0x20, next_lo, next_hi, source_lo, source_hi, x, 0, y, 0, 0, 1, 0, 1,
        ];
        let offset = usize::from(address - LOAD);
        code[offset..offset + scb.len()].copy_from_slice(&scb);
    }
    for line in 0..ROWS {
        let offset = usize::from(SOURCE - LOAD + line * STRIDE);
        code[offset] = u8::try_from(STRIDE).unwrap();
        code[offset + 1..offset + usize::from(STRIDE)].fill(0x99);
    }
    let mut object = vec![0x80, 8];
    object.extend_from_slice(&LOAD.to_be_bytes());
    object.extend_from_slice(&u16::try_from(code.len() + 10).unwrap().to_be_bytes());
    object.extend_from_slice(b"BS93");
    object.extend(code);
    object
}

fn fields(session: &mut LynxSession, count: u32) -> Result<(), String> {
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
            return Err("Lynx benchmark stopped early.".into());
        }
        let VideoOut::Software(frame) = out.video else {
            return Err("Lynx benchmark produced no picture.".into());
        };
        black_box(frame.pixels);
        black_box(session.digests());
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only benchmark arithmetic.
pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let image = fixture();
    let cart = resolve(&image, ResolveOptions::default()).map_err(|error| format!("{error:?}"))?;
    let mut session = LynxSession::boot(
        &cart,
        LynxConfig::default(),
        None,
        LynxInitialSaves::default(),
        None,
        NonZeroU64::MIN,
    )
    .map_err(|error| format!("{error:?}"))?;
    fields(&mut session, opts.warmup)?;
    let start = session.cut().edge;
    let (result, meter) = performance::measure(!opts.wall_only, Stage::Presentation, |_| {
        fields(&mut session, opts.fields)
    });
    result?;
    let wall = meter.wall[Stage::Presentation as usize].as_secs_f64();
    let ticks = session.cut().edge - start;
    let hz = LynxSession::ticks_per_second().get();
    let simulated_seconds = ticks as f64 / hz as f64;
    let multiple = simulated_seconds / wall;
    let instructions = meter.instructions.map(|n| n[Stage::Presentation as usize]);
    let ips = instructions.map(|n| (n as f64 / simulated_seconds).round());
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ips = ips.map(|n| n as u64);
    let per_field = wall * 1000.0 / f64::from(opts.fields);
    println!(
        "lynx ticks={ticks} host_instructions={instructions:?} wall={wall:.6}s throughput={multiple:.2}x (target 10x)"
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: format!("{:x}", Sha1::digest(image)),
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
            "Lynx sprite chain and A/V".into(),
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
