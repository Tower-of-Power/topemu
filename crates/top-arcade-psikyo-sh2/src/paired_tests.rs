// SPDX-License-Identifier: MPL-2.0
//! The line renderer of the PS6807 against one that decides a dot at a time
//! from the rules of `paired`, and a few pictures worked out by hand.

use super::*;
use alloc::vec;

/// Tiles with something in them. The ROM has half of the last one.
const FITTED: u32 = 64;

struct Scene {
    chip: Paired,
    graphics: Vec<u8>,
    height: usize,
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, end: u32) -> u32 {
        (self.next() >> 8) % end
    }
}

/// Place of an object: column, line and its size in tiles.
fn place(x: i32, y: i32, across: u32, down: u32) -> u32 {
    let low = |value: i32| u32::from_ne_bytes(value.to_ne_bytes()) & 0x3ff;
    (down - 1) << 28 | low(y) << 16 | (across - 1) << 12 | low(x)
}

impl Scene {
    /// Black, without objects. Tile n has pen n everywhere.
    fn new(height: usize) -> Self {
        let mut graphics = vec![0; FITTED as usize * 256 - 128];
        for (tile, bytes) in (0u8..).zip(graphics.chunks_mut(256)) {
            bytes.fill(tile);
        }
        let mut scene = Self {
            chip: Paired::new(height),
            graphics,
            height,
        };
        for colour in 0..2048 {
            scene.set(0x4000 + colour * 4, colour * 0x10_0100);
        }
        scene.list(&[0xc000]);
        scene
    }

    fn set(&mut self, offset: u32, value: u32) {
        assert!(self.chip.write(offset, 4, value), "{offset:x}");
    }

    fn list(&mut self, entries: &[u32]) {
        for (at, &entry) in (0x2c04..).step_by(2).zip(entries) {
            assert!(self.chip.write(at, 2, entry));
        }
    }

    fn object(&mut self, number: u32, place: u32, look: u32) {
        self.set(number * 8, place);
        self.set(number * 8 + 4, look);
    }

    /// Colour of a dot of a head, found from the written memory alone.
    fn dot(&self, head: u32, x: i32, y: i32) -> u32 {
        let long = |offset| self.chip.read(offset, 4).unwrap();
        let turned = long(0x3fe8) >> if head == 0 { 31 } else { 23 } & 1 != 0;
        let height = i32::try_from(self.height).unwrap();
        let (x, y) = if turned {
            (319 - x, height - 1 - y)
        } else {
            (x, y)
        };
        let mut found = None;
        for at in (0x2c04..0x3800).step_by(2) {
            let entry = self.chip.read(at, 2).unwrap();
            if entry & 0x8000 == 0 && entry >> 13 & 1 == head {
                let number = entry & 0x3ff;
                let pen = self.pen(long(number * 8), long(number * 8 + 4), x, y);
                found = pen.or(found);
            }
            if entry & 0x4000 != 0 {
                break;
            }
        }
        let Some(colour) = found else {
            return long(0x3ff4 + head * 8) >> 8;
        };
        let rgb = long(0x4000 + colour % 2048 * 4);
        let dark = self.chip.read(0x3ff3 + head * 8, 1).unwrap().min(127);
        let part = |shift: u32| ((rgb >> shift) % 256 * (127 - dark) / 127) << (shift - 8);
        part(24) | part(16) | part(8)
    }

