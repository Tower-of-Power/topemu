// SPDX-License-Identifier: MPL-2.0
//! Bounded mutation transcript and undo/redo (A0-mut §§2, 5;
//! docs/debug-mutation.md). Session metadata only: never serialized
//! into a savestate, and never reported through last-writer or the
//! observation journal.

use alloc::vec::Vec;

use top_core::{
    DebugMemorySpace, DebugMemoryWrite, DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError,
    DebugWriteMemoryError, MasterSlot, MdRam,
};
use top_host_api::{
    AddressSpace, DebugError, FreezeEntry, MutationChange, MutationOrigin, RegisterPoke, SourceId,
    Time, TranscriptEntry, TranscriptView,
};

use super::{
    CRAM, DebugSession, M68K, M68K_SPACE, ROM, SRAM, VRAM, VSRAM, WORK_RAM, Z80, Z80_RAM, Z80_SPACE,
};

pub(crate) const MAX_ENTRIES: usize = 1024;
const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
pub(crate) const MAX_SINGLE_TXN_BYTES: usize = 4096;
pub(crate) const MAX_FREEZE_ENTRIES: usize = 256;
pub(crate) const MAX_FREEZE_BYTES: usize = 64 * 1024;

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
    /// The `seq` of the first entry of the edit this one belongs to. The chunks of
    /// one large reassertion share it, so undo and redo take them together.
    pub(crate) batch: u64,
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
    // Each memory byte weighs 2: its before and after images. Each
    // register change weighs 8 (§5.1).
    entry
        .changes
        .iter()
        .map(|c| match c {
            MutationChange::Memory { before, .. } => 2 * before.len(),
            MutationChange::Register { .. } => 8,
        })
        .sum()
}

impl MutationLog {
    pub(crate) fn append(&mut self, entry: TranscriptEntry, kind: EntryKind) {
        self.append_batch(Vec::from([entry]), kind);
    }

    /// Append the chunks of one edit, in order. They share a batch, so a head that
    /// is one of them undoes and redoes with the rest.
    pub(crate) fn append_batch(&mut self, entries: Vec<TranscriptEntry>, kind: EntryKind) {
        let batch = self.next_seq.max(1);
        for mut entry in entries {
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
                batch,
            });
        }
    }

    pub(crate) fn mark_historical(&mut self) {
        for stored in &mut self.entries {
            stored.historical = true;
        }
    }

    pub(crate) fn head(&self, cut: Time, epoch: u64) -> Option<&StoredEntry> {
        self.entries.last().filter(|stored| {
            !stored.historical && stored.entry.cut == cut && stored.entry.epoch == epoch
        })
    }

    /// The chunks of the newest edit, oldest first, when the head is valid.
    pub(crate) fn head_batch(&self, cut: Time, epoch: u64) -> Vec<&StoredEntry> {
        let Some(head) = self.head(cut, epoch) else {
            return Vec::new();
        };
        let mut chunks: Vec<&StoredEntry> = self
            .entries
            .iter()
            .rev()
            .take_while(|stored| stored.batch == head.batch && stored.kind == head.kind)
            .collect();
        chunks.reverse();
        chunks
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

fn map_register_error(error: DebugRegisterPokeError) -> DebugError {
    match error {
        DebugRegisterPokeError::Provisional | DebugRegisterPokeError::Unavailable => {
            DebugError::Unavailable
        }
        DebugRegisterPokeError::Refused => DebugError::Refused,
        DebugRegisterPokeError::InvalidTarget => DebugError::InvalidTarget,
    }
}

/// Map a host register name to its core identifier (§4). Unknown names
/// are `InvalidTarget`; internal registers map to ids the engines refuse.
pub(crate) fn register_id(master: SourceId, name: &str) -> Result<DebugRegisterId, DebugError> {
    use top_core::{M68kDebugRegister as M, Z80DebugRegister as Z};
    let id = match master {
        M68K => {
            let reg = match name {
                "D0" => M::D(0),
                "D1" => M::D(1),
                "D2" => M::D(2),
                "D3" => M::D(3),
                "D4" => M::D(4),
                "D5" => M::D(5),
                "D6" => M::D(6),
                "D7" => M::D(7),
                "A0" => M::A(0),
                "A1" => M::A(1),
                "A2" => M::A(2),
                "A3" => M::A(3),
                "A4" => M::A(4),
                "A5" => M::A(5),
                "A6" => M::A(6),
                "A7" => M::A7,
                "USP" => M::Usp,
                "SSP" => M::Ssp,
                "SR" => M::Sr,
                "PC" => M::Pc,
                "IRD" => M::Ird,
                "IRC" => M::Irc,
                "AU" => M::Au,
                _ => return Err(DebugError::InvalidTarget),
            };
            DebugRegisterId::M68k(reg)
        }
        Z80 => {
            let reg = match name {
                "A" => Z::A,
                "F" => Z::F,
                "BC" => Z::Bc,
                "DE" => Z::De,
                "HL" => Z::Hl,
                "AF'" => Z::AfAlt,
                "BC'" => Z::BcAlt,
                "DE'" => Z::DeAlt,
                "HL'" => Z::HlAlt,
                "IX" => Z::Ix,
                "IY" => Z::Iy,
                "SP" => Z::Sp,
                "PC" => Z::Pc,
                "I" => Z::I,
                "R" => Z::R,
                "IM" => Z::Im,
                "IFF1" => Z::Iff1,
                "IFF2" => Z::Iff2,
                "WZ" | "wz" => Z::Wz,
                "Q" | "q" => Z::Q,
                "EI" | "ei" => Z::Ei,
                "P" | "p" => Z::P,
                _ => return Err(DebugError::InvalidTarget),
            };
            DebugRegisterId::Z80(reg)
        }
        _ => return Err(DebugError::Unsupported),
    };
    Ok(id)
}

const M68K_D_NAMES: [&str; 8] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];
const M68K_A_NAMES: [&str; 7] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6"];

