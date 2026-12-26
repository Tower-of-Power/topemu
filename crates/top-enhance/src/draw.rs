// SPDX-License-Identifier: MPL-2.0
//! Draw lists rendered at several samples per dot (ADR-0044).
//!
//! A machine that draws primitives into a framebuffer reports them as
//! [`DrawRecord`]s. [`DrawList`] keeps the records of a run and [`Canvas`]
//! folds them into a shadow of each surface that holds `scale × scale`
//! samples per native dot.
//!
//! # Rules
//!
//! 1. Sample (0, 0) of a dot is the native sample. Only a `Dot` record
//!    writes it, with the code the machine stored.
//! 2. The other samples of a dot take the code when they lie inside the
//!    current quad. The outline is tested with the even-odd rule on
//!    half-open edges: a sample on a top or left edge is inside, one on a
//!    bottom or right edge is outside.
//! 3. A quad with `spread` also fills samples of dots that have no `Dot`
//!    record. A quad without it touches only the dots that have one.
//! 4. A sample nobody wrote holds no code. [`Canvas::dot`] shows the native
//!    code there.
//! 5. [`Canvas::dot`] answers only for a dot whose native sample equals the
//!    code the display read, or a dot whose native sample is unknown and that
//!    a spread fill reached in the last field that drew into the surface.
//!    Everything else is the caller's native dot.
//!
//! # Limits
//!
//! - A sample outside every quad of the current field keeps what an earlier
//!   field left there, as long as the native sample of its dot still agrees.
//!   A producer that knows of a write outside the list reports a `Clear`.
//! - No texture is resampled. A texel has a sharper edge and no more detail.
use crate::Scale;
use alloc::{vec, vec::Vec};
use core::ops::Range;
use top_bus::av::draw::{Clear, Dot, DrawRecord, Quad, Scan, Target};

/// A sample that holds no code.
const NONE: u32 = u32::MAX;
/// Surfaces remembered at once. A game that flips between two buffers uses
/// two; the oldest is dropped beyond this.
const MAX_SURFACES: usize = 4;
/// Largest surface that gets a shadow, in dots.
const MAX_DOTS: usize = 1 << 20;

/// Append-only record of the draw records of a run. A repeated pass returns
/// to the length at its mark.
///
/// A producer keeps no state of its own, so it names the target and the quad
/// again with every dot. A record equal to the last one of its kind is
/// dropped here.
#[derive(Default)]
pub struct DrawList {
    records: Vec<DrawRecord>,
    target: Option<Target>,
    quad: Option<Quad>,
    /// Each scanned line and where its codes end in `codes`.
    scans: Vec<(Scan, usize)>,
    codes: Vec<u8>,
}

/// A position of a [`DrawList`] to return to with [`DrawList::rewind`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    records: usize,
    scans: usize,
}

impl DrawList {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            records: Vec::new(),
            target: None,
            quad: None,
            scans: Vec::new(),
            codes: Vec::new(),
        }
    }

    /// Where the list stands, records and scanned lines.
    #[must_use]
    pub fn mark(&self) -> Mark {
        Mark {
            records: self.records.len(),
            scans: self.scans.len(),
        }
    }

    /// Drop everything recorded after `mark`.
    pub fn rewind(&mut self, mark: &Mark) {
        self.truncate(mark.records);
        self.scans.truncate(mark.scans);
        let codes = self.scans.last().map_or(0, |&(_, end)| end);
        self.codes.truncate(codes);
    }

    /// Drop everything, at the end of a field.
    pub fn clear(&mut self) {
        self.rewind(&Mark {
            records: 0,
            scans: 0,
        });
    }

    /// Record a line the display read, with the codes it read.
    pub fn scan(&mut self, scan: Scan, codes: &[u8]) {
        self.codes.extend_from_slice(codes);
        self.scans.push((scan, self.codes.len()));
    }

    /// The scanned lines of the run, in order, each with its codes.
    pub fn scans(&self) -> impl Iterator<Item = (Scan, &[u8])> + '_ {
        let starts = core::iter::once(0).chain(self.scans.iter().map(|&(_, end)| end));
        self.scans
            .iter()
            .zip(starts)
            .map(|(&(scan, end), start)| (scan, &self.codes[start..end]))
    }

    /// Position to return to with [`Self::truncate`].
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn truncate(&mut self, len: usize) {
        self.records.truncate(len);
        // The next target and quad are recorded again, whatever they are.
        self.target = None;
        self.quad = None;
    }

    pub fn push(&mut self, record: DrawRecord) {
        match record {
            DrawRecord::Target(target) => {
                if self.target == Some(target) {
                    return;
                }
                self.target = Some(target);
                self.quad = None;
            }
            DrawRecord::Quad(quad) => {
                if self.quad == Some(quad) {
                    return;
                }
                self.quad = Some(quad);
            }
            DrawRecord::Bitmap(_) | DrawRecord::Background(_) | DrawRecord::FieldEnd => {
                self.target = None;
                self.quad = None;
            }
            DrawRecord::Dot(_) | DrawRecord::Clear(_) => {}
        }
        self.records.push(record);
    }

    #[must_use]
    pub fn records(&self) -> &[DrawRecord] {
        &self.records
    }
}

