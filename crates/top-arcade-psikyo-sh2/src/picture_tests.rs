// SPDX-License-Identifier: MPL-2.0
//! The line renderer against a renderer that decides one dot at a time from
//! the rules of `picture`, and a few pictures worked out by hand.

use crate::picture::{Picture, Source, VideoCounters, WIDTH};
use alloc::{vec, vec::Vec};
use top_state::{MemBlock, MemClass, MemId};

const HEIGHT: usize = 48;
const DOTS: usize = HEIGHT * WIDTH;

#[derive(Clone)]
struct Scene {
    banks: Vec<u8>,
    colours: Vec<u8>,
    zoom: Vec<u8>,
    control: Vec<u8>,
    captured: Vec<u8>,
    graphics: Vec<u8>,
}

fn put(block: &mut [u8], at: usize, value: u32) {
    block[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn empty_frame() -> MemBlock {
    let id = MemId {
        path: [3, 0, 0, 0],
        key: 6,
    };
    MemBlock::new(id, MemClass::Volatile, DOTS * 3)
}

fn dots(frame: &MemBlock) -> Vec<u32> {
    let dot = |rgb: &[u8]| u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
    frame.bytes().chunks_exact(3).map(dot).collect()
}

fn get(block: &[u8], at: usize) -> u32 {
    block
        .get(at..at + 4)
        .map_or(0, |bytes| u32::from_be_bytes(bytes.try_into().unwrap()))
}

impl Scene {
    /// Black, without layers, and with one object far outside. The
    /// components of colour n are the low byte of n.
    fn new() -> Self {
        let mut scene = Self {
            banks: vec![0; 0x1_0000],
            colours: vec![0; 0x5000],
            zoom: [4, 0].repeat(256),
            control: vec![0; 32],
            captured: vec![0; 0x4000],
            graphics: vec![0; 0x2_0000],
        };
        for (colour, value) in scene.colours.chunks_exact_mut(4).zip(0u32..) {
            put(colour, 0, (value & 0xff) * 0x0101_0100);
        }
        put(&mut scene.control, 0x1c, 0x0800_0000);
        // Overlay priority 7, classes 0 to 3 at 0, 2, 4 and 6.
        put(&mut scene.control, 8, 0x0246_0007);
        scene.list(&[0]);
        scene.object(0, [0x200, 0x200], 0, 0);
        scene
    }

    fn source(&self) -> Source<'_> {
        Source {
            banks: &self.banks,
            colours: &self.colours,
            zoom: &self.zoom,
            control: &self.control,
            captured: &self.captured,
            graphics: &self.graphics,
        }
    }

    fn list(&mut self, entries: &[u16]) {
        let last = entries.len() - 1;
        for (place, entry) in entries.iter().enumerate() {
            let entry = entry | if place == last { 0x4000 } else { 0 };
            let at = 0x3800 + place * 2;
            self.captured[at..at + 2].copy_from_slice(&entry.to_be_bytes());
        }
    }

    fn object(&mut self, number: usize, [x, y]: [u32; 2], shape: u32, tile: u32) {
        let at = number * 16;
        put(&mut self.captured, at, (y & 0x3ff) << 16 | x & 0x3ff);
        put(&mut self.captured, at + 4, shape);
        put(&mut self.captured, at + 8, tile);
    }

    /// A tile of 16 colours with one pen everywhere.
    fn flat(&mut self, tile: usize, pen: u8) {
        self.graphics[tile * 128..tile * 128 + 128].fill(pen << 4 | pen);
    }

    fn draw(&self) -> (Vec<u32>, VideoCounters) {
        let mut picture = Picture::new(HEIGHT);
        let mut frame = empty_frame();
        picture.draw(&self.source(), DOTS, &mut frame);
        (dots(&frame), picture.counters)
    }
}

fn blend(below: u32, above: u32, weight: u32) -> u32 {
    let part = |shift: u32| {
        let of = |colour: u32| colour >> shift & 0xff;
        ((of(above) * weight + of(below) * (256 - weight)) / 256) << shift
    };
    part(16) | part(8) | part(0)
}

/// Weight of a source with this opacity byte.
fn cover(opacity: u32, pen: u32) -> u32 {
    let level = match (opacity & 0x80 != 0, pen) {
        (true, 0..0xc0) => 0,
        (true, _) => pen - 0xc0,
        _ => opacity & 0x3f,
    };
    let eight_bits = (63 - level) * 4 + (63 - level) / 16;
    if eight_bits == 255 { 256 } else { eight_bits }
}

fn pen(scene: &Scene, tile: u32, deep: bool, x: u32, y: u32) -> u32 {
    let tile = (tile % 0x8_0000) as usize;
    let dot = (y * 16 + x) as usize;
    let byte = |at: usize| scene.graphics.get(at).map_or(0, |&byte| u32::from(byte));
    match (deep, dot % 2) {
        (true, _) => byte(tile * 256 + dot),
        (false, 0) => byte(tile * 128 + dot / 2) / 16,
        (false, _) => byte(tile * 128 + dot / 2) % 16,
    }
}

/// Pen and first colour of an object at a dot of the screen.
fn object_at(scene: &Scene, at: usize, x: i32, y: i32) -> Option<(u32, u32)> {
    let [place, shape, tile] = [0, 4, 8].map(|long| get(&scene.captured, at + long));
    let side = |place: u32, shape: u32, dot: i32| {
        let origin = i32::try_from(place % 1024).unwrap();
        let origin = if origin > 511 { origin - 1024 } else { origin };
        let index = (shape % 256) as usize * 2;
        let step = u32::from(scene.zoom[index]) * 256 + u32::from(scene.zoom[index + 1]);
        let tiles = shape / 256 % 16 + 1;
        if step == 0 {
            return None;
        }
        // Twice the size, to round without a fraction.
        let size = (2 * (tiles * 16 * (1 << 20) / step) + 1024) / 2048;
        let inside = u32::try_from(dot - origin).ok().filter(|&dot| dot < size)?;
        let inside = if shape & 0x8000 == 0 {
            inside
        } else {
            size - 1 - inside
        };
        Some((inside * step / 1024, tiles))
    };
    let (x, across) = side(place, shape, x)?;
    let (y, _) = side(place >> 16, shape >> 16, y)?;
    let number = tile % 0x8_0000 + y / 16 * across + x / 16;
    let pen = pen(scene, number, tile & 0x80_0000 != 0, x % 16, y % 16);
    (pen != 0).then_some((pen, (tile >> 24) * 16))
}

/// Colour that a layer puts on a dot, its weight and its priority.
fn layer_at(scene: &Scene, layer: usize, x: u32, y: u32) -> Option<(u32, u32, u32)> {
    let mode = get(&scene.control, 0x1c) >> (12 - layer * 4);
    let select = scene.control[0x18 + layer];
    let bank = usize::from(select % 128);
    if mode & 8 == 0 || bank > 31 {
        return None;
    }
    let slot = if select < 128 {
        252 + layer
    } else {
        y as usize
    };
    let scroll = get(&scene.banks, bank * 2048 + slot * 4);
    let look = get(&scene.banks, bank * 2048 + 1024 + slot * 4);
    let (priority, zoom, opacity, map) =
        (look >> 24, look >> 16 & 255, look >> 8 & 255, look & 255);
    if !(10..32).contains(&map) {
        return None;
    }
    let height = if mode & 1 == 0 { 256 } else { 512 };
    let source_y = (y + 512 - (scroll >> 16) % 512) % height;
    let source_x = (x * (65536 / (64 + zoom)) / 1024 + 512 - scroll % 512) % 512;
    let bank = (map + source_y / 256) % 32;
    let cell = source_y % 256 / 16 * 32 + source_x / 16;
    let entry = get(&scene.banks, (bank * 2048 + cell * 4) as usize);
    let pen = pen(scene, entry, mode & 4 != 0, source_x % 16, source_y % 16);
    (pen != 0).then(|| {
        let colour = ((entry >> 24) * 16 + pen) % 4096;
        (colour, cover(opacity, pen), priority)
    })
}

/// One dot from the start.
fn dot(scene: &Scene, at: usize) -> u32 {
    let [x, y] = [at % WIDTH, at / WIDTH].map(|part| u32::try_from(part).unwrap());
    let colour = |number: u32| get(&scene.colours, number as usize * 4) >> 8;
    let fill = get(&scene.control, 0x1c) >> 24;
    let edge = |half: usize| {
        (fill < 32).then(|| get(&scene.banks, fill as usize * 2048 + half + y as usize * 4))
    };
    let mut result = edge(0).map_or(0, |fill| fill >> 8);
    let mut holder = 0;
    for priority in 0..8 {
        for place in 0..1024 {
            let list = get(&scene.captured, 0x3800 + place / 2 * 4);
            let entry = if place % 2 == 0 {
                list >> 16
            } else {
                list & 0xffff
            };
            let at = (entry % 1024) as usize * 16;
            let class = get(&scene.captured, at + 4) >> 12 & 3;
            let level = get(&scene.control, 8) >> (28 - class * 4) & 15;
            if level == priority && place >= holder {
                let [x, y] = [x, y].map(|place| i32::try_from(place).unwrap());
                if let Some((pen, palette)) = object_at(scene, at, x, y) {
                    holder = place;
                    let opacity = get(&scene.captured, at + 8) >> 20 & 7;
                    let opacity = scene.control[opacity as usize].into();
                    result = blend(result, colour(palette + pen), cover(opacity, pen));
                }
            }
            if entry & 0x4000 != 0 {
                break;
            }
        }
        for layer in 0..4 {
            if let Some((number, weight, level)) = layer_at(scene, layer, x, y)
                && level == priority
            {
                result = blend(result, colour(number), weight);
            }
        }
        if get(&scene.control, 8) & 15 == priority
            && let Some(overlay) = edge(1024)
        {
            let weight = match overlay & 255 {
                128.. => 256,
                part => part * 2,
            };
            result = blend(result, overlay >> 8, weight);
        }
    }
    result
}

fn compare(scene: &Scene) -> (Vec<u32>, VideoCounters) {
    let (dots, counters) = scene.draw();
    for (at, &found) in dots.iter().enumerate() {
        let expected = dot(scene, at);
        assert_eq!(found, expected, "dot {} of line {}", at % WIDTH, at / WIDTH);
    }
    assert_eq!(counters.walks, HEIGHT as u64);
    (dots, counters)
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        self.next() as usize % end
    }

    fn opacity(&mut self) -> u32 {
        [0, 0x80, 63, self.next() & 0xff][self.below(4)]
    }

    /// Half the values are 0.
    fn sometimes(&mut self, mask: u32) -> u32 {
        if self.below(2) == 0 {
            0
        } else {
            self.next() & mask
        }
    }

    /// Priority, zoom, opacity and map of a line. As a tile entry it mostly
    /// stays inside the graphics of `scene`.
    fn look(&mut self) -> u32 {
        let map = 10 + self.next() % 23;
        (self.next() % 9) << 24 | self.sometimes(0xff) << 16 | self.opacity() << 8 | map
    }

    fn scene(&mut self, objects: usize) -> Scene {
        let mut scene = Scene::new();
        for at in (0..0x1_0000).step_by(4) {
            let value = match at & 0x400 {
                // Scrolls, colours of a fill and tiles.
                0 => self.next() & 0xff00_03ff | self.sometimes(0x01ff_0000),
                _ => self.look(),
            };
            put(&mut scene.banks, at, value);
        }
        for byte in &mut scene.graphics {
            *byte = match self.below(4) {
                0 => 0,
                1 => 0xff,
                _ => self.next().to_le_bytes()[0],
            };
        }
        for at in (0..0x5000).step_by(4) {
            put(&mut scene.colours, at, self.next());
        }
        for index in 0..256 {
            let step = [0x400, 0x200, 0, 0x100 + self.next() % 0x800][self.below(4)];
            scene.zoom[index * 2..][..2].copy_from_slice(&step.to_be_bytes()[2..]);
        }
        for offset in [0, 4] {
            let opacities = [0; 4].map(|_: u8| self.opacity().to_le_bytes()[0]);
            put(&mut scene.control, offset, u32::from_be_bytes(opacities));
        }
        put(&mut scene.control, 8, self.next() & 0x7777_0007);
        put(&mut scene.control, 0x18, self.next() & 0x9f9f_9f9f);
        put(&mut scene.control, 0x1c, 0x0800_8888 | self.next() & 0x5555);
        let mut list = Vec::new();
        for number in 0..objects {
            let place = [self.next() % 360 + 1004, self.next() % 80 + 1000];
            let shape = self.next() & 0xb3ff_b3ff;
            self.sized(&mut scene, number, place, shape);
            list.push(u16::try_from(self.below(objects)).unwrap());
        }
        scene.list(&list);
        scene
    }

    fn sized(&mut self, scene: &mut Scene, number: usize, place: [u32; 2], shape: u32) {
        let tile = self.next() & 0xfff0_03ff;
        scene.object(number, place, shape, tile);
    }
}

