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

impl Line {
    /// Coverage of pixel `x`.
    pub(crate) fn coverage(&self, x: i32, left_major: bool) -> Coverage {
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
