// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar and Jaguar CD time grid.
//!
//! Both board profiles anchor console and transport deadlines to power-on on
//! the same region-local integer grid. This layer has no registers.
//!
//! 1. The grid is the least common multiple of the effective system rate's
//!    reduced numerator, the fastest CD serial edge rate, and the 48 kHz
//!    output rate. The 68000 takes two system periods per clock. [1]
//! 2. Stock and 5/4 scale the console together. The CD and canonical audio
//!    periods are fixed within a video standard. CD-DA uses the 1× periods
//!    even when the data transport selects 2×. [1]
//! 3. Absolute cuts exclude the terminal edge. Clock alignment may return it
//!    as a sentinel. Finite physical delays round up to a grid edge. [1]
//!
//! Known unknown U-2867 tracks Jaguar CD clock and speed transitions. Same-edge
//! execution order belongs to the scheduler and the devices in [1].
//!
//! [1] `docs/adr/0035-atari-jaguar-family.md:99–170`, adopted time grid and
//!     transport policy, derived from the board, Jerry and Butch specs.

use core::{cmp::Ordering, num::NonZeroU64};

use crate::{ClockDef, DomainId, Ratio, Time, Timebase, align_local, gcd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JagStandard {
    Ntsc,
    Pal,
}

/// One resolved Jaguar timeline. Both standards use the same domain tag.
/// A state or replay identity must also bind the resolved clock rates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JagTimebase {
    ticks_per_second: u64,
    system_period: NonZeroU64,
}

impl JagTimebase {
    pub const HORIZON: u64 = u64::MAX;
    pub const FAST: Ratio = Ratio { p: 5, q: 4 };

    /// Resolve the clock grid for a stock or 5/4 console clock.
    #[must_use]
    pub const fn new(standard: JagStandard, scale: Ratio) -> Option<Self> {
        let nominal = match standard {
            JagStandard::Ntsc => 26_590_906u64,
            JagStandard::Pal => 26_593_900,
        };
        let (p, q) = scale.parts();
        let (p, q) = (p as u64, q as u64);
        let divisor = gcd(p, q);
        let (num, den) = match (p / divisor, q / divisor) {
            (1, 1) => (nominal, 1),
            (5, 4) => (nominal * 5, 4),
            _ => return None,
        };
        let factor = gcd(num, den);
        let (num, den) = (num / factor, den / factor);
        let ticks_per_second = lcm(lcm(num, 64 * 88_200), 48_000);
        // All supported rates above are positive and exactly divide the grid.
        let Some(system_period) = NonZeroU64::new(ticks_per_second / num * den) else {
            return None;
        };
        Some(Self {
            ticks_per_second,
            system_period,
        })
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        self.ticks_per_second
    }

    /// PCLK, VCLK, GPU and DSP period in reference ticks.
    #[must_use]
    pub const fn system_period(self) -> NonZeroU64 {
        self.system_period
    }

    #[must_use]
    pub const fn m68000_period(self) -> u64 {
        2 * self.system_period.get()
    }

    #[must_use]
    pub const fn sector_period(self, double_speed: bool) -> u64 {
        self.ticks_per_second / if double_speed { 150 } else { 75 }
    }

    #[must_use]
    pub const fn serial_pair_period(self, double_speed: bool) -> u64 {
        self.ticks_per_second / if double_speed { 88_200 } else { 44_100 }
    }

    #[must_use]
    pub const fn external_half_period(self, double_speed: bool) -> u64 {
        self.serial_pair_period(double_speed) / 64
    }

