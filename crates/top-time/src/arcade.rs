// SPDX-License-Identifier: MPL-2.0
//! ADR-0075. A driver specifies the rate of its own tick grid. Times from
//! different cabinets are never compared, even if they have the same rate.

use crate::{ClockDef, DomainId, Time, Timebase, align_local};
use core::{cmp::Ordering, num::NonZeroU64};

/// Exact frequency in Hz.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockRatio {
    pub numerator: NonZeroU64,
    pub denominator: NonZeroU64,
}

impl ClockRatio {
    /// # Panics
    /// A zero term is a driver declaration error.
    #[must_use]
    pub const fn new(numerator: u64, denominator: u64) -> Self {
        Self {
            numerator: NonZeroU64::new(numerator).expect("positive frequency"),
            denominator: NonZeroU64::new(denominator).expect("positive denominator"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArcadeTimebase(pub ClockRatio);

impl ArcadeTimebase {
    fn align(clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert_eq!(clock.domain, DomainId::Arcade);
        assert_eq!(at.domain, clock.domain);
        assert!(clock.phase < clock.period.get());
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for ArcadeTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        self.to_ref_floor(a).cmp(&self.to_ref_floor(b))
    }
    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        Self::align(clock, at, false)
    }
    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        Self::align(clock, at, true)
    }
    fn to_ref_floor(&self, time: Time) -> u64 {
        assert_eq!(time.domain, DomainId::Arcade);
        time.edge
    }
}

#[test]
fn arcade_grid_keeps_the_driver_ratio_and_phase() {
    let grid = ArcadeTimebase(ClockRatio::new(60_000, 1001));
    let clock = ClockDef {
        domain: DomainId::Arcade,
        period: NonZeroU64::new(4).unwrap(),
        phase: 1,
        cost: crate::Ratio::IDENTITY,
    };
    assert_eq!(clock.domain as u8, 28);
    assert_eq!(grid.0.denominator.get(), 1001);
    assert_eq!(grid.align_up(&clock, Time::arcade(5)), 5);
    assert_eq!(grid.align_after(&clock, Time::arcade(5)), 9);
}
