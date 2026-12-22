// SPDX-License-Identifier: MPL-2.0

use super::registers::{
    A1_BASE, A1_FINC, A1_FLAGS, A1_FPIXEL, A1_FSTEP, A1_INC, A1_PIXEL, A1_STEP, A2_BASE, A2_FLAGS,
    A2_MASK, A2_PIXEL, A2_STEP, Registers,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Generator {
    A1,
    A2,
}

impl Generator {
    pub fn flags(self, regs: &Registers) -> u32 {
        regs.0[match self {
            Self::A1 => A1_FLAGS,
            Self::A2 => A2_FLAGS,
        }]
    }

    pub fn pixel(self, regs: &Registers) -> u32 {
        regs.0[self.pointer()]
    }

    fn pointer(self) -> usize {
        match self {
            Self::A1 => A1_PIXEL,
            Self::A2 => A2_PIXEL,
        }
    }

    pub fn address(self, regs: &Registers, phrase: bool) -> (u32, u32) {
        let flags = self.flags(regs);
        let mut xy = self.pixel(regs);
        if self == Self::A2 && flags & (1 << 15) != 0 {
            xy &= regs.0[A2_MASK];
        }
        let base = regs.0[match self {
            Self::A1 => A1_BASE,
            Self::A2 => A2_BASE,
        }];
        let x = xy & 0xffff;
        let y = (xy >> 16) & 0xfff;
        let mantissa = 4 + ((flags >> 9) & 3);
        let exponent = (flags >> 11) & 15;
        let bits = (((y * mantissa) << exponent) / 4 + x) << log_bpp(flags);
        let stride = [1, 2, 4, 3][(flags & 3) as usize];
        let lane = if phrase { 0 } else { (bits >> 3) & 7 };
        let addr = (base & !7).wrapping_add(8 * (bits / 64) * stride + lane);
        (addr & 0xff_ffff, bits & 7)
    }

    pub fn depth_address(self, regs: &Registers, phrase: bool) -> u32 {
        let (address, _) = self.address(regs, phrase);
        let offset = (self.flags(regs) >> 6) & 3;
        (address + 8 * offset) & 0xff_ffff
    }

    pub fn step(self, regs: &mut Registers) {
        let flags = self.flags(regs);
        let pos = self.pointer();
        let xy = regs.0[pos];
        let y_add = regs.0[A1_FLAGS] & (1 << 18) != 0;
        let negative_y = flags & (1 << 20) != 0;
        let negative_x = flags & (1 << 19) != 0;
        let x = xy & 0xffff;
        let y = xy >> 16;
        let x = match x_add(flags) {
            0 => {
                let pixels = pixels_per_phrase(flags);
                x.wrapping_add(pixels) & !(pixels - 1)
            }
            1 if negative_x => x.wrapping_sub(1),
            1 => x.wrapping_add(1),
            3 if self == Self::A1 => {
                let frac = regs.0[A1_FPIXEL];
                let inc = regs.0[A1_INC];
                let finc = regs.0[A1_FINC];
                let x = (x << 16 | frac & 0xffff).wrapping_add(inc << 16 | finc & 0xffff);
                let dy = inc & 0xffff_0000 | finc >> 16;
                let dy = if y_add && negative_y {
                    dy.wrapping_neg()
                } else {
                    dy
                };
                let y = (y << 16 | frac >> 16).wrapping_add(dy);
                regs.0[pos] = y & 0xffff_0000 | x >> 16;
                regs.0[A1_FPIXEL] = y << 16 | x & 0xffff;
                return;
            }
            _ => x,
        };
        let y = match (y_add, negative_y) {
            (true, true) => y.wrapping_sub(1),
            (true, false) => y.wrapping_add(1),
            _ => y,
        };
        regs.0[pos] = y << 16 | x & 0xffff;
    }
}

pub(super) fn outer_fraction(regs: &mut Registers) {
    let fraction = regs.0[A1_FPIXEL];
    let step = regs.0[A1_FSTEP];
    let x = (fraction & 0xffff) + (step & 0xffff);
    let y = (fraction >> 16) + (step >> 16);
    regs.0[A1_FPIXEL] = y << 16 | x & 0xffff;
    add_integer(regs, A1_PIXEL, (y & 0x1_0000) | (x >> 16));
}

pub(super) fn outer_integer(regs: &mut Registers, generator: Generator) {
    let step = match generator {
        Generator::A1 => regs.0[A1_STEP],
        Generator::A2 => regs.0[A2_STEP],
    };
    add_integer(regs, generator.pointer(), step);
}

fn add_integer(regs: &mut Registers, index: usize, step: u32) {
    let pixel = regs.0[index];
    regs.0[index] = (pixel & 0xffff_0000).wrapping_add(step & 0xffff_0000)
        | (pixel.wrapping_add(step) & 0xffff);
}

pub(super) fn log_bpp(flags: u32) -> u32 {
    (flags >> 3) & 7
}

pub(super) fn x_add(flags: u32) -> u32 {
    (flags >> 16) & 3
}

pub(super) fn pixels_per_phrase(flags: u32) -> u32 {
    64 >> log_bpp(flags)
}
