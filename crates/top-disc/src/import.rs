// SPDX-License-Identifier: MPL-2.0
//! Shared assembly of a GD-ROM layout and its normalized sectors.
//!
//! GDI and CHD importers feed this module. It cooks 2,048-byte Mode 1
//! payloads, writes position Q, and packs only the frames that lie in a
//! density area.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::subchannel::{SYMBOLS, SubQ};
use crate::{
    CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent, Density,
    DensityArea, DensityMap, FAD_OFFSET, HIGH_DENSITY_START_FAD,
};

/// Why an in-memory GD-ROM image was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    /// The text or container is not the format the importer reads.
    Format,
    /// A track list or metadata field is missing or out of range.
    Track,
    /// A named track payload is missing or the wrong length.
    Payload,
    /// The assembled extents are not a layout this crate admits.
    Layout,
    /// The CHD uses a codec. This crate holds no codec.
    Compressed,
}

pub(crate) const SYNC: [u8; 12] = [
    0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
];

/// One track as an importer sees it, before sectors are packed.
pub(crate) struct BuiltTrack {
    pub data: bool,
    pub start: u32,
    pub index_one: u32,
    pub end: u32,
    pub stored: Vec<CdSector>,
}

/// Encode a GD-ROM frame address as the three MSF bytes used in sector headers and Q.
#[must_use]
pub fn frames_to_msf(frames: u32) -> [u8; 3] {
    let minutes = frames / (60 * 75);
    let seconds = (frames / 75) % 60;
    let remain = frames % 75;
    [minute_byte(minutes), bcd_byte(seconds), bcd_byte(remain)]
}

fn minute_byte(minutes: u32) -> u8 {
    if minutes <= 99 {
        bcd_byte(minutes)
    } else {
        // Sega GD-ROM format: after 99 the tens digit of minutes is hexadecimal.
        let tens = minutes / 10;
        let ones = minutes % 10;
        u8::try_from((tens << 4) | ones).unwrap_or(0xff)
    }
}

fn bcd_byte(value: u32) -> u8 {
    let tens = (value / 10) % 10;
    let ones = value % 10;
    u8::try_from((tens << 4) | ones).unwrap_or(0)
}

fn bcd_track(number: u8) -> u8 {
    bcd_byte(u32::from(number))
}

/// Cooks a 2,048-byte Mode 1 payload into a 2,352-byte GD-ROM sector.
///
/// # Errors
/// Refuses payloads of any other size.
pub fn cook_mode1(payload: &[u8], absolute: u32) -> Result<[u8; 2352], ImportError> {
    if payload.len() != 2048 {
        return Err(ImportError::Payload);
    }
    let mut raw = [0u8; 2352];
    raw[..12].copy_from_slice(&SYNC);
    raw[12..15].copy_from_slice(&frames_to_msf(absolute));
    raw[15] = 1;
    raw[16..2064].copy_from_slice(payload);
    seal_mode1(&mut raw);
    Ok(raw)
}

fn virtual_data(absolute: u32) -> [u8; 2352] {
    cook_mode1(&[0; 2048], absolute).unwrap_or([0; 2352])
}

fn seal_mode1(raw: &mut [u8; 2352]) {
    let crc = crate::cdrom::edc(&raw[..2064]);
    raw[2064..2068].copy_from_slice(&crc.to_le_bytes());
    raw[2068..2076].fill(0);
    for lane in 0..2 {
        for column in 0..43 {
            let at = 12 + lane + 2 * column;
            let [first, second] = check_symbols((0..24).map(|row| raw[at + 86 * row]));
            raw[at + 86 * 24] = first;
            raw[at + 86 * 25] = second;
        }
        for row in 0..26 {
            let word = (0..43).map(|i| raw[12 + lane + 2 * ((44 * i + 43 * row) % 1118)]);
            let [first, second] = check_symbols(word);
            raw[2248 + 2 * row + lane] = first;
            raw[2300 + 2 * row + lane] = second;
        }
    }
}

const fn twice(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 == 0 { 0 } else { 0x1d }
}

fn third(x: u8) -> u8 {
    let (mut power, mut product) = (x, 0);
    let mut bit = 0;
    while bit < 8 {
        if (0xf4 >> bit) & 1 != 0 {
            product ^= power;
        }
        power = twice(power);
        bit += 1;
    }
    product
}

fn check_symbols(word: impl Iterator<Item = u8>) -> [u8; 2] {
    let (mut sum, mut weighted) = (0, 0);
    for symbol in word {
        sum ^= symbol;
        weighted = twice(weighted) ^ symbol;
    }
    let first = third(sum ^ twice(twice(weighted)));
    [first, sum ^ first]
}

pub(crate) fn swap_audio(raw: &mut [u8; 2352]) {
    for pair in raw.chunks_exact_mut(2) {
        pair.swap(0, 1);
    }
}

