// SPDX-License-Identifier: MPL-2.0
//! Host manifest and guest-visible disc identity: synthesized subcode
//! (`pq-position-v1`), the canonical fingerprint (`disc-canon-v1`), and the
//! fail-closed determinism rules that bind them into machine identity.
//!
//! # Used in
//!
//! Every imported disc (resident or streaming, CUE/ISO/CHD): the core
//! sees the timeline and sectors this manifest describes, and savestate /
//! replay / netplay identity binds the complete canonical fingerprint —
//! never source paths, codec names or encoded source hashes alone.
//!
//! # Overview
//!
//! Guest-visible identity is the canonical fingerprint, not these paths or
//! codec names. Stored/virtual origin, container codec, source path,
//! titles, source hashes and tool versions are provenance outside the hash:
//! equivalent WAV/FLAC or raw/cooked inputs share identity only if all
//! canonical fields and bytes agree. If provenance ever changes
//! guest-visible behaviour, the canonical schema must be extended before
//! implementation. States hold transport/cursors, held sample, fader and
//! filter state, packet/DMA and clock continuations — never codec objects
//! or the soundtrack itself.
//!
//! A disc with applied SBI/LSD records uses the sidecar identity domain
//! defined in `sidecar.rs`. Its frame hashes include the final packed
//! subcode, and its manifest publishes the sidecar's absolute frame list.
//!
//! # Behaviour and quirks
//!
//! ## Synthesized subcode `pq-position-v1`
//!
//! For every resident sector produce exactly 96 packed symbols (sync symbols are
//! not part of `CdSector.subcode`). Use H3's format: bit 7 P, bit 6 Q, bits 5..0
//! R–W. R–W are zero with `synthesized/missing` provenance, not recovered CD+G.
//! P is 1 for a virtual pregap, for stored INDEX 00, and for POSTGAP. P is 0 for
//! program sectors (INDEX 01 and later), including the zero pairs that pad a final
//! partial audio sector. There is no end-of-file pause inserted between tracks
//! sharing a FILE. Stored INDEX 00 may contain sound; retain it and keep P at 1.
//!
//! Construct 12 Q bytes: CONTROL/ADR (ADR=1), BCD track, BCD current index, relative
//! minute/second/frame, zero separator, absolute minute/second/frame, then CRC high
//! and low. CONTROL bits: PRE=1, DCP=2, data=4, four-channel=0. INDEX 00 counts down
//! as INDEX01-a; indices >=01 use a-INDEX01 (do not reset at INDEX 02). Absolute
//! MSF is a, with no second bias. For a virtual pregap before stored INDEX 00,
//! use the upcoming track/index 00 and the same countdown. POSTGAP retains the
//! preceding track's last index and continuing relative time, while P is one.
//! CRC is the CRC-16 of ECMA-130: polynomial 0x1021, initial zero, MSB first over
//! the first 10 bytes, then bitwise complement, transmitted high byte first. Pack
//! Q bits MSB first through the 96 symbols. Example Q header at track 2 AUDIO INDEX 01 a=1300 is
//! `01 02 01 00 00 00 00 00 17 25` before CRC (all time fields BCD).
//!
//! These are synthesized position fields for this subset, not a measured gate
//! publication law. Lead-in TOC Q, supplied subchannels, error/erasure flags,
//! CD+G and Q ADR 2/3 are outside v1. Keep absence explicit. Do not invent good
//! physical error evidence. U-0213 still governs sync-slot/IRQ6 timing.
//!
//!
//! ## Canonical fingerprint `disc-canon-v1`
//!
//! Hash actual guest-visible content with SHA-256 over this exact byte stream;
//! integers are unsigned little-endian, no struct padding or platform `usize`:
//!
//! 1. ASCII `TOP-CD-CANON` followed by one NUL; u32 schema=1; u32 first absolute
//!    frame (0); u32 exclusive lead-out; u32 track count.
//! 2. Tracks in number order: u8 track number; u8 CONTROL, where CONTROL is the
//!    PRE/DCP/data value in `0..7` (PRE=1, DCP=2, data=4), not the Q-channel
//!    CONTROL/ADR byte; u32 absolute start, the timeline track start (the first
//!    sector of that track, including a virtual pregap, so `a=0` for track 1);
//!    u32 INDEX01; u32 index count. For each represented index in number order:
//!    u8 index number, u32 absolute position. Include a synthesized INDEX 00 for
//!    the initial 150-sector gap and for any virtual pregap when the CUE has no
//!    explicit INDEX 00. An explicit INDEX 00 stays at the stored-gap start, which
//!    remains after a virtual PREGAP rather than moving to the virtual-pregap start.
//! 3. u32 sector count (=lead-out-first). For each sector in absolute order:
//!    u8 sector kind (0=audio, 1=Mode 1), 2352 raw/PCM bytes, 96 packed symbols.
//!
//! Gaps, control flags, later indices, padding and lead-out therefore affect
//! identity. Stored/virtual origin, container codec, source path, title, source
//! hash and tool versions are provenance outside this hash: equivalent WAV/FLAC
//! or raw/cooked inputs can share identity only if all canonical fields/bytes
//! agree. Keep a versioned provenance record containing encoded SHA-256, declared/
//! probed formats, extents, gap origins, all conversion-policy versions, effective
//! trim/counts, decoder/compiler/target/options/math versions and anomalies.
//! No normalized source names enter guest state. If provenance ever changes
//! guest-visible behavior, extend the canonical schema before implementation.
//!
//! `CdToc::with_sectors` currently hashes only sector/subcode bytes. That digest
//! alone is insufficient for this contract; C1/C2 adapt the mounted descriptor
//! and state boundary to bind the complete fingerprint, not just reuse its name.
//!
//!
//! ## Determinism and acceptance
//!
//! State/replay/netplay identity binds the complete canonical disc, cartridge and
//! patch identity, actual regional BIOS hash, MD firmware, board/model/region,
//! clock phases/ratios and hypothesis profile. Validate before mutating live state.
//! One bit of decoded PCM/layout/subcode difference fails closed; matching encoded
//! MP3 hashes are insufficient. No lossy-audio exemption or digest tolerance.
//! States hold transport/cursors, held sample, fader/filter, packet/DMA and clock
//! continuations, never codec objects or the soundtrack itself.
//!
//! **MP3 cross-platform normalization is unqualified** until a full x86-64/ARM64
//! byte-equality run covers pinned scalar builds, OS/math/compiler settings,
//! tagged/untagged CBR/VBR, mono/stereo, alternate rates, truncation and invalid tags.
//! Local playback is permitted with the label and fail-closed identity. A shared
//! canonical artifact can preserve identity but cannot qualify the MP3 decoder.
//! Rerun after dependency/math/normalizer changes, including same-ISA OS changes.
//!
//! C1/C2 acceptance uses authored generators, not copied media: independently
//! calculate the worked timelines, asymmetric endian/channel patterns, cooked/raw
//! equivalence, Q countdown/CRC, final extents, packet-split invariant FIR counts,
//! WAV/FLAC equality where lossless, exact MP3 pinned expectations, cap boundaries,
//! allocation failure/cancellation and pre-mutation identity rejection. Fixture
//! reader agreement alone is insufficient. No implementation or parity tests were
//! performed by this documentation task.
//!
//!
//! C2 qualification and the resolved dependency/feature/license audit are recorded
//! in `crates/top-content/src/disc/decode.rs`. No hardware claim
//! is added by this implementation. The ordinary C1 cancellation points remain;
//! compressed import additionally checks packet boundaries, every 64 validated
//! MPEG frames and the sector-placement stride. No GUI is required for qualification.
//!
//! ## Session-aware media (S-JAG-MEDIA, #566)
//!
//! Used by the host importers, the shared disc-family resolver and the core
//! media provider. There is no register map here. The Jaguar CD unit consumes
//! this timeline. Its mechanism, serial routing and firmware belong to
//! [S-JAG-CD #562](https://github.com/Tower-of-Power/topemu/issues/562).
//! At baseline [J1], the CUE parser rejects session directives, the CHD
//! reader uses `CHTR`/`CHT2` and skips `CHSE`, and both `DiscManifest` and
//! `CdMedia` expose a track list with one exclusive lead-out.
//!
//! 1. **Timeline (project policy, [J1], [J2]).** Use one checked absolute
//!    address space at 75 frames/s, with `absolute = signed LBA + 150`. Apply
//!    the bias once at the import boundary. Keep negative source LBAs within
//!    that representable range (the World Tour Racing disc page starts at
//!    -1). Represent 1–99 nonempty closed sessions and at most 99 tracks total,
//!    with consecutive one-based session and track numbers in disc order.
//!    Atari's mastering example has three sessions (official, [J2], whose
//!    numbering starts at zero). Each session owns a contiguous track range,
//!    a start at its first track extent, and an exclusive program-area end
//!    (its lead-out address). The final session's lead-out is the disc's
//!    exclusive end. The interval from each earlier lead-out to the next
//!    session's track extent is an inter-session gap with no track or index.
//!    This interval can include lead-out and lead-in. A known first-track
//!    pregap belongs to the new track and is counted once, outside that gap.
//!
//!    Use half-open, ordered, nonoverlapping extents. A track has its own
//!    INDEX 01 start, index extents with increasing numbers and addresses,
//!    and separate pregap, program and postgap extents. Within program, each
//!    index ends at the next index or program end. A stored INDEX 00 ends at
//!    INDEX 01 and keeps its file offset, even with an earlier virtual gap.
//!    Bound indices to 00–99, absolute lead-out below 450,000 frames for
//!    this profile, and keep the importers' source and allocation limits.
//!    Check address arithmetic, file/hunk ranges and counts before exposing
//!    the media. Reject empty programs, conflicting or missing boundaries,
//!    out-of-range extents and overflow.
//!
//! 2. **Read contract (project policy, [J1], [J2], [J3]).** Query session
//!    and track/index extents without reading sectors. Independently expose
//!    stored, synthesized and unavailable regions. A stored audio-typed
//!    sector can carry Jaguar data (official, [J2]). Its raw view returns
//!    2,352 exact main-channel bytes in the equivalent raw BIN layout,
//!    undoing only a declared reversible container packing transform (the
//!    CHD audio pair swap in [J1]). Apply Jaguar word order at the consumer
//!    boundary. Keep the existing PCM view for playback. Resampling, PCM
//!    conversion, de-emphasis and padding of partial PCM frames cannot
//!    supply exact Jaguar raw bytes. Preserve stored INDEX 00 bytes and
//!    keep subcode and its provenance separate from the main channel.
//!    The media layer supplies the inter-session gap and declared virtual
//!    audio gaps as synthesized zero main bytes with explicit provenance.
//!    There is no inferred track position Q in the inter-session gap.
//!    Mark missing physical data as unavailable as evidence, including
//!    where zeros are supplied for normalized reads. Reads outside the
//!    admitted timeline or source failures report a fault.
//!
//! 3. **Input markers (project policy, [J1], [J4], [J5]).** A CUE
//!    `REM SESSION n` opens a session at the next TRACK, including when a
//!    FILE intervenes. Session 1 may be implicit. INDEX offsets stay
//!    FILE-relative. A CHD `CHSE` payload `SESSION:n` has the same effect
//!    on the next `CHT2`/`CHTR` in original metadata-chain order. CHSE
//!    ordinals alone cannot locate a track boundary (format source [J4],
//!    independently checked against the reader in [J5]). Reject malformed,
//!    repeated, skipped, empty or trailing session declarations. Keep
//!    `CHT2` storage rules ([J1], [J4]): `V` in PGTYPE indicates a stored
//!    pregap included in FRAMES. Virtual pregap and POSTGAP occupy timeline
//!    time. Four-frame alignment padding is container storage only.
//!
//!    These markers give membership. Use checked absolute extents supplied
//!    by the input format or a bound layout record to place the sessions.
//!    If the layout describes a combined transition and first-track
//!    pregap, split it at the explicit first-track extent before mapping
//!    INDEX 01. If only membership is known, report unresolved session
//!    geometry. A large PREGAP or a fixed 11,400-frame insertion cannot
//!    establish the boundary. The reference uses the latter heuristic
//!    (single-source, [J5]). `TopEmu` requires explicit geometry for exact
//!    media identity, including for CHSE-tagged CHDs with no gap addresses.
//!    Keep legacy unmarked media readable through the existing single-session
//!    paths. For an explicitly requested Jaguar game whose CHD is suspected
//!    flattened, surface the missing-layout diagnostic when restoration fails.
//!
//! 4. **Flattened CHD restoration (project policy, [J3]).** `TopEmu` ships
//!    a versioned, reviewed metadata-only layout catalogue in its own schema.
//!    A row identifies the pressing and contains track order, raw byte counts
//!    and ordered track SHA-1 values (pinned Redump DAT revision), membership
//!    and file-relative indices (identified Redump CUE revision or digest),
//!    and signed absolute session bounds, per-session lead-out and the
//!    placement of the first track/pregap (Redump disc page ID, URL, capture
//!    date and confidence). Record conflicts and separately noted missing
//!    regions. Require reviewed redistribution provenance under
//!    `docs/process/CLEAN-ROOM.md`; where a field cannot be shipped, allow a
//!    locally generated record with the same validation requirements.
//!    Keep all media and verbatim source files out of the catalogue.
//!
//!    Use track count and lengths to shortlist. Compute every track hash
//!    over the decoded Redump equivalent BIN bytes, in track order and file
//!    byte order, including any stored pregap assigned to that BIN. Exclude
//!    hunk/alignment padding, subcode and synthesized sectors. Validate the
//!    complete ordered (length, hash) tuple and require exactly one matching
//!    row with complete, internally coherent, unambiguous geometry. Apply
//!    this check also to catalogue-assisted CUE and tagged CHD layouts.
//!    A name, CHD header hash or track-length match alone is insufficient.
//!    Report missing, ambiguous or contradictory evidence and withhold the
//!    restored timeline. Malformed explicit session metadata remains an
//!    import error even with a catalogue hit.
//!
//!    P0 checked CHD headers and metadata only (single-source audit, [J3]).
//!    All 24 inspected CHDs have only `CHT2` and no `CHSE`. Candidate
//!    assignments rely on names and layout lengths. Track hashes from the
//!    DAT were never compared to disc contents. File-relative CUE indices
//!    and the DAT cannot establish absolute addresses. For example, the
//!    Battle Morph disc page gives session 1 through LBA 4123 inclusive
//!    (lead-out 4124) and session 2 from 15524. The 11,400-frame difference
//!    is to the published session-2 start. Derive a separate gap extent
//!    only after locating any first-track pregap. Frog Feast and Robinson's
//!    Requiem have conflicting session-2 timing (U-2868); even a verified
//!    track match leaves these catalogue rows unresolved.
//!
//! 5. **Identity and LLE qualification (project policy, [J1], [J3], [J5]).**
//!    Scan and open use the same validated resolver, absolute timeline and
//!    canonical fingerprint. Cache verified results only against verified
//!    source content plus layout/interpretation version. Session boundaries,
//!    intermediate lead-outs, index and gap extents, availability where
//!    guest-visible, raw bytes and guest-visible subcode bind the new
//!    fingerprint. Preserve the existing single-session `disc-canon-v1`
//!    contract. Use an append-only identity version for the new semantics.
//!    Container, catalogue and hash-match provenance is diagnostic.
//!
//!    `disc-canon-v2` uses the v1 prefix and track/index records with schema
//!    number 2. Before the sector count append the u32 session count and,
//!    for each session, u8 first and last track followed by u32 start and
//!    lead-out. Then for each track append u32 stored start, program end,
//!    raw program end and track end, followed by u8 raw availability for
//!    virtual and stored pregaps (1 exact, 2 synthesized, 3 unavailable).
//!    All addresses are absolute and integers little-endian. Frame hashing
//!    uses the existing kind, main-channel and packed-subcode encoding.
//!    Frames outside tracks have audio kind and zero main and subcode bytes.
//!    The importer bypasses the legacy identity cache for restored layouts.
//!    `SessionCatalogue` v1 is loaded as bounded JSON through `ImportOptions`.
//!    #723 supplies the reviewed catalogue records.
//!
//!    Restoring geometry and qualifying an unmodified BIOS boot are separate
//!    acceptance checks. The audit reports separate 150-sector pregap dumps
//!    for Baldies, Highlander, Hover Strike, Iron Soldier 2 and Primal Rage.
//!    Their exact placement is unconfirmed. Both World Tour Racing pressings
//!    have separate lead-in notes. `BrainDead 13` has an unverified first-track
//!    pregap. The 24 CHDs omit stored first-track pregaps for both sessions.
//!    Absence of extra notes for the Battle Morph (USA) and Myst (USA)
//!    pressings selected for the demo
//!    does not establish silence. The reference warns of possible BIOS
//!    failures with missing pregaps (single-source, [J5]). Do not reconstruct
//!    missing bytes from a marker or a hash. Qualify those exact pressings
//!    from [J3] with the unmodified firmware. If required bytes are absent,
//!    qualify an input that actually supplies them, such as a verified CDI
//!    or another pregap-preserving format. A CDI extension alone proves
//!    neither completeness nor correct track offsets.
//!
//! ### Session-media known unknowns
//!
//! - U-2868 (unknown, [J3]) — Frog Feast and Robinson's Requiem have a
//!   1,125-frame discrepancy between the published ranges and transition
//!   notes. Settle with a full TOC and INDEX 00/01 sub-Q capture from each
//!   exact pressing.
//! - U-2869 (unknown, [J3], [J5]) — Which omitted pregap/lead-in bytes the
//!   exact pressings need for LLE. Settle with complete captures that place
//!   the separately reported regions and compare unmodified BIOS boots and
//!   read traces against the verified restored dumps on the same pressings.
//! - U-2870 (unknown, [J4], [J5]) — Which writer variants, if any, encode
//!   reconstructible session gap geometry in CHD track fields. Settle with
//!   known-layout multi-session authoring fixtures and source/CHD readback
//!   comparisons for each writer revision. Until then require an explicit
//!   address source when CHSE supplies membership alone.
//!
//! ### Session-media references
//!
//! - [J1] `TopEmu` baseline `4690edb6`, `disc/cue.rs:779–789,831–835`,
//!   `disc/chd.rs:405–439,463–504,788–802`, `disc/model.rs:299–307`
//!   (all under `crates/top-content/src/`), and
//!   `crates/top-core/src/mcd/cdd.rs:418–438`.
//! - [J2] Atari Corp., Jaguar CD-ROM developer manual (1995 scanned edition,
//!   no revision shown in the public transcription), §§1 and 6.
//!   [Atari Jaguar Developer Reference, Disc & Data Format](https://asterick.github.io/jag-docs/cdrom/data-format.html).
//! - [J3] [P0 Jaguar CD media audit, 2026-12-21](https://github.com/Tower-of-Power/topemu/issues/533#issuecomment-7927308833).
//!   Redump DAT 2026-10-23, cues and disc pages consulted 2026-12-21.
//!   [Battle Morph](https://redump.info/disc/64385),
//!   [Frog Feast](https://redump.info/disc/80847),
//!   [Robinson's Requiem](https://redump.info/disc/80810),
//!   [World Tour Racing](https://redump.info/disc/101389).
//! - [J4] [MAME chdman #15886](https://github.com/mamedev/mame/pull/15886),
//!   `b93961fd52fef099b77747c1f56176eca348d1dd`,
//!   `src/lib/util/chd.cpp:40`, `src/lib/util/cdrom.cpp:265–302,981–998,1085–1129,2423–2455`.
//! - [J5] Virtual Jaguar libretro v3.16.0, `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//!   [`src/cd/cdintf.c:355–423,587–609,638–675,990–1020`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/cd/cdintf.c).
//!
//! [J1]: https://github.com/Tower-of-Power/topemu/tree/4690edb6/crates/top-content/src/disc
//! [J2]: https://asterick.github.io/jag-docs/cdrom/data-format.html
//! [J3]: https://github.com/Tower-of-Power/topemu/issues/533#issuecomment-7927308833
//! [J4]: https://github.com/mamedev/mame/pull/15886
//! [J5]: https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/cd/cdintf.c
//!
//! # Known unknowns
//!
//! - U-0213 — gate publication timing (sync slot, IRQ6) for the synthesized symbols (`top_mcd::cdd`).
//!
//! # References
//!
//! 1. **H1-H3** — 2352-byte audio sectors (588 pairs, 75/s), Mode 1 sync/header/2048/EDC/ECC, and P-W/Q packing: ECMA-130 recording format and the drive contract in `crates/top-mcd/src/cdd.rs`; `official` for formats, gate publication timing U-0213 `unknown`.
//! 2. **CRC** — ECMA-130 CRC-16 (polynomial `0x1021`, initial zero, MSB first, transmitted complemented high byte first), as stated in the subcode note.

