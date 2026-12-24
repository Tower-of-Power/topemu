// SPDX-License-Identifier: MPL-2.0
//! Television field generator \[1, section 7.3].
//!
//! The console's field runs by itself. No register changes it, and it does not
//! stop with the display controller, `single-source (FMT)`. Its position is a
//! function of the time since power-on, so the generator has no state to save.

use crate::clock::{FIELD, LINE_CLOCKS, VIDEO};

/// Video clocks in one field, 262.5 lines.
const FIELD_CLOCKS: u32 = (FIELD / VIDEO) as u32;
/// Video clocks in one line.
const LINE: u32 = LINE_CLOCKS as u32;
/// Length of vertical sync, 3 lines, `single-source (FMT)`: about 191 µs.
const VERTICAL_SYNC: u32 = 3 * LINE;
/// Length of horizontal sync, 4.7 µs, `single-source (Geartowns)`. The test
/// asks for a share of 5 to 10 percent of a line.
const HORIZONTAL_SYNC: u32 = 116;

/// Place of the beam in the running field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beam {
    /// Fields that ended since power-on.
    pub field: u64,
    /// Whole video clocks since the field started, below 409,500.
    pub clock: u32,
}

impl Beam {
    /// The beam at `uptime` grid ticks after power-on. The first field starts
    /// at power-on, a `choice`.
    #[must_use]
    pub const fn at(uptime: u64) -> Self {
        Self {
            field: uptime / FIELD,
            clock: (uptime % FIELD / VIDEO) as u32,
        }
    }

    /// Lines run on from field to field. A field is half a line longer than a
    /// whole number of them, so every second one starts in the middle of a
    /// line, `single-source (Geartowns)`.
    #[must_use]
    pub const fn starts_in_mid_line(self) -> bool {
        self.field % 2 == 1
    }

    /// The first three lines of the field.
    #[must_use]
    pub const fn vertical_sync(self) -> bool {
        self.clock < VERTICAL_SYNC
    }

    /// The start of each line.
    #[must_use]
    pub const fn horizontal_sync(self) -> bool {
        let phase = if self.starts_in_mid_line() {
            LINE / 2
        } else {
            0
        };
        (self.clock + phase) % LINE < HORIZONTAL_SYNC
    }

    /// Read of port `FDA0h`. Bit 0 is one in vertical sync and bit 1 is zero in
    /// horizontal sync, `single-source (FMT)`. The other bits read zero,
    /// `single-source (Geartowns)`.
    #[must_use]
    pub const fn sync_status(self) -> u8 {
        self.vertical_sync() as u8 | (!self.horizontal_sync() as u8) << 1
    }
}

/// Start of the first field after `uptime`, in grid ticks since power-on. The
/// owner then calls [`crate::interrupt::Interrupts::raise_vertical`]. None past
/// the end of the clock's range.
#[must_use]
pub const fn next_field(uptime: u64) -> Option<u64> {
    uptime.checked_add(FIELD - uptime % FIELD)
}

const _: () = assert!(FIELD_CLOCKS as u64 * VIDEO == FIELD);

#[cfg(test)]
mod tests;
