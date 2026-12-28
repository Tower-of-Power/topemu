// SPDX-License-Identifier: MPL-2.0
//! Opt-in bounded dual-CPU Code/Data Logger (CDL) for stand-alone MD.
//!
//! Host-only session metadata: never serialized into savestates, disabled (`None`)
//! by default for zero Play overhead, and retained strictly from
//! `ExecutionPhase::Retained` passes after any provisional discovery or tie-check
//! rewinds.
//!
//! Each pass starts from the live board and cartridge. Only mapped effects
//! and instruction-start bank samples update that snapshot. ROM offsets
//! remain linear via `rom_mask` (banked ROM mappers such as SSF are separate).

use super::{ROM, SRAM, WORK_RAM, Z80_RAM};
use alloc::{vec, vec::Vec};
use core::cell::RefCell;
use top_core::{
    Apply, AudioStem, CycleKind, CycleStatus, Event, Flow, Md, MdRam, MdRamWrite, Observer,
    ProbeEvent, Reservation, Rewind, System, Time,
    cartridge::{Lane, ParallelKind, ParallelSave, Save},
    observe::{
        InputKind, InstructionStart, MdLatches, ObservationFact, RegisterSample, StackBoundary,
    },
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError, MAX_CDL_ROM_BYTES,
    MAX_CDL_SRAM_BYTES, TraceCpuMask,
};
use top_probe::listing;

const WORK_RAM_BYTES: usize = 0x1_0000;
const SOUND_RAM_BYTES: usize = 0x2000;
const M68K_MAX_BYTES: u8 = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CdlSpace {
    Rom,
    WorkRam,
    SoundRam,
    Sram,
}

impl CdlSpace {
    const fn is_writable(self) -> bool {
        matches!(self, Self::WorkRam | Self::SoundRam | Self::Sram)
    }
}

#[derive(Clone, Copy, Debug)]
struct CartMap {
    rom_len: usize,
    rom_mask: u32,
    sram: Option<ParallelSave>,
    sram_len: usize,
}

impl CartMap {
    fn from_system(system: &System<Md>) -> Self {
        let rom_len = system
            .debug_cart_rom()
            .map_or(0, <[u8]>::len)
            .min(MAX_CDL_ROM_BYTES);
        let sram_len = system
            .debug_cart_sram()
            .map_or(0, <[u8]>::len)
            .min(MAX_CDL_SRAM_BYTES);
        let (rom_mask, sram) = match system.cartridge_board() {
            Ok(board) => {
                let sram = match board.save {
                    Save::Parallel(save) if save.kind == ParallelKind::Sram && sram_len > 0 => {
                        Some(save)
                    }
                    _ => None,
                };
                (board.rom_mask, sram)
            }
            Err(_) => (0x3f_ffff, None),
        };
        Self {
            rom_len,
            rom_mask,
            sram,
            sram_len,
        }
    }

    fn resolve_main_bus(
        &self,
        addr: u32,
        is_write: bool,
        latches: MdLatches,
    ) -> Option<(CdlSpace, usize)> {
        let addr = addr & 0x00ff_ffff;
        match addr {
            0..=0x7f_ffff => {
                // TMSS replaces the entire 4 MiB aperture, including mirrors
                // of both the boot image and any overlapping cartridge SRAM.
                if addr <= 0x3f_ffff && latches.internal_boot {
                    return None;
                }
                if let Some(save) = self.sram
                    && latches.sram_enabled
                    && (!is_write || latches.sram_writable)
                    && (addr & !1) >= (save.start & !1)
                    && (addr & !1) <= (save.end & !1)
                {
                    match sram_index(save, addr, self.sram_len) {
                        SramLookup::Mapped(offset) => return Some((CdlSpace::Sram, offset)),
                        SramLookup::Capped => return None,
                        SramLookup::Miss if !save.other_lane_rom => return None,
                        SramLookup::Miss => {}
                    }
                }
                if !is_write && addr <= 0x3f_ffff {
                    let offset = (addr & self.rom_mask) as usize;
                    return (offset < self.rom_len).then_some((CdlSpace::Rom, offset));
                }
                None
            }
            0xa0_0000..=0xa0_ffff => {
                let offset = addr & 0x7fff;
                (!is_write && offset <= 0x3fff)
                    .then_some((CdlSpace::SoundRam, (offset & 0x1fff) as usize))
            }
            0xe0_0000..=0xff_ffff => {
                (!is_write).then_some((CdlSpace::WorkRam, (addr & 0xffff) as usize))
            }
            _ => None,
        }
    }

