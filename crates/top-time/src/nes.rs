// SPDX-License-Identifier: MPL-2.0
//! Profile-local half-master tick grid for the NES / Famicom family (ADR-0029 §2.2).
//!
//! One `DomainId::Nes` tick equals one half-master-clock period (`2 * f_master`)
//! of the active [`NesTimingProfile`]. All nominal CPU, PPU, APU, internal φ2,
//! and documented `M2` rising/falling edges fall on exact integer ticks.
//!
//! Reference origin is zero and [`NesTimebase::HORIZON`] (`u64::MAX`) is
//! reserved as the terminal exclusive horizon: live external cuts and events
//! lie in `0..HORIZON`, while internal clock alignment saturates to `u64::MAX`.

use core::{cmp::Ordering, num::NonZeroU64};

use crate::{ClockDef, DomainId, Time, Timebase, align_local};

/// Regional crystal and divider profile bound to one `DomainId::Nes` timeline.
///
/// Timestamps from different timing profiles share wire tag [`DomainId::Nes`]
/// but are not comparable across profiles; persisted states and replays must
/// bind `(DomainId::Nes, NesTimingProfile)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NesTimingProfile {
    /// NTSC `RP2A03` / `RP2C02` (`236,250,000 / 11 Hz` master, ÷12 CPU, ÷4 PPU).
    Ntsc = 0,
    /// PAL `RP2A07` / `RP2C07` (`53,203,425 / 2 Hz` master, ÷16 CPU, ÷5 PPU).
    Pal = 1,
    /// Dendy `UA6527P` ÷15 / `UA6538` (`53,203,425 / 2 Hz` master, ÷15 CPU, ÷5 PPU).
    Dendy = 2,
}

/// Profile-local half-master clock grid for `System<Nes>` (ADR-0029 §2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NesTimebase {
    profile: NesTimingProfile,
}

impl NesTimebase {
    /// Reserved terminal exclusive horizon; live edges satisfy `edge < HORIZON`.
    pub const HORIZON: u64 = u64::MAX;

    /// NTSC half-master tick rate (`472,500,000 / 11 Hz`).
    pub const NTSC_TICKS_PER_SECOND: (u64, u64) = (472_500_000, 11);
    /// NTSC CPU cycle length in half-master ticks (`12 * 2`).
    pub const NTSC_CPU_TICKS: u64 = 24;
    /// NTSC PPU dot length in half-master ticks (`4 * 2`).
    pub const NTSC_PPU_DOT_TICKS: u64 = 8;
    /// NTSC APU cycle length in half-master ticks (`2 * CPU`).
    pub const NTSC_APU_TICKS: u64 = 48;
    /// NTSC `RP2A03G` `M2` rising edge offset within a CPU cycle (`+9`).
    pub const NTSC_M2_RISE: u64 = 9;
    /// NTSC `RP2A03G` `M2` falling edge offset within a CPU cycle (`+24`).
    pub const NTSC_M2_FALL: u64 = 24;
    /// NTSC internal φ2 half-cycle offset (`+12`).
    pub const NTSC_PHI2_EDGE: u64 = 12;
    /// NTSC full frame length (`341 * 262 * 8 = 714,736` ticks).
    pub const NTSC_FULL_FRAME_TICKS: u64 = 714_736;
    /// NTSC odd short frame length (`(341 * 262 - 1) * 8 = 714,728` ticks).
    pub const NTSC_SHORT_FRAME_TICKS: u64 = 714_728;
    /// NTSC full-frame rate (`29,531,250 / 491,381 Hz`).
    pub const NTSC_FULL_FRAME_RATE: (u64, u64) = (29_531_250, 491_381);
    /// NTSC short-frame rate (`8,437,500 / 140,393 Hz`).
    pub const NTSC_SHORT_FRAME_RATE: (u64, u64) = (8_437_500, 140_393);
    /// NTSC rendering mean frame rate (`39,375,000 / 655,171 Hz`).
    pub const NTSC_MEAN_FRAME_RATE: (u64, u64) = (39_375_000, 655_171);
    /// NTSC canonical 48 kHz sample period (`39,375 / 44` ticks).
    pub const NTSC_AUDIO_48K_PERIOD: (u64, u64) = (39_375, 44);

