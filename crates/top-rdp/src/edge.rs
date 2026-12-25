// SPDX-License-Identifier: MPL-2.0
//! Edge walker: from a primitive to one span per line.
//!
//! All rules are `reference` \[4] unless marked otherwise.
//!
//! 1. The walker works in quarter lines. It starts at `yh` rounded down to a
//!    whole line, and both edges start there. When it reaches `ym`, the minor
//!    edge continues from the low edge's own position and slope. Each quarter
//!    line adds a quarter of the slope. Bit 0 of positions and steps is zero.
//! 2. A quarter line is drawn from the larger of `yh` and the upper scissor
//!    bound up to, not including, the smaller of `yl` and the lower bound.
//! 3. An edge position is cut to quarter pixels plus a sticky bit that is set
//!    when anything was cut. The unit here is one eighth of a pixel.
//! 4. Each position is then clamped to the scissor. A quarter line whose
//!    edges crossed before the clamp, compared in quarter pixels, is dead.
//! 5. The span of a line goes from the outermost major position of its live
//!    quarter lines to the outermost minor one, in whole pixels, both ends
//!    included. A line is drawn if it has a live quarter line and if not all
//!    eight positions were clamped on the same side.
//! 6. With the field bit of the scissor set, only lines of one parity are
//!    drawn (`doc-verified` \[2]).
//! 7. Attributes are taken where the major edge crosses quarter line 3, if the
//!    major edge moves away from the span, or quarter line 0 otherwise. In the
//!    first case three quarters of `de - dy` are added, which brings the value
//!    back to the upper side of the line. The sign is that of the 30-bit
//!    slope. \[4] looks at bit 31 of the word, which is the same in a command
//!    whose slope is sign-extended.
//! 8. The value is then moved from the edge to the left side of its pixel by
//!    the eight fraction bits of the edge. Copy mode leaves that out.
//! 9. Along the major edge each line adds `de`, also on lines above the
//!    scissor. Those lines take one clock each (`doc-verified` \[2]).

use crate::command::{Rectangle, SCISSOR_FIELD, SCISSOR_ODD, scissor};
use crate::primitive::{ATTRIBUTES, Primitive};
use top_state::pod_struct;

/// Quarter lines in a line.
pub(crate) const ROWS: usize = 4;

/// One line of a primitive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Line {
    pub y: i32,
    /// The line has pixels to draw. When not, the other fields mean nothing.
    pub visible: bool,
    /// Pixel at the major edge, where drawing starts.
    pub first: i32,
    /// Pixel at the minor edge.
    pub last: i32,
    /// Pixel that `values` belongs to; the scissor does not move it.
    pub origin: i32,
    /// Edge positions of each quarter line in eighths of a pixel.
    pub major: [i32; ROWS],
    pub minor: [i32; ROWS],
    /// Quarter lines that draw nothing.
    pub dead: [bool; ROWS],
    /// Attribute values at `origin`.
    pub values: [i32; ATTRIBUTES],
}

impl Default for Line {
    fn default() -> Self {
        Self::blank()
    }
}

impl Line {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            y: 0,
            visible: false,
            first: 0,
            last: 0,
            origin: 0,
            major: [0; ROWS],
            minor: [0; ROWS],
            dead: [false; ROWS],
            values: [0; ATTRIBUTES],
        }
    }
}

/// Walks the lines of a primitive from top to bottom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Walker {
    pub primitive: Primitive,
    /// The word of `SetScissor` when the primitive started.
    scissor: u64,
    /// Copy mode (rule 8).
    copy: bool,
    /// Next line.
    line: i32,
    /// Edge positions at the start of the next line.
    major: i32,
    minor: i32,
    /// The minor edge is the low edge now. An edge walk that starts below
    /// `ym` stays on the middle edge.
    low: bool,
    /// Attribute values at the major edge on the next line.
    values: [i32; ATTRIBUTES],
}

impl Default for Walker {
    fn default() -> Self {
        Self::blank()
    }
}

impl Walker {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            primitive: Primitive::blank(),
            scissor: 0,
            copy: false,
            line: 0,
            major: 0,
            minor: 0,
            low: false,
            values: [0; ATTRIBUTES],
        }
    }
}

/// Sign-extends a 28-bit edge position. Positions wrap at that width.
const fn position(x: i32) -> i32 {
    (x << 4) >> 4
}

/// An edge position clamped to the scissor.
struct Clamped {
    x: i32,
    under: bool,
    over: bool,
}

fn clamp(x: i32, area: Rectangle) -> Clamped {
    let sticky = i32::from(x & 0x3fff != 0);
    let x = position(x) >> 14 << 1 | sticky;
    let (low, high) = (i32::from(area.xh) << 1, i32::from(area.xl) << 1);
    let under = x < low;
    let x = x.max(low);
    let over = x >= high;
    Clamped {
        x: if over { high } else { x },
        under,
        over,
    }
}

