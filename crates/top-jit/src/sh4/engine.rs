// SPDX-License-Identifier: MPL-2.0
//! SH-4 native recompiler engine (`Sh4JitEngine`) and `top_block::BlockScheduler`
//! adapter (`Sh4JitExecutor`) (`PERF-05`, `PERF-06`, `PERF-07`, `PERF-08`).
//!
//! # W^X & Unsafe Confinement
//!
//! All `unsafe` in this module is strictly confined to:
//! 1. The single `ExecutableArena::execute` call in [`Sh4JitExecutor::execute_block`],
//! 2. The four C-ABI slow-path helper trampolines (`helper_bus_read`,
//!    `helper_soft_float`, `helper_fpscr_mode`, `helper_delayed_pair`).
//!
//! While any native block is executing on the host stack, helpers NEVER mutate
//! `ExecutableArena` page protections or reset the arena; instead, invalidations
//! and arena resets are queued in `PendingEffects` and applied immediately
//! after `ExecutableArena::execute` returns safely to Rust.

use core::convert::Infallible;

use top_block::{
    BlockBudget, BlockCache, BlockExit, BlockKey, BlockScheduler, BlockStepOutcome, CacheStats,
    CodePageTracker, EvictionPolicy, FallbackReason, PageSpan,
};
use top_sh7750::chip::{BURST, External, Owed, Sh7750};
use top_sh7750::cpu::Event;
use top_sh7750::decode::{self, Op};
use top_sh7750::dmac::Unit;
use top_sh7750::exception::Exception;
use top_sh7750::fpu;
use top_sh7750::isa;
use top_sh7750::mmu::{Access, Entry, Mmu};
use top_sh7750::peripherals::ccn::{
    CCR, CCR_ICI, MMUCR, MMUCR_SV, MMUCR_TI, MMUCR_URB_SHIFT, MMUCR_URC_SHIFT, PTEH_ASID, PTEL_SH,
    PTEL_V,
};
use top_sh7750::peripherals::{EXTERNAL_MASK, is_store_queue};
use top_sh7750::play::{
    CACHE_LINE_BYTES, CodeMemoryPolicy, DefaultCodeMemory, MAX_BLOCK_OPS, MAX_SINGLE_STEP_CYCLES,
    PAGE_SHIFT, is_translated_pc, predict_exact_step_cost,
};
use top_sh7750::regs::{Registers, fpscr, sr};

use crate::backend::NativeCompiler;
use crate::context::{BlockContext, ExitKind, HelperId, HelperTable, decode_fallback_reason};
use crate::mem::{ArenaState, CompiledBlockHandle, ExecutableArena, MemError};
use crate::sh4::frontend::{
    HELPER_STATUS_BRANCH, HELPER_STATUS_BUDGET_BEFORE, HELPER_STATUS_CONTINUE,
    HELPER_STATUS_DEVICE_SYNC, HELPER_STATUS_EXCEPTION, HELPER_STATUS_NOT_TAKEN,
    HELPER_STATUS_STOP_AFTER, SH4_ENTRY_CLOCKS, Sh4LowerResult, lower_sh4_block,
    unpack_delayed_arg0, unpack_op_arg0,
};
use crate::sh4::guest_state::{
    SHARED_BLOCK_ASID, Sh4JitGuestState, effective_block_asid, pack_sh4_mode,
};

/// Default W^X executable arena capacity for [`Sh4JitEngine`] (2 MiB).
pub const DEFAULT_ARENA_BYTES: usize = 2 * 1024 * 1024;

/// First logical address user mode cannot access.
const PRIVILEGED_START: u32 = 0x8000_0000;
/// First P4 on-chip register address.
const P4_REGISTERS: u32 = 0xFC00_0000;
/// Base of P4 space.
const P4_BASE: u32 = 0xE000_0000;

/// Runtime configuration for [`Sh4JitEngine`] (transient, never serialised).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh4JitConfig {
    /// Master off-switch (`FAST-PATHS.md` rule 4). When `false`, every step
    /// delegates cleanly to Exact before side effects.
    pub enabled: bool,
    /// Maximum cached compiled native blocks (`0` disables caching).
    pub cache_capacity: usize,
    /// Deterministic eviction policy for [`BlockCache`].
    pub eviction_policy: EvictionPolicy,
    /// Maximum SH-4 instructions lowered per compiled block (`1..=MAX_BLOCK_OPS`).
    pub max_block_instructions: usize,
    /// Size in bytes of the W^X [`ExecutableArena`] (rounded up to host page size).
    pub arena_bytes: usize,
}

impl Sh4JitConfig {
    /// Default SH-4 native JIT configuration: enabled, 4096-entry LRU cache,
    /// 32-instruction basic blocks, 2 MiB W^X arena.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            cache_capacity: 4096,
            eviction_policy: EvictionPolicy::Lru,
            max_block_instructions: MAX_BLOCK_OPS,
            arena_bytes: DEFAULT_ARENA_BYTES,
        }
    }

    /// Returns a configuration with the native recompiler switched off so every
    /// step falls back cleanly to Exact (`FAST-PATHS.md` rule 4).
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::new()
        }
    }

    /// Sets the block cache capacity.
    #[must_use]
    pub const fn with_cache_capacity(mut self, capacity: usize) -> Self {
        self.cache_capacity = capacity;
        self
    }

    /// Sets the block cache eviction policy.
    #[must_use]
    pub const fn with_eviction_policy(mut self, policy: EvictionPolicy) -> Self {
        self.eviction_policy = policy;
        self
    }

    /// Sets the maximum instructions per compiled block (clamped to
    /// `1..=MAX_BLOCK_OPS`).
    #[must_use]
    pub const fn with_max_block_instructions(mut self, cap: usize) -> Self {
        self.max_block_instructions = if cap == 0 {
            1
        } else if cap > MAX_BLOCK_OPS {
            MAX_BLOCK_OPS
        } else {
            cap
        };
        self
    }

    /// Sets the W^X executable arena capacity in bytes (clamped to at least 4096).
    #[must_use]
    pub const fn with_arena_bytes(mut self, bytes: usize) -> Self {
        self.arena_bytes = if bytes < 4096 { 4096 } else { bytes };
        self
    }
}

impl Default for Sh4JitConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Transient telemetry counters for [`Sh4JitEngine`] (never serialised).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sh4JitStats {
    /// Total SH-4 blocks lowered and emitted into the W^X arena.
    pub blocks_compiled: u64,
    /// Total native block invocations that retired at least one instruction.
    pub native_blocks_executed: u64,
    /// Total guest instructions retired (native + exact fallback).
    pub instructions_retired: u64,
    /// Total steps routed through Exact fallback.
    pub exact_fallbacks: u64,
    /// Total slow-path helper calls invoked by compiled blocks.
    pub helper_calls: u64,
    /// Total surgical write / DMA invalidation notifications.
    pub write_invalidations: u64,
    /// Total cache-line (`ICBI`/`OCBWB`/etc.) invalidation notifications.
    pub cache_flush_invalidations: u64,
    /// Total surgical ASID invalidation notifications.
    pub asid_invalidations: u64,
    /// Total global cache + arena invalidations (`CCR.ICI`, `MMUCR.TI`, reset).
    pub global_invalidations: u64,
    /// Total W^X arena resets (exhaustion, flush, or state restore).
    pub arena_resets: u64,
}

/// Cached native SH-4 basic block entry stored in [`BlockCache`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompiledSh4Block {
    /// Generation-checked handle inside the engine's [`ExecutableArena`].
    pub handle: CompiledBlockHandle,
    /// Starting logical/virtual PC of this block.
    pub start_pc: u32,
    /// Starting 29-bit physical address (checked on every cache hit).
    pub phys_start: u32,
    /// Packed SH-4 mode bits (`BlockKey::mode`).
    pub mode: u32,
    /// Physical 1 KiB code page covered by this block.
    pub span: PageSpan,
    /// Number of SH-4 instructions lowered in this block.
    pub op_count: u8,
    /// Whether this block invokes any C-ABI slow-path helpers.
    pub has_helpers: bool,
}

/// Host-only SH-4 native recompiler engine owning the W^X [`ExecutableArena`],
/// deterministic [`BlockCache`], and 1 KiB [`CodePageTracker`] (`PERF-05`).
///
/// Strictly transient runtime state: never enters `top-state` or
/// `schemas/*.lock`. Call [`Self::on_state_restore`] or [`Self::reset`] after
/// every chip reset or savestate load (ADR-0095 §3.4).
#[derive(Debug)]
pub struct Sh4JitEngine {
    config: Sh4JitConfig,
    compiler: Option<NativeCompiler>,
    arena: Option<ExecutableArena>,
    tracker: CodePageTracker,
    cache: BlockCache<CompiledSh4Block>,
    forced_fallback: Option<FallbackReason>,
    stats: Sh4JitStats,
}

