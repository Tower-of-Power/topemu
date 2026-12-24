// SPDX-License-Identifier: MPL-2.0
//! GDI track-list import for a GD-ROM image held in memory.
//!
//! ## Overview
//!
//! A GDI file is a text list: the track count, then one line per track.
//! Each line names the track number, the start logical block, the type
//! (`4` data, `0` audio), the sector size, the file name and a byte offset
//! in that file. The start is a logical block without the 150-frame bias.
//! Sector size is 2,352 or 2,048. A file name may be quoted and may then
//! contain spaces.
//!
//! This crate performs no I/O. The caller supplies the list bytes and a
//! lookup from file name to track bytes.
//!
//! ## Behaviour
//!
//! 1. INDEX 01 of a track is its listed logical block plus 150. High
//!    confidence: dreamcast.wiki GDI format; Flycast adds 150 the same way
//!    (`single-source` for the addition as a parser rule).
//! 2. A 2,048-byte data track is cooked to Mode 1. Audio stays 2,352 bytes.
//! 3. The usual order (tracks 1–2 low, track 3 high) is not required.
//! 4. Quoted names with spaces are accepted. The dreamcast.wiki page does
//!    not state quoting; later dump tools and Flycast do. Medium confidence.
//!
//! ## References
//!
//! - dreamcast.wiki, "GDI format". <https://www.dreamcast.wiki/GDI_format>
//! - Reverse Engineering Wiki, "Format:GDI".
//!   <https://reverseengineering.wiki/index.php/Format:GDI>

use alloc::string::String;
use alloc::vec::Vec;

use crate::FAD_OFFSET;
use crate::import::{
    BuiltTrack, ImportError, cook_mode1, finish_media, media_layout, place_tracks,
    raw_track_sector, read_raw_track, track_subcode,
};
use crate::{CdMedia, CdSector, CdTrack};

