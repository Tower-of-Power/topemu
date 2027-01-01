// SPDX-License-Identifier: MPL-2.0
//! Host-side disc import. The core receives [`ResidentDisc::toc`] only: no
//! paths, codecs, host waits or filesystem objects cross into `top-core`.
//! This module is the landing point for the host disc contract; the detail
//! lives in the submodule that implements each part — CUE grammar (`cue`),
//! FILE payload probing and transactional import (`import`), timeline and
//! gaps (`timeline`), MP3 trim and decode admission (`decode`, `mpeg`),
//! integer normalizer (`normalize`), WAVE handling (`wave`), synthesized
//! subcode and the canonical fingerprint (`model`), the resident budget
//! (`budget`), streaming/caching/faults (`stream`), CHD (`chd`), disc sets
//! (`pairing`), and the sector layer of an overlay pack (`overlay`).
//!
//! # Used in
//!
//! Host frontends only (desktop, headless, libretro via `top-session` /
//! `top-runtime`). The guest-visible device is `crate::mcd` in `top-core`;
//! this crate normalizes every container into one timeline of tracks,
//! indices, CONTROL flags, lead-out, raw/cooked sectors and packed P-W
//! subcode that the drive consumes.
//!
//! # Overview
//!
//! M2 extension over resident import v1: CHD and ISO join CUE/BIN behind
//! one frame-source interface; raw members stream instead of being held
//! resident (the 256 MiB cap then applies to decoded compressed audio
//! only); disc-set identity and tray rules bind machine identity. The
//! canonical fingerprint `disc-canon-v1` is unchanged by streaming. The
//! rules below are normative project policy v1: their bounds are deliberate
//! supported-subset limits, not claims that other CUE layouts or audio
//! rates are invalid. Hardware confidence is confined to the evidence
//! table in the notes.
//!
//! # Behaviour and quirks
//!
//! ## Evidence and scope
//!
//! ```text
//! | Key | Claim / scope | Public documentation | Confidence |
//! | CUE | FILE/TRACK/INDEX syntax, stored versus virtual gaps, file-relative time | GNU ccd2cue manual <https://www.gnu.org/software/ccd2cue/manual/ccd2cue.html>, CUE-sheet format; CUE conventions <https://wiki.hydrogenaudio.org/index.php?title=Cue_sheet>; libodraw format document <https://github.com/libyal/libodraw/blob/main/documentation/CUE%20sheet%20format.asciidoc>, §§2.7, 2.9, 5.3, 5.6, 5.8, 5.10, 6.1 | File-format documentation; no silicon confidence claim |
//! | WAV | RIFF/WAVE chunks and PCM/IEEE-float representations | McGill WAVE specification <https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html>, fmt/data chunks and PCM format, linking Microsoft's specifications | File-format documentation |
//! | FLAC | Native FLAC stream and decoded sample count | RFC 9639 <https://www.rfc-editor.org/rfc/rfc9639.html>, §§6, 8.2, 9; STREAMINFO count may be unknown | File-format standard |
//! | MP3 | Encoder priming/padding and decoder latency are distinct | LAME Technical FAQ <https://libzplay.sourceforge.net/LAMETAG.html>, delay discussion; LAME decoder options <https://github.com/lameproject/lame/blob/master/doc/html/detailed.html#decode-mp3delay> | Format/decoder documentation; not a universal sample-offset oracle |
//! | OGG | Page framing and CRC; granule position as the end sample of a page | RFC 3533 <https://www.rfc-editor.org/rfc/rfc3533.html>, §6; Vorbis I specification <https://xiph.org/vorbis/doc/Vorbis_I_spec.html>, §A.2 | File-format standard; the policy is in `decode/vorbis.rs` |
//! | DEC | Pinned backend supports MP3 gapless decoding; scalar feature control | Symphonia 0.6.1 documentation <https://docs.rs/symphonia/0.6.1/symphonia/>, support and optimizations; 0.6.1 FormatOptions <https://docs.rs/symphonia-core/0.6.1/symphonia_core/formats/struct.FormatOptions.html> | Software documentation, not cross-architecture qualification |
//! | H1 | 2352 audio bytes = 588 signed 16-bit stereo pairs, 75 sectors/s = 44100 pairs/s | Drive spec, CD-DA and subcode (`crates/top-mcd/src/cdd.rs`), ECMA-130 recording format and LC7883 evidence | `official` (inherited) |
//! | H2 | Mode 1 sync/header, 2048 payload, EDC, reserve and P/Q error-correction bytes | ECMA-130, second edition <https://ecma-international.org/publications-and-standards/standards/ecma-130/>, recording format/error coding; drive decoder controls (`crates/top-mcd/src/cdc.rs`) | `official` (inherited) |
//! | H3 | Position Q, P–W symbol packing and CRC transport | Drive CD-DA/subcode (`crates/top-mcd/src/cdd.rs`), ECMA-130 subcoding and Sega H p.55 | `official` for format; gate publication timing is U-0213, `unknown` |
//! ```
//!
//! The rules below are normative **project policy v1**. Their bounds are deliberate
//! supported-subset limits, not claims that other CUE layouts or audio rates are invalid.
//!
//!
//! ### 1.1 One interface for every container
//!
//! All containers normalize to the same **disc timeline** that DC already
//! defines: tracks, indices, CONTROL flags, lead-out and, per absolute frame,
//! 2,352 raw bytes plus 96 packed P–W symbols. The first track starts at absolute frame **0**; importers materialize its
//! initial pregap. A hand-built timeline starting at frame 150 is refused at
//! admission with a missing-pregap error. Containers differ only in how
//! a frame is fetched. The interface the core sees (§2) is the same for all.
//!
//! ```text
//! | Container | Status | Frame source |
//! | CUE + BINARY (`MODE1/2352`, `MODE2/2352`, `MODE1/2048`, `AUDIO`) | exists (C1) | file offset per FILE/track |
//! | CUE + WAVE | exists (C1) | decoded PCM, resident (§2.6) |
//! | CUE + FLAC/MP3/OGG (MSU-MD packs) | exists (C2) | decoded PCM, resident (§2.6) |
//! | ISO (single cooked Mode 1 track) | **new**, small | 2,048-byte payload. Sync, header, EDC and ECC are synthesized deterministically (CD "Disc input contract"). One data track, lead-out after the last sector. |
//! | CHD v5, CD codecs | **new** | §1.2–1.3 |
//! ```
//!
//! ISO admission probes offset zero for the raw sync prefix `00 FF×10 00`.
//! A matching image is refused with a message to use a MODE1/2352 CUE, even
//! when its length also happens to be divisible by 2,048 (host admission policy).
//!
//!
//! ## 2. Streaming sector delivery
//!
//! ### 2.1 Why
//!
//! DC caps one disc at 256 MiB resident. Decoded Redump images run 300–700
//! MiB (audit). M2 replaces the resident sector vector with on-demand reads
//! for raw containers. The resident path stays for decoded compressed audio
//! (§2.6).
//!
//!
//! # Known unknowns
//!
//! - U-0213 — gate subcode publication timing rides on the synthesized P/Q here (`top_mcd::cdd`).
//! - U-0571 — CHD RW vs `RW_RAW` subcode layouts (see `chd`).
//!
//! # References
//!
//! 1. **CUE** — [GNU ccd2cue manual](https://www.gnu.org/software/ccd2cue/manual/ccd2cue.html); [CUE conventions](https://wiki.hydrogenaudio.org/index.php?title=Cue_sheet); [libodraw CUE document](https://github.com/libyal/libodraw/blob/main/documentation/CUE%20sheet%20format.asciidoc) §§2.7, 2.9, 5.3, 5.6, 5.8, 5.10, 6.1. File-format documentation; no silicon confidence claim.
//! 2. **WAV** — [McGill WAVE specification](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html) (fmt/data chunks, PCM formats). **FLAC** — [RFC 9639](https://www.rfc-editor.org/rfc/rfc9639.html) §§6, 8.2, 9.
//! 3. **MP3/DEC** — [LAME delay discussion](https://libzplay.sourceforge.net/LAMETAG.html) and [decoder options](https://github.com/lameproject/lame/blob/master/doc/html/detailed.html#decode-mp3delay); [Symphonia 0.6.1](https://docs.rs/symphonia/0.6.1/symphonia/) and its `AudioDecoderOptions`. Software documentation, not cross-architecture qualification.
//! 4. **H1-H3** — 2352-byte audio sectors (588 pairs, 75/s), Mode 1 sync/header/2048/EDC/ECC, and P-W/Q packing: ECMA-130 recording format and the drive contract in `crates/top-mcd/src/cdd.rs`; `official` for formats, gate publication timing U-0213 `unknown`.

