// SPDX-License-Identifier: MPL-2.0
//! Write-XOR-Execute (W^X) executable memory arena, instruction-cache
//! coherence, and audited C-ABI block-entry trampoline (ADR-0095 §§5.2–5.4).
//!
//! # W^X Policy
//!
//! - **Linux / BSD / macOS x86-64:** pages are allocated `PROT_READ | PROT_WRITE`
//!   via `mmap(MAP_PRIVATE | MAP_ANONYMOUS)` and transitioned to
//!   `PROT_READ | PROT_EXEC` via `mprotect` on [`ExecutableArena::seal`]. Pages
//!   are **never** mapped `RWX`.
//! - **macOS ARM64 (Apple Silicon):** pages are allocated with `MAP_JIT` and
//!   immediately write-protected (`pthread_jit_write_protect_np(1)`). Every
//!   write occurs exclusively inside a panic-safe RAII guard that lowers write
//!   protection (`pthread_jit_write_protect_np(0)`) for the byte copy and
//!   unconditionally restores it (`pthread_jit_write_protect_np(1)`) on drop,
//!   followed by `sys_icache_invalidate`.
//! - **Windows (x86-64 and ARM64):** pages are allocated with
//!   `VirtualAlloc(..., PAGE_READWRITE)` and transitioned to
//!   `PAGE_EXECUTE_READ` via `VirtualProtect`, followed by
//!   `FlushInstructionCache`.
//! - **Other platforms (e.g. `wasm32`, `ios`):** [`ExecutableArena::new`]
//!   cleanly returns [`MemError::UnsupportedPlatform`].

use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::context::{BlockContext, BlockEntryFn};
use crate::regalloc::TargetArch;

/// Alignment of every compiled block inside an [`ExecutableArena`].
pub const BLOCK_ALIGN: usize = 16;

static NEXT_ARENA_ID: AtomicU64 = AtomicU64::new(1);

/// Current W^X lifecycle state of an [`ExecutableArena`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArenaState {
    /// Arena accepts [`ExecutableArena::write_block`] and forbids execution.
    Writable,
    /// Arena is sealed read-execute (RX): accepts [`ExecutableArena::execute`]
    /// and rejects writes until explicitly reopened or reset.
    Executable,
}

/// Error returned by W^X virtual-memory operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemError {
    /// Requested capacity was zero or overflowed page alignment.
    InvalidCapacity,
    /// Attempted to write an empty machine-code slice.
    EmptyCode,
    /// Current OS or CPU architecture does not support host JIT mappings.
    UnsupportedPlatform,
    /// OS virtual-memory allocation (`mmap` / `VirtualAlloc`) failed.
    AllocationFailed,
    /// OS page-protection transition (`mprotect` / `VirtualProtect`) failed.
    ProtectFailed,
    /// Attempted to write code while the arena is sealed in [`ArenaState::Executable`].
    ArenaSealed,
    /// Remaining arena capacity is smaller than the aligned block size.
    OutOfMemory { needed: usize, remaining: usize },
}

impl fmt::Display for MemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidCapacity => write!(f, "invalid executable arena capacity"),
            Self::EmptyCode => write!(f, "cannot write empty machine-code block"),
            Self::UnsupportedPlatform => {
                write!(f, "host platform does not support W^X executable arenas")
            }
            Self::AllocationFailed => write!(f, "OS executable arena allocation failed"),
            Self::ProtectFailed => write!(f, "OS page protection transition failed"),
            Self::ArenaSealed => write!(f, "cannot write to a sealed executable arena"),
            Self::OutOfMemory { needed, remaining } => write!(
                f,
                "executable arena out of space (needed {needed} bytes, {remaining} remaining)"
            ),
        }
    }
}

impl std::error::Error for MemError {}

/// Error returned when executing a [`CompiledBlockHandle`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecError {
    /// Arena is currently [`ArenaState::Writable`]; call [`ExecutableArena::seal`] first.
    ArenaNotExecutable,
    /// Handle belongs to a different [`ExecutableArena`] instance.
    ForeignHandle,
    /// Handle was invalidated by [`ExecutableArena::reset`].
    StaleHandle,
    /// Compiled block architecture does not match the current host CPU.
    ArchMismatch {
        compiled: TargetArch,
        host: Option<TargetArch>,
    },
    /// Handle offset/length falls outside the arena's written region or is misaligned.
    InvalidHandleBounds,
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ArenaNotExecutable => {
                write!(f, "cannot execute from a writable arena; call seal() first")
            }
            Self::ForeignHandle => write!(f, "block handle belongs to another arena"),
            Self::StaleHandle => write!(f, "block handle invalidated by arena reset"),
            Self::ArchMismatch { compiled, host } => {
                write!(
                    f,
                    "cannot execute {compiled:?} block on host architecture {host:?}"
                )
            }
            Self::InvalidHandleBounds => write!(f, "compiled block handle out of arena bounds"),
        }
    }
}

impl std::error::Error for ExecError {}

/// Opaque, generation-checked handle to one compiled block inside an
/// [`ExecutableArena`].
///
/// Handles never expose raw host pointers so host address-space layout cannot
/// leak into guest-visible state.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CompiledBlockHandle {
    arena_id: u64,
    generation: u64,
    offset: usize,
    len: usize,
    arch: TargetArch,
}

impl CompiledBlockHandle {
    /// Byte offset of the block's entry point from the arena base.
    #[must_use]
    pub const fn offset(self) -> usize {
        self.offset
    }

