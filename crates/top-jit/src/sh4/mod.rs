// SPDX-License-Identifier: MPL-2.0
//! SH-4 recompiler (`PERF-05` to `PERF-08`) for x86-64 and ARM64: the code
//! generator and the backend that gives it to the block engine of `top-sh7750`
//! (ADR-0095 §7).
//!
//! [`native`] is the backend and says what it replaces and how it is guarded
//! (`docs/process/FAST-PATHS.md`). [`frontend`] turns SH-4 instructions into the
//! IR of this crate. The block cache, its keys, invalidation, the budget and
//! everything that touches memory or the FPU stay in `top_sh7750::play`, so
//! nothing here enters `top-state` or `schemas/*.lock`.
//!
//! The code never holds a host floating-point instruction, so the host `MXCSR`
//! and `FPCR` stay as they are (ADR-0095 §5.4).
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–5, 7
//! - `docs/process/FAST-PATHS.md`
//! - `crates/top-sh7750/src/play/native.rs` (the contract of a backend)

pub mod frontend;
pub mod guest_state;
pub mod native;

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
