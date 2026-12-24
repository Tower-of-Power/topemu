// SPDX-License-Identifier: MPL-2.0
//! The floating-point unit: register views, moves, control registers,
//! arithmetic, conversions and compares. Arithmetic comes from
//! `top-softfloat`; this module is the only one that names it.
//!
//! The rules follow NEC's manual \[1], ch. 7 and 8, corrected by the console
//! results of \[3], `src/tests/cop1`. Unless a label says otherwise they are
//! `hardware-verified`.
//!
//! # Registers
//!
//! With `Status.FR` set there are 32 registers of 64 bits. With it clear:
//!
//! - `LWC1`, `SWC1`, `MTC1` and `MFC1` see an odd register as the upper half
//!   of the even one below it.
//! - `LDC1`, `SDC1`, `DMTC1` and `DMFC1` ignore the lowest bit of the number.
//! - Operations ignore the lowest bit of `fs`, but not of `ft` or `fd`.
//!
//! `LWC1` and `MTC1` keep the other half of the register. An operation with a
//! 32-bit result clears the upper half. `MOV.S` copies all 64 bits.
//!
//! # Exceptions
//!
//! - Every operation except `MOV` replaces the cause bits. When a cause bit
//!   is enabled the exception is taken, and the destination, the condition
//!   and the flag bits keep their values; otherwise the flag bits accumulate.
//! - *Unimplemented operation* has no enable bit. It is raised by a reserved
//!   encoding or format, by a subnormal or quiet NaN operand (compares
//!   excepted), by a tiny result unless `FS` is set and both underflow and
//!   inexact are disabled, by a conversion to an integer that is out of range
//!   or starts from an infinity or any NaN, by a conversion to `L` whose
//!   result reaches 2^53 in magnitude, and by a conversion from `L` outside
//!   -2^55 to 2^55 - 1.
//! - With `FS` set, a tiny result becomes zero or the smallest normal number,
//!   as the rounding mode says, with underflow and inexact. Tininess is
//!   detected after rounding (`official` \[1] section 8.2.6).
//! - A NaN is quiet when the first fraction bit is **clear**, the inverse of
//!   IEEE 754-2008. The only NaN the unit makes is positive with every other
//!   fraction bit set.
//!
//! `CFC1` of a register other than 0 and 31 returns zero here; what consoles
//! return is U-5107.

use core::cmp::Ordering;

use top_softfloat::{Class, Env, F32, F64, Flags, Float, NanRule, Rounding, ToInt};

use crate::branch::FCR31_CONDITION;
use crate::{Exception, Format, Op, Registers, format, funct, rd, rs, rt, sa};

/// `FCR0`: implementation 0x0A, revision 0.
pub const FCR0: u32 = 0x0a00;
/// Bits of `FCR31` that exist: `FS`, condition, causes, enables, flags, mode.
pub const FCR31_WRITABLE: u32 = 0x0183_ffff;
/// `FS`: deliver a flushed value for a tiny result.
pub const FCR31_FLUSH: u32 = 1 << 24;
/// Cause bit of the unimplemented operation exception.
pub const FCR31_UNIMPLEMENTED: u32 = 1 << 17;
/// Position of the five IEEE cause bits; the sixth is above them.
pub const FCR31_CAUSE_SHIFT: u32 = 12;
/// Position of the enable bits.
pub const FCR31_ENABLE_SHIFT: u32 = 7;
/// Position of the flag bits.
pub const FCR31_FLAG_SHIFT: u32 = 2;

const CAUSES: u32 = 0x3f << FCR31_CAUSE_SHIFT;
const IEEE: u32 = 0x1f;
const UNDERFLOW_OR_INEXACT: u32 = 3;

/// Reads the 32 bits that `MFC1` and `SWC1` see. `full` is `Status.FR`.
#[must_use]
pub const fn read_word(registers: &Registers, full: bool, index: u32) -> u32 {
    let index = index & 31;
    if full || index & 1 == 0 {
        registers.fpr[index as usize] as u32
    } else {
        (registers.fpr[index as usize - 1] >> 32) as u32
    }
}

/// Writes the 32 bits that `MTC1` and `LWC1` see.
pub fn write_word(registers: &mut Registers, full: bool, index: u32, value: u32) {
    let index = index & 31;
    let upper = !full && index & 1 != 0;
    let register = &mut registers.fpr[(index - u32::from(upper)) as usize];
    *register = if upper {
        *register & 0xffff_ffff | u64::from(value) << 32
    } else {
        *register & !0xffff_ffff | u64::from(value)
    };
}

/// The register that a 64-bit move or `fs` names.
const fn whole(full: bool, index: u32) -> usize {
    (index & if full { 31 } else { 30 }) as usize
}

/// Reads the 64 bits that `DMFC1` and `SDC1` see.
#[must_use]
pub const fn read_double(registers: &Registers, full: bool, index: u32) -> u64 {
    registers.fpr[whole(full, index)]
}