    /// Exact machine-code length in bytes.
    #[must_use]
    pub const fn len(self) -> usize {
        self.len
    }

    /// Returns `true` if the handle has zero code bytes (always `false` for
    /// handles produced by [`ExecutableArena::write_block`]).
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    /// Arena generation under which this handle was emitted.
    #[must_use]
    pub const fn generation(self) -> u64 {
        self.generation
    }

    /// Target architecture of the machine code referenced by this handle.
    #[must_use]
    pub const fn arch(self) -> TargetArch {
        self.arch
    }
}

/// Decodes ARMv8-A `CTR_EL0` cache-line minimum sizes into
/// `(dcache_line_bytes, icache_line_bytes)`.
///
/// Per the ARMv8-A Architecture Reference Manual:
/// - `DminLine` occupies bits `19:16`: `dcache_line_bytes = 4 << DminLine`.
/// - `IminLine` occupies bits `3:0`: `icache_line_bytes = 4 << IminLine`.
#[must_use]
pub const fn decode_ctr_el0_line_sizes(ctr_el0: u64) -> (usize, usize) {
    let dmin_line = ((ctr_el0 >> 16) & 0xF) as u32;
    let imin_line = (ctr_el0 & 0xF) as u32;
    (4usize << dmin_line, 4usize << imin_line)
}

/// Flushes the host instruction cache over `[ptr, ptr + len)` (ADR-0095 §5.3).
///
/// Safe to call with `len == 0` or a null pointer (no-op).
///
/// # Safety
/// When `len > 0` and `!ptr.is_null()`, `[ptr, ptr + len)` must point to a
/// valid, mapped, readable memory range for the duration of the call. On
/// ARM64 Linux/BSD this executes `DC CVAU` and `IC IVAU` over that range,
/// which faults on unmapped addresses.
#[allow(unsafe_code)]
pub unsafe fn flush_icache(ptr: *const u8, len: usize) {
    if len == 0 || ptr.is_null() {
        return;
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        // SAFETY: Caller guarantees `[ptr, ptr + len)` is a valid readable mapping.
        // `sys_icache_invalidate` is Apple's documented libSystem barrier for
        // flushing newly emitted JIT code on Apple Silicon.
        unsafe {
            os::sys_icache_invalidate(ptr.cast::<core::ffi::c_void>(), len);
        }
    }

    #[cfg(all(
        target_arch = "aarch64",
        not(target_os = "macos"),
        not(target_os = "windows")
    ))]
    {
        // SAFETY: ARMv8-A EL0 cache maintenance sequence (`DC CVAU` + `DSB ISH`
        // + `IC IVAU` + `DSB ISH` + `ISB`) using cache-line sizes decoded from
        // `CTR_EL0` (`DminLine` = bits 19:16, `IminLine` = bits 3:0) over the
        // caller's valid readable slice `[ptr, ptr + len)`.
        unsafe {
            let ctr: u64;
            core::arch::asm!("mrs {}, ctr_el0", out(reg) ctr, options(nomem, nostack, preserves_flags));
            let (dline, iline) = decode_ctr_el0_line_sizes(ctr);

            let start = ptr as usize;
            let end = start.saturating_add(len);

            let mut addr = start & !(dline - 1);
            while addr < end {
                core::arch::asm!("dc cvau, {}", in(reg) addr, options(nostack, preserves_flags));
                addr = addr.saturating_add(dline);
            }
            core::arch::asm!("dsb ish", options(nostack, preserves_flags));

            let mut addr = start & !(iline - 1);
            while addr < end {
                core::arch::asm!("ic ivau, {}", in(reg) addr, options(nostack, preserves_flags));
                addr = addr.saturating_add(iline);
            }
            core::arch::asm!("dsb ish", "isb", options(nostack, preserves_flags));
        }
    }

    #[cfg(windows)]
    {
        // SAFETY: Caller guarantees `[ptr, ptr + len)` is a valid readable mapping.
        // `FlushInstructionCache` is the documented Win32 cache coherence API
        // for both x86-64 and ARM64.
        unsafe {
            let proc = os::GetCurrentProcess();
            let _ = os::FlushInstructionCache(proc, ptr.cast::<core::ffi::c_void>(), len);
        }
    }

    #[cfg(all(unix, target_arch = "x86_64"))]
    {
        // x86-64 maintains hardware D/I cache coherence; `mprotect` supplies
        // the cross-core serializing boundary and this fence orders prior writes.
        core::sync::atomic::fence(Ordering::SeqCst);
    }
}

/// Deterministic bump-allocated W^X executable code arena (ADR-0095 §5.2).
///
/// Supports deterministic block appending, sealing to RX, reopening for
/// further appends, and full arena reset (matching `BlockCache` /
/// `CodePageTracker` flush events).
pub struct ExecutableArena {
    id: u64,
    base: *mut u8,
    capacity: usize,
    page_size: usize,
    cursor: usize,
    generation: u64,
    state: ArenaState,
}

// SAFETY: The arena is the only owner of its mapping, and no method gives the
// pointer away. Every write and every run needs `&mut self`. The write window of
// macOS belongs to a thread, and `write_block` opens and closes it in one call.
#[allow(unsafe_code)]
unsafe impl Send for ExecutableArena {}

