// SPDX-License-Identifier: MPL-2.0
//! Instructions that set up and inspect protected mode.
//!
//! 1. **Modes** \[1, 14.2 and 15.3]: `SLDT`, `STR`, `LLDT`, `LTR`, `VERR`,
//!    `VERW`, `LAR`, `LSL` and `ARPL` are undefined opcodes outside protected
//!    mode, before any memory access.
//! 2. **Privilege** \[1, 6.3.5]: `LGDT`, `LIDT`, `LLDT`, `LTR`, `LMSW`, `CLTS`
//!    and `MOV` with a control register raise exception 13 with code 0 above
//!    level 0. That this check comes before the operand is read is `inferred`.
//! 3. **Table registers** \[1, `LGDT`, `SGDT`]: the operand is a word limit and
//!    a doubleword base. With 16-bit operands `LGDT` and `LIDT` load 24 bits
//!    of the base and clear the others. `SGDT` and `SIDT` store all 32 bits
//!    with either operand size (U-4729). Both parts are checked before the
//!    first write; a load checks the base after it has read the limit. A
//!    16-bit address wraps between the parts. Both are `inferred` from what a
//!    386EX does with far pointers and `BOUND`.
//! 4. **`LLDT`** \[1]: a null selector leaves no local table. Else the entry
//!    must be in the global table and describe a local table (exception 13
//!    with the selector) that is present (exception 11 with the selector).
//! 5. **`LTR`** \[1]: the entry must be in the global table and describe an
//!    available task state segment of either format (exception 13 with the
//!    selector) that is present (exception 11 with the selector). The load
//!    sets its busy bit in the table.
//! 6. **`VERR`, `VERW`, `LAR`, `LSL`** \[1]: they set `ZF` when the selector is
//!    not null, inside its table, visible to `CPL` and `RPL`, and of a type
//!    that the instruction accepts; else they clear it and leave the
//!    destination alone. No selector faults, and an absent segment passes
//!    (`inferred`: the manual lists no such check). `LAR` takes every defined
//!    type; `LSL` takes segments, local tables and task states. The manual's
//!    table for `LSL` calls the reserved type 8 valid, which reads as a
//!    misprint. The selector is a word at any operand size.
//!    A test that succeeds on a code or data segment sets its accessed bit
//!    \[1, 5.1.1]; that a failed one does not, and that `LAR` gives the bit as
//!    it was before, are `inferred` (U-4729).
//! 7. **`ARPL`** \[1]: exception 13 "if the result is in a nonwritable
//!    segment". A destination that does not change is not written and need not
//!    be writable (`single-source ([4])`, stage 17h).
//! 8. **Machine status word** \[1, `LMSW`] \[2, table 2.2]: `LMSW` loads bits 0
//!    to 3 of `CR0` and cannot clear `PE`. `SMSW`, `SLDT` and `STR` write a
//!    word. `SMSW` with a 32-bit register writes all of `CR0`
//!    (`single-source ([4])`, stage 22h); the other two write a word there too
//!    (U-4729). `SMSW` runs at every level \[1, `SMSW`]; \[2, table 9-1] marks
//!    it as privileged, against the instruction page (`inferred`).
//! 9. **Control registers** \[1, `MOV`]: paging without protection raises
//!    exception 13 with code 0 \[1, 9.8.13]. The low 12 bits of `CR3` are zero
//!    \[2, 4.4]. Undefined bits of `CR0` stay zero and `ET` can be written
//!    (`inferred`, U-4729). The undefined flags stay. A write to `CR3`
//!    flushes the translation cache, also with the value that it has
//!    \[1, 5.2.5].
//! 10. **Mode change** \[1, 10.3 and 14.5]: a write to `PE` leaves every hidden
//!     segment part and the privilege level alone, so the code goes on in its
//!     old segment until the first far transfer.
//!
//! 11. **Debug registers** \[1, `MOV` and 12.2]\[3, 2.12.3.2]: level 0 or real
//!     mode only, else exception 13 with code 0. With `GD` set in `DR7` every
//!     such `MOV` raises exception 1 as a fault, also in real mode. That the
//!     level counts first is `inferred`. `RF` masks this fault as \[1,
//!     12.3.1.1] says of every debug fault (U-4736). `DR4` and `DR5` are `DR6`
//!     and `DR7`. Undefined bits stay zero (`inferred`, U-4736).
//! 12. **Test registers** \[1, 10.6]\[3, 2.11.2]: the same levels. A write to
//!     `TR6` runs its command at once; [`crate::translate`] has the rules.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.
//! \[3] Intel, *Intel386 DX Microprocessor*, 231630-011.
//! \[4] `barotto/test386.asm` at revision `cfd052d`, run as a program.

