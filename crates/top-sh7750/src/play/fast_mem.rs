// SPDX-License-Identifier: MPL-2.0
//! Direct-RAM fast page table, Store Queue burst fast path, and code-page
//! presence bitmap for SH-4 Play execution (`PERF-04`).
//!
//! # Model replaced and guards (`docs/process/FAST-PATHS.md`)
//!
//! This module is a **Proved** fast path derived directly from
//! [`crate::chip::Sh7750::step`] and [`crate::chip::External`]:
//!
//! - **Direct-RAM fast page table ([`FastMemTable`] / [`FastRamMap`]):** Maps
//!   side-effect-free 29-bit physical RAM/ROM windows (for example Dreamcast
//!   Area 3 `0x0C00_0000..0x1000_0000` 16 MiB main RAM + 4× mirror aliases,
//!   Boot ROM `0x0000_0000..0x0020_0000` read-only when G1 drive DMA is idle,
//!   or optional read-only linear VRAM views) directly onto borrowed byte
//!   slices (`&[u8]` / `&mut [u8]`) or [`top_state::MemBlock`] backing stores
//!   using a 512-entry 1 MiB coarse directory (`O(1)` lookup, zero trait
//!   dispatch / area decode / MMIO overhead).
//! - **Main RAM ([`FastMemTable::main_ram`]):** the same region with one
//!   comparison in place of the directory. Boards try it first. A test compares
//!   it with [`FastMemTable::lookup`] all over the address space.
//! - **Strict non-RAM / MMIO boundary:** Any address outside a mapped
//!   side-effect-free region — and any write to a [`FastRegionKind::ReadOnly`]
//!   region — returns `None` / `false` so execution routes cleanly through the
//!   slow [`External`] bus and triggers `BlockExit::DeviceSync` per
//!   [`crate::play::CodeMemoryPolicy`].
//! - **Fast Store Queue bursts (`0xE000_0000..=0xE3FF_FFFF`):** `PREF @Rn`
//!   bursts targeting mapped read-write RAM execute as a single 32-byte
//!   [`FastMemoryBus::fast_write_burst`] copy while preserving `QACR0`/`QACR1`,
//!   `MMUCR.SQMD`, privilege, MMU translation, cycle cost, and surgical
//!   code-page invalidation; non-RAM targets (PVR2 TA FIFO `0x1000_0000`, YUV,
//!   VRAM) forward cleanly through [`External::write_burst`].
//! - **Code-page presence bitmap ([`CodePageBitmap`]):** Tracks which 1 KiB
//!   canonical physical pages currently hold compiled blocks, and which
//!   instruction words of those pages the blocks were made from. A data write to
//!   a page without code skips `CodePageTracker::invalidate_write` in one
//!   bit-test. A write next to code, such as a variable or a stack in the same
//!   page, skips it after a second look. A write to a compiled word (including
//!   mirror aliases) always invalidates the page.
//! - **Operand-cache coherence:** On-chip OC-RAM (`0x7C00_0000..=0x7FFF_FFFF`
//!   with `CCR.OCE && CCR.ORA`) and P4 cache/TLB arrays (`0xF0..=0xFF`) are
//!   resolved before external memory in [`crate::chip`], so this fast path
//!   never bypasses operand-cache RAM or `CCR` state.
//! - **Master off-switch:** [`FastMemoryConfig::disabled`] routes every access
//!   and Store Queue burst through the slow [`External`] bus.
//!
//! # Savestate and determinism invariants (ADR-0095 §3.4)
//!
//! Every type in this module is transient runtime state outside `top-state`
//! layouts and `schemas/*.lock`. Zero `unsafe` code, `#![no_std]`.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–4
//! - `docs/process/FAST-PATHS.md`
//! - `crates/top-sh7750/src/chip.rs` (`External`, `Inside`, `Sh7750::step`)
//! - `crates/top-sh7750/src/cache.rs` (`Cache::ram_offset`, `CCR`)
//! - `crates/top-sh7750/src/peripherals.rs` (`StoreQueues`, `store_queue_target`)

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use top_state::MemBlock;

use crate::chip::{BURST, External, Owed};
use crate::peripherals::EXTERNAL_MASK;
use crate::play::{PAGE_SHIFT, PAGE_SIZE};

/// Maximum number of physical fast regions registered in a [`FastMemTable`] or
/// [`FastRamMap`].
pub const MAX_FAST_REGIONS: usize = 8;

/// Coarse page shift for [`FastMemTable`]'s 512-entry 29-bit physical page
/// directory (`1 << 20 = 1 MiB`, covering `512 MiB` in `512` bytes).
pub const FAST_PAGE_SHIFT: u32 = 20;

/// Number of 1 MiB slots in the 29-bit SH-4 physical address space.
pub const FAST_PAGE_COUNT: usize = 1 << (29 - FAST_PAGE_SHIFT);

/// Directory sentinel: route cleanly to the slow [`External`] bus.
const SLOW_SLOT: u8 = 0xFF;

/// Directory sentinel: multiple sub-1 MiB regions share this 1 MiB bucket;
/// scan `regions[..count]`.
const SUB_MB_SLOT: u8 = 0xFE;

/// Total number of 1 KiB physical code pages in the 29-bit SH-4 external
/// address space (`512 MiB / 1 KiB = 524_288` pages).
pub const PHYSICAL_CODE_PAGES: usize = 1 << (29 - PAGE_SHIFT as u32);

/// Number of `u64` words in [`CodePageBitmap`] (`524_288 / 64 = 8_192`, 64 KiB).
const BITMAP_WORDS: usize = PHYSICAL_CODE_PAGES / 64;

/// Runtime configuration for the direct-RAM and Store Queue fast memory path
/// (transient, never serialised).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent switches.
pub struct FastMemoryConfig {
    /// Master off-switch for direct-RAM fast memory access
    /// (`FAST-PATHS.md` rule 4). When `false`, every read, write, fetch, and
    /// Store Queue burst routes through the slow [`External`] bus.
    pub enabled: bool,
    /// Enables direct 32-byte RAM burst copies for `PREF @Rn` Store Queue
    /// flushes (`0xE000_0000..=0xE3FF_FFFF`) when [`Self::enabled`] is also
    /// `true`.
    pub fast_store_queues: bool,
    /// Enables the 1-bit-per-code-page [`CodePageBitmap`] pre-filter so writes
    /// to non-code RAM pages skip `CodePageTracker` work in O(1).
    pub use_code_page_bitmap: bool,
    /// Runs a load or store that stays in plain memory without the record of
    /// side effects, when [`Self::enabled`] is also `true`.
    pub plain_memory: bool,
}

impl FastMemoryConfig {
    /// Default enabled configuration (direct RAM, fast Store Queue bursts, and
    /// code-page presence bitmap all active).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            fast_store_queues: true,
            use_code_page_bitmap: true,
            plain_memory: true,
        }
    }

    /// Master off-switch: disables direct RAM, fast Store Queue bursts, and
    /// bitmap filtering so all memory traffic runs on the slow [`External`]
    /// bus (`FAST-PATHS.md` rule 4).
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            fast_store_queues: false,
            use_code_page_bitmap: false,
            plain_memory: false,
        }
    }

    /// Enables or disables direct-RAM Store Queue 32-byte bursts.
    #[must_use]
    pub const fn with_fast_store_queues(mut self, allow: bool) -> Self {
        self.fast_store_queues = allow;
        self
    }

    /// Enables or disables the code-page presence bitmap pre-filter.
    #[must_use]
    pub const fn with_code_page_bitmap(mut self, allow: bool) -> Self {
        self.use_code_page_bitmap = allow;
        self
    }

    /// Enables or disables the short path for plain memory.
    #[must_use]
    pub const fn with_plain_memory(mut self, allow: bool) -> Self {
        self.plain_memory = allow;
        self
    }
}

