// SPDX-License-Identifier: MPL-2.0
//! The bodies of the actions that only the SCC68070 has. An action it shares
//! runs the MC68000 body in `../actions.rs`. One arm per action, so that the
//! generator can hash each one.
#![allow(
    clippy::cast_possible_truncation,
    clippy::match_same_arms,
    clippy::too_many_lines
)]

use super::fault::{LONG_FRAME, NO_RERUN, SPECIAL_OFFSET};
use super::tables::{Cond, OwnAct};
use crate::alu::Op;
use crate::execute::{ArithmeticDirection, EaReadStep, ReturnStep};
use crate::state::{SUPERVISOR, Store};
use crate::{Entry, Kind, Mode, Scalars, Size};

/// Offset of the format word in both frames.
const FORMAT_OFFSET: u32 = 6;
const LONG_FORMAT: u16 = 0xf000;
/// Vectors.
const BUS_ERROR: u8 = 2;
const ADDRESS_ERROR: u8 = 3;
const FORMAT_ERROR: u8 = 14;

impl Scalars {
    pub(super) fn dispatch_own(&mut self, act: OwnAct, entry: &Entry, kind: Kind) -> Cond {
        match act {
            // tablegen: ChkShortFrameIr
            OwnAct::ChkShortFrameIr => self.format_word(),
            // tablegen: ChkShortFramePcLow
            OwnAct::ChkShortFramePcLow => self.open_short_frame(),
            // tablegen: ClrAddressFetch
            OwnAct::ClrAddressFetch => self.clear_address(entry, kind),
            // tablegen: DivsShortFrameIr
            OwnAct::DivsShortFrameIr => self.format_word(),
            // tablegen: DivsShortFramePcLow
            OwnAct::DivsShortFramePcLow => self.open_short_frame(),
            // tablegen: DivsWaitIdle
            OwnAct::DivsWaitIdle => Cond::Next,
            // tablegen: DivuShortFrameIr
            OwnAct::DivuShortFrameIr => self.format_word(),
            // tablegen: DivuShortFramePcLow
            OwnAct::DivuShortFramePcLow => self.open_short_frame(),
            // tablegen: DivuWaitIdle
            OwnAct::DivuWaitIdle => Cond::Next,
            // tablegen: EntryAddressErrorFormatFrameIr
            OwnAct::EntryAddressErrorFormatFrameIr => {
                self.long_frame_word(FORMAT_OFFSET, LONG_FORMAT | u16::from(self.vector) << 2)
            }
            // tablegen: EntryAddressErrorInternalAFrameIr
            OwnAct::EntryAddressErrorInternalAFrameIr => self.long_frame_word(0x0c, 0),
            // tablegen: EntryAddressErrorInternalBFrameIr
            OwnAct::EntryAddressErrorInternalBFrameIr => self.long_frame_word(0x0e, 0),
            // tablegen: EntryAddressErrorInternalCFrameIr
            OwnAct::EntryAddressErrorInternalCFrameIr => self.long_frame_word(0x20, 0),
            // tablegen: EntryAddressErrorLatchIdle
            OwnAct::EntryAddressErrorLatchIdle => self.open_long_frame(ADDRESS_ERROR),
            // tablegen: EntryAddressErrorLongFrameAddrHigh
            OwnAct::EntryAddressErrorLongFrameAddrHigh => {
                self.long_frame_word(0x14, (self.fault_addr >> 16) as u16)
            }
            // tablegen: EntryAddressErrorLongFrameAddrLow
            OwnAct::EntryAddressErrorLongFrameAddrLow => {
                self.long_frame_word(0x16, self.fault_addr as u16)
            }
            // tablegen: EntryAddressErrorLongFramePcHigh
            OwnAct::EntryAddressErrorLongFramePcHigh => {
                self.long_frame_word(0x02, (self.frame_pc >> 16) as u16)
            }
            // tablegen: EntryAddressErrorLongFramePcLow
            OwnAct::EntryAddressErrorLongFramePcLow => {
                self.long_frame_word(0x04, self.frame_pc as u16)
            }
            // tablegen: EntryAddressErrorLongFrameSr
            OwnAct::EntryAddressErrorLongFrameSr => self.long_frame_word(0x00, self.frame_sr),
            // tablegen: EntryAddressErrorLongFrameSsw
            OwnAct::EntryAddressErrorLongFrameSsw => self.special_word(),
            // tablegen: EntryAddressErrorMaskFrameIr
            OwnAct::EntryAddressErrorMaskFrameIr => self.long_frame_word(0x0a, self.fault_ir),
            // tablegen: EntryAddressErrorOpcodeFrameIr
            OwnAct::EntryAddressErrorOpcodeFrameIr => self.long_frame_word(0x1c, self.ird),
            // tablegen: EntryAddressErrorQueueFrameIr
            OwnAct::EntryAddressErrorQueueFrameIr => self.long_frame_word(0x1e, self.irc),
            // tablegen: EntryAddressErrorReadHighFrameIr
            OwnAct::EntryAddressErrorReadHighFrameIr => {
                self.long_frame_word(0x18, (self.operand >> 16) as u16)
            }
            // tablegen: EntryAddressErrorReadLowFrameIr
            OwnAct::EntryAddressErrorReadLowFrameIr => {
                self.long_frame_word(0x1a, self.operand as u16)
            }
            // tablegen: EntryAddressErrorWriteHighFrameIr
            OwnAct::EntryAddressErrorWriteHighFrameIr => {
                self.long_frame_word(0x10, (self.temp >> 16) as u16)
            }
            // tablegen: EntryAddressErrorWriteLowFrameIr
            OwnAct::EntryAddressErrorWriteLowFrameIr => {
                self.long_frame_word(0x12, self.temp as u16)
            }
            // tablegen: EntryBusErrorFormatFrameIr
            OwnAct::EntryBusErrorFormatFrameIr => {
                self.long_frame_word(FORMAT_OFFSET, LONG_FORMAT | u16::from(self.vector) << 2)
            }
            // tablegen: EntryBusErrorInternalAFrameIr
            OwnAct::EntryBusErrorInternalAFrameIr => self.long_frame_word(0x0c, 0),
            // tablegen: EntryBusErrorInternalBFrameIr
            OwnAct::EntryBusErrorInternalBFrameIr => self.long_frame_word(0x0e, 0),
            // tablegen: EntryBusErrorInternalCFrameIr
            OwnAct::EntryBusErrorInternalCFrameIr => self.long_frame_word(0x20, 0),
            // tablegen: EntryBusErrorLatchIdle
            OwnAct::EntryBusErrorLatchIdle => self.open_long_frame(BUS_ERROR),
            // tablegen: EntryBusErrorLongFrameAddrHigh
            OwnAct::EntryBusErrorLongFrameAddrHigh => {
                self.long_frame_word(0x14, (self.fault_addr >> 16) as u16)
            }
            // tablegen: EntryBusErrorLongFrameAddrLow
            OwnAct::EntryBusErrorLongFrameAddrLow => {
                self.long_frame_word(0x16, self.fault_addr as u16)
            }
            // tablegen: EntryBusErrorLongFramePcHigh
            OwnAct::EntryBusErrorLongFramePcHigh => {
                self.long_frame_word(0x02, (self.frame_pc >> 16) as u16)
            }
            // tablegen: EntryBusErrorLongFramePcLow
            OwnAct::EntryBusErrorLongFramePcLow => self.long_frame_word(0x04, self.frame_pc as u16),
            // tablegen: EntryBusErrorLongFrameSr
            OwnAct::EntryBusErrorLongFrameSr => self.long_frame_word(0x00, self.frame_sr),
            // tablegen: EntryBusErrorLongFrameSsw
            OwnAct::EntryBusErrorLongFrameSsw => self.special_word(),
            // tablegen: EntryBusErrorMaskFrameIr
            OwnAct::EntryBusErrorMaskFrameIr => self.long_frame_word(0x0a, self.fault_ir),
            // tablegen: EntryBusErrorOpcodeFrameIr
            OwnAct::EntryBusErrorOpcodeFrameIr => self.long_frame_word(0x1c, self.ird),
            // tablegen: EntryBusErrorQueueFrameIr
            OwnAct::EntryBusErrorQueueFrameIr => self.long_frame_word(0x1e, self.irc),
            // tablegen: EntryBusErrorReadHighFrameIr
            OwnAct::EntryBusErrorReadHighFrameIr => {
                self.long_frame_word(0x18, (self.operand >> 16) as u16)
            }
            // tablegen: EntryBusErrorReadLowFrameIr
            OwnAct::EntryBusErrorReadLowFrameIr => self.long_frame_word(0x1a, self.operand as u16),
            // tablegen: EntryBusErrorWriteHighFrameIr
            OwnAct::EntryBusErrorWriteHighFrameIr => {
                self.long_frame_word(0x10, (self.temp >> 16) as u16)
            }
            // tablegen: EntryBusErrorWriteLowFrameIr
            OwnAct::EntryBusErrorWriteLowFrameIr => self.long_frame_word(0x12, self.temp as u16),
            // tablegen: EntryChkNegativeShortFrameIr
            OwnAct::EntryChkNegativeShortFrameIr => self.format_word(),
            // tablegen: EntryChkNegativeShortFramePcLow
            OwnAct::EntryChkNegativeShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryChkUpperShortFrameIr
            OwnAct::EntryChkUpperShortFrameIr => self.format_word(),
            // tablegen: EntryChkUpperShortFramePcLow
            OwnAct::EntryChkUpperShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryDivideZeroShortFrameIr
            OwnAct::EntryDivideZeroShortFrameIr => self.format_word(),
            // tablegen: EntryDivideZeroShortFramePcLow
            OwnAct::EntryDivideZeroShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryIllegalShortFrameIr
            OwnAct::EntryIllegalShortFrameIr => self.format_word(),
            // tablegen: EntryIllegalShortFramePcLow
            OwnAct::EntryIllegalShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryInterruptShortFrameIr
            OwnAct::EntryInterruptShortFrameIr => self.format_word(),
            // tablegen: EntryInterruptShortFramePcLow
            OwnAct::EntryInterruptShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryLineAShortFrameIr
            OwnAct::EntryLineAShortFrameIr => self.format_word(),
            // tablegen: EntryLineAShortFramePcLow
            OwnAct::EntryLineAShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryLineFShortFrameIr
            OwnAct::EntryLineFShortFrameIr => self.format_word(),
            // tablegen: EntryLineFShortFramePcLow
            OwnAct::EntryLineFShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryPrivilegeShortFrameIr
            OwnAct::EntryPrivilegeShortFrameIr => self.format_word(),
            // tablegen: EntryPrivilegeShortFramePcLow
            OwnAct::EntryPrivilegeShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryTraceShortFrameIr
            OwnAct::EntryTraceShortFrameIr => self.format_word(),
            // tablegen: EntryTraceShortFramePcLow
            OwnAct::EntryTraceShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryTrapShortFrameIr
            OwnAct::EntryTrapShortFrameIr => self.format_word(),
            // tablegen: EntryTrapShortFramePcLow
            OwnAct::EntryTrapShortFramePcLow => self.open_short_frame(),
            // tablegen: EntryTrapVShortFrameIr
            OwnAct::EntryTrapVShortFrameIr => self.format_word(),
            // tablegen: EntryTrapVShortFramePcLow
            OwnAct::EntryTrapVShortFramePcLow => self.open_short_frame(),
            // tablegen: IllegalShortFrameIr
            OwnAct::IllegalShortFrameIr => self.format_word(),
            // tablegen: IllegalShortFramePcLow
            OwnAct::IllegalShortFramePcLow => self.open_short_frame(),
            // tablegen: LineaShortFrameIr
            OwnAct::LineaShortFrameIr => self.format_word(),
            // tablegen: LineaShortFramePcLow
            OwnAct::LineaShortFramePcLow => self.open_short_frame(),
            // tablegen: LinefShortFrameIr
            OwnAct::LinefShortFrameIr => self.format_word(),
            // tablegen: LinefShortFramePcLow
            OwnAct::LinefShortFramePcLow => self.open_short_frame(),
            // tablegen: RteCheckIdleSelectFormatErrorFormatShort
            OwnAct::RteCheckIdleSelectFormatErrorFormatShort => self.check_format(),
            // tablegen: RteErrorFetch
            OwnAct::RteErrorFetch => Cond::Next,
            // tablegen: RteErrorFramePcHigh
            OwnAct::RteErrorFramePcHigh => self.frame_word(kind),
            // tablegen: RteErrorFrameSr
            OwnAct::RteErrorFrameSr => self.frame_word(kind),
            // tablegen: RteErrorIdle
            OwnAct::RteErrorIdle => Cond::Next,
            // tablegen: RteErrorVectorHigh
            OwnAct::RteErrorVectorHigh => self.vector_half(true),
            // tablegen: RteErrorVectorLow
            OwnAct::RteErrorVectorLow => self.vector_half(false),
            // tablegen: RteFormatSupervisorReadWord
            OwnAct::RteFormatSupervisorReadWord => self.read_format(),
            // tablegen: RteLongIdleSelectFormatErrorOrFormatShortLongRerunOrLongReturn
            OwnAct::RteLongIdleSelectFormatErrorOrFormatShortLongRerunOrLongReturn => {
                self.check_long()
            }
            // tablegen: RteRaiseIdle
            OwnAct::RteRaiseIdle => self.format_error(),
            // tablegen: RteRerunIdleSelectLongRerunLongReturn
            OwnAct::RteRerunIdleSelectLongRerunLongReturn => self.check_rerun(),
            // tablegen: RteReturnFetch
            OwnAct::RteReturnFetch => self.return_from_short(),
            // tablegen: RteReturnLongFetch
            OwnAct::RteReturnLongFetch => self.return_from_long(),
            // tablegen: RteShortFrameIr
            OwnAct::RteShortFrameIr => self.format_word(),
            // tablegen: RteShortFramePcLow
            OwnAct::RteShortFramePcLow => self.open_short_frame(),
            // tablegen: RteSkipSupervisorReadWord
            OwnAct::RteSkipSupervisorReadWord => self.skip_word(),
            // tablegen: RteSpecialSupervisorReadWord
            OwnAct::RteSpecialSupervisorReadWord => self.read_special(),
            // tablegen: TrapShortFrameIr
            OwnAct::TrapShortFrameIr => self.format_word(),
            // tablegen: TrapShortFramePcLow
            OwnAct::TrapShortFramePcLow => self.open_short_frame(),
            // tablegen: TrapvShortFrameIr
            OwnAct::TrapvShortFrameIr => self.format_word(),
            // tablegen: TrapvShortFramePcLow
            OwnAct::TrapvShortFramePcLow => self.open_short_frame(),
            // tablegen: WriteAbsLExtension1Fetch
            OwnAct::WriteAbsLExtension1Fetch => self.write_address(entry, kind, EaReadStep::S1),
            // tablegen: WriteAbsLExtension2Fetch
            OwnAct::WriteAbsLExtension2Fetch => self.write_address(entry, kind, EaReadStep::S2),
            // tablegen: WriteAbsWExtension1Fetch
            OwnAct::WriteAbsWExtension1Fetch => self.write_address(entry, kind, EaReadStep::S1),
            // tablegen: WriteDispExtension1Fetch
            OwnAct::WriteDispExtension1Fetch => self.write_address(entry, kind, EaReadStep::S1),
            // tablegen: WriteIdxExtension2Fetch
            OwnAct::WriteIdxExtension2Fetch => self.write_address(entry, kind, EaReadStep::S1),
            // tablegen: WriteIdxIndexIdle1Idle
            OwnAct::WriteIdxIndexIdle1Idle => self.write_address(entry, kind, EaReadStep::S1),
            // tablegen: WritePreIndexIdle1Idle
            OwnAct::WritePreIndexIdle1Idle => self.write_address(entry, kind, EaReadStep::S1),
            // tablegen: end
        }
    }

