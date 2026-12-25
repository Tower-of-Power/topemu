// SPDX-License-Identifier: MPL-2.0
//! Handshake lines and shift clock.

use crate::packet::{SOURCE_I2C, SOURCE_NONE};
use crate::{Board, CLOCK_HZ, Cuda, Host, Link, Pins, clocks_from_us};

/// Nothing to do.
const IDLE: u8 = 0;
/// A byte comes in from the host.
const RECEIVE: u8 = 1;
/// The host holds TIP and decides between another byte and the end.
const RECEIVED: u8 = 2;
/// The command is complete and waits for its execution.
const EXECUTE: u8 = 3;
/// A desktop bus transfer runs; the reply waits for its end.
const ANSWER: u8 = 4;
/// A desktop bus poll without an answer runs.
const BUSY: u8 = 5;
/// The byte that calls for attention.
const ATTENTION: u8 = 6;
/// TREQ is low; the host has to lower TIP.
const CALLED: u8 = 7;
/// A byte goes out to the host.
const SEND: u8 = 8;
/// The host holds TIP and decides between another byte and the end.
const SENT: u8 = 9;
/// The byte that confirms the end.
const FINISH: u8 = 10;
/// The byte that confirms the sync request.
const SYNC: u8 = 11;
/// The host holds BYTEACK low.
const SYNCED: u8 = 12;
/// Number of phases.
pub(crate) const PHASES: u8 = 13;

/// Half a period of the shift clock.
const HALF_BIT: u32 = 8;
/// From the handshake to the first clock edge, `U-5031`.
const BEFORE_RECEIVE: u32 = 21;
const BEFORE_SEND: u32 = 57;
const BEFORE_FINISH: u32 = 1;
/// From the end of a command to the attention.
const BEFORE_ANSWER: u32 = 27;
/// From TREQ to the first edge of the attention byte. The host has to write
/// its first byte 25 µs after it looked at TREQ. (Official \[1].)
const ATTENTION_WINDOW: u32 = clocks_from_us(25);

impl Link {
    pub(crate) const fn new() -> Self {
        Self {
            phase: IDLE,
            wait: 0,
            step: 0,
            shift: 0,
            host: Host {
                tip: true,
                byteack: true,
            },
            acknowledged: false,
            ended: false,
            pins: Pins {
                treq: true,
                clock: true,
                data: true,
            },
        }
    }
}

impl Cuda {
    /// The levels of the lines Cuda drives.
    #[must_use]
    pub const fn pins(&self) -> Pins {
        self.link.pins
    }

    /// Sets the lines of the host, active low.
    pub fn set_host(&mut self, tip: bool, byteack: bool) {
        self.link.acknowledged |= byteack != self.link.host.byteack;
        self.link.ended |= tip && !self.link.host.tip;
        self.link.host = Host { tip, byteack };
        self.react();
    }

    /// Clocks to the next action that the host or the owner can see, if one
    /// comes without a change of the host lines.
    #[must_use]
    pub fn clocks_to_event(&self) -> Option<u32> {
        if self.link.wait > 0 {
            return Some(self.link.wait);
        }
        if self.link.phase != IDLE {
            return None;
        }
        if self.seconds.due {
            return Some(0);
        }
        let poll = self.polling.enabled.then_some(self.polling.left);
        let second = (self.seconds.mode != 0).then_some(self.seconds.left);
        match (poll, second) {
            (Some(poll), Some(second)) => Some(poll.min(second)),
            (poll, second) => poll.or(second),
        }
    }

    /// Runs for `clocks` clocks.
    pub fn run(&mut self, clocks: u32, board: &mut impl Board) {
        let mut left = clocks;
        loop {
            self.idle(board);
            if left == 0 {
                return;
            }
            let mut step = left.min(self.seconds.left);
            if self.link.wait > 0 {
                step = step.min(self.link.wait);
            }
            if self.polling.enabled && self.polling.left > 0 {
                step = step.min(self.polling.left);
            }
            left -= step;
            self.polling.left = self.polling.left.saturating_sub(step);
            self.seconds.left -= step;
            if self.seconds.left == 0 {
                self.second();
            }
            if self.link.wait > 0 {
                self.link.wait -= step;
                if self.link.wait == 0 {
                    self.act(board);
                }
            }
        }
    }

    fn second(&mut self) {
        self.seconds.left = CLOCK_HZ;
        self.seconds.now = self.seconds.now.wrapping_add(1);
        if self.seconds.mode != 0 {
            self.seconds.whole |= self.seconds.due;
            self.seconds.due = true;
        }
    }

    fn enter(&mut self, phase: u8, wait: u32) {
        self.link.phase = phase;
        self.link.wait = wait;
        self.link.step = 0;
        self.link.acknowledged = false;
        self.link.ended = false;
    }

