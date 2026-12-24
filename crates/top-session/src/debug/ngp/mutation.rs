// SPDX-License-Identifier: MPL-2.0
//! Memory edits, register pokes, undo and redo, freezes, search and last-writer
//! tracking for the Pocket facet (`docs/debug-mutation.md` §4.3, and §4.2 for the Z80).
//!
//! Everything here runs between runs and goes through the admitted primitives of
//! `top-core::ngp`, so a refusal changes nothing. Session metadata (transcript, freezes,
//! search, writer tables) is never part of a machine state.
//!
//! Two more kinds of storage take edits (§§4.3.2 and 4.3.3). The K2GE aperture ([`VIDEO`])
//! takes bytes the chip itself would store, and refuses the rest with the chip's own reason.
//! A cartridge flash array ([`FLASH0`], [`FLASH1`], or the cartridge window of the main CPU's
//! map through the chip selects as programmed) takes raw cell edits under the flash admission
//! rules, and the first one freezes the durable images. Neither is ever part of a freeze or a
//! search. One logical range names one kind of storage, so it is one admission.
//!
//! The sound Z80 shares all of it. An edit through its map ([`super::SOUND_Z80_SPACE`]) is
//! one write to the shared RAM at the same offset, and a byte outside the shared RAM
//! (the mailbox latch, the sound chips, open addresses) refuses the whole range. A poke
//! names the Z80's registers with its own source and the Mega Drive Z80's names. A batch
//! names one CPU. Its transcript entry records the register's CPU, so undo and redo put
//! each change back on the CPU that made it.

use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use top_core::{
    CycleKind, DebugRegisterId, ProbeEvent, RunOutcome, Z80DebugRegister,
    ngp::{
        DebugRegister, NgpEditExt, NgpFlashChange, NgpFlashError, NgpFlashWrite, NgpMemory,
        NgpMemoryChange, NgpMemoryWrite, NgpMutationError, NgpRegisterChange,
        NgpVideoAccess as Access, NgpVideoChange, NgpVideoError, NgpVideoWrite, NgpViewExt,
    },
};
use top_host_api::{
    AddressSpace, AppliedWrite, DebugError, FreezeEntry, LastWriter, MAX_MEMORY_SEARCH_BYTES,
    MAX_MEMORY_SEARCH_PAGE, MemorySearchInitial, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchRow, MemorySearchSummary,
    MutationChange, MutationOrigin, RegisterPoke, SourceId, Time, TranscriptEntry, TranscriptView,
    WriterOrigin,
};

use super::{NgpDebugSession, NgpRun, SOUND_Z80_SPACE, TLCS900H, TLCS900H_SPACE, ngp_cdl};
use crate::debug::memory_search::{
    Candidate, Search, matches, read_bits, region, validate_value, value,
};
use crate::debug::mutation::{
    EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog,
    register_id, register_name as z80_register_name,
};

/// Physical view of the 12 KiB main work RAM, `$4000..=$6FFF` on the TLCS-900/H bus. It is
/// the region the code/data logger already names.
pub const WORK_RAM: AddressSpace = ngp_cdl::WORK_RAM;
/// Physical view of the 4 KiB RAM shared with the sound CPU, `$7000..=$7FFF`.
pub const SHARED_RAM: AddressSpace = ngp_cdl::SHARED_RAM;
/// The sound Z80, as the source of a recorded shared-RAM write.
pub const SOUND_Z80: SourceId = SourceId(2);
/// The K2GE aperture as the chip stores it, `$8000..=$BFFF` on the TLCS-900/H bus (16 KiB).
/// Offsets are relative to `$8000`. Reads return the stored bytes without the chip's read
/// rules, so a raster register shows what the chip holds and not the live counter.
pub const VIDEO: AddressSpace = AddressSpace(8);
/// The first cartridge flash array, chip-relative (`$200000` in the usual mapping).
pub const FLASH0: AddressSpace = ngp_cdl::FLASH0;
/// The second cartridge flash array, chip-relative (`$800000` in the usual mapping).
pub const FLASH1: AddressSpace = ngp_cdl::FLASH1;
const VIDEO_LEN: u64 = 0x4000;
const VIDEO_BASE: u64 = 0x8000;

