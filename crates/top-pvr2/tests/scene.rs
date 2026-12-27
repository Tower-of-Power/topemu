// SPDX-License-Identifier: MPL-2.0
//! Display lists built by hand from §3.7.7 to §3.7.9 of the system architecture
//! document, read back by the renderer.
#![allow(clippy::float_cmp)] // All values are exact.

use top_pvr2::number::Real;
use top_pvr2::params::{Primitive, Vertex};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2_format::region::{ListPointer, ObjectEntry};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

const REGIONS: u32 = 0x0040_0000;
const LISTS: u32 = 0x0010_0000;
const PARAMETERS: u32 = 0x0020_0000;
const END: u32 = 0xF000_0000;
const EMPTY: u32 = 0x8000_0000;
const TYPE_2: u32 = 1 << 21;
/// Intensity volume mode.
const INTENSITY: u32 = 1 << 8;

/// Texture memory with words written on the 32-bit path.
struct Memory(Vec<u8>);

impl Memory {
    fn new(parts: &[(u32, &[u32])]) -> Self {
        let mut memory = Self(vec![0xEE; SIZE as usize]);
        for &(address, words) in parts {
            for (n, word) in (0..).zip(words) {
                let place = view32_to_view64(address + 4 * n) as usize;
                memory.0[place..place + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        memory
    }

    fn snapshot(&self, registers: Registers) -> Snapshot<'_> {
        Snapshot {
            memory: &self.0,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                region_base: REGIONS,
                param_base: PARAMETERS,
                ..registers
            },
        }
    }

    /// All primitives of an object word.
    fn read(&self, registers: Registers, object: u32) -> Vec<Primitive> {
        self.snapshot(registers)
            .primitives(ObjectEntry::parse(object))
            .collect()
    }
}

fn param_config(param_config: u32) -> Registers {
    Registers {
        param_config,
        ..Registers::default()
    }
}

#[test]
fn region_array_of_both_types() {
    let words = [
        // Tile 3, 2 with all lists; keeps the depth; not written out.
        0x5000_020C,
        0x10_0000,
        0x10_0020,
        EMPTY,
        0x10_0040,
        0x10_0060,
        // Last tile: column 19, row 14, sorted by the program.
        0xA000_0E4C,
        EMPTY,
        EMPTY,
        0x10_0080,
        EMPTY,
        EMPTY,
        0x0000_0000,
        0,
        0,
        0,
        0,
        0,
    ];
    let memory = Memory::new(&[(REGIONS, &words)]);
    let snapshot = memory.snapshot(param_config(TYPE_2));
    let regions: Vec<_> = snapshot.regions().collect();
    assert_eq!(regions.len(), 2);
    let control = regions[0].control;
    assert_eq!((control.tile_x(), control.tile_y()), (3, 2));
    assert!(control.keep_z() && control.no_flush());
    let lists = regions[0].lists.map(ListPointer::address);
    let expected = [Some(0x10_0000), Some(0x10_0020), None, Some(0x10_0040)];
    assert_eq!(lists[..4], expected);
    assert_eq!(lists[4], Some(0x10_0060));
    let control = regions[1].control;
    assert_eq!((control.tile_x(), control.tile_y()), (19, 14));
    assert!(!snapshot.pre_sorted(&regions[0]) && snapshot.pre_sorted(&regions[1]));

    // The same words in entries of five: the second one starts with a pointer.
    let snapshot = memory.snapshot(param_config(0));
    let regions: Vec<_> = snapshot.regions().take(2).collect();
    assert_eq!(regions[0].lists[4], ListPointer::EMPTY);
    assert_eq!(regions[1].control.0, 0x10_0060);
    // Their sort mode is in `ISP_FEED_CFG`.
    assert!(!snapshot.pre_sorted(&regions[0]));
    let sorted = memory.snapshot(Registers {
        feed_config: 1,
        ..Registers::default()
    });
    assert!(sorted.pre_sorted(&regions[0]));
}

#[test]
fn object_list_follows_its_links() {
    let memory = Memory::new(&[
        (LISTS, &[0x8020_0000, 0xC000_0000, 0xE000_0000 | 0x18_0000]),
        (0x18_0000, &[0xA260_0010, 0x7E20_0020, END, 0x8020_0030]),
    ]);
    let snapshot = memory.snapshot(Registers::default());
    let objects: Vec<_> = snapshot.objects(ListPointer(LISTS)).collect();
    let expected = [0x8020_0000, 0xA260_0010, 0x7E20_0020].map(ObjectEntry::parse);
    assert_eq!(objects, expected);
    assert_eq!(snapshot.objects(ListPointer::EMPTY).count(), 0);
}

#[test]
fn inspection_and_drawing_share_the_word_cursor_and_polygon_keys() {
    let jump = 0xE000_0000 | (LISTS + 32);
    let strip = (0b10_0101 << 25) | 0x20_0010;
    let triangles = 0x8360_0000;
    let quads = 0xA260_0010;
    let memory = Memory::new(&[
        (LISTS, &[strip, 0xC000_0000, jump]),
        (LISTS + 32, &[triangles, quads, END, strip]),
    ]);
    let scene = memory.snapshot(Registers::default());
    let mut list = scene.objects(ListPointer(LISTS));
    assert_eq!(list.next(), Some(ObjectEntry::parse(strip)));
    let (at, raw, code) = list.next_word().unwrap();
    assert_eq!((at, raw), (LISTS + 4, 0xC000_0000));
    assert_eq!(code, ObjectEntry::Undocumented(raw));
    assert_eq!(list.next_word().unwrap().1, jump);
    assert_eq!(list.next(), Some(ObjectEntry::parse(triangles)));
    assert_eq!(list.next_word().unwrap().0, LISTS + 36);
    assert_eq!(list.next_word().unwrap().1, END);
    assert_eq!(list.next(), None);
    for raw in [strip, triangles, quads, jump, 0xC000_0000, END] {
        let primitives = scene.primitives(ObjectEntry::parse(raw));
        let keys = primitives.clone().keys();
        assert!(keys.eq(primitives.map(|polygon| (polygon.tag, polygon.quad))));
    }
}

#[test]
fn walks_without_an_end_stop() {
    let link = 0xE000_0000 | LISTS;
    let memory = Memory::new(&[(LISTS, &[0x8020_0000, link])]);
    let snapshot = memory.snapshot(Registers::default());
    assert_eq!(snapshot.objects(ListPointer(LISTS)).count(), 0x10_0000);
    let memory = Memory(vec![0; SIZE as usize]);
    let snapshot = memory.snapshot(Registers::default());
    assert_eq!(snapshot.regions().count(), 0x20_0000 / 5);
}

/// A vertex without attributes.
fn corner(x: f32, y: f32, z: f32) -> [u32; 3] {
    [x, y, z].map(f32::to_bits)
}

fn numbers<const N: usize>(values: [Real; N]) -> [f32; N] {
    values.map(|value| f32::from_bits(value.bits()))
}

fn positions(primitive: &Primitive) -> [[f32; 3]; 4] {
    primitive.vertices.map(|vertex| numbers(vertex.position))
}

#[test]
fn strip_gives_the_triangles_of_the_mask() {
    let mut words = vec![0xC080_0000, 0x22, 0];
    for n in 0..8u16 {
        words.extend(corner(f32::from(n), 1.0, 0.5));
        words.push(u32::from(n) + 100);
    }
    let memory = Memory::new(&[(PARAMETERS + 0x40, &words)]);
    // Triangles 0, 3 and 5, one word after the position.
    let triangles = memory.read(Registers::default(), (0b10_0101 << 25) | 0x20_0010);
    let seen: Vec<_> = triangles
        .iter()
        .map(|t| (t.vertices.map(|v| v.areas[0].base), t.odd))
        .collect();
    let expected = [
        ([100, 101, 102, 0], false),
        ([103, 104, 105, 0], true),
        ([105, 106, 107, 0], true),
    ];
    assert_eq!(seen, expected);
    let first = positions(&triangles[0]);
    assert_eq!(first[..2], [[0.0, 1.0, 0.5], [1.0, 1.0, 0.5]]);
    assert_eq!(triangles[0].material.isp.0, 0xC080_0000);
    assert_eq!(triangles[0].material.tsp[1].0, 0x22);
    assert!(triangles.iter().all(|t| !t.quad && !t.shadow));
}

#[test]
fn attributes_of_every_skip_value() {
    let (u, v) = (0.25f32.to_bits(), 1.5f32.to_bits());
    let packed = (u & 0xFFFF_0000) | (v >> 16);
    let (base, offset) = (0xAABB_CCDD, 0x1122_3344);
    // Texture is bit 25 of the ISP/TSP word, offset 24, 16-bit U and V 22.
    let cases: [(u32, &[u32]); 5] = [
        (0, &[base]),
        (0b1000 << 22, &[u, v, base]),
        (0b1001 << 22, &[packed, base]),
        (0b1100 << 22, &[u, v, base, offset]),
        (0b1101 << 22, &[packed, base, offset]),
    ];
    for (isp, attributes) in cases {
        let mut words = vec![isp, 0, 0];
        for _ in 0..3 {
            words.extend(corner(1.0, 2.0, 3.0));
            words.extend(attributes);
        }
        let memory = Memory::new(&[(PARAMETERS, &words)]);
        let skip = u32::try_from(attributes.len()).unwrap();
        let triangle = memory.read(Registers::default(), 0x8000_0000 | (skip << 21))[0];
        let third = triangle.vertices[2];
        assert_eq!(numbers(third.position), [1.0, 2.0, 3.0]);
        let textured = isp != 0;
        let expected_uv = if textured { [0.25, 1.5] } else { [0.0; 2] };
        let expected_offset = if attributes.last() == Some(&offset) {
            offset
        } else {
            0
        };
        for area in third.areas {
            assert_eq!(numbers(area.uv), expected_uv, "{isp:08X}");
            assert_eq!((area.base, area.offset), (base, expected_offset));
        }
    }
}

#[test]
fn two_sets_of_parameters_depend_on_the_volume_mode() {
    // Two triangles with one attribute per area.
    let mut words = Vec::new();
    for t in 0..2 {
        words.extend([0, 1, 2, 3, 4]);
        for n in 0..3 {
            words.extend(corner(0.0, 0.0, 1.0));
            words.extend([10 * t + n, 10 * t + n + 100]);
        }
    }
    let memory = Memory::new(&[(PARAMETERS, &words)]);
    let object = 0x8000_0000 | (1 << 25) | (1 << 24) | (1 << 21);
    let triangles = memory.read(Registers::default(), object);
    assert_eq!(triangles.len(), 2);
    let material = triangles[1].material;
    assert_eq!(material.tsp.map(|word| word.0), [1, 3]);
    assert_eq!(material.texture.map(|word| word.0), [2, 4]);
    assert_eq!(triangles[1].vertices[2].areas.map(|a| a.base), [12, 112]);
    assert!(triangles[1].shadow);

    // In the intensity mode the same object has one set.
    let one = Registers {
        shadow_scale: INTENSITY | 0x80,
        ..Registers::default()
    };
    let words = [0, 1, 2, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0, 9];
    let memory = Memory::new(&[(PARAMETERS, &words)]);
    let triangle = memory.read(one, object)[0];
    assert_eq!(triangle.material.tsp.map(|word| word.0), [1, 1]);
    assert_eq!(triangle.vertices[2].areas.map(|a| a.base), [9, 9]);
    assert!(triangle.shadow);
}

#[test]
fn quads_and_modifier_volumes() {
    let mut words = vec![0, 0, 0];
    for (x, y) in [(0.0, 0.0), (8.0, 0.0), (8.0, 8.0), (0.0, 8.0)] {
        words.extend(corner(x, y, 1.0));
        words.push(5);
    }
    let two: Vec<u32> = words.iter().chain(&words).copied().collect();
    let memory = Memory::new(&[(PARAMETERS, &two)]);
    let quads = memory.read(Registers::default(), 0xA220_0000);
    assert_eq!(quads.len(), 2);
    assert_eq!(quads[0].vertices, quads[1].vertices);
    // The second block starts 19 words after the first one.
    assert_eq!([quads[0].tag.0, quads[1].tag.0], [0x0100_0000, 0x0100_0098]);
    assert!(quads[0].quad);
    assert_eq!(positions(&quads[1])[3], [0.0, 8.0, 1.0]);

    // A volume: an "inside last" triangle without attributes.
    let mut words = vec![0x2020_0000, 0, 0];
    for n in [1.0, 2.0, 3.0] {
        words.extend(corner(n, n, n));
    }
    let memory = Memory::new(&[(PARAMETERS, &words)]);
    let volume = memory.read(Registers::default(), 0x8000_0000)[0];
    assert_eq!(volume.material.isp.0, 0x2020_0000);
    assert_eq!(positions(&volume)[..3], [[1.0; 3], [2.0; 3], [3.0; 3]]);
    assert_eq!(volume.vertices[3], Vertex::default());
}

#[test]
fn background_triangle() {
    let mut words = vec![0, 0x55, 0];
    for n in 0..5 {
        words.extend(corner(0.0, 0.0, 0.0));
        words.push(n);
    }
    let memory = Memory::new(&[(PARAMETERS + 0x400, &words)]);
    // Skip 1, block at word 100h, triangle 2 of the strip.
    let triangle = memory
        .snapshot(Registers {
            background_tag: (1 << 24) | (0x100 << 3) | 2,
            ..Registers::default()
        })
        .background();
    assert_eq!(triangle.material.tsp[0].0, 0x55);
    let bases = triangle.vertices.map(|vertex| vertex.areas[0].base);
    assert_eq!(bases[..3], [2, 3, 4]);
}
