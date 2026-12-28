// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx memory tools (`#429`, ADR-0027 §12.2, `docs/debug-mutation.md`):
//!
//! - Split-safe bounded 65SC02 execution trace (`LynxTrace`)
//! - Rewindable physical Code/Data Logger (`LynxCdl`) over DRAM, Boot ROM,
//!   Cartridge ROM, Cartridge NVRAM, and serial EEPROM
//! - Rewindable per-function 65SC02 profiler (`LynxProfiler`) tracking
//!   `JSR`/`RTS`/`RTI`/`BRK` and hardware `IRQ` call frames and 16 MHz ticks
//! - Rewindable last-writer tracking (`LynxWriters`) over DRAM, NVRAM, and EEPROM
//! - Session-side mutation transcript, undo/redo, freezes, and memory search
//!   (`LynxEditState`)
//!
//! Every collector routes exclusively through the single non-generic
//! [`super::lynx::LynxSharedObserver`] so `Play` stays zero-cost and no extra
//! `Inspect<...>` monomorphizations are introduced.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec,
    vec::Vec,
};
use core::cmp::Reverse;

use top_core::{
    Apply, System,
    lynx::{
        Lynx, LynxDebugExt, LynxDebugRegister, LynxMappedTarget, LynxMemoryChange, LynxMemorySpace,
        LynxMemoryWrite, LynxMutationError, LynxRegisterChange,
    },
};
use top_host_api::{
    AddressSpace, AppliedWrite, CdlConfig, CdlFlags, CdlSummary, DebugError, FreezeEntry,
    LastWriter, MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, MAX_PROFILE_STACK_DEPTH, MAX_TRACE_BYTES,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, MutationChange, MutationOrigin, ProfileAddress, ProfileCost, ProfileCpu,
    ProfileFunction, ProfileLoss, ProfilePc, ProfilerView, RegisterPoke, Time, TraceConfig,
    TraceEntry, TraceLogView, TraceRegisters, TranscriptEntry, TranscriptView, WriterOrigin,
    lynx as api,
};

use super::{
    cdl::{PhysicalCdl, PhysicalCdlSpace},
    lynx::instruction_len_65sc02,
    memory_search::Search,
    mutation::{
        EntryKind, MAX_FREEZE_BYTES, MAX_FREEZE_ENTRIES, MAX_SINGLE_TXN_BYTES, MutationLog,
    },
    writers::PhysicalWriters,
};

// Wire tags emitted by `LYNX_APPLY_CPU_CYCLE` (0x4c28) in `top-core::lynx::board`.
const ACCESS_OPCODE: u8 = 0;
const ACCESS_DISCARDED_OPCODE: u8 = 1;
const ACCESS_OPERAND: u8 = 2;
const ACCESS_DATA_READ: u8 = 3;
const ACCESS_DUMMY_READ: u8 = 4;
const ACCESS_DATA_WRITE: u8 = 5;
const ACCESS_STACK_PUSH: u8 = 7;
const ACCESS_STACK_PULL: u8 = 8;
const ACCESS_VECTOR: u8 = 9;

const TARGET_RAM: u8 = 0;
const TARGET_ROM: u8 = 1;

// Wire tags emitted by `LYNX_APPLY_CART_ACCESS` (0x4c29).
const CART_SPACE_ROM: u8 = 0;
const CART_SPACE_NVRAM: u8 = 1;
const CART_SPACE_EEPROM: u8 = 2;

/// Maximum retired profiler records staged during one scheduler pass.
const MAX_STAGED_PROFILE_EVENTS: usize = 1 << 17;

/// Decode `LYNX_APPLY_CPU_CYCLE` fields.
const fn decode_cpu_cycle(event: &Apply) -> (u8, u16, u8, u8) {
    let kind = event.order;
    let [addr_lo, addr_hi, ..] = event.addr.to_le_bytes();
    let addr = u16::from_le_bytes([addr_lo, addr_hi]);
    let [byte, target, ..] = event.written.to_le_bytes();
    (kind, addr, byte, target)
}

/// Decode `LYNX_APPLY_CART_ACCESS` fields: `(space, is_write, offset, byte)`.
fn decode_cart_access(event: &Apply) -> Option<(AddressSpace, bool, u64, u8)> {
    let space = match event.order & 0x0f {
        CART_SPACE_ROM => api::CART_ROM,
        CART_SPACE_NVRAM => api::CART_NVRAM,
        CART_SPACE_EEPROM => api::EEPROM,
        _ => return None,
    };
    let is_write = (event.order & 0x10) != 0;
    let byte = event.written.to_le_bytes()[0];
    Some((space, is_write, u64::from(event.addr), byte))
}

