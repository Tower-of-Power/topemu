// SPDX-License-Identifier: MPL-2.0
//! Import a cue sheet into a disc: FILE payload probing, resident assembly
//! and transactional publication. The canonical fingerprint is published on
//! [`ResidentDisc`]; it is not part of `CdToc`'s media digest — savestate
//! identity binds it later (`model.rs`). The resident `CdMedia` implements
//! `FrameSource`, so drive reads share the same interface as host streaming
//! providers (`stream.rs`) without changing this import's bytes or identity.
//!
//! # Used in
//!
//! Host disc import for CUE + BINARY/WAVE/FLAC/MP3/OGG and cooked ISO.
//! Streaming raw members is in `stream.rs`; CHD admission is in `chd.rs`.
//!
//! # Overview
//!
//! Each FILE is opened once; header parsing, the payload read and both
//! hashes use that descriptor. Probe bytes/container metadata rather than
//! trusting the extension: the matrix below is exhaustive and a recognized
//! but incompatible payload is `DeclarationMismatch`. PCM WAVE length is
//! known from the data chunk, so admission runs before those bytes are
//! read; FLAC, MP3 and OGG lengths are not, so each decoded packet is admitted
//! before normalization and a failure drops the unpublished buffer. Source
//! mutation during import invalidates the whole staging result; errors
//! carry no media bytes.
//!
//! # Behaviour and quirks
//!
//! ## FILE declarations and actual content
//!
//! Probe bytes/container metadata, rather than trusting extension. The matrix is
//! exhaustive; a recognized but incompatible payload is `DeclarationMismatch`.
//!
//! ```text
//! | FILE token | Accepted payload and track use |
//! | BINARY | Raw sectors; MODE1/2048 (2048 bytes), MODE1/2352, MODE2/2352 or AUDIO (2352). No codec probing can establish a headerless file's meaning: the declaration is required. For AUDIO-only FILEs, a RIFF/WAVE-looking member is imported raw as declared: header bytes become audio and the final partial sector is zero-padded. Record the visible warning “member declared BINARY looks like WAVE; imported raw as declared” in import provenance and session/desktop status. All other recognizable container/declaration mismatches remain DeclarationMismatch. |
//! | WAVE | RIFF/WAVE PCM or IEEE float, or native `fLaC` (common FLAC-under-WAVE convention, supported explicitly). AUDIO only. |
//! | FLAC | Native FLAC; AUDIO only. This token is our CUE extension. |
//! | MP3 | MPEG Layer III elementary audio, with recognized metadata; AUDIO only. Confirm frame structure, not an isolated sync-looking word. MP1/MP2 are unsupported. |
//! | OGG | One Ogg Vorbis stream, strict pages (`decode/vorbis.rs`); AUDIO only. This token is our CUE extension. |
//! ```
//!
//! WAVE v1 accepts unsigned 8-bit PCM, signed 16/24/32-bit PCM, IEEE binary32/64,
//! and `WAVE_FORMAT_EXTENSIBLE` with those subformats and valid-bit alignment.
//! Native FLAC accepts supported integer depths through 32 bits. One or two channels
//! only; duplicate mono, preserve stereo L/R. Reject multichannel, changing sample
//! rate/channel layout, unsupported masks, malformed chunk/block alignment and empty
//! decoded audio. Supported input rate is 8000–192000 Hz inclusive. Skip bounded
//! non-audio chunks/tags, including artwork, without retaining their payloads. Do not
//! apply `ReplayGain`, tag volume, automatic de-emphasis or embedded cue/loop actions.
//!
//! Raw BINARY AUDIO is **little-endian** signed interleaved L,R (CUE BINARY convention,
//! not the optical serial bit order). Pair `(L=0x1234, R=-2)` is `34 12 FE FF`;
//! do not swap its channels or words. MODE1/2352 and MODE2/2352 preserve all raw bytes, including
//! anomalous header/EDC/ECC; importer validation reports anomalies as provenance,
//! not repairs. MODE1/2048 constructs sync, absolute BCD MSF, mode 1, EDC, eight zero
//! reserved bytes and ECC per H2, without scrambling the already normalized bytes.
//! A Mode 2 track holds Form 1, Form 2 and formless sectors in any order; each
//! sector's own subheader tells which (`top_disc::mode2`, quirk 2 there), and only
//! the codes of that form are checked. A virtual gap of a Mode 2 track is empty
//! Form 2 sectors: single-source (Beetle PSX), ref: beetle-psx-libretro@afb665d0b73f:
//! mednafen/cdrom/CDAccess_CHD.c:817-823.
//! Track control and sector type remain explicit even when raw header bytes disagree.
//!
//! Within a BINARY FILE all track sector widths must match. Shared 2352 data/audio
//! is supported; shared 2048/2352 is `UnsupportedLayout` in v1. A separate FILE resets
//! its file-relative origin to zero. A BINARY FILE containing data must end on a whole sector. AUDIO-only BINARY FILE length is ceil(bytes/2352); retain every byte, including an odd final byte, then zero-pad only the last sector to 2352 bytes. Source hashes cover original bytes only; canonical identity includes padding.
//!
//!
//! ## Errors and transactional import
//!
//! ```text
//! | Stable category | Meaning / minimum context |
//! | `CueSyntax`, `TextEncoding`, `BoundExceeded` | CUE line/column/directive; bound and observed value |
//! | `UnsupportedFormat`, `UnsupportedLayout`, `DeclarationMismatch` | Declared/probed type, member, track, unsupported construct |
//! | `MissingMember`, `AmbiguousMember`, `UnsafePath`, `Io` | CUE and relative member; candidates or host error, operation |
//! | `InvalidTimeline`, `ArithmeticOverflow` | Track/index/FILE, source position and conflicting extent/count |
//! | `DecodeCorrupt`, `DecodeTruncated`, `InvalidTrim`, `InvalidSamples` | Member, packet/sample offset where known, effective counts/rate/channels |
//! | `ResidentLimit`, `AllocationFailed` | Cap limit and requested total (sectors, metadata, staging); allocation stage |
//! | `Cancelled`, `SourceChanged` | Stage/member; no partially prepared disc may be published |
//! | `IdentityMismatch`, `FirmwareMissing`, `FirmwareMismatch` | Expected/actual canonical or firmware digest/profile, before state mutation |
//! ```
//!
//! Invalid PCM cannot be replaced with silence. Source mutation during import
//! invalidates the whole staging result (hold handles, compare identity/size and
//! hash the bytes consumed; verify a second complete encoded hash before publishing
//! and fail if it changed). Once imported,
//! the immutable resident disc is authoritative even if the original moves.
//! Errors include no media bytes/dumps. Automatic discovery failure permits plain
//! MD with a visible attachment error; explicit attachment failure refuses the
//! composite request and leaves the previous session intact.
//!
//!
//! # Known unknowns
//!
//!
//! # References
//!
//! 1. **CUE** — [GNU ccd2cue manual](https://www.gnu.org/software/ccd2cue/manual/ccd2cue.html); [CUE conventions](https://wiki.hydrogenaudio.org/index.php?title=Cue_sheet); [libodraw CUE document](https://github.com/libyal/libodraw/blob/main/documentation/CUE%20sheet%20format.asciidoc) §§2.7, 2.9, 5.3, 5.6, 5.8, 5.10, 6.1. File-format documentation; no silicon confidence claim.
//! 2. **WAV** — [McGill WAVE specification](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html) (fmt/data chunks, PCM formats). **FLAC** — [RFC 9639](https://www.rfc-editor.org/rfc/rfc9639.html) §§6, 8.2, 9.
//! 3. **MP3/DEC** — [LAME delay discussion](https://libzplay.sourceforge.net/LAMETAG.html) and [decoder options](https://github.com/lameproject/lame/blob/master/doc/html/detailed.html#decode-mp3delay); [Symphonia 0.6.1](https://docs.rs/symphonia/0.6.1/symphonia/) and its `AudioDecoderOptions`. Software documentation, not cross-architecture qualification.
//! 4. **H1-H3** — 2352-byte audio sectors (588 pairs, 75/s), Mode 1 sync/header/2048/EDC/ECC, and P-W/Q packing: ECMA-130 recording format and the drive contract in `crates/top-mcd/src/cdd.rs`; `official` for formats, gate publication timing U-0213 `unknown`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use top_core::{CdSector, CdToc};

