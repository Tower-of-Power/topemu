// SPDX-License-Identifier: MPL-2.0
//! One composition per dot is the reference of the line renderer. Change
//! the state between dots and compare each dot with the picture.

use super::*;
use crate::flash::Storage;
use alloc::{vec, vec::Vec};

/// The picture at one dot from the live state, without any cached work.
impl Video {
    fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let scale = |i| usize::from(word(&self.regs.io, i).min(128));
        let sx = x * scale(0x6e) / 64;
        let sy = y * scale(0x7e) / 64;
        let mut index = 0;
        let list = self.captured.bytes();
        for group in list[..0x2000].chunks_exact(16) {
            let header = long(group, 0);
            if header >> 31 != 0 {
                break;
            }
            let count = ((header >> 16) & 511) as usize;
            if count == 0 {
                continue;
            }
            let base = ((header & 0x7ff0) as usize) * 16;
            let position = long(group, 4);
            let flags = long(group, 8);
            let scroll = ((header >> 28) & 7) as usize * 4;
            let gx = ((position >> 16) & 1023) as usize
                + usize::from(word(&self.regs.offsets, scroll) & 1023);
            let gy = (position & 1023) as usize
                + usize::from(word(&self.regs.offsets, scroll + 2) & 1023);
            for child in list[base..].chunks_exact(16).take(count) {
                let size = long(child, 8) as usize;
                let rows = (size >> 2) & 3;
                if rows == 0 {
                    continue;
                }
                let pos = long(child, 4) as usize;
                let height = ((size >> 24) & 127) + 1;
                let cy = pos & 1023;
                let columns = size & 3;
                if columns == 0 {
                    let top = 1005_usize.wrapping_sub(cy + gy) & 1023;
                    if sy.wrapping_sub(top) & 1023 < height {
                        self.map((size >> 4) & 3, sx, sy, &mut index);
                    }
                    continue;
                }
                let width = ((size >> 16) & 127) + 1;
                let left = (gx + ((pos >> 16) & 1023) + 1).wrapping_sub(width / 2) & 1023;
                let top = 1006_usize.wrapping_sub(gy + cy + height / 2) & 1023;
                let dx = sx.wrapping_sub(left) & 1023;
                let dy = sy.wrapping_sub(top) & 1023;
                if dx >= width || dy >= height {
                    continue;
                }
                let mut attr = long(child, 0) ^ ((flags >> 16) & 0x1800);
                attr |= (flags >> 16) & 0x400;
                for (enable, mask) in [(30, 0x200), (29, 0x1ff)] {
                    if flags & (1 << enable) != 0 {
                        attr = (attr & !mask) | ((flags >> 16) & mask);
                    }
                }
                let nx = 8 << columns;
                let ny = 8 << rows;
                let mut u = dx * nx / width;
                let mut v = dy * ny / height;
                if attr & 0x1000 != 0 {
                    u = nx - 1 - u;
                }
                if attr & 0x800 != 0 {
                    v = ny - 1 - v;
                }
                let tile = (u / 16) * (ny / 16) + v / 16;
                self.paint(attr & !0x1800, tile, u, v, &mut index);
            }
        }
        let index = self.overlay(x, y).unwrap_or(index);
        let colour = word(self.palette.bytes(), index * 2);
        [0, 5, 10].map(|shift| (((colour >> shift) & 31) << 3).to_le_bytes()[0])
    }

    fn map(&self, layer: usize, x: usize, y: usize, index: &mut usize) {
        let io = &self.regs.io[0x20 + 16 * layer..];
        let flags = word(io, 6);
        if flags & 0x8000 == 0 {
            return;
        }
        let mut v = (y + usize::from(word(io, 2)) + 4) & 1023;
        let mut u = x + usize::from(word(io, 0));
        if flags & 0x400 != 0 {
            v ^= 1023;
        }
        let ram = self.sprite.bytes();
        if flags & 0x4000 != 0 {
            let line = usize::from(io[8] & 127) * 4096 + ((v + 16) & 1023) * 4;
            u += usize::from(word(ram, line) & 1023);
        }
        if flags & 0x800 != 0 {
            u ^= 1023;
        }
        let cell = (((v / 16 + 1) & 63) * 64 + ((u / 16) & 63)) * 4;
        let offset = (usize::from(io[9] & 127) * 4096 + cell) & 0x7_ffff;
        self.paint(long(ram, offset), 0, u, v, index);
    }

    fn paint(&self, attr: u32, tile: usize, u: usize, v: usize, index: &mut usize) {
        let code = ((attr >> 17) as usize + tile) & 0x7fff;
        let x = (u & 15) ^ if attr & 0x1000 != 0 { 15 } else { 0 };
        let y = (v & 15) ^ if attr & 0x800 != 0 { 15 } else { 0 };
        let pen = usize::from(self.chars.bytes()[code * 256 + y * 16 + x]);
        if pen == 0 {
            return;
        }
        let group = (attr & 511) as usize;
        let narrow = attr & 512 != 0;
        if attr & 1024 == 0 {
            *index = group * if narrow { 64 } else { 256 } + pen;
        } else if narrow {
            *index |= (pen & 15) << 13;
        } else {
            *index |= ((pen & 1) << 15) | ((group & 1) << 16);
        }
    }

    fn overlay(&self, x: usize, y: usize) -> Option<usize> {
        let io = &self.regs.ss;
        let ram = self.ss.bytes();
        let le = |i| usize::from(u16::from_le_bytes([ram[i], ram[i + 1]]));
        let scroll = |i| usize::from(u16::from_le_bytes([io[i], io[i + 1]]));
        let y = (y + usize::from(self.regs.vertical[0]) + scroll(0x10) + 3) & 511;
        let shift = le(0x2000 + ((y + 511) & 511) * 2);
        let x = (x + usize::from(self.regs.horizontal[0]) + scroll(7) + 502 + shift) & 511;
        let cell = le((y / 8 * 64 + x / 8) * 2);
        let u = (x & 7) ^ if cell & 0x8000 != 0 { 7 } else { 0 };
        let v = (y & 7) ^ if cell & 0x4000 != 0 { 7 } else { 0 };
        let packed = ram[0x4000 + (cell & 511) * 32 + v * 4 + u / 2];
        let pen = usize::from((packed >> ((u & 1) * 4)) & 15);
        let group = ((cell >> 9) & 31) + usize::from(io[0x12]) * 32;
        (pen != 0).then_some(group * 16 + pen)
    }
}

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

    fn byte(&mut self) -> u8 {
        self.next(256).to_le_bytes()[0]
    }
}

