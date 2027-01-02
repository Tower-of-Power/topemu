// SPDX-License-Identifier: MPL-2.0
//! SH-4 Play block execution, cached pre-decoded interpreter, surgical
//! invalidation, and provably pure idle-loop collapse (`PERF-01`, `PERF-03`).
//!
//! # Model replaced and guards (`docs/process/FAST-PATHS.md`)
//!
//! This module is a **Proved** fast path derived directly from the Exact SH-4
//! interpreter in [`crate::chip::Sh7750::step`] and [`crate::cpu::Cpu::step`]:
//!
//! - **Pre-decoded basic blocks (`PERF-03`):** Straight-line SH-4 sequences
//!   within a single 1 KiB physical code page (SH-4's minimum TLB page size)
//!   are fetched and decoded once into [`CompiledBlock`] entries stored in
//!   [`top_block::BlockCache`] and tracked by [`top_block::CodePageTracker`].
//!   Every [`BlockKey`](top_block::BlockKey) encodes `(pc, mode, asid, page_epoch)`,
//!   packing `SR.MD`, `SR.RB`, `SR.BL`, `SR.FD`, `FPSCR.PR`, `FPSCR.SZ`,
//!   `FPSCR.FR`, `FPSCR.DN`, `FPSCR.RM`, `MMUCR.AT`, `MMUCR.SV`, and
//!   `MMUCR.SQMD` into `mode` and `PTEH.ASID` into `asid` (for translated
//!   `P0`/`P3` blocks; `0` when physical or MMU off).
//! - **Runs of linked blocks:** with [`Sh4FastBlockExecutor::linked`] one step
//!   of the driver runs block after block, without the board between them. See
//!   "Linked blocks" below.
//! - **Surgical invalidation (`PERF-03`):** Writes to external memory, store
//!   queue `PREF` bursts, DMA writes, `OCBI`/`OCBP`/`OCBWB`/`ICBI` cache
//!   maintenance, `CCR.ICI`, `LDTLB`, `MMUCR.TI`, and TLB memory-mapped array
//!   writes (including associative UTLB writes) invalidate only the affected
//!   physical page span, ASID, or global epoch.
//! - **Idle-loop collapse (`PERF-01`):** Provably pure, side-effect-free wait
//!   loops (`SLEEP`, `BRA -2; NOP`, `BT`/`BF -2`, `BT/S`/`BF/S -2; NOP`, and
//!   unchanged-condition `CMP`/`TST` + `BT`/`BF` spin loops) collapse whole
//!   iterations up to `BlockBudget::max_cycles` and `max_instructions` when no
//!   interrupt is acceptable, UBC is inactive, and (for translated code) the
//!   ITLB entry is already the MRU hit.
//! - **Pre-side-effect fallback guard (ADR-0095 §2.4):** Before committing any
//!   architectural or bus side effect, [`Sh4BlockExecutor`] falls back to Exact
//!   (`BlockExit::FallbackToExact`) whenever the fast path is disabled,
//!   [`Cpu::mid_step`](crate::cpu::Cpu::mid_step) is active, UBC comparators
//!   are active, instruction fetch targets unmapped/MMIO/P4/Area-7 space or
//!   would fault in the MMU, a delayed branch straddles a 1 KiB page boundary,
//!   an illegal/privileged/FPU-disabled/system (`TRAPA`/`SLEEP`/`LDTLB`/`RTE`)
//!   instruction begins the block, or a deterministic test injects a forced
//!   guard failure (`FallbackReason::ForcedByTest`).
//! - **Host code ([`native`]):** the host may give the engine a backend that
//!   runs cached blocks as host code. The engine keeps its one cache and its one
//!   tracker, so a block and its host code become invalid together. Whatever the
//!   backend does not run goes through the same interpreter functions, inside
//!   the same block. Off by default ([`Sh4PlayConfig::native`]). No backend is
//!   used for a block that is not in the cache, and a backend that fails is
//!   removed and reported with its reason ([`NativeStatus::Failed`]).
//!   [`native`] has the contract and its guards.
//! - **Plain memory:** a load or store that stays in RAM, or reads ROM, without
//!   translation runs without the record of side effects that the others need.
//!   The header of `plain.rs` has its guards.
//!   [`FastMemoryConfig::plain_memory`] switches it off.
//!
//! # Linked blocks
//!
//! Between two blocks a board finds out whether an event is due, an interrupt
//! can enter or a device has work. After most blocks none of that can have
//! changed, so a board can ask for a run: the executor goes from a block to the
//! one at the new PC by itself. The result is that of the same blocks one by
//! one. It is a board's choice, because only the board knows what else it does
//! between two blocks, and [`Sh4PlayConfig::linked_blocks`] switches it off.
//!
//! A run ends, and the driver goes on from there, when one of these is true:
//!
//! 1. The block ended with a device access, an exception or a fallback. That
//!    includes every access to a register of the chip: `CCR`, `MMUCR`, `PTEH`,
//!    the interrupt controller, the timers and the UBC.
//! 2. [`FastMemoryBus::needs_board`] says so.
//! 3. `SR.MD`, `RB`, `BL`, `FD` or `IMASK` is not what it was at the start of
//!    the run. An interrupt that had to wait can enter now.
//! 4. The next PC goes through the MMU, or its memory holds no code at this
//!    moment ([`CodeMemoryPolicy::is_executable`]).
//! 5. The next block is not where the cache found it last, or is an idle loop.
//!    The driver looks it up, compiles it, or skips the turns of the loop.
//! 6. The longest possible pass of the next block does not fit in what is left
//!    of the budget, in cycles or in instructions. So no block of a run stops
//!    for the budget where it would not have stopped alone.
//!
//! No link is stored. The cache finds the next block by all that a lookup
//! depends on, and each part of it has one of two guards:
//!
//! - In the key: the PC with its segment, so P0, P1 and P2 have different
//!   blocks; and `mode`, with `SR.MD`, `RB`, `BL` and `FD`, all of `FPSCR` that
//!   changes an instruction, and `MMUCR.AT`, `SV` and `SQMD`. A run follows
//!   `FPSCR` from block to block and ends before any of the others changes.
//! - By removal: a write to code, `ICBI`, `CCR.ICI`, `LDTLB` and `MMUCR.TI`
//!   take the blocks out of the cache, and what is not in it is not found.
//!
//! `CCR.ICE` and `OCE` are in neither. Blocks come from memory and not from the
//! instruction cache, and a data access looks at `CCR` each time.
//!
//! Each block of a run gives its accesses the clock that it would give them
//! alone: the cycles of the run before it count. Statistics are added once per
//! run, and no savestate holds them.
//!
//! # Two accesses in one instruction
//!
//! `AND.B`, `OR.B` and `XOR.B` on `@(R0,GBR)`, `TAS.B`, `MAC.L` and `MAC.W` make
//! two accesses, and no other instruction does. A block runs an instruction
//! whole. If the first access starts a transfer or raises an interrupt line, a
//! board acts before the second one. So a block ends before the instruction,
//! also when it is in a delay slot, if one of its addresses can reach a device.
//! In a slot that is before the branch. Nothing of the instruction is done then,
//! and a block that would start with it consumes nothing, so the board has to run
//! the exact parts ([`Sh4PlayEngine::step_part_with_policy`]).
//!
//! # Stretches
//!
//! Most instructions use registers and plain memory only. Nothing can look at
//! the chip between two of them: no device is reached, no event can become due
//! inside the budget, and an interrupt enters between blocks. So when the
//! longest possible pass of a block fits in the budget, the engine runs such
//! instructions one after another, and writes `PC`, the clocks of the last
//! instruction and the counts once behind them. Before an instruction that
//! needs more, everything is written, and the instruction runs by itself. That
//! is a device access, a fault, an instruction that changes the mode, and one
//! with two accesses. A delayed branch belongs to a stretch with the instruction
//! in its slot, or runs by itself with it. A write to code and an FPU trap end a
//! stretch.
//!
//! A block that may not fit, or that is in translated memory, runs one
//! instruction at a time with a budget test before each.
//!
//! # Savestate and determinism invariants (ADR-0095 §3.4)
//!
//! Everything in this module is transient runtime state outside `top-state`.
//! That includes host code. Nothing here enters `schemas/*.lock`, savestates,
//! rewind checkpoints, or machine identity hashes. Call
//! [`Sh4PlayEngine::on_state_restore`] (or [`Sh4PlayEngine::reset`]) whenever a
//! savestate is loaded or the chip resets.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§1–4, 7
//! - `docs/process/FAST-PATHS.md`
//! - `crates/top-sh7750/src/chip.rs` (`Sh7750::step`)
//! - `crates/top-sh7750/src/cpu.rs` (`Cpu::step`)
//! - `crates/top-sh7750/src/mmu.rs` (`Mmu::fetch`, `Mmu::load`, `Mmu::write`)
//! - `crates/top-sh7750/src/cache.rs` (`Cache::write`, `CCR_ICI`)

