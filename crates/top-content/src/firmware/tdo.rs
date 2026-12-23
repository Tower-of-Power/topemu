// SPDX-License-Identifier: MPL-2.0
//! 3DO Interactive Multiplayer firmware catalogue — system BIOS and Kanji font
//! ROM roles, hashes, normalization, provenance classes and resolution
//! (P-3DO-FW, issue #427).
//!
//! # Used in
//!
//! Host-side 3DO firmware identification, validation, normalization and
//! preflight loading (`top-content`). Machine-side ARM60 (`ARMv3` big-endian)
//! core code lives separately in `top-arm` and future 3DO machine crates.
//!
//! # Overview
//!
//! Consumer 3DO consoles expose up to two firmware ROM roles mapped into the
//! ARM60 big-endian address space:
//!
//! ```text
//! Role    Chip / bank     Stored bytes            Guest bytes   Loaded by
//! System  ROM1 (BIOS)     1,048,576 (1 MiB)       1,048,576     every consumer model row
//! Kanji   ROM2 (font)     1,048,576 or 933,636    1,048,576     Japanese model rows only
//! ```
//!
//! Identification is strictly by exact raw file length and raw SHA-1 over the
//! file bytes. File names and sizes alone never identify an image.
//!
//! Normalization transforms (padding the trimmed FZ-1 Kanji dump or byte-order
//! alias swaps) execute **only** when the raw SHA-1 matches a catalogue entry
//! that explicitly declares that transform. Uncatalogued images are never
//! auto-swapped or auto-padded.
//!
//! Firmware provenance is tracked by [`TdoFirmwareClass`]:
//!
//! - [`TdoFirmwareClass::Stock`] — official unmodified retail BIOS or Kanji ROM.
//! - [`TdoFirmwareClass::PatchedNoRsa`] — retail BIOS patched to bypass RSA
//!   disc-signature verification (`-norsa`). Never presented as stock and never
//!   auto-selected for stock boot; requires explicit opt-in.
//! - [`TdoFirmwareClass::OpenFirmware`] — reserved class for future `TopEmu`
//!   open-source 3DO replacement firmware (D12). Carries its own identity, is
//!   never presented as stock, and is never auto-selected as stock.
//!
//! # Firmware inventory
//!
//! All digests below were measured read-only from the maintainer's local BIOS
//! pool (`MANIFEST.tsv`, verified 2026-12-20; `single-source (corpus)`) \[1].
//! Every file in the pool is stored in native ARM60 big-endian byte order.
//!
//! ```text
//! File                         Bytes      CRC32     Raw SHA-1                                 Transform     Normalized Guest SHA-256                                          Role    Model / Region / Chipset            Class
//! panafz1.bin                  1048576    c8c8ff89  34bf189111295f74d7b7dfc1f304d98b8d36325a  Identity      41b5b8e7c44e55eaf5cfd4f2a58df42f4a1bbc776723368fb25bf118dd631b1b  System  Panasonic FZ-1 (USA, Opera)         Stock
//! panafz1j.bin                 1048576    d9493adc  ec7ec62d60ec0459a14ed56ebc66761ef3c80efc  Identity      f356b28b1b35ec27c8697f70d9e0118c4f20609ac5586b9ee4f9241aea96336b  System  Panasonic FZ-1J (Japan, Opera)      Stock
//! panafz10.bin                 1048576    58242cee  3c912300775d1ad730dc35757e279c274c0acaad  Identity      8d72334395cfc98e44c89804eabf036cf95a23645353e7fe8ab886445a3b6354  System  Panasonic FZ-10 (USA, Opera)        Stock
//! panafz10e-anvil.bin          1048576    2495c500  a900371f0cdcdc03f79557f11d406fd71251a5fd  Identity      bf83957563970804fa90d0fee02e25c3befe054209d9df488c019715a80b455a  System  Panasonic FZ-10E (Europe, Anvil)    Stock
//! goldstar.bin                 1048576    b6f5028b  c4a2e5336f77fb5f743de1eea2cda43675ee2de7  Identity      4162ec1bc0f0f449c0457413e8ae8d1e8e351e67e0ccca20d0ac86813e7cfe9b  System  GoldStar GDO-101M (USA, Opera)      Stock
//! sanyotry.bin                 1048576    d5cbc509  b01c53da256dde43ffec4ad3fc3adfa8d635e943  Identity      c1e6bf926afd48d5ea408871a23ba6b4a9b07da411246185ab3d7bb5e435b039  System  Sanyo TRY IMP-21J (Japan, Opera)    Stock
//! panafz1j-kanji.bin           1048576    45f478b1  884515605ee243577ab20767ef8c1a7368e4e407  Identity      8974193e76cf255ebc40fe20b95b405db2cc1ea07910584380e50c6d9ca181aa  Kanji   Panasonic FZ-1J (Japan, Opera)      Stock
//! panafz1-kanji.bin             933636    a8e9447c  acd39a8fee1b9d2950d5ab447846c11fb31af63e  PadFfTo1MiB   8974193e76cf255ebc40fe20b95b405db2cc1ea07910584380e50c6d9ca181aa  Kanji   Panasonic FZ-1J (Japan, Opera)      Stock
//! panafz10ja-anvil-kanji.bin   1048576    ff7393de  2e857b957803d0331fd229328df01f3ffab69eee  Identity      4db281ad37c21ede8cbe343b349f4cd6c3ffc3c47ae2e0de8cedaf043faea97a  Kanji   Panasonic FZ-10JA (Japan, Anvil)    Stock
//! panafz1j-norsa.bin           1048576    82ce67c6  a417587ae3b0b8ef00c830920c21af8bee88e419  Identity      2ae90b7f69e94829dd38fa634f1619f5a5486865773efc248f5b1e06776f94e1  System  Panasonic FZ-1J (Japan, Opera)      PatchedNoRsa
//! panafz10-norsa.bin           1048576    230e6feb  f05e642322c03694f06a809c0b90fc27ac73c002  Identity      6f01a5679334b879c11adffb92d04b216a7437c588881d276880d1a6fd97aa3a  System  Panasonic FZ-10 (USA, Opera)        PatchedNoRsa
//! panafz10e-anvil-norsa.bin    1048576    9a186221  2765c7b4557cc838b32567d2428d088980295159  Identity      b24aa655e48ece1ec22a26fdafbf7620b609b4cab8ae16e4570f7f89c3047438  System  Panasonic FZ-10E (Europe, Anvil)    PatchedNoRsa
//! ```
//!
//! **Excluded non-consumer arcade BIOS (not in [`CATALOG`]):**
//!
//! ```text
//! File                         Bytes      CRC32     Raw SHA-1                                 Raw SHA-256                                                       Notes
//! 3do_arcade_saot.bin           524288    b832da9a  520d3d1b5897800af47f92efd2444a26b7a7dead  72a88b5b47b76bd5604b30c102c948fa7e0ee90ccbc83aba496c45cf90b5a0e7  Shootout at Old Tucson (512 KiB arcade BIOS, non-consumer)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Native ARM60 big-endian byte order.** All 10 executable BIOS files
//!    (9 consumer + 1 arcade) have ARM condition code `0xE` in byte 0 of every
//!    word in the 8-word exception vector table and native-order ASCII strings;
//!    all 3 Kanji ROM files also hold native-order ASCII headers \[1]. No
//!    byte-swapped aliases were present in the local pool. [`TdoTransform`]
//!    still provides [`TdoTransform::SwapWordBytes`] and
//!    [`TdoTransform::SwapDwordBytes`] for future catalogued aliases only; an
//!    uncatalogued byte-swapped image is always rejected with
//!    [`TdoFirmwareError::UnknownHash`].
//! 2. **Trimmed `panafz1-kanji.bin` (`933_636` bytes = `0x000E_3F04`).**
//!    Comparing `panafz1-kanji.bin` against `panafz1j-kanji.bin` (`1_048_576`
//!    bytes) showed that the first `933_636` bytes are byte-for-byte identical
//!    and the remaining `114_940` bytes of `panafz1j-kanji.bin` are uniformly
//!    `0xFF` \[1]. Right-padding `panafz1-kanji.bin` with `0xFF` to 1 MiB
//!    reproduces `panafz1j-kanji.bin`'s exact SHA-1
//!    (`884515605ee243577ab20767ef8c1a7368e4e407`) and normalized guest SHA-256
//!    (`8974193e76cf255ebc40fe20b95b405db2cc1ea07910584380e50c6d9ca181aa`).
//!    `panafz1-kanji.bin` is therefore catalogued with
//!    [`TdoTransform::PadFfTo1MiB`] so both dumps normalize to the same guest
//!    identity. Uncatalogued `933_636`-byte files are never auto-padded.
//! 3. **Patched `-norsa` ROMs.** Each `-norsa` image in the pool differs from
//!    its stock retail counterpart at exactly 2 single-byte offsets (RSA
//!    signature verification bypass): `panafz1j-norsa.bin` vs `panafz1j.bin`
//!    (`0x43EF`, `0x4EB7`), `panafz10-norsa.bin` vs `panafz10.bin` (`0x35B7`,
//!    `0x52BB`), and `panafz10e-anvil-norsa.bin` vs `panafz10e-anvil.bin`
//!    (`0x3463`, `0x73CB`) \[1]. All three are classified as
//!    [`TdoFirmwareClass::PatchedNoRsa`]. They are refused under
//!    [`TdoSelectionPolicy::StockOnly`], never returned by [`select_stock`],
//!    and never presented as stock.
//! 4. **Reserved open-firmware class (D12).** [`TdoFirmwareClass::OpenFirmware`]
//!    reserves explicit provenance and identity separation for future `TopEmu`
//!    open-source 3DO firmware \[2]. It is refused under
//!    [`TdoSelectionPolicy::StockOnly`] and
//!    [`TdoSelectionPolicy::AllowPatchedNoRsa`], requires
//!    [`TdoSelectionPolicy::AllowOpenFirmware`], and embeds its class directly
//!    in [`TdoFirmwareIdentity`].
//! 5. **Excluded non-consumer arcade BIOS.** `3do_arcade_saot.bin`
//!    (`524_288` bytes, *Shootout at Old Tucson*) is non-consumer arcade
//!    hardware and is excluded from [`CATALOG`]. Supplying a 512 KiB file to
//!    the consumer resolver fails with [`TdoFirmwareError::WrongLength`].
//! 6. **Role ordering and Japanese Kanji pairing.** Non-Japanese consumer rows
//!    load [`TdoRole::System`] only and ignore any unrequested Kanji input.
//!    Japanese rows ([`TdoModel::PanasonicFz1Japan`],
//!    [`TdoModel::PanasonicFz10JapanAnvil`], [`TdoModel::SanyoTryJapan`])
//!    require [`TdoRole::System`] followed by [`TdoRole::Kanji`], reporting the
//!    first failing role. `panafz10ja-anvil-kanji.bin` differs from
//!    `panafz1j-kanji.bin` in 6,249 bytes and is bound to Anvil Japanese rows
//!    only \[1].
//! 7. **Fixture interface.** Private `resolve_with`, `select_stock_with`, and
//!    `load_with` accept a caller-supplied `&[TdoEntry]` slice so unit tests
//!    exercise every normalization and diagnostic path on synthetic buffers
//!    without embedding copyrighted firmware bytes.
//!
//! # Missing firmware
//!
//! Requested by #427 but absent from the local BIOS pool inspected on
//! 2026-12-20:
//!
//! - **Panasonic FZ-1 Europe (PAL)** system ROM (`PanasonicFz1Europe` row has
//!   no catalogued stock image yet).
//! - **Panasonic FZ-10JA (Japan, Anvil)** system ROM (`PanasonicFz10JapanAnvil`
//!   has its Kanji ROM `panafz10ja-anvil-kanji.bin`, but its system ROM is
//!   absent).
//! - **Panasonic FZ-10J (Japan, Opera)** system ROM (if a discrete-Opera
//!   Japanese FZ-10 revision exists separately from FZ-10JA Anvil).
//! - **Sanyo TRY (`IMP-21J`) dedicated Kanji ROM** (if distinct from the Opera
//!   Panasonic FZ-1J Kanji ROM mask).
//! - **`GoldStar` Europe (`GDO-101P`)** and later `GoldStar` / Creative 3DO
//!   Blaster variants.
//!
//! # Known unknowns
//!
//! - Whether the Sanyo TRY (`IMP-21J`) shipped a distinct ROM2 Kanji mask or
//!   the same mask as Panasonic FZ-1J (`panafz1j-kanji.bin`). Meanwhile
//!   [`TdoModel::SanyoTryJapan`] accepts the catalogued Opera Kanji ROM rows
//!   pending a confirmed Sanyo TRY ROM2 dump.
//! - Exact digests of the missing Panasonic FZ-1 Europe (PAL) and Panasonic
//!   FZ-10JA (Japan, Anvil) stock system ROMs.
//! - Whether any retail 3DO firmware dump distributions exist in 16-bit or
//!   32-bit byte-swapped layouts outside the native big-endian pool inspected
//!   here.
//!
//! # References
//!
//! 1. Maintainer local BIOS pool (`bios/3do/` and `bios/MANIFEST.tsv`,
//!    inspected read-only 2026-12-20 for file sizes, CRC32, SHA-1, SHA-256,
//!    byte-order vector checks, and diff-offset counts only) — `single-source
//!    (corpus)`.
//! 2. Epic #422 / Issue #427 (M-3DO, P-3DO-FW firmware catalogue and D12
//!    open-firmware separation policy).
//! 3. `crates/top-arm/src/lib.rs` (3DO ARM60 `ARMv3` big-endian target).
//!
//! Provenance. Clean-room specification and implementation written from
//! repository conventions and read-only hash/length/structure observations on
//! the supplied BIOS pool. No other emulator's source code was consulted and
//! no ROM or BIOS bytes are embedded.