    fn pen(&self, place: u32, look: u32, x: i32, y: i32) -> Option<u32> {
        let coordinate = |field: u32| {
            let field = i32::try_from(field % 1024).unwrap();
            if field < 512 { field } else { field - 1024 }
        };
        let [across, down] = [place >> 12 & 15, place >> 28].map(|tiles| tiles + 1);
        let x = u32::try_from(x - coordinate(place)).ok()?;
        let y = u32::try_from(y - coordinate(place >> 16)).ok()?;
        if x >= across * 16 || y >= down * 16 {
            return None;
        }
        let x = if look & 1 << 30 == 0 {
            x
        } else {
            across * 16 - 1 - x
        };
        let y = if look & 1 << 31 == 0 {
            y
        } else {
            down * 16 - 1 - y
        };
        let tile = (look % 0x8_0000 + y / 16 * across + x / 16) % 0x8_0000;
        let at = (tile * 256 + y % 16 * 16 + x % 16) as usize;
        let pen = self.graphics.get(at).copied().unwrap_or(0);
        (pen != 0).then(|| (look >> 24 & 0x3f) * 32 + u32::from(pen))
    }

    /// Both pictures that the written memory asks for.
    fn expected(&self) -> Vec<u32> {
        let mut dots = Vec::new();
        for y in 0..i32::try_from(self.height).unwrap() {
            for head in 0..2 {
                dots.extend((0..320).map(|x| self.dot(head, x, y)));
            }
        }
        dots
    }

    fn shown(&self) -> Vec<u32> {
        let dot = |rgb: &[u8]| u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
        self.chip.frame().chunks_exact(3).map(dot).collect()
    }

    /// A field with the objects as they are now.
    fn field(&mut self) -> Vec<u32> {
        self.chip.capture(&self.graphics);
        self.chip.draw(&self.graphics, usize::MAX);
        self.shown()
    }

    /// Fill everything with noise that can be seen.
    fn scatter(&mut self, random: &mut Random) {
        for byte in &mut self.graphics {
            let pen = random.next().to_le_bytes()[1];
            *byte = if pen < 0x60 { 0 } else { pen };
        }
        for colour in 0..2048 {
            self.set(0x4000 + colour * 4, random.next());
        }
        for number in 0..40 {
            let x = i32::try_from(random.below(400)).unwrap() - 60;
            let y = i32::try_from(random.below(300)).unwrap() - 40;
            let size = [random.below(8) + 1, random.below(8) + 1];
            // Some tiles lie past the ROM, and some past the last number.
            let tile = (0x7_fff8 + random.below(FITTED + 16)) % 0x8_0000;
            let look = random.next() & 0xff00_0000 | tile;
            self.object(number, place(x, y, size[0], size[1]), look);
        }
        for at in 0..30 {
            let entry = random.below(40) | random.next() & 0x2000;
            let skip = if random.below(8) == 0 { 0x8000 } else { 0 };
            let end = if at == 29 { 0x4000 } else { 0 };
            assert!(self.chip.write(0x2c04 + at * 2, 2, entry | skip | end));
        }
        self.set(0x3fe8, random.next());
        for head in 0..2 {
            self.set(0x3ff0 + head * 8, random.below(0x90));
            self.set(0x3ff4 + head * 8, random.next());
        }
    }
}

#[test]
fn whole_fields_match_the_dot_oracle_at_both_heights() {
    let mut random = Random(0x1234_5678);
    for height in [224, 240] {
        for _ in 0..2 {
            let mut scene = Scene::new(height);
            scene.scatter(&mut random);
            let expected = scene.expected();
            assert!(scene.field() == expected, "{height}");
            let counters = scene.chip.counters();
            assert_eq!(counters.walks, 4 * height as u64, "the first is empty");
            assert!(counters.spans > 500 && counters.covered > 5_000);
        }
    }
}

