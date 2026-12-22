// SPDX-License-Identifier: MPL-2.0
//! Atari program recorder on the SIO connector (ADR-0039 §4), and the tapes
//! it takes.
//!
//! MOTOR is active low. The recorder ignores COMMAND and can only sink DATA
//! IN. The first sample is due one host slot after starting, and subsequent
//! samples are 56 slots apart. The behaviour is in the `top_sio` header,
//! quirks 36-41 and 46-52, which carries the source citations and U-3324,
//! U-3338 and U-3339.
//!
//! In play, position p drives DATA IN from the 16 samples in [p-8, p+7]. In
//! record, DATA OUT is sampled once a position and a two-band discriminator
//! over 24 samples decides the level of the position 11 samples back; the
//! outstanding positions are written when the recording is interrupted.
//!
//! Host events apply before a same-tick sample. CPU motor writes arrive
//! after it through the connector's receive phase. A playback sample is taken
//! in the transmit phase and a recording sample in the receive phase, where
//! DATA OUT is settled.
//!
//! A tape is its own unit ([`Tape`]): it keeps its recorded contents in or
//! out of the recorder, which names it by its manifest index.
//!
//! # Program audio
//!
//! [`Recorder::audio`] is the recorder's signal towards the board's AUDIO IN:
//! half the tape's sample while playing, zero otherwise. It changes only at
//! sample ticks and at transport changes, so the board mixer closes its
//! interval whenever the value differs.

use alloc::{sync::Arc, vec::Vec};
use core::fmt;

use top_sio::{
    bus::{DataDrive, HostLines},
    media::TapeImage,
    tape::{SIDE_CAPACITY, Tape},
};
use top_state::{MemId, StateError, pod_struct};

const SLOT_TICKS: u64 = 90;
const SAMPLE_TICKS: u64 = 56 * SLOT_TICKS;

/// Samples in the discriminator's window.
const WINDOW: u32 = 24;
/// Samples by which a decision follows its position.
const DELAY: u8 = 11;
const WINDOW_MASK: u32 = (1 << WINDOW) - 1;

/// `round(32768 * cos(2 pi n / 24))` (quirk 47).
const COSINE: [i64; 24] = [
    32_768, 31_651, 28_378, 23_170, 16_384, 8_481, 0, -8_481, -16_384, -23_170, -28_378, -31_651,
    -32_768, -31_651, -28_378, -23_170, -16_384, -8_481, 0, 8_481, 16_384, 23_170, 28_378, 31_651,
];
/// Cycles per window of the two tones.
const MARK_BIN: usize = 4;
const SPACE_BIN: usize = 3;

/// A tape of the session manifest, as it is given to a [`TapeShelf`].
#[derive(Clone, Debug)]
pub struct TapeMedia {
    /// The data track; `None` for blank media.
    pub image: Option<TapeImage>,
    /// Program audio, one sample a position.
    pub audio: Option<Arc<[i16]>>,
    pub write_protected: bool,
}

/// A manifest with more tapes than block keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TooManyTapes(pub usize);

impl fmt::Display for TooManyTapes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} tapes, at most {}", self.0, TapeShelf::MAX)
    }
}

impl core::error::Error for TooManyTapes {}

/// The tapes of the session manifest, in manifest order. Savestates visit
/// [`TapeShelf::iter`]: each tape's [`Tape::state`] and, unless it is
/// read-only, its block, whose key is the index plus one.
#[derive(Default)]
pub struct TapeShelf {
    tapes: Vec<Tape>,
}

impl TapeShelf {
    /// Block keys are non-zero bytes.
    pub const MAX: usize = 255;

    /// Mounts every tape of the manifest. `path` is the machine's path for
    /// tape blocks, its own and not that of the disks.
    ///
    /// # Errors
    /// Rejects more than [`TapeShelf::MAX`] tapes.
    pub fn new(path: [u8; 4], media: Vec<TapeMedia>) -> Result<Self, TooManyTapes> {
        Self::with_capacity(path, media, SIDE_CAPACITY)
    }