impl fmt::Debug for ExecutableArena {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecutableArena")
            .field("id", &self.id)
            .field("capacity", &self.capacity)
            .field("page_size", &self.page_size)
            .field("cursor", &self.cursor)
            .field("generation", &self.generation)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

const fn align_up(value: usize, align: usize) -> Option<usize> {
    let mask = align.wrapping_sub(1);
    match value.checked_add(mask) {
        Some(v) => Some(v & !mask),
        None => None,
    }
}

impl ExecutableArena {
    /// Allocates a new W^X executable arena of at least `min_capacity` bytes,
    /// rounded up to the host OS page size.
    ///
    /// The arena starts in [`ArenaState::Writable`].
    ///
    /// # Errors
    /// Returns [`MemError::InvalidCapacity`], [`MemError::UnsupportedPlatform`],
    /// or [`MemError::AllocationFailed`].
    #[allow(unsafe_code)]
    pub fn new(min_capacity: usize) -> Result<Self, MemError> {
        if min_capacity == 0 {
            return Err(MemError::InvalidCapacity);
        }
        let page_size = os::page_size();
        let capacity = align_up(min_capacity, page_size).ok_or(MemError::InvalidCapacity)?;

        // SAFETY: `capacity` is non-zero and page-aligned; `os::alloc_arena`
        // returns either a valid owned mapping of `capacity` bytes or an error.
        let base = unsafe { os::alloc_arena(capacity)? };
        let id = NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed);

        Ok(Self {
            id,
            base,
            capacity,
            page_size,
            cursor: 0,
            generation: 1,
            state: ArenaState::Writable,
        })
    }

    /// Current W^X state (`Writable` or `Executable`).
    #[must_use]
    pub const fn state(&self) -> ArenaState {
        self.state
    }

    /// Total allocated byte capacity (multiple of host page size).
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Host virtual-memory page size in bytes.
    #[must_use]
    pub const fn page_size(&self) -> usize {
        self.page_size
    }

    /// Bytes currently consumed in the arena.
    #[must_use]
    pub const fn used(&self) -> usize {
        self.cursor
    }

