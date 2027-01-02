// SPDX-License-Identifier: MPL-2.0
//! Code-page dirty tracking, ASID/TLB invalidation epochs, and bounded
//! deterministic block cache (ADR-0095 §3).
//!
//! # Invariants
//!
//! 1. **Zero stale hits.** [`CodePageTracker`] allocates epochs from a single
//!    strictly monotonic `u32` counter shared across global flushes, per-ASID
//!    TLB bumps, and per-page write bumps. If the counter wraps at `u32::MAX`,
//!    a full cache flush is signalled and epochs reset cleanly to `1`.
//! 2. **Bounded deterministic eviction.** [`BlockCache`] links its blocks in
//!    eviction order: [`EvictionPolicy::Fifo`] appends on insertion,
//!    [`EvictionPolicy::Lru`] also moves a block to the end when it is used.
//!    There is no randomised hashing and no host-address dependence.
//! 3. **Zero-leak secondary indices.** Page-to-key and ASID-to-key reverse
//!    indices are pruned synchronously on every removal, eviction, and surgical
//!    invalidation.
//! 4. **Every removal can be seen.** With [`BlockCache::set_removal_log`] on,
//!    each block that leaves the cache is handed out exactly once: by
//!    [`BlockCache::pop_removed`], or by [`BlockCache::take_flush`] when the
//!    whole cache was emptied. An owner of resources outside the cache, such as
//!    native code, frees them from there.
//! 5. **A hint never decides.** A lookup first tries the slot that the last
//!    lookup with the same address bits found, and takes it only if that slot
//!    still holds exactly this key. The ordered index answers otherwise. So
//!    removing a block needs no change to the hints, and they change neither
//!    the result nor the eviction order. [`BlockCache::find_recent`] asks the
//!    hint alone. What it gives is exact, and what it does not give can still be
//!    in the cache.
//! 6. **A slot can be held.** A [`BlockSlot`] names the block that a lookup
//!    found, so its owner can read the block in place while it does other work.
//!    Until the next [`BlockCache::insert`] it gives that block or, once the
//!    block has left the cache, nothing.
//! 7. **Transient only.** Nothing in this module enters `top-state` or
//!    savestate hashes.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §3

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use alloc::vec::Vec;

use crate::key::BlockKey;

/// Monotonic 32-bit invalidation epoch (ADR-0095 §3.2).
///
/// Value `0` is reserved as an uninitialised sentinel; live epochs start at `1`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InvalidationEpoch(u32);

impl InvalidationEpoch {
    /// Initial valid epoch after reset or full flush.
    pub const INITIAL: Self = Self(1);

    /// Wraps a raw `u32` epoch value.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the underlying `u32` epoch value.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Advances the epoch by one, returning `(next, wrapped)`.
    ///
    /// When `self` is `u32::MAX`, `next` resets to [`Self::INITIAL`] and
    /// `wrapped` is `true`, signalling that every cached block must be flushed.
    #[must_use]
    pub const fn bump(self) -> (Self, bool) {
        match self.0.checked_add(1) {
            Some(next) => (Self(next), false),
            None => (Self::INITIAL, true),
        }
    }
}

/// Contiguous span of code pages covered by a single cached block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageSpan {
    /// First code-page index (`start_addr >> page_shift`).
    pub first_page: u64,
    /// Number of consecutive code pages covered (at least `1`).
    pub page_count: u32,
}

impl PageSpan {
    /// Constructs a span covering a single code page.
    #[must_use]
    pub const fn single(page: u64) -> Self {
        Self {
            first_page: page,
            page_count: 1,
        }
    }

    /// Constructs a span covering `[start_addr, start_addr + byte_len)` under
    /// page size `1 << page_shift`. A zero-length range still covers the
    /// starting page.
    #[must_use]
    pub const fn from_range(start_addr: u64, byte_len: u64, page_shift: u8) -> Self {
        let first_page = start_addr >> page_shift;
        if byte_len == 0 {
            return Self::single(first_page);
        }
        let last_addr = start_addr.saturating_add(byte_len - 1);
        let last_page = last_addr >> page_shift;
        let span_minus_one = last_page.saturating_sub(first_page);
        let page_count = if span_minus_one >= u32::MAX as u64 {
            u32::MAX
        } else {
            // Safe because span_minus_one < u32::MAX.
            #[allow(clippy::cast_possible_truncation)]
            {
                (span_minus_one as u32) + 1
            }
        };
        Self {
            first_page,
            page_count,
        }
    }

    /// Returns whether `page` lies inside this span.
    #[must_use]
    pub const fn contains_page(self, page: u64) -> bool {
        if page < self.first_page {
            return false;
        }
        page - self.first_page < self.page_count as u64
    }

    /// Iterates every page index covered by this span in ascending order,
    /// including `u64::MAX` when the span reaches the top of the address space.
    pub fn pages(self) -> impl Iterator<Item = u64> {
        (0..self.page_count).map_while(move |offset| self.first_page.checked_add(u64::from(offset)))
    }
}

/// Summary returned by a [`CodePageTracker`] invalidation call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidationResult {
    /// New epoch assigned by this invalidation.
    pub epoch: InvalidationEpoch,
    /// Number of code pages touched (`0` for ASID-only or global flush).
    pub pages_touched: u32,
    /// `true` if a global flush or `u32` epoch wrap requires clearing all
    /// cached blocks.
    pub full_flush_required: bool,
}

/// Tracks per-page code writes, per-ASID TLB changes, and global flushes using
/// a single strictly monotonic [`InvalidationEpoch`] allocator (ADR-0095 §3.2).
#[derive(Clone, Debug)]
pub struct CodePageTracker {
    page_shift: u8,
    global_epoch: InvalidationEpoch,
    current_epoch: InvalidationEpoch,
    page_epochs: BTreeMap<u64, InvalidationEpoch>,
    asid_epochs: BTreeMap<u16, InvalidationEpoch>,
    generation: u64,
}

impl CodePageTracker {
    /// Maximum supported `page_shift` (`1 GiB` pages).
    pub const MAX_PAGE_SHIFT: u8 = 30;