use super::budget;
use super::coding::{self, PAYLOAD, SECTOR};
use super::cue::{self, CueSheet, CueTrack, FileKind, TrackKind};
use super::decode::{self, Expect};
use super::error::{DiscError, ErrorKind};
use super::model::{
    AudioCounts, BuiltDisc, BuiltTrack, CANON_SCHEMA, DECODER, DECODER_FEATURES, DECODER_OPTIONS,
    DiscManifest, FileRecord, NORMALIZER_MATH, PCM_POLICY, Provenance, SUBCODE_POLICY, TRIM_POLICY,
    TextRecord, TrimRecord,
};
use super::normalize::{self, PcmSink};
use super::source::{self, HashingFile, SourceStamp};
use super::stream::{DataTrackHasher, DataTrackHashes};
use super::timeline::{self, PlannedFile};
use super::wave::{self, ChunkSource, WaveMeta};
use crate::classify;

/// Track 1's virtual pregap. Matches `timeline`'s initial pregap of 150.
const TRACK_ONE_PREGAP: u32 = 150;

const ANOMALY_CAP: usize = 32;
pub(super) const CANCEL_STRIDE: u32 = 64;
pub(super) const PROBE: usize = 8192;

/// Cancellation for one import.
pub struct ImportOptions<'a> {
    cancelled: &'a (dyn Fn() -> bool + Sync),
    progress: Option<&'a (dyn Fn(u32, u32) + Sync)>,
    session_catalogue: Option<&'a super::SessionCatalogue>,
}

impl ImportOptions<'static> {
    /// Import until it finishes. Cancellation stays false.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cancelled: &never_cancelled,
            progress: None,
            session_catalogue: None,
        }
    }
}

impl Default for ImportOptions<'static> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> ImportOptions<'a> {
    /// Stop when `cancelled` returns true.
    #[must_use]
    pub fn cancelling(cancelled: &'a (dyn Fn() -> bool + Sync)) -> Self {
        Self {
            cancelled,
            progress: None,
            session_catalogue: None,
        }
    }

    /// Receive completed and total timeline frames on the identity worker.
    #[must_use]
    pub fn with_progress(mut self, progress: &'a (dyn Fn(u32, u32) + Sync)) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Use a validated local layout catalogue in place of the shipped catalogue.
    #[must_use]
    pub fn with_session_catalogue<'b>(
        self,
        catalogue: &'b super::SessionCatalogue,
    ) -> ImportOptions<'b>
    where
        'a: 'b,
    {
        ImportOptions {
            cancelled: self.cancelled,
            progress: self.progress,
            session_catalogue: Some(catalogue),
        }
    }

    fn session_catalogue(&self) -> &super::SessionCatalogue {
        self.session_catalogue
            .unwrap_or_else(|| super::SessionCatalogue::shipped())
    }

    pub(super) fn report(&self, completed: u32, total: u32) {
        top_activity::progress(completed.into(), total.into());
        if let Some(progress) = self.progress {
            progress(completed, total);
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        (self.cancelled)()
    }
}

/// Hashing every sector is the long part of a first launch.
/// [`ImportOptions::report`] writes how far it is.
pub(super) fn identity_step(sectors: u32) -> top_activity::Step {
    top_activity::step!(
        Files,
        "Read the whole disc to identify it ({sectors} sectors)"
    )
}

fn never_cancelled() -> bool {
    false
}

/// Immutable admitted disc. The compatibility name also covers streaming
/// imports: inspect `toc().sectors()` only when explicitly using `import_cue`.
pub struct ResidentDisc {
    toc: CdToc,
    fingerprint: [u8; 32],
    manifest: DiscManifest,
}

impl ResidentDisc {
    pub(super) fn from_parts(toc: CdToc, fingerprint: [u8; 32], manifest: DiscManifest) -> Self {
        Self {
            toc,
            fingerprint,
            manifest,
        }
    }

    /// Timeline the core mounts.
    #[must_use]
    pub fn toc(&self) -> &CdToc {
        &self.toc
    }

    /// An ordinary CD with at least one audio track. A GD-ROM can also
    /// advertise audio in its low-density area.
    #[must_use]
    pub fn has_cd_audio(&self) -> bool {
        self.toc.media_kind() == top_disc::MediaKind::Cd
            && self.toc.tracks().iter().any(|track| !track.data)
    }

    /// Share the immutable timeline with a Neo Geo CD board.
    ///
    /// # Errors
    /// Rejects layouts without a normalized track one or with later data tracks.
    pub fn ngcd_media(&self) -> Result<top_core::ngcd::Disc, DiscError> {
        top_core::ngcd::Disc::new(self.toc.clone())
            .map_err(|reason| DiscError::new(ErrorKind::InvalidTimeline, reason.to_string()))
    }

    /// Transfer the normalized media and its host-only import record.
    #[must_use]
    pub fn into_parts(self) -> (CdToc, DiscManifest) {
        (self.toc, self.manifest)
    }

    /// Versioned canonical SHA-256 for the admitted disc.
    #[must_use]
    pub const fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    /// Host description. Paths here never enter guest state.
    #[must_use]
    pub fn manifest(&self) -> &DiscManifest {
        &self.manifest
    }

    /// Compute the PC Engine CD catalogue SHA-1 over normalized program data.
    ///
    /// The input begins with `TOP-PCECD-PROGRAM-v1\0` (including the NUL)
    /// and the one-byte track count. In disc order, append each track's
    /// one-byte number, one-byte kind (0 audio, 1 data), and little-endian
    /// u32 program sector count, followed by its sectors starting at INDEX 01.
    /// Each Mode 1 sector contributes 2,048 user bytes and each audio sector
    /// contributes 2,352 bytes of interleaved little-endian stereo PCM.
    /// Gaps, subcode, raw data framing and container metadata are excluded.
    /// This is a catalogue key. The canonical fingerprint covers the complete
    /// admitted timeline for deterministic media identity.
    ///
    /// # Errors
    /// Reports an invalid track count or a host failure reading admitted media.
    pub fn pce_cd_sha1(&self) -> Result<[u8; 20], DiscError> {
        use sha1::{Digest, Sha1};

        let mut hash = Sha1::new();
        hash.update(b"TOP-PCECD-PROGRAM-v1\0");
        let tracks = &self.manifest.tracks;
        hash.update([u8::try_from(tracks.len()).map_err(|_| overflow("track count"))?]);
        let mut frame = top_core::Frame::default();
        for track in tracks {
            hash.update([track.number, u8::from(track.data)]);
            hash.update(track.program.to_le_bytes());
            for at in track.index_one..track.index_one + track.program {
                self.toc
                    .read_normalized(at, &mut frame)
                    .map_err(|error| super::family::read_error(&error))?;
                if track.data {
                    hash.update(&frame.raw[16..2064]);
                } else {
                    hash.update(frame.raw);
                }
            }
        }
        Ok(hash.finalize().into())
    }

    /// The 2,048 user bytes of sector `relative` of the first data track,
    /// counted from INDEX 01. `None` without such a sector. In a Mode 2
    /// track they start after the subheader, and a Form 2 sector gives the
    /// first 2,048 of its data bytes.
    ///
    /// # Errors
    /// Reports a host failure reading admitted media.
    pub fn data_sector(&self, relative: u32) -> Result<Option<Box<[u8; 2048]>>, DiscError> {
        let Some(track) = self.manifest.tracks.iter().find(|track| track.data) else {
            return Ok(None);
        };
        if relative >= track.program {
            return Ok(None);
        }
        let mut frame = top_core::Frame::default();
        self.toc
            .read_normalized(track.index_one + relative, &mut frame)
            .map_err(|error| super::family::read_error(&error))?;
        Ok(Some(Box::new(super::family::user_bytes(&frame.raw))))
    }

    /// Versioned SHA-256 of the NGCD sector-evidence view, when available.
    #[must_use]
    pub fn ngcd_evidence_digest(&self) -> Option<[u8; 32]> {
        self.toc.evidence().map(|ev| ev.evidence_digest())
    }

    /// SHA-256 of bytes 16-2063 of track 1, the user bytes of Mode 1, from INDEX 01 through its last
    /// program sector in ascending LBA order (`None` for audio-only discs).
    #[must_use]
    pub fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.toc
            .evidence()
            .and_then(|ev| ev.data_track_user_sha256())
    }
    /// Redump SHA-1 of track 1's original 2,352-byte program sectors when available.
    #[must_use]
    pub fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.toc.evidence().and_then(|ev| ev.data_track_raw_sha1())
    }
}

struct ResidentEvidence {
    built: BuiltDisc,
    widths: Vec<u32>,
    evidence_digest: [u8; 32],
    data_track: DataTrackHashes,
}

