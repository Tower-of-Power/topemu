// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 memory views, mutation and retained/rewindable debugger collection.
//!
//! The physical views use payload order for ROM and collapse the BIOS and
//! chip mirrors. A chip write shadow is available for registers actually
//! written since last-writer coverage began. Host edits never enter it.

use alloc::{boxed::Box, vec, vec::Vec};

use top_core::{
    CycleRole, ProbeEvent, System, Time,
    a5200::{
        A5200, DebugRegister, MutationError,
        debug_bus::{AccessRole, Chip, Detail, Event},
        prelude::*,
    },
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, FreezeEntry, LastWriter, MutationChange,
    MutationOrigin, TranscriptEntry, WriterOrigin,
};

use super::{
    A5200Session,
    debug::{BUS, SALLY},
};
use crate::debug::{
    a2600_collect::{Collected, Collector, Snapshot},
    memory_search::Search,
    mutation::{
        EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog, chunks,
        mos_register, mos_register_name,
    },
};

pub(super) const DRAM: AddressSpace = AddressSpace(1);
pub(super) const ROM: AddressSpace = AddressSpace(2);
pub(super) const BIOS: AddressSpace = AddressSpace(3);
pub(super) const GTIA_WRITES: AddressSpace = AddressSpace(4);
pub(super) const ANTIC_WRITES: AddressSpace = AddressSpace(5);
pub(super) const POKEY_WRITES: AddressSpace = AddressSpace(6);

pub(super) const SPACES: &[(AddressSpace, &str)] = &[
    (BUS, "CPU bus"),
    (DRAM, "DRAM"),
    (ROM, "ROM"),
    (BIOS, "BIOS"),
    (GTIA_WRITES, "GTIA write shadow"),
    (ANTIC_WRITES, "ANTIC write shadow"),
    (POKEY_WRITES, "POKEY write shadow"),
];

const CPU_LEN: usize = 0x10000;
const DRAM_LEN: usize = 0x4000;
const SHADOW_LEN: usize = 0x40;

fn shadow_space(chip: Chip) -> AddressSpace {
    match chip {
        Chip::Gtia => GTIA_WRITES,
        Chip::Antic => ANTIC_WRITES,
        Chip::Pokey => POKEY_WRITES,
    }
}

fn shadow_range(space: AddressSpace) -> Option<core::ops::Range<usize>> {
    match space {
        GTIA_WRITES => Some(0..0x20),
        ANTIC_WRITES => Some(0x20..0x30),
        POKEY_WRITES => Some(0x30..SHADOW_LEN),
        _ => None,
    }
}

pub(super) fn writer_storage(space: AddressSpace, addr: u64) -> Option<(AddressSpace, u64)> {
    let addr = usize::try_from(addr).ok()?;
    match space {
        BUS => match addr {
            0..DRAM_LEN => Some((DRAM, addr as u64)),
            0xc000..=0xcfff => Some((GTIA_WRITES, (addr & 0x1f) as u64)),
            0xd400..=0xd4ff => Some((ANTIC_WRITES, (addr & 0x0f) as u64)),
            0xe800..=0xefff => Some((POKEY_WRITES, (addr & 0x0f) as u64)),
            _ => None,
        },
        DRAM if addr < DRAM_LEN => Some((DRAM, addr as u64)),
        _ if addr < shadow_range(space)?.len() => Some((space, addr as u64)),
        _ => None,
    }
}

fn writer_index(space: AddressSpace, offset: usize) -> Option<usize> {
    if space == DRAM {
        return (offset < DRAM_LEN).then_some(offset);
    }
    let range = shadow_range(space)?;
    (offset < range.len()).then(|| DRAM_LEN + range.start + offset)
}

struct Writers {
    from: Time,
    through: Time,
    bytes: Vec<Option<AppliedWrite>>,
}

impl Writers {
    fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            bytes: vec![None; DRAM_LEN + SHADOW_LEN],
        }
    }
}

#[derive(Default)]
pub(super) struct Memory {
    log: MutationLog,
    freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    pub(super) search: Option<Box<Search>>,
    pub(super) collected: Collected,
    observed_until: Option<Time>,
    writers: Option<Writers>,
}

#[derive(Default)]
pub(super) struct Observation {
    pub(super) collector: Option<Box<Collector>>,
    writes: Option<Vec<(usize, AppliedWrite)>>,
    pc: Option<u32>,
}