use super::images;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::fmt;
use std::path::{Path, PathBuf};

/// Revision of [`CATALOG`]. Bump whenever entries or model assignments change.
pub const CATALOG_REVISION: u16 = 1;

/// Canonical consumer 3DO system BIOS (`ROM1`) size in bytes (1 MiB).
pub const SYSTEM_ROM_LEN: usize = 1_048_576;

/// Canonical consumer 3DO Kanji font ROM (`ROM2`) guest size in bytes (1 MiB).
pub const KANJI_ROM_LEN: usize = 1_048_576;

/// Raw size of the catalogued trimmed Panasonic FZ-1J Kanji ROM dump
/// (`panafz1-kanji.bin`, `0x000E_3F04` bytes), whose trailing `114_940` bytes
/// of `0xFF` ROM fill were omitted.
pub const KANJI_ROM_TRIMMED_LEN: usize = 933_636;

/// Size of the excluded non-consumer 3DO arcade BIOS (`3do_arcade_saot.bin`,
/// 512 KiB). Documented for diagnostics only; never accepted by consumer rows.
pub const ARCADE_BIOS_LEN: usize = 524_288;

/// Firmware ROM role in a consumer 3DO console.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TdoRole {
    /// 1 MiB ARM60 system BIOS (`ROM1`).
    System,
    /// 1 MiB Japanese Kanji font ROM (`ROM2`), required on Japanese models.
    Kanji,
}

impl TdoRole {
    /// All consumer 3DO firmware roles in resolution order.
    pub const ALL: [Self; 2] = [Self::System, Self::Kanji];

    /// Short display label used in error messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::System => "system ROM",
            Self::Kanji => "Kanji ROM",
        }
    }

    /// Raw file byte lengths accepted by this role.
    #[must_use]
    pub const fn stored_lengths(self) -> &'static [usize] {
        match self {
            Self::System => &[SYSTEM_ROM_LEN],
            Self::Kanji => &[KANJI_ROM_LEN, KANJI_ROM_TRIMMED_LEN],
        }
    }

    /// Normalized guest byte length mapped into the 3DO address space.
    #[must_use]
    pub const fn guest_len(self) -> usize {
        match self {
            Self::System => SYSTEM_ROM_LEN,
            Self::Kanji => KANJI_ROM_LEN,
        }
    }
}

/// 3DO system chipset generation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TdoChipset {
    /// Discrete MADAM + CLIO chipset (FZ-1, FZ-1J, early FZ-10, `GoldStar`
    /// GDO-101M, Sanyo TRY).
    Opera,
    /// Integrated Anvil chipset (late Panasonic FZ-10E / FZ-10JA).
    Anvil,
}

impl TdoChipset {
    /// Short chipset label.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Opera => "Opera",
            Self::Anvil => "Anvil",
        }
    }
}

/// Consumer 3DO regional territory.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TdoRegion {
    /// North America (NTSC-U).
    Usa,
    /// Japan (NTSC-J; paired with a Kanji font ROM).
    Japan,
    /// Europe (PAL).
    Europe,
}

impl TdoRegion {
    /// Short region label.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Usa => "USA",
            Self::Japan => "Japan",
            Self::Europe => "Europe",
        }
    }
}

/// Consumer 3DO console model row (model, region, and chipset pairing).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TdoModel {
    /// Panasonic REAL FZ-1 (USA, Opera).
    PanasonicFz1Usa,
    /// Panasonic REAL FZ-1J (Japan, Opera, requires Kanji ROM).
    PanasonicFz1Japan,
    /// Panasonic REAL FZ-1E (Europe, Opera; no verified dump in local pool).
    PanasonicFz1Europe,
    /// Panasonic REAL FZ-10 (USA, Opera).
    PanasonicFz10Usa,
    /// Panasonic REAL FZ-10E (Europe, Anvil).
    PanasonicFz10EuropeAnvil,
    /// Panasonic REAL FZ-10JA (Japan, Anvil, requires Kanji ROM; system ROM
    /// missing from local pool).
    PanasonicFz10JapanAnvil,
    /// `GoldStar` GDO-101M (USA, Opera).
    GoldStarUsa,
    /// Sanyo TRY IMP-21J (Japan, Opera, requires Kanji ROM).
    SanyoTryJapan,
}

impl TdoModel {
    /// All consumer 3DO model rows in catalogue order.
    pub const ALL: [Self; 8] = [
        Self::PanasonicFz1Usa,
        Self::PanasonicFz1Japan,
        Self::PanasonicFz1Europe,
        Self::PanasonicFz10Usa,
        Self::PanasonicFz10EuropeAnvil,
        Self::PanasonicFz10JapanAnvil,
        Self::GoldStarUsa,
        Self::SanyoTryJapan,
    ];

    const fn bit(self) -> u16 {
        match self {
            Self::PanasonicFz1Usa => 1 << 0,
            Self::PanasonicFz1Japan => 1 << 1,
            Self::PanasonicFz1Europe => 1 << 2,
            Self::PanasonicFz10Usa => 1 << 3,
            Self::PanasonicFz10EuropeAnvil => 1 << 4,
            Self::PanasonicFz10JapanAnvil => 1 << 5,
            Self::GoldStarUsa => 1 << 6,
            Self::SanyoTryJapan => 1 << 7,
        }
    }

    /// Human-readable model row name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PanasonicFz1Usa => "Panasonic FZ-1 (USA)",
            Self::PanasonicFz1Japan => "Panasonic FZ-1J (Japan)",
            Self::PanasonicFz1Europe => "Panasonic FZ-1E (Europe)",
            Self::PanasonicFz10Usa => "Panasonic FZ-10 (USA)",
            Self::PanasonicFz10EuropeAnvil => "Panasonic FZ-10E (Europe, Anvil)",
            Self::PanasonicFz10JapanAnvil => "Panasonic FZ-10JA (Japan, Anvil)",
            Self::GoldStarUsa => "GoldStar GDO-101M (USA)",
            Self::SanyoTryJapan => "Sanyo TRY IMP-21J (Japan)",
        }
    }

    /// Territory of this model row.
    #[must_use]
    pub const fn region(self) -> TdoRegion {
        match self {
            Self::PanasonicFz1Usa | Self::PanasonicFz10Usa | Self::GoldStarUsa => TdoRegion::Usa,
            Self::PanasonicFz1Japan | Self::PanasonicFz10JapanAnvil | Self::SanyoTryJapan => {
                TdoRegion::Japan
            }
            Self::PanasonicFz1Europe | Self::PanasonicFz10EuropeAnvil => TdoRegion::Europe,
        }
    }

    /// Chipset generation of this model row.
    #[must_use]
    pub const fn chipset(self) -> TdoChipset {
        match self {
            Self::PanasonicFz1Usa
            | Self::PanasonicFz1Japan
            | Self::PanasonicFz1Europe
            | Self::PanasonicFz10Usa
            | Self::GoldStarUsa
            | Self::SanyoTryJapan => TdoChipset::Opera,
            Self::PanasonicFz10EuropeAnvil | Self::PanasonicFz10JapanAnvil => TdoChipset::Anvil,
        }
    }

    /// Whether this model row requires a Japanese Kanji font ROM (`ROM2`).
    #[must_use]
    pub const fn requires_kanji(self) -> bool {
        matches!(self.region(), TdoRegion::Japan)
    }

    /// Firmware roles loaded by this model row, in resolution order.
    #[must_use]
    pub const fn roles(self) -> &'static [TdoRole] {
        if self.requires_kanji() {
            &[TdoRole::System, TdoRole::Kanji]
        } else {
            &[TdoRole::System]
        }
    }
}

