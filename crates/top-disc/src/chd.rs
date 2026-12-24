// SPDX-License-Identifier: MPL-2.0
//! Uncompressed CHD v5 import of a GD-ROM image held in memory.
//!
//! ## Overview
//!
//! A CHD v5 file starts with a 124-byte header (`MComprHD`). When every
//! compressor slot is zero the hunk map is a flat array of big-endian
//! `uint32` values: `0` is a hole, any other value is a hunk index whose
//! byte offset is `value * hunkbytes`. Each metadata entry has a 16-byte
//! header and a text payload. GD-ROM tracks use the tag `CHGD`:
//!
//! `TRACK TYPE SUBTYPE FRAMES PAD PREGAP PGTYPE PGSUB POSTGAP`
//!
//! Each track occupies `ceil(FRAMES/4)*4` units in the file. `FRAMES`
//! already includes `PAD`: the last `PAD` frames of the track are the disc
//! gap, not extra file padding. The four-frame rounding is the only file
//! padding. A unit is 2,448 bytes: 2,352 of main channel, then 96 of
//! subcode. `MODE1` stores 2,048 user bytes; `MODE1_RAW` and `AUDIO` store
//! 2,352. CHD audio is big-endian and is swapped to little-endian.
//!
//! A `PREGAP` whose `PGTYPE` does not start with `V` is virtual disc time
//! before INDEX 01 and is not in the file. Legacy `CHGT` metadata is
//! refused. Compressed images are refused: this crate holds no codec.
//!
//! ## References
//!
//! - libretro CHD format notes, sections 1.1, 2.1, 3.1 and 3.2.
//!   <https://github.com/libretro/RetroArch/blob/master/libretro-common/formats/chd/FORMAT.md>
//!   Observed container facts, high confidence for the fields used here.
//! - MAME `chdman` GD-ROM metadata format string
//!   `TRACK:%d TYPE:%s SUBTYPE:%s FRAMES:%d PAD:%d PREGAP:%d PGTYPE:%s PGSUB:%s POSTGAP:%d`.
//!   `official` for the tool.

use alloc::vec::Vec;

use crate::import::{
    BuiltTrack, ImportError, cook_mode1, finish_media, media_layout, place_tracks, swap_audio,
};
use crate::subchannel::SYMBOLS;
use crate::{CdMedia, CdSector, FAD_OFFSET};

const UNIT: usize = 2448;
const MAIN: usize = 2352;
const CHGD: &[u8; 4] = b"CHGD";
const CHGT: &[u8; 4] = b"CHGT";
const MAX_HUNK: usize = 1024 * 1024;

/// Opens an uncompressed CHD v5 with GD-ROM track metadata.
///
/// # Errors
/// Refuses a compressed image, missing `CHGD`/`CHGT` metadata, or extents
/// the layout rejects.
pub fn open_chd(bytes: &[u8]) -> Result<CdMedia, ImportError> {
    let header = parse_header(bytes)?;
    let units = read_units(bytes, &header)?;
    let tracks_meta = read_tracks(bytes, header.meta_offset)?;
    assemble(&units, &tracks_meta)
}

struct Header {
    logical: u64,
    map_offset: u64,
    meta_offset: u64,
    hunk_bytes: u32,
    unit_bytes: u32,
}

struct TrackMeta {
    kind: TrackKind,
    geometry: GdChdTrack,
}

/// Geometry fields of a GD-ROM CHD track.
#[derive(Clone, Copy)]
pub struct GdChdTrack {
    /// Stored units before alignment to a four-unit boundary.
    pub frames: u32,
    /// Units at the end of `frames` which advance disc time outside the program.
    pub pad: u32,
    /// INDEX 00 duration in frames.
    pub pregap: u32,
    /// Whether the pregap units are included in `frames`.
    pub stored_pregap: bool,
    /// Virtual frames after the program.
    pub postgap: u32,
    /// Whether the program stores data.
    pub data: bool,
}

impl GdChdTrack {
    /// Stored program size, excluding the pregap and pad units.
    #[must_use]
    pub fn program(self) -> Option<u32> {
        let gap = if self.stored_pregap { self.pregap } else { 0 };
        let program = self.frames.checked_sub(self.pad)?.checked_sub(gap)?;
        (program != 0).then_some(program)
    }
}

/// Admit GD-ROM CHD geometry without reading or decoding the stored sectors.
///
/// # Errors
/// Refuses tracks with invalid lengths, or inconsistent density boundaries.
pub fn gdrom_chd_layout(tracks: &[GdChdTrack]) -> Result<CdMedia, ImportError> {
    media_layout(&place_gd_chd(tracks.iter().copied())?)
}

#[derive(Clone, Copy)]
enum TrackKind {
    Mode1,
    Mode1Raw,
    Audio,
}

