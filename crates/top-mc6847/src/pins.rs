// SPDX-License-Identifier: MPL-2.0
//! MC6847 mode selection pins (`A/G`, `A/S`, `INT/EXT`, `GM2..0`, `CSS`, `INV`)
//! and decoded display mode geometry (\[1] Table 1, pp. 18–22).

use crate::Colour;

/// The twelve display modes decoded from the MC6847 mode pins (\[1] Table 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Mode {
    /// Alphanumeric Internal: 32 × 16 cells of 8 × 12 dots (internal 5 × 7 ROM), 512 bytes.
    AlphanumericInternal = 0,
    /// Alphanumeric External: 32 × 16 cells of 8 × 12 dots (external 8-bit dot rows), 512 bytes.
    AlphanumericExternal = 1,
    /// Semigraphics 4: 32 × 16 cells of 2 × 2 blocks (4 × 6 dots each), 8 colours, 512 bytes.
    Semigraphics4 = 2,
    /// Semigraphics 6: 32 × 16 cells of 2 × 3 blocks (4 × 4 dots each), 4 colours per `CSS`, 512 bytes.
    Semigraphics6 = 3,
    /// Color Graphics 1 (`GM = 000`): 64 × 64, 4 colours, 1,024 bytes.
    Cg1 = 4,
    /// Resolution Graphics 1 (`GM = 001`): 128 × 64, 2 colours, 1,024 bytes.
    Rg1 = 5,
    /// Color Graphics 2 (`GM = 010`): 128 × 64, 4 colours, 2,048 bytes.
    Cg2 = 6,
    /// Resolution Graphics 2 (`GM = 011`): 128 × 96, 2 colours, 1,536 bytes.
    Rg2 = 7,
    /// Color Graphics 3 (`GM = 100`): 128 × 96, 4 colours, 3,072 bytes.
    Cg3 = 8,
    /// Resolution Graphics 3 (`GM = 101`): 128 × 192, 2 colours, 3,072 bytes.
    Rg3 = 9,
    /// Color Graphics 6 (`GM = 110`): 128 × 192, 4 colours, 6,144 bytes.
    Cg6 = 10,
    /// Resolution Graphics 6 (`GM = 111`): 256 × 192, 2 colours, 6,144 bytes.
    Rg6 = 11,
}

impl Mode {
    /// All twelve MC6847 modes in canonical order.
    pub const ALL: [Self; 12] = [
        Self::AlphanumericInternal,
        Self::AlphanumericExternal,
        Self::Semigraphics4,
        Self::Semigraphics6,
        Self::Cg1,
        Self::Rg1,
        Self::Cg2,
        Self::Rg2,
        Self::Cg3,
        Self::Rg3,
        Self::Cg6,
        Self::Rg6,
    ];

    /// Returns `true` for all eight full-graphics modes (`A/G = 1`).
    #[must_use]
    pub const fn is_graphics(self) -> bool {
        matches!(
            self,
            Self::Cg1
                | Self::Rg1
                | Self::Cg2
                | Self::Rg2
                | Self::Cg3
                | Self::Rg3
                | Self::Cg6
                | Self::Rg6
        )
    }

    /// Returns `true` for the four 2-bit-per-pixel colour-graphics modes (`CG1`–`CG6`).
    #[must_use]
    pub const fn is_color_graphics(self) -> bool {
        matches!(self, Self::Cg1 | Self::Cg2 | Self::Cg3 | Self::Cg6)
    }

    /// Returns `true` for the four 1-bit-per-pixel resolution-graphics modes (`RG1`–`RG6`).
    #[must_use]
    pub const fn is_resolution_graphics(self) -> bool {
        matches!(self, Self::Rg1 | Self::Rg2 | Self::Rg3 | Self::Rg6)
    }

    /// Returns `true` for internal or external alphanumeric modes.
    #[must_use]
    pub const fn is_alphanumeric(self) -> bool {
        matches!(
            self,
            Self::AlphanumericInternal | Self::AlphanumericExternal
        )
    }

    /// Returns `true` for Semigraphics 4 or Semigraphics 6.
    #[must_use]
    pub const fn is_semigraphics(self) -> bool {
        matches!(self, Self::Semigraphics4 | Self::Semigraphics6)
    }

    /// Number of display bytes fetched per active scanline (`16` or `32`).
    #[must_use]
    pub const fn bytes_per_row(self) -> u16 {
        match self {
            Self::Cg1 | Self::Rg1 | Self::Rg2 | Self::Rg3 => 16,
            Self::AlphanumericInternal
            | Self::AlphanumericExternal
            | Self::Semigraphics4
            | Self::Semigraphics6
            | Self::Cg2
            | Self::Cg3
            | Self::Cg6
            | Self::Rg6 => 32,
        }
    }

    /// Number of VDG colour clocks spanned by one fetched byte (`4` or `8`).
    #[must_use]
    pub const fn clocks_per_byte(self) -> u16 {
        match self {
            Self::Cg1 | Self::Rg1 | Self::Rg2 | Self::Rg3 => 8,
            Self::AlphanumericInternal
            | Self::AlphanumericExternal
            | Self::Semigraphics4
            | Self::Semigraphics6
            | Self::Cg2
            | Self::Cg3
            | Self::Cg6
            | Self::Rg6 => 4,
        }
    }

