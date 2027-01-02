// SPDX-License-Identifier: MPL-2.0
//! The passes over punch-through and translucent lists against their rule
//! written out plainly: walk the whole list again for every layer, and take the
//! next fragment of each pixel. The passes walk a list once and keep what they
//! find, so the order, the limits of the depth and the number of layers are what
//! can go wrong.

use std::collections::HashSet;

use top_pvr2::isp::{Pixel, Tile, passes};
use top_pvr2::number::Real;
use top_pvr2::params::Tag;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::series::{Canvas, Series};
use top_pvr2::setup::Setup;
use top_pvr2::shade::{Accumulators, Shader, blend};
use top_pvr2_format::param::{IspTspWord, TspWord, VolumeInstruction};
use top_pvr2_format::region::{ListPointer, RegionEntry};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

const REGIONS: u32 = 0x10_0000;
const LISTS: u32 = 0x11_0000;
const PIXELS: usize = 1024;
const KEEP_DEPTH: u32 = 1 << 30;
const PRE_SORT: u32 = 1 << 29;
const NO_FLUSH: u32 = 1 << 28;
const LAST: u32 = 1 << 31;

/// A primitive at one pixel: its depth, its place in the list and its name.
type Fragment = (Real, u32, Tag);

/// Equal depths follow the list.
fn in_front(one: &Fragment, other: &Fragment) -> bool {
    one.0 > other.0 || one.0 == other.0 && one.1 > other.1
}

/// Every fragment of a list, with its pixel, in the order of the list.
fn walk(snapshot: &Snapshot<'_>, list: ListPointer) -> Vec<(usize, Fragment)> {
    let mut found = Vec::new();
    let objects = snapshot.objects(list);
    for (order, primitive) in (0..).zip(objects.flat_map(|object| snapshot.primitives(object))) {
        let Some(setup) = Setup::new(&primitive, [0; 2], &snapshot.registers) else {
            continue;
        };
        for row in setup.rows() {
            for column in setup.columns() {
                if let Some(depth) = setup.pixel(column, row) {
                    let place = (32 * row + column) as usize;
                    found.push((place, (depth, order, primitive.tag)));
                }
            }
        }
    }
    found
}

/// The state of a tile, and the shader that was used last.
struct Plain<'a> {
    snapshot: &'a Snapshot<'a>,
    pixels: Vec<Pixel>,
    buffers: Vec<Accumulators>,
    shader: Option<(Tag, Shader<'a>)>,
    /// The most layers of a pixel that a pass went through.
    deepest: usize,
}