impl Default for FastMemoryConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Transient telemetry counters for the fast memory and Store Queue paths
/// (never serialised).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FastMemoryStats {
    /// Data loads served directly from fast RAM/ROM without slow-bus dispatch.
    pub fast_reads: u64,
    /// Data stores served directly into fast RAM without slow-bus dispatch.
    pub fast_writes: u64,
    /// Instruction words fetched directly from fast RAM/ROM during block
    /// compilation or passive idle inspection.
    pub fast_fetches: u64,
    /// External data accesses routed to the slow [`External`] bus (MMIO,
    /// hardware registers, unmapped space, read-only writes, or fast memory
    /// disabled).
    pub slow_fallbacks: u64,
    /// `PREF @Rn` 32-byte Store Queue bursts copied directly into fast RAM.
    pub sq_fast_ram_bursts: u64,
    /// `PREF @Rn` 32-byte Store Queue bursts forwarded through
    /// [`External::write_burst`] (e.g. Area 4 TA FIFO, YUV, VRAM, or disabled).
    pub sq_slow_bursts: u64,
    /// Data writes that touched no compiled instruction word and were skipped
    /// by [`CodePageBitmap`].
    pub bitmap_skipped_invalidations: u64,
    /// Data writes that matched [`CodePageBitmap`] and triggered surgical
    /// `CodePageTracker` invalidation.
    pub bitmap_triggered_invalidations: u64,
}

impl FastMemoryStats {
    /// Counts accesses to plain memory. `skipped` of the writes touched no
    /// compiled instruction word.
    pub(super) const fn add_plain(&mut self, reads: u64, writes: u64, skipped: u64) {
        self.fast_reads = self.fast_reads.saturating_add(reads);
        self.fast_writes = self.fast_writes.saturating_add(writes);
        self.bitmap_skipped_invalidations =
            self.bitmap_skipped_invalidations.saturating_add(skipped);
    }
}

/// Access permissions of a registered fast physical memory window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FastRegionKind {
    /// Side-effect-free RAM supporting direct reads and writes.
    ReadWrite,
    /// Side-effect-free ROM or linear read-only view; writes always route to
    /// the slow [`External`] bus.
    ReadOnly,
}

/// Validation errors when registering a region in [`FastMemTable`] or
/// [`FastRamMap`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FastMemError {
    /// Region table is full (`MAX_FAST_REGIONS` already registered).
    TableFull,
    /// Physical range is empty, outside the 29-bit external space, or targets
    /// Area 7 (`0x1C00_0000..0x2000_0000`).
    InvalidRange,
    /// Backing store is empty or shorter than an unmirrored window, or a
    /// mirrored window has a non-power-of-two backing length.
    InvalidBacking,
    /// Physical range overlaps an already registered fast region.
    Overlap,
}

impl fmt::Display for FastMemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TableFull => f.write_str("fast memory region table is full"),
            Self::InvalidRange => f.write_str("invalid 29-bit physical range for fast region"),
            Self::InvalidBacking => f.write_str("invalid backing length for fast region"),
            Self::Overlap => f.write_str("fast memory region overlaps an existing region"),
        }
    }
}

/// Pure, lifetime-free metadata describing one mapped 29-bit physical window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FastRegionDesc {
    /// Caller-assigned backing slot identifier (`0..MAX_FAST_REGIONS`).
    pub slot: u8,
    /// Read-write vs read-only permissions.
    pub kind: FastRegionKind,
    /// Inclusive 29-bit physical start address.
    pub phys_start: u32,
    /// Exclusive 29-bit physical end address.
    pub phys_end: u32,
    /// Backing store byte length.
    pub backing_len: u32,
    /// Bitmask applied to `phys - phys_start` (`backing_len - 1` for
    /// power-of-two mirrored windows; `u32::MAX` for unmirrored slices).
    pub mirror_mask: u32,
    /// `true` if instruction fetches from this region are allowed.
    pub executable: bool,
    /// `true` when `phys_start` and `phys_end` are 1 MiB-aligned and this
    /// descriptor exclusively owns all its 1 MiB directory entries.
    pub exact_mb: bool,
}

impl FastRegionDesc {
    const EMPTY: Self = Self {
        slot: 0,
        kind: FastRegionKind::ReadOnly,
        phys_start: 0,
        phys_end: 0,
        backing_len: 0,
        mirror_mask: 0,
        executable: false,
        exact_mb: false,
    };

    /// Computes the backing byte offset for a physical address inside this
    /// region.
    #[inline]
    #[must_use]
    pub const fn offset(self, phys: u32) -> usize {
        ((phys - self.phys_start) & self.mirror_mask) as usize
    }

    /// Canonicalises a mirrored physical address inside this region back to
    /// its first mirror (`phys_start + offset`).
    #[inline]
    #[must_use]
    pub const fn canonical_phys(self, phys: u32) -> u32 {
        self.phys_start + ((phys - self.phys_start) & self.mirror_mask)
    }
}

/// Result of a fast-path [`FastMemTable::lookup`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FastLookup {
    /// Backing slot identifier registered on the matching [`FastRegionDesc`].
    pub slot: u8,
    /// Read-write vs read-only permissions.
    pub kind: FastRegionKind,
    /// Byte offset inside the backing store.
    pub offset: usize,
    /// Backing store length in bytes.
    pub backing_len: usize,
    /// Whether this region is executable.
    pub executable: bool,
}

/// Lifetime-free, `O(1)` 512-entry 1 MiB physical page table mapping
/// side-effect-free 29-bit RAM/ROM windows onto backing slots.
///
/// Boards with borrow-split memories (such as `top-machine-dc::Console`) keep a
/// reusable [`FastMemTable`] and index directly into their backing slices or
/// [`MemBlock`]s without any per-access trait dispatch or area decode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FastMemTable {
    page_table: [u8; FAST_PAGE_COUNT],
    regions: [FastRegionDesc; MAX_FAST_REGIONS],
    count: usize,
    main: MainWindow,
}

/// The window of main RAM in a [`FastMemTable`]. Nothing is in an empty one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct MainWindow {
    start: u32,
    len: u32,
    mask: u32,
}

