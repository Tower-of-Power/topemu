// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 board clock grid (ADR-0059 §2), timebase revision 1.
//!
//! The board has two oscillators without a ratio between them. The decision
//! keeps the processor side exact and fits the video clock; it lists each
//! fitted rate beside its nominal one.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The video standard of the console, fixed for a powered board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum N64Standard {
    Ntsc,
    Pal,
    /// PAL colour on NTSC timing, as in Brazil.
    Mpal,
}

/// One board timeline. External streams must bind the standard as well as the
/// domain tag carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct N64Timebase {
    standard: N64Standard,
}

impl N64Timebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::N64;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;

    /// Processor clocks and Reality Co-Processor clocks per second.
    const CPU_HZ: u64 = 93_750_000;
    const RCP_HZ: u64 = 62_500_000;

    #[must_use]
    pub const fn new(standard: N64Standard) -> Self {
        Self { standard }
    }

    #[must_use]
    pub const fn standard(self) -> N64Standard {
        self.standard
    }

    const fn select(self, ntsc: u64, pal: u64, mpal: u64) -> u64 {
        match self.standard {
            N64Standard::Ntsc => ntsc,
            N64Standard::Pal => pal,
            N64Standard::Mpal => mpal,
        }
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        Self::CPU_HZ * self.cpu_clock()
    }

    /// Exclusive end of live time. The second between it and `u64::MAX`
    /// is room for the longest step, so an admitted step cannot cross.
    #[must_use]
    pub const fn horizon(self) -> u64 {
        u64::MAX - self.ticks_per_second()
    }

    /// One pipeline clock of the processor, 93.75 MHz.
    #[must_use]
    pub const fn cpu_clock(self) -> u64 {
        self.select(2_856, 3_624, 9_000)
    }

    /// One step of the processor's `Count` register.
    #[must_use]
    pub const fn count_step(self) -> u64 {
        2 * self.cpu_clock()
    }

    /// One clock of the Reality Co-Processor, 62.5 MHz.
    #[must_use]
    pub const fn rcp_clock(self) -> u64 {
        self.ticks_per_second() / Self::RCP_HZ
    }

    /// One video clock, which also times audio samples.
    #[must_use]
    pub const fn video_clock(self) -> u64 {
        self.select(5_500, 6_842, 17_351)
    }

    /// One bit on the Joybus, 4 microseconds.
    #[must_use]
    pub const fn joybus_bit(self) -> u64 {
        self.ticks_per_second() / 250_000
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
        standard: N64Standard,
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
            Some(edge) if edge < self.horizon() => Some(Time::n64(edge)),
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

impl Timebase for N64Timebase {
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

    const NTSC: N64Timebase = N64Timebase::new(N64Standard::Ntsc);
    const PAL: N64Timebase = N64Timebase::new(N64Standard::Pal);
    const MPAL: N64Timebase = N64Timebase::new(N64Standard::Mpal);

    #[test]
    fn grid_matches_the_decision_table() {
        // Rate, processor clock, `Count` step, RCP clock, video clock, Joybus
        // bit, host sample, days.
        for (grid, table) in [
            (
                NTSC,
                [
                    267_750_000_000,
                    2_856,
                    5_712,
                    4_284,
                    5_500,
                    1_071_000,
                    5_578_125,
                    797,
                ],
            ),
            (
                PAL,
                [
                    339_750_000_000,
                    3_624,
                    7_248,
                    5_436,
                    6_842,
                    1_359_000,
                    7_078_125,
                    628,
                ],
            ),
            (
                MPAL,
                [
                    843_750_000_000,
                    9_000,
                    18_000,
                    13_500,
                    17_351,
                    3_375_000,
                    17_578_125,
                    253,
                ],
            ),
        ] {
            let ours = [
                grid.ticks_per_second(),
                grid.cpu_clock(),
                grid.count_step(),
                grid.rcp_clock(),
                grid.video_clock(),
                grid.joybus_bit(),
                grid.host_sample(),
                grid.horizon() / grid.ticks_per_second() / 86_400,
            ];
            assert_eq!(ours, table);
            // The divisions leave no remainder.
            assert_eq!(2 * grid.rcp_clock(), 3 * grid.cpu_clock());
            assert_eq!(grid.joybus_bit() * 250_000, grid.ticks_per_second());
            assert_eq!(grid.host_sample() * 48_000, grid.ticks_per_second());
        }
        assert_eq!(DomainId::N64 as u8, 25);
    }

    #[test]
    fn fitted_video_clocks_stay_close_to_the_oscillators() {
        // Nominal rates as fractions: 13.6 times the NTSC subcarrier, 11.2
        // times the PAL one and 13.6 times the PAL-M one.
        for (grid, hertz, over, parts_per_billion) in [
            (NTSC, 535_500_000, 11, 0),
            (PAL, 49_656_530, 1, 65),
            (MPAL, 6_953_850_000, 143, 12),
        ] {
            let nominal = u128::from(grid.ticks_per_second()) * over;
            let ours = u128::from(grid.video_clock()) * hertz;
            assert!(ours.abs_diff(nominal) * 1_000_000_000 <= parts_per_billion * nominal);
        }
    }

    #[test]
    fn bounds_bind_the_standard_and_the_domain() {
        let at = Time::n64(4);
        assert_eq!(NTSC.reference_bounds(NTSC.standard(), at, at), Some((4, 4)));
        assert_eq!(PAL.reference_bounds(NTSC.standard(), at, at), None);
        assert_eq!(MPAL.reference_bounds(NTSC.standard(), at, at), None);
        assert_eq!(
            NTSC.reference_bounds(NTSC.standard(), at, Time::n64(3)),
            None
        );
        assert_eq!(
            NTSC.reference_bounds(NTSC.standard(), Time::md(4), at),
            None
        );
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        for grid in [NTSC, PAL, MPAL] {
            let last = Time::n64(grid.horizon() - 1);
            assert!(grid.is_live(last));
            assert_eq!(grid.checked_deadline(last, 0), Some(last));
            assert_eq!(grid.checked_deadline(last, 1), None);
            assert_eq!(grid.checked_deadline(last, u64::MAX), None);
            assert_eq!(grid.checked_deadline(Time::n64(grid.horizon()), 0), None);
            assert_eq!(grid.checked_deadline(Time::md(4), 6), None);
            assert_eq!(grid.checked_deadline(Time::n64(4), 6), Some(Time::n64(10)));
        }
    }
}
