// SPDX-License-Identifier: MPL-2.0
//! Switch to another task: `JMP` and `CALL` to a task gate or a task state
//! segment, an interrupt or exception through a task gate, and `IRET` with
//! `NT` set.
//!
//! The table in the crate header has the order of the checks and the error
//! codes in one place, with the cases for which the manual contradicts itself
//! (U-4723).
//!
//! 1. **Before the commit point** \[1, 7.5 and the listings of `CALL`, `JMP`,
//!    `INT` and `IRET`]: the selector of the new task must name the global
//!    table and an available task state segment, or a busy one for `IRET`. The
//!    segment must be present and hold the fixed part of its format. A fault
//!    here belongs to the old task and changes none of its registers.
//! 2. **Old task state segment** (`inferred`, U-4735): one that is not loaded
//!    or too short raises exception 10 with its own selector.
//! 3. **Pages** (`inferred`, U-4735): all pages that the switch reads or writes
//!    in both segments and for both busy bits are checked before the first
//!    write, so a page fault there belongs to the old task too. \[2, table 2.7]
//!    warns that the real processor cannot start such a switch again if only a
//!    part of the segment is absent. The checks set the accessed and dirty
//!    bits of the pages, also when a later check fails (U-4733).
//! 4. **Commit** \[1, 7.5 and table 7-2]: the state of the old task is saved in
//!    the format of its segment, with the address of the next instruction, or
//!    of the faulting one with `RF` set \[1, 12.3]. `JMP` and `IRET` clear its
//!    busy bit, and `IRET` also `NT` in the saved flags. `CALL` and interrupts
//!    keep the bit, write the link in the new segment and set `NT` in the new
//!    task. `JMP` leaves `NT` as the new segment has it \[3, table 6-2]\[4];
//!    \[1, table 7-2] says that it clears the bit, and a nested task that is
//!    resumed so could then not return (U-4735). The switch sets `TS` in `CR0`
//!    and clears the local breakpoint enables in `DR7` \[1, 12.2.2].
//! 5. **New state** \[1, 7.5]: every register is loaded before any selector is
//!    checked. A segment register whose check has not passed yet is unusable.
//!    The level is the `RPL` of `CS`, or 3 with `VM` set. `CR3` is loaded from
//!    a 32-bit segment, only with paging on \[1, 7.1], and the translation cache
//!    is flushed if the value is another one \[1, 5.2.5].
//! 6. **16-bit format** (U-4735): the upper halves of the general registers
//!    become `FFFFh` (`single-source ([4])`), those of `EIP` and the flags 0,
//!    and `FS` and `GS` become null. In the 32-bit format a selector is saved
//!    as a doubleword with an upper half of 0 (`inferred`).
//! 7. **After the commit point** \[1, 7.5]: the local table, then `CS`, `SS`,
//!    `DS`, `ES`, `FS` and `GS`, then the push of an error code, then `EIP`
//!    against the limit of `CS`. A fault belongs to the new task, before its
//!    first instruction. The checks are those of a normal load, with exception
//!    10 in place of 13, but an absent segment is found before a wrong
//!    privilege level \[1, table 7-1]. With `VM` set the segments load as in virtual 8086
//!    mode; the local table is still checked.
//! 8. **Error code** \[1, `INT`]: pushed on the stack of the new task, in the
//!    width of its segment (`inferred` for the width).
//! 9. **T bit** \[1, 12.3.1.5]: the debug trap comes before the first
//!    instruction of the new task. A switch that faults after the commit point
//!    loses it (`inferred`, U-4735).
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.
//! \[3] Intel, *IA-32 Software Developer's Manual*, volume 3, 253668-017.
//! \[4] `barotto/test386.asm` at revision `cfd052d`, stage 22h, run as a
//! program.

use top_x86::Width;

use super::far::{check, width};
use super::segment::{names, with_external};
use super::system::BUSY;
use super::{Checked, Effect, Execution, Exit};
use crate::access::{Fault, Span};
use crate::bus::{Bus, Purpose};
#[cfg(feature = "census")]
use crate::census::{Far, Note};
use crate::descriptor::{Descriptor, Kind, Selector};
use crate::exception::Exception;
use crate::paging::Access;
use crate::regs::{
    CR0_PG, CR0_TS, DR7_LOCAL, FLAGS_DEFINED, FLAGS_ONES, Mode, NT, Seg, Segment, VM,
};
use crate::timing::{Case, Task};

/// What switches the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    Jump,
    Call,
    Interrupt,
    Return,
}

