// SPDX-License-Identifier: MPL-2.0
//! One destination clock per event. The programmed register file remains
//! writable while a latched request owns the source bit cursor.
//! Single-source, docs/research/midway-mk/README.md:175–199,265–289.

use crate::store;
use top_state::{MemBlock, Pod};

#[derive(Clone, Copy, Pod)]
pub(crate) struct Dma {
    #[id(1)]
    regs: [u16; 18],
    #[id(2)]
    job: [u16; 18],
    #[id(3)]
    pub irq: bool,
    #[id(4)]
    next: Option<u64>,
    #[id(5)]
    fifth: u8,
    #[id(6)]
    row_bit: u32,
    #[id(7)]
    x: u32,
    #[id(8)]
    y: u32,
}

fn step(value: u16) -> u32 {
    if value == 0 { 256 } else { u32::from(value) }
}
fn signed(value: u16) -> i32 {
    i32::from(i16::from_le_bytes(value.to_le_bytes()))
}
fn bits(data: &[u8], bit: u32, width: u32) -> u16 {
    let index = (bit / 8) as usize;
    let pair = u16::from_le_bytes([
        data.get(index).copied().unwrap_or(255),
        data.get(index + 1).copied().unwrap_or(255),
    ]);
    (pair >> (bit & 7)) & ((1 << width) - 1)
}

impl Dma {
    pub fn new() -> Self {
        let mut regs = [0; 18];
        regs[13] = 1023;
        regs[17] = 511;
        Self {
            regs,
            job: [0; 18],
            irq: false,
            next: None,
            fifth: 0,
            row_bit: 0,
            x: 0,
            y: 0,
        }
    }
    pub fn deadline(&self) -> u64 {
        self.next.unwrap_or(u64::MAX)
    }
    pub fn valid(&self, y_unit: bool, now: u64) -> bool {
        let command = usize::from(!y_unit);
        let (cols, rows, _, _) = self.dimensions(y_unit);
        self.fifth < 5
            && self.deadline() >= now
            && (self.regs[command] & 0x8000 != 0) == self.next.is_some()
            && self
                .next
                .is_none_or(|at| at - now <= 50 && self.x < cols.max(1) && self.y < rows.max(1))
            && !(self.irq && self.next.is_some())
    }
    fn index(&self, reg: usize) -> usize {
        if matches!(reg, 12 | 13) && self.regs[15] & 32 != 0 {
            reg + 4
        } else {
            reg
        }
    }
    pub fn read(&self, reg: usize, y_unit: bool) -> u16 {
        self.regs[if !y_unit && reg == 0 {
            1
        } else {
            self.index(reg)
        }]
    }
    pub fn palette(&self) -> [u8; 2] {
        self.regs[8].to_le_bytes()
    }

    pub fn write(&mut self, reg: usize, data: u16, mask: u16, now: u64, y_unit: bool, large: bool) {
        let index = self.index(reg);
        self.regs[index] = (self.regs[index] & !mask) | (data & mask);
        if index != usize::from(!y_unit) {
            return;
        }
        self.irq = false;
        self.next = None;
        if self.regs[index] & 0x8000 == 0 {
            return;
        }
        self.job = self.regs;
        self.x = 0;
        self.y = 0;
        let mut source = u32::from(self.job[2]) | (u32::from(self.job[3]) << 16);
        if !y_unit && source >= 0xf800_0000 {
            source -= 0xf800_0000;
        } else if !large && source >= 0x0200_0000 {
            source -= 0x0200_0000;
        }
        if y_unit && self.job[0] & 16 != 0 {
            source = source.wrapping_sub(u32::from(self.job[6].saturating_sub(1)) * 8);
        }
        self.row_bit = source;
        // 41 ns = 49 + 1/5 grid ticks. Round cumulative time up.
        self.fifth = 4;
        self.schedule(now);
    }

    fn schedule(&mut self, now: u64) {
        self.fifth += 1;
        self.next = Some(now.saturating_add(49 + u64::from(self.fifth / 5)));
        self.fifth %= 5;
    }

    fn dimensions(&self, y_unit: bool) -> (u32, u32, u32, u32) {
        let r = &self.job;
        let mask = if y_unit { 0xffff } else { 1023 };
        let (width, height) = (u32::from(r[6] & mask), u32::from(r[7] & mask));
        let (dx, dy) = if y_unit {
            (256, 256)
        } else {
            (step(r[10]), step(r[11]))
        };
        (
            (width << 8).div_ceil(dx),
            (height << 8).div_ceil(dy),
            dx,
            dy,
        )
    }

