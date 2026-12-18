// SPDX-License-Identifier: MPL-2.0
//! Memory edits, register pokes, undo and redo, freezes, search and last-writer
//! tracking of the Atari 2600 (`docs/debug-mutation.md` §4.4).
//!
//! Everything here runs between runs and goes through the admitted primitives of
//! `top-core::a2600`, so a refusal changes nothing. Session metadata (transcript, freezes,
//! search, writer tables) is never part of a machine state. The session owns the effects
//! that outlive one call: it drops a stopped step, the resume keys, a published
//! prediction and the cold-boot timeline when a call reports a change.
//!
//! # Writable views
//!
//! - [`RAM`]: the 128 bytes of RIOT RAM, raw.
//! - [`CART_RAM`]: the cartridge's RAM in bank order, raw.
//! - [`BUS`] (logical, 16-bit, decoded on 13 lines): only a byte that resolves to RIOT
//!   RAM, `$0080..=$00FF` and its mirrors. A byte that resolves to the TIA, the RIOT
//!   registers or the cartridge window is refused (`Refused`), and one such byte refuses
//!   the whole range. Cartridge RAM sits behind scheme-specific write ports, so it is
//!   edited through its own view.
//!
//! # Last writer
//!
//! While tracking is on, every run takes the observed path and the observer journals each
//! write cycle with the address of the instruction that issued it. The session folds the
//! journal into a table after every retained pass. The table covers RIOT RAM and the TIA
//! registers (so [`TIA_WRITES`], the write shadow, is the last value written to each
//! register since coverage began). Cartridge RAM and the RIOT registers are not tracked.

use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use top_core::{
    System,
    a2600::{
        A2600, A2600Memory, A2600MemoryChange, A2600MemoryWrite, A2600MutationError,
        A2600RegisterChange, DebugRegister, RAM_LEN,
    },
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, FreezeEntry, LastWriter, MAX_MEMORY_SEARCH_BYTES,
    MAX_MEMORY_SEARCH_PAGE, MemorySearchInitial, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchRow, MemorySearchSummary,
    MutationChange, MutationOrigin, RegisterPoke, Time, TranscriptEntry, TranscriptView,
    WriterOrigin,
};

use super::a2600::{BUS, CART_RAM, M6507, RAM, RIOT, ROM, TIA_WRITES};
use super::memory_search::{Candidate, Search, matches, read_bits, region, validate_value, value};
use super::mutation::{
    EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog,
};

/// The TIA's write registers.
const TIA_LEN: usize = 0x40;

const fn physical(space: AddressSpace) -> Option<A2600Memory> {
    match space {
        RAM => Some(A2600Memory::Ram),
        CART_RAM => Some(A2600Memory::CartRam),
        _ => None,
    }
}

const fn host(space: A2600Memory) -> AddressSpace {
    match space {
        A2600Memory::Ram => RAM,
        A2600Memory::CartRam => CART_RAM,
    }
}

fn map(error: A2600MutationError) -> DebugError {
    match error {
        A2600MutationError::Provisional | A2600MutationError::Unavailable => {
            DebugError::Unavailable
        }
        A2600MutationError::InvalidTarget => DebugError::InvalidTarget,
    }
}

fn register(name: &str) -> Result<DebugRegister, DebugError> {
    Ok(match name {
        "PC" => DebugRegister::Pc,
        "A" => DebugRegister::A,
        "X" => DebugRegister::X,
        "Y" => DebugRegister::Y,
        "S" => DebugRegister::S,
        "P" => DebugRegister::P,
        _ => return Err(DebugError::InvalidTarget),
    })
}

const fn register_name(register: DebugRegister) -> &'static str {
    match register {
        DebugRegister::Pc => "PC",
        DebugRegister::A => "A",
        DebugRegister::X => "X",
        DebugRegister::Y => "Y",
        DebugRegister::S => "S",
        DebugRegister::P => "P",
    }
}