    /// Number of output dots (half colour clocks) spanned by one fetched byte (`8` or `16`).
    #[must_use]
    pub const fn dots_per_byte(self) -> u8 {
        match self {
            Self::Cg1 | Self::Rg1 | Self::Rg2 | Self::Rg3 => 16,
            Self::AlphanumericInternal
            | Self::AlphanumericExternal
            | Self::Semigraphics4
            | Self::Semigraphics6
            | Self::Cg2
            | Self::Cg3
            | Self::Cg6
            | Self::Rg6 => 8,
        }
    }

    /// Number of scanlines repeated for each row of display bytes (`1`, `2`, `3` or `12`).
    #[must_use]
    pub const fn lines_per_row(self) -> u8 {
        match self {
            Self::AlphanumericInternal
            | Self::AlphanumericExternal
            | Self::Semigraphics4
            | Self::Semigraphics6 => 12,
            Self::Cg1 | Self::Rg1 | Self::Cg2 => 3,
            Self::Rg2 | Self::Cg3 => 2,
            Self::Rg3 | Self::Cg6 | Self::Rg6 => 1,
        }
    }

    /// Number of display rows in the 192-line active area (`16`, `64`, `96` or `192`).
    #[must_use]
    pub const fn rows(self) -> u16 {
        match self {
            Self::AlphanumericInternal
            | Self::AlphanumericExternal
            | Self::Semigraphics4
            | Self::Semigraphics6 => 16,
            Self::Cg1 | Self::Rg1 | Self::Cg2 => 64,
            Self::Rg2 | Self::Cg3 => 96,
            Self::Rg3 | Self::Cg6 | Self::Rg6 => 192,
        }
    }

    /// Total bytes addressed across one full active field (`512` to `6,144`).
    #[must_use]
    pub const fn frame_bytes(self) -> u16 {
        self.bytes_per_row() * self.rows()
    }

    /// Logical element resolution `(width, height)` for this mode:
    /// characters for alphanumeric, blocks for semigraphics, pixels for graphics.
    #[must_use]
    pub const fn logical_resolution(self) -> (u16, u16) {
        match self {
            Self::AlphanumericInternal | Self::AlphanumericExternal => (32, 16),
            Self::Semigraphics4 => (64, 32),
            Self::Semigraphics6 => (64, 48),
            Self::Cg1 => (64, 64),
            Self::Rg1 | Self::Cg2 => (128, 64),
            Self::Rg2 | Self::Cg3 => (128, 96),
            Self::Rg3 | Self::Cg6 => (128, 192),
            Self::Rg6 => (256, 192),
        }
    }
}

const BIT_GM0: u8 = 1 << 0;
const BIT_GM1: u8 = 1 << 1;
const BIT_GM2: u8 = 1 << 2;
const MASK_GM: u8 = BIT_GM0 | BIT_GM1 | BIT_GM2;
const BIT_INT_EXT: u8 = 1 << 3;
const BIT_AS: u8 = 1 << 4;
const BIT_AG: u8 = 1 << 5;
const BIT_CSS: u8 = 1 << 6;
const BIT_INV: u8 = 1 << 7;

/// External mode-pin inputs of the MC6847 packed into one deterministic byte.
///
/// The bit layout is internal to this type; use the named builders and
/// accessors to map board-specific latches (such as TV Boy `$2000`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ModePins(u8);

impl ModePins {
    /// Deterministic power-on state: all mode pins low (`AlphanumericInternal`,
    /// `CSS = false`, `INV = false`).
    pub const POWER_ON: Self = Self(0);

    /// Constructs pin levels for a given [`Mode`], `CSS` and `INV`.
    #[must_use]
    pub const fn from_mode(mode: Mode, css: bool, inv: bool) -> Self {
        let base = match mode {
            Mode::AlphanumericInternal => 0,
            Mode::AlphanumericExternal => BIT_INT_EXT,
            Mode::Semigraphics4 => BIT_AS,
            Mode::Semigraphics6 => BIT_AS | BIT_INT_EXT,
            Mode::Cg1 => BIT_AG,
            Mode::Rg1 => BIT_AG | 0b001,
            Mode::Cg2 => BIT_AG | 0b010,
            Mode::Rg2 => BIT_AG | 0b011,
            Mode::Cg3 => BIT_AG | 0b100,
            Mode::Rg3 => BIT_AG | 0b101,
            Mode::Cg6 => BIT_AG | 0b110,
            Mode::Rg6 => BIT_AG | 0b111,
        };
        let css_bit = if css { BIT_CSS } else { 0 };
        let inv_bit = if inv { BIT_INV } else { 0 };
        Self(base | css_bit | inv_bit)
    }

    /// Returns the raw packed representation (internal bit order:
    /// `b0=GM0, b1=GM1, b2=GM2, b3=INT/EXT, b4=A/S, b5=A/G, b6=CSS, b7=INV`).
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Reconstructs `ModePins` from a [`Self::raw`] packed byte.
    #[must_use]
    pub const fn from_raw(raw: u8) -> Self {
        Self(raw)
    }

