// SPDX-License-Identifier: MPL-2.0
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod control;
mod data;
pub(crate) use control::{
    BranchStep, ChkStep, ControlEaStep, DbccStep, ExceptionVector, LinkStep, MovemStep,
    ResetVectorStep, ReturnStep, UnlkStep,
};
pub(crate) use data::{
    ArithmeticDirection, BitStep, CmpmStep, ExtendStep, ImmediateStep, MoveStep, MovepStep,
    StatusImmediateStep, TasStep,
};

use crate::alu::{sign_byte, sign_word};
use crate::state::{Store, Writeback};
use crate::{Cond, Entry, Kind, Mode, Scalars, Size};

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum EaReadStep {
    S1,
    S2,
}

impl EaReadStep {
    const fn ordinal(self) -> u8 {
        match self {
            EaReadStep::S1 => 1,
            EaReadStep::S2 => 2,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum MoveExtension {
    S1,
    S2,
}

impl MoveExtension {
    const fn ordinal(self) -> u8 {
        match self {
            MoveExtension::S1 => 1,
            MoveExtension::S2 => 2,
        }
    }
}

impl Scalars {
    pub(crate) const fn low_reg(&self) -> u8 {
        (self.ird & 7) as u8
    }
    pub(crate) const fn high_reg(&self) -> u8 {
        ((self.ird >> 9) & 7) as u8
    }

    pub(crate) fn quick(&self) -> u32 {
        let n = self.high_reg();
        u32::from(if n == 0 { 8 } else { n })
    }

    pub(crate) fn source(&self, entry: &Entry) -> u32 {
        match entry.ea {
            Some(Mode::Dn) => self.reg(self.low_reg()),
            Some(Mode::An) => self.reg(self.low_reg() | 8),
            _ => self.operand,
        }
    }

    pub(crate) fn offset(size: Size, reg: u8) -> u32 {
        if size == Size::Byte && reg == 15 {
            2
        } else {
            size.bytes()
        }
    }

    pub(crate) fn stage_reg(&mut self, reg: u8, size: Size, value: u32) {
        let mask = size.mask();
        let value = (self.reg(reg) & !mask) | (value & mask);
        self.result_reg = Some(Writeback { reg, value });
    }

    pub(crate) fn commit_reg(&mut self, reg: u8, value: u32) {
        self.commit_reg = Some(Writeback { reg, value });
    }

    pub(crate) fn count_enter(&self) -> Cond {
        if self.count == 0 {
            Cond::CountSkip
        } else {
            Cond::CountEnter
        }
    }

    pub(crate) fn count_next(&mut self) -> Cond {
        self.count = self.count.saturating_sub(1);
        if self.count == 0 {
            Cond::CountDone
        } else {
            Cond::CountMore
        }
    }

    fn indexed(&self, base: u32, extension: u16) -> u32 {
        let value = self.reg((extension >> 12) as u8);
        let index = if extension & 0x800 != 0 {
            value
        } else {
            sign_word(value as u16)
        };
        base.wrapping_add(index).wrapping_add(sign_byte(extension))
    }

    pub(crate) fn ext_count(mode: Option<Mode>) -> u8 {
        match mode {
            Some(Mode::AbsoluteLong) => 2,
            Some(
                Mode::Displacement
                | Mode::Index
                | Mode::AbsoluteWord
                | Mode::PcDisplacement
                | Mode::PcIndex,
            ) => 1,
            _ => 0,
        }
    }

    pub(crate) fn extension(&mut self, mode: Option<Mode>, reg: u8, index: u8) {
        let ext = self.irc;
        let base = self.reg(reg | 8);
        self.ea = match mode {
            Some(Mode::Displacement) => base.wrapping_add(sign_word(ext)),
            Some(Mode::Index) => self.indexed(base, ext),
            Some(Mode::PcDisplacement) => self.au.wrapping_sub(2).wrapping_add(sign_word(ext)),
            Some(Mode::PcIndex) => self.indexed(self.au.wrapping_sub(2), ext),
            Some(Mode::AbsoluteWord) => sign_word(ext),
            Some(Mode::AbsoluteLong) if index == 1 => u32::from(ext) << 16,
            Some(Mode::AbsoluteLong) => self.ea | u32::from(ext),
            _ => self.ea,
        };
    }

    fn predecrement(&mut self, reg: u8, size: Size) {
        self.ea = self.reg(reg).wrapping_sub(Self::offset(size, reg));
        self.write_reg(reg, self.ea);
    }

    pub(crate) fn ea_read(
        &mut self,
        entry: &Entry,
        kind: Kind,
        extension: EaReadStep,
        delay_post: bool,
    ) -> Cond {
        self.ea_read_at(entry, kind, extension.ordinal(), delay_post)
    }

    fn ea_read_at(&mut self, entry: &Entry, kind: Kind, extension: u8, delay_post: bool) -> Cond {
        let reg = 8 | self.low_reg();
        match kind {
            Kind::Fetch => {
                if entry.ea == Some(Mode::Immediate) {
                    let value = u32::from(self.irc);
                    self.operand = if entry.size == Size::Long && extension == 1 {
                        value << 16
                    } else if entry.size == Size::Long {
                        self.operand | value
                    } else {
                        value & entry.size.mask()
                    };
                } else {
                    self.extension(entry.ea, reg, extension);
                }
            }
            Kind::Idle if entry.ea == Some(Mode::Predecrement) => {
                self.predecrement(reg, entry.size);
            }
            Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::RmwRead => {
                let low = kind.is_low_read();
                let high = kind.is_high_read();
                if !low && matches!(entry.ea, Some(Mode::Indirect | Mode::Postincrement)) {
                    self.ea = self.reg(reg);
                }
                self.addr = self.ea.wrapping_add(if low { 2 } else { 0 });
                self.store = if high {
                    Store::OperandHigh
                } else if low {
                    Store::OperandLow
                } else {
                    Store::Operand
                }
                .raw();
                // A long MOVE to Dn advances An after its first completed read.
                let early_post = entry.size == Size::Long && entry.dst == Some(Mode::Dn);
                if !delay_post && entry.ea == Some(Mode::Postincrement) && (high == early_post) {
                    self.commit_reg(reg, self.ea.wrapping_add(Self::offset(entry.size, reg)));
                }
            }
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::SupervisorFetch
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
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
            | Kind::RmwIdle
            | Kind::RmwWrite => {}
        }
        Cond::Next
    }

    pub(crate) fn move_extension(&mut self, entry: &Entry, index: MoveExtension) -> Cond {
        self.extension(entry.dst, self.high_reg(), index.ordinal());
        Cond::Next
    }

    pub(crate) fn memory_write(&mut self, kind: Kind, value: u32) {
        self.addr = self
            .ea
            .wrapping_add(if kind.is_write_low() { 2 } else { 0 });
        self.out = if kind.is_write_high() {
            value >> 16
        } else {
            value
        };
    }

    fn push_word(&mut self, kind: Kind, value: u32) {
        let low = kind.is_write_low();
        let sp = self.reg(15).wrapping_sub(4);
        self.addr = sp.wrapping_add(if low { 2 } else { 0 });
        self.out = if low { value } else { value >> 16 };
        if low {
            self.commit_reg(15, sp);
        }
    }

    fn pop_word(&mut self, offset: u32, store: Store) {
        self.addr = self.reg(15).wrapping_add(offset);
        self.store = store.raw();
    }
}