    /// Remaining free bytes in the arena.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.capacity.saturating_sub(self.cursor)
    }

    /// Current monotonic reset generation (starts at `1`).
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the base address as `usize` for OS-level diagnostic / W^X
    /// verification tests only. Never expose this value to guest state.
    #[cfg(all(test, target_os = "linux"))]
    #[must_use]
    pub(crate) fn debug_base_addr(&self) -> usize {
        self.base as usize
    }

    /// Copies one compiled block into the arena at a 16-byte-aligned offset and
    /// returns its generation-checked [`CompiledBlockHandle`].
    ///
    /// Alignment padding is filled with trap opcodes (`0xCC` INT3 on x86-64,
    /// `0xD420_0000` BRK #0 on ARM64) so stray control transfers fail loudly.
    ///
    /// # Errors
    /// Returns [`MemError::ArenaSealed`] if the arena is currently executable,
    /// [`MemError::EmptyCode`] if `code` is empty, or [`MemError::OutOfMemory`]
    /// if the aligned block does not fit.
    #[allow(unsafe_code)]
    pub fn write_block(
        &mut self,
        arch: TargetArch,
        code: &[u8],
    ) -> Result<CompiledBlockHandle, MemError> {
        if self.state != ArenaState::Writable {
            return Err(MemError::ArenaSealed);
        }
        if code.is_empty() {
            return Err(MemError::EmptyCode);
        }

        let start = align_up(self.cursor, BLOCK_ALIGN).ok_or(MemError::OutOfMemory {
            needed: code.len(),
            remaining: self.remaining(),
        })?;
        let end = start.checked_add(code.len()).ok_or(MemError::OutOfMemory {
            needed: code.len(),
            remaining: self.remaining(),
        })?;
        if end > self.capacity {
            return Err(MemError::OutOfMemory {
                needed: end.saturating_sub(self.cursor),
                remaining: self.remaining(),
            });
        }

        let pad_len = start - self.cursor;
        // SAFETY: `self.base` owns `[0..self.capacity)`, `self.cursor <= start <= end <= self.capacity`,
        // and `self.state == ArenaState::Writable`. On macOS ARM64, `os::with_write_window`
        // lowers `pthread_jit_write_protect_np(0)` inside a panic-safe RAII guard and
        // unconditionally restores `pthread_jit_write_protect_np(1)` on drop.
        unsafe {
            os::with_write_window(|| {
                if pad_len > 0 {
                    let pad_dst = self.base.add(self.cursor);
                    fill_trap_padding(arch, pad_dst, pad_len);
                }
                let code_dst = self.base.add(start);
                core::ptr::copy_nonoverlapping(code.as_ptr(), code_dst, code.len());
            });
        }

        // On macOS ARM64, invalidate the written slice immediately after
        // write protection is restored by the RAII guard.
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            // SAFETY: `[self.base + start .. self.base + start + code.len())`
            // lies within the live readable arena mapping of `self.capacity` bytes.
            unsafe {
                let code_ptr = self.base.add(start);
                flush_icache(code_ptr, code.len());
            }
        }

        self.cursor = end;
        Ok(CompiledBlockHandle {
            arena_id: self.id,
            generation: self.generation,
            offset: start,
            len: code.len(),
            arch,
        })
    }

    /// Transitions the arena from [`ArenaState::Writable`] to
    /// [`ArenaState::Executable`] (`PROT_READ | PROT_EXEC` /
    /// `PAGE_EXECUTE_READ`) and flushes the host instruction cache over all
    /// written bytes.
    ///
    /// Idempotent when already [`ArenaState::Executable`].
    ///
    /// # Errors
    /// Returns [`MemError::ProtectFailed`] if the OS protection transition fails.
    #[allow(unsafe_code)]
    pub fn seal(&mut self) -> Result<(), MemError> {
        if self.state == ArenaState::Executable {
            return Ok(());
        }
        // SAFETY: `self.base` is an owned page-aligned mapping of `self.capacity`
        // bytes, and `self.cursor <= self.capacity` so `[self.base .. self.base + self.cursor)`
        // is a valid readable slice after `protect_rx`.
        unsafe {
            os::protect_rx(self.base, self.capacity)?;
            flush_icache(self.base.cast_const(), self.cursor);
        }
        self.state = ArenaState::Executable;
        Ok(())
    }

    /// Reopens a sealed arena for additional [`Self::write_block`] appends by
    /// transitioning back to read-write (`PROT_READ | PROT_WRITE` /
    /// `PAGE_READWRITE`).
    ///
    /// Existing handles remain valid once [`Self::seal`] is called again because
    /// bump offsets are preserved.
    ///
    /// # Errors
    /// Returns [`MemError::ProtectFailed`] if the OS protection transition fails.
    #[allow(unsafe_code)]
    pub fn reopen_for_write(&mut self) -> Result<(), MemError> {
        if self.state == ArenaState::Writable {
            return Ok(());
        }
        // SAFETY: `self.base` is an owned page-aligned mapping of `self.capacity` bytes.
        unsafe {
            os::protect_rw(self.base, self.capacity)?;
        }
        self.state = ArenaState::Writable;
        Ok(())
    }

    /// Resets the arena cursor to `0`, bumps the generation to invalidate all
    /// previously issued [`CompiledBlockHandle`]s, and transitions the arena to
    /// [`ArenaState::Writable`].
    ///
    /// # Errors
    /// Returns [`MemError::ProtectFailed`] if transitioning back to RW fails.
    pub fn reset(&mut self) -> Result<(), MemError> {
        self.reopen_for_write()?;
        self.cursor = 0;
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.generation = 1;
        }
        Ok(())
    }

    /// Executes the compiled block identified by `handle` via the single
    /// audited C-ABI trampoline `extern "C" fn(*mut BlockContext) -> u32`.
    ///
    /// # Safety
    ///
    /// 1. The bytes referenced by `handle` must be valid machine code for the
    ///    host CPU and OS calling convention implementing the canonical
    ///    [`BlockEntryFn`] contract (preserving callee-saved registers, stack
    ///    alignment, and `MXCSR`/`FPCR`).
    /// 2. `ctx.guest_state` must point to a valid, exclusively accessible
    ///    mutable allocation large enough for every `LoadGuest`/`StoreGuest`
    ///    offset executed by the block, and must not alias `ctx` or `ctx.helpers`.
    /// 3. If the block executes `CallHelper`, `ctx.helpers` must point to a
    ///    valid [`crate::context::HelperTable`] whose entries uphold the
    ///    [`crate::context::HelperFn`] C-ABI contract.
    ///
    /// # Errors
    /// Returns [`ExecError`] if the arena is not sealed, the handle is foreign
    /// or stale, the block's architecture does not match the host CPU, or the
    /// handle bounds are invalid.
    #[allow(unsafe_code)]
    pub unsafe fn execute(
        &self,
        handle: CompiledBlockHandle,
        ctx: &mut BlockContext,
    ) -> Result<u32, ExecError> {
        if self.state != ArenaState::Executable {
            return Err(ExecError::ArenaNotExecutable);
        }
        if handle.arena_id != self.id {
            return Err(ExecError::ForeignHandle);
        }
        if handle.generation != self.generation {
            return Err(ExecError::StaleHandle);
        }
        let host = TargetArch::host();
        if host != Some(handle.arch) {
            return Err(ExecError::ArchMismatch {
                compiled: handle.arch,
                host,
            });
        }
        if handle.len == 0
            || handle.offset % BLOCK_ALIGN != 0
            || handle.offset.checked_add(handle.len) > Some(self.cursor)
        {
            return Err(ExecError::InvalidHandleBounds);
        }

        // SAFETY:
        // 1. `self.state == ArenaState::Executable`, so pages are mapped RX and
        //    the host instruction cache was flushed in `seal()`.
        // 2. `handle` matches this arena's id, live generation, host CPU arch,
        //    16-byte alignment, and written bounds `[offset..offset+len)`.
        // 3. Caller guarantees the emitted code obeys `BlockEntryFn` and that
        //    `ctx.guest_state` / `ctx.helpers` are valid for the block's accesses.
        unsafe {
            let entry_ptr = self.base.add(handle.offset);
            let entry: BlockEntryFn = core::mem::transmute::<*const u8, BlockEntryFn>(entry_ptr);
            Ok(entry(&raw mut *ctx))
        }
    }
}

#[allow(unsafe_code)]
impl Drop for ExecutableArena {
    fn drop(&mut self) {
        if !self.base.is_null() && self.capacity > 0 {
            // SAFETY: `self.base` and `self.capacity` were returned by
            // `os::alloc_arena` and have not yet been freed.
            unsafe {
                os::free_arena(self.base, self.capacity);
            }
            self.base = core::ptr::null_mut();
        }
    }
}

