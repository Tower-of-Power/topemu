// SPDX-License-Identifier: MPL-2.0
//! CPU-facing PPU register ports (`$2000–$2007` mirrored across `$2000–$3FFF`),
//! `v`/`t`/`x`/`w` scroll helpers, palette mirrors, and dynamic I/O latch
//! (`S-NES-PPU` §§2–8).

use top_time::{NesTimebase, NesTimingProfile};

use crate::{
    bus::{PpuBus, PpuRevision},
    state::{
        FFLAG_IN_PAL_REFRESH, FLAG_NMI_LOW, FLAG_SUPPRESS_VBL, FLAG_VBLANK, FLAG_W, PpuState,
        RFLAG_PREV_RENDERING,
    },
};

/// Map a PPU palette address `$3F00–$3FFF` to its 32-byte index with hardware
/// mirrors `$3F10/$3F14/$3F18/$3F1C -> $3F00/$3F04/$3F08/$3F0C` (`S-NES-PPU` §8).
#[must_use]
pub const fn palette_index(addr14: u16) -> usize {
    #[allow(
        clippy::cast_lossless,
        reason = "From<u16> for usize is not const on stable Rust"
    )]
    let idx = (addr14 & 0x001f) as usize;
    match idx {
        0x10 | 0x14 | 0x18 | 0x1c => idx - 0x10,
        _ => idx,
    }
}

/// Increment coarse X in `v` (wrapping 31 -> 0 and toggling horizontal nametable bit 10;
/// `S-NES-PPU` §5).
pub(crate) const fn increment_coarse_x(state: &mut PpuState) {
    if (state.v & 0x001f) == 31 {
        state.v &= !0x001f;
        state.v ^= 0x0400;
    } else {
        state.v += 1;
    }
}

/// Increment fine Y / coarse Y in `v` (`29 -> 0` toggles bit 11, `31 -> 0` without toggling;
/// `S-NES-PPU` §5).
pub(crate) const fn increment_y(state: &mut PpuState) {
    if (state.v & 0x7000) == 0x7000 {
        state.v &= !0x7000;
        let mut coarse_y = (state.v & 0x03e0) >> 5;
        if coarse_y == 29 {
            coarse_y = 0;
            state.v ^= 0x0800;
        } else if coarse_y == 31 {
            coarse_y = 0;
        } else {
            coarse_y += 1;
        }
        state.v = (state.v & !0x03e0) | (coarse_y << 5);
    } else {
        state.v += 0x1000;
    }
}

/// Copy horizontal scroll fields (`$041F`) from `t` to `v` (dot 257; `S-NES-PPU` §5).
pub(crate) const fn copy_horizontal(state: &mut PpuState) {
    state.v = (state.v & !0x041f) | (state.t & 0x041f);
}

/// Copy vertical scroll fields (`$7BE0`) from `t` to `v` (pre-render dots `280..=304`;
/// `S-NES-PPU` §5).
pub(crate) const fn copy_vertical(state: &mut PpuState) {
    state.v = (state.v & !0x7be0) | (state.t & 0x7be0);
}

/// Increment `v` after a `$2007` access (`S-NES-PPU` §4).
///
/// Off rendering lines or in forced blank, adds `+1` or `+32` modulo `$8000`
/// per `PPUCTRL.2`. During active rendering, clocks both coarse-X and Y
/// increments regardless of `PPUCTRL.2`.
pub(crate) const fn increment_v_for_ppudata(state: &mut PpuState, timing: NesTimingProfile) {
    if state.rendering_line(timing) {
        increment_coarse_x(state);
        increment_y(state);
    } else {
        let step: u16 = if (state.ctrl & 0x04) != 0 { 32 } else { 1 };
        state.v = state.v.wrapping_add(step) & 0x7fff;
    }
}

/// The `(line, dot)` of the most recently executed PPU dot (or `(0, 0)` at power-on).
#[must_use]
pub const fn current_dot_position(state: &PpuState, timing: NesTimingProfile) -> (u16, u16) {
    let tb = NesTimebase::new(timing);
    if state.dot > 0 {
        (state.line, state.dot - 1)
    } else if state.line > 0 {
        (state.line - 1, tb.dots_per_line() - 1)
    } else if state.frame_count > 0 {
        let last_dot = if state.last_frame_short() {
            tb.dots_per_line() - 2
        } else {
            tb.dots_per_line() - 1
        };
        (tb.lines_per_frame() - 1, last_dot)
    } else {
        (0, 0)
    }
}

/// Dots remaining from the current next-to-run `(line, dot)` until the next
/// exclusive `VBlank` frame cut `(vblank_line, 1)` (at least 1 dot).
#[must_use]
#[allow(
    clippy::cast_lossless,
    reason = "From<u16> for u64 is not const on stable Rust"
)]
pub const fn dots_until_next_frame_cut(state: &PpuState, timing: NesTimingProfile) -> u64 {
    let tb = NesTimebase::new(timing);
    let dots_per_line = tb.dots_per_line() as u64;
    let total_lines = tb.lines_per_frame() as u64;
    let vbl_line = tb.vblank_start_line() as u64;

    let cur = (state.line as u64) * dots_per_line + (state.dot as u64);
    let target = vbl_line * dots_per_line + 1;
    if cur < target {
        target - cur
    } else {
        let skip = if matches!(timing, NesTimingProfile::Ntsc)
            && (state.frame_count & 1) == 1
            && state.rendering_enabled()
        {
            1u64
        } else {
            0u64
        };
        let frame_dots = total_lines * dots_per_line - skip;
        frame_dots.saturating_sub(cur) + target
    }
}

