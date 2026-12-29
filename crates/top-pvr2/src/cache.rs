// SPDX-License-Identifier: MPL-2.0
//! # Decoded texture cache (`PVR-23`)
//!
//! ## Fast-path contract (`docs/process/FAST-PATHS.md`)
//!
//! - **Exact model replaced:** per-texel VRAM decode in
//!   [`crate::texture::Texture::texel`] and
//!   [`crate::texture::Texture::bump_angles`] (twiddling, VQ code-book
//!   indirection, mip-level offset calculation, `YUV422` pair decode, palette
//!   lookup, and bit expansion). Filtering, coordinate addressing (`clamp`,
//!   `flip`, `wrap`), `HALF_OFFSET` texel-centre shift, `ignore_texture_alpha`,
//!   bump-map lighting against per-pixel `[K1, K2, K3, Q]`, and two-pass
//!   trilinear weighting still execute the exact model in [`crate::texture`].
//! - **Class:** **Proved** — every cached level is populated directly from the
//!   exact [`crate::texture::Texture`] decoder and validated pixel-for-pixel
//!   against the uncached renderer across all specification picture fixtures.
//! - **Guard condition:** a cached [`CachedLevel`] equals the exact model
//!   whenever:
//!   1. All 64-bit wide VRAM bytes in the level's address span (and the
//!      2048-byte VQ code book when compressed) are unchanged since decode —
//!      maintained by invoking [`TextureCache::invalidate_vram_range`],
//!      [`TextureCache::invalidate_vram_page`],
//!      [`TextureCache::invalidate_vram_narrow_range`], or
//!      [`TextureCache::invalidate_all`] on texture-memory writes.
//!   2. For paletted formats (`Palette4` / `Palette8`), the entries in the
//!      texture's palette bank are unchanged since decode — maintained by
//!      invoking [`TextureCache::invalidate_palette_entry`] or
//!      [`TextureCache::invalidate_palette`] on `PALETTE_RAM` writes.
//!      (`PAL_RAM_CTRL` format bits are part of [`TextureKey`].)
//!   3. The decoded level fits within [`TextureCache::max_bytes`]; any texture
//!      level larger than the cache budget bypasses insertion and falls back
//!      directly to uncached [`crate::texture::Texture`] sampling.
//! - **Determinism:** uses `alloc::collections::BTreeMap` and a monotonic access
//!   counter (`u64`) for LRU eviction; no wall-clock time, randomness, hash
//!   seed, or thread timing is ever consulted. Never keyed by title.
//! - **Switch-off:** [`crate::frame::render`] and [`crate::frame::render_with`]
//!   always run the uncached exact model without consulting [`TextureCache`].
//!
//! ## Overview
//!
//! [`TextureCache`] stores decoded `ARGB8888` texels (or raw `(S, R)` polar
//! angles for [`PixelFormat::BumpMap`]) per mip level, keyed by [`TextureKey`]
//! (`TextureControl`, level `[width, height]`, stride, mip level, palette
//! format, and [`VramGeometry`]). VRAM is tracked in 4 KiB pages
//! ([`VRAM_PAGE_BYTES`]) across both Dreamcast (`8 MiB`, 2048 pages) and NAOMI
//! (`16 MiB`, 4096 pages), and `PALETTE_RAM` is tracked across its 64 banks of
//! 16 entries (1024 entries total).
//!
//! ## References
//!
//! 1. `docs/process/FAST-PATHS.md` (fast-path derivation, guard, and
//!    equivalence contract).
//! 2. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    2 September 1999: §§3.6, 3.7.9.3, and 8.4.2.
//! 3. `docs/research/naomi/README.md` §§1, 3 and
//!    `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM geometry).

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use top_pvr2_format::VramGeometry;
use top_pvr2_format::param::TextureControl;
use top_pvr2_format::texture::{BANK_SIZE, NAOMI_SIZE, PixelFormat, VQ_CODEBOOK_BYTES};

use crate::texture::{Colour, Texture, bump_colour};

/// Granularity of VRAM page invalidation in bytes (4 KiB).
pub const VRAM_PAGE_BYTES: u32 = 4096;

/// Default memory budget of [`TextureCache`] in decoded texel bytes (16 MiB).
pub const DEFAULT_CACHE_BUDGET_BYTES: usize = 16 * 1024 * 1024;

