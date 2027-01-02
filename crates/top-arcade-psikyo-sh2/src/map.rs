// SPDX-License-Identifier: MPL-2.0
//! Addresses of the devices. They differ between the boards, and the decoder
//! of a board answers at its own ones only.
//!
//! # Memory map
//! ```text
//! PS3-V1     PS5, PS5V2 PS4        length
//! 00000000   00000000   00000000   100000  program ROM
//! 02000000   05000000   02000000   100000, 80000 on PS5, 200000 on PS4
//!                                          auxiliary ROM, the program image
//!                                          from 100000 on
//! 03000000   04000000   -          080000  PS6406B, see `video`
//! -          -          03000000   008000  PS6807, see `paired`
//! 0305FFDC   0405FFDC   03003FE4        4  interrupt control, inside the
//!                                          video chip
//! 03060000   04060000   03006000   020000, 2000 on PS4
//!                                          graphics window, inside the same
//! 04060000   -          -          020000  graphics window again
//! 05000000   03100000   05000000        8  YMF278B
//! 05800000   03000000   05800000        4, 8 on PS4
//!                                          contacts, see `input`
//! 05800004   03000004   03003FE0        4  region pads and EEPROM
//! -          -          05800008        4  sample banks and panel columns
//! 06000000   06000000   06000000   100000  work RAM
//! ```
//! Adding 20000000 reaches the same addresses past the cache.
//! Single-source \[1].
//!
//! # Pads and EEPROM
//! Read: 28 EEPROM data out, 25 and 24 region pads. Written: 31 select, 30
//! clock, 29 data in. All of them are one byte lane lower on PS4. Other bits
//! read 0. Single-source \[1].
//!
//! # Banks of PS4
//! ```text
//! 31-28, 27-24, 23-20, 19-16  page of sample window 3, 2, 1, 0, see `sound`
//! 15-8                        columns of the Mahjong panels, see `panel`
//! ```
//! Write only. Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. The bus controller of the CPU takes the area of an access from its
//!    address, so the devices of PS5 sit in other areas than those of PS3.
//! 2. Reads of the interrupt control feed a supervisor on PS3-V1. On the
//!    other boards they do nothing (model, U-6503).
//! 3. No known game of PS5V2 fits an auxiliary ROM. Its range reads 0 then.
//!    The same holds for Lode Runner and Hot Debut on PS4.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§2, 5, 7.

use crate::BoardKind;

/// Who answers at an address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Target {
    Program,
    Work,
    Auxiliary,
    Video,
    Window,
    Interrupts,
    Sound,
    Contacts,
    Pads,
    Banks,
    Nothing,
}

/// Decoder of one board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Map {
    auxiliary: u32,
    pub auxiliary_len: u32,
    video: u32,
    video_len: u32,
    /// Offsets of two parts of the video chip.
    window: u32,
    control: u32,
    sound: u32,
    contacts: u32,
    contacts_len: u32,
    pads: u32,
    /// Byte lane of the pads and of the EEPROM pins.
    pub pads_lane: u32,
    /// Address, length and owner of what no other board has there.
    own: (u32, u32, Target),
    /// Reads of the interrupt control feed the supervisor.
    pub feeds: bool,
}

const MIB: u32 = 0x10_0000;
const WORK: u32 = 0x0600_0000;

const PS3: Map = Map {
    auxiliary: 0x0200_0000,
    auxiliary_len: MIB,
    video: 0x0300_0000,
    video_len: 0x8_0000,
    window: 0x6_0000,
    control: 0x5_ffdc,
    sound: 0x0500_0000,
    contacts: 0x0580_0000,
    contacts_len: 4,
    pads: 0x0580_0004,
    pads_lane: 0,
    own: (0x0406_0000, 0x2_0000, Target::Window),
    feeds: true,
};

const PS5: Map = Map {
    auxiliary: 0x0500_0000,
    auxiliary_len: MIB / 2,
    video: 0x0400_0000,
    sound: 0x0310_0000,
    contacts: 0x0300_0000,
    pads: 0x0300_0004,
    own: (0, 0, Target::Nothing),
    feeds: false,
    ..PS3
};

const PS4: Map = Map {
    auxiliary: 0x0200_0000,
    auxiliary_len: 2 * MIB,
    video: 0x0300_0000,
    video_len: 0x8000,
    window: 0x6000,
    control: 0x3fe4,
    sound: 0x0500_0000,
    contacts: 0x0580_0000,
    contacts_len: 8,
    pads: 0x0300_3fe0,
    pads_lane: 1,
    own: (0x0580_0008, 4, Target::Banks),
    feeds: false,
};

/// Bits that select a device. The top ones select the cache space.
pub(crate) const fn physical(address: u32) -> u32 {
    address & 0x07ff_ffff
}

