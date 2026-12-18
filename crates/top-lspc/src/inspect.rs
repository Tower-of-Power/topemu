// SPDX-License-Identifier: MPL-2.0
//! Read-only sprite-list inspection for the debugger (T-NEO-DBG7).
//!
//! The renderer admits the first 96 vertically eligible sprites of a line and loses
//! the rest (§2.4, \[10] Hardware pp. 4 and 18, official for the count and the overflow
//! order). A debugger needs the count before the cut, so this view repeats only the
//! eligibility test of the renderer, without drawing and without the cut at 96. It
//! reads the VRAM words the renderer reads, changes nothing, and is never part of
//! state, a digest or a savestate.

use super::{FIRST_VISIBLE_LINE, HEIGHT, Lspc};

impl Lspc {
    /// For each displayed line, how many of sprites 1 through 381 are vertically
    /// eligible, counted on the current sprite list and with no limit.
    ///
    /// A sprite with the sticky bit set inherits the vertical position and height of
    /// the sprite before it, as the renderer does, and a height of zero covers no line.
    /// The count is the whole list on one cut, not what a mid-field write left on a
    /// line that was already prepared. A count above 96 is a line on which the chip
    /// drops sprites.
    #[must_use]
    pub fn eligible_sprites_per_line(&self) -> [u16; HEIGHT] {
        let mut counts = [0_u16; HEIGHT];
        let (mut y, mut height) = (0_usize, 0_usize);
        for sprite in 1..=381 {
            let control = self.vram_word(0x8200 + sprite);
            if control & 0x40 == 0 {
                y = (512 - usize::from(control >> 7)) & 511;
                height = usize::from(control & 63);
            }
            if height == 0 {
                continue;
            }
            for (line, count) in counts.iter_mut().enumerate() {
                let relative = (512 + FIRST_VISIBLE_LINE + line - 8 - y) & 511;
                if relative < 16 * height {
                    *count = count.saturating_add(1);
                }
            }
        }
        counts
    }
}
