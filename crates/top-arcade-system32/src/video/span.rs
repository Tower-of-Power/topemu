// SPDX-License-Identifier: MPL-2.0
//! Pending dots of the beam, drawn one line at a time.
//!
//! ## Fast path (docs/process/FAST-PATHS.md)
//! - **Replaces** [`Video::dot`], which decodes every register, name and
//!   window again for each dot.
//! - **Class:** Proved.
//! - **Guard:** VRAM, palette, mixer, display enable, tile bank and the
//!   object surfaces hold still across a span. `Hardware::scan` draws the
//!   pending dots before one of them changes, before the object service
//!   and at every public cut. A change therefore ends a span at the dot
//!   where the model would first see it. A byte of VRAM that no pending
//!   dot reads may change without that (`reach.rs`).
//! - **Check:** `spans_match_the_dots_of_the_model` and
//!   `painted_dots_match_the_mixer` here,
//!   `pending_dots_read_only_what_the_registers_tell` for `reach.rs`, and
//!   `pending_dots_keep_writes_in_beam_order` on the whole board.
//! - **Off switch:** `Board::advance`, which draws dot by dot.
//!
//! Every plane is linear in the dot, zoomed or not, so two positions of the
//! model give its start and step. Priorities are fixed within a span. The
//! planes are laid from the lowest to the highest, which leaves the best
//! two for the mixer. The palette windows, the fades and whether two planes
//! can blend are fixed too, so few dots need the whole mixer ([`Paint`]).

use super::mixer::{BACK, EMPTY, Paint};
use super::{HEIGHT, Video, WIDTH};
use core::ops::Range;

/// A transparent dot. A colour index has at most 14 bits.
const NONE: u16 = u16::MAX;
/// One source column.
const ONE: i64 = 1 << 20;

/// Whole source column of a position with 20 fraction bits.
pub(super) fn column(at: i64) -> usize {
    usize::try_from((at >> 20) & 1023).unwrap_or_default()
}

/// Where the layers are under the first dot of a span. The global flip
/// makes their columns go left.
#[derive(Clone, Copy)]
struct Run {
    x: usize,
    y: usize,
    left: bool,
}

impl Run {
    fn column(self, dot: usize) -> usize {
        if self.left {
            self.x - dot
        } else {
            self.x + dot
        }
    }

    /// The dots, out of `len`, that fall on a range of columns.
    fn dots(self, columns: &Range<usize>, len: usize) -> Range<usize> {
        let (start, end) = if self.left {
            let past = self.x + 1;
            (
                past.saturating_sub(columns.end),
                past.saturating_sub(columns.start),
            )
        } else {
            (
                columns.start.saturating_sub(self.x),
                columns.end.saturating_sub(self.x),
            )
        };
        let start = start.min(len);
        start..end.clamp(start, len)
    }
}

#[inline]
fn pack(plane: usize, index: u16) -> u32 {
    u32::try_from(plane).unwrap_or_default() << 16 | u32::from(index)
}

#[inline]
fn unpack(dot: u32) -> (usize, u16) {
    let [lo, hi, plane, _] = dot.to_le_bytes();
    (usize::from(plane), u16::from_le_bytes([lo, hi]))
}

/// Put the bytes of a tile row in the order the beam visits them, where
/// the middle two of each four change places.
fn visit(row: u64) -> u64 {
    row & 0xff00_00ff_ff00_00ff
        | (row & 0x00ff_0000_00ff_0000) >> 8
        | (row & 0x0000_ff00_0000_ff00) << 8
}

/// Fill a line from cells of `N` columns. `cell` takes the first column.
fn strip<const N: usize>(
    line: &mut [u16],
    mut at: i64,
    step: i64,
    cell: impl Fn(usize) -> [u16; N],
) {
    if step == ONE {
        let mut dot = 0;
        while dot < line.len() {
            let x = column(at);
            let count = (N - x % N).min(line.len() - dot);
            line[dot..dot + count].copy_from_slice(&cell(x / N * N)[x % N..][..count]);
            dot += count;
            at += ONE * i64::try_from(count).unwrap_or_default();
        }
        return;
    }
    let mut held = usize::MAX;
    let mut pens = [NONE; N];
    for dot in line {
        let x = column(at);
        if x / N != held {
            held = x / N;
            pens = cell(held * N);
        }
        *dot = pens[x % N];
        at += step;
    }
}

impl Video {
    /// Sixteen columns of one line of a background tile.
    fn tile(&self, tiles: &[u8], bank: u8, n: usize, x: usize, y: usize) -> [u16; 16] {
        let (name, row) = self.cell(bank, n, x, y);
        let row = &tiles[row % tiles.len()..][..8];
        let pens = visit(u64::from_be_bytes([
            row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[7],
        ]));
        let solid = self.solid(n, name);
        if pens == 0 && !solid {
            return [NONE; 16];
        }
        // The first column is the top nibble, or the lowest when flipped.
        let order = if name & 0x4000 == 0 { 15 } else { 0 };
        let mut dots = [NONE; 16];
        for (i, dot) in dots.iter_mut().enumerate() {
            let pen = (pens >> ((i ^ order) * 4) & 15) as u16;
            if solid || pen != 0 {
                *dot = (name & 0x1ff0) | pen;
            }
        }
        dots
    }

