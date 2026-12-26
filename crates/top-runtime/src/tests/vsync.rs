// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_gfx::{Affinity, BackendCaps, PresentFeedback, Vsync};

const FIELDS: u64 = 180;
const EMULATE: Duration = Duration::from_millis(2);
const COMPOSE: Duration = Duration::from_millis(1);
const GPU: Duration = Duration::from_micros(500);
const TIMEOUT: Duration = Duration::from_secs(10);

const CAPS: BackendCaps = BackendCaps {
    affinity: Affinity::Main,
    present: true,
    ui: true,
    shaders: false,
    vsync: &[Vsync::Off, Vsync::On],
    vrr: true,
    tearing: false,
    low_latency_swap: false,
    gpu_sync: false,
    timing: true,
    hdr: false,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

fn nanos(time: Duration) -> u64 {
    time.as_nanos().try_into().unwrap()
}

fn barrier(runtime: &Runtime) {
    runtime
        .inspect(|_, _| ())
        .unwrap()
        .recv_timeout(TIMEOUT)
        .unwrap();
}

struct Display {
    rate: Ratio,
    vrr: bool,
    blank: u64,
    shown: u64,
    repeated: u64,
}

impl Display {
    fn at(&self, blank: u64) -> Duration {
        let (blank, offset) = if self.vrr {
            // A VRR-like refresh follows content, with alternating phase.
            (blank - 1, 4_000_000 + (blank % 2) * 2_000_000)
        } else {
            (blank, 0)
        };
        Duration::from_nanos(
            offset + blank * 1_000_000_000 * self.rate.denominator.get() / self.rate.numerator,
        )
    }

    fn show(&mut self, frame: Option<&FramePacket>) {
        if let Some(FramePacket::Software(_)) = frame {
            self.shown += 1;
        } else if self.shown != 0 {
            self.repeated += 1;
        }
    }

    fn timer_refreshes(
        &mut self,
        submitted: Duration,
        until: Duration,
        frames: &mut FrameReceiver,
    ) {
        while self.at(self.blank + 1) <= until {
            self.blank += 1;
            let frame = if self.at(self.blank) >= submitted {
                frames.take()
            } else {
                None
            };
            self.show(frame.as_ref());
        }
    }

    fn present(&mut self, submitted: Duration, interval: u64, frame: &FramePacket) -> Duration {
        let target = self.blank + interval;
        self.blank += 1;
        while self.blank < target || self.at(self.blank) < submitted + GPU {
            self.show(None);
            self.blank += 1;
        }
        self.show(Some(frame));
        self.at(self.blank)
    }
}

fn begin(rig: &Rig, field: u64) {
    assert_eq!(rig.entered.recv_timeout(TIMEOUT).unwrap(), field);
}

/// Run fields until one waits for its present, at `cost(field)` each. A field
/// that makes up for a missed refresh runs without a picture. Returns the
/// number of the first field that has not run.
fn next_present(
    rig: &mut Rig,
    mut field: u64,
    cost: &dyn Fn(u64) -> Duration,
) -> (FramePacket, u64, u64) {
    let started = std::time::Instant::now();
    rig.script.send(cost(field)).unwrap();
    field += 1;
    loop {
        if let Some((frame, Some(ticket))) = rig.frames.take_for_present() {
            // The sound of the field is queued before the display moves on.
            barrier(&rig.runtime);
            return (frame, ticket, field);
        }
        if let Ok(entered) = rig.entered.try_recv() {
            assert_eq!(entered, field);
            rig.script.send(cost(field)).unwrap();
            field += 1;
        }
        assert!(
            started.elapsed() < TIMEOUT,
            "no present after field {field}"
        );
        std::thread::yield_now();
    }
}

#[test]
fn virtual_display_cadence_keeps_canonical_output_and_audio() {
    let mut baseline_60 = None;
    let mut baseline_50 = None;
    for (fps, refresh, vrr, interval, repeats, drops) in [
        (60, ratio(60, 1), false, Some(1), 0, 0),
        (60, ratio(60_000, 1_001), false, Some(1), 0, 0),
        (60, ratio(50, 1), false, None, 0, 30),
        (50, ratio(75, 1), false, None, 90, 0),
        (50, ratio(50, 1), false, Some(1), 0, 0),
        (60, ratio(75, 1), false, None, 45, 0),
        (60, ratio(120, 1), false, Some(2), FIELDS - 1, 0),
        (60, ratio(144, 1), false, None, 252, 0),
        (60, ratio(60, 1), true, None, 0, 0),
    ] {
        let mut rig = Rig::at_rate(RuntimeOptions::default(), false, fps);
        let mut display = Display {
            rate: refresh,
            vrr,
            blank: 0,
            shown: 0,
            repeated: 0,
        };
        let content = rig.runtime.status().content_rate.unwrap();
        assert_eq!(content, ratio(fps, 1));
        let selected = vsync_interval(CAPS, refresh, content, vrr).map(|n| u64::from(n.get()));
        assert_eq!(selected, interval);
        rig.runtime.set_vsync(interval.map(|_| refresh)).unwrap();
        rig.command(Command::Resume);
        begin(&rig, 0);
        let mut expected_start = Duration::ZERO;

        for field in 0..FIELDS {
            let start = rig.clock.now();
            assert_eq!(
                start, expected_start,
                "{fps} fps on {refresh:?}, field {field}"
            );
            rig.script.send(EMULATE).unwrap();
            let submitted = start + EMULATE + COMPOSE;
            if let Some(interval) = interval {
                barrier(&rig.runtime);
                assert!(rig.entered.try_recv().is_err(), "ran without a present");
                let (frame, ticket) = rig.frames.take_for_present().unwrap();
                let presented = display.present(submitted, interval, &frame);
                let next_vblank = display.at(display.blank + interval);
                rig.clock.wait_until(presented);
                rig.runtime
                    .presented(
                        ticket.unwrap(),
                        PresentFeedback {
                            presented_ns: Some(nanos(presented)),
                            next_vblank_ns: Some(nanos(next_vblank)),
                            submitted_ns: Some(nanos(submitted)),
                            gpu_ns: Some(nanos(GPU)),
                        },
                    )
                    .unwrap();
                expected_start = if field >= 15 {
                    next_vblank
                        .checked_sub(EMULATE + COMPOSE + GPU + Duration::from_millis(1))
                        .unwrap()
                } else {
                    presented
                };
                begin(&rig, field + 1);
            } else {
                begin(&rig, field + 1);
                expected_start = Duration::from_nanos((field + 1) * 1_000_000_000 / fps);
                display.timer_refreshes(submitted, expected_start, &mut rig.frames);
            }
        }
        let status = rig.runtime.status();
        let speed = if let Some(interval) = interval {
            f64::from(u32::try_from(refresh.numerator).unwrap())
                / f64::from(u32::try_from(refresh.denominator.get() * interval * fps).unwrap())
        } else {
            1.0
        };
        assert!((status.speed - speed).abs() < 0.000_001, "{status:?}");
        assert_eq!(status.audio.band, AudioBand::Dynamic);
        assert!(status.audio.primed);
        assert_eq!(status.audio.underruns, 0);
        assert!(status.audio.fill > 0 && status.audio.fill < status.audio.capacity);
        assert_eq!(status.slips, 0);
        assert_eq!(display.repeated, repeats, "{fps} fps on {refresh:?}");
        assert_eq!(rig.frames.dropped(), drops, "{fps} fps on {refresh:?}");
        assert_eq!(display.shown, FIELDS - drops);
        if let Some(interval) = interval {
            assert_eq!(display.blank, FIELDS * interval);
        }
        let baseline = if fps == 50 {
            &mut baseline_50
        } else {
            &mut baseline_60
        };
        let digests = rig.digests.lock().unwrap();
        assert_eq!(digests.len(), usize::try_from(FIELDS).unwrap());
        assert_eq!(baseline.get_or_insert_with(|| digests.clone()), &*digests);
    }
}

#[test]
fn a_host_too_slow_for_every_refresh_repeats_video_and_degrades_device_audio() {
    // One field in 24 is late, but two of the others do not fit in one
    // refresh. Or every field is late.
    for (skip_every, other, speed) in [(24, 9, 0.94..0.98), (1, 2, 0.49..0.51)] {
        let mut rig = Rig::new();
        let refresh = ratio(60, 1);
        let mut display = Display {
            rate: refresh,
            vrr: false,
            blank: 0,
            shown: 0,
            repeated: 0,
        };
        rig.runtime.set_vsync(Some(refresh)).unwrap();
        rig.command(Command::Resume);
        begin(&rig, 0);
        for field in 0..FIELDS {
            let start = rig.clock.now();
            let cost = if field % skip_every == 0 {
                Duration::from_millis(18)
            } else {
                Duration::from_millis(other)
            };
            rig.script.send(cost).unwrap();
            barrier(&rig.runtime);
            let (frame, ticket) = rig.frames.take_for_present().unwrap();
            let presented = display.present(start + cost + COMPOSE, 1, &frame);
            rig.clock.wait_until(presented);
            // An SDL-like backend paces on swap with no vblank timestamps.
            rig.runtime
                .presented(ticket.unwrap(), PresentFeedback::default())
                .unwrap();
            begin(&rig, field + 1);
            assert_eq!(rig.clock.now(), presented);
        }
        let status = rig.runtime.status();
        assert_eq!(status.audio.band, AudioBand::PitchChanging, "{status:?}");
        assert!(status.audio.primed);
        assert!(speed.contains(&status.speed), "{status:?}");
        assert_eq!(status.pictures.refresh.made_up, 0, "{status:?}");
        assert_eq!(display.shown, FIELDS);
        assert_eq!(display.blank, FIELDS + FIELDS.div_ceil(skip_every));
        assert_eq!(display.repeated, (FIELDS - 1) / skip_every);
        assert_eq!(rig.frames.dropped(), 0);
    }
}

#[test]
fn a_late_present_leaves_the_audio_band_alone_at_both_device_rates() {
    for (hz, device_rate) in [(60, 44_100), (60, 48_000), (120, 44_100), (120, 48_000)] {
        let refresh = ratio(hz, 1);
        let interval = hz / 60;
        let mut rig = Rig::with(
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::new(device_rate.try_into().unwrap(), 0)),
                ..RuntimeOptions::default()
            },
            false,
        );
        let mut display = Display {
            rate: refresh,
            vrr: false,
            blank: 0,
            shown: 0,
            repeated: 0,
        };
        rig.runtime.set_vsync(Some(refresh)).unwrap();
        rig.command(Command::Resume);
        begin(&rig, 0);
        let cost = |field| Duration::from_millis(if field == 75 { 18 } else { 2 });
        let mut field = 0;
        while field < FIELDS {
            let (frame, ticket, next) = next_present(&mut rig, field, &cost);
            let status = rig.runtime.status();
            assert_eq!(status.audio.band, AudioBand::Dynamic, "{status:?}");
            let done = rig.clock.now() + COMPOSE;
            rig.clock
                .wait_until(display.present(done, interval, &frame));
            rig.runtime
                .presented(ticket, PresentFeedback::default())
                .unwrap();
            field = next;
            begin(&rig, field);
        }
        let status = rig.runtime.status();
        // At 120 Hz the late field missed half a field, which is not paid.
        let refresh = status.pictures.refresh;
        assert_eq!((refresh.missed, refresh.made_up), (1, u64::from(hz == 60)));
        assert!(status.audio.primed);
        assert_eq!(status.audio.underruns, 0);
    }
}

