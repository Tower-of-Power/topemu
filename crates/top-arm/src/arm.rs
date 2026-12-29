// SPDX-License-Identifier: MPL-2.0
//! ARM state: table-generated decode and the instruction executors (`armv4t` header,
//! "Instruction classes", "Cycle timing" and quirks 1, 4, 5, 7-10, 15, 16).

use crate::alu::{add_with_carry, asr, lsl, lsr, multiply_cycles, ror, rrx};
use crate::bus::{Bus, CostClass, Kind, Size};
use crate::coprocessor::CoprocessorCall;
use crate::cpu::{ArmCore, FLAG_C, FLAG_N, FLAG_V, FLAG_Z, Mode};
use crate::level::{Arch, Level};
use crate::v6::{decode::place, psr};

/// Addressing mode and flags of a block transfer.
#[derive(Clone, Copy, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the independent P, U, S, W, L bits of the encoding"
)]
pub(crate) struct Block {
    pub(crate) pre: bool,
    pub(crate) up: bool,
    /// The S bit: user bank (STM, LDM without PC) or CPSR restore (LDM with PC).
    pub(crate) psr: bool,
    pub(crate) writeback: bool,
    pub(crate) load: bool,
}

/// Instruction class selected by opcode bits 27:20 and 7:4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// Data processing, shifted register operand.
    DpReg,
    /// Data processing, rotated immediate operand.
    DpImm,
    Mrs,
    MsrReg,
    MsrImm,
    Bx,
    Mul,
    MulLong,
    Swp,
    /// LDRH, STRH, LDRSB, LDRSH.
    Half,
    /// LDR, STR, LDRB, STRB.
    Single,
    Block,
    Branch,
    Swi,
    /// Undefined on `ARMv4T` without a coprocessor. What another level has in such a place
    /// is decided behind this class, so this list and its tables are the same for all.
    Undefined,
}

const fn classify(hi: u32, lo: u32, gba: bool) -> Class {
    // `hi` is opcode bits 27:20, `lo` is bits 7:4.
    match hi >> 5 {
        0b000 => {
            let opcode = (hi >> 1) & 0xF;
            let s = hi & 1 != 0;
            let test = matches!(opcode, 8..=11);
            if lo & 0b1001 == 0b1001 {
                // Multiply, swap and halfword transfers (bit 7 and bit 4 set).
                if lo & 0b0110 == 0 {
                    return match hi {
                        0x00..=0x03 => Class::Mul,
                        0x08..=0x0F => Class::MulLong,
                        0x10 | 0x14 => Class::Swp,
                        _ => Class::Undefined,
                    };
                }
                // Signed or halfword transfer. A store with the S bit is undefined on ARMv4T.
                let load = hi & 1 != 0;
                if !gba && !load && lo & 0b0110 != 0b0010 {
                    return Class::Undefined;
                }
                return Class::Half;
            }
            if test && !s {
                // The compare opcodes without S are the PSR transfers.
                return match (hi, lo) {
                    (0x10 | 0x14, 0) => Class::Mrs,
                    (0x12 | 0x16, 0) => Class::MsrReg,
                    (0x12, 1) => Class::Bx,
                    (0x10 | 0x14, _) if gba && lo & 1 == 0 => Class::Mrs,
                    (0x12 | 0x16, _) if gba && lo & 1 == 0 => Class::MsrReg,
                    _ => Class::Undefined,
                };
            }
            Class::DpReg
        }
        0b001 => {
            let opcode = (hi >> 1) & 0xF;
            let s = hi & 1 != 0;
            if matches!(opcode, 8..=11) && !s {
                if hi == 0x32 || hi == 0x36 {
                    Class::MsrImm
                } else {
                    Class::Undefined
                }
            } else {
                Class::DpImm
            }
        }
        0b010 => Class::Single,
        0b011 => {
            if lo & 1 != 0 {
                Class::Undefined
            } else {
                Class::Single
            }
        }
        0b100 => Class::Block,
        0b101 => Class::Branch,
        0b110 => Class::Undefined,
        _ => {
            if hi >= 0xF0 {
                Class::Swi
            } else {
                Class::Undefined
            }
        }
    }
}

