// SPDX-License-Identifier: MPL-2.0
mod a2600_pacing;
#[path = "../../top-session/tests/support/mars_cartridge.rs"]
pub(crate) mod mars;
mod neogeo_audio;
mod psx_interlace;
mod save_rewind;
mod slowdown;
mod vsync;

use super::*;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    num::{NonZeroU8, NonZeroU64},
    sync::atomic::{AtomicU64, Ordering},
};
use top_gfx::FramePacket;
use top_host_api::{clock::ClockReading, *};
use top_test_pattern::{SOURCE, TestPatternSession};

pub(crate) const FIELD: u64 = 800;
const HZ: NonZeroU64 = NonZeroU64::new(48_000).unwrap();

#[derive(Clone, Default)]
pub(crate) struct VirtualClock(Arc<AtomicU64>);

impl VirtualClock {
    pub(crate) fn advance(&self, elapsed: Duration) {
        self.0
            .fetch_add(u64::try_from(elapsed.as_nanos()).unwrap(), Ordering::SeqCst);
    }
}

impl Clock for VirtualClock {
    fn now(&self) -> Duration {
        Duration::from_nanos(self.0.load(Ordering::SeqCst))
    }

    fn wait_until(&self, deadline: Duration) {
        self.0.fetch_max(
            u64::try_from(deadline.as_nanos()).unwrap(),
            Ordering::SeqCst,
        );
    }
}

fn duration(fields: u64) -> Duration {
    Duration::from_nanos(fields * 1_000_000_000 / 60)
}

fn field_cost(field: u64, percent: u64) -> Duration {
    duration(field + 1).checked_sub(duration(field)).unwrap() * u32::try_from(percent).unwrap()
        / 100
}

pub(crate) struct ScriptedPattern {
    /// The field rate is `fps / fps_divisor`.
    pub(crate) fps: u64,
    pub(crate) fps_divisor: NonZeroU64,
    /// Stereo frames of sound in each field, at most `FIELD`.
    pub(crate) samples: u64,
    pub(crate) fixture: TestPatternSession,
    pub(crate) mark_audio: bool,
    /// Optional one-pixel display driven solely by port one's pad events.
    pub(crate) pad_color: Option<[u8; 4]>,
    pub(crate) pad_events: mpsc::Sender<(u64, HostEvent)>,
    pub(crate) clock: VirtualClock,
    pub(crate) started: mpsc::Sender<u64>,
    pub(crate) script: mpsc::Receiver<Duration>,
    pub(crate) digests: Arc<Mutex<Vec<u64>>>,
    /// Present for a session that reports the length of each field.
    pub(crate) cadence: Option<Arc<Mutex<FieldCadence>>>,
    /// The session claims integrity mode.
    pub(crate) locked: bool,
    /// The session shows a clock, which takes no change.
    pub(crate) clock_reading: Option<ClockReading>,
    /// The captured fields of a session that can rewind.
    pub(crate) ring: Option<Vec<u64>>,
    /// Host time of one capture.
    pub(crate) capture_cost: Duration,
}

impl ScriptedPattern {
    fn fields(&self) -> u64 {
        u64::from_be_bytes(self.fixture.memory().view(0).unwrap().try_into().unwrap())
    }
}

impl RuntimeSession for ScriptedPattern {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        Time::md(self.fields() * FIELD)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(self.fps * FIELD / self.fps_divisor).unwrap()
    }

    fn ticks_per_second_ratio(&self) -> Ratio {
        Ratio {
            numerator: self.fps * FIELD,
            denominator: self.fps_divisor,
        }
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        self.clock_reading.into_iter().collect()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.locked = enabled;
        Ok(())
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.locked, false)
    }

    fn rewind_session(&mut self) -> Option<&mut dyn session::RuntimeRewind> {
        self.ring.is_some().then_some(self as _)
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        self.cadence.as_ref().map(|_| FixedVsyncField {
            ticks: FIELD,
            tolerance: FIELD / 2,
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        self.cadence
            .as_ref()
            .map(|cadence| *cadence.lock().unwrap())
    }
}

impl session::RuntimeRewind for ScriptedPattern {
    fn integrity_mode(&self) -> bool {
        self.locked
    }
    fn configure_rewind(&mut self, _: usize, _: usize) -> bool {
        self.ring = Some(Vec::new());
        true
    }
    fn disable_rewind(&mut self) {
        self.ring = Some(Vec::new());
    }
    fn rewind_available(&self) -> usize {
        let field = self.fields();
        self.ring.as_ref().map_or(0, |ring| {
            ring.len() - usize::from(ring.last() == Some(&field))
        })
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        (0, 0, false)
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        let field = self.fields();
        self.clock.advance(self.capture_cost);
        if let Some(ring) = &mut self.ring {
            ring.push(field);
        }
        Ok(None)
    }
    fn accept_rewind(&mut self, _: top_session::RewindResult) -> bool {
        false
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let target = self.rewind_available().checked_sub(fields);
        let target = target.ok_or(StateError::Invalid)?;
        let ring = self.ring.as_mut().ok_or(StateError::Unsupported)?;
        let field = ring[target];
        ring.truncate(target + 1);
        let image = field.to_be_bytes();
        self.fixture
            .load_state(StateContext::File, StateSource::Bytes(&image))
    }
}

impl CoreSession for ScriptedPattern {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        self.fixture.execution()
    }

    fn lighter_execution(&self) -> Option<ExecutionAlternative> {
        let (selected, identity, differences): (_, _, &'static [&'static str]) =
            match self.execution()?.selected {
                ExecutionProfile::Exact => (ExecutionProfile::Play, ExecutionIdentity::Exact, &[]),
                ExecutionProfile::Play => (
                    ExecutionProfile::Fast,
                    ExecutionIdentity::Scheduled {
                        tag: "pattern-fast",
                        version: 1,
                        parameters: vec![4],
                        data: Vec::new(),
                    },
                    &["pattern-difference"],
                ),
                ExecutionProfile::Fast => return None,
            };
        Some(ExecutionAlternative {
            report: ExecutionReport { selected, identity },
            saving: "pattern-saving",
            differences,
        })
    }

    fn switch_proved(&mut self, choice: ExecutionProfile) -> Result<(), EventError> {
        let next = self.lighter_execution().ok_or(EventError::Unsupported)?;
        if self.locked || choice != ExecutionProfile::Play || next.report.selected != choice {
            return Err(EventError::Refused);
        }
        self.fixture = std::mem::take(&mut self.fixture).with_execution(Some(next.report));
        Ok(())
    }

    fn info(&self) -> &CoreInfo {
        self.fixture.info()
    }
    fn caps(&self) -> &SessionCaps {
        self.fixture.caps()
    }
    fn av_info(&self) -> AvInfo {
        let mut av = self.fixture.av_info();
        av.fps = Ratio {
            numerator: self.fps,
            denominator: self.fps_divisor,
        };
        av.sample_rate.numerator = self.fps * self.samples / self.fps_divisor;
        av
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self.fixture.options()
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self.fixture.ports()
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        self.fixture.media()
    }
    fn memory(&self) -> &dyn MemoryMap {
        self.fixture.memory()
    }
    fn levels(&self) -> Option<&[Level]> {
        self.fixture.levels()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.fixture.probe()
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        self.fixture.layers()
    }
    fn integrity(&self) -> IntegrityReport {
        self.fixture.integrity()
    }
    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        if matches!(ev.kind, HostEventKind::Clock { .. }) {
            return Err(EventError::Unsupported);
        }
        if let Some(color) = &mut self.pad_color
            && let HostEventKind::Pad { port: 0, buttons } = &ev.kind
        {
            *color = if *buttons == 0 { [0; 4] } else { [255; 4] };
        }
        let _ = self.pad_events.send((self.fields(), ev.clone()));
        self.fixture.push_event(ev)
    }
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.fixture.reset(kind)
    }
    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.fixture.save_state(ctx, sink)
    }
    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.fixture.load_state(ctx, src)
    }
    fn release_state(&mut self, token: StateToken) {
        self.fixture.release_state(token);
    }
    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let field = self.fields();
        let _ = self.started.send(field);
        let Ok(cost) = self.script.recv() else {
            // Release the core on test unwind so Runtime can join it.
            let cut = Time::md(field * FIELD);
            return RunOutcome::Stopped(StopReason {
                cut,
                field_target: cut,
                device_errors: Vec::new(),
                stops: Vec::new(),
                step_pending: false,
                field_finalized: false,
            });
        };
        let mut audio = DigestAudio {
            inner: out.audio,
            mark_audio: self.mark_audio,
            rate: self.av_info().sample_rate,
            samples: self.samples,
            hash: DefaultHasher::new(),
        };
        let mut fixture_out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: out.effects,
        };
        let result = self.fixture.run_frame(ctl, &mut fixture_out);
        out.video = match (self.pad_color.as_ref(), fixture_out.video) {
            (Some(pixels), VideoOut::Software(frame)) => VideoOut::Software(FrameRef {
                pixels,
                width: 1,
                height: 1,
                pitch: 4,
                ..frame
            }),
            (_, video) => video,
        };
        field.hash(&mut audio.hash);
        if let VideoOut::Software(frame) = &out.video {
            frame.pixels.hash(&mut audio.hash);
        }
        self.digests.lock().unwrap().push(audio.hash.finish());
        self.clock.advance(cost);
        result
    }
}

struct DigestAudio<'a> {
    inner: &'a mut dyn AudioSink,
    mark_audio: bool,
    rate: Ratio,
    samples: u64,
    hash: DefaultHasher,
}

impl AudioSink for DigestAudio<'_> {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let len = batch
            .frames
            .len()
            .min(usize::try_from(self.samples).unwrap());
        let batch = PcmBatch {
            first: batch.first / FIELD * self.samples,
            rate: self.rate,
            frames: &batch.frames[..len],
        };
        top_core::av::audio_digest(batch.first, batch.frames).hash(&mut self.hash);
        batch.rate.numerator.hash(&mut self.hash);
        batch.rate.denominator.hash(&mut self.hash);
        if self.mark_audio {
            let code = i16::try_from(batch.first / self.samples + 1).unwrap();
            let frames = vec![[code, -code]; batch.frames.len()];
            self.inner.push(PcmBatch {
                frames: &frames,
                ..batch
            });
        } else {
            self.inner.push(batch);
        }
    }
}

struct Rig {
    // Drop the permit sender before Runtime joins the core on test unwind.
    script: mpsc::Sender<Duration>,
    runtime: Runtime,
    entered: mpsc::Receiver<u64>,
    pad_events: mpsc::Receiver<(u64, HostEvent)>,
    frames: FrameReceiver,
    clock: VirtualClock,
    digests: Arc<Mutex<Vec<u64>>>,
    /// The next field's reported length, for a rig built with `fixed_vsync`.
    cadence: Arc<Mutex<FieldCadence>>,
}

impl Rig {
    fn new() -> Self {
        Self::with(RuntimeOptions::default(), false)
    }

    fn with(options: RuntimeOptions, mark_audio: bool) -> Self {
        Self::at_rate(options, mark_audio, 60)
    }

    fn at_rate(options: RuntimeOptions, mark_audio: bool, fps: u64) -> Self {
        Self::build(options, mark_audio, fps, false, None)
    }

    /// A 60 fps session of variable field length: it reports the length of
    /// every field and declares `FIELD` ticks, `FIELD / 2` tolerance.
    fn fixed_vsync() -> Self {
        Self::build(RuntimeOptions::default(), false, 60, true, None)
    }

