// SPDX-License-Identifier: MPL-2.0
//! CPU inspection and debugging for 32X sessions.
//!
//! One observer carries the rules, the step and the instruction trace of both
//! the cartridge 32X and the 32X CD, including physical CDL. Cartridge
//! sessions also support transfer provenance. A field with no active features runs Play.
//!
//! Watchpoints see every data access of the processor, whether its cache answers
//! or not. DMA does not trigger CPU watchpoints. The 32X CD runs the serial driver, which also
//! shows the bus: there a cached read that misses fills a 16-byte line, and the
//! watch reports each read of the fill ([`READ_WATCH_NOTE`]).
//!
//! The instruction trace takes any set of the board's processors: the main
//! 68000, the Z80 and both SH-2s, plus the sub 68000 on 32X CD. Rows are in the
//! order the instructions started on the joint timeline. At one instant they
//! follow the core's master numbers (main, Z80, master SH-2, slave SH-2, sub),
//! which says nothing about cause. A row carries the MD tick at or after its
//! start, because a sub 68000 edge can fall between two of them. The bytes of
//! the 68000s and the Z80 are those the instruction consumed. One still in
//! flight at a commit takes the rest from storage. No row holds registers.
mod cdl;
pub(crate) use cdl::sh_producer;
mod dma;
use crate::{
    NativeSession,
    debug::{
        M68K, Z80, decode_location, m68k_registers, md_chains,
        memory_search::Search,
        trace::{TraceBuffer, append_bytes, top_up_bytes},
        z80_registers,
    },
    mdcd::debug as cd,
};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    format,
    string::String,
    sync::Arc,
    vec::Vec,
};
use core::{cell::RefCell, cmp::Ordering};
use top_core::{
    CycleKind, DebugWriteMemoryError, Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch,
    S32xCd, Size, Slot, System, TableKind,
    observe::{Sh2TraceEvent, Sh2TraceKind},
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, DebugError, DebugStop,
    LastWriter, ListingLine, Location, MAX_TRACE_BYTES, MdProbeExt, MdSh2Trace, MemorySearchPage,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, Probe,
    Register, Rule, RuleAction, RuleId, RuleSelector, SourceId, StepUnit, StopDetail, StopReason,
    Time, TraceConfig, TraceCpuMask, TraceEntry, TraceLogView,
};
use top_probe::listing::{
    Cpu,
    sh2::{self, Context, Target},
};

pub const SH_MASTER: SourceId = SourceId(3);
pub const SH_SLAVE: SourceId = SourceId(4);
pub const SH_MASTER_SPACE: AddressSpace = AddressSpace(3);
pub const SH_SLAVE_SPACE: AddressSpace = AddressSpace(4);
const WORK_RAM_SPACE: AddressSpace = AddressSpace(7);
const SDRAM_SPACE: AddressSpace = AddressSpace(9);
const SRAM_SPACE: AddressSpace = AddressSpace(12);
const FRAMEBUFFER_0: AddressSpace = AddressSpace(13);
const FRAMEBUFFER_1: AddressSpace = AddressSpace(14);
const PALETTE_SPACE: AddressSpace = AddressSpace(15);
/// SRAM stays last: a cartridge without it lists every other row.
const SPACES: [(AddressSpace, &str); 6] = [
    (SDRAM_SPACE, "SH-2 SDRAM"),
    (WORK_RAM_SPACE, "68000 work RAM"),
    (FRAMEBUFFER_0, "32X framebuffer 0"),
    (FRAMEBUFFER_1, "32X framebuffer 1"),
    (PALETTE_SPACE, "32X palette"),
    (SRAM_SPACE, "SRAM"),
];

pub(crate) const READ_WATCH_NOTE: &str =
    "A read that misses the cache loads 16 bytes, so the watch can stop on a neighbour.";
/// Every byte lane of the 32-bit bus.
const LANES: u8 = 0xf;
const SH_TRACE: [TraceCpuMask; 2] = [
    TraceCpuMask::from_bits(1 << 4),
    TraceCpuMask::from_bits(1 << 5),
];
/// Bit 4 belongs to the master SH-2 here, unlike on Mega CD.
const SUB_TRACE: TraceCpuMask = TraceCpuMask::from_bits(1 << 6);

const fn trace_mask(source: SourceId) -> TraceCpuMask {
    match source {
        M68K => TraceCpuMask::M68K,
        Z80 => TraceCpuMask::Z80,
        SH_MASTER => SH_TRACE[0],
        SH_SLAVE => SH_TRACE[1],
        crate::SUB_68K => SUB_TRACE,
        _ => TraceCpuMask::NONE,
    }
}

/// Every processor of a board's CPU list.
pub(crate) fn trace_cpus(cpus: &[DebugCpu]) -> TraceCpuMask {
    cpus.iter().fold(TraceCpuMask::NONE, |mask, cpu| {
        mask.union(trace_mask(cpu.source))
    })
}

/// Bus access of an SH-2, with one lane bit per byte: bit 3 for the byte at a
/// multiple of four, bit 0 for the last byte of that long.
struct Access {
    source: SourceId,
    address: u32,
    size: u32,
    write: bool,
    data: u32,
}

impl Access {
    fn new(source: SourceId, address: u32, size: Size, kind: CycleKind, data: u32) -> Option<Self> {
        let write = match kind {
            CycleKind::Read | CycleKind::RmwRead | CycleKind::IoRead => false,
            CycleKind::Write | CycleKind::RmwWrite | CycleKind::IoWrite => true,
            _ => return None,
        };
        chip(source).ok()?;
        Some(Self {
            source,
            address,
            size: size as u32,
            write,
            data,
        })
    }

    fn lane(address: u32) -> u8 {
        8 >> (address & 3)
    }

    fn lanes(&self) -> u8 {
        (0..self.size).fold(0, |lanes, i| {
            lanes | Self::lane(self.address.wrapping_add(i))
        })
    }

    fn matches(&self, rule: &Rule) -> bool {
        let RuleSelector::Access {
            addresses,
            kind,
            lanes,
            value,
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
        wanted
            && rule.source == self.source
            && value.is_none_or(|value| value == u64::from(self.data))
            && (0..self.size).any(|i| {
                let address = self.address.wrapping_add(i);
                Self::lane(address) & lanes != 0 && addresses.contains(&u64::from(address))
            })
    }

    fn detail(&self) -> StopDetail {
        StopDetail::Access {
            space: AccessSpace::Architectural(AddressSpace(self.source.0)),
            address: u64::from(self.address),
            kind: if self.write {
                AccessKind::Write
            } else {
                AccessKind::Read
            },
            lanes: self.lanes(),
            phase: AccessPhase::Post,
            value: Some(u64::from(self.data)),
            status: None,
        }
    }
}

// One raster line per call, with room for both CPUs and their operands.
// Reserve half the event budget for discovery, replay and private peer lead.
const EVENT_LIMIT: usize = top_host_api::evidence::MAX_RECORDS / 2;
const _: () =
    assert!(2 * EVENT_LIMIT * size_of::<Sh2TraceEvent>() <= top_host_api::evidence::MAX_BYTES);

// Even on exhaustion, keep peer lead private. Publish the aggregate only
// after the last lost edge. The legacy instruction ring counts evictions
// of recorded rows separately from losses at this capture boundary.
#[derive(Clone, Copy, Default)]
pub(crate) struct TraceLoss {
    last: u64,
    count: u64,
}

/// The joint timeline and storage of the machine a trace is committed from.
pub(crate) trait Timeline {
    /// Exclusive end of the retained run.
    fn cut(&self) -> Time;
    /// Exact order of two instants, each in its own CPU's time domain.
    fn order(&self, a: Time, b: Time) -> Ordering;
    /// First MD tick at or after an instant.
    fn md_time(&self, at: Time) -> Time;
    /// Read storage without side effects.
    fn peek(&self, master: u8, address: u32) -> Option<u8>;
}

impl<const PEER: bool> Timeline for System<top_core::S32xProfile<false, true, PEER>> {
    fn cut(&self) -> Time {
        self.cut()
    }
    fn order(&self, a: Time, b: Time) -> Ordering {
        a.edge.cmp(&b.edge)
    }
    fn md_time(&self, at: Time) -> Time {
        at
    }
    fn peek(&self, master: u8, address: u32) -> Option<u8> {
        self.debug_cpu_byte(master, address)
    }
}

impl Timeline for System<S32xCd> {
    fn cut(&self) -> Time {
        self.cut()
    }
    fn order(&self, a: Time, b: Time) -> Ordering {
        self.debug_cmp(a, b)
    }
    fn md_time(&self, at: Time) -> Time {
        self.debug_md_time(at)
    }
    fn peek(&self, master: u8, address: u32) -> Option<u8> {
        self.debug_cpu_byte(master, address)
    }
}

/// An instruction of the main 68000, the Z80 or the sub 68000.
#[derive(Clone, Copy)]
struct Started {
    lane: Option<crate::debug::md_evidence::Opcode>,
    master: u8,
    /// In the CPU's own domain, so that a sub 68000 edge keeps its fraction.
    at: Time,
    pc: u32,
    bytes: [u8; MAX_TRACE_BYTES],
    len: u8,
    expected: Option<u8>,
}

impl Started {
    /// Both 68000s share the byte rules of the main one.
    const fn decoder(master: u8) -> u8 {
        if master == 1 { 1 } else { 0 }
    }