use std::sync::Arc;

use top_core::{CdIndex, CdLayout, CdRawStatus, CdSession, CdToc, CdTrack, CdTrackExtent};

use super::{DiscError, ErrorKind, SessionDiagnostic};

/// `disc-canon-v1`.
pub const CANON_SCHEMA: &str = "disc-canon-v1";
/// Canonical identity for hash-bound session layouts.
pub const SESSION_SCHEMA: &str = "disc-canon-v2";
/// `pq-position-v1`.
pub const SUBCODE_POLICY: &str = "pq-position-v1";
/// `pcm-triangle-v1`. Integer FIR, with a 44100 Hz bypass.
pub const PCM_POLICY: &str = "pcm-triangle-v1";
/// `mp3-gapless-v1`. Symphonia's default gapless output, applied once.
pub const TRIM_POLICY: &str = "mp3-gapless-v1";
/// `vorbis-granule-v1`. Ogg granule positions alone decide the track length.
pub const VORBIS_TRIM_POLICY: &str = "vorbis-granule-v1";
/// Pinned decoder. Scalar features only.
pub const DECODER: &str = "symphonia 0.6.1";
/// Resolved feature set. `opt-simd` stays off.
pub const DECODER_FEATURES: &str = "wav,pcm,flac,mp3,vorbis; default-features=false; opt-simd=off";
/// `AudioDecoderOptions` actually used. `FormatOptions` has no gapless switch in 0.6.1.
pub const DECODER_OPTIONS: &str =
    "gapless=default(true); FLAC verify=true; MP3 verify=false; Vorbis trim=vorbis-granule-v1";