const fn build_table(gba: bool) -> [Class; 4096] {
    let mut t = [Class::Undefined; 4096];
    let mut i = 0;
    while i < 4096 {
        t[i] = classify((i >> 4) as u32, (i & 0xF) as u32, gba);
        i += 1;
    }
    t
}

static TABLE: [Class; 4096] = build_table(false);
static GBA_TABLE: [Class; 4096] = build_table(true);

/// The class of an ARM opcode.
#[must_use]
pub(crate) fn class_of(op: u32) -> Class {
    TABLE[(((op >> 16) & 0xFF0) | ((op >> 4) & 0xF)) as usize]
}

/// GBA's coarse ARM decoder uses the same index with the GBA-6 encodings.
pub(crate) fn gba_class_of(op: u32) -> Class {
    GBA_TABLE[(((op >> 16) & 0xFF0) | ((op >> 4) & 0xF)) as usize]
}

/// Shift by an immediate amount field (`LSR #0` and `ASR #0` mean 32, `ROR #0` is RRX).
pub(crate) fn shift_imm(ty: u32, v: u32, amount: u32, c: bool) -> (u32, bool) {
    match ty & 3 {
        0 => lsl(v, amount, c),
        1 => lsr(v, if amount == 0 { 32 } else { amount }, c),
        2 => asr(v, if amount == 0 { 32 } else { amount }, c),
        _ => {
            if amount == 0 {
                rrx(v, c)
            } else {
                ror(v, amount, c)
            }
        }
    }
}

/// Shift by the low byte of a register.
pub(crate) fn shift_reg(ty: u32, v: u32, amount: u32, c: bool) -> (u32, bool) {
    match ty & 3 {
        0 => lsl(v, amount, c),
        1 => lsr(v, amount, c),
        2 => asr(v, amount, c),
        _ => ror(v, amount, c),
    }
}

/// The data-processing ALU, shared by both `ARMv4T` execution paths.
pub(crate) fn dp_result(
    opcode: u32,
    a: u32,
    b: u32,
    carry: bool,
    shifter_carry: bool,
    overflow: bool,
) -> (u32, bool, bool) {
    match opcode {
        0x0 | 0x8 => (a & b, shifter_carry, overflow),
        0x1 | 0x9 => (a ^ b, shifter_carry, overflow),
        0x2 | 0xA => {
            let (r, c, v) = add_with_carry(a, !b, true);
            (r, c, v)
        }
        0x3 => add_with_carry(b, !a, true),
        0x4 | 0xB => add_with_carry(a, b, false),
        0x5 => add_with_carry(a, b, carry),
        0x6 => add_with_carry(a, !b, carry),
        0x7 => add_with_carry(b, !a, carry),
        0xC => (a | b, shifter_carry, overflow),
        0xD => (b, shifter_carry, overflow),
        0xE => (a & !b, shifter_carry, overflow),
        _ => (!b, shifter_carry, overflow),
    }
}

