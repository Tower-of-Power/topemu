// SPDX-License-Identifier: MPL-2.0
//! Descriptor tables and segment register loads.
//!
//! 1. **Table entry** \[1, 5.1.3]: a selector names an entry of the global or
//!    the local table. The whole entry must be inside the table limit. After
//!    a null `LLDT` the local table has no entries.
//! 2. **Bus lock** \[2, table 9-1, notes g and j]: the processor keeps the bus
//!    while it accesses a descriptor. That one locked sequence covers the
//!    reads and the write of the accessed or busy bit, that both halves are
//!    always read, the lower first, and that the write is one byte wide and
//!    left out when the bit is already set, are `inferred`. A page fault in the
//!    table can end it at any access.
//! 3. **Data segments** \[1, `MOV`]: a null selector loads and makes the
//!    register unusable. The other checks, in order: table limit; a data
//!    segment or readable code; the larger of `CPL` and `RPL` not above the
//!    `DPL`, except for conforming code (all exception 13 with the selector);
//!    present (exception 11 with the selector).
//! 4. **Stack segment** \[1, `MOV`]: a null selector raises exception 13 with
//!    code 0. The other checks, in order: table limit, `RPL` equal to `CPL`,
//!    writable data segment, `DPL` equal to `CPL` (all exception 13 with the
//!    selector); present (exception 12 with the selector).
//! 5. **Accessed bit** \[1, 5.1.1]: set in the table by a load that passes
//!    every check. A null selector leaves the rest of the hidden part as it
//!    was (`inferred`); nothing can use it.
//! 6. **Virtual 8086 mode** \[1, 15.1]\[2, 4.5]: a load reads no table and
//!    cannot fault. The base is the selector times 16. The limit of `FFFFh`,
//!    the 16-bit size and the access rights of level 3 data come with every
//!    load (`inferred`), whatever the register held before.
//!
//! A task switch checks presence before the privilege levels (rule 7 of
//! `execute/task.rs`). Loads of `CS` in protected mode belong to the far transfers.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.

use top_x86::Width;

use super::{Checked, Effect, Execution, Exit, UNKNOWN};
use crate::access::Fault;
use crate::bus::Bus;
#[cfg(feature = "census")]
use crate::census::Note;
use crate::descriptor::{Descriptor, Kind, Selector};
use crate::exception::Exception;
use crate::regs::{Mode, Seg, Segment, VIRTUAL_ACCESS};

/// Accessed bit of a code or data segment, in the access byte.
pub(super) const ACCESSED: u8 = 1;

/// Offset of the access byte in a table entry.
const ACCESS_BYTE: u32 = 5;

/// Exit with an exception whose error code names a selector.
pub(super) fn names(exception: Exception, selector: Selector) -> Exit {
    Exit::Fault(Fault {
        exception,
        code: selector.error_code(),
    })
}

/// Set the external bit in the error code of an exception, for an event that
/// the program did not cause. The code of a page fault has other bits.
pub(super) fn with_external(exit: Exit, external: bool) -> Exit {
    match exit {
        Exit::Fault(Fault { exception, code }) if exception != Exception::PageFault => {
            Exit::Fault(Fault {
                exception,
                code: code | u16::from(external),
            })
        }
        other => other,
    }
}

impl<B: Bus> Execution<'_, '_, B> {
    /// Keep the bus for a sequence of descriptor accesses.
    pub(super) fn tables<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        self.port.lock(true);
        let result = work(self);
        self.port.lock(false);
        result
    }

    /// Linear address and content of the table entry that a selector names,
    /// if it is inside its table. Entry 0 of the global table counts too: the
    /// caller refuses the null selector.
    pub(super) fn descriptor(&mut self, selector: Selector) -> Checked<Option<(u32, Descriptor)>> {
        let r = &self.registers;
        let (base, limit) = if selector.local() {
            if r.ldtr.kind() != Kind::Ldt {
                return Ok(None);
            }
            (r.ldtr.base, r.ldtr.limit)
        } else {
            (r.gdtr.base, r.gdtr.limit.into())
        };
        if !selector.within(limit) {
            return Ok(None);
        }
        let entry = base.wrapping_add(selector.offset().into());
        let low = self.read_system(entry, Width::Dword)?;
        let high = entry.wrapping_add(4);
        let high = self.read_system(high, Width::Dword)?;
        Ok(Some((entry, Descriptor { low, high })))
    }

    /// Set bits in the access byte of a table entry. Returns the segment that
    /// the entry then describes.
    pub(super) fn mark(
        &mut self,
        (entry, descriptor): (u32, Descriptor),
        selector: Selector,
        bits: u8,
    ) -> Checked<Segment> {
        let mut segment = descriptor.segment(selector);
        if segment.access & bits != bits {
            segment.access |= bits;
            let at = entry.wrapping_add(ACCESS_BYTE);
            let access = segment.access.into();
            self.write_system(at, access, Width::Byte)?;
        }
        Ok(segment)
    }

    /// Whether the running code may use a descriptor through a selector.
    /// Conforming code is open to every level.
    pub(super) fn visible(&self, selector: Selector, descriptor: Descriptor) -> bool {
        matches!(
            descriptor.kind(),
            Kind::Code {
                conforming: true,
                ..
            }
        ) || self.registers.cpl().max(selector.rpl()) <= descriptor.dpl()
    }

    /// The hidden part that a load of `selector` gives. The caller installs it
    /// at its commit point.
    pub(super) fn segment(&mut self, seg: Seg, selector: u16) -> Checked<Segment> {
        match self.registers.mode() {
            Mode::Real => Ok(self.registers.real_segment(seg, selector)),
            Mode::Protected if seg != Seg::Cs => {
                self.tables(|this| this.protected_segment(seg, Selector(selector)))
            }
            Mode::Protected => Err(UNKNOWN),
            Mode::Virtual8086 => Ok(Segment::real(selector, VIRTUAL_ACCESS)),
        }
    }

    fn protected_segment(&mut self, seg: Seg, selector: Selector) -> Checked<Segment> {
        let stack = seg == Seg::Ss;
        let invalid = names(Exception::GeneralProtection, selector);
        if selector.is_null() {
            if stack {
                return Err(invalid);
            }
            let mut segment = self.registers.seg[seg as usize];
            segment.selector = selector.0;
            segment.access = 0;
            return Ok(segment);
        }
        let Some((entry, descriptor)) = self.descriptor(selector)? else {
            return Err(invalid);
        };
        let level = self.registers.cpl();
        let (suitable, permitted, absent) = if stack {
            let writable = matches!(descriptor.kind(), Kind::Data { writable: true, .. });
            let same = selector.rpl() == level && descriptor.dpl() == level;
            (writable, same, Exception::Stack)
        } else {
            let readable = matches!(
                descriptor.kind(),
                Kind::Data { .. } | Kind::Code { readable: true, .. }
            );
            (
                readable,
                self.visible(selector, descriptor),
                Exception::NotPresent,
            )
        };
        // In a new task presence comes before privilege.
        let late = matches!(self.effect, Effect::TaskSwitch { .. }) && !descriptor.present();
        if !suitable || !permitted && !late {
            return Err(invalid);
        }
        if !descriptor.present() {
            return Err(names(absent, selector));
        }
        let segment = self.mark((entry, descriptor), selector, ACCESSED)?;
        #[cfg(feature = "census")]
        self.port.note(|| Note::Segment(descriptor));
        Ok(segment)
    }
}

#[cfg(test)]
mod tests;
