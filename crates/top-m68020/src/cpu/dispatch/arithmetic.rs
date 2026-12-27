// SPDX-License-Identifier: MPL-2.0
//! Integer arithmetic and comparison on the MC68EC020 operand bus.
//!
//! # Operand fields
//!
//! ```text
//! ADD/SUB/CMP    11:9 Dn    8 direction   7:6 size   5:0 EA
//! ADDA/SUBA/CMPA 11:9 An    8 long        7:6 11     5:0 EA
//! ADDQ/SUBQ      11:9 count               7:6 size   5:0 EA
//! ADDX/SUBX/CMPM 11:9 Rx                  7:6 size   3 memory   2:0 Ry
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
//!
//! # Known unknowns
//!
//! U-4908 covers instruction timing and Chip RAM waits. Bus fault
//! restart belongs to C-17.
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
    Add, Adda, Addi, Addq, Addx, Cmp, Cmpa, Cmpi, Cmpm, Neg, Negx, Sub, Suba, Subi, Subq, Subx,
};
use crate::kernel::arith;

/// Use the same width for consuming extensions, stepping an address
/// register, transferring the operand and applying the arithmetic.
pub(super) fn size(op: u16, mnemonic: Mnemonic) -> Option<Size> {
    match mnemonic {
        Adda | Suba | Cmpa => Some(if op & 0x0100 == 0 {
            Size::Word
        } else {
            Size::Long
        }),
        Add | Addi | Addq | Addx | Sub | Subi | Subq | Subx | Cmp | Cmpi | Cmpm | Neg | Negx => {
            Size::from_field(op >> 6)
        }
        _ => None,
    }
}

impl Cpu {
    pub(super) fn arithmetic(&mut self, op: u16, mnemonic: Mnemonic, size: Size) {
        let Some((target, dst, src)) = self.arithmetic_operands(op, mnemonic, size) else {
            return;
        };
        let sr = self.registers.sr;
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

    /// Destination location, its old value and the source. NEG and NEGX
    /// take only the old destination. A pending read suspends this step.
    fn arithmetic_operands(
        &mut self,
        op: u16,
        mnemonic: Mnemonic,
        size: Size,
    ) -> Option<(Effective, u32, u32)> {
        let reg = (op.to_be_bytes()[0] >> 1) & 7;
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
            Add | Sub if op & 0x0100 != 0 => (target, value, data),
            Add | Sub | Cmp | Addx | Subx => (Effective::DataRegister(reg), data, value),
            Addq | Subq => (target, value, arith::quick_imm(op >> 9)),
            Addi | Subi | Cmpi => {
                let [_, first, second, ..] = self.sequencer.words;
                let immediate = if size == Size::Long {
                    (u32::from(first) << 16) | u32::from(second)
                } else {
                    u32::from(first) & size.mask()
                };
                (target, value, immediate)
            }
            Neg | Negx => (target, value, 0),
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
