// SPDX-License-Identifier: MPL-2.0
use std::{hint::black_box, io::Write as _};

use top_core::{Md, Play, RunOutcome as SystemOutcome, System, Time};
use top_host_api::{
    Effect, EffectSink, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
};
use top_session::{DacProfile, DacTable, NativeSession, Surface};

use crate::NullSink;

struct NoEffects;

impl top_host_api::AudioSink for NullSink {
    fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
        black_box(batch.frames);
    }
}

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

const CTL: RunControl = RunControl {
    video: false,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

#[allow(clippy::large_stack_arrays)] // Evaluated into static storage.
const fn palette() -> [u32; 16384] {
    let mut out = [0; 16384];
    let mut i = 0_usize;
    while i < out.len() {
        // Synthetic profile so the benchmark includes a populated lookup.
        let [a, b, ..] = i.to_le_bytes();
        out[i] = u32::from_be_bytes([0, a, b, a ^ b]);
        i += 1;
    }
    out
}

static TABLES: [DacTable; 1] = [DacTable {
    source: top_host_api::SourceId(0),
    colour_bits: 12,
    rgb: &palette(),
}];

pub const PROFILE: DacProfile = DacProfile {
    id: "benchmark/1",
    tables: &TABLES,
};

pub fn hold(system: System<Md>, seconds: u64, session: bool) {
    if session {
        use top_host_api::CoreSession as _;
        let mut session = NativeSession::new(system);
        measured(seconds, || {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut NullSink,
                effects: &mut NoEffects,
            };
            assert_eq!(session.run_frame(CTL, &mut out), RunOutcome::FrameDone);
            black_box(out.video);
            black_box(session.digests().expect("complete field"));
        });
    } else {
        let mut system = system;
        let mut recovery = system.slot();
        measured(seconds, || {
            let interval = system.predict_field().expect("predict full-sinks field");
            let cut = Time::md(interval.end);
            assert_eq!(
                system.run_with_sinks(&mut Play, cut, &mut recovery, &mut NullSink, &mut NullSink),
                SystemOutcome::Reached(cut),
            );
        });
    }
}

/// Q26 copies the same resolved frame into a fresh or recycled allocation.
/// Q52 compares Play at identical cuts with and without a held pause handle.
pub fn hold_runtime_cost(system: System<Md>, seconds: u64, mode: &str) {
    use top_host_api::CoreSession as _;
    let mut session = NativeSession::new(system);
    if mode.ends_with("-chunked") || mode.ends_with("-whole") {
        let handle = mode
            .ends_with("-chunked")
            .then(|| session.pause_handle().unwrap());
        measured(seconds, || {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut NullSink,
                effects: &mut NoEffects,
            };
            assert_eq!(session.run_frame(CTL, &mut out), RunOutcome::FrameDone);
            black_box(session.digests().unwrap());
        });
        drop(handle);
        return;
    }
    session.set_dac_profile(PROFILE);
    for _ in 0..60 {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut NullSink,
            effects: &mut NoEffects,
        };
        assert_eq!(session.run_frame(CTL, &mut out), RunOutcome::FrameDone);
    }
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut NullSink,
        effects: &mut NoEffects,
    };
    assert_eq!(
        session.run_frame(RunControl { video: true, ..CTL }, &mut out),
        RunOutcome::FrameDone
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("expected software frame")
    };
    let mut spare = top_gfx::OwnedFrame::from(frame);
    measured(seconds, || {
        if mode.ends_with("-refill") {
            spare.refill(black_box(frame));
            black_box(&spare);
        } else {
            black_box(top_gfx::OwnedFrame::from(black_box(frame)));
        }
    });
}

pub fn hold_resolver(mut system: System<Md>, seconds: u64, h40: bool) {
    use top_host_api::{CoreSession as _, Probe as _};
    let mut recovery = system.slot();
    // Let the synthetic full-machine cartridge select H40, then capture one
    // complete field before starting the resolver-only measurement.
    for _ in 0..60 {
        let target = Time::md(system.predict_field().unwrap().end);
        assert_eq!(
            system.run_with_sinks(
                &mut Play,
                target,
                &mut recovery,
                &mut NullSink,
                &mut NullSink
            ),
            SystemOutcome::Reached(target),
        );
    }
    let mut session = NativeSession::new(system);
    session.set_dac_profile(PROFILE);
    session.defer_video(None);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut NullSink,
        effects: &mut NoEffects,
    };
    assert_eq!(
        session.run_frame(RunControl { video: true, ..CTL }, &mut out),
        RunOutcome::FrameDone
    );
    assert_eq!(out.video, VideoOut::None);
    let captured = session.field().unwrap();
    assert!(captured.info.aligned && captured.info.complete);
    if h40 {
        assert!(
            [24, 27, 30]
                .iter()
                .all(|&p| captured.spans.iter().any(|span| span.period == p))
        );
    } else {
        assert!(captured.spans.iter().all(|span| span.period == 30));
    }
    let packet = session.sealed_video().unwrap();
    let mut surface = Surface::md();
    measured(seconds, || {
        black_box(black_box(&packet).resolve(&mut surface));
    });
}

fn measured(seconds: u64, mut field: impl FnMut()) {
    // Both paths start and stop on the same field cuts.
    for _ in 0..60 {
        field();
    }
    let wait = || {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).expect("read stdin");
    };
    println!("READY {}", std::process::id());
    std::io::stdout().flush().expect("flush stdout");
    wait();
    for _ in 0..60 * seconds {
        field();
    }
    println!("DONE");
    std::io::stdout().flush().expect("flush stdout");
    wait();
}

/// F14 capture cost with compression and field execution outside the timer.
pub fn measure_rewind(system: System<Md>) {
    use std::time::Instant;
    use top_host_api::CoreSession as _;

    const WARM: usize = 60;
    const SAMPLES: usize = 240;
    let mut session = NativeSession::new(system);
    assert!(session.enable_rewind(32 * 1024 * 1024));
    let full_size = session.positional_len();
    let mut elapsed = Vec::with_capacity(SAMPLES);
    let mut total_bytes = 0;
    let mut keys = 0;
    for field in 0..WARM + SAMPLES {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut NullSink,
            effects: &mut NoEffects,
        };
        assert_eq!(session.run_frame(CTL, &mut out), RunOutcome::FrameDone);
        let start = Instant::now();
        let capture = session.capture_rewind().unwrap().unwrap();
        let cost = start.elapsed();
        if field >= WARM {
            elapsed.push(cost);
            total_bytes += capture.bytes().len();
            keys += usize::from(capture.bytes().len() == full_size);
        }
        if let Some(result) = capture.compress() {
            assert!(session.accept_rewind(result));
        }
    }
    elapsed.sort_unstable();
    println!(
        "{SAMPLES} captures ({keys} keyframes, {full_size} bytes each), {total_bytes} bytes before compression"
    );
    println!(
        "capture p50 {:?}, p99 {:?}, max {:?}",
        elapsed[(SAMPLES - 1) / 2],
        elapsed[(SAMPLES * 99).div_ceil(100) - 1],
        elapsed[SAMPLES - 1],
    );
}
