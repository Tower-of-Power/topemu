// SPDX-License-Identifier: MPL-2.0
//! Contacts at the input port of the boards with one screen.
//!
//! # Port map
//! ```text
//! I+0  31-24 player 1   23-16 player 2   7-0 cabinet
//!      15, 14 and 11, 10  third and fourth button of Daraku, players 1 and 2
//!      31-26 and 23-20    row and column lines of the G-Taste adapter
//! I+4  28 EEPROM data out   25, 24 region pads   others read 0
//! ```
//! I is 05800000 on PS3-V1 and 03000000 on PS5 and PS5V2.
//! Each player byte holds, from the high bit down, up, down, right, left,
//! buttons 1, 2 and 3, and start. Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. A closed contact pulls its line low. Lines without a contact read 1.
//! 2. The port has no latch. A beat reads the contacts at its own time.
//! 3. Which lines have a wire depends on the harness of the cabinet. A
//!    contact at another line stays open. Single-source \[1].
//! 4. The gate of a four-way stick lets it close one contact at a time. When
//!    more are asked for, the one that is closed already stays closed. From
//!    the centre the order is left, right, down, up. That order is a choice
//!    of this model, since a real stick cannot get there (U-6533).
//! 5. The program gives the region pads their meaning. The games of PS3-V1
//!    read one, those of PS5 and the Psikyo ones of PS5V2 two. All pads
//!    closed is Japan. The TGM2 revisions and G-Taste ignore them.
//! 6. The keys of a Mahjong panel have no lines of their own. `panel` says
//!    what the adapter does with them.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §7.

use crate::{Harness, panel};
use top_state::pod_struct;

/// Closed contacts, each at the bit of its line in the long at I+0. The keys
/// of a panel are at `Contacts::panel` instead.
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

    /// Contacts of the held keys of a Mahjong panel.
    #[must_use]
    pub const fn panel(keys: u32) -> u32 {
        (keys & panel::KEYS) << 8
    }

    /// Contacts that a harness connects. `None` for one without a model.
    pub(crate) const fn wired(harness: Harness) -> Option<u32> {
        const CABINET: u32 =
            Contacts::COIN_1 | Contacts::COIN_2 | Contacts::SERVICE | Contacts::TEST;
        const JOYSTICK: u32 = 0xffff_0000 | CABINET;
        match harness {
            Harness::Joystick | Harness::FourWay => Some(JOYSTICK),
            Harness::FourButton => Some(
                JOYSTICK & !(Self::BUTTON_3[0] | Self::BUTTON_3[1])
                    | Self::DARAKU_BUTTON_3[0]
                    | Self::DARAKU_BUTTON_3[1]
                    | Self::DARAKU_BUTTON_4[0]
                    | Self::DARAKU_BUTTON_4[1],
            ),
            Harness::MahjongEncoder => Some(CABINET | Self::panel(panel::KEYS)),
            Harness::MahjongMatrix | Harness::Quiz | Harness::FourPlayer => None,
        }
    }

    /// What closes at the port when a cabinet with this harness asks for
    /// these contacts and `before` is closed.
    pub(crate) fn through(self, harness: Harness, before: Self) -> Self {
        let mut closed = self.closed & Self::wired(harness).unwrap_or(0);
        if harness == Harness::FourWay {
            for stick in [0xf000_0000, 0x00f0_0000] {
                let asked = closed & stick;
                let kept = asked & before.closed;
                let pick = if kept == 0 { asked } else { kept };
                closed = closed & !stick | pick & pick.wrapping_neg();
            }
        }
        Self { closed }
    }

    /// Whether a cabinet with this harness can close exactly these.
    pub(crate) fn valid(self, harness: Harness) -> bool {
        self.through(harness, self) == self
    }

    pub(crate) fn port(self, harness: Harness) -> u32 {
        !match harness {
            Harness::MahjongEncoder => self.closed & 0xff | panel::encoded(self.closed >> 8),
            _ => self.closed,
        }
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
        let port = |closed| Contacts { closed }.port(Harness::FourButton);
        assert_eq!(port(0), u32::MAX);
        let closed = Contacts::UP[0]
            | Contacts::START[0]
            | Contacts::BUTTON_1[1]
            | Contacts::DARAKU_BUTTON_4[1]
            | Contacts::COIN_1
            | Contacts::TEST;
        assert_eq!(port(closed), 0x7ef7_fbde);
    }

    #[test]
    fn each_harness_connects_its_own_lines() {
        const JOYSTICK: u32 = 0xffff_0033;
        for (harness, wired) in [
            (Harness::Joystick, JOYSTICK),
            (Harness::FourWay, JOYSTICK),
            // Buttons 3 move to the lower half and buttons 4 join them.
            (Harness::FourButton, 0xfdfd_cc33),
            // 19 keys from bit 8 on, and Start.
            (Harness::MahjongEncoder, 0x17ff_ff33),
        ] {
            assert_eq!(Contacts::wired(harness), Some(wired));
            assert!(Contacts::NONE.valid(harness));
            for bit in 0..32 {
                let asked = Contacts { closed: 1 << bit };
                let has = wired & asked.closed != 0;
                let expected = if has { asked } else { Contacts::NONE };
                assert_eq!(asked.through(harness, asked), expected, "{harness:?} {bit}");
                assert_eq!(asked.valid(harness), has, "{harness:?} {bit}");
            }
        }
        let all = Contacts { closed: u32::MAX };
        assert_eq!(
            all.through(Harness::Joystick, Contacts::NONE).closed,
            JOYSTICK
        );
        assert_eq!(Contacts::wired(Harness::MahjongMatrix), None);
    }

    #[test]
    fn a_four_way_stick_closes_one_contact_and_keeps_it() {
        let [up, down, left, right] = [
            Contacts::UP[0],
            Contacts::DOWN[0],
            Contacts::LEFT[0],
            Contacts::RIGHT[0],
        ];
        let rest = Contacts::BUTTON_1[0] | Contacts::UP[1] | Contacts::COIN_1;
        for (before, asked, closed) in [
            (0, up, up),
            (0, left | right | down | up, left),
            (0, right | down | up, right),
            (0, down | up, down),
            (right, right | down, right),
            (up, up | down | left, up),
            // A release hands over to the other one.
            (right, down, down),
            (right, left | down, left),
            (right, 0, 0),
        ] {
            let after = Contacts {
                closed: asked | rest,
            }
            .through(Harness::FourWay, Contacts { closed: before });
            assert_eq!(after.closed, closed | rest, "{before:08x} {asked:08x}");
            // The same request again changes nothing.
            let asked = Contacts {
                closed: asked | rest,
            };
            assert_eq!(asked.through(Harness::FourWay, after), after);
        }
        // Each stick has its own gate.
        let asked = Contacts {
            closed: right | down | Contacts::DOWN[1] | Contacts::UP[1],
        };
        let before = Contacts {
            closed: down | Contacts::UP[1],
        };
        assert_eq!(asked.through(Harness::FourWay, before), before);
        assert!(!asked.valid(Harness::FourWay) && asked.valid(Harness::Joystick));
        assert!(before.valid(Harness::FourWay));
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
