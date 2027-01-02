// SPDX-License-Identifier: MPL-2.0
//! Contacts at the input ports.
//!
//! # Port map
//! ```text
//! I+0  31-24 player 1   23-16 player 2   7-0 cabinet
//!      15, 14 and 11, 10  third and fourth button of Daraku, players 1 and 2
//!      31-26 and 23-20    row and column lines of the G-Taste adapter
//! I+4  28 EEPROM data out   25, 24 region pads   others read 0
//! ```
//! I is 05800000 on PS3-V1 and PS4, and 03000000 on PS5 and PS5V2.
//! Each player byte holds, from the high bit down, up, down, right, left,
//! buttons 1, 2 and 3, and start. Single-source \[1].
//!
//! PS4 has contacts in both longs and the pads elsewhere, see `map`:
//! ```text
//! I+0  31-24 player 1   23-16 player 2   7-0 cabinet
//! I+4  31-24 player 3   23-16 player 4
//! ```
//! - Hot Debut: bits 0 to 3 of a player byte are the answers 1 to 4, bit 7
//!   is start.
//! - Lode Runner: bit 0 up, 1 down, 2 left, 3 right, 4 to 6 the buttons 1 to
//!   3, 7 start.
//! - Mahjong games: the top byte of each long is a panel, see `panel`, and the
//!   low byte of both is the cabinet.
//!
//! The cabinet byte of PS4 has the coins of both screens at bits 0 to 3, the
//! service switch of each at 4 and 7 and the test switch at 5. Bit 6 is a
//! debug input that no cabinet connects. A Mahjong cabinet has one coin line
//! for each screen, at bits 0 and 2. Single-source \[1].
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
//!    what the board sees of them.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §7.

use crate::{Harness, panel};
use top_state::pod_struct;

/// Closed contacts. The low half has each at the bit of its line in the long
/// at I+0, the high half those of I+4. The keys of a panel are at
/// `Contacts::panel` instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Contacts {
    pub closed: u64,
}

pod_struct!(Contacts {
    1 => closed: u64,
});

impl Contacts {
    /// Every contact open.
    pub const NONE: Self = Self { closed: 0 };

    pub const COIN_1: u64 = 0x01;
    pub const COIN_2: u64 = 0x02;
    pub const COIN_3: u64 = 0x04;
    pub const COIN_4: u64 = 0x08;
    pub const SERVICE: u64 = 0x10;
    pub const TEST: u64 = 0x20;
    /// Service switch of the second screen.
    pub const SERVICE_2: u64 = 0x80;

    /// Lines of a contact of the player bytes, for players 1 and 2.
    const fn players(bit: u64) -> [u64; 2] {
        [bit << 24, bit << 16]
    }

    /// The same for the four players of PS4.
    const fn four_players(bit: u64) -> [u64; 4] {
        [bit << 24, bit << 16, bit << 56, bit << 48]
    }

    pub const UP: [u64; 2] = Self::players(0x80);
    pub const DOWN: [u64; 2] = Self::players(0x40);
    pub const RIGHT: [u64; 2] = Self::players(0x20);
    pub const LEFT: [u64; 2] = Self::players(0x10);
    pub const BUTTON_1: [u64; 2] = Self::players(0x08);
    pub const BUTTON_2: [u64; 2] = Self::players(0x04);
    pub const BUTTON_3: [u64; 2] = Self::players(0x02);
    pub const START: [u64; 2] = Self::players(0x01);

    pub const DARAKU_BUTTON_3: [u64; 2] = [0x8000, 0x0800];
    pub const DARAKU_BUTTON_4: [u64; 2] = [0x4000, 0x0400];

    /// The four answers of Hot Debut.
    pub const ANSWERS: [[u64; 4]; 4] = [
        Self::four_players(0x01),
        Self::four_players(0x02),
        Self::four_players(0x04),
        Self::four_players(0x08),
    ];
    /// Start of the four players of PS4.
    pub const START_PS4: [u64; 4] = Self::four_players(0x80);

    /// Contacts of the held keys of a Mahjong panel. Those of the second
    /// panel are 32 bits higher.
    #[must_use]
    pub const fn panel(keys: u32) -> u64 {
        ((keys & panel::KEYS) as u64) << 8
    }

    /// Contacts that a harness connects.
    pub(crate) const fn wired(harness: Harness) -> u64 {
        const CABINET: u64 =
            Contacts::COIN_1 | Contacts::COIN_2 | Contacts::SERVICE | Contacts::TEST;
        const JOYSTICK: u64 = 0xffff_0000 | CABINET;
        const PAIRED: u64 = CABINET | Contacts::COIN_3 | Contacts::COIN_4 | Contacts::SERVICE_2;
        match harness {
            Harness::Joystick | Harness::FourWay => JOYSTICK,
            Harness::FourButton => {
                JOYSTICK & !(Self::BUTTON_3[0] | Self::BUTTON_3[1])
                    | Self::DARAKU_BUTTON_3[0]
                    | Self::DARAKU_BUTTON_3[1]
                    | Self::DARAKU_BUTTON_4[0]
                    | Self::DARAKU_BUTTON_4[1]
            }
            Harness::MahjongEncoder => CABINET | Self::panel(panel::KEYS),
            Harness::MahjongMatrix => {
                let panels = Self::panel(panel::KEYS);
                PAIRED & !(Self::COIN_2 | Self::COIN_4) | panels | panels << 32
            }
            Harness::Quiz => 0x8f8f_0000_8f8f_0000 | PAIRED,
            Harness::FourPlayer => 0xffff_0000_ffff_0000 | PAIRED,
        }
    }