impl FastMemTable {
    /// Creates an empty table where every physical address routes to the slow
    /// [`External`] bus.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            page_table: [SLOW_SLOT; FAST_PAGE_COUNT],
            regions: [FastRegionDesc::EMPTY; MAX_FAST_REGIONS],
            count: 0,
            main: MainWindow {
                start: 0,
                len: 0,
                mask: 0,
            },
        }
    }

    /// Number of registered fast regions.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns `true` if no fast regions are registered.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the active region descriptors.
    #[must_use]
    pub fn regions(&self) -> &[FastRegionDesc] {
        &self.regions[..self.count]
    }

    /// Registers a 29-bit physical window `[phys_start, phys_end)` backed by a
    /// store of `backing_len` bytes under `slot`.
    ///
    /// When `phys_end - phys_start > backing_len` (mirroring, e.g. Dreamcast
    /// Area 3 `0x0C00_0000..0x1000_0000` backed by 16 MiB RAM), `backing_len`
    /// must be a power of two and offsets wrap via `offset & (backing_len - 1)`.
    ///
    /// # Errors
    /// Returns [`FastMemError`] if the table is full, the range touches Area 7
    /// or exceeds 29 bits, the backing length is invalid, or the range
    /// overlaps an existing region.
    pub fn register(
        &mut self,
        slot: u8,
        kind: FastRegionKind,
        phys_start: u32,
        phys_end: u32,
        backing_len: u32,
        executable: bool,
    ) -> Result<usize, FastMemError> {
        const AREA7_START: u32 = 0x1C00_0000;
        if self.count >= MAX_FAST_REGIONS {
            return Err(FastMemError::TableFull);
        }
        // Area 7 (`0x1C00_0000..0x2000_0000`) is SH-4 internal register space
        // and must never be registered as fast external RAM.
        if phys_start >= phys_end || phys_end > AREA7_START {
            return Err(FastMemError::InvalidRange);
        }
        let window_len = phys_end - phys_start;
        if backing_len == 0 {
            return Err(FastMemError::InvalidBacking);
        }
        let mirror_mask = if window_len > backing_len {
            if !backing_len.is_power_of_two() || window_len % backing_len != 0 {
                return Err(FastMemError::InvalidBacking);
            }
            backing_len - 1
        } else if backing_len >= window_len {
            if backing_len.is_power_of_two() {
                backing_len - 1
            } else {
                u32::MAX
            }
        } else {
            return Err(FastMemError::InvalidBacking);
        };

        for existing in &self.regions[..self.count] {
            if phys_start < existing.phys_end && phys_end > existing.phys_start {
                return Err(FastMemError::Overlap);
            }
        }

        let mb_mask = (1_u32 << FAST_PAGE_SHIFT) - 1;
        let first_mb = (phys_start >> FAST_PAGE_SHIFT) as usize;
        let last_mb = ((phys_end - 1) >> FAST_PAGE_SHIFT) as usize;
        let mut exact_mb = (phys_start & mb_mask == 0) && (phys_end & mb_mask == 0);
        if exact_mb {
            for entry in &self.page_table[first_mb..=last_mb] {
                if *entry != SLOW_SLOT {
                    exact_mb = false;
                    break;
                }
            }
        }

        let index = self.count;
        self.regions[index] = FastRegionDesc {
            slot,
            kind,
            phys_start,
            phys_end,
            backing_len,
            mirror_mask,
            executable,
            exact_mb,
        };
        self.count += 1;
        // An access that leaves such a window also leaves its store.
        if kind == FastRegionKind::ReadWrite && self.main.len == 0 && window_len >= backing_len {
            self.main = MainWindow {
                start: phys_start,
                len: window_len,
                mask: mirror_mask,
            };
        }

        #[allow(clippy::cast_possible_truncation)]
        let index_u8 = index as u8;
        for entry in &mut self.page_table[first_mb..=last_mb] {
            if *entry == SLOW_SLOT {
                *entry = index_u8;
            } else {
                // Two sub-1 MiB regions share this 1 MiB bucket.
                if usize::from(*entry) < self.count {
                    self.regions[usize::from(*entry)].exact_mb = false;
                }
                self.regions[index].exact_mb = false;
                *entry = SUB_MB_SLOT;
            }
        }

        Ok(index)
    }

    /// O(1) width-aware lookup of 29-bit physical access `[phys, phys + width)`
    /// in the fast page table.
    ///
    /// Returns `None` if `width == 0`, if any byte of `[phys, phys + width)`
    /// falls outside the registered `[phys_start, phys_end)` window, if the
    /// access crosses the backing-store end (e.g. an unaligned mirror-boundary
    /// access), or for MMIO, hardware registers, unmapped windows, and Area 7.
    #[inline]
    #[must_use]
    pub fn lookup(&self, phys: u32, width: u32) -> Option<FastLookup> {
        if width == 0 {
            return None;
        }
        let phys = phys & EXTERNAL_MASK;
        let access_end = phys.checked_add(width)?;
        let entry = self.page_table[(phys >> FAST_PAGE_SHIFT) as usize];
        if entry == SLOW_SLOT {
            return None;
        }
        if entry != SUB_MB_SLOT {
            let desc = self.regions[usize::from(entry)];
            return Self::match_desc(desc, phys, access_end, width);
        }
        self.lookup_sub_mb(phys, access_end, width)
    }

    /// The offset of `phys` in main RAM, which is the first read-write region
    /// that is no longer than its window. `None` for every other address.
    ///
    /// Most accesses of a program go there, so this is one comparison. It gives
    /// what [`Self::lookup`] gives, except that an access can still leave the
    /// end of the store. The caller checks that, as it takes the bytes.
    #[inline]
    #[must_use]
    pub const fn main_ram(&self, phys: u32) -> Option<usize> {
        let at = (phys & EXTERNAL_MASK).wrapping_sub(self.main.start);
        if at < self.main.len {
            Some((at & self.main.mask) as usize)
        } else {
            None
        }
    }

    #[inline]
    fn match_desc(
        desc: FastRegionDesc,
        phys: u32,
        access_end: u32,
        width: u32,
    ) -> Option<FastLookup> {
        if phys < desc.phys_start || access_end > desc.phys_end {
            return None;
        }
        let offset = desc.offset(phys);
        let backing_len = desc.backing_len as usize;
        if offset.checked_add(width as usize)? > backing_len {
            return None;
        }
        Some(FastLookup {
            slot: desc.slot,
            kind: desc.kind,
            offset,
            backing_len,
            executable: desc.executable,
        })
    }

    #[cold]
    fn lookup_sub_mb(&self, phys: u32, access_end: u32, width: u32) -> Option<FastLookup> {
        for &desc in &self.regions[..self.count] {
            if let Some(hit) = Self::match_desc(desc, phys, access_end, width) {
                return Some(hit);
            }
        }
        None
    }

    /// Canonicalises `phys` to its primary mirror address if it falls inside a
    /// registered fast region, or returns `phys & EXTERNAL_MASK` otherwise.
    #[inline]
    #[must_use]
    pub fn canonical_phys(&self, phys: u32) -> u32 {
        let phys = phys & EXTERNAL_MASK;
        let entry = self.page_table[(phys >> FAST_PAGE_SHIFT) as usize];
        if entry == SLOW_SLOT {
            return phys;
        }
        if entry != SUB_MB_SLOT {
            let desc = self.regions[usize::from(entry)];
            if desc.exact_mb || (phys >= desc.phys_start && phys < desc.phys_end) {
                return desc.canonical_phys(phys);
            }
            return phys;
        }
        for desc in &self.regions[..self.count] {
            if phys >= desc.phys_start && phys < desc.phys_end {
                return desc.canonical_phys(phys);
            }
        }
        phys
    }
}

impl Default for FastMemTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Borrowed backing storage for one region in [`FastRamMap`].
pub enum FastRegion<'a> {
    /// Borrowed read-only byte slice (e.g. Boot ROM or linear read-only VRAM).
    ReadOnly(&'a [u8]),
    /// Borrowed read-write byte slice (flat RAM buffer).
    ReadWrite(&'a mut [u8]),
    /// Borrowed read-write [`MemBlock`] (preserves ADR-0071 4 KiB savestate
    /// dirty-page stamps on writes while reading directly from `bytes()`).
    MemBlock(&'a mut MemBlock),
}

impl FastRegion<'_> {
    #[inline]
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::ReadOnly(s) => s,
            Self::ReadWrite(s) => s,
            Self::MemBlock(b) => b.bytes(),
        }
    }

    #[inline]
    fn write_bytes(&mut self, offset: usize, src: &[u8]) -> bool {
        match self {
            Self::ReadOnly(_) => false,
            Self::ReadWrite(s) => {
                let Some(end) = offset.checked_add(src.len()) else {
                    return false;
                };
                if let Some(dst) = s.get_mut(offset..end) {
                    dst.copy_from_slice(src);
                    true
                } else {
                    false
                }
            }
            Self::MemBlock(b) => b.write(offset, src),
        }
    }
}

/// Safe, `#![no_std]` borrowed fast-RAM map joining a [`FastMemTable`] with
/// borrowed RAM/ROM byte slices (`&[u8]` / `&mut [u8]`) or [`MemBlock`]s.
///
/// Reads and writes inside mapped regions bypass trait dispatch, area decode,
/// and MMIO plumbing completely. Unmapped regions, hardware registers, and
/// writes to read-only windows return `None` / `false` so execution falls back
/// cleanly to the slow [`External`] bus.
pub struct FastRamMap<'a> {
    table: FastMemTable,
    slots: [Option<FastRegion<'a>>; MAX_FAST_REGIONS],
}

impl<'a> FastRamMap<'a> {
    /// Creates an empty map (every access falls back to slow [`External`]).
    #[must_use]
    pub fn new() -> Self {
        Self {
            table: FastMemTable::new(),
            slots: [const { None }; MAX_FAST_REGIONS],
        }
    }

    /// Borrows the underlying [`FastMemTable`].
    #[must_use]
    pub const fn table(&self) -> &FastMemTable {
        &self.table
    }

