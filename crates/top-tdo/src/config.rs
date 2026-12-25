// SPDX-License-Identifier: MPL-2.0
//! 3DO console profiles, firmware admission, and clock configuration (ADR-0026).

use alloc::{boxed::Box, vec};
use core::fmt;
use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use top_clio::{ClioRevision, ClioStandard};
use top_madam::{CelTimingPolicy, MadamRevision};
use top_state::StateError;
use top_time::{Ratio, TdoStandard, TdoTimebase};

/// Default deterministic power-on seed matching the 3DO reference profile
/// (`board.rs` provenance baseline, `opera_random_seed = 0x0000_0001`).
pub const DEFAULT_SEED: u64 = 1;

/// Canonical consumer 3DO ROM bank size in bytes (1 MiB).
pub const ROM_LEN: usize = 1_048_576;

/// Trimmed raw byte length of the catalogued `panafz1-kanji.bin` alias
/// (`0x000E_3F04`), normalized via trailing `0xFF` padding to 1 MiB.
pub const KANJI_TRIMMED_LEN: usize = 933_636;

const SHA1_FZ1_USA: &str = "34bf189111295f74d7b7dfc1f304d98b8d36325a";
const SHA1_FZ1_JAPAN: &str = "ec7ec62d60ec0459a14ed56ebc66761ef3c80efc";
const SHA1_FZ10_USA: &str = "3c912300775d1ad730dc35757e279c274c0acaad";
const SHA1_FZ10_EUROPE_ANVIL: &str = "a900371f0cdcdc03f79557f11d406fd71251a5fd";
const SHA1_GOLDSTAR_USA: &str = "c4a2e5336f77fb5f743de1eea2cda43675ee2de7";
const SHA1_SANYO_TRY_JAPAN: &str = "b01c53da256dde43ffec4ad3fc3adfa8d635e943";

const SHA1_FZ1_JAPAN_NORSA: &str = "a417587ae3b0b8ef00c830920c21af8bee88e419";
const SHA1_FZ10_USA_NORSA: &str = "f05e642322c03694f06a809c0b90fc27ac73c002";
const SHA1_FZ10_EUROPE_ANVIL_NORSA: &str = "2765c7b4557cc838b32567d2428d088980295159";

const SHA1_K1_FULL: &str = "884515605ee243577ab20767ef8c1a7368e4e407";
const SHA1_K1_TRIMMED: &str = "acd39a8fee1b9d2950d5ab447846c11fb31af63e";
const SHA1_K2_ANVIL: &str = "2e857b957803d0331fd229328df01f3ffab69eee";

/// 3DO system ASIC generation paired with a [`TdoProfile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TdoAsic {
    /// Discrete Green MADAM + Green CLIO (`FZ-1`, early `FZ-10`, `GoldStar` GDO-101M).
    DiscreteGreen = 0,
    /// Discrete Preen MADAM + Preen CLIO (Sanyo TRY IMP-21J).
    DiscretePreen = 1,
    /// Integrated Anvil ASIC (late Panasonic `FZ-10E` / `FZ-10JA`).
    Anvil = 2,
}

impl TdoAsic {
    /// Matching MADAM silicon revision.
    #[must_use]
    pub const fn madam_revision(self) -> MadamRevision {
        match self {
            Self::DiscreteGreen => MadamRevision::Green,
            Self::DiscretePreen => MadamRevision::Preen,
            Self::Anvil => MadamRevision::Anvil,
        }
    }

    /// Matching CLIO silicon revision.
    #[must_use]
    pub const fn clio_revision(self) -> ClioRevision {
        match self {
            Self::DiscreteGreen => ClioRevision::Green,
            Self::DiscretePreen => ClioRevision::Preen,
            Self::Anvil => ClioRevision::Anvil,
        }
    }

    /// Returns `true` for integrated Anvil silicon.
    #[must_use]
    pub const fn is_anvil(self) -> bool {
        matches!(self, Self::Anvil)
    }
}

/// All eight ADR-0026 consumer 3DO console rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TdoProfile {
    /// Panasonic FZ-1 (USA, NTSC, discrete Green). Default retail profile.
    #[default]
    Fz1Usa = 0,
    /// Panasonic FZ-1J (Japan, NTSC, discrete Green, requires Kanji K1).
    Fz1Japan = 1,
    /// Panasonic FZ-1E (Europe, PAL, discrete Green; unqualified stock row).
    Fz1Europe = 2,
    /// Panasonic FZ-10 early (USA, NTSC, discrete Green).
    Fz10UsaEarly = 3,
    /// Panasonic FZ-10E (Europe, PAL, integrated Anvil).
    Fz10EuropeAnvil = 4,
    /// Panasonic FZ-10JA (Japan, NTSC, integrated Anvil; unqualified stock ROM1).
    Fz10JapanAnvil = 5,
    /// `GoldStar` GDO-101M (USA, NTSC, discrete Green).
    GoldStarGdo101mUsa = 6,
    /// Sanyo TRY IMP-21J (Japan, NTSC, discrete Preen, provisional Kanji K1).
    SanyoTryJapan = 7,
}

impl TdoProfile {
    /// Video standard used by `TdoTimebase`.
    #[must_use]
    pub const fn standard(self) -> TdoStandard {
        match self {
            Self::Fz1Europe | Self::Fz10EuropeAnvil => TdoStandard::Pal,
            Self::Fz1Usa
            | Self::Fz1Japan
            | Self::Fz10UsaEarly
            | Self::Fz10JapanAnvil
            | Self::GoldStarGdo101mUsa
            | Self::SanyoTryJapan => TdoStandard::Ntsc,
        }
    }