    fn build(
        options: RuntimeOptions,
        mark_audio: bool,
        fps: u64,
        fixed_vsync: bool,
        pad_color: Option<[u8; 4]>,
    ) -> Self {
        let cadence = Arc::new(Mutex::new(FieldCadence {
            ticks: FIELD,
            aligned: true,
        }));
        let reported = fixed_vsync.then(|| Arc::clone(&cadence));
        let (tx, pad_events) = mpsc::channel();
        let (script, costs) = mpsc::channel();
        let (started, entered) = mpsc::channel();
        let clock = VirtualClock::default();
        let digests = Arc::new(Mutex::new(Vec::new()));
        let fixture_clock = clock.clone();
        let fixture_digests = Arc::clone(&digests);
        let (runtime, frames) = Runtime::spawn_with(clock.clone(), None, options, move |_| {
            Ok(ScriptedPattern {
                fps,
                fps_divisor: NonZeroU64::MIN,
                samples: FIELD,
                fixture: TestPatternSession::new(),
                mark_audio,
                pad_color,
                clock: fixture_clock,
                started,
                pad_events: tx,
                script: costs,
                digests: fixture_digests,
                cadence: reported,
                locked: false,
                clock_reading: None,
                ring: None,
                capture_cost: Duration::ZERO,
            })
        })
        .unwrap();
        Self {
            script,
            runtime,
            entered,
            pad_events,
            frames,
            clock,
            digests,
            cadence,
        }
    }

    fn command(&self, command: Command) -> Reply {
        self.runtime.send(1, command).unwrap();
        self.reply(1)
    }

    fn reply(&self, expected: u64) -> Reply {
        loop {
            if let Event::Command { tag, result } = self.runtime.events().recv().unwrap() {
                assert_eq!(tag, expected);
                return result.unwrap();
            }
        }
    }

    fn run(&self, field: u64, cost: Duration) {
        assert_eq!(self.entered.recv().unwrap(), field);
        self.script.send(cost).unwrap();
    }
}

#[test]
fn fast_forward_uses_scaled_deadlines_and_pitch_follows_speed() {
    for speed in [
        FastForwardSpeed::Double,
        FastForwardSpeed::Triple,
        FastForwardSpeed::Quadruple,
        FastForwardSpeed::Octuple,
        FastForwardSpeed::Unlimited,
    ] {
        let rig = Rig::new();
        rig.command(Command::SetPlayback(PlaybackConfig {
            fast_forward_speed: speed,
            ..PlaybackConfig::default()
        }));
        rig.command(Command::FastForward(true));
        rig.command(Command::Resume);
        let cost = if speed.multiplier().is_some() {
            Duration::from_micros(100)
        } else {
            Duration::from_millis(3)
        };
        for field in 0..30 {
            assert_eq!(rig.entered.recv().unwrap(), field);
            assert_eq!(
                rig.clock.now(),
                speed.multiplier().map_or_else(
                    || cost * u32::try_from(field).unwrap(),
                    |cap| duration(field) / cap,
                )
            );
            rig.script.send(cost).unwrap();
        }
        assert_eq!(rig.entered.recv().unwrap(), 30);
        let status = rig.runtime.status();
        assert_eq!(status.fast_forward, Some(speed));
        assert_eq!(status.audio.band, AudioBand::SpeedingUp);
        assert!(status.audio.primed);
        assert_eq!(status.deadline.is_some(), speed.multiplier().is_some());
        rig.runtime.send(1, Command::FastForward(false)).unwrap();
        rig.script.send(cost).unwrap();
        rig.reply(1);
        assert_eq!(rig.runtime.status().fast_forward, None);
        assert_eq!(rig.runtime.status().pacing, PacingMode::Timer);
    }
}

#[test]
fn paced_costs_keep_deterministic_outputs_and_honest_speed() {
    const FIELDS: u64 = 240;
    let mut baseline = None;
    for percent in [90, 100, 105, 220] {
        let rig = Rig::new();
        rig.command(Command::Resume);
        for field in 0..FIELDS {
            rig.run(field, field_cost(field, percent));
        }
        assert_eq!(rig.entered.recv().unwrap(), FIELDS);
        let status = rig.runtime.status();
        let expected = 100.0 / f64::from(u32::try_from(percent.max(100)).unwrap());
        assert!((status.speed - expected).abs() < 0.000_001, "{status:?}");
        let mut anchor = Duration::ZERO;
        let mut anchor_field = 0;
        let mut now = Duration::ZERO;
        let mut expected_slips = 0;
        let mut missed = 0;
        for field in 0..FIELDS {
            now += field_cost(field, percent);
            let due = anchor + duration(field + 1 - anchor_field);
            missed += u64::from(now > due);
            if now.saturating_sub(due) > Duration::from_millis(50) {
                anchor = now;
                anchor_field = field + 1;
                expected_slips += 1;
            } else {
                now = now.max(due);
            }
        }
        assert_eq!(status.missed_deadlines, missed, "{percent}% cost");
        assert_eq!(status.slips, expected_slips, "{percent}% cost");
        assert_eq!(rig.clock.now(), now);
        let digests = rig.digests.lock().unwrap();
        assert_eq!(digests.len(), usize::try_from(FIELDS).unwrap());
        assert_eq!(baseline.get_or_insert_with(|| digests.clone()), &*digests);
    }
}

#[test]
fn late_slip_pause_resume_and_backwards_load_keep_the_next_deadline_local() {
    const THREE_MINUTES: u64 = 3 * 60 * 60;
    let rig = Rig::new();
    rig.command(Command::Resume);
    for field in 0..THREE_MINUTES {
        rig.run(field, field_cost(field, 90));
    }
    rig.run(THREE_MINUTES, Duration::from_millis(100));
    assert_eq!(rig.entered.recv().unwrap(), THREE_MINUTES + 1);
    let slip = rig.clock.now();
    assert_eq!(rig.runtime.status().deadline, Some(slip));
    assert_eq!(rig.runtime.status().slips, 1);
    rig.script.send(Duration::ZERO).unwrap();
    assert_eq!(rig.entered.recv().unwrap(), THREE_MINUTES + 2);
    assert_eq!(rig.clock.now().checked_sub(slip).unwrap(), duration(1));

    rig.runtime.send(2, Command::Pause).unwrap();
    rig.script.send(Duration::ZERO).unwrap();
    rig.reply(2);
    assert!(rig.runtime.status().paused);
    rig.clock.advance(Duration::from_secs(60 * 30));
    let resume = rig.clock.now();
    rig.command(Command::Resume);
    rig.run(THREE_MINUTES + 3, Duration::ZERO);
    assert_eq!(rig.entered.recv().unwrap(), THREE_MINUTES + 4);
    assert_eq!(rig.clock.now().checked_sub(resume).unwrap(), duration(1));

    // Queue the backwards load inside a run. At admission the successful
    // load supplies a new cut, and the next run sees it immediately.
    rig.runtime
        .send(3, Command::Load(2_u64.to_be_bytes().to_vec()))
        .unwrap();
    rig.script.send(Duration::ZERO).unwrap();
    rig.reply(3);
    let load = rig.clock.now();
    rig.run(2, Duration::ZERO);
    assert_eq!(rig.entered.recv().unwrap(), 3);
    assert_eq!(rig.clock.now().checked_sub(load).unwrap(), duration(1));
    assert_eq!(rig.runtime.status().slips, 1);
}

#[test]
fn commands_wait_for_the_run_and_the_mailbox_never_needs_a_consumer() {
    let mut rig = Rig::new();
    rig.command(Command::Resume);
    assert_eq!(rig.entered.recv().unwrap(), 0);
    rig.runtime
        .send(
            2,
            Command::Save {
                label: String::new(),
            },
        )
        .unwrap();
    assert!(matches!(
        rig.runtime.events().try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    rig.script.send(Duration::ZERO).unwrap();
    let Reply::State(bytes) = rig.reply(2) else {
        panic!("missing user state")
    };
    assert_eq!(top_session::slot_file(&bytes).unwrap(), 1_u64.to_be_bytes());

    for field in 1..40 {
        rig.run(field, Duration::ZERO);
    }
    assert_eq!(rig.entered.recv().unwrap(), 40);
    rig.runtime
        .send(
            3,
            Command::SetRule(Rule {
                source: SOURCE,
                selector: RuleSelector::Field { index: 42 },
            }),
        )
        .unwrap();
    rig.script.send(Duration::ZERO).unwrap();
    rig.reply(3);
    rig.run(41, Duration::ZERO);
    loop {
        match rig.runtime.events().recv().unwrap() {
            Event::Audio(_) => {}
            Event::Stopped(stop) if stop.field_finalized => break,
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert_eq!(rig.runtime.status().cut, Time::md(42 * FIELD));
    assert_eq!(rig.frames.dropped(), 40);
    let Some(FramePacket::Software(newest)) = rig.frames.take() else {
        panic!("missing frame")
    };
    assert_eq!(newest.as_frame().field.unwrap().index, 41);
    assert_eq!(rig.frames.dropped(), 41);
}

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "top-runtime-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create scratch dir: {error}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

const NATIVE_PROFILE: top_session::DacProfile = top_session::DacProfile {
    id: "runtime-test/1",
    tables: &[top_session::DacTable {
        source: SourceId(0),
        colour_bits: 0,
        rgb: &[0x0011_2233],
    }],
};

pub(crate) fn native(initial: Option<&[u8]>) -> top_session::DebugSession {
    native_with_video_registers(initial, &[])
}

fn native_with_video_registers(
    initial: Option<&[u8]>,
    registers: &[u16],
) -> top_session::DebugSession {
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
    rom[0x100..0x104].copy_from_slice(b"SEGA");
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    let mut pc = 0x200;
    for &command in registers {
        // move.w #command,$c00004
        let [hi, lo] = command.to_be_bytes();
        rom[pc..pc + 8].copy_from_slice(&[0x33, 0xfc, hi, lo, 0, 0xc0, 0, 4]);
        pc += 8;
    }
    rom[pc..pc + 0x16].copy_from_slice(&[
        0x13, 0xfc, 0x00, 0x01, 0x00, 0xa1, 0x30, 0xf1, // move.b #1,$a130f1
        0x13, 0xfc, 0x00, 0xa5, 0x00, 0x20, 0x00, 0x00, // move.b #$a5,$200000
        0x4e, 0x72, 0x27, 0x00, // stop #$2700
        0x60, 0xfe, // bra.s *
    ]);
    native_from_image(&rom, initial)
}

/// A machine that runs `program` from its reset vector.
pub(crate) fn native_running(program: &[u8]) -> top_session::DebugSession {
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
    rom[0x100..0x104].copy_from_slice(b"SEGA");
    rom[0x200..0x200 + program.len()].copy_from_slice(program);
    native_from_image(&rom, None)
}

pub(crate) fn native_from_image(rom: &[u8], initial: Option<&[u8]>) -> top_session::DebugSession {
    use top_core::{Board, MdOptions, System, cartridge::Format};
    use top_session::DebugSession;

    let mut system = System::load_image(
        Board::EARLY_NTSC,
        rom,
        Format::Auto,
        Box::new([]),
        &[],
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    if let Some(bytes) = initial {
        system.import_save(bytes).unwrap();
    }
    let mut session = DebugSession::new(system);
    session.set_dac_profile(NATIVE_PROFILE);
    session
}

#[test]
fn native_mailbox_matches_direct_pixels_and_first_save_contains_clean_pages() {
    let dir = Scratch::new();
    let path = dir.0.join("game.srm");
    let mut direct = native(None);
    let mut expected = direct.persisted_save().to_vec();
    expected[0] = 0xa5;
    let mut audio = TestSinks;
    let mut effects = TestSinks;
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(direct.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(expected_frame) = out.video else {
        panic!("native software frame")
    };
    assert!(expected_frame.pixels.iter().any(|byte| *byte != 0));

    let (rt, mut frames) = Runtime::spawn(VirtualClock::default(), Some(path.clone()), |initial| {
        assert!(initial.is_none());
        Ok(native(initial))
    })
    .unwrap();
    rt.send(1, Command::Step(StepUnit::Field)).unwrap();
    loop {
        match rt.events().recv().unwrap() {
            Event::Command { result, .. } => {
                result.unwrap();
            }
            Event::Stopped(stop) => {
                assert!(stop.field_finalized);
                break;
            }
            event => assert!(!matches!(event, Event::SaveFailed(_))),
        }
    }
    let Some(FramePacket::Software(frame)) = frames.take() else {
        panic!("missing native frame")
    };
    assert_eq!(frame.as_frame(), expected_frame);
    assert_eq!(frame.integer_lines(), 224);
    rt.shutdown().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), expected);
}

#[test]
fn dropped_complete_fields_before_a_pause_keep_the_newest_missing_rows() {
    use crate::video::{Picture, frames};
    use top_session::{DacProfile, DacTable, Surface};

    const CHANGED: DacProfile = DacProfile {
        id: "drop-test/1",
        tables: &[DacTable {
            source: SourceId(0),
            colour_bits: 0,
            rgb: &[0x00ab_cdef],
        }],
    };
    let (mut sender, mut receiver) = frames();
    let mut native = native(None);
    native
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_aperture".into(),
                value: "aperture".into(),
            },
        })
        .unwrap();
    let mut expected = Surface::md();
    let ctl = RunControl {
        video: true,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut first_pixels = Vec::new();
    for index in 0..4 {
        if index == 1 {
            native.set_dac_profile(CHANGED);
        }
        let pause = native.pause_handle().unwrap();
        if index == 3 {
            pause.request();
        }
        native.defer_video(sender.spare_codes());
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut TestSinks,
            effects: &mut TestSinks,
        };
        let outcome = native.run_frame(ctl, &mut out);
        assert_eq!(out.video, VideoOut::None);
        assert_eq!(matches!(outcome, RunOutcome::Stopped(_)), index == 3);
        let packet = native.sealed_video().unwrap();
        sender.post(Picture::Native(packet.clone(), 224), None, None);
        let canonical = native.field().unwrap();
        // Direct, in-order projection of the original unsupplemented codes.
        expected.set_md_raster_order(0xea, 0x1e5);
        let profile = if index == 0 { NATIVE_PROFILE } else { CHANGED };
        expected.resolve(&canonical, profile);
        if index == 0 || index == 3 {
            let Some(FramePacket::Software(frame)) = receiver.take() else {
                panic!("missing picture")
            };
            let shown = frame.as_frame();
            // The packet also knows the aspect of the raster it shows.
            assert_eq!(shown, packet.resolve(&mut Surface::md()));
            let expected = top_host_api::FrameRef {
                aspect: shown.aspect,
                ..expected.frame(&canonical.info)
            };
            assert_eq!(shown, expected);
            if index == 0 {
                first_pixels = shown.pixels.to_vec();
            } else {
                assert!(!canonical.info.complete && canonical.lines.len() < shown.height as usize);
                assert_ne!(shown.pixels, first_pixels);
            }
            receiver.recycle(frame);
        }
    }
    assert_eq!(receiver.dropped(), 2);
}

fn run_deferred_fixture(session: &mut top_session::DebugSession) {
    session.defer_video(None);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut TestSinks,
        effects: &mut TestSinks,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out
        ),
        RunOutcome::FrameDone
    );
}

