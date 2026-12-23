// SPDX-License-Identifier: MPL-2.0
//! Admitted memory edits, register pokes, transcript and undo/redo for SNES
//! (`docs/debug-mutation.md`).
//!
//! Every mutation runs between runs through `top-core` primitives behind the
//! `MemBlock` write barrier. Refusals are atomic and leave storage, registers,
//! `debug_epoch`, `outside_writes`, resume keys and armed steps untouched.

use alloc::vec::Vec;
use top_core::snes::{
    CpuRegisters, Memory, SnesDebugExt, SnesLogicalTarget, SnesMemoryWrite, SnesMutationError,
    SpcRegisters,
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, MutationChange, MutationOrigin, RegisterPoke, Time,
    TranscriptEntry, TranscriptView, WriterOrigin,
    snes::{
        ARAM, CGRAM, CPU, DEBUGGER, DSP, LOGICAL, OAM, ROM, SMP, SMP_LOGICAL, SRAM, VRAM, WRAM,
    },
};

use super::mutation::{EntryKind, MAX_SINGLE_TXN_BYTES, MutationLog};
use super::snes::SnesDebugSession;

#[derive(Default)]
pub(crate) struct SnesMutations {
    log: MutationLog,
    outside_writes: u64,
}

impl SnesMutations {
    #[must_use]
    pub(crate) const fn outside_writes(&self) -> u64 {
        self.outside_writes
    }

    #[must_use]
    pub(crate) fn view(&self, cut: Time, epoch: u64) -> TranscriptView {
        self.log.view(cut, epoch)
    }

    pub(crate) fn mark_historical(&mut self) {
        self.log.mark_historical();
    }
}

const fn map_error(error: SnesMutationError) -> DebugError {
    match error {
        SnesMutationError::Provisional | SnesMutationError::Unavailable => DebugError::Unavailable,
        SnesMutationError::Refused => DebugError::Refused,
        SnesMutationError::InvalidTarget => DebugError::InvalidTarget,
    }
}

#[must_use]
pub(super) const fn space_for(region: Memory) -> AddressSpace {
    match region {
        Memory::Wram => WRAM,
        Memory::Sram => SRAM,
        Memory::Rom => ROM,
        Memory::Aram => ARAM,
        Memory::Vram => VRAM,
        Memory::Cgram => CGRAM,
        Memory::Oam => OAM,
    }
}

#[must_use]
pub(super) const fn region_for(space: AddressSpace) -> Option<Memory> {
    match space {
        WRAM => Some(Memory::Wram),
        SRAM => Some(Memory::Sram),
        ARAM => Some(Memory::Aram),
        VRAM => Some(Memory::Vram),
        CGRAM => Some(Memory::Cgram),
        OAM => Some(Memory::Oam),
        _ => None,
    }
}