fn put(v: &mut Video, a: usize, value: u32, at: u64) {
    for (i, b) in value.to_be_bytes().into_iter().enumerate() {
        v.write(a + i, b, at, 1);
    }
}

fn register(v: &mut Video, i: usize, value: u16, at: u64) {
    for (j, b) in value.to_be_bytes().into_iter().enumerate() {
        v.write(0x040c_0000 + i + j, b, at, 1);
    }
}

/// Few distinct cells, so that a change often meets a visible one.
fn cell(r: &mut Random) -> u32 {
    (r.next(8) << 17) | (r.next(4) << 11) | (r.next(4) << 9) | r.next(3)
}

/// The rows of the last bank wrap to the start of sprite RAM.
fn bank(r: &mut Random) -> u8 {
    [1, 2, 3, 4, 127][r.index(5)]
}

/// Half of the changes are near the first map rows. The others are on rows
/// that the last bank can only reach through the wrap.
fn far(r: &mut Random) -> bool {
    r.next(2) == 0
}

fn sprite(v: &mut Video, r: &mut Random, at: u64) {
    let i = 0x100 + 16 * r.index(24);
    let size =
        (r.next(128) << 24) | (r.next(128) << 16) | (r.next(4) << 4) | (r.next(4) << 2) | r.next(4);
    let height = 950 + r.next(74);
    put(v, 0x0400_0000 + i, cell(r), at);
    put(v, 0x0400_0004 + i, (r.next(1024) << 16) | height, at);
    put(v, 0x0400_0008 + i, size, at);
}

