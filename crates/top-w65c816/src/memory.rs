// SPDX-License-Identifier: MPL-2.0
use crate::{
    CycleKind,
    alu::{Width, X},
    cpu::{ADDRESS_MASK, Cpu, Effect, Stage, Transfer},
    decode::{Mode, Op},
};

impl Cpu {
    pub(crate) fn decode(&mut self) {
        if self.mode == Mode::Imp || self.mode == Mode::Acc {
            self.decode_implied();
            return;
        }
        if self.op == Op::Wdm {
            self.begin(Stage::Operands);
            self.enqueue(Transfer {
                program_dummy: true,
                ..Transfer::new(
                    CycleKind::Internal,
                    self.program_address(),
                    Effect::Program(0),
                )
            });
            return;
        }

        self.begin(Stage::Operands);
        let count = match (self.op, self.mode) {
            (Op::Jsr, Mode::AbsIndX) => 1,
            (_, Mode::Imm) => self.width().bytes(),
            (Op::Jsl, _)
            | (
                _,
                Mode::Abs
                | Mode::AbsX
                | Mode::AbsY
                | Mode::AbsInd
                | Mode::AbsIndLong
                | Mode::AbsIndX
                | Mode::Move
                | Mode::RelLong
                | Mode::Word,
            ) => 2,
            (_, Mode::Long | Mode::LongX) => 3,
            _ => 1,
        };
        self.fetch_bytes(0, count);
    }

    pub(crate) fn operands(&mut self) {
        match self.op {
            Op::Brk
            | Op::Cop
            | Op::Rep
            | Op::Sep
            | Op::Wdm
            | Op::Bcc
            | Op::Bcs
            | Op::Beq
            | Op::Bmi
            | Op::Bne
            | Op::Bpl
            | Op::Bra
            | Op::Brl
            | Op::Bvc
            | Op::Bvs
            | Op::Jml
            | Op::Jmp
            | Op::Jsl
            | Op::Jsr
            | Op::Mvn
            | Op::Mvp
            | Op::Pea
            | Op::Per => self.control_operands(),
            _ if self.mode == Mode::Imm => {
                let width = self.width();
                let value = match width {
                    Width::Byte => u16::from(self.bytes[0]),
                    Width::Word => self.word(0),
                };
                self.regs.read_alu(self.op, width, value, true);
                self.retire();
            }
            _ => self.address_operand(),
        }
    }

    fn address_operand(&mut self) {
        self.begin(Stage::Pointer);
        match self.mode {
            Mode::Abs | Mode::AbsX | Mode::AbsY => {
                let base = self.word(0);
                let index = match self.mode {
                    Mode::AbsX => self.regs.x,
                    Mode::AbsY => self.regs.y,
                    _ => 0,
                };
                if self.mode != Mode::Abs {
                    self.index_penalty(self.regs.dbr, base, index);
                }
                self.data_address(Self::bank(self.regs.dbr, base) + u32::from(index), false);
            }
            Mode::Long | Mode::LongX => {
                let base = Self::bank(self.bytes[2], self.word(0));
                let index = if self.mode == Mode::LongX {
                    self.regs.x
                } else {
                    0
                };
                self.data_address(base + u32::from(index), false);
            }
            Mode::Stack | Mode::StackY => {
                let offset = self.regs.s.wrapping_add(u16::from(self.bytes[0]));
                self.idle();
                if self.mode == Mode::Stack {
                    self.data_address(u32::from(offset), true);
                } else {
                    self.read_pointer(0, offset, offset.wrapping_add(1), false);
                }
            }
            _ => self.direct_operand(),
        }
    }

    fn direct_operand(&mut self) {
        let [dl, dh] = self.regs.d.to_le_bytes();
        let indexed = matches!(self.mode, Mode::DirX | Mode::DirY | Mode::IndX);
        let index = match self.mode {
            Mode::DirY => self.regs.y,
            Mode::DirX | Mode::IndX => self.regs.x,
            _ => 0,
        };
        let long = matches!(self.mode, Mode::LongInd | Mode::LongIndY);
        let page_wrap = self.regs.e && dl == 0 && !long && self.op != Op::Pei;
        let displacement = u16::from(self.bytes[0]).wrapping_add(index);
        let base = if page_wrap {
            u16::from_le_bytes([displacement.to_le_bytes()[0], dh])
        } else {
            self.regs.d.wrapping_add(displacement)
        };
        if dl != 0 {
            self.idle();
        }
        if indexed {
            self.idle();
        }
        if matches!(self.mode, Mode::Dir | Mode::DirX | Mode::DirY) && self.op != Op::Pei {
            self.data_address(u32::from(base), true);
        } else {
            let next = base.wrapping_add(1);
            let high = if page_wrap {
                (base & 0xff00) | (next & 0xff)
            } else {
                next
            };
            self.read_pointer(0, base, high, long);
        }
    }

