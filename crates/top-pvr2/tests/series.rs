// SPDX-License-Identifier: MPL-2.0
//! Tiles as jobs: the picture must not depend on how many tiles are drawn at a
//! time, nor on their order (ADR-0068 §3.5).

use top_pvr2::frame::render;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::series::{Canvas, Series};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

const REGIONS: u32 = 0x10_0000;
const LISTS: u32 = 0x11_0000;
const FRAME: u32 = 0x20_0000;
const EMPTY: u32 = 1 << 31;
const LAST: u32 = 1 << 31;
const KEEP_Z: u32 = 1 << 30;
const NO_FLUSH: u32 = 1 << 28;

const NO_FOG: u32 = 2 << 22;
/// Source times one, destination times nothing.
const REPLACE: u32 = 1 << 29 | NO_FOG;
/// Source times one, destination times one.
const ADD: u32 = 1 << 29 | 1 << 26 | NO_FOG;
const TO_SECONDARY: u32 = 1 << 24;
const FROM_SECONDARY: u32 = 1 << 25;
const ALWAYS: u32 = 7 << 29;
const GREATER: u32 = 4 << 29;

/// A display list under construction.
struct Scene {
    memory: Vec<u8>,
    parameters: u32,
    lists: u32,
    regions: u32,
}

impl Scene {
    /// The background is `colour` at depth 0.25.
    fn new(colour: u32) -> Self {
        let mut scene = Self {
            memory: vec![0; SIZE as usize],
            parameters: 0,
            lists: LISTS,
            regions: REGIONS,
        };
        scene.block(0, REPLACE, [0, 0, 32, 32], 0.25, colour);
        scene
    }

    fn put(&mut self, address: u32, word: u32) {
        let place = view32_to_view64(address) as usize;
        self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }

    /// Stores a rectangle and returns the word of its object.
    fn block(&mut self, isp: u32, tsp: u32, area: [u16; 4], z: f32, colour: u32) -> u32 {
        let start = self.parameters / 4;
        let [x0, y0, x1, y1] = area.map(f32::from);
        let mut words = vec![isp, tsp, 0];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        for word in words {
            self.put(self.parameters, word);
            self.parameters += 4;
        }
        0xA020_0000 | start
    }

    /// Stores an object list and returns its address.
    fn list(&mut self, objects: &[u32]) -> u32 {
        let start = self.lists;
        for &word in objects.iter().chain([&0xF000_0000]) {
            self.put(self.lists, word);
            self.lists += 4;
        }
        start
    }

    /// Adds an entry of the region array with an opaque and a translucent list.
    fn region(&mut self, control: u32, [column, row]: [u32; 2], [opaque, translucent]: [u32; 2]) {
        let place = row << 8 | column << 2;
        for word in [control | place, opaque, EMPTY, translucent, EMPTY, EMPTY] {
            self.put(self.regions, word);
            self.regions += 4;
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            memory: &self.memory,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                region_base: REGIONS,
                param_config: 1 << 21,
                background_tag: 1 << 24,
                background_depth: 0.25f32.to_bits(),
                half_offset: 7,
                write_control: 5,
                write_start: [FRAME, 0],
                write_stride: 160,
                clip_x: 0x07FF_0000,
                clip_y: 0x03FF_0000,
                ..Registers::default()
            },
        }
    }

    /// The picture after a render.
    fn drawn(&self) -> Picture {
        let mut output = self.memory.clone();
        render(&self.snapshot(), &mut output);
        Picture(output)
    }
}

struct Picture(Vec<u8>);

impl Picture {
    fn pixel(&self, x: u32, y: u32) -> u32 {
        let place = view32_to_view64(FRAME + 1280 * y + 4 * x) as usize;
        u32::from_le_bytes(self.0[place..place + 4].try_into().unwrap())
    }
}

/// Numbers from a fixed seed.
struct Numbers(u32);

impl Numbers {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        (self.0 >> 16) % limit
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for n in (1..items.len()).rev() {
            let other = self.below(u32::try_from(n + 1).unwrap()) as usize;
            items.swap(n, other);
        }
    }
}

/// Five by four tiles. Some have two entries, one is drawn twice at different
/// times, and one is written out in the middle.
fn crowded() -> Scene {
    let mut scene = Scene::new(0x0010_2030);
    let mut numbers = Numbers(1);
    let mut tiles: Vec<[u32; 2]> = (0..20).map(|n| [n % 5, n / 5]).collect();
    tiles.push([2, 1]);
    for (n, tile) in (0..).zip(&tiles) {
        let mut lists = |scene: &mut Scene| {
            [(GREATER, REPLACE), (GREATER, ADD)].map(|(isp, tsp)| {
                let objects: Vec<u32> = (0..3)
                    .map(|_| {
                        let mut corner = |tile: u32| {
                            let first = u16::try_from(tile * 32 + numbers.below(24)).unwrap();
                            [first, first + 8 + u16::try_from(numbers.below(20)).unwrap()]
                        };
                        let ([x0, x1], [y0, y1]) = (corner(tile[0]), corner(tile[1]));
                        let z = [0.5, 0.75, 1.0, 1.5][numbers.below(4) as usize];
                        let colour = numbers.below(0x10000) << 8 | numbers.below(0x100);
                        let buffer = [0, 0, TO_SECONDARY, FROM_SECONDARY];
                        let tsp = tsp | buffer[numbers.below(4) as usize];
                        scene.block(isp, tsp, [x0, y0, x1, y1], z, colour)
                    })
                    .collect();
                scene.list(&objects)
            })
        };
        let first = lists(&mut scene);
        if n % 4 == 1 {
            let flush = if n == 5 { 0 } else { NO_FLUSH };
            scene.region(flush, *tile, first);
            let second = lists(&mut scene);
            scene.region(KEEP_Z, *tile, second);
        } else {
            scene.region(if n == 20 { LAST } else { 0 }, *tile, first);
        }
    }
    scene
}