    #[must_use]
    pub const fn audio_48k_period(self) -> u64 {
        self.ticks_per_second / 48_000
    }

    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        matches!(t.domain, DomainId::Jag) && t.edge < Self::HORIZON
    }

    #[must_use]
    pub const fn valid_clock(self, clock: &ClockDef) -> bool {
        matches!(clock.domain, DomainId::Jag) && clock.phase < clock.period.get()
    }

    /// Checked bounds for an ordered interval on the live Jaguar grid.
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if self.is_live(from) && self.is_live(target) && from.edge <= target.edge {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    /// Advance a live timestamp by reference ticks, rejecting the terminal edge.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time::jag(edge)),
            _ => None,
        }
    }

    /// Convert a physical duration in seconds to ticks, rounding upward.
    #[must_use]
    pub fn ticks_for_duration(self, numerator: u64, denominator: NonZeroU64) -> Option<u64> {
        let ticks = (u128::from(numerator) * u128::from(self.ticks_per_second))
            .div_ceil(u128::from(denominator.get()));
        u64::try_from(ticks)
            .ok()
            .filter(|&edge| edge < Self::HORIZON)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && self.valid_clock(clock),
            "timestamp or clock outside the Jaguar grid"
        );
        align_local(clock, at.edge, strict)
    }
}

const fn lcm(a: u64, b: u64) -> u64 {
    a / gcd(a, b) * b
}

