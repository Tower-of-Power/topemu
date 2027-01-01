// SPDX-License-Identifier: MPL-2.0
//! System 32 buffered object processor.
//!
//! ## Overview and register map
//! Even ports 500000..0E select command, status, reversal, cadence,
//! indirect masks, shadow and width. List RAM holds 8192 entries of
//! eight words. The first pair of bits selects draw, clip, jump or end.
//!
//! ## Behaviour and quirks
//! 1. Service 50 µs after blank end erases before exchanging. One
//!    command pass is a single model event. A looping list exhausts
//!    the pass after 8192 commands without reporting hardware busy.
//! 2. Inline tables occupy two entries even on a zero-size draw.
//! 3. Source pitch counts 32-bit groups. End checks apply even to
//!    skipped source pixels. Clipping preserves the 16.16 phase.
//! 4. Each surface carries both colour and original blend flags.
//!    A shadow write only clears the existing pixel's high bit.
//!
//! ## Known unknowns
//! - U-5731 covers throughput, status, end codes and command timing.
//!
//! ## References
//! Single-source, docs/research/system32/README.md:341-412, MAME
//! ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//! src/mame/sega/segas32_v.cpp:390-451,1515-1568,1641-1718 and
//! 163c0f30944484b8689670514e2d4e06ffbf1f40,
//! src/mame/sega/segas32_v.cpp:307-336,1349-1385,1429-1784.

use super::{Control, HEIGHT, Video, WIDTH, signed, word};
use top_state::MemBlock;

impl Control {
    pub(crate) fn read(&self, port: usize) -> u8 {
        match port {
            0 => 0xfc | u8::from(self.front),
            1 => 0xfd,
            2..=5 => 0xfc | (self.latched[port] & 3),
            6 => 0xfc | (self.latched[6] & 1),
            _ => 0xfc,
        }
    }

    fn width(&self) -> usize {
        if self.latched[6] & 1 == 0 { 320 } else { WIDTH }
    }
}

impl Video {
    pub(super) fn object(&self, x: usize, y: usize) -> (u16, u8) {
        self.object_row(y).at(x)
    }

    pub(super) fn object_row(&self, mut y: usize) -> Row<'_> {
        let c = &self.control;
        if c.latched[2] & 2 != 0 {
            y = HEIGHT - 1 - y;
        }
        Row {
            bytes: &self.buffers[usize::from(c.front)].bytes()[y * WIDTH * 3..],
            width: c.width(),
            mirrored: c.latched[2] & 1 != 0,
        }
    }

    pub(crate) fn service(&mut self, rom: &[u8]) -> Option<bool> {
        let c = &mut self.control;
        let mode = c.ports[3];
        let mut command = core::mem::take(&mut c.ports[0]);
        if mode & 2 == 0 {
            if !c.skip || mode & 1 == 0 {
                command |= 3;
            }
            c.skip = !c.skip && mode & 1 != 0;
        } else {
            c.skip = false;
        }
        let back = &mut self.buffers[usize::from(c.front)];
        if command & 2 != 0 {
            assert!(back.fill(0, back.len(), 0xff));
        }
        if command & 1 == 0 {
            return None;
        }
        c.front = !c.front;
        c.latched = c.ports;
        let mut pass = Pass {
            ram: self.list.bytes(),
            rom,
            back,
            control: c,
            displacement: [0; 2],
            include: [0, 223, 0, 415],
            exclude: [0, -1, 0, -1],
        };
        Some(pass.run())
    }
}

/// Displayed line of the front surface, with the pixels' blend flags.
pub(super) struct Row<'a> {
    bytes: &'a [u8],
    width: usize,
    mirrored: bool,
}

impl Row<'_> {
    pub fn at(&self, x: usize) -> (u16, u8) {
        if x >= self.width {
            return (0xffff, 0xff);
        }
        let at = 3 * if self.mirrored { self.width - 1 - x } else { x };
        let pixel = &self.bytes[at..at + 3];
        (word(pixel, 0), pixel[2])
    }
}

struct Pass<'a> {
    ram: &'a [u8],
    rom: &'a [u8],
    back: &'a mut MemBlock,
    control: &'a Control,
    displacement: [i32; 2],
    include: [i32; 4],
    exclude: [i32; 4],
}

fn bounds(words: &[u16]) -> [i32; 4] {
    core::array::from_fn(|i| signed(words[i], 12))
}

fn anchor(position: i32, size: i32, mode: u16) -> i32 {
    position
        - match mode & 3 {
            1 => size - 1,
            2 => 0,
            _ => (size - 1) / 2,
        }
}

fn sample(distance: i32, extent: i32, source: usize, flip: bool) -> usize {
    let index = if flip {
        extent - distance - 1
    } else {
        distance
    };
    let step = (source << 16) / usize::try_from(extent).unwrap_or(1);
    (usize::try_from(index).unwrap_or_default() * step) >> 16
}

