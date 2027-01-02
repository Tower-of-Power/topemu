// SPDX-License-Identifier: MPL-2.0
//! The reference of the sorted list and of the cell rows is a loop that
//! reads the whole list for each line and works out each dot on its own.

use super::*;
use crate::video::dma::Engine;
use alloc::vec;

struct Random(u64);

impl Random {
    fn next(&mut self, below: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 >> 33).unwrap() % below
    }

    fn index(&mut self, below: u32) -> usize {
        self.next(below) as usize
    }
}

fn blend(index: &mut u32, attr: u32, pen: u8) {
    let (pen, group) = (u32::from(pen), attr & 511);
    match (attr >> 9) & 3 {
        _ if pen == 0 => (),
        0 => *index = group * 256 + pen,
        1 => *index = group * 64 + pen,
        2 => *index |= ((pen & 1) << 15) | ((group & 1) << 16),
        _ => *index |= (pen & 15) << 13,
    }
}

/// What the reference met, so that the test cannot miss a case.
#[derive(Default)]
struct Seen {
    wrapped: usize,
    clipped: [usize; 2],
    flipped: usize,
    resized: usize,
    strips: usize,
}

impl Line<'_> {
    fn dot(&mut self, x: usize, attr: u32, code: usize, row: usize, column: usize) {
        let pen = self.scan.pens(self.chars, code, row)[column];
        blend(&mut self.scan.index[x], attr, pen);
    }

    fn objects_by_dot(&mut self, list: &[u8], offsets: &[u8; 32], sy: usize, seen: &mut Seen) {
        for group in list[..0x2000].chunks_exact(16) {
            let header = long(group, 0);
            if header >> 31 != 0 {
                break;
            }
            let count = ((header >> 16) & 511) as usize;
            let base = ((header & 0x7ff0) as usize) * 16;
            let position = long(group, 4) as usize;
            let flags = long(group, 8);
            let scroll = ((header >> 28) & 7) as usize * 4;
            let gx = ((position >> 16) & 1023) + usize::from(word(offsets, scroll) & 1023);
            let gy = (position & 1023) + usize::from(word(offsets, scroll + 2) & 1023);
            for child in list[base..].chunks_exact(16).take(count) {
                let size = long(child, 8) as usize;
                let pos = long(child, 4) as usize;
                let (columns, rows) = (size & 3, (size >> 2) & 3);
                let height = ((size >> 24) & 127) + 1;
                let width = ((size >> 16) & 127) + 1;
                let y = gy + (pos & 1023);
                if rows == 0 {
                    continue;
                }
                if columns == 0 {
                    let top = 1005_usize.wrapping_sub(y) & 1023;
                    if sy.wrapping_sub(top) & 1023 < height {
                        seen.strips += 1;
                        self.map_by_dot((size >> 4) & 3, sy);
                    }
                    continue;
                }
                let top = 1006_usize.wrapping_sub(y + height / 2) & 1023;
                let dy = sy.wrapping_sub(top) & 1023;
                if dy >= height {
                    continue;
                }
                let left = (gx + ((pos >> 16) & 1023) + 1).wrapping_sub(width / 2) & 1023;
                let mut attr = long(child, 0) ^ ((flags >> 16) & 0x1800);
                attr |= (flags >> 16) & 0x400;
                if flags & (1 << 30) != 0 {
                    attr = (attr & !0x200) | ((flags >> 16) & 0x200);
                }
                if flags & (1 << 29) != 0 {
                    attr = (attr & !0x1ff) | ((flags >> 16) & 0x1ff);
                }
                let (columns, rows) = (8 << columns, 8 << rows);
                let inside = |x: usize| (x * self.scale / 64).wrapping_sub(left) & 1023;
                seen.wrapped += usize::from(left + width > 1024);
                seen.clipped[0] += usize::from((1..width).contains(&inside(self.from)));
                seen.clipped[1] += usize::from((0..width - 1).contains(&inside(self.to - 1)));
                seen.flipped += usize::from(attr & 0x1800 == 0x1800);
                seen.resized += usize::from(width != columns);
                for x in self.from..self.to {
                    let dx = (x * self.scale / 64).wrapping_sub(left) & 1023;
                    if dx >= width {
                        continue;
                    }
                    let mut u = dx * columns / width;
                    let mut v = dy * rows / height;
                    if attr & 0x1000 != 0 {
                        u = columns - 1 - u;
                    }
                    if attr & 0x800 != 0 {
                        v = rows - 1 - v;
                    }
                    let tile = u / 16 * (rows / 16) + v / 16;
                    self.dot(x, attr, (attr >> 17) as usize + tile, v % 16, u % 16);
                }
            }
        }
    }

    fn map_by_dot(&mut self, layer: usize, y: usize) {
        let io = &self.io[0x20 + 16 * layer..];
        let flags = word(io, 6);
        if flags & 0x8000 == 0 {
            return;
        }
        let mut v = (y + usize::from(word(io, 2)) + 4) & 1023;
        if flags & 0x400 != 0 {
            v ^= 1023;
        }
        for x in self.from..self.to {
            let mut u = x * self.scale / 64 + usize::from(word(io, 0));
            if flags & 0x4000 != 0 {
                let line = usize::from(io[8] & 127) * 4096 + ((v + 16) & 1023) * 4;
                u += usize::from(word(self.sprite, line) & 1023);
            }
            if flags & 0x800 != 0 {
                u ^= 1023;
            }
            let cell = (((v / 16 + 1) & 63) * 64 + ((u / 16) & 63)) * 4;
            let attr = long(
                self.sprite,
                (usize::from(io[9] & 127) * 4096 + cell) & 0x7_ffff,
            );
            let column = (u % 16) ^ if attr & 0x1000 != 0 { 15 } else { 0 };
            let row = (v % 16) ^ if attr & 0x800 != 0 { 15 } else { 0 };
            self.dot(x, attr, (attr >> 17) as usize, row, column);
        }
    }
}