fn deferred_fixture_fields(mode: u16) -> Vec<Arc<top_session::SealedField>> {
    let mut session = native_with_video_registers(None, &[0x8144, mode, 0x8721]);
    session.capture_palette_pixels(true).unwrap();
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_aperture".into(),
                value: "active".into(),
            },
        })
        .unwrap();
    (0..4)
        .map(|_| {
            run_deferred_fixture(&mut session);
            session.sealed_video().unwrap()
        })
        .collect()
}

#[test]
fn a_woven_picture_joins_consecutive_fields_and_keeps_its_buffer() {
    use crate::video::{Picture, frames};
    use top_gfx::deinterlace::{Deinterlacer, Interlace};
    use top_session::Surface;

    let fields = deferred_fixture_fields(0x8c87);
    let (mut sender, mut receiver) = frames();
    let mut show = |receiver: &mut crate::FrameReceiver, index: usize| {
        sender.post(Picture::Native(fields[index].clone(), 224), None, None);
        match receiver.take() {
            Some(FramePacket::Software(frame)) => frame,
            _ => panic!("missing field {index}"),
        }
    };
    for mode in [Interlace::Bob, Interlace::Single] {
        receiver.interlace = mode;
        let shown = show(&mut receiver, 2);
        assert_eq!(shown.as_frame(), fields[2].resolve(&mut Surface::md()));
        assert_eq!(shown.row_step(), 1);
        receiver.recycle(shown);
    }

    receiver.interlace = Interlace::Weave;
    let mut plain = Deinterlacer::default();
    // The largest picture so far and where its bytes are.
    let mut buffer = (0, std::ptr::null());
    // The gap before the last field leaves it alone.
    for index in [1, 2, 3, 1] {
        let mut surface = Surface::md();
        let native = fields[index].resolve(&mut surface);
        let height = native.height;
        let expected = plain.deinterlace(native, Interlace::Weave);
        let shown = show(&mut receiver, index);
        assert_eq!(shown.as_frame(), expected);
        assert_eq!(shown.as_frame().height, 2 * height);
        assert_eq!((shown.row_step(), shown.integer_lines()), (2, 448));
        let geometry = shown.gun_geometry.unwrap();
        let native = fields[index].gun_geometry().unwrap();
        assert_eq!(geometry.source[1], 2 * native.source[1]);
        assert_eq!(geometry.active[3], 2 * native.active[3]);
        assert_eq!(geometry.beam, native.beam);
        let pixels = shown.as_frame().pixels;
        if pixels.len() > buffer.0 {
            buffer = (pixels.len(), pixels.as_ptr());
        }
        assert_eq!(buffer.1, pixels.as_ptr(), "a picture that fits allocated");
        receiver.recycle(shown);
    }
}

#[test]
fn deferred_video_preserves_pitched_fields_and_pinned_pictures() {
    use crate::video::{Picture, frames};
    use top_session::Surface;

    let progressive = deferred_fixture_fields(0x8c00);
    let interlaced = deferred_fixture_fields(0x8c87);
    let (mut sender, mut receiver) = frames();
    sender.post(Picture::Native(progressive[3].clone(), 224), None, Some(1));
    let Some((FramePacket::Software(previous), Some(1))) = receiver.take_for_present() else {
        panic!("missing progressive delivery");
    };
    let mut baseline = Surface::md();
    let expected = progressive[3].resolve(&mut baseline);
    assert_eq!(expected.field.unwrap().parity, Parity::Progressive);
    assert!(expected.pitch > expected.width * 4);
    assert_eq!(previous.as_frame(), expected);
    assert_eq!(previous.integer_lines(), 224);

    sender.post(Picture::Native(interlaced[2].clone(), 224), None, None);
    sender.post(Picture::Native(interlaced[3].clone(), 224), None, Some(2));
    sender.post(Picture::Frame(FramePacket::Duplicate), None, None);
    let Some((FramePacket::Software(current), Some(2))) = receiver.take_for_present() else {
        panic!("missing interlaced delivery");
    };
    let mut baseline = Surface::md();
    let expected_current = interlaced[3].resolve(&mut baseline);
    assert_ne!(expected_current.field.unwrap().parity, Parity::Progressive);
    assert_ne!(
        interlaced[2]
            .resolve(&mut Surface::md())
            .field
            .unwrap()
            .parity,
        expected_current.field.unwrap().parity
    );
    assert_ne!(expected_current.pitch, expected.pitch);
    assert_eq!(current.as_frame(), expected_current);
    assert_eq!(current.integer_lines(), 448);
    assert_eq!(current.gun_geometry, interlaced[3].gun_geometry());
    assert!(Arc::ptr_eq(
        current.palette.as_ref().unwrap(),
        &interlaced[3].palette_pixels().unwrap()
    ));
    assert_eq!(receiver.dropped(), 2);

    sender.post(Picture::Frame(FramePacket::Duplicate), None, Some(3));
    assert!(matches!(
        receiver.take_for_present(),
        Some((FramePacket::Duplicate, Some(3)))
    ));
    assert_eq!(previous.as_frame(), expected);
    assert_eq!(current.as_frame(), expected_current);
    receiver.recycle(previous);

    let software = sender.copy(expected_current);
    let allocation = software.as_frame().pixels.as_ptr();
    sender.post(Picture::Frame(FramePacket::Software(software)), None, None);
    let Some(FramePacket::Software(software)) = receiver.take() else {
        panic!("missing software delivery");
    };
    assert_eq!(software.as_frame(), expected_current);
    receiver.recycle(software);
    assert_eq!(
        sender.copy(expected_current).as_frame().pixels.as_ptr(),
        allocation
    );
    assert_eq!(current.as_frame(), expected_current);
}

#[test]
fn deferred_video_reuses_two_pixel_allocations_after_warmup() {
    use crate::video::{Picture, frames};

    let fields = deferred_fixture_fields(0x8c00);
    let (mut sender, mut receiver) = frames();
    let mut previous = None;
    let mut allocations = [None; 2];
    for index in 0..32 {
        sender.post(Picture::Native(fields[3].clone(), 224), None, None);
        let Some(FramePacket::Software(frame)) = receiver.take() else {
            panic!("missing picture");
        };
        let address = frame.as_frame().pixels.as_ptr();
        assert_eq!(*allocations[index % 2].get_or_insert(address), address);
        if let Some(old) = previous.replace(frame) {
            receiver.recycle(old);
        }
    }
    assert_ne!(allocations[0], allocations[1]);
}

#[test]
#[ignore = "release conversion timing fixture"]
fn deferred_video_conversion_benchmark() {
    use crate::video::{Picture, frames};
    use std::{hint::black_box, time::Instant};

    const SAMPLES: u32 = 2000;
    let mut session = native(None);
    run_deferred_fixture(&mut session);
    let packet = session.sealed_video().unwrap();
    let (mut sender, mut receiver) = frames();
    let mut previous = None;
    let mut elapsed = Duration::ZERO;
    let mut delivered = 0;
    let mut copied = 0;
    for sample in 0..SAMPLES + 8 {
        sender.post(Picture::Native(packet.clone(), 224), None, None);
        let start = Instant::now();
        let Some(FramePacket::Software(frame)) = receiver.take() else {
            panic!("missing picture");
        };
        let duration = start.elapsed();
        black_box(frame.as_frame());
        if sample >= 8 {
            elapsed += duration;
            let bytes = frame.as_frame().pixels.len();
            delivered += bytes;
            if !frame.is_raster_backed() {
                copied += bytes;
            }
        }
        if let Some(old) = previous.replace(frame) {
            receiver.recycle(old);
        }
    }
    assert_eq!(copied, 0);
    println!(
        "mean {:?}, {copied} copied / {delivered} delivered bytes across {SAMPLES} deliveries",
        elapsed / SAMPLES
    );
}

#[test]
fn superseded_native_packets_are_recycled_after_warmup() {
    use crate::video::{Picture, frames};

    for cadence in [1, 2, 3, 5] {
        let (mut sender, mut receiver) = frames();
        let mut session = native(None);
        let mut warm = 0;
        for field in 1..=42 {
            session.defer_video(sender.spare_codes());
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut TestSinks,
                effects: &mut TestSinks,
            };
            assert_eq!(
                session.run_frame(
                    RunControl {
                        video: true,
                        audio: false,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut out
                ),
                RunOutcome::FrameDone
            );
            sender.post(
                Picture::Native(session.sealed_video().unwrap(), 224),
                None,
                None,
            );
            if field % cadence == 0 {
                let Some(FramePacket::Software(frame)) = receiver.take() else {
                    panic!("missing packet at field {field}");
                };
                receiver.recycle(frame);
            }
            if field == 12 {
                warm = session.packet_allocations();
                assert!(warm > 0);
            }
        }
        assert_eq!(session.packet_allocations() - warm, 0, "cadence {cadence}");
    }
}