    /// `A/G` pin (pin 35): `false` = alphanumeric/semigraphics, `true` = graphics.
    #[must_use]
    pub const fn ag(self) -> bool {
        self.0 & BIT_AG != 0
    }

    /// `A/S` pin (pin 34): `false` = alphanumeric, `true` = semigraphics (when `A/G = 0`).
    #[must_use]
    pub const fn a_s(self) -> bool {
        self.0 & BIT_AS != 0
    }

    /// `INT/EXT` pin (pin 31): `false` = internal / `SG4`, `true` = external / `SG6` (when `A/G = 0`).
    #[must_use]
    pub const fn int_ext(self) -> bool {
        self.0 & BIT_INT_EXT != 0
    }

    /// `GM2` pin (pin 27).
    #[must_use]
    pub const fn gm2(self) -> bool {
        self.0 & BIT_GM2 != 0
    }

    /// `GM1` pin (pin 29).
    #[must_use]
    pub const fn gm1(self) -> bool {
        self.0 & BIT_GM1 != 0
    }

    /// `GM0` pin (pin 30).
    #[must_use]
    pub const fn gm0(self) -> bool {
        self.0 & BIT_GM0 != 0
    }

    /// 3-bit graphics mode value `(GM2 << 2) | (GM1 << 1) | GM0` (`0..=7`).
    #[must_use]
    pub const fn gm(self) -> u8 {
        self.0 & MASK_GM
    }

    /// `CSS` pin (pin 39): `false` = Colour Set 0 (Green), `true` = Colour Set 1 (Buff/Orange).
    #[must_use]
    pub const fn css(self) -> bool {
        self.0 & BIT_CSS != 0
    }

    /// `INV` pin (pin 32): inverts foreground/background in alphanumeric modes.
    #[must_use]
    pub const fn inv(self) -> bool {
        self.0 & BIT_INV != 0
    }

    /// Returns a copy with `A/G` updated.
    #[must_use]
    pub const fn with_ag(self, ag: bool) -> Self {
        Self(set_bit(self.0, BIT_AG, ag))
    }

    /// Returns a copy with `A/S` updated.
    #[must_use]
    pub const fn with_as(self, a_s: bool) -> Self {
        Self(set_bit(self.0, BIT_AS, a_s))
    }

    /// Returns a copy with `INT/EXT` updated.
    #[must_use]
    pub const fn with_int_ext(self, int_ext: bool) -> Self {
        Self(set_bit(self.0, BIT_INT_EXT, int_ext))
    }

    /// Returns a copy with `GM2` updated.
    #[must_use]
    pub const fn with_gm2(self, gm2: bool) -> Self {
        Self(set_bit(self.0, BIT_GM2, gm2))
    }

    /// Returns a copy with `GM1` updated.
    #[must_use]
    pub const fn with_gm1(self, gm1: bool) -> Self {
        Self(set_bit(self.0, BIT_GM1, gm1))
    }

    /// Returns a copy with `GM0` updated.
    #[must_use]
    pub const fn with_gm0(self, gm0: bool) -> Self {
        Self(set_bit(self.0, BIT_GM0, gm0))
    }

    /// Returns a copy with `GM2..0` set to the low 3 bits of `gm`.
    #[must_use]
    pub const fn with_gm(self, gm: u8) -> Self {
        Self((self.0 & !MASK_GM) | (gm & MASK_GM))
    }

    /// Returns a copy with `CSS` updated.
    #[must_use]
    pub const fn with_css(self, css: bool) -> Self {
        Self(set_bit(self.0, BIT_CSS, css))
    }

    /// Returns a copy with `INV` updated.
    #[must_use]
    pub const fn with_inv(self, inv: bool) -> Self {
        Self(set_bit(self.0, BIT_INV, inv))
    }

    /// Decodes the active [`Mode`] from `A/G`, `A/S`, `INT/EXT` and `GM2..0`.
    #[must_use]
    pub const fn mode(self) -> Mode {
        if self.ag() {
            match self.gm() {
                0 => Mode::Cg1,
                1 => Mode::Rg1,
                2 => Mode::Cg2,
                3 => Mode::Rg2,
                4 => Mode::Cg3,
                5 => Mode::Rg3,
                6 => Mode::Cg6,
                _ => Mode::Rg6,
            }
        } else {
            match (self.a_s(), self.int_ext()) {
                (false, false) => Mode::AlphanumericInternal,
                (false, true) => Mode::AlphanumericExternal,
                (true, false) => Mode::Semigraphics4,
                (true, true) => Mode::Semigraphics6,
            }
        }
    }

    /// Returns the border colour selected by `A/G` and `CSS`.
    #[must_use]
    pub const fn border_colour(self) -> Colour {
        Colour::border(self.ag(), self.css())
    }
}

const fn set_bit(value: u8, mask: u8, enabled: bool) -> u8 {
    if enabled { value | mask } else { value & !mask }
}
