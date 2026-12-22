// SPDX-License-Identifier: MPL-2.0
//! Atari program recorder playback on the SIO connector (ADR-0039 §4).
//!
//! MOTOR is active low. The recorder ignores COMMAND and DATA OUT and can
//! only sink DATA IN. The first playback sample is due one host slot after
//! starting, and subsequent samples are 56 slots apart. At position p, the
//! 16 samples in [p-8, p+7] feed the hysteresis in the top-sio header,
//! quirks 36–41. That header carries the source citations and U-3324.
//!
//! Host events apply before a same-tick sample. CPU motor writes arrive
//! after it through the connector's receive phase. The mounted image is
//! immutable and is resolved by manifest identity when restoring.

use top_sio::{
    bus::{DataDrive, HostLines},
    media::TapeImage,
};
use top_state::{StateError, pod_struct};

const SLOT_TICKS: u64 = 90;
const SAMPLE_TICKS: u64 = 56 * SLOT_TICKS;

/// A transport action already accepted by the host event journal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecorderEvent {
    Play,
    Stop,
    /// Stop and seek to the beginning.
    Rewind,
    /// Stop and advance by this many samples, clamped to end of tape.
    FastForward(u64),
}

/// Scalar continuation of the transport, with the immutable tape separate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecorderState {
    position: u64,
    /// Absolute tick of the next sample, or zero when idle.
    next: u64,
    playing: bool,
    motor_on: bool,
    mark: bool,
}

pod_struct!(RecorderState {
    1 => position: u64,
    2 => next: u64,
    3 => playing: bool,
    4 => motor_on: bool,
    5 => mark: bool,
});

/// A passive program recorder, independent of the computer and its clock loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recorder {
    state: RecorderState,
    tape: Option<TapeImage>,
}

impl Recorder {
    /// Powers on with Play engaged and the tape rewound.
    #[must_use]
    pub fn new(tape: Option<TapeImage>) -> Self {
        let mark = mark_count(tape.as_ref(), 0) >= 8;
        Self {
            state: RecorderState {
                position: 0,
                next: 0,
                playing: true,
                motor_on: false,
                mark,
            },
            tape,
        }
    }

    /// The tape counter, in samples consumed from the start of the tape.
    #[must_use]
    pub const fn position(&self) -> u64 {
        self.state.position
    }

    #[must_use]
    pub const fn playing(&self) -> bool {
        self.state.playing
    }

    #[must_use]
    pub const fn motor_on(&self) -> bool {
        self.state.motor_on
    }

    #[must_use]
    pub const fn tape(&self) -> Option<&TapeImage> {
        self.tape.as_ref()
    }

    /// Replaces or ejects the tape at an accepted event timestamp.
    pub fn mount(&mut self, now: u64, tape: Option<TapeImage>) {
        self.tape = tape;
        self.seek(0);
        self.state.playing = true;
        self.schedule(now);
    }

    /// Applies a host event before the scheduled output phase at `now`.
    pub fn apply(&mut self, now: u64, event: RecorderEvent) {
        self.advance(now, false);
        match event {
            RecorderEvent::Play => self.state.playing = true,
            RecorderEvent::Stop => self.state.playing = false,
            RecorderEvent::Rewind => self.seek(0),
            RecorderEvent::FastForward(samples) => {
                let position = self
                    .position()
                    .saturating_add(samples)
                    .min(tape_len(self.tape()));
                self.seek(position);
            }
        }
        self.schedule(now);
    }

    #[must_use]
    pub const fn state(&self) -> RecorderState {
        self.state
    }

