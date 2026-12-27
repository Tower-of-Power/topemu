// SPDX-License-Identifier: MPL-2.0
//! The serial port (crate header, quirk 20).
//!
//! Formats, flags and the bit rate are `official` \[2] pp. 47 to 50. Where
//! in a bit the receiver samples, and what an overrun keeps, are
//! `inferred`.

use top_state::Pod;

/// Control bit 4: the transmitter is on.
pub const TRANSMIT: u8 = 0x10;
/// Control bit 3: the receiver is on.
pub const RECEIVE: u8 = 0x08;
/// Control bit 2: no parity bit.
pub const NO_PARITY: u8 = 0x04;
/// Control bit 1: odd parity.
pub const ODD: u8 = 0x02;
/// Control bit 0: two stop bits.
pub const TWO_STOPS: u8 = 0x01;

/// Status bit 5: a frame is coming in.
pub const RECEIVING: u8 = 0x20;
/// Status bit 4: a frame ended before the last one was read.
pub const OVERRUN: u8 = 0x10;
/// Status bit 3: a stop bit was low.
pub const FRAMING: u8 = 0x08;
/// Status bit 2: the parity was wrong.
pub const PARITY: u8 = 0x04;
/// Status bit 1: the transmitter is empty.
pub const TRANSMIT_EMPTY: u8 = 0x02;
/// Status bit 0: a received byte waits.
pub const RECEIVE_FULL: u8 = 0x01;

/// Timer 0 matches in one bit.
pub const MATCHES_PER_BIT: u8 = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Uart {
    #[id(1)]
    control: u8,
    #[id(2)]
    status: u8,
    #[id(3)]
    received: u8,
    /// Bits still to send, the current one lowest.
    #[id(4)]
    send: u16,
    #[id(5)]
    send_left: u8,
    /// Timer matches left in the current bit.
    #[id(6)]
    send_wait: u8,
    /// Bits received, the last one highest.
    #[id(7)]
    receive: u16,
    #[id(8)]
    receive_left: u8,
    /// Timer matches until the next sample.
    #[id(9)]
    receive_wait: u8,
    /// The level of the receive pin, set by whatever is connected.
    #[id(10)]
    pub receive_pin: bool,
}

impl Uart {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        control: 0,
        status: TRANSMIT_EMPTY,
        received: 0,
        send: 0,
        send_left: 0,
        send_wait: 0,
        receive: 0,
        receive_left: 0,
        receive_wait: 0,
        receive_pin: true,
    };
}

/// The parity bit of a byte for a control register value.
const fn parity(control: u8, byte: u8) -> bool {
    (byte.count_ones() % 2 == 1) != (control & ODD != 0)
}

impl Uart {
    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    #[must_use]
    pub const fn status(&self) -> u8 {
        self.status
    }

    #[must_use]
    pub const fn received(&self) -> u8 {
        self.received
    }

    /// Bits left to shift out on `TxDB` (zero when idle).
    #[must_use]
    pub const fn send_left(&self) -> u8 {
        self.send_left
    }

    /// Timer 0 matches left in the current transmitted bit.
    #[must_use]
    pub const fn send_wait(&self) -> u8 {
        self.send_wait
    }

    /// Bits left to sample on `RxDB` (zero when idle).
    #[must_use]
    pub const fn receive_left(&self) -> u8 {
        self.receive_left
    }

    /// Timer 0 matches until the next receive sample.
    #[must_use]
    pub const fn receive_wait(&self) -> u8 {
        self.receive_wait
    }

    /// Whether a restored state is one the hardware can be in.
    pub(crate) const fn is_valid(&self) -> bool {
        const fn side(left: u8, wait: u8, most: u8) -> bool {
            left == 0 || (left <= most && wait != 0 && wait <= MATCHES_PER_BIT)
        }
        side(self.send_left, self.send_wait, 12) && side(self.receive_left, self.receive_wait, 11)
    }

    /// The level of the transmit pin.
    #[must_use]
    pub const fn transmit_pin(&self) -> bool {
        self.send_left == 0 || self.send & 1 != 0
    }

