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
//!
//! # References
//! - `docs/research/cps3/README.md:69–118,322–406,443–479`, see the
//!   parent module for the picture itself.

use super::{FIELD, HEIGHT, LINE, Video, WIDE_WIDTH, WIDTH, long, word};

const CELL: usize = 256;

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
}

impl Scan {
    pub(super) fn new() -> Self {
        Self {
            index: [0; WIDE_WIDTH],
            next: 0,
            ready: false,
            cells: [0; 512],
            maps: [[(0, 0); 2]; 4],
        }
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

/// How a pen joins the index below it.
#[derive(Clone, Copy)]
enum Blend {
    Replace(u32),
    Narrow,
    Wide(u32),
}

impl Blend {
    fn new(attr: u32) -> Self {
        let group = attr & 511;
        match (attr & 1024 != 0, attr & 512 != 0) {
            (false, narrow) => Self::Replace(group * if narrow { 64 } else { 256 }),
            (true, true) => Self::Narrow,
            (true, false) => Self::Wide((group & 1) << 16),
        }
    }

    fn apply(self, index: &mut u32, pen: u8) {
        let pen = u32::from(pen);
        match self {
            Self::Replace(base) => *index = base + pen,
            Self::Narrow => *index |= (pen & 15) << 13,
            Self::Wide(group) => *index |= ((pen & 1) << 15) | group,
        }
    }
}

/// Smallest screen dot whose zoomed position reaches `position`.
fn first_dot(position: usize, scale: usize) -> usize {
    match (position, scale) {
        (0, _) => 0,
        (_, 0) => usize::MAX,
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
        line.objects(
            self.captured.bytes(),
            &self.regs.offsets,
            y * scale(0x7e) / 64,
        );
        line.overlay(self.regs.ss[0x12], self.ss.bytes(), column, (row + y) & 511);
    }
}

struct Object {
    attr: u32,
    width: usize,
    columns: usize,
    rows: usize,
    v: usize,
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
    fn objects(&mut self, list: &[u8], offsets: &[u8; 32], sy: usize) {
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
            let gx = ((position >> 16) & 1023) as usize + usize::from(word(offsets, scroll) & 1023);
            let gy = (position & 1023) as usize + usize::from(word(offsets, scroll + 2) & 1023);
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
                        self.map((size >> 4) & 3, sy);
                    }
                    continue;
                }
                let top = 1006_usize.wrapping_sub(gy + cy + height / 2) & 1023;
                let dy = sy.wrapping_sub(top) & 1023;
                if dy >= height {
                    continue;
                }
                let width = ((size >> 16) & 127) + 1;
                let left = (gx + ((pos >> 16) & 1023) + 1).wrapping_sub(width / 2) & 1023;
                let mut attr = long(child, 0) ^ ((flags >> 16) & 0x1800);
                attr |= (flags >> 16) & 0x400;
                for (enable, mask) in [(30, 0x200), (29, 0x1ff)] {
                    if flags & (1 << enable) != 0 {
                        attr = (attr & !mask) | ((flags >> 16) & mask);
                    }
                }
                let object = Object {
                    attr,
                    width,
                    columns: 8 << columns,
                    rows: 8 << rows,
                    v: dy * (8 << rows) / height,
                };
                // Zoomed positions stay below 1024, so an object that
                // crosses it appears once more at the left border.
                self.object(&object, left, 0, width.min(1024 - left));
                if left + width > 1024 {
                    self.object(&object, 0, 1024 - left, left + width - 1024);
                }
            }
        }
    }

    fn dots(&self, position: usize, len: usize) -> core::ops::Range<usize> {
        first_dot(position, self.scale).max(self.from)
            ..first_dot(position + len, self.scale).min(self.to)
    }

    /// Draw `len` object columns from `skip`, the first one at `position`.
    fn object(&mut self, object: &Object, position: usize, skip: usize, len: usize) {
        let Object {
            attr,
            width,
            columns,
            rows,
            mut v,
        } = *object;
        if attr & 0x800 != 0 {
            v = rows - 1 - v;
        }
        let flip = attr & 0x1000 != 0;
        let blend = Blend::new(attr);
        let mut column = usize::MAX;
        let mut pens: &[u8] = &[];
        for x in self.dots(position, len) {
            let dx = x * self.scale / 64 - position + skip;
            let mut u = if columns == width {
                dx
            } else {
                dx * columns / width
            };
            if flip {
                u = columns - 1 - u;
            }
            if u / 16 != column {
                column = u / 16;
                let tile = column * (rows / 16) + v / 16;
                pens = self
                    .scan
                    .pens(self.chars, (attr >> 17) as usize + tile, v & 15);
            }
            let pen = pens[u & 15];
            if pen != 0 {
                blend.apply(&mut self.scan.index[x], pen);
            }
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
        let mut column = usize::MAX;
        let mut pens: &[u8] = &[];
        let mut blend = Blend::Narrow;
        let mut flip = 0;
        for x in self.from..self.to {
            let u = (x * self.scale / 64 + scroll) ^ mirror;
            if u / 16 != column {
                column = u / 16;
                let attr = long(self.sprite, row + (column & 63) * 4);
                let line = (v & 15) ^ if attr & 0x800 != 0 { 15 } else { 0 };
                flip = if attr & 0x1000 != 0 { 15 } else { 0 };
                blend = Blend::new(attr);
                pens = self.scan.pens(self.chars, (attr >> 17) as usize, line);
            }
            let pen = pens[(u & 15) ^ flip];
            if pen != 0 {
                blend.apply(&mut self.scan.index[x], pen);
            }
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