impl Plain<'_> {
    fn shade(&mut self, tag: Tag, place: usize, inside: bool) -> ([u8; 4], TspWord) {
        if self.shader.is_none_or(|(known, _)| known != tag) {
            let primitive = self.snapshot.tagged(tag);
            self.shader = Some((tag, Shader::new(self.snapshot, &primitive, [0; 2])));
        }
        let place = u32::try_from(place).unwrap();
        let (_, shader) = self.shader.as_ref().unwrap();
        shader.pixel(place % 32, place / 32, inside)
    }

    fn punch_through(&mut self, list: ListPointer) {
        let limit = self.snapshot.registers.alpha_reference & 0xFF;
        let mut tried: Vec<Option<Fragment>> = vec![None; PIXELS];
        let mut done = vec![false; PIXELS];
        let found = walk(self.snapshot, list);
        for layer in 0.. {
            let mut next: Vec<Option<Fragment>> = vec![None; PIXELS];
            for &(place, fragment) in &found {
                let behind = tried[place].is_none_or(|last| in_front(&last, &fragment));
                let visible = fragment.0 >= self.pixels[place].depth;
                let nearest = next[place].is_none_or(|known| in_front(&fragment, &known));
                if !done[place] && behind && visible && nearest {
                    next[place] = Some(fragment);
                }
            }
            if next.iter().all(Option::is_none) {
                self.deepest = self.deepest.max(layer);
                return;
            }
            for (place, fragment) in next.into_iter().enumerate() {
                let Some(fragment) = fragment else { continue };
                tried[place] = Some(fragment);
                let (colour, _) = self.shade(fragment.2, place, false);
                if u32::from(colour[0]) >= limit {
                    done[place] = true;
                    let pixel = &mut self.pixels[place];
                    pixel.depth = fragment.0;
                    pixel.tag = Some(fragment.2);
                    pixel.punched = true;
                }
            }
        }
    }

    /// The triangles of a list of volumes, each with the pixels that it covers.
    fn volumes(&self, list: ListPointer) -> Vec<(VolumeInstruction, Vec<(usize, Real)>)> {
        let mut volumes = Vec::new();
        for object in self.snapshot.objects(list) {
            for primitive in self.snapshot.primitives(object) {
                volumes.push((primitive.material.isp.volume_instruction(), Vec::new()));
            }
        }
        for (place, (depth, order, _)) in walk(self.snapshot, list) {
            volumes[order as usize].1.push((place, depth));
        }
        volumes
    }

    fn sorted(&mut self, [list, volumes]: [ListPointer; 2]) {
        let mut drawn: Vec<Option<Fragment>> = vec![None; PIXELS];
        let found = walk(self.snapshot, list);
        let volumes = self.volumes(volumes);
        for layer in 0.. {
            let mut next: Vec<Option<Fragment>> = vec![None; PIXELS];
            for &(place, fragment) in &found {
                let pixel = &self.pixels[place];
                let visible = match &drawn[place] {
                    Some(previous) => in_front(&fragment, previous),
                    None if pixel.punched => fragment.0 > pixel.depth,
                    None => fragment.0 >= pixel.depth,
                };
                if visible && next[place].is_none_or(|known| in_front(&known, &fragment)) {
                    next[place] = Some(fragment);
                }
            }
            if next.iter().all(Option::is_none) {
                self.deepest = self.deepest.max(layer);
                return;
            }
            let depths: Vec<_> = next.iter().map(|next| next.map(|next| next.0)).collect();
            let inside = areas(&volumes, &depths);
            for (place, fragment) in next.into_iter().enumerate() {
                let Some(fragment) = fragment else { continue };
                drawn[place] = Some(fragment);
                let (colour, tsp) = self.shade(fragment.2, place, inside[place]);
                blend(tsp, colour, &mut self.buffers[place]);
            }
        }
    }

    fn in_order(&mut self, list: ListPointer) {
        for (place, (depth, _, tag)) in walk(self.snapshot, list) {
            let pixel = &mut self.pixels[place];
            let isp: IspTspWord = self.snapshot.tagged(tag).material.isp;
            if passes(isp.depth_compare(), depth, pixel.depth) {
                if !isp.z_write_disable() {
                    pixel.depth = depth;
                }
                let (colour, tsp) = self.shade(tag, place, false);
                blend(tsp, colour, &mut self.buffers[place]);
            }
        }
    }
}

/// The area of each pixel that has a depth.
fn areas(
    volumes: &[(VolumeInstruction, Vec<(usize, Real)>)],
    depths: &[Option<Real>],
) -> Vec<bool> {
    let mut inside = vec![false; PIXELS];
    let mut odd = vec![false; PIXELS];
    for (instruction, covers) in volumes {
        for &(place, depth) in covers {
            odd[place] ^= depths[place].is_some_and(|pixel| depth >= pixel);
        }
        let inclusion = match instruction {
            VolumeInstruction::Normal | VolumeInstruction::Reserved => continue,
            VolumeInstruction::InsideLast => true,
            VolumeInstruction::OutsideLast => false,
        };
        for (flag, odd) in inside.iter_mut().zip(&mut odd) {
            if inclusion {
                *flag |= *odd;
            } else {
                *flag &= *odd;
            }
            *odd = false;
        }
    }
    inside
}

struct Random(u32);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        (self.0 >> 16) % limit
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(u32::try_from(values.len()).unwrap()) as usize]
    }
}

/// Depths that several primitives share, both zeros, and the ends of the range.
const DEPTHS: [f32; 12] = [
    0.25,
    0.5,
    0.5,
    0.75,
    1.0,
    0.0,
    -0.0,
    -0.5,
    1e-40,
    f32::MAX,
    f32::NAN,
    f32::INFINITY,
];

/// Corners around the tile. With equal depths the second one gives +0 or -0 as
/// it is stored, because its planes have negative zeros for slopes.
const AROUND: [[f32; 2]; 4] = [[-4.0, -4.0], [40.0, -4.0], [40.0, 40.0], [-4.0, 40.0]];
const TURNED: [[f32; 2]; 4] = [[-4.0, -4.0], [-4.0, 40.0], [40.0, 40.0], [40.0, -4.0]];

struct Scene {
    memory: Vec<u8>,
    end: u32,
}

