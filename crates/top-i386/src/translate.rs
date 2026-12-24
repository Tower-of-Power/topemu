// SPDX-License-Identifier: MPL-2.0
//! Translation of linear addresses, with the translation cache.
//!
//! # Rules
//!
//! 1. **Cache** \[1, 10.6.1] \[2, p. 35]: 32 entries, four ways of eight sets.
//!    An entry holds the page address, the frame, the dirty bit, and the U/S
//!    and R/W bits of both table levels combined. Linear bits 12 to 14 select
//!    the set (`inferred` from the size). Each set fills its ways in turn
//!    (`inferred`, U-4733).
//! 2. **Hit**: the entry alone decides. The tables in memory do not count until
//!    a flush \[1, 5.2.5], so a page that lost its present bit or its rights
//!    stays usable. Rule 4 is the exception.
//! 3. **Miss** \[2, p. 35]: read the directory entry, then the table entry. A
//!    present directory entry gets its accessed bit even if the table entry is
//!    not present. The table entry gets its accessed bit, and its dirty bit for
//!    a write, once the access is allowed (`inferred`, U-4733). An entry whose
//!    bits are set already is not written.
//! 4. **First write to a cached page** \[1, 11.2.2]: the dirty bit must be set
//!    in memory, so the tables are read again, and what they say then counts
//!    (`inferred`, U-4733). If they refuse the write, the old entry stays and
//!    still serves reads.
//! 5. **Fault** \[1, 9.8.14]: exception 14 with the code of [`paging`], and the
//!    linear address in `CR2`. For an operand that runs into a second page,
//!    that is the first byte of the page that failed (`inferred`, U-4733). A
//!    fault adds no entry to the cache.
//! 6. **Two pages**: an operand has all its translations before its first bus
//!    cycle \[2, p. 19]. The page of its first byte comes first (`inferred`,
//!    U-4733).
//! 7. **Flush**: a write to `CR3` \[1, 5.2.5]. A change of `PG` keeps the
//!    entries (`inferred`: the manual names no other way than `CR3`, by `MOV`
//!    or by a task switch).
//! 8. **Bus**: the table accesses are ordinary cycles at physical addresses.
//!    The bus stays locked while the processor updates an entry \[2, p. 34];
//!    here that is the whole walk, and the update is one byte wide (both
//!    `inferred`).
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.

use top_state::Pod;
use top_x86::Width;

use crate::access::{Fault, Port, Span};
use crate::bus::{Bus, Purpose};
#[cfg(feature = "census")]
use crate::census::Note;
use crate::exception::Exception;
use crate::paging::{
    ACCESSED, Access, DIRTY, FRAME, USER, WRITABLE, directory_entry, permission, physical, present,
    table_entry,
};
use crate::regs::{CR0_PG, Registers};

/// Bytes of a page.
const PAGE: u32 = 0x1000;

const SETS: usize = 8;
const WAYS: usize = 4;

/// Tag bit: the entry holds a page. The attribute bits of a tag are where test
/// register 6 has them \[1, figure 10-4].
const VALID: u32 = 1 << 11;
const TAG_DIRTY: u32 = 1 << 10;
const TAG_USER: u32 = 1 << 8;
const TAG_WRITABLE: u32 = 1 << 6;

/// One way of a set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Entry {
    /// Page address and attributes.
    #[id(1)]
    tag: u32,
    /// Physical address of the page.
    #[id(2)]
    frame: u32,
}

/// The translation cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Tlb {
    #[id(1)]
    entries: [[Entry; WAYS]; SETS],
    /// The way of each set that the next miss fills.
    #[id(2)]
    next: [u8; SETS],
}

impl Tlb {
    /// A cache without entries.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: [[Entry { tag: 0, frame: 0 }; WAYS]; SETS],
            next: [0; SETS],
        }
    }

    /// Forget every translation.
    pub fn flush(&mut self) {
        for entry in self.entries.iter_mut().flatten() {
            entry.tag &= !VALID;
        }
    }

    const fn set(linear: u32) -> usize {
        (linear / PAGE) as usize % SETS
    }

    /// Way of the entry for a linear address.
    fn find(&self, linear: u32) -> Option<usize> {
        let matches = |entry: &Entry| (entry.tag ^ (linear | VALID)) & (FRAME | VALID) == 0;
        self.entries[Self::set(linear)].iter().position(matches)
    }

    /// Store a translation. The entry of the same page, if any, goes.
    fn insert(&mut self, linear: u32, entry: Entry) {
        let set = Self::set(linear);
        let way = self.find(linear).unwrap_or_else(|| {
            let next = usize::from(self.next[set]) % WAYS;
            self.next[set] = ((next + 1) % WAYS) as u8;
            next
        });
        self.entries[set][way] = entry;
    }
}

