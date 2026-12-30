// SPDX-License-Identifier: MPL-2.0
//! A session whose program posts a picture only now and then, and repeats it
//! in between (ADR-0063 §12.4). The host must always hold the picture that the
//! session means.
use super::*;
use crate::{
    FrameReceiver,
    session::RuntimeRewind,
    tests::{FIELD, VirtualClock},
};
use std::{
    num::NonZeroU64,
    sync::atomic::{AtomicU8, Ordering},
};
use top_host_api::{
    CoreSession, FrameRef, PixelFormat, Ratio, StateContext, StateSource, Time,
    posted::{PostedFrames, PostedPicture},
};
use top_test_pattern::TestPatternSession;

/// The program posts in one field of four.
const POST_EVERY: u64 = 4;

struct Posting {
    /// Keeps the time.
    fixture: TestPatternSession,
    /// The last picture that the machine posted: one level of grey.
    image: u8,
    /// Whether the host holds the machine's picture.
    posted: PostedFrames,
    /// The picture handed out.
    pixels: [u8; 4],
    ahead: bool,
    pad: Arc<AtomicU8>,
    /// The picture that the host must show after this field.
    meant: Arc<AtomicU8>,
    ring: Vec<Vec<u8>>,
}

impl Posting {
    fn fields(&self) -> u64 {
        u64::from_be_bytes(self.fixture.memory().view(0).unwrap().try_into().unwrap())
    }

    /// What the program posts in a field: the picture depends on the pad.
    fn post(&self, field: u64) -> Option<u8> {
        let level = u8::try_from(field % 64).unwrap() << 2;
        (field % POST_EVERY == 1).then(|| level | self.pad.load(Ordering::Relaxed))
    }

    fn save(&self) -> Vec<u8> {
        let mut bytes = self.fields().to_be_bytes().to_vec();
        bytes.push(self.image);
        bytes
    }

    fn load(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let (&image, field) = bytes.split_last().ok_or(StateError::Invalid)?;
        self.fixture
            .load_state(StateContext::File, StateSource::Bytes(field))?;
        self.image = image;
        self.posted.invalidate();
        Ok(())
    }

    const fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: 1,
            height: 1,
            pitch: 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 1,
                denominator: NonZeroU64::MIN,
            },
            field: None,
        }
    }
}

impl RuntimeSession for Posting {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.fixture
    }
    fn cut(&self) -> Time {
        Time::md(self.fields() * FIELD)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(60 * FIELD).unwrap()
    }
    fn save_user(&mut self, _: &str) -> Result<Vec<u8>, StateError> {
        Ok(self.save())
    }
    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.load(bytes).map_err(GuardError::Load)
    }
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }
    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.frame())
    }
    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut EffectJournal,
        index: u64,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let ctl = RunControl {
            video: false,
            ..ctl
        };
        let outcome = journal.run_frame(
            index,
            &mut self.fixture,
            ctl,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: out.audio,
                effects: out.effects,
            },
        );
        let field = self.fields();
        if let Some(image) = self.post(field) {
            self.image = image;
            self.posted.post();
        }
        // Run-ahead shows the next field and then takes it back.
        let before = self.posted.posts();
        let predicted = self.post(field + 1).filter(|_| self.ahead);
        if predicted.is_some() {
            self.posted.post();
        }
        let shown = predicted.unwrap_or(self.image);
        self.meant.store(shown, Ordering::Relaxed);
        let picture = self.posted.present();
        self.posted.roll_back(before);
        out.video = match picture {
            PostedPicture::Whole => {
                self.pixels = [shown; 4];
                VideoOut::Software(self.frame())
            }
            PostedPicture::Repeat => VideoOut::Duplicate,
        };
        outcome
    }
}

