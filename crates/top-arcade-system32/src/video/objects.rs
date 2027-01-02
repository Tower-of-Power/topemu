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

#[cfg(test)]
mod tests;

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
    #[inline]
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

/// 16.16 source position of each step of the output on one axis.
#[derive(Clone, Copy)]
struct Axis {
    extent: usize,
    step: usize,
    flip: bool,
}

impl Axis {
    fn new(extent: i32, source: usize, flip: bool) -> Self {
        let extent = usize::try_from(extent).unwrap_or(1);
        Self {
            extent,
            step: (source << 16) / extent,
            flip,
        }
    }

    /// 16.16 source position of one output step.
    fn phase(self, distance: i32) -> usize {
        let distance = usize::try_from(distance).unwrap_or_default();
        let index = if self.flip {
            self.extent - distance - 1
        } else {
            distance
        };
        index * self.step
    }

    fn sample(self, distance: i32) -> usize {
        self.phase(distance) >> 16
    }

    /// Phase of the next output step.
    fn next(self, phase: usize) -> usize {
        if self.flip {
            phase.wrapping_sub(self.step)
        } else {
            phase + self.step
        }
    }
}

/// A dot that leaves the surface as it is. Every colour is below it.
const CLEAR: u32 = 0x1_0000;

/// What the dots of one object have in common.
struct Object<'a> {
    /// Source memory. Its size is a power of two and addresses wrap.
    bytes: &'a [u8],
    /// Dots of a group of 32 bits, less one.
    last: usize,
    ends: bool,
    indirect: bool,
    /// Eight bits per dot: the colour by the high half of the pen. Four bits:
    /// the colour by the pen, inside a group and then, from 16 and from 32,
    /// for its first and its last dot.
    values: [u32; 48],
}

impl Object<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.bytes[at & (self.bytes.len() - 1)]
    }

    /// Dots shown of the row at `row` when the output asks for `count` of
    /// them: an end code clears its own dot and all that follow (note 3).
    fn shown(&self, row: usize, count: usize) -> usize {
        if !self.ends {
            return count;
        }
        (self.last..count)
            .step_by(self.last + 1)
            .find(|x| {
                if self.last == 3 {
                    self.byte(row + x) == 255
                } else {
                    self.byte(row + x / 2) & 15 == 15
                }
            })
            .unwrap_or(count)
    }

    /// Colour of a shown dot or `CLEAR`.
    #[inline]
    fn value<const WIDE: bool>(&self, row: usize, x: usize) -> u32 {
        if WIDE {
            let pen = self.byte(row + x);
            let clear = match (pen, x & 3) {
                (0, 0 | 3) => !(self.ends && self.indirect),
                (0, _) => true,
                (255, 0) => self.ends,
                _ => false,
            };
            if clear {
                CLEAR
            } else {
                self.values[usize::from(pen >> 4)] | u32::from(pen & 15)
            }
        } else {
            const PLACE: [u8; 8] = [16, 0, 0, 0, 0, 0, 0, 32];
            let pen = self.byte(row + x / 2) >> (4 * (!x & 1)) & 15;
            self.values[usize::from(PLACE[x & 7] | pen)]
        }
    }
}

/// How an object changes the surface.
#[derive(Clone, Copy)]
struct Ink {
    shadow: bool,
    blend: u8,
}

/// Draw consecutive dots of one line, the first at `phase` of the source row.
fn paint<const WIDE: bool>(
    object: &Object,
    ink: Ink,
    (row, shown): (usize, usize),
    (across, mut phase): (Axis, usize),
    surface: &mut [u8],
) {
    for pixel in surface.chunks_exact_mut(3) {
        let x = phase >> 16;
        phase = across.next(phase);
        if x >= shown {
            continue;
        }
        let value = object.value::<WIDE>(row, x);
        if value >= CLEAR {
            continue;
        }
        if ink.shadow {
            pixel[1] &= 127;
        } else {
            // A copy of three bytes would be a library call.
            let [lo, hi, ..] = value.to_le_bytes();
            if let [dot_lo, dot_hi, dot_blend] = pixel {
                (*dot_lo, *dot_hi, *dot_blend) = (lo, hi, ink.blend);
            }
        }
    }
}

impl<'a> Pass<'a> {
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
        let down = Axis::new(h, rows, flags & 128 != 0);
        let across = Axis::new(w, width, flags & 64 != 0);
        let [_, blend] = item[7].to_le_bytes();
        let ink = Ink {
            shadow: flags & 0x800 != 0 && self.control.latched[5] & 1 != 0,
            blend,
        };
        let object = self.object(item, table);
        let paint = if wide { paint::<true> } else { paint::<false> };
        // Source dots up to the furthest one that the output asks for.
        let [near, far] = [columns.start, columns.end - 1].map(|dx| across.sample(dx - x));
        let count = near.max(far) + 1;
        let mut held = None;
        for dy in y.max(0).max(top)..(y + h).min(224).min(bottom + 1) {
            let sy = down.sample(dy - y);
            let row = (source + pitch * sy) * 4;
            // A magnified object shows the same source row on several lines.
            let shown = match held {
                Some((line, shown)) if line == sy => shown,
                _ => object.shown(row, count),
            };
            held = Some((sy, shown));
            let parts = if (et..=eb).contains(&dy) && el <= er {
                [
                    columns.start..columns.end.min(el),
                    columns.start.max(er + 1)..columns.end,
                ]
            } else {
                [columns.clone(), 0..0]
            };
            for part in parts.into_iter().filter(|part| !part.is_empty()) {
                let start = usize::try_from(dy * 416 + part.start).unwrap_or_default() * 3;
                let phase = across.phase(part.start - x);
                let drawn = self.back.update(start, part.len() * 3, |surface| {
                    paint(&object, ink, (row, shown), (across, phase), surface);
                });
                assert!(drawn);
            }
        }
    }

    fn object(&self, item: [u16; 8], table: usize) -> Object<'a> {
        let flags = item[0];
        let wide = flags & 0x200 != 0;
        let indirect = flags & 0x2000 != 0;
        let ends = flags & 0x100 == 0;
        let bank = usize::from((item[3] >> 11 & 1) | (item[3] >> 13 & 2));
        let base = (bank % (self.rom.len() >> 22)) << 22;
        let bytes = if flags & 0x400 != 0 {
            &self.ram[..0x2_0000]
        } else {
            &self.rom[base..][..0x40_0000]
        };
        let force = if self.control.mix(0x4c) & 15 < 4 {
            0
        } else {
            0x8000
        };
        let colour = (item[7] & if wide { !255 } else { !15 }) | force;
        let mut values = [CLEAR; 48];
        for (pen, value) in (0..16).zip(&mut values) {
            let pen = if wide { pen << 4 } else { pen };
            *value = if indirect {
                self.translate(table, wide, pen).map_or(CLEAR, u32::from)
            } else {
                u32::from(colour | pen)
            };
        }
        if !wide {
            values.copy_within(0..16, 16);
            values.copy_within(0..16, 32);
            values[0] = CLEAR;
            if !(ends && indirect) {
                (values[16], values[32]) = (CLEAR, CLEAR);
            }
            if ends {
                values[31] = CLEAR;
            }
        }
        Object {
            bytes,
            last: if wide { 3 } else { 7 },
            ends,
            indirect,
            values,
        }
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
