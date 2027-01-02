// SPDX-License-Identifier: MPL-2.0
//! SH-4 Play block scheduler, pre-decoded block cache engine, and exact
//! step-cost predictor (`PERF-01`, `PERF-03`).

use alloc::boxed::Box;
use core::convert::Infallible;
use core::num::NonZeroU64;

use top_block::{
    BlockBudget, BlockCache, BlockExit, BlockKey, BlockScheduler, BlockSlot, BlockStepOutcome,
    CacheStats, CodePageTracker, FallbackReason, IdleLoopHint, PageSpan,
};

use crate::chip::{External, FastAccessCounts, MemoryEffects, Sh7750, TlbInvalidation};
use crate::cpu::Event;
use crate::decode::{self, Op, flag};
use crate::dmac::Unit;
use crate::exception::Exception;
use crate::fpu::{self, FpuTrap};
use crate::isa;
use crate::mmu::Access;
use crate::peripherals::{EXTERNAL_MASK, is_store_queue};
use crate::play::block::{
    BlockTail, CachedBlock, CompiledBlock, DecodedOp, DelayedPair, IdlePattern, OpKind,
    analyze_idle_from_words, compile_block_fast, eval_pure_cmp,
};
use crate::play::fast_mem::{
    CodePageBitmap, FastMemoryBus, FastMemoryConfig, FastMemoryStats, SlowOnlyBus,
};
use crate::play::native::{
    NativeBlocks, NativeContext, NativeFailure, NativeHandle, NativeHost, NativeLink, NativeSlot,
    NativeStats, NativeStatus,
};
use crate::play::plain::{PlainAccess, execute_plain};
use crate::play::{
    CACHE_LINE_BYTES, CodeMemoryPolicy, DefaultCodeMemory, MAX_SINGLE_STEP_CYCLES, PAGE_SHIFT,
    PAGE_SIZE, Sh4PlayConfig, Sh4PlayStats, effective_asid, is_translated_pc, pack_mode,
};
use crate::regs::{Registers, fpscr, sr};
use crate::timing;

/// Core clocks of an exception or interrupt entry.
const ENTRY_CLOCKS: u64 = crate::play::ENTRY_CLOCKS as u64;

/// What of `SR` must stay the same in a run of linked blocks. `MD`, `RB`, `BL`
/// and `FD` are in the key of a block, and `BL` and `IMASK` decide whether an
/// interrupt enters.
const RUN_SR: u32 = sr::MD | sr::RB | sr::BL | sr::FD | sr::IMASK;

/// What of `FPSCR` is in the key of a block.
const KEY_FPSCR: u32 = fpscr::PR | fpscr::SZ | fpscr::FR | fpscr::DN | fpscr::RM;

/// First address user mode cannot access.
const PRIVILEGED_START: u32 = 0x8000_0000;

/// Transient SH-4 Play execution engine owning the pre-decoded block cache and
/// surgical code-page/ASID invalidation tracker (ADR-0095 §3).
///
/// This struct is strictly transient runtime state: it MUST NEVER enter
/// `top-state` layouts or savestate hashes. Call [`Self::on_state_restore`] or
/// [`Self::reset`] after every reset or state load.
#[derive(Clone, Debug)]
pub struct Sh4PlayEngine {
    config: Sh4PlayConfig,
    tracker: CodePageTracker,
    cache: BlockCache<CachedBlock>,
    /// The running block when the cache did not take it.
    uncached: Option<CompiledBlock>,
    native: NativeLink,
    code_pages: CodePageBitmap,
    forced_fallback: Option<FallbackReason>,
    stats: Sh4PlayStats,
    fast_mem_stats: FastMemoryStats,
}

impl Sh4PlayEngine {
    /// Creates a new Play engine with explicit configuration.
    #[must_use]
    pub fn new(config: Sh4PlayConfig) -> Self {
        let tracker = CodePageTracker::new(PAGE_SHIFT);
        let cache = BlockCache::new(config.cache_capacity, config.eviction_policy);
        Self {
            config,
            tracker,
            cache,
            uncached: None,
            native: NativeLink::default(),
            code_pages: CodePageBitmap::new(),
            forced_fallback: None,
            stats: Sh4PlayStats::default(),
            fast_mem_stats: FastMemoryStats::default(),
        }
    }