const fn physical(space: AddressSpace) -> Option<NgpMemory> {
    match space {
        WORK_RAM => Some(NgpMemory::Work),
        SHARED_RAM => Some(NgpMemory::Shared),
        _ => None,
    }
}

const fn host(space: NgpMemory) -> AddressSpace {
    match space {
        NgpMemory::Work => WORK_RAM,
        NgpMemory::Shared => SHARED_RAM,
    }
}

const fn flash_select(space: AddressSpace) -> Option<usize> {
    match space {
        FLASH0 => Some(0),
        FLASH1 => Some(1),
        _ => None,
    }
}

const fn flash_space(select: usize) -> AddressSpace {
    if select == 0 { FLASH0 } else { FLASH1 }
}

/// Why the chip would not store a byte, in the words a host shows.
const fn video_reason(access: Access) -> &'static str {
    match access {
        Access::Scalar => {
            "K2GE scalar register: its write has pin or timing effects, not a stored byte"
        }
        Access::ReadOnly => "K2GE read-only register: the chip ignores writes there",
        Access::Reserved => "K2GE reserved shade slot: the chip ignores writes there",
        Access::Privileged => {
            "K2GE mode register or gate: only a privileged bus beat writes the mode, and the gate's authorisation is unsettled (U-1340)"
        }
        Access::Absent => "No K2GE register or memory at that offset on this model",
        Access::Storage => "K2GE byte not stored",
    }
}

fn map_video(error: NgpVideoError) -> DebugError {
    match error {
        NgpVideoError::Provisional | NgpVideoError::Unavailable => DebugError::Unavailable,
        NgpVideoError::InvalidTarget => DebugError::InvalidTarget,
        NgpVideoError::Refused { access, .. } => DebugError::RefusedBecause(video_reason(access)),
    }
}

fn map_flash(error: NgpFlashError) -> DebugError {
    match error {
        NgpFlashError::Provisional | NgpFlashError::Busy | NgpFlashError::Queue => {
            DebugError::Unavailable
        }
        NgpFlashError::InvalidTarget => DebugError::InvalidTarget,
        NgpFlashError::Absent => DebugError::RefusedBecause("No flash chip is fitted there"),
        NgpFlashError::ReadOnly => DebugError::RefusedBecause(
            "The flash chip has no supported profile, so its array is read-only",
        ),
        NgpFlashError::Protected => {
            DebugError::RefusedBecause("A changed byte lies in a protected flash block")
        }
    }
}

/// Where the bytes of one edit go. A range names one kind.
enum Plan {
    Ram(Vec<NgpMemoryWrite>),
    Video(Vec<NgpVideoWrite>),
    Flash(Vec<NgpFlashWrite>),
}

fn map(error: NgpMutationError) -> DebugError {
    match error {
        NgpMutationError::Provisional | NgpMutationError::Unavailable => DebugError::Unavailable,
        NgpMutationError::InvalidTarget => DebugError::InvalidTarget,
        NgpMutationError::Refused => DebugError::Refused,
    }
}

/// The sound Z80 register a facet name stands for. The internal latches map to ids the
/// core refuses, as on the Mega Drive.
fn z80_register(name: &str) -> Result<Z80DebugRegister, DebugError> {
    match register_id(SOUND_Z80, name)? {
        DebugRegisterId::Z80(register) => Ok(register),
        DebugRegisterId::M68k(_) => Err(DebugError::InvalidTarget),
    }
}

const BANK_NAMES: [[&str; 4]; 4] = [
    ["XWA.0", "XBC.0", "XDE.0", "XHL.0"],
    ["XWA.1", "XBC.1", "XDE.1", "XHL.1"],
    ["XWA.2", "XBC.2", "XDE.2", "XHL.2"],
    ["XWA.3", "XBC.3", "XDE.3", "XHL.3"],
];
const INDEX_NAMES: [&str; 4] = ["XIX", "XIY", "XIZ", "XSP"];

/// The register a facet name stands for.
fn register(name: &str) -> Result<DebugRegister, DebugError> {
    match name {
        "PC" => return Ok(DebugRegister::Pc),
        "SR" => return Ok(DebugRegister::Sr),
        "F'" => return Ok(DebugRegister::FAlt),
        "RFP" => return Ok(DebugRegister::Rfp),
        _ => {}
    }
    if let Some((index, _)) = (0..).zip(INDEX_NAMES).find(|&(_, n)| n == name) {
        return Ok(DebugRegister::Index(index));
    }
    for (bank, names) in (0..).zip(BANK_NAMES) {
        if let Some((reg, _)) = (0..).zip(names).find(|&(_, n)| n == name) {
            return Ok(DebugRegister::Bank { bank, reg });
        }
    }
    Err(DebugError::InvalidTarget)
}