    /// Matching CLIO video standard strap.
    #[must_use]
    pub const fn clio_standard(self) -> ClioStandard {
        match self.standard() {
            TdoStandard::Ntsc => ClioStandard::Ntsc,
            TdoStandard::Pal => ClioStandard::Pal,
        }
    }

    /// Chipset pairing for this console row.
    #[must_use]
    pub const fn asic(self) -> TdoAsic {
        match self {
            Self::Fz1Usa
            | Self::Fz1Japan
            | Self::Fz1Europe
            | Self::Fz10UsaEarly
            | Self::GoldStarGdo101mUsa => TdoAsic::DiscreteGreen,
            Self::SanyoTryJapan => TdoAsic::DiscretePreen,
            Self::Fz10EuropeAnvil | Self::Fz10JapanAnvil => TdoAsic::Anvil,
        }
    }

    /// Whether this Japanese console row requires a Kanji ROM2 bank.
    #[must_use]
    pub const fn requires_rom2(self) -> bool {
        matches!(
            self,
            Self::Fz1Japan | Self::Fz10JapanAnvil | Self::SanyoTryJapan
        )
    }

    /// Verified pool stock ROM1 SHA-1, or `None` for unqualified rows.
    #[must_use]
    pub const fn stock_rom1_sha1(self) -> Option<&'static str> {
        match self {
            Self::Fz1Usa => Some(SHA1_FZ1_USA),
            Self::Fz1Japan => Some(SHA1_FZ1_JAPAN),
            Self::Fz10UsaEarly => Some(SHA1_FZ10_USA),
            Self::Fz10EuropeAnvil => Some(SHA1_FZ10_EUROPE_ANVIL),
            Self::GoldStarGdo101mUsa => Some(SHA1_GOLDSTAR_USA),
            Self::SanyoTryJapan => Some(SHA1_SANYO_TRY_JAPAN),
            Self::Fz1Europe | Self::Fz10JapanAnvil => None,
        }
    }

    /// Catalogued `-norsa` ROM1 SHA-1 for explicit opt-in, if one exists.
    #[must_use]
    pub const fn norsa_rom1_sha1(self) -> Option<&'static str> {
        match self {
            Self::Fz1Japan => Some(SHA1_FZ1_JAPAN_NORSA),
            Self::Fz10UsaEarly => Some(SHA1_FZ10_USA_NORSA),
            Self::Fz10EuropeAnvil => Some(SHA1_FZ10_EUROPE_ANVIL_NORSA),
            Self::Fz1Usa
            | Self::Fz1Europe
            | Self::Fz10JapanAnvil
            | Self::GoldStarGdo101mUsa
            | Self::SanyoTryJapan => None,
        }
    }
}

/// Provenance class carried in machine and savestate identity (ADR-0026).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TdoFirmwareClass {
    /// Official unmodified retail BIOS / Kanji ROM.
    Stock = 0,
    /// Explicit opt-in `-norsa` patched retail BIOS (ineligible for stock claims).
    PatchedNoRsa = 1,
    /// Open or synthetic test firmware (separate non-stock machine identity).
    OpenFirmware = 2,
    /// The project's own open boot ROM, built from `firmware/tdo-open` and
    /// bound to [`crate::open_rom::SHA256`]. It loads media without a signature
    /// check, so it is a class of its own and never stands for stock firmware,
    /// for a test fixture or for a user file.
    TopEmuOpenRom = 3,
}

/// Typed validation error for [`TdoClockMultiplier`] construction (ADR-0026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoClockMultiplierError {
    /// Zero numerator or denominator is not a valid rational multiplier.
    InvalidRatio,
    /// Underclocks (`< 1×`, including `0.5×–0.9×`) are excluded by ADR-0026 policy.
    UnderclockNotAdmitted { num: u32, den: u32 },
    /// Multiplier exceeds the ADR-0026 `4×` upper bound.
    ExceedsMaximum { num: u32, den: u32 },
    /// Multiplier does not lie in the ADR-0026 admitted integer-grid set (e.g. `11/10`).
    UnsupportedRatio { num: u32, den: u32 },
    /// Option key string is not recognized as a numeric or rational multiplier.
    UnknownKey,
}

impl fmt::Display for TdoClockMultiplierError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidRatio => f.write_str("3DO ARM clock ratio requires non-zero parts"),
            Self::UnderclockNotAdmitted { num, den } => {
                write!(
                    f,
                    "3DO ARM underclock {num}/{den}× is excluded by ADR-0026 policy"
                )
            }
            Self::ExceedsMaximum { num, den } => {
                write!(f, "3DO ARM clock {num}/{den}× exceeds the ADR-0026 4× cap")
            }
            Self::UnsupportedRatio { num, den } => {
                write!(
                    f,
                    "3DO ARM clock {num}/{den}× is outside the ADR-0026 admitted grid set"
                )
            }
            Self::UnknownKey => f.write_str("unrecognized 3DO ARM clock option key"),
        }
    }
}

impl core::error::Error for TdoClockMultiplierError {}

const fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let rem = a % b;
        a = b;
        b = rem;
    }
    a
}