mod budget;
mod coding;
mod cue;
mod decode;
mod discjuggler;
mod embedded;
mod error;
pub(crate) use embedded::{EmbeddedCue, FileRange};
mod family;
mod gdi;
mod import;
mod mdplus;
mod model;
pub use mdplus::{MdPlusLoop, MdPlusPack, MdPlusTrack, import_mdplus_cue};
mod mpeg;
mod normalize;
pub mod operafs;
mod overlay;
pub use overlay::{
    FilesReport, OverlayError, OverlayProblem, PlacedFile, Placement, overlay_disc,
    overlay_disc_with_report,
};
mod pairing;
pub use pairing::{PairedDisc, open_paired_disc, read_disc_playlist};
pub(crate) mod preload;
pub use preload::{GamePreload, PreloadFallback};
mod pro;
pub use pro::import_pro_cue;
mod psx;
pub use psx::playstation_lead_in;
mod read_time;
pub use read_time::disc_read_time;
mod session;
mod sidecar;
mod source;
pub use session::{SessionCatalogue, SessionDiagnostic};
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
    CdiEvidence, DiscCandidates, DiscEvidence, DiscFamily, DiscIdentification,
    GamesExpressEvidence, IsoDiagnostic, PceCdEvidence, PcfxBoard, PcfxBootRecord, PcfxBootVerdict,
    PcfxDisc, PcfxRecordFault, SegaDiscTargetHint, dreamcast_area_symbols, dreamcast_boot_sector,
    identify_disc,
};
pub(crate) use import::GdSectors;
pub use import::{
    DiscFileProbe, ImportOptions, ResidentDisc, StreamOptions, import_cooked_iso, import_cue,
    probe_disc, probe_disc_file, stream_disc,
};
pub use model::{
    AudioCounts, CANON_SCHEMA, DECODER, DECODER_FEATURES, DECODER_OPTIONS, DiscManifest,
    FileRecord, IndexPoint, ManifestTrack, NORMALIZER_MATH, PCM_POLICY, Provenance, SESSION_SCHEMA,
    SUBCODE_POLICY, TRIM_POLICY, TextRecord, TrimRecord, VORBIS_TRIM_POLICY,
};
pub use operafs::{
    OperaAvatar, OperaDiagnostic, OperaDirectoryEntry, OperaIndex, OperaLabelProvenance,
    OperaProbe, OperaSectorMatch, OperaSectorRole, OperaVolumeLabel, OperaVolumeSummary,
};

#[cfg(test)]
mod audio_tests;
#[cfg(test)]
#[path = "../../../../testroms/disc/chd_fixture.rs"]
pub(crate) mod chd_fixture;
#[cfg(test)]
mod mode2_tests;
#[cfg(test)]
mod vorbis_tests;
