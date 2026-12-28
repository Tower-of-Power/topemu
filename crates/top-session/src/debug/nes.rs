// SPDX-License-Identifier: MPL-2.0
//! One NES observer for conditional stop rules and retained execution analysis.

use alloc::{
    collections::{BTreeMap, VecDeque},
    vec,
    vec::Vec,
};
use core::ops::RangeInclusive;
use top_core::{
    Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, Time,
    nes::{
        ApuStems, NesConfig, NesCpuAccess, NesCpuRegisters, NesDebugEvent, NesDebugView,
        NesExpansionAudioSample, NesMemory, NesTimingProfile, Resampler,
    },
};
use top_host_api::{
    AddressSpace, AppliedWrite, CdlConfig, CdlFlags, DebugError, LastWriter, RuleId, SourceId,
    TraceConfig, TraceEntry, TraceRegisters, WriterOrigin,
};
use top_probe::{
    NesExpression, NesExpressionContext,
    expression::{Diagnostic, Unavailable},
    mos6502,
};

use super::{
    cdl::{PhysicalCdl, PhysicalCdlSpace},
    nes_apu::{NesApuMix, NesApuMonitor, NesDmcFetchLogView, PendingDmcFetch},
    nes_board::{NesA12EdgeDirection, NesA12EdgeLog, NesA12LogView, PendingA12Edge},
    nes_cpu::instruction_bytes,
    nes_events::{NesEventsLog, NesEventsView, PendingNesEvent, classify_event},
    trace::TraceBuffer,
    writers::PhysicalWriters,
};

const TRACE_LIMIT: usize = 16_384;
const HISTORY_LIMIT: usize = 131_072;

/// Source of the RP2A03 or RP2A07 in the generic debugger contract.
pub(crate) const CPU: SourceId = SourceId(0);
/// Trace banks are 8 KiB PRG pages, the smallest window common to every
/// board, so a page and a CPU address name one ROM byte.
pub(crate) const PRG_PAGE: usize = 0x2000;

/// The generic debugger's ID of a NES memory: its place in [`NesMemory::ALL`].
pub(crate) const fn space_id(space: NesMemory) -> AddressSpace {
    AddressSpace(space as u32)
}

/// Watch direction, including real instruction fetches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesAccess {
    Execute,
    Read,
    Write,
}

/// A NES debugger rule selector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NesBreak {
    Memory {
        space: NesMemory,
        range: RangeInclusive<usize>,
        access: NesAccess,
    },
    PpuRegister {
        range: RangeInclusive<u16>,
        access: NesAccess,
    },
    MapperRegister {
        range: RangeInclusive<u16>,
        access: NesAccess,
    },
    Raster {
        scanline: u16,
        dot: Option<u16>,
    },
    Nmi,
    Irq,
    SpriteZero,
}

/// Units exposed by forward stepping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesStep {
    Instruction,
    Scanline,
    Frame,
    /// A taken call runs to its return address with the stack it started from.
    Over {
        pc: u16,
        s: u8,
    },
    /// Stop after the return that leaves the current call.
    Out {
        s: u8,
    },
    /// Run to an instruction address.
    RunTo {
        pc: u16,
    },
}

/// Reason carried by each retained scheduler stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesStop {
    Hit(NesDebugEvent),
    Step(NesStep),
}

/// One retained instruction start. Bytes are peeked in the mapping at the start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesTraceEntry {
    pub at: Time,
    pub pc: u16,
    pub prg_offset: Option<usize>,
    pub registers: NesCpuRegisters,
    pub bytes: [u8; 3],
    pub len: u8,
}

/// Accumulated instruction starts and elapsed M2 cycles per code location.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NesProfileEntry {
    pub instructions: u64,
    pub cycles: u64,
}

/// Logical CPU address and optional physical PRG offset.
pub type NesProfileKey = (u16, Option<usize>);

/// Standard headerless FCEUX CDL format. One flag byte per PRG-ROM byte,
/// followed by one flag byte per CHR-ROM byte. Legacy PRG-only imports are
/// accepted. Reference: <https://fceux.com/web/help/CodeDataLogger.html>.
#[derive(Clone, Debug)]
pub struct NesCdl {
    prg: Vec<u8>,
    chr: Vec<u8>,
}

impl NesCdl {
    pub(crate) fn new(view: NesDebugView<'_>) -> Self {
        Self {
            prg: vec![0; view.memory_len(NesMemory::PrgRom)],
            chr: vec![0; view.memory_len(NesMemory::ChrRom)],
        }
    }

    /// Return the complete raw PRG and CHR flag image.
    #[must_use]
    pub fn export(&self) -> Vec<u8> {
        let mut bytes = self.prg.clone();
        bytes.extend_from_slice(&self.chr);
        bytes
    }

