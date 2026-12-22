// SPDX-License-Identifier: MPL-2.0

pub(super) const A1_BASE: usize = 0;
pub(super) const A1_FLAGS: usize = 1;
pub(super) const A1_CLIP: usize = 2;
pub(super) const A1_PIXEL: usize = 3;
pub(super) const A1_STEP: usize = 4;
pub(super) const A1_FSTEP: usize = 5;
pub(super) const A1_FPIXEL: usize = 6;
pub(super) const A1_INC: usize = 7;
pub(super) const A1_FINC: usize = 8;
pub(super) const A2_BASE: usize = 9;
pub(super) const A2_FLAGS: usize = 10;
pub(super) const A2_MASK: usize = 11;
pub(super) const A2_PIXEL: usize = 12;
pub(super) const A2_STEP: usize = 13;
pub(super) const B_CMD: usize = 14;
pub(super) const B_COUNT: usize = 15;
pub(super) const B_SRCD: usize = 16;
pub(super) const B_DSTD: usize = 18;
pub(super) const B_DSTZ: usize = 20;
pub(super) const B_SRCZ1: usize = 22;
pub(super) const B_SRCZ2: usize = 24;
pub(super) const B_PATD: usize = 26;
pub(super) const B_IINC: usize = 28;
pub(super) const B_ZINC: usize = 29;
pub(super) const B_STOP: usize = 30;
pub(super) const RESUME: u32 = 1;
pub(super) const ABORT: u32 = 2;
pub(super) const STOPEN: u32 = 4;

pub(super) const SRCEN: u32 = 1 << 0;
pub(super) const SRCENZ: u32 = 1 << 1;
pub(super) const SRCENX: u32 = 1 << 2;
pub(super) const DSTEN: u32 = 1 << 3;
pub(super) const DSTENZ: u32 = 1 << 4;
pub(super) const DSTWRZ: u32 = 1 << 5;
pub(super) const CLIP_A1: u32 = 1 << 6;
pub(super) const NOGO: u32 = 1 << 7;
pub(super) const UPDA1F: u32 = 1 << 8;
pub(super) const UPDA1: u32 = 1 << 9;
pub(super) const UPDA2: u32 = 1 << 10;
pub(super) const DSTA2: u32 = 1 << 11;
pub(super) const GOURD: u32 = 1 << 12;
pub(super) const GOURZ: u32 = 1 << 13;
pub(super) const TOPBEN: u32 = 1 << 14;
pub(super) const PATDSEL: u32 = 1 << 16;
pub(super) const ADDDSEL: u32 = 1 << 17;
pub(super) const ZMODE: u32 = 7 << 18;
pub(super) const CMPDST: u32 = 1 << 25;
pub(super) const BCOMPEN: u32 = 1 << 26;
pub(super) const DCOMPEN: u32 = 1 << 27;
pub(super) const BKGWREN: u32 = 1 << 28;
pub(super) const BUSHI: u32 = 1 << 29;
pub(super) const SRCSHADE: u32 = 1 << 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Registers(pub [u32; 31]);

impl Registers {
    pub fn phrase(&self, index: usize) -> u64 {
        (u64::from(self.0[index + 1]) << 32) | u64::from(self.0[index])
    }

    pub fn set_phrase(&mut self, index: usize, value: u64) {
        let bytes = value.to_be_bytes();
        self.0[index] = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        self.0[index + 1] = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }

    fn alias(&self, index: usize) -> u32 {
        if index < 35 {
            let shift = 16 * (index - 31);
            let integer = ((self.phrase(B_PATD) >> shift) & 0xff) as u32;
            let fraction = ((self.phrase(B_SRCD) >> shift) & 0xffff) as u32;
            (integer << 16) | fraction
        } else {
            let shift = 16 * (index - 35);
            let integer = ((self.phrase(B_SRCZ1) >> shift) & 0xffff) as u32;
            let fraction = ((self.phrase(B_SRCZ2) >> shift) & 0xffff) as u32;
            (integer << 16) | fraction
        }
    }

    fn set_alias(&mut self, index: usize, value: u32) {
        let (shift, integer, fraction, mask) = if index < 35 {
            (16 * (index - 31), B_PATD, B_SRCD, 0xff)
        } else {
            (16 * (index - 35), B_SRCZ1, B_SRCZ2, 0xffff)
        };
        let merge =
            |old: u64, mask: u64, bits: u64| (old & !(mask << shift)) | ((bits & mask) << shift);
        self.set_phrase(
            integer,
            merge(self.phrase(integer), mask, u64::from(value >> 16)),
        );
        self.set_phrase(
            fraction,
            merge(self.phrase(fraction), 0xffff, u64::from(value)),
        );
    }

    pub fn read(&self, index: usize) -> u32 {
        match index {
            0..=B_STOP => self.0[index],
            31..=38 => self.alias(index),
            _ => u32::MAX,
        }
    }

    pub fn write(&mut self, index: usize, data: u32, mask: u32) {
        let value = self.read(index) & !mask | data & mask;
        match index {
            B_STOP => self.0[index] = value & STOPEN,
            0..B_STOP => self.0[index] = value,
            31..=38 => self.set_alias(index, value),
            _ => {}
        }
    }
}

pub(super) fn halves(value: u32) -> (u16, u16) {
    let [a, b, c, d] = value.to_be_bytes();
    (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
}
