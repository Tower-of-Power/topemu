// SPDX-License-Identifier: MPL-2.0
//! Primary/secondary OAM evaluation (including the hardware diagonal `n`/`m`
//! sprite-overflow bug), 8×8 and 8×16 sprite pattern fetches, pre-render
//! `OAMADDR` row-copy quirk, and sprite priority muxing (`S-NES-PPU` §§7, 8).

use crate::{
    bus::PpuBus,
    state::{
        FLAG_OVERFLOW, PpuState, RFLAG_ACTIVE_SPRITE0, RFLAG_EVAL_DONE, RFLAG_EVAL_OVERFLOW_DONE,
        RFLAG_EVAL_SPRITE0_NEXT,
    },
};

/// Result of resolving the highest-priority opaque sprite pixel at screen column `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpriteSample {
    /// Two-bit sprite colour index (`0` = transparent, `1..=3` = opaque).
    pub pixel: u8,
    /// Two-bit sprite palette selector (`0..=3`, mapped to `$3F10 + (palette << 2)`).
    pub palette: u8,
    /// `true` when `attr.5` places the sprite behind opaque background pixels.
    pub behind_bg: bool,
    /// `true` when this opaque pixel belongs to primary OAM sprite 0.
    pub is_sprite0: bool,
}

impl SpriteSample {
    pub const TRANSPARENT: Self = Self {
        pixel: 0,
        palette: 0,
        behind_bg: false,
        is_sprite0: false,
    };
}

/// Apply the `RP2C02G` pre-render `OAMADDR` aligned 8-byte row-copy quirk
/// (`S-NES-PPU` §7, `U-1116`).
///
/// Starting rendering on pre-render with `OAMADDR >= 8` copies the 8-byte row
/// containing `OAMADDR` over OAM bytes `0..8`.
pub(crate) fn apply_prerender_oam_row_copy(state: &PpuState, bus: &mut impl PpuBus) {
    if state.oam_addr >= 8 {
        let base = state.oam_addr & 0xf8;
        for offset in 0..8u8 {
            let byte = bus.read_oam_mut(base.wrapping_add(offset));
            bus.write_oam(offset, byte);
        }
    }
}

/// Step cycle-accurate secondary OAM clear (`dots 1..=64`) and sprite evaluation
/// (`dots 65..=256`) on visible scanline `line` (`0..=239`; `S-NES-PPU` §7).
pub(crate) fn step_evaluation(state: &mut PpuState, line: u16, dot: u16, bus: &mut impl PpuBus) {
    if (1..=64).contains(&dot) {
        step_secondary_clear(state, dot);
    } else if (65..=256).contains(&dot) {
        if (dot & 1) == 1 {
            let oam_idx = (state.eval_n << 2) | (state.eval_m & 3);
            let raw = bus.read_oam_mut(oam_idx);
            state.oam_read_latch = if (oam_idx & 3) == 2 { raw & 0xe3 } else { raw };
        } else {
            step_evaluation_even(state, line, dot);
        }
    }
}

fn step_secondary_clear(state: &mut PpuState, dot: u16) {
    if (dot & 1) == 1 {
        state.oam_read_latch = 0xff;
    } else {
        let idx = usize::from((dot - 2) >> 1);
        state.secondary_oam[idx] = 0xff;
        if dot == 64 {
            state.eval_n = state.oam_addr >> 2;
            state.eval_m = state.oam_addr & 3;
            state.eval_sec_count = 0;
            state.eval_sec_idx = 0;
            state.eval_copy_rem = 0;
            state.eval_overflow_rem = 0;
            state.set_render_flag(RFLAG_EVAL_DONE, false);
            state.set_render_flag(RFLAG_EVAL_OVERFLOW_DONE, false);
            state.set_render_flag(RFLAG_EVAL_SPRITE0_NEXT, false);
        }
    }
}