pub(crate) fn register_name(id: DebugRegisterId) -> &'static str {
    use top_core::{M68kDebugRegister as M, Z80DebugRegister as Z};
    match id {
        DebugRegisterId::M68k(reg) => match reg {
            M::D(i) => M68K_D_NAMES[usize::from(i.min(7))],
            M::A(i) => M68K_A_NAMES[usize::from(i.min(6))],
            M::Usp => "USP",
            M::Ssp => "SSP",
            M::A7 => "A7",
            M::Sr => "SR",
            M::Pc => "PC",
            M::Ird => "IRD",
            M::Irc => "IRC",
            M::Au => "AU",
        },
        DebugRegisterId::Z80(reg) => match reg {
            Z::A => "A",
            Z::F => "F",
            Z::Bc => "BC",
            Z::De => "DE",
            Z::Hl => "HL",
            Z::AfAlt => "AF'",
            Z::BcAlt => "BC'",
            Z::DeAlt => "DE'",
            Z::HlAlt => "HL'",
            Z::Ix => "IX",
            Z::Iy => "IY",
            Z::Sp => "SP",
            Z::Pc => "PC",
            Z::I => "I",
            Z::R => "R",
            Z::Im => "IM",
            Z::Iff1 => "IFF1",
            Z::Iff2 => "IFF2",
            Z::Wz => "WZ",
            Z::Q => "Q",
            Z::Ei => "EI",
            Z::P => "P",
        },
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
        self.apply_memory_and_registers(writes, &[], origin, kind)
    }

    /// Apply one homogeneous memory or register batch and account it
    /// once (§2.1). Entries constructed through the public APIs are
    /// always homogeneous, so the core bumps `debug_epoch` exactly once.
    fn apply_memory_and_registers(
        &mut self,
        writes: &[DebugMemoryWrite],
        reg_pokes: &[DebugRegisterPoke],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        if !writes.is_empty() && !reg_pokes.is_empty() {
            return Err(DebugError::Unsupported);
        }
        let mut changes: Vec<MutationChange> = Vec::new();
        if !writes.is_empty() {
            let memory = self.system.debug_write_memory(writes).map_err(map_error)?;
            changes.extend(memory.into_iter().map(|change| MutationChange::Memory {
                space: host_space(change.space),
                address: change.address,
                before: change.before,
                after: change.after,
            }));
        }
        if !reg_pokes.is_empty() {
            let registers = self
                .system
                .debug_poke_registers(reg_pokes)
                .map_err(map_register_error)?;
            changes.extend(registers.into_iter().map(|change| {
                let master = match change.id {
                    DebugRegisterId::M68k(_) => M68K,
                    DebugRegisterId::Z80(_) => Z80,
                };
                MutationChange::Register {
                    master,
                    name: register_name(change.id),
                    before: change.before,
                    after: change.after,
                }
            }));
        }
        if changes.is_empty() {
            return Ok(false);
        }
        let entry = TranscriptEntry {
            seq: 0,
            cut: self.cut(),
            epoch: self.system.debug_epoch(),
            origin,
            changes,
        };
        self.staging.debug.invalidate_cart_history();
        self.staging.debug.mutations.append(entry, kind);
        self.integrity_gate.record_outside_write();
        self.staging.debug.cancel_step();
        self.staging.debug.exec.resume.clear();
        self.staging.run_ahead = None;
        Ok(true)
    }

    /// The projected current value of one recorded register, for the
    /// undo/redo value-match check (§5.2).
    fn current_register_value(&self, id: DebugRegisterId) -> u64 {
        use top_core::{M68kDebugRegister as M, Z80DebugRegister as Z};
        match id {
            DebugRegisterId::M68k(reg) => {
                let r = self.system.main_registers();
                match reg {
                    M::D(i) => u64::from(r.d[usize::from(i.min(7))]),
                    M::A(i) => u64::from(r.a[usize::from(i.min(6))]),
                    M::Usp => u64::from(r.usp),
                    M::Ssp => u64::from(r.ssp),
                    M::A7 => u64::from(if r.sr & 0x2000 != 0 { r.ssp } else { r.usp }),
                    M::Sr => u64::from(r.sr),
                    M::Pc => u64::from(self.system.main_debug_pc()),
                    M::Ird => u64::from(r.ird),
                    M::Irc => u64::from(r.irc),
                    M::Au => u64::from(r.au),
                }
            }
            DebugRegisterId::Z80(reg) => {
                let r = self.system.sound_registers();
                match reg {
                    Z::A => u64::from(r.a),
                    Z::F => u64::from(r.f),
                    Z::Bc => u64::from(r.bc),
                    Z::De => u64::from(r.de),
                    Z::Hl => u64::from(r.hl),
                    Z::AfAlt => u64::from(r.af_alt),
                    Z::BcAlt => u64::from(r.bc_alt),
                    Z::DeAlt => u64::from(r.de_alt),
                    Z::HlAlt => u64::from(r.hl_alt),
                    Z::Ix => u64::from(r.ix),
                    Z::Iy => u64::from(r.iy),
                    Z::Sp => u64::from(r.sp),
                    Z::Pc => u64::from(r.pc),
                    Z::I => u64::from(r.i),
                    Z::R => u64::from(r.r),
                    Z::Im => u64::from(r.im),
                    Z::Iff1 => u64::from(r.iff1),
                    Z::Iff2 => u64::from(r.iff2),
                    Z::Wz => u64::from(r.wz),
                    Z::Q => u64::from(r.q),
                    Z::Ei => u64::from(r.ei),
                    Z::P => u64::from(r.p),
                }
            }
        }
    }

    pub(crate) fn poke_registers_inner(
        &mut self,
        pokes: &[RegisterPoke],
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        if pokes.is_empty() {
            return Ok(());
        }
        let mut core_pokes = Vec::with_capacity(pokes.len());
        for poke in pokes {
            core_pokes.push(DebugRegisterPoke {
                id: register_id(poke.master, poke.name)?,
                value: poke.value,
            });
        }
        self.apply_memory_and_registers(
            &[],
            &core_pokes,
            MutationOrigin::RegisterPoke,
            EntryKind::Normal,
        )?;
        Ok(())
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

    pub(crate) fn gdb_write_bytes_inner(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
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
        self.edit_memory_inner(space, address, bytes, MutationOrigin::GdbWrite)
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
        // the same operation on the head either way. Register undo goes
        // through the poke path, so a 68000 PC undo revalidates and
        // refills prefetch against current storage (§5.2).
        let mut writes = Vec::new();
        let mut reg_pokes = Vec::new();
        for change in &changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    after,
                } => {
                    let current = self
                        .read_range(*space, *address, after.len())
                        .ok_or(DebugError::Unavailable)?;
                    if current != *after {
                        return Err(DebugError::Unavailable);
                    }
                    writes.push(DebugMemoryWrite {
                        space: core_space(*space).ok_or(DebugError::Unavailable)?,
                        address: *address,
                        bytes: before.clone(),
                    });
                }
                MutationChange::Register {
                    master,
                    name,
                    before,
                    after,
                } => {
                    let id = register_id(*master, name)?;
                    if self.current_register_value(id) != *after {
                        return Err(DebugError::Unavailable);
                    }
                    reg_pokes.push(DebugRegisterPoke { id, value: *before });
                }
            }
        }
        let kind = if undo {
            EntryKind::Undo
        } else {
            EntryKind::Redo
        };
        if !self.apply_memory_and_registers(&writes, &reg_pokes, origin, kind)? {
            return Err(DebugError::Unavailable);
        }
        Ok(())
    }

    pub(crate) fn add_freeze_inner(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        match space {
            WORK_RAM | Z80_RAM | VRAM | CRAM | VSRAM | SRAM => {}
            ROM | M68K_SPACE | Z80_SPACE => return Err(DebugError::Refused),
            _ => return Err(DebugError::Unsupported),
        }
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if len == 0 {
            return Err(DebugError::InvalidTarget);
        }
        let storage = self.physical_storage(space)?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(len)
            .filter(|e| *e <= storage.len())
            .ok_or(DebugError::InvalidTarget)?;
        let (entries, bytes) = self.staging.debug.freeze_totals();
        if entries >= MAX_FREEZE_ENTRIES || bytes + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        // Capture the masked (§3.3) image at admission; admission itself
        // changes no machine storage, epoch or outside-write count (§6).
        let image = match space {
            CRAM | VSRAM => {
                let mask: u16 = if space == CRAM { 0x0eee } else { 0x03ff };
                let mut out = Vec::with_capacity(len);
                for pos in start..end {
                    let base = pos & !1;
                    let word = u16::from_be_bytes([storage[base], storage[base + 1]]) & mask;
                    out.push(word.to_be_bytes()[pos % 2]);
                }
                out
            }
            _ => storage[start..end].to_vec(),
        };
        let debug = &mut self.staging.debug;
        let id = debug.next_freeze_id.max(1);
        debug.next_freeze_id = id.wrapping_add(1);
        debug.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes: image,
        });
        Ok(id)
    }

    pub(crate) fn remove_freeze_inner(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_debug()?;
        let freezes = &mut self.staging.debug.freezes;
        let Some(index) = freezes.iter().position(|f| f.id == id) else {
            return Err(DebugError::InvalidTarget);
        };
        freezes.remove(index);
        Ok(())
    }

    pub(crate) fn clear_freezes_inner(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.staging.debug.freezes.clear();
        Ok(())
    }
}

