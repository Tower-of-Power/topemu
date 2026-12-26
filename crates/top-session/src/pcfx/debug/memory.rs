// SPDX-License-Identifier: MPL-2.0
//! Physical memory and architectural register transactions at a PC-FX cut.

use alloc::{collections::BTreeMap, vec, vec::Vec};
use top_core::{
    SubmitError, System, Time,
    pcfx::{
        Pcfx, PcfxCpu, PcfxHostEvent, PcfxRegisterEdit, PcfxSaveStore, PcfxSpace, PcfxStorage,
        PcfxWidth,
    },
};
use top_host_api::{
    AddressSpace, DebugError, FreezeEntry, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchRevision, MemorySearchSummary, MutationChange, MutationOrigin, RegisterPoke,
    TranscriptEntry,
};
use top_probe::listing::v810;

use crate::{
    PhysicalMemorySearch, PhysicalWriters,
    debug::mutation::{EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES},
};

use super::{
    ADDRESS_BYTES, PCFX_BIOS, PCFX_DRAM, PCFX_FXBMP, PCFX_INTERNAL_BACKUP, PCFX_IO, PCFX_MEMORY,
    PCFX_V810, PcfxSession, cpu,
};

pub(super) const WRITABLE: [AddressSpace; 3] = [PCFX_DRAM, PCFX_INTERNAL_BACKUP, PCFX_FXBMP];

pub(super) const fn address_space(storage: PcfxStorage) -> AddressSpace {
    match storage {
        PcfxStorage::Dram => PCFX_DRAM,
        PcfxStorage::InternalBackup => PCFX_INTERNAL_BACKUP,
        PcfxStorage::FxBmp => PCFX_FXBMP,
    }
}

fn storage_kind(space: AddressSpace) -> Result<PcfxStorage, DebugError> {
    Ok(match space {
        PCFX_DRAM => PcfxStorage::Dram,
        PCFX_INTERNAL_BACKUP => PcfxStorage::InternalBackup,
        PCFX_FXBMP => PcfxStorage::FxBmp,
        _ => return Err(DebugError::Refused),
    })
}

const fn backup_store(storage: PcfxStorage) -> Option<PcfxSaveStore> {
    match storage {
        PcfxStorage::Dram => None,
        PcfxStorage::InternalBackup => Some(PcfxSaveStore::Internal),
        PcfxStorage::FxBmp => Some(PcfxSaveStore::FxBmp),
    }
}

fn physical(system: &System<Pcfx>, space: AddressSpace) -> Result<&[u8], DebugError> {
    if space == PCFX_BIOS {
        return Ok(system.pcfx_bios());
    }
    let storage = storage_kind(space)?;
    match backup_store(storage) {
        Some(store) => system
            .pcfx_backup(store)
            .map(|(bytes, _)| bytes)
            .ok_or(DebugError::Unavailable),
        None => Ok(system.pcfx_dram()),
    }
}

fn window(bytes: &[u8], address: u64, len: usize) -> Result<&[u8], DebugError> {
    let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
    let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
    bytes.get(start..end).ok_or(DebugError::InvalidTarget)
}

#[derive(Clone, Copy)]
enum RegisterTarget {
    Pc,
    General(u8),
    System(u8),
}

impl RegisterTarget {
    fn resolve(name: &str) -> Result<(&'static str, Self), DebugError> {
        if name.eq_ignore_ascii_case("PC") {
            return Ok(("PC", Self::Pc));
        }
        if let Some(id) = v810::general_register(name) {
            return Ok((v810::GPRS[usize::from(id)], Self::General(id)));
        }
        if let Some(&(id, name)) = v810::SYSTEM_REGISTERS
            .iter()
            .find(|&&(_, reg)| reg.eq_ignore_ascii_case(name))
            && matches!(id, 0..=3 | 5 | 24 | 25)
        {
            return Ok((name, Self::System(id)));
        }
        Err(DebugError::Refused)
    }

    fn value(self, cpu: &PcfxCpu) -> u64 {
        u64::from(match self {
            Self::Pc => cpu.pc(),
            Self::General(id) => cpu.registers()[usize::from(id)],
            Self::System(id) => cpu.system_register(id),
        })
    }

    const fn edit(self, value: u32) -> PcfxRegisterEdit {
        match self {
            Self::Pc => PcfxRegisterEdit::Pc(value),
            Self::General(id) => PcfxRegisterEdit::General(id, value),
            Self::System(id) => PcfxRegisterEdit::System(id, value),
        }
    }
}

