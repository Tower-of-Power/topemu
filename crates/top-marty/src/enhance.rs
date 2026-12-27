// SPDX-License-Identifier: MPL-2.0
//! Opt-in hardware enhancements (ENH1).
//!
//! All settings default to stock console hardware (`false` / `1×`). Enabling
//! any enhancement alters guest-observable timing or capacity, binds into
//! machine and savestate identity, and disqualifies integrity claims
//! (`Hardcore`, `Ranked`, `Verify`).

use crate::clock::{CD_SECTOR, CPU, GRID_HZ, MICROSECOND};

/// Deterministic CD-ROM seek and data-read speed multiplier.
///
/// Accelerates seek, spin-up, TOC, and data-sector timing while leaving CD-DA
/// audio playback and subcode cadence at stock 1× (75 sectors/s, 44.1 kHz).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum CdSpeed {
    /// Stock 1× drive timing (75 data sectors/s).
    #[default]
    X1 = 0,
    /// 2× seek and data-read speed (150 data sectors/s).
    X2 = 1,
    /// 4× seek and data-read speed (300 data sectors/s).
    X4 = 2,
    /// 8× seek and data-read speed (600 data sectors/s).
    X8 = 3,
}

impl CdSpeed {
    /// All supported CD-ROM speed multipliers in ascending order.
    pub const ALL: [Self; 4] = [Self::X1, Self::X2, Self::X4, Self::X8];

    /// Integer speed divisor applied to seek and data-read intervals.
    #[must_use]
    pub const fn factor(self) -> u64 {
        match self {
            Self::X1 => 1,
            Self::X2 => 2,
            Self::X4 => 4,
            Self::X8 => 8,
        }
    }

    /// Whether this setting matches stock 1× hardware timing.
    #[must_use]
    pub const fn is_stock(self) -> bool {
        matches!(self, Self::X1)
    }

    /// Grid ticks per data sector at this speed.
    #[must_use]
    pub const fn sector_time(self) -> u64 {
        CD_SECTOR / self.factor()
    }

    /// Deterministically scale a seek or read interval in grid ticks.
    ///
    /// Stock `1×` returns `ticks` unchanged. Zero stays zero; positive
    /// intervals remain at least one tick.
    #[must_use]
    pub const fn scale(self, ticks: u64) -> u64 {
        if self.is_stock() || ticks == 0 {
            ticks
        } else {
            let scaled = ticks / self.factor();
            if scaled == 0 { 1 } else { scaled }
        }
    }

    /// Stable option key for configuration and session schemas.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::X1 => "1x",
            Self::X2 => "2x",
            Self::X4 => "4x",
            Self::X8 => "8x",
        }
    }

    /// Parse a stable option key (`"1x"` / `"stock"`, `"2x"`, `"4x"`, `"8x"`).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "1x" | "stock" => Some(Self::X1),
            "2x" => Some(Self::X2),
            "4x" => Some(Self::X4),
            "8x" => Some(Self::X8),
            _ => None,
        }
    }

    /// Human-readable option label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::X1 => "1× (Stock)",
            Self::X2 => "2×",
            Self::X4 => "4×",
            Self::X8 => "8×",
        }
    }
}

/// Deterministic 80386SX processor clock multiplier on the exact family grid.
///
/// Every admitted multiplier divides [`GRID_HZ`] and [`MICROSECOND`] with zero
/// remainder. Board devices (video, sound, timers, DMA, drives) remain on their
/// stock clocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum CpuClock {
    /// Stock 1× (16 MHz).
    #[default]
    X1 = 0,
    /// 5/4× (20 MHz).
    X5_4 = 1,
    /// 3/2× (24 MHz).
    X3_2 = 2,
    /// 2× (32 MHz).
    X2 = 3,
    /// 3× (48 MHz).
    X3 = 4,
    /// 4× (64 MHz).
    X4 = 5,
}

impl CpuClock {
    /// All admitted exact rational/integer processor clock multipliers.
    pub const ALL: [Self; 6] = [
        Self::X1,
        Self::X5_4,
        Self::X3_2,
        Self::X2,
        Self::X3,
        Self::X4,
    ];

    /// Exact rational `(numerator, denominator)` multiplier relative to 16 MHz.
    #[must_use]
    pub const fn ratio(self) -> (u32, u32) {
        match self {
            Self::X1 => (1, 1),
            Self::X5_4 => (5, 4),
            Self::X3_2 => (3, 2),
            Self::X2 => (2, 1),
            Self::X3 => (3, 1),
            Self::X4 => (4, 1),
        }
    }

    /// Effective processor clock frequency in hertz.
    #[must_use]
    pub const fn hertz(self) -> u32 {
        let (num, den) = self.ratio();
        16_000_000 / den * num
    }

    /// Grid ticks per processor clock cycle.
    #[must_use]
    pub const fn period(self) -> u64 {
        let (num, den) = self.ratio();
        CPU * den as u64 / num as u64
    }

    /// Whether this setting matches the stock 16 MHz 80386SX clock.
    #[must_use]
    pub const fn is_stock(self) -> bool {
        matches!(self, Self::X1)
    }

