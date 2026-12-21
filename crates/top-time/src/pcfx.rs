// SPDX-License-Identifier: MPL-2.0
//! Exact NEC PC-FX grid (ADR-0037 §3).

use core::{cmp::Ordering, num::NonZeroU64};

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

#[derive(Clone, Copy, Debug, Default)]
pub struct PcfxTimebase;

impl PcfxTimebase {
    pub const RATE: u64 = 26_460_000_000;
    pub const HORIZON: u64 = u64::MAX - Self::RATE;
    pub const CLOCK: u64 = 1_232;
    pub const LINE: u64 = 1_681_680;
    pub const SAMPLE: u64 = 551_250;

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, DomainId::Pcfx) && time.edge < Self::HORIZON
    }

    #[must_use]
    pub const fn reference_bounds(self, from: Time, to: Time) -> Option<(u64, u64)> {
        if self.is_live(from) && self.is_live(to) && from.edge <= to.edge {
            Some((from.edge, to.edge))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn checked_deadline(self, from: Time, ticks: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(ticks) {
            Some(edge) if edge < Self::HORIZON => Some(Time::pcfx(edge)),
            _ => None,
        }
    }

    #[must_use]
    pub fn checked_clocks(self, from: Time, clocks: u64) -> Option<Time> {
        let ticks = u64::try_from(u128::from(clocks) * u128::from(Self::CLOCK)).ok()?;
        self.checked_deadline(from, ticks)
    }

    #[must_use]
    pub fn ticks_for_duration(self, numerator: u64, denominator: NonZeroU64) -> Option<u64> {
        let ticks = (u128::from(numerator) * u128::from(Self::RATE))
            .div_ceil(u128::from(denominator.get()));
        u64::try_from(ticks)
            .ok()
            .filter(|&ticks| ticks < Self::HORIZON)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Pcfx && clock.phase < clock.period.get(),
            "clock or timestamp outside the PC-FX grid"
        );
        align_local(clock, at.edge, strict).min(Self::HORIZON)
    }
}

impl Timebase for PcfxTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the PC-FX grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, at: Time) -> u64 {
        assert!(self.is_live(at), "timestamp outside the PC-FX grid");
        at.edge
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::panic::catch_unwind;

    #[test]
    fn exact_clock_grid_has_an_exclusive_horizon() {
        let grid = PcfxTimebase;
        assert_eq!(
            grid.checked_clocks(Time::pcfx(0), 1365),
            Some(Time::pcfx(PcfxTimebase::LINE))
        );
        assert_eq!(PcfxTimebase::RATE / PcfxTimebase::SAMPLE, 48_000);
        let last = Time::pcfx(PcfxTimebase::HORIZON - 1);
        assert!(grid.is_live(last));
        assert_eq!(grid.checked_deadline(last, 1), None);
        assert_eq!(grid.checked_clocks(Time::pcfx(0), u64::MAX), None);
    }

    #[test]
    fn foreign_domains_are_refused_in_both_comparison_positions() {
        let local = Time::pcfx(0);
        let foreign = Time::lynx(0);
        assert_eq!(PcfxTimebase.reference_bounds(local, foreign), None);
        assert_eq!(PcfxTimebase.reference_bounds(foreign, local), None);
        assert!(catch_unwind(|| PcfxTimebase.cmp(local, foreign)).is_err());
        assert!(catch_unwind(|| PcfxTimebase.cmp(foreign, local)).is_err());
        assert!(catch_unwind(|| crate::LynxTimebase.cmp(local, foreign)).is_err());
        assert!(catch_unwind(|| crate::LynxTimebase.cmp(foreign, local)).is_err());
    }
}
