// SPDX-License-Identifier: MPL-2.0
//! The fog factor of a vertex (§3.8; crate header, rules 4 and 18).

use crate::consts::fog;
use crate::real::{Wide, clamp01};
use crate::state::{F, F_ONE, Fog};

impl Fog {
    /// The factor for a vertex at `eye`: 1 leaves its colour alone, 0 is all fog.
    pub(crate) fn factor(&self, eye: &[F; 4]) -> F {
        if !self.enabled {
            return F_ONE;
        }
        let [x, y, z, w] = eye.map(Wide::from);
        let [x, y, z] = [x, y, z].map(|a| a.divided_by(w));
        let distance = x.times(x).plus(y.times(y)).plus(z.times(z)).root();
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
}

#[cfg(test)]
mod tests;
