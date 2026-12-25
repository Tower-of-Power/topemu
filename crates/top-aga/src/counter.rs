// SPDX-License-Identifier: MPL-2.0
//! Alice's beam counters and the registers that show them.
//!
//! ```text
//! VPOSR  / VPOSW   15 LOF  14-8 chip identification (read only)
//!                  7 LOL (read only)  2-0 V10-V8
//! VHPOSR / VHPOSW  15-8 V7-V0  7-0 H8-H1 (colour clocks)
//! ```
//!
//! (Official \[1]\[2].)
//!
//! # Behaviour and quirks
//!
//! 1. A total register holds the number of the last position, so a line has
//!    one colour clock more than its total. A long line and a long field have
//!    one more again. (Official \[2], `HTOTAL` and `VTOTAL`.)
//! 2. Lines alternate between short and long unless the `PAL` or the `LOLDIS`
//!    bit of `BEAMCON0` is set. (Official \[2].)
//! 3. The long-field bit toggles at the end of a field while `LACE` is set
//!    and otherwise keeps its value, so software can choose the length of a
//!    progressive field with `VPOSW`. (Official \[1] for the toggle; consensus
//!    \[9]\[10] for the rest.)
//! 4. The line number does not change where the horizontal counter returns
//!    to 0. It changes two colour clocks later, so `VHPOSR` reads the old line
//!    with positions 0 and 1. (Consensus \[9]\[10].)
//! 5. The counters wrap when they are equal to the last position, not when
//!    they are above it. A write past the end lets them run to the end of their
//!    width: eight bits for colour clocks and eleven for lines. The last line of
//!    a long field always wraps, also in a short field. (Single source \[9].)
//! 6. A write to `VPOSW` clears `LOL`, whatever it writes. (Consensus
//!    \[9]\[10].)
//! 7. A read returns the counters as they are in the colour clock after the one
//!    of the access, and a write reaches them two clocks late. Both belong to
//!    the bus slot and not to the counters: the caller applies them. `U-4909`
//!    keeps the details. (Consensus \[9]\[10] for the read: \[10] reads five
//!    clocks ahead of its own bus position, which is the same count, see
//!    quirk 5 of [`crate::beam`]. Single source \[9] for the write.)
//! 8. The identification is `$22` or `$23` for a PAL Alice, by revision, and
//!    `$10` more for NTSC. Which revision the console has is not documented; the
//!    later one is used, as in \[9]. (Official \[2] for the values.) The number
//!    follows the chip's strap and not the `PAL` bit.
//!
//! 9. Vertical blank is the last line of a field and the lines from 0 to 25
//!    (PAL) or 20 (NTSC). (Consensus \[9] `custom.cpp:10462, 10535, 10559` and
//!    \[11] `agnus_spritedma.v:33`; \[10] `Agnus.cpp:856-885` ends it one line
//!    earlier for NTSC, `U-4968`.)
//!
//! 10. For programmed lines too short to reach colour clock 2, the model
//!     advances the vertical counter at the horizontal wrap. At the maximum
//!     representable total, the extra clock or line of a long period is
//!     capped to the width of the corresponding counter. (`U-4981`.)
//!
//! The programmed registers are in [`crate::beam::BeamRegisters`].
//! The light-pen latch is in [`crate::light_pen`].
//!
//! # Known unknowns
//!
//! - `U-4909`: the position the comparators and a register access see.
//! - `U-4968`: the last line of vertical blank for NTSC.
//! - `U-4981`: terminal counts at the limits of the programmed beam.
//!
//! References are numbered in the crate header.

use crate::beam::Standard;
use top_state::pod_struct;

/// `BEAMCON0`: no alternation of long and short lines.
pub const LOLDIS: u16 = 0x0800;
/// `BEAMCON0`: the fixed decodes are those of PAL.
pub const PAL: u16 = 0x0020;

/// `VPOSR`: long field.
pub const LOF: u16 = 0x8000;
/// `VPOSR`: long line.
pub const LOL: u16 = 0x0080;

/// The horizontal position at which the line number changes (quirk 4).
pub const LINE_CHANGE: u8 = 2;

const VERTICAL_MASK: u16 = 0x07FF;

/// The totals the counters compare with (quirks 1 and 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Totals {
    /// Last colour clock of a short line.
    pub last_clock: u8,
    /// Last line of a short field.
    pub last_line: u16,
    /// Lines alternate between short and long.
    pub alternate: bool,
    /// Last line of vertical blank (quirk 9).
    pub blank_end: u16,
}

/// Where a line is in vertical blank (quirk 9).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blank {
    /// Outside it.
    Outside,
    /// In it, before its last line.
    Inside,
    /// The last line of it.
    Last,
}