    /// Creates a fresh tracker with power-of-two page size `1 << page_shift`
    /// (for example `10` for 1 KiB SH-4 minimum pages or `12` for 4 KiB pages).
    ///
    /// # Panics
    /// Panics if `page_shift > Self::MAX_PAGE_SHIFT`.
    #[must_use]
    pub fn new(page_shift: u8) -> Self {
        assert!(
            page_shift <= Self::MAX_PAGE_SHIFT,
            "page_shift {page_shift} exceeds MAX_PAGE_SHIFT {}",
            Self::MAX_PAGE_SHIFT
        );
        Self {
            page_shift,
            global_epoch: InvalidationEpoch::INITIAL,
            current_epoch: InvalidationEpoch::INITIAL,
            page_epochs: BTreeMap::new(),
            asid_epochs: BTreeMap::new(),
            generation: 0,
        }
    }

    /// Returns the configured page shift (`log2(page_size)`).
    #[must_use]
    pub const fn page_shift(&self) -> u8 {
        self.page_shift
    }

    /// Returns the page size in bytes (`1 << page_shift`).
    #[must_use]
    pub const fn page_size(&self) -> u64 {
        1_u64 << self.page_shift
    }

    /// Converts a guest address to its code-page index.
    #[must_use]
    pub const fn page_index(&self, addr: u64) -> u64 {
        addr >> self.page_shift
    }

    /// Computes the [`PageSpan`] covering `[start_addr, start_addr + byte_len)`.
    #[must_use]
    pub const fn span_for_range(&self, start_addr: u64, byte_len: u64) -> PageSpan {
        PageSpan::from_range(start_addr, byte_len, self.page_shift)
    }

    /// Returns the current global invalidation epoch.
    #[must_use]
    pub const fn global_epoch(&self) -> InvalidationEpoch {
        self.global_epoch
    }

    /// Returns the total number of invalidation events observed since reset.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the number of individually tracked dirty pages.
    #[must_use]
    pub fn tracked_pages(&self) -> usize {
        self.page_epochs.len()
    }

    /// Returns the number of individually tracked ASIDs.
    #[must_use]
    pub fn tracked_asids(&self) -> usize {
        self.asid_epochs.len()
    }

    /// Returns the effective invalidation epoch for `(page, asid)`.
    ///
    /// Because epochs are allocated strictly monotonically across global,
    /// ASID, and per-page invalidations, taking the maximum guarantees that
    /// any invalidation in any tier produces a strictly newer epoch.
    #[must_use]
    pub fn effective_epoch(&self, page: u64, asid: u16) -> InvalidationEpoch {
        let mut epoch = self.global_epoch;
        if let Some(&asid_epoch) = self.asid_epochs.get(&asid) {
            if asid_epoch > epoch {
                epoch = asid_epoch;
            }
        }
        if let Some(&page_epoch) = self.page_epochs.get(&page) {
            if page_epoch > epoch {
                epoch = page_epoch;
            }
        }
        epoch
    }

    /// Returns the effective invalidation epoch across every page in `span`
    /// under `asid`.
    #[must_use]
    pub fn effective_epoch_for_span(&self, span: PageSpan, asid: u16) -> InvalidationEpoch {
        let mut epoch = self.global_epoch;
        if let Some(&asid_epoch) = self.asid_epochs.get(&asid) {
            if asid_epoch > epoch {
                epoch = asid_epoch;
            }
        }
        for page in span.pages() {
            if let Some(&page_epoch) = self.page_epochs.get(&page) {
                if page_epoch > epoch {
                    epoch = page_epoch;
                }
            }
        }
        epoch
    }

    /// Builds a [`BlockKey`] stamped with the current effective epoch for
    /// `(pc >> page_shift, asid)`.
    #[must_use]
    pub fn key_for(&self, pc: u64, mode: u32, asid: u16) -> BlockKey {
        let epoch = self.effective_epoch(self.page_index(pc), asid);
        BlockKey::new(pc, mode, asid, epoch.get())
    }

    /// Builds a [`BlockKey`] stamped with the effective epoch across a
    /// multi-page [`PageSpan`].
    #[must_use]
    pub fn key_for_span(&self, pc: u64, mode: u32, asid: u16, span: PageSpan) -> BlockKey {
        let epoch = self.effective_epoch_for_span(span, asid);
        BlockKey::new(pc, mode, asid, epoch.get())
    }

    /// Invalidates a single code page (for example on a guest store).
    pub fn invalidate_page(&mut self, page: u64) -> InvalidationResult {
        let (epoch, wrapped) = self.allocate_epoch();
        if wrapped {
            return InvalidationResult {
                epoch,
                pages_touched: 1,
                full_flush_required: true,
            };
        }
        self.page_epochs.insert(page, epoch);
        InvalidationResult {
            epoch,
            pages_touched: 1,
            full_flush_required: false,
        }
    }

    /// Invalidates every code page touched by a guest or DMA write to
    /// `[addr, addr + byte_len)`.
    pub fn invalidate_write(&mut self, addr: u64, byte_len: u64) -> InvalidationResult {
        if byte_len == 0 {
            return InvalidationResult {
                epoch: self.current_epoch,
                pages_touched: 0,
                full_flush_required: false,
            };
        }
        let span = self.span_for_range(addr, byte_len);
        let (epoch, wrapped) = self.allocate_epoch();
        if wrapped {
            return InvalidationResult {
                epoch,
                pages_touched: span.page_count,
                full_flush_required: true,
            };
        }
        for page in span.pages() {
            self.page_epochs.insert(page, epoch);
        }
        InvalidationResult {
            epoch,
            pages_touched: span.page_count,
            full_flush_required: false,
        }
    }

    /// Invalidates code pages affected by an explicit cache-maintenance
    /// instruction (`ICBI`, `OCBWB`, MIPS `CACHE`, ARM icache flush).
    pub fn invalidate_cache_flush(&mut self, addr: u64, byte_len: u64) -> InvalidationResult {
        let len = if byte_len == 0 { 1 } else { byte_len };
        self.invalidate_write(addr, len)
    }

    /// Bumps the TLB/translation epoch for a single address-space identifier
    /// (`LDTLB`, associative UTLB/ITLB entry write).
    pub fn invalidate_asid(&mut self, asid: u16) -> InvalidationResult {
        let (epoch, wrapped) = self.allocate_epoch();
        if wrapped {
            return InvalidationResult {
                epoch,
                pages_touched: 0,
                full_flush_required: true,
            };
        }
        self.asid_epochs.insert(asid, epoch);
        InvalidationResult {
            epoch,
            pages_touched: 0,
            full_flush_required: false,
        }
    }

