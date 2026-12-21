// SPDX-License-Identifier: MPL-2.0
//! Game Boy PPU register masks, silicon profile seam, bus trait, and live-write latches.

use top_bus::av::{PixelCode, SourceId};
use top_state::Pod;

/// `LCDC` (`$FF40`) bit masks.
pub const LCDC_ENABLE: u8 = 0x80;
pub const LCDC_WIN_MAP: u8 = 0x40;
pub const LCDC_WIN_ENABLE: u8 = 0x20;
pub const LCDC_TILE_UNSIGNED: u8 = 0x10;
pub const LCDC_BG_MAP: u8 = 0x08;
pub const LCDC_OBJ_TALL: u8 = 0x04;
pub const LCDC_OBJ_ENABLE: u8 = 0x02;
pub const LCDC_BG_ENABLE: u8 = 0x01;

/// `STAT` (`$FF41`) writable interrupt-enable masks.
pub const STAT_LYC_INT: u8 = 0x40;
pub const STAT_OAM_INT: u8 = 0x20;
pub const STAT_VBLANK_INT: u8 = 0x10;
pub const STAT_HBLANK_INT: u8 = 0x08;
pub const STAT_ENABLE_MASK: u8 = 0x78;

/// Canonical `LcdBlanked` pixel code on `SourceId::GbPpu` (ADR-0025 §4, R-PPU §11).
///
/// Carries `PixelCode::SOURCE_BLANK`, making it strictly distinct in `VID2`
/// digests from drawn DMG shade 0 (`dmg_shade_pixel(0)`) and CGB RGB555 `$7FFF`.
pub const GB_PIXEL_BLANK: PixelCode =
    PixelCode(PixelCode::SOURCE_BLANK | SourceId::GbPpu.pixel_tag());

/// Canonical DMG/MGB 2-bit shade (`0..=3`) after `BGP`/`OBP` lookup (R-PPU §11).
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn dmg_shade_pixel(shade: u8) -> PixelCode {
    PixelCode(SourceId::GbPpu.pixel_tag() | ((shade & 0x03) as u32))
}

/// Canonical CGB/AGB 15-bit RGB555 pixel after `CRAM` lookup (seam for `#795` CGB1).
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn cgb_rgb555_pixel(rgb555: u16) -> PixelCode {
    PixelCode(SourceId::GbPpu.pixel_tag() | (1 << 16) | ((rgb555 & 0x7fff) as u32))
}

/// Physical Game Boy PPU silicon profile (R-PPU §12, ADR-0025 §1).
///
/// Discriminants mirror `GbProfile` so CGB1 (`#795`) and SGB (`#951`) plug
/// directly into the same PPU state schema without breaking `GBPP` v1 identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum PpuModel {
    Dmg0 = 0,
    DmgA = 1,
    DmgB = 2,
    DmgC = 3,
    Mgb = 4,
    Cgb0 = 5,
    CgbA = 6,
    CgbB = 7,
    CgbC = 8,
    CgbD = 9,
    CgbE = 10,
    Agb = 11,
    Sgb = 12,
    Sgb2 = 13,
}

impl PpuModel {
    /// Monochrome DMG-family silicon (DMG 0/A/B/C, MGB, SGB, SGB2).
    #[must_use]
    pub const fn is_dmg_family(self) -> bool {
        matches!(
            self,
            Self::Dmg0 | Self::DmgA | Self::DmgB | Self::DmgC | Self::Mgb | Self::Sgb | Self::Sgb2
        )
    }

    /// Colour-family silicon (CGB 0–E and AGB compatibility host).
    #[must_use]
    pub const fn is_color_family(self) -> bool {
        !self.is_dmg_family()
    }

    /// Game Boy Pocket (`CPU MGB`) silicon.
    #[must_use]
    pub const fn is_mgb(self) -> bool {
        matches!(self, Self::Mgb)
    }

    /// Late colour silicon (`CGB-D`, `CGB-E`, `AGB`) with latched `SCY` and later LY/OAM edges.
    #[must_use]
    pub const fn is_late_color(self) -> bool {
        matches!(self, Self::CgbD | Self::CgbE | Self::Agb)
    }

    /// DMG-family silicon samples OAM Y/X at the end of its two-dot slot; CGB at the start (R-PPU §1).
    #[must_use]
    pub const fn samples_oam_at_slot_end(self) -> bool {
        self.is_dmg_family()
    }