impl Totals {
    /// The fixed totals that the `PAL` and `LOLDIS` bits of `beamcon0`
    /// select.
    #[must_use]
    pub const fn fixed(beamcon0: u16) -> Self {
        let pal = beamcon0 & PAL != 0;
        Self {
            last_clock: 226,
            last_line: if pal { 311 } else { 261 },
            alternate: !pal && beamcon0 & LOLDIS == 0,
            blank_end: if pal { 25 } else { 20 },
        }
    }

    /// Last representable colour clock of the current line.
    #[must_use]
    pub const fn last_clock(self, long_line: bool) -> u8 {
        self.last_clock.saturating_add(long_line as u8)
    }

    /// Last representable line of the current field.
    #[must_use]
    pub const fn last_line(self, long_field: bool) -> u16 {
        if long_field && self.last_line < VERTICAL_MASK {
            self.last_line + 1
        } else {
            self.last_line
        }
    }
}

/// What began in the colour clock that [`Counter::step`] moved to.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Edge {
    /// The horizontal counter returned to 0.
    pub line: bool,
    /// The line number changed.
    pub vertical: bool,
    /// The line number returned to 0: a new field.
    pub field: bool,
}

/// The beam counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Counter {
    /// Colour clock within the line, `H8..H1`.
    pub clock: u8,
    /// Line within the field, `V10..V0`.
    pub line: u16,
    /// `LOF`: this field is long.
    pub long_field: bool,
    /// `LOL`: this line is long.
    pub long_line: bool,
}

pod_struct!(Counter {
    1 => clock: u8,
    2 => line: u16 => 0..0x0800,
    3 => long_field: bool,
    4 => long_line: bool,
});

impl Counter {
    /// The state after reset.
    pub const RESET: Self = Self {
        clock: 0,
        line: 0,
        long_field: false,
        long_line: false,
    };
}

impl Default for Counter {
    fn default() -> Self {
        Self::RESET
    }
}

impl Counter {
    /// Moves to the next colour clock. `lace` is the interlace bit of
    /// `BPLCON0`.
    pub const fn step(&mut self, totals: Totals, lace: bool) -> Edge {
        let mut edge = Edge {
            line: false,
            vertical: false,
            field: false,
        };
        let last_clock = totals.last_clock(self.long_line);
        if self.clock == last_clock {
            self.clock = 0;
            self.long_line = totals.alternate && !self.long_line;
            edge.line = true;
        } else {
            self.clock = self.clock.wrapping_add(1);
        }
        if self.clock == LINE_CHANGE || (edge.line && last_clock < LINE_CHANGE) {
            edge.vertical = true;
            let long_end = totals.last_line(true);
            if self.line == long_end || (self.line == totals.last_line && !self.long_field) {
                self.line = 0;
                self.long_field ^= lace;
                edge.field = true;
            } else {
                self.line = (self.line + 1) & VERTICAL_MASK;
            }
        }
        edge
    }

    /// Where the current line is in vertical blank.
    #[must_use]
    pub const fn blank(&self, totals: Totals) -> Blank {
        let last_line = totals.last_line(self.long_field);
        if self.line == totals.blank_end {
            Blank::Last
        } else if self.line < totals.blank_end || self.line == last_line {
            Blank::Inside
        } else {
            Blank::Outside
        }
    }

    /// The value of `VPOSR` for these counters.
    #[must_use]
    pub const fn vposr(&self, standard: Standard) -> u16 {
        let long_field = if self.long_field { LOF } else { 0 };
        let long_line = if self.long_line { LOL } else { 0 };
        long_field | long_line | (chip_identification(standard) << 8) | (self.line >> 8)
    }

    /// The value of `VHPOSR` for these counters.
    #[must_use]
    pub const fn vhposr(&self) -> u16 {
        let [_, line] = self.line.to_be_bytes();
        u16::from_be_bytes([line, self.clock])
    }

    /// A write to `VPOSW` takes effect.
    pub const fn write_vposw(&mut self, value: u16) {
        self.long_field = value & LOF != 0;
        self.long_line = false;
        self.line = ((value & 7) << 8) | (self.line & 0x00FF);
    }

    /// A write to `VHPOSW` takes effect.
    pub const fn write_vhposw(&mut self, value: u16) {
        let [line, clock] = value.to_be_bytes();
        self.line = (self.line & 0x0700) | line as u16;
        self.clock = clock;
    }
}

/// Bits 14 to 8 of `VPOSR` (quirk 8).
#[must_use]
pub const fn chip_identification(standard: Standard) -> u16 {
    match standard {
        Standard::Pal => 0x23,
        Standard::Ntsc => 0x33,
    }
}