    fn resolve_z80(
        &self,
        addr: u32,
        is_write: bool,
        latches: MdLatches,
    ) -> Option<(CdlSpace, usize)> {
        let addr = addr & 0xffff;
        match addr {
            0x0000..=0x3fff => {
                (!is_write).then_some((CdlSpace::SoundRam, (addr & 0x1fff) as usize))
            }
            0x8000..=0xffff => {
                let external = (u32::from(latches.z80_bank) << 15) | (addr & 0x7fff);
                match external {
                    0xa0_0000..=0xa0_ffff | 0xe0_0000..=0xff_ffff => None,
                    _ => self.resolve_main_bus(external, is_write, latches),
                }
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SramLookup {
    Mapped(usize),
    Capped,
    Miss,
}

fn sram_index(save: ParallelSave, addr: u32, sram_len: usize) -> SramLookup {
    let Some(rel) = addr.checked_sub(save.start) else {
        return SramLookup::Miss;
    };
    if addr > save.end || save.bytes == 0 {
        return SramLookup::Miss;
    }
    let offset = match save.lane {
        Lane::Both => rel,
        Lane::Odd | Lane::Even if rel & 1 == 0 => rel / 2,
        Lane::Odd | Lane::Even => return SramLookup::Miss,
    };
    let physical = (offset % save.bytes) as usize;
    if physical < sram_len {
        SramLookup::Mapped(physical)
    } else {
        SramLookup::Capped
    }
}

#[derive(Clone, Copy, Debug)]
struct StagedOp {
    at: u64,
    ord: u32,
    space: CdlSpace,
    offset: u32,
    flags: CdlFlags,
    is_write: bool,
}

#[derive(Clone, Copy, Debug)]
struct M68kActive {
    pc: u32,
    len: u8,
    expected: Option<u8>,
    insn_at: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Z80FetchState {
    /// Initial M1 opcode fetch (`CycleKind::Fetch`).
    #[default]
    M1Base,
    /// M1 opcode fetch following a `DD`/`FD` index prefix (`CycleKind::Fetch`).
    M1Index,
    /// M1 opcode fetch following a `CB`/`ED` prefix (`CycleKind::Fetch`).
    M1Ext,
    /// Subsequent operand or indexed displacement/opcode bytes (`CycleKind::Read`).
    Operand,
}

#[derive(Clone, Copy, Debug)]
struct Z80Active {
    first_byte: bool,
    emit: bool,
    fetch_state: Z80FetchState,
    suppress_read_addr: Option<u32>,
    insn_at: u64,
}

pub(super) struct Pass {
    mask: u8,
    cart: CartMap,
    ops: Vec<StagedOp>,
    active_m68k: Option<M68kActive>,
    active_z80: Option<Z80Active>,
    latches: MdLatches,
}

impl Pass {
    const fn wants_master(&self, master: u8) -> bool {
        match master {
            0 => self.mask & TraceCpuMask::M68K.bits() != 0,
            1 => self.mask & TraceCpuMask::Z80.bits() != 0,
            _ => false,
        }
    }

    fn resolve(&self, master: u8, addr: u32, is_write: bool) -> Option<(CdlSpace, usize)> {
        match master {
            0 => self.cart.resolve_main_bus(addr, is_write, self.latches),
            1 => self.cart.resolve_z80(addr, is_write, self.latches),
            _ => None,
        }
    }

    fn push_op(
        &mut self,
        at: u64,
        space: CdlSpace,
        offset: usize,
        flags: CdlFlags,
        is_write: bool,
    ) {
        let Ok(offset) = u32::try_from(offset) else {
            return;
        };
        let ord = u32::try_from(self.ops.len()).unwrap_or(u32::MAX);
        self.ops.push(StagedOp {
            at,
            ord,
            space,
            offset,
            flags,
            is_write,
        });
    }

    fn record_insn(&mut self, master: u8, pc: u32, at: u64) {
        match master {
            0 => {
                if !self.wants_master(0) {
                    return;
                }
                self.active_m68k = Some(M68kActive {
                    pc: pc & 0x00ff_ffff,
                    len: 0,
                    expected: None,
                    insn_at: at,
                });
            }
            1 => {
                self.active_z80 = Some(Z80Active {
                    first_byte: true,
                    emit: self.wants_master(1),
                    fetch_state: Z80FetchState::M1Base,
                    suppress_read_addr: None,
                    insn_at: at,
                });
            }
            _ => {}
        }
    }

    fn end_insn(&mut self, master: u8) {
        match master {
            0 => self.active_m68k = None,
            1 => self.active_z80 = None,
            _ => {}
        }
    }

    fn record_bytes(&mut self, master: u8, addr: u32, bytes: &[u8]) {
        match master {
            0 => {
                let Some(mut active) = self.active_m68k else {
                    return;
                };
                let mask = 0x00ff_ffff_u32;
                if active.len == 0
                    && (addr & mask) == active.pc
                    && let [hi, lo] = *bytes
                {
                    active.expected =
                        Some(listing::m68k_bytes(u16::from_be_bytes([hi, lo])).min(M68K_MAX_BYTES));
                }
                let cap = active
                    .expected
                    .unwrap_or(M68K_MAX_BYTES)
                    .min(M68K_MAX_BYTES);
                if active.len >= cap
                    || (addr & mask) != active.pc.wrapping_add(u32::from(active.len)) & mask
                {
                    self.active_m68k = Some(active);
                    return;
                }
                let start_len = usize::from(active.len);
                let count = bytes.len().min(usize::from(cap).saturating_sub(start_len));
                active.len += u8::try_from(count).expect("bounded 68000 instruction bytes");
                self.active_m68k = Some(active);
                for i in 0..count {
                    let byte_index = start_len + i;
                    let byte_addr = active
                        .pc
                        .wrapping_add(u32::try_from(byte_index).expect("bounded index"))
                        & mask;
                    let flag = if byte_index == 0 {
                        CdlFlags::CODE
                    } else {
                        CdlFlags::OPERAND
                    } | CdlFlags::M68K;
                    if let Some((space, offset)) = self.resolve(0, byte_addr, false) {
                        self.push_op(active.insn_at, space, offset, flag, false);
                    }
                }
            }
            1 => {
                // If CDL was enabled or cleared mid-instruction, suppress the
                // paired operand read probe without emitting partial OPERAND bytes.
                let mut active = self.active_z80.unwrap_or(Z80Active {
                    first_byte: false,
                    emit: false,
                    fetch_state: Z80FetchState::Operand,
                    suppress_read_addr: None,
                    insn_at: 0,
                });
                let wants = active.emit && self.wants_master(1);
                for (i, &byte) in bytes.iter().enumerate() {
                    let masked_addr = addr.wrapping_add(u32::try_from(i).unwrap_or(0)) & 0xffff;
                    let is_read_cycle = active.fetch_state == Z80FetchState::Operand;
                    active.fetch_state = match active.fetch_state {
                        Z80FetchState::M1Base => match byte {
                            0xdd | 0xfd => Z80FetchState::M1Index,
                            0xcb | 0xed => Z80FetchState::M1Ext,
                            _ => Z80FetchState::Operand,
                        },
                        Z80FetchState::M1Index => match byte {
                            0xdd | 0xfd => Z80FetchState::M1Index,
                            0xed => Z80FetchState::M1Ext,
                            _ => Z80FetchState::Operand,
                        },
                        Z80FetchState::M1Ext | Z80FetchState::Operand => Z80FetchState::Operand,
                    };
                    if is_read_cycle {
                        active.suppress_read_addr = Some(masked_addr);
                    }
                    let flag = if active.first_byte {
                        active.first_byte = false;
                        CdlFlags::CODE
                    } else {
                        CdlFlags::OPERAND
                    } | CdlFlags::Z80;
                    if wants && let Some((space, offset)) = self.resolve(1, masked_addr, false) {
                        self.push_op(active.insn_at, space, offset, flag, false);
                    }
                }
                self.active_z80 = Some(active);
            }
            _ => {}
        }
    }

    fn record_ram_write(&mut self, write: MdRamWrite) {
        if !self.wants_master(write.master) {
            return;
        }
        let Some(cpu) = cpu_flag(write.master) else {
            return;
        };
        let space = match write.storage {
            MdRam::Work => CdlSpace::WorkRam,
            MdRam::Sound => CdlSpace::SoundRam,
        };
        let offset = usize::from(write.offset);
        let flags = CdlFlags::DATA_WRITE | cpu;
        self.push_op(write.at.edge, space, offset, flags, true);
        if matches!(write.storage, MdRam::Work) && write.lanes == 3 {
            self.push_op(write.at.edge, space, (offset + 1) & 0xffff, flags, true);
        }
    }

    fn record_bus_after(
        &mut self,
        master: u8,
        addr: u32,
        size_bytes: u8,
        status: CycleStatus,
        kind: CycleKind,
        at: u64,
    ) {
        // Suppress the CycleKind::Read probe emitted for Z80 operand/indexed fetches,
        // which were already classified as OPERAND via md_bytes in the same cycle.
        if master == 1
            && let Some(active) = &mut self.active_z80
        {
            if kind == CycleKind::Fetch {
                active.suppress_read_addr = None;
            } else if matches!(kind, CycleKind::Read | CycleKind::RmwRead)
                && active.suppress_read_addr.take() == Some(addr & 0xffff)
            {
                return;
            }
        }

        if status != CycleStatus::Ok || !self.wants_master(master) {
            return;
        }
        let Some(cpu) = cpu_flag(master) else {
            return;
        };
        let mask = pc_mask(master);
        let count = if master == 0
            && matches!(kind, CycleKind::Read | CycleKind::RmwRead)
            && (0xa0_0000..=0xa0_ffff).contains(&(addr & mask))
        {
            // A 68000 word read from Sound RAM fetches only the addressed byte
            // and duplicates it across the 16-bit bus.
            1
        } else {
            bus_bytes(master, size_bytes)
        };
        if matches!(kind, CycleKind::Read | CycleKind::RmwRead) {
            let flags = CdlFlags::DATA_READ | cpu;
            for i in 0..count {
                let byte_addr = addr.wrapping_add(i) & mask;
                if let Some((space, offset)) = self.resolve(master, byte_addr, false) {
                    self.push_op(at, space, offset, flags, false);
                }
            }
        } else if matches!(kind, CycleKind::Write | CycleKind::RmwWrite) && self.cart.sram.is_some()
        {
            // Work RAM and Sound RAM writes are recorded authoritatively by `md_ram_write`.
            let flags = CdlFlags::DATA_WRITE | cpu;
            for i in 0..count {
                let byte_addr = addr.wrapping_add(i) & mask;
                if let Some((CdlSpace::Sram, offset)) = self.resolve(master, byte_addr, true) {
                    self.push_op(at, CdlSpace::Sram, offset, flags, true);
                }
            }
        }
    }
}

pub(super) struct CdlLog {
    config: CdlConfig,
    epoch: u64,
    cart: CartMap,
    rom: Vec<CdlFlags>,
    work_ram: Vec<CdlFlags>,
    sound_ram: Vec<CdlFlags>,
    sram: Option<Vec<CdlFlags>>,
    ram_code_writes: u64,
    in_flight_m68k: Option<M68kActive>,
    in_flight_z80: Option<Z80Active>,
    scratch: Vec<StagedOp>,
}

impl CdlLog {
    pub(super) fn new(system: &System<Md>, config: CdlConfig, epoch: u64) -> Self {
        let cart = CartMap::from_system(system);
        Self {
            config,
            epoch,
            rom: vec![CdlFlags::NONE; cart.rom_len],
            work_ram: vec![CdlFlags::NONE; WORK_RAM_BYTES],
            sound_ram: vec![CdlFlags::NONE; SOUND_RAM_BYTES],
            sram: (cart.sram_len > 0).then(|| vec![CdlFlags::NONE; cart.sram_len]),
            cart,
            ram_code_writes: 0,
            in_flight_m68k: None,
            in_flight_z80: None,
            scratch: Vec::new(),
        }
    }

    pub(super) const fn config(&self) -> CdlConfig {
        self.config
    }

    pub(super) fn reconfigure(&mut self, config: CdlConfig, new_epoch: u64) -> bool {
        if self.config == config {
            return false;
        }
        self.config = config;
        self.clear(new_epoch);
        true
    }

    pub(super) fn clear(&mut self, new_epoch: u64) {
        self.rom.fill(CdlFlags::NONE);
        self.work_ram.fill(CdlFlags::NONE);
        self.sound_ram.fill(CdlFlags::NONE);
        if let Some(sram) = &mut self.sram {
            sram.fill(CdlFlags::NONE);
        }
        self.ram_code_writes = 0;
        self.epoch = new_epoch;
        self.in_flight_m68k = None;
        if let Some(active) = &mut self.in_flight_z80 {
            active.emit = false;
        }
    }

    pub(super) fn discontinuity(&mut self, new_epoch: u64) {
        self.clear(new_epoch);
        self.in_flight_z80 = None;
    }

    pub(super) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let table = match space {
            ROM => self.rom.as_slice(),
            WORK_RAM => self.work_ram.as_slice(),
            Z80_RAM => self.sound_ram.as_slice(),
            SRAM => self.sram.as_deref().ok_or(DebugError::InvalidTarget)?,
            _ => return Err(DebugError::InvalidTarget),
        };
        let start = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        let slice = table.get(start..end).ok_or(DebugError::InvalidTarget)?;
        Ok(slice.to_vec())
    }

    pub(super) fn summary(&self) -> CdlSummary {
        let mut spaces = Vec::with_capacity(if self.sram.is_some() { 4 } else { 3 });
        spaces.push(summarize_space(ROM, &self.rom));
        spaces.push(summarize_space(WORK_RAM, &self.work_ram));
        spaces.push(summarize_space(Z80_RAM, &self.sound_ram));
        if let Some(sram) = &self.sram {
            spaces.push(summarize_space(SRAM, sram));
        }
        CdlSummary {
            config: Some(self.config),
            epoch: self.epoch,
            ram_code_writes: self.ram_code_writes,
            spaces,
        }
    }

    // No persistent latch shadow can outlive a load, rewind, reset or clear.
    pub(super) fn begin(&mut self, latches: MdLatches) -> Pass {
        let mut ops = core::mem::take(&mut self.scratch);
        ops.clear();
        Pass {
            mask: self.config.cpus.bits(),
            cart: self.cart,
            ops,
            active_m68k: self.in_flight_m68k,
            active_z80: self.in_flight_z80,
            latches,
        }
    }

    pub(super) fn discard(&mut self, mut pass: Pass) {
        pass.ops.clear();
        self.restore_scratch(pass.ops);
    }

    pub(super) fn retain(&mut self, mut pass: Pass) {
        // Sort cross-CPU events chronologically so writes before execution (e.g. RAM/Z80 code load)
        // never spuriously trigger MODIFIED_CODE while writes after execution always do.
        pass.ops.sort_unstable_by_key(|op| (op.at, op.ord));
        for op in pass.ops.drain(..) {
            let offset = op.offset as usize;
            let table = match op.space {
                CdlSpace::Rom => self.rom.as_mut_slice(),
                CdlSpace::WorkRam => self.work_ram.as_mut_slice(),
                CdlSpace::SoundRam => self.sound_ram.as_mut_slice(),
                CdlSpace::Sram => match self.sram.as_deref_mut() {
                    Some(sram) => sram,
                    None => continue,
                },
            };
            let Some(slot) = table.get_mut(offset) else {
                continue;
            };
            *slot |= op.flags
                | modified_code(
                    *slot,
                    op.is_write && op.space.is_writable(),
                    &mut self.ram_code_writes,
                );
        }
        self.in_flight_m68k = pass.active_m68k;
        self.in_flight_z80 = pass.active_z80;
        self.restore_scratch(pass.ops);
    }

    fn restore_scratch(&mut self, mut buf: Vec<StagedOp>) {
        if buf.capacity() > 65_536 {
            buf.shrink_to(8_192);
        }
        self.scratch = buf;
    }
}

/// Count each committed byte write, even if an earlier write already set
/// the flag. The prior execution can belong to any producer of the store.
pub(super) fn modified_code(
    prior: CdlFlags,
    write_to_writable_store: bool,
    ram_code_writes: &mut u64,
) -> CdlFlags {
    if write_to_writable_store && prior.intersects(CdlFlags::CODE | CdlFlags::OPERAND) {
        *ram_code_writes = ram_code_writes.saturating_add(1);
        CdlFlags::MODIFIED_CODE
    } else {
        CdlFlags::NONE
    }
}

/// Descriptor for one physical storage space tracked by [`PhysicalCdl`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysicalCdlSpace {
    pub space: AddressSpace,
    pub len: usize,
    /// Backing can accept machine writes. Grants no debugger edit or freeze access.
    pub writable: bool,
}

struct PhysicalCdlTable {
    space: AddressSpace,
    writable: bool,
    flags: Vec<CdlFlags>,
}

/// Family-agnostic bounded Code/Data Logger backed by arbitrary physical spaces.
///
/// Spaces and lengths come from [`PhysicalCdlSpace`] descriptors instead of assuming
/// Mega Drive `AddressSpace` constants.
pub struct PhysicalCdl {
    config: CdlConfig,
    epoch: u64,
    ram_code_writes: u64,
    tables: Vec<PhysicalCdlTable>,
}

impl PhysicalCdl {
    /// Create a cleared logger over the given physical space descriptors.
    ///
    /// Pass physical storage lengths, never sparse addressable spans (such as `0x1_0000_0000`).
    #[must_use]
    pub fn new(config: CdlConfig, spaces: &[PhysicalCdlSpace], epoch: u64) -> Self {
        let tables = spaces
            .iter()
            .map(|descriptor| PhysicalCdlTable {
                space: descriptor.space,
                writable: descriptor.writable,
                flags: vec![CdlFlags::NONE; descriptor.len],
            })
            .collect();
        Self {
            config,
            epoch,
            ram_code_writes: 0,
            tables,
        }
    }

    #[must_use]
    pub const fn config(&self) -> CdlConfig {
        self.config
    }

    #[must_use]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Update the discontinuity epoch while preserving recorded byte flags.
    pub const fn set_epoch(&mut self, new_epoch: u64) {
        self.epoch = new_epoch;
    }

    /// Reconfigure the logger, clearing all flags and bumping the epoch when changed.
    pub fn reconfigure(&mut self, config: CdlConfig, new_epoch: u64) -> bool {
        if self.config == config {
            return false;
        }
        self.config = config;
        self.clear(new_epoch);
        true
    }

    /// Clear all recorded byte flags and start a new epoch.
    pub fn clear(&mut self, new_epoch: u64) {
        for table in &mut self.tables {
            table.flags.fill(CdlFlags::NONE);
        }
        self.ram_code_writes = 0;
        self.epoch = new_epoch;
    }

    /// Record classification flags on one physical byte. Writing to a writable byte
    /// that already has `CODE` or `OPERAND` set also sets `MODIFIED_CODE`.
    pub fn mark(&mut self, space: AddressSpace, offset: u64, flags: CdlFlags, is_write: bool) {
        let Ok(index) = usize::try_from(offset) else {
            return;
        };
        let Some(table) = self.tables.iter_mut().find(|table| table.space == space) else {
            return;
        };
        let Some(slot) = table.flags.get_mut(index) else {
            return;
        };
        *slot |=
            flags | modified_code(*slot, is_write && table.writable, &mut self.ram_code_writes);
    }

    /// Read a slice of recorded flags from one physical space.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `space` is unknown or the range
    /// exceeds the space length.
    pub fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let table = self
            .tables
            .iter()
            .find(|table| table.space == space)
            .ok_or(DebugError::InvalidTarget)?;
        let start = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        let slice = table
            .flags
            .get(start..end)
            .ok_or(DebugError::InvalidTarget)?;
        Ok(slice.to_vec())
    }

    /// Build an owned summary snapshot across every configured physical space.
    #[must_use]
    pub fn summary(&self) -> CdlSummary {
        CdlSummary {
            config: Some(self.config),
            epoch: self.epoch,
            ram_code_writes: self.ram_code_writes,
            spaces: self
                .tables
                .iter()
                .map(|table| summarize_space(table.space, &table.flags))
                .collect(),
        }
    }
}

fn summarize_space(space: AddressSpace, table: &[CdlFlags]) -> CdlSpaceSummary {
    let mut code_bytes = 0u64;
    let mut operand_bytes = 0u64;
    let mut data_read_bytes = 0u64;
    let mut data_write_bytes = 0u64;
    let mut modified_code_bytes = 0u64;
    let mut unclassified_bytes = 0u64;
    for &flags in table {
        if flags.is_empty() {
            unclassified_bytes += 1;
            continue;
        }
        if flags.contains(CdlFlags::CODE) {
            code_bytes += 1;
        }
        if flags.contains(CdlFlags::OPERAND) {
            operand_bytes += 1;
        }
        if flags.contains(CdlFlags::DATA_READ) {
            data_read_bytes += 1;
        }
        if flags.contains(CdlFlags::DATA_WRITE) {
            data_write_bytes += 1;
        }
        if flags.contains(CdlFlags::MODIFIED_CODE) {
            modified_code_bytes += 1;
        }
    }
    CdlSpaceSummary {
        space,
        total_bytes: table.len() as u64,
        code_bytes,
        operand_bytes,
        data_read_bytes,
        data_write_bytes,
        modified_code_bytes,
        unclassified_bytes,
    }
}

#[derive(Clone, Copy)]
pub(super) struct CdlMark<M> {
    base: M,
    ops_len: usize,
    active_m68k: Option<M68kActive>,
    active_z80: Option<Z80Active>,
    latches: MdLatches,
}

pub(super) struct CdlObserver<'a, O> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O> CdlObserver<'a, O> {
    pub(super) fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: pass.into(),
        }
    }
}

