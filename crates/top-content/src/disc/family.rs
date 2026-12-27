// SPDX-License-Identifier: MPL-2.0
//! Shared disc-family identification — the one post-import resolver shared by library scan, desktop launch, headless and libretro paths.
//!
//! # Used in
//!
//! Host disc import for console family selection. The CD-i signatures are in
//! `family/cdi.rs`, `PlayStation` and Saturn in `family/boot.rs`, and the PC-FX boot
//! record in `family/pcfx.rs`. The Neo Geo CD drive contract is in `crates/top-core/src/ngcd/drive.rs`; the
//! 3DO Opera filesystem validator is in `crates/top-content/src/disc/operafs.rs`.
//!
//! # Overview
//!
//! A valid ISO 9660 volume and root `IPL.TXT` are the Neo Geo CD signal;
//! `SEGADISCSYSTEM` marks a Sega CD disc; a validated version-1 Opera volume
//! label and coherent root directory chain mark a 3DO disc (ADR-0026 / #674).
//! The resolver classifies media and does not execute any console BIOS.
//!
//! # Behaviour and quirks
//!
//! ## 6. Disc family identification
//!
//! **Project policy.** Run one resolver after opening a normalized disc in the
//! library, desktop launch, headless and libretro paths. Read logical data
//! payloads relative to INDEX 01, stopping at the end of each data program.
//! Sega CD, Neo Geo CD and 3DO retain the single data track 1 rule.
//! A valid ISO 9660 volume and root `IPL.TXT` are the Neo Geo CD signal.
//! Check directory extents and volume
//! bounds, strip ISO file-version suffixes for lookup, and recognize the IPL
//! record shape (8.3 file, bank and hex offset, CR/LF and terminating `$1A`).
//! Check `ABS.TXT`, `BIB.TXT` and `CPY.TXT` and PVD file references as boot
//! diagnostics. Their contents or spelling alone cannot identify the platform
//! or prove protection. The desk's otherwise identical Hong Kong 97 boot fell
//! through to CD-player mode in MAME 0.285 without the three ancillary entries.
//! Both owner projects package those files with IPL. This supports a
//! high-confidence family probe plus a separate loader diagnostic, with
//! board-specific minimum boot requirements still [U-0716]. \[1], \[2]
//! (**single-source (`NeoGeoDev`)**), Desk `neo-geo-cd.md:26-43` and Hong Kong 97
//! `docs/verification.md:26-29` (**single-source (owner, emulator-measured)**),
//! FMV player `Makefile:55-70` and Hong Kong 97 `tools/mkipl.py:31-44`,
//! `tools/mkdisc.py:57-76`.
//!
//! Read `SEGADISCSYSTEM` from the Mega CD boot sector payload (at byte 0,
//! equivalent to raw Mode 1 offset 16). Keep 32X CD composition checks in the
//! Sega resolver. A generic `.iso`, CUE, CHD, Mode 1 sync and the `CD001`
//! volume marker establish a container/format only. For competing signatures,
//! retain every candidate and require explicit family selection. For
//! valid unidentified data, offer explicit launch and let the BIOS decide. An
//! audio-only disc is neutral and can be presented to the selected CD player
//! without a game IPL. Booting with an empty drive uses explicit board
//! selection. The resolver classifies media and does not execute either BIOS.
//! Current code `crates/top-content/src/classify.rs:26-52,83-93` at `c08cb917`
//! is a prefix probe, not a substitute for this resolver. Mega CD boot contract
//! — the Mega CD boot spec (`crates/top-core/src/mcd/bios.rs`), \[3] §§8–9, M-NGCD
//! plan (ADR-0016 scope).
//!
//! ### 32X CD discs within the Sega family (#2126)
//!
//! Every 32X CD disc is a Sega CD disc first: `SEGADISCSYSTEM` at `$000`.
//! Two rules on the ID block of that sector tell which console it wants.
//! The 32X CD composition spec, note 14, covers what happens after that.
//!
//! 1. **Designation.** A disc announces itself as 32X CD with `SEGA 32X`,
//!    space padded to 16 bytes, at `$100`. This is what homebrew should
//!    write.
//! 2. **Known releases.** Some retail pressings say `SEGA GENESIS` there.
//!    [`X32CD_RELEASES`] lists the ID fields that single them out. Every
//!    field of an entry must match. A code that the Mega-CD release shares
//!    never decides alone.
//!
//! Anything else stays a plain Mega-CD disc here. Usual CD loaders for
//! homebrew leave no 32X mark in the boot area. No static rule covers them:
//! a `MARS` string elsewhere in the data track is weak evidence, and finding
//! it means a read of the whole track at import.
//!
//! What the program does settles those discs (#4461). A 32X CD program must
//! find the adapter before it can use it, so the main 68000 reads the
//! identification at `$A130EC–$A130EF` or accesses the adapter control
//! register at `$A15100`. Without the adapter the first address floats inside
//! the `/TIME` select, and nothing acknowledges the second
//! (`crates/top-md/src/decode.rs`). A Mega CD session reports the first such
//! access once (`EffectKind::X32Sought`), and the desktop starts the disc
//! again on the 32X CD and keeps the answer. The player's "Disc system"
//! choice wins over all of this (`apps/top-app/src/disc_target.rs`).
//!
//! **Firmware survey (measured, 2026-12-25).** Retail firmware must not look
//! for a 32X, or every disc would restart. None of 24 firmware images (20 for
//! the Mega CD, 4 for the `LaserActive`) contains the absolute address of the
//! identification or of the control register. The test
//! `no_retail_firmware_looks_for_a_32x` (`apps/top-app/tests/mdcd.rs`) boots
//! the Mega CD images given to it with no disc, an audio CD and a data disc.
//! Its data disc is authored and has no Sega security block, so it does not
//! show what the firmware does after it accepts a disc.
//!
//! **Survey (measured, high confidence for the listed images).** ID blocks
//! read on 2026-12-23 from 60 images, 20 of them 32X CD. Source: the Redump
//! image names say which release each one is. Digits in parentheses count
//! discs with the same fields. `MD` is `SEGA MEGA DRIVE`, `GEN` is
//! `SEGA GENESIS`. Dates omit the `(C)` and company field, so they start at
//! `$118`. Codes omit the leading `GM`, so they start at `$183`.
//!
//! ```text
//! Release                         $100      Date $110  Code $180    Volume $010
//! 32X CD
//! Corpse Killer USA               SEGA 32X  1994.DEC   T-16201F-00  CRPSKLLR32X
//! Corpse Killer Europe            SEGA 32X  1995.FEB   T-16201F-50  CRPSKLLR32X
//! Night Trap USA (2)              SEGA 32X  1994.DEC   T-16202F-00  NIGHT TRAP
//! Night Trap Europe (2)           SEGA 32X  1995.JAN   T-16202F-50  NIGHT TRAP
//! Supreme Warrior USA (2)         SEGA 32X  1995.JAN   T-16203F-00  SUPWAR32X01, 02
//! Supreme Warrior Europe (2)      SEGA 32X  1995.FEB   T-16203F-50  SUPWAR32X01, 02
//! Slam City Europe (4)            SEGA 32X  1995.FEB   T-16204F-50  SLAM CITY 1 to 4
//! Slam City USA (4)               GEN       1995.FEB   T-16204F-00  SLAM CITY 1 to 4
//! Fahrenheit USA, disc 2          GEN       1995.MAR   MK-4438 -00  FAHRENHEIT
//! Surgical Strike Brazil          GEN       1995.SEP   MK-4435 -00  S_STRIKE32X
//! Mega-CD
//! Corpse Killer USA               GEN       1994.NOV   T-162055-00  CORPSKILLER
//! Corpse Killer Europe            MD        1995.FEB   T-162055-50  CORPSEKILLR
//! Night Trap USA (3)              MD        1992.SEP   T-04903-01   NIGHT TRAP
//! Night Trap USA, rerelease (4)   GEN       1994.DEC   T-162105-00  NIGHT TRAP
//! Night Trap Europe (2)           MD        1993.APR   MK-4903 -00  NIGHT TRAP
//! Night Trap France (2)           MD        1994.APR   MK-4903 -00  NIGHT TRAP
//! Night Trap Japan, and demo (3)  MD        1993.OCT   G-6025  -00  NIGHT TRAP
//! Supreme Warrior USA (2)         GEN       1994.NOV   T-162045-00  SUPWARRIOR1, 2
//! Supreme Warrior Europe (2)      GEN       1995.FEB   T-162045-50  SUPWARRIOR1, 2
//! Slam City USA (7)               GEN       1994.NOV   T-162035-00  SLAM CITY 1 to 4
//! Slam City Europe (4)            GEN       1995.FEB   T-162035-50  SLAM CITY 1 to 4
//! Slam City Europe, demo          GEN       1994.NOV   T-162035-50  SLAM DEMO
//! Fahrenheit USA, disc 1          GEN       1995.FEB   MK-4438 -00  FAHRENHEIT
//! Fahrenheit Europe               MD        1995.MAR   MK-4438 -00  FAHRENHEIT
//! Fahrenheit France               MD        1995.MAR   MK-4438 -09  FAHRENHEIT
//! Fahrenheit Japan                MD        1995.MAR   G-6043       FAHRENHEIT
//! Surgical Strike USA (2)         GEN       1995.MAR   MK-4435 -00  S_STRIKE
//! Surgical Strike Europe          MD        1995.MAR   MK-4435 -00  S_STRIKE
//! Surgical Strike Japan           MD        1995.NOV   G-6044  -00  S_STRIKE
//! ```
//!
//! The designation alone finds 14 of the 20 32X CD discs and no Mega-CD
//! disc. Digital Pictures gave the 32X CD editions codes ending in `F`,
//! which no Mega-CD edition uses. Sega reused the Mega-CD code, so
//! Surgical Strike needs its volume name and Fahrenheit its date and
//! designation. The set of six titles agrees with a public list \[5]
//! (**single-source**). The codes were read from the discs and not
//! cross-checked against a catalogue. U-0807 keeps what is still open.
//!
//! ### PC Engine CD probe (S-PCE-CD, #493)
//!
//! 1. Read the second program sector of every Mode 1 data track. The full
//!    normalized block contains the 128-byte boot record. The licensed
//!    marker is the 23 bytes at offset 32. Firmware validates the boot extent
//!    separately. Evidence can occur after an audio track. \[4]
//! 2. Games Express requires a data track 1. At disc LBA 16 require either
//!    the Games Express marker at offset 8 or the ISO marker plus a matching
//!    CRC-32 of the entire LBA 20 user payload. The windows are bounded by
//!    track 1's program, which begins at disc LBA 0. A missing block provides
//!    no evidence. A failed provider read remains an import error. \[4]
//!
//! ## 7. Jaguar CD probe (S-JAG-MEDIA, #566)
//!
//! 1. **Boot-track location (official, [JG1]).** The first track of the
//!    second session carries the boot header in audio-type raw sectors.
//!    Atari's guide numbers that session 1. The session-aware manifest
//!    numbers it 2. Find the track through the validated TOC, regardless of
//!    its disc-wide track number or whether later sessions exist. Two
//!    audio sessions provide weak evidence ([JG2], single-source audit).
//!    An extension, filename, gap length, catalogue hit or audio flag alone
//!    cannot establish a Jaguar candidate.
//!
//! 2. **Bounded marker (project policy, [JG1], [JG3]).** On that first
//!    track of session 2, inspect at most the last stored INDEX 00 sector
//!    immediately adjacent to INDEX 01 and the first 32 stored program
//!    sectors, stopping at program end. Match the complete 32 bytes
//!    `ATARI APPROVED DATA HEADER ATRI ` (the final byte is ASCII space,
//!    the boot track's sequence value). Compare in Jaguar word order, with
//!    a reversible adjacent-byte swap from the raw BIN view defined in
//!    `model.rs`. Match at 16-bit offsets relative to the raw sector stream,
//!    including a match across consecutive stored sector boundaries. Reset
//!    the match at any unavailable, synthesized or non-audio-type extent.
//!    Propagate a provider I/O or integrity fault through the resolver.
//!    The 33-sector ceiling is a probe budget. The official header includes
//!    a sync preamble, but the probe uses the full marker alone so a missing
//!    preamble can still produce evidence when the marker survives. The
//!    reference reports both pair order and a truncated preamble near
//!    INDEX 01 (single-source, [JG3]). Neither the probe nor its classifier
//!    changes media bytes or determines authentication or bootability.
//!
//! 3. **Shared decision (project policy, [JG4]).** Scan and open run this
//!    probe on the same admitted timeline, before an audio-only early
//!    return. Run applicable family probes independently so a Jaguar match
//!    can coexist with evidence from a data-track probe. Legacy probes
//!    retain their own layout requirements. The current candidate set
//!    already holds Sega CD, Neo Geo CD and 3DO. Add Jaguar CD and retain
//!    every positive candidate once in stable order, with Jaguar CD after
//!    3DO. Return Identified for one strong candidate and typed Ambiguous
//!    for two or more. Preserve `AudioOnly`, `Unidentified` and `Empty` when
//!    appropriate. A missing marker, exhausted window or unresolved
//!    session placement yields no automatic Jaguar candidate. Retain the
//!    relevant diagnostics, including missing per-session geometry.
//!    Explicit Jaguar CD selection mounts an admitted audio CD in the CD
//!    player or starts with an empty drive. It resolves family ambiguity
//!    independently of the probe and cannot bypass media validation.
//!    Firmware and drive behaviour are specified in
//!    [S-JAG-CD #562](https://github.com/Tower-of-Power/topemu/issues/562).
//!
//! ### Jaguar CD probe known unknown
//!
//! - U-2871 (unknown, [JG1], [JG3]) — Coverage of the bounded marker probe
//!   for unusual masters and damaged dumps. Measure marker offsets and
//!   representations on verified pressings and compare with known-good
//!   boot captures. Until then keep explicit family selection available.
//!
//! ### Jaguar CD probe references
//!
//! - [JG1] Atari Corp., Jaguar CD-ROM developer manual (1995 scanned
//!   edition, no revision shown in the public transcription), §§1 and 6.
//!   [Atari Jaguar Developer Reference, Disc & Data Format](https://asterick.github.io/jag-docs/cdrom/data-format.html).
//! - [JG2] [P0 Jaguar CD media audit, 2026-12-21](https://github.com/Tower-of-Power/topemu/issues/533#issuecomment-7927308833).
//! - [JG3] Virtual Jaguar libretro v3.16.0, `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//!   [`src/cd/cdintf.c:668–690,1148–1159`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/cd/cdintf.c),
//!   [`docs/cd-known-issues.md:142–159`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/docs/cd-known-issues.md#L142-L159).
//! - [JG4] `TopEmu` baseline `4690edb6`, `crates/top-content/src/disc/family.rs:78–83,104–218,266–340`,
//!   `crates/top-content/src/disc/import_stream.rs:90–118` and
//!   `crates/top-content/src/disc/chd.rs:1111–1158`.
//!
//! [JG1]: https://asterick.github.io/jag-docs/cdrom/data-format.html
//! [JG2]: https://github.com/Tower-of-Power/topemu/issues/533#issuecomment-7927308833
//! [JG3]: https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/cd/cdintf.c
//! [JG4]: https://github.com/Tower-of-Power/topemu/blob/4690edb6/crates/top-content/src/disc/family.rs
//!
//! # Known unknowns
//!
//! - [U-0716] — mechanism states and boot
//! - [U-0807] — 32X CD pressings and homebrew that no rule recognizes
//!
//! # References
//!
//! 1. IPL file, [IPL
//!    file](https://wiki.neogeodev.org/index.php?title=IPL_file&oldid=5748)
//!
//! 2. Game CD structure, [Game CD
//!    structure](https://wiki.neogeodev.org/index.php?title=Game_CD_structure&oldid=9271)
//!
//! 3. ECMA-119,
//!    [ECMA-119](https://ecma-international.org/publications-and-standards/standards/ecma-119/)
//!
//! 4. PC Engine CD board spec, section 12,
//!    `crates/top-core/src/pce/cd/board.rs:115–153` (PR #1587).
//!    U-1673 tracks coverage of Games Express pressings.
//!
//! 5. [List of 32X games](https://en.wikipedia.org/wiki/List_of_32X_games),
//!    rows marked as requiring the Sega CD, read 2026-12-23.
//!
//! [U-0716]: archived source
//! [U-0807]: <https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-0807-32xcd-identification.md>
use super::operafs::{self, OperaProbe};
use super::{DiscError, ErrorKind, ResidentDisc};
use top_core::{
    Frame, SectorKind,
    iso9660::{BLOCK, Block, DataTrack, Error as ProbeError, Extent, basename, primary_volume},
};
use top_disc::mode2::{self, Form, SectorFormat};
mod boot;
pub use boot::dreamcast_boot_sector;
pub(super) mod cdi;
pub use cdi::CdiEvidence;
mod pce_cd;
pub use pce_cd::{GamesExpressEvidence, PceCdEvidence};
mod pcfx;
pub use pcfx::{PcfxBoard, PcfxBootRecord, PcfxBootVerdict, PcfxDisc, PcfxRecordFault};

