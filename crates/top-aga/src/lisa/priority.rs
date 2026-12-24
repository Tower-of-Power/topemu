// SPDX-License-Identifier: MPL-2.0
//! Lisa: which sprite is seen, and whether a playfield hides it.
//!
//! ```text
//! $104 BPLCON2   6 PF2PRI  5-3 PF2P  2-0 PF1P
//!
//! PF1P, PF2P     place of the playfield, front to back
//!  0             PF  SP01  SP23  SP45  SP67
//!  1             SP01  PF  SP23  SP45  SP67
//!  2             SP01  SP23  PF  SP45  SP67
//!  3             SP01  SP23  SP45  PF  SP67
//!  4 and above   SP01  SP23  SP45  SP67  PF
//! ```
//!
//! (Official \[1] for 0 to 4; consensus \[9]\[10]\[11] for the others.)
//!
//! # Behaviour and quirks
//!
//! 1. Among the sprites the lower number is in front, always. (Official \[1].)
//! 2. The attach bit of the odd sprite joins a pair: its four bits, those of
//!    the odd sprite above, select one of 16 entries, 0 is transparent. That
//!    of the even sprite does nothing. (Official \[1]\[2] for the first;
//!    consensus \[9]\[10]\[11] for the second.)
//! 3. Pixel `n` of a sprite that is not attached has entry `4 * pair + n` of
//!    its bank ([`sprite_base`]). (Official \[1]\[2].)
//! 4. A transparent playfield pixel hides nothing. This is decided by the
//!    planes before `BPLAM`. (Official \[1] for the first; consensus
//!    \[9]\[10]\[11] for the second.)
//! 5. One playfield uses `PF2P`. (Official \[1].)
//! 6. With two playfields, the place of the one that is seen counts. So a
//!    playfield 1 that is in front of a sprite, but behind playfield 2, does
//!    not hide the sprite. (\[9]\[10]. In \[11] either playfield hides it:
//!    `U-4994`.)
//!
//! # Known unknowns
//!
//! - `U-4994`: quirk 6.
//!
//! References are numbered in the crate header.

use super::color::{playfields, sprite_base};
use super::{DPF, PF2PRI};

/// The fields that place the playfields among the sprites.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Order {
    /// Two playfields (`DPF`).
    pub dual: bool,
    /// Playfield 2 is in front of playfield 1 (`PF2PRI`).
    pub second_in_front: bool,
    /// `PF1P` and `PF2P`: the number of sprite pairs in front.
    pub place: [u8; 2],
}

impl Order {
    /// Decodes the registers.
    #[must_use]
    pub fn new(bplcon0: u16, bplcon2: u16) -> Self {
        let [_, low] = bplcon2.to_be_bytes();
        Self {
            dual: bplcon0 & DPF != 0,
            second_in_front: bplcon2 & PF2PRI != 0,
            place: [low & 7, (low >> 3) & 7],
        }
    }

    /// Sprite pairs in front of `pixel`, the bits of the planes (quirks 4
    /// to 6).
    #[must_use]
    pub fn pairs_in_front(self, pixel: u8) -> u8 {
        let [first, second] = if self.dual {
            playfields(pixel).map(|number| number != 0)
        } else {
            [false, pixel != 0]
        };
        match (first, second) {
            (false, false) => 4,
            (true, true) if self.second_in_front => self.place[1],
            (true, _) => self.place[0],
            (false, true) => self.place[1],
        }
    }

    /// The table entry of the sprite seen at a place, or `None` where the
    /// planes are seen. `sprites` is the result of
    /// [`super::sprite::Sprites::step`] and `attached` its attach bits.
    #[must_use]
    pub fn sprite(self, pixel: u8, sprites: u16, attached: u8, bplcon4: u16) -> Option<u8> {
        let pair = (0..4).find(|pair| (sprites >> (4 * pair)) & 0x0F != 0)?;
        if pair >= self.pairs_in_front(pixel) {
            return None;
        }
        let [_, bits] = ((sprites >> (4 * pair)) & 0x0F).to_be_bytes();
        let (even, odd) = (2 * pair, 2 * pair + 1);
        Some(if attached & (1 << odd) != 0 {
            sprite_base(bplcon4, odd, true) | bits
        } else if bits & 3 != 0 {
            sprite_base(bplcon4, even, false) | (pair << 2) | (bits & 3)
        } else {
            sprite_base(bplcon4, odd, false) | (pair << 2) | (bits >> 2)
        })
    }
}
