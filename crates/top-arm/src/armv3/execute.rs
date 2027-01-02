// SPDX-License-Identifier: MPL-2.0
//! ARM60 instruction execution (`ARMv3` notes 1–11).
//!
//! Dispatch follows the instruction's pipeline advance. A register-controlled
//! shift adds its latch cycle before the advance. Multi-beat data operations
//! resume from the remaining register mask or swap half in the scalar state.

use top_bus::{Bus, CycleKind};

use super::core::{
    Arm60, Arm60Exception, Arm60Mode, C, F, FLAGS, I, N, PC26, PSR_MASK, Refill, Stage, Transfer,
    TransferContext, V, Z,
};
use super::{Arm60Width, Armv3Class, booth_multiply_cycles, class_of, rotate_unaligned_word};
use crate::Kind;
use crate::alu::add_with_carry;
use crate::arm::{Block, shift_imm, shift_reg};

pub(super) const fn reg(op: u32, shift: u32) -> usize {
    ((op >> shift) & 15) as usize
}

pub(super) const fn bit(op: u32, index: u32) -> bool {
    op & (1 << index) != 0
}

pub(super) const fn immediate(op: u32) -> u32 {
    (op & 0xFF).rotate_right(((op >> 8) & 15) * 2)
}

pub(super) const fn block_shape(op: u32) -> Block {
    Block {
        pre: bit(op, 24),
        up: bit(op, 23),
        psr: bit(op, 22),
        writeback: bit(op, 21),
        load: bit(op, 20),
    }
}

impl Arm60 {
    pub(super) const fn condition(&self) -> bool {
        let n = self.s.cpsr & N != 0;
        let z = self.s.cpsr & Z != 0;
        let c = self.s.cpsr & C != 0;
        let v = self.s.cpsr & V != 0;
        match self.s.op >> 28 {
            0 => z,
            1 => !z,
            2 => c,
            3 => !c,
            4 => n,
            5 => !n,
            6 => v,
            7 => !v,
            8 => c && !z,
            9 => !c || z,
            10 => n == v,
            11 => n != v,
            12 => !z && n == v,
            13 => z || n != v,
            14 => true,
            _ => false,
        }
    }

