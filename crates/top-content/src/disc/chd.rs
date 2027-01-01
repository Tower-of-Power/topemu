// SPDX-License-Identifier: MPL-2.0
//! CHD v5 CD admission and hunk streaming. No container padding, decoder
//! state or cache policy enters disc identity.
//!
//! # Used in
//!
//! Host import of Redump-style CHD v5 images (and `chdman createcd` output)
//! for Mega CD discs and MSU-MD packs. The frame source it publishes feeds
//! `stream.rs`; the timeline it builds is the one in `timeline.rs` /
//! `model.rs`.
//!
//! # Overview
//!
//! Each CHD unit is one frame: 2,352 main bytes, then 96 subcode bytes.
//! Tracks occupy `ceil(FRAMES/4)*4` units (padding units are not disc
//! frames); stored (`V*`) pregaps are part of the track, other pregaps are
//! virtual disc time. Audio is big-endian in CHD and little-endian in BIN;
//! normalize to the canonical little-endian layout. A CHD made from a
//! CUE/BIN produces the same canonical fingerprint as that CUE/BIN when
//! CONTROL flags and subcode agree. The heavy codecs come from the pinned
//! `chd` crate, wrapped here so `top-core` never sees it.
//!
//! # Behaviour and quirks
//!
//! ### 1.2 CHD layout (Redump Mega CD set)
//!
//! **O:** one corpus image, *Lunar - Eternal Blue (Japan) (Demo)*
//! (file SHA-256 `aedd5e9e…7ad1`, header raw SHA-1
//! `632e0ff15100112b11ee9d9be3c0ee82d0836f5d`):
//!
//! - CHD **v5**, compressors `cdlz`, `cdzl`, `cdfl`.
//! - Hunk = 19,584 bytes = 8 frames. Unit = 2,448 bytes (2,352 + 96).
//! - Logical size 41,978,304 = 17,148 frames. Two `CHT2` metadata entries:
//!   - `TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:16457 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0`
//!   - `TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:685 PREGAP:150 PGTYPE:VAUDIO PGSUB:NONE POSTGAP:0`
//! - 16,457 pads to 16,460 and 685 pads to 688, and 16,460 + 688 = 17,148.
//!   This confirms the 4-frame track padding.
//!
//! These rules follow from that layout, from the chdman CD format (MAME,
//! `official` for the tool) and from G's reader (`cdd.c:424–600`,
//! `single-source` for G's interpretation, matched by the observation):
//!
//! ```text
//! | Rule | Contract |
//! | Frame | Each CHD unit is one frame: 2,352 main bytes, then 96 subcode bytes. |
//! | Track order | `CHT2` (or legacy `CHTR`) entries, one per track, in track-number order starting at 1. A missing, duplicate or non-increasing number, or a negative count, is an import error. G stops reading tracks there (`cdd.c:506–508`). We fail closed instead. |
//! | Padding | Each track occupies `ceil(FRAMES / 4) × 4` units in the CHD. The padding units are not disc frames. G `cdd.c:566`. |
//! | Pregap stored | `PGTYPE` starting with `V` means `PREGAP` frames are stored at the start of the track's `FRAMES` (they are part of the file). They become the track's INDEX 00 interval. G `cdd.c:549–557`. |
//! | Pregap not stored | Any other `PGTYPE` means `PREGAP` frames are a virtual gap that occupies disc time but no CHD units. Synthesize it as DC does for a CUE `PREGAP` (silence or a generated data sector, per track type). |
//! | `POSTGAP` | Virtual frames after the track, like CUE `POSTGAP`. G `cdd.c:563`. |
//! | Track types | `MODE1_RAW` (2,352), `MODE1` (2,048 cooked; synthesize sync/header/EDC/ECC), `AUDIO`. `MODE2_RAW` (2,352; the form is read from each sector). `MODE2`, `MODE2_FORM1/2`, `MODE2_FORM_MIX` and others lack sync and header and are refused. |
//! | Audio byte order | **Big-endian** 16-bit samples in CHD, little-endian in BIN. Normalize to the canonical little-endian layout. G `cdd.c:1517–1540` (CHD, "big-endian") versus `:1655–1690` (BIN). |
//! | Subcode | `SUBTYPE:NONE` (the Redump case) means the 96 bytes are absent or zero. Synthesize P/Q with DC `pq-position-v1` exactly as for CUE+BIN. `RW` or `RW_RAW` means the CHD carries subcode. The two layouts are uncited (U-0571). R–W come from the file, converted to the packed form DC uses. P/Q (and CONTROL) come from the file only when the stored Q passes its CRC-16; otherwise keep the synthesized P/Q. Record the provenance. |
//! | Control flags | CHT2 has no PRE/DCP/4CH field. CONTROL is data (4) for data tracks and 0 for audio unless the CHD's own subcode Q says otherwise. A CUE with `FLAGS PRE` and its CHD conversion therefore differ in identity. That is correct: the information is lost in the container. |
//! | Parent CHD | Refused in M2 (`parent` SHA-1 non-zero, or any map entry that references a parent hunk). Redump sets are standalone. |
//! | Header checks | Validate the v5 header (CD codecs `cdlz`, `cdzl`, `cdfl`, `cdzs`, or uncompressed), hunk size a multiple of 2,448 and at most 1 MiB (chdman CD hunks are 19,584 bytes), unit size 2,448, and logical size equal to the sum of padded track units. Bound the map length by the file before it is read. At admission, check every map entry: a compressed hunk needs room for its CD codec header plus data, at most the hunk size plus that header, inside the file; an uncompressed hunk must lie inside the file; a self reference must name an earlier hunk that holds data (no self or parent chain). Refuse the file otherwise. During play, a short read of an uncompressed hunk or a decoder panic is a media fault, never zero-filled data. Verify each decompressed hunk's CRC from the CHD map, and refuse a mismatch (§2.4). |
//! ```
//!
//!
//! ### 1.3 CUE/BIN/ISO alike
//!
//! A CHD made by `chdman createcd` from a CUE/BIN produces the **same
//! canonical fingerprint** (DC `disc-canon-v1`) as that CUE/BIN when CONTROL
//! flags and subcode agree. This holds because gap materialization, padding
//! removal, byte order and P/Q synthesis are all specified above.
//! Equivalence is tested with an authored CUE/BIN and its chdman-built CHD
//! (§6).
//!
//!
//! ### 1.4 CHD reader: crate or our own
//!
//! ```text
//! | Criterion | `chd` 0.4.0 (chd-rs) | Own reader |
//! | Licence | BSD-3-Clause. Default dependencies: `claxon` (Apache-2.0), `flate2` with `zlib-rs` (MIT/Apache-2.0 + Zlib), `lzma-rust2` (Apache-2.0), `zrip` (MIT), `crc`/`bitreader`/`arrayvec`/`text_io` (MIT OR Apache-2.0), `zerocopy` (BSD-2/Apache/MIT), `byteorder` (Unlicense/MIT). All are compatible with MPL-2.0 distribution and need NOTICE attribution only. The GPL-3.0 `rc-chd` is **excluded**. | No new licences. |
//! | Scope | v1–v5, every CD codec (`cdlz`, `cdzl`, `cdfl`, `cdzs`), hunk CRC, metadata access by tag. CHT2 parsing is ours (raw metadata only). | Would have to reimplement LZMA, Deflate, FLAC and Huffman decoders, or depend on the same crates anyway. |
//! | Safety | No `unsafe` in the crate (O, grep). Library code returns `Result` with no `unwrap`/`panic!` outside tests (O). | Ours to audit. |
//! | Determinism | Pure integer decoders. FLAC and LZMA are lossless, so the output is the stored bytes whatever the decoder's internals. | Same. |
//! | Errors | Typed errors for header, codec and CRC. | Ours. |
//! | Precedent | ADR-0001 already lists "CHD (pure-Rust `chd` crate)". | — |
//! ```
//!
//! **Recommendation: use `chd` = "=0.4.0", `default-features = false`,
//! features `std` + `want_subcode` + `want_raw_data_sector` (needed for CD
//! frames) + `verify_block_crc` (hunk CRC checks).** Leave out `fast_lzma`
//! unless it measurably helps, `fast_zstd` (C `zstd-safe`) and `encode`.
//! Pin the version like `symphonia`. Add the dependency rows to the
//! licence/NOTICE check. Wrap it in `top-content` so `top-core` never sees
//! it. Any defect found becomes a local fix or an upstream report decided by
//! the owner (upstream contribution policy).
//!
//!
//! ### GD-ROM track metadata
//!
//! `CHGD` and legacy `CHGT` add a `PAD` count. These units are included
//! in `FRAMES` and advance disc addresses. They are outside the track's
//! program and distinct from the alignment to four units in the file.
//! Disk geometry follows the shared GD-ROM layout in `top-disc/src/chd.rs`.
//! Legacy `CHGT` keeps CDDA in little-endian order. The tool implementation
//! and Flycast agree on the byte order and padding. \[5]
//!
//! # Known unknowns
//!
//! - U-0571 — which of `RW` / `RW_RAW` has which subcode layout (uncited; synthesized P/Q otherwise).
//!
//! # References
//!
//! 1. **MAME** — [chdman documentation, `createcd`/`extractcd`](https://docs.mamedev.org/tools/chdman.html#createcd); `official` for the CHD tool's CD layout options.
//! 2. **G** — Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/cdd.c` CHD reader (track stop, padding, pregap storage, byte order); `single-source` for G's interpretation, matched by the observed Redump layout.
//! 3. **C** — `chd` crate 0.4.0 (SnowflakePowered/chd-rs), BSD-3-Clause, pinned `=0.4.0` with `std` + `want_subcode` + `want_raw_data_sector` + `verify_block_crc` (see the reader-choice note; licence rows in `NOTICE`, GPL-3.0 `rc-chd` excluded).
//! 4. **O** — one corpus CHD observed by hash/metadata only (Lunar - Eternal Blue (Japan) (Demo): file SHA-256 `aedd5e9e…7ad1`, header raw SHA-1 `632e0ff15100112b11ee9d9be3c0ee82d0836f5d`, v5, `cdlz/cdzl/cdfl`, 19,584-byte hunks).
//! 5. [Flycast `core/imgread/chd.cpp`](https://github.com/flyinghead/flycast/blob/b515623c6a88a10b76417891119cbe5c02faee23/core/imgread/chd.cpp)
//!    (GD-ROM metadata and hunk unit offsets);
//!    [MAME `src/tools/chdman.cpp`](https://github.com/mamedev/mame/blob/mame0289/src/tools/chdman.cpp)
//!    (legacy GD-ROM audio swap during conversion);
//!    `top-disc/src/chd.rs` holds the shared disc geometry.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};