// ---------------------------------------------------------------------------
// Split-safe execution trace
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct OpenTraceInsn {
    entry: TraceEntry,
    expected_len: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LynxTraceMark {
    pending_len: usize,
    next_seq: u64,
    open: Option<OpenTraceInsn>,
}

/// Bounded 65SC02 execution trace that carries in-flight instructions cleanly
/// across mid-instruction splits and rewinds tentatively staged entries.
#[derive(Default)]
pub(crate) struct LynxTrace {
    config: Option<TraceConfig>,
    retained: VecDeque<TraceEntry>,
    pending: Vec<TraceEntry>,
    open: Option<OpenTraceInsn>,
    total: u64,
    dropped: u64,
    next_seq: u64,
    epoch: u64,
}

impl LynxTrace {
    pub(crate) const fn config(&self) -> Option<TraceConfig> {
        self.config
    }

    pub(crate) const fn is_active(&self) -> bool {
        self.config.is_some()
    }

    pub(crate) fn set_config(&mut self, config: Option<TraceConfig>) {
        if self.config == config {
            return;
        }
        self.config = config;
        self.clear();
    }

    pub(crate) fn clear(&mut self) {
        self.retained.clear();
        self.pending.clear();
        self.open = None;
        self.total = 0;
        self.dropped = 0;
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(crate) fn on_timeline_change(&mut self) {
        self.pending.clear();
        self.open = None;
        if self.config.is_some() {
            self.clear();
        }
    }

    pub(crate) fn mark(&self) -> LynxTraceMark {
        LynxTraceMark {
            pending_len: self.pending.len(),
            next_seq: self.next_seq,
            open: self.open,
        }
    }

    pub(crate) fn rewind(&mut self, mark: &LynxTraceMark) {
        self.pending.truncate(mark.pending_len);
        self.next_seq = mark.next_seq;
        self.open = mark.open;
    }

    pub(crate) fn on_insn(&mut self, pc: u32, at: u64, regs: [u8; 5]) {
        let Some(config) = self.config else {
            return;
        };
        if let Some(previous) = self.open.take()
            && previous.entry.len > 0
        {
            self.pending.push(previous.entry);
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        let [acc, ix, iy, sp, status] = regs;
        self.open = Some(OpenTraceInsn {
            entry: TraceEntry {
                context: None,
                seq,
                cut: Time::lynx(at),
                source: api::CPU,
                pc,
                bank: None,
                bytes: [0; MAX_TRACE_BYTES],
                len: 0,
                registers: config.capture_registers.then_some(TraceRegisters::Mos6502 {
                    a: acc,
                    x: ix,
                    y: iy,
                    s: sp,
                    p: status,
                }),
                snes: None,
            },
            expected_len: 0,
        });
    }

    pub(crate) fn on_cpu_cycle(&mut self, event: &Apply, lynx_ii: bool) {
        if self.config.is_none() {
            return;
        }
        let (kind, addr, byte, _) = decode_cpu_cycle(event);
        match kind {
            ACCESS_OPCODE => {
                if let Some(open) = &mut self.open
                    && open.entry.len == 0
                    && open.entry.pc == u32::from(addr)
                {
                    open.entry.bytes[0] = byte;
                    open.entry.len = 1;
                    open.expected_len = instruction_len_65sc02(byte, lynx_ii);
                    if open.expected_len <= 1
                        && let Some(finished) = self.open.take()
                    {
                        self.pending.push(finished.entry);
                    }
                }
            }
            ACCESS_OPERAND | ACCESS_DUMMY_READ => {
                if let Some(open) = &mut self.open {
                    let len = usize::from(open.entry.len);
                    let expected = usize::from(open.expected_len);
                    if len > 0
                        && len < expected
                        && len < MAX_TRACE_BYTES
                        && (open.entry.pc.wrapping_add(u32::from(open.entry.len)) & 0xffff)
                            == u32::from(addr)
                    {
                        open.entry.bytes[len] = byte;
                        open.entry.len += 1;
                        if usize::from(open.entry.len) >= expected
                            && let Some(finished) = self.open.take()
                        {
                            self.pending.push(finished.entry);
                        }
                    }
                }
            }
            ACCESS_DISCARDED_OPCODE => {
                if let Some(previous) = self.open.take()
                    && previous.entry.len > 0
                {
                    self.pending.push(previous.entry);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn commit(&mut self) {
        if let Some(config) = self.config {
            for entry in self.pending.drain(..) {
                self.total = self.total.saturating_add(1);
                if self.retained.len() >= config.capacity {
                    let _ = self.retained.pop_front();
                    self.dropped = self.dropped.saturating_add(1);
                }
                self.retained.push_back(entry);
            }
        } else {
            self.pending.clear();
            self.open = None;
        }
    }

    pub(crate) fn discard(&mut self) {
        self.pending.clear();
    }

    #[must_use]
    pub(crate) fn view(&self) -> TraceLogView {
        TraceLogView {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            config: self.config,
            entries: self.retained.iter().copied().collect(),
            total_recorded: self.total,
            dropped: self.dropped,
            epoch: self.epoch,
        }
    }
}

// ---------------------------------------------------------------------------
// Rewindable Code/Data Logger (CDL)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingCdlOp {
    space: AddressSpace,
    offset: u64,
    flags: CdlFlags,
    is_write: bool,
}

/// Opt-in rewindable Code/Data Logger over Atari Lynx physical spaces.
#[derive(Default)]
pub(crate) struct LynxCdl {
    table: Option<PhysicalCdl>,
    pending: Vec<PendingCdlOp>,
    epoch: u64,
}

impl LynxCdl {
    pub(crate) const fn is_active(&self) -> bool {
        self.table.is_some()
    }

    pub(crate) fn config(&self) -> Option<CdlConfig> {
        self.table.as_ref().map(PhysicalCdl::config)
    }

    pub(crate) fn set_config(&mut self, config: Option<CdlConfig>, spaces: &[PhysicalCdlSpace]) {
        self.pending.clear();
        match config {
            None => {
                if self.table.take().is_some() {
                    self.epoch = self.epoch.wrapping_add(1);
                }
            }
            Some(cfg) => {
                if let Some(table) = &mut self.table {
                    let next = self.epoch.wrapping_add(1);
                    if table.reconfigure(cfg, next) {
                        self.epoch = next;
                    }
                } else {
                    self.epoch = self.epoch.wrapping_add(1);
                    self.table = Some(PhysicalCdl::new(cfg, spaces, self.epoch));
                }
            }
        }
    }

    pub(crate) fn clear(&mut self) -> Result<(), DebugError> {
        let table = self.table.as_mut().ok_or(DebugError::Unavailable)?;
        self.pending.clear();
        self.epoch = self.epoch.wrapping_add(1);
        table.clear(self.epoch);
        Ok(())
    }

    /// Preserve accumulated program classification flags across checkpoint
    /// restore / load / rewind while discarding uncommitted pass records and
    /// bumping the discontinuity epoch.
    pub(crate) fn on_timeline_change(&mut self) {
        self.pending.clear();
        if let Some(table) = &mut self.table {
            self.epoch = self.epoch.wrapping_add(1);
            table.set_epoch(self.epoch);
        }
    }

    pub(crate) fn mark(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn rewind(&mut self, len: usize) {
        self.pending.truncate(len);
    }

    pub(crate) fn on_cpu_cycle(&mut self, event: &Apply) {
        if self.table.is_none() {
            return;
        }
        let (kind, addr, _, target) = decode_cpu_cycle(event);
        let (flags, is_write) = match kind {
            ACCESS_OPCODE => (CdlFlags::CODE, false),
            ACCESS_OPERAND => (CdlFlags::OPERAND, false),
            ACCESS_DATA_READ | ACCESS_STACK_PULL | ACCESS_VECTOR => (CdlFlags::DATA_READ, false),
            ACCESS_DATA_WRITE | ACCESS_STACK_PUSH => (CdlFlags::DATA_WRITE, true),
            _ => return,
        };
        // On Lynx hardware, writes to $FE00..=$FFFF while Boot ROM is overlaid
        // (`TARGET_ROM`) write through to underlying physical DRAM.
        let backing = match (target, is_write) {
            (TARGET_RAM, _) | (TARGET_ROM, true) => Some((api::DRAM, u64::from(addr))),
            (TARGET_ROM, false) => addr
                .checked_sub(0xfe00)
                .map(|off| (api::BOOT_ROM, u64::from(off))),
            _ => None,
        };
        if let Some((space, offset)) = backing {
            self.pending.push(PendingCdlOp {
                space,
                offset,
                flags,
                is_write,
            });
        }
    }

    pub(crate) fn on_cart_access(&mut self, event: &Apply) {
        if self.table.is_none() {
            return;
        }
        let Some((space, is_write, offset, _)) = decode_cart_access(event) else {
            return;
        };
        let flags = if is_write {
            CdlFlags::DATA_WRITE
        } else {
            CdlFlags::DATA_READ
        };
        self.pending.push(PendingCdlOp {
            space,
            offset,
            flags,
            is_write,
        });
    }

    pub(crate) fn commit(&mut self) {
        if let Some(table) = &mut self.table {
            for op in self.pending.drain(..) {
                table.mark(op.space, op.offset, op.flags, op.is_write);
            }
        } else {
            self.pending.clear();
        }
    }

    pub(crate) fn discard(&mut self) {
        self.pending.clear();
    }

    pub(crate) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.table
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    #[must_use]
    pub(crate) fn summary(&self) -> CdlSummary {
        self.table.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.epoch,
                ..CdlSummary::default()
            },
            PhysicalCdl::summary,
        )
    }
}

// ---------------------------------------------------------------------------
// Rewindable 65SC02 per-function profiler (JSR / RTS / RTI / BRK / IRQ)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProfileFlow {
    Plain,
    Call(u32),
    Return,
    /// `JSR` immediately followed by a hardware `IRQ` before the callee runs.
    CallThenIrq {
        callee: u32,
        handler: u32,
    },
    /// `RTS` or `RTI` immediately followed by a hardware `IRQ`.
    ReturnThenIrq {
        handler: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RetiredProfileInsn {
    pc: u32,
    ticks: u64,
    flow: ProfileFlow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ActiveProfileInsn {
    pc: u32,
    start_at: u64,
    opcode: Option<u8>,
    operands: [u8; 2],
    operand_count: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LynxProfilerMark {
    staged_len: usize,
    staged_dropped: u64,
    active: Option<ActiveProfileInsn>,
    pending_irq_entry: bool,
}

#[derive(Clone, Copy, Default)]
struct ProfileCounter {
    executions: u64,
    ticks: u64,
}

impl ProfileCounter {
    fn add(&mut self, ticks: u64) {
        self.executions = self.executions.saturating_add(1);
        self.ticks = self.ticks.saturating_add(ticks);
    }

    const fn view(self) -> ProfileCost {
        ProfileCost {
            executions: self.executions,
            ticks: self.ticks,
        }
    }
}

#[derive(Default)]
struct FunctionTotals {
    entries: u64,
    own: ProfileCounter,
    inclusive: ProfileCounter,
    approximate_own: ProfileCounter,
    approximate_inclusive: ProfileCounter,
}

#[derive(Clone, Copy)]
struct CallFrame {
    entry: u32,
    approximate: bool,
}

fn omit_cost(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

#[derive(Default)]
struct ProfileState {
    through: Option<Time>,
    gaps: u64,
    total: ProfileCounter,
    pcs: BTreeMap<u32, ProfileCounter>,
    functions: BTreeMap<u32, FunctionTotals>,
    stack: Vec<CallFrame>,
    /// The call tree: every retired instruction charged to its live chain.
    calls: super::call_paths::CallPaths,
    loss: ProfileLoss,
}

impl ProfileState {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn function(&mut self, entry: u32) -> Option<&mut FunctionTotals> {
        if !self.functions.contains_key(&entry) && self.functions.len() >= MAX_PROFILE_FUNCTIONS {
            return None;
        }
        Some(self.functions.entry(entry).or_default())
    }

    fn enter(&mut self, entry: u32) {
        if self.stack.len() >= MAX_PROFILE_STACK_DEPTH {
            self.loss.stack_overflows = self.loss.stack_overflows.saturating_add(1);
            self.stack.clear();
        }
        self.stack.push(CallFrame {
            entry,
            approximate: false,
        });
        match self.function(entry) {
            Some(row) => row.entries = row.entries.saturating_add(1),
            None => {
                self.loss.omitted_function_entries =
                    self.loss.omitted_function_entries.saturating_add(1);
            }
        }
    }

    fn leave(&mut self) {
        if self.stack.pop().is_none_or(|frame| frame.approximate) {
            self.loss.stack_discontinuities = self.loss.stack_discontinuities.saturating_add(1);
        }
    }

    fn retire(&mut self, event: RetiredProfileInsn) {
        let RetiredProfileInsn { pc, ticks, flow } = event;
        self.total.add(ticks);
        if self.pcs.contains_key(&pc) || self.pcs.len() < MAX_PROFILE_PCS {
            self.pcs.entry(pc).or_default().add(ticks);
        } else {
            omit_cost(&mut self.loss.omitted_pcs, ticks);
        }
        if self.stack.is_empty() {
            self.stack.push(CallFrame {
                entry: pc,
                approximate: true,
            });
        }
        let frames = core::mem::take(&mut self.stack);
        let innermost = frames.len() - 1;
        for (depth, frame) in frames.iter().enumerate() {
            let own = depth == innermost;
            let Some(function) = self.function(frame.entry) else {
                if own {
                    omit_cost(&mut self.loss.omitted_function_self, ticks);
                }
                omit_cost(&mut self.loss.omitted_function_inclusive, ticks);
                continue;
            };
            function.inclusive.add(ticks);
            if frame.approximate {
                function.approximate_inclusive.add(ticks);
            }
            if own {
                function.own.add(ticks);
                if frame.approximate {
                    function.approximate_own.add(ticks);
                }
            }
        }
        self.calls.charge(
            frames.iter().map(|frame| ProfileAddress {
                context: None,
                pc: frame.entry,
                bank: None,
            }),
            ticks,
        );
        self.stack = frames;
        match flow {
            ProfileFlow::Plain => {}
            ProfileFlow::Call(entry) => self.enter(entry),
            ProfileFlow::Return => self.leave(),
            ProfileFlow::CallThenIrq { callee, handler } => {
                self.enter(callee);
                self.enter(handler);
            }
            ProfileFlow::ReturnThenIrq { handler } => {
                self.leave();
                self.enter(handler);
            }
        }
    }

    fn view(&self, epoch: u64) -> ProfilerView {
        let mut pcs: Vec<ProfilePc> = self
            .pcs
            .iter()
            .map(|(&pc, cost)| ProfilePc {
                address: ProfileAddress {
                    context: None,
                    pc,
                    bank: None,
                },
                cost: cost.view(),
            })
            .collect();
        pcs.sort_unstable_by_key(|row| {
            (
                Reverse(row.cost.ticks),
                Reverse(row.cost.executions),
                row.address,
            )
        });
        let mut functions: Vec<ProfileFunction> = self
            .functions
            .iter()
            .map(|(&entry, row)| ProfileFunction {
                entry: ProfileAddress {
                    context: None,
                    pc: entry,
                    bank: None,
                },
                symbol: None,
                entries: row.entries,
                self_cost: row.own.view(),
                inclusive_cost: row.inclusive.view(),
                approximate_self: row.approximate_own.view(),
                approximate_inclusive: row.approximate_inclusive.view(),
            })
            .collect();
        functions.sort_unstable_by_key(|row| {
            (
                Reverse(row.self_cost.ticks),
                Reverse(row.self_cost.executions),
                row.entry,
            )
        });
        ProfilerView {
            epoch,
            through: self.through,
            gaps: self.gaps,
            tick_label: "16 MHz master ticks",
            cpus: vec![(
                api::CPU,
                ProfileCpu {
                    contexts: top_host_api::evidence::ContextDictionary::default(),
                    total: self.total.view(),
                    pcs,
                    functions,
                    calls: self.calls.view(),
                    resets: 0,
                    loss: self.loss.clone(),
                },
            )],
        }
    }
}

/// Opt-in rewindable per-function 65SC02 profiler owned by `LynxSharedObserver`.
#[derive(Default)]
pub(crate) struct LynxProfiler {
    enabled: bool,
    epoch: u64,
    state: ProfileState,
    staged: Vec<RetiredProfileInsn>,
    staged_dropped: u64,
    active: Option<ActiveProfileInsn>,
    pending_irq_entry: bool,
}

impl LynxProfiler {
    pub(crate) const fn is_active(&self) -> bool {
        self.enabled
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        self.epoch = self.epoch.wrapping_add(1);
        self.state.clear();
        self.staged.clear();
        self.staged_dropped = 0;
        self.active = None;
        self.pending_irq_entry = false;
    }

    pub(crate) fn clear(&mut self) -> Result<(), DebugError> {
        if !self.enabled {
            return Err(DebugError::Unavailable);
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.state.clear();
        self.staged.clear();
        self.staged_dropped = 0;
        self.active = None;
        self.pending_irq_entry = false;
        Ok(())
    }

    pub(crate) fn on_timeline_change(&mut self) {
        self.staged.clear();
        self.staged_dropped = 0;
        self.active = None;
        self.pending_irq_entry = false;
        if self.enabled {
            self.epoch = self.epoch.wrapping_add(1);
            self.state.clear();
        }
    }

    pub(crate) fn mark(&self) -> LynxProfilerMark {
        LynxProfilerMark {
            staged_len: self.staged.len(),
            staged_dropped: self.staged_dropped,
            active: self.active,
            pending_irq_entry: self.pending_irq_entry,
        }
    }

    pub(crate) fn rewind(&mut self, mark: &LynxProfilerMark) {
        self.staged.truncate(mark.staged_len);
        self.staged_dropped = mark.staged_dropped;
        self.active = mark.active;
        self.pending_irq_entry = mark.pending_irq_entry;
    }

    fn stage(&mut self, retired: RetiredProfileInsn) {
        if self.staged.len() < MAX_STAGED_PROFILE_EVENTS {
            self.staged.push(retired);
        } else {
            self.staged_dropped = self.staged_dropped.saturating_add(1);
        }
    }

    pub(crate) fn on_insn(&mut self, pc: u32, at: u64) {
        if !self.enabled {
            return;
        }
        let irq_entered = core::mem::take(&mut self.pending_irq_entry);
        if let Some(prev) = self.active.take() {
            let ticks = at.saturating_sub(prev.start_at);
            let flow = match (prev.opcode, irq_entered) {
                (Some(0x20), true) => {
                    let callee = if prev.operand_count >= 2 {
                        u32::from(u16::from_le_bytes(prev.operands))
                    } else {
                        pc
                    };
                    ProfileFlow::CallThenIrq {
                        callee,
                        handler: pc,
                    }
                }
                (Some(0x00), true) => ProfileFlow::CallThenIrq {
                    callee: pc,
                    handler: pc,
                },
                (Some(0x60 | 0x40), false) => ProfileFlow::Return,
                (Some(0x60 | 0x40), true) => ProfileFlow::ReturnThenIrq { handler: pc },
                (Some(0x20 | 0x00), false) | (_, true) => ProfileFlow::Call(pc),
                (_, false) => ProfileFlow::Plain,
            };
            self.stage(RetiredProfileInsn {
                pc: prev.pc,
                ticks,
                flow,
            });
        } else if irq_entered {
            self.stage(RetiredProfileInsn {
                pc,
                ticks: 0,
                flow: ProfileFlow::Call(pc),
            });
        }
        self.active = Some(ActiveProfileInsn {
            pc,
            start_at: at,
            opcode: None,
            operands: [0; 2],
            operand_count: 0,
        });
    }

    pub(crate) fn on_cpu_cycle(&mut self, event: &Apply) {
        if !self.enabled {
            return;
        }
        let (kind, _, byte, _) = decode_cpu_cycle(event);
        match kind {
            ACCESS_OPCODE => {
                if let Some(active) = &mut self.active
                    && active.opcode.is_none()
                {
                    active.opcode = Some(byte);
                }
            }
            ACCESS_OPERAND => {
                if let Some(active) = &mut self.active {
                    let count = usize::from(active.operand_count);
                    if count < active.operands.len() {
                        active.operands[count] = byte;
                        active.operand_count += 1;
                    }
                }
            }
            ACCESS_DISCARDED_OPCODE => {
                self.pending_irq_entry = true;
            }
            _ => {}
        }
    }

    pub(crate) fn commit(&mut self, cut: Time) {
        if !self.enabled {
            self.staged.clear();
            self.staged_dropped = 0;
            return;
        }
        for event in self.staged.drain(..) {
            self.state.retire(event);
        }
        if self.staged_dropped != 0 {
            self.state.loss.dropped_events = self
                .state
                .loss
                .dropped_events
                .saturating_add(self.staged_dropped);
            self.staged_dropped = 0;
            self.state.loss.stack_discontinuities =
                self.state.loss.stack_discontinuities.saturating_add(1);
            self.state.stack.clear();
        }
        self.state.through = Some(cut);
    }

    pub(crate) fn discard(&mut self) {
        self.staged.clear();
        self.staged_dropped = 0;
    }

    pub(crate) fn view(&self) -> Result<ProfilerView, DebugError> {
        if !self.enabled {
            return Err(DebugError::Unavailable);
        }
        Ok(self.state.view(self.epoch))
    }
}

// ---------------------------------------------------------------------------
// Rewindable last-writer table
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct PendingWriterOp {
    space: AddressSpace,
    offset: u64,
    write: AppliedWrite,
}

/// Opt-in rewindable last-writer tracker covering Lynx physical DRAM,
/// Cartridge NVRAM, and serial EEPROM.
#[derive(Default)]
pub(crate) struct LynxWriters {
    table: Option<PhysicalWriters>,
    pending: Vec<PendingWriterOp>,
}

impl LynxWriters {
    pub(crate) const fn is_active(&self) -> bool {
        self.table.is_some()
    }

    pub(crate) fn set_enabled(
        &mut self,
        enabled: bool,
        cut: Time,
        spaces: &[(AddressSpace, usize)],
    ) {
        self.pending.clear();
        if enabled {
            if self.table.is_none() {
                self.table = Some(PhysicalWriters::new(cut, spaces));
            }
        } else {
            self.table = None;
        }
    }

    pub(crate) fn on_timeline_change(&mut self, cut: Time) {
        self.pending.clear();
        if let Some(table) = &mut self.table {
            table.reset(cut);
        }
    }

    pub(crate) fn mark(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn rewind(&mut self, len: usize) {
        self.pending.truncate(len);
    }

    pub(crate) fn on_cpu_cycle(&mut self, event: &Apply, last_pc: Option<u16>) {
        if self.table.is_none() {
            return;
        }
        let (kind, addr, byte, target) = decode_cpu_cycle(event);
        if !matches!(kind, ACCESS_DATA_WRITE | ACCESS_STACK_PUSH) {
            return;
        }
        if !matches!(target, TARGET_RAM | TARGET_ROM) {
            return;
        }
        self.pending.push(PendingWriterOp {
            space: api::DRAM,
            offset: u64::from(addr),
            write: AppliedWrite {
                origin: last_pc.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
                    pc: u32::from(pc),
                }),
                source: api::CPU,
                lanes: 1,
                value: u64::from(byte),
                at: event.at,
            },
        });
    }

    pub(crate) fn on_suzy_write(&mut self, addr: u16, byte: u8, at: u64) {
        if self.table.is_none() {
            return;
        }
        self.pending.push(PendingWriterOp {
            space: api::DRAM,
            offset: u64::from(addr),
            write: AppliedWrite {
                origin: WriterOrigin::Dma { beat: at },
                source: api::SUZY,
                lanes: 1,
                value: u64::from(byte),
                at: Time::lynx(at),
            },
        });
    }

    pub(crate) fn on_cart_access(&mut self, event: &Apply, last_pc: Option<u16>) {
        if self.table.is_none() {
            return;
        }
        let Some((space, is_write, offset, byte)) = decode_cart_access(event) else {
            return;
        };
        if !is_write || !matches!(space, api::CART_NVRAM | api::EEPROM) {
            return;
        }
        self.pending.push(PendingWriterOp {
            space,
            offset,
            write: AppliedWrite {
                origin: last_pc.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
                    pc: u32::from(pc),
                }),
                source: api::CPU,
                lanes: 1,
                value: u64::from(byte),
                at: event.at,
            },
        });
    }

    pub(crate) fn record_external(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) {
        if let Some(table) = &mut self.table {
            table.record_bytes(
                space,
                address,
                bytes,
                AppliedWrite {
                    origin: WriterOrigin::DebugMutation,
                    source: api::CPU,
                    lanes: 1,
                    value: 0,
                    at,
                },
            );
        }
    }

    pub(crate) fn commit(&mut self, cut: Time) {
        if let Some(table) = &mut self.table {
            for op in self.pending.drain(..) {
                table.record_byte(op.space, op.offset, op.write);
            }
            table.retain(cut);
        } else {
            self.pending.clear();
        }
    }

    pub(crate) fn discard(&mut self) {
        self.pending.clear();
    }

    pub(crate) fn last_writer(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        self.table
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .last_writer(space, offset)
    }
}

// ---------------------------------------------------------------------------
// Session mutation transcript, freezes, and memory search
// ---------------------------------------------------------------------------

const fn physical_space(space: AddressSpace) -> Option<LynxMemorySpace> {
    match space {
        api::DRAM => Some(LynxMemorySpace::Dram),
        api::CART_NVRAM => Some(LynxMemorySpace::CartNvram),
        api::EEPROM => Some(LynxMemorySpace::Eeprom),
        _ => None,
    }
}

const fn host_space(space: LynxMemorySpace) -> AddressSpace {
    match space {
        LynxMemorySpace::Dram => api::DRAM,
        LynxMemorySpace::CartNvram => api::CART_NVRAM,
        LynxMemorySpace::Eeprom => api::EEPROM,
    }
}

const fn map_mutation_error(error: LynxMutationError) -> DebugError {
    match error {
        LynxMutationError::Provisional | LynxMutationError::Unavailable => DebugError::Unavailable,
        LynxMutationError::InvalidTarget => DebugError::InvalidTarget,
    }
}

fn register_id(poke: RegisterPoke) -> Result<LynxDebugRegister, DebugError> {
    match poke.master {
        api::CPU => match poke.name {
            "PC" => Ok(LynxDebugRegister::Pc),
            "A" => Ok(LynxDebugRegister::A),
            "X" => Ok(LynxDebugRegister::X),
            "Y" => Ok(LynxDebugRegister::Y),
            "S" => Ok(LynxDebugRegister::S),
            "P" => Ok(LynxDebugRegister::P),
            "MAPCTL" => Err(DebugError::Refused),
            _ => Err(DebugError::InvalidTarget),
        },
        api::SUZY | api::MIKEY => Err(DebugError::Refused),
        _ => Err(DebugError::InvalidTarget),
    }
}

const fn register_name(register: LynxDebugRegister) -> &'static str {
    match register {
        LynxDebugRegister::Pc => "PC",
        LynxDebugRegister::A => "A",
        LynxDebugRegister::X => "X",
        LynxDebugRegister::Y => "Y",
        LynxDebugRegister::S => "S",
        LynxDebugRegister::P => "P",
    }
}

fn split_changes(changes: Vec<MutationChange>) -> Vec<Vec<MutationChange>> {
    let mut groups = Vec::new();
    let mut group: Vec<MutationChange> = Vec::new();
    let mut bytes = 0usize;
    for change in changes {
        let len = match &change {
            MutationChange::Memory { before, .. } => before.len(),
            MutationChange::Register { .. } => 0,
        };
        if bytes + len > MAX_SINGLE_TXN_BYTES && !group.is_empty() {
            groups.push(core::mem::take(&mut group));
            bytes = 0;
        }
        bytes += len;
        group.push(change);
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

/// Physical ranges updated by an admitted memory edit, used to synchronize
/// last-writer attribution without coupling `LynxEditState` to the observer.
pub(crate) type AppliedPhysicalWrites = Vec<(AddressSpace, u64, Vec<u8>)>;

/// Session-only mutation log, general freeze table, and memory search state
/// for [`crate::LynxSession`] (`docs/debug-mutation.md`).
#[derive(Default)]
pub(crate) struct LynxEditState {
    log: MutationLog,
    freezes: Vec<FreezeEntry>,
    next_freeze: u64,
    search: Option<Box<Search>>,
}

impl LynxEditState {
    pub(crate) fn has_freezes(&self) -> bool {
        !self.freezes.is_empty()
    }

    pub(crate) fn on_timeline_change(&mut self) {
        self.search = None;
        self.log.mark_historical();
    }

    pub(crate) fn on_enter_claim(&mut self) {
        self.search = None;
        self.freezes.clear();
        self.log.mark_historical();
    }

    fn account(
        &mut self,
        system: &System<Lynx>,
        changes: Vec<MutationChange>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) {
        let cut = system.cut();
        let epoch = system.lynx_debug_epoch();
        let entries = split_changes(changes)
            .into_iter()
            .map(|batch| TranscriptEntry {
                seq: 0,
                cut,
                epoch,
                origin,
                changes: batch,
            })
            .collect();
        self.log.append_batch(entries, kind);
    }

    fn resolve_writes(
        system: &System<Lynx>,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<Vec<LynxMemoryWrite>, DebugError> {
        if let Some(phys) = physical_space(space) {
            return Ok(vec![LynxMemoryWrite {
                space: phys,
                offset: address,
                bytes: bytes.to_vec(),
            }]);
        }
        match space {
            api::BUS => {}
            api::CART_ROM | api::BOOT_ROM | api::MIKEY_REGS | api::SUZY_REGS => {
                return Err(DebugError::Refused);
            }
            _ => return Err(DebugError::Unsupported),
        }
        let len_u64 = u64::try_from(bytes.len()).map_err(|_| DebugError::InvalidTarget)?;
        let end = address
            .checked_add(len_u64)
            .filter(|&end| end <= 0x1_0000)
            .ok_or(DebugError::InvalidTarget)?;
        // Every byte in a logical BUS edit must decode to underlying DRAM under
        // live MAPCTL; Boot ROM, MAPCTL, Mikey, and Suzy refuse the whole batch.
        for offset in address..end {
            let addr16 = u16::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
            if system.lynx_decode_address(addr16) != LynxMappedTarget::Dram {
                return Err(DebugError::Refused);
            }
        }
        Ok(vec![LynxMemoryWrite {
            space: LynxMemorySpace::Dram,
            offset: address,
            bytes: bytes.to_vec(),
        }])
    }

    fn read_range(
        system: &System<Lynx>,
        space: AddressSpace,
        address: u64,
        len: usize,
    ) -> Option<Vec<u8>> {
        if let Some(phys) = physical_space(space) {
            return system.lynx_debug_read_memory(phys, address, len).ok();
        }
        if space == api::BUS {
            let len_u64 = u64::try_from(len).ok()?;
            let end = address.checked_add(len_u64)?;
            if end > 0x1_0000 {
                return None;
            }
            for offset in address..end {
                let addr16 = u16::try_from(offset).ok()?;
                if system.lynx_decode_address(addr16) != LynxMappedTarget::Dram {
                    return None;
                }
            }
            return system
                .lynx_debug_read_memory(LynxMemorySpace::Dram, address, len)
                .ok();
        }
        None
    }

    fn apply_memory(
        &mut self,
        system: &mut System<Lynx>,
        writes: &[LynxMemoryWrite],
        record_space: Option<AddressSpace>,
        origin: MutationOrigin,
        kind: EntryKind,
    ) -> Result<AppliedPhysicalWrites, DebugError> {
        let applied = system
            .lynx_debug_write_memory(writes)
            .map_err(map_mutation_error)?;
        if applied.is_empty() {
            return Ok(Vec::new());
        }
        let mut physical_updates = Vec::with_capacity(applied.len());
        let mut changes = Vec::with_capacity(applied.len());
        for LynxMemoryChange {
            space,
            offset,
            before,
            after,
        } in applied
        {
            let phys_space = host_space(space);
            physical_updates.push((phys_space, offset, after.clone()));
            changes.push(MutationChange::Memory {
                space: record_space.unwrap_or(phys_space),
                address: offset,
                before,
                after,
            });
        }
        self.account(system, changes, origin, kind);
        Ok(physical_updates)
    }

    fn apply_registers(
        &mut self,
        system: &mut System<Lynx>,
        pokes: &[(LynxDebugRegister, u32)],
        kind: EntryKind,
    ) -> Result<bool, DebugError> {
        let applied = system
            .lynx_debug_poke_registers(pokes)
            .map_err(map_mutation_error)?;
        if applied.is_empty() {
            return Ok(false);
        }
        let changes = applied
            .into_iter()
            .map(
                |LynxRegisterChange {
                     register,
                     before,
                     after,
                 }| MutationChange::Register {
                    master: api::CPU,
                    name: register_name(register),
                    before: u64::from(before),
                    after: u64::from(after),
                },
            )
            .collect();
        self.account(system, changes, MutationOrigin::RegisterPoke, kind);
        Ok(true)
    }

    pub(crate) fn edit_memory(
        &mut self,
        system: &mut System<Lynx>,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<AppliedPhysicalWrites, DebugError> {
        if bytes.len() > MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let writes = Self::resolve_writes(system, space, address, bytes)?;
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        let record_space = (space == api::BUS).then_some(api::BUS);
        self.apply_memory(system, &writes, record_space, origin, EntryKind::Normal)
    }

    pub(crate) fn poke_registers(
        &mut self,
        system: &mut System<Lynx>,
        pokes: &[RegisterPoke],
    ) -> Result<bool, DebugError> {
        if pokes.is_empty() {
            return Ok(false);
        }
        let mut plan = Vec::with_capacity(pokes.len());
        for &poke in pokes {
            let id = register_id(poke)?;
            let value = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
            plan.push((id, value));
        }
        self.apply_registers(system, &plan, EntryKind::Normal)
    }

    pub(crate) fn undo_redo(
        &mut self,
        system: &mut System<Lynx>,
        undo: bool,
    ) -> Result<AppliedPhysicalWrites, DebugError> {
        let batch = self.log.head_batch(system.cut(), system.lynx_debug_epoch());
        let Some(head) = batch.first() else {
            return Err(DebugError::Unavailable);
        };
        if (head.kind != EntryKind::Undo) != undo {
            return Err(DebugError::Unavailable);
        }
        let origin = head.entry.origin;
        let changes: Vec<MutationChange> = batch
            .iter()
            .flat_map(|stored| stored.entry.changes.iter().cloned())
            .collect();
        let mut writes = Vec::new();
        let mut record_bus = false;
        let mut all_bus = true;
        let mut pokes = Vec::new();
        for change in &changes {
            match change {
                MutationChange::Memory {
                    space,
                    address,
                    before,
                    after,
                } => {
                    let current = Self::read_range(system, *space, *address, after.len())
                        .ok_or(DebugError::Unavailable)?;
                    if current != *after {
                        return Err(DebugError::Unavailable);
                    }
                    if *space == api::BUS {
                        record_bus = true;
                    } else {
                        all_bus = false;
                    }
                    let resolved = Self::resolve_writes(system, *space, *address, before)
                        .map_err(|_| DebugError::Unavailable)?;
                    writes.extend(resolved);
                }
                MutationChange::Register {
                    master,
                    name,
                    before,
                    after,
                } => {
                    let id = register_id(RegisterPoke {
                        master: *master,
                        name,
                        value: *before,
                    })?;
                    if u64::from(system.lynx_debug_register(id)) != *after {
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
        if !writes.is_empty() && !pokes.is_empty() {
            return Err(DebugError::Unsupported);
        }
        if !writes.is_empty() {
            let record_space = (record_bus && all_bus).then_some(api::BUS);
            let applied = self.apply_memory(system, &writes, record_space, origin, kind)?;
            if applied.is_empty() {
                return Err(DebugError::Unavailable);
            }
            return Ok(applied);
        }
        if !self.apply_registers(system, &pokes, kind)? {
            return Err(DebugError::Unavailable);
        }
        Ok(Vec::new())
    }

    #[must_use]
    pub(crate) fn transcript(&self, system: &System<Lynx>) -> TranscriptView {
        self.log.view(system.cut(), system.lynx_debug_epoch())
    }

    fn search_bytes(system: &System<Lynx>, space: AddressSpace) -> Result<Vec<u8>, DebugError> {
        let phys = physical_space(space).ok_or(DebugError::InvalidTarget)?;
        let len = system
            .lynx_writable_memory_len(phys)
            .ok_or(DebugError::Unavailable)?;
        system
            .lynx_debug_read_memory(phys, 0, len)
            .map_err(map_mutation_error)
    }

    pub(crate) fn search_start(
        &mut self,
        system: &System<Lynx>,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        let storage = Self::search_bytes(system, request.space)?;
        let search = Search::start(request, system.cut(), &storage)?;
        let summary = search.summary();
        self.search = Some(Box::new(search));
        Ok(summary)
    }

    pub(crate) fn search_refine(
        &mut self,
        system: &System<Lynx>,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let space = self.search.as_ref().ok_or(DebugError::Unavailable)?.space();
        let storage = Self::search_bytes(system, space)?;
        let search = self.search.as_mut().ok_or(DebugError::Unavailable)?;
        search.refine(refinement, system.cut(), &storage)
    }

    pub(crate) fn search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    pub(crate) fn search_clear(&mut self) {
        self.search = None;
    }

    pub(crate) fn freeze_search_result(
        &mut self,
        system: &System<Lynx>,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let space = self.search.as_ref().ok_or(DebugError::Unavailable)?.space();
        let storage = Self::search_bytes(system, space)?;
        let width = self
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .verify_freeze(revision, system.cut(), address, &storage)?;
        self.add_freeze(system, space, address, width)
    }

    pub(crate) fn add_freeze(
        &mut self,
        system: &System<Lynx>,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        let Some(phys) = physical_space(space) else {
            return if matches!(
                space,
                api::BUS | api::CART_ROM | api::BOOT_ROM | api::MIKEY_REGS | api::SUZY_REGS
            ) {
                Err(DebugError::Refused)
            } else {
                Err(DebugError::Unsupported)
            };
        };
        let len_usize = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if len_usize == 0 {
            return Err(DebugError::InvalidTarget);
        }
        let image = system
            .lynx_debug_read_memory(phys, address, len_usize)
            .map_err(map_mutation_error)?;
        let total_bytes: usize = self.freezes.iter().map(|entry| entry.bytes.len()).sum();
        if self.freezes.len() >= MAX_FREEZE_ENTRIES
            || len_usize > MAX_FREEZE_BYTES.saturating_sub(total_bytes)
        {
            return Err(DebugError::QueueFull);
        }
        let id = self.next_freeze.max(1);
        self.next_freeze = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        self.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes: image,
        });
        Ok(id)
    }

    pub(crate) fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let index = self
            .freezes
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        let _ = self.freezes.remove(index);
        Ok(())
    }

    #[must_use]
    pub(crate) fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes.clone()
    }

    pub(crate) fn clear_freezes(&mut self) {
        self.freezes.clear();
    }

    /// Reassert every registered freeze as one atomic transaction at a field
    /// boundary. Later freezes win overlaps; a no-change reassertion counts nothing.
    pub(crate) fn reassert_freezes(&mut self, system: &mut System<Lynx>) -> AppliedPhysicalWrites {
        if self.freezes.is_empty() {
            return Vec::new();
        }
        let mut image: BTreeMap<(u32, u64), u8> = BTreeMap::new();
        for freeze in &self.freezes {
            if physical_space(freeze.space).is_none() {
                continue;
            }
            for (index, &byte) in (0_u64..).zip(&freeze.bytes) {
                image.insert((freeze.space.0, freeze.address + index), byte);
            }
        }
        let mut writes: Vec<LynxMemoryWrite> = Vec::new();
        for ((space_id, offset), byte) in image {
            let Some(space) = physical_space(AddressSpace(space_id)) else {
                continue;
            };
            if let Some(last) = writes.last_mut()
                && last.space == space
                && u64::try_from(last.bytes.len()).is_ok_and(|len| last.offset + len == offset)
                && last.bytes.len() < MAX_SINGLE_TXN_BYTES
            {
                last.bytes.push(byte);
            } else {
                writes.push(LynxMemoryWrite {
                    space,
                    offset,
                    bytes: vec![byte],
                });
            }
        }
        self.apply_memory(
            system,
            &writes,
            None,
            MutationOrigin::Freeze,
            EntryKind::Normal,
        )
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use core::num::NonZeroU64;

    use top_core::{
        cartridge::lynx::{
            Bank, BankKind, Eeprom, EepromChip, EepromOrg, Format, Geometry, ResolveOptions,
            resolve,
        },
        lynx::{LynxBoot, LynxConfig},
    };
    use top_host_api::{
        AccessKind, AccessPhase, AccessSpace, AudioSink, CdlConfig, CdlFlags, CoreSession,
        DebugError, Effect, EffectSink, EnhancementClass, ExecutionPhase, FrameOutputs, LastWriter,
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRefinement,
        MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth, MutationChange,
        MutationOrigin, PcmBatch, RegisterPoke, Rule, RuleAction, RuleSelector, RunControl,
        RunOutcome, Time, TraceConfig, VideoOut, WriterOrigin, lynx as api,
    };

    use crate::{IntegrityClaim, LynxCollectorFlags, LynxInitialSaves, LynxSession};

    #[derive(Default)]
    struct DiscardAudio;

    impl AudioSink for DiscardAudio {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    struct DiscardEffects;

    impl EffectSink for DiscardEffects {
        fn stage(&mut self, _: Effect) {}
    }

    const CONTROL: RunControl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };

    fn run_frame(session: &mut LynxSession) -> RunOutcome {
        let mut audio = DiscardAudio;
        let mut effects = DiscardEffects;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        session.run_frame(CONTROL, &mut out)
    }

    fn run_one_frame(session: &mut LynxSession) {
        assert_eq!(run_frame(session), RunOutcome::FrameDone);
    }

    fn bll_session(code: &[u8]) -> LynxSession {
        let len = u16::try_from(10 + code.len())
            .expect("bll length")
            .to_be_bytes();
        let mut image = vec![
            0x80, 0x08, 0x02, 0x00, len[0], len[1], b'B', b'S', b'9', b'3',
        ];
        image.extend_from_slice(code);
        let cart = resolve(&image, ResolveOptions::default()).expect("resolve BLL");
        LynxSession::boot(
            &cart,
            LynxConfig::default(),
            None,
            LynxInitialSaves::default(),
            None,
            NonZeroU64::MIN,
        )
        .expect("boot BLL")
    }

    fn cart_with_nvram_and_eeprom() -> LynxSession {
        let mut boot_rom = [0xea; 512];
        boot_rom[..3].copy_from_slice(&[0x4c, 0x00, 0xfe]);
        boot_rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());

        // Bank 0 (64 KiB) + Bank 0A (64 KiB) ROM + Bank 1 (8 KiB) PersistentRam + 93C46 x16 EEPROM.
        let mut rom = vec![0u8; 131_072];
        for page in 0..256usize {
            let bank0 = page * 256;
            rom[bank0] = u8::try_from(page & 0xff).expect("page tag");
            rom[bank0 + 1] = 0x10;
            let bank0a = 65_536 + page * 256;
            rom[bank0a] = u8::try_from(page & 0xff).expect("page tag");
            rom[bank0a + 1] = 0xa0;
        }
        let geometry = Geometry {
            banks: [
                Bank {
                    kind: BankKind::Rom,
                    blocks: 256,
                    page_size: 256,
                },
                Bank {
                    kind: BankKind::Rom,
                    blocks: 256,
                    page_size: 256,
                },
                Bank {
                    kind: BankKind::PersistentRam,
                    blocks: 256,
                    page_size: 32,
                },
                Bank::default(),
            ],
        };
        let resolved = resolve(
            &rom,
            ResolveOptions {
                format: Some(Format::Lyx),
                geometry: Some(geometry),
                eeprom: Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16)),
                ..ResolveOptions::default()
            },
        )
        .expect("resolve cart");
        LynxSession::boot(
            &resolved,
            LynxConfig::default(),
            Some(LynxBoot::synthetic(boot_rom)),
            LynxInitialSaves::default(),
            None,
            NonZeroU64::MIN,
        )
        .expect("boot cart")
    }

    /// Synthetic 65SC02 program loaded at $0200:
    ///   $0200: LDA #$11
    ///   $0202: STA $80
    ///   $0204: LDA $80
    ///   $0206: INC $80
    ///   $0208: JSR $020E
    ///   $020B: BRA $0204
    ///   $020D: NOP
    ///   $020E: INX
    ///   $020F: RTS
    const CDL_TRACE_PROGRAM: &[u8] = &[
        0xa9, 0x11, 0x85, 0x80, 0xa5, 0x80, 0xe6, 0x80, 0x20, 0x0e, 0x02, 0x80, 0xf7, 0xea, 0xe8,
        0x60,
    ];

    /// Synthetic 65SC02 program loaded at $0200 that increments $0080 once and halts in a loop:
    ///   $0200: E6 80     INC $80
    ///   $0202: 80 FE     BRA $0202
    const INC_ONCE_PROGRAM: &[u8] = &[0xe6, 0x80, 0x80, 0xfe];

    /// Synthetic 65SC02 program loaded at $0200 that continuously writes $99 to $0080:
    ///   $0200: A9 99     LDA #$99
    ///   $0202: 85 80     STA $80
    ///   $0204: 80 FA     BRA $0200
    const OVERWRITE_99_PROGRAM: &[u8] = &[0xa9, 0x99, 0x85, 0x80, 0x80, 0xfa];

    /// Synthetic 65SC02 program loaded at $0200 exercising JSR/RTS + Timer 0 IRQ/RTI:
    ///   $0200: install $0222 at $FFFE/$FFFF, clear INTRST bit 0, enable Timer 0 IRQ, CLI
    ///   $0215: JSR $021D; NOP; NOP; BRA $0215
    ///   $021D: INX; INY; NOP; NOP; RTS
    ///   $0222: PHA; LDA #$01; STA $FD80; PLA; RTI
    const PROFILER_IRQ_PROGRAM: &[u8] = &[
        0xa9, 0x22, 0x8d, 0xfe, 0xff, 0xa9, 0x02, 0x8d, 0xff, 0xff, 0xa9, 0x01, 0x8d, 0x80, 0xfd,
        0xa9, 0x98, 0x8d, 0x01, 0xfd, 0x58, 0x20, 0x1d, 0x02, 0xea, 0xea, 0x80, 0xf9, 0xea, 0xe8,
        0xc8, 0xea, 0xea, 0x60, 0x48, 0xa9, 0x01, 0x8d, 0x80, 0xfd, 0x68, 0x40,
    ];

    #[test]
    fn lynx_memory_spaces_peek_mapctl_cart_banks_nvram_and_eeprom_side_effect_free() {
        let mut session = cart_with_nvram_and_eeprom();
        let before_hash = session.state_hash().unwrap();
        let before_cart = session.lynx_cart_debug();

        // MAPCTL = $00 at cold boot overlays Boot ROM at $FE00..=$FFFF, while
        // DRAM reads underlying physical DRAM directly.
        let mut bus_boot = [0u8; 3];
        let mut dram_hi = [0u8; 3];
        let mut boot = [0u8; 3];
        {
            let probe = session.probe().unwrap();
            assert_eq!(
                probe.editable_spaces(),
                vec![api::DRAM, api::CART_NVRAM, api::EEPROM]
            );
            assert_eq!(probe.memory_len(api::CART_ROM), Some(131_072));
            assert_eq!(probe.memory_len(api::CART_NVRAM), Some(8_192));
            assert_eq!(probe.memory_len(api::EEPROM), Some(128));

            probe.peek(api::BUS, 0xfe00, &mut bus_boot).unwrap();
            probe.peek(api::BOOT_ROM, 0, &mut boot).unwrap();
            probe.peek(api::DRAM, 0xfe00, &mut dram_hi).unwrap();
            assert_eq!(bus_boot, [0x4c, 0x00, 0xfe]);
            assert_eq!(boot, bus_boot);
            let mut bus_lo = [0u8; 3];
            let mut dram_lo = [0u8; 3];
            probe.peek(api::BUS, 0x0080, &mut bus_lo).unwrap();
            probe.peek(api::DRAM, 0x0080, &mut dram_lo).unwrap();
            assert_eq!(bus_lo, dram_lo);
            assert_eq!(dram_hi.len(), 3);

            let mut nvram = [0u8; 4];
            probe.peek(api::CART_NVRAM, 0, &mut nvram).unwrap();
            assert_eq!(nvram, [0x00; 4]);

            let mut eeprom = [0u8; 4];
            probe.peek(api::EEPROM, 0, &mut eeprom).unwrap();
            assert_eq!(eeprom, [0xff; 4]);
        }

        // Cartridge ROM peek by bank and page (Bank 0, Bank 0A, and Bank 1 NVRAM).
        let mut page_buf = [0u8; 4];
        assert_eq!(session.lynx_peek_cart_page(0, 7, 0, &mut page_buf), Ok(4));
        assert_eq!(&page_buf[..2], &[7, 0x10]);
        assert_eq!(session.lynx_peek_cart_page(1, 7, 0, &mut page_buf), Ok(4));
        assert_eq!(&page_buf[..2], &[7, 0xa0]);
        assert_eq!(session.lynx_peek_cart_page(2, 0, 0, &mut page_buf), Ok(4));
        assert_eq!(page_buf, [0x00; 4]);
        assert_eq!(
            session.lynx_peek_cart_page(3, 0, 0, &mut page_buf),
            Err(DebugError::InvalidTarget)
        );

        assert_eq!(session.lynx_cart_debug(), before_cart);
        assert_eq!(session.state_hash().unwrap(), before_hash);
    }

    #[test]
    #[allow(clippy::too_many_lines)] // Verifies AC #1 across memory, registers, undo, and claims.
    fn lynx_mutation_recorded_undoable_and_excluded_from_integrity_claims() {
        let mut session = cart_with_nvram_and_eeprom();
        let mut orig_dram = [0u8; 2];
        session
            .probe()
            .unwrap()
            .peek(api::DRAM, 0x0080, &mut orig_dram)
            .unwrap();
        let next_dram = [orig_dram[0].wrapping_add(1), orig_dram[1].wrapping_add(2)];

        // 1. DRAM edit is recorded, counted once, no-op ignored, undoable & redoable.
        session
            .probe()
            .unwrap()
            .edit_memory(api::DRAM, 0x0080, &next_dram)
            .unwrap();
        assert_eq!(session.outside_writes(), 1);
        assert!(
            session
                .integrity()
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
        let view = session.probe().unwrap().mutation_transcript().unwrap();
        assert_eq!(view.entries.len(), 1);
        assert!(view.can_undo);
        assert!(!view.can_redo);
        assert_eq!(view.entries[0].origin, MutationOrigin::UserEdit);
        assert_eq!(
            view.entries[0].changes,
            vec![MutationChange::Memory {
                space: api::DRAM,
                address: 0x0080,
                before: orig_dram.to_vec(),
                after: next_dram.to_vec(),
            }]
        );

        // No-op write leaves outside_writes and transcript untouched.
        session
            .probe()
            .unwrap()
            .edit_memory(api::DRAM, 0x0080, &next_dram)
            .unwrap();
        assert_eq!(session.outside_writes(), 1);
        assert_eq!(
            session
                .probe()
                .unwrap()
                .mutation_transcript()
                .unwrap()
                .entries
                .len(),
            1
        );

        // Undo restores original bytes; redo reapplies.
        session.probe().unwrap().undo_mutation().unwrap();
        let mut check = [0u8; 2];
        session
            .probe()
            .unwrap()
            .peek(api::DRAM, 0x0080, &mut check)
            .unwrap();
        assert_eq!(check, orig_dram);
        let after_undo = session.probe().unwrap().mutation_transcript().unwrap();
        assert!(!after_undo.can_undo);
        assert!(after_undo.can_redo);

        session.probe().unwrap().redo_mutation().unwrap();
        session
            .probe()
            .unwrap()
            .peek(api::DRAM, 0x0080, &mut check)
            .unwrap();
        assert_eq!(check, next_dram);

        // 2. Logical BUS write resolves DRAM and atomically refuses overlays (Suzy/Mikey/ROM/MAPCTL).
        let before_refusal = session.outside_writes();
        let mut snap_fbff = [0u8; 1];
        session
            .probe()
            .unwrap()
            .peek(api::DRAM, 0xfbff, &mut snap_fbff)
            .unwrap();
        assert_eq!(
            session.probe().unwrap().edit_memory(
                api::BUS,
                0xfbff,
                &[snap_fbff[0].wrapping_add(1), 0x55]
            ),
            Err(DebugError::Refused)
        );
        let mut after_fbff = [0u8; 1];
        session
            .probe()
            .unwrap()
            .peek(api::DRAM, 0xfbff, &mut after_fbff)
            .unwrap();
        assert_eq!(after_fbff, snap_fbff);
        assert_eq!(session.outside_writes(), before_refusal);
        assert_eq!(
            session
                .probe()
                .unwrap()
                .edit_memory(api::CART_ROM, 0, &[0x99]),
            Err(DebugError::Refused)
        );

        // 3. NVRAM and EEPROM edits are recorded and undoable.
        session
            .probe()
            .unwrap()
            .edit_memory(api::CART_NVRAM, 4, &[0x12, 0x34])
            .unwrap();
        session
            .probe()
            .unwrap()
            .edit_memory(api::EEPROM, 2, &[0xab, 0xcd])
            .unwrap();
        let mut ee = [0u8; 2];
        session
            .probe()
            .unwrap()
            .peek(api::EEPROM, 2, &mut ee)
            .unwrap();
        assert_eq!(ee, [0xab, 0xcd]);
        session.probe().unwrap().undo_mutation().unwrap();
        session
            .probe()
            .unwrap()
            .peek(api::EEPROM, 2, &mut ee)
            .unwrap();
        assert_eq!(ee, [0xff, 0xff]);

        // 4. 65SC02 register pokes (on quiescent BLL cut) mask P, record, and undo.
        let mut bll = bll_session(CDL_TRACE_PROGRAM);
        let orig_a = bll.lynx_cpu_debug().registers.a;
        let orig_p = bll.lynx_cpu_debug().registers.p;
        bll.probe()
            .unwrap()
            .poke_registers(&[
                RegisterPoke {
                    master: api::CPU,
                    name: "A",
                    value: 0x5a,
                },
                RegisterPoke {
                    master: api::CPU,
                    name: "P",
                    value: 0xff,
                },
            ])
            .unwrap();
        assert_eq!(bll.lynx_cpu_debug().registers.a, 0x5a);
        assert_eq!(bll.lynx_cpu_debug().registers.p, 0xcf);
        assert_eq!(
            bll.probe().unwrap().poke_register(RegisterPoke {
                master: api::CPU,
                name: "MAPCTL",
                value: 0,
            }),
            Err(DebugError::Refused)
        );
        bll.probe().unwrap().undo_mutation().unwrap();
        assert_eq!(bll.lynx_cpu_debug().registers.a, orig_a);
        assert_eq!(bll.lynx_cpu_debug().registers.p, orig_p);
        assert_eq!(
            bll.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(DebugError::IntegrityRequiresColdBoot)
        );

        // 5. Under every integrity claim, mutations and debug tools are refused,
        // and opening the debugger leaves the claim cleanly.
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let mut claimed = bll_session(CDL_TRACE_PROGRAM);
            claimed.enter_claim_for_test(claim);
            assert!(claimed.probe().is_none());
            assert_eq!(
                claimed.debug_write_dram(0x80, 0x99),
                Err(DebugError::Refused)
            );
            assert_eq!(
                claimed.set_lynx_collectors(LynxCollectorFlags::MEMORY_TOOLS),
                Err(DebugError::Refused)
            );
            claimed.open_debugger_leaving_claim().unwrap();
            assert_eq!(claimed.active_integrity_claim(), None);
            assert!(claimed.probe().is_some());
            assert_eq!(
                claimed.enter_integrity_claim(claim),
                Err(DebugError::IntegrityRequiresColdBoot)
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)] // End-to-end split/restore CDL and trace parity.
    fn lynx_cdl_and_trace_survive_split_and_restore_cleanly() {
        let mut straight = bll_session(CDL_TRACE_PROGRAM);
        let mut split = bll_session(CDL_TRACE_PROGRAM);
        let trace_cfg = TraceConfig {
            capacity: 2048,
            cpus: api::CPU_MASK,
            capture_registers: true,
        };
        let cdl_cfg = CdlConfig {
            cpus: api::CPU_MASK,
        };

        for s in [&mut straight, &mut split] {
            let probe = s.probe().unwrap();
            probe.set_trace_logging(Some(trace_cfg)).unwrap();
            probe.set_cdl_logging(Some(cdl_cfg)).unwrap();
        }

        // Part A: Split mid-instruction (on operand fetch at $0209 of JSR $020E)
        // and resume to the exact same field end.
        let wp = split
            .probe()
            .unwrap()
            .set_rule(Rule {
                source: api::CPU,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(api::DRAM),
                    addresses: 0x0209..=0x0209,
                    kind: AccessKind::Read,
                    lanes: 1,
                    phase: AccessPhase::Pre,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                },
            })
            .unwrap();
        let RunOutcome::Stopped(stop) = run_frame(&mut split) else {
            panic!("expected mid-instruction watchpoint stop");
        };
        assert!(!stop.stops.is_empty());
        split.probe().unwrap().clear_rule(wp).unwrap();

        run_one_frame(&mut straight);
        run_one_frame(&mut split);

        assert_eq!(split.cut(), straight.cut());
        assert_eq!(split.digests(), straight.digests());
        assert_eq!(split.state_hash().unwrap(), straight.state_hash().unwrap());

        let straight_trace = straight.probe().unwrap().trace_log().unwrap();
        let split_trace = split.probe().unwrap().trace_log().unwrap();
        assert!(!straight_trace.entries.is_empty());
        assert_eq!(split_trace.entries, straight_trace.entries);
        assert_eq!(split_trace.total_recorded, straight_trace.total_recorded);
        assert!(split_trace.entries.iter().all(|entry| entry.len > 0));

        let straight_cdl = straight
            .probe()
            .unwrap()
            .cdl_read(api::DRAM, 0x0000, 0x0220)
            .unwrap();
        let split_cdl = split
            .probe()
            .unwrap()
            .cdl_read(api::DRAM, 0x0000, 0x0220)
            .unwrap();
        assert_eq!(split_cdl, straight_cdl);
        assert_eq!(
            split.probe().unwrap().cdl_summary().unwrap(),
            straight.probe().unwrap().cdl_summary().unwrap()
        );
        // Verify exact CDL byte classifications from CDL_TRACE_PROGRAM:
        // $0200 (LDA #$11): CODE, $0201: OPERAND, $0080: DATA_READ | DATA_WRITE,
        // $020D (unreachable NOP): NONE, $020E (INX in helper): CODE.
        assert_eq!(split_cdl[0x0200], CdlFlags::CODE);
        assert_eq!(split_cdl[0x0201], CdlFlags::OPERAND);
        assert!(split_cdl[0x0080].contains(CdlFlags::DATA_READ | CdlFlags::DATA_WRITE));
        assert_eq!(split_cdl[0x020d], CdlFlags::NONE);
        assert_eq!(split_cdl[0x020e], CdlFlags::CODE);

        // Part B: Checkpoint / restore preserves CDL flags, bumps epochs, and keeps
        // trace and CDL completely uncorrupted on continued execution.
        let mut checkpoint = split.checkpoint().unwrap();
        let cdl_epoch_before = split.probe().unwrap().cdl_summary().unwrap().epoch;
        let trace_epoch_before = split.probe().unwrap().trace_log().unwrap().epoch;

        run_one_frame(&mut split);
        split.restore_checkpoint(&mut checkpoint).unwrap();

        assert_eq!(split.probe().unwrap().cdl_config(), Some(cdl_cfg));
        assert_eq!(split.probe().unwrap().trace_config(), Some(trace_cfg));
        assert!(split.probe().unwrap().cdl_summary().unwrap().epoch > cdl_epoch_before);
        assert!(split.probe().unwrap().trace_log().unwrap().epoch > trace_epoch_before);
        assert!(
            split
                .probe()
                .unwrap()
                .trace_log()
                .unwrap()
                .entries
                .is_empty()
        );
        assert_eq!(
            split
                .probe()
                .unwrap()
                .cdl_read(api::DRAM, 0x0200, 1)
                .unwrap()[0],
            CdlFlags::CODE
        );

        run_one_frame(&mut split);
        let resumed_trace = split.probe().unwrap().trace_log().unwrap();
        assert!(!resumed_trace.entries.is_empty());
        assert!(resumed_trace.entries.iter().all(|entry| entry.len > 0));
        assert_eq!(
            split
                .probe()
                .unwrap()
                .cdl_read(api::DRAM, 0x020e, 1)
                .unwrap()[0],
            CdlFlags::CODE
        );
    }

    #[test]
    fn a_freeze_arms_the_probe_and_a_search_does_not() {
        use top_host_api::{
            MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
            MemorySearchSignedness, MemorySearchWidth,
        };

        let mut session = bll_session(OVERWRITE_99_PROGRAM);
        assert!(!session.probe().unwrap().armed());
        let request = MemorySearchRequest {
            space: api::DRAM,
            address: 0x80,
            len: 32,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Unknown,
        };
        session
            .probe()
            .unwrap()
            .memory_search_start(request)
            .unwrap();
        assert!(session.probe().unwrap().memory_search_page(0, 1).is_ok());
        assert!(!session.probe().unwrap().armed());

        let id = session
            .probe()
            .unwrap()
            .add_freeze(api::DRAM, 0x80, 1)
            .unwrap();
        assert!(session.probe().unwrap().armed());
        run_one_frame(&mut session);
        assert!(session.probe().unwrap().armed());
        session.probe().unwrap().remove_freeze(id).unwrap();
        assert!(!session.probe().unwrap().armed());
    }

    #[test]
    #[allow(clippy::too_many_lines)] // Exercises search, freeze, last-writer, profiler, and zero-cost Play.
    fn lynx_search_freeze_last_writer_and_profiler_jsr_rts_irq() {
        // 1. Search, refine, freeze from search result, and freeze reassertion at field end.
        let mut s = bll_session(INC_ONCE_PROGRAM);
        s.probe()
            .unwrap()
            .edit_memory(api::DRAM, 0x0080, &[0x10])
            .unwrap();
        let summary = s
            .probe()
            .unwrap()
            .memory_search_start(MemorySearchRequest {
                space: api::DRAM,
                address: 0x0080,
                len: 0x20,
                format: MemorySearchFormat {
                    width: MemorySearchWidth::Byte,
                    endian: MemorySearchEndian::Little,
                    signedness: MemorySearchSignedness::Unsigned,
                },
                initial: MemorySearchInitial::Exact(0x10),
            })
            .unwrap();
        assert_eq!(summary.total, 1);

        // Frame 1 executes INC $80 once ($10 -> $11), then spins.
        run_one_frame(&mut s);
        let refined = s
            .probe()
            .unwrap()
            .memory_search_refine(MemorySearchRefinement::Increased)
            .unwrap();
        assert_eq!(refined.total, 1);
        let page = s.probe().unwrap().memory_search_page(0, 8).unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].address, 0x0080);
        assert_eq!(page.rows[0].value, 0x11);

        let freeze_id = s
            .probe()
            .unwrap()
            .freeze_memory_search_result(&refined.revision, 0x0080)
            .unwrap();
        assert_eq!(s.probe().unwrap().freezes().len(), 1);
        s.probe().unwrap().remove_freeze(freeze_id).unwrap();
        assert!(s.probe().unwrap().freezes().is_empty());

        // Verify freeze reassertion against a guest actively overwriting $0080 with $99.
        let mut frozen = bll_session(OVERWRITE_99_PROGRAM);
        frozen
            .probe()
            .unwrap()
            .edit_memory(api::DRAM, 0x0080, &[0x11])
            .unwrap();
        let fid = frozen
            .probe()
            .unwrap()
            .add_freeze(api::DRAM, 0x0080, 1)
            .unwrap();
        run_one_frame(&mut frozen);
        let mut after_freeze = [0u8; 1];
        frozen
            .probe()
            .unwrap()
            .peek(api::DRAM, 0x0080, &mut after_freeze)
            .unwrap();
        assert_eq!(after_freeze[0], 0x11);
        let transcript = frozen.probe().unwrap().mutation_transcript().unwrap();
        assert_eq!(
            transcript.entries.last().unwrap().origin,
            MutationOrigin::Freeze
        );
        // Freeze reassertion itself is undoable back to the guest-written byte ($99).
        frozen.probe().unwrap().undo_mutation().unwrap();
        frozen
            .probe()
            .unwrap()
            .peek(api::DRAM, 0x0080, &mut after_freeze)
            .unwrap();
        assert_eq!(after_freeze[0], 0x99);
        frozen.probe().unwrap().remove_freeze(fid).unwrap();

        // 2. Last-writer tracking for DRAM and logical BUS resolution.
        let mut lw = bll_session(CDL_TRACE_PROGRAM);
        lw.probe().unwrap().set_last_writer_tracking(true).unwrap();
        assert_eq!(lw.probe().unwrap().last_writer_tracking(), Some(true));
        assert_eq!(
            lw.probe().unwrap().last_writer_storage(api::BUS, 0x0080),
            Some((api::DRAM, 0x0080))
        );
        assert_eq!(
            lw.probe().unwrap().last_writer_storage(api::BUS, 0xfd00),
            None
        );
        run_one_frame(&mut lw);
        let LastWriter::Covered { write, .. } =
            lw.probe().unwrap().last_writer(api::DRAM, 0x0080).unwrap()
        else {
            panic!("expected covered last writer for DRAM $0080");
        };
        assert_eq!(write.source, api::CPU);
        assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0x0206 });

        // 3. Per-function profiler tracks JSR/RTS and Timer 0 IRQ/RTI frames,
        //    and stays identical across split execution and Play digests.
        let mut play = bll_session(PROFILER_IRQ_PROGRAM);
        let mut straight = bll_session(PROFILER_IRQ_PROGRAM);
        let mut split = bll_session(PROFILER_IRQ_PROGRAM);
        straight.probe().unwrap().set_profiler(true).unwrap();
        split.probe().unwrap().set_profiler(true).unwrap();
        assert!(straight.debugger_armed());

        // Stop mid-instruction on operand fetch ($0216) of JSR $021D, then resume.
        let wp = split
            .probe()
            .unwrap()
            .set_rule(Rule {
                source: api::CPU,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(api::DRAM),
                    addresses: 0x0216..=0x0216,
                    kind: AccessKind::Read,
                    lanes: 1,
                    phase: AccessPhase::Pre,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                },
            })
            .unwrap();
        assert!(matches!(run_frame(&mut split), RunOutcome::Stopped(_)));
        split.probe().unwrap().clear_rule(wp).unwrap();

        run_one_frame(&mut play);
        run_one_frame(&mut straight);
        run_one_frame(&mut split);

        assert_eq!(straight.digests(), play.digests());
        assert_eq!(split.digests(), play.digests());
        assert_eq!(straight.state_hash().unwrap(), play.state_hash().unwrap());

        let view = straight.probe().unwrap().profiler_view().unwrap();
        let split_view = split.probe().unwrap().profiler_view().unwrap();
        assert_eq!(view, split_view);
        assert_eq!(view.tick_label, "16 MHz master ticks");
        let cpu = view.cpu(api::CPU).expect("65SC02 profiler rows");
        assert!(cpu.total.executions > 0);
        assert!(cpu.total.ticks > 0);
        let helper = cpu
            .functions
            .iter()
            .find(|f| f.entry.pc == 0x021d)
            .expect("JSR helper function profiled");
        assert!(helper.entries > 0);
        assert!(helper.self_cost.ticks > 0);
        let isr = cpu
            .functions
            .iter()
            .find(|f| f.entry.pc == 0x0222)
            .expect("Timer 0 IRQ handler profiled");
        assert!(isr.entries > 0);
        assert!(isr.self_cost.ticks > 0);

        // Disabling profiler restores zero-cost Play path.
        straight.probe().unwrap().set_profiler(false).unwrap();
        assert!(!straight.debugger_armed());
        assert_eq!(
            straight.probe().unwrap().profiler_view(),
            Err(DebugError::Unavailable)
        );
        // GDB write at past cut is refused, future cut is InvalidTarget.
        let cut = straight.cut();
        assert_eq!(
            straight.probe().unwrap().write_bytes(
                api::DRAM,
                0x0080,
                &[0x42],
                Time::lynx(cut.edge - 1)
            ),
            Err(DebugError::Refused)
        );
        assert_eq!(
            straight.probe().unwrap().write_bytes(
                api::DRAM,
                0x0080,
                &[0x42],
                Time::lynx(cut.edge + 1)
            ),
            Err(DebugError::InvalidTarget)
        );
    }
}
