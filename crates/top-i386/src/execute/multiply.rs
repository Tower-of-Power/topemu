// SPDX-License-Identifier: MPL-2.0
//! Multiply, divide, decimal and ASCII adjust.
//!
//! | Encoding | Operation |
//! |---|---|
//! | F6/F7 /4, /5 | MUL/IMUL into AX, DX:AX or EDX:EAX |
//! | F6/F7 /6, /7 | DIV/IDIV from those pairs, with quotient below remainder |
//! | 0F AF, 69, 6B | IMUL into the `ModRM` register, with an immediate for 69/6B |
//! | 27, 2F, 37, 3F, D4, D5 | DAA, DAS, AAA, AAS, AAM, AAD |
//!
//! 1. MUL sets CF and OF if the upper half is nonzero. IMUL sets both if the
//!    product cannot be sign-extended from its low half. 6B sign-extends imm8
//!    \[1, `MUL`, `IMUL`]. SF, ZF, AF and PF are those of the last step of
//!    rule 6 \[3].
//! 2. Division truncates toward zero and the remainder follows the dividend's
//!    sign. Zero divisors and out-of-range quotients fault before writeback.
//!    The signed minimum is in range. IDIV misses some overflows: when the
//!    division, done bit by bit in a remainder of the operand width, ends in
//!    the signed minimum, there is no fault and the result stands \[3]
//!    \[1, `DIV`, `IDIV`; crate rule 31]. The flags follow rule 7, also those
//!    that a fault saves.
//! 3. DAA/DAS correct the low digit by six and the high digit by 60h. The
//!    high correction uses the original AL above 99h or old CF, per the
//!    later manual \[2]. DAS also retains a borrow from the low correction.
//!    The 1986 listing \[1] gives other results with CF clear: for DAA with AL
//!    at FAh-FFh, and for DAS with AL at 9Ah-9Fh, or with AF set and AL at
//!    00h-05h or A0h-A5h. The 386EX follows the later manual \[3].
//!    SZP follow AL. OF is that of one addition or subtraction of the whole
//!    correction \[3] \[1, `DAA`, `DAS`].
//! 4. AAA/AAS clear the high nibble of AL. A low-digit correction sets AF
//!    and CF and adds 0106h to AX or subtracts it, so that a carry out of AL
//!    also reaches AH \[3]. OF, SF, ZF and PF are those of the byte
//!    addition or subtraction of the correction, which is 0 or 6 \[3]
//!    \[1, `AAA`, `AAS`].
//! 5. AAM splits AL into quotient and remainder. AAD combines the two bytes
//!    modulo 256 and clears AH. The immediate gives the base, including
//!    nondecimal bases and a divide fault for AAM base zero \[3].
//!    SZP follow AL. AAM clears OF, AF and CF, and AAD sets them as the
//!    addition does \[3] \[1, `AAM`, `AAD`].
//!
//! 6. **Flags of a product** \[3]: a model that fits the recordings takes the magnitude of the
//!    multiplier one bit at a time, from the lowest. Each step adds the
//!    multiplicand to the upper part of the product if the bit is set, or
//!    subtracts it for a negative multiplier, and shifts the product right.
//!    The steps end after the highest set bit, but there are at least three,
//!    and with a negative multiplier at least three after the lowest set bit,
//!    within the operand width. SF, ZF, AF and PF are those of the addition
//!    or subtraction of the last step, which happens in the adder even if the
//!    bit is clear. The multiplier is the `r/m` operand, or the immediate.
//! 7. **Flags of a division** \[3], a model too: DIV subtracts the divisor from the partial
//!    remainder in each step, and all six flags are those of the subtraction
//!    for the last quotient bit. If the quotient does not fit, or the divisor
//!    is zero, the divisor also comes off the upper half once before the first
//!    step, and the flags are those of the step before the last. AAM by zero
//!    does the same with a zero upper half. IDIV ends with an operation of its
//!    own: the remainder with its sign, minus the divisor if the signs of
//!    dividend and divisor are equal, else plus the divisor. A negative
//!    dividend without remainder counts there as a remainder of minus the
//!    magnitude of the divisor. Before a fault the remainder is
//!    what the division of rule 2 ends in, and the operation is the same.
//!
//! Undefined flag values on the 386SX itself are unmeasured.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual*, chapter 17.
//! \[2] Intel, *Intel 64 and IA-32 Architectures Software Developer's Manual*,
//!      volume 2A, DAA and DAS instruction pages.
//! \[3] `single-source (SingleStepTests)`: every vector of a 386EX agrees.

