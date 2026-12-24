// SPDX-License-Identifier: MPL-2.0
//! 80386 data transfers, arithmetic and logic.
//!
//! The one-byte map includes the arithmetic families at 00h–3Fh, their
//! immediate group at 80h–83h, and the move, exchange, unary and flag
//! instructions. The 0Fh map adds `SETcc`, extending moves and far loads.
//!
//! 1. ADC and SBB consume CF. Opcode 83h extends its immediate from a
//!    signed byte. CMP computes subtraction flags with a read-only operand
//!    \[1, `ADC`, `SBB`, `CMP`].
//! 2. TEST discards the AND result. OR, AND, XOR and TEST clear CF and OF.
//!    They also clear AF, which the manual leaves undefined \[2]
//!    \[1, `OR`, `AND`, `XOR`, `TEST`].
//! 3. INC and DEC preserve CF. NOT preserves all flags. NEG subtracts
//!    the operand from zero so that CF indicates a nonzero operand
//!    \[1, `INC`, `DEC`, `NOT`, `NEG`].
//! 4. A memory XCHG keeps the bus for the read and write, even without
//!    LOCK. The accumulator exchange at 90h leaves the state alone
//!    apart from advancing EIP \[1, `XCHG`].
//! 5. MOV with a direct offset uses the address size for the offset and
//!    defaults to DS. Segment MOV transfers a word in memory. When 8Ch
//!    names a general register, a 32-bit operand size clears its high half
//!    \[2] \[1, `MOV`].
//! 6. LEA computes the offset at the address size, then truncates or
//!    zero-extends to the operand size. It never checks a segment limit.
//!    XLAT adds unsigned AL to BX or EBX, wraps at the address size, and
//!    reads one byte through DS or its override \[1, `LEA`, `XLAT`].
//! 7. CBW/CWDE extend AL/AX into AX/EAX. CWD/CDQ fill DX/EDX with the
//!    accumulator's sign. SAHF copies five flags. LAHF supplies the
//!    reserved bits of AH as 0, 0, 1 at bits 5, 3, 1 \[2]
//!    \[1, `CBW`, `CWD`, `SAHF`, `LAHF`, 2.3.4].
//! 8. Far loads take an operand-sized offset followed by a word selector.
//!    The offset is read before the selector is checked, and a 16-bit
//!    address wraps between them \[2]. Both registers commit after the
//!    selector load succeeds \[1, `LGS`].
//! 9. `SETcc` writes a byte independent of the operand size. MOVZX and MOVSX
//!    extend a byte or word to the operand size \[1, `SETcc`, `MOVZX`, `MOVSX`].
//! 10. CMC, CLC and STC touch only CF. CLD and STD touch only DF
//!     \[1, `CMC`, `CLC`, `STC`, `CLD`, `STD`].
//! 11. The blank encodings 82h and F6/F7 /1 alias 80h and F6/F7 /0.
//!     D6h fills AL with CF without changing flags (crate rule 12,
//!     single-source 386EX, compare \[1, appendix A]).
//!
//! Segment descriptor loads and the interrupt shadow after MOV SS or LSS
//! require executor support \[1, `MOV`, `LGS`, 9.2].
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986), section 17.2.2
//! and the sections cited above. See the crate references for the edition.
//!
//! \[2] `single-source (SingleStepTests)`: every vector of a 386EX agrees.

use top_x86::{AF, CF, PF, SF, Width, ZF, binary, logic, step, sub};

use super::{Checked, Effect, Execution, Exit, Target, UNKNOWN};
use crate::access::Intent;
use crate::bus::Bus;
use crate::census::Feature;
use crate::decode::Place;
use crate::regs::{DF, FLAGS_ONES, Seg, gpr};
use crate::table::Map;

