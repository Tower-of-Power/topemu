// SPDX-License-Identifier: MPL-2.0
use crate::{
    CycleKind, Dormant,
    alu::{C, D, I, M, N, V, Width, X, Z},
    cpu::{Cpu, Effect, Interrupt, Stage, Transfer},
    decode::{Mode, Op},
};

impl Cpu {
    pub(crate) fn decode_implied(&mut self) {
        use Op::{
            Pha, Phb, Phd, Phk, Php, Phx, Phy, Pla, Plb, Pld, Plp, Plx, Ply, Rti, Rtl, Rts, Stp,
            Wai, Xba,
        };
        match self.op {
            Pha | Phb | Phd | Phk | Php | Phx | Phy => self.push_register(),
            Pla | Plb | Pld | Plp | Plx | Ply | Rti | Rtl | Rts => self.pull_register(),
            Wai | Stp => {
                self.begin(Stage::Dormant);
                self.idle_at(self.program_address());
                self.idle();
            }
            Xba => {
                self.begin(Stage::Status);
                self.idle_at(self.program_address());
                self.idle();
            }
            _ => {
                self.begin(Stage::Implied);
                self.idle_at(self.program_address());
            }
        }
    }

    pub(crate) fn implied(&mut self) {
        use Op::{
            Clc, Cld, Cli, Clv, Dex, Dey, Inx, Iny, Nop, Sec, Sed, Sei, Tax, Tay, Tcd, Tcs, Tdc,
            Tsc, Tsx, Txa, Txs, Txy, Tya, Tyx, Xce,
        };
        let m = self.regs.width(M);
        let x = self.regs.width(X);
        match self.op {
            Clc => self.regs.set_flag(C, false),
            Cld => self.regs.set_flag(D, false),
            Cli => self.regs.set_flag(I, false),
            Clv => self.regs.set_flag(V, false),
            Sec => self.regs.set_flag(C, true),
            Sed => self.regs.set_flag(D, true),
            Sei => self.regs.set_flag(I, true),
            Txa => self.regs.load_a(self.regs.x, m),
            Tya => self.regs.load_a(self.regs.y, m),
            Tax | Tyx | Tsx | Dex | Inx => {
                let value = match self.op {
                    Tax => self.regs.a,
                    Tyx => self.regs.y,
                    Tsx => self.regs.s,
                    Dex => self.regs.x.wrapping_sub(1),
                    _ => self.regs.x.wrapping_add(1),
                };
                self.regs.x = x.narrow(value);
                self.regs.nz(value, x);
            }
            Tay | Txy | Dey | Iny => {
                let value = match self.op {
                    Tay => self.regs.a,
                    Txy => self.regs.x,
                    Dey => self.regs.y.wrapping_sub(1),
                    _ => self.regs.y.wrapping_add(1),
                };
                self.regs.y = x.narrow(value);
                self.regs.nz(value, x);
            }
            Tcd => {
                self.regs.d = self.regs.a;
                self.regs.nz(self.regs.d, Width::Word);
            }
            Tdc => self.regs.load_a(self.regs.d, Width::Word),
            Tsc => self.regs.load_a(self.regs.s, Width::Word),
            Tcs => self.regs.s = self.regs.a,
            Txs => self.regs.s = self.regs.x,
            Xce => {
                let old_e = self.regs.e;
                self.regs.e = self.regs.flag(C);
                self.regs.set_flag(C, old_e);
            }
            Nop => {}
            _ if self.mode == Mode::Acc => {
                let result = self.regs.modify(self.op, m, m.narrow(self.regs.a));
                self.regs.a = (self.regs.a & !m.mask()) | result;
            }
            _ => unreachable!("implied operation"),
        }
        self.retire();
    }

    pub(crate) fn status(&mut self) {
        match self.op {
            Op::Rep => self.regs.p &= !self.bytes[0],
            Op::Sep => self.regs.p |= self.bytes[0],
            Op::Xba => {
                self.regs.a = self.regs.a.swap_bytes();
                self.regs.nz(self.regs.a, Width::Byte);
            }
            _ => unreachable!("status operation"),
        }
        self.retire();
    }

