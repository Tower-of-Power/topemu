// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` debugger session: the `R3000A` and `GTE` registers, code
//! disassembly, memories, breakpoints, watchpoints, steps and bounded
//! instruction, kernel call, TTY and CD traces. VRAM, sound RAM and
//! CD sector views borrow storage directly without accessing device ports.
//!
//! - **Addresses.** The first address space is the 32-bit processor bus.
//!   Breakpoints, `RunTo` and bus watchpoints compare addresses through
//!   [`top_core::psx::debug::storage_address`], so a rule installed in one
//!   segment (`KUSEG`, `KSEG0` or `KSEG1`) or main-RAM mirror matches accesses
//!   through every other segment and mirror. The other spaces are physical
//!   memories counted from zero; watchpoints on `Main RAM`, `Scratchpad` and
//!   `Firmware ROM` match CPU bus accesses that resolve into those memories,
//!   while `Video RAM` and `Sound RAM` are not directly on the CPU bus and
//!   refuse access rules.
//! - **Reads** of a view show what storage holds without side effects
//!   (`Board::peek` / `Board::memory`). Bus addresses that reach a device or
//!   nothing read as zero.
//! - **Breakpoints** stop before the instruction executes. **Watchpoints**
//!   stop behind the instruction (`top_core::psx::debug`), one tick after its
//!   start; `Pre` phase, `Execute` watchpoints, conditions, hit counts and
//!   non-stop actions are refused. Instruction fetches, isolated-cache
//!   accesses, cache-control accesses, bus-error cycles and DMA transfers make
//!   no watch event (`top_core::psx::debug`).
//! - **Steps.** `Instruction` steps one processor instruction or interrupt
//!   entry. `Over` follows calls (`is_call`: linking branches, `SYSCALL`,
//!   `BREAK`) until the call level returns to zero; any other instruction (even
//!   a load that faults) steps one instruction and stops in the handler if it
//!   trapped. `Out` runs until the call level drops below zero. `RunTo` stops
//!   before an instruction matching the target's `storage_address`. `Line`
//!   advances to the next raster line; `Field` runs to the end of the current
//!   field. Unreached steps expire after [`STEP_FIELDS`] completed fields.
//! - **Trace.** Opt-in bounded instruction trace over the `EXECUTED` stream,
//!   retaining little-endian instruction words without affecting emulation or
//!   leaking speculative or rewound passes. Per-instruction register snapshots
//!   (`capture_registers`) are unsupported.
//! - **Kernel calls.** The observer requests entry registers only at the
//!   three firmware vectors. It records the register sample after execution,
//!   never predicts a call at a breakpoint or substitutes a host operation.
//! - **TTY.** The machine samples console arguments at the same vectors.
//!   The bounded call history follows the retained pass independently of
//!   the kernel log. See [`top_core::psx::debug::tty`] for the interface.
//! - **Cards.** The directory, icons and export blocks use the inserted
//!   card at this cut, including writes still awaiting host confirmation.
//!   See [`top_core::psx::card_files`] for format and integrity rules.
//! - **Edits** reach writable storage (`Main RAM`, `Scratchpad`, `Video RAM`,
//!   `Sound RAM`, and writable regions of the `Processor bus`) and the editable
//!   processor registers (`at`..`ra`, `hi`, `lo`, `pc`, `sr`, `cause`),
//!   validated atomically before writing.
//! - **Homebrew.** A program load replaces the instruction stream and trace
//!   history at the same cut. A symbol-only import leaves both intact.
//!   See the map and alias rules in [`super::symbols`].
//!
//! A stop inside a field preserves the lines and audio captured so far, and
//! the next run continues the same field.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    string::{String, ToString},
    vec::Vec,
};
use core::ops::RangeInclusive;

use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, Size,
    Slot, System, TableKind, Time,
    av::{self, FrameSink, Retain},
    psx::{
        Machine, Psx, PsxExt, RAM_LEN, RAM_WINDOW, SCRATCHPAD_BASE, SCRATCHPAD_LEN, card_files,
        debug::{
            CPU as MASTER, CdEvent, Disassembly, ENTRY_REGISTERS, EXECUTED, FLOW, InstructionWord,
            REGISTER_NAMES, Register as CoreRegister, Sinks, Space, TtyWrite, is_call, mode2,
            storage, storage_address,
        },
    },
    run::StopWorkspace,
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, DebugCpu,
    DebugError, DebugStop, ListingLine, Location, MAX_TRACE_BYTES, MAX_TRACE_CAPACITY,
    PSX_MAX_TTY_CALLS, Probe, PsxAdsrPhase, PsxCardDirectory, PsxCardFile, PsxCdEvent, PsxCdTrace,
    PsxCop0View, PsxCpuView, PsxDelaySlot, PsxGteView, PsxKernelCall, PsxKernelTable,
    PsxKernelTrace, PsxLoadDelayView, PsxProbeExt, PsxSectorView, PsxSoundRam, PsxSpuView,
    PsxTexturePage, PsxTrace, PsxTtyTrace, PsxTtyWrite, PsxVoiceView, PsxVramView, PsxXaSubheader,
    Register, RegisterFlag, RegisterPoke, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId,
    RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, StopReason,
    TraceConfig, TraceCpuMask, TraceEntry, TraceLogView,
};

use super::{PsxSession, symbols::Symbols};
use crate::{
    Pcm,
    debug::STEP_FIELDS,
    system::{cd_outcome, stopped},
};

const CPU: SourceId = SourceId(MASTER as u32);
const MAX_HITS: usize = 128;
/// Headroom kept by a pass-local trace ring so a short `Pass::Ties` rollback
/// never loses an entry.
const PASS_HEADROOM: usize = 64;
/// Byte lanes of a 32-bit word.
const WORD_LANES: u8 = 0x0f;
/// Size of the 32-bit processor address space in bytes.
const BUS_BYTES: u64 = 1 << 32;
/// Mapped physical bus address ranges in the three bus segments (`KUSEG`, `KSEG0`, `KSEG1`).
const PHYSICAL_LIMIT: u32 = 0x2000_0000;
const KSEG0_BASE: u32 = 0x8000_0000;
const KSEG1_BASE: u32 = 0xa000_0000;

/// Trace CPU mask selecting the `R3000A` processor (`Probe::trace_cpu_choices`
/// pairs bit 4 with `CPUS[0]`).
const R3000_TRACE: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);

pub(super) const BUS: AddressSpace = AddressSpace(0);
const RAM: AddressSpace = AddressSpace(1);
const SCRATCHPAD: AddressSpace = AddressSpace(2);
const FIRMWARE: AddressSpace = AddressSpace(3);
const VIDEO: AddressSpace = AddressSpace(4);
const SOUND: AddressSpace = AddressSpace(5);

const CPUS: &[DebugCpu] = &[DebugCpu {
    source: CPU,
    name: "R3000A",
    address_digits: 8,
    space: BUS,
    ram_start: KSEG0_BASE,
}];

const SPACES: &[(AddressSpace, &str)] = &[
    (BUS, "Processor bus"),
    (RAM, "Main RAM"),
    (SCRATCHPAD, "Scratchpad"),
    (FIRMWARE, "Firmware ROM"),
    (VIDEO, "Video RAM"),
    (SOUND, "Sound RAM"),
];

const EDITABLE_SPACES: [AddressSpace; 5] = [BUS, RAM, SCRATCHPAD, VIDEO, SOUND];

/// Defined coprocessor 0 registers shown by [`Probe::registers`].
const COP0_REGISTERS: [(u8, &str); 11] = [
    (12, "sr"),
    (13, "cause"),
    (14, "epc"),
    (8, "badvaddr"),
    (15, "prid"),
    (3, "bpc"),
    (5, "bda"),
    (6, "tar"),
    (7, "dcic"),
    (9, "bdam"),
    (11, "bpcm"),
];

/// Named bits of `SR` (COP0 register 12), most significant bit first.
const SR_FLAGS: &[RegisterFlag] = &[
    RegisterFlag {
        name: "CU2",
        bit: 30,
    },
    RegisterFlag {
        name: "CU0",
        bit: 28,
    },
    RegisterFlag {
        name: "BEV",
        bit: 22,
    },
    RegisterFlag {
        name: "IsC",
        bit: 16,
    },
    RegisterFlag {
        name: "IM2",
        bit: 10,
    },
    RegisterFlag {
        name: "IM1",
        bit: 9,
    },
    RegisterFlag {
        name: "IM0",
        bit: 8,
    },
    RegisterFlag {
        name: "KUo",
        bit: 5,
    },
    RegisterFlag {
        name: "IEo",
        bit: 4,
    },
    RegisterFlag {
        name: "KUp",
        bit: 3,
    },
    RegisterFlag {
        name: "IEp",
        bit: 2,
    },
    RegisterFlag {
        name: "KUc",
        bit: 1,
    },
    RegisterFlag {
        name: "IEc",
        bit: 0,
    },
];

