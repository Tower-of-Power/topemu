// SPDX-License-Identifier: MPL-2.0
//! Unit and integration tests for [`TextureCache`] (`PVR-23`): hit/miss
//! accounting, surgical VRAM page/range/narrow invalidation, 8 MiB Dreamcast
//! wrap vs 16 MiB NAOMI page isolation, VQ codebook/index & small-VQ wrap
//! invalidation, mip-level-specific invalidation, palette entry/bank
//! invalidation, deterministic LRU eviction, and oversized fallback.

use top_pvr2::VramGeometry;
use top_pvr2::cache::{TextureCache, TextureKey};
use top_pvr2::number::Real;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::texture::{MipSelection, Texture};
use top_pvr2_format::param::{TextureControl, TspWord};
use top_pvr2_format::texture::{
    NAOMI_SIZE, PixelFormat, SIZE, VQ_CODEBOOK_BYTES, level_byte_offset, twiddled_index,
    vq_codebook_offset,
};

const RASTER: u32 = 1 << 26;
const STRIDE: u32 = 1 << 25;
const RGB565: u32 = 1 << 27;
const ARGB4444: u32 = 2 << 27;
const YUV422: u32 = 3 << 27;
const BUMP_MAP: u32 = 4 << 27;
const PALETTE4: u32 = 5 << 27;
const PALETTE8: u32 = 6 << 27;
const VQ: u32 = 1 << 30;
const MIP_MAPPED: u32 = 1 << 31;

fn real(value: f32) -> Real {
    Real::from_bits(value.to_bits())
}

const fn tsp_size(u_code: u32, v_code: u32) -> TspWord {
    TspWord((u_code & 7) << 3 | (v_code & 7))
}

struct TestVram {
    memory: Vec<u8>,
    palette: [u32; 1024],
    fog_table: [u32; 128],
    registers: Registers,
    geometry: VramGeometry,
}

impl TestVram {
    fn new(geometry: VramGeometry) -> Self {
        Self {
            memory: vec![0; geometry.bytes_usize()],
            palette: [0; 1024],
            fog_table: [0; 128],
            registers: Registers::default(),
            geometry,
        }
    }

    fn write_u16(&mut self, offset: u32, word: u16) {
        let [lo, hi] = word.to_le_bytes();
        self.memory[self.geometry.place_wide(offset)] = lo;
        self.memory[self.geometry.place_wide(offset.wrapping_add(1))] = hi;
    }

    fn write_u8(&mut self, offset: u32, byte: u8) {
        self.memory[self.geometry.place_wide(offset)] = byte;
    }

    fn write_vq_entry16(&mut self, base: u32, code: u32, texels: [u16; 4]) {
        let entry = base.wrapping_add(vq_codebook_offset(code));
        for (slot, word) in texels.into_iter().enumerate() {
            let step = u32::try_from(slot).unwrap() * 2;
            self.write_u16(entry.wrapping_add(step), word);
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot::with_geometry(
            &self.memory,
            &self.palette,
            &self.fog_table,
            self.registers,
            self.geometry,
        )
    }
}

fn populate_all_format_vram(vram: &mut TestVram) {
    vram.registers.palette_control = 3; // ARGB8888
    vram.registers.texture_control = 2; // stride = 64 texels
    vram.palette[3 * 16 + 7] = 0xFF11_2233;
    vram.palette[256 + 0x5A] = 0xFF44_5566;

    // 1. Direct raster ARGB1555 at 0x1000.
    vram.write_u16(0x1000, 0xFC00);
    // 2. Twiddled RGB565 at 0x2000.
    vram.write_u16(0x2000 + 2 * twiddled_index(2, 3, 3, 3), 0x07E0);
    // 3. Palette4 bank 3 at 0x3000 (texel (0,0) = low nibble 7).
    vram.write_u8(0x3000, 0x07);
    // 4. Palette8 bank 1 at 0x4000 (texel (1,2) = 0x5A).
    vram.write_u8(0x4000 + twiddled_index(1, 2, 3, 3), 0x5A);
    // 5. VQ ARGB4444 at 0x5000.
    vram.write_vq_entry16(0x5000, 9, [0xFA12, 0xFB34, 0xFC56, 0xFD78]);
    vram.write_u8(0x5000 + VQ_CODEBOOK_BYTES, 9);
    // 6. Stride ARGB4444 at 0x6000 (row 1 at +64 texels = +128 bytes).
    vram.write_u16(0x6000 + 128 + 4, 0xF0F8);
    // 7. Mip-mapped YUV422 at 0x7000 (8x8 + 1x1 RGB565 level).
    let yuv_8 = 0x7000 + level_byte_offset(3, PixelFormat::Yuv422);
    vram.write_u16(yuv_8, u16::from_le_bytes([128, 200]));
    vram.write_u16(yuv_8 + 4, u16::from_le_bytes([128, 120]));
    let yuv_1 = 0x7000 + level_byte_offset(0, PixelFormat::Yuv422);
    vram.write_u16(yuv_1, 0x001F);
    // 8. BumpMap at 0x8000.
    vram.write_u16(0x8000, u16::from_le_bytes([32, 200]));
}

#[test]
fn cache_hits_misses_and_all_formats_match_exact() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    populate_all_format_vram(&mut vram);