    fn append(&mut self, address: u32, bytes: &[u8]) {
        append_bytes(
            Self::decoder(self.master),
            address_mask(self.master),
            if self.master == 1 { 4 } else { 10 },
            self.pc,
            &mut self.bytes,
            &mut self.len,
            &mut self.expected,
            address,
            bytes,
        );
    }

    fn top_up(&mut self, system: &impl Timeline) {
        top_up_bytes(
            |address| system.peek(self.master, address),
            Self::decoder(self.master),
            self.pc,
            &mut self.bytes,
            &mut self.len,
            self.expected,
        );
    }
}

const fn address_mask(master: u8) -> u32 {
    if master == 1 { 0xffff } else { 0x00ff_ffff }
}

/// Instructions of the MD and CD processors since the last commit. The field
/// driver commits every three raster lines, which bounds the list.
#[derive(Default)]
struct Instructions {
    origins: crate::debug::md_evidence::Shadow,
    video: cdl::VideoLanes,
    open: [Option<Started>; 3],
    done: Vec<Started>,
}

impl Instructions {
    fn slot(master: u8) -> Option<usize> {
        [0, 1, 7].iter().position(|&id| id == master)
    }

    fn start(&mut self, master: u8, pc: u32, at: u64) {
        self.end(master);
        if let Some(slot) = Self::slot(master) {
            self.open[slot] = Some(Started {
                lane: None,
                master,
                at: Time {
                    domain: if master == 7 {
                        top_host_api::DomainId::Cd
                    } else {
                        top_host_api::DomainId::Md
                    },
                    edge: at,
                },
                pc: pc & address_mask(master),
                bytes: [0; MAX_TRACE_BYTES],
                len: 0,
                expected: None,
            });
        }
    }

    fn end(&mut self, master: u8) {
        if let Some(started) = Self::slot(master).and_then(|slot| self.open[slot].take()) {
            self.done.push(started);
        }
    }

    fn append(&mut self, master: u8, address: u32, bytes: &[u8]) {
        if let Some(started) = Self::slot(master).and_then(|slot| self.open[slot].as_mut()) {
            if started.len == 0 && started.pc == address {
                started.lane = self.origins.opcode(master, address, bytes);
            }
            started.append(address, bytes);
        }
    }

    /// Remove what started before the cut, in time order. A CPU can already
    /// have announced an instruction at or beyond the cut. That one stays.
    fn take_retained(&mut self, system: &impl Timeline) -> Vec<Started> {
        let cut = system.cut();
        for open in &mut self.open {
            if let Some(mut started) = open.take_if(|open| system.order(open.at, cut).is_lt()) {
                started.top_up(system);
                self.done.push(started);
            }
        }
        self.done
            .sort_by(|a, b| system.order(a.at, b.at).then(a.master.cmp(&b.master)));
        let end = self
            .done
            .partition_point(|started| system.order(started.at, cut).is_lt());
        self.done.drain(..end).collect()
    }
}

struct Journal {
    cpus: TraceCpuMask,
    capacity: usize,
    staged: Vec<(Sh2TraceEvent, Option<crate::debug::md_evidence::Opcode>)>,
    sh: Box<[cdl::Queue; 2]>,
    // The core reports instruction bytes through a shared reference.
    instructions: RefCell<Instructions>,
    lost: TraceLoss,
    retained: VecDeque<Sh2TraceEvent>,
    dropped: u64,
}
pub(crate) const CPUS: [DebugCpu; 2] = [
    DebugCpu {
        source: SH_MASTER,
        name: "SH-2 master",
        space: SH_MASTER_SPACE,
        address_digits: 8,
        ram_start: 0x0600_0000,
    },
    DebugCpu {
        source: SH_SLAVE,
        name: "SH-2 slave",
        space: SH_SLAVE_SPACE,
        address_digits: 8,
        ram_start: 0x0600_0000,
    },
];
// The first CPU is the default, and the trace choices keep this order.
const CART_CPUS: [DebugCpu; 4] = [CPUS[0], CPUS[1], cd::CPUS[0], cd::CPUS[1]];

fn master(source: SourceId) -> Result<u8, DebugError> {
    match source {
        M68K => Ok(0),
        Z80 => Ok(1),
        _ => chip(source),
    }
}

pub(crate) fn chip(source: SourceId) -> Result<u8, DebugError> {
    match source {
        SH_MASTER => Ok(3),
        SH_SLAVE => Ok(4),
        _ => Err(DebugError::Unsupported),
    }
}

pub(crate) struct Breakpoints<const CD: bool> {
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, StepUnit)>,
    next: RuleId,
    pub(crate) writers: Option<crate::mdcd::WordWriters>,
    trace: Option<Journal>,
    capture: RefCell<Option<Box<cdl::Capture>>>,
    dma: Option<Box<dma::Log>>,
    cdc: Option<Box<cd::cdc::Pass>>,
    chains: Option<RefCell<Box<md_chains::Pass>>>,
}
impl<const CD: bool> Breakpoints<CD> {
    /// Tell every capture about an instruction boundary or access.
    fn record_boundary(&mut self, p: &ProbeEvent) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().probe(p);
        }
        if let Some(instructions) = self.instructions() {
            instructions.origins.boundary(p);
        }
        if let Some(c) = self.capture.get_mut() {
            c.probe(p);
        }
        if let Some(writers) = &mut self.writers {
            writers.boundary(p);
        }
    }

    fn source(master: u8) -> Option<SourceId> {
        if CD {
            return S32xCd::debugger_source(master).map(|id| SourceId(u32::from(id)));
        }
        match master {
            0 => Some(M68K),
            1 => Some(Z80),
            3 => Some(SH_MASTER),
            4 => Some(SH_SLAVE),
            _ => None,
        }
    }

    fn traces(&self, master: u8) -> bool {
        self.trace.as_ref().is_some_and(|trace| {
            Self::source(master).is_some_and(|source| {
                let mask = trace_mask(source);
                !mask.is_empty() && trace.cpus.contains(mask)
            })
        })
    }

    fn start_instruction(&mut self, master: u8, source: SourceId, pc: u32, at: u64) {
        if let Some(log) = &mut self.dma {
            log.pc(master, pc);
        }
        if let Some(writers) = &mut self.writers {
            writers.pc(source, pc);
        }
        if matches!(master, 3 | 4) || !self.traces(master) {
            return;
        }
        if let Some(instructions) = self.instructions() {
            instructions.start(master, pc, at);
        }
    }

    fn instructions(&mut self) -> Option<&mut Instructions> {
        Some(self.trace.as_mut()?.instructions.get_mut())
    }
}

