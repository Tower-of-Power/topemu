// SPDX-License-Identifier: MPL-2.0
//! Triangle setup and the depth stage. The rules come from §3.7.9.1 and §8.4.2
//! of the system architecture document; shapes are chosen so that the covered
//! pixels can be counted by hand.
#![allow(clippy::float_cmp)] // All values are exact.

use top_pvr2::isp::{Tile, passes};
use top_pvr2::number::Real;
use top_pvr2::params::{Material, Primitive, Tag, Vertex};
use top_pvr2::scene::{Registers, Snapshot, SubPixel};
use top_pvr2::setup::{Plane, Setup};
use top_pvr2_format::param::{DepthCompare, IspTspWord};
use top_pvr2_format::region::{ListPointer, RegionControl, RegionEntry};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

/// Pixels are sampled at their centres.
const CENTRES: Registers = Registers {
    param_base: 0,
    region_base: 0,
    shadow_scale: 0,
    cull: 0,
    param_config: 0,
    half_offset: 7,
    background_depth: 0,
    background_tag: 0,
    feed_config: 0,
    texture_control: 0,
    palette_control: 0,
    fog_table_colour: 0,
    fog_vertex_colour: 0,
    fog_density: 0,
    clamp_max: 0,
    clamp_min: 0,
    alpha_reference: 0,
    write_control: 0,
    write_stride: 0,
    write_start: [0; 2],
    clip_x: 0,
    clip_y: 0,
    scaler: 0,
    y_coeff: 0,
    sub_pixel: SubPixel::WHOLE,
};

const ALWAYS: u32 = 7 << 29;
const GREATER: u32 = 4 << 29;
const KEEP_DEPTH: u32 = 1 << 26;

fn real(value: f32) -> Real {
    Real::from_bits(value.to_bits())
}

fn primitive(isp: u32, corners: &[[f32; 3]]) -> Primitive {
    let mut vertices = [Vertex::default(); 4];
    for (vertex, &position) in vertices.iter_mut().zip(corners) {
        vertex.position = position.map(real);
    }
    Primitive {
        material: Material {
            isp: IspTspWord(isp),
            ..Material::default()
        },
        vertices,
        quad: corners.len() == 4,
        ..Primitive::default()
    }
}

fn covered(primitive: &Primitive, tile: [u32; 2], registers: &Registers) -> Vec<(u32, u32)> {
    let Some(setup) = Setup::new(primitive, tile, registers) else {
        return Vec::new();
    };
    setup
        .rows()
        .flat_map(|row| setup.columns().map(move |column| (column, row)))
        .filter(|&(column, row)| setup.pixel(column, row).is_some())
        .collect()
}

#[test]
fn a_plane_goes_through_its_corners() {
    let corners = [[1.0, 1.0], [5.0, 1.0], [1.0, 3.0]].map(|corner| corner.map(real));
    let values = [10.0, 18.0, 4.0].map(real);
    let plane = Plane::through(corners, values);
    assert_eq!(
        [plane.dx, plane.dy, plane.origin],
        [2.0, -3.0, 11.0].map(real)
    );
    assert_eq!(corners.map(|[x, y]| plane.at(x, y)), values);
}

#[test]
fn coverage_by_sampling_point() {
    // The right angle at the corner, legs of 4 pixels: centres with x + y <= 4.
    let triangle = primitive(0, &[[0.0, 0.0, 1.0], [4.0, 0.0, 1.0], [0.0, 4.0, 1.0]]);
    let expected = [
        (0, 0),
        (1, 0),
        (2, 0),
        (3, 0),
        (0, 1),
        (1, 1),
        (2, 1),
        (0, 2),
        (1, 2),
        (0, 3),
    ];
    assert_eq!(covered(&triangle, [0, 0], &CENTRES), expected);
    // Sampled at the corners there are five on each leg.
    let corners = Registers {
        half_offset: 0,
        ..CENTRES
    };
    assert_eq!(covered(&triangle, [0, 0], &corners).len(), 15);
    // The other direction covers the same.
    let turned = primitive(0, &[[0.0, 4.0, 1.0], [4.0, 0.0, 1.0], [0.0, 0.0, 1.0]]);
    assert_eq!(covered(&turned, [0, 0], &CENTRES), expected);
    // Not in the next tile, and nothing without an area.
    assert!(Setup::new(&triangle, [32, 0], &CENTRES).is_none());
    let line = primitive(0, &[[0.0, 0.0, 1.0], [4.0, 4.0, 1.0], [8.0, 8.0, 1.0]]);
    assert!(Setup::new(&line, [0, 0], &CENTRES).is_none());
}