/// Execute a CPU read of a PPU port (`$2000–$3FFF`, mirrored every 8 bytes;
/// `S-NES-PPU` §§2, 4, 7, 8).
pub fn read_reg(
    state: &mut PpuState,
    addr: u16,
    revision: PpuRevision,
    bus: &mut impl PpuBus,
) -> u8 {
    let timing = revision.timing();
    let latch = state.decay_io_latch();
    match addr & 0x0007 {
        0x0002 => read_status(state, timing, latch),
        0x0004 => read_oamdata(state, revision, bus),
        0x0007 => read_ppudata(state, timing, latch, bus),
        _ => latch,
    }
}

fn read_status(state: &mut PpuState, timing: NesTimingProfile, latch: u8) -> u8 {
    let vbl_line = NesTimebase::new(timing).vblank_start_line();
    let (cur_line, cur_dot) = current_dot_position(state, timing);

    let status_high = if cur_line == vbl_line && cur_dot == 0 {
        // Dot 0 race: returns VBlank=0 and suppresses set at dot 1 + /NMI (S-NES-PPU §2).
        state.set_flag(FLAG_SUPPRESS_VBL, true);
        state.set_flag(FLAG_VBLANK, false);
        state.set_flag(FLAG_NMI_LOW, false);
        (u8::from(state.sprite0_hit()) << 6) | (u8::from(state.sprite_overflow()) << 5)
    } else {
        let vbl = u8::from(state.vblank()) << 7;
        let s0 = u8::from(state.sprite0_hit()) << 6;
        let ovf = u8::from(state.sprite_overflow()) << 5;
        state.set_flag(FLAG_VBLANK, false);
        state.set_flag(FLAG_NMI_LOW, false);
        vbl | s0 | ovf
    };
    state.set_flag(FLAG_W, false);
    let value = status_high | (latch & 0x1f);
    state.refresh_io_latch(value, 0xe0);
    value
}

fn read_oamdata(state: &mut PpuState, revision: PpuRevision, bus: &mut impl PpuBus) -> u8 {
    let timing = revision.timing();
    let in_active_oam = state.rendering_line(timing) || state.has_frame_flag(FFLAG_IN_PAL_REFRESH);
    let value = if in_active_oam {
        state.oam_read_latch
    } else {
        let raw = bus.read_oam_mut(state.oam_addr);
        if (state.oam_addr & 3) == 2 {
            raw & 0xe3
        } else {
            raw
        }
    };
    state.refresh_io_latch(value, 0xff);
    value
}

fn read_ppudata(
    state: &mut PpuState,
    timing: NesTimingProfile,
    latch: u8,
    bus: &mut impl PpuBus,
) -> u8 {
    if state.ppudata_read_cooldown > 0 {
        return latch;
    }
    state.ppudata_read_cooldown = 6;
    let vaddr = state.v & 0x3fff;
    bus.observe_addr(vaddr);
    let external = bus.read_vram(vaddr);
    let result = if vaddr >= 0x3f00 {
        let pal_idx = palette_index(vaddr);
        let raw_pal = bus.read_palette_mut(pal_idx) & 0x3f;
        let masked = if (state.mask & 0x01) != 0 {
            raw_pal & 0x30
        } else {
            raw_pal
        };
        state.read_buffer = external;
        let out = (masked & 0x3f) | (latch & 0xc0);
        state.refresh_io_latch(out, 0x3f);
        out
    } else {
        let out = state.read_buffer;
        state.read_buffer = external;
        state.refresh_io_latch(out, 0xff);
        out
    };
    increment_v_for_ppudata(state, timing);
    let next_addr = state.v & 0x3fff;
    if !state.rendering_line(timing) && next_addr != vaddr {
        bus.observe_addr(next_addr);
    }
    result
}

/// Execute a CPU write to a PPU port (`$2000–$3FFF`, mirrored every 8 bytes;
/// `S-NES-PPU` §§2–8).
///
/// # Panics
/// Never taken in practice (`addr & 7` is always `0..=7`); documents the
/// wildcard arm required by exhaustiveness checking.
pub fn write_reg(
    state: &mut PpuState,
    addr: u16,
    value: u8,
    revision: PpuRevision,
    bus: &mut impl PpuBus,
) {
    let timing = revision.timing();
    // Every PPU port write refreshes all 8 bits of the I/O latch, including
    // $2002 and warm-up-inhibited writes (S-NES-PPU §§3, 4).
    state.refresh_io_latch(value, 0xff);

    match addr & 0x0007 {
        0x0000 => write_ctrl(state, value),
        0x0001 => write_mask(state, value, bus),
        0x0002 => {}
        0x0003 => state.oam_addr = value,
        0x0004 => write_oamdata(state, value, revision, bus),
        0x0005 => write_scroll(state, value),
        0x0006 => write_ppuaddr(state, value),
        0x0007 => write_ppudata(state, value, timing, bus),
        _ => unreachable!("addr & 7 is in 0..=7"),
    }
}

