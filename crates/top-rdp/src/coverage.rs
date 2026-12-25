// SPDX-License-Identifier: MPL-2.0
//! Coverage: which of eight samples of a pixel are inside the edges.
//!
//! All rules are `reference` \[4] unless marked otherwise.
//!
//! 1. A pixel has two samples on each of its four quarter lines, in a
//!    checkerboard: at quarter pixels 0 and 2 on quarter lines 0 and 2, at 1
//!    and 3 on the others.
//! 2. A sample is covered when it is not left of the left edge and is left of
//!    the right edge, with both edges rounded up to a quarter pixel.
//! 3. The coverage of a pixel is the number of covered samples, 0 to 8. The
//!    sample at the upper left decides alone when antialiasing is off.
//! 4. Shade and depth belong to the upper left corner of a pixel. In a partly
//!    covered pixel they are moved to its first covered sample, taken from
//!    the top and then from the left. S, T and W are not moved.
//! 5. What is stored is coverage minus one, in three bits. The sum with the
//!    stored coverage decides whether a pixel wraps, that is, whether the
//!    primitives drawn so far fill it.

use core::ops::Range;

use crate::edge::{Line, ROWS};

/// Coverage of one pixel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Coverage {
    /// Covered samples, 0 to 8.
    pub count: i32,
    /// The sample at the upper left is covered.
    pub corner: bool,
    /// First covered sample, in quarter pixels.
    pub x: i32,
    pub y: i32,
}

impl Coverage {
    /// All samples are covered.
    const FULL: Self = Self {
        count: 8,
        corner: true,
        x: 0,
        y: 0,
    };
}

impl Line {
    /// The pixels that are covered in full, without those at the edges.
    pub(crate) fn inside(&self, left_major: bool) -> Range<i32> {
        if self.dead.contains(&true) {
            return 0..0;
        }
        let (left, right) = if left_major {
            (&self.major, &self.minor)
        } else {
            (&self.minor, &self.major)
        };
        // The samples of a pixel are in its four quarters.
        let from = left
            .iter()
            .fold(i32::MIN, |from, edge| from.max((edge + 1) >> 1));
        let to = right
            .iter()
            .fold(i32::MAX, |to, edge| to.min((edge + 1) >> 1));
        (from + 3) >> 2..to >> 2
    }

    /// Coverage of pixel `x`, where `inside` comes from [`Line::inside`].
    pub(crate) fn covered(&self, inside: &Range<i32>, x: i32, left_major: bool) -> Coverage {
        if inside.contains(&x) {
            Coverage::FULL
        } else {
            self.coverage(x, left_major)
        }
    }

    /// Coverage of pixel `x`.
    fn coverage(&self, x: i32, left_major: bool) -> Coverage {
        let (left, right) = if left_major {
            (&self.major, &self.minor)
        } else {
            (&self.minor, &self.major)
        };
        let mut out = Coverage::default();
        for row in 0..ROWS {
            if self.dead[row] {
                continue;
            }
            let (from, to) = ((left[row] + 1) >> 1, (right[row] + 1) >> 1);
            for column in [row as i32 & 1, (row as i32 & 1) + 2] {
                let sample = 4 * x + column;
                if sample < from || sample >= to {
                    continue;
                }
                if out.count == 0 {
                    (out.x, out.y) = (column, row as i32);
                    out.corner = column == 0 && row == 0;
                }
                out.count += 1;
            }
        }
        out
    }
}

/// How the stored coverage changes, bits 9..8 of the mode word.
#[must_use]
pub(crate) const fn stored(mode: u32, blended: bool, count: i32, memory: i32) -> i32 {
    match mode {
        // Clamp: the sum stops at full. Unblended pixels replace the value.
        0 => {
            let sum = if blended { count + memory } else { count - 1 };
            if sum & 8 == 0 { sum & 7 } else { 7 }
        }
        // Wrap.
        1 => (count + memory) & 7,
        // Always full.
        2 => 7,
        // Keep.
        _ => memory,
    }
}

#[cfg(test)]
mod tests {
    use super::{Coverage, Line};

    /// Pixels inside are those that the samples say are covered.
    #[test]
    fn inside_is_full() {
        for left_major in [false, true] {
            for shift in 0..64 {
                let mut line = Line {
                    major: [40, 40 + shift, 41, 43],
                    minor: [130, 131, 130 - shift, 135],
                    ..Line::default()
                };
                if !left_major {
                    core::mem::swap(&mut line.major, &mut line.minor);
                }
                let inside = line.inside(left_major);
                let mut full = 0;
                for x in 0..24 {
                    let coverage = line.coverage(x, left_major);
                    assert_eq!(
                        line.covered(&inside, x, left_major),
                        coverage,
                        "{shift} {x}"
                    );
                    full += i32::from(coverage == Coverage::FULL);
                }
                assert!((full - inside.len() as i32).abs() <= 1, "{shift}");
                line.dead[2] = true;
                assert!(line.inside(left_major).is_empty());
            }
        }
    }
}