/// The parts of the pixels are the pixels of the picture drawn larger.
#[test]
fn parts_of_a_pixel() {
    assert!(SubPixel::all(1).eq([SubPixel::WHOLE]));
    let small = [[0.0, 0.0, 1.0], [5.0, 1.0, 1.0], [2.0, 4.0, 1.0]];
    for scale in [2_u8, 4] {
        let factor = f32::from(scale);
        let large = small.map(|[x, y, z]| [x * factor, y * factor, z]);
        for half_offset in [0, 7] {
            let whole = Registers {
                half_offset,
                ..CENTRES
            };
            let mut parts = Vec::new();
            for (part, sub_pixel) in (0..).zip(SubPixel::all(scale.into())) {
                let registers = Registers { sub_pixel, ..whole };
                let (right, down) = (part % u32::from(scale), part / u32::from(scale));
                let pixels = covered(&primitive(0, &small), [0, 0], &registers);
                parts.extend(pixels.into_iter().map(|(column, row)| {
                    let place = |pixel, part| pixel * u32::from(scale) + part;
                    (place(row, down), place(column, right))
                }));
            }
            parts.sort_unstable();
            let expected = covered(&primitive(0, &large), [0, 0], &whole);
            let expected: Vec<_> = expected.into_iter().map(|(x, y)| (y, x)).collect();
            assert_eq!(parts, expected, "{scale} {half_offset}");
        }
    }
}

#[test]
fn quads_over_two_tiles() {
    let corners = [
        [30.0, 2.0, 1.0],
        [35.0, 2.0, 1.0],
        [35.0, 4.0, 1.0],
        [30.0, 4.0, 0.0],
    ];
    let quad = primitive(0, &corners);
    let left = covered(&quad, [0, 0], &CENTRES);
    assert_eq!(left, [(30, 2), (31, 2), (30, 3), (31, 3)]);
    let right = covered(&quad, [32, 0], &CENTRES);
    assert_eq!(right.len(), 6);
    assert!(right.iter().all(|&(column, _)| column < 3));
}

#[test]
fn culling_modes() {
    // Clockwise on the screen, determinant 16.
    let corners = [[0.0, 0.0, 1.0], [4.0, 0.0, 1.0], [0.0, 4.0, 1.0]];
    let turned = [corners[1], corners[0], corners[2]];
    let limit = |value: f32| Registers {
        cull: value.to_bits(),
        ..CENTRES
    };
    let visible = |mode: u32, corners: &[[f32; 3]], odd: bool, registers: &Registers| {
        let mut triangle = primitive(mode << 27, corners);
        triangle.odd = odd;
        Setup::new(&triangle, [0, 0], registers).is_some()
    };
    for (mode, clockwise, other) in [
        (0, true, true),
        (1, true, true),
        (2, true, false),
        (3, false, true),
    ] {
        let registers = limit(1.0);
        assert_eq!(visible(mode, &corners, false, &registers), clockwise);
        assert_eq!(visible(mode, &turned, false, &registers), other);
        // The odd triangles of a strip turn the other way.
        assert_eq!(visible(mode, &turned, true, &registers), clockwise);
        // Too small, except without culling.
        assert_eq!(visible(mode, &corners, false, &limit(17.0)), mode == 0);
    }
    assert!(visible(1, &corners, false, &limit(16.0)));
}

#[test]
fn compare_modes() {
    let modes = [
        (DepthCompare::Never, [false, false, false]),
        (DepthCompare::Less, [true, false, false]),
        (DepthCompare::Equal, [false, true, false]),
        (DepthCompare::LessOrEqual, [true, true, false]),
        (DepthCompare::Greater, [false, false, true]),
        (DepthCompare::NotEqual, [true, false, true]),
        (DepthCompare::GreaterOrEqual, [false, true, true]),
        (DepthCompare::Always, [true, true, true]),
    ];
    for (mode, expected) in modes {
        let results = [1.0, 2.0, 3.0].map(|new| passes(mode, real(new), real(2.0)));
        assert_eq!(results, expected, "{mode:?}");
    }
}

/// Parameters from address 0 on, and one object list.
struct Scene {
    memory: Vec<u8>,
    end: u32,
    objects: Vec<u32>,
}

const LIST: u32 = 0x10_0000;

impl Scene {
    fn new() -> Self {
        Self {
            memory: vec![0; SIZE as usize],
            end: 0,
            objects: Vec::new(),
        }
    }