const VRAM_PAGE_SHIFT: u32 = 12;
const MAX_VRAM_PAGES: usize = (NAOMI_SIZE / VRAM_PAGE_BYTES) as usize;
const PALETTE_ENTRIES: u32 = 1024;
const PALETTE_BANK_ENTRIES: u32 = 16;
const PALETTE_BANKS: usize = (PALETTE_ENTRIES / PALETTE_BANK_ENTRIES) as usize;

/// Hit, miss, invalidation, and eviction counters for [`TextureCache`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Lookups satisfied from an already-decoded cached level.
    pub hits: u64,
    /// Lookups that required decoding from VRAM (including budget fallbacks).
    pub misses: u64,
    /// Cached entries discarded by VRAM or palette invalidation calls.
    pub invalidations: u64,
    /// Cached entries evicted deterministically to honour the byte budget.
    pub evictions: u64,
}

/// Complete, deterministic key identifying one decoded mip level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureKey {
    /// Raw texture control word (`mipmapped`, `vq`, format, scan order,
    /// palette selector, and base address).
    pub control: TextureControl,
    /// Width and height of this specific mip level in texels.
    pub size: [u32; 2],
    /// Line stride in texels for stride-selected raster textures, or `0`.
    pub stride: u32,
    /// Zero-based mip-map level (`0` = largest).
    pub mip_level: u32,
    /// `PAL_RAM_CTRL[1:0]` for paletted formats, or `0` for non-palette
    /// formats.
    pub palette_format: u8,
    /// Physical VRAM capacity (`8 MiB` Dreamcast or `16 MiB` NAOMI).
    pub geometry: VramGeometry,
}

impl TextureKey {
    /// Builds the cache key for the currently selected level of `texture`.
    #[must_use]
    pub const fn from_texture(texture: &Texture<'_>) -> Self {
        let control = texture.control();
        let stride = if texture.is_stride() {
            match texture.stride() {
                Some(width) => width,
                None => 0,
            }
        } else {
            0
        };
        let palette_format = if control.pixel_format().is_palette() {
            texture.snapshot().registers.palette_control.to_le_bytes()[0] & 3
        } else {
            0
        };
        Self {
            control,
            size: texture.size(),
            stride,
            mip_level: texture.mip_level(),
            palette_format,
            geometry: texture.snapshot().geometry(),
        }
    }

    const fn sort_tuple(&self) -> (u32, [u32; 2], u32, u32, u8, u32) {
        (
            self.control.0,
            self.size,
            self.stride,
            self.mip_level,
            self.palette_format,
            self.geometry.bytes(),
        )
    }
}

impl PartialOrd for TextureKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for TextureKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.sort_tuple().cmp(&other.sort_tuple())
    }
}

/// Decoded texels for one texture mip level.
///
/// For all colour formats each element stores `[A, R, G, B]` matching
/// [`Texture::texel`]. For [`PixelFormat::BumpMap`] each element stores
/// `[elevation, rotation, 0xFF, 0xFF]` matching [`Texture::bump_angles`], so
/// per-pixel lighting against `[K1, K2, K3, Q]` runs on the decoded angles
/// without re-reading VRAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedLevel {
    width: u32,
    height: u32,
    is_bump: bool,
    texels: Vec<Colour>,
}

impl CachedLevel {
    fn decode(texture: &Texture<'_>) -> Self {
        let [width, height] = texture.size();
        let is_bump = texture.format() == PixelFormat::BumpMap;
        let count = (width * height) as usize;
        let mut texels = Vec::with_capacity(count);
        for y in 0..height {
            for x in 0..width {
                let value = if is_bump {
                    let (elevation, rotation) = texture.bump_angles(x, y);
                    [elevation, rotation, 0xFF, 0xFF]
                } else {
                    texture.texel(x, y)
                };
                texels.push(value);
            }
        }
        Self {
            width,
            height,
            is_bump,
            texels,
        }
    }

    /// Width of this cached level in texels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height of this cached level in texels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Whether this level stores [`PixelFormat::BumpMap`] polar angles.
    #[must_use]
    pub const fn is_bump(&self) -> bool {
        self.is_bump
    }

    /// Decoded row-major texel buffer.
    #[must_use]
    pub fn texels(&self) -> &[Colour] {
        &self.texels
    }