pub mod block;
pub mod engine;
pub mod fast_mem;
pub mod native;
mod plain;

pub use block::{
    BlockTail, CachedBlock, CompiledBlock, DecodedOp, DelayedPair, IdlePattern, OpKind,
};
pub use engine::{Sh4BlockExecutor, Sh4FastBlockExecutor, Sh4PlayEngine, predict_exact_step_cost};
pub use fast_mem::{
    CodePageBitmap, FastBusBridge, FastLookup, FastMemError, FastMemTable, FastMemoryBus,
    FastMemoryConfig, FastMemoryStats, FastRamMap, FastRegion, FastRegionDesc, FastRegionKind,
    SlowOnlyBus,
};
pub use native::{
    NativeBlocks, NativeCompile, NativeContext, NativeFailure, NativeHandle, NativeStats,
    NativeStatus,
};

use top_block::EvictionPolicy;

use crate::mmu::Mmu;
use crate::peripherals::EXTERNAL_MASK;
use crate::peripherals::ccn::{MMUCR_AT, MMUCR_SQMD, MMUCR_SV};
use crate::regs::{Registers, fpscr, sr};

/// Power-of-two shift for SH-4 code page tracking (`1 << 10 = 1024` bytes,
/// matching the SH-4 minimum TLB page size of 1 KiB).
pub const PAGE_SHIFT: u8 = 10;