fn position_subcode(
    control: u8,
    track: u8,
    index: u8,
    relative: u32,
    absolute: u32,
    pause: bool,
) -> [u8; SYMBOLS] {
    let mut content = [0u8; 10];
    content[0] = (control << 4) | 1;
    content[1] = bcd_track(track);
    content[2] = bcd_byte(u32::from(index));
    content[3..6].copy_from_slice(&frames_to_msf(relative));
    content[7..10].copy_from_slice(&frames_to_msf(absolute));
    let q = SubQ::sealed(content);
    let mut symbols = [0u8; SYMBOLS];
    q.pack(&mut symbols);
    if pause {
        for symbol in &mut symbols {
            *symbol |= 0x80;
        }
    }
    symbols
}

pub(crate) fn fill_subcode(track: &BuiltTrack, number: u8, frame: u32, sector: &mut CdSector) {
    sector.subcode = track_subcode(track.data, track.index_one, number, frame);
}

pub(crate) fn track_subcode(data: bool, index_one: u32, number: u8, frame: u32) -> [u8; SYMBOLS] {
    let control = if data { 4 } else { 0 };
    let (index, relative, pause) = if frame < index_one {
        (0, index_one - frame, true)
    } else {
        (1, frame - index_one, false)
    };
    position_subcode(control, number, index, relative, frame, pause)
}

/// Places INDEX 01 addresses into tracks with synthesized pregaps and a gap
/// between density areas when the next INDEX 01 leaves room.
pub(crate) fn place_tracks(
    index_ones: &[u32],
    lengths: &[u32],
    data: &[bool],
) -> Result<Vec<BuiltTrack>, ImportError> {
    if index_ones.is_empty() || index_ones.len() != lengths.len() || lengths.len() != data.len() {
        return Err(ImportError::Track);
    }
    let mut tracks: Vec<BuiltTrack> = Vec::new();
    let mut previous_end = 0;
    for (i, ((&index_one, &length), &is_data)) in
        index_ones.iter().zip(lengths).zip(data).enumerate()
    {
        if length == 0 {
            return Err(ImportError::Track);
        }
        let crosses_to_high = tracks
            .last()
            .is_some_and(|prev| prev.index_one < HIGH_DENSITY_START_FAD)
            && index_one >= HIGH_DENSITY_START_FAD;
        let start = if i == 0 {
            0
        } else if crosses_to_high && index_one.saturating_sub(FAD_OFFSET) > previous_end {
            index_one.saturating_sub(FAD_OFFSET)
        } else {
            previous_end
        };
        if index_one < start {
            return Err(ImportError::Track);
        }
        let end = index_one.checked_add(length).ok_or(ImportError::Track)?;
        tracks.push(BuiltTrack {
            data: is_data,
            start,
            index_one,
            end,
            stored: Vec::new(),
        });
        previous_end = end;
    }
    Ok(tracks)
}

pub(crate) fn finish_media(tracks: &[BuiltTrack]) -> Result<CdMedia, ImportError> {
    let media = media_layout(tracks)?;
    let density = media
        .layout()
        .and_then(|layout| layout.density())
        .ok_or(ImportError::Layout)?;
    let packed = pack_sectors(tracks, density)?;
    media
        .with_sectors(packed.into_boxed_slice())
        .ok_or(ImportError::Layout)
}

pub(crate) fn media_layout(tracks: &[BuiltTrack]) -> Result<CdMedia, ImportError> {
    let (extents, descriptors) = extents_of(tracks);
    let (sessions, areas) = sessions_and_areas(tracks)?;
    let density = DensityMap::new(areas.into_boxed_slice()).ok_or(ImportError::Layout)?;
    let layout = CdLayout::with_density(
        sessions.into_boxed_slice(),
        extents.into_boxed_slice(),
        density,
    )
    .map_err(|_| ImportError::Layout)?;
    CdMedia::with_layout(descriptors.into_boxed_slice(), Arc::new(layout))
        .map_err(|_| ImportError::Layout)
}

fn extents_of(tracks: &[BuiltTrack]) -> (Vec<CdTrackExtent>, Vec<CdTrack>) {
    let mut extents = Vec::new();
    let mut descriptors = Vec::new();
    for track in tracks {
        let mut indices = vec![CdIndex {
            number: 1,
            absolute: track.index_one,
        }];
        if track.start < track.index_one {
            indices.insert(
                0,
                CdIndex {
                    number: 0,
                    absolute: track.start,
                },
            );
        }
        extents.push(CdTrackExtent {
            start: track.start,
            stored_start: track.index_one,
            index_one: track.index_one,
            program_end: track.end,
            raw_program_end: track.end,
            end: track.end,
            indices: indices.into_boxed_slice(),
            stored_pregap: CdRawStatus::Synthesized,
            virtual_pregap: CdRawStatus::Synthesized,
        });
        descriptors.push(CdTrack {
            start: track.start,
            index_one: track.index_one,
            data: track.data,
        });
    }
    (extents, descriptors)
}