/// Provenance and eligibility class of a 3DO firmware image.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TdoFirmwareClass {
    /// Official unmodified retail BIOS or Kanji ROM.
    Stock,
    /// Retail BIOS patched to bypass RSA disc-signature verification (`-norsa`).
    /// Never presented as stock and never auto-selected for stock boot.
    PatchedNoRsa,
    /// Reserved class for future `TopEmu` open-source 3DO replacement firmware
    /// (D12). Carries its own identity, is never presented as stock, and is
    /// never auto-selected when stock firmware is required.
    OpenFirmware,
}

impl TdoFirmwareClass {
    /// Returns `true` only for official unmodified retail firmware.
    #[must_use]
    pub const fn is_stock(self) -> bool {
        matches!(self, Self::Stock)
    }

    /// Short class label for diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::PatchedNoRsa => "patched (no-RSA)",
            Self::OpenFirmware => "open firmware",
        }
    }
}

/// Normalization applied to a catalogued raw dump to produce guest ARM60
/// big-endian 1 MiB bytes.
///
/// Normalization is applied **only** for hashes explicitly catalogued with
/// that transform; uncatalogued images are never auto-swapped or auto-padded.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TdoTransform {
    /// Native ARM60 big-endian layout at canonical 1 MiB length.
    Identity,
    /// Unpadded `933_636`-byte Kanji dump (`panafz1-kanji.bin`): right-pad
    /// with `0xFF` to 1 MiB (`1_048_576` bytes).
    PadFfTo1MiB,
    /// Catalogued 16-bit byte-swapped alias: swap adjacent byte pairs.
    SwapWordBytes,
    /// Catalogued 32-bit little-endian alias: reverse every 4-byte word.
    SwapDwordBytes,
}

impl TdoTransform {
    /// Whether this transform represents a non-canonical raw alias layout.
    #[must_use]
    pub const fn is_alias(self) -> bool {
        !matches!(self, Self::Identity)
    }
}

/// One hash-identified 3DO firmware row in [`CATALOG`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoEntry {
    /// Conventional dump label for diagnostics only (never used to match).
    pub label: &'static str,
    /// Human-readable hardware model and revision summary.
    pub revision: &'static str,
    /// Primary model this dump comes from.
    pub model: TdoModel,
    /// Territory of `model`.
    pub region: TdoRegion,
    /// Chipset generation of `model`.
    pub chipset: TdoChipset,
    /// Firmware role (`System` or `Kanji`).
    pub role: TdoRole,
    /// Provenance class (`Stock`, `PatchedNoRsa`, or `OpenFirmware`).
    pub class: TdoFirmwareClass,
    /// Exact raw byte length required for a match.
    pub raw_len: usize,
    /// Lowercase hex SHA-1 over the raw file bytes.
    pub raw_sha1: &'static str,
    /// Normalization transform applied to reach guest ARM60 big-endian layout.
    pub transform: TdoTransform,
    /// Lowercase hex SHA-256 over the normalized 1 MiB guest image.
    pub guest_sha256: &'static str,
    models: u16,
}

impl TdoEntry {
    /// Whether `model` accepts this image for its role.
    #[must_use]
    pub const fn accepted_by(self, model: TdoModel) -> bool {
        (self.models & model.bit()) != 0
    }

    /// Whether this entry is official unmodified retail firmware.
    #[must_use]
    pub const fn is_stock(self) -> bool {
        self.class.is_stock()
    }

    /// Whether this entry is a raw alias that requires normalization to reach
    /// the canonical 1 MiB guest ARM60 big-endian image.
    #[must_use]
    pub const fn is_alias(self) -> bool {
        self.transform.is_alias()
    }

    /// Every consumer model row that accepts this image, in catalogue order.
    pub fn models(self) -> impl Iterator<Item = TdoModel> {
        TdoModel::ALL
            .into_iter()
            .filter(move |&model| self.accepted_by(model))
    }
}

const FZ1_USA: u16 = TdoModel::PanasonicFz1Usa.bit();
const FZ1_JP: u16 = TdoModel::PanasonicFz1Japan.bit();
const FZ10_USA: u16 = TdoModel::PanasonicFz10Usa.bit();
const FZ10_EU_ANVIL: u16 = TdoModel::PanasonicFz10EuropeAnvil.bit();
const FZ10_JP_ANVIL: u16 = TdoModel::PanasonicFz10JapanAnvil.bit();
const GOLDSTAR_USA: u16 = TdoModel::GoldStarUsa.bit();
const SANYO_TRY_JP: u16 = TdoModel::SanyoTryJapan.bit();

/// Verified consumer 3DO firmware catalogue (digest metadata only; never ROM
/// bytes). Excludes non-consumer arcade BIOSes such as `3do_arcade_saot.bin`.
pub const CATALOG: &[TdoEntry] = &[
    // --- Stock consumer System ROMs (1 MiB, native big-endian ARM60) ---
    TdoEntry {
        label: "panafz1.bin",
        revision: "Panasonic FZ-1 (USA, Opera)",
        model: TdoModel::PanasonicFz1Usa,
        region: TdoRegion::Usa,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::Stock,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "34bf189111295f74d7b7dfc1f304d98b8d36325a",
        transform: TdoTransform::Identity,
        guest_sha256: "41b5b8e7c44e55eaf5cfd4f2a58df42f4a1bbc776723368fb25bf118dd631b1b",
        models: FZ1_USA,
    },
    TdoEntry {
        label: "panafz1j.bin",
        revision: "Panasonic FZ-1J (Japan, Opera)",
        model: TdoModel::PanasonicFz1Japan,
        region: TdoRegion::Japan,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::Stock,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "ec7ec62d60ec0459a14ed56ebc66761ef3c80efc",
        transform: TdoTransform::Identity,
        guest_sha256: "f356b28b1b35ec27c8697f70d9e0118c4f20609ac5586b9ee4f9241aea96336b",
        models: FZ1_JP,
    },
    TdoEntry {
        label: "panafz10.bin",
        revision: "Panasonic FZ-10 (USA, Opera)",
        model: TdoModel::PanasonicFz10Usa,
        region: TdoRegion::Usa,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::Stock,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "3c912300775d1ad730dc35757e279c274c0acaad",
        transform: TdoTransform::Identity,
        guest_sha256: "8d72334395cfc98e44c89804eabf036cf95a23645353e7fe8ab886445a3b6354",
        models: FZ10_USA,
    },
    TdoEntry {
        label: "panafz10e-anvil.bin",
        revision: "Panasonic FZ-10E (Europe, Anvil)",
        model: TdoModel::PanasonicFz10EuropeAnvil,
        region: TdoRegion::Europe,
        chipset: TdoChipset::Anvil,
        role: TdoRole::System,
        class: TdoFirmwareClass::Stock,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "a900371f0cdcdc03f79557f11d406fd71251a5fd",
        transform: TdoTransform::Identity,
        guest_sha256: "bf83957563970804fa90d0fee02e25c3befe054209d9df488c019715a80b455a",
        models: FZ10_EU_ANVIL,
    },
    TdoEntry {
        label: "goldstar.bin",
        revision: "GoldStar GDO-101M (USA, Opera)",
        model: TdoModel::GoldStarUsa,
        region: TdoRegion::Usa,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::Stock,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "c4a2e5336f77fb5f743de1eea2cda43675ee2de7",
        transform: TdoTransform::Identity,
        guest_sha256: "4162ec1bc0f0f449c0457413e8ae8d1e8e351e67e0ccca20d0ac86813e7cfe9b",
        models: GOLDSTAR_USA,
    },
    TdoEntry {
        label: "sanyotry.bin",
        revision: "Sanyo TRY IMP-21J (Japan, Opera)",
        model: TdoModel::SanyoTryJapan,
        region: TdoRegion::Japan,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::Stock,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "b01c53da256dde43ffec4ad3fc3adfa8d635e943",
        transform: TdoTransform::Identity,
        guest_sha256: "c1e6bf926afd48d5ea408871a23ba6b4a9b07da411246185ab3d7bb5e435b039",
        models: SANYO_TRY_JP,
    },
    // --- Stock consumer Kanji font ROMs (ROM2, Japanese models) ---
    TdoEntry {
        label: "panafz1j-kanji.bin",
        revision: "Panasonic FZ-1J Kanji ROM (Japan, Opera, 1 MiB)",
        model: TdoModel::PanasonicFz1Japan,
        region: TdoRegion::Japan,
        chipset: TdoChipset::Opera,
        role: TdoRole::Kanji,
        class: TdoFirmwareClass::Stock,
        raw_len: KANJI_ROM_LEN,
        raw_sha1: "884515605ee243577ab20767ef8c1a7368e4e407",
        transform: TdoTransform::Identity,
        guest_sha256: "8974193e76cf255ebc40fe20b95b405db2cc1ea07910584380e50c6d9ca181aa",
        models: FZ1_JP | SANYO_TRY_JP,
    },
    TdoEntry {
        label: "panafz1-kanji.bin",
        revision: "Panasonic FZ-1J Kanji ROM (Japan, Opera, unpadded 933,636-byte alias)",
        model: TdoModel::PanasonicFz1Japan,
        region: TdoRegion::Japan,
        chipset: TdoChipset::Opera,
        role: TdoRole::Kanji,
        class: TdoFirmwareClass::Stock,
        raw_len: KANJI_ROM_TRIMMED_LEN,
        raw_sha1: "acd39a8fee1b9d2950d5ab447846c11fb31af63e",
        transform: TdoTransform::PadFfTo1MiB,
        guest_sha256: "8974193e76cf255ebc40fe20b95b405db2cc1ea07910584380e50c6d9ca181aa",
        models: FZ1_JP | SANYO_TRY_JP,
    },
    TdoEntry {
        label: "panafz10ja-anvil-kanji.bin",
        revision: "Panasonic FZ-10JA Kanji ROM (Japan, Anvil, 1 MiB)",
        model: TdoModel::PanasonicFz10JapanAnvil,
        region: TdoRegion::Japan,
        chipset: TdoChipset::Anvil,
        role: TdoRole::Kanji,
        class: TdoFirmwareClass::Stock,
        raw_len: KANJI_ROM_LEN,
        raw_sha1: "2e857b957803d0331fd229328df01f3ffab69eee",
        transform: TdoTransform::Identity,
        guest_sha256: "4db281ad37c21ede8cbe343b349f4cd6c3ffc3c47ae2e0de8cedaf043faea97a",
        models: FZ10_JP_ANVIL,
    },
    // --- Non-stock patched (-norsa) System ROMs (explicit opt-in only) ---
    TdoEntry {
        label: "panafz1j-norsa.bin",
        revision: "Panasonic FZ-1J (Japan, Opera, no-RSA patch)",
        model: TdoModel::PanasonicFz1Japan,
        region: TdoRegion::Japan,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::PatchedNoRsa,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "a417587ae3b0b8ef00c830920c21af8bee88e419",
        transform: TdoTransform::Identity,
        guest_sha256: "2ae90b7f69e94829dd38fa634f1619f5a5486865773efc248f5b1e06776f94e1",
        models: FZ1_JP,
    },
    TdoEntry {
        label: "panafz10-norsa.bin",
        revision: "Panasonic FZ-10 (USA, Opera, no-RSA patch)",
        model: TdoModel::PanasonicFz10Usa,
        region: TdoRegion::Usa,
        chipset: TdoChipset::Opera,
        role: TdoRole::System,
        class: TdoFirmwareClass::PatchedNoRsa,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "f05e642322c03694f06a809c0b90fc27ac73c002",
        transform: TdoTransform::Identity,
        guest_sha256: "6f01a5679334b879c11adffb92d04b216a7437c588881d276880d1a6fd97aa3a",
        models: FZ10_USA,
    },
    TdoEntry {
        label: "panafz10e-anvil-norsa.bin",
        revision: "Panasonic FZ-10E (Europe, Anvil, no-RSA patch)",
        model: TdoModel::PanasonicFz10EuropeAnvil,
        region: TdoRegion::Europe,
        chipset: TdoChipset::Anvil,
        role: TdoRole::System,
        class: TdoFirmwareClass::PatchedNoRsa,
        raw_len: SYSTEM_ROM_LEN,
        raw_sha1: "2765c7b4557cc838b32567d2428d088980295159",
        transform: TdoTransform::Identity,
        guest_sha256: "b24aa655e48ece1ec22a26fdafbf7620b609b4cab8ae16e4570f7f89c3047438",
        models: FZ10_EU_ANVIL,
    },
];

