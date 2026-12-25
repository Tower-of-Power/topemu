// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty board clock grid (ADR-0055 §2), timebase revision 1.
//!
//! One grid serves every console model and display mode. Its rate is the least
//! common multiple of the clocks below. The confidence of each clock is in the
//! ADR. Clocks that are not on the grid, such as the 44,100 Hz disc audio and
//! three of the dot clocks, keep a saved remainder in the board.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The single board timeline. Every constant is a number of ticks, unless its
/// name says otherwise.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartyTimebase;

impl MartyTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Marty;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;
    pub const TICKS_PER_SECOND: u64 = 34_560_000_000;
    /// One processor clock, 16 MHz.
    pub const CPU_CLOCK: u64 = 2_160;
    /// One clock of the television field generator, 270/11 MHz.
    pub const VIDEO_CLOCK: u64 = 1_408;
    /// One television line, 1,560 video clocks.
    pub const LINE: u64 = 1_560 * Self::VIDEO_CLOCK;
    /// One television field, 262.5 lines.
    pub const FIELD: u64 = 525 * Self::LINE / 2;
    /// One clock of the FM and PCM chips, 8 MHz.
    pub const SOUND_CLOCK: u64 = 4_320;
    /// One FM sample.
    pub const FM_SAMPLE: u64 = 144 * Self::SOUND_CLOCK;
    /// One PCM sample.
    pub const PCM_SAMPLE: u64 = 384 * Self::SOUND_CLOCK;
    /// One clock of timer channels 0, 1 and 2, 307.2 kHz.
    pub const TIMER_CLOCK: u64 = 112_500;
    /// One clock of timer channel 4, 1.2288 MHz.
    pub const SERIAL_TIMER_CLOCK: u64 = 28_125;
    /// One step of the free-running counter and the second interval timer. The
    /// floppy controller clock is this or half of it.
    pub const MICROSECOND: u64 = 34_560;
    /// One disc sector at normal speed, 75 a second.
    pub const DISC_SECTOR: u64 = 460_800_000;
    /// One sample of the 48 kHz host output.
    pub const HOST_SAMPLE: u64 = 720_000;
    /// Exclusive end of live time. No step carries a tick beyond its target
    /// (ADR-0055 §5), so none crosses it.
    pub const HORIZON: u64 = u64::MAX - Self::TICKS_PER_SECOND;

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Check both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        (self.is_live(from) && self.is_live(target) && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    /// Compute a live deadline. The caller maps horizon exhaustion to its stop type.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time::marty(edge)),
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

impl Timebase for MartyTimebase {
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

    const GRID: MartyTimebase = MartyTimebase;

    #[test]
    fn grid_matches_the_decision_table() {
        for (ticks, hertz) in [
            (MartyTimebase::CPU_CLOCK, 16_000_000),
            (MartyTimebase::SOUND_CLOCK, 8_000_000),
            (MartyTimebase::TIMER_CLOCK, 307_200),
            (MartyTimebase::SERIAL_TIMER_CLOCK, 1_228_800),
            (MartyTimebase::MICROSECOND, 1_000_000),
            (MartyTimebase::MICROSECOND / 2, 2_000_000),
            (MartyTimebase::DISC_SECTOR, 75),
            (MartyTimebase::HOST_SAMPLE, 48_000),
        ] {
            assert_eq!(ticks * hertz, MartyTimebase::TICKS_PER_SECOND, "{hertz} Hz");
        }
        // 270/11 MHz, and 62,500/3 PCM samples a second.
        assert_eq!(
            MartyTimebase::VIDEO_CLOCK * 270_000_000,
            MartyTimebase::TICKS_PER_SECOND * 11
        );
        assert_eq!(
            MartyTimebase::PCM_SAMPLE * 62_500,
            MartyTimebase::TICKS_PER_SECOND * 3
        );
        assert_eq!(MartyTimebase::FM_SAMPLE, 622_080);
        assert_eq!(MartyTimebase::LINE, 2_196_480);
        assert_eq!(MartyTimebase::FIELD, 576_576_000);
        assert_eq!(
            3 * MartyTimebase::FIELD,
            50_050 * MartyTimebase::MICROSECOND
        );
        let days = MartyTimebase::HORIZON / MartyTimebase::TICKS_PER_SECOND / 86_400;
        assert_eq!(days, 6_177);
        assert_eq!(DomainId::Marty as u8, 27);
    }

    #[test]
    fn bounds_bind_the_domain_and_the_order() {
        let at = Time::marty(4);
        assert_eq!(GRID.reference_bounds(at, at), Some((4, 4)));
        assert_eq!(GRID.reference_bounds(at, Time::marty(3)), None);
        assert_eq!(GRID.reference_bounds(Time::md(4), at), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        let last = Time::marty(MartyTimebase::HORIZON - 1);
        assert!(GRID.is_live(last));
        assert_eq!(GRID.checked_deadline(last, 0), Some(last));
        assert_eq!(GRID.checked_deadline(last, 1), None);
        assert_eq!(GRID.checked_deadline(last, u64::MAX), None);
        assert_eq!(
            GRID.checked_deadline(Time::marty(MartyTimebase::HORIZON), 0),
            None
        );
        assert_eq!(GRID.checked_deadline(Time::md(4), 6), None);
        assert_eq!(
            GRID.checked_deadline(Time::marty(4), 6),
            Some(Time::marty(10))
        );
    }
}
