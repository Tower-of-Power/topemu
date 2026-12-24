// SPDX-License-Identifier: MPL-2.0
//! Whole draws on a surface of 8 × 8 pixels, where clip x and y from -1 to 1 cover it.

use alloc::vec;

use super::*;
use crate::consts::{
    blend, capability, client_state, data_type, face, format, func, primitive, shade, tex_param,
    tex_param_name,
};
use crate::framebuffer::Pixel;
use crate::objects::Objects;
use crate::objects::tests::objects;
use crate::state::{F_ONE, F_ZERO};
use crate::texture::{Pixels, TEXTURE_2D};

const RED: u16 = 0xF800;
const GREEN: u16 = 0x07E0;
const BLUE: u16 = 0x001F;
const COLORS: u32 = 0x1000;
const COORDS: u32 = 0x2000;
const INDICES: u32 = 0x3000;
/// Both triangles of a strip that covers the surface.
const FULL: [[f32; 3]; 4] = [
    [-1.0, -1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, 1.0, 0.0],
];

struct Guest(Vec<u8>);

impl Memory for Guest {
    fn read(&mut self, _: u32, address: u32, out: &mut [u8]) -> Result<(), Fault> {
        let start = address as usize;
        let found = self.0.get(start..start + out.len()).ok_or(Fault)?;
        out.copy_from_slice(found);
        Ok(())
    }
}

struct Scene {
    context: Context,
    client: Client,
    memory: Guest,
    objects: Objects,
    surface: Framebuffer,
}

impl Scene {
    fn new(positions: &[[f32; 3]]) -> Self {
        let mut scene = Self {
            context: Context::initial(),
            client: Client::initial(),
            memory: Guest(vec![0; 0x4000]),
            objects: objects(),
            surface: Framebuffer::new(8, 8),
        };
        scene.context.raster.viewport = [0, 0, 8, 8];
        scene.context.fragment.dither = false;
        scene.put(0, positions);
        scene.array(client_state::VERTEX_ARRAY, 3, 0);
        scene
    }

    fn put<const N: usize>(&mut self, at: u32, values: &[[f32; N]]) {
        let bytes = values.iter().flatten().flat_map(|v| v.to_le_bytes());
        for (slot, byte) in self.memory.0[at as usize..].iter_mut().zip(bytes) {
            *slot = byte;
        }
    }

    fn array(&mut self, name: u32, size: i32, at: u32) {
        let (context, client) = (&mut self.context, &mut self.client);
        match name {
            client_state::VERTEX_ARRAY => {
                context.vertex_pointer(client, size, data_type::FLOAT, 0, at);
            }
            client_state::COLOR_ARRAY => {
                context.color_pointer(client, size, data_type::FLOAT, 0, at);
            }
            _ => context.tex_coord_pointer(client, size, data_type::FLOAT, 0, at),
        }
        context.set_client_state(client, name, true);
        assert_eq!(context.get_error(), 0);
    }

    fn colors(&mut self, colors: &[[f32; 4]]) {
        self.put(COLORS, colors);
        self.array(client_state::COLOR_ARRAY, 4, COLORS);
    }

    fn color(&mut self, color: [f32; 4]) {
        self.context.current.color = color.map(f32::to_bits);
    }

    fn draw(&mut self, mode: u32, count: i32) -> Result<(), Fault> {
        let draw = self.context.draw_arrays(mode, 0, count).unwrap();
        self.run(&draw)
    }

    fn run(&mut self, draw: &Draw) -> Result<(), Fault> {
        self.context.draw(
            draw,
            &self.client,
            &mut self.memory,
            self.objects.textures(),
            &mut self.surface,
        )
    }

    fn pixel(&self, x: usize, y: usize) -> Pixel {
        self.surface.pixels()[y * 8 + x]
    }

    /// Where the colour buffer is not black any more.
    fn drawn(&self) -> Vec<(usize, usize)> {
        (0..64)
            .map(|i| (i % 8, i / 8))
            .filter(|&(x, y)| self.pixel(x, y).color != 0)
            .collect()
    }

