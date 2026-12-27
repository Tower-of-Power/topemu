// SPDX-License-Identifier: MPL-2.0
//! Lisa: display control fields and the colour table.
//!
//! [`shift`] has the bit-plane shifters and the scroll, and [`color`] turns the
//! bits of the planes into a colour. [`window`] has the display window and the
//! border, [`sprite`] the sprite shifters, [`priority`] chooses between a
//! sprite and the planes, and [`collision`] compares them all. [`chip`] has the
//! registers and the state of the whole chip.
//!
//! One pixel goes through them in this order:
//!
//! ```text
//! window     what is allowed here
//! shift      bits of the planes, not used in the border
//! sprite     bits of the sprites, zero where they are not allowed
//! collision  from both
//! priority   the entry of a sprite, or none
//! color      the colour of the planes or the border, always computed because
//!            hold-and-modify keeps it; a sprite or black covers it
//! ```
//!
//! ```text
//! BPLCON0  15 HIRES  14-12 BPU2-0  11 HAM  10 DPF  9 COLOR  8 GAUD
//!          7 UHRES   6 SHRES  5 BYPASS  4 BPU3  3 LPEN  2 LACE  1 ERSY
//!          0 ECSENA
//! BPLCON2  9 KILLEHB  8 RDRAM  6 PF2PRI  5-3 PF2P  2-0 PF1P
//! BPLCON3  15-13 BANK  12-10 PF2OF  9 LOCT  7-6 SPRES  5 BRDRBLNK
//!          4 BRDNTRAN  2 ZDCLKEN  1 BRDSPRT  0 EXTBLKEN
//! BPLCON4  15-8 BPLAM  7-4 ESPRM  3-0 OSPRM
//! FMODE    15 SSCAN2  14 BSCAN2  3 SPAGEM  2 SPR32  1 BPAGEM  0 BPL32
//! ```
//!
//! (Official \[2]; every bit position was compared with it.) `BPLCON2` also
//! has 14-12 ZDBPSEL, 11 ZDBPEN, 10 ZDCTEN and 7 SOGEN, for the genlock.
//!
//! # Behaviour and quirks
//!
//! 1. The plane count is `BPU2..0`, or eight when `BPU3` is set with
//!    `BPU2..0` zero. (Official \[2].)
//! 2. The colour table has 256 entries of 24 bits. The 32 `COLORxx`
//!    addresses reach the bank of 32 entries that `BANK` selects.
//!    (Official \[2].)
//! 3. A colour write carries four bits per component. With `LOCT` clear
//!    it sets the high four bits of each component and copies them into
//!    the low four, so software for the older chipsets gets the colour it
//!    expects; with `LOCT` set it replaces only the low four bits.
//!    (Official \[2].)
//! 4. Bit 15 of a colour write made with `LOCT` clear is the entry's
//!    genlock transparency bit. The low half has no such bit. (Official
//!    \[2].)
//! 5. `BPLAM` is exclusive-ored with the eight-bit pixel value before
//!    the table lookup. `ESPRM` and `OSPRM` give the high four bits of
//!    the table index for even and odd sprites. (Official \[2].)
//! 6. While `ECSENA` is clear, `BRDRBLNK`, `BRDNTRAN`, `ZDCLKEN`, `BRDSPRT`
//!    and `EXTBLKEN` have no effect, but a write still stores them
//!    ([`effective_bplcon3`]). (Official \[2].)
//! 7. Reset sets `PF2OF` to 3 and both sprite banks to 1. (Official \[2].)
//! 8. A colour entry shows each half as soon as it is written: between the
//!    write of the high half and the write of the low half the entry has
//!    the doubled colour of quirk 3. A colour write uses the `BPLCON2` and
//!    `BPLCON3` of the colour clock before it, so a bank or `LOCT` change
//!    in the preceding slot already counts. (Single source \[9]
//!    `drawing.cpp:3812-3846, 4027-4045, 5468-5489`.)
//! 9. While `RDRAM` is set the colour addresses read the table: `BANK` and
//!    `LOCT` select the entry and the half as for a write, and the high half
//!    has the transparency bit in bit 15. (Official \[2] for `RDRAM`; consensus
//!    \[9] `custom.cpp:4208-4229` and \[10] for the layout.) Writes are ignored
//!    in that time. (Official \[2]; consensus \[9]\[11].) With `RDRAM` clear a
//!    read gives what any write-only register gives, `U-4907`.
//!
//! # Delay from a register write to the picture
//!
//! In super-high-resolution pixels. Zero is the pixel at which the
//! horizontal counter, in low-resolution pixels, is `2c - 6`, where `c` is
//! the colour clock of the slot that carries the write. The zero point
//! follows from the closing line strobe (`STREQU`, `STRVBL` or `STRHOR`) in
//! the last slot of a line (`$E2` or `$E3`), which resets the counter 4
//! colour clocks later at slot `$03`, keeping every delay positive.
//!
//! ```text
//! delay  register                    what changes
//!  6     BPLCON4 ESPRM, OSPRM        sprite colour bank
//!  6     SPRxDATA, SPRxDATB          the pattern a later match loads
//!  8     BPL1DAT                     sprites are allowed on this line
//! 10     COLORxx                     the entry
//! 14     SPRxPOS, SPRxCTL            position; CTL also disarms
//! 14     BPLCON4 BPLAM               exclusive-or of the pixel value
//! 14     FMODE                       sprite width; for bit planes the width
//!                                    waits for the next BPL1DAT
//! 14     BPL1DAT                     bit planes are allowed on this line
//! 16     SPRxDATA                    arms the sprite
//! 16     BPL1DAT                     copies all planes to the holding
//!                                    registers that the shifters load from
//! 16     BPLCON0, 1, 2, 3            resolution, planes, scroll, priority,
//!                                    playfield offset, border
//! 16     DIWSTRT, DIWSTOP, DIWHIGH   window comparison values
//! 18     BPLCON0, BPLCON2            extra-half-brite on or off
//! ```
//!
//! The shifters load from the holding registers when the low bits of the
//! counter equal the scroll value, and the picture shows the loaded pixel
//! one low-resolution pixel later. Check of the table against the manual:
//! a fetch from `DDFSTRT` = `$38` writes `BPL1DAT` in slot `$3F`, so the
//! copy is at counter `$7C`, the load without scroll at `$80` and the first
//! pixel at `$81`, which is the normal `DIWSTRT` of \[1].
//!
//! (Single source \[9] `drawing.cpp:3303-3400, 3503-3580, 3942-4125,
//! 4224-4435, 5468-5516, 7074-7240`. \[11] `denise.v` gives every register
//! the same delay, except one more low-resolution pixel for `BPLCON4`, and
//! marks that one as unverified.)
//!
//! # Known unknowns
//!
//! - `U-4902`: no hardware measurement backs the delays.
//!
//! References are numbered in the crate header.

