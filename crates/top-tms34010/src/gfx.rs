// SPDX-License-Identifier: MPL-2.0
//! TMS34010 2D graphics pipeline: all 22 `PPOP` raster/arithmetic operations,
//! `PMASK`, post-`PPOP` transparency, window checking modes `0..=3`, `PSIZE`,
//! `CONVSP`/`CONVDP`, `PIXT`, `DRAV`, `LINE`, `FILL`, and `PIXBLT`.

use crate::alu::add_xy_raw;
use crate::bus::Tms34010Bus;
use crate::cpu::Tms34010;
use crate::regs::{
    CONTROL_PBH, CONTROL_PBV, CONTROL_PPOP_SHIFT, CONTROL_T, CONTROL_W_SHIFT, DPYCTL_SRT, INT_WV,
    IoReg, ST_PB, b_reg,
};
use crate::state::{GfxContinuation, GfxOpKind};

/// Evaluate one of the 22 TMS34010 pixel-processing operations (`PPOP` `0x00..=0x15`)
/// on masked source `s` and destination `d` pixels of width defined by `pixel_mask`.
#[must_use]
pub const fn apply_ppop(ppop: u8, s: u16, d: u16, pixel_mask: u16) -> u16 {
    let s = s & pixel_mask;
    let d = d & pixel_mask;
    let res = match ppop & 0x1F {
        0x01 => s & d,             // S & D
        0x02 => s & !d,            // S & ~D
        0x03 => 0,                 // 0 (zero)
        0x04 => s | !d,            // S | ~D
        0x05 => !(s ^ d),          // ~(S ^ D) (XNOR)
        0x06 => !d,                // ~D
        0x07 => !(s | d),          // ~(S | D) (NOR)
        0x08 => s | d,             // S | D
        0x09 => d,                 // D (NOP)
        0x0A => s ^ d,             // S ^ D (XOR)
        0x0B => !s & d,            // ~S & D
        0x0C => pixel_mask,        // 1 (ones)
        0x0D => !s | d,            // ~S | D
        0x0E => !(s & d),          // ~(S & D) (NAND)
        0x0F => !s,                // ~S
        0x10 => s.wrapping_add(d), // ADD (modulo 2^PSIZE)
        0x11 => {
            // ADDS (unsigned saturating add)
            let sum = (s as u32) + (d as u32);
            if sum > (pixel_mask as u32) {
                pixel_mask
            } else {
                sum as u16
            }
        }
        0x12 => d.wrapping_sub(s),   // SUB (D - S modulo 2^PSIZE)
        0x13 => d.saturating_sub(s), // SUBS (unsigned saturating D - S)
        0x14 => {
            // MAX(S, D)
            if s > d { s } else { d }
        }
        0x15 => {
            // MIN(S, D)
            if s < d { s } else { d }
        }
        // 0x00 (replace) and reserved codes 0x16..=0x1F pass source through.
        _ => s,
    };
    res & pixel_mask
}

/// Normalize `PSIZE` register to legal `(bits, shift, mask)`.
#[must_use]
pub const fn psize_params(raw_psize: u16) -> (u32, u32, u16) {
    match raw_psize & 0x1F {
        1 => (1, 0, 0x0001),
        2 => (2, 1, 0x0003),
        4 => (4, 2, 0x000F),
        8 => (8, 3, 0x00FF),
        _ => (16, 4, 0xFFFF),
    }
}

/// Convert a `CONVSP` or `CONVDP` register value into the row pitch bit-shift.
///
/// Per TI TMS34010 §6.19, `pitch = 1 << (~conv & 0x1F)`.
#[must_use]
pub const fn conv_pitch_shift(conv: u16) -> u32 {
    ((!conv) & 0x1F) as u32
}

/// Convert an XY packed coordinate `(y:i16, x:i16)` to a 32-bit linear bit address.
#[must_use]
pub const fn xy_to_linear(xy: u32, offset: u32, conv_reg: u16, psize_reg: u16) -> u32 {
    let (_, pshift, _) = psize_params(psize_reg);
    let y_shift = conv_pitch_shift(conv_reg);
    let x = (xy as i16) as i32 as u32;
    let y = ((xy >> 16) as i16) as i32 as u32;
    offset
        .wrapping_add(y.wrapping_shl(y_shift))
        .wrapping_add(x.wrapping_shl(pshift))
}