    /// A 2 × 2 texture without filters: red, green, blue and white from the lower left.
    fn texture(&mut self) {
        let data = [
            255, 0, 0, 0, 255, 0, 0, 0, // the rows are aligned to four bytes
            0, 0, 255, 255, 255, 255, 0, 0,
        ];
        let pixels = Pixels {
            level: 0,
            width: 2,
            height: 2,
            format: format::RGB,
            kind: data_type::UNSIGNED_BYTE,
            data: Some(&data),
        };
        let context = &mut self.context;
        self.objects
            .edit_textures()
            .image(context, TEXTURE_2D, format::RGB, 0, &pixels);
        for (name, value) in [
            (tex_param_name::MIN_FILTER, tex_param::NEAREST),
            (tex_param_name::MAG_FILTER, tex_param::NEAREST),
        ] {
            let value = [i32::try_from(value).unwrap()];
            let value = crate::parameter::Values::Fixed(&value);
            self.objects
                .edit_textures()
                .parameter(context, TEXTURE_2D, name, value);
        }
        context.set_enabled(capability::TEXTURE_2D, true);
        assert_eq!(context.get_error(), 0);
    }
}

#[test]
fn a_strip_covers_the_surface() {
    let mut scene = Scene::new(&FULL);
    scene.color([0.0, 1.0, 0.0, 1.0]);
    assert_eq!(scene.draw(primitive::TRIANGLE_STRIP, 4), Ok(()));
    assert!(scene.surface.pixels().iter().all(|p| p.color == GREEN));
}

#[test]
fn colors_are_interpolated_or_flat() {
    let colors = [
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    ];
    let mut scene = Scene::new(&FULL);
    scene.colors(&colors);
    scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
    // Column 0 is 1/16 of the way: 239 of 255, and 29 of 31.
    assert_eq!(scene.pixel(0, 3).color, (29 << 11) + 2);
    assert_eq!(scene.pixel(7, 3).color, (2 << 11) + 29);
    // Flat: each triangle has the colour of its last vertex.
    scene.context.lighting.shade_model = shade::FLAT;
    scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
    assert_eq!(scene.pixel(0, 0).color, RED);
    assert_eq!(scene.pixel(7, 7).color, BLUE);
}

#[test]
fn culling_takes_the_side() {
    let mut scene = Scene::new(&FULL[..3]);
    scene.context.raster.cull_enabled = true;
    scene.draw(primitive::TRIANGLES, 3).unwrap();
    assert!(!scene.drawn().is_empty());
    scene.surface = Framebuffer::new(8, 8);
    scene.context.raster.front_face = face::CW;
    scene.draw(primitive::TRIANGLES, 3).unwrap();
    assert!(scene.drawn().is_empty());
}

#[test]
fn a_texture_is_mapped_and_modulated() {
    let mut scene = Scene::new(&FULL);
    scene.texture();
    scene.put(COORDS, &[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]);
    scene.array(client_state::TEXTURE_COORD_ARRAY, 2, COORDS);
    scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
    let corners =
        |scene: &Scene| [(0, 0), (4, 3), (3, 4), (7, 7)].map(|(x, y)| scene.pixel(x, y).color);
    assert_eq!(corners(&scene), [RED, GREEN, BLUE, 0xFFFF]);
    scene.color([1.0, 1.0, 0.0, 1.0]);
    scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
    assert_eq!(corners(&scene), [RED, GREEN, 0, RED | GREEN]);
    // An incomplete texture is as good as none.
    scene.objects = objects();
    scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
    assert_eq!(corners(&scene), [RED | GREEN; 4]);
}

#[test]
fn fog_is_applied_after_texturing() {
    let mut scene = Scene::new(&FULL.map(|[x, y, _]| [x, y, 1.0]));
    let fog = &mut scene.context.fog;
    fog.enabled = true;
    fog.density = 1000.0_f32.to_bits();
    fog.color = [F_ZERO, F_ZERO, F_ONE, F_ONE];
    scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
    assert!(scene.surface.pixels().iter().all(|p| p.color == BLUE));
}

#[test]
fn a_fault_keeps_what_was_drawn_before() {
    let mut scene = Scene::new(&[[-0.875, -0.875, 0.0], [-0.625, -0.875, 0.0]]);
    scene.memory.0.truncate(24);
    assert_eq!(scene.draw(primitive::POINTS, 3), Err(Fault));
    assert_eq!(scene.drawn(), [(0, 0), (1, 0)]);
    // Vertices left over are not read.
    assert_eq!(scene.draw(primitive::LINES, 3), Ok(()));
    assert_eq!(scene.draw(primitive::LINE_STRIP, 3), Err(Fault));
}

#[test]
fn nothing_is_drawn_without_a_vertex_array() {
    let mut scene = Scene::new(&FULL);
    let (context, client) = (&mut scene.context, &mut scene.client);
    context.set_client_state(client, client_state::VERTEX_ARRAY, false);
    assert_eq!(scene.draw(primitive::POINTS, 1), Ok(()));
    assert!(scene.drawn().is_empty());
}

