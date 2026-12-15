// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use super::*;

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
            audio.observe_speed(time, Some(1.0), false);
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
        audio.observe_speed(time, Some(speed), false);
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