use ::chd::map::{CompressionTypeV5, Map, MapEntry};
use ::chd::{Chd, header::Header};
use sha2::{Digest, Sha256};
use top_activity::activity;
use top_core::{
    EvidenceHasher, Frame, FrameSource, IndexEvidence, MainChannelEvidence, MediaFault,
    SectorEvidence, SectorEvidenceSource, SectorKind, SubcodeEvidence, q_position_index,
};

use super::super::{
    Anomalies, BuiltTrack, CANCEL_STRIDE, CANON_SCHEMA, CdToc, DiscError, ErrorKind, File,
    ImportOptions, Path, PathBuf, Read, ResidentDisc, SECTOR, changed, checked, coding,
    ensure_running, identity_step, io_at, manifest,
};
use super::{CachedIdentity, StreamOptions, read_identity_cache, write_identity_cache};
use crate::disc::gdi::{GDROM_SCHEMA, gdrom_built_disc};
use crate::disc::model::{BuiltDisc, FileRecord, IndexPoint};
use crate::disc::preload::{ImageReader, RamBytes};
use crate::disc::stream::{DataTrackHasher, DataTrackHashes, FRAME_CACHE_BYTES};
use top_disc::{GD_LEAD_OUT_LIMIT, GdChdTrack, gdrom_chd_layout};

const UNIT: u32 = 2448;
const MAX_FRAMES: u32 = 450_000;
// chdman CD hunks are 8 units (19,584 bytes); 1 MiB leaves ample headroom.
const MAX_HUNK: u32 = (1024 * 1024 / UNIT) * UNIT;
const CHSE: u32 = u32::from_be_bytes(*b"CHSE");
const CHT2: u32 = u32::from_be_bytes(*b"CHT2");
const CHTR: u32 = u32::from_be_bytes(*b"CHTR");
const CHGD: u32 = u32::from_be_bytes(*b"CHGD");
const CHGT: u32 = u32::from_be_bytes(*b"CHGT");

