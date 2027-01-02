// SPDX-License-Identifier: MPL-2.0
//! Composition of the dots that the beam passed.
//!
//! # Behaviour and quirks
//! 1. A dot shows the live state at its crystal edge. That state changes
//!    only through the bus and the transfer engine. Draw the passed dots
//!    just before such a change and at the end of a run. The result is the
//!    same as one composition per dot.
//! 2. Compose the colour indices of a whole line at once. Keep the list
//!    of cells it sampled. A change outside them leaves the indices valid.
//!    Look colours up last, because their writes are frequent.
//! 3. Resolve the captured list once and sort it into bands of lines. A
//!    line reads only its band, in list order. The result is derived: a
//!    capture and the start of a run drop it, so a state load, a rewind or
//!    a debugger write cannot leave an old one behind.
//! 4. Draw the dots that share one cell row together. Without zoom they
//!    are consecutive pens, in one direction or the other.
//!
//! # References
//! - `docs/research/cps3/README.md:69–118,322–406,443–479`, see the
//!   parent module for the picture itself.

use super::{FIELD, HEIGHT, LINE, Video, WIDE_WIDTH, WIDTH, long, word};
use alloc::vec::Vec;
use core::ops::Range;

const CELL: usize = 256;
/// Lines in one band of the sorted list, and bands in the 1024 lines.
const BAND: usize = 16;
const BANDS: usize = 64;

/// Work area of the line under the beam. It never outlives a run, so it is
/// not part of the saved state.
pub(super) struct Scan {
    index: [u32; WIDE_WIDTH],
    /// First dot of the line that is not in the frame yet.
    next: usize,
    /// The indices from `next` onwards match the live state.
    ready: bool,
    /// One bit for each 256-pen cell that the indices came from.
    cells: [u64; 512],
    /// Sprite RAM ranges behind each map layer, as start and length.
    maps: [[(usize, usize); 2]; 4],
    /// The objects and strips of the captured list, in list order.
    objects: Vec<Object>,
    /// Positions in `objects`, grouped by band and in list order in each.
    order: Vec<u32>,
    /// Start of each band in `order`, and the end of the last one.
    bands: [usize; BANDS + 1],
    /// The three fields above match the captured list.
    sorted: bool,
}

impl Scan {
    pub(super) fn new() -> Self {
        Self {
            index: [0; WIDE_WIDTH],
            next: 0,
            ready: false,
            cells: [0; 512],
            maps: [[(0, 0); 2]; 4],
            objects: Vec::new(),
            order: Vec::new(),
            bands: [0; BANDS + 1],
            sorted: false,
        }
    }

    /// Call after a change to the captured list.
    pub(super) fn unsort(&mut self) {
        self.sorted = false;
    }

    fn sort(&mut self, list: &[u8], offsets: &[u8; 32]) {
        self.objects.clear();
        for group in list[..0x2000].chunks_exact(16) {
            let header = long(group, 0);
            if header >> 31 != 0 {
                break;
            }
            let count = ((header >> 16) & 511) as usize;
            let base = ((header & 0x7ff0) as usize) * 16;
            let position = long(group, 4);
            let flags = long(group, 8);
            let scroll = ((header >> 28) & 7) as usize * 4;
            let gx = ((position >> 16) & 1023) + u32::from(word(offsets, scroll) & 1023);
            let gy = (position & 1023) + u32::from(word(offsets, scroll + 2) & 1023);
            self.objects.extend(
                list[base..]
                    .chunks_exact(16)
                    .take(count)
                    .filter_map(|child| Object::new(child, gx, gy, flags)),
            );
        }
        self.bands = [0; BANDS + 1];
        for band in self.objects.iter().flat_map(Object::bands) {
            self.bands[band + 1] += 1;
        }
        for band in 0..BANDS {
            self.bands[band + 1] += self.bands[band];
        }
        self.order.clear();
        self.order.resize(self.bands[BANDS], 0);
        let mut next = self.bands;
        for (i, object) in (0..).zip(&self.objects) {
            for band in object.bands() {
                self.order[next[band]] = i;
                next[band] += 1;
            }
        }
        self.sorted = true;
    }

    /// The pens of one cell row.
    fn pens<'a>(&mut self, chars: &'a [u8], code: usize, row: usize) -> &'a [u8] {
        let code = code & 0x7fff;
        self.cells[code / 64] |= 1 << (code % 64);
        let at = code * CELL + row * 16;
        &chars[at..at + 16]
    }

    fn samples_cell(&self, offset: usize) -> bool {
        self.cells[offset / CELL / 64] >> (offset / CELL % 64) & 1 != 0
    }

    fn samples_map(&self, offset: usize) -> bool {
        self.maps
            .as_flattened()
            .iter()
            .any(|&(start, len)| offset.wrapping_sub(start) < len)
    }
}