    pub(crate) fn control_operands(&mut self) {
        use Op::{
            Bcc, Bcs, Beq, Bmi, Bne, Bpl, Bra, Brk, Brl, Bvc, Bvs, Cop, Jml, Jmp, Jsl, Jsr, Mvn,
            Mvp, Pea, Per, Rep, Sep, Wdm,
        };
        match self.op {
            Brk => self.start_interrupt(Interrupt::Brk),
            Cop => self.start_interrupt(Interrupt::Cop),
            Wdm => self.retire(),
            Rep | Sep => {
                self.begin(Stage::Status);
                self.idle();
            }
            Bcc | Bcs | Beq | Bmi | Bne | Bpl | Bra | Brl | Bvc | Bvs => self.branch(),
            Jmp | Jml | Jsr | Jsl => self.jump(),
            Mvp | Mvn => {
                self.regs.dbr = self.bytes[0];
                let addr = Self::bank(self.bytes[1], self.regs.x);
                self.addr = Self::bank(self.regs.dbr, self.regs.y);
                self.begin(Stage::MoveWrite);
                self.enqueue(Transfer::new(
                    CycleKind::ValidDataRead,
                    addr,
                    Effect::Read(0),
                ));
            }
            Pea | Per => {
                let operand = self.word(0);
                self.begin(Stage::Retire);
                let value = if self.op == Per {
                    self.idle();
                    self.regs.pc.wrapping_add(operand)
                } else {
                    operand
                };
                self.push_bytes(&value.to_be_bytes(), true);
            }
            _ => unreachable!("control operand"),
        }
    }

    fn branch(&mut self) {
        use Op::{Bcc, Bcs, Beq, Bmi, Bne, Bpl, Brl, Bvc, Bvs};
        let taken = match self.op {
            Bcc => !self.regs.flag(C),
            Bcs => self.regs.flag(C),
            Beq => self.regs.flag(Z),
            Bne => !self.regs.flag(Z),
            Bmi => self.regs.flag(N),
            Bpl => !self.regs.flag(N),
            Bvc => !self.regs.flag(V),
            Bvs => self.regs.flag(V),
            _ => true,
        };
        if !taken {
            self.retire();
            return;
        }

        let pc = self.regs.pc;
        let long = self.op == Brl;
        self.target = if long {
            pc.wrapping_add(self.word(0))
        } else {
            pc.wrapping_add_signed(i16::from(i8::from_ne_bytes([self.bytes[0]])))
        };
        self.begin(Stage::Target);
        self.idle();
        if self.regs.e && !long && (pc ^ self.target) & 0xff00 != 0 {
            self.idle();
        }
    }

    fn jump(&mut self) {
        match (self.op, self.mode) {
            (Op::Jsr, Mode::Abs) => {
                self.target = self.word(0);
                self.begin(Stage::Target);
                self.idle();
                self.push_bytes(&self.regs.pc.wrapping_sub(1).to_be_bytes(), false);
            }
            (Op::Jsl, _) => {
                self.begin(Stage::JslBank);
                self.push_bytes(&[self.regs.k], true);
                self.idle();
            }
            (Op::Jsr, Mode::AbsIndX) => {
                self.begin(Stage::JsrHigh);
                self.push_bytes(&self.regs.pc.to_be_bytes(), true);
                self.fetch_bytes(1, 1);
            }
            (_, Mode::Abs | Mode::Long) => {
                self.regs.pc = self.word(0);
                if self.mode == Mode::Long {
                    self.regs.k = self.bytes[2];
                }
                self.retire();
            }
            (_, Mode::AbsIndX) => self.indexed_jump(),
            (_, Mode::AbsInd | Mode::AbsIndLong) => {
                let base = self.word(0);
                self.begin(Stage::Pointer);
                self.read_pointer(0, base, base.wrapping_add(1), self.mode == Mode::AbsIndLong);
            }
            _ => unreachable!("jump addressing mode"),
        }
    }

    fn indexed_jump(&mut self) {
        let base = self.word(0).wrapping_add(self.regs.x);
        self.begin(Stage::Pointer);
        self.idle();
        self.read_pointer(self.regs.k, base, base.wrapping_add(1), false);
    }