#[test]
fn pacing_changes_flush_and_reprime_and_ignore_stale_swap_acknowledgements() {
    let mut rig = Rig::new();
    rig.command(Command::Resume);
    for field in 0..6 {
        rig.run(field, EMULATE);
    }
    begin(&rig, 6);
    assert!(rig.runtime.status().audio.primed);

    let refresh = ratio(60, 1);
    rig.runtime.set_vsync(Some(refresh)).unwrap();
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 7);
    let status = rig.runtime.status();
    assert_eq!(status.pacing, PacingMode::Vsync);
    assert_eq!(status.audio.fill, 0);
    assert!(!status.audio.primed);
    assert!(status.speed.abs() < f64::EPSILON);

    let mut ticket = None;
    for field in 7..13 {
        rig.script.send(EMULATE).unwrap();
        barrier(&rig.runtime);
        let (_, new) = rig.frames.take_for_present().unwrap();
        if let Some(old) = ticket {
            rig.runtime
                .presented(old, PresentFeedback::default())
                .unwrap();
            barrier(&rig.runtime);
            assert!(rig.entered.try_recv().is_err());
        }
        ticket = new;
        rig.clock.advance(Duration::from_millis(14));
        rig.runtime
            .presented(new.unwrap(), PresentFeedback::default())
            .unwrap();
        begin(&rig, field + 1);
    }
    assert!(rig.runtime.status().audio.primed);

    // Turn vsync off with a ticket still pending. The timer must run again
    // even if the outstanding swap never returns.
    rig.script.send(EMULATE).unwrap();
    barrier(&rig.runtime);
    rig.runtime.set_vsync(None).unwrap();
    begin(&rig, 14);
    let status = rig.runtime.status();
    assert_eq!(status.pacing, PacingMode::Timer);
    assert_eq!(status.audio.fill, 0);
    assert!(!status.audio.primed);
    rig.script.send(EMULATE).unwrap();
    for field in 15..20 {
        rig.run(field, EMULATE);
    }
    begin(&rig, 20);
    assert!(rig.runtime.status().audio.primed);
    let mut events = Vec::new();
    rig.runtime.events().drain_frame(&mut events);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::Discontinuity(Discontinuity::PacingChanged)))
            .count(),
        2
    );
}