#[test]
fn writes_between_two_dots_match_the_dot_oracle() {
    let mut random = Random(0x0bad_cafe);
    let mut scene = Scene::new(224);
    scene.scatter(&mut random);
    scene.chip.capture(&scene.graphics);
    let mut expected = vec![0; 224 * 640];
    let mut passed = 0;
    while passed < 224 * 320 {
        let next = (passed + 1 + random.below(9000) as usize).min(224 * 320);
        for dot in passed..next {
            let [x, y] = [dot % 320, dot / 320].map(|at| i32::try_from(at).unwrap());
            for head in 0..2 {
                let at = (dot / 320 * 2 + head as usize) * 320 + dot % 320;
                expected[at] = scene.dot(head, x, y);
            }
        }
        passed = next;
        // A colour, a turn, an attenuation or a fill changes there.
        let (offset, value) = match random.below(4) {
            0 => (0x4000 + random.below(2048) * 4, random.next()),
            1 => (0x3fe8, random.next()),
            2 => (0x3ff0 + random.below(2) * 8, random.below(0x80)),
            _ => (0x3ff4 + random.below(2) * 8, random.next()),
        };
        let changes = scene.chip.read(offset, 4) != Some(value);
        assert_eq!(scene.chip.shows(offset, 4, value), changes);
        scene.chip.flush(&scene.graphics, passed);
        scene.set(offset, value);
    }
    assert!(scene.shown() == expected, "a dot differs");
}

/// Colours of a line of each head at some columns.
fn at(shown: &[u32], line: usize, columns: [usize; 3]) -> [[u32; 3]; 2] {
    [0, 320].map(|head| columns.map(|x| shown[line * 640 + head + x]))
}

#[test]
fn both_heads_share_a_tile_and_a_colour_with_their_own_order_and_controls() {
    let mut scene = Scene::new(224);
    scene.set(0x4000 + 5 * 4, 0x7f40_ff00);
    scene.set(0x4000 + 6 * 4, 0x0000_ff00);
    scene.set(0x3ff4, 0x1122_3300);
    scene.set(0x3ffc, 0x4455_6600);
    scene.object(0, place(0, 0, 1, 1), 5);
    scene.object(1, place(8, 0, 1, 1), 6);
    // Head 0 has object 1 on top and head 1 has object 0 on top.
    scene.list(&[0x0000, 0x2001, 0x0001, 0x6000]);
    let both = scene.field();
    assert_eq!(
        at(&both, 0, [0, 12, 24]),
        [
            [0x7f_40ff, 0x00_00ff, 0x11_2233],
            [0x7f_40ff, 0x7f_40ff, 0x44_5566],
        ]
    );
    // Head 1 turns and fades alone. Its clear colour stays.
    scene.set(0x3fe8, 1 << 23);
    scene.set(0x3ff8, 0x40);
    let shown = scene.field();
    assert_eq!(
        at(&shown, 0, [0, 12, 24]),
        [[0x7f_40ff, 0x00_00ff, 0x11_2233], [0x44_5566; 3],]
    );
    assert_eq!(
        at(&shown, 223, [295, 307, 319])[1],
        [0x44_5566, 0x3f_1f7e, 0x3f_1f7e,]
    );
    // From 7F on nothing of an object is left.
    for dark in [0x7f, 0xff] {
        scene.set(0x3ff8, dark);
        assert_eq!(at(&scene.field(), 223, [295, 307, 319])[1][1..], [0, 0]);
    }
}

#[test]
fn a_last_entry_ends_both_heads_also_when_it_shows_nothing() {
    let mut scene = Scene::new(224);
    scene.object(0, place(0, 0, 1, 1), 5);
    let five = 5 * 0x1001;
    // Entry 1 ends the list: shown, skipped, or for the other head.
    for (end, first, second) in [
        (0x4000, five, 0),
        (0xc000, 0, 0),
        (0x6000, 0, five),
        (0xe000, 0, 0),
    ] {
        scene.list(&[0x8000, end, 0x0000, 0x2000]);
        let shown = scene.field();
        assert_eq!(at(&shown, 0, [0; 3]), [[first; 3], [second; 3]], "{end:x}");
    }
    // Without an end the list stops at its last halfword.
    scene.list(&[0x8000; 1534]);
    assert!(scene.chip.write(0x37fe, 2, 0x2000));
    assert_eq!(at(&scene.field(), 0, [0; 3]), [[0; 3], [five; 3]]);
    // The two halfwords before the list do nothing.
    scene.set(0x2c00, 0x4000_4000);
    assert_eq!(at(&scene.field(), 0, [0; 3]), [[0; 3], [five; 3]]);
}

