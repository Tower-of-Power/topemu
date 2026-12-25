// SPDX-License-Identifier: MPL-2.0
//! Far jumps, calls and returns in protected mode, `IRET` without a task switch
//! included.
//!
//! The order of the checks and the error codes are those of the operation
//! listings of \[1, `CALL`, `JMP`, `RET`, `IRET`]; the table in the crate header gives
//! them in one place, with the cases for which the manual contradicts itself
//! (U-4723).
//!
//! 1. **Direct transfer**: conforming code must not be less privileged than
//!    the caller. Other code must have its level, and a selector whose `RPL`
//!    is not above it. The level does not change, and `CS` gets it as its
//!    `RPL`.
//! 2. **Call gate**: the gate must be visible to `CPL` and `RPL`. Its selector
//!    and offset replace those of the instruction, and its format, not the
//!    operand size, gives the width of the frame. The `RPL` of its selector
//!    does not count. Only `CALL` can enter a more privileged level.
//! 3. **Inner level**: the stack comes from the task state segment, in the
//!    format of that segment \[1, 7.1 and 6.3.4.1]. The frame is the old stack
//!    pointer, the parameters in their old order, and the return address. The
//!    room for all of it is checked before anything is written. A task state
//!    segment that is too short raises exception 10 with its own selector
//!    (`inferred`, U-4731).
//! 4. **Return**: the `RPL` of the popped selector is the level to return to,
//!    never a more privileged one. An outer level has its stack pointer above
//!    the parameters; the operand of `RET` releases them on both stacks. Data
//!    segments that the outer level may not use become null; the test looks at
//!    the loaded segment, not at the table again (`inferred`). The slot of the
//!    offset is checked before the selector, although the listing of `RET` has
//!    it later: only an expand-down stack can show the difference.
//!    `IRET` has the flags after the selector and checks their slot with the
//!    other two. The old level decides which of the flags it may change.
//!    Conforming code of any level up to the new one can go on, as in the
//!    listing of `RET`. That of `IRET` wants a `DPL` above `CPL` for an outer
//!    level, with which conforming code of level 0 that was interrupted at level
//!    3 could not go on (`inferred`, U-4732).
//! 5. **Stack pointer**: a stack switch loads `SP` or `ESP` by the B bit of the
//!    new stack segment; the upper half stays for `SP` (`inferred`, U-4731).
//!    With a 16-bit stack a frame wraps between slots at 64 KiB, as single
//!    pushes and pops do (`inferred`, U-4731).
//! 6. **Commit**: every check comes before the first write. The pages of the
//!    new frame come last among them, behind the limit of the new code segment.
//!    Then the accessed bits change, then the stack, then the registers. The
//!    parameters are all read before the first write. This order is `inferred`.
//!    An access to a table or to the inner stack has the page rights of level 0
//!    \[1, 6.4.3].
//!
//! 7. **Return to virtual 8086 mode** \[1, 15.3 and `IRET`]\[2, 4.5]: a 32-bit
//!    `IRET` at level 0 whose flags have `VM` set. Behind the flags it pops
//!    `ESP`, `SS`, `ES`, `DS`, `FS` and `GS`, and all six slots are checked
//!    before the first of them is read (`inferred`). The segments load as in
//!    \[2]; the listing of \[1] also examines a descriptor of `CS`, which
//!    such a selector does not have. An `EIP` above `FFFFh` raises exception 13
//!    with code 0. At another level `VM` in the image has no effect.
//!
//! Task gates and task state segments as targets go on in `task.rs`, behind the
//! check of their level.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.

use top_x86::Width;

use super::segment::{ACCESSED, names};
use super::task::{Cause, Switch};
use super::{Checked, Execution, Exit, Target, require};
use crate::access::{Fault, Intent};
use crate::bus::Bus;
#[cfg(feature = "census")]
use crate::census::{Far, Note};
use crate::descriptor::{Descriptor, Kind, Selector};
use crate::exception::Exception;
use crate::regs::{Seg, Segment, VIRTUAL_ACCESS, VM, gpr};
use crate::timing::Case;