    /// Replace the current log. Imported flags, including extension bits, round-trip.
    ///
    /// # Errors
    /// Refuses a length inconsistent with the mounted ROM.
    pub fn import(&mut self, bytes: &[u8]) -> Result<(), DebugError> {
        let prg = self.prg.len();
        if bytes.len() == prg {
            self.prg.copy_from_slice(bytes);
            self.chr.fill(0);
        } else if bytes.len() == prg + self.chr.len() {
            self.prg.copy_from_slice(&bytes[..prg]);
            self.chr.copy_from_slice(&bytes[prg..]);
        } else {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn record(&mut self, fact: Fact) {
        match fact {
            Fact::Prg {
                offset,
                flags,
                address,
            } => {
                if let Some(byte) = self.prg.get_mut(offset) {
                    let window = u8::try_from((address >> 11) & 0x0c).unwrap_or(0);
                    *byte = (*byte & !0x0c) | window | flags;
                }
            }
            Fact::Chr { offset, flags } => {
                if let Some(byte) = self.chr.get_mut(offset) {
                    *byte |= flags;
                }
            }
            Fact::Instruction { .. } | Fact::Access { .. } | Fact::Write { .. } => {}
        }
    }
}

pub(crate) struct Rule {
    pub(crate) select: NesBreak,
    pub(crate) condition: Option<NesExpression>,
    /// Match only this data byte.
    pub(crate) value: Option<u8>,
    /// Ignore reads that fetch the program.
    pub(crate) data_only: bool,
    /// Switched off by a failed condition or after its only action. A new
    /// timeline switches it on again.
    pub(crate) disabled: bool,
}

/// A condition that could not be evaluated.
#[derive(Clone, Copy)]
pub(crate) struct Failure {
    pub(crate) rule_id: RuleId,
    pub(crate) at: Time,
    pub(crate) error: Diagnostic<Unavailable>,
}

impl Rule {
    fn admits(&self, event: NesDebugEvent) -> bool {
        let fetch = matches!(
            event,
            NesDebugEvent::Cpu {
                access: Some(
                    NesCpuAccess::Opcode | NesCpuAccess::Operand | NesCpuAccess::DiscardedOpcode
                ),
                ..
            }
        );
        !(self.data_only && fetch)
            && self
                .value
                .is_none_or(|value| event.operand().is_some_and(|(_, byte)| byte == value))
    }
}

/// A flat cartridge RAM window: its first CPU address and its length.
pub(crate) type RamWindow = (u16, usize);

/// The generic code/data log, beside the raw FCEUX image in [`NesCdl`].
pub(crate) struct AccessLog {
    pub(crate) table: PhysicalCdl,
    ram: Option<RamWindow>,
}

impl AccessLog {
    pub(crate) fn new(
        view: NesDebugView<'_>,
        config: CdlConfig,
        ram: Option<RamWindow>,
        epoch: u64,
    ) -> Self {
        let mut memories = vec![(NesMemory::PrgRom, false), (NesMemory::Wram, true)];
        if ram.is_some() {
            memories.push((NesMemory::PrgRam, true));
        }
        let spaces: Vec<_> = memories
            .into_iter()
            .map(|(memory, writable)| PhysicalCdlSpace {
                space: space_id(memory),
                len: view.memory_len(memory),
                writable,
            })
            .filter(|space| space.len != 0)
            .collect();
        Self {
            table: PhysicalCdl::new(config, &spaces, epoch),
            ram,
        }
    }

    fn fact(&self, view: NesDebugView<'_>, event: NesDebugEvent) -> Option<Fact> {
        let (address, write, flags) = match event {
            NesDebugEvent::Cpu {
                address,
                write: true,
                ..
            } => (address, true, CdlFlags::DATA_WRITE),
            NesDebugEvent::Cpu {
                address, access, ..
            } => (
                address,
                false,
                match access {
                    Some(NesCpuAccess::Opcode) => CdlFlags::CODE,
                    Some(NesCpuAccess::Operand) => CdlFlags::OPERAND,
                    Some(NesCpuAccess::DiscardedOpcode | NesCpuAccess::DummyRead) => return None,
                    _ => CdlFlags::DATA_READ,
                },
            ),
            NesDebugEvent::Dmc { address, .. } => (address, false, CdlFlags::DATA_READ),
            _ => return None,
        };
        let (space, offset) = view.cpu_storage(address, write).or_else(|| {
            let (start, len) = self.ram?;
            let offset = usize::from(address.checked_sub(start)?);
            (offset < len).then_some((NesMemory::PrgRam, offset))
        })?;
        Some(Fact::Access {
            space,
            offset,
            flags,
            write,
        })
    }
}

/// The memories the last-writer log covers: RAM that a program writes,
/// directly or through a PPU port.
const WRITER_MEMORIES: [NesMemory; 7] = [
    NesMemory::Wram,
    NesMemory::PrgRam,
    NesMemory::ChrRam,
    NesMemory::Ciram,
    NesMemory::Palette,
    NesMemory::Oam,
    NesMemory::BoardRam,
];

/// Whether the last-writer log covers this memory.
pub(crate) fn writer_memory(space: NesMemory) -> bool {
    WRITER_MEMORIES.contains(&space)
}

/// Who last wrote each byte of RAM, for the generic last-writer query.
///
/// 1. A write is charged to the instruction that was running. A byte the
///    PPU or a DMA stores while that instruction waits is charged to it too.
/// 2. A write made before the first instruction started under the log has
///    an unknown writer.
/// 3. Secondary OAM is not covered: only the PPU writes it.
pub(crate) struct WriterLog {
    table: PhysicalWriters,
    ram: Option<RamWindow>,
    /// The instruction that is running, once one started under the log.
    pc: Option<u16>,
    /// The timeline changed, so the next run starts a new coverage window.
    stale: bool,
}

impl WriterLog {
    pub(crate) fn new(view: NesDebugView<'_>, ram: Option<RamWindow>, cut: Time) -> Self {
        let spaces: Vec<_> = WRITER_MEMORIES
            .iter()
            .map(|&memory| (space_id(memory), view.memory_len(memory)))
            .collect();
        Self {
            table: PhysicalWriters::new(cut, &spaces),
            ram,
            pc: None,
            stale: false,
        }
    }

    fn fact(&self, view: NesDebugView<'_>, event: NesDebugEvent) -> Option<Fact> {
        let (space, offset, value) = match event {
            NesDebugEvent::Cpu {
                address,
                value,
                write: true,
                ..
            } => {
                let (space, offset) = view.cpu_storage(address, true).or_else(|| {
                    let (start, len) = self.ram?;
                    let offset = usize::from(address.checked_sub(start)?);
                    (offset < len).then_some((NesMemory::PrgRam, offset))
                })?;
                (space, offset, value)
            }
            NesDebugEvent::Storage {
                space,
                offset,
                value,
                write: true,
            } => (space, offset, value),
            _ => return None,
        };
        writer_memory(space).then_some(Fact::Write {
            space,
            offset,
            value,
        })
    }

    /// Forget what ran on a timeline that is gone.
    fn restart(&mut self, cut: Time) {
        if self.stale {
            self.table.reset(cut);
            self.pc = None;
            self.stale = false;
        }
    }

    fn record(&mut self, space: NesMemory, offset: usize, value: u8, at: Time) {
        let origin = self
            .pc
            .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
                pc: pc.into(),
            });
        self.store(space, offset, value, origin, at);
    }