/// Admitted exact rational ARM60 + bus clock multipliers (ADR-0026 table).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TdoClockMultiplier {
    /// Stock 1× (12.5 MHz ARM60 / 25 MHz B-clock).
    #[default]
    X1 = 0,
    /// 6/5× overclock (machine-altering).
    X6_5 = 1,
    /// 3/2× overclock (machine-altering).
    X3_2 = 2,
    /// 8/5× overclock (machine-altering).
    X8_5 = 3,
    /// 9/5× overclock (machine-altering).
    X9_5 = 4,
    /// 2× overclock (machine-altering).
    X2 = 5,
    /// 3× overclock (machine-altering).
    X3 = 6,
    /// 4× overclock (machine-altering).
    X4 = 7,
}

impl TdoClockMultiplier {
    /// All eight ADR-0026 admitted ARM60 clock multipliers in ascending order.
    pub const ALL: [Self; 8] = [
        Self::X1,
        Self::X6_5,
        Self::X3_2,
        Self::X8_5,
        Self::X9_5,
        Self::X2,
        Self::X3,
        Self::X4,
    ];

    /// Validates an arbitrary rational `(num, den)` against the ADR-0026 admitted
    /// multiplier set (`1×`, `6/5`, `3/2`, `8/5`, `9/5`, `2×`, `3×`, `4×`).
    ///
    /// # Errors
    /// Rejects zero parts, underclocks (`0.5×–0.9×`), ratios above `4×`, and
    /// non-admitted grid ratios such as `11/10`.
    pub const fn try_from_parts(num: u32, den: u32) -> Result<Self, TdoClockMultiplierError> {
        if num == 0 || den == 0 {
            return Err(TdoClockMultiplierError::InvalidRatio);
        }
        let divisor = gcd_u32(num, den);
        let p = num / divisor;
        let q = den / divisor;
        match (p, q) {
            (1, 1) => Ok(Self::X1),
            (6, 5) => Ok(Self::X6_5),
            (3, 2) => Ok(Self::X3_2),
            (8, 5) => Ok(Self::X8_5),
            (9, 5) => Ok(Self::X9_5),
            (2, 1) => Ok(Self::X2),
            (3, 1) => Ok(Self::X3),
            (4, 1) => Ok(Self::X4),
            _ if p < q => Err(TdoClockMultiplierError::UnderclockNotAdmitted { num: p, den: q }),
            _ if p / q > 4 || (p / q == 4 && p % q != 0) => {
                Err(TdoClockMultiplierError::ExceedsMaximum { num: p, den: q })
            }
            _ => Err(TdoClockMultiplierError::UnsupportedRatio { num: p, den: q }),
        }
    }

    /// Validates a [`Ratio`] against the ADR-0026 admitted multiplier set.
    ///
    /// # Errors
    /// Rejects underclocks, out-of-range ratios, and non-admitted ratios such as `11/10`.
    pub fn try_from_ratio(ratio: Ratio) -> Result<Self, TdoClockMultiplierError> {
        let (p, q) = ratio.parts();
        Self::try_from_parts(u32::from(p), u32::from(q))
    }

    /// Parses a stable option key or rational/decimal string (e.g. `"1x"`, `"6/5"`,
    /// `"1.5x"`, `"2x"`). Also accepts `"stock"` as an alias for [`Self::X1`].
    ///
    /// # Errors
    /// Returns a typed [`TdoClockMultiplierError`] for unrecognized strings,
    /// underclocks (`"0.5x"`–`"0.9x"`), `"11/10"` / `"1.1x"`, or ratios above `4×`.
    pub fn from_key(key: &str) -> Result<Self, TdoClockMultiplierError> {
        if key == "stock" {
            return Ok(Self::X1);
        }
        let trimmed = key.strip_suffix(['x', 'X']).unwrap_or(key);
        if let Some((lhs, rhs)) = trimmed.split_once('/') {
            let num = lhs
                .parse::<u32>()
                .map_err(|_| TdoClockMultiplierError::UnknownKey)?;
            let den = rhs
                .parse::<u32>()
                .map_err(|_| TdoClockMultiplierError::UnknownKey)?;
            return Self::try_from_parts(num, den);
        }
        if let Some((whole_str, frac_str)) = trimmed.split_once('.') {
            if frac_str.is_empty()
                || frac_str.len() > 4
                || !frac_str.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(TdoClockMultiplierError::UnknownKey);
            }
            let whole = whole_str
                .parse::<u32>()
                .map_err(|_| TdoClockMultiplierError::UnknownKey)?;
            let frac = frac_str
                .parse::<u32>()
                .map_err(|_| TdoClockMultiplierError::UnknownKey)?;
            let exp =
                u32::try_from(frac_str.len()).map_err(|_| TdoClockMultiplierError::UnknownKey)?;
            let scale = 10u32.pow(exp);
            let num = whole
                .checked_mul(scale)
                .and_then(|v| v.checked_add(frac))
                .ok_or(TdoClockMultiplierError::UnknownKey)?;
            return Self::try_from_parts(num, scale);
        }
        let num = trimmed
            .parse::<u32>()
            .map_err(|_| TdoClockMultiplierError::UnknownKey)?;
        Self::try_from_parts(num, 1)
    }

    /// Stable option key for settings persistence and session schemas.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::X1 => "1x",
            Self::X6_5 => "6/5",
            Self::X3_2 => "3/2",
            Self::X8_5 => "8/5",
            Self::X9_5 => "9/5",
            Self::X2 => "2x",
            Self::X3 => "3x",
            Self::X4 => "4x",
        }
    }

    /// Human-readable label naming both the multiplier and ARM60 clock rate.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::X1 => "1× (12.5 MHz · Stock)",
            Self::X6_5 => "6/5× (15.0 MHz)",
            Self::X3_2 => "3/2× (18.75 MHz)",
            Self::X8_5 => "8/5× (20.0 MHz)",
            Self::X9_5 => "9/5× (22.5 MHz)",
            Self::X2 => "2× (25.0 MHz)",
            Self::X3 => "3× (37.5 MHz)",
            Self::X4 => "4× (50.0 MHz)",
        }
    }

    /// Returns `true` when this multiplier alters ARM60/bus timing above stock 1×.
    #[must_use]
    pub const fn is_overclock(self) -> bool {
        !matches!(self, Self::X1)
    }

    /// Exact rational `(p, q)` multiplier for [`TdoTimebase::arm_bus_periods`].
    ///
    /// # Panics
    /// Never panics because every admitted ratio has non-zero numerator and
    /// denominator.
    #[must_use]
    pub const fn ratio(self) -> Ratio {
        let (p, q) = match self {
            Self::X1 => (1, 1),
            Self::X6_5 => (6, 5),
            Self::X3_2 => (3, 2),
            Self::X8_5 => (8, 5),
            Self::X9_5 => (9, 5),
            Self::X2 => (2, 1),
            Self::X3 => (3, 1),
            Self::X4 => (4, 1),
        };
        Ratio::new(p, q).expect("admitted 3DO clock ratio")
    }

    /// Unstretched ARM60 and MADAM/CLIO B-clock periods in `TdoTimebase` ticks.
    ///
    /// # Panics
    /// Never panics because every variant is in the ADR-0026 admitted set.
    #[must_use]
    pub fn arm_bus_periods(self, timebase: TdoTimebase) -> (u32, u32) {
        timebase
            .arm_bus_periods(self.ratio())
            .expect("admitted 3DO clock multiplier")
    }
}