    let snap = vram.snapshot();
    let mut cache = TextureCache::new();
    let cases = [
        (TextureControl(RASTER | (0x1000 / 8)), 0.0, 0.0),
        (TextureControl(RGB565 | (0x2000 / 8)), 2.0, 3.0),
        (
            TextureControl(PALETTE4 | (3 << 21) | (0x3000 / 8)),
            0.0,
            0.0,
        ),
        (
            TextureControl(PALETTE8 | (1 << 25) | (0x4000 / 8)),
            1.0,
            2.0,
        ),
        (TextureControl(VQ | ARGB4444 | (0x5000 / 8)), 0.0, 1.0),
        (
            TextureControl(RASTER | STRIDE | ARGB4444 | (0x6000 / 8)),
            2.0,
            1.0,
        ),
    ];

    for (ctrl, u, v) in cases {
        let tex = Texture::new(&snap, tsp_size(0, 0), ctrl);
        let exact = tex.sample(real(u), real(v));
        assert_eq!(tex.sample_cached(real(u), real(v), &mut cache), exact);
        assert_eq!(tex.sample_cached(real(u), real(v), &mut cache), exact);
    }

    // YUV422 level 0 and 1x1 RGB565 level 3.
    let yuv = Texture::new(
        &snap,
        tsp_size(0, 0),
        TextureControl(MIP_MAPPED | YUV422 | (0x7000 / 8)),
    );
    for lvl in [0, 3] {
        let sel = MipSelection::exact(lvl);
        let exact = yuv.sample_mip(real(0.0), real(0.0), sel);
        assert_eq!(
            yuv.sample_mip_cached(real(0.0), real(0.0), sel, &mut cache),
            exact
        );
        assert_eq!(
            yuv.sample_mip_cached(real(0.0), real(0.0), sel, &mut cache),
            exact
        );
    }

    // BumpMap with two distinct per-pixel offset parameter vectors.
    let bump = Texture::new(
        &snap,
        tsp_size(0, 0),
        TextureControl(BUMP_MAP | (0x8000 / 8)),
    );
    for offset in [[20, 180, 90, 0], [10, 100, 120, 64]] {
        let exact = bump.sample_bump(real(0.0), real(0.0), offset);
        assert_eq!(
            bump.sample_bump_cached(real(0.0), real(0.0), offset, &mut cache),
            exact
        );
    }

    let stats = cache.stats();
    assert_eq!(stats.misses, 9);
    assert_eq!(stats.hits, 9);
    assert_eq!(cache.len(), 9);
}

