// SPDX-License-Identifier: MPL-2.0
//! Repeats the VDP layer mux with replacement pixels.
//!
//! The priority and shadow/highlight rules are those documented in the header
//! of `crates/top-vdp/src/lib.rs`.
use crate::{
    Journal, Scale,
    journal::{FLIP_X, FLIP_Y, PatternFetch, Record},
    stamp::{CellImage, Cells, HdCell, nibble},
    vram::Vram,
};
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use top_bus::av::{Layer, PixelCode, md_layers::MuxDot};

const WIDTH: usize = 320;
/// Planes are fetched from 16 dots left of the picture to 15 dots past it.
const PLANE: usize = WIDTH + 48;
const LEFT: i32 = 16;
const NONE: u32 = u32::MAX;

/// A fetched pattern with finer pixels.
struct Pattern {
    cell: Arc<HdCell>,
    x: i32,
    row: usize,
    attributes: u16,
}

impl Pattern {
    fn upper(&self) -> u8 {
        self.attributes.to_be_bytes()[0] >> 1 & 0x70
    }
    fn column(&self, x: u16) -> usize {
        usize::try_from(i32::from(x) - self.x).unwrap_or(0).min(7)
    }
    /// Mux input of the native dot.
    fn native(&self, x: u16) -> u8 {
        let flip = |v, bit| if self.attributes & bit == 0 { v } else { 7 - v };
        self.upper()
            | nibble(
                &self.cell.native,
                flip(self.column(x), FLIP_X),
                flip(self.row, FLIP_Y),
            )
    }
    fn sample(&self, x: u16, (i, j): (usize, usize), s: usize) -> u8 {
        let flip = |v, bit| {
            if self.attributes & bit == 0 {
                v
            } else {
                8 * s - 1 - v
            }
        };
        let column = flip(self.column(x) * s + i, FLIP_X);
        let row = flip(self.row * s + j, FLIP_Y);
        self.upper() | self.cell.pixels[row * 8 * s + column]
    }
}

/// Sprite line buffer: the first opaque pixel of a dot wins.
struct SpriteLine {
    line: Option<u16>,
    opaque: [bool; WIDTH],
    winner: [u32; WIDTH],
    /// First pattern that is transparent at the dot but may cover part of it.
    fringe: [u32; WIDTH],
}

impl SpriteLine {
    const EMPTY: Self = Self {
        line: None,
        opaque: [false; WIDTH],
        winner: [NONE; WIDTH],
        fringe: [NONE; WIDTH],
    };
}

/// A native dot replaced by `S × S` codes, row by row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Patch<'a> {
    pub line: u16,
    pub x: u16,
    /// Active dots of the line the dot belongs to.
    pub columns: u16,
    pub codes: &'a [PixelCode],
}

/// Follows Word RAM cells through one session. Create a new one after any
/// change of timeline.
pub struct Compositor {
    scale: Scale,
    cells: Cells,
    start: Option<Box<CellImage>>,
    vram: Vram,
    palette: Box<[u16; 64]>,
    patterns: Vec<Pattern>,
    planes: [[u32; PLANE]; 2],
    sprites: Box<[SpriteLine; 2]>,
    dots: Vec<[u16; 3]>,
    codes: Vec<PixelCode>,
    mismatch: bool,
}

impl Compositor {
    /// `word_ram` is the Main CPU address of Word RAM.
    #[must_use]
    pub fn new(scale: Scale, word_ram: u32) -> Self {
        Self {
            scale,
            cells: Cells::new(),
            start: None,
            vram: Vram::new(word_ram),
            palette: Box::new([0; 64]),
            patterns: Vec::new(),
            planes: [[NONE; PLANE]; 2],
            sprites: Box::new([SpriteLine::EMPTY; 2]),
            dots: Vec::new(),
            codes: Vec::new(),
            mismatch: false,
        }
    }

    #[must_use]
    pub const fn scale(&self) -> Scale {
        self.scale
    }

