// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free PCE memory views and same-cut debugger transactions.

use alloc::{collections::BTreeMap, vec::Vec};

use top_core::{
    System,
    pce::{Pce, PceBase, PceCpuView, PceRegisters, PceSpace, StorageByte, prelude::*},
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, FreezeEntry, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, MutationChange, MutationOrigin,
    PCE_LOGICAL_SPACE, PCE_PHYSICAL_SPACE, Register, RegisterPoke, SourceId, TranscriptEntry,
    TranscriptView, WriterOrigin,
};

use super::{PceSession, check_source, read};
use crate::debug::{
    memory_search::Search,
    mutation::{
        EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog,
    },
};

pub(super) const EXTRA_RAM: [(PceSpace, &str); 5] = [
    (PceSpace::CardRam, "HuCard RAM"),
    (PceSpace::BackupRam, "Backup RAM"),
    (PceSpace::CdWorkRam, "CD work RAM"),
    (PceSpace::SuperRam, "Super System RAM"),
    (PceSpace::AdpcmRam, "ADPCM RAM"),
];

const SPACES: [PceSpace; 24] = [
    PceSpace::Logical,
    PceSpace::Physical,
    PceSpace::Wram,
    PceSpace::Card,
    PceSpace::Video,
    PceSpace::Sound,
    PceSpace::Timer,
    PceSpace::Input,
    PceSpace::Interrupt,
    PceSpace::Vram,
    PceSpace::Satb,
    PceSpace::Palette,
    PceSpace::VdcRegisters,
    PceSpace::Vram1,
    PceSpace::Satb1,
    PceSpace::VdcRegisters1,
    PceSpace::VpcRegisters,
    PceSpace::ArcadeRam,
    PceSpace::ArcadePorts,
    PceSpace::CardRam,
    PceSpace::BackupRam,
    PceSpace::CdWorkRam,
    PceSpace::SuperRam,
    PceSpace::AdpcmRam,
];

const fn space_id(space: PceSpace) -> AddressSpace {
    AddressSpace(space as u32)
}

pub(super) fn memory_space(space: AddressSpace) -> Option<PceSpace> {
    SPACES
        .into_iter()
        .find(|&candidate| space_id(candidate) == space)
}

const fn word_space(space: PceSpace) -> bool {
    matches!(
        space,
        PceSpace::Vram
            | PceSpace::Vram1
            | PceSpace::Satb
            | PceSpace::Satb1
            | PceSpace::Palette
            | PceSpace::VdcRegisters
            | PceSpace::VdcRegisters1
    )
}

pub(super) fn length(system: &System<Pce>, space: AddressSpace) -> Option<u64> {
    let space = memory_space(space)?;
    if let Some(bytes) = system.pce_debug_bytes(space) {
        return Some(bytes.len() as u64);
    }
    let entry = system
        .pce_spaces()
        .into_iter()
        .find(|entry| entry.id == space)?;
    Some(u64::from(entry.len) * if word_space(space) { 2 } else { 1 })
}

pub(super) fn editable(system: &System<Pce>, space: AddressSpace) -> Option<&[u8]> {
    let space = memory_space(space)?;
    (space != PceSpace::Card).then_some(())?;
    system.pce_debug_bytes(space)
}

fn video_byte(
    system: &System<Pce>,
    space: PceSpace,
    address: u64,
) -> Option<top_core::pce::PceVideoByte> {
    let (word, lane) = if word_space(space) {
        (address / 2, address.to_le_bytes()[0] & 1)
    } else {
        (address, 0)
    };
    system.pce_peek_video(space, u16::try_from(word).ok()?, lane)
}

pub(super) fn storage(system: &System<Pce>, space: PceSpace, address: u64) -> Option<StorageByte> {
    if let Some(bytes) = system.pce_debug_bytes(space) {
        bytes.get(usize::try_from(address).ok()?)?;
        Some(StorageByte {
            id: system.pce_debug_storage_id(space)?,
            offset: u32::try_from(address).ok()?,
            lane: 0,
        })
    } else {
        video_byte(system, space, address)?.storage
    }
}

