// SPDX-License-Identifier: MPL-2.0
//! MC68EC020 data movement on the instruction and operand buses.
//!
//! # Register and operand fields
//!
//! ```text
//! MOVE    13:12 size   11:9 destination register   8:6 mode   5:0 source EA
//! MOVEM   10 load       6 long   5:0 EA   next word register mask
//! MOVEP   11:9 Dn       7 store  6 long   2:0 An   next word signed offset
//! EXG     11:9 Rx       7:3 pair (8 DD, 9 AA, 17 DA)   2:0 Ry
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. MOVE consumes the source EA and samples its value before forming
//!    the destination. Each EA can have its own full extension and pointer
//!    read. MOVEA.W extends the word to all 32 bits and preserves the CCR.
//!    (Official \[1] §§2.2, 4, pp. 4-116–4-121 and \[2] §8.2.6.)
//! 2. MOVEM consumes its mask before the EA. One bit selects one complete
//!    operand, even when the bus splits it. Predecrement reverses the list
//!    and stores the original base less one operand for a selected base.
//!    Postincrement reads that slot but keeps the final cursor. MOVEP
//!    transfers one byte at a time, high byte first, two addresses apart.
//!    (Official \[1] pp. 4-126–4-130 and \[2] §§5.2, 8.2.7.)
//! 3. LEA and PEA use the address itself. Only PEA writes the stack.
//!    CLR on this processor writes zero without a destination read.
//!    Register widths and flags are in [`crate::kernel::data_move`].
//!    (Official \[1] pp. 4-69, 4-101–4-104, 4-114, 4-131, 4-160, 4-184
//!    and \[2] §§8.2.11, 8.2.16.)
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
    BusUnit, Cpu, EXECUTE, Effective, Mnemonic, Mode, PLACE_UNSUPPORTED, READ_OPERAND, Size,
};
use crate::decode::move_destination;
use crate::ea::sign_extend_word;
use crate::kernel::data_move as movement;
use crate::second::GeneralRegister;

// MOVE has no prefix word after the opcode. Use the spare half of the
// saved prefix to distinguish the two trips through the EA resolver.
const DESTINATION: u16 = 1;

pub(super) fn movem_mode(op: u16) -> Option<Mode> {
    match Mode::decode(op) {
        Some(Mode::PreDecrement(reg) | Mode::PostIncrement(reg)) => Some(Mode::Indirect(reg)),
        mode => mode,
    }
}

pub(super) fn list_size(op: u16) -> Size {
    if op & 0x0040 == 0 {
        Size::Word
    } else {
        Size::Long
    }
}

impl Cpu {
    pub(super) fn move_operand(&mut self, op: u16) {
        let (Some(size), Some(destination)) =
            (Size::from_move_field(op >> 12), move_destination(op))
        else {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        };
        if self.sequencer.words[1] == DESTINATION {
            let value = core::mem::take(&mut self.pending.cas_update);
            let flags = movement::nz_flags(value, size, self.registers.sr);
            self.registers.set_ccr(flags);
            self.write_operand(self.sequencer.address, size, value);
            return;
        }
        let value = match self.target(op) {
            Effective::DataRegister(reg) => self.registers.d[usize::from(reg)],
            Effective::AddressRegister(reg) => self.registers.a[usize::from(reg)],
            Effective::Memory(address) if self.sequencer.mode_field == EXECUTE => {
                self.read_operand(address, size, self.operand_space(op), READ_OPERAND);
                return;
            }
            Effective::Memory(_) | Effective::Immediate(_) => self.sequencer.operand,
        };
        match destination {
            Mode::AddressRegister(reg) => {
                self.registers.a[usize::from(reg)] = movement::movea_value(value, size);
            }
            Mode::DataRegister(reg) => {
                let dst = &mut self.registers.d[usize::from(reg)];
                let (result, flags) = movement::move_value(*dst, value, size, self.registers.sr);
                *dst = result;
                self.registers.set_ccr(flags);
            }
            mode => {
                // Both EA extensions can use all five sequencer words.
                self.pending.cas_update = value & size.mask();
                self.start_effective_address(mode, size);
                self.sequencer.operand = (u32::from(op) << 16) | u32::from(DESTINATION);
                return;
            }
        }
        self.retire();
    }