/// Normalizer arithmetic and pinned decoder math closure (host float unqualified).
pub const NORMALIZER_MATH: &str = "normalizer=i128/no-libm; decoder=scalar-f32/std; num-complex=0.4.6; num-traits=0.2.19; workspace-libm=0.2.16";

/// One represented index on the absolute timeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexPoint {
    /// Index number, 0–99.
    pub number: u8,
    /// Absolute frame of that index.
    pub absolute: u32,
}

/// One track after gap resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestTrack {
    /// Track number, 1–99.
    pub number: u8,
    /// PRE=1, DCP=2, data=4. Not the Q-channel control byte.
    pub control: u8,
    /// Mode 1, rather than audio.
    pub data: bool,
    /// Timeline start, including a virtual pregap.
    pub start: u32,
    /// Absolute frame of INDEX 01.
    pub index_one: u32,
    /// Represented indices. INDEX 00 is included when the CUE stores it, or
    /// when a virtual pregap is synthesized. A later gapless track has none.
    pub indices: Vec<IndexPoint>,
    /// Virtual pregap length in sectors.
    pub pregap: u32,
    /// Stored INDEX 00 length in sectors.
    pub stored_gap: u32,
    /// Sectors from INDEX 01 through the stored extent.
    pub program: u32,
    /// Virtual postgap length in sectors.
    pub postgap: u32,
}