pub mod chip;
pub mod collision;
pub mod color;
pub mod pipeline;
#[cfg(test)]
mod pipeline_tests;
pub mod priority;
pub mod shift;
pub mod sprite;
#[cfg(test)]
mod sprite_tests;
#[cfg(test)]
mod tests;
pub mod window;

use top_state::pod_struct;

/// `BPLCON0`: high resolution.
pub const HIRES: u16 = 0x8000;
/// `BPLCON0`: hold-and-modify.
pub const HAM: u16 = 0x0800;
/// `BPLCON0`: dual playfield.
pub const DPF: u16 = 0x0400;
/// `BPLCON0`: super-high resolution.
pub const SHRES: u16 = 0x0040;
/// `BPLCON0`: ultra-high resolution, which no part of the console uses.
pub const UHRES: u16 = 0x0080;
/// `BPLCON0`: the fourth plane-count bit (eight planes).
pub const BPU3: u16 = 0x0010;
/// `BPLCON0`: interlace.
pub const LACE: u16 = 0x0004;
/// `BPLCON0`: enables the `BPLCON3` features.
pub const ECSENA: u16 = 0x0001;

/// `BPLCON2`: disables extra-half-brite.
pub const KILLEHB: u16 = 0x0200;
/// `BPLCON2`: the colour addresses read the table (quirk 9).
pub const RDRAM: u16 = 0x0100;
/// `BPLCON2`: playfield 2 is in front of playfield 1.
pub const PF2PRI: u16 = 0x0040;

/// `BPLCON3`: colour writes go to the low four bits of each component.
pub const LOCT: u16 = 0x0200;
/// `BPLCON3`: border is blanked.
pub const BRDRBLNK: u16 = 0x0020;
/// `BPLCON3`: sprites are shown in the border.
pub const BRDSPRT: u16 = 0x0002;
/// `BPLCON3`: select programmed blanking.
pub const EXTBLKEN: u16 = 0x0001;

/// `BPLCON3`: the bits that need `ECSENA` (quirk 6).
const NEEDS_ECSENA: u16 = 0x0037;
/// `BPLCON3` after reset (quirk 7).
pub const BPLCON3_RESET: u16 = 0x0C00;
/// `BPLCON4` after reset (quirk 7).
pub const BPLCON4_RESET: u16 = 0x0011;

