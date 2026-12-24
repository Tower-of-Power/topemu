// SPDX-License-Identifier: MPL-2.0
//! Immutable absolute CD extents shared by host import and guest drives.
//! Session numbering and gap semantics follow top-content's disc model
//! (S-JAG-MEDIA). The layout describes addresses and never reads a source.
//!
//! ## GD-ROM
//!
//! A layout may carry a [`DensityMap`]. Without one it is an ordinary disc:
//! every session lead-out stays below frame 450,000, and the identity bytes
//! of the layout stay the encoding they had before density existed.
//!
//! Lead-out values on this type are absolute frames: the same 75 Hz count
//! that includes the 150-frame first pregap. The ordinary limit 450,000 is
//! 100 minutes of those frames (`100 * 60 * 75`), so it includes that
//! pregap. A lead-out of 450,000 is refused.
//!
//! With a high-density area the exclusive lead-out may be 549,300. That is
//! Sega table 4-1, Lead Out 1 maximum `0861B4H`, in frame addresses. The
//! issue's 549,150 is the same limit counted in logical blocks
//! (`549,300 - 150`).
//!
//! The high-density program area starts at frame address 45,150 (logical
//! block 45,000 plus the 150-frame bias). That constant must agree with
//! `top_gdrom::HIGH_DENSITY_START_FAD`. This crate does not depend on the
//! drive crate.
//!
//! Each density area answers its own first track, last track and lead-out.
//! Frame numbers do not restart in the second area. Addresses between areas
//! belong to no track.
//!
//! ## References
//!
//! - Sega, *GD-ROM Format Basic Specifications* Ver. 2.14, table 4-1
//!   (high-density INDEX 01 at FAD `00B05EH`, Lead Out 1 maximum
//!   `0861B4H`) and figures 1-2, 4-2. `official`.

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::{Density, DensityArea, DensityMap};

/// First refused exclusive lead-out of an ordinary disc, in absolute frames.
/// 100 minutes of frames, including the 150-frame first pregap.
pub const CD_LEAD_OUT_LIMIT: u32 = 450_000;
/// Largest accepted exclusive lead-out of a high-density layout, in absolute
/// frames. Sega table 4-1 Lead Out 1 maximum `0861B4H`. The same limit is
/// logical block 549,150.
pub const GD_LEAD_OUT_LIMIT: u32 = 549_300;
/// Frame address of INDEX 01 of the high-density program area.
///
/// Must agree with `top_gdrom::HIGH_DENSITY_START_FAD`. This crate does not
/// depend on that crate.
pub const HIGH_DENSITY_START_FAD: u32 = 45_150;
/// Frames added to a logical block to obtain its frame address.
///
/// Must agree with `top_gdrom::FAD_OFFSET`.
pub const FAD_OFFSET: u32 = 150;

/// Kind of disc a drive model reads from the layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaKind {
    /// Ordinary CD: one density, lead-out below [`CD_LEAD_OUT_LIMIT`].
    Cd,
    /// Disc with a high-density area.
    GdRom,
}

/// First track, last track and exclusive lead-out of one density area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AreaToc {
    /// One-based first track of the area.
    pub first_track: u8,
    /// One-based last track of the area.
    pub last_track: u8,
    /// Exclusive lead-out of the area, in absolute frames.
    pub lead_out: u32,
}

/// One closed session in disc-wide track order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdSession {
    /// One-based disc-wide track numbers, inclusive.
    pub first_track: u8,
    pub last_track: u8,
    /// First track extent, including any pregap, in absolute frames.
    pub start: u32,
    /// Exclusive end of this session's last track, in absolute frames.
    pub lead_out: u32,
}

/// One represented index. Its end is obtained through the track extent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdIndex {
    pub number: u8,
    pub absolute: u32,
}

/// Availability of the raw equivalent BIN main channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdRawStatus {
    /// Exact bytes are available after reversing container packing.
    Stored,
    /// A declared virtual region supplies normalized bytes.
    Synthesized,
    /// Exact bytes are unavailable, including for decoded PCM and cooked data.
    Unavailable,
}

/// Half-open pregap, program and postgap boundaries of one track.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CdTrackExtent {
    pub start: u32,
    pub stored_start: u32,
    pub index_one: u32,
    pub program_end: u32,
    /// Exclusive end of complete raw program sectors. Equals INDEX 01
    /// when the program has only normalized data or PCM.
    pub raw_program_end: u32,
    pub end: u32,
    pub indices: Box<[CdIndex]>,
    pub stored_pregap: CdRawStatus,
    pub virtual_pregap: CdRawStatus,
}

impl CdTrackExtent {
    /// Resolve a represented index to its half-open extent. Postgap is separate.
    #[must_use]
    pub fn index_extent(&self, number: u8) -> Option<core::ops::Range<u32>> {
        let slot = self
            .indices
            .iter()
            .position(|index| index.number == number)?;
        let start = self.indices.get(slot)?.absolute;
        let end = self
            .indices
            .get(slot + 1)
            .map_or(self.program_end, |index| index.absolute);
        Some(start..end)
    }

