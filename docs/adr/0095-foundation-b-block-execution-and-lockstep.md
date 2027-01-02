<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0095 — Foundation B: block execution, cache invalidation, lockstep and executable memory

- Status: Proposed
- Date: 2026-12-29
- Deciders: the owner, with acceptance delegated to the architecture guardian
- Inputs: epic [#2829](https://github.com/Tower-of-Power/topemu/issues/2829),
  [Dreamcast plan](../research/dc/plan.md) (G1, D16, tickets `K-02`..`K-05`, `PERF-01`..`PERF-08`),
  [Dreamcast Play measurements](../research/dc/performance.md),
  [Fast paths](../process/FAST-PATHS.md),
  [ADR-0002](0002-timebase-and-scheduling.md),
  [ADR-0003](0003-state-model.md),
  [ADR-0004](0004-cpu-core-form.md),
  [ADR-0059 §9](0059-nintendo-64-family.md#9-play-profile),
  [ADR-0060](0060-dreamcast-family.md),
  [ADR-0068](0068-rendering-numbers-threads-and-gpu.md),
  [ADR-0076](0076-execution-profiles-and-downgrade.md),
  [ADR-0087](0087-bus-access-exceptions.md)

## Context

High-clock 32-bit and 64-bit consoles cannot reach full speed on an ordinary
desktop through an instruction-at-a-time interpreter alone. On the Dreamcast
(`199.5 MHz` SH-4, shared with NAOMI and Atomiswave), the baseline exact
interpreter in `crates/top-sh7750` and `crates/top-machine-dc` runs 14.5× to
27.9× slower than real time even after five micro-optimisations removed
35.5–47.7% of retired host instructions
(`docs/research/dc/performance.md:88–108,167–186`). The SH-4 interpreter,
`Machine::part`, and the per-instruction bus/run loop still account for roughly
65% of host samples in Stage 1 (`docs/research/dc/performance.md:139–152`). The
same structural bottleneck applies to the AICA ARM7DI (`top-arm`), Nintendo 64
VR4300 (`top-vr4300`, ADR-0059 §9), and Zeebo ARM11 (`top-arm`,
`docs/research/zeebo/plan.md` KG1).

Without a shared processor-neutral foundation ("Foundation B", gap G1 of
`docs/research/dc/plan.md:165`), each family risks inventing an incompatible
fast engine and hitting four concrete failure modes:

1. **Event overshoot and corrupted fallback.** A naive block loop that executes
   a fixed number of instructions without respecting the next `Schedule::due`
   edge (`crates/top-machine-dc/src/schedule.rs:144–158`), pending IRQ, DMA
   grant, breakpoint, or cut (`crates/top-machine-dc/src/run.rs:110–125`) fires
   interrupts late or mutates guest memory/MMIO before noticing a guard
   failure, making clean fallback to Exact impossible.
2. **Stale translated blocks.** Keying a block cache by `pc` alone breaks as
   soon as a processor changes execution mode or address space: SH-4 `FPSCR.PR`
   and `FPSCR.SZ` alter the architectural meaning of the same 16-bit encoding
   at run time (`crates/top-sh7750/src/lib.rs:117–120`,
   `crates/top-sh7750/src/regs.rs:28–35`), Windows CE and KallistiOS remap
   virtual pages through `LDTLB` and `PTEH.ASID`
   (`crates/top-sh7750/src/mmu.rs:12–65`), and self-modifying code or DMA
   overwrites instruction RAM followed by `OCBWB`/`CCR.ICI`
   (`crates/top-sh7750/src/cache.rs:17–50`).
3. **Cache leakage into determinism or savestates.** Letting host pointer
   order, randomised hash seeds, or eviction timing influence guest execution,
   or serialising decoded/recompiled blocks into `top-state` layouts, violates
   ADR-0003 and breaks ADR-0076 §3 shared identity for Proved fast paths.
4. **Core-layer safety and W^X violations.** Root `Cargo.toml:39` sets
   `unsafe_code = "forbid"`, and `tools/arch_lint.py:800–830` enforces
   `#![no_std]` + `#![forbid(unsafe_code)]` across every crate in `CORE_LAYER`.
   Emitting native x86-64 or ARM64 machine code inside a chip crate or
   `top-core` violates that boundary and fails on Apple Silicon's mandatory
   write-xor-execute (`MAP_JIT` / `pthread_jit_write_protect_np`) rules.

Foundation B solves these in stages (Dreamcast plan D16): first a
processor-neutral block-time, invalidation, and lockstep contract (`K-02`,
`K-03`), then block-timed exact and cached pre-decoded interpreters inside
`CORE_LAYER` (`PERF-01`..`PERF-04`, `AICA-18`), and finally isolated host-only
x86-64 and ARM64 recompiler back-ends (`K-04`, `K-05`, `PERF-05`..`PERF-08`).

## Decision

### 1. Crate placement and ownership

1. **New library crate `crates/top-block`.** Register `top-block` with
   `[package.metadata.top-arch]` `layer = "library"`, `#![no_std]` (with
   `alloc`), `#![forbid(unsafe_code)]`, zero external dependencies, and only
   `top-time` as a workspace dependency. `top-block` does **not** depend on
   `top-state`, `top-bus`, `top-core`, or any chip, family, or host crate.
2. **Who depends on `top-block`.** Chip crates (`top-sh7750`, `top-arm`,
   `top-vr4300`, `top-sh7604`, ...), family crates (`top-dc`,
   `top-arcade-naomi`, `top-arcade-atomiswave`, ...), machine crates
   (`top-machine-dc`, `top-machine-arcade`, `top-machine-n64`, ...),
   `top-core`, and `top-vectors` may depend on `top-block` under the standard
   `library` layer rules in `tools/arch_lint.py:675–725`. `top-core` stays
   minimal and gains no block-execution bloat.
3. **Out of scope for `top-block`.** Guest ISA decoders, intermediate
   representations (IR), host code emitters, executable memory allocators, and
   OS FFI live outside `top-block` (see §5).

### 2. Block time, horizon and budget contract

1. **Explicit horizon (`BlockBudget`).** Every block step takes:
   - `start: Time` (tagged with the machine's `DomainId`),
   - `cycle_ticks: NonZeroU64` (domain ticks per guest processor cycle),
   - `max_cycles: u64` (maximum guest cycles allowed before the earliest
     stopping boundary),
   - `max_instructions: u32` (maximum retired instructions in one block call),
   - `allow_idle_collapse: bool` (opt-in flag for proved idle-loop skipping).

   The caller computes `max_cycles` from the minimum of:
   - the next scheduled device, raster, audio, timer, or DMA event
     (for example `Schedule::due` in `crates/top-machine-dc/src/schedule.rs:144`),
   - the earliest pending or armed interrupt edge,
   - the host run target / cut (`Composition::normalize_target`),
   - any armed debugger breakpoint, watchpoint, or single-step boundary,
   - a per-family upper cycle ceiling.
2. **No observable event skipping.** A block MUST NOT retire an instruction
   whose start tick is at or after the budget deadline, and MUST NOT exceed
   `max_cycles`. Whenever an instruction accesses an observable MMIO device,
   inter-processor shared register, or DMA-visible port whose state depends on
   the exact tick, the block either exits with `BlockExit::DeviceSync` or
   synchronises the target device to the exact access tick before mutating it.
3. **Terminal exits (`BlockExit`).** Every block invocation returns a
   `BlockStepOutcome` carrying the starting `BlockKey`, `next_pc`,
   `cycles_consumed`, `instructions_retired`, exact `end_time`, a
   `committed_side_effects` flag, and one terminal `BlockExit`:
   - `BudgetExhausted` — cycle or instruction budget reached cleanly,
   - `Branch { target }` — control transfer ended the block at `target`,
   - `Exception { vector }` — synchronous exception or accepted IRQ taken,
   - `DeviceSync { address }` — stopped before or at an observable device
     boundary requiring machine-level service,
   - `IdleWait { cycles_skipped }` — proved idle loop collapsed up to the
     horizon without overshooting,
   - `FallbackToExact(FallbackReason)` — guard failed; Exact must step.
4. **Pre-side-effect fallback invariant (ADR-0076 §2, `FAST-PATHS.md` rule 3).**
   When a guard fails — including unmapped or MMIO instruction fetch,
   self-modifying write into the active block, architectural mode transition,
   delay slot crossing a page boundary, active breakpoint/watchpoint, pending
   bus or MMU fault (ADR-0087), unsupported instruction, or deterministic test
   injection (`FallbackReason::ForcedByTest`) — the block MUST exit with
   `BlockExit::FallbackToExact(reason)` **before committing the first unsafe
   architectural or bus side effect**, reporting `cycles_consumed == 0`,
   `instructions_retired == 0`, and `committed_side_effects == false`. The
   scheduler (`BlockScheduler` / `step_scheduled`) enforces this invariant and
   delegates immediately to `step_exact_fallback`, so Exact executes the
   guarded instruction natively. A block engine that commits a side effect and
   then requests fallback is a contract error (`ScheduleError::FallbackAfterSideEffect`).
5. **Proved idle-loop collapse.** A processor may detect a proved side-effect-free
   wait loop (such as spinning on an unchanged memory location or `SLEEP` wait
   with constant cycle period `L`) via `BlockScheduler::detect_idle_loop`. The
   scheduler collapses at most `floor(remaining_cycles / L) * L` cycles,
   preserving exact loop phase and never crossing the earliest wake event. Any
   write, IRQ, or guard change terminates idle collapse cleanly.
6. **Cuts and continuations (ADR-0060 §4, ADR-0059 §4).** When a host cut
   falls inside a multi-part instruction, a delay slot, or a read-modify-write
   sequence (such as SH-4 `TAS.B`), the block stops at the last whole
   instruction boundary strictly before the straddling instruction and hands
   control to Exact's resumable continuation so savestate cuts remain
   bit-identical to Exact.

### 3. Block cache, keying and surgical invalidation

1. **Architectural cache key (`BlockKey`).** Every cached block is keyed by a
   canonical, processor-neutral tuple:

   ```text
   BlockKey {
       pc: u64,          // guest instruction address (virtual when MMU active, else physical)
       mode: u32,        // processor-packed execution/FPU/privilege/ISA mode bits
       asid: u16,        // address-space ID (0 when physical, MMU off, or shared page)
       page_epoch: u32,  // monotonic invalidation epoch at build time
   }
   ```

   Processors pack every mode bit that changes instruction decoding, legality,
   register banking, or FPU width into `mode`:
   - **SH-4 (`top-sh7750`):** `SR.MD`, `SR.FD`, `FPSCR.PR`, `FPSCR.SZ`,
     `FPSCR.FR`, `FPSCR.DN`, `FPSCR.RM`, and `MMUCR.AT`
     (`crates/top-sh7750/src/regs.rs:23–36`, `crates/top-sh7750/src/mmu.rs:22`).
   - **ARM (`top-arm`):** Thumb/ARM state, privilege mode, endianness, MMU
     enable.
   - **VR4300 (`top-vr4300`):** 64-bit/32-bit addressing mode, `CP0.Status`
     `FR`/`CU1`/`KSU` bits.

   Changing `mode` selects a different `BlockKey` immediately without flushing
   blocks compiled for other modes.
2. **Surgical invalidation (`CodePageTracker` and `InvalidationEpoch`).**
   Code memory is tracked at a configurable power-of-two page granularity
   (`page_shift`, e.g., 10 for 1 KiB SH-4 minimum pages or 12 for 4 KiB pages)
   using a single strictly monotonic `InvalidationEpoch` sequence (`1..=u32::MAX`):
   - **Code-page writes & DMA:** Writing to `[addr, addr + len)` bumps the
     epoch of every touched page in O(pages touched) and surgically evicts all
     cached blocks whose `PageSpan` intersects those pages (including blocks
     that span a page boundary).
     An engine that keeps the exact bytes its blocks were decoded from may leave
     a page alone when a write touches none of them: a program whose variables
     share a page with its code would otherwise lose the page at every store.
   - **Explicit cache maintenance:** Instructions such as `ICBI`, `OCBWB`,
     `CCR.ICI` (`crates/top-sh7750/src/cache.rs:19–25`), ARM instruction-cache
     invalidation, or MIPS `CACHE` invalidate either the addressed page span or
     the global epoch.
   - **TLB refills, associative writes, and flushes:** Modifying a single-ASID
     mapping (`LDTLB`, associative UTLB/ITLB writes in
     `crates/top-sh7750/src/mmu.rs:48–52`) bumps that ASID's epoch and removes
     cached blocks tagged with that `asid`. Global flushes (`MMUCR.TI` in
     `crates/top-sh7750/src/mmu.rs:58`, full TLB clear, reset) bump the global
     epoch and clear the cache in O(1) logical invalidation.
   - **Effective epoch & wraparound safety:** For any block spanning `PageSpan`
     under `asid`, its effective epoch is the maximum of the global epoch, the
     ASID epoch, and every page epoch in its span. Because the allocator is
     strictly monotonic across all three tiers, stale keys cannot alias live
     blocks. If the `u32` counter reaches `u32::MAX`, `CodePageTracker`
     triggers a deterministic full flush and resets the epoch to `1`.
3. **Bounded deterministic eviction (`BlockCache<V>`).**
   - Every cache has an explicit maximum entry capacity (0 disables caching).
   - Eviction follows a deterministic `EvictionPolicy` (`Fifo` or `Lru`) driven
     solely by the order of insertions and uses, kept as a linked list of
     slots, and an ordered map (`BTreeMap`) from key to slot. A direct table of
     recent slots may answer first when its slot still holds the exact key.
     Host pointer addresses, randomised hash seeds, and wall-clock timestamps
     MUST NEVER affect lookup order or eviction choice.
   - Secondary indices (by page and by ASID) are pruned synchronously on
     eviction and invalidation so long-running sessions never leak metadata.
4. **Hard savestate and identity exclusion invariant.**
   - Block caches, `CodePageTracker`, `InvalidationEpoch`, decoded block tables,
     and native host code buffers **MUST NEVER** enter `top-state` layouts,
     `schemas/*.lock`, savestate files, rewind checkpoints, or machine identity
     hashes.
   - On state load, rewind restore, or reset, every cache and epoch tracker is
     cleared and lazily repopulated from guest memory.
   - Per ADR-0076 §3, a Proved block engine that shares the `exact` identity
     tag MUST produce bit-identical state bytes, cuts, and audio/video output
     with the cache cold, warm, evicted at any capacity, or disabled.

### 4. Exact-vs-Play lockstep acceptance contract

1. **Dual-execution harness (`LockstepHarness` and `LockstepSubject`).**
   Every Play block engine — block-timed Exact interpreter, cached interpreter,
   or native recompiler — MUST be validated by driving an Exact reference
   instance and a Play candidate instance side-by-side over identical scripted
   inputs and `BlockBudget` horizons.
2. **Comparison at every check boundary.** At each boundary, `LockstepHarness`
   verifies bit-for-bit equality of:
   - `ArchStateSnapshot`: `pc`, `cycles`, `time` (`DomainId` + `edge`), `mode`,
     `asid`, architectural `flags`, and every named architectural register
     (general, banked, control, status, and FPU registers),
   - ordered `BusEvent` log: cycle, kind (`Read`, `Write`, `DmaWrite`,
     `DeviceIo`, `CacheInvalidate`, `TlbFlush`), address, width, and value,
   - ordered `ExceptionEvent` log: cycle, vector/cause code, and optional
     faulting address.
3. **First-divergence diagnostic (`DivergenceReport`).** On the first mismatch,
   the harness halts immediately and returns a structured `DivergenceReport`
   identifying the exact `step_index`, Exact and Play `pc`, `cycle`, `time`,
   and the exact `DivergenceKind` (including `StateDiff` with field name,
   expected value, and actual value, or the first differing bus/exception
   event index).
4. **Mandatory forced-guard-failure verification.** Every Play candidate MUST
   implement `LockstepSubject::set_forced_fallback` so tests can deterministically
   force `FallbackReason::ForcedByTest` at chosen steps and prove both that
   fallback actually occurred and that post-fallback state remains bit-identical
   to Exact (ADR-0076 §7.4, `FAST-PATHS.md` rules 3–4).
5. **Qualification gate (ADR-0076 §§2–3).**
   - Passing lockstep over multi-block branches, idle loops, self-modifying
     code, MMU/ASID transitions, uneven savestate cuts, and forced fallbacks
     qualifies a block engine as **Proved** (eligible to share `exact`
     identity).
   - Any engine with a known timing or event-ordering difference (for example
     ADR-0059 §9 C's 7-instruction interrupt delay) CANNOT share `exact`
     identity and follows ADR-0076's `Accepted` or `Approximate` (`Fast`)
     classification rules.

### 5. Host executable memory and W^X contract (for `K-04` and `K-05`)

Future native recompiler back-ends (`K-04` x86-64 and `K-05` ARM64) follow
these rules so `CORE_LAYER` stays 100% safe and `no_std`:

1. **Strict isolation outside `CORE_LAYER`.**
   - Native code emitters and executable-memory providers NEVER live in
     `top-block`, `top-core`, chip crates, family crates, or machine crates.
   - They live in dedicated host-only crates above the core boundary (for
     example `top-jit-mem`, `top-jit-x86_64`, `top-jit-aarch64`) that are
     explicitly added to `UNSAFE_ALLOWLIST` in `tools/arch_lint.py:227`,
     declare `#![deny(unsafe_code)]` at crate root, and confine `unsafe` to
     audited OS virtual-memory, icache-flush, and block-entry trampoline
     wrappers.
   - Machines and chips receive an optional host-injected executor handle
     (paralleling `top_bus::work::Workers` in ADR-0068 §3.1) and fall back to
     the safe cached/exact interpreter whenever no host recompiler is supplied
     or on unsupported host architectures.
2. **Write-XOR-Execute (W^X) invariant.** No host page may ever be mapped
   simultaneously writable and executable (`RWX` is forbidden on every OS).
   - **macOS ARM64 (Apple Silicon):** Allocate arenas with
     `mmap(NULL, len, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANON | MAP_JIT, -1, 0)`
     (hardened runtime builds carry `com.apple.security.cs.allow-jit`). Every
     write window MUST enter via an RAII guard that calls
     `pthread_jit_write_protect_np(0)` on entry and unconditionally restores
     `pthread_jit_write_protect_np(1)` on drop (including panic unwind).
   - **Linux / BSD (x86-64 and ARM64):** Allocate pages `PROT_READ | PROT_WRITE`
     via `mmap(MAP_PRIVATE | MAP_ANONYMOUS)` and transition sealed code pages
     to `PROT_READ | PROT_EXEC` via `mprotect` before first execution (or use
     explicit dual-mapped RW/RX aliases where the write alias is never
     executed and the execute alias is never writable).
   - **Windows (x86-64 and ARM64):** Allocate with `VirtualAlloc(..., PAGE_READWRITE)`
     and transition to `PAGE_EXECUTE_READ` via `VirtualProtect`.
3. **Instruction-cache coherence.** After emitting bytes and before executing
   or transitioning protection, flush the host instruction cache over the exact
   emitted slice `[ptr, ptr + len)`:
   - macOS ARM64: `sys_icache_invalidate(ptr, len)` after restoring write
     protection or per Apple's JIT contract before branch to code.
   - Linux / BSD ARM64: explicit `DC CVAU` + `DSB ISH` + `IC IVAU` + `DSB ISH`
     + `ISB` (or compiler `__builtin___clear_cache`).
   - Windows (x86-64 and ARM64): `FlushInstructionCache(GetCurrentProcess(), ptr, len)`.
   - x86-64 Unix: serialising boundary via `mprotect` transition; the common
     `flush_icache(ptr, len)` API is always called uniformly on all targets.
4. **Deterministic register-allocation and ABI boundary.**
   - Every compiled block uses a single C-ABI entry signature
     `extern "C" fn(*mut BlockContext) -> u32` (or equivalent fixed-register
     calling convention) where `BlockContext` is `#[repr(C)]` and holds
     pointers to guest register state, remaining cycle budget, exit metadata,
     and slow-path C-ABI helper trampolines (bus read/write, device sync,
     exception, fallback).
   - One pinned callee-saved register holds the `BlockContext` pointer for the
     block's lifetime; another holds the remaining cycle counter (`r12`/`rbx`
     on x86-64, `x19`/`x20` on ARM64). All host callee-saved registers are
     saved and restored cleanly on block entry/exit.
   - Compiled code MUST NOT alter host floating-point rounding or denormal
     modes (`MXCSR`/`FPCR`) across calls back to Rust (ADR-0068 §1.3). Guest
     FPU operations with non-default rounding or NaN payloads call through
     `top-softfloat` or canonicalised helpers (`top-hostfloat` rules).
   - Emitted code never reads host clocks, never depends on host pointer
     bit-patterns for guest-visible values, and obeys the exact same
     `BlockKey`, `BlockBudget`, `BlockExit`, `CodePageTracker`, and
     `LockstepHarness` contracts as the safe interpreters.

### 6. Rollout order

1. `K-02` + `K-03` (this record and `crates/top-block`): contracts, cache
   invalidation, scheduler enforcement, and lockstep harness.
2. `PERF-01`..`PERF-02` and `AICA-18`: block-timed exact interpreters for SH-4
   and AICA ARM with idle-loop collapse, lockstep-verified against Exact on
   Dreamcast, Atomiswave, and NAOMI.
3. `PERF-03`..`PERF-04`: cached pre-decoded block interpreter using
   `BlockCache` and `CodePageTracker` (100% safe, `#![no_std]`).
4. `K-04` and `K-05`: isolated host x86-64 and ARM64 recompiler back-ends and
   W^X executable memory crates.
5. `PERF-05`..`PERF-08`: SH-4 recompiler front-end, x86-64/ARM64 lockstep
   acceptance, and MMU-aware Windows CE blocks, followed by adoption in N64
   and other high-clock families.

### 7. One cache with optional host code (amended 2026-12-31)

This section says how a recompiler back-end joins the block engine of a chip.
The SH-4 is the first user (`crates/top-sh7750/src/play/native.rs`, issue
[#5196](https://github.com/Tower-of-Power/topemu/issues/5196)).

1. **The engine of the chip keeps the only cache and the only tracker.** A
   cached block may carry one opaque native handle. Host code has no
   validity rules of its own: when a block leaves the cache, for whatever
   reason, the engine frees its handle, exactly once. The back-end owns host
   code and nothing else.
2. **The interpreter stays the authority inside a block.** Host code runs the
   instructions it knows. For every other one it asks the engine for one step,
   which goes through the same functions as the cached interpreter: the same
   budget check, bus timing, faults, device synchronisation and invalidation.
   The engine computes PC, clocks and counts from its own decoded block.
3. **A back-end may stop after any instruction.** The interpreter finishes the
   block. That makes a refused block, a full code buffer and a failure in the
   middle of a block differ from native execution in speed only.
4. **Failure is a state.** A back-end that reports a failure is removed, all
   its handles are freed, and the engine reports `Failed`, with the reason that
   the back-end gave, until the host gives it another one.
5. **Borrows.** During a run the back-end is moved out of the engine and the
   running block is a copy. One context has the only mutable access to the chip,
   the bus and the engine, and lends it for one call at a time. A handle removed
   during a run is freed after the back-end returned.
6. **Room for direct RAM.** Host code that reads and writes RAM without a step
   gets the RAM table and the code-page bitmap from that same context, in a
   later change. What is lent ends at the next step, because a step can write
   RAM and drop blocks. The back-end contract does not change for it.
7. **Off by default.** `Sh4PlayConfig::native` is a switch of its own, under the
   one of the block engine. It stays off for a host platform until the lockstep
   tests of the back-end ran there and the retail windows of
   [the Dreamcast measurements](../research/dc/performance.md) gave the same
   digests.
8. **The host makes the back-end.** For the Dreamcast, `DcStart::native` in
   `top-runtime` asks for it. The runtime makes it on the thread of the core and
   hands it to the session, which gives it to the block engine. Only Balanced
   has blocks, so Accurate ignores it. A host without a back-end for its
   processor, or without executable memory, runs the interpreter. The session
   keeps the reason of that, and of a back-end that is lost later, for the
   debugger (`dc_native`). No page of the debugger shows it yet: `run.status`
   gives it over MCP, and `dc-windows` prints what the engine and the host say.
   Nothing of this is in a state.
9. **Owed.** The Dreamcast has no input recordings and no running rewind yet, so
   that part of ADR-0076 §7.4 is not tested. The change that adds them tests
   recordings made with host code and replayed without it, and the reverse.

The SH-4 back-end is `crates/top-jit/src/sh4/native.rs`. It cuts a block into
segments of register instructions, with the closing branch where it can, and
steps everything between them. A segment works on the registers of the chip in
place, calls nothing and has no exit before its end, so its cost is known before
it starts: it runs only if its worst case fits the budget.

`unsafe` stays where §5 puts it: the contract and the engine are safe code.

The contract uses two trait objects in a chip crate, which ADR-0004 §8 allows
only with a reason. The back-end is one, called once per block. The engine
behind the context is the other: host code is not generic over the bus of a
machine, so each instruction it hands back costs an indirect call. The
interpreter without a back-end pays neither.

### 8. Regions inside the stretches of the SH-2 (amended 2027-01-02)

The SH-2 of Play has no block engine. Its stretches
(`crates/top-sh7604/src/play_stretch.rs`) already settle interrupts, timers and
DMA before and after a run, so host code joins them there (issue
[#5350](https://github.com/Tower-of-Power/topemu/issues/5350)).

1. **The stretch gives an engine the rest of its clocks**, where it starts and
   where the code has jumped. `StretchEngine` has the registers, and reaches the
   cache and the lent memory through `StretchMemory` only. The interpreter runs
   what the engine leaves. §7.2 and §7.3 hold with the stretch as the engine of
   the chip.
2. **The back-end keeps the regions.** Unlike §7.1 there is no tracker: a region
   compares each cache line that it enters with the instructions that it was made
   from. A write by another CPU or by DMA reaches the code only through the cache,
   as on the chip.
3. **The result does not depend on the engine**, so nothing of it is saved, no
   identity changes, and no recording has to name it.
4. **The host makes the engines.** `top_runtime::launch::sh2::engines` gives one
   to each SH-2 of a 32X in Fastest. Accurate has no stretch. `top-run --32xcd
   --interpreter` runs without them.

`StretchEngine` is one more trait object in a chip crate, called once per stretch
and jump.

## Consequences

- **Savestate identity:** none. `top-block` does not depend on `top-state`,
  adds no lock rows to `schemas/*.lock`, and changes no behaviour epoch.
- **Determinism:** preserved. All block scheduling, epoch tracking, and cache
  eviction in `top-block` use pure integer arithmetic and deterministic
  `BTreeMap` ordering with zero wall-clock time, randomness, threads, or
  `unsafe`.
- **Layer hygiene:** `CORE_LAYER` keeps `#![no_std]` and
  `#![forbid(unsafe_code)]`; host `unsafe` for JIT code buffers is quarantined
  to explicit opt-in host crates outside the core.
- **Cross-family reuse:** Dreamcast, Atomiswave, NAOMI, N64, and future
  3D/high-clock families share one scheduler contract, invalidator, and
  lockstep harness.
- **Speed:** `top-block` alone defines the contract and harness; runtime speed
  gains are **UNVERIFIED** until `PERF-01..08` land and are measured against
  `docs/research/dc/performance.md`.

## Alternatives considered

- **Placing block execution contracts inside `top-core`.** Rejected: chip
  crates (`top-sh7750`, `top-arm`, `top-vr4300`) sit below `top-core` and may
  not depend on it (`tools/arch_lint.py:675–725`). A `library` crate below
  chips lets every CPU and machine crate reuse it cleanly without bloating
  `top-core`.
- **Allowing `unsafe` and executable memory allocation inside chip crates.**
  Rejected: breaks `#![no_std]` and `#![forbid(unsafe_code)]` across
  `CORE_LAYER`, entangles OS-specific W^X syscalls with ISA models, and
  prevents compiling chip crates on sandboxed or WebAssembly targets.
- **Keying the block cache by `pc` alone, or flushing the entire cache on any
  RAM write.** Rejected: `pc`-only keying miscompiles SH-4 FPU `PR`/`SZ`
  switches and MMU ASID changes; global flush on every stack or DMA write
  destroys cache hit rate.
- **Permitting `RWX` pages for JIT arenas.** Rejected: forbidden by macOS
  Apple Silicon hardened runtime and unnecessary given `MAP_JIT` per-thread
  write protection and `mprotect`/`VirtualProtect` transitions.
- **Validating Play engines only by end-of-frame pixel digests.** Rejected:
  frame digests detect divergence hundreds of thousands of instructions after
  the root cause. Block-boundary architectural and bus-event lockstep pinpoints
  the exact PC, cycle, and register on the first diverging step.
- **A native engine beside the block engine, with a cache of its own**
  (`Sh4JitEngine` in `crates/top-jit`, written for `PERF-05`). Rejected on
  2026-12-31, before any machine used it. Two caches need two sets of
  invalidation rules, and the second set was incomplete: nothing told that
  engine about DMA or about stores of the interpreter, and its invalidation did
  not fold the RAM mirrors of the board. Its bus helpers did not pass on the
  part of an instruction that an access belongs to, so a device access was timed
  as the first part. Each load and store was a full interpreter step without
  direct RAM, and idle loops were not skipped. It was removed once the Dreamcast
  ran on §7, with the part of its code generator that translated whole blocks
  with their budget, loads and stores. The translation of single instructions is
  kept, and its lockstep suites now run on §7.

## Acceptance tests

- `crates/top-block` unit and integration tests verify:
  - `BlockBudget` horizon calculation, domain mismatch rejection, cycle
    clamping, and `BlockDriver` enforcement of budget ceilings and the
    pre-side-effect fallback invariant.
  - `CodePageTracker` and `BlockCache` surgical invalidation on single-page
    writes, multi-page spanning blocks, DMA ranges, ASID invalidation, global
    flushes, epoch wraparound, zero secondary-index leakage, and deterministic
    `Fifo` and `Lru` eviction.
  - `LockstepHarness` passing on a synthetic multi-block CPU fixture covering
    branches, idle-loop collapse, self-modifying code, ASID switching, mode
    switching, device MMIO sync, exceptions, and forced guard-failure fallback.
  - `LockstepHarness` catching injected Play mutants and reporting the exact
    step index, PC, cycle, and first differing register, flag, bus event, or
    exception.
- `crates/top-sh7750` tests §7 with a back-end that has no host code: every way
  a block leaves the cache frees its handle once; a refusal, a full buffer, a
  failure after any number of blocks and a block given back in the middle all
  equal the interpreter; the whole lockstep suite runs a second time on that
  back-end.
- `crates/top-jit` compares the SH-4 back-end of §7 with the cached interpreter
  after each step: every register instruction, every branch and slot, mixed
  programs under small budgets, translated code, code that patches itself, a
  flush during a run, a full buffer and a failure. A pull request runs this on
  x86-64 Linux. `.github/workflows/arm64-jit.yml` runs it on ARM64 Linux, macOS
  and Windows, by hand.
- `python3 tools/arch_lint.py` passes with `top-block` registered as
  `layer = "library"`, `#![no_std]`, and `#![forbid(unsafe_code)]`.
- Future `K-04`/`K-05` PRs must additionally test W^X transitions (verifying a
  write to an RX page faults and an executed page runs after `flush_icache`),
  `MXCSR`/`FPCR` preservation, and lockstep parity against Exact on both x86-64
  and ARM64 hosts.

## Unverified and open questions

- **UNVERIFIED** — Dreamcast, Atomiswave, NAOMI, and N64 runtime speedups,
  optimal per-family `page_shift` and `BlockCache` capacities, and x86-64/ARM64
  recompiler code density have not been measured as part of this decision.
- Hardware timing and cache unknowns remain tracked in their existing ledger
  entries: [U-5204](../unknowns/U-5204-dc-sh4-observable-timing.md),
  [U-5210](../unknowns/U-5210-dc-sh4-tlb-replacement-details.md), and
  [U-5250](../unknowns/U-5250-dc-aica-arm-clock.md).