    /// The first frame write. The MC68000's preparation reserved three words,
    /// and the format word makes them four.
    fn open_short_frame(&mut self) -> Cond {
        self.ea = self.ea.wrapping_sub(2);
        self.frame_word(Kind::FramePcLow)
    }

    fn frame_word(&mut self, kind: Kind) -> Cond {
        self.frame(kind);
        Cond::Next
    }

    /// Format 0 and the vector number in bits 9 to 2. An interrupt has read its
    /// vector by now.
    fn format_word(&mut self) -> Cond {
        self.addr = self.ea.wrapping_add(FORMAT_OFFSET);
        self.out = u32::from(self.vector) << 2;
        Cond::Next
    }

    fn vector_half(&mut self, high: bool) -> Cond {
        self.vector_word(high);
        Cond::Next
    }

    fn read_format(&mut self) -> Cond {
        self.addr = self.a[7].wrapping_add(FORMAT_OFFSET);
        self.store = Store::None.raw();
        Cond::Next
    }

    /// The word just read is still in `data`.
    fn check_long(&mut self) -> Cond {
        if self.data as u16 & LONG_FORMAT == LONG_FORMAT {
            Cond::LongRerunOrLongReturn
        } else {
            Cond::FormatErrorOrFormatShort
        }
    }

    fn check_format(&mut self) -> Cond {
        if self.data as u16 & LONG_FORMAT == 0 {
            Cond::FormatShort
        } else {
            Cond::FormatError
        }
    }

