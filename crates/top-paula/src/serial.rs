// SPDX-License-Identifier: MPL-2.0
//! The serial port (UART).
//!
//! ```text
//! SERDAT   the word to send with its stop bit, lowest bit first; the highest
//!          bit that is set ends the word
//! SERPER   15 LONG (receive 9 data bits), 14-0 colour clocks per bit, less 1
//! SERDATR  15 OVRUN  14 RBF, copy of the request in INTREQ
//!          13 TBE  12 TSRE  11 RXD, the pin
//!          9-0 the word received: 8 data bits and the stop bit in bit 8, or
//!          9 data bits and the stop bit in bit 9
//! ```
//!
//! (Official \[1], appendix A.)
//!
//! # Behaviour and quirks
//!
//! 1. A word written to `SERDAT` moves to the shift register as soon as that
//!    is empty, which raises `TBE`. A start bit goes out before it.
//!    (Official \[1]; consensus \[4]\[5].)
//! 2. The shift register is empty when no set bit is left in it. A word of
//!    zero takes only the time of the start bit. (Consensus \[4]\[5].)
//! 3. The receiver starts at a falling edge of the pin and samples each bit in
//!    its middle, the first data bit 1.5 bit times after the edge.
//!    (Consensus \[4]\[5].)
//! 4. A word that arrives while the `RBF` request is set replaces the one in
//!    the buffer and sets `OVRUN`. Clearing the request in `INTREQ` clears
//!    `OVRUN`. (Official \[1]; single source \[5] for the replacement.)
//! 5. A change of `SERPER` works from the next bit.
//!
//! `U-4991` lists what has no source: the time of the interrupts, the pin after a word without a stop bit,
//! and a stop bit that reads low.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

/// `SERPER`: 9 data bits are received.
pub const SERPER_LONG: u16 = 0x8000;
/// `SERDATR`: a word was lost.
pub const SERDATR_OVRUN: u16 = 0x8000;
/// `SERDATR`: the receive buffer is full.
pub const SERDATR_RBF: u16 = 0x4000;
/// `SERDATR`: the transmit buffer is empty.
pub const SERDATR_TBE: u16 = 0x2000;
/// `SERDATR`: the transmit shift register is empty.
pub const SERDATR_TSRE: u16 = 0x1000;
/// `SERDATR`: the level of the receive pin.
pub const SERDATR_RXD: u16 = 0x0800;

/// Events of a step of the port.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SerialEvents {
    /// The transmit buffer became empty.
    pub transmit_empty: bool,
    /// A word is in the receive buffer.
    pub received: bool,
}

/// State of the port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Serial {
    /// `SERPER`.
    pub period: u16,
    /// `SERDAT`, the transmit buffer.
    pub buffer: u16,
    /// The transmit buffer holds a word.
    pub buffer_full: bool,
    /// The transmit shift register; bit 0 is on the pin.
    shift: u32,
    /// Bits to send, with the one on the pin.
    send_bits: u8,
    /// Colour clocks left of the bit on the pin.
    send_clocks: u16,
    /// Bits received so far.
    receive_shift: u16,
    /// Bits to receive, with the stop bit.
    receive_bits: u8,
    /// Bits of the whole word, with the stop bit.
    receive_length: u8,
    /// Colour clocks to the next sample.
    receive_clocks: u16,
    /// The receive buffer, 10 bits.
    pub received: u16,
    /// A word was lost.
    pub overrun: bool,
    /// The level of the receive pin.
    receive_pin: bool,
}

pod_struct!(Serial {
    1 => period: u16,
    2 => buffer: u16,
    3 => buffer_full: bool,
    4 => shift: u32 => 0..0x2_0000,
    5 => send_bits: u8 => 0..18,
    6 => send_clocks: u16,
    7 => receive_shift: u16 => 0..0x400,
    8 => receive_bits: u8 => 0..11,
    9 => receive_length: u8 => 0..11,
    10 => receive_clocks: u16,
    11 => received: u16 => 0..0x400,
    12 => overrun: bool,
    13 => receive_pin: bool,
});

