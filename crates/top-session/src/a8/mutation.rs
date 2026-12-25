// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS memory edits, freezes, register pokes, undo and memory search.
//!
//! Edits reach physical DRAM and SALLY's registers between two instructions,
//! never the bus (`docs/debug-mutation.md`). An edit through the CPU bus is
//! refused where a ROM or a chip answers instead of DRAM. A freeze writes its
//! bytes again when a field starts.
//!
//! An edit ends a movie recording. A load drops the freezes, and so does the
//! start of a recording or of a playback.

use alloc::{boxed::Box, vec::Vec};
use core::ops::Range;

use top_core::a8::{
    Region,
    debug::{A8DebugExt, DebugRegister, MutationError},
};
use top_host_api::{
    AddressSpace, DebugError, FreezeEntry, MutationChange, MutationOrigin, TranscriptEntry,
    TranscriptView,
};

use super::{
    A8Operation, A8Session,
    debug::{BUS, SALLY},
    memory::{DRAM, PIA_WRITES, is_rom},
};
use crate::debug::{
    memory_search::Search,
    mutation::{
        EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog, chunks,
        mos_register, mos_register_name,
    },
};

/// Host-side edit history. None of it is machine state.
#[derive(Default)]
pub(super) struct Memory {
    log: MutationLog,
    pub(super) freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    pub(super) search: Option<Box<Search>>,
}

impl Memory {
    /// The live cut moved to another timeline.
    pub(super) fn timeline_changed(&mut self) {
        self.log.mark_historical();
        self.search = None;
    }
}

fn map(error: MutationError) -> DebugError {
    match error {
        MutationError::InvalidTarget => DebugError::InvalidTarget,
        MutationError::Provisional => DebugError::Refused,
        MutationError::Unavailable => DebugError::Unavailable,
    }
}

fn range(address: u64, len: usize, total: usize) -> Result<Range<usize>, DebugError> {
    let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
    let end = start
        .checked_add(len)
        .filter(|end| *end <= total)
        .ok_or(DebugError::InvalidTarget)?;
    Ok(start..end)
}

impl A8Session {
    pub(super) fn dram(&self) -> &[u8] {
        self.system.machine().ram()
    }

