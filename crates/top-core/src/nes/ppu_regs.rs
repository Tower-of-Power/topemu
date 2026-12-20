// SPDX-License-Identifier: MPL-2.0
//! Core1 PPU register shell (`$2000–$2007` mirrored across `$2000–$3FFF`).
//!
//! Implements raster counters, NTSC odd-frame skip, warm-up write inhibition,
//! PPU I/O open-bus decay latch, `VBlank` / `$2002` read-suppression race,
//! `$2000.7` NMI edge gating, `$2003`/`$2004` OAM access, `$2005`/`$2006`
//! `v`/`t`/`x`/`w` scroll latches with 3-dot delayed `t -> v` transfer, and
//! `$2007` buffered VRAM / CIRAM / palette reads and writes per `S-NES-PPU`
//! §§1–8. Full pixel-fetch rendering and `NESV` v1 scanout land in `#604`.

use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::{NesTimebase, NesTimingProfile};

#[cfg(test)]
use super::NromCart;
use super::{Mirroring, NesBoard, NesBoardTrait};

pub(crate) const PPU_MEM_PATH: [u8; 4] = [2, 0, 0, 0];
pub(crate) const PPU_CIRAM_KEY: u8 = 1;
pub(crate) const PPU_OAM_KEY: u8 = 2;
pub(crate) const PPU_PALETTE_KEY: u8 = 3;

const CIRAM_2K: usize = 2 * 1024;
const CIRAM_4K: usize = 4 * 1024;
const OAM_LEN: usize = 256;
const PALETTE_LEN: usize = 32;

/// Status flag bit positions packed into [`PpuRegState::flags`].
const FLAG_W: u8 = 1 << 0;
const FLAG_VBLANK: u8 = 1 << 1;
const FLAG_SPRITE0: u8 = 1 << 2;
const FLAG_OVERFLOW: u8 = 1 << 3;
const FLAG_WARM_UP: u8 = 1 << 4;
const FLAG_SUPPRESS_VBL: u8 = 1 << 5;
const FLAG_NMI_LOW: u8 = 1 << 6;

/// Serializable scalar state of the Core1 PPU register shell.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PpuRegState {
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
}

impl PpuRegState {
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
        }
    }

    /// Reset PPU registers for consoles whose reset line resets the PPU
    /// (`Nes001` and `PalNes`, `S-NES-PPU` §3 / `U-1112`).
    ///
    /// Preserves `v` and palette RAM; clears `ctrl`, `mask`, `t`, `fine_x`, `w`,
    /// `oam_addr`, `read_buffer`, raster coordinates, parity, and re-arms warm-up.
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
    }

    /// Validate scalar invariants against `timing`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if coordinates or bitfields are out of range.
    pub fn validate(&self, timing: NesTimingProfile) -> Result<(), StateError> {
        let tb = NesTimebase::new(timing);
        if self.line >= tb.lines_per_frame()
            || self.dot >= tb.dots_per_line()
            || self.v > 0x7fff
            || self.t > 0x7fff
            || self.pending_v > 0x7fff
            || self.fine_x > 7
            || self.v_update_delay > 3
            || self.ppudata_read_cooldown > 6
            || (self.flags & 0x80) != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    #[must_use]
    pub const fn write_toggle(&self) -> bool {
        (self.flags & FLAG_W) != 0
    }

    #[must_use]
    pub const fn vblank(&self) -> bool {
        (self.flags & FLAG_VBLANK) != 0
    }

    #[must_use]
    pub const fn sprite0_hit(&self) -> bool {
        (self.flags & FLAG_SPRITE0) != 0
    }

    #[must_use]
    pub const fn sprite_overflow(&self) -> bool {
        (self.flags & FLAG_OVERFLOW) != 0
    }

    #[must_use]
    pub const fn in_warm_up(&self) -> bool {
        (self.flags & FLAG_WARM_UP) != 0
    }

    #[must_use]
    pub const fn nmi_low(&self) -> bool {
        (self.flags & FLAG_NMI_LOW) != 0
    }

    #[must_use]
    pub const fn rendering_enabled(&self) -> bool {
        (self.mask & 0x18) != 0
    }

    fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    /// Side-effect-free decayed value of the PPU I/O open-bus latch (`S-NES-PPU` §4).
    #[must_use]
    pub fn peek_io_latch(&self) -> u8 {
        let mut value = self.io_latch;
        for bit in 0..8usize {
            if self.frame_count.saturating_sub(self.io_latch_frame[bit]) > 3 {
                value &= !(1u8 << bit);
            }
        }
        value
    }

    fn decay_io_latch(&mut self) -> u8 {
        let value = self.peek_io_latch();
        self.io_latch = value;
        value
    }

    fn refresh_io_latch(&mut self, value: u8, mask: u8) {
        for bit in 0..8usize {
            let m = 1u8 << bit;
            if (mask & m) != 0 {
                if (value & m) != 0 {
                    self.io_latch |= m;
                } else {
                    self.io_latch &= !m;
                }
                self.io_latch_frame[bit] = self.frame_count;
            }
        }
    }

    const fn rendering_line(&self, timing: NesTimingProfile) -> bool {
        let pre = NesTimebase::new(timing).pre_render_line();
        self.rendering_enabled() && (self.line < 240 || self.line == pre)
    }

    fn increment_v_rendering(&mut self) {
        // Coarse X increment (S-NES-PPU §5).
        if (self.v & 0x001f) == 31 {
            self.v &= !0x001f;
            self.v ^= 0x0400;
        } else {
            self.v += 1;
        }
        // Fine Y / coarse Y increment (S-NES-PPU §5).
        if (self.v & 0x7000) != 0x7000 {
            self.v += 0x1000;
        } else {
            self.v &= !0x7000;
            let mut coarse_y = (self.v & 0x03e0) >> 5;
            if coarse_y == 29 {
                coarse_y = 0;
                self.v ^= 0x0800;
            } else if coarse_y == 31 {
                coarse_y = 0;
            } else {
                coarse_y += 1;
            }
            self.v = (self.v & !0x03e0) | (coarse_y << 5);
        }
    }

    fn increment_v(&mut self, timing: NesTimingProfile) {
        if self.rendering_line(timing) {
            self.increment_v_rendering();
        } else {
            let step: u16 = if (self.ctrl & 0x04) != 0 { 32 } else { 1 };
            self.v = self.v.wrapping_add(step) & 0x7fff;
        }
    }
}

