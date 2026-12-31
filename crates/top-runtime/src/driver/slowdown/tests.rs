// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{
    FastForwardSpeed,
    movie::{MovieMode, MovieStatus},
};
use std::num::NonZeroU64;
use top_host_api::{
    ExecutionIdentity,
    ExecutionProfile::{Exact, Fast, Play},
    Ratio,
};

const BUDGET: Duration = Duration::from_millis(100);
const LATE: Duration = Duration::from_millis(101);

fn window(detector: &mut Detector, second: u64, over: u64, audio: Option<u64>) -> bool {
    let mut offered = false;
    for i in 1..=4 {
        let now = Duration::from_millis(1000 * (second - 1) + i * 250);
        let cost = if i <= over { LATE } else { BUDGET };
        assert!(!offered);
        offered = detector.sample(now, cost, BUDGET, audio);
    }
    offered
}

fn start() -> Detector {
    let mut detector = Detector::default();
    assert!(!detector.sample(Duration::ZERO, Duration::ZERO, BUDGET, Some(0)));
    detector
}

#[test]
fn five_seconds_then_seven_complete_bad_windows_with_strict_budget_and_fraction() {
    let mut detector = start();
    for second in 1..=12 {
        assert_eq!(window(&mut detector, second, 2, None), second == 12);
    }
    let mut detector = start();
    for second in 1..=20 {
        // Exactly 25% late, the others exactly on budget. Pacing waits
        // take the rest of each 250 ms on the host clock.
        assert!(!window(&mut detector, second, 1, None));
    }
    assert_eq!(detector.streak, 0);
}

#[test]
fn a_good_window_or_an_interruption_discards_the_streak_and_partial_counts() {
    let mut detector = start();
    for second in 1..=11 {
        assert!(!window(&mut detector, second, 4, None));
    }
    assert_eq!(detector.streak, 6);
    assert!(!window(&mut detector, 12, 0, None));
    assert_eq!(detector.streak, 0);
    for second in 13..=18 {
        assert!(!window(&mut detector, second, 4, None));
    }
    let mid = Duration::from_millis(18_500);
    assert!(!detector.sample(mid, LATE, BUDGET, Some(1)));
    detector.interrupt();
    assert_eq!(detector.counts.fields, 0);
    assert_eq!(detector.streak, 0);
    assert!(!detector.sample(Duration::from_secs(60), Duration::ZERO, BUDGET, Some(999)));
    for second in 61..=67 {
        assert_eq!(window(&mut detector, second, 4, None), second == 67);
    }
}

#[test]
fn a_single_stall_spanning_many_windows_counts_once() {
    let mut detector = start();
    for second in 1..=11 {
        assert!(!window(&mut detector, second, 4, None));
    }
    assert!(!detector.sample(
        Duration::from_secs(31),
        Duration::from_secs(20),
        BUDGET,
        Some(900)
    ));
    assert_eq!(detector.streak, 1);
    assert!(!window(&mut detector, 32, 0, Some(900)));
    assert_eq!(detector.streak, 0);
    let stall = Duration::from_millis(20_250);
    assert!(!detector.sample(Duration::from_secs(32) + stall, stall, BUDGET, None));
    assert_eq!(detector.elapsed, Duration::from_millis(250));
    assert_eq!(detector.counts.fields, 1);
    assert!(!detector.sample(Duration::from_secs(53), BUDGET, BUDGET, None));
    assert_eq!(detector.streak, 1);
}

#[test]
fn only_new_active_underruns_count_and_device_changes_rebase() {
    let mut detector = start();
    for second in 1..=12 {
        assert_eq!(window(&mut detector, second, 0, Some(second)), second == 12);
    }
    let mut observer = Observer::default();
    let mut watch = watch();
    watch.audio_device = Some(3);
    observer.watch(Some(watch.clone()));
    observer.detector = detector;
    watch.audio_device = Some(4);
    observer.watch(Some(watch));
    let detector = &mut observer.detector;
    assert!(!detector.sample(Duration::from_secs(13), Duration::ZERO, BUDGET, Some(800)));
    for (second, count) in (14..).zip([Some(800), Some(1), None, Some(900)]) {
        assert!(!window(detector, second, 0, count));
        assert_eq!(detector.streak, 0);
    }
    assert!(!window(detector, 18, 0, Some(901)));
    assert_eq!(detector.streak, 1);
}

fn watch() -> ProfileWatch {
    ProfileWatch {
        session: 1,
        current: ExecutionReport::EXACT,
        next: Play,
        audio_device: None,
    }
}

#[test]
fn session_and_selection_changes_start_a_fresh_warmup() {
    let mut observer = Observer::default();
    let mut request = watch();
    observer.watch(Some(request.clone()));
    observer.detector.warm = WARMUP;
    request.session += 1;
    observer.watch(Some(request.clone()));
    assert_eq!(observer.detector.warm, Duration::ZERO);
    observer.detector.warm = WARMUP;
    request.current.selected = Play;
    request.next = Fast;
    observer.watch(Some(request));
    assert_eq!(observer.detector.warm, Duration::ZERO);
}

fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

