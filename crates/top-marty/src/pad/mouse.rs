// SPDX-License-Identifier: MPL-2.0
//! The mouse \[1, section 10] (quirk 84), a unit of the pad ports. Each edge of
//! the common line puts the next four bits of a report on the data lines.

use top_state::{Pod, StateError};

use super::{Buttons, DATA};
use crate::clock::MICROSECOND;

#[cfg(test)]
mod tests;

/// Largest movement of a report in one direction.
const REPORT: i32 = 127;
/// A longer pause before the third edge starts a new report.
const MIDDLE_PAUSE: u64 = 150 * MICROSECOND;
/// The same before the other edges (U-4755).
const PAUSE: u64 = 1000 * MICROSECOND;

/// Part of a report on the data lines: the high and the low half of X, then of
/// Y.
const X_HIGH: u8 = 0;
const X_LOW: u8 = 1;
const Y_LOW: u8 = 3;

/// A mouse in a pad port. It uses buttons A (left) and B (right).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mouse {
    /// Buttons that the player holds.
    #[id(1)]
    pub buttons: Buttons,
    /// Movement not reported yet, X then Y, as the player sees it: right and
    /// down are positive.
    #[id(2)]
    motion: [i32; 2],
    /// The report under way as the console reads it: right and down are
    /// negative.
    #[id(3)]
    report: [u8; 2],
    /// Part of it on the data lines.
    #[id(4)]
    part: u8,
    /// Time of the last edge of the common line.
    #[id(5)]
    edge: u64,
}

impl Mouse {
    /// Just plugged in.
    pub const IDLE: Self = Self {
        buttons: Buttons::NONE,
        motion: [0; 2],
        report: [0; 2],
        part: Y_LOW,
        edge: 0,
    };

    /// The player moved the mouse by these counts, right and down positive.
    pub fn move_by(&mut self, x: i32, y: i32) {
        for (motion, counts) in self.motion.iter_mut().zip([x, y]) {
            *motion = motion.saturating_add(counts);
        }
    }

    /// The common line changed.
    pub(super) fn common_edge(&mut self, now: u64) {
        let pause = if self.part == X_LOW {
            MIDDLE_PAUSE
        } else {
            PAUSE
        };
        let late = now.saturating_sub(self.edge) > pause;
        self.edge = now;
        if self.part != Y_LOW && !late {
            self.part += 1;
            return;
        }
        self.part = X_HIGH;
        for (motion, report) in self.motion.iter_mut().zip(&mut self.report) {
            let counts = (*motion).clamp(-REPORT, REPORT);
            *motion -= counts;
            *report = (-counts).to_le_bytes()[0];
        }
    }

    /// The four data lines.
    pub(super) fn data(self) -> u8 {
        let [x, y] = self.report;
        let axis = if self.part <= X_LOW { x } else { y };
        // The even parts are the high halves.
        if self.part & 1 == 0 {
            axis >> 4
        } else {
            axis & DATA
        }
    }

    /// Forget the movement and the report under way.
    pub(super) fn reset(&mut self) {
        *self = Self {
            buttons: self.buttons,
            ..Self::IDLE
        };
    }

    /// Check a loaded copy.
    ///
    /// # Errors
    /// When a button, the part of the report or the time cannot be.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        self.buttons.validate()?;
        if self.part <= Y_LOW && self.edge <= now {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
