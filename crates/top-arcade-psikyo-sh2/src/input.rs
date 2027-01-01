// SPDX-License-Identifier: MPL-2.0
//! Contacts at the input port of a PS3-V1 board.
//!
//! # Port map
//! ```text
//! I+0  31-24 player 1   23-16 player 2   15-8 open   7-0 cabinet
//! I+4  28 EEPROM data out   24 region pad   others read 0
//! ```
//! Each player byte holds, from the high bit down, up, down, right, left,
//! buttons 1, 2 and 3, and start. Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. A closed contact pulls its line low. Lines without a contact read 1.
//! 2. The port has no latch. A beat reads the contacts at its own time.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §7.

use top_state::pod_struct;

/// Closed contacts, one bit each.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Contacts {
    pub players: [u8; 2],
    pub cabinet: u8,
}

pod_struct!(Contacts {
    1 => players: [u8; 2],
    2 => cabinet: u8,
});

impl Contacts {
    /// Every contact open.
    pub const NONE: Self = Self {
        players: [0; 2],
        cabinet: 0,
    };

    pub const UP: u8 = 0x80;
    pub const DOWN: u8 = 0x40;
    pub const RIGHT: u8 = 0x20;
    pub const LEFT: u8 = 0x10;
    pub const BUTTON_1: u8 = 0x08;
    pub const BUTTON_2: u8 = 0x04;
    pub const BUTTON_3: u8 = 0x02;
    pub const START: u8 = 0x01;

    pub const COIN_1: u8 = 0x01;
    pub const COIN_2: u8 = 0x02;
    pub const SERVICE: u8 = 0x10;
    pub const TEST: u8 = 0x20;

    pub(crate) const fn port(self) -> u32 {
        !u32::from_be_bytes([self.players[0], self.players[1], 0, self.cabinet])
    }
}

/// State of the region pad.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Japan,
    World,
}

impl Region {
    pub(crate) const fn port(self) -> u32 {
        match self {
            Self::Japan => 0,
            Self::World => 1 << 24,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_contacts_read_low_on_their_own_lines() {
        assert_eq!(Contacts::NONE.port(), u32::MAX);
        let held = Contacts {
            players: [Contacts::UP | Contacts::START, Contacts::BUTTON_1],
            cabinet: Contacts::COIN_1 | Contacts::TEST,
        };
        assert_eq!(held.port(), 0x7ef7_ffde);
    }
}
