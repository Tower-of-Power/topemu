// SPDX-License-Identifier: MPL-2.0
//! The values at a fragment of a polygon (§3.5.1, equation 3.6; crate header, rules 22 and
//! 40), and flat shading (§2.12.6).
//!
//! [`Interpolator::new`] runs once for each triangle or line and turns the values of the corners
//! into integers. What it returns, and all that runs for a fragment, has integers only.

use crate::consts::shade;
use crate::fixed::{self, COORD_BITS, COORD_POWER, LOG_BITS, log2, rounded, scaled, unit};
use crate::limits::TEXTURE_UNITS;
use crate::real::Wide;
use crate::state::{Context, F};
use crate::transform::Processed;

/// What a fragment takes from its polygon, in the formats of [`crate::fixed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Values {
    /// Window depth.
    pub depth: i64,
    pub color: [i64; 4],
    /// Texture coordinates s and t of each unit, divided by q. They are 0 for a unit without a
    /// texture.
    pub tex_coord: [[i64; 2]; TEXTURE_UNITS],
    pub fog: i64,
}

/// No integer that stands for a value of a corner is further from zero than 2 to this power.
const VALUE_BITS: u32 = 29;
const VALUE_POWER: i32 = 29;
/// Fraction bits of the share that a corner has in a fragment.
const SHARE_BITS: u32 = 30;

/// The power of two that brings the largest of `values` just below 2^[`VALUE_BITS`].
fn fitting_power(values: impl IntoIterator<Item = Wide>) -> i32 {
    values
        .into_iter()
        .filter(|value| !value.is_zero())
        .map(Wide::exponent)
        .max()
        .map_or(0, |exponent| VALUE_POWER - 1 - exponent)
}

/// `value · 2^power` as an integer.
fn fitted(value: Wide, power: i32) -> i64 {
    const LIMIT: i64 = 1 << VALUE_BITS;
    value.scaled(power).to_int().clamp(-LIMIT, LIMIT)
}

fn sum(terms: [Wide; 3]) -> Wide {
    let [a, b, c] = terms;
    a.plus(b).plus(c)
}

/// The sum of the products of two lists.
fn dot(a: &[i64; 3], b: &[i64; 3]) -> i64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `n / d` with [`COORD_BITS`] fraction bits, to the nearest.
fn quotient(n: i64, d: i64) -> i64 {
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d.max(1)) };
    ((n << COORD_BITS) + d / 2).div_euclid(d)
}

/// The texture coordinates of one unit.
struct Coords {
    /// s and t of the corners, and q.
    st: [[i64; 3]; 2],
    q: [i64; 3],
    /// What `s / q` is multiplied by: 2 to this power.
    power: i32,
    slopes: SlopeSetup,
}

/// What the change of the coordinates from pixel to pixel is computed from.
///
/// With S, T and Q for s, t and q divided by `w`, which are linear in the window, the
/// coordinate S / Q changes by (S' - (S / Q) Q') / Q. To lose nothing where the two terms are
/// nearly equal, s and t are counted from the corner with the largest Q.
struct SlopeSetup {
    /// Q of the corners.
    q: [i64; 3],
    /// s and t of the corner they are counted from.
    origin: [i64; 2],
    /// S' and T' along x, then along y.
    st_steps: [[i64; 2]; 2],
    /// Q' along x and along y, times 2^`reach`.
    q_steps: [i64; 2],
    /// Neither s nor t gets further than 2^`reach` from the origin.
    reach: i32,
    /// The logarithm of the unit that a slope is counted in, with [`LOG_BITS`] fraction bits.
    log: i64,
}

impl SlopeSetup {
    fn new([s, t, q]: &[[Wide; 3]; 3], inverse_w: &[Wide; 3], steps: &[[i64; 3]; 2]) -> Self {
        let over_w = |values: [Wide; 3]| [0, 1, 2].map(|i| values[i].times(inverse_w[i]));
        let part = over_w(*q);
        let nearest = [1, 2].into_iter().fold(0, |best, i| {
            if part[best].is_below(part[i]) {
                i
            } else {
                best
            }
        });
        let origin = [s, t].map(|values| values[nearest].divided_by(q[nearest]));
        let from_origin = [(s, origin[0]), (t, origin[1])]
            .map(|(values, origin)| over_w([0, 1, 2].map(|i| values[i].minus(origin.times(q[i])))));
        let along = |values: &[Wide; 3], step: &[i64; 3]| {
            sum([0, 1, 2].map(|i| values[i].times(Wide::from_int(step[i]))))
        };
        let st_steps = steps.map(|step| from_origin.map(|values| along(&values, &step)));
        let distances = [(s, origin[0]), (t, origin[1])]
            .map(|(values, origin)| [0, 1, 2].map(|i| values[i].divided_by(q[i]).minus(origin)));
        let furthest = distances
            .into_iter()
            .flatten()
            .filter(|distance| !distance.is_zero())
            .map(Wide::exponent)
            .max();
        let reach = furthest.map_or(0, |exponent| (exponent + 1).clamp(-64, 64));
        let q_steps = steps.map(|step| match furthest {
            Some(_) => along(&part, &step).scaled(reach),
            // Coordinates that are the same everywhere do not change.
            None => Wide::ZERO,
        });
        let power = fitting_power(st_steps.into_iter().flatten().chain(q_steps));
        let q_power = fitting_power(part);
        Self {
            q: part.map(|value| fitted(value, q_power)),
            origin: origin.map(fixed::coord),
            st_steps: st_steps.map(|steps| steps.map(|value| fitted(value, power))),
            q_steps: q_steps.map(|value| fitted(value, power)),
            reach,
            log: i64::from(q_power - power) << LOG_BITS,
        }
    }
}