pub(super) fn mapped(
    system: &System<Pce>,
    space: AddressSpace,
    address: u64,
) -> Option<(PceSpace, StorageByte)> {
    let peek = match space {
        PCE_LOGICAL_SPACE => system.pce_peek_logical(u16::try_from(address).ok()?),
        PCE_PHYSICAL_SPACE if address < 0x20_0000 => {
            system.pce_peek_physical(u32::try_from(address).ok()?)
        }
        _ => return None,
    };
    Some((peek.space, peek.storage?))
}

fn read_byte(system: &System<Pce>, space: PceSpace, address: u32) -> Option<u8> {
    let base = match space {
        PceSpace::Logical => {
            return Some(read(
                system.pce_peek_logical(u16::try_from(address).ok()?).value,
            ));
        }
        PceSpace::Physical => 0,
        PceSpace::Video => {
            let vdc = if system.pce_profile().base == PceBase::SuperGrafx {
                32
            } else {
                4
            };
            if address < vdc {
                0x1f_e000
            } else {
                0x1f_e400 - vdc
            }
        }
        PceSpace::Sound => 0x1f_e800,
        PceSpace::Timer => 0x1f_ec00,
        PceSpace::Input => 0x1f_f000,
        PceSpace::Interrupt => 0x1f_f400,
        PceSpace::ArcadePorts => return system.pce_arcade_port(address).map(read),
        _ => return video_byte(system, space, u64::from(address)).map(|byte| byte.value),
    };
    Some(read(system.pce_peek_physical(base + address).value))
}

pub(super) fn peek(
    system: &System<Pce>,
    space: AddressSpace,
    address: u64,
    out: &mut [u8],
) -> Result<(), DebugError> {
    let len = length(system, space).ok_or(DebugError::Unsupported)?;
    let end = address
        .checked_add(out.len() as u64)
        .filter(|&end| end <= len)
        .ok_or(DebugError::InvalidTarget)?;
    let space = memory_space(space).ok_or(DebugError::Unsupported)?;
    if let Some(bytes) = system.pce_debug_bytes(space) {
        out.copy_from_slice(
            bytes
                .get(range(address, out.len())?)
                .ok_or(DebugError::InvalidTarget)?,
        );
        return Ok(());
    }
    let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
    let end = u32::try_from(end).map_err(|_| DebugError::InvalidTarget)?;
    for (address, byte) in (start..end).zip(out) {
        // Unimplemented register slots appear undriven in the native views.
        *byte = read_byte(system, space, address).unwrap_or(0xff);
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct MemoryTools {
    log: MutationLog,
    next_freeze: u64,
    pub freezes: Vec<FreezeEntry>,
    pub search: Option<Search>,
}

impl MemoryTools {
    pub(super) fn timeline_changed(&mut self) {
        self.log.mark_historical();
        self.search = None;
    }

    pub(super) fn transcript(&self, system: &System<Pce>) -> TranscriptView {
        self.log.view(system.cut(), system.pce_debug_epoch())
    }

    fn account(
        &mut self,
        system: &System<Pce>,
        origin: MutationOrigin,
        kind: EntryKind,
        changes: Vec<MutationChange>,
    ) {
        self.log.append(
            TranscriptEntry {
                seq: 0,
                cut: system.cut(),
                epoch: system.pce_debug_epoch(),
                origin,
                changes,
            },
            kind,
        );
    }

    pub(super) fn search_start(
        &mut self,
        system: &System<Pce>,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        let bytes = editable(system, request.space).ok_or(DebugError::Refused)?;
        let search = Search::start(request, system.cut(), bytes)?;
        let summary = search.summary();
        self.search = Some(search);
        Ok(summary)
    }

    pub(super) fn search_refine(
        &mut self,
        system: &System<Pce>,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let search = self.search.as_mut().ok_or(DebugError::Unavailable)?;
        let bytes = editable(system, search.space()).ok_or(DebugError::Unavailable)?;
        search.refine(refinement, system.cut(), bytes)
    }

    pub(super) fn freeze_result(
        &mut self,
        system: &System<Pce>,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
        let space = search.space();
        let bytes = editable(system, space).ok_or(DebugError::Unavailable)?;
        let len = search.verify_freeze(revision, system.cut(), address, bytes)?;
        self.add_freeze(system, space, address, len)
    }

    pub(super) fn add_freeze(
        &mut self,
        system: &System<Pce>,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if len == 0 || len > MAX_FREEZE_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let bytes = editable(system, space)
            .ok_or(DebugError::Refused)?
            .get(range(address, len)?)
            .ok_or(DebugError::InvalidTarget)?;
        let used: usize = self.freezes.iter().map(|entry| entry.bytes.len()).sum();
        if self.freezes.len() >= MAX_FREEZE_ENTRIES || used + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        let id = self
            .next_freeze
            .checked_add(1)
            .ok_or(DebugError::QueueFull)?;
        self.next_freeze = id;
        self.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes: bytes.to_vec(),
        });
        Ok(id)
    }

    pub(super) fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let index = self
            .freezes
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        self.freezes.remove(index);
        Ok(())
    }
}

