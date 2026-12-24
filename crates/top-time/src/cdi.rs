// SPDX-License-Identifier: MPL-2.0
//! Philips CD-i board clock grid (ADR-0054 §2).
//!
//! The rate is the same for both television standards. The standard selects
//! the video crystal, and with it the length of a processor clock and a line.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The television standard of the player, fixed for a powered board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdiStandard {
    /// 625 lines, 30 MHz video crystal.
    Hz50,
    /// 525 lines, 4,320,000,000 / 143 Hz video crystal.
    Hz60,
}

/// One board timeline. External streams must bind the standard as well as the
/// domain tag carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdiTimebase {
    standard: CdiStandard,
}

impl CdiTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Cdi;
    pub const TICKS_PER_SECOND: u64 = 423_360_000_000;
    /// Exclusive end of live time. The second between it and `u64::MAX`
    /// is room for the longest step, so an admitted step cannot cross.
    pub const HORIZON: u64 = u64::MAX - Self::TICKS_PER_SECOND;
    /// Clock of the disc interface, 22,579,200 Hz.
    pub const CDIC_CLOCK: u64 = 18_750;
    /// Second clock of the disc interface, 19,353,600 Hz.
    pub const CDIC_SECOND_CLOCK: u64 = 21_875;
    /// One disc sector, 75 a second.
    pub const DISC_SECTOR: u64 = Self::TICKS_PER_SECOND / 75;
    /// One sample of CD audio, 44,100 a second.
    pub const AUDIO_SAMPLE: u64 = Self::TICKS_PER_SECOND / 44_100;
    /// Clock of the control microcontroller, 4 MHz.
    pub const MICROCONTROLLER_CLOCK: u64 = Self::TICKS_PER_SECOND / 4_000_000;
    /// One sample of the 48 kHz host output.
    pub const HOST_SAMPLE: u64 = Self::TICKS_PER_SECOND / 48_000;

    #[must_use]
    pub const fn new(standard: CdiStandard) -> Self {
        Self { standard }
    }

    #[must_use]
    pub const fn standard(self) -> CdiStandard {
        self.standard
    }

    /// One period of the video crystal, which also feeds the processor.
    #[must_use]
    pub const fn video_crystal(self) -> u64 {
        match self.standard {
            CdiStandard::Hz50 => 14_112,
            CdiStandard::Hz60 => 14_014,
        }
    }

    /// One processor clock: two crystal periods.
    #[must_use]
    pub const fn processor_clock(self) -> u64 {
        2 * self.video_crystal()
    }

    /// One tick of the processor's timers: 192 crystal periods.
    #[must_use]
    pub const fn timer_tick(self) -> u64 {
        192 * self.video_crystal()
    }

    /// One line: 1,920 crystal periods.
    #[must_use]
    pub const fn line(self) -> u64 {
        1_920 * self.video_crystal()
    }

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Check the standard and both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(
        self,
        standard: CdiStandard,
        from: Time,
        target: Time,
    ) -> Option<(u64, u64)> {
        (self.standard == standard
            && self.is_live(from)
            && self.is_live(target)
            && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    /// Compute a live deadline. The caller maps horizon exhaustion to its stop type.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time::cdi(edge)),
            _ => None,
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at)
                && clock.domain == Self::REFERENCE_DOMAIN
                && clock.phase < clock.period.get()
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for CdiTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(self.is_live(a) && self.is_live(b));
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, time: Time) -> u64 {
        assert!(self.is_live(time));
        time.edge
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ50: CdiTimebase = CdiTimebase::new(CdiStandard::Hz50);
    const HZ60: CdiTimebase = CdiTimebase::new(CdiStandard::Hz60);

    #[test]
    fn grid_matches_the_decision_tables() {
        for (grid, crystal_hz, table) in [
            (
                HZ50,
                (30_000_000, 1),
                [14_112, 28_224, 2_709_504, 27_095_040],
            ),
            (
                HZ60,
                (4_320_000_000, 143),
                [14_014, 28_028, 2_690_688, 26_906_880],
            ),
        ] {
            let ours = [
                grid.video_crystal(),
                grid.processor_clock(),
                grid.timer_tick(),
                grid.line(),
            ];
            assert_eq!(ours, table);
            let (hz, over) = crystal_hz;
            assert_eq!(
                grid.video_crystal() * hz,
                CdiTimebase::TICKS_PER_SECOND * over
            );
        }
        for (period, ticks, hz) in [
            (CdiTimebase::CDIC_CLOCK, 18_750, 22_579_200),
            (CdiTimebase::CDIC_SECOND_CLOCK, 21_875, 19_353_600),
            (CdiTimebase::DISC_SECTOR, 5_644_800_000, 75),
            (CdiTimebase::AUDIO_SAMPLE, 9_600_000, 44_100),
            (CdiTimebase::MICROCONTROLLER_CLOCK, 105_840, 4_000_000),
            (CdiTimebase::HOST_SAMPLE, 8_820_000, 48_000),
        ] {
            assert_eq!(period, ticks);
            assert_eq!(period * hz, CdiTimebase::TICKS_PER_SECOND);
        }
        let days = CdiTimebase::HORIZON / CdiTimebase::TICKS_PER_SECOND / 86_400;
        assert_eq!(days, 504);
    }

    #[test]
    fn bounds_bind_the_standard_and_the_domain() {
        let at = Time::cdi(4);
        let bounds = |grid: CdiTimebase, from, to| grid.reference_bounds(HZ50.standard(), from, to);
        assert_eq!(bounds(HZ50, at, at), Some((4, 4)));
        assert_eq!(bounds(HZ60, at, at), None);
        assert_eq!(bounds(HZ50, at, Time::cdi(3)), None);
        assert_eq!(bounds(HZ50, Time::md(4), at), None);
        assert_eq!(bounds(HZ50, at, Time::cdi(CdiTimebase::HORIZON)), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        for grid in [HZ50, HZ60] {
            let last = Time::cdi(CdiTimebase::HORIZON - 1);
            assert!(grid.is_live(last));
            assert_eq!(grid.checked_deadline(last, 0), Some(last));
            assert_eq!(grid.checked_deadline(last, 1), None);
            assert_eq!(grid.checked_deadline(last, u64::MAX), None);
            assert_eq!(
                grid.checked_deadline(Time::cdi(CdiTimebase::HORIZON), 0),
                None
            );
            assert_eq!(grid.checked_deadline(Time::md(4), 6), None);
            assert_eq!(grid.checked_deadline(Time::cdi(4), 6), Some(Time::cdi(10)));
        }
    }
}