// Elements 1, 33 and 1 again share a place among the kept vertices.
#[test]
fn listed_elements_are_the_ones_drawn() {
    let mut positions = [[0.0; 3]; 34];
    positions[1] = [-0.875, -0.875, 0.0];
    positions[33] = [0.875, 0.875, 0.0];
    let mut scene = Scene::new(&positions);
    scene.memory.0[INDICES as usize..][..4].copy_from_slice(&[1, 33, 1, 1]);
    let mut run = |count| {
        scene.surface = Framebuffer::new(8, 8);
        let kind = data_type::UNSIGNED_BYTE;
        let draw = scene
            .context
            .draw_elements(primitive::POINTS, count, kind, INDICES);
        scene.run(&draw.unwrap()).unwrap();
        scene.drawn()
    };
    assert_eq!(run(1), [(0, 0)]);
    assert_eq!(run(3), [(0, 0), (7, 7)]);
}

#[test]
fn lines_have_width_and_values() {
    // Along the centres of row 4, over the whole surface.
    let mut scene = Scene::new(&[[-1.0, 0.125, -1.0], [1.0, 0.125, 1.0]]);
    scene.colors(&[[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]]);
    scene.context.fragment.depth_test = true;
    scene.context.fragment.depth_func = func::ALWAYS;
    scene.context.raster.line_width = 3.0_f32.to_bits();
    scene.draw(primitive::LINES, 2).unwrap();
    for y in 3..6 {
        // Column 5 is 11/16 of the way.
        assert_eq!(scene.pixel(5, y).color, 21 << 11);
        assert_eq!(scene.pixel(5, y).depth, 45_055);
    }
    assert_eq!(scene.pixel(5, 2), Pixel::default());
    assert_eq!(scene.pixel(5, 6), Pixel::default());
}

#[test]
fn coverage_scales_alpha() {
    let mut scene = Scene::new(&[[-1.0, 0.125, 0.0], [1.0, 0.125, 0.0]]);
    scene.context.raster.line_smooth = true;
    scene.context.raster.line_width = 2.0_f32.to_bits();
    scene.context.fragment.blend = true;
    scene.context.fragment.blend_src = blend::SRC_ALPHA;
    scene.context.fragment.blend_dst = blend::ONE_MINUS_SRC_ALPHA;
    scene.draw(primitive::LINES, 2).unwrap();
    let rows = [2, 3, 4, 5, 6].map(|y| scene.pixel(3, y).color >> 11);
    // Half of 255 is 128, and 16 once it is cut to five bits.
    assert_eq!(rows, [0, 16, 31, 16, 0]);
}

#[test]
fn sprites_replace_the_coordinates_of_units_that_ask() {
    let mut scene = Scene::new(&[[0.0, 0.0, 0.0]]);
    scene.texture();
    scene.context.raster.point_size = 4.0_f32.to_bits();
    scene.context.raster.point_sprite = true;
    scene.draw(primitive::POINTS, 1).unwrap();
    let corners =
        |scene: &Scene| [(2, 2), (5, 2), (2, 5), (5, 5)].map(|(x, y)| scene.pixel(x, y).color);
    assert_eq!(corners(&scene), [RED; 4]);
    assert_eq!(scene.pixel(1, 2).color, 0);
    assert_eq!(scene.pixel(6, 5).color, 0);
    // t runs downwards, so the image is upside down.
    scene.context.units[0].coord_replace = true;
    scene.draw(primitive::POINTS, 1).unwrap();
    assert_eq!(corners(&scene), [BLUE, 0xFFFF, RED, GREEN]);
}

#[test]
fn polygon_offset_moves_the_depth() {
    // Depth 1/4 on the left edge and 3/4 on the right one: 1/16 per pixel.
    let sloped = FULL.map(|[x, y, _]| [x, y, x / 2.0]);
    let mut scene = Scene::new(&sloped);
    scene.context.fragment.depth_test = true;
    scene.context.fragment.depth_func = func::ALWAYS;
    let mut depth = |factor: f32, units: f32| {
        scene
            .context
            .polygon_offset(factor.to_bits(), units.to_bits());
        scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
        i32::from(scene.pixel(0, 0).depth)
    };
    let plain = depth(0.0, 0.0);
    // (1/4 + 1/32) · 65535.
    assert_eq!(plain, 18_432);
    assert_eq!(depth(1.0, 7.0), plain, "it is disabled");
    scene.context.raster.polygon_offset_fill = true;
    let mut depth = |factor: f32, units: f32| {
        scene
            .context
            .polygon_offset(factor.to_bits(), units.to_bits());
        scene.draw(primitive::TRIANGLE_STRIP, 4).unwrap();
        i32::from(scene.pixel(0, 0).depth)
    };
    assert_eq!(depth(0.0, 7.0), plain + 7);
    assert_eq!(depth(0.0, -7.0), plain - 7);
    // 65535 / 16 is 4095.94, and the depth before rounding is 18431.72.
    assert_eq!(depth(1.0, 0.0), 22_528);
    assert_eq!(depth(-100.0, 0.0), 0);
    assert_eq!(depth(100.0, 0.0), 65_535);
}

