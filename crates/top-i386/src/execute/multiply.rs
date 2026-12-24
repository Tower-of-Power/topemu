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
//!    product cannot be sign-extended from its low half. 6B sign-extends imm8.
//!    SF, ZF, AF and PF are preserved (inferred) \[1, `MUL`, `IMUL`].
//! 2. Division truncates toward zero and the remainder follows the dividend's
//!    sign. Zero divisors and out-of-range quotients fault before writeback.
//!    The signed minimum is in range. Flags are preserved (inferred)
//!    \[1, `DIV`, `IDIV`; crate rule 31].
//! 3. DAA/DAS correct the low digit by six and the high digit by 60h. The
//!    high correction uses the original AL above 99h or old CF, per the
//!    later manual \[2]. DAS also retains a borrow from the low correction.
//!    The 1986 listing \[1] gives other results with CF clear: for DAA with AL
//!    at FAh-FFh, and for DAS with AL at 9Ah-9Fh, or with AF set and AL at
//!    00h-05h or A0h-A5h. That the SX follows the later manual is inferred.
//!    SZP follow AL and OF is preserved (inferred) \[1, `DAA`, `DAS`].
//! 4. AAA/AAS clear the high nibble of AL. A low-digit correction sets AF
//!    and CF and adjusts AH by exactly one, independent of AL wrapping
//!    (inferred). OF, SF, ZF and PF are preserved (inferred) \[1, `AAA`, `AAS`].
//! 5. AAM splits AL into quotient and remainder. AAD combines the two bytes
//!    modulo 256 and clears AH. The immediate gives the base, including
//!    nondecimal bases and a divide fault for AAM base zero (inferred).
//!    SZP follow AL and OF, AF and CF are preserved (inferred) \[1, `AAM`, `AAD`].
//!
//! Undefined flag values on 386SX are unmeasured here.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual*, chapter 17.
//! \[2] Intel, *Intel 64 and IA-32 Architectures Software Developer's Manual*,
//!      volume 2A, DAA and DAS instruction pages.

use top_x86::{AF, CF, OF, Width, szp};

use super::{Checked, Execution, Exit, Target};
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

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn multiply(&mut self) -> Checked<()> {
        match (self.instruction.map, self.instruction.opcode) {
            (Map::One, 0xf6 | 0xf7) if self.field() >= 4 => self.implicit_arithmetic()?,
            (Map::Two, 0xaf) | (Map::One, 0x69 | 0x6b) => self.explicit_imul()?,
            (Map::One, 0x27 | 0x2f) => self.decimal_adjust(self.instruction.opcode == 0x2f),
            (Map::One, 0x37 | 0x3f) => self.ascii_adjust(self.instruction.opcode == 0x3f),
            (Map::One, 0xd4 | 0xd5) => self.radix_adjust(self.instruction.opcode == 0xd4)?,
            _ => return Err(Exit::Missing),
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
        let (product, overflow) = match self.field() {
            4 => {
                let product = u64::from(left) * u64::from(right);
                (product, product > u64::from(width.mask()))
            }
            5 => signed_product(width, left, right),
            field => return self.divide(width, field == 7, right),
        };
        self.store_pair(width, product);
        self.set_adjusted_flags(CF | OF, if overflow { CF | OF } else { 0 });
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
        self.set_adjusted_flags(CF | OF, if overflow { CF | OF } else { 0 });
        Ok(())
    }

    fn divide(&mut self, width: Width, is_signed: bool, divisor: u32) -> Checked<()> {
        if divisor == 0 {
            return Err(Fault::new(Exception::Divide).into());
        }
        let bits = width.bits();
        let dividend = if width == Width::Byte {
            u64::from(self.load(ACC, Width::Word))
        } else {
            u64::from(self.load(DATA, width)) << bits | u64::from(self.load(ACC, width))
        };
        let (quotient, remainder) = if is_signed {
            let shift = 64 - 2 * bits;
            let dividend = i128::from(((dividend << shift) as i64) >> shift);
            let divisor = i128::from(signed(width, divisor));
            let quotient = dividend / divisor;
            let limit = i128::from(width.sign());
            if !(-limit..limit).contains(&quotient) {
                return Err(Fault::new(Exception::Divide).into());
            }
            (quotient as u64, (dividend % divisor) as u64)
        } else {
            let divisor = u64::from(divisor);
            let quotient = dividend / divisor;
            if quotient > u64::from(width.mask()) {
                return Err(Fault::new(Exception::Divide).into());
            }
            (quotient, dividend % divisor)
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
        let result = if subtract {
            al.wrapping_sub(correction)
        } else {
            al.wrapping_add(correction)
        };
        let carry = high || (subtract && low && al < 6);
        self.registers.set_byte(AL, result);
        self.set_adjusted_flags(AF | CF, (AF * u32::from(low)) | (CF * u32::from(carry)));
        self.registers.eflags = szp(self.registers.eflags, u32::from(result), Width::Byte);
    }

    fn ascii_adjust(&mut self, subtract: bool) {
        let mut al = self.registers.byte(AL);
        let adjust = self.adjust_low_digit(al);
        if adjust {
            let ah = self.registers.byte(AH);
            let (low, high) = if subtract {
                (al.wrapping_sub(6), ah.wrapping_sub(1))
            } else {
                (al.wrapping_add(6), ah.wrapping_add(1))
            };
            al = low;
            self.registers.set_byte(AH, high);
        }
        self.registers.set_byte(AL, al & 0x0f);
        self.set_adjusted_flags(AF | CF, if adjust { AF | CF } else { 0 });
    }

    fn radix_adjust(&mut self, split: bool) -> Checked<()> {
        let base = self.instruction.immediate as u8;
        let al = self.registers.byte(AL);
        let (low, high) = if split {
            if base == 0 {
                return Err(Fault::new(Exception::Divide).into());
            }
            (al % base, al / base)
        } else {
            (
                al.wrapping_add(self.registers.byte(AH).wrapping_mul(base)),
                0,
            )
        };
        self.registers.set_byte(AL, low);
        self.registers.set_byte(AH, high);
        self.registers.eflags = szp(self.registers.eflags, u32::from(low), Width::Byte);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