    /// [`TapeShelf::new`] with `capacity` in place of [`SIDE_CAPACITY`], for
    /// a fixture that needs small blocks.
    ///
    /// # Errors
    /// Rejects more than [`TapeShelf::MAX`] tapes.
    pub fn with_capacity(
        path: [u8; 4],
        media: Vec<TapeMedia>,
        capacity: u64,
    ) -> Result<Self, TooManyTapes> {
        if media.len() > Self::MAX {
            return Err(TooManyTapes(media.len()));
        }
        let tapes = (1..=u8::MAX)
            .zip(media)
            .map(|(key, media)| {
                Tape::with_capacity(
                    MemId { path, key },
                    media.image,
                    media.audio,
                    capacity,
                    media.write_protected,
                )
            })
            .collect();
        Ok(Self { tapes })
    }

    #[must_use]
    pub fn tape(&self, index: u8) -> Option<&Tape> {
        self.tapes.get(usize::from(index))
    }

    pub fn tape_mut(&mut self, index: u8) -> Option<&mut Tape> {
        self.tapes.get_mut(usize::from(index))
    }

    /// The tapes in manifest order.
    pub fn iter(&self) -> impl Iterator<Item = &Tape> {
        self.tapes.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Tape> {
        self.tapes.iter_mut()
    }

    /// The tape the recorder's `inserted` scalar names.
    fn held(&self, inserted: u8) -> Option<&Tape> {
        self.tape(inserted.checked_sub(1)?)
    }

    fn held_mut(&mut self, inserted: u8) -> Option<&mut Tape> {
        self.tape_mut(inserted.checked_sub(1)?)
    }
}

/// A transport action already accepted by the host event journal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecorderEvent {
    Play,
    /// RECORD and PLAY latched together, at the current position.
    Record,
    Stop,
    /// Stop and seek to the beginning.
    Rewind,
    /// Stop and advance by this many samples, clamped to end of tape.
    FastForward(u64),
}

/// Scalar continuation of the recorder. The tapes are separate state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct RecorderState {
    position: u64,
    /// Absolute tick of the next sample, or zero when idle.
    next: u64,
    playing: bool,
    motor_on: bool,
    mark: bool,
    record: bool,
    /// Manifest index of the tape plus one, or zero when empty.
    inserted: u8,
    /// Counts tape changes.
    generation: u32,
    /// DATA OUT as last observed.
    sod: bool,
    /// The last [`WINDOW`] record samples, the newest in bit 0.
    levels: u32,
    /// Which of them were taken in this record interval.
    valid: u32,
    /// Positions sampled and not yet written.
    pending: u8,
    /// The last level decided.
    decision: bool,
    /// The program audio output.
    audio: i16,
}

pod_struct!(RecorderState {
    1 => position: u64,
    2 => next: u64,
    3 => playing: bool,
    4 => motor_on: bool,
    5 => mark: bool,
    6 => record: bool,
    7 => inserted: u8,
    8 => generation: u32,
    9 => sod: bool,
    10 => levels: u32,
    11 => valid: u32,
    12 => pending: u8,
    13 => decision: bool,
    14 => audio: i16,
});

/// A program recorder, independent of the computer and its clock loop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Recorder {
    state: RecorderState,
}

impl Default for Recorder {
    /// Powers on empty with Play engaged.
    fn default() -> Self {
        Self {
            state: RecorderState {
                playing: true,
                mark: true,
                sod: true,
                decision: true,
                ..RecorderState::default()
            },
        }
    }
}

impl Recorder {
    /// The tape counter, in samples from the start of the tape.
    #[must_use]
    pub const fn position(&self) -> u64 {
        self.state.position
    }

    #[must_use]
    pub const fn playing(&self) -> bool {
        self.state.playing
    }

    #[must_use]
    pub const fn recording(&self) -> bool {
        self.state.record
    }

    #[must_use]
    pub const fn motor_on(&self) -> bool {
        self.state.motor_on
    }

    /// Manifest index of the tape in the recorder.
    #[must_use]
    pub const fn inserted(&self) -> Option<u8> {
        self.state.inserted.checked_sub(1)
    }

    /// The program audio output, see the module header.
    #[must_use]
    pub const fn audio(&self) -> i16 {
        self.state.audio
    }

    /// Puts tape `index` in before power-on. `false` for an index the shelf
    /// does not have.
    pub fn load(&mut self, index: u8, tapes: &TapeShelf) -> bool {
        let Some(inserted) = index.checked_add(1).filter(|_| tapes.tape(index).is_some()) else {
            return false;
        };
        self.state.inserted = inserted;
        self.seek(0, tapes);
        self.state.playing = true;
        true
    }

