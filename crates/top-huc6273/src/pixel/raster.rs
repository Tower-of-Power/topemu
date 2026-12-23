// SPDX-License-Identifier: MPL-2.0

use super::color::{FORCE_DEPTH, SHADOW};
use super::{
    ColorSource, DISPLAY_WRITE, PIXEL_CONTROL, PixelEngine, SUBPIXEL_BITS, Source, TARGET,
    TEXTURE_BANK, TextureMemory, Vertex, WIDTH_WIDE, Work, Z_WRITE, display_address, masked,
    memory_word,
};

const ONE: i64 = 1 << SUBPIXEL_BITS;
const HALF: i64 = ONE / 2;

#[derive(Clone, Copy)]
struct Fragment {
    x: u16,
    y: u16,
    z: u16,
    i: u16,
    light: u16,
    u: u8,
    v: u8,
}

fn edge(a: Vertex, b: Vertex, x: i64, y: i64) -> i128 {
    let dx = i128::from(b.x) - i128::from(a.x);
    let dy = i128::from(b.y) - i128::from(a.y);
    dx * i128::from(y - i64::from(a.y)) - dy * i128::from(x - i64::from(a.x))
}

fn interpolate<const N: usize>(values: [u16; N], weights: [i128; N], divisor: i128) -> u16 {
    let sum: i128 = values
        .into_iter()
        .zip(weights)
        .map(|(value, weight)| i128::from(value) * weight)
        .sum();
    u16::try_from(sum / divisor).unwrap_or_default()
}

fn fragment<const N: usize>(
    vertices: &[Vertex; N],
    at: [u16; 2],
    weights: [i128; N],
    divisor: i128,
) -> Fragment {
    Fragment {
        x: at[0],
        y: at[1],
        z: interpolate(vertices.map(|v| v.z), weights, divisor),
        i: interpolate(vertices.map(|v| v.i), weights, divisor).min(63),
        light: interpolate(vertices.map(|v| v.light), weights, divisor),
        u: u8::try_from(interpolate(
            vertices.map(|v| u16::from(v.u)),
            weights,
            divisor,
        ))
        .unwrap_or_default(),
        v: u8::try_from(interpolate(
            vertices.map(|v| u16::from(v.v)),
            weights,
            divisor,
        ))
        .unwrap_or_default(),
    }
}

fn bounds(coords: [i32; 3], limit: u16) -> Option<(u16, u16)> {
    let [a, b, c] = coords.map(i64::from);
    let lo = (a.min(b).min(c) - HALF + ONE - 1).div_euclid(ONE).max(0);
    let hi = (a.max(b).max(c) - HALF)
        .div_euclid(ONE)
        .min(i64::from(limit));
    (lo <= hi).then(|| {
        (
            u16::try_from(lo).unwrap_or_default(),
            u16::try_from(hi).unwrap_or_default(),
        )
    })
}

fn textured(source: Source) -> bool {
    matches!(
        source.color,
        ColorSource::Texture | ColorSource::IndexedTexture
    )
}

impl PixelEngine {
    /// Rasterizes a projected triangle. The final vertex supplies chroma
    /// or the palette index. The TE handles clipping and winding rejection.
    pub fn triangle(
        &mut self,
        vertices: &[Vertex; 3],
        source: Source,
        texture: &mut TextureMemory,
    ) -> Work {
        let [a, b, c] = *vertices;
        let area = edge(a, b, i64::from(c.x), i64::from(c.y));
        if area == 0 {
            let distance = |p: Vertex, q: Vertex| {
                (i64::from(p.x) - i64::from(q.x)).abs() + (i64::from(p.y) - i64::from(q.y)).abs()
            };
            let mut ends = [a, b];
            for pair in [[a, c], [b, c]] {
                if distance(pair[0], pair[1]) > distance(ends[0], ends[1]) {
                    ends = pair;
                }
            }
            if distance(a, b) == 0 || distance(b, c) == 0 || distance(a, c) == 0 {
                for vertex in &mut ends {
                    vertex.z = a.z;
                    vertex.i = a.i;
                    vertex.light = a.light;
                }
            }
            ends[1].c = c.c;
            return self.line(&ends, source, texture);
        }

        let Some((x0, x1)) = bounds(vertices.map(|v| v.x), self.draw_right()) else {
            return Work::default();
        };
        let Some((y0, y1)) = bounds(vertices.map(|v| v.y), self.draw_bottom()) else {
            return Work::default();
        };
        let direction = area.signum();
        let mut covered = 0;
        for y in y0..=y1 {
            let sy = i64::from(y) * ONE + HALF;
            for x in x0..=x1 {
                let sx = i64::from(x) * ONE + HALF;
                let weights = [edge(b, c, sx, sy), edge(c, a, sx, sy), edge(a, b, sx, sy)]
                    .map(|w| w * direction);
                if weights.iter().all(|&w| w >= 0) {
                    let sample = fragment(vertices, [x, y], weights, area.abs());
                    self.fragment(sample, c.c, source, texture);
                    covered += 1;
                }
            }
        }
        self.raster_cost(covered, source)
    }

