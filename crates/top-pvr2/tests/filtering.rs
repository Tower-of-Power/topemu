// SPDX-License-Identifier: MPL-2.0
//! Texture filtering (`FilterMode::Point`, `Bilinear`, `TrilinearA`,
//! `TrilinearB`), mip-map level selection (`UvJacobian`, `MipSelection`,
//! `ISP/TSP.dcalc_ctrl`, `TSP.mipmap_d_adjust`), and two-pass trilinear
//! recombination (`PVR-17`) after §§3.4.7, 3.6, 3.7.9, and 8.4.2 of the
//! system architecture document.

use top_pvr2::frame::render;
use top_pvr2::number::Real;
use top_pvr2::params::{Attributes, Material, Primitive, Vertex};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::shade::Shader;
use top_pvr2::texture::{MipSelection, Texture, UvJacobian};
use top_pvr2_format::param::{IspTspWord, TextureControl, TspWord};
use top_pvr2_format::texture::{
    PixelFormat, SIZE, VQ_CODEBOOK_BYTES, level_byte_offset, twiddled_index, view32_to_view64,
    vq_codebook_offset, vq_level_byte_offset,
};

const TEXTURED: u32 = 1 << 25;
const OFFSET: u32 = 1 << 24;
const DCALC_EXACT: u32 = 1 << 20;

const SRC_ONE: u32 = 1 << 29;
const SRC_ALPHA: u32 = 4 << 29;
const DST_ONE: u32 = 1 << 26;
const DST_INV_SRC_ALPHA: u32 = 5 << 26;
const SRC_SECOND: u32 = 1 << 25;
const DST_SECOND: u32 = 1 << 24;
const NO_FOG: u32 = 2 << 22;
const USE_ALPHA: u32 = 1 << 20;
const IGNORE_TEX_ALPHA: u32 = 1 << 19;
const FLIP_U: u32 = 1 << 18;
const FLIP_V: u32 = 1 << 17;
const CLAMP_U: u32 = 1 << 16;
const CLAMP_V: u32 = 1 << 15;
const BILINEAR: u32 = 1 << 13;
const TRILINEAR_A: u32 = 2 << 13;
const TRILINEAR_B: u32 = 3 << 13;
const SUPER_SAMPLE: u32 = 1 << 12;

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

const fn d_adjust(value: u32) -> u32 {
    (value & 0xF) << 8
}

const fn yuv_word(y: u8, chroma: u8) -> u16 {
    u16::from_le_bytes([chroma, y])
}

const fn bump_word(elevation: u8, rotation: u8) -> u16 {
    u16::from_le_bytes([rotation, elevation])
}