    /// PAL / Dendy half-master tick rate (`53,203,425 Hz`, exact integer).
    pub const PAL_TICKS_PER_SECOND: (u64, u64) = (53_203_425, 1);
    /// PAL CPU cycle length in half-master ticks (`16 * 2`).
    pub const PAL_CPU_TICKS: u64 = 32;
    /// PAL / Dendy PPU dot length in half-master ticks (`5 * 2`).
    pub const PAL_PPU_DOT_TICKS: u64 = 10;
    /// PAL APU cycle length in half-master ticks (`2 * CPU`).
    pub const PAL_APU_TICKS: u64 = 64;
    /// PAL `RP2A07` `M2` rising edge offset within a CPU cycle (`+13`).
    pub const PAL_M2_RISE: u64 = 13;
    /// PAL `RP2A07` `M2` falling edge offset within a CPU cycle (`+32`).
    pub const PAL_M2_FALL: u64 = 32;
    /// PAL internal φ2 half-cycle offset (`+16`).
    pub const PAL_PHI2_EDGE: u64 = 16;
    /// PAL / Dendy frame length (`341 * 312 * 10 = 1,063,920` ticks).
    pub const PAL_FRAME_TICKS: u64 = 1_063_920;
    /// PAL / Dendy frame rate (`322,445 / 6,448 Hz`).
    pub const PAL_FRAME_RATE: (u64, u64) = (322_445, 6_448);
    /// PAL / Dendy canonical 48 kHz sample period (`709,379 / 640` ticks).
    pub const PAL_AUDIO_48K_PERIOD: (u64, u64) = (709_379, 640);

    /// Dendy half-master tick rate (`53,203,425 Hz`, exact integer).
    pub const DENDY_TICKS_PER_SECOND: (u64, u64) = Self::PAL_TICKS_PER_SECOND;
    /// Dendy CPU cycle length in half-master ticks (`15 * 2`).
    pub const DENDY_CPU_TICKS: u64 = 30;
    /// Dendy PPU dot length in half-master ticks (`5 * 2`).
    pub const DENDY_PPU_DOT_TICKS: u64 = Self::PAL_PPU_DOT_TICKS;
    /// Dendy APU cycle length in half-master ticks (`2 * CPU`).
    pub const DENDY_APU_TICKS: u64 = 60;
    /// Dendy internal φ2 half-cycle offset (`+15`).
    pub const DENDY_PHI2_EDGE: u64 = 15;
    /// Dendy frame length (`341 * 312 * 10 = 1,063,920` ticks).
    pub const DENDY_FRAME_TICKS: u64 = Self::PAL_FRAME_TICKS;
    /// Dendy frame rate (`322,445 / 6,448 Hz`).
    pub const DENDY_FRAME_RATE: (u64, u64) = Self::PAL_FRAME_RATE;
    /// Dendy canonical 48 kHz sample period (`709,379 / 640` ticks).
    pub const DENDY_AUDIO_48K_PERIOD: (u64, u64) = Self::PAL_AUDIO_48K_PERIOD;

    /// Convenience constant for the NTSC grid.
    pub const NTSC: Self = Self::new(NesTimingProfile::Ntsc);
    /// Convenience constant for the PAL grid.
    pub const PAL: Self = Self::new(NesTimingProfile::Pal);
    /// Convenience constant for the Dendy grid.
    pub const DENDY: Self = Self::new(NesTimingProfile::Dendy);

    const NTSC_CPU_PERIOD: NonZeroU64 = NonZeroU64::new(24).unwrap();
    const PAL_CPU_PERIOD: NonZeroU64 = NonZeroU64::new(32).unwrap();
    const DENDY_CPU_PERIOD: NonZeroU64 = NonZeroU64::new(30).unwrap();
    const NTSC_DOT_PERIOD: NonZeroU64 = NonZeroU64::new(8).unwrap();
    const PAL_DOT_PERIOD: NonZeroU64 = NonZeroU64::new(10).unwrap();

    /// Construct a timebase bound to `profile`.
    #[must_use]
    pub const fn new(profile: NesTimingProfile) -> Self {
        Self { profile }
    }

    /// The bound timing profile.
    #[must_use]
    pub const fn profile(self) -> NesTimingProfile {
        self.profile
    }

