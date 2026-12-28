// SPDX-License-Identifier: MPL-2.0
//! Opt-in PC Engine trace, coverage, function costs and diagnostics. All
//! inputs come from the retained PCE observer, after exclusive stop discovery.

use alloc::{string::String, vec::Vec};

use top_core::{
    MemId, System,
    pce::{
        Pce, PceCpuSample, PceFact, PceMapper, PceObservation, PceSpace, StorageByte,
        TransferPhase, prelude::*,
    },
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugError, MAX_TRACE_BYTES, PCE_CPU_SOURCE,
    PceAccessRole, PceAddress, PceFaultsView, ProfileAddress, ProfilerView, Time, TraceConfig,
    TraceEntry, TraceLogView, TraceRegisters,
};
use top_probe::{listing::pce::cdl_source, symbols::pce::StorageAddress};

use super::{
    cdl::{PhysicalCdl, PhysicalCdlSpace},
    trace::TraceBuffer,
};

mod faults;
mod profile;

use self::{faults::Faults, profile::Profile};

const CDL_SPACES: [PceSpace; 8] = [
    PceSpace::Card,
    PceSpace::Wram,
    PceSpace::CardRam,
    PceSpace::CdWorkRam,
    PceSpace::SuperRam,
    PceSpace::BackupRam,
    PceSpace::ArcadeRam,
    PceSpace::AdpcmRam,
];

struct Coverage {
    log: PhysicalCdl,
    stores: Vec<(MemId, AddressSpace)>,
}

struct Instruction {
    at: Time,
    cpu: PceCpuSample,
    address: Option<ProfileAddress>,
    bytes: [u8; MAX_TRACE_BYTES],
    len: u8,
    trace: bool,
    profile: bool,
}

#[derive(Default)]
pub(crate) struct PceCode {
    trace: Option<TraceBuffer>,
    cdl: Option<Coverage>,
    profiler: Option<Profile>,
    faults: Option<Faults>,
    instruction: Option<Instruction>,
    sf2_rom: Option<MemId>,
    epoch: u64,
    trace_seq: u64,
}

impl PceCode {
    pub(crate) fn new(system: &System<Pce>) -> Self {
        Self {
            sf2_rom: (system.pce_profile().mapper == PceMapper::Sf2)
                .then(|| system.pce_debug_storage_id(PceSpace::Card))
                .flatten(),
            ..Self::default()
        }
    }

    pub(crate) const fn active(&self) -> bool {
        self.trace.is_some()
            || self.cdl.is_some()
            || self.profiler.is_some()
            || self.faults.is_some()
    }

    pub(crate) const fn needs_instructions(&self) -> bool {
        self.trace.is_some() || self.profiler.is_some() || self.faults.is_some()
    }

    pub(crate) fn observe(&mut self, observation: PceObservation) {
        let PceObservation { at, fact } = observation;
        match fact {
            PceFact::InstructionStart { cpu, .. }
                if self.trace.is_some() || self.profiler.is_some() =>
            {
                self.instruction = Some(Instruction {
                    at,
                    cpu,
                    address: None,
                    bytes: [0; MAX_TRACE_BYTES],
                    len: 0,
                    trace: self.trace.is_some(),
                    profile: self.profiler.is_some(),
                });
            }
            PceFact::Transfer {
                address,
                role,
                write,
                phase: TransferPhase::Strobe { data, storage, .. },
                ..
            } => {
                if let Some(coverage) = &mut self.cdl
                    && let Some(byte) = storage
                {
                    coverage.mark(byte, role, write);
                }
                if let PceAddress::Mapped { logical, physical } = address {
                    match role {
                        PceAccessRole::Opcode => self.opcode(logical, physical, storage, data),
                        PceAccessRole::Operand if self.trace.is_some() => {
                            self.operand(logical, data);
                        }
                        _ => {}
                    }
                }
            }
            PceFact::StorageWrite { storage, .. } => {
                if let Some(coverage) = &mut self.cdl {
                    coverage.mark(storage, PceAccessRole::Data, true);
                }
            }
            PceFact::InstructionRetired {
                pc,
                opcode,
                next_pc,
            } => self.retire(pc, opcode, next_pc, at),
            PceFact::IrqAccept => {
                if let Some(profile) = &mut self.profiler {
                    profile.interrupt();
                }
            }
            PceFact::Reset => {
                let abandoned = self.instruction.take().is_some_and(|insn| insn.profile);
                if let Some(profile) = &mut self.profiler {
                    profile.discontinuity(abandoned, true);
                }
            }
            _ => {}
        }
        if let Some(faults) = &mut self.faults {
            faults.event(observation);
        }
    }

