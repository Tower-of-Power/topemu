// SPDX-License-Identifier: MPL-2.0
//! TE registers, matrix commands and projected vertex construction (quirks 7, 9, 11–13).

use top_state::pod_struct;

use crate::{
    command::{ModelVertex, Primitive},
    geometry::{Projected, UNIT},
    light,
    pixel::{ColorSource, Source},
    signed,
};

const OBJECT: [u8; 16] = [2, 4, 12, 14, 16, 20, 22, 30, 32, 34, 38, 40, 48, 50, 52, 54];
const NORMAL: [u8; 9] = [56, 58, 60, 62, 64, 66, 68, 70, 72];
const SOURCE_MATRIX: [u8; 16] = [
    97, 99, 101, 103, 105, 107, 109, 111, 113, 115, 117, 119, 121, 123, 125, 127,
];
const LIGHT_ONE: [u8; 3] = [74, 76, 78];
const LIGHT_TWO: [u8; 3] = [80, 82, 84];
const COEFFICIENT: [u8; 5] = [55, 57, 59, 61, 63];
const WINDOW: [u8; 4] = [65, 67, 69, 71];
const VIEWPORT: [u8; 4] = [75, 77, 79, 81];
const MESH: u8 = 73;
const UV: [u8; 2] = [86, 88];
const DEFAULT_COLOR: u8 = 90;
const CONTROL: u8 = 255;

const ICM: u16 = 1;
const NNF: u16 = 1 << 1;
const BCE: u16 = 1 << 2;
const SOVF: u16 = 1 << 3;
const SPEN: u16 = 1 << 4;
const LTEN: u16 = 1 << 5;
const MSH: u16 = 1 << 8;
const RJM: u16 = 1 << 9;

#[derive(Clone, Copy)]
pub(crate) struct Transform {
    regs: [u16; 256],
    destination: [u16; 16],
    pub result: [u16; 16],
}

pod_struct!(Transform {
    1 => regs: [u16; 256],
    2 => destination: [u16; 16],
    3 => result: [u16; 16],
});

impl Default for Transform {
    fn default() -> Self {
        Self {
            regs: [0; 256],
            destination: [0; 16],
            result: [0; 16],
        }
    }
}

impl Transform {
    pub fn read(&self, address: u16) -> u16 {
        self.regs
            .get(usize::from(address))
            .copied()
            .unwrap_or_default()
    }

    pub fn write(&mut self, option: u8, data: &[u16]) {
        let addresses = match option {
            0 => OBJECT.as_slice(),
            1 => &NORMAL,
            2 => &LIGHT_ONE,
            3 => &LIGHT_TWO,
            4 => &COEFFICIENT,
            6 => &[CONTROL],
            7 => &WINDOW,
            8 => &VIEWPORT,
            9 => &[MESH],
            10 => &SOURCE_MATRIX,
            11 => &SOURCE_MATRIX[..6],
            12 => &UV,
            13 => &[DEFAULT_COLOR],
            15 => {
                if let [address, value] = data {
                    if *address < u16::from(CONTROL) {
                        self.store(address.to_le_bytes()[0], *value);
                    }
                }
                return;
            }
            _ => return,
        };
        for (&address, &value) in addresses.iter().zip(data) {
            self.store(address, value);
        }
    }

    fn store(&mut self, address: u8, value: u16) {
        let mask = match address {
            CONTROL => 0x033f,
            DEFAULT_COLOR => 0x0fff,
            65 | 69 => 0x01ff,
            67 | 71 | 86 | 88 => 0x00ff,
            55 | 57 | 59 | 61 | 63 => 0x7fff,
            _ => 0xffff,
        };
        self.regs[usize::from(address)] = value & mask;
    }

    fn get<const N: usize>(&self, addresses: [u8; N]) -> [u16; N] {
        addresses.map(|address| self.regs[usize::from(address)])
    }

    pub fn end_sequence(&mut self) {
        self.destination = [0; 16];
    }

