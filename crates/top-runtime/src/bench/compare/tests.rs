// SPDX-License-Identifier: MPL-2.0
//! Load a real, independent library image per test. The core needs neither
//! downloaded headers nor media, and a compiler or loader failure fails CI.

use std::{collections::BTreeMap, num::NonZeroU64, process::Command, sync::mpsc};

use top_host_api::{CoreSession, Time};
use top_test_pattern::{EPOCH, SCHEMA, TestPatternSession};
use top_workbench::{ANCHOR_INTERVAL, Console, Recorder, ReplayLaw, TaintReason};

use super::*;
use crate::tests::{FIELD, ScriptedPattern, VirtualClock, native_from_image};

const A: u16 = 1 << 8;
const BLUE: u16 = 1;
const LOUDER: u16 = 2;
const SHORT: u16 = 4;
const CORRUPT: u16 = 8;
const DUPLICATE: u16 = 16;
const MISSING: u16 = 32;
const NARROW: u16 = 64;
const SHUTDOWN: u16 = 128;
const BAD_PITCH: u16 = 512;
const TWICE: u16 = 1024;

fn launch(dir: &tempfile::TempDir, bytes: Vec<u8>) -> HostedLaunch {
    let source = dir.path().join("pattern.c");
    let core_path = dir.path().join("pattern.so");
    std::fs::write(&source, include_bytes!("pattern.c")).unwrap();
    let output = Command::new("cc")
        .args(["-std=c11", "-fPIC", "-shared", "-o"])
        .arg(&core_path)
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    HostedLaunch {
        core_path,
        content: HostedContent::Data { path: None, bytes },
        system_dir: None,
        save_dir: None,
        assets_dir: None,
        variables: BTreeMap::new(),
        username: None,
    }
}

/// Give the existing input-recording pattern a native movie manifest.
struct Pattern(ScriptedPattern);

impl RuntimeSession for Pattern {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.0
    }

    fn cut(&self) -> Time {
        self.0.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.0.ticks_per_second()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(ReplayLaw {
            core: "pattern".into(),
            profile: "exact".into(),
            epoch: EPOCH,
            schema: SCHEMA,
            field_cut: 0,
        })
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![Console::default()])
    }
}

fn rig(fps: u8) -> (LibretroBench, mpsc::Receiver<(u64, HostEvent)>) {
    let dir = tempfile::tempdir().unwrap();
    open_pattern(&launch(&dir, vec![fps]))
}

fn open_pattern(launch: &HostedLaunch) -> (LibretroBench, mpsc::Receiver<(u64, HostEvent)>) {
    let (pad_events, received) = mpsc::channel();
    let (send, script) = mpsc::channel();
    for _ in 0..32 {
        send.send(Duration::ZERO).unwrap();
    }
    let bench = LibretroBench::open("pattern", launch, |content| {
        assert_eq!(content, &launch.content);
        Ok(Box::new(Pattern(ScriptedPattern {
            fps: 60,
            fps_divisor: NonZeroU64::MIN,
            samples: FIELD,
            fixture: TestPatternSession::new(),
            mark_audio: false,
            pad_color: None,
            pad_events,
            clock: VirtualClock::default(),
            started: mpsc::channel().0,
            script,
            digests: Arc::default(),
            cadence: None,
            locked: false,
            clock_reading: None,
            ring: None,
            capture_cost: Duration::ZERO,
        })))
    })
    .unwrap();
    (bench, received)
}

fn pad(port: u32, buttons: u16) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    }
}

fn with_ram() -> Comparison {
    Comparison {
        ram: vec![RamRange {
            native: (0, 0),
            hosted: (0, 0),
            length: NonZeroUsize::new(8).unwrap(),
        }],
        ..Comparison::default()
    }
}