/// SH-4 code page size in bytes (1 KiB).
pub const PAGE_SIZE: u32 = 1 << PAGE_SHIFT;

/// Maximum pre-decoded instructions in a single [`CompiledBlock`].
pub const MAX_BLOCK_OPS: usize = 32;

/// Core clocks of an exception or interrupt entry (mirrors `cpu::ENTRY_CLOCKS`).
const ENTRY_CLOCKS: u16 = 7;

/// SH-4 instruction/operand cache line width in bytes (32 bytes).
pub const CACHE_LINE_BYTES: u32 = 32;

/// Upper bound on core cycles a single atomic SH-4 step can consume
/// (`RTE (5) + TAS.B (5) + exception entry (7) = 17`, rounded to `18`).
pub const MAX_SINGLE_STEP_CYCLES: u64 = 18;

/// Bit positions packed into [`top_block::BlockKey::mode`] for the SH-4.
pub mod mode_bits {
    /// `SR.MD` (privileged mode).
    pub const SR_MD: u32 = 1 << 0;
    /// `SR.RB` (general register bank select).
    pub const SR_RB: u32 = 1 << 1;
    /// `SR.BL` (exception/interrupt block).
    pub const SR_BL: u32 = 1 << 2;
    /// `SR.FD` (FPU disable).
    pub const SR_FD: u32 = 1 << 3;
    /// `FPSCR.PR` (double-precision mode).
    pub const FPSCR_PR: u32 = 1 << 4;
    /// `FPSCR.SZ` (64-bit FMOV transfer size).
    pub const FPSCR_SZ: u32 = 1 << 5;
    /// `FPSCR.FR` (FPU register bank select).
    pub const FPSCR_FR: u32 = 1 << 6;
    /// `FPSCR.DN` (denormalization flush-to-zero mode).
    pub const FPSCR_DN: u32 = 1 << 7;
    /// `FPSCR.RM` (2-bit rounding mode field shift).
    pub const FPSCR_RM_SHIFT: u32 = 8;
    /// `FPSCR.RM` (2-bit rounding mode mask in place).
    pub const FPSCR_RM_MASK: u32 = 0x3 << FPSCR_RM_SHIFT;
    /// `MMUCR.AT` (address translation enable).
    pub const MMUCR_AT: u32 = 1 << 10;
    /// `MMUCR.SV` (single virtual memory mode).
    pub const MMUCR_SV: u32 = 1 << 11;
    /// `MMUCR.SQMD` (store queue privileged-only mode).
    pub const MMUCR_SQMD: u32 = 1 << 12;
}

