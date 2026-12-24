// SPDX-License-Identifier: MPL-2.0
//! Image coding, transparency and mixing of the two MCD212 planes.
//!
//! # Coding methods
//!
//! The image coding register (`C0`) holds one 4-bit code per plane. Official
//! \[1] §5.4.4 and Table 7-4.
//!
//! | Code | Plane A | Plane B |
//! |---|---|---|
//! | `0` | off | off |
//! | `1` | CLUT8 | RGB555 |
//! | `3` | CLUT7 | CLUT7 |
//! | `4` | CLUT7+7 | — |
//! | `5` | DYUV | DYUV |
//! | `B` | CLUT4 | CLUT4 |
//!
//! Run-length pictures use the CLUT7 code (RL7) or the CLUT4 code (RL3)
//! together with the run-length file type.
//!
//! # Behaviour and quirks
//!
//! 1. **Colour table banks.** Four banks of 64 entries. Plane A with CLUT7
//!    uses banks 0–1 and with CLUT4 the start of bank 0. Plane B uses banks
//!    2–3. CLUT7+7 picks its half with `CS`. With CLUT8 or CLUT7+7 on plane
//!    A, plane B may only be off or DYUV. Official \[1] Table 7-4.
//! 2. **RL7.** `0ccccccc` is one pixel of colour `c`. `1ccccccc` is followed
//!    by a count byte `n`: a run of `n` pixels. `n` = 0 fills the rest of the
//!    line; every line must end that way. `n` = 1 is forbidden; what the chip
//!    does with it is [U-4624]. Official \[1] §6.2, \[2] V.4.4.6.
//! 3. **RL3.** As RL7 on pixel pairs: `0aaa1bbb` is one pair, `1aaa0bbb n`
//!    repeats the pair. The 3-bit codes are extended with a zero top bit.
//! 4. **DYUV.** A 16-bit unit holds, from the high nibble down, the deltas
//!    for U, the first Y, V and the second Y. Each delta indexes the
//!    quantiser table and is added modulo 256 to the running value. The first
//!    pixel of a line is the start value (`CA`, `CB`) plus its delta. U and V
//!    arrive at half rate: the missing sample is the mean of its neighbours
//!    and the last one of a line is repeated. Official \[1] §7.1, \[2]
//!    V.4.4.2.
//! 5. **YUV to RGB.** `R = Y + 351(V-128)/256`,
//!    `G = Y - (86(U-128) + 179(V-128))/256`, `B = Y + 444(U-128)/256`. The
//!    whole sum is floored, then clamped to 0–255. Official \[1] §7.1; the sign of the
//!    green term is unreadable in the scanned datasheet and is taken from the
//!    Green Book matrix \[2].
//! 6. **RGB555.** One 16-bit pixel `TRRRRRGGGGGBBBBB`: the upper byte comes
//!    from the channel 1 path and the lower from channel 2. It shows as plane
//!    B, and plane A must be off. Official \[1] §7.
//! 7. **Pixel repeat is not pixel hold.** Repeat (mosaic file type) acts on
//!    coded bytes; with 4-bit pixels it repeats the pair. Hold (`D9`, `DA`)
//!    acts on decoded colours.
//! 8. **Transparency.** One 4-bit code per plane. Bit 3 inverts the test.
//!    `0` always transparent, `1` colour key, `2` the transparency bit of
//!    RGB555, `3`/`4` matte flag 0/1, `5`/`6` matte flag 0/1 or colour key,
//!    `8` never, `9`–`E` test for false instead of true. `7` and `F` are
//!    unused ([U-4624]). Official \[1] §8. `D` and `E` are true when the
//!    matte flag is false or the colour key is false, so they are not the
//!    complement of `5` and `6`: \[2] V.5.7.3 writes both conditions out, the
//!    datasheet shortens them. A plane without a colour key (DYUV, RGB555,
//!    off) or without a transparency bit never meets a test on it. Inferred
//!    from \[2] V.5.7.2.2; \[3] does the same.
//! 9. **Colour key.** True when every stored colour bit equals the
//!    transparent colour or its mask bit is 1.
//! 10. **Weight and mix.** With mixing on, each plane is scaled around black
//!     level 16 by its 6-bit weight and the two are added:
//!     `out = clamp(a + b - 16)`. The datasheet scales by `weight / 64`; the
//!     Green Book treats 63 as full scale. This crate follows the datasheet
//!     and records the conflict in [U-4622]. A transparent area contributes
//!     black. With mixing off the front plane hides the back plane.
//! 11. **Backdrop.** A 4-bit colour: bit 3 intensity, bits 2–0 red, green,
//!     blue. Component levels are 16 (off), 122 (half) and 230 (full).
//!     Official \[1] §8. That the intensity bit selects full over half is
//!     inferred from the bit's name.
//! 12. **DYUV width.** The DYUV decoder computes with 8 bits and gives the
//!     upper 7 of each component to the mixer. Official \[1] §7.1.
//!
//! # Known unknowns
//!
//! - [U-4622]: weight scale, 63 or 64 as full.
//! - [U-4624]: run length 1, unused transparency codes.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §6.2, §7, Tables 7-1 and 7-4, §8.
//! - \[2] *CD-i Full Functional Specification* (Green Book), chapter V,
//!   §4.4, §5.7 and §5.9.
//! - \[3] MAME at commit `6d6de13e5f38`, `src/mame/philips/mcd212.cpp:513`
//!   (transparency), `:1262` (DYUV output width).
//!
//! [U-4622]: ../../../docs/unknowns/U-4622-cdi-mcd212-weight-scale.md
//! [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md

