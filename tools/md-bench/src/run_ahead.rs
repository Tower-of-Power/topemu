// SPDX-License-Identifier: MPL-2.0
use std::{
    hint::black_box,
    num::NonZeroU8,
    time::{Duration, Instant},
};

use top_core::{Md, System};
use top_host_api::{
    CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
};
use top_session::{EffectJournal, NativeSession, Surface};

use crate::{NullSink, session::PROFILE};

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

pub fn measure(system: System<Md>, depth: u8, fields: usize) {
    const WARMUP: usize = 60;
    assert!(fields > 0);
    let mut session = NativeSession::new(system);
    let _pause = session.pause_handle().unwrap();
    session.set_dac_profile(PROFILE);
    let mut journal = EffectJournal::default();
    let mut surface = Surface::md();
    let mut spare = None;
    let mut core = Vec::with_capacity(fields);
    let mut total = Vec::with_capacity(fields);
    let fps = session.av_info().fps;
    let numerator = u32::try_from(fps.numerator).unwrap();
    let denominator = u32::try_from(fps.denominator.get()).unwrap();
    let interval = 1000. * f64::from(denominator) / f64::from(numerator);
    for index in 0..WARMUP + fields {
        let start = Instant::now();
        session.defer_video(spare.take());
        session
            .sample_pad(0, if index % 2 == 0 { 0 } else { 1 << 1 })
            .unwrap();
        let outcome = session.run_native_field(
            NonZeroU8::new(depth),
            &mut journal,
            index as u64,
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut NullSink,
                effects: &mut NoEffects,
            },
        );
        assert_eq!(outcome, RunOutcome::FrameDone);
        let packet = if depth == 0 {
            session.sealed_video().expect("retained picture")
        } else {
            session.predicted_video().expect("predicted picture").0
        };
        let advance = start.elapsed();
        black_box(packet.resolve(&mut surface));
        let end_to_end = start.elapsed();
        spare = Some(packet);
        if index >= WARMUP {
            core.push(advance);
            total.push(end_to_end);
        }
    }

    println!("N={depth}, {fields} measured fields, display interval {interval:.3} ms");
    print_times("core", &mut core);
    print_times("core + headless resolve", &mut total);
}

fn print_times(label: &str, values: &mut [Duration]) {
    values.sort_unstable();
    let ms =
        |percent: usize| values[(values.len() * percent).div_ceil(100) - 1].as_secs_f64() * 1000.;
    println!(
        "  {label}: p50 {:.3} ms, p99 {:.3} ms, worst {:.3} ms",
        ms(50),
        ms(99),
        ms(100)
    );
}