#[derive(Clone, Copy)]
enum Main {
    Raw,
    Cooked,
    Audio,
    // Last: the discriminants are part of the identity cache key.
    Mode2Raw,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sub {
    None,
    Channels,
    Packed,
}
#[derive(Clone)]
struct Track {
    main: Main,
    sub: Sub,
    gap_main: Main,
    gap_sub: Sub,
    swap_audio: bool,
}

// Validate allocation-driving fields before the dependency allocates a map or
// decoder buffer. The map is bounded by the maximum disc length and hunk count.
fn header(file: &mut (impl Read + Seek), path: &Path) -> Result<Header, DiscError> {
    file.seek(SeekFrom::Start(0)).map_err(|e| io_at(path, &e))?;
    let mut raw = [0; 124];
    file.read_exact(&mut raw).map_err(|e| io_at(path, &e))?;
    if &raw[..8] != b"MComprHD"
        || raw[8..12] != 124u32.to_be_bytes()
        || raw[12..16] != 5u32.to_be_bytes()
    {
        return Err(invalid(
            path,
            "invalid header; only CHD v5 (124 bytes) is supported",
        ));
    }
    if raw[104..124] != [0; 20] {
        return Err(invalid(path, "parent CHD is unsupported"));
    }
    let hunk = u32::from_be_bytes(raw[56..60].try_into().expect("hunk size"));
    let unit = u32::from_be_bytes(raw[60..64].try_into().expect("unit size"));
    let logical = u64::from_be_bytes(raw[32..40].try_into().expect("logical size"));
    if unit != UNIT
        || hunk == 0
        || hunk > MAX_HUNK
        || !hunk.is_multiple_of(UNIT)
        || logical == 0
        || !logical.is_multiple_of(u64::from(UNIT))
        || logical > u64::from(GD_LEAD_OUT_LIMIT + 99 * 3) * u64::from(UNIT)
    {
        return Err(invalid(
            path,
            "invalid CD unit, hunk or logical size (hunk must be at most 1 MiB)",
        ));
    }
    file.seek(SeekFrom::Start(0)).map_err(|e| io_at(path, &e))?;
    let h = Header::try_read_header(file).map_err(|e| invalid(path, e))?;
    let Header::V5Header(v5) = &h else {
        unreachable!("v5 prefix checked");
    };
    for codec in v5.compression {
        if ![
            0,
            u32::from_be_bytes(*b"cdlz"),
            u32::from_be_bytes(*b"cdzl"),
            u32::from_be_bytes(*b"cdfl"),
            u32::from_be_bytes(*b"cdzs"),
        ]
        .contains(&codec)
        {
            return Err(invalid(
                path,
                "unsupported CHD codec (expected cdlz/cdzl/cdfl/cdzs)",
            ));
        }
    }
    let len = file.seek(SeekFrom::End(0)).map_err(|e| io_at(path, &e))?;
    if v5.map_offset < 124 || v5.map_offset >= len || v5.meta_offset < 124 || v5.meta_offset >= len
    {
        return Err(invalid(path, "map or metadata offset outside CHD"));
    }
    // Bound the map before the dependency allocates it from untrusted lengths.
    let available = len - v5.map_offset;
    let map_len = map_bytes(file, path, &h, available)?;
    if map_len > available {
        return Err(invalid(path, "map length exceeds the CHD file"));
    }
    Ok(h)
}

// Total on-disk map length (including the compressed-map header). Compressed
// map data is bounded by its file room and by a generous per-hunk ceiling.
fn map_bytes(
    file: &mut (impl Read + Seek),
    path: &Path,
    h: &Header,
    available: u64,
) -> Result<u64, DiscError> {
    let hunks = u64::from(h.hunk_count());
    if !h.is_compressed() {
        return Ok(hunks * 4);
    }
    if available < 16 {
        return Err(invalid(path, "compressed map header outside CHD"));
    }
    file.seek(SeekFrom::Start(map_offset(h)))
        .map_err(|e| io_at(path, &e))?;
    let mut raw = [0; 16];
    file.read_exact(&mut raw).map_err(|e| io_at(path, &e))?;
    let length = u64::from(u32::from_be_bytes(raw[..4].try_into().expect("map length")));
    if length > available - 16 || length > 4096 + hunks * 24 {
        return Err(invalid(path, "compressed map length exceeds the CHD file"));
    }
    Ok(16 + length)
}

fn map_offset(h: &Header) -> u64 {
    match h {
        Header::V5Header(v5) => v5.map_offset,
        _ => 0,
    }
}
// SHA-256 over raw metadata entries and raw map bytes. The v5 header SHA-1 is
// never verified by the reader, and uncompressed maps carry no CRC, so the
// identity cache binds these bytes directly (`crates/top-core/src/mcd/mod.rs` §2.5).
fn structure(
    file: &mut (impl Read + Seek),
    path: &Path,
    h: &Header,
) -> Result<[u8; 32], DiscError> {
    let (_, meta) = metadata(file, path, h)?;
    let at = map_offset(h);
    let len = file.seek(SeekFrom::End(0)).map_err(|e| io_at(path, &e))?;
    let map_len = map_bytes(file, path, h, len.saturating_sub(at))?;
    let mut map = vec![0; usize::try_from(map_len).expect("bounded map")];
    file.seek(SeekFrom::Start(at))
        .map_err(|e| io_at(path, &e))?;
    file.read_exact(&mut map).map_err(|e| io_at(path, &e))?;
    let mut hash = Sha256::new();
    hash.update(b"metadata\0");
    hash.update((meta.len() as u64).to_le_bytes());
    hash.update(&meta);
    hash.update(b"map\0");
    hash.update(map_len.to_le_bytes());
    hash.update(&map);
    Ok(hash.finalize().into())
}

// Every map entry is checked before any hunk is read. The dependency recurses
// on self references without a cycle check and slices compressed input by
// untrusted lengths, so the map is refused at admission rather than trusted.
#[derive(Clone, Copy, Debug)]
enum Entry {
    Codec { slot: u8, offset: u64, length: u32 },
    Stored { offset: u64 },
    Zero,
    Copy { hunk: u64 },
    Parent,
    Other(u8),
}
fn entries(map: &Map) -> Vec<Entry> {
    map.iter()
        .map(|entry| match entry {
            MapEntry::V5Compressed(e) => match e.hunk_type() {
                Ok(
                    t @ (CompressionTypeV5::CompressionType0
                    | CompressionTypeV5::CompressionType1
                    | CompressionTypeV5::CompressionType2
                    | CompressionTypeV5::CompressionType3),
                ) => Entry::Codec {
                    slot: t as u8,
                    offset: e.block_offset(),
                    length: e.block_size(),
                },
                Ok(CompressionTypeV5::CompressionNone) => Entry::Stored {
                    offset: e.block_offset(),
                },
                Ok(CompressionTypeV5::CompressionSelf) => Entry::Copy {
                    hunk: e.block_offset(),
                },
                Ok(CompressionTypeV5::CompressionParent) => Entry::Parent,
                Ok(other) => Entry::Other(other as u8),
                Err(_) => Entry::Other(u8::MAX),
            },
            MapEntry::V5Uncompressed(e) if e.block_offset() == 0 => Entry::Zero,
            MapEntry::V5Uncompressed(e) => Entry::Stored {
                offset: e.block_offset(),
            },
            MapEntry::LegacyEntry(_) => Entry::Other(u8::MAX),
        })
        .collect()
}
fn validate_map(entries: &[Entry], hunk: u32, codecs: [u32; 4], size: u64) -> Result<(), String> {
    let frames = hunk / UNIT;
    let header = frames.div_ceil(8) + if hunk < 65536 { 2 } else { 3 };
    for (i, entry) in entries.iter().enumerate() {
        let bad = |why: &str| Err(format!("map entry {i}: {why}"));
        match *entry {
            Entry::Codec {
                slot,
                offset,
                length,
            } => {
                if codecs[usize::from(slot)] == 0 {
                    return bad("codec slot is empty");
                }
                if length <= header || length > hunk + header {
                    return bad("compressed length outside the CD codec bounds");
                }
                if offset < 124 || offset.saturating_add(u64::from(length)) > size {
                    return bad("compressed hunk outside CHD");
                }
            }
            Entry::Stored { offset } => {
                if offset < 124 || offset.saturating_add(u64::from(hunk)) > size {
                    return bad("uncompressed hunk outside CHD");
                }
            }
            Entry::Zero => {}
            Entry::Copy { hunk: target } => {
                let target = usize::try_from(target).unwrap_or(usize::MAX);
                if target >= i
                    || !matches!(entries[target], Entry::Codec { .. } | Entry::Stored { .. })
                {
                    return bad("self reference must name an earlier stored hunk");
                }
            }
            Entry::Parent => return bad("parent hunk reference is unsupported"),
            Entry::Other(kind) => return bad(&format!("unsupported hunk type {kind}")),
        }
    }
    Ok(())
}
// Uncompressed data, read directly from the file, must fill the hunk.
fn plain(entries: &[Entry], block: u32) -> bool {
    match entries.get(block as usize) {
        Some(Entry::Stored { .. }) => true,
        Some(Entry::Copy { hunk }) => {
            matches!(
                entries.get(usize::try_from(*hunk).unwrap_or(usize::MAX)),
                Some(Entry::Stored { .. })
            )
        }
        _ => false,
    }
}
fn open_chd(
    path: &Path,
    size: u64,
    header_sha1: [u8; 20],
    shape: [u8; 32],
    ram: Option<&Arc<RamBytes>>,
) -> Result<(Chd<ImageReader>, Vec<Entry>), DiscError> {
    let mut file = match ram {
        Some(data) => ImageReader::memory(data.clone()),
        None => ImageReader::File(File::open(path).map_err(|e| io_at(path, &e))?),
    };
    let h = header(&mut file, path)?;
    if h.sha1() != Some(header_sha1)
        || file.seek(SeekFrom::End(0)).map_err(|e| io_at(path, &e))? != size
        || structure(&mut file, path, &h)? != shape
    {
        return Err(changed(path, "CHD identity changed since admission"));
    }
    decode_map(file, path, &h, size)
}

fn decode_map(
    file: ImageReader,
    path: &Path,
    h: &Header,
    size: u64,
) -> Result<(Chd<ImageReader>, Vec<Entry>), DiscError> {
    let Header::V5Header(v5) = h else {
        unreachable!("v5 checked");
    };
    let codecs = v5.compression;
    let chd = Chd::open(file, None).map_err(|e| invalid(path, format!("open map: {e}")))?;
    let list = entries(chd.map());
    if list.len() != h.hunk_count() as usize {
        return Err(invalid(path, "map entry count differs from hunk count"));
    }
    validate_map(&list, h.hunk_size(), codecs, size).map_err(|e| invalid(path, e))?;
    Ok((chd, list))
}

// Read metadata with bounds before allocating values. Do not rely on an
// unbounded linked-list iterator for untrusted metadata lengths or cycles.
type Metadata = (Vec<(u32, String)>, Vec<u8>);
fn metadata(file: &mut (impl Read + Seek), path: &Path, h: &Header) -> Result<Metadata, DiscError> {
    let mut at = h.meta_offset().unwrap_or(0);
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    let mut bytes = Vec::new();
    let mut format = None;
    let mut track_count = 0;
    while at != 0 {
        if seen.len() >= 256 || !seen.insert(at) {
            return Err(invalid(path, "too many metadata entries or metadata cycle"));
        }
        file.seek(SeekFrom::Start(at))
            .map_err(|e| io_at(path, &e))?;
        let mut raw = [0; 16];
        file.read_exact(&mut raw).map_err(|e| io_at(path, &e))?;
        bytes.extend_from_slice(&raw);
        let tag = u32::from_be_bytes(raw[..4].try_into().expect("tag"));
        let length = u32::from_be_bytes([0, raw[5], raw[6], raw[7]]);
        at = u64::from_be_bytes(raw[8..].try_into().expect("metadata offset"));
        if !matches!(tag, CHT2 | CHTR | CHSE | CHGD | CHGT) {
            continue;
        }
        if length > 1024 {
            return Err(invalid(path, "oversized CHD track or session metadata"));
        }
        if tag != CHSE {
            if track_count >= 99 || format.is_some_and(|first| first != tag) {
                return Err(invalid(
                    path,
                    "too many tracks or mixed track metadata formats",
                ));
            }
            track_count += 1;
            format = Some(tag);
        }
        let mut value = vec![0; length as usize];
        file.read_exact(&mut value).map_err(|e| io_at(path, &e))?;
        bytes.extend_from_slice(&value);
        let text = std::str::from_utf8(&value)
            .map_err(|e| invalid(path, e))?
            .trim_end_matches('\0');
        entries.push((tag, text.to_owned()));
    }
    Ok((entries, bytes))
}

fn layout(
    file: &mut (impl Read + Seek),
    path: &Path,
    h: &Header,
) -> Result<(BuiltDisc, Vec<Track>), DiscError> {
    use crate::disc::session::{SessionDiagnostic, SessionMarkers};
    let rows = metadata(file, path, h)?.0;
    if let Some((tag, _)) = rows.iter().find(|(tag, _)| matches!(*tag, CHGD | CHGT)) {
        return gdrom_layout(path, h, &rows, *tag == CHGT);
    }
    let mut built = BuiltDisc::default();
    let mut tracks = Vec::new();
    let mut stored = 0;
    let mut markers = SessionMarkers::default();
    for (tag, text) in rows {
        let fields = fields(path, &text)?;
        if tag == CHSE {
            if fields.len() != 1 {
                return Err(invalid(path, "CHSE requires a single SESSION field"));
            }
            let next = u8::try_from(tracks.len() + 1).expect("bounded CHD tracks");
            markers
                .declare(field(path, &fields, "SESSION")?, next)
                .map_err(|reason| invalid(path, reason))?;
            continue;
        }
        let number = count(path, &fields, "TRACK")?;
        if number != u32::try_from(tracks.len()).expect("bounded tracks") + 1 {
            return Err(invalid(
                path,
                "missing, duplicate or out-of-order CHD track",
            ));
        }
        let number = u8::try_from(number).expect("bounded track");
        markers.track(number);
        let (track, format) = parse_track(path, tag, &fields, number, built.lead_out, stored)?;
        built.lead_out = checked(track.start, track.sectors())?;
        // The provisional first pregap may be replaced by catalogue geometry.
        if built.lead_out >= MAX_FRAMES + 150 {
            return Err(invalid(path, "lead-out exceeds CD timeline bound"));
        }
        let frames = track.stored_gap + track.program;
        stored = checked(stored, frames.div_ceil(4) * 4)?;
        built.tracks.push(track);
        tracks.push(format);
    }
    if tracks.is_empty() || u64::from(stored) * u64::from(UNIT) != h.logical_bytes() {
        return Err(invalid(
            path,
            "logical size does not match padded CD track frames",
        ));
    }
    built.markers = markers.finish().map_err(|reason| invalid(path, reason))?;
    if built.tracks.len() > 1 && built.tracks.iter().all(|track| !track.data) {
        built.session_diagnostic = SessionDiagnostic::MissingLayout;
    }
    Ok((built, tracks))
}

fn parse_track(
    path: &Path,
    tag: u32,
    fields: &BTreeMap<&str, &str>,
    number: u8,
    start: u32,
    stored: u32,
) -> Result<(BuiltTrack, Track), DiscError> {
    let main = main_type(path, field(path, fields, "TYPE")?)?;
    let sub = sub_type(path, field(path, fields, "SUBTYPE")?)?;
    let frames = count(path, fields, "FRAMES")?;
    let (gap, gap_main, gap_sub, stored_gap, postgap) = if tag == CHT2 {
        let gap = count(path, fields, "PREGAP")?;
        let pgtype = field(path, fields, "PGTYPE")?;
        // "V" marks a pregap stored in the CHD. A virtual gap is
        // synthesized from the track type, so its PGTYPE is unused.
        let stored_gap = pgtype.starts_with('V');
        (
            gap,
            match pgtype.strip_prefix('V') {
                Some(kind) => main_type(path, kind)?,
                None => main,
            },
            sub_type(path, field(path, fields, "PGSUB")?)?,
            stored_gap,
            count(path, fields, "POSTGAP")?,
        )
    } else {
        (0, main, sub, false, 0)
    };
    let stored_gap = if stored_gap { gap } else { 0 };
    let declared_pregap = (stored_gap == 0 && gap != 0).then_some(gap);
    let pregap = if number == 1 && stored_gap == 0 && gap == 0 {
        150
    } else if stored_gap == 0 {
        gap
    } else {
        0
    };
    if frames <= stored_gap || frames > MAX_FRAMES || gap > MAX_FRAMES || postgap > MAX_FRAMES {
        return Err(invalid(
            path,
            format!("track {number:02} has an empty program or oversized gap"),
        ));
    }
    let index_one = checked(checked(start, pregap)?, stored_gap)?;
    let program = frames - stored_gap;
    let mut indices = Vec::new();
    if pregap != 0 || stored_gap != 0 {
        indices.push(IndexPoint {
            number: 0,
            absolute: start,
        });
    }
    indices.push(IndexPoint {
        number: 1,
        absolute: index_one,
    });
    let data = !matches!(main, Main::Audio);
    let track = BuiltTrack {
        number,
        control: if data { 4 } else { 0 },
        data,
        mode2: matches!(main, Main::Mode2Raw),
        start,
        index_one,
        indices,
        pregap,
        declared_pregap,
        virtual_status: top_core::CdRawStatus::Synthesized,
        stored_gap,
        program,
        postgap,
        file_index: 0,
        stored_frame: stored,
    };
    let format = Track {
        main,
        sub,
        gap_main,
        gap_sub,
        swap_audio: true,
    };
    Ok((track, format))
}

fn gdrom_layout(
    path: &Path,
    h: &Header,
    rows: &[(u32, String)],
    legacy: bool,
) -> Result<(BuiltDisc, Vec<Track>), DiscError> {
    let mut geometry = Vec::new();
    let mut formats = Vec::new();
    let mut stored = 0;
    for (tag, text) in rows {
        let fields = fields(path, text)?;
        if *tag == CHSE {
            return Err(invalid(
                path,
                "GD-ROM density geometry already declares the sessions",
            ));
        }
        let number = count(path, &fields, "TRACK")?;
        if number != u32::try_from(geometry.len()).expect("bounded CHD tracks") + 1 {
            return Err(invalid(
                path,
                "missing, duplicate or out-of-order GD-ROM track",
            ));
        }
        let main = main_type(path, field(path, &fields, "TYPE")?)?;
        let pgtype = field(path, &fields, "PGTYPE")?.strip_prefix('V');
        let row = GdChdTrack {
            frames: count(path, &fields, "FRAMES")?,
            pad: count(path, &fields, "PAD")?,
            pregap: count(path, &fields, "PREGAP")?,
            stored_pregap: pgtype.is_some(),
            postgap: count(path, &fields, "POSTGAP")?,
            data: !matches!(main, Main::Audio),
        };
        if row.frames > GD_LEAD_OUT_LIMIT
            || row.pregap > GD_LEAD_OUT_LIMIT
            || row.postgap > GD_LEAD_OUT_LIMIT
            || row.program().is_none()
        {
            return Err(invalid(
                path,
                "GD-ROM track has an empty program or oversized extent",
            ));
        }
        geometry.push(row);
        formats.push(Track {
            main,
            sub: sub_type(path, field(path, &fields, "SUBTYPE")?)?,
            gap_main: pgtype.map_or(Ok(main), |kind| main_type(path, kind))?,
            gap_sub: sub_type(path, field(path, &fields, "PGSUB")?)?,
            swap_audio: !legacy,
        });
        stored = checked(stored, row.frames.div_ceil(4) * 4)?;
    }
    if u64::from(stored) * u64::from(UNIT) != h.logical_bytes() {
        return Err(invalid(
            path,
            "logical size does not match padded GD-ROM track frames",
        ));
    }
    let toc =
        gdrom_chd_layout(&geometry).map_err(|error| invalid(path, format_args!("{error:?}")))?;
    let mut built = gdrom_built_disc(&toc);
    let mut offset = 0;
    for (track, row) in built.tracks.iter_mut().zip(geometry) {
        let stored_gap = if row.stored_pregap { row.pregap } else { 0 };
        track.pregap = track.pregap.checked_sub(stored_gap).ok_or_else(|| {
            invalid(
                path,
                "stored GD-ROM pregap extends outside the density area",
            )
        })?;
        track.stored_gap = stored_gap;
        track.stored_frame = offset;
        track.postgap = row.postgap;
        track.program -= row.postgap;
        offset += row.frames.div_ceil(4) * 4;
    }
    for (track, format) in built.tracks.iter_mut().zip(&formats) {
        track.mode2 = matches!(format.main, Main::Mode2Raw);
    }
    Ok((built, formats))
}

fn validate_legacy_layout(source: &Source, ready: bool) -> Result<(), DiscError> {
    let path = &source.path;
    let built = &source.built;
    if !built.sessions.is_empty() {
        return Ok(());
    }
    if built.lead_out >= MAX_FRAMES {
        return Err(invalid(path, "lead-out exceeds CD timeline bound"));
    }
    if ready {
        return Ok(());
    }
    if built.tracks[0].index_one != 150 {
        return Err(invalid(
            path,
            "track 01 requires an absent or 150-frame virtual pregap",
        ));
    }
    if built.tracks[0].stored_gap != 0 {
        return Err(invalid(path, "legacy track 01 cannot have a stored pregap"));
    }
    Ok(())
}

fn fields<'a>(path: &Path, text: &'a str) -> Result<BTreeMap<&'a str, &'a str>, DiscError> {
    let mut out = BTreeMap::new();
    for token in text.split_ascii_whitespace() {
        let (name, value) = token
            .split_once(':')
            .ok_or_else(|| invalid(path, "malformed track metadata"))?;
        if out.insert(name, value).is_some() {
            return Err(invalid(path, "duplicate track metadata field"));
        }
    }
    Ok(out)
}
fn field<'a>(
    path: &Path,
    fields: &BTreeMap<&str, &'a str>,
    name: &str,
) -> Result<&'a str, DiscError> {
    fields
        .get(name)
        .copied()
        .ok_or_else(|| invalid(path, format!("missing {name} field")))
}
fn count(path: &Path, fields: &BTreeMap<&str, &str>, name: &str) -> Result<u32, DiscError> {
    field(path, fields, name)?
        .parse::<u32>()
        .map_err(|_| invalid(path, format!("negative or invalid {name} count")))
}
fn main_type(path: &Path, value: &str) -> Result<Main, DiscError> {
    match value {
        "MODE1_RAW" => Ok(Main::Raw),
        "MODE1" => Ok(Main::Cooked),
        "MODE2_RAW" => Ok(Main::Mode2Raw),
        "AUDIO" => Ok(Main::Audio),
        _ => Err(invalid(
            path,
            format!("unsupported CHD track type {value}; Mode 2 needs MODE2_RAW"),
        )),
    }
}
fn sub_type(path: &Path, value: &str) -> Result<Sub, DiscError> {
    match value {
        "NONE" => Ok(Sub::None),
        "RW" => Ok(Sub::Channels),
        "RW_RAW" => Ok(Sub::Packed),
        _ => Err(invalid(path, format!("unsupported CHD subcode {value}"))),
    }
}
fn invalid(path: &Path, reason: impl std::fmt::Display) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedFormat,
        format!("{}: CHD: {reason}", path.display()),
    )
}

