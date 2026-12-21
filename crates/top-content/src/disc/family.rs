// SPDX-License-Identifier: MPL-2.0
//! Shared disc-family identification — the one post-import resolver shared by library scan, desktop launch, headless and libretro paths.
//!
//! # Used in
//!
//! Host disc import for Sega CD, Neo Geo CD, and 3DO family selection. The
//! Neo Geo CD drive contract is in `crates/top-core/src/ngcd/drive.rs`; the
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
//! payloads relative to track 1 INDEX 01. A valid ISO 9660 volume and root
//! `IPL.TXT` are the Neo Geo CD signal. Check directory extents and volume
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
//! volume marker establish a container/format only. For a two-signature
//! conflict, propose a typed ambiguity requiring explicit family selection. For
//! valid unidentified data, offer explicit launch and let the BIOS decide. An
//! audio-only disc is neutral and can be presented to the selected CD player
//! without a game IPL. Booting with an empty drive uses explicit board
//! selection. The resolver classifies media and does not execute either BIOS.
//! Current code `crates/top-content/src/classify.rs:26-52,83-93` at `c08cb917`
//! is a prefix probe, not a substitute for this resolver. Mega CD boot contract
//! — the Mega CD boot spec (`crates/top-core/src/mcd/bios.rs`), \[3] §§8–9, M-NGCD
//! plan (ADR-0016 scope).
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
//!    for two or more. Preserve AudioOnly, Unidentified and Empty when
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
//! - [JG4] TopEmu baseline `4690edb6`, `crates/top-content/src/disc/family.rs:78–83,104–218,266–340`,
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
//! [U-0716]: archived source
use super::operafs::{self, OperaProbe};
use super::{DiscError, ErrorKind, ResidentDisc};
use top_core::{
    Frame, SectorKind,
    iso9660::{BLOCK, Block, DataTrack, Error as ProbeError, Extent, basename, primary_volume},
};
const SEGA: &[u8] = b"SEGADISCSYSTEM";
const ANCILLARY: [(&[u8], usize); 3] = [(b"ABS.TXT", 739), (b"BIB.TXT", 776), (b"CPY.TXT", 702)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscFamily {
    Sega,
    NeoGeoCd,
    Tdo,
}

impl DiscFamily {
    /// Human-readable disc family label for host diagnostics and prompts.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sega => "Mega CD",
            Self::NeoGeoCd => "Neo Geo CD",
            Self::Tdo => "3DO",
        }
    }
}

/// Canonical deterministic set of competing disc families.
///
/// Entries are always stored in canonical order:
/// `[DiscFamily::Sega, DiscFamily::NeoGeoCd, DiscFamily::Tdo]`, without duplicates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiscCandidates {
    items: [DiscFamily; 3],
    len: u8,
}

impl DiscCandidates {
    /// Construct a canonical candidate set from any slice of disc families.
    ///
    /// Canonicalizes order to `[Sega, NeoGeoCd, Tdo]` and removes duplicates.
    ///
    /// # Panics
    /// Never panics: internal indexing is bounded by `i < families.len()`.
    #[must_use]
    pub const fn from_slice(families: &[DiscFamily]) -> Self {
        let mut sega = false;
        let mut ngcd = false;
        let mut tdo = false;
        let mut i = 0;
        while i < families.len() {
            match families[i] {
                DiscFamily::Sega => sega = true,
                DiscFamily::NeoGeoCd => ngcd = true,
                DiscFamily::Tdo => tdo = true,
            }
            i += 1;
        }
        Self::from_flags(sega, ngcd, tdo)
    }

    /// Construct a canonical candidate set from two disc families.
    ///
    /// Duplicate families are deduplicated and ordered canonically
    /// (`[Sega, NeoGeoCd, Tdo]`), matching [`Self::from_slice`].
    #[must_use]
    pub const fn pair(a: DiscFamily, b: DiscFamily) -> Self {
        Self::from_flags(
            matches!(a, DiscFamily::Sega) || matches!(b, DiscFamily::Sega),
            matches!(a, DiscFamily::NeoGeoCd) || matches!(b, DiscFamily::NeoGeoCd),
            matches!(a, DiscFamily::Tdo) || matches!(b, DiscFamily::Tdo),
        )
    }

