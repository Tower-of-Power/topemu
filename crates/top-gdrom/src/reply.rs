// SPDX-License-Identifier: MPL-2.0
//! The reply blocks of the packet commands, built from the disc.
//!
//! Official \[2] §8.2 of the crate header, unless a function says
//! otherwise. Multi-byte values are most significant byte first.

use top_disc::{CdMedia, Density, DiscType, MediaKind};

use crate::regs::DiscFormat;
use crate::{FAD_OFFSET, HIGH_DENSITY_START_FAD, TOC_REPLY_LEN};

/// Q mode of a position, the low half of a control byte.
const ADR_POSITION: u8 = 1;
/// Number of track entries in a table of contents.
const TOC_TRACKS: usize = 99;

/// The disc format the drive reports. Without lead-in properties a disc
/// with a data track is a CD-ROM.
#[must_use]
pub fn disc_format(media: &CdMedia) -> DiscFormat {
    if media.media_kind() == MediaKind::GdRom {
        return DiscFormat::GdRom;
    }
    match media.lead_in().disc_type {
        Some(DiscType::Xa) => DiscFormat::CdRomXa,
        Some(DiscType::Cdi) => DiscFormat::CdI,
        _ if media.tracks().iter().any(|track| track.data) => DiscFormat::CdRom,
        _ => DiscFormat::CdDa,
    }
}

/// Where the head waits after the disc has spun up (quirk 8).
#[must_use]
pub fn start_position(format: DiscFormat) -> u32 {
    if format == DiscFormat::GdRom {
        HIGH_DENSITY_START_FAD
    } else {
        FAD_OFFSET
    }
}

/// What subcode Q says at one frame.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Position {
    /// Control bits in the high half, 1 in the low half.
    pub control: u8,
    /// Track number, 1..=99.
    pub track: u8,
    /// Index number.
    pub index: u8,
    /// Frames from index 1; before it, frames left to it.
    pub relative: u32,
}

/// The position at a frame address, from the track list.
#[must_use]
pub fn position(media: &CdMedia, fad: u32) -> Position {
    let Some(slot) = media.track(fad).checked_sub(1) else {
        return Position::default();
    };
    let Some(track) = media.tracks().get(slot) else {
        return Position::default();
    };
    let number = u8::try_from(slot + 1).unwrap_or(0);
    let index = if fad < track.index_one {
        0
    } else {
        let extent = media.layout().and_then(|layout| layout.track(number));
        extent
            .and_then(|extent| extent.indices.iter().rfind(|index| index.absolute <= fad))
            .map_or(1, |index| index.number.max(1))
    };
    Position {
        control: control(media, slot),
        track: number,
        index,
        relative: fad.abs_diff(track.index_one),
    }
}

fn control(media: &CdMedia, slot: usize) -> u8 {
    media.control(slot).unwrap_or(0) << 4 | ADR_POSITION
}

/// A control byte and a 24-bit value.
fn entry(control: u8, value: u32) -> [u8; 4] {
    let [_, high, middle, low] = value.to_be_bytes();
    [control, high, middle, low]
}

/// The table of contents of one area: 99 tracks, first track, last track
/// and lead-out. `None` when the disc has no such area.
#[must_use]
pub fn toc(media: &CdMedia, high_density: bool) -> Option<[u8; TOC_REPLY_LEN]> {
    let (first, last, lead_out) = if media.media_kind() == MediaKind::GdRom {
        let density = if high_density {
            Density::High
        } else {
            Density::Single
        };
        let area = media.layout()?.area_toc(density)?;
        (area.first_track, area.last_track, area.lead_out)
    } else if high_density {
        return None;
    } else {
        let last = u8::try_from(media.tracks().len()).ok()?;
        (1, last, media.lead_out())
    };
    let mut out = [0xFF; TOC_REPLY_LEN];
    let (entries, points) = out.split_at_mut(TOC_TRACKS * 4);
    let (low, high) = (usize::from(first) - 1, usize::from(last));
    for (slot, track) in media.tracks().iter().enumerate().take(high).skip(low) {
        entries[slot * 4..][..4].copy_from_slice(&entry(control(media, slot), track.index_one));
    }
    // The start and end entries hold the track number in their first byte.
    points[..4].copy_from_slice(&entry(control(media, low), u32::from(first) << 16));
    points[4..8].copy_from_slice(&entry(control(media, high - 1), u32::from(last) << 16));
    points[8..].copy_from_slice(&entry(control(media, high - 1), lead_out));
    Some(out)
}

/// The last four bytes of the session reply: for session 0 the number of
/// sessions and the lead-out, else the session's first track and its start.
/// `None` when the disc has no such session.
#[must_use]
pub fn session(media: &CdMedia, number: u8) -> Option<[u8; 4]> {
    let sessions = media.layout().map_or(1, |layout| layout.sessions().len());
    if number == 0 {
        return Some(entry(u8::try_from(sessions).ok()?, media.lead_out()));
    }
    let first = match media.layout() {
        Some(layout) => layout.session(number)?.first_track,
        None if number == 1 => 1,
        None => return None,
    };
    let track = media.tracks().get(usize::from(first) - 1)?;
    Some(entry(first, track.index_one))
}

/// The Q reply of the subcode packet (format 1).
#[must_use]
pub fn subcode_q(media: &CdMedia, fad: u32, audio_status: u8) -> [u8; 14] {
    let at = position(media, fad);
    let [_, r2, r1, r0] = at.relative.to_be_bytes();
    let [_, a2, a1, a0] = fad.to_be_bytes();
    [
        0,
        audio_status,
        0,
        14,
        at.control,
        at.track,
        at.index,
        r2,
        r1,
        r0,
        0,
        a2,
        a1,
        a0,
    ]
}