/// One committed write cycle seen by the observer.
#[derive(Clone, Copy)]
struct Record {
    /// The address on the 13-bit bus.
    addr: u32,
    data: u8,
    /// The instruction that issued the cycle, when the observer saw it start.
    pc: Option<u32>,
    at: u64,
}

/// Write cycles of the run in flight. It follows the observer's marks, so a replayed or
/// abandoned pass leaves no record behind.
#[derive(Default)]
pub(crate) struct WriteJournal {
    records: Vec<Record>,
}

impl WriteJournal {
    pub(crate) fn record(&mut self, pc: Option<u32>, addr: u32, data: u8, at: u64) {
        self.records.push(Record { addr, data, pc, at });
    }

    pub(crate) fn mark(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn rewind(&mut self, mark: usize) {
        self.records.truncate(mark);
    }

    /// Forget the records of a run that will not be folded.
    pub(crate) fn clear(&mut self) {
        self.records.clear();
    }
}

/// The last write to each byte of RIOT RAM and each TIA register since tracking began.
pub(crate) struct Writers {
    from: Time,
    through: Time,
    ram: Vec<Option<AppliedWrite>>,
    tia: Vec<Option<AppliedWrite>>,
}

impl Writers {
    fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            ram: alloc::vec![None; RAM_LEN],
            tia: alloc::vec![None; TIA_LEN],
        }
    }

    fn fold(&mut self, records: &[Record], through: Time) {
        for record in records {
            let address = u16::try_from(record.addr & 0x1fff).expect("masked");
            let slot = if address & 0x1000 != 0 {
                // The cartridge window: ROM hotspots and RAM write ports.
                continue;
            } else if address & 0x80 == 0 {
                self.tia.get_mut(usize::from(address & 0x3f))
            } else if address & 0x200 == 0 {
                self.ram.get_mut(usize::from(address & 0x7f))
            } else {
                // The RIOT registers.
                continue;
            };
            if let Some(slot) = slot {
                *slot = Some(AppliedWrite {
                    origin: record
                        .pc
                        .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc }),
                    source: M6507,
                    lanes: 0,
                    value: u64::from(record.data),
                    at: Time::md(record.at),
                });
            }
        }
        self.through = through;
    }
}