struct TestSinks;
impl AudioSink for TestSinks {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for TestSinks {
    fn stage(&mut self, _: Effect) {}
}

#[test]
fn existing_save_file_keeps_its_clean_pages_when_one_page_changes() {
    let dir = Scratch::new();
    let path = dir.0.join("game.srm");
    let size = native(None).persisted_save().len();
    let old: Vec<u8> = (1..=u8::MAX).cycle().take(size).collect();
    std::fs::write(&path, &old).unwrap();
    #[cfg(unix)]
    let mode = restrict_mode(&path);
    let (rt, _frames) = Runtime::spawn(
        VirtualClock::default(),
        Some(path.clone()),
        move |initial| {
            assert_eq!(initial.map(<[u8]>::len), Some(size));
            Ok(native(initial))
        },
    )
    .unwrap();
    rt.send(1, Command::Step(StepUnit::Field)).unwrap();
    loop {
        match rt.events().recv().unwrap() {
            Event::Stopped(stop) => {
                assert!(stop.field_finalized);
                break;
            }
            event => assert!(!matches!(event, Event::SaveFailed(_))),
        }
    }
    rt.shutdown().unwrap();
    let mut expected = old;
    expected[0] = 0xa5;
    #[cfg(unix)]
    assert_eq!(mode, unix_metadata(&path));
    assert_eq!(std::fs::read(path).unwrap(), expected);
}

/// Enough of a session for a core thread that never runs a field.
impl RuntimeSession for TestPatternSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }
    fn cut(&self) -> Time {
        Time::md(0)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        HZ
    }
}

struct PanicsOnPost(TestPatternSession);

impl RuntimeSession for PanicsOnPost {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.0
    }
    fn cut(&self) -> Time {
        Time::md(0)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        HZ
    }
    fn active_lines(&self) -> Option<u32> {
        panic!("injected core-thread failure")
    }
}

/// A core that does not come back to its queue is left, and ends by itself
/// once it does.
#[test]
fn a_hung_core_is_left_behind_and_ends_when_it_goes_on() {
    let (rt, _frames) = Runtime::spawn(VirtualClock::default(), None, |_| {
        Ok(TestPatternSession::new())
    })
    .unwrap();
    let (entered, hung) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let _ = rt.inspect(move |_, _| {
        entered.send(()).unwrap();
        // The limit turns a shutdown that waits into a failure, not a hang.
        blocked.recv_timeout(Duration::from_secs(20)).is_ok()
    });
    hung.recv_timeout(Duration::from_secs(20)).unwrap();
    let closing = rt.shutdown_within(Duration::from_millis(10));
    assert_eq!(
        closing.result.unwrap_err().kind(),
        std::io::ErrorKind::TimedOut
    );
    let left = closing.left.expect("the core is left behind");
    assert!(!left.finished());
    release
        .send(())
        .expect("shutdown did not wait for the core");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !left.finished() {
        assert!(std::time::Instant::now() < deadline, "the core did not end");
        thread::sleep(Duration::from_millis(2));
    }
}

/// The limit is for taking the request. A core that took it is waited for.
#[test]
fn a_core_that_answers_is_closed_within_any_limit() {
    let (rt, _frames) = Runtime::spawn(VirtualClock::default(), None, |_| {
        Ok(TestPatternSession::new())
    })
    .unwrap();
    let closing = rt.shutdown_within(Duration::from_secs(20));
    closing.result.unwrap();
    assert!(closing.left.is_none());
}

#[test]
fn a_core_thread_panic_disconnects_events_and_reaches_shutdown() {
    let (rt, _frames) = Runtime::spawn(VirtualClock::default(), None, |_| {
        Ok(PanicsOnPost(TestPatternSession::new()))
    })
    .unwrap();
    rt.send(1, Command::Resume).unwrap();
    while rt.events().recv().is_ok() {}
    let error = rt.shutdown().unwrap_err();
    assert!(
        error.to_string().contains("injected core-thread failure"),
        "{error}"
    );
}

#[test]
fn bound_inputs_reach_the_core_at_the_scripted_field_cuts() {
    use input::{Binding, Button, Control, ControlChange, Input, Port, ScriptedInput};
    let mut script = ScriptedInput::default();
    let key = Control::Key(4);
    let pad = Control::Gamepad(0, Button::Y);
    let second = Control::Gamepad(1, Button::L);
    for (field, control, pressed) in [
        (1, key, true),
        (2, pad, true),
        (2, second, true),
        (3, key, false),
        (4, pad, false),
        (4, second, false),
    ] {
        script.push(field, ControlChange { control, pressed });
    }
    let mut bindings = input::default_bindings();
    bindings.push(Binding::new(key, Port::One, Button::Y));
    let rig = Rig::with(
        RuntimeOptions {
            input: Some(Input::new(script, bindings)),
            ..RuntimeOptions::default()
        },
        false,
    );
    rig.command(Command::Resume);
    for field in 0..5 {
        rig.run(field, Duration::ZERO);
    }
    assert_eq!(rig.entered.recv().unwrap(), 5);
    let expected = [[0, 0], [2, 0], [2, 1024], [2, 1024], [0, 0], [0, 0]]
        .into_iter()
        .enumerate()
        .flat_map(|(field, masks)| pad_samples(field as u64, Time::md(field as u64 * FIELD), masks))
        .collect::<Vec<_>>();
    assert_eq!(rig.pad_events.try_iter().collect::<Vec<_>>(), expected);
}

fn pad_samples(field: u64, cut: Time, masks: [u16; 2]) -> impl Iterator<Item = (u64, HostEvent)> {
    [0, 1].into_iter().zip(masks).map(move |(port, buttons)| {
        (
            field,
            HostEvent {
                at: Some(cut),
                kind: HostEventKind::Pad { port, buttons },
            },
        )
    })
}

/// A failed configuration write is an error the shell reports, not a way
/// for the desktop to end: the file stays usable, a later write succeeds,
/// and dropping it, as the desktop does on every way out, does not hang
/// (review of reference 337's list of exit paths).
#[cfg(unix)]
#[test]
fn a_failed_config_write_is_reported_and_the_file_stays_usable() {
    use config::ConfigFile;
    use std::{fs, os::unix::fs::PermissionsExt, time::Instant};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let mut file = ConfigFile::open(path.clone()).unwrap();
    file.save().unwrap();
    fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o500)).unwrap();
    // A superuser can write anyway; the case needs a refusal.
    let refused = fs::write(scratch.0.join("probe"), b"").is_err();
    file.settings.content_paths.push("games".into());
    let failed = file.save();
    fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o755)).unwrap();
    if refused {
        assert!(failed.is_err());
    }
    file.save().unwrap();
    let dropping = Instant::now();
    drop(file);
    assert!(dropping.elapsed() < std::time::Duration::from_secs(5));
    let reopened = ConfigFile::open(path).unwrap();
    assert_eq!(
        reopened.settings.content_paths,
        [std::path::PathBuf::from("games")]
    );
}

#[test]
fn config_file_round_trips_bindings_and_unknown_values() {
    use config::{Config, ConfigFile};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(file.settings, Config::default());
    file.save().unwrap();
    drop(file);
    let default = std::fs::read_to_string(&path).unwrap();
    assert!(!default.contains("bindings"), "{default}");
    let source = format!(
        "future = {{ mode = 'arcade', flags = [2, 3] }}\n{default}\n\
         [[bindings]]\nthreshold = 0.75\ncontrol = {{ Key = 44 }}\nport = \"One\"\nbutton = \"A\"\n"
    );
    std::fs::write(&path, source).unwrap();
    #[cfg(unix)]
    let mode = restrict_mode(&path);
    let mut file = ConfigFile::open(path.clone()).unwrap();
    file.settings.master_volume = crate::MasterVolume::new(175, true);
    file.settings.content_paths.push("games".into());
    file.settings.bindings[0].button = input::Button::Start;
    file.save().unwrap();
    #[cfg(unix)]
    assert_eq!(mode, unix_metadata(&path));
    let reopened = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(reopened.settings, file.settings);
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["future"]["flags"][1].as_integer(), Some(3));
    assert_eq!(raw["bindings"][0]["threshold"].as_float(), Some(0.75));
    drop(reopened);
    drop(file);
    std::fs::write(&path, "bindings = 3").unwrap();
    assert!(
        matches!(ConfigFile::open(path.clone()), Err(e) if e.kind() == io::ErrorKind::InvalidData)
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "bindings = 3");
}

#[test]
fn config_ignores_a_legacy_mute_threshold_and_preserves_surrounding_entries() {
    use config::ConfigFile;
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = "version = 1\ncontent_paths = []\nbindings = []\n\n\
                  [audio] # legacy settings\nmute_threshold = 0.90 # ignored\n\
                  other = 'keep this' # unrelated\n";
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert!(file.warnings().is_empty());
    file.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    file.settings.content_paths.push("games".into());
    file.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        source.replace("content_paths = []", r#"content_paths = ["games"]"#)
    );
}

#[test]
fn auto_hdr_round_trips_presets_and_keeps_default_configs_unchanged() {
    use config::{Config, ConfigFile};
    use top_gfx::hdr::{AutoHdrMode, HdrSettings};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = "version = 1\ncontent_paths = []\nbindings = []\n";
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(file.settings.hdr_settings(), HdrSettings::default());
    file.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    file.settings.hdr_paper_white_nits = Some(225);
    file.settings.hdr_peak_nits = Some(900);
    for (mode, key) in [
        (AutoHdrMode::Subtle, Some("subtle")),
        (AutoHdrMode::Balanced, Some("balanced")),
        (AutoHdrMode::Vivid, Some("vivid")),
        (AutoHdrMode::Off, None),
    ] {
        file.settings.auto_hdr = mode;
        file.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let raw: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(raw.get("auto_hdr").and_then(toml::Value::as_str), key);
        assert_eq!(
            toml::from_str::<Config>(&text).unwrap().hdr_settings(),
            HdrSettings {
                mode,
                paper_white_nits: Some(225),
                peak_nits: Some(900),
            }
        );
    }
    file.settings.hdr_paper_white_nits = None;
    file.settings.hdr_peak_nits = None;
    file.save().unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("hdr"));
}

