// SPDX-License-Identifier: MPL-2.0
use super::{Cond, Entry, Kind, Mode, Scalars, Size, Store, sign_byte, sign_word};
use crate::alu::{self, N, Op, V};
use crate::state::{SUPERVISOR, TRACE};
use crate::{Uop, UopFlags};

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum BranchStep {
    S1,
    S2,
    S3,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ChkStep {
    S1,
    S2,
    S3,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ControlEaStep {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
    S7,
}

impl ControlEaStep {
    const fn ordinal(self) -> u8 {
        match self {
            ControlEaStep::S1 => 1,
            ControlEaStep::S2 => 2,
            ControlEaStep::S3 => 3,
            ControlEaStep::S4 => 4,
            ControlEaStep::S5 => 5,
            ControlEaStep::S6 => 6,
            ControlEaStep::S7 => 7,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum DbccStep {
    S1,
    S2,
    S3,
    S4,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum LinkStep {
    S1,
    S2,
    S3,
    S4,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum MovemStep {
    S0,
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
}

impl MovemStep {
    const fn ordinal(self) -> u8 {
        match self {
            MovemStep::S0 => 0,
            MovemStep::S1 => 1,
            MovemStep::S2 => 2,
            MovemStep::S3 => 3,
            MovemStep::S4 => 4,
            MovemStep::S5 => 5,
            MovemStep::S6 => 6,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ResetVectorStep {
    S9,
    S10,
    S11,
    S12,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ReturnStep {
    S1,
    S2,
    S3,
    S4,
    S5,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum UnlkStep {
    S1,
    S2,
    S3,
}

// tablegen: data
#[derive(Clone, Copy)]
pub(crate) enum ExceptionVector {
    Interrupt,
    BusError,
    AddressError,
    Illegal,
    Privilege,
    Trace,
    LineA,
    LineF,
}

impl Scalars {
    pub(crate) fn prepare_fixed_exception(
        &mut self,
        vector: ExceptionVector,
        pc: u32,
        group0: bool,
        interrupt: bool,
    ) -> Cond {
        let number = match vector {
            ExceptionVector::Interrupt => 0,
            ExceptionVector::BusError => 2,
            ExceptionVector::AddressError => 3,
            ExceptionVector::Illegal => 4,
            ExceptionVector::Privilege => 8,
            ExceptionVector::Trace => 9,
            ExceptionVector::LineA => 10,
            ExceptionVector::LineF => 11,
        };
        self.prepare_exception(number, pc, group0, interrupt)
    }

    fn branch_target(&self, size: Size) -> u32 {
        let displacement = if size == Size::Byte {
            sign_byte(self.ird)
        } else {
            sign_word(self.irc)
        };
        self.instr_pc.wrapping_add(2).wrapping_add(displacement)
    }

    pub(crate) fn branch(
        &mut self,
        size: Size,
        kind: Kind,
        conditional: bool,
        step: BranchStep,
    ) -> Cond {
        if step.is_s1() {
            self.target = self.branch_target(size);
            self.temp = self
                .instr_pc
                .wrapping_add(if size == Size::Byte { 2 } else { 4 });
        } else if kind.is_long_write() {
            self.push_word(kind, self.temp);
        }
        if conditional {
            if alu::condition(self.sr, self.ird >> 8) {
                Cond::Taken
            } else {
                Cond::Fallthrough
            }
        } else {
            Cond::Next
        }
    }

    pub(crate) fn dbcc(&mut self, step: DbccStep, uop: Uop) -> Cond {
        let reg = self.low_reg();
        if step.is_s1() {
            self.target = self.branch_target(Size::Word);
            if alu::condition(self.sr, self.ird >> 8) {
                return Cond::Condition;
            }
            let value = self.reg(reg);
            self.temp = (value & 0xffff_0000) | u32::from((value as u16).wrapping_sub(1));
            return if self.temp as u16 == 0xffff {
                Cond::Expired
            } else {
                Cond::Branch
            };
        }
        if uop.flags.contains(UopFlags::ADDR_T) {
            if step.is_s2() {
                self.commit_reg(reg, self.temp);
            } else {
                self.target = self.instr_pc.wrapping_add(4);
            }
        }
        Cond::Next
    }

    pub(crate) fn scc(&mut self, entry: &Entry, kind: Kind, select: bool) -> Cond {
        let yes = alu::condition(self.sr, self.ird >> 8);
        let byte = if yes { 0xff } else { 0 };
        if kind.is_write_byte() {
            self.memory_write(kind, byte);
        } else if select && entry.ea == Some(Mode::Dn) {
            self.stage_reg(self.low_reg(), Size::Byte, byte);
        }
        if select {
            if yes { Cond::True } else { Cond::False }
        } else {
            Cond::Next
        }
    }

    pub(crate) fn control_ea(
        &mut self,
        entry: &Entry,
        uop: Uop,
        step: ControlEaStep,
        jump: bool,
        push: bool,
    ) -> Cond {
        let mode = entry.ea;
        let reg = self.low_reg();
        let extension = Self::ext_count(mode);
        let indexed = u8::from(matches!(mode, Some(Mode::Index | Mode::PcIndex)));
        if jump {
            if uop.flags.contains(UopFlags::ADDR_T) {
                if extension != 0 {
                    self.extension(mode, reg, extension);
                } else {
                    self.ea = self.reg(reg | 8);
                }
                self.target = self.ea;
            } else if mode == Some(Mode::AbsoluteLong) && step.is_s1() {
                self.extension(mode, reg, 1);
            } else if uop.kind.is_long_write() {
                let next = self.instr_pc.wrapping_add(2 + u32::from(extension) * 2);
                self.push_word(uop.kind, next);
            }
        } else {
            if mode == Some(Mode::Indirect) && step.is_s1() {
                self.ea = self.reg(reg | 8);
            } else if uop.kind.is_fetch()
                && (indexed + 1..=indexed + extension).contains(&step.ordinal())
            {
                self.extension(mode, reg, step.ordinal() - indexed);
            }
            if push && uop.kind.is_long_write() {
                self.push_word(uop.kind, self.ea);
            } else if !push && uop.flags.contains(UopFlags::POLL) {
                self.stage_reg(self.high_reg() | 8, Size::Long, self.ea);
            }
        }
        Cond::Next
    }

    pub(crate) fn link(&mut self, kind: Kind, step: LinkStep) -> Cond {
        let reg = self.low_reg() | 8;
        match kind {
            Kind::Fetch if step.is_s1() => {
                self.temp = sign_word(self.irc);
                self.operand = self.reg(reg);
            }
            Kind::WriteHigh | Kind::WriteLow => self.push_word(kind, self.operand),
            Kind::Fetch => {
                let sp = self.reg(15);
                if reg != 15 {
                    self.commit_reg(reg, sp);
                }
                self.stage_reg(15, Size::Long, sp.wrapping_add(self.temp));
            }
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => {}
        }
        Cond::Next
    }

    pub(crate) fn unlk(&mut self, step: UnlkStep) -> Cond {
        let reg = self.low_reg() | 8;
        match step {
            UnlkStep::S1 => {
                self.addr = self.reg(reg);
                self.store = Store::OperandHigh.raw();
                self.commit_reg(15, self.addr);
            }
            UnlkStep::S2 => self.pop_word(2, Store::OperandLow),
            UnlkStep::S3 => {
                if reg != 15 {
                    self.commit_reg(15, self.reg(15).wrapping_add(4));
                }
                self.stage_reg(reg, Size::Long, self.operand);
            }
        }
        Cond::Next
    }

    pub(crate) fn return_pc(&mut self, step: ReturnStep, status: bool, full: bool) -> Cond {
        if !status {
            match step {
                ReturnStep::S1 => self.pop_word(0, Store::TargetHigh),
                ReturnStep::S2 => self.pop_word(2, Store::TargetLow),
                ReturnStep::S3 => self.a[7] = self.a[7].wrapping_add(4),
                ReturnStep::S4 | ReturnStep::S5 => {}
            }
            return Cond::Next;
        }
        match step {
            ReturnStep::S1 => self.pop_word(0, Store::None),
            ReturnStep::S2 => {
                self.temp = self.data;
                self.pop_word(2, Store::TargetHigh);
            }
            ReturnStep::S3 => self.pop_word(4, Store::TargetLow),
            ReturnStep::S4 => {
                let sr = self.temp as u16;
                let target = self.target;
                self.load_status(sr, full);
                self.target = target;
                if full && self.sr & SUPERVISOR == 0 {
                    self.inactive_sp = self.inactive_sp.wrapping_add(6);
                } else {
                    self.a[7] = self.a[7].wrapping_add(6);
                }
            }
            ReturnStep::S5 => {}
        }
        Cond::Next
    }

    pub(crate) fn move_usp(&mut self) -> Cond {
        let reg = self.low_reg() | 8;
        if self.ird & 8 == 0 {
            let value = self.reg(reg);
            // MOVE USP is privileged. The user bank is inactive here.
            self.inactive_sp = value;
        } else {
            self.stage_reg(reg, Size::Long, self.inactive_sp);
        }
        Cond::Next
    }

    pub(crate) fn movem(
        &mut self,
        entry: &Entry,
        uop: Uop,
        step: MovemStep,
        load: bool,
        count_enter: bool,
        count_more: bool,
    ) -> Cond {
        let mode = entry.ea;
        let reg = self.low_reg() | 8;
        let pre = mode == Some(Mode::Predecrement);
        if step.is_s1() && uop.kind.is_fetch() {
            self.mask = self.irc;
            self.count = self.mask.count_ones() as u8;
            self.ea = self.reg(reg);
        } else if uop.flags.contains(UopFlags::POLL) {
            if pre || mode == Some(Mode::Postincrement) {
                self.write_reg(reg, self.ea);
            }
        } else if uop.kind.is_fetch() {
            let indexed = u8::from(matches!(mode, Some(Mode::Index | Mode::PcIndex)));
            self.extension(mode, reg, step.ordinal() - 1 - indexed);
        } else if !uop.kind.is_idle() {
            if load {
                self.addr = self.ea;
                self.store = if step.is_s0() {
                    match uop.kind {
                        Kind::ReadHigh | Kind::ProgramHigh => Store::MovemHigh,
                        Kind::ReadLow | Kind::ProgramLow => Store::MovemLow,
                        Kind::Idle
                        | Kind::Pin
                        | Kind::StopEnter
                        | Kind::Fetch
                        | Kind::SupervisorFetch
                        | Kind::ReadByte
                        | Kind::ReadWord
                        | Kind::WriteByte
                        | Kind::WriteWord
                        | Kind::WriteHigh
                        | Kind::WriteLow
                        | Kind::ProgramByte
                        | Kind::ProgramWord
                        | Kind::SupervisorReadWord
                        | Kind::FramePcLow
                        | Kind::FrameSr
                        | Kind::FramePcHigh
                        | Kind::FrameIr
                        | Kind::FrameAddrLow
                        | Kind::FrameSsw
                        | Kind::FrameAddrHigh
                        | Kind::VectorHigh
                        | Kind::VectorLow
                        | Kind::ResetVector
                        | Kind::Iack
                        | Kind::RmwRead
                        | Kind::RmwIdle
                        | Kind::RmwWrite => Store::MovemWord,
                    }
                } else {
                    Store::None
                }
                .raw();
                // The extra read does not step the address that is written back.
                if step.is_s0() {
                    self.ea = self.ea.wrapping_add(2);
                }
            } else {
                let index = (self.mask.trailing_zeros() & 15) as u8;
                let value = self.reg(if pre { 15 - index } else { index });
                if pre {
                    self.ea = self.ea.wrapping_sub(2);
                }
                self.addr = self.ea;
                self.out = if uop.kind.is_write_high() {
                    value >> 16
                } else {
                    value
                };
                if !pre {
                    self.ea = self.ea.wrapping_add(2);
                }
                if count_more {
                    self.mask &= self.mask.wrapping_sub(1);
                }
            }
        }
        if count_enter {
            self.count_enter()
        } else if count_more {
            self.count_next()
        } else {
            Cond::Next
        }
    }

    pub(crate) fn chk(&mut self, entry: &Entry, step: ChkStep) -> Cond {
        let val = self.reg(self.high_reg());
        match step {
            ChkStep::S1 => {
                let (_, flags) =
                    alu::binary(Op::Compare, Size::Word, self.sr, self.source(entry), val);
                self.set_sr(flags);
                Cond::Next
            }
            ChkStep::S2 => {
                let upper = self.sr & (N | V) != 0;
                self.set_sr(alu::logic(self.sr, val, Size::Word));
                if upper {
                    Cond::ChkUpper
                } else {
                    Cond::ChkNegativeOrInRange
                }
            }
            ChkStep::S3 => {
                if self.sr & N != 0 {
                    Cond::ChkNegative
                } else {
                    Cond::InRange
                }
            }
        }
    }

    pub(crate) fn prepare_exception(
        &mut self,
        vector: u8,
        pc: u32,
        group0: bool,
        interrupt: bool,
    ) -> Cond {
        self.exception = true;
        self.group0 = group0;
        if group0 || !(vector == 5 || vector == 6 || vector == 7 || vector >= 32) {
            self.trace = false;
        }
        self.frame_sr = self.sr;
        self.frame_pc = pc;
        self.vector = vector;
        let mut sr = (self.sr | SUPERVISOR) & !TRACE;
        if interrupt {
            sr = (sr & !0x700) | (u16::from(self.inl) << 8);
        }
        self.set_sr(sr);
        self.ea = self.a[7].wrapping_sub(if group0 { 14 } else { 6 });
        Cond::Next
    }

    pub(crate) fn frame(&mut self, kind: Kind) -> Cond {
        let pc = self.frame_pc;
        let addr = self.fault_addr;
        let (offset, data) = match kind {
            Kind::FramePcLow => (if self.group0 { 12 } else { 4 }, pc as u16),
            Kind::FramePcHigh => (if self.group0 { 10 } else { 2 }, (pc >> 16) as u16),
            Kind::FrameSr => {
                if !self.group0 {
                    self.a[7] = self.ea;
                }
                (if self.group0 { 8 } else { 0 }, self.frame_sr)
            }
            Kind::FrameIr => (6, self.fault_ir),
            Kind::FrameAddrLow => (4, addr as u16),
            Kind::FrameAddrHigh => (2, (addr >> 16) as u16),
            Kind::FrameSsw => {
                self.a[7] = self.ea;
                (0, self.fault_ssw)
            }
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => return Cond::Next,
        };
        self.addr = self.ea.wrapping_add(offset);
        self.out = u32::from(data);
        Cond::Next
    }

    pub(crate) fn vector_word(&mut self, high: bool) -> Cond {
        self.addr = u32::from(self.vector) * 4 + if high { 0 } else { 2 };
        self.store = if high {
            Store::TargetHigh
        } else {
            Store::TargetLow
        }
        .raw();
        Cond::Next
    }

    pub(crate) fn reset_vector(&mut self, step: ResetVectorStep) -> Cond {
        let (addr, store) = match step {
            ResetVectorStep::S9 => (0, Store::OperandHigh),
            ResetVectorStep::S10 => (2, Store::SspLow),
            ResetVectorStep::S11 => (4, Store::TargetHigh),
            ResetVectorStep::S12 => (6, Store::TargetLow),
        };
        self.addr = addr;
        self.store = store.raw();
        Cond::Next
    }
}

impl BranchStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            BranchStep::S1 => true,
            BranchStep::S2 | BranchStep::S3 => false,
        }
    }
}

impl DbccStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            DbccStep::S1 => true,
            DbccStep::S2 | DbccStep::S3 | DbccStep::S4 => false,
        }
    }

    pub(crate) const fn is_s2(self) -> bool {
        match self {
            DbccStep::S2 => true,
            DbccStep::S1 | DbccStep::S3 | DbccStep::S4 => false,
        }
    }
}

impl ControlEaStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            ControlEaStep::S1 => true,
            ControlEaStep::S2
            | ControlEaStep::S3
            | ControlEaStep::S4
            | ControlEaStep::S5
            | ControlEaStep::S6
            | ControlEaStep::S7 => false,
        }
    }
}

impl LinkStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            LinkStep::S1 => true,
            LinkStep::S2 | LinkStep::S3 | LinkStep::S4 => false,
        }
    }
}

