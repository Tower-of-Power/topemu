// SPDX-License-Identifier: MPL-2.0
//! Shifts, rotates, double shifts, bit tests and bit scans.
//!
//! 1. C0h–C1h take an immediate count, D0h–D1h shift once, and D2h–D3h
//!    take CL. Even opcodes select a byte. Counts are masked to five bits.
//!    RCL and RCR rotate through CF. Field 6 aliases SHL (inferred).
//!    OF follows the last step at any count. SHL, SHR and SAR set AF. CF
//!    takes the last bit shifted out, which is 0 past the operand width,
//!    but SHL or SHR of a byte by 16 or 24 gives the same CF as by 8 \[2].
//!    \[1, `SAL`, `RCL`].
//! 2. A4h/A5h select SHLD and ACh/ADh select SHRD in the 0Fh map. The
//!    even opcodes take an immediate and the odd opcodes take CL. Both
//!    mask the count to five bits. CF takes the last bit shifted out and
//!    SF, ZF and PF describe the result. AF is set and OF records the sign
//!    change on the last single step. Word counts above 16 shift in the
//!    source register a second time, with the same flag rules \[2]
//!    \[1, `SHLD`, `SHRD`].
//! 3. A zero masked count still checks the destination for writing but
//!    writes the value back as it was, preserving all flags \[2]
//!    \[1, `SAL`, `RCL`, `SHLD`, `SHRD`].
//! 4. 0Fh A3h/ABh/B3h/BBh take a register offset and `0Fh BAh /4–/7`
//!    take an immediate for BT/BTS/BTR/BTC, respectively. All set CF
//!    from the old bit. OF is the exclusive or of the two top bits of the
//!    operand rotated right by the bit number, and the other flags stay
//!    \[2]. BT only reads.
//!    For a register offset into memory, the signed quotient rounded
//!    toward negative infinity selects an operand-sized unit. The adjusted
//!    address wraps at the address size (inferred) before the segment check.
//!    The bit within that unit, or within a register or immediate-indexed
//!    operand, is the offset modulo the operand width
//!    \[1, `BT`, `BTS`, `BTR`, `BTC`]. The manual takes an immediate offset
//!    modulo 32; for a word operand the modulus here is 16 (inferred).
//! 5. 0Fh BCh/BDh scan for the lowest/highest set bit. The operation
//!    listings give the correct ZF polarity, which the prose reverses.
//!    A zero source leaves the destination alone and sets the flags as for
//!    a zero result, with CF, OF and AF clear \[2]. A nonzero source clears
//!    ZF and writes the index \[1, `BSF`, `BSR`]. The other flags \[2]: BSF
//!    with an index above 0 has SF and PF of the index, and clears CF, OF and
//!    AF. In the other cases SF, AF and PF are those of zero minus the source.
//!    BSF then takes CF from bit 1 of the source and OF from its sign. BSR
//!    takes CF from the bit below the found one, and OF from the exclusive or
//!    of the two bits below it; for a source of 1, OF is set.
//!
//! See the crate's undefined-results table for behavior unconfirmed on the SX.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986), section 17.2.2.
//! \[2] `single-source (SingleStepTests)`: every vector of a 386EX agrees.

use top_x86::{AF, CF, OF, Width, logic, shift, sub, szp};

use super::{Checked, Execution, Target, UNKNOWN};
use crate::access::Intent;
use crate::bus::Bus;
use crate::decode::Place;
use crate::regs::gpr;
use crate::table::Map;

/// Flags of a bit scan that found the bit `index` of `value`, by rule 5.
fn scan_flags(flags: u32, value: u32, index: u32, reverse: bool, width: Width) -> u32 {
    if !reverse && index != 0 {
        return logic(flags, index, width).flags;
    }
    let (carry, overflow) = if reverse {
        // Both bits below the found one, in the places 1 and 0.
        let below = u64::from(value) << 2 >> index & 3;
        (
            below >> 1,
            if value == 1 {
                1
            } else {
                below >> 1 ^ below & 1
            },
        )
    } else {
        (
            u64::from(value >> 1 & 1),
            u64::from(value >> (width.bits() - 1)),
        )
    };
    let negated = sub(flags, 0, value, false, width).flags & !(CF | OF);
    negated | (CF * carry as u32) | (OF * overflow as u32)
}

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn bits(&mut self) -> Checked<()> {
        let opcode = self.instruction.opcode;
        match (self.instruction.map, opcode) {
            (Map::One, 0xc0 | 0xc1 | 0xd0..=0xd3) => self.shift_rotate(opcode)?,
            (Map::Two, 0xa4 | 0xa5 | 0xac | 0xad) => self.double_shift(opcode)?,
            (Map::Two, 0xa3 | 0xab | 0xb3 | 0xbb | 0xba) => self.bit_test(opcode)?,
            (Map::Two, 0xbc | 0xbd) => self.bit_scan(opcode == 0xbd)?,
            _ => return Err(UNKNOWN),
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
        let value = self.load(dst, width);
        if count == 0 {
            self.store(dst, value, width);
        } else {
            let result = shift(
                self.registers.eflags,
                self.field(),
                value,
                count as u8,
                width,
            );
            self.store(dst, result.value, width);
            self.registers.eflags = result.flags;
            if self.field() >= 4 {
                self.registers.eflags |= AF;
                // The bit that left first comes round again. The result is
                // 0, so OF is CF for SHL and 0 for SHR.
                let again = match self.field() {
                    5 if value & width.sign() != 0 => CF,
                    4 | 6 if value & 1 != 0 => CF | OF,
                    _ => 0,
                };
                if width == Width::Byte && matches!(count, 16 | 24) {
                    self.registers.eflags |= again;
                }
            }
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
        let value = self.load(dst, width);
        if count == 0 {
            self.store(dst, value, width);
            return Ok(());
        }
        let source = self.load(Target::Register(self.field()), width);

        // A second copy of the source supplies the bits after the first.
        let bits = width.bits();
        let [high, low] = if opcode & 8 == 0 {
            [value, source]
        } else {
            [source, value]
        };
        let stream =
            (u128::from(high) << (2 * bits)) | (u128::from(source) << bits) | u128::from(low);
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
        self.registers.eflags = szp(flags | AF, result, width);
        Ok(())
    }

    fn bit_test(&mut self, opcode: u8) -> Checked<()> {
        let field = self.field();
        let operation = match opcode {
            0xba if field >= 4 => field - 4,
            0xba => return Err(UNKNOWN),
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
        let number = offset % width.bits();
        let bit = 1 << number;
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
        // The two top bits of the rotated operand are the two below `bit`.
        let below = |steps| value >> ((number + width.bits() - steps) % width.bits()) & 1;
        self.registers.eflags = (self.registers.eflags & !(CF | OF))
            | (u32::from(value & bit != 0) * CF)
            | ((below(1) ^ below(2)) * OF);
        Ok(())
    }

    fn bit_string_place(&mut self, width: Width, offset: u32, intent: Intent) -> Checked<Target> {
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
            self.units = width.bits();
            self.registers.eflags = logic(self.registers.eflags, 0, width).flags;
        } else {
            let index = if reverse {
                value.ilog2()
            } else {
                value.trailing_zeros()
            };
            self.units = if reverse {
                width.bits() - 1 - index
            } else {
                index
            };
            self.store(Target::Register(self.field()), index, width);
            self.registers.eflags = scan_flags(self.registers.eflags, value, index, reverse, width);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