struct Decoder {
    chd: Chd<ImageReader>,
    entries: Vec<Entry>,
    compressed: Vec<u8>,
}
#[derive(Default)]
struct Hunks {
    decoder: Option<Decoder>,
    blocks: BTreeMap<u32, Arc<Vec<u8>>>,
    lru: VecDeque<u32>,
    bytes: usize,
}
struct Source {
    ram: Option<Arc<RamBytes>>,
    path: PathBuf,
    size: u64,
    header_sha1: [u8; 20],
    shape: [u8; 32],
    hunk_bytes: u32,
    built: BuiltDisc,
    tracks: Vec<Track>,
    cache: Mutex<Hunks>,
    fingerprint: [u8; 32],
    digest: [u8; 32],
    evidence_digest: [u8; 32],
    data_track: DataTrackHashes,
    sidecar: Option<Arc<top_disc::subchannel::Sidecar>>,
}
impl Source {
    /// Own a validated decoder for a short use. It has no launch identity, and
    /// a read failure ends the use before there can be another hunk request.
    fn transient(
        file: File,
        path: &Path,
        h: &Header,
        size: u64,
        built: BuiltDisc,
        tracks: Vec<Track>,
    ) -> Result<Self, DiscError> {
        let (chd, entries) = decode_map(ImageReader::File(file), path, h, size)?;
        Ok(Self {
            ram: None,
            path: path.to_owned(),
            size,
            header_sha1: h.sha1().expect("v5 SHA-1"),
            shape: [0; 32],
            hunk_bytes: h.hunk_size(),
            built,
            tracks,
            cache: Mutex::new(Hunks {
                decoder: Some(Decoder {
                    chd,
                    entries,
                    compressed: Vec::new(),
                }),
                ..Hunks::default()
            }),
            fingerprint: [0; 32],
            digest: [0; 32],
            evidence_digest: [0; 32],
            data_track: DataTrackHashes::default(),
            sidecar: None,
        })
    }