    /// Late colour silicon latches `SCY` at map fetch rather than resampling per plane (R-PPU §4).
    #[must_use]
    pub const fn latches_scy_at_map(self) -> bool {
        self.is_late_color()
    }

    /// DMG-family `STAT` writes transiently pulse all interrupt enables (R-PPU §5).
    #[must_use]
    pub const fn has_dmg_stat_bug(self) -> bool {
        self.is_dmg_family()
    }

    /// DMG-family silicon spends one additional startup dot after LCD enable (R-PPU §6).
    #[must_use]
    pub const fn has_dmg_startup_dot(self) -> bool {
        self.is_dmg_family()
    }

    /// Through `CGB-C` at normal speed, `STAT.2` clears while the LY comparator is unavailable (R-PPU §5).
    #[must_use]
    pub const fn clears_lyc_when_unavailable(self, double_speed: bool) -> bool {
        !double_speed && !self.is_late_color()
    }
}

/// Memory-access seam provided by the owning board for PPU VRAM and OAM fetches (R-PPU §10).
///
/// The board evaluates `ppu_access` at the current arbitration strobe before
/// touching backing RAM so OAM/VRAM DMA contention is resolved identically in
/// Play, Inspect, and standalone unit tests.
pub trait PpuBus {
    /// Read one VRAM byte at `addr` (`0x8000..=0x9fff`) in `bank` (`0` on DMG, `0..=1` on CGB).
    fn read_vram(&self, bank: u8, addr: u16) -> u8;

    /// Read one OAM byte at `index` (`0..160`, corresponding to `$FE00 + index`).
    fn read_oam(&self, index: u8) -> u8;
}

/// Simple slice-backed [`PpuBus`] for standalone chip tests without DMA contention.
pub struct SlicePpuBus<'a> {
    pub vram: &'a [u8],
    pub oam: &'a [u8],
}

impl PpuBus for SlicePpuBus<'_> {
    fn read_vram(&self, bank: u8, addr: u16) -> u8 {
        let offset = usize::from(addr & 0x1fff);
        let bank_base = if (bank & 1) != 0 && self.vram.len() >= 0x4000 {
            0x2000
        } else {
            0
        };
        self.vram.get(bank_base + offset).copied().unwrap_or(0xff)
    }

    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).copied().unwrap_or(0xff)
    }
}

/// CGB/AGB extension state carried in `GBPP` v2 (zero DMG runtime overhead).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent CGB mode, speed, priority and boot lock latches"
)]
pub struct CgbSeam {
    /// True when executing in native CGB software mode (`KEY0` unlocked/native).
    #[id(1)]
    pub cgb_native: bool,
    /// True when `KEY1` double speed is active (always false on DMG/MGB).
    #[id(2)]
    pub double_speed: bool,
    /// Effective OBJ priority order: `true` = coordinate X order (DMG / `OPRI.0 = 1`), `false` = OAM index order.
    #[id(3)]
    pub opri_coord: bool,
    /// CPU-selected VRAM bank (`$FF4F`, bit 0; always 0 on DMG/MGB).
    #[id(4)]
    pub vbk: u8,
    /// Background palette index register (`$FF68`, bit 7 auto-increment, bits 5:0 index).
    #[id(5)]
    pub bcps: u8,
    /// Object palette index register (`$FF6A`, bit 7 auto-increment, bits 5:0 index).
    #[id(6)]
    pub ocps: u8,
    /// Readable `$FF6C` (`OPRI`) bit 0 latch (may diverge from `opri_coord` after native boot).
    #[id(7)]
    pub opri_reg: bool,
    /// Stored `$FF4C` (`KEY0`) boot latch (bit 2/3 selects compat; bit 3 keeps `OPRI` writable).
    #[id(8)]
    pub key0: u8,
    /// True once `$FF50` bit 0 locks out boot-only CGB registers (`KEY0`, compat `CRAM`, `OPRI`).
    #[id(9)]
    pub boot_locked: bool,
    /// 64-byte BG colour palette RAM (8 palettes × 4 little-endian RGB555 colours).
    #[id(10)]
    pub bg_cram: [u8; 64],
    /// 64-byte OBJ colour palette RAM (8 palettes × 4 little-endian RGB555 colours).
    #[id(11)]
    pub obj_cram: [u8; 64],
}