#[test]
fn libretro_bench_withholds_the_save_directory_during_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut launch = launch(&dir, vec![60]);
    launch.save_dir = Some(dir.path().to_owned());
    let mut ordinary = HostedRuntimeSession::open(&launch, None).unwrap();
    assert_eq!(ordinary.core().memory().view(0).unwrap()[0], 1);
    drop(ordinary);

    let (mut bench, _) = open_pattern(&launch);
    let hosted = bench.bench.seat_mut(HOSTED).unwrap();
    assert_eq!(hosted.session.core().memory().view(0).unwrap()[0], 0);
}

#[test]
fn libretro_bench_mirrors_both_pads_and_captures_each_field_once() {
    // At 120 Hz the hosted seat catches up exactly as the native seat is
    // due. At 180 Hz it would get another turn before the native seat.
    for fps in [20, 50, 60, 90, 120, 180] {
        let (mut bench, received) = rig(fps);
        let rules = with_ram();
        for field in 0..12 {
            let pads = [
                if field % 2 == 0 { A } else { 0 },
                if field % 3 == 0 { A } else { 0 },
            ];
            let last_sample = bench
                .instant(NATIVE)
                .unwrap()
                .max(bench.instant(HOSTED).unwrap());
            let pair = bench.step(&pads, &rules).unwrap();
            assert!(
                bench.bench.next_turn().unwrap().1 > last_sample,
                "reused a sample after field {field} at {fps} Hz"
            );
            assert_eq!((pair.field, pair.turn), (field, 2 * field + 1));
            assert_eq!(pair.difference, None);
            assert_eq!(pair.native.picture, pair.hosted.picture);
            assert_eq!(pair.native.picture.pixels.len(), 64 * 48);
            assert_eq!(pair.native.envelope.level, [4096; 2]);
            assert_eq!(pair.hosted.envelope, pair.native.envelope);
            let mut audio = pair.hosted.audio();
            let (rate, frames) = audio.next().unwrap();
            assert_eq!(rate.numerator, 48_000);
            assert_eq!(frames.len(), 800);
            assert_eq!(
                frames[0],
                pads.map(|p| if p == A { -4096 } else { 4096 }),
                "hosted input at field {field}, {fps} Hz"
            );
            assert!(audio.next().is_none());
            assert_eq!(pair.native.audio().next().unwrap().1.len(), 800);
            assert_eq!(received.try_recv().unwrap(), (field, pad(0, pads[0])));
            assert_eq!(received.try_recv().unwrap(), (field, pad(1, pads[1])));
            assert!(received.try_recv().is_err());
            assert_eq!(
                bench.bench.seat(NATIVE).unwrap().cut().edge,
                (field + 1) * FIELD
            );
            assert_eq!(bench.bench.seat(HOSTED).unwrap().cut().edge, field + 1);
        }
    }
}

#[test]
fn libretro_bench_tolerates_colour_deltas_but_keeps_both_originals() {
    let (mut bench, _) = rig(60);
    let first = bench.step(&[BLUE], &Comparison::default()).unwrap();
    assert_eq!(first.difference, Some(Difference::Video));
    assert_ne!(first.native.picture.digest, first.hosted.picture.digest);
    let rules = Comparison {
        pixel_tolerance: 1,
        ..Comparison::default()
    };
    let second = bench.step(&[BLUE], &rules).unwrap();
    assert_eq!(second.difference, None);
    assert_ne!(second.native.picture.digest, second.hosted.picture.digest);
    let duplicate = bench.step(&[DUPLICATE], &rules).unwrap();
    assert!(Arc::ptr_eq(
        &second.hosted.picture,
        &duplicate.hosted.picture
    ));
    assert_eq!(duplicate.difference, Some(Difference::Video));
    let narrow = bench.step(&[NARROW], &rules).unwrap();
    assert_eq!(narrow.difference, Some(Difference::Video));
    assert_eq!(narrow.hosted.picture.width, 63);
    assert_eq!(first.native.picture.pixels[0], 0x00e2_a44b);
    assert_eq!(first.hosted.picture.pixels[0], 0x00e2_a44c);
}

