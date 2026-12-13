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
//! # Known unknowns
//!
//! - U-0213 — gate publication timing (sync slot, IRQ6) for the synthesized symbols (`crate::mcd::cdd`).
//!
//! # References
//!
//! 1. **H1-H3** — 2352-byte audio sectors (588 pairs, 75/s), Mode 1 sync/header/2048/EDC/ECC, and P-W/Q packing: ECMA-130 recording format and the drive contract in `crates/top-core/src/mcd/cdd.rs`; `official` for formats, gate publication timing U-0213 `unknown`.
//! 2. **CRC** — ECMA-130 CRC-16 (polynomial `0x1021`, initial zero, MSB first, transmitted complemented high byte first), as stated in the subcode note.

/// `disc-canon-v1`.
pub const CANON_SCHEMA: &str = "disc-canon-v1";
/// `pq-position-v1`.
pub const SUBCODE_POLICY: &str = "pq-position-v1";
/// `pcm-triangle-v1`. Integer FIR, with a 44100 Hz bypass.
pub const PCM_POLICY: &str = "pcm-triangle-v1";
/// `mp3-gapless-v1`. Symphonia's default gapless output, applied once.
pub const TRIM_POLICY: &str = "mp3-gapless-v1";
/// Pinned decoder. Scalar features only.
pub const DECODER: &str = "symphonia 0.6.1";
/// Resolved feature set. `opt-simd` stays off.
pub const DECODER_FEATURES: &str = "wav,pcm,flac,mp3; default-features=false; opt-simd=off";
/// `AudioDecoderOptions` actually used. `FormatOptions` has no gapless switch in 0.6.1.
pub const DECODER_OPTIONS: &str = "gapless=default(true); FLAC verify=true; MP3 verify=false";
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

/// How `mp3-gapless-v1` treated one member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrimRecord {
    /// PCM or FLAC. Nothing was removed.
    NotApplicable,
    /// MP3 with no recognized Xing/Info + LAME trim. Every emitted sample is kept.
    Untrimmed,
    /// MP3 whose recognized delay and padding were applied by the decoder once.
    Applied,
}

impl TrimRecord {
    /// Stable provenance label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotApplicable => "n/a",
            Self::Untrimmed => "untrimmed",
            Self::Applied => "applied",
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
    /// Leading frames removed by [`TRIM_POLICY`].
    pub leading_removed: u64,
    /// Trailing frames removed by [`TRIM_POLICY`].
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
    /// Import record outside the canonical hash.
    pub provenance: Provenance,
}

/// Internal track plan. The public manifest is a projection of this.
#[derive(Clone, Debug)]
pub(crate) struct BuiltTrack {
    pub number: u8,
    pub control: u8,
    pub data: bool,
    pub start: u32,
    pub index_one: u32,
    pub indices: Vec<IndexPoint>,
    pub pregap: u32,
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

#[derive(Clone, Debug)]
pub(crate) struct BuiltDisc {
    pub tracks: Vec<BuiltTrack>,
    pub lead_out: u32,
}