/// Core1 PPU register shell owning CIRAM, primary OAM, and palette RAM blocks.
pub struct PpuRegs {
    pub state: PpuRegState,
    pub ciram: MemBlock,
    pub oam: MemBlock,
    pub palette: MemBlock,
}

/// Events reported when advancing one PPU dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DotEvent {
    /// Set when the dot that just executed opened a new scanline (`dot == 0`).
    pub line_start: Option<u16>,
    /// Set when the dot reached the exclusive `VBlank` frame cut (`(vblank_line, 1)`).
    pub frame_cut: bool,
}

impl PpuRegs {
    /// Construct a cold-powered PPU register shell with deterministic RAM.
    #[must_use]
    pub fn cold(mirroring: Mirroring) -> Self {
        let ciram_len = if mirroring == Mirroring::FourScreen {
            CIRAM_4K
        } else {
            CIRAM_2K
        };
        let ciram = MemBlock::new(
            MemId {
                path: PPU_MEM_PATH,
                key: PPU_CIRAM_KEY,
            },
            MemClass::Volatile,
            ciram_len,
        );
        let oam = MemBlock::new(
            MemId {
                path: PPU_MEM_PATH,
                key: PPU_OAM_KEY,
            },
            MemClass::Volatile,
            OAM_LEN,
        );
        let palette = MemBlock::new(
            MemId {
                path: PPU_MEM_PATH,
                key: PPU_PALETTE_KEY,
            },
            MemClass::Volatile,
            PALETTE_LEN,
        );
        Self {
            state: PpuRegState::cold(),
            ciram,
            oam,
            palette,
        }
    }

    /// Reset PPU state while preserving `v` and palette RAM (`S-NES-PPU` §3).
    pub fn reset(&mut self) {
        self.state.reset_ppu();
    }