/// How the trim policy of its format treated one member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrimRecord {
    /// PCM or FLAC. Nothing was removed.
    NotApplicable,
    /// MP3 with no recognized Xing/Info + LAME trim. Every emitted sample is kept.
    Untrimmed,
    /// MP3 whose recognized delay and padding were applied by the decoder once.
    Applied,
    /// Ogg Vorbis cut to its granule positions by [`VORBIS_TRIM_POLICY`].
    Granule,
}

impl TrimRecord {
    /// Whether the samples came from the MP3 decoder, whose output is not yet
    /// proven identical on every host.
    #[must_use]
    pub const fn is_mp3(self) -> bool {
        matches!(self, Self::Untrimmed | Self::Applied)
    }

    /// Stable provenance label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotApplicable => "n/a",
            Self::Untrimmed => "untrimmed",
            Self::Applied => "applied",
            Self::Granule => VORBIS_TRIM_POLICY,
        }
    }
}

/// Sample accounting for one audio member. Absent for BINARY.
///
/// Effective leading and trailing removals include decoder compensation.
/// They are not the two raw LAME tag fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioCounts {
    /// Frames the decoder emitted before trim, or the PCM chunk's sample count.
    pub decoded: u64,
    /// Leading frames removed by the trim policy.
    pub leading_removed: u64,
    /// Trailing frames removed by the trim policy.
    pub trailing_removed: u64,
    /// Frames retained after trim. `N` in the length formula.
    pub retained: u64,
    /// Normalized pairs. `M = ceil(N * 44100 / R)`.
    pub resampled: u64,
    /// Zero pairs added to the final sector. `F * 588 - M`.
    pub padded: u64,
    /// Which trim rule produced the retained count.
    pub trim: TrimRecord,
}

