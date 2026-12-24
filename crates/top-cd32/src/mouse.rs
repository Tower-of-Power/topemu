// SPDX-License-Identifier: MPL-2.0
//! The Amiga mouse: movement as two pairs of quadrature signals.
//!
//! Each axis has two switches, 90 degrees out of phase. One count of
//! movement changes one of the two. The counters are in Lisa, see
//! [`top_aga::joy`]; here is only the device.
//!
//! ```text
//! count modulo 4   pulse pin   quadrature pin
//! 0                high        high
//! 1                low         high
//! 2                low         low
//! 3                high        low
//! ```
//!
//! (Official \[1] figure 8-2 and appendix E, crate header.)
//!
//! # Behaviour and quirks
//!
//! 1. Right and down count up, left and up count down. (Official \[1].)
//! 2. The host gives a movement at once; the mouse sends it one count at a
//!    time, one every [`LINES_PER_COUNT`] lines on each axis. This is a choice
//!    of this device and not a measurement. It keeps the counts between two
//!    fields under 127, above which the direction is ambiguous to software.
//!    (Official \[1] for that limit.) What does not fit in one field is
//!    dropped, so that the pointer stops when the hand does.

use top_state::pod_struct;

/// Lines between two counts of an axis (quirk 2).
pub const LINES_PER_COUNT: u8 = 3;
/// Most counts of an axis that wait to be sent: the lines of the shortest
/// field, 262 on NTSC, by [`LINES_PER_COUNT`].
pub const MAX_WAITING: i16 = 87;

/// The mouse without its buttons.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mouse {
    /// Counts to send, horizontal and vertical.
    pub waiting: [i16; 2],
    /// Position modulo 4 of the two axes.
    pub phase: [u8; 2],
    /// Lines until the next count.
    pub lines: u8,
}

pod_struct!(Mouse {
    1 => waiting: [i16; 2],
    2 => phase: [u8; 2],
    3 => lines: u8 => 0..3,
});

impl Mouse {
    /// The state after reset.
    pub const RESET: Self = Self {
        waiting: [0; 2],
        phase: [0; 2],
        lines: 0,
    };
}

impl Default for Mouse {
    fn default() -> Self {
        Self::RESET
    }
}

impl Mouse {
    /// The hand moves the mouse by some counts, right and down positive.
    pub fn push(&mut self, movement: [i16; 2]) {
        for (waiting, counts) in self.waiting.iter_mut().zip(movement) {
            *waiting = waiting
                .saturating_add(counts)
                .clamp(-MAX_WAITING, MAX_WAITING);
        }
    }

    /// The end of a video line.
    pub fn line(&mut self) {
        if self.lines != 0 {
            self.lines -= 1;
            return;
        }
        self.lines = LINES_PER_COUNT - 1;
        for (waiting, phase) in self.waiting.iter_mut().zip(&mut self.phase) {
            let step = waiting.signum();
            *waiting -= step;
            *phase = match step {
                1 => (*phase + 1) & 3,
                -1 => phase.wrapping_sub(1) & 3,
                _ => *phase,
            };
        }
    }

    /// Levels of pins 1 to 4, bit 0 for pin 1.
    #[must_use]
    pub const fn pins(&self) -> u8 {
        let [horizontal, vertical] = self.phase;
        let (h, hq) = signals(horizontal);
        let (v, vq) = signals(vertical);
        v as u8 | (h as u8) << 1 | (vq as u8) << 2 | (hq as u8) << 3
    }
}

/// The pulse and the quadrature signal of a phase.
const fn signals(phase: u8) -> (bool, bool) {
    let phase = phase & 3;
    (phase == 0 || phase == 3, phase < 2)
}