#[test]
fn requested_rate_pause_rewind_debugger_claim_and_movie_exclusions() {
    assert!(!normal_rate(ratio(1, 2)));
    assert!(!normal_rate(ratio(2, 1)));
    assert!(normal_rate(ratio(1, 1)));
    let play = Status {
        content_rate: Some(ratio(60, 1)),
        speed: 0.4,
        ..Status::default()
    };
    assert!(play.profile_play());
    assert!(
        Status {
            pacing: PacingMode::Vsync,
            ..play
        }
        .profile_play()
    );
    let excluded = |change: fn(&mut Status)| {
        let mut status = play;
        change(&mut status);
        assert!(!status.profile_play());
    };
    excluded(|s| s.paused = true);
    excluded(|s| s.rewinding = true);
    excluded(|s| s.fast_forward = Some(FastForwardSpeed::Double));
    excluded(|s| s.pacing = PacingMode::Unpaced);
    excluded(|s| s.debugger_armed = true);
    excluded(|s| s.gdb_addr = Some(([127, 0, 0, 1], 1234).into()));
    excluded(|s| s.integrity = true);
    excluded(|s| s.content_rate = None);
    for mode in [MovieMode::Recording, MovieMode::Playing, MovieMode::Ended] {
        let movie = MovieStatus {
            mode,
            turn: 1,
            end: 1,
            rerecords: 0,
            tainted: false,
            unchecked: false,
            outcome: None,
            last_match: None,
            verification: None,
        };
        assert!(
            !Status {
                movie: Some(movie),
                ..play
            }
            .profile_play()
        );
    }
}

#[test]
fn only_a_qualified_successor_can_offer_a_live_or_cold_switch() {
    let mut watch = watch();
    let mut next = ExecutionAlternative {
        saving: "saving",
        differences: &[],
        report: ExecutionReport {
            selected: Play,
            identity: ExecutionIdentity::Exact,
        },
    };
    assert!(watch.accepts(&next));
    next.report.selected = Exact;
    assert!(!watch.accepts(&next));
    next.report.selected = Play;
    next.report.identity = ExecutionIdentity::Scheduled {
        tag: "other",
        version: 1,
        parameters: vec![],
        data: vec![],
    };
    assert!(watch.accepts(&next));
    next.differences = &["approximation"];
    assert!(!watch.accepts(&next));
    watch.current.selected = Play;
    watch.next = Fast;
    next.report.selected = Fast;
    assert!(watch.accepts(&next));
    next.differences = &[];
    assert!(!watch.accepts(&next));
    next.saving = "";
    assert!(!watch.accepts(&next));
}

#[test]
fn exact_can_offer_a_direct_cold_fast_restart_only_when_the_board_agrees() {
    use std::num::NonZeroU64;
    use top_core::tdo::{ROM_LEN, TdoConfig, TdoExecutionProfile, TdoFirmware};
    use top_session::TdoSession;

    let boot = |profile| {
        TdoSession::boot(
            TdoConfig::default().with_execution(profile),
            TdoFirmware::synthetic(vec![0; ROM_LEN].into_boxed_slice(), None).unwrap(),
            None,
            NonZeroU64::MIN,
            None,
        )
        .unwrap()
    };
    let serial = boot(TdoExecutionProfile::Exact);
    let fast = boot(TdoExecutionProfile::Play);
    let request = ProfileWatch {
        next: Fast,
        ..watch()
    };
    assert!(watch().candidate(&serial).is_none());
    let next = request.candidate(&serial).unwrap();
    assert_eq!(next.saving, "execution-fast-saving");
    assert_eq!(next.differences, ["execution-fast-note-tdo"]);
    assert_ne!(next.report.identity, request.current.identity);
    assert_eq!(Some(next.report), fast.execution());
    assert!(request.candidate(&fast).is_none());
}

#[test]
fn stepping_discards_a_partial_window_even_between_two_continuous_fields() {
    let clock = crate::tests::VirtualClock::default();
    let mut driver = crate::driver::cheat_tests::driver(&clock, crate::tests::native(None));
    driver.command(crate::Command::Resume).unwrap();
    driver.slowdown.watch(Some(watch()));
    assert!(driver.profile_eligible());
    driver.slowdown.detector.streak = 6;
    driver.slowdown.detector.counts.fields = 30;
    driver.stepping = Some((1, top_host_api::StepUnit::Field));
    driver.refresh_offer();
    assert_eq!(driver.slowdown.detector.streak, 0);
    assert_eq!(driver.slowdown.detector.counts.fields, 0);
}

#[test]
fn stale_target_parameters_prevent_even_a_next_launch_write() {
    use crate::tests::{ScriptedPattern, VirtualClock};
    let current = ExecutionReport {
        selected: Play,
        identity: ExecutionIdentity::Exact,
    };
    let mut core = ScriptedPattern {
        fps: 60,
        fps_divisor: NonZeroU64::MIN,
        samples: crate::tests::FIELD,
        fixture: top_test_pattern::TestPatternSession::new().with_execution(Some(current.clone())),
        mark_audio: false,
        pad_color: None,
        pad_events: mpsc::channel().0,
        clock: VirtualClock::default(),
        started: mpsc::channel().0,
        script: mpsc::channel().1,
        digests: std::sync::Arc::default(),
        cadence: None,
        locked: false,
        clock_reading: None,
        ring: None,
        capture_cost: Duration::ZERO,
    };
    let request = ProfileWatch {
        current: current.clone(),
        next: Fast,
        ..watch()
    };
    let mut promised = request.candidate(&core).unwrap();
    let offer = ProfileOffer {
        serial: 1,
        session: request.session,
        next: Fast,
        live: false,
        saving: promised.saving,
        differences: promised.differences,
    };
    if let ExecutionIdentity::Scheduled { parameters, .. } = &mut promised.report.identity {
        parameters.push(5);
    }
    let mut observer = Observer {
        watch: Some(request),
        pending: Some((offer, promised)),
        ..Observer::default()
    };
    assert_eq!(observer.answer(&mut core, offer, false), Ok(None));
    assert_eq!(core.execution(), Some(current));
    assert!(observer.pending.is_none());
}