    /// Follows the host lines in the phases that wait for them, and in the
    /// time before a byte starts.
    fn react(&mut self) {
        let link = self.link;
        let Host { tip, byteack } = link.host;
        match link.phase {
            IDLE if !tip => {
                self.command_length = 0;
                self.enter(RECEIVE, BEFORE_RECEIVE);
            }
            IDLE | CALLED if tip && !byteack => self.enter(SYNC, BEFORE_FINISH),
            CALLED if !tip => {
                self.reply.sent = 0;
                self.enter(SEND, BEFORE_SEND);
            }
            RECEIVED if tip || link.ended => self.enter(EXECUTE, BEFORE_ANSWER),
            RECEIVED if link.acknowledged => self.enter(RECEIVE, BEFORE_RECEIVE),
            RECEIVE if tip && link.step == 0 => {
                if self.command_length == 0 {
                    self.enter(FINISH, BEFORE_FINISH);
                } else {
                    self.enter(EXECUTE, BEFORE_ANSWER);
                }
            }
            SEND if tip && link.step == 0 => self.stop_sending(self.reply.sent == 0),
            SENT if tip || link.ended => {
                // Nothing but the first byte of a longer packet: quirk 1.
                self.stop_sending(self.reply.sent == 1 && !link.pins.treq);
            }
            SENT if link.acknowledged && !link.pins.treq => self.enter(SEND, BEFORE_SEND),
            SYNCED if byteack => self.enter(FINISH, BEFORE_FINISH),
            _ => {}
        }
    }

    fn stop_sending(&mut self, again: bool) {
        if !again {
            self.enter(FINISH, BEFORE_FINISH);
        } else if self.link.host.tip {
            self.enter(ATTENTION, BEFORE_ANSWER);
        } else {
            // The host already came back; the byte it aborted was its call.
            self.reply.sent = 0;
            self.enter(SEND, BEFORE_SEND);
        }
    }

    /// Starts what Cuda does on its own.
    fn idle(&mut self, board: &mut impl Board) {
        if self.link.phase != IDLE {
            return;
        }
        if self.seconds.due {
            self.tick_packet();
            self.enter(ATTENTION, BEFORE_ANSWER);
        } else if self.polling.enabled && self.polling.left == 0 {
            self.polling.left = clocks_from_us(u32::from(self.polling.period.max(1)) * 1000);
            let (clocks, answered) = self.poll(board);
            self.enter(if answered { ANSWER } else { BUSY }, clocks.max(1));
        }
    }

    /// The wait is over.
    fn act(&mut self, board: &mut impl Board) {
        match self.link.phase {
            EXECUTE => {
                match self.execute(board) {
                    Some(clocks) => self.enter(ANSWER, clocks.max(1)),
                    None => self.enter(IDLE, 0),
                }
                self.react();
            }
            ANSWER => self.enter(ATTENTION, BEFORE_ANSWER),
            BUSY => {
                self.enter(IDLE, 0);
                self.react();
            }
            _ => self.shift(board),
        }
    }

    /// One step of a byte.
    fn shift(&mut self, board: &mut impl Board) {
        let phase = self.link.phase;
        let step = self.link.step;
        self.link.step += 1;
        self.link.wait = HALF_BIT;
        if step == 0 {
            self.link.shift = 0;
            match phase {
                ATTENTION => {
                    self.link.pins.treq = false;
                    self.link.wait = ATTENTION_WINDOW;
                }
                SYNC => self.link.pins.treq = false,
                FINISH => {
                    self.link.pins.treq = true;
                    if self.reply.source == SOURCE_I2C {
                        board.i2c_stop();
                    }
                    self.reply.source = SOURCE_NONE;
                }
                SEND => {
                    self.link.shift = self.next_byte(board);
                    self.link.pins.treq = self.reply_is_complete();
                }
                _ => {}
            }
            board.link(self.link.pins);
        } else if step & 1 == 1 {
            self.link.pins.clock = false;
            self.link.pins.data = phase == RECEIVE || self.link.shift & 0x80 != 0;
            let level = board.link(self.link.pins);
            self.link.shift = self.link.shift << 1 | u8::from(level);
        } else {
            self.link.pins.clock = true;
            if step == 16 {
                self.link.wait = 0;
            }
            board.link(self.link.pins);
            if step == 16 {
                self.link.pins.data = true;
                board.link(self.link.pins);
                self.shifted();
            }
        }
    }

    /// A byte is through.
    fn shifted(&mut self) {
        self.link.phase = match self.link.phase {
            RECEIVE => {
                let index = usize::from(self.command_length);
                if let Some(place) = self.command.get_mut(index) {
                    *place = self.link.shift;
                    self.command_length += 1;
                }
                RECEIVED
            }
            ATTENTION => CALLED,
            // Quirk 1, with a host that let go during the byte. The end of the
            // byte interrupts it, and with TREQ still low that is the call.
            SEND if self.link.host.tip && self.reply.sent == 1 && !self.link.pins.treq => {
                self.reply.sent = 0;
                CALLED
            }
            SEND => SENT,
            SYNC => {
                self.stop_polling();
                SYNCED
            }
            _ => IDLE,
        };
        self.link.step = 0;
        self.react();
    }
}