impl top_core::SectorEvidenceSource for ResidentEvidence {
    fn evidence_digest(&self) -> [u8; 32] {
        self.evidence_digest
    }

    fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.data_track.user_sha256
    }

    fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.data_track.raw_sha1
    }

    fn sector_evidence(
        &self,
        frame: u32,
    ) -> Result<top_core::SectorEvidence, top_core::MediaFault> {
        super::stream::cue_frame_evidence(&self.built, &self.widths, frame).ok_or_else(|| {
            top_core::MediaFault {
                frame,
                container: "CUE/BIN".into(),
                path: String::new(),
                code: 1,
                reason: "frame outside timeline".into(),
            }
        })
    }
}

/// Import a complete cooked ISO supplied in memory, using the same single-track
/// geometry, Mode 1 reconstruction and fingerprint as the path-based importer.
///
/// # Errors
/// Returns an error for an incomplete sector, invalid timeline or admission bound.
pub fn import_cooked_iso(bytes: &[u8]) -> Result<ResidentDisc, DiscError> {
    use sha2::{Digest, Sha256};

    let (payloads, remainder) = bytes.as_chunks::<2048>();
    if payloads.is_empty() || !remainder.is_empty() {
        return Err(DiscError::new(
            ErrorKind::InvalidTimeline,
            "cooked ISO requires complete 2,048-byte sectors",
        ));
    }
    let frames = u32::try_from(payloads.len()).map_err(|_| overflow("ISO sectors"))?;
    let path = Path::new("memory.iso");
    let sheet = cue::parse_sheet(
        path,
        "FILE \"memory.iso\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    )?;
    let built = timeline::assemble(
        path,
        &[PlannedFile {
            token: "memory.iso".into(),
            line: 1,
            frames,
            tracks: sheet
                .files
                .into_iter()
                .next()
                .ok_or_else(|| DiscError::new(ErrorKind::InvalidTimeline, "missing ISO track"))?
                .tracks,
        }],
        None,
    )?;
    check_budget(
        built.lead_out,
        1,
        index_count(&built.tracks)?,
        1,
        0,
        budget::RESIDENT_CAP,
    )?;
    let first = built.tracks[0].index_one;
    let mut sectors = Vec::new();
    allocate(&mut sectors, built.lead_out)?;
    for (absolute, sector) in (0..built.lead_out).zip(&mut sectors) {
        sector.raw = if absolute < first {
            coding::virtual_data(absolute, false)?
        } else {
            coding::cook_mode1(&payloads[(absolute - first) as usize], absolute)?
        };
    }
    coding::write_subcode(&mut sectors, &built)?;
    let toc = built.toc(|_| (false, 0))?;
    let fingerprint = coding::fingerprint(&built, &toc, &sectors)?;
    let widths = vec![2048];
    let evidence_digest = super::stream::cue_evidence_digest(&built, &widths);
    let evidence = std::sync::Arc::new(ResidentEvidence {
        built: built.clone(),
        widths,
        evidence_digest,
        data_track: DataTrackHashes {
            user_sha256: Some(Sha256::digest(bytes).into()),
            raw_sha1: None,
        },
    });
    let toc = coding::toc_from(toc, sectors, fingerprint)?.with_evidence(evidence);
    let mut manifest = manifest(&built, &toc, &[], Vec::new(), &Anomalies::default());
    manifest.provenance.source_status = "Owned cooked ISO";
    manifest.provenance.files.push(FileRecord {
        cue_path: "memory.iso".into(),
        declared: "BINARY".into(),
        probed: "BINARY MODE1/2048".into(),
        sha256: Sha256::digest(bytes).into(),
        frames,
        sample_pairs: 0,
        channels: 0,
        rate: 0,
        audio: None,
    });
    Ok(ResidentDisc {
        toc,
        fingerprint,
        manifest,
    })
}

/// Read `path` and build a resident disc.
///
/// # Errors
///
/// Returns a [`DiscError`] in one of the disc-content categories. The detail
/// names the cue, member, line or bound. It contains no sector payload.
/// Cancellation and a changed source publish nothing.
pub fn import_cue(path: &Path, options: &ImportOptions<'_>) -> Result<ResidentDisc, DiscError> {
    import_cue_capped(path, options, budget::RESIDENT_CAP)
}

/// [`import_cue`] with an explicit admission ceiling.
///
/// Production passes [`budget::RESIDENT_CAP`]. A crate test passes a smaller
/// cap so a compressed decode can fail closed without a full disc.
///
/// # Errors
///
/// Returns a [`DiscError`] in one of the disc-content categories. The detail
/// names the cue, member, line or bound. It contains no sector payload.
pub(crate) fn import_cue_capped(
    path: &Path,
    options: &ImportOptions<'_>,
    cap: u64,
) -> Result<ResidentDisc, DiscError> {
    ensure_running(options)?;
    let sheet = cue::load_sheet(path)?;
    import_sheet(path, options, cap, sheet, false)
}

pub(crate) fn import_mdplus_disc(
    path: &Path,
    options: &ImportOptions<'_>,
) -> Result<ResidentDisc, DiscError> {
    ensure_running(options)?;
    let sheet = cue::load_mdplus_sheet(path)?;
    super::mdplus::validate_sheet(path, &sheet)?;
    import_sheet(path, options, budget::RESIDENT_CAP, sheet, true)
}

fn import_sheet(
    path: &Path,
    options: &ImportOptions<'_>,
    cap: u64,
    sheet: CueSheet,
    mdplus: bool,
) -> Result<ResidentDisc, DiscError> {
    let mut prepared = prepare(path, &sheet, options)?;
    if mdplus {
        for file in &prepared {
            if file.declared == FileKind::Wave
                && !file
                    .wave
                    .is_some_and(|wave| wave.is_identity() && wave.channels == 2)
            {
                return Err(DiscError::new(
                    ErrorKind::UnsupportedFormat,
                    format!(
                        "{}: MD+ requires 44.1 kHz, 16-bit stereo PCM WAV; compressed audio and implicit transcoding are not supported.",
                        file.token
                    ),
                ));
            }
        }
    }
    let mut sectors = Vec::new();
    decode_pending(options, &sheet, &mut prepared, cap, &mut sectors)?;
    let built = assemble(path, &mut prepared, sheet.sessions, options)?;
    publish(
        options,
        path,
        &built,
        &mut prepared,
        sheet.texts,
        cap,
        sectors,
    )
}

struct Prepared {
    token: String,
    line: u32,
    declared: FileKind,
    probed: String,
    resolved: PathBuf,
    file: File,
    dev: u64,
    ino: u64,
    len: u64,
    frames: u32,
    width: u32,
    channels: u16,
    rate: u32,
    audio: Option<AudioCounts>,
    wave: Option<WaveMeta>,
    pending: Option<Expect>,
    /// Start of this compressed member in the single resident sector buffer.
    staged: Option<usize>,
    probe: Vec<u8>,
    tracks: Vec<CueTrack>,
    hash: [u8; 32],
}

struct Opened {
    file: File,
    len: u64,
    dev: u64,
    ino: u64,
}

struct Seen {
    dev: u64,
    ino: u64,
    path: PathBuf,
    token: String,
}

struct FilePlan<'a> {
    line: u32,
    token: &'a str,
    frames: u32,
    width: u32,
}

struct Placement<'a> {
    tracks: &'a [BuiltTrack],
    file_index: usize,
    sectors: &'a mut [CdSector],
}

fn prepare(
    cue: &Path,
    sheet: &CueSheet,
    options: &ImportOptions<'_>,
) -> Result<Vec<Prepared>, DiscError> {
    let mut prepared = Vec::new();
    let mut seen = Vec::new();
    for file in &sheet.files {
        ensure_running(options)?;
        let resolved = cue::resolve_member(cue, &file.path)?;
        // The window between canonicalization above and this open can still
        // observe a replaced path on a local desktop import. This build does
        // not use openat. The descriptor is the verified object from here on.
        let opened = open_member(&resolved)?;
        if let Some(previous) = seen.iter().find(|item: &&Seen| {
            source::same_member(
                (item.dev, item.ino, &item.path),
                (opened.dev, opened.ino, &resolved),
            )
        }) {
            return Err(reopened(cue, file.line, &file.path, &previous.token));
        }
        seen.push(Seen {
            dev: opened.dev,
            ino: opened.ino,
            path: resolved.clone(),
            token: file.path.clone(),
        });
        let width = timeline::check_widths(cue, file.line, &file.path, file.kind, &file.tracks)?;
        prepared.push(match file.kind {
            FileKind::Binary => plan_binary(cue, &resolved, opened, file, width)?,
            FileKind::Wave => plan_wave(&file.path, file.line, &resolved, opened, &file.tracks)?,
            FileKind::Mp3 => plan_pending(
                &file.path,
                file.line,
                &resolved,
                opened,
                &file.tracks,
                FileKind::Mp3,
                Expect::Mp3,
            )?,
            FileKind::Flac => plan_pending(
                &file.path,
                file.line,
                &resolved,
                opened,
                &file.tracks,
                FileKind::Flac,
                Expect::Flac,
            )?,
            FileKind::Ogg => plan_pending(
                &file.path,
                file.line,
                &resolved,
                opened,
                &file.tracks,
                FileKind::Ogg,
                Expect::Vorbis,
            )?,
        });
    }
    Ok(prepared)
}