    /// Execute the current PPU dot `(line, dot)` and advance to the next dot.
    ///
    /// Returns [`DotEvent`] describing any scanline start or `VBlank` frame cut.
    pub fn tick_dot(&mut self, timing: NesTimingProfile) -> DotEvent {
        let tb = NesTimebase::new(timing);
        let vbl_line = tb.vblank_start_line();
        let pre_line = tb.pre_render_line();
        let total_lines = tb.lines_per_frame();

        let line = self.state.line;
        let dot = self.state.dot;

        // Commit delayed 2nd $2006 `t -> v` transfer after 3 dots (S-NES-PPU §5).
        if self.state.v_update_delay > 0 {
            self.state.v_update_delay -= 1;
            if self.state.v_update_delay == 0 {
                self.state.v = self.state.pending_v;
            }
        }
        // Decrement 6-dot repeated $2007 read suppression counter (S-NES-PPU §4).
        if self.state.ppudata_read_cooldown > 0 {
            self.state.ppudata_read_cooldown -= 1;
        }

        // Warm-up write inhibition releases on first pre-render dot 0 (S-NES-PPU §3).
        if line == pre_line && dot == 0 && self.state.in_warm_up() {
            self.state.set_flag(FLAG_WARM_UP, false);
        }

        let mut frame_cut = false;
        if line == vbl_line && dot == 1 {
            if (self.state.flags & FLAG_SUPPRESS_VBL) == 0 {
                self.state.set_flag(FLAG_VBLANK, true);
            }
            self.state.set_flag(FLAG_SUPPRESS_VBL, false);
            frame_cut = true;
        } else if line == vbl_line && dot == 2 {
            // /NMI pin asserts one dot after VBlank set so $2002 reads on dots 1..=2
            // shorten/suppress /NMI before CPU φ2 recognition (S-NES-PPU §2).
            let assert_nmi = self.state.vblank() && (self.state.ctrl & 0x80) != 0;
            self.state.set_flag(FLAG_NMI_LOW, assert_nmi);
        } else if line == pre_line && dot == 1 {
            self.state.set_flag(FLAG_VBLANK, false);
            self.state.set_flag(FLAG_SPRITE0, false);
            self.state.set_flag(FLAG_OVERFLOW, false);
            self.state.set_flag(FLAG_SUPPRESS_VBL, false);
            self.state.set_flag(FLAG_NMI_LOW, false);
        }

        // Advance raster counter with NTSC odd-frame skip (261, 339) -> (0, 0).
        let skip_odd = timing == NesTimingProfile::Ntsc
            && line == pre_line
            && dot == 339
            && (self.state.frame_count & 1) == 1
            && self.state.rendering_enabled();

        if skip_odd {
            self.state.line = 0;
            self.state.dot = 0;
            self.state.frame_count = self.state.frame_count.wrapping_add(1);
        } else if dot + 1 >= tb.dots_per_line() {
            self.state.dot = 0;
            if line + 1 >= total_lines {
                self.state.line = 0;
                self.state.frame_count = self.state.frame_count.wrapping_add(1);
            } else {
                self.state.line = line + 1;
            }
        } else {
            self.state.dot = dot + 1;
        }

        DotEvent {
            line_start: (dot == 0).then_some(line),
            frame_cut,
        }
    }

    /// Advance the PPU and publish the address change from the delayed PPUADDR transfer.
    pub(crate) fn tick_dot_on_bus(
        &mut self,
        timing: NesTimingProfile,
        board: &mut NesBoard,
        m2_cycle: u64,
    ) -> DotEvent {
        let v = self.state.v & 0x3fff;
        let event = self.tick_dot(timing);
        let next_addr = self.state.v & 0x3fff;
        if next_addr != v {
            board.observe_ppu_addr(next_addr, m2_cycle);
        }
        event
    }

    /// CPU read of a PPU register `$2000–$3FFF` (mirrored every 8 bytes).
    pub(crate) fn read_reg_on_bus(
        &mut self,
        addr: u16,
        timing: NesTimingProfile,
        board: &mut NesBoard,
        m2_cycle: u64,
    ) -> u8 {
        let v = self.state.v & 0x3fff;
        let value = self.read_reg_with(addr, timing, |ppu, addr14| {
            board.observe_ppu_addr(addr14, m2_cycle);
            let external = external_read_addr(addr14);
            board.read_ppu(external, ppu.ciram_window(external), m2_cycle)
        });
        let next_addr = self.state.v & 0x3fff;
        if next_addr != v {
            board.observe_ppu_addr(next_addr, m2_cycle);
        }
        value
    }

    #[cfg(test)]
    pub(crate) fn read_reg(&mut self, addr: u16, timing: NesTimingProfile, cart: &NromCart) -> u8 {
        self.read_reg_with(addr, timing, |ppu, addr14| {
            let external = external_read_addr(addr14);
            cart.peek_ppu(external, ppu.ciram_window(external))
        })
    }

