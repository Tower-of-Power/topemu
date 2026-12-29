// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` host GPU texture & palette atlas (`GPU-02`)
//!
//! ## Overview
//!
//! Decodes and packs `PowerVR2` textures referenced by translated draw calls
//! into a deterministic host-side RGBA8 texture table and optional shelf-packed
//! [`AtlasSheet`]. All texel decoding (twiddling, raster/stride layout, VQ
//! code-book indirection, 4-bit and 8-bit `PALETTE_RAM` lookup under
//! `PAL_RAM_CTRL`, `YUV422` conversion, bit expansion, and mip-map base-level
//! addressing) reuses [`top_pvr2::texture::Texture`] and
//! [`top_pvr2::cache::TextureCache`] directly so GPU texture extraction stays
//! bit-exact with the `top-pvr2` software reference without duplicating decode
//! arithmetic.
//!
//! Host GPU textures, atlas sheets, and dirty-invalidation keys live strictly
//! outside `top-core` and are never serialized into savestates (`ADR-0096` §3).
//!
//! ## Supported formats
//!
//! | Format | Storage layouts | Notes |
//! |---|---|---|
//! | `ARGB1555` / `Reserved` | Twiddled, raster, stride, VQ, mip-map | Code 7 decoded as `ARGB1555` (U-5222) |
//! | `RGB565` | Twiddled, raster, stride, VQ, mip-map | Alpha expanded to `255` |
//! | `ARGB4444` | Twiddled, raster, stride, VQ, mip-map | MSB-replicated twiddled, zero-filled raster |
//! | `YUV422` | Twiddled, raster, stride, VQ, mip-map | `1×1` mip level decoded as `RGB565` |
//! | `Palette4` | Twiddled, VQ, mip-map | 64 banks × 16 entries via `PAL_RAM_CTRL` |
//! | `Palette8` | Twiddled, VQ, mip-map | 4 banks × 256 entries via `PAL_RAM_CTRL` |
//! | `BumpMap` | Twiddled, raster, stride, VQ, mip-map | Unlit fallback `[255; 4]` matches `Texture::texel` |
//!
//! ## Behaviour and quirks
//!
//! 1. **Bit expansion matches `top-pvr2`.** Twiddled textures replicate MSBs
//!    into low bits; raster/stride textures zero-fill low bits; 1-bit alpha
//!    expands to `0` or `255` in both (`crates/top-pvr2/src/texture.rs:804-836`).
//! 2. **Clamping wins over flipping.** When both `TSP.clamp` and `TSP.flip`
//!    are set on an axis, addressing maps to [`TextureAddressMode::Clamp`];
//!    otherwise `flip` maps to [`TextureAddressMode::Mirror`] and neither maps
//!    to [`TextureAddressMode::Repeat`] (`crates/top-pvr2/src/texture.rs:744-755`).
//! 3. **Non-mipmapped trilinear degrades to point.** `FilterMode::TrilinearA`
//!    and `FilterMode::TrilinearB` map to [`TextureFilter3d::Point`] when
//!    mip-mapping is inactive (including raster and stride textures, which
//!    ignore the mip-map bit; `crates/top-pvr2/src/texture.rs:644-656`).
//! 4. **Deterministic `texture_id` assignment.** Every binding id is derived
//!    from an FNV-1a 64-bit digest of its canonical texture key and sampler
//!    descriptor, stored in `BTreeMap`s with deterministic collision probing.
//!    Decoded RGBA8 texels are deduplicated by [`TextureKey`] across distinct
//!    sampler bindings.
//! 5. **Surgical VRAM & palette invalidation.** Page-granularity wide/narrow
//!    VRAM invalidation (4 KiB pages) and bank-granularity palette invalidation
//!    (64 banks of 16 entries) delegate to [`TextureCache`] so untouched
//!    textures remain resident across frames.
//!
//! ## Known unknowns
//!
//! - `U-5223` (internal ISP/TSP precision and `YUV422` chroma rounding)
//! - `U-5239` (mip-map level selection and bump-map equations)
//! - `U-5246` (bump-map and `YUV422` pipeline edges)
//! - `U-5247` (`SuperSample` and trilinear weighting edges)
//! - `U-5841` (16 MiB NAOMI narrow VRAM view page/bank layout)
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md` (§§1–3)
//! 2. `crates/top-pvr2/src/texture.rs:1-950`
//! 3. `crates/top-pvr2/src/cache.rs:1-731`
//! 4. `crates/top-pvr2-format/src/texture.rs:1-308`

#![forbid(unsafe_code)]

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use top_pvr2::cache::{DEFAULT_CACHE_BUDGET_BYTES, TextureCache, TextureKey};
use top_pvr2::scene::Snapshot;
use top_pvr2::texture::{PixelFormat, Texture};
use top_pvr2_format::param::{
    FilterMode as Pvr2FilterMode, IspTspWord, ShadeMode as Pvr2ShadeMode, TextureControl, TspWord,
};
use top_pvr2_format::{VramGeometry, bit};

use crate::Rect;
use crate::draw3d::{
    BoundTextureRef, MipLevelRef, MipmapParams3d, TextureAddressMode, TextureBindingLookup,
    TextureCombineMode, TextureFilter3d, TextureSampler3d,
};

const FNV_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01B3;

/// Host-side dirty-invalidation key attached to a decoded `PowerVR2` texture.
///
/// Never serialized into savestates or hashed into savestate identity
/// (`ADR-0096` §3). A host GPU backend compares this key against its uploaded
/// texture revision to detect VRAM or palette writes without re-hashing memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirtyInvalidationKey {
    /// Monotonic atlas invalidation epoch when this entry was decoded.
    pub decode_epoch: u64,
    /// Per-key revision counter incremented whenever this key is re-decoded
    /// after invalidation or eviction.
    pub revision: u64,
    /// Global `PALETTE_RAM` version at decode time.
    pub palette_version: u64,
    /// `PAL_RAM_CTRL[1:0]` format code (`0..=3`, or `0` for non-paletted).
    pub palette_format: u8,
    /// Physical VRAM geometry (`8 MiB` Dreamcast or `16 MiB` NAOMI).
    pub vram_geometry: VramGeometry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DecodedMipLevel {
    width: u32,
    height: u32,
    rgba8: Vec<u8>,
}

/// Decoded RGBA8 host-side texture payload deduplicated by [`TextureKey`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuTextureEntry {
    /// Canonical `top-pvr2` key identifying this texture's base level.
    pub key: TextureKey,
    /// Base-level width in texels (`8..=1024`).
    pub width: u32,
    /// Base-level height in texels (`8..=1024`).
    pub height: u32,
    /// Number of stored mip-map levels (`1` for non-mipmapped textures).
    pub mip_levels: u32,
    /// Source `PowerVR2` pixel format at the base level.
    pub pixel_format: PixelFormat,
    /// Whether the source texture was stored in twiddled Morton order.
    pub twiddled: bool,
    /// Whether VQ codebook compression was active.
    pub vq: bool,
    /// Line stride in texels for stride-selected raster textures, if active.
    pub stride: Option<u32>,
    /// Tightly packed row-major RGBA8 texels (`width * height * 4` bytes).
    pub rgba8: Vec<u8>,
    /// Dirty-invalidation metadata for host GPU upload tracking.
    pub invalidation: DirtyInvalidationKey,
    /// Decoded sub-levels `1..mip_levels` (empty when non-mipmapped).
    mip_chain: Vec<DecodedMipLevel>,
    /// Cache keys for `mip_chain` so VRAM invalidation catches sub-level edits.
    mip_keys: Vec<TextureKey>,
}

impl GpuTextureEntry {
    fn byte_len(&self) -> usize {
        self.rgba8.len() + self.mip_chain.iter().map(|m| m.rgba8.len()).sum::<usize>()
    }

    /// Return the decoded RGBA8 texel at `(x, y)`, or `None` if out of bounds.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let slice = self.rgba8.get(offset..offset + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }

    /// Return `(width, height, rgba8)` for mip-map `level` (`0` = base level),
    /// or `None` when `level >= self.mip_levels`.
    #[must_use]
    pub fn mip_level(&self, level: u32) -> Option<(u32, u32, &[u8])> {
        if level == 0 {
            return Some((self.width, self.height, &self.rgba8));
        }
        let idx = usize::try_from(level.checked_sub(1)?).ok()?;
        let sub = self.mip_chain.get(idx)?;
        Some((sub.width, sub.height, &sub.rgba8))
    }
}

/// Deterministic binding connecting a `DrawCommand::texture_id` to its decoded
/// [`GpuTextureEntry`] and sampler/filter/combine state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuTextureBinding {
    /// Deterministic opaque texture binding id stored on `DrawCommand::texture_id`.
    pub texture_id: u64,
    /// Underlying decoded texture key inside [`GpuTextureAtlas`].
    pub key: TextureKey,
    /// Base-level width in texels.
    pub width: u32,
    /// Base-level height in texels.
    pub height: u32,
    /// Number of stored mip-map levels (`1` for non-mipmapped textures).
    pub mip_levels: u32,
    /// Source `PowerVR2` filter mode (`Point`, `Bilinear`, `TrilinearA`, `TrilinearB`).
    pub pvr2_filter: Pvr2FilterMode,
    /// `TSP[11:8]` unsigned 2.2 fixed-point mip-map `D` adjust (`4` = `1.0`).
    pub mipmap_d_adjust: u8,
    /// `ISP/TSP[20]` (`dcalc_ctrl`): per-pixel mip-map `D` calculation mode.
    pub dcalc_ctrl: bool,
    /// `TSP[12]` (`SuperSample` / anisotropic lookup bit).
    pub super_sample: bool,
    /// Backend-neutral 3D sampler and combine descriptor.
    pub sampler: TextureSampler3d,
    /// Dirty-invalidation metadata matching the underlying decoded entry.
    pub invalidation: DirtyInvalidationKey,
}

/// Deterministic shelf-packed RGBA8 atlas sheet holding all resident textures
/// from a [`GpuTextureAtlas`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasSheet {
    /// Sheet width in pixels.
    pub width: u32,
    /// Sheet height in pixels.
    pub height: u32,
    /// Tightly packed row-major RGBA8 sheet pixels (`width * height * 4` bytes).
    pub rgba8: Vec<u8>,
    /// Pixel rectangle occupied by each packed [`TextureKey`].
    pub placements: BTreeMap<TextureKey, Rect>,
}

impl AtlasSheet {
    /// Return the RGBA8 pixel at `(x, y)` inside the packed sheet, or `None`
    /// if out of bounds.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let slice = self.rgba8.get(offset..offset + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }

    /// Look up the packed rectangle of `key` inside this sheet.
    #[must_use]
    pub fn placement(&self, key: &TextureKey) -> Option<Rect> {
        self.placements.get(key).copied()
    }
}

/// Hit, decode, binding, invalidation, and eviction counters for
/// [`GpuTextureAtlas`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtlasStats {
    pub texture_hits: u64,
    /// One miss per complete texture, irrespective of mip count.
    pub texture_decodes: u64,
    /// Resident RGBA8 level data including pinned entries and mip tails.
    pub rgba_bytes: usize,
    /// Separate decoded texel storage in the backing cache.
    pub cache_bytes: usize,
    pub cache_budget: usize,
    /// Number of multi-level uploads and total additional levels uploaded.
    pub mip_chains: u64,
    pub mip_levels_uploaded: u64,
    pub uploaded_bytes: u64,
    pub binding_hits: u64,
    pub binding_inserts: u64,
    pub invalidations: u64,
    pub evictions: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BindingSignature {
    key: TextureKey,
    address_u: u8,
    address_v: u8,
    filter: u8,
    combine: u8,
    pvr2_filter: u8,
    mipmap_d_adjust: u8,
    flags: u8,
}

impl BindingSignature {
    const fn new(
        key: TextureKey,
        sampler: TextureSampler3d,
        pvr2_filter: Pvr2FilterMode,
        mipmap_d_adjust: u8,
        dcalc_ctrl: bool,
        super_sample: bool,
    ) -> Self {
        let address_u = match sampler.address_u {
            TextureAddressMode::Repeat => 0,
            TextureAddressMode::Clamp => 1,
            TextureAddressMode::Mirror => 2,
        };
        let address_v = match sampler.address_v {
            TextureAddressMode::Repeat => 0,
            TextureAddressMode::Clamp => 1,
            TextureAddressMode::Mirror => 2,
        };
        let filter = match sampler.filter {
            TextureFilter3d::Point => 0,
            TextureFilter3d::Bilinear => 1,
            TextureFilter3d::Trilinear => 2,
        };
        let combine = match sampler.combine {
            TextureCombineMode::Decal => 0,
            TextureCombineMode::Modulate => 1,
            TextureCombineMode::DecalAlpha => 2,
            TextureCombineMode::ModulateAlpha => 3,
        };
        let pvr2_filter_code = match pvr2_filter {
            Pvr2FilterMode::Point => 0,
            Pvr2FilterMode::Bilinear => 1,
            Pvr2FilterMode::TrilinearA => 2,
            Pvr2FilterMode::TrilinearB => 3,
        };
        let flags = (sampler.ignore_texture_alpha as u8)
            | ((sampler.half_texel_offset as u8) << 1)
            | ((dcalc_ctrl as u8) << 2)
            | ((super_sample as u8) << 3);
        Self {
            key,
            address_u,
            address_v,
            filter,
            combine,
            pvr2_filter: pvr2_filter_code,
            mipmap_d_adjust,
            flags,
        }
    }

    fn deterministic_hash(self) -> u64 {
        let mut hash = FNV_OFFSET_BASIS;
        let mut feed = |bytes: &[u8]| {
            for &byte in bytes {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        };
        feed(&self.key.control.0.to_le_bytes());
        feed(&self.key.size[0].to_le_bytes());
        feed(&self.key.size[1].to_le_bytes());
        feed(&self.key.stride.to_le_bytes());
        feed(&self.key.mip_level.to_le_bytes());
        feed(&[self.key.palette_format]);
        feed(&self.key.geometry.bytes().to_le_bytes());
        feed(&[
            self.address_u,
            self.address_v,
            self.filter,
            self.combine,
            self.pvr2_filter,
            self.mipmap_d_adjust,
            self.flags,
        ]);
        if hash == 0 { 1 } else { hash }
    }
}

/// Deterministic host-side `PowerVR2` texture & palette atlas (`GPU-02`).
///
/// Reuses [`top_pvr2::cache::TextureCache`] for exact texel decoding and
/// surgical VRAM/palette dirty invalidation while maintaining deduplicated
/// RGBA8 payloads and deterministic `texture_id` bindings for `DrawList`
/// submission.
///
/// ## Frame lifecycle
///
/// Every texture bound during a frame is pinned in the atlas until
/// [`Self::begin_frame`] is called for the next frame (which
/// [`super::translate::translate_snapshot_with_atlas`] invokes automatically).
/// Pinning ensures `TextureCache` LRU evictions never drop a `texture_id`
/// mid-frame even when a single frame references more bytes than the cache
/// budget. Callers should follow the lifecycle:
/// **translate → submit → invalidate (on subsequent VRAM/palette writes) →
/// next frame**.
#[derive(Debug)]
pub struct GpuTextureAtlas {
    cache: TextureCache,
    entries: BTreeMap<TextureKey, GpuTextureEntry>,
    bindings: BTreeMap<u64, GpuTextureBinding>,
    binding_ids: BTreeMap<BindingSignature, u64>,
    pinned_keys: BTreeSet<TextureKey>,
    revisions: BTreeMap<TextureKey, u64>,
    epoch: u64,
    stats: AtlasStats,
    pub(super) binding_time: Option<std::time::Duration>,
}

impl Default for GpuTextureAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuTextureAtlas {
    /// Create an empty atlas using [`DEFAULT_CACHE_BUDGET_BYTES`] (`16 MiB`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_budget(DEFAULT_CACHE_BUDGET_BYTES)
    }

    /// Create an empty atlas backed by a [`TextureCache`] bounded to
    /// `max_bytes` of decoded texel storage.
    #[must_use]
    pub fn with_budget(max_bytes: usize) -> Self {
        Self {
            cache: TextureCache::with_budget(max_bytes),
            entries: BTreeMap::new(),
            bindings: BTreeMap::new(),
            binding_ids: BTreeMap::new(),
            pinned_keys: BTreeSet::new(),
            revisions: BTreeMap::new(),
            epoch: 0,
            stats: AtlasStats::default(),
            binding_time: None,
        }
    }

    /// Release texture pins held for the previous frame and evict any entries
    /// that were already dropped from the underlying [`TextureCache`].
    ///
    /// Called automatically at the start of
    /// [`super::translate::translate_snapshot_with_atlas`].
    pub fn begin_frame(&mut self) {
        self.pinned_keys.clear();
        self.prune_uncached_entries(true);
    }

    /// Current atlas hit, decode, binding, invalidation, and eviction counters.
    #[must_use]
    pub const fn stats(&self) -> AtlasStats {
        AtlasStats {
            cache_bytes: self.cache.used_bytes(),
            cache_budget: self.cache.max_bytes(),
            ..self.stats
        }
    }

    /// Monotonic dirty-invalidation epoch counter.
    #[must_use]
    pub const fn invalidation_epoch(&self) -> u64 {
        self.epoch
    }

    /// Number of unique decoded base-level textures currently resident.
    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.entries.len()
    }

    /// Number of active `texture_id` bindings currently registered.
    #[must_use]
    pub fn binding_count(&self) -> usize {
        self.bindings.len()
    }

    /// Return `true` when no textures are currently resident.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up a decoded texture entry by its canonical [`TextureKey`].
    #[must_use]
    pub fn entry(&self, key: &TextureKey) -> Option<&GpuTextureEntry> {
        self.entries.get(key)
    }

    /// Look up a [`GpuTextureBinding`] by its deterministic `texture_id`.
    #[must_use]
    pub fn binding(&self, texture_id: u64) -> Option<&GpuTextureBinding> {
        self.bindings.get(&texture_id)
    }

    /// Look up the decoded [`GpuTextureEntry`] referenced by `texture_id`.
    #[must_use]
    pub fn entry_for_binding(&self, texture_id: u64) -> Option<&GpuTextureEntry> {
        let binding = self.bindings.get(&texture_id)?;
        self.entries.get(&binding.key)
    }

    /// Iterate over all resident bindings in deterministic `texture_id` order.
    pub fn bindings(&self) -> impl Iterator<Item = &GpuTextureBinding> {
        self.bindings.values()
    }

    /// Iterate over all resident decoded textures in deterministic
    /// [`TextureKey`] order.
    pub fn entries(&self) -> impl Iterator<Item = &GpuTextureEntry> {
        self.entries.values()
    }

    /// Decode (or reuse) the base-level `PowerVR2` texture described by
    /// `(isp, tsp, control)` against `snapshot` and return its deterministic
    /// [`GpuTextureBinding`].
    pub fn bind_texture(
        &mut self,
        snapshot: &Snapshot<'_>,
        isp: IspTspWord,
        tsp: TspWord,
        control: TextureControl,
    ) -> GpuTextureBinding {
        let start = self.binding_time.map(|_| std::time::Instant::now());
        let binding = self.bind(snapshot, isp, tsp, control);
        if let (Some(total), Some(start)) = (&mut self.binding_time, start) {
            *total += start.elapsed();
        }
        binding
    }

    fn bind(
        &mut self,
        snapshot: &Snapshot<'_>,
        isp: IspTspWord,
        tsp: TspWord,
        control: TextureControl,
    ) -> GpuTextureBinding {
        let texture = Texture::new(snapshot, tsp, control);
        let key = TextureKey::from_texture(&texture);
        let (width, height, mip_levels, invalidation) = self.ensure_decoded(&texture, key);
        let sampler = sampler_from_pvr2(&texture, tsp, snapshot.registers.half_offset);
        let pvr2_filter = tsp.filter();
        let mipmap_d_adjust = tsp.mipmap_d_adjust().to_le_bytes()[0];
        let dcalc_ctrl = isp.dcalc_ctrl();
        let super_sample = tsp.super_sample();

        let signature = BindingSignature::new(
            key,
            sampler,
            pvr2_filter,
            mipmap_d_adjust,
            dcalc_ctrl,
            super_sample,
        );

        if let Some(binding) = self
            .binding_ids
            .get(&signature)
            .copied()
            .and_then(|existing_id| self.bindings.get_mut(&existing_id))
        {
            binding.invalidation = invalidation;
            self.stats.binding_hits += 1;
            return *binding;
        }

        let texture_id = self.allocate_deterministic_id(signature);
        let binding = GpuTextureBinding {
            texture_id,
            key,
            width,
            height,
            mip_levels,
            pvr2_filter,
            mipmap_d_adjust,
            dcalc_ctrl,
            super_sample,
            sampler,
            invalidation,
        };
        self.binding_ids.insert(signature, texture_id);
        self.bindings.insert(texture_id, binding);
        self.stats.binding_inserts += 1;
        binding
    }

    /// Invalidate all textures overlapping 4 KiB wide-VRAM page `page`.
    pub fn invalidate_vram_page(&mut self, page: u32) {
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.invalidate_vram_page(page);
        self.prune_uncached_entries(false);
    }

    /// Invalidate all textures overlapping 64-bit wide-VRAM range
    /// `[offset, offset + len)`.
    pub fn invalidate_vram_range(&mut self, offset: u32, len: u32) {
        if len == 0 {
            return;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.invalidate_vram_range(offset, len);
        self.prune_uncached_entries(false);
    }

    /// Invalidate all textures overlapping 32-bit narrow-VRAM range
    /// `[offset, offset + len)` under `geometry`.
    pub fn invalidate_vram_narrow_range(&mut self, offset: u32, len: u32, geometry: VramGeometry) {
        if len == 0 {
            return;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.cache
            .invalidate_vram_narrow_range(offset, len, geometry);
        self.prune_uncached_entries(false);
    }

    /// Invalidate every palette-dependent texture in the atlas.
    pub fn invalidate_palette(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.invalidate_palette();
        self.prune_uncached_entries(false);
    }

    /// Invalidate only palette-dependent textures whose palette bank contains
    /// `PALETTE_RAM` entry `index` (`0..1024`).
    pub fn invalidate_palette_entry(&mut self, index: u32) {
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.invalidate_palette_entry(index);
        self.prune_uncached_entries(false);
    }

    /// Clear every resident texture and binding and advance the invalidation
    /// epoch.
    pub fn invalidate_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.invalidate_all();
        let removed = u64::try_from(self.entries.len()).unwrap_or(u64::MAX);
        self.stats.rgba_bytes = 0;
        self.entries.clear();
        self.bindings.clear();
        self.binding_ids.clear();
        self.pinned_keys.clear();
        self.stats.invalidations += removed;
    }

    /// Deterministically pack all resident decoded textures into a single
    /// shelf-packed RGBA8 [`AtlasSheet`] with width at most
    /// `max_sheet_width.max(widest_texture)`.
    ///
    /// Returns `None` when the atlas is empty.
    #[must_use]
    pub fn pack_atlas_sheet(&self, max_sheet_width: u32) -> Option<AtlasSheet> {
        if self.entries.is_empty() {
            return None;
        }
        let mut items: Vec<&GpuTextureEntry> = self.entries.values().collect();
        items.sort_by_key(|entry| (Reverse(entry.height), Reverse(entry.width), entry.key));

        let widest = items.iter().map(|entry| entry.width).max().unwrap_or(1);
        let row_limit = max_sheet_width.max(widest);

        let mut placements = BTreeMap::new();
        let mut cursor_x = 0_u32;
        let mut cursor_y = 0_u32;
        let mut shelf_height = 0_u32;
        let mut used_width = 0_u32;

        for entry in &items {
            if cursor_x > 0 && cursor_x.saturating_add(entry.width) > row_limit {
                cursor_y = cursor_y.saturating_add(shelf_height);
                cursor_x = 0;
                shelf_height = 0;
            }
            let rect = Rect {
                x: cursor_x,
                y: cursor_y,
                width: entry.width,
                height: entry.height,
            };
            placements.insert(entry.key, rect);
            cursor_x = cursor_x.saturating_add(entry.width);
            used_width = used_width.max(cursor_x);
            shelf_height = shelf_height.max(entry.height);
        }

        let sheet_width = used_width.max(1);
        let sheet_height = cursor_y.saturating_add(shelf_height).max(1);
        let total_bytes = (sheet_width as usize)
            .checked_mul(sheet_height as usize)?
            .checked_mul(4)?;
        let mut rgba8 = vec![0_u8; total_bytes];

        for entry in &items {
            let rect = placements[&entry.key];
            let row_bytes = (entry.width as usize) * 4;
            for row in 0..entry.height {
                let src_start = (row as usize) * row_bytes;
                let dst_y = (rect.y + row) as usize;
                let dst_start = (dst_y * (sheet_width as usize) + (rect.x as usize)) * 4;
                rgba8[dst_start..dst_start + row_bytes]
                    .copy_from_slice(&entry.rgba8[src_start..src_start + row_bytes]);
            }
        }

        Some(AtlasSheet {
            width: sheet_width,
            height: sheet_height,
            rgba8,
            placements,
        })
    }

    fn ensure_decoded(
        &mut self,
        texture: &Texture<'_>,
        key: TextureKey,
    ) -> (u32, u32, u32, DirtyInvalidationKey) {
        if let Some(entry) = self.entries.get(&key) {
            self.pinned_keys.insert(key);
            self.stats.texture_hits += 1;
            return (
                entry.width,
                entry.height,
                entry.mip_levels,
                entry.invalidation,
            );
        }

        let prev_evictions = self.cache.stats().evictions;
        let [width, height] = texture.size();
        let rgba8 = self.decode_texture_rgba8(texture);

        let mip_levels = texture.levels();
        let mut mip_chain = Vec::new();
        let mut mip_keys = Vec::new();
        if mip_levels > 1 {
            for level in 1..mip_levels {
                if let Some(sub) = texture.level(level) {
                    let [lw, lh] = sub.size();
                    let sub_key = TextureKey::from_texture(&sub);
                    let sub_rgba8 = self.decode_texture_rgba8(&sub);
                    mip_chain.push(DecodedMipLevel {
                        width: lw,
                        height: lh,
                        rgba8: sub_rgba8,
                    });
                    mip_keys.push(sub_key);
                }
            }
        }

        self.pinned_keys.insert(key);
        if self.cache.stats().evictions > prev_evictions {
            self.prune_uncached_entries(true);
        }

        let rev_slot = self.revisions.entry(key).or_insert(0);
        *rev_slot = rev_slot.wrapping_add(1);
        let revision = *rev_slot;
        let invalidation = DirtyInvalidationKey {
            decode_epoch: self.epoch,
            revision,
            palette_version: self.cache.palette_version(),
            palette_format: key.palette_format,
            vram_geometry: key.geometry,
        };
        let entry = GpuTextureEntry {
            key,
            width,
            height,
            mip_levels,
            pixel_format: texture.format(),
            twiddled: texture.stride().is_none(),
            vq: texture.is_vq(),
            stride: if texture.is_stride() {
                texture.stride()
            } else {
                None
            },
            rgba8,
            invalidation,
            mip_chain,
            mip_keys,
        };
        let bytes = entry.byte_len();
        self.stats.rgba_bytes += bytes;
        self.stats.uploaded_bytes += bytes as u64;
        self.stats.mip_chains += u64::from(!entry.mip_chain.is_empty());
        self.stats.mip_levels_uploaded += entry.mip_chain.len() as u64;
        self.entries.insert(key, entry);
        self.stats.texture_decodes += 1;
        (width, height, mip_levels, invalidation)
    }

    fn decode_texture_rgba8(&mut self, texture: &Texture<'_>) -> Vec<u8> {
        let [width, height] = texture.size();
        let pixel_count = (width as usize) * (height as usize);
        let mut rgba8 = Vec::with_capacity(pixel_count * 4);
        if let Some(cached) = self.cache.get_or_decode(texture) {
            if cached.is_bump() {
                for _ in 0..cached.texels().len() {
                    rgba8.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
                }
            } else {
                for &[a, r, g, b] in cached.texels() {
                    rgba8.extend_from_slice(&[r, g, b, a]);
                }
            }
        } else {
            for y in 0..height {
                for x in 0..width {
                    let [a, r, g, b] = texture.texel(x, y);
                    rgba8.extend_from_slice(&[r, g, b, a]);
                }
            }
        }
        rgba8
    }

    fn allocate_deterministic_id(&self, signature: BindingSignature) -> u64 {
        let mut candidate = signature.deterministic_hash();
        while self.bindings.contains_key(&candidate) {
            candidate = candidate.wrapping_add(1);
            if candidate == 0 {
                candidate = 1;
            }
        }
        candidate
    }

    fn prune_uncached_entries(&mut self, is_eviction: bool) {
        let cache = &self.cache;
        let pinned = &self.pinned_keys;
        let mut removed = 0_u64;
        self.entries.retain(|key, entry| {
            let keep = if is_eviction {
                cache.contains(key) || pinned.contains(key)
            } else {
                cache.contains(key) && entry.mip_keys.iter().all(|sub_key| cache.contains(sub_key))
            };
            if keep {
                true
            } else {
                self.stats.rgba_bytes -= entry.byte_len();
                removed += 1;
                false
            }
        });
        if removed > 0 {
            let entries = &self.entries;
            self.bindings
                .retain(|_, binding| entries.contains_key(&binding.key));
            self.binding_ids
                .retain(|sig, _| entries.contains_key(&sig.key));
            if !is_eviction {
                self.pinned_keys.retain(|key| entries.contains_key(key));
            }
            if is_eviction {
                self.stats.evictions += removed;
            } else {
                self.stats.invalidations += removed;
            }
        }
    }
}

impl TextureBindingLookup for GpuTextureAtlas {
    fn lookup_texture(&self, texture_id: u64) -> Option<BoundTextureRef<'_>> {
        let binding = self.bindings.get(&texture_id)?;
        let entry = self.entries.get(&binding.key)?;
        Some(BoundTextureRef {
            width: entry.width,
            height: entry.height,
            rgba8: &entry.rgba8,
            sampler: binding.sampler,
        })
    }

    fn lookup_mipmap_params(&self, texture_id: u64) -> Option<MipmapParams3d> {
        let binding = self.bindings.get(&texture_id)?;
        if binding.mip_levels <= 1 {
            return None;
        }
        let trilinear_pass_b = match binding.pvr2_filter {
            Pvr2FilterMode::TrilinearA => Some(false),
            Pvr2FilterMode::TrilinearB => Some(true),
            Pvr2FilterMode::Point | Pvr2FilterMode::Bilinear => None,
        };
        Some(MipmapParams3d {
            levels: binding.mip_levels,
            d_adjust: binding.mipmap_d_adjust,
            dcalc_exact: binding.dcalc_ctrl,
            trilinear_pass_b,
        })
    }

    fn lookup_mip_level(&self, texture_id: u64, level: u32) -> Option<MipLevelRef<'_>> {
        let binding = self.bindings.get(&texture_id)?;
        let entry = self.entries.get(&binding.key)?;
        let (width, height, rgba8) = entry.mip_level(level)?;
        Some(MipLevelRef {
            width,
            height,
            rgba8,
        })
    }
}

/// Decode one explicit mip-map `level` (`0` = largest) of a `PowerVR2` texture
/// into tightly packed RGBA8 using [`Texture::level`] and [`Texture::texel`].
///
/// Returns `None` when `level >= texture.levels()`.
#[must_use]
pub fn decode_texture_level_rgba8(
    snapshot: &Snapshot<'_>,
    tsp: TspWord,
    control: TextureControl,
    level: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let selected = Texture::new(snapshot, tsp, control).level(level)?;
    let [width, height] = selected.size();
    let mut rgba8 = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            let [a, r, g, b] = selected.texel(x, y);
            rgba8.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some((width, height, rgba8))
}

/// Derive a [`TextureSampler3d`] from `PowerVR2` `TSP` state, mip-map
/// availability, and `HALF_OFFSET`.
#[must_use]
pub const fn sampler_from_pvr2(
    texture: &Texture<'_>,
    tsp: TspWord,
    half_offset: u32,
) -> TextureSampler3d {
    let address_u = map_address_mode(tsp.clamp_u(), tsp.flip_u());
    let address_v = map_address_mode(tsp.clamp_v(), tsp.flip_v());
    let filter = map_filter_mode(tsp.filter(), texture.is_mipmapped());
    let combine = map_shade_mode(tsp.shade());
    let is_bump = matches!(texture.format(), PixelFormat::BumpMap);
    TextureSampler3d {
        address_u,
        address_v,
        filter,
        combine,
        ignore_texture_alpha: !is_bump && tsp.ignore_texture_alpha(),
        half_texel_offset: bit(half_offset, 2),
    }
}

const fn map_address_mode(clamp: bool, flip: bool) -> TextureAddressMode {
    if clamp {
        TextureAddressMode::Clamp
    } else if flip {
        TextureAddressMode::Mirror
    } else {
        TextureAddressMode::Repeat
    }
}

const fn map_filter_mode(mode: Pvr2FilterMode, mipmapped: bool) -> TextureFilter3d {
    match (mode, mipmapped) {
        (Pvr2FilterMode::Bilinear, _) => TextureFilter3d::Bilinear,
        (Pvr2FilterMode::TrilinearA | Pvr2FilterMode::TrilinearB, true) => {
            TextureFilter3d::Trilinear
        }
        (Pvr2FilterMode::Point | Pvr2FilterMode::TrilinearA | Pvr2FilterMode::TrilinearB, _) => {
            TextureFilter3d::Point
        }
    }
}

const fn map_shade_mode(mode: Pvr2ShadeMode) -> TextureCombineMode {
    match mode {
        Pvr2ShadeMode::Decal => TextureCombineMode::Decal,
        Pvr2ShadeMode::Modulate => TextureCombineMode::Modulate,
        Pvr2ShadeMode::DecalAlpha => TextureCombineMode::DecalAlpha,
        Pvr2ShadeMode::ModulateAlpha => TextureCombineMode::ModulateAlpha,
    }
}