#[test]
fn any_number_of_jobs_in_any_order() {
    let scene = crowded();
    let snapshot = scene.snapshot();
    let expected = scene.drawn();
    let colours: std::collections::BTreeSet<u32> = (0..80)
        .map(|n| expected.pixel(n % 10 * 16 + 8, n / 10 * 16 + 8))
        .collect();
    assert!(colours.len() > 20, "{}", colours.len());
    let mut numbers = Numbers(7);
    for jobs in [1, 2, 3, 16, 64] {
        let mut canvases = vec![Canvas::default(); jobs];
        let mut output = scene.memory.clone();
        let mut series = Series::new(&snapshot.registers);
        loop {
            let batch = series.deal(&snapshot, &mut canvases);
            if batch.is_empty() {
                break;
            }
            let mut order: Vec<&mut Canvas> = batch.iter_mut().collect();
            numbers.shuffle(&mut order);
            for canvas in order {
                canvas.draw(&snapshot);
            }
            series.collect(&snapshot, batch, &mut output);
        }
        assert!(output == expected.0, "{jobs} jobs");
    }
}

#[test]
fn type_a_filters_across_tiles_and_job_batches() {
    // Fig. 3-34. Two columns, each 480 source lines. Only the top left
    // tile is light. End the list with a tile that writes nothing.
    let mut scene = Scene::new(0x0010_1010);
    let block = scene.block(ALWAYS, REPLACE, [0, 0, 32, 32], 0.5, 0x0090_9090);
    let light = scene.list(&[block]);
    for x in 0..2 {
        for y in 0..15 {
            let list = if (x, y) == (0, 0) { light } else { EMPTY };
            scene.region(0, [x, y], [list, EMPTY]);
        }
    }
    scene.region(LAST | NO_FLUSH, [2, 0], [EMPTY; 2]);
    let mut snapshot = scene.snapshot();
    snapshot.registers.scaler = 0x0401;
    snapshot.registers.y_coeff = 0x8040;
    let mut expected = Picture(scene.memory.clone());
    render(&snapshot, &mut expected.0);
    // The filter changes 144,144,16,16 to 144,112,48,16. Interpolation
    // then advances an extra 1/1024 of a line per destination row.
    let blue = |y| expected.pixel(10, y) & 0xFF;
    assert_eq!([30, 31, 32, 33].map(blue), [143, 110, 47, 16]);
    for x in [10, 42] {
        assert_eq!(expected.pixel(x, 478), 0x0010_1010);
        assert_eq!(expected.pixel(x, 479), 0);
    }
    assert_eq!(expected.pixel(42, 0), 0x0010_1010);
    for jobs in [1, 2, 7, 31] {
        let mut canvases = vec![Canvas::default(); jobs];
        let mut output = scene.memory.clone();
        let mut series = Series::new(&snapshot.registers);
        loop {
            let batch = series.deal(&snapshot, &mut canvases);
            if batch.is_empty() {
                break;
            }
            for canvas in batch.iter_mut().rev() {
                canvas.draw(&snapshot);
            }
            series.collect(&snapshot, batch, &mut output);
        }
        assert!(output == expected.0, "{jobs} jobs");
    }
}

#[test]
fn jobs_on_threads() {
    let scene = crowded();
    let snapshot = scene.snapshot();
    let mut canvases = vec![Canvas::default(); 4];
    let mut output = scene.memory.clone();
    let mut series = Series::new(&snapshot.registers);
    loop {
        let batch = series.deal(&snapshot, &mut canvases);
        if batch.is_empty() {
            break;
        }
        std::thread::scope(|scope| {
            for canvas in &mut *batch {
                scope.spawn(move || canvas.draw(&snapshot));
            }
        });
        series.collect(&snapshot, batch, &mut output);
    }
    assert!(output == scene.drawn().0, "on threads");
}

/// The first entry fills the secondary buffer, the second one copies it to the
/// primary buffer.
fn copied(first: u32, second: u32, tiles: [[u32; 2]; 2]) -> u32 {
    let mut scene = Scene::new(0);
    let area = [0, 0, 64, 32];
    let fill = scene.block(ALWAYS, REPLACE | TO_SECONDARY, area, 0.5, 0x0012_3456);
    let copy = scene.block(ALWAYS, REPLACE | FROM_SECONDARY, area, 0.5, 0x00FF_FFFF);
    let [fill, copy] = [fill, copy].map(|object| scene.list(&[object]));
    scene.region(first, tiles[0], [EMPTY, fill]);
    scene.region(second | LAST, tiles[1], [EMPTY, copy]);
    let [x, y] = tiles[1].map(|tile| tile * 32 + 16);
    scene.drawn().pixel(x, y) & 0x00FF_FFFF
}

#[test]
fn buffers_stay_inside_a_tile() {
    let (one, two) = ([[0, 0]; 2], [[0, 0], [1, 0]]);
    // The entries belong together: not written out, or the depth is kept.
    assert_eq!(copied(NO_FLUSH, KEEP_Z, one), 0x0012_3456);
    assert_eq!(copied(NO_FLUSH, 0, one), 0x0012_3456);
    assert_eq!(copied(0, KEEP_Z, one), 0x0012_3456);
    assert_eq!(copied(NO_FLUSH, KEEP_Z, two), 0x0012_3456);
    // A new tile.
    assert_eq!(copied(0, 0, one), 0);
    assert_eq!(copied(0, 0, two), 0);
}
