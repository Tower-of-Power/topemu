// SPDX-License-Identifier: MPL-2.0
//! Scalar comparison rasterizer (reference 3). Coordinates after projection
//! are in 1/256 pixels. Edge products use i128 to keep clipped points wide.
//! A fan with the top-left convention owns shared edges once (U-6353).
use crate::{
    low, signed,
    waveram::{Wave, rgb},
};
use top_state::Pod;

#[derive(Clone, Copy, Default, Pod)]
pub(crate) struct Geometry {
    #[id(1)]
    matrix: [[i16; 3]; 3],
    #[id(2)]
    pub translation: [i32; 3],
    #[id(3)]
    pub light: [i16; 3],
    #[id(4)]
    pub normals: [u32; 4],
}

fn dot(row: [i16; 3], point: [i16; 3]) -> i64 {
    row.into_iter()
        .zip(point)
        .map(|(a, b)| i64::from(a) * i64::from(b))
        .sum()
}

impl Geometry {
    pub fn transform(&mut self, packet: &[u32]) {
        let short = packet.len() == 8;
        let lo = |i: usize| signed(packet[i]);
        let hi = |i: usize| signed(packet[i] >> 16);
        self.matrix = if short {
            let last = [lo(0), hi(1), lo(1)];
            core::array::from_fn(|i| [lo(i + 2), hi(i + 2), last[i]])
        } else {
            // Rows of the left operand, columns of the right.
            [(4, 5), (8, 6), (9, 7)]
                .map(|(i, j)| [lo(i), hi(i), hi(j)])
                .map(|row| {
                    [1, 2, 3].map(|j| {
                        let bytes = dot(row, [lo(j), hi(j), lo(j + 4)]).to_le_bytes();
                        i16::from_le_bytes([bytes[2], bytes[3]])
                    })
                })
        };
        self.translation = core::array::from_fn(|i| {
            i32::from_le_bytes(packet[packet.len() - 3 + i].to_le_bytes())
        });
    }

    fn vertex(&self, xy: u32, uvz: u32, scale: u16) -> Vertex {
        let point = [signed(xy), signed(xy >> 16), signed(uvz)];
        let [x, y, z] = core::array::from_fn(|i| {
            let raw = dot(self.matrix[i], point) + i64::from(self.translation[i]);
            (raw + 0x4000) & !0x7fff
        });
        let tex = |value: u32, shift: u16| i64::from(value & 0xff) << (8 - (shift & 0x3));
        Vertex {
            x,
            y,
            z,
            u: tex(uvz >> 16, scale >> 4),
            v: tex(uvz >> 24, scale >> 6),
            intensity: 0xffff,
        }
    }

    pub fn project(&self, packet: &[u32], job: &mut Raster) {
        let start = if packet.len() == 14 { 2 } else { 1 };
        let corners = [0, 2, 4, 6].map(|offset| {
            let at = start + offset;
            self.vertex(packet[at], packet[at + 1], job.mode)
        });
        let face = packet[0].to_le_bytes();
        let normal = [0, 1, 2].map(|i| i16::from(i8::from_ne_bytes([face[i]])));
        let first = corners[0];
        let facing: i64 = self
            .matrix
            .iter()
            .zip([first.x, first.y, first.z])
            .map(|(&row, coord)| dot(row, normal) * coord)
            .sum();
        if facing >= 0 {
            return;
        }
        let mut previous = corners[3];
        for point in corners {
            if (previous.z < 512) != (point.z < 512) {
                job.add(previous.intersection(point).project());
            }
            if point.z >= 512 {
                job.add(point.project());
            }
            previous = point;
        }
        job.bounds();
    }
}

#[derive(Clone, Copy, Default, Pod)]
struct Vertex {
    #[id(1)]
    x: i64,
    #[id(2)]
    y: i64,
    #[id(3)]
    z: i64,
    #[id(4)]
    u: i64,
    #[id(5)]
    v: i64,
    #[id(6)]
    intensity: i64,
}

