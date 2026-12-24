// SPDX-License-Identifier: MPL-2.0
//! Texture sampling: level of detail, wrap modes and filters (§3.7.6 to §3.7.8; crate header,
//! rule 24).

use alloc::vec::Vec;

use crate::consts::tex_param;
use crate::interpolate::Interpolator;
use crate::real::Wide;
use crate::state::F;
use crate::texture::{Image, Texture};

/// A level of detail (λ), in units of 2^-48.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lod(i64);

impl Lod {
    /// One level.
    const ONE: i64 = 1 << 48;
    const HALF: i64 = Self::ONE / 2;
    /// What points and point sprites have: one texel for one pixel.
    pub const ZERO: Self = Self(0);

    /// `⌈self - 1/2⌉` for a value above one half: the nearest level, the lower of two.
    const fn nearest(self) -> i64 {
        (self.0 - Self::HALF + Self::ONE - 1) >> 48
    }

    /// From the square of the scale factor.
    pub(crate) fn from_square(square: Wide) -> Self {
        if Wide::ZERO.is_below(square) {
            // log2 of the root is half the logarithm.
            Self(square.log2_q48() >> 1)
        } else {
            Self(i64::MIN)
        }
    }
}

/// A texture made ready for one draw.
pub struct Sampler<'a> {
    /// The levels that the filters use: the full chain, or level 0 alone.
    levels: Vec<&'a Image>,
    /// Up to here the texture is magnified: `c` in §3.7.8.
    switch: Lod,
    mag_linear: bool,
    min_linear: bool,
    mipmaps: Mipmaps,
    /// Wrap modes of s and t: repeat, or clamp to the edge.
    repeat: [bool; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mipmaps {
    None,
    Nearest,
    Linear,
}

/// Texel `index` along a side of `size` texels.
fn wrap(index: i64, size: usize, repeat: bool) -> usize {
    let size = i64::try_from(size).unwrap_or(1);
    let index = if repeat {
        index.rem_euclid(size)
    } else {
        // Clamping the coordinate to the outer texel centres comes to the same.
        index.clamp(0, size - 1)
    };
    usize::try_from(index).unwrap_or(0)
}

impl<'a> Sampler<'a> {
    /// `None` when the texture is not complete, or null: the unit then does nothing.
    #[must_use]
    pub fn new(texture: &'a Texture) -> Option<Self> {
        if !texture.is_usable() {
            return None;
        }
        let params = &texture.params;
        let (min_linear, mipmaps) = match params.min_filter {
            tex_param::NEAREST => (false, Mipmaps::None),
            tex_param::LINEAR => (true, Mipmaps::None),
            tex_param::NEAREST_MIPMAP_NEAREST => (false, Mipmaps::Nearest),
            tex_param::LINEAR_MIPMAP_NEAREST => (true, Mipmaps::Nearest),
            tex_param::NEAREST_MIPMAP_LINEAR => (false, Mipmaps::Linear),
            _ => (true, Mipmaps::Linear),
        };
        let mag_linear = params.mag_filter == tex_param::LINEAR;
        // A minified texture must not look sharper than a magnified one.
        let softer = mag_linear && !min_linear && mipmaps != Mipmaps::None;
        let last = match mipmaps {
            Mipmaps::None => 0,
            _ => texture.last_level(),
        };
        Some(Self {
            levels: texture.levels.iter().take(last + 1).flatten().collect(),
            switch: Lod(if softer { Lod::HALF } else { 0 }),
            mag_linear,
            min_linear,
            mipmaps,
            repeat: [params.wrap_s, params.wrap_t].map(|mode| mode == tex_param::REPEAT),
        })
    }

    /// The base internal format, one of [`crate::consts::format`].
    #[must_use]
    pub fn base_format(&self) -> u32 {
        self.levels[0].base
    }

    /// Width and height of level 0.
    pub(crate) fn size(&self) -> [Wide; 2] {
        let base = self.levels[0];
        [base.width, base.height].map(|size| Wide::from_int(i64::try_from(size).unwrap_or(1)))
    }

    /// The level of detail of `unit` at a fragment of a polygon (equation 3.14).
    #[must_use]
    pub fn lod(
        &self,
        interpolator: &Interpolator,
        weights: [i128; 3],
        steps: &[[i128; 3]; 2],
        unit: usize,
    ) -> Lod {
        let [x, y] = self.scales(interpolator, weights, steps, unit);
        Lod::from_square(if x.is_below(y) { y } else { x })
    }

    /// The level of detail of `unit` at a fragment of a line (equation 3.15). The coordinates
    /// change only along the line, so the two squares add up to that of the change along it.
    #[must_use]
    pub fn line_lod(
        &self,
        interpolator: &Interpolator,
        weights: [i128; 3],
        steps: &[[i128; 3]; 2],
        unit: usize,
    ) -> Lod {
        let [x, y] = self.scales(interpolator, weights, steps, unit);
        Lod::from_square(x.plus(y))
    }

    /// The squares of how many texels go by from one pixel to the next, along x and along y.
    fn scales(
        &self,
        interpolator: &Interpolator,
        weights: [i128; 3],
        steps: &[[i128; 3]; 2],
        unit: usize,
    ) -> [Wide; 2] {
        let size = self.size();
        interpolator.slopes(weights, steps, unit).map(|[s, t]| {
            let (u, v) = (s.times(size[0]), t.times(size[1]));
            u.times(u).plus(v.times(v))
        })
    }

    /// The filtered texel at (s, t): red, green, blue and alpha as [`Image::texels`] has them.
    #[must_use]
    pub fn sample(&self, coord: [F; 2], lod: Lod) -> [F; 4] {
        let coord = coord.map(Wide::from);
        let last = self.levels.len() - 1;
        let level = |level: i64| usize::try_from(level).unwrap_or(0).min(last);
        let value = if lod <= self.switch {
            self.filter(0, coord, self.mag_linear)
        } else {
            match self.mipmaps {
                Mipmaps::None => self.filter(0, coord, self.min_linear),
                Mipmaps::Nearest => {
                    self.filter(level(lod.nearest().max(0)), coord, self.min_linear)
                }
                Mipmaps::Linear => {
                    let lower = level(lod.0 >> 48);
                    let near = self.filter(lower, coord, self.min_linear);
                    if lower == last {
                        near
                    } else {
                        let far = self.filter(lower + 1, coord, self.min_linear);
                        let part = Wide::from_int(lod.0 & (Lod::ONE - 1))
                            .divided_by(Wide::from_int(Lod::ONE));
                        core::array::from_fn(|i| lerp(near[i], far[i], part))
                    }
                }
            }
        };
        value.map(Wide::round)
    }

    /// One level at (s, t), by the nearest texel or the four around the point.
    fn filter(&self, level: usize, coord: [Wide; 2], linear: bool) -> [Wide; 4] {
        let image = self.levels[level];
        let size = [image.width, image.height];
        let place =
            |axis: usize| coord[axis].times(Wide::from_int(i64::try_from(size[axis]).unwrap_or(1)));
        let texel = |column: i64, row: i64| {
            let x = wrap(column, size[0], self.repeat[0]);
            let y = wrap(row, size[1], self.repeat[1]);
            let texel = image.texels[y * image.width + x];
            texel.map(|value| Wide::from_int(value.into()))
        };
        let value = if linear {
            let half = Wide::ONE.divided_by(Wide::from_int(2));
            let (column, across) = place(0).minus(half).floor();
            let (row, up) = place(1).minus(half).floor();
            let [right, above] = [column, row].map(|index| index.saturating_add(1));
            let (a, b) = (texel(column, row), texel(right, row));
            let (c, d) = (texel(column, above), texel(right, above));
            core::array::from_fn(|i| lerp(lerp(a[i], b[i], across), lerp(c[i], d[i], across), up))
        } else {
            texel(place(0).floor().0, place(1).floor().0)
        };
        core::array::from_fn(|i| {
            let full = (1_i64 << image.bits[i]) - 1;
            value[i].divided_by(Wide::from_int(full))
        })
    }
}

/// `(1 - part) · a + part · b`, and exactly `a` when they are equal.
fn lerp(a: Wide, b: Wide, part: Wide) -> Wide {
    a.plus(part.times(b.minus(a)))
}

#[cfg(test)]
mod tests;