fn open_member(path: &Path) -> Result<Opened, DiscError> {
    let file = File::open(path).map_err(|error| io_at(path, &error))?;
    let meta = file.metadata().map_err(|error| io_at(path, &error))?;
    let (dev, ino) = source::device_inode(&meta);
    Ok(Opened {
        file,
        len: meta.len(),
        dev,
        ino,
    })
}

fn plan_binary(
    cue: &Path,
    resolved: &Path,
    opened: Opened,
    file: &cue::CueFile,
    width: u32,
) -> Result<Prepared, DiscError> {
    let mut opened = opened;
    let probe = read_probe(&mut opened.file, resolved, opened.len)?;
    let (frames, probed) = binary_layout(cue, resolved, file, opened.len, width, &probe)?;
    Ok(prepared_from(
        resolved,
        opened,
        MemberMeta {
            token: &file.path,
            line: file.line,
            declared: FileKind::Binary,
            probed,
            frames,
            width,
            channels: 0,
            rate: 0,
            audio: None,
            wave: None,
            pending: None,
            probe,
            tracks: &file.tracks,
        },
    ))
}

pub(super) fn binary_layout(
    cue: &Path,
    resolved: &Path,
    file: &cue::CueFile,
    len: u64,
    width: u32,
    probe: &[u8],
) -> Result<(u32, String), DiscError> {
    let tracks = &file.tracks;
    let conflict = classify::binary_conflict(probe);
    let audio_only = tracks.iter().all(|track| track.kind == TrackKind::Audio);
    if let Some(kind) = conflict
        && !(kind == "WAVE" && audio_only)
    {
        return Err(DiscError::new(
            ErrorKind::DeclarationMismatch,
            format!("{}: BINARY member probed as {kind}", resolved.display()),
        ));
    }
    if width == 0 || (!audio_only && !len.is_multiple_of(u64::from(width))) {
        return Err(misaligned(cue, file.line, &file.path, len, width));
    }
    let frames =
        u32::try_from(len.div_ceil(u64::from(width))).map_err(|_| overflow("sector count"))?;
    Ok((
        frames,
        conflict.map_or_else(|| probed_binary(tracks), str::to_string),
    ))
}

fn plan_wave(
    token: &str,
    line: u32,
    resolved: &Path,
    opened: Opened,
    tracks: &[CueTrack],
) -> Result<Prepared, DiscError> {
    let mut opened = opened;
    match wave::survey(&mut opened.file, resolved, opened.len)? {
        wave::WaveBody::NativeFlac => plan_pending(
            token,
            line,
            resolved,
            opened,
            tracks,
            FileKind::Wave,
            Expect::WaveFlac,
        ),
        wave::WaveBody::Pcm(wave) => {
            let audio = audio_from_wave(&wave)?;
            let frames = wave.frames;
            let channels = wave.channels;
            let rate = wave.rate;
            let probed = wave.probed();
            Ok(prepared_from(
                resolved,
                opened,
                MemberMeta {
                    token,
                    line,
                    declared: FileKind::Wave,
                    probed,
                    frames,
                    width: sector_width()?,
                    channels,
                    rate,
                    audio: Some(audio),
                    wave: Some(wave),
                    pending: None,
                    probe: Vec::new(),
                    tracks,
                },
            ))
        }
    }
}

fn plan_pending(
    token: &str,
    line: u32,
    resolved: &Path,
    opened: Opened,
    tracks: &[CueTrack],
    declared: FileKind,
    expect: Expect,
) -> Result<Prepared, DiscError> {
    Ok(prepared_from(
        resolved,
        opened,
        MemberMeta {
            token,
            line,
            declared,
            probed: declared.as_str().to_string(),
            frames: 0,
            width: sector_width()?,
            channels: 0,
            rate: 0,
            audio: None,
            wave: None,
            pending: Some(expect),
            probe: Vec::new(),
            tracks,
        },
    ))
}

fn audio_from_wave(wave: &WaveMeta) -> Result<AudioCounts, DiscError> {
    let padded = u64::from(wave.frames)
        .checked_mul(normalize::PAIRS_PER_SECTOR)
        .and_then(|pairs| pairs.checked_sub(wave.output_pairs))
        .ok_or_else(|| overflow("wave padding"))?;
    Ok(AudioCounts {
        decoded: wave.pairs,
        leading_removed: 0,
        trailing_removed: 0,
        retained: wave.pairs,
        resampled: wave.output_pairs,
        padded,
        trim: TrimRecord::NotApplicable,
    })
}

struct MemberMeta<'a> {
    token: &'a str,
    line: u32,
    declared: FileKind,
    probed: String,
    frames: u32,
    width: u32,
    channels: u16,
    rate: u32,
    audio: Option<AudioCounts>,
    wave: Option<WaveMeta>,
    pending: Option<Expect>,
    probe: Vec<u8>,
    tracks: &'a [CueTrack],
}

fn prepared_from(resolved: &Path, opened: Opened, meta: MemberMeta<'_>) -> Prepared {
    Prepared {
        token: meta.token.to_string(),
        line: meta.line,
        declared: meta.declared,
        probed: meta.probed,
        resolved: resolved.to_path_buf(),
        file: opened.file,
        dev: opened.dev,
        ino: opened.ino,
        len: opened.len,
        frames: meta.frames,
        width: meta.width,
        channels: meta.channels,
        rate: meta.rate,
        audio: meta.audio,
        wave: meta.wave,
        pending: meta.pending,
        staged: None,
        probe: meta.probe,
        tracks: meta.tracks.to_vec(),
        hash: [0; 32],
    }
}

fn read_probe(file: &mut File, path: &Path, len: u64) -> Result<Vec<u8>, DiscError> {
    let take = len.min(u64::try_from(PROBE).unwrap_or(u64::MAX));
    let take = usize::try_from(take).map_err(|_| overflow("probe"))?;
    if take == 0 {
        return Ok(Vec::new());
    }
    let mut buf = [0u8; PROBE];
    file.read_exact(&mut buf[..take])
        .map_err(|error| io_at(path, &error))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_at(path, &error))?;
    Ok(buf[..take].to_vec())
}

#[derive(Clone, Copy)]
pub(super) struct CueBounds {
    virtual_sectors: u32,
    tracks: u32,
    indices: u32,
    files: u32,
    text_bytes: u64,
}

/// Decode compressed members before the timeline is built.
///
/// WAV and BINARY already have a frame count, so this returns without an
/// extra cancellation check. That keeps the hashed WAVE pass's call count.
fn decode_pending(
    options: &ImportOptions<'_>,
    sheet: &CueSheet,
    prepared: &mut [Prepared],
    cap: u64,
    sectors: &mut Vec<CdSector>,
) -> Result<(), DiscError> {
    if prepared.iter().all(|file| file.pending.is_none()) {
        return Ok(());
    }
    let bounds = cue_bounds(sheet)?;
    for index in 0..prepared.len() {
        if prepared[index].pending.is_none() {
            continue;
        }
        ensure_running(options)?;
        let known = known_frames(prepared, index)?;
        project_cap(&bounds, known, 0, cap)?;
        confirm_identity(&prepared[index])?;
        let start = sectors.len();
        let mut sink = DecodedSectors {
            sectors,
            raw: [0; SECTOR],
            filled: 0,
        };
        let decoded = {
            let file = &mut prepared[index];
            let expect = file
                .pending
                .ok_or_else(|| changed(&file.resolved, "compressed member was not decoded"))?;
            let admit = |pairs: u64| project_cap(&bounds, known, pairs, cap);
            decode::decode_member(
                decode::DecodeRequest {
                    file: &mut file.file,
                    path: &file.resolved,
                    len: file.len,
                    expect,
                    cancelled: options.cancelled,
                    admit: &admit,
                },
                &mut sink,
            )?
        };
        sink.finish()?;
        store_decoded(&mut prepared[index], decoded, start)?;
    }
    Ok(())
}

