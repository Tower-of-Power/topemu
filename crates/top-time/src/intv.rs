// SPDX-License-Identifier: MPL-2.0
//! Mattel Intellivision board clock grids (ADR-0050 §2).
//!
//! NTSC consoles run on the existing `DomainId::Md` grid at 45 ticks per
//! 3,579,545 Hz crystal period (161,079,525 ticks/s). PAL consoles run on
//! the existing 16 MHz `DomainId::Lynx` grid at 4 ticks per 4,000,000 Hz
//! crystal period (16,000,000 ticks/s), giving exact integer periods for the
//! 4 MHz STIC pixel clock, 2 MHz AY-3-8914 PSG clock, 1 MHz CP1610 machine
//! cycle, 64-cycle scanline, and 312-line frame (U-4305, U-4318).

use core::cmp::Ordering;

use crate::{ClockDef, DomainId, LynxTimebase, Time, Timebase, align_local, md_ticks_per_second};

/// Television standard fixed for a powered Intellivision board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntvTimingProfile {
    /// NTSC console: 3,579,545 Hz grid crystal, 262 lines of 57 machine cycles.
    Ntsc,
    /// PAL console: 4,000,000 Hz crystal, 312 lines of 64 machine cycles.
    Pal,
}

/// One Intellivision board timeline on its reference domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntvTimebase {
    profile: IntvTimingProfile,
}

impl IntvTimebase {
    /// NTSC Master Component / Sears / Intellivision II clock grid.
    pub const NTSC: Self = Self::new(IntvTimingProfile::Ntsc);
    /// PAL 50 Hz console clock grid.
    pub const PAL: Self = Self::new(IntvTimingProfile::Pal);
    /// Exclusive terminal horizon.
    pub const HORIZON: u64 = u64::MAX;

    #[must_use]
    pub const fn new(profile: IntvTimingProfile) -> Self {
        Self { profile }
    }

    #[must_use]
    pub const fn profile(self) -> IntvTimingProfile {
        self.profile
    }

    /// Reference domain tag carried by timestamps of this profile.
    #[must_use]
    pub const fn domain(self) -> DomainId {
        match self.profile {
            IntvTimingProfile::Ntsc => DomainId::Md,
            IntvTimingProfile::Pal => DomainId::Lynx,
        }
    }

    /// Reference-grid ticks per second.
    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self.profile {
            IntvTimingProfile::Ntsc => md_ticks_per_second(false),
            IntvTimingProfile::Pal => LynxTimebase::TICKS_PER_SECOND,
        }
    }

    /// Nominal board crystal frequency on the reference grid, in hertz.
    #[must_use]
    pub const fn crystal_hz(self) -> u64 {
        match self.profile {
            IntvTimingProfile::Ntsc => 3_579_545,
            IntvTimingProfile::Pal => 4_000_000,
        }
    }

    /// Ticks per crystal period (one STIC pixel).
    #[must_use]
    pub const fn crystal_ticks(self) -> u64 {
        match self.profile {
            IntvTimingProfile::Ntsc => 45,
            IntvTimingProfile::Pal => 4,
        }
    }

    /// Ticks per AY-3-8914 sound chip input clock (crystal / 2).
    #[must_use]
    pub const fn psg_ticks(self) -> u64 {
        2 * self.crystal_ticks()
    }

    /// Ticks per CP1610 machine cycle (crystal / 4).
    #[must_use]
    pub const fn machine_cycle(self) -> u64 {
        4 * self.crystal_ticks()
    }

    /// CP1610 machine cycles per scanline.
    #[must_use]
    pub const fn cycles_per_line(self) -> u64 {
        match self.profile {
            IntvTimingProfile::Ntsc => 57,
            IntvTimingProfile::Pal => 64,
        }
    }

    /// Scanlines per frame.
    #[must_use]
    pub const fn lines_per_frame(self) -> u64 {
        match self.profile {
            IntvTimingProfile::Ntsc => 262,
            IntvTimingProfile::Pal => 312,
        }
    }

    /// Ticks per scanline.
    #[must_use]
    pub const fn line(self) -> u64 {
        self.cycles_per_line() * self.machine_cycle()
    }

    /// Ticks per STIC frame.
    #[must_use]
    pub const fn frame(self) -> u64 {
        self.lines_per_frame() * self.line()
    }

    /// Exact frame rate as `(ticks_per_second, ticks_per_frame)`.
    #[must_use]
    pub const fn frame_rate(self) -> (u64, u64) {
        (self.ticks_per_second(), self.frame())
    }

    /// Whether `time` lies on this profile's grid below the terminal horizon.
    #[must_use]
    pub const fn is_live(self, time: Time) -> bool {
        time.domain as u8 == self.domain() as u8 && time.edge < Self::HORIZON
    }

    /// Validate an ordered, live interval on this profile's domain.
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if self.is_live(from) && self.is_live(target) && from.edge <= target.edge {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    /// Compute a live deadline `delta` ticks after `from`.
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        match from.edge.checked_add(delta) {
            Some(edge) if edge < Self::HORIZON => Some(Time {
                domain: self.domain(),
                edge,
            }),
            _ => None,
        }
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == self.domain() && clock.phase < clock.period.get(),
            "timestamp or clock outside the Intellivision grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for IntvTimebase {
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the Intellivision grid"
        );
        a.edge.cmp(&b.edge)
    }

    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    fn to_ref_floor(&self, time: Time) -> u64 {
        assert!(
            self.is_live(time),
            "timestamp outside the Intellivision grid"
        );
        time.edge
    }
}