fn register_name(register: DebugRegister) -> &'static str {
    match register {
        DebugRegister::Pc => "PC",
        DebugRegister::Sr => "SR",
        DebugRegister::FAlt => "F'",
        DebugRegister::Rfp => "RFP",
        DebugRegister::Bank { bank, reg } => {
            BANK_NAMES[usize::from(bank & 3)][usize::from(reg & 3)]
        }
        DebugRegister::Index(index) => INDEX_NAMES[usize::from(index & 3)],
    }
}

/// Master numbers of the probe events: the TLCS-900/H and the sound Z80.
const TLCS_MASTER: u8 = 0;
const Z80_MASTER: u8 = 1;

/// One committed write beat seen by the observer.
#[derive(Clone, Copy)]
struct Record {
    master: u8,
    addr: u32,
    size: u8,
    pc: Option<u32>,
    data: u32,
    at: u64,
}

/// Write beats of the run in flight. It follows the observer's marks, so a replayed or
/// abandoned pass leaves no record behind.
#[derive(Default)]
pub(super) struct WriteJournal {
    records: Vec<Record>,
}

impl WriteJournal {
    pub(super) fn record(&mut self, event: &ProbeEvent) {
        if let ProbeEvent::After {
            master,
            addr,
            size,
            pc,
            data,
            kind: CycleKind::Write,
            at,
        } = *event
            && matches!(master, TLCS_MASTER | Z80_MASTER)
        {
            self.records.push(Record {
                master,
                addr,
                size: size as u8,
                pc,
                data,
                at,
            });
        }
    }

    pub(super) fn mark(&self) -> usize {
        self.records.len()
    }

    pub(super) fn rewind(&mut self, mark: usize) {
        self.records.truncate(mark);
    }
}

/// The last write to each byte of work and shared RAM since tracking began.
struct Writers {
    from: Time,
    through: Time,
    work: Vec<Option<AppliedWrite>>,
    shared: Vec<Option<AppliedWrite>>,
}

impl Writers {
    fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            work: alloc::vec![None; NgpMemory::Work.len()],
            shared: alloc::vec![None; NgpMemory::Shared.len()],
        }
    }

    fn fold(&mut self, records: &[Record], through: Time) {
        for record in records {
            let bytes = record.data.to_le_bytes();
            for (n, &stored) in (0..).zip(bytes.iter().take(usize::from(record.size))) {
                let address = record.addr.wrapping_add(n) & 0xff_ffff;
                let located = match record.master {
                    TLCS_MASTER => NgpMemory::locate(address),
                    _ if address < 0x1000 => Some((NgpMemory::Shared, u64::from(address))),
                    _ => None,
                };
                let Some((space, offset)) = located else {
                    continue;
                };
                let table = match space {
                    NgpMemory::Work => &mut self.work,
                    NgpMemory::Shared => &mut self.shared,
                };
                let Some(slot) = usize::try_from(offset)
                    .ok()
                    .and_then(|offset| table.get_mut(offset))
                else {
                    continue;
                };
                *slot = Some(AppliedWrite {
                    origin: record.pc.map_or_else(
                        || WriterOrigin::Dma { beat: record.at },
                        |pc| WriterOrigin::Instruction { pc },
                    ),
                    source: if record.master == TLCS_MASTER {
                        TLCS900H
                    } else {
                        SOUND_Z80
                    },
                    lanes: 0,
                    value: u64::from(stored),
                    at: Time::ngp(record.at),
                });
            }
        }
        self.through = through;
    }
}

/// Session metadata of the mutation tools.
#[derive(Default)]
pub(super) struct Edit {
    log: MutationLog,
    freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    search: Option<Box<Search>>,
    writers: Option<Writers>,
    outside_writes: u64,
}