    /// Bumps the global epoch (`MMUCR.TI`, `CCR.ICI`, reset, or savestate load)
    /// and clears per-page and per-ASID maps in one step.
    pub fn invalidate_all(&mut self) -> InvalidationResult {
        let (epoch, _wrapped) = self.allocate_epoch();
        self.global_epoch = epoch;
        self.page_epochs.clear();
        self.asid_epochs.clear();
        InvalidationResult {
            epoch,
            pages_touched: 0,
            full_flush_required: true,
        }
    }

    /// Resets the tracker completely (used on power-on, reset, or savestate
    /// load).
    pub fn reset(&mut self) {
        self.global_epoch = InvalidationEpoch::INITIAL;
        self.current_epoch = InvalidationEpoch::INITIAL;
        self.page_epochs.clear();
        self.asid_epochs.clear();
        self.generation = 0;
    }

    /// Advances the internal epoch counter directly to `raw` for deterministic
    /// wraparound testing.
    #[cfg(test)]
    pub(crate) fn set_current_epoch_for_test(&mut self, raw: u32) {
        self.current_epoch = InvalidationEpoch::from_raw(raw);
    }

    fn allocate_epoch(&mut self) -> (InvalidationEpoch, bool) {
        self.generation = self.generation.saturating_add(1);
        let (next, wrapped) = self.current_epoch.bump();
        if wrapped {
            self.global_epoch = InvalidationEpoch::INITIAL;
            self.current_epoch = InvalidationEpoch::INITIAL;
            self.page_epochs.clear();
            self.asid_epochs.clear();
            return (InvalidationEpoch::INITIAL, true);
        }
        self.current_epoch = next;
        (next, false)
    }
}

/// Deterministic eviction policy for [`BlockCache`] (ADR-0095 §3.3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvictionPolicy {
    /// Evict the earliest-inserted block regardless of subsequent hits.
    Fifo,
    /// Evict the least-recently-used block by logical access counter.
    Lru,
}

/// Runtime telemetry for [`BlockCache`]. Transient only; never serialised.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub insertions: u64,
    pub evictions: u64,
    pub invalidations: u64,
    pub full_flushes: u64,
}

/// No slot: the end of the eviction order.
const NO_SLOT: usize = usize::MAX;

/// Upper bound of the hint table: 64 KiB. Below it there is one hint for each
/// block that fits in the cache.
const MAX_HINTS: usize = 1 << 14;

/// Place of a block in its [`BlockCache`] (invariant 6). Only the cache that
/// gave it can read it, and only until the next [`BlockCache::insert`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockSlot(usize);

#[derive(Clone, Debug)]
struct CacheEntry<V> {
    key: BlockKey,
    value: V,
    span: PageSpan,
    /// Neighbours in eviction order.
    older: usize,
    newer: usize,
}

/// Bounded, deterministic block cache with O(pages touched) surgical
/// invalidation and O(1) ASID/global invalidation (ADR-0095 §3.2–3.3).
#[derive(Clone, Debug)]
pub struct BlockCache<V> {
    capacity: usize,
    policy: EvictionPolicy,
    /// Slot of each block in `slots`.
    entries: BTreeMap<BlockKey, usize>,
    slots: Vec<Option<CacheEntry<V>>>,
    free: Vec<usize>,
    /// Ends of the eviction order.
    oldest: usize,
    newest: usize,
    /// Slot of the last lookup for some bits of the address (invariant 5). The
    /// length is a power of two.
    hints: Vec<u32>,
    page_index: BTreeMap<u64, Vec<BlockKey>>,
    /// One address space can hold every block of the cache, so taking out one
    /// key must not walk the others.
    asid_index: BTreeMap<u16, BTreeSet<BlockKey>>,
    stats: CacheStats,
    log_removals: bool,
    removed: Vec<V>,
    flushed: bool,
}

impl<V> BlockCache<V> {
    /// Creates an empty cache with a hard upper bound of `capacity` entries.
    ///
    /// A `capacity` of `0` disables caching cleanly (every lookup misses and
    /// insertions are discarded).
    #[must_use]
    pub fn new(capacity: usize, policy: EvictionPolicy) -> Self {
        Self {
            capacity,
            policy,
            entries: BTreeMap::new(),
            slots: Vec::new(),
            free: Vec::new(),
            oldest: NO_SLOT,
            newest: NO_SLOT,
            hints: vec![u32::MAX; capacity.clamp(1, MAX_HINTS).next_power_of_two()],
            page_index: BTreeMap::new(),
            asid_index: BTreeMap::new(),
            stats: CacheStats::default(),
            log_removals: false,
            removed: Vec::new(),
            flushed: false,
        }
    }

    /// Starts or stops keeping the blocks that leave the cache. Off by default,
    /// so a cache without outside resources keeps nothing. Both directions
    /// forget what was logged before.
    ///
    /// While the log is on, its owner must empty it after each call that can
    /// remove blocks, first with [`Self::take_flush`], then with
    /// [`Self::pop_removed`].
    pub fn set_removal_log(&mut self, on: bool) {
        self.log_removals = on;
        self.removed.clear();
        self.flushed = false;
    }

    /// Returns `true` once after the whole cache was emptied. The blocks of
    /// that flush are not in [`Self::pop_removed`].
    pub const fn take_flush(&mut self) -> bool {
        core::mem::replace(&mut self.flushed, false)
    }

    /// Hands out one block that was evicted, replaced or invalidated.
    /// [`Self::remove`] returns its block to the caller and logs nothing.
    pub fn pop_removed(&mut self) -> Option<V> {
        self.removed.pop()
    }

    /// Maximum number of blocks retained at once.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Configured eviction policy.
    #[must_use]
    pub const fn policy(&self) -> EvictionPolicy {
        self.policy
    }

    /// Number of live blocks currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no blocks are cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Snapshot of cache hit/miss/eviction/invalidation counters.
    #[must_use]
    pub const fn stats(&self) -> CacheStats {
        self.stats
    }

    /// Looks up `key` without updating LRU recency or hit/miss stats.
    #[must_use]
    pub fn peek(&self, key: &BlockKey) -> Option<&V> {
        let slot = self.slot_of(key)?;
        self.slots[slot].as_ref().map(|entry| &entry.value)
    }