/// A table entry that has passed its checks, with the selector to load.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    selector: Selector,
    address: u32,
    pub(super) descriptor: Descriptor,
}

/// Slots of the largest frame: that of a call gate with 31 parameters.
const SLOTS: usize = 31 + 4;

/// Refuse a selector unless its descriptor passes a check.
pub(super) fn check(passed: bool, exception: Exception, selector: Selector) -> Checked<()> {
    if passed {
        return Ok(());
    }
    Err(names(exception, selector))
}

/// Refuse an offset beyond the limit of the new code segment.
pub(super) fn enter(code: &Entry, offset: u32) -> Checked<()> {
    super::require(offset <= code.descriptor.limit())
}

pub(super) const fn width(wide: bool) -> Width {
    if wide { Width::Dword } else { Width::Word }
}

/// Stack that is not in `SS` yet.
pub(super) struct Stack {
    pub(super) segment: Segment,
    pub(super) pointer: u32,
}

impl Stack {
    /// Stack in a segment that has passed its checks.
    pub(super) fn new(entry: &Entry, pointer: u32) -> Self {
        Self {
            segment: entry.descriptor.segment(entry.selector),
            pointer,
        }
    }

    /// Check the room of the next push, as `Registers::push_slot` does. Returns
    /// the linear address of its slot.
    pub(super) fn push_slot(&mut self, width: Width) -> Checked<u32> {
        let mask = if self.segment.big { u32::MAX } else { 0xffff };
        self.pointer = self.pointer.wrapping_sub(width.bytes()) & mask;
        if !self.segment.contains(self.pointer, width.bytes()) {
            return Err(Fault::new(Exception::Stack).into());
        }
        Ok(self.segment.base.wrapping_add(self.pointer))
    }
}

impl<B: Bus> Execution<'_, '_, B> {
    /// `JMP` or `CALL` to a selector and offset.
    pub(super) fn far_transfer(&mut self, offset: u32, selector: u16, call: bool) -> Checked<()> {
        let selector = Selector(selector);
        let level = self.registers.cpl();
        let entry = self.far_entry(selector)?;
        let descriptor = entry.descriptor;
        match descriptor.kind() {
            Kind::Code { conforming, .. } => {
                let allowed = if conforming {
                    descriptor.dpl() <= level
                } else {
                    selector.rpl() <= level && descriptor.dpl() == level
                };
                check(allowed, Exception::GeneralProtection, selector)?;
                check(descriptor.present(), Exception::NotPresent, selector)?;
                let size = self.operand();
                self.same_level(entry, offset & size.mask(), size, call)?;
                #[cfg(feature = "census")]
                self.port
                    .note(|| Note::Far(if call { Far::Call } else { Far::Jump }, false));
                Ok(())
            }
            Kind::CallGate { wide } => {
                let visible = self.visible(selector, descriptor);
                check(visible, Exception::GeneralProtection, selector)?;
                check(descriptor.present(), Exception::NotPresent, selector)?;
                let gate = descriptor.gate();
                let code = self.far_entry(gate.selector)?;
                let target = code.descriptor;
                let inner = target.dpl() < level;
                let (allowed, inner) = match target.kind() {
                    Kind::Code { conforming, .. } => (
                        target.dpl() <= level && (call || conforming || !inner),
                        inner && !conforming,
                    ),
                    _ => (false, false),
                };
                check(allowed, Exception::GeneralProtection, gate.selector)?;
                check(target.present(), Exception::NotPresent, gate.selector)?;
                if inner {
                    self.units = gate.parameters.into();
                    self.case = if gate.parameters == 0 {
                        Case::InnerGate
                    } else {
                        Case::InnerCopy
                    };
                    self.inner_level(code, gate.offset, width(wide), gate.parameters)
                } else {
                    self.case = Case::SameGate;
                    self.same_level(code, gate.offset, width(wide), call)
                }?;
                #[cfg(feature = "census")]
                self.port.note(|| Note::Far(Far::CallGate, inner));
                Ok(())
            }
            Kind::TaskGate => {
                let switch = self.task_transfer(selector, descriptor, call)?;
                check(descriptor.present(), Exception::NotPresent, selector)?;
                self.switch_task(descriptor.gate().selector, &switch)
            }
            Kind::Tss { .. } => {
                let switch = self.task_transfer(selector, descriptor, call)?;
                let task = (!selector.local()).then_some((entry.address, descriptor));
                self.switch_to(task, selector, &switch)
            }
            _ => Err(names(Exception::GeneralProtection, selector)),
        }
    }