/// Emulated CD-ROM data sector production speed (ADR-0026, ADR-0005, ADR-0016 precedent).
///
/// Accelerates data-track sector production only. MSF/TOC addresses remain in
/// 75-frame Red Book units and CD-DA audio playback/reads always keep the
/// native 1× (75 sectors/s) cadence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum TdoCdSpeed {
    /// Native retail drive timing (2× ceiling = 150 sectors/s; honors guest 1× = 75 sectors/s).
    #[default]
    Native = 0,
    /// Flow-controlled 4× data rate (2× native ceiling = 300 sectors/s).
    Fast4x = 1,
    /// Flow-controlled 8× data rate (4× native ceiling = 600 sectors/s).
    Fast8x = 2,
    /// Flow-controlled 16× data rate (8× native ceiling = 1,200 sectors/s).
    Fast16x = 3,
    /// Flow-controlled maximum data production rate bounded by 32 KiB buffer/DMA handoffs.
    Max = 4,
}

impl TdoCdSpeed {
    /// All defined CD-ROM data speed policies in ascending order.
    pub const ALL: [Self; 5] = [
        Self::Native,
        Self::Fast4x,
        Self::Fast8x,
        Self::Fast16x,
        Self::Max,
    ];

    /// Above-native flow-controlled Fast CD options.
    pub const FLOW_CONTROLLED: [Self; 4] = [Self::Fast4x, Self::Fast8x, Self::Fast16x, Self::Max];

    /// Returns `true` when data production exceeds the native 2× ceiling.
    #[must_use]
    pub const fn is_enhanced(self) -> bool {
        !matches!(self, Self::Native)
    }

    /// Returns `true` when flow-controlled above-native delivery is active.
    #[must_use]
    pub const fn flow_controlled(self) -> bool {
        !matches!(self, Self::Native)
    }

    /// Stable option key for settings persistence and session schemas.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Fast4x => "4x",
            Self::Fast8x => "8x",
            Self::Fast16x => "16x",
            Self::Max => "max",
        }
    }

    /// Parses a stable CD speed option key. Also accepts `"2x"` (native 3DO CD
    /// speed, distinct from ARM `"2x"`) as an alias for [`Self::Native`], and
    /// `"fast4x"`, `"fast8x"`, and `"fast16x"` for the accelerated speeds.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "native" | "2x" => Some(Self::Native),
            "4x" | "fast4x" => Some(Self::Fast4x),
            "8x" | "fast8x" => Some(Self::Fast8x),
            "16x" | "fast16x" => Some(Self::Fast16x),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    /// Human-readable label describing the data sector cadence.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Native => "Native (2× · 150 sectors/s)",
            Self::Fast4x => "4× (Fast · 300 sectors/s)",
            Self::Fast8x => "8× (Fast · 600 sectors/s)",
            Self::Fast16x => "16× (Fast · 1,200 sectors/s)",
            Self::Max => "As fast as possible (Fast)",
        }
    }

    /// Exact integer data-sector production period in `TdoTimebase` ticks.
    ///
    /// Both `sector_150()` (`1_764_000_000` NTSC / `104_076_000_000` PAL) and
    /// `sector_75()` are exact multiples of `256`, keeping every Fast CD period
    /// exact on both timebase grids and independent of ARM60 overclock.
    #[must_use]
    pub const fn data_sector_period(self, double_speed: bool, timebase: TdoTimebase) -> u64 {
        let native = if double_speed {
            timebase.sector_150()
        } else {
            timebase.sector_75()
        };
        match self {
            Self::Native => native,
            Self::Fast4x => native / 2,
            Self::Fast8x => native / 4,
            Self::Fast16x => native / 8,
            Self::Max => native / 256,
        }
    }
}