impl Sh4JitEngine {
    /// Creates a new SH-4 JIT engine with explicit configuration.
    ///
    /// When `config.enabled` is `false` or the current host CPU/OS has no
    /// native W^X back-end, no executable memory is mapped and every block
    /// cleanly falls back to Exact before any side effect.
    #[must_use]
    pub fn new(config: Sh4JitConfig) -> Self {
        let compiler = NativeCompiler::host();
        let arena = if config.enabled && compiler.is_some() {
            ExecutableArena::new(config.arena_bytes).ok()
        } else {
            None
        };
        let tracker = CodePageTracker::new(PAGE_SHIFT);
        let cache = BlockCache::new(config.cache_capacity, config.eviction_policy);
        Self {
            config,
            compiler,
            arena,
            tracker,
            cache,
            forced_fallback: None,
            stats: Sh4JitStats::default(),
        }
    }

    /// Creates a new engine with [`Sh4JitConfig::default`].
    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(Sh4JitConfig::new())
    }

    /// Returns the active configuration.
    #[must_use]
    pub const fn config(&self) -> &Sh4JitConfig {
        &self.config
    }

    /// Switches native JIT execution on or off (`FAST-PATHS.md` rule 4).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.config.enabled = enabled;
        if enabled && self.arena.is_none() && self.compiler.is_some() {
            self.arena = ExecutableArena::new(self.config.arena_bytes).ok();
        }
    }

    /// Returns `true` if native JIT execution is enabled and a host compiler +
    /// W^X arena are active.
    #[must_use]
    pub const fn is_native_active(&self) -> bool {
        self.config.enabled && self.compiler.is_some() && self.arena.is_some()
    }

    /// Arms or clears deterministic forced-guard-failure fallback for lockstep
    /// testing (ADR-0095 §4.4).
    pub const fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.forced_fallback = reason;
    }

    /// Returns the currently armed forced fallback reason, if any.
    #[must_use]
    pub const fn forced_fallback(&self) -> Option<FallbackReason> {
        self.forced_fallback
    }

    /// Returns cumulative transient telemetry counters.
    #[must_use]
    pub const fn stats(&self) -> Sh4JitStats {
        self.stats
    }

    /// Returns underlying [`BlockCache`] hit/miss/eviction statistics.
    #[must_use]
    pub const fn cache_stats(&self) -> CacheStats {
        self.cache.stats()
    }

    /// Borrows the underlying [`CodePageTracker`].
    #[must_use]
    pub const fn tracker(&self) -> &CodePageTracker {
        &self.tracker
    }

    /// Borrows the underlying [`BlockCache`].
    #[must_use]
    pub const fn cache(&self) -> &BlockCache<CompiledSh4Block> {
        &self.cache
    }

    /// Borrows the underlying W^X [`ExecutableArena`], if allocated.
    #[must_use]
    pub const fn arena(&self) -> Option<&ExecutableArena> {
        self.arena.as_ref()
    }

    /// Clears `BlockCache`, resets `CodePageTracker`, and resets the W^X
    /// `ExecutableArena` (call on reset or savestate restore per ADR-0095 §3.4).
    pub fn reset(&mut self) {
        self.cache.clear();
        self.tracker.reset();
        if let Some(arena) = &mut self.arena {
            if arena.reset().is_ok() {
                self.stats.arena_resets = self.stats.arena_resets.saturating_add(1);
            }
        }
        self.stats.global_invalidations = self.stats.global_invalidations.saturating_add(1);
    }

    /// Clears all transient caches and resets the W^X arena after loading a
    /// savestate or rewind checkpoint (ADR-0095 §3.4).
    pub fn on_state_restore(&mut self) {
        self.reset();
    }

    /// Surgically invalidates all cached blocks whose 1 KiB physical code page
    /// intersects `[phys_addr, phys_addr + byte_len)`.
    pub fn invalidate_write(&mut self, phys_addr: u32, byte_len: u32) -> usize {
        if byte_len == 0 {
            return 0;
        }
        let phys = u64::from(phys_addr & EXTERNAL_MASK);
        let removed = self
            .cache
            .invalidate_write(&mut self.tracker, phys, u64::from(byte_len));
        self.stats.write_invalidations = self.stats.write_invalidations.saturating_add(1);
        removed
    }

    /// Surgically invalidates cached blocks touched by an external DMA write
    /// to `[phys_addr, phys_addr + byte_len)`.
    pub fn notify_dma_write(&mut self, phys_addr: u32, byte_len: u32) -> usize {
        self.invalidate_write(phys_addr, byte_len)
    }

    /// Surgically invalidates the 32-byte SH-4 cache line containing
    /// `phys_addr` (`ICBI`, `OCBWB`, `OCBI`, `OCBP`).
    pub fn invalidate_icbi(&mut self, phys_addr: u32) -> usize {
        let line_base = u64::from((phys_addr & EXTERNAL_MASK) & !(CACHE_LINE_BYTES - 1));
        let removed = self.cache.invalidate_cache_flush(
            &mut self.tracker,
            line_base,
            u64::from(CACHE_LINE_BYTES),
        );
        self.stats.cache_flush_invalidations =
            self.stats.cache_flush_invalidations.saturating_add(1);
        removed
    }

    /// Surgically invalidates every cached block tagged with `asid` (`LDTLB`,
    /// single-ASID UTLB/ITLB writes).
    pub fn invalidate_asid(&mut self, asid: u16) -> usize {
        let removed = self.cache.invalidate_asid(&mut self.tracker, asid);
        self.stats.asid_invalidations = self.stats.asid_invalidations.saturating_add(1);
        removed
    }

    /// Performs a global cache + epoch invalidation and resets the W^X arena
    /// (`MMUCR.TI`, `CCR.ICI`, shared-page TLB updates).
    pub fn invalidate_all(&mut self) -> usize {
        let removed = self.cache.invalidate_all(&mut self.tracker);
        if let Some(arena) = &mut self.arena {
            if arena.reset().is_ok() {
                self.stats.arena_resets = self.stats.arena_resets.saturating_add(1);
            }
        }
        self.stats.global_invalidations = self.stats.global_invalidations.saturating_add(1);
        removed
    }

    /// Moves one on-chip DMAC transfer unit and invalidates affected cached
    /// blocks surgically (or globally when targeting Area-7 / P4).
    pub fn dma_unit<E: External + ?Sized>(
        &mut self,
        chip: &mut Sh7750,
        external: &mut E,
    ) -> Option<Unit> {
        let unit = chip.dma_unit(external)?;
        if let Some(dest) = unit.destination {
            if in_area_7(dest & EXTERNAL_MASK) || dest >= P4_BASE {
                let _ = self.invalidate_all();
            } else {
                let _ = self.notify_dma_write(dest, unit.bytes);
            }
        }
        Some(unit)
    }

    /// Computes the canonical [`BlockKey`] for `chip`'s current architectural
    /// state `(pc, mode, asid, page_epoch)`.
    #[must_use]
    pub fn current_key(&self, chip: &Sh7750) -> BlockKey {
        let pc = chip.cpu.regs.pc;
        let mode = pack_sh4_mode(&chip.cpu.regs, &chip.on_chip.mmu);
        let asid = effective_block_asid(pc, &chip.cpu.regs, &chip.on_chip.mmu);
        let phys_page = chip.peek_instruction_address(pc).map_or_else(
            || u64::from(pc) >> PAGE_SHIFT,
            |p| u64::from(p) >> PAGE_SHIFT,
        );
        let epoch = self.tracker.effective_epoch(phys_page, asid);
        BlockKey::new(u64::from(pc), mode, asid, epoch.get())
    }

    /// Binds this engine to `chip` and `external` with the fail-safe
    /// conservative [`DefaultCodeMemory`] policy.
    pub fn bind<'a, E: External + ?Sized>(
        &'a mut self,
        chip: &'a mut Sh7750,
        external: &'a mut E,
    ) -> Sh4JitExecutor<'a, E, DefaultCodeMemory> {
        Sh4JitExecutor {
            chip,
            engine: self,
            external,
            policy: DefaultCodeMemory,
        }
    }

    /// Binds this engine to `chip`, `external`, and an explicit board
    /// [`CodeMemoryPolicy`].
    pub fn bind_with_policy<'a, E: External + ?Sized, F: CodeMemoryPolicy>(
        &'a mut self,
        chip: &'a mut Sh7750,
        external: &'a mut E,
        policy: F,
    ) -> Sh4JitExecutor<'a, E, F> {
        Sh4JitExecutor {
            chip,
            engine: self,
            external,
            policy,
        }
    }

    /// Applies queued invalidation effects after `ExecutableArena::execute` (or
    /// `step_exact_fallback`) has safely returned to Rust.
    fn apply_pending_effects(&mut self, effects: &PendingEffects) {
        self.stats.helper_calls = self.stats.helper_calls.saturating_add(effects.helper_calls);
        if effects.chip_reset {
            self.reset();
            return;
        }
        if effects.invalidate_all {
            let _ = self.invalidate_all();
            return;
        }
        for &asid in &effects.asid_invalidations {
            let _ = self.invalidate_asid(asid);
        }
        for &(phys, len) in &effects.ext_writes {
            let _ = self.invalidate_write(phys, len);
        }
        for &phys in &effects.icbi_phys {
            let _ = self.invalidate_icbi(phys);
        }
    }
}