struct Surface {
    id: u32,
    width: usize,
    height: usize,
    /// Field that last drew into this surface.
    generation: u32,
    /// `scale × scale` samples per dot, row-major over the enlarged surface.
    samples: Vec<u32>,
    /// Per dot, the field of the last spread fill that reached it.
    reached: Vec<u32>,
}

/// The enlarged shadow of every surface a list drew into.
pub struct Canvas {
    scale: Scale,
    generation: u32,
    surfaces: Vec<Surface>,
}

impl Canvas {
    #[must_use]
    pub const fn new(scale: Scale) -> Self {
        Self {
            scale,
            generation: 0,
            surfaces: Vec::new(),
        }
    }

    #[must_use]
    pub const fn scale(&self) -> Scale {
        self.scale
    }

    /// Forget every surface, after a change of timeline.
    pub fn forget(&mut self) {
        self.surfaces.clear();
    }

    /// Fold the draw records of a finished field and drop them. The scanned
    /// lines stay in the list until [`DrawList::clear`], for the painter.
    pub fn resolve(&mut self, list: &mut DrawList) {
        if list.is_empty() {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let mut target: Option<(usize, Target)> = None;
        let mut quad: Option<Quad> = None;
        // The code of the spread fill made for the current quad.
        let mut spread: Option<u32> = None;
        for record in &list.records {
            match *record {
                DrawRecord::Target(next) => {
                    target = self.surface(&next).map(|index| (index, next));
                    quad = None;
                }
                DrawRecord::Bitmap(_) | DrawRecord::Background(_) => {
                    // Line compositors have their own replay rules. Never
                    // carry an older framebuffer across an unsupported draw.
                    if let Some((index, _)) = target.take() {
                        self.surfaces.remove(index);
                    }
                }
                DrawRecord::Quad(next) => {
                    quad = Some(next);
                    spread = None;
                }
                DrawRecord::Dot(dot) => {
                    let Some((index, area)) = target else {
                        continue;
                    };
                    let (scale, generation) = (self.scale, self.generation);
                    let surface = &mut self.surfaces[index];
                    match quad {
                        Some(ref outline) if outline.flat && outline.spread => {
                            if spread != Some(dot.code) {
                                surface.fill(scale, &area, outline, dot.code, None, generation);
                                spread = Some(dot.code);
                            }
                        }
                        Some(ref outline) => {
                            surface.fill(scale, &area, outline, dot.code, Some(dot), generation);
                        }
                        None => surface.flood(scale, dot),
                    }
                    surface.set_native(scale, dot);
                }
                DrawRecord::Clear(clear) => self.clear(&clear),
                DrawRecord::FieldEnd => {
                    target = None;
                    quad = None;
                }
            }
        }
        list.truncate(0);
    }

    /// Identity, dots per line and lines of every surface the canvas holds.
    pub fn surfaces(&self) -> impl Iterator<Item = (u32, usize, usize)> + '_ {
        self.surfaces.iter().map(|s| (s.id, s.width, s.height))
    }

