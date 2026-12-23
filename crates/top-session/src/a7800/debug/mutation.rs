// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 physical edits and field freezes, following docs/debug-mutation.md.

use alloc::vec::Vec;
use top_core::{
    System, Time,
    a7800::{
        A7800, A7800DebugExt, A7800Memory, A7800MemoryWrite, A7800MutationError, DebugRegister,
    },
};
use top_host_api::{
    AddressSpace, DebugError, FreezeEntry, MutationChange, MutationOrigin, RegisterPoke,
    TranscriptEntry, TranscriptView,
};

use super::{A7800Session, cpu_bus::SALLY};
use crate::debug::memory_search::Search;
use crate::debug::mutation::{
    EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog,
};

pub const BASE_RAM: AddressSpace = AddressSpace(1);
pub const RIOT_RAM: AddressSpace = AddressSpace(2);
pub const CART_RAM: AddressSpace = AddressSpace(3);
pub const HSC_SRAM: AddressSpace = AddressSpace(4);

pub(super) const SPACES: &[(AddressSpace, &str)] = &[
    (BASE_RAM, "Base RAM"),
    (RIOT_RAM, "RIOT RAM"),
    (CART_RAM, "Cartridge RAM"),
    (HSC_SRAM, "HSC SRAM"),
];

pub(super) fn physical(space: AddressSpace) -> Result<A7800Memory, DebugError> {
    match space {
        BASE_RAM => Ok(A7800Memory::BaseRam),
        RIOT_RAM => Ok(A7800Memory::RiotRam),
        CART_RAM => Ok(A7800Memory::CartRam),
        HSC_SRAM => Ok(A7800Memory::HscSram),
        _ => Err(DebugError::InvalidTarget),
    }
}

pub(super) fn peek_storage(
    system: &System<A7800>,
    space: AddressSpace,
) -> Result<&[u8], DebugError> {
    system
        .a7800_memory(physical(space)?)
        .ok_or(DebugError::Unavailable)
}

pub(super) fn region_space(region: top_host_api::A7800MemoryRegion) -> Option<AddressSpace> {
    use top_host_api::A7800MemoryRegion;
    match region {
        A7800MemoryRegion::ConsoleRam => Some(BASE_RAM),
        A7800MemoryRegion::RiotRam => Some(RIOT_RAM),
        A7800MemoryRegion::CartridgeRam => Some(CART_RAM),
        A7800MemoryRegion::HscSram => Some(HSC_SRAM),
        _ => None,
    }
}

fn address_space(space: A7800Memory) -> AddressSpace {
    match space {
        A7800Memory::BaseRam => BASE_RAM,
        A7800Memory::RiotRam => RIOT_RAM,
        A7800Memory::CartRam => CART_RAM,
        A7800Memory::HscSram => HSC_SRAM,
    }
}

const REGISTERS: [(&str, DebugRegister); 6] = [
    ("PC", DebugRegister::Pc),
    ("A", DebugRegister::A),
    ("X", DebugRegister::X),
    ("Y", DebugRegister::Y),
    ("S", DebugRegister::S),
    ("P", DebugRegister::P),
];

fn register(name: &str) -> Result<DebugRegister, DebugError> {
    REGISTERS
        .into_iter()
        .find_map(|(key, register)| (name == key).then_some(register))
        .ok_or(DebugError::InvalidTarget)
}

fn error(value: A7800MutationError) -> DebugError {
    match value {
        A7800MutationError::Provisional => DebugError::Refused,
        A7800MutationError::InvalidTarget => DebugError::InvalidTarget,
        A7800MutationError::Unavailable => DebugError::Unavailable,
    }
}

#[derive(Default)]
pub(super) struct Journal {
    log: MutationLog,
    pub(super) freezes: Vec<FreezeEntry>,
    pub(super) search: Option<Search>,
    next_freeze: u64,
    last_boundary: Option<Time>,
}

impl Journal {
    pub(super) fn restored(&mut self) {
        self.log.mark_historical();
        self.search = None;
        self.last_boundary = None;
    }
}

