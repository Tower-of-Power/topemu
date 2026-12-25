// SPDX-License-Identifier: MPL-2.0
//! Rifle accessory 1TL950 (board 703520) on the 6-pin accessory socket.
//!
//! A light dependent resistor behind a lens feeds three transistors. The
//! trigger switch opens a short window; if the resistor sees enough light
//! in it, the rifle fires the crowbar and the target vanishes: player 2's
//! spot with card 9, the ball with card 10. Sliding the pump closes the
//! reset switch and the target returns (service manual 6500-15, 6500-16).
//!
//! 1. The rifle has no connection to the raster. Any bright source counts:
//!    the manual says a lamp or a sunlit window extinguishes the target.
//!    The input is therefore a light level, never a coordinate (plan
//!    decision D10).
//! 2. The level is supplied by the front end for the aimed point. Its unit
//!    is the front end's own 0 to 65,535 scale; `threshold` stands for the
//!    LDR bias trimmer R11 (U-4248).
//! 3. The trigger window follows from C3, R9 and R10: 15.9 ms, just under a
//!    field, so a lit target passes the resistor about once. The model takes one
//!    light level per shot. C3 needs time to empty after a shot, which is
//!    why the manual asks for two seconds between shots; a faster second
//!    shot has a shorter window. That is not modelled (U-4248).
//! 4. The rifle works only when the card links pin 24 to the supply.
//! 5. A shot and a pump stroke act once, when their switch closes. A switch
//!    that stays closed does nothing more, and light alone does nothing.

/// The rifle as fitted to the accessory socket.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct Rifle {
    /// Plugged into the accessory socket.
    #[id(1)]
    pub connected: bool,
    /// Light level at or above which a shot fires the crowbar.
    #[id(2)]
    pub threshold: u16,
    /// The trigger is pulled.
    #[id(3)]
    pub trigger: bool,
    /// The pump is back, which closes the reset switch.
    #[id(4)]
    pub pump: bool,
    /// Light at the barrel, as the front end last gave it.
    #[id(5)]
    pub light: u16,
}

impl Rifle {
    /// Nothing in the accessory socket.
    pub const DETACHED: Self = Self {
        connected: false,
        threshold: u16::MAX,
        trigger: false,
        pump: false,
        light: 0,
    };

    /// A connected rifle with its bias at mid range (provisional, U-4248).
    pub const CONNECTED: Self = Self {
        connected: true,
        threshold: u16::MAX / 2,
        ..Self::DETACHED
    };

    /// Whether a trigger pull in front of `light` fires the crowbar.
    /// `powered` is the card's link of the rifle supply.
    #[must_use]
    pub const fn fires(self, powered: bool, light: u16) -> bool {
        self.connected && powered && light >= self.threshold
    }
}
