// SPDX-License-Identifier: MPL-2.0
//! Render an HDB pass against inline phrase memory. No drawing or memory
//! effect is applied if the supplied adapter declines the current phrase.

use super::{FLAG_REFLECT, FLAG_TRANS, Interrupt, ObjectProcessor, Phase, Raster, Row, Transfer};

impl ObjectProcessor {
    /// Run a line until STOP, a GPU suspension, the clock budget, or a
    /// phrase the caller leaves to the timed engine. Count plot ticks and
    /// transfer clocks against the budget. The adapter may commit a phrase
    /// only if its occupancy fits in the supplied remainder. Return the bus
    /// occupancy and any IRQ.
    pub fn play_line(
        &mut self,
        raster: &mut Raster,
        at: u64,
        budget: u64,
        mut transfer: impl FnMut(Transfer, u64) -> Option<(u64, u64)>,
    ) -> (u64, Option<Interrupt>) {
        let Some(pass) = self.pass.filter(|pass| pass.start == at) else {
            return (0, None);
        };
        let hc = raster.read(4).unwrap_or_default();
        let mut clocks = 0;
        let mut remaining = budget;
        while !self.idle() && remaining != 0 {
            if self.phase == Phase::Pixels && self.row.plot.is_some() {
                if let Some(ticks) = self.row.play_phrase(raster, at, pass, remaining) {
                    remaining -= ticks;
                    if self.row.finished() {
                        self.begin_writeback();
                    }
                } else {
                    remaining -= 1;
                    self.tick_pixels(raster, at);
                }
            } else if let Some(phrase) = self.transfer() {
                let Some((data, cost)) = transfer(phrase, remaining) else {
                    break;
                };
                debug_assert!(cost <= remaining);
                remaining = remaining.saturating_sub(cost);
                clocks += cost;
                if let Some(irq) = self.complete(data, hc) {
                    return (clocks, Some(irq));
                }
            } else if self.phase == Phase::Pixels {
                self.begin_writeback();
            } else {
                break;
            }
        }
        (clocks, None)
    }
}

impl Row {
    /// Plot what is left of the current phrase at once and return the ticks
    /// that [`Row::draw`] would take for it. Scaling, read-modify-write and
    /// 24-bit pixels keep the per-tick path, and so does a phrase that does
    /// not fit in `budget`.
    fn play_phrase(
        &mut self,
        raster: &mut Raster,
        at: u64,
        pass: super::Pass,
        budget: u64,
    ) -> Option<u64> {
        let depth = self.depth();
        if depth > 4 || self.scale.is_some() || self.rmw() || self.cooldown {
            return None;
        }
        let phrase = self.plot?;
        let bits = 1_u32 << depth;
        let count = (64 - self.bit % 64) / bits;
        // Two pixels a tick. The last tick of an odd run ends at the phrase.
        let ticks = u64::from(count.div_ceil(2));
        if ticks > budget {
            return None;
        }

        let logical = u64::MAX >> (64 - bits);
        let base = ((self.attributes >> 38).to_le_bytes()[0] << 1) & !logical.to_le_bytes()[0];
        let transparent = self.attributes & FLAG_TRANS != 0;
        let step = if self.attributes & FLAG_REFLECT == 0 {
            1
        } else {
            -1
        };
        if let Some((clut, line)) = raster.pass_line(pass, at) {
            let mut left = phrase << (self.bit % 64);
            let mut x = self.x;
            for _ in 0..count {
                // The next pixel is the top field of what is left.
                let pixel = left >> (64 - bits);
                left <<= bits;
                // A clipped or transparent pixel still consumes its position.
                if (pixel != 0 || !transparent)
                    && let Some(dst) = usize::try_from(x).ok().and_then(|x| line.get_mut(x))
                {
                    let [low, high, ..] = pixel.to_le_bytes();
                    *dst = if depth == 4 {
                        u16::from_le_bytes([low, high])
                    } else {
                        clut[usize::from(base | low)]
                    };
                }
                x += step;
            }
        }
        // At most 64 pixels, one word each.
        self.x += step * i32::from(count.to_le_bytes()[0]);
        self.bit += count * bits;
        self.plot = self.ahead.take();
        Some(ticks)
    }
}

#[cfg(test)]
mod tests;