/// Borrowing [`top_block::BlockScheduler`] adapter joining [`Sh7750`],
/// [`Sh4JitEngine`], and an [`External`] bus.
pub struct Sh4JitExecutor<'a, E: External + ?Sized, F: CodeMemoryPolicy = DefaultCodeMemory> {
    chip: &'a mut Sh7750,
    engine: &'a mut Sh4JitEngine,
    external: &'a mut E,
    policy: F,
}

impl<E: External + ?Sized, F: CodeMemoryPolicy> Sh4JitExecutor<'_, E, F> {
    /// Checks all pre-side-effect guards and resolves `pc` to an executable
    /// 29-bit physical address without mutating any chip or bus state.
    fn preflight_fetch(&self, pc: u32) -> Result<u32, FallbackReason> {
        if !self.engine.config.enabled {
            return Err(FallbackReason::GuardFailed);
        }
        if self.engine.compiler.is_none() || self.engine.arena.is_none() {
            return Err(FallbackReason::GuardFailed);
        }
        if self.chip.cpu.mid_step() || self.chip.cpu.asleep() {
            return Err(FallbackReason::GuardFailed);
        }
        if self.chip.ubc.on() {
            return Err(FallbackReason::BreakpointOrWatchpoint);
        }
        let user = !self.chip.cpu.regs.privileged();
        if pc & 1 != 0 || (pc >= PRIVILEGED_START && user) {
            return Err(FallbackReason::PendingFault);
        }
        let phys = match pc >> 29 {
            4 | 5 => {
                let p = pc & EXTERNAL_MASK;
                if in_area_7(p) {
                    return Err(FallbackReason::UnmappedOrMmioFetch);
                }
                p
            }
            7 => return Err(FallbackReason::UnmappedOrMmioFetch),
            _ if self.chip.on_chip.mmu.on() => {
                let Ok(p) = self.chip.on_chip.mmu.peek_fetch(pc, user) else {
                    return Err(FallbackReason::PendingFault);
                };
                let p = p & EXTERNAL_MASK;
                if in_area_7(p) {
                    return Err(FallbackReason::UnmappedOrMmioFetch);
                }
                p
            }
            _ => {
                let p = pc & EXTERNAL_MASK;
                if in_area_7(p) {
                    return Err(FallbackReason::UnmappedOrMmioFetch);
                }
                p
            }
        };
        if !self.policy.is_executable(phys) {
            return Err(FallbackReason::UnmappedOrMmioFetch);
        }
        Ok(phys)
    }

    /// Looks up or compiles the native block at `(pc, phys_pc, lookup_key)`,
    /// handling W^X arena reopening, deterministic arena reset on exhaustion,
    /// and sealing before execution.
    fn get_or_compile_block(
        &mut self,
        pc: u32,
        phys_pc: u32,
        lookup_key: BlockKey,
    ) -> Result<CompiledSh4Block, FallbackReason> {
        let Some(compiler) = self.engine.compiler else {
            return Err(FallbackReason::GuardFailed);
        };
        let arena_gen = match self.engine.arena.as_ref() {
            Some(a) => a.generation(),
            None => return Err(FallbackReason::GuardFailed),
        };

        if let Some(&cached) = self.engine.cache.get(&lookup_key) {
            if cached.phys_start == phys_pc && cached.handle.generation() == arena_gen {
                return Ok(cached);
            }
        }

        let lowered = match lower_sh4_block(
            pc,
            phys_pc,
            lookup_key.mode,
            self.engine.config.max_block_instructions,
            self.external,
            &self.policy,
        ) {
            Sh4LowerResult::Compiled(b) => b,
            Sh4LowerResult::Fallback(reason) => return Err(reason),
        };

        let Ok(code) = compiler.compile(&lowered.ir) else {
            return Err(FallbackReason::GuardFailed);
        };

        let Some(arena) = self.engine.arena.as_mut() else {
            return Err(FallbackReason::GuardFailed);
        };

        // Guard against an oversized block that can never fit even in an empty
        // arena so we never wipe existing hot blocks or reset the arena on
        // every visit to that PC.
        if code.bytes.len() > arena.capacity() {
            return Err(FallbackReason::GuardFailed);
        }

        if arena.reopen_for_write().is_err() {
            return Err(FallbackReason::GuardFailed);
        }

        let handle = match arena.write_block(code.arch, &code.bytes) {
            Ok(h) => h,
            Err(MemError::OutOfMemory { .. }) => {
                // Deterministic arena reset on exhaustion: clear cache + reset
                // arena so all stale handles are invalidated together.
                self.engine.cache.clear();
                if arena.reset().is_err() {
                    return Err(FallbackReason::GuardFailed);
                }
                self.engine.stats.arena_resets = self.engine.stats.arena_resets.saturating_add(1);
                match arena.write_block(code.arch, &code.bytes) {
                    Ok(h) => h,
                    Err(_) => return Err(FallbackReason::GuardFailed),
                }
            }
            Err(_) => return Err(FallbackReason::GuardFailed),
        };

        if arena.seal().is_err() {
            return Err(FallbackReason::GuardFailed);
        }

        let entry = CompiledSh4Block {
            handle,
            start_pc: lowered.start_pc,
            phys_start: lowered.phys_start,
            mode: lowered.mode,
            span: lowered.span,
            op_count: lowered.op_count,
            has_helpers: lowered.has_helpers,
        };
        self.engine.stats.blocks_compiled = self.engine.stats.blocks_compiled.saturating_add(1);
        let _ = self.engine.cache.insert(lookup_key, entry.span, entry);
        Ok(entry)
    }
}