/// A switch with what the old task leaves behind.
#[derive(Clone, Copy, Debug)]
pub(super) struct Switch {
    pub(super) cause: Cause,
    /// `EIP` at which the old task goes on.
    pub(super) next: u32,
    /// Flags to set in the saved image.
    pub(super) flags: u32,
    /// Error code for the new task.
    pub(super) error: Option<u16>,
    /// The program did not cause it.
    pub(super) external: bool,
}

impl Switch {
    /// A switch by an instruction.
    pub(super) const fn new(cause: Cause, next: u32) -> Self {
        Self {
            cause,
            next,
            flags: 0,
            error: None,
            external: false,
        }
    }
}

impl Cause {
    /// Exception for a gate or a task state segment that may not be used.
    pub(super) const fn refusal(self) -> Exception {
        match self {
            Self::Jump => Exception::GeneralProtection,
            _ => Exception::InvalidTss,
        }
    }

    /// The new task returns to the old one with `IRET`.
    const fn nests(self) -> bool {
        matches!(self, Self::Call | Self::Interrupt)
    }
}

/// Offsets in a 32-bit task state segment.
const CR3: u32 = 0x1c;
const TRAP: u32 = 0x64;

/// Slots of the saved state: `EIP`, the flags, the general registers, and six
/// segment registers. The local table follows them.
const SLOTS: usize = 17;
const FLAGS: usize = 1;
const GENERAL: usize = 2;
const SEGMENTS: usize = 10;

/// The saved state in a task state segment: consecutive slots of one size, in
/// the order of the register file. The 16-bit format has no `FS` and `GS`.
#[derive(Clone, Copy)]
struct Layout {
    wide: bool,
    first: u32,
    segments: usize,
    /// Lowest limit with which the processor uses the segment.
    limit: u32,
}

impl Layout {
    /// Layout of a task state segment that is long enough.
    fn of(task: &Segment) -> Option<Self> {
        let Kind::Tss { wide, .. } = task.kind() else {
            return None;
        };
        let layout = if wide {
            Self {
                wide,
                first: 0x20,
                segments: 6,
                limit: 0x67,
            }
        } else {
            Self {
                wide,
                first: 0x0e,
                segments: 4,
                limit: 0x2b,
            }
        };
        (task.limit >= layout.limit).then_some(layout)
    }

    /// Slot of the local table.
    const fn local(&self) -> usize {
        SEGMENTS + self.segments
    }
}

/// The checked memory of a switch.
struct Plan {
    task: Segment,
    old: Layout,
    new: Layout,
    saved: [Span; SLOTS],
    state: [Span; SLOTS],
    /// Link in the new segment, if the cause writes it.
    link: Option<Span>,
    /// Access byte of the old descriptor, if its busy bit changes.
    old_busy: Option<Span>,
    /// Access byte of the new descriptor, if its busy bit changes.
    new_busy: Option<Span>,
    page_table: Option<Span>,
    trap: Option<Span>,
}

const READ: bool = false;
const WRITE: bool = true;

impl<B: Bus> Execution<'_, '_, B> {
    /// Switch to the task that a gate or a link names.
    pub(super) fn switch_task(&mut self, selector: Selector, switch: &Switch) -> Checked<()> {
        let entry = self.tables(|this| this.global(selector))?;
        self.switch_to(entry, selector, switch)
    }

    /// `IRET` with `NT` set.
    pub(super) fn task_return(&mut self) -> Checked<()> {
        let task = self.registers.tr;
        if Layout::of(&task).is_none() {
            return Err(names(Exception::InvalidTss, Selector(task.selector)));
        }
        let link = Selector(self.read_system(task.base, Width::Word)? as u16);
        self.switch_task(link, &Switch::new(Cause::Return, self.following()))
    }

    /// Switch to the task of a table entry, if the selector has one in the
    /// global table.
    pub(super) fn switch_to(
        &mut self,
        entry: Option<(u32, Descriptor)>,
        selector: Selector,
        switch: &Switch,
    ) -> Checked<()> {
        #[cfg(feature = "census")]
        let level = self.registers.cpl();
        let external = |exit| with_external(exit, switch.external);
        let plan = self.plan(entry, selector, switch.cause).map_err(external)?;
        let from = self.kind(plan.old.wide);
        let local = self.commit(&plan, switch);
        self.case = Case::Switch(from, self.kind(plan.new.wide));
        #[cfg(feature = "census")]
        if let Some((_, descriptor)) = entry {
            let kind = match switch.cause {
                Cause::Jump => Far::TaskJump,
                Cause::Call => Far::TaskCall,
                Cause::Interrupt => Far::TaskInterrupt,
                Cause::Return => Far::TaskReturn,
            };
            let changed = level != self.registers.cpl();
            self.port.note(|| Note::Far(kind, changed));
            self.port.note(|| Note::Segment(descriptor));
        }
        self.load_segments(local).map_err(external)?;
        self.arrive(&plan, switch)
    }

