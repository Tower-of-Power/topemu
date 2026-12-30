// SPDX-License-Identifier: MPL-2.0
//! Opt-in bounded dual-CPU Code/Data Logger (CDL) for stand-alone MD.
//!
//! Host-only session metadata: never serialized into savestates, disabled (`None`)
//! by default for zero Play overhead, and retained strictly from
//! `ExecutionPhase::Retained` passes after any provisional discovery or tie-check
//! rewinds.
//!
//! Each pass starts from the live board and cartridge. Only mapped effects
//! and instruction-start bank samples update that snapshot. Cartridge
//! coverage uses effect-time origins and the CPU fetch shadow exclusively.

use super::{ROM, SRAM, WORK_RAM, Z80_RAM, md_edges, md_evidence};
use alloc::{boxed::Box, vec, vec::Vec};
use core::cell::RefCell;
use top_core::{
    Apply, AudioStem, CycleKind, CycleStatus, Event, Flow, Md, MdRam, MdRamWrite, Observer,
    ProbeEvent, Reservation, Rewind, System, Time,
    observe::{
        InputKind, InstructionStart, MdCartByte, MdLatches, MdOrigin, ObservationFact,
        RegisterSample, StackBoundary,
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
pub(super) const RAM_PLANE_BYTES: usize =
    2 * (WORK_RAM_BYTES + SOUND_RAM_BYTES) * size_of::<CdlFlags>()
        + size_of::<[[Vec<CdlFlags>; 2]; 2]>();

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

fn cartridge_byte(lane: MdCartByte) -> Option<(CdlSpace, usize)> {
    match lane {
        MdCartByte::Program { offset, .. } => Some((CdlSpace::Rom, offset as usize)),
        MdCartByte::Sram(offset) => Some((CdlSpace::Sram, offset as usize)),
        _ => None,
    }
}

fn ram_byte(master: u8, addr: u32) -> Option<(CdlSpace, usize)> {
    match (master, addr) {
        (0, 0xa0_0000..=0xa0_ffff) if addr & 0x7fff <= 0x3fff => {
            Some((CdlSpace::SoundRam, (addr & 0x1fff) as usize))
        }
        (0, 0xe0_0000..=0xff_ffff) => Some((CdlSpace::WorkRam, (addr & 0xffff) as usize)),
        (1, 0..=0x3fff) => Some((CdlSpace::SoundRam, (addr & 0x1fff) as usize)),
        _ => None,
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
    pc: u32,
    pos: u32,
    emit: bool,
    fetch_state: Z80FetchState,
    suppress_read_addr: Option<u32>,
    insn_at: u64,
}

pub(super) struct Pass {
    mask: u8,
    physical: md_evidence::Pass,
    edges: Option<md_edges::Pass>,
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

    fn edges_for(&mut self, master: u8) -> Option<&mut md_edges::Pass> {
        let enabled = self.wants_master(master);
        self.edges.as_mut().filter(|_| enabled)
    }

    fn origin(&mut self, event: MdOrigin) {
        let enabled = match event {
            MdOrigin::SvpWord { .. } => self.mask & top_host_api::MD_SSP1601_TRACE.bits() != 0,
            MdOrigin::Cartridge { req, .. } => self.wants_master(req.master),
            _ => true,
        };
        let Some(cycle) = self
            .physical
            .observe(event, enabled || md_evidence::shared_write(event))
        else {
            return;
        };
        let Some(cpu) = cpu_flag(cycle.master).filter(|_| enabled) else {
            return;
        };
        let flags = cpu
            | if cycle.write {
                CdlFlags::DATA_WRITE
            } else {
                CdlFlags::DATA_READ
            };
        for lane in cycle.lanes.into_iter().take(cycle.size as usize) {
            if let Some((space, offset)) = cartridge_byte(lane) {
                self.push_op(cycle.at, space, offset, flags, cycle.write);
            }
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
                    pc: pc & 0xffff,
                    pos: 0,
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

    fn reset_cpu(&mut self, master: u8) {
        if master == 1 {
            // Reset may take the effected transaction before the CPU's
            // after-probe. Drop the join, never the bus sample.
            self.origin(MdOrigin::SoundEnd);
        }
        self.physical.reset_cpu(master);
        self.end_insn(master);
    }

    fn record_bytes(&mut self, master: u8, addr: u32, bytes: &[u8]) {
        match master {
            0 => self.main_bytes(addr, bytes),
            1 => self.sound_bytes(addr, bytes),
            _ => {}
        }
    }

    fn main_bytes(&mut self, addr: u32, bytes: &[u8]) {
        let Some(mut active) = self.active_m68k else {
            return;
        };
        let mask = 0x00ff_ffff_u32;
        if let (0, true, [hi, lo]) = (active.len, (addr & mask) == active.pc, bytes) {
            active.expected =
                Some(listing::m68k_bytes(u16::from_be_bytes([*hi, *lo])).min(M68K_MAX_BYTES));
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
        let pos = u32::from(active.len);
        let start_len = usize::from(active.len);
        let count = bytes.len().min(usize::from(cap).saturating_sub(start_len));
        active.len += u8::try_from(count).expect("bounded 68000 instruction bytes");
        self.active_m68k = Some(active);
        let consumed = self.physical.consumption();
        let lanes = self.physical.instruction(0, active.pc, pos, bytes);
        if let (Some(edges), 0, [hi, lo]) = (&mut self.edges, pos, bytes) {
            let jump = u16::from_be_bytes([*hi, *lo]) & 0xffc0 == 0x4ec0;
            edges.execute(0, active.insn_at, active.pc, lanes[0], jump);
        } else if let (Some(edges), Some(at)) = (&mut self.edges, consumed) {
            edges.operand(0, at, addr & mask);
        }
        for (i, lane) in lanes.into_iter().take(count).enumerate() {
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
            if let Some((space, offset)) = cartridge_byte(lane).or_else(|| ram_byte(0, byte_addr)) {
                self.push_op(active.insn_at, space, offset, flag, false);
            }
        }
    }

    fn sound_bytes(&mut self, addr: u32, bytes: &[u8]) {
        // If CDL was enabled or cleared mid-instruction, suppress the
        // paired operand read probe without emitting partial OPERAND bytes.
        let mut active = self.active_z80.unwrap_or(Z80Active {
            pc: 0,
            pos: 1,
            emit: false,
            fetch_state: Z80FetchState::Operand,
            suppress_read_addr: None,
            insn_at: 0,
        });
        let wants = active.emit && self.wants_master(1);
        for (i, &byte) in bytes.iter().enumerate() {
            let masked_addr = addr.wrapping_add(u32::try_from(i).unwrap_or(0)) & 0xffff;
            let state = active.fetch_state;
            let is_read_cycle = state == Z80FetchState::Operand;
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
            let flag = if active.pos == 0 {
                CdlFlags::CODE
            } else {
                CdlFlags::OPERAND
            } | CdlFlags::Z80;
            if wants {
                let consumed = self.physical.consumption();
                let lanes = self.physical.instruction(1, active.pc, active.pos, &[byte]);
                if let (Some(edges), Some(at)) = (&mut self.edges, consumed) {
                    if active.pos == 0 {
                        edges.execute(1, at, active.pc, lanes[0], byte == 0xe9);
                    } else {
                        edges.operand(1, at, masked_addr);
                        if state == Z80FetchState::M1Index && byte == 0xe9 {
                            edges.index_jump();
                        }
                    }
                }
                if let Some((space, offset)) =
                    cartridge_byte(lanes[0]).or_else(|| ram_byte(1, masked_addr))
                {
                    self.push_op(active.insn_at, space, offset, flag, false);
                }
            }
            active.pos = active.pos.saturating_add(1);
        }
        self.active_z80 = Some(active);
    }

    fn record_ram_write(&mut self, write: MdRamWrite) {
        if let Some(edges) = &mut self.edges {
            edges.write(write);
        }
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
                if let Some((space, offset)) = ram_byte(master, byte_addr) {
                    self.push_op(at, space, offset, flags, false);
                }
            }
        }
    }
}

pub(super) struct CdlLog {
    pub(super) since: u64,
    pub(super) cartridge_discontinuities: u64,
    config: CdlConfig,
    epoch: u64,
    pub(super) physical: md_evidence::Log,
    pub(super) edges: Option<Box<md_edges::Log>>,
    rom: Vec<CdlFlags>,
    work_ram: Vec<CdlFlags>,
    sound_ram: Vec<CdlFlags>,
    // A main-CPU upload and a Z80 execution may touch the very same byte.
    // The union alone cannot tell which producer did which.
    ram_planes: [[Vec<CdlFlags>; 2]; 2],
    sram: Option<Vec<CdlFlags>>,
    ram_code_writes: u64,
    in_flight_m68k: Option<M68kActive>,
    in_flight_z80: Option<Z80Active>,
    scratch: Vec<StagedOp>,
}

impl CdlLog {
    pub(super) fn new(
        system: &System<Md>,
        config: CdlConfig,
        epoch: u64,
        edges: bool,
    ) -> Result<Self, DebugError> {
        let physical = md_evidence::Log::new(system, edges)?;
        let edges = if edges {
            Some(Box::new(md_edges::Log::new(
                system,
                physical.view()?,
                epoch,
            )?))
        } else {
            None
        };
        let rom_len = system
            .debug_cart_rom()
            .map_or(0, <[u8]>::len)
            .min(MAX_CDL_ROM_BYTES);
        let sram_len = system
            .debug_cart_sram()
            .map_or(0, <[u8]>::len)
            .min(MAX_CDL_SRAM_BYTES);
        Ok(Self {
            since: system.cut().edge,
            cartridge_discontinuities: 0,
            config,
            epoch,
            physical,
            edges,
            rom: vec![CdlFlags::NONE; rom_len],
            work_ram: vec![CdlFlags::NONE; WORK_RAM_BYTES],
            sound_ram: vec![CdlFlags::NONE; SOUND_RAM_BYTES],
            ram_planes: core::array::from_fn(|_| {
                [
                    vec![CdlFlags::NONE; WORK_RAM_BYTES],
                    vec![CdlFlags::NONE; SOUND_RAM_BYTES],
                ]
            }),
            sram: (sram_len > 0).then(|| vec![CdlFlags::NONE; sram_len]),
            ram_code_writes: 0,
            in_flight_m68k: None,
            in_flight_z80: None,
            scratch: Vec::new(),
        })
    }

    pub(super) fn planes(&self) -> Vec<top_host_api::MdCdlPlane<'_>> {
        use top_core::observe::mars::{SOUND, WORK};
        // The journal now includes RAM too. GEN keeps the dense planes
        // across cartridge history resets, so include each RAM role once.
        let mut planes: Vec<_> = self
            .physical
            .sparse
            .populated()
            .filter(|page| !matches!(page.store, WORK | SOUND))
            .collect();
        for (cpu, ram) in md_evidence::CPUS.iter().zip(&self.ram_planes) {
            for (store, flags) in [WORK, SOUND].into_iter().zip(ram) {
                planes.push(top_host_api::MdCdlPlane {
                    producer: cpu.id,
                    store,
                    start: 0,
                    flags,
                });
            }
        }
        planes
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
        self.physical.clear();
        self.cartridge_discontinuities = 0;
        if let Some(edges) = &mut self.edges {
            edges.clear();
        }
        self.rom.fill(CdlFlags::NONE);
        self.work_ram.fill(CdlFlags::NONE);
        self.sound_ram.fill(CdlFlags::NONE);
        for plane in self.ram_planes.iter_mut().flatten() {
            plane.fill(CdlFlags::NONE);
        }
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

    pub(super) fn discontinuity_physical(&mut self) {
        // RAM planes span the whole capture, but cartridge marks restart here.
        self.cartridge_discontinuities = self.cartridge_discontinuities.saturating_add(1);
        self.physical.clear();
        if let Some(edges) = &mut self.edges {
            edges.clear();
        }
        self.in_flight_m68k = None;
        self.in_flight_z80 = None;
    }

    pub(super) fn discontinuity(&mut self, new_epoch: u64) {
        self.clear(new_epoch);
        self.since = 0; // Loading also resets the independent DMA history.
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
            physical: self.physical.begin(),
            edges: self.edges.as_deref_mut().map(md_edges::Log::begin),
            ops,
            active_m68k: self.in_flight_m68k,
            active_z80: self.in_flight_z80,
            latches,
        }
    }

    pub(super) fn discard(&mut self, mut pass: Pass) {
        if let (Some(log), Some(events)) = (&mut self.edges, pass.edges) {
            log.discard(events);
        }
        self.physical.finish(pass.physical, None);
        pass.ops.clear();
        self.restore_scratch(pass.ops);
    }

    pub(super) fn retain(&mut self, mut pass: Pass, cut: Time) {
        // A sample belongs to its effect pass, even if its receipt was
        // abandoned. Resolve any remaining bus-only row before sorting.
        pass.origin(MdOrigin::SoundEnd);
        if let (Some(log), Some(events)) = (&mut self.edges, pass.edges) {
            log.retain(events, cut);
        }
        self.physical.finish(pass.physical, Some(self.config));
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
            let flags = op.flags
                | modified_code(
                    *slot,
                    op.is_write && op.space.is_writable(),
                    &mut self.ram_code_writes,
                );
            *slot |= flags;
            if matches!(op.space, CdlSpace::WorkRam | CdlSpace::SoundRam) {
                let cpu = usize::from(flags.contains(CdlFlags::Z80));
                let ram = usize::from(op.space == CdlSpace::SoundRam);
                self.ram_planes[cpu][ram][offset] |= flags;
            }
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

pub(crate) fn summarize_space(space: AddressSpace, table: &[CdlFlags]) -> CdlSpaceSummary {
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
    physical: md_evidence::Mark,
    edges: Option<md_edges::Mark>,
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
            physical: pass.physical.mark(),
            edges: pass.edges.as_ref().map(md_edges::Pass::mark),
            active_m68k: pass.active_m68k,
            active_z80: pass.active_z80,
            latches: pass.latches,
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.base);
        let pass = self.pass.get_mut();
        pass.physical.rewind(&mark.physical);
        if let (Some(edges), Some(cursor)) = (&mut pass.edges, mark.edges) {
            edges.rewind(cursor);
        }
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
    const PHYSICAL_EVIDENCE: bool = true;
    fn md_origin(&mut self, event: MdOrigin) {
        self.pass.get_mut().origin(event);
        self.base.md_origin(event);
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
        let pass = self.pass.get_mut();
        if let Some(edges) = pass.edges_for(master) {
            edges.boundary(master, event);
        }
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
            ProbeEvent::InsnEnd { master, .. } => pass.end_insn(master),
            ProbeEvent::Accept {
                master,
                kind: InputKind::Reset,
                at,
            } => {
                if let Some(edges) = pass.edges_for(master) {
                    edges.reset(master, at);
                }
                pass.reset_cpu(master);
            }
            ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt,
                ..
            } => pass.reset_cpu(master),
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

    fn test_log() -> CdlLog {
        let system = System::<Md>::power_on(
            top_core::Board::EARLY_NTSC,
            vec![0; 0x1000].into(),
            alloc::boxed::Box::new([]),
            core::num::NonZeroU64::MIN,
        )
        .unwrap();
        CdlLog::new(&system, CdlConfig::default(), 0, false).unwrap()
    }

    #[test]
    fn only_mapped_effects_change_latches_even_with_a_cpu_filter() {
        let mut log = test_log();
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
        let mut log = test_log();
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
                pass.physical.reset_cpu(master);
                pass.end_insn(master);
                pass.record_bus_after(master, pc, 1, CycleStatus::Ok, CycleKind::Read, 2);
            }
        }
        assert!(pass.ops.is_empty());
        pass.latches.internal_boot = false;
        pass.origin(MdOrigin::Cartridge {
            req: top_core::observe::CycleReq {
                addr: 0x100,
                kind: CycleKind::Fetch,
                size: top_core::Size::Word,
                ..Default::default()
            },
            at: 2,
            data: 0x4e71,
            status: CycleStatus::Ok,
            lanes: [0x100, 0x101].map(|offset| MdCartByte::Program { offset, bank: None }),
        });
        pass.origin(MdOrigin::OtherFetch);
        pass.origin(MdOrigin::MainByte { at: 3 });
        pass.record_insn(0, 0x100, 3);
        pass.record_bytes(0, 0x100, &[0x4e, 0x71]);
        log.retain(pass, Time::md(4));
        assert_eq!(log.rom[0x100], CdlFlags::CODE | CdlFlags::M68K);
        assert_eq!(log.rom[0x101], CdlFlags::OPERAND | CdlFlags::M68K);
    }

    #[test]
    fn sound_reset_and_cut_preserve_an_effect_without_a_receipt_once() {
        use top_host_api::evidence::{CycleRole, EvidenceKind};
        for reset in [true, false] {
            let mut log = test_log();
            let mut pass = log.begin(MdLatches::default());
            pass.origin(MdOrigin::Cartridge {
                req: top_core::observe::CycleReq {
                    master: 1,
                    addr: 0x8100,
                    kind: CycleKind::Read,
                    ..Default::default()
                },
                at: 15,
                data: 0x5a,
                status: CycleStatus::Ok,
                lanes: [
                    MdCartByte::Program {
                        offset: 0x100,
                        bank: None,
                    },
                    MdCartByte::Unbacked,
                ],
            });
            if reset {
                pass.reset_cpu(1);
            }
            log.retain(pass, Time::md(16));
            let mut next = log.begin(MdLatches::default());
            next.origin(MdOrigin::SoundEnd);
            log.retain(next, Time::md(17));
            let view = log.physical.view().unwrap();
            assert_eq!(view.dropped, 0);
            assert_eq!(view.records().len(), 1);
            let row = view.records()[0];
            assert_eq!(row.part.event.at, Time::md(15));
            assert_eq!(
                row.kind,
                EvidenceKind::Cycle {
                    kind: CycleKind::Read,
                    role: CycleRole::Data,
                    status: CycleStatus::Ok,
                }
            );
            assert_eq!(log.rom[0x100], CdlFlags::DATA_READ | CdlFlags::Z80);
            let mut flags = [CdlFlags::NONE];
            log.physical
                .sparse
                .read(
                    view.stores()[0].id,
                    Some(row.part.event.producer),
                    0x100,
                    &mut flags,
                )
                .unwrap();
            assert_eq!(flags[0], CdlFlags::DATA_READ);
        }
    }

    #[test]
    fn mid_instruction_z80_clear_and_enable_suppress_operand_data_read() {
        let mut log = test_log();
        let mut pass1 = log.begin(MdLatches::default());
        pass1.record_insn(1, 0x0003, 10);
        pass1.record_bytes(1, 0x0003, &[0x3a]);
        pass1.record_bus_after(1, 0x0003, 1, CycleStatus::Ok, CycleKind::Fetch, 11);
        log.retain(pass1, Time::md(12));
        assert!(log.in_flight_z80.is_some());

        log.clear(1);
        assert!(log.in_flight_z80.is_some_and(|a| !a.emit));

        let mut pass2 = log.begin(MdLatches::default());
        pass2.record_bytes(1, 0x0004, &[0x00]);
        pass2.record_bus_after(1, 0x0004, 1, CycleStatus::Ok, CycleKind::Read, 20);
        log.retain(pass2, Time::md(21));
        assert_eq!(log.sound_ram[0x0004], CdlFlags::NONE);

        // Newly enabled CDL mid-instruction also suppresses the operand read probe.
        let mut fresh = test_log();
        let mut pass3 = fresh.begin(MdLatches::default());
        pass3.record_bytes(1, 0x0004, &[0x00]);
        pass3.record_bus_after(1, 0x0004, 1, CycleStatus::Ok, CycleKind::Read, 21);
        fresh.retain(pass3, Time::md(22));
        assert_eq!(fresh.sound_ram[0x0004], CdlFlags::NONE);
    }

    #[test]
    fn capped_sram_does_not_fall_through_to_rom() {
        let mut log = test_log();
        log.sram = Some(vec![CdlFlags::NONE; 0x100]);
        let mut pass = log.begin(MdLatches::default());
        pass.push_op(1, CdlSpace::Sram, 0x800, CdlFlags::DATA_READ, false);
        log.retain(pass, Time::md(2));
        assert!(log.rom.iter().all(|f| f.is_empty()));
        assert!(log.sram.unwrap().iter().all(|f| f.is_empty()));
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