#[test]
fn libretro_bench_checks_stereo_level_and_time_independently_of_waveform() {
    let (mut bench, _) = rig(60);
    let strict = Comparison::default();
    let same = bench.step(&[A], &strict).unwrap();
    assert_eq!(same.difference, None);
    assert_ne!(
        same.native.audio().next().unwrap().1,
        same.hosted.audio().next().unwrap().1
    );
    let loud = bench.step(&[LOUDER], &strict).unwrap();
    assert_eq!(loud.difference, Some(Difference::Audio));
    assert_eq!(loud.hosted.envelope.level, [4098, 4096]);
    let short = bench.step(&[SHORT], &strict).unwrap();
    assert_eq!(short.difference, Some(Difference::Audio));
    assert_eq!(
        short.hosted.envelope.duration,
        Duration::from_nanos(16_645_833)
    );
    let rules = Comparison {
        level_tolerance: 2,
        time_tolerance: Duration::from_nanos(20_833),
        ..strict
    };
    assert_eq!(
        bench.step(&[LOUDER | SHORT], &rules).unwrap().difference,
        None
    );
}

#[test]
fn libretro_bench_reports_the_first_mapped_byte_and_refuses_missing_ram() {
    let (mut bench, _) = rig(60);
    let mut rules = with_ram();
    let different = bench.step(&[CORRUPT], &rules).unwrap();
    assert_eq!(
        different.difference,
        Some(Difference::Ram { range: 0, byte: 7 })
    );
    rules.ram[0].length = NonZeroUsize::new(7).unwrap();
    assert_eq!(bench.step(&[CORRUPT], &rules).unwrap().difference, None);
    rules.ram[0].hosted.1 = usize::MAX;
    assert_eq!(
        bench.step(&[0], &rules).unwrap_err(),
        CompareError::UnavailableRam {
            seat: HOSTED,
            range: 0
        }
    );
}

#[test]
fn libretro_bench_rejects_missing_video_and_stops_after_a_partial_pair() {
    for (pads, error) in [
        (vec![DUPLICATE], CompareError::NoPicture(HOSTED)),
        (vec![0, MISSING], CompareError::NoPicture(HOSTED)),
        (vec![0, BAD_PITCH], CompareError::NoPicture(HOSTED)),
        (vec![0, TWICE], CompareError::NoPicture(HOSTED)),
        (vec![SHUTDOWN], CompareError::Shutdown(HOSTED)),
    ] {
        let (mut bench, _) = rig(60);
        let rules = Comparison::default();
        let (&last, prefix) = pads.split_last().unwrap();
        for buttons in prefix {
            bench.step(&[*buttons], &rules).unwrap();
        }
        assert_eq!(bench.step(&[last], &rules).unwrap_err(), error);
        assert_eq!(
            bench.step(&[0], &rules).unwrap_err(),
            CompareError::Interrupted
        );
    }
}

fn recording(bench: &LibretroBench) -> Recorder {
    let mut identity = bench.bench.identity().clone();
    identity.seats.truncate(1);
    let native = bench.bench.seat(NATIVE).unwrap().manifest().unwrap();
    Recorder::new(
        Manifest::Bound {
            identity,
            seats: vec![native.clone()],
        },
        MovieStart::PowerOn {
            router: InputRouter::default(),
        },
        ANCHOR_INTERVAL,
    )
    .unwrap()
}

