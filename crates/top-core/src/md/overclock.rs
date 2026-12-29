// SPDX-License-Identifier: MPL-2.0
//! Opt-in M68000 clock multiplier of the native Mega Drive composition.
//!
//! This is an enhancement, not a hardware model: no Mega Drive runs its 68000
//! at another rate than MCLK/7. The option exists to remove slowdown, it alters
//! the machine, and its default is the hardware rate.
//!
//! # Model
//!
//! ADR-0002 §9 sets the rule: the clock period stays 21 ticks and the *cost* of
//! the 68000's own work is scaled. The VDP, the Z80, the sound chips and every
//! device timer keep their stock ticks.
//!
//! | option | cost ratio | own work of an N-clock step |
//! |--------|------------|-----------------------------|
//! | 100%   | 1/1        | N clocks                    |
//! | 150%   | 2/3        | 2N/3 clocks                 |
//! | 200%   | 1/2        | N/2 clocks                  |
//!
//! 1. Arithmetic is integer. The part of a clock that a step does not use is
//!    kept as a remainder and paid by a later step, so the rate does not drift.
//! 2. A step costs at least one clock. A shorter result is rounded up and
//!    leaves no remainder.
//! 3. A bus cycle is charged once, at its grant. A projection of a cycle that
//!    has not been granted reads the remainder and does not change it.
//! 4. Waits that come from outside the CPU are not scaled: a busy bus, refresh,
//!    VDP DMA, a full FIFO and the Z80 bank steal.
//! 5. The autovector acknowledge cycle is not scaled. It ends on an edge of the
//!    E clock, which the enhancement does not change.
//!
//! 6. The global Exact mode refuses the option: its result is a claim about
//!    hardware timing (docs/process/HACKS.md, "Optional enhancements").
//!
//! # State
//!
//! The ratio is machine identity and is fixed at power-on. The remainder is
//! machine state. It lives in its own one-byte memory block, which exists only
//! in an overclocked machine, so the layouts, hashes and Files of a machine at
//! 100% are those of a build without the option.
use top_bus::{Cost, CycleKind, CycleReq};
use top_state::{MemBlock, MemClass, MemId, StateError, xxh64};
use top_time::Ratio;

use super::{
    MAIN, Resource,
    decode::{Route, RouteExt},
    effects,
};

/// Execution rate of the 68000, relative to MCLK/7.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum MainClock {
    /// 100%, the hardware rate.
    #[default]
    Stock = 0,
    /// 150%.
    OneAndHalf = 1,
    /// 200%.
    Double = 2,
}

impl MainClock {
    pub(super) fn fingerprint(self, profile: u64) -> u64 {
        match self {
            Self::Stock => profile,
            clock => xxh64(xxh64(profile, b"m68k-clock-multiplier/1"), &[clock as u8]),
        }
    }

    /// The ADR-0002 §9 cost ratio. `None` at the hardware rate.
    const fn cost_ratio(self) -> Option<Ratio> {
        match self {
            Self::Stock => None,
            Self::OneAndHalf => Ratio::new(2, 3),
            Self::Double => Ratio::new(1, 2),
        }
    }
}

pub(super) const REMAINDER: MemId = MemId {
    path: [0; 4],
    key: 3,
};

/// Cost ratio and remainder of an overclocked 68000.
pub(super) struct Overclock {
    ratio: Ratio,
    remainder: MemBlock,
}

impl Overclock {
    pub fn new(clock: MainClock) -> Option<Self> {
        clock.cost_ratio().map(|ratio| Self {
            ratio,
            remainder: MemBlock::new(REMAINDER, MemClass::Volatile, 1),
        })
    }

    #[cfg(any(test, feature = "calendar-verify"))]
    pub fn oracle_copy(&self) -> Self {
        let mut remainder = MemBlock::new(REMAINDER, MemClass::Volatile, 1);
        assert!(remainder.write(0, self.remainder.bytes()));
        Self {
            ratio: self.ratio,
            remainder,
        }
    }