/// Named bits of `CAUSE` (COP0 register 13), most significant bit first.
const CAUSE_FLAGS: &[RegisterFlag] = &[
    RegisterFlag {
        name: "BD",
        bit: 31,
    },
    RegisterFlag {
        name: "BT",
        bit: 30,
    },
    RegisterFlag {
        name: "IP2",
        bit: 10,
    },
    RegisterFlag {
        name: "IP1",
        bit: 9,
    },
    RegisterFlag {
        name: "IP0",
        bit: 8,
    },
];

const fn check_cpu(master: SourceId) -> Result<(), DebugError> {
    if master.0 == CPU.0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

/// Maps a debugger [`AddressSpace`] to its backing [`Space`] when it names one.
const fn storage_space(space: AddressSpace) -> Option<Space> {
    match space {
        RAM => Some(Space::Ram),
        SCRATCHPAD => Some(Space::Scratchpad),
        FIRMWARE => Some(Space::Firmware),
        VIDEO => Some(Space::Video),
        SOUND => Some(Space::Sound),
        _ => None,
    }
}

/// An address space that CPU bus watchpoints can target.
#[derive(Clone, Copy)]
enum WatchWindow {
    Bus,
    Memory { space: Space, len: u64 },
}

impl WatchWindow {
    fn new(machine: &Machine, space: AddressSpace) -> Result<Self, DebugError> {
        match space {
            BUS => Ok(Self::Bus),
            RAM | SCRATCHPAD | FIRMWARE => {
                let backing = storage_space(space).ok_or(DebugError::InvalidTarget)?;
                Ok(Self::Memory {
                    space: backing,
                    len: machine.board().memory(backing).len() as u64,
                })
            }
            VIDEO | SOUND => Err(DebugError::Unsupported),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    const fn len(self) -> u64 {
        match self {
            Self::Bus => BUS_BYTES,
            Self::Memory { len, .. } => len,
        }
    }

    /// Whether `wanted` contains at least one CPU-mapped bus address.
    fn has_mapped_address(self, wanted: &RangeInclusive<u64>) -> bool {
        match self {
            Self::Memory { .. } => true,
            Self::Bus => {
                let start = *wanted.start();
                let end = *wanted.end();
                let overlaps = |lo: u32, hi: u32| start <= u64::from(hi) && end >= u64::from(lo);
                overlaps(0, PHYSICAL_LIMIT - 1)
                    || overlaps(KSEG0_BASE, KSEG0_BASE + PHYSICAL_LIMIT - 1)
                    // `KSEG1` maps everything below `PHYSICAL_LIMIT` except the scratchpad.
                    || overlaps(KSEG1_BASE, KSEG1_BASE + SCRATCHPAD_BASE - 1)
                    || overlaps(
                        KSEG1_BASE + SCRATCHPAD_BASE + SCRATCHPAD_LEN,
                        KSEG1_BASE + PHYSICAL_LIMIT - 1,
                    )
            }
        }
    }

    /// Whether a byte accessed at virtual address `address` falls inside
    /// `wanted`, folding segments and RAM mirrors via `storage_address`.
    fn covers(self, wanted: &RangeInclusive<u64>, address: u32) -> bool {
        match self {
            Self::Bus => {
                let Some(phys) = storage_address(address) else {
                    return false;
                };
                bus_range_covers(*wanted.start(), *wanted.end(), phys)
            }
            Self::Memory { space, .. } => storage(address)
                .is_some_and(|(at, offset)| at == space && wanted.contains(&u64::from(offset))),
        }
    }

    /// Address reported in [`StopDetail::Access`] for a matched access.
    fn reported_address(self, addr: u32, bytes: u32) -> u64 {
        match self {
            Self::Bus => u64::from(addr),
            Self::Memory { space, .. } => (0..bytes)
                .find_map(|byte| {
                    let (at, offset) = storage(addr.wrapping_add(byte))?;
                    (at == space).then_some(u64::from(offset))
                })
                .unwrap_or_else(|| u64::from(addr)),
        }
    }
}

/// Whether the virtual bus range `start..=end` reaches `phys` (as returned by
/// [`storage_address`]) through any mapped segment or main-RAM mirror.
fn bus_range_covers(start: u64, end: u64, phys: u32) -> bool {
    if phys < RAM_LEN {
        for base in [0u32, KSEG0_BASE, KSEG1_BASE] {
            let window_start = u64::from(base);
            let window_end = u64::from(base + RAM_WINDOW - 1);
            let lo = start.max(window_start);
            let hi = end.min(window_end);
            if lo > hi {
                continue;
            }
            if hi - lo >= u64::from(RAM_LEN - 1) {
                return true;
            }
            let mask = u64::from(RAM_LEN - 1);
            let start_offset = u32::try_from(lo & mask).unwrap_or(0);
            let end_offset = u32::try_from(hi & mask).unwrap_or(0);
            if start_offset <= end_offset {
                if (start_offset..=end_offset).contains(&phys) {
                    return true;
                }
            } else if phys >= start_offset || phys <= end_offset {
                return true;
            }
        }
        return false;
    }
    let in_range = |vaddr: u32| (start..=end).contains(&u64::from(vaddr));
    let is_scratchpad = phys.wrapping_sub(SCRATCHPAD_BASE) < SCRATCHPAD_LEN;
    in_range(phys) || in_range(KSEG0_BASE | phys) || (!is_scratchpad && in_range(KSEG1_BASE | phys))
}

/// What a rule waits for.
#[derive(Clone)]
enum Trigger {
    /// Physical execution address from [`storage_address`].
    Pc(u32),
    Access(WatchWindow, AccessFilter),
}

impl Trigger {
    /// Parses a rule into its trigger and whether it disables itself on hit.
    fn new(machine: &Machine, rule: &Rule) -> Result<(Self, bool), DebugError> {
        check_cpu(rule.source)?;
        let plain = RuleOptions::default();
        let (trigger, options) = match &rule.selector {
            RuleSelector::Instruction { pc } => (Self::pc(*pc)?, &plain),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Self::pc(*pc)?, options),
            RuleSelector::ConditionalAccess { access, options } => {
                (Self::access(machine, access)?, options)
            }
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action: RuleAction::Stop,
            } => (
                Self::access(
                    machine,
                    &AccessFilter {
                        space: *space,
                        addresses: addresses.clone(),
                        kind: *kind,
                        lanes: *lanes,
                        phase: *phase,
                        value: *value,
                        status: *status,
                    },
                )?,
                &plain,
            ),
            _ => return Err(DebugError::Unsupported),
        };
        if options.condition.is_some()
            || options.every.is_some()
            || options.action != RuleAction::Stop
        {
            return Err(DebugError::Unsupported);
        }
        Ok((trigger, options.once))
    }

    fn pc(pc: u32) -> Result<Self, DebugError> {
        if pc & 3 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        storage_address(pc)
            .map(Self::Pc)
            .ok_or(DebugError::InvalidTarget)
    }

    fn access(machine: &Machine, filter: &AccessFilter) -> Result<Self, DebugError> {
        let AccessSpace::Architectural(space) = filter.space else {
            return Err(DebugError::Unsupported);
        };
        let window = WatchWindow::new(machine, space)?;
        let start = *filter.addresses.start();
        let end = *filter.addresses.end();
        if start > end
            || end >= window.len()
            || filter.lanes > WORD_LANES
            || filter
                .value
                .is_some_and(|value| value > u64::from(u32::MAX))
            || !window.has_mapped_address(&filter.addresses)
        {
            return Err(DebugError::InvalidTarget);
        }
        if filter.status.is_some()
            || filter.kind == AccessKind::Execute
            || filter.phase != AccessPhase::Post
        {
            return Err(DebugError::Unsupported);
        }
        Ok(Self::Access(window, filter.clone()))
    }

    fn matches(&self, event: &ProbeEvent) -> Option<StopDetail> {
        match (self, *event) {
            (Self::Pc(want), ProbeEvent::Insn { pc, .. }) if storage_address(pc) == Some(*want) => {
                Some(StopDetail::Instruction { pc })
            }
            (
                Self::Access(window, filter),
                ProbeEvent::After {
                    addr,
                    size,
                    data,
                    kind,
                    ..
                },
            ) => {
                let kind = match kind {
                    CycleKind::Read => AccessKind::Read,
                    CycleKind::Write => AccessKind::Write,
                    _ => return None,
                };
                let (bytes, lanes) = match size {
                    Size::Byte => (1u32, 1u8 << (addr & 3)),
                    Size::Word => (2u32, 0x03u8 << (addr & 2)),
                    Size::Long => (4u32, WORD_LANES),
                };
                let value = u64::from(data);
                (kind == filter.kind
                    && (filter.lanes == 0 || filter.lanes & lanes != 0)
                    && filter.value.is_none_or(|want| want == value)
                    && (0..bytes)
                        .any(|byte| window.covers(&filter.addresses, addr.wrapping_add(byte))))
                .then(|| StopDetail::Access {
                    space: filter.space,
                    address: window.reported_address(addr, bytes),
                    kind,
                    lanes,
                    phase: AccessPhase::Post,
                    value: Some(value),
                    status: None,
                })
            }
            _ => None,
        }
    }
}

struct Armed {
    original: Rule,
    trigger: Trigger,
    once: bool,
    status: RuleStatus,
}

#[derive(Clone, Copy)]
enum Goal {
    /// The next instruction or interrupt entry completes.
    Boundary,
    /// An instruction starts whose [`storage_address`] matches.
    AtPc(u32),
    /// An instruction starts at this call level or shallower.
    Level(i32),
    /// A known tick (for `StepUnit::Line`).
    Tick(Time),
    /// The end of the current field (`StepUnit::Field`).
    Field,
}

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    goal: Goal,
    fields: u8,
}