fn change(v: &mut Video, r: &mut Random, flash: &Storage, at: u64) {
    match r.next(14) {
        0 => sprite(v, r, at),
        1 => {
            // Map cells and row scroll.
            let map = usize::from(bank(r)) * 4096;
            let far = far(r);
            let i = if r.next(2) == 0 {
                256 * (r.index(4) + if far { 20 } else { 0 }) + 4 * r.index(64)
            } else {
                4 * (r.index(64) + if far { 316 } else { 0 })
            };
            put(v, 0x0400_0000 + ((map + i) & 0x7_ffff), cell(r), at);
        }
        2 => {
            let layer = 0x20 + 16 * r.index(4);
            let scroll = if far(r) {
                300 + u16::from(r.byte() & 63)
            } else {
                u16::from(r.byte())
            };
            register(v, layer + 2 * r.index(2), scroll, at);
            let flags = [0x8000, 0xc000, 0x8400, 0xc800, 0][r.index(5)];
            register(v, layer + 6, flags, at);
            let map = u16::from_be_bytes([bank(r), bank(r)]);
            register(v, layer + 8, map, at);
        }
        3 => {
            let zoom = [64, 64, 32, 128, 200, 77, 0][r.index(7)];
            register(v, [0x6e, 0x7e][r.index(2)], zoom, at);
        }
        4 => {
            register(v, 0x82, 9, at);
            register(v, 0x82, 8, at);
            // Finish the capture, or the engine refuses the next one.
            let _ = v.complete(at + crate::CLOCK, 0, flash, &mut |_, _| ());
        }
        5 => {
            let group = 16 * r.index(3);
            let header = (r.next(8) << 28) | ((4 + r.next(12)) << 16) | 0x10;
            put(v, 0x0400_0000 + group, header, at);
            put(v, 0x0400_0004 + group, r.next(64) << 16, at);
            put(v, 0x0400_0008 + group, r.next(1 << 31) & 0x7c03_0000, at);
        }
        6 => v.write(0x040c_0000 + r.index(32), r.byte() & 3, at, 1),
        7 => v.write(0x0505_0001 + 2 * r.index(22), r.byte() & 1, at, 1),
        8 => {
            let i = [
                // Near the map rows that the lines under test show.
                0x100 + r.index(512),
                0x2000 + r.index(1024),
                0x4000 + r.index(0x4000),
            ][r.index(3)];
            v.write(0x0504_0001 + 2 * i, r.byte(), at, 1);
        }
        9 | 10 => v.write(0x0410_0000 + r.index(0x1000), r.byte(), at, 1),
        11 => v.write(0x0408_0000 + r.index(0x4_0000), r.byte(), at, 1),
        _ => {
            // Raw data through the transfer engine, one byte for each beat.
            v.grant(at, 1);
            let _ = v.complete(at + crate::CLOCK, 0, flash, &mut |_, _| ());
        }
    }
}

fn compare(seed: u64, wide: bool) {
    let mut r = Random(seed);
    let flash = Storage::new(vec![], false).unwrap();
    let mut v = Video::new();
    for i in 0..0x1000 {
        // Transparent pens keep the lower objects visible.
        let pen = if r.next(3) == 0 { 0 } else { r.byte() };
        v.write(0x0410_0000 + i, pen, 0, 1);
    }
    for i in 0..0x4_0000 {
        v.write(0x0408_0000 + i, r.byte(), 0, 1);
    }
    put(&mut v, 0x0400_0030, 0x8000_0000, 0);
    for _ in 0..120 {
        change(&mut v, &mut r, &flash, 0);
    }
    if seed % 2 == 0 {
        // Begin on the wrapped rows, whatever the changes above selected.
        for layer in (0x20..0x60).step_by(16) {
            register(&mut v, layer + 2, 300, 0);
            register(&mut v, layer + 6, 0xc000, 0);
            register(&mut v, layer + 8, 0x7f7f, 0);
        }
    }
    // A command list above the cells in use fills them again and again.
    register(&mut v, 0x86, 1, 0);
    for i in 0..64 {
        for (j, word) in [0x1ff, 0, 0x20_0000].into_iter().enumerate() {
            put(&mut v, 0x0410_0000 + 12 * i + 4 * j, word, 0);
        }
    }
    register(&mut v, 0x86, 0, 0);
    register(&mut v, 0x96, 0, 0);
    v.write(0x040c_0098, 0, 0, 1);
    v.write(0x040c_0099, 0x44, 0, 1);
    if wide {
        register(&mut v, 0x62, 118, 0);
        register(&mut v, 0x64, 613, 0);
        register(&mut v, 0x80, 5, 0);
    } else {
        register(&mut v, 0x62, 111 + u16::from(r.byte() & 1), 0);
        register(&mut v, 0x64, 480, 0);
    }
    v.regs.beam = 20 * LINE;
    let mut expected = v.frame.bytes().to_vec();
    let mut at = 0;
    v.begin();
    for _ in 0..13 * LINE {
        at += 4 * crate::CLOCK;
        // Quiet stretches let the line renderer keep its indices.
        if at / 20_000 % 2 == 0 && r.next(40) == 0 {
            change(&mut v, &mut r, &flash, at);
        }
        v.crystal(at, &mut |_, _| ());
        if r.next(3000) == 0 {
            // A run can end at any dot.
            v.draw();
            v.begin();
        }
        let (divider, width) = if v.regs.wide {
            (4, WIDE_WIDTH)
        } else {
            (5, WIDTH)
        };
        let beam = v.regs.beam;
        let [start, _] = v.regs.vertical.map(u32::from);
        let [first, last] = v.regs.horizontal.map(usize::from);
        let dot = (beam % LINE / divider) as usize;
        if beam / LINE < start || beam % divider != 0 || dot < first || dot - first >= width {
            continue;
        }
        let (x, y) = (dot - first, (beam / LINE - start) as usize);
        let rgb = if dot < last { v.pixel(x, y) } else { [0; 3] };
        let offset = (y * width + x) * 3;
        expected[offset..offset + 3].copy_from_slice(&rgb);
    }
    v.draw();
    assert!(expected.iter().any(|&b| b != 0));
    let wrong: Vec<usize> = (0..expected.len())
        .filter(|&i| expected[i] != v.frame.bytes()[i])
        .collect();
    assert!(wrong.is_empty(), "seed {seed}: first byte {:?}", wrong[0]);
}

