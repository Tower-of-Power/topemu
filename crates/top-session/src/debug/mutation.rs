// SPDX-License-Identifier: MPL-2.0
//! Bounded mutation transcript and undo/redo (A0-mut §§2, 5;
//! docs/debug-mutation.md). Session metadata only: never serialized
//! into a savestate, and never reported through last-writer or the
//! observation journal.

use alloc::vec::Vec;

use top_core::{DebugMemorySpace, DebugMemoryWrite, DebugWriteMemoryError, MasterSlot, MdRam};
use top_host_api::{
    AddressSpace, DebugError, MutationChange, MutationOrigin, Time, TranscriptEntry, TranscriptView,
};

use super::{CRAM, DebugSession, M68K_SPACE, ROM, SRAM, VRAM, VSRAM, WORK_RAM, Z80_RAM, Z80_SPACE};

pub(crate) const MAX_ENTRIES: usize = 1024;
const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
pub(crate) const MAX_SINGLE_TXN_BYTES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    Normal,
    Undo,
    Redo,
}

pub(crate) struct StoredEntry {
    pub(crate) entry: TranscriptEntry,
    pub(crate) kind: EntryKind,
    pub(crate) historical: bool,
}

#[derive(Default)]
pub(crate) struct MutationLog {
    entries: Vec<StoredEntry>,
    payload_bytes: usize,
    lost_entries: u64,
    lost_bytes: u64,
    next_seq: u64,
}

fn entry_weight(entry: &TranscriptEntry) -> usize {
    // Each memory byte weighs 2: its before and after images.
    entry.changes.iter().map(|c| 2 * c.before.len()).sum()
}

impl MutationLog {
    pub(crate) fn append(&mut self, mut entry: TranscriptEntry, kind: EntryKind) {
        entry.seq = self.next_seq.max(1);
        self.next_seq = entry.seq.wrapping_add(1);
        let weight = entry_weight(&entry);
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_ENTRIES
                || self.payload_bytes + weight > MAX_PAYLOAD_BYTES)
        {
            let old = self.entries.remove(0);
            let lost = entry_weight(&old.entry);
            self.payload_bytes -= lost;
            self.lost_entries += 1;
            self.lost_bytes += lost as u64;
        }
        self.payload_bytes += weight;
        self.entries.push(StoredEntry {
            entry,
            kind,
            historical: false,
        });
    }

    pub(crate) fn mark_historical(&mut self) {
        for stored in &mut self.entries {
            stored.historical = true;
        }
    }

    fn head(&self, cut: Time, epoch: u64) -> Option<&StoredEntry> {
        self.entries.last().filter(|stored| {
            !stored.historical && stored.entry.cut == cut && stored.entry.epoch == epoch
        })
    }

    pub(crate) fn view(&self, cut: Time, epoch: u64) -> TranscriptView {
        let head = self.head(cut, epoch);
        TranscriptView {
            entries: self
                .entries
                .iter()
                .map(|stored| stored.entry.clone())
                .collect(),
            lost_entries: self.lost_entries,
            lost_bytes: self.lost_bytes,
            can_undo: head.is_some_and(|stored| stored.kind != EntryKind::Undo),
            can_redo: head.is_some_and(|stored| stored.kind == EntryKind::Undo),
        }
    }
}

fn core_space(space: AddressSpace) -> Option<DebugMemorySpace> {
    Some(match space {
        WORK_RAM => DebugMemorySpace::WorkRam,
        Z80_RAM => DebugMemorySpace::SoundRam,
        VRAM => DebugMemorySpace::Vram,
        CRAM => DebugMemorySpace::Cram,
        VSRAM => DebugMemorySpace::Vsram,
        SRAM => DebugMemorySpace::Sram,
        ROM => DebugMemorySpace::Rom,
        M68K_SPACE => DebugMemorySpace::M68000,
        Z80_SPACE => DebugMemorySpace::Z80,
        _ => return None,
    })
}

fn host_space(space: DebugMemorySpace) -> AddressSpace {
    match space {
        DebugMemorySpace::WorkRam => WORK_RAM,
        DebugMemorySpace::SoundRam => Z80_RAM,
        DebugMemorySpace::Vram => VRAM,
        DebugMemorySpace::Cram => CRAM,
        DebugMemorySpace::Vsram => VSRAM,
        DebugMemorySpace::Sram => SRAM,
        DebugMemorySpace::Rom => ROM,
        DebugMemorySpace::M68000 => M68K_SPACE,
        DebugMemorySpace::Z80 => Z80_SPACE,
    }
}

fn map_error(error: DebugWriteMemoryError) -> DebugError {
    match error {
        DebugWriteMemoryError::Provisional | DebugWriteMemoryError::Unavailable => {
            DebugError::Unavailable
        }
        DebugWriteMemoryError::Refused => DebugError::Refused,
        DebugWriteMemoryError::InvalidTarget => DebugError::InvalidTarget,
    }
}