    fn put(&mut self, address: u32, word: u32) {
        let place = view32_to_view64(address) as usize;
        self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }

    /// A rectangle of depth `z`. Returns its tag.
    fn rectangle(&mut self, isp: u32, [x0, y0, x1, y1]: [f32; 4], z: f32) -> Tag {
        let start = self.end / 4;
        let mut words = vec![isp, 0, 0];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(0);
        }
        for word in words {
            self.put(self.end, word);
            self.end += 4;
        }
        self.objects.push(0xA020_0000 | start);
        Tag((1 << 24) | (start << 3))
    }

    fn finish(&mut self) {
        let mut objects = std::mem::take(&mut self.objects);
        objects.push(0xF000_0000);
        for (address, word) in (LIST..).step_by(4).zip(objects) {
            self.put(address, word);
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            memory: &self.memory,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                background_depth: 0.25f32.to_bits() | 0xF,
                background_tag: 0x0123_4560,
                ..CENTRES
            },
        }
    }
}

/// The entry of tile 1, 2.
fn region(control: u32) -> RegionEntry {
    RegionEntry {
        control: RegionControl(control | (2 << 8) | (1 << 2)),
        ..RegionEntry::default()
    }
}

#[test]
fn opaque_list_over_the_background() {
    // The tile covers x 32 to 63 and y 64 to 95.
    let mut scene = Scene::new();
    let far = scene.rectangle(GREATER, [32.0, 64.0, 48.0, 96.0], 0.5);
    let near = scene.rectangle(GREATER, [40.0, 64.0, 56.0, 96.0], 1.0);
    // Behind the near one, in front of the background.
    let hidden = scene.rectangle(GREATER, [40.0, 64.0, 64.0, 72.0], 0.75);
    // Drawn over all, without a change of the depth.
    let marker = scene.rectangle(ALWAYS | KEEP_DEPTH, [32.0, 95.0, 64.0, 96.0], 9.0);
    scene.finish();
    let snapshot = scene.snapshot();
    let mut tile = Tile::default();
    tile.begin(&snapshot, &region(0));
    let background = tile.pixel(31, 31);
    assert_eq!(background.tag, Some(Tag(0x0123_4560)));
    assert_eq!(background.depth.bits(), 0.25f32.to_bits());

    tile.opaque(&snapshot, ListPointer(LIST));
    let seen = |column, row| {
        let pixel = tile.pixel(column, row);
        (f32::from_bits(pixel.depth.bits()), pixel.tag.unwrap())
    };
    assert_eq!(seen(0, 0), (0.5, far));
    assert_eq!(seen(7, 30), (0.5, far));
    assert_eq!(seen(8, 0), (1.0, near));
    assert_eq!(seen(23, 7), (1.0, near));
    assert_eq!(seen(24, 7), (0.75, hidden));
    assert_eq!(seen(24, 8), (0.25, Tag(0x0123_4560)));
    assert_eq!(seen(8, 31), (1.0, marker));
    assert_eq!(seen(31, 31), (0.25, marker));

    // A second entry for the tile keeps the depth and shades only new pixels.
    let mut second = Scene::new();
    let layer = second.rectangle(GREATER, [32.0, 64.0, 64.0, 96.0], 0.6);
    second.finish();
    let snapshot = second.snapshot();
    tile.begin(&snapshot, &region(1 << 30));
    assert_eq!(tile.pixel(31, 31).tag, None);
    tile.opaque(&snapshot, ListPointer(LIST));
    assert_eq!(tile.pixel(0, 0).tag, Some(layer));
    assert_eq!(tile.pixel(8, 0).tag, None);
    assert_eq!(tile.pixel(8, 0).depth, Real::ONE);
}

#[test]
fn a_tag_leads_back_to_the_primitive() {
    let mut scene = Scene::new();
    scene.rectangle(ALWAYS, [0.0, 0.0, 1.0, 1.0], 1.0);
    let tag = scene.rectangle(ALWAYS, [7.0, 8.0, 9.0, 10.0], 2.0);
    let object = *scene.objects.last().unwrap();
    scene.finish();
    let snapshot = scene.snapshot();
    let object = top_pvr2_format::region::ObjectEntry::parse(object);
    let quad = snapshot.primitives(object).next().unwrap();
    assert_eq!(quad.tag, tag);
    let again = snapshot.tagged(tag);
    assert_eq!(again.vertices[..3], quad.vertices[..3]);
    assert_eq!(again.tag, tag);
}