/// Packs all SH-4 execution, FPU, privilege, and MMU mode bits that affect
/// decoding, legality, register banking, or translation into a canonical
/// [`top_block::BlockKey::mode`] value (ADR-0095 §3.1).
#[must_use]
pub const fn pack_mode(regs: &Registers, mmu: &Mmu) -> u32 {
    let mut mode = 0_u32;
    if regs.sr & sr::MD != 0 {
        mode |= mode_bits::SR_MD;
    }
    if regs.sr & sr::RB != 0 {
        mode |= mode_bits::SR_RB;
    }
    if regs.sr & sr::BL != 0 {
        mode |= mode_bits::SR_BL;
    }
    if regs.sr & sr::FD != 0 {
        mode |= mode_bits::SR_FD;
    }
    if regs.fpscr & fpscr::PR != 0 {
        mode |= mode_bits::FPSCR_PR;
    }
    if regs.fpscr & fpscr::SZ != 0 {
        mode |= mode_bits::FPSCR_SZ;
    }
    if regs.fpscr & fpscr::FR != 0 {
        mode |= mode_bits::FPSCR_FR;
    }
    if regs.fpscr & fpscr::DN != 0 {
        mode |= mode_bits::FPSCR_DN;
    }
    mode |= (regs.fpscr & fpscr::RM) << mode_bits::FPSCR_RM_SHIFT;
    let mmucr = mmu.mmucr();
    if mmucr & MMUCR_AT != 0 {
        mode |= mode_bits::MMUCR_AT;
    }
    if mmucr & MMUCR_SV != 0 {
        mode |= mode_bits::MMUCR_SV;
    }
    if mmucr & MMUCR_SQMD != 0 {
        mode |= mode_bits::MMUCR_SQMD;
    }
    mode
}

/// Returns `true` when `pc` lies in untranslated physical space (`P1` or `P2`:
/// `0x8000_0000..=0xBFFF_FFFF`).
#[must_use]
pub const fn is_physical_pc(pc: u32) -> bool {
    matches!(pc >> 29, 4 | 5)
}

/// Returns `true` when `pc` undergoes MMU translation (`P0`/`U0` or `P3` while
/// `MMUCR.AT == 1`).
#[must_use]
pub const fn is_translated_pc(pc: u32, mmu: &Mmu) -> bool {
    mmu.on() && !is_physical_pc(pc) && (pc >> 29 != 7)
}

/// Returns the [`top_block::BlockKey::asid`] for `pc` under `mmu`: `PTEH.ASID`
/// when `pc` is MMU-translated (`P0`/`P3` with `MMUCR.AT = 1`), and `0` when
/// physical (`P1`/`P2`) or MMU is disabled (ADR-0095 §3.1).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn effective_asid(pc: u32, mmu: &Mmu) -> u16 {
    if is_translated_pc(pc, mmu) {
        (mmu.asid() & 0xFF) as u16
    } else {
        0
    }
}

/// Classifies 29-bit external physical addresses for Play block compilation
/// and observable device synchronisation.
///
/// The default trait methods are **fail-safe / conservative**: every external
/// address defaults to non-executable (`is_executable = false`) and observable
/// MMIO (`is_mmio = true`), so an unconfigured policy always falls back cleanly
/// to Exact and never compiles MMIO as cacheable RAM or suppresses
/// `BlockExit::DeviceSync`. Boards and test fixtures implement this trait to
/// whitelist their RAM/ROM regions and identify MMIO ranges explicitly.
pub trait CodeMemoryPolicy {
    /// Returns `true` if `phys_addr` (29-bit external address) is
    /// side-effect-free RAM/ROM that may be pre-decoded and cached.
    ///
    /// Defaults to `false` (fail-safe: falls back to Exact with
    /// `FallbackReason::UnmappedOrMmioFetch` before any side effect).
    fn is_executable(&self, _phys_addr: u32) -> bool {
        false
    }

    /// Returns `true` if a data access to `phys_addr` (29-bit external
    /// address) touches an observable external MMIO device whose state must
    /// terminate the block with `BlockExit::DeviceSync`.
    ///
    /// Defaults to `true` (fail-safe: synchronises on external data accesses).
    fn is_mmio(&self, _phys_addr: u32) -> bool {
        true
    }

    /// Returns `true` if a data read of up to one word at `phys_addr`, an
    /// address of [`Self::is_mmio`], changes nothing in the device and gives
    /// the board no work. The block goes on after such a read. An instruction
    /// that also writes to external memory ends it all the same.
    ///
    /// Defaults to `false` (fail-safe: every device access ends the block).
    fn is_free_read(&self, _phys_addr: u32) -> bool {
        false
    }