    /// Stable option key for configuration and session schemas.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::X1 => "1x",
            Self::X5_4 => "5/4",
            Self::X3_2 => "3/2",
            Self::X2 => "2x",
            Self::X3 => "3x",
            Self::X4 => "4x",
        }
    }

    /// Parse a stable option key (`"1x"` / `"stock"`, `"5/4"` / `"1.25x"`,
    /// `"3/2"` / `"1.5x"`, `"2x"`, `"3x"`, `"4x"`).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "1x" | "stock" => Some(Self::X1),
            "5/4" | "5/4x" | "1.25x" => Some(Self::X5_4),
            "3/2" | "3/2x" | "1.5x" => Some(Self::X3_2),
            "2x" => Some(Self::X2),
            "3x" => Some(Self::X3),
            "4x" => Some(Self::X4),
            _ => None,
        }
    }

    /// Human-readable option label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::X1 => "1× (16 MHz · Stock)",
            Self::X5_4 => "5/4× (20 MHz)",
            Self::X3_2 => "3/2× (24 MHz)",
            Self::X2 => "2× (32 MHz)",
            Self::X3 => "3× (48 MHz)",
            Self::X4 => "4× (64 MHz)",
        }
    }
}

/// Launch-bound opt-in hardware enhancements for an FM Towns Marty machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Enhancements {
    /// Lift the sprite-RAM-time sprite limit and contention delays so all 1024
    /// entries complete within a single field.
    pub sprite_limit_off: bool,
    /// CD-ROM seek and data-read speed multiplier (CD-DA remains stock 1×).
    pub cd_speed: CdSpeed,
    /// 80386SX processor clock multiplier (board devices remain stock).
    pub cpu_clock: CpuClock,
}

impl Enhancements {
    /// Stock hardware configuration (`false`, `1×` CD, `1×` CPU).
    pub const STOCK: Self = Self {
        sprite_limit_off: false,
        cd_speed: CdSpeed::X1,
        cpu_clock: CpuClock::X1,
    };

    /// Whether every enhancement is at its stock hardware default.
    #[must_use]
    pub const fn is_stock(self) -> bool {
        !self.sprite_limit_off && self.cd_speed.is_stock() && self.cpu_clock.is_stock()
    }

    /// Canonical three-byte identity encoding bound into machine fingerprints
    /// and state file headers whenever any enhancement is active.
    #[must_use]
    pub const fn identity_bytes(self) -> [u8; 3] {
        [
            self.sprite_limit_off as u8,
            self.cd_speed as u8,
            self.cpu_clock as u8,
        ]
    }
}

const _: () = {
    let mut i = 0;
    while i < CdSpeed::ALL.len() {
        let speed = CdSpeed::ALL[i];
        assert!(CD_SECTOR % speed.factor() == 0);
        i += 1;
    }
    let mut j = 0;
    while j < CpuClock::ALL.len() {
        let clock = CpuClock::ALL[j];
        let period = clock.period();
        assert!(period * clock.hertz() as u64 == GRID_HZ);
        assert!(MICROSECOND % period == 0);
        assert!(MICROSECOND / period >= 16);
        j += 1;
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_enhancements_are_stock() {
        assert_eq!(Enhancements::default(), Enhancements::STOCK);
        assert!(Enhancements::STOCK.is_stock());
        assert_eq!(Enhancements::STOCK.identity_bytes(), [0, 0, 0]);
        assert_eq!(CdSpeed::default(), CdSpeed::X1);
        assert_eq!(CpuClock::default(), CpuClock::X1);
        assert_eq!(CpuClock::X1.period(), CPU);
        assert_eq!(CdSpeed::X1.sector_time(), CD_SECTOR);
    }

    #[test]
    fn all_multipliers_round_trip_keys_and_divide_the_grid_exactly() {
        for speed in CdSpeed::ALL {
            assert_eq!(CdSpeed::from_key(speed.key()), Some(speed));
            assert_eq!(speed.sector_time() * speed.factor(), CD_SECTOR);
            assert_eq!(speed.scale(0), 0);
            assert_eq!(speed.scale(1), 1);
            assert_eq!(speed.is_stock(), speed == CdSpeed::X1);
        }
        assert_eq!(CdSpeed::from_key("stock"), Some(CdSpeed::X1));
        assert_eq!(CdSpeed::from_key("3x"), None);

        for clock in CpuClock::ALL {
            assert_eq!(CpuClock::from_key(clock.key()), Some(clock));
            assert_eq!(clock.period() * u64::from(clock.hertz()), GRID_HZ);
            assert_eq!(MICROSECOND % clock.period(), 0);
            assert_eq!(clock.is_stock(), clock == CpuClock::X1);
        }
        assert_eq!(CpuClock::from_key("stock"), Some(CpuClock::X1));
        assert_eq!(CpuClock::from_key("1.25x"), Some(CpuClock::X5_4));
        assert_eq!(CpuClock::from_key("1.5x"), Some(CpuClock::X3_2));
        assert_eq!(CpuClock::from_key("5x"), None);
    }

    #[test]
    fn every_enhancement_combination_has_a_distinct_identity_encoding() {
        let mut seen = alloc::vec::Vec::new();
        for sprite_limit_off in [false, true] {
            for cd_speed in CdSpeed::ALL {
                for cpu_clock in CpuClock::ALL {
                    let config = Enhancements {
                        sprite_limit_off,
                        cd_speed,
                        cpu_clock,
                    };
                    let bytes = config.identity_bytes();
                    assert!(!seen.contains(&bytes));
                    seen.push(bytes);
                    assert_eq!(config.is_stock(), bytes == [0, 0, 0]);
                }
            }
        }
        assert_eq!(seen.len(), 2 * CdSpeed::ALL.len() * CpuClock::ALL.len());
    }
}