    /// The samples of one dot, row-major, written to the first
    /// `scale × scale` entries of `out`. `native` is the code the display
    /// read from the machine's surface at that dot. Returns `false`, with
    /// `out` untouched, when the canvas cannot vouch for the dot (rule 5).
    #[must_use]
    pub fn dot(&self, surface: u32, x: u16, y: u16, native: u32, out: &mut [u32]) -> bool {
        let side = self.scale.factor();
        let Some(surface) = self.surfaces.iter().find(|held| held.id == surface) else {
            return false;
        };
        let (x, y) = (usize::from(x), usize::from(y));
        if x >= surface.width || y >= surface.height || out.len() < side * side {
            return false;
        }
        let pitch = surface.width * side;
        let first = surface.samples[y * side * pitch + x * side];
        let known = first == native
            || (first == NONE && surface.reached[y * surface.width + x] == surface.generation);
        if !known {
            return false;
        }
        for (line, row) in out.chunks_exact_mut(side).take(side).enumerate() {
            let start = (y * side + line) * pitch + x * side;
            for (sample, &code) in row.iter_mut().zip(&surface.samples[start..start + side]) {
                *sample = if code == NONE { native } else { code };
            }
        }
        true
    }

    /// Index of the surface of `target`, created or replaced as needed. A
    /// surface is kept while its line length is the same and it has the
    /// lines the target asks for. A target larger than [`MAX_DOTS`] has no
    /// surface, and its records are skipped.
    fn surface(&mut self, target: &Target) -> Option<usize> {
        let n = self.scale.factor();
        let (width, height) = (usize::from(target.width), usize::from(target.height));
        if width == 0 || height == 0 || width * height > MAX_DOTS {
            return None;
        }
        let found = self.surfaces.iter().position(|s| s.id == target.surface);
        let index = match found {
            Some(index)
                if self.surfaces[index].width == width && self.surfaces[index].height >= height =>
            {
                index
            }
            other => {
                if let Some(index) = other {
                    self.surfaces.remove(index);
                } else if self.surfaces.len() == MAX_SURFACES {
                    self.surfaces.remove(0);
                }
                self.surfaces.push(Surface {
                    id: target.surface,
                    width,
                    height,
                    generation: self.generation,
                    samples: vec![NONE; width * n * height * n],
                    reached: vec![0; width * height],
                });
                self.surfaces.len() - 1
            }
        };
        self.surfaces[index].generation = self.generation;
        Some(index)
    }

    fn clear(&mut self, clear: &Clear) {
        let n = self.scale.factor();
        let Some(surface) = self.surfaces.iter_mut().find(|s| s.id == clear.surface) else {
            return;
        };
        let columns = usize::from(clear.x[0]).min(surface.width) * n
            ..usize::from(clear.x[1]).min(surface.width) * n;
        let rows = usize::from(clear.y[0]).min(surface.height) * n
            ..usize::from(clear.y[1]).min(surface.height) * n;
        if columns.is_empty() {
            return;
        }
        let pitch = surface.width * n;
        for row in rows {
            surface.samples[row * pitch + columns.start..row * pitch + columns.end].fill(NONE);
        }
    }
}

impl Surface {
    fn inside(&self, dot: Dot) -> bool {
        usize::from(dot.x) < self.width && usize::from(dot.y) < self.height
    }

    /// Rule 1.
    fn set_native(&mut self, scale: Scale, dot: Dot) {
        if self.inside(dot) {
            let n = scale.factor();
            let pitch = self.width * n;
            self.samples[usize::from(dot.y) * n * pitch + usize::from(dot.x) * n] = dot.code;
        }
    }

    /// A dot stored outside any quad takes its code whole.
    fn flood(&mut self, scale: Scale, dot: Dot) {
        if self.inside(dot) {
            let n = scale.factor();
            let pitch = self.width * n;
            for j in 0..n {
                let start = (usize::from(dot.y) * n + j) * pitch + usize::from(dot.x) * n;
                self.samples[start..start + n].fill(dot.code);
            }
        }
    }