impl Line {
    /// Whether the pixels are inside the scissor's range. A saved state is
    /// checked with this, so that a line has an end.
    pub(crate) fn is_valid(&self) -> bool {
        let inside = |value: &i32| (0..=0x1fff).contains(value);
        [self.first, self.last]
            .iter()
            .chain(&self.major)
            .chain(&self.minor)
            .all(inside)
    }
}

impl Walker {
    /// Starts a primitive. `scissor` is the word of the last `SetScissor`.
    #[must_use]
    pub fn new(primitive: Primitive, scissor: u64, copy: bool) -> Self {
        Self {
            line: primitive.yh >> 2,
            major: primitive.major.x & !1,
            minor: primitive.middle.x & !1,
            low: false,
            values: primitive.start,
            primitive,
            scissor,
            copy,
        }
    }

    /// Upper and lower bound in quarter lines (rule 2).
    fn bounds(&self) -> (i32, i32) {
        let area = scissor(self.scissor);
        (
            self.primitive.yh.max(i32::from(area.yh)),
            self.primitive.yl.min(i32::from(area.yl)),
        )
    }

    /// The major edge moves away from the span (rule 7).
    fn offset(&self) -> bool {
        (self.primitive.major.dxdy < 0) == self.primitive.left_major
    }

    /// Attribute values at the pixel under the major edge (rules 7 and 8).
    fn sample(&self, x: i32) -> [i32; ATTRIBUTES] {
        let fraction = x >> 8 & 0xff;
        core::array::from_fn(|index| {
            let mut value = self.values[index] & !0x1ff;
            if self.offset() {
                let [de, dy] =
                    [self.primitive.de, self.primitive.dy].map(|slope| slope[index] & !0x1ff);
                value = value
                    .wrapping_add(de.wrapping_sub(de >> 2))
                    .wrapping_sub(dy.wrapping_sub(dy >> 2));
            }
            if !self.copy {
                let step = self.primitive.dx[index] >> 8 & !1;
                value = value.wrapping_sub(fraction.wrapping_mul(step));
            }
            value & !0x3ff
        })
    }

    /// The next line, or `None` after the last one.
    pub fn next_line(&mut self) -> Option<Line> {
        let (top, bottom) = self.bounds();
        if 4 * self.line >= bottom {
            return None;
        }
        let area = scissor(self.scissor);
        let left = self.primitive.left_major;
        let mut line = Line {
            y: self.line,
            ..Line::default()
        };
        let (mut first, mut last) = if left { (0xfff, 0) } else { (0, 0xfff) };
        let (mut all_under, mut all_over, mut drawn) = (true, true, false);
        let sampled = if self.offset() { 3 } else { 0 };
        for row in 0..ROWS {
            let y = 4 * self.line + row as i32;
            if y == self.primitive.ym {
                self.minor = self.primitive.low.x & !1;
                self.low = true;
            }
            let (major, minor) = (clamp(self.major, area), clamp(self.minor, area));
            all_under &= major.under && minor.under;
            all_over &= major.over && minor.over;
            let [a, b] = [self.major, self.minor].map(|x| position(x) >> 14);
            let crossed = if left { b < a } else { a < b };
            line.dead[row] = crossed || y < top || y >= bottom;
            line.major[row] = major.x;
            line.minor[row] = minor.x;
            if !line.dead[row] {
                drawn = true;
                let (a, b) = (major.x >> 3, minor.x >> 3);
                if left {
                    (first, last) = (first.min(a), last.max(b));
                } else {
                    (first, last) = (first.max(a), last.min(b));
                }
            }
            if row == sampled {
                line.origin = (self.major << 4) >> 20;
                line.values = self.sample(self.major);
            }
            let slope = if self.low {
                self.primitive.low.dxdy
            } else {
                self.primitive.middle.dxdy
            };
            self.major = self.major.wrapping_add(self.primitive.major.dxdy >> 2 & !1);
            self.minor = self.minor.wrapping_add(slope >> 2 & !1);
        }
        let drawn_field = self.scissor & SCISSOR_FIELD == 0
            || (self.scissor & SCISSOR_ODD != 0) == (self.line & 1 != 0);
        (line.first, line.last) = (first, last);
        line.visible = drawn && !all_under && !all_over && drawn_field;
        for (value, step) in self.values.iter_mut().zip(self.primitive.de) {
            *value = value.wrapping_add(step);
        }
        self.line += 1;
        Some(line)
    }
}

pod_struct!(Line {
    1 => y: i32, 2 => visible: bool, 3 => first: i32, 4 => last: i32, 5 => origin: i32,
    6 => major: [i32; ROWS], 7 => minor: [i32; ROWS], 8 => dead: [bool; ROWS],
    9 => values: [i32; ATTRIBUTES],
});
pod_struct!(Walker {
    1 => primitive: Primitive, 2 => scissor: u64, 3 => copy: bool, 4 => line: i32,
    5 => major: i32, 6 => minor: i32, 7 => low: bool, 8 => values: [i32; ATTRIBUTES],
});
