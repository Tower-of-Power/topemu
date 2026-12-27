// SPDX-License-Identifier: MPL-2.0
//! Lisa: from the bits of the planes to a colour.
//!
//! [`Look`] has the fields of `BPLCON0` and `BPLCON2` to `BPLCON4` that this
//! takes, and [`Look::color`] gives the colour of one pixel. Sprites, the
//! display window and the border are not here: the caller puts the sprite
//! colour or the border in the place of the result.
//!
//! # Modes
//!
//! `p` is the pixel, plane 1 in bit 0, after the exclusive-or with `BPLAM`.
//!
//! ```text
//! mode         selected by                          colour
//! HAM8         HAM, seven planes or more            by p1-0:
//!                                                   0 entry p7-2
//!                                                   1 blue, 2 red, 3 green:
//!                                                   high six bits = p7-2
//! HAM6         HAM, other plane counts              by p5-4:
//!                                                   0 entry p
//!                                                   1 blue, 2 red, 3 green:
//!                                                   both halves = p3-0
//! dual         DPF                                  the playfield in front
//! half-brite   six planes, KILLEHB clear            p5 clear: entry p
//!                                                   p5 set: entry p4-0, halved
//! indexed      otherwise                            entry p
//! ```
//!
//! (Official \[1]\[2] for the modes.)
//!
//! # Behaviour and quirks
//!
//! 1. A HAM pixel that changes one component keeps the other two, and in HAM8
//!    the low two bits of that one, of the pixel before it. The table in \[2]
//!    gives code 1 for both the entry and blue; the entry has code 0.
//!    (Official \[2] for the rest; consensus \[9]\[10]\[11] for the code.)
//! 2. The colour that HAM keeps is that of the planes, also under a sprite.
//!    (Consensus \[9]\[10]\[11].) Outside the display window it is entry 0,
//!    without `BPLAM`: the caller calls [`Look::border`] there. (Official \[1]
//!    for the background colour; consensus \[10] `PixelEngine.cpp:740, 798`
//!    and \[11] for every border pixel. \[9] does this once in a line.)
//! 3. HAM is available in all three resolutions. It wins over dual playfield.
//!    (Official \[2] for the first; consensus \[9]\[11] for the second.) Seven
//!    planes, which \[2] does not name, give HAM8. (\[9]\[10]; \[11] gives
//!    HAM6: `U-4993`.)
//! 4. In \[2] one place limits half-brite to low resolution and another does
//!    not. No reference has the limit, and it is not here either: `U-4993`.
//!    With `KILLEHB` the six planes select one of 64 entries. (Consensus
//!    \[9]\[10]\[11].)
//! 5. With two playfields the odd planes form the number of playfield 1 and
//!    the even planes that of playfield 2, four bits each. Number 0 is
//!    transparent. `PF2PRI` puts playfield 2 in front. A visible pixel of
//!    playfield 2 adds the offset of `PF2OF`, whichever is in front: 0, 2, 4,
//!    8, 16, 32, 64 or 128. Where both are transparent the entry is 0.
//!    (Official \[1]\[2]; the text of \[2] names the offset for playfield 2 in
//!    front only, and \[9]\[10]\[11] add it always.)
//! 6. The original chipsets blank a playfield, or drop planes, when a priority
//!    field of `BPLCON2` is above 4. This one does not. (Consensus \[9]
//!    `drawing.cpp:3066-3080` and \[10] `Denise.cpp:813-845`, which cites
//!    photographs of an AGA computer.)
//! 7. `BPLAM` works on the number of the table entry, after the choice between
//!    the playfields, and so also where both are transparent. (Official \[2];
//!    consensus \[9]\[11] for the transparent pixel, which \[10] leaves at 0.)
//!    In HAM it changes the code and the data too. (\[11]; \[9] leaves the data
//!    alone, \[10] the code. For code 0 of HAM6, \[9] keeps only the low four
//!    bits of the number. `U-4993`.)
//! 8. `BPLAM` does not change the entries of sprites. They come from
//!    [`sprite_base`]. An attached pair uses the bank of the odd sprite.
//!    (Official \[2].)
//!
//! `BYPASS`, which sends the entry number to the red output in the place of a
//! colour, is not modelled: `U-4993`.
//!
//! # Known unknowns
//!
//! - `U-4993`: the points marked above.
//!
//! References are numbered in the crate header.

use super::{DPF, HAM, KILLEHB, PF2PRI, Palette, plane_count};

/// How the plane bits select a colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// One playfield, one table entry per number.
    Indexed,
    /// Two playfields.
    Dual,
    /// Extra-half-brite.
    HalfBrite,
    /// Hold-and-modify with four bits of data.
    Ham6,
    /// Hold-and-modify with six bits of data.
    Ham8,
}

impl Mode {
    /// The mode of `BPLCON0` and `BPLCON2`, by the table above.
    #[must_use]
    pub fn new(bplcon0: u16, bplcon2: u16) -> Self {
        Self::with_ehb(bplcon0, plane_count(bplcon0) == 6 && bplcon2 & KILLEHB == 0)
    }