/// Policy controlling which [`TdoFirmwareClass`] values a resolution request
/// permits. Defaults to [`TdoSelectionPolicy::StockOnly`].
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TdoSelectionPolicy {
    /// Accept official retail (`Stock`) firmware only. Patched (`-norsa`) and
    /// `OpenFirmware` images are refused.
    #[default]
    StockOnly,
    /// Explicitly opt into catalogued `PatchedNoRsa` system BIOS images in
    /// addition to stock images. `OpenFirmware` remains refused.
    AllowPatchedNoRsa,
    /// Explicitly opt into catalogued `OpenFirmware` images (D12) in addition
    /// to stock images. `PatchedNoRsa` remains refused.
    AllowOpenFirmware,
}

impl TdoSelectionPolicy {
    /// Short policy label for diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::StockOnly => "stock-only",
            Self::AllowPatchedNoRsa => "allow-patched-no-rsa",
            Self::AllowOpenFirmware => "allow-open-firmware",
        }
    }

    /// Whether this policy admits an image of `class` for `role`.
    #[must_use]
    pub const fn accepts(self, role: TdoRole, class: TdoFirmwareClass) -> bool {
        match (self, role, class) {
            (_, _, TdoFirmwareClass::Stock)
            | (Self::AllowPatchedNoRsa, TdoRole::System, TdoFirmwareClass::PatchedNoRsa)
            | (Self::AllowOpenFirmware, _, TdoFirmwareClass::OpenFirmware) => true,
            (Self::StockOnly | Self::AllowOpenFirmware, _, TdoFirmwareClass::PatchedNoRsa)
            | (Self::AllowPatchedNoRsa, TdoRole::Kanji, TdoFirmwareClass::PatchedNoRsa)
            | (Self::StockOnly | Self::AllowPatchedNoRsa, _, TdoFirmwareClass::OpenFirmware) => {
                false
            }
        }
    }
}

/// Resolution request targeting one consumer 3DO model row and firmware policy.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TdoRequest {
    /// Consumer model row to validate against.
    pub model: TdoModel,
    /// Stock-only or explicit non-stock opt-in policy.
    pub policy: TdoSelectionPolicy,
}

impl TdoRequest {
    /// Construct a stock-only resolution request for `model`.
    #[must_use]
    pub const fn stock(model: TdoModel) -> Self {
        Self {
            model,
            policy: TdoSelectionPolicy::StockOnly,
        }
    }
}

/// Raw firmware byte buffers supplied by a host or test harness.
///
/// A Kanji buffer is ignored on non-Japanese model rows.
#[derive(Clone, Default)]
pub struct TdoInputs {
    /// Raw bytes for the 1 MiB system BIOS (`ROM1`).
    pub system: Option<Vec<u8>>,
    /// Raw bytes for the Kanji font ROM (`ROM2`), required on Japanese rows.
    pub kanji: Option<Vec<u8>>,
}

impl TdoInputs {
    fn take(&mut self, role: TdoRole) -> Option<Vec<u8>> {
        match role {
            TdoRole::System => self.system.take(),
            TdoRole::Kanji => self.kanji.take(),
        }
    }
}

/// Host filesystem paths for bounded 3DO firmware loading.
///
/// A Kanji path is never opened on non-Japanese model rows.
#[derive(Clone, Copy, Debug, Default)]
pub struct TdoPaths<'a> {
    /// Path to the system BIOS (`ROM1`) image.
    pub system: Option<&'a Path>,
    /// Path to the Kanji font ROM (`ROM2`) image.
    pub kanji: Option<&'a Path>,
}

impl<'a> TdoPaths<'a> {
    const fn get(self, role: TdoRole) -> Option<&'a Path> {
        match role {
            TdoRole::System => self.system,
            TdoRole::Kanji => self.kanji,
        }
    }
}

/// Typed diagnostic returned when 3DO firmware resolution or loading fails.
#[derive(Debug)]
pub enum TdoFirmwareError {
    /// A role required by `model` (System ROM, or Kanji ROM on Japanese rows)
    /// was not supplied.
    MissingRole {
        /// Requested consumer model row.
        model: TdoModel,
        /// Missing firmware role.
        role: TdoRole,
        /// Catalogue entries accepted for `(model, role)` under the active policy.
        accepted: Vec<TdoEntry>,
    },
    /// Supplied byte length does not match any accepted raw length for `role`
    /// (for example, the 512 KiB non-consumer arcade BIOS).
    WrongLength {
        /// Requested consumer model row.
        model: TdoModel,
        /// Failing firmware role.
        role: TdoRole,
        /// Raw byte lengths accepted by `role`.
        expected: &'static [usize],
        /// Observed byte length.
        actual: u64,
        /// Catalogue entries accepted for `(model, role)` under the active policy.
        accepted: Vec<TdoEntry>,
    },
    /// Raw byte length is plausible for `role`, but the raw SHA-1 is not in
    /// the catalogue (including uncatalogued byte-swapped or trimmed images).
    UnknownHash {
        /// Requested consumer model row.
        model: TdoModel,
        /// Failing firmware role.
        role: TdoRole,
        /// Lowercase hex SHA-1 of the supplied bytes.
        observed_sha1: String,
        /// Observed byte length.
        observed_len: usize,
        /// Catalogue entries accepted for `(model, role)` under the active policy.
        accepted: Vec<TdoEntry>,
    },
    /// A catalogued non-stock image (`PatchedNoRsa` or `OpenFirmware`) was
    /// supplied without the matching explicit opt-in policy.
    NonStockRefused {
        /// Requested consumer model row.
        model: TdoModel,
        /// Failing firmware role.
        role: TdoRole,
        /// Active selection policy that refused the image.
        policy: TdoSelectionPolicy,
        /// Identified non-stock catalogue entry.
        observed: TdoEntry,
        /// Catalogue entries accepted for `(model, role)` under the active policy.
        accepted: Vec<TdoEntry>,
    },
    /// The supplied image is catalogued, but for a different firmware role
    /// (for example, a Kanji ROM supplied for the System ROM role).
    RoleMismatch {
        /// Requested consumer model row.
        model: TdoModel,
        /// Role expected by the caller.
        expected_role: TdoRole,
        /// Identified catalogue entry with a different role.
        observed: TdoEntry,
        /// Catalogue entries accepted for `(model, expected_role)` under the active policy.
        accepted: Vec<TdoEntry>,
    },
    /// The supplied image is catalogued for `role`, but does not match `model`
    /// (for example, a USA BIOS supplied for a Japanese model or an Anvil Kanji
    /// ROM supplied for an Opera model).
    ModelMismatch {
        /// Requested consumer model row.
        model: TdoModel,
        /// Failing firmware role.
        role: TdoRole,
        /// Identified catalogue entry belonging to another model row.
        observed: TdoEntry,
        /// Catalogue entries accepted for `(model, role)` under the active policy.
        accepted: Vec<TdoEntry>,
    },
    /// Host filesystem error while opening or reading a firmware file.
    Io {
        /// Requested consumer model row.
        model: TdoModel,
        /// Failing firmware role.
        role: TdoRole,
        /// Underlying I/O error.
        source: std::io::Error,
    },
}

