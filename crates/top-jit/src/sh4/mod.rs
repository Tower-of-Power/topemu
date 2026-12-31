// SPDX-License-Identifier: MPL-2.0
//! SH-4 recompiler front-end (`PERF-05`), native x86-64 (`PERF-06`), ARM64
//! W^X (`PERF-07`), and MMU-aware Windows CE translated block execution
//! (`PERF-08`) built on `top-jit` and `top-block` (ADR-0095).
//!
//! # Model Replaced and Guards (`docs/process/FAST-PATHS.md`)
//!
//! This module is a **Proved** fast path derived directly from the Exact SH-4
//! interpreter in `top_sh7750::Sh7750::step`:
//!
//! - **Architectural mode & ASID keying (ADR-0095 §3.1):** Every compiled block
//!   is keyed by `(pc, mode, asid, page_epoch)` with `SR.MD`, `SR.RB`, `SR.BL`,
//!   `SR.FD`, `FPSCR.PR`, `FPSCR.SZ`, `FPSCR.FR`, `FPSCR.DN`, `FPSCR.RM`,
//!   `MMUCR.AT`, `MMUCR.SV`, and `MMUCR.SQMD` packed into `mode` and
//!   `PTEH.ASID` into `asid` (`0` for `P1`/`P2` or MMU-off). Instructions that
//!   mutate `FPSCR` (`FSCHG`, `FRCHG`, `LDS Rm, FPSCR`) terminate the block
//!   immediately after retiring, and `SR`/`MMU` mode transitions (`LDC SR`,
//!   `LDC.L SR`, `LDS.L FPSCR`, `LDTLB`, `RTE`) fall back cleanly to Exact.
//! - **Pre-side-effect fallback guard (ADR-0095 §2.4):** Before committing any
//!   architectural or bus side effect, [`Sh4JitExecutor`] falls back cleanly to
//!   Exact whenever the engine is disabled (`Sh4JitConfig::disabled()`), the
//!   host CPU/OS has no W^X back-end, `Cpu::mid_step` or `Cpu::asleep` is set,
//!   UBC comparators are enabled, fetch targets non-executable/MMIO/P4/Area-7
//!   space or faults in the MMU, a delayed branch crosses a 1 KiB code page, or
//!   a deterministic test injects `FallbackReason::ForcedByTest`.
//! - **Strict W^X & transient-only caches (ADR-0095 §§3.4, 5.2):** Native blocks
//!   live in a transient W^X [`crate::ExecutableArena`] indexed by
//!   [`top_block::BlockCache`] and [`top_block::CodePageTracker`] (`page_shift = 10`).
//!   Nothing enters `top-state` or `schemas/*.lock`; `on_state_restore()` and
//!   `reset()` clear all caches and reset the arena.
//! - **Host FP control preservation (ADR-0095 §5.4):** Native IR never emits
//!   host floating-point instructions; IEEE-754 FPU arithmetic routes through
//!   `top_sh7750::fpu::execute_fpu` (`top-softfloat`), keeping host `MXCSR` /
//!   `FPCR` untouched.
//!
//! # Two ways to run
//!
//! [`native`] is the backend for the block engine of `top-sh7750`, which keeps
//! the only block cache (ADR-0095 §7). [`engine`] is an engine of its own with
//! its own cache. It goes once the Dreamcast runs on the first.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–5
//! - `docs/process/FAST-PATHS.md`
//! - `crates/top-sh7750/src/chip.rs` (`Sh7750::step`)
//! - `crates/top-sh7750/src/play/mod.rs` (`pack_mode`, `effective_asid`, `CodeMemoryPolicy`)

pub mod engine;
pub mod frontend;
pub mod guest_state;
pub mod native;

pub use engine::{
    CompiledSh4Block, DEFAULT_ARENA_BYTES, Sh4JitConfig, Sh4JitEngine, Sh4JitExecutor, Sh4JitStats,
};
pub use frontend::{
    HELPER_STATUS_BRANCH, HELPER_STATUS_BUDGET_BEFORE, HELPER_STATUS_CONTINUE,
    HELPER_STATUS_DEVICE_SYNC, HELPER_STATUS_EXCEPTION, HELPER_STATUS_NOT_TAKEN,
    HELPER_STATUS_STOP_AFTER, LoweredSh4Block, SH4_ENTRY_CLOCKS, Sh4LowerResult, lower_sh4_block,
    lower_sh4_words,
};
pub use guest_state::{
    GUEST_STATE_SIZE, OFF_CLOCKS, OFF_FPSCR, OFF_FPUL, OFF_FR, OFF_GBR, OFF_HELPER_EXIT_AUX,
    OFF_INITIAL_CYCLES, OFF_INITIAL_INSNS, OFF_MACH, OFF_MACL, OFF_PC, OFF_PR, OFF_R,
    OFF_REMAINING_INSNS, OFF_SR, OFF_XF, SHARED_BLOCK_ASID, Sh4JitGuestState, effective_block_asid,
    effective_sh4_asid, fr_offset, mode_is_double, mode_is_fpu_disabled, mode_is_privileged,
    mode_is_sz64, pack_sh4_mode, reg_offset, translated_pc_is_shared, xf_offset,
};
pub use native::{Sh4NativeBlocks, Sh4NativeConfig, Sh4NativeStats};
