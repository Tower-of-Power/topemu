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
//! 9. **Test commands** \[1, 10.6]\[3, 2.11.2]: a write to `TR6` runs one.
//!    \[1] recommends paging off, and \[3] says that only this enables the test
//!    hardware; here the commands also run with paging on (`inferred`, U-4736). With bit 0 clear it stores an entry:
//!    address, valid bit and attributes from `TR6`, frame from `TR7`. With `PL`
//!    set in `TR7` its `REP` field names the way, else the way is the next to
//!    fill. The attribute is the first bit of its pair, also in a pair of
//!    equal bits (`inferred`, U-4736).
//! 10. **Lookup**, with bit 0 set: the address and the valid bit must be equal.
//!     A pair 01b wants a clear attribute, 10b a set one, 11b takes either and
//!     00b none \[3]. One match alone is a hit: `PL` is set, and the way, the
//!     frame and the attributes come from the entry. Otherwise `PL` is clear
//!     and the other fields stay (`inferred`, U-4736).
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.
//! \[3] Intel, *Intel386 DX Microprocessor*, 231630-011.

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
/// Attributes of a tag. The complement of each is one bit below it in `TR6`.
const ATTRIBUTES: u32 = TAG_DIRTY | TAG_USER | TAG_WRITABLE;

/// `TR6`: look an entry up instead of storing one.
const TEST_LOOKUP: u32 = 1;
/// `TR6`: the bits that hold a value.
const TEST_COMMAND: u32 = FRAME | VALID | ATTRIBUTES | ATTRIBUTES >> 1 | TEST_LOOKUP;
/// `TR7`: the way is given, or the lookup was a hit (`PL`, also `HT`).
const TEST_HIT: u32 = 1 << 4;
/// `TR7`: position of the way (`REP`).
const TEST_WAY: u32 = 2;
/// `TR7`: the bits that hold a value.
pub(crate) const TEST_DATA: u32 = FRAME | TEST_HIT | 3 << TEST_WAY;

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

    /// Whether a loaded cache can be: every entry is in the set of its address
    /// or was never filled, and has no bit that an entry does not store.
    pub(crate) fn valid(&self) -> bool {
        let stored = |set, &Entry { tag, frame }: &Entry| {
            tag & !(FRAME | VALID | ATTRIBUTES) == 0
                && frame & !FRAME == 0
                && (tag == 0 || Self::set(tag) == set)
        };
        let mut sets = self.entries.iter().enumerate();
        self.next.iter().all(|&way| usize::from(way) < WAYS)
            && sets.all(|(set, ways)| ways.iter().all(|entry| stored(set, entry)))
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

    /// Frame of a page that can be read without a walk or a fault.
    pub(crate) fn peek(&self, linear: u32, user: bool) -> Option<u32> {
        let Entry { tag, frame } = self.entries[Self::set(linear)][self.find(linear)?];
        (!user || tag & TAG_USER != 0).then_some(frame)
    }

    /// Raw TLB lookup for side-effect-free debugger inspection.
    fn peek_entry(&self, linear: u32) -> Option<Entry> {
        let way = self.find(linear)?;
        Some(self.entries[Self::set(linear)][way])
    }

    /// Store a translation. The entry of the same page, if any, goes.
    fn insert(&mut self, linear: u32, entry: Entry) {
        let set = Self::set(linear);
        let way = self.find(linear).unwrap_or_else(|| self.next_way(set));
        self.entries[set][way] = entry;
    }

    /// The way of a set to fill now.
    fn next_way(&mut self, set: usize) -> usize {
        let next = usize::from(self.next[set]) % WAYS;
        self.next[set] = ((next + 1) % WAYS) as u8;
        next
    }

    /// Run a command written to `TR6`, with the value of `TR7`. Returns both
    /// registers after it.
    pub(crate) fn test(&mut self, command: u32, data: u32) -> (u32, u32) {
        let command = command & TEST_COMMAND;
        let set = Self::set(command);
        if command & TEST_LOOKUP != 0 {
            return self.look_up(command, data);
        }
        let way = if data & TEST_HIT == 0 {
            self.next_way(set)
        } else {
            (data >> TEST_WAY) as usize % WAYS
        };
        self.entries[set][way] = Entry {
            tag: command & (FRAME | VALID | ATTRIBUTES),
            frame: data & FRAME,
        };
        (command, data)
    }

    fn look_up(&self, command: u32, data: u32) -> (u32, u32) {
        // Attributes for which the pair takes a set bit, and a clear one.
        let (set, clear) = (command & ATTRIBUTES, command << 1 & ATTRIBUTES);
        let mut matches =
            self.entries[Self::set(command)]
                .iter()
                .enumerate()
                .filter(|(_, Entry { tag, .. })| {
                    let attributes = tag & ATTRIBUTES;
                    (tag ^ command) & (FRAME | VALID) == 0
                        && attributes & !set == 0
                        && !attributes & ATTRIBUTES & !clear == 0
                });
        let (Some((way, entry)), None) = (matches.next(), matches.next()) else {
            return (command, data & !TEST_HIT);
        };
        let attributes = entry.tag & ATTRIBUTES;
        (
            command & !(ATTRIBUTES | ATTRIBUTES >> 1) | attributes | (attributes ^ ATTRIBUTES) >> 1,
            entry.frame | TEST_HIT | (way as u32) << TEST_WAY,
        )
    }
}

