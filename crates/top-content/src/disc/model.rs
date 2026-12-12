// SPDX-License-Identifier: MPL-2.0
//! Host manifest. Guest-visible identity is the canonical fingerprint, not
//! these paths or codec names.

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
