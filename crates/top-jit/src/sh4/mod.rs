// SPDX-License-Identifier: MPL-2.0
//! SH-4 recompiler (`PERF-05` to `PERF-08`) for x86-64 and ARM64: the code
//! generator and the backend that gives it to the block engine of `top-sh7750`
//! (ADR-0095 §7).
//!
//! [`native`] is the backend and says what it replaces and how it is guarded
//! (`docs/process/FAST-PATHS.md`). The private module `frontend` turns SH-4
//! instructions into the IR of this crate. The block cache, its keys,
//! invalidation, the budget and everything that touches memory or the FPU stay
//! in `top_sh7750::play`, so nothing here enters `top-state` or
//! `schemas/*.lock`.
//!
//! The code never holds a host floating-point instruction, so the host `MXCSR`
//! and `FPCR` stay as they are (ADR-0095 §5.4).
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–5, 7
//! - `docs/process/FAST-PATHS.md`
//! - `crates/top-sh7750/src/play/native.rs` (the contract of a backend)

mod frontend;
pub mod native;

pub use native::{Sh4NativeBlocks, Sh4NativeConfig, Sh4NativeStats};