    fn restore_sessions(&mut self, options: &ImportOptions<'_>) -> Result<(), DiscError> {
        if self.built.density.is_none() {
            let mut resolved = self.built.clone();
            options
                .session_catalogue()
                .restore(&self.path, &mut resolved, false, |built| {
                    hash_tracks(self, built, options)
                })?;
            self.built = resolved;
        }
        Ok(())
    }

    fn admit_cdi_ready(&mut self) -> Result<bool, DiscError> {
        use crate::disc::family::cdi;

        let track = &self.built.tracks[0];
        if track.data || track.pregap != 0 || !self.built.sessions.is_empty() {
            return Ok(false);
        }
        let Some(prefix) = cdi::ready_prefix(track.stored_gap, None, |frame| {
            self.frame(frame)
                .map(|frame| frame.raw)
                .map_err(|error| crate::disc::family::read_error(&error))
        })?
        else {
            return Ok(false);
        };
        if prefix != 0 {
            self.built.tracks[0].pregap = prefix;
            self.built.tracks[0].virtual_status = top_core::CdRawStatus::Unavailable;
            for track in &mut self.built.tracks {
                if track.number != 1 {
                    track.start += prefix;
                }
                track.index_one += prefix;
                for point in &mut track.indices {
                    point.absolute += prefix;
                }
            }
            self.built.lead_out += prefix;
        }
        Ok(true)
    }