impl Step {
    const fn stop(self, at: Time, detail: StopDetail) -> DebugStop {
        DebugStop {
            source: CPU,
            at,
            occurrence: 0,
            rule_id: self.id,
            pending: false,
            detail,
            location: None,
            activity: None,
        }
    }

    const fn needs_observer(self) -> bool {
        matches!(self.goal, Goal::Boundary | Goal::AtPc(_) | Goal::Level(_))
    }
}

/// Pass-local bounded trace ring that supports exact rollback across
/// stoppable discovery and tie-check rewinds.
#[derive(Default)]
struct PassTrace {
    entries: VecDeque<(u64, u32, u32)>,
    capacity: usize,
    recorded: u64,
    dropped: u64,
}

#[derive(Clone, Copy, Default)]
struct PassTraceMark {
    recorded: u64,
    dropped: u64,
}

impl PassTrace {
    fn reset(&mut self, capacity: usize) {
        self.entries.clear();
        self.capacity = capacity;
        self.recorded = 0;
        self.dropped = 0;
    }

    fn record(&mut self, at: u64, pc: u32, word: u32) {
        if self.capacity == 0 {
            return;
        }
        self.recorded = self.recorded.saturating_add(1);
        let limit = self.capacity.saturating_add(PASS_HEADROOM);
        if self.entries.len() == limit {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back((at, pc, word));
    }

    fn settle(&mut self) {
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    fn mark(&mut self) -> PassTraceMark {
        if self.recorded == 0 {
            return PassTraceMark::default();
        }
        self.settle();
        PassTraceMark {
            recorded: self.recorded,
            dropped: self.dropped,
        }
    }

    fn rewind(&mut self, mark: PassTraceMark) {
        if mark.recorded == 0 {
            self.entries.clear();
            self.recorded = 0;
            self.dropped = 0;
            return;
        }
        let added = self.recorded.saturating_sub(mark.recorded);
        for _ in 0..added.min(self.entries.len() as u64) {
            self.entries.pop_back();
        }
        self.recorded = mark.recorded;
        self.dropped = mark.dropped;
    }
}

/// Retained bounded instruction trace ring.
struct TraceRing {
    config: TraceConfig,
    entries: VecDeque<TraceEntry>,
    total_recorded: u64,
    dropped: u64,
    epoch: u64,
    next_seq: u64,
}

impl TraceRing {
    const fn new(config: TraceConfig, epoch: u64, next_seq: u64) -> Self {
        Self {
            config,
            entries: VecDeque::new(),
            total_recorded: 0,
            dropped: 0,
            epoch,
            next_seq,
        }
    }

    fn reconfigure(&mut self, config: TraceConfig, new_epoch: u64) -> bool {
        if self.config == config {
            return false;
        }
        self.config = config;
        self.entries.clear();
        if self.entries.capacity() > config.capacity {
            self.entries.shrink_to(config.capacity);
        }
        self.total_recorded = 0;
        self.dropped = 0;
        self.epoch = new_epoch;
        true
    }

    fn clear(&mut self, new_epoch: u64) {
        self.entries.clear();
        self.total_recorded = 0;
        self.dropped = 0;
        self.epoch = new_epoch;
    }

    fn view(&self) -> TraceLogView {
        TraceLogView {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            config: Some(self.config),
            entries: self.entries.iter().copied().collect(),
            total_recorded: self.total_recorded,
            dropped: self.dropped,
            epoch: self.epoch,
        }
    }

    fn commit(&mut self, pass: &mut PassTrace) {
        if pass.recorded == 0 {
            return;
        }
        pass.settle();
        let kept = pass.entries.len();
        let cap = self.config.capacity;
        let room = cap.saturating_sub(kept);
        let evicted = self.entries.len().saturating_sub(room);
        self.entries.drain(..evicted);
        let mut seq = self.next_seq.wrapping_add(pass.dropped);
        for (at, pc, word) in pass.entries.drain(..) {
            let mut bytes = [0u8; MAX_TRACE_BYTES];
            bytes[..4].copy_from_slice(&word.to_le_bytes());
            self.entries.push_back(TraceEntry {
                context: None,
                seq,
                cut: Time::psx(at),
                source: CPU,
                pc,
                bank: None,
                bytes,
                len: 4,
                registers: None,
                snes: None,
            });
            seq = seq.wrapping_add(1);
        }
        self.next_seq = self.next_seq.wrapping_add(pass.recorded);
        self.total_recorded = self.total_recorded.saturating_add(pass.recorded);
        self.dropped = self
            .dropped
            .saturating_add(pass.dropped)
            .saturating_add(evicted as u64);
        pass.recorded = 0;
        pass.dropped = 0;
    }
}

fn kernel_table(pc: u32) -> Option<PsxKernelTable> {
    match storage_address(pc)? {
        0xa0 => Some(PsxKernelTable::A0),
        0xb0 => Some(PsxKernelTable::B0),
        0xc0 => Some(PsxKernelTable::C0),
        _ => None,
    }
}

/// One bounded ring for the published history and one for the current pass.
/// Only the latter is checkpointed. Discovery starts empty, and a tie pass
/// can roll back even an eviction from a full ring of one.
#[derive(Clone)]
struct EventRing<T> {
    capacity: usize,
    entries: VecDeque<T>,
    total: u64,
}

impl<T> Default for EventRing<T> {
    fn default() -> Self {
        Self {
            capacity: 0,
            entries: VecDeque::new(),
            total: 0,
        }
    }
}

impl<T: Clone> EventRing<T> {
    fn reset(&mut self, capacity: usize) {
        self.total = 0;
        self.entries.clear();
        if capacity < self.capacity {
            self.entries.shrink_to(capacity);
        }
        self.capacity = capacity;
    }

    fn record(&mut self, event: T) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(event);
        self.total = self.total.saturating_add(1);
    }

    fn commit(&mut self, pass: &mut Self) {
        let room = self.capacity.saturating_sub(pass.entries.len());
        let evicted = self.entries.len().saturating_sub(room);
        self.entries.drain(..evicted);
        self.entries.append(&mut pass.entries);
        self.total = self.total.saturating_add(core::mem::take(&mut pass.total));
    }

    fn view(&self, epoch: u64) -> Option<PsxTrace<T>> {
        (self.capacity != 0).then(|| PsxTrace {
            capacity: self.capacity,
            entries: self.entries.iter().cloned().collect(),
            total_recorded: self.total,
            dropped: self.total.saturating_sub(self.entries.len() as u64),
            epoch,
        })
    }
}

pub(super) struct ObserverMark {
    level: i32,
    first_at: Option<u64>,
    trace: PassTraceMark,
    kernel: EventRing<PsxKernelCall>,
    tty: EventRing<PsxTtyWrite>,
    cd: EventRing<PsxCdEvent>,
    registers: [u32; 6],
}

#[derive(Default)]
pub(super) struct PsxObserver {
    rules: BTreeMap<RuleId, Armed>,
    step: Option<Step>,
    /// Calls since the step began, less returns.
    level: i32,
    /// Tick of the first `InsnEnd` seen after the current step was armed.
    /// Events strictly after this tick belong to later instructions.
    first_at: Option<u64>,
    /// Pass-local trace entries collected when tracing is enabled.
    pass_trace: PassTrace,
    kernel: EventRing<PsxKernelCall>,
    tty: EventRing<PsxTtyWrite>,
    cd: EventRing<PsxCdEvent>,
    registers: [u32; 6],
}

fn cd_entry(event: &CdEvent) -> PsxCdEvent {
    match event {
        CdEvent::Command(at, request) => PsxCdEvent::Command {
            at: *at,
            number: request.number,
            parameters: request.parameters().to_vec(),
        },
        CdEvent::Interrupt(at, snapshot) => {
            let (kind, response) = snapshot.response();
            PsxCdEvent::Interrupt {
                at: *at,
                kind,
                response: response.to_vec(),
            }
        }
    }
}

impl PsxObserver {
    fn record_tty(&mut self, write: TtyWrite) {
        self.tty.record(PsxTtyWrite {
            at: write.at,
            pc: write.pc,
            selector: write.selector,
            bytes: write.bytes,
            truncated: write.truncated,
        });
    }