impl DebugSession {
    /// §2 accounting for one applied batch: transcript append, one
    /// `outside_writes`, step/resume invalidation and run-ahead discard.
    /// Returns false when the batch changed nothing (no accounting).
    fn apply_mutation(
        &mut self,
        writes: &[DebugMemoryWrite],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = self.system.debug_write_memory(writes).map_err(map_error)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let entry = TranscriptEntry {
            seq: 0,
            cut: self.cut(),
            epoch: self.system.debug_epoch(),
            origin,
            changes: changes
                .into_iter()
                .map(|change| MutationChange {
                    space: host_space(change.space),
                    address: change.address,
                    before: change.before,
                    after: change.after,
                })
                .collect(),
        };
        self.staging.debug.mutations.append(entry, kind);
        self.integrity_gate.outside_writes = self.integrity_gate.outside_writes.wrapping_add(1);
        self.staging.debug.cancel_step();
        self.staging.debug.exec.resume.clear();
        self.staging.run_ahead = None;
        Ok(true)
    }

    pub(crate) fn edit_memory_inner(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        let space = core_space(space).ok_or(DebugError::Unsupported)?;
        self.apply_mutation(
            &[DebugMemoryWrite {
                space,
                address,
                bytes: bytes.to_vec(),
            }],
            origin,
            EntryKind::Normal,
        )?;
        Ok(())
    }

    pub(crate) fn gdb_write_inner(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        if lanes == 0 || lanes > 3 || value > 0xffff {
            return Err(DebugError::InvalidTarget);
        }
        // VRAM lanes are low-byte-first; CRAM/VSRAM big-endian. Other
        // spaces follow the big-endian word order. Bit 1 (2) selects
        // the first byte, bit 0 (1) the second.
        let low_first = space == VRAM;
        let [low, high] = value.to_le_bytes()[..2].try_into().unwrap_or([0, 0]);
        let (first, second) = if low_first { (low, high) } else { (high, low) };
        let mut bytes = Vec::new();
        if lanes & 2 != 0 {
            bytes.push(first);
        }
        if lanes & 1 != 0 {
            bytes.push(second);
        }
        self.edit_memory_inner(space, address, &bytes, MutationOrigin::GdbWrite)
    }

    fn read_range(&self, space: AddressSpace, address: u64, len: usize) -> Option<Vec<u8>> {
        let master = match space {
            M68K_SPACE => Some(MasterSlot::M68000),
            Z80_SPACE => Some(MasterSlot::Z80),
            _ => None,
        };
        if let Some(master) = master {
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                let addr = u32::try_from(address + i as u64).ok()?;
                let (ram, offset) = self.system.debug_ram_offset(master, addr)?;
                let slice: &[u8] = match ram {
                    MdRam::Work => self.system.work_ram(),
                    MdRam::Sound => self.system.sound_ram(),
                };
                out.push(*slice.get(usize::from(offset))?);
            }
            return Some(out);
        }
        let storage = self.physical_storage(space).ok()?;
        let start = usize::try_from(address).ok()?;
        Some(storage.get(start..start.checked_add(len)?)?.to_vec())
    }

    pub(crate) fn undo_redo_inner(&mut self, undo: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let (origin, changes) = {
            let log = &self.staging.debug.mutations;
            let head = log
                .head(self.cut(), self.system.debug_epoch())
                .ok_or(DebugError::Unavailable)?;
            let kind_ok = if undo {
                head.kind != EntryKind::Undo
            } else {
                head.kind == EntryKind::Undo
            };
            if !kind_ok {
                return Err(DebugError::Unavailable);
            }
            (head.entry.origin, head.entry.changes.clone())
        };
        // Exact value-match against the head entry's after image (the
        // state its application left), then apply its before image.
        // Undo reverses a normal entry; redo reverses an undo entry —
        // the same operation on the head either way.
        for change in &changes {
            let current = self
                .read_range(change.space, change.address, change.after.len())
                .ok_or(DebugError::Unavailable)?;
            if current != change.after {
                return Err(DebugError::Unavailable);
            }
        }
        let mut writes = Vec::with_capacity(changes.len());
        for change in &changes {
            writes.push(DebugMemoryWrite {
                space: core_space(change.space).ok_or(DebugError::Unavailable)?,
                address: change.address,
                bytes: change.before.clone(),
            });
        }
        let kind = if undo {
            EntryKind::Undo
        } else {
            EntryKind::Redo
        };
        if !self.apply_mutation(&writes, origin, kind)? {
            return Err(DebugError::Unavailable);
        }
        Ok(())
    }
}