#[test]
fn surgical_vram_range_and_page_invalidation() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    vram.write_u16(0x1000, 0xF800); // page 1: red
    vram.write_u16(0x3000, 0x07E0); // page 3: green

    let ctrl_first = TextureControl(RASTER | RGB565 | (0x1000 / 8));
    let ctrl_second = TextureControl(RASTER | RGB565 | (0x3000 / 8));
    let mut cache = TextureCache::new();

    let (key_first, key_second) = {
        let snap = vram.snapshot();
        let tex_first = Texture::new(&snap, tsp_size(0, 0), ctrl_first);
        let tex_second = Texture::new(&snap, tsp_size(0, 0), ctrl_second);
        assert_eq!(
            tex_first.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0xF8, 0, 0]
        );
        assert_eq!(
            tex_second.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0xFC, 0]
        );
        (
            TextureKey::from_texture(&tex_first),
            TextureKey::from_texture(&tex_second),
        )
    };

    // Mutate page 1 only.
    vram.write_u16(0x1000, 0x001F); // blue
    cache.invalidate_vram_range(0x1000, 2);
    assert!(!cache.contains(&key_first));
    assert!(cache.contains(&key_second));
    assert_eq!(cache.stats().invalidations, 1);
    assert_eq!(cache.page_generation(1), 1);
    assert_eq!(cache.page_generation(3), 0);

    {
        let snap = vram.snapshot();
        let tex_first = Texture::new(&snap, tsp_size(0, 0), ctrl_first);
        let tex_second = Texture::new(&snap, tsp_size(0, 0), ctrl_second);
        assert_eq!(
            tex_second.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0xFC, 0]
        );
        assert_eq!(cache.stats().hits, 1);
        assert_eq!(
            tex_first.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0, 0xF8]
        );
        assert_eq!(cache.stats().misses, 3);
    }

    // Mutate page 3 via invalidate_vram_page.
    vram.write_u16(0x3000, 0xFFFF);
    cache.invalidate_vram_page(3);
    assert!(!cache.contains(&key_second));
    assert!(cache.contains(&key_first));
    assert_eq!(cache.page_generation(3), 1);
    let snap = vram.snapshot();
    let tex_second = Texture::new(&snap, tsp_size(0, 0), ctrl_second);
    assert_eq!(
        tex_second.sample_cached(real(0.0), real(0.0), &mut cache),
        [0xFF, 0xF8, 0xFC, 0xF8]
    );
}

#[test]
fn vram_wrap_8mib_vs_16mib_page_isolation() {
    let mut mem = vec![0_u8; NAOMI_SIZE as usize];
    let palette = [0_u32; 1024];
    let fog = [0_u32; 128];
    let regs = Registers::default();

    // Write distinct colors at 0x0000_1000 (low) and 0x0080_1000 (high 8 MiB).
    mem[0x1000..0x1002].copy_from_slice(&0xF800_u16.to_le_bytes()); // red
    mem[0x0080_1000..0x0080_1002].copy_from_slice(&0x001F_u16.to_le_bytes()); // blue

    let ctrl_low = TextureControl(RASTER | RGB565 | (0x1000 / 8));
    let ctrl_high = TextureControl(RASTER | RGB565 | (0x0080_1000 / 8));
    let mut cache = TextureCache::new();

    let (key_dc_low, key_naomi_low, key_naomi_high) = {
        let dc = Snapshot::with_geometry(&mem, &palette, &fog, regs, VramGeometry::DREAMCAST);
        let naomi = Snapshot::with_geometry(&mem, &palette, &fog, regs, VramGeometry::NAOMI);
        let dc_tex = Texture::new(&dc, tsp_size(0, 0), ctrl_low);
        let naomi_low = Texture::new(&naomi, tsp_size(0, 0), ctrl_low);
        let naomi_high = Texture::new(&naomi, tsp_size(0, 0), ctrl_high);

        assert_eq!(
            dc_tex.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0xF8, 0, 0]
        );
        assert_eq!(
            naomi_low.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0xF8, 0, 0]
        );
        assert_eq!(
            naomi_high.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0, 0xF8]
        );
        (
            TextureKey::from_texture(&dc_tex),
            TextureKey::from_texture(&naomi_low),
            TextureKey::from_texture(&naomi_high),
        )
    };

    // Invalidating 0x0080_1000 hits NAOMI page 2049 AND wraps to Dreamcast page 1,
    // but leaves NAOMI page 1 untouched.
    cache.invalidate_vram_range(0x0080_1000, 16);
    assert!(!cache.contains(&key_naomi_high));
    assert!(!cache.contains(&key_dc_low));
    assert!(cache.contains(&key_naomi_low));
    assert_eq!(cache.stats().invalidations, 2);

    // End-of-VRAM wrap on NAOMI: texture at 0x00FF_FFE0 wraps into page 0.
    mem[0x00FF_FFE0..0x00FF_FFE2].copy_from_slice(&0x07E0_u16.to_le_bytes());
    let ctrl_wrap = TextureControl(RASTER | RGB565 | (0x00FF_FFE0 / 8));
    let key_wrap = {
        let naomi = Snapshot::with_geometry(&mem, &palette, &fog, regs, VramGeometry::NAOMI);
        let tex = Texture::new(&naomi, tsp_size(0, 0), ctrl_wrap);
        assert_eq!(
            tex.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0xFC, 0]
        );
        TextureKey::from_texture(&tex)
    };
    cache.invalidate_vram_range(0, 4);
    assert!(!cache.contains(&key_wrap));
}

