// SPDX-License-Identifier: MPL-2.0
//! Punch-through, translucent and modifier volume lists, after §3.4.2, §3.4.3
//! and §3.4.5 of the system architecture document.

use top_pvr2::frame::render;
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

const REGIONS: u32 = 0x10_0000;
const LISTS: u32 = 0x11_0000;
const FRAME: u32 = 0x20_0000;
const NO_FOG: u32 = 2 << 22;
/// Source times one, destination times nothing.
const REPLACE: u32 = 1 << 29 | NO_FOG;
/// Source times one, destination times one.
const ADD: u32 = 1 << 29 | 1 << 26 | NO_FOG;
/// Blend by the alpha of the vertices.
const ALPHA: u32 = 4 << 29 | 5 << 26 | NO_FOG | 1 << 20;
const ALWAYS: u32 = 7 << 29;
const LESS: u32 = 1 << 29;
const SHADOW: u32 = 1 << 24;
const INSIDE_LAST: u32 = 1 << 29;
const OUTSIDE_LAST: u32 = 2 << 29;

const OPAQUE: usize = 0;
const OPAQUE_VOLUME: usize = 1;
const TRANSLUCENT: usize = 2;
const TRANSLUCENT_VOLUME: usize = 3;
const PUNCH_THROUGH: usize = 4;

/// One tile with a black background of depth 0.25.
struct Scene {
    memory: Vec<u8>,
    end: u32,
    lists: [Vec<u32>; 5],
    pre_sorted: bool,
}

impl Scene {
    fn new() -> Self {
        let mut scene = Self {
            memory: vec![0; SIZE as usize],
            end: 0,
            lists: [const { Vec::new() }; 5],
            pre_sorted: false,
        };
        // The first block is the background.
        scene.block(0, REPLACE, [0, 0, 32, 32], 0.25, 0);
        scene
    }

    fn put(&mut self, address: u32, word: u32) {
        let place = view32_to_view64(address) as usize;
        self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }

    /// Stores a rectangle. Returns the word of its object, with one colour per
    /// vertex.
    fn block(&mut self, isp: u32, tsp: u32, area: [u16; 4], z: f32, colour: u32) -> u32 {
        let start = self.end / 4;
        let [x0, y0, x1, y1] = area.map(f32::from);
        let mut words = vec![isp, tsp, 0];
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            words.extend([x, y, z].map(f32::to_bits));
            words.push(colour);
        }
        for word in words {
            self.put(self.end, word);
            self.end += 4;
        }
        0xA020_0000 | start
    }

    /// Adds a rectangle to a list.
    fn add(&mut self, list: usize, words: [u32; 2], area: [u16; 4], z: f32, colour: u32) {
        let object = self.block(words[0] & !SHADOW, words[1], area, z, colour);
        self.lists[list].push(object | words[0] & SHADOW);
    }

    /// Red, green and blue of the pixels of row 0 at these columns.
    fn row<const N: usize>(mut self, columns: [u32; N]) -> [u32; N] {
        let sort = if self.pre_sorted { 1 << 29 } else { 0 };
        self.put(REGIONS, 1 << 31 | sort);
        for (n, list) in (0..).zip(std::mem::take(&mut self.lists)) {
            let address = LISTS + 0x100 * n;
            self.put(REGIONS + 4 + 4 * n, address);
            for (place, word) in (address..).step_by(4).zip(&list) {
                self.put(place, *word);
            }
            let words = u32::try_from(list.len()).unwrap();
            self.put(address + 4 * words, 0xF000_0000);
        }
        let snapshot = Snapshot {
            memory: &self.memory,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                region_base: REGIONS,
                // Entries of six words.
                param_config: 1 << 21,
                background_tag: 1 << 24,
                background_depth: 0.25f32.to_bits(),
                // Intensity volumes of one half.
                shadow_scale: 1 << 8 | 0x80,
                half_offset: 7,
                alpha_reference: 0xFF,
                write_control: 5,
                write_start: [FRAME, 0],
                write_stride: 16,
                clip_x: 0x07FF_0000,
                clip_y: 0x03FF_0000,
                ..Registers::default()
            },
        };
        let mut output = self.memory.clone();
        render(&snapshot, &mut output);
        columns.map(|column| {
            let place = view32_to_view64(FRAME + 4 * column) as usize;
            u32::from_le_bytes(output[place..place + 4].try_into().unwrap())
        })
    }
}