    pub fn block(&self) -> &MemBlock {
        &self.remainder
    }

    pub fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.remainder
    }

    fn scaled(&self, nominal: u16) -> (u32, Cost) {
        let mut cost = Cost::with_remainder(u16::from(self.remainder.bytes()[0]));
        let clocks = cost.charge(self.ratio, nominal);
        (clocks, cost)
    }

    /// Clocks that `nominal` clocks of own work would take now.
    pub fn peek(&self, nominal: u16) -> u32 {
        self.scaled(nominal).0
    }

    /// Clocks that `nominal` clocks of own work take. Keeps the remainder.
    pub fn charge(&mut self, nominal: u16) -> u32 {
        let (clocks, cost) = self.scaled(nominal);
        // The largest denominator is 3.
        let remainder = u8::try_from(cost.remainder()).expect("a remainder below the denominator");
        assert!(self.remainder.write(0, &[remainder]));
        clocks
    }

    /// Shortest time from the grant of a CPU cycle to its effect.
    pub fn lead(&self) -> u64 {
        effects::minimum_lead(super::MAIN_CLOCK.period.get(), self.ratio, 4)
    }

    pub fn validate(&self, wire: &[u8]) -> Result<(), StateError> {
        match wire {
            &[value] if Cost::with_remainder(u16::from(value)).is_valid(self.ratio) => Ok(()),
            _ => Err(StateError::InvalidScalar),
        }
    }
}

/// Nominal clocks of a cycle that count as the 68000's own work, or `None` for
/// a cycle that the multiplier leaves alone.
pub(super) fn own_work(route: Route, req: &CycleReq) -> Option<u16> {
    if req.master != MAIN {
        return None;
    }
    let base = match req.kind {
        CycleKind::Iack => return None,
        CycleKind::Pin => 0,
        _ => 4 + u16::from(route.uses(Resource::Sound)),
    };
    base.checked_add(req.extra_clocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_work_has_no_drift_at_any_split() {
        for (clock, p, q) in [(MainClock::OneAndHalf, 2, 3), (MainClock::Double, 1, 2)] {
            let mut overclock = Overclock::new(clock).unwrap();
            let (mut nominal, mut total) = (0_u64, 0_u64);
            for step in 0..30_000_u32 {
                let work = u16::try_from(2 + step * 7 % 13).unwrap();
                let projected = overclock.peek(work);
                assert_eq!(overclock.peek(work), projected);
                let charged = overclock.charge(work);
                assert_eq!(charged, projected);
                nominal += u64::from(work);
                total += u64::from(charged);
                assert_eq!(total, nominal * p / q);
                assert_eq!(u64::from(overclock.block().bytes()[0]), nominal * p % q);
            }
        }
    }

    #[test]
    fn a_step_costs_one_clock_at_least() {
        for clock in [MainClock::OneAndHalf, MainClock::Double] {
            let mut overclock = Overclock::new(clock).unwrap();
            assert_eq!(overclock.charge(0), 1);
            assert_eq!(overclock.block().bytes(), [0]);
        }
    }

    #[test]
    fn stock_has_no_state_and_a_foreign_remainder_is_refused() {
        assert!(Overclock::new(MainClock::Stock).is_none());
        let double = Overclock::new(MainClock::Double).unwrap();
        let half = Overclock::new(MainClock::OneAndHalf).unwrap();
        assert!(double.validate(&[1]).is_ok() && half.validate(&[2]).is_ok());
        assert!(double.validate(&[2]).is_err() && half.validate(&[3]).is_err());
        assert!(double.validate(&[]).is_err() && double.validate(&[0, 0]).is_err());
    }

    #[test]
    fn the_shortest_cycle_bounds_the_lead() {
        for clock in [MainClock::OneAndHalf, MainClock::Double] {
            assert_eq!(Overclock::new(clock).unwrap().lead(), 42);
        }
    }
}
