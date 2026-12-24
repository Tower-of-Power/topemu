// SPDX-License-Identifier: MPL-2.0
//! Generated cases for every executed form, against a second model.
//!
//! [`Model`] is written from the crate header (the opcode layouts, quirks
//! 1 to 6, 10 and 11) and shares no decoding or arithmetic with the
//! executor: it does not use the opcode table, and it computes flags from
//! plain integers instead of bit patterns. The generator runs each first
//! byte with each second byte from pseudo-random states and compares
//! memory, the control registers and the standby state.
//!
//! What it does not check:
//!
//! - cycle counts, which have no manufacturer source (U-4421);
//! - results that depend on the order of accesses inside an instruction,
//!   which is not documented. The model refuses such a case when it sees
//!   a cell used again after a write, and the generator drops it;
//! - register-file addresses `10h..1Fh` as operands, and pairs at an odd
//!   address;
//! - DA on a byte that no decimal addition or subtraction leaves.
//!
//! The flag sets come from the header, so these cases find a wrong
//! executor and not a wrong source (U-4423).

extern crate std;

use std::vec::Vec;

use crate::{
    Access, Bus, Layout, Registers, Sm85, Snapshot, Standby, Step,
    flag::{B, C, D, H, I, S, V, Z},
};

/// Where the code of a case is.
const START: u16 = 0x5a37;
/// Cases for each first and second byte.
const ROUNDS: u32 = 6;

/// A small mixing function: the same input gives the same byte pattern.
fn mix(seed: u32, salt: u32) -> u32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^ (x >> 15)
}

/// A byte that is an edge value half of the time.
fn edge_byte(seed: u32, salt: u32) -> u8 {
    let [select, value, ..] = mix(seed, salt).to_le_bytes();
    match select & 15 {
        0 | 1 => 0x00,
        2 => 0x01,
        3 => 0x7f,
        4 | 5 => 0x80,
        6 => 0xff,
        7 => 0x99,
        _ => value,
    }
}

/// 64 KiB whose content is a function of the seed, with the code and the
/// writes on top.
struct Memory {
    seed: u32,
    code: [u8; 4],
    writes: Vec<(u16, u8)>,
}

impl Memory {
    const fn new(seed: u32, code: [u8; 4]) -> Self {
        Self {
            seed,
            code,
            writes: Vec::new(),
        }
    }

    fn in_code(&self, address: u16) -> Option<u8> {
        let offset = address.checked_sub(START)?;
        self.code.get(usize::from(offset)).copied()
    }

    fn written(&self, address: u16) -> Option<u8> {
        let mut newest_first = self.writes.iter().rev();
        newest_first
            .find(|(cell, _)| *cell == address)
            .map(|&(_, value)| value)
    }

    fn peek(&self, address: u16) -> u8 {
        self.written(address)
            .or_else(|| self.in_code(address))
            .unwrap_or_else(|| edge_byte(self.seed, u32::from(address)))
    }
}

impl Bus for Memory {
    fn read(&mut self, address: u16, _access: Access) -> u8 {
        self.peek(address)
    }
    fn write(&mut self, address: u16, value: u8, _access: Access) {
        self.writes.push((address, value));
    }
}

/// What the model says about a case.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Verdict {
    /// The model has the result.
    Runs,
    /// The first and second bytes are no established form.
    Refused,
    /// The documents do not give this result.
    Unstated,
}

struct Model {
    memory: Memory,
    registers: Registers,
    standby: Standby,
    unstated: bool,
}

fn low_byte(value: i32) -> u8 {
    u8::try_from(value & 0xff).unwrap()
}

fn low_word(value: i32) -> u16 {
    u16::try_from(value & 0xffff).unwrap()
}

fn word(high: u8, low: u8) -> u16 {
    u16::from(high) * 256 + u16::from(low)
}

/// The value as a signed number of `bits` bits.
fn signed(value: i32, bits: u32) -> i32 {
    if value >= 1 << (bits - 1) {
        value - (1 << bits)
    } else {
        value
    }
}