const LEFT: [u16; 4] = [0, 0, 16, 32];
const RIGHT: [u16; 4] = [16, 0, 32, 32];
const ALL: [u16; 4] = [0, 0, 32, 32];

/// The shading stage prepares a primitive once for several rows when it can,
/// and there are more of them here than it keeps.
#[test]
fn many_narrow_primitives_keep_their_colours() {
    let colour = |column: u32| 0x0F_1020 + 0x01_0307 * column;
    for list in [OPAQUE, TRANSLUCENT] {
        let mut scene = Scene::new();
        for column in 0..32_u16 {
            let area = [column, 0, column + 1, 32];
            let colour = colour(u32::from(column));
            scene.add(list, [ALWAYS, REPLACE], area, 0.5, colour);
        }
        // A line of the picture has 32 pixels, so this is rows 0 and 1.
        let places: [u32; 64] = std::array::from_fn(|n| u32::try_from(n).unwrap());
        assert_eq!(
            scene.row(places),
            places.map(|place| colour(place % 32)),
            "list {list}"
        );
    }
}

#[test]
fn translucent_layers_go_from_back_to_front() {
    let mut scene = Scene::new();
    // The front one comes first in the list. Both have one half of alpha.
    scene.add(TRANSLUCENT, [0, ALPHA], ALL, 0.75, 0x8000_00FF);
    scene.add(TRANSLUCENT, [0, ALPHA], LEFT, 0.5, 0x80FF_0000);
    // Behind the background.
    scene.add(TRANSLUCENT, [0, REPLACE], ALL, 0.125, 0x00FF_FFFF);
    // Red 0x80 after the first layer, 0x3F after the second one.
    assert_eq!(scene.row([0, 20]), [0x3F_0080, 0x80]);
}

#[test]
fn equal_depths_follow_the_list() {
    let mut scene = Scene::new();
    scene.add(TRANSLUCENT, [0, REPLACE], ALL, 0.5, 0x00FF_0000);
    scene.add(TRANSLUCENT, [0, REPLACE], LEFT, 0.5, 0x0000_FF00);
    assert_eq!(scene.row([0, 20]), [0xFF00, 0xFF_0000]);

    // At the depth of an opaque polygon they are drawn, each of them once.
    let mut scene = Scene::new();
    scene.add(OPAQUE, [ALWAYS, REPLACE], ALL, 0.5, 0x0000_0010);
    scene.add(TRANSLUCENT, [0, ADD], ALL, 0.5, 0x0000_0100);
    scene.add(TRANSLUCENT, [0, ADD], LEFT, 0.5, 0x0000_0300);
    assert_eq!(scene.row([0, 20]), [0x410, 0x110]);
}

#[test]
fn pre_sorted_lists_use_the_compare_mode() {
    let mut scene = Scene::new();
    scene.pre_sorted = true;
    scene.add(TRANSLUCENT, [ALWAYS, ADD], ALL, 0.75, 0x0000_0001);
    // Farther than the first one, and drawn all the same.
    scene.add(TRANSLUCENT, [LESS, ADD], LEFT, 0.5, 0x0000_0100);
    // Not nearer than the second one, which changed the depth.
    scene.add(TRANSLUCENT, [LESS, ADD], ALL, 0.6, 0x0001_0000);
    // Volumes have no effect.
    scene.add(TRANSLUCENT_VOLUME, [INSIDE_LAST, 0], ALL, 1.0, 0);
    assert_eq!(scene.row([0, 20]), [0x0101, 0x1_0001]);
}