/// One member that contributed bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileRecord {
    /// Path token from the CUE, not a canonical host path.
    pub cue_path: String,
    /// FILE type token.
    pub declared: String,
    /// What the bytes actually were.
    pub probed: String,
    /// SHA-256 of the bytes consumed.
    pub sha256: [u8; 32],
    /// Normalized CD frames contributed by the member.
    pub frames: u32,
    /// Normalized sample pairs `M`. Zero for BINARY.
    pub sample_pairs: u64,
    /// 1 or 2 for audio, otherwise 0.
    pub channels: u16,
    /// Source rate in Hz. Zero for BINARY.
    pub rate: u32,
    /// Trim and length counts. `None` for BINARY.
    pub audio: Option<AudioCounts>,
}

/// A preserved CUE text tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextRecord {
    /// `None` is global. Otherwise the track number.
    pub track: Option<u8>,
    /// Keyword as written, uppercased.
    pub tag: String,
    /// Bounded text. Loop points are stored and never applied.
    pub value: String,
}

/// Versioned provenance. It is outside `disc-canon-v1`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Provenance {
    /// [`CANON_SCHEMA`].
    pub schema: &'static str,
    /// [`SUBCODE_POLICY`].
    pub subcode_policy: &'static str,
    /// [`PCM_POLICY`].
    pub pcm_policy: &'static str,
    /// [`TRIM_POLICY`].
    pub trim_policy: &'static str,
    /// [`DECODER`].
    pub decoder: &'static str,
    /// [`DECODER_FEATURES`].
    pub decoder_features: &'static str,
    /// [`DECODER_OPTIONS`].
    pub decoder_options: &'static str,
    /// [`NORMALIZER_MATH`].
    pub math: &'static str,
    /// `rustc --version` captured for this build.
    pub compiler: &'static str,
    /// Members in FILE order.
    pub files: Vec<FileRecord>,
    /// Host verification policy shown with the mounted disc, outside identity.
    /// Empty for fully resident imports.
    pub source_status: &'static str,
    /// Import warnings; declarations were honored without reinterpreting bytes.
    pub warnings: Vec<String>,
    /// Global then per-track tags.
    pub texts: Vec<TextRecord>,
    /// Header mismatches kept verbatim in the raw sector. Payloads are omitted.
    pub anomalies: Vec<String>,
    /// Further header mismatches past the stored sample.
    pub anomaly_count: u32,
    /// `arch-os` of this build. Not a cross-platform qualification.
    pub target: String,
}

