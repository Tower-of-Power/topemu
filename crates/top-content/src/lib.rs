// SPDX-License-Identifier: MPL-2.0
//! File and archive loading at the host boundary.
//!
//! Disc import lives here. The core receives a finished [`ResidentDisc`]'s
//! `CdToc` and never a path, a codec, or a filesystem object.

mod archive;
mod classify;
mod disc;
pub mod firmware;
mod identify;
pub mod mmi;
pub mod patch;

pub use archive::{
    ArchiveError, ArchiveFormat, ArchiveScan, CartridgeKind, MAX_ARCHIVE_ENTRIES,
    MAX_INITIAL_MISSES, MAX_ROM_CANDIDATES, Member, MemberId, Source, read_prefix,
};
pub use classify::{DiscClass, classify_disc};
pub use disc::{
    AudioCounts, CANON_SCHEMA, DECODER, DECODER_FEATURES, DECODER_OPTIONS, DiscError, DiscEvidence,
    DiscFamily, DiscFileProbe, DiscIdentification, DiscManifest, ErrorKind, FILE_META_BOUND,
    FRAME_CACHE_BYTES, FileRecord, INDEX_META_BOUND, ImportOptions, IndexPoint, IsoDiagnostic,
    METADATA_CAP, ManifestTrack, MdPlusLoop, MdPlusPack, MdPlusTrack, NORMALIZER_MATH, PCM_POLICY,
    PairedDisc, Provenance, RESIDENT_CAP, ResidentDisc, SCRATCH_CAP, SECTOR_BYTES, SUBCODE_POLICY,
    SegaDiscTargetHint, StreamOptions, TRACK_META_BOUND, TRIM_POLICY, TextRecord, TrimRecord,
    cue_bin_members, cue_watch_paths, identify_disc, import_cooked_iso, import_cue,
    import_mdplus_cue, import_pro_cue, open_paired_disc, probe_disc_file, read_disc_playlist,
    stream_disc,
};
pub use identify::{
    CartridgeLaunch, DeclaredSystem, Family, FamilyCandidates, FamilyChoice, FamilyError,
    FamilyProvenance, FamilyResolution, Foreign, HEAD, PBC_KEY, PBC_LABEL, ROM_EXTENSIONS,
    SmsImageFormat, SmsPayloadError, has_rom_extension, identify, identify_family, sms_payload,
};

mod xband;
pub use xband::{is_xband, read_xband_game, read_xband_pair, xband_compatible};
