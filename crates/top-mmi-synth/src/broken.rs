// SPDX-License-Identifier: MPL-2.0
//! Deliberately broken MMI fixture variants for negative validation tests
//! (`crates/top-content/src/mmi/mod.rs` notes 13-15).

/// Targeted single-category corruption applied when generating a negative test `.mmi`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrokenVariant {
    // --- Explicitly required by brief ---
    /// Inject an unknown stream `type` spelling in `MediaInfo.json`.
    UnknownStreamType {
        /// The unsupported stream type string (e.g. `"AnalogSubcode"`).
        spelling: String,
    },
    /// Store the `RawVideo` QON member with ZIP Deflate (method 8) instead of Stored.
    CompressedRawVideo,
    /// Truncate the QON member inside the `8 * N` picture index table.
    TruncatedQonIndex,
    /// Make `MediaInfo.json` region counts disagree with QON header `picture_count`.
    MismatchedRegionCounts,
    /// Emit a CUE sheet referencing a nonexistent `.bin` member.
    BadCueReference,

    // --- Additional §5 coverage ---
    /// Point `Redbook.file` to a `.cue` member that does not exist in the ZIP.
    MissingCueMember,
    /// Corrupt the ZIP CRC-32 on the `RawAudio` member.
    BadZipCrc,
    /// Make the central directory uncompressed size disagree with the local header.
    ConflictingZipMetadata,
    /// Add a second ZIP member colliding with `MediaInfo.json` only in ASCII case.
    CaseCollisionMembers,
    /// Reference an unsafe parent-traversal path (`../escape.qon`) in
    /// `MediaInfo.json` and the ZIP directory.
    UnsafeMemberPath,
    /// Omit `MediaInfo.json` from the archive completely.
    MissingMediaInfo,
    /// Write syntactically invalid JSON into `MediaInfo.json`.
    MalformedMediaInfoJson,
    /// Inject a duplicate `"system"` key in `MediaInfo.json`.
    DuplicateJsonKeys,
    /// Use an unsupported `system` string (e.g. `"LDROM2"`).
    WrongSystem {
        /// Unsupported system value.
        system: String,
    },
    /// Emit an empty `"media": []` array.
    EmptyMediaList,
    /// Emit two sides with duplicate `name` and `sequenceNo`.
    AmbiguousSideIdentity,
    /// Rename the `Redbook` stream away from `"DigitalAudio"`.
    WrongRedbookStreamName,
    /// Set QON header bit 0 (interframe dependency).
    InterframeQonHeader,
    /// Set picture flag `0x8000` (interframe) on picture 0.
    InterframeQonPicture,
    /// Corrupt the QON magic from `qon1` to `qon0`.
    BadQonMagic,
    /// Make QON picture 1's index offset overlap picture 0's record.
    OverlappingQonRecords,
    /// Make QON picture 0's index offset point past EOF.
    OutOfBoundsQonOffset,
    /// Truncate picture 0's QOI2 payload mid-stream.
    TruncatedQoi2Picture,
    /// Emit a QOI2 picture whose run overshoots `width * height`.
    Qoi2RunPastEnd,
    /// Emit trailing bytes after a complete QOI2 picture raster.
    Qoi2TrailingPayload,
    /// Append 2 extra bytes to `RawAudio` so its length is not a multiple of 4.
    MisalignedRawAudio,
    /// Make `RawAudio` shorter than the required lead-in skip pairs.
    ShortRawAudioLeadIn,
    /// Make `RawAudio` active pairs shorter than the playable digital interval.
    ShortRawAudioActive,
    /// Emit an invalid directive in the embedded CUE sheet.
    InvalidCueSyntax,
    /// Set `framesInActiveRegion = 0` (with matching QON count `lead_in + lead_out`).
    ZeroActiveVideoRegion,
}

impl BrokenVariant {
    /// Returns the five core negative variants highlighted in the milestone brief.
    #[must_use]
    pub fn core_variants() -> Vec<Self> {
        vec![
            Self::UnknownStreamType {
                spelling: "AnalogSubcode".to_owned(),
            },
            Self::CompressedRawVideo,
            Self::TruncatedQonIndex,
            Self::MismatchedRegionCounts,
            Self::BadCueReference,
        ]
    }
}