    pub fn operation(&mut self, option: u8, data: &[u16]) {
        let source = self.get(SOURCE_MATRIX);
        let destination = self.destination;
        match option {
            1 => self.extend_bounds(data),
            3 => {
                for (row, vector) in source.chunks_exact(4).take(3).enumerate() {
                    self.destination[row] = mac(&vector[..3], data, 15);
                }
            }
            4..=7 => {
                let dimensions = if option & 1 == 0 { 4 } else { 3 };
                let shift = if option < 6 { 15 } else { 7 };
                for (row, left) in data.chunks_exact(dimensions).enumerate() {
                    for col in 0..dimensions {
                        let column = core::array::from_fn::<_, 4, _>(|i| source[i * 4 + col]);
                        self.destination[row * 4 + col] = mac(left, &column, shift);
                    }
                }
            }
            8 => self.write(10, &destination),
            9 => self.write(0, &destination),
            10 => {
                let normal = core::array::from_fn::<_, 9, _>(|i| destination[i / 3 * 4 + i % 3]);
                self.write(1, &normal);
            }
            11 => self.result = destination,
            12 => self.result[..6].copy_from_slice(&source[..6]),
            13 => {
                let result = self.result;
                self.write(10, &result);
            }
            14 | 15 => self.write(option - 12, &destination[..3]),
            _ => {}
        }
    }

    fn extend_bounds(&mut self, data: &[u16]) {
        let object = self.get(OBJECT);
        let mut bounds = self.get(SOURCE_MATRIX);
        for position in data.chunks_exact(3) {
            for (axis, row) in object.chunks_exact(4).take(3).enumerate() {
                let value = signed(mac(&row[..3], position, 15).wrapping_add(row[3]));
                bounds[axis] = unsigned(signed(bounds[axis]).max(value));
                bounds[axis + 3] = unsigned(signed(bounds[axis + 3]).min(value));
            }
        }
        self.write(11, &bounds[..6]);
    }

    fn controls(&self) -> u16 {
        self.regs[usize::from(CONTROL)]
    }

    pub fn source(&self, primitive: Primitive) -> Source {
        let control = self.controls();
        let color = match primitive.option {
            4..=6 if control & ICM == 0 => ColorSource::IndexedTexture,
            4..=6 => ColorSource::Texture,
            _ if control & ICM != 0 => ColorSource::IntensityColor,
            _ => ColorSource::Indexed,
        };
        let mesh = (control & MSH == 0).then_some(self.regs[usize::from(MESH)]);
        Source { color, mesh }
    }

    pub fn window(&self) -> [u16; 4] {
        self.get(WINDOW)
    }

    pub fn allow_coincident(&self) -> bool {
        self.controls() & RJM != 0
    }

    pub fn cull(&self) -> bool {
        self.controls() & BCE != 0
    }

    pub fn vertex_cost(&self, primitive: Primitive, facet: usize, shared_prefix: bool) -> u32 {
        let lit = self.controls() & (ICM | LTEN) == ICM | LTEN
            && matches!(primitive.option, 1 | 2 | 5 | 6 | 9 | 10);
        primitive.new_vertices(facet, shared_prefix) * if lit { 240 } else { 215 }
    }

    pub fn project<const N: usize>(
        &self,
        primitive: Primitive,
        data: &[u16],
        facet: usize,
    ) -> Option<[Projected; N]> {
        let default_color = self.regs[usize::from(DEFAULT_COLOR)];
        let vertices: [ModelVertex; N] =
            core::array::from_fn(|i| primitive.vertex(data, facet, i, default_color));
        let final_vertex = *vertices.last()?;
        let facet_normal = matches!(primitive.option, 2 | 6 | 10);
        let normals = vertices.map(|v| {
            let normal = if facet_normal {
                final_vertex.normal
            } else {
                v.normal
            };
            normal.map(|n| self.transform_normal(n))
        });
        if N == 2
            && self.cull()
            && normals.iter().any(Option::is_some)
            && !normals.iter().copied().flatten().any(light::facing)
        {
            return None;
        }
        let source = self.source(primitive);
        let color = match source.color {
            ColorSource::IntensityColor => final_vertex.color & 63,
            _ => final_vertex.color,
        };
        let object = self.get(OBJECT);
        let viewport = self.get(VIEWPORT).map(|value| i64::from(signed(value)));
        let uv = self.get(UV).map(|value| value.to_le_bytes()[0]);
        let mut projected = [Projected::default(); N];
        for ((target, vertex), normal) in projected.iter_mut().zip(vertices).zip(normals) {
            let [x, y, z] = self.project_position(vertex.position, object, viewport)?;
            let material = if facet_normal {
                final_vertex.color
            } else {
                vertex.color
            };
            let [intensity, light] = self.shade(normal, material >> 6);
            let texels =
                core::array::from_fn::<_, 2, _>(|i| i64::from(vertex.uv[i].wrapping_add(uv[i])));
            *target = Projected {
                x,
                y,
                z,
                intensity: intensity * UNIT,
                light,
                color,
                u: texels[0] * UNIT,
                v: texels[1] * UNIT,
            };
        }
        Some(projected)
    }