    /// What closes at the port when a cabinet with this harness asks for
    /// these contacts and `before` is closed.
    pub(crate) fn through(self, harness: Harness, before: Self) -> Self {
        let mut closed = self.closed & Self::wired(harness);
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

    /// The longs at I+0 and I+4 while the board drives the panel columns in
    /// `select`. Only PS4 has the second one and the columns.
    pub(crate) fn port(self, harness: Harness, select: u8) -> [u32; 2] {
        let halves = [self.closed & 0xffff_ffff, self.closed >> 32];
        let [first, second] = halves.map(|half| u32::try_from(half).unwrap_or(0));
        match harness {
            Harness::MahjongEncoder => [!(first & 0xff | panel::encoded(first >> 8)), u32::MAX],
            Harness::MahjongMatrix => [first, second].map(|keys| {
                let panel = panel::returned(keys >> 8, select);
                u32::from_be_bytes([panel, 0xff, 0xff, !first.to_le_bytes()[0]])
            }),
            _ => [!first, !second],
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
        let port = |closed| Contacts { closed }.port(Harness::FourButton, 0);
        assert_eq!(port(0), [u32::MAX; 2]);
        let closed = Contacts::UP[0]
            | Contacts::START[0]
            | Contacts::BUTTON_1[1]
            | Contacts::DARAKU_BUTTON_4[1]
            | Contacts::COIN_1
            | Contacts::TEST;
        assert_eq!(port(closed), [0x7ef7_fbde, u32::MAX]);
    }

    #[test]
    fn four_players_have_a_byte_each_in_two_longs() {
        let port = |closed| Contacts { closed }.port(Harness::Quiz, 0);
        let bytes = [(0, 24), (0, 16), (1, 24), (1, 16)];
        for (player, (long, shift)) in bytes.into_iter().enumerate() {
            for (answer, lines) in Contacts::ANSWERS.into_iter().enumerate() {
                let mut expected = [u32::MAX; 2];
                expected[long] &= !(1 << (shift + answer));
                assert_eq!(port(lines[player]), expected, "{player} {answer}");
            }
            let mut expected = [u32::MAX; 2];
            expected[long] &= !(0x80 << shift);
            assert_eq!(port(Contacts::START_PS4[player]), expected, "{player}");
        }
        let cabinet = Contacts::COIN_4 | Contacts::SERVICE_2;
        assert_eq!(port(cabinet), [0xffff_ff77, u32::MAX]);
    }

    #[test]
    fn two_panels_share_the_columns_and_the_cabinet_contacts() {
        let harness = Harness::MahjongMatrix;
        // A and Ron on the first panel, H on the second one.
        let contacts = Contacts {
            closed: Contacts::panel(1 | 1 << 18)
                | Contacts::panel(1 << 7) << 32
                | Contacts::COIN_3
                | Contacts::TEST,
        };
        assert!(contacts.valid(harness));
        for (select, first, second) in [
            (0, 0xff, 0xff),
            (1, 0xfe, 0xff),
            (4, 0xef, 0xff),
            (8, 0xff, 0xfd),
            (0xf, 0xee, 0xfd),
            (0xf0, 0xff, 0xff),
        ] {
            let long = |panel: u32| panel << 24 | 0x00ff_ffdb;
            assert_eq!(
                contacts.port(harness, select),
                [long(first), long(second)],
                "{select:x}"
            );
        }
    }

    #[test]
    fn each_harness_connects_its_own_lines() {
        const JOYSTICK: u64 = 0xffff_0033;
        for (harness, wired) in [
            (Harness::Joystick, JOYSTICK),
            (Harness::FourWay, JOYSTICK),
            // Buttons 3 move to the lower half and buttons 4 join them.
            (Harness::FourButton, 0xfdfd_cc33),
            // 19 keys from bit 8 on, and Start.
            (Harness::MahjongEncoder, 0x17ff_ff33),
            // Both panels, one coin line for each screen.
            (Harness::MahjongMatrix, 0x17ff_ff00_17ff_ffb5),
            // Four answers and Start for each player.
            (Harness::Quiz, 0x8f8f_0000_8f8f_00bf),
            (Harness::FourPlayer, 0xffff_0000_ffff_00bf),
        ] {
            assert_eq!(Contacts::wired(harness), wired);
            assert!(Contacts::NONE.valid(harness));
            for bit in 0..64 {
                let asked = Contacts { closed: 1 << bit };
                let has = wired & asked.closed != 0;
                let expected = if has { asked } else { Contacts::NONE };
                assert_eq!(asked.through(harness, asked), expected, "{harness:?} {bit}");
                assert_eq!(asked.valid(harness), has, "{harness:?} {bit}");
            }
        }
        let all = Contacts { closed: u64::MAX };
        assert_eq!(
            all.through(Harness::Joystick, Contacts::NONE).closed,
            JOYSTICK
        );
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
