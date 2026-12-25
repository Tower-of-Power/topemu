// SPDX-License-Identifier: MPL-2.0
//! Cost of the rewind history past a full ring, and of copying pictures.
//!
//! The benchmarks are ignored tests, because they drive the core thread's own
//! loop. Run them on a release build, one at a time:
//!
//! ```sh
//! cargo test --release -p top-runtime --lib history_bench -- --ignored --nocapture --test-threads 1
//! ```
use super::*;
use crate::{CaptureKind, MonotonicClock, RewindActivity, tests::native_running};
use std::{hint::black_box, time::Instant};
use top_gfx::OwnedFrame;
use top_host_api::{FrameRef, PixelFormat, Ratio, Time};
use top_session::{FrameDigests, HostedRewindPicture, HostedRewindRing};

/// Less than one second of this game needs.
const SMALL_LIMIT: usize = 1024 * 1024;
/// The shell takes one picture in this many, as at eight times speed.
const PRESENT_EVERY: usize = 8;

struct Case {
    name: &'static str,
    rewind: bool,
    byte_limit: Option<usize>,
    /// Time the worker loses on every job.
    delay: Duration,
}

const CASES: [Case; 4] = [
    Case {
        name: "rewind off",
        rewind: false,
        byte_limit: None,
        delay: Duration::ZERO,
    },
    Case {
        name: "rewind on",
        rewind: true,
        byte_limit: None,
        delay: Duration::ZERO,
    },
    Case {
        name: "slow worker",
        rewind: true,
        byte_limit: None,
        delay: Duration::from_millis(20),
    },
    Case {
        name: "small byte limit",
        rewind: true,
        byte_limit: Some(SMALL_LIMIT),
        delay: Duration::ZERO,
    },
];

#[derive(Default)]
struct Outcome {
    /// Picture and sound of every field.
    digests: Vec<FrameDigests>,
    state: Vec<u8>,
    /// Time of each field after the warm-up.
    parts: Vec<FieldParts>,
    /// Captures of those fields, by what they stored.
    full: Vec<Duration>,
    deltas: Vec<Duration>,
    activity: RewindActivity,
    peak_bytes: usize,
    limited: bool,
    rewind: RewindState,
    packets: usize,
    pictures: crate::PictureActivity,
}

fn play(case: &Case, seconds: u32, warm: usize, fields: usize) -> Outcome {
    let clock = MonotonicClock::default();
    let (_commands, inbox) = mpsc::channel();
    let (outbox, _events) = crate::events::channel();
    let (video, mut frames) = crate::video::frames();
    // Fills the work RAM with changing words, so that a delta is large.
    let program = [
        0x41, 0xf9, 0x00, 0xff, 0x00, 0x00, // lea $ff0000,a0
        0x72, 0x00, // moveq #0,d1
        0x52, 0x70, 0x10, 0x00, // addq.w #1,(a0,d1.w)
        0x06, 0x41, 0x00, 0x10, // addi.w #16,d1
        0x60, 0xf6, // bra.s addq
    ];
    let (mut driver, _pause) = setup(
        &clock,
        Ok(None),
        |_| Ok(native_running(&program)),
        Endpoints {
            input: None,
            inbox,
            outbox,
            video,
            status: Arc::default(),
            playback: PlaybackConfig {
                rewind_enabled: Some(case.rewind),
                rewind_seconds: seconds,
                ..PlaybackConfig::default()
            },
            meganet_server: None,
            achievement_hook: None,
            content: Vec::new(),
        },
        Box::<crate::NullAudioDevice>::default(),
        AudioConfig::default(),
    )
    .unwrap();
    let delay = case.delay;
    // A slow worker does not finish its first job before the second capture,
    // however long a field takes on this computer.
    let (gate, held) = mpsc::channel::<()>();
    let mut gate = (!delay.is_zero()).then_some(gate);
    driver.rewind = Some(
        RewindWorker::start_with(move |capture| {
            let _ = held.recv();
            thread::sleep(delay);
            capture.compress()
        })
        .unwrap(),
    );
    if case.rewind {
        // Start again without the capture that the first worker saw.
        let ring = driver.session.rewind_session().unwrap();
        ring.disable_rewind();
        let limit = case.byte_limit.unwrap_or(PlaybackConfig::REWIND_BYTES);
        assert!(ring.configure_rewind(limit, seconds as usize * 60));
    }
    let (sink, accounts) = mpsc::channel();
    driver.diagnostics = Some(Box::new(Capture::new(
        Box::new(move |_, entry| {
            if let Entry::Field(parts) = entry {
                let _ = sink.send(parts);
            }
        }),
        clock.now(),
        &*driver.session,
    )));
    driver.command(Command::Resume).unwrap();
    driver.set_fast_forward(Some(FastForwardSpeed::Unlimited));
    assert_eq!(driver.status.pacing, PacingMode::Unpaced);

    let mut out = Outcome::default();
    let mut activities = Vec::new();
    let mut warm_packets = 0;
    // The account of a field closes when the next one starts.
    for field in 0..=warm + fields {
        driver.run(false);
        if field == 1 {
            drop(gate.take());
        }
        out.digests.push(driver.status.digests.unwrap());
        activities.push(driver.status.rewind_activity);
        out.peak_bytes = out.peak_bytes.max(driver.status.rewind_storage.1);
        if field % PRESENT_EVERY == 0
            && let Some(FramePacket::Software(frame)) = frames.take()
        {
            frames.recycle(frame);
        }
        if field == warm {
            warm_packets = packets(&mut driver);
        }
    }
    out.packets = packets(&mut driver) - warm_packets;
    out.state = super::tests::positional_bytes(driver.session.core());
    out.activity = driver.status.rewind_activity;
    out.limited = driver.status.rewind_memory_limited;
    out.rewind = driver.status.rewind_state;
    out.pictures = driver.status.pictures;
    let accounts: Vec<_> = accounts.try_iter().collect();
    assert_eq!(accounts.len(), warm + fields);
    for (field, parts) in accounts.into_iter().enumerate().skip(warm) {
        match activities[field].captured_since(&activities[field - 1]) {
            Some(CaptureKind::Full) => out.full.push(parts.rewind),
            Some(CaptureKind::Delta) => out.deltas.push(parts.rewind),
            None => {}
        }
        out.parts.push(parts);
    }
    out
}

