// SPDX-License-Identifier: MPL-2.0
//! 3DO console profiles, firmware admission, and clock configuration (ADR-0026).

use alloc::{boxed::Box, vec};
use core::fmt;
use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use top_clio::{ClioRevision, ClioStandard};
use top_madam::MadamRevision;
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

/// Construction-bound 3DO machine configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoConfig {
    /// Console model, region, video standard, and ASIC pairing.
    pub profile: TdoProfile,
    /// ARM60 + MADAM/CLIO B-clock multiplier (defaults to stock 1×).
    pub multiplier: TdoClockMultiplier,
    /// Durable power-on seed bound into machine identity.
    pub seed: u64,
}

impl TdoConfig {
    /// Stock 1× configuration for `profile` with the default deterministic seed.
    #[must_use]
    pub const fn stock(profile: TdoProfile) -> Self {
        Self {
            profile,
            multiplier: TdoClockMultiplier::X1,
            seed: DEFAULT_SEED,
        }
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