/// Writes the 64 bits that `DMTC1` and `LDC1` see.
pub fn write_double(registers: &mut Registers, full: bool, index: u32, value: u64) {
    registers.fpr[whole(full, index)] = value;
}

/// What an operation produced: a register value or a condition.
#[derive(Clone, Copy)]
enum Product {
    Bits(u64),
    Condition(bool),
}

/// `None` is the unimplemented operation exception.
type Outcome = Option<(Product, Flags)>;

/// The parts of `FCR31` that operations read.
#[derive(Clone, Copy)]
struct Control(u32);

impl Control {
    const fn env(self) -> Env {
        let rounding = match self.0 & 3 {
            0 => Rounding::Nearest,
            1 => Rounding::Zero,
            2 => Rounding::Up,
            _ => Rounding::Down,
        };
        Env {
            rounding,
            nan: NanRule {
                quiet_bit: false,
                propagate: false,
            },
            tiny_after_rounding: true,
            wrap_overflow: false,
            // Reports a tiny result even when it is exact.
            wrap_underflow: true,
        }
    }

    const fn enables(self) -> u32 {
        self.0 >> FCR31_ENABLE_SHIFT & IEEE
    }

    /// Applies the rules for tiny results.
    fn finish<D: Float>(self, (value, flags): (D, Flags)) -> Outcome {
        if !flags.contains(Flags::UNDERFLOW) {
            return Some((Product::Bits(value.raw()), flags));
        }
        if self.0 & FCR31_FLUSH == 0 || self.enables() & UNDERFLOW_OR_INEXACT != 0 {
            return None;
        }
        let negative = value.is_negative();
        let away = match self.env().rounding {
            Rounding::Up => !negative,
            Rounding::Down => negative,
            Rounding::Nearest | Rounding::Zero => false,
        };
        let magnitude = D::from_raw(u64::from(away) << D::FRACTION);
        let value = if negative {
            magnitude.negate()
        } else {
            magnitude
        };
        Some((
            Product::Bits(value.raw()),
            Flags::UNDERFLOW | Flags::INEXACT,
        ))
    }

    /// Conversion to a 32-bit or 64-bit integer.
    fn to_integer<S: Float>(self, rounding: Rounding, value: S, long: bool) -> Outcome {
        // The 64-bit form handles results of at most 53 bits.
        const LIMIT: i64 = 1 << 53;
        let env = self.env().with_rounding(rounding);
        let (ToInt::Value(value), flags) = env.to_signed(value, if long { 54 } else { 32 }) else {
            return None;
        };
        if value == -LIMIT {
            return None;
        }
        let bits = if long {
            value as u64
        } else {
            u64::from(value as u32)
        };
        Some((Product::Bits(bits), flags))
    }

    /// Conversion from an integer.
    fn convert_integer(self, op: Op, value: i64) -> Outcome {
        const LIMIT: i64 = 1 << 55;
        if !(-LIMIT..LIMIT).contains(&value) {
            return None;
        }
        match op {
            Op::CvtS => self.finish(self.env().from_signed::<F32>(value)),
            Op::CvtD => self.finish(self.env().from_signed::<F64>(value)),
            _ => None,
        }
    }

    /// Whether the hardware takes this operand.
    fn accepts<S: Float>(self, value: S) -> bool {
        match value.classify() {
            Class::Subnormal => false,
            Class::Nan => self.env().is_signalling(value),
            _ => true,
        }
    }

    fn compare<S: Float>(self, condition: u32, left: S, right: S) -> (Product, Flags) {
        let (order, flags) = self.env().compare(left, right, condition & 8 != 0);
        let holds = condition
            & match order {
                None => 1,
                Some(Ordering::Equal) => 2,
                Some(Ordering::Less) => 4,
                Some(Ordering::Greater) => 0,
            }
            != 0;
        (Product::Condition(holds), flags)
    }

    fn sign<S: Float>(self, op: Op, value: S) -> (Product, Flags) {
        if value.classify() == Class::Nan {
            let nan: S = self.env().default_nan();
            return (Product::Bits(nan.raw()), Flags::INVALID);
        }
        let flip = op == Op::FNeg || value.is_negative();
        let value = if flip { value.negate() } else { value };
        (Product::Bits(value.raw()), Flags::NONE)
    }

