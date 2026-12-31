// SPDX-License-Identifier: MPL-2.0
//! Debugger of the live Mega CD session.
//!
//! One observer carries rules, steps, the instruction trace, Word RAM writers,
//! CPU coverage and the CDC history. With no active debugger feature the session stays on
//! the ordinary Play path.
//!
//! Debug master IDs are 0 main 68000, 1 Z80, 6 SSP1601 (SVP only), 7 sub
//! 68000. Access rules match the address the CPU issues, so a mirror needs a
//! rule of its own. A long access is two word cycles.

pub(crate) mod cdc;
pub(crate) mod cdl;
pub(crate) mod writers;
use alloc::{borrow::Cow, boxed::Box, collections::BTreeMap, string::String, sync::Arc, vec::Vec};
use cdl::{BIOS_SPACE, PCM_SPACE, ROM_SPACE};
use core::cell::RefCell;
use top_core::{
    CdMachine, CycleKind, CycleStatus, DebugWriteMemoryError, Flow, Inspect, MdCd, Observer,
    ProbeEvent, Rewind, RuleMatch, RunOutcome, Size, Slot, StopRequest, StopSite, System,
    TableKind, Time, observe::RegisterSample,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugCpu,
    DebugError, DebugStop, LastWriter, ListingLine, Location, MAX_TRACE_BYTES, MdProbeExt,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, Probe, Register, Rule, RuleAction, RuleId, RuleSelector, SourceId,
    StepUnit, StopDetail, StopReason, TraceConfig, TraceCpuMask, TraceEntry, TraceLogView,
    TraceRegisters,
};
use top_probe::listing::{self, Cpu};

use super::{SUB_CPU, WORD_RAM_SPACE, WordWriterMark, WordWriters};
use crate::debug::mutation::{EntryKind, MAX_SINGLE_TXN_BYTES, MutationLog};
use crate::debug::svp;
use crate::{
    NativeSession,
    debug::{
        M68K, M68K_SPACE, Z80, Z80_SPACE, cpu_activity, decode_location, field_stop,
        m68k_registers, md_chains,
        memory_search::Search,
        trace::{TraceBuffer, convert_registers},
        z80_registers,
    },
    system::{MdCdStaging, cd_outcome, stopped},
};
use top_host_api::{MD_SSP1601, MD_SSP1601_TRACE};
use top_host_api::{MutationChange, MutationOrigin, TranscriptEntry, TranscriptView};

const WORK_RAM_SPACE: AddressSpace = AddressSpace(7);
const Z80_RAM_SPACE: AddressSpace = AddressSpace(8);
pub(crate) const PRG_RAM_SPACE: AddressSpace = AddressSpace(10);
const CD_BRAM_SPACE: AddressSpace = AddressSpace(11);
const SRAM_SPACE: AddressSpace = AddressSpace(12);

const SPACES: [(AddressSpace, &str); 9] = [
    (ROM_SPACE, "Cartridge ROM"),
    (BIOS_SPACE, "Mega CD BIOS"),
    (PCM_SPACE, "PCM RAM"),
    (WORD_RAM_SPACE, "Word RAM (physical)"),
    (WORK_RAM_SPACE, "68000 work RAM"),
    (Z80_RAM_SPACE, "Z80 RAM"),
    (PRG_RAM_SPACE, "Sub 68000 PRG RAM"),
    (CD_BRAM_SPACE, "Backup RAM"),
    (SRAM_SPACE, "SRAM"),
];

pub(crate) const CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: M68K,
        name: "Main 68000",
        space: M68K_SPACE,
        address_digits: 6,
        ram_start: 0xff_0000,
    },
    DebugCpu {
        source: Z80,
        name: "Z80",
        space: Z80_SPACE,
        address_digits: 4,
        ram_start: 0,
    },
    SUB_CPU,
];
/// Core master ID and trace mask of each entry of [`CPUS`].
const MASTERS: [u8; 3] = [0, 1, 7];
const SUB_TRACE: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);
const TRACE: [TraceCpuMask; 3] = [TraceCpuMask::M68K, TraceCpuMask::Z80, SUB_TRACE];
const WORD_RAM_LEN: u32 = 0x4_0000;

fn slot(source: SourceId) -> Result<usize, DebugError> {
    CPUS.iter()
        .position(|cpu| cpu.source == source)
        .ok_or(DebugError::Unsupported)
}

fn slot_of(master: u8) -> Option<usize> {
    MASTERS.iter().position(|&id| id == master)
}

const fn decoder(slot: usize) -> Cpu {
    if slot == 1 { Cpu::Z80 } else { Cpu::M68k }
}

const fn address_mask(slot: usize) -> u32 {
    if slot == 1 { 0xffff } else { 0xff_ffff }
}

/// The last program reads of one CPU. They hold the prefetched words too, so an
/// entry gets the bytes that ran even if the code is overwritten later.
#[derive(Clone, Copy)]
struct Fetched {
    reads: [(u32, [u8; 2], u8); Self::LEN],
    next: usize,
}

impl Fetched {
    const LEN: usize = 16;
    const EMPTY: Self = Self {
        reads: [(0, [0; 2], 0); Self::LEN],
        next: 0,
    };

    fn push(&mut self, address: u32, bytes: [u8; 2], len: u8) {
        self.reads[self.next] = (address, bytes, len);
        self.next = (self.next + 1) % Self::LEN;
    }

    fn byte(&self, address: u32) -> Option<u8> {
        (1..=Self::LEN).find_map(|age| {
            let (start, bytes, len) = self.reads[(self.next + Self::LEN - age) % Self::LEN];
            let offset = address.checked_sub(start)?;
            (offset < u32::from(len)).then(|| bytes[offset as usize])
        })
    }
}

#[derive(Clone, Copy)]
struct Started {
    lane: Option<crate::debug::md_evidence::Opcode>,
    at: Time,
    pc: u32,
    registers: Option<TraceRegisters>,
}

struct Traced {
    slot: usize,
    start: Started,
    bytes: [Option<u8>; MAX_TRACE_BYTES],
}

/// Instructions seen since the last commit.
struct Capture {
    svp: svp::Trace,
    origins: RefCell<crate::debug::md_evidence::Shadow>,
    lanes: core::cell::Cell<[Option<crate::debug::md_evidence::Opcode>; 3]>,
    config: TraceConfig,
    fetched: [Fetched; 3],
    open: [Option<Started>; 3],
    registers: Option<TraceRegisters>,
    done: Vec<Traced>,
}

impl Capture {
    fn new(config: TraceConfig) -> Self {
        Self {
            svp: svp::Trace::default(),
            origins: RefCell::default(),
            lanes: core::cell::Cell::default(),
            config,
            fetched: [Fetched::EMPTY; 3],
            open: [None; 3],
            registers: None,
            done: Vec::new(),
        }
    }

    fn close(&mut self, slot: usize) {
        if let Some(mut start) = self.open[slot].take() {
            start.lane = self.lanes.get_mut()[slot].take();
            let bytes = core::array::from_fn(|i| {
                let offset = u32::try_from(i).expect("instruction length");
                self.fetched[slot].byte((start.pc + offset) & address_mask(slot))
            });
            self.done.push(Traced { slot, start, bytes });
        }
    }