    /// Check the level of a task gate or a task state segment.
    fn task_transfer(
        &self,
        selector: Selector,
        descriptor: Descriptor,
        call: bool,
    ) -> Checked<Switch> {
        let cause = if call { Cause::Call } else { Cause::Jump };
        let visible = self.visible(selector, descriptor);
        check(visible, cause.refusal(), selector)?;
        Ok(Switch::new(cause, self.following()))
    }

    /// Table entry of a selector that must not be null.
    pub(super) fn far_entry(&mut self, selector: Selector) -> Checked<Entry> {
        let found = if selector.is_null() {
            None
        } else {
            self.tables(|this| this.descriptor(selector))?
        };
        // The error code of a null selector is 0.
        let (address, descriptor) = found.ok_or(names(Exception::GeneralProtection, selector))?;
        Ok(Entry {
            selector,
            address,
            descriptor,
        })
    }

    /// Set the accessed bit of a checked entry. Returns its segment, for code
    /// that runs or a stack that serves at `level`.
    pub(super) fn accept(&mut self, entry: Entry, level: u8) -> Checked<Segment> {
        let Entry {
            selector,
            address,
            descriptor,
        } = entry;
        let selector = Selector(selector.0 & !3 | u16::from(level));
        let segment = self.tables(|this| this.mark((address, descriptor), selector, ACCESSED))?;
        #[cfg(feature = "census")]
        self.port.note(|| Note::Segment(descriptor));
        Ok(segment)
    }

    fn same_level(&mut self, code: Entry, offset: u32, size: Width, call: bool) -> Checked<()> {
        let old = self.registers.seg[Seg::Cs as usize].selector;
        let mut stack = Stack {
            segment: self.registers.seg[Seg::Ss as usize],
            pointer: self.stack_pointer(),
        };
        let mut slots = [0; 2];
        if call {
            for slot in &mut slots {
                *slot = stack.push_slot(size)?;
            }
        }
        enter(&code, offset)?;
        let frame = if call {
            Some(self.frame(&slots, size, self.registers.cpl() == 3)?)
        } else {
            None
        };
        let segment = self.accept(code, self.registers.cpl())?;
        if let Some(frame) = frame {
            self.fill(&frame, &[old.into(), self.following()], size);
            self.set_stack_pointer(stack.pointer);
        }
        self.registers.seg[Seg::Cs as usize] = segment;
        self.registers.eip = offset;
        Ok(())
    }

    fn inner_level(
        &mut self,
        code: Entry,
        offset: u32,
        size: Width,
        parameters: u8,
    ) -> Checked<()> {
        let level = code.descriptor.dpl();
        let (entry, pointer) = self.inner_stack(level, Exception::InvalidTss)?;
        let mut stack = Stack::new(&entry, pointer);
        let count = usize::from(parameters) + 4;
        let mut slots = [0; SLOTS];
        for slot in &mut slots[..count] {
            *slot = stack.push_slot(size)?;
        }
        enter(&code, offset)?;

        // In the order of the pushes.
        let mut values = [0; SLOTS];
        let old = *self.registers;
        values[0] = old.seg[Seg::Ss as usize].selector.into();
        values[1] = old.gpr[gpr::ESP];
        let mut from = self.stack_pointer();
        // The last parameter pushed is the first above the old stack pointer.
        for value in values[2..count - 2].iter_mut().rev() {
            let slot;
            (slot, from) = self.pop_slot(from, size)?;
            *value = self.load(slot, size);
        }
        values[count - 2] = old.seg[Seg::Cs as usize].selector.into();
        values[count - 1] = self.following();
        let frame = self.frame(&slots[..count], size, false)?;
        let ss = self.accept(entry, level)?;
        let cs = self.accept(code, level)?;
        self.fill(&frame, &values[..count], size);
        self.switch_level(level, cs, ss, stack.pointer);
        self.registers.eip = offset;
        Ok(())
    }

