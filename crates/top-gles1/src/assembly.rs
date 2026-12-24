// SPDX-License-Identifier: MPL-2.0
//! Primitive assembly (§2.6.1): which vertices of a draw make each point, line and triangle.

use crate::consts::primitive;

/// One primitive, as positions in the vertex sequence of the draw, in the order that gives
/// its winding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primitive {
    Point(u32),
    Line([u32; 2]),
    Triangle([u32; 3]),
}

impl Primitive {
    /// The vertex whose colour a flat-shaded primitive takes (§2.12.6, table 2.10): always the
    /// last one.
    #[must_use]
    pub const fn flat_vertex(self) -> u32 {
        match self {
            Self::Point(last) | Self::Line([_, last]) | Self::Triangle([_, _, last]) => last,
        }
    }
}

/// The primitives of `count` vertices drawn with `mode`, one of
/// [`crate::consts::primitive`]. Vertices left over at the end make nothing.
pub fn primitives(mode: u32, count: u32) -> impl Iterator<Item = Primitive> {
    let total = match mode {
        primitive::POINTS => count,
        primitive::LINES => count / 2,
        primitive::LINE_STRIP => count.saturating_sub(1),
        // One vertex makes no strip, so there is nothing to close.
        primitive::LINE_LOOP if count < 2 => 0,
        primitive::LINE_LOOP => count,
        primitive::TRIANGLES => count / 3,
        primitive::TRIANGLE_STRIP | primitive::TRIANGLE_FAN => count.saturating_sub(2),
        _ => 0,
    };
    (0..total).map(move |i| match mode {
        primitive::POINTS => Primitive::Point(i),
        primitive::LINES => Primitive::Line([2 * i, 2 * i + 1]),
        primitive::LINE_LOOP if i + 1 == count => Primitive::Line([i, 0]),
        primitive::LINE_STRIP | primitive::LINE_LOOP => Primitive::Line([i, i + 1]),
        primitive::TRIANGLES => Primitive::Triangle([3 * i, 3 * i + 1, 3 * i + 2]),
        primitive::TRIANGLE_FAN => Primitive::Triangle([0, i + 1, i + 2]),
        // A strip replaces its two kept vertices in turn, so every other triangle has them
        // swapped and all wind the same way.
        _ if i % 2 == 0 => Primitive::Triangle([i, i + 1, i + 2]),
        _ => Primitive::Triangle([i + 1, i, i + 2]),
    })
}

#[cfg(test)]
mod tests;
