// SPDX-License-Identifier: MPL-2.0
//! Amiga CD32 board clock grid (ADR-0057 §2), timebase revision 1.
//!
//! One rate serves both video standards. Only the PAL crystal is moved to fit,
//! by less than 0.3 parts per million.

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// The video standard of the console, fixed for a powered board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cd32Standard {
    Pal,
    Ntsc,
}

/// One board timeline. The standard changes the length of a crystal period and
/// not the tick. External streams must bind the standard as well as the domain
/// tag carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cd32Timebase {
    standard: Cd32Standard,
}

impl Cd32Timebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Cd32;
    /// A changed ratio is a new revision and a new behaviour epoch.
    pub const REVISION: u16 = 1;
    pub const TICKS_PER_SECOND: u64 = 401_310_000_000;
    /// Exclusive end of live time. The second between it and `u64::MAX`
    /// is room for the longest step, so an admitted step cannot cross.
    pub const HORIZON: u64 = u64::MAX - Self::TICKS_PER_SECOND;
    /// One CD audio sample, 44,100 a second.
    pub const CD_SAMPLE: u64 = Self::TICKS_PER_SECOND / 44_100;
    /// One disc sector at single speed, 75 a second.
    pub const DISC_SECTOR: u64 = Self::TICKS_PER_SECOND / 75;
    /// One sample of the 48 kHz host output.
    pub const HOST_SAMPLE: u64 = Self::TICKS_PER_SECOND / 48_000;

    #[must_use]
    pub const fn new(standard: Cd32Standard) -> Self {
        Self { standard }
    }

    #[must_use]
    pub const fn standard(self) -> Cd32Standard {
        self.standard
    }

    /// One period of the master crystal, also one super-high-resolution pixel.
    #[must_use]
    pub const fn crystal(self) -> u64 {
        match self.standard {
            Cd32Standard::Pal => 14_143,
            Cd32Standard::Ntsc => 14_014,
        }
    }

    /// One clock of the 68EC020.
    #[must_use]
    pub const fn cpu_clock(self) -> u64 {
        2 * self.crystal()
    }

    /// One colour clock: a DMA slot, and the unit of a Paula period.
    #[must_use]
    pub const fn colour_clock(self) -> u64 {
        8 * self.crystal()
    }

    /// One E clock of the interface adapters.
    #[must_use]
    pub const fn e_clock(self) -> u64 {
        40 * self.crystal()
    }

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Check the standard and both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(
        self,
        standard: Cd32Standard,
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
            Some(edge) if edge < Self::HORIZON => Some(Time::cd32(edge)),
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

impl Timebase for Cd32Timebase {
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

    const PAL: Cd32Timebase = Cd32Timebase::new(Cd32Standard::Pal);
    const NTSC: Cd32Timebase = Cd32Timebase::new(Cd32Standard::Ntsc);

    #[test]
    fn grid_matches_the_decision_table() {
        for (grid, table) in [
            (PAL, [14_143, 28_286, 113_144, 565_720]),
            (NTSC, [14_014, 28_028, 112_112, 560_560]),
        ] {
            let ours = [
                grid.crystal(),
                grid.cpu_clock(),
                grid.colour_clock(),
                grid.e_clock(),
            ];
            assert_eq!(ours, table);
        }
        assert_eq!(Cd32Timebase::CD_SAMPLE, 9_100_000);
        assert_eq!(Cd32Timebase::DISC_SECTOR, 5_350_800_000);
        assert_eq!(Cd32Timebase::HOST_SAMPLE, 8_360_625);
        // The divisions leave no remainder, at double disc speed too.
        let second = Cd32Timebase::TICKS_PER_SECOND;
        for hertz in [44_100, 75, 150, 48_000] {
            assert_eq!(second % hertz, 0);
        }
        assert_eq!(Cd32Timebase::HORIZON / second / 86_400, 532);
    }

    #[test]
    fn crystals_are_exact_or_within_two_parts_per_million() {
        let second = u128::from(Cd32Timebase::TICKS_PER_SECOND);
        assert_eq!(u128::from(NTSC.crystal()) * 315_000_000, second * 11);
        let pal = u128::from(PAL.crystal()) * 28_375_160;
        assert!(pal.abs_diff(second) * 1_000_000 <= 2 * second);
    }

    #[test]
    fn bounds_bind_the_standard_and_the_domain() {
        let at = Time::cd32(4);
        assert_eq!(DomainId::Cd32 as u8, 24);
        assert_eq!(PAL.reference_bounds(PAL.standard(), at, at), Some((4, 4)));
        assert_eq!(NTSC.reference_bounds(PAL.standard(), at, at), None);
        assert_eq!(
            PAL.reference_bounds(PAL.standard(), at, Time::cd32(3)),
            None
        );
        assert_eq!(PAL.reference_bounds(PAL.standard(), Time::md(4), at), None);
    }

    #[test]
    fn deadlines_stop_at_the_horizon() {
        let last = Time::cd32(Cd32Timebase::HORIZON - 1);
        assert!(PAL.is_live(last));
        assert_eq!(PAL.checked_deadline(last, 0), Some(last));
        assert_eq!(PAL.checked_deadline(last, 1), None);
        assert_eq!(PAL.checked_deadline(last, u64::MAX), None);
        let end = Time::cd32(Cd32Timebase::HORIZON);
        assert_eq!(PAL.checked_deadline(end, 0), None);
        assert_eq!(PAL.checked_deadline(Time::md(4), 6), None);
        assert_eq!(PAL.checked_deadline(Time::cd32(4), 6), Some(Time::cd32(10)));
    }
}