    /// Exact rational tick frequency `(numerator, denominator)` in Hz.
    #[must_use]
    pub const fn ticks_per_second_ratio(self) -> (u64, u64) {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_TICKS_PER_SECOND,
            NesTimingProfile::Pal => Self::PAL_TICKS_PER_SECOND,
            NesTimingProfile::Dendy => Self::DENDY_TICKS_PER_SECOND,
        }
    }

    /// CPU cycle period in half-master ticks (`24` NTSC, `32` PAL, `30` Dendy).
    #[must_use]
    pub const fn cpu_ticks(self) -> u64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_CPU_TICKS,
            NesTimingProfile::Pal => Self::PAL_CPU_TICKS,
            NesTimingProfile::Dendy => Self::DENDY_CPU_TICKS,
        }
    }

    /// CPU cycle period as a `NonZeroU64` for [`ClockDef`].
    #[must_use]
    pub const fn cpu_period(self) -> NonZeroU64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_CPU_PERIOD,
            NesTimingProfile::Pal => Self::PAL_CPU_PERIOD,
            NesTimingProfile::Dendy => Self::DENDY_CPU_PERIOD,
        }
    }

    /// PPU dot period in half-master ticks (`8` NTSC, `10` PAL / Dendy).
    #[must_use]
    pub const fn ppu_dot_ticks(self) -> u64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_PPU_DOT_TICKS,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => Self::PAL_PPU_DOT_TICKS,
        }
    }

    /// PPU dot period as a `NonZeroU64` for [`ClockDef`].
    #[must_use]
    pub const fn ppu_dot_period(self) -> NonZeroU64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_DOT_PERIOD,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => Self::PAL_DOT_PERIOD,
        }
    }

    /// APU clock period (`f_CPU / 2`) in half-master ticks (`48` / `64` / `60`).
    #[must_use]
    pub const fn apu_ticks(self) -> u64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_APU_TICKS,
            NesTimingProfile::Pal => Self::PAL_APU_TICKS,
            NesTimingProfile::Dendy => Self::DENDY_APU_TICKS,
        }
    }

    /// Internal φ2 edge offset within a CPU cycle (`+12` / `+16` / `+15`).
    #[must_use]
    pub const fn phi2_edge(self) -> u64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_PHI2_EDGE,
            NesTimingProfile::Pal => Self::PAL_PHI2_EDGE,
            NesTimingProfile::Dendy => Self::DENDY_PHI2_EDGE,
        }
    }

    /// Nominal `M2` high window `(rise, fall)` within a CPU cycle, or `None` on
    /// Dendy where exact `M2` duty is tracked in `U-1100`.
    #[must_use]
    pub const fn m2_window(self) -> Option<(u64, u64)> {
        match self.profile {
            NesTimingProfile::Ntsc => Some((Self::NTSC_M2_RISE, Self::NTSC_M2_FALL)),
            NesTimingProfile::Pal => Some((Self::PAL_M2_RISE, Self::PAL_M2_FALL)),
            NesTimingProfile::Dendy => None,
        }
    }

    /// Dots per full scanline (`341`).
    #[must_use]
    pub const fn dots_per_line(self) -> u16 {
        let _ = self.profile;
        341
    }

    /// Scanlines per frame (`262` NTSC, `312` PAL / Dendy).
    #[must_use]
    pub const fn lines_per_frame(self) -> u16 {
        match self.profile {
            NesTimingProfile::Ntsc => 262,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => 312,
        }
    }

    /// Scanline on which `VBlank` sets at dot 1 (`241` NTSC / PAL, `291` Dendy).
    #[must_use]
    pub const fn vblank_start_line(self) -> u16 {
        match self.profile {
            NesTimingProfile::Ntsc | NesTimingProfile::Pal => 241,
            NesTimingProfile::Dendy => 291,
        }
    }

    /// Pre-render scanline index (`261` NTSC, `311` PAL / Dendy).
    #[must_use]
    pub const fn pre_render_line(self) -> u16 {
        match self.profile {
            NesTimingProfile::Ntsc => 261,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => 311,
        }
    }

    /// Full frame length in half-master ticks (`714,736` NTSC, `1,063,920` PAL / Dendy).
    #[must_use]
    pub const fn full_frame_ticks(self) -> u64 {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_FULL_FRAME_TICKS,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => Self::PAL_FRAME_TICKS,
        }
    }

    /// Odd rendering short-frame length in half-master ticks (`Some(714,728)` on NTSC).
    #[must_use]
    pub const fn short_frame_ticks(self) -> Option<u64> {
        match self.profile {
            NesTimingProfile::Ntsc => Some(Self::NTSC_SHORT_FRAME_TICKS),
            NesTimingProfile::Pal | NesTimingProfile::Dendy => None,
        }
    }

    /// Exact full-frame rate `(numerator, denominator)` in Hz.
    #[must_use]
    pub const fn full_frame_rate(self) -> (u64, u64) {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_FULL_FRAME_RATE,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => Self::PAL_FRAME_RATE,
        }
    }

    /// Exact rendering mean frame rate `(numerator, denominator)` in Hz.
    #[must_use]
    pub const fn mean_frame_rate(self) -> (u64, u64) {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_MEAN_FRAME_RATE,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => Self::PAL_FRAME_RATE,
        }
    }

    /// Exact canonical 48 kHz sample period `(numerator, denominator)` in half-master ticks.
    #[must_use]
    pub const fn audio_48k_period(self) -> (u64, u64) {
        match self.profile {
            NesTimingProfile::Ntsc => Self::NTSC_AUDIO_48K_PERIOD,
            NesTimingProfile::Pal | NesTimingProfile::Dendy => Self::PAL_AUDIO_48K_PERIOD,
        }
    }

    /// Whether `t` lies on the NES grid within the live range `0..HORIZON`.
    #[must_use]
    pub const fn is_live(self, t: Time) -> bool {
        let _ = self.profile;
        matches!(t.domain, DomainId::Nes) && t.edge < Self::HORIZON
    }

    /// Checked family-local bounds for an ordered exclusive interval `[from, target)`.
    /// Rejects foreign domains, reversed endpoints, and [`Self::HORIZON`].
    #[must_use]
    pub const fn reference_bounds(self, from: Time, target: Time) -> Option<(u64, u64)> {
        if self.is_live(from) && self.is_live(target) && from.edge <= target.edge {
            Some((from.edge, target.edge))
        } else {
            None
        }
    }

    /// Checked local deadline `from + delta`, rejecting foreign domains, overflow,
    /// and [`Self::HORIZON`].
    #[must_use]
    pub const fn checked_deadline(self, from: Time, delta: u64) -> Option<Time> {
        if !self.is_live(from) {
            return None;
        }
        let Some(end) = from.edge.checked_add(delta) else {
            return None;
        };
        if end < Self::HORIZON {
            Some(Time::nes(end))
        } else {
            None
        }
    }

    /// Strict reference successor `at + 1` on the NES grid, rejecting foreign
    /// domains and edges whose successor would reach [`Self::HORIZON`].
    #[must_use]
    pub const fn strict_successor(self, at: Time) -> Option<Time> {
        self.checked_deadline(at, 1)
    }

    fn align(self, clock: &ClockDef, at: Time, strict: bool) -> u64 {
        assert!(
            self.is_live(at) && clock.domain == DomainId::Nes && clock.phase < clock.period.get(),
            "timestamp or clock outside the NES grid"
        );
        align_local(clock, at.edge, strict)
    }
}