impl Timebase for JagTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the Jaguar grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the Jaguar grid");
        t.edge
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::panic::{RefUnwindSafe, catch_unwind};

    use super::*;
    use crate::{
        DomainTimebase, DriveClock, Epoch, GbTimebase, LynxTimebase, NeoGeoTimebase, NesTimebase,
        NgcdTimebase, NgpTimebase, SnesTimebase, TdoStandard, TdoTimebase,
    };

    const GRID: JagTimebase = JagTimebase::new(JagStandard::Ntsc, Ratio::IDENTITY).unwrap();
    const CLOCK: ClockDef = ClockDef {
        domain: DomainId::Jag,
        period: GRID.system_period(),
        phase: 1,
        cost: Ratio::IDENTITY,
    };

    #[test]
    fn periods_match_adr_0035() {
        for (standard, rate, stock, fast) in [
            (
                JagStandard::Ntsc,
                375_250_865_472_000,
                14_112_000,
                11_289_600,
            ),
            (JagStandard::Pal, 7_505_862_336_000, 282_240, 225_792),
        ] {
            for (scale, period) in [(Ratio::IDENTITY, stock), (JagTimebase::FAST, fast)] {
                let grid = JagTimebase::new(standard, scale).unwrap();
                assert_eq!(grid.ticks_per_second(), rate);
                assert_eq!(grid.system_period().get(), period);
                assert_eq!(grid.m68000_period(), 2 * period);
                for (double, sectors, pairs) in [(false, 75, 44_100), (true, 150, 88_200)] {
                    assert_eq!(grid.sector_period(double) * sectors, rate);
                    assert_eq!(grid.serial_pair_period(double) * pairs, rate);
                    assert_eq!(grid.external_half_period(double) * pairs * 64, rate);
                    assert_eq!(
                        grid.sector_period(double),
                        grid.serial_pair_period(double) * 588
                    );
                }
                assert_eq!(grid.audio_48k_period() * 48_000, rate);
            }
        }
        assert_eq!(
            JagTimebase::new(JagStandard::Ntsc, Ratio::new(2, 1).unwrap()),
            None
        );
        assert_eq!(
            JagTimebase::new(JagStandard::Ntsc, Ratio::new(10, 8).unwrap()),
            JagTimebase::new(JagStandard::Ntsc, JagTimebase::FAST)
        );
    }

    #[test]
    fn alignment_and_physical_deadlines_respect_the_terminal_edge() {
        let last = Time::jag(JagTimebase::HORIZON - 1);
        let terminal = Time::jag(JagTimebase::HORIZON);
        let period = CLOCK.period.get();
        assert_eq!(GRID.align_up(&CLOCK, Time::jag(0)), 1);
        assert_eq!(GRID.align_up(&CLOCK, Time::jag(1)), 1);
        assert_eq!(GRID.align_after(&CLOCK, Time::jag(1)), 1 + period);
        assert_eq!(GRID.align_after(&CLOCK, last), JagTimebase::HORIZON);
        assert_eq!(
            GRID.reference_bounds(Time::jag(0), last),
            Some((0, last.edge))
        );
        assert_eq!(GRID.reference_bounds(last, Time::jag(0)), None);
        assert_eq!(GRID.reference_bounds(last, terminal), None);
        assert_eq!(
            GRID.checked_deadline(Time::jag(last.edge - 1), 1),
            Some(last)
        );
        assert_eq!(GRID.checked_deadline(last, 1), None);
        assert_eq!(GRID.checked_deadline(last, 2), None);
        assert_eq!(GRID.checked_deadline(terminal, 0), None);
        assert!(catch_unwind(|| GRID.align_up(&CLOCK, terminal)).is_err());
        let bad_phase = ClockDef {
            phase: period,
            ..CLOCK
        };
        assert!(!GRID.valid_clock(&bad_phase));
        assert!(catch_unwind(|| GRID.align_up(&bad_phase, Time::jag(0))).is_err());

        assert_eq!(
            GRID.ticks_for_duration(1, NonZeroU64::new(75).unwrap()),
            Some(GRID.sector_period(false))
        );
        assert_eq!(GRID.ticks_for_duration(1, NonZeroU64::MAX), Some(1));
        assert_eq!(GRID.ticks_for_duration(u64::MAX, NonZeroU64::MIN), None);
    }

    #[test]
    fn every_timebase_refuses_foreign_tags_in_timestamps_and_clocks() {
        let sega =
            DomainTimebase::with_drive(Epoch::NTSC_CD, DriveClock::nominal(false, 0).unwrap());
        let snes = SnesTimebase::new(false, false);
        let tdo = TdoTimebase::new(TdoStandard::Ntsc);
        let foreign: &[(&(dyn Timebase + RefUnwindSafe), Time)] = &[
            (&sega, Time::md(0)),
            (
                &sega,
                Time {
                    domain: DomainId::Cd,
                    edge: 0,
                },
            ),
            (&sega, Time::drive(0)),
            (&NgcdTimebase, Time::ngcd(0)),
            (&NgpTimebase, Time::ngp(0)),
            (&NeoGeoTimebase::MVS, Time::ng_mvs(0)),
            (&NeoGeoTimebase::AES, Time::ng_aes(0)),
            (&GbTimebase, Time::gb(0)),
            (&tdo, Time::tdo(0)),
            (&LynxTimebase, Time::lynx(0)),
            (&snes, Time::snes_master(0)),
            (&snes, Time::snes_apu(0)),
            (&NesTimebase::NTSC, Time::nes(0)),
        ];
        let jag = Time::jag(0);
        for &(grid, other) in foreign {
            let other_clock = ClockDef {
                domain: other.domain,
                ..CLOCK
            };
            assert!(!GRID.is_live(other));
            assert!(!GRID.valid_clock(&other_clock));
            assert_eq!(GRID.reference_bounds(jag, other), None);
            assert_eq!(GRID.reference_bounds(other, jag), None);
            assert_eq!(GRID.checked_deadline(other, 1), None);
            assert!(catch_unwind(|| GRID.to_ref_floor(other)).is_err());
            assert!(catch_unwind(|| grid.to_ref_floor(jag)).is_err());
            for (a, b) in [(other, jag), (jag, other)] {
                assert!(catch_unwind(|| GRID.cmp(a, b)).is_err());
                assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
            }
            assert!(catch_unwind(|| GRID.align_up(&other_clock, jag)).is_err());
            assert!(catch_unwind(|| GRID.align_after(&CLOCK, other)).is_err());
            assert!(catch_unwind(|| grid.align_up(&CLOCK, other)).is_err());
            assert!(catch_unwind(|| grid.align_after(&other_clock, jag)).is_err());
        }
    }
}