impl<const CD: bool> Observer for Breakpoints<CD> {
    const ENABLED: bool = true;
    // Both boards expose completed MD data cycles. READ also requests the
    // main 68000 cycle status. Play never installs this observer.
    const BUS_PROBES: u8 =
        top_core::bus_probes::READ | top_core::bus_probes::WRITE | top_core::bus_probes::RMW_WRITE;
    const SH2_DATA: bool = true;
    const PHYSICAL_EVIDENCE: bool = true;
    const MARS_ORIGINS: bool = true;
    const MARS_TRANSFERS: bool = true;
    fn wants_mars_transfers(&self) -> bool {
        self.dma.is_some() || self.chains.is_some()
    }
    fn mars_transfer(&mut self, beat: top_core::observe::MarsTransfer) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().mars(beat);
        }
        if let Some(log) = &mut self.dma {
            log.observe(beat);
        }
    }
    fn mars_fill(&mut self, fill: top_core::observe::MarsFill) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().fill(fill);
        }
        if let Some(log) = &mut self.dma {
            log.fill(fill);
        }
    }
    const MD_RAM_WRITES: bool = true;
    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().ram_write(write);
        }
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
    fn wants_physical_evidence(&self) -> bool {
        self.trace.is_some() || self.capture.borrow().is_some() || self.chains.is_some()
    }
    fn md_origin(&mut self, event: top_core::observe::MdOrigin) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().origin(&event);
        }
        if let Some(instructions) = self.instructions() {
            // The host reports the cycle, but only the adapter knows which
            // framebuffer page answered it.
            let mut event = event;
            instructions.video.apply(&mut event);
            let _ = instructions.origins.observe(event, None);
        }
        if let Some(c) = self.capture.get_mut() {
            c.md(event);
        }
    }
    fn mars_video(
        &mut self,
        req: &top_core::observe::CycleReq,
        lanes: [top_core::observe::MdCartByte; 2],
    ) {
        if let Some(instructions) = self.instructions() {
            instructions.video.sample(CD, req, lanes);
        }
        if let Some(c) = self.capture.get_mut() {
            c.video(req, lanes);
        }
    }
    fn sh2_origin(&mut self, master: u8, event: top_core::observe::Sh2Origin) {
        if let Some(trace) = &mut self.trace {
            let chip = usize::from(master - 3);
            trace.sh[chip].trace_origin(sh_producer(CD, chip), event);
        }
        if let Some(c) = self.capture.get_mut() {
            c.sh(master, event);
        }
    }
    const SH2_TRACE: bool = true;
    fn wants_sh2_trace(&self, master: u8) -> bool {
        matches!(master, 3 | 4)
            && (self.traces(master)
                || self
                    .capture
                    .borrow()
                    .as_ref()
                    .is_some_and(|c| c.wants(master)))
    }
    fn sh2_trace(&mut self, event: Sh2TraceEvent) {
        if let Some(c) = self.capture.get_mut() {
            c.execute(event);
        }
        if !self.traces(event.master) {
            return;
        }
        if let Some(trace) = &mut self.trace {
            let lane = trace.sh[usize::from(event.master - 3)]
                .trace_lane(event)
                .map(|byte| (byte, None));
            if trace.staged.len() < EVENT_LIMIT {
                trace.staged.push((event, lane));
            } else {
                trace.lost.last = trace.lost.last.max(event.at);
                trace.lost.count = trace.lost.count.saturating_add(1);
            }
        }
    }
    const STACK_BOUNDARIES: bool = true;
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, _: u16) {
        if let Some(log) = self
            .capture
            .get_mut()
            .as_mut()
            .and_then(|c| c.run.edges.as_mut())
        {
            log.boundary(master, event);
        }
    }
    // The bytes each 68000 and the Z80 consumed, for the instruction trace.
    const MD_BYTES: bool = true;
    fn md_bytes(&self, master: u8, address: u32, bytes: &[u8]) {
        if let Some(chains) = &self.chains {
            chains.borrow_mut().bytes(master, address, bytes);
        }
        if let Some(c) = self.capture.borrow_mut().as_mut() {
            c.bytes(master, address, bytes);
        }
        if let Some(trace) = &self.trace {
            trace
                .instructions
                .borrow_mut()
                .append(master, address, bytes);
        }
    }
    // No batched MD events or register samples are needed for these rules.
    const RULE_EVENTS: bool = false;
    type Reason = Vec<RuleMatch<StopDetail>>;
    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, storage: u16, effect: &top_core::Apply) {
        if let Some(chains) = &mut self.chains {
            chains.get_mut().applied(storage, effect);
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
        if let Some(instructions) = self.instructions() {
            instructions.origins.word_origin(access);
        }
        if let Some(writers) = &mut self.writers {
            writers.word(access);
        }
        if let Some(c) = self.capture.get_mut() {
            c.run.word(access);
        }
    }

    fn probe(&mut self, p: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.record_boundary(p);
        let matches = match *p {
            ProbeEvent::Insn { master, pc, at } => {
                let Some(source) = Self::source(master) else {
                    return Flow::Continue;
                };
                let pc = if matches!(master, 0 | 7) {
                    pc & 0x00ff_ffff
                } else {
                    pc
                };
                self.start_instruction(master, source, pc, at);
                self.rules
                    .iter()
                    .filter(|(_, r)| {
                        r.source == source
                            && match &r.selector {
                                RuleSelector::Instruction { pc: wanted } => *wanted == pc,
                                RuleSelector::Access {
                                    kind: AccessKind::Execute,
                                    addresses,
                                    ..
                                } => addresses.contains(&u64::from(pc)),
                                _ => false,
                            }
                    })
                    .map(|(&id, _)| RuleMatch {
                        rule_id: id,
                        reason: StopDetail::Instruction { pc },
                    })
                    .collect::<Vec<_>>()
            }
            ProbeEvent::InsnEnd { master, .. } | ProbeEvent::HandlerEntry { master, .. } => {
                if let Some(instructions) = self.instructions() {
                    instructions.end(master);
                }
                self.step
                    .filter(|(_, unit)| {
                        matches!(unit, StepUnit::Instruction { master: src }
                        if Some(*src) == Self::source(master))
                    })
                    .map(|(id, unit)| RuleMatch {
                        rule_id: id,
                        reason: StopDetail::Step(unit),
                    })
                    .into_iter()
                    .collect()
            }
            ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                data,
                kind,
                status,
                ..
            } => cd::watch_access(&self.rules, master, addr, size, kind, data, Some(status)),
            ProbeEvent::After {
                master,
                addr,
                size,
                data,
                kind,
                ..
            } if !self.rules.is_empty() => {
                if matches!(master, 3 | 4) {
                    let Some(access) = Self::source(master)
                        .and_then(|source| Access::new(source, addr, size, kind, data))
                    else {
                        return Flow::Continue;
                    };
                    self.rules
                        .iter()
                        .filter(|(_, rule)| access.matches(rule))
                        .map(|(&rule_id, _)| RuleMatch {
                            rule_id,
                            reason: access.detail(),
                        })
                        .collect()
                } else {
                    cd::watch_access(&self.rules, master, addr, size, kind, data, None)
                }
            }
            _ => return Flow::Continue,
        };
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

/// Everything a discarded pass can add to the journal.
#[derive(Default)]
pub(crate) struct TraceMark {
    origins: crate::debug::md_evidence::Shadow,
    video: cdl::VideoLanes,
    sh: Option<Box<[cdl::Queue; 2]>>,
    staged: usize,
    lost: TraceLoss,
    done: usize,
    open: [Option<Started>; 3],
}

impl<const CD: bool> Rewind for Breakpoints<CD> {
    type Mark = (
        Option<crate::mdcd::WordWriterMark>,
        TraceMark,
        Option<Box<cdl::Mark>>,
        Option<dma::Mark>,
        Option<cd::cdc::Mark>,
        Option<md_chains::Mark>,
    );

    fn mark(&mut self) -> Self::Mark {
        (
            self.writers.as_ref().map(crate::mdcd::WordWriters::mark),
            self.trace
                .as_mut()
                .map_or_else(TraceMark::default, |trace| {
                    let instructions = trace.instructions.get_mut();
                    TraceMark {
                        staged: trace.staged.len(),
                        lost: trace.lost,
                        origins: instructions.origins,
                        video: instructions.video,
                        sh: Some(trace.sh.clone()),
                        done: instructions.done.len(),
                        open: instructions.open,
                    }
                }),
            self.capture.get_mut().as_ref().map(|c| c.mark()),
            self.dma.as_deref().map(dma::Log::mark),
            self.cdc.as_deref().map(cd::cdc::Pass::mark),
            self.chains.as_mut().map(|pass| pass.get_mut().mark()),
        )
    }

    fn rewind(&mut self, (writers, mark, cdl, dma, cdc, chains): &Self::Mark) {
        if let Some((pass, mark)) = self.chains.as_mut().zip(chains.as_ref()) {
            pass.get_mut().rewind(mark);
        }
        if let Some((pass, mark)) = self.cdc.as_mut().zip(cdc.as_ref()) {
            pass.rewind(mark);
        }
        if let Some((log, saved)) = self.dma.as_mut().zip(*dma) {
            log.rewind(saved);
        }
        if let Some((c, saved)) = self.capture.get_mut().as_mut().zip(cdl.as_ref()) {
            c.rewind(saved);
        }
        if let Some((live, writers)) = self.writers.as_mut().zip(writers.as_ref()) {
            live.rewind(writers);
        }
        if let Some(trace) = &mut self.trace {
            trace.staged.truncate(mark.staged);
            trace.lost = mark.lost;
            let instructions = trace.instructions.get_mut();
            instructions.origins = mark.origins;
            instructions.video = mark.video;
            if let Some(sh) = &mark.sh {
                trace.sh.clone_from(sh);
            }
            instructions.done.truncate(mark.done);
            instructions.open = mark.open;
        }
    }
}

pub(crate) struct MarsDebugger<M: top_state::Stateful, const CD: bool = false> {
    pub(crate) exec: Inspect<Breakpoints<CD>>,
    pub(crate) ceiling: Option<Slot<M>>,
    pub(crate) trace: Option<TraceBuffer>,
    cdl: Option<cdl::Log>,
    /// Never started on the cartridge board.
    pub(crate) cdc: cd::cdc::Recorder,
    pub(crate) chains: md_chains::Recorder,
    cdl_epoch: u64,
    dma: Option<Box<dma::Log>>,
    dma_segment: u64,
    access: Option<Arc<()>>,
    trace_epoch: u64,
    trace_seq: u64,
    pub(crate) search: Option<Search>,
}

impl<M: top_state::Stateful, const CD: bool> Default for MarsDebugger<M, CD> {
    fn default() -> Self {
        let mut exec = Inspect::trace(
            Breakpoints {
                rules: BTreeMap::new(),
                step: None,
                next: 0,
                writers: None,
                trace: None,
                capture: RefCell::new(None),
                dma: None,
                cdc: None,
                chains: None,
            },
            if CD {
                TableKind::Exact
            } else {
                TableKind::Fast
            },
        );
        exec.stopping = true;
        Self {
            exec,
            ceiling: None,
            trace: None,
            cdl: None,
            cdc: cd::cdc::Recorder::default(),
            chains: md_chains::Recorder::default(),
            cdl_epoch: 0,
            dma: None,
            dma_segment: 0,
            access: None,
            trace_epoch: 0,
            trace_seq: 0,
            search: None,
        }
    }
}

impl<M: top_state::Stateful, const CD: bool> MarsDebugger<M, CD> {
    pub(crate) fn clear_search(&mut self) {
        self.search = None;
    }

    pub(crate) fn reset_timeline(&mut self) {
        self.clear_search();
        self.exec.obs.step = None;
        self.exec.obs.writers = None;
        self.exec.invalidate_history();
        self.reset_cdl();
        if let Some(journal) = &mut self.exec.obs.trace {
            journal.staged.clear();
            *journal.sh = Default::default();
            journal.lost = TraceLoss::default();
            *journal.instructions.get_mut() = Instructions::default();
        }
        let _ = self.clear_trace();
    }

    pub(crate) fn detach(&mut self) {
        self.cdl = None;
        self.dma = None;
        self.cdc.detach();
        self.chains.detach();
        self.reset_timeline();
        self.exec.obs.rules.clear();
        self.set_trace(None);
    }

    pub(crate) fn armed(&self) -> bool {
        !self.exec.obs.rules.is_empty() || self.step_pending()
    }

    /// Whether the next field needs the observed run.
    pub(crate) fn active(&self) -> bool {
        self.armed()
            || self.trace.is_some()
            || self.cdl.is_some()
            || self.dma.is_some()
            || self.cdc.running()
            || self.chains.running()
    }

    /// Lend the transfer-chain pass to the observer of the next run.
    pub(crate) fn begin_chains(
        &mut self,
        cut: Time,
        queue: impl FnOnce() -> [Option<top_core::S32xBufferedView>; 4],
    ) {
        self.exec.obs.chains = self
            .chains
            .begin(cut, || dma::buffered(queue()))
            .map(RefCell::new);
    }

    /// `md` is the first Mega Drive tick at or after `cut`, `disc` the selected
    /// disc of the set.
    pub(crate) fn commit_chains(&mut self, cut: Time, md: Time, disc: Option<u32>) {
        let pass = self.exec.obs.chains.take().map(RefCell::into_inner);
        self.chains.retain(cut, md, disc, pass);
    }

    pub(crate) fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(TraceBuffer::config)
    }

    /// # Errors
    /// Refuses a capacity or processor selection outside the board's `cpus`.
    pub(crate) fn set_trace_logging(
        &mut self,
        config: Option<TraceConfig>,
        cpus: TraceCpuMask,
    ) -> Result<(), DebugError> {
        if config.is_some_and(|config| !config.is_valid_for(cpus)) {
            return Err(DebugError::InvalidTarget);
        }
        self.set_trace(config);
        Ok(())
    }

    fn set_trace(&mut self, config: Option<TraceConfig>) {
        if self.trace_config() == config {
            return;
        }
        if let Some(trace) = self.trace.take() {
            self.trace_seq = trace.next_seq();
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
        }
        self.trace =
            config.map(|config| TraceBuffer::new(config, self.trace_epoch, self.trace_seq));
        self.exec.obs.trace = config.map(|config| Journal {
            cpus: config.cpus,
            capacity: config.capacity.min(EVENT_LIMIT),
            staged: Vec::new(),
            sh: Box::default(),
            instructions: RefCell::default(),
            lost: TraceLoss::default(),
            retained: VecDeque::new(),
            dropped: 0,
        });
    }

    /// # Errors
    /// `Unavailable` while the trace is off.
    pub(crate) fn clear_trace(&mut self) -> Result<(), DebugError> {
        let trace = self.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
        trace.clear(self.trace_epoch);
        if let Some(journal) = &mut self.exec.obs.trace {
            // The live machine already ran the staged peer suffix. Clearing
            // published history must not erase events still due at this cut.
            journal.retained.clear();
            journal.dropped = 0;
        }
        Ok(())
    }

    pub(crate) fn trace_log(&self) -> TraceLogView {
        self.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.trace_epoch,
                ..TraceLogView::default()
            },
            TraceBuffer::view,
        )
    }

    pub(crate) fn sh2_trace(&self) -> Result<MdSh2Trace<'_>, DebugError> {
        let journal = self
            .exec
            .obs
            .trace
            .as_ref()
            .filter(|trace| SH_TRACE.iter().any(|&cpu| trace.cpus.contains(cpu)))
            .ok_or(DebugError::Unavailable)?;
        Ok(MdSh2Trace {
            events: &journal.retained,
            dropped: journal.dropped,
        })
    }

    /// Publish only the retained prefix. A peer can already have completed
    /// private work at or beyond this cut. Keep that suffix across calls.
    pub(crate) fn commit_trace(&mut self, system: &impl Timeline) {
        let (Some(trace), Some(journal)) = (&mut self.trace, &mut self.exec.obs.trace) else {
            return;
        };
        let cut = system.cut();
        let before = |at| system.order(Time::md(at), cut).is_lt();
        let mut record = |master: u8, at, pc, bytes, len, lane| {
            let Some(source) = Breakpoints::<CD>::source(master) else {
                return;
            };
            trace.record_md(
                lane,
                TraceEntry {
                    context: None,
                    seq: 0,
                    cut: system.md_time(at),
                    source,
                    pc,
                    bank: None,
                    bytes,
                    len,
                    registers: None,
                    snes: None,
                },
            );
        };
        let mut others = journal
            .instructions
            .get_mut()
            .take_retained(system)
            .into_iter()
            .peekable();
        // Stable for multiple effects of one producer at the same instant.
        journal
            .staged
            .sort_by_key(|(event, _)| (event.at, event.master));
        let end = journal
            .staged
            .partition_point(|(event, _)| before(event.at));
        if journal.lost.count != 0 && before(journal.lost.last) {
            journal.dropped = journal
                .dropped
                .saturating_add(core::mem::take(&mut journal.lost).count);
        }
        for (event, lane) in journal.staged.drain(..end) {
            if journal.retained.len() == journal.capacity {
                journal.retained.pop_front();
                journal.dropped = journal.dropped.saturating_add(1);
            }
            journal.retained.push_back(event);
            let Sh2TraceKind::Instruction { word } = event.kind else {
                continue;
            };
            let at = Time::md(event.at);
            while let Some(other) = others.next_if(|other| {
                system
                    .order(other.at, at)
                    .then(other.master.cmp(&event.master))
                    .is_lt()
            }) {
                record(
                    other.master,
                    other.at,
                    other.pc,
                    other.bytes,
                    other.len,
                    other.lane,
                );
            }
            let mut bytes = [0; MAX_TRACE_BYTES];
            if let Some(word) = word {
                bytes[..2].copy_from_slice(&word.to_be_bytes());
            }
            let len = if word.is_some() { 2 } else { 0 };
            record(event.master, at, event.pc, bytes, len, lane);
        }
        for other in others {
            record(
                other.master,
                other.at,
                other.pc,
                other.bytes,
                other.len,
                other.lane,
            );
        }
    }

    pub(crate) fn step_pending(&self) -> bool {
        self.exec.obs.step.is_some()
    }

    pub(crate) fn finish_field(&mut self, reason: &mut StopReason) {
        if let Some((id, StepUnit::Field)) = self.exec.obs.step {
            let _ = self.clear_rule(id);
            reason.stops.push(crate::debug::field_stop(id, reason.cut));
        }
        reason.step_pending = self.step_pending();
        reason.field_finalized = true;
    }

    pub(crate) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }

    pub(crate) fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if chip(rule.source).is_err() {
            cd::validate(&rule)?;
        } else {
            validate(&rule)?;
        }
        let obs = &mut self.exec.obs;
        obs.next += 1;
        obs.rules.insert(obs.next, rule);
        Ok(obs.next)
    }

    pub(crate) fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        if !self.exec.obs.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let next = self.set_rule(rule)?;
        self.clear_rule(id)?;
        Ok(next)
    }

    pub(crate) fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        let exec = &mut self.exec;
        if exec.obs.step.is_some_and(|(step, _)| step == id) {
            exec.obs.step = None;
        } else if exec.obs.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        exec.invalidate_rule(id);
        Ok(())
    }

    pub(crate) fn step(&mut self, unit: StepUnit) -> RuleId {
        let exec = &mut self.exec;
        if let Some((old, _)) = exec.obs.step.take() {
            exec.invalidate_rule(old);
        }
        exec.obs.next += 1;
        exec.obs.step = Some((exec.obs.next, unit));
        exec.obs.next
    }

    pub(crate) fn stop(
        &mut self,
        mut reason: StopReason,
        hits: Vec<top_core::StopRequest<StopDetail>>,
    ) -> StopReason {
        self.exec.resume.replace(&hits);
        self.project_stops(&mut reason, hits);
        reason
    }

    pub(crate) fn project_stops(
        &mut self,
        reason: &mut StopReason,
        hits: Vec<top_core::StopRequest<StopDetail>>,
    ) {
        for hit in hits {
            let top_core::SourceId::Master(id) = hit.source else {
                continue;
            };
            let Some(source) = Breakpoints::<CD>::source(id) else {
                continue;
            };
            if self.exec.obs.step.is_some_and(|(id, _)| id == hit.rule_id) {
                let _ = self.clear_rule(hit.rule_id);
            }
            let detail = match hit.site {
                top_core::StopSite::HandlerEntry {
                    pc, accepted_at, ..
                } => StopDetail::HandlerEntry { pc, accepted_at },
                _ => hit.reason,
            };
            reason.stops.push(DebugStop {
                source,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail,
                location: None,
                activity: hit.activity.map(crate::debug::cpu_activity),
            });
        }
        reason.step_pending = self.step_pending();
    }
}