use top_x86::{AF, CF, Flagged, OF, PF, SF, Width, ZF, add, logic, sub};

use super::{Checked, Execution, Target, UNKNOWN};
use crate::access::{Fault, Intent};
use crate::bus::Bus;
use crate::exception::Exception;
use crate::regs::gpr;
use crate::table::Map;

const AL: u8 = 0;
const AH: u8 = 4;
const ACC: Target = Target::Register(AL);
const DATA: Target = Target::Register(gpr::EDX as u8);

fn signed(width: Width, value: u32) -> i64 {
    i64::from(width.sign_extend(value) as i32)
}

fn signed_product(width: Width, left: u32, right: u32) -> (u64, bool) {
    let product = signed(width, left) * signed(width, right);
    (product as u64, product != signed(width, product as u32))
}

/// Quotient and remainder of two magnitudes, one quotient bit at a time. The
/// partial remainder has the operand width and loses the bit that a shift
/// after the first carries out of it. That matters only for a quotient that
/// does not fit.
fn long_division(dividend: u64, divisor: u64, width: Width) -> (u64, u64) {
    let (bits, mask) = (width.bits(), u64::from(width.mask()));
    let mut remainder = dividend >> bits & mask;
    let mut quotient = 0;
    for bit in (0..bits).rev() {
        remainder = remainder << 1 | dividend >> bit & 1;
        if bit != bits - 1 {
            remainder &= mask;
        }
        quotient <<= 1;
        if remainder >= divisor {
            remainder -= divisor;
            quotient |= 1;
        }
    }
    (quotient, remainder)
}

/// Steps of a multiplication in the count table: the binary logarithm of the
/// multiplier, rounded up, and at least 3 (rule 5 of [`crate::timing`]).
fn multiplier_steps(multiplier: i64) -> u32 {
    let size = multiplier.unsigned_abs();
    (u64::BITS - size.saturating_sub(1).leading_zeros()).max(3)
}

/// The flags of rule 6.
const PRODUCT: u32 = SF | ZF | AF | PF;

/// Flags after `left * right`, by rule 6. Both have their sign.
fn product_flags(flags: u32, left: i64, right: i64, width: Width) -> u32 {
    let (negative, size) = (right < 0, right.unsigned_abs());
    let minimum = if negative {
        size.trailing_zeros() + 4
    } else {
        3
    };
    let steps = (u64::BITS - size.leading_zeros()).max(minimum);
    let last = steps.min(width.bits()) - 1;
    // What the steps before the last leave in the upper part.
    let lower = left * (size & ((1 << last) - 1)) as i64;
    let (upper, operation): (_, fn(_, _, _, _, _) -> _) = if negative {
        (-lower >> last, sub)
    } else {
        (lower >> last, add)
    };
    let cut = |value: i64| value as u32 & width.mask();
    let changed = operation(flags, cut(upper), cut(left), false, width).flags;
    flags & !PRODUCT | changed & PRODUCT
}

/// Flags after `DIV` without a fault, by rule 7.
fn division_flags(flags: u32, dividend: u64, divisor: u64, width: Width) -> u32 {
    let partial = ((dividend >> 1) % divisor) << 1 | dividend & 1;
    sub(
        flags,
        partial as u32 & width.mask(),
        divisor as u32,
        false,
        width,
    )
    .flags
}