/// Compute row-advanced architectural `SADDR`/`DADDR` from immutable `origin`
/// for completed row count `rows_done`, avoiding double-advancement across
/// mid-row or between-row yields.
const fn row_advanced_addr(origin: u32, rows_done: u16, is_xy: bool, pitch: u32, pbv: bool) -> u32 {
    let dy = if pbv {
        -(rows_done as i32)
    } else {
        rows_done as i32
    };
    if is_xy {
        let y = ((origin >> 16) as i16).wrapping_add(dy as i16);
        (((y as u16) as u32) << 16) | (origin & 0xFFFF)
    } else {
        origin.wrapping_add((dy as u32).wrapping_mul(pitch))
    }
}

impl Tms34010 {
    #[inline]
    pub(crate) fn srt_enabled(&self) -> bool {
        (self.state.io[IoReg::Dpyctl.index()] & DPYCTL_SRT) != 0
    }

    #[inline]
    fn control_ppop(&self) -> u8 {
        ((self.state.io[IoReg::Control.index()] >> CONTROL_PPOP_SHIFT) & 0x1F) as u8
    }

    #[inline]
    fn control_window_mode(&self) -> u8 {
        ((self.state.io[IoReg::Control.index()] >> CONTROL_W_SHIFT) & 0x03) as u8
    }

    #[inline]
    fn control_transparency(&self) -> bool {
        (self.state.io[IoReg::Control.index()] & CONTROL_T) != 0
    }

    #[inline]
    fn point_in_window(&self, x: i16, y: i16) -> bool {
        let wstart = self.state.regs.b[b_reg::WSTART];
        let wend = self.state.regs.b[b_reg::WEND];
        let x0 = wstart as i16;
        let y0 = (wstart >> 16) as i16;
        let x1 = wend as i16;
        let y1 = (wend >> 16) as i16;
        x >= x0 && x <= x1 && y >= y0 && y <= y1
    }

    /// Read a single `PSIZE`-bit pixel from linear bit address `bit_addr`.
    pub(crate) fn read_pixel_linear(&mut self, bus: &mut impl Tms34010Bus, bit_addr: u32) -> u16 {
        let (psize, _, mask) = psize_params(self.state.io[IoReg::Psize.index()]);
        let val = self.read_pixel_field(bus, bit_addr, psize);
        (val as u16) & mask
    }

    /// Write a single `PSIZE`-bit pixel to linear bit address `bit_addr`, applying
    /// `PPOP`, `PMASK`, post-`PPOP` transparency (`CONTROL.T`), and `DPYCTL.SRT`.
    pub(crate) fn write_pixel_linear(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        src_pixel: u16,
    ) {
        let (psize, _, pixel_mask) = psize_params(self.state.io[IoReg::Psize.index()]);
        let ppop = self.control_ppop();
        let pmask = self.state.io[IoReg::Pmask.index()];
        let active_mask = (!pmask) & pixel_mask;
        let transparency = self.control_transparency();

        // When SRT is active, a pixel write issues a single VRAM shift-register-
        // to-memory transfer cycle without a preceding pixel read (which would
        // spuriously trigger `to_shiftreg`). See TI SPVU001A §8.5 and `U-6451`.
        if self.srt_enabled() {
            let s = src_pixel & pixel_mask;
            let out = apply_ppop(ppop, s, 0, pixel_mask) & active_mask;
            if transparency && out == 0 {
                return;
            }
            self.write_pixel_field_srt(bus, bit_addr, psize, u32::from(out));
            return;
        }

        // Only read destination pixel if PPOP, PMASK, or partial-plane preservation needs it.
        let needs_dst = ppop != 0x00 || active_mask != pixel_mask;
        let dst_pixel = if needs_dst {
            self.read_pixel_linear(bus, bit_addr)
        } else {
            0
        };

        // Post-PPOP + PMASK transparency test (TI SPVU001A p. 170):
        // Transparency checks whether the processed active planes evaluate to 0.
        let processed = apply_ppop(ppop, src_pixel, dst_pixel, pixel_mask);
        let active_res = processed & active_mask;
        if transparency && active_res == 0 {
            return;
        }

        let final_pixel = (dst_pixel & !active_mask) | active_res;
        self.write_pixel_field(bus, bit_addr, psize, u32::from(final_pixel));
    }