impl Scene {
    fn put(&mut self, address: u32, word: u32) {
        let place = view32_to_view64(address) as usize;
        self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }

    /// Stores a triangle or a quad. Returns the word of its object.
    fn block(&mut self, words: [u32; 2], corners: &[[f32; 3]], colour: u32, shadow: bool) -> u32 {
        let start = self.end / 4;
        let mut block = vec![words[0], words[1], 0];
        for corner in corners {
            block.extend(corner.map(f32::to_bits));
            block.push(colour);
        }
        for word in block {
            self.put(self.end, word);
            self.end += 4;
        }
        let kind = if corners.len() == 4 { 5 << 29 } else { 4 << 29 };
        kind | u32::from(shadow) << 24 | 1 << 21 | start
    }

    /// Stores a random primitive that covers much of the tile or a part of it.
    fn primitive(&mut self, random: &mut Random, isp: u32) -> u32 {
        let corners = match random.below(8) {
            0..=2 => AROUND,
            3 | 4 => TURNED,
            _ => {
                [(); 4].map(|()| [(); 2].map(|()| random.pick(&[-9.0, 0.0, 7.5, 16.0, 30.0, 45.0])))
            }
        };
        let flat = random.pick(&DEPTHS);
        let slope = random.below(3) == 0;
        let mut corners = corners.map(|[x, y]| {
            let z = if slope {
                random.pick(&DEPTHS[..8])
            } else {
                flat
            };
            [x, y, z]
        });
        if random.below(16) == 0 {
            // A steep plane in the first row, which leaves the range.
            let top = random.pick(&[1.5e37, -1.5e37]);
            corners = [
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.5, 1.0, top],
                [32.0, 0.0, 0.0],
            ];
        }
        let count = if random.below(4) == 0 { 3 } else { 4 };
        // No fog, the alpha of the vertices, and any blending but with the
        // secondary buffer as the source.
        let tsp =
            random.below(64) << 26 | u32::from(random.below(8) == 0) << 24 | 2 << 22 | 1 << 20;
        let colour = random.below(1 << 16) << 16 | random.below(1 << 16);
        let shadow = random.below(2) == 0;
        self.block([isp, tsp], &corners[..count], colour, shadow)
    }

    /// Stores a list of `count` primitives. `isp` makes the first word of each.
    fn list(
        &mut self,
        random: &mut Random,
        place: u32,
        count: u32,
        isp: impl Fn(&mut Random) -> u32,
    ) -> u32 {
        let address = LISTS + 0x400 * place;
        for n in 0..count {
            let word = isp(random);
            let object = self.primitive(random, word);
            self.put(address + 4 * n, object);
        }
        self.put(address + 4 * count, 0xF000_0000);
        address
    }

    /// Two entries for one tile. The second one keeps the depth of the first
    /// one and with it the pixels that a punch-through polygon covers.
    fn new(random: &mut Random, many: u32) -> Self {
        let mut scene = Self {
            memory: vec![0; SIZE as usize],
            end: 0,
        };
        scene.block(
            [0, 1 << 29 | 2 << 22],
            &AROUND.map(|[x, y]| [x, y, 0.25]),
            0,
            false,
        );
        for entry in 0..2 {
            let control = [NO_FLUSH, LAST | KEEP_DEPTH][entry as usize];
            let sort = random.pick(&[0, 0, 0, PRE_SORT]);
            scene.put(REGIONS + 24 * entry, control | sort);
            for list in 0..5 {
                let count = match list {
                    0 | 1 | 3 => random.below(5),
                    _ => random.below(many),
                };
                let address = scene.list(random, 5 * entry + list, count, |random| {
                    // A compare mode and the write disable bit, or what a volume
                    // does, which is often more than one triangle.
                    let volume = list == 1 || list == 3;
                    let mode = random.below(if volume { 4 } else { 8 });
                    mode << 29 | random.below(2) << 26 | random.below(2) << 23
                });
                scene.put(REGIONS + 24 * entry + 4 + 4 * list, address);
            }
        }
        scene
    }
}

/// What has to be equal. A depth that is not a number is equal to itself here.
fn bits(pixel: &Pixel) -> (u32, Option<Tag>, bool, bool) {
    (pixel.depth.bits(), pixel.tag, pixel.inside, pixel.punched)
}

fn pixels(tile: &Tile) -> Vec<Pixel> {
    let places = (0..32).flat_map(|row| (0..32).map(move |column| [column, row]));
    places
        .map(|[column, row]| tile.pixel(column, row))
        .collect()
}

