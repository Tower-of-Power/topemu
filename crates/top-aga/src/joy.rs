// SPDX-License-Identifier: MPL-2.0
//! Lisa: the counters of the direction pins of the two controller ports.
//!
//! ```text
//! $00A JOY0DAT, $00C JOY1DAT   15-8 vertical count, 7-0 horizontal count
//! $036 JOYTEST                 writes bits 7-2 of all four counts:
//!                              15-10 vertical, 7-2 horizontal
//!
//! count       pin (mouse)             pin (joystick)
//! vertical    1 V,  3 VQ              1 up,   3 left
//! horizontal  2 H,  4 HQ              2 down, 4 right
//! ```
//!
//! (Official \[1] chapter 8 and appendix E.)
//!
//! # Behaviour and quirks
//!
//! 1. Bits 1 and 0 of a count are not stored. They follow the two pins at
//!    all times: bit 1 is the inverse of the quadrature pin, and bit 0 is the
//!    exclusive OR of the two pins. This is why a joystick can be read here.
//!    (Official \[1] figure 8-2 and table 8-3.)
//! 2. Bits 7 to 2 count up when bits 1 and 0 go from 3 to 0, and down when
//!    they go from 0 to 3. Both counts wrap at 8 bits. A jump by two moves
//!    no other bit. (Official \[1] for the wrap; single source \[9]
//!    `inputdevice.cpp:3625-3663` for the jump.) A joystick can go from 0
//!    to 3 or back with one switch, and so changes the upper bits too.
//! 3. `JOYTEST` does not change bits 1 and 0. (Official \[1] appendix A;
//!    \[9] `inputdevice.cpp:3771-3778`.)
//!
//! The pins reach the chip through a multiplexer. The time of a sample is not
//! modelled: a change of a pin is visible at once.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

/// Pin levels of a port: bit 0 is pin 1, bit 3 is pin 4. An open pin is
/// high.
pub const PINS_IDLE: u8 = 0x0F;

/// The four counts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JoyCounters {
    /// Horizontal and vertical count of port 0, then of port 1.
    pub counts: [u8; 4],
}

pod_struct!(JoyCounters {
    1 => counts: [u8; 4],
});

impl JoyCounters {
    /// The state after reset.
    pub const RESET: Self = Self { counts: [0; 4] };
}

impl Default for JoyCounters {
    fn default() -> Self {
        Self::RESET
    }
}

impl JoyCounters {
    /// The direction pins of `port` (0 or 1) are at `pins`, see
    /// [`PINS_IDLE`]. Call it at every change.
    pub fn set_pins(&mut self, port: usize, pins: u8) {
        let base = 2 * (port & 1);
        // Pins 2 and 4, then pins 1 and 3.
        self.counts[base] = follow(self.counts[base], pins & 0x02 != 0, pins & 0x08 != 0);
        self.counts[base + 1] = follow(self.counts[base + 1], pins & 0x01 != 0, pins & 0x04 != 0);
    }

    /// `JOY0DAT` for port 0, `JOY1DAT` for port 1.
    #[must_use]
    pub fn read(&self, port: usize) -> u16 {
        let base = 2 * (port & 1);
        u16::from_be_bytes([self.counts[base + 1], self.counts[base]])
    }

    /// A write to `JOYTEST` (quirk 3).
    pub fn write_test(&mut self, value: u16) {
        let [vertical, horizontal] = value.to_be_bytes();
        for (index, count) in self.counts.iter_mut().enumerate() {
            let new = if index & 1 == 0 { horizontal } else { vertical };
            *count = (new & 0xFC) | (*count & 0x03);
        }
    }
}

/// The count after its pins have moved to the two levels (quirks 1 and 2).
fn follow(count: u8, pulse: bool, quadrature: bool) -> u8 {
    let low = (u8::from(!quadrature) << 1) | u8::from(pulse != quadrature);
    let upper = match (count & 3, low) {
        (3, 0) => count.wrapping_add(4),
        (0, 3) => count.wrapping_sub(4),
        _ => count,
    };
    (upper & 0xFC) | low
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pins of one axis for a count, from the truth table of figure 8-2:
    /// `(pulse, quadrature)` for counts 0 to 3.
    const PHASES: [(bool, bool); 4] = [(true, true), (false, true), (false, false), (true, false)];

    fn pins(horizontal: u8, vertical: u8) -> u8 {
        let (h, hq) = PHASES[usize::from(horizontal & 3)];
        let (v, vq) = PHASES[usize::from(vertical & 3)];
        u8::from(v) | (u8::from(h) << 1) | (u8::from(vq) << 2) | (u8::from(hq) << 3)
    }

    #[test]
    fn both_axes_count_both_ways_and_wrap() {
        let mut counters = JoyCounters::default();
        for count in (0..=255).chain(0..=5) {
            counters.set_pins(1, pins(count, 0));
            assert_eq!(counters.read(1), u16::from(count));
        }
        for count in (0..5).rev().chain((250..=255).rev()) {
            counters.set_pins(1, pins(count, 0));
            assert_eq!(counters.read(1), u16::from(count));
        }
    }

    #[test]
    fn the_vertical_count_is_the_high_byte() {
        let mut counters = JoyCounters::default();
        for count in 0..=9 {
            counters.set_pins(0, pins(0, count));
        }
        assert_eq!(counters.read(0), 0x0900);
        for count in (0..9).rev().chain([255, 254]) {
            counters.set_pins(0, pins(0, count));
        }
        assert_eq!(counters.read(0), 0xFE00);
        assert_eq!(counters.read(1), 0);
    }

    #[test]
    fn a_joystick_reads_as_in_the_manual() {
        // Up, down, left and right close pins 1 to 4 to ground.
        for switches in 0..16 {
            let mut counters = JoyCounters::default();
            counters.set_pins(0, PINS_IDLE & !switches);
            let value = counters.read(0);
            let bit = |n: u16| (value >> n) & 1 != 0;
            assert_eq!(bit(1), switches & 8 != 0, "right");
            assert_eq!(bit(9), switches & 4 != 0, "left");
            assert_eq!(bit(1) != bit(0), switches & 2 != 0, "down");
            assert_eq!(bit(9) != bit(8), switches & 1 != 0, "up");
        }
    }

    #[test]
    fn the_test_register_keeps_the_pin_bits() {
        let mut counters = JoyCounters::default();
        counters.set_pins(0, pins(2, 1));
        counters.write_test(0xFFFF);
        assert_eq!(counters.read(0), 0xFDFE);
        assert_eq!(counters.read(1), 0xFCFC);
        counters.write_test(0);
        assert_eq!(counters.read(0), 0x0102);
    }
}