    fn read_reg_with(
        &mut self,
        addr: u16,
        timing: NesTimingProfile,
        read_external: impl FnOnce(&Self, u16) -> u8,
    ) -> u8 {
        let latch = self.state.decay_io_latch();
        match addr & 0x0007 {
            0x0002 => {
                // PPUSTATUS read (S-NES-PPU §§2, 4).
                // Note: `state.(line, dot)` is the *next* dot about to run; the most recently
                // executed dot is `(prev_line, prev_dot)`. Check current/just-run boundary.
                let tb = NesTimebase::new(timing);
                let vbl_line = tb.vblank_start_line();
                let (cur_line, cur_dot) = self.current_dot_position(timing);

                let status_high = if cur_line == vbl_line && cur_dot == 0 {
                    // Dot 0 race: returns VBlank=0 and suppresses set at dot 1 + NMI.
                    self.state.set_flag(FLAG_SUPPRESS_VBL, true);
                    self.state.set_flag(FLAG_VBLANK, false);
                    self.state.set_flag(FLAG_NMI_LOW, false);
                    (u8::from(self.state.sprite0_hit()) << 6)
                        | (u8::from(self.state.sprite_overflow()) << 5)
                } else {
                    let vbl = u8::from(self.state.vblank()) << 7;
                    let s0 = u8::from(self.state.sprite0_hit()) << 6;
                    let ovf = u8::from(self.state.sprite_overflow()) << 5;
                    self.state.set_flag(FLAG_VBLANK, false);
                    self.state.set_flag(FLAG_NMI_LOW, false);
                    vbl | s0 | ovf
                };
                self.state.set_flag(FLAG_W, false);
                let value = status_high | (latch & 0x1f);
                self.state.refresh_io_latch(value, 0xe0);
                value
            }
            0x0004 => {
                // OAMDATA read (S-NES-PPU §7).
                let idx = usize::from(self.state.oam_addr);
                let mut value = self.oam.get(idx).unwrap_or(0);
                if (idx & 3) == 2 {
                    value &= 0xe3;
                }
                self.state.refresh_io_latch(value, 0xff);
                value
            }
            0x0007 => {
                // PPUDATA read (S-NES-PPU §4).
                if self.state.ppudata_read_cooldown > 0 {
                    return latch;
                }
                self.state.ppudata_read_cooldown = 6;
                let vaddr = self.state.v & 0x3fff;
                let external = read_external(self, vaddr);
                let result = if vaddr >= 0x3f00 {
                    let pal_idx = palette_index(vaddr);
                    let raw_pal = self.palette.get(pal_idx).unwrap_or(0) & 0x3f;
                    let masked = if (self.state.mask & 0x01) != 0 {
                        raw_pal & 0x30
                    } else {
                        raw_pal
                    };
                    self.state.read_buffer = external;
                    let out = (masked & 0x3f) | (latch & 0xc0);
                    self.state.refresh_io_latch(out, 0x3f);
                    out
                } else {
                    let out = self.state.read_buffer;
                    self.state.read_buffer = external;
                    self.state.refresh_io_latch(out, 0xff);
                    out
                };
                self.state.increment_v(timing);
                result
            }
            _ => {
                // Write-only ports ($2000, $2001, $2003, $2005, $2006) return PPU open bus.
                latch
            }
        }
    }