    fn record_cd(&mut self, event: &CdEvent) {
        self.cd.record(cd_entry(event));
    }

    /// Whether a run needs stoppable execution.
    fn stopping(&self) -> bool {
        self.step.is_some_and(Step::needs_observer)
            || self.rules.values().any(|rule| !rule.status.disabled)
    }

    /// Whether a run needs observation at all (stops or trace).
    fn observing(&self) -> bool {
        self.stopping()
            || self.pass_trace.capacity > 0
            || self.kernel.capacity > 0
            || self.tty.capacity > 0
            || self.cd.capacity > 0
    }
}

impl Observer for PsxObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        (self.kernel.capacity != 0 || self.tty.capacity != 0)
            && master == MASTER
            && kernel_table(pc).is_some()
    }

    /// The kernel drops matches that the last stop already reported.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        match *event {
            ProbeEvent::After {
                addr: FLOW, data, ..
            } => {
                let change = if data == 0 { -1 } else { 1 };
                self.level = self.level.saturating_add(change);
                return Flow::Continue;
            }
            ProbeEvent::After {
                addr: EXECUTED,
                pc: Some(pc),
                data,
                at,
                ..
            } => {
                self.pass_trace.record(at, pc, data);
                return Flow::Continue;
            }
            ProbeEvent::After {
                addr,
                pc: Some(pc),
                data,
                at,
                kind: CycleKind::Fetch,
                ..
            } => {
                if let Some(index) = ENTRY_REGISTERS.iter().position(|&slot| slot == addr) {
                    self.registers[index] = data;
                    if index == ENTRY_REGISTERS.len() - 1
                        && let Some(table) = kernel_table(pc)
                    {
                        let [a0, a1, a2, a3, return_pc, selector] = self.registers;
                        self.kernel.record(PsxKernelCall {
                            at: Time::psx(at),
                            pc,
                            table,
                            selector,
                            arguments: [a0, a1, a2, a3],
                            return_pc,
                        });
                    }
                }
                return Flow::Continue;
            }
            ProbeEvent::InsnEnd { at, .. } if self.step.is_some() && self.first_at.is_none() => {
                self.first_at = Some(at);
            }
            _ => {}
        }
        let mut stops: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, rule)| !rule.status.disabled)
            .filter_map(|(&rule_id, rule)| {
                let reason = rule.trigger.matches(event)?;
                Some(RuleMatch { rule_id, reason })
            })
            .collect();
        if let Some(step) = self.step {
            let after_first = |at: u64| self.first_at.is_some_and(|start| at > start);
            let reached = match (step.goal, *event) {
                (Goal::Boundary, ProbeEvent::InsnEnd { at, .. }) => after_first(at),
                (Goal::AtPc(want), ProbeEvent::Insn { pc, at, .. }) => {
                    after_first(at) && storage_address(pc) == Some(want)
                }
                (Goal::Level(level), ProbeEvent::Insn { at, .. }) => {
                    after_first(at) && self.level <= level
                }
                _ => false,
            };
            if reached {
                stops.push(RuleMatch {
                    rule_id: step.id,
                    reason: StopDetail::Step(step.unit),
                });
            }
        }
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl Rewind for PsxObserver {
    type Mark = ObserverMark;

    fn mark(&mut self) -> ObserverMark {
        ObserverMark {
            level: self.level,
            first_at: self.first_at,
            trace: self.pass_trace.mark(),
            kernel: self.kernel.clone(),
            tty: self.tty.clone(),
            cd: self.cd.clone(),
            registers: self.registers,
        }
    }

    fn rewind(&mut self, mark: &ObserverMark) {
        self.level = mark.level;
        self.first_at = mark.first_at;
        self.pass_trace.rewind(mark.trace);
        self.kernel.clone_from(&mark.kernel);
        self.tty.clone_from(&mark.tty);
        self.cd.clone_from(&mark.cd);
        self.registers = mark.registers;
    }
}

/// The debugger's side of a [`PsxSession`]. None of it is machine state.
#[derive(Default)]
pub(super) struct Debugger {
    symbols: Symbols,
    inspect: Option<Box<Inspect<PsxObserver>>>,
    equality: Option<Box<Slot<Machine>>>,
    hits: VecDeque<RuleHit>,
    serial: RuleId,
    trace: Option<TraceRing>,
    trace_epoch: u64,
    trace_next_seq: u64,
    kernel: EventRing<PsxKernelCall>,
    tty: EventRing<PsxTtyWrite>,
    cd: EventRing<PsxCdEvent>,
    kernel_epoch: u64,
    tty_epoch: u64,
    cd_epoch: u64,
}

impl Debugger {
    fn reset_kernel(&mut self, capacity: usize) {
        self.kernel_epoch = self.kernel_epoch.wrapping_add(1);
        self.kernel.reset(capacity);
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.kernel.reset(capacity);
        }
    }

    fn reset_tty(&mut self, capacity: usize) {
        self.tty_epoch = self.tty_epoch.wrapping_add(1);
        self.tty.reset(capacity);
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.tty.reset(capacity);
        }
    }

    /// Lid actions run at a published cut outside the instruction driver.
    pub(super) fn observe_lid(&self, machine: &Machine) -> bool {
        self.cd.capacity != 0 && machine.board().cd_response().is_none()
    }

    pub(super) fn lid_response(&mut self, machine: &Machine) {
        if self.cd.capacity != 0
            && let Some(event) = machine.board().cd_response()
        {
            self.cd.record(cd_entry(&event));
        }
    }

    fn reset_cd(&mut self, capacity: usize) {
        self.cd_epoch = self.cd_epoch.wrapping_add(1);
        self.cd.reset(capacity);
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.cd.reset(capacity);
        }
    }

    fn release_idle(&mut self) {
        if self.trace.is_none()
            && self.kernel.capacity == 0
            && self.tty.capacity == 0
            && self.cd.capacity == 0
            && self
                .inspect
                .as_ref()
                .is_some_and(|inspect| inspect.obs.rules.is_empty() && inspect.obs.step.is_none())
        {
            self.inspect = None;
        }
    }

    /// Forget what belongs to a timeline that was left. Rules and trace
    /// configuration stay; trace history clears and its epoch advances.
    pub(super) fn timeline_changed(&mut self) {
        self.hits.clear();
        if self.cd.capacity != 0 {
            self.reset_cd(self.cd.capacity);
        }
        if self.tty.capacity != 0 {
            self.reset_tty(self.tty.capacity);
        }
        if self.kernel.capacity != 0 {
            self.reset_kernel(self.kernel.capacity);
        }
        if let Some(trace) = &mut self.trace {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            trace.clear(self.trace_epoch);
        }
        if let Some(inspect) = &mut self.inspect {
            let rules = core::mem::take(&mut inspect.obs.rules);
            **inspect = new_inspect();
            inspect.obs.rules = rules;
            for rule in inspect.obs.rules.values_mut() {
                rule.status = RuleStatus::default();
            }
            if let Some(trace) = &self.trace {
                inspect.obs.pass_trace.reset(trace.config.capacity);
            }
            inspect.obs.kernel.reset(self.kernel.capacity);
            inspect.obs.tty.reset(self.tty.capacity);
            inspect.obs.cd.reset(self.cd.capacity);
        }
        self.release_idle();
    }

    fn watch(&mut self) -> &mut PsxObserver {
        let trace_cap = self.trace.as_ref().map_or(0, |trace| trace.config.capacity);
        let inspect = self.inspect.get_or_insert_with(|| {
            let mut inspect = Box::new(new_inspect());
            inspect.obs.pass_trace.reset(trace_cap);
            inspect.obs.kernel.reset(self.kernel.capacity);
            inspect.obs.tty.reset(self.tty.capacity);
            inspect.obs.cd.reset(self.cd.capacity);
            inspect
        });
        &mut inspect.obs
    }

    fn step(&self) -> Option<Step> {
        self.inspect.as_ref()?.obs.step
    }

    pub(super) fn end_step(&mut self) {
        if let Some(inspect) = &mut self.inspect {
            inspect.obs.step = None;
            inspect.obs.first_at = None;
        }
        self.release_idle();
    }

    const fn next_id(&mut self) -> RuleId {
        self.serial += 1;
        self.serial
    }

    fn record(&mut self, id: RuleId, at: Time, occurrence: u64) {
        let Some(rule) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.rules.get_mut(&id))
        else {
            return;
        };
        let hit = RuleHit {
            rule_id: id,
            source: u16::from(MASTER),
            at,
            occurrence,
            category: RuleHitCategory::Stop,
        };
        rule.status.matches += 1;
        rule.status.actions += 1;
        rule.status.last = Some(hit);
        rule.status.disabled = rule.once;
        if self.hits.len() == MAX_HITS {
            self.hits.pop_front();
        }
        self.hits.push_back(hit);
    }

    /// A field ended: complete a `StepUnit::Field` step or expire a step that
    /// has run for [`STEP_FIELDS`] fields without reaching its goal.
    pub(super) fn field_ended(&mut self, end: Time, reason: &mut Option<StopReason>) {
        let Some(step) = self
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.step.as_mut())
        else {
            return;
        };
        let unit = step.unit;
        let fields = step.fields.saturating_add(1);
        step.fields = fields;
        let detail = if matches!(step.goal, Goal::Field) {
            StopDetail::Step(unit)
        } else if fields < STEP_FIELDS {
            return;
        } else {
            StopDetail::StepLimit { unit, fields }
        };
        let ended = step.stop(end, detail);
        self.end_step();
        let reason = reason.get_or_insert_with(|| stopped(end, end));
        reason.step_pending = false;
        reason.stops.push(ended);
    }
}