    fn read_special(&mut self) -> Cond {
        self.addr = self.a[7].wrapping_add(SPECIAL_OFFSET);
        Cond::Next
    }

    /// The special status word is still in `data`.
    fn check_rerun(&mut self) -> Cond {
        if self.data as u16 & NO_RERUN == 0 {
            Cond::LongRerun
        } else {
            Cond::LongReturn
        }
    }

    /// The words above the special status word are read and not used.
    fn skip_word(&mut self) -> Cond {
        self.addr = self.addr.wrapping_add(2);
        Cond::Next
    }

    /// `RTE` is the faulting instruction, and its frame stays on the stack.
    fn format_error(&mut self) -> Cond {
        self.prepare_exception(FORMAT_ERROR, self.instr_pc, false, false);
        Cond::Next
    }

    fn return_from_short(&mut self) -> Cond {
        self.release(FORMAT_OFFSET + 2)
    }

    fn return_from_long(&mut self) -> Cond {
        self.release(LONG_FRAME)
    }

    /// The MC68000 step loads SR and releases its frame of three words.
    fn release(&mut self, bytes: u32) -> Cond {
        self.return_pc(ReturnStep::S4, true, true);
        let rest = bytes - FORMAT_OFFSET;
        if self.sr & SUPERVISOR == 0 {
            self.inactive_sp = self.inactive_sp.wrapping_add(rest);
        } else {
            self.a[7] = self.a[7].wrapping_add(rest);
        }
        Cond::Next
    }

    /// The address of a write-only operand, found as for a read.
    fn write_address(&mut self, entry: &Entry, kind: Kind, step: EaReadStep) -> Cond {
        self.ea_read(entry, kind, step, false);
        Cond::Next
    }

    /// `CLR` to `(An)` and `(An)+`: no segment comes first, so the prefetch
    /// takes the address. `An` advances when the instruction ends.
    fn clear_address(&mut self, entry: &Entry, kind: Kind) -> Cond {
        let reg = 8 | self.low_reg();
        self.ea = self.reg(reg);
        self.arithmetic(entry, kind, Op::Clr, ArithmeticDirection::Unary);
        if entry.ea == Some(Mode::Postincrement) {
            let next = self.ea.wrapping_add(Self::offset(entry.size, reg));
            self.stage_reg(reg, Size::Long, next);
        }
        Cond::Next
    }
}
