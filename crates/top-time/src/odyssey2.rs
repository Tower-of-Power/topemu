// SPDX-License-Identifier: MPL-2.0
//! Odyssey² and Videopac board clock grid (ADR-0048).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// Crystal and scanning standard, fixed for a powered board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Odyssey2TimingProfile {
    /// Odyssey² and the Brazilian Odyssey: 315/44 MHz crystal, 8244.
    Ntsc,
    /// Videopac G7000: 17.734475 MHz crystal, 8245.
    Pal,
    /// Philips C52: the PAL board with a 17.812 MHz crystal.
    C52,
    /// Videopac+ G7400 with independent 5.911 MHz CPU and 3.5468 MHz video.
    G7400,
    /// Jopac JO7400 with independent 5.911 MHz CPU and 3.5625 MHz video.
    Jopac,
}

/// One board timeline. External streams must bind its profile as well as the
/// domain tag carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Odyssey2Timebase {
    profile: Odyssey2TimingProfile,
}

impl Odyssey2Timebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::Odyssey2;
    /// Exclusive terminal edge.
    pub const HORIZON: u64 = u64::MAX;

    #[must_use]
    pub const fn new(profile: Odyssey2TimingProfile) -> Self {
        Self { profile }
    }

    #[must_use]
    pub const fn profile(self) -> Odyssey2TimingProfile {
        self.profile
    }

    const fn select(self, ntsc: u64, pal: u64) -> u64 {
        match self.profile {
            Odyssey2TimingProfile::Ntsc => ntsc,
            _ => pal,
        }
    }

    /// Ticks per second as a fraction. The Plus grids use the least common
    /// multiple of the oscillator and twice the video frequency, so all
    /// edges remain integral (see `top-odyssey2`, plus module, note 5).
    #[must_use]
    pub const fn rate(self) -> (u64, u64) {
        match self.profile {
            Odyssey2TimingProfile::Ntsc => (945_000_000, 44),
            Odyssey2TimingProfile::Pal => (35_468_950, 1),
            Odyssey2TimingProfile::C52 => (35_624_000, 1),
            Odyssey2TimingProfile::G7400 => (5_911_000 * 35_468, 1),
            Odyssey2TimingProfile::Jopac => (5_911_000 * 7_125, 1),
        }
    }

    /// Oscillator input of the 8048.
    #[must_use]
    pub const fn oscillator(self) -> u64 {
        match self.profile {
            Odyssey2TimingProfile::G7400 => 35_468,
            Odyssey2TimingProfile::Jopac => 7_125,
            _ => self.select(4, 6),
        }
    }

    /// Machine cycle of the 8048.
    #[must_use]
    pub const fn machine_cycle(self) -> u64 {
        15 * self.oscillator()
    }

    /// Half a dot of the video chip.
    #[must_use]
    pub const fn half_dot(self) -> u64 {
        match self.profile {
            Odyssey2TimingProfile::G7400 => 29_555,
            Odyssey2TimingProfile::Jopac => 5_911,
            _ => self.select(3, 5),
        }
    }

    #[must_use]
    pub const fn line(self) -> u64 {
        self.select(455, 456) * self.half_dot()
    }

    #[must_use]
    pub const fn field(self) -> u64 {
        self.select(263, 313) * self.line()
    }

    #[must_use]
    pub const fn is_live(time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Check the profile and both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(
        self,
        profile: Odyssey2TimingProfile,
        from: Time,
        target: Time,
    ) -> Option<(u64, u64)> {
        (self.profile == profile
            && Self::is_live(from)
            && Self::is_live(target)
            && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    /// Compute a live deadline. The caller maps horizon exhaustion to its stop type.
    #[must_use]
    pub const fn checked_deadline(from: Time, delta: u64) -> Option<Time> {
        if !Self::is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time::odyssey2(edge)),
            _ => None,
        }
    }

    fn align(clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            Self::is_live(at)
                && clock.domain == Self::REFERENCE_DOMAIN
                && clock.phase < clock.period.get()
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for Odyssey2Timebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(Self::is_live(a) && Self::is_live(b));
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        Self::align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        Self::align(clock, at, true)
    }

    fn to_ref_floor(&self, time: Time) -> u64 {
        assert!(Self::is_live(time));
        time.edge
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NTSC: Odyssey2Timebase = Odyssey2Timebase::new(Odyssey2TimingProfile::Ntsc);
    const PAL: Odyssey2Timebase = Odyssey2Timebase::new(Odyssey2TimingProfile::Pal);
    const C52: Odyssey2Timebase = Odyssey2Timebase::new(Odyssey2TimingProfile::C52);

    #[test]
    fn grid_matches_the_decision_table() {
        for (grid, table, half_dots) in [
            (NTSC, [4, 60, 3, 1_365, 358_995], 20),
            (PAL, [6, 90, 5, 2_280, 713_640], 18),
            (C52, [6, 90, 5, 2_280, 713_640], 18),
        ] {
            let ours = [
                grid.oscillator(),
                grid.machine_cycle(),
                grid.half_dot(),
                grid.line(),
                grid.field(),
            ];
            assert_eq!(ours, table);
            assert_eq!(half_dots * grid.half_dot(), grid.machine_cycle());
        }
        // Ticks per crystal period: 3 on NTSC, 2 on the others.
        assert_eq!(NTSC.rate(), (3 * 315_000_000, 44));
        assert_eq!(PAL.rate(), (2 * 17_734_475, 1));
        assert_eq!(C52.rate(), (2 * 17_812_000, 1));
    }

    #[test]
    fn bounds_bind_the_profile_and_the_domain() {
        let at = Time::odyssey2(4);
        assert_eq!(NTSC.reference_bounds(NTSC.profile(), at, at), Some((4, 4)));
        assert_eq!(PAL.reference_bounds(C52.profile(), at, at), None);
        let earlier = Time::odyssey2(3);
        assert_eq!(NTSC.reference_bounds(NTSC.profile(), at, earlier), None);
        assert_eq!(NTSC.reference_bounds(NTSC.profile(), Time::md(4), at), None);
        assert_eq!(
            Odyssey2Timebase::checked_deadline(Time::odyssey2(u64::MAX - 1), 1),
            None
        );
        assert_eq!(
            Odyssey2Timebase::checked_deadline(at, 6),
            Some(Time::odyssey2(10))
        );
    }
}