impl<E: External + ?Sized, F: CodeMemoryPolicy> BlockScheduler for Sh4JitExecutor<'_, E, F> {
    type Error = Infallible;

    fn current_key(&self) -> BlockKey {
        self.engine.current_key(self.chip)
    }

    fn forced_fallback_reason(&self, _key: BlockKey, _step_index: u64) -> Option<FallbackReason> {
        self.engine.forced_fallback
    }

    #[allow(unsafe_code, clippy::cast_possible_truncation, clippy::too_many_lines)]
    fn execute_block(
        &mut self,
        key: BlockKey,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let pc = self.chip.cpu.regs.pc;
        let phys_pc = match self.preflight_fetch(pc) {
            Ok(phys) => phys,
            Err(reason) => return Ok(BlockStepOutcome::fallback(key, budget, reason)),
        };

        let phys_page = u64::from(phys_pc) >> PAGE_SHIFT;
        let span = PageSpan::single(phys_page);
        let mode = pack_sh4_mode(&self.chip.cpu.regs, &self.chip.on_chip.mmu);
        let cache_asid = effective_block_asid(pc, &self.chip.cpu.regs, &self.chip.on_chip.mmu);
        let lookup_key = self
            .engine
            .tracker
            .key_for_span(u64::from(pc), mode, cache_asid, span);

        let compiled = match self.get_or_compile_block(pc, phys_pc, lookup_key) {
            Ok(c) => c,
            Err(reason) => return Ok(BlockStepOutcome::fallback(key, budget, reason)),
        };

        // Ensure the W^X arena is sealed RX before entering native code.
        {
            let Some(arena) = self.engine.arena.as_mut() else {
                return Ok(BlockStepOutcome::fallback(
                    key,
                    budget,
                    FallbackReason::GuardFailed,
                ));
            };
            if arena.state() != ArenaState::Executable && arena.seal().is_err() {
                return Ok(BlockStepOutcome::fallback(
                    key,
                    budget,
                    FallbackReason::GuardFailed,
                ));
            }
        }

        let translated_at_entry = is_translated_pc(pc, &self.chip.on_chip.mmu);
        let user_at_entry = !self.chip.cpu.regs.privileged();

        let mut guest = Sh4JitGuestState::from_registers(
            &self.chip.cpu.regs,
            budget.max_cycles,
            budget.max_instructions,
        );
        let mut pending = PendingEffects::default();

        let mut runtime = HelperRuntime {
            chip: &mut *self.chip,
            external: &mut *self.external,
            policy: &self.policy,
            active_page: phys_page,
            pending: &mut pending,
        };

        let helpers = HelperTable::new((&raw mut runtime).cast::<u8>())
            .with_helper(HelperId::BusRead, helper_bus_read::<E, F>)
            .with_helper(HelperId::SoftFloat, helper_soft_float::<E, F>)
            .with_helper(HelperId::Custom0, helper_fpscr_mode::<E, F>)
            .with_helper(HelperId::Custom1, helper_delayed_pair::<E, F>);

        let mut ctx = BlockContext::new(
            (&raw mut guest).cast::<u8>(),
            budget.max_cycles,
            u64::from(pc),
            &raw const helpers,
        );

        let exec_result = {
            let Some(arena) = self.engine.arena.as_ref() else {
                return Ok(BlockStepOutcome::fallback(
                    key,
                    budget,
                    FallbackReason::GuardFailed,
                ));
            };
            // SAFETY:
            // 1. `compiled.handle` was produced by `NativeCompiler::host()` for
            //    this exact `arena` and `arena` is sealed RX above.
            // 2. `ctx.guest_state` points to the live, stack-owned, non-aliasing
            //    `Sh4JitGuestState` whose offsets are statically verified against
            //    `offset_of!`.
            // 3. `ctx.helpers` points to the live `HelperTable` whose `user_data`
            //    points to the live `HelperRuntime` for the duration of `execute`.
            // 4. Helpers never mutate `arena` while native code is on the stack.
            unsafe { arena.execute(compiled.handle, &mut ctx) }
        };

        // Drop `runtime` borrow before touching `self.chip` or `self.engine`.
        let _ = helpers;
        let _ = runtime;

        if exec_result.is_err() {
            return Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::GuardFailed,
            ));
        }

        // Sync architectural state back to `Sh7750` when at least one
        // instruction retired.
        let retired = ctx.instructions_retired;
        let consumed = ctx.cycles_consumed;
        if retired > 0 {
            guest.pc = ctx.next_pc as u32;
            self.chip.cpu.set_clocks(guest.clocks);
            guest.sync_to_registers(&mut self.chip.cpu.regs);
            if translated_at_entry && !pending.stepped_chip {
                let res = self.chip.on_chip.mmu.fetch(pc, user_at_entry);
                debug_assert!(res.is_ok(), "preflight_fetch guaranteed ITLB translation");
            }
            self.engine.stats.native_blocks_executed =
                self.engine.stats.native_blocks_executed.saturating_add(1);
            self.engine.stats.instructions_retired = self
                .engine
                .stats
                .instructions_retired
                .saturating_add(u64::from(retired));
        }

        // Now safely back in Rust with no native frames on the stack: apply
        // all deferred write/cache/TLB/reset invalidations and arena resets.
        self.engine.apply_pending_effects(&pending);

        let exit = match ExitKind::from_u32(ctx.exit_code) {
            Some(ExitKind::BudgetExhausted) | None => BlockExit::BudgetExhausted,
            Some(ExitKind::Branch) => BlockExit::Branch {
                target: ctx.next_pc,
            },
            Some(ExitKind::Exception) => BlockExit::Exception {
                vector: guest.helper_exit_aux as u32,
            },
            Some(ExitKind::DeviceSync) => BlockExit::DeviceSync {
                address: guest.helper_exit_aux,
            },
            Some(ExitKind::IdleWait) => BlockExit::IdleWait {
                cycles_skipped: ctx.exit_aux,
            },
            Some(ExitKind::FallbackToExact) => {
                BlockExit::FallbackToExact(decode_fallback_reason(ctx.exit_aux))
            }
        };

        let end_time = budget.end_time(consumed).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: ctx.next_pc,
            cycles_consumed: consumed,
            instructions_retired: retired,
            end_time,
            exit,
            committed_side_effects: retired > 0,
        })
    }

    #[allow(clippy::too_many_lines)]
    fn step_exact_fallback(
        &mut self,
        _reason: FallbackReason,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let key = self.current_key();
        self.engine.stats.exact_fallbacks = self.engine.stats.exact_fallbacks.saturating_add(1);

        if self.chip.cpu.asleep() {
            if budget.max_cycles == 0 {
                return Ok(BlockStepOutcome {
                    key,
                    next_pc: key.pc,
                    cycles_consumed: 0,
                    instructions_retired: 0,
                    end_time: budget.start,
                    exit: BlockExit::BudgetExhausted,
                    committed_side_effects: false,
                });
            }
            let end_time = budget.end_time(1).unwrap_or(budget.start);
            return Ok(BlockStepOutcome {
                key,
                next_pc: u64::from(self.chip.cpu.regs.pc),
                cycles_consumed: 1,
                instructions_retired: 0,
                end_time,
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            });
        }

        if budget.max_cycles < MAX_SINGLE_STEP_CYCLES || budget.max_instructions < 2 {
            let (exact_cost, exact_insns) = predict_exact_step_cost(self.chip, &*self.external);
            if exact_cost > budget.max_cycles || exact_insns > budget.max_instructions {
                return Ok(BlockStepOutcome {
                    key,
                    next_pc: key.pc,
                    cycles_consumed: 0,
                    instructions_retired: 0,
                    end_time: budget.start,
                    exit: BlockExit::BudgetExhausted,
                    committed_side_effects: false,
                });
            }
        }

        let old_pc = self.chip.cpu.regs.pc;
        let mut pending = PendingEffects::default();
        let mut pre = inspect_exact_fallback_step(self.chip, &*self.external, old_pc);

        self.external.set_block_cycle_offset(0);
        let mut guard = JitExternalGuard::new(self.external);
        let event = self.chip.step(&mut guard);

        if let Some(ldtlb) = pre.ldtlb {
            finalize_ldtlb_invalidation(ldtlb, &self.chip.on_chip.mmu, &mut pre);
        }

        let device_sync = collect_step_effects(&pre, &guard, &self.policy, event, &mut pending);
        self.engine.apply_pending_effects(&pending);

        let (cycles, retired, exit, committed) = match event {
            Event::Executed => {
                let next_pc = self.chip.cpu.regs.pc;
                let exit = if let Some(addr) = device_sync {
                    BlockExit::DeviceSync {
                        address: u64::from(addr),
                    }
                } else if next_pc != old_pc.wrapping_add(2) {
                    BlockExit::Branch {
                        target: u64::from(next_pc),
                    }
                } else {
                    BlockExit::BudgetExhausted
                };
                (u64::from(self.chip.cpu.clocks()), 1_u32, exit, true)
            }
            Event::ExecutedPair => {
                let exit = if let Some(addr) = device_sync {
                    BlockExit::DeviceSync {
                        address: u64::from(addr),
                    }
                } else {
                    BlockExit::Branch {
                        target: u64::from(self.chip.cpu.regs.pc),
                    }
                };
                (u64::from(self.chip.cpu.clocks()), 2_u32, exit, true)
            }
            Event::Slept => (
                u64::from(self.chip.cpu.clocks()),
                1_u32,
                BlockExit::BudgetExhausted,
                true,
            ),
            Event::Asleep => (1_u64, 0_u32, BlockExit::BudgetExhausted, false),
            Event::Exception(exc) | Event::Blocked(exc) => (
                u64::from(self.chip.cpu.clocks()),
                1_u32,
                BlockExit::Exception { vector: exc.code() },
                true,
            ),
            Event::Unimplemented(_) => (0_u64, 0_u32, BlockExit::BudgetExhausted, false),
        };

        self.engine.stats.instructions_retired = self
            .engine
            .stats
            .instructions_retired
            .saturating_add(u64::from(retired));

        let end_time = budget.end_time(cycles).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: u64::from(self.chip.cpu.regs.pc),
            cycles_consumed: cycles,
            instructions_retired: retired,
            end_time,
            exit,
            committed_side_effects: committed,
        })
    }
}

// ---------------------------------------------------------------------------
// Deferred Invalidation State & External Bus Guard
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct PendingEffects {
    ext_writes: Vec<(u32, u32)>,
    icbi_phys: Vec<u32>,
    asid_invalidations: Vec<u16>,
    invalidate_all: bool,
    chip_reset: bool,
    stepped_chip: bool,
    helper_calls: u64,
}

/// Snapshot of candidate UTLB slots before an `LDTLB` step so post-fetch
/// `URC` increments (when `LDTLB` itself is fetched from a cold `P0`/`P3` page
/// or a cross-page delay slot) still identify the exact overwritten slot.
#[derive(Clone, Copy, Debug)]
struct LdtlbPreInfo {
    sv: bool,
    new_sh: bool,
    new_asid: u16,
    candidates: [(u8, Entry); 3],
}

/// Pre-step P4 / TLB / cache-block classification computed strictly from
/// `top-sh7750`'s public state before invoking `Sh7750::step`.
#[derive(Clone, Copy, Debug, Default)]
struct PreStepInfo {
    p4_access: Option<u32>,
    icbi_phys: Option<u32>,
    invalidate_all: bool,
    asid_a: Option<u16>,
    asid_b: Option<u16>,
    ldtlb: Option<LdtlbPreInfo>,
}