pub(super) struct Mark {
    collector: Option<Snapshot>,
    writes: usize,
    pc: Option<u32>,
}

impl Observation {
    pub(super) const fn enabled(&self) -> bool {
        self.collector.is_some() || self.writes.is_some()
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            collector: self.collector.as_ref().map(|collector| collector.mark()),
            writes: self.writes.as_ref().map_or(0, Vec::len),
            pc: self.pc,
        }
    }

    pub(super) fn rewind(&mut self, mark: &Mark) {
        if let (Some(collector), Some(snapshot)) = (&mut self.collector, &mark.collector) {
            collector.rewind(snapshot);
        }
        if let Some(writes) = &mut self.writes {
            writes.truncate(mark.writes);
        }
        self.pc = mark.pc;
    }

    pub(super) fn probe<P>(
        &mut self,
        event: &ProbeEvent,
        ctx: &top_core::a5200::debug_bus::Context<P>,
    ) {
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                self.pc = Some(pc);
                if let Some(collector) = &mut self.collector {
                    collector.registers(ctx.registers);
                    collector.insn(pc, at);
                }
            }
            ProbeEvent::InsnEnd { at, .. } => {
                self.pc = None;
                if let Some(collector) = &mut self.collector {
                    collector.instruction_end(at);
                }
            }
            ProbeEvent::After {
                addr,
                kind,
                data,
                at,
                ..
            } => {
                if let Some(role) = ctx.access_role {
                    // Tracking can start after grant, and a register edit can
                    // redirect a granted opcode before its first bus strobe.
                    let start_at_fetch = role == AccessRole::Opcode && self.pc != Some(addr);
                    if start_at_fetch {
                        self.pc = Some(addr);
                    } else if role == AccessRole::Dummy && kind == top_core::CycleKind::Fetch {
                        // A discarded opcode starts an interrupt or reset
                        // sequence, which has no guest instruction as writer.
                        self.pc = None;
                    }
                    if let Some(collector) = &mut self.collector {
                        if start_at_fetch {
                            collector.registers(ctx.registers);
                            collector.insn(addr, at);
                        }
                        let role = match role {
                            AccessRole::Opcode => CycleRole::Opcode,
                            AccessRole::Operand => CycleRole::Operand,
                            AccessRole::Dummy => CycleRole::Dummy,
                            AccessRole::Data
                            | AccessRole::StackPush
                            | AccessRole::StackPull
                            | AccessRole::Vector => CycleRole::Data,
                        };
                        collector.note(role, ctx.backing);
                        collector.cycle(kind, data.to_le_bytes()[0]);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn event(&mut self, event: Event) {
        match event.detail {
            Detail::Reset => {
                self.pc = None;
                if let Some(collector) = &mut self.collector {
                    collector.reset();
                }
            }
            Detail::InterruptEntry { source, .. } => {
                if let Some(collector) = &mut self.collector {
                    collector.interrupt(source);
                }
            }
            Detail::Write {
                address,
                value,
                register,
            } => {
                if let Some(writes) = &mut self.writes {
                    let (space, offset) = register
                        .map_or((DRAM, usize::from(address)), |(chip, offset)| {
                            (shadow_space(chip), usize::from(offset))
                        });
                    if let Some(index) = writer_index(space, offset) {
                        writes.push((
                            index,
                            AppliedWrite {
                                origin: self.pc.map_or(WriterOrigin::Unknown, |pc| {
                                    WriterOrigin::Instruction { pc }
                                }),
                                source: SALLY,
                                lanes: 0,
                                value: u64::from(value),
                                at: event.at,
                            },
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}

impl Memory {
    pub(super) fn begin(&mut self, observation: &mut Observation, cut: Time) {
        let continuous = self.observed_until == Some(cut);
        if !continuous {
            observation.pc = None;
        }
        self.collected.begin(&mut observation.collector, continuous);
    }

    pub(super) fn end(&mut self, observation: &mut Observation, cut: Time, kept: bool) {
        self.observed_until = kept.then_some(cut);
        self.collected
            .end(&mut observation.collector, cut, kept, SALLY);
        if let Some(writes) = &mut observation.writes {
            if kept && let Some(writers) = &mut self.writers {
                for (index, write) in writes.drain(..) {
                    writers.bytes[index] = Some(write);
                }
                writers.through = cut;
            }
            writes.clear();
        }
    }

    pub(super) fn timeline_changed(&mut self, observation: Option<&mut Observation>, cut: Time) {
        self.observed_until = None;
        self.log.mark_historical();
        self.search = None;
        if let Some(observation) = observation {
            observation.pc = None;
            self.collected.timeline_changed(&mut observation.collector);
        }
        if self.writers.is_some() {
            self.writers = Some(Writers::new(cut));
        }
    }

    pub(super) const fn tracking(&self) -> bool {
        self.writers.is_some()
    }

    pub(super) fn set_tracking(&mut self, observation: &mut Observation, cut: Time, enabled: bool) {
        if self.tracking() != enabled {
            self.writers = enabled.then(|| Writers::new(cut));
            observation.writes = enabled.then(Vec::new);
        }
    }

    pub(super) fn detach(&mut self, observation: &mut Observation) {
        self.collected.clear(&mut observation.collector);
        self.set_tracking(observation, Time::md(0), false);
        self.observed_until = None;
    }

    pub(super) fn writer(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        let index = usize::try_from(offset)
            .ok()
            .and_then(|offset| writer_index(space, offset))
            .ok_or(DebugError::InvalidTarget)?;
        let writers = self.writers.as_ref().ok_or(DebugError::Unavailable)?;
        let (from, through) = (writers.from, writers.through);
        Ok(writers.bytes[index].map_or(
            LastWriter::UnknownBeforeCoverage { from, through },
            |write| LastWriter::Covered {
                from,
                through,
                write,
            },
        ))
    }

    pub(super) fn clear_freezes(&mut self) {
        self.freezes.clear();
    }

    fn account(
        &mut self,
        system: &System<A5200>,
        changes: Vec<MutationChange>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) {
        if changes.is_empty() {
            return;
        }
        let entries = chunks(changes)
            .into_iter()
            .map(|changes| TranscriptEntry {
                seq: 0,
                cut: system.cut(),
                epoch: system.a5200_debug_epoch(),
                origin,
                changes,
            })
            .collect();
        self.log.append_batch(entries, kind);
    }
}

fn map(error: MutationError) -> DebugError {
    match error {
        MutationError::InvalidTarget => DebugError::InvalidTarget,
        MutationError::Provisional => DebugError::Refused,
        MutationError::Unavailable => DebugError::Unavailable,
    }
}

fn range(address: u64, len: usize, total: usize) -> Result<core::ops::Range<usize>, DebugError> {
    let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
    let end = start
        .checked_add(len)
        .filter(|end| *end <= total)
        .ok_or(DebugError::InvalidTarget)?;
    Ok(start..end)
}

impl A5200Session {
    pub(super) fn memory_len_at(&self, space: AddressSpace) -> Option<usize> {
        match space {
            BUS => Some(CPU_LEN),
            DRAM => Some(DRAM_LEN),
            ROM => Some(self.system.a5200_rom().len()),
            BIOS => Some(self.system.a5200_bios().len()),
            _ => shadow_range(space).map(|range| range.len()),
        }
    }

    pub(super) fn peek_memory(
        &self,
        space: AddressSpace,
        address: u64,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let view = self.memory_len_at(space).ok_or(DebugError::InvalidTarget)?;
        let bounds = range(address, out.len(), view)?;
        match space {
            BUS => {
                for (byte, offset) in out.iter_mut().zip(bounds) {
                    *byte = self
                        .system
                        .a5200_peek(u16::try_from(offset).map_err(|_| DebugError::InvalidTarget)?);
                }
            }
            DRAM => out.copy_from_slice(&self.system.a5200_dram()[bounds]),
            ROM => out.copy_from_slice(&self.system.a5200_rom()[bounds]),
            BIOS => out.copy_from_slice(&self.system.a5200_bios()[bounds]),
            _ => {
                let mut bytes = Vec::with_capacity(out.len());
                for offset in bounds {
                    let LastWriter::Covered { write, .. } =
                        self.staging.memory.writer(space, offset as u64)?
                    else {
                        return Err(DebugError::Unavailable);
                    };
                    bytes.push(write.value.to_le_bytes()[0]);
                }
                out.copy_from_slice(&bytes);
            }
        }
        Ok(())
    }

    pub(super) fn admit_mutation(&self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if !self.system.a5200_debug_canonical() {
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
        let limit = match space {
            BUS => CPU_LEN,
            DRAM => DRAM_LEN,
            ROM | BIOS | GTIA_WRITES | ANTIC_WRITES | POKEY_WRITES => {
                return Err(DebugError::Refused);
            }
            _ => return Err(DebugError::Unsupported),
        };
        let bounds = range(address, bytes.len(), limit)?;
        if bounds.end > DRAM_LEN {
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
        let ram = self.system.a5200_dram();
        let changes: Vec<_> = writes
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
        if self.system.a5200_debug_write(writes).map_err(map)? {
            self.staging
                .memory
                .account(&self.system, changes, origin, kind);
            self.mutated(origin, kind);
        }
        Ok(())
    }

    pub(super) fn mutate_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
        kind: EntryKind,
    ) -> Result<(), DebugError> {
        let changes = self.system.a5200_debug_poke(pokes).map_err(map)?;
        if !changes.is_empty() {
            let changes = changes
                .into_iter()
                .map(|(id, before, after)| MutationChange::Register {
                    master: SALLY,
                    name: mos_register_name(id),
                    before: u64::from(before),
                    after: u64::from(after),
                })
                .collect();
            self.staging
                .memory
                .account(&self.system, changes, MutationOrigin::RegisterPoke, kind);
            self.mutated(MutationOrigin::RegisterPoke, kind);
        }
        Ok(())
    }

    fn mutated(&mut self, origin: MutationOrigin, kind: EntryKind) {
        self.integrity_gate.record_outside_write();
        self.staging.recording = None;
        self.staging.ahead = None;
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.invalidate_history();
            if origin != MutationOrigin::Freeze || kind != EntryKind::Normal {
                inspect.obs.step = None;
            }
            if origin == MutationOrigin::RegisterPoke {
                inspect.obs.memory.pc = None;
                if let Some(collector) = &mut inspect.obs.memory.collector {
                    collector.forget();
                }
                self.staging.memory.observed_until = None;
            }
        }
        self.detach_idle_observer();
    }

    pub(super) fn memory_edit_history(&self) -> top_host_api::TranscriptView {
        self.staging
            .memory
            .log
            .view(self.cut(), self.system.a5200_debug_epoch())
    }

    pub(super) fn reverse_memory_edit(&mut self, undo: bool) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let batch = self
            .staging
            .memory
            .log
            .head_batch(self.cut(), self.system.a5200_debug_epoch());
        let Some(head) = batch
            .first()
            .filter(|head| (head.kind != EntryKind::Undo) == undo)
        else {
            return Err(DebugError::Unavailable);
        };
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
                    let bounds = range(*address, after.len(), DRAM_LEN)?;
                    if self.system.a5200_dram()[bounds.clone()] != after[..] {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push((bounds.start, before.clone()));
                }
                MutationChange::Register {
                    name,
                    before,
                    after,
                    ..
                } => {
                    let id = mos_register(name)?;
                    if u64::from(self.system.a5200_debug_register(id)) != *after {
                        return Err(DebugError::Unavailable);
                    }
                    pokes.push((
                        id,
                        u32::try_from(*before).map_err(|_| DebugError::Unavailable)?,
                    ));
                }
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
        let bounds = range(address, len, DRAM_LEN)?;
        if bounds.is_empty() {
            return Err(DebugError::InvalidTarget);
        }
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
            bytes: self.system.a5200_dram()[bounds].to_vec(),
        });
        Ok(id)
    }

    pub(super) fn frozen_dram(&self) -> &[FreezeEntry] {
        &self.staging.memory.freezes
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

    pub(super) fn apply_dram_freezes(&mut self) {
        if self.staging.memory.freezes.is_empty() || self.admit_mutation().is_err() {
            return;
        }
        let mut image = self.system.a5200_dram().to_vec();
        for freeze in &self.staging.memory.freezes {
            if let Ok(bounds) = range(freeze.address, freeze.bytes.len(), DRAM_LEN) {
                image[bounds].copy_from_slice(&freeze.bytes);
            }
        }
        let writes: Vec<_> = image
            .chunks(MAX_SINGLE_TXN_BYTES)
            .zip(self.system.a5200_dram().chunks(MAX_SINGLE_TXN_BYTES))
            .enumerate()
            .filter(|(_, (after, before))| after != before)
            .map(|(chunk, (after, _))| (chunk * MAX_SINGLE_TXN_BYTES, after.to_vec()))
            .collect();
        let _ = self.apply_ram_edit(&writes, MutationOrigin::Freeze, EntryKind::Normal);
    }
}