fn real(value: f32) -> Real {
    Real::from_bits(value.to_bits())
}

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

    fn fill_mip_level_u16(&mut self, base: u32, log2_side: u32, word: u16) {
        let side = 1_u32 << log2_side;
        let offset = base + level_byte_offset(log2_side, PixelFormat::Argb4444);
        for index in 0..(side * side) {
            self.write_u16(offset + 2 * index, word);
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

fn write32(memory: &mut [u8], address: u32, words: &[u32]) {
    for (addr, word) in (address..).step_by(4).zip(words) {
        let place = view32_to_view64(addr) as usize;
        memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }
}

fn mip_triangle(
    isp: u32,
    tsp: u32,
    tex_ctrl: u32,
    verts: [(f32, f32, f32, f32, f32); 3],
) -> Primitive {
    let mut vertices = [Vertex::default(); 4];
    for (vertex, (x, y, z, u, v)) in vertices.iter_mut().zip(verts) {
        let set = Attributes {
            uv: [real(u), real(v)],
            base: 0xFFFF_FFFF,
            offset: 0,
        };
        *vertex = Vertex {
            position: [x, y, z].map(real),
            areas: [set; 2],
        };
    }
    Primitive {
        material: Material {
            isp: IspTspWord(isp),
            tsp: [TspWord(tsp); 2],
            texture: [TextureControl(tex_ctrl); 2],
        },
        vertices,
        ..Primitive::default()
    }
}

fn textured_tri_words(
    isp: u32,
    tsp: u32,
    tex_ctrl: u32,
    z: f32,
    base: u32,
    verts: [(f32, f32, f32, f32); 3],
) -> Vec<u32> {
    let mut words = vec![isp, tsp, tex_ctrl];
    for (x, y, u, v) in verts {
        words.extend([
            x.to_bits(),
            y.to_bits(),
            z.to_bits(),
            u.to_bits(),
            v.to_bits(),
            base,
        ]);
    }
    words
}

fn untextured_tri_words(tsp: u32, z: f32, colour: u32, verts: [(f32, f32); 3]) -> Vec<u32> {
    let mut words = vec![7 << 29, tsp, 0];
    for (x, y) in verts {
        words.extend([x.to_bits(), y.to_bits(), z.to_bits(), colour]);
    }
    words
}

fn colour_coded_mip_bench(base: u32) -> Bench {
    let mut bench = Bench::new();
    // 64×64 mip-mapped ARGB4444 (7 levels: 64..1); distinct RGB colour per level.
    let level_words = [
        0xFF00_u16, // level 0 (64×64): red
        0xF0F0,     // level 1 (32×32): green
        0xF00F,     // level 2 (16×16): blue
        0xFFF0,     // level 3 (8×8):   yellow
        0xFF0F,     // level 4 (4×4):   magenta
        0xF0FF,     // level 5 (2×2):   cyan
        0xFFFF,     // level 6 (1×1):   white
    ];
    for (level, word) in level_words.into_iter().enumerate() {
        let log2_side = 6 - u32::try_from(level).unwrap();
        bench.fill_mip_level_u16(base, log2_side, word);
    }
    bench
}

#[test]
fn point_and_bilinear_2d_weights_rounding_and_half_offset() {
    let mut bench = Bench::new();
    let base: u32 = 0x1000;
    // 8×8 twiddled ARGB4444: (0,0)=black, (0,1)=green, (1,0)=red, (1,1)=white.
    let corners = [0x0000_u16, 0x40F0, 0x8F00, 0xFFFF];
    for (slot, word) in corners.into_iter().enumerate() {
        bench.write_u16(base + 2 * u32::try_from(slot).unwrap(), word);
    }
    for (x, y, word) in [(7, 0, 0xF00F_u16), (0, 7, 0xF0F0), (7, 7, 0xFF00)] {
        let idx = twiddled_index(x, y, 3, 3);
        bench.write_u16(base + 2 * idx, word);
    }

    let scene = bench.snapshot();
    let ctrl = TextureControl(ARGB4444 | (base / 8));
    let point = Texture::new(&scene, TspWord(0), ctrl);
    let bi = Texture::new(&scene, TspWord(BILINEAR), ctrl);

    assert_eq!(point.sample(real(0.75), real(0.25)), [0, 0, 0, 0]);
    assert_eq!(point.sample(real(1.0), real(0.0)), [0x88, 0xFF, 0, 0]);
    // Weights at (0.25, 0.5): TL=24576, TR=8192, BL=24576, BR=8192 (sum=65536).
    assert_eq!(bi.sample(real(0.25), real(0.5)), [74, 63, 127, 31]);
    // Wrap across bottom-right seam (7.5, 7.5).
    assert_eq!(bi.sample(real(7.5), real(7.5)), [191, 63, 63, 63]);

    let bi_clamp = Texture::new(&scene, TspWord(BILINEAR | CLAMP_U | CLAMP_V), ctrl);
    assert_eq!(bi_clamp.sample(real(7.5), real(7.5)), [0xFF, 0xFF, 0, 0]);

    let bi_flip = Texture::new(&scene, TspWord(BILINEAR | FLIP_U | FLIP_V), ctrl);
    assert_eq!(bi_flip.sample(real(7.5), real(7.5)), [0xFF, 0xFF, 0, 0]);
    assert_eq!(bi_flip.sample(real(-0.5), real(0.0)), [0, 0, 0, 0]);

    // HALF_OFFSET[2] shifts by -127/256 texel before truncation.
    bench.registers.half_offset = 1 << 2;
    let half_scene = bench.snapshot();
    let half_bi = Texture::new(&half_scene, TspWord(BILINEAR), ctrl);
    assert_eq!(half_bi.sample(real(0.5), real(0.5)), [0, 0, 0, 0]);
    assert_eq!(half_bi.sample(real(1.0), real(0.5)), [68, 128, 0, 0]);
    let half_clamp = Texture::new(&half_scene, TspWord(BILINEAR | CLAMP_U | CLAMP_V), ctrl);
    assert_eq!(half_clamp.sample(real(0.0), real(0.0)), [0, 0, 0, 0]);
    // SuperSample flag is accepted cleanly as isotropic lookup (U-5247).
    let ss = Texture::new(&half_scene, TspWord(BILINEAR | SUPER_SAMPLE), ctrl);
    assert_eq!(ss.sample(real(1.0), real(0.5)), [68, 128, 0, 0]);
}

#[test]
fn point_vs_bilinear_palette_and_vq() {
    let mut bench = Bench::new();
    bench.registers.palette_control = 3; // ARGB8888 palette

    bench.palette[16 + 1] = 0xFF80_0000;
    bench.palette[16 + 2] = 0xFF00_0080;
    let pal4_base: u32 = 0x2000;
    bench.memory[pal4_base as usize] = 0x11;
    bench.memory[(pal4_base + 1) as usize] = 0x22;

    bench.palette[256 + 3] = 0xFF00_8000;
    bench.palette[256 + 4] = 0xFFFF_FFFF;
    let pal8_base: u32 = 0x3000;
    bench.memory[pal8_base as usize..][..4].copy_from_slice(&[3, 3, 4, 4]);

    let vq_base: u32 = 0x4000;
    bench.write_vq_entry16(vq_base, 2, [0xFF00, 0xFF00, 0xF0F0, 0xF0F0]);
    bench.memory[(vq_base + VQ_CODEBOOK_BYTES) as usize] = 2;

    let scene = bench.snapshot();
    let pal4_ctrl = TextureControl(PALETTE4 | (1 << 21) | (pal4_base / 8));
    let pal4_pt = Texture::new(&scene, TspWord(0), pal4_ctrl);
    let pal4_bi = Texture::new(&scene, TspWord(BILINEAR), pal4_ctrl);
    assert_eq!(pal4_pt.sample(real(0.5), real(0.0)), [0xFF, 0x80, 0, 0]);
    assert_eq!(pal4_bi.sample(real(0.5), real(0.0)), [0xFF, 0x40, 0, 0x40]);

    let pal8_bi = Texture::new(
        &scene,
        TspWord(BILINEAR),
        TextureControl(PALETTE8 | (1 << 25) | (pal8_base / 8)),
    );
    assert_eq!(
        pal8_bi.sample(real(0.5), real(0.0)),
        [0xFF, 0x7F, 0xBF, 0x7F]
    );

    let vq_bi = Texture::new(
        &scene,
        TspWord(BILINEAR),
        TextureControl(VQ | ARGB4444 | (vq_base / 8)),
    );
    assert_eq!(vq_bi.sample(real(0.5), real(0.0)), [0xFF, 0x7F, 0x7F, 0]);
}

#[test]
fn point_vs_bilinear_stride_yuv_and_bump() {
    let mut bench = Bench::new();
    bench.registers.texture_control = 2; // stride = 64 texels

    let stride_base: u32 = 0x6000;
    bench.write_u16(stride_base, 0xF800);
    bench.write_u16(stride_base + 2, 0x07E0);

    let yuv_base: u32 = 0x7000;
    bench.write_u16(yuv_base, yuv_word(200, 128));
    bench.write_u16(yuv_base + 4, yuv_word(100, 128));

    let bump_base: u32 = 0x8000;
    bench.write_u16(bump_base, bump_word(255, 0));
    bench.write_u16(bump_base + 4, bump_word(0, 128));

    let scene = bench.snapshot();

    let stride_bi = Texture::new(
        &scene,
        TspWord(BILINEAR),
        TextureControl(RASTER | STRIDE | RGB565 | (stride_base / 8)),
    );
    assert_eq!(
        stride_bi.sample(real(0.5), real(0.0)),
        [0xFF, 0x7C, 0x7E, 0]
    );

    let yuv_bi = Texture::new(
        &scene,
        TspWord(BILINEAR),
        TextureControl(YUV422 | (yuv_base / 8)),
    );
    assert_eq!(yuv_bi.sample(real(0.5), real(0.0)), [0xFF, 150, 150, 150]);

    let bump_bi = Texture::new(
        &scene,
        TspWord(BILINEAR | IGNORE_TEX_ALPHA),
        TextureControl(BUMP_MAP | (bump_base / 8)),
    );
    assert_eq!(
        bump_bi.sample_bump(real(0.5), real(0.0), [0, 200, 0, 0]),
        [100, 0xFF, 0xFF, 0xFF]
    );
}

#[test]
fn mip_selection_scales_d_adjust_and_clamping() {
    for d_sq in [0.0_f32, 0.0625, 0.5, 1.0, -4.0, f32::NAN] {
        assert_eq!(
            MipSelection::from_d_squared(real(d_sq), 4, 7),
            MipSelection::BASE,
            "d_sq={d_sq}"
        );
    }
    assert_eq!(
        MipSelection::from_d_squared(real(64.0), 4, 1),
        MipSelection::BASE
    );
    assert_eq!(
        MipSelection::from_d_squared(real(64.0), 0, 7),
        MipSelection::BASE
    );

    for level in 0..=6_u32 {
        let d = f32::from(1_u16 << level);
        assert_eq!(
            MipSelection::from_d_squared(real(d * d), 4, 7),
            MipSelection::exact(level),
            "level={level}"
        );
    }
    for d_sq in [4096.0_f32, 1_000_000.0, f32::INFINITY] {
        assert_eq!(
            MipSelection::from_d_squared(real(d_sq), 4, 7),
            MipSelection::exact(6),
            "clamp d_sq={d_sq}"
        );
    }

    for (adjust, level, fraction) in [
        (0, 0, 0),
        (1, 0, 0),
        (2, 0, 0),
        (3, 0, 0),
        (4, 0, 0),
        (5, 0, 64),
        (6, 0, 128),
        (7, 0, 192),
        (8, 1, 0),
        (10, 1, 64),
        (12, 1, 128),
        (14, 1, 192),
        (15, 1, 224),
    ] {
        assert_eq!(
            MipSelection::from_d_squared(real(1.0), adjust, 7),
            MipSelection { level, fraction },
            "adjust={adjust}"
        );
    }

    assert_eq!(
        MipSelection::from_d_squared(real(16.0), 2, 7),
        MipSelection::exact(1)
    );
    assert_eq!(
        MipSelection::from_d_squared(real(16.0), 1, 7),
        MipSelection::exact(0)
    );
    assert_eq!(
        MipSelection::from_d_squared(real(2.0), 4, 7),
        MipSelection {
            level: 0,
            fraction: 106,
        }
    );
}

#[test]
fn mip_selection_jacobian_and_dcalc_ctrl() {
    let iso = UvJacobian {
        du: [real(2.0), real(0.0)],
        dv: [real(0.0), real(2.0)],
    };
    assert_eq!(
        MipSelection::from_jacobian(iso, false, 4, 7),
        MipSelection::exact(1)
    );
    assert_eq!(
        MipSelection::from_jacobian(iso, true, 4, 7),
        MipSelection::exact(1)
    );

    let rot = UvJacobian {
        du: [real(0.0), real(-4.0)],
        dv: [real(4.0), real(0.0)],
    };
    assert_eq!(
        MipSelection::from_jacobian(rot, false, 4, 7),
        MipSelection::exact(2)
    );
    assert_eq!(
        MipSelection::from_jacobian(rot, true, 4, 7),
        MipSelection::exact(2)
    );

    // Anisotropic Jacobian: dcalc_ctrl=0 -> sqrt(1*16)=4 (level 2), dcalc_ctrl=1 -> max=16 (level 4).
    let oblique = UvJacobian {
        du: [real(1.0), real(0.0)],
        dv: [real(0.0), real(16.0)],
    };
    assert_eq!(
        MipSelection::from_jacobian(oblique, false, 4, 7),
        MipSelection::exact(2)
    );
    assert_eq!(
        MipSelection::from_jacobian(oblique, true, 4, 7),
        MipSelection::exact(4)
    );
}

#[test]
fn shader_mip_selection_minification_and_magnification() {
    const BASE: u32 = 0x10_0000;
    let bench = colour_coded_mip_bench(BASE);
    let scene = bench.snapshot();

    let tsp_point = NO_FOG | d_adjust(4) | (3 << 3) | 3;
    let tsp_bi = tsp_point | BILINEAR;
    let ctrl = MIP_MAPPED | ARGB4444 | (BASE / 8);

    let cases = [
        (128.0_f32, 0_u32, [0xFF, 0xFF, 0, 0]),
        (64.0, 0, [0xFF, 0xFF, 0, 0]),
        (32.0, 1, [0xFF, 0, 0xFF, 0]),
        (16.0, 2, [0xFF, 0, 0, 0xFF]),
        (8.0, 3, [0xFF, 0xFF, 0xFF, 0]),
        (4.0, 4, [0xFF, 0xFF, 0, 0xFF]),
        (2.0, 5, [0xFF, 0, 0xFF, 0xFF]),
        (1.0, 6, [0xFF, 0xFF, 0xFF, 0xFF]),
    ];
    for (side, expected_level, expected_colour) in cases {
        let verts = [
            (0.0, 0.0, 1.0, 0.0, 0.0),
            (side, 0.0, 1.0, 1.0, 0.0),
            (0.0, side, 1.0, 0.0, 1.0),
        ];
        for tsp in [tsp_point, tsp_bi] {
            let prim = mip_triangle(TEXTURED, tsp, ctrl, verts);
            let shader = Shader::new(&scene, &prim, [0, 0]);
            assert_eq!(
                shader.mip_selection(0, 0, false),
                Some(MipSelection::exact(expected_level)),
                "side={side}, tsp={tsp:#x}"
            );
            assert_eq!(
                shader.pixel(0, 0, false).0,
                expected_colour,
                "side={side}, tsp={tsp:#x}"
            );
        }
    }
}

#[test]
fn shader_mip_selection_perspective_and_dcalc_ctrl() {
    const BASE: u32 = 0x10_0000;
    let bench = colour_coded_mip_bench(BASE);
    let scene = bench.snapshot();
    let tsp_bi = NO_FOG | BILINEAR | d_adjust(4) | (3 << 3) | 3;
    let ctrl = MIP_MAPPED | ARGB4444 | (BASE / 8);

    // Z decreases from 1.0 at x=0 to 0.5 at x=16:
    // x=0: du/dx=1, dv/dy=1 -> level 0 (red).
    // x=16: du/dx=4, dv/dy=2 -> dcalc_ctrl=0 gives sqrt(8) (level 1, frac 106, green);
    //                           dcalc_ctrl=1 gives 4.0 (level 2, frac 0, blue).
    let verts = [
        (0.0, 0.0, 1.0, 0.0, 0.0),
        (16.0, 0.0, 0.5, 0.5, 0.0),
        (0.0, 16.0, 1.0, 0.0, 0.25),
    ];
    let prim_area = mip_triangle(TEXTURED, tsp_bi, ctrl, verts);
    let shader_area = Shader::new(&scene, &prim_area, [0, 0]);
    assert_eq!(
        shader_area.mip_selection(0, 0, false),
        Some(MipSelection::exact(0))
    );
    assert_eq!(shader_area.pixel(0, 0, false).0, [0xFF, 0xFF, 0, 0]);
    assert_eq!(
        shader_area.mip_selection(16, 0, false),
        Some(MipSelection {
            level: 1,
            fraction: 106,
        })
    );
    assert_eq!(shader_area.pixel(16, 0, false).0, [0xFF, 0, 0xFF, 0]);

    let prim_exact = mip_triangle(TEXTURED | DCALC_EXACT, tsp_bi, ctrl, verts);
    let shader_exact = Shader::new(&scene, &prim_exact, [0, 0]);
    assert_eq!(
        shader_exact.mip_selection(16, 0, false),
        Some(MipSelection::exact(2))
    );
    assert_eq!(shader_exact.pixel(16, 0, false).0, [0xFF, 0, 0, 0xFF]);
}

#[test]
fn trilinear_pass_weights_and_ignore_alpha() {
    let mut bench = Bench::new();
    let direct_base: u32 = 0x10_0000;
    bench.fill_mip_level_u16(direct_base, 3, 0x8C40); // [0x88, 0xCC, 0x44, 0x00]
    bench.fill_mip_level_u16(direct_base, 2, 0x44C8); // [0x44, 0x44, 0xCC, 0x88]
    bench.fill_mip_level_u16(direct_base, 0, 0xFAAA); // [0xFF, 0xAA, 0xAA, 0xAA]

    let scene = bench.snapshot();
    let ctrl = TextureControl(MIP_MAPPED | ARGB4444 | (direct_base / 8));
    let tri_a = Texture::new(&scene, TspWord(TRILINEAR_A), ctrl);
    let tri_b = Texture::new(&scene, TspWord(TRILINEAR_B), ctrl);

    for (fraction, want_a, want_b) in [
        (0_u8, [0x88, 0xCC, 0x44, 0x00], [0, 0, 0, 0]),
        (64, [102, 153, 51, 0], [17, 17, 51, 34]),
        (128, [68, 102, 34, 0], [34, 34, 102, 68]),
        (192, [34, 51, 17, 0], [51, 51, 153, 102]),
    ] {
        let sel = MipSelection { level: 0, fraction };
        assert_eq!(
            tri_a.sample_mip(real(1.5), real(2.5), sel),
            want_a,
            "pass A fraction={fraction}"
        );
        assert_eq!(
            tri_b.sample_mip(real(1.5), real(2.5), sel),
            want_b,
            "pass B fraction={fraction}"
        );
    }

    let last = MipSelection::exact(3);
    assert_eq!(
        tri_a.sample_mip(real(0.0), real(0.0), last),
        [0xFF, 0xAA, 0xAA, 0xAA]
    );
    assert_eq!(tri_b.sample_mip(real(0.0), real(0.0), last), [0; 4]);

    let ign_a = Texture::new(&scene, TspWord(TRILINEAR_A | IGNORE_TEX_ALPHA), ctrl);
    let ign_b = Texture::new(&scene, TspWord(TRILINEAR_B | IGNORE_TEX_ALPHA), ctrl);
    let half = MipSelection {
        level: 0,
        fraction: 128,
    };
    assert_eq!(ign_a.sample_mip(real(0.0), real(0.0), half)[0], 127);
    assert_eq!(ign_b.sample_mip(real(0.0), real(0.0), half)[0], 127);
    assert_eq!(
        ign_a.sample_mip(real(0.0), real(0.0), MipSelection::BASE)[0],
        0xFF
    );
    assert_eq!(
        ign_b.sample_mip(real(0.0), real(0.0), MipSelection::BASE),
        [0; 4]
    );
}

#[test]
fn trilinear_yuv_bump_and_palette_mip_chains() {
    let mut bench = Bench::new();
    bench.registers.palette_control = 3; // ARGB8888 palette

    // YUV422 8×8 mip chain: level 2 (2×2 YUV) -> [255, 200, 200, 200], level 3 (1×1 RGB565) -> green.
    let yuv_base: u32 = 0x12_0000;
    let off2 = yuv_base + level_byte_offset(1, PixelFormat::Yuv422);
    for slot in 0..4_u32 {
        bench.write_u16(off2 + 2 * slot, yuv_word(200, 128));
    }
    bench.write_u16(yuv_base + level_byte_offset(0, PixelFormat::Yuv422), 0x07E0);

    // VQ mip-mapped bump map: level 2 (I=200) and level 3 (I=40).
    let bump_vq_base: u32 = 0x14_0000;
    bench.write_vq_entry16(bump_vq_base, 1, [0, 0, 0, bump_word(0, 128)]);
    bench.write_vq_entry16(bump_vq_base, 2, [bump_word(255, 0); 4]);
    bench.memory[(bump_vq_base + VQ_CODEBOOK_BYTES) as usize] = 1;
    bench.memory[(bump_vq_base + VQ_CODEBOOK_BYTES + 1) as usize] = 2;

    // Palette4 & Palette8 mip chains (8×8 level 0, 4×4 level 1).
    bench.palette[2 * 16 + 1] = 0xFF80_4020;
    bench.palette[2 * 16 + 2] = 0xFF20_80C0;
    bench.palette[256 + 1] = 0xFFC0_0040;
    bench.palette[256 + 2] = 0xFF40_C080;
    let p4_base: u32 = 0x16_0000;
    let p8_base: u32 = 0x18_0000;
    bench.memory[(p4_base + level_byte_offset(3, PixelFormat::Palette4)) as usize..][..32]
        .fill(0x11);
    bench.memory[(p4_base + level_byte_offset(2, PixelFormat::Palette4)) as usize..][..8]
        .fill(0x22);
    bench.memory[(p8_base + level_byte_offset(3, PixelFormat::Palette8)) as usize..][..64].fill(1);
    bench.memory[(p8_base + level_byte_offset(2, PixelFormat::Palette8)) as usize..][..16].fill(2);

    let scene = bench.snapshot();
    let sel_23 = MipSelection {
        level: 2,
        fraction: 128,
    };
    let sel_01 = MipSelection {
        level: 0,
        fraction: 128,
    };

    let yuv_ctrl = TextureControl(MIP_MAPPED | YUV422 | (yuv_base / 8));
    let yuv_a = Texture::new(&scene, TspWord(TRILINEAR_A), yuv_ctrl);
    let yuv_b = Texture::new(&scene, TspWord(TRILINEAR_B), yuv_ctrl);
    assert_eq!(
        yuv_a.sample_mip(real(0.0), real(0.0), sel_23),
        [127, 100, 100, 100]
    );
    assert_eq!(
        yuv_b.sample_mip(real(0.0), real(0.0), sel_23),
        [127, 0, 127, 0]
    );

    let bump_ctrl = TextureControl(MIP_MAPPED | VQ | BUMP_MAP | (bump_vq_base / 8));
    let bump_a = Texture::new(&scene, TspWord(TRILINEAR_A | IGNORE_TEX_ALPHA), bump_ctrl);
    let bump_b = Texture::new(&scene, TspWord(TRILINEAR_B | IGNORE_TEX_ALPHA), bump_ctrl);
    assert_eq!(
        bump_a.sample_mip_with_offset(real(0.0), real(0.0), sel_23, [40, 160, 0, 0]),
        [100, 127, 127, 127]
    );
    assert_eq!(
        bump_b.sample_mip_with_offset(real(0.0), real(0.0), sel_23, [40, 160, 0, 0]),
        [20, 127, 127, 127]
    );

    let p4_ctrl = TextureControl(MIP_MAPPED | PALETTE4 | (2 << 21) | (p4_base / 8));
    let p4_a = Texture::new(&scene, TspWord(TRILINEAR_A), p4_ctrl);
    let p4_b = Texture::new(&scene, TspWord(TRILINEAR_B), p4_ctrl);
    assert_eq!(
        p4_a.sample_mip(real(0.0), real(0.0), sel_01),
        [127, 64, 32, 16]
    );
    assert_eq!(
        p4_b.sample_mip(real(0.0), real(0.0), sel_01),
        [127, 16, 64, 96]
    );

    let p8_ctrl = TextureControl(MIP_MAPPED | PALETTE8 | (1 << 25) | (p8_base / 8));
    let p8_a = Texture::new(&scene, TspWord(TRILINEAR_A), p8_ctrl);
    let p8_b = Texture::new(&scene, TspWord(TRILINEAR_B), p8_ctrl);
    assert_eq!(
        p8_a.sample_mip(real(0.0), real(0.0), sel_01),
        [127, 96, 0, 32]
    );
    assert_eq!(
        p8_b.sample_mip(real(0.0), real(0.0), sel_01),
        [127, 32, 96, 64]
    );
}

fn populate_trilinear_scene_polygons(bench: &mut Bench, tex_vq: u32) {
    let tex_ctrl = MIP_MAPPED | VQ | ARGB4444 | (tex_vq / 8);
    let size64 = (3 << 3) | 3;
    let tile0_verts = [
        (0.0, 0.0, 0.0, 0.0),
        (64.0, 0.0, 1.0, 0.0),
        (0.0, 64.0, 0.0, 1.0),
    ];
    let tile1_verts = [
        (32.0, 0.0, 0.0, 0.0),
        (96.0, 0.0, 1.0, 0.0),
        (32.0, 64.0, 0.0, 1.0),
    ];

    write32(
        &mut bench.memory,
        0,
        &untextured_tri_words(
            SRC_ONE | NO_FOG,
            0.5,
            0xFF40_4040,
            [(0.0, 0.0), (64.0, 0.0), (0.0, 64.0)],
        ),
    );
    write32(
        &mut bench.memory,
        0x100,
        &textured_tri_words(
            (7 << 29) | TEXTURED,
            SRC_ONE | NO_FOG | TRILINEAR_A | d_adjust(6) | size64,
            tex_ctrl,
            1.0,
            0xFFFF_FFFF,
            tile0_verts,
        ),
    );
    write32(
        &mut bench.memory,
        0x200,
        &textured_tri_words(
            (7 << 29) | TEXTURED,
            SRC_ONE | DST_ONE | NO_FOG | TRILINEAR_B | d_adjust(6) | size64,
            tex_ctrl,
            1.0,
            0xFFFF_FFFF,
            tile0_verts,
        ),
    );
    write32(
        &mut bench.memory,
        0x300,
        &textured_tri_words(
            (7 << 29) | TEXTURED,
            SRC_ONE | DST_SECOND | NO_FOG | TRILINEAR_A | d_adjust(5) | size64,
            tex_ctrl,
            1.0,
            0xFFFF_FFFF,
            tile1_verts,
        ),
    );
    write32(
        &mut bench.memory,
        0x400,
        &textured_tri_words(
            (7 << 29) | TEXTURED,
            SRC_ONE | DST_ONE | DST_SECOND | NO_FOG | TRILINEAR_B | d_adjust(5) | size64,
            tex_ctrl,
            1.0,
            0xFFFF_FFFF,
            tile1_verts,
        ),
    );
    write32(
        &mut bench.memory,
        0x500,
        &untextured_tri_words(
            SRC_ALPHA | DST_INV_SRC_ALPHA | SRC_SECOND | NO_FOG,
            1.0,
            0,
            [(32.0, 0.0), (96.0, 0.0), (32.0, 64.0)],
        ),
    );
}

fn build_trilinear_render_scene(regions: u32, frame: u32) -> Bench {
    const TEX_VQ: u32 = 0x50_0000;
    let mut bench = Bench::new();

    // 64×64 mip-mapped VQ ARGB4444: level 0 = 0x8C40, level 1 = 0x44C8.
    bench.write_vq_entry16(TEX_VQ, 10, [0x8C40; 4]);
    bench.write_vq_entry16(TEX_VQ, 11, [0x44C8; 4]);
    let off_l0 = TEX_VQ + VQ_CODEBOOK_BYTES + vq_level_byte_offset(6, PixelFormat::Argb4444);
    let off_l1 = TEX_VQ + VQ_CODEBOOK_BYTES + vq_level_byte_offset(5, PixelFormat::Argb4444);
    bench.memory[off_l0 as usize..][..1024].fill(10);
    bench.memory[off_l1 as usize..][..256].fill(11);

    populate_trilinear_scene_polygons(&mut bench, TEX_VQ);

    let tri_entry = |skip: u32, addr: u32| (4 << 29) | (skip << 21) | (addr / 4);
    write32(
        &mut bench.memory,
        0x1000,
        &[tri_entry(3, 0x100), 0xF000_0000],
    );
    write32(
        &mut bench.memory,
        0x1010,
        &[tri_entry(3, 0x200), 0xF000_0000],
    );
    write32(
        &mut bench.memory,
        0x1020,
        &[
            tri_entry(3, 0x300),
            tri_entry(3, 0x400),
            tri_entry(1, 0x500),
            0xF000_0000,
        ],
    );

    let empty = 1 << 31;
    write32(
        &mut bench.memory,
        regions,
        &[0, 0x1000, empty, 0x1010, empty],
    );
    write32(
        &mut bench.memory,
        regions + 20,
        &[empty | (1 << 2), empty, empty, 0x1020, empty],
    );

    bench.registers = Registers {
        region_base: regions,
        background_tag: 1 << 24,
        write_control: 6, // ARGB8888
        write_stride: 32, // 256 bytes = 64 pixels/line
        write_start: [frame, 0],
        clip_x: 63 << 16,
        clip_y: 31 << 16,
        ..Registers::default()
    };
    bench
}

#[test]
fn render_pipeline_two_pass_trilinear_opaque_and_secondary_buffer() {
    const REGIONS: u32 = 0x10_0000;
    const FRAME: u32 = 0x20_0000;

    let bench = build_trilinear_render_scene(REGIONS, FRAME);
    let snapshot = bench.snapshot();
    let mut output = bench.memory.clone();
    render(&snapshot, &mut output);

    let pixel = |x: u32, y: u32| {
        let place = view32_to_view64(FRAME + 256 * y + 4 * x) as usize;
        u32::from_le_bytes([
            output[place],
            output[place + 1],
            output[place + 2],
            output[place + 3],
        ])
    };

    // Tile 0: opaque Pass A ([68, 102, 34, 0]) + translucent Pass B ([34, 34, 102, 68]).
    assert_eq!(pixel(4, 4), 0x6688_8844);
    // Tile 1: secondary-buffer trilinear ([119, 170, 102, 34]) blended over [255, 64, 64, 64].
    assert_eq!(pixel(36, 4), 0xBF71_5132);
}

#[test]
fn two_volume_areas_select_independent_mip_levels() {
    let mut bench = Bench::new();
    let base: u32 = 0x10_0000;
    bench.fill_mip_level_u16(base, 6, 0xFF00); // level 0: red
    bench.fill_mip_level_u16(base, 5, 0xF0F0); // level 1: green

    let scene = bench.snapshot();
    let size64 = (3 << 3) | 3;
    let tsp0 = NO_FOG | USE_ALPHA | d_adjust(4) | size64;
    let tsp1 = NO_FOG | USE_ALPHA | d_adjust(8) | size64;
    let ctrl = TextureControl(MIP_MAPPED | ARGB4444 | (base / 8));

    let verts = [
        (0.0, 0.0, 0.0, 0.0),
        (64.0, 0.0, 1.0, 0.0),
        (0.0, 64.0, 0.0, 1.0),
    ];
    let mut vertices = [Vertex::default(); 4];
    for (vertex, (x, y, u, v)) in vertices.iter_mut().zip(verts) {
        let set = Attributes {
            uv: [real(u), real(v)],
            base: 0xFFFF_FFFF,
            offset: 0,
        };
        *vertex = Vertex {
            position: [x, y, 1.0].map(real),
            areas: [set; 2],
        };
    }
    let prim = Primitive {
        material: Material {
            isp: IspTspWord(TEXTURED),
            tsp: [TspWord(tsp0), TspWord(tsp1)],
            texture: [ctrl; 2],
        },
        vertices,
        shadow: true,
        ..Primitive::default()
    };

    let shader = Shader::new(&scene, &prim, [0, 0]);
    assert_eq!(
        shader.mip_selection(2, 2, false),
        Some(MipSelection::exact(0))
    );
    assert_eq!(
        shader.mip_selection(2, 2, true),
        Some(MipSelection::exact(1))
    );
    assert_eq!(shader.pixel(2, 2, false).0, [0xFF, 0xFF, 0, 0]);
    assert_eq!(shader.pixel(2, 2, true).0, [0xFF, 0, 0xFF, 0]);
}

#[test]
fn bump_map_shader_uses_mip_level_selection() {
    let mut bench = Bench::new();
    let base: u32 = 0x10_0000;
    bench.fill_mip_level_u16(base, 6, bump_word(255, 0)); // level 0: I = K1 + K2 = 200
    bench.fill_mip_level_u16(base, 5, bump_word(0, 128)); // level 1: I = K1 = 40

    let scene = bench.snapshot();
    let size64 = (3 << 3) | 3;
    let ctrl = MIP_MAPPED | BUMP_MAP | (base / 8);

    let mut prim = mip_triangle(
        TEXTURED | OFFSET,
        NO_FOG | d_adjust(4) | size64,
        ctrl,
        [
            (0.0, 0.0, 1.0, 0.0, 0.0),
            (32.0, 0.0, 1.0, 1.0, 0.0),
            (0.0, 32.0, 1.0, 0.0, 1.0),
        ],
    );
    for vertex in &mut prim.vertices[..3] {
        vertex.areas[0].offset = 0x28A0_0000; // K1=40, K2=160, K3=0, Q=0
        vertex.areas[1].offset = 0x28A0_0000;
    }

    let shader = Shader::new(&scene, &prim, [0, 0]);
    assert_eq!(
        shader.mip_selection(2, 2, false),
        Some(MipSelection::exact(1))
    );
    assert_eq!(shader.pixel(2, 2, false).0, [40, 0xFF, 0xFF, 0xFF]);
}
