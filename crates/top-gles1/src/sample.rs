// SPDX-License-Identifier: MPL-2.0
//! Texture sampling: level of detail, wrap modes and filters (§3.7.6 to §3.7.8; crate header,
//! rule 24).

use alloc::vec::Vec;

use crate::consts::tex_param;
use crate::fixed::{COORD_POWER, LOG_BITS, UNIT_BITS, log2, rounded, scaled};
use crate::interpolate::Slopes;
use crate::real::Wide;
use crate::texture::{Image, Texture};

/// A level of detail (λ), in units of 2^-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lod(i64);

/// Fraction bits of a level of detail and of a filter weight.
const FILTER_BITS: u32 = 8;
/// A whole filter weight.
const WHOLE: i64 = 1 << FILTER_BITS;

impl Lod {
    /// One level.
    const ONE: i64 = WHOLE;
    const HALF: i64 = Self::ONE / 2;
    /// What points and point sprites have: one texel for one pixel.
    pub const ZERO: Self = Self(0);
    /// A texture that stands still.
    const LOWEST: Self = Self(i64::MIN);

    /// `⌈self - 1/2⌉` for a value above one half: the nearest level, the lower of two.
    const fn nearest(self) -> i64 {
        (self.0 - Self::HALF + Self::ONE - 1) >> FILTER_BITS
    }

    /// From the square of the scale factor.
    pub(crate) fn from_square(square: Wide) -> Self {
        if Wide::ZERO.is_below(square) {
            // log2 of the root is half the logarithm.
            Self(rounded(square.log2_q48() >> 1, 48 - FILTER_BITS))
        } else {
            Self::LOWEST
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
    pub(crate) fn size(&self) -> [i64; 2] {
        let base = self.levels[0];
        [base.width, base.height].map(|size| i64::try_from(size).unwrap_or(1))
    }

    /// The level of detail at a fragment of a polygon (equation 3.14).
    #[must_use]
    pub(crate) fn lod(&self, slopes: &Slopes) -> Lod {
        self.level(slopes, i64::max)
    }

    /// The level of detail at a fragment of a line (equation 3.15). The coordinates change only
    /// along the line, so the two squares add up to that of the change along it.
    #[must_use]
    pub(crate) fn line_lod(&self, slopes: &Slopes) -> Lod {
        self.level(slopes, |x, y| x + y)
    }

    /// `join` makes one number of the squares of how many texels go by from one pixel to the
    /// next, along x and along y.
    fn level(&self, slopes: &Slopes, join: impl Fn(i64, i64) -> i64) -> Lod {
        let size = self.size();
        let texels = slopes
            .steps
            .map(|step| [0, 1].map(|i| step[i].abs() * size[i]));
        let largest = texels.iter().flatten().max().copied().unwrap_or(0);
        if largest == 0 {
            return Lod::LOWEST;
        }
        // The largest gets 30 bits.
        let power = i32::try_from(largest.leading_zeros()).unwrap_or(0) - 34;
        let [x, y] = texels.map(|step| {
            let [u, v] = step.map(|texels| scaled(texels, power));
            u * u + v * v
        });
        let log = (log2(join(x, y)) >> 1) - (i64::from(power) << LOG_BITS) + slopes.log;
        Lod(rounded(log, LOG_BITS - FILTER_BITS))
    }

    /// The filtered texel at (s, t): red, green, blue and alpha as [`Image::texels`] has them, in
    /// the formats of [`crate::fixed`].
    #[must_use]
    pub fn sample(&self, coord: [i64; 2], lod: Lod) -> [i64; 4] {
        let last = self.levels.len() - 1;
        let level = |level: i64| usize::try_from(level).unwrap_or(0).min(last);
        let alone = |level: usize, linear: bool| {
            self.filter(level, coord, linear)
                .map(|value| rounded(value, FILTER_BITS))
        };
        if lod <= self.switch {
            return alone(0, self.mag_linear);
        }
        match self.mipmaps {
            Mipmaps::None => alone(0, self.min_linear),
            Mipmaps::Nearest => alone(level(lod.nearest().max(0)), self.min_linear),
            Mipmaps::Linear => {
                let lower = level(lod.0 >> FILTER_BITS);
                if lower == last {
                    return alone(lower, self.min_linear);
                }
                let near = self.filter(lower, coord, self.min_linear);
                let far = self.filter(lower + 1, coord, self.min_linear);
                let part = lod.0 & (Lod::ONE - 1);
                core::array::from_fn(|i| rounded(lerp(near[i], far[i], part), 2 * FILTER_BITS))
            }
        }
    }

    /// One level at (s, t), by the nearest texel or the four around the point. The components
    /// have [`FILTER_BITS`] more fraction bits than [`crate::fixed::ONE`].
    fn filter(&self, level: usize, coord: [i64; 2], linear: bool) -> [i64; 4] {
        let image = self.levels[level];
        let size = [image.width, image.height];
        // Sides are powers of two (§3.7.1).
        let place = |axis: usize| {
            let bits = size[axis].max(1).ilog2() + FILTER_BITS;
            scaled(coord[axis], i32::try_from(bits).unwrap_or(0) - COORD_POWER)
        };
        let texel = |column: i64, row: i64| {
            let x = wrap(column, size[0], self.repeat[0]);
            let y = wrap(row, size[1], self.repeat[1]);
            image.texels[y * image.width + x].map(i64::from)
        };
        let value = if linear {
            let places = [0, 1].map(|axis| place(axis) - WHOLE / 2);
            let [column, row] = places.map(|place| place >> FILTER_BITS);
            let [across, up] = places.map(|place| place & (WHOLE - 1));
            let (a, b) = (texel(column, row), texel(column + 1, row));
            let (c, d) = (texel(column, row + 1), texel(column + 1, row + 1));
            core::array::from_fn(|i| lerp(lerp(a[i], b[i], across), lerp(c[i], d[i], across), up))
        } else {
            texel(place(0) >> FILTER_BITS, place(1) >> FILTER_BITS)
                .map(|value| value * WHOLE * WHOLE)
        };
        core::array::from_fn(|i| {
            let full = (1_i64 << image.bits[i]) - 1;
            ((value[i] << (UNIT_BITS - FILTER_BITS)) + full / 2) / full
        })
    }
}

/// `(1 - part) · a + part · b`, times [`WHOLE`].
fn lerp(a: i64, b: i64, part: i64) -> i64 {
    a * (WHOLE - part) + b * part
}

#[cfg(test)]
mod tests;