/// Flags that a faulting `DIV` or `AAM` leaves, by rule 7.
fn failed_division_flags(flags: u32, dividend: u64, divisor: u64, width: Width) -> u32 {
    let mask = u64::from(width.mask());
    let mut partial = dividend >> width.bits();
    if partial >= divisor {
        partial -= divisor;
    }
    for bit in (1..width.bits()).rev() {
        partial = partial << 1 | dividend >> bit & 1;
        if bit > 1 && partial >= divisor {
            partial = partial.wrapping_sub(divisor);
        }
        partial &= mask;
    }
    sub(flags, partial as u32, divisor as u32, false, width).flags
}

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn multiply(&mut self) -> Checked<()> {
        match (self.instruction.map, self.instruction.opcode) {
            (Map::One, 0xf6 | 0xf7) if self.field() >= 4 => self.implicit_arithmetic()?,
            (Map::Two, 0xaf) | (Map::One, 0x69 | 0x6b) => self.explicit_imul()?,
            (Map::One, 0x27 | 0x2f) => self.decimal_adjust(self.instruction.opcode == 0x2f),
            (Map::One, 0x37 | 0x3f) => self.ascii_adjust(self.instruction.opcode == 0x3f),
            (Map::One, 0xd4 | 0xd5) => self.radix_adjust(self.instruction.opcode == 0xd4)?,
            _ => return Err(UNKNOWN),
        }
        self.advance();
        Ok(())
    }

    fn set_adjusted_flags(&mut self, mask: u32, flags: u32) {
        self.registers.eflags = (self.registers.eflags & !mask) | flags;
    }

    fn store_pair(&mut self, width: Width, pair: u64) {
        if width == Width::Byte {
            self.store(ACC, pair as u32, Width::Word);
        } else {
            self.store(ACC, pair as u32, width);
            self.store(DATA, (pair >> width.bits()) as u32, width);
        }
    }

    fn implicit_arithmetic(&mut self) -> Checked<()> {
        let width = self.width();
        let source = self.place(width, Intent::Read)?;
        let right = self.load(source, width);
        let left = self.load(ACC, width);
        let (product, overflow, factors) = match self.field() {
            4 => {
                let product = u64::from(left) * u64::from(right);
                let factors = (i64::from(left), i64::from(right));
                (product, product > u64::from(width.mask()), factors)
            }
            5 => {
                let (product, overflow) = signed_product(width, left, right);
                let factors = (signed(width, left), signed(width, right));
                (product, overflow, factors)
            }
            field => return self.divide(width, field == 7, right),
        };
        self.store_pair(width, product);
        self.set_product_flags(width, factors, overflow);
        Ok(())
    }

    fn explicit_imul(&mut self) -> Checked<()> {
        let width = self.operand();
        let source = self.place(width, Intent::Read)?;
        let destination = Target::Register(self.field());
        let left = self.load(source, width);
        let right = match (self.instruction.map, self.instruction.opcode) {
            (Map::Two, _) => self.load(destination, width),
            (Map::One, 0x6b) => Width::Byte.sign_extend(self.instruction.immediate),
            (Map::One, _) => self.instruction.immediate,
        };
        let (product, overflow) = signed_product(width, left, right);
        self.store(destination, product as u32, width);
        let (left, right) = (signed(width, left), signed(width, right));
        let factors = match self.instruction.map {
            Map::Two => (right, left),
            Map::One => (left, right),
        };
        self.set_product_flags(width, factors, overflow);
        Ok(())
    }

    /// `factors` are the multiplicand and the multiplier.
    fn set_product_flags(&mut self, width: Width, factors: (i64, i64), overflow: bool) {
        self.units = multiplier_steps(factors.1);
        self.set_adjusted_flags(CF | OF, if overflow { CF | OF } else { 0 });
        let flags = self.registers.eflags;
        self.registers.eflags = product_flags(flags, factors.0, factors.1, width);
    }

    fn divide(&mut self, width: Width, is_signed: bool, divisor: u32) -> Checked<()> {
        let flags = self.registers.eflags;
        let bits = width.bits();
        let dividend = if width == Width::Byte {
            u64::from(self.load(ACC, Width::Word))
        } else {
            u64::from(self.load(DATA, width)) << bits | u64::from(self.load(ACC, width))
        };
        let (quotient, remainder) = if is_signed {
            let shift = 64 - 2 * bits;
            let dividend = ((dividend << shift) as i64) >> shift;
            let divisor = signed(width, divisor);
            let size = divisor.unsigned_abs();
            let (quotient, remainder) = long_division(dividend.unsigned_abs(), size, width);
            let negative = (dividend < 0) != (divisor < 0);
            let last = match (dividend < 0, remainder) {
                (true, 0) => size.wrapping_neg(),
                (true, _) => remainder.wrapping_neg(),
                (false, _) => remainder,
            };
            let operation = if negative { add } else { sub };
            let [last, by] = [last as u32, divisor as u32].map(|value| value & width.mask());
            self.registers.eflags = operation(flags, last, by, false, width).flags;
            if divisor == 0 || quotient > u64::from(width.sign()) - u64::from(!negative) {
                return Err(Fault::new(Exception::Divide).into());
            }
            let sign = |value: u64, negative| {
                if negative {
                    value.wrapping_neg()
                } else {
                    value
                }
            };
            (sign(quotient, negative), sign(remainder, dividend < 0))
        } else {
            let divisor = u64::from(divisor);
            // The quotient does not fit, or the divisor is zero.
            if dividend >> bits >= divisor {
                self.registers.eflags = failed_division_flags(flags, dividend, divisor, width);
                return Err(Fault::new(Exception::Divide).into());
            }
            self.registers.eflags = division_flags(flags, dividend, divisor, width);
            (dividend / divisor, dividend % divisor)
        };
        self.store_pair(
            width,
            (remainder << bits) | (quotient & u64::from(width.mask())),
        );
        Ok(())
    }

    fn adjust_low_digit(&self, al: u8) -> bool {
        al & 0x0f > 9 || self.registers.flag(AF)
    }

    fn decimal_adjust(&mut self, subtract: bool) {
        let al = self.registers.byte(AL);
        let low = self.adjust_low_digit(al);
        let high = al > 0x99 || self.registers.flag(CF);
        let correction = 6 * u8::from(low) + 0x60 * u8::from(high);
        let carry = high || (subtract && low && al < 6);
        let result = self.adjust(al, correction, subtract);
        self.registers.set_byte(AL, result);
        self.set_adjusted_flags(AF | CF, (AF * u32::from(low)) | (CF * u32::from(carry)));
    }

    /// `AL` with its correction. Sets the flags of the addition or
    /// subtraction.
    fn adjust(&mut self, al: u8, correction: u8, subtract: bool) -> u8 {
        let operation = if subtract { sub } else { add };
        let Flagged { value, flags } = operation(
            self.registers.eflags,
            u32::from(al),
            u32::from(correction),
            false,
            Width::Byte,
        );
        self.registers.eflags = flags;
        value as u8
    }

    fn ascii_adjust(&mut self, subtract: bool) {
        let al = self.registers.byte(AL);
        let adjust = self.adjust_low_digit(al);
        let ax = self.registers.general(AL, Width::Word);
        let change = if adjust { 0x106 } else { 0 };
        let ax = if subtract {
            ax.wrapping_sub(change)
        } else {
            ax.wrapping_add(change)
        };
        self.adjust(al, 6 * u8::from(adjust), subtract);
        self.registers.set_general(AL, Width::Word, ax & 0xff0f);
        self.set_adjusted_flags(AF | CF, if adjust { AF | CF } else { 0 });
    }

    fn radix_adjust(&mut self, split: bool) -> Checked<()> {
        let base = self.instruction.immediate as u8;
        let al = self.registers.byte(AL);
        let flags = self.registers.eflags;
        let (result, high) = if split {
            if base == 0 {
                self.registers.eflags = failed_division_flags(flags, al.into(), 0, Width::Byte);
                return Err(Fault::new(Exception::Divide).into());
            }
            (logic(flags, u32::from(al % base), Width::Byte), al / base)
        } else {
            let product = self.registers.byte(AH).wrapping_mul(base);
            let (al, product) = (u32::from(al), u32::from(product));
            (add(flags, al, product, false, Width::Byte), 0)
        };
        self.registers.set_byte(AL, result.value as u8);
        self.registers.set_byte(AH, high);
        self.registers.eflags = result.flags;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