fn parse_header(bytes: &[u8]) -> Result<Header, ImportError> {
    if bytes.len() < 124 || bytes.get(..8) != Some(b"MComprHD") {
        return Err(ImportError::Format);
    }
    if read_u32(bytes, 8)? != 124 || read_u32(bytes, 12)? != 5 {
        return Err(ImportError::Format);
    }
    if bytes[16..32].iter().any(|&b| b != 0) {
        return Err(ImportError::Compressed);
    }
    let hunk_bytes = read_u32(bytes, 56)?;
    let unit_bytes = read_u32(bytes, 60)?;
    if unit_bytes != 2448
        || hunk_bytes == 0
        || hunk_bytes % unit_bytes != 0
        || usize::try_from(hunk_bytes).map_or(true, |n| n > MAX_HUNK)
    {
        return Err(ImportError::Format);
    }
    Ok(Header {
        logical: read_u64(bytes, 32)?,
        map_offset: read_u64(bytes, 40)?,
        meta_offset: read_u64(bytes, 48)?,
        hunk_bytes,
        unit_bytes,
    })
}

fn read_units(bytes: &[u8], header: &Header) -> Result<Vec<[u8; UNIT]>, ImportError> {
    let unit = usize::try_from(header.unit_bytes).map_err(|_| ImportError::Format)?;
    let hunk = usize::try_from(header.hunk_bytes).map_err(|_| ImportError::Format)?;
    if unit != UNIT {
        return Err(ImportError::Format);
    }
    let logical = usize::try_from(header.logical).map_err(|_| ImportError::Format)?;
    if logical % unit != 0 {
        return Err(ImportError::Format);
    }
    let unit_count = logical / unit;
    let hunk_count = logical.div_ceil(hunk);
    let map_at = usize::try_from(header.map_offset).map_err(|_| ImportError::Format)?;
    let mut units = Vec::new();
    for hunk_index in 0..hunk_count {
        let entry_at = map_at
            .checked_add(hunk_index.checked_mul(4).ok_or(ImportError::Format)?)
            .ok_or(ImportError::Format)?;
        let mapped = read_u32(bytes, entry_at)?;
        let owned = if mapped == 0 {
            alloc::vec![0u8; hunk]
        } else {
            let at = usize::try_from(mapped)
                .ok()
                .and_then(|v| v.checked_mul(hunk))
                .ok_or(ImportError::Format)?;
            bytes
                .get(at..at + hunk)
                .ok_or(ImportError::Format)?
                .to_vec()
        };
        for chunk in owned.chunks_exact(unit) {
            if units.len() == unit_count {
                break;
            }
            let mut frame = [0u8; UNIT];
            frame.copy_from_slice(chunk);
            units.push(frame);
        }
    }
    if units.len() != unit_count {
        return Err(ImportError::Format);
    }
    Ok(units)
}

fn read_tracks(bytes: &[u8], mut at: u64) -> Result<Vec<TrackMeta>, ImportError> {
    let mut tracks = Vec::new();
    let mut seen = 0;
    while at != 0 {
        if seen >= 256 {
            return Err(ImportError::Format);
        }
        seen += 1;
        let offset = usize::try_from(at).map_err(|_| ImportError::Format)?;
        let tag = bytes
            .get(offset..offset.checked_add(4).ok_or(ImportError::Format)?)
            .ok_or(ImportError::Format)?;
        let length = u32::from_be_bytes([
            0,
            *bytes
                .get(offset.checked_add(5).ok_or(ImportError::Format)?)
                .ok_or(ImportError::Format)?,
            *bytes
                .get(offset.checked_add(6).ok_or(ImportError::Format)?)
                .ok_or(ImportError::Format)?,
            *bytes
                .get(offset.checked_add(7).ok_or(ImportError::Format)?)
                .ok_or(ImportError::Format)?,
        ]);
        let next = read_u64(bytes, offset.checked_add(8).ok_or(ImportError::Format)?)?;
        let payload_at = offset.checked_add(16).ok_or(ImportError::Format)?;
        let payload_end = payload_at
            .checked_add(usize::try_from(length).map_err(|_| ImportError::Format)?)
            .ok_or(ImportError::Format)?;
        let payload = bytes
            .get(payload_at..payload_end)
            .ok_or(ImportError::Format)?;
        if tag == CHGT {
            return Err(ImportError::Format);
        }
        if tag == CHGD {
            tracks.push(parse_track(payload)?);
        }
        at = next;
    }
    if tracks.is_empty() || tracks.len() > 99 {
        return Err(ImportError::Track);
    }
    Ok(tracks)
}