/// How a pen joins the index below it: keep some bits of the index, and
/// set others from the base and from some bits of the pen.
#[derive(Clone, Copy)]
struct Blend {
    keep: u32,
    base: u32,
    pen: u32,
    shift: u32,
}

impl Blend {
    fn new(attr: u32) -> Self {
        let group = attr & 511;
        let narrow = attr & 512 != 0;
        let (keep, base, pen, shift) = if attr & 1024 == 0 {
            (0, group * if narrow { 64 } else { 256 }, 255, 0)
        } else if narrow {
            (u32::MAX, 0, 15, 13)
        } else {
            (u32::MAX, (group & 1) << 16, 1, 15)
        };
        Self {
            keep,
            base,
            pen,
            shift,
        }
    }

    /// Pen 0 is transparent.
    fn apply(self, index: &mut u32, pen: u8) {
        let below = *index;
        let set = self.base + ((u32::from(pen) & self.pen) << self.shift);
        *index = if pen == 0 {
            below
        } else {
            (below & self.keep) | set
        };
    }

    /// Consecutive pens of one cell row, the first one at `first` before
    /// the flip.
    fn row(self, index: &mut [u32], pens: &[u8], first: usize, flip: bool) {
        if flip {
            for (index, &pen) in index.iter_mut().zip(pens[..16 - first].iter().rev()) {
                self.apply(index, pen);
            }
        } else {
            for (index, &pen) in index.iter_mut().zip(&pens[first..]) {
                self.apply(index, pen);
            }
        }
    }
}

/// Smallest screen dot whose zoomed position reaches `position`.
fn first_dot(position: usize, scale: usize) -> usize {
    match (position, scale) {
        (0, _) => 0,
        (_, 0) => usize::MAX,
        (_, 64) => position,
        _ => (position * 64).div_ceil(scale),
    }
}

impl Video {
    /// Number of dots of the current line up to and including the beam.
    fn passed(&self) -> usize {
        let beam = self.regs.beam;
        let line = beam / LINE;
        let [start, end] = self.regs.vertical.map(u32::from);
        if !(start..end).contains(&line) || (line - start) as usize >= HEIGHT {
            return 0;
        }
        let (divider, width) = self.raster();
        // Dots divide the whole field, so a line can begin inside a dot.
        let lead = (divider - line * LINE % divider) % divider;
        let phase = beam % LINE;
        if phase < lead {
            return 0;
        }
        let dots = ((phase - lead) / divider) as usize + 1;
        dots.saturating_sub(usize::from(self.regs.horizontal[0]))
            .min(width)
    }

    fn raster(&self) -> (u32, usize) {
        if self.regs.wide {
            (4, WIDE_WIDTH)
        } else {
            (5, WIDTH)
        }
    }

    /// Resume after the last dot of the previous run.
    pub(crate) fn begin(&mut self) {
        self.scan.next = self.passed();
        self.scan.ready = false;
        self.scan.unsort();
    }

    /// Put every dot that the beam passed into the frame.
    pub(crate) fn draw(&mut self) {
        let end = self.passed();
        let start = self.scan.next;
        if end <= start {
            return;
        }
        let y = (self.regs.beam / LINE) as usize - usize::from(self.regs.vertical[0]);
        let [first, last] = self.regs.horizontal.map(usize::from);
        let width = self.raster().1;
        // The nominal dots after the active interval stay blank.
        let active = width.min(last - first);
        if !self.scan.ready {
            self.compose(start, active, y);
            self.scan.ready = true;
        }
        let mut rgb = [[0; 3]; WIDE_WIDTH];
        let palette = self.palette.bytes();
        for (out, &index) in rgb[start..end]
            .iter_mut()
            .zip(&self.scan.index[start..end.min(active).max(start)])
        {
            let colour = word(palette, index as usize * 2);
            *out = [0, 5, 10].map(|shift| (((colour >> shift) & 31) << 3).to_le_bytes()[0]);
        }
        assert!(
            self.frame
                .write((y * width + start) * 3, rgb[start..end].as_flattened())
        );
        self.scan.next = end;
    }

    /// Advance the beam over one crystal period.
    pub(super) fn step(&mut self) {
        let next = (self.regs.beam + 1) % FIELD;
        if next % LINE == 0 {
            self.draw();
            self.scan.next = 0;
            self.scan.ready = false;
        }
        self.regs.beam = next;
    }

    /// Call before a change to anything the indices depend on.
    pub(super) fn disturb(&mut self) {
        self.draw();
        self.scan.ready = false;
    }

    pub(super) fn disturb_cell(&mut self, offset: usize) {
        if !self.scan.ready {
            self.draw();
        }
        if self.scan.ready && self.scan.samples_cell(offset) {
            self.disturb();
        }
    }