/// A black picture with one text cell, which has one lit dot in its first
/// column and row.
#[derive(Clone, Copy)]
struct Text {
    /// First dot and first line of the picture.
    start: [u16; 2],
    end: u16,
    clock: u16,
    scroll: [i16; 2],
    /// Map row and its shift.
    shifts: &'static [(usize, u8)],
    /// Column and row of the cell.
    cell: [usize; 2],
}

/// The values that the games program for the standard picture.
const STANDARD: Text = Text {
    start: [111, 21],
    end: 495,
    clock: 3,
    scroll: [-101, -24],
    shifts: &[],
    cell: [0, 0],
};

impl Text {
    /// Draw one field and list the lit dots.
    fn lit(self) -> Vec<[usize; 2]> {
        let mut v = Video::new();
        register(&mut v, 0x62, self.start[0], 0);
        register(&mut v, 0x64, self.end, 0);
        register(&mut v, 0x72, self.start[1], 0);
        register(&mut v, 0x80, self.clock, 0);
        for (i, value) in [7, 0x10].into_iter().zip(self.scroll) {
            for (j, b) in value.to_le_bytes().into_iter().enumerate() {
                v.write(0x0505_0001 + 2 * (i + j), b, 0, 1);
            }
        }
        let [column, row] = self.cell;
        let mut ss = |i: usize, b| v.write(0x0504_0001 + 2 * i, b, 0, 1);
        ss((row * 64 + column) * 2, 1);
        ss(0x4000 + 32, 1);
        for &(row, shift) in self.shifts {
            ss(0x2000 + 2 * row, shift);
        }
        v.write(0x0408_0003, 31, 0, 1);
        v.regs.beam = FIELD - 1;
        v.begin();
        for line in 0..FIELD / LINE {
            if line != 0 {
                v.regs.beam = line * LINE - 1;
            }
            v.crystal(0, &mut |_, _| ());
        }
        let width = if v.regs.wide { WIDE_WIDTH } else { WIDTH };
        let dots = v.frame.bytes()[..width * HEIGHT * 3].chunks_exact(3);
        dots.enumerate()
            .filter(|(_, rgb)| *rgb != [0; 3])
            .map(|(i, _)| [i % width, i / width])
            .collect()
    }
}

// The positions below are worked out by hand from note 6 of the module.

#[test]
fn text_of_the_standard_picture_starts_at_its_first_dot() {
    assert_eq!(STANDARD.lit(), [[0, 0]]);
    let cell = [24, 27];
    assert_eq!(Text { cell, ..STANDARD }.lit(), [[192, 216]]);
}

#[test]
fn text_scroll_bit_eight_selects_the_other_half_of_the_map() {
    let other = Text {
        scroll: [-101, -280],
        ..STANDARD
    };
    // Map row 256 is the first row of cell row 32.
    let cell = [0, 32];
    assert_eq!(Text { cell, ..other }.lit(), [[0, 0]]);
    assert!(Text { cell, ..STANDARD }.lit().is_empty());
    assert!(other.lit().is_empty());
}