use crate::program::Plane;

/// DYUV quantiser, indexed by a 4-bit delta code. Official \[1] Table 7-1.
pub const DYUV_DELTA: [u8; 16] = [
    0, 1, 4, 9, 16, 27, 44, 79, 128, 177, 212, 229, 240, 247, 252, 255,
];

/// Black level of a colour component in the mixer.
pub const BLACK_LEVEL: u8 = 16;
/// Component levels of the backdrop and cursor colours.
pub const LEVEL_HALF: u8 = 122;
pub const LEVEL_FULL: u8 = 230;
/// Divisor of the plane weight ([U-4622]).
///
/// [U-4622]: ../../../docs/unknowns/U-4622-cdi-mcd212-weight-scale.md
pub const WEIGHT_SCALE: i32 = 64;

/// Coding method of one plane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Coding {
    Off,
    Clut8,
    Clut7,
    Clut77,
    Dyuv,
    Clut4,
    Rgb555,
}

impl Coding {
    /// Decodes the 4-bit code of `plane`. `None` is a code the datasheet
    /// does not list for that plane.
    #[must_use]
    pub const fn from_code(plane: Plane, code: u8) -> Option<Self> {
        match (code & 0xf, plane) {
            (0x0, _) => Some(Self::Off),
            (0x1, Plane::A) => Some(Self::Clut8),
            (0x1, Plane::B) => Some(Self::Rgb555),
            (0x3, _) => Some(Self::Clut7),
            (0x4, Plane::A) => Some(Self::Clut77),
            (0x5, _) => Some(Self::Dyuv),
            (0xb, _) => Some(Self::Clut4),
            _ => None,
        }
    }

    /// True for the methods that read the colour table.
    #[must_use]
    pub const fn uses_clut(self) -> bool {
        matches!(self, Self::Clut8 | Self::Clut7 | Self::Clut77 | Self::Clut4)
    }
}

/// The test of a transparency code, before the inversion of bit 3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransparencyTest {
    /// Code 0 (and 8 inverted): constant.
    Always,
    ColorKey,
    TransparencyBit,
    MatteFlag(u8),
    MatteFlagOrColorKey(u8),
}

/// A decoded transparency code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transparency {
    pub test: TransparencyTest,
    /// Bit 3 of the code: the inputs are tested for false (quirk 8).
    pub inverted: bool,
}

impl Transparency {
    /// Decodes a 4-bit code. `None` for the unused codes 7 and F.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        let test = match code & 7 {
            0 => TransparencyTest::Always,
            1 => TransparencyTest::ColorKey,
            2 => TransparencyTest::TransparencyBit,
            3 => TransparencyTest::MatteFlag(0),
            4 => TransparencyTest::MatteFlag(1),
            5 => TransparencyTest::MatteFlagOrColorKey(0),
            6 => TransparencyTest::MatteFlagOrColorKey(1),
            _ => return None,
        };
        Some(Self {
            test,
            inverted: code & 8 != 0,
        })
    }

    /// Whether a pixel is transparent, given the inputs of the tests. `None`
    /// is an input the plane's coding does not have.
    #[must_use]
    pub const fn is_transparent(
        self,
        key: Option<bool>,
        t_bit: Option<bool>,
        flags: [bool; 2],
    ) -> bool {
        let wanted = !self.inverted;
        match self.test {
            TransparencyTest::Always => wanted,
            TransparencyTest::ColorKey => meets(key, wanted),
            TransparencyTest::TransparencyBit => meets(t_bit, wanted),
            TransparencyTest::MatteFlag(n) => flags[(n & 1) as usize] == wanted,
            TransparencyTest::MatteFlagOrColorKey(n) => {
                flags[(n & 1) as usize] == wanted || meets(key, wanted)
            }
        }
    }
}