    /// Maps a read-write RAM byte slice over `[phys_start, phys_end)`.
    ///
    /// # Errors
    /// Propagates [`FastMemError`] on invalid/overlapping ranges or invalid
    /// mirror lengths.
    pub fn map_ram_slice(
        &mut self,
        phys_start: u32,
        phys_end: u32,
        slice: &'a mut [u8],
        executable: bool,
    ) -> Result<u8, FastMemError> {
        let len = u32::try_from(slice.len()).map_err(|_| FastMemError::InvalidBacking)?;
        #[allow(clippy::cast_possible_truncation)]
        let slot = self.table.len() as u8;
        let idx = self.table.register(
            slot,
            FastRegionKind::ReadWrite,
            phys_start,
            phys_end,
            len,
            executable,
        )?;
        self.slots[idx] = Some(FastRegion::ReadWrite(slice));
        Ok(slot)
    }

    /// Maps a read-only ROM or side-effect-free read-only memory slice over
    /// `[phys_start, phys_end)`.
    ///
    /// # Errors
    /// Propagates [`FastMemError`] on invalid/overlapping ranges or invalid
    /// mirror lengths.
    pub fn map_rom_slice(
        &mut self,
        phys_start: u32,
        phys_end: u32,
        slice: &'a [u8],
        executable: bool,
    ) -> Result<u8, FastMemError> {
        let len = u32::try_from(slice.len()).map_err(|_| FastMemError::InvalidBacking)?;
        #[allow(clippy::cast_possible_truncation)]
        let slot = self.table.len() as u8;
        let idx = self.table.register(
            slot,
            FastRegionKind::ReadOnly,
            phys_start,
            phys_end,
            len,
            executable,
        )?;
        self.slots[idx] = Some(FastRegion::ReadOnly(slice));
        Ok(slot)
    }

    /// Maps a read-write [`MemBlock`] over `[phys_start, phys_end)`.
    ///
    /// # Errors
    /// Propagates [`FastMemError`] on invalid/overlapping ranges or invalid
    /// mirror lengths.
    pub fn map_ram_block(
        &mut self,
        phys_start: u32,
        phys_end: u32,
        block: &'a mut MemBlock,
        executable: bool,
    ) -> Result<u8, FastMemError> {
        let len = u32::try_from(block.len()).map_err(|_| FastMemError::InvalidBacking)?;
        #[allow(clippy::cast_possible_truncation)]
        let slot = self.table.len() as u8;
        let idx = self.table.register(
            slot,
            FastRegionKind::ReadWrite,
            phys_start,
            phys_end,
            len,
            executable,
        )?;
        self.slots[idx] = Some(FastRegion::MemBlock(block));
        Ok(slot)
    }

    /// Maps a read-only view of a [`MemBlock`] over `[phys_start, phys_end)`.
    ///
    /// # Errors
    /// Propagates [`FastMemError`] on invalid/overlapping ranges or invalid
    /// mirror lengths.
    pub fn map_readonly_block(
        &mut self,
        phys_start: u32,
        phys_end: u32,
        block: &'a MemBlock,
        executable: bool,
    ) -> Result<u8, FastMemError> {
        self.map_rom_slice(phys_start, phys_end, block.bytes(), executable)
    }

    /// Direct 8-bit little-endian read from a mapped region.
    #[inline]
    #[must_use]
    pub fn read8(&self, phys: u32) -> Option<u8> {
        let hit = self.table.lookup(phys, 1)?;
        let region = self.slots[usize::from(hit.slot)].as_ref()?;
        region.as_bytes().get(hit.offset).copied()
    }

