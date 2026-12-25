// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Magnavox Odyssey (1972).
//!
//! The console has no processor and no memory, so its debugger shows signals:
//! the voltages and delays that place each shape, the contacts between
//! shapes, and the latches those contacts set.

use alloc::vec::Vec;

use crate::{DebugError, Probe};

/// The four shapes of the picture, in the order of [`OdysseySignalView::spots`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OdysseySpot {
    Player1,
    Player2,
    Ball,
    Wall,
}

impl OdysseySpot {
    pub const ALL: [Self; 4] = [Self::Player1, Self::Player2, Self::Ball, Self::Wall];
}

/// One shape generator on the line shown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OdysseySpotView {
    /// The card supplies this generator.
    pub powered: bool,
    /// The crowbar or a held RESET keeps the shape dark. A shape that touches
    /// another one on this line was lit, even if that contact then fired the
    /// crowbar.
    pub dark: bool,
    /// Control voltages in millivolts.
    pub horizontal_mv: u16,
    pub vertical_mv: u16,
    /// Start and end on the line, in ticks after the line's start. Equal when
    /// the control voltage gives no pulse.
    pub across: [u64; 2],
    /// Start and end in the field, in ticks after the field's start. Equal
    /// when the control voltage gives no pulse.
    pub down: [u64; 2],
    /// Lengths of the two size pulses in ticks, which the factory set with
    /// trimmers.
    pub size: [u64; 2],
}

/// Output level of the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OdysseyLevel {
    Sync,
    Background,
    Spot,
}

/// The parts of the console that remember a contact.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OdysseyLatches {
    /// Output of the flip-flop that picks the live ENGLISH control.
    pub english_high: bool,
    /// Output of the flip-flop that bounces the ball off the wall.
    pub ball_high: bool,
    /// The crowbar holds its shapes dark.
    pub crowbar: bool,
}

/// The signals of the last line the console produced.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OdysseySignalView {
    /// The console has a card, which is its power switch.
    pub powered: bool,
    /// Line in the field, from zero.
    pub line: u32,
    pub line_ticks: u64,
    pub ticks_per_second: u64,
    /// By [`OdysseySpot`].
    pub spots: [OdysseySpotView; 4],
    /// Output level and the offset in ticks where it starts, in order. Empty
    /// without power.
    pub levels: Vec<(u64, OdysseyLevel)>,
    /// The pairs of shapes that touch on this line.
    pub contacts: Vec<[OdysseySpot; 2]>,
    pub latches: OdysseyLatches,
}

/// Debugger methods of the Magnavox Odyssey.
pub trait OdysseyProbeExt: Probe {
    /// The signals of the last line the console produced, read without side
    /// effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no line to show.
    fn odyssey_signals(&self) -> Result<OdysseySignalView, DebugError>;
}

/// Debugger commands of the Magnavox Odyssey.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OdysseyCommand {}

impl OdysseyCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn OdysseyProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