    pub(super) fn data_move(&mut self, op: u16, mnemonic: Mnemonic) {
        let x = usize::from((op >> 9) & 7);
        let y = usize::from(op & 7);
        let sr = self.registers.sr;
        let value = self.registers.d[y];
        match mnemonic {
            Mnemonic::Lea => self.registers.a[x] = movement::lea(self.sequencer.address),
            Mnemonic::Pea => {
                let (sp, data) = movement::pea(self.registers.a[7], self.sequencer.address);
                self.registers.a[7] = sp;
                self.write_operand(sp, Size::Long, data);
                return;
            }
            Mnemonic::Exg => match (op >> 3) & 31 {
                8 => self.registers.d.swap(x, y),
                9 => self.registers.a.swap(x, y),
                _ => core::mem::swap(&mut self.registers.d[x], &mut self.registers.a[y]),
            },
            Mnemonic::Moveq => {
                let (result, flags) = movement::moveq(op.to_be_bytes()[1], sr);
                self.registers.d[x] = result;
                self.registers.set_ccr(flags);
            }
            Mnemonic::Clr => {
                let Some(size) = Size::from_field(op >> 6) else {
                    self.sequencer.place = PLACE_UNSUPPORTED;
                    return;
                };
                let (result, flags) = movement::clr(value, size, sr);
                self.registers.set_ccr(flags);
                if let Effective::Memory(address) = self.target(op) {
                    self.write_operand(address, size, 0);
                    return;
                }
                self.registers.d[y] = result;
            }
            _ => {
                let (result, flags) = match mnemonic {
                    Mnemonic::Swap => movement::swap(value, sr),
                    Mnemonic::Extb => movement::extb_l(value, sr),
                    Mnemonic::Ext if op & 0x40 == 0 => movement::ext_w(value, sr),
                    Mnemonic::Ext => movement::ext_l(value, sr),
                    _ => {
                        self.sequencer.place = PLACE_UNSUPPORTED;
                        return;
                    }
                };
                self.registers.d[y] = result;
                self.registers.set_ccr(flags);
            }
        }
        self.retire();
    }

    pub(super) fn movem(&mut self, op: u16, mnemonic: Mnemonic) {
        let size = list_size(op);
        let mode = Mode::decode(op);
        let predec = match mode {
            Some(Mode::PreDecrement(reg)) => Some(reg),
            _ => None,
        };
        if self.sequencer.mode_field == READ_OPERAND {
            let index = self.sequencer.words[2].to_be_bytes()[1];
            let reg = GeneralRegister {
                address: index >= 8,
                number: index & 7,
            };
            if !reg.address || mode != Some(Mode::PostIncrement(reg.number)) {
                let value = movement::movem_load_value(self.sequencer.operand, size);
                self.registers.write_general(reg, value);
            }
        }
        // Keep the original base live for a self-reference. The cursor
        // is independent even if a control-mode load replaces its base.
        let Some(step) = movement::MovemStep::next(
            &mut self.sequencer.words[1],
            &mut self.sequencer.address,
            size,
            predec.is_some(),
        ) else {
            if let Some(Mode::PreDecrement(reg) | Mode::PostIncrement(reg)) = mode {
                self.registers.a[usize::from(reg)] = self.sequencer.address;
            }
            self.retire();
            return;
        };
        if mnemonic == Mnemonic::MovemToMemory {
            let value = step.store_value(&self.registers, size, predec);
            self.write_then(step.address, size, value, EXECUTE);
        } else {
            self.sequencer.words[2] = u16::from(step.reg_index);
            self.read_operand(step.address, size, self.operand_space(op), READ_OPERAND);
        }
    }

    pub(super) fn movep(&mut self, op: u16) {
        let size = list_size(op);
        let reg = usize::from((op >> 9) & 7);
        let (bytes, len) = movement::movep_bytes(self.registers.d[reg], size);
        let mut index = usize::from(self.sequencer.words[2]);
        if index >= len {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        }
        if self.sequencer.mode_field == READ_OPERAND {
            // Save the bytes already granted outside the next read's latch.
            let mut input = self.sequencer.word_addresses[2].to_be_bytes();
            input[index] = self.sequencer.operand.to_be_bytes()[3];
            self.sequencer.word_addresses[2] = u32::from_be_bytes(input);
            self.sequencer.words[2] += 1;
            index += 1;
            if index == len {
                let dst = &mut self.registers.d[reg];
                *dst = movement::movep_assemble(*dst, input, size);
                self.retire();
                return;
            }
        }
        let address = self.registers.a[usize::from(op & 7)]
            .wrapping_add(sign_extend_word(self.sequencer.words[1]))
            .wrapping_add(2 * u32::from(self.sequencer.words[2]));
        if op & 0x0080 == 0 {
            let space = BusUnit::data_space(&self.registers);
            self.read_operand(address, Size::Byte, space, READ_OPERAND);
        } else {
            self.sequencer.words[2] += 1;
            let next = if index + 1 == len {
                super::RETIRE
            } else {
                EXECUTE
            };
            self.write_then(address, Size::Byte, u32::from(bytes[index]), next);
        }
    }
}
