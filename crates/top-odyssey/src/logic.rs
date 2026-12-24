// SPDX-License-Identifier: MPL-2.0
//! Flip-flop module 703494, gate matrix 703495 and the crowbar.
//!
//! The gate matrix is a diode AND network on the live video signals. It
//! reports the ball touching player 1, player 2 or the wall (service manual
//! 6500-7). Two flip-flops remember the result: the English flip-flop
//! "changes ball direction and control when it touches player", the ball
//! flip-flop "makes ball bounce when it touches wall". The crowbar is a
//! thyristor that "causes ball and/or player to disappear at coincidence"
//! and stays latched until RESET.
//!
//! 1. A coincidence exists on a line when the lit parts of two spots share
//!    at least one tick. A real diode gate needs some overlap to move its
//!    output; the minimum is not known and is taken as one tick (U-4247).
//! 2. The two players touching is not a gate matrix output. The cards that
//!    use it join both player video signals on the crowbar's coincidence
//!    node, where two diodes and a pull-up form one more AND gate.
//! 3. A flip-flop has two trigger inputs, each the base of one of its lower
//!    transistors (6500-9, 6500-10). A pulse on module pin 3 turns that
//!    side on and drives the output high; a pulse on pin 5 drives it low.
//!    Grounding an input does the opposite: it turns that transistor off,
//!    and the other side takes over. RESET works this way, by grounding.
//! 4. When both inputs are pulsed on one line, the pulse that ends last
//!    decides. When both are grounded neither transistor can conduct and
//!    the output is not defined; the model keeps the state it had.

use crate::{spot::SpotId, timing::Window};

/// Bits of a coincidence mask.
pub mod coincidence {
    /// Ball and player 1 overlap.
    pub const BALL_PLAYER1: u8 = 1 << 0;
    /// Ball and player 2 overlap.
    pub const BALL_PLAYER2: u8 = 1 << 1;
    /// Ball and wall overlap.
    pub const BALL_WALL: u8 = 1 << 2;
    /// The two players overlap.
    pub const PLAYERS: u8 = 1 << 3;
    /// Ball and either player.
    pub const BALL_PLAYER: u8 = BALL_PLAYER1 | BALL_PLAYER2;
}

/// Coincidences among the lit segments of one line, indexed by [`SpotId`].
/// An empty segment (unpowered, disabled or off this line) touches nothing.
#[must_use]
pub fn coincidences(segments: &[Window; 4]) -> u8 {
    let ball = segments[SpotId::Ball.index()];
    let player1 = segments[SpotId::Player1.index()];
    let player2 = segments[SpotId::Player2.index()];
    let barrier = segments[SpotId::Wall.index()];
    let mut found = 0;
    if ball.overlaps(player1) {
        found |= coincidence::BALL_PLAYER1;
    }
    if ball.overlaps(player2) {
        found |= coincidence::BALL_PLAYER2;
    }
    if ball.overlaps(barrier) {
        found |= coincidence::BALL_WALL;
    }
    if player1.overlaps(player2) {
        found |= coincidence::PLAYERS;
    }
    found
}

/// The end of the last coincidence of `mask` on this line, or `None` when
/// none of them happens.
#[must_use]
pub fn last_contact(segments: &[Window; 4], mask: u8) -> Option<u64> {
    let with = |a: SpotId, b: SpotId| segments[a.index()].intersect(segments[b.index()]);
    [
        (
            coincidence::BALL_PLAYER1,
            with(SpotId::Ball, SpotId::Player1),
        ),
        (
            coincidence::BALL_PLAYER2,
            with(SpotId::Ball, SpotId::Player2),
        ),
        (coincidence::BALL_WALL, with(SpotId::Ball, SpotId::Wall)),
        (coincidence::PLAYERS, with(SpotId::Player1, SpotId::Player2)),
    ]
    .into_iter()
    .filter(|(bit, overlap)| mask & bit != 0 && !overlap.is_empty())
    .map(|(_, overlap)| overlap.end)
    .max()
}