impl Vertex {
    fn intersection(self, other: Self) -> Self {
        let lerp = |a: i64, b: i64| {
            let delta = i128::from(b - a) * i128::from(512 - self.z) / i128::from(other.z - self.z);
            a + i64::try_from(delta).unwrap_or_default()
        };
        Self {
            x: lerp(self.x, other.x),
            y: lerp(self.y, other.y),
            z: 512,
            u: lerp(self.u, other.u),
            v: lerp(self.v, other.v),
            intensity: lerp(self.intensity, other.intensity),
        }
    }

    fn project(self) -> Self {
        let scale = |position: i64, centre: i64| centre * 256 + 128 + position * 512 * 256 / self.z;
        Self {
            x: scale(self.x, 200),
            y: scale(self.y, 128),
            ..self
        }
    }

    fn edge(self, next: Self, x: i64, y: i64) -> i128 {
        i128::from(next.x - self.x) * i128::from(y - self.y)
            - i128::from(next.y - self.y) * i128::from(x - self.x)
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(crate) struct Raster {
    #[id(1)]
    vertices: [Vertex; 6],
    #[id(2)]
    count: u8,
    #[id(3)]
    pub base: u16,
    #[id(4)]
    pub mode: u16,
    #[id(5)]
    pub bias: i16,
    #[id(6)]
    pub colour: u16,
    #[id(7)]
    pub blend: u32,
    #[id(8)]
    pub weights: u16,
    #[id(9)]
    pub texture: u32,
    #[id(10)]
    pub palette: u32,
    #[id(11)]
    pub control: u32,
    #[id(12)]
    screen: bool,
    #[id(13)]
    left: u16,
    #[id(14)]
    right: u16,
    #[id(15)]
    bottom: u16,
    #[id(16)]
    x: u16,
    #[id(17)]
    y: u16,
    #[id(18)]
    pub active: bool,
    #[id(19)]
    pub limit: [u16; 2],
}

impl Raster {
    pub fn valid(&self) -> bool {
        self.count <= 6
            && self.x <= 511
            && self.y <= 511
            && self.left <= 511
            && self.right <= 511
            && self.bottom <= 511
            && (!self.active
                || (self.count >= 3
                    && self.x >= self.left
                    && self.x <= self.right
                    && self.y <= self.bottom))
            && self.vertices.iter().all(|p| {
                p.x.unsigned_abs() < 1 << 42
                    && p.y.unsigned_abs() < 1 << 42
                    && (0..1_i64 << 34).contains(&p.z)
                    && [p.u, p.v, p.intensity]
                        .iter()
                        .all(|n| (0..=0xffff).contains(n))
            })
    }

    fn add(&mut self, point: Vertex) {
        self.vertices[usize::from(self.count)] = point;
        self.count += 1;
    }

    pub fn screen(&mut self, points: [u32; 4]) {
        self.screen = true;
        let xs = points.map(|p| i64::from(signed(p)));
        let ys = points.map(|p| i64::from(signed(p >> 16)));
        let end = |coords: [i64; 4]| coords.into_iter().max().unwrap_or_default();
        let right = end(xs);
        let bottom = end(ys);
        for (x, y) in xs.into_iter().zip(ys) {
            self.add(Vertex {
                x: (x + i64::from(x == right)) * 256,
                y: (y + i64::from(y == bottom)) * 256,
                ..Vertex::default()
            });
        }
        self.bounds();
    }

    fn bounds(&mut self) {
        if self.count < 3 {
            return;
        }
        let mut min = [i64::MAX; 2];
        let mut max = [i64::MIN; 2];
        for point in &self.vertices[..usize::from(self.count)] {
            for (i, pos) in [point.x, point.y].into_iter().enumerate() {
                min[i] = min[i].min(pos >> 8);
                max[i] = max[i].max(pos >> 8);
            }
        }
        let clip = |i: usize| {
            let from = u16::try_from(min[i].max(0)).ok()?;
            let to = u16::try_from(max[i].min(i64::from(self.limit[i].min(512)) - 1)).ok()?;
            (from <= to).then_some((from, to))
        };
        if let (Some((left, right)), Some((top, bottom))) = (clip(0), clip(1)) {
            self.left = left;
            self.x = left;
            self.right = right;
            self.y = top;
            self.bottom = bottom;
            self.active = true;
        }
    }

    fn attributes(&self) -> Option<[i64; 4]> {
        let x = i64::from(self.x) * 256 + 128;
        let y = i64::from(self.y) * 256 + 128;
        for i in 2..usize::from(self.count) {
            let mut corners = [self.vertices[0], self.vertices[i - 1], self.vertices[i]];
            let area = corners[0].edge(corners[1], corners[2].x, corners[2].y);
            if area == 0 {
                continue;
            }
            if area < 0 {
                corners.swap(1, 2);
            }
            let mut sum = [0_i128; 4];
            let mut inside = true;
            for (k, point) in corners.into_iter().enumerate() {
                let from = corners[(k + 1) % 3];
                let to = corners[(k + 2) % 3];
                let weight = from.edge(to, x, y);
                let closed = from.y > to.y || (from.y == to.y && from.x < to.x);
                if weight < 0 || (weight == 0 && !closed) {
                    inside = false;
                    break;
                }
                for (total, value) in
                    sum.iter_mut()
                        .zip([point.z, point.u, point.v, point.intensity])
                {
                    *total += weight * i128::from(value);
                }
            }
            if inside {
                return Some(
                    sum.map(|value| i64::try_from(value / area.abs()).unwrap_or_default()),
                );
            }
        }
        None
    }

    fn mix(&self, source: [u32; 3], destination: u16, intensity: u32) -> u16 {
        let [src, dst] = self.weights.to_le_bytes().map(u32::from);
        let mut packed = 0;
        for (input, old) in source.into_iter().zip(rgb(destination)) {
            let scaled = (input * src) >> 8;
            let value = match self.blend {
                0x4b23_cb00 | 0x4b23_dd00 => (input * (intensity >> 8)) >> 8,
                0xdd23_dd00 => scaled,
                0x40b6_8800 => scaled + old,
                0xc9b7_8800 => scaled + ((old * dst) >> 7),
                0x4093_c800 => (((input * src) >> 7) * old) >> 8,
                _ => input,
            };
            packed = (packed << 5) | low(value.min(255) >> 3);
        }
        packed
    }

    fn shade(&self, wave: &mut Wave, [z, u, v, intensity]: [i64; 4]) {
        let base = usize::from(self.base) * 512;
        if self.screen {
            wave.plot(base, self.x, self.y, self.colour, Some(0x7fff));
            return;
        }
        let [old, stored] = wave.pixel(base, self.x, self.y);
        let depth = ((z >> 16) + i64::from(self.bias)).min(0x7fff);
        if self.mode & 0x800 == 0 && !(0..=i64::from(stored)).contains(&depth) {
            return;
        }
        let source = if self.control & 0xc_0000 == 0xc_0000 {
            rgb(self.colour)
        } else {
            let uv = [u, v].map(|coord| u32::try_from(coord).unwrap_or_default());
            let Some(sample) = wave.sample(self.texture, self.palette, self.control, uv) else {
                return;
            };
            sample
        };
        let colour = self.mix(source, old, u32::try_from(intensity).unwrap_or_default());
        let bytes = depth.to_le_bytes();
        let write = (self.mode & 0x200 != 0).then_some(u16::from_le_bytes([bytes[0], bytes[1]]));
        wave.plot(base, self.x, self.y, colour, write);
    }

    pub fn step(&mut self, wave: &mut Wave) {
        if let Some(attrs) = self.attributes() {
            self.shade(wave, attrs);
        }
        if self.x < self.right {
            self.x += 1;
        } else if self.y < self.bottom {
            self.y += 1;
            self.x = self.left;
        } else {
            self.active = false;
        }
    }
}