fn packets(driver: &mut Driver<'_>) -> usize {
    driver
        .session
        .presenter_session()
        .unwrap()
        .packet_allocations()
}

/// Nearest-rank p50, p95, p99 and the longest.
fn spread(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let rank = |percent: usize| times[(times.len() * percent).div_ceil(100).max(1) - 1];
    if times.is_empty() {
        return "none".into();
    }
    format!(
        "{} × p50 {:?}, p95 {:?}, p99 {:?}, max {:?}",
        times.len(),
        rank(50),
        rank(95),
        rank(99),
        rank(100)
    )
}

fn assert_same_game(reference: &Outcome, other: &Outcome, name: &str) {
    assert!(reference.digests == other.digests, "{name}: digests");
    assert!(reference.state == other.state, "{name}: state");
}

#[test]
fn a_full_history_changes_nothing_in_the_game_and_accounts_for_every_capture() {
    // One second of history, then a second and a half past it.
    let outcomes = CASES.each_ref().map(|case| play(case, 1, 60, 90));
    let [off, on, slow, small] = &outcomes;
    assert_eq!(off.activity, RewindActivity::default());
    assert_eq!(off.peak_bytes, 0);
    for (case, outcome) in CASES.iter().zip(&outcomes).skip(1).take(2) {
        let name = case.name;
        assert_same_game(off, outcome, name);
        let seen = outcome.activity;
        // The first cut is the mirror, and each later one a record.
        assert_eq!((seen.full, seen.deltas), (1, 150), "{name}");
        assert_eq!(seen.jobs + seen.skipped, 151, "{name}");
        assert!(seen.evicted > 0, "{name}: {seen}");
        assert!(
            seen.picture_bytes > 0 && seen.picture_bytes < seen.bytes,
            "{name}: {seen}"
        );
        assert_eq!(outcome.pictures.posted, 151, "{name}");
        assert_eq!(outcome.pictures.copied, 0, "{name}: codes are shared");
        assert!(outcome.pictures.displaced > 0, "{name}");
    }
    assert!(!on.limited && !slow.limited);
    // The small limit holds less than one second, so rewind gives up.
    assert_same_game(off, small, "small byte limit");
    assert_eq!(small.rewind, RewindState::StoppedForMemory);
    assert!(small.peak_bytes > 0 && small.peak_bytes <= SMALL_LIMIT);
    assert!(slow.activity.skipped > 0, "{}", slow.activity);
}