const ACC: Target = Target::Register(0);
const AH: Target = Target::Register(4);
const STATUS: u32 = SF | ZF | AF | PF | CF;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn data(&mut self) -> Checked<()> {
        let opcode = self.instruction.opcode;
        let width = self.width();
        let reg = Target::Register(self.field());
        match (self.instruction.map, opcode) {
            (Map::One, 0x00..=0x3f) if opcode & 7 < 6 => self.binary_form(opcode, width)?,
            (Map::One, 0x80..=0x83) => self.binary_immediate(opcode, width)?,
            (Map::One, 0x40..=0x4f) => {
                self.inc_dec(
                    Target::Register(opcode & 7),
                    self.operand(),
                    opcode & 8 != 0,
                );
            }
            (Map::One, 0xfe | 0xff) if self.field() < 2 => {
                let dst = self.place(width, Intent::Write)?;
                self.inc_dec(dst, width, self.field() == 1);
            }
            (Map::One, 0x84 | 0x85 | 0xa8 | 0xa9) => self.test_form(opcode, width)?,
            (Map::One, 0x86 | 0x87) => {
                let dst = self.place(width, Intent::Write)?;
                self.exchange(dst, reg, width);
            }
            (Map::One, 0x90) => {}
            (Map::One, 0x91..=0x97) => {
                self.exchange(ACC, Target::Register(opcode & 7), self.operand());
            }
            (Map::One, 0x88..=0x8b | 0xa0..=0xa3) => self.move_form(opcode, width)?,
            (Map::One, 0xb0..=0xbf | 0xc6 | 0xc7) => self.move_immediate(opcode)?,
            (Map::One, 0x8c | 0x8e) => self.move_segment(opcode == 0x8e)?,
            (Map::One, 0x8d) => self.lea(reg)?,
            (Map::One, 0x98 | 0x99) => self.extend_acc(opcode == 0x99),
            (Map::One, 0x9e | 0x9f) => self.transfer_flags(opcode == 0x9f),
            (Map::One, 0xc4) => self.load_far(Seg::Es)?,
            (Map::One, 0xc5) => self.load_far(Seg::Ds)?,
            (Map::One, 0xd6) => {
                let value = if self.registers.flag(CF) { 0xff } else { 0 };
                self.store(ACC, value, Width::Byte);
            }
            (Map::One, 0xd7) => self.xlat()?,
            (Map::One, 0xf5) => self.registers.eflags ^= CF,
            (Map::One, 0xf8) => self.registers.eflags &= !CF,
            (Map::One, 0xf9) => self.registers.eflags |= CF,
            (Map::One, 0xfc) => self.registers.eflags &= !DF,
            (Map::One, 0xfd) => self.registers.eflags |= DF,
            (Map::One, 0xf6 | 0xf7) => self.unary_group(width)?,
            (Map::Two, 0x90..=0x9f) => {
                let dst = self.place(Width::Byte, Intent::Write)?;
                self.store(dst, u32::from(self.condition()), Width::Byte);
            }
            (Map::Two, 0xb2) => self.load_far(Seg::Ss)?,
            (Map::Two, 0xb4) => self.load_far(Seg::Fs)?,
            (Map::Two, 0xb5) => self.load_far(Seg::Gs)?,
            (Map::Two, 0xb6 | 0xb7 | 0xbe | 0xbf) => self.move_extend(opcode, reg)?,
            (Map::Two, 0x21 | 0x23) => return Err(Exit::Missing(Feature::DebugRegisters)),
            (Map::Two, 0x24 | 0x26) => return Err(Exit::Missing(Feature::TestRegisters)),
            _ => return Err(UNKNOWN),
        }
        self.advance();
        Ok(())
    }

    fn binary_form(&mut self, opcode: u8, width: Width) -> Checked<()> {
        let op = opcode >> 3;
        let reg = Target::Register(self.field());
        let (dst, rhs) = match opcode & 7 {
            0 | 1 => {
                let dst = self.place(width, binary_intent(op))?;
                (dst, self.load(reg, width))
            }
            2 | 3 => {
                let src = self.place(width, Intent::Read)?;
                (reg, self.load(src, width))
            }
            _ => (ACC, self.instruction.immediate),
        };
        self.apply_binary(op, dst, rhs, width);
        Ok(())
    }

    fn binary_immediate(&mut self, opcode: u8, width: Width) -> Checked<()> {
        let op = self.field();
        let dst = self.place(width, binary_intent(op))?;
        let rhs = self.instruction.immediate;
        let rhs = if opcode == 0x83 {
            Width::Byte.sign_extend(rhs)
        } else {
            rhs
        };
        self.apply_binary(op, dst, rhs, width);
        Ok(())
    }

    fn apply_binary(&mut self, op: u8, dst: Target, rhs: u32, width: Width) {
        let lhs = self.load(dst, width);
        let (result, write) = binary(self.registers.eflags, op, lhs, rhs, width);
        if write {
            self.store(dst, result.value, width);
        }
        self.registers.eflags = result.flags;
    }

    fn inc_dec(&mut self, dst: Target, width: Width, down: bool) {
        let lhs = self.load(dst, width);
        let result = step(self.registers.eflags, lhs, down, width);
        self.store(dst, result.value, width);
        self.registers.eflags = result.flags;
    }

    fn test_form(&mut self, opcode: u8, width: Width) -> Checked<()> {
        let (lhs, rhs) = if opcode < 0xa8 {
            let lhs = self.place(width, Intent::Read)?;
            (lhs, self.load(Target::Register(self.field()), width))
        } else {
            (ACC, self.instruction.immediate)
        };
        self.test_bits(lhs, rhs, width);
        Ok(())
    }

    fn test_bits(&mut self, lhs: Target, rhs: u32, width: Width) {
        let value = self.load(lhs, width) & rhs;
        self.registers.eflags = logic(self.registers.eflags, value, width).flags;
    }

    fn unary_group(&mut self, width: Width) -> Checked<()> {
        match self.field() {
            0 | 1 => {
                let lhs = self.place(width, Intent::Read)?;
                self.test_bits(lhs, self.instruction.immediate, width);
            }
            2 | 3 => {
                let dst = self.place(width, Intent::Write)?;
                let value = self.load(dst, width);
                if self.field() == 2 {
                    self.store(dst, !value, width);
                } else {
                    let result = sub(self.registers.eflags, 0, value, false, width);
                    self.store(dst, result.value, width);
                    self.registers.eflags = result.flags;
                }
            }
            _ => return Err(UNKNOWN),
        }
        Ok(())
    }

    /// The first target is the only one that can be memory.
    fn exchange(&mut self, dst: Target, reg: Target, width: Width) {
        let first = self.load(dst, width);
        let second = self.load(reg, width);
        self.store(dst, second, width);
        self.store(reg, first, width);
    }

    fn move_form(&mut self, opcode: u8, width: Width) -> Checked<()> {
        let load = matches!(opcode, 0x8a | 0x8b | 0xa0 | 0xa1);
        let intent = if load { Intent::Read } else { Intent::Write };
        let (rm, reg) = if opcode < 0xa0 {
            (self.place(width, intent)?, Target::Register(self.field()))
        } else {
            (
                self.locate(
                    self.data_segment(),
                    self.instruction.immediate,
                    width,
                    intent,
                )?,
                ACC,
            )
        };
        let (src, dst) = if load { (rm, reg) } else { (reg, rm) };
        let value = self.load(src, width);
        self.store(dst, value, width);
        Ok(())
    }

    fn move_immediate(&mut self, opcode: u8) -> Checked<()> {
        let (dst, width) = match opcode {
            0xb0..=0xb7 => (Target::Register(opcode & 7), Width::Byte),
            0xb8..=0xbf => (Target::Register(opcode & 7), self.operand()),
            _ => {
                let width = self.width();
                (self.place(width, Intent::Write)?, width)
            }
        };
        self.store(dst, self.instruction.immediate, width);
        Ok(())
    }

    fn move_segment(&mut self, load: bool) -> Checked<()> {
        let seg = Seg::from_field(self.field()).ok_or(UNKNOWN)?;
        let width = Width::Word;
        if load {
            let src = self.place(width, Intent::Read)?;
            let selector = self.load(src, width) as u16;
            let segment = self.segment(seg, selector)?;
            self.registers.seg[seg as usize] = segment;
            if seg == Seg::Ss {
                self.effect = Effect::HoldAll;
            }
        } else {
            let dst = self.place(width, Intent::Write)?;
            let selector = self.registers.seg[seg as usize].selector;
            let width = match dst {
                Target::Register(_) => self.operand(),
                Target::Memory(_) => width,
            };
            self.store(dst, u32::from(selector), width);
        }
        Ok(())
    }

    fn lea(&mut self, dst: Target) -> Checked<()> {
        let Some(Place::Memory(address)) = self.instruction.modrm.map(|m| m.place) else {
            return Err(UNKNOWN);
        };
        let offset = address.offset(&self.registers.gpr);
        self.store(dst, offset, self.operand());
        Ok(())
    }

    fn extend_acc(&mut self, pair: bool) {
        let width = self.operand();
        if pair {
            let acc = self.load(ACC, width);
            let fill = if acc & width.sign() != 0 {
                width.mask()
            } else {
                0
            };
            self.store(Target::Register(gpr::EDX as u8), fill, width);
        } else {
            let narrow = if width == Width::Word {
                Width::Byte
            } else {
                Width::Word
            };
            let acc = self.load(ACC, narrow);
            self.store(ACC, narrow.sign_extend(acc), width);
        }
    }

    fn transfer_flags(&mut self, to_ah: bool) {
        if to_ah {
            let image = (self.registers.eflags & STATUS) | FLAGS_ONES;
            self.store(AH, image, Width::Byte);
        } else {
            let image = self.load(AH, Width::Byte);
            self.registers.eflags = (self.registers.eflags & !STATUS) | (image & STATUS);
        }
    }

    fn load_far(&mut self, seg: Seg) -> Checked<()> {
        let (offset, selector) = self.far_pointer()?;
        let segment = self.segment(seg, selector)?;
        self.store(Target::Register(self.field()), offset, self.operand());
        self.registers.seg[seg as usize] = segment;
        Ok(())
    }

    fn xlat(&mut self) -> Checked<()> {
        let index = self.load(ACC, Width::Byte);
        let mut offset = self.registers.gpr[gpr::EBX].wrapping_add(index);
        if !self.instruction.address32 {
            offset &= Width::Word.mask();
        }
        let src = self.locate(self.data_segment(), offset, Width::Byte, Intent::Read)?;
        let value = self.load(src, Width::Byte);
        self.store(ACC, value, Width::Byte);
        Ok(())
    }

    fn data_segment(&self) -> Seg {
        self.instruction.prefixes.segment.unwrap_or(Seg::Ds)
    }

    fn move_extend(&mut self, opcode: u8, dst: Target) -> Checked<()> {
        let width = if opcode & 1 == 0 {
            Width::Byte
        } else {
            Width::Word
        };
        let src = self.place(width, Intent::Read)?;
        let value = self.load(src, width);
        let value = if opcode & 8 == 0 {
            value
        } else {
            width.sign_extend(value)
        };
        self.store(dst, value, self.operand());
        Ok(())
    }
}

fn binary_intent(op: u8) -> Intent {
    if op == 7 { Intent::Read } else { Intent::Write }
}

#[cfg(test)]
mod tests;