    pub(super) fn disturb_map(&mut self, offset: usize) {
        if !self.scan.ready {
            self.draw();
        }
        if self.scan.ready && self.scan.samples_map(offset) {
            self.disturb();
        }
    }

    fn compose(&mut self, from: usize, to: usize, y: usize) {
        self.scan.cells = [0; 512];
        self.scan.maps = [[(0, 0); 2]; 4];
        self.scan.index[from..to.max(from)].fill(0);
        if from >= to {
            return;
        }
        if !self.scan.sorted {
            self.scan.sort(self.captured.bytes(), &self.regs.offsets);
        }
        let scale = |i| usize::from(word(&self.regs.io, i).min(128));
        let [column, row] = self.regs.text_origin();
        let mut line = Line {
            io: &self.regs.io,
            sprite: self.sprite.bytes(),
            chars: self.chars.bytes(),
            scan: &mut self.scan,
            from,
            to,
            scale: scale(0x6e),
        };
        line.objects(y * scale(0x7e) / 64);
        line.overlay(self.regs.ss[0x12], self.ss.bytes(), column, (row + y) & 511);
    }
}

/// One object of the captured list with the values of its group applied.
#[derive(Clone, Copy)]
struct Object {
    /// A strip has no columns and keeps its map layer here.
    attr: u32,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
    /// Pens in one object column, in parts of 65536 and rounded up. The
    /// width is at most 128, so the error never reaches the next pen.
    step: u32,
}

impl Object {
    fn new(child: &[u8], gx: u32, gy: u32, flags: u32) -> Option<Self> {
        let size = long(child, 8);
        let pos = long(child, 4);
        let (columns, rows) = (size & 3, (size >> 2) & 3);
        if rows == 0 {
            return None;
        }
        let width = ((size >> 16) & 127) + 1;
        let height = ((size >> 24) & 127) + 1;
        let y = gy + (pos & 1023);
        if columns == 0 {
            return Some(Self {
                attr: (size >> 4) & 3,
                left: 0,
                top: 1005_u32.wrapping_sub(y) & 1023,
                width,
                height,
                columns: 0,
                rows: 0,
                step: 0,
            });
        }
        let mut attr = long(child, 0) ^ ((flags >> 16) & 0x1800);
        attr |= (flags >> 16) & 0x400;
        for (enable, mask) in [(30, 0x200), (29, 0x1ff)] {
            if flags & (1 << enable) != 0 {
                attr = (attr & !mask) | ((flags >> 16) & mask);
            }
        }
        let columns = 8 << columns;
        Some(Self {
            attr,
            left: (gx + ((pos >> 16) & 1023) + 1).wrapping_sub(width / 2) & 1023,
            top: 1006_u32.wrapping_sub(y + height / 2) & 1023,
            width,
            height,
            columns,
            rows: 8 << rows,
            step: (columns << 16).div_ceil(width),
        })
    }

    /// The bands that the object touches. Lines wrap at 1024.
    fn bands(&self) -> impl Iterator<Item = usize> {
        let [first, last] = [self.top, self.top + self.height - 1].map(|y| y as usize / BAND);
        (first..=last).map(|band| band % BANDS)
    }
}

struct Line<'a> {
    io: &'a [u8; 176],
    sprite: &'a [u8],
    chars: &'a [u8],
    scan: &'a mut Scan,
    from: usize,
    to: usize,
    scale: usize,
}

