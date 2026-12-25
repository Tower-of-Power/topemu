// SPDX-License-Identifier: MPL-2.0
//! How far apart the two eyes show the same thing.
//!
//! # Overview
//!
//! Some parts of a picture have no origin that both eyes share. The processor
//! can draw into the frame buffer, and a game can use one world for each eye.
//! The two pictures still agree: what the left eye sees at `x`, the right one
//! sees at `x + d`. This finds `d`, the disparity, for each block of 8 by 8
//! dots of the left picture. It is below zero in front of the display and above
//! zero behind it. The method is a plain block match of our own.
//!
//! # Behaviour
//!
//! 1. For each shift up to [`REACH`] either way, the dots that have light in
//!    the left picture and the same level in the right one are counted, over
//!    the block and the eight around it.
//! 2. The shift with the most counts, and of several the one nearest to zero,
//!    is the disparity. That of the last frame stays unless the new one is
//!    better by an eighth of the dots that have light. So a colour does not
//!    flicker.
//! 3. A block in which less than half of the dots with light agree has none.

use alloc::{vec, vec::Vec};

use super::{HEIGHT, WIDTH};

const DOTS: usize = WIDTH as usize;
const COLUMNS: usize = DOTS / 8;
const ROWS: usize = HEIGHT as usize / 8;
/// The largest disparity either way.
pub(super) const REACH: usize = 40;
const SHIFTS: usize = 2 * REACH + 1;
/// Blocks to the left and right in which a dot of the right eye is looked for.
const NEAR: usize = REACH / 8;

/// Dots of a block that agree at each shift.
type Counts = [u16; SHIFTS];

pub(super) struct Depth {
    /// For each block, the index of its shift.
    blocks: Vec<Option<usize>>,
    counts: Vec<Counts>,
    lit: Vec<u16>,
}

/// Bit 0 of each byte that is not zero. Bytes are below 8.
const fn marked(bytes: u64) -> u64 {
    (bytes | bytes >> 1 | bytes >> 2) & 0x0101_0101_0101_0101
}

fn eight(levels: &[u8]) -> u64 {
    levels
        .first_chunk()
        .map_or(0, |bytes| u64::from_le_bytes(*bytes))
}

impl Depth {
    pub(super) fn new() -> Self {
        Self {
            blocks: vec![None; COLUMNS * ROWS],
            counts: vec![[0; SHIFTS]; COLUMNS * ROWS],
            lit: vec![0; COLUMNS * ROWS],
        }
    }

    pub(super) fn forget(&mut self) {
        self.blocks.fill(None);
    }

    /// Match the levels of the left and the right picture.
    pub(super) fn update(&mut self, [left, right]: [&[u8]; 2]) {
        self.count(left, right);
        for block in 0..self.blocks.len() {
            let [column, row] = [block % COLUMNS, block / COLUMNS];
            let mut lit = 0;
            let mut counts = [0; SHIFTS];
            for y in row.saturating_sub(1)..(row + 2).min(ROWS) {
                for x in column.saturating_sub(1)..(column + 2).min(COLUMNS) {
                    let at = y * COLUMNS + x;
                    lit += self.lit[at];
                    for (sum, count) in counts.iter_mut().zip(&self.counts[at]) {
                        *sum += count;
                    }
                }
            }
            if let Some(last) = self.blocks[block] {
                counts[last] += lit / 8;
            }
            let mut best = REACH;
            for away in 1..=REACH {
                for shift in [REACH - away, REACH + away] {
                    if counts[shift] > counts[best] {
                        best = shift;
                    }
                }
            }
            self.blocks[block] = (lit != 0 && counts[best] * 2 >= lit).then_some(best);
        }
    }