fn parse_track(payload: &[u8]) -> Result<TrackMeta, ImportError> {
    let text = core::str::from_utf8(payload)
        .map_err(|_| ImportError::Format)?
        .trim_end_matches('\0');
    let field = |key: &str| -> Result<&str, ImportError> {
        text.split_whitespace()
            .find_map(|part| part.strip_prefix(key))
            .ok_or(ImportError::Track)
    };
    let kind = match field("TYPE:")? {
        "MODE1" => TrackKind::Mode1,
        "MODE1_RAW" => TrackKind::Mode1Raw,
        "AUDIO" => TrackKind::Audio,
        _ => return Err(ImportError::Track),
    };
    let frames = field("FRAMES:")?.parse().map_err(|_| ImportError::Track)?;
    let pad = field("PAD:")?.parse().map_err(|_| ImportError::Track)?;
    let pregap = field("PREGAP:")?.parse().map_err(|_| ImportError::Track)?;
    let pgtype = field("PGTYPE:")?;
    let postgap = field("POSTGAP:")?.parse().map_err(|_| ImportError::Track)?;
    if pad > frames {
        return Err(ImportError::Track);
    }
    Ok(TrackMeta {
        kind,
        geometry: GdChdTrack {
            frames,
            pad,
            pregap,
            stored_pregap: pgtype.starts_with('V'),
            postgap,
            data: !matches!(kind, TrackKind::Audio),
        },
    })
}

fn place_gd_chd(tracks: impl Iterator<Item = GdChdTrack>) -> Result<Vec<BuiltTrack>, ImportError> {
    let mut lba = 0u32;
    let mut index_ones = Vec::new();
    let mut lengths = Vec::new();
    let mut data = Vec::new();
    for meta in tracks {
        let program = meta.program().ok_or(ImportError::Track)?;
        let virtual_gap = if meta.stored_pregap { 0 } else { meta.pregap };
        let index_one = lba
            .checked_add(meta.pregap)
            .and_then(|v| v.checked_add(FAD_OFFSET))
            .ok_or(ImportError::Track)?;
        index_ones.push(index_one);
        lengths.push(
            program
                .checked_add(meta.postgap)
                .ok_or(ImportError::Track)?,
        );
        data.push(meta.data);
        lba = lba
            .checked_add(meta.frames)
            .and_then(|v| v.checked_add(virtual_gap))
            .and_then(|v| v.checked_add(meta.postgap))
            .ok_or(ImportError::Track)?;
    }
    place_tracks(&index_ones, &lengths, &data)
}

fn assemble(units: &[[u8; UNIT]], tracks: &[TrackMeta]) -> Result<CdMedia, ImportError> {
    let mut cursor = 0usize;
    let mut placed = place_gd_chd(tracks.iter().map(|track| track.geometry))?;
    for (track, stored) in tracks.iter().zip(&mut placed) {
        let meta = track.geometry;
        let padded = meta
            .frames
            .checked_add(3)
            .map(|n| n / 4 * 4)
            .ok_or(ImportError::Track)?;
        let stored_gap = if meta.stored_pregap { meta.pregap } else { 0 };
        let program = meta.program().ok_or(ImportError::Track)?;
        let slice_end = cursor
            .checked_add(meta.frames as usize)
            .ok_or(ImportError::Format)?;
        let slice = units.get(cursor..slice_end).ok_or(ImportError::Payload)?;
        cursor = cursor
            .checked_add(padded as usize)
            .ok_or(ImportError::Format)?;
        let index_one = stored.index_one;
        let program_units = slice
            .get(stored_gap as usize..stored_gap as usize + program as usize)
            .ok_or(ImportError::Payload)?;
        for (i, unit) in program_units.iter().enumerate() {
            let absolute = index_one
                .checked_add(u32::try_from(i).map_err(|_| ImportError::Track)?)
                .ok_or(ImportError::Track)?;
            stored.stored.push(unit_sector(unit, track.kind, absolute)?);
        }
        // postgap frames are synthesized
        let need = (stored.end - stored.index_one) as usize;
        while stored.stored.len() < need {
            stored.stored.push(CdSector {
                raw: [0; 2352],
                subcode: [0; SYMBOLS],
            });
        }
    }
    finish_media(&placed)
}

fn unit_sector(unit: &[u8; UNIT], kind: TrackKind, absolute: u32) -> Result<CdSector, ImportError> {
    let raw = match kind {
        TrackKind::Mode1 => cook_mode1(&unit[..2048], absolute)?,
        TrackKind::Mode1Raw => {
            let mut raw = [0u8; MAIN];
            raw.copy_from_slice(&unit[..MAIN]);
            raw
        }
        TrackKind::Audio => {
            let mut raw = [0u8; MAIN];
            raw.copy_from_slice(&unit[..MAIN]);
            swap_audio(&mut raw);
            raw
        }
    };
    let mut subcode = [0u8; SYMBOLS];
    subcode.copy_from_slice(&unit[MAIN..]);
    Ok(CdSector { raw, subcode })
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, ImportError> {
    let slice = bytes.get(at..at + 4).ok_or(ImportError::Format)?;
    Ok(u32::from_be_bytes(
        slice.try_into().map_err(|_| ImportError::Format)?,
    ))
}

fn read_u64(bytes: &[u8], at: usize) -> Result<u64, ImportError> {
    let slice = bytes.get(at..at + 8).ok_or(ImportError::Format)?;
    Ok(u64::from_be_bytes(
        slice.try_into().map_err(|_| ImportError::Format)?,
    ))
}
