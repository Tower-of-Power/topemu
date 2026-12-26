// SPDX-License-Identifier: MPL-2.0
//! Sequencing of compare-and-swap and range checks.
//!
//! 1. RMC spans both CAS2 reads and any writes. Even a failed first
//!    comparison needs both operands. Failure suppresses all writes.
//!    TAS takes the same lock only for a memory destination. (Official
//!    \[1] §5.3.3, p. 5-39 and §8.2.16, p. 8-38.)
//! 2. CHK2 and CMP2 read consecutive bounds without locking. CHK and
//!    CHK2 trap after consuming the instruction. The frame contains
//!    both the following PC and the opcode address. (Official \[1]
//!    §6.1.4, pp. 6-6–6-7 and table 6-5, p. 6-26. See [`crate::exec_atomic`]
//!    for operand definitions.)
//!
//! # Known unknowns
//!
//! `U-4908` covers chip RAM arbitration during locked accesses.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.

use super::{
    BusUnit, Cpu, EXECUTE, Effective, Mnemonic, PLACE_UNSUPPORTED, READ_DESTINATION, READ_OPERAND,
    Size, WRITE_SECOND,
};
use crate::exception::{Frame, Vector};
use crate::exec_atomic::{self, CheckOutcome};
use crate::second::{BoundsCheck, CompareAndSwap, GeneralRegister};

impl Cpu {
    pub(super) fn compare_swap(&mut self, op: u16, mnemonic: Mnemonic) {
        let Some(size) = exec_atomic::cas_size(op) else {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        };
        let double = mnemonic == Mnemonic::Cas2;
        let [_, first, second, ..] = self.sequencer.words;
        let space = BusUnit::data_space(&self.registers);
        match self.sequencer.mode_field {
            EXECUTE => {
                if double {
                    let address = |word| {
                        self.registers
                            .read_general(GeneralRegister::from_word(word))
                    };
                    self.sequencer.address = address(first);
                    self.pending.cas2_address = address(second);
                }
                self.lock_rmw();
                self.read_operand(self.sequencer.address, size, space, READ_OPERAND);
            }
            READ_OPERAND if double => {
                self.pending.cas_compare = self.sequencer.operand;
                self.read_operand(self.pending.cas2_address, size, space, READ_DESTINATION);
            }
            READ_OPERAND | READ_DESTINATION => {
                let spec = CompareAndSwap::from_word(first);
                let other = CompareAndSwap::from_word(second);
                let value = if double {
                    self.pending.cas_compare
                } else {
                    self.sequencer.operand
                };
                let success = exec_atomic::compare_values(
                    size,
                    (spec, value),
                    double.then_some((other, self.sequencer.operand)),
                    &mut self.registers,
                );
                if !success {
                    self.unlock_rmw();
                    self.retire();
                    return;
                }
                let update = self.registers.d[usize::from(spec.update)] & size.mask();
                if double {
                    self.pending.cas2_update =
                        self.registers.d[usize::from(other.update)] & size.mask();
                    self.write_then(self.sequencer.address, size, update, WRITE_SECOND);
                } else {
                    self.write_operand(self.sequencer.address, size, update);
                }
            }
            WRITE_SECOND => {
                self.write_operand(self.pending.cas2_address, size, self.pending.cas2_update);
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    pub(super) fn check_bounds(&mut self, op: u16, mnemonic: Mnemonic) {
        let space = self.operand_space(op);
        let outcome = if mnemonic == Mnemonic::Chk {
            let size = exec_atomic::chk_size(op);
            let bound = match self.target(op) {
                Effective::DataRegister(reg) => self.registers.d[usize::from(reg)],
                Effective::Immediate(value) => value,
                Effective::Memory(address) if self.sequencer.mode_field == EXECUTE => {
                    self.read_operand(address, size, space, READ_OPERAND);
                    return;
                }
                Effective::Memory(_) => self.sequencer.operand,
                Effective::AddressRegister(_) => {
                    self.sequencer.place = PLACE_UNSUPPORTED;
                    return;
                }
            };
            let Ok(result) = exec_atomic::execute_chk(op, size, bound, &mut self.registers) else {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return;
            };
            result
        } else {
            let Some(size) = Size::from_field(op >> 9) else {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return;
            };
            let base = self.sequencer.address;
            match self.sequencer.mode_field {
                EXECUTE => {
                    self.read_operand(base, size, space, READ_OPERAND);
                    return;
                }
                READ_OPERAND => {
                    self.sequencer.words[2] = super::high_word(self.sequencer.operand);
                    self.sequencer.words[3] = super::low_word(self.sequencer.operand);
                    let upper = base.wrapping_add(size.bytes());
                    self.read_operand(upper, size, space, READ_DESTINATION);
                    return;
                }
                READ_DESTINATION => {
                    let [_, spec, high, low, _] = self.sequencer.words;
                    exec_atomic::check_pair(
                        size,
                        BoundsCheck::from_word(spec),
                        (u32::from(high) << 16) | u32::from(low),
                        self.sequencer.operand,
                        &mut self.registers,
                    )
                }
                _ => {
                    self.sequencer.place = PLACE_UNSUPPORTED;
                    return;
                }
            }
        };
        if outcome == CheckOutcome::TrapChk {
            self.take_exception(
                Vector::CHK,
                Frame::InstructionAddress,
                self.registers.pc,
                self.pending.instruction_address,
            );
        } else {
            self.retire();
        }
    }
}