impl SnesDebugSession {
    /// Debug-modified writes admitted since the session started.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.mutations.outside_writes()
    }

    /// Admit a 15-bit BGR555 CGRAM palette edit (`index` in `0..=255`) through
    /// the debug mutation contract (`docs/debug-mutation.md`).
    ///
    /// Masks bit 15, writes through the `MemBlock` write barrier, bumps
    /// `debug_epoch` and `outside_writes` once when the stored word changes,
    /// clears resume/step state, and records an undoable `PaletteEdit` entry.
    ///
    /// # Errors
    /// Refuses provisional cuts without modifying storage or counters.
    pub(super) fn edit_cgram_color(&mut self, index: u8, bgr555: u16) -> Result<(), DebugError> {
        let masked = bgr555 & 0x7fff;
        let offset = u64::from(index) * 2;
        self.edit_memory_with_origin(
            CGRAM,
            offset,
            &masked.to_le_bytes(),
            MutationOrigin::PaletteEdit,
        )
    }

    pub(super) fn edit_memory_with_origin(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        let writes = self.resolve_writes(space, address, bytes)?;
        let _ = self.apply_memory_writes(&writes, origin, EntryKind::Normal)?;
        Ok(())
    }

    pub(super) fn gdb_write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.check_cut_time(at)?;
        let raw = value.to_le_bytes();
        let slice = match lanes {
            1 if value <= 0xff => &raw[..1],
            3 if value <= 0xffff => &raw[..2],
            _ => return Err(DebugError::InvalidTarget),
        };
        self.edit_memory_with_origin(space, address, slice, MutationOrigin::GdbWrite)
    }

    pub(super) fn gdb_write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.check_cut_time(at)?;
        self.edit_memory_with_origin(space, address, bytes, MutationOrigin::GdbWrite)
    }

    #[allow(clippy::similar_names)]
    pub(super) fn poke_registers_with_origin(
        &mut self,
        pokes: &[RegisterPoke],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        if pokes.is_empty() {
            return Ok(false);
        }
        let mut cpu_pokes = Vec::new();
        let mut smp_pokes = Vec::new();
        for &poke in pokes {
            match poke.master {
                CPU => cpu_pokes.push(poke),
                SMP => smp_pokes.push(poke),
                _ => return Err(DebugError::InvalidTarget),
            }
        }

        let cpu_before = self.system.snes_registers();
        let cpu_after = if cpu_pokes.is_empty() {
            None
        } else {
            Some(validate_cpu_pokes(cpu_before, &cpu_pokes)?)
        };

        let smp_before = self.system.snes_spc_registers();
        let smp_after = if smp_pokes.is_empty() {
            None
        } else {
            Some(validate_smp_pokes(smp_before, &smp_pokes)?)
        };

        let mut changes = Vec::new();
        if let Some(after) = cpu_after {
            collect_cpu_changes(cpu_before, after, &mut changes);
        }
        if let Some(after) = smp_after {
            collect_smp_changes(smp_before, after, &mut changes);
        }
        if changes.is_empty() {
            return Ok(false);
        }

        let changed = self
            .system
            .snes_debug_set_registers(
                cpu_after.filter(|after| *after != cpu_before),
                smp_after.filter(|after| *after != smp_before),
            )
            .map_err(map_error)?;
        if !changed {
            return Ok(false);
        }

        self.invalidate_cpu_context(
            cpu_after.is_some_and(|after| {
                (after.k, after.pc, after.s, after.e)
                    != (cpu_before.k, cpu_before.pc, cpu_before.s, cpu_before.e)
            }),
            smp_after.is_some_and(|after| (after.pc, after.sp) != (smp_before.pc, smp_before.sp)),
        );
        self.record_mutation(origin, kind, changes);
        Ok(true)
    }

    pub(super) fn undo_or_redo(&mut self, undo: bool) -> Result<(), DebugError> {
        let cut = self.system.cut();
        let epoch = self.system.snes_debug_epoch();
        let batch = self.mutations.log.head_batch(cut, epoch);
        let Some(head) = batch.last() else {
            return Err(DebugError::Unavailable);
        };
        if undo == (head.kind == EntryKind::Undo) {
            return Err(DebugError::Unavailable);
        }
        let origin = head.entry.origin;
        let mut writes = Vec::new();
        let mut pokes = Vec::new();
        for stored in &batch {
            for change in &stored.entry.changes {
                match change {
                    MutationChange::Memory {
                        space,
                        address,
                        before,
                        after,
                    } => {
                        let region = region_for(*space).ok_or(DebugError::Unavailable)?;
                        let offset =
                            usize::try_from(*address).map_err(|_| DebugError::Unavailable)?;
                        let end = offset
                            .checked_add(after.len())
                            .ok_or(DebugError::Unavailable)?;
                        let current = self
                            .system
                            .snes_memory(region)
                            .get(offset..end)
                            .ok_or(DebugError::Unavailable)?;
                        if current != after.as_slice() {
                            return Err(DebugError::Unavailable);
                        }
                        writes.push(SnesMemoryWrite {
                            region,
                            offset,
                            bytes: before.clone(),
                        });
                    }
                    MutationChange::Register {
                        master,
                        name,
                        before,
                        after,
                    } => {
                        let current = self.current_register_value(*master, name)?;
                        if current != *after {
                            return Err(DebugError::Unavailable);
                        }
                        pokes.push(RegisterPoke {
                            master: *master,
                            name,
                            value: *before,
                        });
                    }
                }
            }
        }
        let kind = if undo {
            EntryKind::Undo
        } else {
            EntryKind::Redo
        };
        let changed = if !writes.is_empty() && pokes.is_empty() {
            self.apply_memory_writes(&writes, origin, kind)?
        } else if writes.is_empty() && !pokes.is_empty() {
            self.poke_registers_with_origin(&pokes, origin, kind)?
        } else {
            return Err(DebugError::Unavailable);
        };
        if !changed {
            return Err(DebugError::Unavailable);
        }
        Ok(())
    }

    fn check_cut_time(&self, at: Time) -> Result<(), DebugError> {
        let cut = self.system.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn resolve_writes(
        &self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<Vec<SnesMemoryWrite>, DebugError> {
        match space {
            WRAM | SRAM | ARAM | VRAM | CGRAM | OAM => {
                let region = region_for(space).ok_or(DebugError::InvalidTarget)?;
                let offset = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                Ok(Vec::from([SnesMemoryWrite {
                    region,
                    offset,
                    bytes: bytes.to_vec(),
                }]))
            }
            ROM | DSP => Err(DebugError::Refused),
            LOGICAL => {
                let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                let len = u32::try_from(bytes.len()).map_err(|_| DebugError::InvalidTarget)?;
                let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
                if end > 0x100_0000 {
                    return Err(DebugError::InvalidTarget);
                }
                let mut writes: Vec<SnesMemoryWrite> = Vec::new();
                for (index, &byte) in bytes.iter().enumerate() {
                    let addr =
                        start + u32::try_from(index).map_err(|_| DebugError::InvalidTarget)?;
                    let (region, offset) = match self.system.snes_logical_target(addr) {
                        Some(SnesLogicalTarget::Wram(offset)) => (Memory::Wram, offset),
                        Some(SnesLogicalTarget::Sram(offset)) => (Memory::Sram, offset),
                        Some(SnesLogicalTarget::Rom(_) | SnesLogicalTarget::DevicePort) => {
                            return Err(DebugError::Refused);
                        }
                        Some(SnesLogicalTarget::Unmapped) => return Err(DebugError::Unavailable),
                        None => return Err(DebugError::InvalidTarget),
                    };
                    if let Some(last) = writes.last_mut()
                        && last.region == region
                        && last.offset + last.bytes.len() == offset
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
            SMP_LOGICAL => {
                let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                let len = u32::try_from(bytes.len()).map_err(|_| DebugError::InvalidTarget)?;
                let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
                if end > 0x1_0000 {
                    return Err(DebugError::InvalidTarget);
                }
                let ipl = self.system.snes_spc_ipl_enabled();
                for addr in start..end {
                    let addr16 = u16::try_from(addr).map_err(|_| DebugError::InvalidTarget)?;
                    if (0x00f0..=0x00ff).contains(&addr16) || (ipl && addr16 >= 0xffc0) {
                        return Err(DebugError::Refused);
                    }
                }
                let offset = usize::try_from(start).map_err(|_| DebugError::InvalidTarget)?;
                Ok(Vec::from([SnesMemoryWrite {
                    region: Memory::Aram,
                    offset,
                    bytes: bytes.to_vec(),
                }]))
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    pub(super) fn apply_memory_writes(
        &mut self,
        writes: &[SnesMemoryWrite],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let applied = self
            .system
            .snes_debug_write_memory(writes)
            .map_err(map_error)?;
        if applied.is_empty() {
            return Ok(false);
        }
        let mut changes = Vec::with_capacity(applied.len());
        for change in applied {
            let space = space_for(change.region);
            let address = u64::try_from(change.offset).unwrap_or(u64::MAX);
            if let Some(writers) = &mut self.tools.writers {
                writers.record_bytes(
                    space,
                    address,
                    &change.after,
                    AppliedWrite {
                        origin: WriterOrigin::DebugMutation,
                        source: DEBUGGER,
                        lanes: 1,
                        value: 0,
                        at: self.system.cut(),
                    },
                );
            }
            changes.push(MutationChange::Memory {
                space,
                address,
                before: change.before,
                after: change.after,
            });
        }
        self.record_mutation(origin, kind, changes);
        Ok(true)
    }

    fn record_mutation(
        &mut self,
        origin: MutationOrigin,
        kind: EntryKind,
        changes: Vec<MutationChange>,
    ) {
        self.mutations.outside_writes = self.mutations.outside_writes.saturating_add(1);
        self.resume = None;
        self.step = None;
        let entry = |changes| TranscriptEntry {
            seq: 0,
            cut: self.system.cut(),
            epoch: self.system.snes_debug_epoch(),
            origin,
            changes,
        };
        if origin == MutationOrigin::Freeze {
            let mut entries = Vec::new();
            let mut chunk = Vec::new();
            let mut size = 0;
            for change in changes {
                let bytes = match &change {
                    MutationChange::Memory { before, .. } => before.len(),
                    MutationChange::Register { .. } => 8,
                };
                if size + bytes > MAX_SINGLE_TXN_BYTES {
                    entries.push(entry(core::mem::take(&mut chunk)));
                    size = 0;
                }
                size += bytes;
                chunk.push(change);
            }
            if !chunk.is_empty() {
                entries.push(entry(chunk));
            }
            self.mutations.log.append_batch(entries, kind);
        } else {
            self.mutations.log.append(entry(changes), kind);
        }
    }

    fn current_register_value(
        &self,
        master: top_host_api::SourceId,
        name: &str,
    ) -> Result<u64, DebugError> {
        match master {
            CPU => {
                let regs = self.system.snes_registers();
                Ok(match name {
                    "PC" => (u64::from(regs.k) << 16) | u64::from(regs.pc),
                    "A" => u64::from(regs.a),
                    "X" => u64::from(regs.x),
                    "Y" => u64::from(regs.y),
                    "S" => u64::from(regs.s),
                    "D" => u64::from(regs.d),
                    "DBR" => u64::from(regs.dbr),
                    "P" => u64::from(regs.p),
                    "E" => u64::from(regs.e),
                    _ => return Err(DebugError::InvalidTarget),
                })
            }
            SMP => {
                let regs = self.system.snes_spc_registers();
                Ok(match name {
                    "PC" => u64::from(regs.pc),
                    "A" => u64::from(regs.a),
                    "X" => u64::from(regs.x),
                    "Y" => u64::from(regs.y),
                    "SP" => u64::from(regs.sp),
                    "PSW" => u64::from(regs.psw),
                    _ => return Err(DebugError::InvalidTarget),
                })
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }
}

fn validate_cpu_pokes(
    before: CpuRegisters,
    pokes: &[RegisterPoke],
) -> Result<CpuRegisters, DebugError> {
    // Validate names and bit widths before applying anything.
    for poke in pokes {
        match poke.name {
            "V" | "H" => return Err(DebugError::Refused),
            "PC" if poke.value <= 0xff_ffff => {}
            "A" | "X" | "Y" | "S" | "D" if poke.value <= 0xffff => {}
            "DBR" | "P" if poke.value <= 0xff => {}
            "E" | "M" | "XF" if poke.value <= 1 => {}
            _ => return Err(DebugError::InvalidTarget),
        }
    }
    let mut regs = before;
    // Pinned intra-transaction order: E -> P -> M/XF -> remaining registers -> normalize.
    for poke in pokes {
        if poke.name == "E" {
            regs.e = poke.value != 0;
        }
    }
    for poke in pokes {
        if poke.name == "P" {
            regs.p = poke.value.to_le_bytes()[0];
        }
    }
    for poke in pokes {
        match poke.name {
            "M" => {
                if poke.value != 0 {
                    regs.p |= 0x20;
                } else {
                    regs.p &= !0x20;
                }
            }
            "XF" => {
                if poke.value != 0 {
                    regs.p |= 0x10;
                } else {
                    regs.p &= !0x10;
                }
            }
            _ => {}
        }
    }
    for poke in pokes {
        let bytes = poke.value.to_le_bytes();
        let word = u16::from_le_bytes([bytes[0], bytes[1]]);
        match poke.name {
            "PC" => {
                regs.pc = word;
                regs.k = bytes[2];
            }
            "A" => regs.a = word,
            "X" => regs.x = word,
            "Y" => regs.y = word,
            "S" => regs.s = word,
            "D" => regs.d = word,
            "DBR" => regs.dbr = bytes[0],
            "E" | "P" | "M" | "XF" => {}
            _ => return Err(DebugError::InvalidTarget),
        }
    }
    Ok(regs.normalized())
}

fn validate_smp_pokes(
    before: SpcRegisters,
    pokes: &[RegisterPoke],
) -> Result<SpcRegisters, DebugError> {
    let mut regs = before;
    for poke in pokes {
        let bytes = poke.value.to_le_bytes();
        match poke.name {
            "PC" if poke.value <= 0xffff => regs.pc = u16::from_le_bytes([bytes[0], bytes[1]]),
            "A" if poke.value <= 0xff => regs.a = bytes[0],
            "X" if poke.value <= 0xff => regs.x = bytes[0],
            "Y" if poke.value <= 0xff => regs.y = bytes[0],
            "SP" if poke.value <= 0xff => regs.sp = bytes[0],
            "PSW" if poke.value <= 0xff => regs.psw = bytes[0],
            _ => return Err(DebugError::InvalidTarget),
        }
    }
    Ok(regs)
}

fn collect_cpu_changes(before: CpuRegisters, after: CpuRegisters, out: &mut Vec<MutationChange>) {
    let mut push = |name: &'static str, old: u64, new: u64| {
        if old != new {
            out.push(MutationChange::Register {
                master: CPU,
                name,
                before: old,
                after: new,
            });
        }
    };
    push("E", u64::from(before.e), u64::from(after.e));
    push("P", u64::from(before.p), u64::from(after.p));
    push(
        "PC",
        (u64::from(before.k) << 16) | u64::from(before.pc),
        (u64::from(after.k) << 16) | u64::from(after.pc),
    );
    push("A", u64::from(before.a), u64::from(after.a));
    push("X", u64::from(before.x), u64::from(after.x));
    push("Y", u64::from(before.y), u64::from(after.y));
    push("S", u64::from(before.s), u64::from(after.s));
    push("D", u64::from(before.d), u64::from(after.d));
    push("DBR", u64::from(before.dbr), u64::from(after.dbr));
}

fn collect_smp_changes(before: SpcRegisters, after: SpcRegisters, out: &mut Vec<MutationChange>) {
    let mut push = |name: &'static str, old: u64, new: u64| {
        if old != new {
            out.push(MutationChange::Register {
                master: SMP,
                name,
                before: old,
                after: new,
            });
        }
    };
    push("PC", u64::from(before.pc), u64::from(after.pc));
    push("A", u64::from(before.a), u64::from(after.a));
    push("X", u64::from(before.x), u64::from(after.x));
    push("Y", u64::from(before.y), u64::from(after.y));
    push("SP", u64::from(before.sp), u64::from(after.sp));
    push("PSW", u64::from(before.psw), u64::from(after.psw));
}