/// Draws an entry both ways and compares what each pass leaves behind.
fn compare(snapshot: &Snapshot<'_>, region: &RegionEntry, tile: &mut Tile, plain: &mut Plain<'_>) {
    let [
        opaque,
        opaque_volumes,
        translucent,
        translucent_volumes,
        punch_through,
    ] = region.lists;
    let same = |tile: &Tile, plain: &Plain<'_>, pass: &str| {
        for (place, (one, other)) in pixels(tile).iter().zip(&plain.pixels).enumerate() {
            assert_eq!(bits(one), bits(other), "{pass}, pixel {place}");
        }
    };
    tile.begin(snapshot, region);
    tile.opaque(snapshot, opaque);
    plain.pixels = pixels(tile);

    tile.punch_through(snapshot, punch_through);
    plain.punch_through(punch_through);
    same(tile, plain, "punch-through");

    tile.volumes(snapshot, opaque_volumes);
    let mut buffers = plain.buffers.clone();
    tile.shade(snapshot, &mut buffers);
    plain.pixels = pixels(tile);
    plain.buffers.clone_from(&buffers);

    if snapshot.pre_sorted(region) {
        tile.translucent_in_order(snapshot, translucent, &mut buffers);
        plain.in_order(translucent);
        same(tile, plain, "in order");
    } else {
        tile.translucent_sorted(snapshot, [translucent, translucent_volumes], &mut buffers);
        plain.sorted([translucent, translucent_volumes]);
    }
    for (place, (one, other)) in buffers.iter().zip(&plain.buffers).enumerate() {
        assert_eq!(one, other, "translucent, pixel {place}");
    }
}

#[test]
fn one_walk_gives_the_layers_of_many() {
    let mut random = Random(0x5EED_0002);
    // One canvas for all scenes: what is left in it has no effect.
    let mut canvas = Canvas::default();
    let mut seen = HashSet::new();
    let (mut deepest, mut equal, mut sorted) = (0, 0, [0, 0]);
    for scene in 0..60 {
        let memory = Scene::new(&mut random, [6, 14, 64][scene % 3]).memory;
        let depth = random.pick(&[0.25, 0.25, 0.0, -0.0, -1.0, f32::NEG_INFINITY, f32::NAN]);
        let snapshot = Snapshot {
            memory: &memory,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                region_base: REGIONS,
                // Entries of six words.
                param_config: 1 << 21,
                background_tag: 1 << 24,
                background_depth: depth.to_bits(),
                // Intensity volumes of one half.
                shadow_scale: 1 << 8 | 0x80,
                half_offset: 7,
                alpha_reference: random.pick(&[0, 0x80, 0xE0, 0xFF]),
                ..Registers::default()
            },
        };
        let mut tile = Tile::default();
        let mut plain = Plain {
            snapshot: &snapshot,
            pixels: Vec::new(),
            buffers: vec![Accumulators::default(); PIXELS],
            shader: None,
            deepest: 0,
        };
        for region in snapshot.regions() {
            compare(&snapshot, &region, &mut tile, &mut plain);
            sorted[usize::from(snapshot.pre_sorted(&region))] += 1;
            let mut known: Vec<Vec<Real>> = vec![Vec::new(); PIXELS];
            for (place, (depth, ..)) in walk(&snapshot, region.lists[2]) {
                equal += usize::from(known[place].contains(&depth));
                known[place].push(depth);
                seen.insert(match depth.bits() {
                    0 => "zero",
                    0x8000_0000 => "minus zero",
                    0x7F80_0000 => "infinity",
                    0xFF80_0000 => "minus infinity",
                    _ if depth.is_nan() => "not a number",
                    _ => "number",
                });
            }
        }
        let job = Series::for_snapshot(&snapshot).next_job(&snapshot).unwrap();
        canvas.begin(job);
        canvas.draw(&snapshot);
        let (_, buffers) = canvas.picture().unwrap();
        assert!(buffers == plain.buffers, "the canvas, scene {scene}");
        deepest = deepest.max(plain.deepest);
    }
    // The scenes have what they are for. A walk keeps eight layers.
    assert_eq!(seen.len(), 6, "{seen:?}");
    assert!(deepest > 3 * 8, "{deepest}");
    assert!(
        equal > 1000 && sorted[0] > 50 && sorted[1] > 10,
        "{equal} {sorted:?}"
    );
}
