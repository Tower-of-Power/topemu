// SPDX-License-Identifier: MPL-2.0
//! CPU register encodings (SPRU031F §13.6.1) and address units.
use crate::float::Float;
use top_state::Pod;

pub const MASK: u32 = 0x00ff_ffff;
pub const DP: usize = 16;
pub const IR0: usize = 17;
pub const IR1: usize = 18;
pub const BK: usize = 19;
pub const SP: usize = 20;
pub const ST: usize = 21;
pub const IE: usize = 22;
pub const IF: usize = 23;
pub const IOF: usize = 24;
pub const RS: usize = 25;
pub const RE: usize = 26;
pub const RC: usize = 27;

pub const C: u32 = 1;
pub const V: u32 = 2;
pub const Z: u32 = 4;
pub const N: u32 = 8;
pub const UF: u32 = 16;
pub const LV: u32 = 32;
pub const LUF: u32 = 64;
pub const OVM: u32 = 128;
pub const RM: u32 = 256;
pub const CF: u32 = 1 << 10;
pub const CE: u32 = 1 << 11;
pub const CC: u32 = 1 << 12;
pub const GIE: u32 = 1 << 13;
pub const EDGE: u32 = 1 << 14;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    pub low: [u32; 28],
    #[id(2)]
    pub exponent: [u8; 8],
    #[id(3)]
    pub pc: u32,
}

impl Registers {
    pub(crate) fn reset(prgw: bool) -> Self {
        let mut low = [0; 28];
        low[ST] = u32::from(prgw) << 15;
        Self {
            low,
            exponent: [0; 8],
            pc: 0,
        }
    }
    #[must_use]
    pub fn float(&self, n: usize) -> Float {
        Float::raw((u64::from(self.exponent[n]) << 32) | u64::from(self.low[n]))
    }
    pub fn set_float(&mut self, n: usize, value: Float) {
        self.exponent[n] = (value.bits() >> 32) as u8;
        self.low[n] = value.bits() as u32;
    }
    pub(crate) fn write(&mut self, n: usize, value: u32) {
        self.low[n] = match n {
            DP => value & 255,
            ST => (value & 0x7dff) | (self.low[ST] & 0x8000),
            IF | IE => value & 0xffff_0f3f,
            _ => value,
        };
    }
    #[must_use]
    pub fn condition(&self, code: u32) -> bool {
        let st = self.low[ST];
        match code {
            0 => true,
            1 => st & C != 0,
            2 => st & (C | Z) != 0,
            3 => st & (C | Z) == 0,
            4 => st & C == 0,
            5 => st & Z != 0,
            6 => st & Z == 0,
            7 => st & N != 0,
            8 => st & (Z | N) != 0,
            9 => st & (Z | N) == 0,
            10 => st & N == 0,
            12..=19 => (st & [V, UF, LV, LUF][((code - 12) / 2) as usize] != 0) == (code & 1 != 0),
            20 => st & (Z | UF) != 0,
            _ => false,
        }
    }

    /// Return the effective word and optional replacement for `ARn`.
    /// Both address generators run against the same register snapshot.
    #[must_use]
    pub fn indirect(&self, field: u8, displacement: u8) -> Option<(u32, Option<u32>)> {
        let mode = field >> 3;
        let old = self.low[8 + usize::from(field & 7)];
        let delta = match mode {
            0..=7 => u32::from(displacement),
            8..=15 => self.low[IR0],
            16..=23 => self.low[IR1],
            24 => return Some((old & MASK, None)),
            25 => {
                let next = old
                    .reverse_bits()
                    .wrapping_add(self.low[IR0].reverse_bits())
                    .reverse_bits();
                return Some((old & MASK, Some(next)));
            }
            _ => return None,
        };
        let step = if mode & 1 == 0 {
            delta
        } else {
            delta.wrapping_neg()
        };
        let mut next = old.wrapping_add(step);
        let kind = mode & 7;
        let size = self.low[BK];
        if kind >= 6 && size != 0 {
            let mask = u32::MAX >> size.leading_zeros();
            let index = i64::from(old & mask) + i64::from(step as i32);
            next = (old & !mask) | index.rem_euclid(i64::from(size)) as u32;
        }
        Some((
            (if kind < 4 { next } else { old }) & MASK,
            (kind >= 2).then_some(next),
        ))
    }
}