impl CgbSeam {
    /// Default power-on CGB state for `model` (native mode at reset on colour silicon, R-SYS §4).
    #[must_use]
    pub const fn for_model(model: PpuModel) -> Self {
        Self {
            cgb_native: model.is_color_family(),
            double_speed: false,
            opri_coord: model.is_dmg_family(),
            vbk: 0,
            bcps: 0,
            ocps: 0,
            opri_reg: model.is_dmg_family(),
            key0: 0,
            boot_locked: false,
            bg_cram: [0; 64],
            obj_cram: [0; 64],
        }
    }

    /// Read one 15-bit RGB555 entry from BG CRAM (`palette` 0..8, `color` 0..4).
    #[must_use]
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn bg_color(&self, palette: u8, color: u8) -> u16 {
        let off = (((palette & 0x07) as usize) * 4 + ((color & 0x03) as usize)) * 2;
        u16::from_le_bytes([self.bg_cram[off], self.bg_cram[off + 1]]) & 0x7fff
    }

    /// Read one 15-bit RGB555 entry from OBJ CRAM (`palette` 0..8, `color` 0..4).
    #[must_use]
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn obj_color(&self, palette: u8, color: u8) -> u16 {
        let off = (((palette & 0x07) as usize) * 4 + ((color & 0x03) as usize)) * 2;
        u16::from_le_bytes([self.obj_cram[off], self.obj_cram[off + 1]]) & 0x7fff
    }

    /// Populate one 4-colour BG CRAM palette from 15-bit RGB555 entries.
    pub fn set_bg_palette(&mut self, palette: u8, colors: [u16; 4]) {
        let base = usize::from(palette & 0x07) * 8;
        for (i, rgb) in colors.into_iter().enumerate() {
            let [lo, hi] = (rgb & 0x7fff).to_le_bytes();
            self.bg_cram[base + i * 2] = lo;
            self.bg_cram[base + i * 2 + 1] = hi;
        }
    }

    /// Populate one 4-colour OBJ CRAM palette from 15-bit RGB555 entries.
    pub fn set_obj_palette(&mut self, palette: u8, colors: [u16; 4]) {
        let base = usize::from(palette & 0x07) * 8;
        for (i, rgb) in colors.into_iter().enumerate() {
            let [lo, hi] = (rgb & 0x7fff).to_le_bytes();
            self.obj_cram[base + i * 2] = lo;
            self.obj_cram[base + i * 2 + 1] = hi;
        }
    }

    /// Fill all eight BG palettes with white (`$7FFF`, native CGB boot handover state).
    pub fn fill_bg_white(&mut self) {
        for pal in 0u8..8 {
            self.set_bg_palette(pal, [0x7fff; 4]);
        }
    }

    /// Validate invariants against physical `model`.
    #[must_use]
    pub const fn valid(self, model: PpuModel) -> bool {
        if self.vbk > 1 || (self.bcps & 0x40) != 0 || (self.ocps & 0x40) != 0 {
            return false;
        }
        if model.is_dmg_family() {
            !self.cgb_native
                && !self.double_speed
                && self.opri_coord
                && self.opri_reg
                && self.vbk == 0
                && self.bcps == 0
                && self.ocps == 0
                && self.key0 == 0
                && !self.boot_locked
        } else {
            true
        }
    }
}

/// One-dot transient write latches modelling DMG/CGB mid-mode-3 register write edges (R-PPU §§4–5).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct TransientGlitches {
    #[id(1)]
    pub bgp_prev: u8,
    #[id(2)]
    pub bgp_ticks: u8,
    #[id(3)]
    pub obp0_prev: u8,
    #[id(4)]
    pub obp0_ticks: u8,
    #[id(5)]
    pub obp1_prev: u8,
    #[id(6)]
    pub obp1_ticks: u8,
    #[id(7)]
    pub lcdc_prev: u8,
    #[id(8)]
    pub lcdc_ticks: u8,
    #[id(9)]
    pub wx_inhibit_ticks: u8,
    #[id(10)]
    pub dmg_stat_bug_ticks: u8,
    #[id(11)]
    pub stat_suppress_oam_bug: bool,
    #[id(12)]
    pub cgb_stat_prev: u8,
    #[id(13)]
    pub cgb_stat_ticks: u8,
}