#[test]
fn vq_codebook_index_and_small_vq_wrap_invalidation() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    let base = 0x0001_0000_u32;
    vram.write_vq_entry16(base, 5, [0xFF00; 4]); // red
    vram.write_vq_entry16(base, 6, [0xF0F0; 4]); // green
    vram.write_u8(base + VQ_CODEBOOK_BYTES, 5);
    vram.write_u16(0x0002_0000, 0xF00F); // unrelated texture

    let ctrl_vq = TextureControl(VQ | ARGB4444 | (base / 8));
    let ctrl_other = TextureControl(RASTER | ARGB4444 | (0x0002_0000 / 8));
    let mut cache = TextureCache::new();

    let (key_vq, key_other) = {
        let snap = vram.snapshot();
        let vq_tex = Texture::new(&snap, tsp_size(0, 0), ctrl_vq);
        let other = Texture::new(&snap, tsp_size(0, 0), ctrl_other);
        assert_eq!(
            vq_tex.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0xFF, 0, 0]
        );
        assert_eq!(
            other.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xF0, 0, 0, 0xF0]
        );
        (
            TextureKey::from_texture(&vq_tex),
            TextureKey::from_texture(&other),
        )
    };

    // Write to codebook entry 5.
    vram.write_vq_entry16(base, 5, [0xF00F; 4]); // blue
    cache.invalidate_vram_range(base + vq_codebook_offset(5), 8);
    assert!(!cache.contains(&key_vq));
    assert!(cache.contains(&key_other));
    {
        let snap = vram.snapshot();
        let vq_tex = Texture::new(&snap, tsp_size(0, 0), ctrl_vq);
        assert_eq!(
            vq_tex.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0, 0xFF]
        );
    }

    // Write to index stream switching from code 5 to code 6.
    vram.write_u8(base + VQ_CODEBOOK_BYTES, 6);
    cache.invalidate_vram_range(base + VQ_CODEBOOK_BYTES, 1);
    assert!(!cache.contains(&key_vq));
    assert!(cache.contains(&key_other));
    {
        let snap = vram.snapshot();
        let vq_tex = Texture::new(&snap, tsp_size(0, 0), ctrl_vq);
        assert_eq!(
            vq_tex.sample_cached(real(0.0), real(0.0), &mut cache),
            [0xFF, 0, 0xFF, 0]
        );
    }

    // Small-VQ base wrapping across 8 MiB boundary.
    let wrap_base = SIZE - 1024;
    vram.write_vq_entry16(wrap_base, 200, [0xF888; 4]);
    vram.write_u8(wrap_base.wrapping_add(VQ_CODEBOOK_BYTES), 200);
    let ctrl_small = TextureControl(VQ | ARGB4444 | (wrap_base / 8));
    let key_small = {
        let snap = vram.snapshot();
        let tex = Texture::new(&snap, tsp_size(0, 0), ctrl_small);
        let exact = tex.sample(real(0.0), real(0.0));
        assert_eq!(tex.sample_cached(real(0.0), real(0.0), &mut cache), exact);
        TextureKey::from_texture(&tex)
    };
    cache.invalidate_vram_range(0x0000_0000, 8);
    assert!(!cache.contains(&key_small));
}