    /// Write a single pixel at XY coordinate `xy` with window-checking modes `0..=3`.
    ///
    /// Returns `true` if a window violation aborted the operation (`W=1` hit or `W=2` miss).
    pub(crate) fn write_pixel_xy(
        &mut self,
        bus: &mut impl Tms34010Bus,
        xy: u32,
        src_pixel: u16,
    ) -> bool {
        let x = xy as i16;
        let y = (xy >> 16) as i16;
        let wmode = self.control_window_mode();
        match wmode {
            0 => {}
            1 => {
                // Pick / hit-detect mode: inhibit all writes, raise WVP on inside hit.
                if self.point_in_window(x, y) {
                    self.state.io[IoReg::Intpend.index()] |= INT_WV;
                    return true;
                }
                return false;
            }
            2 => {
                // Abort mode: raise WVP and inhibit write on outside pixel.
                if !self.point_in_window(x, y) {
                    self.state.io[IoReg::Intpend.index()] |= INT_WV;
                    return true;
                }
            }
            _ => {
                // Mode 3: clip silently to window.
                if !self.point_in_window(x, y) {
                    return false;
                }
            }
        }
        let addr = xy_to_linear(
            xy,
            self.state.regs.b[b_reg::OFFSET],
            self.state.io[IoReg::Convdp.index()],
            self.state.io[IoReg::Psize.index()],
        );
        self.write_pixel_linear(bus, addr, src_pixel);
        false
    }

    /// Execute `PIXT` (all 6 variants) and `DRAV`.
    pub(crate) fn exec_pixt_or_drav(&mut self, bus: &mut impl Tms34010Bus, op: u16) -> u32 {
        let src_reg = ((op >> 5) & 0x0F) as usize;
        let dst_reg = (op & 0x0F) as usize;
        let file = ((op >> 4) & 1) as u8;
        let sub = (op >> 9) & 0x07;

        let src_val = self.read_reg(file, src_reg);
        let dst_val = self.read_reg(file, dst_reg);
        let offset = self.state.regs.b[b_reg::OFFSET];
        let src_conv = self.state.io[IoReg::Convsp.index()];
        let psize = self.state.io[IoReg::Psize.index()];

        let start_cycles = self.state.cycles;
        match sub {
            0 => {
                // 1111 000: PIXT Rs, *Rd.XY
                let _ = self.write_pixel_xy(bus, dst_val, src_val as u16);
            }
            1 => {
                // 1111 001: PIXT *Rs.XY, Rd (source XY uses CONVSP!)
                let addr = xy_to_linear(src_val, offset, src_conv, psize);
                let px = self.read_pixel_linear(bus, addr);
                self.write_reg(file, dst_reg, u32::from(px));
            }
            2 => {
                // 1111 010: PIXT *Rs.XY, *Rd.XY
                let saddr = xy_to_linear(src_val, offset, src_conv, psize);
                let px = self.read_pixel_linear(bus, saddr);
                let _ = self.write_pixel_xy(bus, dst_val, px);
            }
            3 => {
                // 1111 011: DRAV Rs, Rd — draw COLOR1 at *Rd.XY, then Rd = ADDXY(Rd, Rs)
                let color1 = self.state.regs.b[b_reg::COLOR1] as u16;
                let _ = self.write_pixel_xy(bus, dst_val, color1);
                let next_xy = add_xy_raw(dst_val, src_val);
                self.write_reg(file, dst_reg, next_xy);
            }
            4 => {
                // 1111 100: PIXT Rs, *Rd (linear)
                self.write_pixel_linear(bus, dst_val, src_val as u16);
            }
            5 => {
                // 1111 101: PIXT *Rs, Rd (linear)
                let px = self.read_pixel_linear(bus, src_val);
                self.write_reg(file, dst_reg, u32::from(px));
            }
            6 => {
                // 1111 110: PIXT *Rs, *Rd (linear)
                let px = self.read_pixel_linear(bus, src_val);
                self.write_pixel_linear(bus, dst_val, px);
            }
            _ => {}
        }
        let elapsed = (self.state.cycles - start_cycles) as u32;
        elapsed.max(1)
    }

    /// Continue an in-flight `FILL` / `PIXBLT` / `LINE` slice without
    /// re-fetching the opcode word.
    pub(crate) fn continue_in_flight_gfx(&mut self, bus: &mut impl Tms34010Bus) -> u16 {
        let kind = self.state.gfx.kind;
        let opcode = self.state.gfx.opcode;
        let insn_pc = self.state.gfx.insn_pc;
        match kind {
            GfxOpKind::Line0 => self.exec_line(bus, false, insn_pc, opcode),
            GfxOpKind::Line1 => self.exec_line(bus, true, insn_pc, opcode),
            GfxOpKind::None => {}
            _ => self.exec_pixblt_or_fill(bus, kind, insn_pc, opcode),
        }
        opcode
    }