    pub(crate) fn retained(&mut self, cut: Time) {
        if let Some(profile) = &mut self.profiler {
            profile.through = Some(cut);
        }
    }

    pub(crate) fn gap(&mut self) {
        let abandoned = self.instruction.take().is_some_and(|insn| insn.profile);
        let epoch = self.next_epoch();
        if let Some(trace) = &mut self.trace {
            trace.clear(epoch);
        }
        if let Some(coverage) = &mut self.cdl {
            coverage.log.set_epoch(epoch);
        }
        if let Some(profile) = &mut self.profiler {
            profile.discontinuity(abandoned, false);
            profile.epoch = epoch;
        }
        if let Some(faults) = &mut self.faults {
            *faults = Faults::default();
        }
    }

    fn next_epoch(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        self.epoch
    }

    fn opcode(&mut self, logical: u16, physical: u32, storage: Option<StorageByte>, opcode: u8) {
        if self.instruction.is_none() && self.faults.is_none() {
            return;
        }
        let address = ProfileAddress {
            context: None,
            pc: u32::from(logical),
            bank: Some(top_probe::symbols::pce::qualified_bank(
                physical,
                self.sf2_rom,
                storage,
            )),
        };
        if let Some(insn) = &mut self.instruction
            && insn.cpu.pc == logical
        {
            insn.address = Some(address);
            insn.bytes[0] = opcode;
            insn.len = 1;
        }
        if let Some(faults) = &mut self.faults {
            faults.opcode(address, opcode);
        }
    }

    fn operand(&mut self, logical: u16, data: u8) {
        if let Some(insn) = &mut self.instruction
            && insn.trace
            && insn.len != 0
            && logical == insn.cpu.pc.wrapping_add(u16::from(insn.len))
            && let Some(slot) = insn.bytes.get_mut(usize::from(insn.len))
        {
            *slot = data;
            insn.len += 1;
        }
    }

    fn retire(&mut self, pc: u16, opcode: u8, next_pc: u16, at: Time) {
        let pair = self.instruction.take().and_then(|insn| {
            let address = insn.address?;
            (insn.cpu.pc == pc && insn.bytes[0] == opcode).then_some((insn, address))
        });
        let Some((insn, address)) = pair else {
            if let Some(profile) = &mut self.profiler {
                profile.unpaired(next_pc);
            }
            return;
        };
        if insn.trace
            && let Some(trace) = &mut self.trace
        {
            let PceCpuSample {
                a, x, y, s, p, mpr, ..
            } = insn.cpu;
            trace.record(TraceEntry {
                context: None,
                seq: 0,
                cut: insn.at,
                source: PCE_CPU_SOURCE,
                pc: address.pc,
                bank: address.bank,
                bytes: insn.bytes,
                len: insn.len,
                registers: trace
                    .config()
                    .capture_registers
                    .then_some(TraceRegisters::Huc6280 { a, x, y, s, p, mpr }),
                snes: None,
            });
        }
        if let Some(profile) = &mut self.profiler {
            if insn.profile {
                profile.retire(address, opcode, next_pc, insn.at, at);
            } else {
                profile.unpaired(next_pc);
            }
        }
    }

    pub(crate) fn set_trace(&mut self, config: Option<TraceConfig>) {
        if self.trace_config() == config {
            return;
        }
        let epoch = self.next_epoch();
        if let Some(trace) = self.trace.take() {
            self.trace_seq = trace.next_seq();
        }
        if let Some(insn) = &mut self.instruction {
            insn.trace = false;
        }
        self.trace = config.map(|cfg| TraceBuffer::new(cfg, epoch, self.trace_seq));
    }