#[test]
#[ignore = "benchmark, run on a release build with --nocapture"]
fn full_ring() {
    const SECONDS: u32 = 10;
    const FIELDS: usize = 1200;
    let mut off: Option<Outcome> = None;
    for case in &CASES {
        let start = Instant::now();
        let outcome = play(case, SECONDS, SECONDS as usize * 60 + 60, FIELDS);
        println!("{}: {:?} in all", case.name, start.elapsed());
        let part = |part: fn(&FieldParts) -> Duration| {
            spread(outcome.parts.iter().map(part).collect::<Vec<_>>())
        };
        println!("  field    {}", part(FieldParts::busy));
        println!("  machine  {}", part(|parts| parts.machine));
        println!("  rewind   {}", part(|parts| parts.rewind));
        println!("  full     {}", spread(outcome.full.clone()));
        println!("  delta    {}", spread(outcome.deltas.clone()));
        println!("  {}", outcome.activity);
        println!("  {}", outcome.pictures);
        println!(
            "  peak {} bytes, shortened by the limit: {}, fresh picture packets {}",
            outcome.peak_bytes, outcome.limited, outcome.packets
        );
        if let Some(off) = &off {
            assert_same_game(off, &outcome, case.name);
        } else {
            off = Some(outcome);
        }
    }
}

const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: std::num::NonZeroU64::new(3).unwrap(),
};

/// The history of the systems whose state is a plain byte image.
#[test]
#[ignore = "benchmark, run on a release build with --nocapture"]
fn full_hosted_ring() {
    const FIELDS: usize = 600;
    const STATE: usize = 2 * 1024 * 1024;
    let mut ring = HostedRewindRing::new(128 * 1024 * 1024, FIELDS);
    let mut state = vec![0_u8; STATE];
    let mut pixels = vec![0_u8; 320 * 240 * 4];
    let (mut filling, mut evicting, mut last) = (Vec::new(), Vec::new(), None);
    let mut evicted = 0;
    for field in 0..3 * FIELDS {
        // One 4 KiB page in 50 changes, and a third of the picture.
        for page in state.chunks_mut(4096).skip(field % 50).step_by(50) {
            for (at, byte) in page.iter_mut().enumerate() {
                *byte = byte.wrapping_add(at.to_le_bytes()[0] | 1);
            }
        }
        for (at, byte) in pixels.iter_mut().enumerate().skip(field % 3).step_by(3) {
            *byte = (at / 1280 + field).to_le_bytes()[0];
        }
        let start = Instant::now();
        let picture = HostedRewindPicture {
            width: 320,
            height: 240,
            pitch: 1280,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            pixels: pixels.as_slice().into(),
        };
        let capture = ring
            .capture(Time::nes(field as u64 + 1), &state, Some(picture))
            .unwrap();
        let cost = start.elapsed();
        let counters = capture.counters();
        if counters.evicted > evicted {
            evicting.push(cost);
        } else {
            filling.push(cost);
        }
        evicted = counters.evicted;
        last = Some(counters);
        if field % 2 == 0
            && let Some(result) = capture.compress()
        {
            assert!(ring.accept(result));
        }
    }
    println!("capture that drops nothing  {}", spread(filling));
    println!("capture that drops old cuts {}", spread(evicting));
    println!("{:?}, usage {:?}", last.unwrap(), ring.usage());
}

/// What the core thread pays to hand over a picture nobody will see.
#[test]
#[ignore = "benchmark, run on a release build with --nocapture"]
fn picture_copy() {
    for (width, height) in [(160, 102), (320, 240), (512, 448), (640, 480)] {
        let pixels = vec![0x55; width as usize * height as usize * 4];
        let frame = FrameRef {
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            pixels: &pixels,
            field: None,
        };
        let (mut sender, _receiver) = crate::video::frames();
        let mut times = Vec::new();
        for field in 0..2000 {
            let start = Instant::now();
            let copy: OwnedFrame = sender.copy(black_box(frame));
            sender.post(Picture::Frame(FramePacket::Software(copy)), None, None);
            if field >= 10 {
                times.push(start.elapsed());
            }
        }
        println!("{width}x{height} {}", spread(times));
    }
}
