// SPDX-License-Identifier: MPL-2.0
//! Mega LD Mixed Media Image (MMI) reader and admission.
//!
//! # Used in
//!
//! Mega LD (`LaserActive` with the Sega PAC) media sets. The transport that
//! plays an admitted side is `top-laseractive`'s `transport`; the QON/QOI2
//! writer used for synthetic fixtures is the dev-only `top-mmi-synth` crate.
//! **Profile** below marks admission, diagnostic and identity decisions for
//! this reader (plans D3/D4, C2), not claims about all released images.
//! Inclusive ranges assign single-source (ares) \[1] unless marked
//! otherwise. Timing/counts are decimal.
//!
//! # Overview
//!
//! An `.mmi` is a ZIP archive (ZIP64 for large sizes/offsets) whose root
//! member `MediaInfo.json` describes the set. `RawVideo` **must be stored**,
//! permitting random access inside QON; no separate manifest or index file
//! is needed. ZIP member lookup in the pin ignores case; it can extract
//! stored or deflated members \[1] (`zip.hpp:11–81,86–170,178–205`,
//! `mmi.hpp:9–105,120–155`, `mega-ld.cpp:7–62`, `megald.cpp:14–86`).
//!
//! ```text
//! JSON scope     Fields
//! root           name, catalogId (optional), system, regionCode,
//!                nonempty media array
//! each medium    name (selection key), type (LD), format (suffix CLV => CLV),
//!                sequenceNo, volumeNo, sideNo (numeric), physicalType,
//!                masterReference, streams array
//! each stream    name, type, file (archive member), format, channels;
//!                video adds framesInLeadInRegion / framesInActiveRegion /
//!                framesInLeadOutRegion (integer picture counts)
//! ```
//!
//! # Register / port map
//!
//! ```text
//! QON header (little-endian, offsets from the uncompressed video member)
//! 0    4    ASCII qon1
//! 4,8  4+4  width, height
//! 12,13 1+1 channels 3 or 4; colour space 0 sRGB or 1 linear
//! 14   2    flags: bit 0 interframe, bit 1 loop
//! 16   4    picture count N > 0
//! 20   4    duration of one picture in microseconds
//! 24   8xN  index in presentation order: low 48 bits offset,
//!           high 16 bits picture flags
//! 24+8N ..  base for all index offsets; each points to a 4-byte length
//!           followed by that many QOI2 payload bytes
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Side selection.** Sort numerically by increasing `sequenceNo`. The
//!    pin selects the named entry, falling back to the first; its drive
//!    classifies LD from the **first** entry's type even when another
//!    provides the selected format and side number \[1]
//!    (`megald.cpp:22–51`, `cdd.cpp:538–563`). The loader accepts `MegaLD`,
//!    `LD`, `MegaCD` and `CD`; for `MegaCD`, J/U can select the corresponding
//!    region. The loader does not establish guest recognition (see
//!    `top-mld` `bridge` §5) \[1] (`mega-ld.cpp:7–51`).
//! 2. **Manifest parsing.** The pin converts both JSON numbers and quoted
//!    digits through text, so `1` and `"1"` sort alike. It tests the trimmed
//!    medium `format` for a case-sensitive `CLV` suffix, otherwise CAV
//!    \[1] (`mmi.hpp:20–30,45–56,102–104`, `json.hpp:136–164,173–178`,
//!    `node.hpp:68–71`, `megald.cpp:43–49`, `compare.hpp:48–55`). It reads
//!    stream `format` and `channels` but selects streams by type and name
//!    and takes the picture channel count from QON \[1]
//!    (`mmi.hpp:20–30`, `mega-ld.cpp:54–60`, `megald.cpp:36–51,73–92`).
//! 3. **Profile: side identity.** Use one unique sequence and unambiguous
//!    name per side, retain volume and side separately, select the first
//!    only when no side was requested, and reject ambiguous identities and
//!    mixed CD/LD sets. Require `sequenceNo`, `volumeNo` and `sideNo` as
//!    unsigned decimal JSON integer tokens in 0…2,147,483,647; reject
//!    strings, signs, fractions and exponents. The LD medium `format` may
//!    have any prefix, including none, followed by exactly `CAV` or `CLV`
//!    after trimming (`NTSC-CAV` and `NTSC-CLV` qualify); the prefix has no
//!    timing effect.
//! 4. **Profile: stream declarations.** A Mega LD side has one stream each
//!    of types `RawVideo`, `RawAudio` and `Redbook`; the latter must also
//!    have name `DigitalAudio` because the pin publishes by name and opens
//!    by type \[1] (`mega-ld.cpp:54–60`, `megald.cpp:36–55`). Stream
//!    `format` and `channels` are optional declarations; if present require
//!    exact case-sensitive strings and JSON integers, and validate the
//!    actual data even when both are omitted: `RawVideo` requires
//!    `format = "QON"` and channels matching the QON header (3 or 4);
//!    `RawAudio` requires `"PCM"` and 2; `Redbook` requires `"CUE"` and 2,
//!    including mixed data/audio layouts. Treat plain CD metadata as a
//!    separate digital-only experiment. No claim of support for analog-only
//!    movies, raw RF, TBC, bare CUE or a derivative conversion
//!    format (plan D3). No retail sample establishes additional mandatory
//!    spellings for descriptive fields (U-0870).
//! 5. **QON layout and regions.** N equals the sum of lead-in, active and
//!    lead-out counts in that order (**profile**); require active > 0.
//!    Region indices start at zero. Reject interframe dependency at file or
//!    picture level (picture flag 8000 hex). The header supplies dimensions
//!    for every picture; there is no per-picture `qoi2` header, alpha blend,
//!    previous frame or ordinary QOI trailer. Offset 20 (picture duration)
//!    is independent of N \[2] (`qon.h:28–36,130–133,156–165`). At
//!    30000/1001 pictures/s a 35-picture fixture can use 33,367 µs, the
//!    rounded period of one picture. Duration and loop metadata do not
//!    retime or loop the player. Positional lookup is in `top-core`'s
//!    transport \[1] (`megald.cpp:83–117,2494–2523,2801–2828`); \[2]
//!    (`qoi2.h:60–70,437–468,531–553`).
//! 6. **QOI2 codebook.** Each picture starts with previous RGBA (0,0,0,255)
//!    and 64 transparent-black slots. Emit in row order, left to right with
//!    no row reset. For every emitted colour the slot is
//!    `(3R + 5G + 7B + 11A) mod 64` and holds that RGBA, including each
//!    literal in a block. Channel arithmetic wraps modulo 256. Preserve
//!    alpha unless replaced, including for the hash. Deliver RGB24 \[2]
//!    (`qoi2.h:32–39,107–126,437–553`).
//!
//!    ```text
//!    First byte    Following bytes        Pixels
//!    00-3F         none                   one colour from the numbered slot
//!    40-7F (!=6A)  none                   one delta from previous; low six
//!                                         bits = three 2-bit R,G,B deltas
//!                                         biased by 2 (-2..1)
//!    6A            R,G,B,A                one replacement including alpha
//!    80-BF         two nibbles in one byte green delta = low six bits - 32;
//!                                         red/blue deltas = green + high/low
//!                                         nibble, each biased by 8
//!    C0-DF         none                   repeat previous 1 + low 5 bits times
//!    E0-FB         none                   repeat previous (2 + low 5) x 32
//!                                         times (64..928)
//!    FC-FF         1..4 RGB triples       1 + low 2 bits literal colours
//!    ```
//!
//! 7. **QOI2 initial run.** Both repeat opcodes write the slot on the first
//!    pixel of the run; further repeats leave it unchanged. Thus a run at
//!    pixel zero stores opaque black in slot 53 (hex `35`). In a four-pixel
//!    payload `C0 35 FC 01 00 00 38`, the index read retains alpha 255, so
//!    the literal hashes to slot 56 (hex `38`); the last pixel is RGB
//!    (1,0,0) (single-source (ares) \[2]
//!    `qoi2.h:118,437–441,464–478,506–507,524–532`).
//! 8. **Raster.** The full raster is 910 × 525 (477,750 pixels, 1,433,250
//!    RGB bytes), single-source per reader \[1][3]
//!    (`megald.cpp:3181–3187`, `mcd.hpp:469–478`,
//!    `MiSTer converter main.c:61–85`). Retain the full coded rows for VBI.
//!    First field starts at row 0, second at 263. Only display (see
//!    `top-mld` `video`) drops the first 118 columns, leaving 792. No
//!    alternating-row deinterleave. **Profile:** admit coded widths 1…910
//!    and heights 1…525; only the full 910 × 525 raster qualifies for VBI
//!    extraction and the display geometry. Smaller rasters (e.g. 160 × 120)
//!    qualify for reader/codec tests with the explicit no-VBI result of
//!    note 11. Validate complete picture payloads against coded dimensions.
//! 9. **Digital channel.** `Redbook.file` identifies a CUE in the ZIP.
//!    Resolve each BINARY file from the CUE's archive directory. This is
//!    the digital channel even for a data track. Preserve track order,
//!    control, index boundaries and virtual versus stored gaps. The pin
//!    expands cooked Mode 1, retains 2,352-byte raw sectors or stereo PCM,
//!    and synthesizes 96 bytes of subcode per sector; its matching
//!    CUE-stem `.sub` overlays channel-major P–W bytes from LBA 0, then
//!    `.sbi` can patch Q. Do not confuse that byte layout with 96 packed
//!    symbols \[1] (`cdrom.hpp:33–40,110–180,194–260,367–430`,
//!    `cdd.cpp:176–188,302–326,538–563`). **Profile:** use
//!    `crates/top-content/src/disc/mod.rs` (CUE grammar, sectors, subcode) for
//!    BINARY AUDIO, MODE1/2352 and MODE1/2048, and
//!    `crates/top-content/src/disc/stream.rs` for large members. CUE times are
//!    file-relative; only the session adds the 150-sector origin offset.
//!    Convert supported subcode overlays to canonical symbols before
//!    hashing or delivery; diagnose unsupported overlays explicitly; never
//!    consult external siblings. A full-length BIN over 256 MiB is
//!    admissible. Neither ZIP offsets nor the virtual 7,500-sector lead-in
//!    (`cdrom.hpp:114–116,167,227`) belongs in an ABA-based analog address.
//! 10. **`RawAudio` alignment.** Headerless signed 16-bit little-endian L then
//!     R, 44,100 pairs/s. Let B be the number of **video** lead-in pictures.
//!     The first active analog pair is at index
//!     `skip = floor(B × 44100 × 1001 / 30000)`. At address (ABA `a`, pair
//!     `j`) the byte offset is `4 × (skip + 588a + j)`, 0 ≤ j < 588.
//!     Truncate once for the entire lead-in: B=3 gives 4,414, not 4,413.
//!     This mapping is separate from the pin's post-advance analog sampling
//!     order (see `top-mld` `audio`). Do not align to LBA zero or
//!     infer an integral pair count per picture \[1]
//!     (`megald.cpp:57–71`, `mcd.hpp:473–478`, `cdd.cpp:176–190,233–240`).
//! 11. **Normalized extent** (ADR-0017, **profile**). The raw lead-in
//!     precedes the playable origin: keep its bytes in the source digest
//!     but declare silence for requests before ABA 0. For T complete raw
//!     pairs require T ≥ skip and let A = T − skip. The normalized extent
//!     starts at pair zero and contains `ceil(A/588)` groups; copy A pairs
//!     beginning at skip; declare just the remaining 0…587 pairs in the
//!     final group silent. Each group has 96 zero subcode bytes. Bind the
//!     origin, real pair count and padding; no other hole or failed read
//!     authorizes synthesized sound. Example: 589 pairs after skip give two
//!     groups with 587 silent pairs at the tail.
//! 12. **Picture → VBI table.** **Profile:** use 910 × 525 fixtures for VBI
//!     extraction. For any smaller admitted raster, skip the row search
//!     entirely even if all four rows exist, and return **no VBI** for each
//!     picture: record an explicit absence for each field (valid false,
//!     code 0, stop false), included in the identity digest of note 15.
//!     Never scale row numbers or infer a stop from compact markers. The
//!     pin uses fixed lines and a 525-line time base even though QON
//!     carries its own dimensions (single-source (ares) \[1]
//!     `megald.cpp:89–92,126–143,2766–2777,2971–2974`, `mcd.hpp:469–478`).
//!     On the full raster use **one-based** lines 16 then 17 for field A,
//!     279 then 280 for B (array rows 15/16 and 278/279); work on the
//!     uncropped decoded RGB picture and record a 24-bit code per field or
//!     zero if none, retaining field identity, validity and whether the
//!     accepted code is a stop. For each field the secondary row is used
//!     only if the primary returns zero; a valid non-stop primary masks a
//!     secondary stop \[1] (`megald.cpp:119–143,2755–2798,2950–3016`).
//!     - At width W a 2 µs cell spans `c = W × 525 × (30000/1001) × 2/1000000`
//!       samples (about 28.636 at W=910). Find the smallest `x` in
//!       `[floor(0.15W), floor(0.25W))` such that pixels `x…x+floor(c/4)−1`
//!       all have every channel ≥128; the window may extend past the upper
//!       bound. At W=910, x=136…226 and the last candidate covers pixels
//!       226…232. If no candidate qualifies return zero. The origin is
//!       `x − floor(c/2)`.
//!     - For bit `i = 0…23` sample at origin plus `floor((i + ¼)c)` and
//!       `floor((i + ¾)c)`; each is high only if all channels are ≥192.
//!       Equal levels invalidate the row; low-then-high is 1, high-then-low
//!       is 0, most significant bit first. Use the first candidate only.
//!       The pin expects a rising key but does not separately validate
//!       bit 23.
//!     - Preserve both results in QON order including non-active regions. A
//!       CAV `$82CFFF` in either selected row can stop the drive subject to
//!       the transport's landing order. Do not test just the visible field,
//!       gate extraction on playback, or replace an invalid row with its
//!       neighbour in time. Tests: malformed primary with valid fallback,
//!       conflicting valid codes, a second-field-only stop.
//! 13. **Validation** (**profile**, plans C2a/C2b and A1). Fail before
//!     accepting a malformed side, keeping the error category and including
//!     side, stream, member, offset or picture number and expected versus
//!     observed values as applicable. Categories (observable failures, not
//!     prescribed API names): Archive/member — invalid ZIP64 bounds,
//!     conflicting local/directory metadata, encryption, unsupported
//!     compression, bad CRC on a referenced member, ambiguous names
//!     including case collisions, unsafe paths, missing references;
//!     Manifest/side — missing/malformed root JSON, duplicate keys, wrong
//!     system, absent or ambiguous sides, invalid types, negative or
//!     overflowing counts; Unsupported stream — unknown stream type
//!     (report spelling), ambiguous roles, compressed `RawVideo`, unsupported
//!     format/channels, interframe dependency; Video index — bad magic or
//!     dimensions, region-sum mismatch, truncated index, invalid flags,
//!     overflowing or out-of-member length/offset, overlapping records;
//!     Picture data — truncated literal/delta, run past final pixel,
//!     incomplete raster, trailing payload (absence of a VBI code is valid);
//!     Audio extent — misaligned stereo length, missing lead-in, or
//!     normalized groups short of the playable digital interval after the
//!     declared final padding; Digital layout — invalid CUE/index or gap,
//!     unsupported overlay, unavailable extent, incompatible track size
//!     (preserve the underlying disc diagnostic); Identity mismatch — any
//!     required side or input digest differs on rebind. Use checked wide
//!     arithmetic before allocation or access, including `24 + 8N`, the
//!     48-bit relative offsets and full records. Support stored members
//!     throughout; the pin also accepts deflated audio, BIN and text \[1]
//!     (`zip.hpp:178–205`, `cdrom.hpp:200–211`, `megald.cpp:61–71`).
//!     Distinguish unsupported compression from bad data.
//! 14. **Auxiliary members and coverage.** The pin looks up members by name
//!     (single-source (ares) \[1] `zip.hpp:26–33,166–175`, `mmi.hpp:62–72`,
//!     `megald.cpp:61–80`, `cdrom.hpp:33–40,171–172,200–211`). **Profile:**
//!     allow unreferenced ZIP entries, including a stored pad that places a
//!     stream beyond 4 GiB; apply archive structure, method, encryption,
//!     path and collision checks to every entry, but only read, CRC-check
//!     and hash payloads for the manifest and members used by any side,
//!     including CUE dependencies and matching subcode overlays. Adding or
//!     moving unused padding cannot change side identity; an unknown stream
//!     declared in the manifest still fails validation. Fold ASCII letters
//!     only when looking up ZIP member names and checking collisions.
//!     Before staging payloads, cap a side's sum of uncompressed CUE BINARY
//!     lengths at `(450000 − 150 − 1) × 2352` bytes and cap `RawAudio` at
//!     `4 × (skip + 450000 × 588)` bytes, where `skip` is the lead-in pair
//!     count of note 10; the limits apply to declared lengths for stored
//!     and deflated members. The pin indexes the three regions independently
//!     of the digital TOC and clamps picture lookup in lead-out
//!     (single-source (ares) \[1] `megald.cpp:95–117,2584–2596,2801–2813`).
//!     **Profile:** require `RawAudio` coverage as above;
//!     `framesInActiveRegion` need only be positive and satisfy the region
//!     sum — it need not span the digital duration or align with the last
//!     sector (a 3 + 30 + 2 picture side may accompany a 30-minute digital
//!     extent). Beyond active video, the transport selects lead-out, holding
//!     its last picture or returning no picture if lead-out is empty.
//! 15. **Side identity inputs** (plans D4/A1, ADR-0017 \[4]). Bind the
//!     ordered sequence/volume/side, medium type, CAV/CLV and region
//!     counts, stream lengths and analog alignment to these SHA-256
//!     digests: (1) canonical digital TOC, sectors and effective subcode
//!     (`disc-canon-v1`, `crates/top-content/src/disc/mod.rs`) plus the media
//!     digest over each raw sector followed by packed subcode; (2) complete
//!     uncompressed `RawAudio` member including skipped material, plus
//!     normalized `mld-analog-v1` identity and the digest over each
//!     normalized group followed by its zero subcode, including tail
//!     silence; (3) complete stored QON member including header, index and
//!     VBI rows; (4) versioned VBI table in picture order, first field then
//!     second, with validity, code and stop status for each, including
//!     absent entries and retaining the extraction version even if two
//!     tables agree. The `mld-vbi-v1` SHA-256 input begins with the domain
//!     string, then a u64 little-endian picture count, then two seven-byte
//!     entries per picture in field A, field B order; an entry is
//!     `[field, valid, code u32 LE, stop]` with A/B as 0/1 and booleans as
//!     0/1. Prefix the domain string, the picture count and each entry with
//!     its byte length as a u64 little-endian integer. Keep manifest and
//!     source-member hashes for provenance; a filename, catalogue label,
//!     ZIP CRC or digital digest alone cannot identify the playback inputs.
//!     Use ordered side identities for the set; the enclosing state identity
//!     and serialization belong to the composition layer.
//! 16. **Divergences.** The pin falls back on a missing side name and may
//!     return early from video setup or tolerate surplus index entries
//!     \[1] (`megald.cpp:22–26,73–117`); the profile diagnoses those
//!     conditions. A metadata-only LD without digital content does not
//!     survive initial connection \[1] (`mcd.cpp:78–97`). No verified
//!     complete public RF-to-MMI workflow was found; format acceptance
//!     alone cannot validate a capture. Tests: author two sides in reverse
//!     JSON sequence order with CAV/CLV markers, a nested CUE, stereo ramps
//!     and distinct fields; check all seven opcode classes, multi-literal
//!     slot reuse, first/last picture of each region, B=3, ABA 0 and 150,
//!     the pair-587 rollover; include a ZIP64 member offset above 4 GiB and
//!     a full digital extent. Mutate each error category independently;
//!     swap only analog, QON or effective subcode and require identity
//!     mismatch; reorder ZIP entries without changing selected content and
//!     retain the same side digests; report indexing time separately from
//!     playback.
//!
//! # Known unknowns
//!
//! - [U-0870] — Retail layouts, field and audio alignment, VBI and
//!   independent capture qualification.
//!
//! # References
//!
//! 1. ares contributors, [ares at 99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `nall/nall/decode/zip.hpp` (Z), `nall/nall/decode/mmi.hpp` (M),
//!    `nall/nall/vfs/cdrom.hpp` (C), `mia/medium/mega-ld.cpp` (L),
//!    `ares/md/mcd/megald.cpp` (R), `ares/md/mcd/cdd.cpp` (D),
//!    `nall/nall/string/markup/json.hpp`, `node.hpp`, `compare.hpp`, and
//!    `ares/md/mcd/mcd.hpp`, same pin. Inclusive ranges; single-source (ares).
//! 2. QON/QOI2 authors in the pin, `thirdparty/qon/qon.h` (Q) and
//!    `thirdparty/qon/qoi2.h` (P) at
//!    [99a40a486770](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98).
//! 3. `MukiEX`, [MiSTer MegaCD converter `main.c:61–85`](https://github.com/MukiEX/MegaCD_MiSTer/blob/1d812165429f7914c734f17ce4e3c947e668225a/tools/mmidsc/src/main.c#L61-L85)
//!    (single-source per reader).
//! 4. Tower of Power, [ADR-0017][adr17] (identity and replay contract).
//!
//! [adr17]: archived source
//! [U-0870]: archived source