fn new_inspect() -> Inspect<PsxObserver> {
    Inspect::trace(PsxObserver::default(), TableKind::Exact)
}

/// Picture and sound of one field, in a form that a stop can shorten.
struct Output<'a, 'field> {
    video: &'a mut av::FieldWriter<'field>,
    pcm: &'a mut Pcm,
}

impl FrameSink for Output<'_, '_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.video.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: av::Span, codes: &[av::PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }

    fn view_span(
        &mut self,
        view: av::ViewId,
        origin: u64,
        span: av::Span,
        codes: &[av::PixelCode],
    ) {
        self.video.view_span(view, origin, span, codes);
    }

    fn field_restart(&mut self, origin: u64) {
        self.video.field_restart(origin);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        av::AudioSink::push(self.pcm, batch);
    }
}

impl Retain for Output<'_, '_> {
    type Mark = (av::FieldPrefix, usize, bool);

    fn mark(&self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.frames.len(),
            self.pcm.complete,
        )
    }

    fn resume(&mut self, (prefix, frames, complete): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.frames.truncate(frames);
        self.pcm.complete = complete;
    }
}

/// Runs one segment up to `target` using the required observation policy and
/// returns any debugger stops discovered in that segment.
fn run_segment(
    system: &mut System<Psx>,
    debugger: &mut Debugger,
    target: Time,
    recovery: &mut Slot<Machine>,
    output: &mut Output<'_, '_>,
) -> Result<Vec<top_core::StopRequest<StopDetail>>, StopReason> {
    let trace_cap = debugger
        .trace
        .as_ref()
        .map_or(0, |trace| trace.config.capacity);
    let sinks = Sinks::<PsxObserver> {
        cd: (debugger.cd.capacity != 0).then_some(PsxObserver::record_cd),
        tty: (debugger.tty.capacity != 0).then_some(PsxObserver::record_tty),
    };
    match &mut debugger.inspect {
        Some(inspect) if inspect.obs.stopping() => {
            inspect.obs.pass_trace.reset(trace_cap);
            inspect.obs.kernel.reset(debugger.kernel.capacity);
            inspect.obs.tty.reset(debugger.tty.capacity);
            inspect.obs.cd.reset(debugger.cd.capacity);
            let equality = debugger
                .equality
                .get_or_insert_with(|| Box::new(system.slot()));
            inspect.stopping = true;
            let outcome = system.run_psx_stoppable_with_sinks(
                &mut **inspect,
                target,
                StopWorkspace {
                    recovery,
                    equality: &mut **equality,
                    receipts: None,
                },
                output,
                &sinks,
            );
            let committed = matches!(
                outcome,
                top_core::RunOutcome::Reached(_)
                    | top_core::RunOutcome::Stopped { .. }
                    | top_core::RunOutcome::MediaFault { .. }
            );
            if committed {
                if let Some(trace) = &mut debugger.trace {
                    trace.commit(&mut inspect.obs.pass_trace);
                }
                debugger.kernel.commit(&mut inspect.obs.kernel);
                debugger.tty.commit(&mut inspect.obs.tty);
                debugger.cd.commit(&mut inspect.obs.cd);
            }
            match outcome {
                top_core::RunOutcome::Reached(cut) if cut == target => Ok(Vec::new()),
                top_core::RunOutcome::Stopped { stops, .. } => {
                    inspect.resume.replace(&stops);
                    Ok(stops)
                }
                other => {
                    cd_outcome(other, system.cut(), target, av::SourceId::PsxGpu as u8)?;
                    Ok(Vec::new())
                }
            }
        }
        Some(inspect) if inspect.obs.observing() => {
            inspect.obs.pass_trace.reset(trace_cap);
            inspect.obs.kernel.reset(debugger.kernel.capacity);
            inspect.obs.tty.reset(debugger.tty.capacity);
            inspect.obs.cd.reset(debugger.cd.capacity);
            inspect.stopping = false;
            let outcome =
                system.run_psx_with_sinks(&mut **inspect, target, recovery, output, &sinks);
            let committed = matches!(
                outcome,
                top_core::RunOutcome::Reached(_) | top_core::RunOutcome::MediaFault { .. }
            );
            if committed {
                if let Some(trace) = &mut debugger.trace {
                    trace.commit(&mut inspect.obs.pass_trace);
                }
                debugger.kernel.commit(&mut inspect.obs.kernel);
                debugger.tty.commit(&mut inspect.obs.tty);
                debugger.cd.commit(&mut inspect.obs.cd);
            }
            cd_outcome(outcome, system.cut(), target, av::SourceId::PsxGpu as u8)?;
            Ok(Vec::new())
        }
        _ => {
            let outcome = system.run_psx_with_output(&mut Play, target, recovery, output);
            cd_outcome(outcome, system.cut(), target, av::SourceId::PsxGpu as u8)?;
            Ok(Vec::new())
        }
    }
}

