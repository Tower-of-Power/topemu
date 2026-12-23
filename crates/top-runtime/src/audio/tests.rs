// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use super::*;
use crate::pacing::{Pacer, SpeedMeter};

const RATE: NonZeroU32 = NonZeroU32::new(48_000).unwrap();
const SOURCE_RATE: Ratio = Ratio {
    numerator: 48_000,
    denominator: NonZeroU64::MIN,
};

fn pcm(rate: Ratio, frames: &[StereoFrame]) -> PcmQueue {
    let mut pcm = PcmQueue::default();
    pcm.push(PcmBatch {
        first: 0,
        rate,
        frames,
    });
    pcm
}

#[test]
fn ten_virtual_minutes_with_device_clock_error() {
    for ppm in [-3000, 3000] {
        let config = AudioConfig::default();
        let mut audio = Audio::new(
            Box::new(NullAudioDevice::new(RATE, ppm)),
            config,
            AudioFamily::Sega8Bit,
        );
        audio.discontinuity(false);
        let pcm = pcm(SOURCE_RATE, &[[4000, -3000]; 800]);
        let mut min = usize::MAX;
        let mut max = 0;
        for field in 0..=600 * 60 {
            let time = Duration::from_nanos(field * 1_000_000_000 / 60);
            audio.poll(time);
            let before = audio.status();
            audio.observe_speed(time, Some(1.0), false, &PcmQueue::default());
            audio.submit(Some(1.0), &pcm);
            let after = audio.status();
            if before.primed {
                min = min.min(before.fill);
                max = max.max(after.fill);
            }
            assert_eq!(after.band, AudioBand::Dynamic);
        }
        let status = audio.status();
        assert_eq!(status.underruns, 0, "{ppm} ppm");
        assert!(
            status.primed && min > 0 && max < status.capacity,
            "{ppm} ppm: {min}..{max}"
        );
    }
}

fn with_target(
    rate: NonZeroU32,
    target: AudioBufferTarget,
    buffer_frames: u32,
) -> (Audio, AudioOutput) {
    let config = AudioConfig {
        buffer_target: target,
        ..AudioConfig::default()
    };
    let mut audio = Audio::new(
        Box::new(NullAudioDevice::new(rate, 0).with_buffer_frames(buffer_frames)),
        config,
        AudioFamily::MegaDrive,
    );
    // Drive the consumer directly to vary callback sizes.
    let output = AudioOutput::new(
        audio.ring.clone(),
        rate,
        config.output,
        AudioFamily::MegaDrive,
    );
    audio.discontinuity(false);
    (audio, output)
}

const MAX_PULL: usize = 256;