    /// Creates a new Play engine with [`Sh4PlayConfig::default`].
    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(Sh4PlayConfig::new())
    }

    /// Returns the active Play configuration.
    #[must_use]
    pub const fn config(&self) -> &Sh4PlayConfig {
        &self.config
    }

    /// Returns the active direct-RAM / Store Queue fast-memory configuration.
    #[must_use]
    pub const fn fast_memory_config(&self) -> FastMemoryConfig {
        self.config.fast_memory
    }

    /// Updates the direct-RAM / Store Queue fast-memory configuration at
    /// runtime (`FAST-PATHS.md` rule 4 off-switch).
    pub const fn set_fast_memory_config(&mut self, fast_memory: FastMemoryConfig) {
        self.config.fast_memory = fast_memory;
    }

    /// Switches the Play fast path on or off (`FAST-PATHS.md` rule 4).
    pub const fn set_enabled(&mut self, enabled: bool) {
        self.config.enabled = enabled;
    }

    /// Returns whether the Play fast path is currently enabled.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    /// Arms or clears deterministic forced-guard-failure fallback for testing
    /// and lockstep verification (ADR-0095 §4.4).
    pub const fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.forced_fallback = reason;
    }

    /// Returns the currently armed forced fallback reason, if any.
    #[must_use]
    pub const fn forced_fallback(&self) -> Option<FallbackReason> {
        self.forced_fallback
    }

    /// Returns cumulative Play execution and invalidation telemetry.
    #[must_use]
    pub const fn stats(&self) -> Sh4PlayStats {
        self.stats
    }

    /// Returns cumulative direct-RAM, Store Queue burst, and code-page bitmap
    /// telemetry (`PERF-04`).
    #[must_use]
    pub const fn fast_mem_stats(&self) -> FastMemoryStats {
        self.fast_mem_stats
    }

    /// Borrows the dense 1-bit-per-page code presence bitmap.
    #[must_use]
    pub const fn code_page_bitmap(&self) -> &CodePageBitmap {
        &self.code_pages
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
    pub const fn cache(&self) -> &BlockCache<CachedBlock> {
        &self.cache
    }

    /// Gives the engine a backend that runs blocks as host code, or takes it
    /// away with `None`. All handles of the backend before it are freed first.
    ///
    /// The backend is used only while [`Sh4PlayConfig::native`] is on. A copy of
    /// the engine starts without one.
    pub fn set_native_blocks(&mut self, backend: Option<Box<dyn NativeBlocks>>) {
        self.cache.set_removal_log(backend.is_some());
        self.native.replace(backend);
    }

    /// Switches host code on or off (`FAST-PATHS.md` rule 4). Off leaves the
    /// blocks to the cached interpreter and keeps their host code.
    pub const fn set_native_enabled(&mut self, enabled: bool) {
        self.config.native = enabled;
    }

    /// Returns whether blocks run as host code, and why not.
    #[must_use]
    pub const fn native_status(&self) -> NativeStatus {
        self.native.status(self.config.native)
    }

    /// Returns the counters of native execution.
    #[must_use]
    pub const fn native_stats(&self) -> NativeStats {
        self.native.stats()
    }

    /// Frees the host code of every block that left the cache. Called after
    /// each operation that can remove blocks. While a block runs, the backend
    /// is out, and [`Self::end_native_run`] does it instead. Without a backend
    /// this only empties the log, which a copy of an engine inherits.
    fn sync_native(&mut self) {
        if self.native.is_running() {
            return;
        }
        if self.cache.take_flush() {
            self.native.clear();
        }
        while let Some(removed) = self.cache.pop_removed() {
            self.native.release(removed.native);
        }
    }

    /// The block that runs from `slot`, or outside the cache without one.
    /// `None` once it was dropped.
    #[inline]
    fn running(&self, slot: Option<BlockSlot>) -> Option<&CompiledBlock> {
        block_in(&self.cache, self.uncached.as_ref(), slot)
    }

    /// Whether blocks can have host code.
    #[inline]
    const fn runs_native(&self) -> bool {
        self.config.native && self.native.has_backend()
    }

    /// Returns the host code of the block in `slot`, or `None` if the
    /// interpreter runs it.
    fn native_handle(&mut self, slot: BlockSlot) -> Option<NativeHandle> {
        let cached = self.cache.value_mut(slot)?;
        let handle = self.native.handle(&mut cached.native, &cached.block);
        if !self.native.has_backend() {
            self.cache.set_removal_log(false);
        }
        handle
    }

    /// Takes the backend back after a run and frees what the run removed.
    fn end_native_run(
        &mut self,
        backend: Box<dyn NativeBlocks>,
        result: Result<(), NativeFailure>,
    ) {
        self.native.end_run(backend);
        self.sync_native();
        if let Err(failure) = result {
            self.native.fail(failure);
            self.cache.set_removal_log(false);
        }
    }

    /// Drops all cached blocks, clears the code-page bitmap, and resets the
    /// epoch tracker (call on power-on, manual reset, or savestate restore per
    /// ADR-0095 §3.4).
    pub fn reset(&mut self) {
        self.cache.clear();
        self.sync_native();
        self.tracker.reset();
        self.code_pages.clear();
        self.stats.global_invalidations = self.stats.global_invalidations.saturating_add(1);
    }

    /// Drops all cached blocks and resets epochs after loading a savestate or
    /// rewind checkpoint (ADR-0095 §3.4).
    pub fn on_state_restore(&mut self) {
        self.reset();
    }

    /// Surgically invalidates all cached blocks whose canonical physical code
    /// page intersects `[phys_addr, phys_addr + byte_len)` (modulo the 29-bit
    /// physical address space).
    ///
    /// Ranges that wrap the 29-bit boundary (`0x2000_0000`) are split into two
    /// non-wrapping segments (`[start, 0x2000_0000)` and `[0, end]`) before
    /// invalidating both `CodePageTracker` and [`CodePageBitmap`] so their
    /// tracked pages never diverge.
    ///
    /// When [`FastMemoryConfig::use_code_page_bitmap`] is enabled and the range
    /// touches no word that a block was made from, nothing is dropped and the
    /// `CodePageTracker` is left alone.
    pub fn invalidate_write(&mut self, phys_addr: u32, byte_len: u32) -> usize {
        if byte_len == 0 {
            return 0;
        }
        if byte_len > EXTERNAL_MASK {
            return self.invalidate_all();
        }
        let start = phys_addr & EXTERNAL_MASK;
        let end = start.wrapping_add(byte_len - 1) & EXTERNAL_MASK;
        if end < start {
            let tail_len = (EXTERNAL_MASK - start) + 1;
            let head_len = end + 1;
            return self.invalidate_write_non_wrapping(start, tail_len)
                + self.invalidate_write_non_wrapping(0, head_len);
        }
        self.invalidate_write_non_wrapping(start, byte_len)
    }

    fn invalidate_write_non_wrapping(&mut self, phys: u32, byte_len: u32) -> usize {
        if byte_len == 0 {
            return 0;
        }
        if self.config.fast_memory.use_code_page_bitmap {
            if !self.code_pages.intersects_range(phys, byte_len) {
                self.fast_mem_stats.bitmap_skipped_invalidations = self
                    .fast_mem_stats
                    .bitmap_skipped_invalidations
                    .saturating_add(1);
                return 0;
            }
            self.fast_mem_stats.bitmap_triggered_invalidations = self
                .fast_mem_stats
                .bitmap_triggered_invalidations
                .saturating_add(1);
        }
        let removed =
            self.cache
                .invalidate_write(&mut self.tracker, u64::from(phys), u64::from(byte_len));
        self.sync_native();
        self.code_pages.clear_range(phys, byte_len);
        self.stats.write_invalidations = self.stats.write_invalidations.saturating_add(1);
        removed
    }

    /// Surgically invalidates all cached blocks whose canonical physical code
    /// page (via `policy.canonical_phys`) intersects
    /// `[phys_addr, phys_addr + byte_len)`, handling mirror aliases,
    /// mirror-boundary crossings, and 29-bit wraparound cleanly.
    pub fn invalidate_write_with_policy<F: CodeMemoryPolicy>(
        &mut self,
        phys_addr: u32,
        byte_len: u32,
        policy: &F,
    ) -> usize {
        if byte_len == 0 {
            return 0;
        }
        if byte_len > EXTERNAL_MASK {
            return self.invalidate_all();
        }
        let raw_start = phys_addr & EXTERNAL_MASK;
        let canon_start = policy.canonical_phys(raw_start);
        if byte_len == 1 {
            return self.invalidate_write(canon_start, 1);
        }
        let raw_end = raw_start.wrapping_add(byte_len - 1) & EXTERNAL_MASK;
        let canon_end = policy.canonical_phys(raw_end);
        if raw_end >= raw_start
            && canon_end >= canon_start
            && (canon_end - canon_start) == (byte_len - 1)
        {
            self.invalidate_write(canon_start, byte_len)
        } else {
            let mut removed = 0;
            let mut offset = 0_u32;
            while offset < byte_len {
                let cur = raw_start.wrapping_add(offset) & EXTERNAL_MASK;
                let page_rem = PAGE_SIZE - (cur & (PAGE_SIZE - 1));
                let chunk = page_rem.min(byte_len - offset);
                removed += self.invalidate_write(policy.canonical_phys(cur), chunk);
                offset += chunk;
            }
            removed
        }
    }

    /// Surgically invalidates cached blocks touched by an external DMA transfer
    /// to `[phys_addr, phys_addr + byte_len)`.
    pub fn notify_dma_write(&mut self, phys_addr: u32, byte_len: u32) -> usize {
        self.invalidate_write(phys_addr, byte_len)
    }

    /// Surgically invalidates cached blocks touched by an external DMA transfer
    /// using `policy.canonical_phys` so mirror aliases stay coherent.
    pub fn notify_dma_write_with_policy<F: CodeMemoryPolicy>(
        &mut self,
        phys_addr: u32,
        byte_len: u32,
        policy: &F,
    ) -> usize {
        self.invalidate_write_with_policy(phys_addr, byte_len, policy)
    }

    /// Surgically invalidates the 32-byte instruction-cache line containing
    /// `phys_addr` (for `ICBI`, `OCBWB`, `OCBI`, `OCBP`).
    pub fn invalidate_icbi(&mut self, phys_addr: u32) -> usize {
        let line_base = (phys_addr & EXTERNAL_MASK) & !(CACHE_LINE_BYTES - 1);
        self.stats.cache_flush_invalidations =
            self.stats.cache_flush_invalidations.saturating_add(1);
        if self.config.fast_memory.use_code_page_bitmap
            && !self
                .code_pages
                .intersects_range(line_base, CACHE_LINE_BYTES)
        {
            return 0;
        }
        let removed = self.cache.invalidate_cache_flush(
            &mut self.tracker,
            u64::from(line_base),
            u64::from(CACHE_LINE_BYTES),
        );
        self.sync_native();
        self.code_pages.clear_range(line_base, CACHE_LINE_BYTES);
        removed
    }

    /// Surgically invalidates every cached block tagged with `asid` (for
    /// `LDTLB` and single-ASID UTLB/ITLB writes).
    pub fn invalidate_asid(&mut self, asid: u16) -> usize {
        let removed = self.cache.invalidate_asid(&mut self.tracker, asid);
        self.sync_native();
        self.stats.asid_invalidations = self.stats.asid_invalidations.saturating_add(1);
        removed
    }

    /// Performs a global cache and epoch invalidation (`MMUCR.TI`, `CCR.ICI`,
    /// shared-page TLB updates).
    pub fn invalidate_all(&mut self) -> usize {
        let removed = self.cache.invalidate_all(&mut self.tracker);
        self.sync_native();
        self.code_pages.clear();
        self.stats.global_invalidations = self.stats.global_invalidations.saturating_add(1);
        removed
    }

    /// Runs one Exact part step (`Sh7750::part_with_fetch`) while keeping the
    /// block cache and code-page bitmap coherent with any writes, cache ops,
    /// TLB updates, or resets performed during that part.
    pub fn step_part_with_policy<E: External + ?Sized, F: CodeMemoryPolicy>(
        &mut self,
        chip: &mut Sh7750,
        external: &mut E,
        policy: &F,
    ) -> (Option<Event>, Option<(u32, u16)>) {
        let (event, issued, effects) = chip.part_with_fetch_and_effects(external);
        let _ = self.apply_effects_with_policy(effects, None, policy);
        (event, issued)
    }

    /// Moves one on-chip DMAC unit on `chip` and invalidates affected cached
    /// blocks using the identity physical address policy ([`DefaultCodeMemory`],
    /// without mirror canonicalisation).
    ///
    /// Boards with mirrored RAM regions (such as Dreamcast Area 3) should call
    /// [`Self::dma_unit_with_policy`] so writes to mirror aliases invalidate
    /// cached blocks tracked at their canonical physical page.
    pub fn dma_unit<E: External + ?Sized>(
        &mut self,
        chip: &mut Sh7750,
        external: &mut E,
    ) -> Option<Unit> {
        self.dma_unit_with_policy(chip, external, &DefaultCodeMemory)
    }

    /// Moves one on-chip DMAC unit on `chip` and invalidates affected cached
    /// blocks using `policy.canonical_phys`: surgically by canonical physical
    /// code-page span for external RAM writes (including mirrored aliases and
    /// mirror-boundary crossings), and conservatively ([`Self::invalidate_all`])
    /// when targeting Area-7 or P4 control/TLB space (`0x1C00_0000..`,
    /// `0xE000_0000..`).
    pub fn dma_unit_with_policy<E: External + ?Sized, F: CodeMemoryPolicy>(
        &mut self,
        chip: &mut Sh7750,
        external: &mut E,
        policy: &F,
    ) -> Option<Unit> {
        let unit = chip.dma_unit(external)?;
        if let Some(dest) = unit.destination {
            if in_area_7(dest & EXTERNAL_MASK) || dest >= 0xE000_0000 {
                let _ = self.invalidate_all();
            } else {
                let _ = self.notify_dma_write_with_policy(dest, unit.bytes, policy);
            }
        }
        Some(unit)
    }

    /// Computes the canonical [`BlockKey`] for `chip`'s current architectural
    /// state `(pc, mode, asid, page_epoch)`.
    #[must_use]
    pub fn current_key(&self, chip: &Sh7750) -> BlockKey {
        self.current_key_with_policy(chip, &DefaultCodeMemory)
    }

    /// Computes the canonical [`BlockKey`] using `policy.canonical_phys` so
    /// mirrored physical regions resolve to the same physical code-page epoch.
    #[must_use]
    pub fn current_key_with_policy<F: CodeMemoryPolicy>(
        &self,
        chip: &Sh7750,
        policy: &F,
    ) -> BlockKey {
        let pc = chip.cpu.regs.pc;
        let mode = pack_mode(&chip.cpu.regs, &chip.on_chip.mmu);
        let asid = effective_asid(pc, &chip.on_chip.mmu);
        let phys_page = chip.peek_instruction_address(pc).map_or_else(
            || u64::from(pc) >> PAGE_SHIFT,
            |p| u64::from(policy.canonical_phys(p)) >> PAGE_SHIFT,
        );
        let epoch = self.tracker.effective_epoch(phys_page, asid);
        BlockKey::new(u64::from(pc), mode, asid, epoch.get())
    }

    /// Binds this engine to `chip` and `external` with [`DefaultCodeMemory`] so
    /// it can be driven by [`top_block::BlockDriver`].
    pub fn bind<'a, E: External + ?Sized>(
        &'a mut self,
        chip: &'a mut Sh7750,
        external: &'a mut E,
    ) -> Sh4BlockExecutor<'a, E, DefaultCodeMemory> {
        Sh4BlockExecutor {
            chip,
            engine: self,
            external,
            policy: DefaultCodeMemory,
        }
    }

    /// Binds this engine to `chip`, `external`, and a custom
    /// [`CodeMemoryPolicy`] (to guard non-executable MMIO ranges or mark
    /// device-sync regions).
    pub fn bind_with_policy<'a, E: External + ?Sized, F: CodeMemoryPolicy>(
        &'a mut self,
        chip: &'a mut Sh7750,
        external: &'a mut E,
        policy: F,
    ) -> Sh4BlockExecutor<'a, E, F> {
        Sh4BlockExecutor {
            chip,
            engine: self,
            external,
            policy,
        }
    }

    /// Binds this engine to `chip`, a [`FastMemoryBus`] (direct RAM/ROM and
    /// fast Store Queue bursts), and a [`CodeMemoryPolicy`] so it can be driven
    /// by [`top_block::BlockDriver`].
    pub fn bind_fast<'a, E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy>(
        &'a mut self,
        chip: &'a mut Sh7750,
        external: &'a mut E,
        policy: F,
    ) -> Sh4FastBlockExecutor<'a, E, F> {
        Sh4FastBlockExecutor {
            chip,
            engine: self,
            external,
            policy,
            linked: false,
        }
    }

    fn record_fast_counts(&mut self, counts: FastAccessCounts) {
        self.fast_mem_stats.fast_reads = self
            .fast_mem_stats
            .fast_reads
            .saturating_add(counts.fast_reads);
        self.fast_mem_stats.fast_writes = self
            .fast_mem_stats
            .fast_writes
            .saturating_add(counts.fast_writes);
        self.fast_mem_stats.slow_fallbacks = self
            .fast_mem_stats
            .slow_fallbacks
            .saturating_add(counts.slow_fallbacks);
        self.fast_mem_stats.sq_fast_ram_bursts = self
            .fast_mem_stats
            .sq_fast_ram_bursts
            .saturating_add(counts.sq_fast_ram_bursts);
        self.fast_mem_stats.sq_slow_bursts = self
            .fast_mem_stats
            .sq_slow_bursts
            .saturating_add(counts.sq_slow_bursts);
    }

    /// Applies all write, cache-maintenance, TLB, and reset invalidations
    /// recorded in `effects`. Returns `true` if the blocks of `active_page` (the
    /// executing block's own canonical physical page) were dropped, so the
    /// executing block must not go on. A write to that page that touches no
    /// compiled word drops nothing.
    fn apply_effects_with_policy<F: CodeMemoryPolicy>(
        &mut self,
        effects: MemoryEffects,
        active_page: Option<u64>,
        policy: &F,
    ) -> bool {
        let mut self_invalidated = false;

        if effects.chip_reset {
            self.reset();
            return true;
        }
        if effects.ccr_ici || effects.mmucr_ti {
            let _ = self.invalidate_all();
            self_invalidated = true;
        }
        if let Some(tlb) = effects.tlb {
            match tlb {
                TlbInvalidation::All => {
                    let _ = self.invalidate_all();
                    self_invalidated = true;
                }
                TlbInvalidation::Asid(asid) => {
                    let _ = self.invalidate_asid(asid);
                    self_invalidated = true;
                }
                TlbInvalidation::TwoAsids(a, b) => {
                    let _ = self.invalidate_asid(a);
                    let _ = self.invalidate_asid(b);
                    self_invalidated = true;
                }
            }
        }
        for write in effects.ext_writes.into_iter().flatten() {
            let (phys, len) = write;
            if let Some(page) = active_page {
                let canon_start = policy.canonical_phys(phys);
                let span = self
                    .tracker
                    .span_for_range(u64::from(canon_start), u64::from(len));
                if span.contains_page(page)
                    && (!self.config.fast_memory.use_code_page_bitmap
                        || self.code_pages.intersects_range(canon_start, len))
                {
                    self_invalidated = true;
                }
            }
            let _ = self.invalidate_write_with_policy(phys, len, policy);
        }
        if let Some(phys) = effects.cache_block_phys {
            let canon = policy.canonical_phys(phys);
            if let Some(page) = active_page {
                if u64::from(canon) >> PAGE_SHIFT == page {
                    self_invalidated = true;
                }
            }
            let _ = self.invalidate_icbi(canon);
        }
        self_invalidated
    }
}