    pub(super) fn execute<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        use Armv3Class as Class;
        if !self.condition() {
            self.retire(bus, commit);
            return;
        }
        let op = self.s.op;
        match class_of(op) {
            Class::DpReg | Class::DpImm => self.data_processing(bus, commit),
            Class::Mrs | Class::MsrReg | Class::MsrImm => self.psr_transfer(bus, commit),
            Class::Mul => self.multiply(),
            Class::Swp => self.swap(),
            Class::Single => self.single(),
            Class::Block => self.block(),
            Class::Branch => {
                if bit(op, 24) {
                    self.s.r[14] = self.operand_pc(4);
                }
                let offset = ((op << 8) as i32 >> 6) as u32;
                self.refill(self.pc_at(8).wrapping_add(offset), Refill::Instruction);
            }
            Class::Swi => {
                if B::OBSERVED && bus.wants_arm_swi() {
                    let [r0, r1, r2, r3, ..] = self.s.r;
                    bus.arm_swi(commit, self.s.insn_pc, op, [r0, r1, r2, r3], self.s.r[12]);
                }
                self.enter_exception(Arm60Exception::Swi, self.pc_at(4));
            }
            Class::Coprocessor | Class::Undefined => self.undefined(),
        }
    }

    fn undefined(&mut self) {
        if self.config.undef_handshake_i {
            self.s.stage = Stage::TrapInternal;
        } else {
            self.enter_exception(Arm60Exception::Undefined, self.pc_at(4));
        }
    }

    const fn operand_pc(&self, offset: u32) -> u32 {
        let addr = self.pc_at(offset);
        if self.in_26bit_mode() {
            self.packed_pc(addr)
        } else {
            addr
        }
    }

    fn operand(&self, reg: usize, offset: u32) -> u32 {
        if reg == 15 {
            self.operand_pc(offset)
        } else {
            self.s.r[reg]
        }
    }

    fn base(&self, reg: usize, offset: u32) -> u32 {
        if reg == 15 {
            self.pc_at(offset)
        } else {
            self.s.r[reg]
        }
    }

    fn restore_psr(&mut self, value: u32) {
        let mode = self.mode();
        if mode.is_26bit() {
            let mask = if mode.is_user() {
                FLAGS
            } else {
                FLAGS | I | F | 3
            };
            let psr = (value & (FLAGS | 3)) | ((value >> 20) & (I | F));
            self.set_cpsr((self.s.cpsr & !mask) | (psr & mask));
        } else if let Some(slot) = mode.spsr_slot() {
            self.set_cpsr(self.s.spsr[slot]);
        }
    }

    fn write_result<B: Bus>(
        &mut self,
        bus: &mut B,
        commit: u64,
        dest: usize,
        value: u32,
        restore: bool,
    ) {
        if dest == 15 {
            let target = if self.in_26bit_mode() {
                value & PC26
            } else {
                value
            };
            if restore {
                self.restore_psr(value);
            }
            self.refill(target, Refill::Instruction);
        } else {
            self.s.r[dest] = value;
            self.retire(bus, commit);
        }
    }

    fn data_processing<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        let op = self.s.op;
        let carry = self.s.cpsr & C != 0;
        let register_shift = !bit(op, 25) && bit(op, 4);
        let offset = if register_shift { 12 } else { 8 };
        let left = self.base(reg(op, 16), offset);
        let (right, shifter_carry) = if bit(op, 25) {
            let value = immediate(op);
            (
                value,
                if op & 0xF00 == 0 {
                    carry
                } else {
                    bit(value, 31)
                },
            )
        } else {
            let value = self.operand(reg(op, 0), offset);
            let shift_type = (op >> 5) & 3;
            if register_shift {
                shift_reg(shift_type, value, self.operand(reg(op, 8), 8) & 0xFF, carry)
            } else {
                shift_imm(shift_type, value, (op >> 7) & 31, carry)
            }
        };
        let opcode = (op >> 21) & 15;
        let flags = (shifter_carry, self.s.cpsr & V != 0);
        let (value, carry_out, overflow) = match opcode {
            0 | 8 => (left & right, flags.0, flags.1),
            1 | 9 => (left ^ right, flags.0, flags.1),
            2 | 10 => add_with_carry(left, !right, true),
            3 => add_with_carry(right, !left, true),
            4 | 11 => add_with_carry(left, right, false),
            5 => add_with_carry(left, right, carry),
            6 => add_with_carry(left, !right, carry),
            7 => add_with_carry(right, !left, carry),
            12 => (left | right, flags.0, flags.1),
            13 => (right, flags.0, flags.1),
            14 => (left & !right, flags.0, flags.1),
            _ => (!right, flags.0, flags.1),
        };
        let dest = reg(op, 12);
        let set = bit(op, 20);
        let test = matches!(opcode, 8..=11);
        if test && dest == 15 {
            self.restore_psr(value);
        } else if set && dest != 15 {
            self.set_nz(value);
            self.s.cpsr =
                (self.s.cpsr & !(C | V)) | (u32::from(carry_out) * C) | (u32::from(overflow) * V);
        }
        if test {
            self.retire(bus, commit);
        } else {
            self.write_result(bus, commit, dest, value, set);
        }
    }

    fn psr_transfer<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        let op = self.s.op;
        let slot = if bit(op, 22) {
            self.mode().spsr_slot()
        } else {
            None
        };
        match class_of(op) {
            Armv3Class::Mrs if op & 0x0FBF_0FFF == 0x010F_0000 && reg(op, 12) != 15 => {
                self.s.r[reg(op, 12)] = slot.map_or(self.s.cpsr, |index| self.s.spsr[index]);
            }
            Armv3Class::MsrReg if op & 0x0FB0_FFF0 == 0x0120_F000 && reg(op, 0) != 15 => {
                self.write_psr(slot, self.s.r[reg(op, 0)]);
            }
            Armv3Class::MsrImm if op & 0x0FB0_F000 == 0x0320_F000 => {
                self.write_psr(slot, immediate(op));
            }
            _ => {
                self.undefined();
                return;
            }
        }
        self.retire(bus, commit);
    }

    fn write_psr(&mut self, slot: Option<usize>, value: u32) {
        let op = self.s.op;
        let mut mask = if bit(op, 19) { FLAGS } else { 0 };
        if bit(op, 16) && !self.mode().is_user() {
            mask |= PSR_MASK & !FLAGS;
        }
        if let Some(index) = slot {
            self.s.spsr[index] = (self.s.spsr[index] & !mask) | (value & mask);
        } else if !bit(op, 22) {
            self.set_cpsr((self.s.cpsr & !mask) | (value & mask));
        }
    }

    pub(super) fn set_nz(&mut self, value: u32) {
        self.s.cpsr = (self.s.cpsr & !(N | Z)) | (value & N) | (u32::from(value == 0) * Z);
    }

    fn internal(&mut self, clocks: u8) {
        self.s.internal = clocks;
        self.s.stage = Stage::Internal;
    }

    fn multiply(&mut self) {
        let op = self.s.op;
        let multiplier = self.operand(reg(op, 8), 12);
        let product = if reg(op, 16) == reg(op, 0) {
            0
        } else {
            self.operand(reg(op, 0), 12).wrapping_mul(multiplier)
        };
        self.s.data.value = if bit(op, 21) {
            product.wrapping_add(self.operand(reg(op, 12), 12))
        } else {
            product
        };
        self.internal(booth_multiply_cycles(multiplier) as u8);
    }

    fn single(&mut self) {
        let op = self.s.op;
        let base = self.base(reg(op, 16), 8);
        let offset = if bit(op, 25) {
            shift_imm(
                (op >> 5) & 3,
                self.operand(reg(op, 0), 8),
                (op >> 7) & 31,
                self.s.cpsr & C != 0,
            )
            .0
        } else {
            op & 0xFFF
        };
        let updated = if bit(op, 23) {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        self.s.data = TransferContext {
            addr: if bit(op, 24) { updated } else { base },
            base: updated,
            value: self.operand(reg(op, 12), 12),
            list: 0,
            fault: false,
        };
        self.s.transfer = Transfer::Single;
        self.s.stage = Stage::Transfer;
    }

    fn swap(&mut self) {
        self.s.data = TransferContext {
            addr: self.base(reg(self.s.op, 16), 8),
            ..TransferContext::EMPTY
        };
        self.s.transfer = Transfer::SwapRead;
        self.s.stage = Stage::Transfer;
    }

    fn block(&mut self) {
        let op = self.s.op;
        let shape = block_shape(op);
        let base = self.base(reg(op, 16), 8);
        let list = op as u16;
        // The empty-list compatibility case is the ARM7TDMI baseline (U-1017).
        let span = if list == 0 { 64 } else { 4 * list.count_ones() };
        let (first, updated) = if shape.up {
            (base, base.wrapping_add(span))
        } else {
            let low = base.wrapping_sub(span);
            (low, low)
        };
        self.s.data = TransferContext {
            addr: first.wrapping_add(4 * u32::from(shape.pre == shape.up)),
            base: updated,
            value: 0,
            list: if list == 0 { 1 << 15 } else { list },
            fault: false,
        };
        self.s.transfer = Transfer::BlockFirst;
        self.s.stage = Stage::Transfer;
    }

    fn user_block(&self) -> bool {
        let list = self.s.op as u16;
        let load_pc = bit(self.s.op, 20) && (list == 0 || list & 0x8000 != 0);
        bit(self.s.op, 22) && !load_pc
    }

    fn set_transfer_reg(&mut self, reg: usize, value: u32, user: bool) {
        let slot = self.mode().bank_slot();
        match reg {
            8..=12 if user && slot == 1 => self.s.fiq_hi[reg - 8] = value,
            13..=14 if user && slot != 0 => self.s.bank[0][reg - 13] = value,
            0..=14 => self.s.r[reg] = value,
            _ => self.s.data.value = value,
        }
    }

    fn block_store(&self) -> u32 {
        let register = self.s.data.list.trailing_zeros() as usize;
        if register == 15 {
            return self.operand_pc(12);
        }
        if register == reg(self.s.op, 16) && bit(self.s.op, 21) {
            return if self.s.transfer == Transfer::BlockFirst {
                self.base(register, 8)
            } else {
                self.s.data.base
            };
        }
        let bank = if self.user_block() {
            Arm60Mode::Usr32
        } else {
            self.mode()
        };
        self.reg_in(bank, register).unwrap_or(0)
    }

    pub(super) fn data_pins(&self) -> (CycleKind, Arm60Width, Kind, u32, u32, bool) {
        let op = self.s.op;
        let block = matches!(self.s.transfer, Transfer::BlockFirst | Transfer::BlockRest);
        let width = Arm60Width::from_nbw(block || !bit(op, 22));
        let load = bit(op, 20);
        let (kind, value) = match self.s.transfer {
            Transfer::SwapRead => (CycleKind::RmwRead, 0),
            Transfer::SwapWrite => (CycleKind::RmwWrite, self.operand(reg(op, 0), 12)),
            Transfer::Single if !load => (CycleKind::Write, self.s.data.value),
            Transfer::BlockFirst | Transfer::BlockRest if !load => {
                (CycleKind::Write, self.block_store())
            }
            _ => (CycleKind::Read, 0),
        };
        let cycle = if self.s.transfer == Transfer::BlockRest {
            Kind::S
        } else {
            Kind::N
        };
        let force_user = self.s.transfer == Transfer::Single && !bit(op, 24) && bit(op, 21);
        let data = if width == Arm60Width::Byte {
            value & 0xFF
        } else {
            value
        };
        (
            kind,
            width,
            cycle,
            self.s.data.addr,
            data,
            !force_user && !self.in_user_mode(),
        )
    }

    pub(super) fn finish_data<B: Bus>(&mut self, bus: &mut B, data: u32, fault: bool, commit: u64) {
        let value = match self.s.transfer {
            Transfer::Single | Transfer::SwapRead if bit(self.s.op, 22) => data & 0xFF,
            Transfer::Single | Transfer::SwapRead => {
                let address = self.s.data.addr;
                let value = rotate_unaligned_word(data, address);
                if B::ARM60_ROTATION
                    && !fault
                    && address & 3 != 0
                    && (self.s.transfer == Transfer::SwapRead || bit(self.s.op, 20))
                {
                    bus.arm60_rotation(commit, self.s.insn_pc, address, value);
                }
                value
            }
            _ => data,
        };
        match self.s.transfer {
            Transfer::Single => self.finish_single(bus, value, fault, commit),
            Transfer::SwapRead | Transfer::SwapWrite if fault => self.data_abort(),
            Transfer::SwapRead => {
                self.s.data.value = value;
                self.s.transfer = Transfer::SwapWrite;
            }
            Transfer::SwapWrite => self.internal(1),
            Transfer::BlockFirst | Transfer::BlockRest => {
                self.finish_block_beat(bus, value, fault, commit);
            }
        }
    }

    fn finish_single<B: Bus>(&mut self, bus: &mut B, value: u32, fault: bool, commit: u64) {
        let op = self.s.op;
        let rn = reg(op, 16);
        let load = bit(op, 20);
        let writeback = !bit(op, 24) || bit(op, 21);
        let commit_base = if fault {
            self.config.pins.late_abort
        } else {
            !load || rn != reg(op, 12)
        };
        if writeback && rn != 15 && commit_base {
            self.s.r[rn] = self.s.data.base;
        }
        if fault {
            self.data_abort();
        } else if load {
            self.s.data.value = value;
            self.internal(1);
        } else if writeback && rn == 15 {
            self.refill(self.s.data.base, Refill::Instruction);
        } else {
            self.retire(bus, commit);
        }
    }

    fn finish_block_beat<B: Bus>(&mut self, bus: &mut B, value: u32, fault: bool, commit: u64) {
        let op = self.s.op;
        let rn = reg(op, 16);
        let load = bit(op, 20);
        let writeback = bit(op, 21);
        let user = self.user_block();
        if writeback && rn != 15 && self.s.transfer == Transfer::BlockFirst {
            self.set_transfer_reg(rn, self.s.data.base, user);
        }
        self.s.data.fault |= fault;
        let remaining = self.s.data.list;
        if load && !self.s.data.fault {
            self.set_transfer_reg(remaining.trailing_zeros() as usize, value, user);
        }
        self.s.data.list = remaining & remaining.wrapping_sub(1);
        if self.s.data.list != 0 {
            self.s.data.addr = self.s.data.addr.wrapping_add(4);
            self.s.transfer = Transfer::BlockRest;
        } else if self.s.data.fault {
            if load && writeback && rn != 15 {
                self.set_transfer_reg(rn, self.s.data.base, user);
            }
            self.data_abort();
        } else if load {
            self.internal(1);
        } else if writeback && rn == 15 {
            self.refill(self.s.data.base, Refill::Instruction);
        } else {
            self.retire(bus, commit);
        }
    }

    fn data_abort(&mut self) {
        self.enter_exception(Arm60Exception::DataAbort, self.pc_at(8));
    }

    pub(super) fn finish_internal<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        if self.s.stage == Stage::Shift {
            self.s.stage = Stage::Advance;
            return;
        }
        if self.s.stage == Stage::TrapInternal {
            self.enter_exception(Arm60Exception::Undefined, self.pc_at(4));
            return;
        }
        self.s.internal -= 1;
        if self.s.internal != 0 {
            return;
        }
        let op = self.s.op;
        let value = self.s.data.value;
        match class_of(op) {
            Armv3Class::Mul => {
                if bit(op, 20) {
                    self.set_nz(value);
                }
                self.write_result(bus, commit, reg(op, 16), value, false);
            }
            Armv3Class::Single => {
                let rd = reg(op, 12);
                if reg(op, 16) == 15 && rd != 15 && (!bit(op, 24) || bit(op, 21)) {
                    self.s.r[rd] = value;
                    self.refill(self.s.data.base, Refill::Instruction);
                } else {
                    self.write_result(bus, commit, rd, value, false);
                }
            }
            Armv3Class::Swp => self.write_result(bus, commit, reg(op, 12), value, false),
            Armv3Class::Block => {
                let list = op as u16;
                if list == 0 || list & 0x8000 != 0 {
                    self.write_result(bus, commit, 15, value, bit(op, 22));
                } else if bit(op, 21) && reg(op, 16) == 15 {
                    self.refill(self.s.data.base, Refill::Instruction);
                } else {
                    self.retire(bus, commit);
                }
            }
            _ => self.retire(bus, commit),
        }
    }
}
