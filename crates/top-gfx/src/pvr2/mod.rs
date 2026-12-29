// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` GPU draw-list translator & texture atlas (`GPU-01` & `GPU-02`)
//!
//! ## Overview
//!
//! Host-side bridge translating immutable [`top_pvr2::scene::Snapshot`] frames
//! into validated [`crate::draw3d::DrawList`] command buffers (`GPU-01`) and
//! deterministic RGBA8 texture & palette bindings (`GPU-02`) for `ADR-0096`
//! backends.
//!
//! - [`translate`]: `GPU-01` opaque & punch-through snapshot translator
//!   (triangle strips/arrays, quads, flat & Gouraud vertex colours, all 8 ISP
//!   depth compare modes, `FPU_CULL_VAL` & face culling, `PT_ALPHA_REF`
//!   punch-through alpha test, background plane, tile / `FB_X_CLIP` /
//!   `FB_Y_CLIP` / user clip rects, and Play-only `InternalScale` guards).
//! - [`atlas`]: `GPU-02` host-side RGBA8 texture atlas & deterministic
//!   `texture_id` binding table reusing [`top_pvr2::texture::Texture`] and
//!   [`top_pvr2::cache::TextureCache`] for direct (`ARGB1555`, `RGB565`,
//!   `ARGB4444`), twiddled, raster/stride, 4-bit/8-bit paletted, VQ
//!   compressed, `YUV422`, and mip-map base levels with surgical VRAM page and
//!   palette bank dirty invalidation.
//!
//! This module lives strictly outside `top-core`, enforces
//! `#![forbid(unsafe_code)]`, introduces zero external crate dependencies, and
//! keeps zero GPU state in savestates (`ADR-0096` §§1, 3).
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md`
//! 2. `docs/research/dc/plan.md` (tickets `K-07`, `GPU-01`, `GPU-02`, `GPU-08`)
//! 3. `crates/top-pvr2/src/lib.rs:1-80`

#![forbid(unsafe_code)]

pub mod atlas;
pub mod translate;

pub use atlas::{
    AtlasSheet, AtlasStats, DirtyInvalidationKey, GpuTextureAtlas, GpuTextureBinding,
    GpuTextureEntry, decode_texture_level_rgba8, sampler_from_pvr2,
};
pub use translate::{
    TranslateConfig, TranslateError, TranslateStats, TranslatedFrame, translate_snapshot,
    translate_snapshot_with_atlas,
};

#[cfg(test)]
mod tests {
    use top_pvr2::frame::render;
    use top_pvr2::scene::{Registers, Snapshot};
    use top_pvr2::texture::{PixelFormat, Texture};
    use top_pvr2_format::param::{
        FilterMode as Pvr2FilterMode, IspTspWord, TextureControl, TspWord,
    };
    use top_pvr2_format::texture::{
        SIZE, VQ_CODEBOOK_BYTES, level_byte_offset, twiddled_index, view32_to_view64,
        vq_codebook_offset,
    };

    use super::*;
    use crate::Rect;
    use crate::compare::{CompareMask, ParityReport, compare_rgba8};
    use crate::draw3d::{
        CullMode, DepthCompare, Draw3dError, DrawPassKind, GpuDraw3dBackend, InternalScale,
        SoftwareFallbackBackend, TextureAddressMode, TextureCombineMode, TextureFilter3d,
    };

    const REGIONS: u32 = 0x0010_0000;
    const LISTS: u32 = 0x0011_0000;
    const FRAME: u32 = 0x0020_0000;

    const OPAQUE: usize = 0;
    const PUNCH_THROUGH: usize = 4;

    const LESS: u32 = 1 << 29;
    const GREATER: u32 = 4 << 29;
    const GREATER_OR_EQUAL: u32 = 6 << 29;
    const ALWAYS: u32 = 7 << 29;

    const CULL_SMALL: u32 = 1 << 27;
    const CULL_NEG: u32 = 2 << 27;
    const Z_WRITE_DISABLE: u32 = 1 << 26;
    const TEXTURED: u32 = 1 << 25;
    const OFFSET: u32 = 1 << 24;
    const GOURAUD: u32 = 1 << 23;

    const SRC_ONE: u32 = 1 << 29;
    const FOG_VERTEX: u32 = 1 << 22;
    const NO_FOG: u32 = 2 << 22;
    const COLOUR_CLAMP: u32 = 1 << 21;
    const USE_ALPHA: u32 = 1 << 20;
    const IGNORE_TEX_ALPHA: u32 = 1 << 19;
    const FLIP_U: u32 = 1 << 18;
    const CLAMP_U: u32 = 1 << 16;
    const CLAMP_V: u32 = 1 << 15;
    const BILINEAR: u32 = 1 << 13;
    const TRILINEAR_A: u32 = 2 << 13;
    const SHADE_MODULATE: u32 = 1 << 6;
    const SHADE_DECAL_ALPHA: u32 = 2 << 6;
    const SHADE_MODULATE_ALPHA: u32 = 3 << 6;
    const REPLACE: u32 = SRC_ONE | NO_FOG;

    const RASTER: u32 = 1 << 26;
    const STRIDE: u32 = 1 << 25;
    const RGB565: u32 = 1 << 27;
    const ARGB4444: u32 = 2 << 27;
    const YUV422: u32 = 3 << 27;
    const PALETTE4: u32 = 5 << 27;
    const PALETTE8: u32 = 6 << 27;
    const VQ: u32 = 1 << 30;
    const MIP_MAPPED: u32 = 1 << 31;

    const fn tex_size(u_code: u32, v_code: u32) -> u32 {
        ((u_code & 7) << 3) | (v_code & 7)
    }

    #[derive(Clone, Copy)]
    struct TexturedQuadDesc {
        isp: u32,
        tsp: u32,
        tex: u32,
        rect: [u16; 4],
        uv: [f32; 4],
        z: f32,
        base: u32,
        offset: Option<u32>,
    }

    struct SceneBuilder {
        memory: Vec<u8>,
        palette: [u32; 1024],
        fog_table: [u32; 128],
        registers: Registers,
        param_end: u32,
        tiles: Vec<[Vec<u32>; 5]>,
    }

    impl SceneBuilder {
        fn new(tile_count: usize, bg_depth: f32, bg_colour: u32) -> Self {
            let width_tiles = u32::try_from(tile_count).unwrap();
            let mut builder = Self {
                memory: vec![0; SIZE as usize],
                palette: [0; 1024],
                fog_table: [0; 128],
                registers: Registers {
                    region_base: REGIONS,
                    param_config: 1 << 21, // Type 2 (6 words)
                    background_tag: 1 << 24,
                    background_depth: bg_depth.to_bits(),
                    half_offset: 3, // ISP + TSP pixel centres
                    alpha_reference: 0xFF,
                    write_control: 6, // ARGB8888
                    write_stride: width_tiles * 16,
                    write_start: [FRAME, 0],
                    clip_x: 0x07FF_0000,
                    clip_y: 0x03FF_0000,
                    ..Registers::default()
                },
                param_end: 0,
                tiles: (0..tile_count).map(|_| [const { Vec::new() }; 5]).collect(),
            };
            let max_x = u16::try_from(width_tiles * 32).unwrap();
            let _ = builder.store_flat_quad(0, REPLACE, [0, 0, max_x, 32], bg_depth, bg_colour);
            builder
        }

        fn put_word(&mut self, addr32: u32, word: u32) {
            let place = view32_to_view64(addr32) as usize;
            self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
        }

        fn put_wide_u16(&mut self, offset: u32, word: u16) {
            let [lo, hi] = word.to_le_bytes();
            self.memory[(offset & (SIZE - 1)) as usize] = lo;
            self.memory[(offset.wrapping_add(1) & (SIZE - 1)) as usize] = hi;
        }

        fn put_wide_u8(&mut self, offset: u32, byte: u8) {
            self.memory[(offset & (SIZE - 1)) as usize] = byte;
        }

        fn append_params(&mut self, words: &[u32]) -> u32 {
            let start_word = self.param_end / 4;
            for &word in words {
                self.put_word(self.param_end, word);
                self.param_end += 4;
            }
            start_word
        }

        fn store_flat_quad(
            &mut self,
            isp: u32,
            tsp: u32,
            rect: [u16; 4],
            z: f32,
            colour: u32,
        ) -> u32 {
            let [x0, y0, x1, y1] = rect.map(f32::from);
            let mut words = vec![isp, tsp, 0];
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                words.extend([x, y, z].map(f32::to_bits));
                words.push(colour);
            }
            let start = self.append_params(&words);
            0xA020_0000 | start
        }

        fn store_flat_tri(
            &mut self,
            isp: u32,
            tsp: u32,
            corners: [(f32, f32); 3],
            z: f32,
            colour: u32,
        ) -> u32 {
            let mut words = vec![isp, tsp, 0];
            for (x, y) in corners {
                words.extend([x, y, z].map(f32::to_bits));
                words.push(colour);
            }
            let start = self.append_params(&words);
            0x8020_0000 | start
        }

        fn store_gouraud_tri(
            &mut self,
            isp: u32,
            tsp: u32,
            verts: [(f32, f32, f32, u32); 3],
        ) -> u32 {
            let mut words = vec![isp | GOURAUD, tsp, 0];
            for (x, y, z, col) in verts {
                words.extend([x, y, z].map(f32::to_bits));
                words.push(col);
            }
            let start = self.append_params(&words);
            0x8020_0000 | start
        }

        fn store_strip(
            &mut self,
            isp: u32,
            tsp: u32,
            mask: u32,
            verts: &[(f32, f32, f32, u32)],
        ) -> u32 {
            let mut words = vec![isp, tsp, 0];
            for &(x, y, z, col) in verts {
                words.extend([x, y, z].map(f32::to_bits));
                words.push(col);
            }
            let start = self.append_params(&words);
            ((mask & 0x3F) << 25) | (1 << 21) | start
        }

        fn store_textured_quad(&mut self, quad: TexturedQuadDesc) -> u32 {
            let [x0, y0, x1, y1] = quad.rect.map(f32::from);
            let [u0, v0, u1, v1] = quad.uv;
            let skip = if quad.offset.is_some() { 4_u32 } else { 3_u32 };
            let mut words = vec![quad.isp, quad.tsp, quad.tex];
            for (x, y, u, v) in [
                (x0, y0, u0, v0),
                (x1, y0, u1, v0),
                (x1, y1, u1, v1),
                (x0, y1, u0, v1),
            ] {
                words.extend([x, y, quad.z, u, v].map(f32::to_bits));
                words.push(quad.base);
                if let Some(off) = quad.offset {
                    words.push(off);
                }
            }
            let start = self.append_params(&words);
            0xA000_0000 | (skip << 21) | start
        }

        fn push_all(&mut self, list: usize, entry: u32) {
            for lists in &mut self.tiles {
                lists[list].push(entry);
            }
        }

        fn finalize_regions(&mut self) {
            let tiles = self.tiles.clone();
            let count = tiles.len();
            let mut region_addr = REGIONS;
            let mut list_addr = LISTS;
            for (tile_idx, lists) in tiles.into_iter().enumerate() {
                let last = if tile_idx + 1 == count { 1 << 31 } else { 0 };
                let tx = u32::try_from(tile_idx).unwrap();
                self.put_word(region_addr, last | (tx << 2));
                for (list_idx, items) in lists.into_iter().enumerate() {
                    let slot_addr = region_addr + 4 + 4 * u32::try_from(list_idx).unwrap();
                    if items.is_empty() {
                        self.put_word(slot_addr, 1 << 31);
                    } else {
                        self.put_word(slot_addr, list_addr);
                        for word in items {
                            self.put_word(list_addr, word);
                            list_addr += 4;
                        }
                        self.put_word(list_addr, 0xF000_0000);
                        list_addr += 4;
                    }
                }
                region_addr += 24;
            }
        }

        fn snapshot(&self) -> Snapshot<'_> {
            Snapshot {
                memory: &self.memory,
                palette: &self.palette,
                fog_table: &self.fog_table,
                registers: self.registers,
            }
        }
    }

    fn render_pvr2_rgba8(snapshot: &Snapshot<'_>, width: u32, height: u32) -> Vec<u8> {
        let mut out_mem = snapshot.memory.to_vec();
        render(snapshot, &mut out_mem);
        let stride_bytes = snapshot.registers.write_stride * 8;
        let mut rgba8 = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let addr = FRAME + y * stride_bytes + x * 4;
                let place = view32_to_view64(addr) as usize;
                // VRAM ARGB8888 little-endian bytes: [B, G, R, A].
                rgba8.extend_from_slice(&[
                    out_mem[place + 2],
                    out_mem[place + 1],
                    out_mem[place],
                    out_mem[place + 3],
                ]);
            }
        }
        rgba8
    }

    fn build_opaque_depth_cull_strip_scene() -> SceneBuilder {
        let mut scene = SceneBuilder::new(1, 0.25, 0xFF10_2030);
        scene.registers.cull = 8.0_f32.to_bits();

        // Two-triangle strip (T0 even + T1 odd) with Negative culling.
        let strip = scene.store_strip(
            GREATER_OR_EQUAL | CULL_NEG,
            REPLACE,
            0b11_0000,
            &[
                (2.0, 2.0, 0.6, 0xFFE0_3020),
                (14.0, 2.0, 0.6, 0xFFE0_3020),
                (2.0, 14.0, 0.6, 0xFFE0_3020),
                (14.0, 14.0, 0.6, 0xFFE0_3020),
            ],
        );
        // Back-facing triangle (negative area, odd=false) -> culled by CULL_NEG.
        let back_culled = scene.store_flat_tri(
            ALWAYS | CULL_NEG,
            REPLACE,
            [(0.0, 0.0), (0.0, 32.0), (32.0, 0.0)],
            0.95,
            0xFFFF_00FF,
        );
        // Tiny triangle (area = 2.0 < FPU_CULL_VAL = 8.0) -> culled by CULL_SMALL.
        let small_culled = scene.store_flat_tri(
            ALWAYS | CULL_SMALL,
            REPLACE,
            [(1.0, 1.0), (3.0, 1.0), (1.0, 2.0)],
            0.95,
            0xFFFF_FFFF,
        );
        // Equal-depth GREATER quad (fails against strip at 0.6, passes over bg at 0.25).
        let greater_quad =
            scene.store_flat_quad(GREATER, REPLACE, [8, 8, 24, 24], 0.6, 0xFF20_D040);
        // Near quad with Z-write disabled at z = 0.75, followed by LESS quad at z = 0.5.
        let no_zwrite = scene.store_flat_quad(
            GREATER_OR_EQUAL | Z_WRITE_DISABLE,
            REPLACE,
            [16, 0, 32, 16],
            0.75,
            0xFF30_50F0,
        );
        let behind_check = scene.store_flat_quad(LESS, REPLACE, [20, 4, 28, 12], 0.5, 0xFFF0_C010);

        for entry in [
            strip,
            back_culled,
            small_culled,
            greater_quad,
            no_zwrite,
            behind_check,
        ] {
            scene.push_all(OPAQUE, entry);
        }
        scene.finalize_regions();
        scene
    }

    fn build_gouraud_and_bg_scene() -> SceneBuilder {
        let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
        // Overwrite parameter block 0 with a Gouraud background triangle
        // using multiples of 32 over a 32x32 span so every pixel centre is exact.
        scene.param_end = 0;
        let _ = scene.store_gouraud_tri(
            0,
            REPLACE,
            [
                (0.0, 0.0, 0.25, 0xFF00_0040),
                (32.0, 0.0, 0.25, 0xFF40_0040),
                (0.0, 32.0, 0.25, 0xFF00_4040),
            ],
        );

        let gouraud_tri = scene.store_gouraud_tri(
            GREATER_OR_EQUAL,
            REPLACE,
            [
                (8.0, 8.0, 0.75, 0xFFE0_0000),
                (24.0, 8.0, 0.75, 0xFF00_E000),
                (24.0, 24.0, 0.75, 0xFF00_00E0),
            ],
        );
        scene.push_all(OPAQUE, gouraud_tri);
        scene.finalize_regions();
        scene
    }

    fn build_punch_through_scene() -> SceneBuilder {
        let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
        scene.registers.alpha_reference = 0x80;
        let tex_base = 0x0001_0000_u32;
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                let word = if (tx ^ ty) & 1 == 0 { 0xF2E4 } else { 0x4F00 };
                scene.put_wide_u16(tex_base + 2 * twiddled_index(tx, ty, 3, 3), word);
            }
        }

        let base_quad = scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 32, 32], 0.375, 0xFF20_2040);
        scene.push_all(OPAQUE, base_quad);

        let pt_tex = scene.store_textured_quad(TexturedQuadDesc {
            isp: TEXTURED,
            tsp: REPLACE,
            tex: ARGB4444 | (tex_base / 8),
            rect: [0, 0, 16, 32],
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.75,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        let pt_mid =
            scene.store_flat_quad(0, REPLACE | USE_ALPHA, [0, 0, 32, 24], 0.5, 0x80E0_6010);
        let pt_fail =
            scene.store_flat_quad(0, REPLACE | USE_ALPHA, [16, 0, 32, 16], 0.875, 0x7FFF_FFFF);
        for entry in [pt_tex, pt_mid, pt_fail] {
            scene.push_all(PUNCH_THROUGH, entry);
        }
        scene.finalize_regions();
        scene
    }

    fn populate_all_texture_formats(scene: &mut SceneBuilder) {
        scene.registers.palette_control = 3; // ARGB8888
        scene.registers.texture_control = 2; // stride = 64 texels
        scene.palette[3 * 16 + 2] = 0xFF12_A0F0;
        scene.palette[3 * 16 + 9] = 0xFFE8_4411;
        scene.palette[256 + 10] = 0xFF33_CC66;
        scene.palette[256 + 200] = 0xFFCC_3399;

        // Q0: Direct raster ARGB1555 (0x10000); Q1: Twiddled RGB565 (0x20000).
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                let w0 = if tx < 4 { 0xFC00 } else { 0x83E0 };
                scene.put_wide_u16(0x0001_0000 + 2 * (ty * 8 + tx), w0);
                let w1 = if ty < 4 { 0x001F } else { 0xFFE0 };
                scene.put_wide_u16(0x0002_0000 + 2 * twiddled_index(tx, ty, 3, 3), w1);
            }
        }
        // Q2: Palette4 bank 3 (0x30000); Q3: Palette8 bank 1 (0x40000).
        let mut pal4_bytes = [0_u8; 32];
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                let idx = twiddled_index(tx, ty, 3, 3);
                let nib = if (tx + ty) & 1 == 0 { 2_u8 } else { 9_u8 };
                pal4_bytes[(idx >> 1) as usize] |= nib << (4 * (idx & 1));
                scene.put_wide_u8(0x0004_0000 + idx, if tx < 4 { 10 } else { 200 });
            }
        }
        for (i, &byte) in pal4_bytes.iter().enumerate() {
            scene.put_wide_u8(0x0003_0000 + u32::try_from(i).unwrap(), byte);
        }
        // Q4: VQ ARGB4444 (0x50000); Q5: Stride ARGB4444 (0x60000).
        let cb = 0x0005_0000 + vq_codebook_offset(7);
        for (slot, word) in [0xFA24_u16, 0xF2A4, 0xF24A, 0xFAA2].into_iter().enumerate() {
            scene.put_wide_u16(cb + u32::try_from(slot).unwrap() * 2, word);
        }
        for idx in 0..16_u32 {
            scene.put_wide_u8(0x0005_0000 + VQ_CODEBOOK_BYTES + idx, 7);
        }
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                let word = if ty < 4 { 0xF842 } else { 0xF248 };
                scene.put_wide_u16(0x0006_0000 + 2 * (ty * 64 + tx), word);
            }
        }
        // Q6: YUV422 twiddled (0x70000); Q7: Mipmapped 16x16 ARGB4444 (0x80000).
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                let yuv = if ty < 4 {
                    u16::from_le_bytes([128, if tx & 1 == 0 { 200 } else { 100 }])
                } else if tx & 1 == 0 {
                    u16::from_le_bytes([192, 128])
                } else {
                    u16::from_le_bytes([64, 160])
                };
                scene.put_wide_u16(0x0007_0000 + 2 * twiddled_index(tx, ty, 3, 3), yuv);
            }
        }
        for (log_side, word) in [
            (4_u32, 0xF48C_u16),
            (3, 0xF0F0),
            (2, 0xF00F),
            (1, 0xFFF0),
            (0, 0xFFFF),
        ] {
            let side = 1_u32 << log_side;
            let off = 0x0008_0000 + level_byte_offset(log_side, PixelFormat::Argb4444);
            for idx in 0..(side * side) {
                scene.put_wide_u16(off + 2 * idx, word);
            }
        }
    }

    fn build_all_texture_formats_scene() -> SceneBuilder {
        let mut scene = SceneBuilder::new(2, 0.25, 0xFF00_0000);
        populate_all_texture_formats(&mut scene);
        let quads: [([u16; 4], u32, u32); 8] = [
            ([0, 0, 16, 16], REPLACE, RASTER | (0x0001_0000 / 8)),
            ([16, 0, 32, 16], REPLACE, RGB565 | (0x0002_0000 / 8)),
            (
                [32, 0, 48, 16],
                REPLACE,
                PALETTE4 | (3 << 21) | (0x0003_0000 / 8),
            ),
            (
                [48, 0, 64, 16],
                REPLACE,
                PALETTE8 | (1 << 25) | (0x0004_0000 / 8),
            ),
            ([0, 16, 16, 32], REPLACE, VQ | ARGB4444 | (0x0005_0000 / 8)),
            (
                [16, 16, 32, 32],
                REPLACE,
                RASTER | STRIDE | ARGB4444 | (0x0006_0000 / 8),
            ),
            ([32, 16, 48, 32], REPLACE, YUV422 | (0x0007_0000 / 8)),
            (
                [48, 16, 64, 32],
                REPLACE | (4 << 8) | tex_size(1, 1),
                MIP_MAPPED | ARGB4444 | (0x0008_0000 / 8),
            ),
        ];
        for (rect, tsp, tex) in quads {
            let entry = scene.store_textured_quad(TexturedQuadDesc {
                isp: ALWAYS | TEXTURED,
                tsp,
                tex,
                rect,
                uv: [0.0, 0.0, 1.0, 1.0],
                z: 0.5,
                base: 0xFFFF_FFFF,
                offset: None,
            });
            scene.push_all(OPAQUE, entry);
        }
        scene.finalize_regions();
        scene
    }

    fn build_uv_address_and_filter_scene() -> SceneBuilder {
        let mut scene = SceneBuilder::new(2, 0.25, 0xFF00_0000);
        scene.registers.half_offset = 7; // ISP + TSP pixel centres + texel centre
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                let word = if tx < 4 { 0xFF00 } else { 0xF00F };
                scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), word);
            }
        }
        let tex = ARGB4444 | (0x0001_0000 / 8);

        // Repeat + Point.
        let q0 = scene.store_textured_quad(TexturedQuadDesc {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE,
            tex,
            rect: [0, 0, 16, 32],
            uv: [0.0, 0.0, 2.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        // Clamp + Bilinear.
        let q1 = scene.store_textured_quad(TexturedQuadDesc {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE | CLAMP_U | CLAMP_V | BILINEAR,
            tex,
            rect: [16, 0, 32, 32],
            uv: [0.0, 0.0, 2.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        // Flip (Mirror) + Point.
        let q2 = scene.store_textured_quad(TexturedQuadDesc {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE | FLIP_U,
            tex,
            rect: [32, 0, 48, 32],
            uv: [0.0, 0.0, 2.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        // Modulate + Offset + IgnoreTextureAlpha.
        let q3 = scene.store_textured_quad(TexturedQuadDesc {
            isp: ALWAYS | TEXTURED | OFFSET,
            tsp: REPLACE | SHADE_MODULATE | IGNORE_TEX_ALPHA | CLAMP_U | FLIP_U,
            tex,
            rect: [48, 0, 64, 32],
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFF80_8080,
            offset: Some(0x0010_2030),
        });
        for entry in [q0, q1, q2, q3] {
            scene.push_all(OPAQUE, entry);
        }
        scene.finalize_regions();
        scene
    }

    #[test]
    fn gpu01_opaque_depth_cull_strip_and_untextured_fallback_parity() {
        let scene = build_opaque_depth_cull_strip_scene();
        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 32, 32);

        let (translated, atlas) = translate_snapshot(&snap, TranslateConfig::native(32, 32))
            .expect("untextured opaque scene translates cleanly");
        assert!(atlas.is_empty());
        assert_eq!(translated.stats.regions_visited, 1);
        assert_eq!(translated.stats.primitives_culled, 2);
        assert_eq!(translated.stats.opaque_primitives, 5);
        assert_eq!(translated.stats.textured_commands, 0);
        assert!(
            translated
                .draw_list
                .commands()
                .iter()
                .any(|c| c.cull == CullMode::Back)
        );
        assert!(
            translated
                .draw_list
                .commands()
                .iter()
                .any(|c| !c.depth_write)
        );
        assert!(
            translated
                .draw_list
                .commands()
                .iter()
                .any(|c| c.depth_compare == DepthCompare::Less)
        );

        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend
            .submit_and_readback(&translated.draw_list)
            .expect("untextured draw list runs through SoftwareFallbackBackend");
        let diff = compare_rgba8(&expected, &actual.rgba8, 32, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "opaque scene diverged: {diff:?}"
        );
    }

    #[test]
    fn gpu01_gouraud_and_background_plane_exact_parity() {
        let scene = build_gouraud_and_bg_scene();
        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 32, 32);

        let (translated, _atlas) = translate_snapshot(&snap, TranslateConfig::native(32, 32))
            .expect("gouraud scene translates cleanly");
        assert_eq!(translated.stats.background_draws, 1);

        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend.submit_and_readback(&translated.draw_list).unwrap();
        let diff = compare_rgba8(&expected, &actual.rgba8, 32, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "gouraud/background scene diverged: {diff:?}"
        );
    }

    #[test]
    fn gpu01_punch_through_alpha_ref_exact_parity() {
        let scene = build_punch_through_scene();
        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 32, 32);

        let (translated, atlas) = translate_snapshot(&snap, TranslateConfig::native(32, 32))
            .expect("punch-through scene translates cleanly");
        assert_eq!(translated.stats.punch_through_primitives, 3);
        let pt_cmds: Vec<_> = translated
            .draw_list
            .commands()
            .iter()
            .filter(|cmd| cmd.pass == DrawPassKind::PunchThrough)
            .collect();
        assert!(!pt_cmds.is_empty());
        for cmd in pt_cmds {
            assert_eq!(cmd.alpha_ref, 0x80);
            assert_eq!(cmd.depth_compare, DepthCompare::GreaterOrEqual);
            assert!(cmd.depth_write);
        }

        // Unbound SoftwareFallbackBackend must still reject textured commands.
        let mut backend = SoftwareFallbackBackend::default();
        assert_eq!(
            backend.submit_and_readback(&translated.draw_list),
            Err(Draw3dError::UnsupportedFeature("textured draws"))
        );

        let actual = backend
            .submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
            .unwrap();
        let diff = compare_rgba8(&expected, &actual.rgba8, 32, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "punch-through scene diverged: {diff:?}"
        );
    }

    #[test]
    fn gpu02_all_texture_formats_decode_pack_and_render_with_exact_parity() {
        let scene = build_all_texture_formats_scene();
        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 64, 32);

        let (translated, atlas) = translate_snapshot(&snap, TranslateConfig::native(64, 32))
            .expect("all-formats textured scene translates cleanly");
        assert_eq!(atlas.texture_count(), 8);
        assert_eq!(atlas.binding_count(), 8);

        // Verify every decoded entry matches top-pvr2 Texture::texel bit-for-bit.
        for binding in atlas.bindings() {
            let entry = atlas.entry(&binding.key).unwrap();
            let tsp_size_u = entry.width.trailing_zeros() - 3;
            let tsp_size_v = entry.height.trailing_zeros() - 3;
            let tsp = TspWord(tex_size(tsp_size_u, tsp_size_v));
            let tex = Texture::new(&snap, tsp, entry.key.control);
            assert_eq!(tex.size(), [entry.width, entry.height]);
            for y in 0..entry.height {
                for x in 0..entry.width {
                    let [alpha, red, green, blue] = tex.texel(x, y);
                    assert_eq!(entry.pixel(x, y), Some([red, green, blue, alpha]));
                }
            }
        }

        // Verify mip-map base level metadata and sub-level decode helper.
        let mip_control = TextureControl(MIP_MAPPED | ARGB4444 | (0x0008_0000 / 8));
        let mip_tsp = TspWord(REPLACE | tex_size(1, 1));
        let (lw, lh, level1_rgba) =
            decode_texture_level_rgba8(&snap, mip_tsp, mip_control, 1).expect("mip level 1 exists");
        assert_eq!((lw, lh), (8, 8));
        assert_eq!(&level1_rgba[0..4], &[0x00, 0xFF, 0x00, 0xFF]);

        // Verify deterministic shelf-packed atlas sheet preserves every texel.
        let sheet = atlas.pack_atlas_sheet(32).expect("non-empty atlas sheet");
        assert_eq!(sheet.placements.len(), 8);
        for entry in atlas.entries() {
            let rect = sheet.placement(&entry.key).expect("entry placed in sheet");
            assert_eq!((rect.width, rect.height), (entry.width, entry.height));
            assert_eq!(sheet.pixel(rect.x, rect.y), entry.pixel(0, 0));
            assert_eq!(
                sheet.pixel(rect.x + rect.width - 1, rect.y + rect.height - 1),
                entry.pixel(entry.width - 1, entry.height - 1)
            );
        }

        // Verify deterministic texture_ids across independent atlas runs.
        let (_translated_b, atlas_b) = translate_snapshot(&snap, TranslateConfig::native(64, 32))
            .expect("second translation succeeds");
        let ids_a: Vec<u64> = atlas.bindings().map(|b| b.texture_id).collect();
        let ids_b: Vec<u64> = atlas_b.bindings().map(|b| b.texture_id).collect();
        assert_eq!(ids_a, ids_b);

        // Verify full-frame exact parity through SoftwareFallbackBackend.
        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend
            .submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
            .unwrap();
        let diff = compare_rgba8(&expected, &actual.rgba8, 64, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "all-texture-formats scene diverged: {diff:?}"
        );
    }

    #[test]
    fn gpu02_uv_address_filter_combine_and_invalidation_semantics() {
        let scene = build_uv_address_and_filter_scene();
        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 64, 32);

        let (translated, mut atlas) = translate_snapshot(&snap, TranslateConfig::native(64, 32))
            .expect("filter scene translates cleanly");
        // All 4 quads reference the same VRAM texture with 4 distinct sampler bindings!
        assert_eq!(atlas.texture_count(), 1);
        assert_eq!(atlas.binding_count(), 4);

        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend
            .submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
            .unwrap();
        let diff = compare_rgba8(&expected, &actual.rgba8, 64, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "UV/filter scene diverged: {diff:?}"
        );

        // Verify Clamp wins over Flip, Trilinear without mipmap degrades to Point,
        // and Trilinear with mipmap maps to Trilinear.
        let ctrl_plain = TextureControl(ARGB4444 | (0x0001_0000 / 8));
        let ctrl_mip = TextureControl(MIP_MAPPED | ARGB4444 | (0x0001_0000 / 8));
        let b_plain_tri = atlas.bind_texture(
            &snap,
            IspTspWord(TEXTURED),
            TspWord(REPLACE | CLAMP_U | FLIP_U | TRILINEAR_A | SHADE_DECAL_ALPHA),
            ctrl_plain,
        );
        assert_eq!(b_plain_tri.sampler.address_u, TextureAddressMode::Clamp);
        assert_eq!(b_plain_tri.sampler.filter, TextureFilter3d::Point);
        assert_eq!(b_plain_tri.sampler.combine, TextureCombineMode::DecalAlpha);
        assert_eq!(b_plain_tri.pvr2_filter, Pvr2FilterMode::TrilinearA);

        let b_mip_tri = atlas.bind_texture(
            &snap,
            IspTspWord(TEXTURED),
            TspWord(REPLACE | TRILINEAR_A | SHADE_MODULATE_ALPHA),
            ctrl_mip,
        );
        assert_eq!(b_mip_tri.sampler.filter, TextureFilter3d::Trilinear);
        assert_eq!(b_mip_tri.sampler.combine, TextureCombineMode::ModulateAlpha);
        assert_eq!(b_mip_tri.mip_levels, 4);
    }

    #[test]
    fn gpu02_surgical_vram_and_palette_invalidation() {
        let mut pal_scene = build_all_texture_formats_scene();
        pal_scene.registers.palette_control = 1; // RGB565 palette mode
        let pal_snap = pal_scene.snapshot();
        let mut inv_atlas = GpuTextureAtlas::new();
        let rgb_bind = inv_atlas.bind_texture(
            &pal_snap,
            IspTspWord(TEXTURED),
            TspWord(REPLACE),
            TextureControl(RGB565 | (0x0002_0000 / 8)),
        );
        let pal4_bind = inv_atlas.bind_texture(
            &pal_snap,
            IspTspWord(TEXTURED),
            TspWord(REPLACE),
            TextureControl(PALETTE4 | (3 << 21) | (0x0003_0000 / 8)),
        );
        assert_eq!(rgb_bind.invalidation.revision, 1);
        assert_eq!(pal4_bind.invalidation.revision, 1);
        assert_eq!(pal4_bind.invalidation.palette_format, 1);

        // Touching palette bank 0 leaves bank 3 and RGB565 intact.
        inv_atlas.invalidate_palette_entry(0);
        assert!(inv_atlas.binding(pal4_bind.texture_id).is_some());
        assert!(inv_atlas.binding(rgb_bind.texture_id).is_some());

        // Touching palette bank 3 invalidates pal4_bind only.
        inv_atlas.invalidate_palette_entry(3 * 16 + 2);
        assert!(inv_atlas.binding(pal4_bind.texture_id).is_none());
        assert!(inv_atlas.binding(rgb_bind.texture_id).is_some());

        // Re-binding pal4_bind bumps revision and decode_epoch cleanly.
        let pal4_rebound = inv_atlas.bind_texture(
            &pal_snap,
            IspTspWord(TEXTURED),
            TspWord(REPLACE),
            TextureControl(PALETTE4 | (3 << 21) | (0x0003_0000 / 8)),
        );
        assert_eq!(pal4_rebound.texture_id, pal4_bind.texture_id);
        assert_eq!(pal4_rebound.invalidation.revision, 2);
        assert!(pal4_rebound.invalidation.decode_epoch > pal4_bind.invalidation.decode_epoch);

        // Touching VRAM page covering 0x0002_0000 invalidates rgb_bind only.
        inv_atlas.invalidate_vram_page(0x0002_0000 / 4096);
        assert!(inv_atlas.binding(rgb_bind.texture_id).is_none());
        assert!(inv_atlas.binding(pal4_rebound.texture_id).is_some());
    }

    #[test]
    fn gpu01_clip_rects_and_play_scale_guards() {
        let mut scene = SceneBuilder::new(1, 0.25, 0xFF10_1010);
        let quad = scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 32, 32], 0.5, 0xFFE0_4020);
        scene.push_all(OPAQUE, quad);
        scene.finalize_regions();
        let snap = scene.snapshot();

        // Scale > 1x is forbidden under Exact.
        let scale2 = InternalScale::new(2).unwrap();
        let exact_scaled = TranslateConfig::native(32, 32).with_exact_profile(true);
        let bad_cfg = TranslateConfig {
            scale: scale2,
            ..exact_scaled
        };
        assert_eq!(
            translate_snapshot(&snap, bad_cfg).unwrap_err(),
            TranslateError::ScaleForbiddenInExact(scale2)
        );

        // Play-only 2x scale succeeds and renders a 64x64 frame.
        let (play_frame, _) =
            translate_snapshot(&snap, TranslateConfig::play_scaled(32, 32, scale2)).unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        let upscaled = backend.submit_and_readback(&play_frame.draw_list).unwrap();
        assert_eq!((upscaled.width, upscaled.height), (64, 64));
        assert_eq!(upscaled.pixel(32, 32), Some([0xE0, 0x40, 0x20, 0xFF]));

        // Explicit user clip rect clips geometry inside [4..12, 8..16).
        let clip = Rect {
            x: 4,
            y: 8,
            width: 8,
            height: 8,
        };
        let (clipped_frame, _) =
            translate_snapshot(&snap, TranslateConfig::native(32, 32).with_user_clip(clip))
                .unwrap();
        let rendered = backend
            .submit_and_readback(&clipped_frame.draw_list)
            .unwrap();
        assert_eq!(rendered.pixel(3, 8), Some([0x10, 0x10, 0x10, 0xFF]));
        assert_eq!(rendered.pixel(4, 8), Some([0xE0, 0x40, 0x20, 0xFF]));
        assert_eq!(rendered.pixel(11, 15), Some([0xE0, 0x40, 0x20, 0xFF]));
        assert_eq!(rendered.pixel(12, 15), Some([0x10, 0x10, 0x10, 0xFF]));

        // Invalid out-of-bounds user clip is rejected.
        let bad_clip = Rect {
            x: 28,
            y: 0,
            width: 8,
            height: 8,
        };
        assert_eq!(
            translate_snapshot(
                &snap,
                TranslateConfig::native(32, 32).with_user_clip(bad_clip)
            )
            .unwrap_err(),
            TranslateError::InvalidUserClip {
                clip: bad_clip,
                width: 32,
                height: 32,
            }
        );
    }

    #[test]
    fn gpu02_frame_pins_prevent_mid_frame_eviction_under_small_budget() {
        let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
        // Two distinct 8x8 RGBA8 textures = 256 bytes each (512 bytes > 256-byte budget).
        for ty in 0..8_u32 {
            for tx in 0..8_u32 {
                scene.put_wide_u16(0x0001_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xFF00);
                scene.put_wide_u16(0x0002_0000 + 2 * twiddled_index(tx, ty, 3, 3), 0xF0F0);
            }
        }
        let left = scene.store_textured_quad(TexturedQuadDesc {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE,
            tex: ARGB4444 | (0x0001_0000 / 8),
            rect: [0, 0, 16, 32],
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        let right = scene.store_textured_quad(TexturedQuadDesc {
            isp: ALWAYS | TEXTURED,
            tsp: REPLACE,
            tex: ARGB4444 | (0x0002_0000 / 8),
            rect: [16, 0, 32, 32],
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0.5,
            base: 0xFFFF_FFFF,
            offset: None,
        });
        scene.push_all(OPAQUE, left);
        scene.push_all(OPAQUE, right);
        scene.finalize_regions();

        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 32, 32);

        let mut atlas = GpuTextureAtlas::with_budget(256);
        let translated =
            translate_snapshot_with_atlas(&snap, TranslateConfig::native(32, 32), &mut atlas)
                .expect("translation succeeds under tight budget");
        assert_eq!(atlas.texture_count(), 2);
        assert_eq!(atlas.binding_count(), 2);

        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend
            .submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
            .expect("pinned frame bindings remain resolvable without UnknownTexture");
        let diff = compare_rgba8(&expected, &actual.rgba8, 32, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "small-budget textured scene diverged: {diff:?}"
        );

        // Starting the next frame releases previous-frame pins back to budget.
        atlas.begin_frame();
        assert!(atlas.texture_count() <= 1);
    }

    #[test]
    fn gpu01_revisited_tile_flat_background_reset_and_keep_z_parity() {
        let mut scene = SceneBuilder::new(2, 0.25, 0xFF10_2030);
        let t0_first =
            scene.store_flat_quad(GREATER_OR_EQUAL, REPLACE, [0, 0, 32, 32], 0.8, 0xFFE0_2020);
        let t0_second =
            scene.store_flat_quad(GREATER_OR_EQUAL, REPLACE, [8, 8, 24, 24], 0.5, 0xFF20_E040);
        let t1_first =
            scene.store_flat_quad(GREATER_OR_EQUAL, REPLACE, [32, 0, 64, 32], 0.8, 0xFF20_40E0);
        let t1_occluded =
            scene.store_flat_quad(GREATER_OR_EQUAL, REPLACE, [40, 8, 56, 24], 0.5, 0xFFF0_E010);
        let t1_near = scene.store_flat_quad(
            GREATER_OR_EQUAL,
            REPLACE,
            [44, 12, 52, 20],
            0.9,
            0xFF20_E0E0,
        );

        // Build 4 explicit region entries:
        // 0: tile 0 (keep_z = false), draws red at z=0.8
        // 1: tile 0 revisited (keep_z = false -> resets colour & depth), draws green at z=0.5
        // 2: tile 1 (keep_z = false, no_flush = true), draws blue at z=0.8
        // 3: tile 1 revisited (keep_z = true -> keeps colour & depth), draws yellow (z=0.5) + cyan (z=0.9)
        let entries: [(u32, &[u32]); 4] = [
            (0_u32, &[t0_first]),
            (0_u32, &[t0_second]),
            ((1_u32 << 28) | (1 << 2), &[t1_first]),
            (
                (1_u32 << 31) | (1 << 30) | (1 << 2),
                &[t1_occluded, t1_near],
            ),
        ];
        let mut region_addr = REGIONS;
        let mut list_addr = LISTS;
        for (control, opaque_items) in entries {
            scene.put_word(region_addr, control);
            scene.put_word(region_addr + 4, list_addr);
            for &word in opaque_items {
                scene.put_word(list_addr, word);
                list_addr += 4;
            }
            scene.put_word(list_addr, 0xF000_0000);
            list_addr += 4;
            for empty_slot in 1..5_u32 {
                scene.put_word(region_addr + 4 + 4 * empty_slot, 1 << 31);
            }
            region_addr += 24;
        }

        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 64, 32);
        let (translated, _) = translate_snapshot(&snap, TranslateConfig::native(64, 32)).unwrap();
        assert_eq!(translated.stats.regions_visited, 4);
        assert_eq!(translated.stats.background_draws, 1);

        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend.submit_and_readback(&translated.draw_list).unwrap();
        let diff = compare_rgba8(&expected, &actual.rgba8, 64, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "revisited tile background reset / keep_z diverged: {diff:?}"
        );
    }

    #[test]
    fn gpu01_half_offset_split_isp_tsp_and_negative_quad_clamp_parity() {
        let mut scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
        scene.registers.half_offset = 1; // ISP pixel centres (0.5), TSP pixel corners (0.0)
        scene.param_end = 0;
        let _ = scene.store_gouraud_tri(
            0,
            REPLACE,
            [
                (0.0, 0.0, 0.25, 0xFF20_2040),
                (32.0, 0.0, 0.25, 0xFF60_2040),
                (0.0, 32.0, 0.25, 0xFF20_6040),
            ],
        );

        let tri = scene.store_gouraud_tri(
            GREATER_OR_EQUAL,
            REPLACE,
            [
                (8.0, 8.0, 0.75, 0xFF20_2020),
                (24.0, 8.0, 0.75, 0xFFE0_2020),
                (24.0, 24.0, 0.75, 0xFFE0_E020),
            ],
        );
        scene.push_all(OPAQUE, tri);
        scene.finalize_regions();

        let snap = scene.snapshot();
        let expected = render_pvr2_rgba8(&snap, 32, 32);
        let (translated, _) = translate_snapshot(&snap, TranslateConfig::native(32, 32)).unwrap();
        let mut backend = SoftwareFallbackBackend::default();
        let actual = backend.submit_and_readback(&translated.draw_list).unwrap();
        let diff = compare_rgba8(&expected, &actual.rgba8, 32, 32, CompareMask::Full).unwrap();
        assert!(
            diff.is_full_frame_exact(),
            "HALF_OFFSET=1 split ISP/TSP parity diverged: {diff:?}"
        );

        // Verify negative extrapolated quad corner 3 clamps to 0 (never wraps to 255):
        // plane R(x,y) = c0 + (c1 - c0)*(x/16) + (c2 - c1)*(y/16), so at (0, 16)
        // R = 10 + 10 - 200 = -180 < 0.
        let mut clamp_scene = SceneBuilder::new(1, 0.25, 0xFF00_0000);
        let mut words = vec![ALWAYS | GOURAUD, REPLACE, 0];
        for (x, y, z, col) in [
            (0.0_f32, 0.0_f32, 0.5_f32, 0xFF0A_0A0A_u32),
            (16.0, 0.0, 0.5, 0xFFC8_C8C8),
            (16.0, 16.0, 0.5, 0xFF0A_0A0A),
            (0.0, 16.0, 0.5, 0x0000_0000),
        ] {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(col);
        }
        let start = clamp_scene.append_params(&words);
        clamp_scene.push_all(OPAQUE, 0xA020_0000 | start);
        clamp_scene.finalize_regions();
        let clamp_snap = clamp_scene.snapshot();
        let (clamp_frame, _) =
            translate_snapshot(&clamp_snap, TranslateConfig::native(32, 32)).unwrap();
        let corner3 = clamp_frame.draw_list.vertices()[3];
        assert_eq!(corner3.base_color, [0, 0, 0, 255]);
    }

    #[test]
    fn gpu01_rejects_cross_coordinate_continuation_and_non_replace_opaque_blend() {
        // Cross-coordinate tile buffer continuation (`no_flush` on tile 0 -> `keep_z` on tile 1).
        let mut cont_scene = SceneBuilder::new(2, 0.25, 0xFF10_2030);
        let quad = cont_scene.store_flat_quad(ALWAYS, REPLACE, [0, 0, 32, 32], 0.5, 0xFFE0_4020);
        let entries: [(u32, &[u32]); 2] = [
            (1_u32 << 28, &[quad]),
            ((1_u32 << 31) | (1 << 30) | (1 << 2), &[quad]),
        ];
        let mut region_addr = REGIONS;
        let mut list_addr = LISTS;
        for (control, opaque_items) in entries {
            cont_scene.put_word(region_addr, control);
            cont_scene.put_word(region_addr + 4, list_addr);
            for &word in opaque_items {
                cont_scene.put_word(list_addr, word);
                list_addr += 4;
            }
            cont_scene.put_word(list_addr, 0xF000_0000);
            list_addr += 4;
            for empty_slot in 1..5_u32 {
                cont_scene.put_word(region_addr + 4 + 4 * empty_slot, 1 << 31);
            }
            region_addr += 24;
        }
        let cont_snap = cont_scene.snapshot();
        assert_eq!(
            translate_snapshot(&cont_snap, TranslateConfig::native(64, 32)).unwrap_err(),
            TranslateError::UnsupportedFeature("cross-coordinate tile buffer continuation")
        );

        // Non-replace opaque TSP blend factors (`Zero` / `Zero` instead of `One` / `Zero`).
        let mut blend_scene = SceneBuilder::new(1, 0.25, 0xFF10_2030);
        let zero_blend_quad =
            blend_scene.store_flat_quad(ALWAYS, NO_FOG, [0, 0, 32, 32], 0.5, 0xFFE0_4020);
        blend_scene.push_all(OPAQUE, zero_blend_quad);
        blend_scene.finalize_regions();
        let blend_snap = blend_scene.snapshot();
        assert_eq!(
            translate_snapshot(&blend_snap, TranslateConfig::native(32, 32)).unwrap_err(),
            TranslateError::UnsupportedFeature("opaque TSP blend factors")
        );
    }

    #[test]
    fn gpu01_rejects_unsupported_fog_mode_and_active_colour_clamp() {
        // Fog enabled (`PerVertex` instead of `NoFog`) must fail explicitly.
        let mut fog_scene = SceneBuilder::new(1, 0.25, 0xFF10_2030);
        let fog_quad = fog_scene.store_flat_quad(
            ALWAYS,
            SRC_ONE | FOG_VERTEX,
            [0, 0, 32, 32],
            0.5,
            0xFFE0_4020,
        );
        fog_scene.push_all(OPAQUE, fog_quad);
        fog_scene.finalize_regions();
        let fog_snap = fog_scene.snapshot();
        assert_eq!(
            translate_snapshot(&fog_snap, TranslateConfig::native(32, 32)).unwrap_err(),
            TranslateError::UnsupportedFeature("fog mode")
        );

        // Active colour clamp with non-full-range limits must fail explicitly.
        let mut clamp_scene = SceneBuilder::new(1, 0.25, 0xFF10_2030);
        clamp_scene.registers.clamp_min = 0x0010_1010;
        clamp_scene.registers.clamp_max = 0xFFFF_FFFF;
        let clamp_quad = clamp_scene.store_flat_quad(
            ALWAYS,
            REPLACE | COLOUR_CLAMP,
            [0, 0, 32, 32],
            0.5,
            0xFFE0_4020,
        );
        clamp_scene.push_all(OPAQUE, clamp_quad);
        clamp_scene.finalize_regions();
        let clamp_snap = clamp_scene.snapshot();
        assert_eq!(
            translate_snapshot(&clamp_snap, TranslateConfig::native(32, 32)).unwrap_err(),
            TranslateError::UnsupportedFeature("colour clamp")
        );

        // Full-range no-op clamp (`0x0000_0000..=0xFFFF_FFFF`) translates cleanly.
        clamp_scene.registers.clamp_min = 0;
        let noop_snap = clamp_scene.snapshot();
        assert!(translate_snapshot(&noop_snap, TranslateConfig::native(32, 32)).is_ok());
    }

    #[test]
    fn gpu01_02_parity_report_verifies_all_exact() {
        struct SceneCase {
            name: &'static str,
            build: fn() -> SceneBuilder,
            width: u32,
            height: u32,
        }

        let mut report = ParityReport::new();
        let mut backend = SoftwareFallbackBackend::default();

        let cases = [
            SceneCase {
                name: "gpu01_opaque_depth_cull_strip",
                build: build_opaque_depth_cull_strip_scene,
                width: 32,
                height: 32,
            },
            SceneCase {
                name: "gpu01_gouraud_and_bg_plane",
                build: build_gouraud_and_bg_scene,
                width: 32,
                height: 32,
            },
            SceneCase {
                name: "gpu01_punch_through_pt_alpha_ref",
                build: build_punch_through_scene,
                width: 32,
                height: 32,
            },
            SceneCase {
                name: "gpu02_all_texture_formats",
                build: build_all_texture_formats_scene,
                width: 64,
                height: 32,
            },
            SceneCase {
                name: "gpu02_uv_address_and_bilinear_filter",
                build: build_uv_address_and_filter_scene,
                width: 64,
                height: 32,
            },
        ];

        for case in cases {
            let scene = (case.build)();
            let snap = scene.snapshot();
            let expected = render_pvr2_rgba8(&snap, case.width, case.height);
            let (translated, atlas) =
                translate_snapshot(&snap, TranslateConfig::native(case.width, case.height))
                    .unwrap();
            let actual = if atlas.is_empty() {
                backend.submit_and_readback(&translated.draw_list).unwrap()
            } else {
                backend
                    .submit_and_readback_with_textures(&translated.draw_list, Some(&atlas))
                    .unwrap()
            };
            let diff = compare_rgba8(
                &expected,
                &actual.rgba8,
                case.width,
                case.height,
                CompareMask::Full,
            )
            .unwrap();
            report.record(case.name, diff);
        }

        assert_eq!(report.total_features(), 5);
        assert_eq!(report.failing_features(), 0);
        assert!(report.all_exact(), "parity report failed:\n{report}");
    }
}
