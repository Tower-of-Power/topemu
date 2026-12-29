// SPDX-License-Identifier: MPL-2.0
//! The added instructions run on the core.
//!
//! `exec_arm` comes here for a word that `ARMv4T` leaves undefined, and for the condition
//! field `1111`. A level below `ARMv5T` never does, so its build holds none of this. The additions
//! inside present instructions (loads into R15, flags of a multiply, status writes, the Thumb
//! `BLX` and `BKPT`) are tests of `Level::ARCH` where those instructions are.
//!
//! Words with a wrong reserved field, which the manual calls UNPREDICTABLE, are undefined
//! here, so that the core runs exactly the words [`lookup_arm`] names. No internal cycles are
//! given to the bus: these levels have no bus cycle model (ADR-0072 §2.5).

use super::decode::{Added, lookup_arm};
use super::{bits, mul, psr, sat, simd};
use crate::bus::{Bus, CostClass, Kind};
use crate::coprocessor::CoprocessorCall;
use crate::cpu::{ArmCore, BIT_F, BIT_I, BIT_T, Mode};
use crate::level::{Arch, Level};

/// The register whose number sits at bit `at`.
const fn field(op: u32, at: u32) -> usize {
    ((op >> at) & 0xF) as usize
}

impl<L: Level> ArmCore<L> {
    /// An added instruction whose condition has passed.
    pub(crate) fn exec_added<B: Bus>(&mut self, bus: &mut B, op: u32, added: Added) {
        match added {
            Added::LinkExchange | Added::Jazelle if op & 0x0FFF_FF00 == 0x012F_FF00 => {
                // Without Jazelle, `BXJ` is `BX` (A4.1.11).
                let target = self.state.r[field(op, 0)];
                let next = self.state.r[15].wrapping_sub(4);
                self.advance(bus, Kind::S);
                if added == Added::LinkExchange {
                    self.state.r[14] = next;
                }
                self.branch_exchange(bus, target);
            }
            Added::Clz if op & 0x000F_0F00 == 0x000F_0F00 => {
                let value = bits::clz(self.state.r[field(op, 0)]);
                self.advance(bus, Kind::S);
                self.write_pc_or_reg(bus, field(op, 12), value);
            }
            Added::Breakpoint if op >> 28 == 0xE => self.breakpoint(bus),
            Added::Saturating if op & 0xF00 == 0 => {
                let (rm, rn) = (self.state.r[field(op, 0)], self.state.r[field(op, 16)]);
                let (value, q) = match (op >> 21) & 3 {
                    0 => sat::qadd(rm, rn),
                    1 => sat::qsub(rm, rn),
                    2 => sat::qdadd(rm, rn),
                    _ => sat::qdsub(rm, rn),
                };
                self.advance(bus, Kind::S);
                self.saturated(q);
                self.write_pc_or_reg(bus, field(op, 12), value);
            }
            Added::MulHalf => self.mul_half(bus, op),
            Added::Double if op & (1 << 12) == 0 => self.double(bus, op),
            Added::CoprocessorPair => self.coprocessor_pair(bus, op),
            Added::Exclusive => self.exclusive(bus, op),
            Added::Umaal => {
                self.record_cost(CostClass::LongMultiply);
                let (rd_hi, rd_lo) = (field(op, 16), field(op, 12));
                let (rm, rs) = (self.state.r[field(op, 0)], self.state.r[field(op, 8)]);
                let (lo, hi) = bits::umaal(rm, rs, self.state.r[rd_lo], self.state.r[rd_hi]);
                self.advance(bus, Kind::S);
                self.write_pc_or_reg(bus, rd_lo, lo);
                self.write_pc_or_reg(bus, rd_hi, hi);
            }
            Added::Reverse => self.reverse_op(bus, op),
            Added::SaturateHalves if op & 0x0FB0_0FF0 == 0x06A0_0F30 => {
                let sat_imm = (op >> 16) & 0xF;
                let rm = self.state.r[field(op, 0)];
                let (value, q) = if op & (1 << 22) != 0 {
                    sat::usat16(rm, sat_imm)
                } else {
                    sat::ssat16(rm, sat_imm)
                };
                self.advance(bus, Kind::S);
                self.saturated(q);
                self.write_pc_or_reg(bus, field(op, 12), value);
            }
            Added::Select if op & 0x0FF0_0FF0 == 0x0680_0FB0 => {
                let (rn, rm) = (self.state.r[field(op, 16)], self.state.r[field(op, 0)]);
                let value = bits::sel(psr::ge(self.state.cpsr), rn, rm);
                self.advance(bus, Kind::S);
                self.write_pc_or_reg(bus, field(op, 12), value);
            }
            Added::Extend if op & 0x0000_0300 == 0 => self.extend_op(bus, op),
            Added::Pack => self.pack_op(bus, op),
            Added::Saturate => self.saturate_op(bus, op),
            Added::Parallel => self.parallel_op(bus, op),
            Added::MulDual => self.mul_dual(bus, op),
            Added::MulHigh => self.mul_high(bus, op),
            Added::Differences => {
                let (rd, ra) = (field(op, 16), field(op, 12));
                let (rm, rs) = (self.state.r[field(op, 0)], self.state.r[field(op, 8)]);
                let acc = if ra == 15 { 0 } else { self.state.r[ra] };
                let value = bits::usada8(rm, rs, acc);
                self.advance(bus, Kind::S);
                self.write_pc_or_reg(bus, rd, value);
            }
            // Reserved fields and coprocessor memory (undefined per ADR-0072 §3 C3).
            _ => self.undefined(bus),
        }
    }

