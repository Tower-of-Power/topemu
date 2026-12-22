// SPDX-License-Identifier: MPL-2.0
//! Atari ST mouse jack wiring (controller peripherals §2).

use top_state::pod_struct;

use super::mouse_motion::MouseMotion;
use crate::controller::PotDrive;

/// Encoder positions and targets, absolute deadlines, and button state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StMouseState {
    motion: MouseMotion,
}

pod_struct!(StMouseState {
    1 => motion: MouseMotion,
});

/// Atari ST mouse connected to one controller jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StMouse(StMouseState);

impl StMouse {
    /// Queue signed Q16 encoder steps at an absolute CPU-cycle tick.
    /// Advance earlier edges first and preserve any already scheduled edge.
    pub fn queue_motion(&mut self, now: u64, x_q16: i32, y_q16: i32) {
        self.0.motion.queue_motion(now, x_q16, y_q16);
    }

    /// Apply encoder edges through the given absolute CPU-cycle tick.
    pub fn advance_to(&mut self, now: u64) {
        self.0.motion.advance_to(now);
    }

    pub fn set_left(&mut self, pressed: bool) {
        self.0.motion.set_left(pressed);
    }

    pub fn set_right(&mut self, pressed: bool) {
        self.0.motion.set_right(pressed);
    }

    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        self.0
            .motion
            .direction_levels([0xF, 0xD, 0xC, 0xE], [0xF, 0x7, 0x3, 0xB])
    }

    #[must_use]
    pub const fn trigger_level(self) -> bool {
        self.0.motion.trigger_level()
    }

    #[must_use]
    pub const fn pot_drives(self) -> [PotDrive; 2] {
        self.0.motion.pot_drives()
    }

    #[must_use]
    pub fn next_deadline(self) -> Option<u64> {
        self.0.motion.next_deadline()
    }

    #[must_use]
    pub const fn state(self) -> StMouseState {
        self.0
    }

    #[must_use]
    pub const fn from_state(state: StMouseState) -> Self {
        Self(state)
    }
}
