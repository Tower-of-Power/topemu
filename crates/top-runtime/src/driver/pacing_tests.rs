// SPDX-License-Identifier: MPL-2.0
//! The content timer at a rate that no common display matches: 4000/53 Hz,
//! 75.47 Hz, the WonderSwan's (ADR-0063 §12.5, step A).
use super::*;
use crate::{
    NullAudioDevice,
    pacing::refresh_multiple,
    tests::{ScriptedPattern, VirtualClock},
};
use std::num::{NonZeroU32, NonZeroU64};
use top_host_api::Ratio;
use top_test_pattern::TestPatternSession;

const RATE: Ratio = Ratio {
    numerator: 4000,
    denominator: NonZeroU64::new(53).unwrap(),
};
/// 53 / 4000 s is a whole number of nanoseconds.
const PERIOD: Duration = Duration::from_micros(13_250);
/// Stereo frames of a field at 48 kHz.
const SAMPLES: u64 = 636;

const fn hz(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

#[test]
fn common_displays_leave_75_47_hz_to_the_timer() {
    for display in [
        hz(50, 1),
        hz(60, 1),
        hz(60_000, 1001),
        hz(75, 1),
        hz(120, 1),
        hz(144, 1),
        hz(165, 1),
        hz(240, 1),
    ] {
        assert_eq!(refresh_multiple(display, RATE), None, "{display:?}");
    }
    assert_eq!(refresh_multiple(hz(7547, 100), RATE), NonZeroU32::new(1));
    assert_eq!(refresh_multiple(hz(151, 1), RATE), NonZeroU32::new(2));
}

#[test]
fn the_timer_holds_75_47_hz_with_sound_in_step() {
    // The sound card's clock may be off by 0.3 % either way (Q59).
    for ppm in [-3000, 0, 3000] {
        // One minute. An error of 0.3 % is then 180 ms, more than the queue holds.
        const FIELDS: u64 = 60 * 4000 / 53;
        let clock = VirtualClock::default();
        let (script, costs) = mpsc::channel();
        for field in 0..FIELDS {
            // The work of a field varies, up to three quarters of its period.
            let cost = PERIOD * u32::try_from(field % 4).unwrap() / 4;
            script.send(cost).unwrap();
        }
        let (_commands, inbox) = mpsc::channel();
        let (outbox, _events) = crate::events::channel();
        let (video, mut frames) = crate::video::frames();
        let session_clock = clock.clone();
        let (mut driver, _) = setup(
            &clock,
            Ok(None),
            |_| {
                Ok(ScriptedPattern {
                    fps: RATE.numerator,
                    fps_divisor: RATE.denominator,
                    samples: SAMPLES,
                    fixture: TestPatternSession::new(),
                    mark_audio: false,
                    pad_color: None,
                    pad_events: mpsc::channel().0,
                    clock: session_clock,
                    started: mpsc::channel().0,
                    script: costs,
                    digests: Arc::default(),
                    cadence: None,
                    locked: false,
                    clock_reading: None,
                    ring: None,
                    capture_cost: Duration::ZERO,
                })
            },
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::default(),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::new(NullAudioDevice::new(NonZeroU32::new(48_000).unwrap(), ppm)),
            AudioConfig::default(),
        )
        .unwrap();
        driver.command(Command::Resume).unwrap();
        let start = clock.now();
        assert_eq!(driver.status.content_rate, Some(RATE));
        for field in 1..=u32::try_from(FIELDS).unwrap() {
            driver.run(false);
            if let Some(FramePacket::Software(frame)) = frames.take() {
                frames.recycle(frame);
            }
            assert_eq!(driver.status.pacing, PacingMode::Timer);
            let due = driver.status.deadline.unwrap();
            assert_eq!(due, start + PERIOD * field, "field {field}, {ppm} ppm");
            clock.wait_until(due);
        }
        assert_eq!(
            (driver.status.slips, driver.status.missed_deadlines),
            (0, 0)
        );
        let audio = driver.audio.status();
        assert!(audio.primed, "{ppm} ppm");
        assert_eq!((audio.underruns, audio.dropped), (0, 0), "{ppm} ppm");
        assert!(audio.fill < audio.capacity, "{ppm} ppm");
    }
}