#[test]
fn a_flip_turns_the_whole_rectangle_and_high_pens_wrap() {
    let mut scene = Scene::new(224);
    scene.list(&[0x4000]);
    // Two by two tiles with pens 4 to 7, partly left of the screen.
    for (flips, expected) in [
        (0, [[4, 5], [6, 7]]),
        (1 << 30, [[5, 4], [7, 6]]),
        (1 << 31, [[6, 7], [4, 5]]),
        (3 << 30, [[7, 6], [5, 4]]),
    ] {
        scene.object(0, place(-8, 200, 2, 2), flips | 4);
        let shown = scene.field();
        let corner = |line| {
            let [left, right, clear] = at(&shown, line, [7, 8, 24])[0];
            assert_eq!(clear, 0);
            [left, right].map(|colour| colour / 0x1001)
        };
        assert_eq!([corner(200), corner(216)], expected, "{flips:x}");
    }
    // Pen 40 of the last palette is colour 2016 + 40 - 2048.
    scene.object(0, place(0, 0, 1, 1), 0x3f00_0028);
    assert_eq!(at(&scene.field(), 0, [0; 3])[0], [8 * 0x1001; 3]);
}

#[test]
fn each_range_ends_where_its_memory_ends() {
    let mut chip = Paired::new(224);
    for (first, last) in [(0, 0x37fc), (0x3fe8, 0x3ffc), (0x4000, 0x5ffc)] {
        for offset in [first, last] {
            assert!(chip.write(offset, 4, offset + 1));
            assert_eq!(chip.read(offset, 4), Some(offset + 1));
            assert_eq!(chip.read(offset + 2, 2), Some((offset + 1) & 0xffff));
        }
    }
    for hole in [0x3800, 0x3fdc, 0x6000] {
        assert!(!chip.write(hole, 4, 1));
        assert_eq!(chip.read(hole, 1), None);
    }
}

#[test]
fn only_a_change_of_something_in_use_shows() {
    let chip = Paired::new(224);
    for (offset, shows) in [
        (0, false),
        (0x2c04, false),
        (0x3800, false),
        (0x3fe8, true),
        (0x3fec, false),
        (0x3ff0, true),
        (0x3ffc, true),
        (0x4000, true),
        (0x5ffc, true),
    ] {
        assert_eq!(chip.shows(offset, 4, 1), shows, "{offset:x}");
        assert!(!chip.shows(offset, 4, 0));
    }
}

#[test]
fn the_window_follows_its_page_and_ends_with_the_roms() {
    let mut chip = Paired::new(224);
    let mut graphics = vec![0; 2 * PAGE_LEN];
    graphics[PAGE_LEN + 2] = 0x5a;
    assert_eq!(chip.window(&graphics, 0x6002, 1), 0);
    for (page, value) in [(0xffff_e001, 0x5a), (2, 0), (0x1fff, 0)] {
        assert!(chip.write(0x3fec, 4, page));
        assert_eq!(chip.window(&graphics, 0x0300_6002, 1), value, "{page:x}");
    }
}

#[test]
fn objects_change_only_at_vertical_blank() {
    let mut scene = Scene::new(224);
    scene.object(0, place(0, 0, 1, 16), 5);
    scene.graphics.fill(5);
    scene.list(&[0x4000]);
    scene.field();
    scene.chip.capture(&scene.graphics);
    scene.chip.flush(&scene.graphics, 100 * 320);
    scene.list(&[0xc000]);
    scene.chip.draw(&scene.graphics, usize::MAX);
    assert_eq!(at(&scene.shown(), 223, [0; 3])[0], [5 * 0x1001; 3]);
    assert_eq!(at(&scene.field(), 0, [0; 3])[0], [0; 3]);
}
