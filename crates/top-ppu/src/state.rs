// SPDX-License-Identifier: MPL-2.0
//! Deterministic `Pod` snapshot state for the Ricoh 2C02-family PPU
//! (`S-NES-PPU` §§1–10, ADR-0007 C6).
//!
//! [`PpuState`] intentionally does **not** implement `Default` (ADR-0007 C6):
//! callers must initialize explicitly via [`PpuState::cold`].

use top_state::{Pod, StateError, Xxh64};
use top_time::{NesTimebase, NesTimingProfile};

use crate::evidence::NesVideoMetadata;

/// Status flag bit positions packed into [`PpuState::flags`].
pub const FLAG_W: u8 = 1 << 0;
/// `PPUSTATUS` bit 7 (`VBlank`).
pub const FLAG_VBLANK: u8 = 1 << 1;
/// `PPUSTATUS` bit 6 (sprite-zero hit).
pub const FLAG_SPRITE0: u8 = 1 << 2;
/// `PPUSTATUS` bit 5 (sprite overflow).
pub const FLAG_OVERFLOW: u8 = 1 << 3;
/// Post-reset warm-up write gate (`S-NES-PPU` §3).
pub const FLAG_WARM_UP: u8 = 1 << 4;
/// Suppresses pending `VBlank` set when `$2002` is read on dot 0 (`S-NES-PPU` §2).
pub const FLAG_SUPPRESS_VBL: u8 = 1 << 5;
/// Asserted `/NMI` output line (`vblank && PPUCTRL.7`, `S-NES-PPU` §2).
pub const FLAG_NMI_LOW: u8 = 1 << 6;

/// Render/evaluation sub-flags packed into [`PpuState::render_flags`].
pub(crate) const RFLAG_PREV_RENDERING: u8 = 1 << 0;
pub(crate) const RFLAG_PENDING_SPRITE0: u8 = 1 << 1;
pub(crate) const RFLAG_EVAL_SPRITE0_NEXT: u8 = 1 << 2;
pub(crate) const RFLAG_ACTIVE_SPRITE0: u8 = 1 << 3;
pub(crate) const RFLAG_EVAL_DONE: u8 = 1 << 4;
pub(crate) const RFLAG_EVAL_OVERFLOW_DONE: u8 = 1 << 5;
pub(crate) const RFLAG_SKIP_DUMMY_NT: u8 = 1 << 6;
pub(crate) const RFLAG_PAL_V_POLARITY: u8 = 1 << 7;

/// Frame-level metadata flags packed into [`PpuState::frame_flags`].
pub(crate) const FFLAG_LAST_SHORT_FRAME: u8 = 1 << 0;
pub(crate) const FFLAG_FRAME_START_PAL_V: u8 = 1 << 1;
pub(crate) const FFLAG_IN_PAL_REFRESH: u8 = 1 << 2;

/// Complete deterministic scalar and internal-buffer state of the Ricoh 2C02-family PPU.
///
/// Deliberately does **not** implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PpuState {
    #[id(1)]
    pub line: u16,
    #[id(2)]
    pub dot: u16,
    #[id(3)]
    pub frame_count: u64,
    #[id(4)]
    pub ctrl: u8,
    #[id(5)]
    pub mask: u8,
    #[id(6)]
    pub oam_addr: u8,
    #[id(7)]
    pub v: u16,
    #[id(8)]
    pub t: u16,
    #[id(9)]
    pub fine_x: u8,
    #[id(10)]
    pub flags: u8,
    #[id(11)]
    pub read_buffer: u8,
    #[id(12)]
    pub io_latch: u8,
    #[id(13)]
    pub io_latch_frame: [u64; 8],
    #[id(14)]
    pub v_update_delay: u8,
    #[id(15)]
    pub pending_v: u16,
    #[id(16)]
    pub ppudata_read_cooldown: u8,
    #[id(17)]
    pub bg_pat_lo: u16,
    #[id(18)]
    pub bg_pat_hi: u16,
    #[id(19)]
    pub bg_attr_lo: u16,
    #[id(20)]
    pub bg_attr_hi: u16,
    #[id(21)]
    pub nt_latch: u8,
    #[id(22)]
    pub at_latch: u8,
    #[id(23)]
    pub bg_lo_latch: u8,
    #[id(24)]
    pub bg_hi_latch: u8,
    #[id(25)]
    pub fetch_addr: u16,
    #[id(26)]
    pub secondary_oam: [u8; 32],
    #[id(27)]
    pub sprite_pat_lo: [u8; 8],
    #[id(28)]
    pub sprite_pat_hi: [u8; 8],
    #[id(29)]
    pub sprite_attr: [u8; 8],
    #[id(30)]
    pub sprite_x: [u8; 8],
    #[id(31)]
    pub active_sprite_count: u8,
    #[id(32)]
    pub eval_n: u8,
    #[id(33)]
    pub eval_m: u8,
    #[id(34)]
    pub eval_sec_count: u8,
    #[id(35)]
    pub eval_sec_idx: u8,
    #[id(36)]
    pub eval_copy_rem: u8,
    #[id(37)]
    pub eval_overflow_rem: u8,
    #[id(38)]
    pub oam_read_latch: u8,
    #[id(39)]
    pub mask_delay: u8,
    #[id(40)]
    pub phase_mod12: u8,
    #[id(41)]
    pub frame_phase_origin_mod12: u8,
    #[id(42)]
    pub render_flags: u8,
    #[id(43)]
    pub frame_flags: u8,
    #[id(44)]
    pub v_before_copy_lo: u8,
}

