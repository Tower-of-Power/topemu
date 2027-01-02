// SPDX-License-Identifier: MPL-2.0
//! Addresses of the devices. They differ between the boards, and the decoder
//! of a board answers at its own ones only.
//!
//! # Memory map
//! ```text
//! PS3-V1     PS5, PS5V2 length
//! 00000000   00000000   100000  program ROM
//! 02000000   05000000   100000, 80000 from PS5 on  auxiliary ROM, the
//!                               program image from 100000 on
//! 03000000   04000000   080000  PS6406B, see `video`
//! 0305FFDC   0405FFDC        4  interrupt control, inside the above
//! 03060000   04060000   020000  graphics window, inside the above
//! 04060000   -          020000  graphics window again
//! 05000000   03100000        8  YMF278B
//! 05800000   03000000        4  contacts, see `input`
//! 05800004   03000004        4  region pads and EEPROM, see `input`
//! 06000000   06000000   100000  work RAM
//! ```
//! Adding 20000000 reaches the same addresses past the cache.
//! Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. The bus controller of the CPU takes the area of an access from its
//!    address, so the devices of PS5 sit in other areas than those of PS3.
//! 2. Reads of the interrupt control feed a supervisor on PS3-V1. On PS5 and
//!    PS5V2 they do nothing (model, U-6503).
//! 3. No known game of PS5V2 fits an auxiliary ROM. Its range reads 0 then.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §2, table of addresses.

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
    Nothing,
}

/// Decoder of one board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Map {
    auxiliary: u32,
    pub auxiliary_len: u32,
    video: u32,
    sound: u32,
    inputs: u32,
    /// Reads of the interrupt control feed the supervisor.
    pub feeds: bool,
}

const MIB: u32 = 0x10_0000;
const WORK: u32 = 0x0600_0000;
const VIDEO_LEN: u32 = 0x8_0000;
const WINDOW_LEN: u32 = 0x2_0000;
/// Offset of the graphics window in the video chip.
const WINDOW: u32 = VIDEO_LEN - WINDOW_LEN;
/// The window of PS5, and a second way to that of PS3-V1.
const WINDOW_AGAIN: u32 = 0x0406_0000;
const CONTROL: u32 = 0x5_ffdc;

const PS3: Map = Map {
    auxiliary: 0x0200_0000,
    auxiliary_len: MIB,
    video: 0x0300_0000,
    sound: 0x0500_0000,
    inputs: 0x0580_0000,
    feeds: true,
};

const PS5: Map = Map {
    auxiliary: 0x0500_0000,
    auxiliary_len: MIB / 2,
    video: 0x0400_0000,
    sound: 0x0310_0000,
    inputs: 0x0300_0000,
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
    /// `None` for a board that is not modelled yet.
    pub(crate) const fn of(board: BoardKind) -> Option<Self> {
        match board {
            BoardKind::Ps3V1 => Some(PS3),
            BoardKind::Ps5 | BoardKind::Ps5V2 => Some(PS5),
            BoardKind::Ps4 => None,
        }
    }

    /// The device at a physical address.
    pub(crate) const fn decode(&self, address: u32) -> Target {
        if address < MIB {
            Target::Program
        } else if within(address, WORK, MIB) {
            Target::Work
        } else if within(address, self.video, VIDEO_LEN) {
            match address - self.video {
                WINDOW.. => Target::Window,
                offset if within(offset, CONTROL, 4) => Target::Interrupts,
                _ => Target::Video,
            }
        } else if within(address, self.auxiliary, self.auxiliary_len) {
            Target::Auxiliary
        } else if within(address, self.sound, 8) {
            Target::Sound
        } else if within(address, self.inputs, 4) {
            Target::Contacts
        } else if within(address, self.inputs + 4, 4) {
            Target::Pads
        } else if within(address, WINDOW_AGAIN, WINDOW_LEN) {
            Target::Window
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
        Auxiliary, Contacts, Interrupts, Nothing, Pads, Program, Sound, Video, Window, Work,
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

    #[test]
    fn each_board_answers_at_its_own_addresses() {
        for (board, edges) in [
            (BoardKind::Ps3V1, PS3_EDGES),
            (BoardKind::Ps5, PS5_EDGES),
            (BoardKind::Ps5V2, PS5_EDGES),
        ] {
            let map = Map::of(board).unwrap();
            let ends = edges.iter().skip(1).map(|edge| edge.0);
            for (&(first, target), end) in edges.iter().zip(ends.chain([0x0800_0000])) {
                for address in [first, first + (end - first) / 2, end - 1] {
                    assert_eq!(map.decode(address), target, "{board:?} {address:08x}");
                }
            }
        }
        assert_eq!(Map::of(BoardKind::Ps4), None);
    }
}