const SEGA: &[u8] = b"SEGADISCSYSTEM";
const ANCILLARY: [(&[u8], usize); 3] = [(b"ABS.TXT", 739), (b"BIB.TXT", 776), (b"CPY.TXT", 702)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscFamily {
    Sega,
    NeoGeoCd,
    Tdo,
    JaguarCd,
    PceCd,
    PcFx,
    Cdi,
    PlayStation,
    Saturn,
    Dreamcast,
    Marty,
    Pippin,
}

impl DiscFamily {
    const ALL: &'static [Self] = &[
        Self::Sega,
        Self::NeoGeoCd,
        Self::Tdo,
        Self::JaguarCd,
        Self::PceCd,
        Self::PcFx,
        Self::Cdi,
        Self::PlayStation,
        Self::Saturn,
        Self::Dreamcast,
        Self::Marty,
        Self::Pippin,
    ];

    const fn bit(self) -> u128 {
        1 << (self as u32)
    }

    /// Human-readable disc family label for host diagnostics and prompts.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sega => "Mega CD",
            Self::NeoGeoCd => "Neo Geo CD",
            Self::Tdo => "3DO",
            Self::JaguarCd => "Jaguar CD",
            Self::PceCd => "PC Engine CD",
            Self::PcFx => "PC-FX",
            Self::Cdi => "CD-i",
            Self::PlayStation => "PlayStation",
            Self::Saturn => "Saturn",
            Self::Dreamcast => "Dreamcast",
            Self::Marty => "FM Towns Marty",
            Self::Pippin => "Apple Pippin",
        }
    }

    /// Families with disc evidence here and no disc launch path in the hosts.
    #[must_use]
    pub const fn is_import_only(self) -> bool {
        matches!(self, Self::Cdi | Self::Saturn | Self::Marty | Self::Pippin)
    }
}