fn range(address: u64, len: usize) -> Result<core::ops::Range<usize>, DebugError> {
    let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
    let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
    Ok(start..end)
}

#[derive(Clone, Copy)]
enum CpuRegister {
    A,
    X,
    Y,
    Stack,
    Status,
    Pc,
    Mpr(usize),
}

const REGS: [(&str, CpuRegister); 14] = [
    ("A", CpuRegister::A),
    ("X", CpuRegister::X),
    ("Y", CpuRegister::Y),
    ("S", CpuRegister::Stack),
    ("P", CpuRegister::Status),
    ("PC", CpuRegister::Pc),
    ("MPR0", CpuRegister::Mpr(0)),
    ("MPR1", CpuRegister::Mpr(1)),
    ("MPR2", CpuRegister::Mpr(2)),
    ("MPR3", CpuRegister::Mpr(3)),
    ("MPR4", CpuRegister::Mpr(4)),
    ("MPR5", CpuRegister::Mpr(5)),
    ("MPR6", CpuRegister::Mpr(6)),
    ("MPR7", CpuRegister::Mpr(7)),
];

impl CpuRegister {
    fn get(self, cpu: PceRegisters) -> u64 {
        match self {
            Self::A => cpu.a.into(),
            Self::X => cpu.x.into(),
            Self::Y => cpu.y.into(),
            Self::Stack => cpu.s.into(),
            Self::Status => cpu.p.into(),
            Self::Pc => cpu.pc.into(),
            Self::Mpr(page) => cpu.mpr[page].into(),
        }
    }

    fn set(self, cpu: &mut PceRegisters, value: u64) -> Result<(), DebugError> {
        if matches!(self, Self::Pc) {
            cpu.pc = u16::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        } else {
            let value = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
            match self {
                Self::A => cpu.a = value,
                Self::X => cpu.x = value,
                Self::Y => cpu.y = value,
                Self::Stack => cpu.s = value,
                Self::Status => cpu.p = value & !0x10,
                Self::Mpr(page) => cpu.mpr[page] = value,
                Self::Pc => unreachable!(),
            }
        }
        Ok(())
    }
}

pub(super) fn register_rows(cpu: PceCpuView) -> Vec<Register> {
    let mut regs: Vec<_> = REGS
        .into_iter()
        .map(|(name, register)| Register {
            name,
            value: register.get(cpu.registers),
            bits: if matches!(register, CpuRegister::Pc) {
                16
            } else {
                8
            },
        })
        .collect();
    regs.extend([
        Register {
            name: "Speed",
            value: cpu.speed as u64,
            bits: 1,
        },
        Register {
            name: "Timer counter",
            value: u64::from(cpu.timer_counter),
            bits: 7,
        },
        Register {
            name: "Timer reload",
            value: u64::from(cpu.timer_reload),
            bits: 7,
        },
        Register {
            name: "Timer prescale",
            value: u64::from(cpu.timer_prescale),
            bits: 11,
        },
        Register {
            name: "Timer enabled",
            value: u64::from(cpu.timer_enabled),
            bits: 1,
        },
        Register {
            name: "IRQ requests",
            value: u64::from(cpu.raw_requests),
            bits: 3,
        },
        Register {
            name: "IRQ mask",
            value: u64::from(cpu.mask),
            bits: 3,
        },
        Register {
            name: "NMI",
            value: u64::from(cpu.irq_pins.nmi),
            bits: 1,
        },
    ]);
    regs
}