/// Runs up to `end` (the field candidate), or to an earlier debugger stop or
/// media fault. Speculative runs (`observe == false`) bypass the debugger.
pub(super) fn play(
    system: &mut System<Psx>,
    debugger: &mut Debugger,
    observe: bool,
    end: Time,
    recovery: &mut Slot<Machine>,
    video: &mut av::FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Result<(), StopReason> {
    let mut output = Output { video, pcm };
    if !observe {
        let outcome = system.run_psx_with_output(&mut Play, end, recovery, &mut output);
        return cd_outcome(outcome, system.cut(), end, av::SourceId::PsxGpu as u8);
    }

    // A timed step (`StepUnit::Line`) shortens the run target instead of
    // forcing per-instruction observation when no other rule is armed.
    let timed = debugger.step().and_then(|step| match step.goal {
        Goal::Tick(at) if at.edge <= end.edge => Some((step, at)),
        _ => None,
    });
    let target = timed.map_or(end, |(_, at)| at);
    let found = run_segment(system, debugger, target, recovery, &mut output)?;

    let mut stops: Vec<_> = found
        .into_iter()
        .map(|stop| {
            debugger.record(stop.rule_id, stop.at, stop.occurrence);
            DebugStop {
                source: CPU,
                at: stop.at,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
                pending: stop.pending,
                detail: stop.reason,
                location: None,
                activity: None,
            }
        })
        .collect();
    if let Some((step, at)) = timed
        && system.cut() == at
    {
        stops.push(step.stop(at, StopDetail::Step(step.unit)));
    }
    if debugger
        .step()
        .is_some_and(|step| stops.iter().any(|stop| stop.rule_id == step.id))
    {
        debugger.end_step();
    }
    if stops.is_empty() {
        return Ok(());
    }
    Err(StopReason {
        stops,
        step_pending: debugger.step().is_some(),
        ..stopped(system.cut(), end)
    })
}

/// Live `CAUSE` register with bit 10 reflecting the board's current interrupt line.
fn live_cause(machine: &Machine) -> u32 {
    let raw = machine.cpu().cop0(13).unwrap_or(0);
    let line = u32::from(machine.board().interrupts().cpu_line()) << 10;
    (raw & !(1 << 10)) | line
}

fn register_file(machine: &Machine) -> Vec<Register> {
    let cpu = machine.cpu();
    let (hi, lo) = cpu.hi_lo();
    let word = |name, value: u32| Register {
        name,
        value: u64::from(value),
        bits: 32,
    };
    let mut out = Vec::with_capacity(3 + 32 + COP0_REGISTERS.len());
    out.push(word("pc", cpu.pc()));
    out.push(word("hi", hi));
    out.push(word("lo", lo));
    for (&name, &value) in REGISTER_NAMES.iter().zip(cpu.registers()) {
        out.push(word(name, value));
    }
    for (index, name) in COP0_REGISTERS {
        let value = if index == 13 {
            live_cause(machine)
        } else {
            cpu.cop0(index).unwrap_or(0)
        };
        out.push(word(name, value));
    }
    out
}

/// Maps a register name from [`register_file`] to an editable core register.
/// Returns `Ok(None)` for a known but read-only register, `Err(InvalidTarget)`
/// for an unknown name.
fn parse_register(name: &str) -> Result<Option<CoreRegister>, DebugError> {
    match name {
        "pc" => return Ok(Some(CoreRegister::Pc)),
        "hi" => return Ok(Some(CoreRegister::Hi)),
        "lo" => return Ok(Some(CoreRegister::Lo)),
        "sr" => return Ok(Some(CoreRegister::Status)),
        "cause" => return Ok(Some(CoreRegister::Cause)),
        "zero" => return Ok(None),
        _ => {}
    }
    if let Some(index) = REGISTER_NAMES.iter().position(|&own| own == name) {
        let index = u8::try_from(index).map_err(|_| DebugError::InvalidTarget)?;
        return Ok(Some(CoreRegister::General(index)));
    }
    if COP0_REGISTERS.iter().any(|&(_, own)| own == name) {
        return Ok(None);
    }
    Err(DebugError::InvalidTarget)
}

/// Decodes a 3x3 signed 16-bit matrix from five packed GTE control words.
fn decode_matrix(words: &[u32]) -> [[i16; 3]; 3] {
    let pair = |w: u32| {
        let bytes = w.to_le_bytes();
        (
            i16::from_le_bytes([bytes[0], bytes[1]]),
            i16::from_le_bytes([bytes[2], bytes[3]]),
        )
    };
    let (e0, e1) = pair(words[0]);
    let (e2, e3) = pair(words[1]);
    let (e4, e5) = pair(words[2]);
    let (e6, e7) = pair(words[3]);
    let (e8, _) = pair(words[4]);
    [[e0, e1, e2], [e3, e4, e5], [e6, e7, e8]]
}

const fn low_i16(word: u32) -> i16 {
    let bytes = word.to_le_bytes();
    i16::from_le_bytes([bytes[0], bytes[1]])
}

const fn high_i16(word: u32) -> i16 {
    let bytes = word.to_le_bytes();
    i16::from_le_bytes([bytes[2], bytes[3]])
}

const fn low_u16(word: u32) -> u16 {
    let bytes = word.to_le_bytes();
    u16::from_le_bytes([bytes[0], bytes[1]])
}

const fn as_i32(word: u32) -> i32 {
    i32::from_le_bytes(word.to_le_bytes())
}

impl PsxSession {
    pub(super) const fn machine(&self) -> &Machine {
        self.system.machine()
    }

    /// Fills in where the processor stands at each stop.
    pub(super) fn locate(&self, reason: &mut StopReason) {
        let pc = self.machine().cpu().pc();
        for stop in &mut reason.stops {
            stop.location = Some(self.location_at(pc));
        }
    }

    fn location_at(&self, pc: u32) -> Location {
        let word = self.machine().instruction_word(pc);
        Location {
            pc,
            bytes: word.map_or_else(Vec::new, |value| value.to_le_bytes().to_vec()),
            complete: word.is_some(),
            label: self.debugger.symbols.resolve(pc),
        }
    }

    const fn admit_debug(&self) -> Result<(), DebugError> {
        if self.gate.forced {
            Err(DebugError::Refused)
        } else {
            Ok(())
        }
    }

    fn install(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let (trigger, once) = Trigger::new(self.machine(), &rule)?;
        if let Some(old) = old {
            self.remove(old)?;
        }
        let id = self.debugger.next_id();
        self.debugger.watch().rules.insert(
            id,
            Armed {
                original: rule,
                trigger,
                once,
                status: RuleStatus::default(),
            },
        );
        Ok(id)
    }

    fn remove(&mut self, id: RuleId) -> Result<(), DebugError> {
        let inspect = self
            .debugger
            .inspect
            .as_mut()
            .ok_or(DebugError::UnknownRule)?;
        inspect
            .obs
            .rules
            .remove(&id)
            .ok_or(DebugError::UnknownRule)?;
        inspect.invalidate_rule(id);
        Ok(())
    }

    /// Tick of the start of the next raster line.
    fn next_line(&self) -> Result<Time, DebugError> {
        let board = self.machine().board();
        let time = board.timebase();
        let left = board.beam().line_left(time);
        let edge = board
            .edge()
            .checked_add(left)
            .ok_or(DebugError::Unavailable)?;
        let target = Time::psx(edge);
        time.is_live(target)
            .then_some(target)
            .ok_or(DebugError::Unavailable)
    }

    fn goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        match unit {
            StepUnit::Instruction { master } => {
                check_cpu(master)?;
                Ok(Goal::Boundary)
            }
            StepUnit::Over { master } => {
                check_cpu(master)?;
                let machine = self.machine();
                let takes_irq = machine
                    .cpu()
                    .takes_interrupt(machine.board().interrupts().cpu_line());
                let call = !takes_irq
                    && machine
                        .instruction_word(machine.cpu().pc())
                        .is_some_and(is_call);
                Ok(if call { Goal::Level(0) } else { Goal::Boundary })
            }
            StepUnit::Out { master } => {
                check_cpu(master)?;
                Ok(Goal::Level(-1))
            }
            StepUnit::RunTo { master, pc } => {
                check_cpu(master)?;
                if pc & 3 != 0 {
                    return Err(DebugError::InvalidTarget);
                }
                storage_address(pc)
                    .map(Goal::AtPc)
                    .ok_or(DebugError::InvalidTarget)
            }
            StepUnit::Line => self.next_line().map(Goal::Tick),
            StepUnit::Field => self
                .system
                .psx_field_candidate()
                .map(|_| Goal::Field)
                .ok_or(DebugError::Unavailable),
            _ => Err(DebugError::Unsupported),
        }
    }

    fn write_storage(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if space == BUS {
            address
                .checked_add(bytes.len() as u64)
                .filter(|&end| end <= BUS_BYTES)
                .ok_or(DebugError::InvalidTarget)?;
            // Validate every byte first so a refused write modifies nothing.
            let mut runs: Vec<(Space, usize, usize, usize)> = Vec::new();
            for (index, offset) in (address..).enumerate().take(bytes.len()) {
                let vaddr = u32::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
                let (backing, at) = storage(vaddr).ok_or(DebugError::Refused)?;
                if backing == Space::Firmware {
                    return Err(DebugError::Refused);
                }
                let at = usize::try_from(at).map_err(|_| DebugError::InvalidTarget)?;
                if let Some(&mut (last_space, last_at, _, ref mut len)) = runs.last_mut()
                    && last_space == backing
                    && last_at + *len == at
                {
                    *len += 1;
                    continue;
                }
                runs.push((backing, at, index, 1));
            }
            for (backing, at, start, len) in runs {
                self.system
                    .psx_write_memory(backing, at, &bytes[start..start + len])
                    .map_err(|_| DebugError::Refused)?;
            }
            if !bytes.is_empty() {
                self.gate.record_outside_write();
            }
            return Ok(());
        }
        let backing = storage_space(space).ok_or(DebugError::InvalidTarget)?;
        if backing == Space::Firmware {
            return Err(DebugError::Refused);
        }
        let len = self.machine().board().memory(backing).len() as u64;
        address
            .checked_add(bytes.len() as u64)
            .filter(|&end| end <= len)
            .ok_or(DebugError::InvalidTarget)?;
        let offset = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        self.system
            .psx_write_memory(backing, offset, bytes)
            .map_err(|_| DebugError::Refused)?;
        if !bytes.is_empty() {
            self.gate.record_outside_write();
        }
        Ok(())
    }
}

fn sector_view(raw: &[u8; mode2::SECTOR_BYTES]) -> PsxSectorView<'_> {
    use mode2::{Form, SectorFormat};

    let format = mode2::format(raw);
    let payload = match format {
        SectorFormat::Mode1 => Some(&raw[16..2064]),
        SectorFormat::Mode2Formless => Some(mode2::formless_data(raw)),
        SectorFormat::Mode2Form1 => Some(mode2::data(raw, Form::One)),
        SectorFormat::Mode2Form2 => Some(mode2::data(raw, Form::Two)),
        SectorFormat::NoSync | SectorFormat::Other(_) => None,
    };
    let subheaders = (raw[15] == mode2::MODE && format != SectorFormat::NoSync).then(|| {
        mode2::subheaders(raw).map(|sub| PsxXaSubheader {
            file: sub.file,
            channel: sub.channel,
            submode: sub.submode,
            coding: sub.coding,
        })
    });
    PsxSectorView {
        raw,
        header: [raw[12], raw[13], raw[14], raw[15]],
        subheaders,
        payload,
    }
}

impl PsxProbeExt for PsxSession {
    fn load_psx_executable(&mut self, image: &[u8], symbols: &str) -> Result<(), DebugError> {
        self.admit_debug()?;
        let table = Symbols::parse(symbols)?;
        let epoch = self.system.debug_epoch();
        self.system.psx_load_executable(image).map_err(|error| {
            if error == top_state::StateError::InvalidScalar {
                DebugError::InvalidTarget
            } else {
                DebugError::Refused
            }
        })?;
        self.gate.record_outside_write();
        if self.system.debug_epoch() != epoch {
            self.debugger.timeline_changed();
        }
        self.debugger.symbols = table;
        Ok(())
    }