fn cue_bounds(sheet: &CueSheet) -> Result<CueBounds, DiscError> {
    let mut tracks = 0u32;
    let mut indices = 0u32;
    for file in &sheet.files {
        for track in &file.tracks {
            tracks = tracks
                .checked_add(1)
                .ok_or_else(|| overflow("track count"))?;
            let count = u32::try_from(track.indices.len()).map_err(|_| overflow("index count"))?;
            let virtual_zero = (track.number == 1 || track.pregap.unwrap_or(0) > 0)
                && !track.indices.iter().any(|point| point.0 == 0);
            let count = count + u32::from(virtual_zero);
            indices = indices
                .checked_add(count)
                .ok_or_else(|| overflow("index count"))?;
        }
    }
    Ok(CueBounds {
        virtual_sectors: virtual_sectors(sheet)?,
        tracks,
        indices,
        files: u32::try_from(sheet.files.len()).map_err(|_| overflow("file count"))?,
        text_bytes: text_bytes(&sheet.texts)?,
    })
}

/// Pregaps and postgaps that are not stored in a FILE.
///
/// Track 1 contributes its 150-sector initial pregap once. Later tracks contribute
/// only a declared pregap. This is a lower bound: synthesized index 00 is not
/// counted twice, and a still-undecoded member contributes no program sectors.
fn virtual_sectors(sheet: &CueSheet) -> Result<u32, DiscError> {
    let mut total = 0u32;
    for file in &sheet.files {
        for track in &file.tracks {
            let pregap = if track.number == 1 {
                TRACK_ONE_PREGAP
            } else {
                track.pregap.unwrap_or(0)
            };
            total = checked(total, pregap)?;
            total = checked(total, track.postgap.unwrap_or(0))?;
        }
    }
    Ok(total)
}

fn known_frames(prepared: &[Prepared], skip: usize) -> Result<u32, DiscError> {
    let mut total = 0u32;
    for (index, file) in prepared.iter().enumerate() {
        if index == skip {
            continue;
        }
        total = checked(total, file.frames)?;
    }
    Ok(total)
}

/// Streaming BINARY pays only the existing CUE metadata and scratch terms.
pub(super) fn admit_streaming_cue(sheet: &CueSheet) -> Result<CueBounds, DiscError> {
    let bounds = cue_bounds(sheet)?;
    check_budget(
        0,
        bounds.tracks,
        bounds.indices,
        bounds.files,
        bounds.text_bytes,
        budget::RESIDENT_CAP,
    )?;
    Ok(bounds)
}

fn check_budget(
    lead_out: u32,
    tracks: u32,
    indices: u32,
    files: u32,
    text_bytes: u64,
    cap: u64,
) -> Result<(), DiscError> {
    let admitted = if cap == budget::RESIDENT_CAP {
        budget::admit(lead_out, tracks, indices, files, text_bytes)
    } else {
        budget::admit_capped(lead_out, tracks, indices, files, text_bytes, cap)
    };
    admitted.map(|_| ())
}

fn project_cap(bounds: &CueBounds, known: u32, pairs: u64, cap: u64) -> Result<(), DiscError> {
    let produced = normalize::file_frames(pairs)?;
    let lead = bounds
        .virtual_sectors
        .checked_add(known)
        .and_then(|sum| sum.checked_add(produced))
        .ok_or_else(|| overflow("timeline"))?;
    check_budget(
        lead,
        bounds.tracks,
        bounds.indices,
        bounds.files,
        bounds.text_bytes,
        cap,
    )
}

fn store_decoded(
    file: &mut Prepared,
    decoded: decode::DecodedAudio,
    start: usize,
) -> Result<(), DiscError> {
    confirm_identity(file)?;
    file.hash = decoded.hash;
    file.frames = decoded.frames;
    file.channels = decoded.channels;
    file.rate = decoded.rate;
    file.audio = Some(decoded.counts);
    file.probed = decoded.probed;
    file.pending = None;
    file.staged = Some(start);
    Ok(())
}

/// The only soundtrack allocation. Each compressed FILE ends on a zero-padded sector.
struct DecodedSectors<'a> {
    sectors: &'a mut Vec<CdSector>,
    raw: [u8; SECTOR],
    filled: usize,
}

impl DecodedSectors<'_> {
    fn flush(&mut self) -> Result<(), DiscError> {
        // At most 1024 spare sectors (~2.4 MiB) fit inside the 16 MiB
        // staging reserve already included in every running cap check.
        if self.sectors.len() == self.sectors.capacity() {
            self.sectors.try_reserve_exact(1024).map_err(|_| {
                DiscError::new(
                    ErrorKind::AllocationFailed,
                    "allocation failed during compressed sectors",
                )
            })?;
        }
        self.sectors.push(CdSector {
            raw: self.raw,
            subcode: [0; 96],
        });
        self.raw.fill(0);
        self.filled = 0;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), DiscError> {
        if self.filled > 0 {
            self.flush()?;
        }
        Ok(())
    }
}

impl PcmSink for DecodedSectors<'_> {
    fn push_pair(&mut self, left: i16, right: i16) -> Result<(), DiscError> {
        self.raw[self.filled..self.filled + 2].copy_from_slice(&left.to_le_bytes());
        self.raw[self.filled + 2..self.filled + 4].copy_from_slice(&right.to_le_bytes());
        self.filled += 4;
        if self.filled == SECTOR {
            self.flush()?;
        }
        Ok(())
    }
}

fn plan_member(file: &Prepared) -> PlannedFile {
    PlannedFile {
        token: file.token.clone(),
        line: file.line,
        frames: file.frames,
        tracks: file.tracks.clone(),
    }
}

fn lone_binary_member(prepared: &[Prepared]) -> Option<&Path> {
    match prepared {
        [file] if file.declared == FileKind::Binary => Some(&file.resolved),
        _ => None,
    }
}

fn cue_ready_prefix(file: &mut Prepared) -> Result<Option<u32>, DiscError> {
    use super::family::cdi;

    let Some(track) = file.tracks.first() else {
        return Ok(None);
    };
    if file.declared != FileKind::Binary
        || track.number != 1
        || track.kind != TrackKind::Audio
        || track.indices.first() != Some(&(0, 0))
    {
        return Ok(None);
    }
    let Some(&(1, stored_gap)) = track
        .indices
        .get(1)
        .filter(|(_, frame)| *frame < file.frames)
    else {
        return Ok(None);
    };
    cdi::ready_prefix(stored_gap, track.pregap, |frame| {
        let mut raw = [0; SECTOR];
        file.file
            .seek(SeekFrom::Start(u64::from(frame) * SECTOR as u64))
            .and_then(|_| file.file.read_exact(&mut raw))
            .map_err(|error| io_at(&file.resolved, &error))?;
        Ok(raw)
    })
}

fn assemble(
    cue: &Path,
    prepared: &mut [Prepared],
    markers: Option<Vec<u8>>,
    options: &ImportOptions<'_>,
) -> Result<BuiltDisc, DiscError> {
    let files = prepared.iter().map(plan_member).collect::<Vec<_>>();
    let ready_prefix = if markers.is_none()
        && let Some(first) = prepared.first_mut()
    {
        cue_ready_prefix(first)?
    } else {
        None
    };
    let mut built = timeline::assemble_with_ready(cue, &files, markers, ready_prefix)?;
    if built.markers.is_some() {
        options
            .session_catalogue()
            .restore(cue, &mut built, true, |built| {
                hash_cue_tracks(built, prepared, options)
            })?;
    }
    Ok(built)
}

fn hash_cue_tracks(
    built: &BuiltDisc,
    prepared: &mut [Prepared],
    options: &ImportOptions<'_>,
) -> Result<Vec<[u8; 20]>, DiscError> {
    use sha1::{Digest, Sha1};

    const HASH_FRAMES: u32 = 6;
    if built
        .tracks
        .iter()
        .any(|track| cue_raw(track, &prepared[track.file_index]).1 != track.program)
    {
        return Ok(Vec::new());
    }
    let mut hashes = Vec::with_capacity(built.tracks.len());
    let mut bytes = [0; 2352 * HASH_FRAMES as usize];
    for track in &built.tracks {
        let file = &mut prepared[track.file_index];
        file.file
            .seek(std::io::SeekFrom::Start(
                u64::from(track.stored_frame) * 2352,
            ))
            .map_err(|error| io_at(&file.resolved, &error))?;
        let mut hash = Sha1::new();
        let mut frames = track.stored_gap + track.program;
        while frames != 0 {
            ensure_running(options)?;
            let count = frames.min(HASH_FRAMES);
            let block = &mut bytes[..count as usize * 2352];
            file.file
                .read_exact(block)
                .map_err(|error| io_at(&file.resolved, &error))?;
            hash.update(block);
            frames -= count;
        }
        hashes.push(hash.finalize().into());
    }
    Ok(hashes)
}