impl Timebase for NesTimebase {
    /// # Panics
    /// Either timestamp is outside the live NES grid.
    fn cmp(&self, a: Time, b: Time) -> Ordering {
        assert!(
            self.is_live(a) && self.is_live(b),
            "timestamp outside the NES grid"
        );
        a.edge.cmp(&b.edge)
    }

    /// # Panics
    /// The timestamp is outside the live NES grid, or the clock has a foreign
    /// domain or an invalid phase.
    fn align_up(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, false)
    }

    /// # Panics
    /// The timestamp is outside the live NES grid, or the clock has a foreign
    /// domain or an invalid phase.
    fn align_after(&self, clock: &ClockDef, at: Time) -> u64 {
        self.align(clock, at, true)
    }

    /// # Panics
    /// The timestamp is outside the live NES grid.
    fn to_ref_floor(&self, t: Time) -> u64 {
        assert!(self.is_live(t), "timestamp outside the NES grid");
        t.edge
    }
}

const _: () = {
    assert!(NesTimebase::NTSC_FULL_FRAME_TICKS == 341 * 262 * NesTimebase::NTSC_PPU_DOT_TICKS);
    assert!(
        NesTimebase::NTSC_SHORT_FRAME_TICKS == (341 * 262 - 1) * NesTimebase::NTSC_PPU_DOT_TICKS
    );
    assert!(NesTimebase::PAL_FRAME_TICKS == 341 * 312 * NesTimebase::PAL_PPU_DOT_TICKS);
    assert!(NesTimebase::DENDY_FRAME_TICKS == 341 * 312 * NesTimebase::DENDY_PPU_DOT_TICKS);
    // Exact rational frame-rate cross-multiplications:
    // (tick_num / tick_den) / frame_ticks == rate_num / rate_den
    assert!(
        (NesTimebase::NTSC_TICKS_PER_SECOND.0 as u128)
            * (NesTimebase::NTSC_FULL_FRAME_RATE.1 as u128)
            == (NesTimebase::NTSC_TICKS_PER_SECOND.1 as u128)
                * (NesTimebase::NTSC_FULL_FRAME_TICKS as u128)
                * (NesTimebase::NTSC_FULL_FRAME_RATE.0 as u128)
    );
    assert!(
        (NesTimebase::NTSC_TICKS_PER_SECOND.0 as u128)
            * (NesTimebase::NTSC_SHORT_FRAME_RATE.1 as u128)
            == (NesTimebase::NTSC_TICKS_PER_SECOND.1 as u128)
                * (NesTimebase::NTSC_SHORT_FRAME_TICKS as u128)
                * (NesTimebase::NTSC_SHORT_FRAME_RATE.0 as u128)
    );
    assert!(
        2u128
            * (NesTimebase::NTSC_TICKS_PER_SECOND.0 as u128)
            * (NesTimebase::NTSC_MEAN_FRAME_RATE.1 as u128)
            == (NesTimebase::NTSC_TICKS_PER_SECOND.1 as u128)
                * ((NesTimebase::NTSC_FULL_FRAME_TICKS + NesTimebase::NTSC_SHORT_FRAME_TICKS)
                    as u128)
                * (NesTimebase::NTSC_MEAN_FRAME_RATE.0 as u128)
    );
    assert!(
        (NesTimebase::PAL_TICKS_PER_SECOND.0 as u128) * (NesTimebase::PAL_FRAME_RATE.1 as u128)
            == (NesTimebase::PAL_TICKS_PER_SECOND.1 as u128)
                * (NesTimebase::PAL_FRAME_TICKS as u128)
                * (NesTimebase::PAL_FRAME_RATE.0 as u128)
    );
    // Exact 48 kHz sample period identities:
    // (tick_num / tick_den) / 48_000 == period_num / period_den
    assert!(
        (NesTimebase::NTSC_TICKS_PER_SECOND.0 as u128)
            * (NesTimebase::NTSC_AUDIO_48K_PERIOD.1 as u128)
            == (NesTimebase::NTSC_TICKS_PER_SECOND.1 as u128)
                * 48_000u128
                * (NesTimebase::NTSC_AUDIO_48K_PERIOD.0 as u128)
    );
    assert!(
        (NesTimebase::PAL_TICKS_PER_SECOND.0 as u128)
            * (NesTimebase::PAL_AUDIO_48K_PERIOD.1 as u128)
            == (NesTimebase::PAL_TICKS_PER_SECOND.1 as u128)
                * 48_000u128
                * (NesTimebase::PAL_AUDIO_48K_PERIOD.0 as u128)
    );
};

