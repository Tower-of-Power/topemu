// SPDX-License-Identifier: MPL-2.0
//! SNES 48 kHz stereo projection (ADR-0028 §6).

use top_bus::av::SourceId;
use top_state::pod_struct;

/// One canonical 48 kHz output pair. Index zero closes at 1/48,000 s.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesSample {
    pub source: SourceId,
    pub index: u64,
    pub stereo: [i16; 2],
}

/// Exact integration of held PCM over successive integer-weighted intervals.
/// An interval's unit is supplied by the board clock projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnesMixer {
    index: u64,
    elapsed: u64,
    area: [i64; 2],
    held: [i16; 2],
}

pod_struct!(SnesMixer {
    1 => index: u64, 2 => elapsed: u64, 3 => area: [i64; 2], 4 => held: [i16; 2],
});

impl SnesMixer {
    /// Silence held from the start of interval zero.
    pub const COLD: Self = Self::from_hold(0, [0; 2]);

    /// Start a presentation projection at the canonical interval index.
    #[must_use]
    pub const fn from_hold(index: u64, held: [i16; 2]) -> Self {
        Self {
            index,
            elapsed: 0,
            area: [0; 2],
            held,
        }
    }

    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub const fn elapsed(&self) -> u64 {
        self.elapsed
    }

    #[must_use]
    pub fn valid(&self, width: u64) -> bool {
        self.elapsed <= width
            && width <= 12_816 * 709_379
            && self
                .area
                .iter()
                .all(|area| area.unsigned_abs() <= self.elapsed * 32_768)
    }

    fn integrate(&mut self, elapsed: u64) {
        let span = i64::try_from(elapsed.saturating_sub(self.elapsed)).unwrap_or_default();
        for (area, value) in self.area.iter_mut().zip(self.held) {
            *area += i64::from(value) * span;
        }
        self.elapsed = elapsed;
    }

    /// Set a new source level after integrating the previous hold to the
    /// given offset from the latest published boundary.
    pub fn change(&mut self, elapsed: u64, held: [i16; 2]) {
        self.integrate(elapsed);
        self.held = held;
    }

    /// Close the current interval. Signed integer division truncates toward
    /// zero. The board supplies a fixed, positive width and ordered positions.
    #[must_use]
    pub fn close(&mut self, width: u64) -> SnesSample {
        self.integrate(width);
        let divisor = i64::try_from(width).unwrap_or_default().max(1);
        let stereo = self.area.map(|area| {
            let mean = (area / divisor).clamp(i64::from(i16::MIN), i64::from(i16::MAX));
            i16::try_from(mean).unwrap_or_default()
        });
        let index = self.index;
        self.index += 1;
        self.elapsed = 0;
        self.area = [0; 2];
        SnesSample {
            source: SourceId::SnesApu,
            index,
            stereo,
        }
    }
}