/// Attributes of one of a few cells, with any flip, blend and group.
fn attr(r: &mut Random) -> u32 {
    (r.next(8) << 17) | r.next(0x2000)
}

fn store(ram: &mut [u8], at: usize, value: u32) {
    ram[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// A list with overlapping objects and strips. Half of the objects keep
/// their size, and the last group runs over the end of the list.
fn list(r: &mut Random) -> Vec<u8> {
    let mut list = vec![0; 0x8_0000];
    for child in (0x2000..0x8_0000).step_by(16) {
        let shape = r.next(16);
        let width = if r.next(2) == 0 {
            r.next(128)
        } else {
            (8 << (shape & 3)) - 1
        };
        store(&mut list, child, attr(r));
        store(&mut list, child + 4, (r.next(1024) << 16) | r.next(1024));
        let size = (r.next(128) << 24) | (width << 16) | (r.next(4) << 4) | shape;
        store(&mut list, child + 8, size);
    }
    for group in 0..40 {
        let base = if group == 39 {
            0x7ff0
        } else {
            0x200 + 16 * r.next(0x7d0)
        };
        let count = if group % 8 == 7 { 0 } else { 1 + r.next(24) };
        store(
            &mut list,
            16 * group,
            (r.next(8) << 28) | (count << 16) | base,
        );
        let position = (r.next(1024) << 16) | r.next(1024);
        store(&mut list, 16 * group + 4, position);
        store(&mut list, 16 * group + 8, r.next(1 << 16) << 16);
    }
    store(&mut list, 16 * 40, 0x8000_0000);
    // Behind the end, so it must stay out of the picture.
    store(&mut list, 16 * 41, (20 << 16) | 0x200);
    list
}

#[test]
fn sorted_list_and_cell_rows_match_a_scan_for_each_dot() {
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let list = list(&mut r);
    let mut offsets = [0; 32];
    offsets.fill_with(|| r.next(256).to_le_bytes()[0]);
    let chars: Vec<u8> = (0..32 * CELL)
        .map(|_| [0, r.next(256).to_le_bytes()[0]][r.index(2)])
        .collect();
    let mut sprite = vec![0; 0x8_0000];
    for at in (0..sprite.len()).step_by(4) {
        store(&mut sprite, at, attr(&mut r));
    }
    let mut seen = Seen::default();
    let (mut scan, mut reference) = (Scan::new(), Scan::new());
    scan.sort(&list, &offsets);
    for sy in 0..1024 {
        let mut io = [0; 176];
        io.fill_with(|| r.next(256).to_le_bytes()[0]);
        let from = [0, r.index(400)][r.index(2)];
        let to = [WIDTH, WIDE_WIDTH, from + 1 + r.index(90)][r.index(3)].max(from + 1);
        let scale = [64, 64, 64, 0, 1, 32, 63, 65, 77, 127, 128][r.index(11)];
        for scan in [&mut scan, &mut reference] {
            scan.index.fill(5);
            scan.cells.fill(0);
        }
        let mut line = Line {
            io: &io,
            sprite: &sprite,
            chars: &chars,
            scan: &mut scan,
            from,
            to,
            scale,
        };
        line.objects(sy);
        let mut line = Line {
            scan: &mut reference,
            ..line
        };
        line.objects_by_dot(&list, &offsets, sy, &mut seen);
        let place = [sy, from, to, scale];
        assert_eq!(scan.index, reference.index, "{place:?}");
        assert_eq!(scan.cells, reference.cells, "{place:?}");
    }
    let Seen {
        wrapped,
        clipped: [left, right],
        flipped,
        resized,
        strips,
    } = seen;
    let least = [wrapped, left, right, flipped, resized, strips];
    assert!(least.iter().all(|&n| n > 100), "{least:?}");
}

#[test]
fn pen_step_matches_the_division_for_every_width() {
    for size in 1..4 {
        for width in 1..=128 {
            let mut child = [0; 16];
            store(&mut child, 8, ((width - 1) << 16) | 4 | size);
            let object = Object::new(&child, 0, 0, 0).unwrap();
            assert_eq!([object.width, object.columns], [width, 8 << size]);
            for dx in 0..width {
                let pen = (dx * object.step) >> 16;
                assert_eq!(pen, dx * object.columns / width, "{dx} of {width}");
            }
        }
    }
}

/// First dot of the only object.
fn first_lit(v: &mut Video) -> Option<usize> {
    v.compose(0, WIDTH, 0);
    v.scan.index[..WIDTH].iter().position(|&i| i != 0)
}

#[test]
fn sorted_list_follows_a_capture_and_the_start_of_a_run() {
    let mut v = Video::new();
    let child = |x: u32| {
        let mut list = vec![0; 0x210];
        store(&mut list, 0, 0x0001_0020);
        store(&mut list, 16, 0x8000_0000);
        store(&mut list, 0x200 + 4, (x << 16) | 998);
        store(&mut list, 0x200 + 8, 0x0f0f_0005);
        list
    };
    let capture = |v: &mut Video| {
        v.regs.dma = Engine::IDLE;
        for b in [9, 8] {
            v.write(0x040c_0083, b, 0, 1);
        }
    };
    assert!(v.chars.fill(0, CELL, 1));
    assert!(v.sprite.write(0, &child(27)));
    v.begin();
    assert_eq!(first_lit(&mut v), None);
    capture(&mut v);
    assert_eq!(first_lit(&mut v), Some(20));
    // The live list changes the picture only through the next capture.
    assert!(v.sprite.write(0, &child(57)));
    assert_eq!(first_lit(&mut v), Some(20));
    capture(&mut v);
    assert_eq!(first_lit(&mut v), Some(50));
    // A state load, a rewind and a debugger write go around the capture.
    assert!(v.captured.write(0, &child(87)));
    v.begin();
    assert_eq!(first_lit(&mut v), Some(80));
}
