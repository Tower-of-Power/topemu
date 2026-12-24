// SPDX-License-Identifier: MPL-2.0
//! Membership parsing and hash-bound layout restoration (S-JAG-MEDIA).
//! See `model.rs` for the format evidence and limits. Catalogue v1 takes signed
//! LBAs and original track-relative BIN indices. The production catalogue
//! includes the retail Battle Morph and Myst pressings. Each embedded row
//! cites its Redump DAT, disc page and CUE digest.

use std::{io::Read, path::Path};

use serde::Deserialize;
use sha1::{Digest, Sha1};
use top_core::{CdRawStatus, CdSession};

use super::{
    error::{DiscError, ErrorKind},
    model::{BuiltDisc, BuiltTrack, IndexPoint},
};

const MAX_CATALOGUE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FRAME: u32 = super::LEAD_OUT_LIMIT;
const RETAIL_LAYOUTS: &[u8] = include_bytes!("jaguar_layouts.json");

/// Geometry status that accompanies the resolver's family evidence.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SessionDiagnostic {
    /// Ordinary single-session layout or verified session geometry.
    #[default]
    None,
    /// An audio CHD may be flattened and has no matching session record.
    MissingLayout,
    /// More than one row matches the complete ordered track identity.
    AmbiguousLayout,
    /// The matching row has conflicting or incomplete geometry.
    ContradictoryLayout,
}

#[derive(Default)]
pub(super) struct SessionMarkers {
    starts: Option<Vec<u8>>,
    pending: Option<u8>,
}

impl SessionMarkers {
    pub fn declare(&mut self, number: &str, next_track: u8) -> Result<(), &'static str> {
        let expected = self.starts.as_ref().map_or_else(
            || if next_track == 1 { 1 } else { 2 },
            |starts| u8::try_from(starts.len() + 1).unwrap_or_default(),
        );
        let value = number.parse::<u8>().ok().filter(|value| {
            number.bytes().all(|byte| byte.is_ascii_digit())
                && *value == expected
                && (1..=99).contains(value)
        });
        if self.pending.is_some() || value.is_none() {
            return Err("invalid, repeated or skipped session declaration");
        }
        self.pending = value;
        Ok(())
    }

    pub fn track(&mut self, number: u8) {
        if let Some(session) = self.pending.take() {
            let starts = self.starts.get_or_insert_with(|| vec![1]);
            if session > 1 {
                starts.push(number);
            }
        }
    }

    pub fn finish(self) -> Result<Option<Vec<u8>>, &'static str> {
        if self.pending.is_some() {
            return Err("session declaration has no following track");
        }
        Ok(self.starts)
    }
}

/// Versioned metadata-only catalogue used by the CUE and CHD importers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionCatalogue {
    version: u32,
    layouts: Vec<LayoutRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutRow {
    pressing: String,
    source: LayoutSource,
    tracks: Vec<TrackRow>,
    sessions: Vec<SessionRow>,
    #[serde(default)]
    conflicts: Vec<String>,
    #[serde(default)]
    missing_regions: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutSource {
    dat_revision: String,
    cue_revision: String,
    disc_id: String,
    disc_page: String,
    captured: String,
    confidence: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackRow {
    bytes: u64,
    #[serde(deserialize_with = "sha1_hex")]
    sha1: [u8; 20],
    /// Original BIN-relative INDEX offsets, zero-based frame counts.
    indices: Vec<(u8, u32)>,
    virtual_pregap: u32,
    postgap: u32,
    /// A separately noted missing physical pregap represented by virtual time.
    #[serde(default)]
    missing_pregap: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionRow {
    first_track: u8,
    start_lba: i32,
    lead_out_lba: i32,
}

fn sha1_hex<'de, D: serde::Deserializer<'de>>(input: D) -> Result<[u8; 20], D::Error> {
    let value = String::deserialize(input)?;
    if value.len() != 40 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(serde::de::Error::custom("expected a 40-digit track SHA-1"));
    }
    let mut hash = [0; 20];
    for (index, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * index..2 * index + 2], 16)
            .map_err(serde::de::Error::custom)?;
    }
    Ok(hash)
}