fn overflows(exact: i32, bits: u32) -> bool {
    exact < -(1 << (bits - 1)) || exact >= 1 << (bits - 1)
}

impl Model {
    fn flag(&self, mask: u8) -> bool {
        self.registers.ps1 & mask != 0
    }

    fn set(&mut self, mask: u8, on: bool) {
        self.registers.ps1 &= !mask;
        if on {
            self.registers.ps1 |= mask;
        }
    }

    fn sign_and_zero(&mut self, value: i32, bits: u32) {
        self.set(Z, value == 0);
        self.set(S, signed(value, bits) < 0);
    }

    fn fetch(&mut self) -> u8 {
        let value = self.memory.peek(self.registers.pc);
        self.registers.pc += 1;
        value
    }

    fn fetch_word(&mut self) -> u16 {
        let high = self.fetch();
        word(high, self.fetch())
    }

    /// The RAM cell of an operand address (quirk 1).
    fn cell(&mut self, address: u16) -> u16 {
        match address {
            0..=15 => u16::from(self.registers.ps0 / 8) * 8 + address,
            16..=31 => {
                self.unstated = true;
                address
            }
            _ => address,
        }
    }

    fn get(&mut self, address: u16) -> u8 {
        let cell = self.cell(address);
        self.unstated |= self.memory.written(cell).is_some();
        self.memory.peek(cell)
    }

    fn put(&mut self, address: u16, value: u8) {
        let cell = self.cell(address);
        self.unstated |= self.memory.written(cell).is_some();
        self.unstated |= self.memory.in_code(cell).is_some();
        self.memory.writes.push((cell, value));
    }

    fn get_word(&mut self, address: u16) -> u16 {
        self.unstated |= address == u16::MAX;
        let high = self.get(address);
        word(high, self.get(address.wrapping_add(1)))
    }

    fn put_word(&mut self, address: u16, value: u16) {
        self.unstated |= address == u16::MAX;
        self.put(address, low_byte(i32::from(value) / 256));
        self.put(address.wrapping_add(1), low_byte(i32::from(value)));
    }

    fn file(&mut self) -> u16 {
        self.fetch().into()
    }

    fn file_pair(&mut self) -> u16 {
        let address = self.file();
        self.unstated |= address % 2 != 0;
        address
    }

    /// The first register of the pair a three-bit field names.
    fn pair_cell(code: u8) -> u16 {
        [0, 8, 2, 10, 4, 12, 6, 14][usize::from(code % 8)]
    }

    fn stack(&self) -> u16 {
        if self.registers.sys & 0x40 == 0 {
            self.registers.spl.into()
        } else {
            word(self.registers.sph, self.registers.spl)
        }
    }

    fn move_stack(&mut self, by: i32) {
        let moved = i32::from(self.stack()) + by;
        self.registers.spl = low_byte(moved);
        if self.registers.sys & 0x40 != 0 {
            self.registers.sph = low_byte(moved >> 8);
        }
    }

    fn push(&mut self, value: u8) {
        self.move_stack(-1);
        let top = self.stack();
        self.put(top, value);
    }

    fn pop(&mut self) -> u8 {
        let top = self.stack();
        let value = self.get(top);
        self.move_stack(1);
        value
    }

    fn push_word(&mut self, value: u16) {
        self.push(low_byte(i32::from(value)));
        self.push(low_byte(i32::from(value) / 256));
    }

    fn pop_word(&mut self) -> u16 {
        let high = self.pop();
        word(high, self.pop())
    }