fn cue_raw(track: &BuiltTrack, file: &Prepared) -> (bool, u32) {
    if file.declared == FileKind::Binary {
        track.binary_raw(file.len, file.width)
    } else {
        (false, 0)
    }
}

fn publish(
    options: &ImportOptions<'_>,
    cue: &Path,
    built: &BuiltDisc,
    prepared: &mut [Prepared],
    texts: Vec<TextRecord>,
    cap: u64,
    mut sectors: Vec<CdSector>,
) -> Result<ResidentDisc, DiscError> {
    let text_bytes = text_bytes(&texts)?;
    let indices = index_count(&built.tracks)?;
    let tracks = u32::try_from(built.tracks.len()).map_err(|_| overflow("track count"))?;
    let files = u32::try_from(prepared.len()).map_err(|_| overflow("file count"))?;
    check_budget(built.lead_out, tracks, indices, files, text_bytes, cap)?;
    allocate(&mut sectors, built.lead_out)?;
    place_decoded(options, cue, built, prepared, &mut sectors)?;
    let mut anomalies = Anomalies::default();
    fill(options, cue, built, prepared, &mut sectors, &mut anomalies)?;
    if built.markers.is_none()
        && built.tracks[0].stored_gap != 0
        && !super::family::cdi::ready_label(
            &sectors[super::family::cdi::READY_LABEL_FRAME as usize].raw,
        )
    {
        return Err(changed(cue, "CD-i Ready label changed during admission"));
    }
    coding::write_subcode(&mut sectors, built)?;
    let sidecar = super::sidecar::load(cue, lone_binary_member(prepared), built)?;
    if let Some(sidecar) = &sidecar {
        for absolute in sidecar.frames() {
            sidecar.apply(absolute, &mut sectors[absolute as usize].subcode);
        }
    }
    let toc = built.toc(|track| cue_raw(track, &prepared[track.file_index]))?;
    let fingerprint = super::sidecar::fingerprint(
        coding::fingerprint(built, &toc, &sectors)?,
        sidecar.as_deref(),
    );
    let widths: Vec<u32> = prepared
        .iter()
        .map(|file| {
            if file.declared == FileKind::Binary {
                file.width
            } else {
                2352
            }
        })
        .collect();
    let evidence_digest = super::stream::cue_evidence_digest(built, &widths);
    let data_track = built.tracks.first().filter(|track| track.data).map_or_else(
        DataTrackHashes::default,
        |track| {
            let mut hasher = DataTrackHasher::new();
            for absolute in track.index_one..track.index_one + track.program {
                let evidence = super::stream::cue_track_evidence(track, &widths, absolute);
                hasher.push(&sectors[absolute as usize].raw, evidence.main);
            }
            hasher.finish()
        },
    );
    let evidence = std::sync::Arc::new(ResidentEvidence {
        built: built.clone(),
        widths,
        evidence_digest,
        data_track,
    });
    let toc = coding::toc_from(toc, sectors, fingerprint)?.with_evidence(evidence);
    let mut manifest = manifest(built, &toc, prepared, texts, &anomalies);
    manifest.sidecar = sidecar;
    Ok(ResidentDisc {
        toc,
        fingerprint,
        manifest,
    })
}

fn text_bytes(texts: &[TextRecord]) -> Result<u64, DiscError> {
    let mut total = 0u64;
    for text in texts {
        let len = text.tag.len().saturating_add(text.value.len());
        let len = u64::try_from(len).map_err(|_| overflow("cue text"))?;
        total = total.checked_add(len).ok_or_else(|| overflow("cue text"))?;
    }
    Ok(total)
}

fn index_count(tracks: &[BuiltTrack]) -> Result<u32, DiscError> {
    let mut total = 0u32;
    for track in tracks {
        let count = u32::try_from(track.indices.len()).map_err(|_| overflow("index count"))?;
        total = total
            .checked_add(count)
            .ok_or_else(|| overflow("index count"))?;
    }
    Ok(total)
}

fn fill(
    options: &ImportOptions<'_>,
    cue: &Path,
    built: &BuiltDisc,
    prepared: &mut [Prepared],
    sectors: &mut [CdSector],
    anomalies: &mut Anomalies,
) -> Result<(), DiscError> {
    for (index, file) in prepared.iter_mut().enumerate() {
        fill_one(options, cue, file, &built.tracks, index, sectors, anomalies)?;
    }
    fill_virtual(built, sectors)
}

fn fill_one(
    options: &ImportOptions<'_>,
    cue: &Path,
    file: &mut Prepared,
    tracks: &[BuiltTrack],
    file_index: usize,
    sectors: &mut [CdSector],
    anomalies: &mut Anomalies,
) -> Result<(), DiscError> {
    ensure_running(options)?;
    if file.pending.is_some() {
        return Err(changed(&file.resolved, "compressed member was not decoded"));
    }
    if file.staged.is_some() {
        return confirm_identity(file);
    }
    confirm_identity(file)?;
    let path = file.resolved.clone();
    let probe = file.probe.clone();
    let expected = file.wave;
    let declared = file.declared;
    let token = file.token.clone();
    let plan_line = file.line;
    let plan_frames = file.frames;
    let plan_width = file.width;
    let len = file.len;
    let plan = FilePlan {
        line: plan_line,
        token: &token,
        frames: plan_frames,
        width: plan_width,
    };
    let (hash, second) = {
        let mut reader = HashingFile::start(&mut file.file, &path, len, &probe)?;
        if declared == FileKind::Wave {
            let Some(expected) = expected else {
                return Err(changed(&path, "WAVE metadata missing"));
            };
            wave::consume(
                &mut HashChunks { inner: &mut reader },
                &path,
                len,
                |source, meta| {
                    if *meta != expected {
                        return Err(changed(&path, "WAVE metadata changed during import"));
                    }
                    if meta.is_identity() {
                        fill_wave(
                            options,
                            cue,
                            source,
                            &plan,
                            meta,
                            &mut Placement {
                                tracks,
                                file_index,
                                sectors,
                            },
                        )
                    } else {
                        fill_resampled(
                            options,
                            cue,
                            &path,
                            source,
                            &plan,
                            meta,
                            &mut Placement {
                                tracks,
                                file_index,
                                sectors,
                            },
                        )
                    }
                },
            )?;
        } else {
            fill_binary(
                options,
                cue,
                &mut reader,
                &plan,
                &mut Placement {
                    tracks,
                    file_index,
                    sectors,
                },
                anomalies,
            )?;
        }
        let hash = reader.finish()?;
        let second = reader.replay()?;
        (hash, second)
    };
    file.hash = hash;
    ensure_running(options)?;
    confirm_identity(file)?;
    let now = source_now(file, second)?;
    let first = SourceStamp {
        len: file.len,
        dev: file.dev,
        ino: file.ino,
        hash,
    };
    if !source::same_source(&first, &now) {
        return Err(changed(&path, "member bytes changed during import"));
    }
    Ok(())
}

struct HashChunks<'a, 'b> {
    inner: &'a mut HashingFile<'b>,
}

impl ChunkSource for HashChunks<'_, '_> {
    fn position(&self) -> u64 {
        self.inner.consumed()
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), DiscError> {
        self.inner.read_exact(buf)
    }

    fn skip(&mut self, count: u64) -> Result<(), DiscError> {
        self.inner.skip(count)
    }
}

/// Destinations are monotonically later than packed compressed sources. Move
/// backwards in the same allocation so no second soundtrack is retained.
fn place_decoded(
    options: &ImportOptions<'_>,
    cue: &Path,
    built: &BuiltDisc,
    prepared: &[Prepared],
    sectors: &mut [CdSector],
) -> Result<(), DiscError> {
    for (file_index, file) in prepared.iter().enumerate().rev() {
        let Some(start) = file.staged else {
            continue;
        };
        let plan = FilePlan {
            line: file.line,
            token: &file.token,
            frames: file.frames,
            width: file.width,
        };
        let absolutes = stored_absolutes(cue, &plan, &built.tracks, file_index)?;
        for (index, absolute) in absolutes.into_iter().enumerate().rev() {
            if index.is_multiple_of(usize::try_from(CANCEL_STRIDE).unwrap_or(64)) {
                ensure_running(options)?;
            }
            let source = start
                .checked_add(index)
                .ok_or_else(|| overflow("compressed placement"))?;
            let destination =
                usize::try_from(absolute).map_err(|_| overflow("compressed placement"))?;
            if destination < source {
                return Err(overflow("compressed placement order"));
            }
            sectors.swap(source, destination);
        }
    }
    Ok(())
}