impl PpuState {
    /// Deterministic cold power-on PPU scalar state (`S-NES-PPU` §3).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            line: 0,
            dot: 0,
            frame_count: 0,
            ctrl: 0,
            mask: 0,
            oam_addr: 0,
            v: 0,
            t: 0,
            fine_x: 0,
            flags: FLAG_WARM_UP,
            read_buffer: 0,
            io_latch: 0,
            io_latch_frame: [0; 8],
            v_update_delay: 0,
            pending_v: 0,
            ppudata_read_cooldown: 0,
            bg_pat_lo: 0,
            bg_pat_hi: 0,
            bg_attr_lo: 0,
            bg_attr_hi: 0,
            nt_latch: 0,
            at_latch: 0,
            bg_lo_latch: 0,
            bg_hi_latch: 0,
            fetch_addr: 0,
            secondary_oam: [0xff; 32],
            sprite_pat_lo: [0; 8],
            sprite_pat_hi: [0; 8],
            sprite_attr: [0; 8],
            sprite_x: [0xff; 8],
            active_sprite_count: 0,
            eval_n: 0,
            eval_m: 0,
            eval_sec_count: 0,
            eval_sec_idx: 0,
            eval_copy_rem: 0,
            eval_overflow_rem: 0,
            oam_read_latch: 0xff,
            mask_delay: 0,
            phase_mod12: 0,
            frame_phase_origin_mod12: 0,
            render_flags: 0,
            frame_flags: 0,
            v_before_copy_lo: 0,
        }
    }

    /// Reset PPU registers for consoles whose reset line resets the PPU
    /// (`Nes001` and `PalNes`, `S-NES-PPU` §3 / `U-1112`).
    ///
    /// Preserves `v` and palette RAM; clears `ctrl`, `mask`, `t`, `fine_x`, `w`,
    /// `oam_addr`, `read_buffer`, raster coordinates, parity, phase, and re-arms warm-up.
    pub fn reset_ppu(&mut self) {
        self.line = 0;
        self.dot = 0;
        self.frame_count = 0;
        self.ctrl = 0;
        self.mask = 0;
        self.oam_addr = 0;
        self.t = 0;
        self.fine_x = 0;
        self.flags = FLAG_WARM_UP;
        self.read_buffer = 0;
        self.io_latch = 0;
        self.io_latch_frame = [0; 8];
        self.v_update_delay = 0;
        self.pending_v = 0;
        self.ppudata_read_cooldown = 0;
        self.bg_pat_lo = 0;
        self.bg_pat_hi = 0;
        self.bg_attr_lo = 0;
        self.bg_attr_hi = 0;
        self.nt_latch = 0;
        self.at_latch = 0;
        self.bg_lo_latch = 0;
        self.bg_hi_latch = 0;
        self.fetch_addr = 0;
        self.secondary_oam = [0xff; 32];
        self.sprite_pat_lo = [0; 8];
        self.sprite_pat_hi = [0; 8];
        self.sprite_attr = [0; 8];
        self.sprite_x = [0xff; 8];
        self.active_sprite_count = 0;
        self.eval_n = 0;
        self.eval_m = 0;
        self.eval_sec_count = 0;
        self.eval_sec_idx = 0;
        self.eval_copy_rem = 0;
        self.eval_overflow_rem = 0;
        self.oam_read_latch = 0xff;
        self.mask_delay = 0;
        self.phase_mod12 = 0;
        self.frame_phase_origin_mod12 = 0;
        self.render_flags = 0;
        self.frame_flags = 0;
        self.v_before_copy_lo = 0;
    }

    /// Validate all scalar invariants against `timing`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if coordinates, counters, or bitfields
    /// are out of range.
    pub fn validate(&self, timing: NesTimingProfile) -> Result<(), StateError> {
        let tb = NesTimebase::new(timing);
        if self.line >= tb.lines_per_frame()
            || self.dot >= tb.dots_per_line()
            || self.v > 0x7fff
            || self.t > 0x7fff
            || self.pending_v > 0x7fff
            || self.fetch_addr > 0x3fff
            || self.fine_x > 7
            || self.v_update_delay > 3
            || self.ppudata_read_cooldown > 6
            || (self.flags & 0x80) != 0
            || self.active_sprite_count > 8
            || self.eval_n >= 64
            || self.eval_m >= 4
            || self.eval_sec_count > 8
            || self.eval_sec_idx > 32
            || self.eval_copy_rem > 3
            || self.eval_overflow_rem > 3
            || self.mask_delay > 1
            || self.phase_mod12 >= 12
            || self.frame_phase_origin_mod12 >= 12
            || (self.frame_flags & !0x07) != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Deterministic `XXH64` digest over the canonical big-endian `Pod` encoding.
    #[must_use]
    pub fn digest(&self) -> u64 {
        let mut hasher = Xxh64::new(0);
        self.put(&mut hasher);
        hasher.finish()
    }

    /// Shared `$2005`/`$2006` write toggle (`w`).
    #[must_use]
    pub const fn write_toggle(&self) -> bool {
        (self.flags & FLAG_W) != 0
    }

    /// Current `PPUSTATUS.7` (`VBlank`) flag.
    #[must_use]
    pub const fn vblank(&self) -> bool {
        (self.flags & FLAG_VBLANK) != 0
    }

    /// Current `PPUSTATUS.6` (sprite-zero hit) flag.
    #[must_use]
    pub const fn sprite0_hit(&self) -> bool {
        (self.flags & FLAG_SPRITE0) != 0
    }

    /// Current `PPUSTATUS.5` (sprite overflow) flag.
    #[must_use]
    pub const fn sprite_overflow(&self) -> bool {
        (self.flags & FLAG_OVERFLOW) != 0
    }

    /// Whether the post-reset warm-up write gate is still active (`S-NES-PPU` §3).
    #[must_use]
    pub const fn in_warm_up(&self) -> bool {
        (self.flags & FLAG_WARM_UP) != 0
    }

    /// Current `/NMI` output line driven by the PPU (`S-NES-PPU` §2).
    #[must_use]
    pub const fn nmi_low(&self) -> bool {
        (self.flags & FLAG_NMI_LOW) != 0
    }

    /// Whether either background (`PPUMASK.3`) or sprite (`PPUMASK.4`) rendering is enabled.
    #[must_use]
    pub const fn rendering_enabled(&self) -> bool {
        (self.mask & 0x18) != 0
    }

    /// Effective rendering enable seen by the fetch/scroll pipeline (accounting for
    /// 1-dot delayed `PPUMASK` transitions, `S-NES-PPU` §1).
    #[must_use]
    pub const fn effective_rendering(&self) -> bool {
        if self.mask_delay > 0 {
            (self.render_flags & RFLAG_PREV_RENDERING) != 0
        } else {
            self.rendering_enabled()
        }
    }

    /// Whether the most recently completed frame skipped `(261, 340)` on NTSC.
    #[must_use]
    pub const fn last_frame_short(&self) -> bool {
        (self.frame_flags & FFLAG_LAST_SHORT_FRAME) != 0
    }

    /// Current live PAL V-line polarity (`false` = normal, `true` = inverted).
    #[must_use]
    pub const fn pal_v_polarity(&self) -> bool {
        (self.render_flags & RFLAG_PAL_V_POLARITY) != 0
    }

    /// Snapshot of the `NESV` v1 video metadata for the active/just-ended field.
    #[must_use]
    pub const fn video_metadata(&self, timing: NesTimingProfile) -> NesVideoMetadata {
        NesVideoMetadata {
            timing,
            short_frame: self.last_frame_short(),
            phase_origin_mod12: self.frame_phase_origin_mod12,
            pal_v_polarity: (self.frame_flags & FFLAG_FRAME_START_PAL_V) != 0,
        }
    }

    /// Side-effect-free decayed value of the PPU I/O open-bus latch (`S-NES-PPU` §4).
    #[must_use]
    pub fn peek_io_latch(&self) -> u8 {
        let mut value = self.io_latch;
        for (bit, &refreshed_frame) in self.io_latch_frame.iter().enumerate() {
            if self.frame_count.saturating_sub(refreshed_frame) > 3 {
                value &= !(1u8 << bit);
            }
        }
        value
    }

    pub(crate) fn decay_io_latch(&mut self) -> u8 {
        let value = self.peek_io_latch();
        self.io_latch = value;
        value
    }

    pub(crate) fn refresh_io_latch(&mut self, value: u8, mask: u8) {
        for (bit, refreshed_frame) in self.io_latch_frame.iter_mut().enumerate() {
            let bit_mask = 1u8 << bit;
            if (mask & bit_mask) != 0 {
                if (value & bit_mask) != 0 {
                    self.io_latch |= bit_mask;
                } else {
                    self.io_latch &= !bit_mask;
                }
                *refreshed_frame = self.frame_count;
            }
        }
    }

    pub(crate) const fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    pub(crate) const fn set_render_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.render_flags |= bit;
        } else {
            self.render_flags &= !bit;
        }
    }

    pub(crate) const fn has_render_flag(&self, bit: u8) -> bool {
        (self.render_flags & bit) != 0
    }

    pub(crate) const fn set_frame_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.frame_flags |= bit;
        } else {
            self.frame_flags &= !bit;
        }
    }

    pub(crate) const fn has_frame_flag(&self, bit: u8) -> bool {
        (self.frame_flags & bit) != 0
    }

    /// Whether the PPU is currently on a visible (`0..240`) or pre-render scanline
    /// with rendering enabled.
    #[must_use]
    pub const fn rendering_line(&self, timing: NesTimingProfile) -> bool {
        let pre = NesTimebase::new(timing).pre_render_line();
        self.rendering_enabled() && (self.line < 240 || self.line == pre)
    }
}
