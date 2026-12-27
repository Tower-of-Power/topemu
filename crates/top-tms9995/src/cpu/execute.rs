// SPDX-License-Identifier: MPL-2.0
//! Operand acquisition and execution. Only the residual internal clocks
//! from TI tables 9 and 10 appear as delays. Transfers charge themselves.

use super::{Context, Instruction, Interrupt, Next, Op, Peripherals, Tms9995, Width};
use crate::{MASK, alu};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Operand {
    Source,
    Destination(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Writeback {
    None,
    One(u16, Width, u16),
    Pair(u16, u16, u16),
}

impl Tms9995 {
    fn register(&self) -> u16 {
        self.regs.workspace(self.instruction.word & 15)
    }

    pub(super) fn execute(&mut self, word: u16) {
        self.instruction = Instruction::new(word);
        let op = self.instruction.op;
        match op {
            Op::Mid => self.interrupt(Interrupt::Mid),
            Op::Lst | Op::Lwp => self.read(self.register(), Next::Register),
            Op::Stst | Op::Stwp => {
                let value = if op == Op::Stst {
                    self.regs.st
                } else {
                    self.regs.wp
                };
                self.delay(
                    1,
                    Next::Fetch(Writeback::One(self.register(), Width::Word, value)),
                );
            }
            Op::Li | Op::Ai | Op::Andi | Op::Ori | Op::Ci | Op::Lwpi | Op::Limi => {
                self.extension(Next::Immediate);
            }
            Op::Rtwp => self.read(self.regs.workspace(15), Next::RestoreStatus),
            Op::Idle | Op::Ckon | Op::Ckof | Op::Lrex | Op::Rset => self.external(),
            Op::Sra | Op::Srl | Op::Sla | Op::Src => {
                let count = (word >> 4) & 15;
                if count == 0 {
                    self.read(self.regs.wp, Next::ShiftCount);
                } else {
                    self.read(self.register(), Next::Shift(count));
                }
            }
            Op::Jump => {
                if alu::jump(word, self.regs.st) {
                    self.regs.pc = self
                        .regs
                        .pc
                        .wrapping_add_signed(self.instruction.displacement() * 2);
                }
                self.delay(2, Next::Fetch(Writeback::None));
            }
            Op::Sbo | Op::Sbz | Op::Tb => self.read(self.regs.workspace(12), Next::Base(0, 0)),
            _ => self.resolve(Operand::Source, word),
        }
    }

    pub(super) fn load_register(&mut self, value: u16) {
        if self.instruction.op == Op::Lst {
            self.regs.st = value;
            self.delay(3, Next::Fetch(Writeback::None));
        } else {
            self.regs.wp = value & !1;
            self.delay(2, Next::Fetch(Writeback::None));
        }
    }

    pub(super) fn immediate(&mut self, value: u16) {
        match self.instruction.op {
            Op::Lwpi => {
                self.regs.wp = value & !1;
                self.delay(2, Next::Fetch(Writeback::None));
            }
            Op::Limi => {
                self.regs.st = (self.regs.st & !MASK) | (value & MASK);
                self.delay(3, Next::Fetch(Writeback::None));
            }
            Op::Li => self.destination(value, self.register(), 0),
            _ => self.read(self.register(), Next::Destination(value, self.register())),
        }
    }

    fn resolve(&mut self, operand: Operand, spec: u16) {
        let reg = spec & 15;
        let address = self.regs.workspace(reg);
        match (spec >> 4) & 3 {
            0 => self.address(operand, address),
            1 => self.read(address, Next::Indirect(operand)),
            2 => self.extension(Next::Offset(operand, reg)),
            _ => self.read(address, Next::Pointer(operand, address)),
        }
    }

    pub(super) fn offset(&mut self, operand: Operand, reg: u16, offset: u16) {
        if reg == 0 {
            self.address(operand, offset);
        } else {
            self.read(self.regs.workspace(reg), Next::Index(operand, offset));
        }
    }

    pub(super) fn address(&mut self, operand: Operand, address: u16) {
        let ins = self.instruction;
        let width = ins.width();
        if let Operand::Destination(src) = operand {
            if matches!(ins.op, Op::Mov | Op::Movb) {
                self.destination(src, address, 0);
            } else {
                self.access(address, width, None, Next::Destination(src, address));
            }
            return;
        }
        match ins.op {
            Op::B | Op::Bl => {
                let link = self.regs.pc;
                self.regs.pc = address & !1;
                if ins.op == Op::Bl {
                    self.delay(
                        3,
                        Next::Fetch(Writeback::One(self.regs.workspace(11), Width::Word, link)),
                    );
                } else {
                    self.delay(2, Next::Fetch(Writeback::None));
                }
            }
            Op::Blwp => self.delay(5, Next::Vector(Context::Blwp(address))),
            Op::Xop => self.delay(
                8,
                Next::Vector(Context::Xop {
                    number: ins.field(),
                    address,
                }),
            ),
            Op::X => self.read(address, Next::Execute),
            Op::Clr | Op::Seto => {
                let value = if ins.op == Op::Clr { 0 } else { u16::MAX };
                self.delay(1, Next::Fetch(Writeback::One(address, width, value)));
            }
            Op::Swpb | Op::Inv | Op::Neg | Op::Abs | Op::Inc | Op::Inct | Op::Dec | Op::Dect => {
                self.read(address, Next::Unary(address));
            }
            Op::Stcr => self.access(address, width, None, Next::Unary(address)),
            _ => self.access(address, width, None, Next::Source),
        }
    }

    pub(super) fn source(&mut self, value: u16) {
        let ins = self.instruction;
        if ins.op == Op::Ldcr {
            self.read(self.regs.workspace(12), Next::Base(0, value));
        } else if ins.word >= 0x4000 {
            self.resolve(Operand::Destination(value), ins.word >> 6);
        } else {
            let reg = if matches!(ins.op, Op::Mpys | Op::Divs) {
                0
            } else {
                ins.field()
            };
            let address = self.regs.workspace(reg);
            self.read(address, Next::Destination(value, address));
        }
    }

    pub(super) fn destination(&mut self, src: u16, address: u16, dst: u16) {
        let op = self.instruction.op;
        let width = self.instruction.width();
        match op {
            Op::Mpy | Op::Mpys => {
                let (high, low) = alu::multiply(&mut self.regs.st, op, src, dst);
                let mut clocks = if op == Op::Mpys { 20 } else { 18 };
                if op == Op::Mpy
                    && self.config.through_revision_b
                    && !Peripherals::internal(self.regs.pc)
                {
                    // TI table 9 gives two additional byte times subject to waits
                    // but no address. Account for the fixed component only.
                    clocks += 1 + 2 * u16::from(self.auto_wait);
                }
                self.delay(clocks, Next::Fetch(Writeback::Pair(address, high, low)));
            }
            Op::Div | Op::Divs => {
                self.read(address.wrapping_add(2), Next::LowWord(src, address, dst));
            }
            _ => {
                if let Some(result) = alu::binary(&mut self.regs.st, op, width, src, dst) {
                    self.fetch(Writeback::One(address, width, result));
                } else {
                    self.delay(1, Next::Fetch(Writeback::None));
                }
            }
        }
    }

    pub(super) fn divide(&mut self, src: u16, address: u16, high: u16, low: u16) {
        let op = self.instruction.op;
        if let Some((quotient, remainder)) = alu::divide(&mut self.regs.st, op, src, high, low) {
            let write = Writeback::Pair(address, quotient, remainder);
            self.delay(if op == Op::Divs { 27 } else { 22 }, Next::Fetch(write));
        } else {
            self.delay(
                if op == Op::Divs { 6 } else { 2 },
                Next::Fetch(Writeback::None),
            );
        }
    }

    pub(super) fn unary(&mut self, address: u16, value: u16) {
        let op = self.instruction.op;
        if op == Op::Stcr {
            self.read(self.regs.workspace(12), Next::Base(address, 0));
            return;
        }
        let result = alu::unary(&mut self.regs.st, op, value);
        let write = Writeback::One(address, Width::Word, result);
        if op == Op::Swpb {
            self.delay(10, Next::Fetch(write));
        } else {
            self.fetch(write);
        }
    }

    pub(super) fn shift_count(&mut self, value: u16) {
        let count = match value & 15 {
            0 => 16,
            n => n,
        };
        self.read(self.register(), Next::Shift(count));
    }

    pub(super) fn shift(&mut self, count: u16, value: u16) {
        let ins = self.instruction;
        let result = alu::shift(&mut self.regs.st, ins.op, value, count);
        let clocks = 2 + count + u16::from(ins.word & 0xf0 == 0);
        self.delay(
            clocks,
            Next::Fetch(Writeback::One(self.register(), Width::Word, result)),
        );
    }
}
