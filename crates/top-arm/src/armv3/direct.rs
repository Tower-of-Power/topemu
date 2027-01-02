// SPDX-License-Identifier: MPL-2.0
//! Whole instructions in one step: the fast path of the `ARMv3` core.
//!
//! # Model and guard
//!
//! The model is [`Arm60::step_bus`]: the phases of [`super::core`] with the
//! handlers of `execute.rs`. It can stop inside an instruction, so each bus
//! cycle goes through a request, a grant, a sample and a result. A synchronous
//! bus answers at once, and nothing looks at the processor before the
//! instruction ends.
//!
//! [`Arm60::run_direct`] makes the same bus cycles in the same order, with the
//! same addresses and values, and leaves the same [`Arm60State`]. It does so
//! from an instruction boundary in a 32-bit mode, with 32-bit program and data
//! straps, no interrupt to take and no prefetch abort in the pipeline. The bus
//! never reports an abort ([`DirectBus`]).
//!
//! The model runs everything else, from before the first cycle: an exception
//! entry, a status register transfer, `SWP`, `SWI`, a coprocessor or undefined
//! instruction, a data operation that restores the status, `LDM` and `STM` of
//! the user bank, and register 15 as a base that is written back.
//!
//! Class: Proved. `direct/tests.rs` compares bus cycles, memory and state with
//! the model after each instruction. Off switch: call [`Arm60::step_bus`].
//!
//! [`Arm60State`]: super::Arm60State

use super::core::{Arm60, C, FLAGS, N, Refill, Transfer, TransferContext, V, Z};
use super::execute::{bit, block_shape, immediate, reg};
use super::{Armv3Class, booth_multiply_cycles, class_of, rotate_unaligned_word};
use crate::arm::{dp_result, shift_imm, shift_reg};
use crate::{Bus, Cycle, Dir, Kind, Lines, Size};

#[cfg(test)]
mod tests;

/// A bus for [`Arm60::run_direct`]. It keeps the default
/// [`Bus::cycle_checked`]: no cycle is ever aborted.
pub trait DirectBus: Bus {
    /// The interrupt lines for the next instruction, or `None` to stop before
    /// it.
    fn lines(&mut self) -> Option<Lines>;
}

impl Arm60 {
    /// Steps instructions and exception entries until the bus says stop. Same
    /// result as [`Self::step_bus`] in a loop (see the module header).
    pub fn run_direct<B: DirectBus>(&mut self, bus: &mut B) {
        let mut ready = self.direct_ready();
        while let Some(lines) = bus.lines() {
            if !ready || self.takes_interrupt(lines) || !self.direct(bus) {
                self.step_bus(bus, lines);
                ready = self.direct_ready();
            }
        }
    }

    /// Runs the next instruction. Returns `false` before the first bus cycle
    /// if the model has to run it.
    #[inline]
    fn direct<B: Bus>(&mut self, bus: &mut B) -> bool {
        let op = self.s.pipe[0];
        // The model writes both again if it takes over.
        self.s.op = op;
        self.s.insn_pc = self.s.r[15].wrapping_sub(8);
        if op >> 28 != 14 && !self.condition() {
            self.advance(bus, Kind::S);
            self.pass(1, 1);
            return true;
        }
        match class_of(op) {
            Armv3Class::DpReg | Armv3Class::DpImm => self.direct_data(bus, op),
            Armv3Class::Single => self.direct_single(bus, op),
            Armv3Class::Block => self.direct_block(bus, op),
            Armv3Class::Branch => {
                self.direct_branch(bus, op);
                true
            }
            Armv3Class::Mul => self.direct_multiply(bus, op),
            _ => false,
        }
    }

    /// The fetch that goes with every instruction. From here on register 15
    /// reads as the address of the instruction plus 12, before it plus 8.
    #[inline]
    fn advance<B: Bus>(&mut self, bus: &mut B, kind: Kind) {
        let word = self.fetch(bus, kind);
        self.s.pipe = [self.s.pipe[1], word];
    }

    #[inline]
    fn fetch<B: Bus>(&mut self, bus: &mut B, kind: Kind) -> u32 {
        let address = self.s.r[15];
        self.s.r[15] = address.wrapping_add(4);
        bus.cycle(
            Cycle {
                kind,
                address,
                size: Size::Word,
                dir: Dir::Read,
                fetch: true,
                lock: false,
            },
            0,
        )
    }