    fn load_psx_symbols(&mut self, symbols: &str) -> Result<(), DebugError> {
        self.debugger.symbols = Symbols::parse(symbols)?;
        Ok(())
    }

    fn psx_card_directory(&self, slot: usize) -> Option<PsxCardDirectory<'_>> {
        let card = self.card(slot)?.try_into().ok()?;
        let formatted = card_files::is_formatted(card);
        let mut directory = PsxCardDirectory {
            formatted,
            free_blocks: 0,
            files: Vec::new(),
        };
        if formatted {
            directory.free_blocks = card_files::free_blocks(card);
            directory.files = card_files::files(card)
                .map(|file| PsxCardFile {
                    first_block: file.key.block,
                    name: file.key.name,
                    title: file.title,
                    blocks: file.blocks,
                    icons: card_files::icon_frames(card, file.key.block).collect(),
                    data: card_files::export_blocks(card, file.key).map(Iterator::collect),
                })
                .collect();
        }
        Some(directory)
    }

    fn psx_spu(&self) -> PsxSpuView {
        let spu = self.machine().board().spu();
        let pair = |offset| [spu.read(offset), spu.read(offset + 2)];
        let signed = |offset| pair(offset).map(|word| i16::from_le_bytes(word.to_le_bytes()));
        let mask = |offset| {
            let [lo, hi] = pair(offset);
            u32::from(lo) | (u32::from(hi) << 16)
        };
        let modulation = mask(0x190) & !1;
        let noise = mask(0x194);
        let reverb = mask(0x198);
        let voices = core::array::from_fn(|index| {
            let voice = &spu.state().voices()[index];
            let number = u32::try_from(index).expect("24 voices");
            let base = number * 16;
            let bit = 1 << number;
            PsxVoiceView {
                pitch: spu.read(base + 4),
                volume: pair(base),
                current_volume: signed(0x200 + number * 4),
                adsr: pair(base + 8),
                phase: match voice.envelope_phase() {
                    0 => PsxAdsrPhase::Attack,
                    1 => PsxAdsrPhase::Decay,
                    2 => PsxAdsrPhase::Sustain,
                    _ => PsxAdsrPhase::Release,
                },
                level: i16::from_le_bytes(spu.read(base + 12).to_le_bytes()),
                start: u32::from(spu.read(base + 6)) * 8,
                current: voice.current_address(),
                repeat: u32::from(spu.read(base + 14)) * 8,
                reverb: reverb & bit != 0,
                noise: noise & bit != 0,
                pitch_modulated: modulation & bit != 0,
            }
        });
        PsxSpuView {
            voices,
            control: spu.read(0x1aa),
            status: spu.read(0x1ae),
            master_volume: pair(0x180),
            current_master_volume: signed(0x1b8),
            reverb_volume: signed(0x184),
            reverb_base: u32::from(spu.read(0x1a2)) * 8,
            reverb_current: spu.state().reverb_address(),
        }
    }

    fn psx_sound_ram(&self) -> PsxSoundRam<'_> {
        PsxSoundRam {
            bytes: self.machine().board().memory(Space::Sound),
        }
    }

    fn psx_cd_sector(&self, age: usize) -> Option<PsxSectorView<'_>> {
        self.machine().board().cd_sector(age).map(sector_view)
    }

    fn psx_cd_trace(&self) -> Option<PsxCdTrace> {
        self.debugger.cd.view(self.debugger.cd_epoch)
    }

    fn set_psx_cd_trace(&mut self, capacity: Option<usize>) -> Result<(), DebugError> {
        if capacity.is_some() {
            self.admit_debug()?;
        }
        if capacity.is_some_and(|n| !(1..=MAX_TRACE_CAPACITY).contains(&n)) {
            return Err(DebugError::InvalidTarget);
        }
        let capacity = capacity.unwrap_or(0);
        if self.debugger.cd.capacity != capacity {
            self.debugger.reset_cd(capacity);
            if capacity != 0 {
                self.debugger.watch();
            }
            self.debugger.release_idle();
        }
        Ok(())
    }

    fn clear_psx_cd_trace(&mut self) -> Result<(), DebugError> {
        let capacity = self.debugger.cd.capacity;
        if capacity == 0 {
            return Err(DebugError::Unavailable);
        }
        self.debugger.reset_cd(capacity);
        Ok(())
    }

    fn psx_vram(&self) -> PsxVramView<'_> {
        let board = self.machine().board();
        PsxVramView {
            bytes: board.memory(Space::Video),
            page: PsxTexturePage(low_u16(board.gpu().environment().draw_mode)),
        }
    }

    fn psx_tty_trace(&self) -> Option<PsxTtyTrace> {
        self.debugger.tty.view(self.debugger.tty_epoch)
    }

    fn set_psx_tty_trace(&mut self, capacity: Option<usize>) -> Result<(), DebugError> {
        if capacity.is_some() {
            self.admit_debug()?;
        }
        if capacity.is_some_and(|n| !(1..=PSX_MAX_TTY_CALLS).contains(&n)) {
            return Err(DebugError::InvalidTarget);
        }
        let capacity = capacity.unwrap_or(0);
        if self.debugger.tty.capacity != capacity {
            self.debugger.reset_tty(capacity);
            if capacity != 0 {
                self.debugger.watch();
            }
            self.debugger.release_idle();
        }
        Ok(())
    }

    fn clear_psx_tty_trace(&mut self) -> Result<(), DebugError> {
        let capacity = self.debugger.tty.capacity;
        if capacity == 0 {
            return Err(DebugError::Unavailable);
        }
        self.debugger.reset_tty(capacity);
        Ok(())
    }

    fn psx_kernel_trace(&self) -> Option<PsxKernelTrace> {
        self.debugger.kernel.view(self.debugger.kernel_epoch)
    }

    fn set_psx_kernel_trace(&mut self, capacity: Option<usize>) -> Result<(), DebugError> {
        if capacity.is_some() {
            self.admit_debug()?;
        }
        if capacity.is_some_and(|n| !(1..=MAX_TRACE_CAPACITY).contains(&n)) {
            return Err(DebugError::InvalidTarget);
        }
        let capacity = capacity.unwrap_or(0);
        if self.debugger.kernel.capacity != capacity {
            self.debugger.reset_kernel(capacity);
            if capacity != 0 {
                self.debugger.watch();
            }
            self.debugger.release_idle();
        }
        Ok(())
    }

    fn clear_psx_kernel_trace(&mut self) -> Result<(), DebugError> {
        let capacity = self.debugger.kernel.capacity;
        if capacity == 0 {
            return Err(DebugError::Unavailable);
        }
        self.debugger.reset_kernel(capacity);
        Ok(())
    }

    fn psx_cpu(&self) -> Result<PsxCpuView, DebugError> {
        let machine = self.machine();
        let cpu = machine.cpu();
        let (hi, lo) = cpu.hi_lo();
        let irq = machine.board().interrupts();
        let delay_slot = match cpu.delay_slot() {
            None => PsxDelaySlot::None,
            Some(false) => PsxDelaySlot::NotTaken,
            Some(true) => PsxDelaySlot::Taken,
        };
        let load_delay = cpu.load_in_flight().map(|load| PsxLoadDelayView {
            register: load.register(),
            value: load.value(),
        });
        Ok(PsxCpuView {
            gpr: *cpu.registers(),
            hi,
            lo,
            pc: cpu.pc(),
            cop0: PsxCop0View {
                bpc: cpu.cop0(3).unwrap_or(0),
                bda: cpu.cop0(5).unwrap_or(0),
                tar: cpu.cop0(6).unwrap_or(0),
                dcic: cpu.cop0(7).unwrap_or(0),
                badvaddr: cpu.cop0(8).unwrap_or(0),
                bdam: cpu.cop0(9).unwrap_or(0),
                bpcm: cpu.cop0(11).unwrap_or(0),
                sr: cpu.cop0(12).unwrap_or(0),
                cause: live_cause(machine),
                epc: cpu.cop0(14).unwrap_or(0),
                prid: cpu.cop0(15).unwrap_or(0),
            },
            delay_slot,
            load_delay,
            multiply_cycles_left: cpu.multiply_cycles_left(),
            cache_control: cpu.cache_control(),
            irq_stat: low_u16(irq.read_stat()),
            irq_mask: low_u16(irq.read_mask()),
            irq_line: irq.cpu_line(),
        })
    }

    fn psx_gte(&self) -> Result<PsxGteView, DebugError> {
        let gte = self.machine().geometry();
        let data: [u32; 32] = core::array::from_fn(|index| {
            let index = u8::try_from(index).unwrap_or(0);
            gte.read_data(index)
        });
        let control: [u32; 32] = core::array::from_fn(|index| {
            let index = u8::try_from(index).unwrap_or(0);
            gte.read_control(index)
        });
        let vectors = [0, 1, 2].map(|v| {
            let xy = data[v * 2];
            let z = data[v * 2 + 1];
            [low_i16(xy), high_i16(xy), low_i16(z)]
        });
        let sxy = [0, 1, 2].map(|i| {
            let word = data[12 + i];
            [low_i16(word), high_i16(word)]
        });
        Ok(PsxGteView {
            data,
            control,
            vectors,
            rgbc: data[6].to_le_bytes(),
            otz: low_u16(data[7]),
            ir: [0, 1, 2, 3].map(|i| low_i16(data[8 + i])),
            sxy,
            sz: [0, 1, 2, 3].map(|i| low_u16(data[16 + i])),
            rgb: [0, 1, 2].map(|i| data[20 + i].to_le_bytes()),
            res1: data[23],
            mac: [0, 1, 2, 3].map(|i| as_i32(data[24 + i])),
            irgb: low_u16(data[28]),
            lzcs: as_i32(data[30]),
            lzcr: data[31].to_le_bytes()[0],
            rotation: decode_matrix(&control[0..5]),
            translation: [as_i32(control[5]), as_i32(control[6]), as_i32(control[7])],
            light: decode_matrix(&control[8..13]),
            background_colour: [
                as_i32(control[13]),
                as_i32(control[14]),
                as_i32(control[15]),
            ],
            light_colour: decode_matrix(&control[16..21]),
            far_colour: [
                as_i32(control[21]),
                as_i32(control[22]),
                as_i32(control[23]),
            ],
            screen_offset: [as_i32(control[24]), as_i32(control[25])],
            projection_distance: low_u16(control[26]),
            depth_cue_a: low_i16(control[27]),
            depth_cue_b: as_i32(control[28]),
            z_scale: [low_i16(control[29]), low_i16(control[30])],
            flag: control[31],
        })
    }
}