fn write_ctrl(state: &mut PpuState, value: u8) {
    if state.in_warm_up() {
        return;
    }
    state.ctrl = value;
    state.t = (state.t & !0x0c00) | (u16::from(value & 0x03) << 10);
    let assert_nmi = state.vblank() && (value & 0x80) != 0;
    state.set_flag(FLAG_NMI_LOW, assert_nmi);
}

fn write_mask(state: &mut PpuState, value: u8, bus: &mut impl PpuBus) {
    if state.in_warm_up() {
        return;
    }
    let was_rendering = state.rendering_enabled();
    state.mask = value;
    let now_rendering = state.rendering_enabled();
    if was_rendering != now_rendering {
        state.set_render_flag(RFLAG_PREV_RENDERING, was_rendering);
        state.mask_delay = 1;
    }
    if was_rendering && !now_rendering {
        bus.observe_addr(state.v & 0x3fff);
    }
}

fn write_oamdata(state: &mut PpuState, value: u8, revision: PpuRevision, bus: &mut impl PpuBus) {
    let timing = revision.timing();
    let in_active_oam = state.rendering_line(timing) || state.has_frame_flag(FFLAG_IN_PAL_REFRESH);
    if in_active_oam {
        // During active rendering or RP2C07 forced refresh, $2004 writes ignore
        // data and add 4 modulo 256 while preserving low two bits (S-NES-PPU §7).
        state.oam_addr = state.oam_addr.wrapping_add(4);
    } else {
        bus.write_oam(state.oam_addr, value);
        state.oam_addr = state.oam_addr.wrapping_add(1);
    }
}

fn write_scroll(state: &mut PpuState, value: u8) {
    if state.in_warm_up() {
        return;
    }
    if state.write_toggle() {
        state.t =
            (state.t & !0x73e0) | (u16::from(value & 0x07) << 12) | (u16::from(value & 0xf8) << 2);
        state.set_flag(FLAG_W, false);
    } else {
        state.t = (state.t & !0x001f) | u16::from(value >> 3);
        state.fine_x = value & 0x07;
        state.set_flag(FLAG_W, true);
    }
}

fn write_ppuaddr(state: &mut PpuState, value: u8) {
    if state.in_warm_up() {
        return;
    }
    if state.write_toggle() {
        state.t = (state.t & 0xff00) | u16::from(value);
        state.set_flag(FLAG_W, false);
        // Delayed 3-dot `t -> v` transfer (S-NES-PPU §5).
        state.pending_v = state.t;
        state.v_update_delay = 3;
    } else {
        state.t = (state.t & 0x00ff) | (u16::from(value & 0x3f) << 8);
        state.set_flag(FLAG_W, true);
    }
}

fn write_ppudata(state: &mut PpuState, value: u8, timing: NesTimingProfile, bus: &mut impl PpuBus) {
    let vaddr = state.v & 0x3fff;
    bus.observe_addr(vaddr);
    if vaddr >= 0x3f00 {
        let pal_idx = palette_index(vaddr);
        bus.write_palette(pal_idx, value & 0x3f);
    } else {
        bus.write_vram(vaddr, value);
    }
    increment_v_for_ppudata(state, timing);
    let next_addr = state.v & 0x3fff;
    if !state.rendering_line(timing) && next_addr != vaddr {
        bus.observe_addr(next_addr);
    }
}

/// Side-effect-free peek of a CPU-facing PPU register (`$2000–$3FFF`).
#[must_use]
pub fn peek_reg(state: &PpuState, addr: u16, bus: &impl PpuBus) -> u8 {
    let latch = state.peek_io_latch();
    match addr & 0x0007 {
        0x0002 => {
            let vbl = u8::from(state.vblank()) << 7;
            let s0 = u8::from(state.sprite0_hit()) << 6;
            let ovf = u8::from(state.sprite_overflow()) << 5;
            vbl | s0 | ovf | (latch & 0x1f)
        }
        0x0004 => {
            let raw = bus.read_oam(state.oam_addr);
            if (state.oam_addr & 3) == 2 {
                raw & 0xe3
            } else {
                raw
            }
        }
        0x0007 => {
            let vaddr = state.v & 0x3fff;
            if vaddr >= 0x3f00 {
                let pal_idx = palette_index(vaddr);
                let raw_pal = bus.read_palette(pal_idx) & 0x3f;
                let masked = if (state.mask & 0x01) != 0 {
                    raw_pal & 0x30
                } else {
                    raw_pal
                };
                (masked & 0x3f) | (latch & 0xc0)
            } else {
                state.read_buffer
            }
        }
        _ => latch,
    }
}
