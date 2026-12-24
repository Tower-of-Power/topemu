// SPDX-License-Identifier: MPL-2.0
//! The four pot pins: outputs, levels and counters (crate header, quirks 7
//! to 9).
//!
//! ```text
//! pin  connector        POTGO enable, data   counter
//! 0    port 0, pin 5    bits  9,  8          POT0DAT bits 7-0
//! 1    port 0, pin 9    bits 11, 10          POT0DAT bits 15-8
//! 2    port 1, pin 5    bits 13, 12          POT1DAT bits 7-0
//! 3    port 1, pin 9    bits 15, 14          POT1DAT bits 15-8
//! ```

use top_state::pod_struct;

/// `POTGO`: start the pot counters.
pub const POTGO_START: u16 = 0x0001;
/// Lines the capacitors are discharged for after a start, NTSC.
pub const DISCHARGE_LINES_NTSC: u8 = 7;
/// Lines the capacitors are discharged for after a start, PAL.
pub const DISCHARGE_LINES_PAL: u8 = 8;

/// `POTGO` data bit of a pin. The output enable is the next bit up.
#[must_use]
pub const fn data_bit(pin: usize) -> u16 {
    0x0100 << (2 * (pin & 3))
}

/// `POTGO` output enable bit of a pin.
#[must_use]
pub const fn enable_bit(pin: usize) -> u16 {
    data_bit(pin) << 1
}

/// What the device in the controller port does to a pin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outside {
    /// Nothing connected: the pin keeps its level.
    Open,
    /// Pulled up through a resistor.
    PullUp,
    /// Shorted to ground, stronger than an output of the chip.
    Ground,
}

/// State of the pins and counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pots {
    /// `POTGO` bits 15 to 8 as written; the low byte is zero.
    pub control: u16,
    /// Pin levels, one bit per pin.
    pub levels: u8,
    /// Pins whose counter runs, one bit per pin.
    pub running: u8,
    /// Lines of discharge left.
    pub discharge: u8,
    /// The four counters.
    pub counters: [u8; 4],
}

pod_struct!(Pots {
    1 => control: u16,
    2 => levels: u8 => 0..0x10,
    3 => running: u8 => 0..0x10,
    4 => discharge: u8 => 0..9,
    5 => counters: [u8; 4],
});

impl Pots {
    /// Every pin an input at a low level, counters stopped at zero.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            control: 0,
            levels: 0,
            running: 0,
            discharge: 0,
            counters: [0; 4],
        }
    }

    /// The level the chip drives on a pin, or `None` for an input.
    #[must_use]
    pub const fn driven(&self, pin: usize) -> Option<bool> {
        if self.control & enable_bit(pin) == 0 {
            None
        } else {
            Some(self.control & data_bit(pin) != 0)
        }
    }

    /// A write to `POTGO`. `discharge_lines` is the length of the
    /// discharge for the video standard of the board. Call
    /// [`Self::settle`] after it.
    pub const fn write(&mut self, value: u16, discharge_lines: u8) {
        self.control = value & 0xFF00;
        if value & POTGO_START != 0 {
            self.counters = [0; 4];
            self.running = 0x0F;
            self.discharge = discharge_lines;
        }
    }

    /// Resolves the level of every pin from both sides. Call it after a
    /// write to `POTGO`, at a change outside, and before each
    /// [`Self::line`].
    pub fn settle(&mut self, outside: [Outside; 4]) {
        for (pin, side) in outside.into_iter().enumerate() {
            let bit = 1 << pin;
            let level = match (side, self.driven(pin)) {
                (Outside::Ground, _) => false,
                (_, Some(level)) => level,
                (_, None) if self.discharge != 0 => false,
                (Outside::PullUp, None) => true,
                (Outside::Open, None) => self.levels & bit != 0,
            };
            if level {
                self.levels |= bit;
            } else {
                self.levels &= !bit;
            }
        }
    }

    /// The end of a video line: one line of discharge, or one count for
    /// every counter whose pin is still low.
    pub fn line(&mut self) {
        if self.discharge != 0 {
            self.discharge -= 1;
            return;
        }
        for (pin, counter) in self.counters.iter_mut().enumerate() {
            let bit = 1 << pin;
            if self.levels & bit != 0 {
                self.running &= !bit;
            } else if self.running & bit != 0 {
                *counter = counter.wrapping_add(1);
            }
        }
    }

    /// `POTGOR`: the pin levels in the data bits, zero elsewhere. Bits 7 to
    /// 1 are a chip revision number, zero on Paula.
    #[must_use]
    pub fn read(&self) -> u16 {
        (0..4)
            .filter(|&pin| self.levels & (1 << pin) != 0)
            .fold(0, |value, pin| value | data_bit(pin))
    }

    /// `POT0DAT` for port 0, `POT1DAT` for port 1: pin 9 in the high byte,
    /// pin 5 in the low byte.
    #[must_use]
    pub const fn counts(&self, port: usize) -> u16 {
        let [x0, y0, x1, y1] = self.counters;
        if port == 0 {
            u16::from_be_bytes([y0, x0])
        } else {
            u16::from_be_bytes([y1, x1])
        }
    }
}