impl SessionCatalogue {
    /// Load reviewed or locally generated catalogue v1 JSON, limited to 4 MiB.
    /// Sessions are ordered by first track. Lead-outs are exclusive. Use an
    /// entry in `conflicts` when the source gives competing layouts.
    ///
    /// # Errors
    /// Reports I/O, schema, version and track identity errors.
    pub fn load(reader: impl Read) -> Result<Self, DiscError> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_CATALOGUE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                DiscError::new(ErrorKind::Io, format!("session catalogue: {error}"))
            })?;
        if bytes.len() as u64 > MAX_CATALOGUE_BYTES {
            return Err(catalogue_error("catalogue exceeds 4 MiB"));
        }
        let catalogue: Self = serde_json::from_slice(&bytes).map_err(catalogue_error)?;
        if catalogue.version != 1 || catalogue.layouts.iter().any(|row| !valid_identity(row)) {
            return Err(catalogue_error(
                "invalid version, track identity or missing provenance",
            ));
        }
        Ok(catalogue)
    }

    pub(super) fn shipped() -> &'static Self {
        static CATALOGUE: std::sync::OnceLock<SessionCatalogue> = std::sync::OnceLock::new();
        CATALOGUE.get_or_init(|| Self::load(RETAIL_LAYOUTS).expect("embedded catalogue v1"))
    }

    fn shortlist<'a>(&'a self, built: &BuiltDisc) -> impl Iterator<Item = &'a LayoutRow> {
        self.layouts.iter().filter(move |row| {
            (built.markers.is_some() || row.sessions.len() >= 2)
                && row.tracks.len() == built.tracks.len()
                && row.tracks.iter().zip(&built.tracks).all(|(record, track)| {
                    record.bytes == u64::from(track.stored_gap + track.program) * 2352
                })
        })
    }

    pub(super) fn may_match(&self, built: &BuiltDisc) -> bool {
        self.shortlist(built).next().is_some()
    }

    pub(super) fn restore(
        &self,
        path: &Path,
        built: &mut BuiltDisc,
        authored_indices: bool,
        mut hash: impl FnMut(&BuiltDisc) -> Result<Vec<[u8; 20]>, DiscError>,
    ) -> Result<(), DiscError> {
        if self.may_match(built) {
            let hashes = hash(built)?;
            let (matched, ambiguous) = {
                let mut rows = self.shortlist(built).filter(|row| {
                    row.tracks
                        .iter()
                        .map(|track| track.sha1)
                        .eq(hashes.iter().copied())
                });
                (rows.next(), rows.next().is_some())
            };
            if let Some(row) = matched {
                if ambiguous {
                    built.session_diagnostic = SessionDiagnostic::AmbiguousLayout;
                } else if let Some(restored) = restore_row(built, row, authored_indices) {
                    *built = restored;
                    return Ok(());
                } else {
                    built.session_diagnostic = SessionDiagnostic::ContradictoryLayout;
                }
            }
        }
        if built.markers.is_some() {
            let diagnostic = match built.session_diagnostic {
                SessionDiagnostic::AmbiguousLayout => "ambiguous session catalogue match",
                SessionDiagnostic::ContradictoryLayout => {
                    "contradictory session catalogue geometry"
                }
                _ => "unresolved session geometry; a matching track-hash layout is required",
            };
            return Err(DiscError::new(
                ErrorKind::UnsupportedLayout,
                format!("{}: {diagnostic}", path.display()),
            ));
        }
        Ok(())
    }
}

