// SPDX-License-Identifier: MPL-2.0
//! Versioned default NES presentation palettes and `.pal` importer
//! (ADR-0029 §5.1, `S-NES-PPU` §§8, 10).
//!
//! All tables are indexed by `((emphasis_rgb & 0x07) << 6) | (color6 & 0x3f)`,
//! where `emphasis_rgb` uses canonical logical `(R, G, B)` bit order
//! (`bit 0 = Red`, `bit 1 = Green`, `bit 2 = Blue`) already normalized by
//! `top-ppu`.

use alloc::boxed::Box;
use core::fmt;

use top_core::nes::PpuRevision;

use super::palette_data::{NTSC_V1, NTSC_V1_SHA256, PAL_V1, PAL_V1_SHA256};

/// Number of base 6-bit NES colours in a 192-byte `.pal` file.
pub const PAL_BASE_ENTRIES: usize = 64;
/// Number of emphasis-expanded entries (`64 * 8`) in a 1,536-byte `.pal` file.
pub const PAL_EXPANDED_ENTRIES: usize = 512;
/// Exact byte length of a base 64-entry RGB888 `.pal` file (`64 * 3`).
pub const PAL_BASE_BYTES: usize = PAL_BASE_ENTRIES * 3;
/// Exact byte length of an emphasis-expanded 512-entry RGB888 `.pal` file (`512 * 3`).
pub const PAL_EXPANDED_BYTES: usize = PAL_EXPANDED_ENTRIES * 3;

/// Q8 attenuation factor (`191 / 256 ~= 0.7461`) used to synthesize emphasis
/// banks `1..=7` when importing a base 192-byte `.pal` file.
const CUSTOM_EMPHASIS_ATTEN_Q8: u16 = 191;

/// Version identifier for the built-in signal-synthesized NES presentation palette.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum NesPaletteVersion {
    /// Initial signal-synthesized default tables (`RP2C02G` NTSC and `RP2C07`/`UA6538` PAL).
    #[default]
    V1,
}

impl NesPaletteVersion {
    /// Numeric revision tag for diagnostics and metadata.
    #[must_use]
    pub const fn revision(self) -> u8 {
        match self {
            Self::V1 => 1,
        }
    }

    /// Expected SHA-256 hex digest of the packed 1,536-byte NTSC table.
    #[must_use]
    pub const fn ntsc_sha256(self) -> &'static str {
        match self {
            Self::V1 => NTSC_V1_SHA256,
        }
    }

    /// Expected SHA-256 hex digest of the packed 1,536-byte PAL table.
    #[must_use]
    pub const fn pal_sha256(self) -> &'static str {
        match self {
            Self::V1 => PAL_V1_SHA256,
        }
    }
}

/// Television colour standard selecting the built-in signal-synthesized table.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum NesPaletteStandard {
    /// NTSC (`RP2C02G`) Rec. 601 `YIQ` demodulation.
    #[default]
    Ntsc,
    /// PAL (`RP2C07` / `UA6538`) Rec. 601 `YUV` demodulation.
    Pal,
}

impl NesPaletteStandard {
    /// Map a [`PpuRevision`] onto its matching built-in colour standard.
    #[must_use]
    pub const fn from_revision(revision: PpuRevision) -> Self {
        match revision {
            PpuRevision::Rp2c02g => Self::Ntsc,
            PpuRevision::Rp2c07 | PpuRevision::Ua6538 => Self::Pal,
        }
    }
}

/// Errors returned when parsing an external `.pal` palette file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesPalError {
    /// The input byte length was neither `192` (64-entry RGB888) nor
    /// `1,536` (512-entry emphasis-expanded RGB888).
    InvalidLength { actual: usize },
}

impl fmt::Display for NesPalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidLength { actual } => write!(
                f,
                "invalid NES .pal length {actual} bytes (expected {PAL_BASE_BYTES} or {PAL_EXPANDED_BYTES})"
            ),
        }
    }
}

impl core::error::Error for NesPalError {}

/// User-imported `.pal` RGB888 palette expanded to all `512` `(emphasis, colour)` slots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesCustomPalette {
    entries: Box<[[u8; 3]; PAL_EXPANDED_ENTRIES]>,
    has_explicit_emphasis: bool,
}

impl NesCustomPalette {
    /// Parse a 192-byte (64-entry) or 1,536-byte (512-entry emphasis-expanded) `.pal` file.
    ///
    /// A 192-byte file supplies the unemphasized base 64 colours; emphasis banks
    /// `1..=7` are derived deterministically using integer Q8 attenuation (`191 / 256`)
    /// on non-emphasized channels (or all three channels when all three bits are set),
    /// leaving columns `$xE` and `$xF` unattenuated.
    ///
    /// A 1,536-byte file supplies all 512 RGB888 entries verbatim, ordered by
    /// `((emphasis_rgb & 0x07) << 6) | (color6 & 0x3f)`.
    ///
    /// # Errors
    /// Returns [`NesPalError::InvalidLength`] if `bytes.len()` is neither `192` nor `1,536`.
    pub fn from_pal_bytes(bytes: &[u8]) -> Result<Self, NesPalError> {
        let mut entries = Box::new([[0u8; 3]; PAL_EXPANDED_ENTRIES]);
        match bytes.len() {
            PAL_BASE_BYTES => {
                for (index, chunk) in bytes.chunks_exact(3).enumerate() {
                    let base = [chunk[0], chunk[1], chunk[2]];
                    entries[index] = base;
                    let col = index & 0x0f;
                    for emph in 1..8usize {
                        let slot = (emph << 6) | index;
                        entries[slot] = if col >= 0x0e {
                            base
                        } else {
                            attenuate_rgb(base, emph)
                        };
                    }
                }
                Ok(Self {
                    entries,
                    has_explicit_emphasis: false,
                })
            }
            PAL_EXPANDED_BYTES => {
                for (slot, chunk) in entries.iter_mut().zip(bytes.chunks_exact(3)) {
                    *slot = [chunk[0], chunk[1], chunk[2]];
                }
                Ok(Self {
                    entries,
                    has_explicit_emphasis: true,
                })
            }
            actual => Err(NesPalError::InvalidLength { actual }),
        }
    }