/// Per-board / firmware CD speed qualification record (ADR-0026, `U-1060`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoCdSpeedQualification {
    /// Console row this ceiling applies to.
    pub profile: TdoProfile,
    /// Highest admitted flow-controlled data speed for this console row.
    pub ceiling: TdoCdSpeed,
    /// Admitted speeds in ascending order (always begins with `TdoCdSpeed::Native`).
    pub qualified: &'static [TdoCdSpeed],
    /// Explicit reason when speeds above `ceiling` (or all Fast rates) are refused.
    pub restriction_reason: Option<&'static str>,
}

impl TdoCdSpeedQualification {
    /// Returns `true` if `speed` does not exceed the qualified ceiling.
    #[must_use]
    pub const fn admits(self, speed: TdoCdSpeed) -> bool {
        (speed as u8) <= (self.ceiling as u8)
    }

    /// Returns the explicit native-only explanation when no Fast CD rate is qualified.
    #[must_use]
    pub const fn native_only_reason(self) -> Option<&'static str> {
        if matches!(self.ceiling, TdoCdSpeed::Native) {
            self.restriction_reason
        } else {
            None
        }
    }
}

const QUALIFIED_NATIVE_ONLY: [TdoCdSpeed; 1] = [TdoCdSpeed::Native];
const QUALIFIED_UP_TO_8X: [TdoCdSpeed; 3] =
    [TdoCdSpeed::Native, TdoCdSpeed::Fast4x, TdoCdSpeed::Fast8x];

const REASON_GOLDSTAR_8X_CEILING: &str =
    "GoldStar GDO-101M is qualified up to 8× flow-controlled Fast CD (U-1060/U-1061).";
const REASON_SANYO_NATIVE_ONLY: &str = "Sanyo TRY IMP-21J uses a provisional drive profile; above-native CD speeds await qualification (U-1060/U-1061).";
const REASON_ANVIL_NATIVE_ONLY: &str = "Anvil boards use provisional LCCD drive timing; above-native CD speeds await qualification (U-1060/U-1061).";
const REASON_FZ1E_NATIVE_ONLY: &str =
    "Panasonic FZ-1E has no qualified stock ROM1; above-native CD speeds are unavailable (U-1060).";

/// Resolves the per-board/BIOS qualified flow-controlled Fast CD ceiling (ADR-0026, `U-1060`).
///
/// `firmware_class` is currently reserved and ignored pending per-ROM qualification (`U-1060`).
#[must_use]
pub const fn tdo_cd_speed_qualification(
    profile: TdoProfile,
    firmware_class: TdoFirmwareClass,
) -> TdoCdSpeedQualification {
    let _ = firmware_class;
    match profile {
        TdoProfile::Fz1Usa | TdoProfile::Fz1Japan | TdoProfile::Fz10UsaEarly => {
            TdoCdSpeedQualification {
                profile,
                ceiling: TdoCdSpeed::Max,
                qualified: &TdoCdSpeed::ALL,
                restriction_reason: None,
            }
        }
        TdoProfile::GoldStarGdo101mUsa => TdoCdSpeedQualification {
            profile,
            ceiling: TdoCdSpeed::Fast8x,
            qualified: &QUALIFIED_UP_TO_8X,
            restriction_reason: Some(REASON_GOLDSTAR_8X_CEILING),
        },
        TdoProfile::SanyoTryJapan => TdoCdSpeedQualification {
            profile,
            ceiling: TdoCdSpeed::Native,
            qualified: &QUALIFIED_NATIVE_ONLY,
            restriction_reason: Some(REASON_SANYO_NATIVE_ONLY),
        },
        TdoProfile::Fz10EuropeAnvil | TdoProfile::Fz10JapanAnvil => TdoCdSpeedQualification {
            profile,
            ceiling: TdoCdSpeed::Native,
            qualified: &QUALIFIED_NATIVE_ONLY,
            restriction_reason: Some(REASON_ANVIL_NATIVE_ONLY),
        },
        TdoProfile::Fz1Europe => TdoCdSpeedQualification {
            profile,
            ceiling: TdoCdSpeed::Native,
            qualified: &QUALIFIED_NATIVE_ONLY,
            restriction_reason: Some(REASON_FZ1E_NATIVE_ONLY),
        },
    }
}

/// Qualified CD-ROM speeds in ascending order for `(profile, firmware_class)`.
#[must_use]
pub const fn qualified_tdo_cd_speeds(
    profile: TdoProfile,
    firmware_class: TdoFirmwareClass,
) -> &'static [TdoCdSpeed] {
    tdo_cd_speed_qualification(profile, firmware_class).qualified
}

/// Explicit native-only reason when `(profile, firmware_class)` admits `Native` alone.
#[must_use]
pub const fn tdo_cd_speed_native_only_reason(
    profile: TdoProfile,
    firmware_class: TdoFirmwareClass,
) -> Option<&'static str> {
    tdo_cd_speed_qualification(profile, firmware_class).native_only_reason()
}