impl RuntimeRewind for Posting {
    fn integrity_mode(&self) -> bool {
        false
    }
    fn configure_rewind(&mut self, _: usize, _: usize) -> bool {
        self.ring.clear();
        true
    }
    fn disable_rewind(&mut self) {
        self.ring.clear();
    }
    fn rewind_available(&self) -> usize {
        let here = self.save();
        self.ring.len() - usize::from(self.ring.last() == Some(&here))
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        (self.ring.len(), 0, false)
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        self.ring.push(self.save());
        Ok(None)
    }
    fn accept_rewind(&mut self, _: top_session::RewindResult) -> bool {
        false
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let target = self.rewind_available().checked_sub(fields);
        let target = target.ok_or(StateError::Invalid)?;
        let bytes = self.ring[target].clone();
        self.ring.truncate(target + 1);
        self.load(&bytes)?;
        self.pixels = [self.image; 4];
        self.meant.store(self.image, Ordering::Relaxed);
        Ok(())
    }
}

/// What a shell shows.
struct Screen {
    frames: FrameReceiver,
    level: Option<u8>,
}

impl Screen {
    /// Show the next packet. Return whether it was a whole picture.
    fn take(&mut self) -> bool {
        match self.frames.take() {
            Some(FramePacket::Software(frame)) => {
                self.level = Some(frame.as_frame().pixels[0]);
                self.frames.recycle(frame);
                true
            }
            Some(FramePacket::Duplicate) => false,
            other => panic!("no picture: {other:?}"),
        }
    }
}

fn open<'a>(
    clock: &'a VirtualClock,
    ahead: bool,
    pad: &Arc<AtomicU8>,
    meant: &Arc<AtomicU8>,
) -> (Driver<'a>, Screen) {
    let (_commands, inbox) = mpsc::channel();
    let (outbox, _events) = crate::events::channel();
    let (video, frames) = crate::video::frames();
    let session = Posting {
        fixture: TestPatternSession::new(),
        image: 0,
        posted: PostedFrames::default(),
        pixels: [0; 4],
        ahead,
        pad: Arc::clone(pad),
        meant: Arc::clone(meant),
        ring: Vec::new(),
    };
    let (driver, _) = setup(
        clock,
        Ok(None),
        |_| Ok(session),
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
        Box::<crate::NullAudioDevice>::default(),
        AudioConfig::default(),
    )
    .unwrap();
    let screen = Screen {
        frames,
        level: None,
    };
    (driver, screen)
}

#[test]
fn a_repeat_always_means_the_picture_that_the_host_holds() {
    // A slow shell takes one packet in three.
    for (ahead, every) in [(false, 1), (true, 1), (false, 3), (true, 3)] {
        let clock = VirtualClock::default();
        let (pad, meant) = (Arc::default(), Arc::default());
        let (mut driver, mut screen) = open(&clock, ahead, &pad, &meant);
        let mut slot = Vec::new();
        let (mut whole, mut repeats) = (0, 0);
        for step in 0..60 {
            // A change between a prediction and its field undoes the picture.
            pad.store(u8::from(step % 5 > 2), Ordering::Relaxed);
            match step {
                // One field after a post, and two fields before the next.
                10 => {
                    let label = "posted".into();
                    let Reply::State(bytes) = driver.command(Command::Save { label }).unwrap()
                    else {
                        panic!("no slot");
                    };
                    slot = bytes;
                }
                20 => {
                    driver.command(Command::Load(slot.clone())).unwrap();
                }
                40 => {
                    driver.command(Command::Rewind { fields: 3 }).unwrap();
                    assert!(screen.take(), "a rewind gives a whole picture");
                    assert_eq!(screen.level, Some(meant.load(Ordering::Relaxed)));
                }
                _ => {}
            }
            driver.command(Command::RunField).unwrap();
            if step % every != 0 {
                continue;
            }
            let first = matches!(step, 0 | 20 | 40);
            if screen.take() {
                whole += 1;
            } else {
                repeats += 1;
                assert!(!first, "a repeat in step {step}, ahead: {ahead}");
            }
            assert_eq!(
                screen.level,
                Some(meant.load(Ordering::Relaxed)),
                "step {step}, ahead: {ahead}, every: {every}"
            );
        }
        if every == 1 {
            assert_eq!(whole + repeats, 60);
            assert!(repeats >= 25, "{repeats}, ahead: {ahead}");
            assert_eq!(driver.status.duplicated_frames, repeats);
        }
    }
}