#[test]
fn mip_chain_level_specific_invalidation() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    let base = 0x0002_0000_u32;
    let top_offset = base + level_byte_offset(7, PixelFormat::Rgb565); // 128x128 at +0x2AB0
    let small_offset = base + level_byte_offset(3, PixelFormat::Rgb565); // 8x8 at +0x30
    vram.write_u16(top_offset, 0xF800); // red
    vram.write_u16(small_offset, 0x07E0); // green

    // u_size code 4 -> 128 texels (8 levels: 0 = 128x128, 4 = 8x8).
    let tsp = tsp_size(4, 4);
    let ctrl = TextureControl(MIP_MAPPED | RGB565 | (base / 8));
    let mut cache = TextureCache::new();

    let (top_key, small_key) = {
        let snap = vram.snapshot();
        let tex = Texture::new(&snap, tsp, ctrl);
        let top_exact = tex.sample_mip(real(0.0), real(0.0), MipSelection::exact(0));
        let small_exact = tex.sample_mip(real(0.0), real(0.0), MipSelection::exact(4));
        assert_eq!(
            tex.sample_mip_cached(real(0.0), real(0.0), MipSelection::exact(0), &mut cache),
            top_exact
        );
        assert_eq!(
            tex.sample_mip_cached(real(0.0), real(0.0), MipSelection::exact(4), &mut cache),
            small_exact
        );
        (
            TextureKey::from_texture(&tex.level(0).unwrap()),
            TextureKey::from_texture(&tex.level(4).unwrap()),
        )
    };

    // Mutate level 0 only; level 4 lives on page 0x20 and must stay cached.
    vram.write_u16(top_offset, 0x001F);
    cache.invalidate_vram_range(top_offset, 2);
    assert!(!cache.contains(&top_key));
    assert!(cache.contains(&small_key));

    let snap = vram.snapshot();
    let tex = Texture::new(&snap, tsp, ctrl);
    let hits_before = cache.stats().hits;
    let small_exact = tex.sample_mip(real(0.0), real(0.0), MipSelection::exact(4));
    assert_eq!(
        tex.sample_mip_cached(real(0.0), real(0.0), MipSelection::exact(4), &mut cache),
        small_exact
    );
    assert_eq!(cache.stats().hits, hits_before + 1);
    let top_exact = tex.sample_mip(real(0.0), real(0.0), MipSelection::exact(0));
    assert_eq!(
        tex.sample_mip_cached(real(0.0), real(0.0), MipSelection::exact(0), &mut cache),
        top_exact
    );
}

#[test]
fn palette_surgical_entry_bank_and_format_invalidation() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    vram.registers.palette_control = 3; // ARGB8888
    vram.palette[2 * 16 + 3] = 0xFFAA_0000;
    vram.palette[5 * 16 + 1] = 0xFF00_BB00;
    vram.palette[2 * 256 + 4] = 0xFF00_00CC;
    vram.write_u8(0x1000, 0x03); // pal4 bank 2 -> entry 35
    vram.write_u8(0x2000, 0x01); // pal4 bank 5 -> entry 81
    vram.write_u8(0x3000, 35); // pal8 bank 0 -> entry 35
    vram.write_u8(0x4000, 4); // pal8 bank 2 -> entry 516
    vram.write_u16(0x5000, 0xF800); // direct RGB565

    let controls = [
        TextureControl(PALETTE4 | (2 << 21) | (0x1000 / 8)),
        TextureControl(PALETTE4 | (5 << 21) | (0x2000 / 8)),
        TextureControl(PALETTE8 | (0x3000 / 8)),
        TextureControl(PALETTE8 | (2 << 25) | (0x4000 / 8)),
        TextureControl(RASTER | RGB565 | (0x5000 / 8)),
    ];
    let mut cache = TextureCache::new();

    let keys = {
        let snap = vram.snapshot();
        controls.map(|ctrl| {
            let tex = Texture::new(&snap, tsp_size(0, 0), ctrl);
            let _ = tex.sample_cached(real(0.0), real(0.0), &mut cache);
            TextureKey::from_texture(&tex)
        })
    };

    // Updating entry 35 (bank 2) invalidates pal4 bank 2 and pal8 bank 0 only.
    vram.palette[35] = 0xFF12_3456;
    cache.invalidate_palette_entry(35);
    assert!(!cache.contains(&keys[0]));
    assert!(cache.contains(&keys[1]));
    assert!(!cache.contains(&keys[2]));
    assert!(cache.contains(&keys[3]));
    assert!(cache.contains(&keys[4]));
    assert_eq!(cache.palette_bank_generation(2), 1);

    // Changing PAL_RAM_CTRL selects a distinct key without collision.
    vram.registers.palette_control = 2; // ARGB4444
    {
        let snap = vram.snapshot();
        let tex = Texture::new(&snap, tsp_size(0, 0), controls[1]);
        assert_eq!(
            tex.sample_cached(real(0.0), real(0.0), &mut cache),
            tex.sample(real(0.0), real(0.0))
        );
    }

    // Full palette invalidation clears all palette entries but keeps direct.
    cache.invalidate_palette();
    assert!(!cache.contains(&keys[1]));
    assert!(!cache.contains(&keys[3]));
    assert!(cache.contains(&keys[4]));
    assert_eq!(cache.len(), 1);
}

