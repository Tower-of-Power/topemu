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
//!    node (U-4247).
//! 3. Which coincidence sets and which clears each flip-flop, and their
//!    state at power-on, are U-4246. The inputs are named after what they
//!    do to the ball, and [`crate::board`] holds the provisional polarity.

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
    /// this after `fire` on every line the button is down.
    pub fn release(&mut self) {
        self.latched = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{coincidence, coincidences};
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
    }
}