    /// Size of the decoded texel buffer in bytes.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.texels.len() * core::mem::size_of::<Colour>()
    }

    /// Decoded `ARGB8888` texel at `(x, y)` (returns `[0xFF; 4]` for bump maps
    /// without offset parameters, matching [`Texture::texel`]).
    ///
    /// # Panics
    ///
    /// When `x >= self.width()` or `y >= self.height()`.
    #[must_use]
    pub fn texel(&self, x: u32, y: u32) -> Colour {
        if self.is_bump {
            [0xFF; 4]
        } else {
            self.texels[(y * self.width + x) as usize]
        }
    }

    /// Raw `(S, R)` bump-map polar angles at `(x, y)`.
    ///
    /// # Panics
    ///
    /// When `x >= self.width()` or `y >= self.height()`.
    #[must_use]
    pub fn bump_angles(&self, x: u32, y: u32) -> (u8, u8) {
        let entry = self.texels[(y * self.width + x) as usize];
        (entry[0], entry[1])
    }

    /// Decoded texel at `(x, y)` evaluated against bump-map offset parameters
    /// `[K1, K2, K3, Q]` when [`Self::is_bump`] is true.
    ///
    /// # Panics
    ///
    /// When `x >= self.width()` or `y >= self.height()`.
    #[must_use]
    pub fn bump_texel(&self, x: u32, y: u32, offset: Colour) -> Colour {
        if self.is_bump {
            let (elevation, rotation) = self.bump_angles(x, y);
            bump_colour(elevation, rotation, offset)
        } else {
            self.texel(x, y)
        }
    }
}

/// Up to two disjoint inclusive 4 KiB page intervals from one wrapped byte span.
#[derive(Clone, Copy, Debug)]
struct PageRanges {
    ranges: [(u16, u16); 2],
    count: usize,
}

impl PageRanges {
    fn as_slice(&self) -> &[(u16, u16)] {
        &self.ranges[..self.count]
    }
}

/// Up to four inclusive 4 KiB page intervals covering a cached level's VRAM
/// footprint (main/index span plus optional VQ code-book span, each wrapped).
#[derive(Clone, Copy, Debug, Default)]
struct PageFootprint {
    ranges: [(u16, u16); 4],
    count: usize,
}

impl PageFootprint {
    fn push_span(&mut self, start_byte: u32, len_bytes: u32, geometry: VramGeometry) {
        let span = page_ranges_for_span(start_byte, len_bytes, geometry);
        for &range in span.as_slice() {
            if self.count < self.ranges.len() {
                self.ranges[self.count] = range;
                self.count += 1;
            }
        }
    }

    fn contains_page(&self, page: u16) -> bool {
        self.ranges[..self.count]
            .iter()
            .any(|&(lo, hi)| (lo..=hi).contains(&page))
    }

    fn overlaps(&self, other: PageRanges) -> bool {
        self.ranges[..self.count].iter().any(|&(a_lo, a_hi)| {
            other
                .as_slice()
                .iter()
                .any(|&(b_lo, b_hi)| a_lo <= b_hi && b_lo <= a_hi)
        })
    }
}

#[derive(Debug)]
struct CacheEntry {
    level: CachedLevel,
    footprint: PageFootprint,
    /// `(first_bank, bank_count)` in `0..64` for paletted formats.
    palette_banks: Option<(u8, u8)>,
    last_used: u64,
}

/// Bounded, deterministic decoded-texture cache with surgical VRAM page and
/// palette invalidation.
#[derive(Debug)]
pub struct TextureCache {
    entries: BTreeMap<TextureKey, CacheEntry>,
    page_generations: Vec<u64>,
    palette_bank_generations: [u64; PALETTE_BANKS],
    palette_version: u64,
    used_bytes: usize,
    max_bytes: usize,
    access_clock: u64,
    stats: CacheStats,
}

impl Default for TextureCache {
    fn default() -> Self {
        Self::new()
    }
}