fn step_evaluation_even(state: &mut PpuState, line: u16, dot: u16) {
    if state.has_render_flag(RFLAG_EVAL_DONE) {
        let sec_idx = usize::from(state.eval_sec_idx & 0x1f);
        state.oam_read_latch = state.secondary_oam[sec_idx];
        state.eval_n = (state.eval_n + 1) & 63;
        return;
    }

    let height: u16 = if (state.ctrl & 0x20) != 0 { 16 } else { 8 };

    if state.eval_copy_rem > 0 {
        // Copying tile, attributes, and X of a matched sprite into secondary OAM.
        let sec_idx = usize::from(state.eval_sec_idx & 0x1f);
        state.secondary_oam[sec_idx] = state.oam_read_latch;
        state.eval_sec_idx = state.eval_sec_idx.wrapping_add(1);
        advance_oam_with_carry(state);
        state.eval_copy_rem -= 1;
        if state.eval_copy_rem == 0 {
            state.eval_sec_count += 1;
        }
        return;
    }

    if state.eval_sec_count < 8 {
        let sec_idx = usize::from(state.eval_sec_idx & 0x1f);
        let y_byte = state.oam_read_latch;
        // Even a non-matching Y is written into the first unused slot (S-NES-PPU §7).
        state.secondary_oam[sec_idx] = y_byte;
        if sprite_in_range(line, y_byte, height) {
            if dot == 66 {
                state.set_render_flag(RFLAG_EVAL_SPRITE0_NEXT, true);
            }
            state.eval_sec_idx = state.eval_sec_idx.wrapping_add(1);
            advance_oam_with_carry(state);
            state.eval_copy_rem = 3;
        } else {
            advance_oam_next_sprite(state);
        }
        return;
    }

    // Secondary OAM is full (8 sprites copied): writes become reads; run overflow search.
    let sec_idx = usize::from(state.eval_sec_idx & 0x1f);
    let candidate = state.oam_read_latch;
    state.oam_read_latch = state.secondary_oam[sec_idx];

    if state.eval_overflow_rem > 0 {
        advance_oam_with_carry(state);
        state.eval_overflow_rem -= 1;
        if state.eval_overflow_rem == 0 {
            state.eval_m = 0;
            state.set_render_flag(RFLAG_EVAL_OVERFLOW_DONE, true);
        }
        return;
    }

    if state.has_render_flag(RFLAG_EVAL_OVERFLOW_DONE) {
        advance_oam_next_sprite(state);
        return;
    }

    if sprite_in_range(line, candidate, height) {
        state.set_flag(FLAG_OVERFLOW, true);
        advance_oam_with_carry(state);
        state.eval_overflow_rem = 3;
    } else {
        // Hardware diagonal overflow bug: increment n mod 64 and m mod 4
        // independently with NO carry from m into n (S-NES-PPU §7).
        state.eval_n = (state.eval_n + 1) & 63;
        state.eval_m = (state.eval_m + 1) & 3;
        if state.eval_n == 0 {
            state.set_render_flag(RFLAG_EVAL_DONE, true);
        }
    }
}

pub(crate) const fn sprite_in_range(line: u16, y_byte: u8, height: u16) -> bool {
    #[allow(
        clippy::cast_lossless,
        reason = "From<u8> for u16 is not const on stable Rust"
    )]
    let y_line = y_byte as u16;
    line >= y_line && (line - y_line) < height
}

const fn advance_oam_with_carry(state: &mut PpuState) {
    state.eval_m += 1;
    if state.eval_m >= 4 {
        state.eval_m = 0;
        state.eval_n = (state.eval_n + 1) & 63;
        if state.eval_n == 0 {
            state.set_render_flag(RFLAG_EVAL_DONE, true);
        }
    }
}

const fn advance_oam_next_sprite(state: &mut PpuState) {
    state.eval_n = (state.eval_n + 1) & 63;
    if state.eval_n == 0 {
        state.set_render_flag(RFLAG_EVAL_DONE, true);
    }
}

/// Step one dot of the 8-slot sprite fetch window (`dots 257..=320`) on visible
/// and pre-render scanlines (`S-NES-PPU` §§7, 9).
///
/// Each 8-dot slot performs two garbage nametable reads followed by pattern-low
/// and pattern-high reads, keeping the board-visible address stream exact for
/// `MMC2`/`MMC3`/`MMC4`/`MMC5`.
pub(crate) fn step_sprite_fetch(state: &mut PpuState, line: u16, dot: u16, bus: &mut impl PpuBus) {
    // OAMADDR is continuously held at 0 during dots 257..=320 (S-NES-PPU §7).
    state.oam_addr = 0;

    let slot = usize::from((dot - 257) >> 3);
    let sub = (dot - 257) & 7;
    let sec_base = slot * 4;
    let is_visible = line < 240;
    let slot_valid = is_visible && slot < usize::from(state.eval_sec_count);

    // Expose secondary OAM bytes on the internal OAM read latch:
    // Y, tile, attr, X on sub-dots 0..=3, repeating X on sub-dots 4..=7.
    let latch_off = usize::from(sub.min(3));
    let raw_sec = state.secondary_oam[sec_base + latch_off];
    state.oam_read_latch = if latch_off == 2 {
        raw_sec & 0xe3
    } else {
        raw_sec
    };

    match sub {
        0 => {
            // First garbage NT read address. On dot 257, preserve the mixed address
            // (live high byte from horizontal reload + low byte from dot 256 increment,
            // S-NES-PPU §9).
            let addr = if dot == 257 {
                0x2000 | (state.v & 0x0f00) | u16::from(state.v_before_copy_lo)
            } else {
                0x2000 | (state.v & 0x0fff)
            };
            state.fetch_addr = addr;
            bus.observe_addr(addr);
        }
        1 | 3 => {
            let _ = bus.read_vram(state.fetch_addr);
        }
        2 => {
            // Second garbage NT read address (RP2C02 die analysis, S-NES-PPU §7).
            let addr = 0x2000 | (state.v & 0x0fff);
            state.fetch_addr = addr;
            bus.observe_addr(addr);
        }
        4 => {
            let pat_lo_addr = sprite_pattern_low_addr(state, line, sec_base, slot_valid);
            state.fetch_addr = pat_lo_addr;
            bus.observe_addr(pat_lo_addr);
        }
        5 => {
            let raw_lo = bus.read_vram(state.fetch_addr);
            let attr = state.secondary_oam[sec_base + 2] & 0xe3;
            state.sprite_attr[slot] = attr;
            state.sprite_x[slot] = state.secondary_oam[sec_base + 3];
            state.sprite_pat_lo[slot] = if slot_valid {
                if (attr & 0x40) != 0 {
                    raw_lo.reverse_bits()
                } else {
                    raw_lo
                }
            } else {
                0
            };
        }
        6 => {
            let pat_hi_addr = (state.fetch_addr.wrapping_add(8)) & 0x3fff;
            state.fetch_addr = pat_hi_addr;
            bus.observe_addr(pat_hi_addr);
        }
        7 => {
            let raw_hi = bus.read_vram(state.fetch_addr);
            let attr = state.sprite_attr[slot];
            state.sprite_pat_hi[slot] = if slot_valid {
                if (attr & 0x40) != 0 {
                    raw_hi.reverse_bits()
                } else {
                    raw_hi
                }
            } else {
                0
            };
            if dot == 320 {
                state.active_sprite_count = if is_visible { state.eval_sec_count } else { 0 };
                state.set_render_flag(
                    RFLAG_ACTIVE_SPRITE0,
                    is_visible && state.has_render_flag(RFLAG_EVAL_SPRITE0_NEXT),
                );
            }
        }
        _ => unreachable!("sub is masked to 0..=7"),
    }
}