    /// CPU write to a PPU register `$2000–$3FFF` (mirrored every 8 bytes).
    pub(crate) fn write_reg_on_bus(
        &mut self,
        addr: u16,
        value: u8,
        timing: NesTimingProfile,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
    ) {
        // Every PPU port write refreshes all 8 bits of the I/O latch, including
        // $2002 and warm-up-inhibited writes (S-NES-PPU §§3, 4).
        self.state.refresh_io_latch(value, 0xff);

        match addr & 0x0007 {
            0x0000 => {
                if self.state.in_warm_up() {
                    return;
                }
                self.state.ctrl = value;
                self.state.t = (self.state.t & !0x0c00) | (u16::from(value & 0x03) << 10);
                let assert_nmi = self.state.vblank() && (value & 0x80) != 0;
                self.state.set_flag(FLAG_NMI_LOW, assert_nmi);
            }
            0x0001 => {
                if self.state.in_warm_up() {
                    return;
                }
                let was_rendering = self.state.rendering_enabled();
                self.state.mask = value;
                if was_rendering && !self.state.rendering_enabled() {
                    board.observe_ppu_addr(self.state.v & 0x3fff, m2_cycle);
                }
            }
            0x0002 => {
                // Read-only; latch already refreshed.
            }
            0x0003 => {
                self.state.oam_addr = value;
            }
            0x0004 => {
                if self.state.rendering_line(timing) {
                    // During active rendering, $2004 writes ignore data and add 4 (S-NES-PPU §7).
                    self.state.oam_addr = self.state.oam_addr.wrapping_add(4);
                } else {
                    let idx = usize::from(self.state.oam_addr);
                    let written = self.oam.set(idx, value);
                    debug_assert!(written);
                    self.state.oam_addr = self.state.oam_addr.wrapping_add(1);
                }
            }
            0x0005 => {
                if self.state.in_warm_up() {
                    return;
                }
                if !self.state.write_toggle() {
                    self.state.t = (self.state.t & !0x001f) | u16::from(value >> 3);
                    self.state.fine_x = value & 0x07;
                    self.state.set_flag(FLAG_W, true);
                } else {
                    self.state.t = (self.state.t & !0x73e0)
                        | (u16::from(value & 0x07) << 12)
                        | (u16::from(value & 0xf8) << 2);
                    self.state.set_flag(FLAG_W, false);
                }
            }
            0x0006 => {
                if self.state.in_warm_up() {
                    return;
                }
                if !self.state.write_toggle() {
                    self.state.t = (self.state.t & 0x00ff) | (u16::from(value & 0x3f) << 8);
                    self.state.set_flag(FLAG_W, true);
                } else {
                    self.state.t = (self.state.t & 0xff00) | u16::from(value);
                    self.state.set_flag(FLAG_W, false);
                    // Delayed 3-dot `t -> v` transfer (S-NES-PPU §5).
                    self.state.pending_v = self.state.t;
                    self.state.v_update_delay = 3;
                }
            }
            0x0007 => {
                let vaddr = self.state.v & 0x3fff;
                board.observe_ppu_addr(vaddr, m2_cycle);
                if vaddr >= 0x3f00 {
                    let pal_idx = palette_index(vaddr);
                    let written = self.palette.set(pal_idx, value & 0x3f);
                    debug_assert!(written);
                } else {
                    self.write_vram_external(vaddr, value, board, m2_cycle);
                }
                self.state.increment_v(timing);
                let next_addr = self.state.v & 0x3fff;
                if next_addr != vaddr {
                    board.observe_ppu_addr(next_addr, m2_cycle);
                }
            }
            _ => unreachable!("addr & 7 is in 0..=7"),
        }
    }

    #[cfg(test)]
    pub(crate) fn write_reg(
        &mut self,
        addr: u16,
        value: u8,
        timing: NesTimingProfile,
        board: &mut impl NesBoardTrait,
    ) {
        self.write_reg_on_bus(addr, value, timing, board, 0);
    }

    /// Side-effect-free peek of a PPU CPU-facing register (`$2000–$3FFF`).
    #[must_use]
    pub fn peek_reg(&self, addr: u16) -> u8 {
        let latch = self.state.peek_io_latch();
        match addr & 0x0007 {
            0x0002 => {
                let vbl = u8::from(self.state.vblank()) << 7;
                let s0 = u8::from(self.state.sprite0_hit()) << 6;
                let ovf = u8::from(self.state.sprite_overflow()) << 5;
                vbl | s0 | ovf | (latch & 0x1f)
            }
            0x0004 => {
                let idx = usize::from(self.state.oam_addr);
                let mut value = self.oam.get(idx).unwrap_or(0);
                if (idx & 3) == 2 {
                    value &= 0xe3;
                }
                value
            }
            0x0007 => {
                let vaddr = self.state.v & 0x3fff;
                if vaddr >= 0x3f00 {
                    let pal_idx = palette_index(vaddr);
                    let raw_pal = self.palette.get(pal_idx).unwrap_or(0) & 0x3f;
                    let masked = if (self.state.mask & 0x01) != 0 {
                        raw_pal & 0x30
                    } else {
                        raw_pal
                    };
                    (masked & 0x3f) | (latch & 0xc0)
                } else {
                    self.state.read_buffer
                }
            }
            _ => latch,
        }
    }

