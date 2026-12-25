// SPDX-License-Identifier: MPL-2.0
//! Sega Saturn board clock grid (ADR-0056 §2), timebase revision 1.
//!
//! The ratios between the oscillators are a choice of that decision, which
//! lists each adjusted rate beside its nominal one.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The video standard of the console, fixed for a powered board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaturnStandard {
    Ntsc,
    Pal,
}

/// The two settings of the system clock. Software switches between them while
/// the machine runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaturnClock {
    /// The slower clock, for lines of 320 or 640 dots.
    Dots320,
    /// The faster clock, for lines of 352 or 704 dots.
    Dots352,
}

/// One board timeline. A clock change alters [`Self::system_clock`] and not
/// the tick. External streams must bind the standard as well as the domain tag
/// carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaturnTimebase {
    standard: SaturnStandard,
}

impl SaturnTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Saturn;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;
    /// The clock of the sound processor, exact in this grid.
    pub const SOUND_CPU_HZ: u64 = 11_289_600;

    #[must_use]
    pub const fn new(standard: SaturnStandard) -> Self {
        Self { standard }
    }

    #[must_use]
    pub const fn standard(self) -> SaturnStandard {
        self.standard
    }

    const fn select(self, ntsc: u64, pal: u64) -> u64 {
        match self.standard {
            SaturnStandard::Ntsc => ntsc,
            SaturnStandard::Pal => pal,
        }
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        Self::SOUND_CPU_HZ * self.sound_cpu_clock()
    }

    /// Exclusive end of live time. The second between it and `u64::MAX`
    /// is room for the longest step, so an admitted step cannot cross.
    #[must_use]
    pub const fn horizon(self) -> u64 {
        u64::MAX - self.ticks_per_second()
    }

    /// One clock of both main processors, the SCU and both video chips.
    #[must_use]
    pub const fn system_clock(self, clock: SaturnClock) -> u64 {
        self.select(331, 739)
            * match clock {
                SaturnClock::Dots320 => 65,
                SaturnClock::Dots352 => 61,
            }
    }

    /// One line, the same length with either clock.
    #[must_use]
    pub const fn line(self) -> u64 {
        1_820 * self.system_clock(SaturnClock::Dots352)
    }

    /// One clock of the 68EC000.
    #[must_use]
    pub const fn sound_cpu_clock(self) -> u64 {
        self.select(51_215, 113_550)
    }

    /// One sound sample, 44,100 a second.
    #[must_use]
    pub const fn sound_sample(self) -> u64 {
        256 * self.sound_cpu_clock()
    }

    /// One disc sector at double speed, 150 a second.
    #[must_use]
    pub const fn disc_sector(self) -> u64 {
        self.ticks_per_second() / 150
    }

    /// One clock of the SMPC, 4 MHz.
    #[must_use]
    pub const fn smpc_clock(self) -> u64 {
        self.select(144_549, 320_484)
    }

    /// One period of the SMPC's 32,768 Hz crystal.
    #[must_use]
    pub const fn smpc_rtc_clock(self) -> u64 {
        self.select(17_645_168, 39_121_523)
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

    /// Check the standard and both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(
        self,
        standard: SaturnStandard,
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
            Some(edge) if edge < self.horizon() => Some(Time::saturn(edge)),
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

impl Timebase for SaturnTimebase {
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

    const NTSC: SaturnTimebase = SaturnTimebase::new(SaturnStandard::Ntsc);
    const PAL: SaturnTimebase = SaturnTimebase::new(SaturnStandard::Pal);

    #[test]
    fn grid_matches_the_decision_table() {
        for (grid, table, days) in [
            (
                NTSC,
                [
                    578_196_864_000,
                    20_191,
                    21_515,
                    36_747_620,
                    51_215,
                    13_111_040,
                    3_854_645_760,
                    144_549,
                    17_645_168,
                    12_045_768,
                ],
                369,
            ),
            (
                PAL,
                [
                    1_281_934_080_000,
                    45_079,
                    48_035,
                    82_043_780,
                    113_550,
                    29_068_800,
                    8_546_227_200,
                    320_484,
                    39_121_523,
                    26_706_960,
                ],
                166,
            ),
        ] {
            let ours = [
                grid.ticks_per_second(),
                grid.system_clock(SaturnClock::Dots352),
                grid.system_clock(SaturnClock::Dots320),
                grid.line(),
                grid.sound_cpu_clock(),
                grid.sound_sample(),
                grid.disc_sector(),
                grid.smpc_clock(),
                grid.smpc_rtc_clock(),
                grid.host_sample(),
            ];
            assert_eq!(ours, table);
            // A line has the same length in both settings.
            assert_eq!(grid.line(), 1_708 * grid.system_clock(SaturnClock::Dots320));
            // The divisions above leave no remainder.
            assert_eq!(grid.sound_sample() * 44_100, grid.ticks_per_second());
            assert_eq!(grid.disc_sector() * 150, grid.ticks_per_second());
            assert_eq!(grid.host_sample() * 48_000, grid.ticks_per_second());
            assert_eq!(grid.horizon() / grid.ticks_per_second() / 86_400, days);
        }
    }

    #[test]
    fn adjusted_rates_stay_within_two_parts_per_million() {
        // Nominal rates as fractions: 8 x 315/88 MHz on NTSC, and 1,820 clocks
        // in each of the 15,625 lines of a second on PAL.
        for (grid, period, hertz, over) in [
            (
                NTSC,
                NTSC.system_clock(SaturnClock::Dots352),
                315_000_000,
                11,
            ),
            (PAL, PAL.system_clock(SaturnClock::Dots352), 28_437_500, 1),
            (NTSC, NTSC.smpc_clock(), 4_000_000, 1),
            (PAL, PAL.smpc_clock(), 4_000_000, 1),
            (NTSC, NTSC.smpc_rtc_clock(), 32_768, 1),
            (PAL, PAL.smpc_rtc_clock(), 32_768, 1),
        ] {
            let nominal = u128::from(grid.ticks_per_second()) * over;
            let ours = u128::from(period) * hertz;
            assert!(ours.abs_diff(nominal) * 1_000_000 <= 2 * nominal);
        }
    }

    #[test]
    fn bounds_bind_the_standard_and_the_domain() {
        let at = Time::saturn(4);
        assert_eq!(DomainId::Saturn as u8, 22);
        assert_eq!(NTSC.reference_bounds(NTSC.standard(), at, at), Some((4, 4)));
        assert_eq!(PAL.reference_bounds(NTSC.standard(), at, at), None);
        assert_eq!(
            NTSC.reference_bounds(NTSC.standard(), at, Time::saturn(3)),
            None
        );
        assert_eq!(
            NTSC.reference_bounds(NTSC.standard(), Time::md(4), at),
            None
        );
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        for grid in [NTSC, PAL] {
            let last = Time::saturn(grid.horizon() - 1);
            assert!(grid.is_live(last));
            assert_eq!(grid.checked_deadline(last, 0), Some(last));
            assert_eq!(grid.checked_deadline(last, 1), None);
            assert_eq!(grid.checked_deadline(last, u64::MAX), None);
            assert_eq!(grid.checked_deadline(Time::saturn(grid.horizon()), 0), None);
            assert_eq!(grid.checked_deadline(Time::md(4), 6), None);
            assert_eq!(
                grid.checked_deadline(Time::saturn(4), 6),
                Some(Time::saturn(10))
            );
        }
    }
}