    /// Rasterizes a line with both endpoints included. A single-pixel line
    /// uses the first endpoint's intensity and Z, and the final chroma/index.
    pub fn line(
        &mut self,
        vertices: &[Vertex; 2],
        source: Source,
        texture: &mut TextureMemory,
    ) -> Work {
        let [a, b] = *vertices;
        let start = [
            i64::from(a.x) >> SUBPIXEL_BITS,
            i64::from(a.y) >> SUBPIXEL_BITS,
        ];
        let end = [
            i64::from(b.x) >> SUBPIXEL_BITS,
            i64::from(b.y) >> SUBPIXEL_BITS,
        ];
        let delta = [end[0] - start[0], end[1] - start[1]];
        let limits = [i64::from(self.draw_right()), i64::from(self.draw_bottom())];
        let major = usize::from(delta[1].abs() > delta[0].abs());
        let count = delta[major].abs();
        let (lo, hi) = if delta[major] < 0 {
            (start[major] - limits[major], start[major])
        } else {
            (-start[major], limits[major] - start[major])
        };
        let divisor = count.max(1);
        let mut covered = 0;
        for n in lo.max(0)..=hi.min(count) {
            let position =
                |axis: usize| start[axis] + (delta[axis] * n + divisor / 2).div_euclid(divisor);
            let [x, y] = [position(0), position(1)];
            if (0..=limits[0]).contains(&x) && (0..=limits[1]).contains(&y) {
                let at = [
                    u16::try_from(x).unwrap_or_default(),
                    u16::try_from(y).unwrap_or_default(),
                ];
                let sample = fragment(
                    vertices,
                    at,
                    [i128::from(divisor - n), i128::from(n)],
                    i128::from(divisor),
                );
                self.fragment(sample, b.c, source, texture);
                covered += 1;
            }
        }
        self.raster_cost(covered, source)
    }

    fn raster_cost(&self, covered: u32, source: Source) -> Work {
        let compare = self.state.regs[TARGET] & Z_WRITE != 0
            && self.state.regs[PIXEL_CONTROL] & FORCE_DEPTH == 0;
        let rate = if compare || textured(source) {
            4295
        } else {
            2148
        };
        Work {
            cycles: (covered * rate).div_ceil(1000),
        }
    }

    fn draw_right(&self) -> u16 {
        if self.is_wide() { WIDTH_WIDE - 1 } else { 255 }
    }

    fn draw_bottom(&self) -> u16 {
        if self.is_wide() {
            super::HEIGHT_WIDE - 1
        } else {
            255
        }
    }

    fn fragment(
        &mut self,
        pixel: Fragment,
        flat_color: u16,
        source: Source,
        texture: &TextureMemory,
    ) {
        let mesh_bit = 1 << ((pixel.y & 3) * 4 + (pixel.x & 3));
        if source.mesh.is_some_and(|mesh| mesh & mesh_bit == 0) {
            return;
        }
        let Some(at) = display_address(pixel.x, pixel.y) else {
            return;
        };
        let flags = self.state.regs[PIXEL_CONTROL];
        let target = self.state.regs[TARGET];
        let stored = memory_word(self.back(), at);
        if flags & FORCE_DEPTH == 0 && target & Z_WRITE != 0 && pixel.z < self.depth_at(at, stored)
        {
            return;
        }

        let color = match source.color {
            ColorSource::IntensityColor => (pixel.i << 6) | (flat_color & 0x3f),
            ColorSource::Indexed => flat_color,
            ColorSource::Texture | ColorSource::IndexedTexture => {
                let texel = (u32::from(self.state.regs[TEXTURE_BANK]) << 16)
                    | (u32::from(pixel.v) << 8)
                    | u32::from(pixel.u);
                let texel = texture.read(texel);
                if texel == 0 {
                    return;
                }
                self.texture_color(texel)
            }
        };

        if flags & SHADOW != 0 {
            if target & DISPLAY_WRITE != 0 {
                let color = masked(stored, self.shadow_color(stored), self.shadow_mask());
                let _ = self.back_mut().set16w(at, color);
            }
            return;
        }

        let index = matches!(
            source.color,
            ColorSource::Indexed | ColorSource::IndexedTexture
        );
        let light = textured(source).then_some([pixel.i, pixel.light]);
        let color = self.primitive_color(color, light, index, stored, pixel.z);
        self.write_planes(at, color, Some(pixel.z));
    }
}