/// Normalized disc description the host keeps beside [`top_core::CdToc`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscManifest {
    /// Exclusive lead-out, absolute frames.
    pub lead_out: u32,
    /// Tracks in number order.
    pub tracks: Vec<ManifestTrack>,
    /// Absolute session, track, and index extents used by the core.
    pub layout: Arc<CdLayout>,
    /// Geometry evidence when a flattened CHD could not be restored.
    pub session_diagnostic: SessionDiagnostic,
    /// Exact Redump pressing identity when a session layout matched.
    pub jaguar_cd_sha1: Option<[u8; 20]>,
    /// Applied Q-channel corrections and their absolute frame addresses.
    /// The separate sector evidence still describes the original container.
    pub sidecar: Option<Arc<top_disc::subchannel::Sidecar>>,
    /// Import record outside the canonical hash.
    pub provenance: Provenance,
}

/// Internal track plan. The public manifest is a projection of this.
#[derive(Clone, Debug)]
pub(crate) struct BuiltTrack {
    pub number: u8,
    pub control: u8,
    pub data: bool,
    /// A data track of Mode 2 sectors. Sets the mode of its virtual gaps and
    /// the codes its stored sectors are checked against.
    pub mode2: bool,
    pub start: u32,
    pub index_one: u32,
    pub indices: Vec<IndexPoint>,
    pub pregap: u32,
    pub declared_pregap: Option<u32>,
    pub virtual_status: CdRawStatus,
    pub stored_gap: u32,
    pub program: u32,
    pub postgap: u32,
    pub file_index: usize,
    /// File frame of the first stored sector.
    pub stored_frame: u32,
}