    /// Whether the palette was loaded from a 1,536-byte `.pal` file carrying
    /// explicit emphasis banks (`true`) or expanded from a 192-byte file (`false`).
    #[must_use]
    pub const fn has_explicit_emphasis(&self) -> bool {
        self.has_explicit_emphasis
    }

    /// Look up the RGB888 colour for `(color6, emphasis_rgb)`.
    #[must_use]
    pub fn lookup(&self, color6: u8, emphasis_rgb: u8) -> [u8; 3] {
        self.entries[table_index(color6, emphasis_rgb)]
    }

    /// Borrow all 512 emphasis-expanded RGB888 entries.
    #[must_use]
    pub fn entries(&self) -> &[[u8; 3]; PAL_EXPANDED_ENTRIES] {
        &self.entries
    }
}

/// Active NES presentation palette downstream of canonical `NESV` v1 video.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NesPalette {
    /// Built-in signal-synthesized default palette.
    Default {
        version: NesPaletteVersion,
        standard: NesPaletteStandard,
    },
    /// User-imported `.pal` palette.
    Custom(NesCustomPalette),
}

impl Default for NesPalette {
    fn default() -> Self {
        Self::default_ntsc()
    }
}

impl NesPalette {
    /// Built-in `V1` NTSC (`RP2C02G`) palette.
    #[must_use]
    pub const fn default_ntsc() -> Self {
        Self::Default {
            version: NesPaletteVersion::V1,
            standard: NesPaletteStandard::Ntsc,
        }
    }

    /// Built-in `V1` PAL (`RP2C07` / `UA6538`) palette.
    #[must_use]
    pub const fn default_pal() -> Self {
        Self::Default {
            version: NesPaletteVersion::V1,
            standard: NesPaletteStandard::Pal,
        }
    }

    /// Built-in `V1` palette matching `revision`.
    #[must_use]
    pub const fn default_for_revision(revision: PpuRevision) -> Self {
        Self::Default {
            version: NesPaletteVersion::V1,
            standard: NesPaletteStandard::from_revision(revision),
        }
    }

    /// Import a 192-byte or 1,536-byte `.pal` file into a custom presentation palette.
    ///
    /// # Errors
    /// Returns [`NesPalError::InvalidLength`] when `bytes.len()` is not `192` or `1,536`.
    pub fn from_pal_bytes(bytes: &[u8]) -> Result<Self, NesPalError> {
        NesCustomPalette::from_pal_bytes(bytes).map(Self::Custom)
    }

    /// Borrow the full 512-entry emphasis-expanded RGB888 table.
    #[must_use]
    pub fn table(&self) -> &[[u8; 3]; PAL_EXPANDED_ENTRIES] {
        match self {
            Self::Default { version, standard } => builtin_table(*version, *standard),
            Self::Custom(custom) => custom.entries(),
        }
    }

    /// Look up the RGB888 triplet for `(color6, emphasis_rgb)`.
    #[must_use]
    pub fn lookup(&self, color6: u8, emphasis_rgb: u8) -> [u8; 3] {
        self.table()[table_index(color6, emphasis_rgb)]
    }

    /// Look up the colour packed as `0x00RRGGBB` (`XRGB8888` value).
    #[must_use]
    pub fn lookup_xrgb8888(&self, color6: u8, emphasis_rgb: u8) -> u32 {
        let [r, g, b] = self.lookup(color6, emphasis_rgb);
        u32::from_be_bytes([0, r, g, b])
    }
}

#[must_use]
const fn builtin_table(
    version: NesPaletteVersion,
    standard: NesPaletteStandard,
) -> &'static [[u8; 3]; PAL_EXPANDED_ENTRIES] {
    match (version, standard) {
        (NesPaletteVersion::V1, NesPaletteStandard::Ntsc) => &NTSC_V1,
        (NesPaletteVersion::V1, NesPaletteStandard::Pal) => &PAL_V1,
    }
}

#[must_use]
fn table_index(color6: u8, emphasis_rgb: u8) -> usize {
    (usize::from(emphasis_rgb & 0x07) << 6) | usize::from(color6 & 0x3f)
}

#[must_use]
fn scale_channel(channel: u8) -> u8 {
    let scaled = (u16::from(channel) * CUSTOM_EMPHASIS_ATTEN_Q8 + 128) >> 8;
    u8::try_from(scaled).unwrap_or(u8::MAX)
}

#[must_use]
fn attenuate_rgb(rgb: [u8; 3], emphasis_rgb: usize) -> [u8; 3] {
    if emphasis_rgb == 0b111 {
        return [
            scale_channel(rgb[0]),
            scale_channel(rgb[1]),
            scale_channel(rgb[2]),
        ];
    }
    let r = if (emphasis_rgb & 0b001) != 0 {
        rgb[0]
    } else {
        scale_channel(rgb[0])
    };
    let g = if (emphasis_rgb & 0b010) != 0 {
        rgb[1]
    } else {
        scale_channel(rgb[1])
    };
    let b = if (emphasis_rgb & 0b100) != 0 {
        rgb[2]
    } else {
        scale_channel(rgb[2])
    };
    [r, g, b]
}