impl super::DebugState {
    /// Unified boundary application (§6): pending palette edits (and, at
    /// field completion, palette locks) plus every general freeze,
    /// written as one batch through the barrier. Palette writes win
    /// over freeze bytes claiming the same stored word/byte. A
    /// no-change application counts nothing; a changing one bumps
    /// `debug_epoch` (inside the core batch) once here and returns true
    /// so the session bumps `outside_writes` once, with transcript
    /// entries grouped by origin and split at 4096 changed bytes.
    /// Callers gate on the integrity gate and a retained phase.
    pub(crate) fn apply_boundary_locks(
        &mut self,
        system: &mut top_core::System<top_core::Md>,
        pending_only: bool,
    ) -> bool {
        if !self.has_active_freezes_or_pending() {
            return false;
        }
        let mut palette_writes: Vec<(usize, u16)> = Vec::new();
        let mut taken_pending: Vec<(usize, u16)> = Vec::new();
        for i in 0..64 {
            let pending = self.palette_pending[i].take();
            if let Some(word) = pending {
                taken_pending.push((i, word));
                palette_writes.push((i, word));
            } else if !pending_only && let Some(word) = self.palette_locks[i] {
                palette_writes.push((i, word));
            }
        }
        let palette_words: Vec<u8> = palette_writes
            .iter()
            .map(|(i, _)| u8::try_from(*i).expect("palette index"))
            .collect();
        let mut writes: Vec<DebugMemoryWrite> = palette_writes
            .iter()
            .map(|(i, word)| DebugMemoryWrite {
                space: DebugMemorySpace::Cram,
                address: (*i as u64) * 2,
                bytes: word.to_be_bytes().to_vec(),
            })
            .collect();
        for freeze in &self.freezes {
            let Some(space) = core_space(freeze.space) else {
                continue;
            };
            writes.push(DebugMemoryWrite {
                space,
                address: freeze.address,
                bytes: freeze.bytes.clone(),
            });
        }
        let writes = dedupe_boundary_writes(&writes);
        if writes.is_empty() {
            return false;
        }
        let Ok(changes) = system.debug_write_memory(&writes) else {
            // Nothing was applied; restore the pending edits.
            for (i, word) in taken_pending {
                self.palette_pending[i] = Some(word);
            }
            return false;
        };
        if changes.is_empty() {
            return false;
        }
        self.invalidate_cart_history();
        let cut = system.cut();
        let epoch = system.debug_epoch();
        let mut any_changed = false;
        for origin in [MutationOrigin::PaletteEdit, MutationOrigin::Freeze] {
            let group: Vec<MutationChange> = changes
                .iter()
                .filter(|change| {
                    let word = u8::try_from(change.address / 2).unwrap_or(u8::MAX);
                    let is_palette =
                        change.space == DebugMemorySpace::Cram && palette_words.contains(&word);
                    (origin == MutationOrigin::PaletteEdit) == is_palette
                })
                .map(|change| MutationChange::Memory {
                    space: host_space(change.space),
                    address: change.address,
                    before: change.before.clone(),
                    after: change.after.clone(),
                })
                .collect();
            if group.is_empty() {
                continue;
            }
            any_changed = true;
            for entry in split_transcript_group(group, cut, epoch, origin) {
                self.mutations.append(entry, EntryKind::Normal);
            }
        }
        any_changed
    }
}