    fn fault(&self, frame: u32, reason: impl std::fmt::Display) -> MediaFault {
        MediaFault {
            frame,
            container: "CHD".into(),
            path: self.path.display().to_string(),
            code: 1,
            reason: reason.to_string(),
        }
    }
    // A panic while holding the lock (outside the decode backstop) must not
    // poison every later read; recover with an empty cache and no decoder.
    fn lock(&self) -> MutexGuard<'_, Hunks> {
        self.cache.lock().unwrap_or_else(|poisoned| {
            let mut cache = poisoned.into_inner();
            *cache = Hunks::default();
            self.cache.clear_poison();
            cache
        })
    }
    fn hunk(&self, frame: u32, unit: u32) -> Result<Arc<Vec<u8>>, MediaFault> {
        let block = unit / (self.hunk_bytes / UNIT);
        let mut cache = self.lock();
        if let Some(bytes) = cache.blocks.get(&block).cloned() {
            if cache.lru.back() != Some(&block) {
                cache.lru.retain(|&key| key != block);
                cache.lru.push_back(block);
            }
            return Ok(bytes);
        }
        let result = (|| {
            if cache.decoder.is_none() {
                let (chd, entries) = open_chd(
                    &self.path,
                    self.size,
                    self.header_sha1,
                    self.shape,
                    self.ram.as_ref(),
                )
                .map_err(|e| self.fault(frame, e.detail()))?;
                cache.decoder = Some(Decoder {
                    chd,
                    entries,
                    compressed: Vec::new(),
                });
            }
            let decoder = cache.decoder.as_mut().expect("opened CHD");
            let mut bytes = vec![0; self.hunk_bytes as usize];
            // Backstop: a decoder panic on malformed input is a media fault.
            let read = catch_unwind(AssertUnwindSafe(|| {
                decoder
                    .chd
                    .hunk(block)
                    .and_then(|mut h| h.read_hunk_in(&mut decoder.compressed, &mut bytes))
            }))
            .map_err(|_| self.fault(frame, format!("hunk {block}: decoder panicked")))?
            .map_err(|e| self.fault(frame, format!("hunk {block}: {e}")))?;
            if plain(&decoder.entries, block) && read != bytes.len() {
                return Err(self.fault(
                    frame,
                    format!("hunk {block}: short read ({read} of {} bytes)", bytes.len()),
                ));
            }
            Ok(Arc::new(bytes))
        })();
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error) => {
                cache.decoder = None;
                return Err(error);
            }
        };
        while cache.bytes + bytes.len() > FRAME_CACHE_BYTES {
            let oldest = cache.lru.pop_front().expect("bounded cache");
            cache.bytes -= cache.blocks.remove(&oldest).expect("LRU key").len();
        }
        cache.bytes += bytes.len();
        cache.lru.push_back(block);
        cache.blocks.insert(block, bytes.clone());
        Ok(bytes)
    }
    fn stored_subcode(&self, frame: u32, unit: u32, sub: Sub) -> Result<[u8; 96], MediaFault> {
        let bytes = self.hunk(frame, unit)?;
        let at = (unit % (self.hunk_bytes / UNIT) * UNIT) as usize + SECTOR;
        Ok(pack_sub(&bytes[at..at + 96], sub))
    }
    fn frame(&self, frame: u32) -> Result<Frame, MediaFault> {
        self.frame_with_evidence(frame).map(|(frame, _)| frame)
    }
    fn evidence_only(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        if self.built.gap_at(frame) {
            return Ok(crate::disc::stream::session_gap_evidence());
        }
        let index = self
            .built
            .tracks
            .partition_point(|t| t.start <= frame)
            .wrapping_sub(1);
        let t = self
            .built
            .tracks
            .get(index)
            .filter(|_| frame < self.built.lead_out)
            .ok_or_else(|| self.fault(frame, "frame outside timeline"))?;
        let format = &self.tracks[index];
        let stored = frame >= t.start + t.pregap && frame < t.index_one + t.program;
        let in_gap = frame < t.index_one;
        let main = if in_gap { format.gap_main } else { format.main };
        let sub = if in_gap { format.gap_sub } else { format.sub };
        let main_ev = if frame < t.start + t.pregap
            && t.virtual_status == top_core::CdRawStatus::Unavailable
        {
            MainChannelEvidence::Unknown
        } else if !stored {
            MainChannelEvidence::VirtualGap
        } else if matches!(main, Main::Cooked) {
            MainChannelEvidence::ReconstructedCooked
        } else {
            MainChannelEvidence::SuppliedRaw
        };
        let sub_ev = if stored && sub != Sub::None {
            let unit = t.stored_frame + frame - t.start - t.pregap;
            let raw_sub = self.stored_subcode(frame, unit, sub)?;
            let q = q_channel(&raw_sub);
            if q_valid(&raw_sub) {
                SubcodeEvidence::SuppliedValidQ(q)
            } else {
                SubcodeEvidence::SuppliedInvalidQ(q)
            }
        } else {
            SubcodeEvidence::Synthesized
        };
        let idx_ev = index_evidence(t, frame, stored, sub_ev);
        Ok(SectorEvidence {
            main: main_ev,
            subcode: sub_ev,
            index: idx_ev,
        })
    }
    fn frame_with_evidence(&self, frame: u32) -> Result<(Frame, SectorEvidence), MediaFault> {
        if self.built.gap_at(frame) {
            return Ok((
                Frame::default(),
                crate::disc::stream::session_gap_evidence(),
            ));
        }
        let index = self
            .built
            .tracks
            .partition_point(|t| t.start <= frame)
            .wrapping_sub(1);
        let t = self
            .built
            .tracks
            .get(index)
            .filter(|_| frame < self.built.lead_out)
            .ok_or_else(|| self.fault(frame, "frame outside timeline"))?;
        let format = &self.tracks[index];
        let stored = frame >= t.start + t.pregap && frame < t.index_one + t.program;
        let in_gap = frame < t.index_one;
        let main = if in_gap { format.gap_main } else { format.main };
        let sub = if in_gap { format.gap_sub } else { format.sub };
        // A stored pregap is labelled by its PGTYPE; a virtual one by its track.
        let audio = if stored {
            matches!(main, Main::Audio)
        } else {
            !t.data
        };
        let main_ev = if frame < t.start + t.pregap
            && t.virtual_status == top_core::CdRawStatus::Unavailable
        {
            MainChannelEvidence::Unknown
        } else if !stored {
            MainChannelEvidence::VirtualGap
        } else if matches!(main, Main::Cooked) {
            MainChannelEvidence::ReconstructedCooked
        } else {
            MainChannelEvidence::SuppliedRaw
        };
        let mut sub_ev = SubcodeEvidence::Synthesized;
        let mut raw = [0; SECTOR];
        let gd = self.built.density.is_some();
        let mut subcode = if gd {
            coding::gdrom_subcode(&self.built.tracks, frame)
        } else {
            coding::subcode(&self.built.tracks, frame)
        }
        .map_err(|e| self.fault(frame, e))?;
        if stored {
            let unit = t.stored_frame + frame - t.start - t.pregap;
            let bytes = self.hunk(frame, unit)?;
            let at = (unit % (self.hunk_bytes / UNIT) * UNIT) as usize;
            match main {
                Main::Raw | Main::Mode2Raw | Main::Audio => {
                    raw = raw_bin(&bytes[at..at + SECTOR], main, format.swap_audio);
                }
                Main::Cooked => {
                    raw = self.cook_mode1(&bytes[at..at + 2048], frame)?;
                }
            }
            if sub != Sub::None {
                let packed = pack_sub(&bytes[at + SECTOR..at + UNIT as usize], sub);
                let q = q_channel(&packed);
                sub_ev = if q_valid(&packed) {
                    SubcodeEvidence::SuppliedValidQ(q)
                } else {
                    SubcodeEvidence::SuppliedInvalidQ(q)
                };
                subcode = merge_sub(&subcode, &packed);
            }
        } else if t.data {
            raw = if !gd {
                coding::virtual_data(frame, t.mode2).map_err(|e| self.fault(frame, e))?
            } else if t.mode2 {
                coding::virtual_mode2(top_disc::gdrom_msf(frame))
            } else {
                self.cook_mode1(&[0; 2048], frame)?
            };
        }
        if let Some(sidecar) = &self.sidecar {
            sidecar.apply(frame, &mut subcode);
        }
        let evidence = SectorEvidence {
            main: main_ev,
            subcode: sub_ev,
            index: index_evidence(t, frame, stored, sub_ev),
        };
        Ok((
            Frame {
                raw,
                subcode,
                kind: if audio {
                    SectorKind::Audio
                } else {
                    SectorKind::Mode1
                },
            },
            evidence,
        ))
    }

    fn cook_mode1(&self, bytes: &[u8], frame: u32) -> Result<[u8; SECTOR], MediaFault> {
        if self.built.density.is_some() {
            top_disc::cook_gdrom_mode1(bytes, frame)
                .map_err(|error| self.fault(frame, format_args!("{error:?}")))
        } else {
            coding::cook_mode1(bytes, frame).map_err(|error| self.fault(frame, error))
        }
    }
}
fn raw_bin(bytes: &[u8], main: Main, swap_audio: bool) -> [u8; SECTOR] {
    let mut raw = [0; SECTOR];
    raw.copy_from_slice(bytes);
    if swap_audio && matches!(main, Main::Audio) {
        for pair in raw.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
    }
    raw
}

fn hash_tracks(
    source: &Source,
    built: &BuiltDisc,
    options: &ImportOptions<'_>,
) -> Result<Vec<[u8; 20]>, DiscError> {
    use sha1::Sha1;
    if built
        .tracks
        .iter()
        .zip(&source.tracks)
        .any(|(track, format)| {
            matches!(format.main, Main::Cooked)
                || track.stored_gap != 0 && matches!(format.gap_main, Main::Cooked)
        })
    {
        return Ok(Vec::new());
    }
    let units_per_hunk = source.hunk_bytes / UNIT;
    let mut hashes = Vec::with_capacity(source.tracks.len());
    for (track, format) in built.tracks.iter().zip(&source.tracks) {
        let mut hash = Sha1::new();
        let count = track.stored_gap + track.program;
        for offset in 0..count {
            if offset % CANCEL_STRIDE == 0 {
                ensure_running(options)?;
            }
            let unit = track.stored_frame + offset;
            let at = (unit % units_per_hunk * UNIT) as usize;
            let frame = track.start + track.pregap + offset;
            let bytes = source
                .hunk(frame, unit)
                .map_err(|error| crate::disc::family::read_error(&error))?;
            let main = if offset < track.stored_gap {
                format.gap_main
            } else {
                format.main
            };
            hash.update(raw_bin(&bytes[at..at + SECTOR], main, format.swap_audio));
        }
        hashes.push(hash.finalize().into());
    }
    Ok(hashes)
}