    /// Goes on at `target`: 2 clocks, 2 transfers.
    #[inline]
    fn jump<B: Bus>(&mut self, bus: &mut B, target: u32) {
        let target = target & !3;
        self.s.r[15] = target;
        self.s.refill_pc = target;
        self.s.refill = Refill::Instruction;
        self.s.pipe = [self.fetch(bus, Kind::N), self.fetch(bus, Kind::S)];
    }

    #[inline]
    fn internal_cycle<B: Bus>(&self, bus: &mut B) {
        bus.cycle(
            Cycle {
                kind: Kind::I,
                address: self.s.r[15],
                size: Size::Word,
                dir: Dir::Read,
                fetch: false,
                lock: false,
            },
            0,
        );
    }

    fn direct_branch<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let pc = self.s.insn_pc;
        self.advance(bus, Kind::S);
        if bit(op, 24) {
            self.s.r[14] = pc.wrapping_add(4);
        }
        let offset = ((op << 8) as i32 >> 6) as u32;
        self.jump(bus, pc.wrapping_add(8).wrapping_add(offset));
        self.pass(3, 3);
    }

    fn direct_data<B: Bus>(&mut self, bus: &mut B, op: u32) -> bool {
        let dest = reg(op, 12);
        let set = bit(op, 20);
        if set && dest == 15 {
            return false;
        }
        let carry = self.s.cpsr & C != 0;
        let mut clocks = 1;
        let (left, (right, shifter_carry)) = if bit(op, 25) {
            let value = immediate(op);
            let out = if op & 0xF00 == 0 {
                carry
            } else {
                bit(value, 31)
            };
            let left = self.s.r[reg(op, 16)];
            self.advance(bus, Kind::S);
            (left, (value, out))
        } else if bit(op, 4) {
            let amount = self.s.r[reg(op, 8)] & 0xFF;
            self.internal_cycle(bus);
            self.advance(bus, Kind::S);
            clocks = 2;
            let value = self.s.r[reg(op, 0)];
            (
                self.s.r[reg(op, 16)],
                shift_reg(op >> 5, value, amount, carry),
            )
        } else {
            let (left, value) = (self.s.r[reg(op, 16)], self.s.r[reg(op, 0)]);
            self.advance(bus, Kind::S);
            (left, shift_imm(op >> 5, value, (op >> 7) & 31, carry))
        };
        let opcode = (op >> 21) & 15;
        let (value, carry_out, overflow) = dp_result(
            opcode,
            left,
            right,
            carry,
            shifter_carry,
            self.s.cpsr & V != 0,
        );
        if set {
            self.s.cpsr = (self.s.cpsr & !FLAGS)
                | (value & N)
                | (u32::from(value == 0) * Z)
                | (u32::from(carry_out) * C)
                | (u32::from(overflow) * V);
        }
        let mut transfers = 1;
        if !matches!(opcode, 8..=11) {
            if dest == 15 {
                self.jump(bus, value);
                clocks += 2;
                transfers = 3;
            } else {
                self.s.r[dest] = value;
            }
        }
        self.pass(clocks, transfers);
        true
    }

    fn direct_multiply<B: Bus>(&mut self, bus: &mut B, op: u32) -> bool {
        let dest = reg(op, 16);
        if dest == 15 {
            return false;
        }
        self.advance(bus, Kind::S);
        let multiplier = self.s.r[reg(op, 8)];
        let mut value = if dest == reg(op, 0) {
            0
        } else {
            self.s.r[reg(op, 0)].wrapping_mul(multiplier)
        };
        if bit(op, 21) {
            value = value.wrapping_add(self.s.r[reg(op, 12)]);
        }
        let internal = booth_multiply_cycles(multiplier);
        for _ in 0..internal {
            self.internal_cycle(bus);
        }
        self.s.data.value = value;
        self.s.internal = 0;
        if bit(op, 20) {
            self.set_nz(value);
        }
        self.s.r[dest] = value;
        self.pass(1 + internal, 1);
        true
    }

    fn direct_single<B: Bus>(&mut self, bus: &mut B, op: u32) -> bool {
        let (rn, rd) = (reg(op, 16), reg(op, 12));
        let writeback = !bit(op, 24) || bit(op, 21);
        if rn == 15 && writeback {
            return false;
        }
        let base = self.s.r[rn];
        let offset = if bit(op, 25) {
            let carry = self.s.cpsr & C != 0;
            shift_imm(op >> 5, self.s.r[reg(op, 0)], (op >> 7) & 31, carry).0
        } else {
            op & 0xFFF
        };
        let updated = if bit(op, 23) {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        let address = if bit(op, 24) { updated } else { base };
        let (load, byte) = (bit(op, 20), bit(op, 22));
        let size = if byte { Size::Byte } else { Size::Word };
        self.s.transfer = Transfer::Single;
        if load {
            self.advance(bus, Kind::S);
            let word = bus.cycle(read(Kind::N, address, size), 0);
            let value = if byte {
                word & 0xFF
            } else {
                rotate_unaligned_word(word, address)
            };
            self.keep_transfer(address, updated, value);
            self.s.internal = 0;
            self.internal_cycle(bus);
            if writeback {
                self.s.r[rn] = updated;
            }
            // The loaded value wins over the new base.
            if rd == 15 {
                self.jump(bus, value);
                self.pass(5, 4);
            } else {
                self.s.r[rd] = value;
                self.pass(3, 2);
            }
        } else {
            self.advance(bus, Kind::N);
            let value = self.s.r[rd];
            let data = if byte { value & 0xFF } else { value };
            bus.cycle(write(Kind::N, address, size), data);
            self.keep_transfer(address, updated, value);
            if writeback {
                self.s.r[rn] = updated;
            }
            self.pass(2, 2);
        }
        true
    }

    #[inline]
    fn keep_transfer(&mut self, addr: u32, base: u32, value: u32) {
        self.s.data = TransferContext {
            addr,
            base,
            value,
            list: 0,
            fault: false,
        };
    }

    fn direct_block<B: Bus>(&mut self, bus: &mut B, op: u32) -> bool {
        let rn = reg(op, 16);
        let shape = block_shape(op);
        let mut list = op as u16;
        if shape.psr || rn == 15 || list == 0 {
            return false;
        }
        let base = self.s.r[rn];
        let count = list.count_ones();
        let (first, updated) = if shape.up {
            (base, base.wrapping_add(4 * count))
        } else {
            let low = base.wrapping_sub(4 * count);
            (low, low)
        };
        let mut address = first.wrapping_add(4 * u32::from(shape.pre == shape.up));
        self.advance(bus, if shape.load { Kind::S } else { Kind::N });
        let mut kind = Kind::N;
        let mut target = 0;
        loop {
            let register = list.trailing_zeros() as usize;
            let word = if shape.load {
                bus.cycle(read(kind, address, Size::Word), 0)
            } else {
                let value = self.s.r[register];
                bus.cycle(write(kind, address, Size::Word), value)
            };
            // The first beat writes the base back. A later store of the base
            // gives the new value, and a loaded base wins.
            if shape.writeback && kind == Kind::N {
                self.s.r[rn] = updated;
            }
            if shape.load {
                if register == 15 {
                    target = word;
                } else {
                    self.s.r[register] = word;
                }
            }
            list &= list - 1;
            if list == 0 {
                break;
            }
            address = address.wrapping_add(4);
            kind = Kind::S;
        }
        self.s.transfer = if count == 1 {
            Transfer::BlockFirst
        } else {
            Transfer::BlockRest
        };
        self.keep_transfer(address, updated, target);
        if !shape.load {
            self.pass(1 + count, 1 + count);
            return true;
        }
        self.s.internal = 0;
        self.internal_cycle(bus);
        if bit(op, 15) {
            self.jump(bus, target);
            self.pass(4 + count, 3 + count);
        } else {
            self.pass(2 + count, 1 + count);
        }
        true
    }
}

const fn read(kind: Kind, address: u32, size: Size) -> Cycle {
    Cycle {
        kind,
        address,
        size,
        dir: Dir::Read,
        fetch: false,
        lock: false,
    }
}

const fn write(kind: Kind, address: u32, size: Size) -> Cycle {
    Cycle {
        kind,
        address,
        size,
        dir: Dir::Write,
        fetch: false,
        lock: false,
    }
}