impl Scene {
    /// `glDrawTex` with the texture of [`Scene::texture`].
    fn draw_texture(&mut self, position: [f32; 3], size: [f32; 2]) -> u32 {
        self.context.draw_texture(
            self.objects.textures(),
            &mut self.surface,
            position.map(f32::to_bits),
            size.map(f32::to_bits),
        );
        self.context.get_error()
    }

    fn crop(&mut self, crop: [i32; 4]) {
        let values = crate::parameter::Values::Fixed(&crop);
        let name = tex_param_name::CROP_RECT_OES;
        self.objects
            .edit_textures()
            .parameter(&mut self.context, TEXTURE_2D, name, values);
        assert_eq!(self.context.get_error(), 0);
    }

    fn colors_at<const N: usize>(&self, places: [(usize, usize); N]) -> [u16; N] {
        places.map(|(x, y)| self.pixel(x, y).color)
    }
}

#[test]
fn a_texture_is_drawn_one_texel_for_one_pixel() {
    let mut scene = Scene::new(&FULL);
    scene.texture();
    scene.crop([0, 0, 2, 2]);
    assert_eq!(scene.draw_texture([3.0, 5.0, 0.0], [2.0, 2.0]), 0);
    assert_eq!(scene.drawn(), [(3, 5), (4, 5), (3, 6), (4, 6)]);
    let square = [(3, 5), (4, 5), (3, 6), (4, 6)];
    assert_eq!(scene.colors_at(square), [RED, GREEN, BLUE, 0xFFFF]);
    // A negative size mirrors, and the current colour modulates.
    scene.crop([2, 0, -2, 2]);
    scene.color([1.0, 1.0, 0.0, 1.0]);
    scene.draw_texture([3.0, 5.0, 0.0], [2.0, 2.0]);
    assert_eq!(scene.colors_at(square), [GREEN, RED, RED | GREEN, 0]);
}

#[test]
fn a_drawn_texture_is_scaled_and_cut() {
    let mut scene = Scene::new(&FULL);
    scene.texture();
    // The right column of the image over 4 × 6 pixels, of which 2 × 4 are on the surface.
    scene.crop([1, 0, 1, 2]);
    assert_eq!(scene.draw_texture([-2.0, -2.0, 0.0], [4.0, 6.0]), 0);
    assert_eq!(scene.drawn().len(), 2 * 4);
    assert_eq!(
        scene.colors_at([(0, 0), (1, 0), (0, 1), (1, 3)]),
        [GREEN, GREEN, 0xFFFF, 0xFFFF]
    );
    // A pixel that is touched is drawn.
    scene.surface = Framebuffer::new(8, 8);
    scene.draw_texture([1.75, 1.0, 0.0], [1.5, 1.0]);
    assert_eq!(scene.drawn(), [(1, 1), (2, 1), (3, 1)]);
}

#[test]
fn a_drawn_texture_has_a_depth_and_errors() {
    let mut scene = Scene::new(&FULL);
    scene.context.fragment.depth_test = true;
    scene.context.fragment.depth_func = func::ALWAYS;
    scene.context.raster.depth_range = [0.25_f32, 0.75].map(f32::to_bits);
    // Without a texture it has the current colour.
    scene.color([1.0, 0.0, 0.0, 1.0]);
    for (z, depth) in [(-3.0, 16_384), (0.5, 32_768), (9.0, 49_151)] {
        assert_eq!(scene.draw_texture([0.0, 0.0, z], [1.0, 1.0]), 0);
        assert_eq!(scene.pixel(0, 0).depth, depth);
        assert_eq!(scene.pixel(0, 0).color, RED);
    }
    for size in [[0.0, 1.0], [1.0, -1.0], [f32::NAN, 1.0]] {
        assert_eq!(
            scene.draw_texture([4.0, 4.0, 0.0], size),
            crate::consts::error::INVALID_VALUE
        );
    }
    assert_eq!(scene.drawn(), [(0, 0)]);
}