    /// Looks up `key`, updating hit/miss counters and (under
    /// [`EvictionPolicy::Lru`]) refreshing its deterministic recency rank.
    pub fn get(&mut self, key: &BlockKey) -> Option<&V> {
        let slot = self.use_slot(key)?;
        self.slots[slot].as_ref().map(|entry| &entry.value)
    }

    /// Where the block of `key` is, without updating LRU recency or hit/miss
    /// stats.
    #[must_use]
    pub fn slot(&self, key: &BlockKey) -> Option<BlockSlot> {
        self.slot_of(key).map(BlockSlot)
    }

    /// Like [`Self::get`], but gives the place of the block.
    pub fn find(&mut self, key: &BlockKey) -> Option<BlockSlot> {
        self.use_slot(key).map(BlockSlot)
    }

    /// The block in `slot` with its key, or `None` if it has left the cache.
    /// Not a use.
    #[inline]
    #[must_use]
    pub fn entry(&self, slot: BlockSlot) -> Option<(&BlockKey, &V)> {
        let entry = self.slots.get(slot.0)?.as_ref()?;
        Some((&entry.key, &entry.value))
    }

    /// Mutable version of [`Self::entry`], without the key.
    pub fn value_mut(&mut self, slot: BlockSlot) -> Option<&mut V> {
        let entry = self.slots.get_mut(slot.0)?.as_mut()?;
        Some(&mut entry.value)
    }

    /// Looks up the block for an address, a mode and an address space without
    /// its epoch, and counts a find as a use. It tries only the slot of the last
    /// lookup with the same address bits, so `None` can also mean that the block
    /// has to be looked up with its full key.
    ///
    /// Every method here that raises an epoch of the tracker takes out the
    /// blocks that it makes stale. So what is in the cache is valid, as long as
    /// its owner changes the tracker through these methods only.
    #[inline]
    pub fn find_recent(&mut self, pc: u64, mode: u32, asid: u16) -> Option<BlockSlot> {
        let slot = self.hints[self.hint_index(pc)] as usize;
        let entry = self.slots.get(slot)?.as_ref()?;
        if !entry.key.matches_context(pc, mode, asid) {
            return None;
        }
        self.count_use(slot);
        Some(BlockSlot(slot))
    }

    /// Mutable version of [`Self::peek`].
    pub fn peek_mut(&mut self, key: &BlockKey) -> Option<&mut V> {
        let slot = self.slot_of(key)?;
        self.slots[slot].as_mut().map(|entry| &mut entry.value)
    }

    /// Mutable version of [`Self::get`].
    pub fn get_mut(&mut self, key: &BlockKey) -> Option<&mut V> {
        let slot = self.use_slot(key)?;
        self.slots[slot].as_mut().map(|entry| &mut entry.value)
    }

    /// Inserts `value` for `key` covering `span`.
    ///
    /// If the cache is at capacity and `key` is not already present, the oldest
    /// entry under `self.policy` is evicted and its [`BlockKey`] is returned.
    pub fn insert(&mut self, key: BlockKey, span: PageSpan, value: V) -> Option<BlockKey> {
        if self.capacity == 0 {
            return None;
        }
        if let Some(replaced) = self.remove(&key) {
            self.log_removed(replaced);
        }

        let evicted = if self.entries.len() >= self.capacity {
            self.evict_one()
        } else {
            None
        };

        let entry = CacheEntry {
            key,
            value,
            span,
            older: NO_SLOT,
            newer: NO_SLOT,
        };
        let slot = if let Some(slot) = self.free.pop() {
            self.slots[slot] = Some(entry);
            slot
        } else {
            self.slots.push(Some(entry));
            self.slots.len() - 1
        };
        self.entries.insert(key, slot);
        self.append(slot);
        for page in span.pages() {
            self.page_index.entry(page).or_default().push(key);
        }
        self.asid_index.entry(key.asid).or_default().insert(key);
        self.stats.insertions = self.stats.insertions.saturating_add(1);
        evicted
    }

    /// Removes `key` and prunes all secondary page and ASID index entries.
    pub fn remove(&mut self, key: &BlockKey) -> Option<V> {
        let entry = self.take_entry(key)?;
        self.remove_from_page_index(*key, entry.span);
        self.remove_from_asid_index(*key);
        Some(entry.value)
    }

    /// Clears all entries and secondary indices (call on reset or savestate
    /// load).
    pub fn clear(&mut self) {
        let count = self.entries.len() as u64;
        self.entries.clear();
        self.slots.clear();
        self.free.clear();
        self.oldest = NO_SLOT;
        self.newest = NO_SLOT;
        self.page_index.clear();
        self.asid_index.clear();
        if self.log_removals {
            self.removed.clear();
            self.flushed = true;
        }
        self.stats.invalidations = self.stats.invalidations.saturating_add(count);
        self.stats.full_flushes = self.stats.full_flushes.saturating_add(1);
    }

    /// Surgically removes all blocks touching `page`. Returns the number of
    /// removed blocks.
    pub fn invalidate_page(&mut self, page: u64) -> usize {
        let Some(keys) = self.page_index.remove(&page) else {
            return 0;
        };
        let mut removed = 0usize;
        for key in keys {
            if let Some(entry) = self.take_entry(&key) {
                for other_page in entry.span.pages() {
                    if other_page != page {
                        self.remove_key_from_page_bucket(other_page, key);
                    }
                }
                self.remove_from_asid_index(key);
                self.log_removed(entry.value);
                removed += 1;
            }
        }
        self.stats.invalidations = self.stats.invalidations.saturating_add(removed as u64);
        removed
    }

    /// Surgically removes all blocks touching any page in `span`.
    pub fn invalidate_span(&mut self, span: PageSpan) -> usize {
        let mut removed = 0usize;
        for page in span.pages() {
            removed += self.invalidate_page(page);
        }
        removed
    }

    /// Records a guest or DMA write in `tracker` and surgically invalidates
    /// every cached block intersecting `[addr, addr + byte_len)` (or performs
    /// a full flush if the tracker's epoch wrapped).
    pub fn invalidate_write(
        &mut self,
        tracker: &mut CodePageTracker,
        addr: u64,
        byte_len: u64,
    ) -> usize {
        if byte_len == 0 {
            return 0;
        }
        let span = tracker.span_for_range(addr, byte_len);
        let res = tracker.invalidate_write(addr, byte_len);
        if res.full_flush_required {
            let count = self.entries.len();
            self.clear();
            count
        } else {
            self.invalidate_span(span)
        }
    }