/// The SH-2s have a 32-bit bus. The MD and CD CPUs use the Mega CD validator.
fn validate(rule: &Rule) -> Result<(), DebugError> {
    match &rule.selector {
        RuleSelector::Instruction { .. } => Ok(()),
        RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        } if chip(rule.source).is_ok() && space.0 == rule.source.0 => {
            let execute = *kind == AccessKind::Execute;
            let filters = if execute {
                *lanes == 0 && value.is_none()
            } else {
                *lanes != 0
                    && lanes & !LANES == 0
                    && value.is_none_or(|value| u32::try_from(value).is_ok())
            };
            if filters && !addresses.is_empty() && u32::try_from(*addresses.end()).is_ok() {
                Ok(())
            } else {
                Err(DebugError::InvalidTarget)
            }
        }
        _ => Err(DebugError::Unsupported),
    }
}

pub(crate) fn watch_range(source: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
    chip(source).ok()?;
    Some((0..=u64::from(u32::MAX), LANES))
}

pub(crate) fn read_watch_note(source: SourceId) -> Option<&'static str> {
    chip(source).ok().map(|_| READ_WATCH_NOTE)
}

pub(crate) fn trace_cpu_choices(cpus: &[DebugCpu]) -> Vec<(TraceCpuMask, &'static str)> {
    cpus.iter()
        .map(|cpu| (trace_mask(cpu.source), cpu.name))
        .collect()
}