impl Probe for PsxSession {
    fn psx_ext(&self) -> Option<&dyn PsxProbeExt> {
        Some(self)
    }

    fn psx_ext_mut(&mut self) -> Option<&mut dyn PsxProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "R3000A")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        if space == BUS {
            return Some(BUS_BYTES);
        }
        let backing = storage_space(space)?;
        Some(self.machine().board().memory(backing).len() as u64)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        EDITABLE_SPACES.to_vec()
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn steps_fields(&self) -> bool {
        true
    }

    fn beam(&self) -> Option<BeamPosition> {
        let board = self.machine().board();
        let beam = board.beam();
        let clock = u16::try_from(beam.into() / board.timebase().video_clock()).ok()?;
        Some(BeamPosition {
            frame: beam.fields(),
            line: beam.line(),
            clock,
            held: false,
        })
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.debugger.step().is_some_and(|step| step.id == id) {
            self.debugger.end_step();
            return Ok(());
        }
        self.remove(id)?;
        self.debugger.release_idle();
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.inspect.as_ref().map_or_else(Vec::new, |it| {
            it.obs
                .rules
                .iter()
                .map(|(&id, rule)| (id, rule.original.clone()))
                .collect()
        })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        let inspect = self.debugger.inspect.as_ref()?;
        inspect.obs.rules.get(&id).map(|rule| rule.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger.hits.iter().copied().collect()
    }

    fn armed(&self) -> bool {
        self.debugger.inspect.as_ref().is_some_and(|inspect| {
            inspect.obs.observing()
                || inspect
                    .obs
                    .step
                    .is_some_and(|step| matches!(step.goal, Goal::Tick(_) | Goal::Field))
        })
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let goal = self.goal(unit)?;
        let id = self.debugger.next_id();
        let watch = self.debugger.watch();
        watch.level = 0;
        watch.first_at = None;
        watch.step = Some(Step {
            id,
            unit,
            goal,
            fields: 0,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.end_step();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let board = self.machine().board();
        if space == BUS {
            address
                .checked_add(out.len() as u64)
                .filter(|&end| end <= BUS_BYTES)
                .ok_or(DebugError::InvalidTarget)?;
            for (offset, byte) in (address..).zip(out) {
                let vaddr = u32::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
                *byte = board.peek(vaddr).unwrap_or(0);
            }
            return Ok(());
        }
        let backing = storage_space(space).ok_or(DebugError::InvalidTarget)?;
        let slice = board.memory(backing);
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(out.len())
            .filter(|&end| end <= slice.len())
            .ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(&slice[start..end]);
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        check_cpu(master)?;
        Ok(register_file(self.machine()))
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master != CPU {
            return &[];
        }
        match register {
            "sr" => SR_FLAGS,
            "cause" => CAUSE_FLAGS,
            _ => &[],
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        check_cpu(master)?;
        Ok(self.location_at(self.machine().cpu().pc()))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        check_cpu(master)?;
        if pc & 3 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        let mut lines = Vec::with_capacity(rows.min(1024));
        let mut address = pc;
        for row in 0..rows {
            if row > 0 {
                let Some(next) = address.checked_add(4) else {
                    break;
                };
                address = next;
            }
            let Some(word) = self.machine().instruction_word(address) else {
                break;
            };
            let instruction = Disassembly {
                address,
                word: InstructionWord(word),
            };
            lines.push(ListingLine {
                pc: address,
                bytes: word.to_le_bytes().to_vec(),
                label: self.debugger.symbols.resolve(address),
                text: instruction.to_string(),
                target: instruction
                    .direct_target()
                    .and_then(|pc| self.debugger.symbols.resolve(pc)),
            });
        }
        Ok(lines)
    }

    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        check_cpu(master).ok()?;
        self.debugger.symbols.resolve(pc)
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        let address = u32::try_from(offset).ok()?;
        if space == BUS || (space == RAM && address < RAM_LEN) {
            self.debugger.symbols.resolve(address)
        } else {
            None
        }
    }

    fn supports_labels(&self, master: SourceId) -> bool {
        master == CPU
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        if space != BUS {
            return Err(DebugError::Unsupported);
        }
        self.debugger.symbols.lookup(text).map(u64::from)
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let pc = self.debugger.symbols.lookup(name)?;
        self.set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc },
        })
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        check_cpu(master).ok()?;
        let raw: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
        let word = u32::from_le_bytes(raw);
        Some(
            Disassembly {
                address: pc,
                word: InstructionWord(word),
            }
            .to_string(),
        )
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<top_host_api::LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        match lanes {
            0x01 => {
                let byte = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
                self.write_bytes(space, address, &[byte], at)
            }
            0x03 => {
                let half = u16::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
                self.write_bytes(space, address, &half.to_le_bytes(), at)
            }
            WORD_LANES => {
                let word = u32::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
                self.write_bytes(space, address, &word.to_le_bytes(), at)
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        if at != self.cut() {
            return Err(DebugError::Refused);
        }
        self.write_storage(space, address, bytes)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.write_storage(space, address, bytes)
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_debug()?;
        let mut edits = Vec::with_capacity(pokes.len());
        for poke in pokes {
            check_cpu(poke.master)?;
            let value = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
            let register = parse_register(poke.name)?.ok_or(DebugError::Refused)?;
            edits.push((register, value));
        }
        self.system
            .psx_write_registers(&edits)
            .map_err(|_| DebugError::Refused)?;
        if !edits.is_empty() {
            self.gate.record_outside_write();
        }
        Ok(())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        R3000_TRACE
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.debugger.trace.as_ref().map(|trace| trace.config)
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        let Some(config) = config else {
            if let Some(trace) = self.debugger.trace.take() {
                self.debugger.trace_next_seq = trace.next_seq;
                self.debugger.trace_epoch = self.debugger.trace_epoch.wrapping_add(1);
            }
            if let Some(inspect) = &mut self.debugger.inspect {
                inspect.obs.pass_trace.reset(0);
            }
            self.debugger.release_idle();
            return Ok(());
        };
        self.admit_debug()?;
        if config.capture_registers {
            return Err(DebugError::Unsupported);
        }
        if !config.is_valid_for(R3000_TRACE) {
            return Err(DebugError::InvalidTarget);
        }
        let next_epoch = self.debugger.trace_epoch.wrapping_add(1);
        if let Some(trace) = &mut self.debugger.trace {
            if trace.reconfigure(config, next_epoch) {
                self.debugger.trace_epoch = next_epoch;
            }
        } else {
            self.debugger.trace = Some(TraceRing::new(
                config,
                next_epoch,
                self.debugger.trace_next_seq,
            ));
            self.debugger.trace_epoch = next_epoch;
        }
        self.debugger.watch().pass_trace.reset(config.capacity);
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        Ok(self
            .debugger
            .trace
            .as_ref()
            .map_or_else(TraceLogView::default, TraceRing::view))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let trace = self
            .debugger
            .trace
            .as_mut()
            .ok_or(DebugError::Unavailable)?;
        self.debugger.trace_epoch = self.debugger.trace_epoch.wrapping_add(1);
        trace.clear(self.debugger.trace_epoch);
        Ok(())
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