/// Intercepting [`External`] wrapper that observes external RAM/MMIO reads,
/// writes, and P4 `owed()` calls without modifying `top-sh7750`.
struct JitExternalGuard<'a, E: External + ?Sized> {
    inner: &'a mut E,
    ext_writes: [Option<(u32, u32)>; 4],
    ext_accesses: [Option<u32>; 4],
    owed_called: bool,
}

impl<'a, E: External + ?Sized> JitExternalGuard<'a, E> {
    fn new(inner: &'a mut E) -> Self {
        Self {
            inner,
            ext_writes: [None; 4],
            ext_accesses: [None; 4],
            owed_called: false,
        }
    }

    fn record_access(&mut self, addr: u32) {
        for slot in &mut self.ext_accesses {
            match *slot {
                Some(existing) if existing == addr => return,
                None => {
                    *slot = Some(addr);
                    return;
                }
                Some(_) => {}
            }
        }
    }

    fn record_write(&mut self, addr: u32, len: u32) {
        self.record_access(addr);
        for slot in &mut self.ext_writes {
            match *slot {
                Some((prev_addr, prev_len)) if prev_addr.wrapping_add(prev_len) == addr => {
                    *slot = Some((prev_addr, prev_len.saturating_add(len)));
                    return;
                }
                None => {
                    *slot = Some((addr, len));
                    return;
                }
                Some(_) => {}
            }
        }
    }
}

impl<E: External + ?Sized> External for JitExternalGuard<'_, E> {
    fn read8(&mut self, address: u32) -> u8 {
        self.record_access(address);
        self.inner.read8(address)
    }

    fn read16(&mut self, address: u32) -> u16 {
        self.record_access(address);
        self.inner.read16(address)
    }

    fn fetch16(&mut self, address: u32) -> u16 {
        self.inner.fetch16(address)
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        self.inner.peek16(address)
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.inner.set_block_cycle_offset(cycles);
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.record_access(address);
        self.inner.read32(address)
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.record_access(address);
        self.inner.read_burst(address)
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.record_write(address, 1);
        self.inner.write8(address, value);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.record_write(address, 2);
        self.inner.write16(address, value);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.record_write(address, 4);
        self.inner.write32(address, value);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        #[allow(clippy::cast_possible_truncation)]
        self.record_write(address, BURST as u32);
        self.inner.write_burst(address, data);
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.inner.device_write(channel, data);
    }

    fn device_read(&mut self, channel: usize, data: &mut [u8]) {
        self.inner.device_read(channel, data);
    }

    fn scif_sent(&mut self, byte: u8) {
        self.inner.scif_sent(byte);
    }

    fn sci_sent(&mut self, byte: u8, multiprocessor: bool) {
        self.inner.sci_sent(byte, multiprocessor);
    }

    fn owed(&mut self) -> Owed {
        self.owed_called = true;
        self.inner.owed()
    }
}

/// Transfers observed effects from `pre` + `guard` + `event` into `pending`,
/// returning `device_sync_addr` (if any).
fn collect_step_effects<E: External + ?Sized, F: CodeMemoryPolicy>(
    pre: &PreStepInfo,
    guard: &JitExternalGuard<'_, E>,
    policy: &F,
    event: Event,
    pending: &mut PendingEffects,
) -> Option<u32> {
    if matches!(event, Event::Blocked(_)) || matches!(event, Event::Exception(e) if e.is_reset()) {
        pending.chip_reset = true;
    }
    if pre.invalidate_all {
        pending.invalidate_all = true;
    }
    if let Some(a) = pre.asid_a {
        pending.asid_invalidations.push(a);
    }
    if let Some(b) = pre.asid_b {
        pending.asid_invalidations.push(b);
    }
    for (phys, len) in guard.ext_writes.into_iter().flatten() {
        pending.ext_writes.push((phys, len));
    }
    if let Some(phys) = pre.icbi_phys {
        pending.icbi_phys.push(phys);
    }

    if guard.owed_called {
        if let Some(p4) = pre.p4_access {
            return Some(p4);
        }
        return Some(P4_REGISTERS);
    }
    guard
        .ext_accesses
        .into_iter()
        .flatten()
        .find(|&phys| policy.is_mmio(phys))
}