/// [`Sh4PlayEngine::running`] for a caller that uses other parts of the engine
/// while it reads the block.
#[inline]
fn block_in<'a>(
    cache: &'a BlockCache<CachedBlock>,
    uncached: Option<&'a CompiledBlock>,
    slot: Option<BlockSlot>,
) -> Option<&'a CompiledBlock> {
    match slot {
        Some(slot) => cache.entry(slot).map(|(_, cached)| &cached.block),
        None => uncached,
    }
}

/// Borrowing [`top_block::BlockScheduler`] adapter joining [`Sh7750`],
/// [`Sh4PlayEngine`], and an [`External`] bus.
pub struct Sh4BlockExecutor<'a, E: External + ?Sized, F: CodeMemoryPolicy = DefaultCodeMemory> {
    chip: &'a mut Sh7750,
    engine: &'a mut Sh4PlayEngine,
    external: &'a mut E,
    policy: F,
}

impl<E: External + ?Sized, F: CodeMemoryPolicy> BlockScheduler for Sh4BlockExecutor<'_, E, F> {
    type Error = Infallible;

    fn current_key(&self) -> BlockKey {
        self.engine.current_key_with_policy(self.chip, &self.policy)
    }

    fn detect_idle_loop(&self, key: BlockKey, budget: BlockBudget) -> Option<IdleLoopHint> {
        detect_idle_loop_impl(self.chip, self.engine, &self.policy, key, budget, |p| {
            self.external.peek16(p)
        })
    }

    fn advance_idle(
        &mut self,
        hint: IdleLoopHint,
        cycles_skipped: u64,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let mut slow = SlowOnlyBus(self.external);
        let mut fast = Sh4FastBlockExecutor {
            chip: self.chip,
            engine: self.engine,
            external: &mut slow,
            policy: &self.policy,
            linked: false,
        };
        fast.advance_idle(hint, cycles_skipped, budget)
    }

    fn forced_fallback_reason(&self, key: BlockKey, step_index: u64) -> Option<FallbackReason> {
        let _ = (key, step_index);
        self.engine.forced_fallback
    }

    fn execute_block(
        &mut self,
        key: BlockKey,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let mut slow = SlowOnlyBus(self.external);
        let mut fast = Sh4FastBlockExecutor {
            chip: self.chip,
            engine: self.engine,
            external: &mut slow,
            policy: &self.policy,
            linked: false,
        };
        fast.execute_block(key, budget)
    }

    fn step_exact_fallback(
        &mut self,
        reason: FallbackReason,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let mut slow = SlowOnlyBus(self.external);
        let mut fast = Sh4FastBlockExecutor {
            chip: self.chip,
            engine: self.engine,
            external: &mut slow,
            policy: &self.policy,
            linked: false,
        };
        fast.step_exact_fallback(reason, budget)
    }
}

/// Borrowing [`top_block::BlockScheduler`] adapter joining [`Sh7750`],
/// [`Sh4PlayEngine`], and a [`FastMemoryBus`] (`PERF-04`: direct RAM access,
/// fast Store Queue 32-byte bursts, and code-page bitmap invalidation).
pub struct Sh4FastBlockExecutor<
    'a,
    E: FastMemoryBus + ?Sized,
    F: CodeMemoryPolicy = DefaultCodeMemory,
> {
    chip: &'a mut Sh7750,
    engine: &'a mut Sh4PlayEngine,
    external: &'a mut E,
    policy: F,
    linked: bool,
}