const _: () = {
    let ntsc = IntvTimebase::NTSC;
    assert!(ntsc.ticks_per_second() == 161_079_525);
    assert!(ntsc.crystal_hz() * ntsc.crystal_ticks() == ntsc.ticks_per_second());
    assert!(ntsc.machine_cycle() == 180);
    assert!(ntsc.line() == 10_260);
    assert!(ntsc.frame() == 2_688_120);

    let pal = IntvTimebase::PAL;
    assert!(pal.ticks_per_second() == 16_000_000);
    assert!(pal.crystal_hz() == 4_000_000);
    assert!(pal.crystal_hz() * pal.crystal_ticks() == pal.ticks_per_second());
    assert!(pal.psg_ticks() * 2_000_000 == pal.ticks_per_second());
    assert!(pal.machine_cycle() * 1_000_000 == pal.ticks_per_second());
    assert!(pal.line() == 1_024);
    assert!(pal.frame() == 319_488);
};

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use super::*;
    use crate::Ratio;

    #[test]
    fn ntsc_and_pal_grids_derive_exact_crystal_and_frame_rates() {
        let ntsc = IntvTimebase::NTSC;
        assert_eq!(ntsc.profile(), IntvTimingProfile::Ntsc);
        assert_eq!(ntsc.domain(), DomainId::Md);
        assert_eq!(ntsc.ticks_per_second(), 161_079_525);
        assert_eq!(ntsc.crystal_ticks(), 45);
        assert_eq!(ntsc.psg_ticks(), 90);
        assert_eq!(ntsc.machine_cycle(), 180);
        assert_eq!(ntsc.line(), 10_260);
        assert_eq!(ntsc.frame(), 2_688_120);
        assert_eq!(ntsc.frame_rate(), (161_079_525, 2_688_120));

        let pal = IntvTimebase::PAL;
        assert_eq!(pal.profile(), IntvTimingProfile::Pal);
        assert_eq!(pal.domain(), DomainId::Lynx);
        assert_eq!(pal.ticks_per_second(), 16_000_000);
        assert_eq!(pal.crystal_hz(), 4_000_000);
        assert_eq!(pal.crystal_ticks(), 4);
        assert_eq!(pal.psg_ticks(), 8);
        assert_eq!(pal.machine_cycle(), 16);
        assert_eq!(pal.cycles_per_line(), 64);
        assert_eq!(pal.lines_per_frame(), 312);
        assert_eq!(pal.line(), 1_024);
        assert_eq!(pal.frame(), 319_488);
        assert_eq!(pal.frame_rate(), (16_000_000, 319_488));
        // 4,000,000 / 79,872 = 50.080128... Hz.
        assert_eq!(pal.ticks_per_second() * 10_000 / pal.frame(), 500_801);
    }

    #[test]
    fn bounds_and_alignment_separate_ntsc_and_pal_domains() {
        let ntsc = IntvTimebase::NTSC;
        let pal = IntvTimebase::PAL;
        let pal_start = Time::lynx(16);
        let pal_end = Time::lynx(319_488);
        assert_eq!(
            pal.reference_bounds(pal_start, pal_end),
            Some((16, 319_488))
        );
        assert_eq!(pal.reference_bounds(pal_end, pal_start), None);
        assert_eq!(pal.reference_bounds(Time::md(16), pal_end), None);
        assert_eq!(ntsc.reference_bounds(pal_start, pal_end), None);
        assert_eq!(pal.reference_bounds(pal_start, Time::lynx(u64::MAX)), None);
        assert_eq!(
            pal.checked_deadline(pal_start, 1_024),
            Some(Time::lynx(1_040))
        );
        assert_eq!(pal.checked_deadline(Time::lynx(u64::MAX - 1), 1), None);
        assert_eq!(pal.checked_deadline(Time::md(0), 16), None);

        let clock = ClockDef {
            domain: DomainId::Lynx,
            period: NonZeroU64::new(pal.machine_cycle()).unwrap(),
            phase: 0,
            cost: Ratio::IDENTITY,
        };
        assert_eq!(pal.cmp(pal_start, pal_end), Ordering::Less);
        assert_eq!(pal.to_ref_floor(pal_start), 16);
        assert_eq!(pal.align_up(&clock, Time::lynx(16)), 16);
        assert_eq!(pal.align_up(&clock, Time::lynx(17)), 32);
        assert_eq!(pal.align_after(&clock, Time::lynx(16)), 32);
    }
}
