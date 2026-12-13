// SPDX-License-Identifier: MPL-2.0
//! MD+ P1 pack import — host import contract for `MegaSD` MD+ soundpacks.
//!
//! # Used in
//!
//! Mega Drive / Genesis with the explicit `MegaSD` MD+ profile
//! (`crates/top-cart/src/megasd.rs`). This describes host import policy for
//! the documented input subset, not additional hardware evidence.
//! `import_cue` remains the MSU-MD/Mega CD entry point and its REM tags
//! remain inert there. MD+ deliberately keeps raw BINARY packs resident
//! too; the cartridge sample path never performs host reads. No device
//! selection, playback, session attachment or UI is implemented here:
//! the P2 cartridge boundary and P3 resident playback boundary are in
//! `crates/top-cart/src/megasd.rs` behaviour note 10.
//!
//! # Overview
//!
//! [`import_mdplus_cue`] returns an immutable [`MdPlusPack`]. It uses the
//! C1 CUE grammar, bounded member resolution, declaration checks,
//! source-change checks, canonical PCM storage and the admission budget,
//! and creates no device, playback timing or Mega CD attachment. The
//! supported subset is plain AUDIO tracks with INDEX 01 only: WAV members
//! at 44,100 Hz, signed 16-bit stereo, or one monolithic BINARY CDDA
//! member. BINARY remains raw as declared, including a WAVE-looking
//! header, following C1's AUDIO-only declaration rule. WAV must actually
//! be PCM; native FLAC masquerading as WAVE is refused. MP3, FLAC and OGG
//! are refused, with no silent transcoding. C1 final-sector zero padding
//! remains part of canonical PCM.
//!
//! # Register / port map
//!
//! ```text
//! Pack identity  SHA-256 of "mdplus-pack-v1\0", the 32-byte C1 canonical
//!                disc fingerprint, then per track: 1-byte number,
//!                1-byte loop tag (0 inherit, 1 loop, 2 no-loop),
//!                little-endian u32 offset (zero unless loop)
//! Track extent   start_sector counts C1's initial virtual 150-sector
//!                gap; program extents exclude that gap
//! Sector raw     interleaved signed 16-bit little-endian stereo PCM;
//!                MD+ does not consume its synthesized CD subcode
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Loop directives.** The accepted MD+ extensions are uppercase
//!    `REM LOOP`, `REM LOOP n` with a nonnegative decimal sector offset,
//!    and `REM NOLOOP`, after TRACK. They may precede or follow INDEX 01.
//!    [`MdPlusLoop::resolve_sectors`] gives the CUE setting precedence over
//!    a track-play command. Absence of a directive is `Inherit`; `REM
//!    LOOP` forces offset zero. This method does not define sector-range
//!    `$1B` interaction. Firmware selection and command timing belong to
//!    the `MegaSD` device in `crates/top-cart/src/megasd.rs`.
//! 2. **Fail-closed boundaries.** U-0532: repeated directives (even
//!    identical), alternate case/internal spacing, quoted directives,
//!    missing TRACK, malformed/out-of-range offsets, additional indices,
//!    explicit gaps, flags and data tracks are refused. Ordinary C1
//!    indentation, trailing whitespace and line endings are still
//!    accepted. U-0533: per-track BIN and mixed BIN/WAV sets are refused
//!    because their acceptance by `MegaSD` is unconfirmed. Multiple WAV
//!    members are supported. The C1 initial virtual 150-sector gap is a
//!    storage coordinate convention, excluded from every track's program
//!    extent; this does not assert `MegaSD` pregap playback behavior.
//!    Explicit pregap/index interactions remain refused. See
//!    `validate_rem` and `validate_sheet`.
//! 3. **Accessors.** [`MdPlusPack::toc`] exposes the shared immutable
//!    `CdToc` allocation; each sector's `raw` field is interleaved signed
//!    16-bit little-endian stereo PCM and MD+ does not consume its
//!    synthesized CD subcode. `tracks()` returns [`MdPlusTrack`] metadata:
//!    CUE number, absolute start in sectors and stereo sample pairs,
//!    padded program length in both units, loop mode/offset, CUE
//!    provenance and SHA-256 of program PCM bytes. `manifest()` exposes
//!    source hashes and C1 provenance for the host. No codec or open
//!    descriptor survives import.
//! 4. **Fingerprint.** [`MdPlusPack::fingerprint`] is SHA-256 of
//!    `mdplus-pack-v1\0`, the 32-byte C1 canonical disc fingerprint, then
//!    each track's one-byte number, one-byte loop tag (0 inherit, 1 loop,
//!    2 no-loop), and little-endian u32 offset (zero unless loop). Thus
//!    loop changes affect identity; paths and irrelevant comments do not.
//!    Per-track PCM hashes exclude subcode and metadata.
//!    [`MdPlusPack::into_parts`] transfers the `CdToc`, boxed track
//!    metadata and the MD+ fingerprint for composition. `top-core` must
//!    receive/project the immutable metadata through its own API in that
//!    later work; it must not depend on `top-content`. The `CdToc`
//!    fingerprint remains C1's; MD+ session identity must bind the
//!    separately returned MD+ fingerprint.
//! 5. **Admission budgets.** The same 256 MiB admission ceiling, 16 MiB
//!    staging allowance and 4 MiB metadata ceiling apply as MSU-MD. There
//!    is one resident soundtrack allocation, with no second PCM copy.
//!    Additional MD+ metadata fits inside the conservative C1 256-byte
//!    per-track allowance (manifest plus MD+ track records); indices and
//!    text have their separate existing allowances. Cap errors explicitly
//!    refuse the pack. Oversized files can be rejected from metadata
//!    before reading PCM.
//! 6. **Tests.** Tests use generated asymmetric stereo square tones, plus
//!    sparse files for admission refusal. The C1 regression golden binds
//!    canonical fingerprint, media digest, all sector bytes and all
//!    subcode bytes for WAV and raw-as-declared BINARY, including ignored
//!    conflicting loop comments. It is run against the pre-P1 source and
//!    this importer. No commercial content or corpus was inspected.
//! 7. **Automatic host companion matching** (owner decision, 2026-12-09).
//!    Automatic MD+ and Mode 1 discovery checks only
//!    `rom.with_extension("cue")`, then `rom.with_extension("CUE")`. It
//!    never lists the ROM directory, searches subdirectories, or falls
//!    back to an unrelated CUE because it is the only one in the folder.
//!    The first regular file at those paths wins. Filesystem case rules
//!    apply: ordinary macOS/Windows volumes accept case differences; on
//!    case-sensitive Linux the stem must have the ROM's exact spelling and
//!    the extension must be `.cue` or `.CUE`. Other names use the existing
//!    manual **Choose pack…** / disc selection path. Explicitly saved
//!    pairings still apply. Discovery does not open ZIP/BIN payloads or
//!    import disc tracks. MD+ eligibility reads at most 64 KiB plus one
//!    overflow byte from the matching CUE; data tracks are rejected for
//!    MD+. Full track validation, hashing and resident import occur only
//!    after an actual pack/disc association is selected, never merely
//!    because an unrelated CUE/BIN is nearby. This is host selection
//!    policy, not hardware behavior; it does not change `MegaSD`'s
//!    device-launcher naming convention. Implemented in
//!    `companion_cue`/`audio_only_candidate` in
//!    `crates/top-runtime/src/megasd.rs`.
//!
//! # Known unknowns
//!
//! - [U-0532] — CUE parsing and conflicting-directive rules, pregap/index
//!   interactions and `$1B` override interaction on hardware; this import
//!   refuses those shapes fail-closed (note 2).
//! - [U-0533] — Per-track BIN acceptance and corpus coverage remain
//!   unconfirmed; per-track/mixed BIN sets are refused.
//! - [U-0531] — `MegaSD` identification, reset and error details:
//!   `crates/top-cart/src/megasd.rs`.
//!
//! # References
//!
//! 1. Terraonion, *MEGA SD DEV MANUAL REV.2* and *`MegaSD` Instruction
//!    Manual*, references 1–2 in `crates/top-cart/src/megasd.rs`
//!    (`official` for the loop directives, uncompressed-audio contract
//!    and launcher layout).
//! 2. C1 resident-disc import in this crate (`disc` module): canonical PCM
//!    storage, the initial virtual 150-sector gap, admission budgets and
//!    the canonical disc fingerprint.
//!
//! [U-0531]: archived source
//! [U-0532]: archived source
//! [U-0533]: archived source