pub(crate) fn disassemble(source: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
    chip(source).ok()?;
    let word = bytes.first_chunk::<2>()?;
    Some(sh2::instruction(pc, u16::from_be_bytes(*word)))
}

// Both adapter compositions have eight physical FIFO words and eight COMM words.
pub(crate) fn adapter_port_len(id: top_host_api::evidence::StoreId) -> Option<u64> {
    use top_core::observe::mars;
    matches!(id, mars::FIFO | mars::COMM).then_some(16)
}

impl<const PEER: bool> MdProbeExt for NativeSession<top_core::S32xProfile<false, true, PEER>> {
    fn md_set_transfer_chains(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        let cut = self.system.cut();
        let chains = &mut self.staging.debugger.chains;
        if enabled {
            chains.start(cut, false);
        } else {
            chains.stop();
        }
        Ok(())
    }

    fn md_transfer_chains(
        &self,
        query: &top_host_api::MdChainQuery,
    ) -> Result<top_host_api::MdTransferChains, DebugError> {
        self.admit_s32x_debug()?;
        self.staging.debugger.chains.view(self.system.cut(), query)
    }

    fn md_store_len(&self, id: top_host_api::evidence::StoreId) -> Option<u64> {
        self.admit_s32x_debug().ok()?;
        if let Some(len) = adapter_port_len(id).or_else(|| crate::debug::vdp_store_len(id)) {
            return Some(len);
        }
        Some(self.system.debug_mars_store(id)?.len() as u64)
    }

    fn md_save_window(&self) -> Option<top_host_api::MdSaveWindow> {
        self.admit_s32x_debug().ok()?;
        self.system
            .debug_parallel_save()
            .map(crate::debug::save_window)
    }

    fn md_overlays(&self) -> Result<top_host_api::MdOverlays, DebugError> {
        Ok(self.mars_pins()?.overlays.clone())
    }

