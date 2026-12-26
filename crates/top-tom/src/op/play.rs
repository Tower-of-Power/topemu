// SPDX-License-Identifier: MPL-2.0
//! Render an HDB pass against inline phrase memory. No drawing or memory
//! effect is applied if the supplied adapter declines the current phrase.

use super::{FLAG_REFLECT, FLAG_TRANS, Interrupt, ObjectProcessor, Phase, Raster, Row, Transfer};

/// Inline memory adapter. The optional callbacks receive the same latches
/// and accepted stores as a timed pass, including the fast phrase path.
pub trait LineBus {
    const DRAW: bool = false;

    fn transfer(&mut self, slot: Transfer, remaining: u64) -> Option<(u64, u64)>;

    fn latched(&mut self, _engine: &ObjectProcessor, _raster: &Raster, _stage: super::Stage) {}

    fn written(&mut self, _word: usize, _data: &[u16]) {}
}

impl<F: FnMut(Transfer, u64) -> Option<(u64, u64)>> LineBus for F {
    fn transfer(&mut self, slot: Transfer, remaining: u64) -> Option<(u64, u64)> {
        self(slot, remaining)
    }
}

impl ObjectProcessor {
    /// Run a line until STOP, a GPU suspension, the clock budget, or a
    /// phrase the caller leaves to the timed engine. Count plot ticks and
    /// transfer clocks against the budget. The adapter may commit a phrase
    /// only if its occupancy fits in the supplied remainder. Return the bus
    /// occupancy and any IRQ.
    pub fn play_line<B: LineBus>(
        &mut self,
        raster: &mut Raster,
        at: u64,
        budget: u64,
        mut bus: B,
    ) -> (u64, Option<Interrupt>) {
        let Some(pass) = self.pass.filter(|pass| pass.start == at) else {
            return (0, None);
        };
        let hc = raster.read(4).unwrap_or_default();
        let mut clocks = 0;
        let mut remaining = budget;
        while !self.idle() && remaining != 0 {
            if self.phase == Phase::Pixels && self.row.plot.is_some() {
                let mut written = |x, data: &[u16]| {
                    if B::DRAW {
                        bus.written(x, data);
                    }
                };
                if let Some(ticks) = self
                    .row
                    .play_phrase(raster, at, pass, remaining, &mut written)
                {
                    remaining -= ticks;
                    if self.row.finished() {
                        self.begin_writeback();
                    }
                } else {
                    remaining -= 1;
                    self.tick_pixels_observed(raster, at, &mut written);
                }
            } else if let Some(phrase) = self.transfer() {
                let Some((data, cost)) = bus.transfer(phrase, remaining) else {
                    break;
                };
                debug_assert!(cost <= remaining);
                remaining = remaining.saturating_sub(cost);
                clocks += cost;
                let stage = B::DRAW.then(|| self.draw_latch(data)).flatten();
                let irq = self.complete(data, hc);
                if let Some(stage) = stage {
                    bus.latched(self, raster, stage);
                }
                if let Some(irq) = irq {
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
        written: &mut impl FnMut(usize, &[u16]),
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
                    && let Ok(word) = usize::try_from(x)
                    && let Some(dst) = line.get_mut(word)
                {
                    let [low, high, ..] = pixel.to_le_bytes();
                    *dst = if depth == 4 {
                        u16::from_le_bytes([low, high])
                    } else {
                        clut[usize::from(base | low)]
                    };
                    written(word, &[*dst]);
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