fn valid_identity(row: &LayoutRow) -> bool {
    let source = &row.source;
    [
        &row.pressing,
        &source.dat_revision,
        &source.cue_revision,
        &source.disc_id,
        &source.disc_page,
        &source.captured,
        &source.confidence,
    ]
    .iter()
    .all(|field| !field.trim().is_empty())
        && (1..=99).contains(&row.tracks.len())
        && row.tracks.iter().all(|track| {
            track.bytes != 0 && track.bytes % 2352 == 0 && track.bytes / 2352 < u64::from(MAX_FRAME)
        })
}

fn catalogue_error(reason: impl std::fmt::Display) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!("session catalogue: {reason}"),
    )
}

fn absolute(lba: i32) -> Option<u32> {
    u32::try_from(lba.checked_add(150)?)
        .ok()
        .filter(|at| *at < MAX_FRAME)
}

fn restore_row(built: &BuiltDisc, row: &LayoutRow, authored_indices: bool) -> Option<BuiltDisc> {
    let sessions = &row.sessions;
    if !row.conflicts.is_empty()
        || sessions.is_empty()
        || sessions.len() > row.tracks.len()
        || sessions.first()?.first_track != 1
        || sessions
            .windows(2)
            .any(|pair| pair[0].first_track >= pair[1].first_track)
        || built.markers.as_ref().is_some_and(|markers| {
            !sessions
                .iter()
                .map(|session| session.first_track)
                .eq(markers.iter().copied())
        })
    {
        return None;
    }
    let mut out = built.clone();
    let mut previous_end = 0;
    for (index, session) in sessions.iter().enumerate() {
        let first = usize::from(session.first_track.checked_sub(1)?);
        let last = sessions
            .get(index + 1)
            .map_or(Some(row.tracks.len()), |next| {
                Some(usize::from(next.first_track.checked_sub(1)?))
            })?;
        let start = absolute(session.start_lba)?;
        let lead_out = absolute(session.lead_out_lba)?;
        if start < previous_end {
            return None;
        }
        let mut cursor = start;
        let tracks = out.tracks.get_mut(first..last)?;
        if tracks.is_empty() {
            return None;
        }
        for (offset, (track, record)) in tracks
            .iter_mut()
            .zip(row.tracks.get(first..last)?)
            .enumerate()
        {
            cursor = place_track(track, record, cursor, offset == 0, authored_indices)?;
        }
        if cursor != lead_out {
            return None;
        }
        out.sessions.push(CdSession {
            first_track: session.first_track,
            last_track: u8::try_from(last).ok()?,
            start,
            lead_out,
        });
        previous_end = lead_out;
    }
    out.lead_out = previous_end;
    out.jaguar_cd_sha1 = Some(redump_key(&row.tracks));
    out.session_diagnostic = SessionDiagnostic::None;
    out.layout_notes.clone_from(&row.missing_regions);
    Some(out)
}

// Stable public key shared with the games catalogue. The full ordered
// Redump identity has already matched before restore_row is called.
fn redump_key(tracks: &[TrackRow]) -> [u8; 20] {
    let mut hash = Sha1::new();
    hash.update(b"TOP-JAGUARCD-REDUMP-v1\0");
    for track in tracks {
        hash.update(track.bytes.to_le_bytes());
        hash.update(track.sha1);
    }
    hash.finalize().into()
}

