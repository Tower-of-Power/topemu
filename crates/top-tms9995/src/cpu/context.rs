// SPDX-License-Identifier: MPL-2.0
//! Common vector and workspace transfers for hardware and software entry.

use super::{Boundary, Interrupt, Next, Registers, Tms9995, Writeback};
use crate::X;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Context {
    Interrupt(Interrupt),
    Blwp(u16),
    Xop { number: u16, address: u16 },
}

impl Context {
    pub(super) fn vector(self) -> u16 {
        match self {
            Self::Interrupt(irq) => irq.vector(),
            Self::Blwp(address) => address & !1,
            Self::Xop { number, .. } => 0x40 + number * 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Frame {
    pub(super) context: Context,
    pub(super) saved: Registers,
}

impl Tms9995 {
    pub(super) fn interrupt(&mut self, irq: Interrupt) {
        self.current = Boundary::Interrupt(irq);
        self.prefetched = None;
        self.chip.accept(irq);
        let context = Context::Interrupt(irq);
        if irq == Interrupt::Reset {
            self.read(irq.vector(), Next::NewWorkspace(context));
        } else {
            self.delay(3, Next::Vector(context));
        }
    }

    pub(super) fn switch(&mut self, context: Context, wp: u16, pc: u16) {
        let frame = Frame {
            context,
            saved: self.regs,
        };
        self.regs.wp = wp & !1;
        self.regs.pc = pc & !1;
        if let Context::Xop { address, .. } = context {
            self.write(self.regs.workspace(11), address, Next::Save(frame, 13));
        } else {
            self.save(frame, 13);
        }
    }

    pub(super) fn save(&mut self, frame: Frame, index: u16) {
        let data = match index {
            13 => frame.saved.wp,
            14 => frame.saved.pc,
            15 => frame.saved.st,
            _ => {
                match frame.context {
                    Context::Interrupt(Interrupt::Reset) => {
                        self.regs.st = 0;
                        self.delay(8, Next::Fetch(Writeback::None));
                    }
                    Context::Interrupt(irq) => {
                        self.regs.st = (frame.saved.st & 0xfe00) | irq.mask();
                        self.delay(5, Next::Fetch(Writeback::None));
                    }
                    Context::Xop { .. } => {
                        self.regs.st = (frame.saved.st & 0xfe0f) | X;
                        self.fetch(Writeback::None);
                    }
                    Context::Blwp(_) => self.fetch(Writeback::None),
                }
                return;
            }
        };
        self.write(
            self.regs.workspace(index),
            data,
            Next::Save(frame, index + 1),
        );
    }
}