mod analog;
mod archive;
mod directory;
mod manifest;
mod qoi2;
mod vbi;
mod video;

use std::fmt;
use std::io;
use std::path::Path;

use sha2::{Digest, Sha256};
use top_core::{CdMedia, FrameSource};

use crate::disc::{DiscError, EmbeddedCue, FileRange, LEAD_OUT_LIMIT, SECTOR_BYTES};

use self::archive::Archive;

pub use analog::AnalogSource;
pub use top_core::{PictureVbi, VbiEntry, VbiField, VbiTable};
pub use video::{RgbPicture, VideoSource};

const PAIRS_PER_ABA: u64 = 588;

/// The failure categories in crates/top-content/src/mmi/mod.rs notes 13-15.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ErrorKind {
    ArchiveMember,
    ManifestSide,
    UnsupportedStream,
    VideoIndex,
    PictureData,
    AudioExtent,
    DigitalLayout,
    IdentityMismatch,
}

/// Archive diagnostics that callers may present separately from malformed ZIP data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ArchiveFailure {
    InvalidMember,
    UnsupportedCompression,
    Encryption,
    ChecksumMismatch,
}

/// An admission or rebind failure with its side, stream or member context.
#[derive(Debug)]
pub struct MmiError {
    kind: ErrorKind,
    detail: String,
    disc: Option<DiscError>,
    archive: Option<ArchiveFailure>,
}