    /// The kind of the current task, by the format of its segment.
    fn kind(&self, wide: bool) -> Task {
        match self.registers.mode() {
            Mode::Virtual8086 => Task::Virtual,
            _ if wide => Task::Wide,
            _ => Task::Narrow,
        }
    }

    /// Every check that belongs to the old task.
    fn plan(
        &mut self,
        entry: Option<(u32, Descriptor)>,
        selector: Selector,
        cause: Cause,
    ) -> Checked<Plan> {
        let returns = cause == Cause::Return;
        let (address, descriptor) = entry
            .filter(|(_, d)| matches!(d.kind(), Kind::Tss { busy, .. } if busy == returns))
            .ok_or(names(cause.refusal(), selector))?;
        check(descriptor.present(), Exception::NotPresent, selector)?;
        let mut task = descriptor.segment(selector);
        let invalid = |selector| names(Exception::InvalidTss, selector);
        let new = Layout::of(&task).ok_or(invalid(selector))?;
        let from = self.registers.tr;
        let old = Layout::of(&from).ok_or(invalid(Selector(from.selector)))?;

        // The slot of the local table is only read.
        let saved = self.state(&from, &old, old.local(), WRITE)?;
        let state = self.state(&task, &new, new.local() + 1, READ)?;
        let table = self.registers.gdtr.base;
        let from = table.wrapping_add(Selector(from.selector).offset().into());
        let mut written =
            |used: bool, at, size| used.then(|| self.field_at(at, size, WRITE)).transpose();
        let link = written(cause.nests(), task.base, Width::Word)?;
        let old_busy = written(!cause.nests(), from.wrapping_add(5), Width::Byte)?;
        let new_busy = written(!returns, address.wrapping_add(5), Width::Byte)?;
        let paging = self.registers.cr0 & CR0_PG != 0;
        let mut wide = |used: bool, offset, size| {
            (new.wide && used)
                .then(|| self.field_at(task.base.wrapping_add(offset), size, READ))
                .transpose()
        };
        let page_table = wide(paging, CR3, Width::Dword)?;
        let trap = wide(true, TRAP, Width::Word)?;
        task.access |= BUSY;
        Ok(Plan {
            task,
            old,
            new,
            saved,
            state,
            link,
            old_busy,
            new_busy,
            page_table,
            trap,
        })
    }

    /// Check the pages of the first `count` slots of the saved state of a task.
    fn state(
        &mut self,
        task: &Segment,
        layout: &Layout,
        count: usize,
        write: bool,
    ) -> Checked<[Span; SLOTS]> {
        let size = width(layout.wide);
        let mut slots = [Span::from(0); SLOTS];
        let mut at = task.base.wrapping_add(layout.first);
        for slot in &mut slots[..count] {
            *slot = self.field_at(at, size, write)?;
            at = at.wrapping_add(size.bytes());
        }
        Ok(slots)
    }

    /// Check the pages of a field that the processor uses by itself.
    fn field_at(&mut self, linear: u32, size: Width, write: bool) -> Checked<Span> {
        self.span(linear, size, Access { write, user: false })
    }