#[test]
fn game_hdr_preferences_round_trip_in_split_files_and_inherit_independently() {
    use config::{AUTO_HDR, ConfigFile, HDR_PAPER_WHITE, HDR_PEAK};
    use top_gfx::hdr::{AutoHdrMode, HdrSettings};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let open = || ConfigFile::open_desktop(path.clone()).unwrap();
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let mut file = open();
    file.settings.auto_hdr = AutoHdrMode::Balanced;
    file.settings.hdr_paper_white_nits = Some(203);
    file.settings.hdr_peak_nits = Some(900);
    let global = file.settings.hdr_settings();
    file.settings.game_options.insert(
        first.clone(),
        [
            (AUTO_HDR.into(), "off".into()),
            (HDR_PAPER_WHITE.into(), "auto".into()),
            ("shader".into(), "scanlines".into()),
        ]
        .into(),
    );
    file.settings.game_options.insert(
        second.clone(),
        [
            (AUTO_HDR.into(), "vivid".into()),
            (HDR_PEAK.into(), "1200".into()),
        ]
        .into(),
    );
    file.save().unwrap();
    drop(file);
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("game_options")
    );
    for key in [&first, &second] {
        let text =
            std::fs::read_to_string(scratch.0.join("Games").join(format!("{key}.toml"))).unwrap();
        let doc: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(doc["sha256"].as_str(), Some(key.as_str()));
        assert!(doc["options"].get(AUTO_HDR).is_some());
    }

    let mut file = open();
    let config = &mut file.settings;
    assert_eq!(config.hdr_settings_for(None), global);
    assert_eq!(config.hdr_settings_for(Some("other")), global);
    let one = HdrSettings {
        mode: AutoHdrMode::Off,
        paper_white_nits: None,
        ..global
    };
    let two = HdrSettings {
        mode: AutoHdrMode::Vivid,
        peak_nits: Some(1200),
        ..global
    };
    assert_eq!(config.hdr_settings_for(Some(&first)), one);
    assert_eq!(config.hdr_settings_for(Some(&second)), two);
    config.hdr_peak_nits = Some(800);
    assert_eq!(config.hdr_settings_for(Some(&first)).peak_nits, Some(800));
    assert_eq!(config.hdr_settings_for(Some(&second)), two);
    let saved = config.game_options.get_mut(&first).unwrap();
    saved.remove(AUTO_HDR);
    saved.remove(HDR_PAPER_WHITE);
    file.save().unwrap();
    drop(file);
    let file = open();
    assert_eq!(
        file.settings.hdr_settings_for(Some(&first)),
        file.settings.hdr_settings()
    );
    assert_eq!(file.settings.game_options[&first]["shader"], "scanlines");
    assert_eq!(file.settings.hdr_settings_for(Some(&second)), two);
}

#[test]
fn game_hdr_ignores_unknown_values_without_losing_them() {
    use config::{AUTO_HDR, ConfigFile, HDR_PAPER_WHITE, HDR_PEAK};
    use top_gfx::hdr::AutoHdrMode;
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let mut file = ConfigFile::open(path.clone()).unwrap();
    file.settings.auto_hdr = AutoHdrMode::Subtle;
    file.settings.hdr_paper_white_nits = Some(200);
    file.settings.hdr_peak_nits = Some(800);
    let future = std::collections::BTreeMap::from([
        (AUTO_HDR.to_owned(), "future".to_owned()),
        (HDR_PAPER_WHITE.to_owned(), "0".to_owned()),
        (HDR_PEAK.to_owned(), "10001".to_owned()),
    ]);
    file.settings
        .game_options
        .insert("game".into(), future.clone());
    file.save().unwrap();
    drop(file);
    let file = ConfigFile::open(path).unwrap();
    assert_eq!(
        file.settings.hdr_settings_for(Some("game")),
        file.settings.hdr_settings()
    );
    assert_eq!(file.settings.game_options["game"], future);
}

#[test]
fn auto_hdr_preserves_unknown_preferences_until_replaced() {
    use config::ConfigFile;
    use top_gfx::hdr::{AutoHdrMode, HdrSettings};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = "auto_hdr = 'future' # keep\nhdr_paper_white_nits = 0\nhdr_peak_nits = 10001\n";
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(file.settings.hdr_settings(), HdrSettings::default());
    assert_eq!(file.warnings().len(), 3);
    file.settings.vsync = false;
    file.save().unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains(source));
    file.settings.auto_hdr = AutoHdrMode::Vivid;
    file.save().unwrap();
    file.settings.auto_hdr = AutoHdrMode::Off;
    file.save().unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(!text.contains("auto_hdr"));
    assert!(text.contains("hdr_peak_nits = 10001"));
}

#[test]
fn config_round_trips_audio_output_and_vsync_with_defaults_unwritten() {
    use config::{Config, ConfigFile};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    // A file from before these settings existed keeps its defaults.
    let source = "version = 1\ncontent_paths = []\nbindings = []\n\n\
                  [audio] # legacy settings\nmute_threshold = 0.90 # ignored\n";
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert!(file.settings.audio_driver.is_empty());
    assert!(file.settings.audio_device.is_empty());
    assert_eq!(file.settings.audio_latency_ms, 0);
    assert!(file.settings.vsync);
    file.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    file.settings.audio_driver = "pulseaudio".into();
    file.settings.audio_device = "USB Headset".into();
    file.settings.audio_latency_ms = 40;
    file.settings.vsync = false;
    file.save().unwrap();
    let reopened = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(reopened.settings, file.settings);
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["audio_driver"].as_str(), Some("pulseaudio"));
    assert_eq!(raw["audio_device"].as_str(), Some("USB Headset"));
    assert_eq!(raw["audio_latency_ms"].as_integer(), Some(40));
    assert_eq!(raw["vsync"].as_bool(), Some(false));
    assert_eq!(raw["audio"]["mute_threshold"].as_float(), Some(0.90));
    drop(reopened);

    // Back to the defaults: the keys leave the file again.
    let defaults = Config::default();
    file.settings
        .audio_driver
        .clone_from(&defaults.audio_driver);
    file.settings
        .audio_device
        .clone_from(&defaults.audio_device);
    file.settings.audio_latency_ms = defaults.audio_latency_ms;
    file.settings.vsync = defaults.vsync;
    file.save().unwrap();
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for key in ["audio_driver", "audio_device", "audio_latency_ms", "vsync"] {
        assert!(!raw.contains_key(key), "{key}");
    }
}

#[test]
fn config_keeps_a_future_binding_and_game_overrides() {
    use config::{ConfigFile, ConfigWarning};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    // A pre-versioned file containing a button this build does not know.
    let source = r#"
[options]
dac_profile = "future/2"

[[bindings]]
control = { Key = 4 }
port = "One"
button = "Turbo"

[[bindings]]
control = { Key = 5 }
port = "Two"
button = "Start"
"#;
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(file.settings.version, 1);
    assert!(matches!(
        file.warnings(),
        [ConfigWarning::Binding { row: 1, .. }]
    ));
    assert_eq!(file.settings.bindings.len(), 1);
    assert_eq!(file.settings.bindings[0].button, input::Button::Start);
    file.settings.bindings[0].button = input::Button::A;
    file.settings
        .game_options
        .entry("synthetic-content-key".into())
        .or_default()
        .insert("md_region".into(), "europe".into());
    file.save().unwrap();
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["version"].as_integer(), Some(1));
    assert_eq!(raw["bindings"][0]["button"].as_str(), Some("Turbo"));
    assert_eq!(raw["bindings"][1]["button"].as_str(), Some("A"));
    assert_eq!(raw["options"]["dac_profile"].as_str(), Some("future/2"));
    drop(file);
    let reopened = ConfigFile::open(path).unwrap();
    assert_eq!(
        reopened.settings.game_options["synthetic-content-key"]["md_region"],
        "europe"
    );
    assert!(matches!(
        reopened.warnings(),
        [ConfigWarning::Binding { row: 1, .. }]
    ));
}

#[test]
fn config_keeps_an_option_value_it_cannot_read() {
    use config::{ConfigFile, ConfigWarning};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    // A later version might store a number. The rest of the file still loads.
    let source = r#"
version = 2
content_paths = ["roms"]

[options]
md_region = "europe"
md_scale = 3

[game_options.synthetic-content-key]
md_region = "usa"
md_scale = 2.5
"#;
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert!(matches!(
        file.warnings(),
        [
            ConfigWarning::Setting { game: None, key: global },
            ConfigWarning::Setting { game: Some(game), key: per_game },
            ConfigWarning::NewerVersion(2),
        ] if global == "md_scale" && game == "synthetic-content-key" && per_game == "md_scale"
    ));
    assert_eq!(
        file.settings.content_paths,
        [std::path::PathBuf::from("roms")]
    );
    assert_eq!(file.settings.options["md_region"], "europe");
    assert!(!file.settings.options.contains_key("md_scale"));
    file.settings
        .options
        .insert("md_region".into(), "usa".into());
    // A value set since the load replaces the one kept.
    file.settings
        .game_options
        .get_mut("synthetic-content-key")
        .unwrap()
        .insert("md_scale".into(), "1".into());
    file.save().unwrap();
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["version"].as_integer(), Some(2));
    assert_eq!(raw["options"]["md_region"].as_str(), Some("usa"));
    assert_eq!(raw["options"]["md_scale"].as_integer(), Some(3));
    let game = &raw["game_options"]["synthetic-content-key"];
    assert_eq!(game["md_region"].as_str(), Some("usa"));
    assert_eq!(game["md_scale"].as_str(), Some("1"));
}

#[test]
fn scan_identifies_renamed_files_with_or_without_a_dat() {
    use content::{GameDb, scan};
    use std::fs;
    let scratch = Scratch::new();
    let subdir = scratch.0.join("nested");
    fs::create_dir(&subdir).unwrap();
    fs::write(subdir.join("renamed.BIN"), b"abc").unwrap();
    fs::write(scratch.0.join("same title.md"), b"other").unwrap();
    fs::write(subdir.join("notes.txt"), b"abc").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&scratch.0, subdir.join("loop")).unwrap();
    #[cfg(unix)]
    {
        let links = Scratch::new();
        std::os::unix::fs::symlink(subdir.join("renamed.BIN"), links.0.join("link.bin")).unwrap();
        std::os::unix::fs::symlink(links.0.join("none"), links.0.join("broken.md")).unwrap();
        let found = scan(&links.0, &GameDb::default()).unwrap();
        assert!(found.skipped.is_empty());
        assert_eq!(found.files.len(), 1);
        assert_eq!(found.files[0].path, links.0.join("link.bin"));
    }
    let mut db = GameDb::default();
    let unknown = scan(&scratch.0, &db).unwrap().files;
    assert_eq!(unknown.len(), 2);
    assert!(unknown.iter().all(|file| file.matches.is_empty()));
    assert_ne!(unknown[0].sha1, unknown[1].sha1);
    let hash = "A9993E364706816ABA3E25717850C26C9CD0D89D";
    let dat = format!(
        r#"<!DOCTYPE datafile SYSTEM "datafile.dtd"><datafile>
        <game name="one &amp; two"><rom name="original" sha1="{hash}"/></game>
        <machine name="three"><rom name="track" sha1="{hash}"/></machine></datafile>"#
    );
    db.import_dat(&dat).unwrap();
    let known = scan(&scratch.0, &db).unwrap().files;
    assert_eq!(known[0].sha1, unknown[0].sha1);
    assert_eq!(
        known[0]
            .matches
            .iter()
            .map(|m| (m.game.as_str(), m.member.as_str()))
            .collect::<Vec<_>>(),
        [("one & two", "original"), ("three", "track")]
    );
    assert_eq!(known[1], unknown[1]);
}