impl MmiError {
    fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            disc: None,
            archive: (kind == ErrorKind::ArchiveMember).then_some(ArchiveFailure::InvalidMember),
        }
    }

    fn archive(kind: ArchiveFailure, detail: impl Into<String>) -> Self {
        let mut error = Self::new(ErrorKind::ArchiveMember, detail);
        error.archive = Some(kind);
        error
    }

    fn digital(error: DiscError) -> Self {
        Self {
            kind: ErrorKind::DigitalLayout,
            detail: error.to_string(),
            disc: Some(error),
            archive: None,
        }
    }

    fn context(mut self, context: impl fmt::Display) -> Self {
        self.detail = format!("{context}: {}", self.detail);
        self
    }

    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        self.kind
    }

    #[must_use]
    pub const fn archive_failure(&self) -> Option<ArchiveFailure> {
        self.archive
    }

    /// The original CUE or disc-admission diagnostic, when present.
    #[must_use]
    pub const fn disc_error(&self) -> Option<&DiscError> {
        self.disc.as_ref()
    }
}

impl fmt::Display for MmiError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:?}: {}", self.kind, self.detail)
    }
}

impl std::error::Error for MmiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.disc.as_ref().map(|error| error as _)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscFormat {
    Cav,
    Clv,
}

/// QON pictures are stored in lead-in, active, then lead-out order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VideoRegions {
    pub lead_in: u32,
    pub active: u32,
    pub lead_out: u32,
}