    /// Check the pages of a frame, given the linear addresses of its slots in
    /// the order of the pushes.
    pub(super) fn frame(
        &mut self,
        slots: &[u32],
        size: Width,
        user: bool,
    ) -> Checked<[Option<Target>; SLOTS]> {
        let mut frame = [None; SLOTS];
        for (target, slot) in frame.iter_mut().zip(slots) {
            *target = Some(self.translated(*slot, size, Intent::Write, user)?);
        }
        Ok(frame)
    }

    /// Write a checked frame.
    pub(super) fn fill(&mut self, frame: &[Option<Target>], values: &[u32], size: Width) {
        for (slot, value) in frame.iter().flatten().zip(values) {
            self.store(*slot, *value, size);
        }
    }

    /// Install the code and the stack of another level.
    pub(super) fn switch_level(&mut self, level: u8, code: Segment, stack: Segment, pointer: u32) {
        let r = &mut *self.registers;
        r.level = level;
        r.seg[Seg::Cs as usize] = code;
        r.seg[Seg::Ss as usize] = stack;
        r.set_stack_pointer(pointer);
    }

    /// Read and check the stack that the task gives to an inner level. A null
    /// selector there raises `null` with code 0.
    pub(super) fn inner_stack(&mut self, level: u8, null: Exception) -> Checked<(Entry, u32)> {
        let task = self.registers.tr;
        let Kind::Tss { wide, .. } = task.kind() else {
            return Err(names(Exception::InvalidTss, Selector(task.selector)));
        };
        let size = width(wide);
        // The link comes first; each level has a pointer and a selector.
        let field = size.bytes() * (1 + 2 * u32::from(level));
        let selector_field = field + size.bytes();
        if !task.contains(field, size.bytes() + 2) {
            return Err(names(Exception::InvalidTss, Selector(task.selector)));
        }
        let at = task.base.wrapping_add(field);
        let pointer = self.read_system(at, size)?;
        let at = task.base.wrapping_add(selector_field);
        let selector = Selector(self.read_system(at, Width::Word)? as u16);
        if selector.is_null() {
            return Err(names(null, selector));
        }
        let entry = self.stack_entry(selector, level, Exception::InvalidTss)?;
        check(entry.descriptor.present(), Exception::Stack, selector)?;
        Ok((entry, pointer))
    }

    /// Table entry of the stack of another level, but for the present bit.
    /// Anything wrong raises `exception`, with code 0 for a null selector.
    fn stack_entry(
        &mut self,
        selector: Selector,
        level: u8,
        exception: Exception,
    ) -> Checked<Entry> {
        let entry = self.far_entry(selector).map_err(|exit| match exit {
            Exit::Fault(fault) if fault.exception == Exception::GeneralProtection => {
                names(exception, selector)
            }
            other => other,
        })?;
        let descriptor = entry.descriptor;
        let writable = matches!(descriptor.kind(), Kind::Data { writable: true, .. });
        let same = selector.rpl() == level && descriptor.dpl() == level;
        check(writable && same, exception, selector)?;
        Ok(entry)
    }

