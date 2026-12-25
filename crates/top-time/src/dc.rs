// SPDX-License-Identifier: MPL-2.0
//! Sega Dreamcast board clock grid (ADR-0060 §2), timebase revision 1.
//!
//! One grid serves every video mode and region. The processor clock of
//! 199.5 MHz is inferred from measurements (U-5280); the pixel and audio
//! clocks are stated by the service manual.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The single board timeline. Every constant is a number of ticks, unless its
/// name says otherwise.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DcTimebase;

impl DcTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Dc;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;
    pub const TICKS_PER_SECOND: u64 = 402_192_000_000;
    /// One core clock of the SH-4, 199.5 MHz. A cut is a multiple of it.
    pub const CORE_CLOCK: u64 = 2_016;
    /// One clock of the external bus, 99.75 MHz.
    pub const BUS_CLOCK: u64 = 2 * Self::CORE_CLOCK;
    /// One clock of the on-chip modules, 49.875 MHz.
    pub const MODULE_CLOCK: u64 = 4 * Self::CORE_CLOCK;
    /// One video clock, 27 MHz. The 15 kHz modes use two for a pixel.
    pub const VIDEO_CLOCK: u64 = 14_896;
    /// One audio master clock, 33.8688 MHz.
    pub const AUDIO_CLOCK: u64 = 11_875;
    /// One sound sample, 44,100 a second.
    pub const SOUND_SAMPLE: u64 = 768 * Self::AUDIO_CLOCK;
    /// One bit on the Maple bus, 2 MHz.
    pub const MAPLE_BIT: u64 = 201_096;
    /// One disc sector at twelve times speed, 900 a second.
    pub const DISC_SECTOR_12X: u64 = 446_880_000;
    /// One sample of the 48 kHz host output.
    pub const HOST_SAMPLE: u64 = 8_379_000;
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
            Some(edge) if edge < Self::HORIZON => Some(Time::dc(edge)),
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

impl Timebase for DcTimebase {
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

    const GRID: DcTimebase = DcTimebase;

    #[test]
    fn grid_matches_the_decision_table() {
        for (ticks, hertz) in [
            (DcTimebase::CORE_CLOCK, 199_500_000),
            (DcTimebase::BUS_CLOCK, 99_750_000),
            (DcTimebase::MODULE_CLOCK, 49_875_000),
            (DcTimebase::VIDEO_CLOCK, 27_000_000),
            (DcTimebase::AUDIO_CLOCK, 33_868_800),
            (DcTimebase::SOUND_SAMPLE, 44_100),
            (DcTimebase::MAPLE_BIT, 2_000_000),
            (DcTimebase::DISC_SECTOR_12X, 900),
            (DcTimebase::HOST_SAMPLE, 48_000),
        ] {
            assert_eq!(ticks * hertz, DcTimebase::TICKS_PER_SECOND, "{hertz} Hz");
        }
        let days = DcTimebase::HORIZON / DcTimebase::TICKS_PER_SECOND / 86_400;
        assert_eq!(days, 530);
        assert_eq!(DomainId::Dc as u8, 23);
    }

    #[test]
    fn bounds_bind_the_domain_and_the_order() {
        let at = Time::dc(4);
        assert_eq!(GRID.reference_bounds(at, at), Some((4, 4)));
        assert_eq!(GRID.reference_bounds(at, Time::dc(3)), None);
        assert_eq!(GRID.reference_bounds(Time::md(4), at), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        let last = Time::dc(DcTimebase::HORIZON - 1);
        assert!(GRID.is_live(last));
        assert_eq!(GRID.checked_deadline(last, 0), Some(last));
        assert_eq!(GRID.checked_deadline(last, 1), None);
        assert_eq!(GRID.checked_deadline(last, u64::MAX), None);
        assert_eq!(
            GRID.checked_deadline(Time::dc(DcTimebase::HORIZON), 0),
            None
        );
        assert_eq!(GRID.checked_deadline(Time::md(4), 6), None);
        assert_eq!(GRID.checked_deadline(Time::dc(4), 6), Some(Time::dc(10)));
    }
}