fn space_index(space: DebugMemorySpace) -> u8 {
    match space {
        DebugMemorySpace::WorkRam => 0,
        DebugMemorySpace::SoundRam => 1,
        DebugMemorySpace::Vram => 2,
        DebugMemorySpace::Cram => 3,
        DebugMemorySpace::Vsram => 4,
        DebugMemorySpace::Sram => 5,
        DebugMemorySpace::Rom => 6,
        DebugMemorySpace::M68000 => 7,
        DebugMemorySpace::Z80 => 8,
    }
}

/// Drop later bytes claiming a stored byte (or, for CRAM/VSRAM, a whole
/// word) already claimed by an earlier write, then regroup contiguous
/// runs. Writes arrive in priority order: palette first, then freezes.
fn dedupe_boundary_writes(writes: &[DebugMemoryWrite]) -> Vec<DebugMemoryWrite> {
    use alloc::collections::BTreeSet;
    let mut claimed: BTreeSet<(u8, usize)> = BTreeSet::new();
    let mut kept: Vec<(DebugMemorySpace, u64, u8)> = Vec::new();
    for write in writes {
        let idx = space_index(write.space);
        let word_grained = matches!(
            write.space,
            DebugMemorySpace::Cram | DebugMemorySpace::Vsram
        );
        let mut local: BTreeSet<(u8, usize)> = BTreeSet::new();
        for (i, byte) in write.bytes.iter().enumerate() {
            let address = write.address + i as u64;
            let key = if word_grained {
                (idx, usize::try_from(address / 2).unwrap_or(usize::MAX))
            } else {
                (idx, usize::try_from(address).unwrap_or(usize::MAX))
            };
            if claimed.contains(&key) && !local.contains(&key) {
                continue;
            }
            local.insert(key);
            kept.push((write.space, address, *byte));
        }
        claimed.extend(local);
    }
    let mut out: Vec<DebugMemoryWrite> = Vec::new();
    for (space, address, byte) in kept {
        if let Some(last) = out.last_mut()
            && last.space == space
            && last.address + last.bytes.len() as u64 == address
        {
            last.bytes.push(byte);
        } else {
            out.push(DebugMemoryWrite {
                space,
                address,
                bytes: alloc::vec![byte],
            });
        }
    }
    out
}

