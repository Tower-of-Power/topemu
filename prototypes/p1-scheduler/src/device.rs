// SPDX-License-Identifier: MPL-2.0
//! Lazily advanced device. The only state that matters is a function of the
//! timestamp reached, so splitting an advance does not change the result.
//!
//! The IRQ predicate is a placeholder square wave on the scanline table. It
//! exists so a sample has an input edge to observe.

use crate::tables::SCANLINE_TICKS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LazyEdge {
    pub now: u64,
    pub period: u64,
    /// How many period boundaries were crossed while advancing. Associative.
    pub edges: u64,
}

impl LazyEdge {
    pub fn new(period: u64) -> Self {
        Self {
            now: 0,
            period,
            edges: 0,
        }
    }

    pub fn vdp() -> Self {
        Self::new(SCANLINE_TICKS)
    }

    pub fn advance_to(&mut self, t: u64) {
        assert!(
            t >= self.now,
            "lazy device advanced backwards {} -> {t}",
            self.now
        );
        if self.period > 0 {
            self.edges += t / self.period - self.now / self.period;
        }
        self.now = t;
    }

    pub fn next_input_change(&self) -> u64 {
        if self.period == 0 {
            return self.now;
        }
        (self.now / self.period + 1) * self.period
    }

    /// PLACEHOLDER level. High for the first eighth of each scanline.
    pub fn irq_high(tick: u64) -> bool {
        if SCANLINE_TICKS == 0 {
            return false;
        }
        tick % SCANLINE_TICKS < SCANLINE_TICKS / 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_splits_associate() {
        let points = [
            0u64,
            1,
            100,
            SCANLINE_TICKS - 1,
            SCANLINE_TICKS,
            SCANLINE_TICKS + 7,
            50_000,
            123_456,
        ];
        for i in 0..points.len() {
            for j in i..points.len() {
                for k in j..points.len() {
                    let mut split = LazyEdge::vdp();
                    split.advance_to(points[i]);
                    split.advance_to(points[j]);
                    split.advance_to(points[k]);
                    let mut direct = LazyEdge::vdp();
                    direct.advance_to(points[k]);
                    assert_eq!(
                        split.edges, direct.edges,
                        "{} {} {}",
                        points[i], points[j], points[k]
                    );
                    assert_eq!(split.now, direct.now);
                    assert_eq!(split.next_input_change(), direct.next_input_change());
                }
            }
        }
    }
}