impl Pass<'_> {
    fn run(&mut self) -> bool {
        let mut entry = 0;
        for _ in 0..8192 {
            let item: [u16; 8] = core::array::from_fn(|i| word(self.ram, entry * 16 + 2 * i));
            let flags = item[0];
            entry = (entry + 1) & 8191;
            match flags >> 14 {
                0 => {
                    let inline = flags & 0x3000 == 0x3000;
                    let table = if inline {
                        entry
                    } else {
                        usize::from(item[7] & 8191)
                    };
                    self.draw(item, table * 16);
                    if inline {
                        entry = (entry + 2) & 8191;
                    }
                }
                1 => {
                    if flags & 0x1000 != 0 {
                        self.include = bounds(&item);
                    }
                    if flags & 0x2000 != 0 {
                        self.exclude = bounds(&item[4..]);
                    }
                }
                2 => {
                    entry = usize::from(flags & 8191);
                    if flags & 0x2000 != 0 {
                        self.displacement = [signed(item[1], 12), signed(item[2], 12)];
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn draw(&mut self, item: [u16; 8], table: usize) {
        let flags = item[0];
        let wide = flags & 0x200 != 0;
        let pitch = usize::from((item[1] >> u32::from(!wide)) & 63);
        let rows = usize::from(item[1] >> 8);
        let w = i32::from(item[3] & 1023);
        let h = i32::from(item[2] & 1023);
        if pitch == 0 || rows == 0 || w == 0 || h == 0 {
            return;
        }
        let mut x = anchor(signed(item[5], 12), w, flags);
        let mut y = anchor(signed(item[4], 12), h, flags >> 2);
        if flags & 16 != 0 {
            x += self.displacement[1];
        }
        if flags & 32 != 0 {
            y += self.displacement[0];
        }
        let [top, bottom, left, right] = self.include;
        let [et, eb, el, er] = self.exclude;
        let limit = i32::try_from(self.control.width()).unwrap_or_default();
        let columns = x.max(0).max(left)..(x + w).min(limit).min(right + 1);
        if columns.is_empty() {
            return;
        }
        let width = pitch * if wide { 4 } else { 8 };
        let source = usize::from(item[6]) | (usize::from(item[2] & 0xf000) << 4);
        for dy in y.max(0).max(top)..(y + h).min(224).min(bottom + 1) {
            let sy = sample(dy - y, h, rows, flags & 128 != 0);
            let line = self.row(item, source + pitch * sy, width, table);
            for dx in columns.clone() {
                if (et..=eb).contains(&dy) && (el..=er).contains(&dx) {
                    continue;
                }
                let sx = sample(dx - x, w, width, flags & 64 != 0);
                if let Some(value) = line[sx] {
                    let index = usize::try_from(dy * 416 + dx).unwrap_or_default() * 3;
                    if flags & 0x800 != 0 && self.control.latched[5] & 1 != 0 {
                        let previous = self.back.bytes()[index + 1];
                        assert!(self.back.set(index + 1, previous & 127));
                    } else {
                        let [lo, hi] = value.to_le_bytes();
                        assert!(self.back.write(index, &[lo, hi, item[7].to_le_bytes()[1]]));
                    }
                }
            }
        }
    }

    fn row(&self, item: [u16; 8], source: usize, width: usize, table: usize) -> [Option<u16>; 504] {
        let flags = item[0];
        let wide = flags & 512 != 0;
        let indirect = flags & 0x2000 != 0;
        let end_codes = flags & 256 == 0;
        let mask = if wide { 255 } else { 15 };
        let last = if wide { 3 } else { 7 };
        let bank = usize::from((item[3] >> 11 & 1) | (item[3] >> 13 & 2));
        let base = (bank % (self.rom.len() >> 22)) << 22;
        let mut row = [None; 504];
        for (x, out) in row[..width].iter_mut().enumerate() {
            let pos = source * 4 + if wide { x } else { x / 2 };
            let byte = if flags & 0x400 != 0 {
                self.ram[pos & 0x1_ffff]
            } else {
                self.rom[base + (pos & 0x3f_ffff)]
            };
            let pen = u16::from(if wide {
                byte
            } else {
                byte >> ((1 - (x & 1)) * 4) & 15
            });
            let edge = x & last == 0 || x & last == last;
            if end_codes && edge && pen == mask {
                if x & last == last {
                    break;
                }
                continue;
            }
            if pen == 0 && !(indirect && edge && end_codes) {
                continue;
            }
            if indirect {
                *out = self.translate(table, wide, pen);
            } else {
                let force = if self.control.mix(0x4c) & 15 < 4 {
                    0
                } else {
                    0x8000
                };
                *out = Some((item[7] & !mask) | pen | force);
            }
        }
        row
    }

    fn translate(&self, table: usize, wide: bool, pen: u16) -> Option<u16> {
        let index = if wide { pen >> 4 } else { pen };
        let raw = word(self.ram, (table + usize::from(index) * 2) & 0x1_ffff);
        let control = self.control.latched;
        let bits = 15 - (control[4] & 3).count_ones() - u32::from(control[5] & 3);
        let mask = ((1_u16 << bits) - 1) & if wide { 0xfff0 } else { 0xffff };
        let value = if wide { raw & !15 | pen & 15 } else { raw };
        (value & mask != mask).then_some(value | u16::from(control[5] & 1) << 15)
    }
}
