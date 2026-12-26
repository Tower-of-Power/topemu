// SPDX-License-Identifier: MPL-2.0
//! Control transfers on the saved instruction and data paths.
//!
//! 1. Only a taken transfer discards the queued words. Calls stack the
//!    PC after all extensions, even for an indirect EA. The branch base
//!    is always the opcode address plus two. See [`crate::exec_control`]
//!    for operand definitions and the individual instruction references.
//! 2. A new instruction stream starts after stack traffic. An odd PC
//!    faults before issuing any target fetch. At this boundary the short
//!    bus fault frame records the next PC. (Official \[1] §§6.1.2–6.1.3,
//!    p. 6-6, §6.2.1, pp. 6-21–6-22 and table 6-5, p. 6-27.)
//!
//! # Known limits
//!
//! Bus errors during data transfers and fault recovery belong to C-17.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.

use super::{
    BusUnit, Cpu, EXECUTE, JUMP_AFTER_PUSH, Mnemonic, PLACE_UNSUPPORTED, READ_DESTINATION,
    READ_OPERAND, Size, low_word,
};
use crate::bus::Pipe;
use crate::exception::{Frame, Vector};
use crate::exec_control::{self, ControlOutcome};

impl Cpu {
    pub(super) fn control(&mut self, op: u16, mnemonic: Mnemonic) {
        let [_, high, low, ..] = self.sequencer.words;
        let disp = i16::from_be_bytes(high.to_be_bytes());
        let start = self.pending.instruction_address;
        let step = self.sequencer.mode_field;
        let space = BusUnit::data_space(&self.registers);
        if step == JUMP_AFTER_PUSH {
            self.jump(self.sequencer.address);
            return;
        }
        match mnemonic {
            Mnemonic::Bra | Mnemonic::Bsr | Mnemonic::Bcc => {
                let target = exec_control::decode_branch_displacement(op, Some(high), Some(low))
                    .and_then(|offset| {
                        exec_control::branch_target(mnemonic, op, start, offset, self.registers.sr)
                    });
                match target {
                    Ok(Some(pc)) if mnemonic == Mnemonic::Bsr => self.call(pc),
                    Ok(Some(pc)) => self.jump(pc),
                    Ok(None) => self.retire(),
                    Err(_) => self.sequencer.place = PLACE_UNSUPPORTED,
                }
            }
            Mnemonic::Dbcc => {
                if let Some(pc) = exec_control::dbcc_target(op, start, disp, &mut self.registers) {
                    self.jump(pc);
                } else {
                    self.retire();
                }
            }
            Mnemonic::Scc => self.set_condition(op),
            Mnemonic::Jmp => self.jump(self.sequencer.address),
            Mnemonic::Jsr => self.call(self.sequencer.address),
            Mnemonic::Rtr if step == EXECUTE => {
                self.read_operand(self.registers.a[7], Size::Word, space, READ_OPERAND);
            }
            Mnemonic::Rtr if step == READ_OPERAND => {
                self.registers.set_ccr(low_word(self.sequencer.operand));
                self.registers.a[7] = self.registers.a[7].wrapping_add(2);
                self.read_operand(self.registers.a[7], Size::Long, space, READ_DESTINATION);
            }
            Mnemonic::Rts | Mnemonic::Rtd if step == EXECUTE => {
                self.read_operand(self.registers.a[7], Size::Long, space, READ_OPERAND);
            }
            Mnemonic::Rts | Mnemonic::Rtd | Mnemonic::Rtr => {
                let extra = if mnemonic == Mnemonic::Rtd {
                    i32::from(disp)
                } else {
                    0
                };
                self.registers.a[7] = self.registers.a[7].wrapping_add_signed(4 + extra);
                self.jump(self.sequencer.operand);
            }
            Mnemonic::Link | Mnemonic::LinkLong => {
                let offset = if mnemonic == Mnemonic::LinkLong {
                    let [a, b] = high.to_be_bytes();
                    let [c, d] = low.to_be_bytes();
                    i32::from_be_bytes([a, b, c, d])
                } else {
                    i32::from(disp)
                };
                let (sp, saved) = exec_control::link_frame(&mut self.registers, op, offset);
                self.write_operand(sp, Size::Long, saved);
            }
            Mnemonic::Unlk if step == EXECUTE => {
                let frame = self.registers.a[usize::from(op & 7)];
                self.read_operand(frame, Size::Long, space, READ_OPERAND);
            }
            Mnemonic::Unlk => {
                exec_control::unlink_frame(&mut self.registers, op, self.sequencer.operand);
                self.retire();
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    fn call(&mut self, target: u32) {
        self.sequencer.address = target;
        let sp = self.registers.a[7].wrapping_sub(4);
        self.registers.a[7] = sp;
        self.write_then(sp, Size::Long, self.registers.pc, JUMP_AFTER_PUSH);
    }

    pub(super) fn jump(&mut self, target: u32) {
        let start = self.pending.instruction_address;
        match exec_control::set_pc_checked(&mut self.registers, target, start) {
            ControlOutcome::Ok => {
                self.bus.pipe = Pipe::empty(target);
                self.trace_flow();
                self.retire();
            }
            ControlOutcome::AddressError { .. } => {
                self.take_exception(Vector::ADDRESS_ERROR, Frame::ShortBusFault, target, start);
            }
        }
    }

    fn set_condition(&mut self, op: u16) {
        let mut write = None;
        let result = exec_control::execute_scc(
            op,
            self.registers.pc,
            self.target(op),
            &mut self.registers,
            |address, byte| write = Some((address, byte)),
        );
        if result.is_err() {
            self.sequencer.place = PLACE_UNSUPPORTED;
        } else if let Some((address, byte)) = write {
            self.write_operand(address, Size::Byte, u32::from(byte));
        } else {
            self.retire();
        }
    }
}
