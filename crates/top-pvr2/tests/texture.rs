// SPDX-License-Identifier: MPL-2.0
//! Vector quantisation (VQ), mip-map level chains, stride textures, and VRAM
//! wrapping after §3.6, §3.7.9 and §8.4.2 of the system architecture document
//! (`PVR-15`).

use top_pvr2::frame::render;
use top_pvr2::number::Real;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::texture::{MipSelection, Texture};
use top_pvr2_format::param::{TextureControl, TspWord};
use top_pvr2_format::texture::{
    MAX_MIP_LOG2, PixelFormat, SIZE, VQ_CODEBOOK_BYTES, level_byte_offset, level_start,
    twiddled_index, view32_to_view64, vq_codebook_offset, vq_level_byte_offset,
};

const TEXTURED: u32 = 1 << 25;
const REPLACE: u32 = 1 << 29;
const NO_FOG: u32 = 2 << 22;
const BILINEAR: u32 = 1 << 13;
const TRILINEAR_A: u32 = 2 << 13;
const TRILINEAR_B: u32 = 3 << 13;
const CLAMP_U: u32 = 1 << 16;
const CLAMP_V: u32 = 1 << 15;
const FLIP_U: u32 = 1 << 18;
const RASTER: u32 = 1 << 26;
const STRIDE: u32 = 1 << 25;
const RGB565: u32 = 1 << 27;
const ARGB4444: u32 = 2 << 27;
const PALETTE4: u32 = 5 << 27;
const PALETTE8: u32 = 6 << 27;
const RESERVED_FMT: u32 = 7 << 27;
const VQ: u32 = 1 << 30;
const MIP_MAPPED: u32 = 1 << 31;

struct Bench {
    memory: Vec<u8>,
    palette: [u32; 1024],
    fog_table: [u32; 128],
    registers: Registers,
}

impl Bench {
    fn new() -> Self {
        Self {
            memory: vec![0; SIZE as usize],
            palette: [0; 1024],
            fog_table: [0; 128],
            registers: Registers::default(),
        }
    }

    fn write_u16(&mut self, byte_offset: u32, word: u16) {
        let [lo, hi] = word.to_le_bytes();
        self.memory[(byte_offset & (SIZE - 1)) as usize] = lo;
        self.memory[(byte_offset.wrapping_add(1) & (SIZE - 1)) as usize] = hi;
    }