#[test]
fn libretro_bench_replays_a_native_movie_to_the_first_difference() {
    let (bench, received) = rig(60);
    let mut recorder = recording(&bench);
    recorder.input(NATIVE, Time::md(0), pad(0, A));
    recorder.end_turn();
    recorder.end_turn();
    recorder.input(NATIVE, Time::md(2 * FIELD), pad(0, 0));
    recorder.input(NATIVE, Time::md(2 * FIELD), pad(0, BLUE));
    recorder.end_turn();
    recorder.end_turn();
    let bytes = recorder.finish(None).unwrap().encode().unwrap();
    let movie = BenchMovie::decode(&bytes).unwrap();
    let pair = bench.replay(&movie, &with_ram()).unwrap().unwrap();
    assert_eq!((pair.field, pair.turn), (2, 5));
    assert_eq!(pair.difference, Some(Difference::Video));
    assert_ne!(pair.native.picture.digest, pair.hosted.picture.digest);
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [(0, pad(0, A)), (2, pad(0, 0)), (2, pad(0, BLUE))]
    );
    let (other, _) = rig(60);
    let rules = Comparison {
        pixel_tolerance: 1,
        ..with_ram()
    };
    assert!(other.replay(&movie, &rules).unwrap().is_none());
}

#[test]
fn libretro_bench_feeds_final_pad_changes_without_an_extra_field() {
    for fields in [0, 1] {
        let (bench, received) = rig(60);
        let mut recorder = recording(&bench);
        for _ in 0..fields {
            recorder.end_turn();
        }
        let cut = Time::md(fields * FIELD);
        recorder.input(NATIVE, cut, pad(1, A));
        // A spurious extra field would shut down the hosted seat.
        recorder.input(NATIVE, cut, pad(0, SHUTDOWN));
        let movie = recorder.finish(None).unwrap();
        assert!(bench.replay(&movie, &with_ram()).unwrap().is_none());
        assert_eq!(
            received.try_iter().collect::<Vec<_>>(),
            [(fields, pad(1, A)), (fields, pad(0, SHUTDOWN))]
        );
    }
}

#[test]
fn libretro_bench_rejects_late_invalid_records_before_an_early_difference() {
    for taint in [false, true] {
        let (bench, received) = rig(60);
        let mut recorder = recording(&bench);
        recorder.input(NATIVE, Time::md(0), pad(0, BLUE));
        recorder.end_turn();
        if taint {
            recorder.taint(NATIVE, TaintReason::DEBUGGER);
        } else {
            recorder.input(NATIVE, Time::md(FIELD), pad(2, A));
        }
        let movie = recorder.finish(None).unwrap();
        assert_eq!(
            bench.replay(&movie, &Comparison::default()).unwrap_err(),
            CompareError::UnsupportedRecord(1)
        );
        assert!(received.try_recv().is_err());
    }
}

#[test]
fn libretro_bench_refuses_unbound_or_tainted_input() {
    let (bench, _) = rig(60);
    let mut recorder = recording(&bench);
    recorder.taint(NATIVE, TaintReason::DEBUGGER);
    recorder.end_turn();
    let mut movie = recorder.finish(None).unwrap();
    let rules = Comparison::default();
    assert_eq!(
        bench.replay(&movie, &rules).unwrap_err(),
        CompareError::UnsupportedRecord(0)
    );
    let (other, _) = rig(60);
    movie.manifest = Manifest::Unbound;
    assert_eq!(
        other.replay(&movie, &rules).unwrap_err(),
        CompareError::InvalidMovie
    );
}

#[test]
fn libretro_bench_resolves_the_native_mega_drive_picture_from_the_same_image() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = vec![0; 0x800];
    image[..8].copy_from_slice(&[0, 0xff, 0x10, 0, 0, 0, 2, 0]);
    image[0x100..0x104].copy_from_slice(b"SEGA");
    image[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    let launch = launch(&dir, image);
    let mut bench = LibretroBench::open("md", &launch, |content| {
        let HostedContent::Data { bytes, .. } = content else {
            panic!("expected cartridge bytes");
        };
        Ok(Box::new(native_from_image(bytes, None)))
    })
    .unwrap();
    let pair = bench.step(&[0], &Comparison::default()).unwrap();
    assert_eq!(pair.difference, Some(Difference::Video));
    assert!(pair.native.picture.width > 64);
    assert!(!pair.native.picture.pixels.is_empty());
    assert_eq!(pair.hosted.picture.width, 64);
}
