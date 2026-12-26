// SPDX-License-Identifier: MPL-2.0
//! Mega CD graphics operations sampled at several points per dot.
//!
//! The register, map and trace formats are those documented in the header of
//! `crates/top-mcd/src/graphics.rs`. A coordinate is a 24-bit accumulator
//! with 11 fraction bits. A row starts at the 16-bit trace origin shifted left
//! by eight and adds a signed 16-bit delta per dot.
//!
//! With scale `S`, sample `(i, j)` of dot `d` lies `i / S` of the way to the
//! next dot and `j / S` of the way to the next row. Between rows, origin and
//! delta are interpolated linearly, which follows a flat or perspective-mapped
//! plane. If the trace moves more than [`MAX_ROW_STEP`] texels between two rows, at
//! either end of the row, the rows are taken as unrelated and the native row
//! is held. This limit is a presentation choice, not a hardware fact.
use crate::Scale;
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use top_bus::av::md_layers::StampJob;

const MASK: usize = 0x3ffff;
pub(crate) const CELLS: usize = 8192;
/// Largest row-to-row movement that is interpolated, in texels.
pub const MAX_ROW_STEP: i64 = 16;

pub(crate) type CellBytes = [u8; 32];

/// Packed nibble of a cell in Word RAM order.
pub(crate) fn nibble(cell: &CellBytes, x: usize, y: usize) -> u8 {
    let byte = cell[4 * y + x / 2];
    if x % 2 == 0 { byte >> 4 } else { byte & 15 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Area {
    image: usize,
    cells: usize,
    offset: [usize; 2],
    width: usize,
    lines: usize,
}

impl Area {
    fn new(job: &StampJob<'_>) -> Self {
        Self {
            image: job.image as usize / 32,
            cells: usize::from(job.cells),
            offset: job.offset.map(usize::from),
            width: usize::from(job.width),
            lines: usize::from(job.lines),
        }
    }
    fn columns(self) -> usize {
        (self.offset[0] + self.width).div_ceil(8)
    }
    fn rows(self) -> usize {
        (self.offset[1] + self.lines).div_ceil(8)
    }
    /// The image buffer is stored by columns of cells.
    fn index(self, column: usize, row: usize) -> usize {
        (self.image + column * self.cells + row) % CELLS
    }
    /// Rows past the buffer height continue in the next column, so two parts
    /// of the operation can share a cell.
    fn shared(self, column: usize, row: usize) -> bool {
        row >= self.cells || column > 0 && row + self.cells < self.rows()
    }
}

/// The destination cells of an operation at one instant, by columns.
pub(crate) struct CellImage {
    area: Area,
    cells: Vec<CellBytes>,
}

impl CellImage {
    pub fn new(job: &StampJob<'_>) -> Self {
        let area = Area::new(job);
        let mut cells = Vec::with_capacity(area.columns() * area.rows());
        for column in 0..area.columns() {
            for row in 0..area.rows() {
                let at = area.index(column, row) * 32;
                let mut cell = [0; 32];
                cell.copy_from_slice(&job.word_ram[at..at + 32]);
                cells.push(cell);
            }
        }
        Self { area, cells }
    }
}

/// A finished operation: the native result and the finer source samples.
pub(crate) struct Rendered {
    image: CellImage,
    priority: u8,
    samples: Vec<u8>,
}

impl Rendered {
    pub fn new(job: &StampJob<'_>, scale: Scale) -> Self {
        Self {
            image: CellImage::new(job),
            priority: job.priority,
            samples: sample(job, scale),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Trace {
    origin: [i64; 2],
    delta: [i64; 2],
}

struct Source<'a, 'b> {
    job: &'a StampJob<'b>,
    side: usize,
    dim: usize,
}

impl<'a, 'b> Source<'a, 'b> {
    fn new(job: &'a StampJob<'b>) -> Self {
        Self {
            job,
            side: if job.size & 2 == 0 { 16 } else { 32 },
            dim: if job.size & 4 == 0 { 256 } else { 4096 },
        }
    }

    fn word(&self, address: usize) -> u16 {
        let at = address & MASK & !1;
        u16::from_be_bytes([self.job.word_ram[at], self.job.word_ram[at + 1]])
    }

    fn trace(&self, line: usize) -> Trace {
        let at = self.job.trace as usize + line * 8;
        let signed = |word: u16| i64::from(i16::from_be_bytes(word.to_be_bytes()));
        Trace {
            origin: [at, at + 2].map(|a| i64::from(self.word(a)) << 8),
            delta: [at + 4, at + 6].map(|a| signed(self.word(a))),
        }
    }

    /// Movement from `line` to the row after it, or zero to hold the row.
    fn step(&self, line: usize) -> Trace {
        let lines = usize::from(self.job.lines);
        // The last row continues the movement of the row before it.
        let from = if line + 1 < lines {
            line
        } else if line > 0 {
            line - 1
        } else {
            return Trace::default();
        };
        let (a, b) = (self.trace(from), self.trace(from + 1));
        // Origins wrap in 24 bits.
        let origin = [0, 1].map(|i| ((b.origin[i] - a.origin[i]) << 40) >> 40);
        let delta = [0, 1].map(|i| b.delta[i] - a.delta[i]);
        let limit = MAX_ROW_STEP << 11;
        let near = [0, 1].into_iter().all(|i| {
            origin[i].abs() <= limit
                && (origin[i] + delta[i] * i64::from(self.job.width)).abs() <= limit
        });
        if near {
            Trace { origin, delta }
        } else {
            Trace::default()
        }
    }

    fn texel(&self, x: usize, y: usize) -> u8 {
        let (side, dim) = (self.side, self.dim);
        if self.job.size & 1 == 0 && (x >= dim || y >= dim) {
            return 0;
        }
        let stamp = (y % dim / side) * (dim / side) + x % dim / side;
        let entry = self.word(self.job.map as usize + 2 * stamp);
        let number = usize::from(entry & if side == 16 { 0x7ff } else { 0x7fc });
        if number == 0 {
            return 0;
        }
        let m = side - 1;
        let (mut x, y) = (x & m, y & m);
        if entry & 0x8000 != 0 {
            x = m - x;
        }
        let (x, y) = match (entry >> 13) & 3 {
            0 => (x, y),
            1 => (m - y, x),
            2 => (m - x, m - y),
            _ => (y, m - x),
        };
        let cell = (x / 8) * (side / 8) + y / 8;
        let byte = self.job.word_ram[(number * 128 + 32 * cell + 4 * (y % 8) + x % 8 / 2) & MASK];
        if x % 2 == 0 { byte >> 4 } else { byte & 15 }
    }
}

/// Source nibbles in rows of `width * S`, `S` rows per line.
fn sample(job: &StampJob<'_>, scale: Scale) -> Vec<u8> {
    let factor = scale.factor();
    let s = i64::try_from(factor).unwrap_or(1);
    let shift = 11 + 2 * scale.log2();
    let source = Source::new(job);
    let width = usize::from(job.width) * factor;
    let mut out = Vec::with_capacity(width * usize::from(job.lines) * factor);
    let mut last = (usize::MAX, usize::MAX);
    let mut colour = 0;
    for line in 0..usize::from(job.lines) {
        let (row, step) = (source.trace(line), source.step(line));
        for j in 0..s {
            // Origin and delta in units of 1 / S, position in 1 / S².
            let mut at = [0, 1].map(|i| (row.origin[i] * s + step.origin[i] * j) * s);
            let delta = [0, 1].map(|i| row.delta[i] * s + step.delta[i] * j);
            for _ in 0..width {
                let texel = at.map(|v| usize::try_from((v >> shift) & 0x1fff).unwrap_or(0));
                if last != (texel[0], texel[1]) {
                    last = (texel[0], texel[1]);
                    colour = source.texel(texel[0], texel[1]);
                }
                out.push(colour);
                at = [at[0] + delta[0], at[1] + delta[1]];
            }
        }
    }
    out
}

/// A cell with finer pixels than its native bytes.
pub(crate) struct HdCell {
    pub native: CellBytes,
    /// `8 S` rows of `8 S` nibbles.
    pub pixels: Box<[u8]>,
}

impl HdCell {
    pub fn word(&self, index: u8) -> u16 {
        let at = usize::from(index & 15) * 2;
        u16::from_be_bytes([self.native[at], self.native[at + 1]])
    }
}

/// Finer versions of the cells now in Word RAM.
pub(crate) struct Cells(Vec<Option<Arc<HdCell>>>);

impl Cells {
    pub fn new() -> Self {
        Self(vec![None; CELLS])
    }
    pub fn get(&self, index: usize) -> Option<&Arc<HdCell>> {
        self.0[index % CELLS].as_ref()
    }

    #[cfg(test)]
    pub fn set(&mut self, index: usize, cell: HdCell) {
        self.0[index] = Some(Arc::new(cell));
    }

    /// Merge a finished operation over the cells it started from.
    pub fn apply(&mut self, start: Option<&CellImage>, end: &Rendered, scale: Scale) {
        let area = end.image.area;
        let start = start.filter(|start| start.area == area);
        for (n, native) in end.image.cells.iter().enumerate() {
            let (column, row) = (n / area.rows(), n % area.rows());
            let index = area.index(column, row);
            self.0[index] = start
                .filter(|_| !area.shared(column, row))
                .and_then(|start| {
                    let before = &start.cells[n];
                    let prior = self.0[index].as_deref().filter(|c| c.native == *before);
                    merge(end, (column, row), before, native, prior, scale)
                })
                .map(Arc::new);
        }
    }
}

/// Result of writing `source` over `old` in a Word RAM priority mode.
fn combine(priority: u8, old: u8, source: u8) -> u8 {
    match priority {
        0 => source,
        1 if old == 0 => source,
        2 if source != 0 => source,
        _ => old,
    }
}

/// `None` if the cell shows nothing that its native bytes do not.
fn merge(
    end: &Rendered,
    (column, row): (usize, usize),
    before: &CellBytes,
    after: &CellBytes,
    prior: Option<&HdCell>,
    scale: Scale,
) -> Option<HdCell> {
    let s = scale.factor();
    let area = end.image.area;
    let mut pixels = vec![0; 64 * s * s];
    let mut finer = false;
    for y in 0..8 {
        for x in 0..8 {
            let (old, new) = (nibble(before, x, y), nibble(after, x, y));
            let dot = (column * 8 + x)
                .checked_sub(area.offset[0])
                .filter(|&d| d < area.width)
                .zip(
                    (row * 8 + y)
                        .checked_sub(area.offset[1])
                        .filter(|&l| l < area.lines),
                );
            let source = |i: usize, j: usize| {
                dot.map(|(d, l)| end.samples[(l * s + j) * area.width * s + d * s + i])
            };
            let write = |old, source: Option<u8>| {
                source.map_or(old, |source| combine(end.priority, old, source))
            };
            let known = write(old, source(0, 0)) == new;
            for j in 0..s {
                for i in 0..s {
                    let at = (y * s + j) * 8 * s + x * s + i;
                    let value = if known {
                        write(prior.map_or(old, |cell| cell.pixels[at]), source(i, j))
                    } else {
                        new
                    };
                    finer |= value != new;
                    pixels[at] = value;
                }
            }
        }
    }
    finer.then(|| HdCell {
        native: *after,
        pixels: pixels.into_boxed_slice(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One 16×16 stamp whose left half is colour 1 and right half colour 2.
    fn fixture() -> Vec<u8> {
        let mut ram = vec![0; MASK + 1];
        // Stamp 1 at byte 128: two columns of two cells.
        ram[128..192].fill(0x11);
        ram[192..256].fill(0x22);
        // The map at $10000 points every entry at stamp 1.
        for entry in ram[0x10000..0x10200].chunks_exact_mut(2) {
            entry.copy_from_slice(&1_u16.to_be_bytes());
        }
        ram
    }

    fn trace(ram: &mut [u8], line: usize, vector: [u16; 4]) {
        for (i, word) in vector.into_iter().enumerate() {
            let at = 0x20000 + line * 8 + i * 2;
            ram[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
    }

    fn job(ram: &[u8], width: u16, lines: u16, finished: bool) -> StampJob<'_> {
        StampJob {
            finished,
            size: 1,
            map: 0x10000,
            image: 0x30000,
            cells: 1,
            offset: [0; 2],
            width,
            lines,
            trace: 0x20000,
            priority: 0,
            word_ram: ram,
        }
    }

    #[test]
    fn the_first_sample_of_each_dot_is_the_native_sample() {
        let mut ram = fixture();
        // Start at texel 6.5 and advance 0.75 texels per dot.
        trace(&mut ram, 0, [52, 0, 1536, 0]);
        let out = sample(&job(&ram, 8, 1, true), Scale::Four);
        let native: Vec<u8> = (0..8_i64)
            .map(|d| {
                if ((52 << 8) + 1536 * d) >> 11 & 15 < 8 {
                    1
                } else {
                    2
                }
            })
            .collect();
        assert_eq!(
            out[..32].iter().copied().step_by(4).collect::<Vec<_>>(),
            native
        );
        // The edge at texel 8 is exactly two dots from the start.
        assert_eq!(out[7..9], [1, 2]);
    }

    #[test]
    fn a_quarter_turn_places_the_scaled_edge_inside_the_last_row() {
        let mut ram = fixture();
        // A quarter turn maps the right half of the stamp to the top.
        // Y starts at 4 3/8 and advances by half a texel per row. The
        // boundary at texel 8 falls 7 1/4 rows down the output cell.
        ram[0x10000..0x10002].copy_from_slice(&0x2001_u16.to_be_bytes());
        for line in 0..8_u16 {
            trace(&mut ram, usize::from(line), [0, 35 + 4 * line, 1024, 0]);
        }
        for scale in [Scale::Two, Scale::Four] {
            let side = 8 * scale.factor();
            let pixels = sample(&job(&ram, 8, 8, true), scale);
            let edge = (29 * scale.factor()).div_ceil(4) * side;
            assert_eq!(pixels.len(), side * side);
            assert!(pixels[..edge].iter().all(|&pixel| pixel == 2));
            assert!(pixels[edge..].iter().all(|&pixel| pixel == 1));
        }
    }

    #[test]
    fn unrelated_rows_are_held() {
        let mut ram = fixture();
        trace(&mut ram, 0, [0, 0, 2048, 0]);
        trace(&mut ram, 1, [64 * 8, 0, 2048, 0]);
        let ram = ram;
        let job = job(&ram, 8, 2, true);
        assert_eq!(Source::new(&job).step(0).origin, [0, 0]);
    }

    #[test]
    fn a_cell_keeps_stored_nibbles_the_samples_do_not_explain() {
        let mut ram = fixture();
        for line in 0..8 {
            // Half a texel per dot from 5.375: the edge at 8 is inside dot 5.
            trace(&mut ram, line, [43, 0, 1024, 0]);
        }
        let start = CellImage::new(&job(&ram, 8, 8, false));
        for line in 0..8 {
            ram[0x30000 + line * 4..][..4].copy_from_slice(&[0x11, 0x11, 0x11, 0x22]);
        }
        // The CPU changed one stored dot.
        ram[0x30000] = 0x71;
        let end = Rendered::new(&job(&ram, 8, 8, true), Scale::Two);
        let mut cells = Cells::new();
        cells.apply(Some(&start), &end, Scale::Two);
        let cell = cells.get(0x30000 / 32).expect("dot 5 has a finer edge");
        assert_eq!(cell.pixels[..2], [7, 7]);
        assert_eq!(cell.pixels[9..13], [1, 1, 2, 2]);
        assert_eq!(cell.word(0), 0x7111);
    }

    #[test]
    fn priority_modes_follow_the_word_ram_rules() {
        assert_eq!(
            [
                (0, 3, 0),
                (1, 3, 5),
                (1, 0, 5),
                (2, 3, 0),
                (2, 3, 5),
                (3, 3, 5)
            ]
            .map(|(mode, old, source)| combine(mode, old, source)),
            [0, 3, 5, 3, 5, 3]
        );
    }
}
