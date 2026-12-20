// SPDX-License-Identifier: MPL-2.0
//! Provisional DMG/MGB PPU timing shell for `#782` (I-GB-CORE1).
//!
//! Provides fixed provisional mode durations (80/172/204 dots per visible line,
//! 154 lines × 456 dots), VBlank line-144 entry, `LY`/`LYC` comparison, `STAT`
//! OR-gate IRQ blocking, the DMG `STAT`-write transient bug, LCD off/on with
//! suppressed first frame, and canonical `LcdBlanked` vs 2-bit shade output.
//!
//! Designed behind a clean board-facing boundary so `#786` (I-GB-PPU1) swaps in
//! the full `top-gb-ppu` pixel-FIFO raster without churning `board.rs` or the
//! ADR-0025 §4 frame-cut detector. Fine `LY` exposure/report delays (`+2`/`+3`/`+4`
//! dots), VBlank `IF.0` assertion at line `144 + 5` dots, and line-153 dots `0–1`
//! reporting `152` are intentionally deferred to `#786` PPU1. Launch still refuses
//! `GameBoy`/`GameBoyColor` until SESSION/DESK (`#798`/`#817`), so no `HackId`
//! entry is registered here.

use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_state::{MemBlock, Pod, StateError, Stateful};
use top_time::GbTimebase;

use crate::gb::board::GbProfile;

/// Canonical `LcdBlanked` pixel code on `SourceId::GbPpu` (ADR-0025 §4).
///
/// Carries `PixelCode::SOURCE_BLANK`, making it strictly distinct in `VID2`
/// digests from drawn DMG shade 0 (`dmg_shade_pixel(0)`) and CGB RGB555 `$7FFF`.
pub const GB_PIXEL_BLANK: PixelCode =
    PixelCode(PixelCode::SOURCE_BLANK | ((SourceId::GbPpu as u32) << 24));

/// Canonical DMG/MGB 2-bit shade (`0..=3`) after `BGP`/`OBP` lookup.
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn dmg_shade_pixel(shade: u8) -> PixelCode {
    PixelCode(((SourceId::GbPpu as u32) << 24) | ((shade & 0x03) as u32))
}

/// Canonical CGB/AGB 15-bit RGB555 pixel after `CRAM` lookup (seam for `#786`/`#795`).
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn cgb_rgb555_pixel(rgb555: u16) -> PixelCode {
    PixelCode(((SourceId::GbPpu as u32) << 24) | (1 << 16) | ((rgb555 & 0x7fff) as u32))
}

/// Bit flags packed into `GbPpuShellState::flags`.
const FLAG_SUPPRESSED_FIRST_FRAME: u8 = 1 << 0;
const FLAG_FIRST_LINE_AFTER_ENABLE: u8 = 1 << 1;
const FLAG_PENDING_VBLANK_IRQ: u8 = 1 << 2;
const FLAG_PENDING_STAT_EVAL: u8 = 1 << 3;
const FLAG_PENDING_DMG_STAT_BUG: u8 = 1 << 4;
const FLAG_BLANK_SPAN_PENDING: u8 = 1 << 5;
const FLAGS_VALID_MASK: u8 = 0x3f;

/// Provisional PPU timing-shell state serialized under chunk `GBPP` v1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbPpuShellState {
    #[id(1)]
    pub lcdc: u8,
    #[id(2)]
    pub stat_enable: u8,
    #[id(3)]
    pub scy: u8,
    #[id(4)]
    pub scx: u8,
    /// Physical scanline (`0..154`) of the next dot to execute.
    #[id(5)]
    pub line: u8,
    /// Physical dot (`0..456`, or `0..448` on the first line after enable) of the next dot.
    #[id(6)]
    pub dot: u16,
    #[id(7)]
    pub lyc: u8,
    #[id(8)]
    pub bgp: u8,
    #[id(9)]
    pub obp0: u8,
    #[id(10)]
    pub obp1: u8,
    #[id(11)]
    pub wy: u8,
    #[id(12)]
    pub wx: u8,
    /// Absolute `DomainId::Gb` tick when `(line, dot)` runs, or `u64::MAX` when LCD is off.
    #[id(13)]
    pub next_dot_at: u64,
    /// Latched `LY == LYC` coincidence bit (`STAT.2`); frozen while LCD is off.
    #[id(14)]
    pub lyc_eq: bool,
    /// Combined `STAT` OR-gate interrupt line for rising-edge `IF.1` detection.
    #[id(15)]
    pub stat_wire: bool,
    /// Internal latches (suppressed first frame, first startup line, pending IRQs).
    #[id(16)]
    pub flags: u8,
}