#[cfg(test)]
mod tests {
    extern crate std;

    use std::panic::{RefUnwindSafe, catch_unwind};

    use super::*;
    use crate::{
        DomainTimebase, Epoch, GbTimebase, LynxTimebase, NeoGeoTimebase, NgcdTimebase, NgpTimebase,
        Ratio, SnesTimebase, TdoStandard, TdoTimebase, gcd,
    };

    const FOREIGN: [DomainId; 29] = [
        DomainId::Md,
        DomainId::Cd,
        DomainId::Drive,
        DomainId::Ngcd,
        DomainId::Ngp,
        DomainId::NgMvs,
        DomainId::NgAes,
        DomainId::Gb,
        DomainId::Tdo,
        DomainId::Lynx,
        DomainId::SnesMaster,
        DomainId::SnesApu,
        DomainId::Gba,
        DomainId::Jag,
        DomainId::A7800,
        DomainId::Odyssey2,
        DomainId::Gamecom,
        DomainId::Psx,
        DomainId::Cdi,
        DomainId::Saturn,
        DomainId::Dc,
        DomainId::Cd32,
        DomainId::N64,
        DomainId::Pippin,
        DomainId::Marty,
        DomainId::Arcade,
        DomainId::HyperScan,
        DomainId::Zeebo,
        DomainId::Ngage,
    ];

