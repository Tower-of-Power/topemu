// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{AudioOutput, FrameReceiver, Runtime, tests::VirtualClock};
use std::{
    cell::RefCell,
    num::{NonZeroU8, NonZeroU32, NonZeroU64},
    rc::Rc,
};
use top_host_api::{AudioSink, CoreSession, PcmBatch};
use top_session::{
    DebugSession,
    profile::{Callbacks, Stage},
};

// The profiling boundary is the actual native run-chunk entry, inside the
// retained run. Nested scheduler scopes must not count as additional chunks.
struct Injection {
    runtime: Rc<Runtime>,
    user: bool,
    third: usize,
    chunks: usize,
    depth: usize,
}
thread_local! {
    static INJECTION: RefCell<Option<Injection>> = const { RefCell::new(None) };
}
fn enter(stage: Stage) {
    if stage == Stage::Scheduler {
        INJECTION.with_borrow_mut(|state| {
            if let Some(state) = state {
                if state.depth == 0 {
                    if state.chunks == state.third {
                        state
                            .runtime
                            .send(
                                700,
                                if state.user {
                                    Command::UserPause
                                } else {
                                    Command::Pause
                                },
                            )
                            .unwrap();
                    }
                    state.chunks += 1;
                }
                state.depth += 1;
            }
        });
    }
}
fn exit(stage: Stage) {
    if stage == Stage::Scheduler {
        INJECTION.with_borrow_mut(|state| {
            if let Some(state) = state {
                state.depth -= 1;
            }
        });
    }
}
const HOOKS: Callbacks = Callbacks {
    inclusive_regions: false,
    enter,
    exit,
    work: |_, _| {},
    sampling: None,
};

struct MarkedNative {
    native: DebugSession,
    ahead: bool,
}
struct Markers<'a>(&'a mut dyn AudioSink);
impl AudioSink for Markers<'_> {
    fn push(&mut self, batch: PcmBatch<'_>) {
        // Encode the canonical sample position, so a dropped/duplicated sample
        // cannot hide behind silence or identical successive fields.
        let frames: Vec<_> = (0..batch.frames.len())
            .map(|i| {
                let sample = i16::try_from(batch.first + i as u64 + 1).unwrap();
                [sample, -sample]
            })
            .collect();
        self.0.push(PcmBatch {
            frames: &frames,
            ..batch
        });
    }
}
impl RuntimeSession for MarkedNative {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.native
    }
    fn presenter_session(&mut self) -> Option<&mut DebugSession> {
        Some(&mut self.native)
    }
    fn cut(&self) -> top_host_api::Time {
        self.native.cut()
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        self.native.ticks_per_second()
    }
    fn pause_handle(&mut self) -> Option<PauseHandle> {
        self.native.pause_handle().ok()
    }
    fn slot_ready(&self) -> bool {
        self.native.slot_ready()
    }
    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.native
            .load_slot(bytes)
            .map(|_| ())
            .map_err(GuardError::Load)
    }
    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.native.undo_load()
    }
    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut EffectJournal,
        index: u64,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.native.run_native_field(
            self.ahead.then(|| NonZeroU8::new(4).unwrap()),
            journal,
            index,
            ctl,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Markers(out.audio),
                effects: out.effects,
            },
        )
    }
}
#[derive(Clone, Default)]
struct Device(Arc<Mutex<Option<AudioOutput>>>);
impl AudioDevice for Device {
    fn sample_rate(&self) -> NonZeroU32 {
        NonZeroU32::new(48_000).unwrap()
    }
    fn start(&mut self, output: AudioOutput) {
        // The marked samples are positions, not a sound.
        *self.0.lock().unwrap() = Some(output.without_dc_blocker());
    }
}
impl Device {
    fn pull(&self, count: usize) -> Vec<[i16; 2]> {
        let mut frames = vec![[0; 2]; count];
        self.0.lock().unwrap().as_mut().unwrap().pull(&mut frames);
        frames
    }
}
struct Rig<'a> {
    driver: Driver<'a>,
    runtime: Rc<Runtime>,
    device: Device,
    frames: FrameReceiver,
}
impl<'a> Rig<'a> {
    fn new(clock: &'a VirtualClock, ahead: bool) -> Self {
        Self::of(clock, move |initial| MarkedNative {
            native: crate::tests::native(initial),
            ahead,
        })
    }
    fn of<S: RuntimeSession + 'static>(
        clock: &'a VirtualClock,
        session: impl FnOnce(Option<&[u8]>) -> S,
    ) -> Self {
        let (commands, inbox) = mpsc::channel();
        let (outbox, events) = crate::events::channel();
        let (video, frames) = crate::video::frames();
        let status = Arc::default();
        let device = Device::default();
        let (driver, pause) = setup(
            clock,
            Ok(None),
            |initial| Ok(session(initial)),
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::clone(&status),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::new(device.clone()),
            AudioConfig::default(),
        )
        .unwrap();
        let runtime = Rc::new(Runtime {
            content_id: Arc::default(),
            audio_monitor: driver.audio.monitor(),
            commands,
            events,
            status,
            pause,
            core: None,
        });
        Self {
            driver,
            runtime,
            device,
            frames,
        }
    }
    fn command(&mut self, command: Command) {
        self.runtime.send(1, command).unwrap();
        assert!(!self.driver.admit_commands());
        self.runtime.events().try_iter().for_each(drop);
    }
    fn inject(&mut self, third: usize, user: bool) -> usize {
        INJECTION.set(Some(Injection {
            runtime: Rc::clone(&self.runtime),
            user,
            third,
            chunks: 0,
            depth: 0,
        }));
        self.driver
            .session
            .presenter_session()
            .unwrap()
            .set_profiling(Some(HOOKS));
        self.driver.run(false);
        self.driver
            .session
            .presenter_session()
            .unwrap()
            .set_profiling(None);
        let injection = INJECTION.take().unwrap();
        assert_eq!(injection.depth, 0);
        assert!(!self.driver.admit_commands());
        self.runtime.events().try_iter().for_each(drop);
        injection.chunks
    }
    fn drain(&mut self) -> Vec<[i16; 2]> {
        self.device.pull(self.driver.audio.status().fill)
    }
}