const fn within(address: u32, base: u32, length: u32) -> bool {
    address.wrapping_sub(base) < length
}

impl Map {
    pub(crate) const fn of(board: BoardKind) -> Self {
        match board {
            BoardKind::Ps3V1 => PS3,
            BoardKind::Ps5 | BoardKind::Ps5V2 => PS5,
            BoardKind::Ps4 => PS4,
        }
    }

    /// The device at a physical address.
    pub(crate) const fn decode(&self, address: u32) -> Target {
        let (own, own_len, owner) = self.own;
        if address < MIB {
            Target::Program
        } else if within(address, WORK, MIB) {
            Target::Work
        } else if within(address, self.video, self.video_len) {
            let offset = address - self.video;
            if offset >= self.window {
                Target::Window
            } else if within(offset, self.control, 4) {
                Target::Interrupts
            } else if within(address, self.pads, 4) {
                Target::Pads
            } else {
                Target::Video
            }
        } else if within(address, self.auxiliary, self.auxiliary_len) {
            Target::Auxiliary
        } else if within(address, self.sound, 8) {
            Target::Sound
        } else if within(address, self.contacts, self.contacts_len) {
            Target::Contacts
        } else if within(address, self.pads, 4) {
            Target::Pads
        } else if within(address, own, own_len) {
            owner
        } else {
            Target::Nothing
        }
    }

    /// Whether an access can move an interrupt pin.
    pub(crate) const fn watched(&self, address: u32) -> bool {
        matches!(self.decode(address), Target::Interrupts | Target::Sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Target::{
        Auxiliary, Banks, Contacts, Interrupts, Nothing, Pads, Program, Sound, Video, Window, Work,
    };

    /// Each place where the answer changes, in rising order.
    type Edges = [(u32, Target)];

    const PS3_EDGES: &Edges = &[
        (0x0000_0000, Program),
        (0x0010_0000, Nothing),
        (0x0200_0000, Auxiliary),
        (0x0210_0000, Nothing),
        (0x0300_0000, Video),
        (0x0305_ffdc, Interrupts),
        (0x0305_ffe0, Video),
        (0x0306_0000, Window),
        (0x0308_0000, Nothing),
        (0x0406_0000, Window),
        (0x0408_0000, Nothing),
        (0x0500_0000, Sound),
        (0x0500_0008, Nothing),
        (0x0580_0000, Contacts),
        (0x0580_0004, Pads),
        (0x0580_0008, Nothing),
        (0x0600_0000, Work),
        (0x0610_0000, Nothing),
    ];

    const PS5_EDGES: &Edges = &[
        (0x0000_0000, Program),
        (0x0010_0000, Nothing),
        (0x0300_0000, Contacts),
        (0x0300_0004, Pads),
        (0x0300_0008, Nothing),
        (0x0310_0000, Sound),
        (0x0310_0008, Nothing),
        (0x0400_0000, Video),
        (0x0405_ffdc, Interrupts),
        (0x0405_ffe0, Video),
        (0x0406_0000, Window),
        (0x0408_0000, Nothing),
        (0x0500_0000, Auxiliary),
        (0x0508_0000, Nothing),
        (0x0600_0000, Work),
        (0x0610_0000, Nothing),
    ];

    const PS4_EDGES: &Edges = &[
        (0x0000_0000, Program),
        (0x0010_0000, Nothing),
        (0x0200_0000, Auxiliary),
        (0x0220_0000, Nothing),
        (0x0300_0000, Video),
        (0x0300_3fe0, Pads),
        (0x0300_3fe4, Interrupts),
        (0x0300_3fe8, Video),
        (0x0300_6000, Window),
        (0x0300_8000, Nothing),
        (0x0500_0000, Sound),
        (0x0500_0008, Nothing),
        (0x0580_0000, Contacts),
        (0x0580_0008, Banks),
        (0x0580_000c, Nothing),
        (0x0600_0000, Work),
        (0x0610_0000, Nothing),
    ];

    #[test]
    fn each_board_answers_at_its_own_addresses() {
        for (board, edges) in [
            (BoardKind::Ps3V1, PS3_EDGES),
            (BoardKind::Ps5, PS5_EDGES),
            (BoardKind::Ps5V2, PS5_EDGES),
            (BoardKind::Ps4, PS4_EDGES),
        ] {
            let map = Map::of(board);
            let ends = edges.iter().skip(1).map(|edge| edge.0);
            for (&(first, target), end) in edges.iter().zip(ends.chain([0x0800_0000])) {
                for address in [first, first + (end - first) / 2, end - 1] {
                    assert_eq!(map.decode(address), target, "{board:?} {address:08x}");
                }
            }
        }
    }
}
