// SPDX-License-Identifier: MPL-2.0
//! Textures, shading, fog and blending. Expected values are worked out from
//! §3.4.8, §3.6 and §3.7.9 of the system architecture document.

use top_pvr2::isp::Tile;
use top_pvr2::number::Real;
use top_pvr2::params::{Attributes, Material, Primitive, Vertex};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::shade::{Shader, blend};
use top_pvr2::texture::{Colour, Texture};
use top_pvr2_format::param::{IspTspWord, TextureControl, TspWord};
use top_pvr2_format::region::RegionEntry;
use top_pvr2_format::texture::{PixelFormat, SIZE, view32_to_view64};

const TEXTURED: u32 = 1 << 25;
const OFFSET: u32 = 1 << 24;
const GOURAUD: u32 = 1 << 23;
const REPLACE: u32 = 1 << 29;
const NO_FOG: u32 = 2 << 22;
const USE_ALPHA: u32 = 1 << 20;
const BILINEAR: u32 = 1 << 13;
const RASTER: u32 = 1 << 26;
const RGB565: u32 = 1 << 27;
const ARGB4444: u32 = 2 << 27;
const YUV: u32 = 3 << 27;
const PALETTE4: u32 = 5 << 27;
const PALETTE8: u32 = 6 << 27;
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

    /// 16-bit texels from texel `first` of a texture at address 0.
    fn texels(&mut self, first: usize, words: &[u16]) {
        for (n, word) in words.iter().enumerate() {
            self.memory[2 * (first + n)..][..2].copy_from_slice(&word.to_le_bytes());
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

    fn texel(&self, tsp: u32, control: u32, x: u32, y: u32) -> Colour {
        let snapshot = self.snapshot();
        Texture::new(&snapshot, TspWord(tsp), TextureControl(control)).texel(x, y)
    }

    fn sample(&self, tsp: u32, control: u32, u: f32, v: f32) -> Colour {
        let snapshot = self.snapshot();
        let texture = Texture::new(&snapshot, TspWord(tsp), TextureControl(control));
        texture.sample(real(u), real(v))
    }

    fn pixel(&self, primitive: &Primitive, at: (u32, u32), inside: bool) -> Colour {
        let snapshot = self.snapshot();
        Shader::new(&snapshot, primitive, [0, 0])
            .pixel(at.0, at.1, inside)
            .0
    }
}

fn real(value: f32) -> Real {
    Real::from_bits(value.to_bits())
}

/// A right-angled triangle with legs of 16 pixels, `depths` 1/W and one set of
/// attributes per vertex.
fn triangle(isp: u32, tsp: u32, depths: [f32; 3], sets: [Attributes; 3]) -> Primitive {
    let corners = [(0.0, 0.0), (16.0, 0.0), (0.0, 16.0)];
    let mut vertices = [Vertex::default(); 4];
    for (((vertex, (x, y)), depth), set) in vertices.iter_mut().zip(corners).zip(depths).zip(sets) {
        *vertex = Vertex {
            position: [x, y, depth].map(real),
            areas: [set; 2],
        };
    }
    Primitive {
        material: Material {
            isp: IspTspWord(isp),
            tsp: [TspWord(tsp); 2],
            ..Material::default()
        },
        vertices,
        ..Primitive::default()
    }
}

fn plain(base: u32) -> Attributes {
    Attributes {
        base,
        ..Attributes::default()
    }
}

#[test]
fn direct_formats() {
    let mut bench = Bench::new();
    bench.texels(0, &[0xFFFF, 0x4210, 0x8C63]);
    // Twiddled: down first, high bits repeated.
    assert_eq!(bench.texel(0, 0, 0, 0), [0xFF; 4]);
    assert_eq!(bench.texel(0, 0, 0, 1), [0, 0x84, 0x84, 0x84]);
    assert_eq!(bench.texel(0, RGB565, 0, 1), [0xFF, 0x42, 0x41, 0x84]);
    assert_eq!(bench.texel(0, ARGB4444, 0, 1), [0x44, 0x22, 0x11, 0]);
    // Code 7 is read as code 0.
    let reserved = 7 << 27;
    assert_eq!(bench.texel(0, reserved, 1, 0), bench.texel(0, 0, 1, 0));
    // Raster order: to the right, filled up with zeros.
    assert_eq!(bench.texel(0, RASTER, 0, 0), [0xFF, 0xF8, 0xF8, 0xF8]);
    assert_eq!(bench.texel(0, RASTER, 1, 0), [0, 0x80, 0x80, 0x80]);
    assert_eq!(bench.texel(0, RASTER, 2, 0), [0xFF, 0x18, 0x18, 0x18]);
    // Eight texels in a line, or 32 times the stride.
    bench.texels(8, &[0x8000]);
    bench.texels(64, &[0x801F]);
    assert_eq!(bench.texel(0, RASTER, 0, 1), [0xFF, 0, 0, 0]);
    bench.registers.texture_control = 2;
    let stride = RASTER | 1 << 25;
    assert_eq!(bench.texel(0, stride, 0, 1), [0xFF, 0, 0, 0xF8]);
}

#[test]
fn yuv_pairs() {
    let mut bench = Bench::new();
    // Y 100 and 50, U 128, V 136, then U 160 and V 128.
    bench.texels(0, &[0x6480, 0x3288, 0x64A0, 0x3280]);
    let raster = YUV | RASTER;
    assert_eq!(bench.texel(0, raster, 0, 0), [0xFF, 111, 95, 100]);
    assert_eq!(bench.texel(0, raster, 1, 0), [0xFF, 61, 45, 50]);
    assert_eq!(bench.texel(0, raster, 2, 0), [0xFF, 100, 89, 155]);
}

#[test]
fn palettes() {
    let mut bench = Bench::new();
    bench.memory[..2].copy_from_slice(&[0x21, 0x43]);
    bench.palette[5 * 16 + 1] = 0x8000;
    bench.palette[5 * 16 + 4] = 0x1234_5678;
    bench.palette[2 * 256 + 0x43] = 0xF800;
    let four = PALETTE4 | 5 << 21;
    let eight = PALETTE8 | 2 << 25;
    assert_eq!(bench.texel(0, four, 0, 0), [0xFF, 0, 0, 0]);
    bench.registers.palette_control = 1;
    assert_eq!(bench.texel(0, eight, 0, 1), [0xFF, 0xFF, 0, 0]);
    bench.registers.palette_control = 3;
    assert_eq!(bench.texel(0, four, 1, 1), [0x12, 0x34, 0x56, 0x78]);
}

#[test]
fn code_books_and_levels() {
    let mut bench = Bench::new();
    // Entry 3: four texels in twiddled order.
    bench.texels(12, &[0x8001, 0x8002, 0x8004, 0x8008]);
    // Block (1, 0) of the picture is the third index.
    bench.memory[2048 + 2] = 3;
    let blue = |colour: Colour| colour[3];
    let block = [(2, 0), (2, 1), (3, 0), (3, 1)].map(|(x, y)| blue(bench.texel(0, VQ, x, y)));
    assert_eq!(block, [0x08, 0x10, 0x21, 0x42]);
    // The level of 8 by 8 starts after 6 indices.
    bench.memory[2048 + 6 + 1] = 3;
    let level = VQ | MIP_MAPPED;
    assert_eq!(blue(bench.texel(0, level, 0, 2)), 0x08);
    // And after 0x18 texels without a code book.
    bench.texels(0x18, &[0x801F]);
    assert_eq!(blue(bench.texel(0, MIP_MAPPED, 0, 0)), 0xFF);
}

#[test]
fn stored_levels_cover_the_full_chain_without_changing_the_draw_level() {
    let mut bench = Bench::new();
    // §3.6.2.4, first texel at each side from 1024 down to 1.
    let starts = [349_528, 87_384, 21_848, 5464, 1368, 344, 88, 24, 8, 4, 3];
    for (value, start) in (1_u16..).zip(starts) {
        bench.texels(start, &[value]);
    }
    let scene = bench.snapshot();
    let full = Texture::new(&scene, TspWord(7 << 3), TextureControl(MIP_MAPPED));
    assert_eq!(full.levels(), 11);
    for level in 0..full.levels() {
        let image = full.level(level).unwrap();
        assert_eq!(image.size(), [1024 >> level; 2]);
        assert_eq!(image.texels().next().unwrap().0, level + 1);
        assert_eq!(image.level(0).unwrap().size(), full.size());
    }
    assert!(full.level(11).is_none());
    assert!(full.level(u32::MAX).is_none());
    assert_eq!(full.texel(0, 0), [0, 0, 0, 8]);
    assert_eq!(full.sample(Real::ZERO, Real::ZERO), [0, 0, 0, 8]);
}

#[test]
fn smallest_yuv_level_is_a_single_rgb565_word_even_in_a_code_book() {
    let mut bench = Bench::new();
    bench.texels(3, &[0x07E0]);
    bench.texels(7, &[0xF800]);
    bench.memory[2048] = 1;
    let scene = bench.snapshot();
    for (flags, raw, colour) in [
        (0, 0x07E0, [255, 0, 255, 0]),
        (VQ, 0xF800, [255, 255, 0, 0]),
    ] {
        let full = Texture::new(&scene, TspWord(0), TextureControl(YUV | MIP_MAPPED | flags));
        assert_eq!(full.level(2).unwrap().format(), PixelFormat::Yuv422);
        let last = full.level(3).unwrap();
        assert_eq!(last.format(), PixelFormat::Rgb565);
        assert_eq!(last.texels().collect::<Vec<_>>(), [(raw, colour)]);
    }
}

#[test]
fn positions_and_filters() {
    let mut bench = Bench::new();
    // One line of alpha and blue: 0, 8, 16 and so on; other lines the same.
    for y in 0..8 {
        bench.texels(8 * y, &[0, 1, 2, 3, 4, 5, 6, 0x8007]);
    }
    let blue = |tsp: u32, u: f32| bench.sample(tsp, RASTER, u, 0.0)[3];
    let (clamp, flip) = (1 << 16, 1 << 18);
    for (u, repeated, clamped, flipped) in [
        (3.9, 24, 24, 24),
        (8.0, 0, 56, 56),
        (9.5, 8, 56, 48),
        (-1.0, 56, 0, 0),
        (-2.0, 48, 0, 8),
        (16.0, 0, 56, 0),
    ] {
        assert_eq!(blue(0, u), repeated, "{u}");
        assert_eq!(blue(clamp, u), clamped, "{u}");
        assert_eq!(blue(flip, u), flipped, "{u}");
        assert_eq!(blue(clamp | flip, u), clamped, "{u}");
    }
    // A quarter of the way from 8 to 16.
    assert_eq!(blue(BILINEAR, 1.25), 10);
    // Beyond the last texel comes the first one, or the last one again.
    assert_eq!(blue(BILINEAR, 7.5), 28);
    assert_eq!(blue(BILINEAR | clamp, 7.5), 56);
    // Four opaque texels stay opaque.
    bench.memory.fill(0xFF);
    assert_eq!(bench.sample(BILINEAR, 0, 2.3, 4.7), [0xFF; 4]);
    // Alpha can be ignored.
    bench.memory.fill(0);
    assert_eq!(bench.sample(1 << 19, 0, 0.0, 0.0), [0xFF, 0, 0, 0]);
}

#[test]
fn base_colours() {
    let bench = Bench::new();
    let sets = [0xFF00_0000, 0x8040_80FF, 0x0000_00FF].map(plain);
    let tsp = NO_FOG | USE_ALPHA;
    // Flat: the third vertex. Without the alpha bit it is opaque.
    let flat = triangle(0, tsp, [1.0; 3], sets);
    assert_eq!(bench.pixel(&flat, (3, 3), false), [0, 0, 0, 0xFF]);
    let opaque = triangle(0, NO_FOG, [1.0; 3], sets);
    assert_eq!(bench.pixel(&opaque, (3, 3), false), [0xFF, 0, 0, 0xFF]);
    // Halfway along the upper edge.
    let gouraud = triangle(GOURAUD, tsp, [1.0; 3], sets);
    assert_eq!(
        bench.pixel(&gouraud, (8, 0), false),
        [0xC0, 0x20, 0x40, 0x80]
    );
    // With 1/W of 1 and 3 the second vertex has three quarters of the weight.
    let deep = triangle(GOURAUD, tsp, [1.0, 3.0, 1.0], sets);
    assert_eq!(bench.pixel(&deep, (8, 0), false), [0xA0, 0x30, 0x60, 0xBF]);
    // Equal corners give an even colour at any depth.
    let even = triangle(GOURAUD, tsp, [0.1, 0.7, 0.3], [plain(0xFFFF_FFFF); 3]);
    for at in [(1, 1), (7, 5), (13, 2)] {
        assert_eq!(bench.pixel(&even, at, false), [0xFF; 4]);
    }
}

#[test]
fn intensity_volumes() {
    let mut bench = Bench::new();
    bench.registers.shadow_scale = 1 << 8 | 0x80;
    let mut shape = triangle(0, NO_FOG, [1.0; 3], [plain(0xFF80_40FF); 3]);
    assert_eq!(bench.pixel(&shape, (1, 1), true), [0xFF, 0x80, 0x40, 0xFF]);
    shape.shadow = true;
    assert_eq!(bench.pixel(&shape, (1, 1), true), [0xFF, 0x40, 0x20, 0x7F]);
    assert_eq!(bench.pixel(&shape, (1, 1), false), [0xFF, 0x80, 0x40, 0xFF]);
}

#[test]
fn shading_instructions() {
    let mut bench = Bench::new();
    // Alpha 0x88, red 0xFF, green 0x88, blue 0.
    let texels = vec![0x8F80; 64];
    bench.texels(0, &texels);
    let set = Attributes {
        base: 0x80FF_FF40,
        offset: 0x0010_0020,
        ..Attributes::default()
    };
    let shade = |mode: u32, isp: u32| {
        let tsp = NO_FOG | USE_ALPHA | mode << 6;
        let mut shape = triangle(isp, tsp, [1.0; 3], [set; 3]);
        shape.material.texture = [TextureControl(ARGB4444); 2];
        bench.pixel(&shape, (2, 2), false)
    };
    assert_eq!(shade(0, TEXTURED), [0x88, 0xFF, 0x88, 0]);
    assert_eq!(shade(0, TEXTURED | OFFSET), [0x88, 0xFF, 0x88, 0x20]);
    assert_eq!(shade(1, TEXTURED), [0x88, 0xFF, 0x88, 0]);
    // 0x89 parts of the texture, 0x77 parts of the base colour.
    assert_eq!(shade(2, TEXTURED), [0x80, 0xFF, 0xBF, 0x1D]);
    // 0x88 times 0x81 parts of 0x100.
    assert_eq!(shade(3, TEXTURED), [0x44, 0xFF, 0x88, 0]);
}

#[test]
fn fog_and_clamp() {
    let mut bench = Bench::new();
    // Density 1.0: the mantissa 0x80 is 1.0.
    bench.registers.fog_density = 0x8000;
    bench.fog_table[0] = 0x1020;
    bench.fog_table[0x18] = 0x80FF;
    bench.fog_table[0x7F] = 0xC040;
    let fog = |depth: f32| bench.snapshot().fog(real(depth));
    // Below 1.0 and at 1.0: the first entry.
    assert_eq!((fog(0.0), fog(1.0)), (0x10, 0x10));
    // 3.0 is 1.5 times 2: exponent 1, mantissa 8.
    assert_eq!(fog(3.0), 0x80);
    // The last entry, up to its second half.
    assert_eq!((fog(248.0), fog(1000.0)), (0xC0, 0x40));

    // Exponent 1 doubles the value, which gives 3.0 again.
    bench.registers.fog_density = 0x8001;
    assert_eq!(bench.snapshot().fog(real(1.5)), 0x80);

    bench.registers.fog_table_colour = 0x00FF_0080;
    bench.registers.fog_vertex_colour = 0x0000_FF00;
    let set = Attributes {
        base: 0xFF00_0080,
        offset: 0xFF00_0000,
        ..Attributes::default()
    };
    let shade = |bench: &Bench, isp: u32, tsp: u32| {
        let shape = triangle(isp, USE_ALPHA | tsp, [1.5; 3], [set; 3]);
        bench.pixel(&shape, (2, 2), false)
    };
    assert_eq!(shade(&bench, 0, 0), [0xFF, 0x80, 0, 0x80]);
    assert_eq!(shade(&bench, 0, 3 << 22), [0x80, 0xFF, 0, 0x80]);
    // By vertex only with an offset colour. Decal of an empty texture.
    assert_eq!(shade(&bench, 0, 1 << 22), [0xFF, 0, 0, 0x80]);
    let offset = shade(&bench, TEXTURED | OFFSET, 1 << 22);
    assert_eq!(offset, [0, 0, 0xFF, 0]);
    // The clamp covers alpha too.
    bench.registers.clamp_max = 0x7FFF_FF60;
    bench.registers.clamp_min = 0x0011_0000;
    assert_eq!(shade(&bench, 0, NO_FOG | 1 << 21), [0x7F, 0x11, 0, 0x60]);
}

#[test]
fn blend_factors() {
    let source = [0x80, 0xFF, 0x40, 0x00];
    let old = [0x40, 0x80, 0xFF, 0x10];
    let run = |src: u32, dst: u32| {
        let mut buffers = [old, [0; 4]];
        blend(TspWord(src << 29 | dst << 26), source, &mut buffers);
        assert_eq!(buffers[1], [0; 4]);
        buffers[0]
    };
    assert_eq!(run(0, 0), [0; 4]);
    assert_eq!(run(1, 0), source);
    assert_eq!(run(0, 1), old);
    assert_eq!(run(1, 1), [0xC0, 0xFF, 0xFF, 0x10]);
    // The product, from either side.
    assert_eq!(run(2, 0), [0x20, 0x80, 0x40, 0]);
    assert_eq!(run(0, 2)[1], 0x80);
    // Alpha 0x80 is 0x81 parts of 0x100.
    assert_eq!(run(4, 0), [0x40, 0x80, 0x20, 0]);
    assert_eq!(run(6, 0), [0x20, 0x3F, 0x10, 0]);
    // A colour over itself does not change.
    let mut buffers = [source, [0; 4]];
    blend(TspWord(4 << 29 | 5 << 26), source, &mut buffers);
    assert_eq!(buffers[0], source);
}

/// Each component by itself, from the definitions of the eight factors.
#[test]
fn every_pair_of_blend_factors() {
    let colours: [Colour; 6] = [
        [0; 4],
        [0xFF; 4],
        [0x80, 0xFF, 0x40, 0x00],
        [0x40, 0x80, 0xFF, 0x10],
        [0x7F, 0x01, 0xFE, 0x81],
        [0x00, 0x33, 0xCC, 0x7F],
    ];
    let scaled = |value: u8, factor: u8| {
        let factor = u32::from(factor);
        u32::from(value) * (factor + (factor >> 7))
    };
    for (src, dst) in (0..8).flat_map(|src| (0..8).map(move |dst| (src, dst))) {
        for (new, old) in colours
            .iter()
            .flat_map(|new| colours.map(|old| (*new, old)))
        {
            let factor = |kind: u32, other: Colour, n: usize| {
                let value = [0, other[n], new[0], old[0]][(kind / 2) as usize];
                if kind % 2 == 1 { !value } else { value }
            };
            let expected = core::array::from_fn(|n| {
                let sum = scaled(new[n], factor(src, old, n)) + scaled(old[n], factor(dst, new, n));
                u8::try_from(sum >> 8).unwrap_or(0xFF)
            });
            let mut buffers = [old, [0; 4]];
            blend(TspWord(src << 29 | dst << 26), new, &mut buffers);
            assert_eq!(buffers, [expected, [0; 4]], "{src} {dst} {new:?} {old:?}");
        }
    }
}

#[test]
fn secondary_buffer() {
    let (to_second, from_second) = (1 << 24, 1 << 25);
    let mut buffers = [[1; 4], [2; 4]];
    blend(TspWord(REPLACE | to_second), [9; 4], &mut buffers);
    assert_eq!(buffers, [[1; 4], [9; 4]]);
    blend(TspWord(REPLACE | from_second), [7; 4], &mut buffers);
    assert_eq!(buffers, [[9; 4], [9; 4]]);
}

#[test]
fn a_tile_with_only_the_background() {
    let mut bench = Bench::new();
    // Instruction words, then vertices of three words and a colour.
    let corner = |x: f32, y: f32| [x, y, 1.0].map(f32::to_bits);
    let mut words = vec![0, REPLACE | NO_FOG, 0];
    for (x, y) in [(0.0, 0.0), (32.0, 0.0), (0.0, 32.0)] {
        words.extend(corner(x, y));
        words.push(0x0012_3456);
    }
    for (address, word) in (0..).step_by(4).zip(words) {
        let place = view32_to_view64(address) as usize;
        bench.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }
    bench.registers.background_tag = 1 << 24;
    let snapshot = bench.snapshot();
    let mut tile = Tile::default();
    let mut buffers = [[[0; 4]; 2]; 1024];
    tile.begin(&snapshot, &RegionEntry::default());
    tile.shade(&snapshot, &mut buffers);
    // Also outside its triangle.
    assert!(
        buffers
            .iter()
            .all(|pixel| pixel[0] == [0xFF, 0x12, 0x34, 0x56])
    );
    assert_eq!(tile.pixel(5, 5).tag, None);
}