    /// Direct 16-bit little-endian read from a mapped region.
    #[inline]
    #[must_use]
    pub fn read16(&self, phys: u32) -> Option<u16> {
        let hit = self.table.lookup(phys, 2)?;
        let region = self.slots[usize::from(hit.slot)].as_ref()?;
        let bytes = region.as_bytes().get(hit.offset..hit.offset + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    /// Direct 32-bit little-endian read from a mapped region.
    #[inline]
    #[must_use]
    pub fn read32(&self, phys: u32) -> Option<u32> {
        let hit = self.table.lookup(phys, 4)?;
        let region = self.slots[usize::from(hit.slot)].as_ref()?;
        let bytes = region.as_bytes().get(hit.offset..hit.offset + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Direct SH-4 64-bit quadword read (`FMOV.D` with `FPSCR.SZ = 1`): low
    /// address holds the high 32-bit word (`FR(2n)`), high address holds the
    /// low 32-bit word (`FR(2n+1)`), matching [`crate::chip::Sh7750`] exactly.
    #[inline]
    #[must_use]
    pub fn read64(&self, phys: u32) -> Option<u64> {
        let hit = self.table.lookup(phys, 8)?;
        let region = self.slots[usize::from(hit.slot)].as_ref()?;
        let bytes = region.as_bytes().get(hit.offset..hit.offset + 8)?;
        let high = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let low = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        Some((u64::from(high) << 32) | u64::from(low))
    }

    /// Direct 16-bit instruction fetch from a mapped executable region.
    #[inline]
    #[must_use]
    pub fn fetch16(&self, phys: u32) -> Option<u16> {
        let hit = self.table.lookup(phys, 2)?;
        if !hit.executable {
            return None;
        }
        let region = self.slots[usize::from(hit.slot)].as_ref()?;
        let bytes = region.as_bytes().get(hit.offset..hit.offset + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    /// Direct 32-byte burst read from a mapped region.
    #[inline]
    #[must_use]
    pub fn read_burst(&self, phys: u32) -> Option<[u8; BURST]> {
        #[allow(clippy::cast_possible_truncation)]
        let hit = self.table.lookup(phys, BURST as u32)?;
        let region = self.slots[usize::from(hit.slot)].as_ref()?;
        let bytes = region.as_bytes().get(hit.offset..hit.offset + BURST)?;
        let mut out = [0_u8; BURST];
        out.copy_from_slice(bytes);
        Some(out)
    }

    /// Direct 8-bit write to a mapped read-write region. Returns `false` for
    /// unmapped or read-only regions.
    #[inline]
    pub fn write8(&mut self, phys: u32, value: u8) -> bool {
        let Some(hit) = self.table.lookup(phys, 1) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite {
            return false;
        }
        match self.slots[usize::from(hit.slot)].as_mut() {
            Some(region) => region.write_bytes(hit.offset, &[value]),
            None => false,
        }
    }

    /// Direct 16-bit little-endian write to a mapped read-write region.
    #[inline]
    pub fn write16(&mut self, phys: u32, value: u16) -> bool {
        let Some(hit) = self.table.lookup(phys, 2) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite {
            return false;
        }
        match self.slots[usize::from(hit.slot)].as_mut() {
            Some(region) => region.write_bytes(hit.offset, &value.to_le_bytes()),
            None => false,
        }
    }

    /// Direct 32-bit little-endian write to a mapped read-write region.
    #[inline]
    pub fn write32(&mut self, phys: u32, value: u32) -> bool {
        let Some(hit) = self.table.lookup(phys, 4) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite {
            return false;
        }
        match self.slots[usize::from(hit.slot)].as_mut() {
            Some(region) => region.write_bytes(hit.offset, &value.to_le_bytes()),
            None => false,
        }
    }

    /// Direct SH-4 64-bit quadword write (`FMOV.D` with `FPSCR.SZ = 1`): high
    /// 32 bits go to `phys`, low 32 bits go to `phys + 4`, matching
    /// [`crate::chip::Sh7750`] exactly.
    #[inline]
    pub fn write64(&mut self, phys: u32, value: u64) -> bool {
        let Some(hit) = self.table.lookup(phys, 8) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite {
            return false;
        }
        #[allow(clippy::cast_possible_truncation)]
        let high = (value >> 32) as u32;
        #[allow(clippy::cast_possible_truncation)]
        let low = value as u32;
        let mut buf = [0_u8; 8];
        buf[..4].copy_from_slice(&high.to_le_bytes());
        buf[4..].copy_from_slice(&low.to_le_bytes());
        match self.slots[usize::from(hit.slot)].as_mut() {
            Some(region) => region.write_bytes(hit.offset, &buf),
            None => false,
        }
    }

    /// Direct 32-byte Store Queue burst copy into a mapped read-write region.
    ///
    /// Returns `false` for non-RAM targets (e.g. Area 4 TA FIFO `0x1000_0000`,
    /// VRAM, MMIO, or read-only regions) so the caller forwards cleanly to
    /// [`External::write_burst`].
    #[inline]
    pub fn write_burst(&mut self, phys: u32, data: &[u8; BURST]) -> bool {
        #[allow(clippy::cast_possible_truncation)]
        let Some(hit) = self.table.lookup(phys, BURST as u32) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite {
            return false;
        }
        match self.slots[usize::from(hit.slot)].as_mut() {
            Some(region) => region.write_bytes(hit.offset, data),
            None => false,
        }
    }
}

impl Default for FastRamMap<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// Extension of [`External`] supplying direct fast-path RAM/ROM access and
/// direct 32-byte Store Queue RAM bursts for [`crate::play::Sh4BlockExecutor`].
///
/// Every method defaults to `None` / `false` (routing cleanly to the slow
/// [`External`] bus). Implementors MUST return `Some` / `true` ONLY for
/// side-effect-free RAM/ROM hits that cannot alter device state or require
/// `BlockExit::DeviceSync`.
pub trait FastMemoryBus: External {
    #[inline]
    fn fast_read8(&self, _phys: u32) -> Option<u8> {
        None
    }
    #[inline]
    fn fast_read16(&self, _phys: u32) -> Option<u16> {
        None
    }
    #[inline]
    fn fast_read32(&self, _phys: u32) -> Option<u32> {
        None
    }
    /// SH-4 quadword read: high 32 bits from `phys`, low 32 bits from
    /// `phys + 4`.
    #[inline]
    fn fast_read64(&self, _phys: u32) -> Option<u64> {
        None
    }
    /// Side-effect-free 16-bit instruction fetch from a fast executable region.
    #[inline]
    fn fast_fetch16(&self, _phys: u32) -> Option<u16> {
        None
    }
    #[inline]
    fn fast_write8(&mut self, _phys: u32, _value: u8) -> bool {
        false
    }
    #[inline]
    fn fast_write16(&mut self, _phys: u32, _value: u16) -> bool {
        false
    }
    #[inline]
    fn fast_write32(&mut self, _phys: u32, _value: u32) -> bool {
        false
    }
    /// SH-4 quadword write: high 32 bits to `phys`, low 32 bits to `phys + 4`.
    #[inline]
    fn fast_write64(&mut self, _phys: u32, _value: u64) -> bool {
        false
    }
    /// Direct 32-byte Store Queue burst copy into fast RAM. Returns `false`
    /// for non-RAM destinations (TA FIFO, YUV, VRAM, MMIO) so execution
    /// forwards cleanly through [`External::write_burst`].
    #[inline]
    fn fast_write_burst(&mut self, _phys: u32, _data: &[u8; BURST]) -> bool {
        false
    }
    /// Notifies a part-level machine bus (such as `top-machine-dc`) of the
    /// instruction-part offset (`1` for a normal instruction's first data
    /// access, `2` for a delay-slot instruction's first data access, etc.).
    /// Step-level callers ignore this (no-op default).
    #[inline]
    fn set_access_part_offset(&mut self, _part_cycles: u64) {}
    /// Whether the board must act before another block runs. It ends a run of
    /// linked blocks ([`crate::play::Sh4FastBlockExecutor::linked`]). An access
    /// that [`crate::play::CodeMemoryPolicy`] calls a device ends the run without
    /// this. So it is for a board that can get work from any other access.
    #[inline]
    fn needs_board(&self) -> bool {
        false
    }
}

/// Zero-overhead adapter giving any plain [`External`] bus a no-op
/// [`FastMemoryBus`] implementation (routes everything through the slow bus).
pub struct SlowOnlyBus<'a, E: External + ?Sized>(pub &'a mut E);

impl<E: External + ?Sized> External for SlowOnlyBus<'_, E> {
    fn read8(&mut self, address: u32) -> u8 {
        self.0.read8(address)
    }
    fn read16(&mut self, address: u32) -> u16 {
        self.0.read16(address)
    }
    fn fetch16(&mut self, address: u32) -> u16 {
        self.0.fetch16(address)
    }
    fn fetch_cached16(&mut self, address: u32) -> u16 {
        self.0.fetch_cached16(address)
    }
    fn read_cached8(&mut self, address: u32) -> u8 {
        self.0.read_cached8(address)
    }
    fn read_cached16(&mut self, address: u32) -> u16 {
        self.0.read_cached16(address)
    }
    fn read_cached32(&mut self, address: u32) -> u32 {
        self.0.read_cached32(address)
    }
    fn peek16(&self, address: u32) -> Option<u16> {
        self.0.peek16(address)
    }
    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.0.set_block_cycle_offset(cycles);
    }
    fn read32(&mut self, address: u32) -> u32 {
        self.0.read32(address)
    }
    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.0.read_burst(address)
    }
    fn write8(&mut self, address: u32, value: u8) {
        self.0.write8(address, value);
    }
    fn write16(&mut self, address: u32, value: u16) {
        self.0.write16(address, value);
    }
    fn write32(&mut self, address: u32, value: u32) {
        self.0.write32(address, value);
    }
    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.0.write_burst(address, data);
    }
    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.0.device_write(channel, data);
    }
    fn device_read(&mut self, channel: usize, data: &mut [u8]) {
        self.0.device_read(channel, data);
    }
    fn scif_sent(&mut self, byte: u8) {
        self.0.scif_sent(byte);
    }
    fn sci_sent(&mut self, byte: u8, multiprocessor: bool) {
        self.0.sci_sent(byte, multiprocessor);
    }
    fn owed(&mut self) -> Owed {
        self.0.owed()
    }
}

impl<E: External + ?Sized> FastMemoryBus for SlowOnlyBus<'_, E> {}

/// Pairs a borrowed [`FastRamMap`] with a slow [`External`] bus for MMIO,
/// hardware registers, unmapped space, and non-RAM Store Queue bursts.
pub struct FastBusBridge<'a, E: External + ?Sized> {
    pub fast: FastRamMap<'a>,
    pub slow: &'a mut E,
}

impl<'a, E: External + ?Sized> FastBusBridge<'a, E> {
    /// Creates a new bridge combining direct RAM/ROM slices in `fast` with
    /// slow-path fallback `slow`.
    #[must_use]
    pub fn new(fast: FastRamMap<'a>, slow: &'a mut E) -> Self {
        Self { fast, slow }
    }
}