#[test]
fn selection_requires_real_present_capability_and_a_close_multiple() {
    let content = ratio(60, 1);
    for caps in [
        BackendCaps {
            present: false,
            ..CAPS
        },
        BackendCaps {
            vsync: &[Vsync::Off],
            ..CAPS
        },
    ] {
        assert_eq!(vsync_interval(caps, content, content, false), None);
    }
    // 0.2 % inclusive (Q84).
    assert_eq!(
        vsync_interval(CAPS, ratio(12_024, 100), content, false)
            .unwrap()
            .get(),
        2
    );
    assert_eq!(
        vsync_interval(CAPS, ratio(12_025, 100), content, false),
        None
    );
    assert_eq!(
        vsync_interval(CAPS, ratio(5_987, 100), content, false),
        None
    );
    // Mega Drive fields: master clock over 3,420 ticks per line.
    let ntsc = ratio(53_693_175, 3_420 * 262);
    let pal = ratio(53_203_424, 3_420 * 313);
    for display in [ratio(60, 1), ratio(60_000, 1_001)] {
        assert_eq!(vsync_interval(CAPS, display, ntsc, false).unwrap().get(), 1);
    }
    assert_eq!(
        vsync_interval(CAPS, ratio(120, 1), ntsc, false)
            .unwrap()
            .get(),
        2
    );
    // 49.70 Hz on a 50 Hz panel is 0.6 % fast: beyond rate control.
    assert_eq!(vsync_interval(CAPS, ratio(50, 1), pal, false), None);
    assert_eq!(vsync_interval(CAPS, ratio(144, 1), content, false), None);
    assert_eq!(vsync_interval(CAPS, ratio(0, 1), content, false), None);
    assert_eq!(vsync_interval(CAPS, content, ratio(0, 1), false), None);
}