/// Validates that `speed` is within the qualified ceiling for `(profile, firmware_class)`.
///
/// # Errors
/// Returns [`TdoBootError::UnsupportedCdSpeed`] when `speed` exceeds the row's ceiling.
pub const fn validate_tdo_cd_speed(
    profile: TdoProfile,
    firmware_class: TdoFirmwareClass,
    speed: TdoCdSpeed,
) -> Result<(), TdoBootError> {
    let qual = tdo_cd_speed_qualification(profile, firmware_class);
    if qual.admits(speed) {
        Ok(())
    } else {
        let reason = match qual.restriction_reason {
            Some(text) => text,
            None => "Requested CD speed exceeds the board's qualified ceiling (U-1060).",
        };
        Err(TdoBootError::UnsupportedCdSpeed {
            profile,
            requested: speed,
            ceiling: qual.ceiling,
            reason,
        })
    }
}

/// MADAM CEL engine timing policy exposed as a construction-bound 3DO option (ADR-0026, `U-1033`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TdoCelSpeed {
    /// Stock per-CCB, per-packet, per-pixel, and PIXC RMW hardware timing.
    #[default]
    Exact = 0,
    /// Machine-altering fast-CEL policy with reduced setup, pipeline, and write latency.
    Fast = 1,
}

impl TdoCelSpeed {
    /// Both CEL timing policies in option-schema order (`Exact`, `Fast`).
    pub const ALL: [Self; 2] = [Self::Exact, Self::Fast];

    /// Returns `true` when the machine-altering fast-CEL policy is active.
    #[must_use]
    pub const fn is_fast(self) -> bool {
        matches!(self, Self::Fast)
    }

    /// Matching `top-madam` CEL timing policy.
    #[must_use]
    pub const fn madam_policy(self) -> CelTimingPolicy {
        match self {
            Self::Exact => CelTimingPolicy::Exact,
            Self::Fast => CelTimingPolicy::Fast,
        }
    }

    /// Stable option key for settings persistence and session schemas.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Fast => "fast",
        }
    }

    /// Parses a stable CEL speed option key. Also accepts `"stock"` as an alias
    /// for [`Self::Exact`].
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "exact" | "stock" => Some(Self::Exact),
            "fast" => Some(Self::Fast),
            _ => None,
        }
    }

    /// Human-readable option label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Exact => "Exact (Stock)",
            Self::Fast => "Fast (Reduced latency)",
        }
    }
}

/// Scheduling policy of a 3DO machine, fixed at power-on (ADR-0026).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TdoExecutionProfile {
    /// Services every device deadline at its own tick.
    #[default]
    Exact = 0,
    /// Services devices once per turn of 64 bus ticks and before each ARM60
    /// access outside memory.
    Play = 1,
}

impl TdoExecutionProfile {
    /// Stable key for reports and session schemas.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Play => "play",
        }
    }
}

/// Construction-bound 3DO machine configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoConfig {
    /// Console model, region, video standard, and ASIC pairing.
    pub profile: TdoProfile,
    /// ARM60 + MADAM/CLIO B-clock multiplier (defaults to stock 1×).
    pub multiplier: TdoClockMultiplier,
    /// Emulated CD-ROM data sector production speed (defaults to Native 2× ceiling).
    pub cd_speed: TdoCdSpeed,
    /// MADAM CEL engine timing policy (defaults to Exact hardware timing).
    pub cel_speed: TdoCelSpeed,
    /// Durable power-on seed bound into machine identity.
    pub seed: u64,
    /// Device scheduling policy (defaults to Exact).
    pub execution: TdoExecutionProfile,
}

impl TdoConfig {
    /// Stock 1× configuration for `profile` with Native CD, Exact CEL, and the
    /// default deterministic seed.
    #[must_use]
    pub const fn stock(profile: TdoProfile) -> Self {
        Self {
            profile,
            multiplier: TdoClockMultiplier::X1,
            cd_speed: TdoCdSpeed::Native,
            cel_speed: TdoCelSpeed::Exact,
            seed: DEFAULT_SEED,
            execution: TdoExecutionProfile::Exact,
        }
    }

    /// Returns a copy with an ADR-0026 range-checked ARM60 clock multiplier.
    ///
    /// # Errors
    /// Propagates [`TdoClockMultiplierError`] for underclocks, `11/10`, or
    /// out-of-range ratios.
    pub fn with_multiplier_ratio(mut self, ratio: Ratio) -> Result<Self, TdoClockMultiplierError> {
        self.multiplier = TdoClockMultiplier::try_from_ratio(ratio)?;
        Ok(self)
    }

    /// Returns a copy with `cd_speed` selected.
    #[must_use]
    pub const fn with_cd_speed(mut self, cd_speed: TdoCdSpeed) -> Self {
        self.cd_speed = cd_speed;
        self
    }

    /// Returns a copy with `cel_speed` selected.
    #[must_use]
    pub const fn with_cel_speed(mut self, cel_speed: TdoCelSpeed) -> Self {
        self.cel_speed = cel_speed;
        self
    }

    /// Returns a copy with `execution` selected.
    #[must_use]
    pub const fn with_execution(mut self, execution: TdoExecutionProfile) -> Self {
        self.execution = execution;
        self
    }

    /// Validates construction-bound options against the console profile and firmware class.
    ///
    /// # Errors
    /// Rejects a CD speed above the profile's qualified ceiling with
    /// [`TdoBootError::UnsupportedCdSpeed`].
    pub const fn validate(self, firmware_class: TdoFirmwareClass) -> Result<(), TdoBootError> {
        validate_tdo_cd_speed(self.profile, firmware_class, self.cd_speed)
    }
}

impl Default for TdoConfig {
    fn default() -> Self {
        Self::stock(TdoProfile::Fz1Usa)
    }
}