    /// Replaces or ejects the tape at an accepted event timestamp and returns
    /// the index of the one taken out. An index the shelf does not have
    /// ejects.
    pub fn mount(&mut self, now: u64, index: Option<u8>, tapes: &mut TapeShelf) -> Option<u8> {
        self.advance(now, Phase::Event, tapes);
        self.halt(tapes);
        let old = self.inserted();
        self.state.inserted = index
            .filter(|&index| tapes.tape(index).is_some())
            .and_then(|index| index.checked_add(1))
            .unwrap_or(0);
        self.state.generation = self.state.generation.wrapping_add(1);
        self.seek(0, tapes);
        self.state.playing = true;
        self.schedule(now, tapes);
        old
    }

    /// Applies a host event before the scheduled output phase at `now`.
    pub fn apply(&mut self, now: u64, event: RecorderEvent, tapes: &mut TapeShelf) {
        self.advance(now, Phase::Event, tapes);
        match event {
            RecorderEvent::Play => {
                if self.state.record {
                    self.halt(tapes);
                    self.seek(self.position(), tapes);
                }
                self.state.playing = true;
            }
            RecorderEvent::Record => {
                if !self.state.record {
                    self.halt(tapes);
                    self.state.record = true;
                }
                self.state.playing = true;
            }
            RecorderEvent::Stop => {
                self.halt(tapes);
                if self.state.record {
                    self.seek(self.position(), tapes);
                }
                self.state.playing = false;
            }
            RecorderEvent::Rewind => {
                self.halt(tapes);
                self.seek(0, tapes);
            }
            RecorderEvent::FastForward(samples) => {
                self.halt(tapes);
                let end = tapes.held(self.state.inserted).map_or(0, Tape::len);
                self.seek(self.position().saturating_add(samples).min(end), tapes);
            }
        }
        self.schedule(now, tapes);
    }

    #[must_use]
    pub const fn state(&self) -> RecorderState {
        self.state
    }

