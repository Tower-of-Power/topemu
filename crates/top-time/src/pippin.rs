// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin board clock grid (ADR-0058 §2), timebase revision 1.
//!
//! One grid serves every model and video output. No clock of the board has a
//! document behind it (U-5020); the rates are those of the emulators read for
//! the decision. The pixel clock is programmed by software, so its unit keeps
//! it as an exact ratio with a saved remainder.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The single board timeline. Every constant is a number of ticks, unless its
/// name says otherwise.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PippinTimebase;

impl PippinTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Pippin;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;
    pub const TICKS_PER_SECOND: u64 = 9_702_000_000;
    /// One core clock of the 603, 66 MHz. A cut is a multiple of it.
    pub const CORE_CLOCK: u64 = 147;
    /// One bus clock, equal to the core clock.
    pub const BUS_CLOCK: u64 = Self::CORE_CLOCK;
    /// One step of the time base and the decrementer, four bus clocks.
    pub const TIME_BASE_STEP: u64 = 4 * Self::BUS_CLOCK;
    /// One sound sample, 44,100 a second.
    pub const SOUND_SAMPLE: u64 = 220_000;
    /// One disc sector at single speed, 75 a second.
    pub const DISC_SECTOR_1X: u64 = 129_360_000;
    /// One disc sector at four times speed.
    pub const DISC_SECTOR_4X: u64 = Self::DISC_SECTOR_1X / 4;
    /// One sample of the 48 kHz host output.
    pub const HOST_SAMPLE: u64 = 202_125;
    /// Ticks in one step of the VIA timers, 783,360 Hz, as numerator and
    /// denominator. It is not on the grid; its unit keeps the remainder.
    pub const VIA_CLOCK: (u64, u64) = (1_684_375, 136);
    /// Ticks in one clock of the SCSI controllers, 50 MHz, as numerator and
    /// denominator.
    pub const SCSI_CLOCK: (u64, u64) = (4_851, 25);
    /// Exclusive end of live time. The second between it and `u64::MAX`
    /// is room for the longest step, so an admitted step cannot cross.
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
            Some(edge) if edge < Self::HORIZON => Some(Time::pippin(edge)),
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

impl Timebase for PippinTimebase {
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

    const GRID: PippinTimebase = PippinTimebase;

    #[test]
    fn grid_matches_the_decision_table() {
        for (ticks, hertz) in [
            (PippinTimebase::CORE_CLOCK, 66_000_000),
            (PippinTimebase::BUS_CLOCK, 66_000_000),
            (PippinTimebase::TIME_BASE_STEP, 16_500_000),
            (PippinTimebase::SOUND_SAMPLE, 44_100),
            (PippinTimebase::DISC_SECTOR_1X, 75),
            (PippinTimebase::DISC_SECTOR_4X, 300),
            (PippinTimebase::HOST_SAMPLE, 48_000),
        ] {
            assert_eq!(
                ticks * hertz,
                PippinTimebase::TICKS_PER_SECOND,
                "{hertz} Hz"
            );
        }
        for ((ticks, parts), hertz) in [
            (PippinTimebase::VIA_CLOCK, 783_360),
            (PippinTimebase::SCSI_CLOCK, 50_000_000),
        ] {
            assert_eq!(
                ticks * hertz,
                PippinTimebase::TICKS_PER_SECOND * parts,
                "{hertz} Hz"
            );
            assert_eq!(crate::gcd(ticks, parts), 1);
        }
        assert_eq!(DomainId::Pippin as u8, 26);
    }

    #[test]
    fn every_sample_rate_of_the_codec_is_on_the_grid() {
        const CODEC_HZ: u64 = 22_579_200;
        for divider in [512, 768, 1_024, 1_280, 1_536, 2_048, 2_560, 3_072] {
            assert_eq!(PippinTimebase::TICKS_PER_SECOND * divider % CODEC_HZ, 0);
        }
    }

    #[test]
    fn the_horizon_is_sixty_years_away() {
        let days = PippinTimebase::HORIZON / PippinTimebase::TICKS_PER_SECOND / 86_400;
        assert_eq!(days / 365, 60);
    }

    #[test]
    fn bounds_bind_the_domain_and_the_order() {
        let at = Time::pippin(4);
        assert_eq!(GRID.reference_bounds(at, at), Some((4, 4)));
        assert_eq!(GRID.reference_bounds(at, Time::pippin(3)), None);
        assert_eq!(GRID.reference_bounds(Time::md(4), at), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        let last = Time::pippin(PippinTimebase::HORIZON - 1);
        assert!(GRID.is_live(last));
        assert_eq!(GRID.checked_deadline(last, 0), Some(last));
        assert_eq!(GRID.checked_deadline(last, 1), None);
        assert_eq!(GRID.checked_deadline(last, u64::MAX), None);
        assert_eq!(
            GRID.checked_deadline(Time::pippin(PippinTimebase::HORIZON), 0),
            None
        );
        assert_eq!(GRID.checked_deadline(Time::md(4), 6), None);
        assert_eq!(
            GRID.checked_deadline(Time::pippin(4), 6),
            Some(Time::pippin(10))
        );
    }
}