fn format_accepted(entries: &[TdoEntry]) -> String {
    if entries.is_empty() {
        return "none catalogued yet".to_owned();
    }
    entries
        .iter()
        .map(|entry| {
            format!(
                "{} ({}, {}, {}, {})",
                entry.label,
                entry.model.name(),
                entry.region.name(),
                entry.class.name(),
                entry.raw_sha1
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_lengths(lengths: &[usize]) -> String {
    lengths
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" or ")
}

impl TdoFirmwareError {
    /// Catalogue entries accepted for the failing `(model, role)` under the
    /// active policy, if the failure is not an I/O error.
    #[must_use]
    pub fn accepted(&self) -> Option<&[TdoEntry]> {
        match self {
            Self::MissingRole { accepted, .. }
            | Self::WrongLength { accepted, .. }
            | Self::UnknownHash { accepted, .. }
            | Self::NonStockRefused { accepted, .. }
            | Self::RoleMismatch { accepted, .. }
            | Self::ModelMismatch { accepted, .. } => Some(accepted),
            Self::Io { .. } => None,
        }
    }

    fn write_reason(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRole { model, role, .. } => {
                write!(f, "{} requires a {}", model.name(), role.name())
            }
            Self::WrongLength {
                model,
                role,
                expected,
                actual,
                ..
            } => write!(
                f,
                "{} {} has {actual} bytes; expected {} bytes",
                model.name(),
                role.name(),
                format_lengths(expected)
            ),
            Self::UnknownHash {
                model,
                role,
                observed_sha1,
                observed_len,
                ..
            } => write!(
                f,
                "{} {} ({observed_len} bytes, SHA-1 {observed_sha1}) is not in the 3DO catalogue",
                model.name(),
                role.name()
            ),
            Self::NonStockRefused {
                model,
                role,
                policy,
                observed,
                ..
            } => write!(
                f,
                "{} {} image {} ({}, class: {}) is refused under {} policy",
                model.name(),
                role.name(),
                observed.raw_sha1,
                observed.label,
                observed.class.name(),
                policy.name()
            ),
            Self::RoleMismatch {
                model,
                expected_role,
                observed,
                ..
            } => write!(
                f,
                "{} expected a {}, but image {} ({}) is a {}",
                model.name(),
                expected_role.name(),
                observed.raw_sha1,
                observed.label,
                observed.role.name()
            ),
            Self::ModelMismatch {
                model,
                role,
                observed,
                ..
            } => write!(
                f,
                "{} {} does not accept {} ({}, {}, {})",
                model.name(),
                role.name(),
                observed.raw_sha1,
                observed.label,
                observed.model.name(),
                observed.region.name()
            ),
            Self::Io {
                model,
                role,
                source,
            } => write!(f, "{} {} I/O error: {source}", model.name(), role.name()),
        }
    }
}

impl fmt::Display for TdoFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_reason(f)?;
        if let Some(entries) = self.accepted() {
            write!(f, " (accepted: {})", format_accepted(entries))?;
        }
        Ok(())
    }
}

impl std::error::Error for TdoFirmwareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::MissingRole { .. }
            | Self::WrongLength { .. }
            | Self::UnknownHash { .. }
            | Self::NonStockRefused { .. }
            | Self::RoleMismatch { .. }
            | Self::ModelMismatch { .. } => None,
        }
    }
}

/// Normalized 3DO firmware images in guest ARM60 big-endian byte order.
#[derive(Clone, Eq, PartialEq)]
pub struct TdoFirmware {
    system: Box<[u8]>,
    kanji: Option<Box<[u8]>>,
}

impl TdoFirmware {
    /// Normalized 1 MiB ARM60 big-endian system BIOS (`ROM1`).
    #[must_use]
    pub fn system(&self) -> &[u8] {
        &self.system
    }

    /// Normalized 1 MiB ARM60 big-endian Kanji font ROM (`ROM2`), present on
    /// Japanese model rows only.
    #[must_use]
    pub fn kanji(&self) -> Option<&[u8]> {
        self.kanji.as_deref()
    }

    /// SHA-256 over the normalized guest-order bytes for `role`.
    #[must_use]
    pub fn guest_sha256(&self, role: TdoRole) -> Option<[u8; 32]> {
        let bytes = match role {
            TdoRole::System => Some(&*self.system),
            TdoRole::Kanji => self.kanji.as_deref(),
        };
        bytes.map(|buf| Sha256::digest(buf).into())
    }

    /// Lowercase hex SHA-256 over the normalized guest-order bytes for `role`.
    #[must_use]
    pub fn guest_sha256_hex(&self, role: TdoRole) -> Option<String> {
        self.guest_sha256(role).map(hex_32)
    }
}

impl fmt::Debug for TdoFirmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TdoFirmware")
            .field("system_bytes", &self.system.len())
            .field("kanji_bytes", &self.kanji.as_ref().map(|buf| buf.len()))
            .finish()
    }
}

/// Canonical guest-side identity for a resolved 3DO firmware set.
///
/// Carries [`TdoFirmwareClass`] explicitly so [`TdoFirmwareClass::Stock`],
/// [`TdoFirmwareClass::PatchedNoRsa`], and [`TdoFirmwareClass::OpenFirmware`]
/// always remain distinct in machine and savestate identity, while equivalent
/// raw aliases (such as `panafz1-kanji.bin` and `panafz1j-kanji.bin`) converge
/// onto the same normalized guest SHA-256.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TdoFirmwareIdentity {
    /// Consumer model row.
    pub model: TdoModel,
    /// Effective firmware provenance class (`Stock`, `PatchedNoRsa`, or
    /// `OpenFirmware`).
    pub class: TdoFirmwareClass,
    /// SHA-256 of the normalized 1 MiB system ROM.
    pub system_guest_sha256: [u8; 32],
    /// SHA-256 of the normalized 1 MiB Kanji ROM, on Japanese model rows.
    pub kanji_guest_sha256: Option<[u8; 32]>,
}

/// A validated and normalized 3DO firmware set ready for a core instance.
#[derive(Debug)]
pub struct TdoResolved {
    /// Consumer model row this set was resolved for.
    pub model: TdoModel,
    /// Selection policy used during resolution.
    pub policy: TdoSelectionPolicy,
    /// Identified catalogue entry for the system BIOS (`ROM1`).
    pub system: TdoEntry,
    /// Identified catalogue entry for the Kanji ROM (`ROM2`), on Japanese rows.
    pub kanji: Option<TdoEntry>,
    /// Normalized guest ARM60 big-endian ROM images.
    pub firmware: TdoFirmware,
    /// Canonical guest-side firmware identity.
    pub identity: TdoFirmwareIdentity,
    /// [`CATALOG_REVISION`] at resolution time.
    pub catalogue_revision: u16,
}

impl TdoResolved {
    /// Returns `true` only when every loaded image in this set is official
    /// unmodified retail firmware (`TdoFirmwareClass::Stock`).
    #[must_use]
    pub fn is_stock(&self) -> bool {
        self.system.is_stock() && self.kanji.is_none_or(TdoEntry::is_stock)
    }
}

fn sha1_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn hex_32(digest: [u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn accepted_in(catalogue: &[TdoEntry], request: TdoRequest, role: TdoRole) -> Vec<TdoEntry> {
    if !request.model.roles().contains(&role) {
        return Vec::new();
    }
    catalogue
        .iter()
        .copied()
        .filter(|entry| {
            entry.role == role
                && entry.accepted_by(request.model)
                && request.policy.accepts(role, entry.class)
        })
        .collect()
}

/// Catalogue entries accepted for `(request, role)` in preference order.
#[must_use]
pub fn accepted(request: TdoRequest, role: TdoRole) -> Vec<TdoEntry> {
    accepted_in(CATALOG, request, role)
}

/// Official retail (`Stock`) catalogue entries accepted for `(model, role)` in
/// preference order. Never includes `PatchedNoRsa` or `OpenFirmware`.
#[must_use]
pub fn accepted_stock(model: TdoModel, role: TdoRole) -> Vec<TdoEntry> {
    accepted_in(CATALOG, TdoRequest::stock(model), role)
}

/// Automatically select a stock firmware entry for `(model, role)` from a
/// scanned inventory, independent of filesystem traversal order.
///
/// Never returns `PatchedNoRsa` or `OpenFirmware` entries.
///
/// # Errors
/// Returns [`TdoFirmwareError::MissingRole`] when no eligible stock image is
/// present in `inventory`.
pub fn select_stock(
    model: TdoModel,
    role: TdoRole,
    inventory: &[TdoEntry],
) -> Result<TdoEntry, TdoFirmwareError> {
    select_stock_with(CATALOG, model, role, inventory)
}

fn select_stock_with(
    catalogue: &[TdoEntry],
    model: TdoModel,
    role: TdoRole,
    inventory: &[TdoEntry],
) -> Result<TdoEntry, TdoFirmwareError> {
    let eligible = accepted_in(catalogue, TdoRequest::stock(model), role);
    eligible
        .iter()
        .copied()
        .find(|entry| entry.is_stock() && inventory.contains(entry))
        .ok_or(TdoFirmwareError::MissingRole {
            model,
            role,
            accepted: eligible,
        })
}

fn identify_input(
    catalogue: &[TdoEntry],
    request: TdoRequest,
    role: TdoRole,
    bytes: &[u8],
) -> Result<TdoEntry, TdoFirmwareError> {
    if !role.stored_lengths().contains(&bytes.len()) {
        return Err(TdoFirmwareError::WrongLength {
            model: request.model,
            role,
            expected: role.stored_lengths(),
            actual: bytes.len() as u64,
            accepted: accepted_in(catalogue, request, role),
        });
    }
    let observed_sha1 = sha1_hex(bytes);
    let Some(entry) = catalogue
        .iter()
        .copied()
        .find(|entry| entry.raw_len == bytes.len() && entry.raw_sha1 == observed_sha1)
    else {
        return Err(TdoFirmwareError::UnknownHash {
            model: request.model,
            role,
            observed_sha1,
            observed_len: bytes.len(),
            accepted: accepted_in(catalogue, request, role),
        });
    };
    if entry.role != role {
        return Err(TdoFirmwareError::RoleMismatch {
            model: request.model,
            expected_role: role,
            observed: entry,
            accepted: accepted_in(catalogue, request, role),
        });
    }
    if !request.policy.accepts(role, entry.class) {
        return Err(TdoFirmwareError::NonStockRefused {
            model: request.model,
            role,
            policy: request.policy,
            observed: entry,
            accepted: accepted_in(catalogue, request, role),
        });
    }
    if !entry.accepted_by(request.model) {
        return Err(TdoFirmwareError::ModelMismatch {
            model: request.model,
            role,
            observed: entry,
            accepted: accepted_in(catalogue, request, role),
        });
    }
    Ok(entry)
}

#[expect(
    clippy::chunks_exact_to_as_chunks,
    reason = "Slice as_chunks_mut requires Rust 1.88."
)]
fn normalize(entry: TdoEntry, mut bytes: Vec<u8>) -> Box<[u8]> {
    match entry.transform {
        TdoTransform::Identity => {}
        TdoTransform::PadFfTo1MiB => {
            debug_assert!(bytes.len() <= KANJI_ROM_LEN);
            bytes.resize(KANJI_ROM_LEN, 0xFF);
        }
        TdoTransform::SwapWordBytes => {
            for pair in bytes.chunks_exact_mut(2) {
                pair.swap(0, 1);
            }
        }
        TdoTransform::SwapDwordBytes => {
            for word in bytes.chunks_exact_mut(4) {
                word.reverse();
            }
        }
    }
    bytes.into_boxed_slice()
}