impl PcfxSession {
    pub(super) fn debug_storage(&self, space: AddressSpace) -> Result<&[u8], DebugError> {
        physical(&self.system, space)
    }

    pub(super) fn debug_peek(
        &self,
        space: AddressSpace,
        address: u64,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let bus = match space {
            PCFX_MEMORY => PcfxSpace::Memory,
            PCFX_IO => PcfxSpace::Io,
            _ => {
                out.copy_from_slice(window(self.debug_storage(space)?, address, out.len())?);
                return Ok(());
            }
        };
        let len = out.len() as u64;
        if address >= ADDRESS_BYTES || len > ADDRESS_BYTES - address {
            return Err(DebugError::InvalidTarget);
        }
        let mut addr = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        for byte in out {
            *byte = self
                .system
                .pcfx_peek(bus, addr, PcfxWidth::Byte)
                .to_le_bytes()[0];
            addr = addr.wrapping_add(1);
        }
        Ok(())
    }

    pub(super) fn set_pcfx_writers(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled {
            let cut = self.cut();
            let spaces: Vec<_> = WRITABLE
                .into_iter()
                .filter_map(|space| {
                    self.debug_storage(space)
                        .ok()
                        .map(|bytes| (space, bytes.len()))
                })
                .collect();
            let debug = self.debug_mut();
            debug
                .writers
                .get_or_insert_with(|| PhysicalWriters::new(cut, &spaces));
            debug.exec.obs.tracking_writes = true;
        } else if let Some(debug) = self.debug.as_deref_mut() {
            debug.writers = None;
            debug.exec.obs.tracking_writes = false;
            debug.exec.obs.writes = Vec::new();
        }
        Ok(())
    }

