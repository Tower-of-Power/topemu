// SPDX-License-Identifier: MPL-2.0
//! Contacts at the input port of a PS3-V1 or PS5 board.
//!
//! # Port map
//! ```text
//! I+0  31-24 player 1   23-16 player 2   7-0 cabinet
//!      15, 14 and 11, 10  third and fourth button of Daraku, players 1 and 2
//! I+4  28 EEPROM data out   25, 24 region pads   others read 0
//! ```
//! I is 05800000 on PS3-V1 and 03000000 on PS5.
//! Each player byte holds, from the high bit down, up, down, right, left,
//! buttons 1, 2 and 3, and start. Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. A closed contact pulls its line low. Lines without a contact read 1.
//! 2. The port has no latch. A beat reads the contacts at its own time.
//! 3. Which lines have a wire depends on the harness of the cabinet. The
//!    machine driver knows it, this port does not.
//! 4. The program gives the region pads their meaning. The games of PS3-V1
//!    read one, those of PS5 two. All pads closed is Japan.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §7.

use top_state::pod_struct;

/// Closed contacts, each at the bit of its line in the long at I+0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Contacts {
    pub closed: u32,
}

pod_struct!(Contacts {
    1 => closed: u32,
});

impl Contacts {
    /// Every contact open.
    pub const NONE: Self = Self { closed: 0 };

    pub const COIN_1: u32 = 0x01;
    pub const COIN_2: u32 = 0x02;
    pub const SERVICE: u32 = 0x10;
    pub const TEST: u32 = 0x20;

    /// Lines of a contact of the player bytes, for players 1 and 2.
    const fn players(bit: u32) -> [u32; 2] {
        [bit << 24, bit << 16]
    }

    pub const UP: [u32; 2] = Self::players(0x80);
    pub const DOWN: [u32; 2] = Self::players(0x40);
    pub const RIGHT: [u32; 2] = Self::players(0x20);
    pub const LEFT: [u32; 2] = Self::players(0x10);
    pub const BUTTON_1: [u32; 2] = Self::players(0x08);
    pub const BUTTON_2: [u32; 2] = Self::players(0x04);
    pub const BUTTON_3: [u32; 2] = Self::players(0x02);
    pub const START: [u32; 2] = Self::players(0x01);

    pub const DARAKU_BUTTON_3: [u32; 2] = [0x8000, 0x0800];
    pub const DARAKU_BUTTON_4: [u32; 2] = [0x4000, 0x0400];

    /// Every line that some cabinet of these boards wires: the two player
    /// bytes, the four Daraku buttons and the cabinet lines.
    const WIRED: u32 = 0xffff_0000
        | Self::DARAKU_BUTTON_3[0]
        | Self::DARAKU_BUTTON_3[1]
        | Self::DARAKU_BUTTON_4[0]
        | Self::DARAKU_BUTTON_4[1]
        | Self::COIN_1
        | Self::COIN_2
        | Self::SERVICE
        | Self::TEST;

    /// Whether every closed contact is at a line with a wire.
    pub(crate) const fn valid(self) -> bool {
        self.closed & !Self::WIRED == 0
    }

    pub(crate) const fn port(self) -> u32 {
        !self.closed
    }
}

/// State of the two region pads. An open one reads 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region(u8);

impl Region {
    pub const JAPAN: Self = Self(0);

    /// Bits 1 and 0 are the lines 25 and 24. `None` for any other bit.
    #[must_use]
    pub const fn from_pads(pads: u8) -> Option<Self> {
        if pads < 4 { Some(Self(pads)) } else { None }
    }

    pub(crate) const fn port(self) -> u32 {
        (self.0 as u32) << 24
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_contacts_read_low_on_their_own_lines() {
        assert_eq!(Contacts::NONE.port(), u32::MAX);
        let closed = Contacts::UP[0]
            | Contacts::START[0]
            | Contacts::BUTTON_1[1]
            | Contacts::DARAKU_BUTTON_4[1]
            | Contacts::COIN_1
            | Contacts::TEST;
        assert_eq!(Contacts { closed }.port(), 0x7ef7_fbde);
    }

    #[test]
    fn only_wired_lines_have_contacts() {
        let wired = (0..32).filter(|bit| Contacts { closed: 1 << bit }.valid());
        let expected = [0, 1, 4, 5, 10, 11, 14, 15].into_iter().chain(16..32);
        assert!(wired.eq(expected));
        assert!(Contacts::NONE.valid());
    }

    #[test]
    fn the_region_has_two_pads() {
        let port = |pads| Region::from_pads(pads).map(Region::port);
        assert_eq!(
            [0, 1, 2, 3, 4].map(port),
            [
                Some(0),
                Some(0x0100_0000),
                Some(0x0200_0000),
                Some(0x0300_0000),
                None
            ]
        );
        assert_eq!(Region::from_pads(0), Some(Region::JAPAN));
    }
}