/// Boot and firmware admission diagnostics for `System<Tdo>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoBootError {
    /// Profile has no verified stock ROM1 in the qualified catalogue.
    UnqualifiedProfile(TdoProfile),
    /// Profile has no catalogued `-norsa` ROM1 image.
    NoRsaUnsupported(TdoProfile),
    /// Japanese profile requires a Kanji ROM2 bank.
    MissingRom2(TdoProfile),
    /// Non-Japanese profile does not accept a Kanji ROM2 bank.
    UnexpectedRom2(TdoProfile),
    /// ROM1 byte length is not 1 MiB (`1_048_576`).
    Rom1Length(usize),
    /// ROM2 byte length is invalid for the selected profile.
    Rom2Length(usize),
    /// ROM1 SHA-1 digest did not match the selected profile and class.
    Rom1DigestMismatch,
    /// ROM2 SHA-1 digest did not match the selected profile's Kanji bank.
    Rom2DigestMismatch,
    /// Requested CD speed exceeds the profile/firmware qualified ceiling.
    UnsupportedCdSpeed {
        profile: TdoProfile,
        requested: TdoCdSpeed,
        ceiling: TdoCdSpeed,
        reason: &'static str,
    },
    /// Underlying `top-state` container validation error.
    State(StateError),
}

impl fmt::Display for TdoBootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnqualifiedProfile(profile) => {
                write!(f, "3DO profile {profile:?} has no qualified stock ROM1")
            }
            Self::NoRsaUnsupported(profile) => {
                write!(f, "3DO profile {profile:?} has no catalogued -norsa ROM1")
            }
            Self::MissingRom2(profile) => {
                write!(f, "3DO profile {profile:?} requires a Kanji ROM2 image")
            }
            Self::UnexpectedRom2(profile) => {
                write!(f, "3DO profile {profile:?} does not accept a ROM2 image")
            }
            Self::Rom1Length(len) => {
                write!(f, "3DO ROM1 requires {ROM_LEN} bytes, got {len}")
            }
            Self::Rom2Length(len) => {
                write!(f, "3DO ROM2 has invalid length {len}")
            }
            Self::Rom1DigestMismatch => f.write_str("3DO ROM1 SHA-1 does not match profile"),
            Self::Rom2DigestMismatch => f.write_str("3DO ROM2 SHA-1 does not match profile"),
            Self::UnsupportedCdSpeed {
                profile,
                requested,
                ceiling,
                reason,
            } => write!(
                f,
                "3DO CD speed {requested:?} is unsupported on {profile:?} (ceiling {ceiling:?}): {reason}"
            ),
            Self::State(err) => write!(f, "3DO state error: {err:?}"),
        }
    }
}

impl core::error::Error for TdoBootError {}

/// Validated, normalized 1 MiB ROM1 and optional 1 MiB ROM2 images ready for
/// `System<Tdo>::tdo_power_on`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdoFirmware {
    rom1: Box<[u8]>,
    rom2: Option<Box<[u8]>>,
    rom1_sha256: [u8; 32],
    rom2_sha256: Option<[u8; 32]>,
    class: TdoFirmwareClass,
}

impl TdoFirmware {
    /// Validates and normalizes official retail stock firmware for `profile`.
    ///
    /// Accepts normalized 1 MiB ROM1 and (for Japanese rows) either a 1 MiB
    /// Kanji ROM2 or the catalogued `933_636`-byte trimmed `panafz1-kanji.bin`
    /// alias (right-padded with `0xFF` to 1 MiB).
    ///
    /// # Errors
    /// Rejects unqualified profiles, wrong byte lengths, missing or unexpected
    /// ROM2 banks, or SHA-1 mismatches against the ADR-0026 catalogue.
    pub fn from_stock_bytes(
        profile: TdoProfile,
        rom1: Box<[u8]>,
        rom2: Option<Box<[u8]>>,
    ) -> Result<Self, TdoBootError> {
        let expected = profile
            .stock_rom1_sha1()
            .ok_or(TdoBootError::UnqualifiedProfile(profile))?;
        if rom1.len() != ROM_LEN {
            return Err(TdoBootError::Rom1Length(rom1.len()));
        }
        let digest: [u8; 20] = Sha1::digest(&rom1).into();
        if !digest_matches_hex(&digest, expected) {
            return Err(TdoBootError::Rom1DigestMismatch);
        }
        let rom2 = resolve_stock_rom2(profile, rom2)?;
        Ok(Self::from_normalized(rom1, rom2, TdoFirmwareClass::Stock))
    }

    /// Explicit opt-in constructor for catalogued `-norsa` patched retail ROM1
    /// images (`TdoFirmwareClass::PatchedNoRsa`). Never auto-selected.
    ///
    /// # Errors
    /// Rejects profiles without a catalogued `-norsa` image, wrong lengths,
    /// missing/unexpected ROM2 banks, or SHA-1 mismatches.
    pub fn from_patched_norsa_bytes(
        profile: TdoProfile,
        rom1: Box<[u8]>,
        rom2: Option<Box<[u8]>>,
    ) -> Result<Self, TdoBootError> {
        let expected = profile
            .norsa_rom1_sha1()
            .ok_or(TdoBootError::NoRsaUnsupported(profile))?;
        if rom1.len() != ROM_LEN {
            return Err(TdoBootError::Rom1Length(rom1.len()));
        }
        let digest: [u8; 20] = Sha1::digest(&rom1).into();
        if !digest_matches_hex(&digest, expected) {
            return Err(TdoBootError::Rom1DigestMismatch);
        }
        let rom2 = resolve_stock_rom2(profile, rom2)?;
        Ok(Self::from_normalized(
            rom1,
            rom2,
            TdoFirmwareClass::PatchedNoRsa,
        ))
    }