    pub(crate) fn set_target(&mut self) {
        self.regs.pc = self.target;
        if self.op == Op::Jsl {
            self.regs.k = self.bytes[2];
        }
        self.retire();
    }

    pub(crate) fn jsl_bank(&mut self) {
        self.begin(Stage::JslPush);
        self.fetch_bytes(2, 1);
    }

    pub(crate) fn jsl_push(&mut self) {
        self.target = self.word(0);
        self.begin(Stage::Target);
        self.push_bytes(&self.regs.pc.wrapping_sub(1).to_be_bytes(), true);
    }

    pub(crate) fn jsr_high(&mut self) {
        self.indexed_jump();
    }

    fn stack_step(&self, s: u16, delta: i16, full: bool) -> u16 {
        let next = s.wrapping_add_signed(delta);
        if self.regs.e && !full {
            0x100 | (next & 0xff)
        } else {
            next
        }
    }

    pub(crate) fn push_bytes(&mut self, bytes: &[u8], full: bool) {
        let mut s = self.regs.s;
        for &data in bytes {
            let next = self.stack_step(s, -1, full);
            self.enqueue(Transfer {
                data,
                ..Transfer::new(
                    CycleKind::ValidDataWrite,
                    u32::from(s),
                    Effect::Stack { next, read: None },
                )
            });
            s = next;
        }
    }

    fn push_register(&mut self) {
        use Op::{Pha, Phb, Phd, Phk, Php, Phx, Phy};
        let mut width = Width::Byte;
        let value = match self.op {
            Phb => u16::from(self.regs.dbr),
            Phd => {
                width = Width::Word;
                self.regs.d
            }
            Phk => u16::from(self.regs.k),
            Php => u16::from(self.regs.p),
            Pha => {
                width = self.regs.width(M);
                self.regs.a
            }
            Phx | Phy => {
                width = self.regs.width(X);
                if self.op == Phx {
                    self.regs.x
                } else {
                    self.regs.y
                }
            }
            _ => unreachable!("push operation"),
        };
        self.begin(Stage::Retire);
        self.idle_at(self.program_address());
        let bytes = value.to_be_bytes();
        self.push_bytes(&bytes[2 - width.bytes()..], self.op == Phd);
    }

    fn pull_register(&mut self) {
        use Op::{Pla, Plb, Pld, Plx, Ply, Rti, Rtl, Rts};
        let count = match self.op {
            Pla => self.regs.width(M).bytes(),
            Plx | Ply => self.regs.width(X).bytes(),
            Pld | Rts => 2,
            Rtl => 3,
            Rti => {
                if self.regs.e {
                    3
                } else {
                    4
                }
            }
            _ => 1,
        };
        let full = matches!(self.op, Plb | Pld | Rtl);
        self.begin(Stage::Pull);
        self.idle_at(self.program_address());
        self.idle();
        let mut s = self.regs.s;
        for slot in 0..count {
            s = self.stack_step(s, 1, full);
            let effect = if self.op == Rti && slot == 0 {
                Effect::StatusPull(s)
            } else {
                Effect::Stack {
                    next: s,
                    read: Some(slot),
                }
            };
            self.enqueue(Transfer::new(
                CycleKind::ValidDataRead,
                u32::from(s),
                effect,
            ));
        }
    }

    pub(crate) fn pulled(&mut self) {
        use Op::{Pla, Plb, Pld, Plp, Plx, Ply, Rti, Rtl, Rts};
        let value = self.word(0);
        match self.op {
            Pla => self.regs.load_a(value, self.regs.width(M)),
            Plp => self.regs.p = self.bytes[0],
            Plx | Ply => {
                let width = self.regs.width(X);
                if self.op == Plx {
                    self.regs.x = width.narrow(value);
                } else {
                    self.regs.y = width.narrow(value);
                }
                self.regs.nz(value, width);
            }
            Plb => {
                self.regs.dbr = self.bytes[0];
                self.regs.nz(value, Width::Byte);
            }
            Pld => {
                self.regs.d = value;
                self.regs.nz(value, Width::Word);
            }
            Rti => {
                self.regs.pc = self.word(1);
                if !self.regs.e {
                    self.regs.k = self.bytes[3];
                }
            }
            Rtl => {
                self.regs.pc = value.wrapping_add(1);
                self.regs.k = self.bytes[2];
            }
            Rts => {
                self.target = value.wrapping_add(1);
                self.begin(Stage::Target);
                self.idle();
                return;
            }
            _ => unreachable!("pull operation"),
        }
        self.retire();
    }