impl Coords {
    fn new(corners: [[F; 4]; 3], inverse_w: &[Wide; 3], steps: &[[i64; 3]; 2]) -> Self {
        let [s, t, q] = [0, 1, 3].map(|i| corners.map(|corner| Wide::from(corner[i])));
        let power = fitting_power(s.into_iter().chain(t));
        let q_power = fitting_power(q);
        Self {
            st: [s, t].map(|values| values.map(|value| fitted(value, power))),
            q: q.map(|value| fitted(value, q_power)),
            power: q_power - power,
            slopes: SlopeSetup::new(&[s, t, q], inverse_w, steps),
        }
    }
}

/// How the texture coordinates change from pixel to pixel.
pub(crate) struct Slopes {
    /// s and t along x, then along y, in a unit of its own.
    pub steps: [[i64; 2]; 2],
    /// The base 2 logarithm of that unit, with [`LOG_BITS`] fraction bits.
    pub log: i64,
}

/// Three corners prepared for interpolation.
pub struct Interpolator {
    depth: [i64; 3],
    /// 1 / w of each corner, in a common unit.
    inverse_w: [i64; 3],
    /// Each component at the three corners.
    color: [[i64; 3]; 4],
    fog: [i64; 3],
    /// For the units that have a texture.
    coords: [Option<Coords>; TEXTURE_UNITS],
}

impl Interpolator {
    /// `corners` have a `w` above zero, as clipping leaves them; `depth` is their window depth.
    /// `steps` comes from [`crate::raster::weight_steps`] or [`crate::line::weight_steps`], and
    /// `units` tells which texture units need coordinates.
    #[must_use]
    pub fn new(
        corners: [&Processed; 3],
        depth: [F; 3],
        front: bool,
        steps: &[[i64; 3]; 2],
        units: [bool; TEXTURE_UNITS],
    ) -> Self {
        let inverse_w = corners.map(|corner| Wide::ONE.divided_by(Wide::from(corner.clip[3])));
        let power = fitting_power(inverse_w);
        let colors = corners.map(|corner| if front { corner.front } else { corner.back });
        Self {
            depth: depth.map(fixed::depth),
            // A corner too far away for this unit keeps the smallest part.
            inverse_w: inverse_w.map(|value| fitted(value, power).max(1)),
            color: core::array::from_fn(|i| colors.map(|color| unit(color[i]))),
            fog: corners.map(|corner| unit(corner.fog)),
            coords: core::array::from_fn(|n| {
                let corners = corners.map(|corner| corner.tex_coord[n]);
                units[n].then(|| Coords::new(corners, &inverse_w, steps))
            }),
        }
    }

    /// The part that each corner has in a fragment. They add up to 1.
    fn shares(&self, weights: &[i64; 3]) -> [i64; 3] {
        let parts = [0, 1, 2].map(|i| weights[i] * self.inverse_w[i]);
        let total = (parts[0] + parts[1] + parts[2]).max(1);
        // The upper 32 bits of the sum, and the same bits of its terms.
        let zeros = total.leading_zeros() - 1;
        let upper = |value: i64| value << zeros >> 31;
        let share = |i: usize| (upper(parts[i]) << SHARE_BITS) / upper(total);
        let [b, c] = [share(1), share(2)];
        [(1 << SHARE_BITS) - b - c, b, c]
    }

    /// The values where the corners have these weights ([`crate::raster::Fragment`]).
    #[must_use]
    pub fn at(&self, weights: [i64; 3]) -> Values {
        let total = (weights[0] + weights[1] + weights[2]).max(1);
        let shares = self.shares(&weights);
        let mix = |values: &[i64; 3]| rounded(dot(&shares, values), SHARE_BITS);
        Values {
            depth: (dot(&weights, &self.depth) + total / 2) / total,
            color: self.color.each_ref().map(mix),
            tex_coord: self.coords.each_ref().map(|coords| {
                coords.as_ref().map_or([0; 2], |coords| {
                    let q = mix(&coords.q);
                    coords
                        .st
                        .each_ref()
                        .map(|values| scaled(quotient(mix(values), q), coords.power))
                })
            }),
            fog: mix(&self.fog),
        }
    }

    /// How the texture coordinates of `unit`, which are `coord` at `weights`, change from pixel
    /// to pixel.
    pub(crate) fn slopes(&self, weights: [i64; 3], coord: [i64; 2], unit: usize) -> Option<Slopes> {
        const LIMIT: i64 = 1 << VALUE_BITS;
        let setup = &self.coords[unit].as_ref()?.slopes;
        // In parts of the reach.
        let away = [0, 1].map(|i| {
            let away = coord[i].saturating_sub(setup.origin[i]);
            scaled(away, VALUE_POWER - COORD_POWER - setup.reach).clamp(-LIMIT, LIMIT)
        });
        Some(Slopes {
            steps: [0, 1].map(|axis| {
                [0, 1].map(|i| {
                    let bend = rounded(setup.q_steps[axis] * away[i], VALUE_BITS);
                    setup.st_steps[axis][i] - bend
                })
            }),
            log: setup.log - log2(dot(&weights, &setup.q)),
        })
    }
}

impl Context {
    /// Give all corners of a primitive one colour when shading is flat. The corners are in the
    /// order of [`crate::assembly::Primitive`], where the last one has the colour, and not
    /// clipped yet.
    pub fn flatten(&self, corners: &mut [Processed]) {
        if self.lighting.shade_model != shade::FLAT {
            return;
        }
        if let Some((last, others)) = corners.split_last_mut() {
            for corner in others {
                (corner.front, corner.back) = (last.front, last.back);
            }
        }
    }
}

#[cfg(test)]
mod tests;