#[test]
fn user_pause_at_each_third_keeps_device_samples_contiguous_across_resume() {
    for third in 0..3 {
        for ahead in [false, true] {
            for drain_while_paused in [false, true] {
                let clock = VirtualClock::default();
                let (mut reference, mut paused) =
                    (Rig::new(&clock, ahead), Rig::new(&clock, ahead));
                reference.command(Command::Resume);
                paused.command(Command::Resume);
                for _ in 0..3 {
                    reference.driver.run(false);
                    paused.driver.run(false);
                }
                reference.driver.run(false);
                assert_eq!(
                    paused.inject(third, true),
                    3,
                    "only the retained field runs"
                );
                assert!(paused.runtime.status().paused && paused.runtime.status().slot_ready);
                assert_eq!(paused.driver.session.cut(), reference.driver.session.cut());
                let FramePacket::Software(picture) = paused.frames.take().unwrap() else {
                    panic!("completed retained picture");
                };
                assert_eq!(picture.as_frame().field.unwrap().index, 3);
                assert!(picture.as_frame().field.unwrap().complete);
                let fill = paused.driver.audio.status().fill;
                paused.command(Command::FastForward(true));
                paused.command(Command::FastForward(false));
                assert_eq!(paused.driver.audio.status().fill, fill);
                let expected = reference.drain();
                assert!(!expected.is_empty() && expected.iter().all(|sample| sample[0] > 0));
                let mut actual = Vec::new();
                if drain_while_paused {
                    actual.extend(paused.drain());
                    assert_eq!(paused.device.pull(128), vec![[0; 2]; 128]);
                    assert_eq!(paused.driver.audio.status().underruns, 0);
                }
                paused.command(Command::Resume);
                if !drain_while_paused {
                    actual.extend(paused.drain());
                }
                assert_eq!(actual, expected, "paused field and earlier queued samples");
                for _ in 0..4 {
                    reference.driver.run(false);
                    paused.driver.run(false);
                }
                assert!(paused.driver.audio.status().primed);
                let (resumed, through) = (paused.drain(), reference.drain());
                if drain_while_paused {
                    // The paused run resumes with an empty queue, so it primes
                    // again, and rate control does not read a priming queue.
                    // The reference's queue was emptied during playback, so
                    // the reference follows a slowdown and stretches its
                    // output: 3577 samples against 3211, for example.
                    assert_eq!(
                        [resumed.first(), resumed.last()],
                        [through.first(), through.last()]
                    );
                    assert!(
                        resumed
                            .windows(2)
                            .all(|pair| (0..=1).contains(&(pair[1][0] - pair[0][0]))),
                        "resampler resumes without a gap or a step back"
                    );
                } else {
                    assert_eq!(
                        resumed, through,
                        "resampler resumes without a gap or duplicate"
                    );
                }
            }
        }
    }
}