#[test]
fn whole_fields_match_the_dot_oracle() {
    for seed in [1, 0x1234_5678, 0xdead_beef] {
        let (_, counters) = compare(&Random(seed).scene(24));
        assert_eq!((counters.lists, counters.flushes), (1, 0));
        assert!(counters.spans > 100 && counters.rows > 50, "{counters:?}");
        assert!(counters.covered > DOTS as u64, "{counters:?}");
    }
}

#[test]
fn writes_between_two_dots_match_the_dot_oracle() {
    let mut random = Random(0x0bad_cafe);
    let mut scene = random.scene(12);
    let mut picture = Picture::new(HEIGHT);
    let mut frame = empty_frame();
    let mut expected = Vec::new();
    while expected.len() < DOTS {
        // Several writes can fall on one line, or none on many.
        let wait = [1, 40, 700][random.below(3)];
        let passed = (expected.len() + random.below(wait)).min(DOTS);
        expected.extend((expected.len()..passed).map(|at| dot(&scene, at)));
        picture.flush(&scene.source(), passed, &mut frame);
        match random.below(6) {
            0 => {
                let at = random.below(0x1400) * 4;
                put(&mut scene.colours, at, random.next());
            }
            1 => {
                let at = random.below(256) * 2;
                let step = (0x200 + random.next() % 0x400).to_be_bytes();
                scene.zoom[at..at + 2].copy_from_slice(&step[2..]);
                picture.resort();
            }
            2 => put(&mut scene.control, 8, random.next() & 0x7777_0007),
            3 => scene.control[random.below(8)] = random.opacity().to_le_bytes()[0],
            4 => scene.control[0x18 + random.below(4)] ^= 0x81,
            _ => {
                let at = random.below(0x4000) * 4;
                put(&mut scene.banks, at, random.look());
            }
        }
        // A cut of the caller asks for the picture and changes nothing.
        picture.draw(&scene.source(), passed, &mut frame);
        if random.below(8) == 0 {
            // Another renderer goes on from the memories alone.
            picture = Picture::new(HEIGHT);
            picture.resume(passed);
        }
    }
    for (at, (found, expected)) in dots(&frame).iter().zip(&expected).enumerate() {
        assert_eq!(found, expected, "dot {} of line {}", at % WIDTH, at / WIDTH);
    }
}

