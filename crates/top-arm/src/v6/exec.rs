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
use super::{bits, mul, psr, sat};
use crate::bus::{Bus, Kind, Size};
use crate::coprocessor::CoprocessorCall;
use crate::cpu::{ArmCore, BIT_T, Mode};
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
            // What is left is a reserved field, or an `ARMv6` instruction: step 5 of ADR-0072
            // brings those.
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

    /// The signed multiplies on halfwords. Bit 5 is `x` and bit 6 is `y`.
    fn mul_half<B: Bus>(&mut self, bus: &mut B, op: u32) {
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
            self.advance(bus, Kind::S);
            let low = self.read(bus, Kind::N, addr, Size::Word, false);
            let high = self.read(bus, Kind::S, next, Size::Word, false);
            if writeback {
                self.writeback(bus, rn, moved);
            }
            self.state.r[rd] = low;
            self.write_pc_or_reg(bus, rd + 1, high);
        } else {
            let (low, high) = (self.state.r[rd], self.state.r[rd + 1]);
            self.advance(bus, Kind::N);
            self.write(bus, Kind::N, addr, Size::Word, low, false);
            self.write(bus, Kind::S, next, Size::Word, high, false);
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
        self.advance(bus, Kind::S);
        if call.is_read() {
            self.write_pc_or_reg(bus, rd, low);
            self.write_pc_or_reg(bus, rn, high);
        }
    }
}

#[cfg(test)]
mod tests;
