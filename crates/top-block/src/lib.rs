// SPDX-License-Identifier: MPL-2.0
//! Processor-neutral block execution contracts, cache invalidation, and
//! Exact-vs-Play lockstep verification (Foundation B, ADR-0095).
//!
//! # Overview
//!
//! This library provides the shared, `#![no_std]` foundation below processor
//! crates (`top-sh7750`, `top-arm`, `top-vr4300`, `top-sh7604`, ...) and
//! machine crates (`top-machine-dc`, `top-machine-arcade`, `top-machine-n64`,
//! ...):
//!
//! | Module | Role |
//! |---|---|
//! | [`key`] | Canonical [`BlockKey`] combining guest PC, execution/FPU mode bits, ASID, and code/TLB invalidation epoch |
//! | [`budget`] | [`BlockBudget`], [`BlockExit`], [`FallbackReason`], and [`BlockStepOutcome`] |
//! | [`invalidation`] | [`InvalidationEpoch`], [`PageSpan`], [`CodePageTracker`], and bounded deterministic [`BlockCache`] |
//! | [`scheduler`] | [`BlockScheduler`] trait, [`IdleLoopHint`], and [`BlockDriver`] enforcing budget and pre-side-effect fallback |
//! | [`lockstep`] | [`LockstepSubject`], [`ArchStateSnapshot`], [`DivergenceReport`], and [`LockstepHarness`] |
//!
//! # Invariants
//!
//! 1. **100% deterministic.** No wall-clock time, randomness, threads, host
//!    floating point, or `unsafe` code anywhere in this crate. All cache
//!    indexing and eviction use ordered maps and logical counters.
//! 2. **No savestate coupling.** This crate does not depend on `top-state`.
//!    Block caches and invalidation epochs are purely transient runtime
//!    structures that are cleared on reset or state load and never enter
//!    savestates or identity hashes (ADR-0095 §3.4).
//! 3. **Pre-side-effect fallback.** Any block exit requesting
//!    [`BlockExit::FallbackToExact`] must occur before committing any unsafe
//!    architectural or bus side effect (ADR-0076 §2, ADR-0095 §2.4).
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§1–6
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §§2–3, §7
//! - `docs/adr/0087-bus-access-exceptions.md` §§1–4
//! - `docs/process/FAST-PATHS.md`

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod budget;
pub mod invalidation;
pub mod key;
pub mod lockstep;
pub mod scheduler;

pub use budget::{BlockBudget, BlockExit, BlockStepOutcome, BudgetError, FallbackReason};
pub use invalidation::{
    BlockCache, BlockSlot, CacheStats, CodePageTracker, EvictionPolicy, InvalidationEpoch,
    InvalidationResult, PageSpan,
};
pub use key::BlockKey;
pub use lockstep::{
    ArchStateSnapshot, BusEvent, BusEventKind, DivergenceKind, DivergenceReport, ExceptionEvent,
    LockstepError, LockstepHarness, LockstepStep, LockstepSubject, LockstepSummary, StateDiff,
    StepTrace,
};
pub use scheduler::{BlockDriver, BlockScheduler, IdleLoopHint, ScheduleError, ScheduledStep};
