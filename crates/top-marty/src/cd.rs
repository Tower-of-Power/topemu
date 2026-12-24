// SPDX-License-Identifier: MPL-2.0
//! CD controller \[1, section 9.1]: ports `04C0h`-`04CDh`, the command and its
//! parameters, the queue of answer packets, and interrupt 9 (quirks 23-26).
//!
//! The commands here are those that move no head. Seeks, reads, the table of
//! contents, sub-Q, play and stop are refused, like an unknown command.

use top_state::{Pod, StateError};

use crate::clock::MICROSECOND;

/// Status bit: the controller takes a command.
const READY: u8 = 0x01;
/// Status bit: an answer waits.
const ANSWER: u8 = 0x02;
/// Status bit, and the control bit that clears it: an answer requested the
/// interrupt.
const REQUEST: u8 = 0x80;
/// Control bit: reset the controller.
const RESET: u8 = 0x04;
/// Control bit: the request reaches the interrupt line.
const REQUEST_ENABLE: u8 = 0x02;
/// Control bits that keep their value: the enables of the two interrupts.
const ENABLES: u8 = 0x03;

/// Command bit: raise the interrupt with the answer.
const WITH_INTERRUPT: u8 = 0x40;
/// Command bit: answer with packets.
const WITH_ANSWER: u8 = 0x20;
/// The other bits of a command.
const CODE: u8 = 0x9f;

const TABLE_OF_CONTENTS: u8 = 0x05;
const DISC_QUERY: u8 = 0x1f;
const DRIVE_STATE: u8 = 0x80;
const AUDIO_SETTING: u8 = 0x81;
const PAUSE: u8 = 0x85;
const PLAY_QUERY: u8 = 0x86;
const RESUME: u8 = 0x87;

/// First byte of a packet: accepted, refused, error.
const ACCEPTED: u8 = 0x00;
const REFUSED: u8 = 0x01;
const ERROR: u8 = 0x21;
/// Second byte of an error: the disc was changed.
const DISC_CHANGED: u8 = 0x08;
/// State of a drive that nothing moved yet, and without a disc.
const IDLE: u8 = 0x00;
const NO_DISC: u8 = 0x09;

const PARAMETERS: usize = 8;
const PACKET: u16 = 4;
/// Bytes of the queue, 256 packets, `single-source (Geartowns)`.
const QUEUE: u16 = 1024;

/// Time from the last byte of a command to its answer (quirk 24).
const ANSWER_TIME: u64 = 2000 * MICROSECOND;
const SHORT_ANSWER_TIME: u64 = 1500 * MICROSECOND;

/// The controller.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access, at [`Self::next_event`] and before it saves the state,
/// and copies [`Self::interrupt`] to the line afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Cd {
    /// Time up to which the controller ran.
    #[id(1)]
    now: u64,
    /// Interrupt enables, control bits 1 and 0.
    #[id(2)]
    enables: u8,
    /// An answer requested the interrupt and nobody cleared it.
    #[id(3)]
    request: bool,
    /// Last byte written to the command port.
    #[id(4)]
    command: u8,
    /// That byte still waits for its parameters.
    #[id(5)]
    pending: bool,
    /// Parameter window, the oldest byte first.
    #[id(6)]
    parameters: [u8; PARAMETERS],
    #[id(7)]
    parameter_count: u8,
    /// Command that the drive took last.
    #[id(8)]
    active: u8,
    /// When the drive answers it.
    #[id(9)]
    answer_at: Option<u64>,
    /// Packets in a ring. A packet never wraps.
    #[id(10)]
    queue: [u8; QUEUE as usize],
    /// Position of the next byte to read.
    #[id(11)]
    head: u16,
    /// Bytes that wait.
    #[id(12)]
    waiting: u16,
    #[id(13)]
    disc: bool,
    /// The disc changed and no answer said so yet.
    #[id(14)]
    changed: bool,
}

impl Cd {
    /// The controller at power-on, with or without a disc in the drive.
    #[must_use]
    pub const fn new(disc: bool) -> Self {
        Self {
            now: 0,
            enables: 0,
            request: false,
            command: 0,
            pending: false,
            parameters: [0; PARAMETERS],
            parameter_count: 0,
            active: 0,
            answer_at: None,
            queue: [0; QUEUE as usize],
            head: 0,
            waiting: 0,
            disc,
            changed: false,
        }
    }

    /// Change the disc, or take it out.
    pub const fn set_disc(&mut self, disc: bool) {
        self.disc = disc;
        self.changed = true;
    }

    /// Run up to `now`.
    pub fn advance(&mut self, now: u64) {
        if self.answer_at.is_some_and(|time| time <= now) {
            self.answer_at = None;
            self.execute();
        }
        self.now = now;
    }

    /// Time of the next change that no access causes.
    #[must_use]
    pub const fn next_event(&self) -> Option<u64> {
        self.answer_at
    }

