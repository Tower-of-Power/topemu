// SPDX-License-Identifier: MPL-2.0
//! CP1, MIPS III formats and precise exception writeback (note 4).
use crate::cp0::{FR, STATUS};
use crate::cpu::{Cpu, Fault, Flow};
use core::cmp::Ordering;
use top_softfloat::{Class, Env, F32, F64, Flags, Float, NanRule, Rounding, ToInt};
use top_state::Pod;

const CONDITION: u32 = 1 << 23;
const CAUSES: u32 = 63 << 12;
pub(crate) const CONTROL: u32 = 0x0183_ffff;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Fpu {
    #[id(1)]
    file: [u64; 32],
    #[id(2)]
    pub control: u32,
}

fn rounding(bits: u32) -> Rounding {
    match bits & 3 {
        0 => Rounding::Nearest,
        1 => Rounding::Zero,
        2 => Rounding::Up,
        _ => Rounding::Down,
    }
}

impl Fpu {
    pub(crate) const RESET: Self = Self {
        file: [0; 32],
        control: 0,
    };
    pub(crate) fn wide_result(fmt: u32, func: u32) -> bool {
        match func {
            8..=11 | 33 | 37 => true,
            12..=15 | 32 | 36 => false,
            _ => fmt & 1 != 0,
        }
    }

    fn lane(n: u32, double: bool, fr: bool) -> (usize, u32, u64) {
        let index = if fr { n & 31 } else { n & 0x1e };
        let shift = if fr || double { 0 } else { (n & 1) * 32 };
        (
            index as usize,
            shift,
            if double { u64::MAX } else { 0xffff_ffff },
        )
    }
    #[must_use]
    pub fn read(&self, n: u32, double: bool, fr: bool) -> u64 {
        let (index, shift, mask) = Self::lane(n, double, fr);
        (self.file[index] >> shift) & mask
    }
    pub fn write(&mut self, n: u32, double: bool, fr: bool, bits: u64) {
        let (index, shift, mask) = Self::lane(n, double, fr);
        self.file[index] = (self.file[index] & !(mask << shift)) | ((bits & mask) << shift);
    }
    fn check(&self) -> Result<(), Fault> {
        let enabled = (self.control >> 7) & 31;
        if self.control & (1 << 17) != 0 || (self.control >> 12) & enabled != 0 {
            Err(Fault::Code(15))
        } else {
            Ok(())
        }
    }
    fn flags(&mut self, flags: Flags) -> Result<(), Fault> {
        let bits = u32::from(flags.bits()) & 31;
        self.control = (self.control & !CAUSES) | (bits << 12);
        self.check()?;
        self.control |= bits << 2;
        Ok(())
    }
    fn result<F: Float>(&mut self, (value, flags): (F, Flags)) -> Result<u64, Fault> {
        if self.control & (1 << 24) != 0 && value.classify() == Class::Subnormal {
            self.flags(flags | Flags::UNDERFLOW | Flags::INEXACT)?;
            return Ok(value.raw() & (1 << (F::FRACTION + F::EXPONENT)));
        }
        self.flags(flags)?;
        Ok(value.raw())
    }
    fn arithmetic<F: Float>(&mut self, env: Env, func: u32, a: F, b: F) -> Result<u64, Fault> {
        match func {
            0 => self.result(env.add::<F, F>(a, b)),
            1 => self.result(env.sub::<F, F>(a, b)),
            2 => self.result(env.mul::<F, F>(a, b)),
            3 => self.result(env.div::<F, F>(a, b)),
            4 => self.result(env.sqrt::<F, F>(a)),
            6 => Ok(a.raw()),
            5 | 7 => {
                self.flags(if env.is_signalling(a) {
                    Flags::INVALID
                } else {
                    Flags::NONE
                })?;
                Ok(if func == 7 || a.is_negative() {
                    a.negate()
                } else {
                    a
                }
                .raw())
            }
            8..=15 | 36 | 37 => {
                let width = if matches!(func, 8..=11 | 37) { 64 } else { 32 };
                let (value, flags) = env.to_signed(a, width);
                self.flags(flags)?;
                Ok(match value {
                    ToInt::Value(v) => v as u64,
                    _ => 1 << (width - 1),
                })
            }
            32 if F::FRACTION == 52 => self.result(env.convert::<F, F32>(a)),
            33 if F::FRACTION == 23 => self.result(env.convert::<F, F64>(a)),
            48..=63 => {
                let (order, flags) = env.compare(a, b, func & 8 != 0);
                self.flags(flags)?;
                let bit = match order {
                    None => 1,
                    Some(Ordering::Equal) => 2,
                    Some(Ordering::Less) => 4,
                    Some(Ordering::Greater) => 0,
                };
                self.control &= !CONDITION;
                if func & bit != 0 {
                    self.control |= CONDITION;
                }
                Ok(0)
            }
            _ => Err(Fault::Code(10)),
        }
    }
    fn compute(&mut self, fmt: u32, func: u32, a: u64, b: u64) -> Result<u64, Fault> {
        let env = Env {
            rounding: rounding(if (8..=15).contains(&func) {
                func
            } else {
                self.control
            }),
            nan: NanRule {
                quiet_bit: false,
                propagate: false,
            },
            ..Env::new()
        };
        match fmt {
            16 => self.arithmetic(env, func, F32(a as u32), F32(b as u32)),
            17 => self.arithmetic(env, func, F64(a), F64(b)),
            20 | 21 => {
                let value = if fmt == 20 {
                    i64::from(a as i32)
                } else {
                    a as i64
                };
                match func {
                    32 => self.result(env.from_signed::<F32>(value)),
                    33 => self.result(env.from_signed::<F64>(value)),
                    _ => Err(Fault::Code(10)),
                }
            }
            _ => Err(Fault::Code(10)),
        }
    }
}