#[test]
fn vblank_estimates_beyond_one_field_delay_nothing() {
    let mut rig = Rig::new();
    let refresh = ratio(60, 1);
    let field = Duration::from_nanos(1_000_000_000 / 60);
    rig.runtime.set_vsync(Some(refresh)).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    for n in 0..40 {
        let start = rig.clock.now();
        rig.script.send(EMULATE).unwrap();
        barrier(&rig.runtime);
        let (_, ticket) = rig.frames.take_for_present().unwrap();
        let presented = start + field;
        rig.clock.wait_until(presented);
        // A buffering compositor reports a vblank one refresh too late
        // on every other present, the rest one eighth too late.
        let late = if n % 2 == 0 {
            field
        } else {
            field / 8 + Duration::from_nanos(1)
        };
        rig.runtime
            .presented(
                ticket.unwrap(),
                PresentFeedback {
                    presented_ns: Some(nanos(presented)),
                    next_vblank_ns: Some(nanos(presented + field + late)),
                    submitted_ns: Some(nanos(start + EMULATE)),
                    gpu_ns: None,
                },
            )
            .unwrap();
        begin(&rig, n + 1);
        assert_eq!(rig.clock.now(), presented, "field {n}");
    }
    assert_eq!(rig.runtime.status().pacing, PacingMode::Vsync);
}

#[test]
fn unblocked_swaps_fall_back_to_the_timer() {
    let mut rig = Rig::new();
    rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    let mut field = 0;
    // Swaps return at once: the core would run at 1 / (2 ms + 1 ms).
    while rig.runtime.status().pacing == PacingMode::Vsync {
        // Queue the barrier before the field ends: the field that falls
        // back to the timer starts the next one without waiting for a present.
        let done = rig.runtime.inspect(|_, _| ()).unwrap();
        rig.script.send(EMULATE).unwrap();
        done.recv_timeout(TIMEOUT).unwrap();
        let (_, ticket) = rig.frames.take_for_present().unwrap();
        rig.clock.advance(COMPOSE);
        rig.runtime
            .presented(ticket.unwrap(), PresentFeedback::default())
            .unwrap();
        field += 1;
        begin(&rig, field);
        assert!(field <= 340, "no fallback after {field} fields");
    }
    // A full window at 333 fields per second, then the timer.
    assert!(field >= 333, "fell back after {field} fields");
    let status = rig.runtime.status();
    assert_eq!(status.pacing, PacingMode::Timer);
    assert_eq!(status.audio.fill, 0);
    rig.script.send(EMULATE).unwrap();
    for n in field + 1..field + 120 {
        rig.run(n, EMULATE);
    }
    begin(&rig, field + 120);
    let status = rig.runtime.status();
    assert_eq!(status.pacing, PacingMode::Timer);
    assert!((status.speed - 1.0).abs() < 0.000_001, "{status:?}");
}

/// Run `fields` fields on the timer, one script step each.
fn timer_fields(rig: &Rig, first: u64, fields: u64) {
    for field in first..first + fields {
        rig.script.send(EMULATE).unwrap();
        begin(rig, field + 1);
        assert_eq!(rig.runtime.status().pacing, PacingMode::Timer, "{field}");
    }
}

fn set_cadence(rig: &Rig, ticks: u64, aligned: bool) {
    *rig.cadence.lock().unwrap() = FieldCadence { ticks, aligned };
}

/// The lock and its loss change what the next field waits for, and nothing
/// else: `field` starts on the timeline of the first one, with its audio queued.
fn assert_contiguous(rig: &Rig, field: u64) {
    let start = Duration::from_nanos(field * 1_000_000_000 / 60);
    let now = rig.clock.now();
    // Each change anchors the timer again, which can truncate a nanosecond.
    assert!(
        now.abs_diff(start) < Duration::from_nanos(10),
        "field {field} started at {now:?}, not at {start:?}"
    );
    let audio = rig.runtime.status().audio;
    assert!(audio.primed && audio.fill > 0, "{audio:?}");
    assert_eq!(audio.underruns, 0);
}

#[test]
fn a_variable_length_session_locks_after_sixteen_qualified_fields() {
    let rig = Rig::fixed_vsync();
    rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    // The refresh is known from the start, yet the first fields run on the
    // timer: the window is not full until the sixteenth qualified field.
    timer_fields(&rig, 0, 15);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 16);
    assert_eq!(rig.runtime.status().pacing, PacingMode::Vsync);
    assert_contiguous(&rig, 16);

    // A field of twice the declared length returns to the timer,
    // and 16 more qualified fields are needed to lock again.
    set_cadence(&rig, 2 * FIELD, true);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 17);
    assert_eq!(rig.runtime.status().pacing, PacingMode::Timer);
    assert_contiguous(&rig, 17);
    set_cadence(&rig, FIELD, true);
    timer_fields(&rig, 17, 15);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 33);
    assert_eq!(rig.runtime.status().pacing, PacingMode::Vsync);
    assert_contiguous(&rig, 33);

    // An unaligned field does the same, even at the declared length.
    set_cadence(&rig, FIELD, false);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 34);
    assert_eq!(rig.runtime.status().pacing, PacingMode::Timer);
    assert_contiguous(&rig, 34);

    // Withdrawing the display refresh while locked returns to the timer.
    // That is a new timeline, so it drops the queued audio.
    set_cadence(&rig, FIELD, true);
    timer_fields(&rig, 34, 15);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 50);
    assert_eq!(rig.runtime.status().pacing, PacingMode::Vsync);
    assert_contiguous(&rig, 50);
    rig.runtime.set_vsync(None).unwrap();
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 51);
    let status = rig.runtime.status();
    assert_eq!(status.pacing, PacingMode::Timer);
    assert!(!status.audio.primed, "{status:?}");
}