    /// The space with condition `1111`, which `ARMv4T` never executes.
    pub(crate) fn exec_unconditional<B: Bus>(&mut self, bus: &mut B, op: u32) {
        match lookup_arm(op, L::ARCH).map(|row| row.added) {
            Some(Added::LinkExchangeImm) => {
                let pc = self.state.r[15];
                // Bit 24 is bit 1 of the target.
                let offset = (((op << 8) as i32) >> 6) as u32 | ((op >> 23) & 2);
                self.advance(bus, Kind::S);
                self.state.r[14] = pc.wrapping_sub(4);
                self.branch_exchange(bus, pc.wrapping_add(offset) | 1);
            }
            // A hint. It never faults, so nothing has to happen.
            Some(Added::Preload) => self.advance(bus, Kind::S),
            Some(Added::Coprocessor) => self.arm_coprocessor(bus, op),
            Some(Added::CoprocessorPair) => self.coprocessor_pair(bus, op),
            // Only CLREX has an unconditional exclusive row, starting at ARMv6K.
            Some(Added::Exclusive) => {
                self.clear_monitor();
                self.advance(bus, Kind::S);
            }
            Some(Added::Endian) => {
                self.advance(bus, Kind::S);
                self.set_flag(psr::E, op & (1 << 9) != 0);
            }
            Some(Added::ProcessorState) => self.processor_state(bus, op),
            Some(Added::ReturnState) => self.return_state(bus, op),
            _ => self.undefined(bus),
        }
    }

    /// `BKPT`: the entry of a prefetch abort (A4.1.7, A2.6.5).
    pub(crate) fn breakpoint<B: Bus>(&mut self, bus: &mut B) {
        let lr = self.state.r[15].wrapping_sub(if self.state.cpsr & BIT_T != 0 { 0 } else { 4 });
        self.enter_at(bus, Mode::Abort, 0x0C, false, lr);
        if L::ARCH >= Arch::V6 {
            self.state.cpsr |= psr::A;
        }
    }

    /// Set the sticky flag if an operation saturated or overflowed.
    fn saturated(&mut self, q: bool) {
        if q {
            self.state.cpsr |= psr::Q;
        }
    }