impl A7800Session {
    pub(in crate::a7800) fn has_debug_freezes(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debugger| !debugger.mutation.freezes.is_empty())
    }

    /// The count of changing debugger transactions since power-on.
    #[must_use]
    pub fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
    }

    pub(super) fn debug_ram(
        &self,
        space: AddressSpace,
        at: u64,
        len: usize,
    ) -> Result<&[u8], DebugError> {
        let start = usize::try_from(at).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        peek_storage(&self.system, space)?
            .get(start..end)
            .ok_or(DebugError::InvalidTarget)
    }

    pub(super) fn edit_debug_ram(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        // A claim refuses the write; opening the debugger is what ends one.
        self.admit_debug()?;
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        self.debug_ram(space, address, bytes.len())?;
        let changes = self.write_debug_ram(&[A7800MemoryWrite {
            space: physical(space)?,
            offset: address,
            bytes: bytes.to_vec(),
        }])?;
        self.record_mutation(changes, origin, EntryKind::Normal);
        Ok(())
    }

    fn write_debug_ram(
        &mut self,
        writes: &[A7800MemoryWrite],
    ) -> Result<Vec<MutationChange>, DebugError> {
        let changes = self.system.a7800_debug_write(writes).map_err(error)?;
        for change in &changes {
            match change.space {
                A7800Memory::CartRam => self.detach_divergent_battery(),
                A7800Memory::HscSram => self.detach_divergent_hsc(),
                A7800Memory::BaseRam | A7800Memory::RiotRam => {}
            }
        }
        Ok(changes
            .into_iter()
            .map(|change| MutationChange::Memory {
                space: address_space(change.space),
                address: change.offset,
                before: change.before,
                after: change.after,
            })
            .collect())
    }

    pub(super) fn poke_debug_registers(
        &mut self,
        pokes: &[RegisterPoke],
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        let pokes = pokes
            .iter()
            .map(|poke| {
                if poke.master != SALLY {
                    return Err(DebugError::InvalidTarget);
                }
                Ok((
                    register(poke.name)?,
                    u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?,
                ))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let changes = self.write_debug_registers(&pokes)?;
        self.record_mutation(changes, MutationOrigin::RegisterPoke, EntryKind::Normal);
        Ok(())
    }

    fn write_debug_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<MutationChange>, DebugError> {
        Ok(self
            .system
            .a7800_debug_poke(pokes)
            .map_err(error)?
            .into_iter()
            .map(|change| MutationChange::Register {
                master: SALLY,
                name: REGISTERS[change.register as usize].0,
                before: change.before.into(),
                after: change.after.into(),
            })
            .collect())
    }

    fn record_mutation(
        &mut self,
        changes: Vec<MutationChange>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) {
        if changes.is_empty() {
            return;
        }
        self.integrity_gate.record_outside_write();
        self.predicted = None;
        let cut = self.cut();
        let epoch = self.system.a7800_debug_epoch();
        let debugger = self.debugger();
        debugger.invalidate_resume();
        if origin != MutationOrigin::Freeze || kind != EntryKind::Normal {
            debugger.observer.step = None;
        }

        let mut entries = Vec::new();
        let mut group = Vec::new();
        let mut len = 0;
        for change in changes {
            let weight = match &change {
                MutationChange::Memory { before, .. } => before.len(),
                MutationChange::Register { .. } => 8,
            };
            if len + weight > MAX_SINGLE_TXN_BYTES {
                entries.push(TranscriptEntry {
                    seq: 0,
                    cut,
                    epoch,
                    origin,
                    changes: core::mem::take(&mut group),
                });
                len = 0;
            }
            len += weight;
            group.push(change);
        }
        entries.push(TranscriptEntry {
            seq: 0,
            cut,
            epoch,
            origin,
            changes: group,
        });
        debugger.mutation.log.append_batch(entries, kind);
    }

    pub(super) fn undo_redo_debug(&mut self, undo: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let journal = &self
            .debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .mutation;
        let entries = journal
            .log
            .head_batch(self.cut(), self.system.a7800_debug_epoch());
        let head = entries.first().ok_or(DebugError::Unavailable)?;
        if (head.kind != EntryKind::Undo) != undo {
            return Err(DebugError::Unavailable);
        }
        let origin = head.entry.origin;
        let mut writes = Vec::new();
        let mut pokes = Vec::new();
        for change in entries.iter().flat_map(|entry| &entry.entry.changes) {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    after,
                } => {
                    if self.debug_ram(*space, *address, after.len())? != after {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push(A7800MemoryWrite {
                        space: physical(*space)?,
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
                    let register = register(name)?;
                    if u64::from(self.system.a7800_debug_register(register)) != *after {
                        return Err(DebugError::Unavailable);
                    }
                    pokes.push((
                        register,
                        u32::try_from(*before).map_err(|_| DebugError::Unavailable)?,
                    ));
                }
            }
        }
        // Each producer records exclusively memory or registers in a batch.
        let changes = if writes.is_empty() {
            self.write_debug_registers(&pokes)?
        } else {
            self.write_debug_ram(&writes)?
        };
        self.record_mutation(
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

    pub(super) fn debug_transcript(&self) -> Option<TranscriptView> {
        self.admit_debug().ok()?;
        Some(
            self.debugger
                .as_ref()
                .map_or_else(TranscriptView::default, |debugger| {
                    debugger
                        .mutation
                        .log
                        .view(self.cut(), self.system.a7800_debug_epoch())
                }),
        )
    }

    pub(super) fn freeze_debug_ram(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_debug()?;
        let size = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if size == 0 {
            return Err(DebugError::InvalidTarget);
        }
        if size > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        if space == super::cpu_bus::BUS {
            return Err(DebugError::Refused);
        }
        let bytes = self.debug_ram(space, address, size)?.to_vec();
        let journal = &mut self.debugger().mutation;
        let total: usize = journal
            .freezes
            .iter()
            .map(|freeze| freeze.bytes.len())
            .sum();
        if journal.freezes.len() >= MAX_FREEZE_ENTRIES || total + size > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        if journal.freezes.iter().any(|freeze| {
            freeze.space == space
                && address < freeze.address + freeze.bytes.len() as u64
                && freeze.address < address + len
        }) {
            return Err(DebugError::InvalidTarget);
        }
        let id = journal
            .next_freeze
            .checked_add(1)
            .ok_or(DebugError::QueueFull)?;
        journal.next_freeze = id;
        journal.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    pub(super) fn unfreeze_debug_ram(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_debug()?;
        let freezes = &mut self
            .debugger
            .as_mut()
            .ok_or(DebugError::InvalidTarget)?
            .mutation
            .freezes;
        let index = freezes
            .iter()
            .position(|freeze| freeze.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        freezes.remove(index);
        Ok(())
    }

    pub(in crate::a7800) fn apply_debug_freezes(&mut self) {
        if self.speculative || self.integrity_gate.forced || !self.has_debug_freezes() {
            return;
        }
        let cut = self.cut();
        let journal = &mut self.debugger().mutation;
        if journal.last_boundary == Some(cut) {
            return;
        }
        let writes: Vec<_> =
            journal
                .freezes
                .iter()
                .flat_map(|freeze| {
                    let space = physical(freeze.space).expect("freeze uses a physical space");
                    freeze.bytes.chunks(MAX_SINGLE_TXN_BYTES).enumerate().map(
                        move |(index, bytes)| A7800MemoryWrite {
                            space,
                            offset: freeze.address + (index * MAX_SINGLE_TXN_BYTES) as u64,
                            bytes: bytes.to_vec(),
                        },
                    )
                })
                .collect();
        if let Ok(changes) = self.write_debug_ram(&writes) {
            self.debugger().mutation.last_boundary = Some(cut);
            self.record_mutation(changes, MutationOrigin::Freeze, EntryKind::Normal);
        }
    }
}