    /// CMP, ADD, SUB, ADC, SBC, AND, OR and XOR in opcode order, on
    /// operands of 8 or 16 bits. `None` keeps the destination.
    fn arithmetic(&mut self, operation: u8, bits: u32, dst: u16, src: u16) -> Option<u16> {
        let (a, b) = (i32::from(dst), i32::from(src));
        let modulus = 1 << bits;
        let carry_in = i32::from(matches!(operation, 3 | 4) && self.flag(C));
        let (signed_a, signed_b) = (signed(a, bits), signed(b, bits));
        match operation {
            1 | 3 => {
                let sum = a + b + carry_in;
                self.set(C, sum >= modulus);
                self.set(V, overflows(signed_a + signed_b + carry_in, bits));
                self.set(H, a % 16 + b % 16 + carry_in >= 16);
                self.set(D, false);
                self.sign_and_zero(sum % modulus, bits);
                Some(low_word(sum % modulus))
            }
            0 | 2 | 4 => {
                let difference = a - b - carry_in;
                let value = difference.rem_euclid(modulus);
                self.set(C, difference < 0);
                self.set(V, overflows(signed_a - signed_b - carry_in, bits));
                self.sign_and_zero(value, bits);
                if operation == 0 {
                    return None;
                }
                self.set(H, a % 16 < b % 16 + carry_in);
                self.set(D, true);
                Some(low_word(value))
            }
            _ => {
                // One bit at a time, by counting the ones.
                let mut value = 0;
                for bit in 0..bits {
                    let ones = (a >> bit) % 2 + (b >> bit) % 2;
                    let on = match operation {
                        5 => ones == 2,
                        6 => ones > 0,
                        _ => ones == 1,
                    };
                    value += i32::from(on) << bit;
                }
                self.set(V, false);
                if bits == 8 {
                    self.sign_and_zero(value, bits);
                } else {
                    self.set(Z, value == 0);
                }
                Some(low_word(value))
            }
        }
    }

    fn byte_arithmetic(&mut self, operation: u8, dst: u16, src: u8) {
        let value = self.get(dst);
        if let Some(value) = self.arithmetic(operation, 8, value.into(), src.into()) {
            self.put(dst, low_byte(value.into()));
        }
    }

    fn word_arithmetic(&mut self, operation: u8, dst: u16, src: u16) {
        let value = self.get_word(dst);
        if let Some(value) = self.arithmetic(operation, 16, value, src) {
            self.put_word(dst, value);
        }
    }

    /// Add 1 or -1 with Z, S and V.
    fn step(&mut self, value: u16, by: i32, bits: u32) -> u16 {
        let value = i32::from(value);
        self.set(V, overflows(signed(value, bits) + by, bits));
        let result = (value + by).rem_euclid(1 << bits);
        self.sign_and_zero(result, bits);
        low_word(result)
    }

    /// DA as decimal arithmetic. The binary result and its two carries
    /// give back the sum or the difference of each digit; the answer is
    /// that number modulo one hundred.
    fn decimal(&mut self, value: i32) -> i32 {
        let carry = i32::from(self.flag(C));
        let half = i32::from(self.flag(H));
        let subtract = self.flag(D);
        let (ones, tens) = if subtract {
            (value % 16 - 16 * half, value / 16 + half - 16 * carry)
        } else {
            (value % 16 + 16 * half, value / 16 + 16 * carry - half)
        };
        let digits = if subtract { -10..=9 } else { 0..=19 };
        let high_digits = if subtract { -9..=9 } else { 0..=18 };
        self.unstated |= !digits.contains(&ones) || !high_digits.contains(&tens);
        let total = tens * 10 + ones;
        self.set(C, !(0..100).contains(&total));
        let result = total.rem_euclid(100);
        let packed = result / 10 * 16 + result % 10;
        self.sign_and_zero(packed, 8);
        packed
    }

