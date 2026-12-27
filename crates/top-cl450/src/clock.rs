// SPDX-License-Identifier: MPL-2.0
//! Reference clock and picture synchronization. See crate note 5.

use top_mpeg1::PictureKind;

const DIVIDER: u64 = 444;
pub(crate) const PERIOD: u64 = 1 << 33;
const WINDOW: u64 = 3000;

/// Action at a picture timing comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Decode,
    /// Keep the previous picture and compare again one picture time later.
    Repeat,
    /// Omit a late B picture.
    Skip,
}

/// Counter and divider phase in the CL450 clock domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReferenceClock {
    count: u64,
    phase: u64,
}

impl ReferenceClock {
    /// Begin on a divider boundary at the given 33-bit count.
    #[must_use]
    pub const fn from_count(count: u64) -> Self {
        Self {
            count: count % PERIOD,
            phase: 0,
        }
    }

    /// Charge chip clocks. Split the interval before adding the old phase
    /// so even the longest representable interval cannot overflow.
    pub fn advance(&mut self, clocks: u64) {
        let phase = self.phase + clocks % DIVIDER;
        self.count = (self.count + clocks / DIVIDER + phase / DIVIDER) % PERIOD;
        self.phase = phase % DIVIDER;
    }

    /// Current value of the 33-bit system clock reference.
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// Compare a target in reference counts. Use `None` before the first
    /// time stamp. Targets must be less than half a counter period away.
    #[must_use]
    pub fn decision(&self, target: Option<u64>, kind: PictureKind) -> Decision {
        let Some(target) = target else {
            return Decision::Decode;
        };
        let ahead = target.wrapping_sub(self.count) % PERIOD;
        if ahead > WINDOW && ahead < PERIOD / 2 {
            Decision::Repeat
        } else if ahead >= PERIOD / 2
            && PERIOD - ahead > WINDOW
            && kind == PictureKind::Bidirectional
        {
            Decision::Skip
        } else {
            Decision::Decode
        }
    }
}