    fn instruction(&mut self, slot: usize, pc: u32, at: Time) {
        self.close(slot);
        let registers = self.registers.take();
        if self.config.cpus.contains(TRACE[slot]) {
            self.open[slot] = Some(Started {
                at,
                pc,
                registers,
                lane: None,
            });
        }
    }

    fn access(&mut self, slot: usize, address: u32, size: Size, kind: CycleKind, data: u32) {
        // Z80 operands are ordinary reads. A 68000 fetches every program word.
        let program = kind == CycleKind::Fetch || slot == 1 && kind == CycleKind::Read;
        if program && self.config.cpus.contains(TRACE[slot]) {
            let [_, _, high, low] = data.to_be_bytes();
            if size == Size::Word {
                self.fetched[slot].push(address, [high, low], 2);
            } else {
                self.fetched[slot].push(address, [low, 0], 1);
            }
        }
    }
}

struct Access {
    slot: usize,
    address: u32,
    lanes: u8,
    write: bool,
    data: u32,
    status: Option<CycleStatus>,
}

impl Access {
    fn new(
        slot: usize,
        address: u32,
        size: Size,
        kind: CycleKind,
        data: u32,
        status: Option<CycleStatus>,
    ) -> Option<Self> {
        let write = match kind {
            CycleKind::Read | CycleKind::RmwRead => false,
            CycleKind::Write | CycleKind::RmwWrite => true,
            _ => return None,
        };
        // Bit 1 is the upper (even) byte, bit 0 the lower (odd) byte.
        let lanes = if slot == 1 {
            1
        } else if size == Size::Word {
            3
        } else {
            2 >> (address & 1)
        };
        Some(Self {
            slot,
            address,
            lanes,
            write,
            data,
            status,
        })
    }

    fn matches(&self, rule: &Rule) -> bool {
        let RuleSelector::Access {
            addresses,
            kind,
            lanes,
            value,
            status,
            ..
        } = &rule.selector
        else {
            return false;
        };
        let wanted = match kind {
            AccessKind::Read => !self.write,
            AccessKind::Write => self.write,
            AccessKind::Execute => false,
        };
        let first = u64::from(self.address);
        let selected = self.lanes & lanes;
        let addressed = if self.lanes == 3 {
            selected & 2 != 0 && addresses.contains(&first)
                || selected & 1 != 0 && addresses.contains(&(first + 1))
        } else {
            selected != 0 && addresses.contains(&first)
        };
        wanted
            && addressed
            && rule.source == CPUS[self.slot].source
            && value.is_none_or(|value| value == u64::from(self.data))
            && status.is_none_or(|status| self.status.is_some_and(|s| u32::from(s as u8) == status))
    }

    fn detail(&self) -> StopDetail {
        StopDetail::Access {
            space: AccessSpace::Architectural(CPUS[self.slot].space),
            address: u64::from(self.address),
            kind: if self.write {
                AccessKind::Write
            } else {
                AccessKind::Read
            },
            lanes: self.lanes,
            phase: AccessPhase::Post,
            value: Some(u64::from(self.data)),
            status: self.status.map(|status| u32::from(status as u8)),
        }
    }
}

/// Mega CD and both 32X boards share the MD and sub 68000 cycle matcher.
pub(crate) fn watch_access(
    rules: &BTreeMap<RuleId, Rule>,
    master: u8,
    address: u32,
    size: Size,
    kind: CycleKind,
    data: u32,
    status: Option<CycleStatus>,
) -> Vec<RuleMatch<StopDetail>> {
    let Some(slot) = slot_of(master) else {
        return Vec::new();
    };
    if rules.is_empty() {
        return Vec::new();
    }
    let Some(access) = Access::new(slot, address, size, kind, data, status) else {
        return Vec::new();
    };
    rules
        .iter()
        .filter(|(_, rule)| access.matches(rule))
        .map(|(&rule_id, _)| RuleMatch {
            rule_id,
            reason: access.detail(),
        })
        .collect()
}

pub(crate) struct McdObserver {
    probe_svp: bool,
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, StepUnit)>,
    next: RuleId,
    writers: Option<WordWriters>,
    capture: Option<Capture>,
    cdl: Option<RefCell<Box<cdl::Run>>>,
    cdc: Option<Box<cdc::Pass>>,
    chains: Option<RefCell<Box<md_chains::Pass>>>,
}

impl McdObserver {
    fn svp_rules(&self) -> svp::Rules<'_> {
        svp::Rules {
            rules: &self.rules,
            step: self.step,
        }
    }

    fn access(
        &mut self,
        master: u8,
        address: u32,
        size: Size,
        kind: CycleKind,
        data: u32,
        status: Option<CycleStatus>,
    ) -> Vec<RuleMatch<StopDetail>> {
        if let Some(capture) = &mut self.capture
            && let Some(slot) = slot_of(master)
        {
            capture.access(slot, address, size, kind, data);
        }
        watch_access(&self.rules, master, address, size, kind, data, status)
    }

    fn instruction(&mut self, master: u8, pc: u32, at: u64) -> Vec<RuleMatch<StopDetail>> {
        let Some(slot) = slot_of(master) else {
            return Vec::new();
        };
        let source = CPUS[slot].source;
        let pc = pc & address_mask(slot);
        if let Some(writers) = &mut self.writers {
            writers.pc(source, pc);
        }
        if let Some(capture) = &mut self.capture {
            let domain = if slot == 2 {
                top_host_api::DomainId::Cd
            } else {
                top_host_api::DomainId::Md
            };
            capture.instruction(slot, pc, Time { domain, edge: at });
        }
        self.rules
            .iter()
            .filter(|(_, rule)| {
                rule.source == source
                    && match &rule.selector {
                        RuleSelector::Instruction { pc: wanted } => *wanted == pc,
                        RuleSelector::Access {
                            kind: AccessKind::Execute,
                            addresses,
                            ..
                        } => addresses.contains(&u64::from(pc)),
                        _ => false,
                    }
            })
            .map(|(&rule_id, _)| RuleMatch {
                rule_id,
                reason: StopDetail::Instruction { pc },
            })
            .collect()
    }
}