    /// Whether a frame is on its way in either direction, or starts now.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.send_left != 0
            || self.receive_left != 0
            || (self.control & RECEIVE != 0 && !self.receive_pin)
    }

    /// Write URTC. Turning a side off resets it.
    pub fn write_control(&mut self, value: u8) {
        self.control = value;
        if value & TRANSMIT == 0 {
            self.send_left = 0;
            self.status |= TRANSMIT_EMPTY;
        }
        if value & RECEIVE == 0 {
            self.receive_left = 0;
            self.status &= !RECEIVING;
        }
    }

    /// Write URTT: send a byte. A write while the transmitter is off or
    /// still sending starts nothing (`inferred`).
    pub fn write_data(&mut self, value: u8) {
        if self.control & TRANSMIT == 0 || self.send_left != 0 {
            return;
        }
        // The start bit is the zero below the data.
        let mut frame = u16::from(value) << 1;
        let mut length = 9;
        if self.control & NO_PARITY == 0 {
            frame |= u16::from(parity(self.control, value)) << length;
            length += 1;
        }
        let stops = 1 + (self.control & TWO_STOPS);
        self.send = frame | (3 << length);
        self.send_left = length + stops;
        self.send_wait = MATCHES_PER_BIT;
        self.status &= !TRANSMIT_EMPTY;
    }

    /// Read URTS. This clears the three error flags.
    pub fn read_status(&mut self) -> u8 {
        let status = self.status;
        self.status &= !(OVERRUN | FRAMING | PARITY);
        status
    }

    /// Read URTR. This marks the byte as read.
    pub fn read_data(&mut self) -> u8 {
        self.status &= !RECEIVE_FULL;
        self.received
    }

    /// Advance by matches of timer 0 and return whether a frame ended in
    /// either direction, which requests the interrupt.
    pub fn advance(&mut self, matches: u32) -> bool {
        self.advance_with_tx(matches, |_, _| {})
    }

    /// Also report each change of `TxDB` with the zero-based index of the
    /// timer match that shifted it out. A step can span several bits.
    pub(crate) fn advance_with_tx(&mut self, matches: u32, mut tx: impl FnMut(u32, bool)) -> bool {
        let mut ended = false;
        for index in 0..matches {
            if !self.busy() {
                break;
            }
            let before = self.transmit_pin();
            ended |= self.shift_out();
            let high = self.transmit_pin();
            if high != before {
                tx(index, high);
            }
            ended |= self.shift_in();
        }
        ended
    }

    fn shift_out(&mut self) -> bool {
        if self.send_left == 0 {
            return false;
        }
        self.send_wait -= 1;
        if self.send_wait != 0 {
            return false;
        }
        self.send_wait = MATCHES_PER_BIT;
        self.send >>= 1;
        self.send_left -= 1;
        if self.send_left != 0 {
            return false;
        }
        self.status |= TRANSMIT_EMPTY;
        true
    }

    /// The bits the receiver samples: start, data, parity and the first
    /// stop bit.
    const fn receive_length(self) -> u8 {
        if self.control & NO_PARITY == 0 {
            11
        } else {
            10
        }
    }

    fn shift_in(&mut self) -> bool {
        if self.receive_left == 0 {
            if self.control & RECEIVE == 0 || self.receive_pin {
                return false;
            }
            self.receive_left = self.receive_length();
            self.receive_wait = MATCHES_PER_BIT / 2;
            self.status |= RECEIVING;
        }
        self.receive_wait -= 1;
        if self.receive_wait != 0 {
            return false;
        }
        if self.receive_left == self.receive_length() && self.receive_pin {
            // The line rose before the middle of the start bit.
            self.receive_left = 0;
            self.status &= !RECEIVING;
            return false;
        }
        self.receive_wait = MATCHES_PER_BIT;
        self.receive = (self.receive >> 1) | (u16::from(self.receive_pin) << 15);
        self.receive_left -= 1;
        if self.receive_left != 0 {
            return false;
        }
        self.finish_receive();
        true
    }

    fn finish_receive(&mut self) {
        self.status &= !RECEIVING;
        let frame = self.receive >> (16 - self.receive_length());
        let [data, ..] = (frame >> 1).to_le_bytes();
        if self.receive & 0x8000 == 0 {
            self.status |= FRAMING;
        }
        if self.control & NO_PARITY == 0 && (frame >> 9 & 1 != 0) != parity(self.control, data) {
            self.status |= PARITY;
        }
        if self.status & RECEIVE_FULL == 0 {
            self.received = data;
            self.status |= RECEIVE_FULL;
        } else {
            self.status |= OVERRUN;
        }
    }
}