fn register(name: &str) -> Result<CpuRegister, DebugError> {
    REGS.into_iter()
        .find_map(|(candidate, register)| name.eq_ignore_ascii_case(candidate).then_some(register))
        .ok_or(DebugError::Refused)
}

fn memory_changes(
    system: &System<Pce>,
    space: AddressSpace,
    address: u64,
    bytes: &[u8],
) -> Result<Vec<MutationChange>, DebugError> {
    if bytes.len() > MAX_SINGLE_TXN_BYTES {
        return Err(DebugError::InvalidTarget);
    }
    if let Some(ram) = editable(system, space) {
        let before = ram
            .get(range(address, bytes.len())?)
            .ok_or(DebugError::InvalidTarget)?;
        return Ok(change(space, address, before, bytes).into_iter().collect());
    }
    if !matches!(space, PCE_LOGICAL_SPACE | PCE_PHYSICAL_SPACE) {
        return Err(DebugError::Refused);
    }
    let mut plan = BTreeMap::new();
    for (issued, &after) in range(address, bytes.len())?.zip(bytes) {
        let (target, storage) = mapped(system, space, issued as u64).ok_or(DebugError::Refused)?;
        if !matches!(
            target,
            PceSpace::Wram | PceSpace::Card | PceSpace::Expansion
        ) {
            return Err(DebugError::Refused);
        }
        let resolved = system
            .pce_storage_space(storage.id)
            .ok_or(DebugError::Refused)?;
        if matches!(resolved, PceSpace::ArcadeRam | PceSpace::AdpcmRam) {
            return Err(DebugError::Refused);
        }
        let id = space_id(resolved);
        let before = *editable(system, id)
            .and_then(|ram| ram.get(storage.offset as usize))
            .ok_or(DebugError::Refused)?;
        plan.insert((id.0, u64::from(storage.offset)), (before, after));
    }
    Ok(memory_diff(plan))
}

fn memory_diff(plan: BTreeMap<(u32, u64), (u8, u8)>) -> Vec<MutationChange> {
    let mut changes = Vec::new();
    for ((id, offset), (before, after)) in plan {
        if before == after {
            continue;
        }
        if let Some(MutationChange::Memory {
            space,
            address,
            before: old,
            after: new,
        }) = changes.last_mut()
            && space.0 == id
            && *address + old.len() as u64 == offset
        {
            old.push(before);
            new.push(after);
        } else {
            changes.extend(change(AddressSpace(id), offset, &[before], &[after]));
        }
    }
    changes
}

fn change(
    space: AddressSpace,
    address: u64,
    before: &[u8],
    after: &[u8],
) -> Option<MutationChange> {
    (before != after).then(|| MutationChange::Memory {
        space,
        address,
        before: before.to_vec(),
        after: after.to_vec(),
    })
}

impl PceSession {
    pub(in crate::pce) fn apply_pce_freezes(&mut self) {
        if self.debugger.memory.freezes.is_empty() {
            return;
        }
        let mut plan = BTreeMap::new();
        for entry in &self.debugger.memory.freezes {
            let Some(current) = editable(&self.system, entry.space)
                .and_then(|ram| ram.get(range(entry.address, entry.bytes.len()).ok()?))
            else {
                continue;
            };
            for (offset, (&before, &after)) in
                (entry.address..).zip(current.iter().zip(&entry.bytes))
            {
                // In an overlap, only the newest freeze reaches the guest.
                plan.insert((entry.space.0, offset), (before, after));
            }
        }
        let changes = memory_diff(plan);
        let _ = self.apply_pce_changes(changes, MutationOrigin::Freeze, EntryKind::Normal);
    }