impl Observer for McdObserver {
    const ENABLED: bool = true;
    const RULE_EVENTS: bool = true;
    const MD_BYTES: bool = true;
    const STACK_BOUNDARIES: bool = true;
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, _: u16) {
        if let Some(log) = self
            .cdl
            .as_mut()
            .and_then(|run| run.get_mut().edges.as_mut())
        {
            log.boundary(master, event);
        }
    }
    const PHYSICAL_EVIDENCE: bool = true;

    fn wants_physical_evidence(&self) -> bool {
        self.cdl.is_some() || self.capture.is_some() || self.chains.is_some()
    }

    const VDP_DMA_FIFO: bool = true;
    fn wants_vdp_fifo(&self) -> bool {
        self.chains.is_some()
    }

    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        if let Some(chains) = &self.chains {
            chains.borrow_mut().vdp(event);
        }
    }

    const MD_RAM_WRITES: bool = true;
    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().ram_write(write);
        }
    }

    fn wants_mcd_writers(&self) -> bool {
        self.writers.is_some()
    }

    fn mcd_word(&mut self, access: &top_core::observe::mcd::WordAccess) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().word(access);
        }
        // A latch for the VDP is of use only next to the FIFO events.
        if access.req.master == top_core::MasterSlot::MdVdpDma as u8 {
            return;
        }
        if let Some(capture) = &mut self.capture {
            capture.origins.get_mut().word_origin(access);
        }
        if let Some(writers) = &mut self.writers {
            writers.word(access);
        }
        if let Some(run) = &mut self.cdl {
            run.get_mut().word(access);
        }
    }

    fn wants_mcd_cdc(&self) -> bool {
        self.cdc.is_some() || self.chains.is_some()
    }

    fn mcd_cdc(&mut self, event: &top_core::observe::mcd::CdcEvent) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().cdc(*event);
        }
        if let Some(pass) = &mut self.cdc {
            pass.push(*event);
        }
    }

    fn md_origin(&mut self, origin: top_core::observe::MdOrigin) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().origin(&origin);
        }
        if let Some(capture) = &mut self.capture {
            let _ = capture.origins.get_mut().observe(origin, None);
            if capture.config.cpus.contains(MD_SSP1601_TRACE) {
                capture.svp.observe(origin);
            }
        }
        if let Some(run) = &mut self.cdl {
            run.get_mut().origin(origin);
        }
    }

    fn md_bytes(&self, master: u8, address: u32, bytes: &[u8]) {
        if let Some(chains) = &self.chains {
            chains.borrow_mut().bytes(master, address, bytes);
        }
        if let (Some(capture), Some(slot)) = (&self.capture, slot_of(master)) {
            if capture.open[slot].is_some_and(|start| start.pc == address) {
                let mut lanes = capture.lanes.get();
                lanes[slot] = capture.origins.borrow_mut().opcode(master, address, bytes);
                capture.lanes.set(lanes);
            }
        }
        if let Some(run) = &self.cdl {
            run.borrow_mut().instruction(master, address, bytes);
        }
    }

    const BUS_PROBES: u8 = top_core::bus_probes::ALL | top_core::bus_probes::READ;
    type Reason = Vec<RuleMatch<StopDetail>>;

    fn event(&mut self, _: u8, _: &top_core::Event) {}

    fn apply(&mut self, storage: u16, effect: &top_core::Apply) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().applied(storage, effect);
        }
    }

    fn wants_pc_registers(&self, master: u8, _: u32) -> bool {
        self.capture.as_ref().is_some_and(|capture| {
            capture.config.capture_registers
                && slot_of(master).is_some_and(|slot| capture.config.cpus.contains(TRACE[slot]))
        })
    }

    fn md_registers(&mut self, sample: Option<RegisterSample>) {
        if let Some(capture) = &mut self.capture {
            capture.registers = sample.map(convert_registers);
        }
    }

    fn wants_svp_probes(&self) -> bool {
        self.probe_svp
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().probe(event);
        }
        if self.probe_svp {
            if let Some(matches) = self.svp_rules().probe(event, |detail| detail) {
                return matches;
            }
        }
        if let Some(capture) = &mut self.capture {
            capture.origins.get_mut().boundary(event);
        }
        if let Some(run) = &mut self.cdl {
            run.get_mut().probe(event);
        }
        if let Some(writers) = &mut self.writers {
            writers.boundary(event);
        }
        let matches = match *event {
            ProbeEvent::Insn { master, pc, at } => self.instruction(master, pc, at),
            ProbeEvent::InsnEnd { master, .. } | ProbeEvent::HandlerEntry { master, .. } => self
                .step
                .filter(|(_, unit)| {
                    matches!(unit, StepUnit::Instruction { master: source }
                        if slot_of(master).is_some_and(|slot| CPUS[slot].source == *source))
                })
                .map(|(rule_id, unit)| RuleMatch {
                    rule_id,
                    reason: StopDetail::Step(unit),
                })
                .into_iter()
                .collect(),
            ProbeEvent::After {
                master,
                addr,
                size,
                data,
                kind,
                ..
            } => self.access(master, addr, size, kind, data, None),
            ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                data,
                status,
                kind,
                ..
            } => self.access(master, addr, size, kind, data, Some(status)),
            _ => return Flow::Continue,
        };
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

pub(crate) struct CaptureMark {
    svp: usize,
    origins: crate::debug::md_evidence::Shadow,
    lanes: [Option<crate::debug::md_evidence::Opcode>; 3],
    done: usize,
    fetched: [Fetched; 3],
    open: [Option<Started>; 3],
    registers: Option<TraceRegisters>,
}

impl Rewind for McdObserver {
    type Mark = (
        Option<WordWriterMark>,
        Option<CaptureMark>,
        Option<cdl::Mark>,
        Option<cdc::Mark>,
        Option<md_chains::Mark>,
    );

    fn mark(&mut self) -> Self::Mark {
        (
            self.writers.as_ref().map(WordWriters::mark),
            self.capture.as_ref().map(|capture| CaptureMark {
                svp: capture.svp.mark(),
                origins: *capture.origins.borrow(),
                lanes: capture.lanes.get(),
                done: capture.done.len(),
                fetched: capture.fetched,
                open: capture.open,
                registers: capture.registers,
            }),
            self.cdl.as_mut().map(|run| run.get_mut().mark()),
            self.cdc.as_deref().map(cdc::Pass::mark),
            self.chains.as_mut().map(|pass| pass.get_mut().mark()),
        )
    }

    fn rewind(&mut self, (writers, capture, cdl, cdc, chains): &Self::Mark) {
        if let Some((pass, mark)) = self.chains.as_mut().zip(chains.as_ref()) {
            pass.get_mut().rewind(mark);
        }
        if let Some((pass, mark)) = self.cdc.as_mut().zip(cdc.as_ref()) {
            pass.rewind(mark);
        }
        if let Some((run, mark)) = self.cdl.as_mut().zip(cdl.as_ref()) {
            run.get_mut().rewind(mark);
        }
        if let Some((live, mark)) = self.writers.as_mut().zip(writers.as_ref()) {
            live.rewind(mark);
        }
        if let Some((live, mark)) = self.capture.as_mut().zip(capture.as_ref()) {
            live.svp.rewind(mark.svp);
            *live.origins.get_mut() = mark.origins;
            live.lanes.set(mark.lanes);
            live.done.truncate(mark.done);
            live.fetched = mark.fetched;
            live.open = mark.open;
            live.registers = mark.registers;
        }
    }
}

pub(crate) struct McdDebugger {
    mappings: svp::Mappings,
    mutations: MutationLog,
    exec: Inspect<McdObserver>,
    equality: Option<Slot<CdMachine>>,
    trace: Option<TraceBuffer>,
    pub(super) cdl: Option<cdl::Log>,
    pub(crate) cdc: cdc::Recorder,
    pub(crate) chains: md_chains::Recorder,
    cdl_epoch: u64,
    cdl_access: Option<Arc<()>>,
    trace_epoch: u64,
    trace_seq: u64,
    search: Option<Search>,
}

