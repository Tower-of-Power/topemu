// SPDX-License-Identifier: MPL-2.0
//! Host-only x86-64 (`K-04`) and ARM64 (`K-05`) W^X recompiler back-ends for
//! Foundation B (ADR-0095 §5).
//!
//! # Overview
//!
//! This crate lives outside `CORE_LAYER` so every crate in the core remains
//! `#![no_std]` and `#![forbid(unsafe_code)]`. It implements the processor-
//! neutral block intermediate representation (IR), deterministic register
//! allocator, Write-XOR-Execute (W^X) executable memory arena, and both native
//! code emitters (x86-64 and ARM64).
//!
//! | Module | Role |
//! |---|---|
//! | [`context`] | `#[repr(C)]` [`BlockContext`], [`HelperTable`], [`ExitKind`], and [`BlockEntryFn`] C-ABI boundary |
//! | [`ir`] | Processor-neutral SSA/virtual-register block IR ([`IrBlock`], [`IrBuilder`], [`IrOp`]) |
//! | [`ir_interp`] | 100% safe reference interpreter for [`IrBlock`] used as the bit-exact oracle for native code |
//! | [`regalloc`] | Deterministic linear-scan register allocator ([`RegAllocPlan`]) using ordered collections only |
//! | [`mem`] | Strict W^X [`ExecutableArena`], [`CompiledBlockHandle`], and cross-platform [`flush_icache`] |
//! | [`x86_64`] | Always-compiled x86-64 instruction encoder and IR lowerer (`SysV` AMD64 & Win64 ABIs) (`K-04`) |
//! | [`aarch64`] | Always-compiled ARM64 (A64) instruction encoder and IR lowerer (AAPCS64 / Darwin) (`K-05`) |
//! | [`backend`] | Unified [`NativeCompiler`] tying IR validation, register allocation, emission, and W^X execution |
//! | [`sh2`] | SH-2 recompiler: [`Sh2Regions`] runs cached code of `top-sh7604` for a stretch of clocks behind [`Sh2Host`] |
//! | [`sh4`] | SH-4 recompiler front-end (`PERF-05`) and [`Sh4NativeBlocks`], the backend for the block engine of `top-sh7750` (`PERF-06` to `PERF-08`) |
//!
//! # Fast-Path Contract (`docs/process/FAST-PATHS.md`)
//!
//! 1. **Derived from the model:** Native blocks are compiled from processor-
//!    neutral IR derived from the exact processor model (for example `top-sh7750`,
//!    `top-arm`, `top-vr4300`) and checked against [`ir_interp`] and
//!    `top_block::LockstepHarness`.
//! 2. **Strict W^X invariant (ADR-0095 §5.2):** Host pages are never mapped
//!    `RWX` on Linux/BSD/Windows. Apple Silicon (`macos` + `aarch64`) uses
//!    `MAP_JIT` with a panic-safe RAII `pthread_jit_write_protect_np` guard
//!    and `sys_icache_invalidate`.
//! 3. **Determinism & ABI preservation (ADR-0095 §5.4):**
//!    - Zero `HashMap`, randomness, or wall-clock time anywhere in compilation
//!      or allocation; emitted machine code is byte-for-byte deterministic.
//!    - Host floating-point control state (`MXCSR` on x86-64, `FPCR` on ARM64)
//!      is never mutated by compiled blocks.
//!    - Host pointers never leak into guest-visible state, and nothing in this
//!      crate enters `top-state` or `schemas/*.lock`.
//!
//! # Unsafe Confinement
//!
//! `#![deny(unsafe_code)]` is active across the crate. `#[allow(unsafe_code)]`
//! is confined to these places, with a `// SAFETY:` justification on every
//! `unsafe` block:
//!
//! - [`mem`]: the OS virtual-memory and instruction-cache wrappers, and the only
//!   C-ABI block-entry trampoline.
//! - [`sh4::native`]: its call of that trampoline. It has no helpers.
//! - `sh2::native`: its call of that trampoline, and its three helpers.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–5
//! - `docs/adr/0068-rendering-numbers-threads-and-gpu.md` §1.3
//! - `docs/process/FAST-PATHS.md`

#![deny(unsafe_code)]

pub mod aarch64;
pub mod backend;
pub mod context;
pub mod ir;
pub mod ir_interp;
pub mod mem;
pub mod regalloc;
pub mod sh2;
pub mod sh4;
mod sh_int;
pub mod x86_64;

pub use aarch64::{A64Assembler, A64Cond, A64Reg, compile_aarch64};
pub use backend::{CompiledCode, EmitError, NativeCompiler};
pub use context::{
    BlockContext, BlockEntryFn, ExitKind, HELPER_COUNT, HelperFn, HelperId, HelperTable,
    decode_fallback_reason, encode_fallback_reason,
};
pub use ir::{Cond, IrBlock, IrBuilder, IrOp, IrValidateError, LabelId, VReg, Width};
pub use ir_interp::{InterpError, InterpOutcome, IrHelperHost, NoopHelperHost, interpret_block};
pub use mem::{
    ArenaState, CompiledBlockHandle, ExecError, ExecutableArena, MemError,
    decode_ctr_el0_line_sizes, flush_icache,
};
pub use regalloc::{
    HostLocation, HostRegClass, LiveInterval, RegAllocError, RegAllocPlan, TargetArch, X64Abi,
    allocate_registers,
};
pub use sh2::{Access, LineFetch, Sh2Config, Sh2Host, Sh2Regions, Sh2Run, Sh2Stats};
pub use sh4::{Sh4NativeBlocks, Sh4NativeConfig, Sh4NativeStats};
pub use x86_64::{X64Assembler, X64Cond, X64Reg, compile_x86_64};