impl VideoRegions {
    #[must_use]
    pub fn total(self) -> Option<u32> {
        self.lead_in
            .checked_add(self.active)?
            .checked_add(self.lead_out)
    }
}

/// Provenance of one referenced ZIP member, over its complete uncompressed bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberIdentity {
    pub name: String,
    pub len: u64,
    pub sha256: [u8; 32],
}

/// A verified, bounded uncompressed member. The archive or private staging
/// descriptor stays pinned for as long as a consumer holds a handle.
#[derive(Clone, Debug)]
pub struct MemberSource {
    name: String,
    hash: [u8; 32],
    data: FileRange,
}

impl MemberSource {
    #[must_use]
    pub fn identity(&self) -> MemberIdentity {
        MemberIdentity {
            name: self.name.clone(),
            len: self.len(),
            sha256: self.hash,
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn len(&self) -> u64 {
        self.data.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Read exactly `bytes.len()` bytes at a member-relative offset.
    ///
    /// # Errors
    /// Returns an error for an out-of-member request or failed host I/O.
    pub fn read_exact_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        self.data.read_exact_at(offset, bytes)
    }

    fn bounded_bytes(&self, limit: u64, kind: ErrorKind) -> Result<Vec<u8>, MmiError> {
        let len = usize::try_from(self.len())
            .ok()
            .filter(|_| self.len() <= limit)
            .ok_or_else(|| {
                MmiError::new(
                    kind,
                    format!(
                        "{}: length {} exceeds {limit} bytes",
                        self.name(),
                        self.len()
                    ),
                )
            })?;
        let mut bytes = vec![0; len];
        self.read_exact_at(0, &mut bytes).map_err(|error| {
            MmiError::new(ErrorKind::ArchiveMember, error.to_string()).context(self.name())
        })?;
        Ok(bytes)
    }
}

/// An admitted side and the media sources identified by its canonical digest.
pub struct SideManifest {
    pub name: String,
    pub sequence_no: u32,
    pub volume_no: u32,
    pub side_no: u32,
    pub format: DiscFormat,
    pub digital: CdMedia,
    pub digital_members: Vec<MemberIdentity>,
    pub analog: AnalogSource,
    pub video: VideoSource,
    pub vbi_table: VbiTable,
    vbi_indexing_time: std::time::Duration,
    identity: [u8; 32],
}

impl SideManifest {
    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    #[must_use]
    pub const fn vbi_table_hash(&self) -> [u8; 32] {
        self.vbi_table.digest()
    }

    /// Host time for payload validation, VBI extraction and table hashing.
    #[must_use]
    pub const fn vbi_indexing_time(&self) -> std::time::Duration {
        self.vbi_indexing_time
    }

    /// Compare a saved side identity with the admitted media.
    ///
    /// # Errors
    /// Returns [`ErrorKind::IdentityMismatch`] if the digest differs.
    pub fn verify_identity(&self, expected: [u8; 32]) -> Result<(), MmiError> {
        verify_identity(expected, self.identity)
            .map_err(|error| error.context(format!("side {:?}", self.name)))
    }
}

impl From<&SideManifest> for top_core::LdSide {
    fn from(side: &SideManifest) -> Self {
        let regions = side.video.regions();
        Self {
            sequence: side.sequence_no,
            side: side.side_no,
            format: match side.format {
                DiscFormat::Cav => top_core::LdFormat::Cav,
                DiscFormat::Clv => top_core::LdFormat::Clv,
            },
            regions: top_core::LdRegions {
                lead_in: regions.lead_in,
                active: regions.active,
                lead_out: regions.lead_out,
            },
            digital: std::sync::Arc::new(side.digital.clone()),
            analog: std::sync::Arc::new(side.analog.clone()),
            vbi: side.vbi_table.clone(),
            video_identity: side.video.source().identity().sha256,
            identity: side.identity,
        }
    }
}

/// Decode a zero-based QON picture in the admitted side's presentation order.
/// The result includes the uncropped rows of both fields. The caller can hold
/// the side as a shared immutable binding for a decode worker.
///
/// # Errors
/// Returns a typed error for an out-of-range picture, failed member read or
/// malformed payload.
pub fn decode(side: &SideManifest, picture_index: u32) -> Result<RgbPicture, MmiError> {
    side.video
        .decode_picture(picture_index)
        .map_err(|error| error.context(format!("side {:?}", side.name)))
}

/// Admitted sides sorted by increasing sequence number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LdSystem {
    MegaLd,
    LdRom2,
    Generic,
}

pub struct MmiSet {
    pub system: LdSystem,
    pub name: String,
    pub catalog_id: Option<String>,
    pub region_code: Option<String>,
    pub manifest: MemberIdentity,
    sides: Vec<SideManifest>,
    identity: [u8; 32],
}

impl MmiSet {
    /// Open an MMI using a caller-supplied, disk-backed staging directory.
    /// A memory-backed filesystem such as tmpfs charges deflated media to RAM.
    /// Staging files live only while their descriptors are needed. The archive
    /// is verified at open and must remain unchanged during use.
    ///
    /// # Errors
    /// Returns a typed error for invalid media or failed host I/O.
    pub fn open(path: &Path, staging_dir: &Path) -> Result<Self, MmiError> {
        Self::open_with_preload(path, staging_dir, None)
    }

