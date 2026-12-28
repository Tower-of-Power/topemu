// SPDX-License-Identifier: MPL-2.0
//! Fixed processor grids for Zeebo and N-Gage (ADR-0094). No registers.
//!
//! 1. Zeebo counts nominal instruction cost units. Both regions post on
//!    the same field grid. A file's sample rate never moves that grid.
//! 2. Both N-Gage models use the same nominal processor rate and timer.
//!    The PLL ratio is inferred (U-5302). Panel refresh remains U-5300.
//! 3. Reserve the last second for bounded work. A deadline must be live,
//!    and alignment past the last live edge returns the terminal sentinel.
//!
//! # References
//!
//! - `docs/adr/0062-zeebo-family.md:80-118` (cost model and rates).
//! - `docs/research/ngage/README.md:50-66` (CPU consensus, timer official).
//! - `docs/adr/0053-playstation-family.md:84-88` (horizon).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// One tick per ARM11 cost unit, for both Brazil and Mexico.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ZeeboTimebase;

impl ZeeboTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Zeebo;
    pub const TICKS_PER_SECOND: u64 = 528_000_000;
    pub const MILLISECOND: u64 = Self::TICKS_PER_SECOND / 1_000;
    pub const FIELD: u64 = Self::TICKS_PER_SECOND * 1_001 / 60_000;
    pub const HOST_SAMPLE: u64 = Self::TICKS_PER_SECOND / 48_000;
}

/// One tick per nominal ARM920T clock, for both N-Gage and N-Gage QD.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NgageTimebase;

impl NgageTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Ngage;
    pub const TICKS_PER_SECOND: u64 = 104_000_000;
    /// Processor clocks per 64 Hz system timer tick.
    pub const SYSTEM_TICK: u64 = Self::TICKS_PER_SECOND / 64;
}

// Keep the two domain types distinct while sharing the checked edge arithmetic.
macro_rules! fixed_grid {
    ($grid:ident) => {
        impl $grid {
            pub const REVISION: u16 = 1;
            pub const HORIZON: u64 = u64::MAX - Self::TICKS_PER_SECOND;

            #[must_use]
            pub const fn is_live(self, time: Time) -> bool {
                matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
            }

            #[must_use]
            pub fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
                (self.is_live(from) && self.is_live(target) && from.edge <= target.edge)
                    .then_some((from.edge, target.edge))
            }

            #[must_use]
            pub const fn checked_deadline(self, from: Time, ticks: u64) -> Option<Time> {
                if self.is_live(from) && ticks < Self::HORIZON - from.edge {
                    Some(Time {
                        domain: Self::REFERENCE_DOMAIN,
                        edge: from.edge + ticks,
                    })
                } else {
                    None
                }
            }

            fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
                assert!(clock.domain == Self::REFERENCE_DOMAIN && clock.phase < clock.period.get());
                let edge = align_local(clock, self.to_ref_floor(at), strict);
                if edge < Self::HORIZON { edge } else { u64::MAX }
            }
        }

        impl Timebase for $grid {
            fn cmp(&self, a: Time, b: Time) -> Ordering {
                self.to_ref_floor(a).cmp(&self.to_ref_floor(b))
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
    };
}

fixed_grid!(ZeeboTimebase);
fixed_grid!(NgageTimebase);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Ratio;
    use core::num::NonZeroU64;

    #[test]
    fn exact_periods_and_wire_tags() {
        assert_eq!(Time::zeebo(1).domain as u8, 30);
        assert_eq!(Time::ngage(1).domain as u8, 31);
        assert_eq!(ZeeboTimebase::MILLISECOND, 528_000);
        assert_eq!(ZeeboTimebase::FIELD, 8_808_800);
        assert_eq!(ZeeboTimebase::FIELD * 60_000, 528_000_000_u64 * 1_001);
        assert_eq!(ZeeboTimebase::HOST_SAMPLE * 48_000, 528_000_000);
        assert_eq!(NgageTimebase::SYSTEM_TICK, 1_625_000);
        assert_eq!(NgageTimebase::SYSTEM_TICK * 64, 104_000_000);
    }

    #[test]
    fn cuts_deadlines_and_alignment_stay_on_the_live_grid() {
        macro_rules! check {
            ($grid:ident, $time:ident, $foreign:ident) => {{
                let first = Time::$time(0);
                let other = Time::$foreign(0);
                let last = Time::$time($grid::HORIZON - 1);
                let end = Time::$time($grid::HORIZON);
                assert_eq!($grid.reference_bounds(first, first), Some((0, 0)));
                assert_eq!($grid.reference_bounds(last, first), None);
                assert_eq!($grid.reference_bounds(first, other), None);
                assert_eq!($grid.reference_bounds(other, first), None);
                assert_eq!($grid.reference_bounds(first, end), None);
                assert_eq!($grid.checked_deadline(first, last.edge), Some(last));
                assert_eq!($grid.checked_deadline(last, 1), None);
                assert_eq!($grid.checked_deadline(last, u64::MAX), None);
                assert_eq!($grid.checked_deadline(end, 0), None);
                assert_eq!($grid.checked_deadline(other, 1), None);
                assert_eq!($grid.cmp(first, last), Ordering::Less);
                let clock = ClockDef {
                    domain: first.domain,
                    period: NonZeroU64::new(4).unwrap(),
                    phase: 1,
                    cost: Ratio::IDENTITY,
                };
                assert_eq!($grid.align_up(&clock, first), 1);
                assert_eq!($grid.align_up(&clock, Time::$time(1)), 1);
                assert_eq!($grid.align_after(&clock, Time::$time(1)), 5);
                assert_eq!($grid.align_after(&clock, last), u64::MAX);
            }};
        }
        check!(ZeeboTimebase, zeebo, ngage);
        check!(NgageTimebase, ngage, zeebo);
    }
}
