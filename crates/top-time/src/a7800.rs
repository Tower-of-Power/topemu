// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 board clock lattice (ADR-0038, Timebase).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// Crystal profile fixed for a powered board, including in its 2600 mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800TimingProfile {
    Ntsc,
    Pal,
}

/// One board timeline. External streams must bind its profile as well as the
/// domain tag carried by their timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800Timebase {
    profile: A7800TimingProfile,
}

impl A7800Timebase {
    pub const REFERENCE_DOMAIN: DomainId = DomainId::A7800;
    pub const HORIZON: u64 = u64::MAX;
    pub const MASTER_PERIOD: u64 = 11;
    pub const MARIA_DOT: u64 = 22;
    pub const MARIA_LINE: u64 = 454 * Self::MARIA_DOT;
    pub const TIA_COLOUR: u64 = 44;
    pub const TIA_LINE: u64 = 228 * Self::TIA_COLOUR;
    pub const TIA_MAX_FIELD: u64 = 675 * Self::TIA_LINE;
    pub const CPU_FAST: u64 = 88;
    pub const CPU_SLOW: u64 = 132;
    pub const AUDIO_HZ: u32 = 48_000;

    #[must_use]
    pub const fn new(profile: A7800TimingProfile) -> Self {
        Self { profile }
    }

    #[must_use]
    pub const fn profile(self) -> A7800TimingProfile {
        self.profile
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self.profile {
            A7800TimingProfile::Ntsc => 157_500_000,
            A7800TimingProfile::Pal => 156_063_336,
        }
    }

    #[must_use]
    pub const fn maria_field(self) -> u64 {
        (self.tia_nominal_field_lines() + 1) * Self::MARIA_LINE
    }

    const fn tia_nominal_field_lines(self) -> u64 {
        match self.profile {
            A7800TimingProfile::Ntsc => 262,
            A7800TimingProfile::Pal => 312,
        }
    }

    #[must_use]
    pub const fn maria_field_rate(self) -> (u64, u64) {
        (self.ticks_per_second(), self.maria_field())
    }

    #[must_use]
    pub const fn tia_nominal_field_rate(self) -> (u64, u64) {
        (
            self.ticks_per_second(),
            self.tia_nominal_field_lines() * Self::TIA_LINE,
        )
    }

    #[must_use]
    pub const fn is_live(time: Time) -> bool {
        matches!(time.domain, Self::REFERENCE_DOMAIN) && time.edge < Self::HORIZON
    }

    /// Check the profile and both ordered, live endpoints at shared ingress.
    #[must_use]
    pub fn reference_bounds(
        self,
        profile: A7800TimingProfile,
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
            Some(edge) if edge < Self::HORIZON => Some(Time::a7800(edge)),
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

impl Timebase for A7800Timebase {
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

    #[test]
    fn exact_frame_rates_and_live_bounds() {
        let ntsc = A7800Timebase::new(A7800TimingProfile::Ntsc);
        let pal = A7800Timebase::new(A7800TimingProfile::Pal);
        assert_eq!(ntsc.maria_field_rate(), (157_500_000, 2_626_844));
        assert_eq!(pal.maria_field_rate(), (156_063_336, 3_126_244));
        assert_eq!(ntsc.tia_nominal_field_rate(), (157_500_000, 2_628_384));
        assert_eq!(pal.tia_nominal_field_rate(), (156_063_336, 3_129_984));
        let at = Time::a7800(4);
        assert_eq!(ntsc.reference_bounds(ntsc.profile(), at, at), Some((4, 4)));
        assert_eq!(ntsc.reference_bounds(pal.profile(), at, at), None);
        assert_eq!(
            ntsc.reference_bounds(ntsc.profile(), at, Time::a7800(3)),
            None
        );
        assert_eq!(ntsc.reference_bounds(ntsc.profile(), Time::md(4), at), None);
        assert_eq!(
            ntsc.reference_bounds(ntsc.profile(), at, Time::a7800(u64::MAX)),
            None
        );
        assert_eq!(
            A7800Timebase::checked_deadline(Time::a7800(u64::MAX - 1), 1),
            None
        );
    }
}