impl Default for McdDebugger {
    fn default() -> Self {
        let mut exec = Inspect::trace(
            McdObserver {
                probe_svp: false,
                rules: BTreeMap::new(),
                step: None,
                next: 0,
                writers: None,
                capture: None,
                cdl: None,
                cdc: None,
                chains: None,
            },
            TableKind::Fast,
        );
        exec.stopping = true;
        Self {
            exec,
            mappings: svp::Mappings::default(),
            mutations: MutationLog::default(),
            equality: None,
            trace: None,
            cdl: None,
            cdc: cdc::Recorder::default(),
            chains: md_chains::Recorder::default(),
            cdl_access: None,
            cdl_epoch: 0,
            trace_epoch: 0,
            trace_seq: 0,
            search: None,
        }
    }
}

impl McdDebugger {
    pub(crate) fn clear_search(&mut self) {
        self.search = None;
    }

    fn armed(&self) -> bool {
        !self.exec.obs.rules.is_empty() || self.exec.obs.step.is_some()
    }

    /// Whether the next field needs the observed run.
    pub(crate) fn active(&self) -> bool {
        self.armed()
            || self.trace.is_some()
            || self.cdl.is_some()
            || self.cdc.running()
            || self.chains.running()
    }

    /// A Play field ran, or is about to: observation has a gap here.
    pub(crate) fn unobserved(&mut self) {
        self.exec.obs.writers = None;
    }

    /// The machine jumped to another timeline. Rules and the trace setting stay.
    pub(crate) fn reset_timeline(&mut self, cut: Time) {
        self.clear_search();
        self.exec.obs.step = None;
        self.exec.obs.writers = None;
        self.exec.invalidate_history();
        self.clear_trace();
        self.reset_cdl(cut);
    }

    /// A console reset was accepted at `cut`. One that does not fire `now`
    /// restarts the chains when it does.
    pub(super) fn soft_reset(&mut self, cut: Time, now: bool) {
        self.clear_search();
        self.reset_cdl(cut);
        if now {
            self.chains.disturbed();
        }
    }

    fn reset_cdl(&mut self, cut: Time) {
        self.cdl_access = self.cdl.as_mut().map(|log| {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            log.clear(cut);
            Arc::new(())
        });
    }

    fn clear_trace(&mut self) {
        if let Some(trace) = &mut self.trace {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            trace.clear(self.trace_epoch);
            self.mappings = svp::Mappings::default();
            self.exec.obs.capture = Some(Capture::new(trace.config()));
        }
    }

    fn set_trace(&mut self, config: Option<TraceConfig>) {
        let old = self.trace.as_ref().map(TraceBuffer::config);
        if old == config {
            return;
        }
        if let Some(trace) = self.trace.take() {
            self.trace_seq = trace.next_seq();
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
        }
        self.trace =
            config.map(|config| TraceBuffer::new(config, self.trace_epoch, self.trace_seq));
        self.mappings = svp::Mappings::default();
        self.exec.obs.capture = config.map(Capture::new);
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if rule.source == MD_SSP1601.source {
            svp::validate(&rule)?;
        } else {
            validate(&rule)?;
        }
        let obs = &mut self.exec.obs;
        obs.next += 1;
        obs.rules.insert(obs.next, rule);
        Ok(obs.next)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        let obs = &mut self.exec.obs;
        if obs.step.is_some_and(|(step, _)| step == id) {
            obs.step = None;
        } else if obs.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        self.exec.invalidate_rule(id);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> RuleId {
        if let Some((old, _)) = self.exec.obs.step.take() {
            self.exec.invalidate_rule(old);
        }
        let obs = &mut self.exec.obs;
        obs.next += 1;
        obs.step = Some((obs.next, unit));
        obs.next
    }

    /// Move the retained run's instructions into the ring, in time order.
    fn commit_trace(&mut self, system: &System<MdCd>) {
        let (Some(trace), Some(capture)) = (&mut self.trace, &mut self.exec.obs.capture) else {
            return;
        };
        for slot in 0..CPUS.len() {
            capture.close(slot);
        }
        let mut entries: Vec<_> = capture
            .done
            .drain(..)
            .map(|entry| (system.debug_md_time(entry.start.at), entry))
            .collect();
        entries.sort_by_key(|(at, entry)| (at.edge, entry.slot));
        let mut merge = capture.svp.merge(
            &mut self.mappings,
            self.trace_epoch,
            system.debug_svp().map_or(0, |chip| chip.cart.len() as u64),
        );
        for (cut, entry) in entries {
            merge(trace, Some(cut.edge));
            let (bytes, len) = instruction_bytes(system, &entry);
            trace.record_md(
                entry.start.lane,
                TraceEntry {
                    context: None,
                    seq: 0,
                    cut,
                    source: CPUS[entry.slot].source,
                    pc: entry.start.pc,
                    bank: None,
                    bytes,
                    len,
                    registers: entry.start.registers,
                    snes: None,
                },
            );
        }
        merge(trace, None);
    }

    fn project(
        &mut self,
        system: &System<MdCd>,
        reason: &mut StopReason,
        hits: Vec<StopRequest<StopDetail>>,
    ) {
        system.replace_debug_resume(&mut self.exec.resume, &hits);
        for hit in hits {
            let top_core::SourceId::Master(master) = hit.source else {
                continue;
            };
            if self
                .exec
                .obs
                .step
                .is_some_and(|(step, _)| step == hit.rule_id)
            {
                let _ = self.clear_rule(hit.rule_id);
            }
            if master == top_core::SSP1601_MASTER {
                let view =
                    crate::debug::svp_view(system.cut(), system.debug_svp()).expect("SVP probe");
                reason.stops.push(svp::stop(&hit, &view));
                continue;
            }
            let Some(slot) = slot_of(master) else {
                continue;
            };
            let source = CPUS[slot].source;
            let detail = match hit.site {
                StopSite::HandlerEntry {
                    pc, accepted_at, ..
                } => StopDetail::HandlerEntry { pc, accepted_at },
                _ => hit.reason,
            };
            let location = match detail {
                StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => {
                    Some(location_at(system, slot, pc))
                }
                StopDetail::Step(_) => location(system, slot).ok(),
                _ => None,
            };
            reason.stops.push(DebugStop {
                source,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail,
                location,
                activity: hit.activity.map(cpu_activity),
            });
        }
    }
}

/// Captured bytes of one instruction. A byte the CPU has not fetched yet, or
/// that was fetched before the trace began, comes from memory at the cut.
fn instruction_bytes(system: &System<MdCd>, entry: &Traced) -> ([u8; MAX_TRACE_BYTES], u8) {
    let byte = |i: usize| {
        entry.bytes[i].or_else(|| {
            let offset = u32::try_from(i).ok()?;
            let address = (entry.start.pc + offset) & address_mask(entry.slot);
            system.debug_cpu_byte(MASTERS[entry.slot], address)
        })
    };
    let mut bytes = [0; MAX_TRACE_BYTES];
    let mut len = 0;
    let mut limit = if entry.slot == 1 { 4 } else { MAX_TRACE_BYTES };
    while len < limit {
        let Some(value) = byte(len) else { break };
        bytes[len] = value;
        len += 1;
        if entry.slot == 1 {
            if listing::decode(Cpu::Z80, entry.start.pc, &bytes[..len]).is_some() {
                break;
            }
        } else if len == 2 {
            let opcode = u16::from_be_bytes([bytes[0], bytes[1]]);
            limit = usize::from(listing::m68k_bytes(opcode)).min(MAX_TRACE_BYTES);
        }
    }
    (bytes, u8::try_from(len).expect("instruction length"))
}

pub(crate) fn validate(rule: &Rule) -> Result<(), DebugError> {
    let slot = slot(rule.source)?;
    let mask = address_mask(slot);
    match &rule.selector {
        RuleSelector::Instruction { pc } if *pc <= mask => Ok(()),
        RuleSelector::Instruction { .. } => Err(DebugError::InvalidTarget),
        RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value,
            status,
            action: RuleAction::Stop,
        } if *space == CPUS[slot].space => {
            if addresses.is_empty() || *addresses.end() > u64::from(mask) {
                return Err(DebugError::InvalidTarget);
            }
            if *kind == AccessKind::Execute {
                return if *lanes == 0 && value.is_none() && status.is_none() {
                    Ok(())
                } else {
                    Err(DebugError::InvalidTarget)
                };
            }
            // Only the main 68000 reports the outcome of a cycle.
            if status.is_some() && slot != 0 {
                return Err(DebugError::Unsupported);
            }
            let (all, widest) = if slot == 1 { (1, 0xff) } else { (3, 0xffff) };
            if *lanes == 0
                || lanes & !all != 0
                || value.is_some_and(|value| value > widest)
                || status.is_some_and(|status| status > 2)
            {
                return Err(DebugError::InvalidTarget);
            }
            Ok(())
        }
        _ => Err(DebugError::Unsupported),
    }
}