    /// Rules 2 and 3: write `code` to the samples inside `outline`, over the
    /// whole clipped outline or over the one dot `only`.
    fn fill(
        &mut self,
        scale: Scale,
        target: &Target,
        outline: &Quad,
        code: u32,
        only: Option<Dot>,
        generation: u32,
    ) {
        let n = scale.factor();
        let log = scale.log2();
        let frac = u32::from(target.frac_bits).min(40);
        let limit = |clip: u16, size: usize| (usize::from(clip) + 1).min(size) * n;
        let (columns, rows) = (
            limit(target.clip[0], self.width),
            limit(target.clip[1], self.height),
        );
        let (columns, rows) = if let Some(dot) = only {
            let (x, y) = (usize::from(dot.x) * n, usize::from(dot.y) * n);
            (x..(x + n).min(columns), y..(y + n).min(rows))
        } else {
            let xs = outline.corners.map(|[x, _]| x);
            let ys = outline.corners.map(|[_, y]| y);
            (extent(xs, columns, log, frac), extent(ys, rows, log, frac))
        };
        let pitch = self.width * n;
        for row in rows {
            let Ok(y) = i64::try_from(row) else { break };
            let y = (y << frac) >> log;
            for column in columns.clone() {
                if row % n == 0 && column % n == 0 {
                    continue;
                }
                let Ok(x) = i64::try_from(column) else { break };
                if covers(&outline.corners, (x << frac) >> log, y) {
                    self.samples[row * pitch + column] = code;
                    if only.is_none() {
                        self.reached[(row / n) * self.width + column / n] = generation;
                    }
                }
            }
        }
    }
}

/// Paints scanned lines from a [`Canvas`] (ADR-0044, rules 13 and 20).
///
/// A dot the canvas vouches for is drawn from its samples, any other dot in
/// its native colour. A sample is painted in the colour that its code has on
/// the same line of the native picture. A code that the line does not show,
/// or shows in two colours, has no witness: the native colour of the dot is
/// used. No colour is computed that the machine did not show.
#[derive(Default)]
pub struct Painter {
    /// The codes of the line with their colours, sorted by code.
    witnesses: Vec<(u32, u32)>,
    block: Vec<u32>,
}

impl Painter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            witnesses: Vec::new(),
            block: Vec::new(),
        }
    }

    /// Paint one line. `native` holds, for each dot from dot `first` of line
    /// `y` of `surface`, the code the display read and the colour the
    /// machine showed. `out` receives `scale` rows of `native.len() × scale`
    /// colours, row-major. Returns the number of dots drawn from the canvas;
    /// `out` is untouched, and the count zero, when it is too short.
    pub fn line(
        &mut self,
        canvas: &Canvas,
        surface: u32,
        [first, y]: [u16; 2],
        native: &[(u32, u32)],
        out: &mut [u32],
    ) -> usize {
        let side = canvas.scale().factor();
        let width = native.len() * side;
        if out.len() < width * side {
            return 0;
        }
        self.witnesses.clear();
        self.witnesses.extend_from_slice(native);
        self.witnesses.sort_unstable();
        self.witnesses.dedup();
        self.block.clear();
        self.block.resize(side * side, 0);
        let mut drawn = 0;
        for (index, &(code, colour)) in native.iter().enumerate() {
            let known = u16::try_from(usize::from(first) + index)
                .is_ok_and(|x| canvas.dot(surface, x, y, code, &mut self.block));
            drawn += usize::from(known);
            for row in 0..side {
                let start = row * width + index * side;
                let samples = &self.block[row * side..(row + 1) * side];
                for (pixel, &sample) in out[start..start + side].iter_mut().zip(samples) {
                    *pixel = if known && sample != code {
                        witness(&self.witnesses, sample).unwrap_or(colour)
                    } else {
                        colour
                    };
                }
            }
        }
        drawn
    }
}