fn fill_resampled(
    options: &ImportOptions<'_>,
    cue: &Path,
    path: &Path,
    reader: &mut impl ChunkSource,
    plan: &FilePlan<'_>,
    wave: &WaveMeta,
    placed: &mut Placement<'_>,
) -> Result<(), DiscError> {
    let absolutes = stored_absolutes(cue, plan, placed.tracks, placed.file_index)?;
    let format = normalize::PcmFormat {
        kind: wave.kind,
        channels: wave.channels,
        rate: wave.rate,
        container_bits: wave.container_bits,
        valid_bits: wave.valid_bits,
    };
    let mut normalizer = normalize::Normalizer::new(path, wave.rate, wave.channels)?;
    let mut sink = SectorOut {
        options,
        sectors: placed.sectors,
        absolutes: &absolutes,
        raw: [0; SECTOR],
        filled: 0,
        written: 0,
    };
    let align = usize::from(wave.block_align);
    let chunk = aligned_chunk(align)?;
    let mut left = wave
        .pairs
        .checked_mul(u64::from(wave.block_align))
        .ok_or_else(|| overflow("wave frame"))?;
    let mut buf = [0u8; 4096];
    while left > 0 {
        let step = left.min(u64::try_from(chunk).map_err(|_| overflow("wave frame"))?);
        let step_usize = usize::try_from(step).map_err(|_| overflow("wave frame"))?;
        reader.read_exact(&mut buf[..step_usize])?;
        normalizer.push_interleaved(&format, &buf[..step_usize], &mut sink)?;
        left -= step;
    }
    let emitted = normalizer.finish(&mut sink)?;
    let written = sink.finish()?;
    if emitted != wave.output_pairs || written != absolutes.len() {
        return Err(gap(cue, plan, 0, plan.frames));
    }
    Ok(())
}

fn aligned_chunk(align: usize) -> Result<usize, DiscError> {
    if align == 0 || align > 4096 {
        return Err(overflow("wave frame"));
    }
    Ok(4096 / align * align)
}

struct SectorOut<'a> {
    options: &'a ImportOptions<'a>,
    sectors: &'a mut [CdSector],
    absolutes: &'a [u32],
    raw: [u8; SECTOR],
    filled: usize,
    written: usize,
}

impl SectorOut<'_> {
    fn flush(&mut self) -> Result<(), DiscError> {
        let index = self.written;
        let stride = usize::try_from(CANCEL_STRIDE).map_err(|_| overflow("cancel"))?;
        if index.is_multiple_of(stride) {
            ensure_running(self.options)?;
        }
        let absolute = self
            .absolutes
            .get(index)
            .copied()
            .ok_or_else(|| overflow("sector index"))?;
        put(self.sectors, absolute, &self.raw)?;
        self.raw.fill(0);
        self.filled = 0;
        self.written = index.saturating_add(1);
        Ok(())
    }

    fn finish(&mut self) -> Result<usize, DiscError> {
        if self.filled > 0 {
            self.flush()?;
        }
        Ok(self.written)
    }
}

impl PcmSink for SectorOut<'_> {
    fn push_pair(&mut self, left: i16, right: i16) -> Result<(), DiscError> {
        if self.filled.saturating_add(4) > SECTOR {
            return Err(overflow("pcm sector"));
        }
        let start = self.filled;
        self.raw[start..start + 2].copy_from_slice(&left.to_le_bytes());
        self.raw[start + 2..start + 4].copy_from_slice(&right.to_le_bytes());
        self.filled = start.saturating_add(4);
        if self.filled == SECTOR {
            self.flush()?;
        }
        Ok(())
    }
}

fn stored_absolutes(
    cue: &Path,
    plan: &FilePlan<'_>,
    tracks: &[BuiltTrack],
    file_index: usize,
) -> Result<Vec<u32>, DiscError> {
    let mut absolutes = Vec::new();
    let mut frame = 0u32;
    for track in tracks.iter().filter(|track| track.file_index == file_index) {
        if track.stored_frame != frame {
            return Err(gap(cue, plan, track.number, frame));
        }
        let stored = track.stored_gap.saturating_add(track.program);
        for offset in 0..stored {
            absolutes.try_reserve(1).map_err(|_error| {
                DiscError::new(
                    ErrorKind::AllocationFailed,
                    "allocation failed during sector map",
                )
            })?;
            absolutes.push(abs_stored(track, offset)?);
            frame = frame.saturating_add(1);
        }
    }
    if frame != plan.frames {
        return Err(gap(cue, plan, 0, frame));
    }
    Ok(absolutes)
}

fn fill_binary(
    options: &ImportOptions<'_>,
    cue: &Path,
    reader: &mut HashingFile<'_>,
    plan: &FilePlan<'_>,
    placed: &mut Placement<'_>,
    anomalies: &mut Anomalies,
) -> Result<(), DiscError> {
    let mut frame = 0u32;
    for track in placed
        .tracks
        .iter()
        .filter(|track| track.file_index == placed.file_index)
    {
        if track.stored_frame != frame {
            return Err(gap(cue, plan, track.number, frame));
        }
        let stored = track.stored_gap.saturating_add(track.program);
        for offset in 0..stored {
            if offset % CANCEL_STRIDE == 0 {
                ensure_running(options)?;
            }
            let absolute = abs_stored(track, offset)?;
            let raw = read_binary_sector(reader, plan.width, track, absolute, anomalies)?;
            put(placed.sectors, absolute, &raw)?;
            frame = frame.saturating_add(1);
        }
    }
    if frame != plan.frames {
        return Err(gap(cue, plan, 0, frame));
    }
    Ok(())
}

fn read_binary_sector(
    reader: &mut HashingFile<'_>,
    width: u32,
    track: &BuiltTrack,
    absolute: u32,
    anomalies: &mut Anomalies,
) -> Result<[u8; SECTOR], DiscError> {
    if width == payload_width()? {
        let mut payload = [0u8; PAYLOAD];
        reader.read_exact(&mut payload)?;
        return coding::cook_mode1(&payload, absolute);
    }
    let mut raw = [0u8; SECTOR];
    let count = if track.data {
        SECTOR
    } else {
        usize::try_from(reader.remaining().min(SECTOR as u64))
            .map_err(|_| overflow("raw audio tail"))?
    };
    reader.read_exact(&mut raw[..count])?;
    if track.data
        && let Some(note) = coding::header_anomaly(&raw, absolute, track.mode2)?
    {
        anomalies.push(note);
    }
    Ok(raw)
}

fn fill_wave(
    options: &ImportOptions<'_>,
    cue: &Path,
    reader: &mut impl ChunkSource,
    plan: &FilePlan<'_>,
    wave: &WaveMeta,
    placed: &mut Placement<'_>,
) -> Result<(), DiscError> {
    let mut frame = 0u32;
    for track in placed
        .tracks
        .iter()
        .filter(|track| track.file_index == placed.file_index)
    {
        if track.stored_frame != frame {
            return Err(gap(cue, plan, track.number, frame));
        }
        let stored = track.stored_gap.saturating_add(track.program);
        for offset in 0..stored {
            if offset % CANCEL_STRIDE == 0 {
                ensure_running(options)?;
            }
            let raw = read_wave_frame(reader, wave, frame)?;
            let absolute = abs_stored(track, offset)?;
            put(placed.sectors, absolute, &raw)?;
            frame = frame.saturating_add(1);
        }
    }
    if frame != plan.frames {
        return Err(gap(cue, plan, 0, frame));
    }
    Ok(())
}

fn read_wave_frame(
    reader: &mut impl ChunkSource,
    wave: &WaveMeta,
    frame: u32,
) -> Result<[u8; SECTOR], DiscError> {
    let start = u64::from(frame).saturating_mul(588);
    let count = wave.pairs.saturating_sub(start).min(588);
    let nbytes = count.saturating_mul(u64::from(wave.block_align));
    let nbytes = usize::try_from(nbytes).map_err(|_| overflow("wave frame"))?;
    let mut encoded = [0u8; SECTOR];
    if nbytes > encoded.len() {
        return Err(overflow("wave frame"));
    }
    reader.read_exact(&mut encoded[..nbytes])?;
    let mut raw = [0u8; SECTOR];
    wave::expand_pcm(&encoded[..nbytes], wave.channels, &mut raw);
    Ok(raw)
}