impl<E: External + ?Sized> External for FastBusBridge<'_, E> {
    fn read8(&mut self, address: u32) -> u8 {
        if let Some(v) = self.fast.read8(address) {
            v
        } else {
            self.slow.read8(address)
        }
    }

    fn read16(&mut self, address: u32) -> u16 {
        if let Some(v) = self.fast.read16(address) {
            v
        } else {
            self.slow.read16(address)
        }
    }

    fn fetch16(&mut self, address: u32) -> u16 {
        if let Some(v) = self.fast.fetch16(address) {
            v
        } else {
            self.slow.fetch16(address)
        }
    }

    fn fetch_cached16(&mut self, address: u32) -> u16 {
        if let Some(v) = self.fast.fetch16(address) {
            v
        } else {
            self.slow.fetch_cached16(address)
        }
    }

    fn read_cached8(&mut self, address: u32) -> u8 {
        if let Some(v) = self.fast.read8(address) {
            v
        } else {
            self.slow.read_cached8(address)
        }
    }

    fn read_cached16(&mut self, address: u32) -> u16 {
        if let Some(v) = self.fast.read16(address) {
            v
        } else {
            self.slow.read_cached16(address)
        }
    }

    fn read_cached32(&mut self, address: u32) -> u32 {
        if let Some(v) = self.fast.read32(address) {
            v
        } else {
            self.slow.read_cached32(address)
        }
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        self.fast
            .read16(address)
            .or_else(|| self.slow.peek16(address))
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.slow.set_block_cycle_offset(cycles);
    }

    fn read32(&mut self, address: u32) -> u32 {
        if let Some(v) = self.fast.read32(address) {
            v
        } else {
            self.slow.read32(address)
        }
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        if let Some(b) = self.fast.read_burst(address) {
            b
        } else {
            self.slow.read_burst(address)
        }
    }

    fn write8(&mut self, address: u32, value: u8) {
        if !self.fast.write8(address, value) {
            self.slow.write8(address, value);
        }
    }

    fn write16(&mut self, address: u32, value: u16) {
        if !self.fast.write16(address, value) {
            self.slow.write16(address, value);
        }
    }

    fn write32(&mut self, address: u32, value: u32) {
        if !self.fast.write32(address, value) {
            self.slow.write32(address, value);
        }
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        if !self.fast.write_burst(address, data) {
            self.slow.write_burst(address, data);
        }
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.slow.device_write(channel, data);
    }

    fn device_read(&mut self, channel: usize, data: &mut [u8]) {
        self.slow.device_read(channel, data);
    }

    fn scif_sent(&mut self, byte: u8) {
        self.slow.scif_sent(byte);
    }

    fn sci_sent(&mut self, byte: u8, multiprocessor: bool) {
        self.slow.sci_sent(byte, multiprocessor);
    }

    fn owed(&mut self) -> Owed {
        self.slow.owed()
    }
}

impl<E: External + ?Sized> FastMemoryBus for FastBusBridge<'_, E> {
    #[inline]
    fn fast_read8(&self, phys: u32) -> Option<u8> {
        self.fast.read8(phys)
    }
    #[inline]
    fn fast_read16(&self, phys: u32) -> Option<u16> {
        self.fast.read16(phys)
    }
    #[inline]
    fn fast_read32(&self, phys: u32) -> Option<u32> {
        self.fast.read32(phys)
    }
    #[inline]
    fn fast_read64(&self, phys: u32) -> Option<u64> {
        self.fast.read64(phys)
    }
    #[inline]
    fn fast_fetch16(&self, phys: u32) -> Option<u16> {
        self.fast.fetch16(phys)
    }
    #[inline]
    fn fast_write8(&mut self, phys: u32, value: u8) -> bool {
        self.fast.write8(phys, value)
    }
    #[inline]
    fn fast_write16(&mut self, phys: u32, value: u16) -> bool {
        self.fast.write16(phys, value)
    }
    #[inline]
    fn fast_write32(&mut self, phys: u32, value: u32) -> bool {
        self.fast.write32(phys, value)
    }
    #[inline]
    fn fast_write64(&mut self, phys: u32, value: u64) -> bool {
        self.fast.write64(phys, value)
    }
    #[inline]
    fn fast_write_burst(&mut self, phys: u32, data: &[u8; BURST]) -> bool {
        self.fast.write_burst(phys, data)
    }
}

/// `u64` lanes that hold one bit for each instruction word of a code page.
const PAGE_LANES: usize = PAGE_SIZE as usize / 2 / 64;

/// Which instruction words of the 29-bit physical address space hold compiled
/// code (transient runtime state, never serialised).
///
/// The first level is one bit for each of the 524,288 1 KiB pages (`64 KiB`), so
/// a data store or Store Queue burst to a page without code costs one shift and
/// one mask. Only a page with code has a second level, one bit for each 16-bit
/// word. It lets a write next to code leave the blocks alone: the decoded form of
/// a block depends on the words of its instructions and on nothing else.
///
/// Bits are only ever removed a page at a time, together with every block of that
/// page, so a word of a live block is always marked.
#[derive(Clone, Debug)]
pub struct CodePageBitmap {
    words: Box<[u64]>,
    marked_pages: u32,
    /// Index into `code` for each page that is marked. Stale for the others.
    slots: Box<[u32]>,
    code: Vec<[u64; PAGE_LANES]>,
    free: Vec<u32>,
}

impl CodePageBitmap {
    /// Creates an all-zero bitmap covering the 29-bit physical address space.
    #[must_use]
    pub fn new() -> Self {
        Self {
            words: vec![0_u64; BITMAP_WORDS].into_boxed_slice(),
            marked_pages: 0,
            slots: vec![0_u32; PHYSICAL_CODE_PAGES].into_boxed_slice(),
            code: Vec::new(),
            free: Vec::new(),
        }
    }

    /// Number of physical 1 KiB pages currently marked as holding cached code.
    #[must_use]
    pub const fn marked_pages(&self) -> u32 {
        self.marked_pages
    }

    /// Clears every bit (called on reset, global invalidation, or savestate
    /// restore).
    pub fn clear(&mut self) {
        if self.marked_pages != 0 {
            self.words.fill(0);
            self.marked_pages = 0;
            self.code.clear();
            self.free.clear();
        }
    }

    /// Marks every word of canonical physical 1 KiB `page` as compiled code.
    pub fn mark_page(&mut self, page: u64) {
        let Ok(idx) = usize::try_from(page) else {
            return;
        };
        if idx < PHYSICAL_CODE_PAGES {
            let slot = self.slot_for(idx);
            self.code[slot] = [u64::MAX; PAGE_LANES];
        }
    }

    /// Marks the instruction words that intersect
    /// `[canon_phys, canon_phys + byte_len)` as compiled code. The range must not
    /// leave the 1 KiB page of `canon_phys`, which no block does.
    pub fn mark_code(&mut self, canon_phys: u32, byte_len: u32) {
        if byte_len == 0 {
            return;
        }
        let start = canon_phys & EXTERNAL_MASK;
        let first = start & (PAGE_SIZE - 1);
        let last = first + (byte_len - 1);
        debug_assert!(last < PAGE_SIZE, "a block stays inside one page");
        let slot = self.slot_for((start >> PAGE_SHIFT) as usize);
        for (lane, mask) in lanes(first, last.min(PAGE_SIZE - 1)) {
            self.code[slot][lane] |= mask;
        }
    }

    /// The second level of page `idx`, empty when the page had no code.
    fn slot_for(&mut self, idx: usize) -> usize {
        let word = &mut self.words[idx >> 6];
        let mask = 1_u64 << (idx & 63);
        if *word & mask == 0 {
            *word |= mask;
            self.marked_pages = self.marked_pages.saturating_add(1);
            let slot = self.free.pop().unwrap_or_else(|| {
                self.code.push([0; PAGE_LANES]);
                u32::try_from(self.code.len() - 1).expect("at most one slot for each page")
            });
            self.code[slot as usize] = [0; PAGE_LANES];
            self.slots[idx] = slot;
        }
        self.slots[idx] as usize
    }

    /// Clears canonical physical 1 KiB `page` after every cached block on it
    /// has been evicted.
    #[inline]
    pub fn clear_page(&mut self, page: u64) {
        let Ok(idx) = usize::try_from(page) else {
            return;
        };
        if idx >= PHYSICAL_CODE_PAGES {
            return;
        }
        let word = &mut self.words[idx >> 6];
        let mask = 1_u64 << (idx & 63);
        if *word & mask != 0 {
            *word &= !mask;
            self.marked_pages = self.marked_pages.saturating_sub(1);
            self.free.push(self.slots[idx]);
        }
    }

    /// Returns `true` if canonical physical 1 KiB `page` may hold cached code.
    #[inline]
    #[must_use]
    pub fn has_code(&self, page: u64) -> bool {
        if self.marked_pages == 0 {
            return false;
        }
        let Ok(idx) = usize::try_from(page) else {
            return false;
        };
        if idx >= PHYSICAL_CODE_PAGES {
            return false;
        }
        (self.words[idx >> 6] >> (idx & 63)) & 1 != 0
    }

