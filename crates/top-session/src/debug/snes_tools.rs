// SPDX-License-Identifier: MPL-2.0
//! SNES physical memory tools. Search samples and freeze registrations are
//! session metadata. Freeze reassertion goes through the mutation gate at
//! field boundaries. Writer coverage begins at the attachment cut.
//! PPU provenance describes register strobes. The board's raster
//! witness does not expose a PPU memory commit address.

use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};

use top_core::snes::{
    BusBeat, Memory, SnesAddressMap, SnesDebugExt, SnesMemoryWrite, witness::BusSource,
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, FreezeEntry, MutationOrigin, SourceId, WriterOrigin,
    snes::{
        ARAM, CGRAM, CPU, HDMA_CHANNELS, LOGICAL, MDMA_CHANNELS, OAM, PPU_PORTS, ROM, SMP_LOGICAL,
        SRAM, VRAM, WRAM,
    },
};

use super::{
    memory_search::Search,
    mutation::{EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES},
    snes::SnesDebugSession,
    snes_capture::{SnesProfiler, SnesTrace},
    snes_mutation::{region_for, space_for},
    writers::PhysicalWriters,
};

pub(super) const EDITABLE: [AddressSpace; 6] = [WRAM, SRAM, ARAM, VRAM, CGRAM, OAM];

#[derive(Default)]
pub(super) struct SnesTools {
    pub(super) search: Option<Box<Search>>,
    pub(super) writers: Option<PhysicalWriters>,
    pub(super) freezes: Vec<FreezeEntry>,
    pub(super) trace: Option<Box<SnesTrace>>,
    pub(super) trace_epoch: u64,
    pub(super) trace_seq: u64,
    pub(super) profiler: Option<Box<SnesProfiler>>,
    pub(super) profile_epoch: u64,
    next_freeze: u64,
}

impl SnesTools {
    /// Remove every tool. Epochs still advance, so a stale view is told apart.
    pub(super) fn disarm(&mut self) {
        if let Some(trace) = self.trace.take() {
            self.trace_seq = trace.ring.next_seq();
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
        }
        if self.profiler.take().is_some() {
            self.profile_epoch = self.profile_epoch.wrapping_add(1);
        }
        self.search = None;
        self.writers = None;
        self.freezes.clear();
    }
}

#[must_use]
pub(super) const fn physical_writer_space(space: AddressSpace) -> bool {
    matches!(space, WRAM | SRAM | ARAM | PPU_PORTS)
}

impl SnesDebugSession {
    pub(super) fn search_storage(&self, space: AddressSpace) -> Result<&[u8], DebugError> {
        let region = region_for(space).ok_or(DebugError::InvalidTarget)?;
        let bytes = self.system.snes_memory(region);
        if bytes.is_empty() {
            return Err(DebugError::Unavailable);
        }
        Ok(bytes)
    }

