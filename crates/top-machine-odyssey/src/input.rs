// SPDX-License-Identifier: MPL-2.0
//! The controls a person holds: which unit and which knob.
//!
//! A knob position is a 16-bit fraction of the travel, zero at one stop
//! and `u16::MAX` at the other. The voltage each end gives is in
//! `top_odyssey::controls`.

use top_odyssey::controls::PlayerUnit;

/// One of the two player units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Player {
    One,
    Two,
}

impl Player {
    /// Index into the board's player units.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::One => 0,
            Self::Two => 1,
        }
    }
}

/// One of the three knobs of a player unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    /// The large knob on the left: the spot's horizontal position.
    Horizontal,
    /// The large knob on the right: the spot's vertical position.
    Vertical,
    /// The small knob on the right-hand shaft: the ball's vertical drift.
    English,
}

impl Control {
    /// Turn this knob of `unit` to `position`.
    pub(crate) fn turn(self, unit: &mut PlayerUnit, position: u16) {
        match self {
            Self::Horizontal => unit.horizontal = position,
            Self::Vertical => unit.vertical = position,
            Self::English => unit.english = position,
        }
    }
}