impl MovemStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            MovemStep::S1 => true,
            MovemStep::S0
            | MovemStep::S2
            | MovemStep::S3
            | MovemStep::S4
            | MovemStep::S5
            | MovemStep::S6 => false,
        }
    }

    pub(crate) const fn is_s0(self) -> bool {
        match self {
            MovemStep::S0 => true,
            MovemStep::S1
            | MovemStep::S2
            | MovemStep::S3
            | MovemStep::S4
            | MovemStep::S5
            | MovemStep::S6 => false,
        }
    }
}

impl Scalars {
    pub(crate) const fn overflow_set(&self) -> bool {
        self.sr & V != 0
    }

    pub(crate) fn chk_trap(&mut self) -> Cond {
        self.prepare_exception(6, self.au.wrapping_sub(2), false, false)
    }

    pub(crate) fn divide_trap(&mut self) -> Cond {
        self.prepare_exception(5, self.au.wrapping_sub(2), false, false)
    }

    pub(crate) fn software_trap(&mut self) -> Cond {
        self.prepare_exception(
            32 + (self.ird & 15) as u8,
            self.instr_pc.wrapping_add(2),
            false,
            false,
        )
    }

    pub(crate) fn overflow_trap(&mut self) -> Cond {
        self.prepare_exception(7, self.instr_pc.wrapping_add(2), false, false)
    }

    pub(crate) fn interrupt_acknowledge(&mut self) -> Cond {
        self.addr = 0xff_fff0 | (u32::from(self.inl) << 1);
        Cond::Next
    }

    pub(crate) fn reset_status(&mut self) -> Cond {
        self.set_sr((self.sr & 0x1f) | 0x2700);
        Cond::Next
    }

    pub(crate) fn drive_reset(&mut self, asserted: bool) -> Cond {
        self.out = u32::from(asserted);
        Cond::Next
    }
}