const fn meets(input: Option<bool>, wanted: bool) -> bool {
    match input {
        Some(input) => input == wanted,
        None => false,
    }
}

/// Colour key comparison on stored colours (quirk 9).
#[must_use]
pub const fn color_key(pixel: u32, transparent: u32, mask: u32) -> bool {
    (pixel ^ transparent) & !mask & crate::program::CLUT_STORED_MASK == 0
}

/// Adds a DYUV delta to a running component, modulo 256.
#[must_use]
pub const fn dyuv_step(previous: u8, code: u8) -> u8 {
    previous.wrapping_add(DYUV_DELTA[(code & 0xf) as usize])
}

fn clamp_component(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or(u8::MAX)
}

/// Converts one YUV sample to RGB (quirk 5), 8 bits per component.
#[must_use]
pub fn yuv_to_rgb(y: u8, u: u8, v: u8) -> [u8; 3] {
    let y = i32::from(y);
    let u = i32::from(u) - 128;
    let v = i32::from(v) - 128;
    [
        clamp_component(y + (351 * v).div_euclid(256)),
        clamp_component(y + (-86 * u - 179 * v).div_euclid(256)),
        clamp_component(y + (444 * u).div_euclid(256)),
    ]
}

/// What the DYUV decoder gives to the mixer (quirk 12).
#[must_use]
pub fn dyuv_to_rgb(y: u8, u: u8, v: u8) -> [u8; 3] {
    yuv_to_rgb(y, u, v).map(|component| component & 0xfe)
}

/// Scales one component by a plane weight around the black level (quirk 10).
#[must_use]
pub fn weigh(component: u8, weight: u8) -> i32 {
    let black = i32::from(BLACK_LEVEL);
    ((i32::from(component) - black) * i32::from(weight & 0x3f)).div_euclid(WEIGHT_SCALE) + black
}

/// Adds two weighted components (quirk 10).
#[must_use]
pub fn mix(a: i32, b: i32) -> u8 {
    clamp_component(a + b - i32::from(BLACK_LEVEL))
}

/// Expands a 4-bit intensity-red-green-blue colour (quirk 11).
#[must_use]
pub const fn yrgb(color: u8) -> [u8; 3] {
    let on = if color & 8 != 0 {
        LEVEL_FULL
    } else {
        LEVEL_HALF
    };
    [
        if color & 4 != 0 { on } else { BLACK_LEVEL },
        if color & 2 != 0 { on } else { BLACK_LEVEL },
        if color & 1 != 0 { on } else { BLACK_LEVEL },
    ]
}

/// Splits an RGB555 pixel into its transparency bit and 8-bit components
/// (the 5 bits in the upper part of each byte).
#[must_use]
pub const fn rgb555(pixel: u16) -> (bool, [u8; 3]) {
    (
        pixel & 0x8000 != 0,
        [
            ((pixel >> 7) & 0xf8) as u8,
            ((pixel >> 2) & 0xf8) as u8,
            ((pixel << 3) & 0xf8) as u8,
        ],
    )
}

/// One step of the RL7 decoder (quirk 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Run {
    /// One pixel of this colour index.
    Single(u8),
    /// `count` pixels of this colour index; the count byte follows.
    Repeat(u8),
}

impl Run {
    /// Classifies the first byte of an RL7 code.
    #[must_use]
    pub const fn from_rl7(byte: u8) -> Self {
        if byte & 0x80 == 0 {
            Self::Single(byte & 0x7f)
        } else {
            Self::Repeat(byte & 0x7f)
        }
    }
}

/// Meaning of an RL7 or RL3 count byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunLength {
    /// 0: to the end of the line.
    ToEndOfLine,
    /// 1: forbidden by the datasheet ([U-4624]).
    ///
    /// [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md
    Forbidden,
    Count(u8),
}

impl RunLength {
    #[must_use]
    pub const fn from_byte(count: u8) -> Self {
        match count {
            0 => Self::ToEndOfLine,
            1 => Self::Forbidden,
            n => Self::Count(n),
        }
    }
}