#[test]
fn punch_through_keeps_the_nearest_opaque_fragment() {
    let mut scene = Scene::new();
    scene.add(OPAQUE, [ALWAYS, REPLACE], ALL, 0.375, 0x0000_0011);
    // The nearest one is transparent on the left.
    scene.add(PUNCH_THROUGH, [0, ALPHA], LEFT, 0.75, 0x0000_FF00);
    scene.add(PUNCH_THROUGH, [0, ALPHA], RIGHT, 0.75, 0xFF00_FF00);
    scene.add(PUNCH_THROUGH, [0, ALPHA], ALL, 0.5, 0xFFFF_0000);
    // Hidden by the opaque polygon.
    scene.add(PUNCH_THROUGH, [0, ALPHA], ALL, 0.3, 0xFFFF_FFFF);
    // The same place as the visible fragment on the left: not drawn there.
    scene.add(TRANSLUCENT, [0, ADD], LEFT, 0.5, 0x0000_00FF);
    // In front of it.
    scene.add(TRANSLUCENT, [0, ADD], [0, 0, 4, 32], 0.625, 0x0000_0001);
    assert_eq!(scene.row([0, 8, 20]), [0xFF_0001, 0xFF_0000, 0xFF00]);

    // Without a fragment that passes the opaque polygon stays.
    let mut scene = Scene::new();
    scene.add(OPAQUE, [ALWAYS, REPLACE], ALL, 0.375, 0x0000_0011);
    scene.add(PUNCH_THROUGH, [0, ALPHA], ALL, 0.75, 0xFE00_FF00);
    assert_eq!(scene.row([0]), [0x11]);
}

#[test]
fn volumes_of_opaque_polygons() {
    let mut scene = Scene::new();
    let shaded = [ALWAYS | SHADOW, REPLACE];
    scene.add(OPAQUE, shaded, [0, 0, 24, 32], 0.5, 0x0000_0080);
    // This one ignores volumes.
    scene.add(OPAQUE, [ALWAYS, REPLACE], [24, 0, 32, 32], 0.5, 0x0000_0080);
    // A box around the polygon from column 8 on: front, then back.
    let volume = [8, 0, 32, 32];
    scene.add(OPAQUE_VOLUME, [0, 0], volume, 0.75, 0);
    scene.add(OPAQUE_VOLUME, [INSIDE_LAST, 0], volume, 0.375, 0);
    // A box that is completely in front has no effect.
    scene.add(OPAQUE_VOLUME, [0, 0], ALL, 0.875, 0);
    scene.add(OPAQUE_VOLUME, [INSIDE_LAST, 0], ALL, 0.75, 0);
    // Only what is also in here stays.
    scene.add(OPAQUE_VOLUME, [OUTSIDE_LAST, 0], [0, 0, 16, 32], 1.0, 0);
    assert_eq!(scene.row([4, 12, 20, 28]), [0x80, 0x40, 0x80, 0x80]);
}

#[test]
fn volumes_of_every_translucent_layer() {
    let mut scene = Scene::new();
    scene.add(TRANSLUCENT, [SHADOW, ADD], ALL, 0.5, 0x0000_0080);
    scene.add(TRANSLUCENT, [SHADOW, ADD], ALL, 0.75, 0x0000_8000);
    // In front of the farther layer only, and in front of both.
    scene.add(TRANSLUCENT_VOLUME, [INSIDE_LAST, 0], LEFT, 0.625, 0);
    scene.add(TRANSLUCENT_VOLUME, [INSIDE_LAST, 0], [8, 0, 16, 32], 1.0, 0);
    assert_eq!(scene.row([4, 12, 20]), [0x8040, 0x4040, 0x8080]);
}