#[test]
fn a_reflection_turns_the_whole_rectangle() {
    let mut scene = Scene::new();
    for tile in 0..4 {
        scene.flat(tile, 1 + u8::try_from(tile).unwrap());
    }
    // 2 x 2 tiles, half of them left of the screen and above it.
    let size = 0x0100_0100;
    for (reflect, corner) in [(0, 4), (0x8000, 3), (0x8000_0000, 2), (0x8000_8000, 1)] {
        scene.object(
            0,
            [0u32.wrapping_sub(16), 0u32.wrapping_sub(16)],
            size | reflect,
            0,
        );
        let (dots, _) = compare(&scene);
        assert_eq!(dots[15 * WIDTH + 15], corner * 0x01_0101);
        assert_eq!([dots[16], dots[16 * WIDTH]], [0, 0]);
    }
    // The right edge cuts the second column.
    scene.object(0, [304, 0], size, 0);
    let (dots, _) = compare(&scene);
    assert_eq!(
        [dots[303], dots[304], dots[319], dots[320]],
        [0, 0x01_0101, 0x01_0101, 0]
    );
}

#[test]
fn a_step_sets_the_size_and_the_phase() {
    let mut scene = Scene::new();
    // Column n of tile 0 holds pen n.
    for row in scene.graphics[..128].chunks_exact_mut(8) {
        row.copy_from_slice(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
    }
    let mut across = |step: u32, shape: u32| {
        scene.zoom[2..4].copy_from_slice(&step.to_be_bytes()[2..]);
        scene.object(0, [0, 0], shape, 0);
        let (dots, _) = compare(&scene);
        dots[..40].iter().map(|dot| dot & 0xff).collect::<Vec<_>>()
    };
    let doubled = across(0x200, 1);
    assert_eq!(doubled[..8], [0, 0, 1, 1, 2, 2, 3, 3]);
    assert_eq!(doubled[30..34], [15, 15, 0, 0]);
    // 16 / 1.5 is 10.67 dots, which rounds to 11.
    assert_eq!(
        across(0x600, 1)[..12],
        [0, 1, 3, 4, 6, 7, 9, 10, 12, 13, 15, 0]
    );
    // Reflected, the same dots in the other order.
    assert_eq!(
        across(0x600, 0x8001)[..12],
        [15, 13, 12, 10, 9, 7, 6, 4, 3, 1, 0, 0]
    );
    assert_eq!(across(0, 1), [0; 40]);
}

#[test]
fn the_list_position_wins_over_the_priority_between_objects() {
    let mut scene = Scene::new();
    scene.flat(0, 1);
    scene.flat(1, 2);
    // Object 1 has the higher priority, object 2 the lower one.
    scene.object(1, [0, 0], 0x3000, 0);
    scene.object(2, [8, 0], 0, 1);
    for (list, overlap) in [([1, 2], 0x02_0202), ([2, 1], 0x01_0101)] {
        scene.list(&list);
        let (dots, _) = compare(&scene);
        assert_eq!(
            [dots[7], dots[8], dots[16]],
            [0x01_0101, overlap, 0x02_0202]
        );
    }
}

#[test]
fn a_tie_goes_to_the_higher_layer_and_then_to_the_overlay() {
    let mut scene = Scene::new();
    for tile in 0..4 {
        scene.flat(tile, 1 + u8::try_from(tile).unwrap());
    }
    // Object, two layers and overlay, all at priority 2.
    scene.object(0, [0, 0], 0x1000, 0);
    put(&mut scene.control, 8, 0x0246_0002);
    put(&mut scene.control, 0x18, 0x0a0a_0000);
    for (layer, map, tile) in [(0, 12, 1), (1, 14, 2)] {
        put(
            &mut scene.banks,
            0x5000 + 0x7f0 + layer * 4,
            0x0200_0000 + u32::try_from(map).unwrap(),
        );
        for cell in 0..512 {
            put(&mut scene.banks, map * 0x800 + cell * 4, tile);
        }
    }
    for (enabled, top) in [(0, 1), (0x8000, 2), (0x8800, 3), (0x0800, 3)] {
        put(&mut scene.control, 0x1c, 0x0800_0000 | enabled);
        assert_eq!(compare(&scene).0[0], top * 0x01_0101);
    }
    // Line 0 is half covered, line 1 replaced and line 2 left alone.
    for (line, value) in [(0, 0xff00_0040), (1, 0x1234_5680), (2, 0xffff_ff00)] {
        put(&mut scene.banks, 0x4400 + line * 4, value);
    }
    let (dots, _) = compare(&scene);
    let lines = [dots[0], dots[WIDTH], dots[2 * WIDTH]];
    assert_eq!(lines, [0x81_0101, 0x12_3456, 0x03_0303]);
}

#[test]
fn opacity_ends_at_solid_and_at_nothing() {
    let mut scene = Scene::new();
    for (tile, pen) in [0x01, 0xbf, 0xc0, 0xff].into_iter().enumerate() {
        scene.graphics[tile * 256..][..256].fill(pen);
    }
    for line in 0..HEIGHT {
        put(&mut scene.banks, 0x4000 + line * 4, 0x0000_ff00);
    }
    for number in 0..0x1400 {
        put(&mut scene.colours, number * 4, 0xff00_0000);
    }
    // Four tiles with eight-bit pixels.
    scene.object(0, [0, 0], 0x0300, 0x80_0000);
    for (opacity, colours) in [
        (0, [0xff_0000; 4]),
        (63, [0x00_00ff; 4]),
        // 31 leaves 32 of 63, which is 130 of 256.
        (31, [0x81_007d; 4]),
        (0x80, [0xff_0000, 0xff_0000, 0xff_0000, 0x00_00ff]),
    ] {
        scene.control[0] = opacity;
        let (dots, _) = compare(&scene);
        assert_eq!([0, 16, 32, 48].map(|x| dots[x]), colours, "{opacity:#x}");
    }
}

#[test]
fn a_list_without_an_end_stops_after_1024_entries() {
    let mut scene = Scene::new();
    scene.flat(0, 1);
    scene.captured[0x3800..].fill(0);
    scene.object(0, [0, 0], 0, 0);
    let (dots, counters) = scene.draw();
    assert_eq!([dots[15], dots[16]], [0x01_0101, 0]);
    assert_eq!((counters.lists, counters.walks), (1, HEIGHT as u64));
    assert_eq!(counters.spans, 1024 * 16);
}