fn simulated_fill(
    rate: NonZeroU32,
    field_hz: u64,
    ppm: i32,
    target: AudioBufferTarget,
) -> (u32, u64) {
    const SECOND: u64 = 1_000_000_000;
    const WARM: u64 = 30 * SECOND;
    const END: u64 = 60 * SECOND;
    const PULLS: [usize; 4] = [113, 251, 169, 239];
    let (mut audio, mut output) = with_target(rate, target, u32::try_from(MAX_PULL).unwrap());
    let source_len = usize::try_from(SOURCE_RATE.numerator / field_hz).unwrap();
    let source = [[1500, -1500]; 960];
    let source = &source[..source_len];
    let pcm = pcm(SOURCE_RATE, source);
    let mut heard = [[0; 2]; MAX_PULL];
    let clock_scale = u64::try_from(1_000_000 + ppm).unwrap();
    let callback_ns = |frames| {
        u64::try_from(
            (u128::from(frames) * u128::from(SECOND) * 1_000_000)
                / (u128::from(rate.get()) * u128::from(clock_scale)),
        )
        .unwrap()
    };
    let mut pull = 0;
    let mut frames = u64::try_from(PULLS[pull]).unwrap();
    let mut last = 0_u64;
    let mut fill_ns = 0;
    let mut primed_at = None;
    let mut account = |now: u64, fill: usize| {
        fill_ns += now.saturating_sub(last.max(WARM)) * u64::try_from(fill).unwrap();
        last = now;
    };
    for field in 0..=60 * field_hz {
        let now = field * SECOND / field_hz;
        while callback_ns(frames) <= now {
            account(callback_ns(frames), audio.ring.fill());
            output.pull(&mut heard[..PULLS[pull]]);
            pull = (pull + 1) % PULLS.len();
            frames += u64::try_from(PULLS[pull]).unwrap();
        }
        account(now, audio.ring.fill());
        audio.observe_speed(
            Duration::from_nanos(now),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        audio.submit(Some(1.0), &pcm);
        if audio.status().primed {
            primed_at.get_or_insert(now);
        }
        assert!(audio.correction.abs() <= 0.005 + f64::EPSILON);
    }
    let status = audio.status();
    assert_eq!(status.underruns, 0);
    assert_eq!(status.fallback, None);
    assert_eq!(pcm.frames.as_slice(), source);
    assert_eq!(
        status.capacity,
        target_frames(rate, AudioBufferTarget::Ms60) * 2
    );
    (
        u32::try_from(fill_ns / (END - WARM)).unwrap(),
        primed_at.unwrap(),
    )
}

#[test]
fn time_weighted_fill_is_centered_across_rates_cadences_and_clock_drift() {
    for rate in [44_100, 48_000].map(|hz| NonZeroU32::new(hz).unwrap()) {
        for field_hz in [50, 60] {
            for ppm in [-3000, 3000] {
                let target = AudioBufferTarget::Ms60;
                let (fill, _) = simulated_fill(rate, field_hz, ppm, target);
                // A proportional controller needs a steady offset to cancel
                // the clock error. Discrete pulls add up to one quantum of
                // uncertainty to the continuous-drain model.
                let expected =
                    frames_as_f64(target_frames(rate, target)) * (1.0 - f64::from(ppm) / 12_000.0);
                assert!(
                    (f64::from(fill) - expected).abs() <= frames_as_f64(MAX_PULL),
                    "{rate} Hz, {field_hz} fields/s, {ppm} ppm: {fill} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn shorter_targets_reduce_average_fill_and_priming_time_at_fixed_capacity() {
    let [long, medium, short] =
        AudioBufferTarget::ALL.map(|target| simulated_fill(RATE, 60, 0, target));
    assert!(long.0 > medium.0 && medium.0 > short.0);
    assert!(long.1 > medium.1 && medium.1 > short.1);
}

#[test]
fn expected_output_counts_each_rate_and_ignores_empty_and_zero_rate_batches() {
    let fractional = Ratio {
        numerator: 48_000_000,
        denominator: NonZeroU64::new(1001).unwrap(),
    };
    let stopped = Ratio {
        numerator: 0,
        ..SOURCE_RATE
    };
    let mut queue = pcm(SOURCE_RATE, &[[1, -1]; 123]);
    for (rate, frames) in [
        (fractional, &[[2, -2]; 257][..]),
        (SOURCE_RATE, &[][..]),
        (stopped, &[[3, -3]; 99][..]),
        (SOURCE_RATE, &[[4, -4]; 43][..]),
    ] {
        queue.push(PcmBatch {
            first: 0,
            rate,
            frames,
        });
    }
    let expected = (123.0 + 257.0 * 1.001 + 43.0) / 0.75;
    assert!((queue.expected_output(RATE, 0.75) - expected).abs() < 1e-9);
    assert!(queue.expected_output(RATE, 0.0).abs() < f64::EPSILON);
    assert!(PcmQueue::default().expected_output(RATE, 1.0).abs() < f64::EPSILON);
}

#[test]
fn priming_and_large_writes_stay_bounded() {
    let (mut audio, mut output) = with_target(RATE, AudioBufferTarget::Ms30, 256);
    let field = pcm(SOURCE_RATE, &[[1500, -1500]; 800]);
    let mut heard = [[1; 2]; 256];
    audio.submit(Some(1.0), &field);
    assert!(!audio.status().primed);
    assert!(audio.correction.abs() <= 0.005);
    output.pull(&mut heard);
    assert_eq!(heard, [[0; 2]; 256]);
    assert_eq!(audio.status().underruns, 0);
    audio.submit(Some(1.0), &field);
    assert!(audio.status().primed);
    assert!(audio.correction.abs() <= 0.005);

    let long_frames = vec![[-1500, 1500]; 6000];
    let long = pcm(SOURCE_RATE, &long_frames);
    audio.submit(Some(1.0), &long);
    let capacity = audio.status().capacity;
    output.pull(&mut heard);
    assert_eq!(audio.status().fill, capacity - heard.len());
    audio.submit(Some(1.0), &long);
    assert_eq!(audio.status().fill, capacity);

    audio.pause_after_pending();
    audio.submit(Some(1.0), &field);
    assert_eq!(audio.status().band, AudioBand::Muted);
    assert_eq!(audio.status().fill, capacity);
    assert!(audio.resume_after_user_pause(false));
    assert!(audio.status().primed);
    audio.observe_speed(Duration::ZERO, Some(2.0), true, &PcmQueue::default());
    assert_eq!(audio.status().band, AudioBand::SpeedingUp);
    audio.observe_speed(
        Duration::from_millis(1),
        Some(0.75),
        false,
        &PcmQueue::default(),
    );
    // The queue is full, so one slow reading is no reason to change the pitch.
    assert_eq!(audio.status().band, AudioBand::Dynamic);
}

#[test]
fn device_buffer_validation_preserves_the_request_and_ring_on_live_switching() {
    use AudioBufferTarget::{Ms30, Ms40, Ms60};
    use AudioTargetFallback::DeviceBufferTooLarge;

    for (buffer_frames, effective) in [(256, Ms30), (1024, Ms40), (2048, Ms60), (u32::MAX, Ms60)] {
        let (mut audio, _) = with_target(RATE, Ms30, buffer_frames);
        let status = audio.status();
        assert_eq!(status.device_buffer_frames, Some(buffer_frames));
        assert_eq!(status.requested_target_ms, Ms30.ms());
        assert_eq!(status.effective_target_ms, effective.ms());
        assert_eq!(
            status.fallback,
            (effective != Ms30).then_some(DeviceBufferTooLarge)
        );
        audio.submit(Some(1.0), &pcm(SOURCE_RATE, &[[1, -1]; 3000]));
        assert!(audio.status().primed);
        let ring = audio.ring.clone();
        let fill = audio.status().fill;
        audio.set_buffer_target(Ms60);
        assert_eq!(audio.status().fallback, None);
        audio.set_buffer_target(Ms30);
        assert!(Arc::ptr_eq(&ring, &audio.ring));
        assert_eq!(audio.status().fill, fill);
        assert!(audio.status().primed);
        assert_eq!(audio.status().effective_target_ms, effective.ms());
    }
}

fn short_pulls(audio: &Audio, output: &mut AudioOutput, count: u64) {
    output.discard_pending();
    let mut heard = [[0; 2]; 1];
    let before = audio.status().underruns;
    for _ in 0..count {
        output.pull(&mut heard);
    }
    assert_eq!(audio.status().underruns, before + count);
}

#[test]
fn underrun_recovery_steps_up_and_returns_one_tier_per_clean_interval() {
    use AudioBufferTarget::Ms30;
    use AudioTargetFallback::{DeviceBufferTooLarge, RecurrentUnderruns};

    for (pull, validated) in [(256, 30), (1024, 40)] {
        let (mut audio, mut output) = with_target(RATE, Ms30, pull);
        audio.submit(Some(1.0), &pcm(SOURCE_RATE, &[[1, -1]; 3000]));
        short_pulls(&audio, &mut output, 2);
        audio.observe_speed(Duration::ZERO, Some(1.0), false, &PcmQueue::default());
        short_pulls(&audio, &mut output, 1);
        audio.observe_speed(
            Duration::from_secs(3),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        assert_eq!(audio.status().effective_target_ms, validated);
        short_pulls(&audio, &mut output, 2);
        audio.observe_speed(
            Duration::from_secs(4),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        assert_eq!(
            audio.status().effective_target_ms,
            if validated == 30 { 40 } else { 60 }
        );
        assert_eq!(audio.status().fallback, Some(RecurrentUnderruns));

        short_pulls(&audio, &mut output, 3);
        audio.observe_speed(
            Duration::from_secs(5),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        assert_eq!(audio.status().effective_target_ms, 60);
        audio.observe_speed(
            Duration::from_secs(6),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        audio.observe_speed(
            Duration::from_secs(35),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        assert_eq!(audio.status().effective_target_ms, 60);
        audio.observe_speed(
            Duration::from_secs(36),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        assert_eq!(audio.status().effective_target_ms, 40);
        audio.observe_speed(
            Duration::from_secs(66),
            Some(1.0),
            false,
            &PcmQueue::default(),
        );
        assert_eq!(audio.status().effective_target_ms, validated);
        assert_eq!(audio.status().requested_target_ms, 30);
        assert_eq!(
            audio.status().fallback,
            (validated == 40).then_some(DeviceBufferTooLarge)
        );
    }
}

#[test]
fn pauses_and_non_dynamic_bands_clear_clean_time_and_suspend_resets_the_window() {
    let (mut audio, mut output) = with_target(RATE, AudioBufferTarget::Ms30, 256);
    let block = pcm(SOURCE_RATE, &[[1, -1]; 3000]);
    audio.submit(Some(1.0), &block);
    short_pulls(&audio, &mut output, 3);
    audio.observe_speed(Duration::ZERO, Some(1.0), false, &PcmQueue::default());
    assert_eq!(audio.status().effective_target_ms, 40);
    audio.observe_speed(
        Duration::from_secs(1),
        Some(1.0),
        false,
        &PcmQueue::default(),
    );
    audio.pause_after_pending();
    assert!(audio.resume_after_user_pause(false));
    assert!(!audio.status().primed);
    audio.submit(Some(1.0), &block);
    short_pulls(&audio, &mut output, 3);
    audio.observe_speed(
        Duration::from_secs(31),
        Some(2.0),
        true,
        &PcmQueue::default(),
    );
    audio.observe_speed(
        Duration::from_secs(32),
        Some(1.0),
        false,
        &PcmQueue::default(),
    );
    assert_eq!(audio.status().effective_target_ms, 40);
    short_pulls(&audio, &mut output, 2);
    audio.observe_speed(
        Duration::from_secs(33),
        Some(1.0),
        false,
        &PcmQueue::default(),
    );

    audio.discontinuity(true);
    audio.submit(Some(1.0), &block);
    assert_eq!(audio.status().fill, 0);
    audio.discontinuity(false);
    audio.submit(Some(1.0), &block);
    short_pulls(&audio, &mut output, 1);
    audio.observe_speed(
        Duration::from_secs(34),
        Some(1.0),
        false,
        &PcmQueue::default(),
    );
    assert_eq!(audio.status().effective_target_ms, 40);
    audio.observe_speed(
        Duration::from_secs(35),
        Some(1.0),
        false,
        &PcmQueue::default(),
    );
    audio.observe_speed(
        Duration::from_secs(65),
        Some(1.0),
        false,
        &PcmQueue::default(),
    );
    assert_eq!(audio.status().effective_target_ms, 30);
}

#[test]
fn slowdown_applies_immediately_and_recovery_requires_a_continuous_hold() {
    use AudioBand::{Dynamic, PitchChanging, Recovering};
    let settings = AudioConfig::default();
    let mut audio = Audio::new(
        Box::<NullAudioDevice>::default(),
        settings,
        AudioFamily::Sega8Bit,
    );
    let mut time = Duration::ZERO;
    let tick = Duration::from_millis(1);
    let almost = settings
        .hold
        .checked_sub(tick)
        .expect("the default hold is longer than one test tick");
    let mut check = |speed, advance, expected| {
        time += advance;
        audio.observe_speed(time, Some(speed), false, &PcmQueue::default());
        assert_eq!(audio.status().band, expected, "{time:?}, {speed}");
    };
    check(0.995, tick, Dynamic);
    check(0.994_999, tick, PitchChanging);
    check(0.50, settings.hold, PitchChanging);
    check(0.001, settings.hold, PitchChanging);
    check(0.995, tick, Recovering);
    check(0.995, almost, Recovering);
    check(0.80, tick, PitchChanging);
    check(0.995, tick, Recovering);
    check(0.995, almost, Recovering);
    check(0.995, tick, Dynamic);
}

/// Frames per device pull to try.
const PULL_SIZES: [u32; 3] = [256, 512, 1024];

/// What the core thread does after each field, on virtual time: pacer, speed
/// meter, band and queue, with a device that drains it `pull` frames at a time.
struct Loop {
    audio: Audio,
    output: AudioOutput,
    pull: Vec<StereoFrame>,
    pulls: u32,
    pacer: Pacer,
    speed: SpeedMeter,
    pcm: PcmQueue,
    now: Duration,
    edge: u64,
    band_changes: u32,
}

impl Loop {
    const HZ: Ratio = Ratio {
        numerator: 60_000,
        denominator: NonZeroU64::new(1001).unwrap(),
    };

    fn new(pull: u32) -> Self {
        let (audio, output) = with_target(RATE, AudioBufferTarget::Ms60, pull);
        let mut speed = SpeedMeter::default();
        speed.reset(Duration::ZERO, 0);
        Self {
            audio,
            output,
            pull: vec![[0; 2]; usize::try_from(pull).unwrap()],
            pulls: 0,
            pacer: Pacer::new(Duration::ZERO, 0, Self::HZ),
            speed,
            pcm: pcm(SOURCE_RATE, &[[4000, -3000]; 801]),
            now: Duration::ZERO,
            edge: 0,
            band_changes: 0,
        }
    }

    fn field(&mut self, cost: Duration) {
        self.now = self.now.max(self.pacer.due(self.edge)) + cost;
        self.edge += 1;
        let period = Duration::from_secs(1) * u32::try_from(self.pull.len()).unwrap() / RATE.get();
        while period * (self.pulls + 1) <= self.now {
            self.output.pull(&mut self.pull);
            self.pulls += 1;
        }
        let speed = Some(self.speed.sample(self.now, self.edge, Self::HZ));
        self.pacer.after_run(self.now, self.edge);
        let before = self.audio.band;
        self.audio.observe_speed(self.now, speed, false, &self.pcm);
        self.band_changes += u32::from(self.audio.band != before);
        self.audio.submit(speed, &self.pcm);
    }
}

fn ms(tenths: u64) -> Duration {
    Duration::from_micros(tenths * 100)
}

/// Costs shaped like a disc game that holds full speed: most fields take 8 to
/// 13 ms, about one in nine takes longer than a field, never two in a row.
fn uneven_cost(field: u64) -> Duration {
    ms(match field % 26 {
        3 => 215,
        11 => 188,
        20 => 241,
        n => 80 + n * 7 % 50,
    })
}

#[test]
fn uneven_fields_at_full_speed_never_move_the_band_or_drop_audio() {
    for pull in PULL_SIZES {
        let mut play = Loop::new(pull);
        let mut lowest = f64::INFINITY;
        for field in 0..60 * 60 {
            play.field(uneven_cost(field));
            if field > 60 {
                let speed = play.speed.sample(play.now, play.edge, Loop::HZ);
                lowest = lowest.min(speed);
            }
            assert!(play.audio.correction.abs() < 0.003, "{pull}, field {field}");
        }
        // The trace does cross the threshold, so the band had a reason to move.
        assert!(lowest < play.audio.config.dynamic_threshold, "{lowest}");
        let status = play.audio.status();
        assert_eq!(play.band_changes, 0, "{pull}");
        assert_eq!((status.dropped, status.underruns), (0, 0), "{pull}");
    }
}

#[test]
fn one_late_field_changes_nothing() {
    for pull in PULL_SIZES {
        for late in [300, 400, 500] {
            let mut play = Loop::new(pull);
            for field in 0..600 {
                play.field(ms(if field == 300 { late } else { 110 }));
                assert_eq!(play.audio.band, AudioBand::Dynamic, "{pull}, {late}");
            }
            let status = play.audio.status();
            assert_eq!((status.dropped, status.underruns), (0, 0), "{pull}, {late}");
        }
    }
}

#[test]
fn a_slow_machine_is_followed_without_starving_or_overfilling() {
    // The speed looks back one second, so a sudden drop by a fifth can empty
    // the queue before the pitch has caught up. It ends there. The bounds are
    // what a model of this loop gives (11, 18 and 22) plus margin; it gives
    // 34, 27 and 28 for the law before this one.
    //
    // When the machine is fast again, the pacer catches up on up to 50 ms at
    // once, more than a large pull leaves room for. The model gives at most 0,
    // 173 and 470 dropped frames, against 3742, 3876 and 4101 before.
    let bounds = [(15, 0), (22, 250), (26, 550)];
    for (pull, (entry, leaving)) in PULL_SIZES.into_iter().zip(bounds) {
        for cost in [170, 176, 186, 210] {
            let mut play = Loop::new(pull);
            for _ in 0..300 {
                play.field(ms(110));
            }
            for _ in 0..120 {
                play.field(ms(cost));
            }
            let entering = play.audio.status().underruns;
            assert!(
                entering <= if cost == 210 { entry } else { 0 },
                "{pull}, {cost}: {entering}"
            );
            for _ in 0..1200 {
                play.field(ms(cost));
            }
            let status = play.audio.status();
            assert_eq!(status.band, AudioBand::PitchChanging, "{pull}, {cost}");
            assert_eq!(
                (status.dropped, status.underruns),
                (0, entering),
                "{pull}, {cost}"
            );
            for _ in 0..180 {
                play.field(ms(110));
            }
            let status = play.audio.status();
            assert_eq!(status.band, AudioBand::Dynamic, "{pull}, {cost}");
            assert!(
                status.dropped <= leaving,
                "{pull}, {cost}: {}",
                status.dropped
            );
            assert_eq!(play.band_changes, 3, "{pull}, {cost}");
        }
    }
}

/// A machine whose cost moves between scenes around and above one field, as a
/// 3DO disc does, with single fields far over it.
#[test]
fn an_unevenly_slow_machine_rarely_starves_and_never_overfills() {
    const SCENES: [u64; 6] = [110, 215, 160, 235, 190, 130];
    let mut play = Loop::new(256);
    for field in 0..3600 {
        let scene = SCENES[usize::try_from(field / 90 % 6).unwrap()];
        let spike = if field % 41 == 0 { 100 } else { 0 };
        play.field(ms(scene + field * 7 % 20 + spike));
    }
    let status = play.audio.status();
    assert_eq!(status.dropped, 0);
    // A model of the loop gives 306, and 402 for the law before this one.
    assert!(status.underruns <= 320, "{status:?}");
}

#[test]
fn a_stall_does_not_overfill_the_queue_afterwards() {
    let mut play = Loop::new(256);
    for field in 0..600 {
        play.field(ms(if field == 300 { 3000 } else { 110 }));
    }
    let status = play.audio.status();
    assert_eq!(status.band, AudioBand::Dynamic);
    assert!(status.underruns > 0, "the stall outlasts the queue");
    assert_eq!(status.dropped, 0);
}

#[test]
fn frames_beyond_the_queue_are_counted() {
    let (mut audio, _) = with_target(RATE, AudioBufferTarget::Ms60, 256);
    audio.submit(Some(1.0), &pcm(SOURCE_RATE, &[[1, -1]; 4000]));
    assert_eq!(audio.status().dropped, 0);
    audio.submit(Some(1.0), &pcm(SOURCE_RATE, &[[1, -1]; 4000]));
    let status = audio.status();
    assert_eq!(status.fill, status.capacity);
    // Within the rate correction of the two writes.
    assert!((2200..=2280).contains(&status.dropped), "{status:?}");
}

#[test]
fn exact_rate_with_a_two_to_the_sixty_third_denominator_keeps_phase() {
    let rate = Ratio {
        numerator: (1 << 63) + (1 << 62) - 1,
        denominator: NonZeroU64::new(1 << 63).unwrap(),
    };
    let mut resampler = Resampler::default();
    let ring = Ring::new(8);
    let device_rate = NonZeroU32::new(3).unwrap();
    resampler.write(rate, &[[0, 300]], device_rate, 1.0, &mut ring.writer());
    resampler.write(
        rate,
        &[[100, 200], [200, 100]],
        device_rate,
        1.0,
        &mut ring.writer(),
    );
    assert_eq!(ring.fill(), 5);
    let mut heard = [[0; 2]; 5];
    assert_eq!(ring.pop(ring.gate(), &mut heard), 5);
    assert_eq!(
        heard,
        [[0, 300], [50, 250], [100, 200], [150, 150], [200, 100]]
    );
}

#[test]
fn flush_invalidates_a_stale_pull_and_releases_capacity() {
    let ring = Ring::new(1);
    ring.flush(PRIMING);
    assert!(ring.writer().push([1, 2]));
    ring.unmute();
    let stale = ring.gate();
    ring.flush(PRIMING);
    assert_eq!(ring.fill(), 0);
    assert!(ring.writer().push([3, 4]));
    ring.unmute();
    let mut frame = [[0; 2]];
    assert_eq!(ring.pop(stale, &mut frame), 0);
    assert_eq!(ring.pop(ring.gate(), &mut frame), 1);
    assert_eq!(frame, [[3, 4]]);
}

#[test]
fn underrun_fades_the_last_sample_and_a_discontinuity_cuts_it() {
    let ring = Arc::new(Ring::new(4));
    let mut device = AudioOutput {
        ring: Arc::clone(&ring),
        gate: QUIET,
        last: [0; 2],
        fade_left: 0,
        fade_frames: 4,
        gain: GainRamp::new(MasterVolume::default().gain(AudioFamily::Sega8Bit), 1),
        family: AudioFamily::Sega8Bit,
    };
    ring.flush(PRIMING);
    assert!(ring.writer().push([1500, -1500]));
    ring.unmute();
    let mut heard = [[0; 2]; 2];
    device.pull(&mut heard[..1]);
    assert_eq!(heard[0], [7900, -7900]);
    device.pull(&mut heard);
    assert_eq!(heard, [[7900, -7900], [5925, -5925]]);
    assert_eq!(ring.underruns.load(Relaxed), 1);
    assert!(ring.writer().push([3000, -3000]));
    device.pull(&mut heard[..1]);
    assert_eq!(heard[0], [15800, -15800]);
    device.pull(&mut heard[..1]);
    assert_eq!(heard[0], [15800, -15800]);
    ring.flush(PRIMING);
    device.pull(&mut heard);
    assert_eq!(heard, [[0; 2]; 2]);
}

#[test]
fn changing_source_rate_finishes_the_old_sample_interval() {
    let ring = Ring::new(8);
    let mut resampler = Resampler::default();
    let half = Ratio {
        numerator: 24_000,
        ..SOURCE_RATE
    };
    resampler.write(half, &[[10; 2]], RATE, 1.0, &mut ring.writer());
    resampler.write(
        SOURCE_RATE,
        &[[20; 2], [30; 2]],
        RATE,
        1.0,
        &mut ring.writer(),
    );
    let mut heard = [[0; 2]; 3];
    assert_eq!(ring.pop(ring.gate(), &mut heard), 3);
    assert_eq!(heard, [[10; 2], [15; 2], [20; 2]]);
}

#[test]
fn muted_null_device_delivers_each_elapsed_quantum_as_silence() {
    let mut device = NullAudioDevice::default();
    device.start(AudioOutput {
        ring: Arc::new(Ring::new(1)),
        gate: QUIET,
        last: [0; 2],
        fade_left: 0,
        fade_frames: 240,
        gain: GainRamp::new(MasterVolume::default().gain(AudioFamily::Sega8Bit), 240),
        family: AudioFamily::Sega8Bit,
    });
    device.poll(Duration::ZERO);
    let mut count = 0;
    device.advance(Duration::from_millis(16), |frames| {
        assert!(frames.iter().all(|frame| *frame == [0; 2]));
        count += frames.len();
    });
    assert_eq!(count, 768);
}

#[test]
fn output_gain_changes_queued_audio_and_does_not_compound_the_underrun_fade() {
    let ring = Arc::new(Ring::new(4));
    let mut output = AudioOutput {
        ring: Arc::clone(&ring),
        gate: QUIET,
        last: [0; 2],
        fade_left: 0,
        fade_frames: 4,
        gain: GainRamp::new(MasterVolume::default().gain(AudioFamily::Sega8Bit), 1),
        family: AudioFamily::Sega8Bit,
    };
    ring.flush(PRIMING);
    assert!(ring.writer().push([3000, -3000]));
    ring.unmute();
    ring.volume
        .store(MasterVolume::new(100, false).packed(), Relaxed);
    let mut heard = [[0; 2]; 1];
    output.pull(&mut heard);
    assert_eq!(heard, [[15800, -15800]]);
    output.pull(&mut heard);
    assert_eq!(heard, [[15800, -15800]]);
    ring.volume
        .store(MasterVolume::new(50, false).packed(), Relaxed);
    output.pull(&mut heard);
    assert_eq!(heard, [[5925, -5925]]);
    ring.volume
        .store(MasterVolume::new(200, true).packed(), Relaxed);
    output.pull(&mut heard);
    assert_eq!(heard, [[0; 2]]);
}

#[test]
fn output_gain_ramp_spans_callbacks_and_fades_mute() {
    let ring = Arc::new(Ring::new(12));
    let mut output = AudioOutput {
        ring: ring.clone(),
        gate: QUIET,
        last: [0; 2],
        fade_left: 0,
        fade_frames: 4,
        gain: GainRamp::new(MasterVolume::default().gain(AudioFamily::Sega8Bit), 4),
        family: AudioFamily::Sega8Bit,
    };
    ring.flush(PRIMING);
    for _ in 0..12 {
        assert!(ring.writer().push([3000, -3000]));
    }
    ring.unmute();
    ring.volume
        .store(MasterVolume::new(50, false).packed(), Relaxed);
    let mut heard = [[0; 2]; 2];
    output.pull(&mut heard);
    assert_eq!(heard, [[13825, -13825], [11850, -11850]]);
    output.pull(&mut heard);
    assert_eq!(heard, [[9875, -9875], [7900, -7900]]);
    ring.volume
        .store(MasterVolume::new(50, true).packed(), Relaxed);
    output.pull(&mut heard);
    assert_eq!(heard, [[5925, -5925], [3950, -3950]]);
    output.pull(&mut heard);
    assert_eq!(heard, [[1975, -1975], [0, 0]]);
}

#[test]
fn a_pull_across_user_pause_or_resume_keeps_the_same_audio_epoch() {
    use super::ring::DRAINING;

    for (before, after) in [(PLAYING, DRAINING), (DRAINING, PLAYING)] {
        let ring = Ring::new(2);
        ring.flush(PRIMING);
        {
            let mut writer = ring.writer();
            assert!(writer.push([1, -1]));
            assert!(writer.push([2, -2]));
        }
        ring.set_mode(before);
        let in_flight = ring.gate();
        ring.set_mode(after);
        let mut frames = [[0; 2]; 2];
        assert_eq!(ring.pop(in_flight, &mut frames), 2);
        assert_eq!(frames, [[1, -1], [2, -2]]);
        assert_eq!(ring.fill(), 0);
    }
}

#[test]
fn family_makeup_is_applied_once_and_survives_volume_changes() {
    for (family, full, half) in [
        (AudioFamily::MegaDrive, 3000, 1500),
        (AudioFamily::Sega8Bit, 15800, 7900),
    ] {
        let ring = Arc::new(Ring::new(4));
        let mut output = AudioOutput {
            ring: ring.clone(),
            gate: QUIET,
            last: [0; 2],
            fade_left: 0,
            fade_frames: 4,
            gain: GainRamp::new(MasterVolume::default().gain(family), 1),
            family,
        };
        ring.flush(PRIMING);
        assert!(ring.writer().push([3000, -3000]));
        ring.unmute();
        let mut heard = [[0; 2]; 1];
        output.pull(&mut heard);
        assert_eq!(heard, [[full, -full]]);
        ring.volume
            .store(MasterVolume::new(50, false).packed(), Relaxed);
        assert!(ring.writer().push([3000, -3000]));
        output.pull(&mut heard);
        assert_eq!(heard, [[half, -half]]);
    }
}