impl TextureCache {
    /// Creates an empty texture cache with [`DEFAULT_CACHE_BUDGET_BYTES`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_budget(DEFAULT_CACHE_BUDGET_BYTES)
    }

    /// Creates an empty texture cache bounded to `max_bytes` of decoded texel
    /// data.
    #[must_use]
    pub fn with_budget(max_bytes: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            page_generations: vec![0; MAX_VRAM_PAGES],
            palette_bank_generations: [0; PALETTE_BANKS],
            palette_version: 0,
            used_bytes: 0,
            max_bytes,
            access_clock: 0,
            stats: CacheStats::default(),
        }
    }

    /// Current hit, miss, invalidation, and eviction statistics.
    #[must_use]
    pub const fn stats(&self) -> CacheStats {
        self.stats
    }

    /// Resets [`Self::stats`] counters to zero without discarding cached data.
    pub fn reset_stats(&mut self) {
        self.stats = CacheStats::default();
    }

    /// Number of currently cached texture levels.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache currently holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total decoded texel bytes currently resident in the cache.
    #[must_use]
    pub const fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    /// Maximum decoded texel bytes permitted before deterministic LRU eviction.
    #[must_use]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Generation counter for 4 KiB VRAM page `page` (wrapped modulo 4096).
    #[must_use]
    pub fn page_generation(&self, page: u32) -> u64 {
        self.page_generations[(page & 0x0FFF) as usize]
    }

    /// Global palette invalidation version counter.
    #[must_use]
    pub const fn palette_version(&self) -> u64 {
        self.palette_version
    }

    /// Generation counter for 16-entry palette bank `bank` (`0..64`, masked).
    #[must_use]
    pub const fn palette_bank_generation(&self, bank: u32) -> u64 {
        self.palette_bank_generations[(bank & 0x3F) as usize]
    }

    /// Whether `key` is currently cached.
    #[must_use]
    pub fn contains(&self, key: &TextureKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Invalidates all cached texture levels overlapping 4 KiB wide-VRAM page
    /// `page` (wrapping modulo 2048 pages for Dreamcast 8 MiB entries and
    /// 4096 pages for NAOMI 16 MiB entries).
    pub fn invalidate_vram_page(&mut self, page: u32) {
        let naomi_page = page_index(u64::from(page & 0x0FFF));
        let dc_page = page_index(u64::from(page & 0x07FF));
        let slot = &mut self.page_generations[usize::from(naomi_page)];
        *slot = slot.wrapping_add(1);
        if self.entries.is_empty() {
            return;
        }
        let mut removed_bytes = 0_usize;
        let mut removed_count = 0_u64;
        self.entries.retain(|key, entry| {
            let target = match key.geometry {
                VramGeometry::Mib8 => dc_page,
                VramGeometry::Mib16 => naomi_page,
            };
            if entry.footprint.contains_page(target) {
                removed_bytes += entry.level.byte_len();
                removed_count += 1;
                false
            } else {
                true
            }
        });
        self.used_bytes = self.used_bytes.saturating_sub(removed_bytes);
        self.stats.invalidations += removed_count;
    }

    /// Invalidates all cached texture levels overlapping the 64-bit wide-VRAM
    /// byte range `[offset, offset + len)`, honouring both Dreamcast 8 MiB and
    /// NAOMI 16 MiB wrapping.
    pub fn invalidate_vram_range(&mut self, offset: u32, len: u32) {
        if len == 0 {
            return;
        }
        let naomi_ranges = page_ranges_for_span(offset, len, VramGeometry::NAOMI);
        for &(lo, hi) in naomi_ranges.as_slice() {
            for page in lo..=hi {
                let slot = &mut self.page_generations[usize::from(page)];
                *slot = slot.wrapping_add(1);
            }
        }
        if self.entries.is_empty() {
            return;
        }
        let dc_ranges = page_ranges_for_span(offset, len, VramGeometry::DREAMCAST);
        let mut removed_bytes = 0_usize;
        let mut removed_count = 0_u64;
        self.entries.retain(|key, entry| {
            let affected = match key.geometry {
                VramGeometry::Mib8 => dc_ranges,
                VramGeometry::Mib16 => naomi_ranges,
            };
            if entry.footprint.overlaps(affected) {
                removed_bytes += entry.level.byte_len();
                removed_count += 1;
                false
            } else {
                true
            }
        });
        self.used_bytes = self.used_bytes.saturating_sub(removed_bytes);
        self.stats.invalidations += removed_count;
    }

    /// Invalidates all cached texture levels overlapping a write to the 32-bit
    /// narrow VRAM view `[offset, offset + len)` under `geometry`.
    pub fn invalidate_vram_narrow_range(&mut self, offset: u32, len: u32, geometry: VramGeometry) {
        if len == 0 {
            return;
        }
        if u64::from(len) >= u64::from(geometry.bytes()) {
            self.invalidate_vram_range(0, geometry.bytes());
            return;
        }
        let mut current = offset;
        let mut remaining = len;
        while remaining > 0 {
            let wrapped = geometry.wrap(current);
            let bank_end = (wrapped & !(BANK_SIZE - 1)) + BANK_SIZE;
            let chunk = remaining.min(bank_end - wrapped);
            let first_wide = geometry.view32_to_view64(wrapped);
            let last_wide = geometry.view32_to_view64(wrapped + chunk - 1);
            self.invalidate_vram_range(first_wide, last_wide - first_wide + 1);
            current = current.wrapping_add(chunk);
            remaining -= chunk;
        }
    }

    /// Invalidates every cached palette-dependent texture level.
    pub fn invalidate_palette(&mut self) {
        self.palette_version = self.palette_version.wrapping_add(1);
        for generation in &mut self.palette_bank_generations {
            *generation = generation.wrapping_add(1);
        }
        if self.entries.is_empty() {
            return;
        }
        let mut removed_bytes = 0_usize;
        let mut removed_count = 0_u64;
        self.entries.retain(|_, entry| {
            if entry.palette_banks.is_some() {
                removed_bytes += entry.level.byte_len();
                removed_count += 1;
                false
            } else {
                true
            }
        });
        self.used_bytes = self.used_bytes.saturating_sub(removed_bytes);
        self.stats.invalidations += removed_count;
    }

    /// Invalidates only cached palette-dependent texture levels whose palette
    /// bank contains `PALETTE_RAM` entry `index` (`0..1024`).
    pub fn invalidate_palette_entry(&mut self, index: u32) {
        if index >= PALETTE_ENTRIES {
            return;
        }
        let bank = (index / PALETTE_BANK_ENTRIES).to_le_bytes()[0];
        self.palette_version = self.palette_version.wrapping_add(1);
        let slot = &mut self.palette_bank_generations[usize::from(bank)];
        *slot = slot.wrapping_add(1);
        if self.entries.is_empty() {
            return;
        }
        let mut removed_bytes = 0_usize;
        let mut removed_count = 0_u64;
        self.entries.retain(|_, entry| {
            let hit = entry
                .palette_banks
                .is_some_and(|(start, count)| (start..start + count).contains(&bank));
            if hit {
                removed_bytes += entry.level.byte_len();
                removed_count += 1;
                false
            } else {
                true
            }
        });
        self.used_bytes = self.used_bytes.saturating_sub(removed_bytes);
        self.stats.invalidations += removed_count;
    }

    /// Clears all cached texture levels and bumps all page and palette
    /// generations.
    pub fn invalidate_all(&mut self) {
        for generation in &mut self.page_generations {
            *generation = generation.wrapping_add(1);
        }
        self.palette_version = self.palette_version.wrapping_add(1);
        for generation in &mut self.palette_bank_generations {
            *generation = generation.wrapping_add(1);
        }
        let removed = u64::try_from(self.entries.len()).unwrap_or(u64::MAX);
        self.entries.clear();
        self.used_bytes = 0;
        self.stats.invalidations += removed;
    }

    /// Returns the decoded [`CachedLevel`] for `texture`'s active mip level,
    /// populating the cache on a miss.
    ///
    /// Returns `None` when the decoded level exceeds [`Self::max_bytes`], in
    /// which case the caller falls back to uncached exact sampling.
    pub fn get_or_decode(&mut self, texture: &Texture<'_>) -> Option<&CachedLevel> {
        let key = TextureKey::from_texture(texture);
        if let Some(entry) = self.entries.get_mut(&key) {
            self.access_clock = self.access_clock.wrapping_add(1);
            entry.last_used = self.access_clock;
            self.stats.hits += 1;
        } else {
            self.stats.misses += 1;
            let needed = level_byte_size(key.size);
            if needed > self.max_bytes {
                return None;
            }
            self.evict_for(needed);
            let level = CachedLevel::decode(texture);
            let footprint = compute_footprint(texture);
            let palette_banks = palette_bank_span(key.control);
            self.access_clock = self.access_clock.wrapping_add(1);
            self.used_bytes += level.byte_len();
            self.entries.insert(
                key,
                CacheEntry {
                    level,
                    footprint,
                    palette_banks,
                    last_used: self.access_clock,
                },
            );
        }
        self.entries.get(&key).map(|entry| &entry.level)
    }

    fn evict_for(&mut self, needed: usize) {
        while self.used_bytes.saturating_add(needed) > self.max_bytes {
            let Some((&victim_key, _)) =
                self.entries.iter().min_by_key(|(_, entry)| entry.last_used)
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                self.used_bytes = self.used_bytes.saturating_sub(removed.level.byte_len());
                self.stats.evictions += 1;
            }
        }
    }
}