    /// Explicit non-stock constructor for synthetic or open-firmware 1 MiB ROM
    /// images (`TdoFirmwareClass::OpenFirmware`).
    ///
    /// # Errors
    /// Rejects ROM1 or optional ROM2 buffers whose length is not `1_048_576`.
    pub fn synthetic(rom1: Box<[u8]>, rom2: Option<Box<[u8]>>) -> Result<Self, TdoBootError> {
        if rom1.len() != ROM_LEN {
            return Err(TdoBootError::Rom1Length(rom1.len()));
        }
        if let Some(bad_len) = rom2
            .as_deref()
            .map(<[u8]>::len)
            .filter(|&len| len != ROM_LEN)
        {
            return Err(TdoBootError::Rom2Length(bad_len));
        }
        Ok(Self::from_normalized(
            rom1,
            rom2,
            TdoFirmwareClass::OpenFirmware,
        ))
    }

    /// The project's own open boot ROM (`TdoFirmwareClass::TopEmuOpenRom`),
    /// generated from `firmware/tdo-open`. It has no second ROM. Selecting it
    /// is always an explicit choice of the caller.
    #[must_use]
    pub fn topemu_open_rom() -> Self {
        Self::from_normalized(
            crate::open_rom::image(),
            None,
            TdoFirmwareClass::TopEmuOpenRom,
        )
    }

    fn from_normalized(rom1: Box<[u8]>, rom2: Option<Box<[u8]>>, class: TdoFirmwareClass) -> Self {
        let rom1_sha256: [u8; 32] = Sha256::digest(&rom1).into();
        let rom2_sha256 = rom2.as_ref().map(|bytes| Sha256::digest(bytes).into());
        Self {
            rom1,
            rom2,
            rom1_sha256,
            rom2_sha256,
            class,
        }
    }

    /// Normalized 1 MiB ROM1 slice in native ARM60 big-endian byte order.
    #[must_use]
    pub fn rom1(&self) -> &[u8] {
        &self.rom1
    }

    /// Optional normalized 1 MiB ROM2 slice in native ARM60 big-endian byte order.
    #[must_use]
    pub fn rom2(&self) -> Option<&[u8]> {
        self.rom2.as_deref()
    }

    /// Normalized guest SHA-256 of ROM1.
    #[must_use]
    pub const fn rom1_sha256(&self) -> [u8; 32] {
        self.rom1_sha256
    }

    /// Normalized guest SHA-256 of ROM2 when fitted.
    #[must_use]
    pub const fn rom2_sha256(&self) -> Option<[u8; 32]> {
        self.rom2_sha256
    }

    /// Provenance class bound into machine identity.
    #[must_use]
    pub const fn class(&self) -> TdoFirmwareClass {
        self.class
    }
}

fn resolve_stock_rom2(
    profile: TdoProfile,
    rom2: Option<Box<[u8]>>,
) -> Result<Option<Box<[u8]>>, TdoBootError> {
    if !profile.requires_rom2() {
        return match rom2 {
            None => Ok(None),
            Some(_) => Err(TdoBootError::UnexpectedRom2(profile)),
        };
    }
    let bank2 = rom2.ok_or(TdoBootError::MissingRom2(profile))?;
    let digest: [u8; 20] = Sha1::digest(&bank2).into();
    if profile.asic().is_anvil() {
        if bank2.len() != ROM_LEN {
            return Err(TdoBootError::Rom2Length(bank2.len()));
        }
        if !digest_matches_hex(&digest, SHA1_K2_ANVIL) {
            return Err(TdoBootError::Rom2DigestMismatch);
        }
        return Ok(Some(bank2));
    }
    match bank2.len() {
        ROM_LEN => {
            if !digest_matches_hex(&digest, SHA1_K1_FULL) {
                return Err(TdoBootError::Rom2DigestMismatch);
            }
            Ok(Some(bank2))
        }
        KANJI_TRIMMED_LEN => {
            if !digest_matches_hex(&digest, SHA1_K1_TRIMMED) {
                return Err(TdoBootError::Rom2DigestMismatch);
            }
            let mut padded = vec![0xFF; ROM_LEN];
            padded[..KANJI_TRIMMED_LEN].copy_from_slice(&bank2);
            Ok(Some(padded.into_boxed_slice()))
        }
        other => Err(TdoBootError::Rom2Length(other)),
    }
}

fn digest_matches_hex(digest: &[u8; 20], hex: &str) -> bool {
    let bytes = hex.as_bytes();
    if bytes.len() != 40 {
        return false;
    }
    for (index, &byte) in digest.iter().enumerate() {
        let Some(hi) = hex_nibble(bytes[index * 2]) else {
            return false;
        };
        let Some(lo) = hex_nibble(bytes[index * 2 + 1]) else {
            return false;
        };
        if ((hi << 4) | lo) != byte {
            return false;
        }
    }
    true
}

const fn hex_nibble(ascii: u8) -> Option<u8> {
    match ascii {
        b'0'..=b'9' => Some(ascii - b'0'),
        b'a'..=b'f' => Some(ascii - b'a' + 10),
        b'A'..=b'F' => Some(ascii - b'A' + 10),
        _ => None,
    }
}