#[test]
fn text_follows_the_start_of_the_picture() {
    // Ten dots later: column 10 is first, so column 16 is at dot 6.
    let late = Text {
        start: [121, 21],
        cell: [2, 0],
        ..STANDARD
    };
    assert_eq!(late.lit(), [[6, 0]]);
    // Four lines later: row 4 is first, so row 8 is at line 4.
    let low = Text {
        start: [111, 25],
        cell: [0, 1],
        ..STANDARD
    };
    assert_eq!(low.lit(), [[0, 4]]);
    // The wide values of the games put column 1 first (open in U-5693).
    let wide = Text {
        start: [118, 21],
        end: 613,
        clock: 5,
        scroll: [-107, -24],
        cell: [1, 0],
        ..STANDARD
    };
    assert_eq!(wide.lit(), [[7, 0]]);
}

#[test]
fn text_scrolls_by_single_dots_and_wraps() {
    // Column 502 is first, so column 0 is at dot 10. Row 3 is first and
    // row 8 is at line 5.
    let moved = Text {
        scroll: [-111, -21],
        cell: [0, 1],
        ..STANDARD
    };
    assert_eq!(moved.lit(), [[10, 5]]);
}

#[test]
fn text_row_shift_comes_from_the_row_above() {
    let shifted = Text {
        shifts: &[(7, 3), (8, 100)],
        cell: [1, 1],
        ..STANDARD
    };
    assert_eq!(shifted.lit(), [[5, 8]]);
}

#[test]
fn composed_lines_match_one_composition_per_dot_under_live_changes() {
    for seed in 1..=8 {
        compare(seed * 0x9e37_79b9, seed % 4 == 0);
    }
}

/// Short commands close to the list, so that some write over it.
fn command_list(v: &mut Video, r: &mut Random) {
    const LIST: usize = 0x400;
    for i in 0..r.index(12) {
        let mode = [0, 0, 2, 3, 4, 7][r.index(6)];
        let words = [
            (mode << 21) | r.next(4),
            r.next(0x100),
            0x20_0000 + r.next(0x700),
        ];
        for (j, word) in words.into_iter().enumerate() {
            put(v, 0x0410_0000 + LIST + 12 * i + 4 * j, word, 0);
        }
        put(v, 0x0410_0000 + LIST + 12 * (i + 1), 1 << 24, 0);
    }
    register(v, 0x96, 0x100, 0);
    register(v, 0x98, 64, 0);
}

/// The search ahead has to hold for every state on the way. It is of no use
/// unless the first one often finds the exact edge.
#[test]
fn no_transfer_ends_before_the_edge_that_the_search_gives() {
    let mut r = Random(0x5280);
    let chips = (0..2)
        .map(|chip| {
            let mut bytes = vec![0; crate::CHIP_BYTES];
            bytes[..0x800].fill_with(|| [r.byte(), 0, 1][r.index(3)]);
            crate::Chip {
                slot: 3,
                chip,
                bytes: bytes.into_boxed_slice(),
            }
        })
        .collect();
    let flash = Storage::new(chips, false).unwrap();
    let mut v = Video::new();
    let (mut ends, mut exact) = (0, 0);
    for _ in 0..400 {
        v.regs.dma = dma::Engine::IDLE;
        command_list(&mut v, &mut r);
        if r.next(2) == 0 {
            register(&mut v, 0xac, 1 + u16::from(r.byte()), 0);
            register(&mut v, 0xae, 2, 0);
        }
        let mut at = 0;
        let (mut quiet, mut opening) = (0, None);
        for _ in 0..3000 {
            if !v.waiting() {
                break;
            }
            if opening.is_none() {
                opening = Some(v.quiet_until(at, u64::MAX / 2, 1));
            }
            let until = at + u64::from(r.next(2000));
            quiet = quiet
                .max(v.quiet_until(at, until, 1))
                .max(opening.unwrap_or(0));
            v.grant(at, 1);
            at += crate::CLOCK;
            if v.complete(at, 0, &flash, &mut |_, _| ())[1].is_some() {
                assert!(at >= quiet, "a transfer ends at {at}, not from {quiet}");
                ends += 1;
                exact += u32::from(opening == Some(at));
                (quiet, opening) = (0, None);
            }
        }
    }
    assert!(ends > 400, "{ends} transfers");
    assert!(exact * 8 > ends, "{exact} exact of {ends}");
}
