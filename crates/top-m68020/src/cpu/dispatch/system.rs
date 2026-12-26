// SPDX-License-Identifier: MPL-2.0
//! System instructions on the saved instruction and data paths.
//!
//! 1. Privilege violations precede extension decoding, EA updates and
//!    bus operands. Privilege and illegal-instruction frames point at
//!    the opcode. A trap stacks the PC past its optional operand.
//!    (Official \[1] §§6.1.4–6.1.6, pp. 6-6–6-8 and table 6-5, p. 6-26.)
//! 2. A breakpoint requests a word in CPU space, type zero, with the
//!    number on A4–A2. Keep the opcode queued until a replacement word
//!    arrives or the board signals BERR. (Official \[1] fig. 5-31,
//!    p. 5-45 and §5.4.2, p. 5-50.)
//! 3. RESET drives the external line for 512 clocks without changing
//!    the CPU registers. STOP loads SR and suspends fetch and execution.
//!    (Official \[1] §5.8, p. 5-77 and \[2] pp. 6-83, 6-85.)
//! 4. MOVES selects SFC for reads and DFC for writes. The EA update
//!    precedes sampling the source register. (Official \[2] pp. 6-24–6-26.)
//!
//! # Known limits
//!
//! Instruction timing outside the reset pulse is provisional (U-4908).
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.

use super::{
    BREAKPOINT_ACK, BusUnit, Cpu, DRIVE_RESET, EXECUTE, Effective, Mnemonic, PLACE_DISPATCH,
    PLACE_UNSUPPORTED, READ_OPERAND, RETIRE, Size, low_word,
};
use crate::bus::Pipe;
use crate::exception::{Frame, Vector};
use crate::exec_sys::{self, SystemOutcome};
use crate::second::AlternateMove;

const RESET_CLOCKS: u32 = 512;

pub(super) fn prefix_words(op: u16, mnemonic: Mnemonic) -> Option<u8> {
    use Mnemonic::{
        AndiToCcr, AndiToSr, Bkpt, EoriToCcr, EoriToSr, Illegal, MoveFromCcr, MoveFromSr,
        MoveToCcr, MoveToSr, MoveUsp, Movec, Moves, OriToCcr, OriToSr, Reset, Rte, Stop, Trap,
        Trapcc, Trapv,
    };
    match mnemonic {
        MoveFromSr | MoveFromCcr | MoveToSr | MoveToCcr | MoveUsp | Reset | Trap | Trapv | Bkpt
        | Illegal | Rte => Some(1),
        Movec | Moves | Stop | OriToCcr | OriToSr | AndiToCcr | AndiToSr | EoriToCcr | EoriToSr => {
            Some(2)
        }
        Trapcc => Some(match op & 7 {
            2 => 2,
            3 => 3,
            _ => 1,
        }),
        _ => None,
    }
}

/// RTE has its own sequencer for SR loads and restarting the pipe.
pub(super) fn writes_sr(mnemonic: Mnemonic) -> bool {
    matches!(
        mnemonic,
        Mnemonic::MoveToSr
            | Mnemonic::AndiToSr
            | Mnemonic::OriToSr
            | Mnemonic::EoriToSr
            | Mnemonic::Stop
    )
}

pub(super) fn privileged(mnemonic: Mnemonic) -> bool {
    matches!(
        mnemonic,
        Mnemonic::Movec
            | Mnemonic::Moves
            | Mnemonic::MoveFromSr
            | Mnemonic::MoveToSr
            | Mnemonic::MoveUsp
            | Mnemonic::OriToSr
            | Mnemonic::AndiToSr
            | Mnemonic::EoriToSr
            | Mnemonic::Stop
            | Mnemonic::Rte
            | Mnemonic::Reset
    )
}

impl Cpu {
    /// True while the RESET instruction drives the external reset line.
    /// [`Self::run`] stops on both edges so the board can observe them.
    #[must_use]
    pub const fn reset_output(&self) -> bool {
        self.sequencer.place == PLACE_DISPATCH && self.sequencer.mode_field == DRIVE_RESET
    }