/// Fills `[dst..dst+len)` with architecture-appropriate trap instructions.
///
/// # Safety
/// Caller must ensure `[dst..dst+len)` is valid and writable.
#[allow(unsafe_code)]
unsafe fn fill_trap_padding(arch: TargetArch, dst: *mut u8, len: usize) {
    match arch {
        TargetArch::X86_64 => {
            // 0xCC = INT3 on x86-64.
            // SAFETY: Caller guarantees `[dst..dst+len)` is valid and writable.
            unsafe {
                core::ptr::write_bytes(dst, 0xCC, len);
            }
        }
        TargetArch::AArch64 => {
            // 0xD420_0000 = BRK #0 (little-endian).
            let brk = 0xD420_0000u32.to_le_bytes();
            for i in 0..len {
                // SAFETY: `i < len`, and caller guarantees `[dst..dst+len)` is writable.
                unsafe {
                    dst.add(i).write(brk[i & 3]);
                }
            }
        }
    }
}

/// Deterministic free-list suballocator with immediate adjacent-block
/// coalescing.
///
/// Used on macOS ARM64 (`MAP_JIT`) to carve multiple independent
/// [`ExecutableArena`] slices out of the single process-wide `MAP_JIT`
/// reservation permitted under Apple Hardened Runtime (ADR-0095 §5.2), and
/// tested unconditionally on every platform.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(
    not(any(test, all(target_os = "macos", target_arch = "aarch64"))),
    allow(dead_code)
)]
pub(crate) struct RangePool {
    total: usize,
    /// Sorted, non-overlapping, maximally coalesced free ranges `(offset, len)`.
    free: Vec<(usize, usize)>,
}

#[cfg_attr(
    not(any(test, all(target_os = "macos", target_arch = "aarch64"))),
    allow(dead_code)
)]
impl RangePool {
    /// Creates a pool covering `[0, total)`.
    #[must_use]
    pub(crate) fn new(total: usize) -> Self {
        let free = if total > 0 {
            vec![(0, total)]
        } else {
            Vec::new()
        };
        Self { total, free }
    }

    /// Allocates a contiguous range of `len` bytes using deterministic
    /// first-fit placement, returning its starting byte offset.
    pub(crate) fn allocate(&mut self, len: usize) -> Option<usize> {
        if len == 0 {
            return None;
        }
        for i in 0..self.free.len() {
            let (off, avail) = self.free[i];
            if avail >= len {
                if avail == len {
                    self.free.remove(i);
                } else {
                    self.free[i] = (off + len, avail - len);
                }
                return Some(off);
            }
        }
        None
    }