/// The library's Region column comes from the header's territory field,
/// `$1F0–$1FF` (crates/top-cart/src/lib.rs, S1), of a raw or an SMD image (reference 334).
#[test]
fn scan_reads_the_header_territories() {
    use content::{GameDb, Territories, scan};
    use sha1::Digest;
    use std::fs;
    let scratch = Scratch::new();
    let mut rom = vec![0u8; 0x4000];
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1f0..0x200].copy_from_slice(b"JUE             ");
    fs::write(scratch.0.join("a raw.bin"), &rom).unwrap();
    // One SMD block: a 512-byte header, then the odd bytes of the block
    // in its first half and the even bytes in its second (crates/top-cart/src/lib.rs,
    // File normalization, F3).
    let mut smd = vec![0u8; 0x200];
    smd[..3].copy_from_slice(&[1, 3, 0]);
    smd[8..11].copy_from_slice(&[0xaa, 0xbb, 6]);
    let mut block = vec![0u8; 0x4000];
    rom[0x1f0..0x200].copy_from_slice(b"4               ");
    for (i, pair) in rom.chunks_exact(2).enumerate() {
        block[0x2000 + i] = pair[0];
        block[i] = pair[1];
    }
    smd.extend_from_slice(&block);
    fs::write(scratch.0.join("b copier.smd"), &smd).unwrap();
    fs::write(scratch.0.join("c none.md"), b"short").unwrap();
    // Past 16 MiB the scan used to drop the region (reference 337); it reads only
    // the start of a file now, whatever its length.
    rom[0x1f0..0x200].copy_from_slice(b"E               ");
    let mut large = rom.clone();
    large.resize((16 << 20) + 1, 0xff);
    fs::write(scratch.0.join("d large.bin"), &large).unwrap();
    let files = scan(&scratch.0, &GameDb::default()).unwrap().files;
    let names: Vec<_> = files
        .iter()
        .map(|file| file.territories.map(|t| t.names().collect::<Vec<_>>()))
        .collect();
    assert_eq!(
        names,
        [
            Some(vec!["Japan", "USA", "Europe"]),
            Some(vec!["USA"]),
            None,
            Some(vec!["Europe"]),
        ]
    );
    assert_eq!(files[1].territories, Some(Territories::EXPORT_NTSC));
    // Read whole, the file still hashes as stored.
    assert_eq!(
        files[0].sha1,
        <[u8; 20]>::from(sha1::Sha1::digest(fs::read(&files[0].path).unwrap()))
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_skipped_and_the_scan_goes_on() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let scratch = Scratch::new();
    let locked = scratch.0.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("hidden.md"), b"x").unwrap();
    fs::write(scratch.0.join("game.md"), b"y").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read_dir(&locked).is_ok(); // true only for a superuser
    let found = content::scan(&scratch.0, &content::GameDb::default());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    let found = found.unwrap();
    if !readable {
        assert_eq!(found.files.len(), 1);
        assert_eq!(found.skipped.len(), 1);
        assert_eq!(found.skipped[0].0, locked);
    }
    assert!(
        found
            .files
            .iter()
            .any(|f| f.path == scratch.0.join("game.md"))
    );
}

#[test]
fn bindings_use_libretro_joypad_ids_and_keep_off_the_default_hotkeys() {
    use input::{Button, Control, DEFAULT_KEYS, default_bindings};
    // RETRO_DEVICE_ID_JOYPAD_* in libretro.h.
    let ids = [
        (Button::B, 0),
        (Button::Y, 1),
        (Button::Select, 2),
        (Button::Start, 3),
        (Button::Up, 4),
        (Button::Down, 5),
        (Button::Left, 6),
        (Button::Right, 7),
        (Button::A, 8),
        (Button::X, 9),
        (Button::L, 10),
        (Button::R, 11),
    ];
    for (button, id) in ids {
        assert_eq!(button as u8, id, "{button:?}");
    }
    // Plan section 6: A S D are the pad's A B C and Q W E its X Y Z, which
    // are RetroPad Y B A and L X R.
    let key = |usage| DEFAULT_KEYS.iter().find(|k| k.0 == usage).unwrap().1;
    assert_eq!(
        [key(0x04), key(0x16), key(0x07)],
        [Button::Y, Button::B, Button::A]
    );
    assert_eq!(
        [key(0x14), key(0x1A), key(0x08)],
        [Button::L, Button::X, Button::R]
    );
    // Space, '.', and F1 to F12 are hotkeys and never drive a pad.
    let hotkeys = [0x2C, 0x37].into_iter().chain(0x3A..=0x45);
    let bound: Vec<u16> = default_bindings()
        .iter()
        .filter_map(|b| match b.control {
            Control::Key(usage) => Some(usage),
            Control::Gamepad(..) => None,
        })
        .collect();
    assert_eq!(bound.len(), DEFAULT_KEYS.len());
    for hotkey in hotkeys {
        assert!(!bound.contains(&hotkey), "{hotkey:#x}");
    }
}

#[test]
fn a_load_samples_the_held_pad_state_at_the_new_cut() {
    use input::{Button, Control, ControlChange, Input, ScriptedInput};
    let mut script = ScriptedInput::default();
    let control = Control::Gamepad(0, Button::Start);
    script.push(
        1,
        ControlChange {
            control,
            pressed: true,
        },
    );
    let rig = Rig::with(
        RuntimeOptions {
            input: Some(Input::new(script, input::default_bindings())),
            ..RuntimeOptions::default()
        },
        false,
    );
    rig.command(Command::Resume);
    rig.run(0, Duration::ZERO);
    rig.run(1, Duration::ZERO);
    assert_eq!(rig.entered.recv().unwrap(), 2);
    rig.runtime
        .send(2, Command::Load(0_u64.to_be_bytes().to_vec()))
        .unwrap();
    rig.script.send(Duration::ZERO).unwrap();
    rig.reply(2);
    assert_eq!(rig.entered.recv().unwrap(), 0);
    let expected = [(0, [0, 0]), (1, [8, 0]), (2, [8, 0]), (0, [8, 0])]
        .into_iter()
        .flat_map(|(field, masks)| pad_samples(field, Time::md(field * FIELD), masks))
        .collect::<Vec<_>>();
    assert_eq!(rig.pad_events.try_iter().collect::<Vec<_>>(), expected);
}

#[test]
fn a_field_resumed_after_a_stop_is_not_sampled_again() {
    use input::{Button, Control, ControlChange, Input, InputProvider};
    // A live device: every poll reports Start pressed, whatever the field.
    struct Held(Arc<AtomicU64>);
    impl InputProvider for Held {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            self.0.fetch_add(1, Ordering::Relaxed);
            change(ControlChange {
                control: Control::Gamepad(0, Button::Start),
                pressed: true,
            });
        }
    }
    let polls = Arc::new(AtomicU64::new(0));
    let mut input = Input::new(Held(Arc::clone(&polls)), input::default_bindings());
    let mut pushed = Vec::new();
    for (field, cut) in [(7, 0), (7, 300), (8, 800)] {
        input
            .latch(field, Time::md(cut), [None; 2], |event| {
                pushed.push(event);
                Ok(())
            })
            .unwrap();
    }
    assert_eq!(polls.load(Ordering::Relaxed), 2);
    let expected = pad_samples(7, Time::md(0), [8, 0])
        .chain(pad_samples(8, Time::md(800), [8, 0]))
        .map(|(_, event)| event)
        .collect::<Vec<_>>();
    assert_eq!(pushed, expected);
}

#[derive(Default)]
struct RecordingNull {
    device: NullAudioDevice,
    played: Arc<Mutex<Vec<StereoFrame>>>,
}

impl AudioDevice for RecordingNull {
    fn sample_rate(&self) -> std::num::NonZeroU32 {
        self.device.sample_rate()
    }

    fn start(&mut self, output: AudioOutput) {
        // These tests encode field IDs as DC levels and need the exact sample values.
        self.device.start(output.without_dc_blocker());
    }

    fn poll(&mut self, now: Duration) {
        self.device.advance(now, |frames| {
            self.played.lock().unwrap().extend_from_slice(frames);
        });
    }
}

#[test]
fn logged_field_accounts_add_up_to_the_time_between_field_starts() {
    use crate::diagnostics::{Entry, FieldParts};
    let rig = Rig::new();
    let accounts = Arc::new(Mutex::new(Vec::<FieldParts>::new()));
    let slips = Arc::new(Mutex::new(Vec::new()));
    let (sink, slip_sink) = (Arc::clone(&accounts), Arc::clone(&slips));
    rig.runtime
        .set_diagnostic_sink(Some(Box::new(move |_, entry| match entry {
            Entry::Field(parts) => sink.lock().unwrap().push(parts),
            Entry::Slip(late) => slip_sink.lock().unwrap().push(late),
            _ => {}
        })))
        .unwrap();
    rig.command(Command::Resume);
    let costs = [40, 40, 130, 40, 40, 500, 40, 40];
    let mut starts = Vec::new();
    for (field, percent) in (0..).zip(costs) {
        assert_eq!(rig.entered.recv().unwrap(), field);
        starts.push(rig.clock.now());
        rig.script.send(field_cost(field, percent)).unwrap();
    }
    assert_eq!(rig.entered.recv().unwrap(), 8);
    starts.push(rig.clock.now());
    let accounts = accounts.lock().unwrap();
    assert_eq!(accounts.len(), costs.len());
    for (field, parts) in accounts.iter().enumerate() {
        let interval = starts[field + 1].checked_sub(starts[field]).unwrap();
        assert_eq!(parts.interval(), interval, "field {field}");
        assert_eq!(
            parts.machine,
            field_cost(u64::try_from(field).unwrap(), costs[field]),
            "field {field}"
        );
        assert_eq!(parts.wait, interval.checked_sub(parts.machine).unwrap());
    }
    assert_eq!(slips.lock().unwrap().len(), 1);
}

#[test]
fn timer_paced_slow_audio_stays_audible_across_slips_and_mutes_on_pause() {
    const FIELDS: u64 = 120;
    for cost in [125, 200] {
        let recorder = RecordingNull::default();
        let played = Arc::clone(&recorder.played);
        let rig = Rig::with(
            RuntimeOptions {
                audio_device: Box::new(recorder),
                ..RuntimeOptions::default()
            },
            true,
        );
        rig.command(Command::Resume);
        for field in 0..FIELDS {
            rig.run(field, field_cost(field, cost));
        }
        assert_eq!(rig.entered.recv().unwrap(), FIELDS);
        let status = rig.runtime.status();
        let speed = if cost == 125 { 0.80 } else { 0.50 };
        assert!((status.speed - speed).abs() < 0.000_001, "{status:?}");
        assert!(status.slips > 0 && status.audio.primed, "{status:?}");
        assert_eq!(status.audio.band, AudioBand::PitchChanging);
        assert_eq!(status.audio.underruns, 0);
        let heard = std::mem::take(&mut *played.lock().unwrap());
        let first = heard.iter().position(|&frame| frame != [0; 2]).unwrap();
        let audible = &heard[first..];
        assert!(audible.len() > heard.len() * 9 / 10);
        assert!(
            audible
                .iter()
                .all(|&[left, right]| left > 0 && left == -right)
        );
        // Reference-scale field markers advance by one PCM count at unity
        // makeup and stay contiguous when the timer re-anchors.
        assert!(
            audible
                .windows(2)
                .all(|pair| [0, 1].contains(&(pair[1][0] - pair[0][0])))
        );

        rig.runtime.send(2, Command::Pause).unwrap();
        rig.script.send(Duration::ZERO).unwrap();
        rig.reply(2);
        assert_eq!(rig.runtime.status().audio.band, AudioBand::Muted);
        assert!(!rig.runtime.status().audio.primed);
        played.lock().unwrap().clear();
        rig.clock.advance(Duration::from_secs(1));
        rig.command(Command::Resume);
        assert_eq!(rig.entered.recv().unwrap(), FIELDS + 1);
        let paused = played.lock().unwrap();
        assert!(!paused.is_empty());
        assert!(paused.iter().all(|frame| *frame == [0; 2]));
    }
}