    pub fn clock(&mut self, ram: &mut MemBlock, gfx: &[u8], y_unit: bool) {
        let r = &self.job;
        let width = u32::from(r[6] & if y_unit { 0xffff } else { 1023 });
        let (cols, rows, dx, dy) = self.dimensions(y_unit);
        let command = usize::from(!y_unit);
        let mode = r[command];
        let bpp = if y_unit {
            8
        } else {
            u32::from(((mode >> 12).wrapping_sub(1) & 7) + 1)
        };

        if cols != 0 && rows != 0 {
            let src_x = (self.x * dx) >> 8;
            let sample = if y_unit && mode & 0xc == 0xc {
                Some(0)
            } else if y_unit {
                Some(bits(gfx, self.row_bit.wrapping_add(src_x * 8), 8))
            } else {
                self.sample(gfx, src_x, width, bpp)
            };
            if let (Some(pos), Some(pixel)) = (self.destination(y_unit, width), sample) {
                let flag = if pixel == 0 { 1 } else { 2 };
                let pen = if mode & (flag << 2) != 0 {
                    Some(r[9] & 255)
                } else if mode & flag != 0 {
                    Some(pixel)
                } else {
                    None
                };
                if let Some(pen) = pen {
                    let pal = if y_unit { r[8] << 8 } else { r[8] & 0x7f00 };
                    store(ram, pos * 2, pal | pen);
                }
            }
            self.x += 1;
            if self.x == cols {
                self.x = 0;
                let old = (self.y * dy) >> 8;
                self.y += 1;
                if self.y < rows {
                    if y_unit {
                        let w = i32::from(r[6]);
                        let pitch = (signed(r[1]) + if mode & 16 == 0 { w } else { -w } + 3) & !3;
                        self.row_bit = self.row_bit.wrapping_add_signed(pitch * 8);
                    } else {
                        for _ in old..((self.y * dy) >> 8) {
                            let (bit, _, count) = self.row(gfx, width);
                            self.row_bit = bit.wrapping_add(count * bpp);
                        }
                    }
                }
            }
        }
        if cols == 0 || self.y >= rows {
            self.next = None;
            self.regs[command] &= 0x7fff;
            self.irq = true;
        } else {
            self.schedule(self.deadline());
        }
    }

    // Decode the row independently of destination clipping. Vertical
    // decimation must consume every skipped row's variable-length header.
    fn row(&self, gfx: &[u8], width: u32) -> (u32, u32, u32) {
        let mode = self.job[1];
        if mode & 128 == 0 {
            return (self.row_bit, 0, width);
        }
        let header = u32::from(bits(gfx, self.row_bit, 8));
        let pre = (header & 15) << ((mode >> 8) & 3);
        let post = (header >> 4) << ((mode >> 10) & 3);
        (
            self.row_bit.wrapping_add(8),
            pre,
            width.saturating_sub(pre + post),
        )
    }
    fn sample(&self, gfx: &[u8], x: u32, width: u32, bpp: u32) -> Option<u16> {
        let skip = u32::from(self.job[0]);
        let (left, right) = if self.job[1] & 64 == 0 {
            (0, skip)
        } else {
            (skip & 255, skip >> 8)
        };
        let (bit, pre, count) = self.row(gfx, width);
        if x < left.max(pre) || x >= width.saturating_sub(right).min(pre + count) {
            return None;
        }
        if self.job[1] & 0xc == 0xc {
            return Some(0);
        }
        Some(bits(gfx, bit.wrapping_add((x - pre) * bpp), bpp))
    }

    fn destination(&self, y_unit: bool, width: u32) -> Option<usize> {
        let r = &self.job;
        let cmd = r[usize::from(!y_unit)];
        let flip = cmd & 16 != 0;
        let y = if cmd & 32 == 0 {
            u32::from(r[5]) + self.y
        } else {
            u32::from(r[5]).wrapping_sub(self.y)
        } & 511;
        let x = if y_unit {
            let offset = if flip { width - 1 - self.x } else { self.x };
            let x = signed(r[4]).wrapping_add_unsigned(offset);
            if !(0..512).contains(&x) {
                return None;
            }
            usize::try_from(x).ok()?
        } else {
            let x = if flip {
                u32::from(r[4]).wrapping_sub(self.x)
            } else {
                u32::from(r[4]) + self.x
            } & 1023;
            if !(u32::from(r[12] & 1023)..=u32::from(r[13] & 1023)).contains(&x)
                || !(u32::from(r[16] & 511)..=u32::from(r[17] & 511)).contains(&y)
            {
                return None;
            }
            x as usize
        };
        Some(y as usize * 512 + x)
    }
}