    /// Terminate a waiting breakpoint acknowledge with BERR, as on a
    /// CD32 with no breakpoint hardware. Returns false without touching
    /// any other transfer. A board supplying a replacement instruction
    /// uses [`Self::complete_waiting_transfer`] instead.
    pub fn reject_breakpoint(&mut self) -> bool {
        if self.sequencer.place != PLACE_DISPATCH
            || self.sequencer.mode_field != BREAKPOINT_ACK
            || self.waiting_transfer().is_none()
        {
            return false;
        }
        let address = self.pending.instruction_address;
        self.take_exception(Vector::ILLEGAL, Frame::Short, address, address);
        true
    }

    pub(super) fn system(&mut self, op: u16, mnemonic: Mnemonic) {
        let extension = self.sequencer.words[1];
        let outcome = match mnemonic {
            Mnemonic::Rte => return self.begin_rte(self.pending.instruction_address),
            Mnemonic::Moves => return self.moves(op, extension),
            Mnemonic::Movec => {
                exec_sys::execute_movec(op, extension, &mut self.registers, &mut self.cache)
            }
            Mnemonic::Illegal => SystemOutcome::Exception {
                vector: Vector::ILLEGAL,
                frame: Frame::Short,
            },
            Mnemonic::Stop
            | Mnemonic::Reset
            | Mnemonic::Trap
            | Mnemonic::Trapcc
            | Mnemonic::Trapv => {
                let Ok(result) = exec_sys::execute_system_trap(
                    mnemonic,
                    op,
                    Some(extension),
                    &mut self.registers,
                ) else {
                    self.sequencer.place = PLACE_UNSUPPORTED;
                    return;
                };
                result
            }
            _ => {
                let Some(result) = self.status_move(op, mnemonic) else {
                    return;
                };
                result
            }
        };
        match outcome {
            SystemOutcome::Exception { vector, frame } => {
                if matches!(vector, Vector::ILLEGAL | Vector::PRIVILEGE) {
                    let start = self.pending.instruction_address;
                    self.take_exception(vector, frame, start, start);
                } else {
                    self.instruction_trap(vector, frame);
                }
            }
            SystemOutcome::ResetPulse => {
                self.sequencer.mode_field = DRIVE_RESET;
                self.sequencer.operand = RESET_CLOCKS;
            }
            SystemOutcome::Ok | SystemOutcome::Stopped | SystemOutcome::Moves { .. } => {
                if writes_sr(mnemonic) {
                    self.bus.pipe = Pipe::empty(self.registers.pc);
                }
                self.retire();
            }
        }
    }

    /// None means a bus access is outstanding or the operand was rejected.
    fn status_move(&mut self, op: u16, mnemonic: Mnemonic) -> Option<SystemOutcome> {
        let target = self.target(op);
        let source = if matches!(mnemonic, Mnemonic::MoveToCcr | Mnemonic::MoveToSr) {
            match target {
                Effective::DataRegister(reg) => low_word(self.registers.d[usize::from(reg)]),
                Effective::Memory(address) if self.sequencer.mode_field == EXECUTE => {
                    self.read_operand(address, Size::Word, self.operand_space(op), READ_OPERAND);
                    return None;
                }
                Effective::Memory(_) | Effective::Immediate(_) => low_word(self.sequencer.operand),
                Effective::AddressRegister(_) => {
                    self.sequencer.place = PLACE_UNSUPPORTED;
                    return None;
                }
            }
        } else {
            self.sequencer.words[1]
        };
        let Ok((outcome, value)) =
            exec_sys::execute_status_op(mnemonic, op, Some(source), target, &mut self.registers)
        else {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return None;
        };
        if let (Effective::Memory(address), Some(data)) = (target, value) {
            self.write_operand(address, Size::Word, u32::from(data));
            return None;
        }
        Some(outcome)
    }

    fn moves(&mut self, op: u16, extension: u16) {
        let Some(size) = Size::from_field(op >> 6) else {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        };
        let spec = AlternateMove::from_word(extension);
        let address = self.sequencer.address;
        if spec.to_memory {
            let value = self.registers.read_general(spec.register) & size.mask();
            self.sequencer.mode_field = RETIRE;
            self.bus.open(BusUnit::write_request(
                address,
                size,
                self.registers.dfc & 7,
                value,
            ));
        } else if self.sequencer.mode_field == EXECUTE {
            self.read_operand(address, size, self.registers.sfc & 7, READ_OPERAND);
        } else {
            exec_sys::load_moves(
                size,
                spec.register,
                self.sequencer.operand,
                &mut self.registers,
            );
            self.retire();
        }
    }
}