    /// Returns `[offset, offset + len)` to the pool and immediately coalesces
    /// with any adjacent free neighbors.
    pub(crate) fn deallocate(&mut self, offset: usize, len: usize) {
        if len == 0 || offset.checked_add(len) > Some(self.total) {
            return;
        }
        let insert_idx = self
            .free
            .binary_search_by_key(&offset, |&(o, _)| o)
            .unwrap_or_else(|idx| idx);
        self.free.insert(insert_idx, (offset, len));

        // Coalesce with the next range if contiguous.
        if insert_idx + 1 < self.free.len() {
            let (cur_off, cur_len) = self.free[insert_idx];
            let (next_off, next_len) = self.free[insert_idx + 1];
            if cur_off.checked_add(cur_len) == Some(next_off) {
                self.free[insert_idx] = (cur_off, cur_len + next_len);
                self.free.remove(insert_idx + 1);
            }
        }

        // Coalesce with the previous range if contiguous.
        if insert_idx > 0 {
            let (prev_off, prev_len) = self.free[insert_idx - 1];
            let (cur_off, cur_len) = self.free[insert_idx];
            if prev_off.checked_add(prev_len) == Some(cur_off) {
                self.free[insert_idx - 1] = (prev_off, prev_len + cur_len);
                self.free.remove(insert_idx);
            }
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn free_bytes(&self) -> usize {
        self.free.iter().map(|&(_, len)| len).sum()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn fragment_count(&self) -> usize {
        self.free.len()
    }
}

// ---------------------------------------------------------------------------
// Audited OS virtual-memory & W^X FFI wrappers (zero external dependencies)
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[allow(unsafe_code)]
mod os {
    use core::ffi::{c_int, c_void};
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    use core::ptr;

    use super::MemError;

    const PROT_READ: c_int = 1;
    const PROT_WRITE: c_int = 2;
    const PROT_EXEC: c_int = 4;

    const MAP_PRIVATE: c_int = 0x02;

    #[cfg(any(target_os = "linux", target_os = "android"))]
    const MAP_ANONYMOUS: c_int = 0x20;
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const MAP_ANONYMOUS: c_int = 0x1000;

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    const MAP_JIT: c_int = 0x0800;

    #[cfg(any(target_os = "linux", target_os = "android"))]
    const SC_PAGESIZE: c_int = 30;
    #[cfg(target_os = "macos")]
    const SC_PAGESIZE: c_int = 29;
    #[cfg(target_os = "freebsd")]
    const SC_PAGESIZE: c_int = 47;
    #[cfg(any(target_os = "openbsd", target_os = "netbsd"))]
    const SC_PAGESIZE: c_int = 28;
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    )))]
    const SC_PAGESIZE: c_int = 30;

    unsafe extern "C" {
        fn mmap(
            addr: *mut c_void,
            len: usize,
            prot: c_int,
            flags: c_int,
            fd: c_int,
            offset: isize,
        ) -> *mut c_void;
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        fn munmap(addr: *mut c_void, len: usize) -> c_int;
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
        fn sysconf(name: c_int) -> isize;

        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        pub(super) fn pthread_jit_write_protect_np(enabled: c_int);
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        pub(super) fn sys_icache_invalidate(start: *const c_void, len: usize);
    }

    pub(super) fn page_size() -> usize {
        // SAFETY: `sysconf(_SC_PAGESIZE)` is a pure POSIX query with no pointer arguments.
        let raw = unsafe { sysconf(SC_PAGESIZE) };
        if raw > 0 {
            #[expect(
                clippy::cast_sign_loss,
                reason = "checked raw > 0 before converting isize page size to usize"
            )]
            let sz = raw as usize;
            if sz.is_power_of_two() {
                return sz;
            }
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            16_384
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            4_096
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    mod macos_pool {
        use core::ffi::c_void;
        use core::ptr;
        use std::sync::{Mutex, OnceLock};

        use super::{
            MAP_ANONYMOUS, MAP_JIT, MAP_PRIVATE, MemError, PROT_EXEC, PROT_READ, PROT_WRITE, mmap,
            pthread_jit_write_protect_np,
        };
        use crate::mem::RangePool;

        /// Single process-wide `MAP_JIT` reservation (64 MiB, 16 KiB aligned)
        /// shared by all live [`crate::mem::ExecutableArena`] instances on
        /// Apple Silicon under Hardened Runtime (ADR-0095 §5.2).
        const MAP_JIT_RESERVATION_BYTES: usize = 64 * 1024 * 1024;

        struct MapJitPool {
            base: usize,
            pool: RangePool,
        }

        static POOL: OnceLock<Result<Mutex<MapJitPool>, MemError>> = OnceLock::new();

        fn shared_pool() -> Result<&'static Mutex<MapJitPool>, MemError> {
            let entry = POOL.get_or_init(|| {
                // SAFETY: Reserves one process-wide anonymous `MAP_JIT` region
                // as required by Apple Silicon Hardened Runtime, then
                // immediately enables per-thread RX write protection.
                let ptr = unsafe {
                    mmap(
                        ptr::null_mut(),
                        MAP_JIT_RESERVATION_BYTES,
                        PROT_READ | PROT_WRITE | PROT_EXEC,
                        MAP_PRIVATE | MAP_ANONYMOUS | MAP_JIT,
                        -1,
                        0,
                    )
                };
                if ptr.is_null() || ptr == (usize::MAX as *mut c_void) {
                    return Err(MemError::AllocationFailed);
                }
                // SAFETY: Enforce RX mode immediately after `MAP_JIT` creation.
                unsafe {
                    pthread_jit_write_protect_np(1);
                }
                Ok(Mutex::new(MapJitPool {
                    base: ptr as usize,
                    pool: RangePool::new(MAP_JIT_RESERVATION_BYTES),
                }))
            });
            match entry {
                Ok(mutex) => Ok(mutex),
                Err(err) => Err(*err),
            }
        }

        pub(super) fn alloc_slice(len: usize) -> Result<*mut u8, MemError> {
            let mutex = shared_pool()?;
            let mut guard = mutex.lock().map_err(|_| MemError::AllocationFailed)?;
            let offset = guard.pool.allocate(len).ok_or(MemError::AllocationFailed)?;
            // SAFETY: Ensure the calling thread starts in RX mode even if
            // another thread originally initialized `POOL`.
            unsafe {
                pthread_jit_write_protect_np(1);
            }
            Ok((guard.base + offset) as *mut u8)
        }

        pub(super) fn free_slice(base: *mut u8, len: usize) {
            if let Some(Ok(mutex)) = POOL.get() {
                if let Ok(mut guard) = mutex.lock() {
                    let addr = base as usize;
                    if let Some(offset) = addr.checked_sub(guard.base) {
                        guard.pool.deallocate(offset, len);
                    }
                }
            }
        }
    }

    /// Allocates an anonymous arena mapping (or suballocates from the shared
    /// process-wide `MAP_JIT` pool on macOS ARM64).
    ///
    /// # Safety
    /// `len` must be non-zero and page-aligned.
    pub(super) unsafe fn alloc_arena(len: usize) -> Result<*mut u8, MemError> {
        #[cfg(target_os = "ios")]
        {
            let _ = len;
            return Err(MemError::UnsupportedPlatform);
        }

        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            return macos_pool::alloc_slice(len);
        }

        #[cfg(not(any(target_os = "ios", all(target_os = "macos", target_arch = "aarch64"))))]
        {
            // SAFETY: Maps `len` private anonymous bytes as RW only (never RWX).
            let ptr = unsafe {
                mmap(
                    ptr::null_mut(),
                    len,
                    PROT_READ | PROT_WRITE,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if ptr.is_null() || ptr == (usize::MAX as *mut c_void) {
                return Err(MemError::AllocationFailed);
            }
            Ok(ptr.cast::<u8>())
        }
    }

    /// Panic-safe RAII write guard for macOS ARM64 `MAP_JIT` pages.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    struct MacOsJitWriteGuard;

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    impl MacOsJitWriteGuard {
        unsafe fn enter() -> Self {
            // SAFETY: Temporarily allows writing to `MAP_JIT` on this thread
            // while removing execute permission in hardware APRR.
            unsafe {
                pthread_jit_write_protect_np(0);
            }
            Self
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    impl Drop for MacOsJitWriteGuard {
        fn drop(&mut self) {
            // SAFETY: Unconditionally restores W^X execute-only protection even
            // if the closure panics.
            unsafe {
                pthread_jit_write_protect_np(1);
            }
        }
    }

    /// Executes `f` inside a W^X-compliant write window.
    ///
    /// # Safety
    /// Caller must ensure any memory written by `f` belongs to a writable arena.
    pub(super) unsafe fn with_write_window<R>(f: impl FnOnce() -> R) -> R {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            // SAFETY: Guard restores write-protect unconditionally on drop.
            let _guard = unsafe { MacOsJitWriteGuard::enter() };
            f()
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            f()
        }
    }

    /// Transitions `[base..base+len)` to read-execute (`PROT_READ | PROT_EXEC`).
    ///
    /// # Safety
    /// `base` must be page-aligned and own `len` mapped bytes.
    pub(super) unsafe fn protect_rx(base: *mut u8, len: usize) -> Result<(), MemError> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let _ = (base, len);
            // SAFETY: Re-asserts RX mode on the current thread for `MAP_JIT`.
            unsafe {
                pthread_jit_write_protect_np(1);
            }
            Ok(())
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            // SAFETY: Transitions the owned RW mapping strictly to RX (never RWX).
            let rc = unsafe { mprotect(base.cast::<c_void>(), len, PROT_READ | PROT_EXEC) };
            if rc != 0 {
                return Err(MemError::ProtectFailed);
            }
            Ok(())
        }
    }

    /// Transitions `[base..base+len)` back to read-write (`PROT_READ | PROT_WRITE`).
    ///
    /// # Safety
    /// `base` must be page-aligned and own `len` mapped bytes.
    pub(super) unsafe fn protect_rw(base: *mut u8, len: usize) -> Result<(), MemError> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let _ = (base, len);
            // `MAP_JIT` stays in RX mode outside `MacOsJitWriteGuard`.
            Ok(())
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            // SAFETY: Transitions the owned RX mapping strictly back to RW.
            let rc = unsafe { mprotect(base.cast::<c_void>(), len, PROT_READ | PROT_WRITE) };
            if rc != 0 {
                return Err(MemError::ProtectFailed);
            }
            Ok(())
        }
    }

    /// Releases the arena mapping (or returns the slice to the shared
    /// `MAP_JIT` pool on macOS ARM64).
    ///
    /// # Safety
    /// `base` and `len` must match a live mapping returned by `alloc_arena`.
    pub(super) unsafe fn free_arena(base: *mut u8, len: usize) {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            macos_pool::free_slice(base, len);
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            // SAFETY: Releases the owned `mmap` region exactly once.
            let _ = unsafe { munmap(base.cast::<c_void>(), len) };
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use core::ffi::c_void;
    use core::ptr;

    use super::MemError;

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 0x04;
    const PAGE_EXECUTE_READ: u32 = 0x20;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(
            lp_address: *mut c_void,
            dw_size: usize,
            fl_allocation_type: u32,
            fl_protect: u32,
        ) -> *mut c_void;
        fn VirtualFree(lp_address: *mut c_void, dw_size: usize, dw_free_type: u32) -> i32;
        fn VirtualProtect(
            lp_address: *mut c_void,
            dw_size: usize,
            fl_new_protect: u32,
            lpfl_old_protect: *mut u32,
        ) -> i32;
        pub(super) fn GetCurrentProcess() -> *mut c_void;
        pub(super) fn FlushInstructionCache(
            h_process: *mut c_void,
            lp_base_address: *const c_void,
            dw_size: usize,
        ) -> i32;
    }

    pub(super) fn page_size() -> usize {
        4_096
    }

    pub(super) unsafe fn alloc_arena(len: usize) -> Result<*mut u8, MemError> {
        // SAFETY: Commits `len` bytes as `PAGE_READWRITE` only (never RWX).
        let ptr = unsafe {
            VirtualAlloc(
                ptr::null_mut(),
                len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if ptr.is_null() {
            return Err(MemError::AllocationFailed);
        }
        Ok(ptr.cast::<u8>())
    }

    pub(super) unsafe fn with_write_window<R>(f: impl FnOnce() -> R) -> R {
        f()
    }

    pub(super) unsafe fn protect_rx(base: *mut u8, len: usize) -> Result<(), MemError> {
        let mut old = 0u32;
        // SAFETY: Transitions owned RW pages strictly to `PAGE_EXECUTE_READ`.
        let ok =
            unsafe { VirtualProtect(base.cast::<c_void>(), len, PAGE_EXECUTE_READ, &raw mut old) };
        if ok == 0 {
            return Err(MemError::ProtectFailed);
        }
        Ok(())
    }

    pub(super) unsafe fn protect_rw(base: *mut u8, len: usize) -> Result<(), MemError> {
        let mut old = 0u32;
        // SAFETY: Transitions owned RX pages strictly back to `PAGE_READWRITE`.
        let ok =
            unsafe { VirtualProtect(base.cast::<c_void>(), len, PAGE_READWRITE, &raw mut old) };
        if ok == 0 {
            return Err(MemError::ProtectFailed);
        }
        Ok(())
    }

    pub(super) unsafe fn free_arena(base: *mut u8, _len: usize) {
        // SAFETY: Releases the full `VirtualAlloc` reservation exactly once.
        let _ = unsafe { VirtualFree(base.cast::<c_void>(), 0, MEM_RELEASE) };
    }
}

#[cfg(not(any(unix, windows)))]
#[allow(unsafe_code)]
mod os {
    use super::MemError;

    pub(super) fn page_size() -> usize {
        4_096
    }

    pub(super) unsafe fn alloc_arena(_len: usize) -> Result<*mut u8, MemError> {
        Err(MemError::UnsupportedPlatform)
    }

    pub(super) unsafe fn with_write_window<R>(f: impl FnOnce() -> R) -> R {
        f()
    }

    pub(super) unsafe fn protect_rx(_base: *mut u8, _len: usize) -> Result<(), MemError> {
        Err(MemError::UnsupportedPlatform)
    }

    pub(super) unsafe fn protect_rw(_base: *mut u8, _len: usize) -> Result<(), MemError> {
        Err(MemError::UnsupportedPlatform)
    }

    pub(super) unsafe fn free_arena(_base: *mut u8, _len: usize) {}
}

#[cfg(test)]
mod range_pool_tests {
    use super::RangePool;

    #[test]
    fn range_pool_suballocates_coalesces_and_reuses_deterministically() {
        let mut pool = RangePool::new(64 * 1024);
        assert_eq!(pool.free_bytes(), 64 * 1024);
        assert_eq!(pool.fragment_count(), 1);
        assert_eq!(pool.allocate(0), None);
        assert_eq!(pool.allocate(128 * 1024), None);

        // Allocate three concurrent arenas (16 KiB each).
        let a = pool.allocate(16 * 1024).unwrap();
        let b = pool.allocate(16 * 1024).unwrap();
        let c = pool.allocate(16 * 1024).unwrap();
        assert_eq!((a, b, c), (0, 16 * 1024, 32 * 1024));
        assert_eq!(pool.free_bytes(), 16 * 1024);
        assert_eq!(pool.fragment_count(), 1);

        // Free middle first -> two fragments ([16K..32K) and [48K..64K)).
        pool.deallocate(b, 16 * 1024);
        assert_eq!(pool.free_bytes(), 32 * 1024);
        assert_eq!(pool.fragment_count(), 2);

        // Free first -> coalesces left ([0..32K) and [48K..64K)).
        pool.deallocate(a, 16 * 1024);
        assert_eq!(pool.free_bytes(), 48 * 1024);
        assert_eq!(pool.fragment_count(), 2);

        // Reallocate a 32 KiB block -> fits cleanly into coalesced [0..32K).
        let d = pool.allocate(32 * 1024).unwrap();
        assert_eq!(d, 0);
        assert_eq!(pool.free_bytes(), 16 * 1024);
        assert_eq!(pool.fragment_count(), 1);

        // Free c then d -> coalesces into one single 64 KiB fragment.
        pool.deallocate(c, 16 * 1024);
        assert_eq!(pool.fragment_count(), 1);
        pool.deallocate(d, 32 * 1024);
        assert_eq!(pool.free_bytes(), 64 * 1024);
        assert_eq!(pool.fragment_count(), 1);
    }
}

#[cfg(test)]
mod ctr_el0_tests {
    use super::decode_ctr_el0_line_sizes;

    #[test]
    fn ctr_el0_decodes_dminline_and_iminline_correctly() {
        // DminLine (bits 19:16) = 4 -> 4 << 4 = 64 bytes
        // IminLine (bits 3:0)   = 3 -> 4 << 3 = 32 bytes
        let ctr = (4u64 << 16) | 3u64;
        assert_eq!(decode_ctr_el0_line_sizes(ctr), (64, 32));

        // Asymmetric reverse: DminLine = 2 (16B), IminLine = 5 (128B)
        let ctr_rev = (2u64 << 16) | 5u64;
        assert_eq!(decode_ctr_el0_line_sizes(ctr_rev), (16, 128));

        // Unrelated high bits in CTR_EL0 must be ignored.
        let ctr_noisy = 0xDEAD_BEEF_0004_0003u64;
        assert_eq!(decode_ctr_el0_line_sizes(ctr_noisy), (64, 32));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_wx_tests {
    use super::*;

    fn perms_for_addr(addr: usize) -> Option<String> {
        let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
        for line in maps.lines() {
            let mut parts = line.split_whitespace();
            let range = parts.next()?;
            let perms = parts.next()?;
            let (start_hex, end_hex) = range.split_once('-')?;
            let start = usize::from_str_radix(start_hex, 16).ok()?;
            let end = usize::from_str_radix(end_hex, 16).ok()?;
            if addr >= start && addr < end {
                return Some(perms.to_owned());
            }
        }
        None
    }

    #[test]
    fn arena_vma_transitions_strictly_between_rw_and_rx() {
        let mut arena = ExecutableArena::new(64 * 1024).expect("allocate arena");
        let addr = arena.debug_base_addr();
        assert_eq!(
            perms_for_addr(addr).as_deref(),
            Some("rw-p"),
            "fresh arena must be mapped rw-p, never rwxp"
        );

        arena.seal().expect("seal RX");
        assert_eq!(
            perms_for_addr(addr).as_deref(),
            Some("r-xp"),
            "sealed arena must be mapped r-xp, never rwxp"
        );

        arena.reopen_for_write().expect("reopen RW");
        assert_eq!(
            perms_for_addr(addr).as_deref(),
            Some("rw-p"),
            "reopened arena must return to rw-p"
        );

        arena.reset().expect("reset");
        assert_eq!(perms_for_addr(addr).as_deref(), Some("rw-p"));
    }
}
