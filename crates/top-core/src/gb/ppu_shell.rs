// SPDX-License-Identifier: MPL-2.0
//! Provisional DMG/MGB PPU timing shell for `#782` (I-GB-CORE1).
//!
//! Provides fixed provisional mode durations (80/172/204 dots per visible line,
//! 154 lines × 456 dots), `VBlank` line-144 entry, `LY`/`LYC` comparison, `STAT`
//! OR-gate IRQ blocking, the DMG `STAT`-write transient bug, LCD off/on with
//! suppressed first frame, and canonical `LcdBlanked` vs 2-bit shade output.
//!
//! Designed behind a clean board-facing boundary so `#786` (I-GB-PPU1) swaps in
//! the full `top-gb-ppu` pixel-FIFO raster without churning `board.rs` or the
//! ADR-0025 §4 frame-cut detector. Fine `LY` exposure/report delays (`+2`/`+3`/`+4`
//! dots), `VBlank` `IF.0` assertion at line `144 + 5` dots, and line-153 dots `0–1`
//! reporting `152` are intentionally deferred to `#786` PPU1. Launch still refuses
//! `GameBoy`/`GameBoyColor` until SESSION/DESK (`#798`/`#817`), so no `HackId`
//! entry is registered here.

use core::ops::{Deref, DerefMut};

pub use top_gb_ppu::{
    GB_PIXEL_BLANK, GbPpu, OamCorruptionKind, PpuBus, PpuModel, cgb_rgb555_pixel, dmg_shade_pixel,
};

use crate::gb::board::GbProfile;

/// Map board-level [`GbProfile`] onto the chip-crate [`PpuModel`].
#[must_use]
pub const fn profile_to_ppu_model(profile: GbProfile) -> PpuModel {
    match profile {
        GbProfile::Dmg0 => PpuModel::Dmg0,
        GbProfile::DmgA => PpuModel::DmgA,
        GbProfile::DmgB => PpuModel::DmgB,
        GbProfile::DmgC => PpuModel::DmgC,
        GbProfile::Mgb => PpuModel::Mgb,
        GbProfile::Cgb0 => PpuModel::Cgb0,
        GbProfile::CgbA => PpuModel::CgbA,
        GbProfile::CgbB => PpuModel::CgbB,
        GbProfile::CgbC => PpuModel::CgbC,
        GbProfile::CgbD => PpuModel::CgbD,
        GbProfile::CgbE => PpuModel::CgbE,
        GbProfile::Agb => PpuModel::Agb,
        GbProfile::Sgb => PpuModel::Sgb,
        GbProfile::Sgb2 => PpuModel::Sgb2,
    }
}

/// Thin compatibility wrapper delegating legacy shell tests onto [`GbPpu`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbPpuShellState {
    inner: GbPpu,
}

impl GbPpuShellState {
    /// Cold power-on DMG-B PPU state.
    #[must_use]
    pub const fn cold(obp0: u8, obp1: u8) -> Self {
        Self {
            inner: GbPpu::cold(PpuModel::DmgB, obp0, obp1),
        }
    }

    /// Deterministic post-boot handover DMG-B PPU state.
    #[must_use]
    pub const fn handover(
        lcdc: u8,
        stat_enable: u8,
        line: u8,
        dot: u16,
        lyc: u8,
        bgp: u8,
        obp: [u8; 2],
    ) -> Self {
        Self {
            inner: GbPpu::handover(PpuModel::DmgB, lcdc, stat_enable, line, dot, lyc, bgp, obp),
        }
    }

    /// Write `$FF41` (`STAT`) using the given physical `profile`.
    pub const fn write_stat(&mut self, value: u8, profile: GbProfile) {
        self.inner.model = profile_to_ppu_model(profile);
        self.inner.write_stat(value);
    }

    /// Flush pending `VBlank` and STAT interrupt edges.
    pub const fn flush_irqs(&mut self) -> (bool, bool) {
        self.inner.flush_irqs()
    }
}

impl Deref for GbPpuShellState {
    type Target = GbPpu;

    fn deref(&self) -> &GbPpu {
        &self.inner
    }
}

impl DerefMut for GbPpuShellState {
    fn deref_mut(&mut self) -> &mut GbPpu {
        &mut self.inner
    }
}