    /// Byte reversal (`REV`, `REV16`, `REVSH`).
    fn reverse_op<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let rm = self.state.r[field(op, 0)];
        let value = match op & 0x0FFF_0FF0 {
            0x06BF_0F30 => bits::rev(rm),
            0x06BF_0FB0 => bits::rev16(rm),
            0x06FF_0FB0 => bits::revsh(rm),
            _ => {
                self.undefined(bus);
                return;
            }
        };
        self.advance(bus, Kind::S);
        self.write_pc_or_reg(bus, field(op, 12), value);
    }

    /// Halfword packing (`PKHBT`, `PKHTB`).
    fn pack_op<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let (rn, rm) = (self.state.r[field(op, 16)], self.state.r[field(op, 0)]);
        let imm = (op >> 7) & 0x1F;
        let value = if op & (1 << 6) != 0 {
            bits::pkhtb(rn, rm, imm)
        } else {
            bits::pkhbt(rn, rm, imm)
        };
        self.advance(bus, Kind::S);
        self.write_pc_or_reg(bus, field(op, 12), value);
    }

    /// Word saturation (`SSAT`, `USAT`).
    fn saturate_op<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let sat_imm = (op >> 16) & 0x1F;
        let shift_imm = (op >> 7) & 0x1F;
        let asr = op & (1 << 6) != 0;
        let operand = sat::sat_operand(self.state.r[field(op, 0)], asr, shift_imm);
        let (value, q) = if op & (1 << 22) != 0 {
            sat::usat(operand, sat_imm)
        } else {
            sat::ssat(operand, sat_imm)
        };
        self.advance(bus, Kind::S);
        self.saturated(q);
        self.write_pc_or_reg(bus, field(op, 12), value);
    }

    /// Sign and zero extension with optional byte rotation and accumulate.
    fn extend_op<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let Some(kind) = bits::Extend::from_bits(op >> 20) else {
            self.undefined(bus);
            return;
        };
        let rn = field(op, 16);
        let acc = (rn != 15).then_some(self.state.r[rn]);
        let rot = (op >> 10) & 3;
        let value = bits::extend(kind, self.state.r[field(op, 0)], rot, acc);
        self.advance(bus, Kind::S);
        self.write_pc_or_reg(bus, field(op, 12), value);
    }

    /// The 36 parallel additions and subtractions.
    fn parallel_op<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let (Some(prefix), Some(kind)) = (
            simd::Prefix::from_bits(op >> 20),
            simd::Op::from_bits(op >> 5),
        ) else {
            self.undefined(bus);
            return;
        };
        let (value, ge) = simd::parallel(
            prefix,
            kind,
            self.state.r[field(op, 16)],
            self.state.r[field(op, 0)],
        );
        self.advance(bus, Kind::S);
        if let Some(ge) = ge {
            self.state.cpsr = psr::with_ge(self.state.cpsr, ge);
        }
        self.write_pc_or_reg(bus, field(op, 12), value);
    }

    /// Dual 16-bit multiplies (`SMUAD`, `SMLAD`, `SMUSD`, `SMLSD`, `SMLALD`, `SMLSLD`).
    fn mul_dual<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let (rd, ra) = (field(op, 16), field(op, 12));
        let (rm, rs) = (self.state.r[field(op, 0)], self.state.r[field(op, 8)]);
        let long = op & (1 << 22) != 0;
        let subtract = op & (1 << 6) != 0;
        let swap = op & (1 << 5) != 0;
        self.advance(bus, Kind::S);
        if long {
            self.record_cost(CostClass::LongMultiply);
            let (lo, hi) =
                mul::smlald(rm, rs, (self.state.r[ra], self.state.r[rd]), swap, subtract);
            self.write_pc_or_reg(bus, ra, lo);
            self.write_pc_or_reg(bus, rd, hi);
        } else {
            self.record_cost(CostClass::Multiply);
            let acc = if ra == 15 { 0 } else { self.state.r[ra] };
            let (value, q) = mul::smlad(rm, rs, acc, swap, subtract);
            self.saturated(q);
            self.write_pc_or_reg(bus, rd, value);
        }
    }

    /// Most-significant-word multiplies (`SMMUL`, `SMMLA`, `SMMLS`).
    fn mul_high<B: Bus>(&mut self, bus: &mut B, op: u32) {
        self.record_cost(CostClass::Multiply);
        let (rd, ra) = (field(op, 16), field(op, 12));
        let (rm, rs) = (self.state.r[field(op, 0)], self.state.r[field(op, 8)]);
        let subtract = op & (1 << 6) != 0;
        let round = op & (1 << 5) != 0;
        let acc = if !subtract && ra == 15 {
            None
        } else {
            Some(self.state.r[ra])
        };
        let value = bits::smm(rm, rs, acc, subtract, round);
        self.advance(bus, Kind::S);
        self.write_pc_or_reg(bus, rd, value);
    }

    /// `CPS`: change interrupt masks and/or processor mode. Executes as a NOP in User mode.
    fn processor_state<B: Bus>(&mut self, bus: &mut B, op: u32) {
        self.advance(bus, Kind::S);
        if self.mode() != Some(Mode::User) {
            let masks = op & (psr::A | BIT_I | BIT_F);
            match (op >> 18) & 3 {
                2 => self.state.cpsr &= !masks,
                3 => self.state.cpsr |= masks,
                _ => {}
            }
            if op & (1 << 17) != 0 {
                self.switch_mode(op & 0x1F);
            }
        }
    }

    /// `SRS` and `RFE`: save or restore return state (`LR` and `SPSR`) using a stack address.
    fn return_state<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let writeback = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let span = 8_u32;
        let pair_addrs = |base: u32| match (up, pre) {
            (true, false) => (base, base.wrapping_add(span)),
            (true, true) => (base.wrapping_add(4), base.wrapping_add(span)),
            (false, false) => (base.wrapping_sub(4), base.wrapping_sub(span)),
            (false, true) => (base.wrapping_sub(span), base.wrapping_sub(span)),
        };
        if load {
            // RFE
            let rn = field(op, 16);
            let base = self.state.r[rn];
            self.advance(bus, Kind::S);
            if self.mode() == Some(Mode::User) {
                return;
            }
            let (addr, final_base) = pair_addrs(base);
            self.record_block_cost(2);
            let pc = self.read_word_data(bus, Kind::N, addr);
            let new_cpsr = self.read_word_data(bus, Kind::S, addr.wrapping_add(4));
            if self.data_aborted() {
                return;
            }
            if writeback {
                self.state.r[rn] = final_base;
            }
            self.set_cpsr(new_cpsr);
            self.branch(bus, pc);
        } else {
            // SRS
            self.advance(bus, Kind::N);
            if self.mode() == Some(Mode::User) {
                return;
            }
            if let (Some(target_mode), Some(spsr)) = (Mode::from_bits(op & 0x1F), self.spsr()) {
                self.record_block_cost(2);
                let base = self.reg_in(target_mode, 13);
                let (addr, final_base) = pair_addrs(base);
                let lr = self.state.r[14];
                self.write_word_data(bus, Kind::N, addr, lr);
                self.write_word_data(bus, Kind::S, addr.wrapping_add(4), spsr);
                if writeback && !self.data_aborted() {
                    self.set_reg_in(target_mode, 13, final_base);
                }
            }
        }
    }

    /// The signed multiplies on halfwords. Bit 5 is `x` and bit 6 is `y`.
    fn mul_half<B: Bus>(&mut self, bus: &mut B, op: u32) {
        self.record_cost(CostClass::Multiply);
        let (rd, rn) = (field(op, 16), field(op, 12));
        let (rm, rs) = (self.state.r[field(op, 0)], self.state.r[field(op, 8)]);
        let acc = self.state.r[rn];
        let (x, y) = (op & (1 << 5) != 0, op & (1 << 6) != 0);
        self.advance(bus, Kind::S);
        let (value, q) = match ((op >> 21) & 3, x) {
            (0, _) => mul::smla_xy(rm, x, rs, y, acc),
            (1, false) => mul::smlaw_y(rm, rs, y, acc),
            (1, true) => (mul::smulw_y(rm, rs, y), false),
            (2, _) => {
                self.record_cost(CostClass::LongMultiply);
                let (lo, hi) = mul::smlal_xy(rm, x, rs, y, (acc, self.state.r[rd]));
                self.write_pc_or_reg(bus, rn, lo);
                (hi, false)
            }
            _ => (mul::smul_xy(rm, x, rs, y), false),
        };
        self.saturated(q);
        self.write_pc_or_reg(bus, rd, value);
    }

    /// `LDRD` and `STRD`: two words, the lower register at the lower address, with the
    /// addressing mode of the halfword transfers. The base keeps a loaded value over its
    /// write-back, which the manual leaves open.
    fn double<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let (rn, rd) = (field(op, 16), field(op, 12));
        let (pre, up) = (op & (1 << 24) != 0, op & (1 << 23) != 0);
        let writeback = !pre || op & (1 << 21) != 0;
        let base = self.state.r[rn];
        let offset = if op & (1 << 22) != 0 {
            ((op >> 4) & 0xF0) | (op & 0xF)
        } else {
            self.state.r[field(op, 0)]
        };
        let moved = if up {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        let addr = if pre { moved } else { base };
        let next = addr.wrapping_add(4);
        if op & (1 << 5) == 0 {
            self.record_cost(CostClass::Load);
            self.advance(bus, Kind::S);
            let low = self.read_word_data(bus, Kind::N, addr);
            let high = self.read_word_data(bus, Kind::S, next);
            if self.data_aborted() {
                self.abort_base(rn, moved, writeback);
                return;
            }
            if writeback {
                self.writeback(bus, rn, moved);
            }
            self.state.r[rd] = low;
            self.write_pc_or_reg(bus, rd + 1, high);
        } else {
            self.record_cost(CostClass::Store);
            let (low, high) = (self.state.r[rd], self.state.r[rd + 1]);
            self.advance(bus, Kind::N);
            self.write_word_data(bus, Kind::N, addr, low);
            self.write_word_data(bus, Kind::S, next, high);
            if self.data_aborted() {
                self.abort_base(rn, moved, writeback);
                return;
            }
            if writeback {
                self.writeback(bus, rn, moved);
            }
        }
    }

    /// `MCRR` and `MRRC`: two registers to or from a coprocessor.
    fn coprocessor_pair<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let (rd, rn) = (field(op, 12), field(op, 16));
        let mut call = CoprocessorCall {
            opcode: op,
            sent: [0; 2],
            privileged: self.mode() != Some(Mode::User),
        };
        if call.is_write() {
            call.sent = [self.state.r[rd], self.state.r[rn]];
        }
        let Some([low, high]) = bus.coprocessor(call) else {
            self.undefined(bus);
            return;
        };
        self.record_cost(CostClass::Coprocessor);
        self.advance(bus, Kind::S);
        if call.is_read() {
            self.write_pc_or_reg(bus, rd, low);
            self.write_pc_or_reg(bus, rn, high);
        }
    }
}

#[cfg(test)]
mod tests;