use std::path::Path;

use sha2::{Digest, Sha256};
use top_core::CdToc;

use super::cue::{CueSheet, FileKind, TrackKind};
use super::{DiscError, DiscManifest, ErrorKind, ImportOptions, ResidentDisc};

/// CUE override of the command's loop setting (MD+ spec §3, D pp. 6–7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdPlusLoop {
    /// No CUE directive: retain the command's mode and offset.
    Inherit,
    /// Force looping, restarting at this sector offset from track start.
    Loop { offset_sectors: u32 },
    /// Force playback once, overriding a command that requests looping.
    NoLoop,
}

impl MdPlusLoop {
    /// Resolve a track-play command's mode and sector offset. CUE settings take
    /// precedence (MD+ spec §3, D pp. 6–7). This does not resolve `$1B` range
    /// playback, whose interaction with CUE overrides remains U-0532.
    #[must_use]
    pub const fn resolve_sectors(
        self,
        command_loop: bool,
        command_offset_sectors: u32,
    ) -> (bool, u32) {
        match self {
            Self::Inherit => (command_loop, command_offset_sectors),
            Self::Loop { offset_sectors } => (true, offset_sectors),
            Self::NoLoop => (false, 0),
        }
    }
}

/// Immutable track description. Samples are stereo sample pairs at 44,100 Hz.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdPlusTrack {
    /// CUE number, 1–99.
    pub number: u8,
    /// Absolute sector in the resident timeline (C1's initial 150-sector gap).
    pub start_sector: u32,
    /// Absolute sample-pair offset in that timeline.
    pub start_sample: u64,
    /// Program extent, excluding the initial virtual gap.
    pub length_sectors: u32,
    /// Program sample pairs, including canonical final-sector zero padding.
    pub length_samples: u64,
    /// CUE override, or command-controlled playback.
    pub loop_mode: MdPlusLoop,
    /// True exactly when the CUE supplied a loop directive.
    pub loop_from_cue: bool,
    /// SHA-256 of canonical program PCM bytes, excluding metadata and subcode.
    pub pcm_sha256: [u8; 32],
}