    /// Consume the journal of one field. `picture` is `false` when nothing
    /// will show it: origins are still followed.
    pub fn resolve(&mut self, journal: &mut Journal, picture: bool) {
        self.patterns.clear();
        self.planes = [[NONE; PLANE]; 2];
        for sprites in self.sprites.iter_mut() {
            sprites.line = None;
        }
        self.dots.clear();
        self.codes.clear();
        self.mismatch = false;
        for record in journal.records.drain(..) {
            match record {
                Record::StampStart(image) => self.start = Some(image),
                Record::StampEnd(end) => {
                    let start = self.start.take();
                    self.cells.apply(start.as_deref(), &end, self.scale);
                }
                Record::Push {
                    source,
                    value,
                    count,
                } => self.vram.push(&self.cells, source, value, count),
                Record::Pop { vram, complete } => self.vram.pop(vram, complete),
                Record::Clear(address) => self.vram.clear(address),
                Record::Palette(palette) => self.palette = palette,
                Record::Fetch(fetch) if picture => self.fetch(&fetch),
                Record::Dot(dot) if picture => self.dot(&dot),
                Record::Fetch(_) | Record::Dot(_) => {}
            }
        }
    }

    /// Dots that differ from the native picture. Empty if the repeated mux
    /// disagreed with the machine anywhere in the field.
    pub fn patches(&self) -> impl Iterator<Item = Patch<'_>> {
        let size = self.scale.factor().pow(2);
        let shown = if self.mismatch { 0 } else { self.dots.len() };
        self.dots[..shown]
            .iter()
            .zip(self.codes.chunks_exact(size))
            .map(|(&[line, x, columns], codes)| Patch {
                line,
                x,
                columns,
                codes,
            })
    }

    fn fetch(&mut self, fetch: &PatternFetch) {
        let x = i32::from(fetch.x);
        let index = fetch
            .tile
            .and_then(|tile| self.vram.tile(tile))
            .map_or(NONE, |cell| {
                self.patterns.push(Pattern {
                    cell: cell.clone(),
                    x,
                    row: usize::from(fetch.row & 7),
                    attributes: fetch.attributes,
                });
                u32::try_from(self.patterns.len() - 1).unwrap_or(NONE)
            });
        let plane = match fetch.layer {
            Layer::PlaneA | Layer::Window => 0,
            Layer::PlaneB => 1,
            Layer::Sprite(_) => return self.sprite(fetch, x, index),
        };
        for at in x + LEFT..x + LEFT + 8 {
            if let Some(slot) = usize::try_from(at)
                .ok()
                .and_then(|at| self.planes[plane].get_mut(at))
            {
                *slot = index;
            }
        }
    }

    fn sprite(&mut self, fetch: &PatternFetch, x: i32, index: u32) {
        let line = &mut self.sprites[usize::from(fetch.line & 1)];
        if line.line != Some(fetch.line) {
            *line = SpriteLine::EMPTY;
            line.line = Some(fetch.line);
        }
        if fetch.masked {
            return;
        }
        for i in 0..8_u8 {
            let Some(at) = usize::try_from(x + i32::from(i))
                .ok()
                .filter(|&at| at < WIDTH && !line.opaque[at])
            else {
                continue;
            };
            let column = if fetch.attributes & FLIP_X == 0 {
                i
            } else {
                7 - i
            };
            if fetch.pixels >> (28 - 4 * column) & 15 != 0 {
                line.opaque[at] = true;
                line.winner[at] = index;
            } else if line.fringe[at] == NONE {
                line.fringe[at] = index;
            }
        }
    }

    fn dot(&mut self, dot: &MuxDot) {
        let x = usize::from(dot.x);
        if x >= WIDTH {
            return;
        }
        let pattern = |index: u32| self.patterns.get(index as usize);
        let matched = |index: u32, input: u8| pattern(index).filter(|p| p.native(dot.x) == input);
        let plane = |plane: usize, input| {
            matched(self.planes[plane][x + LEFT.unsigned_abs() as usize], input)
        };
        let (a, b) = (plane(0, dot.plane_a), plane(1, dot.plane_b));
        let sprites = &self.sprites[usize::from(dot.at.line & 1)];
        let (mut sprite, mut fringe) = (None, None);
        // The buffer must agree with the mux about who covers this dot.
        if sprites.line == Some(dot.at.line) && sprites.opaque[x] == (dot.sprite & 15 != 0) {
            sprite = matched(sprites.winner[x], dot.sprite);
            fringe = pattern(sprites.fringe[x]);
        }
        if a.is_none() && b.is_none() && sprite.is_none() && fringe.is_none() {
            return;
        }
        let code = |[a, b, s]: [u8; 3]| {
            let (index, gain) = mix([a, b, s], dot.backdrop, dot.shadow_highlight);
            PixelCode(u32::from(self.palette[usize::from(index)]) | gain << 16)
        };
        let native = code([dot.plane_a, dot.plane_b, dot.sprite]);
        if native.0 != dot.code.0 & !PixelCode::MD_TRANSPARENT {
            self.mismatch = true;
            return;
        }
        let s = self.scale.factor();
        let mut finer = false;
        let first = self.codes.len();
        for j in 0..s {
            for i in 0..s {
                let sample =
                    |p: Option<&Pattern>, native| p.map_or(native, |p| p.sample(dot.x, (i, j), s));
                let edge = sample(fringe, 0);
                let s = if edge.trailing_zeros() >= 4 {
                    sample(sprite, dot.sprite)
                } else {
                    edge
                };
                let code = code([sample(a, dot.plane_a), sample(b, dot.plane_b), s]);
                finer |= code != native;
                self.codes.push(code);
            }
        }
        if finer {
            self.dots.push([dot.at.line, dot.x, dot.columns]);
        } else {
            self.codes.truncate(first);
        }
    }
}

