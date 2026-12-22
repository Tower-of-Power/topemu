// SPDX-License-Identifier: MPL-2.0
//! Fixed-point TE window clipping, facing and coincident-vertex rules (quirk 12).

use crate::pixel::{SUBPIXEL_BITS, Vertex};

const FRACTION: u32 = 16;
pub(crate) const UNIT: i64 = 1 << FRACTION;
const MAX_VERTICES: usize = 9;

#[derive(Clone, Copy, Default)]
pub(crate) struct Projected {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub intensity: i64,
    /// Lit texel multiplier, zero without lighting.
    pub light: i64,
    pub color: u16,
    pub u: i64,
    pub v: i64,
}

impl From<Projected> for Vertex {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Projection bounds fit the window fields and clipping interpolates bounded depth, intensity and UV"
    )]
    fn from(p: Projected) -> Self {
        Self {
            x: (p.x >> (FRACTION - SUBPIXEL_BITS)) as i32,
            y: (p.y >> (FRACTION - SUBPIXEL_BITS)) as i32,
            z: (p.z + UNIT - 1).clamp(0, UNIT - 1) as u16,
            i: (p.intensity >> FRACTION) as u16,
            light: p.light as u16,
            c: p.color,
            u: (p.u >> FRACTION) as u8,
            v: (p.v >> FRACTION) as u8,
        }
    }
}

impl Projected {
    fn intersect(self, other: Self, first: i64, second: i64) -> Self {
        let lerp = |a, b| a + (b - a) * first / (first - second);
        Self {
            x: lerp(self.x, other.x),
            y: lerp(self.y, other.y),
            z: lerp(self.z, other.z),
            intensity: lerp(self.intensity, other.intensity),
            light: lerp(self.light, other.light),
            color: self.color,
            u: lerp(self.u, other.u),
            v: lerp(self.v, other.v),
        }
    }
}

#[derive(Clone, Copy)]
enum Plane {
    Left(i64),
    Top(i64),
    Right(i64),
    Bottom(i64),
    Far,
    Near,
}

impl Plane {
    fn distance(self, p: Projected) -> i64 {
        match self {
            Self::Left(x) => p.x - x,
            Self::Top(y) => p.y - y,
            Self::Right(x) => x - p.x,
            Self::Bottom(y) => y - p.y,
            Self::Far => p.z + UNIT - 1,
            Self::Near => -p.z,
        }
    }

    fn clamp(self, mut p: Projected) -> Projected {
        match self {
            Self::Left(x) | Self::Right(x) => p.x = x,
            Self::Top(y) | Self::Bottom(y) => p.y = y,
            Self::Far => p.z = 1 - UNIT,
            Self::Near => p.z = 0,
        }
        p
    }
}

fn planes(window: [u16; 4]) -> [Plane; 6] {
    let [l, t, r, b] = window.map(|v| i64::from(v) * UNIT);
    [
        Plane::Left(l),
        Plane::Top(t),
        Plane::Right(r),
        Plane::Bottom(b),
        Plane::Far,
        Plane::Near,
    ]
}

pub(crate) fn clip_line(mut vertices: [Projected; 2], window: [u16; 4]) -> Option<[Vertex; 2]> {
    for plane in planes(window) {
        let [a, b] = vertices.map(|p| plane.distance(p));
        match (a < 0, b < 0) {
            (true, true) => return None,
            (true, false) => vertices[0] = plane.clamp(vertices[0].intersect(vertices[1], a, b)),
            (false, true) => vertices[1] = plane.clamp(vertices[0].intersect(vertices[1], a, b)),
            (false, false) => {}
        }
    }
    Some(vertices.map(Vertex::from))
}

pub(crate) fn front_facing([a, b, c]: [Projected; 3], reverse: bool) -> bool {
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if reverse { area > 0 } else { area < 0 }
}

pub(crate) fn coincident_line(vertices: [Projected; 3]) -> Option<[Projected; 2]> {
    let [a, b, c] = vertices.map(Vertex::from);
    let same_xy = |a: Vertex, b: Vertex| (a.x, a.y) == (b.x, b.y);
    let second = if same_xy(a, b) {
        2
    } else if same_xy(b, c) || same_xy(a, c) {
        1
    } else {
        return None;
    };
    let mut line = [vertices[0], vertices[second]];
    line[1].z = line[0].z;
    line[1].intensity = line[0].intensity;
    line[1].light = line[0].light;
    Some(line)
}

pub(crate) struct Polygon {
    vertices: [Projected; MAX_VERTICES],
    len: usize,
}

impl Polygon {
    pub fn from_triangle(triangle: [Projected; 3], window: [u16; 4]) -> Self {
        let mut polygon = Self {
            vertices: [Projected::default(); MAX_VERTICES],
            len: 3,
        };
        polygon.vertices[..3].copy_from_slice(&triangle);
        for plane in planes(window) {
            polygon = polygon.clip(plane);
        }
        polygon
    }

    pub fn triangles(&self) -> impl Iterator<Item = [Vertex; 3]> + '_ {
        self.vertices[1..self.len.max(1)]
            .windows(2)
            .map(|pair| [self.vertices[0], pair[0], pair[1]].map(Vertex::from))
    }

    fn clip(&self, plane: Plane) -> Self {
        let mut next = Self {
            vertices: self.vertices,
            len: 0,
        };
        let Some(mut previous) = self.vertices[..self.len].last().copied() else {
            return next;
        };
        let mut before = plane.distance(previous);
        for &current in &self.vertices[..self.len] {
            let after = plane.distance(current);
            if (before < 0 && after > 0) || (before > 0 && after < 0) {
                next.append(plane.clamp(previous.intersect(current, before, after)));
            }
            if after >= 0 {
                next.append(current);
            }
            previous = current;
            before = after;
        }
        next
    }

    fn append(&mut self, vertex: Projected) {
        self.vertices[self.len] = vertex;
        self.len += 1;
    }
}