fn fill_virtual(built: &BuiltDisc, sectors: &mut [CdSector]) -> Result<(), DiscError> {
    for track in &built.tracks {
        for offset in 0..track.pregap {
            let absolute = checked(track.start, offset)?;
            put(sectors, absolute, &virtual_raw(track, absolute)?)?;
        }
        let base = track
            .start
            .saturating_add(track.pregap)
            .saturating_add(track.stored_gap)
            .saturating_add(track.program);
        for offset in 0..track.postgap {
            let absolute = checked(base, offset)?;
            put(sectors, absolute, &virtual_raw(track, absolute)?)?;
        }
    }
    Ok(())
}

fn virtual_raw(track: &BuiltTrack, absolute: u32) -> Result<[u8; SECTOR], DiscError> {
    if track.data {
        coding::virtual_data(absolute, track.mode2)
    } else {
        Ok(coding::virtual_audio())
    }
}

fn confirm_identity(file: &Prepared) -> Result<(), DiscError> {
    let (len, dev, ino) = descriptor_identity(file)?;
    if len != file.len || dev != file.dev || ino != file.ino {
        return Err(changed(
            &file.resolved,
            "member identity changed before read",
        ));
    }
    Ok(())
}

fn source_now(file: &Prepared, hash: [u8; 32]) -> Result<SourceStamp, DiscError> {
    let (len, dev, ino) = descriptor_identity(file)?;
    Ok(SourceStamp {
        len,
        dev,
        ino,
        hash,
    })
}

fn descriptor_identity(file: &Prepared) -> Result<(u64, u64, u64), DiscError> {
    let meta = file
        .file
        .metadata()
        .map_err(|error| io_at(&file.resolved, &error))?;
    let (dev, ino) = source::device_inode(&meta);
    Ok((meta.len(), dev, ino))
}

pub(super) fn manifest_without_members(built: &BuiltDisc, toc: &CdToc) -> DiscManifest {
    manifest(built, toc, &[], Vec::new(), &Anomalies::default())
}

fn manifest(
    built: &BuiltDisc,
    toc: &CdToc,
    prepared: &[Prepared],
    texts: Vec<TextRecord>,
    anomalies: &Anomalies,
) -> DiscManifest {
    DiscManifest {
        lead_out: built.lead_out,
        tracks: built.tracks.iter().map(BuiltTrack::to_manifest).collect(),
        layout: toc.layout().expect("imported disc layout").clone(),
        session_diagnostic: built.session_diagnostic,
        jaguar_cd_sha1: built.jaguar_cd_sha1,
        sidecar: None,
        provenance: Provenance {
            schema: if built.sessions.is_empty() {
                CANON_SCHEMA
            } else {
                super::model::SESSION_SCHEMA
            },
            subcode_policy: SUBCODE_POLICY,
            pcm_policy: PCM_POLICY,
            trim_policy: TRIM_POLICY,
            decoder: DECODER,
            decoder_features: DECODER_FEATURES,
            decoder_options: DECODER_OPTIONS,
            math: NORMALIZER_MATH,
            compiler: env!("TOP_CONTENT_RUSTC"),
            files: prepared.iter().map(file_record).collect(),
            source_status: "",
            warnings: prepared
                .iter()
                .filter(|file| file.declared == FileKind::Binary && file.probed == "WAVE")
                .map(|file| {
                    format!(
                        "{}: member declared BINARY looks like WAVE; imported raw as declared",
                        file.token
                    )
                })
                .chain(built.layout_notes.iter().cloned())
                .collect(),
            texts,
            anomalies: anomalies.kept.clone(),
            anomaly_count: anomalies.count,
            target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        },
    }
}

fn file_record(file: &Prepared) -> FileRecord {
    FileRecord {
        cue_path: file.token.clone(),
        declared: file.declared.as_str().to_string(),
        probed: file.probed.clone(),
        sha256: file.hash,
        frames: file.frames,
        sample_pairs: file.audio.as_ref().map_or(0, |audio| audio.resampled),
        channels: file.channels,
        rate: file.rate,
        audio: file.audio,
    }
}

#[derive(Clone, Default)]
pub(super) struct Anomalies {
    kept: Vec<String>,
    count: u32,
}

impl Anomalies {
    fn push(&mut self, note: String) {
        if self.kept.len() < ANOMALY_CAP {
            self.kept.push(note);
        }
        self.count = self.count.saturating_add(1);
    }
}

fn allocate(sectors: &mut Vec<CdSector>, lead_out: u32) -> Result<(), DiscError> {
    let count = usize::try_from(lead_out).map_err(|_| overflow("sector count"))?;
    let additional = count
        .checked_sub(sectors.len())
        .ok_or_else(|| overflow("sector allocation"))?;
    sectors.try_reserve_exact(additional).map_err(|_| {
        DiscError::new(
            ErrorKind::AllocationFailed,
            "allocation failed during sectors",
        )
    })?;
    sectors.resize(
        count,
        CdSector {
            raw: [0; SECTOR],
            subcode: [0; 96],
        },
    );
    Ok(())
}

fn probed_binary(tracks: &[CueTrack]) -> String {
    let Some(first) = tracks.first() else {
        return "BINARY".to_string();
    };
    if tracks.iter().all(|track| track.kind == first.kind) {
        format!("BINARY {}", kind_name(first.kind))
    } else {
        "BINARY mixed 2352".to_string()
    }
}

fn kind_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Audio => "AUDIO",
        TrackKind::Mode1Cooked => "MODE1/2048",
        TrackKind::Mode1Raw => "MODE1/2352",
        TrackKind::Mode2Raw => "MODE2/2352",
    }
}

fn put(sectors: &mut [CdSector], absolute: u32, raw: &[u8; SECTOR]) -> Result<(), DiscError> {
    let index = usize::try_from(absolute).map_err(|_| overflow("sector index"))?;
    let sector = sectors.get_mut(index).ok_or_else(|| {
        DiscError::new(
            ErrorKind::InvalidTimeline,
            format!("absolute {absolute} is outside the allocated timeline"),
        )
    })?;
    sector.raw = *raw;
    Ok(())
}

fn sector_width() -> Result<u32, DiscError> {
    u32::try_from(SECTOR).map_err(|_| overflow("sector width"))
}

fn payload_width() -> Result<u32, DiscError> {
    u32::try_from(PAYLOAD).map_err(|_| overflow("payload width"))
}

fn abs_stored(track: &BuiltTrack, offset: u32) -> Result<u32, DiscError> {
    checked(track.start, track.pregap).and_then(|base| checked(base, offset))
}

fn checked(left: u32, right: u32) -> Result<u32, DiscError> {
    left.checked_add(right).ok_or_else(|| overflow("timeline"))
}

pub(super) fn ensure_running(options: &ImportOptions<'_>) -> Result<(), DiscError> {
    if options.is_cancelled() {
        Err(DiscError::new(ErrorKind::Cancelled, "import cancelled"))
    } else {
        Ok(())
    }
}

fn misaligned(cue: &Path, line: u32, token: &str, len: u64, width: u32) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!(
            "{}:{line}: FILE {token} byte {len}: BINARY length is not a multiple of {width}",
            cue.display()
        ),
    )
}

fn reopened(cue: &Path, line: u32, token: &str, previous: &str) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!("{}:{line}: FILE {token}: reopens {previous}", cue.display()),
    )
}

fn gap(cue: &Path, plan: &FilePlan<'_>, track: u8, frame: u32) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!(
            "{}:{}: FILE {} frame {frame}: track {track:02} does not cover the member",
            cue.display(),
            plan.line,
            plan.token
        ),
    )
}

fn changed(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::SourceChanged,
        format!("{}: {detail}", path.display()),
    )
}

fn overflow(stage: &str) -> DiscError {
    DiscError::new(
        ErrorKind::ArithmeticOverflow,
        format!("overflow during {stage}"),
    )
}

pub(super) fn io_at(path: &Path, error: &std::io::Error) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{}: read member: {error}", path.display()),
    )
}

#[path = "import_stream.rs"]
mod streaming;
pub(crate) use streaming::GdSectors;
pub(super) use streaming::{CachedIdentity, read_identity_cache, write_identity_cache};
pub use streaming::{DiscFileProbe, StreamOptions, probe_disc, probe_disc_file, stream_disc};
