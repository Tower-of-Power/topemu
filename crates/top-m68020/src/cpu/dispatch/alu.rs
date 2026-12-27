// SPDX-License-Identifier: MPL-2.0
//! Integer arithmetic, comparison, logic and shifts on the MC68EC020 operand bus.
//!
//! # Operand fields
//!
//! ```text
//! ADD/SUB/CMP    11:9 Dn    8 direction   7:6 size   5:0 EA
//! MUL/DIV.W      11:9 Dn    8 signed      7:6 11     5:0 EA
//! MUL/DIV.L      15:6 010011000{0,1} 5:0 EA; word 1: 0 Dl/Dq:3 s w 0000000 Dh/Dr:3
//! AND/OR/EOR     11:9 Dn    8 direction   7:6 size   5:0 EA
//! ADDA/SUBA/CMPA 11:9 An    8 long        7:6 11     5:0 EA
//! ADDQ/SUBQ      11:9 count               7:6 size   5:0 EA
//! ADDX/SUBX/CMPM 11:9 Rx                  7:6 size   3 memory   2:0 Ry
//! register shift 11:9 count 8 left        7:6 size   5 reg   4:3 kind   2:0 Dy
//! memory shift   10:9 kind  8 left        7:6 11     5:0 EA
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. ADDI, SUBI and CMPI take one immediate word (low byte for .B)
//!    or two for .L before any destination extension. PC-relative CMPI
//!    therefore counts from the word after the immediate. Ordinary ADD,
//!    SUB and CMP can instead have an immediate as their source EA.
//!    (Official \[1] §2.2, pp. 4-4–4-9, 4-76–4-81, 4-174–4-179.)
//! 2. Memory destinations use the address of the read for the write,
//!    without the bus lock of TAS or CAS. Compares issue no write.
//!    Address arithmetic uses the full destination, including for a
//!    word-sized quick operation. See [the flag rules](crate::kernel::arith).
//!    (Official \[1] pp. 4-6, 4-10, 4-78, 4-139, 4-143, 4-176, 4-180
//!    and \[2] §§5.3.3, 8.2.8–8.2.11.)
//! 3. Memory ADDX and SUBX predecrement Ry then Rx. CMPM postincrements
//!    them in the same order. Each address update applies separately,
//!    even for the same register. A byte on A7 steps by two.
//!    (Official \[1] §§2.2.4–2.2.5, pp. 4-12, 4-82, 4-182 and \[2] §8.2.10.)
//! 4. AND and OR accept a data source or a memory destination. EOR
//!    always takes its source from Dn. ANDI, ORI and EORI use the same
//!    prefix sizes as ADDI. NOT writes its operand back. TST only reads,
//!    including PC-relative and immediate sources and word or long An.
//!    (Official \[1] pp. 4-15–4-19, 4-100–4-103, 4-148–4-154, 4-192–4-193
//!    and \[2] §§8.2.8–8.2.9, 8.2.11.)
//! 5. Register shifts and rotates take a count of 1–8 (zero encodes
//!    eight) or the low six bits of the original count register. Memory
//!    forms read a word and write one step back to the same address.
//!    Neither they nor logical writes assert RMC. See the flag rules
//!    in [the logic kernel](crate::kernel::logic). (Official \[1]
//!    pp. 4-21–4-24, 4-113–4-115, 4-160–4-165 and \[2] §§5.3.3, 8.2.12.)
//! 6. Word multiply and divide read a data EA once. Multiply uses the
//!    low word of Dn and replaces all of Dn. Divide uses all of Dn and
//!    puts the remainder above the quotient. N and Z test the product
//!    or the word quotient. V clears on success, C always clears and X
//!    survives. (Official \[1] pp. 4-92–4-99, 4-135–4-140.)
//! 7. A quotient outside the signed or unsigned word range sets V and
//!    retires without changing Dn. Zero divisors also leave Dn intact
//!    but trap through vector 5. Format $2 saves the updated SR, next PC
//!    and opcode address. N/Z on overflow and N/Z/V on zero divide are
//!    undefined. See [the division kernel](crate::kernel::muldiv) for
//!    the modelled values. (Official \[1] pp. 4-92–4-99 and \[2] §6.1,
//!    table 6-5. The undefined values have single-source support.)
//! 8. Long multiply reads a 32-bit data EA once, multiplies by Dl, and
//!    stores either the low 32 bits in Dl (setting V on signed or
//!    unsigned 32-bit overflow and leaving Dh intact) or the 64-bit
//!    product in Dh:Dl (clearing V and testing all 64 bits for N and Z).
//!    When Dh equals Dl in a wide product, the high half is written last.
//!    C clears and X survives; reserved bits in the second word are
//!    ignored. (Official \[1] pp. 4-135–4-140 and \[2] §8.2.8. Aliased
//!    write order has single-source support.)
//! 9. Long divide reads a 32-bit data EA once and divides 32-bit Dq or
//!    64-bit Dr:Dq. DIVUL.L, DIVSL.L and 64-bit DIVU.L/DIVS.L write the
//!    remainder to Dr and quotient to Dq, with the quotient winning when
//!    Dr equals Dq. Quotient overflow (including -2^31 / -1) sets V and
//!    leaves Dr and Dq intact. Zero divisors leave Dr and Dq intact and
//!    trap through vector 5 with format $2 saving the updated SR, next
//!    PC and opcode address. C clears and X survives; undefined overflow
//!    and zero-divide flags follow [the division kernel](crate::kernel::muldiv).
//!    (Official \[1] pp. 4-92–4-99 and \[2] §6.1, table 6-5. The
//!    undefined values have single-source support.)
//!
//! # Known unknowns
//!
//! U-4913 covers undefined division flags and aliased wide long
//! products. U-4965 covers reserved second-word bits. U-4971 and U-4972
//! cover operand-dependent word and long multiply and divide times
//! within the maxima in \[2] §8.2.8. U-4908 covers instruction timing
//! and Chip RAM waits. Bus fault restart belongs to C-17.
//!
//! # References
//!
//! - \[1] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.
//! - \[2] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.