#[test]
fn a_variable_length_session_stays_on_the_timer_when_the_window_never_qualifies() {
    // Within the per-field tolerance, yet 0.6 % slow: the declared rate
    // fits the display, the measured one does not.
    let rig = Rig::fixed_vsync();
    set_cadence(&rig, FIELD + 5, true);
    rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    timer_fields(&rig, 0, 40);

    // One field of twice the length in eight never lets the window fill.
    let rig = Rig::fixed_vsync();
    rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    for field in 0..40 {
        set_cadence(&rig, if field % 8 == 7 { 2 * FIELD } else { FIELD }, true);
        rig.script.send(EMULATE).unwrap();
        begin(&rig, field + 1);
        assert_eq!(rig.runtime.status().pacing, PacingMode::Timer, "{field}");
    }
    // The timer paces the actual edges with no slip. The meter samples when
    // a field ends, before the wait for its deadline: 40 fields of guest time
    // over 39 field periods plus the last field's emulation cost.
    let status = rig.runtime.status();
    assert_eq!(status.slips, 0);
    let expected = (40.0 / 60.0) / (39.0 / 60.0 + EMULATE.as_secs_f64());
    assert!((status.speed - expected).abs() < 0.000_001, "{status:?}");
}

/// A host alternating a press and a release on successive publications.
#[derive(Clone, Default)]
struct Stamped {
    published: Arc<Mutex<input::InputStamp>>,
    sampled: Option<input::InputStamp>,
}

impl Stamped {
    fn publish(&self, publication: u64, dequeued: Duration, published: Duration) {
        *self.published.lock().unwrap() = input::InputStamp {
            publication,
            published: Some(published),
            sampled: None,
            change: Some(input::InputChange {
                sequence: publication,
                dequeued,
                published,
            }),
        };
    }

    fn rig(&self, measured: bool) -> Rig {
        let input = input::Input::new(self.clone(), input::default_bindings());
        let rig = Rig::build(
            RuntimeOptions {
                input: Some(input),
                ..RuntimeOptions::default()
            },
            false,
            60,
            false,
            Some([0; 4]),
        );
        if measured {
            // Not a diagnostic sink: a parked driver wakes for its health
            // report, and the virtual clock would jump to that deadline.
            let sink = crate::performance::recording::Sink::discarding();
            rig.command(Command::RecordPerformance(Some(sink)));
        }
        rig
    }
}

impl input::InputProvider for Stamped {
    fn stamp(&self) -> Option<input::InputStamp> {
        self.sampled
    }
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(input::ControlChange)) {
        let stamp = *self.published.lock().unwrap();
        if self.sampled.unwrap_or_default().publication != stamp.publication {
            change(input::ControlChange {
                control: input::Control::Key(0x28),
                pressed: stamp.publication % 2 == 1,
            });
        }
        self.sampled = Some(stamp);
    }
}

#[test]
fn latency_press_to_color_agrees_with_and_without_recording_in_both_pacing_modes() {
    fn run(vsync: bool, measured: bool) -> Vec<u64> {
        let host = Stamped::default();
        let mut rig = host.rig(measured);
        if vsync {
            rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
        }
        rig.command(Command::Resume);
        begin(&rig, 0);
        let start = std::time::Instant::now();
        for field in 0..=32 {
            let at = duration(field);
            let read = at + Duration::from_millis(1);
            host.publish(field + 1, read, read + Duration::from_micros(500));
            rig.script.send(EMULATE).unwrap();
            if vsync {
                barrier(&rig.runtime);
            } else {
                begin(&rig, field + 1);
            }
            let (FramePacket::Software(frame), ticket) =
                rig.frames.take_timed(Some(&rig.clock)).unwrap()
            else {
                panic!("expected a new picture");
            };
            let level = if field % 2 == 1 { 255 } else { 0 };
            assert_eq!(frame.as_frame().pixels, [level; 4]);
            let input = rig.frames.input.unwrap();
            assert_eq!(input.publication, field);
            assert_eq!(input.latched, at);
            assert_eq!(input.posted, measured.then_some(at + EMULATE));
            let returned = duration(field + 1);
            let submitted = if vsync {
                at + EMULATE + COMPOSE
            } else {
                returned
            };
            let row = input.latency(Some(submitted), returned);
            assert_eq!(row.input_change, (field != 0).then_some(field));
            if field != 0 {
                let read = duration(field - 1) + Duration::from_millis(1);
                let ms = |end: Duration, start| {
                    Some(end.checked_sub(start).unwrap().as_secs_f64() * 1000.)
                };
                assert_eq!(row.dequeue_to_latch_ms, ms(at, read));
                assert_eq!(row.latch_to_submit_ms, ms(submitted, at));
                assert_eq!(row.dequeue_to_return_ms, ms(returned, read));
                assert_eq!(row.missed_latches, Some(0));
            }
            if vsync {
                rig.clock.wait_until(returned);
                rig.runtime
                    .presented(ticket.unwrap(), PresentFeedback::default())
                    .unwrap();
                begin(&rig, field + 1);
            }
        }
        eprintln!(
            "33 synthetic fields, vsync={vsync}, recording={measured}, elapsed={:?}",
            start.elapsed()
        );
        rig.digests.lock().unwrap().clone()
    }

    for vsync in [false, true] {
        assert_eq!(run(vsync, false), run(vsync, true));
    }
}

