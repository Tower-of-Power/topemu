// SPDX-License-Identifier: MPL-2.0
//! Fixed-set RBG0 projection, cell maps and bitmaps. See quirks 21 and 22.

use super::{Cells, PlaneDot, Registers, Source, Vdp2, bank, bitmap_row, reg};
use crate::{Interlace, Layer, index};

impl Registers {
    /// Can the line mixer resolve all enabled rotation planes?
    #[must_use]
    pub fn rotation_supported(&self) -> bool {
        if self.enabled(Layer::Rbg1) {
            return false;
        }
        if !self.enabled(Layer::Rbg0) {
            return true;
        }
        let set = self.get(reg::RPMD) & 3;
        set < 2
            && self.get(reg::KTCTL) >> (8 * set) & 1 == 0
            && (self.bitmap(4).is_none() || self.get(reg::PLSZ) >> (10 + 4 * set) & 3 != 1)
            && self.get(reg::WCTLC) & 0x2A == 0
            && self.get(reg::MZCTL) & 0x10 == 0
            && !self.high_resolution()
            && !self.exclusive_monitor()
            && self.interlace() == Interlace::None
    }

    fn table(&self, set: u32) -> u32 {
        let high = u32::from(self.get(reg::RPTAU) & 7);
        let low = u32::from(self.get(reg::RPTAL) & !0x41);
        (high << 16 | low | set << 6) * 2
    }

    fn rotation_offset(&self, set: u32) -> u32 {
        u32::from(self.get(reg::MPOFR) >> (set * 4) & 7)
    }

    fn rotation_map(&self, set: u32, part: u32) -> u32 {
        let pair = self.get(reg::MPABRA + set * 16 + (part & !1));
        self.rotation_offset(set) << 6 | u32::from(pair >> (8 * (part & 1)) & 0x3F)
    }

    fn rotation_access(&self, address: u32) -> u16 {
        self.get(reg::RAMCTL) >> (2 * self.setting_bank(bank(address))) & 3
    }
}

/// One row of the transform, Q10 apart from the Q16 scale.
struct Axis {
    start: i64,
    step: i64,
    bias: i64,
    scale: i64,
}

impl Axis {
    fn coordinate(&self, dot: i64) -> u32 {
        let position = self.start + dot * self.step;
        let integer = (self.bias + ((position * self.scale) >> 16)) >> 10;
        // Low bits address the repeating map. A negative coordinate clips
        // just like a large positive coordinate in the non-repeating modes.
        let [a, b, c, d, ..] = integer.to_le_bytes();
        u32::from_le_bytes([a, b, c, d])
    }
}

fn signed(value: u32, bits: u32) -> i32 {
    let shifted = value << (32 - bits);
    i32::from_ne_bytes(shifted.to_ne_bytes()) >> (32 - bits)
}

impl Vdp2 {
    fn parameter(&self, address: u32) -> u32 {
        u32::from(self.vram_word(address)) << 16 | u32::from(self.vram_word(address + 2))
    }

    /// Advance even when no host is collecting a picture.
    pub(crate) fn latch_rotation(&mut self) {
        if self.state.registers.get(reg::BGON) & 0x30 == 0 {
            return;
        }
        let reload = self.state.registers.get(reg::RPRCTL);
        for set in 0..2 {
            let base = self.state.registers.table(set);
            for axis in 0..2 {
                let at = base + 4 * axis;
                let origin = &self.state.rotation_origin[set as usize][axis as usize];
                let next = if self.state.line == 0 || reload >> (8 * set + axis) & 1 != 0 {
                    signed(self.parameter(at) >> 6, 23)
                } else {
                    origin.wrapping_add(signed(self.parameter(at + 12) >> 6, 13))
                };
                self.state.rotation_origin[set as usize][axis as usize] = next;
            }
        }
        self.state.registers.words[index(reg::RPRCTL)] &= !0x0707;
    }

    fn projection(&self, set: u32) -> [Axis; 2] {
        let base = self.state.registers.table(set);
        let fixed = |offset, bits| i64::from(signed(self.parameter(base + offset) >> 6, bits));
        let point = |offset| i64::from(signed(u32::from(self.vram_word(base + offset)), 14));
        let [xst, yst] = self.state.rotation_origin[set as usize].map(i64::from);
        let [px, py, pz] = [52, 54, 56].map(point);
        let [cx, cy, cz] = [60, 62, 64].map(point);
        let zst = fixed(8, 23);
        let [dx, dy] = [20, 24].map(|at| fixed(at, 13));
        [0, 1].map(|axis| {
            let [a, b, c] = [28, 32, 36].map(|at| fixed(at + 12 * axis, 14));
            let centre = if axis == 0 { cx } else { cy };
            Axis {
                start: (a * (xst - px * 1024) + b * (yst - py * 1024) + c * (zst - pz * 1024))
                    >> 10,
                step: (a * dx + b * dy) >> 10,
                bias: a * (px - cx)
                    + b * (py - cy)
                    + c * (pz - cz)
                    + centre * 1024
                    + fixed(68 + 4 * axis, 24),
                scale: i64::from(signed(self.parameter(base + 76 + 4 * axis), 24)),
            }
        })
    }

    pub(crate) fn draw_rotation(&self, line: &mut [PlaneDot]) {
        let registers = &self.state.registers;
        line.fill(PlaneDot::default());
        if !registers.enabled(Layer::Rbg0) || !registers.rotation_supported() {
            return;
        }
        let set = u32::from(registers.get(reg::RPMD) & 1);
        let [horizontal, vertical] = self.projection(set);
        let shift = if set == 0 { 8 } else { 12 };
        let cells = registers.cells(4, shift);
        let format = registers.format(4);
        let width = if cells.wide { 1024 } else { 512 };
        let height = if cells.tall { 1024 } else { 512 };
        let bitmap = registers.bitmap(4);
        let (limit_x, limit_y) = bitmap.unwrap_or((4 * width, 4 * height));
        let over = registers.get(reg::PLSZ) >> (shift + 2) & 3;
        for (i, dot) in (0..).zip(line) {
            let x = horizontal.coordinate(i);
            let y = vertical.coordinate(i);
            let outside = x >= limit_x || y >= limit_y;
            if (over == 2 && outside) || (over == 3 && (x >= 512 || y >= 512)) {
                continue;
            }
            let (address, pattern) = if let Some(size) = bitmap {
                bitmap_row(
                    size,
                    registers.rotation_offset(set),
                    registers.get(reg::BMPNB),
                    format,
                    [x, y],
                )
            } else if over == 1 && outside {
                let name = registers.get(reg::OVPNRA + 2 * set);
                let pattern = Cells {
                    one_word: true,
                    ..cells
                }
                .decode(name, 0, format);
                cells.pattern_row(pattern, format, [x, y])
            } else {
                let part = ((x / width) & 3) | ((y / height) & 3) << 2;
                let name = cells.name_address(registers.rotation_map(set, part), x, y);
                self.cell_row(
                    cells,
                    format,
                    name,
                    registers.rotation_access(name) == 2,
                    [x, y],
                )
            };
            let source = Source {
                address,
                readable: registers.rotation_access(address) == 3,
                pattern,
            };
            *dot = self.plane_dot(4, &source, x);
        }
    }
}