fn sprite_pattern_low_addr(state: &PpuState, line: u16, sec_base: usize, slot_valid: bool) -> u16 {
    let tall = (state.ctrl & 0x20) != 0;
    if !slot_valid {
        // Empty slot dummy CHR fetch for tile $FF, row 0 (S-NES-PPU §7).
        return if tall {
            0x1fe0
        } else {
            let bank: u16 = if (state.ctrl & 0x08) != 0 {
                0x1000
            } else {
                0x0000
            };
            bank | 0x0ff0
        };
    }

    pattern_low_addr(
        state.ctrl,
        line,
        state.secondary_oam[sec_base],
        state.secondary_oam[sec_base + 1],
        state.secondary_oam[sec_base + 2],
    )
}

/// Low pattern plane address of the row of a sprite that evaluation on `line`
/// selected.
pub(crate) fn pattern_low_addr(ctrl: u8, line: u16, y_byte: u8, tile: u8, attr: u8) -> u16 {
    let tall = (ctrl & 0x20) != 0;
    let height: u16 = if tall { 16 } else { 8 };
    let mut row = line.wrapping_sub(u16::from(y_byte)) & (height - 1);
    if (attr & 0x80) != 0 {
        row = (height - 1) - row;
    }

    if tall {
        let bank = u16::from(tile & 0x01) << 12;
        let tile_idx = (tile & 0xfe) + u8::from(row >= 8);
        bank | (u16::from(tile_idx) << 4) | (row & 0x07)
    } else {
        let bank: u16 = if (ctrl & 0x08) != 0 { 0x1000 } else { 0x0000 };
        bank | (u16::from(tile) << 4) | (row & 0x07)
    }
}

/// Mux the first opaque sprite pixel at screen column `x` (`0..=255`) in
/// secondary-OAM order (`S-NES-PPU` §8).
///
/// Even when the winning sprite has `behind_bg == true`, it blocks all later
/// sprites at this column.
#[must_use]
pub(crate) fn sample_sprite_pixel(state: &PpuState, screen_x: u16) -> SpriteSample {
    let sprites_enabled = (state.mask & 0x10) != 0;
    let left_allowed = screen_x >= 8 || (state.mask & 0x04) != 0;
    if !sprites_enabled || !left_allowed {
        return SpriteSample::TRANSPARENT;
    }

    let count = usize::from(state.active_sprite_count.min(8));
    for idx in 0..count {
        let spr_x = u16::from(state.sprite_x[idx]);
        let Some(dx) = screen_x.checked_sub(spr_x) else {
            continue;
        };
        if dx >= 8 {
            continue;
        }
        let bit = 7 - u8::try_from(dx).unwrap_or(0);
        let lo = (state.sprite_pat_lo[idx] >> bit) & 1;
        let hi = (state.sprite_pat_hi[idx] >> bit) & 1;
        let pixel = (hi << 1) | lo;
        if pixel != 0 {
            let attr = state.sprite_attr[idx];
            return SpriteSample {
                pixel,
                palette: attr & 0x03,
                behind_bg: (attr & 0x20) != 0,
                is_sprite0: idx == 0 && state.has_render_flag(RFLAG_ACTIVE_SPRITE0),
            };
        }
    }
    SpriteSample::TRANSPARENT
}