impl BuiltTrack {
    pub(crate) fn sectors(&self) -> u32 {
        self.pregap + self.stored_gap + self.program + self.postgap
    }

    pub(crate) fn binary_raw(&self, length: u64, width: u32) -> (bool, u32) {
        if width != 2352 {
            return (false, 0);
        }
        let complete = u32::try_from(length / 2352).unwrap_or(u32::MAX);
        let program = self.stored_frame + self.stored_gap;
        (
            complete >= program,
            complete.saturating_sub(program).min(self.program),
        )
    }

    pub(crate) fn to_manifest(&self) -> ManifestTrack {
        ManifestTrack {
            number: self.number,
            control: self.control,
            data: self.data,
            start: self.start,
            index_one: self.index_one,
            indices: self.indices.clone(),
            pregap: self.pregap,
            stored_gap: self.stored_gap,
            program: self.program,
            postgap: self.postgap,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BuiltDisc {
    pub tracks: Vec<BuiltTrack>,
    pub lead_out: u32,
    pub markers: Option<Vec<u8>>,
    pub sessions: Vec<CdSession>,
    pub density: Option<top_disc::DensityMap>,
    pub session_diagnostic: SessionDiagnostic,
    pub layout_notes: Vec<String>,
    pub jaguar_cd_sha1: Option<[u8; 20]>,
}

impl BuiltDisc {
    pub(crate) fn track_at(&self, absolute: u32) -> Option<&BuiltTrack> {
        let index = self.tracks.partition_point(|track| track.start <= absolute);
        self.tracks
            .get(index.checked_sub(1)?)
            .filter(|track| absolute < track.start + track.sectors())
    }

    pub(crate) fn gap_at(&self, absolute: u32) -> bool {
        !self.sessions.is_empty() && absolute < self.lead_out && self.track_at(absolute).is_none()
    }

    pub(crate) fn toc(&self, raw: impl Fn(&BuiltTrack) -> (bool, u32)) -> Result<CdToc, DiscError> {
        let sessions = if self.sessions.is_empty() {
            vec![CdSession {
                first_track: 1,
                last_track: self.tracks.last().map_or(0, |track| track.number),
                start: 0,
                lead_out: self.lead_out,
            }]
        } else {
            self.sessions.clone()
        };
        let status = |raw| {
            if raw {
                CdRawStatus::Stored
            } else {
                CdRawStatus::Unavailable
            }
        };
        let tracks = self
            .tracks
            .iter()
            .map(|track| {
                let (pregap_raw, raw_frames) = raw(track);
                CdTrackExtent {
                    start: track.start,
                    stored_start: track.start + track.pregap,
                    index_one: track.index_one,
                    program_end: track.index_one + track.program,
                    raw_program_end: track.index_one + raw_frames,
                    end: track.start + track.sectors(),
                    indices: track
                        .indices
                        .iter()
                        .map(|point| CdIndex {
                            number: point.number,
                            absolute: point.absolute,
                        })
                        .collect(),
                    stored_pregap: if self.density.is_some() && track.stored_gap == 0 {
                        CdRawStatus::Synthesized
                    } else {
                        status(track.stored_gap != 0 && pregap_raw)
                    },
                    virtual_pregap: track.virtual_status,
                }
            })
            .collect();
        let sessions = sessions.into_boxed_slice();
        let layout = match &self.density {
            Some(density) => CdLayout::with_density(sessions, tracks, density.clone()),
            None => CdLayout::new(sessions, tracks),
        }
        .map_err(|reason| DiscError::new(ErrorKind::InvalidTimeline, reason))?;
        let tracks = self
            .tracks
            .iter()
            .map(|track| CdTrack {
                start: track.start,
                index_one: track.index_one,
                data: track.data,
            })
            .collect();
        let invalid = |reason| DiscError::new(ErrorKind::InvalidTimeline, reason);
        let controls = self.tracks.iter().map(|track| track.control).collect();
        CdToc::with_layout(tracks, Arc::new(layout))
            .map_err(invalid)?
            .with_controls(controls)
            .ok_or_else(|| invalid("control bits disagree with the tracks"))
    }
}
