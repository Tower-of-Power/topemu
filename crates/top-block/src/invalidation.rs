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
//! 2. **Bounded deterministic eviction.** [`BlockCache`] uses ordered
//!    `BTreeMap` indices and a logical access counter for [`EvictionPolicy::Fifo`]
//!    and [`EvictionPolicy::Lru`], with zero randomised hashing or host-address
//!    dependence.
//! 3. **Zero-leak secondary indices.** Page-to-key and ASID-to-key reverse
//!    indices are pruned synchronously on every removal, eviction, and surgical
//!    invalidation.
//! 4. **Every removal can be seen.** With [`BlockCache::set_removal_log`] on,
//!    each block that leaves the cache is handed out exactly once: by
//!    [`BlockCache::pop_removed`], or by [`BlockCache::take_flush`] when the
//!    whole cache was emptied. An owner of resources outside the cache, such as
//!    native code, frees them from there.
//! 5. **Transient only.** Nothing in this module enters `top-state` or
//!    savestate hashes.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §3

use alloc::collections::BTreeMap;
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

#[derive(Clone, Debug)]
struct CacheEntry<V> {
    value: V,
    span: PageSpan,
    order_seq: u64,
}

/// Bounded, deterministic block cache with O(pages touched) surgical
/// invalidation and O(1) ASID/global invalidation (ADR-0095 §3.2–3.3).
#[derive(Clone, Debug)]
pub struct BlockCache<V> {
    capacity: usize,
    policy: EvictionPolicy,
    next_seq: u64,
    entries: BTreeMap<BlockKey, CacheEntry<V>>,
    eviction_order: BTreeMap<u64, BlockKey>,
    page_index: BTreeMap<u64, Vec<BlockKey>>,
    asid_index: BTreeMap<u16, Vec<BlockKey>>,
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
            next_seq: 0,
            entries: BTreeMap::new(),
            eviction_order: BTreeMap::new(),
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
        self.entries.get(key).map(|entry| &entry.value)
    }

    /// Looks up `key`, updating hit/miss counters and (under
    /// [`EvictionPolicy::Lru`]) refreshing its deterministic recency rank.
    pub fn get(&mut self, key: &BlockKey) -> Option<&V> {
        if !self.entries.contains_key(key) {
            self.stats.misses = self.stats.misses.saturating_add(1);
            return None;
        }
        self.stats.hits = self.stats.hits.saturating_add(1);
        if self.policy == EvictionPolicy::Lru {
            self.touch_lru(*key);
        }
        self.entries.get(key).map(|entry| &entry.value)
    }

    /// Mutable version of [`Self::peek`].
    pub fn peek_mut(&mut self, key: &BlockKey) -> Option<&mut V> {
        self.entries.get_mut(key).map(|entry| &mut entry.value)
    }

    /// Mutable version of [`Self::get`].
    pub fn get_mut(&mut self, key: &BlockKey) -> Option<&mut V> {
        if !self.entries.contains_key(key) {
            self.stats.misses = self.stats.misses.saturating_add(1);
            return None;
        }
        self.stats.hits = self.stats.hits.saturating_add(1);
        if self.policy == EvictionPolicy::Lru {
            self.touch_lru(*key);
        }
        self.entries.get_mut(key).map(|entry| &mut entry.value)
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

        let seq = self.alloc_seq();
        self.entries.insert(
            key,
            CacheEntry {
                value,
                span,
                order_seq: seq,
            },
        );
        self.eviction_order.insert(seq, key);
        for page in span.pages() {
            self.page_index.entry(page).or_default().push(key);
        }
        self.asid_index.entry(key.asid).or_default().push(key);
        self.stats.insertions = self.stats.insertions.saturating_add(1);
        evicted
    }

    /// Removes `key` and prunes all secondary page and ASID index entries.
    pub fn remove(&mut self, key: &BlockKey) -> Option<V> {
        let entry = self.entries.remove(key)?;
        self.eviction_order.remove(&entry.order_seq);
        self.remove_from_page_index(*key, entry.span);
        self.remove_from_asid_index(*key);
        Some(entry.value)
    }

    /// Clears all entries and secondary indices (call on reset or savestate
    /// load).
    pub fn clear(&mut self) {
        let count = self.entries.len() as u64;
        self.entries.clear();
        self.eviction_order.clear();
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
            if let Some(entry) = self.entries.remove(&key) {
                self.eviction_order.remove(&entry.order_seq);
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
            if let Some(entry) = self.entries.remove(&key) {
                self.eviction_order.remove(&entry.order_seq);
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
        if self.entries.len() != self.eviction_order.len() {
            return Err("entries and eviction_order length mismatch");
        }
        if self.entries.len() > self.capacity {
            return Err("entries exceeded capacity");
        }
        for (&seq, &key) in &self.eviction_order {
            let Some(entry) = self.entries.get(&key) else {
                return Err("eviction_order references missing entry");
            };
            if entry.order_seq != seq {
                return Err("eviction_order sequence mismatch");
            }
        }
        for (&page, keys) in &self.page_index {
            if keys.is_empty() {
                return Err("empty page_index bucket leaked");
            }
            for &key in keys {
                let Some(entry) = self.entries.get(&key) else {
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

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }

    fn touch_lru(&mut self, key: BlockKey) {
        let new_seq = self.alloc_seq();
        if let Some(entry) = self.entries.get_mut(&key) {
            let old_seq = entry.order_seq;
            entry.order_seq = new_seq;
            self.eviction_order.remove(&old_seq);
            self.eviction_order.insert(new_seq, key);
        }
    }

    fn evict_one(&mut self) -> Option<BlockKey> {
        let (_, key) = self.eviction_order.pop_first()?;
        if let Some(entry) = self.entries.remove(&key) {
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
            keys.retain(|&k| k != key);
            remove_bucket = keys.is_empty();
        }
        if remove_bucket {
            self.asid_index.remove(&key.asid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockCache, CodePageTracker, EvictionPolicy, InvalidationEpoch, PageSpan};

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
