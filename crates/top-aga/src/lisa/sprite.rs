// SPDX-License-Identifier: MPL-2.0
//! Lisa: the sprite registers and shifters.
//!
//! [`Sprites::step`] runs one super-high-resolution pixel and gives the bits
//! of the eight sprites in the picture there, two for each sprite, sprite 0 in
//! bits 1-0. [`super::priority`] chooses the one that is seen, and
//! [`super::window`] says whether sprites are allowed at that place.
//!
//! ```text
//! $140 + 8n SPRxPOS    6-0 H7-H1  7 H8: horizontal position
//! $142 + 8n SPRxCTL    7 attached (odd sprites)  4-3 position in 35 ns
//!                      0 H0, the others are Alice's (crate::sprites)
//! $144 + 8n SPRxDATA   low bit of each pixel, the first in the highest bit
//! $146 + 8n SPRxDATB   high bit of each pixel
//! $106 BPLCON3         7-6 SPRES
//! $1FC FMODE           15 SSCAN2  3 SPAGEM  2 SPR32
//! ```
//!
//! (Official \[1]\[2].) `H` counts low-resolution pixels. In \[2] the two bits
//! for 35 ns have other names and the same meaning.
//!
//! # Behaviour and quirks
//!
//! 1. When the horizontal counter equals the position of an armed sprite, its
//!    two data registers are copied to the shifters. `SPRxDATA` arms the
//!    sprite and `SPRxCTL` disarms it; a sprite that is being shown goes on
//!    to its last pixel. (Official \[1]\[2]; consensus \[9]\[10]\[11] for the
//!    last part.)
//! 2. An armed sprite is shown again in every line, and again in the same line
//!    when its position is moved to the right. (Official \[1].)
//! 3. The position has steps of 35 ns, whatever the length of the sprite
//!    pixel. The pixels begin at the position. (Official \[2]; consensus
//!    \[9]\[11] for the second part.)
//! 4. The first pixel is in the picture one low-resolution pixel after the
//!    match, as for the bit planes. (Consensus \[9]\[11].)
//! 5. `SPRES` gives the length of a pixel: 1 low resolution, 2 high, 3
//!    super-high. With 0 it is that of the original chipsets: high when the
//!    bit planes have super-high resolution, else low. (Official \[2].)
//! 6. `FMODE` bits 3-2 give the width: 16 pixels, 32, 32 or 64. (Official
//!    \[2].) It is the width of the data at the write; after it the shifter
//!    fills with zeros. (Consensus \[10]\[11]. \[9] cuts a sprite of 64 pixels
//!    when `FMODE` changes while it is shown, `U-4994`.)
//! 7. With `SSCAN2` the comparison ignores `H8`, for every sprite. A sprite is
//!    then shown twice in a line that is long enough. (Official \[2] for the
//!    bit; consensus \[9]\[10]\[11] for every sprite.)
//! 8. A write of one word to a wide data register is repeated, as for the bit
//!    planes. (\[9] for 32 bits with `FMODE` 1; \[10] fills with zeros:
//!    `U-4994`.)
//!
//! The delays between a register write and its effect are in the table of
//! [`super`]. The caller applies them, so arming ([`Sprites::arm`]) and the
//! data ([`Sprites::write_data`]) are separate.
//!
//! # Known unknowns
//!
//! - `U-4902`: the delays.
//! - `U-4994`: the points marked above.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

use super::shift::{self, Resolution};
use crate::sprites::SSCAN2;

/// The data register after a write of one word (quirk 8).
#[must_use]
pub fn repeated(value: u16, fmode: u16) -> u64 {
    // The sprite bits of `FMODE` have the meaning of the bit-plane bits.
    shift::repeated(value, (fmode >> 2) & 3)
}

/// The registers as the shifters see them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Control {
    /// Length of a pixel (quirk 5).
    pub resolution: Resolution,
    /// The comparison ignores `H8` (quirk 7).
    pub doubled: bool,
}

impl Control {
    /// Decodes the registers.
    #[must_use]
    pub const fn new(bplcon0: u16, bplcon3: u16, fmode: u16) -> Self {
        Self {
            resolution: match ((bplcon3 >> 6) & 3, Resolution::new(bplcon0)) {
                (0, Resolution::SuperHigh) | (2, _) => Resolution::High,
                (3, _) => Resolution::SuperHigh,
                _ => Resolution::Low,
            },
            doubled: fmode & SSCAN2 != 0,
        }
    }
}