#[test]
fn discontinuities_replace_queued_pcm_and_prime_before_the_next_pull() {
    let recorder = RecordingNull::default();
    let played = Arc::clone(&recorder.played);
    let rig = Rig::with(
        RuntimeOptions {
            audio_device: Box::new(recorder),
            ..RuntimeOptions::default()
        },
        true,
    );
    let drained = || std::mem::take(&mut *played.lock().unwrap());
    // Each field produces a distinct constant stereo sample. Once the null
    // device pulls the new epoch, every nonzero sample must belong to it.
    let check_prime =
        |start, next, eligible: std::ops::Range<i16>| {
            for field in start..next {
                rig.run(field, field_cost(field, 90));
            }
            let audio = rig
                .runtime
                .events()
                .iter()
                .find_map(|event| match event {
                    Event::Audio(audio) if audio.primed => Some(audio),
                    _ => None,
                })
                .unwrap();
            assert!(audio.fill >= audio.target);
            assert_eq!(rig.entered.recv().unwrap(), next);
            let heard = drained();
            assert!(heard.iter().any(|frame| *frame != [0; 2]));
            // The default reference-scale session has no desktop makeup.
            assert!(heard.iter().all(|&[left, right]| {
                left == -right && (left == 0 || eligible.contains(&left))
            }));
            assert!(rig.runtime.status().audio.primed);
        };

    rig.command(Command::Resume);
    check_prime(0, 6, 1..7);
    rig.runtime.send(2, Command::Pause).unwrap();
    rig.script.send(Duration::ZERO).unwrap();
    // The reply names the cut the pause was admitted at (reference 337).
    let Reply::Paused(cut) = rig.reply(2) else {
        panic!("a pause replies with its cut");
    };
    assert_eq!(cut, rig.runtime.status().cut);
    assert_eq!(rig.runtime.status().audio.fill, 0);
    assert!(!rig.runtime.status().audio.primed);
    drained();
    rig.clock.advance(Duration::from_secs(1));
    rig.command(Command::Resume);
    assert!(drained().iter().all(|frame| *frame == [0; 2]));
    assert!(!rig.runtime.status().audio.primed);
    check_prime(7, 13, 8..14);

    rig.runtime
        .send(3, Command::Load(2_u64.to_be_bytes().to_vec()))
        .unwrap();
    rig.script.send(Duration::ZERO).unwrap();
    rig.reply(3);
    assert_eq!(rig.runtime.status().cut, Time::md(2 * FIELD));
    assert_eq!(rig.runtime.status().audio.fill, 0);
    assert!(!rig.runtime.status().audio.primed);
    drained();
    check_prime(2, 8, 3..9);
}

#[test]
fn deadline_before_the_emulated_anchor_uses_the_host_anchor() {
    let host = Duration::from_secs(7);
    let hz = Ratio {
        numerator: HZ.get(),
        denominator: NonZeroU64::MIN,
    };
    assert_eq!(pacing::Pacer::new(host, 200, hz).due(199), host);
}

#[test]
fn clearing_a_breakpoint_interrupted_step_unmutes_resume() {
    let (rt, _) = Runtime::spawn(VirtualClock::default(), None, |_| Ok(native(None))).unwrap();
    let reply = |tag, cmd| {
        rt.send(tag, cmd).unwrap();
        rt.events()
            .iter()
            .find_map(|event| match event {
                Event::Command {
                    tag: received,
                    result,
                } => {
                    assert_eq!(received, tag);
                    Some(result.unwrap())
                }
                _ => None,
            })
            .unwrap()
    };
    let Reply::Rule(bp) = reply(
        1,
        Command::SetRule(Rule {
            source: top_session::M68K,
            selector: RuleSelector::Instruction { pc: 0x208 },
        }),
    ) else {
        panic!("missing breakpoint")
    };
    let Reply::Rule(step) = reply(2, Command::Step(StepUnit::Field)) else {
        panic!("missing step")
    };
    let reason = rt
        .events()
        .iter()
        .find_map(|event| match event {
            Event::Stopped(reason) => Some(reason),
            _ => None,
        })
        .unwrap();
    assert!(reason.step_pending);
    assert_eq!(reason.stops[0].rule_id, bp);
    reply(3, Command::ClearRule(step));
    reply(4, Command::Resume);
    assert_eq!(rt.status().audio.band, AudioBand::Dynamic);
    rt.shutdown().unwrap();
}

#[cfg(unix)]
fn restrict_mode(path: &std::path::Path) -> (u32, u32, u32) {
    use std::os::unix::fs::PermissionsExt;
    // When this account has a supplementary group, give the old inode a
    // group a newly created neighbour would not inherit.
    let gid = unix_metadata(path).2;
    let groups = std::process::Command::new("id").arg("-G").output().unwrap();
    assert!(groups.status.success());
    if let Some(other) = std::str::from_utf8(&groups.stdout)
        .unwrap()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .find(|&group| group != gid)
    {
        std::os::unix::fs::chown(path, None, Some(other)).unwrap();
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o610)).unwrap();
    unix_metadata(path)
}

#[cfg(unix)]
fn unix_metadata(path: &std::path::Path) -> (u32, u32, u32) {
    use std::os::unix::fs::MetadataExt;
    let original = std::fs::metadata(path).unwrap();
    (original.mode(), original.uid(), original.gid())
}

/// The library folder editor adds and removes `content_paths` through the
/// atomic save; keys and binding rows this build does not know survive.
#[test]
fn config_library_folders_round_trip_and_keep_unknown_keys() {
    use config::ConfigFile;
    use std::path::{Path, PathBuf};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = r#"
future = { mode = "arcade" }
content_paths = ["roms"]

[[bindings]]
control = { Mouse = 1 }
port = "One"
button = "B"
"#;
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert!(file.settings.add_content_path("more games".into()));
    file.settings
        .game_boards
        .insert("synthetic-content-key".into(), "eeprom-sega-x24c01".into());
    assert!(!file.settings.add_content_path("roms".into()));
    file.save().unwrap();
    let mut reopened = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(
        reopened.settings.content_paths,
        [PathBuf::from("roms"), PathBuf::from("more games")]
    );
    assert_eq!(
        reopened.settings.game_boards["synthetic-content-key"],
        "eeprom-sega-x24c01"
    );
    assert!(reopened.settings.remove_content_path(Path::new("roms")));
    assert!(!reopened.settings.remove_content_path(Path::new("roms")));
    reopened.save().unwrap();
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["future"]["mode"].as_str(), Some("arcade"));
    assert_eq!(
        raw["content_paths"].as_array().unwrap(),
        &[toml::Value::from("more games")]
    );
    let rows = raw["bindings"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row.get("control").and_then(|c| c.get("Mouse")).is_some())
    );
}

/// Both binding layers and the hotkeys survive a save and a reload; a
/// game's override row this build cannot read is kept in place (Q72, Q95).
#[test]
fn config_binding_layers_round_trip() {
    use config::{ConfigFile, ConfigWarning};
    use input::{Button, Control, Port, RowOverride};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = r#"
[[game_bindings.synthetic-content-key]]
port = "One"
button = "Start"
controls = [{ Key = 44 }]

[[game_bindings.synthetic-content-key]]
port = "One"
button = "B"
controls = [{ Mouse = 1 }]
"#;
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert!(matches!(
        file.warnings(),
        [ConfigWarning::GameBinding { game, row: 2, .. }] if game == "synthetic-content-key"
    ));
    let rows = &file.settings.game_bindings["synthetic-content-key"];
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].controls, [Control::Key(44)]);
    file.settings
        .game_bindings
        .get_mut("synthetic-content-key")
        .unwrap()
        .push(RowOverride {
            port: Port::Two,
            button: Button::A,
            controls: Vec::new(),
            extra: toml::Table::new(),
        });
    input::assign(
        &mut file.settings.bindings,
        Control::Key(0x1d),
        Port::One,
        Button::Y,
    );
    file.settings
        .hotkeys
        .insert("toggle_pause".into(), "Ctrl+P".into());
    file.save().unwrap();
    let reopened = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(reopened.settings, file.settings);
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let rows = raw["game_bindings"]["synthetic-content-key"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows[1]["controls"][0].get("Mouse").is_some());
    assert_eq!(raw["hotkeys"]["toggle_pause"].as_str(), Some("Ctrl+P"));
}

/// The reference 342 review's case: rebinding Return to the Start row it already
/// presses, then saving, keeps the binding's unknown fields (F10b).
#[test]
fn config_no_op_rebind_keeps_unknown_binding_fields() {
    use config::ConfigFile;
    use input::{Button, Control, Port};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = r#"
[[bindings]]
control = { Key = 40 }
port = "One"
button = "Start"
future = { repeat = "turbo" }
"#;
    std::fs::write(&path, source).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    let before = file.settings.bindings.clone();
    input::assign(
        &mut file.settings.bindings,
        Control::Key(40),
        Port::One,
        Button::Start,
    );
    assert_eq!(file.settings.bindings, before);
    file.save().unwrap();
    let raw: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let rows = raw["bindings"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["future"]["repeat"].as_str(), Some("turbo"));
}

/// A config file as a player edits it: comments, an unknown table, rows
/// out of the order this build writes them, a game's overrides Up before
/// Start (the reference 342 review's order).
const EDITED_CONFIG: &str = r#"# My Tower of Power settings.
version = 1
content_paths = ["roms"]

# Not a setting this build knows.
[future]
mode = "arcade" # kept as written

[options]
# Japanese consoles only.
region = "jp"
md_pad_1 = "6"

# Start before Up, the reverse of what this build writes.
[[bindings]]
control = { Key = 44 }
port = "One"
button = "Start"

[[bindings]]
control = { Key = 82 } # the arrow key
port = "One"
button = "Up"

[[game_bindings.synthetic-game]]
port = "One"
button = "Up"
controls = [{ Key = 26 }]

# Space starts this game.
[[game_bindings.synthetic-game]]
port = "One"
button = "Start"
controls = [{ Key = 44 }]
"#;

/// The reference 342 review's case: rebinding Start to the key it already has, in
/// a file whose rows are not in the order this build writes, writes
/// nothing: the file keeps its bytes, comments and inode.
#[cfg(unix)]
#[test]
fn config_save_with_nothing_changed_leaves_the_file_alone() {
    use config::ConfigFile;
    use input::{Button, Control, Port};
    use std::os::unix::fs::MetadataExt;
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    std::fs::write(&path, EDITED_CONFIG).unwrap();
    let inode = std::fs::metadata(&path).unwrap().ino();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    let start = Control::Key(44);
    input::assign(&mut file.settings.bindings, start, Port::One, Button::Start);
    let game = "synthetic-game";
    let stored = file.settings.game_bindings[game].clone();
    let mut layer = input::effective(&file.settings.bindings, &stored);
    input::assign(&mut layer, start, Port::One, Button::Start);
    let rows = input::overrides_for(&file.settings.bindings, &layer, &stored);
    file.settings.game_bindings.insert(game.into(), rows);
    // A folder added and taken away again is no change either.
    file.settings.add_content_path("more".into());
    file.settings
        .remove_content_path(std::path::Path::new("more"));
    file.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), EDITED_CONFIG);
    assert_eq!(
        std::fs::metadata(&path).unwrap().ino(),
        inode,
        "not rewritten"
    );
}

/// A real change rewrites only what changed: every comment, the unknown
/// table, the order of the sections and of the rows stay as the player
/// wrote them.
#[test]
fn config_save_keeps_the_rest_of_the_file() {
    use config::ConfigFile;
    use input::{Button, Control, Port};
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    std::fs::write(&path, EDITED_CONFIG).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    file.settings.options.insert("region".into(), "us".into());
    file.settings.add_content_path("more".into());
    let game = "synthetic-game";
    let stored = file.settings.game_bindings[game].clone();
    let mut layer = input::effective(&file.settings.bindings, &stored);
    input::assign(&mut layer, Control::Key(0x11), Port::One, Button::Start);
    let rows = input::overrides_for(&file.settings.bindings, &layer, &stored);
    file.settings.game_bindings.insert(game.into(), rows);
    file.save().unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    for line in EDITED_CONFIG.lines().filter(|line| line.contains('#')) {
        assert!(written.contains(line), "lost {line:?} from:\n{written}");
    }
    assert!(written.contains("region = \"us\""), "{written}");
    assert!(written.contains("controls = [{ Key = 17 }]"), "{written}");
    let at = |text: &str| {
        written
            .find(text)
            .unwrap_or_else(|| panic!("{text:?} in:\n{written}"))
    };
    let order = [
        "# My Tower",
        "content_paths",
        "[future]",
        "[options]",
        "button = \"Start\"",
        "button = \"Up\"",
        "[[game_bindings.synthetic-game]]",
        "controls = [{ Key = 26 }]",
        "# Space starts this game.",
    ];
    for pair in order.windows(2) {
        assert!(at(pair[0]) < at(pair[1]), "{pair:?} in:\n{written}");
    }
    let reopened = ConfigFile::open(path).unwrap();
    assert_eq!(reopened.settings, file.settings);
}

