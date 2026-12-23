// SPDX-License-Identifier: MPL-2.0
//! Integer instructions: arithmetic, logic, comparisons, shifts, multiply
//! and divide (`official-recalled` \[1] ch. 3 and the instruction appendix).
//!
//! Each function executes the instructions of its group and reports whether
//! `op` belonged to it. Timing is separate ([`crate::clocks`]).
//!
//! Cases the manual leaves undefined are not given a result here (U-5105):
//! a divide by zero leaves `HI` and `LO` unchanged, and 32-bit operations
//! read the low half of their operands without checking that the upper half
//! is its sign extension.

use crate::{Exception, Op, Registers, immediate, rd, rs, rt, sa, signed_immediate};

/// The low 32 bits of a register, signed.
const fn low(value: u64) -> i32 {
    value as i32
}

/// The sign extension of a 32-bit result (quirk 1 of the crate header).
fn extend(value: i32) -> u64 {
    i64::from(value) as u64
}

/// A 32-bit result that traps on signed overflow.
fn trap32(result: (i32, bool)) -> Result<u64, Exception> {
    if result.1 {
        Err(Exception::Overflow)
    } else {
        Ok(extend(result.0))
    }
}

/// A 64-bit result that traps on signed overflow.
fn trap64(result: (i64, bool)) -> Result<u64, Exception> {
    if result.1 {
        Err(Exception::Overflow)
    } else {
        Ok(result.0 as u64)
    }
}

/// Add and subtract, register and immediate, 32- and 64-bit.
///
/// Returns `Ok(false)` and changes nothing when `op` is not in this group.
///
/// # Errors
///
/// [`Exception::Overflow`] when a trapping form overflows; the destination
/// register is then unchanged.
pub fn arithmetic(registers: &mut Registers, op: Op, word: u32) -> Result<bool, Exception> {
    let left = registers.get(rs(word));
    let right = registers.get(rt(word));
    let offset = signed_immediate(word);
    let (target, value) = match op {
        Op::Add => (rd(word), trap32(low(left).overflowing_add(low(right)))?),
        Op::Addu => (rd(word), extend(low(left).wrapping_add(low(right)))),
        Op::Sub => (rd(word), trap32(low(left).overflowing_sub(low(right)))?),
        Op::Subu => (rd(word), extend(low(left).wrapping_sub(low(right)))),
        Op::Addi => (rt(word), trap32(low(left).overflowing_add(offset as i32))?),
        Op::Addiu => (rt(word), extend(low(left).wrapping_add(offset as i32))),
        Op::Dadd => (
            rd(word),
            trap64((left as i64).overflowing_add(right as i64))?,
        ),
        Op::Daddu => (rd(word), left.wrapping_add(right)),
        Op::Dsub => (
            rd(word),
            trap64((left as i64).overflowing_sub(right as i64))?,
        ),
        Op::Dsubu => (rd(word), left.wrapping_sub(right)),
        Op::Daddi => (rt(word), trap64((left as i64).overflowing_add(offset))?),
        Op::Daddiu => (rt(word), left.wrapping_add(offset as u64)),
        _ => return Ok(false),
    };
    registers.set(target, value);
    Ok(true)
}

/// Logic, load-upper-immediate and set-on-less-than. Returns `false` and
/// changes nothing when `op` is not in this group.
pub fn logic(registers: &mut Registers, op: Op, word: u32) -> bool {
    let left = registers.get(rs(word));
    let right = registers.get(rt(word));
    let unsigned = u64::from(immediate(word));
    let signed = signed_immediate(word);
    let (target, value) = match op {
        Op::And => (rd(word), left & right),
        Op::Or => (rd(word), left | right),
        Op::Xor => (rd(word), left ^ right),
        Op::Nor => (rd(word), !(left | right)),
        Op::Andi => (rt(word), left & unsigned),
        Op::Ori => (rt(word), left | unsigned),
        Op::Xori => (rt(word), left ^ unsigned),
        Op::Lui => (rt(word), extend((u32::from(immediate(word)) << 16) as i32)),
        Op::Slt => (rd(word), u64::from((left as i64) < (right as i64))),
        Op::Sltu => (rd(word), u64::from(left < right)),
        Op::Slti => (rt(word), u64::from((left as i64) < signed)),
        // The immediate is sign-extended first, then compared as unsigned.
        Op::Sltiu => (rt(word), u64::from(left < signed as u64)),
        _ => return false,
    };
    registers.set(target, value);
    true
}