fn effective_class(system: TdoEntry, kanji: Option<TdoEntry>) -> TdoFirmwareClass {
    // System class takes precedence if both roles were ever non-stock with distinct classes.
    if !system.is_stock() {
        return system.class;
    }
    match kanji {
        Some(entry) if !entry.is_stock() => entry.class,
        _ => TdoFirmwareClass::Stock,
    }
}

fn assemble(
    catalogue: &[TdoEntry],
    request: TdoRequest,
    mut fetch: impl FnMut(TdoRole) -> Result<Vec<u8>, TdoFirmwareError>,
) -> Result<TdoResolved, TdoFirmwareError> {
    let system_raw = fetch(TdoRole::System)?;
    let system_entry = identify_input(catalogue, request, TdoRole::System, &system_raw)?;
    let system_bytes = normalize(system_entry, system_raw);
    let system_guest_sha256: [u8; 32] = Sha256::digest(&system_bytes).into();
    debug_assert_eq!(hex_32(system_guest_sha256), system_entry.guest_sha256);

    let (kanji_entry, kanji_bytes, kanji_guest_sha256) = if request.model.requires_kanji() {
        let kanji_raw = fetch(TdoRole::Kanji)?;
        let entry = identify_input(catalogue, request, TdoRole::Kanji, &kanji_raw)?;
        let bytes = normalize(entry, kanji_raw);
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        debug_assert_eq!(hex_32(digest), entry.guest_sha256);
        (Some(entry), Some(bytes), Some(digest))
    } else {
        (None, None, None)
    };

    let identity = TdoFirmwareIdentity {
        model: request.model,
        class: effective_class(system_entry, kanji_entry),
        system_guest_sha256,
        kanji_guest_sha256,
    };
    Ok(TdoResolved {
        model: request.model,
        policy: request.policy,
        system: system_entry,
        kanji: kanji_entry,
        firmware: TdoFirmware {
            system: system_bytes,
            kanji: kanji_bytes,
        },
        identity,
        catalogue_revision: CATALOG_REVISION,
    })
}

/// Resolve raw firmware byte buffers for `request` against [`CATALOG`].
///
/// Roles are checked in [`TdoRole::ALL`] order (`System`, then `Kanji` on
/// Japanese models) so the first failing role is reported.
///
/// # Errors
/// Returns a [`TdoFirmwareError`] identifying the failing role, accepted
/// choices, and failure cause.
pub fn resolve(request: TdoRequest, inputs: TdoInputs) -> Result<TdoResolved, TdoFirmwareError> {
    resolve_with(CATALOG, request, inputs)
}

/// Resolve raw firmware byte buffers under [`TdoSelectionPolicy::StockOnly`].
///
/// # Errors
/// Returns a [`TdoFirmwareError`] if any required role is missing, wrong
/// length, unknown, non-stock, or mismatched for `model`.
pub fn resolve_stock(model: TdoModel, inputs: TdoInputs) -> Result<TdoResolved, TdoFirmwareError> {
    resolve(TdoRequest::stock(model), inputs)
}

fn resolve_with(
    catalogue: &[TdoEntry],
    request: TdoRequest,
    mut inputs: TdoInputs,
) -> Result<TdoResolved, TdoFirmwareError> {
    assemble(catalogue, request, |role| {
        inputs
            .take(role)
            .ok_or_else(|| TdoFirmwareError::MissingRole {
                model: request.model,
                role,
                accepted: accepted_in(catalogue, request, role),
            })
    })
}

/// Identify in-memory bytes by exact raw length and raw SHA-1.
///
/// File names and sizes alone never identify an image. Excluded non-consumer
/// images (such as the 512 KiB arcade BIOS) return `None`.
#[must_use]
pub fn inspect_bytes(bytes: &[u8]) -> Option<TdoEntry> {
    inspect_bytes_in(CATALOG, bytes)
}

fn inspect_bytes_in(catalogue: &[TdoEntry], bytes: &[u8]) -> Option<TdoEntry> {
    let len = bytes.len();
    if !TdoRole::ALL
        .iter()
        .any(|role| role.stored_lengths().contains(&len))
    {
        return None;
    }
    let observed_sha1 = sha1_hex(bytes);
    catalogue
        .iter()
        .copied()
        .find(|entry| entry.raw_len == len && entry.raw_sha1 == observed_sha1)
}

/// Identify a loose file on disk by bounded read, exact raw length, and raw
/// SHA-1.
///
/// Files whose size does not match any consumer 3DO role length (including the
/// 512 KiB non-consumer arcade BIOS) are skipped without reading their payload.
///
/// # Errors
/// Reports filesystem errors opening or reading `path`.
pub fn inspect(path: &Path) -> std::io::Result<Option<TdoEntry>> {
    inspect_in(CATALOG, path)
}

fn inspect_in(catalogue: &[TdoEntry], path: &Path) -> std::io::Result<Option<TdoEntry>> {
    let file = images::open(path)?;
    let len = file.size();
    if !is_stored_length(len) {
        return Ok(None);
    }
    let bytes = images::read_exact(file, len)?;
    Ok(inspect_bytes_in(catalogue, &bytes))
}

/// Read bounded firmware files from host paths and resolve them by exact raw
/// length and raw SHA-1.
///
/// Roles not required by `request.model` (such as `Kanji` on non-Japanese
/// models) are never opened or read.
///
/// # Errors
/// Returns a [`TdoFirmwareError`] describing the first failing role: I/O
/// failure, missing path, wrong file length (checked before reading), unknown
/// hash, non-stock refusal, or role/model mismatch.
pub fn load(request: TdoRequest, paths: TdoPaths<'_>) -> Result<TdoResolved, TdoFirmwareError> {
    load_with(CATALOG, request, paths)
}

fn load_with(
    catalogue: &[TdoEntry],
    request: TdoRequest,
    paths: TdoPaths<'_>,
) -> Result<TdoResolved, TdoFirmwareError> {
    assemble(catalogue, request, |role| {
        let Some(path) = paths.get(role) else {
            return Err(TdoFirmwareError::MissingRole {
                model: request.model,
                role,
                accepted: accepted_in(catalogue, request, role),
            });
        };
        let io_err = |source| TdoFirmwareError::Io {
            model: request.model,
            role,
            source,
        };
        let file = images::open(path).map_err(io_err)?;
        let actual = file.size();
        if !role.stored_lengths().iter().any(|&l| l as u64 == actual) {
            return Err(TdoFirmwareError::WrongLength {
                model: request.model,
                role,
                expected: role.stored_lengths(),
                actual,
                accepted: accepted_in(catalogue, request, role),
            });
        }
        images::read_exact(file, actual).map_err(io_err)
    })
}

/// Whether some role is stored in files of this size.
fn is_stored_length(len: u64) -> bool {
    TdoRole::ALL
        .iter()
        .any(|role| role.stored_lengths().iter().any(|&l| l as u64 == len))
}