/// Run one field with the debugger, up to a stop or the field end.
pub(crate) fn play(
    system: &mut System<MdCd>,
    target: Time,
    staging: &mut MdCdStaging,
    recovery: &mut Slot<CdMachine>,
    video: &mut impl top_core::av::FrameSink,
    audio: &mut impl top_core::av::AudioSink,
) -> Result<(), StopReason> {
    let debug = staging.debug.as_deref_mut().expect("active debugger");
    let from = system.cut();
    debug
        .exec
        .obs
        .writers
        .get_or_insert_with(|| WordWriters::new(from));
    if debug.cdl.as_ref().is_some_and(|log| log.has_gap(from)) {
        debug.reset_cdl(from);
    }
    let equality = debug.equality.get_or_insert_with(|| system.slot());
    debug.exec.obs.probe_svp = debug.exec.obs.svp_rules().armed();
    if let Some(log) = &mut debug.cdl {
        log.seed(system);
    }
    debug.exec.obs.cdl = debug
        .cdl
        .as_mut()
        .and_then(|log| log.run.take())
        .map(RefCell::new);
    debug.exec.obs.cdc = debug.cdc.begin(from);
    debug.exec.obs.chains = debug.chains.begin(from, Vec::new).map(RefCell::new);
    let outcome = system.run_stoppable(
        &mut debug.exec,
        target,
        recovery,
        equality,
        &mut staging.output,
        video,
        audio,
    );
    if let Some(writers) = &mut debug.exec.obs.writers {
        writers.retain();
    }
    if let Some((log, run)) = debug.cdl.as_mut().zip(debug.exec.obs.cdl.take()) {
        log.retain(system, run.into_inner());
    }
    let disc = system.cd_disc_index();
    debug
        .cdc
        .retain(system.cut(), disc, debug.exec.obs.cdc.take());
    let chains = debug.exec.obs.chains.take().map(RefCell::into_inner);
    debug
        .chains
        .retain(system.cut(), system.next_md_tick(), disc, chains);
    debug.commit_trace(system);
    let cut = system.cut();
    let mut reason = match outcome {
        RunOutcome::Stopped { stops, .. } => {
            let mut reason = stopped(cut, target);
            debug.project(system, &mut reason, stops);
            Some(reason)
        }
        RunOutcome::DeviceStopped { errors, stops, .. } => {
            let mut reason = crate::md::device_stop(cut, target, errors);
            debug.project(system, &mut reason, stops);
            Some(reason)
        }
        outcome => cd_outcome(outcome, cut, target, 3).err(),
    };
    if cut == target
        && let Some((id, StepUnit::Field)) = debug.exec.obs.step
    {
        let _ = debug.clear_rule(id);
        reason
            .get_or_insert_with(|| stopped(cut, target))
            .stops
            .push(field_stop(id, cut));
    }
    if let Some(reason) = &mut reason {
        reason.step_pending = debug.exec.obs.step.is_some();
    }
    reason.map_or(Ok(()), Err)
}

fn location_at(system: &System<MdCd>, slot: usize, pc: u32) -> Location {
    decode_location(decoder(slot), pc, |address| {
        system.debug_cpu_byte(MASTERS[slot], address)
    })
}

fn location(system: &System<MdCd>, slot: usize) -> Result<Location, DebugError> {
    let pc = if slot == 1 {
        system.debug_z80().1
    } else {
        system.debug_68k(slot == 2).1
    };
    Ok(location_at(
        system,
        slot,
        pc.ok_or(DebugError::Unavailable)?,
    ))
}

/// Capture the physical before-image before touching a page or a CPU.
pub(crate) fn prg_edit(
    ram: &[u8],
    address: u64,
    bytes: &[u8],
) -> Result<(usize, MutationChange), DebugError> {
    let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
    let before = ram
        .get(start..)
        .and_then(|tail| tail.get(..bytes.len()))
        .filter(|_| bytes.len() <= MAX_SINGLE_TXN_BYTES)
        .ok_or(DebugError::InvalidTarget)?;
    Ok((
        start,
        MutationChange::Memory {
            space: PRG_RAM_SPACE,
            address,
            before: before.to_vec(),
            after: bytes.to_vec(),
        },
    ))
}

pub(crate) fn record_prg(
    log: &mut MutationLog,
    cut: Time,
    epoch: u64,
    origin: MutationOrigin,
    change: MutationChange,
) {
    log.append(
        TranscriptEntry {
            seq: 0,
            cut,
            epoch,
            origin,
            changes: alloc::vec![change],
        },
        EntryKind::Normal,
    );
    // Neither CD probe offers undo or redo.
    log.mark_historical();
}

pub(crate) fn write_lanes(lanes: u8, value: u64) -> Result<Vec<u8>, DebugError> {
    if lanes == 0 || lanes > 3 || value > 0xffff {
        return Err(DebugError::InvalidTarget);
    }
    // Bit 1 selects the high byte, bit 0 the low byte, high byte first.
    let [.., high, low] = value.to_be_bytes();
    let bytes: Vec<u8> = [(2, high), (1, low)]
        .into_iter()
        .filter(|(lane, _)| lanes & lane != 0)
        .map(|(_, byte)| byte)
        .collect();
    Ok(bytes)
}

pub(crate) fn write_error(error: DebugWriteMemoryError) -> DebugError {
    match error {
        DebugWriteMemoryError::Provisional | DebugWriteMemoryError::Unavailable => {
            DebugError::Unavailable
        }
        DebugWriteMemoryError::Refused => {
            DebugError::RefusedBecause("Only RAM that this processor can reach now accepts writes.")
        }
        DebugWriteMemoryError::InvalidTarget => DebugError::InvalidTarget,
    }
}