    /// Eight columns of one line of a character.
    fn character(&self, x: usize, y: usize) -> [u16; 8] {
        let (name, row) = self.glyph(x, y);
        let row = &self.ram.bytes()[row..][..4];
        let pens = u32::from_be_bytes([row[0], row[1], row[2], row[3]]);
        core::array::from_fn(|i| {
            let pen = (pens >> ((i ^ 7) * 4) & 15) as u16;
            if pen == 0 {
                NONE
            } else {
                ((name >> 9) << 4) | pen
            }
        })
    }

    /// Draw one plane, or report that it is off.
    fn plane(&self, tiles: &[u8], bank: u8, plane: usize, run: Run, line: &mut [u16]) -> bool {
        let straight = (
            i64::try_from(run.x).unwrap_or_default() * ONE,
            if run.left { -ONE } else { ONE },
        );
        match plane {
            0 => {
                if !self.text_shown() {
                    return false;
                }
                strip(line, straight.0, straight.1, |x| self.character(x, run.y));
            }
            5 => {
                if !self.bitmap_shown() {
                    return false;
                }
                strip::<16>(line, straight.0, straight.1, |x| {
                    core::array::from_fn(|i| self.bitmap_pen(x + i, run.y).unwrap_or(NONE))
                });
                self.clip(4, run, line);
            }
            _ => {
                let n = plane - 1;
                if !self.shown(n) {
                    return false;
                }
                let (at, y) = self.place(n, run.x, run.y);
                let step = if line.len() > 1 {
                    self.place(n, run.column(1), run.y).0 - at
                } else {
                    0
                };
                strip(line, at, step, |x| self.tile(tiles, bank, n, x, y));
                self.clip(n, run, line);
            }
        }
        true
    }

    fn clip(&self, n: usize, run: Run, line: &mut [u16]) {
        let Some((selected, outside)) = self.gate(n) else {
            return;
        };
        let mut inside = [false; WIDTH];
        for i in (0..5).filter(|i| selected & (1 << i) != 0) {
            inside[run.dots(&self.columns(i, run.y), line.len())].fill(true);
        }
        for (dot, inside) in line.iter_mut().zip(inside) {
            if inside == outside {
                *dot = NONE;
            }
        }
    }

    /// Lit dots of beam line `y` from column `x`.
    fn span(&self, tiles: &[u8], bank: u8, x: usize, y: usize, out: &mut [[u8; 3]]) {
        let run = if self.reg(0) & 512 == 0 {
            Run { x, y, left: false }
        } else {
            Run {
                x: usize::from(self.width()) - 1 - x,
                y: HEIGHT - 1 - y,
                left: true,
            }
        };
        let mixer = self.mixer();
        let backdrop = self.backdrop(run.y);
        let mut top = [pack(BACK, backdrop); WIDTH];
        let mut next = [pack(EMPTY, backdrop); WIDTH];
        let mut line = [NONE; WIDTH];
        let line = &mut line[..out.len()];
        for plane in mixer.order() {
            if !self.plane(tiles, bank, plane, run, line) {
                continue;
            }
            for ((top, next), &index) in top.iter_mut().zip(&mut next).zip(&*line) {
                // All ones if the plane shows, so that no store is conditional.
                let shows = u32::from(index == NONE).wrapping_sub(1);
                *next ^= (*next ^ *top) & shows;
                *top ^= (*top ^ pack(plane, index)) & shows;
            }
        }
        let objects = self.object_row(y);
        let paint = Paint::new(&mixer);
        for (i, ((rgb, &top), &next)) in out.iter_mut().zip(&top).zip(&next).enumerate() {
            *rgb = paint.dot(unpack(top), unpack(next), objects.at(x + i));
        }
    }

    /// Draw the dots the beam has passed since the last call.
    pub fn scan(&mut self, tiles: &[u8], display: bool, bank: u8, beam: usize) {
        let beam = beam.min(WIDTH * HEIGHT);
        while self.drawn < beam {
            let (x, y) = (self.drawn % WIDTH, self.drawn / WIDTH);
            let count = (WIDTH - x).min(beam - self.drawn);
            let lit = if display {
                usize::from(self.width()).saturating_sub(x).min(count)
            } else {
                0
            };
            let mut out = [[0; 3]; WIDTH];
            if lit > 0 {
                self.span(tiles, bank, x, y, &mut out[..lit]);
            }
            assert!(
                self.frame
                    .write(self.drawn * 3, out[..count].as_flattened())
            );
            self.drawn += count;
        }
    }

    /// Take the beam position of a restored or finished field as drawn.
    pub fn seek(&mut self, beam: usize) {
        self.drawn = beam.min(WIDTH * HEIGHT);
    }
}