    fn store(
        &mut self,
        space: NesMemory,
        offset: usize,
        value: u8,
        origin: WriterOrigin,
        at: Time,
    ) {
        self.table.record_byte(
            space_id(space),
            offset as u64,
            AppliedWrite {
                origin,
                source: CPU,
                lanes: 1,
                value: value.into(),
                at,
            },
        );
    }

    /// Record a byte the debugger changed at `cut`.
    pub(crate) fn record_edit(&mut self, space: NesMemory, offset: usize, value: u8, cut: Time) {
        self.restart(cut);
        self.store(space, offset, value, WriterOrigin::DebugMutation, cut);
        self.table.retain(cut);
    }

    /// The timeline changed under the log.
    pub(crate) const fn discontinuity(&mut self) {
        self.stale = true;
        self.pc = None;
    }

    /// # Errors
    /// Refuses a memory the log does not cover and an offset outside it.
    pub(crate) fn last_writer(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        let known = self.table.last_writer(space, offset)?;
        if !self.stale {
            return Ok(known);
        }
        // Nothing has run on the new timeline yet.
        let (LastWriter::Covered { through, .. }
        | LastWriter::UnknownBeforeCoverage { through, .. }) = known;
        Ok(LastWriter::UnknownBeforeCoverage {
            from: through,
            through,
        })
    }
}

#[derive(Clone, Copy)]
enum Fact {
    Instruction {
        entry: NesTraceEntry,
        cycle: u64,
    },
    Prg {
        offset: usize,
        flags: u8,
        address: u16,
    },
    Chr {
        offset: usize,
        flags: u8,
    },
    Access {
        space: NesMemory,
        offset: usize,
        flags: CdlFlags,
        write: bool,
    },
    Write {
        space: NesMemory,
        offset: usize,
        value: u8,
    },
}