impl NativeSession<MdCd> {
    /// Whether the session offers a debugger. The `LaserActive`'s laser output
    /// has no staging for a stop inside a field, so Mega LD has none.
    pub(crate) fn debugger_admitted(&self) -> bool {
        !self.integrity_gate.forced && self.staging.ld.is_none()
    }

    fn admit_debugger(&self) -> Result<(), DebugError> {
        if self.staging.ld.is_some() {
            return Err(DebugError::Unsupported);
        }
        if self.integrity_gate.forced {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn debugger(&mut self) -> Result<&mut McdDebugger, DebugError> {
        self.admit_debugger()?;
        Ok(self.staging.debug.get_or_insert_with(Box::default))
    }

    /// Core master of a memory view, or `None` for physical Word RAM.
    fn view(space: AddressSpace) -> Result<Option<u8>, DebugError> {
        if space == WORD_RAM_SPACE {
            return Ok(None);
        }
        CPUS.iter()
            .position(|cpu| cpu.space == space)
            .map(|slot| Some(MASTERS[slot]))
            .ok_or(DebugError::Unsupported)
    }

    fn store(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        self.admit_debugger()?;
        let change = if space == PRG_RAM_SPACE {
            let (start, change) = prg_edit(self.system.cd_prg_ram(), address, bytes)?;
            if !self
                .system
                .debug_write_prg_ram(start, bytes)
                .map_err(write_error)?
            {
                return Ok(());
            }
            Some(change)
        } else {
            let view = Self::view(space)?;
            let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            if !self
                .system
                .debug_write_ram(view, address, bytes)
                .map_err(write_error)?
            {
                return Ok(());
            }
            None
        };
        let cut = self.cut();
        if let Some(change) = change {
            let epoch = self.system.debug_epoch();
            let debug = self.staging.debug.get_or_insert_with(Box::default);
            let stopped = debug.cdl_access.take();
            debug.reset_timeline(cut);
            if debug.cdl.is_none() {
                debug.cdl_access = stopped;
            }
            record_prg(&mut debug.mutations, cut, epoch, origin, change);
            self.clear_rewind();
        } else if let Some(debug) = self.staging.debug.as_mut().filter(|d| d.cdl.is_some()) {
            debug.reset_cdl(cut);
        }
        if let Some(debug) = &mut self.staging.debug {
            debug.chains.disturbed();
        }
        self.integrity_gate.record_outside_write();
        // The recorded inputs no longer lead to this state.
        self.staging.swap_movie = None;
        self.port_movie = None;
        Ok(())
    }

    fn check_write_time(&self, at: Time) -> Result<(), DebugError> {
        match self.system.compare_cd_cuts(at, self.cut()) {
            Some(core::cmp::Ordering::Equal) => Ok(()),
            Some(core::cmp::Ordering::Less) => Err(DebugError::Refused),
            _ => Err(DebugError::InvalidTarget),
        }
    }
}

fn storage(system: &System<MdCd>, space: AddressSpace) -> Result<Cow<'_, [u8]>, DebugError> {
    match space {
        WORD_RAM_SPACE => (0..WORD_RAM_LEN as usize)
            .map(|offset| system.debug_word_byte(offset))
            .collect::<Option<Vec<_>>>()
            .map(Cow::Owned)
            .ok_or(DebugError::Unavailable),
        WORK_RAM_SPACE => Ok(Cow::Borrowed(system.work_ram())),
        Z80_RAM_SPACE => Ok(Cow::Borrowed(system.sound_ram())),
        PRG_RAM_SPACE => Ok(Cow::Borrowed(system.cd_prg_ram())),
        CD_BRAM_SPACE => Ok(Cow::Borrowed(system.export_cd_bram())),
        SRAM_SPACE => {
            let bytes = system.export_save();
            if bytes.is_empty() {
                Err(DebugError::Unavailable)
            } else {
                Ok(Cow::Borrowed(bytes))
            }
        }
        _ => Err(DebugError::InvalidTarget),
    }
}

fn slice_storage(system: &System<MdCd>, space: AddressSpace) -> Result<Option<&[u8]>, DebugError> {
    match space {
        ROM_SPACE => Ok(system.debug_cart_rom()),
        BIOS_SPACE => Ok(Some(system.debug_cd_bios())),
        PCM_SPACE => Ok(Some(system.debug_pcm_ram())),
        WORK_RAM_SPACE => Ok(Some(system.work_ram())),
        Z80_RAM_SPACE => Ok(Some(system.sound_ram())),
        PRG_RAM_SPACE => Ok(Some(system.cd_prg_ram())),
        CD_BRAM_SPACE => Ok(Some(system.export_cd_bram())),
        SRAM_SPACE => {
            let bytes = system.export_save();
            if bytes.is_empty() {
                Err(DebugError::Unavailable)
            } else {
                Ok(Some(bytes))
            }
        }
        _ => Ok(None),
    }
}

pub(crate) fn watch_range(master: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
    let slot = slot(master).ok()?;
    Some((
        0..=u64::from(address_mask(slot)),
        if slot == 1 { 1 } else { 3 },
    ))
}

pub(crate) fn disassemble(master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
    listing::decode(decoder(slot(master).ok()?), pc, bytes).map(|row| row.instruction)
}

/// Listing for a 68000 or Z80 on an expansion board, using its live mapping.
pub(crate) fn cpu_listing(
    cpu: Cpu,
    mut pc: u32,
    rows: usize,
    peek: impl Fn(u32) -> Option<u8>,
) -> Vec<ListingLine> {
    let mut lines = Vec::new();
    for _ in 0..rows {
        let location = decode_location(cpu, pc, &peek);
        let Some(row) = listing::decode(cpu, location.pc, &location.bytes) else {
            break;
        };
        let length = u32::try_from(row.bytes.len()).expect("instruction length");
        let text = row.instruction;
        pc = (location.pc + length) & cpu.mask();
        lines.push(ListingLine {
            pc: location.pc,
            bytes: location.bytes,
            text,
            label: None,
            target: None,
        });
    }
    lines
}

impl NativeSession<MdCd> {
    fn configure_cd_cdl(
        &mut self,
        config: Option<CdlConfig>,
        edges: bool,
    ) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if config.is_some_and(|cfg| !cfg.cpus.is_valid_for(self.trace_cpus())) {
            return Err(DebugError::InvalidTarget);
        }
        if !edges
            && self.cdl_config() == config
            && !self.cd_log().is_ok_and(|log| log.stopped().edges.is_some())
        {
            return Ok(());
        }
        let next = config
            .map(|cfg| cdl::Log::new(&self.system, cfg, edges))
            .transpose()?;
        let debug = self.debugger()?;
        if debug.cdl.is_some() {
            debug.cdl_epoch = debug.cdl_epoch.wrapping_add(1);
        }
        if next.is_some() {
            debug.cdl_access = Some(Arc::new(()));
        }
        debug.cdl = next;
        Ok(())
    }
}

impl MdProbeExt for NativeSession<MdCd> {
    fn md_set_transfer_chains(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        let cut = self.cut();
        let chains = &mut self.debugger()?.chains;
        if enabled {
            chains.start(cut, true);
        } else {
            chains.stop();
        }
        Ok(())
    }

    fn md_transfer_chains(
        &self,
        query: &top_host_api::MdChainQuery,
    ) -> Result<top_host_api::MdTransferChains, DebugError> {
        self.admit_debugger()?;
        let debug = self.staging.debug.as_ref().ok_or(DebugError::Unavailable)?;
        debug.chains.view(self.cut(), query)
    }