/// `FMODE`: 32-bit bit-plane fetches.
pub const BPL32: u16 = 0x0001;
/// `FMODE`: double the bit-plane fetch width again.
pub const BPAGEM: u16 = 0x0002;
/// `FMODE`: 32-bit sprite fetches.
pub const SPR32: u16 = 0x0004;
/// `FMODE`: double the sprite fetch width again.
pub const SPAGEM: u16 = 0x0008;

/// Entries of the colour table.
pub const COLORS: usize = 256;
/// The genlock transparency bit of a stored entry (quirk 4).
pub const TRANSPARENT: u32 = 0x0100_0000;

/// Number of bit planes `BPLCON0` selects, 0 to 8 (quirk 1). The values
/// the plane-count field cannot express legally are returned as written.
#[must_use]
pub fn plane_count(bplcon0: u16) -> u8 {
    let [high, _] = bplcon0.to_be_bytes();
    let low_bits = (high >> 4) & 7;
    if bplcon0 & BPU3 != 0 && low_bits == 0 {
        8
    } else {
        low_bits
    }
}

/// `BPLCON3` as the display logic sees it (quirk 6).
#[must_use]
pub const fn effective_bplcon3(bplcon0: u16, bplcon3: u16) -> u16 {
    if bplcon0 & ECSENA == 0 {
        bplcon3 & !NEEDS_ECSENA
    } else {
        bplcon3
    }
}

/// The colour bank `BPLCON3` selects, 0 to 7.
#[must_use]
pub fn bank(bplcon3: u16) -> u8 {
    let [high, _] = bplcon3.to_be_bytes();
    high >> 5
}

/// Spreads the three nibbles of a 12-bit colour to the high nibble of
/// each byte of a 24-bit colour.
fn spread(value: u16) -> u32 {
    let value = u32::from(value);
    ((value & 0x0F00) << 12) | ((value & 0x00F0) << 8) | ((value & 0x000F) << 4)
}

/// The colour table (quirks 2 to 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    /// Entries as `0x00RR_GGBB`, plus [`TRANSPARENT`].
    pub entry: [u32; COLORS],
}

pod_struct!(Palette {
    1 => entry: [u32; COLORS],
});

impl Palette {
    /// A table of black entries. The power-on contents of the table are
    /// not documented; software loads it before use.
    #[must_use]
    pub const fn black() -> Self {
        Self { entry: [0; COLORS] }
    }

    /// A write of `value` to `COLORxx` number `index` (0 to 31) with the
    /// current `BPLCON2` and `BPLCON3` (quirks 3 and 9).
    pub fn write(&mut self, bplcon2: u16, bplcon3: u16, index: u8, value: u16) {
        if bplcon2 & RDRAM != 0 {
            return;
        }
        let slot = Self::slot(bplcon3, index);
        let nibbles = spread(value);
        self.entry[slot] = if bplcon3 & LOCT == 0 {
            let transparent = if value & 0x8000 == 0 { 0 } else { TRANSPARENT };
            nibbles | (nibbles >> 4) | transparent
        } else {
            (self.entry[slot] & !0x000F_0F0F) | (nibbles >> 4)
        };
    }

    /// A read of `COLORxx` number `index`, or `None` when the chip does not
    /// answer (quirk 9).
    #[must_use]
    pub fn read(&self, bplcon2: u16, bplcon3: u16, index: u8) -> Option<u16> {
        if bplcon2 & RDRAM == 0 {
            return None;
        }
        let entry = self.entry[Self::slot(bplcon3, index)];
        let (half, transparent) = if bplcon3 & LOCT == 0 {
            (entry >> 4, entry & TRANSPARENT != 0)
        } else {
            (entry, false)
        };
        let [_, red, green, blue] = half.to_be_bytes();
        let low = u16::from_be_bytes([red & 0x0F, ((green & 0x0F) << 4) | (blue & 0x0F)]);
        Some(low | if transparent { 0x8000 } else { 0 })
    }

    /// The table entry number (0 to 255) that `BANK` and a register number
    /// select (quirk 2).
    #[must_use]
    pub fn index(bplcon3: u16, register: u8) -> u8 {
        bank(bplcon3) * 32 + (register & 31)
    }

    /// The entry that `BANK` and a register number select (quirk 2).
    fn slot(bplcon3: u16, index: u8) -> usize {
        usize::from(Self::index(bplcon3, index))
    }

    /// The 24-bit colour of table entry `index`, without the
    /// transparency bit.
    #[must_use]
    pub fn rgb(&self, index: u8) -> u32 {
        self.entry[usize::from(index)] & 0x00FF_FFFF
    }
}