/// CRAM index and DAC gain (0 normal, 1 shadow, 2 highlight) of a dot.
fn mix([a, b, s]: [u8; 3], backdrop: u8, shadow_highlight: bool) -> (u8, u32) {
    let opaque = |v: u8| v & 15 != 0;
    let high = |v: u8| opaque(v) && v & 64 != 0;
    let plane = if high(a) {
        a
    } else if high(b) {
        b
    } else if opaque(a) {
        a
    } else if opaque(b) {
        b
    } else {
        backdrop
    } & 63;
    let sprite = opaque(s) && (high(s) || !(high(a) || high(b)));
    if !shadow_highlight {
        return (if sprite { s & 63 } else { plane }, 0);
    }
    // Transparent plane pixels still carry their priority here.
    let shadow = (a | b) & 64 == 0;
    match s & 63 {
        _ if !sprite => (plane, u32::from(shadow)),
        63 => (plane, 1),
        62 => (plane, if shadow { 0 } else { 2 }),
        index @ (14 | 30 | 46) => (index, 0),
        index => (index, u32::from(shadow && !high(s))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vram::tests::cell;
    use top_bus::av::Position;

    fn dot(plane_a: u8, sprite: u8, code: u32) -> MuxDot {
        MuxDot {
            at: Position { line: 4, h: 0 },
            x: 2,
            columns: 320,
            plane_a,
            plane_b: 0,
            sprite,
            backdrop: 0,
            shadow_highlight: false,
            code: PixelCode(code),
        }
    }

    /// Plane A shows the test cell at the left edge, on its row 1. Dot 2 of that
    /// row is the high nibble of byte 5, so 0.
    fn compositor(edge: u8) -> Compositor {
        let mut all = Compositor::new(Scale::Two, 0x20_0000);
        let mut cell = cell();
        // Row 1, dot 2, lower right sample.
        cell.pixels[3 * 16 + 5] = edge;
        all.patterns.push(Pattern {
            cell: Arc::new(cell),
            x: 0,
            row: 1,
            attributes: 0,
        });
        all.planes[0][16..24].fill(0);
        all.palette[7] = 0xe00;
        all.palette[9] = 0x00e;
        all
    }

    #[test]
    fn a_finer_plane_pixel_replaces_part_of_a_dot() {
        let mut all = compositor(7);
        all.dot(&dot(0, 0, 0));
        let patches: Vec<_> = all.patches().collect();
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].codes, [0, 0, 0, 0xe00].map(PixelCode));
    }

    #[test]
    fn an_opaque_sprite_hides_the_finer_plane() {
        let mut all = compositor(7);
        all.dot(&dot(0, 9, 0x00e));
        assert_eq!(all.patches().count(), 0);
        assert!(!all.mismatch);
    }

    #[test]
    fn a_mux_disagreement_drops_the_field() {
        let mut all = compositor(7);
        all.dot(&dot(0, 0, 0));
        all.dot(&dot(0, 0, 0x222));
        assert_eq!(all.patches().count(), 0);
    }

    #[test]
    fn an_input_the_pattern_did_not_supply_stays_native() {
        let mut all = compositor(7);
        all.dot(&dot(3, 0, 0));
        assert_eq!(all.patches().count(), 0);
        assert!(!all.mismatch);
    }

    #[test]
    fn the_mux_orders_layers_and_gain() {
        assert_eq!(mix([1, 0x42, 3], 0, false), (2, 0));
        assert_eq!(mix([1, 2, 0x43], 0, false), (3, 0));
        assert_eq!(mix([1, 2, 63], 0, true), (1, 1));
        assert_eq!(mix([0x41, 2, 0x7e], 0, true), (1, 2));
        assert_eq!(mix([0, 0, 0], 5, true), (5, 1));
    }
}
