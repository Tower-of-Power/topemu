// SPDX-License-Identifier: MPL-2.0
//! Writeback, two-address operations and binary32 (crate notes 2, 3 and 7).

use core::cmp::Ordering;

use top_softfloat::{Class, Env, F32, Float, Rounding, ToInt};

use crate::{AP, CY, OV, Phase, State, alu::mask, decode::signed};

impl State {
    fn store(&mut self, slot: usize, value: u64, phase: Phase) {
        let bytes = self.width();
        let arg = self.flight.args[slot];
        if let Some(reg) = arg.register {
            let id = usize::from(reg);
            let low = mask(bytes);
            self.regs.r[id] = (self.regs.r[id] & !low) | (value as u32 & low);
            if bytes == 8 {
                self.regs.r[id + 1] = (value >> 32) as u32;
            }
            if phase == Phase::Swap {
                self.write_result(arg.value);
            } else {
                self.finish();
            }
        } else {
            self.request(phase, arg.address, bytes, value);
        }
    }

    pub(super) fn write_result(&mut self, value: u64) {
        self.store(usize::from(self.flight.second), value, Phase::Write);
    }

    pub(super) fn execute(&mut self) {
        let op = self.flight.op;
        let [a, b] = self.flight.args;
        let source = a.value as u32;
        let dest = b.value as u32;
        let bytes = self.width();
        match op {
            0x02 | 0x12 | 0x13 | 0x4a => self.processor(op, source, dest),
            0x08 => self.write_result(u64::from((source as u8).reverse_bits())),
            0x0a | 0x0c | 0x1c => {
                self.write_result(u64::from(signed(source, if op == 0x1c { 2 } else { 1 })));
            }
            0x19 | 0x29 | 0x2b => {
                let original = signed(source, if op == 0x19 { 2 } else { 4 });
                let lost = signed(source, bytes) != original;
                self.regs.psw = (self.regs.psw & !OV) | (u32::from(lost) * OV);
                self.write_result(a.value);
            }
            0x21 | 0x23 | 0x25 => {
                self.request(Phase::Output, dest, crate::decode::size(op), a.value);
            }
            0x2c => self.write_result(u64::from(source.swap_bytes())),
            0x38 | 0x3a | 0x3c => {
                self.flags(!source, bytes, self.regs.psw & CY != 0, false);
                self.write_result(u64::from(!source));
            }
            0x39 | 0x3b | 0x3d => {
                let result = self.arithmetic(0, source, bytes, true, false);
                self.write_result(u64::from(result));
            }
            0x41 | 0x43 | 0x45 => self.store(0, b.value, Phase::Swap),
            0x47 => self.write_result(u64::from(self.condition(source as u8))),
            0x49 => self.push(Phase::Call, self.regs.r[AP]),
            0x4b if source < 4 => self.enter(24 + source as u16, ((24 + source) << 24) | 8, dest),
            0x4b => self.stop(),
            0x58 | 0x5a => self.string_next(),
            0x59 => self.decimal(),
            0x5c | 0x5f => self.floating(op, source, dest),
            0x5d => self.field(),
            0x86 | 0x96 | 0xa6 | 0xb6 => self.extended_math(op, b.value, source),
            0x87 | 0x97 | 0xa7 | 0xb7 => self.bit(op, dest, source),
            0x50..=0x55 | 0x80..=0xbd => self.integer(op, dest, source, bytes),
            // Remaining decoded forms transfer data or an effective address.
            _ => self.write_result(a.value),
        }
    }

    fn processor(&mut self, op: u8, source: u32, dest: u32) {
        match op {
            0x02 => {
                let Some(&value) = self.regs.pr.get(source as usize) else {
                    return self.stop();
                };
                if (10..15).contains(&source) {
                    return self.stop();
                }
                return self.write_result(u64::from(value));
            }
            0x12 => {
                if !matches!(dest, 0..=8 | 15..=28) {
                    return self.stop();
                }
                self.regs.pr[dest as usize] = source;
            }
            _ => {
                let select = dest & if op == 0x13 { 0xff_ffff } else { 0xffff };
                self.regs.psw = (self.regs.psw & !select) | (source & select);
            }
        }
        self.finish();
    }

    fn floating(&mut self, op: u8, source: u32, dest: u32) {
        let env = Env::new();
        let sub = self.flight.format & 31;
        let left = F32(dest);
        let right = F32(source);
        let result: F32 = match (op, sub) {
            (0x5f, 0) => env.from_signed(i64::from(source as i32)).0,
            (0x5f, _) => {
                let Some(value) = self.round_to_word(right) else {
                    return self.stop();
                };
                self.flags(value, 4, self.regs.psw & CY != 0, false);
                return self.write_result(u64::from(value));
            }
            (_, 0) => {
                let (ordering, _) = env.compare(left, right, false);
                let Some(order) = ordering else {
                    return self.stop();
                };
                self.flags(
                    match order {
                        Ordering::Less => u32::MAX,
                        Ordering::Equal => 0,
                        Ordering::Greater => 1,
                    },
                    4,
                    false,
                    false,
                );
                return self.finish();
            }
            (_, 8) => return self.write_result(u64::from(source)),
            (_, 9) => F32(source ^ 0x8000_0000),
            (_, 10) => F32(source & 0x7fff_ffff),
            (_, 24) => env.add(left, right).0,
            (_, 25) => env.sub(left, right).0,
            (_, 26) => env.mul(left, right).0,
            (_, 27) => env.div(left, right).0,
            _ => return self.stop(),
        };
        let unary = sub < 24;
        let zero = result.classify() == Class::Zero;
        let negative = result.0 >> 31 != 0;
        self.flags(result.0, 4, unary && negative && !zero, false);
        if unary && zero {
            self.regs.psw |= crate::Z;
        }
        self.write_result(u64::from(result.0));
    }

    fn round_to_word(&self, input: F32) -> Option<u32> {
        let mode = self.regs.pr[8] & 7;
        let direction = match mode {
            0 => Rounding::Nearest,
            1 => Rounding::Down,
            2 => Rounding::Up,
            _ => Rounding::Zero,
        };
        let env = Env::new().with_rounding(direction);
        let (ToInt::Value(mut value), _) = env.to_signed(input, 32) else {
            return None;
        };
        // At an exact half, move an inward ties-to-even result one unit outward.
        if mode == 0 {
            let rounded: F32 = env.from_signed(value).0;
            let residual: F32 = env.sub(input, rounded).0;
            if residual.0 & 0x7fff_ffff == 0x3f00_0000 && (residual.0 ^ input.0) >> 31 == 0 {
                value += if input.0 >> 31 == 0 { 1 } else { -1 };
            }
        }
        Some(value as u32)
    }
}