    /// Records an explicit instruction-cache flush (`ICBI`/`OCBWB`) in
    /// `tracker` and removes intersecting blocks.
    pub fn invalidate_cache_flush(
        &mut self,
        tracker: &mut CodePageTracker,
        addr: u64,
        byte_len: u64,
    ) -> usize {
        let len = if byte_len == 0 { 1 } else { byte_len };
        self.invalidate_write(tracker, addr, len)
    }

    /// Records an ASID TLB change in `tracker` and removes every cached block
    /// tagged with `asid`.
    pub fn invalidate_asid(&mut self, tracker: &mut CodePageTracker, asid: u16) -> usize {
        let res = tracker.invalidate_asid(asid);
        if res.full_flush_required {
            let count = self.entries.len();
            self.clear();
            return count;
        }
        let Some(keys) = self.asid_index.remove(&asid) else {
            return 0;
        };
        let mut removed = 0usize;
        for key in keys {
            if let Some(entry) = self.take_entry(&key) {
                self.remove_from_page_index(key, entry.span);
                self.log_removed(entry.value);
                removed += 1;
            }
        }
        self.stats.invalidations = self.stats.invalidations.saturating_add(removed as u64);
        removed
    }

    /// Records a global TLB or instruction-cache flush in `tracker` and clears
    /// all cached blocks.
    pub fn invalidate_all(&mut self, tracker: &mut CodePageTracker) -> usize {
        let _ = tracker.invalidate_all();
        let count = self.entries.len();
        self.clear();
        count
    }