    pub(super) fn register_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        if matches!(space, LOGICAL | SMP_LOGICAL | ROM) {
            return Err(DebugError::Refused);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(len)
            .filter(|_| len != 0)
            .ok_or(DebugError::InvalidTarget)?;
        let bytes = self
            .search_storage(space)?
            .get(start..end)
            .ok_or(DebugError::InvalidTarget)?;
        let frozen_bytes: usize = self
            .tools
            .freezes
            .iter()
            .map(|freeze| freeze.bytes.len())
            .sum();
        if self.tools.freezes.len() >= MAX_FREEZE_ENTRIES
            || len > MAX_FREEZE_BYTES.saturating_sub(frozen_bytes)
        {
            return Err(DebugError::QueueFull);
        }
        let bytes = bytes.to_vec();
        let id = self.tools.next_freeze.max(1);
        self.tools.next_freeze = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        self.tools.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    /// The merged memory image of every registered freeze.
    fn freeze_writes(&self) -> Result<Vec<SnesMemoryWrite>, DebugError> {
        // Keep a single final image per byte. Later registrations take
        // precedence, and each byte appears only once in the undo batch.
        let mut image = BTreeMap::new();
        for freeze in &self.tools.freezes {
            let start = usize::try_from(freeze.address).map_err(|_| DebugError::InvalidTarget)?;
            for (offset, &byte) in (start..).zip(&freeze.bytes) {
                image.insert((freeze.space.0, offset), byte);
            }
        }
        let mut writes: Vec<SnesMemoryWrite> = Vec::new();
        for ((space, offset), byte) in image {
            let region = region_for(AddressSpace(space)).ok_or(DebugError::InvalidTarget)?;
            if let Some(last) = writes.last_mut()
                && last.region == region
                && last.offset + last.bytes.len() == offset
                && last.bytes.len() < MAX_SINGLE_TXN_BYTES
            {
                last.bytes.push(byte);
            } else {
                writes.push(SnesMemoryWrite {
                    region,
                    offset,
                    bytes: Vec::from([byte]),
                });
            }
        }
        Ok(writes)
    }

    /// Reassert the freezes where a played field opens. A prediction is thrown
    /// away afterwards, so it writes the same bytes without a log entry.
    pub(crate) fn freeze_field(&mut self, retained: bool) {
        if self.tools.freezes.is_empty() {
            return;
        }
        // The registration already checked every range against this machine.
        if retained {
            let _ = self.apply_freezes();
        } else if let Ok(writes) = self.freeze_writes() {
            let _ = self.system.snes_debug_write_memory(&writes);
        }
    }

    pub(super) fn apply_freezes(&mut self) -> Result<(), DebugError> {
        let writes = self.freeze_writes()?;
        let step = self.step;
        let _ = self.apply_memory_writes(&writes, MutationOrigin::Freeze, EntryKind::Normal)?;
        // A scheduled lock is independent of the user's armed step.
        self.step = step;
        Ok(())
    }
}

pub(super) fn record_bus(
    writers: &mut PhysicalWriters,
    map: SnesAddressMap,
    wram_port: &mut u32,
    beat: BusBeat,
    instruction: Option<u32>,
) {
    let [lo, hi, bank, _] = beat.address.to_le_bytes();
    let register = u16::from_le_bytes([lo, hi]);
    let offset = *wram_port;
    if bank & 0x40 == 0 {
        match (register, beat.write) {
            (0x2180, _) => *wram_port = (offset + 1) & 0x1_ffff,
            (0x2181..=0x2183, true) => {
                let mut bytes = offset.to_le_bytes();
                if let Some(byte) = bytes.get_mut(usize::from(register - 0x2181)) {
                    *byte = beat.data;
                }
                *wram_port = u32::from_le_bytes(bytes) & 0x1_ffff;
            }
            _ => {}
        }
    }
    if !beat.write {
        return;
    }
    let storage = if let Some(write) = beat.raster_write {
        Some((PPU_PORTS, u64::from(write.register - 0x2100)))
    } else if bank & 0x40 == 0 && register == 0x2180 {
        Some((WRAM, u64::from(offset)))
    } else {
        map.backing(beat.address)
            .filter(|(region, _)| matches!(region, Memory::Wram | Memory::Sram))
            .and_then(|(region, offset)| Some((space_for(region), u64::try_from(offset).ok()?)))
    };
    let Some((space, offset)) = storage else {
        return;
    };
    let dma = |channels: &[SourceId], channel: u8| {
        let source = *channels.get(usize::from(channel))?;
        // At a retained strobe the edge is a stable physical beat identifier,
        // including when attachment happened after the corresponding read.
        Some((source, WriterOrigin::Dma { beat: beat.at.edge }))
    };
    let provenance = match beat.source {
        BusSource::Cpu => Some((
            CPU,
            instruction.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc }),
        )),
        BusSource::Mdma(channel) => dma(&MDMA_CHANNELS, channel),
        BusSource::Hdma(channel) => dma(&HDMA_CHANNELS, channel),
    };
    if let Some((source, origin)) = provenance {
        writers.record_byte(
            space,
            offset,
            AppliedWrite {
                origin,
                source,
                lanes: 1,
                value: u64::from(beat.data),
                at: beat.at,
            },
        );
    }
}
