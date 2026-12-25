// SPDX-License-Identifier: MPL-2.0
//! Primitives in one form: edges, and eight attributes with their gradients.
//!
//! 1. A rectangle is drawn as a triangle with vertical edges: the major edge
//!    is on the left at the left bound, both minor edges are at the right
//!    bound, and the middle height equals the low one \[4].
//! 2. A rectangle has no shade and no depth coefficients; they are zero here.
//!    The wiki says that they may be ill defined instead (\[2], U-5141).
//! 3. A texture rectangle steps S along X and T along Y, and the flipped one
//!    steps T along X and S along Y. Steps are signed 5.10 and coordinates
//!    signed 10.5 \[2].
//! 4. In copy and fill mode a rectangle includes its lower line: the two
//!    fraction bits of the low bound are set \[2] \[4].

use crate::command::{
    self, Coefficients, CycleType, DepthCoefficients, Edge, Opcode, depth_coefficients, edge,
    shade_coefficients, texture_coefficients, triangle_header,
};
use top_state::pod_struct;

/// Attributes of a pixel, in the order of the arrays here: red, green, blue,
/// alpha, S, T, W and depth.
pub const ATTRIBUTES: usize = 8;
/// Index of S; T and W follow.
pub const TEXTURE: usize = 4;
/// Index of the depth.
pub const DEPTH: usize = 7;

/// A triangle or rectangle, ready for the edge walker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Primitive {
    /// The major edge is on the left, and pixels are drawn left to right.
    pub left_major: bool,
    /// Highest mip level.
    pub level: u8,
    pub tile: u8,
    /// Heights in quarter lines: lower end, middle and upper end.
    pub yl: i32,
    pub ym: i32,
    pub yh: i32,
    /// Edges: low (from `ym` on), major, and middle (from the top).
    pub low: Edge,
    pub major: Edge,
    pub middle: Edge,
    pub start: [i32; ATTRIBUTES],
    /// Change per pixel.
    pub dx: [i32; ATTRIBUTES],
    /// Change per line along the major edge.
    pub de: [i32; ATTRIBUTES],
    /// Change per line.
    pub dy: [i32; ATTRIBUTES],
}

impl Default for Primitive {
    fn default() -> Self {
        Self::blank()
    }
}

impl Primitive {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            left_major: false,
            level: 0,
            tile: 0,
            yl: 0,
            ym: 0,
            yh: 0,
            low: Edge::blank(),
            major: Edge::blank(),
            middle: Edge::blank(),
            start: [0; ATTRIBUTES],
            dx: [0; ATTRIBUTES],
            de: [0; ATTRIBUTES],
            dy: [0; ATTRIBUTES],
        }
    }
}

/// Puts the shade, texture and depth groups into one array.
fn gather(shade: [i32; 4], texture: [i32; 4], depth: i32) -> [i32; ATTRIBUTES] {
    let mut out = [0; ATTRIBUTES];
    out[..TEXTURE].copy_from_slice(&shade);
    out[TEXTURE..DEPTH].copy_from_slice(&texture[..3]);
    out[DEPTH] = depth;
    out
}

impl Primitive {
    /// A primitive from the words of its command, or `None` when the command
    /// draws nothing or is not complete.
    #[must_use]
    pub fn decode(words: &[u64], cycle: CycleType) -> Option<Self> {
        let opcode = Opcode::decode(*words.first()?);
        if words.len() < opcode.words() {
            return None;
        }
        if opcode.is_triangle() {
            return Some(Self::triangle(opcode, words));
        }
        match opcode {
            Opcode::FillRectangle => Some(Self::rectangle(words[0], cycle)),
            Opcode::TextureRectangle | Opcode::TextureRectangleFlip => {
                let mut out = Self::rectangle(words[0], cycle);
                out.tile = command::tile_index(words[0]) as u8;
                let step = command::texture_step(words[1]);
                let [dsdx, dtdy] = [step.dsdx, step.dtdy].map(|value| i32::from(value) << 11);
                let (s, t) = (TEXTURE, TEXTURE + 1);
                out.start[s] = i32::from(step.s) << 16;
                out.start[t] = i32::from(step.t) << 16;
                let (across, down) = if opcode == Opcode::TextureRectangle {
                    ((s, dsdx), (t, dtdy))
                } else {
                    ((t, dtdy), (s, dsdx))
                };
                out.dx[across.0] = across.1;
                out.de[down.0] = down.1;
                out.dy[down.0] = down.1;
                Some(out)
            }
            _ => None,
        }
    }

    fn triangle(opcode: Opcode, words: &[u64]) -> Self {
        let header = triangle_header(words[0]);
        let code = opcode as u8;
        let mut rest = &words[4..];
        let mut group = |present: bool| -> Option<&[u64; 8]> {
            if !present {
                return None;
            }
            let (head, tail) = rest.split_first_chunk::<8>()?;
            rest = tail;
            Some(head)
        };
        let shade = group(code & 4 != 0).map_or_else(Coefficients::default, shade_coefficients);
        let texture = group(code & 2 != 0).map_or_else(Coefficients::default, texture_coefficients);
        let depth = rest
            .first_chunk::<2>()
            .filter(|_| code & 1 != 0)
            .map_or_else(DepthCoefficients::default, depth_coefficients);
        Self {
            left_major: header.left_major,
            level: header.level,
            tile: header.tile,
            yl: i32::from(header.yl),
            ym: i32::from(header.ym),
            yh: i32::from(header.yh),
            low: edge(words[1]),
            major: edge(words[2]),
            middle: edge(words[3]),
            start: gather(shade.start, texture.start, depth.start),
            dx: gather(shade.dx, texture.dx, depth.dx),
            de: gather(shade.de, texture.de, depth.de),
            dy: gather(shade.dy, texture.dy, depth.dy),
        }
    }

    fn rectangle(word: u64, cycle: CycleType) -> Self {
        let area = command::rectangle(word);
        let inclusive = matches!(cycle, CycleType::Copy | CycleType::Fill);
        let yl = i32::from(area.yl) | if inclusive { 3 } else { 0 };
        let vertical = |x: u16| Edge {
            x: i32::from(x) << 14,
            dxdy: 0,
        };
        Self {
            left_major: true,
            yl,
            ym: yl,
            yh: i32::from(area.yh),
            low: vertical(area.xl),
            major: vertical(area.xh),
            middle: vertical(area.xl),
            ..Self::default()
        }
    }
}

pod_struct!(Edge { 1 => x: i32, 2 => dxdy: i32 });
pod_struct!(Primitive {
    1 => left_major: bool, 2 => level: u8, 3 => tile: u8, 4 => yl: i32, 5 => ym: i32,
    6 => yh: i32, 7 => low: Edge, 8 => major: Edge, 9 => middle: Edge,
    10 => start: [i32; ATTRIBUTES], 11 => dx: [i32; ATTRIBUTES],
    12 => de: [i32; ATTRIBUTES], 13 => dy: [i32; ATTRIBUTES],
});