    pub(super) fn admit_mutation(&self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.check_operation(A8Operation::Mutation).is_err()
            || self.system.state().canonical().is_err()
        {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(super) fn mutate_ram(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        match space {
            BUS | DRAM => {}
            PIA_WRITES => return Err(DebugError::Refused),
            rom if is_rom(rom) => return Err(DebugError::Refused),
            _ => return Err(DebugError::Unsupported),
        }
        let bounds = range(address, bytes.len(), self.dram().len())?;
        let machine = self.system.machine();
        // DRAM offsets are bus addresses.
        if space == BUS
            && !bounds.clone().all(|address| {
                u16::try_from(address)
                    .is_ok_and(|address| matches!(machine.region(address), Region::Ram(_)))
            })
        {
            return Err(DebugError::Refused);
        }
        self.apply_ram_edit(&[(bounds.start, bytes.to_vec())], origin, EntryKind::Normal)
    }

    fn apply_ram_edit(
        &mut self,
        writes: &[(usize, Vec<u8>)],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<(), DebugError> {
        let ram = self.dram();
        let changes = writes
            .iter()
            .filter_map(|(offset, after)| {
                let before = &ram[*offset..*offset + after.len()];
                (before != after).then(|| MutationChange::Memory {
                    space: DRAM,
                    address: *offset as u64,
                    before: before.to_vec(),
                    after: after.clone(),
                })
            })
            .collect();
        if self.system.a8_debug_write(writes).map_err(map)? {
            self.mutated(changes, origin, kind);
        }
        Ok(())
    }

    pub(super) fn mutate_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
        kind: EntryKind,
    ) -> Result<(), DebugError> {
        let changes: Vec<_> = self
            .system
            .a8_debug_poke(pokes)
            .map_err(map)?
            .into_iter()
            .map(|(id, before, after)| MutationChange::Register {
                master: SALLY,
                name: mos_register_name(id),
                before: u64::from(before),
                after: u64::from(after),
            })
            .collect();
        if !changes.is_empty() {
            self.mutated(changes, MutationOrigin::RegisterPoke, kind);
        }
        Ok(())
    }

    fn mutated(&mut self, changes: Vec<MutationChange>, origin: MutationOrigin, kind: EntryKind) {
        let (cut, epoch) = (self.cut(), self.system.debug_epoch());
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
        self.staging.memory.log.append_batch(entries, kind);
        self.integrity_gate.record_outside_write();
        self.staging.recording = None;
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.invalidate_history();
            if origin != MutationOrigin::Freeze {
                inspect.obs.step = None;
            }
            if origin == MutationOrigin::RegisterPoke {
                if let Some(writers) = &mut inspect.obs.writers {
                    writers.forget_instruction();
                }
                if let Some(faults) = &mut inspect.obs.faults {
                    faults.forget_instruction();
                }
            }
        }
        self.detach_idle_observer();
    }

    pub(super) fn edit_history(&self) -> TranscriptView {
        self.staging
            .memory
            .log
            .view(self.cut(), self.system.debug_epoch())
    }

    pub(super) fn reverse_edit(&mut self, undo: bool) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let batch = self
            .staging
            .memory
            .log
            .head_batch(self.cut(), self.system.debug_epoch());
        let head = batch
            .first()
            .filter(|head| (head.kind != EntryKind::Undo) == undo)
            .ok_or(DebugError::Unavailable)?;
        let kind = if undo {
            EntryKind::Undo
        } else {
            EntryKind::Redo
        };
        let origin = head.entry.origin;
        let mut writes = Vec::new();
        let mut pokes = Vec::new();
        for change in batch.iter().flat_map(|stored| &stored.entry.changes) {
            match change {
                MutationChange::Memory {
                    address,
                    before,
                    after,
                    ..
                } => {
                    let bounds = range(*address, after.len(), self.dram().len())?;
                    if self.dram()[bounds.clone()] != after[..] {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push((bounds.start, before.clone()));
                }
                MutationChange::Register { name, before, .. } => pokes.push((
                    mos_register(name)?,
                    u32::try_from(*before).map_err(|_| DebugError::Unavailable)?,
                )),
            }
        }
        if writes.is_empty() {
            self.mutate_registers(&pokes, kind)
        } else {
            self.apply_ram_edit(&writes, origin, kind)
        }
    }

    pub(super) fn freeze_dram(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_mutation()?;
        if space != DRAM {
            return Err(DebugError::Refused);
        }
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        let bounds = range(address, len, self.dram().len())?;
        if bounds.is_empty() {
            return Err(DebugError::InvalidTarget);
        }
        let bytes = self.dram()[bounds].to_vec();
        let state = &mut self.staging.memory;
        let total: usize = state.freezes.iter().map(|item| item.bytes.len()).sum();
        if state.freezes.len() >= MAX_FREEZE_ENTRIES || total + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        let id = state.next_freeze.max(1);
        state.next_freeze = id.wrapping_add(1);
        state.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    pub(super) fn unfreeze_dram(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let freezes = &mut self.staging.memory.freezes;
        let index = freezes
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        freezes.remove(index);
        Ok(())
    }

    /// Write the frozen bytes that the last field changed.
    pub(super) fn apply_freezes(&mut self) {
        if self.staging.memory.freezes.is_empty() || self.admit_mutation().is_err() {
            return;
        }
        let mut image = self.dram().to_vec();
        for freeze in &self.staging.memory.freezes {
            if let Ok(bounds) = range(freeze.address, freeze.bytes.len(), image.len()) {
                image[bounds].copy_from_slice(&freeze.bytes);
            }
        }
        let writes: Vec<_> = image
            .chunks(MAX_SINGLE_TXN_BYTES)
            .zip(self.dram().chunks(MAX_SINGLE_TXN_BYTES))
            .enumerate()
            .filter(|(_, (after, before))| after != before)
            .map(|(chunk, (after, _))| (chunk * MAX_SINGLE_TXN_BYTES, after.to_vec()))
            .collect();
        let _ = self.apply_ram_edit(&writes, MutationOrigin::Freeze, EntryKind::Normal);
    }
}
