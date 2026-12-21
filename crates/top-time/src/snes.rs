// SPDX-License-Identifier: MPL-2.0
//! SNES rational clock coordinates (ADR-0028 §1).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// Reduced APU/master ratio. Both clock origins are zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesTimebase {
    r: u32,
    s: u32,
}

impl SnesTimebase {
    pub const NTSC_MASTER_HZ: (u32, u32) = (236_250_000, 11);
    pub const PAL_MASTER_HZ: (u32, u32) = (21_281_370, 1);
    pub const NOMINAL_APU_HZ: u32 = 24_576_000;
    pub const WARM_APU_HZ: u32 = 24_606_720;
    pub const TERMINAL: Time = Time::snes_apu(u64::MAX);

    #[must_use]
    pub const fn new(pal: bool, warm: bool) -> Self {
        let (r, s) = match (pal, warm) {
            (false, false) => (45_056, 39_375),
            (false, true) => (125_312, 109_375),
            (true, false) => (819_200, 709_379),
            (true, true) => (820_224, 709_379),
        };
        Self { r, s }
    }

    #[must_use]
    pub const fn ratio(self) -> (u32, u32) {
        (self.r, self.s)
    }

    fn coefficient(self, domain: DomainId) -> Option<u128> {
        match domain {
            DomainId::SnesMaster => Some(self.r.into()),
            DomainId::SnesApu => Some(self.s.into()),
            _ => None,
        }
    }

    fn coordinate(self, time: Time) -> Option<u128> {
        Some(u128::from(time.edge) * self.coefficient(time.domain)?)
    }

    #[must_use]
    pub fn is_live(self, time: Time) -> bool {
        self.coordinate(time)
            .is_some_and(|point| point < u128::from(u64::MAX) * u128::from(self.s))
    }

    /// Compare live edges or the terminal exclusive bound.
    #[must_use]
    pub fn compare(self, a: Time, b: Time) -> Option<Ordering> {
        if !(self.is_live(a) || a == Self::TERMINAL) || !(self.is_live(b) || b == Self::TERMINAL) {
            return None;
        }
        Some(self.coordinate(a)?.cmp(&self.coordinate(b)?))
    }

    /// Floor and remainder in the destination domain, with the destination
    /// coefficient as denominator. The input must be live.
    #[must_use]
    pub fn convert(self, from: Time, domain: DomainId) -> Option<(u64, u32)> {
        if !self.is_live(from) {
            return None;
        }
        let point = self.coordinate(from)?;
        let coefficient = self.coefficient(domain)?;
        Some((
            u64::try_from(point / coefficient).ok()?,
            u32::try_from(point % coefficient).ok()?,
        ))
    }

    #[must_use]
    pub fn normalize(self, time: Time) -> Option<Time> {
        if time == Self::TERMINAL {
            return Some(time);
        }
        let (edge, remainder) = self.convert(time, DomainId::SnesMaster)?;
        Some(if remainder == 0 {
            Time::snes_master(edge)
        } else {
            time
        })
    }

    /// The first representable cut strictly later than this live edge.
    #[must_use]
    pub fn successor(self, time: Time) -> Option<Time> {
        if !self.is_live(time) {
            return None;
        }
        let next = |domain| {
            let (edge, _) = self.convert(time, domain)?;
            let target = Time {
                domain,
                edge: edge.checked_add(1)?,
            };
            self.is_live(target).then_some(target)
        };
        let a = next(DomainId::SnesApu).unwrap_or(Self::TERMINAL);
        let m = next(DomainId::SnesMaster).unwrap_or(Self::TERMINAL);
        if self.compare(m, a)?.is_le() {
            Some(m)
        } else {
            self.normalize(a)
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(clock.phase < clock.period.get());
        assert!(self.coefficient(clock.domain).is_some());
        if at == Self::TERMINAL {
            return u64::MAX;
        }
        let (edge, rem) = self.convert(at, clock.domain).expect("live SNES time");
        let edge = align_local(clock, edge, strict || rem != 0);
        if self.is_live(Time {
            domain: clock.domain,
            edge,
        }) {
            edge
        } else {
            u64::MAX
        }
    }
}

impl Timebase for SnesTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        self.compare(a, b).expect("valid SNES cut")
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, t: Time) -> u64 {
        self.convert(t, DomainId::SnesMaster)
            .expect("live SNES time")
            .0
    }
}

#[allow(clippy::assertions_on_constants)] // Compile-time overflow bound for SnesTimebase.
const _: () = assert!((1u128 << 64) * 820_224 < (1u128 << 84));

impl SnesTimebase {
    /// Native pending frontiers at a canonical exclusive cut.
    #[must_use]
    pub fn frontiers(self, cut: Time) -> Option<(u64, u64)> {
        if self.normalize(cut)? != cut {
            return None;
        }
        let point = self.coordinate(cut)?;
        let master = u64::try_from(point.div_ceil(self.r.into())).ok()?;
        let apu = u64::try_from(point.div_ceil(self.s.into())).ok()?;
        Some((master, apu))
    }
}