    /// Behaviour 1 for each block alone.
    fn count(&mut self, left: &[u8], right: &[u8]) {
        self.lit.fill(0);
        self.counts.fill([0; SHIFTS]);
        // A level that no dot has surrounds the right picture.
        let mut wide = [4; DOTS + 2 * REACH];
        for (y, (left, right)) in left
            .chunks_exact(DOTS)
            .zip(right.chunks_exact(DOTS))
            .enumerate()
        {
            wide[REACH..REACH + DOTS].copy_from_slice(right);
            for (column, dots) in left.chunks_exact(8).enumerate() {
                let dots = eight(dots);
                let lit = marked(dots);
                if lit == 0 {
                    continue;
                }
                let block = y / 8 * COLUMNS + column;
                self.lit[block] += ones(lit);
                let places = wide[column * 8..].windows(8);
                for (count, place) in self.counts[block].iter_mut().zip(places) {
                    *count += ones(lit & !marked(dots ^ eight(place)));
                }
            }
        }
    }

    /// The disparity at a dot of the left eye.
    pub(super) fn at(&self, dot: usize) -> Option<i32> {
        let shift = self.blocks[dot / DOTS / 8 * COLUMNS + dot % DOTS / 8]?;
        Some(i32::try_from(shift).ok()? - i32::try_from(REACH).ok()?)
    }

    /// The dot of the left eye that shows what the right one sees at `dot`.
    pub(super) fn left_of(&self, dot: usize, levels: [&[u8]; 2]) -> Option<usize> {
        let [x, start] = [dot % DOTS, dot - dot % DOTS];
        let first = start / DOTS / 8 * COLUMNS;
        let column = x / 8;
        (0..=NEAR)
            .flat_map(|away| [column.checked_sub(away), Some(column + away)])
            .flatten()
            .filter(|&column| column < COLUMNS)
            .find_map(|column| {
                let shift = self.blocks[first + column]?;
                let left = (x + REACH).checked_sub(shift)?;
                let same = left / 8 == column && levels[0][start + left] == levels[1][dot];
                same.then_some(start + left)
            })
    }
}

fn ones(bits: u64) -> u16 {
    u16::try_from(bits.count_ones()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: usize = DOTS * HEIGHT as usize;

    /// Something without a pattern that repeats.
    fn noise(at: usize) -> u8 {
        let mixed = at.wrapping_mul(0x9e37_79b9) >> 13 ^ at >> 3;
        u8::try_from(mixed & 3).unwrap()
    }

    /// A picture of noise in columns 80 to 239, and the same `by` dots to the
    /// right.
    fn eyes(by: usize) -> [Vec<u8>; 2] {
        let mut left = vec![0; ALL];
        let mut right = vec![0; ALL];
        for at in (0..ALL).filter(|at| (80..240).contains(&(at % DOTS))) {
            left[at] = noise(at);
            right[at - 40 + by] = noise(at);
        }
        [left, right]
    }

    #[test]
    fn a_shift_is_found_in_both_directions() {
        for by in [0, 27, 40, 53, 80] {
            let [left, right] = eyes(by);
            let mut depth = Depth::new();
            depth.update([&left, &right]);
            let expected = i32::try_from(by).unwrap() - 40;
            let dot = 100 * DOTS + 160;
            assert_eq!(depth.at(dot), Some(expected));
            assert_eq!(depth.at(100 * DOTS + 300), None);
            let seen = dot + by - 40;
            assert_eq!(depth.left_of(seen, [&left, &right]), Some(dot));
        }
    }

    #[test]
    fn a_plain_surface_is_at_the_display_and_a_tie_keeps_the_last() {
        let plain = vec![2; ALL];
        let mut depth = Depth::new();
        depth.update([&plain, &plain]);
        let dot = 100 * DOTS + 160;
        assert_eq!(depth.at(dot), Some(0));
        let [left, right] = eyes(45);
        depth.update([&left, &right]);
        assert_eq!(depth.at(dot), Some(5));
        depth.update([&plain, &plain]);
        assert_eq!(depth.at(dot), Some(5));
        depth.forget();
        depth.update([&plain, &plain]);
        assert_eq!(depth.at(dot), Some(0));
    }

    #[test]
    fn pictures_that_do_not_agree_have_no_depth() {
        let [left, _] = eyes(40);
        let mut depth = Depth::new();
        depth.update([&left, &vec![0; ALL]]);
        assert_eq!(depth.at(100 * DOTS + 160), None);
    }
}