fn level_byte_size([width, height]: [u32; 2]) -> usize {
    (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(core::mem::size_of::<Colour>())
}

fn page_index(value: u64) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

fn page_ranges_for_span(offset: u32, len: u32, geometry: VramGeometry) -> PageRanges {
    if len == 0 {
        return PageRanges {
            ranges: [(0, 0); 2],
            count: 0,
        };
    }
    let capacity = u64::from(geometry.bytes());
    let max_page = page_index((capacity - 1) >> VRAM_PAGE_SHIFT);
    if u64::from(len) >= capacity {
        return PageRanges {
            ranges: [(0, max_page), (0, 0)],
            count: 1,
        };
    }
    let start = u64::from(offset) & (capacity - 1);
    let end = start + u64::from(len) - 1;
    let first_page = page_index(start >> VRAM_PAGE_SHIFT);
    if end < capacity {
        let last_page = page_index(end >> VRAM_PAGE_SHIFT);
        PageRanges {
            ranges: [(first_page, last_page), (0, 0)],
            count: 1,
        }
    } else {
        let wrapped_last = page_index((end - capacity) >> VRAM_PAGE_SHIFT);
        if wrapped_last >= first_page {
            PageRanges {
                ranges: [(0, max_page), (0, 0)],
                count: 1,
            }
        } else {
            PageRanges {
                ranges: [(first_page, max_page), (0, wrapped_last)],
                count: 2,
            }
        }
    }
}

fn compute_footprint(texture: &Texture<'_>) -> PageFootprint {
    let mut footprint = PageFootprint::default();
    let geometry = texture.snapshot().geometry();
    let control = texture.control();
    let base = control.address().wrapping_shl(3);
    let [width, height] = texture.size();
    let format = control.pixel_format();

    if let Some(stride) = texture.stride() {
        let texels = height
            .saturating_sub(1)
            .saturating_mul(stride)
            .saturating_add(width);
        footprint.push_span(base, texels.saturating_mul(2), geometry);
        return footprint;
    }

    let start = texture.level_start_texel();
    let count = width.saturating_mul(height);
    if control.vq() {
        footprint.push_span(base, VQ_CODEBOOK_BYTES, geometry);
        let texels_per_entry = format.vq_texels_per_entry();
        let first_index = start / texels_per_entry;
        let last_index = start.saturating_add(count.saturating_sub(1)) / texels_per_entry;
        let index_start = base
            .wrapping_add(VQ_CODEBOOK_BYTES)
            .wrapping_add(first_index);
        let index_len = last_index - first_index + 1;
        footprint.push_span(index_start, index_len, geometry);
    } else {
        let (byte_start, byte_len) = match format.bits_per_texel() {
            16 => (start.saturating_mul(2), count.saturating_mul(2)),
            8 => (start, count),
            _ => {
                let first = start >> 1;
                let last = start.saturating_add(count.saturating_sub(1)) >> 1;
                (first, last - first + 1)
            }
        };
        footprint.push_span(base.wrapping_add(byte_start), byte_len, geometry);
    }
    footprint
}

const fn palette_bank_span(control: TextureControl) -> Option<(u8, u8)> {
    match control.pixel_format() {
        PixelFormat::Palette4 => Some((control.palette_selector4().to_le_bytes()[0], 1)),
        PixelFormat::Palette8 => Some((control.palette_selector8().to_le_bytes()[0] * 16, 16)),
        _ => None,
    }
}