    /// Returns `true` if `[canon_phys, canon_phys + byte_len)` (modulo the
    /// 29-bit external address space) touches a compiled instruction word.
    #[inline]
    #[must_use]
    pub fn intersects_range(&self, canon_phys: u32, byte_len: u32) -> bool {
        if self.marked_pages == 0 || byte_len == 0 {
            return false;
        }
        if byte_len > EXTERNAL_MASK {
            return true;
        }
        let start = canon_phys & EXTERNAL_MASK;
        let end = start.wrapping_add(byte_len - 1) & EXTERNAL_MASK;
        if end < start {
            // The range wrapped the 29-bit physical space.
            return self.touches_code(start, EXTERNAL_MASK) || self.touches_code(0, end);
        }
        self.touches_code(start, end)
    }

    /// [`Self::intersects_range`] for `start..=end` without a wrap.
    #[inline]
    fn touches_code(&self, start: u32, end: u32) -> bool {
        let (first, last) = (start >> PAGE_SHIFT, end >> PAGE_SHIFT);
        (first..=last).any(|page| {
            if !self.has_code(u64::from(page)) {
                return false;
            }
            let from = if page == first {
                start & (PAGE_SIZE - 1)
            } else {
                0
            };
            let to = if page == last {
                end & (PAGE_SIZE - 1)
            } else {
                PAGE_SIZE - 1
            };
            let code = &self.code[self.slots[page as usize] as usize];
            lanes(from, to).any(|(lane, mask)| code[lane] & mask != 0)
        })
    }

    /// Clears every canonical 1 KiB page intersecting
    /// `[canon_phys, canon_phys + byte_len)` (modulo the 29-bit external
    /// address space).
    #[inline]
    pub fn clear_range(&mut self, canon_phys: u32, byte_len: u32) {
        if self.marked_pages == 0 || byte_len == 0 {
            return;
        }
        if byte_len > EXTERNAL_MASK {
            self.clear();
            return;
        }
        let start = canon_phys & EXTERNAL_MASK;
        let end = start.wrapping_add(byte_len - 1) & EXTERNAL_MASK;
        let first_page = u64::from(start) >> PAGE_SHIFT;
        let last_page = u64::from(end) >> PAGE_SHIFT;
        if end < start {
            // Range wrapped the 29-bit physical space: clear both tail and head.
            let mut page = first_page;
            let total_pages = PHYSICAL_CODE_PAGES as u64;
            while page < total_pages {
                self.clear_page(page);
                page += 1;
            }
            let mut head = 0_u64;
            while head <= last_page {
                self.clear_page(head);
                head += 1;
            }
            return;
        }
        let mut page = first_page;
        while page <= last_page {
            self.clear_page(page);
            page += 1;
        }
    }
}

/// The lanes and masks of the instruction words that hold the bytes
/// `first..=last` of a page.
#[inline]
fn lanes(first: u32, last: u32) -> impl Iterator<Item = (usize, u64)> {
    let (from, to) = (first >> 1, last >> 1);
    (from >> 6..=to >> 6).map(move |lane| {
        let low = if lane == from >> 6 { from & 63 } else { 0 };
        let high = if lane == to >> 6 { to & 63 } else { 63 };
        (lane as usize, (u64::MAX << low) & (u64::MAX >> (63 - high)))
    })
}