fn index_evidence(
    track: &BuiltTrack,
    frame: u32,
    stored: bool,
    subcode: SubcodeEvidence,
) -> IndexEvidence {
    if let SubcodeEvidence::SuppliedValidQ(q) = subcode
        && let Some(idx) = q_position_index(&q)
    {
        return IndexEvidence::SuppliedValidQ(idx);
    }
    if !stored {
        return IndexEvidence::Synthesized(u8::from(frame >= track.index_one));
    }
    let number = track
        .indices
        .iter()
        .rfind(|point| point.absolute <= frame)
        .map_or(u8::from(frame >= track.index_one), |point| point.number);
    IndexEvidence::AuthoredLayout(number)
}
fn pack_sub(bytes: &[u8], sub: Sub) -> [u8; 96] {
    let mut packed = [0; 96];
    if sub == Sub::Channels {
        for (symbol, out) in packed.iter_mut().enumerate() {
            for channel in 0..8 {
                *out |=
                    ((bytes[channel * 12 + symbol / 8] >> (7 - symbol % 8)) & 1) << (7 - channel);
            }
        }
    } else {
        packed.copy_from_slice(bytes);
    }
    packed
}
// Q channel of a packed subcode block (bit 6 of each symbol), 12 bytes.
fn q_channel(packed: &[u8; 96]) -> [u8; 12] {
    let mut q = [0; 12];
    for (i, symbol) in packed.iter().enumerate() {
        q[i / 8] |= ((symbol >> 6) & 1) << (7 - i % 8);
    }
    q
}
fn q_valid(packed: &[u8; 96]) -> bool {
    let q = q_channel(packed);
    coding::crc16(&q[..10]) == u16::from_be_bytes([q[10], q[11]])
}
// U-0571: the stored P/Q replace the synthesized ones only when the stored Q
// passes its CRC; R–W always come from the file.
fn merge_sub(synthesized: &[u8; 96], stored: &[u8; 96]) -> [u8; 96] {
    if q_valid(stored) {
        return *stored;
    }
    let mut out = *synthesized;
    for (byte, file) in out.iter_mut().zip(stored) {
        *byte = (*byte & 0xc0) | (file & 0x3f);
    }
    out
}
impl FrameSource for Source {
    fn identity(&self) -> [u8; 32] {
        self.fingerprint
    }
    fn media_digest(&self) -> [u8; 32] {
        self.digest
    }
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        *out = crate::disc::read_time::timed(|| self.frame(frame))?;
        Ok(())
    }
}
impl SectorEvidenceSource for Source {
    fn evidence_digest(&self) -> [u8; 32] {
        self.evidence_digest
    }
    fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.data_track.user_sha256
    }

    fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.data_track.raw_sha1
    }
    fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        self.evidence_only(frame)
    }
}

fn read_controls(source: &mut Source) -> Result<(), DiscError> {
    let path = &source.path;
    // Position Q carries CONTROL when the container retained subcode.
    for i in 0..source.tracks.len() {
        if source.tracks[i].sub == Sub::None {
            continue;
        }
        let track = &source.built.tracks[i];
        let sub = source
            .stored_subcode(
                track.index_one,
                track.stored_frame + track.stored_gap,
                source.tracks[i].sub,
            )
            .map_err(|e| invalid(path, e.reason))?;
        let q = q_channel(&sub)[0];
        if q_valid(&sub) && q & 15 == 1 {
            let control = q >> 4;
            if (control & 4 != 0) != track.data {
                return Err(invalid(path, "Q CONTROL disagrees with track type"));
            }
            source.built.tracks[i].control = control;
        }
    }
    Ok(())
}

type HashedSource = (
    [u8; 32],
    [u8; 32],
    [u8; 32],
    DataTrackHashes,
    Vec<[u8; 32]>,
    Anomalies,
);

fn hash_source(
    source: &Source,
    toc: &CdToc,
    file: &mut (impl Read + Seek),
    options: &ImportOptions<'_>,
) -> Result<HashedSource, DiscError> {
    let path = &source.path;
    let mut step = identity_step(source.built.lead_out);
    let mut canonical = coding::fingerprint_prefix(&source.built, toc)?;
    let mut media = Sha256::new();
    let mut evidence = EvidenceHasher::new(source.built.lead_out);
    let data_track = source
        .built
        .tracks
        .first()
        .filter(|t| t.data)
        .map(|t| (t.index_one, t.index_one + t.program));
    let mut data_hashes = data_track.map(|_| DataTrackHasher::new());
    let mut anomalies = Anomalies::default();
    for absolute in 0..source.built.lead_out {
        if absolute % CANCEL_STRIDE == 0 {
            ensure_running(options)?;
            options.report(absolute, source.built.lead_out);
        }
        let gd = source.built.density.is_some();
        if gd
            && !toc
                .layout()
                .is_some_and(|layout| layout.has_sector(absolute))
        {
            evidence.push(crate::disc::stream::session_gap_evidence());
            continue;
        }
        let (frame, sector_evidence) = source.frame_with_evidence(absolute).map_err(|e| {
            DiscError::new(
                ErrorKind::DecodeCorrupt,
                format!("{} frame {}: {}", path.display(), e.frame, e.reason),
            )
        })?;
        canonical.update([u8::from(frame.kind == SectorKind::Mode1)]);
        canonical.update(frame.raw);
        canonical.update(frame.subcode);
        media.update(frame.raw);
        media.update(frame.subcode);
        evidence.push(sector_evidence);
        if let (Some((start, end)), Some(hasher)) = (data_track, data_hashes.as_mut())
            && absolute >= start
            && absolute < end
        {
            hasher.push(&frame.raw, sector_evidence.main);
        }
        if frame.kind == SectorKind::Mode1 {
            let mode2 = source.built.track_at(absolute).is_some_and(|t| t.mode2);
            let note = if gd {
                coding::check_header(&frame.raw, absolute, mode2, top_disc::gdrom_msf(absolute))
            } else {
                coding::header_anomaly(&frame.raw, absolute, mode2)?
            };
            if let Some(note) = note {
                anomalies.push(note);
            }
        }
    }
    options.report(source.built.lead_out, source.built.lead_out);
    file.seek(SeekFrom::Start(0)).map_err(|e| io_at(path, &e))?;
    step.next("Hash the disc image file");
    let mut container = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut hashed = 0;
    loop {
        ensure_running(options)?;
        top_activity::progress(hashed, source.size);
        let count = file.read(&mut buffer).map_err(|e| io_at(path, &e))?;
        if count == 0 {
            break;
        }
        container.update(&buffer[..count]);
        hashed += count as u64;
    }
    Ok((
        canonical.finalize().into(),
        media.finalize().into(),
        evidence.finish(),
        data_hashes.map_or_else(DataTrackHashes::default, DataTrackHasher::finish),
        vec![container.finalize().into()],
        anomalies,
    ))
}

fn chd_manifest(
    source: &Source,
    toc: &CdToc,
    hashes: &[[u8; 32]],
    anomalies: &Anomalies,
    h: &Header,
) -> crate::disc::DiscManifest {
    let path = &source.path;
    let mut manifest = manifest(&source.built, toc, &[], Vec::new(), anomalies);
    if source.built.density.is_some() {
        manifest.provenance.schema = GDROM_SCHEMA;
    }
    manifest.provenance.decoder = "chd 0.4.0";
    manifest.provenance.math =
        "lossless integer CD decoding; PCM sample byte swap only; no resampling";
    manifest.provenance.decoder_features =
        "std,want_subcode,want_raw_data_sector,verify_block_crc; default-features=false";
    manifest.provenance.decoder_options = "CD v5; parent refused; hunk CRC verified";
    manifest.provenance.subcode_policy = if source
        .tracks
        .iter()
        .all(|t| t.sub == Sub::None && t.gap_sub == Sub::None)
    {
        "pq-position-v1"
    } else {
        "CHD RW/RW_RAW R-W; stored P/Q only on a valid Q CRC, else pq-position-v1 (U-0571); virtual gaps=pq-position-v1"
    };
    manifest.provenance.source_status = if h.is_compressed() {
        "Streaming CHD: header SHA-1 checked at open; hunk CRC verified on demand; 32 MiB LRU; synchronous I/O."
    } else {
        "Streaming CHD: header SHA-1 checked at open; uncompressed v5 map has no per-hunk CRC; 32 MiB LRU; synchronous I/O."
    };
    manifest.provenance.files.push(FileRecord {
        cue_path: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        declared: "CHD".into(),
        probed: "CHD v5 CD".into(),
        sha256: hashes[0],
        frames: u32::try_from(h.unit_count()).expect("bounded units"),
        sample_pairs: 0,
        channels: 0,
        rate: 0,
        audio: None,
    });
    manifest
}

// Identity-cache key (`crates/top-content/src/disc/stream.rs` §2.5): size, header SHA-1, raw metadata
// and map bytes, and the parsed layout including Q-derived CONTROL.
fn identity_key(source: &Source) -> [u8; 32] {
    let mut key = Sha256::new();
    key.update(b"TOP-CHD-IDENTITY-v3\0");
    key.update(CANON_SCHEMA);
    key.update(source.size.to_le_bytes());
    key.update(source.header_sha1);
    key.update(source.shape);
    key.update(source.hunk_bytes.to_le_bytes());
    key.update(source.built.lead_out.to_le_bytes());
    for (t, f) in source.built.tracks.iter().zip(&source.tracks) {
        key.update([t.number, t.control, u8::from(t.data)]);
        for value in [
            t.start,
            t.index_one,
            t.pregap,
            t.stored_gap,
            t.program,
            t.postgap,
            t.stored_frame,
        ] {
            key.update(value.to_le_bytes());
        }
        key.update((t.indices.len() as u64).to_le_bytes());
        for index in &t.indices {
            key.update([index.number]);
            key.update(index.absolute.to_le_bytes());
        }
        let main = |m: Main| m as u8;
        let sub = |s: Sub| s as u8;
        key.update([main(f.main), sub(f.sub), main(f.gap_main), sub(f.gap_sub)]);
    }
    key.finalize().into()
}