    /// Restores at the saved frontier, where a sample due at `now` may still
    /// be pending, beside a shelf whose tapes are already restored.
    ///
    /// # Errors
    /// Rejects a state this recorder cannot be in, and leaves it unchanged.
    pub fn restore(
        &mut self,
        now: u64,
        state: RecorderState,
        tapes: &TapeShelf,
    ) -> Result<(), StateError> {
        let tape = tapes.held(state.inserted);
        let running = running(&state, tape);
        let limit = tape.map_or(0, |tape| {
            if state.record {
                tape.capacity()
            } else {
                tape.len()
            }
        });
        let pending = (1_u32 << state.pending.min(DELAY)) - 1;
        let audio = tape
            .zip(state.position.checked_sub(1))
            .map_or(0, |(tape, last)| tape.audio(last) / 2);
        if (state.inserted != 0 && tape.is_none())
            || state.position > limit
            || running != (state.next != 0)
            || (running && !(now..=now.saturating_add(SAMPLE_TICKS)).contains(&state.next))
            || state.levels & !state.valid != 0
            || state.valid & !WINDOW_MASK != 0
            || state.pending > DELAY
            || state.valid & pending != pending
            || (state.pending != 0
                && !(running && state.record && u64::from(state.pending) <= state.position))
            || (state.audio != 0 && !(running && !state.record && state.audio == audio))
        {
            return Err(StateError::InvalidScalar);
        }
        self.state = state;
        Ok(())
    }

    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        if self.state.next == 0 {
            None
        } else {
            Some(self.state.next)
        }
    }

    /// DATA IN, released in record mode.
    #[must_use]
    pub const fn output(&self) -> DataDrive {
        if self.state.next != 0 && !self.state.record && !self.state.mark {
            DataDrive::PullLow
        } else {
            DataDrive::Release
        }
    }

    /// Services the tape clock before POKEY samples SID.
    pub fn transmit(&mut self, now: u64, tapes: &mut TapeShelf) {
        self.advance(now, Phase::Transmit, tapes);
    }

    /// Observes the settled lines after the bus transfer at `now`.
    pub fn receive(&mut self, now: u64, lines: HostLines, tapes: &mut TapeShelf) {
        self.advance(now, Phase::Event, tapes);
        self.state.sod = lines.sod;
        self.advance(now, Phase::Receive, tapes);
        self.state.motor_on = !lines.motor;
        self.schedule(now, tapes);
    }

    /// Stops at `position` with the playback level of a fresh seek.
    fn seek(&mut self, position: u64, tapes: &TapeShelf) {
        self.state.position = position;
        self.state.next = 0;
        self.state.audio = 0;
        self.state.playing = false;
        self.state.record = false;
        self.state.mark = mark_count(tapes.held(self.state.inserted), position) >= 8;
    }

    /// Stops the tape clock: the audio goes silent and a recording writes its
    /// outstanding positions, which takes no tape time.
    fn halt(&mut self, tapes: &mut TapeShelf) {
        self.state.next = 0;
        self.state.audio = 0;
        // Zero samples follow the interval until the last window is complete.
        let mut ahead = 0;
        while self.state.pending != 0 {
            self.state.levels = (self.state.levels << 1) & WINDOW_MASK;
            self.state.valid = (self.state.valid << 1) & WINDOW_MASK;
            ahead += 1;
            let behind = u64::from(self.state.pending) + ahead - 1;
            if behind == u64::from(DELAY) {
                self.decide(self.position() - u64::from(self.state.pending), tapes);
            }
        }
        self.state.levels = 0;
        self.state.valid = 0;
        self.state.decision = true;
    }

    fn schedule(&mut self, now: u64, tapes: &mut TapeShelf) {
        if running(&self.state, tapes.held(self.state.inserted)) {
            if self.state.next == 0 {
                self.state.next = now.saturating_add(SLOT_TICKS);
            }
        } else {
            self.halt(tapes);
        }
    }

    fn advance(&mut self, now: u64, phase: Phase, tapes: &mut TapeShelf) {
        while let Some(at) = self.deadline() {
            // A recording sample waits for the settled DATA OUT.
            let inclusive = match phase {
                Phase::Event => false,
                Phase::Transmit => !self.state.record,
                Phase::Receive => true,
            };
            if at > now || (!inclusive && at == now) {
                break;
            }
            if self.state.record {
                self.sample(tapes);
            } else {
                self.play(tapes);
            }
            if running(&self.state, tapes.held(self.state.inserted)) {
                self.state.next = at.saturating_add(SAMPLE_TICKS);
            } else {
                self.halt(tapes);
            }
        }
    }

    fn play(&mut self, tapes: &TapeShelf) {
        let tape = tapes.held(self.state.inserted);
        let count = mark_count(tape, self.position());
        if count > 10 {
            self.state.mark = true;
        } else if count < 6 {
            self.state.mark = false;
        }
        self.state.audio = tape.map_or(0, |tape| tape.audio(self.position()) / 2);
        self.state.position += 1;
    }

    fn sample(&mut self, tapes: &mut TapeShelf) {
        if let Some(tape) = tapes.held_mut(self.state.inserted) {
            let passed = tape.traverse(self.state.position);
            debug_assert!(passed, "a running recording is within the capacity");
        }
        self.state.position += 1;
        self.state.levels = ((self.state.levels << 1) | u32::from(self.state.sod)) & WINDOW_MASK;
        self.state.valid = ((self.state.valid << 1) | 1) & WINDOW_MASK;
        self.state.pending += 1;
        if self.state.pending > DELAY {
            self.decide(self.position() - u64::from(self.state.pending), tapes);
        }
    }

    /// Writes the level of `position`, the oldest pending one, from the
    /// window that ends 11 samples after it.
    fn decide(&mut self, position: u64, tapes: &mut TapeShelf) {
        self.state.decision =
            discriminate(self.state.levels, self.state.valid, self.state.decision);
        self.state.pending -= 1;
        if let Some(tape) = tapes.held_mut(self.state.inserted) {
            let written = tape.write(position, self.state.decision);
            debug_assert!(written, "a traversed position is within the capacity");
        }
    }
}

/// The connector phase that advances the tape clock.
#[derive(Clone, Copy)]
enum Phase {
    /// Only samples before `now`.
    Event,
    Transmit,
    Receive,
}