    const CLOCK: ClockDef = ClockDef {
        domain: DomainId::Nes,
        period: NonZeroU64::new(24).unwrap(),
        phase: 0,
        cost: Ratio::IDENTITY,
    };

    #[test]
    fn constants_and_ratios_match_adr_0029() {
        assert_eq!(DomainId::Nes as u8, 12);
        assert_eq!(NesTimebase::NTSC.profile(), NesTimingProfile::Ntsc);
        assert_eq!(NesTimebase::PAL.profile(), NesTimingProfile::Pal);
        assert_eq!(NesTimebase::DENDY.profile(), NesTimingProfile::Dendy);

        assert_eq!(
            NesTimebase::NTSC.ticks_per_second_ratio(),
            (472_500_000, 11)
        );
        assert_eq!(NesTimebase::PAL.ticks_per_second_ratio(), (53_203_425, 1));
        assert_eq!(NesTimebase::DENDY.ticks_per_second_ratio(), (53_203_425, 1));

        assert_eq!(
            (
                NesTimebase::NTSC.cpu_ticks(),
                NesTimebase::NTSC.ppu_dot_ticks(),
                NesTimebase::NTSC.apu_ticks(),
                NesTimebase::NTSC.phi2_edge(),
                NesTimebase::NTSC.m2_window(),
                NesTimebase::NTSC.full_frame_ticks(),
                NesTimebase::NTSC.short_frame_ticks(),
            ),
            (24, 8, 48, 12, Some((9, 24)), 714_736, Some(714_728))
        );
        assert_eq!(
            (
                NesTimebase::PAL.cpu_ticks(),
                NesTimebase::PAL.ppu_dot_ticks(),
                NesTimebase::PAL.apu_ticks(),
                NesTimebase::PAL.phi2_edge(),
                NesTimebase::PAL.m2_window(),
                NesTimebase::PAL.full_frame_ticks(),
                NesTimebase::PAL.short_frame_ticks(),
            ),
            (32, 10, 64, 16, Some((13, 32)), 1_063_920, None)
        );
        assert_eq!(
            (
                NesTimebase::DENDY.cpu_ticks(),
                NesTimebase::DENDY.ppu_dot_ticks(),
                NesTimebase::DENDY.apu_ticks(),
                NesTimebase::DENDY.phi2_edge(),
                NesTimebase::DENDY.m2_window(),
                NesTimebase::DENDY.full_frame_ticks(),
                NesTimebase::DENDY.short_frame_ticks(),
            ),
            (30, 10, 60, 15, None, 1_063_920, None)
        );
        for (num, den) in [
            NesTimebase::NTSC_FULL_FRAME_RATE,
            NesTimebase::NTSC_SHORT_FRAME_RATE,
            NesTimebase::NTSC_MEAN_FRAME_RATE,
            NesTimebase::PAL_FRAME_RATE,
            NesTimebase::NTSC_AUDIO_48K_PERIOD,
            NesTimebase::PAL_AUDIO_48K_PERIOD,
        ] {
            assert_eq!(gcd(num, den), 1);
        }
    }

    #[test]
    fn local_bounds_deadlines_and_alignment() {
        for grid in [NesTimebase::NTSC, NesTimebase::PAL, NesTimebase::DENDY] {
            let end = Time::nes(u64::MAX - 1);
            let horizon = Time::nes(NesTimebase::HORIZON);
            assert!(grid.is_live(Time::nes(0)));
            assert!(grid.is_live(end));
            assert!(!grid.is_live(horizon));

            assert_eq!(
                grid.reference_bounds(Time::nes(8), Time::nes(24)),
                Some((8, 24))
            );
            assert_eq!(
                grid.reference_bounds(Time::nes(8), Time::nes(8)),
                Some((8, 8))
            );
            assert_eq!(grid.reference_bounds(Time::nes(24), Time::nes(8)), None);
            assert_eq!(grid.reference_bounds(Time::nes(0), horizon), None);
            assert_eq!(grid.reference_bounds(horizon, horizon), None);

            assert_eq!(
                grid.checked_deadline(Time::nes(10), 24),
                Some(Time::nes(34))
            );
            assert_eq!(grid.checked_deadline(end, 1), None);
            assert_eq!(grid.checked_deadline(horizon, 0), None);
            assert_eq!(grid.strict_successor(Time::nes(10)), Some(Time::nes(11)));
            assert_eq!(grid.strict_successor(end), None);
            assert_eq!(grid.strict_successor(horizon), None);

            assert_eq!(grid.cmp(Time::nes(8), Time::nes(24)), Ordering::Less);
            assert_eq!(grid.cmp(Time::nes(24), Time::nes(24)), Ordering::Equal);
            assert_eq!(grid.to_ref_floor(Time::nes(19)), 19);
            assert_eq!(grid.align_up(&CLOCK, Time::nes(1)), 24);
            assert_eq!(grid.align_up(&CLOCK, Time::nes(24)), 24);
            assert_eq!(grid.align_after(&CLOCK, Time::nes(24)), 48);
            assert_eq!(grid.align_up(&CLOCK, end), u64::MAX);
            assert_eq!(grid.align_after(&CLOCK, end), u64::MAX);
        }
    }