    /// Row `00..0F` in opcode order.
    fn unary(&mut self, operation: u8, address: u16) {
        match operation {
            0 => return self.put(address, 0),
            14 => {
                let value = self.get(address);
                return self.push(value);
            }
            15 => {
                let value = self.pop();
                return self.put(address, value);
            }
            _ => {}
        }
        let old = i32::from(self.get(address));
        let carry = i32::from(self.flag(C));
        let (top, bottom) = (old / 128, old % 2);
        // Rotates and shifts: the result and the bit that leaves.
        let moved = match operation {
            3 => Some((old / 2 + 128 * bottom, bottom)),
            4 => Some((old * 2 % 256 + top, top)),
            5 => Some((old / 2 + 128 * carry, bottom)),
            6 => Some((old * 2 % 256 + carry, top)),
            7 => Some((old / 2, bottom)),
            10 => Some((old / 2 + 128 * top, bottom)),
            11 => Some((old * 2 % 256, top)),
            _ => None,
        };
        let new = if let Some((new, out)) = moved {
            self.set(C, out == 1);
            // A right rotate marks minus to plus, a left rotate any
            // change of sign, and a shift nothing (U-4423).
            let minus = (old >= 128, new >= 128);
            self.set(
                V,
                match operation {
                    3 | 5 => minus == (true, false),
                    4 | 6 => minus.0 != minus.1,
                    _ => false,
                },
            );
            self.sign_and_zero(new, 8);
            new
        } else {
            match operation {
                1 => {
                    // The complement plus one: it carries only for zero.
                    let sum = (255 - old) + 1;
                    self.set(C, sum == 256);
                    self.set(V, overflows(-signed(old, 8), 8));
                    self.sign_and_zero(sum % 256, 8);
                    sum % 256
                }
                2 => {
                    self.set(V, false);
                    self.sign_and_zero(255 - old, 8);
                    255 - old
                }
                8 => self.step(low_word(old), 1, 8).into(),
                9 => self.step(low_word(old), -1, 8).into(),
                12 => self.decimal(old),
                _ => old % 16 * 16 + old / 16,
            }
        };
        self.put(address, low_byte(new));
    }

    fn general(&mut self, number: u8) -> u8 {
        self.get((number % 8).into())
    }

    fn general_pair(&mut self, code: u8) -> u16 {
        self.get_word(Self::pair_cell(code))
    }

    /// Memory through a register: `@r`, `(r)+`, `n(r)`, `-(r)`.
    fn through_register(&mut self, operand: u8) -> u16 {
        let number = operand % 8;
        match operand / 64 {
            0 => self.general(number).into(),
            2 => {
                let displacement = u16::from(self.fetch());
                match number {
                    0 => displacement,
                    _ => displacement + u16::from(self.general(number)),
                }
            }
            mode => {
                let old = i32::from(self.general(number));
                let new = if mode == 1 { old + 1 } else { old - 1 };
                self.put(number.into(), low_byte(new));
                let used = if mode == 1 { old } else { new };
                low_byte(used).into()
            }
        }
    }

    /// Memory through a pair: the same modes with 16-bit displacements.
    fn through_pair(&mut self, operand: u8, size: i32) -> u16 {
        let code = operand % 8;
        match operand / 64 {
            0 => self.general_pair(code),
            2 => {
                let displacement = i32::from(self.fetch_word());
                match code {
                    0 => low_word(displacement),
                    _ => low_word(displacement + i32::from(self.general_pair(code))),
                }
            }
            mode => {
                let old = i32::from(self.general_pair(code));
                let new = if mode == 1 { old + size } else { old - size };
                self.put_word(Self::pair_cell(code), low_word(new));
                low_word(if mode == 1 { old } else { new })
            }
        }
    }

    /// `n(r),#b`, or `FFnnh,#b` with no index: the address and the bit.
    fn indexed_bit(&mut self) -> (u16, u8) {
        let operand = self.fetch();
        // The layout is 00rrrbbb.
        self.unstated |= operand >= 64;
        let displacement = u16::from(self.fetch());
        let address = match operand / 8 % 8 {
            0 => 0xff00 + displacement,
            number => displacement + u16::from(self.general(number)),
        };
        (address, operand % 8)
    }

    fn bit(&mut self, address: u16, bit: u8) -> bool {
        (self.get(address) >> bit) % 2 == 1
    }

    fn put_bit(&mut self, address: u16, bit: u8, on: bool) {
        let old = self.get(address);
        let weight = 1 << bit;
        let without = if (old >> bit) % 2 == 1 {
            old - weight
        } else {
            old
        };
        self.put(address, if on { without + weight } else { without });
    }