    pub(crate) fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(TraceBuffer::config)
    }

    pub(crate) fn trace(&self) -> TraceLogView {
        self.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.epoch,
                ..TraceLogView::default()
            },
            TraceBuffer::view,
        )
    }

    pub(crate) fn clear_trace(&mut self) -> Result<(), DebugError> {
        let epoch = self.next_epoch();
        self.trace
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(epoch);
        if let Some(insn) = &mut self.instruction {
            insn.trace = false;
        }
        Ok(())
    }

    pub(crate) fn set_cdl(&mut self, system: &System<Pce>, config: Option<CdlConfig>) {
        if self.cdl_config() != config {
            let epoch = self.next_epoch();
            self.cdl = config.map(|cfg| Coverage::new(system, cfg, epoch));
        }
    }

    pub(crate) fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_ref().map(|cdl| cdl.log.config())
    }

    pub(crate) fn cdl_summary(&self) -> CdlSummary {
        self.cdl.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.epoch,
                ..CdlSummary::default()
            },
            |cdl| cdl.log.summary(),
        )
    }

    pub(crate) fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .log
            .read(space, offset, len)
    }

    pub(crate) fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let epoch = self.next_epoch();
        self.cdl
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .log
            .clear(epoch);
        Ok(())
    }

    pub(crate) fn export(&self, system: &System<Pce>) -> Result<String, DebugError> {
        let rom = system
            .pce_debug_bytes(PceSpace::Card)
            .ok_or(DebugError::Unavailable)?;
        let flags = self.cdl_read(AddressSpace(PceSpace::Card as u32), 0, rom.len())?;
        Ok(cdl_source(rom, |offset| {
            let flags = flags[offset];
            [
                CdlFlags::CODE,
                CdlFlags::OPERAND,
                CdlFlags::DATA_READ,
                CdlFlags::DATA_WRITE,
                CdlFlags::MODIFIED_CODE,
            ]
            .map(|kind| flags.contains(kind))
        }))
    }

    pub(crate) const fn profiling(&self) -> bool {
        self.profiler.is_some()
    }

    pub(crate) fn set_profiler(&mut self, enabled: bool) {
        if self.profiling() != enabled {
            let epoch = self.next_epoch();
            self.profiler = enabled.then(|| Profile::new(epoch));
            if let Some(insn) = &mut self.instruction {
                insn.profile = false;
            }
        }
    }

    pub(crate) fn profile(&self) -> Result<ProfilerView, DebugError> {
        self.profiler
            .as_ref()
            .map(Profile::view)
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn clear_profile(&mut self) -> Result<(), DebugError> {
        let epoch = self.next_epoch();
        *self.profiler.as_mut().ok_or(DebugError::Unavailable)? = Profile::new(epoch);
        if let Some(insn) = &mut self.instruction {
            insn.profile = false;
        }
        Ok(())
    }

    pub(crate) const fn finding_faults(&self) -> bool {
        self.faults.is_some()
    }

    pub(crate) fn set_faults(&mut self, enabled: bool) {
        if self.finding_faults() != enabled {
            self.faults = enabled.then(Faults::default);
        }
    }

    pub(crate) fn faults(&self) -> Result<PceFaultsView, DebugError> {
        self.faults
            .as_ref()
            .map(Faults::view)
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn clear_faults(&mut self) -> Result<(), DebugError> {
        self.faults.as_mut().ok_or(DebugError::Unavailable)?.clear();
        Ok(())
    }
}

impl Coverage {
    fn new(system: &System<Pce>, config: CdlConfig, epoch: u64) -> Self {
        let (spaces, stores): (Vec<_>, Vec<_>) = CDL_SPACES
            .into_iter()
            .filter_map(|kind| {
                let len = system.pce_debug_bytes(kind)?.len();
                let id = system.pce_debug_storage_id(kind)?;
                let space = AddressSpace(kind as u32);
                Some((
                    PhysicalCdlSpace {
                        space,
                        len,
                        writable: kind != PceSpace::Card,
                    },
                    (id, space),
                ))
            })
            .unzip();
        Self {
            log: PhysicalCdl::new(config, &spaces, epoch),
            stores,
        }
    }

    fn mark(&mut self, byte: StorageByte, role: PceAccessRole, write: bool) {
        let key = StorageAddress::from(byte);
        let Some(&(_, space)) = self.stores.iter().find(|(id, _)| *id == key.store) else {
            return;
        };
        let class = match role {
            PceAccessRole::Opcode => CdlFlags::CODE,
            PceAccessRole::Operand => CdlFlags::OPERAND,
            PceAccessRole::Dummy => return,
            _ if write => CdlFlags::DATA_WRITE,
            _ => CdlFlags::DATA_READ,
        };
        self.log.mark(space, u64::from(key.offset), class, write);
    }
}