    pub(super) fn edit_pce_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        let changes = memory_changes(&self.system, space, address, bytes)?;
        self.apply_pce_changes(changes, origin, EntryKind::Normal)
    }

    pub(super) fn edit_pce_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let before = self.system.pce_cpu().registers;
        let mut after = before;
        for poke in pokes {
            check_source(poke.master)?;
            register(poke.name)?.set(&mut after, poke.value)?;
        }
        let mut changes = Vec::new();
        for (name, register) in REGS {
            let before = register.get(before);
            let after = register.get(after);
            if before != after {
                changes.push(MutationChange::Register {
                    master: super::PCE_CPU_SOURCE,
                    name,
                    before,
                    after,
                });
            }
        }
        self.apply_pce_changes(changes, MutationOrigin::RegisterPoke, EntryKind::Normal)
    }

    pub(super) fn restore_pce_edit(&mut self, undo: bool) -> Result<(), DebugError> {
        let head = self
            .debugger
            .memory
            .log
            .head(self.cut(), self.system.pce_debug_epoch())
            .filter(|head| (head.kind != EntryKind::Undo) == undo)
            .ok_or(DebugError::Unavailable)?;
        let origin = head.entry.origin;
        let mut changes = head.entry.changes.clone();
        for change in &mut changes {
            match change {
                MutationChange::Memory { before, after, .. } => core::mem::swap(before, after),
                MutationChange::Register { before, after, .. } => core::mem::swap(before, after),
            }
        }
        self.apply_pce_changes(
            changes,
            origin,
            if undo {
                EntryKind::Undo
            } else {
                EntryKind::Redo
            },
        )
    }

    fn apply_pce_changes(
        &mut self,
        changes: Vec<MutationChange>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<(), DebugError> {
        if changes.is_empty() {
            return Ok(());
        }
        let current = self.system.pce_cpu().registers;
        let mut updated = current;
        for change in &changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    ..
                } => {
                    let bytes = editable(&self.system, *space).ok_or(DebugError::Unavailable)?;
                    if bytes.get(range(*address, before.len())?) != Some(before.as_slice()) {
                        return Err(DebugError::Unavailable);
                    }
                }
                MutationChange::Register {
                    name,
                    before,
                    after,
                    ..
                } => {
                    let register = register(name)?;
                    if register.get(current) != *before {
                        return Err(DebugError::Unavailable);
                    }
                    register.set(&mut updated, *after)?;
                }
            }
        }
        if updated != current {
            self.system
                .pce_set_registers(updated)
                .map_err(|_| DebugError::Refused)?;
            self.debugger.exec.obs.forget_fetch();
            self.debugger.exec.obs.capture_gap();
            self.debugger.exec.obs.step = None;
        }
        let at = self.cut();
        for change in &changes {
            let MutationChange::Memory {
                space,
                address,
                before,
                after,
            } = change
            else {
                continue;
            };
            let space = memory_space(*space).ok_or(DebugError::InvalidTarget)?;
            let offset = range(*address, after.len())?.start;
            if !self.system.pce_debug_write(space, offset, after) {
                return Err(DebugError::Unavailable);
            }
            if let Some(writers) = &mut self.debugger.exec.obs.writers {
                for (offset, (&old, &new)) in before.iter().zip(after).enumerate() {
                    if old != new
                        && let Some(storage) =
                            storage(&self.system, space, *address + offset as u64)
                    {
                        writers.record(
                            storage,
                            AppliedWrite {
                                origin: WriterOrigin::DebugMutation,
                                source: SourceId(u32::MAX),
                                lanes: 1,
                                value: u64::from(new),
                                at,
                            },
                        );
                    }
                }
            }
        }
        self.save_confirmable = None;
        self.debugger.exec.invalidate_history();
        self.debugger
            .memory
            .account(&self.system, origin, kind, changes);
        Ok(())
    }
}