impl Default for CodePageBitmap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use top_state::{MemBlock, MemClass, MemId};

    use super::{
        CodePageBitmap, FastMemError, FastMemTable, FastMemoryConfig, FastRamMap, FastRegionKind,
    };
    use crate::chip::BURST;

    #[test]
    fn fast_ram_map_supports_mirrors_readonly_and_memblock_stamps() {
        let mut boot = vec![0_u8; 0x20_0000];
        boot[0..4].copy_from_slice(&0x1234_5678_u32.to_le_bytes());

        let mut main = MemBlock::new(
            MemId {
                path: [0, 0, 0, 0],
                key: 1,
            },
            MemClass::Volatile,
            0x0100_0000,
        );
        assert_eq!(main.committed_pages(), 0);

        {
            let mut map = FastRamMap::new();
            map.map_rom_slice(0x0000_0000, 0x0020_0000, &boot, true)
                .unwrap();
            map.map_ram_block(0x0C00_0000, 0x1000_0000, &mut main, true)
                .unwrap();

            // Boot ROM reads/fetches succeed; writes fall back to slow path.
            assert_eq!(map.read32(0x0000_0000), Some(0x1234_5678));
            assert_eq!(map.fetch16(0x0000_0000), Some(0x5678));
            assert!(!map.write32(0x0000_0000, 0xDEAD_BEEF));

            // MMIO / Area 4 / Area 7 always miss to slow path.
            assert_eq!(map.read32(0x005F_8000), None);
            assert_eq!(map.read32(0x1000_0000), None);
            assert_eq!(map.read32(0x1F00_0000), None);

            // Area 3 mirror aliases share the exact same 16 MiB backing RAM.
            assert!(map.write32(0x0C00_1000, 0xCAFE_BABE));
            assert_eq!(map.read32(0x0D00_1000), Some(0xCAFE_BABE));
            assert_eq!(map.read32(0x0E00_1000), Some(0xCAFE_BABE));
            assert_eq!(map.read32(0x0F00_1000), Some(0xCAFE_BABE));

            // SH-4 64-bit word order: high 32 bits at +0, low 32 bits at +4.
            assert!(map.write64(0x0E00_2000, 0x1122_3344_5566_7788));
            assert_eq!(map.read32(0x0C00_2000), Some(0x1122_3344));
            assert_eq!(map.read32(0x0C00_2004), Some(0x5566_7788));
            assert_eq!(map.read64(0x0F00_2000), Some(0x1122_3344_5566_7788));

            // 32-byte Store Queue burst copy into Area 3 mirror.
            let burst: [u8; BURST] =
                core::array::from_fn(|i| u8::try_from(i).unwrap().wrapping_mul(3));
            assert!(map.write_burst(0x0D00_3000, &burst));
            assert_eq!(map.read_burst(0x0C00_3000), Some(burst));

            // Store Queue burst to Area 4 TA FIFO misses so slow bus handles it.
            assert!(!map.write_burst(0x1000_0000, &burst));
        }

        // MemBlock dirty-page tracking stamped ONLY the 3 touched 4 KiB pages!
        assert_eq!(main.committed_pages(), 3);
    }

    #[test]
    fn fast_mem_table_handles_sub_mb_and_rejects_invalid_regions() {
        let mut table = FastMemTable::new();
        assert_eq!(
            table.register(
                0,
                FastRegionKind::ReadWrite,
                0x1C00_0000,
                0x1C01_0000,
                0x1_0000,
                false
            ),
            Err(FastMemError::InvalidRange)
        );
        table
            .register(
                0,
                FastRegionKind::ReadOnly,
                0x0000_0000,
                0x0001_0000,
                0x1_0000,
                true,
            )
            .unwrap();
        table
            .register(
                1,
                FastRegionKind::ReadWrite,
                0x0008_0000,
                0x000C_0000,
                0x4_0000,
                true,
            )
            .unwrap();
        assert_eq!(
            table.register(
                2,
                FastRegionKind::ReadWrite,
                0x000A_0000,
                0x000D_0000,
                0x3_0000,
                true
            ),
            Err(FastMemError::Overlap)
        );

        assert_eq!(table.lookup(0x0000_0010, 4).map(|h| h.slot), Some(0));
        assert_eq!(table.lookup(0x0004_0000, 4), None);
        assert_eq!(
            table.lookup(0x0008_1234, 4).map(|h| (h.slot, h.offset)),
            Some((1, 0x1234))
        );
        assert_eq!(table.lookup(0x000C_0000, 4), None);
        assert_eq!(table.main_ram(0x0008_1234), Some(0x1234));
        assert_eq!(table.main_ram(0x0000_0010), None);
        assert_eq!(table.main_ram(0x000C_0000), None);
    }

    #[test]
    fn main_ram_gives_what_the_lookup_gives() {
        const LEN: usize = 0x0100_0000;
        let mut table = FastMemTable::new();
        assert_eq!(table.main_ram(0), None);
        let (rom, ram) = (FastRegionKind::ReadOnly, FastRegionKind::ReadWrite);
        table
            .register(1, rom, 0, 0x20_0000, 0x20_0000, true)
            .unwrap();
        // A window on a part of a longer store is not main RAM.
        table
            .register(2, ram, 0x0400_0000, 0x0410_0000, 0x0080_0000, true)
            .unwrap();
        assert_eq!(table.main_ram(0x0400_0000), None);
        table
            .register(0, ram, 0x0C00_0000, 0x1000_0000, 0x0100_0000, true)
            .unwrap();
        for megabyte in 0..0x1000_u32 {
            let start = megabyte << 20;
            for phys in [start, start + 0x1234, start + 0xF_FFF8, start + 0xF_FFFF] {
                for width in [1, 2, 4, 8, 32] {
                    let direct = table.main_ram(phys).filter(|at| at + width as usize <= LEN);
                    let found = table.lookup(phys, width).filter(|hit| hit.slot == 0);
                    assert_eq!(direct, found.map(|hit| hit.offset), "{phys:#x}, {width}");
                }
            }
        }
    }

    #[test]
    fn fast_mem_table_rejects_multibyte_accesses_crossing_window_or_mirror_end() {
        let mut backing = vec![0xAA_u8; 64];
        backing[0..16].fill(0x55);
        let mut map = FastRamMap::new();
        // Register a 16-byte sub-window `[0x1000, 0x1010)` backed by a larger 64-byte slice.
        map.map_ram_slice(0x0000_1000, 0x0000_1010, &mut backing, true)
            .unwrap();

        // Inside-window reads/writes succeed.
        assert_eq!(map.read32(0x0000_100C), Some(0x5555_5555));
        assert!(map.write32(0x0000_100C, 0x1234_5678));
        assert_eq!(map.read32(0x0000_100C), Some(0x1234_5678));

        // Multibyte accesses straddling or exceeding `[0x1000, 0x1010)` MUST miss to slow path.
        assert_eq!(map.read32(0x0000_100E), None);
        assert_eq!(map.read64(0x0000_100C), None);
        assert_eq!(map.fetch16(0x0000_100F), None);
        assert!(!map.write32(0x0000_100E, 0xDEAD_BEEF));
        assert!(!map.write64(0x0000_100C, 0x1122_3344_5566_7788));
        assert!(!map.write_burst(0x0000_1000, &[0xCC; BURST]));
        assert_eq!(map.read_burst(0x0000_1000), None);
        // Backing bytes past the 16-byte window remain completely untouched!
        assert!(backing[16..].iter().all(|&b| b == 0xAA));

        // Mirrored window: unaligned access crossing the backing mirror end must miss.
        let mut mirror_ram = vec![0_u8; 0x1000];
        let mut mirror_map = FastRamMap::new();
        mirror_map
            .map_ram_slice(0x0C00_0000, 0x0C00_2000, &mut mirror_ram, true)
            .unwrap();
        assert!(mirror_map.write_burst(0x0C00_0FE0, &[0x11; BURST]));
        assert!(!mirror_map.write_burst(0x0C00_0FF0, &[0x22; BURST]));
        assert_eq!(mirror_map.read32(0x0C00_0FFE), None);
    }

    #[test]
    fn code_page_bitmap_tells_code_from_the_data_next_to_it() {
        let mut bitmap = CodePageBitmap::new();
        // Six instructions at 0x0C00_1078, across two lanes of the page.
        bitmap.mark_code(0x0C00_1078, 12);
        assert_eq!(bitmap.marked_pages(), 1);
        assert!(bitmap.has_code(u64::from(0x0C00_1078_u32) >> 10));
        for byte in 0x1078..0x1084 {
            assert!(bitmap.intersects_range(0x0C00_0000 + byte, 1), "{byte:#x}");
        }
        assert!(!bitmap.intersects_range(0x0C00_1000, 0x78));
        assert!(!bitmap.intersects_range(0x0C00_1084, 0x37C));
        assert!(bitmap.intersects_range(0x0C00_1076, 4));
        assert!(bitmap.intersects_range(0x0C00_1082, 4));
        assert!(bitmap.intersects_range(0x0C00_0C00, 0xC00));
        assert!(!bitmap.intersects_range(0x0C00_0C00, 0x478));

        // Another block of the page adds its words, one of another page does not.
        bitmap.mark_code(0x0C00_13FC, 4);
        bitmap.mark_code(0x0C00_1400, 2);
        assert_eq!(bitmap.marked_pages(), 2);
        assert!(bitmap.intersects_range(0x0C00_1078, 2));
        assert!(bitmap.intersects_range(0x0C00_13FE, 1));
        assert!(!bitmap.intersects_range(0x0C00_1402, 4));

        // The blocks of a page go together, and so do its bits. The room of the
        // page is used again without what it held.
        bitmap.clear_range(0x0C00_1078, 1);
        assert_eq!(bitmap.marked_pages(), 1);
        assert!(!bitmap.intersects_range(0x0C00_1000, 0x400));
        bitmap.mark_code(0x0C00_2000, 2);
        assert!(bitmap.intersects_range(0x0C00_2000, 1));
        assert!(!bitmap.intersects_range(0x0C00_2002, 0x3FE));
        assert!(bitmap.intersects_range(0x0C00_1400, 2));
        bitmap.clear();
        assert!(!bitmap.intersects_range(0, 0x2000_0000));
    }

    #[test]
    fn code_page_bitmap_tracks_clears_and_handles_29bit_wraparound() {
        let mut bitmap = CodePageBitmap::new();
        assert!(!bitmap.intersects_range(0x0C00_1000, 4));
        bitmap.mark_page(u64::from(0x0C00_1000_u32) >> 10);
        assert_eq!(bitmap.marked_pages(), 1);
        assert!(bitmap.intersects_range(0x0C00_1000, 4));
        assert!(bitmap.intersects_range(0x0C00_13FC, 4));
        assert!(!bitmap.intersects_range(0x0C00_1400, 4));
        assert!(bitmap.intersects_range(0x0C00_0FFC, 8)); // spans into 0x0C00_1000
        bitmap.clear_range(0x0C00_1000, 32);
        assert_eq!(bitmap.marked_pages(), 0);
        assert!(!bitmap.intersects_range(0x0C00_1000, 4));

        // 29-bit physical wraparound (`0x1FFF_FC00`, len `0x800` -> last page + page 0).
        let last_phys_page = (super::PHYSICAL_CODE_PAGES as u64) - 1;
        bitmap.mark_page(last_phys_page);
        bitmap.mark_page(0);
        bitmap.mark_page(2);
        assert_eq!(bitmap.marked_pages(), 3);
        assert!(bitmap.intersects_range(0x1FFF_FC00, 0x800));
        bitmap.clear_range(0x1FFF_FC00, 0x800);
        assert!(!bitmap.has_code(last_phys_page));
        assert!(!bitmap.has_code(0));
        assert!(bitmap.has_code(2));
        assert_eq!(bitmap.marked_pages(), 1);

        // Wraparound touching only page 0 (tail unmarked, head marked).
        bitmap.mark_page(0);
        assert!(bitmap.intersects_range(0x1FFF_FC00, 0x800));
        // Full 29-bit physical space span covers and clears everything.
        assert!(bitmap.intersects_range(0x0000_0000, 0x2000_0000));
        bitmap.clear_range(0x0000_0000, 0x2000_0000);
        assert_eq!(bitmap.marked_pages(), 0);
    }

    #[test]
    fn fast_memory_config_disabled_switches_everything_off() {
        let cfg = FastMemoryConfig::disabled();
        assert!(!cfg.enabled);
        assert!(!cfg.fast_store_queues);
        assert!(!cfg.use_code_page_bitmap);
        assert!(!cfg.plain_memory);
    }
}
