// SPDX-License-Identifier: MPL-2.0
//! Blending (§4.1.7; crate header, rule 27).

use crate::consts::blend;
use crate::output::{COLOR_MAX, unpack};
use crate::state::Fragment;

/// The colours of a fragment and of its pixel for one component, as whole numbers that stand
/// for fractions of `one`.
struct Terms {
    source: u64,
    source_alpha: u64,
    stored: u64,
    one: u64,
}

impl Terms {
    /// The factor that `function` names, in the same units (table 4.1).
    fn factor(&self, function: u32) -> u64 {
        match function {
            // The buffer has no alpha, so the stored one is 1. The factor that saturates is
            // the smaller of the source's alpha and one minus the stored one.
            blend::ZERO | blend::ONE_MINUS_DST_ALPHA | blend::SRC_ALPHA_SATURATE => 0,
            blend::SRC_COLOR => self.source,
            blend::ONE_MINUS_SRC_COLOR => self.one - self.source,
            blend::DST_COLOR => self.stored,
            blend::ONE_MINUS_DST_COLOR => self.one - self.stored,
            blend::SRC_ALPHA => self.source_alpha,
            blend::ONE_MINUS_SRC_ALPHA => self.one - self.source_alpha,
            _ => self.one,
        }
    }
}

impl Fragment {
    /// The red, green and blue that leave the blending stage, 8 bits each like the four
    /// components of `color`. `stored` is the pixel's colour in 5:6:5.
    pub(crate) fn blended(&self, color: [u32; 4], stored: u16) -> [u32; 3] {
        let [red, green, blue, alpha] = color;
        let color = [red, green, blue];
        if !self.blend || self.logic_op_enabled {
            return color;
        }
        let stored = unpack(stored);
        [0, 1, 2].map(|i| {
            let max = COLOR_MAX[i];
            let terms = Terms {
                source: (color[i] * max).into(),
                source_alpha: (alpha * max).into(),
                stored: (stored[i] * 255).into(),
                one: (max * 255).into(),
            };
            let whole = terms.one * terms.one;
            let sum = terms.source * terms.factor(self.blend_src)
                + terms.stored * terms.factor(self.blend_dst);
            // To 8 bits, rounded to nearest. No sum lies halfway: `whole` is odd.
            let rounded = (sum.min(whole) * 255 * 2 + whole) / (whole * 2);
            u32::try_from(rounded).unwrap_or(255)
        })
    }
}

#[cfg(test)]
mod tests;
