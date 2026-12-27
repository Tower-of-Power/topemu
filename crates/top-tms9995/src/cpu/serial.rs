// SPDX-License-Identifier: MPL-2.0
//! Serial transfers retain the next bit position, field and destination
//! across waits. The CRU address on the bus is already divided by two.

use super::{Next, Op, Request, Tms9995, Writeback};
use crate::{EQ, External, MASK, alu};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Field {
    pub(super) bit: u16,
    pub(super) index: u16,
    pub(super) data: u16,
    pub(super) address: u16,
}

impl Tms9995 {
    pub(super) fn serial(&mut self, address: u16, data: u16, base: u16) {
        let ins = self.instruction;
        let mut bit = base >> 1;
        if matches!(ins.op, Op::Sbo | Op::Sbz | Op::Tb) {
            bit = bit.wrapping_add_signed(ins.displacement()) & 0x7fff;
        }
        self.issue_bit(Field {
            bit,
            index: 0,
            data,
            address,
        });
    }

    fn issue_bit(&mut self, field: Field) {
        let output = match self.instruction.op {
            Op::Sbo => Some(true),
            Op::Sbz => Some(false),
            Op::Ldcr => Some(field.data & (1 << field.index) != 0),
            _ => None,
        };
        self.transfer(
            Request::Cru {
                bit: field.bit,
                output,
            },
            Next::Bit(field),
        );
    }

    pub(super) fn bit(&mut self, mut field: Field, input: u16) {
        let ins = self.instruction;
        if !matches!(ins.op, Op::Stcr | Op::Ldcr) {
            if ins.op == Op::Tb {
                alu::set(&mut self.regs.st, EQ, input != 0);
            }
            self.delay(4, Next::Fetch(Writeback::None));
            return;
        }

        if ins.op == Op::Stcr {
            field.data |= input << field.index;
        }
        field.index += 1;
        if field.index < ins.count() {
            field.bit = (field.bit + 1) & 0x7fff;
            self.issue_bit(field);
            return;
        }

        alu::compare(&mut self.regs.st, field.data, 0, ins.width());
        if ins.op == Op::Stcr {
            let clocks = if ins.count() <= 8 { 15 } else { 23 };
            let write = Writeback::One(field.address, ins.width(), field.data);
            self.delay(clocks - ins.count(), Next::Fetch(write));
        } else {
            self.delay(6, Next::Fetch(Writeback::None));
        }
    }

    pub(super) fn external(&mut self) {
        let code = match self.instruction.op {
            Op::Idle => External::Idle,
            Op::Rset => External::Rset,
            Op::Ckon => External::Ckon,
            Op::Ckof => External::Ckof,
            Op::Lrex => External::Lrex,
            _ => unreachable!(),
        };
        self.transfer(Request::External(code), Next::Control);
    }

    pub(super) fn control_complete(&mut self) {
        if self.instruction.op == Op::Rset {
            self.regs.st &= !MASK;
        }
        self.delay(4, Next::Fetch(Writeback::None));
    }
}