#[test]
fn a_change_is_followed_to_the_swap_of_the_field_that_latched_it() {
    let ms = Duration::from_millis;
    let host = Stamped::default();
    let mut rig = host.rig(true);
    rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    rig.script.send(EMULATE).unwrap();
    barrier(&rig.runtime);
    let (_, ticket) = rig.frames.take_for_present().unwrap();
    assert_eq!(rig.frames.input.unwrap().change, None);

    // Read and published during the swap, which returns at 16 ms.
    host.publish(1, ms(10), ms(11));
    rig.clock.wait_until(ms(16));
    rig.runtime
        .presented(ticket.unwrap(), PresentFeedback::default())
        .unwrap();
    begin(&rig, 1);
    rig.script.send(EMULATE).unwrap();
    barrier(&rig.runtime);
    let (_, ticket) = rig.frames.take_for_present().unwrap();
    let mut shown = rig.frames.input.unwrap();
    shown.taken = Some(ms(18));
    let latency = shown.latency(Some(ms(19)), ms(33));
    assert_eq!(latency.input_change, Some(1));
    assert_eq!(latency.dequeue_to_publish_ms, Some(1.));
    assert_eq!(latency.dequeue_to_latch_ms, Some(6.));
    assert_eq!(latency.latch_to_post_ms, Some(2.));
    assert_eq!(latency.post_to_take_ms, Some(0.));
    assert_eq!(latency.latch_to_submit_ms, Some(3.));
    assert_eq!(latency.dequeue_to_return_ms, Some(23.));
    assert_eq!(latency.missed_latch, Some(false));

    // The next field still holds the control, and its picture is not a
    // second answer to the same change.
    rig.clock.wait_until(ms(33));
    rig.runtime
        .presented(ticket.unwrap(), PresentFeedback::default())
        .unwrap();
    begin(&rig, 2);
    rig.script.send(EMULATE).unwrap();
    barrier(&rig.runtime);
    assert!(rig.frames.take_for_present().is_some());
    assert_eq!(rig.frames.input.unwrap().change, None);
}