    /// Main-channel provenance for an address within this track.
    #[must_use]
    pub fn raw_status(&self, frame: u32) -> Option<CdRawStatus> {
        (self.start..self.end).contains(&frame).then_some({
            if frame < self.stored_start {
                self.virtual_pregap
            } else if frame < self.index_one {
                self.stored_pregap
            } else if frame < self.raw_program_end {
                CdRawStatus::Stored
            } else if frame < self.program_end {
                CdRawStatus::Unavailable
            } else {
                CdRawStatus::Synthesized
            }
        })
    }
}

/// Validated absolute extents. Gaps between sessions belong to no track.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CdLayout {
    sessions: Box<[CdSession]>,
    tracks: Box<[CdTrackExtent]>,
    density: Option<DensityMap>,
    kind: MediaKind,
}

impl CdLayout {
    /// Admit consecutive tracks grouped into ordered, nonempty sessions.
    ///
    /// The layout has no density map. Every session lead-out stays below
    /// [`CD_LEAD_OUT_LIMIT`].
    ///
    /// # Errors
    /// Refuses inconsistent boundaries, indices, and track or session counts.
    pub fn new(
        sessions: Box<[CdSession]>,
        tracks: Box<[CdTrackExtent]>,
    ) -> Result<Self, &'static str> {
        admit(sessions, tracks, CD_LEAD_OUT_LIMIT).map(|(sessions, tracks)| Self {
            sessions,
            tracks,
            density: None,
            kind: MediaKind::Cd,
        })
    }

    /// Admit a layout that declares density areas.
    ///
    /// A map with a high-density area may use lead-outs up to
    /// [`GD_LEAD_OUT_LIMIT`]. A map with only single-density areas keeps the
    /// ordinary lead-out limit.
    ///
    /// # Errors
    /// Refuses the same faults as [`Self::new`], a lead-out past the limit of
    /// this map, or a track that sits outside every area.
    pub fn with_density(
        sessions: Box<[CdSession]>,
        tracks: Box<[CdTrackExtent]>,
        density: DensityMap,
    ) -> Result<Self, &'static str> {
        let high = density
            .areas()
            .iter()
            .any(|area| area.density == Density::High);
        let limit = if high {
            GD_LEAD_OUT_LIMIT + 1
        } else {
            CD_LEAD_OUT_LIMIT
        };
        let (sessions, tracks) = admit(sessions, tracks, limit)?;
        if tracks.iter().any(|track| {
            density.area_at(track.start).is_none() && density.area_at(track.index_one).is_none()
        }) {
            return Err("CD track sits outside every density area");
        }
        Ok(Self {
            sessions,
            tracks,
            density: Some(density),
            kind: if high {
                MediaKind::GdRom
            } else {
                MediaKind::Cd
            },
        })
    }

    /// Sessions in one-based order.
    #[must_use]
    pub fn sessions(&self) -> &[CdSession] {
        &self.sessions
    }

    /// Track extents in one-based disc order.
    #[must_use]
    pub fn tracks(&self) -> &[CdTrackExtent] {
        &self.tracks
    }

    /// Session by one-based number.
    #[must_use]
    pub fn session(&self, number: u8) -> Option<&CdSession> {
        self.sessions.get(usize::from(number.checked_sub(1)?))
    }

    /// Track extent by one-based disc track number.
    #[must_use]
    pub fn track(&self, number: u8) -> Option<&CdTrackExtent> {
        self.tracks.get(usize::from(number.checked_sub(1)?))
    }

    /// One-based disc track number and extent at this absolute address.
    #[must_use]
    pub fn track_at(&self, frame: u32) -> Option<(u8, &CdTrackExtent)> {
        let number = self.tracks.partition_point(|track| track.start <= frame);
        let track = self.tracks.get(number.checked_sub(1)?)?;
        (frame < track.end).then_some((u8::try_from(number).ok()?, track))
    }

    /// Density areas, when the importer declared them.
    #[must_use]
    pub fn density(&self) -> Option<&DensityMap> {
        self.density.as_ref()
    }

    /// Kind of disc this layout describes.
    #[must_use]
    pub const fn media_kind(&self) -> MediaKind {
        self.kind
    }

    /// True when `frame` lies in a declared density area, or when the layout
    /// has no density map and `frame` belongs to a track.
    #[must_use]
    pub fn has_sector(&self, frame: u32) -> bool {
        match &self.density {
            Some(map) => map.area_at(frame).is_some() && self.track_at(frame).is_some(),
            None => self.track_at(frame).is_some(),
        }
    }

    /// Table of contents of one density. `None` when the layout has no such
    /// area, or no density map.
    #[must_use]
    pub fn area_toc(&self, density: Density) -> Option<AreaToc> {
        let map = self.density.as_ref()?;
        let area = map
            .areas()
            .iter()
            .copied()
            .find(|area| area.density == density)?;
        let mut first = None;
        let mut last = None;
        let mut lead_out = area.start;
        for (index, track) in self.tracks.iter().enumerate() {
            if !track_in_area(track, area) {
                continue;
            }
            let number = u8::try_from(index + 1).ok()?;
            first.get_or_insert(number);
            last = Some(number);
            lead_out = track.end;
        }
        Some(AreaToc {
            first_track: first?,
            last_track: last?,
            lead_out,
        })
    }

    /// One-based track that starts the high-density area, when the layout
    /// declares one.
    #[must_use]
    pub fn high_density_start_track(&self) -> Option<u8> {
        let toc = self.area_toc(Density::High)?;
        Some(toc.first_track)
    }

    /// Canonical identity bytes of this layout.
    ///
    /// A layout with no density map writes only sessions and tracks. A
    /// layout with a density map appends the media kind and the areas.
    /// The sector digest of [`CdMedia`](crate::CdMedia) is unchanged by a
    /// missing density map.
    #[must_use]
    pub fn identity_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"TOP-CD-LAYOUT\0");
        push_u32(&mut out, 1);
        push_u32(
            &mut out,
            u32::try_from(self.sessions.len()).unwrap_or(u32::MAX),
        );
        push_u32(
            &mut out,
            u32::try_from(self.tracks.len()).unwrap_or(u32::MAX),
        );
        for session in &self.sessions {
            out.push(session.first_track);
            out.push(session.last_track);
            push_u32(&mut out, session.start);
            push_u32(&mut out, session.lead_out);
        }
        for track in &self.tracks {
            push_u32(&mut out, track.start);
            push_u32(&mut out, track.stored_start);
            push_u32(&mut out, track.index_one);
            push_u32(&mut out, track.program_end);
            push_u32(&mut out, track.raw_program_end);
            push_u32(&mut out, track.end);
            out.push(raw_byte(track.stored_pregap));
            out.push(raw_byte(track.virtual_pregap));
            push_u32(
                &mut out,
                u32::try_from(track.indices.len()).unwrap_or(u32::MAX),
            );
            for index in &track.indices {
                out.push(index.number);
                push_u32(&mut out, index.absolute);
            }
        }
        if let Some(map) = &self.density {
            out.extend_from_slice(b"DENS");
            out.push(match self.kind {
                MediaKind::Cd => 0,
                MediaKind::GdRom => 1,
            });
            push_u32(
                &mut out,
                u32::try_from(map.areas().len()).unwrap_or(u32::MAX),
            );
            for area in map.areas() {
                push_u32(&mut out, area.start);
                push_u32(&mut out, area.end);
                out.push(match area.density {
                    Density::Single => 0,
                    Density::High => 1,
                });
            }
        }
        out
    }
}

