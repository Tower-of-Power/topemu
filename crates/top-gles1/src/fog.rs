// SPDX-License-Identifier: MPL-2.0
//! The fog factor of a vertex and the fog of a fragment (§3.8; crate header, rules 4 and 18).

use crate::consts::fog;
use crate::real::{Wide, clamp01};
use crate::state::{F, F_ONE, Fog};

/// How far a vertex is from the eye.
pub(crate) fn distance(eye: &[F; 4]) -> Wide {
    let [x, y, z, w] = eye.map(Wide::from);
    let [x, y, z] = [x, y, z].map(|a| a.divided_by(w));
    x.times(x).plus(y.times(y)).plus(z.times(z)).root()
}

impl Fog {
    /// The factor for a vertex at `eye`: 1 leaves its colour alone, 0 is all fog.
    pub(crate) fn factor(&self, eye: &[F; 4]) -> F {
        if !self.enabled {
            return F_ONE;
        }
        let distance = distance(eye);
        let depth = Wide::from(self.density).times(distance);
        let factor = match self.mode {
            fog::LINEAR => {
                let [start, end] = [self.start, self.end].map(Wide::from);
                end.minus(distance).divided_by(end.minus(start))
            }
            fog::EXP2 => depth.times(depth).negated().exp(),
            _ => depth.negated().exp(),
        };
        clamp01(factor.round())
    }

    /// Blend a fragment's colour with the fog colour; alpha is not changed.
    #[must_use]
    pub fn blend(&self, color: [F; 4], factor: F) -> [F; 4] {
        if !self.enabled {
            return color;
        }
        let factor = Wide::from(factor);
        let rest = Wide::ONE.minus(factor);
        let mix = |i: usize| {
            let own = factor.times(Wide::from(color[i]));
            clamp01(own.plus(rest.times(Wide::from(self.color[i]))).round())
        };
        [mix(0), mix(1), mix(2), color[3]]
    }
}

#[cfg(test)]
mod tests;