    pub(crate) fn move_write(&mut self) {
        self.begin(Stage::MoveFinish);
        self.write(self.addr, self.bytes[0], false);
        self.idle();
        self.idle();
    }

    pub(crate) fn move_finish(&mut self) {
        let width = self.regs.width(X);
        let step = if self.op == Op::Mvn { 1 } else { -1 };
        self.regs.x = width.narrow(self.regs.x.wrapping_add_signed(step));
        self.regs.y = width.narrow(self.regs.y.wrapping_add_signed(step));
        self.regs.a = self.regs.a.wrapping_sub(1);
        if self.regs.a != 0xffff {
            self.regs.pc = self.regs.pc.wrapping_sub(3);
        }
        self.retire();
    }

    pub(crate) fn enter_dormant(&mut self) {
        self.dormant = if self.op == Op::Wai {
            Dormant::WaitingForInterrupt
        } else {
            Dormant::Stopped
        };
        self.retire();
    }

    pub(crate) fn start_interrupt(&mut self, source: Interrupt) {
        let software = matches!(source, Interrupt::Brk | Interrupt::Cop);
        self.interrupt = Some(source);
        self.begin(Stage::Frame);
        if source == Interrupt::Reset {
            self.regs.e = true;
            self.regs.p = (self.regs.p | I) & !D;
            self.regs.k = 0;
            self.regs.dbr = 0;
            self.regs.d = 0;
            self.regs.normalize();
        }
        if !software {
            self.enqueue(Self::dummy_program(self.program_address()));
            self.idle();
        }
        if source == Interrupt::Reset {
            let mut s = self.regs.s;
            for _ in 0..3 {
                let next = self.stack_step(s, -1, false);
                self.enqueue(Transfer::new(
                    CycleKind::DummyRead,
                    u32::from(s),
                    Effect::Stack { next, read: None },
                ));
                s = next;
            }
        } else {
            let [high, low] = self.regs.pc.to_be_bytes();
            let p = self.regs.p;
            if self.regs.e {
                let stacked = if software { p | M | X } else { (p | M) & !X };
                self.push_bytes(&[high, low, stacked], false);
            } else {
                self.push_bytes(&[self.regs.k, high, low, p], false);
            }
        }
    }

    pub(crate) fn pull_vector(&mut self) {
        let source = self.interrupt.expect("interrupt frame has a source");
        let vector = match (self.regs.e, source) {
            (_, Interrupt::Reset) => 0xfffc,
            (false, Interrupt::Cop) => 0xffe4,
            (false, Interrupt::Brk) => 0xffe6,
            (false, Interrupt::Abort) => 0xffe8,
            (false, Interrupt::Nmi) => 0xffea,
            (false, Interrupt::Irq) => 0xffee,
            (true, Interrupt::Cop) => 0xfff4,
            (true, Interrupt::Abort) => 0xfff8,
            (true, Interrupt::Nmi) => 0xfffa,
            (true, Interrupt::Irq | Interrupt::Brk) => 0xfffe,
        };
        self.regs.k = 0;
        self.regs.p = (self.regs.p | I) & !D;
        self.begin(Stage::Vector);
        self.enqueue(Transfer::new(
            CycleKind::VectorPull,
            vector,
            Effect::Read(0),
        ));
        self.enqueue(Transfer::new(
            CycleKind::VectorPull,
            vector + 1,
            Effect::Read(1),
        ));
    }

    pub(crate) fn finish_vector(&mut self) {
        self.regs.pc = self.word(0);
        self.interrupt = None;
        self.retire();
    }
}