/// Resident PCM and immutable MD+ metadata, with no live codecs or I/O objects.
/// `toc().sectors()[track.start_sector..]` supplies interleaved signed 16-bit
/// little-endian stereo PCM in each sector's `raw` field. Subcode is unused by
/// MD+. Sharing the C1 allocation avoids retaining a second soundtrack.
pub struct MdPlusPack {
    disc: ResidentDisc,
    tracks: Box<[MdPlusTrack]>,
    fingerprint: [u8; 32],
}

impl MdPlusPack {
    /// Resident media usable by a core consumer without codecs or filesystem I/O.
    #[must_use]
    pub fn toc(&self) -> &CdToc {
        self.disc.toc()
    }

    /// Tracks in CUE number order. The returned metadata cannot mutate this pack.
    #[must_use]
    pub fn tracks(&self) -> &[MdPlusTrack] {
        &self.tracks
    }

    /// `mdplus-pack-v1` SHA-256, binding canonical disc content and CUE overrides.
    /// Filenames, ignored comments and host provenance do not affect it.
    #[must_use]
    pub const fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    /// Host-only C1 source hashes and import provenance.
    #[must_use]
    pub fn manifest(&self) -> &DiscManifest {
        self.disc.manifest()
    }

    /// Transfer the core's resident timeline, metadata and pack identity.
    /// The timeline retains its separate C1 fingerprint; bind the returned MD+
    /// fingerprint for MD+ state identity because it also covers loop overrides.
    #[must_use]
    pub fn into_parts(self) -> (CdToc, Box<[MdPlusTrack]>, [u8; 32]) {
        (self.disc.into_parts().0, self.tracks, self.fingerprint)
    }
}

/// Import uncompressed MD+ CUE/WAV or monolithic CUE/BIN (MD+ spec §3).
/// CUE directives override code loop settings; `Inherit` preserves them.
///
/// # Errors
/// Uses C1's error categories and resident cap. U-0532's ambiguous comments,
/// repeats, indices and gaps fail closed. Per-track BIN sets are unconfirmed
/// (§3, U-0533) and refused. Compressed formats are never silently transcoded.
pub fn import_mdplus_cue(
    path: &Path,
    options: &ImportOptions<'_>,
) -> Result<MdPlusPack, DiscError> {
    let disc = super::import::import_mdplus_disc(path, options).map_err(|error| {
        if error.kind() == ErrorKind::ResidentLimit {
            DiscError::new(
                error.kind(),
                format!(
                    "MD+ pack exceeds the MSU-MD resident memory cap; import refused. {}",
                    error.detail()
                ),
            )
        } else {
            error
        }
    })?;
    let mut tracks = Vec::new();
    tracks
        .try_reserve_exact(disc.manifest().tracks.len())
        .map_err(|_| {
            DiscError::new(
                ErrorKind::AllocationFailed,
                "MD+ track metadata allocation failed",
            )
        })?;
    let mut identity = Sha256::new();
    identity.update(b"mdplus-pack-v1\0");
    identity.update(disc.fingerprint());
    for track in &disc.manifest().tracks {
        let loop_mode = directive(
            disc.manifest()
                .provenance
                .texts
                .iter()
                .filter(|text| text.track == Some(track.number) && text.tag == "REM")
                .map(|text| text.value.as_str()),
        )
        .unwrap_or(MdPlusLoop::Inherit);
        if let MdPlusLoop::Loop { offset_sectors } = loop_mode
            && offset_sectors >= track.program
        {
            return Err(gap(
                path,
                &format!(
                    "track {:02}: loop offset {offset_sectors} must be below program length {} sectors (U-0532)",
                    track.number, track.program
                ),
            ));
        }
        let mut pcm = Sha256::new();
        for sector in &disc.toc().sectors()
            [track.index_one as usize..(track.index_one + track.program) as usize]
        {
            if options.is_cancelled() {
                return Err(DiscError::new(
                    ErrorKind::Cancelled,
                    "MD+ import cancelled during track hashing",
                ));
            }
            pcm.update(sector.raw);
        }
        let pcm_sha256 = pcm.finalize().into();
        let (mode, offset) = match loop_mode {
            MdPlusLoop::Inherit => (0u8, 0),
            MdPlusLoop::Loop { offset_sectors } => (1, offset_sectors),
            MdPlusLoop::NoLoop => (2, 0),
        };
        identity.update([track.number, mode]);
        identity.update(offset.to_le_bytes());
        tracks.push(MdPlusTrack {
            number: track.number,
            start_sector: track.index_one,
            start_sample: u64::from(track.index_one) * 588,
            length_sectors: track.program,
            length_samples: u64::from(track.program) * 588,
            loop_mode,
            loop_from_cue: loop_mode != MdPlusLoop::Inherit,
            pcm_sha256,
        });
    }
    Ok(MdPlusPack {
        disc,
        tracks: tracks.into_boxed_slice(),
        fingerprint: identity.finalize().into(),
    })
}

