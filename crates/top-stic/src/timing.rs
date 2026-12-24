// SPDX-License-Identifier: MPL-2.0
//! Frame timing constants, in processor machine cycles (lib.rs note 1).
//!
//! Sources and confidence per value: lib.rs note 1. U-4300 covers what is
//! still open for NTSC, U-4305 covers PAL.

use top_state::Pod;

/// Pixels (crystal periods) per machine cycle.
pub const PIXELS_PER_CYCLE: u32 = 4;

/// The timing of one television standard. Positions are machine cycles from
/// the start of vertical blank, where the interrupt is requested.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Timing {
    /// Machine cycles per scan line.
    pub cycles_per_line: u16,
    /// Scan lines per frame.
    pub lines: u16,
    /// Cycles the interrupt request stays asserted when it is not
    /// acknowledged.
    pub interrupt_hold: u16,
    /// End of the register window, and the moment the display-enable strobe
    /// is evaluated.
    pub register_window: u16,
    /// End of the GROM and GRAM window. The first, short bus request
    /// follows at once.
    pub graphics_window: u16,
    /// Cycles from the end of the graphics window to the bus request of card
    /// row 0 with both delay registers at zero.
    pub first_row_offset: u16,
    /// Cycles the short bus request before card row 0 lasts.
    pub first_request_hold: u8,
    /// Cycles the bus request of a card row lasts.
    pub row_request_hold: u8,
    /// Cycles the bus request after the last card row lasts. It happens only
    /// with a vertical delay of zero.
    pub last_request_hold: u8,
    /// Latest cycle of a row request at which a grant still counts.
    pub grant_deadline: u8,
}

impl Timing {
    /// NTSC boards (U-4300).
    pub const NTSC: Self = Self {
        cycles_per_line: 57,
        lines: 262,
        interrupt_hold: 2907,
        register_window: 2900,
        graphics_window: 3796,
        first_row_offset: 143,
        first_request_hold: 57,
        row_request_hold: 110,
        last_request_hold: 44,
        grant_deadline: 68,
    };

    /// PAL and SECAM boards. Only the line structure has a source. The rest
    /// are the values the reference emulator marks as guesses (U-4305).
    pub const PAL: Self = Self {
        cycles_per_line: 64,
        lines: 312,
        interrupt_hold: 6400,
        register_window: 6393,
        graphics_window: 7456,
        first_row_offset: 160,
        first_request_hold: 64,
        row_request_hold: 118,
        last_request_hold: 60,
        grant_deadline: 82,
    };

    /// Machine cycles per frame.
    #[must_use]
    pub fn cycles_per_frame(&self) -> u32 {
        u32::from(self.cycles_per_line) * u32::from(self.lines)
    }

    /// Machine cycles per card row: eight pixel rows of two lines.
    #[must_use]
    pub fn cycles_per_row(&self) -> u32 {
        u32::from(self.cycles_per_line) * 16
    }

    /// Position of the bus request of card row 0 under the two delay
    /// registers. Row `n` follows `n` times [`Self::cycles_per_row`] later.
    #[must_use]
    pub fn first_row_request(&self, horizontal_delay: u8, vertical_delay: u8) -> u32 {
        u32::from(self.graphics_window)
            + u32::from(self.first_row_offset)
            + u32::from(self.cycles_per_line) * 2 * u32::from(vertical_delay)
            + u32::from(horizontal_delay) / PIXELS_PER_CYCLE
    }
}

/// The access window of the frame sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Window {
    /// Registers, GROM and GRAM are reachable.
    Registers = 0,
    /// GROM and GRAM are reachable, registers are not.
    Graphics = 1,
    /// The chip owns the graphics memories.
    Display = 2,
}