#[test]
fn a_change_on_the_timer_survives_an_overtaken_picture_and_changes_no_output() {
    let run = |measured: bool| {
        let host = Stamped::default();
        let mut rig = host.rig(measured);
        rig.command(Command::Resume);
        begin(&rig, 0);
        host.publish(1, Duration::from_millis(1), Duration::from_millis(1));
        // Field 1 latches the change. Nobody takes its picture before field
        // 2 posts the next one.
        for field in 0..3 {
            rig.script.send(EMULATE).unwrap();
            begin(&rig, field + 1);
        }
        assert!(rig.frames.take_for_present().is_some());
        let shown = rig.frames.input.unwrap();
        assert_eq!(shown.latched, duration(2));
        assert_eq!(shown.posted.is_some(), measured);
        assert_eq!(shown.change.unwrap().latched, duration(1));
        let read = Duration::from_millis(1);
        let ms = |time: Duration| Some(time.as_secs_f64() * 1_000.);
        let latency = shown.latency(Some(duration(3)), duration(4));
        assert_eq!(latency.dequeue_to_publish_ms, Some(0.));
        assert_eq!(
            latency.dequeue_to_latch_ms,
            ms(duration(1).saturating_sub(read))
        );
        assert_eq!(
            latency.dequeue_to_return_ms,
            ms(duration(4).saturating_sub(read))
        );
        assert_eq!(
            latency.latch_to_submit_ms,
            ms(duration(3).saturating_sub(duration(2)))
        );
        assert_eq!(latency.latch_to_post_ms, measured.then_some(2.));

        rig.script.send(EMULATE).unwrap();
        begin(&rig, 4);
        assert!(rig.frames.take_for_present().is_some());
        assert_eq!(rig.frames.input.unwrap().change, None);
        // Nothing new to take: a redraw has no input of its own.
        assert!(rig.frames.take_for_present().is_none());
        rig.digests.lock().unwrap().clone()
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_change_from_before_a_game_started_is_never_its_input() {
    let ms = Duration::from_millis;
    let host = Stamped::default();
    // The controls outlive a game: this change launched the new one.
    host.publish(1, ms(900), ms(901));
    let mut rig = host.rig(true);
    rig.clock.wait_until(ms(5_000));
    rig.command(Command::Resume);
    begin(&rig, 0);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 1);
    assert!(rig.frames.take_for_present().is_some());
    let first = rig.frames.input.unwrap();
    assert_eq!((first.publication, first.change), (1, None));

    host.publish(2, ms(5_001), ms(5_001));
    for field in 1..3 {
        rig.script.send(EMULATE).unwrap();
        begin(&rig, field + 1);
    }
    assert!(rig.frames.take_for_present().is_some());
    assert_eq!(rig.frames.input.unwrap().change.unwrap().sequence, 2);
}

#[test]
fn a_change_read_before_a_pause_or_a_load_is_never_reported_after_it() {
    let host = Stamped::default();
    let mut rig = host.rig(true);
    rig.command(Command::Resume);
    begin(&rig, 0);

    // Read while the last field before the pause runs, so none latched it.
    let now = rig.clock.now();
    host.publish(1, now, now);
    rig.runtime.send(2, Command::Pause).unwrap();
    rig.script.send(EMULATE).unwrap();
    rig.reply(2);
    rig.clock.advance(Duration::from_secs(10));
    rig.command(Command::Resume);
    begin(&rig, 1);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 2);
    assert!(rig.frames.take_for_present().is_some());
    let shown = rig.frames.input.unwrap();
    assert_eq!((shown.publication, shown.change), (1, None));

    let now = rig.clock.now();
    host.publish(2, now, now);
    for field in 2..4 {
        rig.script.send(EMULATE).unwrap();
        begin(&rig, field + 1);
    }
    assert!(rig.frames.take_for_present().is_some());
    let shown = rig.frames.input.unwrap();
    assert_eq!(shown.change.unwrap().sequence, 2, "playback goes on");

    let now = rig.clock.now();
    host.publish(3, now, now);
    rig.runtime
        .send(3, Command::Load(2_u64.to_be_bytes().to_vec()))
        .unwrap();
    rig.script.send(EMULATE).unwrap();
    rig.reply(3);
    begin(&rig, 2);
    rig.script.send(EMULATE).unwrap();
    begin(&rig, 3);
    assert!(rig.frames.take_for_present().is_some());
    let shown = rig.frames.input.unwrap();
    assert_eq!((shown.publication, shown.change), (3, None));
}

/// A device that pulls 1024 frames at a time, as the reference Mac does, at
/// `rate` frames per second against a nominal 48 kHz.
struct Pulls {
    rate: u64,
    output: Option<AudioOutput>,
    pulled: u64,
}

impl AudioDevice for Pulls {
    fn sample_rate(&self) -> std::num::NonZeroU32 {
        48_000.try_into().unwrap()
    }
    fn buffer_frames(&self) -> Option<u32> {
        Some(1024)
    }
    fn start(&mut self, output: AudioOutput) {
        self.output = Some(output);
    }
    fn poll(&mut self, now: Duration) {
        let due = now.as_nanos() * u128::from(self.rate) / 1_000_000_000;
        while u128::from(self.pulled) + 1024 <= due {
            self.pulled += 1024;
            if let Some(output) = &mut self.output {
                output.pull(&mut [[0; 2]; 1024]);
            }
        }
    }
}

/// What a run on a virtual display that misses refreshes gave.
struct Played {
    status: Status,
    blanks: u64,
    fields: u64,
    /// Presents at which the status reported a pitch change.
    reported: u64,
    digests: Vec<u64>,
}

/// Play `presents` pictures at 60 fields per second on a display of `refresh`.
/// After the picture of each `(present, count)` that `miss` gives, `count`
/// refreshes go by unused.
fn play(
    refresh: Ratio,
    device_rate: u64,
    presents: u64,
    cost: Duration,
    miss: &dyn Fn(u64) -> u64,
) -> Played {
    let mut rig = Rig::with(
        RuntimeOptions {
            audio_device: Box::new(Pulls {
                rate: device_rate,
                output: None,
                pulled: 0,
            }),
            ..RuntimeOptions::default()
        },
        false,
    );
    rig.runtime.set_vsync(Some(refresh)).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    let interval = vsync_interval(CAPS, refresh, ratio(60, 1), false).unwrap();
    let (mut field, mut blanks, mut reported) = (0, 0, 0);
    for present in 0..presents {
        let (_, ticket, next) = next_present(&mut rig, field, &|_| cost);
        field = next;
        blanks += u64::from(interval.get()) + miss(present);
        let at = blanks * 1_000_000_000 * refresh.denominator.get() / refresh.numerator;
        rig.clock.wait_until(Duration::from_nanos(at));
        reported += u64::from(rig.runtime.status().audio.band != AudioBand::Dynamic);
        rig.runtime
            .presented(ticket, PresentFeedback::default())
            .unwrap();
        begin(&rig, field);
    }
    let digests = rig.digests.lock().unwrap().clone();
    Played {
        status: rig.runtime.status(),
        blanks,
        fields: field,
        reported,
        digests,
    }
}