/// Opens a GDI list whose track files are already in memory.
///
/// # Errors
/// Refuses a malformed list, a missing file, or extents the layout rejects.
pub fn open_gdi(
    list: &[u8],
    mut file: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<CdMedia, ImportError> {
    let parsed = parse_gdi(list)?;
    let mut lengths = Vec::new();
    let mut payloads = Vec::new();
    for track in &parsed {
        let bytes = file(&track.name).ok_or(ImportError::Payload)?;
        let stored = read_raw_track(
            &bytes,
            track.offset,
            track.sector_size,
            track.data,
            track.index_one()?,
        )?;
        lengths.push(u32::try_from(stored.len()).map_err(|_| ImportError::Payload)?);
        payloads.push(stored);
    }
    let mut tracks = place_gdi(&parsed, &lengths)?;
    for (track, stored) in tracks.iter_mut().zip(payloads) {
        track.stored = stored;
    }
    finish_media(&tracks)
}

/// Parse GDI rows in track-number order for a caller that supplies file I/O.
///
/// # Errors
/// Refuses malformed rows and missing or duplicate track numbers.
pub fn parse_gdi(list: &[u8]) -> Result<Vec<GdiTrack>, ImportError> {
    let text = core::str::from_utf8(list).map_err(|_| ImportError::Format)?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let count: usize = lines
        .next()
        .ok_or(ImportError::Format)?
        .trim()
        .parse()
        .map_err(|_| ImportError::Format)?;
    if count == 0 || count > 99 {
        return Err(ImportError::Track);
    }
    let mut parsed = Vec::new();
    for _ in 0..count {
        parsed.push(parse_line(lines.next().ok_or(ImportError::Format)?)?);
    }
    if lines.next().is_some() {
        return Err(ImportError::Format);
    }
    parsed.sort_by_key(|track| track.number);
    for (i, track) in parsed.iter().enumerate() {
        if usize::from(track.number) != i + 1 {
            return Err(ImportError::Track);
        }
    }

    Ok(parsed)
}

/// One parsed GDI track descriptor.
pub struct GdiTrack {
    number: u8,
    lba: u32,
    data: bool,
    /// Bytes per stored sector.
    pub sector_size: u32,
    /// Member name as written in the descriptor.
    pub name: String,
    /// Byte offset of INDEX 01 within the member.
    pub offset: usize,
}

impl GdiTrack {
    fn index_one(&self) -> Result<u32, ImportError> {
        self.lba.checked_add(FAD_OFFSET).ok_or(ImportError::Track)
    }
}

fn place_gdi(tracks: &[GdiTrack], lengths: &[u32]) -> Result<Vec<BuiltTrack>, ImportError> {
    let indices = tracks
        .iter()
        .map(GdiTrack::index_one)
        .collect::<Result<Vec<_>, _>>()?;
    let data: Vec<_> = tracks.iter().map(|track| track.data).collect();
    place_tracks(&indices, lengths, &data)
}

/// Admit the GDI layout from its rows and the sector count of each program.
///
/// The returned media has no sectors attached.
///
/// # Errors
/// Refuses counts or extents that do not make a valid GD-ROM layout.
pub fn gdi_layout(tracks: &[GdiTrack], lengths: &[u32]) -> Result<CdMedia, ImportError> {
    if tracks
        .iter()
        .any(|track| !track.data && track.sector_size != 2352)
    {
        return Err(ImportError::Payload);
    }
    media_layout(&place_gdi(tracks, lengths)?)
}

/// Normalize a GDI frame. A missing payload denotes a virtual pregap.
///
/// # Errors
/// Refuses the wrong payload width or a payload outside the stored program.
pub fn gdi_sector(
    track: CdTrack,
    number: u8,
    absolute: u32,
    payload: Option<&[u8]>,
) -> Result<CdSector, ImportError> {
    let raw = match (absolute < track.index_one, payload) {
        (true, None) if track.data => cook_mode1(&[0; 2048], absolute)?,
        (true, None) => [0; 2352],
        (false, Some(bytes)) => raw_track_sector(bytes, track.data, absolute)?,
        _ => return Err(ImportError::Payload),
    };
    Ok(CdSector {
        raw,
        subcode: track_subcode(track.data, track.index_one, number, absolute),
    })
}

fn parse_line(line: &str) -> Result<GdiTrack, ImportError> {
    let line = line.trim();
    let (number, rest) = take_token(line)?;
    let (lba, rest) = take_token(rest)?;
    let (kind, rest) = take_token(rest)?;
    let (sector_size, rest) = take_token(rest)?;
    let (name, rest) = take_name(rest)?;
    let (offset, rest) = take_token(rest)?;
    if !rest.trim().is_empty() {
        return Err(ImportError::Format);
    }
    let data = match kind.parse::<u32>().map_err(|_| ImportError::Format)? {
        4 => true,
        0 => false,
        _ => return Err(ImportError::Track),
    };
    let sector_size = sector_size
        .parse::<u32>()
        .map_err(|_| ImportError::Format)?;
    if sector_size != 2352 && sector_size != 2048 {
        return Err(ImportError::Track);
    }
    Ok(GdiTrack {
        number: number.parse().map_err(|_| ImportError::Format)?,
        lba: lba.parse().map_err(|_| ImportError::Format)?,
        data,
        sector_size,
        name,
        offset: offset.parse().map_err(|_| ImportError::Format)?,
    })
}

fn take_token(text: &str) -> Result<(&str, &str), ImportError> {
    let text = text.trim_start();
    if text.is_empty() {
        return Err(ImportError::Format);
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    Ok((&text[..end], &text[end..]))
}

fn take_name(text: &str) -> Result<(String, &str), ImportError> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest.find('"').ok_or(ImportError::Format)?;
        let name = rest.get(..end).ok_or(ImportError::Format)?;
        if name.is_empty() {
            return Err(ImportError::Format);
        }
        Ok((String::from(name), rest.get(end + 1..).unwrap_or("")))
    } else {
        let (name, rest) = take_token(text)?;
        Ok((String::from(name), rest))
    }
}