/// The data sectors of a GD-ROM, without the hashes of a full admission.
pub(crate) struct GdSectors(Source);

impl GdSectors {
    /// # Errors
    /// Refuses a file that is not a valid CHD of a GD-ROM.
    pub(crate) fn open(path: &Path) -> Result<Self, DiscError> {
        let mut file = File::open(path).map_err(|e| io_at(path, &e))?;
        let h = header(&mut file, path)?;
        let size = file.metadata().map_err(|e| io_at(path, &e))?.len();
        let (built, tracks) = layout(&mut file, path, &h)?;
        if built.density.is_none() {
            return Err(invalid(path, "not a GD-ROM"));
        }
        Source::transient(file, path, &h, size, built, tracks).map(Self)
    }

    /// User data of the sector at an LBA of the whole disc.
    ///
    /// # Errors
    /// An LBA outside the disc, a sector that is not Mode 1 data, or a hunk
    /// that does not decode.
    pub(crate) fn read(&self, lba: u32) -> Result<[u8; 2048], DiscError> {
        use crate::disc::family;

        let at = lba.saturating_add(150);
        let frame = self.0.frame(at).map_err(|e| family::read_error(&e))?;
        family::data_payload(at, &frame)
    }
}

/// Evidence, canonical fingerprint and the disc when full admission ran.
type Probe = (crate::DiscEvidence, Option<[u8; 32]>, Option<ResidentDisc>);

pub(super) fn probe(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<Probe, DiscError> {
    use crate::disc::family;

    let mut file = File::open(path).map_err(|e| io_at(path, &e))?;
    let h = header(&mut file, path)?;
    let size = file.metadata().map_err(|e| io_at(path, &e))?.len();
    let (built, tracks) = layout(&mut file, path, &h)?;
    if built.density.is_some()
        || built.markers.is_some()
        || options.session_catalogue().may_match(&built)
    {
        let disc = import(path, options, streaming)?;
        let fingerprint = matches!(
            disc.manifest().provenance.schema,
            crate::disc::model::SESSION_SCHEMA | GDROM_SCHEMA
        )
        .then(|| disc.fingerprint());
        let evidence = family::identify_disc(Some(&disc))?;
        return Ok((evidence, fingerprint, Some(disc)));
    }
    if !built.tracks.iter().any(|track| track.data)
        && built.tracks[0].stored_gap == 0
        && built.tracks[0].index_one == 150
        && built.lead_out < MAX_FRAMES
    {
        let mut evidence = family::no_data(crate::DiscIdentification::AudioOnly);
        evidence.session_diagnostic = built.session_diagnostic;
        return Ok((evidence, None, None));
    }
    let mut source = Source::transient(file, path, &h, size, built, tracks)?;
    let ready = source.admit_cdi_ready()?;
    validate_legacy_layout(&source, ready)?;
    let data = source
        .built
        .tracks
        .iter()
        .filter(|track| track.data)
        .map(|track| family::ProbeTrack {
            number: track.number,
            blocks: track.program,
        });
    let mut evidence = family::identify_tracks(data, |number, lba| {
        ensure_running(options)?;
        let at = source.built.tracks[usize::from(number) - 1].index_one + lba;
        let frame = source
            .frame(at)
            .map_err(|error| family::read_error(&error))?;
        family::data_payload(at, &frame)
    })?;
    if ready {
        evidence.note_cdi_ready();
    }
    evidence.session_diagnostic = source.built.session_diagnostic;
    Ok((evidence, None, None))
}

pub(super) fn import(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, DiscError> {
    let mut file = File::open(path).map_err(|e| io_at(path, &e))?;
    let h = header(&mut file, path)?;
    let metadata = file.metadata().map_err(|e| io_at(path, &e))?;
    let size = metadata.len();
    let (built, tracks) = layout(&mut file, path, &h)?;
    let header_sha1 = h.sha1().expect("v5 SHA-1");
    let shape = structure(&mut file, path, &h)?;
    // Refuse a malformed map at admission, even on an identity-cache hit.
    let ram = crate::GamePreload::file(streaming.preload.as_ref(), &mut file, size, options)?;
    drop(open_chd(path, size, header_sha1, shape, ram.as_ref())?);
    let mut file = ram.as_ref().map_or_else(
        || ImageReader::File(file),
        |data| ImageReader::memory(data.clone()),
    );
    let mut source = Source {
        ram,
        path: path.to_owned(),
        size,
        header_sha1,
        shape,
        hunk_bytes: h.hunk_size(),
        built,
        tracks,
        cache: Mutex::new(Hunks::default()),
        fingerprint: [0; 32],
        digest: [0; 32],
        evidence_digest: [0; 32],
        data_track: DataTrackHashes::default(),
        sidecar: None,
    };
    source.restore_sessions(options)?;
    let ready = source.admit_cdi_ready()?;
    validate_legacy_layout(&source, ready)?;
    read_controls(&mut source)?;
    source.sidecar = crate::disc::sidecar::load(path, None, &source.built)?;
    let toc = source.built.toc(|track| {
        let format = &source.tracks[usize::from(track.number) - 1];
        (
            !matches!(format.gap_main, Main::Cooked),
            if matches!(format.main, Main::Cooked) && source.built.density.is_none() {
                0
            } else {
                track.program
            },
        )
    })?;
    let key = identity_key(&source);
    // A session layout requires verified source bytes for each open. The
    // legacy host cache retains its existing CHD identity rules.
    let cacheable =
        header_sha1 != [0; 20] && source.built.sessions.is_empty() && source.sidecar.is_none();
    let cached = cacheable
        .then(|| read_identity_cache(streaming, &key, 1))
        .flatten();
    let (fingerprint, digest, evidence_digest, data_track, hashes, anomalies) =
        if let Some(cached) = cached {
            activity!(Debug, Files, "The identity of this disc is in the cache");
            (
                cached.fingerprint,
                cached.digest,
                cached.evidence_digest,
                cached.data_track,
                cached.hashes,
                cached.anomalies,
            )
        } else {
            hash_source(&source, &toc, &mut file, options)?
        };
    ensure_running(options)?;
    confirm_source(&source, &metadata)?;
    if cacheable {
        write_identity_cache(
            streaming,
            &key,
            &CachedIdentity {
                fingerprint,
                digest,
                evidence_digest,
                data_track,
                hashes: hashes.clone(),
                anomalies: anomalies.clone(),
            },
        );
    }
    let manifest = crate::disc::DiscManifest {
        sidecar: source.sidecar.clone(),
        ..chd_manifest(&source, &toc, &hashes, &anomalies, &h)
    };
    source.fingerprint = crate::disc::sidecar::fingerprint(fingerprint, source.sidecar.as_deref());
    source.digest = digest;
    source.evidence_digest = evidence_digest;
    source.data_track = data_track;
    mount(source, toc, manifest)
}

fn mount(
    mut source: Source,
    toc: CdToc,
    manifest: crate::DiscManifest,
) -> Result<ResidentDisc, DiscError> {
    let fingerprint = source.fingerprint;
    // Identity reads must not mask a subsequent first-demand hunk fault.
    *source
        .cache
        .get_mut()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Hunks::default();
    let source = Arc::new(source);
    let toc = toc
        .with_frame_source(source.clone())
        .ok_or_else(|| invalid(&source.path, "invalid frame source identity"))?
        .with_evidence(source);
    Ok(ResidentDisc::from_parts(toc, fingerprint, manifest))
}

fn confirm_source(source: &Source, metadata: &std::fs::Metadata) -> Result<(), DiscError> {
    let path = &source.path;
    let mut current = File::open(path).map_err(|e| io_at(path, &e))?;
    let now = header(&mut current, path)?;
    let current_metadata = current.metadata().map_err(|e| io_at(path, &e))?;
    if now.sha1() != Some(source.header_sha1)
        || current_metadata.len() != source.size
        || structure(&mut current, path, &now)? != source.shape
        || !source.built.sessions.is_empty() && session_source_changed(metadata, &current_metadata)
    {
        return Err(changed(
            path,
            "CHD header SHA-1, size, metadata or map changed during admission",
        ));
    }
    Ok(())
}

fn session_source_changed(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    if before.modified().ok() != after.modified().ok() {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (
            before.dev(),
            before.ino(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (after.dev(), after.ino(), after.ctime(), after.ctime_nsec())
    }
    #[cfg(not(unix))]
    false
}

#[cfg(test)]
#[path = "chd_gdrom_tests.rs"]
mod gdrom_tests;
#[cfg(test)]
#[path = "chd_tests.rs"]
mod tests;