    /// An operation on single or double operands.
    fn operate<S: Float>(self, op: Op, word: u32, left: S, right: S) -> Outcome {
        let env = self.env();
        if op == Op::FCmp {
            return Some(self.compare(funct(word) & 15, left, right));
        }
        let two = matches!(op, Op::FAdd | Op::FSub | Op::FMul | Op::FDiv);
        if !self.accepts(left) || two && !self.accepts(right) {
            return None;
        }
        let double = S::FRACTION == F64::FRACTION;
        match op {
            Op::FAdd => self.finish::<S>(env.add(left, right)),
            Op::FSub => self.finish::<S>(env.sub(left, right)),
            Op::FMul => self.finish::<S>(env.mul(left, right)),
            Op::FDiv => self.finish::<S>(env.div(left, right)),
            Op::FSqrt => self.finish::<S>(env.sqrt(left)),
            Op::FAbs | Op::FNeg => Some(self.sign(op, left)),
            Op::CvtS if double => self.finish::<F32>(env.convert(left)),
            Op::CvtD if !double => self.finish::<F64>(env.convert(left)),
            Op::CvtW => self.to_integer(env.rounding, left, false),
            Op::CvtL => self.to_integer(env.rounding, left, true),
            Op::RoundW => self.to_integer(Rounding::Nearest, left, false),
            Op::RoundL => self.to_integer(Rounding::Nearest, left, true),
            Op::TruncW => self.to_integer(Rounding::Zero, left, false),
            Op::TruncL => self.to_integer(Rounding::Zero, left, true),
            Op::CeilW => self.to_integer(Rounding::Up, left, false),
            Op::CeilL => self.to_integer(Rounding::Up, left, true),
            Op::FloorW => self.to_integer(Rounding::Down, left, false),
            Op::FloorL => self.to_integer(Rounding::Down, left, true),
            _ => None,
        }
    }
}

/// Executes a coprocessor 1 instruction that is neither a branch nor a memory
/// access. Returns `Ok(false)` when `op` is not one. `full` is `Status.FR`;
/// the caller has checked `Status.CU1`.
///
/// # Errors
///
/// [`Exception::FloatingPoint`], with the reason in the cause bits of
/// `FCR31`, or [`Exception::ReservedInstruction`] for a reserved branch.
pub fn execute(
    registers: &mut Registers,
    full: bool,
    op: Op,
    word: u32,
) -> Result<bool, Exception> {
    if crate::opcode(word) != 17 {
        return Ok(false);
    }
    let control = Control(registers.fcr31);
    let left = registers.fpr[whole(full, rd(word))];
    let right = registers.fpr[rt(word) as usize];
    let outcome = match op {
        Op::Mfc1 | Op::Dmfc1 | Op::Cfc1 | Op::Mtc1 | Op::Dmtc1 | Op::Ctc1 => {
            return transfer(registers, full, op, word).map(|()| true);
        }
        Op::FMov => {
            registers.fpr[sa(word) as usize] = left;
            return Ok(true);
        }
        Op::Rsvd if rs(word) == 8 => return Err(Exception::ReservedInstruction),
        _ => match format(word) {
            Some(Format::Single) => {
                control.operate(op, word, F32::from_raw(left), F32::from_raw(right))
            }
            Some(Format::Double) => control.operate(op, word, F64(left), F64(right)),
            Some(Format::Word) => control.convert_integer(op, i64::from(left as i32)),
            Some(Format::Long) => control.convert_integer(op, left as i64),
            None => None,
        },
    };
    let cleared = registers.fcr31 & !CAUSES;
    let Some((product, flags)) = outcome else {
        registers.fcr31 = cleared | FCR31_UNIMPLEMENTED;
        return Err(Exception::FloatingPoint);
    };
    let raised = u32::from(flags.bits()) & IEEE;
    registers.fcr31 = cleared | raised << FCR31_CAUSE_SHIFT;
    if raised & control.enables() != 0 {
        return Err(Exception::FloatingPoint);
    }
    registers.fcr31 |= raised << FCR31_FLAG_SHIFT;
    match product {
        Product::Bits(value) => registers.fpr[sa(word) as usize] = value,
        Product::Condition(true) => registers.fcr31 |= FCR31_CONDITION,
        Product::Condition(false) => registers.fcr31 &= !FCR31_CONDITION,
    }
    Ok(true)
}

/// Moves between the general registers and this unit.
fn transfer(registers: &mut Registers, full: bool, op: Op, word: u32) -> Result<(), Exception> {
    let (general, index) = (rt(word), rd(word));
    let value = registers.get(general);
    match op {
        Op::Mfc1 => {
            let value = read_word(registers, full, index);
            registers.set_word(general, value);
        }
        Op::Dmfc1 => {
            let value = read_double(registers, full, index);
            registers.set(general, value);
        }
        Op::Mtc1 => write_word(registers, full, index, value as u32),
        Op::Dmtc1 => write_double(registers, full, index, value),
        Op::Cfc1 => {
            let value = match index {
                0 => FCR0,
                31 => registers.fcr31,
                _ => 0,
            };
            registers.set_word(general, value);
        }
        _ => {
            if index == 31 {
                let value = value as u32 & FCR31_WRITABLE;
                registers.fcr31 = value;
                let enabled = value >> FCR31_ENABLE_SHIFT & IEEE | FCR31_UNIMPLEMENTED >> 12;
                if value >> FCR31_CAUSE_SHIFT & enabled != 0 {
                    return Err(Exception::FloatingPoint);
                }
            }
        }
    }
    Ok(())
}