type Admitted = (Box<[CdSession]>, Box<[CdTrackExtent]>);

fn admit(
    sessions: Box<[CdSession]>,
    tracks: Box<[CdTrackExtent]>,
    lead_out_limit: u32,
) -> Result<Admitted, &'static str> {
    if tracks.is_empty() || tracks.len() > 99 || sessions.is_empty() || sessions.len() > 99 {
        return Err("invalid CD track or session count");
    }
    let mut next = 1;
    let mut previous_end = 0;
    for session in &sessions {
        if session.first_track != next
            || session.first_track > session.last_track
            || session.start < previous_end
            || session.lead_out >= lead_out_limit
        {
            return Err("invalid CD session order or bounds");
        }
        let members = tracks
            .get(usize::from(next - 1)..usize::from(session.last_track))
            .ok_or("CD session track range is out of bounds")?;
        let mut cursor = session.start;
        for track in members {
            if track.start != cursor || !valid_track(track) {
                return Err("invalid CD extent or index ordering");
            }
            cursor = track.end;
        }
        if cursor != session.lead_out {
            return Err("CD session lead-out disagrees with last track end");
        }
        previous_end = cursor;
        next = session.last_track + 1;
    }
    if usize::from(next - 1) != tracks.len() {
        return Err("CD sessions do not cover every track");
    }
    Ok((sessions, tracks))
}

fn track_in_area(track: &CdTrackExtent, area: DensityArea) -> bool {
    (area.start..area.end).contains(&track.index_one)
        || (area.start..area.end).contains(&track.start)
}

fn raw_byte(status: CdRawStatus) -> u8 {
    match status {
        CdRawStatus::Stored => 0,
        CdRawStatus::Synthesized => 1,
        CdRawStatus::Unavailable => 2,
    }
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn valid_track(track: &CdTrackExtent) -> bool {
    track.start <= track.stored_start
        && track.stored_start <= track.index_one
        && track.index_one < track.program_end
        && (track.index_one..=track.program_end).contains(&track.raw_program_end)
        && track.program_end <= track.end
        && track
            .indices
            .iter()
            .any(|point| point.number == 1 && point.absolute == track.index_one)
        && track.indices.iter().all(|point| {
            if point.number == 0 {
                (track.start..=track.index_one).contains(&point.absolute)
            } else {
                point.number <= 99 && (track.index_one..track.program_end).contains(&point.absolute)
            }
        })
        && track.indices.windows(2).all(|pair| {
            pair[0].number < pair[1].number
                && (pair[0].absolute < pair[1].absolute
                    || (pair[0].number == 0
                        && pair[1].number == 1
                        && pair[0].absolute == pair[1].absolute))
        })
}
