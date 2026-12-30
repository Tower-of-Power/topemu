// SPDX-License-Identifier: MPL-2.0
//! Active-high cabinet events to active-low JAMMA and auxiliary pins.
//! Button numbering follows the proposed Arcade mapping (references 1, 2, 7).
use top_state::Pod;

pub const UP: u16 = 1;
pub const DOWN: u16 = 2;
pub const LEFT: u16 = 4;
pub const RIGHT: u16 = 8;
pub const HIGH_KICK: u16 = 0x10;
pub const HIGH_PUNCH: u16 = 0x20;
pub const BLOCK: u16 = 0x40;
pub const LOW_KICK: u16 = 0x80;
pub const LOW_PUNCH: u16 = 0x100;
pub const RUN: u16 = 0x200;
pub const START: u16 = 0x400;

pub const COIN1: u16 = 1;
pub const COIN2: u16 = 2;
pub const SLAM: u16 = 8;
pub const TEST: u16 = 0x10;
pub const SERVICE: u16 = 0x40;
pub const COIN3: u16 = 0x80;
pub const COIN4: u16 = 0x100;
pub const VOLUME_DOWN: u16 = 0x800;
pub const VOLUME_UP: u16 = 0x1000;
pub const DOOR: u16 = 0x2000;
pub const BILL: u16 = 0x8000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Cabinet {
    #[id(1)]
    pub players: [u16; 2],
    #[id(2)]
    pub system: u16,
    /// Switch closures in physical bank order. SW2 is the low byte.
    #[id(3)]
    pub dips: [u8; 2],
}

impl Cabinet {
    pub(crate) fn pins(self) -> [u16; 4] {
        let mut system = self.system & 0xb9db;
        let mut panel = 0;
        let mut extra = 0;
        for (number, buttons) in self.players.into_iter().enumerate() {
            if buttons & START != 0 {
                system |= [0x4, 0x20][number];
            }
            let main = (buttons & 0xf)
                | ((buttons & (HIGH_PUNCH | BLOCK)) >> 1)
                | ((buttons & HIGH_KICK) << 2);
            let harness =
                ((buttons & LOW_PUNCH) >> 8) | ((buttons & LOW_KICK) >> 6) | ((buttons & RUN) >> 7);
            panel |= main << (8 * number);
            extra |= harness << (4 * number);
        }
        [!u16::from_be_bytes(self.dips), !system, !panel, !extra]
    }
}