/// Canonical deterministic set of competing disc families.
/// Entries are unique and ordered by the family declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiscCandidates {
    items: [DiscFamily; DiscFamily::ALL.len()],
    len: usize,
}

impl DiscCandidates {
    /// Construct a canonical candidate set from any slice of disc families.
    ///
    /// # Panics
    /// Never panics. The loop stays within the supplied slice.
    #[must_use]
    pub const fn from_slice(families: &[DiscFamily]) -> Self {
        let mut bits = 0;
        let mut index = 0;
        while index < families.len() {
            bits |= families[index].bit();
            index += 1;
        }
        Self::from_bits(bits)
    }

    /// Construct a canonical candidate set from two disc families.
    #[must_use]
    pub const fn pair(a: DiscFamily, b: DiscFamily) -> Self {
        Self::from_bits(a.bit() | b.bit())
    }

    /// Construct the canonical set of all disc families.
    #[must_use]
    pub const fn all() -> Self {
        Self::from_slice(DiscFamily::ALL)
    }

    const fn from_bits(bits: u128) -> Self {
        let mut items = [DiscFamily::Sega; DiscFamily::ALL.len()];
        let mut len = 0;
        let mut index = 0;
        while index < DiscFamily::ALL.len() {
            let family = DiscFamily::ALL[index];
            if bits & family.bit() != 0 {
                items[len] = family;
                len += 1;
            }
            index += 1;
        }
        Self { items, len }
    }

