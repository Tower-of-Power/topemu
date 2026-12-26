// SPDX-License-Identifier: MPL-2.0
//! Retained frames of a declared family or a project-authored Channel F program.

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

pub(super) fn run(family: Family, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let image = cartridge(&opts.workload)?;
    let firmware = opts.firmware.as_deref().unwrap_or(Path::new(""));
    let start = tool::prepare(family, &image, firmware).map_err(|error| error.to_string())?;
    let mut session = start.session().map_err(|error| error.to_string())?;
    measure(family, session.as_mut(), &image, opts, cpu)
}

/// Draw and erase diagonals. The low seven counter bits drive the column,
/// the low six the row. After writing the column, set bit 6 so bit 7 selects
/// foreground with tone 1 or background with tone 3. Neither pass mutes
/// the speaker. Hold the latches for at least one whole line per dot.
const PROGRAM: &[u8] = &[
    0x43, 0x1f, 0x53, // loop: LR A,3, INC, LR 3,A
    0xb4, 0x22, 0x40, // OUTS 4, OI $40
    0xb5, 0xb1, // OUTS 5, OUTS 1
    0x20, 0x20, 0xb0, 0x70, 0xb0, // raise and release the strobe
    0x78, 0x51, 0x31, 0x94, 0xfe, // LIS 8, LR 1,A, DS 1, BNZ back to DS
    0x29, 0x00, 0x00, // JMP loop
];

fn console() -> Result<top_session::ChannelFSession, String> {
    use top_core::channelf::{Firmware, Model};
    use top_session::channelf::{ChannelFBoot, ChannelFSession};

    let boot = ChannelFBoot {
        model: Model::FirstNtsc,
        firmware: Firmware::authored(PROGRAM),
        cartridge: None,
    };
    ChannelFSession::boot(boot, std::num::NonZeroU64::MIN)
        .map_err(|error| format!("Channel F benchmark launch: {error:?}"))
}

pub(super) fn channelf(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    measure(Family::Channelf, &mut console()?, PROGRAM, opts, cpu)
}

#[allow(clippy::cast_precision_loss)] // Host-only reporting of measured performance.
fn measure(
    family: Family,
    session: &mut dyn CoreSession,
    image: &[u8],
    opts: &Options,
    cpu: Option<usize>,
) -> Result<(), String> {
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
        sha1: format!("{:x}", sha1::Sha1::digest(image)),
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: info.width,
        vdp_columns: 0,
        state: tool::short(&state),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channelf_synthetic_workload_repeats_video_sound_and_state() {
        let sample = || {
            let mut session = console().unwrap();
            frames(&mut session, 4).unwrap();
            // Three fields cover a full counter cycle, including the erase pass.
            let mut last = Frame::default();
            let captured = [5, 6, 7].map(|field| {
                let frame = tool::run_frame(&mut session, &last).unwrap();
                assert!(frame.visible, "uniform picture in field {field}");
                assert!(frame.peak > 0, "silent field {field}");
                assert_eq!(session.cut().edge, field * 2_661_120);
                last = frame;
                frame
            });
            assert_ne!(captured[0].picture, captured[1].picture);
            (captured, session.state_hash().unwrap())
        };
        assert_eq!(sample(), sample());
    }
}