fn place_track(
    track: &mut BuiltTrack,
    record: &TrackRow,
    cursor: u32,
    first_in_session: bool,
    authored_indices: bool,
) -> Option<u32> {
    let pregap = record.virtual_pregap;
    // A session boundary can supply time omitted by the container.
    // The existing declaration is binding when the format supplies one.
    if (!first_in_session || track.declared_pregap.is_some())
        && pregap != track.declared_pregap.unwrap_or_default()
        || record.postgap != track.postgap
        || record.missing_pregap && pregap == 0
    {
        return None;
    }
    if authored_indices
        && !track
            .indices
            .iter()
            .filter(|point| point.number != 0 || track.stored_gap != 0)
            .map(|point| (point.number, point.absolute - track.start - track.pregap))
            .eq(record.indices.iter().copied())
    {
        return None;
    }
    let stored_start = cursor.checked_add(pregap)?;
    let index_one = stored_start.checked_add(track.stored_gap)?;
    let program_end = index_one.checked_add(track.program)?;
    let end = program_end.checked_add(track.postgap)?;
    let mut indices = Vec::new();
    if track.stored_gap == 0 && pregap != 0 {
        indices.push(IndexPoint {
            number: 0,
            absolute: cursor,
        });
    }
    for &(number, offset) in &record.indices {
        indices.push(IndexPoint {
            number,
            absolute: stored_start.checked_add(offset)?,
        });
    }
    if !record
        .indices
        .iter()
        .any(|&(number, offset)| number == 1 && offset == track.stored_gap)
        || record.indices.iter().any(|&(number, offset)| {
            if number == 0 {
                offset != 0 || track.stored_gap == 0
            } else {
                number > 99
                    || offset < track.stored_gap
                    || offset >= track.stored_gap + track.program
            }
        })
        || (track.stored_gap != 0 && !record.indices.contains(&(0, 0)))
        || indices
            .windows(2)
            .any(|pair| pair[0].number >= pair[1].number || pair[0].absolute >= pair[1].absolute)
    {
        return None;
    }
    track.start = cursor;
    track.pregap = pregap;
    track.index_one = index_one;
    track.indices = indices;
    track.virtual_status = if record.missing_pregap {
        CdRawStatus::Unavailable
    } else {
        CdRawStatus::Synthesized
    };
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_pressings_restore_only_for_the_complete_redump_track_set() {
        let catalogue = SessionCatalogue::shipped();
        for (row, key, session_two) in [
            (
                &catalogue.layouts[0],
                "db62deef7f2b8636b9d984b7085755c8a193aa25",
                15524,
            ),
            (
                &catalogue.layouts[1],
                "b48271c4828423a69f22580c9e642687bd9eb417",
                18517,
            ),
        ] {
            let tracks = row
                .tracks
                .iter()
                .enumerate()
                .map(|(index, track)| {
                    let stored_gap = track.indices.last().unwrap().1;
                    BuiltTrack {
                        number: u8::try_from(index + 1).unwrap(),
                        control: 0,
                        data: false,
                        mode2: false,
                        start: 0,
                        index_one: stored_gap,
                        indices: track
                            .indices
                            .iter()
                            .map(|&(number, absolute)| IndexPoint { number, absolute })
                            .collect(),
                        pregap: 0,
                        declared_pregap: None,
                        virtual_status: CdRawStatus::Synthesized,
                        stored_gap,
                        program: u32::try_from(track.bytes / 2352).unwrap() - stored_gap,
                        postgap: 0,
                        file_index: index,
                        stored_frame: 0,
                    }
                })
                .collect();
            let original = BuiltDisc {
                tracks,
                markers: Some(vec![1, 2]),
                ..BuiltDisc::default()
            };
            let hashes = row
                .tracks
                .iter()
                .map(|track| track.sha1)
                .collect::<Vec<_>>();
            let mut wrong = hashes.clone();
            wrong[1][0] ^= 1;
            assert!(
                catalogue
                    .restore(
                        Path::new("example.cue"),
                        &mut original.clone(),
                        true,
                        |_| Ok(wrong.clone())
                    )
                    .is_err()
            );
            for authored_indices in [false, true] {
                let mut built = original.clone();
                catalogue
                    .restore(
                        Path::new("example.cue"),
                        &mut built,
                        authored_indices,
                        |_| Ok(hashes.clone()),
                    )
                    .unwrap();
                assert_eq!(built.sessions[1].start, session_two + 150);
                assert_eq!(built.sessions[0].last_track, 1);
                let actual = sha1::digest::Output::<Sha1>::from(built.jaguar_cd_sha1.unwrap());
                assert_eq!(format!("{actual:x}"), key);
            }
        }
    }
}