/// Once every `every` presents, one refresh is missed.
fn one_in(every: u64) -> impl Fn(u64) -> u64 {
    move |present| u64::from(present % every == every / 2)
}

/// Issue #4284: a console at 60.0988 fields per second on a 60 Hz display that
/// misses a refresh now and then. The ratio of the two rates is kept here with
/// a slower display, and the second one stands for a console at 59.92.
#[test]
fn missed_refreshes_are_made_up_and_the_pitch_stays() {
    for refresh in [ratio(59_901, 1000), ratio(60_078, 1000)] {
        for every in [600, 120] {
            let run = play(refresh, 48_000, 3600, EMULATE, &one_in(every));
            let status = &run.status;
            let shown = status.pictures.refresh;
            assert_eq!(shown.missed, 3600 / every, "{status:?}");
            assert_eq!(shown.dropped, 0, "{status:?}");
            assert_eq!(shown.made_up, shown.missed, "{status:?}");
            assert_eq!(run.fields, run.blanks, "{status:?}");
            assert_eq!(run.reported, 0, "{refresh:?}, one in {every}: {status:?}");
            assert_eq!(status.audio.underruns, 0, "{status:?}");
            assert_eq!(status.pacing, PacingMode::Vsync);
            // The guest runs the same fields as without a miss.
            let fields = run.digests.len();
            let steady = play(refresh, 48_000, run.fields, EMULATE, &|_| 0);
            assert_eq!(steady.status.pictures.refresh.made_up, 0);
            assert_eq!(run.digests, steady.digests[..fields]);
        }
    }
}

#[test]
fn a_host_that_cannot_run_two_fields_in_a_refresh_does_not_try() {
    let cost = Duration::from_millis(9);
    let run = play(ratio(59_901, 1000), 48_000, 3600, cost, &one_in(120));
    let shown = run.status.pictures.refresh;
    assert_eq!((shown.missed, shown.made_up), (30, 0));
    assert_eq!(run.fields, 3600);
    assert!(run.reported > 0, "the audio follows the loss");
}

#[test]
fn a_stall_is_given_up_and_never_becomes_a_burst() {
    // Three fields are still made up, one per present. Four are not.
    for (stall, made_up, dropped) in [(3, 3, 0), (4, 0, 4), (200, 0, 200)] {
        let miss = move |present| if present == 300 { stall } else { 0 };
        let run = play(ratio(60, 1), 48_000, 600, EMULATE, &miss);
        let shown = run.status.pictures.refresh;
        assert_eq!(
            (shown.missed, shown.made_up, shown.dropped),
            (stall, made_up, dropped)
        );
        assert_eq!(run.fields, 600 + made_up);
        assert_eq!(run.status.pacing, PacingMode::Vsync);
    }
}

#[test]
fn at_two_refreshes_per_field_the_debt_is_counted_in_fields() {
    let run = play(ratio(120, 1), 48_000, 1200, EMULATE, &one_in(100));
    let shown = run.status.pictures.refresh;
    assert_eq!(shown.missed, 12);
    assert_eq!(shown.made_up, 6, "{shown:?}");
    assert_eq!(run.reported, 0);
}

#[test]
fn a_pause_forgets_the_debt() {
    let mut rig = Rig::new();
    rig.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    rig.command(Command::Resume);
    begin(&rig, 0);
    let period = Duration::from_nanos(1_000_000_000 / 60);
    for field in 0..20 {
        let (_, ticket, next) = next_present(&mut rig, field, &|_| EMULATE);
        assert_eq!(next, field + 1);
        // The last present misses a refresh, and the pause is already sent.
        let refreshes = if field == 19 { 2 } else { 1 };
        rig.clock.advance(
            (period * refreshes)
                .checked_sub(EMULATE)
                .expect("a field is longer than its emulation"),
        );
        if field == 19 {
            rig.runtime.send(2, Command::Pause).unwrap();
            rig.reply(2);
        }
        rig.runtime
            .presented(ticket, PresentFeedback::default())
            .unwrap();
        if field < 19 {
            begin(&rig, field + 1);
        }
    }
    rig.command(Command::Resume);
    begin(&rig, 20);
    let (_, _, next) = next_present(&mut rig, 20, &|_| EMULATE);
    assert_eq!(next, 21, "no field was made up");
    assert_eq!(rig.runtime.status().pictures.refresh.made_up, 0);
}

/// A device clock that is 0.3 % fast, issue #4284. No refresh is missed, so
/// nothing is made up, and no device period runs dry. The queue still drains
/// far enough for the law to follow the device now and then, so the status
/// does report a pitch change for part of the time. That is a limit of the
/// audio law, kept here on record and not a wish.
#[test]
fn a_fast_device_clock_never_runs_dry_but_is_reported_part_of_the_time() {
    let run = play(ratio(59_901, 1000), 48_144, 3600, EMULATE, &|_| 0);
    println!("reported at {} of 3600 presents", run.reported);
    assert_eq!(run.status.pictures.refresh.missed, 0);
    assert_eq!(run.status.pictures.refresh.made_up, 0);
    assert_eq!(run.status.audio.underruns, 0);
    assert!((1..3600).contains(&run.reported), "{}", run.reported);
}