fn check_self_invalidated<E: External + ?Sized>(
    pre: &PreStepInfo,
    guard: &JitExternalGuard<'_, E>,
    event: Event,
    active_page: u64,
) -> bool {
    if pre.invalidate_all
        || pre.asid_a.is_some()
        || pre.asid_b.is_some()
        || matches!(event, Event::Blocked(_))
        || matches!(event, Event::Exception(e) if e.is_reset())
    {
        return true;
    }
    for (phys, len) in guard.ext_writes.into_iter().flatten() {
        let start_page = u64::from(phys & EXTERNAL_MASK) >> PAGE_SHIFT;
        let end_byte =
            u64::from(phys & EXTERNAL_MASK).saturating_add(u64::from(len).saturating_sub(1));
        let end_page = end_byte >> PAGE_SHIFT;
        if active_page >= start_page && active_page <= end_page {
            return true;
        }
    }
    if let Some(phys) = pre.icbi_phys {
        if (u64::from(phys & EXTERNAL_MASK) >> PAGE_SHIFT) == active_page {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// C-ABI Slow-Path Helpers
// ---------------------------------------------------------------------------

struct HelperRuntime<'a, E: External + ?Sized, F: CodeMemoryPolicy> {
    chip: &'a mut Sh7750,
    external: &'a mut E,
    policy: &'a F,
    active_page: u64,
    pending: &'a mut PendingEffects,
}

#[allow(
    unsafe_code,
    clippy::cast_possible_truncation,
    clippy::cast_ptr_alignment
)]
unsafe extern "C" fn helper_bus_read<E: External + ?Sized, F: CodeMemoryPolicy>(
    ctx: *mut BlockContext,
    arg0: u64,
    arg1: u64,
    arg2: u64,
) -> u64 {
    // SAFETY: `ctx`, `ctx.guest_state`, `ctx.helpers`, and `helpers.user_data`
    // are valid, non-aliasing stack pointers for the duration of `arena.execute`.
    let (ctx_ref, guest, runtime) = unsafe {
        let c = &mut *ctx;
        let g = &mut *c.guest_state.cast::<Sh4JitGuestState>();
        let h = &*c.helpers;
        let rt = &mut *h.user_data.cast::<HelperRuntime<'_, E, F>>();
        (c, g, rt)
    };

    let (word, issue) = unpack_op_arg0(arg0);
    let cur_pc = arg1 as u32;
    let block_mode = arg2 as u32;
    let op = decode::decode(word);

    guest.sync_to_registers(&mut runtime.chip.cpu.regs);
    runtime.chip.cpu.regs.pc = cur_pc;

    let worst = u64::from(issue) + u64::from(SH4_ENTRY_CLOCKS);
    if ctx_ref.remaining_cycles < worst {
        let retired_so_far = guest.initial_insns.saturating_sub(guest.remaining_insns);
        if retired_so_far > 0 {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
        let (exact_cost, exact_insns) = predict_exact_step_cost(runtime.chip, &*runtime.external);
        if exact_cost > ctx_ref.remaining_cycles || exact_insns > guest.remaining_insns {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
    }

    let cycles_so_far = guest
        .initial_cycles
        .saturating_sub(ctx_ref.remaining_cycles);
    let old_asid = runtime.chip.on_chip.mmu.asid();
    let pre = inspect_op_effects(runtime.chip, &runtime.chip.cpu.regs, op, word, cur_pc);

    runtime.external.set_block_cycle_offset(cycles_so_far);
    let mut guard = JitExternalGuard::new(runtime.external);
    let event = runtime.chip.step(&mut guard);

    runtime.pending.stepped_chip = true;
    runtime.pending.helper_calls = runtime.pending.helper_calls.saturating_add(1);
    let self_inv = check_self_invalidated(&pre, &guard, event, runtime.active_page);
    let device_sync = collect_step_effects(&pre, &guard, runtime.policy, event, runtime.pending);

    guest.refresh_from_registers(&runtime.chip.cpu.regs);

    match event {
        Event::Exception(exc) | Event::Blocked(exc) => {
            guest.helper_exit_aux = u64::from(exc.code());
            HELPER_STATUS_EXCEPTION
        }
        Event::Executed => {
            if let Some(sync_addr) = device_sync {
                guest.helper_exit_aux = u64::from(sync_addr);
                return HELPER_STATUS_DEVICE_SYNC;
            }
            let new_mode = pack_sh4_mode(&runtime.chip.cpu.regs, &runtime.chip.on_chip.mmu);
            if self_inv
                || matches!(op, Op::Ocbi | Op::Ocbp | Op::Ocbwb)
                || runtime.chip.ubc.on()
                || new_mode != block_mode
                || runtime.chip.on_chip.mmu.asid() != old_asid
            {
                HELPER_STATUS_STOP_AFTER
            } else {
                HELPER_STATUS_CONTINUE
            }
        }
        _ => HELPER_STATUS_STOP_AFTER,
    }
}

#[allow(
    unsafe_code,
    clippy::cast_possible_truncation,
    clippy::cast_ptr_alignment
)]
unsafe extern "C" fn helper_soft_float<E: External + ?Sized, F: CodeMemoryPolicy>(
    ctx: *mut BlockContext,
    arg0: u64,
    arg1: u64,
    _arg2: u64,
) -> u64 {
    // SAFETY: `ctx`, `ctx.guest_state`, `ctx.helpers`, and `helpers.user_data`
    // are valid, non-aliasing stack pointers for the duration of `arena.execute`.
    let (ctx_ref, guest, runtime) = unsafe {
        let c = &mut *ctx;
        let g = &mut *c.guest_state.cast::<Sh4JitGuestState>();
        let h = &*c.helpers;
        let rt = &mut *h.user_data.cast::<HelperRuntime<'_, E, F>>();
        (c, g, rt)
    };

    let (word, issue) = unpack_op_arg0(arg0);
    let cur_pc = arg1 as u32;
    let op = decode::decode(word);

    guest.sync_to_registers(&mut runtime.chip.cpu.regs);
    runtime.chip.cpu.regs.pc = cur_pc;

    let worst = u64::from(issue) + u64::from(SH4_ENTRY_CLOCKS);
    if ctx_ref.remaining_cycles < worst {
        let retired_so_far = guest.initial_insns.saturating_sub(guest.remaining_insns);
        if retired_so_far > 0 {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
        let (exact_cost, exact_insns) = predict_exact_step_cost(runtime.chip, &*runtime.external);
        if exact_cost > ctx_ref.remaining_cycles || exact_insns > guest.remaining_insns {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
    }

    let saved_regs = runtime.chip.cpu.regs;
    runtime.pending.helper_calls = runtime.pending.helper_calls.saturating_add(1);
    match fpu::execute_fpu(&mut runtime.chip.cpu.regs, op, word) {
        Ok(true) => {
            runtime.chip.cpu.regs.pc = cur_pc.wrapping_add(2);
            guest.refresh_from_registers(&runtime.chip.cpu.regs);
            HELPER_STATUS_CONTINUE
        }
        Ok(false) => {
            runtime.chip.cpu.regs = saved_regs;
            HELPER_STATUS_STOP_AFTER
        }
        Err(_) => {
            // Re-run through Exact `Sh7750::step` from clean pre-op state so
            // FPU exception entry, `FPSCR` flags/causes, and `SR.BL` reset are
            // bit-identical to Exact without altering host MXCSR/FPCR.
            runtime.chip.cpu.regs = saved_regs;
            let mut guard = JitExternalGuard::new(runtime.external);
            let event = runtime.chip.step(&mut guard);
            runtime.pending.stepped_chip = true;
            if matches!(event, Event::Blocked(_)) {
                runtime.pending.chip_reset = true;
            }
            guest.refresh_from_registers(&runtime.chip.cpu.regs);
            guest.helper_exit_aux = u64::from(Exception::FpuException.code());
            HELPER_STATUS_EXCEPTION
        }
    }
}

#[allow(
    unsafe_code,
    clippy::cast_possible_truncation,
    clippy::cast_ptr_alignment
)]
unsafe extern "C" fn helper_fpscr_mode<E: External + ?Sized, F: CodeMemoryPolicy>(
    ctx: *mut BlockContext,
    arg0: u64,
    arg1: u64,
    _arg2: u64,
) -> u64 {
    // SAFETY: `ctx`, `ctx.guest_state`, `ctx.helpers`, and `helpers.user_data`
    // are valid, non-aliasing stack pointers for the duration of `arena.execute`.
    let (guest, runtime) = unsafe {
        let c = &mut *ctx;
        let g = &mut *c.guest_state.cast::<Sh4JitGuestState>();
        let h = &*c.helpers;
        let rt = &mut *h.user_data.cast::<HelperRuntime<'_, E, F>>();
        (g, rt)
    };

    let (word, _) = unpack_op_arg0(arg0);
    let cur_pc = arg1 as u32;
    let op = decode::decode(word);

    guest.sync_to_registers(&mut runtime.chip.cpu.regs);
    let ok = isa::execute_register(&mut runtime.chip.cpu.regs, op, word);
    debug_assert!(ok, "FRCHG/LDS FPSCR must execute via isa::execute_register");
    runtime.chip.cpu.regs.pc = cur_pc.wrapping_add(2);
    guest.refresh_from_registers(&runtime.chip.cpu.regs);
    runtime.pending.helper_calls = runtime.pending.helper_calls.saturating_add(1);
    0
}