    /// Canonicalises a 29-bit external physical address for code-page tracking
    /// and surgical invalidation so mirror aliases of the same backing RAM
    /// (such as Dreamcast Area 3's 4× 16 MiB mirrors `0x0C00_0000..=0x0FFF_FFFF`)
    /// always resolve to the same physical code page.
    ///
    /// Defaults to masking to 29 bits (`phys_addr & 0x1FFF_FFFF`).
    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        phys_addr & EXTERNAL_MASK
    }
}

impl<F: CodeMemoryPolicy + ?Sized> CodeMemoryPolicy for &F {
    fn is_executable(&self, phys_addr: u32) -> bool {
        (**self).is_executable(phys_addr)
    }

    fn is_mmio(&self, phys_addr: u32) -> bool {
        (**self).is_mmio(phys_addr)
    }

    fn is_free_read(&self, phys_addr: u32) -> bool {
        (**self).is_free_read(phys_addr)
    }

    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        (**self).canonical_phys(phys_addr)
    }
}

/// Fail-safe default memory policy using the conservative [`CodeMemoryPolicy`]
/// defaults (`is_executable = false`, `is_mmio = true`).
///
/// Machines and boards should bind via [`Sh4PlayEngine::bind_with_policy`] with
/// their real RAM/ROM/MMIO map (or opt into [`AllRamCodeMemory`] for flat-RAM
/// tests without external MMIO).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DefaultCodeMemory;

impl CodeMemoryPolicy for DefaultCodeMemory {}

/// Opt-in flat-RAM memory policy treating all non-Area-7 29-bit external
/// addresses as executable RAM and non-MMIO (intended for flat-RAM tests and
/// isolated micro-benchmarks without external MMIO devices).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AllRamCodeMemory;

impl CodeMemoryPolicy for AllRamCodeMemory {
    fn is_executable(&self, _phys_addr: u32) -> bool {
        true
    }

    fn is_mmio(&self, _phys_addr: u32) -> bool {
        false
    }
}

/// Runtime configuration for [`Sh4PlayEngine`] (transient, never serialised).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent switches.
pub struct Sh4PlayConfig {
    /// Master off-switch for the Play fast path (`FAST-PATHS.md` rule 4).
    /// When `false`, every step delegates immediately to Exact.
    pub enabled: bool,
    /// Maximum cached pre-decoded blocks (`0` disables caching while keeping
    /// block scheduling active).
    pub cache_capacity: usize,
    /// Deterministic eviction policy for [`top_block::BlockCache`].
    pub eviction_policy: EvictionPolicy,
    /// Maximum straight-line instructions compiled per block (`1..=MAX_BLOCK_OPS`).
    pub max_block_instructions: usize,
    /// Permits proved idle-loop collapse when `BlockBudget::allow_idle_collapse`
    /// is also `true`.
    pub allow_idle_collapse: bool,
    /// Direct-RAM and Store Queue fast-memory configuration (`PERF-04`).
    pub fast_memory: FastMemoryConfig,
    /// Runs blocks as host code when the engine has a backend
    /// ([`Sh4PlayEngine::set_native_blocks`]). Off by default.
    pub native: bool,
    /// Lets a board that asks for it run blocks without a stop between them
    /// (module header, "Linked blocks").
    pub linked_blocks: bool,
}

impl Sh4PlayConfig {
    /// Default configuration for SH-4 Play execution: enabled, 16,384-entry LRU
    /// cache, 32-instruction basic blocks, idle-loop collapse and direct-RAM
    /// fast memory enabled. One second of a game can use almost 20,000 blocks
    /// (`docs/research/dc/performance.md`, "Size of the block cache").
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            cache_capacity: 1 << 14,
            eviction_policy: EvictionPolicy::Lru,
            max_block_instructions: MAX_BLOCK_OPS,
            allow_idle_collapse: true,
            fast_memory: FastMemoryConfig::new(),
            native: false,
            linked_blocks: true,
        }
    }

    /// Returns a configuration with the Play fast path switched off so every
    /// step falls back cleanly to Exact (`FAST-PATHS.md` rule 4).
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            fast_memory: FastMemoryConfig::disabled(),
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

    /// Enables or disables idle-loop collapse.
    #[must_use]
    pub const fn with_idle_collapse(mut self, allow: bool) -> Self {
        self.allow_idle_collapse = allow;
        self
    }

    /// Configures the direct-RAM and Store Queue fast-memory path (`PERF-04`).
    #[must_use]
    pub const fn with_fast_memory(mut self, fast_memory: FastMemoryConfig) -> Self {
        self.fast_memory = fast_memory;
        self
    }

    /// Switches execution as host code on or off.
    #[must_use]
    pub const fn with_native(mut self, native: bool) -> Self {
        self.native = native;
        self
    }

    /// Switches runs of linked blocks on or off.
    #[must_use]
    pub const fn with_linked_blocks(mut self, linked: bool) -> Self {
        self.linked_blocks = linked;
        self
    }
}