impl GbPpuShellState {
    /// Cold power-on PPU state (LCD disabled, registers zeroed except seeded `OBP0`/`OBP1`).
    #[must_use]
    pub const fn cold(obp0: u8, obp1: u8) -> Self {
        Self {
            lcdc: 0x00,
            stat_enable: 0x00,
            scy: 0x00,
            scx: 0x00,
            line: 0,
            dot: 0,
            lyc: 0x00,
            bgp: 0x00,
            obp0,
            obp1,
            wy: 0x00,
            wx: 0x00,
            next_dot_at: u64::MAX,
            lyc_eq: false,
            stat_wire: false,
            flags: FLAG_BLANK_SPAN_PENDING,
        }
    }

    /// Deterministic post-boot handover PPU state (`LCDC = $91`, `BGP = $FC`).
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
        let lcd_on = (lcdc & 0x80) != 0;
        let visible_ly = if !lcd_on {
            0
        } else if line == 153 && dot >= 6 {
            0
        } else {
            line
        };
        let lyc_eq = lcd_on && visible_ly == lyc;
        Self {
            lcdc,
            stat_enable: stat_enable & 0x78,
            scy: 0x00,
            scx: 0x00,
            line,
            dot,
            lyc,
            bgp,
            obp0: obp[0],
            obp1: obp[1],
            wy: 0x00,
            wx: 0x00,
            next_dot_at: if lcd_on { 0 } else { u64::MAX },
            lyc_eq,
            stat_wire: false,
            flags: 0,
        }
    }

    #[must_use]
    pub const fn lcd_enabled(&self) -> bool {
        (self.lcdc & 0x80) != 0
    }

    #[must_use]
    pub const fn suppressed_first_frame(&self) -> bool {
        (self.flags & FLAG_SUPPRESSED_FIRST_FRAME) != 0
    }

    #[must_use]
    pub const fn first_line_after_enable(&self) -> bool {
        (self.flags & FLAG_FIRST_LINE_AFTER_ENABLE) != 0
    }

    #[must_use]
    pub const fn blank_span_pending(&self) -> bool {
        (self.flags & FLAG_BLANK_SPAN_PENDING) != 0
    }

    pub const fn mark_blank_span_pending(&mut self) {
        self.flags |= FLAG_BLANK_SPAN_PENDING;
    }

    pub fn emit_pending_blank_span(&mut self, at: u64, output: &mut impl FrameSink) {
        if self.blank_span_pending() {
            self.flags &= !FLAG_BLANK_SPAN_PENDING;
            output.span(
                Span {
                    raster: 0,
                    start: at,
                    period: 4,
                },
                &[GB_PIXEL_BLANK],
            );
        }
    }

    /// Total dots on the current physical scanline (448 on first startup line, 456 otherwise).
    #[must_use]
    pub const fn line_dots(&self) -> u16 {
        if self.line == 0 && self.first_line_after_enable() {
            448
        } else {
            456
        }
    }

    /// Current provisional PPU mode (`0` HBlank/off, `1` VBlank, `2` OAM search, `3` Draw).
    #[must_use]
    pub const fn physical_mode(&self) -> u8 {
        if !self.lcd_enabled() {
            return 0;
        }
        if self.line >= 144 {
            return 1;
        }
        if self.line == 0 && self.first_line_after_enable() {
            if self.dot < 78 {
                0
            } else if self.dot < 250 {
                3
            } else {
                0
            }
        } else if self.dot < 80 {
            2
        } else if self.dot < 252 {
            3
        } else {
            0
        }
    }

    /// CPU-visible `LY` (`$FF44`). On DMG/MGB line 153 wraps to `0` at dot 6 (R-PPU §5).
    #[must_use]
    pub const fn read_ly(&self) -> u8 {
        if !self.lcd_enabled() {
            0
        } else if self.line == 153 && self.dot >= 6 {
            0
        } else {
            self.line
        }
    }

    /// Live `LY` value seen by the `LYC` comparator, or `None` while unavailable (R-PPU §5).
    #[must_use]
    const fn comparator_ly(&self) -> Option<u8> {
        if !self.lcd_enabled() {
            return None;
        }
        if self.line == 153 {
            if self.dot < 6 {
                None
            } else if self.dot < 8 {
                Some(153)
            } else if self.dot < 12 {
                None
            } else {
                Some(0)
            }
        } else {
            Some(self.line)
        }
    }

    /// CPU-visible `STAT` (`$FF41`). Reports mode 0 instead of mode 2 during OAM DMA (R-PPU §5).
    #[must_use]
    pub fn read_stat(&self, oam_dma_active: bool) -> u8 {
        let mut mode = self.physical_mode();
        if oam_dma_active && mode == 2 {
            mode = 0;
        }
        0x80 | (self.stat_enable & 0x78) | (u8::from(self.lyc_eq) << 2) | (mode & 0x03)
    }

    /// Whether CPU VRAM reads are permitted by the PPU gate.
    #[must_use]
    pub const fn vram_read_open(&self) -> bool {
        !self.lcd_enabled() || self.physical_mode() != 3
    }

    /// Whether CPU VRAM writes are permitted by the PPU gate.
    #[must_use]
    pub const fn vram_write_open(&self) -> bool {
        !self.lcd_enabled() || self.physical_mode() != 3
    }

    /// Whether CPU OAM reads are permitted by the PPU gate.
    #[must_use]
    pub const fn oam_read_open(&self) -> bool {
        !self.lcd_enabled() || !matches!(self.physical_mode(), 2 | 3)
    }

    /// Whether CPU OAM writes are permitted by the PPU gate.
    #[must_use]
    pub const fn oam_write_open(&self) -> bool {
        !self.lcd_enabled() || !matches!(self.physical_mode(), 2 | 3)
    }

    /// Current DMG OAM scan row (`0..20`) during mode 2, or `None` outside mode 2.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, reason = "dot < 80 so dot / 4 < 20")]
    pub const fn oam_scan_row(&self) -> Option<u8> {
        if self.lcd_enabled() && self.physical_mode() == 2 && self.dot < 80 {
            Some((self.dot / 4) as u8)
        } else {
            None
        }
    }

    /// True strictly before executing dot 0 of physical line 144 at `at` (ADR-0025 §4).
    #[must_use]
    pub const fn is_real_vblank_cut(&self, at: u64) -> bool {
        self.lcd_enabled() && self.line == 144 && self.dot == 0 && self.next_dot_at == at
    }

    /// Predict the next physical `(line 144, dot 0)` tick strictly greater than `frame_start`,
    /// assuming no future `LCDC` writes (pure query for `next_frame_cut`).
    #[must_use]
    pub fn predict_real_vblank_tick(&self, frame_start: u64) -> Option<u64> {
        if !self.lcd_enabled() || self.next_dot_at == u64::MAX {
            return None;
        }
        let dots_to_144: u64 =
            if self.line == 144 && self.dot == 0 && self.next_dot_at > frame_start {
                0
            } else if self.line < 144 {
                let cur_rem = u64::from(self.line_dots() - self.dot);
                let full_lines = u64::from(143 - self.line);
                cur_rem + full_lines * 456
            } else {
                let cur_rem = u64::from(456 - self.dot);
                let vblank_rem = u64::from(153 - self.line);
                cur_rem + (vblank_rem + 144) * 456
            };
        Some(
            self.next_dot_at
                .saturating_add(dots_to_144.saturating_mul(GbTimebase::DOT)),
        )
    }

    /// Step one physical PPU dot at `at` (ADR-0025 §3.2 step 1).
    pub fn step_dot(&mut self, at: u64, vram: &[u8], output: &mut impl FrameSink) {
        if !self.lcd_enabled() || self.next_dot_at != at {
            return;
        }

        // Physical entry to line 144 raises VBlank IF.0 (published in step 3)
        // and ends first-frame suppression after the suppressed picture completes.
        if self.line == 144 && self.dot == 0 {
            self.flags |= FLAG_PENDING_VBLANK_IRQ | FLAG_PENDING_STAT_EVAL;
            self.flags &= !FLAG_SUPPRESSED_FIRST_FRAME;
        }

        // Emit one canonical pixel per visible active dot so split runs coalesce identically.
        if self.line < 144 {
            let start_dot = if self.line == 0 && self.first_line_after_enable() {
                78
            } else {
                80
            };
            if self.dot >= start_dot && self.dot < start_dot + 160 {
                let x = self.dot - start_dot;
                let pixel = if self.suppressed_first_frame() {
                    GB_PIXEL_BLANK
                } else {
                    self.sample_dmg_bg_pixel(x, vram)
                };
                output.span(
                    Span {
                        raster: u16::from(self.line),
                        start: at,
                        period: 4,
                    },
                    &[pixel],
                );
            }
        }

        // Flag STAT / comparator re-evaluation at mode edges and line-153 phases.
        let prev_mode = self.physical_mode();
        let line_len = self.line_dots();
        self.dot += 1;
        if self.dot >= line_len {
            self.dot = 0;
            if self.line == 0 {
                self.flags &= !FLAG_FIRST_LINE_AFTER_ENABLE;
            }
            self.line += 1;
            if self.line >= 154 {
                self.line = 0;
            }
            self.flags |= FLAG_PENDING_STAT_EVAL;
        } else if self.physical_mode() != prev_mode
            || (self.line == 153 && matches!(self.dot, 6 | 8 | 12))
        {
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }

        self.next_dot_at = at.saturating_add(GbTimebase::DOT);
    }

    /// Write `$FF40` (`LCDC`). Returns `Some(true)` on LCD-on, `Some(false)` on LCD-off.
    pub fn write_lcdc(&mut self, value: u8, at: u64, output: &mut impl FrameSink) -> Option<bool> {
        let was_on = self.lcd_enabled();
        let now_on = (value & 0x80) != 0;
        self.lcdc = value;
        if was_on && !now_on {
            let raster = u16::from(self.line.min(143));
            self.line = 0;
            self.dot = 0;
            self.next_dot_at = u64::MAX;
            self.stat_wire = false;
            self.flags = 0;
            // Blank output begins immediately at the LCD-off strobe (ADR-0025 §4).
            output.span(
                Span {
                    raster,
                    start: at,
                    period: 4,
                },
                &[GB_PIXEL_BLANK],
            );
            Some(false)
        } else if !was_on && now_on {
            self.line = 0;
            self.dot = 0;
            // First startup dot begins at the next dot boundary (`at + 4`), keeping
            // the event timeline strictly monotone; first line is 448 dots, and the
            // first restarted picture is suppressed (`LcdBlanked`).
            self.next_dot_at = at.saturating_add(GbTimebase::DOT);
            self.lyc_eq = self.lyc == 0;
            self.stat_wire = false;
            self.flags =
                FLAG_SUPPRESSED_FIRST_FRAME | FLAG_FIRST_LINE_AFTER_ENABLE | FLAG_PENDING_STAT_EVAL;
            Some(true)
        } else {
            None
        }
    }

    /// Write `$FF41` (`STAT`). Stages the DMG transient all-enabled pulse on DMG/MGB.
    pub const fn write_stat(&mut self, value: u8, profile: GbProfile) {
        self.stat_enable = value & 0x78;
        if self.lcd_enabled() {
            self.flags |= FLAG_PENDING_STAT_EVAL;
            if profile.is_dmg_family() {
                self.flags |= FLAG_PENDING_DMG_STAT_BUG;
            }
        }
    }

    /// Write `$FF45` (`LYC`). Schedules comparator re-evaluation in step 3.
    pub const fn write_lyc(&mut self, value: u8) {
        self.lyc = value;
        if self.lcd_enabled() {
            self.flags |= FLAG_PENDING_STAT_EVAL;
        }
    }

    /// Flush pending VBlank (`IF.0`) and `STAT` (`IF.1`) interrupt edges (ADR-0025 §3.2 step 3).
    pub const fn flush_irqs(&mut self) -> (bool, bool) {
        let vblank_irq = (self.flags & FLAG_PENDING_VBLANK_IRQ) != 0;
        let eval_stat = (self.flags & FLAG_PENDING_STAT_EVAL) != 0;
        let dmg_bug = (self.flags & FLAG_PENDING_DMG_STAT_BUG) != 0;
        self.flags &=
            !(FLAG_PENDING_VBLANK_IRQ | FLAG_PENDING_STAT_EVAL | FLAG_PENDING_DMG_STAT_BUG);

        if !self.lcd_enabled() {
            return (false, false);
        }

        if eval_stat {
            self.lyc_eq = match self.comparator_ly() {
                Some(ly) => ly == self.lyc,
                None => false,
            };
        }

        let mut stat_irq = false;
        if eval_stat || dmg_bug {
            let mode = self.physical_mode();
            let old_wire = self.stat_wire;
            if dmg_bug {
                let any_active = mode == 0 || mode == 1 || mode == 2 || self.lyc_eq;
                if !old_wire && any_active {
                    stat_irq = true;
                }
            }
            let new_wire = ((self.stat_enable & 0x08) != 0 && mode == 0)
                || ((self.stat_enable & 0x10) != 0 && mode == 1)
                || ((self.stat_enable & 0x20) != 0 && mode == 2)
                || ((self.stat_enable & 0x40) != 0 && self.lyc_eq);
            if !old_wire && new_wire {
                stat_irq = true;
            }
            self.stat_wire = new_wire;
        }
        (vblank_irq, stat_irq)
    }

    fn sample_dmg_bg_pixel(&self, x: u16, vram: &[u8]) -> PixelCode {
        if (self.lcdc & 0x01) == 0 {
            return dmg_shade_pixel(self.bgp & 0x03);
        }
        let px = (x.to_le_bytes()[0]).wrapping_add(self.scx);
        let py = self.line.wrapping_add(self.scy);
        let map_base: usize = if (self.lcdc & 0x08) != 0 {
            0x1c00
        } else {
            0x1800
        };
        let tile_col = usize::from(px >> 3);
        let tile_row = usize::from(py >> 3);
        let tile_index = vram
            .get(map_base + tile_row * 32 + tile_col)
            .copied()
            .unwrap_or(0);
        let tile_addr: usize = if (self.lcdc & 0x10) != 0 {
            usize::from(tile_index) * 16
        } else {
            let signed = i16::from(i8::from_ne_bytes([tile_index]));
            usize::try_from(0x1000_i32 + i32::from(signed) * 16).unwrap_or(0)
        };
        let row_offset = usize::from(py & 7) * 2;
        let lo = vram.get(tile_addr + row_offset).copied().unwrap_or(0);
        let hi = vram.get(tile_addr + row_offset + 1).copied().unwrap_or(0);
        let bit = 7 - (px & 7);
        let color_id = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
        let shade = (self.bgp >> (color_id * 2)) & 0x03;
        dmg_shade_pixel(shade)
    }
}

impl Stateful for GbPpuShellState {
    type Scalars = GbPpuShellState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBPP";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if (s.stat_enable & !0x78) != 0
            || (s.flags & !FLAGS_VALID_MASK) != 0
            || s.line >= 154
            || s.dot >= s.line_dots()
        {
            return Err(StateError::InvalidScalar);
        }
        if s.lcd_enabled() {
            if s.next_dot_at >= GbTimebase::HORIZON {
                return Err(StateError::InvalidScalar);
            }
        } else if s.next_dot_at != u64::MAX || s.line != 0 || s.dot != 0 || s.stat_wire {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
