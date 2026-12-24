// SPDX-License-Identifier: MPL-2.0
//! The values at a fragment of a polygon (§3.5.1, equation 3.6; crate header, rule 22), and
//! flat shading (§2.12.6).

use crate::consts::shade;
use crate::limits::TEXTURE_UNITS;
use crate::real::Wide;
use crate::state::{Context, F};
use crate::transform::Processed;

/// What a fragment takes from its polygon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Values {
    /// Window depth.
    pub depth: F,
    pub color: [F; 4],
    /// Texture coordinates s and t of each unit, divided by q.
    pub tex_coord: [[F; 2]; TEXTURE_UNITS],
    pub fog: F,
}

/// Three corners prepared for interpolation.
pub struct Interpolator<'a> {
    corners: [&'a Processed; 3],
    depth: [Wide; 3],
    /// 1 / w of each corner.
    inverse_w: [Wide; 3],
    /// Use the front colours.
    front: bool,
}

fn sum(terms: [Wide; 3]) -> Wide {
    let [a, b, c] = terms;
    a.plus(b).plus(c)
}

impl<'a> Interpolator<'a> {
    /// `corners` have a `w` above zero, as clipping leaves them; `depth` is their window depth.
    #[must_use]
    pub fn new(corners: [&'a Processed; 3], depth: [F; 3], front: bool) -> Self {
        Self {
            corners,
            depth: depth.map(Wide::from),
            inverse_w: corners.map(|corner| Wide::ONE.divided_by(Wide::from(corner.clip[3]))),
            front,
        }
    }

    /// The sum of one value of the corners, each times its weight.
    fn mix(&self, weights: &[Wide; 3], value: impl Fn(&Processed) -> F) -> Wide {
        sum([0, 1, 2].map(|i| weights[i].times(Wide::from(value(self.corners[i])))))
    }

    /// The values where the corners have these weights ([`crate::raster::Fragment`]).
    #[must_use]
    pub fn at(&self, weights: [i128; 3]) -> Values {
        let weights = weights.map(Wide::from_wide_int);
        let linear = sum([0, 1, 2].map(|i| weights[i].times(self.depth[i])));
        let depth = linear.over(sum(weights));

        let weights = [0, 1, 2].map(|i| weights[i].times(self.inverse_w[i]));
        let total = sum(weights);
        let weights = weights.map(|weight| weight.divided_by(total));
        Values {
            depth,
            color: core::array::from_fn(|i| {
                self.mix(&weights, |corner| {
                    if self.front {
                        corner.front[i]
                    } else {
                        corner.back[i]
                    }
                })
                .round()
            }),
            tex_coord: core::array::from_fn(|unit| {
                let q = self.mix(&weights, |corner| corner.tex_coord[unit][3]);
                [0, 1].map(|i| {
                    self.mix(&weights, |corner| corner.tex_coord[unit][i])
                        .over(q)
                })
            }),
            fog: self.mix(&weights, |corner| corner.fog).round(),
        }
    }
}

impl Interpolator<'_> {
    /// How the texture coordinates of `unit` change from pixel to pixel at `weights`: s and t
    /// along x, then along y. `steps` comes from [`crate::raster::weight_steps`].
    #[must_use]
    pub(crate) fn slopes(
        &self,
        weights: [i128; 3],
        steps: &[[i128; 3]; 2],
        unit: usize,
    ) -> [[Wide; 2]; 2] {
        let scale = |weights: [i128; 3]| {
            let weights = weights.map(Wide::from_wide_int);
            [0, 1, 2].map(|i| weights[i].times(self.inverse_w[i]))
        };
        let part = |weights: &[Wide; 3], i| self.mix(weights, |c| c.tex_coord[unit][i]);
        let here = scale(weights);
        let q = part(&here, 3);
        // s = S / Q with S and Q linear in x and y, so s' = (S' Q - S Q') / Q².
        steps.map(|step| {
            let step = scale(step);
            let q_step = part(&step, 3);
            [0, 1].map(|i| {
                let across = part(&step, i).times(q).minus(part(&here, i).times(q_step));
                across.divided_by(q.times(q))
            })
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