fn sessions_and_areas(
    tracks: &[BuiltTrack],
) -> Result<(Vec<CdSession>, Vec<DensityArea>), ImportError> {
    let mut low_last = None;
    let mut high_first = None;
    for (i, track) in tracks.iter().enumerate() {
        if track.index_one < HIGH_DENSITY_START_FAD {
            low_last = Some(i);
        } else if high_first.is_none() {
            high_first = Some(i);
        }
    }
    let last = tracks.last().ok_or(ImportError::Track)?;
    let track_count = u8::try_from(tracks.len()).map_err(|_| ImportError::Track)?;
    match (low_last, high_first) {
        (Some(low), Some(high)) => Ok((
            vec![
                CdSession {
                    first_track: 1,
                    last_track: u8::try_from(low + 1).map_err(|_| ImportError::Track)?,
                    start: 0,
                    lead_out: tracks[low].end,
                },
                CdSession {
                    first_track: u8::try_from(high + 1).map_err(|_| ImportError::Track)?,
                    last_track: track_count,
                    start: tracks[high].start,
                    lead_out: last.end,
                },
            ],
            vec![
                DensityArea {
                    start: 0,
                    end: tracks[low].end,
                    density: Density::Single,
                },
                DensityArea {
                    start: tracks[high].start,
                    end: last.end,
                    density: Density::High,
                },
            ],
        )),
        (Some(_), None) => Ok((
            vec![CdSession {
                first_track: 1,
                last_track: track_count,
                start: 0,
                lead_out: last.end,
            }],
            vec![DensityArea {
                start: 0,
                end: last.end,
                density: Density::Single,
            }],
        )),
        (None, Some(high)) => Ok((
            vec![CdSession {
                first_track: 1,
                last_track: track_count,
                start: tracks[high].start,
                lead_out: last.end,
            }],
            vec![DensityArea {
                start: tracks[high].start,
                end: last.end,
                density: Density::High,
            }],
        )),
        (None, None) => Err(ImportError::Track),
    }
}

fn pack_sectors(tracks: &[BuiltTrack], map: &DensityMap) -> Result<Vec<CdSector>, ImportError> {
    let mut packed = Vec::new();
    for area in map.areas() {
        for frame in area.start..area.end {
            packed.push(sector_at(tracks, frame)?);
        }
    }
    Ok(packed)
}

fn sector_at(tracks: &[BuiltTrack], frame: u32) -> Result<CdSector, ImportError> {
    for (i, track) in tracks.iter().enumerate() {
        if (track.start..track.end).contains(&frame) {
            let number = u8::try_from(i + 1).map_err(|_| ImportError::Track)?;
            let mut sector = if frame < track.index_one {
                CdSector {
                    raw: if track.data {
                        virtual_data(frame)
                    } else {
                        [0; 2352]
                    },
                    subcode: [0; SYMBOLS],
                }
            } else {
                let offset = (frame - track.index_one) as usize;
                track
                    .stored
                    .get(offset)
                    .cloned()
                    .ok_or(ImportError::Payload)?
            };
            fill_subcode(track, number, frame, &mut sector);
            return Ok(sector);
        }
    }
    Err(ImportError::Layout)
}

pub(crate) fn read_raw_track(
    bytes: &[u8],
    offset: usize,
    sector_size: u32,
    data: bool,
    index_one: u32,
) -> Result<Vec<CdSector>, ImportError> {
    let payload = bytes.get(offset..).ok_or(ImportError::Payload)?;
    let size = usize::try_from(sector_size).map_err(|_| ImportError::Payload)?;
    if size == 0 || payload.len() % size != 0 {
        return Err(ImportError::Payload);
    }
    let mut stored = Vec::new();
    for (i, chunk) in payload.chunks_exact(size).enumerate() {
        let absolute = index_one
            .checked_add(u32::try_from(i).map_err(|_| ImportError::Payload)?)
            .ok_or(ImportError::Payload)?;
        let raw = raw_track_sector(chunk, data, absolute)?;
        stored.push(CdSector {
            raw,
            subcode: [0; SYMBOLS],
        });
    }
    Ok(stored)
}

pub(crate) fn raw_track_sector(
    payload: &[u8],
    data: bool,
    absolute: u32,
) -> Result<[u8; 2352], ImportError> {
    if data && payload.len() == 2048 {
        cook_mode1(payload, absolute)
    } else {
        payload.try_into().map_err(|_| ImportError::Payload)
    }
}