    fn project_position(
        &self,
        position: [i16; 3],
        matrix: [u16; 16],
        viewport: [i64; 4],
    ) -> Option<[i64; 3]> {
        // Preserve the object accumulator's fractional bits through the divide.
        // The homogeneous 1 contributes the translation term exactly.
        let [x, y, z, w] = core::array::from_fn(|row| {
            let offset = row * 4;
            i64::from(matrix[offset..offset + 3].iter().zip(position).fold(
                i32::from(signed(matrix[offset + 3])) << 15,
                |acc, (&m, p)| acc.wrapping_add(i32::from(signed(m)) * i32::from(p)),
            ))
        });
        if w <= 0 {
            return None;
        }
        let [mut x, mut y, mut z] = [x, y, z].map(|v| v * UNIT / w);
        let overflow = self.controls() & SOVF == 0;
        if overflow
            && (!(-7 * UNIT..8 * UNIT).contains(&x)
                || !(-7 * UNIT..8 * UNIT).contains(&y)
                || !(-17 * UNIT / 2..=7 * UNIT).contains(&z))
        {
            return None;
        }
        if !overflow {
            x = wrap_signed(x, 20);
            y = wrap_signed(y, 20);
            z = wrap_signed(z, 21);
        }
        let [sx, tx, sy, ty] = viewport;
        x = x * sx + tx * UNIT;
        y = y * sy + ty * UNIT;
        if overflow {
            if !(-4088 * UNIT..4096 * UNIT).contains(&x)
                || !(-4088 * UNIT..4096 * UNIT).contains(&y)
            {
                return None;
            }
        } else {
            x = wrap_signed(x, 29);
            y = wrap_signed(y, 29);
        }
        Some([x, y, z])
    }

    fn transform_normal(&self, normal: [i16; 3]) -> [i16; 3] {
        let matrix = self.get(NORMAL);
        let normal = normal.map(unsigned);
        core::array::from_fn(|i| signed(mac(&matrix[i * 3..][..3], &normal, 15)))
    }

    /// Vertex intensity and the multiplier for a lit texel (quirk 13).
    fn shade(&self, normal: Option<[i16; 3]>, material: u16) -> [i64; 2] {
        let control = self.controls();
        if let Some(normal) = normal.filter(|_| control & (ICM | LTEN) == ICM | LTEN) {
            let level = light::level(
                normal,
                [self.get(LIGHT_ONE), self.get(LIGHT_TWO)].map(|v| v.map(signed)),
                self.get(COEFFICIENT),
                control & NNF != 0,
                control & SPEN != 0,
            );
            [
                i64::from(light::intensity(level, material)),
                light::texture_response(level),
            ]
        } else {
            [i64::from(material), 0]
        }
    }
}

fn mac(lhs: &[u16], rhs: &[u16], shift: u32) -> u16 {
    let acc = lhs.iter().zip(rhs).fold(0_i32, |acc, (&x, &y)| {
        acc.wrapping_add(i32::from(signed(x)) * i32::from(signed(y)))
    });
    let [low, high, ..] = (acc >> shift).to_le_bytes();
    u16::from_le_bytes([low, high])
}

fn unsigned(value: i16) -> u16 {
    u16::from_ne_bytes(value.to_ne_bytes())
}

fn wrap_signed(value: i64, bits: u32) -> i64 {
    let shift = 64 - bits;
    (value << shift) >> shift
}