impl NgpDebugSession {
    /// Writes admitted since the session began. A nonzero count marks a debug-modified run.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.edit.outside_writes
    }

    /// Drive the system to an exclusive target, or to the earliest armed stop before it.
    /// Only retained trace bytes and retained call history are published. Last-writer
    /// tracking, when on, observes every run. Freezes reassert at the end of a run that
    /// reaches its target.
    pub fn run_until(&mut self, target: Time) -> NgpRun {
        self.drive(target, None)
    }

    /// [`Self::run_until`] while publishing the indexed pairs of each retained pass.
    pub(crate) fn run_until_with_audio(
        &mut self,
        target: Time,
        audio: &mut dyn top_core::av::AudioSink,
    ) -> NgpRun {
        self.drive(target, Some(audio))
    }

    fn drive(&mut self, target: Time, audio: Option<&mut dyn top_core::av::AudioSink>) -> NgpRun {
        if let Some(journal) = self.exec.obs.writes.as_mut() {
            journal.records.clear();
        }
        let run = self.run_core(target, audio.is_some());
        // The core keeps a run that ended on unknown hardware at the cut it reached, and the
        // writes up to it stand, so the coverage follows.
        let through = match &run {
            NgpRun::Failed(RunOutcome::UnknownHardware { .. }) => Some(self.system.cut()),
            run => run.cut(),
        };
        if let (Some(journal), Some(writers)) =
            (self.exec.obs.writes.as_mut(), self.edit.writers.as_mut())
        {
            let records = core::mem::take(&mut journal.records);
            if let Some(cut) = through {
                writers.fold(&records, cut);
            }
        }
        if matches!(run, NgpRun::Reached(_)) && !self.edit.freezes.is_empty() {
            self.apply_freezes();
        }
        if let Some(audio) = audio {
            for (first, rate, frames) in self.pcm_out.drain(..) {
                audio.push(top_core::av::PcmBatch {
                    first,
                    rate,
                    frames: &frames,
                });
            }
        } else {
            self.pcm_out.clear();
        }
        run
    }

    /// Count one changing transaction and drop everything it makes stale.
    fn account(&mut self, changes: Vec<MutationChange>, origin: MutationOrigin, kind: EntryKind) {
        let entry = TranscriptEntry {
            seq: 0,
            cut: self.cut(),
            epoch: self.system.ngp_debug_epoch(),
            origin,
            changes,
        };
        self.edit.log.append(entry, kind);
        self.edit.outside_writes = self.edit.outside_writes.wrapping_add(1);
        self.cancel_step();
        self.exec.invalidate_history();
        self.stop_pc = None;
        self.stop_sound_pc = None;
        self.observed_until = None;
    }

    fn apply_memory(
        &mut self,
        writes: &[NgpMemoryWrite],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = self.system.ngp_debug_write(writes).map_err(map)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(
                |NgpMemoryChange {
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
        self.account(changes, origin, kind);
        Ok(true)
    }

    fn apply_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = self.system.ngp_debug_poke(pokes).map_err(map)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(
                |NgpRegisterChange {
                     register,
                     before,
                     after,
                 }| MutationChange::Register {
                    master: TLCS900H,
                    name: register_name(register),
                    before: u64::from(before),
                    after: u64::from(after),
                },
            )
            .collect();
        self.account(changes, MutationOrigin::RegisterPoke, kind);
        Ok(true)
    }

    fn apply_sound_registers(
        &mut self,
        pokes: &[(Z80DebugRegister, u64)],
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = self.system.ngp_sound_debug_poke(pokes).map_err(map)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(|(register, before, after)| MutationChange::Register {
                master: SOUND_Z80,
                name: z80_register_name(DebugRegisterId::Z80(register)),
                before,
                after,
            })
            .collect();
        self.account(changes, MutationOrigin::RegisterPoke, kind);
        Ok(true)
    }

    /// Split a logical or physical byte range into physical writes of one kind of storage.
    fn resolve(&self, space: AddressSpace, address: u64, bytes: &[u8]) -> Result<Plan, DebugError> {
        if let Some(view) = physical(space) {
            return Ok(Plan::Ram(alloc::vec![NgpMemoryWrite {
                space: view,
                offset: address,
                bytes: bytes.to_vec(),
            }]));
        }
        if space == VIDEO {
            return Ok(Plan::Video(alloc::vec![NgpVideoWrite {
                offset: address,
                bytes: bytes.to_vec(),
            }]));
        }
        if let Some(select) = flash_select(space) {
            return Ok(Plan::Flash(alloc::vec![NgpFlashWrite {
                select,
                offset: address,
                bytes: bytes.to_vec(),
            }]));
        }
        if space == SOUND_Z80_SPACE {
            // The Z80's map is 16 bits wide, and its shared RAM sits at the bottom of it.
            // The mailbox latch, the sound chips and the open addresses are never byte
            // pokes, and one such byte refuses the range, as on the main CPU's map.
            if address.saturating_add(bytes.len() as u64) > 0x1_0000 {
                return Err(DebugError::InvalidTarget);
            }
            if address.saturating_add(bytes.len() as u64) > NgpMemory::Shared.len() as u64 {
                return Err(DebugError::Refused);
            }
            return Ok(Plan::Ram(alloc::vec![NgpMemoryWrite {
                space: NgpMemory::Shared,
                offset: address,
                bytes: bytes.to_vec(),
            }]));
        }
        if space != TLCS900H_SPACE {
            return Err(DebugError::Unsupported);
        }
        if address.saturating_add(bytes.len() as u64) > 0x100_0000 {
            return Err(DebugError::InvalidTarget);
        }
        self.resolve_logical(address, bytes)
    }

    /// Resolve a range of the main CPU's map byte by byte, side-effect-free. Work and
    /// shared RAM share a plan, so a range that crosses `$6FFF`/`$7000` stays one
    /// transaction. Every other mix of storage is refused, and so is a byte the I/O page,
    /// the BIOS or an unfitted chip select owns.
    fn resolve_logical(&self, address: u64, bytes: &[u8]) -> Result<Plan, DebugError> {
        let mut ram: Vec<NgpMemoryWrite> = Vec::new();
        let mut video: Vec<NgpVideoWrite> = Vec::new();
        let mut flash: Vec<NgpFlashWrite> = Vec::new();
        for (n, &byte) in bytes.iter().enumerate() {
            let logical = u32::try_from(address + n as u64).map_err(|_| DebugError::Refused)?;
            if let Some((view, offset)) = NgpMemory::locate(logical) {
                match ram.last_mut() {
                    Some(last)
                        if last.space == view
                            && last.offset + last.bytes.len() as u64 == offset =>
                    {
                        last.bytes.push(byte);
                    }
                    _ => ram.push(NgpMemoryWrite {
                        space: view,
                        offset,
                        bytes: alloc::vec![byte],
                    }),
                }
            } else if (0x8000..0xc000).contains(&logical) {
                let offset = u64::from(logical) - VIDEO_BASE;
                match video.last_mut() {
                    Some(last) => last.bytes.push(byte),
                    None => video.push(NgpVideoWrite {
                        offset,
                        bytes: alloc::vec![byte],
                    }),
                }
            } else if let Some((select, offset)) = self.system.ngp_flash_locate(logical) {
                match flash.last_mut() {
                    // A range that leaves its chip or wraps a repeated array is not one run
                    // of cells.
                    Some(last)
                        if last.select == select
                            && last.offset + last.bytes.len() as u64 == offset =>
                    {
                        last.bytes.push(byte);
                    }
                    Some(_) => return Err(DebugError::Refused),
                    None => flash.push(NgpFlashWrite {
                        select,
                        offset,
                        bytes: alloc::vec![byte],
                    }),
                }
            } else {
                // The I/O page, the BIOS and an unfitted select are never byte pokes.
                return Err(DebugError::Refused);
            }
        }
        match (ram.is_empty(), video.is_empty(), flash.is_empty()) {
            (false, true, true) => Ok(Plan::Ram(ram)),
            (true, false, true) => Ok(Plan::Video(video)),
            (true, true, false) => Ok(Plan::Flash(flash)),
            _ => Err(DebugError::Refused),
        }
    }

    fn read_range(&self, space: AddressSpace, offset: u64, len: usize) -> Option<Vec<u8>> {
        let storage = if let Some(view) = physical(space) {
            self.system.ngp_memory(view)
        } else if space == VIDEO {
            self.system.ngp_video().aperture
        } else {
            self.system.ngp_flash_array(flash_select(space)?)?
        };
        let start = usize::try_from(offset).ok()?;
        Some(storage.get(start..start.checked_add(len)?)?.to_vec())
    }

    fn apply_video(
        &mut self,
        writes: &[NgpVideoWrite],
        origin: MutationOrigin,
        kind: EntryKind,
        exact: bool,
    ) -> Result<bool, DebugError> {
        let changes = if exact {
            self.system.ngp_debug_restore_video(writes)
        } else {
            self.system.ngp_debug_write_video(writes)
        }
        .map_err(map_video)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(
                |NgpVideoChange {
                     offset,
                     before,
                     after,
                 }| MutationChange::Memory {
                    space: VIDEO,
                    address: offset,
                    before,
                    after,
                },
            )
            .collect();
        self.account(changes, origin, kind);
        Ok(true)
    }

    fn apply_flash(
        &mut self,
        writes: &[NgpFlashWrite],
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let changes = self
            .system
            .ngp_debug_write_flash(writes)
            .map_err(map_flash)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let changes = changes
            .into_iter()
            .map(
                |NgpFlashChange {
                     select,
                     offset,
                     before,
                     after,
                 }| MutationChange::Memory {
                    space: flash_space(select),
                    address: offset,
                    before,
                    after,
                },
            )
            .collect();
        self.account(changes, origin, kind);
        Ok(true)
    }

    pub(super) fn edit_memory_impl(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        match self.resolve(space, address, bytes)? {
            Plan::Ram(writes) => {
                self.apply_memory(&writes, MutationOrigin::UserEdit, EntryKind::Normal)?;
            }
            Plan::Video(writes) => {
                self.apply_video(&writes, MutationOrigin::UserEdit, EntryKind::Normal, false)?;
            }
            Plan::Flash(writes) => {
                self.apply_flash(&writes, MutationOrigin::UserEdit, EntryKind::Normal)?;
            }
        }
        Ok(())
    }

    pub(super) fn poke_registers_impl(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        // A batch names one CPU, so that its admission and its undo are one CPU's.
        let Some(first) = pokes.first() else {
            return Ok(());
        };
        if pokes.iter().any(|poke| poke.master != first.master) {
            return Err(DebugError::InvalidTarget);
        }
        match first.master {
            SOUND_Z80 => {
                let mut plan = Vec::with_capacity(pokes.len());
                for poke in pokes {
                    plan.push((z80_register(poke.name)?, poke.value));
                }
                self.apply_sound_registers(&plan, EntryKind::Normal)?;
            }
            TLCS900H => {
                let mut plan = Vec::with_capacity(pokes.len());
                for poke in pokes {
                    let value = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
                    plan.push((register(poke.name)?, value));
                }
                self.apply_registers(&plan, EntryKind::Normal)?;
            }
            _ => return Err(DebugError::InvalidTarget),
        }
        Ok(())
    }

    // One pass gathers every kind of change, so that a head names exactly one kind.
    #[allow(clippy::too_many_lines)]
    pub(super) fn undo_redo_impl(&mut self, undo: bool) -> Result<(), DebugError> {
        let head = self
            .edit
            .log
            .head(self.cut(), self.system.ngp_debug_epoch())
            .ok_or(DebugError::Unavailable)?;
        if (head.kind != EntryKind::Undo) != undo {
            return Err(DebugError::Unavailable);
        }
        let (origin, changes) = (head.entry.origin, head.entry.changes.clone());
        // The head's stored images must still be the current ones, exactly.
        let mut writes = Vec::new();
        let mut video = Vec::new();
        let mut flash = Vec::new();
        let mut pokes = Vec::new();
        let mut sound_pokes = Vec::new();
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
                    if *space == VIDEO {
                        video.push(NgpVideoWrite {
                            offset: *address,
                            bytes: before.clone(),
                        });
                    } else if let Some(select) = flash_select(*space) {
                        flash.push(NgpFlashWrite {
                            select,
                            offset: *address,
                            bytes: before.clone(),
                        });
                    } else {
                        writes.push(NgpMemoryWrite {
                            space: physical(*space).ok_or(DebugError::Unavailable)?,
                            offset: *address,
                            bytes: before.clone(),
                        });
                    }
                }
                MutationChange::Register {
                    master,
                    name,
                    before,
                    after,
                } if *master == SOUND_Z80 => {
                    let id = z80_register(name)?;
                    if self.system.ngp_sound_debug_register(id) != Some(*after) {
                        return Err(DebugError::Unavailable);
                    }
                    sound_pokes.push((id, *before));
                }
                MutationChange::Register {
                    name,
                    before,
                    after,
                    ..
                } => {
                    let id = register(name)?;
                    if u64::from(self.system.ngp_debug_register(id)) != *after {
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
        let kinds = [
            !writes.is_empty(),
            !video.is_empty(),
            !flash.is_empty(),
            !pokes.is_empty(),
            !sound_pokes.is_empty(),
        ];
        if kinds.into_iter().filter(|&named| named).count() > 1 {
            return Err(DebugError::Unsupported);
        }
        let applied = if !sound_pokes.is_empty() {
            self.apply_sound_registers(&sound_pokes, kind)?
        } else if !video.is_empty() {
            self.apply_video(&video, origin, kind, true)?
        } else if !flash.is_empty() {
            self.apply_flash(&flash, origin, kind)?
        } else if writes.is_empty() {
            self.apply_registers(&pokes, kind)?
        } else {
            self.apply_memory(&writes, origin, kind)?
        };
        if applied {
            Ok(())
        } else {
            Err(DebugError::Unavailable)
        }
    }

    pub(super) fn transcript_impl(&self) -> TranscriptView {
        self.edit
            .log
            .view(self.cut(), self.system.ngp_debug_epoch())
    }

    pub(super) fn add_freeze_impl(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        let Some(view) = physical(space) else {
            // A frozen logical range would silently follow bank changes.
            return if matches!(space, TLCS900H_SPACE | SOUND_Z80_SPACE) {
                Err(DebugError::Refused)
            } else {
                Err(DebugError::Unsupported)
            };
        };
        let len = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let storage = self.system.ngp_memory(view);
        let end = start
            .checked_add(len)
            .filter(|&end| len != 0 && end <= storage.len())
            .ok_or(DebugError::InvalidTarget)?;
        let bytes: usize = self.edit.freezes.iter().map(|f| f.bytes.len()).sum();
        if self.edit.freezes.len() >= MAX_FREEZE_ENTRIES || bytes + len > MAX_FREEZE_BYTES {
            return Err(DebugError::QueueFull);
        }
        let id = self.edit.next_freeze.max(1);
        self.edit.next_freeze = id.wrapping_add(1);
        self.edit.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes: storage[start..end].to_vec(),
        });
        Ok(id)
    }

    pub(super) fn remove_freeze_impl(&mut self, id: u64) -> Result<(), DebugError> {
        let index = self
            .edit
            .freezes
            .iter()
            .position(|f| f.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        self.edit.freezes.remove(index);
        Ok(())
    }

    pub(super) fn freezes_impl(&self) -> Vec<FreezeEntry> {
        self.edit.freezes.clone()
    }

    pub(super) fn has_freezes_impl(&self) -> bool {
        !self.edit.freezes.is_empty()
    }

    pub(super) fn clear_freezes_impl(&mut self) {
        self.edit.freezes.clear();
    }

    /// Reassert every frozen image as one counted transaction, later freezes winning an
    /// overlap. An application that finds storage already equal changes and counts nothing.
    fn apply_freezes(&mut self) {
        let mut image: BTreeMap<(u8, u64), u8> = BTreeMap::new();
        for freeze in &self.edit.freezes {
            let Some(view) = physical(freeze.space) else {
                continue;
            };
            for (n, &byte) in freeze.bytes.iter().enumerate() {
                image.insert((view as u8, freeze.address + n as u64), byte);
            }
        }
        let mut writes: Vec<NgpMemoryWrite> = Vec::new();
        for ((view, offset), byte) in image {
            let space = if view == NgpMemory::Work as u8 {
                NgpMemory::Work
            } else {
                NgpMemory::Shared
            };
            match writes.last_mut() {
                Some(last)
                    if last.space == space
                        && last.offset + last.bytes.len() as u64 == offset
                        && last.bytes.len() < MAX_SINGLE_TXN_BYTES =>
                {
                    last.bytes.push(byte);
                }
                _ => writes.push(NgpMemoryWrite {
                    space,
                    offset,
                    bytes: alloc::vec![byte],
                }),
            }
        }
        // Admission validated the ranges, so the only refusal is a changed byte inside the
        // code lookahead while a fetch is in flight. The freezes stay registered, so the
        // reassertion is deferred to the end of the next run that reaches its target.
        let Ok(changes) = self.system.ngp_debug_write(&writes) else {
            return;
        };
        let mut group: Vec<MutationChange> = Vec::new();
        let mut weight = 0;
        let mut groups = Vec::new();
        for NgpMemoryChange {
            space,
            offset,
            before,
            after,
        } in changes
        {
            if weight + before.len() > MAX_SINGLE_TXN_BYTES {
                groups.push(core::mem::take(&mut group));
                weight = 0;
            }
            weight += before.len();
            group.push(MutationChange::Memory {
                space: host(space),
                address: offset,
                before,
                after,
            });
        }
        if !group.is_empty() {
            groups.push(group);
        }
        let counted = !groups.is_empty();
        for group in groups {
            self.edit.log.append(
                TranscriptEntry {
                    seq: 0,
                    cut: self.cut(),
                    epoch: self.system.ngp_debug_epoch(),
                    origin: MutationOrigin::Freeze,
                    changes: group,
                },
                EntryKind::Normal,
            );
        }
        if counted {
            self.edit.outside_writes = self.edit.outside_writes.wrapping_add(1);
            self.cancel_step();
            self.exec.invalidate_history();
            self.stop_pc = None;
            self.observed_until = None;
        }
    }

    pub(super) fn memory_len_impl(space: AddressSpace) -> Option<u64> {
        if space == VIDEO {
            return Some(VIDEO_LEN);
        }
        physical(space).map(|view| view.len() as u64)
    }

    pub(super) fn search_start_impl(
        &mut self,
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
        let bytes = region(self.system.ngp_memory(view), request)?;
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
            cut: self.cut(),
            candidates,
        };
        let summary = search.summary();
        self.edit.search = Some(Box::new(search));
        Ok(summary)
    }

    pub(super) fn search_refine_impl(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let cut = self.cut();
        let search = self.edit.search.as_mut().ok_or(DebugError::Unavailable)?;
        let request = search.request;
        if let MemorySearchRefinement::Value(_, operand) = refinement {
            validate_value(request.format, operand)?;
        }
        let view = physical(request.space).ok_or(DebugError::InvalidTarget)?;
        let bytes = region(self.system.ngp_memory(view), request)?;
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

    pub(super) fn search_page_impl(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        let search = self.edit.search.as_ref().ok_or(DebugError::Unavailable)?;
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

    pub(super) fn search_clear_impl(&mut self) {
        self.edit.search = None;
    }

    pub(super) fn freeze_result_impl(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let search = self.edit.search.as_ref().ok_or(DebugError::Unavailable)?;
        if *revision != search.revision || search.cut != self.cut() {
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
        let bytes = region(self.system.ngp_memory(view), request)?;
        let width = request.format.width.bytes();
        let start = offset as usize;
        let live = read_bits(request.format.endian, &bytes[start..start + width]);
        if live != search.candidates[index].bits {
            return Err(DebugError::Unavailable);
        }
        self.add_freeze_impl(request.space, address, width as u64)
    }

    pub(super) const fn tracking_impl(&self) -> bool {
        self.edit.writers.is_some()
    }

    pub(super) fn set_tracking_impl(&mut self, enabled: bool) {
        if enabled == self.tracking_impl() {
            return;
        }
        let cut = self.cut();
        self.edit.writers = enabled.then(|| Writers::new(cut));
        self.exec.obs.writes = enabled.then(WriteJournal::default);
    }

    pub(super) fn writer_storage_impl(
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        if physical(space).is_some() {
            return Some((space, address));
        }
        // The sound CPU sees the shared RAM at the bottom of its own map.
        if space == super::SOUND_Z80_SPACE {
            return (address < NgpMemory::Shared.len() as u64).then_some((SHARED_RAM, address));
        }
        if space != TLCS900H_SPACE {
            return None;
        }
        let (view, offset) = NgpMemory::locate(u32::try_from(address).ok()?)?;
        Some((host(view), offset))
    }

    pub(super) fn last_writer_impl(
        &self,
        storage: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        let writers = self.edit.writers.as_ref().ok_or(DebugError::Unavailable)?;
        let view = physical(storage).ok_or(DebugError::InvalidTarget)?;
        let table = match view {
            NgpMemory::Work => &writers.work,
            NgpMemory::Shared => &writers.shared,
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