    fn write_vq_entry16(&mut self, base: u32, code: u32, texels: [u16; 4]) {
        let entry = base.wrapping_add(vq_codebook_offset(code));
        for (slot, word) in texels.into_iter().enumerate() {
            let offset = u32::try_from(slot).unwrap() * 2;
            self.write_u16(entry.wrapping_add(offset), word);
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

fn real(value: f32) -> Real {
    Real::from_bits(value.to_bits())
}

#[test]
fn vq_codebook_argb1555_rgb565_argb4444_and_rectangular_blocks() {
    let mut bench = Bench::new();
    let base: u32 = 0x1000;
    let addr = base / 8;

    // Entry 0: ARGB4444 four distinct texels in twiddled order (0,0), (0,1), (1,0), (1,1).
    bench.write_vq_entry16(base, 0, [0xF123, 0x8ABC, 0x4567, 0x0DEF]);
    // Entry 17: ARGB1555 primary colours + transparent black.
    bench.write_vq_entry16(base, 17, [0xFC00, 0x83E0, 0x801F, 0x0000]);
    // Entry 255 (last entry): RGB565 primaries + mid grey.
    bench.write_vq_entry16(base, 255, [0xF800, 0x07E0, 0x001F, 0x4208]);

    // 16×8 rectangular VQ texture:
    // - block (0, 0) -> twiddled index 0..3 -> index byte 0 -> entry 0
    // - block (1, 0) -> twiddled index 8..11 -> index byte 2 -> entry 255
    // - block (4, 0) -> texels (8..10, 0..2), twiddled index 64..67 -> index byte 16 -> entry 17
    bench.memory[(base + VQ_CODEBOOK_BYTES) as usize] = 0;
    bench.memory[(base + VQ_CODEBOOK_BYTES + 2) as usize] = 255;
    bench.memory[(base + VQ_CODEBOOK_BYTES + 16) as usize] = 17;

    let scene = bench.snapshot();
    // u_size = 16 (1 << 3), v_size = 8 (0).
    let tsp = TspWord(1 << 3);

    let argb4444 = Texture::new(&scene, tsp, TextureControl(VQ | ARGB4444 | addr));
    assert!(argb4444.is_vq());
    assert!(!argb4444.is_mipmapped());
    assert!(!argb4444.is_stride());
    assert_eq!(argb4444.size(), [16, 8]);
    assert_eq!(
        [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(x, y)| argb4444.texel(x, y)),
        [
            [0xFF, 0x11, 0x22, 0x33],
            [0x88, 0xAA, 0xBB, 0xCC],
            [0x44, 0x55, 0x66, 0x77],
            [0x00, 0xDD, 0xEE, 0xFF],
        ]
    );

    let rgb565 = Texture::new(&scene, tsp, TextureControl(VQ | RGB565 | addr));
    assert_eq!(
        [(2, 0), (2, 1), (3, 0), (3, 1)].map(|(x, y)| rgb565.texel(x, y)),
        [
            [0xFF, 0xFF, 0x00, 0x00],
            [0xFF, 0x00, 0xFF, 0x00],
            [0xFF, 0x00, 0x00, 0xFF],
            [0xFF, 0x42, 0x41, 0x42],
        ]
    );

    let argb1555 = Texture::new(&scene, tsp, TextureControl(VQ | addr));
    let expected_1555 = [
        [0xFF, 0xFF, 0x00, 0x00],
        [0xFF, 0x00, 0xFF, 0x00],
        [0xFF, 0x00, 0x00, 0xFF],
        [0x00, 0x00, 0x00, 0x00],
    ];
    assert_eq!(
        [(8, 0), (8, 1), (9, 0), (9, 1)].map(|(x, y)| argb1555.texel(x, y)),
        expected_1555
    );

    // Format code 7 is reserved and decoded identically to ARGB1555.
    let reserved = Texture::new(&scene, tsp, TextureControl(VQ | RESERVED_FMT | addr));
    assert_eq!(
        [(8, 0), (8, 1), (9, 0), (9, 1)].map(|(x, y)| reserved.texel(x, y)),
        expected_1555
    );
}

#[test]
fn vq_palette4_and_palette8_codebooks() {
    let mut bench = Bench::new();
    bench.registers.palette_control = 3; // ARGB8888 palette entries.
    let base: u32 = 0x2000;
    let addr = base / 8;

    // 8-bit palette bank 2: 8 distinct entries in code-book entry 5 (2×4 twiddled block).
    for i in 0..8_u32 {
        bench.palette[(2 * 256 + 0x10 + i) as usize] = 0xFF00_0000 | (i << 16) | (i << 8) | i;
        bench.memory[(base + vq_codebook_offset(5) + i) as usize] = u8::try_from(0x10 + i).unwrap();
    }
    bench.memory[(base + VQ_CODEBOOK_BYTES) as usize] = 5;

    // 4-bit palette bank 37: 16 distinct entries in code-book entry 9 (4×4 twiddled block).
    for i in 0..16_u32 {
        bench.palette[(37 * 16 + i) as usize] = 0xFF10_2000 | (i << 4) | i;
    }
    bench.memory[(base + vq_codebook_offset(9)) as usize..][..8]
        .copy_from_slice(&[0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE]);
    bench.memory[(base + VQ_CODEBOOK_BYTES + 1) as usize] = 9;

    let scene = bench.snapshot();
    let pal8 = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(VQ | PALETTE8 | (2 << 25) | addr),
    );
    assert!(pal8.is_vq());
    assert_eq!(pal8.stride(), None);
    let order8 = [
        (0, 0),
        (0, 1),
        (1, 0),
        (1, 1),
        (0, 2),
        (0, 3),
        (1, 2),
        (1, 3),
    ];
    for (slot, (x, y)) in order8.into_iter().enumerate() {
        let v = u8::try_from(slot).unwrap();
        assert_eq!(pal8.texel(x, y), [0xFF, v, v, v]);
    }

    // Index byte 1 of a 4bpp VQ texture is twiddled texels 16..31: x in 0..4, y in 4..8.
    let pal4 = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(VQ | PALETTE4 | (37 << 21) | addr),
    );
    assert!(pal4.is_vq());
    assert_eq!(pal4.stride(), None);
    for y in 4..8_u32 {
        for x in 0..4_u32 {
            let sub = twiddled_index(x, y, 3, 3) % 16;
            let expected = (0xFF10_2000 | (sub << 4) | sub).to_be_bytes();
            assert_eq!(pal4.texel(x, y), expected, "({x}, {y})");
        }
    }
}

#[test]
fn small_vq_wraps_codebook_and_indices_across_vram_end() {
    let mut bench = Bench::new();
    // Place a 16-entry small VQ code book (entries 240..=255) at VRAM 0x0000..0x0080
    // with the index stream immediately after at 0x0080.
    let base = 0x0080_u32.wrapping_sub(VQ_CODEBOOK_BYTES) & (SIZE - 1);
    assert_eq!(base, 0x007F_F880);
    let addr = base / 8;

    // Entry 240 lands at 0x0000, entry 255 lands at 0x0078.
    bench.write_vq_entry16(base, 240, [0xF100, 0xF020, 0xF003, 0xF444]);
    bench.write_vq_entry16(base, 255, [0xFA00, 0xF0B0, 0xF00C, 0xFDDD]);
    // Index 0 -> block (0, 0) at 0x0080, index 1 -> block (0, 1) at 0x0081.
    bench.memory[0x0080] = 240;
    bench.memory[0x0081] = 255;

    let scene = bench.snapshot();
    let tex = Texture::new(&scene, TspWord(0), TextureControl(VQ | ARGB4444 | addr));
    assert_eq!(tex.texel(0, 0), [0xFF, 0x11, 0x00, 0x00]);
    assert_eq!(tex.texel(0, 1), [0xFF, 0x00, 0x22, 0x00]);
    assert_eq!(tex.texel(1, 0), [0xFF, 0x00, 0x00, 0x33]);
    assert_eq!(tex.texel(1, 1), [0xFF, 0x44, 0x44, 0x44]);
    assert_eq!(tex.texel(0, 2), [0xFF, 0xAA, 0x00, 0x00]);
    assert_eq!(tex.texel(1, 3), [0xFF, 0xDD, 0xDD, 0xDD]);

    // Bit 20 of TextureControl::address mirrors the 8 MiB VRAM window.
    let mirrored = Texture::new(
        &scene,
        TspWord(0),
        TextureControl(VQ | ARGB4444 | (1 << 20) | addr),
    );
    assert_eq!(mirrored.texel(0, 0), tex.texel(0, 0));
    assert_eq!(mirrored.texel(1, 3), tex.texel(1, 3));
}

#[test]
fn vq_mipmap_chain_all_levels_and_sample_mip_hook() {
    let mut bench = Bench::new();
    let base: u32 = 0x4000;
    let addr = base / 8;

    // 11 distinct code-book entries (1..=11), one per mip level from 1×1 to 1024×1024.
    for log2_side in 0..=MAX_MIP_LOG2 {
        let k = u16::try_from(log2_side + 1).unwrap();
        bench.write_vq_entry16(
            base,
            log2_side + 1,
            [
                0xF000 | k,
                0xF000 | (k << 4),
                0xF000 | (k << 8),
                0xF000 | (k << 8) | k,
            ],
        );
        let index_byte =
            base + VQ_CODEBOOK_BYTES + vq_level_byte_offset(log2_side, PixelFormat::Argb4444);
        bench.memory[index_byte as usize] = u8::try_from(log2_side + 1).unwrap();
    }

    let scene = bench.snapshot();
    // u_size = 1024 (7 << 3), v_size = 8 (0) ignored because mip-mapped textures are square.
    let full = Texture::new(
        &scene,
        TspWord(7 << 3),
        TextureControl(MIP_MAPPED | VQ | ARGB4444 | addr),
    );
    assert!(full.is_vq());
    assert!(full.is_mipmapped());
    assert!(!full.is_stride());
    assert_eq!(full.size(), [1024, 1024]);
    assert_eq!(full.levels(), 11);
    assert_eq!(full.mip_level(), 0);

    // Check every stored level from 0 (1024×1024) down to 10 (1×1).
    for level in 0..full.levels() {
        let log2_side = MAX_MIP_LOG2 - level;
        let k = u8::try_from(log2_side + 1).unwrap() * 0x11;
        let mip = full.level(level).unwrap();
        assert_eq!(mip.mip_level(), level);
        assert_eq!(mip.size(), [1 << log2_side; 2]);
        let expected_origin = if log2_side == 0 {
            // 1×1 sits at texel slot 3 -> sub-texel 3 of entry 1 (magenta).
            [0xFF, k, 0x00, k]
        } else {
            // 2×2..1024×1024 start at sub-texel 0 (blue).
            [0xFF, 0x00, 0x00, k]
        };
        assert_eq!(mip.texel(0, 0), expected_origin, "level {level}");
        assert_eq!(
            full.sample_level(Real::ZERO, Real::ZERO, level),
            expected_origin,
            "sample_level {level}"
        );
        assert_eq!(
            full.sample_mip(Real::ZERO, Real::ZERO, MipSelection::exact(level)),
            expected_origin,
            "sample_mip {level}"
        );
    }

    // Verify coordinate scaling from base-level (1024×1024) into level 9 (2×2):
    // base (512.0, 0.0) -> level 9 (1.0, 0.0) -> sub-texel 2 of entry 2 (red 0x22).
    assert_eq!(
        full.sample_level(real(512.0), real(0.0), 9),
        [0xFF, 0x22, 0x00, 0x00]
    );
    // base (0.0, 512.0) -> level 9 (0.0, 1.0) -> sub-texel 1 of entry 2 (green 0x22).
    assert_eq!(
        full.sample_level(real(0.0), real(512.0), 9),
        [0xFF, 0x00, 0x22, 0x00]
    );
    // base (512.0, 512.0) -> level 9 (1.0, 1.0) -> sub-texel 3 of entry 2 (magenta 0x22).
    assert_eq!(
        full.sample_level(real(512.0), real(512.0), 9),
        [0xFF, 0x22, 0x00, 0x22]
    );
    // Out-of-range level clamps to the smallest (1×1) level.
    assert_eq!(
        full.sample_level(real(777.0), real(333.0), 99),
        [0xFF, 0x11, 0x00, 0x11]
    );
}

#[test]
fn non_vq_mipmap_direct_and_palette_all_sizes() {
    let mut bench = Bench::new();
    bench.registers.palette_control = 3; // ARGB8888 palette entries.
    for i in 1..=11_u32 {
        let c = i * 0x11;
        bench.palette[(3 * 256 + i) as usize] = 0xFF00_0000 | (c << 16) | (c << 8) | c;
        bench.palette[(5 * 16 + i) as usize] = 0xFF00_0000 | (c << 16) | c;
    }

    // Separate bases for 16-bit RGB565, 8-bit palette, and 4-bit palette chains.
    let base16: u32 = 0x0000_0000;
    let base8: u32 = 0x0020_0000;
    let base4: u32 = 0x0040_0000;

    // Put sentinel padding in the low nibble of byte 1 of the 4-bit chain to confirm
    // 1×1 reads only the high nibble (texel slot 3).
    bench.memory[(base4 + 1) as usize] = 0x1F;

    for log2_side in 0..=MAX_MIP_LOG2 {
        let marker = log2_side + 1;
        // 16-bit RGB565: store blue = marker (1..=11).
        let off16 = base16 + level_byte_offset(log2_side, PixelFormat::Rgb565);
        bench.write_u16(off16, u16::try_from(marker).unwrap());

        // 8-bit palette: store index = marker.
        let off8 = base8 + level_byte_offset(log2_side, PixelFormat::Palette8);
        bench.memory[off8 as usize] = u8::try_from(marker).unwrap();

        // 4-bit palette: for log2_side == 0, high nibble of byte 1 is already 1;
        // for log2_side >= 1, level_start is even so texel (0,0) is the low nibble.
        if log2_side > 0 {
            let off4 = base4 + level_byte_offset(log2_side, PixelFormat::Palette4);
            bench.memory[off4 as usize] = u8::try_from(marker).unwrap();
        }
    }

    let scene = bench.snapshot();
    let tex16 = Texture::new(
        &scene,
        TspWord(7 << 3),
        TextureControl(MIP_MAPPED | RGB565 | (base16 / 8)),
    );
    let tex8 = Texture::new(
        &scene,
        TspWord(7 << 3),
        TextureControl(MIP_MAPPED | PALETTE8 | (3 << 25) | (base8 / 8)),
    );
    let tex4 = Texture::new(
        &scene,
        TspWord(7 << 3),
        TextureControl(MIP_MAPPED | PALETTE4 | (5 << 21) | (base4 / 8)),
    );

    for level in 0..11_u32 {
        let log2_side = MAX_MIP_LOG2 - level;
        let marker = log2_side + 1;
        let expected_b16 = u8::try_from((marker << 3) | (marker >> 2)).unwrap();
        assert_eq!(
            tex16.sample_level(Real::ZERO, Real::ZERO, level),
            [0xFF, 0, 0, expected_b16],
            "rgb565 level {level}"
        );
        let c = u8::try_from(marker * 0x11).unwrap();
        assert_eq!(
            tex8.sample_level(Real::ZERO, Real::ZERO, level),
            [0xFF, c, c, c],
            "pal8 level {level}"
        );
        assert_eq!(
            tex4.sample_level(Real::ZERO, Real::ZERO, level),
            [0xFF, c, 0, c],
            "pal4 level {level}"
        );
    }

    // Non-square TSP with mip-maps uses u_size (32×32 -> 6 levels), ignoring v_size (128).
    let rect_mip = Texture::new(
        &scene,
        TspWord((2 << 3) | 4),
        TextureControl(MIP_MAPPED | RGB565 | (base16 / 8)),
    );
    assert_eq!(rect_mip.size(), [32, 32]);
    assert_eq!(rect_mip.levels(), 6);
    assert_eq!(rect_mip.level(5).unwrap().size(), [1, 1]);
    assert_eq!(level_start(5), 0x158);
}

#[test]
fn stride_texture_addressing_bounds_vram_wrap_and_ignored_flags() {
    let mut bench = Bench::new();
    // High bits of TEXT_CONTROL (bank bit, endian flags) must not affect stride_width.
    bench.registers.texture_control = 0x0003_1F00 | 0x14; // 20 * 32 = 640 texels/row.

    let base: u32 = 0x8000;
    let addr = base / 8;
    let put = |bench: &mut Bench, x: u32, y: u32, word: u16| {
        bench.write_u16(base + 2 * (y * 640 + x), word);
    };
    put(&mut bench, 0, 0, 0xFC00); // red (zero-filled: 0xF8)
    put(&mut bench, 639, 0, 0x83E0); // green (zero-filled: 0xF8)
    put(&mut bench, 0, 1, 0x801F); // blue (zero-filled: 0xF8)
    put(&mut bench, 639, 479, 0xFFFF); // white (zero-filled: 0xF8)
    put(&mut bench, 1, 0, 0x8010); // blue = 16 -> 0x80

    let scene = bench.snapshot();
    // 1024×512 enclosing power-of-two sizes, ARGB1555, raster + stride.
    let tsp_base = (7 << 3) | 6;
    let ctrl = TextureControl(RASTER | STRIDE | addr);
    let tex = Texture::new(&scene, TspWord(tsp_base), ctrl);
    assert!(tex.is_stride());
    assert!(!tex.is_vq());
    assert!(!tex.is_mipmapped());
    assert_eq!(tex.stride(), Some(640));
    assert_eq!(tex.levels(), 1);
    assert_eq!(tex.size(), [1024, 512]);
    assert_eq!(tex.texel(0, 0), [0xFF, 0xF8, 0, 0]);
    assert_eq!(tex.texel(639, 0), [0xFF, 0, 0xF8, 0]);
    assert_eq!(tex.texel(0, 1), [0xFF, 0, 0, 0xF8]);
    assert_eq!(tex.texel(639, 479), [0xFF, 0xF8, 0xF8, 0xF8]);

    // Clamping and flipping operate on TSP u_size / v_size.
    let clamped = Texture::new(&scene, TspWord(tsp_base | CLAMP_U | CLAMP_V), ctrl);
    assert_eq!(clamped.sample(real(-5.0), real(-3.0)), [0xFF, 0xF8, 0, 0]);
    let flipped = Texture::new(&scene, TspWord(tsp_base | FLIP_U), ctrl);
    assert_eq!(flipped.sample(real(-1.0), real(0.0)), [0xFF, 0xF8, 0, 0]);
    // Bilinear midpoint between (0, 0) red 0xF8 and (1, 0) blue 0x80.
    let filtered = Texture::new(&scene, TspWord(tsp_base | BILINEAR), ctrl);
    assert_eq!(filtered.sample(real(0.5), real(0.0)), [0xFF, 0x7C, 0, 0x40]);

    // Raster/stride ignores both VQ and MIP_MAPPED bits; trilinear falls back to point.
    let ignored_ctrl = TextureControl(RASTER | STRIDE | VQ | MIP_MAPPED | addr);
    for filter in [TRILINEAR_A, TRILINEAR_B] {
        let t = Texture::new(&scene, TspWord(tsp_base | filter), ignored_ctrl);
        assert!(t.is_stride());
        assert!(!t.is_vq());
        assert!(!t.is_mipmapped());
        assert_eq!(t.levels(), 1);
        assert_eq!(t.sample(real(0.5), real(0.0)), [0xFF, 0xF8, 0, 0]);
    }

    // Twiddled texture ignores STRIDE bit.
    let twiddled = Texture::new(&scene, TspWord(tsp_base), TextureControl(STRIDE | addr));
    assert!(!twiddled.is_stride());
    assert_eq!(twiddled.stride(), None);

    // Stride = 0 aliases every row to row 0 without panicking.
    let mut zero_bench = Bench::new();
    zero_bench.registers.texture_control = 0;
    zero_bench.write_u16(0, 0x801F);
    let zero_scene = zero_bench.snapshot();
    let zero_stride = Texture::new(&zero_scene, TspWord(0), TextureControl(RASTER | STRIDE));
    assert_eq!(zero_stride.stride(), Some(0));
    assert_eq!(zero_stride.texel(0, 5), [0xFF, 0, 0, 0xF8]);

    // VRAM wrap at the end of 8 MiB for a stride texture.
    let mut wrap_bench = Bench::new();
    wrap_bench.registers.texture_control = 1; // 32 texels/row -> 64 bytes/row.
    let end_base = SIZE - 8;
    wrap_bench.write_u16(SIZE - 8, 0xFC00); // (0, 0)
    wrap_bench.write_u16(0, 0x83E0); // (4, 0) wraps to byte 0
    wrap_bench.write_u16(56, 0x801F); // (0, 1) at (SIZE - 8 + 64) & (SIZE - 1) = 56
    let wrap_scene = wrap_bench.snapshot();
    let wrapped = Texture::new(
        &wrap_scene,
        TspWord(0),
        TextureControl(RASTER | STRIDE | (end_base / 8)),
    );
    assert_eq!(wrapped.texel(0, 0), [0xFF, 0xF8, 0, 0]);
    assert_eq!(wrapped.texel(4, 0), [0xFF, 0, 0xF8, 0]);
    assert_eq!(wrapped.texel(0, 1), [0xFF, 0, 0, 0xF8]);
}

fn write32(memory: &mut [u8], address: u32, words: &[u32]) {
    for (addr, word) in (address..).step_by(4).zip(words) {
        let place = view32_to_view64(addr) as usize;
        memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }
}

fn textured_tri(tsp: u32, tex_ctrl: u32, verts: [(f32, f32, f32, f32); 3]) -> Vec<u32> {
    let mut words = vec![(7 << 29) | TEXTURED, tsp, tex_ctrl];
    for (x, y, u, v) in verts {
        words.extend([
            x.to_bits(),
            y.to_bits(),
            1.0_f32.to_bits(),
            u.to_bits(),
            v.to_bits(),
            0xFFFF_FFFF,
        ]);
    }
    words
}

fn build_render_scene(regions: u32, frame: u32) -> Bench {
    const TEX_VQ: u32 = 0x50_0000;
    const TEX_MIP_VQ: u32 = 0x51_0000;
    const TEX_STRIDE: u32 = 0x52_0000;

    let mut bench = Bench::new();

    // Tile 0 texture: 64×64 VQ ARGB1555; block (1, 0) uses entry 4.
    bench.write_vq_entry16(TEX_VQ, 4, [0xFC00, 0x83E0, 0x801F, 0xFFFF]);
    bench.memory[(TEX_VQ + VQ_CODEBOOK_BYTES + 2) as usize] = 4;

    // Tile 1 texture: 64×64 mip-mapped VQ ARGB4444; base-level block (0, 0) uses entry 7.
    bench.write_vq_entry16(TEX_MIP_VQ, 7, [0xF123, 0x8456, 0x4789, 0x0ABC]);
    let mip64_index =
        TEX_MIP_VQ + VQ_CODEBOOK_BYTES + vq_level_byte_offset(6, PixelFormat::Argb4444);
    bench.memory[mip64_index as usize] = 7;

    // Tile 2 texture: RGB565 stride texture with TEXT_CONTROL = 3 (96 texels/row).
    bench.write_u16(TEX_STRIDE + 2 * 96, 0x07E0); // (0, 1) -> green 0xFC
    bench.write_u16(TEX_STRIDE + 2 * (3 * 96 + 5), 0xF800); // (5, 3) -> red 0xF8

    // Background plane: opaque black (skip = 1).
    let bg = |x: f32, y: f32| [x.to_bits(), y.to_bits(), 0.5_f32.to_bits(), 0xFF00_0000];
    let mut bg_words = vec![0, REPLACE | NO_FOG, 0];
    for (x, y) in [(0.0, 0.0), (96.0, 0.0), (0.0, 64.0)] {
        bg_words.extend(bg(x, y));
    }
    write32(&mut bench.memory, 0, &bg_words);

    // Three textured triangles covering tiles 0, 1 and 2.
    write32(
        &mut bench.memory,
        0x100,
        &textured_tri(
            REPLACE | NO_FOG | (3 << 3) | 3,
            VQ | (TEX_VQ / 8),
            [
                (0.0, 0.0, 0.0, 0.0),
                (64.0, 0.0, 1.0, 0.0),
                (0.0, 64.0, 0.0, 1.0),
            ],
        ),
    );
    write32(
        &mut bench.memory,
        0x200,
        &textured_tri(
            REPLACE | NO_FOG | (3 << 3) | 3,
            MIP_MAPPED | VQ | ARGB4444 | (TEX_MIP_VQ / 8),
            [
                (32.0, 0.0, 0.0, 0.0),
                (96.0, 0.0, 1.0, 0.0),
                (32.0, 64.0, 0.0, 1.0),
            ],
        ),
    );
    write32(
        &mut bench.memory,
        0x300,
        &textured_tri(
            REPLACE | NO_FOG | (4 << 3) | 3,
            RASTER | STRIDE | RGB565 | (TEX_STRIDE / 8),
            [
                (64.0, 0.0, 0.0, 0.0),
                (192.0, 0.0, 1.0, 0.0),
                (64.0, 64.0, 0.0, 1.0),
            ],
        ),
    );

    let tri_entry = |param_byte_addr: u32| (4 << 29) | (3 << 21) | (param_byte_addr / 4);
    write32(&mut bench.memory, 0x1000, &[tri_entry(0x100), 0xF000_0000]);
    write32(&mut bench.memory, 0x1010, &[tri_entry(0x200), 0xF000_0000]);
    write32(&mut bench.memory, 0x1020, &[tri_entry(0x300), 0xF000_0000]);

    let empty = 1 << 31;
    write32(
        &mut bench.memory,
        regions,
        &[0, 0x1000, empty, empty, empty],
    );
    write32(
        &mut bench.memory,
        regions + 20,
        &[1 << 2, 0x1010, empty, empty, empty],
    );
    write32(
        &mut bench.memory,
        regions + 40,
        &[empty | (2 << 2), 0x1020, empty, empty, empty],
    );

    bench.registers = Registers {
        region_base: regions,
        background_tag: 1 << 24,
        texture_control: 3, // stride = 96 texels
        write_control: 6,   // ARGB8888
        write_stride: 48,   // 48 * 8 = 384 bytes = 96 pixels/line
        write_start: [frame, 0],
        clip_x: 95 << 16,
        clip_y: 31 << 16,
        ..Registers::default()
    };
    bench
}

#[test]
fn render_pipeline_vq_mipmap_and_stride_polygons() {
    const REGIONS: u32 = 0x10_0000;
    const FRAME: u32 = 0x20_0000;

    let bench = build_render_scene(REGIONS, FRAME);
    let snapshot = bench.snapshot();
    let mut output = bench.memory.clone();
    render(&snapshot, &mut output);

    let pixel = |x: u32, y: u32| {
        let place = view32_to_view64(FRAME + 384 * y + 4 * x) as usize;
        u32::from_le_bytes([
            output[place],
            output[place + 1],
            output[place + 2],
            output[place + 3],
        ])
    };

    // Tile 0: VQ ARGB1555 block (1, 0) -> pixels (2..=3, 0..=1).
    assert_eq!(pixel(2, 0), 0xFFFF_0000);
    assert_eq!(pixel(2, 1), 0xFF00_FF00);
    assert_eq!(pixel(3, 0), 0xFF00_00FF);
    assert_eq!(pixel(3, 1), 0xFFFF_FFFF);

    // Tile 1: mip-mapped VQ ARGB4444 base-level block (0, 0) -> pixels (32..=33, 0..=1).
    assert_eq!(pixel(32, 0), 0xFF11_2233);
    assert_eq!(pixel(32, 1), 0x8844_5566);
    assert_eq!(pixel(33, 0), 0x4477_8899);
    assert_eq!(pixel(33, 1), 0x00AA_BBCC);

    // Tile 2: stride RGB565 with stride = 96 -> pixels (64, 1) and (69, 3).
    assert_eq!(pixel(64, 1), 0xFF00_FC00);
    assert_eq!(pixel(69, 3), 0xFFF8_0000);
}
