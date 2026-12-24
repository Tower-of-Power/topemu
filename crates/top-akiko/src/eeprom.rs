// SPDX-License-Identifier: MPL-2.0
//! The save memory: a 24C08-class serial EEPROM on the two I²C lines.
//!
//! # Overview
//!
//! 1024 bytes in 64 pages of 16. The chip is always the slave. (Official
//! \[4] of the crate header, for the whole module.)
//!
//! ```text
//! START  data falls while the clock is high
//! STOP   data rises while the clock is high
//! byte   eight bits, highest first, sampled at the rising clock; the
//!        receiver answers in the ninth clock: low is acknowledge
//!
//! control byte   1 0 1 0  A2  A9 A8  R/W
//! write          START control(0) address data... STOP
//! read here      START control(1) data... STOP
//! read there     START control(0) address START control(1) data... STOP
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The bytes of one write stay in the 16-byte page: the low four
//!    address bits wrap and a later byte replaces an earlier one.
//! 2. `STOP` after a data byte starts the internal write. Until it ends the
//!    chip answers no control byte, and software polls with control bytes to
//!    find the end. The time is the 5 ms maximum of the AT24C08C; the part
//!    on the board is not confirmed and may be slower.
//! 3. A read advances the address through all 1024 bytes and wraps. It ends
//!    when the master does not acknowledge a byte.
//! 4. A `START` or a `STOP` inside a byte ends the transfer, and the data
//!    received so far is not written.
//! 5. `A2` is a pin of the chip. It is taken as low on this board: the save
//!    drivers use control bytes from `$A0`.
//!
//! The memory array is not part of [`Eeprom`]: it is the content the
//! session keeps, and [`Eeprom::finish_write`] changes it.

use top_state::pod_struct;

use crate::{EEPROM_BYTES, EEPROM_DEVICE_TYPE, EEPROM_PAGE_BYTES};

/// Longest internal write of the AT24C08C, in milliseconds (quirk 2).
pub const WRITE_TIME_MS: u32 = 5;

/// No transfer, or one this chip does not take part in.
const IDLE: u8 = 0;
/// Receiving the control byte.
const CONTROL: u8 = 1;
/// Receiving the address byte.
const ADDRESS: u8 = 2;
/// Receiving data bytes.
const DATA: u8 = 3;
/// Sending data bytes.
const READ: u8 = 4;

/// Bits of an address inside a page.
const PAGE_MASK: u16 = 0x000F;
/// Bits of an address inside the array.
const ADDRESS_MASK: u16 = 0x03FF;

/// Protocol state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Three line levels and a busy flag.
pub struct Eeprom {
    /// Clock level seen last.
    clock: bool,
    /// Data level seen last, with the drive of this chip.
    data: bool,
    /// This chip pulls the data line low.
    pulls_low: bool,
    /// What the current byte is.
    phase: u8,
    /// Clocks of the current byte so far, the ninth included.
    bits: u8,
    /// The byte being received or sent.
    shift: u8,
    /// Address of the next byte.
    pointer: u16,
    /// Data received for the current page.
    page: [u8; EEPROM_PAGE_BYTES],
    /// Bytes of `page` that hold data, one bit each.
    staged: u16,
    /// The internal write runs.
    writing: bool,
}

pod_struct!(Eeprom {
    1 => clock: bool,
    2 => data: bool,
    3 => pulls_low: bool,
    4 => phase: u8 => 0..5,
    5 => bits: u8 => 0..10,
    6 => shift: u8,
    7 => pointer: u16 => 0..0x400,
    8 => page: [u8; EEPROM_PAGE_BYTES],
    9 => staged: u16,
    10 => writing: bool,
});