    /// Conditions in code order; the upper eight are the opposites.
    fn holds(&self, code: u8) -> bool {
        let less = self.flag(S) != self.flag(V);
        let base = match code % 8 {
            0 => false,
            1 => less,
            2 => less || self.flag(Z),
            3 => self.flag(C) || self.flag(Z),
            4 => self.flag(V),
            5 => self.flag(S),
            6 => self.flag(Z),
            _ => self.flag(C),
        };
        if code >= 8 { !base } else { base }
    }

    fn branch(&mut self, taken: bool) {
        let offset = signed(self.fetch().into(), 8);
        if taken {
            self.registers.pc = low_word(i32::from(self.registers.pc) + offset);
        }
    }

    /// The target of `3E` and `3F`.
    fn indirect_target(&mut self) -> Option<u16> {
        let operand = self.fetch();
        match operand / 64 {
            0 => Some(self.general_pair(operand)),
            1 => {
                let mut table = i32::from(self.fetch_word());
                let number = operand / 8 % 8;
                if number != 0 {
                    table += i32::from(self.general(number));
                }
                Some(self.get_word(low_word(table)))
            }
            _ => None,
        }
    }

    /// `4E` and `4F`: flag B and a file bit. `None` is no form.
    fn flag_and_bit(&mut self, opcode: u8) -> Option<()> {
        let operand = self.fetch();
        let file = self.file();
        let own = self.flag(B);
        let bit = operand % 8;
        match (opcode, operand / 64) {
            (0x4e, 1) => {
                self.put_bit(file, bit, own);
                return Some(());
            }
            (0x4e, 2 | 3) => return None,
            (0x4f, 0) => {
                let same = self.bit(file, bit) == own;
                self.set(Z, same);
            }
            (_, selector) => {
                let other = self.bit(file, bit);
                let ones = u8::from(own) + u8::from(other);
                let result = match (opcode, selector) {
                    (0x4e, _) => other,
                    (_, 1) => ones == 2,
                    (_, 2) => ones > 0,
                    _ => ones == 1,
                };
                self.set(B, result);
                self.set(Z, !result);
            }
        }
        self.set(V, false);
        Some(())
    }

    fn multiply(&mut self, immediate: bool) {
        let factor = if immediate {
            self.fetch()
        } else {
            let file = self.file();
            self.get(file)
        };
        let pair = self.file_pair();
        // Schoolbook, one bit of the factor at a time.
        let other = i32::from(self.get(pair + 1));
        let product: i32 = (0..8)
            .filter(|bit| (factor >> bit) % 2 == 1)
            .map(|bit| other << bit)
            .sum();
        self.put_word(pair, low_word(product));
        self.set(Z, product == 0);
        self.set(V, false);
    }

    fn divide(&mut self, immediate: bool) {
        let (divisor, rest) = if immediate {
            (self.fetch(), None)
        } else {
            let source = self.file_pair();
            (self.get(source + 1), Some(source))
        };
        let pair = self.file_pair();
        let dividend = i32::from(self.get_word(pair));
        let divisor = i32::from(divisor);
        self.set(V, divisor == 0);
        self.set(Z, false);
        if divisor == 0 {
            return;
        }
        // Long division, from the top bit down.
        let (mut quotient, mut remainder) = (0, 0);
        for bit in (0..16).rev() {
            remainder = remainder * 2 + (dividend >> bit) % 2;
            quotient *= 2;
            if remainder >= divisor {
                remainder -= divisor;
                quotient += 1;
            }
        }
        if let Some(source) = rest {
            self.put(source, low_byte(remainder));
        }
        self.put_word(pair, low_word(quotient));
        self.set(Z, quotient == 0);
    }