impl Serial {
    /// Nothing to send, nothing received, the receive pin high.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            period: 0,
            buffer: 0,
            buffer_full: false,
            shift: 0,
            send_bits: 0,
            send_clocks: 0,
            receive_shift: 0,
            receive_bits: 0,
            receive_length: 0,
            receive_clocks: 0,
            received: 0,
            overrun: false,
            receive_pin: true,
        }
    }

    /// Colour clocks of a bit, 1 to 32768.
    const fn bit_clocks(&self) -> u16 {
        (self.period & !SERPER_LONG) + 1
    }

    /// A write to `SERDAT`. True when the word moves on at once and the
    /// buffer is empty again (quirk 1).
    pub const fn write_data(&mut self, value: u16) -> bool {
        self.buffer = value;
        self.buffer_full = true;
        if self.send_bits != 0 {
            return false;
        }
        self.load();
        true
    }

    /// Moves the buffer to the shift register, with the start bit.
    const fn load(&mut self) {
        self.shift = (self.buffer as u32) << 1;
        self.send_bits = 17 - (self.buffer.leading_zeros() & 0x1F) as u8;
        self.send_clocks = self.bit_clocks();
        self.buffer_full = false;
    }

    /// The level the port gives its transmit pin; high at rest.
    #[must_use]
    pub const fn transmit_pin(&self) -> bool {
        self.send_bits == 0 || self.shift & 1 != 0
    }

    /// The level on the receive pin. Call it at each change (quirk 3).
    pub const fn set_receive_pin(&mut self, level: bool) {
        if self.receive_pin && !level && self.receive_bits == 0 {
            self.receive_length = if self.period & SERPER_LONG == 0 {
                9
            } else {
                10
            };
            self.receive_bits = self.receive_length;
            self.receive_shift = 0;
            let bit = self.bit_clocks();
            self.receive_clocks = bit + bit / 2;
        }
        self.receive_pin = level;
    }

    /// Colour clocks to the next change of the port, `None` at rest.
    #[must_use]
    pub fn clocks_left(&self) -> Option<u32> {
        let send = (self.send_bits != 0).then_some(self.send_clocks);
        let receive = (self.receive_bits != 0).then_some(self.receive_clocks);
        send.into_iter().chain(receive).min().map(u32::from)
    }

    /// Lets `clocks` pass, at most [`Self::clocks_left`]. `full` is the `RBF`
    /// request, for quirk 4.
    pub fn pass(&mut self, clocks: u32, full: bool) -> SerialEvents {
        debug_assert!(self.clocks_left().is_none_or(|left| clocks <= left));
        let clocks = u16::try_from(clocks).unwrap_or(u16::MAX);
        let mut events = SerialEvents::default();
        if self.send_bits != 0 {
            self.send_clocks -= clocks;
            if self.send_clocks == 0 {
                self.send_bits -= 1;
                self.shift >>= 1;
                self.send_clocks = self.bit_clocks();
                if self.send_bits == 0 && self.buffer_full {
                    self.load();
                    events.transmit_empty = true;
                }
            }
        }
        if self.receive_bits != 0 {
            self.receive_clocks -= clocks;
            if self.receive_clocks == 0 {
                let position = self.receive_length - self.receive_bits;
                self.receive_shift |= u16::from(self.receive_pin) << position;
                self.receive_bits -= 1;
                self.receive_clocks = self.bit_clocks();
                if self.receive_bits == 0 {
                    self.received = self.receive_shift;
                    self.overrun |= full;
                    events.received = true;
                }
            }
        }
        events
    }

    /// `SERDATR`; `full` is the `RBF` request.
    #[must_use]
    pub const fn read(&self, full: bool) -> u16 {
        let mut value = self.received;
        if self.overrun {
            value |= SERDATR_OVRUN;
        }
        if full {
            value |= SERDATR_RBF;
        }
        if !self.buffer_full {
            value |= SERDATR_TBE;
        }
        if self.send_bits == 0 {
            value |= SERDATR_TSRE;
        }
        if self.receive_pin {
            value |= SERDATR_RXD;
        }
        value
    }
}
