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

use crate::CdMedia;
use crate::FAD_OFFSET;
use crate::import::{ImportError, finish_media, place_tracks, read_raw_track};

/// Opens a GDI list whose track files are already in memory.
///
/// # Errors
/// Refuses a malformed list, a missing file, or extents the layout rejects.
pub fn open_gdi(
    list: &[u8],
    mut file: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Result<CdMedia, ImportError> {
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

    let mut index_ones = Vec::new();
    let mut lengths = Vec::new();
    let mut data = Vec::new();
    let mut payloads = Vec::new();
    for track in &parsed {
        let bytes = file(&track.name).ok_or(ImportError::Payload)?;
        let index_one = track
            .lba
            .checked_add(FAD_OFFSET)
            .ok_or(ImportError::Track)?;
        let stored = read_raw_track(
            &bytes,
            track.offset,
            track.sector_size,
            track.data,
            index_one,
        )?;
        lengths.push(u32::try_from(stored.len()).map_err(|_| ImportError::Payload)?);
        index_ones.push(index_one);
        data.push(track.data);
        payloads.push(stored);
    }
    let mut tracks = place_tracks(&index_ones, &lengths, &data)?;
    for (track, stored) in tracks.iter_mut().zip(payloads) {
        track.stored = stored;
    }
    finish_media(&tracks)
}

struct GdiTrack {
    number: u8,
    lba: u32,
    data: bool,
    sector_size: u32,
    name: String,
    offset: usize,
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