    pub(crate) fn read_pointer(&mut self, bank: u8, low: u16, high: u16, long: bool) {
        self.enqueue(Transfer::new(
            CycleKind::ValidDataRead,
            Self::bank(bank, low),
            Effect::Read(0),
        ));
        self.enqueue(Transfer::new(
            CycleKind::ValidDataRead,
            Self::bank(bank, high),
            Effect::Read(1),
        ));
        if long {
            self.enqueue(Transfer::new(
                CycleKind::ValidDataRead,
                Self::bank(bank, high.wrapping_add(1)),
                Effect::Read(2),
            ));
        }
    }

    pub(crate) fn pointer(&mut self) {
        let offset = self.word(0);
        match self.op {
            Op::Pei => {
                self.begin(Stage::Retire);
                self.push_bytes(&offset.to_be_bytes(), true);
            }
            Op::Jmp | Op::Jml | Op::Jsr => {
                self.regs.pc = offset;
                if self.mode == Mode::AbsIndLong {
                    self.regs.k = self.bytes[2];
                }
                self.retire();
            }
            _ => {
                self.begin(Stage::Data);
                let (bank, index) = match self.mode {
                    Mode::IndY => {
                        self.index_penalty(self.regs.dbr, offset, self.regs.y);
                        (self.regs.dbr, self.regs.y)
                    }
                    Mode::StackY => {
                        self.idle();
                        (self.regs.dbr, self.regs.y)
                    }
                    Mode::LongInd => (self.bytes[2], 0),
                    Mode::LongIndY => (self.bytes[2], self.regs.y),
                    _ => (self.regs.dbr, 0),
                };
                self.data_address(Self::bank(bank, offset) + u32::from(index), false);
            }
        }
    }

    fn index_penalty(&mut self, bank: u8, base: u16, index: u16) {
        if self.op.store()
            || self.op.modify()
            || !self.regs.flag(X)
            || (base ^ base.wrapping_add(index)) & 0xff00 != 0
        {
            let partial = (base & 0xff00) | (base.wrapping_add(index) & 0xff);
            self.idle_at(Self::bank(bank, partial));
        }
    }

    fn data_address(&mut self, addr: u32, bank_zero: bool) {
        self.addr = addr & ADDRESS_MASK;
        self.high_addr = (addr + 1) & if bank_zero { 0xffff } else { ADDRESS_MASK };
        let width = self.width();
        if self.op.store() {
            let value = match self.op {
                Op::Sta => self.regs.a,
                Op::Stx => self.regs.x,
                Op::Sty => self.regs.y,
                Op::Stz => 0,
                _ => unreachable!("store operation"),
            };
            let [low, high] = value.to_le_bytes();
            self.stage = Stage::Retire;
            self.write(self.addr, low, false);
            if width == Width::Word {
                self.write(self.high_addr, high, false);
            }
        } else {
            self.stage = Stage::Data;
            let lock = self.op.modify();
            self.enqueue(Transfer {
                lock,
                ..Transfer::new(CycleKind::ValidDataRead, self.addr, Effect::Read(0))
            });
            if width == Width::Word {
                self.enqueue(Transfer {
                    lock,
                    ..Transfer::new(CycleKind::ValidDataRead, self.high_addr, Effect::Read(1))
                });
            }
        }
    }

    pub(crate) fn write(&mut self, addr: u32, data: u8, lock: bool) {
        self.enqueue(Transfer {
            data,
            lock,
            ..Transfer::new(CycleKind::ValidDataWrite, addr, Effect::None)
        });
    }

    fn read_value(&self) -> u16 {
        match self.width() {
            Width::Byte => u16::from(self.bytes[0]),
            Width::Word => self.word(0),
        }
    }

    pub(crate) fn data_read(&mut self) {
        if self.op.modify() {
            self.begin(Stage::Modify);
            let (kind, addr, data) = if self.regs.e {
                (CycleKind::DummyWrite, self.addr, self.bytes[0])
            } else {
                (CycleKind::Internal, 0, 0)
            };
            self.enqueue(Transfer {
                data,
                lock: true,
                ..Transfer::new(kind, addr, Effect::None)
            });
        } else {
            let (width, value) = (self.width(), self.read_value());
            self.regs.read_alu(self.op, width, value, false);
            self.retire();
        }
    }

    pub(crate) fn write_modified(&mut self) {
        let width = self.width();
        let mut regs = self.regs;
        let [low, high] = regs.modify(self.op, width, self.read_value()).to_le_bytes();
        self.begin(Stage::RmwFinish);
        if width == Width::Word {
            self.write(self.high_addr, high, true);
        }
        self.write(self.addr, low, true);
    }

    pub(crate) fn finish_modify(&mut self) {
        let (width, value) = (self.width(), self.read_value());
        self.regs.modify(self.op, width, value);
        self.retire();
    }
}