    /// Execute one bounded pixel slice of `LINE Z` (`0xDF1A` for `Z=0`, `0xDF9A`
    /// for `Z=1`), yielding after each pixel so callers can advance CRT/board
    /// timing and assert external interrupts between pixels.
    pub(crate) fn exec_line(
        &mut self,
        bus: &mut impl Tms34010Bus,
        z_alg: bool,
        insn_pc: u32,
        opcode: u16,
    ) {
        let expected_kind = if z_alg {
            GfxOpKind::Line1
        } else {
            GfxOpKind::Line0
        };
        if (self.state.regs.st & ST_PB) == 0 || self.state.gfx.kind != expected_kind {
            self.state.gfx = GfxContinuation {
                kind: expected_kind,
                cur_x: 0,
                cur_y: 0,
                width: 0,
                height: 0,
                src_origin: 0,
                dst_origin: 0,
                insn_pc,
                opcode,
                in_flight: true,
            };
            self.state.regs.st |= ST_PB;
        } else {
            self.state.gfx.insn_pc = insn_pc;
            self.state.gfx.opcode = opcode;
            self.state.gfx.in_flight = true;
        }

        let count = self.state.regs.b[b_reg::COUNT] as u16;
        if count == 0 {
            self.finish_gfx(insn_pc);
            return;
        }

        let a = i32::from(self.state.regs.b[b_reg::DYDX] as u16);
        let b = i32::from((self.state.regs.b[b_reg::DYDX] >> 16) as u16);
        let inc1 = self.state.regs.b[b_reg::INC1];
        let inc2 = self.state.regs.b[b_reg::INC2];
        let color1 = self.state.regs.b[b_reg::COLOR1] as u16;
        let two_b = b.wrapping_mul(2);
        let two_b_minus_a = b.wrapping_sub(a).wrapping_mul(2);

        let daddr = self.state.regs.b[b_reg::DADDR];
        let aborted = self.write_pixel_xy(bus, daddr, color1);
        self.advance_cycles(1);
        if aborted {
            self.finish_gfx(insn_pc);
            return;
        }

        let d = self.state.regs.b[b_reg::SADDR] as i32;
        let take_major_only = if z_alg { d <= 0 } else { d < 0 };
        let (next_daddr, next_d) = if take_major_only {
            (add_xy_raw(daddr, inc2), d.wrapping_add(two_b))
        } else {
            (add_xy_raw(daddr, inc1), d.wrapping_add(two_b_minus_a))
        };
        self.state.regs.b[b_reg::DADDR] = next_daddr;
        self.state.regs.b[b_reg::SADDR] = next_d as u32;
        let rem = count.wrapping_sub(1);
        self.state.regs.b[b_reg::COUNT] =
            (self.state.regs.b[b_reg::COUNT] & 0xFFFF_0000) | u32::from(rem);

        if rem == 0 {
            self.finish_gfx(insn_pc);
        } else {
            // Yield with PC still pointing at LINE so interrupts can preempt
            // cleanly between pixels and RETI resumes seamlessly.
            self.state.regs.pc = insn_pc;
        }
    }

