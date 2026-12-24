// SPDX-License-Identifier: MPL-2.0
//! Programmable clock generator of the video controller, "Athens Prime"
//! (crate header, note 5).
//!
//! # Register map
//!
//! Eight byte registers behind the serial bus of the Cuda, at address
//! [`BUS_ADDRESS`]. All of it is `reference` \[2], \[3].
//!
//! ```text
//! 0  identification, 0x41 (read only)
//! 1  D2, bits 5-0     4  not described
//! 2  N2, bits 5-0     5  D1, bits 5-0
//! 3  P2: bits 5-4     6  N1, bits 5-0
//!    source, bits     7  P1: bits 1-0
//!    1-0 divider         divider
//! ```
//!
//! A divider field of 0, 1, 2 or 3 divides by 8, 4, 2 or 1. The source of
//! the pixel clock is
//!
//! ```text
//! 0  crystal x N2 / (D2 x P2)
//! 1  crystal x N1 / (D1 x P1 x P2)
//! 2  the clock that passes straight through, / P2
//! 3  reserved
//! ```
//!
//! # Quirks
//!
//! 1. The crystal has 20 MHz. The clock that passes straight through has
//!    31.3344 MHz, as in the reference (U-5040).
//! 2. A write to N2, D2 or P2 sets the pixel clock. A setting without a
//!    meaning, with a zero in N or D or with the reserved source, leaves
//!    the last clock (`reference`).
//! 3. At power on the clock passes straight through, undivided
//!    (`reference`; \[3] halves it and says that this is not documented).
//! 4. Bit 7 of P2 turns the pixel clock off in \[3]. The reference ignores
//!    it, and so does this file (U-5040).

use top_state::Pod;

/// Address on the serial bus of the Cuda.
pub const BUS_ADDRESS: u8 = 0x29;

/// The crystal, in hertz.
const CRYSTAL: u64 = 20_000_000;
/// The clock that passes straight through, in hertz.
const STRAIGHT: u64 = 31_334_400;
const IDENTIFICATION: u8 = 0x41;

const D2: usize = 1;
const N2: usize = 2;
const P2: usize = 3;
const D1: usize = 5;
const N1: usize = 6;
const P1: usize = 7;

/// A pixel clock of `hertz / divider`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PixelClock {
    #[id(1)]
    pub hertz: u64,
    #[id(2)]
    pub divider: u64,
}

impl PixelClock {
    const MOST_HERTZ: u64 = CRYSTAL * 63;
    const MOST_DIVIDER: u64 = 63 * 8 * 8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct ClockGenerator {
    #[id(1)]
    registers: [u8; 8],
    #[id(2)]
    clock: PixelClock,
}

impl Default for ClockGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockGenerator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            registers: [IDENTIFICATION, 0, 0, 0, 0, 0, 0, 0],
            clock: PixelClock {
                hertz: STRAIGHT,
                divider: 1,
            },
        }
    }

    /// The pixel clock that comes out.
    #[must_use]
    pub const fn clock(&self) -> PixelClock {
        self.clock
    }

    /// Reads a register, or `None` when there is none with this number.
    #[must_use]
    pub fn read(&self, register: u8) -> Option<u8> {
        self.registers
            .as_slice()
            .get(usize::from(register))
            .copied()
    }

    /// Writes a register. Returns `false` when there is none with this
    /// number.
    pub fn write(&mut self, register: u8, value: u8) -> bool {
        let register = usize::from(register);
        let Some(place) = self.registers.get_mut(register) else {
            return false;
        };
        if register != 0 {
            *place = value;
        }
        if matches!(register, D2 | N2 | P2) {
            self.clock = self.setting().unwrap_or(self.clock);
        }
        true
    }

    /// The clock that the registers ask for, if they have a meaning.
    fn setting(&self) -> Option<PixelClock> {
        let factor = |register: usize| u64::from(self.registers[register] & 0x3F);
        let post = |register: usize| 8 >> (self.registers[register] & 3);
        let (hertz, divider) = match self.registers[P2] >> 4 & 3 {
            0 => (CRYSTAL * factor(N2), factor(D2)),
            1 => (CRYSTAL * factor(N1), factor(D1) * post(P1)),
            2 => (STRAIGHT, 1),
            _ => return None,
        };
        (hertz != 0 && divider != 0).then_some(PixelClock {
            hertz,
            divider: divider * post(P2),
        })
    }

    /// Whether a saved generator can exist.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        let clock = self.clock;
        self.registers[0] == IDENTIFICATION
            && clock.hertz != 0
            && clock.hertz <= PixelClock::MOST_HERTZ
            && clock.divider != 0
            && clock.divider <= PixelClock::MOST_DIVIDER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(writes: &[(u8, u8)]) -> (u64, u64) {
        let mut generator = ClockGenerator::new();
        for &(register, value) in writes {
            assert!(generator.write(register, value));
            assert!(generator.is_valid());
        }
        let clock = generator.clock();
        (clock.hertz, clock.divider)
    }

    #[test]
    fn each_source_has_its_ratio() {
        assert_eq!(clock(&[]), (31_334_400, 1));
        assert_eq!(clock(&[(3, 0x22)]), (31_334_400, 2));
        // 20 MHz x 35 / (14 x 2)
        assert_eq!(clock(&[(1, 14), (2, 35), (3, 2)]), (700_000_000, 28));
        assert_eq!(
            clock(&[(5, 7), (6, 22), (7, 1), (3, 0x13)]),
            (440_000_000, 28)
        );
        // Only the low six bits of a factor count.
        assert_eq!(clock(&[(1, 0x41), (2, 0xC3), (3, 3)]), (60_000_000, 1));
    }

    #[test]
    fn a_setting_without_a_meaning_leaves_the_clock() {
        assert_eq!(clock(&[(2, 35)]), (31_334_400, 1));
        assert_eq!(clock(&[(1, 14)]), (31_334_400, 1));
        assert_eq!(clock(&[(3, 0x22), (3, 0x30)]), (31_334_400, 2));
        assert_eq!(clock(&[(3, 0x22), (3, 0x10)]), (31_334_400, 2));
    }

    #[test]
    fn the_identification_is_read_only() {
        let mut generator = ClockGenerator::new();
        assert!(generator.write(0, 0xFF) && generator.write(4, 0x5A));
        assert_eq!(
            (generator.read(0), generator.read(4)),
            (Some(0x41), Some(0x5A))
        );
        assert!(!generator.write(8, 0));
        assert_eq!(generator.read(8), None);
    }
}