impl Default for Tlb {
    fn default() -> Self {
        Self::new()
    }
}

/// Physical place of an operand of `bytes` bytes (1 to 4). Every check of the
/// page level is done when this returns.
///
/// # Errors
///
/// Exception 14, with `CR2` set.
pub fn translate<B: Bus>(
    registers: &mut Registers,
    tlb: &mut Tlb,
    port: &mut Port<'_, B>,
    linear: u32,
    bytes: u32,
    access: Access,
) -> Result<Span, Fault> {
    if registers.cr0 & CR0_PG == 0 {
        return Ok(linear.into());
    }
    let cr3 = registers.cr3;
    let mut page = |address| {
        frame(cr3, tlb, port, address, access).map_err(|code| {
            registers.cr2 = address;
            #[cfg(feature = "census")]
            port.note(|| Note::PageFault);
            Fault {
                exception: Exception::PageFault,
                code,
            }
        })
    };
    let first = physical(page(linear)?, linear);
    if linear % PAGE + bytes <= PAGE {
        return Ok(first.into());
    }
    let second = page((linear & FRAME).wrapping_add(PAGE))?;
    Ok(Span::new(first, second))
}

/// Frame of the page of a linear address, from the cache or from the tables.
fn frame<B: Bus>(
    cr3: u32,
    tlb: &mut Tlb,
    port: &mut Port<'_, B>,
    linear: u32,
    access: Access,
) -> Result<u32, u16> {
    if let Some(way) = tlb.find(linear) {
        let Entry { tag, frame } = tlb.entries[Tlb::set(linear)][way];
        let rights = if tag & TAG_USER != 0 { USER } else { 0 }
            | if tag & TAG_WRITABLE != 0 { WRITABLE } else { 0 };
        permission(rights, rights, access)?;
        if !access.write || tag & TAG_DIRTY != 0 {
            return Ok(frame);
        }
    }
    let entry = port.locked(|port| walk(cr3, port, linear, access))?;
    tlb.insert(linear, entry);
    Ok(entry.frame)
}

/// Read both table levels and update their accessed and dirty bits.
fn walk<B: Bus>(
    cr3: u32,
    port: &mut Port<'_, B>,
    linear: u32,
    access: Access,
) -> Result<Entry, u16> {
    let mark = |port: &mut Port<'_, B>, at, entry: u32, bits| {
        if entry & bits != bits {
            port.write(at, entry | bits, Width::Byte, Purpose::System);
            #[cfg(feature = "census")]
            port.note(|| Note::PageWrite(bits & !entry));
        }
    };
    let at = directory_entry(cr3, linear);
    let directory = port.read(at, Width::Dword, Purpose::System);
    #[cfg(feature = "census")]
    if directory & crate::paging::PRESENT == 0 {
        port.note(|| Note::Walk(None));
    }
    present(directory, access)?;
    mark(port, at, directory, ACCESSED);

    let at = table_entry(directory, linear);
    let table = port.read(at, Width::Dword, Purpose::System);
    #[cfg(feature = "census")]
    port.note(|| {
        let user = (directory & table & USER) != 0;
        Note::Walk((table & crate::paging::PRESENT != 0).then_some(user))
    });
    present(table, access)?;
    permission(directory, table, access)?;
    let used = if access.write {
        ACCESSED | DIRTY
    } else {
        ACCESSED
    };
    mark(port, at, table, used);

    let both = directory & table;
    let mut tag = linear & FRAME | VALID;
    for (bit, on) in [
        (TAG_DIRTY, access.write || table & DIRTY != 0),
        (TAG_USER, both & USER != 0),
        (TAG_WRITABLE, both & WRITABLE != 0),
    ] {
        tag |= if on { bit } else { 0 };
    }
    let frame = table & FRAME;
    Ok(Entry { tag, frame })
}

#[cfg(test)]
mod tests;