impl Default for Sh4PlayConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Transient telemetry counters for [`Sh4PlayEngine`] (never serialised).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sh4PlayStats {
    pub blocks_compiled: u64,
    pub blocks_executed: u64,
    /// Instructions that ran in blocks, in the interpreter or as host code.
    /// This count, [`Self::exact_instructions`] and [`Self::idle_instructions`]
    /// have no instruction in common. Their sum is all that retired.
    pub block_instructions: u64,
    /// Steps of the reference interpreter in place of a block.
    pub exact_fallbacks: u64,
    /// Instructions of those steps.
    pub exact_instructions: u64,
    pub idle_collapses: u64,
    pub idle_cycles_skipped: u64,
    /// Instructions of the idle loop turns that were skipped. None of them ran.
    pub idle_instructions: u64,
    pub write_invalidations: u64,
    pub cache_flush_invalidations: u64,
    pub asid_invalidations: u64,
    pub global_invalidations: u64,
}

#[cfg(test)]
mod tests {
    use super::{effective_asid, mode_bits, pack_mode};
    use crate::mmu::Mmu;
    use crate::peripherals::ccn::{MMUCR, MMUCR_AT, MMUCR_SQMD, MMUCR_SV, PTEH};
    use crate::regs::{Registers, fpscr, sr};

    #[test]
    fn pack_mode_and_asid_encode_all_architectural_bits() {
        let mut regs = Registers::power_on();
        let mut mmu = Mmu::new();

        regs.set_sr(sr::MD | sr::RB | sr::BL | sr::FD);
        regs.set_fpscr(fpscr::PR | fpscr::SZ | fpscr::FR | fpscr::DN | 0x3);
        let _ = mmu.write(MMUCR, MMUCR_AT | MMUCR_SV | MMUCR_SQMD);
        let _ = mmu.write(PTEH, 0x0000_005A);

        let mode = pack_mode(&regs, &mmu);
        assert_ne!(mode & mode_bits::SR_MD, 0);
        assert_ne!(mode & mode_bits::SR_RB, 0);
        assert_ne!(mode & mode_bits::SR_BL, 0);
        assert_ne!(mode & mode_bits::SR_FD, 0);
        assert_ne!(mode & mode_bits::FPSCR_PR, 0);
        assert_ne!(mode & mode_bits::FPSCR_SZ, 0);
        assert_ne!(mode & mode_bits::FPSCR_FR, 0);
        assert_ne!(mode & mode_bits::FPSCR_DN, 0);
        assert_eq!(
            (mode & mode_bits::FPSCR_RM_MASK) >> mode_bits::FPSCR_RM_SHIFT,
            0x3
        );
        assert_ne!(mode & mode_bits::MMUCR_AT, 0);
        assert_ne!(mode & mode_bits::MMUCR_SV, 0);
        assert_ne!(mode & mode_bits::MMUCR_SQMD, 0);

        // P0/P3 with MMUCR.AT=1 carry PTEH.ASID; P1/P2 carry 0.
        assert_eq!(effective_asid(0x0000_1000, &mmu), 0x5A);
        assert_eq!(effective_asid(0xC000_1000, &mmu), 0x5A);
        assert_eq!(effective_asid(0x8C00_1000, &mmu), 0);
        assert_eq!(effective_asid(0xAC00_1000, &mmu), 0);

        // MMU off => ASID is always 0.
        let _ = mmu.write(MMUCR, 0);
        assert_eq!(effective_asid(0x0000_1000, &mmu), 0);
        assert_eq!(pack_mode(&regs, &mmu) & mode_bits::MMUCR_AT, 0);
    }
}