#[allow(
    unsafe_code,
    clippy::cast_possible_truncation,
    clippy::cast_ptr_alignment
)]
unsafe extern "C" fn helper_delayed_pair<E: External + ?Sized, F: CodeMemoryPolicy>(
    ctx: *mut BlockContext,
    arg0: u64,
    arg1: u64,
    _arg2: u64,
) -> u64 {
    // SAFETY: `ctx`, `ctx.guest_state`, `ctx.helpers`, and `helpers.user_data`
    // are valid, non-aliasing stack pointers for the duration of `arena.execute`.
    let (ctx_ref, guest, runtime) = unsafe {
        let c = &mut *ctx;
        let g = &mut *c.guest_state.cast::<Sh4JitGuestState>();
        let h = &*c.helpers;
        let rt = &mut *h.user_data.cast::<HelperRuntime<'_, E, F>>();
        (c, g, rt)
    };

    let (branch_word, slot_word, branch_issue, slot_issue) = unpack_delayed_arg0(arg0);
    let branch_pc = arg1 as u32;
    let branch_op = decode::decode(branch_word);
    let slot_op = decode::decode(slot_word);

    guest.sync_to_registers(&mut runtime.chip.cpu.regs);
    runtime.chip.cpu.regs.pc = branch_pc;

    let t = runtime.chip.cpu.regs.sr & sr::T != 0;
    if (branch_op == Op::Bts && !t) || (branch_op == Op::Bfs && t) {
        if ctx_ref.remaining_cycles < u64::from(branch_issue) || guest.remaining_insns < 1 {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
        runtime.chip.cpu.regs.pc = branch_pc.wrapping_add(2);
        guest.refresh_from_registers(&runtime.chip.cpu.regs);
        runtime.pending.helper_calls = runtime.pending.helper_calls.saturating_add(1);
        return HELPER_STATUS_NOT_TAKEN;
    }

    let base = u64::from(branch_issue) + u64::from(slot_issue);
    let worst = base + u64::from(SH4_ENTRY_CLOCKS);
    if ctx_ref.remaining_cycles < base || guest.remaining_insns < 1 {
        return HELPER_STATUS_BUDGET_BEFORE;
    }
    if ctx_ref.remaining_cycles < worst || guest.remaining_insns < 2 {
        let retired_so_far = guest.initial_insns.saturating_sub(guest.remaining_insns);
        if retired_so_far > 0 {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
        let (exact_cost, exact_insns) = predict_exact_step_cost(runtime.chip, &*runtime.external);
        if exact_cost > ctx_ref.remaining_cycles || exact_insns > guest.remaining_insns {
            return HELPER_STATUS_BUDGET_BEFORE;
        }
    }

    let cycles_so_far = guest
        .initial_cycles
        .saturating_sub(ctx_ref.remaining_cycles);
    let slot_pc = branch_pc.wrapping_add(2);
    let pre = inspect_op_effects(
        runtime.chip,
        &runtime.chip.cpu.regs,
        slot_op,
        slot_word,
        slot_pc,
    );

    runtime.external.set_block_cycle_offset(cycles_so_far);
    let mut guard = JitExternalGuard::new(runtime.external);
    let event = runtime.chip.step(&mut guard);

    runtime.pending.stepped_chip = true;
    runtime.pending.helper_calls = runtime.pending.helper_calls.saturating_add(1);
    let device_sync = collect_step_effects(&pre, &guard, runtime.policy, event, runtime.pending);

    guest.refresh_from_registers(&runtime.chip.cpu.regs);

    match event {
        Event::Exception(exc) | Event::Blocked(exc) => {
            guest.helper_exit_aux = u64::from(exc.code());
            HELPER_STATUS_EXCEPTION
        }
        Event::ExecutedPair => {
            if let Some(sync_addr) = device_sync {
                guest.helper_exit_aux = u64::from(sync_addr);
                HELPER_STATUS_DEVICE_SYNC
            } else {
                HELPER_STATUS_BRANCH
            }
        }
        _ => HELPER_STATUS_BRANCH,
    }
}

// ---------------------------------------------------------------------------
// Pre-Step P4 / TLB / Cache Effect Inspection (using public `top-sh7750` API)
// ---------------------------------------------------------------------------

fn inspect_exact_fallback_step<E: External + ?Sized>(
    chip: &Sh7750,
    external: &E,
    pc: u32,
) -> PreStepInfo {
    let Some(word) = chip
        .pending_opcode()
        .or_else(|| chip.peek_instruction(pc, |phys| external.peek16(phys).unwrap_or(0)))
    else {
        return PreStepInfo::default();
    };
    let Some(entry) = decode::lookup(word) else {
        return PreStepInfo::default();
    };
    if entry.flags & decode::flag::DELAYED != 0 {
        let t = chip.cpu.regs.sr & sr::T != 0;
        if (entry.op == Op::Bts && !t) || (entry.op == Op::Bfs && t) {
            return PreStepInfo::default();
        }
        let slot_pc = pc.wrapping_add(2);
        let Some(slot_word) =
            chip.peek_instruction(slot_pc, |phys| external.peek16(phys).unwrap_or(0))
        else {
            return PreStepInfo::default();
        };
        let mut slot_regs = chip.cpu.regs;
        if entry.op == Op::Rte {
            slot_regs.set_sr(slot_regs.ssr);
        }
        return inspect_op_effects(
            chip,
            &slot_regs,
            decode::decode(slot_word),
            slot_word,
            slot_pc,
        );
    }
    inspect_op_effects(chip, &chip.cpu.regs, entry.op, word, pc)
}

const fn advance_urc(urc: u8, urb: u8) -> u8 {
    let next = urc.wrapping_add(1) & 0x3F;
    if urb != 0 && next == urb { 0 } else { next }
}

#[allow(clippy::cast_possible_truncation)]
fn finalize_ldtlb_invalidation(ldtlb: LdtlbPreInfo, mmu_after: &Mmu, info: &mut PreStepInfo) {
    if ldtlb.sv || ldtlb.new_sh {
        info.invalidate_all = true;
        return;
    }
    let actual_urc = ((mmu_after.mmucr() >> MMUCR_URC_SHIFT) & 0x3F) as u8;
    let Some(&(_, old)) = ldtlb.candidates.iter().find(|&&(idx, _)| idx == actual_urc) else {
        info.invalidate_all = true;
        return;
    };
    let old_valid = old.ptel & PTEL_V != 0;
    let old_sh = old_valid && (old.ptel & PTEL_SH != 0);
    let old_asid = (old.pteh & PTEH_ASID) as u16;
    if old_sh {
        info.invalidate_all = true;
    } else if old_valid && old_asid != ldtlb.new_asid {
        info.asid_a = Some(old_asid);
        info.asid_b = Some(ldtlb.new_asid);
    } else {
        info.asid_a = Some(ldtlb.new_asid);
    }
}

#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
fn inspect_op_effects(chip: &Sh7750, regs: &Registers, op: Op, word: u16, pc: u32) -> PreStepInfo {
    let mut info = PreStepInfo::default();
    let mmu = &chip.on_chip.mmu;

    if op == Op::Ldtlb {
        let urc0 = ((mmu.mmucr() >> MMUCR_URC_SHIFT) & 0x3F) as u8;
        let urb = ((mmu.mmucr() >> MMUCR_URB_SHIFT) & 0x3F) as u8;
        let urc1 = advance_urc(urc0, urb);
        let urc2 = advance_urc(urc1, urb);
        let unified = mmu.unified();
        info.ldtlb = Some(LdtlbPreInfo {
            sv: mmu.mmucr() & MMUCR_SV != 0,
            new_sh: mmu.ptel() & PTEL_SH != 0,
            new_asid: (mmu.pteh() & PTEH_ASID) as u16,
            candidates: [
                (urc0, unified[usize::from(urc0)]),
                (urc1, unified[usize::from(urc1)]),
                (urc2, unified[usize::from(urc2)]),
            ],
        });
        return info;
    }

    let n = decode::n(word);
    let m = decode::m(word);
    let (rn, rm, r0, gbr) = (regs.r[n], regs.r[m], regs.r[0], regs.gbr);
    let user = !regs.privileged();

    if matches!(op, Op::Ocbi | Op::Ocbp | Op::Ocbwb) {
        let access = if op == Op::Ocbi {
            Access::Write
        } else {
            Access::Read
        };
        if let Some(phys) = resolve_external_phys(chip, rn, access, user) {
            info.icbi_phys = Some(phys);
        }
        return info;
    }

    let (addr, write_val): (u32, Option<u32>) = match op {
        Op::MovPcW => (decode::pc_relative_word(pc, word), None),
        Op::MovPcL => (decode::pc_relative_long(pc, word), None),
        Op::StoreB => (rn, Some(rm & 0xFF)),
        Op::StoreW => (rn, Some(rm & 0xFFFF)),
        Op::StoreL => (rn, Some(rm)),
        Op::MovcaL => (rn, Some(r0)),
        Op::LoadB
        | Op::LoadW
        | Op::LoadL
        | Op::PopB
        | Op::PopW
        | Op::PopL
        | Op::FmovLoad
        | Op::FmovPop => (rm, None),
        Op::PushB => (rn.wrapping_sub(1), Some(rm & 0xFF)),
        Op::PushW => (rn.wrapping_sub(2), Some(rm & 0xFFFF)),
        Op::PushL => (rn.wrapping_sub(4), Some(rm)),
        Op::StoreDispB => (rm.wrapping_add(decode::disp4(word)), Some(r0 & 0xFF)),
        Op::StoreDispW => (rm.wrapping_add(decode::disp4(word) << 1), Some(r0 & 0xFFFF)),
        Op::StoreDispL => (rn.wrapping_add(decode::disp4(word) << 2), Some(rm)),
        Op::LoadDispB => (rm.wrapping_add(decode::disp4(word)), None),
        Op::LoadDispW => (rm.wrapping_add(decode::disp4(word) << 1), None),
        Op::LoadDispL => (rm.wrapping_add(decode::disp4(word) << 2), None),
        Op::StoreIndexB => (rn.wrapping_add(r0), Some(rm & 0xFF)),
        Op::StoreIndexW => (rn.wrapping_add(r0), Some(rm & 0xFFFF)),
        Op::StoreIndexL => (rn.wrapping_add(r0), Some(rm)),
        Op::LoadIndexB | Op::LoadIndexW | Op::LoadIndexL | Op::FmovLoadIndex => {
            (rm.wrapping_add(r0), None)
        }
        Op::StoreGbrB => (gbr.wrapping_add(decode::imm8(word)), Some(r0 & 0xFF)),
        Op::StoreGbrW => (gbr.wrapping_add(decode::imm8(word) << 1), Some(r0 & 0xFFFF)),
        Op::StoreGbrL => (gbr.wrapping_add(decode::imm8(word) << 2), Some(r0)),
        Op::LoadGbrB => (gbr.wrapping_add(decode::imm8(word)), None),
        Op::LoadGbrW => (gbr.wrapping_add(decode::imm8(word) << 1), None),
        Op::LoadGbrL => (gbr.wrapping_add(decode::imm8(word) << 2), None),
        Op::AndByte | Op::OrByte | Op::XorByte => (gbr.wrapping_add(r0), Some(0)),
        Op::TstByte => (gbr.wrapping_add(r0), None),
        Op::TasB => (rn, Some(0x80)),
        Op::StcLSr => (rn.wrapping_sub(4), Some(regs.sr)),
        Op::StcLGbr => (rn.wrapping_sub(4), Some(regs.gbr)),
        Op::StcLVbr => (rn.wrapping_sub(4), Some(regs.vbr)),
        Op::StcLSsr => (rn.wrapping_sub(4), Some(regs.ssr)),
        Op::StcLSpc => (rn.wrapping_sub(4), Some(regs.spc)),
        Op::StcLSgr => (rn.wrapping_sub(4), Some(regs.sgr)),
        Op::StcLDbr => (rn.wrapping_sub(4), Some(regs.dbr)),
        Op::StcLBank => (rn.wrapping_sub(4), Some(regs.r_bank[decode::bank(word)])),
        Op::StsLMach => (rn.wrapping_sub(4), Some(regs.mach)),
        Op::StsLMacl => (rn.wrapping_sub(4), Some(regs.macl)),
        Op::StsLPr => (rn.wrapping_sub(4), Some(regs.pr)),
        Op::StsLFpscr => (rn.wrapping_sub(4), Some(regs.fpscr)),
        Op::StsLFpul => (rn.wrapping_sub(4), Some(regs.fpul)),
        Op::LdcLSr
        | Op::LdcLGbr
        | Op::LdcLVbr
        | Op::LdcLSsr
        | Op::LdcLSpc
        | Op::LdcLDbr
        | Op::LdcLBank
        | Op::LdsLMach
        | Op::LdsLMacl
        | Op::LdsLPr
        | Op::LdsLFpscr
        | Op::LdsLFpul => (rn, None),
        Op::FmovStore => (rn, Some(regs.fr[m])),
        Op::FmovStoreIndex => (rn.wrapping_add(r0), Some(regs.fr[m])),
        Op::FmovPush => {
            let sz = if regs.fpscr & fpscr::SZ != 0 { 8 } else { 4 };
            (rn.wrapping_sub(sz), Some(regs.fr[m]))
        }
        _ => return info,
    };

    let is_byte_rmw = matches!(op, Op::AndByte | Op::OrByte | Op::XorByte | Op::TasB);
    let is_fmov64_store = matches!(op, Op::FmovStore | Op::FmovStoreIndex | Op::FmovPush)
        && (regs.fpscr & fpscr::SZ != 0);

    let access = if write_val.is_some() {
        Access::Write
    } else {
        Access::Read
    };

    if let Some(p4) = resolve_p4_address(chip, addr, access, user) {
        info.p4_access = Some(p4);
        if is_byte_rmw {
            let place = p4 & !3;
            let bank = place >> 24;
            if place == CCR || place == MMUCR || matches!(bank, 0xF2 | 0xF3 | 0xF6 | 0xF7) {
                info.invalidate_all = true;
            }
        } else if is_fmov64_store {
            let pair = m & !1;
            let bank = if m & 1 != 0 { &regs.xf } else { &regs.fr };
            classify_p4_write(p4 & !3, bank[pair], mmu, &mut info);
            classify_p4_write(p4.wrapping_add(4) & !3, bank[pair | 1], mmu, &mut info);
        } else if let Some(val) = write_val {
            classify_p4_write(p4 & !3, val << (8 * (p4 & 3)), mmu, &mut info);
        }
    }
    info
}

fn resolve_external_phys(chip: &Sh7750, addr: u32, access: Access, user: bool) -> Option<u32> {
    match addr >> 29 {
        4 | 5 => {
            let p = addr & EXTERNAL_MASK;
            if in_area_7(p) { None } else { Some(p) }
        }
        7 => None,
        _ => {
            if chip.on_chip.cache.ram_offset(addr).is_some() {
                return None;
            }
            let p = if chip.on_chip.mmu.on() {
                chip.on_chip.mmu.peek_data(addr, access, user).ok()? & EXTERNAL_MASK
            } else {
                addr & EXTERNAL_MASK
            };
            if in_area_7(p) { None } else { Some(p) }
        }
    }
}

fn resolve_p4_address(chip: &Sh7750, addr: u32, access: Access, user: bool) -> Option<u32> {
    match addr >> 29 {
        7 if is_store_queue(addr) => None,
        7 if addr >= P4_REGISTERS || (addr >> 27) == (0xF000_0000 >> 27) => Some(addr),
        7 | 4 | 5 => None,
        _ => {
            if chip.on_chip.cache.ram_offset(addr).is_some() || !chip.on_chip.mmu.on() {
                return None;
            }
            let phys = chip.on_chip.mmu.peek_data(addr, access, user).ok()? & EXTERNAL_MASK;
            if in_area_7(phys) {
                Some(phys | P4_BASE)
            } else {
                None
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn classify_p4_write(place: u32, value: u32, mmu: &Mmu, info: &mut PreStepInfo) {
    if place == CCR && value & CCR_ICI != 0 {
        info.invalidate_all = true;
    }
    if place == MMUCR {
        if value & MMUCR_TI != 0 {
            info.invalidate_all = true;
        } else if (mmu.mmucr() & MMUCR_SV == 0) && (value & MMUCR_SV != 0) {
            // Entering Single Virtual Mode after an SV=0 window where private
            // TLB entries may have been remapped: surgically drop any cached
            // SHARED_BLOCK_ASID entries from an earlier SV=1 era.
            info.asid_a = Some(SHARED_BLOCK_ASID);
        }
    }
    let bank = place >> 24;
    if !matches!(bank, 0xF2 | 0xF3 | 0xF6 | 0xF7) {
        return;
    }
    if mmu.mmucr() & MMUCR_SV != 0 {
        info.invalidate_all = true;
        return;
    }
    if bank == 0xF6 && place & 0x80 != 0 {
        let has_shared = mmu
            .unified()
            .iter()
            .chain(mmu.instruction())
            .any(|e| e.ptel & (PTEL_V | PTEL_SH) == (PTEL_V | PTEL_SH));
        if has_shared {
            info.invalidate_all = true;
        } else {
            info.asid_a = Some((mmu.asid() & 0xFF) as u16);
        }
        return;
    }
    let entry = match bank {
        0xF2 | 0xF3 => mmu.instruction()[((place >> 8) as usize) % 4],
        _ => mmu.unified()[((place >> 8) as usize) % 64],
    };
    let old_sh = entry.ptel & PTEL_SH != 0;
    let old_asid = (entry.pteh & PTEH_ASID) as u16;
    let (new_asid, new_sh) = match bank {
        0xF2 | 0xF6 => ((value & PTEH_ASID) as u16, old_sh),
        _ => (old_asid, (place & (1 << 23) == 0) && (value & PTEL_SH != 0)),
    };
    if old_sh || new_sh {
        info.invalidate_all = true;
    } else if old_asid == new_asid {
        info.asid_a = Some(old_asid);
    } else {
        info.asid_a = Some(old_asid);
        info.asid_b = Some(new_asid);
    }
}

const fn in_area_7(address: u32) -> bool {
    (address >> 26) & 7 == 7
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_sh7750::peripherals::ccn::{PTEH, PTEL, PTEL_D};

    #[test]
    fn advance_urc_matches_sh7750_urb_wraparound() {
        assert_eq!(advance_urc(0, 0), 1);
        assert_eq!(advance_urc(63, 0), 0);
        assert_eq!(advance_urc(31, 32), 0);
        assert_eq!(advance_urc(32, 32), 33);
        assert_eq!(advance_urc(63, 32), 0);
    }

    #[test]
    fn finalize_ldtlb_invalidation_tracks_post_fetch_urc_increment() {
        let mut chip = Sh7750::power_on(0, 0x0402_05C1);
        let page_4k = PTEL_V | PTEL_D | (1 << 4) | (3 << 5);
        // UTLB[5] = private ASID 1; UTLB[6] = shared (SH=1) page.
        let _ = chip
            .on_chip
            .mmu
            .write(0xF600_0500, 0x0010_0000 | 1 | (1 << 8));
        let _ = chip.on_chip.mmu.write(0xF700_0500, 0x0C01_0000 | page_4k);
        let _ = chip.on_chip.mmu.write(0xF600_0600, 0x0020_0000 | (1 << 8));
        let _ = chip
            .on_chip
            .mmu
            .write(0xF700_0600, 0x0C02_0000 | page_4k | PTEL_SH);

        // Before step: URC = 5, PTEH/PTEL prepare a private ASID 2 entry.
        let _ = chip.on_chip.mmu.write(PTEH, 0x0030_0000 | 2);
        let _ = chip.on_chip.mmu.write(PTEL, 0x0C03_0000 | page_4k);
        let _ = chip.on_chip.mmu.write(MMUCR, 5 << MMUCR_URC_SHIFT);

        let mut pre = inspect_op_effects(&chip, &chip.cpu.regs, Op::Ldtlb, 0x0038, 0x0010_0000);
        let ldtlb = pre.ldtlb.expect("LDTLB pre-info captured");

        // Simulate cold-ITLB fetch incrementing URC from 5 -> 6 before LDTLB!
        let _ = chip.on_chip.mmu.write(MMUCR, 6 << MMUCR_URC_SHIFT);
        finalize_ldtlb_invalidation(ldtlb, &chip.on_chip.mmu, &mut pre);
        assert!(
            pre.invalidate_all,
            "overwriting UTLB[6] (SH=1) after cold-ITLB URC bump must trigger invalidate_all"
        );
    }

    #[test]
    fn classify_p4_write_invalidates_shared_asid_on_sv_enable() {
        let mut mmu = Mmu::new();
        let _ = mmu.write(MMUCR, top_sh7750::peripherals::ccn::MMUCR_AT);
        let mut info = PreStepInfo::default();
        classify_p4_write(
            MMUCR,
            top_sh7750::peripherals::ccn::MMUCR_AT | MMUCR_SV,
            &mmu,
            &mut info,
        );
        assert!(!info.invalidate_all);
        assert_eq!(info.asid_a, Some(SHARED_BLOCK_ASID));
    }
}
