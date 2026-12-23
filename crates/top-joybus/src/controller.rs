// SPDX-License-Identifier: MPL-2.0
//! Standard controller state (`doc-recalled` \[1]).

use top_state::pod_struct;

/// Button bits of the first two bytes of the controller state, as one
/// big-endian 16-bit value.
pub mod button {
    pub const A: u16 = 1 << 15;
    pub const B: u16 = 1 << 14;
    pub const Z: u16 = 1 << 13;
    pub const START: u16 = 1 << 12;
    pub const D_UP: u16 = 1 << 11;
    pub const D_DOWN: u16 = 1 << 10;
    pub const D_LEFT: u16 = 1 << 9;
    pub const D_RIGHT: u16 = 1 << 8;
    /// Set by the controller when L, R and Start are held together; the
    /// stick origin is then reset and Start reads released.
    pub const RESET: u16 = 1 << 7;
    pub const L: u16 = 1 << 5;
    pub const R: u16 = 1 << 4;
    pub const C_UP: u16 = 1 << 3;
    pub const C_DOWN: u16 = 1 << 2;
    pub const C_LEFT: u16 = 1 << 1;
    pub const C_RIGHT: u16 = 1 << 0;
}

/// State of a standard controller. The stick axes are two's-complement
/// bytes; a real stick reaches roughly two thirds of the 8-bit range.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Controller {
    pub buttons: u16,
    pub stick_x: u8,
    pub stick_y: u8,
}

impl Controller {
    /// The four bytes answered to the controller-state command.
    #[must_use]
    pub const fn state(self) -> [u8; 4] {
        [
            (self.buttons >> 8) as u8,
            self.buttons as u8,
            self.stick_x,
            self.stick_y,
        ]
    }
}

pod_struct!(Controller { 1 => buttons: u16, 2 => stick_x: u8, 3 => stick_y: u8 });