/// Split the changes of one transaction into groups of at most
/// `MAX_SINGLE_TXN_BYTES` changed bytes, keeping each change whole.
fn chunks(changes: Vec<MutationChange>) -> Vec<Vec<MutationChange>> {
    let mut groups = Vec::new();
    let mut group: Vec<MutationChange> = Vec::new();
    let mut weight = 0;
    for change in changes {
        let bytes = match &change {
            MutationChange::Memory { before, .. } => before.len(),
            MutationChange::Register { .. } => 0,
        };
        if weight + bytes > MAX_SINGLE_TXN_BYTES && !group.is_empty() {
            groups.push(core::mem::take(&mut group));
            weight = 0;
        }
        weight += bytes;
        group.push(change);
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

/// Session metadata of the mutation tools.
#[derive(Default)]
pub(crate) struct Edit {
    log: MutationLog,
    freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    search: Option<Box<Search>>,
    writers: Option<Writers>,
    /// Changing transactions admitted since the session began. A nonzero count marks a
    /// debug-modified run.
    pub(crate) outside_writes: u64,
}

impl Edit {
    /// Whether a freeze is registered, so that a field start has bytes to reassert.
    pub(crate) fn has_freezes(&self) -> bool {
        !self.freezes.is_empty()
    }

    /// The accepted event history changed outside this debugger: a load, a rewind or a
    /// reset. A search and the entries so far stop applying, and coverage begins afresh
    /// at `cut`. Freezes stay.
    pub(crate) fn timeline_changed(&mut self, cut: Time) {
        self.search = None;
        self.log.mark_historical();
        if self.writers.is_some() {
            self.writers = Some(Writers::new(cut));
        }
    }

    /// Entering an integrity claim drops every freeze, the search and the tracking.
    pub(crate) fn clear(&mut self) {
        self.search = None;
        self.freezes.clear();
        self.writers = None;
        self.log.mark_historical();
    }

    pub(crate) const fn tracking(&self) -> bool {
        self.writers.is_some()
    }

    pub(crate) fn set_tracking(&mut self, enabled: bool, cut: Time) {
        if enabled != self.tracking() {
            self.writers = enabled.then(|| Writers::new(cut));
        }
    }

    /// Fold the writes of the retained pass that ended at `through`.
    pub(crate) fn fold(&mut self, journal: &mut WriteJournal, through: Time) {
        let records = core::mem::take(&mut journal.records);
        if let Some(writers) = &mut self.writers {
            writers.fold(&records, through);
        }
    }

    /// The last value written to a TIA register since tracking began, or `None` while
    /// tracking is off.
    pub(crate) fn shadow(&self, register: usize) -> Option<u8> {
        let writers = self.writers.as_ref()?;
        let write = writers.tia.get(register)?;
        Some(write.map_or(0, |write| write.value.to_le_bytes()[0]))
    }

    /// Count one changing transaction. A transaction of more than
    /// `MAX_SINGLE_TXN_BYTES` changed bytes (only a reassertion or an undo of one can
    /// be) becomes several entries, one batch, so that it counts once and undoes once.
    fn account(
        &mut self,
        system: &System<A2600>,
        changes: Vec<MutationChange>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) {
        let (cut, epoch) = (system.cut(), system.a2600_debug_epoch());
        let entries = chunks(changes)
            .into_iter()
            .map(|changes| TranscriptEntry {
                seq: 0,
                cut,
                epoch,
                origin,
                changes,
            })
            .collect();
        self.log.append_batch(entries, kind);
        self.outside_writes = self.outside_writes.wrapping_add(1);
    }

    fn apply_memory(
        &mut self,
        system: &mut System<A2600>,
        writes: &[A2600MemoryWrite],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = system.a2600_debug_write(writes).map_err(map)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(
                |A2600MemoryChange {
                     space,
                     offset,
                     before,
                     after,
                 }| MutationChange::Memory {
                    space: host(space),
                    address: offset,
                    before,
                    after,
                },
            )
            .collect();
        self.account(system, changes, origin, kind);
        Ok(true)
    }

    fn apply_registers(
        &mut self,
        system: &mut System<A2600>,
        pokes: &[(DebugRegister, u32)],
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = system.a2600_debug_poke(pokes).map_err(map)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(
                |A2600RegisterChange {
                     register,
                     before,
                     after,
                 }| MutationChange::Register {
                    master: M6507,
                    name: register_name(register),
                    before: u64::from(before),
                    after: u64::from(after),
                },
            )
            .collect();
        self.account(system, changes, MutationOrigin::RegisterPoke, kind);
        Ok(true)
    }

    /// Split a logical or physical byte range into physical writes.
    fn resolve(
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<Vec<A2600MemoryWrite>, DebugError> {
        if let Some(view) = physical(space) {
            return Ok(alloc::vec![A2600MemoryWrite {
                space: view,
                offset: address,
                bytes: bytes.to_vec(),
            }]);
        }
        match space {
            BUS => {}
            // Read-only views: the shadow and the registers are ports, the ROM is a medium.
            TIA_WRITES | RIOT | ROM => return Err(DebugError::Refused),
            _ => return Err(DebugError::Unsupported),
        }
        if address.saturating_add(bytes.len() as u64) > 0x1_0000 {
            return Err(DebugError::InvalidTarget);
        }
        let mut writes: Vec<A2600MemoryWrite> = Vec::new();
        for (n, &byte) in (0..).zip(bytes) {
            // The TIA, the RIOT registers and the cartridge are ports, never byte pokes.
            let at = (address + n) & 0x1fff;
            if at & 0x1000 != 0 || at & 0x80 == 0 || at & 0x200 != 0 {
                return Err(DebugError::Refused);
            }
            let offset = at & 0x7f;
            match writes.last_mut() {
                Some(last) if last.offset + last.bytes.len() as u64 == offset => {
                    last.bytes.push(byte);
                }
                _ => writes.push(A2600MemoryWrite {
                    space: A2600Memory::Ram,
                    offset,
                    bytes: alloc::vec![byte],
                }),
            }
        }
        Ok(writes)
    }

    fn read_range(
        system: &System<A2600>,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Option<Vec<u8>> {
        let storage = system.a2600_memory(physical(space)?);
        let start = usize::try_from(offset).ok()?;
        Some(storage.get(start..start.checked_add(len)?)?.to_vec())
    }

    /// Write bytes at a physical or logical address. True when storage changed.
    pub(crate) fn edit_memory(
        &mut self,
        system: &mut System<A2600>,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<bool, DebugError> {
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        if bytes.is_empty() {
            return Ok(false);
        }
        let writes = Self::resolve(space, address, bytes)?;
        self.apply_memory(system, &writes, MutationOrigin::UserEdit, EntryKind::Normal)
    }

    /// Poke registers between instructions. True when a register changed.
    pub(crate) fn poke_registers(
        &mut self,
        system: &mut System<A2600>,
        pokes: &[RegisterPoke],
    ) -> Result<bool, DebugError> {
        let mut plan = Vec::with_capacity(pokes.len());
        for poke in pokes {
            if poke.master != M6507 {
                return Err(DebugError::InvalidTarget);
            }
            let value = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
            plan.push((register(poke.name)?, value));
        }
        if plan.is_empty() {
            return Ok(false);
        }
        self.apply_registers(system, &plan, EntryKind::Normal)
    }

    /// Undo or redo the newest changing edit: its entry, or all the chunks of a large
    /// reassertion together.
    pub(crate) fn undo_redo(
        &mut self,
        system: &mut System<A2600>,
        undo: bool,
    ) -> Result<(), DebugError> {
        let batch = self
            .log
            .head_batch(system.cut(), system.a2600_debug_epoch());
        let Some(head) = batch.first() else {
            return Err(DebugError::Unavailable);
        };
        if (head.kind != EntryKind::Undo) != undo {
            return Err(DebugError::Unavailable);
        }
        let origin = head.entry.origin;
        let changes: Vec<MutationChange> = batch
            .iter()
            .flat_map(|stored| stored.entry.changes.iter().cloned())
            .collect();
        // The head's stored images must still be the current ones, exactly.
        let mut writes = Vec::new();
        let mut pokes = Vec::new();
        for change in &changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    after,
                } => {
                    let current = Self::read_range(system, *space, *address, after.len())
                        .ok_or(DebugError::Unavailable)?;
                    if current != *after {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push(A2600MemoryWrite {
                        space: physical(*space).ok_or(DebugError::Unavailable)?,
                        offset: *address,
                        bytes: before.clone(),
                    });
                }
                MutationChange::Register {
                    name,
                    before,
                    after,
                    ..
                } => {
                    let id = register(name)?;
                    if u64::from(system.a2600_debug_register(id)) != *after {
                        return Err(DebugError::Unavailable);
                    }
                    pokes.push((
                        id,
                        u32::try_from(*before).map_err(|_| DebugError::Unavailable)?,
                    ));
                }
            }
        }
        let kind = if undo {
            EntryKind::Undo
        } else {
            EntryKind::Redo
        };
        let applied = if writes.is_empty() {
            self.apply_registers(system, &pokes, kind)?
        } else if pokes.is_empty() {
            self.apply_memory(system, &writes, origin, kind)?
        } else {
            // No writer records memory and registers in one entry (a poke and an edit
            // are separate transactions), so a mixed head cannot arise. Refusing it
            // keeps the two applications from half-applying if one ever does.
            return Err(DebugError::Unsupported);
        };
        if applied {
            Ok(())
        } else {
            Err(DebugError::Unavailable)
        }
    }

    pub(crate) fn transcript(&self, system: &System<A2600>) -> TranscriptView {
        self.log.view(system.cut(), system.a2600_debug_epoch())
    }

    pub(crate) fn add_freeze(
        &mut self,
        system: &System<A2600>,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        let Some(view) = physical(space) else {
            // A frozen logical range would silently follow bank changes.
            return if space == BUS {
                Err(DebugError::Refused)
            } else {
                Err(DebugError::Unsupported)
            };
        };
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let storage = system.a2600_memory(view);
        let end = start
            .checked_add(len)
            .filter(|&end| len != 0 && end <= storage.len())
            .ok_or(DebugError::InvalidTarget)?;
        let bytes: usize = self.freezes.iter().map(|f| f.bytes.len()).sum();
        if self.freezes.len() >= MAX_FREEZE_ENTRIES || bytes + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        let id = self.next_freeze.max(1);
        self.next_freeze = id.wrapping_add(1);
        self.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes: storage[start..end].to_vec(),
        });
        Ok(id)
    }

    pub(crate) fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let index = self
            .freezes
            .iter()
            .position(|f| f.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        self.freezes.remove(index);
        Ok(())
    }

    pub(crate) fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes.clone()
    }

    pub(crate) fn clear_freezes(&mut self) {
        self.freezes.clear();
    }

    /// Reassert every frozen image as one counted transaction, later freezes winning an
    /// overlap. An application that finds storage already equal changes and counts
    /// nothing. True when storage changed.
    pub(crate) fn reassert_freezes(&mut self, system: &mut System<A2600>) -> bool {
        let mut image: BTreeMap<(u8, u64), u8> = BTreeMap::new();
        for freeze in &self.freezes {
            let Some(view) = physical(freeze.space) else {
                continue;
            };
            for (n, &byte) in (0..).zip(&freeze.bytes) {
                image.insert((view as u8, freeze.address + n), byte);
            }
        }
        let mut writes: Vec<A2600MemoryWrite> = Vec::new();
        for ((view, offset), byte) in image {
            let space = if view == A2600Memory::Ram as u8 {
                A2600Memory::Ram
            } else {
                A2600Memory::CartRam
            };
            match writes.last_mut() {
                Some(last)
                    if last.space == space
                        && last.offset + last.bytes.len() as u64 == offset
                        && last.bytes.len() < MAX_SINGLE_TXN_BYTES =>
                {
                    last.bytes.push(byte);
                }
                _ => writes.push(A2600MemoryWrite {
                    space,
                    offset,
                    bytes: alloc::vec![byte],
                }),
            }
        }
        // Admission validated every range, so a refusal means a provisional cut. The
        // freezes stay registered and the next field start tries again.
        let Ok(changes) = system.a2600_debug_write(&writes) else {
            return false;
        };
        let changes: Vec<MutationChange> = changes
            .into_iter()
            .map(
                |A2600MemoryChange {
                     space,
                     offset,
                     before,
                     after,
                 }| MutationChange::Memory {
                    space: host(space),
                    address: offset,
                    before,
                    after,
                },
            )
            .collect();
        if changes.is_empty() {
            return false;
        }
        self.account(system, changes, MutationOrigin::Freeze, EntryKind::Normal);
        true
    }

    pub(crate) fn search_start(
        &mut self,
        system: &System<A2600>,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        let width = request.format.width.bytes();
        if !(width..=MAX_MEMORY_SEARCH_BYTES).contains(&request.len) {
            return Err(DebugError::InvalidTarget);
        }
        if let MemorySearchInitial::Exact(operand) = request.initial {
            validate_value(request.format, operand)?;
        }
        let view = physical(request.space).ok_or(DebugError::InvalidTarget)?;
        let storage = system.a2600_memory(view);
        if storage.is_empty() {
            return Err(DebugError::Unavailable);
        }
        let bytes = region(storage, request)?;
        let mut candidates = Vec::new();
        for (offset, window) in (0_u32..).zip(bytes.windows(width)) {
            let bits = read_bits(request.format.endian, window);
            match request.initial {
                MemorySearchInitial::Exact(operand) if value(request.format, bits) != operand => {}
                _ => candidates.push(Candidate { offset, bits }),
            }
        }
        let search = Search {
            request,
            revision: MemorySearchRevision::fresh(),
            cut: system.cut(),
            candidates,
        };
        let summary = search.summary();
        self.search = Some(Box::new(search));
        Ok(summary)
    }

    pub(crate) fn search_refine(
        &mut self,
        system: &System<A2600>,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let cut = system.cut();
        let search = self.search.as_mut().ok_or(DebugError::Unavailable)?;
        let request = search.request;
        if let MemorySearchRefinement::Value(_, operand) = refinement {
            validate_value(request.format, operand)?;
        }
        let view = physical(request.space).ok_or(DebugError::InvalidTarget)?;
        let bytes = region(system.a2600_memory(view), request)?;
        let width = request.format.width.bytes();
        search.candidates.retain_mut(|candidate| {
            let start = candidate.offset as usize;
            let bits = read_bits(request.format.endian, &bytes[start..start + width]);
            let previous = value(request.format, candidate.bits);
            candidate.bits = bits;
            matches(refinement, value(request.format, bits), previous)
        });
        search.revision = MemorySearchRevision::fresh();
        search.cut = cut;
        Ok(search.summary())
    }

    pub(crate) fn search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
        if !(1..=MAX_MEMORY_SEARCH_PAGE).contains(&limit) || offset > search.candidates.len() {
            return Err(DebugError::InvalidTarget);
        }
        let rows = search.candidates[offset..]
            .iter()
            .take(limit)
            .map(|candidate| MemorySearchRow {
                address: search.request.address + u64::from(candidate.offset),
                value: value(search.request.format, candidate.bits),
            })
            .collect();
        Ok(MemorySearchPage {
            summary: search.summary(),
            rows,
        })
    }

    pub(crate) fn search_clear(&mut self) {
        self.search = None;
    }

    pub(crate) fn freeze_result(
        &mut self,
        system: &System<A2600>,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
        if *revision != search.revision || search.cut != system.cut() {
            return Err(DebugError::Unavailable);
        }
        let request = search.request;
        let offset = address
            .checked_sub(request.address)
            .and_then(|offset| u32::try_from(offset).ok())
            .ok_or(DebugError::InvalidTarget)?;
        let index = search
            .candidates
            .binary_search_by_key(&offset, |candidate| candidate.offset)
            .map_err(|_| DebugError::InvalidTarget)?;
        let view = physical(request.space).ok_or(DebugError::InvalidTarget)?;
        let bytes = region(system.a2600_memory(view), request)?;
        let width = request.format.width.bytes();
        let start = offset as usize;
        let live = read_bits(request.format.endian, &bytes[start..start + width]);
        if live != search.candidates[index].bits {
            return Err(DebugError::Unavailable);
        }
        self.add_freeze(system, request.space, address, width as u64)
    }

    /// The storage that holds a byte of a memory view, as last-writer queries name it.
    pub(crate) fn writer_storage(space: AddressSpace, address: u64) -> Option<(AddressSpace, u64)> {
        match space {
            RAM => (address < RAM_LEN as u64).then_some((RAM, address)),
            TIA_WRITES => (address < TIA_LEN as u64).then_some((TIA_WRITES, address)),
            BUS => {
                let at = address & 0x1fff;
                if at & 0x1000 != 0 || address > 0xffff {
                    None
                } else if at & 0x80 == 0 {
                    Some((TIA_WRITES, at & 0x3f))
                } else if at & 0x200 == 0 {
                    Some((RAM, at & 0x7f))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub(crate) fn last_writer(
        &self,
        storage: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        let writers = self.writers.as_ref().ok_or(DebugError::Unavailable)?;
        let table = match storage {
            RAM => &writers.ram,
            TIA_WRITES => &writers.tia,
            _ => return Err(DebugError::InvalidTarget),
        };
        let slot = usize::try_from(offset)
            .ok()
            .and_then(|offset| table.get(offset))
            .ok_or(DebugError::InvalidTarget)?;
        let (from, through) = (writers.from, writers.through);
        Ok(slot.map_or(
            LastWriter::UnknownBeforeCoverage { from, through },
            |write| LastWriter::Covered {
                from,
                through,
                write,
            },
        ))
    }
}