pub(crate) struct NesSharedObserver {
    pub(crate) rules: BTreeMap<RuleId, Rule>,
    pub(crate) step: Option<(RuleId, NesStep, Time)>,
    /// The instruction before the next one is a return, for [`NesStep::Out`].
    pub(crate) returning: bool,
    /// Address of the last retained instruction start.
    pub(crate) last_pc: Option<u16>,
    pub(crate) trace_log: Option<TraceBuffer>,
    pub(crate) access_log: Option<AccessLog>,
    pub(crate) writers: Option<WriterLog>,
    pub(crate) trace: VecDeque<NesTraceEntry>,
    pub(crate) tracing: bool,
    pub(crate) cdl: Option<NesCdl>,
    pub(crate) profiling: bool,
    pub(crate) profile: BTreeMap<NesProfileKey, NesProfileEntry>,
    pub(crate) history: VecDeque<Time>,
    events: Option<NesEventsLog>,
    events_epoch: u64,
    a12_log: Option<NesA12EdgeLog>,
    a12_epoch: u64,
    speculative_a12_high: Option<bool>,
    apu_monitor: NesApuMonitor,
    previous: Option<(NesProfileKey, u64)>,
    pending: Vec<(u64, Fact)>,
    pending_failures: Vec<Failure>,
    /// Failures of the retained run, for the session to record.
    pub(crate) failures: Vec<Failure>,
    pending_events: Vec<(u64, PendingNesEvent)>,
    pending_a12: Vec<(u64, PendingA12Edge)>,
    pending_dmc: Vec<(u64, PendingDmcFetch)>,
    pending_audio: Vec<(u64, ApuStems, NesExpansionAudioSample)>,
    matches: Vec<RuleMatch<NesStop>>,
}

impl NesSharedObserver {
    pub(crate) fn new() -> Self {
        Self {
            rules: BTreeMap::new(),
            step: None,
            returning: false,
            last_pc: None,
            trace_log: None,
            access_log: None,
            writers: None,
            trace: VecDeque::new(),
            tracing: false,
            cdl: None,
            profiling: false,
            profile: BTreeMap::new(),
            history: VecDeque::new(),
            events: None,
            events_epoch: 0,
            a12_log: None,
            a12_epoch: 0,
            speculative_a12_high: None,
            apu_monitor: NesApuMonitor::new(),
            previous: None,
            pending: Vec::new(),
            pending_failures: Vec::new(),
            failures: Vec::new(),
            pending_events: Vec::new(),
            pending_a12: Vec::new(),
            pending_dmc: Vec::new(),
            pending_audio: Vec::new(),
            matches: Vec::new(),
        }
    }

    pub(crate) const fn events_enabled(&self) -> bool {
        self.events.is_some()
    }

    pub(crate) const fn a12_log_enabled(&self) -> bool {
        self.a12_log.is_some()
    }

    pub(crate) const fn dmc_log_enabled(&self) -> bool {
        self.apu_monitor.dmc_log_enabled()
    }

    pub(crate) const fn apu_mix(&self) -> NesApuMix {
        self.apu_monitor.mix()
    }

    pub(crate) fn apu_tool_pcm(&self) -> Option<(u64, &[[i16; 2]])> {
        self.apu_monitor.retained_pcm()
    }

    pub(crate) fn has_active_tools(&self) -> bool {
        self.rules.values().any(|rule| !rule.disabled)
            || self.step.is_some()
            || self.tracing
            || self.trace_log.is_some()
            || self.access_log.is_some()
            || self.writers.is_some()
            || self.cdl.is_some()
            || self.profiling
            || self.events.is_some()
            || self.a12_log.is_some()
            || self.apu_monitor.is_active()
    }

    pub(crate) fn set_events_enabled(
        &mut self,
        enabled: bool,
        timing: NesTimingProfile,
        cut: Time,
    ) {
        if enabled {
            if self.events.is_none() {
                self.events_epoch = self.events_epoch.wrapping_add(1);
                self.events = Some(NesEventsLog::new(self.events_epoch, timing, cut));
                self.pending_events.clear();
            }
        } else if self.events.take().is_some() {
            self.events_epoch = self.events_epoch.wrapping_add(1);
            self.pending_events.clear();
        }
    }

    pub(crate) fn clear_events(&mut self, cut: Time) -> Result<(), DebugError> {
        let Some(log) = self.events.as_mut() else {
            return Err(DebugError::Unavailable);
        };
        self.events_epoch = self.events_epoch.wrapping_add(1);
        log.clear(self.events_epoch, cut);
        self.pending_events.clear();
        Ok(())
    }

    pub(crate) fn discontinuity_events(&mut self) {
        self.pending_events.clear();
        if let Some(log) = self.events.as_mut() {
            self.events_epoch = self.events_epoch.wrapping_add(1);
            log.discontinuity(self.events_epoch);
        }
    }

    pub(crate) fn truncate_events_from(&mut self, target: Time) {
        self.pending_events.clear();
        if let Some(log) = self.events.as_mut() {
            log.truncate_from(target);
        }
    }

