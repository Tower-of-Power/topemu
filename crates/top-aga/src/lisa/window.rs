// SPDX-License-Identifier: MPL-2.0
//! Lisa: the horizontal display window and the border.
//!
//! Lisa has only the horizontal part of the window. Alice has the vertical
//! part, and outside it fetches no bit planes, so that Lisa sees no `BPL1DAT`
//! and shows a line of border.
//!
//! ```text
//! $08E DIWSTRT   7-0 H7-H0 of the start
//! $090 DIWSTOP   7-0 H7-H0 of the stop
//! $1E4 DIWHIGH   13 stop H8  12-11 stop in 35 ns
//!                5 start H8  4-3 start in 35 ns, the others are Alice's
//! $106 BPLCON3   5 BRDRBLNK  1 BRDSPRT
//! ```
//!
//! (Official \[2].) `H` counts low-resolution pixels.
//!
//! # Behaviour and quirks
//!
//! 1. The window opens at the pixel where the horizontal counter equals the
//!    start and closes at the one where it equals the stop, which is the first
//!    pixel of the border. Where both are equal it is closed. (Official \[1]
//!    for the first part; \[9]\[10] for the second, where \[11] opens it.)
//! 2. A start or stop that the counter does not reach changes nothing, and the
//!    window stays as it was, also into the next lines. (Consensus
//!    \[9]\[10]\[11].)
//! 3. A write to `DIWSTRT` or `DIWSTOP` cancels `DIWHIGH`: until the next write
//!    to it, `H8` is 0 for the start and 1 for the stop and the 35 ns bits are
//!    zero. (Official \[1]\[2]; consensus \[9]\[10] that each of the two writes
//!    cancels both halves.)
//! 4. The planes are shown from the first `BPL1DAT` of the line on, and only
//!    inside the window. Everything else is border, with the colour of entry
//!    0. (Official \[1]; consensus \[9]\[10]\[11].)
//! 5. Sprites are shown in the same area; the delay after `BPL1DAT` is shorter.
//!    (Consensus \[9]\[10]\[11]; single source \[9] for the delay, see the
//!    table in [`super`].)
//! 6. `BRDSPRT` shows the sprites in the border too. It has no effect with
//!    `BRDRBLNK`. (Official \[2] for the first; \[9]\[10] for the second, but
//!    \[9] not in its widest overscan setting, and \[11] shows them: `U-4994`.) Both need `ECSENA`, quirk 6 of [`super`].
//! 7. `BRDRBLNK` makes the border black. This area begins and ends one
//!    super-high-resolution pixel before the border: the last pixel of the
//!    window is black, and the last one before the window has the colour of
//!    entry 0. (Official \[2] for the black; single source \[9]
//!    `drawing.cpp:2696-2716, 7130-7148` for the pixel, `U-4994`.)
//!
//! `BRDNTRAN` makes the border opaque for a genlock and does not change the
//! picture. It is not modelled.
//!
//! # Known unknowns
//!
//! - `U-4902`: the delays of the registers and of `BPL1DAT`.
//! - `U-4994`: the points marked above.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

use super::{BRDRBLNK, BRDSPRT, effective_bplcon3};

/// `H8` of a position in super-high-resolution pixels.
const H8: u16 = 0x400;
/// `H7` to `H0`.
const LOW: u16 = 0x3FC;

/// What `BPLCON3` puts in the border.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Border {
    /// Black, not entry 0 (quirk 7).
    pub blank: bool,
    /// Sprites are shown (quirk 6).
    pub sprites: bool,
}

impl Border {
    /// Decodes the registers.
    #[must_use]
    pub const fn new(bplcon0: u16, bplcon3: u16) -> Self {
        let bplcon3 = effective_bplcon3(bplcon0, bplcon3);
        let blank = bplcon3 & BRDRBLNK != 0;
        Self {
            blank,
            sprites: bplcon3 & BRDSPRT != 0 && !blank,
        }
    }
}

/// What is allowed at a pixel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct View {
    /// The planes; if not, the pixel is border.
    pub planes: bool,
    /// The sprites.
    pub sprites: bool,
    /// Where no sprite is seen the pixel is black, also with `planes`.
    pub black: bool,
}

/// The window comparison and its state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    /// The start, in super-high-resolution pixels.
    pub start: u16,
    /// The stop.
    pub stop: u16,
    /// The counter is between start and stop.
    pub open: bool,
    /// The line had a `BPL1DAT`, as the planes see it.
    pub planes: bool,
    /// The line had a `BPL1DAT`, as the sprites see it.
    pub sprites: bool,
}

pod_struct!(Window {
    1 => start: u16,
    2 => stop: u16,
    3 => open: bool,
    4 => planes: bool,
    5 => sprites: bool,
});

impl Window {
    /// The state after reset.
    pub const RESET: Self = Self {
        start: 0,
        stop: 0,
        open: false,
        planes: false,
        sprites: false,
    };
}

impl Default for Window {
    fn default() -> Self {
        Self::RESET
    }
}

impl Window {
    /// A write to `DIWSTRT` (quirk 3).
    pub fn write_start(&mut self, value: u16) {
        self.start = (value & 0xFF) << 2;
        self.stop = (self.stop & LOW) | H8;
    }

    /// A write to `DIWSTOP` (quirk 3).
    pub fn write_stop(&mut self, value: u16) {
        self.start &= LOW;
        self.stop = ((value & 0xFF) << 2) | H8;
    }

    /// A write to `DIWHIGH`.
    pub fn write_high(&mut self, value: u16) {
        let upper = |bits: u16| ((bits & 0x20) << 5) | ((bits >> 3) & 3);
        self.start = (self.start & LOW) | upper(value);
        self.stop = (self.stop & LOW) | upper(value >> 8);
    }

    /// The horizontal blank before a line: waits for `BPL1DAT` again. The
    /// window itself stays as it is (quirk 2).
    pub fn begin_line(&mut self) {
        self.planes = false;
        self.sprites = false;
    }

    /// Runs the pixel at `counter`, the horizontal counter in
    /// super-high-resolution pixels.
    pub fn step(&mut self, counter: u16, border: Border) -> View {
        if counter == self.start {
            self.open = true;
        }
        if counter == self.stop {
            self.open = false;
        }
        let planes = self.open && self.planes;
        let next = counter + 1;
        View {
            planes,
            sprites: border.sprites || (self.open && self.sprites),
            black: border.blank
                && if planes {
                    next == self.stop
                } else {
                    !self.planes || next != self.start
                },
        }
    }
}