    /// Construct the canonical three-way candidate set `[Sega, NeoGeoCd, Tdo]`.
    #[must_use]
    pub const fn all() -> Self {
        Self {
            items: [DiscFamily::Sega, DiscFamily::NeoGeoCd, DiscFamily::Tdo],
            len: 3,
        }
    }

    #[must_use]
    pub(crate) const fn from_flags(sega: bool, ngcd: bool, tdo: bool) -> Self {
        match (sega, ngcd, tdo) {
            (false, false, false) => Self {
                items: [DiscFamily::Sega; 3],
                len: 0,
            },
            (true, false, false) => Self {
                items: [DiscFamily::Sega, DiscFamily::Sega, DiscFamily::Sega],
                len: 1,
            },
            (false, true, false) => Self {
                items: [DiscFamily::NeoGeoCd, DiscFamily::Sega, DiscFamily::Sega],
                len: 1,
            },
            (false, false, true) => Self {
                items: [DiscFamily::Tdo, DiscFamily::Sega, DiscFamily::Sega],
                len: 1,
            },
            (true, true, false) => Self {
                items: [DiscFamily::Sega, DiscFamily::NeoGeoCd, DiscFamily::Sega],
                len: 2,
            },
            (true, false, true) => Self {
                items: [DiscFamily::Sega, DiscFamily::Tdo, DiscFamily::Sega],
                len: 2,
            },
            (false, true, true) => Self {
                items: [DiscFamily::NeoGeoCd, DiscFamily::Tdo, DiscFamily::Sega],
                len: 2,
            },
            (true, true, true) => Self {
                items: [DiscFamily::Sega, DiscFamily::NeoGeoCd, DiscFamily::Tdo],
                len: 3,
            },
        }
    }

    /// Active candidates in canonical order (`[Sega, NeoGeoCd, Tdo]`).
    ///
    /// # Panics
    /// Never panics: internal slice bounds are invariant-bounded by `len <= 3`.
    #[must_use]
    pub fn as_slice(&self) -> &[DiscFamily] {
        match self.len {
            0 => &[],
            1 => &self.items[..1],
            2 => &self.items[..2],
            _ => &self.items[..3],
        }
    }

    /// Number of candidate families in this set (`0..=3`).
    #[must_use]
    pub const fn len(self) -> usize {
        match self.len {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        }
    }

