// SPDX-License-Identifier: MPL-2.0
//! Alice's light-pen position latch.
//!
//! `BPLCON0` bit 3 (`LPEN`) enables latching. `BEAMCON0` bit 13
//! (`LPENDIS`) selects live position readback even while the latch is
//! armed. The latched coordinates replace V10–V0 and H8–H1 in `VPOSR` and
//! `VHPOSR`. The console's chip identification and the current LOF and LOL
//! bits still come from the live `VPOSR`. (Official \[1\] chapter 8 and
//! \[2\] `BEAMCON0`; single source \[9\] `custom.cpp:2532-2570, 2650-2657`
//! for the live flags.)
//!
//! # Behaviour and quirks
//!
//! 1. The first active-display pen edge freezes the coordinates. With no
//!    earlier hit, the start of vertical blank freezes them instead.
//!    The end of internal vertical blank releases the latch. Clearing
//!    `LPEN` also releases it. (Official \[1\], chapter 8; single source
//!    \[9\] `custom.cpp:3698-3708, 5710-5735` for clearing `LPEN` and
//!    enabling it inside blank.)
//! 2. A CD32 can drive this input. Its controller 2 pin 6 (`_FIRE1`)
//!    connects to Alice's active-low pen-trigger input. A button or the
//!    CD32 pad's shift clock on that line can produce a falling edge.
//!    (Official Commodore CD32 Rev. 4 schematic, sheets 2 and 5, and its
//!    accompanying game controller schematic:
//!    <https://www.amigawiki.org/dnl/schematics/CD32_R4.pdf>.)
//!
//! # Known unknowns
//!
//! - `U-4982`: the exact colour clock and priority of automatic latch and
//!   release relative to vertical blank and a control write.
//!
//! Numbered references are listed in the crate header.

use crate::beam::Standard;
use crate::counter::{Blank, Counter};
use top_state::pod_struct;

/// `BPLCON0`: enable the light-pen latch.
pub const LPEN: u16 = 0x0008;
/// `BEAMCON0`: select live coordinates for readback.
pub const LPENDIS: u16 = 0x2000;

/// Frozen position, retained independently of the running beam counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightPen {
    latched: bool,
    line: u16,
    clock: u8,
    pin_high: bool,
}

pod_struct!(LightPen {
    1 => latched: bool,
    2 => line: u16 => 0..0x0800,
    3 => clock: u8,
    4 => pin_high: bool,
});

impl LightPen {
    /// Power-on state with live position readback.
    pub const RESET: Self = Self {
        latched: false,
        line: 0,
        clock: 0,
        pin_high: true,
    };

    /// Sample Alice's active-low trigger pin once per colour clock.
    /// `blank` describes the internal vertical blank position of `beam`.
    pub const fn step(&mut self, beam: &Counter, bplcon0: u16, pin_high: bool, blank: Blank) {
        let pen_edge = self.pin_high && !pin_high;
        if bplcon0 & LPEN == 0 || matches!(blank, Blank::Last) {
            *self = Self::RESET;
        } else if !self.latched && (pen_edge || matches!(blank, Blank::Inside)) {
            self.latched = true;
            self.line = beam.line;
            self.clock = beam.clock;
        }
        self.pin_high = pin_high;
    }

    const fn read_position(&self, beam: &Counter, bplcon0: u16, beamcon0: u16) -> Counter {
        let mut position = *beam;
        if self.latched && bplcon0 & LPEN != 0 && beamcon0 & LPENDIS == 0 {
            position.line = self.line;
            position.clock = self.clock;
        }
        position
    }

    /// `VPOSR` at the caller's beam read edge.
    #[must_use]
    pub const fn vposr(
        &self,
        beam: &Counter,
        standard: Standard,
        bplcon0: u16,
        beamcon0: u16,
    ) -> u16 {
        self.read_position(beam, bplcon0, beamcon0).vposr(standard)
    }

    /// `VHPOSR` at the caller's beam read edge.
    #[must_use]
    pub const fn vhposr(&self, beam: &Counter, bplcon0: u16, beamcon0: u16) -> u16 {
        self.read_position(beam, bplcon0, beamcon0).vhposr()
    }
}

#[cfg(test)]
mod tests;