    /// Active candidates in canonical order.
    ///
    /// # Panics
    /// Never panics. The active length cannot exceed the array capacity.
    #[must_use]
    pub fn as_slice(&self) -> &[DiscFamily] {
        &self.items[..self.len]
    }

    /// Number of candidate families in this set.
    #[must_use]
    pub const fn len(self) -> usize {
        self.len
    }

    /// Returns `true` when this candidate set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    /// Returns `true` when `family` is present in this candidate set.
    ///
    /// # Panics
    /// Never panics. The loop stays within the active candidates.
    #[must_use]
    pub const fn contains(self, family: DiscFamily) -> bool {
        let mut index = 0;
        while index < self.len {
            if self.items[index].bit() == family.bit() {
                return true;
            }
            index += 1;
        }
        false
    }

    /// Iterate over candidate families in canonical order.
    pub fn iter(&self) -> std::iter::Copied<std::slice::Iter<'_, DiscFamily>> {
        self.into_iter()
    }
}

impl<'a> IntoIterator for &'a DiscCandidates {
    type Item = DiscFamily;
    type IntoIter = std::iter::Copied<std::slice::Iter<'a, DiscFamily>>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter().copied()
    }
}

/// Positive evidence that a Sega disc wants more than a Mega CD.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SegaDiscTargetHint {
    /// The disc says so, or its ID block is a known 32X CD release. See
    /// "32X CD discs within the Sega family" in the module documentation.
    X32Cd,
}

/// ID fields of a retail 32X CD release whose designation can say
/// `SEGA GENESIS`. An empty field is not checked. Every other one must match.
struct X32CdRelease {
    /// Product code after the `GM ` prefix at `$183`, without the revision.
    code: &'static [u8],
    /// Volume name at `$010`. Every surveyed disc ends the 11 characters with
    /// a zero byte.
    volume: &'static [u8],
    /// Release date after the company at `$118`.
    date: &'static [u8],
    /// Hardware designation at `$100`, 16 bytes.
    designation: &'static [u8],
}

const X32CD_RELEASES: [X32CdRelease; 6] = [
    // Corpse Killer, Night Trap, Supreme Warrior, Slam City.
    X32CdRelease::coded(b"T-16201F"),
    X32CdRelease::coded(b"T-16202F"),
    X32CdRelease::coded(b"T-16203F"),
    X32CdRelease::coded(b"T-16204F"),
    // Surgical Strike (Brazil). The Mega-CD release is `S_STRIKE`.
    X32CdRelease {
        volume: b"S_STRIKE32X\0",
        ..X32CdRelease::coded(b"MK-4435 ")
    },
    // Fahrenheit (USA), disc 2. Disc 1 is dated 1995.FEB, and the European
    // Mega-CD release says `SEGA MEGA DRIVE`.
    X32CdRelease {
        date: b"1995.MAR",
        designation: b"SEGA GENESIS    ",
        ..X32CdRelease::coded(b"MK-4438 ")
    },
];

impl X32CdRelease {
    const fn coded(code: &'static [u8]) -> Self {
        Self {
            code,
            volume: b"",
            date: b"",
            designation: b"",
        }
    }

    fn matches(&self, sector: &Block) -> bool {
        sector[0x180..].starts_with(b"GM ")
            && sector[0x183..].starts_with(self.code)
            && sector[0x010..].starts_with(self.volume)
            && sector[0x118..].starts_with(self.date)
            && sector[0x100..].starts_with(self.designation)
    }
}

/// Which console the ID block of a Sega disc asks for.
fn sega_target_hint(sector: &Block) -> Option<SegaDiscTargetHint> {
    (sector.starts_with(SEGA)
        && (&sector[0x100..0x110] == b"SEGA 32X        "
            || X32CD_RELEASES.iter().any(|release| release.matches(sector))))
    .then_some(SegaDiscTargetHint::X32Cd)
}