    /// Verifies that all primary and secondary cache structures are consistent
    /// and contain no leaked or empty buckets.
    ///
    /// # Errors
    /// Returns a static diagnostic describing the first broken invariant.
    pub fn verify_internal_consistency(&self) -> Result<(), &'static str> {
        if self.entries.len() > self.capacity {
            return Err("entries exceeded capacity");
        }
        if self.entries.len() + self.free.len() != self.slots.len() {
            return Err("a slot is neither in use nor free");
        }
        let mut linked = 0usize;
        let (mut older, mut slot) = (NO_SLOT, self.oldest);
        while slot != NO_SLOT {
            let Some(entry) = self.slots.get(slot).and_then(Option::as_ref) else {
                return Err("eviction order references an empty slot");
            };
            if entry.older != older {
                return Err("eviction order links disagree");
            }
            if self.entries.get(&entry.key) != Some(&slot) {
                return Err("eviction order references missing entry");
            }
            linked += 1;
            if linked > self.entries.len() {
                return Err("eviction order has a loop");
            }
            (older, slot) = (slot, entry.newer);
        }
        if older != self.newest || linked != self.entries.len() {
            return Err("entries and eviction order length mismatch");
        }
        for (&page, keys) in &self.page_index {
            if keys.is_empty() {
                return Err("empty page_index bucket leaked");
            }
            for &key in keys {
                let slot = self.entries.get(&key).copied();
                let Some(entry) = slot.and_then(|slot| self.slots[slot].as_ref()) else {
                    return Err("page_index references missing entry");
                };
                if !entry.span.contains_page(page) {
                    return Err("page_index contains key outside its span");
                }
            }
        }
        for (&asid, keys) in &self.asid_index {
            if keys.is_empty() {
                return Err("empty asid_index bucket leaked");
            }
            for &key in keys {
                if !self.entries.contains_key(&key) {
                    return Err("asid_index references missing entry");
                }
                if key.asid != asid {
                    return Err("asid_index key has mismatched asid");
                }
            }
        }
        Ok(())
    }

    fn log_removed(&mut self, value: V) {
        if self.log_removals {
            self.removed.push(value);
        }
    }

    /// Place of `pc` in the hint table. Instructions have two or four bytes,
    /// so the lowest bit says nothing.
    #[allow(clippy::cast_possible_truncation)]
    fn hint_index(&self, pc: u64) -> usize {
        (((pc >> 1) ^ (pc >> 13)) as usize) & (self.hints.len() - 1)
    }

    /// The slot that holds `key`, without leaving a trace.
    #[inline]
    fn slot_of(&self, key: &BlockKey) -> Option<usize> {
        let hint = self.hints[self.hint_index(key.pc)] as usize;
        if let Some(Some(entry)) = self.slots.get(hint)
            && entry.key == *key
        {
            return Some(hint);
        }
        self.entries.get(key).copied()
    }

    /// The slot that holds `key`, counted and ranked as a use.
    #[inline]
    fn use_slot(&mut self, key: &BlockKey) -> Option<usize> {
        let Some(slot) = self.slot_of(key) else {
            self.stats.misses = self.stats.misses.saturating_add(1);
            return None;
        };
        let index = self.hint_index(key.pc);
        self.hints[index] = u32::try_from(slot).unwrap_or(u32::MAX);
        self.count_use(slot);
        Some(slot)
    }

    /// Counts a find in `slot` and ranks it as the last use.
    #[inline]
    fn count_use(&mut self, slot: usize) {
        self.stats.hits = self.stats.hits.saturating_add(1);
        if self.policy == EvictionPolicy::Lru && slot != self.newest {
            self.unlink(slot);
            self.append(slot);
        }
    }

    /// Takes `key` out of its slot, the index and the eviction order.
    fn take_entry(&mut self, key: &BlockKey) -> Option<CacheEntry<V>> {
        let slot = self.entries.remove(key)?;
        self.unlink(slot);
        self.free.push(slot);
        self.slots[slot].take()
    }

    /// Puts an unlinked slot at the newest end of the eviction order.
    fn append(&mut self, slot: usize) {
        let older = core::mem::replace(&mut self.newest, slot);
        if let Some(entry) = &mut self.slots[slot] {
            entry.older = older;
            entry.newer = NO_SLOT;
        }
        self.set_newer(older, slot);
    }

    /// Takes a slot out of the eviction order.
    fn unlink(&mut self, slot: usize) {
        let Some(entry) = &self.slots[slot] else {
            return;
        };
        let (older, newer) = (entry.older, entry.newer);
        self.set_newer(older, newer);
        if let Some(Some(entry)) = self.slots.get_mut(newer) {
            entry.older = older;
        } else {
            self.newest = older;
        }
    }

    /// `newer` follows `slot`, or is the oldest when there is no such slot.
    fn set_newer(&mut self, slot: usize, newer: usize) {
        if let Some(Some(entry)) = self.slots.get_mut(slot) {
            entry.newer = newer;
        } else {
            self.oldest = newer;
        }
    }

    fn evict_one(&mut self) -> Option<BlockKey> {
        let key = self.slots.get(self.oldest)?.as_ref()?.key;
        if let Some(entry) = self.take_entry(&key) {
            self.remove_from_page_index(key, entry.span);
            self.remove_from_asid_index(key);
            self.log_removed(entry.value);
        }
        self.stats.evictions = self.stats.evictions.saturating_add(1);
        Some(key)
    }

    fn remove_from_page_index(&mut self, key: BlockKey, span: PageSpan) {
        for page in span.pages() {
            self.remove_key_from_page_bucket(page, key);
        }
    }

    fn remove_key_from_page_bucket(&mut self, page: u64, key: BlockKey) {
        let mut remove_bucket = false;
        if let Some(keys) = self.page_index.get_mut(&page) {
            keys.retain(|&k| k != key);
            remove_bucket = keys.is_empty();
        }
        if remove_bucket {
            self.page_index.remove(&page);
        }
    }

    fn remove_from_asid_index(&mut self, key: BlockKey) {
        let mut remove_bucket = false;
        if let Some(keys) = self.asid_index.get_mut(&key.asid) {
            keys.remove(&key);
            remove_bucket = keys.is_empty();
        }
        if remove_bucket {
            self.asid_index.remove(&key.asid);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{BlockCache, CodePageTracker, EvictionPolicy, InvalidationEpoch, PageSpan};
    use crate::key::BlockKey;

    #[test]
    fn fifo_and_lru_eviction_are_deterministic_and_leak_free() {
        let tracker = CodePageTracker::new(12);
        let mut fifo = BlockCache::new(2, EvictionPolicy::Fifo);
        let k1 = tracker.key_for(0x1000, 0, 0);
        let k2 = tracker.key_for(0x2000, 0, 0);
        let k3 = tracker.key_for(0x3000, 0, 0);

        assert_eq!(fifo.insert(k1, PageSpan::single(1), "b1"), None);
        assert_eq!(fifo.insert(k2, PageSpan::single(2), "b2"), None);
        // Accessing k1 under FIFO must NOT save k1 from eviction.
        assert_eq!(fifo.get(&k1), Some(&"b1"));
        assert_eq!(fifo.insert(k3, PageSpan::single(3), "b3"), Some(k1));
        assert_eq!(fifo.peek(&k1), None);
        assert_eq!(fifo.peek(&k2), Some(&"b2"));
        assert_eq!(fifo.peek(&k3), Some(&"b3"));
        assert_eq!(fifo.verify_internal_consistency(), Ok(()));

        let mut lru = BlockCache::new(2, EvictionPolicy::Lru);
        assert_eq!(lru.insert(k1, PageSpan::single(1), "b1"), None);
        assert_eq!(lru.insert(k2, PageSpan::single(2), "b2"), None);
        // Touching k1 makes k2 the LRU victim.
        assert_eq!(lru.get(&k1), Some(&"b1"));
        assert_eq!(lru.insert(k3, PageSpan::single(3), "b3"), Some(k2));
        assert_eq!(lru.peek(&k1), Some(&"b1"));
        assert_eq!(lru.peek(&k2), None);
        assert_eq!(lru.peek(&k3), Some(&"b3"));
        assert_eq!(lru.verify_internal_consistency(), Ok(()));
    }

    /// What [`BlockCache::find_recent`] finds.
    fn recent<V>(
        cache: &mut BlockCache<V>,
        pc: u64,
        mode: u32,
        asid: u16,
    ) -> Option<(&BlockKey, &V)> {
        let slot = cache.find_recent(pc, mode, asid)?;
        cache.entry(slot)
    }

    /// A cache as a plain list in eviction order, oldest first.
    struct ListCache {
        capacity: usize,
        policy: EvictionPolicy,
        blocks: Vec<(BlockKey, PageSpan, u32)>,
    }

    impl ListCache {
        fn take(&mut self, key: BlockKey) -> Option<(BlockKey, PageSpan, u32)> {
            let at = self.blocks.iter().position(|block| block.0 == key)?;
            Some(self.blocks.remove(at))
        }

        fn get(&mut self, key: BlockKey) -> Option<u32> {
            if self.policy == EvictionPolicy::Lru {
                let block = self.take(key)?;
                self.blocks.push(block);
            }
            let found = self.blocks.iter().find(|block| block.0 == key);
            found.map(|block| block.2)
        }

        fn insert(&mut self, key: BlockKey, span: PageSpan, value: u32) -> Option<BlockKey> {
            let _ = self.take(key);
            let full = self.blocks.len() >= self.capacity;
            let evicted = full.then(|| self.blocks.remove(0).0);
            self.blocks.push((key, span, value));
            evicted
        }

        fn drop_where(&mut self, gone: impl Fn(&(BlockKey, PageSpan, u32)) -> bool) -> usize {
            let before = self.blocks.len();
            self.blocks.retain(|block| !gone(block));
            before - self.blocks.len()
        }
    }

    /// Drives a cache and [`ListCache`] with the same calls. Few addresses share
    /// the hints, two modes, two address spaces and two epochs share an address.
    /// Counts the lookups whose hint names another block, so that the comparison
    /// is known to reach them: one with the same place in the hint table, and one
    /// with another place, which got the slot after the hinted block left it.
    fn compare_with_a_list(capacity: usize, policy: EvictionPolicy) {
        let mut cache = BlockCache::new(capacity, policy);
        let mut list = ListCache {
            capacity,
            policy,
            blocks: Vec::new(),
        };
        let mut random = 0x1234_5678_u32;
        let (mut shared_hints, mut reused_slots, mut recent) = (0_u32, 0_u32, 0_u32);
        for step in 0..20_000_u32 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let bits = random >> 8;
            let pc = u64::from(bits & 0x1F) * 0x404;
            let mode = (bits >> 5) & 1;
            let asid = u16::from((bits >> 6) & 1 != 0);
            let key = BlockKey::new(pc, mode, asid, 1 + ((bits >> 16) & 1));
            let span = PageSpan::from_range(pc, 0x200, 10);
            match (bits >> 8) & 0xFF {
                0 => {
                    let gone = list.drop_where(|block| block.1.contains_page(span.first_page));
                    assert_eq!(cache.invalidate_page(span.first_page), gone, "step {step}");
                }
                1 => {
                    let gone = list.drop_where(|block| block.0.asid == asid);
                    let mut tracker = CodePageTracker::new(10);
                    assert_eq!(cache.invalidate_asid(&mut tracker, asid), gone);
                }
                2 => assert_eq!(cache.remove(&key), list.take(key).map(|block| block.2)),
                3 if step.is_multiple_of(7) => {
                    cache.clear();
                    list.blocks.clear();
                }
                3..=100 => {
                    let evicted = list.insert(key, span, step);
                    assert_eq!(cache.insert(key, span, step), evicted, "step {step}");
                }
                _ => {
                    let index = cache.hint_index(key.pc);
                    if let Some(Some(hinted)) = cache.slots.get(cache.hints[index] as usize)
                        && hinted.key != key
                    {
                        if cache.hint_index(hinted.key.pc) == index {
                            shared_hints += 1;
                        } else {
                            reused_slots += 1;
                        }
                    }
                    // It may be the block of the other epoch.
                    if let Some((&key, &value)) = recent(&mut cache, pc, mode, asid) {
                        assert!(key.matches_context(pc, mode, asid), "step {step}");
                        assert_eq!(list.get(key), Some(value), "step {step}");
                        recent += 1;
                    }
                    let found = list.get(key);
                    assert_eq!(cache.peek(&key).copied(), found, "step {step}");
                    assert_eq!(cache.get(&key).copied(), found, "step {step}");
                }
            }
            assert_eq!(cache.len(), list.blocks.len(), "step {step}");
            assert_eq!(cache.verify_internal_consistency(), Ok(()), "step {step}");
        }
        assert!(cache.stats().evictions > 100 && cache.stats().hits > 100);
        assert!(
            shared_hints > 100 && reused_slots > 100,
            "{shared_hints} shared hints, {reused_slots} reused slots"
        );
        assert!(recent > 100, "{recent} found without an epoch");
    }

    #[test]
    fn lookups_and_evictions_equal_those_of_a_plain_list() {
        for policy in [EvictionPolicy::Fifo, EvictionPolicy::Lru] {
            compare_with_a_list(5, policy);
            compare_with_a_list(48, policy);
        }
    }

    #[test]
    fn a_recent_block_is_found_without_its_epoch_until_it_leaves() {
        let mut tracker = CodePageTracker::new(10);
        let mut cache = BlockCache::new(2, EvictionPolicy::Lru);
        // Two blocks have two hints, and bit 1 xor bit 13 of the PC says which.
        let (pc, mode, asid) = (0x1000, 5, 1);
        let add = |cache: &mut BlockCache<u32>, tracker: &CodePageTracker, pc: u64, value| {
            let key = tracker.key_for(pc, mode, asid);
            let _ = cache.insert(key, PageSpan::single(pc >> 10), value);
            assert_eq!(cache.get(&key), Some(&value));
            key
        };

        let key = add(&mut cache, &tracker, pc, 1);
        assert_eq!(recent(&mut cache, pc, mode, asid), Some((&key, &1)));
        assert_eq!(recent(&mut cache, pc, mode + 1, asid), None);
        assert_eq!(recent(&mut cache, pc, mode, asid + 1), None);
        assert_eq!(recent(&mut cache, pc + 2, mode, asid), None);

        // A find is a use, so the other block is the one that has to go.
        let other = add(&mut cache, &tracker, 0x2000, 2);
        assert!(recent(&mut cache, pc, mode, asid).is_some());
        let _ = add(&mut cache, &tracker, 0x3000, 3);
        assert_eq!(cache.peek(&other), None);

        // Each way to make a block stale takes it out.
        assert_eq!(cache.invalidate_write(&mut tracker, pc, 2), 1);
        assert_eq!(recent(&mut cache, pc, mode, asid), None);
        let fresh = add(&mut cache, &tracker, pc, 4);
        assert_ne!(fresh, key);
        assert_eq!(recent(&mut cache, pc, mode, asid), Some((&fresh, &4)));
        assert!(cache.invalidate_asid(&mut tracker, asid) > 0);
        assert_eq!(recent(&mut cache, pc, mode, asid), None);
        let _ = add(&mut cache, &tracker, pc, 5);
        cache.clear();
        assert_eq!(recent(&mut cache, pc, mode, asid), None);

        // Another block took the hint: still in the cache, but not found here.
        let key = add(&mut cache, &tracker, pc, 6);
        let place = cache.hint_index(pc);
        let rival = (1..0x1_0000)
            .map(|step| pc + 2 * step)
            .find(|&pc| cache.hint_index(pc) == place)
            .unwrap();
        let _ = add(&mut cache, &tracker, rival, 7);
        assert_eq!(recent(&mut cache, pc, mode, asid), None);
        assert_eq!(cache.peek(&key), Some(&6));
    }

    #[test]
    fn a_slot_gives_its_block_until_the_block_leaves() {
        let mut tracker = CodePageTracker::new(10);
        let mut cache = BlockCache::new(2, EvictionPolicy::Lru);
        let first = tracker.key_for(0x1000, 0, 0);
        let second = tracker.key_for(0x2000, 0, 0);
        let _ = cache.insert(first, PageSpan::single(4), 1_u32);
        let _ = cache.insert(second, PageSpan::single(8), 2);

        let slot = cache.slot(&first).unwrap();
        assert_eq!(cache.entry(slot), Some((&first, &1)));
        assert_eq!(cache.stats().hits, 0);
        *cache.value_mut(slot).unwrap() = 3;
        assert_eq!(cache.find(&first), Some(slot));
        assert_eq!(cache.stats().hits, 1);
        assert_eq!(cache.entry(slot), Some((&first, &3)));

        // A block that leaves takes only its own slot with it.
        let other = cache.slot(&second).unwrap();
        assert_eq!(cache.invalidate_write(&mut tracker, 0x1000, 2), 1);
        assert_eq!(cache.entry(slot), None);
        assert_eq!(cache.value_mut(slot), None);
        assert_eq!(cache.slot(&first), None);
        assert_eq!(cache.entry(other), Some((&second, &2)));
        cache.clear();
        assert_eq!(cache.entry(other), None);
    }

    #[test]
    fn surgical_invalidation_handles_multi_page_spans_asids_and_wraparound() {
        let mut tracker = CodePageTracker::new(10); // 1 KiB pages
        let mut cache = BlockCache::new(16, EvictionPolicy::Lru);

        // Block spanning page 4 and page 5 under ASID 1.
        let span_a = tracker.span_for_range(0x13F0, 0x20);
        assert_eq!(
            span_a,
            PageSpan {
                first_page: 4,
                page_count: 2
            }
        );
        let key_a = tracker.key_for_span(0x13F0, 0, 1, span_a);
        cache.insert(key_a, span_a, 100_u32);

        // Unrelated block on page 8 under ASID 2.
        let span_b = PageSpan::single(8);
        let key_b = tracker.key_for_span(0x2000, 0, 2, span_b);
        cache.insert(key_b, span_b, 200_u32);

        // Writing into page 5 invalidates key_a (second page of span) but leaves key_b.
        assert_eq!(cache.invalidate_write(&mut tracker, 0x1404, 4), 1);
        assert_eq!(cache.peek(&key_a), None);
        assert_eq!(cache.peek(&key_b), Some(&200));
        assert_eq!(cache.verify_internal_consistency(), Ok(()));
        // Effective epoch for page 5 increased, so a fresh key differs from key_a.
        assert_ne!(tracker.key_for_span(0x13F0, 0, 1, span_a), key_a);

        // ASID invalidation removes ASID 2 without touching ASID 3.
        let key_c = tracker.key_for(0x3000, 0, 3);
        cache.insert(key_c, PageSpan::single(12), 300_u32);
        assert_eq!(cache.invalidate_asid(&mut tracker, 2), 1);
        assert_eq!(cache.peek(&key_b), None);
        assert_eq!(cache.peek(&key_c), Some(&300));
        assert_eq!(cache.verify_internal_consistency(), Ok(()));

        // Epoch wraparound forces a clean full flush and resets to INITIAL.
        tracker.set_current_epoch_for_test(u32::MAX);
        assert_eq!(cache.invalidate_write(&mut tracker, 0x9000, 4), 1);
        assert!(cache.is_empty());
        assert_eq!(tracker.global_epoch(), InvalidationEpoch::INITIAL);
        assert_eq!(cache.verify_internal_consistency(), Ok(()));
    }

    #[test]
    fn removal_log_hands_out_each_removed_block_once() {
        let mut tracker = CodePageTracker::new(12);
        let mut cache = BlockCache::new(2, EvictionPolicy::Fifo);
        let insert = |cache: &mut BlockCache<u32>, tracker: &CodePageTracker, page: u64, value| {
            let key = tracker.key_for(page << 12, 0, 7);
            let _ = cache.insert(key, PageSpan::single(page), value);
            key
        };
        let drain = |cache: &mut BlockCache<u32>| {
            let mut out = alloc::vec::Vec::new();
            while let Some(value) = cache.pop_removed() {
                out.push(value);
            }
            out.sort_unstable();
            out
        };

        // Off by default: nothing is kept.
        insert(&mut cache, &tracker, 1, 10);
        insert(&mut cache, &tracker, 1, 11);
        assert!(drain(&mut cache).is_empty());

        cache.set_removal_log(true);
        // Replacement under the same key.
        insert(&mut cache, &tracker, 1, 12);
        assert_eq!(drain(&mut cache), [11]);
        // Eviction at capacity.
        insert(&mut cache, &tracker, 2, 20);
        insert(&mut cache, &tracker, 3, 30);
        assert_eq!(drain(&mut cache), [12]);
        // A write to one page.
        assert_eq!(cache.invalidate_write(&mut tracker, 2 << 12, 4), 1);
        assert_eq!(drain(&mut cache), [20]);
        // An explicit removal belongs to the caller.
        let key = insert(&mut cache, &tracker, 4, 40);
        assert_eq!(cache.remove(&key), Some(40));
        assert!(drain(&mut cache).is_empty());
        // An address space.
        insert(&mut cache, &tracker, 5, 50);
        assert_eq!(cache.invalidate_asid(&mut tracker, 7), 2);
        assert_eq!(drain(&mut cache), [30, 50]);
        assert!(!cache.take_flush());

        // A flush is one event, and it takes over what was still in the log.
        insert(&mut cache, &tracker, 6, 60);
        let _ = cache.invalidate_write(&mut tracker, 6 << 12, 4);
        insert(&mut cache, &tracker, 6, 61);
        assert_eq!(cache.invalidate_all(&mut tracker), 1);
        assert!(cache.take_flush());
        assert!(!cache.take_flush());
        assert!(drain(&mut cache).is_empty());

        // A write that wraps the epoch counter is a flush too.
        insert(&mut cache, &tracker, 8, 80);
        tracker.set_current_epoch_for_test(u32::MAX);
        assert_eq!(cache.invalidate_write(&mut tracker, 9 << 12, 4), 1);
        assert!(cache.take_flush());
        assert!(drain(&mut cache).is_empty());
        assert_eq!(cache.verify_internal_consistency(), Ok(()));
    }

    #[test]
    fn page_span_includes_u64_max_page_and_invalidates_cleanly() {
        let span = PageSpan::single(u64::MAX);
        assert!(span.contains_page(u64::MAX));
        assert_eq!(
            span.pages().collect::<alloc::vec::Vec<_>>(),
            alloc::vec![u64::MAX]
        );

        let mut tracker = CodePageTracker::new(0);
        let mut cache = BlockCache::new(4, EvictionPolicy::Lru);
        let key = tracker.key_for_span(u64::MAX, 0, 0, span);
        assert_eq!(cache.insert(key, span, 77_u32), None);
        assert_eq!(cache.get(&key), Some(&77));
        assert_eq!(cache.invalidate_write(&mut tracker, u64::MAX, 1), 1);
        assert_eq!(cache.peek(&key), None);
        assert_ne!(tracker.key_for_span(u64::MAX, 0, 0, span), key);
        assert_eq!(cache.verify_internal_consistency(), Ok(()));
    }
}
