// SPDX-License-Identifier: MPL-2.0
//! Shifts, rotates, double shifts, bit tests and bit scans.
//!
//! 1. C0h–C1h take an immediate count, D0h–D1h shift once, and D2h–D3h
//!    take CL. Even opcodes select a byte. Counts are masked to five bits.
//!    RCL and RCR rotate through CF. Field 6 aliases SHL (inferred).
//!    The shared ALU keeps AF, uses the last step for multi-bit OF, and
//!    continues single shifts past the operand width for CF (inferred)
//!    \[1, `SAL`, `RCL`].
//! 2. A4h/A5h select SHLD and ACh/ADh select SHRD in the 0Fh map. The
//!    even opcodes take an immediate and the odd opcodes take CL. Both
//!    mask the count to five bits. CF takes the last bit shifted out and
//!    SF, ZF and PF describe the result. AF stays and OF records the sign
//!    change on the last single step (inferred). Word counts 16–31 keep
//!    shifting in bits from the source register, then from the original
//!    destination, with the same flag rules (inferred) \[1, `SHLD`, `SHRD`].
//! 3. A zero masked count still checks the destination for writing but
//!    skips the data read and write, preserving all flags (inferred)
//!    \[1, `SAL`, `RCL`, `SHLD`, `SHRD`].
//! 4. 0Fh A3h/ABh/B3h/BBh take a register offset and `0Fh BAh /4–/7`
//!    take an immediate for BT/BTS/BTR/BTC, respectively. All set CF
//!    from the old bit and keep the other flags (inferred). BT only reads.
//!    For a register offset into memory, the signed quotient rounded
//!    toward negative infinity selects an operand-sized unit. The adjusted
//!    address wraps at the address size (inferred) before the segment check.
//!    The bit within that unit, or within a register or immediate-indexed
//!    operand, is the offset modulo the operand width
//!    \[1, `BT`, `BTS`, `BTR`, `BTC`]. The manual takes an immediate offset
//!    modulo 32; for a word operand the modulus here is 16 (inferred).
//! 5. 0Fh BCh/BDh scan for the lowest/highest set bit. The operation
//!    listings give the correct ZF polarity, which the prose reverses.
//!    A zero source sets ZF and leaves the destination alone (inferred).
//!    A nonzero source clears ZF and writes the index. Other flags stay
//!    (inferred) \[1, `BSF`, `BSR`].
//!
//! See the crate's undefined-results table for behavior unconfirmed on the SX.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986), section 17.2.2.

use top_x86::{CF, OF, Width, ZF, shift, szp};

use super::{Checked, Execution, Exit, Target};
use crate::access::Intent;
use crate::bus::Bus;
use crate::decode::Place;
use crate::regs::gpr;
use crate::table::Map;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn bits(&mut self) -> Checked<()> {
        let opcode = self.instruction.opcode;
        match (self.instruction.map, opcode) {
            (Map::One, 0xc0 | 0xc1 | 0xd0..=0xd3) => self.shift_rotate(opcode)?,
            (Map::Two, 0xa4 | 0xa5 | 0xac | 0xad) => self.double_shift(opcode)?,
            (Map::Two, 0xa3 | 0xab | 0xb3 | 0xbb | 0xba) => self.bit_test(opcode)?,
            (Map::Two, 0xbc | 0xbd) => self.bit_scan(opcode == 0xbd)?,
            _ => return Err(Exit::Missing),
        }
        self.advance();
        Ok(())
    }

    fn cl(&self) -> u32 {
        self.registers.gpr[gpr::ECX] & 0xff
    }

    fn shift_rotate(&mut self, opcode: u8) -> Checked<()> {
        let width = self.width();
        let dst = self.place(width, Intent::Write)?;
        let count = match opcode {
            0xc0 | 0xc1 => self.instruction.immediate,
            0xd0 | 0xd1 => 1,
            _ => self.cl(),
        } & 31;
        if count != 0 {
            let value = self.load(dst, width);
            let result = shift(
                self.registers.eflags,
                self.field(),
                value,
                count as u8,
                width,
            );
            self.store(dst, result.value, width);
            self.registers.eflags = result.flags;
        }
        Ok(())
    }

    fn double_shift(&mut self, opcode: u8) -> Checked<()> {
        let width = self.operand();
        let dst = self.place(width, Intent::Write)?;
        let count = if opcode & 1 == 0 {
            self.instruction.immediate
        } else {
            self.cl()
        } & 31;
        if count == 0 {
            return Ok(());
        }
        let source = self.load(Target::Register(self.field()), width);
        let value = self.load(dst, width);

        // A copy of the original destination at the opposite end supplies
        // the bits shifted in after all source bits have been consumed.
        let bits = width.bits();
        let stream =
            (u128::from(value) << (2 * bits)) | (u128::from(source) << bits) | u128::from(value);
        let window = |steps| -> u32 {
            if opcode & 8 == 0 {
                (stream >> (2 * bits - steps)) as u32 & width.mask()
            } else {
                (stream >> steps) as u32 & width.mask()
            }
        };
        let before = window(count - 1);
        let result = window(count);
        let out = if opcode & 8 == 0 { width.sign() } else { 1 };
        let flags = (self.registers.eflags & !(CF | OF))
            | (u32::from(before & out != 0) * CF)
            | (u32::from((before ^ result) & width.sign() != 0) * OF);
        self.store(dst, result, width);
        self.registers.eflags = szp(flags, result, width);
        Ok(())
    }

    fn bit_test(&mut self, opcode: u8) -> Checked<()> {
        let field = self.field();
        let operation = match opcode {
            0xba if field >= 4 => field - 4,
            0xba => return Err(Exit::Missing),
            _ => (opcode >> 3) & 3,
        };
        let intent = if operation == 0 {
            Intent::Read
        } else {
            Intent::Write
        };
        let width = self.operand();
        let (dst, offset) = if opcode == 0xba {
            (self.place(width, intent)?, self.instruction.immediate)
        } else {
            let offset = self.registers.general(field, width);
            (self.bit_string_place(width, offset, intent)?, offset)
        };
        let bit = 1 << (offset % width.bits());
        let value = self.load(dst, width);
        let result = match operation {
            1 => value | bit,
            2 => value & !bit,
            3 => value ^ bit,
            _ => value,
        };
        if operation != 0 {
            self.store(dst, result, width);
        }
        self.registers.eflags = (self.registers.eflags & !CF) | (u32::from(value & bit != 0) * CF);
        Ok(())
    }

    fn bit_string_place(&self, width: Width, offset: u32, intent: Intent) -> Checked<Target> {
        let Some(Place::Memory(address)) = self.instruction.modrm.map(|modrm| modrm.place) else {
            return self.place(width, intent);
        };
        let index = width.sign_extend(offset) as i32;
        let delta = index.div_euclid(width.bits() as i32) * width.bytes() as i32;
        let adjusted = address
            .offset(&self.registers.gpr)
            .wrapping_add_signed(delta);
        let adjusted = if address.wide {
            adjusted
        } else {
            adjusted & 0xffff
        };
        self.locate(address.segment, adjusted, width, intent)
    }

    fn bit_scan(&mut self, reverse: bool) -> Checked<()> {
        let width = self.operand();
        let src = self.place(width, Intent::Read)?;
        let value = self.load(src, width);
        if value == 0 {
            self.registers.eflags |= ZF;
        } else {
            let index = if reverse {
                value.ilog2()
            } else {
                value.trailing_zeros()
            };
            self.store(Target::Register(self.field()), index, width);
            self.registers.eflags &= !ZF;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