    fn md_start_edges(&mut self, config: top_host_api::CdlConfig) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        self.staging
            .debugger
            .configure_cdl(&self.system, Some(config), true)
    }

    fn md_edge_cut(&self) -> Result<top_host_api::MdEdgeCut<'_>, DebugError> {
        self.admit_s32x_debug()?;
        self.staging.debugger.edge_cut(self)
    }

    fn md_symbol_scope(
        &self,
        source: SourceId,
        pc: u32,
    ) -> Result<top_host_api::evidence::LocationScope, DebugError> {
        self.admit_s32x_debug()?;
        crate::debug::md_symbols::scope(
            self,
            top_probe::md::Board {
                cd: false,
                mars: true,
            },
            source,
            pc,
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_segments(&self, source: SourceId) -> Result<top_host_api::MdSegments, DebugError> {
        self.admit_s32x_debug()?;
        crate::debug::md_segments::map(
            self,
            top_probe::md::Board {
                cd: false,
                mars: true,
            },
            source,
            self.system.debug_mars_mapper(),
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_trace_byte(&self, seq: u64) -> Option<top_host_api::MdTraceByte> {
        self.admit_s32x_debug().ok()?;
        self.staging.debugger.trace.as_ref()?.md_byte(
            seq,
            top_probe::md::Board {
                cd: false,
                mars: true,
            },
        )
    }

    fn md_mars_provenance(&self) -> Result<top_host_api::MdMarsProvenance, DebugError> {
        self.mars_history()
    }

    fn md_cartridge_cdl(
        &self,
        store: top_host_api::evidence::StoreId,
        producer: Option<top_host_api::evidence::ProducerId>,
        offset: u64,
        out: &mut [top_host_api::CdlFlags],
    ) -> Result<(), DebugError> {
        self.mars_cdl()?.sparse.read(store, producer, offset, out)
    }

    fn md_sh2_maps(&self) -> Result<[top_host_api::MdSh2Map; 2], DebugError> {
        self.admit_s32x_debug()?;
        Ok(crate::debug::md_symbols::sh2_maps(
            false,
            self.system.debug_sh_registers().map(|(regs, _)| regs.vbr),
            |store| self.system.debug_mars_store(store).map_or(0, <[u8]>::len),
            |address| self.system.debug_sh_cart(address),
        ))
    }

    fn md_sh2_trace(&self) -> Result<MdSh2Trace<'_>, DebugError> {
        self.admit_s32x_debug()?;
        self.staging.debugger.sh2_trace()
    }

    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError> {
        self.admit_s32x_debug()?;
        Ok((self.cut(), self.system.sound_ram()))
    }

    fn md_raster_line(&self) -> Option<u16> {
        None
    }

    fn md_read_watch_note(&self, _: SourceId) -> Option<&'static str> {
        None
    }
}

impl<const PEER: bool> Probe for NativeSession<top_core::S32xProfile<false, true, PEER>> {
    fn md_ext(&self) -> Option<&dyn MdProbeExt> {
        self.admit_s32x_debug().ok()?;
        Some(self)
    }
    fn md_ext_mut(&mut self) -> Option<&mut dyn MdProbeExt> {
        self.admit_s32x_debug().ok()?;
        Some(self)
    }
    fn ram_write_watch(&self, source: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        self.admit_s32x_debug().ok()?;
        master(source).ok()?;
        watch_range(source).or_else(|| cd::watch_range(source))
    }
    fn transfer_provenance(&self) -> Option<&dyn top_host_api::provenance::TransferProvenance> {
        self.admit_s32x_debug().ok()?;
        Some(self)
    }
    fn transfer_provenance_mut(
        &mut self,
    ) -> Option<&mut dyn top_host_api::provenance::TransferProvenance> {
        self.admit_s32x_debug().ok()?;
        Some(self)
    }
    fn physical_evidence(&self) -> Option<&dyn top_host_api::evidence::PhysicalEvidence> {
        self.admit_s32x_debug().ok()?;
        Some(self)
    }
    fn cdl_config(&self) -> Option<top_host_api::CdlConfig> {
        Some(self.mars_cdl().ok()?.config)
    }
    fn set_cdl_logging(
        &mut self,
        config: Option<top_host_api::CdlConfig>,
    ) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        self.staging
            .debugger
            .configure_cdl(&self.system, config, false)
    }
    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.mars_cdl()?;
        self.staging.debugger.clear_live_cdl(self.system.cut());
        Ok(())
    }
    fn trace_cpus(&self) -> TraceCpuMask {
        if self.admit_s32x_debug().is_err() {
            TraceCpuMask::NONE
        } else {
            trace_cpus(&CART_CPUS)
        }
    }
    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        if self.trace_cpus().is_empty() {
            Vec::new()
        } else {
            trace_cpu_choices(&CART_CPUS)
        }
    }
    fn trace_config(&self) -> Option<TraceConfig> {
        self.admit_s32x_debug().ok()?;
        self.staging.debugger.trace_config()
    }
    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        self.staging
            .debugger
            .set_trace_logging(config, trace_cpus(&CART_CPUS))
    }
    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_s32x_debug()?;
        if let Some(ring) = self
            .staging
            .debugger
            .trace
            .as_ref()
            .filter(|ring| !ring.entries.is_empty())
        {
            if let Ok(pins) = self.mars_pins() {
                let view = top_host_api::evidence::PhysicalEvidence::read(self)?;
                ring.bind_md(pins, view, |t| t);
            }
        }
        Ok(self.staging.debugger.trace_log())
    }
    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        self.staging.debugger.clear_trace()
    }
    fn disassemble(&self, source: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        self.admit_s32x_debug().ok()?;
        match source {
            M68K | Z80 => cd::disassemble(source, pc, bytes),
            _ => disassemble(source, pc, bytes),
        }
    }
    fn register_flags(
        &self,
        source: SourceId,
        register: &str,
    ) -> &'static [top_host_api::RegisterFlag] {
        if self.admit_s32x_debug().is_err() || !matches!(source, M68K | Z80) {
            return &[];
        }
        crate::debug::register_flags(source, register)
    }
    fn cpus(&self) -> &[DebugCpu] {
        if self.admit_s32x_debug().is_err() {
            return &[];
        }
        &CART_CPUS
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.admit_s32x_debug().is_err() {
            return &[];
        }
        if self.system.export_save().is_empty() {
            &SPACES[..SPACES.len() - 1]
        } else {
            &SPACES
        }
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.admit_s32x_debug().ok()?;
        Some(physical_storage(&self.system, space).ok()?.len() as u64)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }
    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        self.address_spaces()
            .iter()
            .map(|&(id, _)| id)
            .filter(|&id| self.memory_len(id).is_some_and(|len| len != 0))
            .collect()
    }
    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_s32x_debug()?;
        let bytes = physical_storage(&self.system, request.space)?;
        let search = Search::start(request, self.cut(), bytes)?;
        let summary = search.summary();
        self.staging.debugger.search = Some(search);
        Ok(summary)
    }
    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_s32x_debug()?;
        let cut = self.cut();
        let search = self
            .staging
            .debugger
            .search
            .as_mut()
            .ok_or(DebugError::Unavailable)?;
        let bytes = physical_storage(&self.system, search.space())?;
        search.refine(refinement, cut, bytes)
    }
    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_s32x_debug()?;
        self.staging
            .debugger
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }
    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        self.staging.debugger.clear_search();
        Ok(())
    }
    fn freeze_memory_search_result(
        &mut self,
        _: &MemorySearchRevision,
        _: u64,
    ) -> Result<u64, DebugError> {
        self.admit_s32x_debug()?;
        Err(DebugError::Unsupported)
    }
    fn armed(&self) -> bool {
        self.staging.debugger.armed()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging.debugger.rules()
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_s32x_debug()?;
        master(rule.source)?;
        self.staging.debugger.set_rule(rule)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_s32x_debug()?;
        master(rule.source)?;
        self.staging.debugger.replace_rule(id, rule)
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        self.staging.debugger.clear_rule(id)
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_s32x_debug()?;
        let StepUnit::Instruction { master: source } = unit else {
            return Err(DebugError::Unsupported);
        };
        master(source)?;
        Ok(self.staging.debugger.step(unit))
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_s32x_debug()?;
        Ok(self.cut())
    }
    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_s32x_debug()?;
        match source {
            M68K => {
                let (regs, location, pc) = self.system.debug_68k();
                Ok(m68k_registers(regs, location.map(|_| pc)))
            }
            Z80 => Ok(z80_registers(self.system.debug_z80().0)),
            _ => {
                let chip = usize::from(chip(source)? - 3);
                let (regs, clock) = self.system.debug_sh_registers()[chip];
                Ok(sh_registers(regs, clock))
            }
        }
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        if SPACES.iter().any(|&(id, _)| id == space) {
            let bytes = physical_storage(&self.system, space)?;
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = start
                .checked_add(out.len())
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::InvalidTarget)?);
            return Ok(());
        }
        // The MD bus numbers differ from their session source IDs.
        let cpu = CART_CPUS
            .iter()
            .find(|cpu| cpu.space == space)
            .ok_or(DebugError::Unsupported)?;
        let master = master(cpu.source)?;
        let start = u32::try_from(address).map_err(|_| DebugError::Unavailable)?;
        let bytes = (0..out.len())
            .map(|i| {
                self.system
                    .debug_cpu_byte(master, start.checked_add(u32::try_from(i).ok()?)?)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(&bytes);
        Ok(())
    }
    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        self.admit_s32x_debug()?;
        if matches!(source, M68K | Z80) {
            let master = master(source)?;
            let (cpu, pc) = if source == M68K {
                (Cpu::M68k, self.system.debug_68k().1)
            } else {
                (Cpu::Z80, self.system.debug_z80().1)
            };
            return Ok(decode_location(
                cpu,
                pc.ok_or(DebugError::Unavailable)?,
                |at| self.system.debug_cpu_byte(master, at),
            ));
        }
        let (regs, _) = self.system.debug_sh_registers()[usize::from(chip(source)? - 3)];
        let pc = regs.pc;
        let bytes = self
            .listing(source, pc, 1)?
            .into_iter()
            .next()
            .map_or_else(Vec::new, |l| l.bytes);
        Ok(Location {
            pc,
            complete: bytes.len() == 2,
            bytes,
            label: None,
        })
    }
    fn listing(
        &self,
        source: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_s32x_debug()?;
        let master = master(source)?;
        let peek = |address| self.system.debug_cpu_byte(master, address);
        Ok(match source {
            M68K => cd::cpu_listing(Cpu::M68k, pc, rows, peek),
            Z80 => cd::cpu_listing(Cpu::Z80, pc, rows, peek),
            _ => sh_listing(pc, rows, peek),
        })
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        self.admit_s32x_debug()?;
        Err(DebugError::Unsupported)
    }
    /// Lane bits follow the watchpoints: bit 3 is the byte at `address`, which is
    /// a multiple of four, and `value` is the long there.
    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        check_write_time(at, self.cut())?;
        let value = u32::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        if lanes == 0 || lanes & !LANES != 0 || address & 3 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        // One contiguous run of lanes, so that the write is one transaction.
        let first = lanes.leading_zeros() - 4;
        let count = lanes.count_ones();
        if lanes != (LANES >> first) & !(LANES >> (first + count)) {
            return Err(DebugError::InvalidTarget);
        }
        let bytes = value.to_be_bytes();
        self.store_sh(
            space,
            address + u64::from(first),
            &bytes[first as usize..(first + count) as usize],
        )
    }
    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        check_write_time(at, self.cut())?;
        self.store_sh(space, address, bytes)
    }
    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.store_sh(space, address, bytes)
    }
}

fn check_write_time(at: Time, cut: Time) -> Result<(), DebugError> {
    if at.domain != cut.domain || at.edge > cut.edge {
        Err(DebugError::InvalidTarget)
    } else if at.edge < cut.edge {
        Err(DebugError::Refused)
    } else {
        Ok(())
    }
}

fn physical_storage<const PEER: bool>(
    system: &System<top_core::S32xProfile<false, true, PEER>>,
    space: AddressSpace,
) -> Result<&[u8], DebugError> {
    use top_core::observe::mars::{PAGE, PALETTE};
    let store = |id| system.debug_mars_store(id).ok_or(DebugError::Unavailable);
    match space {
        SDRAM_SPACE => Ok(system.sdram()),
        FRAMEBUFFER_0 => store(PAGE[0]),
        FRAMEBUFFER_1 => store(PAGE[1]),
        PALETTE_SPACE => store(PALETTE),
        WORK_RAM_SPACE => Ok(system.work_ram()),
        SRAM_SPACE => {
            let bytes = system.export_save();
            if bytes.is_empty() {
                Err(DebugError::Unavailable)
            } else {
                Ok(bytes)
            }
        }
        _ => Err(DebugError::InvalidTarget),
    }
}