/// What reaches the two inputs of a flip-flop during one line. The names
/// say where the output goes, not which pin it is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    /// End of the last pulse that drives the output high, if any.
    pub pulse_high: Option<u64>,
    /// End of the last pulse that drives the output low, if any.
    pub pulse_low: Option<u64>,
    /// A RESET contact grounds the input whose loss drives the output high.
    pub hold_high: bool,
    /// The same for low.
    pub hold_low: bool,
}

/// One bistable module. `high` is the level of its output pin 6.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct FlipFlop {
    #[id(1)]
    pub high: bool,
}

impl FlipFlop {
    /// Drive the output high or low. Repeating a trigger changes nothing:
    /// the two inputs are separate, so the module does not toggle.
    pub fn drive(&mut self, high: bool) {
        self.high = high;
    }

    /// Apply one line of input. A held RESET wins over any pulse.
    pub fn settle(&mut self, inputs: Inputs) {
        match (inputs.hold_low, inputs.hold_high) {
            (true, true) => {}
            (low, high) if low != high => self.drive(high),
            _ => {
                if inputs.pulse_high.is_some() || inputs.pulse_low.is_some() {
                    self.drive(inputs.pulse_high >= inputs.pulse_low);
                }
            }
        }
    }
}

/// The thyristor latch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct Crowbar {
    #[id(1)]
    pub latched: bool,
}

impl Crowbar {
    /// A gate pulse: the thyristor conducts and holds.
    pub fn fire(&mut self) {
        self.latched = true;
    }

    /// RESET shorts the thyristor; it stops conducting. While the button is
    /// held it cannot latch again, which the caller enforces by calling
    /// this after `fire` on every line the button is down. The transistor
    /// that does it holds the same line down, so the spots stay dark until
    /// the button is let go ([`crate::board`]).
    pub fn release(&mut self) {
        self.latched = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{FlipFlop, Inputs, coincidence, coincidences, last_contact};
    use crate::{spot::SpotId, timing::Window};

    #[test]
    fn overlap_of_lit_segments_is_a_coincidence() {
        let mut segments = [Window::EMPTY; 4];
        segments[SpotId::Ball.index()] = Window::new(100, 200);
        segments[SpotId::Player2.index()] = Window::new(199, 300);
        segments[SpotId::Wall.index()] = Window::new(200, 260);
        assert_eq!(coincidences(&segments), coincidence::BALL_PLAYER2);
        segments[SpotId::Player1.index()] = Window::new(250, 400);
        assert_eq!(
            coincidences(&segments),
            coincidence::BALL_PLAYER2 | coincidence::PLAYERS
        );
        assert_eq!(
            last_contact(&segments, coincidence::BALL_PLAYER2),
            Some(200)
        );
        assert_eq!(
            last_contact(&segments, coincidence::BALL_PLAYER2 | coincidence::PLAYERS),
            Some(300)
        );
        assert_eq!(last_contact(&segments, coincidence::BALL_WALL), None);
    }

    #[test]
    fn the_last_pulse_of_a_line_and_a_held_reset_decide() {
        let settle = |high, inputs| {
            let mut module = FlipFlop { high };
            module.settle(inputs);
            module.high
        };
        let pulses = |pulse_high, pulse_low| Inputs {
            pulse_high,
            pulse_low,
            ..Inputs::default()
        };
        for before in [false, true] {
            assert_eq!(settle(before, Inputs::default()), before);
            assert!(settle(before, pulses(Some(5), None)));
            assert!(!settle(before, pulses(None, Some(5))));
            assert!(settle(before, pulses(Some(9), Some(5))));
            assert!(!settle(before, pulses(Some(5), Some(9))));
            // RESET against a pulse the other way.
            let held = Inputs {
                hold_low: true,
                ..pulses(Some(9), None)
            };
            assert!(!settle(before, held));
            let both = Inputs {
                hold_high: true,
                ..held
            };
            assert_eq!(settle(before, both), before);
        }
    }
}
