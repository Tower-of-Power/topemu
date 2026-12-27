// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Pocket Pro reference clock (ADR-0052 §2).
//!
//! Both models share one grid. The SM8521 divides the selected oscillator
//! internally. Changing that selection leaves timestamps on the same grid.
//! No registers live here.
//!
//! 1. Half a main period represents both oscillators exactly, including
//!    odd ticks of the sub oscillator. The board crystal is unmeasured
//!    (U-4420).
//! 2. A cut can fall inside an instruction. Reserve the last 2^20 ticks
//!    for finishing a step, as in the original machine's cut validation.
//!
//! # References
//!
//! - `docs/adr/0052-gamecom-family.md:42-73` (project time grid).
//! - `crates/top-sm8521/src/lib.rs:22-25,79-84` (Sharp clock diagram and
//!   selectors, `official` for the chip).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// Absolute ticks from power-on, independent of the processor divider.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GamecomTimebase;

impl GamecomTimebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Gamecom;
    pub const TICKS_PER_SECOND: u64 = 22_118_400;
    /// Ticks per main-oscillator period.
    pub const MAIN_PERIOD: u64 = 2;
    /// Ticks per sub-oscillator period.
    pub const SUB_PERIOD: u64 = 675;
    /// First tick that cannot be published as a cut (note 2).
    pub const HORIZON: u64 = u64::MAX - 0x10_0000 + 1;

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Accept an ordered pair of cuts, including an empty interval.
    #[must_use]
    pub fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        (self.is_live(from) && self.is_live(target) && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    /// Add a duration only if both cuts are live.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, ticks: u64) -> Option<Time> {
        if self.is_live(from) && ticks < Self::HORIZON - from.edge {
            Some(Time::gamecom(from.edge + ticks))
        } else {
            None
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(clock.domain == Self::REFERENCE_DOMAIN && clock.phase < clock.period.get());
        align_local(clock, self.to_ref_floor(at), strict)
    }
}

impl Timebase for GamecomTimebase {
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

#[cfg(test)]
mod tests {
    extern crate std;

    use core::num::NonZeroU64;
    use std::panic::catch_unwind;

    use super::*;
    use crate::Ratio;

    const GRID: GamecomTimebase = GamecomTimebase;
    const SUB: ClockDef = ClockDef {
        domain: DomainId::Gamecom,
        period: NonZeroU64::new(GamecomTimebase::SUB_PERIOD).unwrap(),
        phase: 0,
        cost: Ratio::IDENTITY,
    };

    #[test]
    fn gamecom_aligns_both_oscillators_without_rounding_the_cut() {
        let main = ClockDef {
            period: NonZeroU64::new(GamecomTimebase::MAIN_PERIOD).unwrap(),
            ..SUB
        };
        let second = GamecomTimebase::TICKS_PER_SECOND;
        assert_eq!(main.period.get() * 11_059_200, second);
        assert_eq!(SUB.period.get() * 32_768, second);
        let odd = Time::gamecom(675);
        assert_eq!(GRID.to_ref_floor(odd), 675);
        assert_eq!(GRID.align_up(&main, odd), 676);
        assert_eq!(GRID.align_up(&SUB, odd), 675);
        assert_eq!(GRID.align_after(&SUB, odd), 1_350);
        assert_eq!(GRID.cmp(odd, Time::gamecom(676)), Ordering::Less);
        let shifted = ClockDef { phase: 3, ..SUB };
        assert_eq!(GRID.align_up(&shifted, Time::gamecom(0)), 3);
        assert_eq!(GRID.align_after(&shifted, Time::gamecom(3)), 678);
    }

    #[test]
    fn gamecom_deadlines_preserve_the_last_legal_cut() {
        let last = Time::gamecom(u64::MAX - 0x10_0000);
        let end = Time::gamecom(last.edge + 1);
        let zero = Time::gamecom(0);
        assert_eq!(GRID.checked_deadline(zero, last.edge), Some(last));
        assert_eq!(GRID.checked_deadline(last, 0), Some(last));
        assert_eq!(GRID.checked_deadline(last, 1), None);
        assert_eq!(GRID.checked_deadline(last, u64::MAX), None);
        let field = 264_960;
        let aligned = Time::gamecom(last.edge / field * field);
        assert_eq!(GRID.checked_deadline(aligned, field), None);
        assert_eq!(GRID.reference_bounds(zero, last), Some((0, last.edge)));
        assert_eq!(GRID.reference_bounds(last, zero), None);
        assert_eq!(GRID.reference_bounds(zero, zero), Some((0, 0)));
        assert_eq!(GRID.reference_bounds(zero, end), None);
        assert_eq!(GRID.reference_bounds(end, end), None);
    }

    #[test]
    fn gamecom_rejects_foreign_clocks_and_invalid_times_even_at_equal_edges() {
        let local = Time::gamecom(1);
        for invalid in [Time::odyssey2(1), Time::psx(1), Time::gamecom(u64::MAX)] {
            assert_eq!(GRID.reference_bounds(local, invalid), None);
            assert_eq!(GRID.reference_bounds(invalid, local), None);
            assert_eq!(GRID.checked_deadline(invalid, 0), None);
            assert!(catch_unwind(|| GRID.cmp(local, invalid)).is_err());
            assert!(catch_unwind(|| GRID.cmp(invalid, local)).is_err());
            assert!(catch_unwind(|| GRID.align_up(&SUB, invalid)).is_err());
            assert!(catch_unwind(|| GRID.align_after(&SUB, invalid)).is_err());
        }
        for clock in [
            ClockDef {
                domain: DomainId::Psx,
                ..SUB
            },
            ClockDef { phase: 675, ..SUB },
        ] {
            assert!(catch_unwind(|| GRID.align_up(&clock, local)).is_err());
            assert!(catch_unwind(|| GRID.align_after(&clock, local)).is_err());
        }
    }
}