/// A host about to stop a game commits its save first, so a failure
/// arrives while the game still runs (reference 341). The pages stay dirty: the
/// next commit writes them.
#[cfg(unix)]
#[test]
fn commit_save_reports_the_write_and_keeps_failed_pages_dirty() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = Scratch::new();
    let saves = dir.0.join("saves");
    fs::create_dir(&saves).unwrap();
    let path = saves.join("game.srm");
    let (rt, _frames) = Runtime::spawn(VirtualClock::default(), Some(path.clone()), |initial| {
        Ok(native(initial))
    })
    .unwrap();
    let commit = |rt: &Runtime| rt.commit_save().unwrap().recv().unwrap();
    // Nothing written yet: nothing to commit.
    commit(&rt).unwrap();
    assert!(!path.exists());
    fs::set_permissions(&saves, fs::Permissions::from_mode(0o555)).unwrap();
    rt.send(1, Command::Step(StepUnit::Field)).unwrap();
    while !matches!(rt.events().recv().unwrap(), Event::Stopped(_)) {}
    let refused = commit(&rt);
    let existed_before_retry = path.exists();
    fs::set_permissions(&saves, fs::Permissions::from_mode(0o755)).unwrap();
    // A superuser writes anyway; the rest of the test still holds.
    if let Err(error) = refused {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(!existed_before_retry);
        commit(&rt).unwrap();
    }
    assert_eq!(fs::read(&path).unwrap()[0], 0xa5);
    // Committed: the stop has nothing left to write, and still succeeds.
    fs::set_permissions(&saves, fs::Permissions::from_mode(0o555)).unwrap();
    let stopped = rt.shutdown();
    fs::set_permissions(&saves, fs::Permissions::from_mode(0o755)).unwrap();
    stopped.unwrap();
}

#[test]
fn gun_device_and_overlays_global_and_game_options_round_trip() {
    use crate::config::ConfigFile;
    let scratch = Scratch::new();
    let path = scratch.0.join("gun-config.toml");
    let mut file = ConfigFile::open_desktop(path.clone()).unwrap();
    file.settings
        .options
        .insert("md_pad_2".into(), "menacer".into());
    file.settings
        .options
        .insert("md_gun_crosshair".into(), "off".into());
    file.settings
        .options
        .insert("md_gun_shot_marker".into(), "on".into());
    file.settings.game_options.insert(
        "synthetic-gun".into(),
        [
            ("md_pad_2".into(), "justifiers".into()),
            ("md_gun_crosshair".into(), "on".into()),
            ("md_gun_shot_marker".into(), "off".into()),
        ]
        .into(),
    );
    file.save().unwrap();
    let expected = file.settings.clone();
    drop(file);
    let file = ConfigFile::open_desktop(path).unwrap();
    assert_eq!(file.settings, expected);
}

#[test]
fn workspace_admits_edits_only_when_paused_and_publishes_changes() {
    let (rt, _) = Runtime::spawn(VirtualClock::default(), None, |_| Ok(native(None))).unwrap();
    let send = |tag, cmd| {
        rt.send(tag, cmd).unwrap();
        rt.events()
            .iter()
            .find_map(|event| match event {
                Event::Command {
                    tag: received,
                    result,
                } if received == tag => Some(result),
                _ => None,
            })
            .unwrap()
    };
    let space = AddressSpace(3);
    let read = || {
        rt.inspect(move |probe, _| {
            let mut bytes = [0; 2];
            probe.unwrap().peek(space, 0, &mut bytes).unwrap();
            bytes
        })
        .unwrap()
        .recv()
        .unwrap()
    };
    let before = read();
    let after = before.map(|b| !b);
    let write = || Command::Workspace(WorkspaceCommand::Write(space, 0, after.to_vec()));
    assert!(matches!(send(1, write()), Ok(Reply::Done)));
    assert_eq!(read(), after);
    assert!(rt.status().debug_modified);
    send(2, Command::Workspace(WorkspaceCommand::Undo)).unwrap();
    assert_eq!(read(), before);
    send(3, Command::Resume).unwrap();
    assert!(matches!(send(4, write()), Err(CommandError::MustBePaused)));
    assert_eq!(read(), before);
    for action in [
        WorkspaceCommand::Undo,
        WorkspaceCommand::Redo,
        WorkspaceCommand::Freeze(space, 0, 1),
        WorkspaceCommand::Poke(top_host_api::RegisterPoke {
            master: top_session::M68K,
            name: "D0",
            value: 1,
        }),
        WorkspaceCommand::Refine(top_host_api::MemorySearchRefinement::Changed),
    ] {
        assert!(matches!(
            send(6, Command::Workspace(action)),
            Err(CommandError::MustBePaused)
        ));
    }
    send(5, Command::Workspace(WorkspaceCommand::Bus(true))).unwrap();
    assert_eq!(
        rt.inspect(|probe, _| probe.unwrap().bus_irq_telemetry())
            .unwrap()
            .recv()
            .unwrap(),
        Some(true)
    );
}

#[test]
fn inspect_hands_out_the_active_entry_list() {
    let (rt, _) = Runtime::spawn(VirtualClock::default(), None, |_| Ok(native(None))).unwrap();
    let inspected = rt.inspect(|_, inspected| inspected).unwrap();
    let Inspected {
        report, entries, ..
    } = inspected.recv().unwrap();
    for (key, value) in &report.options {
        let row = entries.iter().find(|row| row.id == *key).unwrap();
        assert_eq!(row.value, *value, "{key}");
    }
    assert_eq!(refused_class(IntegrityClaim::Hardcore, &entries), None);
}

#[test]
fn the_host_adds_the_patches_of_its_content() {
    let patch = patch_entry(0, vec![[1; 32], [2; 32], [3; 32]]);
    let options = RuntimeOptions {
        content: vec![patch.clone()],
        ..RuntimeOptions::default()
    };
    let (rt, _) =
        Runtime::spawn_with(VirtualClock::default(), None, options, |_| Ok(native(None))).unwrap();
    let inspected = rt.inspect(|_, inspected| inspected).unwrap();
    assert!(inspected.recv().unwrap().entries.contains(&patch));
}

/// The PC Engine report is empty, so the list takes the depth from the
/// session's option.
#[test]
fn an_option_the_report_leaves_out_is_listed_with_its_live_value() {
    let rom = [0xea; 0x2000];
    let profile = top_core::pce::PceProfile::default();
    let mut session = top_session::PceSession::boot(profile, &rom, NonZeroU64::MIN).unwrap();
    session.set_run_ahead(NonZeroU8::new(1));
    let Inspected {
        report, entries, ..
    } = Inspected::of(&mut session, &[]);
    assert!(report.options.is_empty());
    let key = top_session::PCE_RUN_AHEAD_KEY;
    let row = entries.iter().find(|row| row.id == key).unwrap();
    assert_eq!((row.value.as_str(), row.default), ("1", false));
    assert_eq!(
        refused_class(IntegrityClaim::Hardcore, &entries),
        Some(EnhancementClass::InformedPresentation)
    );
}

#[test]
fn enabled_cheats_are_rows_of_the_list() {
    use top_cheats::{Patch, Patches};
    use top_host_api::wire::{Entry, EntryKind};
    let code = |address| Patch::RamByte { address, value: 5 };
    let mut session = native(None);
    session.set_cheats(Patches::from_patches([code(0xff_0010), code(0xff_0011)]));
    let row = |entries: &[Entry], id: &str| {
        let row = entries.iter().find(|row| row.id == id)?;
        Some((row.kind, row.value.clone()))
    };
    let entries = Inspected::of(&mut session, &[]).entries;
    let cheat = |value: &str| Some((EntryKind::Cheat, value.to_owned()));
    assert_eq!(row(&entries, "cheat:0"), cheat("ram:FF0010:05"));
    assert_eq!(row(&entries, "cheat:1"), cheat("ram:FF0011:05"));
    assert_eq!(row(&entries, "unlisted:machine-altering"), None);

    // A run that had cheats keeps the class after they are off.
    session.set_cheats(Patches::new());
    let entries = Inspected::of(&mut session, &[]).entries;
    assert_eq!(row(&entries, "cheat:0"), None);
    assert!(row(&entries, "unlisted:machine-altering").is_some());
}

/// Synthetic NGCD firmware: release the Z80 onto a NOP sled, then count in D0.
pub(crate) fn ngcd_debug_session() -> top_session::NgcdSession {
    use top_core::ngcd::prelude::*;
    use top_core::{
        System,
        ngcd::{Board, Firmware, Profile, Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN},
    };
    let mut rom = vec![0; SYSTEM_ROM_LEN];
    rom[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let code: [u16; 7] = [
        0x13fc, 1, 0x00ff, 0x0183, // c00100: move.b #1,$ff0183
        0x7002, // c00108: moveq #2,d0
        0x5280, // c0010a: addq.l #1,d0
        0x60fc, // c0010c: bra.s c0010a
    ];
    for (bytes, word) in rom[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
    let profile = Profile {
        board: Board::EarlyTop,
        region: Region::Japan,
    };
    top_session::NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_media(
            profile,
            firmware,
            None,
            NonZeroU64::MIN,
            Box::default(),
            None,
        )
        .unwrap(),
    )
}

/// T-NEO-DBG0 desktop smoke: the runtime commands the desktop debugger sends
/// stop a Neo Geo CD on a 68000 breakpoint, then step the Z80.
#[test]
fn ngcd_desktop_breakpoint_smoke_stops_the_68000_and_steps_the_z80() {
    let (rt, _) =
        Runtime::spawn(VirtualClock::default(), None, |_| Ok(ngcd_debug_session())).unwrap();
    let reply = |tag, cmd| {
        rt.send(tag, cmd).unwrap();
        rt.events()
            .iter()
            .find_map(|event| match event {
                Event::Command {
                    tag: received,
                    result,
                } => {
                    assert_eq!(received, tag);
                    Some(result.unwrap())
                }
                _ => None,
            })
            .unwrap()
    };
    let stopped = || {
        rt.events()
            .iter()
            .find_map(|event| match event {
                Event::Stopped(reason) => Some(reason),
                _ => None,
            })
            .unwrap()
    };
    let cpus = rt
        .inspect(|probe, _| {
            probe.map(|probe| probe.cpus().iter().map(|cpu| cpu.name).collect::<Vec<_>>())
        })
        .unwrap();
    let Reply::Rule(bp) = reply(
        1,
        Command::SetRule(Rule {
            source: top_session::NEO_M68K,
            selector: RuleSelector::Instruction { pc: 0xc0_010a },
        }),
    ) else {
        panic!("missing breakpoint")
    };
    assert_eq!(cpus.recv().unwrap(), Some(vec!["68000", "Z80"]));
    reply(2, Command::Resume);
    let reason = stopped();
    assert_eq!(reason.stops[0].rule_id, bp);
    assert_eq!(reason.stops[0].source, top_session::NEO_M68K);
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::Instruction { pc: 0xc0_010a }
    );
    reply(3, Command::ClearRule(bp));
    let Reply::Rule(step) = reply(
        4,
        Command::Step(StepUnit::Instruction {
            master: top_session::NEO_Z80,
        }),
    ) else {
        panic!("missing step")
    };
    let reason = stopped();
    assert_eq!(reason.stops[0].rule_id, step);
    assert_eq!(reason.stops[0].source, top_session::NEO_Z80);
    assert!(!reason.step_pending);
    rt.shutdown().unwrap();
}