/// The one colour `code` has in `witnesses`, which is sorted and holds each
/// pair once.
fn witness(witnesses: &[(u32, u32)], code: u32) -> Option<u32> {
    let at = witnesses.partition_point(|&(other, _)| other < code);
    let &(found, colour) = witnesses.get(at)?;
    let again = witnesses.get(at + 1).is_some_and(|&(next, _)| next == code);
    (found == code && !again).then_some(colour)
}

/// Enlarged samples that the span of `values` can reach, below `limit`.
fn extent(values: [i64; 4], limit: usize, log: u32, frac: u32) -> Range<usize> {
    let low = values.into_iter().min().unwrap_or(0);
    let high = values.into_iter().max().unwrap_or(0);
    let sample = |value: i64| {
        let scaled = value.saturating_mul(1 << log) >> frac;
        usize::try_from(scaled.max(0)).unwrap_or(usize::MAX)
    };
    sample(low).min(limit)..sample(high).saturating_add(1).min(limit)
}

/// Even-odd test of the point against the outline, on half-open edges.
fn covers(corners: &[[i64; 2]; 4], x: i64, y: i64) -> bool {
    let mut inside = false;
    for (n, &[ax, ay]) in corners.iter().enumerate() {
        let [bx, by] = corners[(n + 1) % 4];
        if (ay <= y) == (by <= y) {
            continue;
        }
        // Does the edge cross this row at or left of the point?
        let lhs = (i128::from(y) - i128::from(ay)) * (i128::from(bx) - i128::from(ax));
        let rhs = (i128::from(x) - i128::from(ax)) * (i128::from(by) - i128::from(ay));
        let crossed = if by > ay { lhs <= rhs } else { lhs >= rhs };
        inside ^= crossed;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    const SURFACE: u32 = 0x20_0000;

    fn target() -> DrawRecord {
        DrawRecord::Target(Target {
            surface: SURFACE,
            width: 8,
            height: 8,
            clip: [7, 7],
            frac_bits: 4,
        })
    }

    /// The rectangle `[x0, x1) × [y0, y1)` in sixteenths of a dot.
    fn quad(x: [i64; 2], y: [i64; 2], spread: bool) -> DrawRecord {
        DrawRecord::Quad(Quad {
            corners: [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]],
            flat: true,
            spread,
        })
    }

    fn dot(x: u16, y: u16, code: u32) -> DrawRecord {
        DrawRecord::Dot(Dot { x, y, code })
    }

    fn canvas(records: &[DrawRecord]) -> Canvas {
        let mut list = DrawList::new();
        for &record in records {
            list.push(record);
        }
        let mut canvas = Canvas::new(Scale::Two);
        canvas.resolve(&mut list);
        assert!(list.is_empty());
        canvas
    }

    fn read(canvas: &Canvas, x: u16, y: u16, native: u32) -> Option<[u32; 4]> {
        let mut out = [0; 4];
        canvas.dot(SURFACE, x, y, native, &mut out).then_some(out)
    }

    #[test]
    fn line_records_evict_a_canvas_target_and_allow_it_to_be_selected_again() {
        let canvas = canvas(&[
            target(),
            quad([0, 16], [0, 16], false),
            dot(0, 0, 7),
            DrawRecord::Background(0),
            dot(0, 0, 8),
            target(),
            quad([16, 32], [0, 16], false),
            dot(1, 0, 9),
        ]);
        assert_eq!(read(&canvas, 0, 0, 7), None);
        assert_eq!(read(&canvas, 0, 0, 8), None);
        assert_eq!(read(&canvas, 1, 0, 9), Some([9; 4]));
    }

    #[test]
    fn a_dot_keeps_the_code_the_machine_stored() {
        // The quad covers the left half of dot (2, 1) only. The right half
        // was never written: it shows the native code.
        let canvas = canvas(&[target(), quad([32, 40], [16, 32], false), dot(2, 1, 7)]);
        assert_eq!(read(&canvas, 2, 1, 7), Some([7, 7, 7, 7]));
    }

    #[test]
    fn a_sample_outside_the_quad_keeps_what_was_under_it() {
        let canvas = canvas(&[
            target(),
            // A full dot of code 3, then code 7 over its left half.
            quad([32, 48], [16, 32], false),
            dot(2, 1, 3),
            quad([32, 40], [16, 32], false),
            dot(2, 1, 7),
        ]);
        assert_eq!(read(&canvas, 2, 1, 7), Some([7, 3, 7, 3]));
    }

    #[test]
    fn a_quad_without_spread_touches_only_dots_with_a_record() {
        // The quad covers dots 1 to 3 of line 1, the machine stored dot 2.
        let canvas = canvas(&[target(), quad([24, 56], [16, 32], false), dot(2, 1, 7)]);
        assert_eq!(read(&canvas, 2, 1, 7), Some([7, 7, 7, 7]));
        assert_eq!(read(&canvas, 1, 1, 0), None);
        assert_eq!(read(&canvas, 3, 1, 0), None);
    }

    #[test]
    fn a_spread_quad_reaches_the_dot_the_machine_skipped() {
        // The quad starts at 1.5: dot 1 has its native sample outside.
        let canvas = canvas(&[target(), quad([24, 48], [16, 32], true), dot(2, 1, 7)]);
        assert_eq!(read(&canvas, 2, 1, 7), Some([7, 7, 7, 7]));
        // Native sample unknown, right half inside the quad.
        assert_eq!(read(&canvas, 1, 1, 5), Some([5, 7, 5, 7]));
        assert_eq!(read(&canvas, 3, 1, 5), None);
    }

    #[test]
    fn a_native_code_that_changed_is_not_vouched_for() {
        let canvas = canvas(&[target(), quad([32, 48], [16, 32], false), dot(2, 1, 7)]);
        assert_eq!(read(&canvas, 2, 1, 8), None);
    }

    #[test]
    fn a_spread_fill_of_an_older_field_is_dropped() {
        let mut canvas = canvas(&[target(), quad([24, 48], [16, 32], true), dot(2, 1, 7)]);
        let mut list = DrawList::new();
        for record in [target(), quad([80, 96], [80, 96], false), dot(5, 5, 1)] {
            list.push(record);
        }
        canvas.resolve(&mut list);
        assert_eq!(read(&canvas, 1, 1, 5), None);
        assert_eq!(read(&canvas, 2, 1, 7), Some([7, 7, 7, 7]));
    }

    #[test]
    fn clear_forgets_a_rectangle() {
        let mut canvas = canvas(&[target(), quad([32, 48], [16, 32], false), dot(2, 1, 7)]);
        let mut list = DrawList::new();
        list.push(DrawRecord::Clear(Clear {
            surface: SURFACE,
            x: [0, 8],
            y: [1, 2],
        }));
        canvas.resolve(&mut list);
        assert_eq!(read(&canvas, 2, 1, 7), None);
    }

    #[test]
    fn a_rewound_list_drops_the_discarded_pass() {
        let mut list = DrawList::new();
        list.push(target());
        let mark = list.len();
        list.push(dot(2, 1, 7));
        list.truncate(mark);
        assert_eq!(list.records(), [target()]);
    }

    #[test]
    fn a_repeated_target_or_quad_is_recorded_once() {
        let mut list = DrawList::new();
        for _ in 0..2 {
            list.push(target());
            list.push(quad([32, 48], [16, 32], false));
            list.push(dot(2, 1, 7));
        }
        assert_eq!(list.len(), 4);
        // After a rewind nothing is assumed about what the list still holds.
        list.truncate(2);
        list.push(quad([32, 48], [16, 32], false));
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn a_surface_past_the_budget_is_skipped() {
        let huge = DrawRecord::Target(Target {
            surface: SURFACE,
            width: u16::MAX,
            height: u16::MAX,
            clip: [7, 7],
            frac_bits: 4,
        });
        let canvas = canvas(&[huge, dot(2, 1, 7)]);
        assert_eq!(canvas.surfaces().count(), 0);
        assert_eq!(read(&canvas, 2, 1, 7), None);
    }

    #[test]
    fn scanned_lines_keep_their_codes_and_follow_a_rewind() {
        let line = |line| Scan {
            line,
            address: SURFACE,
            dots: 2,
            code_bytes: 2,
            big_endian: true,
        };
        let mut list = DrawList::new();
        list.scan(line(5), &[1, 2, 3, 4]);
        let mark = list.mark();
        list.push(target());
        list.scan(line(6), &[5, 6, 7, 8]);
        let rows: Vec<_> = list.scans().collect();
        assert_eq!(
            rows,
            [(line(5), &[1, 2, 3, 4][..]), (line(6), &[5, 6, 7, 8][..])]
        );
        list.rewind(&mark);
        assert!(list.is_empty());
        assert_eq!(list.scans().count(), 1);
        list.scan(line(7), &[9, 9, 9, 9]);
        assert_eq!(list.scans().last(), Some((line(7), &[9, 9, 9, 9][..])));
        // Folding the records leaves the lines for the painter.
        list.push(target());
        Canvas::new(Scale::Two).resolve(&mut list);
        assert_eq!(list.scans().count(), 2);
        list.clear();
        assert_eq!(list.scans().count(), 0);
    }

    /// Dot (2, 1) holds code 7 on its left half over code 3.
    fn half_covered() -> Canvas {
        canvas(&[
            target(),
            quad([32, 48], [16, 32], false),
            dot(2, 1, 3),
            quad([32, 40], [16, 32], false),
            dot(2, 1, 7),
        ])
    }

    #[test]
    fn a_line_is_painted_in_colours_the_machine_showed() {
        // Dot 3 shows code 3 in colour 300: the witness for the right half.
        let native = [(0, 100), (0, 100), (7, 700), (3, 300)];
        let mut out = [0; 16];
        let drawn = Painter::new().line(&half_covered(), SURFACE, [0, 1], &native, &mut out);
        assert_eq!(drawn, 1);
        let row = [100, 100, 100, 100, 700, 300, 300, 300];
        assert_eq!(out[..8], row);
        assert_eq!(out[8..], row);
    }

    #[test]
    fn a_code_without_a_witness_takes_the_native_colour() {
        // Nothing on the line shows code 3.
        let native = [(0, 100), (0, 100), (7, 700), (9, 900)];
        let mut out = [0; 16];
        let _ = Painter::new().line(&half_covered(), SURFACE, [0, 1], &native, &mut out);
        assert_eq!(out[..8], [100, 100, 100, 100, 700, 700, 900, 900]);
    }

    #[test]
    fn a_code_shown_in_two_colours_is_no_witness() {
        let native = [(3, 301), (0, 100), (7, 700), (3, 300)];
        let mut out = [0; 16];
        let _ = Painter::new().line(&half_covered(), SURFACE, [0, 1], &native, &mut out);
        assert_eq!(out[..8], [301, 301, 100, 100, 700, 700, 300, 300]);
    }

    #[test]
    fn a_dot_the_canvas_cannot_vouch_for_is_native() {
        // The display read code 8 where the canvas remembers 7.
        let native = [(8, 800)];
        let mut out = [0; 4];
        let drawn = Painter::new().line(&half_covered(), SURFACE, [2, 1], &native, &mut out);
        assert_eq!((drawn, out), (0, [800; 4]));
        // An output that is too short is left alone.
        let mut short = [5; 3];
        assert_eq!(
            Painter::new().line(&half_covered(), SURFACE, [2, 1], &native, &mut short),
            0
        );
        assert_eq!(short, [5; 3]);
    }

    #[test]
    fn edges_are_half_open() {
        let square = [[0, 0], [16, 0], [16, 16], [0, 16]];
        assert!(covers(&square, 0, 0));
        assert!(covers(&square, 15, 15));
        assert!(!covers(&square, 16, 0));
        assert!(!covers(&square, 0, 16));
        // The same outline drawn the other way round.
        let reversed = [[0, 0], [0, 16], [16, 16], [16, 0]];
        assert!(covers(&reversed, 0, 0));
        assert!(!covers(&reversed, 16, 8));
    }
}
