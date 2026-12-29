// SPDX-License-Identifier: MPL-2.0
//! Integration tests proving Exact-vs-Play lockstep, surgical invalidation,
//! ASID/mode keying, idle-loop collapse, forced guard-failure fallback, and
//! mutant divergence reporting on a synthetic multi-block CPU fixture.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::num::NonZeroU64;

use top_block::{
    ArchStateSnapshot, BlockBudget, BlockCache, BlockDriver, BlockExit, BlockKey, BlockScheduler,
    BlockStepOutcome, BusEvent, BusEventKind, CodePageTracker, DivergenceKind, EvictionPolicy,
    ExceptionEvent, FallbackReason, IdleLoopHint, LockstepError, LockstepHarness, LockstepStep,
    LockstepSubject, PageSpan, StateDiff, StepTrace,
};
use top_time::{DcTimebase, Time};

const PAGE_SHIFT: u8 = 6; // 64-byte synthetic pages (16 32-bit instructions per page)
const PAGE_SIZE: u64 = 1 << PAGE_SHIFT;
const MEM_WORDS: usize = 256; // 1024 bytes = 16 pages
const CYCLE_TICKS: u64 = DcTimebase::CORE_CLOCK;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Op {
    Nop,
    LoadImm { dst: u8, imm: u16 },
    AddImm { dst: u8, imm: u16 },
    StoreWord { addr_reg: u8, val_reg: u8 },
    DeviceWrite { mmio_addr: u16, val_reg: u8 },
    BranchIfNonZero { reg: u8, target: u16 },
    Jump { target: u16 },
    IdlePoll { flag_addr: u16 },
    SetMode { mode: u16 },
    SwitchAsid { asid: u16 },
    FlushAsid { asid: u16 },
    Trap { vector: u16 },
}

fn encode(op: Op) -> u32 {
    match op {
        Op::Nop => 0,
        Op::LoadImm { dst, imm } => (1 << 24) | (u32::from(dst) << 16) | u32::from(imm),
        Op::AddImm { dst, imm } => (2 << 24) | (u32::from(dst) << 16) | u32::from(imm),
        Op::StoreWord { addr_reg, val_reg } => {
            (3 << 24) | (u32::from(addr_reg) << 16) | u32::from(val_reg)
        }
        Op::DeviceWrite { mmio_addr, val_reg } => {
            (4 << 24) | (u32::from(val_reg) << 16) | u32::from(mmio_addr)
        }
        Op::BranchIfNonZero { reg, target } => {
            (5 << 24) | (u32::from(reg) << 16) | u32::from(target)
        }
        Op::Jump { target } => (6 << 24) | u32::from(target),
        Op::IdlePoll { flag_addr } => (7 << 24) | u32::from(flag_addr),
        Op::SetMode { mode } => (8 << 24) | u32::from(mode),
        Op::SwitchAsid { asid } => (9 << 24) | u32::from(asid),
        Op::FlushAsid { asid } => (10 << 24) | u32::from(asid),
        Op::Trap { vector } => (11 << 24) | u32::from(vector),
    }
}

fn decode(word: u32) -> Op {
    let opcode = (word >> 24) as u8;
    let hi = ((word >> 16) & 0xFF) as u8;
    let lo = (word & 0xFFFF) as u16;
    match opcode {
        1 => Op::LoadImm { dst: hi, imm: lo },
        2 => Op::AddImm { dst: hi, imm: lo },
        3 => Op::StoreWord {
            addr_reg: hi,
            val_reg: (lo & 0xFF) as u8,
        },
        4 => Op::DeviceWrite {
            mmio_addr: lo,
            val_reg: hi,
        },
        5 => Op::BranchIfNonZero {
            reg: hi,
            target: lo,
        },
        6 => Op::Jump { target: lo },
        7 => Op::IdlePoll { flag_addr: lo },
        8 => Op::SetMode { mode: lo },
        9 => Op::SwitchAsid { asid: lo },
        10 => Op::FlushAsid { asid: lo },
        11 => Op::Trap { vector: lo },
        _ => Op::Nop,
    }
}

fn op_cycles(op: Op) -> u64 {
    match op {
        Op::Nop
        | Op::LoadImm { .. }
        | Op::AddImm { .. }
        | Op::SetMode { .. }
        | Op::SwitchAsid { .. }
        | Op::FlushAsid { .. } => 1,
        Op::StoreWord { .. }
        | Op::DeviceWrite { .. }
        | Op::BranchIfNonZero { .. }
        | Op::Jump { .. }
        | Op::IdlePoll { .. } => 2,
        Op::Trap { .. } => 3,
    }
}