impl<const PEER: bool> NativeSession<top_core::S32xProfile<false, true, PEER>> {
    pub(crate) fn admit_s32x_debug(&self) -> Result<(), DebugError> {
        if !self.caps.probe || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn store_sh(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        chip(SourceId(space.0))?;
        let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let changed = self
            .system
            .debug_write_sh(address, bytes)
            .map_err(|error| match error {
                DebugWriteMemoryError::Provisional | DebugWriteMemoryError::Unavailable => {
                    DebugError::Unavailable
                }
                DebugWriteMemoryError::Refused => DebugError::RefusedBecause(
                    "Only SDRAM and the frame buffer page being drawn accept writes.",
                ),
                DebugWriteMemoryError::InvalidTarget => DebugError::InvalidTarget,
            })?;
        if changed {
            self.staging.debugger.edited_cdl();
            self.staging.debugger.reset_dma(self.system.cut());
            self.staging.debugger.chains.disturbed();
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }
}

pub(crate) fn sh_registers(regs: top_core::Sh2Registers, clock: Option<u64>) -> Vec<Register> {
    let names = [
        "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
        "R14", "R15",
    ];
    names
        .into_iter()
        .zip(regs.r)
        .chain([
            ("PC", regs.pc),
            ("SR", regs.sr),
            ("PR", regs.pr),
            ("GBR", regs.gbr),
            ("VBR", regs.vbr),
            ("MACH", regs.mach),
            ("MACL", regs.macl),
        ])
        .map(|(name, v)| Register {
            name,
            value: u64::from(v),
            bits: 32,
        })
        .chain(clock.map(|value| Register {
            name: "Local tick",
            value,
            bits: 64,
        }))
        .collect()
}

pub(crate) fn sh_listing(
    pc: u32,
    rows: usize,
    peek: impl Fn(u32) -> Option<u8>,
) -> Vec<ListingLine> {
    // Both 32X boards supply storage peeks that can refuse a port. Keep
    // the assembly text identical to a trace decoded from captured bytes.
    sh2::listing(pc, rows, Context::Ordinary, &peek, &peek)
        .map(|row| ListingLine {
            pc: row.pc,
            bytes: row.bytes.to_vec(),
            text: row.instruction,
            label: None,
            target: row.target.map(|target| {
                let (address, value) = match target {
                    Target::Branch(address) | Target::Address(address) => (address, None),
                    Target::Word { address, value } | Target::Long { address, value } => {
                        (address, value)
                    }
                };
                let name = match value {
                    Some(value) => format!("{address:#010x} = {value:#010x}"),
                    None => format!("{address:#010x}"),
                };
                (name, 0)
            }),
        })
        .collect()
}

#[test]
fn cartridge_sources_exclude_dma_and_round_trip_cpu_masters() {
    for (id, source) in [(0, M68K), (1, Z80), (3, SH_MASTER), (4, SH_SLAVE)] {
        assert_eq!(Breakpoints::<false>::source(id), Some(source));
        assert_eq!(master(source), Ok(id));
    }
    for id in [2, 5, 6, 7, u8::MAX] {
        assert_eq!(Breakpoints::<false>::source(id), None);
    }
}

/// The field driver switches to the stoppable entry only while active.
/// Check that selection directly, without a host timing threshold.
#[test]
fn unarmed_sh2_debugger_leaves_play_unobserved() {
    use top_core::{Exec, Play};

    const _: () = {
        assert!(!Play::OBSERVED);
        assert!(!<<Play as Exec>::Obs as Observer>::SH2_DATA);
        assert!(!<<Play as Exec>::Obs as Observer>::SH2_TRACE);
    };
    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    assert!(!debug.active());
    let id = debug
        .set_rule(Rule {
            source: SH_SLAVE,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(SH_SLAVE_SPACE),
                addresses: 0x0600_0000..=0x0600_0003,
                kind: AccessKind::Read,
                lanes: LANES,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    assert!(debug.active());
    debug.clear_rule(id).unwrap();
    assert!(!debug.active());

    debug
        .set_trace_logging(
            Some(TraceConfig::for_cpus(trace_cpus(&CART_CPUS))),
            trace_cpus(&CART_CPUS),
        )
        .unwrap();
    assert!(debug.active());
    debug
        .set_trace_logging(None, trace_cpus(&CART_CPUS))
        .unwrap();
    assert!(!debug.active());
}

#[test]
fn cartridge_simultaneous_main_and_sh2_stops_keep_source_and_resume_identity() {
    use top_core::{
        Composition, Execution, S32x,
        run::{Pass, Receipts, flatten, take_ties},
    };

    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    let ids = [M68K, SH_MASTER].map(|source| {
        debug
            .set_rule(Rule {
                source,
                selector: RuleSelector::Instruction { pc: 0x100 },
            })
            .unwrap()
    });
    let cut = Time::md(420);
    let target = Time::md(840);
    let scan = |exec: &mut Inspect<Breakpoints<false>>| {
        let mut run = Execution::new_reference(exec, target, S32x::table(TableKind::Fast))
            .with_observer_matches(0, Pass::Scan, &Receipts::new());
        // Equal PCs and edges must still have distinct pending occurrences.
        for master in [0, 3, 4] {
            run.probe(&ProbeEvent::Insn {
                master,
                pc: 0x100,
                at: cut.edge,
            });
        }
        let mut ties = Vec::new();
        take_ties(&mut run.finish().hits, cut.edge, &mut ties);
        flatten(ties, |_| None)
    };
    let hits = scan(&mut debug.exec);
    let reason = debug.stop(crate::system::stopped(cut, target), hits);
    assert_eq!(reason.stops.len(), 2);
    for (stop, (source, id)) in reason
        .stops
        .iter()
        .zip([M68K, SH_MASTER].into_iter().zip(ids))
    {
        assert_eq!((stop.source, stop.rule_id), (source, id));
        assert!(stop.pending);
    }
    assert!(scan(&mut debug.exec).is_empty());
}

#[test]
fn cartridge_main_failed_transfer_is_distinct_from_a_successful_write() {
    use top_core::CycleStatus;

    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    let [ok, failed] = [CycleStatus::Ok, CycleStatus::BusError].map(|status| {
        debug
            .set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(cd::CPUS[0].space),
                    addresses: 0xff_0100..=0xff_0100,
                    kind: AccessKind::Write,
                    lanes: 2,
                    phase: AccessPhase::Post,
                    value: Some(0x5a),
                    status: Some(u32::from(status as u8)),
                    action: RuleAction::Stop,
                },
            })
            .unwrap()
    });
    let event = |status| ProbeEvent::AfterWithStatus {
        master: 0,
        addr: 0xff_0100,
        size: Size::Byte,
        pc: None,
        data: 0x5a,
        status,
        kind: CycleKind::RmwWrite,
        at: 420,
    };
    for (status, id) in [(CycleStatus::BusError, failed), (CycleStatus::Ok, ok)] {
        let Flow::Stop(hits) = debug.exec.obs.probe(&event(status), false) else {
            panic!("missing completed cycle");
        };
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, id);
        assert!(matches!(hits[0].reason, StopDetail::Access {
            status: Some(code), lanes: 2, ..
        } if code == u32::from(status as u8)));
    }
}

/// Two units per MD tick and three per CD edge, so odd CD edges fall between
/// MD ticks. Storage reads back the low address byte.
#[cfg(test)]
struct Joint(Time);

#[cfg(test)]
impl Joint {
    fn md(edge: u64) -> Self {
        Self(Time::md(edge))
    }

    fn units(at: Time) -> u64 {
        if at.domain == top_host_api::DomainId::Cd {
            at.edge * 3
        } else {
            at.edge * 2
        }
    }
}

#[cfg(test)]
impl Timeline for Joint {
    fn cut(&self) -> Time {
        self.0
    }
    fn order(&self, a: Time, b: Time) -> Ordering {
        Self::units(a).cmp(&Self::units(b))
    }
    fn md_time(&self, at: Time) -> Time {
        Time::md(Self::units(at).div_ceil(2))
    }
    fn peek(&self, _: u8, address: u32) -> Option<u8> {
        Some(address.to_le_bytes()[0])
    }
}

#[test]
fn sh2_trace_withdraws_discovery_and_keeps_missing_words_unavailable() {
    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    let event = Sh2TraceEvent {
        master: 3,
        at: 12,
        pc: 0x0600_0040,
        slot_target: None,
        kind: Sh2TraceKind::Instruction { word: None },
    };
    assert!(!debug.exec.obs.wants_sh2_trace(3));
    debug
        .set_trace_logging(Some(TraceConfig::for_cpus(SH_TRACE[0])), trace_cpus(&CPUS))
        .unwrap();
    let obs = &mut debug.exec.obs;
    assert!(obs.wants_sh2_trace(3));
    assert!(!obs.wants_sh2_trace(4));
    let entry = obs.mark();
    for _ in 0..=EVENT_LIMIT {
        obs.sh2_trace(event);
    }
    assert_eq!(obs.trace.as_ref().unwrap().lost.count, 1);
    obs.rewind(&entry);
    obs.sh2_trace(event);
    let at_cut = obs.mark();
    obs.sh2_trace(event);
    obs.rewind(&at_cut);
    debug.commit_trace(&Joint::md(12));
    assert!(debug.sh2_trace().unwrap().events.is_empty());
    assert!(debug.trace_log().entries.is_empty());
    debug.commit_trace(&Joint::md(13));
    let view = debug.sh2_trace().unwrap();
    assert_eq!(view.dropped, 0);
    assert_eq!(view.events.len(), 1);
    assert_eq!(view.events[0], event);
    let log = debug.trace_log();
    assert_eq!(log.entries.len(), 1);
    assert_eq!(log.entries[0].pc, event.pc);
    assert!(log.entries[0].instruction_bytes().is_empty());
    debug.reset_timeline();
    assert!(debug.sh2_trace().unwrap().events.is_empty());
}