impl Line<'_> {
    fn objects(&mut self, sy: usize) {
        let band = sy / BAND;
        for i in self.scan.bands[band]..self.scan.bands[band + 1] {
            let object = self.scan.objects[self.scan.order[i] as usize];
            let dy = sy.wrapping_sub(object.top as usize) & 1023;
            if dy >= object.height as usize {
                continue;
            }
            if object.columns == 0 {
                self.map(object.attr as usize, sy);
                continue;
            }
            let [left, width] = [object.left, object.width].map(|v| v as usize);
            // Zoomed positions stay below 1024, so an object that
            // crosses it appears once more at the left border.
            self.object(&object, dy, left, 0, width.min(1024 - left));
            if left + width > 1024 {
                self.object(&object, dy, 0, 1024 - left, left + width - 1024);
            }
        }
    }

    fn dots(&self, position: usize, len: usize) -> Range<usize> {
        first_dot(position, self.scale).max(self.from)
            ..first_dot(position + len, self.scale).min(self.to)
    }

    /// Draw `len` object columns from `skip`, the first one at `position`.
    fn object(&mut self, object: &Object, dy: usize, position: usize, skip: usize, len: usize) {
        let [width, columns, step] =
            [object.width, object.columns, object.step].map(|v| v as usize);
        let [height, rows] = [object.height, object.rows].map(|v| v as usize);
        let attr = object.attr;
        let mut v = dy * rows / height;
        if attr & 0x800 != 0 {
            v = rows - 1 - v;
        }
        // The pen counts are powers of two.
        let mirror = if attr & 0x1000 != 0 { columns - 1 } else { 0 };
        let blend = Blend::new(attr);
        let code = (attr >> 17) as usize + v / 16;
        let scale = self.scale;
        let plain = scale == 64 && columns == width;
        let dots = self.dots(position, len);
        let mut x = dots.start;
        while x < dots.end {
            let pen = |x: usize| ((x * scale / 64 + skip - position) * step) >> 16;
            let u = pen(x);
            let end = if plain {
                x + 16 - u % 16
            } else {
                // The first object column behind this cell.
                let next = ((u / 16 + 1) * 16 * width).div_ceil(columns);
                first_dot(position + next - skip, scale)
            }
            .min(dots.end);
            let tile = (u ^ mirror) / 16 * (rows / 16);
            let pens = self.scan.pens(self.chars, code + tile, v & 15);
            if plain {
                blend.row(&mut self.scan.index[x..end], pens, u & 15, mirror != 0);
            } else {
                for (x, index) in (x..end).zip(&mut self.scan.index[x..end]) {
                    blend.apply(index, pens[(pen(x) ^ mirror) & 15]);
                }
            }
            x = end;
        }
    }

    fn map(&mut self, layer: usize, y: usize) {
        let io = &self.io[0x20 + 16 * layer..];
        let flags = word(io, 6);
        if flags & 0x8000 == 0 {
            return;
        }
        let mut v = (y + usize::from(word(io, 2)) + 4) & 1023;
        let mut scroll = usize::from(word(io, 0));
        if flags & 0x400 != 0 {
            v ^= 1023;
        }
        let mut used = [(0, 0); 2];
        if flags & 0x4000 != 0 {
            let line = usize::from(io[8] & 127) * 4096 + ((v + 16) & 1023) * 4;
            scroll += usize::from(word(self.sprite, line) & 1023);
            used[0] = (line, 4);
        }
        // The last banks wrap to the start of sprite RAM.
        let row = (usize::from(io[9] & 127) * 4096 + ((v / 16 + 1) & 63) * 256) & 0x7_ffff;
        used[1] = (row, 256);
        self.scan.maps[layer] = used;
        let mirror = if flags & 0x800 != 0 { 1023 } else { 0 };
        let scale = self.scale;
        let mut x = self.from;
        while x < self.to {
            let position = |x: usize| x * scale / 64 + scroll;
            let u = position(x);
            let end = first_dot(u / 16 * 16 + 16 - scroll, scale).min(self.to);
            let attr = long(self.sprite, row + (((u ^ mirror) / 16) & 63) * 4);
            let line = (v & 15) ^ if attr & 0x800 != 0 { 15 } else { 0 };
            let flip = (attr & 0x1000 != 0) != (mirror != 0);
            let blend = Blend::new(attr);
            let pens = self.scan.pens(self.chars, (attr >> 17) as usize, line);
            if scale == 64 {
                blend.row(&mut self.scan.index[x..end], pens, u & 15, flip);
            } else {
                let flip = if flip { 15 } else { 0 };
                for (x, index) in (x..end).zip(&mut self.scan.index[x..end]) {
                    blend.apply(index, pens[(position(x) & 15) ^ flip]);
                }
            }
            x = end;
        }
    }

    /// `first` is the map column at dot 0 and `y` the map row.
    fn overlay(&mut self, bank: u8, ram: &[u8], first: usize, y: usize) {
        let le = |i: usize| u16::from_le_bytes([ram[i], ram[i + 1]]);
        let shift = first + usize::from(le(0x2000 + ((y + 511) & 511) * 2));
        let bank = u32::from(bank) * 32;
        let mut column = usize::MAX;
        let (mut pens, mut flip, mut base) = (0, 0, 0);
        for x in self.from..self.to {
            let u = (x + shift) & 511;
            if u / 8 != column {
                column = u / 8;
                let cell = le((y / 8 * 64 + column) * 2);
                let line = (y & 7) ^ if cell & 0x4000 != 0 { 7 } else { 0 };
                let at = 0x4000 + usize::from(cell & 511) * 32 + line * 4;
                pens = u32::from_le_bytes([ram[at], ram[at + 1], ram[at + 2], ram[at + 3]]);
                flip = if cell & 0x8000 != 0 { 7 } else { 0 };
                base = (u32::from((cell >> 9) & 31) + bank) * 16;
            }
            let pen = (pens >> (((u & 7) ^ flip) * 4)) & 15;
            if pen != 0 {
                self.scan.index[x] = base + pen;
            }
        }
    }
}

#[cfg(test)]
mod tests;