#[derive(Clone, Copy, Debug)]
enum CpuInput {
    /// External DMA / device write to physical memory (e.g., setting wake flag or patching code).
    DmaWriteWord { phys_addr: u64, value: u32 },
    /// Remap a virtual page for an ASID to a new physical page.
    RemapTlb {
        asid: u16,
        vpage: u64,
        phys_page: u64,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PlayMutant {
    #[default]
    None,
    SkipSelfModInvalidation,
    SkipTlbRemapInvalidation,
    WrongAluResult,
    OffByOneCycle,
    DropDeviceWrite,
    CorruptBusValue,
    MissException,
    IgnoreForcedFallback,
    UnrelatedFallbackInsteadOfForced,
}

#[derive(Clone, Debug)]
struct CpuCore {
    pc: u64,
    cycles: u64,
    time: Time,
    mode: u32,
    asid: u16,
    flags: u64,
    regs: [u64; 4],
    ram: [u32; MEM_WORDS],
    /// Virtual-page translation table: `(asid, vpage) -> phys_page`. Identity if absent.
    tlb: BTreeMap<(u16, u64), u64>,
    trap_handler_pc: u64,
    bus_log: Vec<BusEvent>,
    exc_log: Vec<ExceptionEvent>,
}

impl CpuCore {
    fn new(start_pc: u64, trap_handler_pc: u64) -> Self {
        Self {
            pc: start_pc,
            cycles: 0,
            time: Time::dc(0),
            mode: 0,
            asid: 0,
            flags: 0,
            regs: [0; 4],
            ram: [0; MEM_WORDS],
            tlb: BTreeMap::new(),
            trap_handler_pc,
            bus_log: Vec::new(),
            exc_log: Vec::new(),
        }
    }

    fn write_program(&mut self, phys_base: u64, ops: &[Op]) {
        for (i, &op) in ops.iter().enumerate() {
            let word_idx = ((phys_base / 4) as usize) + i;
            self.ram[word_idx] = encode(op);
        }
    }

    fn translate(&self, vaddr: u64, asid: u16) -> u64 {
        let vpage = vaddr >> PAGE_SHIFT;
        let offset = vaddr & (PAGE_SIZE - 1);
        let phys_page = self.tlb.get(&(asid, vpage)).copied().unwrap_or(vpage);
        (phys_page << PAGE_SHIFT) | offset
    }

    fn read_word_phys(&self, phys_addr: u64) -> u32 {
        let idx = ((phys_addr / 4) as usize) % MEM_WORDS;
        self.ram[idx]
    }

    fn write_word_phys(&mut self, phys_addr: u64, value: u32) {
        let idx = ((phys_addr / 4) as usize) % MEM_WORDS;
        self.ram[idx] = value;
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        ArchStateSnapshot::new(self.pc, self.cycles, self.time)
            .with_mode(self.mode)
            .with_asid(self.asid)
            .with_flags(self.flags)
            .with_reg("R0", self.regs[0])
            .with_reg("R1", self.regs[1])
            .with_reg("R2", self.regs[2])
            .with_reg("R3", self.regs[3])
    }

    fn advance_cycles(&mut self, cycles: u64) {
        self.cycles += cycles;
        self.time = Time::dc(self.time.edge + cycles * CYCLE_TICKS);
    }

    /// Executes one decoded instruction on the architectural core.
    /// Returns `(cycles_used, exit, invalidation_write_phys, invalidated_asid)`.
    #[allow(clippy::too_many_lines)]
    fn exec_op(
        &mut self,
        op: Op,
        mutant: PlayMutant,
    ) -> (u64, BlockExit, Option<u64>, Option<u16>) {
        let mut cycles = op_cycles(op);
        let mut write_phys = None;
        let mut flush_asid = None;

        let exit = match op {
            Op::Nop => {
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::LoadImm { dst, imm } => {
                self.regs[usize::from(dst & 3)] = u64::from(imm);
                self.flags = u64::from(imm == 0);
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::AddImm { dst, imm } => {
                let scale = if self.mode == 1 { 2 } else { 1 };
                let delta =
                    u64::from(imm) * scale + u64::from(mutant == PlayMutant::WrongAluResult);
                let idx = usize::from(dst & 3);
                self.regs[idx] = self.regs[idx].wrapping_add(delta);
                self.flags = u64::from(self.regs[idx] == 0);
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::StoreWord { addr_reg, val_reg } => {
                let vaddr = self.regs[usize::from(addr_reg & 3)];
                let val = u32::try_from(self.regs[usize::from(val_reg & 3)] & 0xFFFF_FFFF)
                    .expect("masked to 32 bits");
                let phys = self.translate(vaddr, self.asid);
                self.write_word_phys(phys, val);
                let logged_val = if mutant == PlayMutant::CorruptBusValue {
                    u64::from(val ^ 1)
                } else {
                    u64::from(val)
                };
                self.bus_log.push(BusEvent {
                    cycle: self.cycles,
                    kind: BusEventKind::Write,
                    address: phys,
                    width: 4,
                    value: logged_val,
                });
                write_phys = Some(phys);
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::DeviceWrite { mmio_addr, val_reg } => {
                let val = self.regs[usize::from(val_reg & 3)];
                if mutant != PlayMutant::DropDeviceWrite {
                    self.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::DeviceIo,
                        address: u64::from(mmio_addr),
                        width: 4,
                        value: val,
                    });
                }
                self.pc += 4;
                BlockExit::DeviceSync {
                    address: u64::from(mmio_addr),
                }
            }
            Op::BranchIfNonZero { reg, target } => {
                if mutant == PlayMutant::OffByOneCycle {
                    cycles = cycles.saturating_sub(1);
                }
                if self.regs[usize::from(reg & 3)] != 0 {
                    self.pc = u64::from(target);
                } else {
                    self.pc += 4;
                }
                BlockExit::Branch { target: self.pc }
            }
            Op::Jump { target } => {
                self.pc = u64::from(target);
                BlockExit::Branch { target: self.pc }
            }
            Op::IdlePoll { flag_addr } => {
                let flag = self.read_word_phys(u64::from(flag_addr));
                if flag != 0 {
                    self.pc += 4;
                }
                BlockExit::BudgetExhausted
            }
            Op::SetMode { mode } => {
                self.mode = u32::from(mode);
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::SwitchAsid { asid } => {
                self.asid = asid;
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::FlushAsid { asid } => {
                self.bus_log.push(BusEvent {
                    cycle: self.cycles,
                    kind: BusEventKind::TlbFlush,
                    address: u64::from(asid),
                    width: 0,
                    value: 0,
                });
                flush_asid = Some(asid);
                self.pc += 4;
                BlockExit::BudgetExhausted
            }
            Op::Trap { vector } => {
                if mutant != PlayMutant::MissException {
                    self.exc_log.push(ExceptionEvent {
                        cycle: self.cycles,
                        vector: u32::from(vector),
                        fault_address: Some(self.pc),
                    });
                }
                self.regs[3] = self.pc + 4;
                self.pc = self.trap_handler_pc;
                BlockExit::Exception {
                    vector: u32::from(vector),
                }
            }
        };

        self.advance_cycles(cycles);
        (cycles, exit, write_phys, flush_asid)
    }

    /// Fetches and executes one instruction using the Exact reference path.
    fn step_one_exact(&mut self, mutant: PlayMutant) -> (u64, BlockExit, Option<u64>, Option<u16>) {
        let phys_pc = self.translate(self.pc, self.asid);
        let op = decode(self.read_word_phys(phys_pc));
        self.exec_op(op, mutant)
    }
}

/// Exact reference subject: ticks one instruction at a time, no block cache, no idle collapse.
#[derive(Clone, Debug)]
struct ExactSubject {
    core: CpuCore,
}

impl LockstepSubject for ExactSubject {
    type Input = CpuInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        match input {
            CpuInput::DmaWriteWord { phys_addr, value } => {
                self.core.write_word_phys(phys_addr, value);
                self.core.bus_log.push(BusEvent {
                    cycle: self.core.cycles,
                    kind: BusEventKind::DmaWrite,
                    address: phys_addr,
                    width: 4,
                    value: u64::from(value),
                });
            }
            CpuInput::RemapTlb {
                asid,
                vpage,
                phys_page,
            } => {
                self.core.tlb.insert((asid, vpage), phys_page);
                self.core.bus_log.push(BusEvent {
                    cycle: self.core.cycles,
                    kind: BusEventKind::TlbFlush,
                    address: u64::from(asid),
                    width: 0,
                    value: (vpage << 16) | phys_page,
                });
            }
        }
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining = budget.max_cycles;
        if budget.max_instructions > 0 {
            while remaining > 0 {
                let phys_pc = self.core.translate(self.core.pc, self.core.asid);
                let next_cost = op_cycles(decode(self.core.read_word_phys(phys_pc)));
                if next_cost > remaining {
                    break;
                }
                let (used, _, _, _) = self.core.step_one_exact(PlayMutant::None);
                remaining -= used;
            }
        }
        Ok(StepTrace {
            snapshot: self.core.snapshot(),
            bus_events: core::mem::take(&mut self.core.bus_log),
            exceptions: core::mem::take(&mut self.core.exc_log),
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        self.core.snapshot()
    }
}

#[derive(Clone, Debug)]
struct DecodedBlock {
    ops: Vec<Op>,
    span: PageSpan,
}

/// Play candidate block executor driven by `BlockDriver`.
#[derive(Clone, Debug)]
struct PlayEngine {
    core: CpuCore,
    tracker: CodePageTracker,
    cache: BlockCache<DecodedBlock>,
    forced_fallback: Option<FallbackReason>,
    mutant: PlayMutant,
    blocks_executed: u64,
}

/// Play candidate subject wrapping `PlayEngine` and `BlockDriver`.
#[derive(Clone, Debug)]
struct PlaySubject {
    engine: PlayEngine,
    driver: BlockDriver,
}

impl PlaySubject {
    fn new(core: CpuCore, cache_capacity: usize, policy: EvictionPolicy) -> Self {
        Self {
            engine: PlayEngine {
                core,
                tracker: CodePageTracker::new(PAGE_SHIFT),
                cache: BlockCache::new(cache_capacity, policy),
                forced_fallback: None,
                mutant: PlayMutant::None,
                blocks_executed: 0,
            },
            driver: BlockDriver::new(),
        }
    }

    fn with_mutant(mut self, mutant: PlayMutant) -> Self {
        self.engine.mutant = mutant;
        self
    }
}

impl PlayEngine {
    fn decode_block_at(&self, start_pc: u64, asid: u16) -> DecodedBlock {
        let mut ops = Vec::new();
        let mut pc = start_pc;
        let first_phys = self.core.translate(pc, asid);
        let first_page = self.tracker.page_index(first_phys);
        let mut last_page = first_page;

        for _ in 0..8 {
            let phys = self.core.translate(pc, asid);
            let page = self.tracker.page_index(phys);
            // Stop before crossing non-contiguous physical pages.
            if page < first_page || page > first_page + 1 {
                break;
            }
            if page > last_page {
                last_page = page;
            }
            let op = decode(self.core.read_word_phys(phys));
            ops.push(op);
            pc += 4;
            // End basic block on control transfer, mode/ASID switch, store, device sync, or idle poll.
            if matches!(
                op,
                Op::BranchIfNonZero { .. }
                    | Op::Jump { .. }
                    | Op::DeviceWrite { .. }
                    | Op::IdlePoll { .. }
                    | Op::SetMode { .. }
                    | Op::SwitchAsid { .. }
                    | Op::FlushAsid { .. }
                    | Op::StoreWord { .. }
                    | Op::Trap { .. }
            ) {
                break;
            }
        }
        let span = PageSpan {
            first_page,
            page_count: u32::try_from(last_page - first_page + 1).unwrap_or(1),
        };
        DecodedBlock { ops, span }
    }
}

impl BlockScheduler for PlayEngine {
    type Error = Infallible;

    fn current_key(&self) -> BlockKey {
        let phys_pc = self.core.translate(self.core.pc, self.core.asid);
        let page = self.tracker.page_index(phys_pc);
        let epoch = self.tracker.effective_epoch(page, self.core.asid);
        BlockKey::new(self.core.pc, self.core.mode, self.core.asid, epoch.get())
    }

    fn detect_idle_loop(&self, _key: BlockKey, budget: BlockBudget) -> Option<IdleLoopHint> {
        if budget.max_cycles < 2 {
            return None;
        }
        let phys_pc = self.core.translate(self.core.pc, self.core.asid);
        if let Op::IdlePoll { flag_addr } = decode(self.core.read_word_phys(phys_pc)) {
            if self.core.read_word_phys(u64::from(flag_addr)) == 0 {
                return Some(IdleLoopHint {
                    loop_cycles: NonZeroU64::new(2).unwrap(),
                    instructions_per_iter: 1,
                    next_pc: self.core.pc,
                });
            }
        }
        None
    }

    fn advance_idle(
        &mut self,
        hint: IdleLoopHint,
        cycles_skipped: u64,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let key = self.current_key();
        let max_by_instr = u64::from(budget.max_instructions) * hint.loop_cycles.get();
        let clamped = cycles_skipped.min(max_by_instr);
        let iters = clamped / hint.loop_cycles.get();
        let actual_cycles = iters * hint.loop_cycles.get();
        self.core.advance_cycles(actual_cycles);
        Ok(BlockStepOutcome {
            key,
            next_pc: hint.next_pc,
            cycles_consumed: actual_cycles,
            instructions_retired: u32::try_from(iters).unwrap_or(u32::MAX),
            end_time: self.core.time,
            exit: BlockExit::IdleWait {
                cycles_skipped: actual_cycles,
            },
            committed_side_effects: false,
        })
    }

    fn forced_fallback_reason(&self, _key: BlockKey, _step_index: u64) -> Option<FallbackReason> {
        match self.mutant {
            PlayMutant::IgnoreForcedFallback => None,
            PlayMutant::UnrelatedFallbackInsteadOfForced => {
                // Bug: ignores the requested forced fallback and substitutes an unrelated reason.
                self.forced_fallback.map(|_| FallbackReason::GuardFailed)
            }
            _ => self.forced_fallback,
        }
    }

    fn execute_block(
        &mut self,
        key: BlockKey,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let block = if let Some(cached) = self.cache.get(&key) {
            cached.clone()
        } else {
            let compiled = self.decode_block_at(key.pc, key.asid);
            let span_key = self
                .tracker
                .key_for_span(key.pc, key.mode, key.asid, compiled.span);
            let _ = self.cache.insert(span_key, compiled.span, compiled.clone());
            compiled
        };

        let mut consumed = 0_u64;
        let mut retired = 0_u32;
        let mut exit = BlockExit::BudgetExhausted;
        let mut committed = false;

        for &op in &block.ops {
            let cost = op_cycles(op);
            if consumed + cost > budget.max_cycles || retired >= budget.max_instructions {
                break;
            }
            // Execute the pre-decoded op directly from the cached block so any
            // missed invalidation executes stale code and triggers lockstep divergence.
            let (op_cycles_used, op_exit, write_phys, flush_asid) =
                self.core.exec_op(op, self.mutant);
            consumed += op_cycles_used;
            retired += 1;
            committed = true;
            exit = op_exit;

            if let Some(phys) = write_phys {
                if self.mutant != PlayMutant::SkipSelfModInvalidation {
                    let _ = self.cache.invalidate_write(&mut self.tracker, phys, 4);
                }
            }
            if let Some(asid) = flush_asid {
                let _ = self.cache.invalidate_asid(&mut self.tracker, asid);
            }
        }

        if retired > 0 {
            self.blocks_executed += 1;
        }

        Ok(BlockStepOutcome {
            key,
            next_pc: self.core.pc,
            cycles_consumed: consumed,
            instructions_retired: retired,
            end_time: self.core.time,
            exit,
            committed_side_effects: committed,
        })
    }

    fn step_exact_fallback(
        &mut self,
        _reason: FallbackReason,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let key = self.current_key();
        let phys_pc = self.core.translate(self.core.pc, self.core.asid);
        let cost = op_cycles(decode(self.core.read_word_phys(phys_pc)));
        if cost > budget.max_cycles || budget.max_instructions == 0 {
            return Ok(BlockStepOutcome {
                key,
                next_pc: self.core.pc,
                cycles_consumed: 0,
                instructions_retired: 0,
                end_time: self.core.time,
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            });
        }
        let (used, exit, write_phys, flush_asid) = self.core.step_one_exact(self.mutant);
        if let Some(phys) = write_phys {
            if self.mutant != PlayMutant::SkipSelfModInvalidation {
                let _ = self.cache.invalidate_write(&mut self.tracker, phys, 4);
            }
        }
        if let Some(asid) = flush_asid {
            let _ = self.cache.invalidate_asid(&mut self.tracker, asid);
        }
        Ok(BlockStepOutcome {
            key,
            next_pc: self.core.pc,
            cycles_consumed: used,
            instructions_retired: 1,
            end_time: self.core.time,
            exit,
            committed_side_effects: true,
        })
    }
}

impl LockstepSubject for PlaySubject {
    type Input = CpuInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        match input {
            CpuInput::DmaWriteWord { phys_addr, value } => {
                self.engine.core.write_word_phys(phys_addr, value);
                self.engine.core.bus_log.push(BusEvent {
                    cycle: self.engine.core.cycles,
                    kind: BusEventKind::DmaWrite,
                    address: phys_addr,
                    width: 4,
                    value: u64::from(value),
                });
                if self.engine.mutant != PlayMutant::SkipSelfModInvalidation {
                    let _ =
                        self.engine
                            .cache
                            .invalidate_write(&mut self.engine.tracker, phys_addr, 4);
                }
            }
            CpuInput::RemapTlb {
                asid,
                vpage,
                phys_page,
            } => {
                self.engine.core.tlb.insert((asid, vpage), phys_page);
                self.engine.core.bus_log.push(BusEvent {
                    cycle: self.engine.core.cycles,
                    kind: BusEventKind::TlbFlush,
                    address: u64::from(asid),
                    width: 0,
                    value: (vpage << 16) | phys_page,
                });
                if self.engine.mutant != PlayMutant::SkipTlbRemapInvalidation {
                    let _ = self
                        .engine
                        .cache
                        .invalidate_asid(&mut self.engine.tracker, asid);
                }
            }
        }
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining_cycles = budget.max_cycles;
        let mut trace = StepTrace::from_snapshot(self.engine.core.snapshot());

        if budget.max_instructions > 0 {
            while remaining_cycles > 0 {
                // `budget.max_instructions` caps each individual block step, not the whole horizon.
                let step_budget = BlockBudget::new(
                    self.engine.core.time,
                    budget.cycle_ticks,
                    remaining_cycles,
                    budget.max_instructions,
                )
                .with_idle_collapse(budget.allow_idle_collapse);

                let step = self
                    .driver
                    .step(&mut self.engine, step_budget)
                    .expect("PlayEngine obeys BlockDriver contract");

                if let Some(reason) = step.fallback_reason {
                    trace.record_fallback(reason);
                    // Consume one-shot forced fallback after it fires once in this horizon.
                    self.engine.forced_fallback = None;
                }
                if let BlockExit::IdleWait { cycles_skipped } = step.outcome.exit {
                    trace.idle_cycles_skipped += cycles_skipped;
                }
                if step.outcome.cycles_consumed == 0 && step.outcome.instructions_retired == 0 {
                    break;
                }
                remaining_cycles = remaining_cycles.saturating_sub(step.outcome.cycles_consumed);
            }
        }

        trace.snapshot = self.engine.core.snapshot();
        trace.bus_events = core::mem::take(&mut self.engine.core.bus_log);
        trace.exceptions = core::mem::take(&mut self.engine.core.exc_log);
        Ok(trace)
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        self.engine.core.snapshot()
    }

    fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.engine.forced_fallback = reason;
    }
}

/// Builds a rich multi-block program exercising:
/// - Page 0 (`0x000`): straight-line ALU + loop + mode switch + device sync + self-modifying code
/// - Page 1 (`0x040`): patchable code target (initially `AddImm` +1, patched to `AddImm` +7)
/// - Page 2 (`0x080`): idle-poll wait loop + ASID switch + virtual call + trap
/// - Page 3 (`0x0C0`): trap handler
/// - Page 4 (`0x100`): ASID 1 code at virtual page 4
/// - Page 5 (`0x140`): ASID 2 code mapped at virtual page 4 (`vpage 4 -> phys 5`)
/// - Page 6 (`0x180`): data/flag memory (`0x180` = idle wake flag)
fn build_fixture_core() -> CpuCore {
    let mut core = CpuCore::new(0x000, 0x0C0);

    // Page 0 (0x000): loop, mode switch, device sync, self-modifying code, jump to Page 1.
    core.write_program(
        0x000,
        &[
            Op::LoadImm { dst: 0, imm: 3 }, // 0x000: R0 = 3
            Op::LoadImm { dst: 1, imm: 0 }, // 0x004: R1 = 0
            Op::AddImm { dst: 1, imm: 5 },  // 0x008: R1 += 5 (loop body)
            Op::AddImm {
                dst: 0,
                imm: 0xFFFF,
            }, // 0x00C: R0 += 0xFFFF (countdown test)
            Op::LoadImm { dst: 0, imm: 0 }, // 0x010: R0 = 0
            Op::SetMode { mode: 1 },        // 0x014: mode = 1 (AddImm doubles!)
            Op::AddImm { dst: 1, imm: 10 }, // 0x018: R1 += 20 under mode 1
            Op::SetMode { mode: 0 },        // 0x01C: back to mode 0
            Op::DeviceWrite {
                mmio_addr: 0x8000,
                val_reg: 1,
            }, // 0x020: observable MMIO sync
            Op::Jump { target: 0x040 },     // 0x024: run page 1 (populates cache!)
        ],
    );

    // Page 1 (0x040): first execution adds 1 to R1, then self-modifies 0x040 to add 7, then jumps back if R2 == 0!
    let patched_op = encode(Op::AddImm { dst: 1, imm: 7 });
    // Store the patched instruction word in data RAM at 0x184? Easier: LoadImm can hold 16-bit,
    // OR we test self-mod by writing Op::Nop (0) or patching via StoreWord / DMA!
    // Let's do BOTH: guest StoreWord writes `Op::Nop` (0) over `0x040` AND DMA writes `patched_op`!
    let _ = patched_op;
    core.write_program(
        0x040,
        &[
            Op::AddImm { dst: 1, imm: 1 }, // 0x040: initially +1, later patched!
            Op::AddImm { dst: 2, imm: 1 }, // 0x044: R2++ (visit counter)
            Op::LoadImm { dst: 0, imm: 0x040 }, // 0x048: R0 = address 0x040
            Op::LoadImm { dst: 3, imm: 0 }, // 0x04C: R3 = 0 (Op::Nop)
            Op::StoreWord {
                addr_reg: 0,
                val_reg: 3,
            }, // 0x050: self-modify 0x040 -> Nop!
            Op::LoadImm { dst: 0, imm: 1 }, // 0x054: check if R2 == 1? Use Jump to 0x080
            Op::Jump { target: 0x080 },    // 0x058: proceed to page 2
        ],
    );

    // Page 2 (0x080): re-enter 0x040 once via branch, then idle-poll at 0x088, then ASID switch & trap.
    core.write_program(
        0x080,
        &[
            Op::BranchIfNonZero {
                reg: 0,
                target: 0x088,
            }, // 0x080: taken -> 0x088
            Op::Nop,                           // 0x084
            Op::IdlePoll { flag_addr: 0x180 }, // 0x088: spins until DMA sets [0x180] != 0
            Op::SwitchAsid { asid: 1 },        // 0x08C: switch to ASID 1
            Op::Jump { target: 0x100 },        // 0x090: jump to virtual page 4 (0x100)
        ],
    );

    // Page 3 (0x0C0): trap handler -> device write + jump to self-mod re-check at 0x040!
    core.write_program(
        0x0C0,
        &[
            Op::AddImm { dst: 1, imm: 100 },
            Op::DeviceWrite {
                mmio_addr: 0x8004,
                val_reg: 1,
            },
            Op::Jump { target: 0x040 }, // re-executes self-modified 0x040!
        ],
    );

    // Page 4 (phys 0x100): ASID 1 maps vpage 4 -> phys 4.
    core.write_program(
        0x100,
        &[
            Op::AddImm { dst: 1, imm: 11 }, // +11 under ASID 1
            Op::SwitchAsid { asid: 2 },     // switch to ASID 2 (vpage 4 -> phys 5!)
            Op::Jump { target: 0x100 },     // same virtual PC 0x100, different ASID!
        ],
    );

    // Page 5 (phys 0x140): ASID 2 maps vpage 4 -> phys 5.
    core.write_program(
        0x140,
        &[
            Op::AddImm { dst: 1, imm: 22 }, // +22 under ASID 2
            Op::FlushAsid { asid: 2 },      // explicit ASID TLB flush
            Op::SwitchAsid { asid: 0 },     // back to ASID 0
            Op::Trap { vector: 0x160 },     // synchronous trap -> 0x0C0
        ],
    );

    // Configure TLB: ASID 1 -> vpage 4 => phys 4; ASID 2 -> vpage 4 => phys 5.
    core.tlb.insert((1, 4), 4);
    core.tlb.insert((2, 4), 5);

    core
}

fn build_script() -> Vec<LockstepStep<CpuInput>> {
    let dma_patch = encode(Op::AddImm { dst: 1, imm: 9 });
    vec![
        // Step 0: run page 0 through mode switch & device write.
        LockstepStep::new(16, 16),
        // Step 1: forced guard-failure fallback mid-execution (ADR-0095 §4.4).
        LockstepStep::new(12, 16).with_forced_fallback(FallbackReason::ForcedByTest),
        // Step 2: reach IdlePoll at 0x088 and spin — Play collapses idle cycles!
        LockstepStep::new(40, 32),
        // Step 3: DMA sets wake flag at 0x180 -> exits idle loop, switches to ASID 1 & ASID 2!
        LockstepStep::new(20, 16).with_input(CpuInput::DmaWriteWord {
            phys_addr: 0x180,
            value: 1,
        }),
        // Step 4: executes ASID 2 FlushAsid, Trap -> handler at 0x0C0 -> jumps back to self-mod 0x040!
        LockstepStep::new(24, 16),
        // Step 5: forced fallback again while re-executing self-modified page 1.
        LockstepStep::new(16, 16).with_forced_fallback(FallbackReason::BreakpointOrWatchpoint),
        // Step 6: DMA overwrites 0x040 with AddImm(+9), testing DMA code invalidation!
        LockstepStep::new(16, 16).with_input(CpuInput::DmaWriteWord {
            phys_addr: 0x040,
            value: dma_patch,
        }),
        // Step 7: remap ASID 1 vpage 4 -> phys 5 (invalidating cached ASID 1 blocks)
        // and execute back through Page 2 -> SwitchAsid(1) -> Jump(0x100) so the remapped
        // (asid 1, vpage 4) -> phys 5 path actually executes!
        LockstepStep::new(24, 16).with_input(CpuInput::RemapTlb {
            asid: 1,
            vpage: 4,
            phys_page: 5,
        }),
        // Step 8: continue executing through the remapped ASID 1 vpage 4 block & trap handler.
        LockstepStep::new(24, 16),
    ]
}

#[test]
fn lockstep_passes_with_branches_idle_collapse_self_mod_asid_mode_and_forced_fallback() {
    let base = build_fixture_core();
    let exact = ExactSubject { core: base.clone() };
    let play = PlaySubject::new(base, 16, EvictionPolicy::Lru);

    let mut harness = LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).unwrap());
    let summary = harness
        .run_script(&build_script())
        .expect("Proved Play must match Exact bit-for-bit");

    assert_eq!(summary.steps_verified, 9);
    assert_eq!(
        summary.play_fallbacks, 2,
        "only the 2 scripted forced fallbacks should fire (no gratuitous fallbacks)"
    );
    assert!(
        harness.play().engine.blocks_executed > 0,
        "Play must actually execute cached blocks"
    );
    assert!(
        harness.play().engine.cache.stats().hits > 0,
        "Play must hit the block cache"
    );
    assert!(
        summary.idle_cycles_skipped >= 20,
        "Play should collapse idle-loop cycles cleanly, got {}",
        summary.idle_cycles_skipped
    );
    assert!(summary.total_bus_events >= 5);
    assert!(summary.total_exceptions >= 1);
    assert_eq!(
        harness.play().engine.cache.verify_internal_consistency(),
        Ok(()),
        "cache indices must remain leak-free"
    );

    // Repeating the same run with FIFO capacity=2 (heavy eviction) must still match Exact bit-for-bit!
    let base2 = build_fixture_core();
    let mut harness_fifo = LockstepHarness::new(
        ExactSubject {
            core: base2.clone(),
        },
        PlaySubject::new(base2, 2, EvictionPolicy::Fifo),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let summary_fifo = harness_fifo
        .run_script(&build_script())
        .expect("Eviction capacity/policy must never affect guest state");
    assert_eq!(summary_fifo.play_fallbacks, 2);
    assert!(harness_fifo.play().engine.blocks_executed > 0);
    assert_eq!(summary_fifo.final_pc, summary.final_pc);
    assert_eq!(summary_fifo.final_cycle, summary.final_cycle);
    assert_eq!(summary_fifo.final_time, summary.final_time);
    assert!(harness_fifo.play().engine.cache.stats().evictions > 0);
    assert_eq!(
        harness_fifo
            .play()
            .engine
            .cache
            .verify_internal_consistency(),
        Ok(())
    );
}

#[test]
fn lockstep_detects_stale_block_when_same_asid_tlb_remap_invalidation_is_skipped() {
    let base = build_fixture_core();
    let mut harness = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 16, EvictionPolicy::Lru)
            .with_mutant(PlayMutant::SkipTlbRemapInvalidation),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(report) = harness.run_script(&build_script()).unwrap_err();
    // After Step 7 remaps (asid 1, vpage 4) -> phys 5, executing 0x100 under ASID 1 without
    // invalidating ASID 1 hits the stale phys-4 block (+11 instead of +22).
    assert!(report.step_index >= 7);
    assert!(matches!(
        report.kind,
        DivergenceKind::RegisterMismatch(StateDiff { field: "R1", .. })
            | DivergenceKind::PcMismatch { .. }
            | DivergenceKind::AsidMismatch { .. }
    ));
}

#[test]
fn lockstep_detects_register_divergence_from_alu_mutant() {
    let base = build_fixture_core();
    let mut harness = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru).with_mutant(PlayMutant::WrongAluResult),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(report) = harness.run_script(&build_script()).unwrap_err();
    assert_eq!(report.step_index, 0);
    assert!(matches!(
        report.kind,
        DivergenceKind::RegisterMismatch(StateDiff { field: "R1", .. })
    ));
    let rendered = format!("{report}");
    assert!(rendered.contains("step 0"));
    assert!(rendered.contains("R1"));
}

#[test]
fn lockstep_detects_stale_block_when_self_modifying_invalidation_is_skipped() {
    let base = build_fixture_core();
    let mut harness = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 16, EvictionPolicy::Lru)
            .with_mutant(PlayMutant::SkipSelfModInvalidation),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(report) = harness.run_script(&build_script()).unwrap_err();
    // Stale 0x040 adds +1 instead of executing patched Op::Nop when handler returns to 0x040.
    assert!(report.step_index >= 4);
    assert!(matches!(
        report.kind,
        DivergenceKind::RegisterMismatch(StateDiff { field: "R1", .. })
    ));
}

#[test]
fn lockstep_detects_cycle_bus_exception_and_ignored_forced_fallback_mutants() {
    // 1. Cycle mismatch mutant on BranchIfNonZero.
    let base = build_fixture_core();
    let mut h_cyc = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru).with_mutant(PlayMutant::OffByOneCycle),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(rep_cyc) = h_cyc.run_script(&build_script()).unwrap_err();
    assert!(matches!(
        rep_cyc.kind,
        DivergenceKind::CycleMismatch { .. } | DivergenceKind::PcMismatch { .. }
    ));