#[test]
fn debugger_pause_uses_a_precise_chunk_cut_and_user_pause_completes_the_field() {
    let clock = VirtualClock::default();
    let mut reference = Rig::new(&clock, false);
    reference.command(Command::Resume);
    reference.driver.run(false);
    let field_end = reference.driver.session.cut();
    let mut rig = Rig::new(&clock, false);
    rig.command(Command::Resume);
    rig.inject(0, false);
    assert_eq!(rig.runtime.status().cut.edge, 896_040);
    assert!(rig.runtime.status().paused && !rig.runtime.status().slot_ready);
    assert_eq!(rig.driver.audio.status().fill, 0);
    rig.command(Command::Resume);
    // The user command is admitted at the precise partial cut, before another run.
    rig.command(Command::UserPause);
    assert_eq!(rig.runtime.status().cut, field_end);
    assert!(rig.runtime.status().slot_ready);
    assert!(rig.driver.audio.status().fill > 0);
}

#[test]
fn user_pause_at_existing_boundaries_does_not_run_a_field() {
    let clock = VirtualClock::default();
    let mut rig = Rig::new(&clock, false);
    rig.command(Command::Resume);
    // Startup begins inside the opening raster field: finish it once.
    rig.command(Command::UserPause);
    assert_eq!(rig.driver.field, 1);
    assert!(rig.runtime.status().slot_ready);
    rig.command(Command::Resume);
    let saved = rig
        .driver
        .session
        .presenter_session()
        .unwrap()
        .save_slot("first")
        .unwrap();
    let cut = rig.driver.session.cut();
    let index = rig.driver.field;
    rig.command(Command::UserPause);
    assert_eq!(rig.runtime.status().cut, cut);
    assert_eq!(rig.driver.field, index);
    assert!(rig.runtime.status().slot_ready);
    let _picture = rig.frames.take().unwrap();
    rig.command(Command::Resume);
    rig.driver.run(false);
    let before_load = rig.driver.session.cut();
    rig.command(Command::Load(saved));
    assert!(!rig.runtime.status().paused);
    assert_eq!(rig.runtime.status().cut, cut);
    let index = rig.driver.field;
    rig.command(Command::UserPause);
    assert_eq!(rig.runtime.status().cut, cut);
    assert_eq!(rig.driver.field, index);
    assert!(!rig.runtime.status().slot_ready);
    assert!(
        rig.driver
            .session
            .presenter_session()
            .unwrap()
            .sealed_video()
            .is_none()
    );
    rig.command(Command::Resume);
    rig.command(Command::UndoLoad);
    assert_eq!(rig.runtime.status().cut, before_load);
    rig.command(Command::UserPause);
    assert_eq!(rig.runtime.status().cut, before_load);
    assert_eq!(rig.driver.field, index);
    assert!(!rig.runtime.status().slot_ready);
}

#[test]
fn notice_pause_reports_whether_it_paused_a_running_game() {
    fn notice(rig: &mut Rig<'_>) -> bool {
        rig.runtime.send(9, Command::NoticePause).unwrap();
        assert!(!rig.driver.admit_commands());
        rig.runtime
            .events()
            .try_iter()
            .find_map(|event| match event {
                crate::Event::Command {
                    tag: 9,
                    result: Ok(Reply::NoticePaused(paused)),
                } => Some(paused),
                _ => None,
            })
            .expect("a NoticePaused reply")
    }
    let clock = VirtualClock::default();
    let mut rig = Rig::new(&clock, false);
    rig.command(Command::Resume);
    assert!(notice(&mut rig));
    assert!(rig.runtime.status().paused && rig.runtime.status().slot_ready);
    // Already paused, by the player or an earlier notice: not this one's pause.
    assert!(!notice(&mut rig));
    rig.command(Command::Resume);
    rig.command(Command::UserPause);
    assert!(!notice(&mut rig));
}

/// The player sees the choice at once, without a frame of the machine.
#[test]
fn an_option_that_redraws_the_held_picture_shows_it_while_paused() {
    use top_session::vb::VB_3D_KEY;

    let clock = VirtualClock::default();
    let mut rig = Rig::of(&clock, |_| {
        crate::launch::vb::open(vec![0; 0x400].into(), None, []).unwrap()
    });
    let width = |rig: &mut Rig<'_>| match rig.frames.take() {
        Some(FramePacket::Software(frame)) => Some(frame.as_frame().width),
        Some(_) => panic!("a picture of the console"),
        None => None,
    };
    rig.command(Command::Resume);
    rig.driver.run(false);
    rig.command(Command::Pause);
    assert_eq!(width(&mut rig), Some(384));
    assert_eq!(width(&mut rig), None, "the pause itself shows nothing");
    let cut = rig.driver.session.cut();
    for (value, shown) in [
        ("side-by-side", Some(768)),
        ("left", Some(384)),
        // No such value, so nothing is drawn.
        ("none", None),
    ] {
        rig.command(Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: VB_3D_KEY.into(),
                value: value.into(),
            },
        }));
        assert_eq!(width(&mut rig), shown, "{value}");
    }
    assert_eq!(rig.driver.session.cut(), cut);
}