/// The registers and shifters of the eight sprites.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sprites {
    /// `SPRxDATA`. Data narrower than 64 bits is in the high bits.
    pub data_a: [u64; 8],
    /// `SPRxDATB`.
    pub data_b: [u64; 8],
    /// The shifters of the low bits.
    pub shifter_a: [u64; 8],
    /// The shifters of the high bits.
    pub shifter_b: [u64; 8],
    /// Horizontal positions in super-high-resolution pixels, 11 bits.
    pub position: [u16; 8],
    /// Quarters of a pixel since the last shift of each sprite.
    pub phase: [u8; 8],
    /// Armed sprites, sprite 0 in bit 0.
    pub armed: u8,
    /// The attach bit of each `SPRxCTL`, sprite 0 in bit 0.
    pub attached: u8,
    /// The pixels between shifter and picture (quirk 4), the next one in the
    /// highest 16 bits.
    pub delay: u64,
}

pod_struct!(Sprites {
    1 => data_a: [u64; 8],
    2 => data_b: [u64; 8],
    3 => shifter_a: [u64; 8],
    4 => shifter_b: [u64; 8],
    5 => position: [u16; 8],
    6 => phase: [u8; 8],
    7 => armed: u8,
    8 => attached: u8,
    9 => delay: u64,
});

impl Sprites {
    /// The state after reset.
    pub const RESET: Self = Self {
        data_a: [0; 8],
        data_b: [0; 8],
        shifter_a: [0; 8],
        shifter_b: [0; 8],
        position: [0; 8],
        phase: [0; 8],
        armed: 0,
        attached: 0,
        delay: 0,
    };
}

impl Default for Sprites {
    fn default() -> Self {
        Self::RESET
    }
}

impl Sprites {
    /// A write to `SPRxPOS` of `sprite` (0 to 7).
    pub fn write_position(&mut self, sprite: u8, value: u16) {
        let position = &mut self.position[usize::from(sprite & 7)];
        *position = (*position & 7) | ((value & 0xFF) << 3);
    }

    /// A write to `SPRxCTL`, which also disarms the sprite.
    pub fn write_control(&mut self, sprite: u8, value: u16) {
        let position = &mut self.position[usize::from(sprite & 7)];
        *position = (*position & !7) | ((value & 1) << 2) | ((value >> 3) & 3);
        let bit = 1 << (sprite & 7);
        self.armed &= !bit;
        self.attached &= !bit;
        if value & 0x80 != 0 {
            self.attached |= bit;
        }
    }

    /// A write to `SPRxDATA`, or to `SPRxDATB` with `second`. `data` starts at
    /// the highest bit; [`repeated`] prepares a write of one word.
    pub fn write_data(&mut self, sprite: u8, second: bool, data: u64) {
        let registers = if second {
            &mut self.data_b
        } else {
            &mut self.data_a
        };
        registers[usize::from(sprite & 7)] = data;
    }

    /// Arms a sprite: the second effect of a write to `SPRxDATA`.
    pub fn arm(&mut self, sprite: u8) {
        self.armed |= 1 << (sprite & 7);
    }

    /// Runs the pixel at `counter`, the horizontal counter in
    /// super-high-resolution pixels, and returns the bits of the sprites in
    /// the picture there.
    pub fn step(&mut self, counter: u16, control: Control) -> u16 {
        let advance = 4 / control.resolution.length();
        let compared = if control.doubled { 0x3FF } else { 0x7FF };
        let mut pixel = 0;
        for sprite in (0..8).rev() {
            let phase = &mut self.phase[sprite];
            *phase = (*phase & 3) + advance;
            if *phase >= 4 {
                *phase = 0;
                self.shifter_a[sprite] <<= 1;
                self.shifter_b[sprite] <<= 1;
            }
            let matches = (counter ^ self.position[sprite]) & compared == 0;
            if matches && self.armed & (1 << sprite) != 0 {
                *phase = 0;
                self.shifter_a[sprite] = self.data_a[sprite];
                self.shifter_b[sprite] = self.data_b[sprite];
            }
            pixel = (pixel << 2)
                | (u16::from(self.shifter_b[sprite] >> 63 != 0) << 1)
                | u16::from(self.shifter_a[sprite] >> 63 != 0);
        }
        let [high, low, ..] = self.delay.to_be_bytes();
        self.delay = (self.delay << 16) | u64::from(pixel);
        u16::from_be_bytes([high, low])
    }
}