use super::{
    BusUnit, Cpu, EXECUTE, Effective, Mnemonic, PLACE_UNSUPPORTED, READ_DESTINATION, READ_OPERAND,
    Size, high_word, low_word, predec,
};
use crate::decode::Mnemonic::{
    Add, Adda, Addi, Addq, Addx, And, Andi, Cmp, Cmpa, Cmpi, Cmpm, DivLong, Divs, Divu, Eor, Eori,
    MulLong, Muls, Mulu, Neg, Negx, Not, Or, Ori, ShiftMemory, ShiftRegister, Sub, Suba, Subi,
    Subq, Subx, Tst,
};
use crate::exception::{Frame, Vector};
use crate::kernel::logic::ShiftKind;
use crate::kernel::muldiv::{self, Div};
use crate::kernel::{arith, logic};
use crate::second::LongArithmetic;

/// Use the same width for consuming extensions, stepping an address
/// register, transferring the operand and applying the operation.
pub(super) fn size(op: u16, mnemonic: Mnemonic) -> Option<Size> {
    match mnemonic {
        Adda | Suba | Cmpa => Some(if op & 0x0100 == 0 {
            Size::Word
        } else {
            Size::Long
        }),
        ShiftMemory | Mulu | Muls | Divu | Divs => Some(Size::Word),
        MulLong | DivLong => Some(Size::Long),
        Add | Addi | Addq | Addx | Sub | Subi | Subq | Subx | Cmp | Cmpi | Cmpm | Neg | Negx
        | And | Andi | Or | Ori | Eor | Eori | Not | Tst | ShiftRegister => {
            Size::from_field(op >> 6)
        }
        _ => None,
    }
}

fn shift_kind(field: u16) -> ShiftKind {
    match field & 3 {
        0 => ShiftKind::Arithmetic,
        1 => ShiftKind::Logical,
        2 => ShiftKind::RotateExtend,
        _ => ShiftKind::Rotate,
    }
}