#[test]
fn deterministic_lru_eviction_oversized_fallback_and_invalidate_all() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    vram.write_u16(0x1000, 0xF800);
    vram.write_u16(0x2000, 0x07E0);
    vram.write_u16(0x3000, 0x001F);
    vram.write_u16(0x4000, 0xFFFF);
    let snap = vram.snapshot();

    // 8x8 level = 256 decoded bytes -> budget 512 holds 2 levels.
    let mut cache = TextureCache::with_budget(512);
    let tex_first = Texture::new(
        &snap,
        tsp_size(0, 0),
        TextureControl(RASTER | RGB565 | (0x1000 / 8)),
    );
    let tex_second = Texture::new(
        &snap,
        tsp_size(0, 0),
        TextureControl(RASTER | RGB565 | (0x2000 / 8)),
    );
    let tex_third = Texture::new(
        &snap,
        tsp_size(0, 0),
        TextureControl(RASTER | RGB565 | (0x3000 / 8)),
    );
    let tex_big = Texture::new(
        &snap,
        tsp_size(1, 1),
        TextureControl(RASTER | RGB565 | (0x4000 / 8)),
    );

    let key_first = TextureKey::from_texture(&tex_first);
    let key_second = TextureKey::from_texture(&tex_second);
    let key_third = TextureKey::from_texture(&tex_third);

    let _ = tex_first.sample_cached(real(0.0), real(0.0), &mut cache);
    let _ = tex_second.sample_cached(real(0.0), real(0.0), &mut cache);
    // Touch first so second becomes LRU.
    let _ = tex_first.sample_cached(real(0.0), real(0.0), &mut cache);
    let _ = tex_third.sample_cached(real(0.0), real(0.0), &mut cache);

    assert!(cache.contains(&key_first));
    assert!(!cache.contains(&key_second));
    assert!(cache.contains(&key_third));
    assert_eq!(cache.stats().evictions, 1);
    assert_eq!(cache.used_bytes(), 512);

    // Oversized 16x16 (1024 bytes > 512 budget) falls back without evicting.
    assert_eq!(
        tex_big.sample_cached(real(0.0), real(0.0), &mut cache),
        tex_big.sample(real(0.0), real(0.0))
    );
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.used_bytes(), 512);

    cache.invalidate_all();
    assert!(cache.is_empty());
    assert_eq!(cache.used_bytes(), 0);
    assert_eq!(cache.stats().invalidations, 2);
}

#[test]
fn narrow_vram_invalidation_covers_wide_textures() {
    let mut vram = TestVram::new(VramGeometry::DREAMCAST);
    vram.write_u16(0x0000_0000, 0xF800);
    vram.write_u16(0x0001_0000, 0x07E0);
    let snap = vram.snapshot();

    let mut cache = TextureCache::new();
    let tex_zero = Texture::new(&snap, tsp_size(0, 0), TextureControl(RASTER | RGB565));
    let tex_far = Texture::new(
        &snap,
        tsp_size(0, 0),
        TextureControl(RASTER | RGB565 | (0x0001_0000 / 8)),
    );
    let _ = tex_zero.sample_cached(real(0.0), real(0.0), &mut cache);
    let _ = tex_far.sample_cached(real(0.0), real(0.0), &mut cache);

    cache.invalidate_vram_narrow_range(0x0000_0000, 16, VramGeometry::DREAMCAST);
    assert!(!cache.contains(&TextureKey::from_texture(&tex_zero)));
    assert!(cache.contains(&TextureKey::from_texture(&tex_far)));
}