    pub(crate) fn events_view(&self, cut: Time) -> Result<NesEventsView, DebugError> {
        self.events
            .as_ref()
            .map(|log| log.view(cut))
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn set_a12_log_enabled(&mut self, enabled: bool, initial_high: bool) {
        if enabled {
            if self.a12_log.is_none() {
                self.a12_epoch = self.a12_epoch.wrapping_add(1);
                self.a12_log = Some(NesA12EdgeLog::new(self.a12_epoch, initial_high));
                self.speculative_a12_high = Some(initial_high);
                self.pending_a12.clear();
            }
        } else if self.a12_log.take().is_some() {
            self.a12_epoch = self.a12_epoch.wrapping_add(1);
            self.speculative_a12_high = None;
            self.pending_a12.clear();
        }
    }

    pub(crate) fn ensure_a12_baseline(&mut self, initial_high: bool) {
        if let Some(log) = self.a12_log.as_mut() {
            log.set_baseline(initial_high);
            if self.speculative_a12_high.is_none() {
                self.speculative_a12_high = log.last_high();
            }
        }
    }

    pub(crate) fn clear_a12_log(&mut self, initial_high: bool) -> Result<(), DebugError> {
        let Some(log) = self.a12_log.as_mut() else {
            return Err(DebugError::Unavailable);
        };
        self.a12_epoch = self.a12_epoch.wrapping_add(1);
        log.clear(self.a12_epoch, Some(initial_high));
        self.speculative_a12_high = Some(initial_high);
        self.pending_a12.clear();
        Ok(())
    }

    pub(crate) fn a12_log_view(&self, cut: Time) -> Option<NesA12LogView> {
        self.a12_log.as_ref().map(|log| log.view(cut))
    }

    pub(crate) fn discontinuity_a12(&mut self) {
        self.pending_a12.clear();
        self.speculative_a12_high = None;
        if let Some(log) = self.a12_log.as_mut() {
            self.a12_epoch = self.a12_epoch.wrapping_add(1);
            log.clear(self.a12_epoch, None);
        }
    }

    pub(crate) fn truncate_a12_from(&mut self, target: Time, baseline: bool) {
        self.pending_a12.clear();
        if let Some(log) = self.a12_log.as_mut() {
            log.truncate_from(target, baseline);
            self.speculative_a12_high = Some(baseline);
        }
    }

    pub(crate) fn set_apu_mix(&mut self, mix: NesApuMix) {
        self.pending_audio.clear();
        self.apu_monitor.set_mix(mix);
    }

    pub(crate) fn set_dmc_log_enabled(&mut self, enabled: bool) {
        self.pending_dmc.clear();
        self.apu_monitor.set_dmc_log_enabled(enabled);
    }

    pub(crate) fn clear_dmc_log(&mut self) -> Result<(), DebugError> {
        self.pending_dmc.clear();
        if self.apu_monitor.clear_dmc_log() {
            Ok(())
        } else {
            Err(DebugError::Unavailable)
        }
    }

    pub(crate) fn dmc_log_view(&self, cut: Time) -> Option<NesDmcFetchLogView> {
        self.apu_monitor.dmc_log_view(cut)
    }

    pub(crate) fn discontinuity_apu(&mut self) {
        self.pending_dmc.clear();
        self.pending_audio.clear();
        self.apu_monitor.discontinuity();
    }

    pub(crate) fn truncate_apu_from(&mut self, target: Time) {
        self.pending_dmc.clear();
        self.pending_audio.clear();
        self.apu_monitor.truncate_from(target);
    }

    pub(crate) fn reset_profile_span(&mut self) {
        self.previous = None;
    }

    pub(crate) fn commit(
        &mut self,
        from: Time,
        cut: Time,
        frame_cut: bool,
        frame_seq: u64,
        config: NesConfig,
        aligned_resampler: Resampler,
    ) {
        let mut pending = core::mem::take(&mut self.pending);
        if let Some(log) = self.writers.as_mut() {
            log.restart(from);
        }
        for &(edge, fact) in pending.iter().take_while(|(edge, _)| *edge < cut.edge) {
            if let Some(cdl) = self.cdl.as_mut() {
                cdl.record(fact);
            }
            match fact {
                Fact::Instruction { entry, cycle } => {
                    if let Some(log) = self.writers.as_mut() {
                        log.pc = Some(entry.pc);
                    }
                    self.commit_instruction(entry, cycle);
                }
                Fact::Access {
                    space,
                    offset,
                    flags,
                    write,
                } => {
                    if let Some(log) = self.access_log.as_mut() {
                        log.table.mark(space_id(space), offset as u64, flags, write);
                    }
                }
                Fact::Write {
                    space,
                    offset,
                    value,
                } => {
                    if let Some(log) = self.writers.as_mut() {
                        log.record(space, offset, value, Time::nes(edge));
                    }
                }
                Fact::Prg { .. } | Fact::Chr { .. } => {}
            }
        }
        if let Some(log) = self.writers.as_mut() {
            log.table.retain(cut);
        }
        pending.clear();
        self.pending = pending;

        for failure in self.pending_failures.drain(..) {
            // The next run meets an event at the cut again.
            if failure.at.edge < cut.edge
                && let Some(rule) = self.rules.get_mut(&failure.rule_id)
            {
                rule.disabled = true;
                self.failures.push(failure);
            }
        }

        let mut pending_events = core::mem::take(&mut self.pending_events);
        if let Some(log) = self.events.as_mut() {
            log.retain_pass(from, cut, &pending_events);
            if frame_cut {
                log.finish_frame(frame_seq, cut);
            }
        }
        pending_events.clear();
        self.pending_events = pending_events;

        let mut pending_a12 = core::mem::take(&mut self.pending_a12);
        if let Some(log) = self.a12_log.as_mut() {
            log.retain_pass(from, cut, &pending_a12);
            self.speculative_a12_high = log.last_high();
        }
        pending_a12.clear();
        self.pending_a12 = pending_a12;

        let mut pending_dmc = core::mem::take(&mut self.pending_dmc);
        let mut pending_audio = core::mem::take(&mut self.pending_audio);
        self.apu_monitor.commit(
            from,
            cut,
            frame_cut,
            config.profile.timing(),
            config.mixer_revision,
            config.expansion_routing,
            aligned_resampler,
            &pending_dmc,
            &pending_audio,
        );
        pending_dmc.clear();
        pending_audio.clear();
        self.pending_dmc = pending_dmc;
        self.pending_audio = pending_audio;

        self.matches.clear();
    }

    fn commit_instruction(&mut self, entry: NesTraceEntry, cycle: u64) {
        push_bounded(&mut self.history, entry.at, HISTORY_LIMIT);
        self.last_pc = Some(entry.pc);
        if let Some(log) = self.trace_log.as_mut() {
            let row = trace_row(&entry, log.config());
            log.record(row);
        }
        if self.tracing {
            push_bounded(&mut self.trace, entry, TRACE_LIMIT);
        }
        if self.profiling {
            let key = (entry.pc, entry.prg_offset);
            if let Some((previous, started)) = self.previous.replace((key, cycle)) {
                let profile = self.profile.entry(previous).or_default();
                profile.cycles = profile.cycles.saturating_add(cycle.saturating_sub(started));
            }
            let profile = self.profile.entry(key).or_default();
            profile.instructions = profile.instructions.saturating_add(1);
        }
    }

    fn collect(&mut self, view: NesDebugView<'_>, event: NesDebugEvent, at: u64) {
        if self.events.is_some() {
            classify_event(view, event, &mut self.pending_events, at);
        }
        if self.a12_log.is_some()
            && let NesDebugEvent::PpuAddr {
                address,
                render,
                irq_clocked,
                a12_low_edges,
            } = event
        {
            let high = (address & 0x1000) != 0;
            let prev = self.speculative_a12_high.unwrap_or(false);
            if high != prev {
                self.speculative_a12_high = Some(high);
                let (line, dot) = view.current_dot_position();
                let direction = if high {
                    NesA12EdgeDirection::Rising
                } else {
                    NesA12EdgeDirection::Falling
                };
                self.pending_a12.push((
                    at,
                    PendingA12Edge {
                        m2_cycle: view.cpu_cycle(),
                        line,
                        dot,
                        address,
                        direction,
                        render,
                        irq_clocked,
                        a12_low_edges,
                    },
                ));
            }
        }
        if self.apu_monitor.dmc_log_enabled()
            && let NesDebugEvent::Dmc { address, value } = event
        {
            let (line, dot) = view.current_dot_position();
            self.pending_dmc.push((
                at,
                PendingDmcFetch {
                    m2_cycle: view.cpu_cycle(),
                    line,
                    dot,
                    address,
                    value,
                },
            ));
        }
        if !self.apu_monitor.mix().is_all_audible()
            && let NesDebugEvent::Audio { stems, expansion } = event
        {
            self.pending_audio.push((at, stems, expansion));
        }
        let fact = if let NesDebugEvent::Instruction(pc) = event {
            let prg_offset = offset(view.cpu_storage(pc, false), NesMemory::PrgRom);
            let captured = self.tracing || self.trace_log.is_some();
            let bytes = if captured {
                instruction_bytes(view, pc)
            } else {
                [0; 3]
            };
            let len = if captured {
                u8::try_from(mos6502::instruction_len(bytes[0])).unwrap_or(0)
            } else {
                0
            };
            Some(Fact::Instruction {
                entry: NesTraceEntry {
                    at: Time::nes(at),
                    pc,
                    prg_offset,
                    registers: view.registers(),
                    bytes,
                    len,
                },
                cycle: view.cpu_cycle(),
            })
        } else if self.cdl.is_some() {
            cdl_fact(view, event)
        } else {
            None
        };
        if let Some(fact) = fact {
            self.pending.push((at, fact));
        }
        if let Some(fact) = self
            .access_log
            .as_ref()
            .and_then(|log| log.fact(view, event))
        {
            self.pending.push((at, fact));
        }
        if let Some(fact) = self.writers.as_ref().and_then(|log| log.fact(view, event)) {
            self.pending.push((at, fact));
        }
    }

    pub(crate) fn observe(
        inspect: &mut Inspect<NesSharedObserver>,
        view: NesDebugView<'_>,
        event: NesDebugEvent,
        at: u64,
    ) -> bool {
        let obs = &mut inspect.obs;
        obs.matches.clear();
        obs.collect(view, event, at);
        for (&rule_id, rule) in &obs.rules {
            if rule.disabled
                || !rule.select.matches(view, event)
                || !rule.admits(event)
                || obs
                    .pending_failures
                    .iter()
                    .any(|failure| failure.rule_id == rule_id)
            {
                continue;
            }
            let value = rule.condition.as_ref().map_or(Ok(1), |expr| {
                expr.evaluate(NesExpressionContext {
                    view,
                    tick: at,
                    event: Some(event),
                })
            });
            match value {
                Ok(0) => {}
                Ok(_) => obs.matches.push(RuleMatch {
                    rule_id,
                    reason: NesStop::Hit(event),
                }),
                Err(error) => obs.pending_failures.push(Failure {
                    rule_id,
                    at: Time::nes(at),
                    error,
                }),
            }
        }
        if let Some((rule_id, step, start)) = obs.step
            && let NesDebugEvent::Instruction(pc) = event
        {
            let s = view.registers().s;
            let reached = match step {
                NesStep::Instruction => true,
                NesStep::Over { pc: to, s: from } => pc == to && s == from,
                NesStep::RunTo { pc: to } => pc == to,
                NesStep::Out { s: from } => {
                    let returned = core::mem::replace(&mut obs.returning, returns(view, pc));
                    // The stack pointer wraps inside page one.
                    returned && (1..=127).contains(&s.wrapping_sub(from))
                }
                NesStep::Scanline | NesStep::Frame => false,
            };
            if reached && at > start.edge {
                obs.matches.push(RuleMatch {
                    rule_id,
                    reason: NesStop::Step(step),
                });
            }
        }
        !obs.matches.is_empty()
    }
}

/// Whether the instruction at `pc` returns from a call or an interrupt.
pub(crate) fn returns(view: NesDebugView<'_>, pc: u16) -> bool {
    view.peek(NesMemory::CpuBus, usize::from(pc))
        .is_some_and(|opcode| mos6502::flow(opcode) == mos6502::Flow::Return)
}

fn trace_row(entry: &NesTraceEntry, config: TraceConfig) -> TraceEntry {
    let mut bytes = [0; top_host_api::MAX_TRACE_BYTES];
    bytes[..3].copy_from_slice(&entry.bytes);
    let r = entry.registers;
    TraceEntry {
        context: None,
        seq: 0,
        cut: entry.at,
        source: CPU,
        pc: u32::from(entry.pc),
        bank: entry
            .prg_offset
            .and_then(|offset| u16::try_from(offset / PRG_PAGE).ok()),
        bytes,
        len: entry.len,
        registers: config.capture_registers.then_some(TraceRegisters::Mos6502 {
            a: r.a,
            x: r.x,
            y: r.y,
            s: r.s,
            p: r.p,
        }),
        snes: None,
    }
}

fn push_bounded<T>(queue: &mut VecDeque<T>, value: T, limit: usize) {
    if queue.len() == limit {
        queue.pop_front();
    }
    queue.push_back(value);
}

fn offset(location: Option<(NesMemory, usize)>, space: NesMemory) -> Option<usize> {
    location
        .filter(|&(mapped, _)| mapped == space)
        .map(|(_, offset)| offset)
}

fn cdl_fact(view: NesDebugView<'_>, event: NesDebugEvent) -> Option<Fact> {
    match event {
        NesDebugEvent::Cpu {
            address,
            write: false,
            access,
            ..
        } => {
            let flags = match access {
                Some(NesCpuAccess::Opcode | NesCpuAccess::Operand) => 1,
                Some(NesCpuAccess::DiscardedOpcode | NesCpuAccess::DummyRead) => return None,
                _ => 2,
            };
            let offset = offset(view.cpu_storage(address, false), NesMemory::PrgRom)?;
            Some(Fact::Prg {
                offset,
                flags,
                address,
            })
        }
        NesDebugEvent::Dmc { address, .. } => {
            let offset = offset(view.cpu_storage(address, false), NesMemory::PrgRom)?;
            Some(Fact::Prg {
                offset,
                flags: 0x42,
                address,
            })
        }
        NesDebugEvent::Ppu {
            address,
            write: false,
            render,
            ..
        } => {
            let offset = offset(view.ppu_storage(address), NesMemory::ChrRom)?;
            Some(Fact::Chr {
                offset,
                flags: if render { 1 } else { 2 },
            })
        }
        _ => None,
    }
}

impl NesBreak {
    pub(crate) fn matches(&self, view: NesDebugView<'_>, event: NesDebugEvent) -> bool {
        use NesDebugEvent as E;
        match (self, event) {
            (
                Self::Memory {
                    space,
                    range,
                    access,
                },
                _,
            ) => memory_access(view, event, *space, *access).is_some_and(|at| range.contains(&at)),
            (
                Self::PpuRegister { range, access },
                E::Cpu {
                    address: address @ 0x2000..=0x3fff,
                    write,
                    ..
                },
            ) => range.contains(&(0x2000 | (address & 7))) && *access == direction(write),
            (
                Self::MapperRegister { range, access },
                E::Cpu {
                    address: address @ 0x4020..=0xffff,
                    write,
                    ..
                },
            ) => range.contains(&address) && *access == direction(write),
            (
                Self::MapperRegister {
                    range,
                    access: NesAccess::Read,
                },
                E::Dmc { address, .. },
            ) => range.contains(&address),
            (Self::Raster { scanline, dot }, E::Raster { line, dot: actual }) => {
                *scanline == line && dot.unwrap_or(0) == actual
            }
            (Self::Nmi, E::Signals(bits)) => bits & 2 != 0,
            (Self::Irq, E::Signals(bits)) => bits & 1 != 0,
            (Self::SpriteZero, E::Signals(bits)) => bits & 4 != 0,
            _ => false,
        }
    }
}

const fn direction(write: bool) -> NesAccess {
    if write {
        NesAccess::Write
    } else {
        NesAccess::Read
    }
}

fn memory_access(
    view: NesDebugView<'_>,
    event: NesDebugEvent,
    space: NesMemory,
    access: NesAccess,
) -> Option<usize> {
    use NesDebugEvent as E;
    match event {
        E::Instruction(address) if access == NesAccess::Execute => {
            cpu_offset(view, address, false, space)
        }
        E::Cpu { address, write, .. } if direction(write) == access => {
            cpu_offset(view, address, write, space)
        }
        E::Dmc { address, .. } if access == NesAccess::Read => {
            cpu_offset(view, address, false, space)
        }
        E::Ppu { address, write, .. } if direction(write) == access => {
            if space == NesMemory::PpuBus {
                Some(usize::from(address))
            } else {
                // A PPUDATA palette read has a separate external nametable refill strobe.
                let mapped = if !write && address >= 0x3f00 {
                    address & !0x1000
                } else {
                    address
                };
                offset(view.ppu_storage(mapped), space)
            }
        }
        E::Storage {
            space: actual,
            offset,
            write,
            ..
        } if actual == space && direction(write) == access => Some(offset),
        _ => None,
    }
}

fn cpu_offset(
    view: NesDebugView<'_>,
    address: u16,
    write: bool,
    space: NesMemory,
) -> Option<usize> {
    if space == NesMemory::CpuBus {
        Some(usize::from(address))
    } else {
        offset(view.cpu_storage(address, write), space)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct NesObserverMark {
    facts: usize,
    failures: usize,
    events: usize,
    a12: usize,
    a12_high: Option<bool>,
    dmc: usize,
    audio: usize,
    returning: bool,
}

impl Rewind for NesSharedObserver {
    type Mark = NesObserverMark;
    fn mark(&mut self) -> Self::Mark {
        NesObserverMark {
            facts: self.pending.len(),
            failures: self.pending_failures.len(),
            events: self.pending_events.len(),
            a12: self.pending_a12.len(),
            a12_high: self.speculative_a12_high,
            dmc: self.pending_dmc.len(),
            audio: self.pending_audio.len(),
            returning: self.returning,
        }
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.pending.truncate(mark.facts);
        self.pending_failures.truncate(mark.failures);
        self.pending_events.truncate(mark.events);
        self.pending_a12.truncate(mark.a12);
        self.speculative_a12_high = mark.a12_high;
        self.pending_dmc.truncate(mark.dmc);
        self.pending_audio.truncate(mark.audio);
        self.returning = mark.returning;
        self.matches.clear();
    }
}

impl Observer for NesSharedObserver {
    type Reason = Vec<RuleMatch<NesStop>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if self.matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(core::mem::take(&mut self.matches))
        }
    }
}