    /// Run the instruction at PC. `None` is no established form.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per row of the opcode map keeps it comparable with the header"
    )]
    fn execute(&mut self) -> Option<()> {
        let opcode = self.fetch();
        let low3 = opcode % 8;
        match opcode {
            0x00..=0x0f => {
                let file = self.file();
                self.unary(opcode, file);
            }
            0x10..=0x17 => {
                let operand = self.fetch();
                if operand >= 64 {
                    return None;
                }
                let src = self.general(operand);
                self.byte_arithmetic(low3, (operand / 8).into(), src);
            }
            0x18 | 0x19 => {
                let pair = self.file_pair();
                let old = self.get_word(pair);
                let new = self.step(old, if opcode == 0x18 { 1 } else { -1 }, 16);
                self.put_word(pair, new);
            }
            0x1a | 0x1b => {
                let operand = self.fetch();
                if operand >= 64 {
                    return None;
                }
                let target = self.general(operand / 8);
                self.unary((opcode - 0x1a) * 8 + operand % 8, target.into());
            }
            0x1c | 0x1d => {
                let (address, bit) = self.indexed_bit();
                self.put_bit(address, bit, opcode == 0x1d);
            }
            0x1e => {
                let pair = self.file_pair();
                let value = self.get_word(pair);
                self.push_word(value);
            }
            0x1f => {
                let pair = self.file_pair();
                let value = self.pop_word();
                self.put_word(pair, value);
            }
            0x20..=0x29 | 0x30..=0x39 => {
                let operand = self.fetch();
                let target = if opcode < 0x30 {
                    self.through_register(operand)
                } else {
                    self.through_pair(operand, 1)
                };
                let number = u16::from(operand / 8 % 8);
                if opcode % 16 == 9 {
                    let value = self.get(number);
                    self.put(target, value);
                } else {
                    let value = self.get(target);
                    if opcode % 16 == 8 {
                        self.put(number, value);
                    } else {
                        self.byte_arithmetic(low3, number, value);
                    }
                }
            }
            0x2a | 0x2b => {
                let (address, bit) = self.indexed_bit();
                let on = self.bit(address, bit);
                self.branch(on == (opcode == 0x2b));
            }
            0x2c => {
                let pair = self.file_pair();
                let negative = signed(self.get(pair + 1).into(), 8) < 0;
                self.put(pair, if negative { 255 } else { 0 });
            }
            0x2e => self.registers.ps0 = self.fetch(),
            0x2f => {
                let file = self.file();
                let mask = self.fetch();
                let value = self.get(file);
                let common = (0..8).any(|bit| (value >> bit) % 2 + (mask >> bit) % 2 == 2);
                self.set(Z, !common);
                self.set(V, false);
            }
            0x3a | 0x3b => {
                let operand = self.fetch();
                let target = self.through_pair(operand, 2);
                let pair = Self::pair_cell(operand / 8);
                if opcode == 0x3a {
                    let value = self.get_word(target);
                    self.put_word(pair, value);
                } else {
                    let value = self.get_word(pair);
                    self.put_word(target, value);
                }
            }
            0x3c => {
                let operand = self.fetch();
                if operand >= 64 {
                    return None;
                }
                let value = self.general_pair(operand);
                self.put_word(Self::pair_cell(operand / 8), value);
            }
            0x3e => self.registers.pc = self.indirect_target()?,
            0x3f => {
                let target = self.indirect_target()?;
                self.push_word(self.registers.pc);
                self.registers.pc = target;
            }
            0x40..=0x48 | 0x50..=0x58 => {
                let src = if opcode < 0x50 {
                    let file = self.file();
                    self.get(file)
                } else {
                    self.fetch()
                };
                let dst = self.file();
                if opcode % 16 == 8 {
                    self.put(dst, src);
                } else {
                    self.byte_arithmetic(low3, dst, src);
                }
            }
            0x49 => {
                let target = self.fetch_word();
                self.push_word(self.registers.pc);
                self.registers.pc = target;
            }
            0x4a => {
                let src = self.file_pair();
                let dst = self.file_pair();
                let value = self.get_word(src);
                self.put_word(dst, value);
            }
            0x4b => {
                let dst = self.file_pair();
                let value = self.fetch_word();
                self.put_word(dst, value);
            }
            0x4c | 0x4d => self.multiply(opcode == 0x4d),
            0x4e | 0x4f => self.flag_and_bit(opcode)?,
            0x5a | 0x5b => {
                let operand = self.fetch();
                let target = self.through_register(operand);
                let value = self.fetch();
                if opcode == 0x5a {
                    self.byte_arithmetic(0, target, value);
                } else {
                    self.put(target, value);
                }
            }
            0x5c | 0x5d => self.divide(opcode == 0x5d),
            0x5e | 0x5f => {
                let file = self.file();
                let mask = self.fetch();
                let third = self.fetch();
                let src = if opcode == 0x5e {
                    self.get(third.into())
                } else {
                    third
                };
                let old = self.get(file);
                // Each bit is one from the source, or kept by the mask.
                let mut value = 0;
                for bit in 0..8 {
                    let kept = (old >> bit) % 2 == 1 && (mask >> bit) % 2 == 1;
                    value += u8::from(kept || (src >> bit) % 2 == 1) << bit;
                }
                self.put(file, value);
            }
            0x60..=0x6f => {
                let (dst, src) = if opcode < 0x68 {
                    let src = self.file_pair();
                    let dst = self.file_pair();
                    (dst, self.get_word(src))
                } else {
                    let dst = self.file_pair();
                    (dst, self.fetch_word())
                };
                self.word_arithmetic(low3, dst, src);
            }
            0x70..=0x77 => {
                let left = low_byte(i32::from(self.general(low3)) - 1);
                self.put(low3.into(), left);
                self.branch(left != 0);
            }
            0x78..=0x7f => {
                let value = self.fetch_word();
                self.put_word(Self::pair_cell(low3), value);
            }
            0x80..=0x8f => {
                let file = self.file();
                let on = self.bit(file, low3);
                self.branch(on == (opcode >= 0x88));
            }
            0x90..=0x9f => {
                let target = self.fetch_word();
                if self.holds(opcode % 16) {
                    self.registers.pc = target;
                }
            }
            0xa0..=0xaf => {
                let file = self.file();
                self.put_bit(file, low3, opcode >= 0xa8);
            }
            0xb0..=0xbf => {
                let file = self.file();
                let number = u16::from(low3);
                let (src, dst) = if opcode < 0xb8 {
                    (file, number)
                } else {
                    (number, file)
                };
                let value = self.get(src);
                self.put(dst, value);
            }
            0xc0..=0xc7 => {
                let value = self.fetch();
                self.put(low3.into(), value);
            }
            0xc8..=0xcf => {
                // Ports are at 10h..17h, which the core does not own.
                let value = self.fetch();
                let port = 0x10 + u16::from(low3);
                self.memory.writes.push((port, value));
            }
            0xd0..=0xdf => self.branch(self.holds(opcode % 16)),
            0xe0..=0xef => {
                let target = word(0x10 + opcode % 16, self.fetch());
                self.push_word(self.registers.pc);
                self.registers.pc = target;
            }
            0xf0 => self.standby = Standby::Stopped,
            0xf1 => self.standby = Standby::Halted,
            0xf8 => self.registers.pc = self.pop_word(),
            0xf9 => {
                self.registers.ps1 = self.pop();
                self.registers.pc = self.pop_word();
            }
            0xfa => self.set(C, false),
            0xfb => self.set(C, !self.flag(C)),
            0xfc => self.set(C, true),
            0xfd => self.set(I, true),
            0xfe => self.set(I, false),
            0xff => {}
            // 59 and F2..F7 are no instruction; 2D and 3D are U-4422.
            0x59 | 0xf2..=0xf7 | 0x2d | 0x3d => return None,
        }
        Some(())
    }
}