#[test]
fn live_clear_keeps_peer_lead_but_timeline_reset_discards_it() {
    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    debug
        .set_trace_logging(
            Some(TraceConfig::for_cpus(trace_cpus(&CPUS))),
            trace_cpus(&CPUS),
        )
        .unwrap();
    let event = Sh2TraceEvent {
        master: 4,
        at: 21,
        pc: 0x82,
        slot_target: Some(0x90),
        kind: Sh2TraceKind::Instruction { word: Some(0x6010) },
    };
    let operand = Sh2TraceEvent {
        kind: Sh2TraceKind::Operand {
            address: 0x0600_0105,
            size: Size::Byte,
            kind: CycleKind::Read,
            data: 0x5a,
        },
        ..event
    };
    debug.exec.obs.sh2_trace(Sh2TraceEvent { at: 14, ..event });
    debug.exec.obs.sh2_trace(event);
    debug.exec.obs.sh2_trace(operand);
    debug.commit_trace(&Joint::md(21));
    assert_eq!(debug.trace_log().entries.len(), 1);
    debug.clear_trace().unwrap();
    assert!(debug.trace_log().entries.is_empty());
    assert!(debug.sh2_trace().unwrap().events.is_empty());
    debug.commit_trace(&Joint::md(22));
    debug.commit_trace(&Joint::md(23));
    assert_eq!(debug.trace_log().entries.len(), 1);
    assert_eq!(
        debug.trace_log().entries[0].instruction_bytes(),
        &[0x60, 0x10]
    );
    assert!(
        debug
            .sh2_trace()
            .unwrap()
            .events
            .iter()
            .copied()
            .eq([event, operand])
    );

    for _ in 0..=EVENT_LIMIT {
        debug.exec.obs.sh2_trace(Sh2TraceEvent { at: 28, ..event });
    }
    debug.commit_trace(&Joint::md(28));
    assert_eq!(debug.sh2_trace().unwrap().dropped, 0);
    debug.reset_timeline();
    debug.commit_trace(&Joint::md(29));
    assert_eq!(debug.sh2_trace().unwrap().dropped, 0);
    assert!(debug.sh2_trace().unwrap().events.is_empty());
    assert!(debug.trace_log().entries.is_empty());
}

#[cfg(test)]
fn starts(log: &TraceLogView) -> Vec<(u32, u64, u32)> {
    log.entries
        .iter()
        .map(|entry| (entry.source.0, entry.cut.edge, entry.pc))
        .collect()
}

#[test]
fn five_sources_commit_in_exact_order_up_to_a_fractional_cut() {
    use alloc::vec;

    const ALL: TraceCpuMask = TraceCpuMask::from_bits(0b111_0011);
    let mut debug = MarsDebugger::<top_core::S32xCdMachine, true>::default();
    debug
        .set_trace_logging(Some(TraceConfig::for_cpus(ALL)), ALL)
        .unwrap();
    let insn = |master, at, pc| ProbeEvent::Insn { master, pc, at };
    let sh = |master, at| Sh2TraceEvent {
        master,
        at,
        pc: 0x0600_0000 + u32::from(master),
        slot_target: None,
        kind: Sh2TraceKind::Instruction { word: Some(9) },
    };
    let obs = &mut debug.exec.obs;
    // CD edges 5, 7 and 9 are MD ticks 7.5, 10.5 and 13.5.
    for (at, pc) in [(5, 0x10), (7, 0x12), (9, 0x14)] {
        let _ = obs.probe(&insn(7, at, pc), false);
    }
    for at in [13, 10, 8, 7] {
        obs.sh2_trace(sh(4, at));
        obs.sh2_trace(sh(3, at));
    }
    for at in [8, 10, 13] {
        let _ = obs.probe(&insn(1, at, 0x40), false);
        let _ = obs.probe(&insn(0, at, 0xff00_0200), false);
    }
    // CD edge 7 is the exclusive cut, although it rounds up to tick 11.
    debug.commit_trace(&Joint(Time {
        domain: top_host_api::DomainId::Cd,
        edge: 7,
    }));
    let ids = [M68K, Z80, SH_MASTER, SH_SLAVE, crate::SUB_68K].map(|source| source.0);
    let [main, sound, master, slave, sub] = ids;
    let at = |edge| {
        [
            (main, edge, 0x200),
            (sound, edge, 0x40),
            (master, edge, 0x0600_0003),
            (slave, edge, 0x0600_0004),
        ]
    };
    let mut expected = Vec::from(&at(7)[2..]);
    expected.push((sub, 8, 0x10)); // Tick 7.5, before the others of tick 8.
    expected.extend(at(8));
    expected.extend(at(10));
    assert_eq!(starts(&debug.trace_log()), expected);

    debug.clear_trace().unwrap();
    debug.commit_trace(&Joint::md(20));
    let mut suffix = vec![(sub, 11, 0x12)];
    suffix.extend(at(13));
    suffix.push((sub, 14, 0x14));
    assert_eq!(starts(&debug.trace_log()), suffix);
}

#[test]
fn a_rewound_pass_leaves_no_instruction_or_bytes_behind() {
    let cpus = trace_cpus(&CART_CPUS);
    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    debug
        .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::M68K)), cpus)
        .unwrap();
    let insn = |master, at, pc| ProbeEvent::Insn { master, pc, at };
    let obs = &mut debug.exec.obs;
    let _ = obs.probe(&insn(0, 10, 0x200), false);
    obs.md_bytes(0, 0x200, &[0x33, 0xfc]); // MOVE.W #imm,(xxx).L
    obs.md_bytes(0, 0x202, &[0x12, 0x34]);
    let mark = obs.mark();
    // Only the discarded pass sees these words, the end and the next start.
    obs.md_bytes(0, 0x204, &[0xde, 0xad]);
    let _ = obs.probe(&ProbeEvent::InsnEnd { master: 0, at: 30 }, false);
    let _ = obs.probe(&insn(0, 30, 0x208), false);
    obs.rewind(&mark);
    let _ = obs.probe(&insn(1, 12, 0x40), false); // Not selected.
    obs.md_bytes(1, 0x40, &[0]);
    obs.md_bytes(0, 0x204, &[0x00, 0xff]);
    // The next instruction starts at the cut and belongs to the next commit.
    let cut = 30;
    debug.commit_trace(&Joint::md(cut));
    let obs = &mut debug.exec.obs;
    obs.md_bytes(0, 0x206, &[0xbe, 0xef]); // Already published.
    let _ = obs.probe(&insn(0, cut, 0x208), false);
    obs.md_bytes(0, 0x208, &[0x60, 0xfe]);
    obs.md_bytes(0, 0x20a, &[0x4e, 0x71]); // Lookahead past the branch.
    debug.commit_trace(&Joint::md(cut));
    let log = debug.trace_log();
    assert_eq!(starts(&log), [(M68K.0, 10, 0x200)]);
    assert_eq!(
        log.entries[0].instruction_bytes(),
        [0x33, 0xfc, 0x12, 0x34, 0x00, 0xff, 0x06, 0x07]
    );
    assert!(matches!(debug.sh2_trace(), Err(DebugError::Unavailable)));
    debug.commit_trace(&Joint::md(cut + 1));
    let log = debug.trace_log();
    assert_eq!(starts(&log)[1..], [(M68K.0, cut, 0x208)]);
    assert_eq!(log.entries[1].instruction_bytes(), [0x60, 0xfe]);

    let _ = debug.exec.obs.probe(&insn(0, 40, 0x208), false);
    debug.reset_timeline();
    debug.commit_trace(&Joint::md(50));
    assert!(debug.trace_log().entries.is_empty());
}

#[test]
fn code_in_the_framebuffer_keeps_the_page_that_answered_its_fetch() {
    use top_core::{
        CycleStatus,
        observe::{CycleReq, MdCartByte, MdOrigin, mars::PAGE},
    };

    let cpus = trace_cpus(&CART_CPUS);
    let mut debug = MarsDebugger::<top_core::S32xMachine>::default();
    debug
        .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::M68K)), cpus)
        .unwrap();
    let obs = &mut debug.exec.obs;
    let sample = |page: usize, offset| {
        [
            MdCartByte::Storage(PAGE[page], offset),
            MdCartByte::Storage(PAGE[page], offset + 1),
        ]
    };
    // The opcode and its lookahead word, as the host and the adapter see them.
    for (seq, offset) in [(1, 0), (2, 2)] {
        let req = CycleReq {
            addr: 0x84_0000 + offset,
            size: Size::Word,
            kind: CycleKind::Fetch,
            seq,
            ..CycleReq::default()
        };
        obs.mars_video(&req, sample(1, offset));
        // A discarded pass saw the other page.
        let mark = obs.mark();
        obs.mars_video(&req, sample(0, offset));
        obs.rewind(&mark);
        obs.md_origin(MdOrigin::Cartridge {
            req,
            at: u64::from(seq),
            data: 0x4e71,
            status: CycleStatus::Ok,
            lanes: [MdCartByte::Unbacked; 2],
        });
    }
    let start = ProbeEvent::Insn {
        master: 0,
        pc: 0x84_0000,
        at: 10,
    };
    let _ = obs.probe(&start, false);
    obs.md_origin(MdOrigin::MainByte { at: 10 });
    obs.md_bytes(0, 0x84_0000, &[0x4e, 0x71]);
    debug.commit_trace(&Joint::md(20));

    let log = debug.trace_log();
    assert_eq!(starts(&log), [(M68K.0, 10, 0x84_0000)]);
    let board = top_probe::md::Board {
        cd: false,
        mars: true,
    };
    let byte = debug
        .trace
        .as_ref()
        .and_then(|trace| trace.md_byte(log.entries[0].seq, board))
        .unwrap();
    assert_eq!((byte.store.0, byte.offset), (PAGE[1].0, 0));
}