impl Eeprom {
    /// The chip after power-on, with both lines high.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            clock: true,
            data: true,
            pulls_low: false,
            phase: IDLE,
            bits: 0,
            shift: 0,
            pointer: 0,
            page: [0; EEPROM_PAGE_BYTES],
            staged: 0,
            writing: false,
        }
    }

    /// True while the chip pulls the data line low.
    #[must_use]
    pub const fn pulls_low(&self) -> bool {
        self.pulls_low
    }

    /// True from the `STOP` of a write until [`Self::finish_write`].
    #[must_use]
    pub const fn writing(&self) -> bool {
        self.writing
    }

    /// Ends the internal write: the page goes into the array. The machine
    /// calls it [`WRITE_TIME_MS`] after [`Self::writing`] became true.
    pub fn finish_write(&mut self, memory: &mut [u8; EEPROM_BYTES]) {
        if !self.writing {
            return;
        }
        let base = usize::from(self.pointer & ADDRESS_MASK & !PAGE_MASK);
        let target = &mut memory[base..base + EEPROM_PAGE_BYTES];
        for (slot, (cell, value)) in target.iter_mut().zip(self.page).enumerate() {
            if self.staged & (1 << slot) != 0 {
                *cell = value;
            }
        }
        self.staged = 0;
        self.writing = false;
    }

    /// Applies the levels the master leaves on the lines. Call it at every
    /// change of either. When both change at once, only the clock edge
    /// counts, with the new data level.
    pub fn lines(&mut self, clock: bool, data: bool, memory: &[u8; EEPROM_BYTES]) {
        let wire = data && !self.pulls_low;
        match (self.clock, clock) {
            (true, true) if self.data && !wire => self.start(),
            (true, true) if !self.data && wire => self.stop(),
            (false, true) => self.rising(wire),
            (true, false) => self.falling(memory),
            _ => {}
        }
        self.clock = clock;
        self.data = data && !self.pulls_low;
    }

    fn start(&mut self) {
        if !self.writing {
            self.staged = 0;
        }
        self.phase = CONTROL;
        self.bits = 0;
        self.pulls_low = false;
    }

    fn stop(&mut self) {
        // The clock of the STOP itself has already counted as one bit.
        if self.phase == DATA && self.staged != 0 && self.bits <= 1 {
            self.writing = true;
        }
        self.phase = IDLE;
        self.bits = 0;
        self.pulls_low = false;
    }

    fn rising(&mut self, wire: bool) {
        if self.phase == IDLE {
            return;
        }
        if self.bits < 8 {
            if self.phase != READ {
                self.shift = (self.shift << 1) | u8::from(wire);
            }
        } else if self.phase == READ && wire {
            // The master does not acknowledge (quirk 3). While this chip
            // acknowledges a control byte it holds the wire low itself.
            self.phase = IDLE;
            self.bits = 0;
            return;
        }
        self.bits += 1;
    }

    fn falling(&mut self, memory: &[u8; EEPROM_BYTES]) {
        match (self.phase, self.bits) {
            (IDLE, _) | (_, 0) => {}
            (READ, 1..=7) => self.send_bit(),
            (READ, 8) => self.pulls_low = false,
            (READ, _) => {
                self.shift = memory[usize::from(self.pointer & ADDRESS_MASK)];
                self.pointer = (self.pointer + 1) & ADDRESS_MASK;
                self.bits = 0;
                self.send_bit();
            }
            (_, 8) => {
                self.pulls_low = self.accept();
                if !self.pulls_low {
                    self.phase = IDLE;
                    self.bits = 0;
                }
            }
            (_, 9) => {
                self.pulls_low = false;
                self.bits = 0;
            }
            _ => {}
        }
    }

    const fn send_bit(&mut self) {
        self.pulls_low = (self.shift << self.bits) & 0x80 == 0;
    }

    /// Takes a received byte. False when the chip does not answer.
    fn accept(&mut self) -> bool {
        let byte = self.shift;
        match self.phase {
            CONTROL => {
                // Device type, and `A2` low (quirk 5).
                if self.writing || byte >> 3 != EEPROM_DEVICE_TYPE << 1 {
                    return false;
                }
                let block = u16::from((byte >> 1) & 3);
                self.pointer = (block << 8) | (self.pointer & 0x00FF);
                self.phase = if byte & 1 == 0 { ADDRESS } else { READ };
            }
            ADDRESS => {
                self.pointer = (self.pointer & 0x0300) | u16::from(byte);
                self.phase = DATA;
            }
            _ => {
                let slot = self.pointer & PAGE_MASK;
                self.page[usize::from(slot)] = byte;
                self.staged |= 1 << slot;
                self.pointer = (self.pointer & !PAGE_MASK) | ((slot + 1) & PAGE_MASK);
            }
        }
        true
    }
}

impl Default for Eeprom {
    fn default() -> Self {
        Self::new()
    }
}