/// Whether the tape moves.
fn running(state: &RecorderState, tape: Option<&Tape>) -> bool {
    state.motor_on
        && state.playing
        && tape.is_some_and(|tape| {
            if state.record {
                tape.writable() && state.position < tape.capacity()
            } else {
                state.position < tape.len()
            }
        })
}

/// Compares the energy of the mark and space tones in the window; a tie holds
/// `previous`. Bit 23 is the oldest sample, `j = 0`.
fn discriminate(levels: u32, valid: u32, previous: bool) -> bool {
    let power = |bin: usize| {
        let (mut cos, mut sin) = (0, 0);
        for (j, age) in (0..WINDOW).rev().enumerate() {
            if valid & (1 << age) != 0 {
                let angle = bin * j % COSINE.len();
                let (c, s) = (COSINE[angle], COSINE[(angle + 18) % COSINE.len()]);
                let polarity = if levels & (1 << age) != 0 { 1 } else { -1 };
                cos += polarity * c;
                sin += polarity * s;
            }
        }
        cos * cos + sin * sin
    };
    let (mark, space) = (power(MARK_BIN), power(SPACE_BIN));
    if mark == space {
        previous
    } else {
        mark > space
    }
}

fn mark_count(tape: Option<&Tape>, position: u64) -> usize {
    let Some(tape) = tape else {
        return 16;
    };
    (0..16)
        .filter(|&offset| {
            position
                .saturating_add(offset)
                .checked_sub(8)
                .is_none_or(|sample| tape.level(sample))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use alloc::{sync::Arc, vec};

    use crate::sio_port::{SioPort, SioUnit};

    use super::*;

    const MOTOR_ON: HostLines = HostLines {
        motor: false,
        ..HostLines::IDLE
    };

    // 99 mark samples, then 54 spaces, then the trailer.
    fn image() -> TapeImage {
        TapeImage::parse(b"FUJI\0\0\0\0fsk \x06\0\0\0\0\0\x1f\0\x11\0").unwrap()
    }

    const PATH: [u8; 4] = *b"TAPE";

    fn shelf(image: Option<TapeImage>, audio: Option<Arc<[i16]>>, capacity: u64) -> TapeShelf {
        let media = TapeMedia {
            image,
            audio,
            write_protected: false,
        };
        TapeShelf::with_capacity(PATH, vec![media], capacity).unwrap()
    }

    const fn tick(position: u64) -> u64 {
        SLOT_TICKS + SAMPLE_TICKS * position
    }

    fn running_port() -> SioPort {
        let mut port = SioPort::default();
        port.attach(SioUnit::Recorder(Recorder::default())).unwrap();
        *port.tapes_mut() = shelf(Some(image()), None, 0);
        port.load_tape(0).unwrap();
        assert!(port.receive(0, MOTOR_ON));
        port
    }

    fn position(port: &SioPort) -> u64 {
        port.recorder().unwrap().position()
    }

    #[test]
    fn sampled_sid_and_hysteresis() {
        // Agrees with the demodulator in U-3324.
        let mut port = running_port();
        for p in 0..160 {
            assert_eq!(port.deadline(), Some(tick(p)));
            assert_eq!(port.transmit(tick(p)), !(102..156).contains(&p));
        }
    }

    #[test]
    fn motor_off_tick_ties_and_restart() {
        let target = tick(120);
        for off in [target - 1, target, target + 1] {
            let mut port = running_port();
            port.transmit(off);
            assert!(!port.data_in());
            assert!(port.receive(off, HostLines::IDLE));
            let held = if off < target { 120 } else { 121 };
            assert_eq!(position(&port), held);
            assert_eq!(port.deadline(), None);
            let restart = off + 10;
            assert!(!port.receive(restart, MOTOR_ON));
            assert_eq!(port.deadline(), Some(restart + SLOT_TICKS));
            port.transmit(restart + SLOT_TICKS);
            assert_eq!(position(&port), held + 1);
        }
    }

    #[test]
    fn accepted_events_precede_the_sample_and_update_the_counter() {
        let target = tick(120);
        let mut port = running_port();
        port.recorder_event(target, RecorderEvent::Stop).unwrap();
        assert!(port.transmit(target));
        assert_eq!(position(&port), 120);
        port.recorder_event(target, RecorderEvent::FastForward(20))
            .unwrap();
        assert_eq!(position(&port), 140);
        port.recorder_event(target, RecorderEvent::Play).unwrap();
        assert!(!port.data_in());
        assert_eq!(port.deadline(), Some(target + SLOT_TICKS));
        port.recorder_event(target + SLOT_TICKS, RecorderEvent::Rewind)
            .unwrap();
        assert_eq!(position(&port), 0);
        assert!(!port.recorder().unwrap().playing());
        assert_eq!(port.deadline(), None);
    }

    #[test]
    fn restore_in_fsk_at_either_side_of_a_pending_sample() {
        let target = tick(120);
        for cut in [target - 1, target, target + 1] {
            let mut tapes = shelf(Some(image()), None, 0);
            let mut original = Recorder::default();
            assert!(original.load(0, &tapes));
            original.receive(0, MOTOR_ON, &mut tapes);
            original.transmit(cut - 1, &mut tapes);
            let state = original.state();
            let mut restored = Recorder::default();
            assert_eq!(
                restored.restore(cut, state, &TapeShelf::default()),
                Err(StateError::InvalidScalar)
            );
            restored.restore(cut, state, &tapes).unwrap();
            assert_eq!(restored, original);
            for p in 120..160 {
                if tick(p) >= cut {
                    original.transmit(tick(p), &mut tapes);
                    restored.transmit(tick(p), &mut tapes);
                    assert_eq!(restored, original);
                }
            }
        }
    }

    /// DATA OUT in two-tone mode: a square wave whose half period follows the
    /// bit being sent, 168 slots for mark and 224 for space.
    #[derive(Clone, Copy)]
    struct Tone {
        level: bool,
        next: u64,
    }

    impl Tone {
        fn at(&mut self, now: u64, bit: bool) -> bool {
            while now >= self.next {
                self.level = !self.level;
                self.next += if bit { 168 } else { 224 } * SLOT_TICKS;
            }
            self.level
        }
    }

    /// Feeds positions `0..count` of a recording started at tick 0, each with
    /// the DATA OUT of `sod` at its sample tick.
    fn record(
        recorder: &mut Recorder,
        tapes: &mut TapeShelf,
        range: core::ops::Range<u64>,
        mut sod: impl FnMut(u64) -> bool,
    ) {
        for p in range {
            let lines = HostLines {
                sod: sod(tick(p)),
                ..MOTOR_ON
            };
            recorder.transmit(tick(p), tapes);
            assert_eq!(recorder.output(), DataDrive::Release);
            recorder.receive(tick(p), lines, tapes);
        }
    }

    fn recording(capacity: u64) -> (Recorder, TapeShelf) {
        let mut tapes = shelf(None, None, capacity);
        let mut recorder = Recorder::default();
        assert!(recorder.load(0, &tapes));
        recorder.apply(0, RecorderEvent::Record, &mut tapes);
        recorder.receive(0, MOTOR_ON, &mut tapes);
        (recorder, tapes)
    }

    #[test]
    fn the_two_tones_are_told_apart() {
        for bit in [true, false] {
            for level in [true, false] {
                let (mut recorder, mut tapes) = recording(2_000);
                let mut tone = Tone { level, next: 0 };
                record(&mut recorder, &mut tapes, 0..1_000, |now| tone.at(now, bit));
                recorder.apply(tick(1_000), RecorderEvent::Stop, &mut tapes);
                let tape = tapes.tape(0).unwrap();
                assert_eq!(tape.len(), 1_000);
                assert!((24..976).all(|p| tape.level(p) == bit), "{bit} {level}");
            }
        }
    }

    #[test]
    fn a_constant_window_holds_the_decision() {
        for previous in [true, false] {
            assert_eq!(discriminate(WINDOW_MASK, WINDOW_MASK, previous), previous);
            assert_eq!(discriminate(0, WINDOW_MASK, previous), previous);
            assert_eq!(discriminate(0, 0, previous), previous);
        }
    }

    #[test]
    fn a_full_tape_stops_and_keeps_data_in_released() {
        let (mut recorder, mut tapes) = recording(204);
        record(&mut recorder, &mut tapes, 0..204, |_| false);
        assert_eq!((recorder.position(), recorder.deadline()), (204, None));
        assert_eq!(recorder.output(), DataDrive::Release);
        assert_eq!(recorder.state().pending, 0);
        assert_eq!(tapes.tape(0).unwrap().len(), 204);
    }

    #[test]
    fn a_write_protected_or_stopped_recording_writes_nothing() {
        let media = TapeMedia {
            image: Some(image()),
            audio: None,
            write_protected: true,
        };
        let mut tapes = TapeShelf::new(PATH, vec![media]).unwrap();
        let mut recorder = Recorder::default();
        assert!(recorder.load(0, &tapes));
        recorder.apply(0, RecorderEvent::Record, &mut tapes);
        recorder.receive(0, MOTOR_ON, &mut tapes);
        assert_eq!(recorder.deadline(), None);
    }

    #[test]
    fn motor_off_ties_and_host_stop_while_recording() {
        let target = tick(120);
        for (off, length) in [(target - 1, 120), (target, 121), (target + 1, 121)] {
            let (mut recorder, mut tapes) = recording(1_000);
            record(&mut recorder, &mut tapes, 0..120, |_| true);
            if off > target {
                record(&mut recorder, &mut tapes, 120..121, |_| true);
            }
            recorder.receive(off, HostLines::IDLE, &mut tapes);
            assert_eq!(recorder.position(), length);
            assert_eq!(recorder.state().pending, 0);
            assert_eq!(tapes.tape(0).unwrap().len(), length);
        }
        let (mut recorder, mut tapes) = recording(1_000);
        record(&mut recorder, &mut tapes, 0..120, |_| true);
        recorder.apply(target, RecorderEvent::Stop, &mut tapes);
        assert_eq!(recorder.position(), 120);
    }

    /// The bit of the recorder header's `CSAVE` vector at `now`: 20 s of mark,
    /// then $55, $00 and $FF at 600 baud.
    fn bit_at(now: u64, leader: u64) -> bool {
        const CELL: u64 = 2_982 * SLOT_TICKS;
        let Some(into) = now.checked_sub(leader) else {
            return true;
        };
        let cells = b"010101010100000000010111111111";
        cells
            .get(usize::try_from(into / CELL).unwrap())
            .is_none_or(|&cell| cell == b'1')
    }

    /// Plays `image` from the start and decodes 8N1 bytes at 2982 slots.
    fn play_back(image: TapeImage, count: usize) -> Vec<u8> {
        let mut tapes = shelf(Some(image), None, 0);
        let mut recorder = Recorder::default();
        assert!(recorder.load(0, &tapes));
        recorder.receive(0, MOTOR_ON, &mut tapes);
        let mut line = |recorder: &mut Recorder, until: u64| {
            recorder.transmit(until, &mut tapes);
            recorder.output() == DataDrive::Release
        };
        let cell = 2_982 * SLOT_TICKS;
        let mut now = SLOT_TICKS;
        let mut bytes = Vec::new();
        while bytes.len() < count && recorder.deadline().is_some() {
            if line(&mut recorder, now) {
                now += SAMPLE_TICKS;
                continue;
            }
            let mut byte = 0;
            for n in 0..8 {
                byte |= u8::from(line(&mut recorder, now + cell * (2 * n + 3) / 2)) << n;
            }
            assert!(line(&mut recorder, now + cell * 19 / 2), "stop bit");
            now += cell * 19 / 2;
            bytes.push(byte);
        }
        bytes
    }

    #[test]
    fn a_recorded_csave_reads_back_from_its_export() {
        for seconds in [20, 1] {
            let leader = seconds * 31_960 * SAMPLE_TICKS;
            let samples = seconds * 31_960 + 3_000;
            let (mut recorder, mut tapes) = recording(samples + 100);
            let mut tone = Tone {
                level: false,
                next: 0,
            };
            record(&mut recorder, &mut tapes, 0..samples, |now| {
                tone.at(now, bit_at(now, leader))
            });
            recorder.apply(tick(samples), RecorderEvent::Stop, &mut tapes);
            let file = tapes.tape(0).unwrap().export_cas();
            let image = TapeImage::parse(&file).unwrap();
            // No synthetic 10 s leader.
            assert!(image.samples() <= samples + 63_920);
            let start = (0..image.samples()).find(|&p| !image.level(p)).unwrap();
            assert!(start.abs_diff(seconds * 31_960) < 30);
            assert_eq!(play_back(image, 3), [0x55, 0x00, 0xff]);
        }
    }

    #[test]
    fn split_and_restore_in_mid_recording() {
        let leader = 100 * SAMPLE_TICKS;
        let tone = || Tone {
            level: false,
            next: 0,
        };
        let sod = |tone: &mut Tone, now: u64| tone.at(now, bit_at(now, leader));
        let (mut recorder, mut tapes) = recording(5_000);
        let mut wave = tone();
        record(&mut recorder, &mut tapes, 0..400, |now| sod(&mut wave, now));
        assert_eq!(recorder.state().pending, DELAY);

        // Saved between the two phases of sample 400.
        recorder.transmit(tick(400), &mut tapes);
        let tape = tapes.tape(0).unwrap();
        let (state, tape_state) = (recorder.state(), tape.state());
        let patch = tape.block().unwrap().export_media_patch().unwrap();
        let mut other_tapes = shelf(None, None, 5_000);
        let other = other_tapes.tape_mut(0).unwrap();
        other.restore_state(tape_state).unwrap();
        other
            .block_mut()
            .unwrap()
            .import_media_patch(&patch)
            .unwrap();
        let mut other = Recorder::default();
        other.restore(tick(400), state, &other_tapes).unwrap();

        let mut other_wave = wave;
        record(&mut recorder, &mut tapes, 400..3_000, |now| {
            sod(&mut wave, now)
        });
        record(&mut other, &mut other_tapes, 400..3_000, |now| {
            sod(&mut other_wave, now)
        });
        recorder.apply(tick(3_000), RecorderEvent::Stop, &mut tapes);
        other.apply(tick(3_000), RecorderEvent::Stop, &mut other_tapes);
        assert_eq!(other, recorder);
        assert_eq!(
            other_tapes.tape(0).unwrap().export_cas(),
            tapes.tape(0).unwrap().export_cas()
        );
    }

    #[test]
    fn program_audio_plays_only_while_the_tape_plays() {
        let audio: Arc<[i16]> = vec![8_192; 200].into();
        let mut tapes = shelf(Some(image()), Some(audio), 0);
        let mut recorder = Recorder::default();
        assert!(recorder.load(0, &tapes));
        recorder.receive(0, MOTOR_ON, &mut tapes);
        assert_eq!(recorder.audio(), 0);
        for p in 0..120 {
            recorder.transmit(tick(p), &mut tapes);
            assert_eq!(recorder.audio(), 4_096, "regardless of the data track");
        }
        let state = recorder.state();
        let mut restored = Recorder::default();
        restored.restore(tick(120), state, &tapes).unwrap();
        assert_eq!(restored.audio(), 4_096);

        recorder.receive(tick(120), HostLines::IDLE, &mut tapes);
        assert_eq!(recorder.audio(), 0);
        recorder.receive(tick(121), MOTOR_ON, &mut tapes);
        recorder.apply(tick(122), RecorderEvent::Record, &mut tapes);
        assert_eq!(recorder.audio(), 0);

        // What was recorded over stays silent.
        for p in 122..130 {
            let at = tick(p) + SLOT_TICKS;
            recorder.receive(at, MOTOR_ON, &mut tapes);
        }
        recorder.apply(tick(131), RecorderEvent::Rewind, &mut tapes);
        let tape = tapes.tape(0).unwrap();
        assert!(recorder.audio() == 0 && tape.audio(0) == 8_192);
        assert!(tape.audio(121) == 8_192 && (122..130).all(|p| tape.audio(p) == 0));
    }

    #[test]
    fn a_tape_keeps_its_recording_out_of_the_recorder() {
        let (mut recorder, mut tapes) = recording(1_000);
        record(&mut recorder, &mut tapes, 0..50, |_| true);
        assert_eq!(recorder.mount(tick(50), None, &mut tapes), Some(0));
        assert_eq!(tapes.tape(0).unwrap().len(), 50);
        assert_eq!(recorder.deadline(), None);
        assert_eq!(recorder.mount(tick(51), Some(0), &mut tapes), None);
        assert!(!recorder.recording() && recorder.playing());
    }
}