    /// Save the old state and load the new one, but for the segments. Returns
    /// the selector of the local table.
    fn commit(&mut self, plan: &Plan, switch: &Switch) -> Selector {
        let &Plan { old, new, .. } = plan;
        let cause = switch.cause;
        let before = *self.registers;
        let mut values = [0; SLOTS];
        values[0] = switch.next;
        values[FLAGS] = before.eflags | switch.flags;
        if cause == Cause::Return {
            values[FLAGS] &= !NT;
        }
        values[GENERAL..SEGMENTS].copy_from_slice(&before.gpr);
        for (value, segment) in values[SEGMENTS..].iter_mut().zip(before.seg) {
            *value = segment.selector.into();
        }
        for (slot, value) in plan.saved.iter().zip(&values[..old.local()]) {
            self.port
                .write(*slot, *value, width(old.wide), Purpose::System);
        }
        if let Some(at) = plan.link {
            let link = before.tr.selector.into();
            self.port.write(at, link, Width::Word, Purpose::System);
        }
        if let Some(at) = plan.old_busy {
            self.tables(|this| {
                let access = this.port.read(at, Width::Byte, Purpose::System);
                let access = access & !u32::from(BUSY);
                this.port.write(at, access, Width::Byte, Purpose::System);
            });
        }
        if let Some(at) = plan.new_busy {
            let access = plan.task.access.into();
            self.tables(|this| {
                this.port.write(at, access, Width::Byte, Purpose::System);
            });
        }

        for (slot, value) in plan.state.iter().zip(&mut values).take(new.local() + 1) {
            *value = self.port.read(*slot, width(new.wide), Purpose::System);
        }
        let mut field =
            |span: Option<Span>, size| span.map(|span| self.port.read(span, size, Purpose::System));
        let page_table = field(plan.page_table, Width::Dword).map(|value| value & !0xfff);
        let trap = field(plan.trap, Width::Word).is_some_and(|word| word & 1 != 0);

        let r = &mut *self.registers;
        if let Some(value) = page_table.filter(|value| *value != r.cr3) {
            r.cr3 = value;
            self.tlb.flush();
        }
        r.tr = plan.task;
        r.cr0 |= CR0_TS;
        r.dr7 &= !DR7_LOCAL;
        r.eip = values[0];
        r.eflags = values[FLAGS] & FLAGS_DEFINED | FLAGS_ONES;
        if matches!(cause, Cause::Call | Cause::Interrupt) {
            r.eflags |= NT;
        }
        for (index, value) in values[GENERAL..SEGMENTS].iter().enumerate() {
            r.gpr[index] = if new.wide {
                *value
            } else {
                0xffff_0000 | *value
            };
        }
        let unusable = |selector| Segment {
            selector,
            ..Segment::default()
        };
        r.seg = [Segment::default(); 6];
        for (segment, value) in r.seg.iter_mut().zip(&values[SEGMENTS..new.local()]) {
            *segment = unusable(*value as u16);
        }
        let local = Selector(values[new.local()] as u16);
        r.ldtr = unusable(local.0);
        r.level = if r.eflags & VM != 0 {
            3
        } else {
            Selector(r.seg[Seg::Cs as usize].selector).rpl()
        };
        self.effect = Effect::TaskSwitch {
            trap,
            returned: cause == Cause::Return,
        };
        local
    }

    /// Load the hidden parts of the local table and of the segments.
    fn load_segments(&mut self, local: Selector) -> Checked<()> {
        let invalid = |exit, absent| match exit {
            Exit::Fault(Fault { exception, code })
                if exception == Exception::GeneralProtection || Some(exception) == absent =>
            {
                Exit::Fault(Fault {
                    exception: Exception::InvalidTss,
                    code,
                })
            }
            other => other,
        };
        self.load_local_table(local)
            .map_err(|exit| invalid(exit, Some(Exception::NotPresent)))?;
        for seg in [Seg::Cs, Seg::Ss, Seg::Ds, Seg::Es, Seg::Fs, Seg::Gs] {
            let selector = self.registers.seg[seg as usize].selector;
            let segment = if seg == Seg::Cs && self.registers.eflags & VM == 0 {
                self.task_code(Selector(selector))
            } else {
                self.segment(seg, selector)
            };
            self.registers.seg[seg as usize] = segment.map_err(|exit| invalid(exit, None))?;
        }
        Ok(())
    }

    /// Code segment of the new task, whose level is that of the selector.
    fn task_code(&mut self, selector: Selector) -> Checked<Segment> {
        let code = self.far_entry(selector)?;
        let level = selector.rpl();
        let dpl = code.descriptor.dpl();
        let Kind::Code { conforming, .. } = code.descriptor.kind() else {
            return Err(names(Exception::InvalidTss, selector));
        };
        let present = code.descriptor.present();
        check(present, Exception::NotPresent, selector)?;
        let allowed = dpl == level || conforming && dpl < level;
        check(allowed, Exception::InvalidTss, selector)?;
        self.accept(code, level)
    }

    /// Push the error code and check where the new task starts.
    fn arrive(&mut self, plan: &Plan, switch: &Switch) -> Checked<()> {
        let size = width(plan.new.wide);
        if let Some(code) = switch.error {
            let (slot, pointer) = self.push_slot(self.stack_pointer(), size)?;
            self.store(slot, code.into(), size);
            self.set_stack_pointer(pointer);
        }
        let r = &self.registers;
        if r.eip > r.seg[Seg::Cs as usize].limit {
            return Err(Fault::new(if switch.cause == Cause::Call {
                Exception::InvalidTss
            } else {
                Exception::GeneralProtection
            })
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
