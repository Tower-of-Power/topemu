// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` board clock grid (ADR-0053).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The clock source of the picture, fixed for a powered board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PsxTimingProfile {
    /// Boards with the NTSC video crystal: 15625/9856 of the system clock.
    Ntsc,
    /// Boards with the PAL video crystal: 2804/1785 of the system clock.
    Pal,
    /// European `PSone`: 11/7 of the system clock.
    PsonePal,
}

/// One board timeline. External streams must bind its profile as well as the
/// domain tag carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxTimebase {
    profile: PsxTimingProfile,
}

impl PsxTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Psx;
    /// The system clock: 44,100 Hz times 768.
    pub const SYSTEM_CLOCK_HZ: u64 = 33_868_800;

    #[must_use]
    pub const fn new(profile: PsxTimingProfile) -> Self {
        Self { profile }
    }

    #[must_use]
    pub const fn profile(self) -> PsxTimingProfile {
        self.profile
    }

    const fn select(self, ntsc: u64, pal: u64, psone_pal: u64) -> u64 {
        match self.profile {
            PsxTimingProfile::Ntsc => ntsc,
            PsxTimingProfile::Pal => pal,
            PsxTimingProfile::PsonePal => psone_pal,
        }
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        Self::SYSTEM_CLOCK_HZ * self.system_clock()
    }

    /// Exclusive end of live time. The second between it and `u64::MAX`
    /// is room for the longest step, so an admitted step cannot cross.
    #[must_use]
    pub const fn horizon(self) -> u64 {
        u64::MAX - self.ticks_per_second()
    }

    /// Processor, DMA, timers, serial ports and motion decoder.
    #[must_use]
    pub const fn system_clock(self) -> u64 {
        self.select(15_625, 28_040, 110)
    }

    /// One sound sample, 44,100 a second.
    #[must_use]
    pub const fn sound_sample(self) -> u64 {
        768 * self.system_clock()
    }

    /// One disc sector at single speed, 75 a second.
    #[must_use]
    pub const fn disc_sector(self) -> u64 {
        self.ticks_per_second() / 75
    }

    /// A dot lasts 10, 8, 7, 5 or 4 of these.
    #[must_use]
    pub const fn video_clock(self) -> u64 {
        self.select(9_856, 17_850, 70)
    }

    /// 3412.5 video clocks on NTSC and 3405 on PAL.
    #[must_use]
    pub const fn line(self) -> u64 {
        self.select(6_825, 6_810, 6_810) * (self.video_clock() / 2)
    }

    /// One sample of the 48 kHz host output.
    #[must_use]
    pub const fn host_sample(self) -> u64 {
        self.ticks_per_second() / 48_000
    }

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < self.horizon()
    }

    /// Check the profile and both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(
        self,
        profile: PsxTimingProfile,
        from: Time,
        target: Time,
    ) -> Option<(u64, u64)> {
        (self.profile == profile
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
            Some(edge) if edge < self.horizon() => Some(Time::psx(edge)),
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

impl Timebase for PsxTimebase {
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

    const NTSC: PsxTimebase = PsxTimebase::new(PsxTimingProfile::Ntsc);
    const PAL: PsxTimebase = PsxTimebase::new(PsxTimingProfile::Pal);
    const PSONE: PsxTimebase = PsxTimebase::new(PsxTimingProfile::PsonePal);

    #[test]
    fn grid_matches_the_decision_table() {
        for (grid, table, days) in [
            (
                NTSC,
                [
                    529_200_000_000,
                    15_625,
                    12_000_000,
                    7_056_000_000,
                    9_856,
                    33_633_600,
                    11_025_000,
                ],
                403,
            ),
            (
                PAL,
                [
                    949_681_152_000,
                    28_040,
                    21_534_720,
                    12_662_415_360,
                    17_850,
                    60_779_250,
                    19_785_024,
                ],
                224,
            ),
            (
                PSONE,
                [3_725_568_000, 110, 84_480, 49_674_240, 70, 238_350, 77_616],
                57_307,
            ),
        ] {
            let ours = [
                grid.ticks_per_second(),
                grid.system_clock(),
                grid.sound_sample(),
                grid.disc_sector(),
                grid.video_clock(),
                grid.line(),
                grid.host_sample(),
            ];
            assert_eq!(ours, table);
            // The divisions above and half a video clock leave no remainder.
            assert_eq!(grid.disc_sector() * 75, grid.ticks_per_second());
            assert_eq!(grid.host_sample() * 48_000, grid.ticks_per_second());
            assert_eq!(grid.sound_sample() * 44_100, grid.ticks_per_second());
            assert_eq!(grid.video_clock() % 2, 0);
            assert_eq!(grid.horizon() / grid.ticks_per_second() / 86_400, days);
        }
        // Video clock over system clock, as the decision gives it.
        for (grid, num, den) in [(NTSC, 15_625, 9_856), (PAL, 2_804, 1_785), (PSONE, 11, 7)] {
            assert_eq!(grid.system_clock() * den, grid.video_clock() * num);
        }
    }

    #[test]
    fn bounds_bind_the_profile_and_the_domain() {
        let at = Time::psx(4);
        assert_eq!(NTSC.reference_bounds(NTSC.profile(), at, at), Some((4, 4)));
        assert_eq!(PAL.reference_bounds(PSONE.profile(), at, at), None);
        assert_eq!(
            NTSC.reference_bounds(NTSC.profile(), at, Time::psx(3)),
            None
        );
        assert_eq!(NTSC.reference_bounds(NTSC.profile(), Time::md(4), at), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        for grid in [NTSC, PAL, PSONE] {
            let last = Time::psx(grid.horizon() - 1);
            assert!(grid.is_live(last));
            assert_eq!(grid.checked_deadline(last, 0), Some(last));
            assert_eq!(grid.checked_deadline(last, 1), None);
            assert_eq!(grid.checked_deadline(last, u64::MAX), None);
            assert_eq!(grid.checked_deadline(Time::psx(grid.horizon()), 0), None);
            assert_eq!(grid.checked_deadline(Time::md(4), 6), None);
            assert_eq!(grid.checked_deadline(Time::psx(4), 6), Some(Time::psx(10)));
        }
    }
}