    /// `RET` with a selector on the stack, or `IRET` with the flags too.
    pub(super) fn far_return(&mut self, interrupt: bool) -> Checked<()> {
        let size = self.operand();
        let release = self.instruction.immediate;
        let (offset, pointer) = self.pop_slot(self.stack_pointer(), size)?;
        let (selector, mut pointer) = self.pop_slot(pointer, size)?;
        let mut flags = None;
        if interrupt {
            let (slot, after) = self.pop_slot(pointer, size)?;
            (flags, pointer) = (Some(slot), after);
        }
        let offset = self.load(offset, size);
        let selector = Selector(self.load(selector, size) as u16);
        let flags = flags.map(|slot| self.load(slot, size));
        let old_level = self.registers.cpl();
        if old_level == 0
            && let Some(image) = flags
            && image & VM != 0
        {
            return self.virtual_return(offset, selector.0, image, pointer);
        }
        let flags = flags.map(|image| self.returned_flags(image));
        let level = selector.rpl();
        check(level >= old_level, Exception::GeneralProtection, selector)?;
        let pointer = pointer.wrapping_add(release) & self.stack_mask();
        let outer = if level > old_level {
            let (sp, next) = self.pop_slot(pointer, size)?;
            let (ss, _) = self.pop_slot(next, size)?;
            Some((sp, ss))
        } else {
            None
        };

        let code = self.far_entry(selector)?;
        let descriptor = code.descriptor;
        let allowed = match descriptor.kind() {
            Kind::Code { conforming, .. } => {
                descriptor.dpl() == level || conforming && descriptor.dpl() < level
            }
            _ => false,
        };
        check(allowed, Exception::GeneralProtection, selector)?;
        check(descriptor.present(), Exception::NotPresent, selector)?;

        if let Some((sp, ss)) = outer {
            self.case = Case::Outer;
            let new_pointer = self.load(sp, size);
            let ss = Selector(self.load(ss, size) as u16);
            let stack = self.stack_entry(ss, level, Exception::GeneralProtection)?;
            check(stack.descriptor.present(), Exception::NotPresent, ss)?;
            enter(&code, offset)?;
            let ss = self.accept(stack, level)?;
            let cs = self.accept(code, level)?;
            self.switch_level(level, cs, ss, new_pointer.wrapping_add(release));
            self.drop_segments();
        } else {
            enter(&code, offset)?;
            self.registers.seg[Seg::Cs as usize] = self.accept(code, level)?;
            self.set_stack_pointer(pointer);
        }
        self.registers.eip = offset;
        if let Some(flags) = flags {
            self.registers.eflags = flags;
        }
        #[cfg(feature = "census")]
        self.port.note(|| {
            Note::Far(
                if interrupt { Far::Iret } else { Far::Ret },
                level != old_level,
            )
        });
        Ok(())
    }

    /// `IRET` to virtual 8086 mode. `pointer` is that behind the flags.
    fn virtual_return(&mut self, offset: u32, code: u16, image: u32, pointer: u32) -> Checked<()> {
        let (first, mut pointer) = self.pop_slot(pointer, Width::Dword)?;
        let mut slots = [first; 6];
        for slot in &mut slots[1..] {
            (*slot, pointer) = self.pop_slot(pointer, Width::Dword)?;
        }
        let [sp, segments @ ..] = slots;
        let sp = self.load(sp, Width::Dword);
        let segments = segments.map(|slot| self.load(slot, Width::Dword) as u16);
        let code = Segment::real(code, VIRTUAL_ACCESS);
        require(code.contains(offset, 1))?;

        self.case = Case::ToVirtual;
        let flags = self.returned_flags(image) | VM;
        let r = &mut *self.registers;
        r.eflags = flags;
        r.level = 3;
        r.eip = offset;
        r.gpr[gpr::ESP] = sp;
        r.seg[Seg::Cs as usize] = code;
        let order = [Seg::Ss, Seg::Es, Seg::Ds, Seg::Fs, Seg::Gs];
        for (seg, selector) in order.into_iter().zip(segments) {
            r.seg[seg as usize] = Segment::real(selector, VIRTUAL_ACCESS);
        }
        #[cfg(feature = "census")]
        self.port.note(|| Note::Far(Far::Iret, true));
        Ok(())
    }

    /// Make the data segments null that the new, outer level may not use.
    fn drop_segments(&mut self) {
        let level = self.registers.cpl();
        for seg in [Seg::Es, Seg::Ds, Seg::Fs, Seg::Gs] {
            let segment = &mut self.registers.seg[seg as usize];
            let guarded = matches!(
                segment.kind(),
                Kind::Data { .. }
                    | Kind::Code {
                        conforming: false,
                        ..
                    }
            );
            if guarded && segment.dpl() < level {
                segment.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests;