    /// Execute one bounded pixel slice of `FILL L`/`XY` or `PIXBLT` (`L,L`,
    /// `L,XY`, `XY,L`, `XY,XY`, `B,L`, `B,XY`), yielding between pixels so
    /// external interrupts can preempt cleanly with consistent architectural
    /// `SADDR`/`DADDR`/`DYDX` progress.
    #[expect(
        clippy::too_many_lines,
        reason = "unified resumable PIXBLT/FILL raster step across L/XY/B modes"
    )]
    pub(crate) fn exec_pixblt_or_fill(
        &mut self,
        bus: &mut impl Tms34010Bus,
        kind: GfxOpKind,
        insn_pc: u32,
        opcode: u16,
    ) {
        let is_fill = matches!(kind, GfxOpKind::FillL | GfxOpKind::FillXy);
        let is_expand = matches!(kind, GfxOpKind::PixBltBL | GfxOpKind::PixBltBXy);
        let dst_is_xy = matches!(
            kind,
            GfxOpKind::FillXy | GfxOpKind::PixBltLXy | GfxOpKind::PixBltXyXy | GfxOpKind::PixBltBXy
        );
        let src_is_xy = matches!(kind, GfxOpKind::PixBltXyL | GfxOpKind::PixBltXyXy);

        // PBH/PBV apply to pixel-to-pixel PIXBLT forms, not FILL or PIXBLT B.
        let ctrl = self.state.io[IoReg::Control.index()];
        let pbh = !is_fill && !is_expand && (ctrl & CONTROL_PBH) != 0;
        let pbv = !is_fill && !is_expand && (ctrl & CONTROL_PBV) != 0;

        let resuming = (self.state.regs.st & ST_PB) != 0 && self.state.gfx.kind == kind;
        if resuming {
            self.state.gfx.insn_pc = insn_pc;
            self.state.gfx.opcode = opcode;
            self.state.gfx.in_flight = true;
        } else {
            let dydx = self.state.regs.b[b_reg::DYDX];
            let width = dydx as u16;
            let height = (dydx >> 16) as u16;
            if width == 0 || height == 0 {
                self.finish_gfx(insn_pc);
                return;
            }

            // Pre-check window modes 1 and 2 for XY destination rectangles.
            if dst_is_xy {
                let wmode = self.control_window_mode();
                if wmode == 1 || wmode == 2 {
                    let daddr = self.state.regs.b[b_reg::DADDR];
                    let x0 = i32::from(daddr as i16);
                    let y0 = i32::from((daddr >> 16) as i16);
                    let w_span = i32::from(width) - 1;
                    let h_span = i32::from(height) - 1;
                    let (rect_left, rect_right) = if pbh {
                        (x0 - w_span, x0)
                    } else {
                        (x0, x0 + w_span)
                    };
                    let (rect_top, rect_bottom) = if pbv {
                        (y0 - h_span, y0)
                    } else {
                        (y0, y0 + h_span)
                    };
                    let wstart = self.state.regs.b[b_reg::WSTART];
                    let wend = self.state.regs.b[b_reg::WEND];
                    let win_left = i32::from(wstart as i16);
                    let win_top = i32::from((wstart >> 16) as i16);
                    let win_right = i32::from(wend as i16);
                    let win_bottom = i32::from((wend >> 16) as i16);

                    if wmode == 1 {
                        // Mode 1: inhibit ALL pixel writes; set WVP if rectangle
                        // overlaps [WSTART, WEND].
                        let overlaps = rect_right >= win_left
                            && rect_left <= win_right
                            && rect_bottom >= win_top
                            && rect_top <= win_bottom;
                        if overlaps {
                            self.state.io[IoReg::Intpend.index()] |= INT_WV;
                        }
                        self.finish_gfx(insn_pc);
                        return;
                    }
                    // Mode 2: abort entire PIXBLT/FILL and set WVP if ANY corner
                    // lies outside [WSTART, WEND].
                    let outside = rect_left < win_left
                        || rect_right > win_right
                        || rect_top < win_top
                        || rect_bottom > win_bottom;
                    if outside {
                        self.state.io[IoReg::Intpend.index()] |= INT_WV;
                        self.finish_gfx(insn_pc);
                        return;
                    }
                }
            }

            self.state.gfx = GfxContinuation {
                kind,
                cur_x: 0,
                cur_y: 0,
                width,
                height,
                src_origin: self.state.regs.b[b_reg::SADDR],
                dst_origin: self.state.regs.b[b_reg::DADDR],
                insn_pc,
                opcode,
                in_flight: true,
            };
            self.state.regs.st |= ST_PB;
        }

        let (psize, _, _) = psize_params(self.state.io[IoReg::Psize.index()]);
        let src_pitch = self.state.regs.b[b_reg::SPTCH];
        let dst_pitch = self.state.regs.b[b_reg::DPTCH];
        let offset = self.state.regs.b[b_reg::OFFSET];
        let src_conv = self.state.io[IoReg::Convsp.index()];
        let dst_conv = self.state.io[IoReg::Convdp.index()];
        let psize_reg = self.state.io[IoReg::Psize.index()];
        let color0 = self.state.regs.b[b_reg::COLOR0] as u16;
        let color1 = self.state.regs.b[b_reg::COLOR1] as u16;
        let wmode = self.control_window_mode();

        let width = self.state.gfx.width;
        let height = self.state.gfx.height;
        let src_origin = self.state.gfx.src_origin;
        let dst_origin = self.state.gfx.dst_origin;

        // Defensive guard against non-progressing cursors (validated on
        // savestate restore, and also guaranteed to advance or finish here).
        if width == 0 || height == 0 || self.state.gfx.cur_y >= height {
            self.finish_gfx(insn_pc);
            return;
        }
        if self.state.gfx.cur_x >= width {
            self.state.gfx.cur_x = 0;
            self.state.gfx.cur_y = self.state.gfx.cur_y.wrapping_add(1);
            if self.state.gfx.cur_y >= height {
                self.state.regs.b[b_reg::DYDX] = u32::from(width);
                if !is_fill {
                    self.state.regs.b[b_reg::SADDR] =
                        row_advanced_addr(src_origin, height, src_is_xy, src_pitch, pbv);
                }
                self.state.regs.b[b_reg::DADDR] =
                    row_advanced_addr(dst_origin, height, dst_is_xy, dst_pitch, pbv);
                self.finish_gfx(insn_pc);
                return;
            }
        }

        let row = self.state.gfx.cur_y;
        let col = self.state.gfx.cur_x;
        let row_delta = if pbv { -i32::from(row) } else { i32::from(row) };
        let col_delta = if pbh { -i32::from(col) } else { i32::from(col) };

        let mut draw_this_pixel = true;
        let dst_bit_addr = if dst_is_xy {
            let dx = (dst_origin as i16).wrapping_add(col_delta as i16);
            let dy = ((dst_origin >> 16) as i16).wrapping_add(row_delta as i16);
            if wmode == 3 && !self.point_in_window(dx, dy) {
                draw_this_pixel = false;
            }
            let dxy = (u32::from(dy as u16) << 16) | u32::from(dx as u16);
            xy_to_linear(dxy, offset, dst_conv, psize_reg)
        } else {
            let row_off = (row_delta as u32).wrapping_mul(dst_pitch);
            let col_off = (col_delta as u32).wrapping_mul(psize);
            dst_origin.wrapping_add(row_off).wrapping_add(col_off)
        };

        if draw_this_pixel {
            let src_pixel = if is_fill {
                color1
            } else if is_expand {
                let bit_pos = src_origin
                    .wrapping_add(u32::from(row).wrapping_mul(src_pitch))
                    .wrapping_add(u32::from(col));
                let bit = self.read_pixel_field(bus, bit_pos, 1) & 1;
                if bit != 0 { color1 } else { color0 }
            } else if src_is_xy {
                let sx = (src_origin as i16).wrapping_add(col_delta as i16);
                let sy = ((src_origin >> 16) as i16).wrapping_add(row_delta as i16);
                let sxy = (u32::from(sy as u16) << 16) | u32::from(sx as u16);
                let saddr = xy_to_linear(sxy, offset, src_conv, psize_reg);
                self.read_pixel_linear(bus, saddr)
            } else {
                let row_off = (row_delta as u32).wrapping_mul(src_pitch);
                let col_off = (col_delta as u32).wrapping_mul(psize);
                let saddr = src_origin.wrapping_add(row_off).wrapping_add(col_off);
                self.read_pixel_linear(bus, saddr)
            };

            self.write_pixel_linear(bus, dst_bit_addr, src_pixel);
        }

        // Route internal pixel cycle through `advance_cycles` so REFCNT
        // advances even for clipped pixels.
        self.advance_cycles(1);

        let next_x = col.wrapping_add(1);
        if next_x >= width {
            self.state.gfx.cur_x = 0;
            self.state.gfx.cur_y = row.wrapping_add(1);
        } else {
            self.state.gfx.cur_x = next_x;
        }

        // Publish consistent architectural row progress (derived purely from
        // immutable `src_origin`/`dst_origin` + completed `cur_y` so repeated
        // yields or ISR interrupts never double-advance addresses).
        let rows_done = self.state.gfx.cur_y;
        let rem_rows = height.wrapping_sub(rows_done);
        self.state.regs.b[b_reg::DYDX] = (u32::from(rem_rows) << 16) | u32::from(width);
        if !is_fill {
            self.state.regs.b[b_reg::SADDR] =
                row_advanced_addr(src_origin, rows_done, src_is_xy, src_pitch, pbv);
        }
        self.state.regs.b[b_reg::DADDR] =
            row_advanced_addr(dst_origin, rows_done, dst_is_xy, dst_pitch, pbv);

        if rows_done >= height {
            self.finish_gfx(insn_pc);
        } else {
            // Yield with PC still pointing at the graphics instruction so
            // external interrupts can preempt before the next pixel.
            self.state.regs.pc = insn_pc;
        }
    }

    fn finish_gfx(&mut self, insn_pc: u32) {
        self.state.gfx = GfxContinuation::IDLE;
        self.state.regs.st &= !ST_PB;
        self.state.regs.pc = insn_pc.wrapping_add(0x10);
    }
}