impl<L: Level> ArmCore<L> {
    pub(crate) fn exec_arm<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let cond = op >> 28;
        if L::ARCH >= Arch::V5T && cond == 0xF {
            self.exec_unconditional(bus, op);
            return;
        }
        if cond == 0xF || !self.condition(cond) {
            self.record_cost(CostClass::NotExecuted);
            self.advance(bus, Kind::S);
            return;
        }
        match class_of(op) {
            Class::DpReg => self.arm_dp(bus, op, false),
            Class::DpImm => self.arm_dp(bus, op, true),
            Class::Mrs => self.arm_mrs(bus, op),
            Class::MsrReg => {
                let v = self.state.r[(op & 0xF) as usize];
                self.arm_msr(bus, op, v);
            }
            Class::MsrImm => {
                let v = (op & 0xFF).rotate_right(((op >> 8) & 0xF) * 2);
                self.arm_msr(bus, op, v);
            }
            Class::Bx => self.arm_bx(bus, op),
            Class::Mul => self.arm_mul(bus, op),
            Class::MulLong => self.arm_mul_long(bus, op),
            Class::Swp => self.arm_swp(bus, op),
            Class::Half => self.arm_half(bus, op),
            Class::Single => self.arm_single(bus, op),
            Class::Block => self.arm_block(bus, op),
            Class::Branch => self.arm_branch(bus, op),
            Class::Swi => self.swi(bus),
            Class::Undefined => self.exec_undefined_place(bus, op),
        }
    }

    /// An opcode that `ARMv4T` leaves undefined: what the level has there, or the trap.
    fn exec_undefined_place<B: Bus>(&mut self, bus: &mut B, op: u32) {
        if L::COPROCESSORS && (op >> 24) & 0xF == 0xE {
            self.arm_coprocessor(bus, op);
        } else if L::ARCH >= Arch::V5T {
            self.exec_added(bus, op, L::ADDED[place(op) as usize]);
        } else {
            self.undefined(bus);
        }
    }

    /// CDP, MCR and MRC (`coprocessor` header). The coprocessor cycle is shown to the bus as
    /// an internal one on a cycle-timed level.
    pub(crate) fn arm_coprocessor<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let rd = ((op >> 12) & 0xF) as usize;
        let mut call = CoprocessorCall {
            opcode: op,
            sent: [0; 2],
            privileged: self.mode() != Some(Mode::User),
        };
        if call.is_write() {
            // R15 reads one word further on, as in a store.
            let extra = if rd == 15 { 4 } else { 0 };
            call.sent[0] = self.state.r[rd].wrapping_add(extra);
        }
        let Some([value, _]) = bus.coprocessor(call) else {
            self.undefined(bus);
            return;
        };
        self.record_cost(CostClass::Coprocessor);
        self.advance(bus, Kind::S);
        if call.is_write() {
            self.internal(bus, self.state.r[15]);
        } else if call.is_read() {
            self.internal(bus, self.state.r[15]);
            self.internal(bus, self.state.r[15]);
            if rd == 15 {
                let flags = FLAG_N | FLAG_Z | FLAG_C | FLAG_V;
                self.state.cpsr = (self.state.cpsr & !flags) | (value & flags);
            } else {
                self.state.r[rd] = value;
            }
        }
    }

    /// Write a result to a register; a write to R15 refills the pipeline.
    pub(crate) fn write_pc_or_reg<B: Bus>(&mut self, bus: &mut B, rd: usize, value: u32) {
        if rd == 15 {
            self.branch(bus, value);
        } else {
            self.state.r[rd] = value;
        }
    }

    /// Base register write-back. A write-back into R15 flushes the pipeline and lands one word
    /// further on (note 18, unpredictable on hardware).
    pub(crate) fn writeback<B: Bus>(&mut self, bus: &mut B, rn: usize, value: u32) {
        if rn == 15 {
            self.branch(bus, value.wrapping_add(4));
        } else {
            self.state.r[rn] = value;
        }
    }

    /// Write back a block transfer's base. With the S bit and no PC load the transfer runs on
    /// the user bank and the write-back lands there too (note 18).
    fn write_base(&mut self, rn: usize, value: u32, user_bank: bool) {
        if user_bank {
            self.set_user_reg(rn, value);
        } else {
            self.state.r[rn] = value;
        }
    }

    fn arm_dp<B: Bus>(&mut self, bus: &mut B, op: u32, imm: bool) {
        let opcode = (op >> 21) & 0xF;
        let set = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let carry = self.flag(FLAG_C);
        let reg_shift = !imm && op & 0x10 != 0;
        // R15 reads one word further on when the shift amount comes from a register.
        let pc_extra = if reg_shift { 4 } else { 0 };
        let read = |s: &Self, n: usize| {
            if n == 15 {
                s.state.r[15].wrapping_add(pc_extra)
            } else {
                s.state.r[n]
            }
        };
        let (b, shifter_carry) = if imm {
            let rot = ((op >> 8) & 0xF) * 2;
            let v = (op & 0xFF).rotate_right(rot);
            (v, if rot == 0 { carry } else { v >> 31 != 0 })
        } else {
            let v = read(self, (op & 0xF) as usize);
            let ty = (op >> 5) & 3;
            if reg_shift {
                let amount = self.state.r[((op >> 8) & 0xF) as usize] & 0xFF;
                shift_reg(ty, v, amount, carry)
            } else {
                shift_imm(ty, v, (op >> 7) & 0x1F, carry)
            }
        };
        let a = read(self, rn);
        if reg_shift {
            self.record_cost(CostClass::AluRegisterShift);
            self.internal(bus, self.state.r[15]);
        }
        self.advance(bus, Kind::S);

        let (result, c, v) = dp_result(opcode, a, b, carry, shifter_carry, self.flag(FLAG_V));
        let test = (8..=11).contains(&opcode);
        // S with Rd = PC returns from an exception when the mode has an SPSR; otherwise the flags
        // are set as usual (note 16).
        let restore = set && rd == 15 && self.restore_cpsr();
        if set && !restore {
            self.set_nz(result);
            self.set_flag(FLAG_C, c);
            self.set_flag(FLAG_V, v);
        }
        if test {
            return;
        }
        if rd == 15 {
            self.branch(bus, result);
        } else {
            self.state.r[rd] = result;
        }
    }

    fn arm_mrs<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let rd = ((op >> 12) & 0xF) as usize;
        let value = if op & (1 << 22) != 0 {
            self.spsr().unwrap_or(self.state.cpsr)
        } else {
            self.state.cpsr
        };
        self.advance(bus, Kind::S);
        // A write to R15 outside a branch is not refilled and the pipeline then runs on from it:
        // the register ends up one word past the written value (note 18).
        self.state.r[rd] = if rd == 15 {
            value.wrapping_add(4)
        } else {
            value
        };
    }

    fn arm_msr<B: Bus>(&mut self, bus: &mut B, op: u32, value: u32) {
        let mut mask = 0;
        if op & (1 << 19) != 0 {
            mask |= 0xFF00_0000;
        }
        if op & (1 << 18) != 0 {
            mask |= 0x00FF_0000;
        }
        if op & (1 << 17) != 0 {
            mask |= 0x0000_FF00;
        }
        if op & (1 << 16) != 0 {
            mask |= 0x0000_00FF;
        }
        self.advance(bus, Kind::S);
        if op & (1 << 22) != 0 {
            if L::ARCH >= Arch::V6 {
                mask &= psr::SAVED_WRITE_MASK;
            }
            if let Some(old) = self.spsr() {
                self.set_spsr((old & !mask) | (value & mask));
            }
        } else {
            // User mode may change only the flags (note 16). Privileged modes may also write the
            // T bit, which flips the state without flushing the pipeline (note 18).
            let user = matches!(self.mode(), Some(Mode::User));
            let writable = match (L::ARCH >= Arch::V6, user) {
                (false, true) => 0xFF00_0000,
                (false, false) => u32::MAX,
                (true, true) => psr::USER_WRITE_MASK,
                (true, false) => psr::PRIVILEGED_WRITE_MASK,
            };
            let mask = mask & writable;
            let new = (self.state.cpsr & !mask) | (value & mask);
            self.set_cpsr(new);
        }
    }

    fn arm_bx<B: Bus>(&mut self, bus: &mut B, op: u32) {
        if op & 0x0FFF_FF00 != 0x012F_FF00 {
            self.undefined(bus);
            return;
        }
        let target = self.state.r[(op & 0xF) as usize];
        self.advance(bus, Kind::S);
        self.branch_exchange(bus, target);
    }

    fn arm_branch<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let offset = (((op & 0x00FF_FFFF) << 8) as i32 >> 6) as u32;
        let pc = self.state.r[15];
        let link = op & (1 << 24) != 0;
        self.advance(bus, Kind::S);
        if link {
            self.state.r[14] = pc.wrapping_sub(4);
        }
        self.branch(bus, pc.wrapping_add(offset));
    }

    /// A register read by a multiply: R15 reads one word further on, as the instruction's
    /// internal cycles come first (note 18).
    fn mul_reg(&self, n: u32) -> u32 {
        let v = self.state.r[n as usize];
        if n == 15 { v.wrapping_add(4) } else { v }
    }

    fn arm_mul<B: Bus>(&mut self, bus: &mut B, op: u32) {
        self.record_cost(CostClass::Multiply);
        let rd = ((op >> 16) & 0xF) as usize;
        let rn = ((op >> 12) & 0xF) as usize;
        let rs = self.mul_reg((op >> 8) & 0xF);
        let rm = self.mul_reg(op & 0xF);
        let accumulate = op & (1 << 21) != 0;
        let mut result = rm.wrapping_mul(rs);
        if accumulate {
            result = result.wrapping_add(self.mul_reg(rn as u32));
        }
        self.advance(bus, Kind::S);
        for _ in 0..multiply_cycles(rs, true) + u32::from(accumulate) {
            self.internal(bus, self.state.r[15]);
        }
        if op & (1 << 20) != 0 {
            self.set_nz(result);
            if L::ARCH < Arch::V5T {
                self.set_flag(FLAG_C, false);
            }
        }
        self.write_pc_or_reg(bus, rd, result);
    }

    fn arm_mul_long<B: Bus>(&mut self, bus: &mut B, op: u32) {
        self.record_cost(CostClass::LongMultiply);
        let rd_hi = ((op >> 16) & 0xF) as usize;
        let rd_lo = ((op >> 12) & 0xF) as usize;
        let rs = self.mul_reg((op >> 8) & 0xF);
        let rm = self.mul_reg(op & 0xF);
        let signed = op & (1 << 22) != 0;
        let accumulate = op & (1 << 21) != 0;
        let mut product = if signed {
            i64::from(rm as i32).wrapping_mul(i64::from(rs as i32)) as u64
        } else {
            u64::from(rm).wrapping_mul(u64::from(rs))
        };
        if accumulate {
            let acc = (u64::from(self.mul_reg(rd_hi as u32)) << 32)
                | u64::from(self.mul_reg(rd_lo as u32));
            product = product.wrapping_add(acc);
        }
        self.advance(bus, Kind::S);
        for _ in 0..multiply_cycles(rs, signed) + 1 + u32::from(accumulate) {
            self.internal(bus, self.state.r[15]);
        }
        if op & (1 << 20) != 0 {
            self.set_flag(FLAG_N, product >> 63 != 0);
            self.set_flag(FLAG_Z, product == 0);
            if L::ARCH < Arch::V5T {
                self.set_flag(FLAG_C, false);
            }
        }
        if rd_lo != rd_hi {
            self.write_pc_or_reg(bus, rd_lo, product as u32);
        }
        self.write_pc_or_reg(bus, rd_hi, (product >> 32) as u32);
    }

    fn arm_swp<B: Bus>(&mut self, bus: &mut B, op: u32) {
        self.record_cost(CostClass::Store);
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let addr = self.mul_reg(rn as u32);
        let value = self.mul_reg(op & 0xF);
        let byte = op & (1 << 22) != 0;
        self.advance(bus, Kind::S);
        let (size, mask) = if byte {
            (Size::Byte, 0xFF)
        } else {
            (Size::Word, u32::MAX)
        };
        let mut loaded = self.read(bus, Kind::N, addr, size, true);
        if !byte {
            if self.big_endian() {
                loaded = loaded.swap_bytes();
            }
            loaded = loaded.rotate_right(8 * (addr & 3));
        }
        let stored = if !byte && self.big_endian() {
            value.swap_bytes()
        } else {
            value & mask
        };
        self.write(bus, Kind::N, addr, size, stored, true);
        self.internal(bus, self.state.r[15]);
        if self.data_aborted() {
            return;
        }
        self.write_pc_or_reg(bus, rd, loaded);
    }

    fn arm_half<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let load = op & (1 << 20) != 0;
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let immediate = op & (1 << 22) != 0;
        let writeback = !pre || op & (1 << 21) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let base = self.state.r[rn];
        let offset = if immediate {
            ((op >> 4) & 0xF0) | (op & 0xF)
        } else {
            self.state.r[(op & 0xF) as usize]
        };
        let with = if up {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        let addr = if pre { with } else { base };
        let store_value = self.state.r[rd].wrapping_add(if rd == 15 { 4 } else { 0 });
        let signed = op & 0x40 != 0;
        let half = op & 0x20 != 0;
        if load {
            self.record_cost(CostClass::Load);
            self.advance(bus, Kind::S);
            let value = match (signed, half) {
                (false, _) => self.load_single_half(bus, Kind::N, addr, false),
                (true, false) => {
                    i32::from(self.read(bus, Kind::N, addr, Size::Byte, false) as i8) as u32
                }
                (true, true) => self.load_single_half(bus, Kind::N, addr, true),
            };
            self.internal(bus, self.state.r[15]);
            if self.data_aborted() {
                self.abort_base(rn, with, writeback);
                return;
            }
            // When the loaded register is the base, the loaded value wins over the write-back.
            if writeback && rn != rd {
                self.writeback(bus, rn, with);
            }
            self.write_pc_or_reg(bus, rd, value);
        } else {
            self.record_cost(CostClass::Store);
            self.advance(bus, Kind::N);
            self.store_single_half(bus, Kind::N, addr, store_value);
            if self.data_aborted() {
                self.abort_base(rn, with, writeback);
                return;
            }
            if writeback {
                self.writeback(bus, rn, with);
            }
        }
    }

    fn arm_single<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let load = op & (1 << 20) != 0;
        let byte = op & (1 << 22) != 0;
        let up = op & (1 << 23) != 0;
        let pre = op & (1 << 24) != 0;
        let writeback = !pre || op & (1 << 21) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let base = self.state.r[rn];
        let offset = if op & (1 << 25) != 0 {
            let rm = self.state.r[(op & 0xF) as usize];
            shift_imm((op >> 5) & 3, rm, (op >> 7) & 0x1F, self.flag(FLAG_C)).0
        } else {
            op & 0xFFF
        };
        let with = if up {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        let addr = if pre { with } else { base };
        if load {
            self.record_cost(CostClass::Load);
            self.advance(bus, Kind::S);
            let value = if byte {
                self.read(bus, Kind::N, addr, Size::Byte, false)
            } else {
                self.load_single_word(bus, Kind::N, addr)
            };
            self.internal(bus, self.state.r[15]);
            if self.data_aborted() {
                self.abort_base(rn, with, writeback);
                return;
            }
            // When the loaded register is the base, the loaded value wins over the write-back.
            if writeback && rn != rd {
                self.writeback(bus, rn, with);
            }
            if L::ARCH >= Arch::V5T && rd == 15 {
                self.branch_exchange(bus, value);
            } else {
                self.write_pc_or_reg(bus, rd, value);
            }
        } else {
            self.record_cost(CostClass::Store);
            // A stored R15 is the instruction address plus 12 (note 1).
            let value = self.state.r[rd].wrapping_add(if rd == 15 { 4 } else { 0 });
            self.advance(bus, Kind::N);
            if byte {
                self.write(bus, Kind::N, addr, Size::Byte, value & 0xFF, false);
            } else {
                self.store_single_word(bus, Kind::N, addr, value);
            }
            if self.data_aborted() {
                self.abort_base(rn, with, writeback);
                return;
            }
            if writeback {
                self.writeback(bus, rn, with);
            }
        }
    }

    fn arm_block<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let shape = Block {
            pre: op & (1 << 24) != 0,
            up: op & (1 << 23) != 0,
            psr: op & (1 << 22) != 0,
            writeback: op & (1 << 21) != 0,
            load: op & (1 << 20) != 0,
        };
        self.block_transfer(bus, shape, ((op >> 16) & 0xF) as usize, op & 0xFFFF);
    }

    /// LDM/STM and, in Thumb state, PUSH/POP/LDMIA/STMIA (note 8).
    #[allow(
        clippy::too_many_lines,
        reason = "one sequence for each direction, with its abort beside the transfers it undoes"
    )]
    pub(crate) fn block_transfer<B: Bus>(
        &mut self,
        bus: &mut B,
        shape: Block,
        rn: usize,
        list: u32,
    ) {
        let Block {
            pre,
            up,
            psr,
            writeback,
            load,
        } = shape;
        let mut list = list;
        // An empty list transfers R15 alone and moves the base as if all 16 were listed.
        let span = if list == 0 {
            list = 1 << 15;
            16
        } else {
            list.count_ones()
        };
        self.record_block_cost(list.count_ones());
        let base = self.state.r[rn];
        let low = base.wrapping_sub(4 * span);
        let high = base.wrapping_add(4 * span);
        let (mut addr, final_base) = match (up, pre) {
            (true, false) => (base, high),
            (true, true) => (base.wrapping_add(4), high),
            (false, false) => (low.wrapping_add(4), low),
            (false, true) => (low, low),
        };
        let user_bank = psr && !(load && list & (1 << 15) != 0);
        if load {
            self.advance(bus, Kind::S);
            let before = self.abort_snapshot();
            if writeback && rn != 15 {
                self.write_base(rn, final_base, user_bank);
            }
            let mut first = true;
            let mut pc = None;
            for reg in 0..16usize {
                if list & (1 << reg) == 0 {
                    continue;
                }
                let kind = if first { Kind::N } else { Kind::S };
                first = false;
                let value = self.read_word_data(bus, kind, addr);
                addr = addr.wrapping_add(4);
                if self.data_aborted() {
                    // Nothing is loaded from the fault on.
                    continue;
                }
                if reg == 15 {
                    pc = Some(value);
                } else if user_bank {
                    self.set_user_reg(reg, value);
                } else {
                    self.state.r[reg] = value;
                }
            }
            self.internal(bus, self.state.r[15]);
            if self.data_aborted() {
                if let Some(before) = before {
                    self.state = before;
                } else if writeback && rn != 15 {
                    // The base may have been loaded before the fault.
                    self.write_base(rn, final_base, user_bank);
                }
                return;
            }
            if let Some(target) = pc {
                if psr {
                    self.restore_cpsr();
                }
                if L::ARCH >= Arch::V5T && !psr {
                    self.branch_exchange(bus, target);
                } else {
                    self.branch(bus, target);
                }
            } else if writeback && rn == 15 {
                self.branch(bus, final_base);
            }
        } else {
            let pc_value = self.state.r[15].wrapping_add(if self.thumb() { 2 } else { 4 });
            self.advance(bus, Kind::N);
            let before = self.abort_snapshot();
            let mut first = true;
            for reg in 0..16usize {
                if list & (1 << reg) == 0 {
                    continue;
                }
                let kind = if first { Kind::N } else { Kind::S };
                let value = if reg == rn && !first && writeback {
                    // The base was written back after the first transfer (note 8).
                    final_base
                } else if reg == 15 {
                    pc_value
                } else if user_bank {
                    self.user_reg(reg)
                } else {
                    self.state.r[reg]
                };
                self.write_word_data(bus, kind, addr, value);
                addr = addr.wrapping_add(4);
                if first && writeback && rn != 15 {
                    self.write_base(rn, final_base, user_bank);
                }
                first = false;
            }
            if self.data_aborted() {
                if let Some(before) = before {
                    self.state = before;
                }
                return;
            }
            if writeback && rn == 15 {
                self.branch(bus, final_base);
            }
        }
    }
}