    /// Level of interrupt line 9.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.request && self.enables & REQUEST_ENABLE != 0
    }

    /// Read a port. A read of `04C2h` takes a byte from the queue.
    pub fn read(&mut self, port: u16) -> u8 {
        let value = self.peek(port);
        if port == 0x04c2 && self.waiting != 0 {
            self.head = (self.head + 1) % QUEUE;
            self.waiting -= 1;
            // Each packet that is left requests the interrupt again.
            let whole = self.head % PACKET == 0;
            if whole && self.waiting != 0 && self.active & WITH_INTERRUPT != 0 {
                self.request = true;
            }
        }
        value
    }

    /// Value of a port without the effect of the read.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        match port {
            0x04c0 => {
                let mut value = 0;
                if self.answer_at.is_none() {
                    value |= READY;
                }
                if self.waiting != 0 {
                    value |= ANSWER;
                }
                if self.request {
                    value |= REQUEST;
                }
                value
            }
            0x04c2 if self.waiting != 0 => self.queue[usize::from(self.head)],
            // No data and no subcode.
            0x04c4 | 0x04c6 | 0x04cc | 0x04cd => 0,
            _ => 0xff,
        }
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0x04c0 => {
                if value & REQUEST != 0 {
                    self.request = false;
                }
                if value & RESET != 0 {
                    self.reset();
                }
                self.enables = value & ENABLES;
            }
            0x04c2 => {
                // Before the last request is cleared, its two bits stay.
                let kept = if self.request { self.command } else { 0 };
                self.command = value | kept & (WITH_INTERRUPT | WITH_ANSWER);
                self.pending = true;
                self.take_command();
            }
            0x04c4 => {
                let mut count = usize::from(self.parameter_count);
                if count == PARAMETERS {
                    self.parameters.copy_within(1.., 0);
                    count -= 1;
                }
                self.parameters[count] = value;
                self.parameter_count = count as u8 + 1;
                self.take_command();
            }
            _ => {}
        }
    }

    /// Control bit 2. The enables, the disc and its change stay.
    const fn reset(&mut self) {
        *self = Self {
            now: self.now,
            enables: self.enables,
            changed: self.changed,
            ..Self::new(self.disc)
        };
    }

    /// The drive takes a command with its eighth parameter, in either order.
    /// The table of contents needs none. A command that still waited for its
    /// answer is dropped.
    fn take_command(&mut self) {
        let code = self.command & CODE;
        let complete = usize::from(self.parameter_count) == PARAMETERS;
        if !self.pending || !(complete || code == TABLE_OF_CONTENTS) {
            return;
        }
        self.pending = false;
        self.parameter_count = 0;
        self.active = self.command;
        let time = match code {
            DRIVE_STATE | AUDIO_SETTING | PAUSE | RESUME => SHORT_ANSWER_TIME,
            _ => ANSWER_TIME,
        };
        self.answer_at = Some(self.now.saturating_add(time));
    }

    fn execute(&mut self) {
        if self.active & WITH_ANSWER == 0 {
            return;
        }
        match self.active & CODE {
            // Nothing plays, so there is nothing to pause.
            DISC_QUERY | DRIVE_STATE | AUDIO_SETTING | PLAY_QUERY | PAUSE => {
                if !self.report_disc() {
                    self.push(ACCEPTED, self.state());
                }
            }
            // Nothing is paused.
            RESUME => {
                if !self.report_disc() {
                    self.push(REFUSED, self.state());
                }
            }
            _ => self.push(REFUSED, self.state()),
        }
        if self.active & WITH_INTERRUPT != 0 {
            self.request = true;
        }
    }

    /// Answer for a missing disc, or once for a changed one.
    fn report_disc(&mut self) -> bool {
        if !self.disc {
            self.push(ACCEPTED, NO_DISC);
        } else if self.changed {
            self.changed = false;
            self.push(ERROR, DISC_CHANGED);
        } else {
            return false;
        }
        true
    }

    /// Second byte of most packets.
    const fn state(&self) -> u8 {
        if self.disc { IDLE } else { NO_DISC }
    }

    /// Queue a packet. A full queue loses it, `single-source (Geartowns)`.
    fn push(&mut self, kind: u8, value: u8) {
        if self.waiting + PACKET > QUEUE {
            return;
        }
        let tail = usize::from((self.head + self.waiting) % QUEUE);
        self.queue[tail..tail + usize::from(PACKET)].copy_from_slice(&[kind, value, 0, 0]);
        self.waiting += PACKET;
    }

    /// Check a loaded state against the time of the machine that owns it, which
    /// advanced the controller to that time before it saved.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        let answer = self
            .answer_at
            .is_none_or(|time| time > now && time - now <= ANSWER_TIME);
        let queue =
            self.head < QUEUE && self.waiting <= QUEUE && (self.head + self.waiting) % PACKET == 0;
        let waits_for_command = !self.pending || usize::from(self.parameter_count) < PARAMETERS;
        if self.now == now
            && answer
            && queue
            && waits_for_command
            && usize::from(self.parameter_count) <= PARAMETERS
            && self.enables & !ENABLES == 0
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
