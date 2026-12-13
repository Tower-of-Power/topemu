// SPDX-License-Identifier: MPL-2.0
//! Host-side disc import. The core receives [`ResidentDisc::toc`] only.

mod budget;
mod coding;
mod cue;
mod decode;
mod embedded;
mod error;
pub(crate) use embedded::{EmbeddedCue, FileRange};
mod family;
mod import;
mod mdplus;
mod model;
pub use mdplus::{MdPlusLoop, MdPlusPack, MdPlusTrack, import_mdplus_cue};
mod mpeg;
mod normalize;
mod pairing;
pub use pairing::{PairedDisc, open_paired_disc, read_disc_playlist};
mod pro;
pub use pro::import_pro_cue;
mod source;
mod stream;
pub use stream::FRAME_CACHE_BYTES;
mod timeline;
pub(crate) use timeline::LEAD_OUT_LIMIT;
mod wave;

#[cfg(test)]
pub(crate) use budget::admit as resident_budget;
pub use budget::{
    FILE_META_BOUND, INDEX_META_BOUND, METADATA_CAP, RESIDENT_CAP, SCRATCH_CAP, SECTOR_BYTES,
    TRACK_META_BOUND,
};
pub use cue::{cue_bin_members, cue_watch_paths};
pub use error::{DiscError, ErrorKind};
pub use family::{
    DiscEvidence, DiscFamily, DiscIdentification, IsoDiagnostic, SegaDiscTargetHint, identify_disc,
};
pub use import::{
    DiscFileProbe, ImportOptions, ResidentDisc, StreamOptions, import_cooked_iso, import_cue,
    probe_disc_file, stream_disc,
};
pub use model::{
    AudioCounts, CANON_SCHEMA, DECODER, DECODER_FEATURES, DECODER_OPTIONS, DiscManifest,
    FileRecord, IndexPoint, ManifestTrack, NORMALIZER_MATH, PCM_POLICY, Provenance, SUBCODE_POLICY,
    TRIM_POLICY, TextRecord, TrimRecord,
};

#[cfg(test)]
mod audio_tests;
