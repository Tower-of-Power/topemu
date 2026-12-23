// SPDX-License-Identifier: MPL-2.0
//! Immutable absolute CD extents shared by host import and guest drives.
//! Session numbering and gap semantics follow top-content's disc model
//! (S-JAG-MEDIA). The layout describes addresses and never reads a source.

use alloc::boxed::Box;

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
}

impl CdLayout {
    /// Admit consecutive tracks grouped into ordered, nonempty sessions.
    ///
    /// # Errors
    /// Refuses inconsistent boundaries, indices, and track or session counts.
    pub fn new(
        sessions: Box<[CdSession]>,
        tracks: Box<[CdTrackExtent]>,
    ) -> Result<Self, &'static str> {
        if tracks.is_empty() || tracks.len() > 99 || sessions.is_empty() || sessions.len() > 99 {
            return Err("invalid CD track or session count");
        }
        let mut next = 1;
        let mut previous_end = 0;
        for session in &sessions {
            if session.first_track != next
                || session.first_track > session.last_track
                || session.start < previous_end
                || session.lead_out >= 450_000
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
        Ok(Self { sessions, tracks })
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