/// Shifts by the `sa` field and by a register. The 32-bit forms use the low
/// five bits of the amount and sign-extend their result; the 64-bit variable
/// forms use the low six bits. Returns `false` and changes nothing when `op`
/// is not in this group.
pub fn shift(registers: &mut Registers, op: Op, word: u32) -> bool {
    let value = registers.get(rt(word));
    let half = value as u32;
    let fixed = sa(word);
    let variable = registers.get(rs(word)) as u32;
    let result = match op {
        Op::Sll => extend((half << fixed) as i32),
        Op::Srl => extend((half >> fixed) as i32),
        Op::Sra => extend(low(value) >> fixed),
        Op::Sllv => extend((half << (variable & 31)) as i32),
        Op::Srlv => extend((half >> (variable & 31)) as i32),
        Op::Srav => extend(low(value) >> (variable & 31)),
        Op::Dsll => value << fixed,
        Op::Dsrl => value >> fixed,
        Op::Dsra => ((value as i64) >> fixed) as u64,
        Op::Dsll32 => value << (fixed + 32),
        Op::Dsrl32 => value >> (fixed + 32),
        Op::Dsra32 => ((value as i64) >> (fixed + 32)) as u64,
        Op::Dsllv => value << (variable & 63),
        Op::Dsrlv => value >> (variable & 63),
        Op::Dsrav => ((value as i64) >> (variable & 63)) as u64,
        _ => return false,
    };
    registers.set(rd(word), result);
    true
}

/// Multiply, divide and the moves of `HI` and `LO`. The 32-bit forms put the
/// sign extension of each half of the result in `LO` and `HI`. Returns
/// `false` and changes nothing when `op` is not in this group.
pub fn multiply_divide(registers: &mut Registers, op: Op, word: u32) -> bool {
    let left = registers.get(rs(word));
    let right = registers.get(rt(word));
    match op {
        Op::Mfhi => {
            let value = registers.hi;
            registers.set(rd(word), value);
        }
        Op::Mflo => {
            let value = registers.lo;
            registers.set(rd(word), value);
        }
        Op::Mthi => registers.hi = left,
        Op::Mtlo => registers.lo = left,
        Op::Mult => {
            let product = i64::from(low(left)) * i64::from(low(right));
            registers.lo = extend(product as i32);
            registers.hi = extend((product >> 32) as i32);
        }
        Op::Multu => {
            let product = u64::from(left as u32) * u64::from(right as u32);
            registers.lo = extend(product as i32);
            registers.hi = extend((product >> 32) as i32);
        }
        Op::Dmult => {
            let product = i128::from(left as i64) * i128::from(right as i64);
            registers.lo = product as u64;
            registers.hi = (product >> 64) as u64;
        }
        Op::Dmultu => {
            let product = u128::from(left) * u128::from(right);
            registers.lo = product as u64;
            registers.hi = (product >> 64) as u64;
        }
        Op::Div => {
            if low(right) != 0 {
                registers.lo = extend(low(left).wrapping_div(low(right)));
                registers.hi = extend(low(left).wrapping_rem(low(right)));
            }
        }
        Op::Divu => {
            let (dividend, divisor) = (left as u32, right as u32);
            if divisor != 0 {
                registers.lo = extend((dividend / divisor) as i32);
                registers.hi = extend((dividend % divisor) as i32);
            }
        }
        Op::Ddiv => {
            if right != 0 {
                registers.lo = (left as i64).wrapping_div(right as i64) as u64;
                registers.hi = (left as i64).wrapping_rem(right as i64) as u64;
            }
        }
        Op::Ddivu => {
            if right != 0 {
                registers.lo = left / right;
                registers.hi = left % right;
            }
        }
        _ => return false,
    }
    true
}