    // 2. Dropped device MMIO write mutant.
    let base = build_fixture_core();
    let mut h_drop = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru).with_mutant(PlayMutant::DropDeviceWrite),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(rep_drop) = h_drop.run_script(&build_script()).unwrap_err();
    assert_eq!(
        rep_drop.kind,
        DivergenceKind::BusEventCountMismatch {
            expected: 1,
            actual: 0,
        }
    );

    // 3. Corrupted bus write value mutant.
    let base = build_fixture_core();
    let mut h_bus = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru).with_mutant(PlayMutant::CorruptBusValue),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(rep_bus) = h_bus.run_script(&build_script()).unwrap_err();
    assert!(matches!(
        rep_bus.kind,
        DivergenceKind::BusEventMismatch { event_index: 0, .. }
    ));

    // 4. Missed exception mutant.
    let base = build_fixture_core();
    let mut h_exc = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru).with_mutant(PlayMutant::MissException),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(rep_exc) = h_exc.run_script(&build_script()).unwrap_err();
    assert_eq!(
        rep_exc.kind,
        DivergenceKind::ExceptionCountMismatch {
            expected: 1,
            actual: 0,
        }
    );

    // 5. Ignored forced guard failure mutant.
    let base = build_fixture_core();
    let mut h_fb = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru)
            .with_mutant(PlayMutant::IgnoreForcedFallback),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(rep_fb) = h_fb.run_script(&build_script()).unwrap_err();
    assert_eq!(rep_fb.step_index, 1);
    assert_eq!(
        rep_fb.kind,
        DivergenceKind::ForcedFallbackNotTaken {
            requested: FallbackReason::ForcedByTest,
        }
    );

    // 6. Unrelated fallback occurring while ignoring the requested forced fallback.
    let base = build_fixture_core();
    let mut h_unrel = LockstepHarness::new(
        ExactSubject { core: base.clone() },
        PlaySubject::new(base, 8, EvictionPolicy::Lru)
            .with_mutant(PlayMutant::UnrelatedFallbackInsteadOfForced),
        NonZeroU64::new(CYCLE_TICKS).unwrap(),
    );
    let LockstepError::Divergence(rep_unrel) = h_unrel.run_script(&build_script()).unwrap_err();
    assert_eq!(rep_unrel.step_index, 1);
    assert_eq!(
        rep_unrel.kind,
        DivergenceKind::ForcedFallbackNotTaken {
            requested: FallbackReason::ForcedByTest,
        }
    );
}