    /// Restores at the saved frontier, where a sample due at `now` may
    /// still be pending. The caller resolves the tape through its manifest.
    ///
    /// # Errors
    /// Rejects inconsistent positions, transport and deadlines.
    pub fn restore(
        &mut self,
        now: u64,
        state: RecorderState,
        tape: Option<TapeImage>,
    ) -> Result<(), StateError> {
        let len = tape_len(tape.as_ref());
        let running = state.motor_on && state.playing && state.position < len;
        if state.position > len
            || running != (state.next != 0)
            || (running && !(now..=now.saturating_add(SAMPLE_TICKS)).contains(&state.next))
        {
            return Err(StateError::InvalidScalar);
        }
        self.state = state;
        self.tape = tape;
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

    #[must_use]
    pub const fn output(&self) -> DataDrive {
        if self.state.next != 0 && !self.state.mark {
            DataDrive::PullLow
        } else {
            DataDrive::Release
        }
    }

    /// Services the tape clock before POKEY samples SID.
    pub fn transmit(&mut self, now: u64) {
        self.advance(now, true);
    }

    /// Observes the motor control after the bus transfer at `now`.
    pub fn receive(&mut self, now: u64, lines: HostLines) {
        self.advance(now, false);
        self.state.motor_on = !lines.motor;
        self.schedule(now);
    }

    fn seek(&mut self, position: u64) {
        self.state.position = position;
        self.state.next = 0;
        self.state.playing = false;
        self.state.mark = mark_count(self.tape(), position) >= 8;
    }

    fn schedule(&mut self, now: u64) {
        if self.state.motor_on && self.state.playing && self.position() < tape_len(self.tape()) {
            if self.state.next == 0 {
                self.state.next = now.saturating_add(SLOT_TICKS);
            }
        } else {
            self.state.next = 0;
        }
    }

    fn advance(&mut self, now: u64, inclusive: bool) {
        while let Some(at) = self.deadline() {
            if at > now || (!inclusive && at == now) {
                break;
            }
            let count = mark_count(self.tape(), self.position());
            if count > 10 {
                self.state.mark = true;
            } else if count < 6 {
                self.state.mark = false;
            }
            self.state.position += 1;
            self.state.next = if self.position() < tape_len(self.tape()) {
                at.saturating_add(SAMPLE_TICKS)
            } else {
                0
            };
        }
    }
}

fn tape_len(tape: Option<&TapeImage>) -> u64 {
    tape.map_or(0, TapeImage::samples)
}

fn mark_count(tape: Option<&TapeImage>, position: u64) -> usize {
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
    use crate::sio_port::{SioPort, SioUnit};

    use super::*;

    const MOTOR_ON: HostLines = HostLines {
        motor: false,
        ..HostLines::IDLE
    };

    // 99 mark samples, then 54 spaces, then the trailer.
    fn tape() -> TapeImage {
        TapeImage::parse(b"FUJI\0\0\0\0fsk \x06\0\0\0\0\0\x1f\0\x11\0").unwrap()
    }

    const fn tick(position: u64) -> u64 {
        SLOT_TICKS + SAMPLE_TICKS * position
    }

    fn running_port() -> SioPort {
        let mut port = SioPort::default();
        port.attach(SioUnit::Recorder(Recorder::new(Some(tape()))))
            .unwrap();
        assert!(port.receive(0, MOTOR_ON));
        port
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
            let position = if off < target { 120 } else { 121 };
            assert_eq!(port.recorder_mut().unwrap().position(), position);
            assert_eq!(port.deadline(), None);
            let restart = off + 10;
            assert!(!port.receive(restart, MOTOR_ON));
            assert_eq!(port.deadline(), Some(restart + SLOT_TICKS));
            port.transmit(restart + SLOT_TICKS);
            assert_eq!(port.recorder_mut().unwrap().position(), position + 1);
        }
    }

    #[test]
    fn accepted_events_precede_the_sample_and_update_the_counter() {
        let target = tick(120);
        let mut port = running_port();
        port.recorder_mut()
            .unwrap()
            .apply(target, RecorderEvent::Stop);
        assert!(port.transmit(target));
        let recorder = port.recorder_mut().unwrap();
        assert_eq!(recorder.position(), 120);
        recorder.apply(target, RecorderEvent::FastForward(20));
        assert_eq!(recorder.position(), 140);
        recorder.apply(target, RecorderEvent::Play);
        assert_eq!(recorder.output(), DataDrive::PullLow);
        assert_eq!(recorder.deadline(), Some(target + SLOT_TICKS));
        recorder.apply(target + SLOT_TICKS, RecorderEvent::Rewind);
        assert_eq!(recorder.position(), 0);
        assert!(!recorder.playing());
        assert_eq!(recorder.deadline(), None);
    }

    #[test]
    fn restore_in_fsk_at_either_side_of_a_pending_sample() {
        let target = tick(120);
        for cut in [target - 1, target, target + 1] {
            let mut port = running_port();
            port.transmit(cut - 1);
            let original = port.recorder_mut().unwrap();
            let state = original.state();
            let mut restored = Recorder::new(None);
            assert_eq!(
                restored.restore(cut, state, None),
                Err(StateError::InvalidScalar)
            );
            restored.restore(cut, state, Some(tape())).unwrap();
            assert_eq!(restored, *original);
            for p in 120..160 {
                if tick(p) >= cut {
                    original.transmit(tick(p));
                    restored.transmit(tick(p));
                    assert_eq!(restored, *original);
                }
            }
        }
    }
}