    /// The mode of `BPLCON0` with a separately delayed extra-half-brite state.
    #[must_use]
    pub fn with_ehb(bplcon0: u16, ehb: bool) -> Self {
        let planes = plane_count(bplcon0);
        if bplcon0 & HAM != 0 {
            if planes >= 7 { Self::Ham8 } else { Self::Ham6 }
        } else if bplcon0 & DPF != 0 {
            Self::Dual
        } else if ehb {
            Self::HalfBrite
        } else {
            Self::Indexed
        }
    }
}

/// The fields that decide the colour of a pixel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Look {
    /// The mode.
    pub mode: Mode,
    /// Playfield 2 is in front (`PF2PRI`).
    pub second_in_front: bool,
    /// Offset of the entries of playfield 2 (`PF2OF`).
    pub offset: u8,
    /// Exclusive-or of the entry number (`BPLAM`).
    pub mask: u8,
}

/// The numbers of playfields 1 and 2 in dual-playfield mode (quirk 5).
#[must_use]
pub fn playfields(pixel: u8) -> [u8; 2] {
    let number = |bits: u8| (bits & 1) | ((bits >> 1) & 2) | ((bits >> 2) & 4) | ((bits >> 3) & 8);
    [number(pixel), number(pixel >> 1)]
}

/// The first table entry of `sprite` (0 to 7), a multiple of 16 (quirk 8).
#[must_use]
pub fn sprite_base(bplcon4: u16, sprite: u8, attached: bool) -> u8 {
    let [_, banks] = bplcon4.to_be_bytes();
    if attached || sprite & 1 != 0 {
        banks << 4
    } else {
        banks & 0xF0
    }
}

/// Puts `value` in the component that a HAM code names: 1 blue, 2 red, 3
/// green. `keep` has the bits of the component that stay.
fn modify(held: u32, code: u8, value: u8, keep: u32) -> u32 {
    let place = match code {
        1 => 0,
        2 => 16,
        _ => 8,
    };
    (held & !((0xFF & !keep) << place)) | (u32::from(value) << place)
}

impl Look {
    /// Decodes the registers.
    #[must_use]
    pub fn new(bplcon0: u16, bplcon2: u16, bplcon3: u16, bplcon4: u16) -> Self {
        Self::with_ehb(
            bplcon0,
            bplcon2,
            bplcon3,
            bplcon4,
            plane_count(bplcon0) == 6 && bplcon2 & KILLEHB == 0,
        )
    }

    /// Decodes the registers with a separately delayed extra-half-brite flag.
    #[must_use]
    pub fn with_ehb(bplcon0: u16, bplcon2: u16, bplcon3: u16, bplcon4: u16, ehb: bool) -> Self {
        let [mask, _] = bplcon4.to_be_bytes();
        Self {
            mode: Mode::with_ehb(bplcon0, ehb),
            second_in_front: bplcon2 & PF2PRI != 0,
            offset: match (bplcon3 >> 10) & 7 {
                0 => 0,
                shift => 1 << shift,
            },
            mask,
        }
    }

    /// The table entry of a dual-playfield pixel, before the mask.
    fn dual(self, pixel: u8) -> u8 {
        match playfields(pixel) {
            [first, 0] => first,
            [first, _] if first != 0 && !self.second_in_front => first,
            [_, second] => second.wrapping_add(self.offset),
        }
    }

    /// The colour of `pixel`, `0x00RR_GGBB`, looking up palette entries
    /// through `rgb`. `held` is the colour of the pixel before it and becomes
    /// that of this one, in every mode, so that HAM can start anywhere in a
    /// line.
    pub fn color_with(self, pixel: u8, mut rgb: impl FnMut(u8) -> u32, held: &mut u32) -> u32 {
        let entry = self.mask
            ^ match self.mode {
                Mode::Dual => self.dual(pixel),
                _ => pixel,
            };
        *held = match self.mode {
            Mode::Indexed | Mode::Dual => rgb(entry),
            Mode::HalfBrite if entry & 0x20 == 0 => rgb(entry),
            Mode::HalfBrite => (rgb(entry & 0x1F) >> 1) & 0x007F_7F7F,
            Mode::Ham6 => match (entry >> 4) & 3 {
                0 => rgb(entry),
                code => modify(*held, code, (entry & 0x0F) * 0x11, 0),
            },
            Mode::Ham8 => match entry & 3 {
                0 => rgb(entry >> 2),
                code => modify(*held, code, entry & 0xFC, 3),
            },
        };
        *held
    }

    /// The colour of `pixel`, `0x00RR_GGBB`. `held` is the colour of the pixel
    /// before it and becomes that of this one, in every mode, so that HAM can
    /// start anywhere in a line.
    pub fn color(self, pixel: u8, palette: &Palette, held: &mut u32) -> u32 {
        self.color_with(pixel, |entry| palette.rgb(entry), held)
    }

    /// The colour of the border from an already resolved background colour
    /// (quirk 2).
    pub fn border_with(rgb0: u32, held: &mut u32) -> u32 {
        *held = rgb0;
        *held
    }

    /// The colour of the border, which HAM keeps for the first pixel of the
    /// window (quirk 2).
    pub fn border(palette: &Palette, held: &mut u32) -> u32 {
        Self::border_with(palette.rgb(0), held)
    }
}
