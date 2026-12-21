// SPDX-License-Identifier: MPL-2.0
//! Exact PC Engine grid and exclusive live horizon (ADR-0033 §2).

use core::{cmp::Ordering, num::NonZeroU64};

use crate::{ClockDef, DomainId, ForeignDomain, Time, Timebase, gcd};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceTimeError {
    Domain(ForeignDomain),
    Horizon,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PceTimebase;

impl PceTimebase {
    pub const TICKS_PER_SECOND: u64 = 26_460_000_000;
    pub const HORIZON: u64 = u64::MAX - Self::TICKS_PER_SECOND;
    pub const MASTER: u64 = 1_232;
    pub const SUBCARRIER: u64 = 6 * Self::MASTER;
    pub const CPU_FAST: u64 = 3 * Self::MASTER;
    pub const CPU_SLOW: u64 = 12 * Self::MASTER;
    pub const RETRY: u64 = Self::CPU_FAST;
    pub const TIMER: u64 = 1_024 * Self::CPU_FAST;
    pub const DOT: [u64; 4] = [
        4 * Self::MASTER,
        3 * Self::MASTER,
        2 * Self::MASTER,
        2 * Self::MASTER,
    ];
    pub const LINE_MASTER: u64 = 1_365;
    pub const LINE: u64 = Self::LINE_MASTER * Self::MASTER;
    pub const HSYNC: u64 = 1_128 * Self::MASTER;
    pub const MILLISECOND: u64 = Self::TICKS_PER_SECOND / 1_000;
    pub const FIELD_RATE: (u64, u64) = (1_125_000, 18_733);
    pub const LONG_FIELD_RATE: (u64, u64) = (2_250_000, 37_609);
    pub const FIELD: u64 = 262 * Self::LINE;
    pub const LONG_FIELD: u64 = 263 * Self::LINE;
    pub const PSG: u64 = 6 * Self::MASTER;
    pub const ADPCM_UNIT: u64 = Self::TICKS_PER_SECOND / 32_000;
    pub const CDDA_PAIR: u64 = Self::TICKS_PER_SECOND / 44_100;
    pub const CDDA_SECTOR: u64 = 588 * Self::CDDA_PAIR;
    pub const DATA_SECTOR: u64 = 286_363 * Self::MASTER;
    pub const CD_SERVICE: u64 = 3 * Self::MASTER;
    pub const ADPCM_SLOT: u64 = 18 * Self::MASTER;
    pub const ADPCM_RAM: u64 = 4 * Self::ADPCM_SLOT;
    pub const PCM: u64 = Self::TICKS_PER_SECOND / 48_000;

    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        matches!(time.domain, DomainId::Pce) && time.edge < Self::HORIZON
    }

    /// # Errors
    /// Rejects foreign domains and edges outside the live horizon.
    pub const fn edge(time: Time) -> Result<u64, PceTimeError> {
        match time.edge_on(DomainId::Pce) {
            Ok(edge) if edge < Self::HORIZON => Ok(edge),
            Ok(_) => Err(PceTimeError::Horizon),
            Err(error) => Err(PceTimeError::Domain(error)),
        }
    }

    /// Compute `origin + count * period` before narrowing to a live edge.
    #[must_use]
    pub fn deadline(origin: u64, count: u64, period: u64) -> Option<u64> {
        let edge = u128::from(count) * u128::from(period) + u128::from(origin);
        u64::try_from(edge)
            .ok()
            .filter(|&edge| edge < Self::HORIZON)
    }

    /// First lattice edge at or after `edge`.
    #[must_use]
    pub fn align(edge: u64, period: NonZeroU64, phase: u64) -> Option<u64> {
        let period = period.get();
        if phase >= period {
            return None;
        }
        Self::deadline(phase, edge.saturating_sub(phase).div_ceil(period), period)
    }

    #[must_use]
    pub fn reference_bounds(self, from: Time, to: Time) -> Option<(u64, u64)> {
        (self.is_live(from) && self.is_live(to) && from.edge <= to.edge)
            .then_some((from.edge, to.edge))
    }
}

impl Timebase for PceTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside PCE grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Pce,
            "clock outside PCE grid"
        );
        Self::align(at.edge, clock.period, clock.phase).unwrap_or(u64::MAX)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Pce,
            "clock outside PCE grid"
        );
        Self::align(at.edge + 1, clock.period, clock.phase).unwrap_or(u64::MAX)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        Self::edge(t).expect("timestamp outside PCE grid")
    }
}

const fn lcm(a: u64, b: u64) -> u64 {
    a / gcd(a, b) * b
}

const _: () = {
    use PceTimebase as P;
    assert!(gcd(236_250_000, 11) == 1);
    assert!(lcm(lcm(lcm(lcm(236_250_000, 44_100), 48_000), 32_000), 75) == P::TICKS_PER_SECOND);
    assert!(P::MASTER * 236_250_000 == P::TICKS_PER_SECOND * 11);
    assert!(P::CDDA_SECTOR * 75 == P::TICKS_PER_SECOND);
    assert!(P::FIELD_RATE.0 * P::FIELD == P::FIELD_RATE.1 * P::TICKS_PER_SECOND);
    assert!(P::LONG_FIELD_RATE.0 * P::LONG_FIELD == P::LONG_FIELD_RATE.1 * P::TICKS_PER_SECOND);
    assert!(P::FIELD == 440_600_160 && P::LONG_FIELD == 442_281_840);
    assert!((32768 * (67800 + 50000) + 20480 * 42735) * P::PCM < 1u64 << 53);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pce_domain_and_horizon() {
        assert_eq!(DomainId::Pce as u8, 13);
        assert!(PceTimebase::edge(Time::nes(0)).is_err());
        assert_eq!(
            PceTimebase::edge(Time::pce(PceTimebase::HORIZON)),
            Err(PceTimeError::Horizon)
        );
        assert_eq!(PceTimebase::deadline(1, u64::MAX, u64::MAX), None);
        let master = NonZeroU64::new(PceTimebase::MASTER).unwrap();
        assert_eq!(PceTimebase::align(1, master, 0), Some(PceTimebase::MASTER));
    }
}