    fn md_set_cdc_provenance(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if enabled {
            let cut = self.cut();
            self.debugger()?.cdc.start(cut);
            return Ok(());
        }
        let overlays = self.cd_pins().ok().map(|pins| &pins.overlays);
        let debug = self.staging.debug.as_ref();
        let joins = debug.and_then(|debug| debug.cdc.joins(overlays));
        self.debugger()?.cdc.stop(joins);
        Ok(())
    }

    fn md_cdc_provenance(&self) -> Result<top_host_api::MdCdcProvenance, DebugError> {
        self.admit_debugger()?;
        let debug = self.staging.debug.as_ref().ok_or(DebugError::Unavailable)?;
        let overlays = self.cd_pins().ok().map(|pins| &pins.overlays);
        debug.cdc.view(self.cut(), overlays)
    }

    fn md_disc_files(&self, disc: u32) -> Result<Arc<top_host_api::MdDiscFiles>, DebugError> {
        self.admit_debugger()?;
        let discs = || self.system.cd_mounts().discs;
        self.staging.disc_files.of(disc, discs)
    }

    fn md_label_key(
        &self,
        id: top_host_api::evidence::StoreId,
    ) -> Option<top_host_api::evidence::StoreId> {
        top_probe::mlb::md::mega_cd_key(id)
    }

    fn md_store_len(&self, id: top_host_api::evidence::StoreId) -> Option<u64> {
        self.admit_debugger().ok()?;
        if let Some(bytes) = cdl::CdBoard::bytes(&self.system, id) {
            return Some(bytes.len() as u64);
        }
        crate::debug::vdp_store_len(id)
            .or_else(|| crate::debug::svp_store_len(&self.md_svp().ok()?, id))
    }

    fn md_save_window(&self) -> Option<top_host_api::MdSaveWindow> {
        self.admit_debugger().ok()?;
        match self.system.cartridge_board().save {
            top_core::cartridge::Save::Parallel(save) => Some(crate::debug::save_window(save)),
            _ => None,
        }
    }

    fn md_overlays(&self) -> Result<top_host_api::MdOverlays, DebugError> {
        Ok(self.cd_pins()?.overlays.clone())
    }

    fn md_start_edges(&mut self, config: CdlConfig) -> Result<(), DebugError> {
        self.configure_cd_cdl(Some(config), true)
    }