impl TransientGlitches {
    /// Idle transient state with no active write glitches.
    #[must_use]
    pub const fn clear() -> Self {
        Self {
            bgp_prev: 0,
            bgp_ticks: 0,
            obp0_prev: 0,
            obp0_ticks: 0,
            obp1_prev: 0,
            obp1_ticks: 0,
            lcdc_prev: 0,
            lcdc_ticks: 0,
            wx_inhibit_ticks: 0,
            dmg_stat_bug_ticks: 0,
            stat_suppress_oam_bug: false,
            cgb_stat_prev: 0,
            cgb_stat_ticks: 0,
        }
    }

    /// Effective `BGP` at pixel pop (old OR new for 1 dot on DMG, R-PPU §4).
    #[must_use]
    pub const fn effective_bgp(&self, bgp: u8, is_dmg: bool) -> u8 {
        if is_dmg && self.bgp_ticks > 0 {
            bgp | self.bgp_prev
        } else {
            bgp
        }
    }

    /// Effective `OBP0` at pixel pop (old OR new for 1 dot on DMG, R-PPU §4).
    #[must_use]
    pub const fn effective_obp0(&self, obp0: u8, is_dmg: bool) -> u8 {
        if is_dmg && self.obp0_ticks > 0 {
            obp0 | self.obp0_prev
        } else {
            obp0
        }
    }

    /// Effective `OBP1` at pixel pop (old OR new for 1 dot on DMG, R-PPU §4).
    #[must_use]
    pub const fn effective_obp1(&self, obp1: u8, is_dmg: bool) -> u8 {
        if is_dmg && self.obp1_ticks > 0 {
            obp1 | self.obp1_prev
        } else {
            obp1
        }
    }

    /// Effective `LCDC.0` at pixel pop (old OR new for 1 dot on DMG, R-PPU §4).
    #[must_use]
    pub const fn effective_lcdc0(&self, lcdc: u8, is_dmg: bool) -> bool {
        if is_dmg && self.lcdc_ticks > 0 {
            ((lcdc | self.lcdc_prev) & LCDC_BG_ENABLE) != 0
        } else {
            (lcdc & LCDC_BG_ENABLE) != 0
        }
    }

    /// True when all transient write-glitch counters and flags are idle.
    #[inline]
    #[must_use]
    pub const fn is_clear(&self) -> bool {
        (self.bgp_ticks
            | self.obp0_ticks
            | self.obp1_ticks
            | self.lcdc_ticks
            | self.wx_inhibit_ticks
            | self.dmg_stat_bug_ticks
            | self.cgb_stat_ticks)
            == 0
            && !self.stat_suppress_oam_bug
    }

    /// Advance all 1-dot write glitch counters by one PPU dot.
    /// Returns `true` if a CGB retained-enable STAT transient just expired.
    #[inline]
    pub const fn tick_dot(&mut self) -> bool {
        if self.is_clear() {
            return false;
        }
        self.bgp_ticks = self.bgp_ticks.saturating_sub(1);
        self.obp0_ticks = self.obp0_ticks.saturating_sub(1);
        self.obp1_ticks = self.obp1_ticks.saturating_sub(1);
        self.lcdc_ticks = self.lcdc_ticks.saturating_sub(1);
        self.wx_inhibit_ticks = self.wx_inhibit_ticks.saturating_sub(1);
        self.dmg_stat_bug_ticks = self.dmg_stat_bug_ticks.saturating_sub(1);
        if self.dmg_stat_bug_ticks == 0 {
            self.stat_suppress_oam_bug = false;
        }
        let had_cgb_stat = self.cgb_stat_ticks > 0;
        self.cgb_stat_ticks = self.cgb_stat_ticks.saturating_sub(1);
        had_cgb_stat && self.cgb_stat_ticks == 0
    }

    /// Validate all transient counters for savestate restore.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.bgp_ticks <= 2
            && self.obp0_ticks <= 2
            && self.obp1_ticks <= 2
            && self.lcdc_ticks <= 2
            && self.wx_inhibit_ticks <= 2
            && self.dmg_stat_bug_ticks <= 2
            && self.cgb_stat_ticks <= 2
            && (self.cgb_stat_prev & !STAT_ENABLE_MASK) == 0
    }
}