/// Only the exact documented uppercase forms are admitted. Case, internal
/// spacing, quoted forms and repeated directives are unspecified (spec §3,
/// U-0532); indentation and line endings remain ordinary C1 grammar.
pub(super) fn validate_rem(path: &Path, line: usize, raw: &str) -> Result<(), DiscError> {
    let trimmed = raw.trim();
    let mut tokens = trimmed.split_whitespace();
    let Some(rem) = tokens.next() else {
        return Ok(());
    };
    if !rem.eq_ignore_ascii_case("REM") {
        return Ok(());
    }
    let Some(word) = tokens.next() else {
        return Ok(());
    };
    let word = word.trim_matches('"');
    if !word.eq_ignore_ascii_case("LOOP") && !word.eq_ignore_ascii_case("NOLOOP") {
        return Ok(());
    }
    if !trimmed.starts_with("REM ") || parse_directive(&trimmed[4..]).is_none() {
        return Err(gap(
            path,
            &format!("line {line}: unsupported MD+ loop syntax/case/spacing (U-0532)"),
        ));
    }
    Ok(())
}

fn parse_directive(value: &str) -> Option<MdPlusLoop> {
    match value {
        "LOOP" => Some(MdPlusLoop::Loop { offset_sectors: 0 }),
        "NOLOOP" => Some(MdPlusLoop::NoLoop),
        _ => {
            let digits = value.strip_prefix("LOOP ")?;
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            Some(MdPlusLoop::Loop {
                offset_sectors: digits.parse().ok()?,
            })
        }
    }
}

fn directive<'a>(mut values: impl Iterator<Item = &'a str>) -> Option<MdPlusLoop> {
    values.find_map(parse_directive)
}

pub(super) fn validate_sheet(path: &Path, sheet: &CueSheet) -> Result<(), DiscError> {
    let binary = sheet
        .files
        .iter()
        .filter(|file| file.kind == FileKind::Binary)
        .count();
    if binary > 0 && sheet.files.len() != 1 {
        return Err(gap(
            path,
            "per-track/mixed BIN sets are unconfirmed in MD+ spec §3 (U-0533)",
        ));
    }
    for file in &sheet.files {
        if !matches!(file.kind, FileKind::Binary | FileKind::Wave) {
            return Err(DiscError::new(
                ErrorKind::UnsupportedFormat,
                "MegaSD MD+ supports uncompressed WAV/BIN only; MP3, FLAC and OGG import is refused without explicit transcoding.",
            ));
        }
        for track in &file.tracks {
            if track.kind != TrackKind::Audio
                || track.pre
                || track.dcp
                || track.pregap.is_some()
                || track.postgap.is_some()
                || track.indices.len() != 1
                || track.indices[0].0 != 1
            {
                return Err(gap(
                    path,
                    "MD+ requires plain AUDIO tracks with INDEX 01 only; flags/index/pregap interactions are unresolved (U-0532)",
                ));
            }
        }
    }
    let mut seen = [false; 100];
    for text in &sheet.texts {
        if text.tag != "REM" || parse_directive(&text.value).is_none() {
            continue;
        }
        let Some(number) = text.track else {
            return Err(gap(path, "MD+ loop directive must follow TRACK (U-0532)"));
        };
        if std::mem::replace(&mut seen[usize::from(number)], true) {
            return Err(gap(
                path,
                "repeated MD+ loop directives have unspecified precedence (U-0532)",
            ));
        }
    }
    Ok(())
}

fn gap(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedLayout,
        format!("{}: {detail}", path.display()),
    )
}
