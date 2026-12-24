// SPDX-License-Identifier: MPL-2.0
//! The fog factor of a vertex and the fog of a fragment (§3.8; crate header, rules 4 and 18).

use crate::consts::fog;
use crate::fixed::{ONE, UNIT_BITS, rounded, unit};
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

    /// The fog made ready for the fragments of one draw.
    pub(crate) fn veil(&self) -> Veil {
        Veil {
            color: self.enabled.then(|| self.color.map(unit)),
        }
    }
}

/// The fog of a fragment, in the formats of [`crate::fixed`].
pub(crate) struct Veil {
    /// `None` when fog is off.
    color: Option<[i64; 4]>,
}

impl Veil {
    /// Blend a fragment's colour with the fog colour; alpha is not changed.
    pub(crate) fn blend(&self, color: [i64; 4], factor: i64) -> [i64; 4] {
        let Some(fog) = &self.color else {
            return color;
        };
        let mix = |i: usize| rounded(factor * color[i] + (ONE - factor) * fog[i], UNIT_BITS);
        [mix(0), mix(1), mix(2), color[3]]
    }
}

#[cfg(test)]
mod tests;