fn preflight_fetch_impl<F: CodeMemoryPolicy>(
    chip: &Sh7750,
    engine: &Sh4PlayEngine,
    policy: &F,
    pc: u32,
) -> Result<u32, FallbackReason> {
    if !engine.config.enabled {
        return Err(FallbackReason::GuardFailed);
    }
    if chip.cpu.mid_step() {
        return Err(FallbackReason::GuardFailed);
    }
    if chip.ubc.active() {
        return Err(FallbackReason::BreakpointOrWatchpoint);
    }
    if chip.cpu.asleep() {
        return Err(FallbackReason::GuardFailed);
    }
    let user = !chip.cpu.regs.privileged();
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
        _ if chip.on_chip.mmu.on() => {
            let Ok(p) = chip.on_chip.mmu.peek_fetch(pc, user) else {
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
    if !policy.is_executable(phys) {
        return Err(FallbackReason::UnmappedOrMmioFetch);
    }
    Ok(phys)
}

fn hint_for_pattern_impl(chip: &Sh7750, pc: u32, pattern: IdlePattern) -> Option<IdleLoopHint> {
    let t = chip.cpu.regs.sr & sr::T != 0;
    match pattern {
        IdlePattern::BraSelfNop => Some(IdleLoopHint {
            loop_cycles: NonZeroU64::new(2).expect("nonzero"),
            instructions_per_iter: 2,
            next_pc: u64::from(pc),
        }),
        IdlePattern::BranchSelf { on_t } if t == on_t => Some(IdleLoopHint {
            loop_cycles: NonZeroU64::new(2).expect("nonzero"),
            instructions_per_iter: 1,
            next_pc: u64::from(pc),
        }),
        IdlePattern::DelayedBranchSelfNop { on_t } if t == on_t => Some(IdleLoopHint {
            loop_cycles: NonZeroU64::new(2).expect("nonzero"),
            instructions_per_iter: 2,
            next_pc: u64::from(pc),
        }),
        IdlePattern::CmpBranchSelf {
            cmp_word,
            cmp_op,
            on_t,
            has_delay_slot,
        } if t == on_t && eval_pure_cmp(&chip.cpu.regs, cmp_op, cmp_word) == Some(on_t) => {
            Some(IdleLoopHint {
                loop_cycles: NonZeroU64::new(3).expect("nonzero"),
                instructions_per_iter: if has_delay_slot { 3 } else { 2 },
                next_pc: u64::from(pc),
            })
        }
        _ => None,
    }
}

fn detect_idle_loop_impl<F: CodeMemoryPolicy>(
    chip: &Sh7750,
    engine: &Sh4PlayEngine,
    policy: &F,
    key: BlockKey,
    budget: BlockBudget,
    peek: impl Fn(u32) -> Option<u16>,
) -> Option<IdleLoopHint> {
    if !engine.config.enabled || !engine.config.allow_idle_collapse {
        return None;
    }
    if chip.cpu.mid_step() || chip.ubc.active() || chip.has_acceptable_interrupt() {
        return None;
    }

    // Pattern 1: Core is asleep after SLEEP; 1 cycle per idle tick, 0 instructions.
    if chip.cpu.asleep() {
        if budget.max_cycles == 0 {
            return None;
        }
        return Some(IdleLoopHint {
            loop_cycles: NonZeroU64::new(1).expect("nonzero"),
            instructions_per_iter: 0,
            next_pc: u64::from(chip.cpu.regs.pc),
        });
    }

    let pc = chip.cpu.regs.pc;
    let phys = preflight_fetch_impl(chip, engine, policy, pc).ok()?;
    let canon_phys = policy.canonical_phys(phys);
    // For MMU-translated code, only collapse once ITLB already holds the
    // entry as MRU so repeated fetches leave ITLB, URC, and LRUI unchanged.
    if is_translated_pc(pc, &chip.on_chip.mmu)
        && !chip
            .on_chip
            .mmu
            .is_itlb_mru_hit(pc, !chip.cpu.regs.privileged())
    {
        return None;
    }

    // Fast path: inspect the already-cached compiled block's pre-analyzed pattern,
    // accepting the hit only if its canonical physical address still matches.
    if let Some(CachedBlock { block, .. }) = engine.cache.peek(&key) {
        if block.phys_start == canon_phys {
            if let Some(pattern) = block.idle_pattern {
                return hint_for_pattern_impl(chip, pc, pattern);
            }
            return None;
        }
    }

    // Secondary path for cold cache / 0-capacity cache when the bus allows passive peek.
    let w0 = peek(phys)?;
    let same_page_next = ((pc.wrapping_add(2)) >> PAGE_SHIFT) == (pc >> PAGE_SHIFT);
    let w1 = if same_page_next && policy.is_executable(phys.wrapping_add(2)) {
        peek(phys.wrapping_add(2))
    } else {
        None
    };
    let pattern = analyze_idle_from_words(pc, w0, w1)?;
    hint_for_pattern_impl(chip, pc, pattern)
}

impl<E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy> Sh4FastBlockExecutor<'_, E, F> {
    /// Lets one step run linked blocks one after another (header of
    /// [`crate::play`]), unless the configuration has them off. Only for a board
    /// whose work between two blocks is covered by the reasons given there.
    #[must_use]
    pub fn linked(mut self) -> Self {
        self.linked = self.engine.config.linked_blocks;
        self
    }

    /// Whether `dop` needs the exact parts (header of [`crate::play`], "Two
    /// accesses in one instruction"): it makes two accesses, and one of them can
    /// reach a device. An address in translated memory counts as one.
    #[inline]
    fn needs_exact_parts(&self, dop: DecodedOp) -> bool {
        dop.kind == OpKind::TwoAccesses && self.reaches_device(dop.op, dop.word)
    }

    /// Whether one of the two accesses of `op` can reach a device.
    fn reaches_device(&self, op: Op, word: u16) -> bool {
        let regs = &self.chip.cpu.regs;
        let (n, m) = (decode::n(word), decode::m(word));
        // The second pointer is the first one, moved on, when both are the same
        // register.
        let pair = |size| {
            let second = if m == n { size } else { 0 };
            (regs.r[n], regs.r[m].wrapping_add(second), false)
        };
        let (first, second, writes) = match op {
            Op::AndByte | Op::OrByte | Op::XorByte => {
                let at = regs.gbr.wrapping_add(regs.r[0]);
                (at, at, true)
            }
            Op::TasB => (regs.r[n], regs.r[n], true),
            Op::MacL => pair(4),
            Op::MacW => pair(2),
            _ => return false,
        };
        let on_chip = &self.chip.on_chip;
        let device = |address: u32| {
            match address >> 29 {
                4 | 5 => {}
                7 => return true,
                _ if on_chip.cache.ram_offset(address).is_some() => return false,
                _ if on_chip.mmu.on() => return true,
                _ => {}
            }
            let external = address & EXTERNAL_MASK;
            self.policy.is_mmio(external) && (writes || !self.policy.is_free_read(external))
        };
        device(first) || device(second)
    }

    /// Executes one pre-decoded straight-line instruction inside a block.
    #[allow(clippy::too_many_lines)]
    fn exec_decoded_op(
        &mut self,
        dop: DecodedOp,
        cur_pc: u32,
        budget: BlockBudget,
        run: &mut BlockRunState,
    ) -> OpControl {
        let remaining_cycles = budget.max_cycles.saturating_sub(run.consumed);
        let remaining_insns = budget.max_instructions.saturating_sub(run.retired);
        if remaining_insns == 0 || remaining_cycles == 0 {
            return OpControl::Stop(BlockExit::BudgetExhausted);
        }

        // Check exact budget before committing this instruction.
        let issue = u64::from(dop.issue_cycles);
        match dop.kind {
            OpKind::ConditionalBranch => {
                let t = self.chip.cpu.regs.sr & sr::T != 0;
                let taken = matches!(dop.op, Op::Bt) == t;
                let target = decode::branch8_target(cur_pc, dop.word);
                let step_clocks = issue + u64::from(taken && target != cur_pc.wrapping_add(4));
                if step_clocks > remaining_cycles {
                    return OpControl::Stop(BlockExit::BudgetExhausted);
                }
                self.ensure_translated_fetch(cur_pc, &mut run.translated_fetched);
                let next_pc = if taken {
                    target
                } else {
                    cur_pc.wrapping_add(2)
                };
                self.chip.cpu.regs.pc = next_pc;
                #[allow(clippy::cast_possible_truncation)]
                self.chip.cpu.set_clocks(step_clocks as u32);
                run.consumed += step_clocks;
                run.retired += 1;
                run.committed = true;
                OpControl::Stop(BlockExit::Branch {
                    target: u64::from(next_pc),
                })
            }
            OpKind::Register | OpKind::Mova | OpKind::ModeRegister => {
                if issue > remaining_cycles {
                    return OpControl::Stop(BlockExit::BudgetExhausted);
                }
                self.ensure_translated_fetch(cur_pc, &mut run.translated_fetched);
                if dop.kind == OpKind::Mova {
                    self.chip.cpu.regs.r[0] = decode::pc_relative_long(cur_pc, dop.word);
                } else {
                    let ok = isa::execute_register(&mut self.chip.cpu.regs, dop.op, dop.word);
                    debug_assert!(ok, "classified Register op must be handled by isa");
                }
                self.chip.cpu.regs.pc = cur_pc.wrapping_add(2);
                self.chip.cpu.set_clocks(u32::from(dop.issue_cycles));
                run.consumed += issue;
                run.retired += 1;
                run.committed = true;
                if dop.kind == OpKind::ModeRegister {
                    OpControl::Stop(BlockExit::BudgetExhausted)
                } else {
                    OpControl::Continue
                }
            }
            OpKind::FpuArith => {
                let worst = issue + ENTRY_CLOCKS;
                if remaining_cycles < issue {
                    return OpControl::Stop(BlockExit::BudgetExhausted);
                }
                if remaining_cycles < worst {
                    if run.retired > 0 {
                        return OpControl::Stop(BlockExit::BudgetExhausted);
                    }
                    let (exact_cost, exact_insns) =
                        predict_exact_step_cost(self.chip, &*self.external);
                    if exact_cost > remaining_cycles || exact_insns > remaining_insns {
                        return OpControl::Stop(BlockExit::BudgetExhausted);
                    }
                }
                self.ensure_translated_fetch(cur_pc, &mut run.translated_fetched);
                match fpu::execute_fpu(&mut self.chip.cpu.regs, dop.op, dop.word) {
                    Ok(true) => {
                        self.chip.cpu.regs.pc = cur_pc.wrapping_add(2);
                        self.chip.cpu.set_clocks(u32::from(dop.issue_cycles));
                        run.consumed += issue;
                        run.retired += 1;
                        run.committed = true;
                        OpControl::Continue
                    }
                    Ok(false) => {
                        // Should never happen for classified FpuArith.
                        OpControl::Stop(BlockExit::BudgetExhausted)
                    }
                    Err(FpuTrap) => {
                        OpControl::Stop(self.take_fpu_trap(u32::from(dop.issue_cycles), false, run))
                    }
                }
            }
            OpKind::Memory | OpKind::TwoAccesses | OpKind::ModeMemory | OpKind::CacheBlock => {
                let worst = issue + ENTRY_CLOCKS;
                if remaining_cycles < issue || self.needs_exact_parts(dop) {
                    return OpControl::Stop(BlockExit::BudgetExhausted);
                }
                if remaining_cycles < worst {
                    if run.retired > 0 {
                        return OpControl::Stop(BlockExit::BudgetExhausted);
                    }
                    let (exact_cost, exact_insns) =
                        predict_exact_step_cost(self.chip, &*self.external);
                    if exact_cost > remaining_cycles || exact_insns > remaining_insns {
                        return OpControl::Stop(BlockExit::BudgetExhausted);
                    }
                }
                self.ensure_translated_fetch(cur_pc, &mut run.translated_fetched);
                let missed = core::mem::take(&mut run.missed);
                if !missed && let Some(code_written) = self.exec_plain(dop, cur_pc, run.active_page)
                {
                    self.chip.cpu.regs.pc = cur_pc.wrapping_add(2);
                    self.chip.cpu.set_clocks(u32::from(dop.issue_cycles));
                    run.consumed += issue;
                    run.retired += 1;
                    run.committed = true;
                    return if code_written || self.chip.ubc.active() {
                        OpControl::Stop(BlockExit::BudgetExhausted)
                    } else {
                        OpControl::Continue
                    };
                }
                self.external
                    .set_block_cycle_offset(run.before + run.consumed);
                let (res, effects, counts) = self.chip.execute_memory_play_fast(
                    self.external,
                    dop.op,
                    dop.word,
                    cur_pc,
                    self.engine.config.fast_memory,
                    1,
                );
                self.engine.record_fast_counts(counts);
                let self_inv = self.engine.apply_effects_with_policy(
                    effects,
                    Some(run.active_page),
                    &self.policy,
                );
                match res {
                    Ok(true) => {
                        self.chip.cpu.regs.pc = cur_pc.wrapping_add(2);
                        self.chip.cpu.set_clocks(u32::from(dop.issue_cycles));
                        run.consumed += issue;
                        run.retired += 1;
                        run.committed = true;
                        if let Some(sync_addr) = effects.device_sync_addr(&self.policy) {
                            return OpControl::Stop(BlockExit::DeviceSync {
                                address: u64::from(sync_addr),
                            });
                        }
                        if self_inv
                            || matches!(dop.kind, OpKind::ModeMemory | OpKind::CacheBlock)
                            || self.chip.ubc.active()
                        {
                            OpControl::Stop(BlockExit::BudgetExhausted)
                        } else {
                            OpControl::Continue
                        }
                    }
                    Ok(false) => OpControl::Stop(BlockExit::BudgetExhausted),
                    Err(fault) => {
                        let (_, chip_reset) = self.chip.enter_exception_from_play(
                            fault.exception,
                            Some(fault.address),
                            false,
                            u32::from(dop.issue_cycles),
                        );
                        if chip_reset {
                            self.engine.reset();
                        }
                        run.consumed += u64::from(self.chip.cpu.clocks());
                        run.retired += 1;
                        run.committed = true;
                        OpControl::Stop(BlockExit::Exception {
                            vector: fault.exception.code(),
                        })
                    }
                }
            }
            OpKind::DelayedBranch => OpControl::Stop(BlockExit::BudgetExhausted),
        }
    }

    /// Runs a memory instruction that stays in plain memory (`plain.rs`), with
    /// the same statistics as the full path. Returns whether it wrote code of
    /// `active_page`, or `None`, with nothing changed, when the full path has to
    /// run it.
    #[inline]
    fn exec_plain(&mut self, dop: DecodedOp, pc: u32, active_page: u64) -> Option<bool> {
        let config = self.engine.config.fast_memory;
        if !config.enabled
            || !config.plain_memory
            || !matches!(dop.kind, OpKind::Memory | OpKind::TwoAccesses)
        {
            return None;
        }
        let done = execute_plain(self.chip, self.external, dop.op, dop.word, pc)?;
        let engine = &mut *self.engine;
        let stats = &mut engine.fast_mem_stats;
        stats.fast_reads = stats.fast_reads.saturating_add(done.reads);
        let Some((phys, len)) = done.stored else {
            return Some(false);
        };
        stats.fast_writes = stats.fast_writes.saturating_add(1);
        debug_assert!(!self.policy.is_mmio(phys), "a device took a direct write");
        // The write is aligned, so it is in one page.
        if config.use_code_page_bitmap {
            let canonical = self.policy.canonical_phys(phys);
            if !engine.code_pages.intersects_range(canonical, len) {
                stats.bitmap_skipped_invalidations =
                    stats.bitmap_skipped_invalidations.saturating_add(1);
                return Some(false);
            }
        }
        let effects = MemoryEffects {
            ext_writes: [Some((phys, len)), None],
            ..MemoryEffects::default()
        };
        Some(engine.apply_effects_with_policy(effects, Some(active_page), &self.policy))
    }

    /// Executes a pre-decoded delayed branch and its delay slot at `branch_pc`.
    #[allow(clippy::too_many_lines)]
    fn exec_delayed_pair(
        &mut self,
        pair: DelayedPair,
        branch_pc: u32,
        budget: BlockBudget,
        run: &mut BlockRunState,
    ) -> BlockExit {
        let remaining_cycles = budget.max_cycles.saturating_sub(run.consumed);
        let remaining_insns = budget.max_instructions.saturating_sub(run.retired);

        let t = self.chip.cpu.regs.sr & sr::T != 0;
        let not_taken = (pair.branch.op == Op::Bts && !t) || (pair.branch.op == Op::Bfs && t);
        if not_taken {
            let cost = u64::from(pair.branch.issue_cycles);
            if cost > remaining_cycles || remaining_insns == 0 {
                return BlockExit::BudgetExhausted;
            }
            self.ensure_translated_fetch(branch_pc, &mut run.translated_fetched);
            let next_pc = branch_pc.wrapping_add(2);
            self.chip.cpu.regs.pc = next_pc;
            self.chip
                .cpu
                .set_clocks(u32::from(pair.branch.issue_cycles));
            run.consumed += cost;
            run.retired += 1;
            run.committed = true;
            return BlockExit::Branch {
                target: u64::from(next_pc),
            };
        }

        let base_cost = u64::from(pair.branch.issue_cycles) + u64::from(pair.slot.issue_cycles);
        let worst_cost = if pair.slot.can_fault() {
            base_cost + ENTRY_CLOCKS
        } else {
            base_cost
        };

        if remaining_cycles < base_cost || remaining_insns == 0 || self.needs_exact_parts(pair.slot)
        {
            return BlockExit::BudgetExhausted;
        }
        if remaining_cycles < worst_cost || remaining_insns < 2 {
            if run.retired > 0 {
                return BlockExit::BudgetExhausted;
            }
            let (exact_cost, exact_insns) = predict_exact_step_cost(self.chip, &*self.external);
            if exact_cost > remaining_cycles || exact_insns > remaining_insns {
                return BlockExit::BudgetExhausted;
            }
        }

        self.ensure_translated_fetch(branch_pc, &mut run.translated_fetched);

        // The target and PR come before the slot (cpu.rs quirk 3).
        let (target, pr) = delayed_target(&self.chip.cpu.regs, pair.branch, branch_pc);
        self.chip.cpu.regs.pr = pr;

        let slot_pc = branch_pc.wrapping_add(2);
        #[allow(clippy::cast_possible_truncation)]
        let base_clocks_u32 = base_cost as u32;

        match pair.slot.kind {
            OpKind::Register | OpKind::ModeRegister => {
                let ok =
                    isa::execute_register(&mut self.chip.cpu.regs, pair.slot.op, pair.slot.word);
                debug_assert!(ok);
                self.chip.cpu.regs.pc = target;
                self.chip.cpu.set_clocks(base_clocks_u32);
                run.consumed += base_cost;
                run.retired += 2;
                run.committed = true;
                BlockExit::Branch {
                    target: u64::from(target),
                }
            }
            OpKind::FpuArith => {
                match fpu::execute_fpu(&mut self.chip.cpu.regs, pair.slot.op, pair.slot.word) {
                    Ok(true) => {
                        self.chip.cpu.regs.pc = target;
                        self.chip.cpu.set_clocks(base_clocks_u32);
                        run.consumed += base_cost;
                        run.retired += 2;
                        run.committed = true;
                        BlockExit::Branch {
                            target: u64::from(target),
                        }
                    }
                    Ok(false) => BlockExit::BudgetExhausted,
                    Err(FpuTrap) => self.take_fpu_trap(base_clocks_u32, true, run),
                }
            }
            OpKind::Memory | OpKind::TwoAccesses | OpKind::ModeMemory | OpKind::CacheBlock => {
                if self
                    .exec_plain(pair.slot, slot_pc, run.active_page)
                    .is_some()
                {
                    self.chip.cpu.regs.pc = target;
                    self.chip.cpu.set_clocks(base_clocks_u32);
                    run.consumed += base_cost;
                    run.retired += 2;
                    run.committed = true;
                    return BlockExit::Branch {
                        target: u64::from(target),
                    };
                }
                self.external
                    .set_block_cycle_offset(run.before + run.consumed);
                let (res, effects, counts) = self.chip.execute_memory_play_fast(
                    self.external,
                    pair.slot.op,
                    pair.slot.word,
                    slot_pc,
                    self.engine.config.fast_memory,
                    2,
                );
                self.engine.record_fast_counts(counts);
                let _ = self.engine.apply_effects_with_policy(
                    effects,
                    Some(run.active_page),
                    &self.policy,
                );
                match res {
                    Ok(true) => {
                        self.chip.cpu.regs.pc = target;
                        self.chip.cpu.set_clocks(base_clocks_u32);
                        run.consumed += base_cost;
                        run.retired += 2;
                        run.committed = true;
                        if let Some(sync_addr) = effects.device_sync_addr(&self.policy) {
                            BlockExit::DeviceSync {
                                address: u64::from(sync_addr),
                            }
                        } else {
                            BlockExit::Branch {
                                target: u64::from(target),
                            }
                        }
                    }
                    Ok(false) => BlockExit::BudgetExhausted,
                    Err(fault) => {
                        let (_, chip_reset) = self.chip.enter_exception_from_play(
                            fault.exception,
                            Some(fault.address),
                            true,
                            base_clocks_u32,
                        );
                        if chip_reset {
                            self.engine.reset();
                        }
                        run.consumed += u64::from(self.chip.cpu.clocks());
                        run.retired += 1;
                        run.committed = true;
                        BlockExit::Exception {
                            vector: fault.exception.code(),
                        }
                    }
                }
            }
            OpKind::Mova | OpKind::ConditionalBranch | OpKind::DelayedBranch => {
                unreachable!("slot-illegal ops excluded at compile time")
            }
        }
    }

    /// Runs the block in `slot` ([`Sh4PlayEngine::running`]) with what the
    /// blocks before it left of the budget.
    fn run_block(
        &mut self,
        slot: Option<BlockSlot>,
        mut budget: BlockBudget,
        run: &mut LinkedRun,
    ) -> BlockExit {
        let Some(block) = self.engine.running(slot) else {
            return BlockExit::BudgetExhausted;
        };
        budget.max_cycles -= run.cycles;
        budget.max_instructions -= run.retired;
        // In translated memory the first instruction has to touch the MMU.
        let together = u64::from(block.worst_cycles) <= budget.max_cycles
            && block.instructions() <= budget.max_instructions
            && !is_translated_pc(block.start_pc, &self.chip.on_chip.mmu);
        let mut state = BlockRunState {
            together,
            active_page: u64::from(block.phys_start) >> PAGE_SHIFT,
            before: run.cycles,
            consumed: 0,
            retired: 0,
            committed: false,
            translated_fetched: false,
            missed: false,
            next: 0,
            exit: None,
        };
        if self.engine.runs_native()
            && let Some(slot) = slot
        {
            self.run_native(slot, budget, &mut state);
        }
        let exit = self.finish_block(slot, budget, &mut state);
        run.cycles += state.consumed;
        run.retired += state.retired;
        run.committed |= state.committed;
        run.blocks += u64::from(state.retired > 0);
        exit
    }

    /// The block after one that ended with `exit`, if the run can go on with it
    /// (header of [`crate::play`], "Linked blocks").
    fn next_linked(
        &mut self,
        exit: BlockExit,
        budget: BlockBudget,
        run: &mut LinkedRun,
    ) -> Option<BlockSlot> {
        if !matches!(exit, BlockExit::Branch { .. } | BlockExit::BudgetExhausted) {
            return None;
        }
        let regs = &self.chip.cpu.regs;
        if regs.sr & RUN_SR != run.sr || self.chip.ubc.active() || self.external.needs_board() {
            return None;
        }
        if regs.fpscr & KEY_FPSCR != run.fpscr {
            run.fpscr = regs.fpscr & KEY_FPSCR;
            run.mode = pack_mode(regs, &self.chip.on_chip.mmu);
        }
        let pc = regs.pc;
        let phys = pc & EXTERNAL_MASK;
        if is_translated_pc(pc, &self.chip.on_chip.mmu) || !self.policy.is_executable(phys) {
            return None;
        }
        let cache = &mut self.engine.cache;
        let slot = cache.find_recent(u64::from(pc), run.mode, 0)?;
        let (key, CachedBlock { block, .. }) = self.engine.cache.entry(slot)?;
        if block.idle_pattern.is_some()
            || u64::from(block.worst_cycles) > budget.max_cycles - run.cycles
            || block.instructions() > budget.max_instructions - run.retired
        {
            return None;
        }
        debug_assert_eq!(
            *key,
            self.engine.current_key_with_policy(self.chip, &self.policy),
            "a block in the cache is stale"
        );
        debug_assert_eq!(block.phys_start, self.policy.canonical_phys(phys));
        debug_assert!(!self.chip.cpu.asleep() && !self.chip.cpu.mid_step());
        debug_assert!(
            !self.chip.has_acceptable_interrupt(),
            "an interrupt waits for the end of the run"
        );
        Some(slot)
    }

    /// Runs the block in the interpreter, or what host code left of it. The
    /// block stays in the cache, and each instruction is read from there. So a
    /// block that was dropped ends in any case.
    fn finish_block(
        &mut self,
        slot: Option<BlockSlot>,
        budget: BlockBudget,
        run: &mut BlockRunState,
    ) -> BlockExit {
        if let Some(exit) = run.exit {
            return exit;
        }
        loop {
            if run.together
                && let Some(exit) = self.run_stretch(slot, run)
            {
                return exit;
            }
            let Some(block) = self.engine.running(slot) else {
                return BlockExit::BudgetExhausted;
            };
            let Some(&dop) = block.ops().get(run.next) else {
                let tail = block.tail;
                return self.exec_tail(tail, budget, run);
            };
            let cur_pc = self.chip.cpu.regs.pc;
            if let OpControl::Stop(exit) = self.exec_decoded_op(dop, cur_pc, budget, run) {
                return exit;
            }
            run.next += 1;
        }
    }

    /// Runs the instructions from `run.next` on that use registers and plain
    /// memory only, and books them together (header of [`crate::play`],
    /// "Stretches"). A delayed branch at the end goes with them. Stops before the
    /// first that needs more, and then [`Self::exec_decoded_op`] or
    /// [`Self::exec_tail`] goes on. Returns why the block ended, if it did.
    fn run_stretch(
        &mut self,
        slot: Option<BlockSlot>,
        run: &mut BlockRunState,
    ) -> Option<BlockExit> {
        let engine = &mut *self.engine;
        let block = block_in(&engine.cache, engine.uncached.as_ref(), slot)?;
        let config = engine.config.fast_memory;
        let plain = config.enabled && config.plain_memory;
        let pages = config.use_code_page_bitmap.then_some(&engine.code_pages);
        let (mut pc, mut last_clocks) = (self.chip.cpu.regs.pc, 0);
        let (mut cycles, mut retired) = (0_u32, 0_u32);
        let mut memory = StretchMemory::default();
        let mut end = StretchEnd::Single;
        let ops = &block.ops()[run.next..];
        for dop in ops {
            let mut clocks = u32::from(dop.issue_cycles);
            let mut next_pc = pc.wrapping_add(2);
            if dop.kind == OpKind::ConditionalBranch {
                let t = self.chip.cpu.regs.sr & sr::T != 0;
                if (dop.op == Op::Bt) == t {
                    next_pc = decode::branch8_target(pc, dop.word);
                    clocks += u32::from(next_pc != pc.wrapping_add(4));
                }
                end = StretchEnd::Branch;
            } else {
                match run_plain_op(self.chip, self.external, *dop, pc, plain) {
                    PlainOp::Done(access) => memory.add(access, &self.policy, pages),
                    PlainOp::Later => {
                        run.missed = dop.kind == OpKind::Memory;
                        break;
                    }
                    PlainOp::FpuTrap => {
                        end = StretchEnd::FpuTrap(clocks, false);
                        break;
                    }
                }
            }
            (pc, last_clocks) = (next_pc, clocks);
            cycles += clocks;
            retired += 1;
            if matches!(end, StretchEnd::Branch) || memory.code.is_some() {
                break;
            }
        }
        if let BlockTail::DelayedBranch(pair) = block.tail
            && retired as usize == ops.len()
            && memory.code.is_none()
        {
            let regs = &mut self.chip.cpu.regs;
            let t = regs.sr & sr::T != 0;
            let (branch, clocks) = (pair.branch, u32::from(pair.branch.issue_cycles));
            if matches!((branch.op, t), (Op::Bts, false) | (Op::Bfs, true)) {
                (pc, last_clocks) = (pc.wrapping_add(2), clocks);
                cycles += clocks;
                retired += 1;
                end = StretchEnd::Branch;
            } else {
                let clocks = clocks + u32::from(pair.slot.issue_cycles);
                let (target, pr) = delayed_target(regs, branch, pc);
                // The slot sees the new PR. One that runs later sets it again.
                let pr = core::mem::replace(&mut regs.pr, pr);
                let slot_pc = pc.wrapping_add(2);
                match run_plain_op(self.chip, self.external, pair.slot, slot_pc, plain) {
                    PlainOp::Done(access) => {
                        memory.add(access, &self.policy, pages);
                        (pc, last_clocks) = (target, clocks);
                        cycles += clocks;
                        retired += 2;
                        end = StretchEnd::Branch;
                    }
                    PlainOp::Later => self.chip.cpu.regs.pr = pr,
                    PlainOp::FpuTrap => end = StretchEnd::FpuTrap(clocks, true),
                }
            }
        }
        if retired > 0 {
            self.chip.cpu.regs.pc = pc;
            self.chip.cpu.set_clocks(last_clocks);
            run.consumed += u64::from(cycles);
            run.retired += retired;
            run.next += retired as usize;
            run.committed = true;
            let skipped = memory.writes - u64::from(memory.code.is_some());
            let stats = &mut engine.fast_mem_stats;
            stats.add_plain(memory.reads, memory.writes, skipped);
        }
        let dropped = memory.code.is_some_and(|write| {
            let effects = MemoryEffects {
                ext_writes: [Some(write), None],
                ..MemoryEffects::default()
            };
            let page = Some(run.active_page);
            engine.apply_effects_with_policy(effects, page, &self.policy)
        });
        match end {
            StretchEnd::Single => dropped.then_some(BlockExit::BudgetExhausted),
            StretchEnd::Branch => Some(BlockExit::Branch {
                target: u64::from(pc),
            }),
            StretchEnd::FpuTrap(clocks, in_slot) => Some(self.take_fpu_trap(clocks, in_slot, run)),
        }
    }

    /// Enters the exception of an FPU instruction that trapped. `clocks` are the
    /// issue clocks, with those of the branch when it is `in_slot`.
    fn take_fpu_trap(&mut self, clocks: u32, in_slot: bool, run: &mut BlockRunState) -> BlockExit {
        let exception = Exception::FpuException;
        let (_, chip_reset) = self
            .chip
            .enter_exception_from_play(exception, None, in_slot, clocks);
        if chip_reset {
            self.engine.reset();
        }
        run.consumed += u64::from(self.chip.cpu.clocks());
        run.retired += 1;
        run.committed = true;
        BlockExit::Exception {
            vector: exception.code(),
        }
    }

    /// Ends a block after its straight-line instructions.
    fn exec_tail(
        &mut self,
        tail: BlockTail,
        budget: BlockBudget,
        run: &mut BlockRunState,
    ) -> BlockExit {
        if let BlockTail::DelayedBranch(pair) = tail {
            let branch_pc = self.chip.cpu.regs.pc;
            self.exec_delayed_pair(pair, branch_pc, budget, run)
        } else {
            BlockExit::BudgetExhausted
        }
    }

    /// Lets the backend run as much of the block in `slot` as it wants. What it
    /// leaves is for the interpreter, and `run` says where that starts.
    fn run_native(&mut self, slot: BlockSlot, budget: BlockBudget, run: &mut BlockRunState) {
        let Some(handle) = self.engine.native_handle(slot) else {
            return;
        };
        let Some(&block) = self.engine.running(Some(slot)) else {
            return;
        };
        let Some(mut backend) = self.engine.native.begin_run() else {
            return;
        };
        let mut host = NativeRun {
            exec: self,
            block: &block,
            budget,
            run,
        };
        let result = backend.run(handle, &mut NativeContext::new(&mut host));
        self.engine.end_native_run(backend, result);
    }

    /// Updates `ITLB`, `URC`, and `LRUI` once on the first committed
    /// instruction of a translated (`P0`/`P3`, `MMUCR.AT = 1`) block.
    fn ensure_translated_fetch(&mut self, pc: u32, translated_fetched: &mut bool) {
        if *translated_fetched {
            return;
        }
        *translated_fetched = true;
        if is_translated_pc(pc, &self.chip.on_chip.mmu) {
            let user = !self.chip.cpu.regs.privileged();
            let res = self.chip.on_chip.mmu.fetch(pc, user);
            debug_assert!(res.is_ok(), "preflight_fetch guaranteed translation");
        }
    }
}

/// What one step of the driver has run: one block, or a run of linked ones.
struct LinkedRun {
    /// [`RUN_SR`] at the start.
    sr: u32,
    /// [`KEY_FPSCR`] now, and the mode of the key that goes with it.
    fpscr: u32,
    mode: u32,
    cycles: u64,
    retired: u32,
    committed: bool,
    /// Blocks that retired an instruction.
    blocks: u64,
}

#[allow(clippy::struct_excessive_bools)] // Independent facts about one run.
struct BlockRunState {
    /// The whole block fits in the budget and its code is not translated, so
    /// its instructions can run in stretches.
    together: bool,
    active_page: u64,
    /// Cycles of the run before this block.
    before: u64,
    consumed: u64,
    retired: u32,
    committed: bool,
    translated_fetched: bool,
    /// A stretch tried the next instruction, and it needs more than plain
    /// memory.
    missed: bool,
    /// Index of the next straight-line instruction.
    next: usize,
    /// Why the block ended, once it has.
    exit: Option<BlockExit>,
}

/// Whether host code may report `dop` as done: it changes registers and nothing
/// else. The others can fault, reach a device, drop blocks or change the mode,
/// so they need the interpreter.
const fn can_retire(dop: DecodedOp) -> bool {
    matches!(dop.kind, OpKind::Register | OpKind::Mova)
}

/// Why [`Sh4FastBlockExecutor::run_stretch`] stopped.
enum StretchEnd {
    /// The next instruction needs a step of its own, or there is none.
    Single,
    Branch,
    /// An FPU instruction with these issue clocks trapped, in a delay slot or
    /// not. It is not booked.
    FpuTrap(u32, bool),
}

/// What the instructions of a stretch did in memory.
#[derive(Default)]
struct StretchMemory {
    reads: u64,
    writes: u64,
    /// The 29-bit address and length of the last write, if that may hold the
    /// code of a block.
    code: Option<(u32, u32)>,
}

impl StretchMemory {
    /// Adds one instruction. Without `pages`, every write may be to code.
    #[inline]
    fn add<F: CodeMemoryPolicy>(
        &mut self,
        done: PlainAccess,
        policy: &F,
        pages: Option<&CodePageBitmap>,
    ) {
        self.reads += done.reads;
        let Some((phys, len)) = done.stored else {
            return;
        };
        self.writes += 1;
        debug_assert!(!policy.is_mmio(phys), "a device took a direct write");
        let canonical = policy.canonical_phys(phys);
        if pages.is_none_or(|pages| pages.intersects_range(canonical, len)) {
            self.code = Some((phys, len));
        }
    }
}

/// What came of one instruction in a stretch.
enum PlainOp {
    Done(PlainAccess),
    /// Nothing happened yet. The instruction needs a step of its own.
    Later,
    FpuTrap,
}

/// Runs `dop` at `pc` if it uses registers and plain memory only.
#[allow(clippy::inline_always)] // The body of the interpreter loop.
#[inline(always)]
fn run_plain_op<E: FastMemoryBus + ?Sized>(
    chip: &mut Sh7750,
    external: &mut E,
    dop: DecodedOp,
    pc: u32,
    plain: bool,
) -> PlainOp {
    match dop.kind {
        OpKind::Register => {
            let ok = isa::execute_register(&mut chip.cpu.regs, dop.op, dop.word);
            debug_assert!(ok, "classified Register op must be handled by isa");
        }
        OpKind::Mova => chip.cpu.regs.r[0] = decode::pc_relative_long(pc, dop.word),
        OpKind::Memory if plain => {
            return execute_plain(chip, external, dop.op, dop.word, pc)
                .map_or(PlainOp::Later, PlainOp::Done);
        }
        OpKind::FpuArith => match fpu::execute_fpu(&mut chip.cpu.regs, dop.op, dop.word) {
            Ok(true) => {}
            Ok(false) => return PlainOp::Later,
            Err(FpuTrap) => return PlainOp::FpuTrap,
        },
        _ => return PlainOp::Later,
    }
    PlainOp::Done(PlainAccess::default())
}

/// Where the delayed branch at `pc` goes when it is taken, and `PR` behind it.
#[inline]
fn delayed_target(regs: &Registers, branch: DecodedOp, pc: u32) -> (u32, u32) {
    let after_slot = pc.wrapping_add(4);
    let register = regs.r[decode::n(branch.word)];
    match branch.op {
        Op::Bts | Op::Bfs => (decode::branch8_target(pc, branch.word), regs.pr),
        Op::Bra => (decode::branch12_target(pc, branch.word), regs.pr),
        Op::Braf => (after_slot.wrapping_add(register), regs.pr),
        Op::Jmp => (register, regs.pr),
        Op::Bsr => (decode::branch12_target(pc, branch.word), after_slot),
        Op::Bsrf => (after_slot.wrapping_add(register), after_slot),
        Op::Jsr => (register, after_slot),
        Op::Rts => (regs.pr, regs.pr),
        _ => unreachable!("exact-only or non-delayed branch excluded at compile time"),
    }
}

enum OpControl {
    Continue,
    Stop(BlockExit),
}

/// The engine side of one native run. It has the only `&mut` to the executor,
/// and through it to the chip, the bus and the engine. `block` is a copy, so no
/// borrow of the cache lives across a step.
struct NativeRun<'r, 'e, E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy> {
    exec: &'r mut Sh4FastBlockExecutor<'e, E, F>,
    block: &'r CompiledBlock,
    budget: BlockBudget,
    run: &'r mut BlockRunState,
}

impl<E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy> NativeRun<'_, '_, E, F> {
    /// Books instructions whose effect on the registers is already there.
    fn commit(&mut self, instructions: u32, cycles: u64, last_clocks: u64, next_pc: u32) {
        debug_assert!(
            cycles <= self.remaining_cycles() && instructions <= self.remaining_instructions(),
            "native code retired more than the budget holds"
        );
        let pc = self.exec.chip.cpu.regs.pc;
        self.exec
            .ensure_translated_fetch(pc, &mut self.run.translated_fetched);
        self.exec.chip.cpu.regs.pc = next_pc;
        #[allow(clippy::cast_possible_truncation)]
        self.exec.chip.cpu.set_clocks(last_clocks as u32);
        self.run.consumed += cycles;
        self.run.retired += instructions;
        self.run.committed = true;
        self.exec.engine.native.booked(instructions);
    }
}

impl<E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy> NativeHost for NativeRun<'_, '_, E, F> {
    fn block(&self) -> &CompiledBlock {
        self.block
    }

    fn position(&self) -> usize {
        self.run.next
    }

    fn finished(&self) -> bool {
        self.run.exit.is_some()
    }

    fn remaining_cycles(&self) -> u64 {
        self.budget.max_cycles.saturating_sub(self.run.consumed)
    }

    fn remaining_instructions(&self) -> u32 {
        self.budget
            .max_instructions
            .saturating_sub(self.run.retired)
    }

    fn registers(&self) -> &Registers {
        &self.exec.chip.cpu.regs
    }

    fn registers_mut(&mut self) -> &mut Registers {
        &mut self.exec.chip.cpu.regs
    }

    fn step(&mut self) {
        if self.run.exit.is_some() {
            return;
        }
        let pc = self.exec.chip.cpu.regs.pc;
        if let Some(&dop) = self.block.ops().get(self.run.next) {
            match self.exec.exec_decoded_op(dop, pc, self.budget, self.run) {
                OpControl::Continue => self.run.next += 1,
                OpControl::Stop(exit) => self.run.exit = Some(exit),
            }
        } else {
            self.run.exit = Some(self.exec.exec_tail(self.block.tail, self.budget, self.run));
        }
    }

    fn retire(&mut self, count: usize) {
        assert!(self.run.exit.is_none(), "the block is finished");
        let end = self.run.next + count;
        let ops = &self.block.ops()[self.run.next..end];
        debug_assert!(
            ops.iter().all(|dop| can_retire(*dop)),
            "only register instructions can be retired"
        );
        let Some(last) = ops.last() else {
            return;
        };
        let last_clocks = u64::from(last.issue_cycles);
        let cycles: u64 = ops.iter().map(|dop| u64::from(dop.issue_cycles)).sum();
        #[allow(clippy::cast_possible_truncation)]
        let (instructions, bytes) = (count as u32, 2 * count as u32);
        let next_pc = self.exec.chip.cpu.regs.pc.wrapping_add(bytes);
        self.commit(instructions, cycles, last_clocks, next_pc);
        self.run.next = end;
    }

    fn retire_branch(&mut self, taken: bool, target: u32) {
        assert!(self.run.exit.is_none(), "the block is finished");
        let pc = self.exec.chip.cpu.regs.pc;
        let next = self.block.ops().get(self.run.next);
        let (instructions, cycles) = match (next, self.block.tail) {
            (Some(dop), _) if dop.kind == OpKind::ConditionalBranch => {
                let extra = taken && target != pc.wrapping_add(4);
                (1, u64::from(dop.issue_cycles) + u64::from(extra))
            }
            (None, BlockTail::DelayedBranch(pair)) if taken => {
                debug_assert!(can_retire(pair.slot), "the delay slot needs a step");
                let slot = u64::from(pair.slot.issue_cycles);
                (2, u64::from(pair.branch.issue_cycles) + slot)
            }
            (None, BlockTail::DelayedBranch(pair)) => (1, u64::from(pair.branch.issue_cycles)),
            _ => panic!("the next instruction is not a branch"),
        };
        let next_pc = if taken { target } else { pc.wrapping_add(2) };
        self.commit(instructions, cycles, cycles, next_pc);
        self.run.exit = Some(BlockExit::Branch {
            target: u64::from(next_pc),
        });
    }
}

impl<E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy> BlockScheduler
    for Sh4FastBlockExecutor<'_, E, F>
{
    type Error = Infallible;

    fn current_key(&self) -> BlockKey {
        self.engine.current_key_with_policy(self.chip, &self.policy)
    }

    fn detect_idle_loop(&self, key: BlockKey, budget: BlockBudget) -> Option<IdleLoopHint> {
        let use_fast = self.engine.config.fast_memory.enabled;
        detect_idle_loop_impl(self.chip, self.engine, &self.policy, key, budget, |p| {
            if use_fast {
                self.external
                    .fast_fetch16(p)
                    .or_else(|| self.external.peek16(p))
            } else {
                self.external.peek16(p)
            }
        })
    }

    fn advance_idle(
        &mut self,
        hint: IdleLoopHint,
        cycles_skipped: u64,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let key = self.current_key();
        let iters = cycles_skipped / hint.loop_cycles.get();
        let retired = if hint.instructions_per_iter == 0 {
            0
        } else {
            u32::try_from(iters.saturating_mul(u64::from(hint.instructions_per_iter)))
                .unwrap_or(u32::MAX)
        };

        // Keep `Cpu::clocks()` bit-identical to Exact's last finished step.
        if self.chip.cpu.asleep() {
            self.chip.cpu.set_clocks(0);
        } else {
            // Every active pure spin loop ends on a 2-clock branch (BRA+NOP, BT/BF, BT/S+NOP).
            self.chip.cpu.set_clocks(2);
        }

        self.engine.stats.idle_collapses = self.engine.stats.idle_collapses.saturating_add(1);
        self.engine.stats.idle_cycles_skipped = self
            .engine
            .stats
            .idle_cycles_skipped
            .saturating_add(cycles_skipped);
        self.engine.stats.idle_instructions = self
            .engine
            .stats
            .idle_instructions
            .saturating_add(u64::from(retired));

        let end_time = budget.end_time(cycles_skipped).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: hint.next_pc,
            cycles_consumed: cycles_skipped,
            instructions_retired: retired,
            end_time,
            exit: BlockExit::IdleWait { cycles_skipped },
            committed_side_effects: false,
        })
    }

    fn forced_fallback_reason(&self, _key: BlockKey, _step_index: u64) -> Option<FallbackReason> {
        self.engine.forced_fallback
    }

    fn execute_block(
        &mut self,
        key: BlockKey,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        let pc = self.chip.cpu.regs.pc;
        let phys_pc = match preflight_fetch_impl(self.chip, self.engine, &self.policy, pc) {
            Ok(phys) => phys,
            Err(reason) => return Ok(BlockStepOutcome::fallback(key, budget, reason)),
        };

        let canon_phys_pc = self.policy.canonical_phys(phys_pc);
        let phys_page = u64::from(canon_phys_pc) >> PAGE_SHIFT;
        let span = PageSpan::single(phys_page);
        let lookup_key = self
            .engine
            .tracker
            .key_for_span(u64::from(pc), key.mode, key.asid, span);

        let cached_hit = self.engine.cache.find(&lookup_key).filter(|&slot| {
            let block = self.engine.running(Some(slot));
            block.is_some_and(|block| block.phys_start == canon_phys_pc)
        });
        let slot = if cached_hit.is_some() {
            cached_hit
        } else {
            let (compiled, fast_fetches) = compile_block_fast(
                pc,
                phys_pc,
                key.mode,
                self.engine.config.max_block_instructions,
                self.external,
                &self.policy,
                self.engine.config.fast_memory.enabled,
            );
            self.engine.fast_mem_stats.fast_fetches = self
                .engine
                .fast_mem_stats
                .fast_fetches
                .saturating_add(fast_fetches);
            if compiled.len == 0 {
                if let BlockTail::Fallback(reason) = compiled.tail {
                    return Ok(BlockStepOutcome::fallback(key, budget, reason));
                }
            }
            self.engine.stats.blocks_compiled = self.engine.stats.blocks_compiled.saturating_add(1);
            let cached = CachedBlock {
                block: compiled,
                native: NativeSlot::default(),
            };
            let _ = self.engine.cache.insert(lookup_key, compiled.span, cached);
            self.engine.sync_native();
            // Also without a cache: a store of the running block into its own
            // code has to end it.
            self.engine
                .code_pages
                .mark_code(compiled.phys_start, compiled.byte_len());
            let slot = self.engine.cache.slot(&lookup_key);
            self.engine.uncached = slot.is_none().then_some(compiled);
            slot
        };

        let regs = &self.chip.cpu.regs;
        let mut run = LinkedRun {
            sr: regs.sr & RUN_SR,
            fpscr: regs.fpscr & KEY_FPSCR,
            mode: key.mode,
            cycles: 0,
            retired: 0,
            committed: false,
            blocks: 0,
        };
        let mut next = slot;
        let exit = loop {
            let before = run.retired;
            let exit = self.run_block(next, budget, &mut run);
            if !self.linked || run.retired == before {
                break exit;
            }
            match self.next_linked(exit, budget, &mut run) {
                Some(linked) => next = Some(linked),
                None => break exit,
            }
        };

        let stats = &mut self.engine.stats;
        stats.blocks_executed = stats.blocks_executed.saturating_add(run.blocks);
        stats.block_instructions = stats
            .block_instructions
            .saturating_add(u64::from(run.retired));

        let end_time = budget.end_time(run.cycles).unwrap_or(budget.start);
        Ok(BlockStepOutcome {
            key,
            next_pc: u64::from(self.chip.cpu.regs.pc),
            cycles_consumed: run.cycles,
            instructions_retired: run.retired,
            end_time,
            exit,
            committed_side_effects: run.committed,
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
            self.chip.cpu.set_clocks(0);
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
        self.external.set_block_cycle_offset(0);
        let (event, effects) = self.chip.step_with_effects_fast(self.external);
        let _ = self
            .engine
            .apply_effects_with_policy(effects, None, &self.policy);

        let (cycles, retired, exit, committed) = match event {
            Event::Executed => {
                let next_pc = self.chip.cpu.regs.pc;
                let exit = if let Some(addr) = effects.device_sync_addr(&self.policy) {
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
                let exit = if let Some(addr) = effects.device_sync_addr(&self.policy) {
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

        self.engine.stats.exact_instructions = self
            .engine
            .stats
            .exact_instructions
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

/// Outcome of a purely passive instruction fetch during step-cost prediction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PassiveFetch {
    /// Address error or MMU fetch fault (raises exception: 7 cycles).
    Fault,
    /// Passively inspected instruction word.
    Word(u16),
    /// External target whose bus does not provide passive [`External::peek16`]
    /// inspection (e.g. MMIO register): never call side-effectful `fetch16`/`read16`.
    Opaque,
}

/// Predicts the exact `(cycles, instructions_retired)` of the next atomic
/// `Sh7750::step` without mutating `chip` or issuing any side-effectful bus
/// reads or writes (uses [`External::peek16`] exclusively, falling back to a
/// conservative bound when passive inspection is unavailable).
///
/// Used near a tight [`BlockBudget`] horizon (`< MAX_SINGLE_STEP_CYCLES`) so
/// both Exact and Play stop at the exact same instruction boundary without ever
/// overshooting `budget.max_cycles` or `budget.max_instructions`.
#[allow(clippy::too_many_lines)]
pub fn predict_exact_step_cost<E: External + ?Sized>(chip: &Sh7750, external: &E) -> (u64, u32) {
    if chip.cpu.asleep() {
        return (1, 0);
    }

    let pc = chip.cpu.regs.pc;
    let asid = chip.on_chip.mmu.asid();
    let blocked = chip.cpu.regs.sr & sr::BL != 0;

    // A matching UBC break-before fires without executing the instruction at
    // `pc`, consuming exactly `ENTRY_CLOCKS` (7) cycles and 1 instruction.
    if !chip.cpu.mid_step()
        && chip.ubc.active()
        && !blocked
        && chip.ubc.would_break_before(pc, asid)
    {
        return (ENTRY_CLOCKS, 1);
    }

    let (cost, insns, raises_exception, touches_data_or_slot, may_unblock_bl) =
        predict_exact_step_cost_inner(chip, external);

    if chip.ubc.active()
        && !raises_exception
        && (!blocked || may_unblock_bl)
        && chip.ubc.may_break_after(pc, asid, touches_data_or_slot)
    {
        (cost.saturating_add(ENTRY_CLOCKS), insns)
    } else {
        (cost, insns)
    }
}

/// Returns `(cycles, instructions_retired, raises_exception, touches_data_or_slot, may_unblock_bl)`.
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
fn predict_exact_step_cost_inner<E: External + ?Sized>(
    chip: &Sh7750,
    external: &E,
) -> (u64, u32, bool, bool, bool) {
    let pc = chip.cpu.regs.pc;
    let user = !chip.cpu.regs.privileged();
    let double = chip.cpu.regs.fpscr & fpscr::PR != 0;
    let pending = chip.cpu.pending();

    // When resuming a suspended `Cpu::part` step, use the saved pending word
    // instead of re-reading RAM that DMA may have overwritten.
    let first_fetch = if let Some(&saved) = pending.first() {
        PassiveFetch::Word(saved as u16)
    } else {
        passive_fetch_word(chip, external, pc, user)
    };
    let word = match first_fetch {
        PassiveFetch::Fault => return (ENTRY_CLOCKS, 1, true, false, false),
        PassiveFetch::Opaque => return (MAX_SINGLE_STEP_CYCLES, 2, false, true, true),
        PassiveFetch::Word(w) => w,
    };
    let Some(entry) = decode::lookup(word) else {
        return (ENTRY_CLOCKS, 1, true, false, false);
    };
    let has = |bit: u8| entry.flags & bit != 0;
    if (has(flag::PRIVILEGED) && user) || (has(flag::FPU) && chip.cpu.regs.sr & sr::FD != 0) {
        return (ENTRY_CLOCKS, 1, true, false, false);
    }

    let issue = u64::from(timing::of(entry.op, double).map_or(1, |t| t.issue));
    let may_unblock_bl = matches!(entry.op, Op::LdcSr | Op::LdcLSr | Op::Rte);

    if entry.op == Op::Trapa {
        return (ENTRY_CLOCKS, 1, true, false, false);
    }
    if entry.op == Op::Sleep {
        // UBC does not raise a break after SLEEP (ubc.rs:361).
        return (issue, 1, true, false, false);
    }
    if entry.op == Op::Ldtlb || entry.op == Op::Mova {
        return (issue, 1, false, false, false);
    }
    if matches!(entry.op, Op::Bt | Op::Bf) {
        let t = chip.cpu.regs.sr & sr::T != 0;
        let taken = (entry.op == Op::Bt) == t;
        let target = decode::branch8_target(pc, word);
        return (
            issue + u64::from(taken && target != pc.wrapping_add(4)),
            1,
            false,
            false,
            false,
        );
    }
    if has(flag::MEMORY) {
        let faults = predict_memory_fault(chip, &chip.cpu.regs, entry.op, word, pc, user);
        return (
            issue + if faults { ENTRY_CLOCKS } else { 0 },
            1,
            faults,
            true,
            may_unblock_bl,
        );
    }
    if has(flag::DELAYED) {
        let t = chip.cpu.regs.sr & sr::T != 0;
        if (entry.op == Op::Bts && !t) || (entry.op == Op::Bfs && t) {
            return (issue, 1, false, false, false);
        }
        let slot_pc = pc.wrapping_add(2);
        // CPU-level slot fetch address errors (`Cpu::fetch`) fire before
        // `Watch::fetch` observes the slot address, raising
        // `InstructionAddressError` (`issue + ENTRY_CLOCKS`), not a 7-cycle
        // UBC break-before.
        if slot_pc & 1 != 0 || (user && slot_pc >= PRIVILEGED_START) {
            return (issue + ENTRY_CLOCKS, 1, true, true, false);
        }
        // A UBC break-before on a non-RTE delay slot restores the pre-step CPU
        // state before running the slot and charges only `ENTRY_CLOCKS` (7).
        if entry.op != Op::Rte
            && pending.len() < 2
            && chip.ubc.active()
            && (chip.cpu.regs.sr & sr::BL == 0)
            && chip.ubc.would_break_before_slot(
                pc,
                slot_pc,
                chip.on_chip.mmu.asid(),
                chip.cpu.mid_step(),
            )
        {
            return (ENTRY_CLOCKS, 1, true, false, false);
        }
        // RTE fetches its slot with the old SR, then restores SSR before executing it.
        let slot_fetch = if let Some(&saved_slot) = pending.get(1) {
            PassiveFetch::Word(saved_slot as u16)
        } else {
            passive_fetch_word(chip, external, slot_pc, user)
        };
        let slot_word = match slot_fetch {
            PassiveFetch::Fault => return (issue + ENTRY_CLOCKS, 1, true, true, false),
            PassiveFetch::Opaque => return (MAX_SINGLE_STEP_CYCLES, 2, false, true, true),
            PassiveFetch::Word(w) => w,
        };
        let mut slot_regs = chip.cpu.regs;
        if entry.op == Op::Rte {
            slot_regs.set_sr(slot_regs.ssr);
        }
        let slot_user = !slot_regs.privileged();
        let slot_double = slot_regs.fpscr & fpscr::PR != 0;
        let Some(slot_entry) = decode::lookup(slot_word) else {
            return (issue + ENTRY_CLOCKS, 1, true, true, false);
        };
        let slot_has = |bit: u8| slot_entry.flags & bit != 0;
        if slot_has(flag::SLOT_ILLEGAL)
            || (slot_has(flag::PRIVILEGED) && slot_user)
            || (slot_has(flag::FPU) && slot_regs.sr & sr::FD != 0)
        {
            return (issue + ENTRY_CLOCKS, 1, true, true, false);
        }
        let slot_issue = u64::from(timing::of(slot_entry.op, slot_double).map_or(1, |t| t.issue));
        if slot_has(flag::MEMORY) {
            let faults = predict_memory_fault(
                chip,
                &slot_regs,
                slot_entry.op,
                slot_word,
                slot_pc,
                slot_user,
            );
            return if faults {
                (issue + slot_issue + ENTRY_CLOCKS, 1, true, true, false)
            } else {
                (issue + slot_issue, 2, false, true, may_unblock_bl)
            };
        }
        let fpu_faults = slot_has(flag::FPU)
            && fpu::execute_fpu(&mut slot_regs, slot_entry.op, slot_word).is_err();
        return if fpu_faults {
            (issue + slot_issue + ENTRY_CLOCKS, 1, true, true, false)
        } else {
            (
                issue + slot_issue,
                2,
                slot_entry.op == Op::Sleep,
                true,
                may_unblock_bl,
            )
        };
    }

    if has(flag::FPU) {
        let mut tmp_regs = chip.cpu.regs;
        if fpu::execute_fpu(&mut tmp_regs, entry.op, word).is_err() {
            return (issue + ENTRY_CLOCKS, 1, true, false, false);
        }
    }
    (issue, 1, false, false, may_unblock_bl)
}

fn passive_fetch_word<E: External + ?Sized>(
    chip: &Sh7750,
    external: &E,
    pc: u32,
    user: bool,
) -> PassiveFetch {
    if pc & 1 != 0 || (pc >= PRIVILEGED_START && user) {
        return PassiveFetch::Fault;
    }
    match pc >> 29 {
        4 | 5 => {
            let p = pc & EXTERNAL_MASK;
            if in_area_7(p) {
                PassiveFetch::Word(0)
            } else {
                external
                    .peek16(p)
                    .map_or(PassiveFetch::Opaque, PassiveFetch::Word)
            }
        }
        7 => PassiveFetch::Word(0),
        _ if chip.on_chip.mmu.on() => {
            let Ok(raw) = chip.on_chip.mmu.peek_fetch(pc, user) else {
                return PassiveFetch::Fault;
            };
            let p = raw & EXTERNAL_MASK;
            if in_area_7(p) {
                PassiveFetch::Word(0)
            } else {
                external
                    .peek16(p)
                    .map_or(PassiveFetch::Opaque, PassiveFetch::Word)
            }
        }
        _ => {
            let p = pc & EXTERNAL_MASK;
            if in_area_7(p) {
                PassiveFetch::Word(0)
            } else {
                external
                    .peek16(p)
                    .map_or(PassiveFetch::Opaque, PassiveFetch::Word)
            }
        }
    }
}

/// Whether a memory operation writes to P4 registers (and if so, its value).
#[derive(Clone, Copy)]
enum P4Write {
    /// Not a P4 register write (reads, `PREF`, `OCBI`, `OCBP`, `OCBWB`).
    None,
    /// P4 register write with a known value (exact associative-write check).
    Known(u32),
    /// P4 register write whose value is not pre-extracted (conservative check).
    Unknown,
}

/// Checks whether a memory instruction would raise a data address, TLB, or
/// associative UTLB multiple-hit fault without mutating chip state or touching
/// external data memory.
#[allow(clippy::too_many_lines)]
fn predict_memory_fault(
    chip: &Sh7750,
    regs: &Registers,
    op: Op,
    word: u16,
    pc: u32,
    user: bool,
) -> bool {
    let n = decode::n(word);
    let m = decode::m(word);
    let (rn, rm, r0, gbr) = (regs.r[n], regs.r[m], regs.r[0], regs.gbr);
    let double = regs.fpscr & fpscr::SZ != 0;
    let fpu_size = if double { 8 } else { 4 };

    let check = |addr: u32, size: u32, access: Access, p4_write: P4Write| -> bool {
        if addr & (size - 1) != 0 {
            return true;
        }
        if user && addr >= PRIVILEGED_START && !is_store_queue(addr) {
            return true;
        }
        match addr >> 29 {
            7 if is_store_queue(addr) => {
                if user && chip.on_chip.mmu.queues_privileged() {
                    return true;
                }
                if chip.on_chip.mmu.on() {
                    chip.on_chip.mmu.peek_data(addr, access, user).is_err()
                } else {
                    false
                }
            }
            // Privileged associative UTLB array writes (`0xF6xxxx80`) can raise
            // `DataTlbMultipleHit` (+7 cycles) when multiple UTLB entries match.
            // Cache block ops (`OCBI`) do not write P4 registers and use `P4Write::None`.
            7 if !user && (addr >> 24) == 0xF6 && (addr & 0x80) != 0 => match p4_write {
                P4Write::None => false,
                P4Write::Known(val) => {
                    let shifted = val << (8 * (addr & 3));
                    chip.on_chip.mmu.peek_associative_write_multihit(shifted)
                }
                P4Write::Unknown => true,
            },
            4 | 5 | 7 => false,
            _ => {
                if chip.on_chip.cache.ram_offset(addr).is_some() {
                    return false;
                }
                if chip.on_chip.mmu.on() {
                    chip.on_chip.mmu.peek_data(addr, access, user).is_err()
                } else {
                    false
                }
            }
        }
    };

    match op {
        Op::MovPcW => check(
            decode::pc_relative_word(pc, word),
            2,
            Access::Read,
            P4Write::None,
        ),
        Op::MovPcL => check(
            decode::pc_relative_long(pc, word),
            4,
            Access::Read,
            P4Write::None,
        ),
        Op::StoreB => check(rn, 1, Access::Write, P4Write::Known(rm & 0xFF)),
        Op::StoreW => check(rn, 2, Access::Write, P4Write::Known(rm & 0xFFFF)),
        Op::StoreL => check(rn, 4, Access::Write, P4Write::Known(rm)),
        Op::MovcaL => check(rn, 4, Access::Write, P4Write::Known(r0)),
        Op::LoadB | Op::PopB => check(rm, 1, Access::Read, P4Write::None),
        Op::LoadW | Op::PopW => check(rm, 2, Access::Read, P4Write::None),
        Op::LoadL | Op::PopL => check(rm, 4, Access::Read, P4Write::None),
        Op::PushB => check(
            rn.wrapping_sub(1),
            1,
            Access::Write,
            P4Write::Known(rm & 0xFF),
        ),
        Op::PushW => check(
            rn.wrapping_sub(2),
            2,
            Access::Write,
            P4Write::Known(rm & 0xFFFF),
        ),
        Op::PushL => check(rn.wrapping_sub(4), 4, Access::Write, P4Write::Known(rm)),
        Op::StcLSr
        | Op::StcLGbr
        | Op::StcLVbr
        | Op::StcLSsr
        | Op::StcLSpc
        | Op::StcLSgr
        | Op::StcLDbr
        | Op::StcLBank
        | Op::StsLMach
        | Op::StsLMacl
        | Op::StsLPr
        | Op::StsLFpscr
        | Op::StsLFpul => check(rn.wrapping_sub(4), 4, Access::Write, P4Write::Unknown),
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
        | Op::LdsLFpul => check(rn, 4, Access::Read, P4Write::None),
        Op::StoreDispB => check(
            rm.wrapping_add(decode::disp4(word)),
            1,
            Access::Write,
            P4Write::Known(r0 & 0xFF),
        ),
        Op::StoreDispW => check(
            rm.wrapping_add(decode::disp4(word) << 1),
            2,
            Access::Write,
            P4Write::Known(r0 & 0xFFFF),
        ),
        Op::StoreDispL => check(
            rn.wrapping_add(decode::disp4(word) << 2),
            4,
            Access::Write,
            P4Write::Known(rm),
        ),
        Op::LoadDispB => check(
            rm.wrapping_add(decode::disp4(word)),
            1,
            Access::Read,
            P4Write::None,
        ),
        Op::LoadDispW => check(
            rm.wrapping_add(decode::disp4(word) << 1),
            2,
            Access::Read,
            P4Write::None,
        ),
        Op::LoadDispL => check(
            rm.wrapping_add(decode::disp4(word) << 2),
            4,
            Access::Read,
            P4Write::None,
        ),
        Op::StoreIndexB => check(
            rn.wrapping_add(r0),
            1,
            Access::Write,
            P4Write::Known(rm & 0xFF),
        ),
        Op::StoreIndexW => check(
            rn.wrapping_add(r0),
            2,
            Access::Write,
            P4Write::Known(rm & 0xFFFF),
        ),
        Op::StoreIndexL => check(rn.wrapping_add(r0), 4, Access::Write, P4Write::Known(rm)),
        Op::LoadIndexB => check(rm.wrapping_add(r0), 1, Access::Read, P4Write::None),
        Op::LoadIndexW => check(rm.wrapping_add(r0), 2, Access::Read, P4Write::None),
        Op::LoadIndexL => check(rm.wrapping_add(r0), 4, Access::Read, P4Write::None),
        Op::StoreGbrB => check(
            gbr.wrapping_add(decode::imm8(word)),
            1,
            Access::Write,
            P4Write::Known(r0 & 0xFF),
        ),
        Op::StoreGbrW => check(
            gbr.wrapping_add(decode::imm8(word) << 1),
            2,
            Access::Write,
            P4Write::Known(r0 & 0xFFFF),
        ),
        Op::StoreGbrL => check(
            gbr.wrapping_add(decode::imm8(word) << 2),
            4,
            Access::Write,
            P4Write::Known(r0),
        ),
        Op::LoadGbrB => check(
            gbr.wrapping_add(decode::imm8(word)),
            1,
            Access::Read,
            P4Write::None,
        ),
        Op::LoadGbrW => check(
            gbr.wrapping_add(decode::imm8(word) << 1),
            2,
            Access::Read,
            P4Write::None,
        ),
        Op::LoadGbrL => check(
            gbr.wrapping_add(decode::imm8(word) << 2),
            4,
            Access::Read,
            P4Write::None,
        ),
        Op::Pref => {
            if is_store_queue(rn) {
                check(rn, 1, Access::Read, P4Write::None)
            } else {
                false
            }
        }
        Op::Ocbi => {
            if user && rn >= PRIVILEGED_START && !is_store_queue(rn) {
                true
            } else if is_store_queue(rn) {
                false
            } else {
                check(rn, 1, Access::Write, P4Write::None)
            }
        }
        Op::Ocbp | Op::Ocbwb => {
            if user && rn >= PRIVILEGED_START && !is_store_queue(rn) {
                true
            } else if is_store_queue(rn) {
                false
            } else {
                check(rn, 1, Access::Read, P4Write::None)
            }
        }
        Op::AndByte | Op::OrByte | Op::XorByte => {
            let addr = gbr.wrapping_add(r0);
            check(addr, 1, Access::Read, P4Write::None)
                || check(addr, 1, Access::Write, P4Write::Unknown)
        }
        Op::TstByte => check(gbr.wrapping_add(r0), 1, Access::Read, P4Write::None),
        Op::TasB => {
            check(rn, 1, Access::Read, P4Write::None)
                || check(rn, 1, Access::Write, P4Write::Unknown)
        }
        Op::MacL => {
            let second = if m == n { rn.wrapping_add(4) } else { rm };
            check(rn, 4, Access::Read, P4Write::None)
                || check(second, 4, Access::Read, P4Write::None)
        }
        Op::MacW => {
            let second = if m == n { rn.wrapping_add(2) } else { rm };
            check(rn, 2, Access::Read, P4Write::None)
                || check(second, 2, Access::Read, P4Write::None)
        }
        Op::FmovLoad | Op::FmovPop => check(rm, fpu_size, Access::Read, P4Write::None),
        Op::FmovLoadIndex => check(rm.wrapping_add(r0), fpu_size, Access::Read, P4Write::None),
        Op::FmovStore => check(rn, fpu_size, Access::Write, P4Write::Unknown),
        Op::FmovStoreIndex => check(
            rn.wrapping_add(r0),
            fpu_size,
            Access::Write,
            P4Write::Unknown,
        ),
        Op::FmovPush => check(
            rn.wrapping_sub(fpu_size),
            fpu_size,
            Access::Write,
            P4Write::Unknown,
        ),
        _ => false,
    }
}

const fn in_area_7(address: u32) -> bool {
    (address >> 26) & 7 == 7
}