use top_x86::{Width, ZF};

use super::segment::{ACCESSED, names};
use super::{Checked, Execution, Target, UNKNOWN, require};
use crate::access::{Fault, Intent};
use crate::bus::Bus;
#[cfg(feature = "census")]
use crate::census::Note;
use crate::descriptor::{Descriptor, Kind, Selector};
use crate::exception::Exception;
use crate::regs::{
    CR0_EM, CR0_ET, CR0_MP, CR0_PE, CR0_PG, CR0_TS, DR6_DEFINED, DR7_DEFINED, DR7_GD, Mode, RF,
    Registers, TableRegister,
};
use crate::table::Map;
use crate::timing::Case;
use crate::translate::TEST_DATA;

/// Busy bit of a task state segment, in the access byte.
pub(super) const BUSY: u8 = 2;
/// Bits of `CR0` that `LMSW` can set and clear.
const STATUS_WORD: u32 = CR0_MP | CR0_EM | CR0_TS;
const CR0_WRITABLE: u32 = CR0_PE | STATUS_WORD | CR0_ET | CR0_PG;
/// Bits of the upper descriptor half that `LAR` gives.
const RIGHTS: u32 = 0x00f0_ff00;
/// Bit of the upper descriptor half that makes the limit count pages.
const GRANULAR: u32 = 1 << 23;
/// Bits of a table base that a 16-bit load gives.
const NARROW_BASE: u32 = 0x00ff_ffff;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn system(&mut self) -> Checked<()> {
        let field = self.field();
        match (self.instruction.map, self.instruction.opcode) {
            (Map::One, 0x63) => self.adjust_level()?,
            (Map::Two, 0x00) => self.selector_group(field)?,
            (Map::Two, 0x01) => self.table_group(field)?,
            (Map::Two, opcode @ (0x02 | 0x03)) => self.inspect(opcode == 0x03)?,
            (Map::Two, 0x06) => {
                self.privileged()?;
                self.registers.cr0 &= !CR0_TS;
            }
            (Map::Two, 0x20) => {
                self.privileged()?;
                let value = *control(self.registers, field)?;
                let dst = self.place(Width::Dword, Intent::Write)?;
                self.store(dst, value, Width::Dword);
            }
            (Map::Two, 0x22) => self.load_control(field)?,
            (Map::Two, opcode @ (0x21 | 0x23)) => self.move_debug(field, opcode == 0x23)?,
            (Map::Two, opcode @ (0x24 | 0x26)) => self.move_test(field, opcode == 0x26)?,
            _ => return Err(UNKNOWN),
        }
        self.advance();
        Ok(())
    }

    fn privileged(&self) -> Checked<()> {
        require(self.registers.cpl() == 0)
    }

    /// Refuse an instruction that only protected mode has.
    fn protected_only(&self) -> Checked<()> {
        if self.registers.mode() == Mode::Protected {
            return Ok(());
        }
        Err(Fault::new(Exception::InvalidOpcode).into())
    }

    fn word_operand(&mut self) -> Checked<u16> {
        let source = self.place(Width::Word, Intent::Read)?;
        Ok(self.load(source, Width::Word) as u16)
    }

    fn store_word(&mut self, value: u16) -> Checked<()> {
        let dst = self.place(Width::Word, Intent::Write)?;
        self.store(dst, value.into(), Width::Word);
        Ok(())
    }

    fn adjust_level(&mut self) -> Checked<()> {
        self.protected_only()?;
        let source = self.place(Width::Word, Intent::Read)?;
        let old = self.load(source, Width::Word);
        let level = self.registers.general(self.field(), Width::Word) & 3;
        let raise = old & 3 < level;
        if raise {
            let dst = self.place(Width::Word, Intent::Write)?;
            self.store(dst, old & !3 | level, Width::Word);
        }
        self.set_zero(raise);
        Ok(())
    }

    fn set_zero(&mut self, on: bool) {
        let r = &mut *self.registers;
        r.eflags = if on { r.eflags | ZF } else { r.eflags & !ZF };
    }

    /// `SLDT`, `STR`, `LLDT`, `LTR`, `VERR`, `VERW`.
    fn selector_group(&mut self, field: u8) -> Checked<()> {
        self.protected_only()?;
        match field {
            0 => self.store_word(self.registers.ldtr.selector),
            1 => self.store_word(self.registers.tr.selector),
            2 | 3 => {
                self.privileged()?;
                let selector = Selector(self.word_operand()?);
                if field == 2 {
                    self.load_local_table(selector)
                } else {
                    self.tables(|this| this.load_task(selector))
                }
            }
            4 | 5 => {
                let selector = Selector(self.word_operand()?);
                let accepts = |kind| match kind {
                    Kind::Data { writable, .. } => field == 4 || writable,
                    Kind::Code { readable, .. } => field == 4 && readable,
                    _ => false,
                };
                let found = self.look_up(selector, accepts)?;
                self.set_zero(found.is_some());
                Ok(())
            }
            _ => Err(UNKNOWN),
        }
    }

    /// Load `LDTR`.
    pub(super) fn load_local_table(&mut self, selector: Selector) -> Checked<()> {
        if selector.is_null() {
            let table = &mut self.registers.ldtr;
            table.selector = selector.0;
            table.access = 0;
            return Ok(());
        }
        let descriptor = self
            .tables(|this| this.global(selector))?
            .filter(|(_, descriptor)| descriptor.kind() == Kind::Ldt);
        let (_, descriptor) = present(descriptor, selector)?;
        self.registers.ldtr = descriptor.segment(selector);
        #[cfg(feature = "census")]
        self.port.note(|| Note::Segment(descriptor));
        Ok(())
    }

    fn load_task(&mut self, selector: Selector) -> Checked<()> {
        let task = self
            .global(selector)?
            .filter(|(_, descriptor)| matches!(descriptor.kind(), Kind::Tss { busy: false, .. }));
        let task = present(task, selector)?;
        self.registers.tr = self.mark(task, selector, BUSY)?;
        #[cfg(feature = "census")]
        self.port.note(|| Note::Segment(task.1));
        Ok(())
    }

    /// Entry of the global table. The null selector has none.
    pub(super) fn global(&mut self, selector: Selector) -> Checked<Option<(u32, Descriptor)>> {
        if selector.is_null() || selector.local() {
            return Ok(None);
        }
        self.descriptor(selector)
    }

    /// The descriptor of a selector that the running code could use, if its
    /// kind is accepted.
    fn look_up(
        &mut self,
        selector: Selector,
        accepts: impl FnOnce(Kind) -> bool,
    ) -> Checked<Option<Descriptor>> {
        if selector.is_null() {
            return Ok(None);
        }
        self.tables(|this| {
            let Some((entry, descriptor)) = this.descriptor(selector)? else {
                return Ok(None);
            };
            let kind = descriptor.kind();
            if !accepts(kind) || !this.visible(selector, descriptor) {
                return Ok(None);
            }
            if matches!(kind, Kind::Data { .. } | Kind::Code { .. }) {
                this.mark((entry, descriptor), selector, ACCESSED)?;
            }
            Ok(Some(descriptor))
        })
    }

    /// `LAR` and `LSL`.
    fn inspect(&mut self, limit: bool) -> Checked<()> {
        self.protected_only()?;
        let selector = Selector(self.word_operand()?);
        let accepts = |kind| match kind {
            Kind::Reserved => false,
            Kind::Data { .. } | Kind::Code { .. } | Kind::Ldt | Kind::Tss { .. } => true,
            _ => !limit,
        };
        let found = self.look_up(selector, accepts)?;
        self.set_zero(found.is_some());
        if let Some(descriptor) = found {
            if limit && descriptor.high & GRANULAR != 0 {
                self.case = Case::Pages;
            }
            let value = if limit {
                descriptor.limit()
            } else {
                descriptor.high & RIGHTS
            };
            let width = self.operand();
            self.registers.set_general(self.field(), width, value);
        }
        Ok(())
    }

    /// `SGDT`, `SIDT`, `LGDT`, `LIDT`, `SMSW`, `LMSW`.
    fn table_group(&mut self, field: u8) -> Checked<()> {
        match field {
            0 => self.store_table(self.registers.gdtr),
            1 => self.store_table(self.registers.idtr),
            2 | 3 => {
                self.privileged()?;
                let (limit, base) = self.load_pair(Width::Word, Width::Dword)?;
                let mask = if self.instruction.operand32 {
                    u32::MAX
                } else {
                    NARROW_BASE
                };
                let table = TableRegister {
                    base: base & mask,
                    limit: limit as u16,
                };
                if field == 2 {
                    self.registers.gdtr = table;
                } else {
                    self.registers.idtr = table;
                }
                Ok(())
            }
            4 => {
                let dst = self.place(Width::Word, Intent::Write)?;
                let width = match dst {
                    Target::Register(_) => self.operand(),
                    Target::Memory { .. } => Width::Word,
                };
                self.store(dst, self.registers.cr0, width);
                Ok(())
            }
            6 => {
                self.privileged()?;
                let value = u32::from(self.word_operand()?);
                let cr0 = &mut self.registers.cr0;
                *cr0 = *cr0 & !STATUS_WORD | value & (STATUS_WORD | CR0_PE);
                Ok(())
            }
            _ => Err(UNKNOWN),
        }
    }

    fn store_table(&mut self, table: TableRegister) -> Checked<()> {
        let (seg, limit, base) = self.pair(Width::Word)?;
        let limit = self.locate(seg, limit, Width::Word, Intent::Write)?;
        let base = self.locate(seg, base, Width::Dword, Intent::Write)?;
        self.store(limit, table.limit.into(), Width::Word);
        self.store(base, table.base, Width::Dword);
        Ok(())
    }

    fn load_control(&mut self, field: u8) -> Checked<()> {
        self.privileged()?;
        let source = self.place(Width::Dword, Intent::Read)?;
        let mut value = self.load(source, Width::Dword);
        match field {
            0 => {
                value &= CR0_WRITABLE;
                require(value & CR0_PG == 0 || value & CR0_PE != 0)?;
            }
            3 => {
                value &= !0xfff;
                self.tlb.flush();
            }
            _ => {}
        }
        *control(self.registers, field)? = value;
        Ok(())
    }

    fn move_debug(&mut self, field: u8, load: bool) -> Checked<()> {
        self.privileged()?;
        if self.registers.dr7 & DR7_GD != 0 && !self.registers.flag(RF) {
            return Err(Fault::new(Exception::Debug).into());
        }
        if load {
            let source = self.place(Width::Dword, Intent::Read)?;
            let value = self.load(source, Width::Dword);
            let (register, defined) = debug(self.registers, field);
            *register = value & defined;
        } else {
            let dst = self.place(Width::Dword, Intent::Write)?;
            let value = *debug(self.registers, field).0;
            self.store(dst, value, Width::Dword);
        }
        Ok(())
    }

    fn move_test(&mut self, field: u8, load: bool) -> Checked<()> {
        self.privileged()?;
        if !matches!(field, 6 | 7) {
            return Err(UNKNOWN);
        }
        let command = field == 6;
        if load {
            let source = self.place(Width::Dword, Intent::Read)?;
            let value = self.load(source, Width::Dword);
            let r = &mut *self.registers;
            if command {
                (r.tr6, r.tr7) = self.tlb.test(value, r.tr7);
            } else {
                r.tr7 = value & TEST_DATA;
            }
        } else {
            let dst = self.place(Width::Dword, Intent::Write)?;
            let r = &self.registers;
            let value = if command { r.tr6 } else { r.tr7 };
            self.store(dst, value, Width::Dword);
        }
        Ok(())
    }
}

/// Debug register of a `ModRM` field, with its defined bits.
fn debug(registers: &mut Registers, field: u8) -> (&mut u32, u32) {
    match field {
        0..=3 => (&mut registers.breakpoint[usize::from(field)], u32::MAX),
        4 | 6 => (&mut registers.dr6, DR6_DEFINED),
        _ => (&mut registers.dr7, DR7_DEFINED),
    }
}

/// Control register of a `ModRM` field.
fn control(registers: &mut Registers, field: u8) -> Checked<&mut u32> {
    match field {
        0 => Ok(&mut registers.cr0),
        2 => Ok(&mut registers.cr2),
        3 => Ok(&mut registers.cr3),
        _ => Err(UNKNOWN),
    }
}

/// The last two checks of a system segment: its entry and kind were right, and
/// it is present.
fn present(entry: Option<(u32, Descriptor)>, selector: Selector) -> Checked<(u32, Descriptor)> {
    let entry = entry.ok_or(names(Exception::GeneralProtection, selector))?;
    if entry.1.present() {
        return Ok(entry);
    }
    Err(names(Exception::NotPresent, selector))
}

#[cfg(test)]
mod tests;