    /// Returns `true` when this candidate set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    /// Returns `true` when `family` is present in this candidate set.
    ///
    /// # Panics
    /// Never panics: internal indexing is bounded by `i < self.len <= 3`.
    #[must_use]
    pub const fn contains(self, family: DiscFamily) -> bool {
        let mut i = 0;
        let count = self.len();
        while i < count {
            if matches!(
                (self.items[i], family),
                (DiscFamily::Sega, DiscFamily::Sega)
                    | (DiscFamily::NeoGeoCd, DiscFamily::NeoGeoCd)
                    | (DiscFamily::Tdo, DiscFamily::Tdo)
            ) {
                return true;
            }
            i += 1;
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

/// Positive Sega hardware designation evidence from 32X CD system §9.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SegaDiscTargetHint {
    /// Single-source observation O. Other designations are unknown (U-0807).
    X32Cd,
}

/// Media evidence only. The selected firmware still determines bootability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscIdentification {
    Identified(DiscFamily),
    /// Two or three competing console disc-family signatures are present.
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
    pub opera: OperaProbe,
}

/// Probe only normalized data track 1 program sectors, relative to INDEX 01.
/// A malformed ISO signature is recorded as a diagnostic so that an admitted
/// data disc can still be explicitly mounted in a guest player.
///
/// # Errors
/// Reports an unsupported track layout or a host failure reading admitted media.
pub fn identify_disc(disc: Option<&ResidentDisc>) -> Result<DiscEvidence, DiscError> {
    let Some(disc) = disc else {
        return Ok(no_data(DiscIdentification::Empty));
    };
    let tracks = &disc.manifest().tracks;
    let track = tracks
        .first()
        .ok_or_else(|| DiscError::new(ErrorKind::InvalidTimeline, "missing track one"))?;
    check_layout(tracks.iter().skip(1).any(|track| track.data))?;
    if !track.data {
        return Ok(no_data(DiscIdentification::AudioOnly));
    }
    identify_blocks(track.program, |lba| {
        let at = track.index_one + lba;
        let mut frame = Frame::default();
        disc.toc()
            .read_normalized(at, &mut frame)
            .map_err(|error| read_error(&error))?;
        mode1_payload(at, &frame)
    })
}

pub(super) fn check_layout(data_after_one: bool) -> Result<(), DiscError> {
    if data_after_one {
        return Err(DiscError::new(
            ErrorKind::UnsupportedLayout,
            "data after track one",
        ));
    }
    Ok(())
}

pub(super) fn no_data(identification: DiscIdentification) -> DiscEvidence {
    DiscEvidence {
        identification,
        diagnostics: Vec::new(),
        sega_target_hint: None,
        opera: OperaProbe::default(),
    }
}

pub(super) fn read_error(error: &top_core::MediaFault) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{} frame {}: {}", error.path, error.frame, error.reason),
    )
}

pub(super) fn mode1_payload(at: u32, frame: &Frame) -> Result<Block, DiscError> {
    if frame.kind != SectorKind::Mode1 {
        return Err(DiscError::new(
            ErrorKind::UnsupportedLayout,
            format!("expected a Mode 1 sector at frame {at}"),
        ));
    }
    Ok(frame.raw[16..2064].try_into().unwrap())
}

pub(super) fn identify_blocks(
    blocks: u32,
    mut read: impl FnMut(u32) -> Result<Block, DiscError>,
) -> Result<DiscEvidence, DiscError> {
    let mut diagnostics = Vec::new();
    let mut data = DataTrack::new(blocks, &mut read);
    let sector = data.block(0).map_err(|error| match error {
        ProbeError::Malformed => {
            DiscError::new(ErrorKind::InvalidTimeline, "missing Mode 1 program block")
        }
        ProbeError::Read(error) => error,
    })?;
    let sega = sector.starts_with(SEGA);
    let sega_target_hint =
        (sega && &sector[0x100..0x110] == b"SEGA 32X        ").then_some(SegaDiscTargetHint::X32Cd);
    let ngcd = match probe_iso(&mut data, &mut diagnostics) {
        // ADR-0016: only a valid IPL is family evidence. A malformed one stays
        // a diagnostic, and the player can still launch the disc explicitly.
        Ok(ipl) => matches!(ipl, Ipl::Valid),
        Err(ProbeError::Malformed) => {
            diagnostics.push(IsoDiagnostic::InvalidVolume);
            false
        }
        Err(ProbeError::Read(error)) => return Err(error),
    };
    let opera = operafs::probe_with_sector0(blocks, &sector, &mut read)?;
    let tdo = opera.is_valid();
    let candidates = DiscCandidates::from_flags(sega, ngcd, tdo);
    let identification = match candidates.as_slice() {
        [] => DiscIdentification::Unidentified,
        [only] => DiscIdentification::Identified(*only),
        _ => DiscIdentification::Ambiguous { candidates },
    };
    Ok(DiscEvidence {
        identification,
        diagnostics,
        sega_target_hint,
        opera,
    })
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
            let evidence = identify_blocks(1, |_| Ok(sector)).unwrap();
            assert_eq!(evidence.sega_target_hint, expected);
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