    /// Side-effect-free peek of 14-bit PPU address space (`$0000–$3FFF`).
    #[must_use]
    pub fn peek_ppu(&self, addr14: u16, board: &NesBoard) -> u8 {
        let addr = addr14 & 0x3fff;
        if addr < 0x3f00 {
            board.peek_ppu(addr, self.ciram_window(addr))
        } else {
            let pal_idx = palette_index(addr);
            self.palette.get(pal_idx).unwrap_or(0) & 0x3f
        }
    }

    /// Side-effect-free peek of primary OAM byte `index` (attribute bits 4:2 masked).
    #[must_use]
    pub fn peek_oam(&self, index: u8) -> u8 {
        let idx = usize::from(index);
        let value = self.oam.get(idx).unwrap_or(0);
        if (idx & 3) == 2 { value & 0xe3 } else { value }
    }

    /// Side-effect-free peek of palette RAM entry `0..=31` (aliases resolved).
    #[must_use]
    pub fn peek_palette(&self, index: u8) -> u8 {
        let pal_idx = palette_index(0x3f00 | u16::from(index));
        self.palette.get(pal_idx).unwrap_or(0) & 0x3f
    }

    /// The `(line, dot)` of the most recently executed PPU dot (or `(0, 0)` at power-on).
    #[must_use]
    pub fn current_dot_position(&self, timing: NesTimingProfile) -> (u16, u16) {
        let tb = NesTimebase::new(timing);
        if self.state.dot > 0 {
            (self.state.line, self.state.dot - 1)
        } else if self.state.line > 0 {
            (self.state.line - 1, tb.dots_per_line() - 1)
        } else if self.state.frame_count > 0 {
            (tb.lines_per_frame() - 1, tb.dots_per_line() - 1)
        } else {
            (0, 0)
        }
    }

    /// Dots remaining from the current next-to-run `(line, dot)` until the next
    /// exclusive `VBlank` frame cut `(vblank_line, 1)` (at least 1 dot).
    #[must_use]
    pub fn dots_until_next_frame_cut(&self, timing: NesTimingProfile) -> u64 {
        let tb = NesTimebase::new(timing);
        let dots_per_line = u64::from(tb.dots_per_line());
        let total_lines = u64::from(tb.lines_per_frame());
        let vbl_line = u64::from(tb.vblank_start_line());

        let cur = u64::from(self.state.line) * dots_per_line + u64::from(self.state.dot);
        let target = vbl_line * dots_per_line + 1;
        if cur < target {
            target - cur
        } else {
            let skip = u64::from(
                timing == NesTimingProfile::Ntsc
                    && (self.state.frame_count & 1) == 1
                    && self.state.rendering_enabled(),
            );
            let frame_dots = total_lines * dots_per_line - skip;
            frame_dots.saturating_sub(cur) + target
        }
    }

    fn ciram_window_start(&self, addr14: u16) -> usize {
        // Preserve the single 4 KiB Core1 block for legacy four-screen images.
        if self.ciram.len() == CIRAM_4K {
            usize::from(addr14 & 0x0800)
        } else {
            0
        }
    }

    fn ciram_window(&self, addr14: u16) -> &[u8; CIRAM_2K] {
        let start = self.ciram_window_start(addr14);
        self.ciram.bytes()[start..start + CIRAM_2K]
            .try_into()
            .expect("fixed Core1 nametable RAM window")
    }

    fn write_vram_external(
        &mut self,
        addr14: u16,
        value: u8,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
    ) {
        // Commit changes through MemBlock's checkpoint write barrier.
        let original = self.ciram_window(addr14);
        let mut ciram = *original;
        board.write_ppu(addr14, value, &mut ciram, m2_cycle);
        if &ciram != original {
            let written = self.ciram.write(self.ciram_window_start(addr14), &ciram);
            debug_assert!(written);
        }
    }
}

const fn external_read_addr(addr14: u16) -> u16 {
    // Palette reads refill the PPUDATA buffer from the nametable underneath.
    if addr14 >= 0x3f00 {
        addr14 & !0x1000
    } else {
        addr14
    }
}

/// Map a PPU palette address `$3F00–$3FFF` to its 32-byte index with hardware
/// mirrors `$3F10/$3F14/$3F18/$3F1C -> $3F00/$3F04/$3F08/$3F0C` (`S-NES-PPU` §8).
#[must_use]
pub const fn palette_index(addr14: u16) -> usize {
    let idx = usize::from(addr14 & 0x001f);
    match idx {
        0x10 | 0x14 | 0x18 | 0x1c => idx - 0x10,
        _ => idx,
    }
}