    pub(super) fn writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        if space == PCFX_MEMORY {
            let (storage, offset) = self.system.pcfx_storage_at(u32::try_from(address).ok()?)?;
            return Some((address_space(storage), u64::from(offset)));
        }
        let bytes = self.debug_storage(space).ok()?;
        (space != PCFX_BIOS && address < bytes.len() as u64).then_some((space, address))
    }

    fn admit_mutation(&self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.recording.is_some() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(super) fn timed_debug_write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let bus = match space {
            PCFX_MEMORY => PcfxSpace::Memory,
            PCFX_IO => PcfxSpace::Io,
            _ => return Err(DebugError::Unsupported),
        };
        let width = match lanes {
            1 => PcfxWidth::Byte,
            3 => PcfxWidth::Half,
            15 => PcfxWidth::Word,
            _ => return Err(DebugError::InvalidTarget),
        };
        let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let data = u32::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        self.system
            .submit_pcfx(
                at,
                PcfxHostEvent::Write {
                    space: bus,
                    address,
                    width,
                    data,
                },
            )
            .map_err(|error| match error {
                SubmitError::Full => DebugError::QueueFull,
                SubmitError::Past => DebugError::Refused,
                SubmitError::Invalid => DebugError::InvalidTarget,
            })?;
        // A scheduled write may outlive this debugger connection, so make
        // any addressed battery storage private at admission.
        if bus == PcfxSpace::Memory
            && let Some((storage, _)) = self.system.pcfx_storage_at(address)
            && let Some(store) = backup_store(storage)
        {
            self.backups.detach(store);
        }
        self.gate.record_outside_write();
        self.debugger_unrecorded_mutation();
        Ok(())
    }

    pub(super) fn debug_write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        // An empty write (the RSP `X0,0:` probe) changes nothing.
        if bytes.is_empty() {
            return Ok(());
        }
        let (space, address) = if space == PCFX_MEMORY {
            let addr = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = addr
                .checked_add(u32::try_from(bytes.len() - 1).map_err(|_| DebugError::InvalidTarget)?)
                .ok_or(DebugError::InvalidTarget)?;
            let (storage, offset) = self
                .system
                .pcfx_storage_at(addr)
                .ok_or(DebugError::Refused)?;
            let (end_storage, end_offset) = self
                .system
                .pcfx_storage_at(end)
                .ok_or(DebugError::Refused)?;
            if storage != end_storage || end_offset.checked_sub(offset) != Some(end - addr) {
                return Err(DebugError::Refused);
            }
            (address_space(storage), u64::from(offset))
        } else {
            (space, address)
        };
        self.debug_edit_memory(space, address, bytes, MutationOrigin::GdbWrite)
    }

    pub(super) fn debug_edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        storage_kind(space)?;
        if bytes.is_empty() || bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let before = window(self.debug_storage(space)?, address, bytes.len())?;
        if before == bytes {
            return Ok(());
        }
        let change = MutationChange::Memory {
            space,
            address,
            before: before.to_vec(),
            after: bytes.to_vec(),
        };
        self.apply_edits(core::slice::from_ref(&change))?;
        self.record_edits(vec![change], origin, EntryKind::Normal);
        Ok(())
    }

    pub(super) fn debug_poke_registers(
        &mut self,
        pokes: &[RegisterPoke],
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        if pokes.len() > v810::GPRS.len() + v810::SYSTEM_REGISTERS.len() + 1 {
            return Err(DebugError::InvalidTarget);
        }
        let mut targets = BTreeMap::new();
        for poke in pokes {
            cpu(poke.master)?;
            let (name, target) = RegisterTarget::resolve(poke.name)?;
            let value = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
            if matches!(target, RegisterTarget::System(24)) && value & !2 != 0 {
                return Err(DebugError::Refused);
            }
            targets.insert(name, (target, value));
        }
        let edits: Vec<_> = targets
            .values()
            .map(|&(target, value)| target.edit(value))
            .collect();
        let before: Vec<_> = targets
            .values()
            .map(|&(target, _)| target.value(self.system.pcfx_v810()))
            .collect();
        if !self.system.pcfx_edit_registers(&edits) {
            return Err(DebugError::Unavailable);
        }
        let changes = targets
            .into_iter()
            .zip(before)
            .filter_map(|((name, (target, _)), before)| {
                let after = target.value(self.system.pcfx_v810());
                (before != after).then_some(MutationChange::Register {
                    master: PCFX_V810,
                    name,
                    before,
                    after,
                })
            })
            .collect();
        self.record_edits(changes, MutationOrigin::RegisterPoke, EntryKind::Normal);
        Ok(())
    }

    fn apply_edits(&mut self, changes: &[MutationChange]) -> Result<(), DebugError> {
        let mut writes = Vec::new();
        let mut registers = Vec::new();
        for change in changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    after,
                } => {
                    let actual = window(self.debug_storage(*space)?, *address, before.len())?;
                    if actual != before {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push((
                        storage_kind(*space)?,
                        usize::try_from(*address).map_err(|_| DebugError::InvalidTarget)?,
                        after.as_slice(),
                    ));
                }
                MutationChange::Register {
                    master,
                    name,
                    before,
                    after,
                } => {
                    cpu(*master)?;
                    let (_, target) = RegisterTarget::resolve(name)?;
                    if target.value(self.system.pcfx_v810()) != *before {
                        return Err(DebugError::Unavailable);
                    }
                    registers.push(
                        target.edit(u32::try_from(*after).map_err(|_| DebugError::InvalidTarget)?),
                    );
                }
            }
        }
        if !registers.is_empty() {
            if !writes.is_empty() || !self.system.pcfx_edit_registers(&registers) {
                return Err(DebugError::Unavailable);
            }
        } else if !self.system.pcfx_edit_storage(&writes) {
            return Err(DebugError::Unavailable);
        }
        for (storage, _, _) in writes {
            if let Some(store) = backup_store(storage) {
                self.backups.detach(store);
            }
        }
        Ok(())
    }

    fn record_edits(
        &mut self,
        changes: Vec<MutationChange>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) {
        if changes.is_empty() {
            return;
        }
        let cut = self.cut();
        self.gate.record_outside_write();
        let debug = self.debug_mut();
        if origin != MutationOrigin::Freeze {
            debug.cancel_step();
        }
        debug.exec.invalidate_history();
        if changes
            .iter()
            .any(|change| matches!(change, MutationChange::Register { .. }))
        {
            debug.exec.obs.capture.control_discontinuity();
        }
        debug.pending_hits.clear();
        debug.epoch = debug.epoch.wrapping_add(1);
        let epoch = debug.epoch;
        if origin == MutationOrigin::Freeze {
            let mut entries = Vec::new();
            let mut chunk = Vec::new();
            let mut bytes = 0;
            for change in changes {
                let MutationChange::Memory { before, .. } = &change else {
                    unreachable!()
                };
                if bytes + before.len() > MAX_SINGLE_TXN_BYTES {
                    entries.push(TranscriptEntry {
                        seq: 0,
                        cut,
                        epoch,
                        origin,
                        changes: core::mem::take(&mut chunk),
                    });
                    bytes = 0;
                }
                bytes += before.len();
                chunk.push(change);
            }
            entries.push(TranscriptEntry {
                seq: 0,
                cut,
                epoch,
                origin,
                changes: chunk,
            });
            debug.journal.append_batch(entries, kind);
        } else {
            debug.journal.append(
                TranscriptEntry {
                    seq: 0,
                    cut,
                    epoch,
                    origin,
                    changes,
                },
                kind,
            );
        }
    }

    pub(super) fn debug_undo_redo(&mut self, undo: bool) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let debug = self.debug.as_deref().ok_or(DebugError::Unavailable)?;
        let batch = debug.journal.head_batch(self.cut(), debug.epoch);
        let head = batch.first().ok_or(DebugError::Unavailable)?;
        if (head.kind == EntryKind::Undo) == undo {
            return Err(DebugError::Unavailable);
        }
        let origin = head.entry.origin;
        let mut changes = Vec::new();
        for entry in batch {
            changes.extend(entry.entry.changes.iter().cloned().map(|mut change| {
                match &mut change {
                    MutationChange::Memory { before, after, .. } => core::mem::swap(before, after),
                    MutationChange::Register { before, after, .. } => {
                        core::mem::swap(before, after);
                    }
                }
                change
            }));
        }
        self.apply_edits(&changes)?;
        self.record_edits(
            changes,
            origin,
            if undo {
                EntryKind::Undo
            } else {
                EntryKind::Redo
            },
        );
        Ok(())
    }

    pub(super) fn debug_add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_mutation()?;
        storage_kind(space)?;
        let len = usize::try_from(len)
            .ok()
            .filter(|len| *len != 0)
            .ok_or(DebugError::InvalidTarget)?;
        let existing = self
            .debug
            .as_deref()
            .map_or(&[][..], |debug| debug.freezes.as_slice());
        if existing.len() >= MAX_FREEZE_ENTRIES
            || len
                > MAX_FREEZE_BYTES
                    - existing
                        .iter()
                        .map(|freeze| freeze.bytes.len())
                        .sum::<usize>()
        {
            return Err(DebugError::QueueFull);
        }
        let bytes = window(self.debug_storage(space)?, address, len)?.to_vec();
        let debug = self.debug_mut();
        let id = debug.allocate()?;
        debug.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    pub(in crate::pcfx) fn debugger_apply_freezes(&mut self) -> Result<(), DebugError> {
        let Some(debug) = self.debug.as_deref() else {
            return Ok(());
        };
        if debug.freezes.is_empty() {
            return Ok(());
        }
        let mut wanted = BTreeMap::new();
        for freeze in &debug.freezes {
            for (addr, &byte) in (freeze.address..).zip(&freeze.bytes) {
                wanted.insert((freeze.space.0, addr), byte);
            }
        }
        let mut changes = Vec::new();
        for ((space, address), byte) in wanted {
            let space = AddressSpace(space);
            let before = window(self.debug_storage(space)?, address, 1)?[0];
            if before == byte {
                continue;
            }
            if let Some(MutationChange::Memory {
                space: previous,
                address: start,
                before: old,
                after,
            }) = changes.last_mut()
                && *previous == space
                && *start + after.len() as u64 == address
                && after.len() < MAX_SINGLE_TXN_BYTES
            {
                old.push(before);
                after.push(byte);
            } else {
                changes.push(MutationChange::Memory {
                    space,
                    address,
                    before: vec![before],
                    after: vec![byte],
                });
            }
        }
        if !changes.is_empty() {
            // A stopped instruction may have already consumed a frozen
            // byte. Leave the batch pending for the next field and keep
            // the refused transaction out of the mutation history.
            match self.apply_edits(&changes) {
                Err(DebugError::Unavailable) => return Ok(()),
                result => result?,
            }
            self.record_edits(changes, MutationOrigin::Freeze, EntryKind::Normal);
        }
        Ok(())
    }

    pub(super) fn debug_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        storage_kind(request.space)?;
        let search =
            PhysicalMemorySearch::start(request, self.cut(), self.debug_storage(request.space)?)?;
        let summary = search.summary();
        self.debug_mut().search = Some(search);
        Ok(summary)
    }

    pub(super) fn debug_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        let search = self
            .debug
            .as_deref_mut()
            .and_then(|debug| debug.search.as_mut())
            .ok_or(DebugError::Unavailable)?;
        search.refine(refinement, cut, physical(&self.system, search.space())?)
    }

    pub(super) fn debug_freeze_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_mutation()?;
        let search = self
            .debug
            .as_deref()
            .and_then(|debug| debug.search.as_ref())
            .ok_or(DebugError::Unavailable)?;
        let space = search.space();
        let len =
            search.verify_freeze(revision, self.cut(), address, self.debug_storage(space)?)?;
        self.debug_add_freeze(space, address, len)
    }
}