/// Media evidence only. The selected firmware still determines bootability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscIdentification {
    Identified(DiscFamily),
    /// Two or more competing console disc-family signatures are present.
    Ambiguous {
        candidates: DiscCandidates,
    },
    Unidentified,
    AudioOnly,
    Empty,
}

impl DiscIdentification {
    /// An explicit family can use the same admitted disc even when auto cannot
    /// decide. Preserve the original identification for host diagnostics.
    #[must_use]
    pub const fn select(self, explicit: Option<DiscFamily>) -> Option<DiscFamily> {
        match (explicit, self) {
            (Some(family), _) | (None, Self::Identified(family)) => Some(family),
            (None, _) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IsoDiagnostic {
    InvalidVolume,
    MissingIpl,
    InvalidIpl,
    MissingRootFile(&'static str),
    MissingVolumeReference(&'static str),
}

#[derive(Debug, Eq, PartialEq)]
pub struct DiscEvidence {
    pub identification: DiscIdentification,
    pub diagnostics: Vec<IsoDiagnostic>,
    pub sega_target_hint: Option<SegaDiscTargetHint>,
    /// The console a Sega disc was made for (`crates/top-content/src/region.rs`).
    pub sega_region: Option<top_core::CdRegion>,
    pub opera: OperaProbe,
    /// Boot evidence for the PC Engine CD candidate, including on ambiguous discs.
    pub pce_cd: PceCdEvidence,
    /// Board and bootability of a PC-FX disc. Present exactly when
    /// [`DiscFamily::PcFx`] is a candidate.
    pub pcfx: Option<PcfxDisc>,
    /// CD-i format evidence, retained with any other matching family.
    pub cdi: CdiEvidence,
    /// Bootable HFS volume with an in-bounds Pippin trailer. This says
    /// nothing about whether the selected firmware will accept the disc.
    pub pippin: Option<top_disc::hfs::Volume>,
    /// Why an audio CHD may lack a proven session timeline.
    pub session_diagnostic: super::SessionDiagnostic,
    later_data: bool,
}

impl DiscEvidence {
    pub(super) fn note_cdi_ready(&mut self) {
        self.cdi.ready = true;
        self.add_candidate(DiscFamily::Cdi);
    }

    fn add_candidate(&mut self, candidate: DiscFamily) {
        let bits = match self.identification {
            DiscIdentification::Identified(family) => family.bit(),
            DiscIdentification::Ambiguous { candidates } => candidates
                .iter()
                .fold(0, |bits, family| bits | family.bit()),
            _ => 0,
        };
        self.identification = from_candidates(bits | candidate.bit());
    }

    /// Check the layout supported by Sega CD, Neo Geo CD and 3DO launch.
    ///
    /// # Errors
    /// Returns `UnsupportedLayout` when data occurs after track one.
    pub fn check_track_one_layout(&self) -> Result<(), DiscError> {
        if self.later_data {
            return Err(DiscError::new(
                ErrorKind::UnsupportedLayout,
                "data after track one",
            ));
        }
        Ok(())
    }

    /// Whether this media can be admitted to a Sega tray without an explicit
    /// choice resolving conflicting evidence.
    #[must_use]
    pub fn allows_sega_tray(&self) -> bool {
        !self.later_data
            && matches!(
                self.identification,
                DiscIdentification::Identified(DiscFamily::Sega)
                    | DiscIdentification::Unidentified
                    | DiscIdentification::AudioOnly
                    | DiscIdentification::Empty
            )
    }
}

/// Probe normalized data track program sectors and a stored CD-i Ready pregap.
///
/// # Errors
/// Reports a host failure reading admitted media.
pub fn identify_disc(disc: Option<&ResidentDisc>) -> Result<DiscEvidence, DiscError> {
    let Some(disc) = disc else {
        return Ok(no_data(DiscIdentification::Empty));
    };
    let tracks = &disc.manifest().tracks;
    let data = tracks
        .iter()
        .filter(|track| track.data)
        .map(|track| ProbeTrack {
            number: track.number,
            blocks: track.program,
        });
    let mut evidence = identify_tracks(data, |number, lba| {
        let at = tracks[usize::from(number) - 1].index_one + lba;
        let mut frame = Frame::default();
        disc.toc()
            .read_normalized(at, &mut frame)
            .map_err(|error| read_error(&error))?;
        data_payload(at, &frame)
    })?;
    evidence.session_diagnostic = disc.manifest().session_diagnostic;
    if cdi::ready(disc)? {
        evidence.note_cdi_ready();
    }
    if jaguar_marker(disc.toc())? {
        evidence.add_candidate(DiscFamily::JaguarCd);
    }
    let layout = &disc.manifest().layout;
    let dreamcast_tracks = layout
        .area_toc(top_disc::Density::High)
        .map(|area| area.first_track..=area.last_track)
        .or_else(|| {
            // A MIL-CD boots from the data in its last session.
            let sessions = layout.sessions();
            let last = sessions.last().filter(|_| sessions.len() > 1)?;
            Some(last.first_track..=last.last_track)
        });
    if let Some(boot_tracks) = dreamcast_tracks
        && let Some(track) = tracks
            .iter()
            .find(|track| track.data && boot_tracks.contains(&track.number))
    {
        let at = track.index_one;
        let mut frame = Frame::default();
        disc.toc()
            .read_normalized(at, &mut frame)
            .map_err(|error| read_error(&error))?;
        if dreamcast_boot_sector(&data_payload(at, &frame)?) {
            evidence.add_candidate(DiscFamily::Dreamcast);
        }
    }
    Ok(evidence)
}

/// Area symbols (bytes `0x30..0x38` of IP.BIN) from a Dreamcast disc's boot track.
#[must_use]
pub fn dreamcast_area_symbols(toc: &top_core::CdToc) -> Option<[u8; 8]> {
    let layout = toc.layout()?;
    let boot_tracks = layout
        .area_toc(top_disc::Density::High)
        .map(|area| area.first_track..=area.last_track)
        .or_else(|| {
            let sessions = layout.sessions();
            let last = sessions.last().filter(|_| sessions.len() > 1)?;
            Some(last.first_track..=last.last_track)
        })?;
    let track = toc
        .tracks()
        .iter()
        .enumerate()
        .find(|(index, track)| {
            track.data && u8::try_from(index + 1).is_ok_and(|number| boot_tracks.contains(&number))
        })?
        .1;
    let at = track.index_one;
    let mut frame = Frame::default();
    toc.read_normalized(at, &mut frame).ok()?;
    let block = data_payload(at, &frame).ok()?;
    if !dreamcast_boot_sector(&block) {
        return None;
    }
    block[0x30..0x38].try_into().ok()
}

fn jaguar_marker(toc: &top_core::CdToc) -> Result<bool, DiscError> {
    use top_core::CdRawStatus;

    const MARKER: &[u8; 32] = b"ATARI APPROVED DATA HEADER ATRI ";
    const TAIL: usize = MARKER.len() - 2;
    let Some(track) = toc.layout().and_then(|layout| {
        layout
            .session(2)
            .and_then(|session| layout.track(session.first_track))
    }) else {
        return Ok(false);
    };
    let start = track.index_one - u32::from(track.stored_start < track.index_one);
    let end = track.program_end.min(track.index_one + 32);
    let mut frame = Frame::default();
    let mut window = [0; 2352 + TAIL];
    let mut previous = false;
    for absolute in start..end {
        let status = toc
            .read_raw(absolute, &mut frame)
            .map_err(|error| read_error(&error))?;
        if status != CdRawStatus::Stored || frame.kind != SectorKind::Audio {
            previous = false;
            continue;
        }
        let offset = if previous { 0 } else { TAIL };
        let sector = &mut window[TAIL..];
        sector.copy_from_slice(&frame.raw);
        for pair in sector.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        if window[offset..]
            .windows(MARKER.len())
            .step_by(2)
            .any(|bytes| bytes == MARKER)
        {
            return Ok(true);
        }
        window.copy_within(2352.., 0);
        previous = true;
    }
    Ok(false)
}

pub(super) fn no_data(identification: DiscIdentification) -> DiscEvidence {
    DiscEvidence {
        identification,
        diagnostics: Vec::new(),
        sega_target_hint: None,
        sega_region: None,
        opera: OperaProbe::default(),
        pce_cd: PceCdEvidence::default(),
        pcfx: None,
        cdi: CdiEvidence::default(),
        pippin: None,
        session_diagnostic: super::SessionDiagnostic::None,
        later_data: false,
    }
}

pub(super) fn read_error(error: &top_core::MediaFault) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{} frame {}: {}", error.path, error.frame, error.reason),
    )
}

/// The 2,048 user bytes a boot block is read from. The sector's own bytes say
/// where they start: at 16, or at 24 after a Mode 2 subheader. A Form 2 sector
/// gives the first 2,048 of its 2,324 data bytes, a formless one those after
/// its header.
pub(super) fn user_bytes(raw: &[u8; mode2::SECTOR_BYTES]) -> Block {
    let data = match mode2::format(raw) {
        SectorFormat::Mode2Form1 => mode2::data(raw, Form::One),
        SectorFormat::Mode2Form2 => mode2::data(raw, Form::Two),
        SectorFormat::NoSync
        | SectorFormat::Mode1
        | SectorFormat::Mode2Formless
        | SectorFormat::Other(_) => mode2::formless_data(raw),
    };
    *data
        .first_chunk()
        .expect("every data field holds 2,048 bytes")
}

pub(super) fn data_payload(at: u32, frame: &Frame) -> Result<Block, DiscError> {
    if frame.kind != SectorKind::Mode1 {
        return Err(DiscError::new(
            ErrorKind::UnsupportedLayout,
            format!("expected a data sector at frame {at}"),
        ));
    }
    Ok(user_bytes(&frame.raw))
}

/// A validated data program extent. Readers are called only for offsets
/// within this track and relative to its INDEX 01.
pub(super) struct ProbeTrack {
    pub number: u8,
    pub blocks: u32,
}

pub(super) fn identify_tracks(
    tracks: impl IntoIterator<Item = ProbeTrack>,
    mut read: impl FnMut(u8, u32) -> Result<Block, DiscError>,
) -> Result<DiscEvidence, DiscError> {
    let mut tracks = tracks.into_iter().peekable();
    let Some(first) = tracks.next() else {
        return Ok(no_data(DiscIdentification::AudioOnly));
    };
    let mut evidence = no_data(DiscIdentification::Unidentified);
    evidence.later_data = first.number != 1 || tracks.peek().is_some();
    let mut bits = 0;
    for track in std::iter::once(first).chain(tracks) {
        let mut read = |lba| read(track.number, lba);
        let first = read(0)?;
        if track.number == 1 && crate::marty::boot_sector(&first) {
            bits |= DiscFamily::Marty.bit();
        }
        if boot::saturn_boot_sector(&first) {
            bits |= DiscFamily::Saturn.bit();
        }
        // A bootable Macintosh CD alone is insufficient. The Pippin
        // extension at the end of the MDB is the distinguishing evidence
        // (docs/research/pippin/disc-layout.md §4.3, single source).
        // Only an Apple driver descriptor leads to further reads. As for
        // ISO, an unreadable sector cannot rule out a competing signature.
        if track.number == 1 {
            match top_disc::hfs::volume(track.blocks, &first, &mut read) {
                Ok(Some(volume)) if volume.bootable && volume.trailer.is_some() => {
                    evidence.pippin = Some(volume);
                    bits |= DiscFamily::Pippin.bit();
                }
                Err(ProbeError::Read(error)) => return Err(error),
                Ok(_) | Err(ProbeError::Malformed) => {}
            }
        }
        if let Some(volume) = cdi::probe_data(track.blocks, &mut read, &mut evidence.cdi)? {
            match boot::playstation(&mut DataTrack::new(track.blocks, &mut read), &volume) {
                Ok(true) => bits |= DiscFamily::PlayStation.bit(),
                Ok(false) | Err(ProbeError::Malformed) => {}
                Err(ProbeError::Read(error)) => return Err(error),
            }
        }
        if !evidence.later_data {
            bits |= probe_track_one(track.blocks, &mut read, &mut evidence)?;
        }
        let pce_cd = pce_cd::probe(track.number, track.blocks, &mut read)?;
        evidence.pce_cd.licensed |= pce_cd.licensed;
        if pce_cd.games_express.is_some() {
            evidence.pce_cd.games_express = pce_cd.games_express;
        }
        if evidence.pcfx.is_none() {
            evidence.pcfx = pcfx::probe(track.number, track.blocks, &mut read)?;
        }
    }
    if evidence.pce_cd.licensed || evidence.pce_cd.games_express.is_some() {
        bits |= DiscFamily::PceCd.bit();
    }
    if evidence.pcfx.is_some() {
        bits |= DiscFamily::PcFx.bit();
    }
    if evidence.cdi.plain || evidence.cdi.bridge {
        bits |= DiscFamily::Cdi.bit();
    }
    evidence.identification = from_candidates(bits);
    Ok(evidence)
}

fn from_candidates(bits: u128) -> DiscIdentification {
    let candidates = DiscCandidates::from_bits(bits);
    match candidates.as_slice() {
        [] => DiscIdentification::Unidentified,
        [only] => DiscIdentification::Identified(*only),
        _ => DiscIdentification::Ambiguous { candidates },
    }
}

fn probe_track_one(
    blocks: u32,
    mut read: impl FnMut(u32) -> Result<Block, DiscError>,
    evidence: &mut DiscEvidence,
) -> Result<u128, DiscError> {
    let mut data = DataTrack::new(blocks, &mut read);
    let sector = data.block(0).map_err(|error| match error {
        ProbeError::Malformed => {
            DiscError::new(ErrorKind::InvalidTimeline, "missing data program block")
        }
        ProbeError::Read(error) => error,
    })?;
    let sega = sector.starts_with(SEGA);
    evidence.sega_target_hint = sega_target_hint(&sector);
    evidence.sega_region = sega.then(|| crate::region::disc_region(&sector)).flatten();
    let ngcd = match probe_iso(&mut data, &mut evidence.diagnostics) {
        Ok(ipl) => matches!(ipl, Ipl::Valid),
        Err(ProbeError::Malformed) => {
            evidence.diagnostics.push(IsoDiagnostic::InvalidVolume);
            false
        }
        Err(ProbeError::Read(error)) => return Err(error),
    };
    evidence.opera = operafs::probe_with_sector0(blocks, &sector, &mut read)?;
    let mut bits = 0;
    for (family, positive) in [
        (DiscFamily::Sega, sega),
        (DiscFamily::NeoGeoCd, ngcd),
        (DiscFamily::Tdo, evidence.opera.is_valid()),
    ] {
        if positive {
            bits |= family.bit();
        }
    }
    Ok(bits)
}

type Probe<T> = Result<T, ProbeError<DiscError>>;

/// What the ISO 9660 root says about IPL.TXT.
enum Ipl {
    Absent,
    Malformed,
    Valid,
}

fn probe_iso(
    track: &mut DataTrack<'_, DiscError>,
    diagnostics: &mut Vec<IsoDiagnostic>,
) -> Probe<Ipl> {
    let Some(volume) = primary_volume(track)? else {
        return Ok(Ipl::Absent);
    };
    let mut ipl = None;
    let mut present = [false; 3];
    volume.visit_root_files(track, |name, extent| {
        if name.eq_ignore_ascii_case(b"IPL.TXT") && ipl.is_none() {
            ipl = Some(extent);
        }
        for ((name_expected, _), found) in ANCILLARY.iter().zip(&mut present) {
            *found |= name.eq_ignore_ascii_case(name_expected);
        }
    })?;
    for ((name, offset), present) in ANCILLARY.into_iter().zip(present) {
        let name_str = std::str::from_utf8(name).unwrap();
        if !present {
            diagnostics.push(IsoDiagnostic::MissingRootFile(name_str));
        }
        let reference = volume.descriptor[offset..offset + 37].trim_ascii_end();
        if !basename(reference).eq_ignore_ascii_case(name) {
            diagnostics.push(IsoDiagnostic::MissingVolumeReference(name_str));
        }
    }
    let Some(ipl) = ipl else {
        diagnostics.push(IsoDiagnostic::MissingIpl);
        return Ok(Ipl::Absent);
    };
    if valid_ipl(track, ipl)? {
        Ok(Ipl::Valid)
    } else {
        diagnostics.push(IsoDiagnostic::InvalidIpl);
        Ok(Ipl::Malformed)
    }
}

fn valid_ipl(track: &mut DataTrack<'_, DiscError>, extent: Extent) -> Probe<bool> {
    let mut any = false;
    let mut ended = false;
    let mut line = Vec::with_capacity(32);
    for i in 0..extent.blocks() {
        let block = track.block(extent.start + i)?;
        for &byte in &block[..(extent.bytes - i * BLOCK).min(BLOCK) as usize] {
            match byte {
                0 | 0x1a if ended => {}
                _ if ended => return Ok(false),
                0x1a if line.is_empty() => ended = true,
                b'\n' => {
                    let record = line.strip_suffix(b"\r").unwrap_or(&line);
                    if !record.is_empty() {
                        if !valid_record(record) {
                            return Ok(false);
                        }
                        any = true;
                    }
                    line.clear();
                }
                _ if line.len() < 32 => line.push(byte),
                _ => return Ok(false),
            }
        }
    }
    Ok(any && ended)
}

fn valid_record(record: &[u8]) -> bool {
    let mut fields = record.split(|&byte| byte == b',');
    let (Some(file), Some(bank), Some(offset), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    let Some((stem, ext)) = split_byte(file, b'.') else {
        return false;
    };
    (1..=8).contains(&stem.len())
        && ext.len() == 3
        && stem
            .iter()
            .chain(ext)
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        // Retail discs write the bank with one or two decimal digits ("0" or "00").
        && (1..=2).contains(&bank.len())
        && bank.iter().all(u8::is_ascii_digit)
        && bank.iter().fold(0u8, |value, &digit| value * 10 + (digit - b'0')) <= 3
        && (1..=8).contains(&offset.len())
        && offset.iter().all(u8::is_ascii_hexdigit)
}

fn split_byte(bytes: &[u8], separator: u8) -> Option<(&[u8], &[u8])> {
    let end = bytes.iter().position(|&byte| byte == separator)?;
    Some((&bytes[..end], &bytes[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pippin_hfs_reads_require_an_apple_descriptor_and_propagate_host_faults() {
        let probe = |first: &Block| {
            identify_tracks(
                [ProbeTrack {
                    number: 1,
                    blocks: 8,
                }],
                |_, lba| match lba {
                    0 => Ok(*first),
                    1 => Ok([0; 2048]),
                    _ => Err(DiscError::new(ErrorKind::Io, format!("sector {lba}"))),
                },
            )
        };
        // The partition entry alone must not make a Saturn disc read the
        // HFS boot blocks at sector 2.
        let mut first = [0; 2048];
        first[..16].copy_from_slice(b"SEGA SEGASATURN ");
        first[512..514].copy_from_slice(b"PM");
        for (at, value) in [(516, 1_u32), (520, 8), (524, 24)] {
            first[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        first[560..569].copy_from_slice(b"Apple_HFS");
        assert_eq!(
            probe(&first).unwrap().identification,
            DiscIdentification::Identified(DiscFamily::Saturn)
        );

        first[..16].fill(0);
        first[..8].copy_from_slice(b"ER\x02\0\0\0\0\x20");
        let fault = probe(&first).unwrap_err();
        assert_eq!(fault.kind(), ErrorKind::Io);
        assert_eq!(fault.detail(), "sector 2");
        first[512] = 0;
        assert_eq!(
            probe(&first).unwrap().identification,
            DiscIdentification::Unidentified
        );
    }

    /// A synthetic ID block with the fields the 32X CD rules read.
    fn sega_id(volume: &str, designation: &str, date: &str, code: &str) -> Block {
        let mut sector = [0; 2048];
        sector[..SEGA.len()].copy_from_slice(SEGA);
        for (at, padded) in [
            (0x010, format!("{volume:\0<12}")),
            (0x100, format!("{designation:<16}")),
            (0x110, format!("(C)TEST {date}")),
            (0x180, format!("{code:<16}")),
        ] {
            sector[at..at + padded.len()].copy_from_slice(padded.as_bytes());
        }
        sector
    }

    #[test]
    fn known_32x_cd_releases_are_recognised_without_the_designation() {
        for (volume, date, code) in [
            ("CRPSKLLR32X", "1994.DEC", "GM T-16201F-00"),
            ("NIGHT TRAP ", "1995.JAN", "GM T-16202F-50"),
            ("SUPWAR32X01", "1995.JAN", "GM T-16203F-00"),
            ("SLAM CITY 1", "1995.FEB", "GM T-16204F-00"),
            ("S_STRIKE32X", "1995.SEP", "GM MK-4435 -00"),
            ("FAHRENHEIT ", "1995.MAR", "GM MK-4438 -00"),
        ] {
            let mut sector = sega_id(volume, "SEGA GENESIS", date, code);
            assert_eq!(
                sega_target_hint(&sector),
                Some(SegaDiscTargetHint::X32Cd),
                "{volume} {code}"
            );
            sector[0] = b'?';
            assert_eq!(sega_target_hint(&sector), None, "not a Sega disc: {code}");
        }
    }

    #[test]
    fn mega_cd_releases_of_the_same_titles_stay_mega_cd() {
        for (volume, designation, date, code) in [
            // Fahrenheit USA disc 1 and Europe: same code as the 32X CD disc.
            ("FAHRENHEIT ", "SEGA GENESIS", "1995.FEB", "GM MK-4438 -00"),
            (
                "FAHRENHEIT ",
                "SEGA MEGA DRIVE",
                "1995.MAR",
                "GM MK-4438 -00",
            ),
            // Surgical Strike USA and Europe: same code, plain volume name.
            ("S_STRIKE   ", "SEGA GENESIS", "1995.MAR", "GM MK-4435 -00"),
            (
                "S_STRIKE   ",
                "SEGA MEGA DRIVE",
                "1995.MAR",
                "GM MK-4435 -00",
            ),
            // Digital Pictures codes without the F.
            ("CORPSKILLER", "SEGA GENESIS", "1994.NOV", "GM T-162055-00"),
            ("NIGHT TRAP ", "SEGA GENESIS", "1994.DEC", "GM T-162105-00"),
            ("SUPWARRIOR1", "SEGA GENESIS", "1994.NOV", "GM T-162045-00"),
            ("SLAM CITY 1", "SEGA GENESIS", "1995.FEB", "GM T-162035-50"),
            // Homebrew loader, and a volume name without the code.
            ("", "SEGA CD Loader", "", ""),
            ("S_STRIKE32X", "SEGA GENESIS", "1995.SEP", "GM 00000000-00"),
        ] {
            assert_eq!(
                sega_target_hint(&sega_id(volume, designation, date, code)),
                None,
                "{volume} {designation} {date} {code}"
            );
        }
    }

    #[test]
    fn sega_32x_cd_hint_matches_designation_in_sector_zero_single_source() {
        for (attribute, designation, expected) in [
            (SEGA, b"SEGA 32X        ", Some(SegaDiscTargetHint::X32Cd)),
            (SEGA, b"SEGA GENESIS    ", None),
            (SEGA, b"SEGA 32X EXTRA  ", None),
            (&b"SEGADATADISC"[..], b"SEGA 32X        ", None),
            (&b""[..], b"SEGA 32X        ", None),
        ] {
            let mut sector = [0; 2048];
            sector[..attribute.len()].copy_from_slice(attribute);
            sector[0x100..0x110].copy_from_slice(designation);
            sector[0x190] = b'J';
            let evidence = identify_tracks(
                [ProbeTrack {
                    number: 1,
                    blocks: 1,
                }],
                |_, _| Ok(sector),
            )
            .unwrap();
            assert_eq!(evidence.sega_target_hint, expected);
            assert_eq!(evidence.sega_region, None, "$190 is not the territory");
            assert_eq!(
                evidence.identification,
                if attribute == SEGA {
                    DiscIdentification::Identified(DiscFamily::Sega)
                } else {
                    DiscIdentification::Unidentified
                }
            );
        }
    }
}