impl<O: Rewind> Rewind for CdlObserver<'_, O> {
    type Mark = CdlMark<O::Mark>;

    fn mark(&mut self) -> Self::Mark {
        let pass = self.pass.get_mut();
        CdlMark {
            base: self.base.mark(),
            ops_len: pass.ops.len(),
            active_m68k: pass.active_m68k,
            active_z80: pass.active_z80,
            latches: pass.latches,
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.base);
        let pass = self.pass.get_mut();
        pass.ops.truncate(mark.ops_len);
        pass.active_m68k = mark.active_m68k;
        pass.active_z80 = mark.active_z80;
        pass.latches = mark.latches;
    }
}

impl<O: Observer> Observer for CdlObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES
        | top_core::bus_probes::READ
        | top_core::bus_probes::WRITE
        | top_core::bus_probes::RMW_WRITE;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }
    const MD_LATCHES: bool = true;
    fn md_latches(&mut self, latches: MdLatches) {
        self.pass.get_mut().latches = latches;
        self.base.md_latches(latches);
    }
    const MD_RAM_WRITES: bool = true;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    const MD_EVENTS: bool = true;
    const RULE_EVENTS: bool = O::RULE_EVENTS;
    const MD_BYTES: bool = true;

    fn md_ram_write(&mut self, write: MdRamWrite) {
        self.pass.get_mut().record_ram_write(write);
        self.base.md_ram_write(write);
    }

    fn md_stack(&mut self, master: u8, event: StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.base.wants_pc_registers(master, pc)
    }

    fn md_registers(&mut self, regs: Option<RegisterSample>) {
        self.base.md_registers(regs);
    }

    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        stop: impl FnMut(u16, Time, u64, u16, Self::Reason),
    ) -> Time {
        self.base.md_finish(from, until, stop)
    }

    fn audio_stem(&mut self, stem: AudioStem, at: Time, level: [i16; 2]) {
        self.base.audio_stem(stem, at, level);
    }

    fn md_fact(&self, fact: ObservationFact) {
        self.base.md_fact(fact);
    }

    fn md_announced_handler(&self, fact: &ObservationFact) {
        self.base.md_announced_handler(fact);
    }

    fn md_instruction(&self, master: u8, start: InstructionStart) {
        if master == 1
            && let Some(bank) = start.bank
        {
            self.pass.borrow_mut().latches.z80_bank = bank;
        }
        self.base.md_instruction(master, start);
    }

    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.pass.borrow_mut().record_bytes(master, addr, bytes);
        self.base.md_bytes(master, addr, bytes);
    }

    fn event(&mut self, master: u8, event: &Event) {
        self.base.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.base.apply(resource, event);
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.base.reserve(resource, reservation);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        let pass = self.pass.get_mut();
        match *event {
            ProbeEvent::Insn { master, pc, at } => {
                pass.record_insn(master, pc, at);
            }
            ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt | InputKind::Reset,
                ..
            } => {
                pass.end_insn(master);
            }
            ProbeEvent::After {
                master,
                addr,
                size,
                kind,
                at,
                ..
            } => {
                pass.record_bus_after(master, addr, size as u8, CycleStatus::Ok, kind, at);
            }
            ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                status,
                kind,
                at,
                ..
            } => {
                pass.record_bus_after(master, addr, size as u8, status, kind, at);
            }
            _ => {}
        }
        // Adding READ to BUS_PROBES causes the scheduler to deliver AfterWithStatus.
        // Inner observers that did not subscribe to READ (such as WriteObserver and
        // WriterObserver) expect plain After, so convert back for them.
        if O::BUS_PROBES & top_core::bus_probes::READ == 0
            && let ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                pc,
                data,
                kind,
                at,
                ..
            } = *event
        {
            return self.base.probe(
                &ProbeEvent::After {
                    master,
                    addr,
                    size,
                    pc,
                    data,
                    kind,
                    at,
                },
                resumed,
            );
        }
        self.base.probe(event, resumed)
    }
}