/// The starting registers of a case.
fn registers(seed: u32) -> Registers {
    let byte = |salt: u32| edge_byte(seed, 0x1_0000 + salt);
    Registers {
        pc: START,
        sph: byte(0),
        spl: byte(1),
        ps0: mix(seed, 0x2_0000).to_le_bytes()[0],
        ps1: mix(seed, 0x2_0001).to_le_bytes()[0],
        sys: mix(seed, 0x2_0002).to_le_bytes()[0],
    }
}

fn run_case(seed: u32, code: [u8; 4]) -> Verdict {
    let start = registers(seed);
    let mut model = Model {
        memory: Memory::new(seed, code),
        registers: start,
        standby: Standby::Running,
        unstated: false,
    };
    let runs = model.execute().is_some();

    let mut cpu = Sm85::new(Layout::SM8500_SERIES);
    cpu.state = Snapshot {
        registers: start,
        standby: Standby::Running,
    };
    let mut memory = Memory::new(seed, code);
    let step = cpu.step(&mut memory);
    let context = std::format!("{code:02x?} seed {seed:08x} from {start:02x?}");
    if !runs {
        assert!(
            matches!(step, Step::Unsupported { .. } | Step::Illegal { .. }),
            "{context}: {step:?}"
        );
        assert_eq!(cpu.registers(), start, "{context}");
        assert!(memory.writes.is_empty(), "{context}");
        return Verdict::Refused;
    }
    assert!(matches!(step, Step::Done { .. }), "{context}: {step:?}");
    if model.unstated {
        return Verdict::Unstated;
    }
    assert_eq!(cpu.registers(), model.registers, "{context}");
    assert_eq!(cpu.standby(), model.standby, "{context}");
    for &(address, _) in memory.writes.iter().chain(&model.memory.writes) {
        assert_eq!(
            memory.peek(address),
            model.memory.peek(address),
            "{context}: cell {address:04x}"
        );
    }
    Verdict::Runs
}