impl Cpu {
    pub(super) fn alu(&mut self, op: u16, mnemonic: Mnemonic, size: Size) {
        if matches!(mnemonic, MulLong | DivLong) {
            self.long_muldiv(op, mnemonic);
            return;
        }
        let Some((target, dst, src)) = self.alu_operands(op, mnemonic, size) else {
            return;
        };
        let sr = self.registers.sr;
        if mnemonic == Tst {
            self.registers.set_ccr(logic::tst(dst, size, sr));
            self.retire();
            return;
        }
        if let Effective::AddressRegister(reg) = target {
            let address = &mut self.registers.a[usize::from(reg)];
            match mnemonic {
                Adda | Addq => *address = arith::adda(dst, src, size),
                Suba | Subq => *address = arith::suba(dst, src, size),
                Cmpa => self.registers.set_ccr(arith::cmpa(dst, src, size, sr)),
                _ => {
                    self.sequencer.place = PLACE_UNSUPPORTED;
                    return;
                }
            }
            self.retire();
            return;
        }
        let (result, flags) = match mnemonic {
            Add | Addi | Addq => arith::add(dst, src, size, sr),
            Sub | Subi | Subq => arith::sub(dst, src, size, sr),
            Addx => arith::addx(dst, src, size, sr),
            Subx => arith::subx(dst, src, size, sr),
            Neg => arith::neg(dst, size, sr),
            Negx => arith::negx(dst, size, sr),
            Mulu | Muls => muldiv::mul_w(low_word(src), low_word(dst), mnemonic == Muls, sr),
            Divu | Divs => match muldiv::div_w(dst, low_word(src), mnemonic == Divs, sr) {
                Div::Ok {
                    quotient,
                    remainder,
                    ccr,
                } => (muldiv::pack_div_w(quotient, remainder), ccr),
                Div::Overflow { ccr } => {
                    self.registers.set_ccr(ccr);
                    self.retire();
                    return;
                }
                Div::DivideByZero { ccr } => {
                    self.registers.set_ccr(ccr);
                    self.instruction_trap(Vector::ZERO_DIVIDE, Frame::InstructionAddress);
                    return;
                }
            },
            And | Andi => logic::and(dst, src, size, sr),
            Or | Ori => logic::or(dst, src, size, sr),
            Eor | Eori => logic::eor(dst, src, size, sr),
            Not => logic::not(dst, size, sr),
            ShiftRegister => shift_kind(op >> 3).apply(op & 0x0100 != 0, dst, src, size, sr),
            ShiftMemory => {
                let (word, flags) =
                    logic::shift_memory(low_word(dst), shift_kind(op >> 9), op & 0x0100 != 0, sr);
                (u32::from(word), flags)
            }
            Cmp | Cmpi | Cmpm => {
                self.registers.set_ccr(arith::cmp(dst, src, size, sr));
                self.retire();
                return;
            }
            _ => {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return;
            }
        };
        self.registers.set_ccr(flags);
        match target {
            Effective::DataRegister(reg) => {
                self.registers.d[usize::from(reg)] = result;
                self.retire();
            }
            Effective::Memory(address) => self.write_operand(address, size, result),
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    fn long_muldiv(&mut self, op: u16, mnemonic: Mnemonic) {
        let Some(src) = self.read_effective(op, Size::Long) else {
            return;
        };
        let spec = LongArithmetic::from_word(self.sequencer.words[1]);
        let high_reg = usize::from(spec.high);
        let low_reg = usize::from(spec.low);
        let sr = self.registers.sr;
        if mnemonic == MulLong {
            let (high, low, ccr) =
                muldiv::mul_l(src, self.registers.d[low_reg], spec.signed, spec.wide, sr);
            muldiv::apply_mul_l(
                &mut self.registers.d,
                high_reg,
                low_reg,
                high,
                low,
                spec.wide,
            );
            self.registers.set_ccr(ccr);
            self.retire();
            return;
        }
        let keep_remainder = spec.wide || spec.high != spec.low;
        let outcome = muldiv::div_l(
            self.registers.d[high_reg],
            self.registers.d[low_reg],
            src,
            spec.signed,
            spec.wide,
            keep_remainder,
            sr,
        );
        match outcome {
            Div::Ok { ccr, .. } => {
                muldiv::apply_div_l(
                    &mut self.registers.d,
                    high_reg,
                    low_reg,
                    outcome,
                    keep_remainder,
                );
                self.registers.set_ccr(ccr);
                self.retire();
            }
            Div::Overflow { ccr } => {
                self.registers.set_ccr(ccr);
                self.retire();
            }
            Div::DivideByZero { ccr } => {
                self.registers.set_ccr(ccr);
                self.instruction_trap(Vector::ZERO_DIVIDE, Frame::InstructionAddress);
            }
        }
    }

    /// Destination, old value and source (or shift count). Unary
    /// operations use just the old value. A pending read suspends this step.
    fn alu_operands(
        &mut self,
        op: u16,
        mnemonic: Mnemonic,
        size: Size,
    ) -> Option<(Effective, u32, u32)> {
        let reg = (op.to_be_bytes()[0] >> 1) & 7;
        if mnemonic == ShiftRegister {
            let dst = op.to_be_bytes()[1] & 7;
            let count = if op & 0x0020 == 0 {
                arith::quick_imm(op >> 9)
            } else {
                self.registers.d[usize::from(reg)]
            };
            return Some((
                Effective::DataRegister(dst),
                self.registers.d[usize::from(dst)],
                count,
            ));
        }
        if matches!(mnemonic, Addx | Subx | Cmpm) && op & 8 != 0 {
            let src = self.read_arithmetic_pair(op, reg, mnemonic, size)?;
            let target = Effective::Memory(self.sequencer.address);
            return Some((target, self.sequencer.operand, src));
        }

        let value = self.read_effective(op, size)?;
        let target = self.target(op);
        let data = self.registers.d[usize::from(reg)];
        Some(match mnemonic {
            Adda | Suba | Cmpa => (
                Effective::AddressRegister(reg),
                self.registers.a[usize::from(reg)],
                value,
            ),
            Add | Sub | And | Or | Eor if op & 0x0100 != 0 => (target, value, data),
            Add | Sub | Cmp | Addx | Subx | And | Or | Mulu | Muls | Divu | Divs => {
                (Effective::DataRegister(reg), data, value)
            }
            Addq | Subq => (target, value, arith::quick_imm(op >> 9)),
            Addi | Subi | Cmpi | Andi | Ori | Eori => {
                let [_, first, second, ..] = self.sequencer.words;
                let immediate = if size == Size::Long {
                    (u32::from(first) << 16) | u32::from(second)
                } else {
                    u32::from(first) & size.mask()
                };
                (target, value, immediate)
            }
            Neg | Negx | Not | Tst | ShiftMemory => (target, value, 0),
            _ => {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return None;
            }
        })
    }

    /// Only form the second address after the entire source has arrived.
    /// The pair has no extensions, so its source fits in words 1 and 2
    /// while the bus fills the operand latch with the destination.
    fn read_arithmetic_pair(
        &mut self,
        op: u16,
        dst: u8,
        mnemonic: Mnemonic,
        size: Size,
    ) -> Option<u32> {
        let (reg, next) = match self.sequencer.mode_field {
            EXECUTE => (op.to_be_bytes()[1] & 7, READ_OPERAND),
            READ_OPERAND => {
                self.sequencer.words[1] = high_word(self.sequencer.operand);
                self.sequencer.words[2] = low_word(self.sequencer.operand);
                (dst, READ_DESTINATION)
            }
            READ_DESTINATION => {
                let [_, high, low, ..] = self.sequencer.words;
                return Some((u32::from(high) << 16) | u32::from(low));
            }
            _ => {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return None;
            }
        };
        let address = if mnemonic == Cmpm {
            self.postincrement(reg, size)
        } else {
            predec(&mut self.registers, usize::from(reg), size)
        };
        self.sequencer.address = address;
        self.read_operand(address, size, BusUnit::data_space(&self.registers), next);
        None
    }
}