const fn pc_mask(master: u8) -> u32 {
    if master == 0 { 0x00ff_ffff } else { 0xffff }
}

const fn cpu_flag(master: u8) -> Option<CdlFlags> {
    match master {
        0 => Some(CdlFlags::M68K),
        1 => Some(CdlFlags::Z80),
        _ => None,
    }
}

const fn bus_bytes(master: u8, size_bytes: u8) -> u32 {
    if master == 1 {
        1
    } else {
        match size_bytes {
            2 => 2,
            4 => 4,
            _ => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cart(sram: Option<ParallelSave>, sram_len: usize) -> CartMap {
        CartMap {
            rom_len: 0x1000,
            rom_mask: 0x0fff,
            sram,
            sram_len,
        }
    }

    fn test_log(cart: CartMap) -> CdlLog {
        CdlLog {
            config: CdlConfig::default(),
            epoch: 0,
            rom: vec![CdlFlags::NONE; cart.rom_len],
            work_ram: vec![CdlFlags::NONE; WORK_RAM_BYTES],
            sound_ram: vec![CdlFlags::NONE; SOUND_RAM_BYTES],
            sram: (cart.sram_len > 0).then(|| vec![CdlFlags::NONE; cart.sram_len]),
            cart,
            ram_code_writes: 0,
            in_flight_m68k: None,
            in_flight_z80: None,
            scratch: Vec::new(),
        }
    }

    #[test]
    fn only_mapped_effects_change_latches_even_with_a_cpu_filter() {
        let mut log = test_log(test_cart(None, 0));
        log.config.cpus = TraceCpuMask::M68K;
        let initial = MdLatches {
            z80_bank: 0x135,
            internal_boot: true,
            ..MdLatches::default()
        };
        let mut pass = log.begin(initial);
        for (master, addr, status, kind) in [
            (1, 0x6000, CycleStatus::Ok, CycleKind::IoWrite),
            (1, 0x6000, CycleStatus::BusError, CycleKind::Write),
            (0, 0xa1_30f1, CycleStatus::OpenBus, CycleKind::Write),
            (0, 0xa1_30f0, CycleStatus::Ok, CycleKind::Write),
            (0, 0xa1_30f3, CycleStatus::Ok, CycleKind::Write),
            (0, 0xa1_4100, CycleStatus::Ok, CycleKind::Write),
        ] {
            pass.record_bus_after(master, addr, 1, status, kind, 1);
            assert_eq!(pass.latches, initial);
        }
        let mut base = top_core::Silent;
        let mut observer = CdlObserver::new(&mut base, &mut pass);
        let mark = observer.mark();
        observer.md_instruction(
            1,
            InstructionStart {
                bank: Some(0x41),
                pc: 0x8000,
                at: Time::md(2),
            },
        );
        assert_eq!(observer.pass.borrow().latches.z80_bank, 0x41);
        let mapped = MdLatches {
            z80_bank: 0x120,
            sram_enabled: true,
            ..MdLatches::default()
        };
        observer.md_latches(mapped);
        assert_eq!(observer.pass.borrow().latches, mapped);
        observer.rewind(&mark);
        assert_eq!(pass.latches, initial);
    }

    #[test]
    fn boot_select_hides_all_main_and_banked_aliases_until_handoff() {
        let mut log = test_log(test_cart(None, 0));
        let mut pass = log.begin(MdLatches {
            internal_boot: true,
            ..MdLatches::default()
        });
        for address in [0, 0x800, 0x20_0123, 0x3f_ffff, 0xff3f_ffff] {
            pass.latches.z80_bank = u16::try_from((address & 0x3f_ffff) >> 15).unwrap();
            let banked = 0x8000 | (address & 0x7fff);
            for (master, pc) in [(0, address), (1, banked)] {
                pass.record_insn(master, pc, 1);
                pass.record_bytes(master, pc, if master == 0 { &[0x4e, 0x71] } else { &[0] });
                pass.end_insn(master);
                pass.record_bus_after(master, pc, 1, CycleStatus::Ok, CycleKind::Read, 2);
            }
        }
        assert!(pass.ops.is_empty());
        pass.latches.internal_boot = false;
        pass.record_insn(0, 0x100, 3);
        pass.record_bytes(0, 0x100, &[0x4e, 0x71]);
        log.retain(pass);
        assert_eq!(log.rom[0x100], CdlFlags::CODE | CdlFlags::M68K);
        assert_eq!(log.rom[0x101], CdlFlags::OPERAND | CdlFlags::M68K);
    }

    #[test]
    fn mid_instruction_z80_clear_and_enable_suppress_operand_data_read() {
        let mut log = test_log(test_cart(None, 0));
        let mut pass1 = log.begin(MdLatches::default());
        pass1.record_insn(1, 0x0003, 10);
        pass1.record_bytes(1, 0x0003, &[0x3a]);
        pass1.record_bus_after(1, 0x0003, 1, CycleStatus::Ok, CycleKind::Fetch, 11);
        log.retain(pass1);
        assert!(log.in_flight_z80.is_some());

        log.clear(1);
        assert!(log.in_flight_z80.is_some_and(|a| !a.emit));

        let mut pass2 = log.begin(MdLatches::default());
        pass2.record_bytes(1, 0x0004, &[0x00]);
        pass2.record_bus_after(1, 0x0004, 1, CycleStatus::Ok, CycleKind::Read, 20);
        log.retain(pass2);
        assert_eq!(log.sound_ram[0x0004], CdlFlags::NONE);

        // Newly enabled CDL mid-instruction also suppresses the operand read probe.
        let mut fresh = test_log(test_cart(None, 0));
        let mut pass3 = fresh.begin(MdLatches::default());
        pass3.record_bytes(1, 0x0004, &[0x00]);
        pass3.record_bus_after(1, 0x0004, 1, CycleStatus::Ok, CycleKind::Read, 21);
        fresh.retain(pass3);
        assert_eq!(fresh.sound_ram[0x0004], CdlFlags::NONE);
    }

    #[test]
    fn capped_sram_does_not_fall_through_to_rom() {
        let save = ParallelSave {
            kind: ParallelKind::Sram,
            lane: Lane::Odd,
            start: 0x20_0000,
            end: 0x2f_ffff,
            bytes: 0x8_0000,
            gate: top_core::cartridge::SaveGate::Always,
            retained: true,
            other_lane_rom: true,
        };
        let cart = test_cart(Some(save), 0x100);
        let latches = MdLatches {
            sram_enabled: true,
            sram_writable: true,
            ..MdLatches::default()
        };
        assert!(matches!(
            sram_index(save, 0x20_0001, 0x100),
            SramLookup::Miss
        ));
        assert!(matches!(
            sram_index(save, 0x20_1000, 0x100),
            SramLookup::Capped
        ));
        assert_eq!(
            cart.resolve_main_bus(0x20_0001, false, latches),
            Some((CdlSpace::Rom, 0x0001))
        );
        assert_eq!(cart.resolve_main_bus(0x20_1000, false, latches), None);
    }

    #[test]
    fn physical_cdl_tracks_custom_spaces_and_modified_code() {
        const DRAM: AddressSpace = AddressSpace(40);
        const ROM: AddressSpace = AddressSpace(42);
        let cfg = CdlConfig {
            cpus: TraceCpuMask::from_bits(1 << 4),
        };
        let mut cdl = PhysicalCdl::new(
            cfg,
            &[
                PhysicalCdlSpace {
                    space: DRAM,
                    len: 64,
                    writable: true,
                },
                PhysicalCdlSpace {
                    space: ROM,
                    len: 32,
                    writable: false,
                },
            ],
            1,
        );
        assert_eq!(cdl.config(), cfg);
        assert_eq!(cdl.epoch(), 1);

        cdl.mark(DRAM, 0, CdlFlags::CODE, false);
        cdl.mark(DRAM, 1, CdlFlags::OPERAND, false);
        cdl.mark(DRAM, 0, CdlFlags::DATA_WRITE, true);
        cdl.mark(ROM, 4, CdlFlags::CODE, false);
        cdl.mark(ROM, 4, CdlFlags::DATA_WRITE, true);

        let dram_flags = cdl.read(DRAM, 0, 4).unwrap();
        assert_eq!(
            dram_flags[0],
            CdlFlags::CODE | CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE
        );
        assert_eq!(dram_flags[1], CdlFlags::OPERAND);
        assert_eq!(dram_flags[2], CdlFlags::NONE);

        // Read-only physical spaces never flag self-modifying code.
        let rom_flags = cdl.read(ROM, 4, 1).unwrap();
        assert!(!rom_flags[0].contains(CdlFlags::MODIFIED_CODE));

        let summary = cdl.summary();
        assert_eq!(summary.ram_code_writes, 1);
        assert_eq!(summary.spaces.len(), 2);
        assert_eq!(summary.spaces[0].space, DRAM);
        assert_eq!(summary.spaces[0].code_bytes, 1);
        assert_eq!(summary.spaces[0].operand_bytes, 1);
        assert_eq!(summary.spaces[0].modified_code_bytes, 1);
        assert_eq!(summary.spaces[1].space, ROM);
        assert_eq!(summary.spaces[1].code_bytes, 1);

        assert_eq!(
            cdl.read(AddressSpace(99), 0, 1),
            Err(DebugError::InvalidTarget)
        );
        cdl.clear(2);
        assert_eq!(cdl.epoch(), 2);
        assert_eq!(cdl.summary().ram_code_writes, 0);
    }
}