/// First bytes whose second byte selects a mode or an operation.
const fn has_selector(opcode: u8) -> bool {
    matches!(
        opcode,
        0x10..=0x17
            | 0x1a..=0x1d
            | 0x20..=0x2b
            | 0x30..=0x3c
            | 0x3e
            | 0x3f
            | 0x4e
            | 0x4f
            | 0x5a
            | 0x5b
    )
}

/// Every executed form runs from generated states and agrees with the
/// model in memory, registers, flags and standby state.
#[test]
fn every_form_agrees_with_the_model() {
    for opcode in 0..=u8::MAX {
        // By the mode field and the low field of the second byte.
        let mut accepted = [0u32; 32];
        let mut refused = 0u32;
        let mut stated = [true; 32];
        for operand in 0..=u8::MAX {
            let group = usize::from(operand / 64 * 8 + operand % 8);
            for round in 0..ROUNDS {
                let seed = mix(u32::from(opcode) * 256 + u32::from(operand), round);
                let tail = seed ^ 0x5bd1_e995;
                let mut code = [opcode, operand, edge_byte(tail, 1), edge_byte(tail, 2)];
                if round % 2 == 1 {
                    // Name general registers more often than chance does.
                    code[2] %= 16;
                }
                match run_case(seed, code) {
                    Verdict::Runs => accepted[group] += 1,
                    Verdict::Refused => {
                        refused += 1;
                        stated[group] = false;
                    }
                    Verdict::Unstated => {}
                }
            }
        }
        let total: u32 = accepted.iter().sum();
        if matches!(opcode, 0x2d | 0x3d | 0x59 | 0xf2..=0xf7) {
            assert_eq!((total, refused), (0, 256 * ROUNDS), "{opcode:02x}");
            continue;
        }
        assert!(total >= 200, "{opcode:02x}: {total} cases");
        if has_selector(opcode) {
            for (group, &count) in accepted.iter().enumerate() {
                // The bit forms with an index have no mode field.
                let no_mode = matches!(opcode, 0x1c | 0x1d | 0x2a | 0x2b) && group >= 8;
                if stated[group] && !no_mode {
                    assert!(count > 0, "{opcode:02x}: group {group} has no case");
                }
            }
        }
    }
}

/// \[1] p. 79: with SYS bit 6 clear the stack pointer is eight bits, so a
/// push from 00h stores at 00FFh.
#[test]
fn narrow_stack_wraps_inside_page_zero() {
    let mut memory = Memory::new(1, [0x0e, 0x80, 0, 0]);
    let expected = memory.peek(0x80);
    let mut cpu = Sm85::new(Layout::SM8500_SERIES);
    cpu.state.registers.pc = START;
    assert!(matches!(cpu.step(&mut memory), Step::Done { .. }));
    assert_eq!(cpu.registers().spl, 0xff);
    assert_eq!(memory.writes, [(0x00ff, expected)]);
}