    #[test]
    fn foreign_and_horizon_rejected_in_both_orders_across_all_timebases() {
        let local = Time::nes(24);
        let horizon = Time::nes(NesTimebase::HORIZON);
        for grid in [NesTimebase::NTSC, NesTimebase::PAL, NesTimebase::DENDY] {
            for invalid in FOREIGN
                .into_iter()
                .map(|domain| Time { domain, edge: 24 })
                .chain([horizon])
            {
                assert!(!grid.is_live(invalid));
                assert_eq!(grid.reference_bounds(local, invalid), None);
                assert_eq!(grid.reference_bounds(invalid, local), None);
                assert_eq!(grid.reference_bounds(invalid, invalid), None);
                assert_eq!(grid.checked_deadline(invalid, 1), None);
                assert_eq!(grid.strict_successor(invalid), None);
                assert!(catch_unwind(|| grid.to_ref_floor(invalid)).is_err());
                assert!(catch_unwind(|| grid.align_up(&CLOCK, invalid)).is_err());
                assert!(catch_unwind(|| grid.align_after(&CLOCK, invalid)).is_err());
                for (a, b) in [(local, invalid), (invalid, local), (invalid, invalid)] {
                    assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
                }
            }
            for domain in FOREIGN {
                let foreign_clock = ClockDef { domain, ..CLOCK };
                assert!(catch_unwind(|| grid.align_up(&foreign_clock, local)).is_err());
                assert!(catch_unwind(|| grid.align_after(&foreign_clock, local)).is_err());
            }
            let bad_phase = ClockDef {
                phase: CLOCK.period.get(),
                ..CLOCK
            };
            assert!(catch_unwind(|| grid.align_up(&bad_phase, local)).is_err());
            assert!(catch_unwind(|| grid.align_after(&bad_phase, local)).is_err());
        }

        let sega = DomainTimebase::new(Epoch::NTSC_CD);
        let tdo_ntsc = TdoTimebase::new(TdoStandard::Ntsc);
        let tdo_pal = TdoTimebase::new(TdoStandard::Pal);
        let snes = SnesTimebase::new(false, false);
        let others: [(&(dyn Timebase + RefUnwindSafe), Time); 10] = [
            (&sega, Time::md(24)),
            (&NgcdTimebase, Time::ngcd(24)),
            (&NgpTimebase, Time::ngp(24)),
            (&NeoGeoTimebase::MVS, Time::ng_mvs(24)),
            (&NeoGeoTimebase::AES, Time::ng_aes(24)),
            (&GbTimebase, Time::gb(24)),
            (&tdo_ntsc, Time::tdo(24)),
            (&tdo_pal, Time::tdo(24)),
            (&LynxTimebase, Time::lynx(24)),
            (&snes, Time::snes_master(24)),
        ];
        for (grid, other) in others {
            for (a, b) in [(other, local), (local, other), (local, local)] {
                assert!(catch_unwind(|| grid.cmp(a, b)).is_err());
            }
            assert!(catch_unwind(|| grid.to_ref_floor(local)).is_err());
            let other_clock = ClockDef {
                domain: other.domain,
                ..CLOCK
            };
            for (clock, at) in [(&CLOCK, other), (&other_clock, local), (&CLOCK, local)] {
                assert!(catch_unwind(|| grid.align_up(clock, at)).is_err());
                assert!(catch_unwind(|| grid.align_after(clock, at)).is_err());
            }
        }
    }
}