impl Cpu {
    pub(crate) fn cop1(&mut self, word: u32, fmt: u32, rt: u32, fs: u32) -> Result<Flow, Fault> {
        let fr = self.cp0.r[STATUS] & FR != 0;
        let bits = self.regs.get(rt);
        match fmt {
            0 => self.regs.word(rt, self.fpu.read(fs, false, fr) as u32),
            1 if self.cp0.wide() => self.regs.set(rt, self.fpu.read(fs, true, fr)),
            2 => self.regs.word(
                rt,
                match fs {
                    0 => 0x2020,
                    31 => self.fpu.control,
                    _ => return Err(Fault::Code(10)),
                },
            ),
            4 => self.fpu.write(fs, false, fr, bits),
            5 if self.cp0.wide() => self.fpu.write(fs, true, fr, bits),
            6 if fs == 31 => {
                self.fpu.control = bits as u32 & CONTROL;
                self.fpu.check()?;
            }
            6 if fs == 0 => {}
            8 if rt < 4 => {
                let take = (self.fpu.control & CONDITION != 0) == (rt & 1 != 0);
                return Ok(self.conditional(word, take, rt & 2 != 0));
            }
            16 | 17 | 20 | 21 => {
                let double = fmt & 1 != 0;
                let func = word & 63;
                let fd = (word >> 6) & 31;
                let a = self.fpu.read(fs, double, fr);
                let b = self.fpu.read(rt, double, fr);
                let result = self.fpu.compute(fmt, func, a, b)?;
                let latency = match func {
                    2 => 8,
                    3 => {
                        if double {
                            61
                        } else {
                            32
                        }
                    }
                    4 => {
                        if double {
                            60
                        } else {
                            31
                        }
                    }
                    5..=7 => 1,
                    32 | 33 if matches!(fmt, 20 | 21) => 6,
                    48..=63 => 3,
                    _ => 4,
                };
                if matches!(func, 2..=4) {
                    self.timing.multiply = if func == 2 { 6 } else { latency };
                }
                if func >= 48 {
                    self.timing.condition = latency;
                } else {
                    let wide = Fpu::wide_result(fmt, func);
                    self.fpu.write(fd, wide, fr, result);
                    self.timing.fp_write(fd, wide, fr, latency);
                }
            }
            _ => return Err(Fault::Code(10)),
        }
        if fmt <= 2 {
            self.timing.load(rt);
        }
        Ok(Flow::Next)
    }
}
