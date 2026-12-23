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
                if remaining >= 2 && self.row.play_words(raster, at, pass) {
                    remaining -= 2;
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
    /// Four native 16-bit words consume a phrase together when it needs
    /// neither scaling nor per-pixel compositing.
    fn play_words(&mut self, raster: &mut Raster, at: u64, pass: super::Pass) -> bool {
        if self.depth() != 4
            || self.scale.is_some()
            || self.rmw()
            || self.attributes & (FLAG_REFLECT | FLAG_TRANS) != 0
            || self.bit % 64 != 0
        {
            return false;
        }
        let Ok(first) = usize::try_from(self.x) else {
            return false;
        };
        let Some(phrase) = self.plot else {
            return false;
        };
        let bytes = phrase.to_be_bytes();
        let words = [
            u16::from_be_bytes([bytes[0], bytes[1]]),
            u16::from_be_bytes([bytes[2], bytes[3]]),
            u16::from_be_bytes([bytes[4], bytes[5]]),
            u16::from_be_bytes([bytes[6], bytes[7]]),
        ];
        if !raster.write_pass(pass, at, first, &words) {
            return false;
        }
        self.x += 4;
        self.bit += 64;
        self.plot = self.ahead.take();
        true
    }
}