/// Split one origin group into transcript entries of at most 4096
/// changed bytes, sharing the boundary cut/epoch (§§5.1, 6). A single
/// change larger than the cap is sliced at byte level.
fn split_transcript_group(
    group: Vec<MutationChange>,
    cut: Time,
    epoch: u64,
    origin: MutationOrigin,
) -> Vec<TranscriptEntry> {
    fn flush(
        entries: &mut Vec<TranscriptEntry>,
        current: &mut Vec<MutationChange>,
        used: &mut usize,
        cut: Time,
        epoch: u64,
        origin: MutationOrigin,
    ) {
        if !current.is_empty() {
            entries.push(TranscriptEntry {
                seq: 0,
                cut,
                epoch,
                origin,
                changes: core::mem::take(current),
            });
            *used = 0;
        }
    }
    let mut entries = Vec::new();
    let mut current: Vec<MutationChange> = Vec::new();
    let mut used = 0usize;
    for change in group {
        let MutationChange::Memory {
            space,
            address,
            before,
            after,
        } = change
        else {
            // Boundary groups are memory-only by construction.
            current.push(change);
            continue;
        };
        let mut offset = 0usize;
        while offset < before.len() {
            if used == MAX_SINGLE_TXN_BYTES {
                flush(&mut entries, &mut current, &mut used, cut, epoch, origin);
            }
            let take = (MAX_SINGLE_TXN_BYTES - used).min(before.len() - offset);
            current.push(MutationChange::Memory {
                space,
                address: address + offset as u64,
                before: before[offset..offset + take].to_vec(),
                after: after[offset..offset + take].to_vec(),
            });
            used += take;
            offset += take;
        }
    }
    flush(&mut entries, &mut current, &mut used, cut, epoch, origin);
    entries
}

pub(crate) fn chunks(changes: Vec<MutationChange>) -> Vec<Vec<MutationChange>> {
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

pub(crate) fn mos_register(name: &str) -> Result<top_core::a5200::DebugRegister, DebugError> {
    Ok(match name {
        "PC" => top_core::a5200::DebugRegister::Pc,
        "A" => top_core::a5200::DebugRegister::A,
        "X" => top_core::a5200::DebugRegister::X,
        "Y" => top_core::a5200::DebugRegister::Y,
        "S" => top_core::a5200::DebugRegister::S,
        "P" => top_core::a5200::DebugRegister::P,
        _ => return Err(DebugError::InvalidTarget),
    })
}

pub(crate) const fn mos_register_name(register: top_core::a5200::DebugRegister) -> &'static str {
    match register {
        top_core::a5200::DebugRegister::Pc => "PC",
        top_core::a5200::DebugRegister::A => "A",
        top_core::a5200::DebugRegister::X => "X",
        top_core::a5200::DebugRegister::Y => "Y",
        top_core::a5200::DebugRegister::S => "S",
        top_core::a5200::DebugRegister::P => "P",
    }
}
