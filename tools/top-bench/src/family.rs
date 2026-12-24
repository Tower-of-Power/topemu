// SPDX-License-Identifier: MPL-2.0
//! Retained frames of a declared family, with a cartridge of the corpus.

use std::{collections::BTreeMap, hint::black_box, path::Path};

use top_content::Family;
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::{
    performance::{self, Stage},
    tool::{self, Frame},
};

use super::{Options, Report, Row, Sink, cartridge, save_and_compare};

/// Nothing is digested here: the time is the session's alone.
fn frames(session: &mut dyn CoreSession, count: u32) -> Result<(), String> {
    let control = RunControl {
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
        if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut out) {
            return Err(format!("machine stopped at {}", reason.cut.edge));
        }
        black_box(&out.video);
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only reporting of measured performance.
pub(super) fn run(family: Family, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let image = cartridge(&opts.workload)?;
    let firmware = opts.firmware.as_deref().unwrap_or(Path::new(""));
    let start = tool::prepare(family, &image, firmware).map_err(|error| error.to_string())?;
    let mut session = start.session().map_err(|error| error.to_string())?;
    let session = session.as_mut();
    frames(session, opts.warmup)?;
    let info = session.av_info();
    let (result, meter) = performance::measure(!opts.wall_only, Stage::Presentation, |_| {
        frames(session, opts.fields)
    });
    result?;
    // One more frame, outside the measurement, tells two runs apart.
    let after = tool::run_frame(session, &Frame::default())?;
    let state = after.picture.unwrap_or(after.sound);
    let wall = meter.wall[Stage::Presentation as usize].as_secs_f64();
    // A session has no clock to read here. In units of one second divided by
    // the numerator, a frame has the length of the denominator.
    let hz = info.fps.numerator;
    let ticks = u64::from(opts.fields) * info.fps.denominator.get();
    let instructions = meter.instructions.map(|n| n[Stage::Presentation as usize]);
    let ips = instructions
        .map(|n| u128::from(n) * u128::from(hz) / u128::from(ticks))
        .and_then(|n| u64::try_from(n).ok());
    let per_field = wall * 1000. / f64::from(opts.fields);
    let key = family.key();
    println!(
        "{key} cpu={cpu:?} frames={} host_instructions={instructions:?} wall={wall:.6}s throughput={:.2}x",
        opts.fields,
        ticks as f64 / hz as f64 / wall,
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: format!("{:x}", sha1::Sha1::digest(&image)),
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: info.width,
        vdp_columns: 0,
        state: u64::from_be_bytes(state[..8].try_into().expect("eight bytes")),
        plain_instructions_per_second: ips,
        plain_ms_per_field: per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(
            format!("{key} machine and A/V"),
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
