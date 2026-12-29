// SPDX-License-Identifier: MPL-2.0
//! # Wave RAM geometry
//!
//! ## Overview
//!
//! The Yamaha AICA exposes a 23-bit wave RAM address space covering up to
//! 8 MiB (`0000_0000..=007F_FFFF`). The Sega Dreamcast populates 2 MiB of
//! SDRAM (`0000_0000..=001F_FFFF`), whereas Sega NAOMI and NAOMI 2 populate
//! the full 8 MiB (`0000_0000..=007F_FFFF`). Official \[5] §4.2.2,
//! single-source \[7]\[8].
//!
//! [`WaveRamGeometry`] represents the physical board population so ARM7DI
//! address decode, SH-4 host access, AICA internal DMA, voice sample fetch
//! and DSP ring buffer accesses wrap consistently to the fitted memory.
//!
//! ## Physical populations
//!
//! | Constant | Size | Wrap mask | Systems |
//! |---|---|---|---|
//! | [`WaveRamGeometry::DREAMCAST`] | 2 MiB (`0020_0000`) | `001F_FFFF` | Dreamcast (official \[5] §4.2.2) |
//! | [`WaveRamGeometry::NAOMI`] | 8 MiB (`0080_0000`) | `007F_FFFF` | NAOMI, NAOMI 2 (single-source \[7]\[8]) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Physical population versus `MEM8MB`.** Register `2800` bit 9 selects
//!    the chip's 8 MiB memory mode, which is stored in [`crate::CommonRegs`]
//!    separately from [`WaveRamGeometry`]. The physical population governs
//!    address wrapping regardless of what software writes to `2800`.
//!    Single-source \[7]\[8].
//! 2. **Host aperture.** On both Dreamcast and NAOMI the SH-4 wave RAM window
//!    starts at physical `0080_0000` and spans up to [`WAVE_RAM_APERTURE`]
//!    (8 MiB, `0080_0000..=00FF_FFFF`). [`WaveRamGeometry::decode_host_strict`]
//!    enforces the populated size while [`WaveRamGeometry::decode_host_mirrored`]
//!    folds offsets inside the 8 MiB aperture onto the fitted RAM.
//!    Official \[5] §4.2.2, single-source \[7]\[8].
//!
//! ## Known unknowns
//!
//! U-5251 (bus holes and mirroring outside the populated wave RAM on ARM7DI).
//!
//! References are those of the crate header.

/// Maximum 8 MiB wave RAM addressing aperture of the AICA chip in bytes.
pub const WAVE_RAM_APERTURE: u32 = 0x0080_0000;

/// Physical wave RAM population fitted on an AICA board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaveRamGeometry {
    /// 2 MiB (`0x0020_0000` bytes), as fitted on Sega Dreamcast.
    Mib2,
    /// 8 MiB (`0x0080_0000` bytes), as fitted on Sega NAOMI and NAOMI 2.
    Mib8,
}

impl Default for WaveRamGeometry {
    fn default() -> Self {
        Self::DREAMCAST
    }
}

impl WaveRamGeometry {
    /// Sega Dreamcast physical wave RAM population (2 MiB).
    pub const DREAMCAST: Self = Self::Mib2;
    /// Sega NAOMI and NAOMI 2 physical wave RAM population (8 MiB).
    pub const NAOMI: Self = Self::Mib8;

    /// Populated wave RAM capacity in bytes (`0x0020_0000` or `0x0080_0000`).
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Mib2 => 0x0020_0000,
            Self::Mib8 => 0x0080_0000,
        }
    }

    /// Address wrap mask (`bytes - 1`: `0x001F_FFFF` for 2 MiB, `0x007F_FFFF`
    /// for 8 MiB).
    #[must_use]
    pub const fn mask(self) -> u32 {
        self.bytes() - 1
    }

    /// Resolves a physical byte size to a supported wave RAM geometry.
    #[must_use]
    pub const fn from_bytes(bytes: u32) -> Option<Self> {
        match bytes {
            0x0020_0000 => Some(Self::Mib2),
            0x0080_0000 => Some(Self::Mib8),
            _ => None,
        }
    }

    /// Wraps a wave RAM byte address into the populated physical range.
    #[must_use]
    pub const fn wrap(self, address: u32) -> u32 {
        address & self.mask()
    }

    /// Whether `offset` lies inside the unmirrored physical wave RAM range.
    #[must_use]
    pub const fn contains(self, offset: u32) -> bool {
        offset < self.bytes()
    }

    /// Decodes a host (SH-4) byte offset relative to the wave RAM base
    /// (`0080_0000`) within the 8 MiB chip aperture, folding onto the
    /// populated RAM. Returns `None` outside `0..WAVE_RAM_APERTURE`.
    #[must_use]
    pub const fn decode_host_mirrored(self, offset: u32) -> Option<u32> {
        if offset < WAVE_RAM_APERTURE {
            Some(self.wrap(offset))
        } else {
            None
        }
    }

    /// Decodes a host (SH-4) byte offset relative to the wave RAM base
    /// (`0080_0000`) without mirroring beyond the populated capacity.
    /// Returns `None` when `offset >= self.bytes()`.
    #[must_use]
    pub const fn decode_host_strict(self, offset: u32) -> Option<u32> {
        if self.contains(offset) {
            Some(offset)
        } else {
            None
        }
    }
}
