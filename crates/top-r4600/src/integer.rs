// SPDX-License-Identifier: MPL-2.0
//! Integer datapath and delayed transfers. All branch operands are
//! captured before writing the link register.
use crate::cpu::{Cpu, Fault, Flow};
use crate::regs::sign;

fn trap(test: u32, a: u64, b: u64) -> Result<Flow, Fault> {
    let condition = match test {
        0 => (a as i64) >= (b as i64),
        1 => a >= b,
        2 => (a as i64) < (b as i64),
        3 => a < b,
        4 => a == b,
        6 => a != b,
        _ => return Err(Fault::Code(10)),
    };
    if condition {
        Err(Fault::Code(13))
    } else {
        Ok(Flow::Next)
    }
}

impl Cpu {
    pub(crate) fn conditional(&self, word: u32, taken: bool, likely: bool) -> Flow {
        if !taken && likely {
            return Flow::Annul;
        }
        let delta = if taken { i64::from(word as i16) * 4 } else { 4 };
        Flow::Branch(self.regs.pc.wrapping_add(4).wrapping_add_signed(delta))
    }
    pub(crate) fn branch(&mut self, word: u32, op: u32, rs: u32, rt: u32) -> Result<Flow, Fault> {
        let a = self.regs.get(rs);
        let b = self.regs.get(rt);
        let link = self.regs.pc.wrapping_add(8);
        if matches!(op, 2 | 3) {
            let target = (self.regs.pc.wrapping_add(4) & !0x0fff_ffff)
                | u64::from((word & 0x03ff_ffff) << 2);
            if op == 3 {
                self.regs.set(31, link);
            }
            return Ok(Flow::Branch(target));
        }
        if op == 1 {
            if (8..=15).contains(&rt) {
                return trap(rt & 7, a, i64::from(word as i16) as u64);
            }
            if rt & 0x0c != 0 {
                return Err(Fault::Code(10));
            }
            if rt & 16 != 0 {
                self.regs.set(31, link);
            }
            return Ok(self.conditional(word, ((a as i64) < 0) ^ (rt & 1 != 0), rt & 2 != 0));
        }
        let take = match op & 3 {
            0 => a == b,
            1 => a != b,
            2 => (a as i64) <= 0,
            _ => (a as i64) > 0,
        };
        Ok(self.conditional(word, take, op >= 20))
    }

    pub(crate) fn special(&mut self, word: u32, rs: u32, rt: u32, rd: u32) -> Result<Flow, Fault> {
        let f = word & 63;
        let a = self.regs.get(rs);
        let b = self.regs.get(rt);
        let sa = (word >> 6) & 31;
        if matches!(f, 20 | 22 | 23 | 28..=31 | 44..=47 | 56..=63) && !self.cp0.wide() {
            return Err(Fault::Code(10));
        }
        let shift = if f & 4 == 0 { sa } else { a as u32 & 31 };
        let wide_shift = if f < 32 {
            a as u32 & 63
        } else {
            sa + ((f & 4) << 3)
        };
        let result = match f {
            0 | 4 => sign((b as u32) << shift),
            2 | 6 => sign((b as u32) >> shift),
            3 | 7 => i64::from((b as i32) >> shift) as u64,
            8 | 9 => {
                if f == 9 {
                    self.regs.set(rd, self.regs.pc.wrapping_add(8));
                }
                return Ok(Flow::Branch(a));
            }
            12 => return Err(Fault::Code(8)),
            13 => return Err(Fault::Code(9)),
            15 => {
                return if self.port.idle() {
                    Ok(Flow::Next)
                } else {
                    Err(Fault::Wait)
                };
            }
            16 | 18 => {
                self.timing.load(rd);
                if f == 16 { self.regs.hi } else { self.regs.lo }
            }
            17 | 19 => {
                if f == 17 {
                    self.regs.hi = a;
                } else {
                    self.regs.lo = a;
                }
                return Ok(Flow::Next);
            }
            20 | 56 | 60 => b << wide_shift,
            22 | 58 | 62 => b >> wide_shift,
            23 | 59 | 63 => ((b as i64) >> wide_shift) as u64,
            24..=31 => {
                self.product(f, a, b);
                return Ok(Flow::Next);
            }
            32 => sign((a as i32).checked_add(b as i32).ok_or(Fault::Code(12))? as u32),
            33 => sign(a.wrapping_add(b) as u32),
            34 => sign((a as i32).checked_sub(b as i32).ok_or(Fault::Code(12))? as u32),
            35 => sign(a.wrapping_sub(b) as u32),
            36 => a & b,
            37 => a | b,
            38 => a ^ b,
            39 => !(a | b),
            42 => u64::from((a as i64) < (b as i64)),
            43 => u64::from(a < b),
            44 => (a as i64).checked_add(b as i64).ok_or(Fault::Code(12))? as u64,
            45 => a.wrapping_add(b),
            46 => (a as i64).checked_sub(b as i64).ok_or(Fault::Code(12))? as u64,
            47 => a.wrapping_sub(b),
            48..=54 => return trap(f & 7, a, b),
            _ => return Err(Fault::Code(10)),
        };
        self.regs.set(rd, result);
        Ok(Flow::Next)
    }

    fn product(&mut self, func: u32, first: u64, second: u64) {
        let wide = func & 4 != 0;
        let signed = func & 1 == 0;
        let divide = func & 2 != 0;
        let extend = |x: u64| {
            if wide {
                x
            } else if signed {
                sign(x as u32)
            } else {
                x & 0xffff_ffff
            }
        };
        let x = extend(first);
        let y = extend(second);
        let (hi, lo) = if divide {
            if let Some(divisor) = core::num::NonZeroU64::new(y) {
                if signed {
                    let lhs = x as i64;
                    let rhs = y as i64;
                    (lhs.wrapping_rem(rhs) as u64, lhs.wrapping_div(rhs) as u64)
                } else {
                    (x % divisor, x / divisor)
                }
            } else {
                (
                    x,
                    if signed && (x as i64) < 0 {
                        1
                    } else {
                        u64::MAX
                    },
                )
            }
        } else {
            let product = if signed {
                (i128::from(x as i64) * i128::from(y as i64)) as u128
            } else {
                u128::from(x) * u128::from(y)
            };
            (
                (product >> if wide { 64 } else { 32 }) as u64,
                product as u64,
            )
        };
        let piece = |x: u64| if wide { x } else { sign(x as u32) };
        self.regs.hi = piece(hi);
        self.regs.lo = piece(lo);
        let latency = match (divide, wide) {
            (true, true) => 74,
            (true, false) => 42,
            (false, true) => 12,
            (false, false) => 10,
        };
        self.timing.hi = latency + u8::from(!divide);
        self.timing.lo = latency + u8::from(divide);
        self.timing.hold = 3;
        self.timing.multiply = if divide { latency } else { 4 };
    }
}
