// SPDX-License-Identifier: MPL-2.0
//! Lisa: collision detection.
//!
//! ```text
//! $098 CLXCON    15-12 ENSP7, 5, 3, 1  11-6 ENBP6-1  5-0 MVBP6-1
//! $10E CLXCON2   7-6 ENBP8-7  1-0 MVBP8-7
//! $00E CLXDAT    14 sprites 45 and 67  13 23 and 67  12 23 and 45
//!                11 01 and 67  10 01 and 45  9 01 and 23
//!                8-5 even planes and sprites 67, 45, 23, 01
//!                4-1 odd planes and sprites 67, 45, 23, 01
//!                0 even planes and odd planes
//! ```
//!
//! (Official \[1]\[2].)
//!
//! # Behaviour and quirks
//!
//! 1. A pair of sprites takes part where its even sprite is not transparent,
//!    or its odd one when `ENSP` is set. Sprites collide also where a playfield
//!    or another sprite hides them. (Official \[1].)
//! 2. The odd or the even planes take part where every enabled plane of them
//!    has its match value. With none enabled they take part everywhere.
//!    (Official \[1].)
//! 3. With one playfield, the odd planes collide with a sprite only where the
//!    even planes match too. The manual does not have this rule. (Consensus
//!    \[9]\[10]\[11], for the original chipset and this one.)
//! 4. A write to `CLXCON` clears `CLXCON2`. (Official \[2].)
//! 5. A read of `CLXDAT` clears it. Bit 15 reads as one. (Official \[1] for the
//!    first; consensus \[9]\[10]\[11] for the second, and \[1] says "not used".)
//! 6. In the border the planes count as zero for the sprites that are shown
//!    there, and do not collide with each other. (\[9]. \[10] has neither, and
//!    \[11] has both: `U-4994`.)
//! 7. Sprites that the window hides do not collide. (Consensus \[9]\[11];
//!    \[10] lets them collide with each other, `U-4994`.)
//!
//! # Known unknowns
//!
//! - `U-4994`: quirk 6.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

/// The odd planes (1, 3, 5, 7) of a pixel.
const ODD: u8 = 0x55;
/// The even planes (2, 4, 6, 8).
const EVEN: u8 = 0xAA;

/// The collision registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Collision {
    /// `CLXCON`.
    pub control: u16,
    /// `CLXCON2`.
    pub control2: u16,
    /// `CLXDAT`, 15 bits.
    pub data: u16,
}

pod_struct!(Collision {
    1 => control: u16,
    2 => control2: u16,
    3 => data: u16,
});

impl Collision {
    /// The state after reset.
    pub const RESET: Self = Self {
        control: 0,
        control2: 0,
        data: 0,
    };
}

impl Default for Collision {
    fn default() -> Self {
        Self::RESET
    }
}

impl Collision {
    /// A write to `CLXCON` (quirk 4).
    pub fn write_control(&mut self, value: u16) {
        self.control = value;
        self.control2 = 0;
    }

    /// A write to `CLXCON2`.
    pub fn write_control2(&mut self, value: u16) {
        self.control2 = value;
    }

    /// A read of `CLXDAT` (quirk 5).
    pub fn read(&mut self) -> u16 {
        core::mem::take(&mut self.data) | 0x8000
    }

    /// The enabled planes and their match values, plane 1 in bit 0.
    fn planes(self) -> [u8; 2] {
        let [_, enable] = (self.control >> 6).to_be_bytes();
        let [_, value] = self.control.to_be_bytes();
        let [_, upper] = self.control2.to_be_bytes();
        [
            (upper & 0xC0) | (enable & 0x3F),
            (upper << 6) | (value & 0x3F),
        ]
    }

    /// Records the collisions of one pixel. `pixel` has the bits of the planes,
    /// or `None` in the border. `sprites` has two bits for each sprite, zero
    /// where they are hidden. `dual` is `DPF`.
    pub fn step(&mut self, pixel: Option<u8>, sprites: u16, dual: bool) {
        let [enable, value] = self.planes();
        let wrong = (pixel.unwrap_or(0) ^ value) & enable;
        let even = wrong & EVEN == 0;
        let odd = wrong & ODD == 0;
        if pixel.is_some() && even && odd {
            self.data |= 1;
        }
        if sprites == 0 {
            return;
        }
        let present = |pair: u16| {
            let bits = sprites >> (4 * pair);
            bits & 3 != 0 || (bits & 0x0C != 0 && self.control & (0x1000 << pair) != 0)
        };
        let present = [present(0), present(1), present(2), present(3)];
        let mut found = 0;
        let mut bit = 9;
        for (first, &here) in present.iter().enumerate() {
            if here && odd && (dual || even) {
                found |= 1 << (1 + first);
            }
            if here && even {
                found |= 1 << (5 + first);
            }
            for &there in &present[first + 1..] {
                if here && there {
                    found |= 1 << bit;
                }
                bit += 1;
            }
        }
        self.data |= found;
    }
}