    /// Keep referenced video, audio and digital members in the launch budget.
    /// Deflated members count at their uncompressed size.
    ///
    /// # Errors
    /// As for [`Self::open`]. A failed preload falls back to streaming.
    pub fn open_with_preload(
        path: &Path,
        staging_dir: &Path,
        preload: Option<&crate::GamePreload>,
    ) -> Result<Self, MmiError> {
        open(path, staging_dir, preload).map_err(|error| error.context(path.display()))
    }

    #[must_use]
    pub fn sides(&self) -> &[SideManifest] {
        &self.sides
    }

    /// Transfer the admitted sides in sequence order for use as disc entries.
    #[must_use]
    pub fn into_sides(self) -> Vec<SideManifest> {
        self.sides
    }

    /// Use the first side only when the caller supplied no selection.
    ///
    /// # Errors
    /// Returns [`ErrorKind::ManifestSide`] when a requested name is absent.
    pub fn side(&self, name: Option<&str>) -> Result<&SideManifest, MmiError> {
        let side = match name {
            Some(name) => self.sides.iter().find(|side| side.name == name),
            None => self.sides.first(),
        };
        side.ok_or_else(|| {
            MmiError::new(
                ErrorKind::ManifestSide,
                format!("no MMI side matching {name:?}"),
            )
        })
    }

    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    /// Compare a saved ordered-set identity with the admitted media.
    ///
    /// # Errors
    /// Returns [`ErrorKind::IdentityMismatch`] if the digest differs.
    pub fn verify_identity(&self, expected: [u8; 32]) -> Result<(), MmiError> {
        verify_identity(expected, self.identity)
    }
}

/// Descriptive metadata for the library. Media validation happens on launch.
pub struct MediaInfo {
    pub system: LdSystem,
    pub name: String,
    pub catalog_id: Option<String>,
    pub region_code: Option<String>,
    pub manifest_sha256: [u8; 32],
}

impl MediaInfo {
    /// Read the bounded MediaInfo.json without reading or staging side payloads.
    ///
    /// # Errors
    /// Reports an invalid archive directory or `LaserDisc` manifest.
    pub fn probe(path: &Path) -> Result<Self, MmiError> {
        let archive = Archive::open(path)?;
        let (manifest, identity) = read_manifest(&archive)?;
        archive.check_unchanged()?;
        Ok(Self {
            system: manifest.system,
            name: manifest.name,
            catalog_id: manifest.catalog_id,
            region_code: manifest.region_code,
            manifest_sha256: identity.sha256,
        })
    }
}

fn read_manifest(archive: &Archive) -> Result<(manifest::Manifest, MemberIdentity), MmiError> {
    let (bytes, info) = archive.metadata("MediaInfo.json")?;
    let manifest = manifest::parse(&bytes).map_err(|error| error.context(&info.name))?;
    Ok((manifest, info))
}

fn open(
    path: &Path,
    staging_dir: &Path,
    preload: Option<&crate::GamePreload>,
) -> Result<MmiSet, MmiError> {
    let mut archive = Archive::open(path)?;
    archive.preload = preload.cloned();
    let (manifest, info) = read_manifest(&archive)?;
    let mut sides = Vec::with_capacity(manifest.sides.len());
    for side in manifest.sides {
        let context = format!("side {:?}", side.name);
        sides.push(
            admit_side(&mut archive, staging_dir, side).map_err(|error| error.context(context))?,
        );
    }
    archive.check_unchanged()?;
    let mut hash = Identity::new(b"mld-set-v1");
    hash.field(&(sides.len() as u64).to_le_bytes());
    for side in &sides {
        hash.field(&side.identity);
    }
    Ok(MmiSet {
        system: manifest.system,
        name: manifest.name,
        catalog_id: manifest.catalog_id,
        region_code: manifest.region_code,
        manifest: info,
        sides,
        identity: hash.finish(),
    })
}

fn admit_side(
    archive: &mut Archive,
    staging_dir: &Path,
    side: manifest::Medium,
) -> Result<SideManifest, MmiError> {
    let entry = archive.entry(&side.video)?.ok_or_else(|| {
        MmiError::new(
            ErrorKind::ArchiveMember,
            format!("RawVideo: missing ZIP member {:?}", side.video),
        )
    })?;
    if !entry.stored() {
        return Err(MmiError::new(
            ErrorKind::UnsupportedStream,
            format!("RawVideo {:?} must be stored", side.video),
        ));
    }
    let audio_len = archive
        .entry(&side.audio)?
        .ok_or_else(|| {
            MmiError::new(
                ErrorKind::ArchiveMember,
                format!("RawAudio: missing ZIP member {:?}", side.audio),
            )
        })?
        .len;
    // The u32 picture count keeps both the pair count and the byte limit within u64.
    let skip_pairs = u64::from(side.regions.lead_in) * 44_100 * 1001 / 30_000;
    let max_audio_bytes = 4 * (skip_pairs + u64::from(LEAD_OUT_LIMIT) * PAIRS_PER_ABA);
    if audio_len > max_audio_bytes {
        return Err(MmiError::new(
            ErrorKind::AudioExtent,
            format!(
                "RawAudio {:?}: declared length {audio_len} exceeds {max_audio_bytes} bytes",
                side.audio
            ),
        ));
    }
    let video = video::admit(
        archive.verify(&side.video, staging_dir)?,
        side.regions,
        side.video_channels,
    )
    .map_err(|error| error.context("RawVideo"))?;
    let vbi_start = std::time::Instant::now();
    let vbi_table = vbi::index(&video, side.format).map_err(|error| error.context("RawVideo"))?;
    let vbi_indexing_time = vbi_start.elapsed();
    let (digital, digital_members) =
        admit_digital(archive, staging_dir, &side.cue).map_err(|error| error.context("Redbook"))?;
    let analog = analog::admit(
        archive
            .verify(&side.audio, staging_dir)
            .map_err(|error| error.context("RawAudio"))?,
        skip_pairs,
        digital.lead_out(),
    )
    .map_err(|error| error.context("RawAudio"))?;
    let mut side = SideManifest {
        name: side.name,
        sequence_no: side.sequence_no,
        volume_no: side.volume_no,
        side_no: side.side_no,
        format: side.format,
        digital,
        digital_members,
        analog,
        video,
        vbi_table,
        vbi_indexing_time,
        identity: [0; 32],
    };
    side.identity = side_digest(&side);
    Ok(side)
}

fn admit_digital(
    archive: &mut Archive,
    staging_dir: &Path,
    name: &str,
) -> Result<(CdMedia, Vec<MemberIdentity>), MmiError> {
    let entry = archive.entry(name)?.ok_or_else(|| {
        MmiError::new(
            ErrorKind::ArchiveMember,
            format!("missing CUE member {name:?}"),
        )
    })?;
    if entry.len > EmbeddedCue::MAX_BYTES {
        return Err(MmiError::digital(DiscError::new(
            crate::disc::ErrorKind::BoundExceeded,
            format!(
                "{name}: CUE length {} exceeds {} bytes",
                entry.len,
                EmbeddedCue::MAX_BYTES
            ),
        )));
    }
    let cue_source = archive.verify(name, staging_dir)?;
    let path = Path::new(cue_source.name());
    let cue = EmbeddedCue::parse(
        path,
        &cue_source.bounded_bytes(EmbeddedCue::MAX_BYTES, ErrorKind::DigitalLayout)?,
    )
    .map_err(MmiError::digital)?;
    let names = binary_member_names(archive, &cue, cue_source.name())?;
    let mut sources = vec![cue_source.identity()];
    let mut members = Vec::with_capacity(names.len());
    for name in names {
        let source = archive
            .verify(&name, staging_dir)
            .map_err(|error| error.context(format!("CUE {}", cue_source.name())))?;
        sources.push(source.identity());
        members.push((source.name, source.data));
    }
    let sbi = path.with_extension("sbi");
    if archive.entry(&sbi.to_string_lossy())?.is_some() {
        return Err(MmiError::digital(DiscError::new(
            crate::disc::ErrorKind::UnsupportedFormat,
            format!("{}: unsupported SBI overlay", sbi.display()),
        )));
    }
    let sub = path.with_extension("sub");
    let sub = sub.to_string_lossy();
    let overlay = if let Some(entry) = archive.entry(&sub)? {
        if !entry.len.is_multiple_of(96) || entry.len > EmbeddedCue::MAX_SUBCODE_BYTES {
            return Err(MmiError::digital(DiscError::new(
                crate::disc::ErrorKind::UnsupportedLayout,
                format!("{sub}: invalid .sub overlay length {}", entry.len),
            )));
        }
        let source = archive.verify(&sub, staging_dir)?;
        sources.push(source.identity());
        Some(source.data)
    } else {
        None
    };
    let digital = cue.mount(members, overlay).map_err(MmiError::digital)?;
    Ok((digital, sources))
}

/// Check the total declared extent before hashing or staging any BINARY member.
fn binary_member_names(
    archive: &Archive,
    cue: &EmbeddedCue,
    cue_name: &str,
) -> Result<Vec<String>, MmiError> {
    let parent = cue_name.rsplit_once('/').map(|(parent, _)| parent);
    let mut total = 0u64;
    let mut names = Vec::new();
    for relative in cue.members() {
        let relative = relative.map_err(MmiError::digital)?;
        let name = match parent {
            Some(parent) => format!("{parent}/{relative}"),
            None => relative,
        };
        let len = archive
            .entry(&name)?
            .ok_or_else(|| {
                MmiError::new(
                    ErrorKind::ArchiveMember,
                    format!("CUE {cue_name}: missing ZIP member {name:?}"),
                )
            })?
            .len;
        total = total.saturating_add(len);
        if total > EmbeddedCue::MAX_MEMBER_BYTES {
            return Err(MmiError::digital(DiscError::new(
                crate::disc::ErrorKind::BoundExceeded,
                format!(
                    "CUE {cue_name}: total BINARY length {total} exceeds {} bytes at {name:?}",
                    EmbeddedCue::MAX_MEMBER_BYTES
                ),
            )));
        }
        names.push(name);
    }
    Ok(names)
}

fn side_digest(side: &SideManifest) -> [u8; 32] {
    let mut hash = Identity::new(b"mld-side-v2");
    hash.field(&side.sequence_no.to_le_bytes());
    hash.field(&side.volume_no.to_le_bytes());
    hash.field(&side.side_no.to_le_bytes());
    hash.field(b"LD");
    hash.field(match side.format {
        DiscFormat::Cav => b"CAV",
        DiscFormat::Clv => b"CLV",
    });
    for count in [
        side.video.regions.lead_in,
        side.video.regions.active,
        side.video.regions.lead_out,
    ] {
        hash.field(&count.to_le_bytes());
    }
    // Digital stream length is canonical, independent of CUE and BIN packaging.
    hash.field(&(u64::from(side.digital.lead_out()) * SECTOR_BYTES).to_le_bytes());
    hash.field(&side.digital.identity());
    hash.field(&side.digital.media_digest());
    hash.field(&side.analog.source().len().to_le_bytes());
    hash.field(&side.analog.source().hash);
    hash.field(&side.analog.identity());
    hash.field(&side.analog.media_digest());
    hash.field(&side.video.source.len().to_le_bytes());
    hash.field(&side.video.source.hash);
    hash.field(&side.vbi_table_hash());
    hash.finish()
}

struct Identity(Sha256);

impl Identity {
    fn new(domain: &[u8]) -> Self {
        let mut identity = Self(Sha256::new());
        identity.field(domain);
        identity
    }

    fn field(&mut self, data: &[u8]) {
        self.0.update((data.len() as u64).to_le_bytes());
        self.0.update(data);
    }

    fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

fn verify_identity(expected: [u8; 32], actual: [u8; 32]) -> Result<(), MmiError> {
    if expected == actual {
        Ok(())
    } else {
        Err(MmiError::new(
            ErrorKind::IdentityMismatch,
            format!("expected digest {expected:02x?}, got {actual:02x?}"),
        ))
    }
}

#[cfg(test)]
mod tests;