impl Default for Tlb {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of a side-effect-free linear-to-physical translation.
#[allow(clippy::struct_excessive_bools)] // Independent page-table attribute flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeekTranslation {
    /// Translated physical address (before any bus-width masking), or `None`
    /// if the directory or table entry is not present.
    pub physical: Option<u32>,
    /// True when `CR0.PG` was set during translation.
    pub paging_enabled: bool,
    /// True when the translation came from the cached TLB without walking tables.
    pub from_tlb: bool,
    /// True when accessible at privilege level 3 (`U/S` set at both levels).
    pub user_allowed: bool,
    /// True when writable at privilege level 3 (`R/W` set at both levels).
    pub writable: bool,
    /// True when the page dirty bit is set.
    pub dirty: bool,
}

/// Translate a linear address without side effects: never modifies `tlb`,
/// never sets accessed/dirty bits in memory, and never updates `CR2`.
#[must_use]
pub fn peek_translate(
    registers: &Registers,
    tlb: &Tlb,
    linear: u32,
    read_dword: impl Fn(u32) -> u32,
) -> PeekTranslation {
    if registers.cr0 & CR0_PG == 0 {
        return PeekTranslation {
            physical: Some(linear),
            paging_enabled: false,
            from_tlb: false,
            user_allowed: true,
            writable: true,
            dirty: false,
        };
    }
    if let Some(entry) = tlb.peek_entry(linear) {
        return PeekTranslation {
            physical: Some(physical(entry.frame, linear)),
            paging_enabled: true,
            from_tlb: true,
            user_allowed: entry.tag & TAG_USER != 0,
            writable: entry.tag & TAG_WRITABLE != 0,
            dirty: entry.tag & TAG_DIRTY != 0,
        };
    }
    let directory = read_dword(directory_entry(registers.cr3, linear));
    if directory & crate::paging::PRESENT == 0 {
        return PeekTranslation {
            physical: None,
            paging_enabled: true,
            from_tlb: false,
            user_allowed: false,
            writable: false,
            dirty: false,
        };
    }
    let table = read_dword(table_entry(directory, linear));
    if table & crate::paging::PRESENT == 0 {
        return PeekTranslation {
            physical: None,
            paging_enabled: true,
            from_tlb: false,
            user_allowed: false,
            writable: false,
            dirty: false,
        };
    }
    let both = directory & table;
    PeekTranslation {
        physical: Some(physical(table, linear)),
        paging_enabled: true,
        from_tlb: false,
        user_allowed: both & USER != 0,
        writable: both & WRITABLE != 0,
        dirty: table & DIRTY != 0,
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
        return Ok(Span::from(linear).with_linear(linear));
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
        return Ok(Span::from(first).with_linear(linear));
    }
    let second = page((linear & FRAME).wrapping_add(PAGE))?;
    Ok(Span::new(first, second).with_linear(linear))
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
    let entry = port.aside(|port| port.locked(|port| walk(cr3, port, linear, access)))?;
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