/// The catalogued images of the BIOS folder and its ZIP archives, loose files
/// first ([`images::visit`]).
#[must_use]
pub fn scan(folder: &Path) -> Vec<(TdoEntry, PathBuf)> {
    images::scan(folder, is_stored_length, inspect_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;

    fn synthetic(fill: u8, len: usize) -> Vec<u8> {
        let mut bytes = vec![fill; len];
        bytes[..8].copy_from_slice(&[0xE1, 0xA0, 0x00, 0x01, 0x12, 0x34, 0x56, 0x78]);
        bytes
    }

    #[expect(
        clippy::chunks_exact_to_as_chunks,
        reason = "Slice as_chunks_mut requires Rust 1.88."
    )]
    fn swap16(bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        for pair in out.chunks_exact_mut(2) {
            pair.swap(0, 1);
        }
        out
    }

    #[expect(
        clippy::chunks_exact_to_as_chunks,
        reason = "Slice as_chunks_mut requires Rust 1.88."
    )]
    fn swap32(bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        for word in out.chunks_exact_mut(4) {
            word.reverse();
        }
        out
    }

    fn guest_hex(bytes: &[u8]) -> &'static str {
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        hex_32(digest).leak()
    }

    #[derive(Clone, Copy)]
    struct RowSpec {
        label: &'static str,
        model: TdoModel,
        role: TdoRole,
        class: TdoFirmwareClass,
        transform: TdoTransform,
        models: u16,
    }

    fn build_entry(spec: RowSpec, raw: &[u8], guest: &[u8]) -> TdoEntry {
        TdoEntry {
            label: spec.label,
            revision: spec.label,
            model: spec.model,
            region: spec.model.region(),
            chipset: spec.model.chipset(),
            role: spec.role,
            class: spec.class,
            raw_len: raw.len(),
            raw_sha1: sha1_hex(raw).leak(),
            transform: spec.transform,
            guest_sha256: guest_hex(guest),
            models: spec.models,
        }
    }

    fn sys_row(
        label: &'static str,
        model: TdoModel,
        class: TdoFirmwareClass,
        transform: TdoTransform,
        models: u16,
        raw: &[u8],
        guest: &[u8],
    ) -> TdoEntry {
        build_entry(
            RowSpec {
                label,
                model,
                role: TdoRole::System,
                class,
                transform,
                models,
            },
            raw,
            guest,
        )
    }

    fn kanji_row(
        label: &'static str,
        model: TdoModel,
        transform: TdoTransform,
        models: u16,
        raw: &[u8],
        guest: &[u8],
    ) -> TdoEntry {
        build_entry(
            RowSpec {
                label,
                model,
                role: TdoRole::Kanji,
                class: TdoFirmwareClass::Stock,
                transform,
                models,
            },
            raw,
            guest,
        )
    }

    struct Fixture {
        fz1_usa: Vec<u8>,
        fz1_usa_swap16: Vec<u8>,
        fz1_usa_swap32: Vec<u8>,
        fz1_jp: Vec<u8>,
        fz1_jp_norsa: Vec<u8>,
        fz1_jp_open: Vec<u8>,
        kanji_opera: Vec<u8>,
        kanji_opera_trimmed: Vec<u8>,
        kanji_anvil: Vec<u8>,
        catalogue: Vec<TdoEntry>,
    }

    fn fixture_system_rows(f: &Fixture) -> Vec<TdoEntry> {
        use TdoFirmwareClass::{OpenFirmware, PatchedNoRsa, Stock};
        use TdoModel::{PanasonicFz1Japan, PanasonicFz1Usa};
        use TdoTransform::{Identity, SwapDwordBytes, SwapWordBytes};
        vec![
            sys_row(
                "syn-fz1-usa",
                PanasonicFz1Usa,
                Stock,
                Identity,
                FZ1_USA,
                &f.fz1_usa,
                &f.fz1_usa,
            ),
            sys_row(
                "syn-fz1-usa-s16",
                PanasonicFz1Usa,
                Stock,
                SwapWordBytes,
                FZ1_USA,
                &f.fz1_usa_swap16,
                &f.fz1_usa,
            ),
            sys_row(
                "syn-fz1-usa-s32",
                PanasonicFz1Usa,
                Stock,
                SwapDwordBytes,
                FZ1_USA,
                &f.fz1_usa_swap32,
                &f.fz1_usa,
            ),
            sys_row(
                "syn-fz1-jp",
                PanasonicFz1Japan,
                Stock,
                Identity,
                FZ1_JP,
                &f.fz1_jp,
                &f.fz1_jp,
            ),
            sys_row(
                "syn-fz1-jp-norsa",
                PanasonicFz1Japan,
                PatchedNoRsa,
                Identity,
                FZ1_JP,
                &f.fz1_jp_norsa,
                &f.fz1_jp_norsa,
            ),
            sys_row(
                "syn-fz1-jp-open",
                PanasonicFz1Japan,
                OpenFirmware,
                Identity,
                FZ1_JP | FZ1_USA,
                &f.fz1_jp_open,
                &f.fz1_jp_open,
            ),
        ]
    }

    fn fixture_kanji_rows(f: &Fixture) -> Vec<TdoEntry> {
        use TdoModel::{PanasonicFz1Japan, PanasonicFz10JapanAnvil};
        use TdoTransform::{Identity, PadFfTo1MiB};
        vec![
            kanji_row(
                "syn-kanji-opera",
                PanasonicFz1Japan,
                Identity,
                FZ1_JP | SANYO_TRY_JP,
                &f.kanji_opera,
                &f.kanji_opera,
            ),
            kanji_row(
                "syn-kanji-opera-trimmed",
                PanasonicFz1Japan,
                PadFfTo1MiB,
                FZ1_JP | SANYO_TRY_JP,
                &f.kanji_opera_trimmed,
                &f.kanji_opera,
            ),
            kanji_row(
                "syn-kanji-anvil",
                PanasonicFz10JapanAnvil,
                Identity,
                FZ10_JP_ANVIL,
                &f.kanji_anvil,
                &f.kanji_anvil,
            ),
        ]
    }

    fn fixture() -> Fixture {
        let fz1_usa = synthetic(0x11, SYSTEM_ROM_LEN);
        let fz1_usa_swap16 = swap16(&fz1_usa);
        let fz1_usa_swap32 = swap32(&fz1_usa);
        let fz1_jp = synthetic(0x22, SYSTEM_ROM_LEN);
        let fz1_jp_norsa = synthetic(0x33, SYSTEM_ROM_LEN);
        let fz1_jp_open = synthetic(0x44, SYSTEM_ROM_LEN);

        let mut kanji_opera = vec![0xFF; KANJI_ROM_LEN];
        kanji_opera[..KANJI_ROM_TRIMMED_LEN].fill(0x55);
        kanji_opera[..4].copy_from_slice(&[0x4B, 0x41, 0x4E, 0x4A]);
        let kanji_opera_trimmed = kanji_opera[..KANJI_ROM_TRIMMED_LEN].to_vec();
        let kanji_anvil = synthetic(0x66, KANJI_ROM_LEN);

        let mut out = Fixture {
            fz1_usa,
            fz1_usa_swap16,
            fz1_usa_swap32,
            fz1_jp,
            fz1_jp_norsa,
            fz1_jp_open,
            kanji_opera,
            kanji_opera_trimmed,
            kanji_anvil,
            catalogue: Vec::new(),
        };
        let mut catalogue = fixture_system_rows(&out);
        catalogue.extend(fixture_kanji_rows(&out));
        out.catalogue = catalogue;
        out
    }

    #[test]
    fn resolves_exact_stock_system_and_paired_kanji_including_trimmed_alias() {
        let f = fixture();
        let usa = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoInputs {
                system: Some(f.fz1_usa.clone()),
                kanji: None,
            },
        )
        .unwrap();
        assert!(usa.is_stock());
        assert_eq!(usa.identity.class, TdoFirmwareClass::Stock);
        assert_eq!(usa.firmware.system(), f.fz1_usa.as_slice());
        assert!(usa.kanji.is_none());
        assert!(usa.firmware.kanji().is_none());
        assert_eq!(usa.identity.kanji_guest_sha256, None);
        assert_eq!(usa.catalogue_revision, CATALOG_REVISION);

        let jp_full = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Japan),
            TdoInputs {
                system: Some(f.fz1_jp.clone()),
                kanji: Some(f.kanji_opera.clone()),
            },
        )
        .unwrap();
        let jp_trimmed = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Japan),
            TdoInputs {
                system: Some(f.fz1_jp.clone()),
                kanji: Some(f.kanji_opera_trimmed.clone()),
            },
        )
        .unwrap();
        assert!(jp_full.is_stock() && jp_trimmed.is_stock());
        assert_eq!(jp_full.identity, jp_trimmed.identity);
        assert_eq!(jp_trimmed.firmware.kanji(), Some(f.kanji_opera.as_slice()));
        assert!(!jp_full.kanji.unwrap().is_alias());
        assert!(jp_trimmed.kanji.unwrap().is_alias());
        assert_eq!(
            jp_trimmed.firmware.guest_sha256_hex(TdoRole::Kanji),
            Some(jp_full.kanji.unwrap().guest_sha256.to_owned())
        );
    }

    #[test]
    fn normalizes_catalogued_byte_order_aliases_and_rejects_uncatalogued_swaps() {
        let f = fixture();
        let req = TdoRequest::stock(TdoModel::PanasonicFz1Usa);
        let canonical = resolve_with(
            &f.catalogue,
            req,
            TdoInputs {
                system: Some(f.fz1_usa.clone()),
                kanji: None,
            },
        )
        .unwrap();
        let alias16 = resolve_with(
            &f.catalogue,
            req,
            TdoInputs {
                system: Some(f.fz1_usa_swap16.clone()),
                kanji: None,
            },
        )
        .unwrap();
        let alias32 = resolve_with(
            &f.catalogue,
            req,
            TdoInputs {
                system: Some(f.fz1_usa_swap32.clone()),
                kanji: None,
            },
        )
        .unwrap();
        assert_eq!(canonical.identity, alias16.identity);
        assert_eq!(canonical.identity, alias32.identity);
        assert_eq!(alias16.firmware.system(), f.fz1_usa.as_slice());
        assert_eq!(alias32.firmware.system(), f.fz1_usa.as_slice());
        assert_eq!(alias16.system.transform, TdoTransform::SwapWordBytes);
        assert_eq!(alias32.system.transform, TdoTransform::SwapDwordBytes);

        // Uncatalogued swapped bytes for fz1_jp MUST be rejected, never auto-swapped.
        let uncatalogued_s16 = swap16(&f.fz1_jp);
        let err = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Japan),
            TdoInputs {
                system: Some(uncatalogued_s16),
                kanji: Some(f.kanji_opera.clone()),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            TdoFirmwareError::UnknownHash {
                role: TdoRole::System,
                observed_len: SYSTEM_ROM_LEN,
                ..
            }
        ));

        // Uncatalogued 933,636-byte buffer MUST be rejected, never auto-padded.
        let uncatalogued_trimmed = vec![0x77; KANJI_ROM_TRIMMED_LEN];
        let err = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Japan),
            TdoInputs {
                system: Some(f.fz1_jp.clone()),
                kanji: Some(uncatalogued_trimmed),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            TdoFirmwareError::UnknownHash {
                role: TdoRole::Kanji,
                observed_len: KANJI_ROM_TRIMMED_LEN,
                ..
            }
        ));
    }

    #[test]
    fn non_stock_images_are_never_auto_selected_or_accepted_as_stock() {
        let f = fixture();
        let norsa_entry = f.catalogue[4];
        let open_entry = f.catalogue[5];
        assert_eq!(norsa_entry.class, TdoFirmwareClass::PatchedNoRsa);
        assert_eq!(open_entry.class, TdoFirmwareClass::OpenFirmware);

        // Inventory with only non-stock images must never satisfy stock auto-selection.
        let err = select_stock_with(
            &f.catalogue,
            TdoModel::PanasonicFz1Japan,
            TdoRole::System,
            &[norsa_entry, open_entry],
        )
        .unwrap_err();
        assert!(matches!(
            err,
            TdoFirmwareError::MissingRole {
                model: TdoModel::PanasonicFz1Japan,
                role: TdoRole::System,
                ..
            }
        ));

        // StockOnly refuses both PatchedNoRsa and OpenFirmware.
        for (bytes, expected_class) in [
            (&f.fz1_jp_norsa, TdoFirmwareClass::PatchedNoRsa),
            (&f.fz1_jp_open, TdoFirmwareClass::OpenFirmware),
        ] {
            let err = resolve_with(
                &f.catalogue,
                TdoRequest::stock(TdoModel::PanasonicFz1Japan),
                TdoInputs {
                    system: Some(bytes.clone()),
                    kanji: Some(f.kanji_opera.clone()),
                },
            )
            .unwrap_err();
            assert!(
                matches!(
                    err,
                    TdoFirmwareError::NonStockRefused {
                        policy: TdoSelectionPolicy::StockOnly,
                        observed,
                        ..
                    } if observed.class == expected_class
                ),
                "unexpected error: {err}"
            );
            assert!(
                err.to_string()
                    .contains("is refused under stock-only policy")
            );
        }
    }

    #[test]
    fn non_stock_opt_in_is_isolated_and_preserves_distinct_identity_class() {
        let f = fixture();
        let allow_norsa = TdoRequest {
            model: TdoModel::PanasonicFz1Japan,
            policy: TdoSelectionPolicy::AllowPatchedNoRsa,
        };
        let allow_open = TdoRequest {
            model: TdoModel::PanasonicFz1Japan,
            policy: TdoSelectionPolicy::AllowOpenFirmware,
        };
        let norsa_inputs = TdoInputs {
            system: Some(f.fz1_jp_norsa.clone()),
            kanji: Some(f.kanji_opera.clone()),
        };
        let open_inputs = TdoInputs {
            system: Some(f.fz1_jp_open.clone()),
            kanji: Some(f.kanji_opera.clone()),
        };

        // Cross-policy isolation: AllowPatchedNoRsa refuses OpenFirmware and vice versa.
        assert!(matches!(
            resolve_with(&f.catalogue, allow_norsa, open_inputs.clone()).unwrap_err(),
            TdoFirmwareError::NonStockRefused { .. }
        ));
        assert!(matches!(
            resolve_with(&f.catalogue, allow_open, norsa_inputs.clone()).unwrap_err(),
            TdoFirmwareError::NonStockRefused { .. }
        ));

        // Explicit opt-in resolves with distinct identity class and is_stock() == false.
        let norsa = resolve_with(&f.catalogue, allow_norsa, norsa_inputs).unwrap();
        let open = resolve_with(&f.catalogue, allow_open, open_inputs).unwrap();
        assert!(!norsa.is_stock() && !open.is_stock());
        assert_eq!(norsa.identity.class, TdoFirmwareClass::PatchedNoRsa);
        assert_eq!(open.identity.class, TdoFirmwareClass::OpenFirmware);
        assert_ne!(norsa.identity, open.identity);
    }

    #[test]
    fn reports_missing_wrong_length_and_unknown_hash_diagnostics() {
        let f = fixture();

        let missing_sys = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoInputs::default(),
        )
        .unwrap_err();
        assert!(matches!(
            missing_sys,
            TdoFirmwareError::MissingRole {
                role: TdoRole::System,
                ..
            }
        ));
        assert!(missing_sys.to_string().contains("requires a system ROM"));
        assert!(missing_sys.source().is_none());

        let missing_kanji = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Japan),
            TdoInputs {
                system: Some(f.fz1_jp.clone()),
                kanji: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            missing_kanji,
            TdoFirmwareError::MissingRole {
                role: TdoRole::Kanji,
                ..
            }
        ));
        assert!(missing_kanji.to_string().contains("requires a Kanji ROM"));

        // 512 KiB non-consumer arcade BIOS size is rejected as WrongLength.
        let wrong_len = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoInputs {
                system: Some(vec![0; ARCADE_BIOS_LEN]),
                kanji: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            wrong_len,
            TdoFirmwareError::WrongLength {
                role: TdoRole::System,
                actual: 524_288,
                ..
            }
        ));
        assert!(wrong_len.to_string().contains("524288 bytes"));

        // Exact size with uncatalogued bytes is rejected as UnknownHash.
        let unknown = resolve_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoInputs {
                system: Some(vec![0xAA; SYSTEM_ROM_LEN]),
                kanji: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            unknown,
            TdoFirmwareError::UnknownHash {
                role: TdoRole::System,
                ..
            }
        ));
        assert!(unknown.to_string().contains("not in the 3DO catalogue"));
    }

    #[test]
    fn reports_role_and_model_mismatch_diagnostics() {
        let f = fixture();
        let jp = TdoRequest::stock(TdoModel::PanasonicFz1Japan);

        let role_sys = resolve_with(
            &f.catalogue,
            jp,
            TdoInputs {
                system: Some(f.kanji_opera.clone()),
                kanji: Some(f.kanji_opera.clone()),
            },
        )
        .unwrap_err();
        assert!(matches!(
            role_sys,
            TdoFirmwareError::RoleMismatch { expected_role: TdoRole::System, observed, .. }
                if observed.role == TdoRole::Kanji
        ));
        assert!(role_sys.to_string().contains("expected a system ROM"));

        let role_kanji = resolve_with(
            &f.catalogue,
            jp,
            TdoInputs {
                system: Some(f.fz1_jp.clone()),
                kanji: Some(f.fz1_jp.clone()),
            },
        )
        .unwrap_err();
        assert!(matches!(
            role_kanji,
            TdoFirmwareError::RoleMismatch { expected_role: TdoRole::Kanji, observed, .. }
                if observed.role == TdoRole::System
        ));

        let model_sys = resolve_with(
            &f.catalogue,
            jp,
            TdoInputs {
                system: Some(f.fz1_usa.clone()),
                kanji: Some(f.kanji_opera.clone()),
            },
        )
        .unwrap_err();
        assert!(matches!(
            model_sys,
            TdoFirmwareError::ModelMismatch { model: TdoModel::PanasonicFz1Japan, role: TdoRole::System, observed, .. }
                if observed.model == TdoModel::PanasonicFz1Usa
        ));
        assert!(model_sys.to_string().contains("does not accept"));

        let model_kanji = resolve_with(
            &f.catalogue,
            jp,
            TdoInputs {
                system: Some(f.fz1_jp.clone()),
                kanji: Some(f.kanji_anvil.clone()),
            },
        )
        .unwrap_err();
        assert!(matches!(
            model_kanji,
            TdoFirmwareError::ModelMismatch { model: TdoModel::PanasonicFz1Japan, role: TdoRole::Kanji, observed, .. }
                if observed.chipset == TdoChipset::Anvil
        ));
    }

    #[test]
    fn never_matches_by_filename_or_size_alone_and_loads_bounded_files() {
        let f = fixture();
        let dir = tempfile::tempdir().unwrap();

        // A file literally named "panafz1.bin" with the right size but wrong bytes must fail.
        let fake_named = dir.path().join("panafz1.bin");
        std::fs::write(&fake_named, vec![0x99; SYSTEM_ROM_LEN]).unwrap();
        assert!(inspect_in(&f.catalogue, &fake_named).unwrap().is_none());
        let err = load_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoPaths {
                system: Some(&fake_named),
                kanji: None,
            },
        )
        .unwrap_err();
        assert!(matches!(err, TdoFirmwareError::UnknownHash { .. }));

        // Valid files under arbitrary names succeed by hash alone.
        let sys_path = dir.path().join("arbitrary-name-1.dat");
        let kanji_path = dir.path().join("arbitrary-name-2.dat");
        std::fs::write(&sys_path, &f.fz1_jp).unwrap();
        std::fs::write(&kanji_path, &f.kanji_opera_trimmed).unwrap();
        assert_eq!(
            inspect_in(&f.catalogue, &kanji_path)
                .unwrap()
                .unwrap()
                .label,
            "syn-kanji-opera-trimmed"
        );
        let resolved = load_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Japan),
            TdoPaths {
                system: Some(&sys_path),
                kanji: Some(&kanji_path),
            },
        )
        .unwrap();
        assert_eq!(resolved.firmware.kanji(), Some(f.kanji_opera.as_slice()));

        // Missing host file produces TdoFirmwareError::Io with Error::source().
        let absent = dir.path().join("missing.bin");
        let err = load_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoPaths {
                system: Some(&absent),
                kanji: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            TdoFirmwareError::Io {
                role: TdoRole::System,
                ..
            }
        ));
        assert!(err.source().is_some());

        // Excluded 512 KiB arcade BIOS size is skipped by inspect and rejected by load.
        let arcade_sized = dir.path().join("3do_arcade_saot.bin");
        std::fs::write(&arcade_sized, vec![0x00; ARCADE_BIOS_LEN]).unwrap();
        assert!(inspect_in(&f.catalogue, &arcade_sized).unwrap().is_none());
        let err = load_with(
            &f.catalogue,
            TdoRequest::stock(TdoModel::PanasonicFz1Usa),
            TdoPaths {
                system: Some(&arcade_sized),
                kanji: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            TdoFirmwareError::WrongLength {
                actual: 524_288,
                ..
            }
        ));
    }

    #[test]
    fn real_catalogue_invariants_hold() {
        assert_eq!(CATALOG.len(), 12);
        let stock_sys = CATALOG
            .iter()
            .filter(|e| e.role == TdoRole::System && e.class == TdoFirmwareClass::Stock)
            .count();
        let stock_kanji = CATALOG
            .iter()
            .filter(|e| e.role == TdoRole::Kanji && e.class == TdoFirmwareClass::Stock)
            .count();
        let patched_norsa = CATALOG
            .iter()
            .filter(|e| e.class == TdoFirmwareClass::PatchedNoRsa)
            .count();
        assert_eq!(stock_sys, 6);
        assert_eq!(stock_kanji, 3);
        assert_eq!(patched_norsa, 3);

        let mut sha1s: Vec<_> = CATALOG.iter().map(|e| e.raw_sha1).collect();
        sha1s.sort_unstable();
        sha1s.dedup();
        assert_eq!(sha1s.len(), CATALOG.len());

        let mut labels: Vec<_> = CATALOG.iter().map(|e| e.label).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), CATALOG.len());

        for entry in CATALOG {
            assert_eq!(entry.raw_sha1.len(), 40, "{}", entry.label);
            assert!(
                entry
                    .raw_sha1
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{}",
                entry.label
            );
            assert_eq!(entry.guest_sha256.len(), 64, "{}", entry.label);
            assert!(
                entry
                    .guest_sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{}",
                entry.label
            );
            assert!(entry.role.stored_lengths().contains(&entry.raw_len));
            assert_eq!(entry.region, entry.model.region());
            assert_eq!(entry.chipset, entry.model.chipset());
            assert!(entry.accepted_by(entry.model));
        }

        // Excluded non-consumer arcade BIOS must never appear in CATALOG.
        assert!(
            !CATALOG
                .iter()
                .any(|e| e.raw_sha1 == "520d3d1b5897800af47f92efd2444a26b7a7dead")
        );

        // panafz1-kanji.bin and panafz1j-kanji.bin converge to the same guest SHA-256.
        let full = CATALOG
            .iter()
            .find(|e| e.label == "panafz1j-kanji.bin")
            .unwrap();
        let trimmed = CATALOG
            .iter()
            .find(|e| e.label == "panafz1-kanji.bin")
            .unwrap();
        assert_eq!(full.guest_sha256, trimmed.guest_sha256);
        assert_ne!(full.raw_sha1, trimmed.raw_sha1);
        assert_eq!(trimmed.transform, TdoTransform::PadFfTo1MiB);

        // No patched -norsa image is ever returned by accepted_stock.
        for model in TdoModel::ALL {
            for role in TdoRole::ALL {
                assert!(
                    accepted_stock(model, role)
                        .iter()
                        .all(|entry| entry.is_stock()),
                    "{model:?} {role:?}"
                );
            }
        }
    }
}