    fn md_edge_cut(&self) -> Result<top_host_api::MdEdgeCut<'_>, DebugError> {
        self.admit_debugger()?;
        let debug = self.staging.debug.as_ref().ok_or(DebugError::Unsupported)?;
        let edges = debug
            .cdl
            .as_ref()
            .and_then(|log| log.stopped().edges.as_ref())
            .ok_or(DebugError::Unsupported)?;
        edges.freeze(
            top_host_api::evidence::PhysicalEvidence::freeze(self)?,
            debug.cdl_epoch,
            &self.cd_pins()?.edge_current,
        )
    }

    fn md_symbol_scope(
        &self,
        source: SourceId,
        pc: u32,
    ) -> Result<top_host_api::evidence::LocationScope, DebugError> {
        self.admit_debugger()?;
        crate::debug::md_symbols::scope(
            self,
            top_probe::md::Board {
                cd: true,
                mars: false,
            },
            source,
            pc,
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_segments(&self, source: SourceId) -> Result<top_host_api::MdSegments, DebugError> {
        self.admit_debugger()?;
        crate::debug::md_segments::map(
            self,
            top_probe::md::Board {
                cd: true,
                mars: false,
            },
            source,
            Some(self.system.cartridge_board().mapper),
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_trace_byte(&self, seq: u64) -> Option<top_host_api::MdTraceByte> {
        self.admit_debugger().ok()?;
        self.staging.debug.as_ref()?.trace.as_ref()?.md_byte(
            seq,
            top_probe::md::Board {
                cd: true,
                mars: false,
            },
        )
    }

    fn md_word_writers(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<[Option<top_host_api::MdWordWriter>; 2], DebugError> {
        self.admit_debugger()?;
        let offset = writers::offset(space, offset)?;
        Ok(self
            .staging
            .debug
            .as_ref()
            .and_then(|debug| debug.exec.obs.writers.as_ref())
            .map_or([None; 2], |writers| writers.pixels(offset)))
    }

    fn md_svp(&self) -> Result<top_host_api::MdSvp<'_>, DebugError> {
        self.admit_debugger()?;
        crate::debug::svp_view(self.cut(), self.system.debug_svp())
    }

    fn md_cartridge_cdl(
        &self,
        store: top_host_api::evidence::StoreId,
        producer: Option<top_host_api::evidence::ProducerId>,
        offset: u64,
        out: &mut [CdlFlags],
    ) -> Result<(), DebugError> {
        self.cd_log()?.sparse.read(store, producer, offset, out)
    }

    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError> {
        self.admit_debugger()?;
        Ok((self.cut(), self.system.sound_ram()))
    }

    fn md_raster_line(&self) -> Option<u16> {
        None
    }

    fn md_read_watch_note(&self, _: SourceId) -> Option<&'static str> {
        None
    }
}

impl Probe for NativeSession<MdCd> {
    fn md_ext(&self) -> Option<&dyn MdProbeExt> {
        self.admit_debugger().ok()?;
        Some(self)
    }

    fn md_ext_mut(&mut self) -> Option<&mut dyn MdProbeExt> {
        self.admit_debugger().ok()?;
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        if self.debugger_admitted() && self.system.debug_svp().is_some() {
            &[CPUS[0], CPUS[1], CPUS[2], MD_SSP1601]
        } else {
            &CPUS
        }
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[
            (M68K, "Main 68000"),
            (Z80, "Z80"),
            (super::SUB_68K, "Sub 68000"),
            (SourceId(9), "CDC DMA"),
            (SourceId(10), "Stamp ASIC"),
        ]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        let start = usize::from(self.system.debug_cart_rom().is_none());
        let end = SPACES.len() - usize::from(self.system.export_save().is_empty());
        &SPACES[start..end]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            ROM_SPACE => self.system.debug_cart_rom().map(|rom| rom.len() as u64),
            BIOS_SPACE => Some(self.system.debug_cd_bios().len() as u64),
            PCM_SPACE => Some(self.system.debug_pcm_ram().len() as u64),
            WORD_RAM_SPACE => Some(u64::from(WORD_RAM_LEN)),
            WORK_RAM_SPACE => Some(self.system.work_ram().len() as u64),
            Z80_RAM_SPACE => Some(self.system.sound_ram().len() as u64),
            PRG_RAM_SPACE => Some(self.system.cd_prg_ram().len() as u64),
            CD_BRAM_SPACE => Some(self.system.export_cd_bram().len() as u64),
            SRAM_SPACE => {
                let len = self.system.export_save().len();
                (len != 0).then_some(len as u64)
            }
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        alloc::vec![WORD_RAM_SPACE, PRG_RAM_SPACE]
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        SPACES[3..]
            .iter()
            .map(|&(id, _)| id)
            .filter(|&id| self.memory_len(id).is_some_and(|len| len != 0))
            .collect()
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debugger()?;
        let bytes = storage(&self.system, request.space)?;
        let search = Search::start(request, self.cut(), &bytes)?;
        let summary = search.summary();
        self.debugger()?.search = Some(search);
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debugger()?;
        let cut = self.cut();
        let search = self
            .staging
            .debug
            .as_mut()
            .and_then(|debug| debug.search.as_mut())
            .ok_or(DebugError::Unavailable)?;
        let bytes = storage(&self.system, search.space())?;
        search.refine(refinement, cut, &bytes)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debugger()?;
        self.staging
            .debug
            .as_ref()
            .and_then(|debug| debug.search.as_ref())
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if let Some(debug) = &mut self.staging.debug {
            debug.clear_search();
        }
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        _: &MemorySearchRevision,
        _: u64,
    ) -> Result<u64, DebugError> {
        self.admit_debugger()?;
        Err(DebugError::Unsupported)
    }

    fn armed(&self) -> bool {
        self.staging
            .debug
            .as_ref()
            .is_some_and(|debug| debug.armed())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging.debug.as_ref().map_or_else(Vec::new, |debug| {
            let rules = &debug.exec.obs.rules;
            rules.iter().map(|(&id, rule)| (id, rule.clone())).collect()
        })
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if rule.source == MD_SSP1601.source {
            self.md_svp()?;
        }
        self.debugger()?.set_rule(rule)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        if rule.source == MD_SSP1601.source {
            self.md_svp()?;
        }
        let debug = self.debugger()?;
        if !debug.exec.obs.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let next = debug.set_rule(rule)?;
        debug.clear_rule(id)?;
        Ok(next)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debugger()?.clear_rule(id)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        match unit {
            svp::STEP => {
                self.md_svp()?;
            }
            StepUnit::Instruction { master } => {
                slot(master)?;
            }
            StepUnit::Field => {}
            _ => return Err(DebugError::Unsupported),
        }
        Ok(self.debugger()?.step(unit))
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debugger()?;
        Ok(self.cut())
    }

    fn ram_write_watch(&self, master: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        watch_range(master)
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debugger()?;
        if source == MD_SSP1601.source {
            return Ok(svp::registers(&self.md_svp()?));
        }
        let slot = slot(source)?;
        if slot == 1 {
            return Ok(z80_registers(self.system.debug_z80().0));
        }
        let (registers, location, pc) = self.system.debug_68k(slot == 2);
        Ok(m68k_registers(registers, location.map(|_| pc)))
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if let Some(bytes) = slice_storage(&self.system, space)? {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = start
                .checked_add(out.len())
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::InvalidTarget)?);
            return Ok(());
        }
        let view = Self::view(space)?;
        let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let bytes = (0..out.len())
            .map(|i| {
                let address = start.checked_add(u32::try_from(i).ok()?)?;
                match view {
                    Some(master) => self.system.debug_cpu_byte(master, address),
                    None => self.system.debug_word_byte(address as usize),
                }
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        self.admit_debugger()?;
        if source == MD_SSP1601.source {
            return svp::location(&self.md_svp()?);
        }
        location(&self.system, slot(source)?)
    }

    fn listing(
        &self,
        source: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debugger()?;
        if source == MD_SSP1601.source {
            return svp::listing(&self.md_svp()?, pc, rows);
        }
        let slot = slot(source)?;
        Ok(cpu_listing(decoder(slot), pc, rows, |at| {
            self.system.debug_cpu_byte(MASTERS[slot], at)
        }))
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        disassemble(master, pc, bytes)
    }

    fn last_writer(&self, space: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_debugger()?;
        let offset = writers::offset(space, offset)?;
        let cut = self.cut();
        let writers = self
            .staging
            .debug
            .as_ref()
            .and_then(|debug| debug.exec.obs.writers.as_ref());
        Ok(writers.map_or(
            LastWriter::UnknownBeforeCoverage {
                from: cut,
                through: cut,
            },
            |writers| writers.latest(offset, cut, &self.system),
        ))
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.check_write_time(at)?;
        let bytes = write_lanes(lanes, value)?;
        self.store(space, address, &bytes, MutationOrigin::GdbWrite)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.check_write_time(at)?;
        self.store(space, address, bytes, MutationOrigin::GdbWrite)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.store(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit_debugger().ok()?;
        Some(
            self.staging
                .debug
                .as_ref()
                .map_or_else(TranscriptView::default, |debug| {
                    debug.mutations.view(self.cut(), self.system.debug_epoch())
                }),
        )
    }

    fn physical_evidence(&self) -> Option<&dyn top_host_api::evidence::PhysicalEvidence> {
        self.staging.ld.is_none().then_some(self)
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.cd_log().ok().map(cdl::Log::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.configure_cd_cdl(config, false)
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cd_log()?.read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit_debugger()?;
        let Some(debug) = &self.staging.debug else {
            return Ok(CdlSummary::default());
        };
        match &debug.cdl {
            Some(log) => log.summary(debug.cdl_epoch),
            None => Ok(CdlSummary {
                epoch: debug.cdl_epoch,
                ..CdlSummary::default()
            }),
        }
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let cut = self.cut();
        let debug = self.debugger()?;
        if debug.cdl.is_none() {
            return Err(DebugError::Unavailable);
        }
        debug.reset_cdl(cut);
        Ok(())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        if self.debugger_admitted() {
            svp::supported(
                TraceCpuMask::BOTH.union(SUB_TRACE),
                self.system.debug_svp().is_some(),
            )
        } else {
            TraceCpuMask::NONE
        }
    }

    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        let supported = self.trace_cpus();
        TRACE
            .into_iter()
            .zip(CPUS)
            .chain([(MD_SSP1601_TRACE, MD_SSP1601)])
            .filter(|&(mask, _)| supported.contains(mask))
            .map(|(mask, cpu)| (mask, cpu.name))
            .collect()
    }

    fn disassemble_trace(&self, entry: &TraceEntry) -> Option<String> {
        svp::decode(entry)
            .or_else(|| self.disassemble(entry.source, entry.pc, entry.instruction_bytes()))
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        let debug = self.staging.debug.as_ref()?;
        debug.trace.as_ref().map(TraceBuffer::config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        let supported = self.trace_cpus();
        let debug = self.debugger()?;
        if config.is_some_and(|config| !config.is_valid_for(supported)) {
            return Err(DebugError::InvalidTarget);
        }
        debug.set_trace(config);
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_debugger()?;
        let Some(debug) = &self.staging.debug else {
            return Ok(TraceLogView::default());
        };
        if let Some(ring) = debug.trace.as_ref().filter(|ring| !ring.entries.is_empty()) {
            if let Ok(pins) = self.cd_pins() {
                let view = top_host_api::evidence::PhysicalEvidence::read(self)?;
                ring.bind_md(pins, view, |t| self.system.debug_md_time(t));
            }
        }
        Ok(debug.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: debug.trace_epoch,
                ..TraceLogView::default()
            },
            TraceBuffer::view,
        ))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let debug = self.debugger()?;
        if debug.trace.is_none() {
            return Err(DebugError::Unavailable);
        }
        debug.clear_trace();
        Ok(())
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }
}

#[cfg(test)]
pub(crate) mod tests;
