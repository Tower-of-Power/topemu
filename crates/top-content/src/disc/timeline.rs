// SPDX-License-Identifier: MPL-2.0
//! File frames to the absolute timeline.
//!
//! Track 1's absent pregap and an explicit `PREGAP 00:02:00` are the same
//! 150-sector gap. A second 150 is not added. CUE index times are file frames
//! and already exclude that bias.

use std::path::Path;

use super::cue::{CueTrack, FileKind, TrackKind};
use super::error::{DiscError, ErrorKind};
use super::model::{BuiltDisc, BuiltTrack, IndexPoint};

const INITIAL_PREGAP: u32 = 150;
pub(crate) const LEAD_OUT_LIMIT: u32 = 450_000;

pub(crate) struct PlannedFile {
    pub token: String,
    pub line: u32,
    pub frames: u32,
    pub tracks: Vec<CueTrack>,
}

pub(crate) fn assemble(cue: &Path, files: &[PlannedFile]) -> Result<BuiltDisc, DiscError> {
    let mut tracks = Vec::new();
    let mut cursor = 0u32;
    for (file_index, file) in files.iter().enumerate() {
        let extents = extents(cue, file)?;
        for extent in extents {
            let pregap = virtual_pregap(cue, &extent)?;
            let postgap = extent.postgap;
            let start = cursor;
            let index_one = checked_add(start, pregap, "index 01")?;
            let index_one = checked_add(index_one, extent.stored_gap, "index 01")?;
            let after_program = checked_add(index_one, extent.program, "program end")?;
            let end = checked_add(after_program, postgap, "track end")?;
            let indices = index_points(cue, file, &extent, start, pregap, index_one)?;
            cursor = end;
            tracks.push(BuiltTrack {
                number: extent.number,
                control: extent.control,
                data: extent.data,
                start,
                index_one,
                indices,
                pregap,
                stored_gap: extent.stored_gap,
                program: extent.program,
                postgap,
                file_index,
                stored_frame: extent.stored_frame,
            });
        }
    }
    if tracks.is_empty() {
        return Err(invalid(cue, "cue has no tracks"));
    }
    if cursor >= LEAD_OUT_LIMIT {
        let Some(file) = files.last() else {
            return Err(invalid(
                cue,
                format!("lead-out frame {cursor}: lead-out {cursor} is not below {LEAD_OUT_LIMIT}"),
            ));
        };
        return Err(at_file(
            cue,
            file.line,
            &file.token,
            cursor,
            format!("lead-out {cursor} is not below {LEAD_OUT_LIMIT}"),
        ));
    }
    Ok(BuiltDisc {
        tracks,
        lead_out: cursor,
    })
}

struct Extent {
    number: u8,
    control: u8,
    data: bool,
    stored_frame: u32,
    stored_gap: u32,
    program: u32,
    postgap: u32,
    index_one_frame: u32,
    explicit_index_00: bool,
    later: Vec<(u8, u32)>,
    line: u32,
    pregap_directive: Option<u32>,
}

fn extents(cue: &Path, file: &PlannedFile) -> Result<Vec<Extent>, DiscError> {
    let mut out = Vec::new();
    for (index, track) in file.tracks.iter().enumerate() {
        out.push(one_extent(cue, file, index, track)?);
    }
    Ok(out)
}

fn one_extent(
    cue: &Path,
    file: &PlannedFile,
    index: usize,
    track: &CueTrack,
) -> Result<Extent, DiscError> {
    let stored_frame = track_start_frame(track);
    if index == 0 && stored_frame != 0 {
        if track.number == 1 {
            return Err(layout(
                cue,
                track.line,
                "track 01 requires INDEX 01 at 00:00:00 and an empty stored gap",
            ));
        }
        return Err(at_file(
            cue,
            track.line,
            &file.token,
            stored_frame,
            format!(
                "track {:02} leaves an unreferenced prefix in its FILE",
                track.number
            ),
        ));
    }
    let end = if let Some(next) = file.tracks.get(index + 1) {
        track_start_frame(next)
    } else {
        file.frames
    };
    if end < stored_frame {
        return Err(at_file(
            cue,
            track.line,
            &file.token,
            stored_frame,
            format!("track {:02} overlaps the next track", track.number),
        ));
    }
    if end > file.frames {
        return Err(at_file(
            cue,
            track.line,
            &file.token,
            end,
            format!(
                "track {:02} extends past frame {} of its FILE",
                track.number, file.frames
            ),
        ));
    }
    let (index_one_frame, stored_gap, program) = span(cue, file, track, stored_frame, end)?;
    Ok(Extent {
        number: track.number,
        control: control_bits(track),
        data: track.kind.data(),
        stored_frame,
        stored_gap,
        program,
        postgap: track.postgap.unwrap_or(0),
        index_one_frame,
        explicit_index_00: track.indices.iter().any(|(number, _)| *number == 0),
        later: track
            .indices
            .iter()
            .copied()
            .filter(|(number, _)| *number > 1)
            .collect(),
        line: track.line,
        pregap_directive: track.pregap,
    })
}

fn span(
    cue: &Path,
    file: &PlannedFile,
    track: &CueTrack,
    stored_frame: u32,
    end: u32,
) -> Result<(u32, u32, u32), DiscError> {
    for &(number, frame) in &track.indices {
        if frame < stored_frame || frame >= end {
            return Err(at_file(
                cue,
                track.line,
                &file.token,
                frame,
                format!(
                    "track {:02} index {number:02} is outside its extent",
                    track.number
                ),
            ));
        }
    }
    let index_one_frame = index_one(cue, file, track)?;
    let stored_gap = index_one_frame.checked_sub(stored_frame).ok_or_else(|| {
        DiscError::new(
            ErrorKind::ArithmeticOverflow,
            format!(
                "{}: track {:02} stored gap underflowed",
                cue.display(),
                track.number
            ),
        )
    })?;
    let program = end.checked_sub(index_one_frame).ok_or_else(|| {
        DiscError::new(
            ErrorKind::ArithmeticOverflow,
            format!(
                "{}: track {:02} program underflowed",
                cue.display(),
                track.number
            ),
        )
    })?;
    if program == 0 {
        return Err(at_file(
            cue,
            track.line,
            &file.token,
            index_one_frame,
            format!("track {:02} has no program sector", track.number),
        ));
    }
    Ok((index_one_frame, stored_gap, program))
}

fn index_one(cue: &Path, file: &PlannedFile, track: &CueTrack) -> Result<u32, DiscError> {
    track
        .indices
        .iter()
        .find(|(number, _)| *number == 1)
        .map(|(_, frame)| *frame)
        .ok_or_else(|| {
            at_file(
                cue,
                track.line,
                &file.token,
                track_start_frame(track),
                format!("track {:02} is missing INDEX 01", track.number),
            )
        })
}

fn track_start_frame(track: &CueTrack) -> u32 {
    track
        .indices
        .iter()
        .find(|(number, _)| *number == 0)
        .or_else(|| track.indices.iter().find(|(number, _)| *number == 1))
        .map_or(0, |(_, frame)| *frame)
}

fn virtual_pregap(cue: &Path, extent: &Extent) -> Result<u32, DiscError> {
    if extent.number != 1 {
        return Ok(extent.pregap_directive.unwrap_or(0));
    }
    if extent.index_one_frame != 0 || extent.stored_gap != 0 {
        return Err(layout(
            cue,
            extent.line,
            "track 01 requires INDEX 01 at 00:00:00 and an empty stored gap",
        ));
    }
    match extent.pregap_directive {
        None | Some(INITIAL_PREGAP) => Ok(INITIAL_PREGAP),
        Some(_) => Err(layout(
            cue,
            extent.line,
            "track 01 pregap must be absent or exactly 00:02:00",
        )),
    }
}

fn index_points(
    cue: &Path,
    file: &PlannedFile,
    extent: &Extent,
    start: u32,
    pregap: u32,
    index_one: u32,
) -> Result<Vec<IndexPoint>, DiscError> {
    let mut points = Vec::new();
    if extent.explicit_index_00 {
        points.push(IndexPoint {
            number: 0,
            absolute: checked_add(start, pregap, "INDEX 00")?,
        });
    } else if extent.number == 1 || pregap > 0 {
        points.push(IndexPoint {
            number: 0,
            absolute: start,
        });
    }
    points.push(IndexPoint {
        number: 1,
        absolute: index_one,
    });
    for (number, frame) in &extent.later {
        let delta = frame.checked_sub(extent.index_one_frame).ok_or_else(|| {
            at_file(
                cue,
                extent.line,
                &file.token,
                *frame,
                format!(
                    "track {:02} index {number:02} is before INDEX 01",
                    extent.number
                ),
            )
        })?;
        points.push(IndexPoint {
            number: *number,
            absolute: checked_add(index_one, delta, "later index")?,
        });
    }
    Ok(points)
}

fn control_bits(track: &CueTrack) -> u8 {
    u8::from(track.pre) | (u8::from(track.dcp) << 1) | (u8::from(track.kind.data()) << 2)
}

fn checked_add(left: u32, right: u32, what: &str) -> Result<u32, DiscError> {
    left.checked_add(right)
        .ok_or_else(|| DiscError::new(ErrorKind::ArithmeticOverflow, format!("{what} overflowed")))
}

fn invalid(cue: &Path, detail: impl AsRef<str>) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!("{}: {}", cue.display(), detail.as_ref()),
    )
}

fn at_file(cue: &Path, line: u32, token: &str, frame: u32, detail: impl AsRef<str>) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!(
            "{}:{line}: FILE {token} frame {frame}: {}",
            cue.display(),
            detail.as_ref()
        ),
    )
}

fn layout(cue: &Path, line: u32, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedLayout,
        format!("{}:{line}: {detail}", cue.display()),
    )
}

/// Shared 2048/2352 in one BINARY file is rejected. WAVE is audio-only.
pub(crate) fn check_widths(
    cue: &Path,
    line: u32,
    token: &str,
    kind: FileKind,
    tracks: &[CueTrack],
) -> Result<u32, DiscError> {
    let Some(first) = tracks.first() else {
        return Err(at_file(cue, line, token, 0, "FILE has no tracks"));
    };
    match kind {
        FileKind::Wave => {
            if tracks.iter().any(|track| track.kind != TrackKind::Audio) {
                return Err(DiscError::new(
                    ErrorKind::DeclarationMismatch,
                    format!(
                        "{}:{line}: FILE {token}: WAVE member is declared with a data track",
                        cue.display()
                    ),
                ));
            }
            Ok(TrackKind::Audio.width())
        }
        FileKind::Binary => {
            let width = first.kind.width();
            if tracks.iter().any(|track| track.kind.width() != width) {
                return Err(layout_file(
                    cue,
                    first.line,
                    "shared 2048 and 2352 sectors in one BINARY file",
                ));
            }
            Ok(width)
        }
        FileKind::Mp3 | FileKind::Flac => {
            if tracks.iter().any(|track| track.kind != TrackKind::Audio) {
                return Err(DiscError::new(
                    ErrorKind::DeclarationMismatch,
                    format!(
                        "{}:{line}: FILE {token}: {} member is declared with a data track",
                        cue.display(),
                        kind.as_str()
                    ),
                ));
            }
            Ok(TrackKind::Audio.width())
        }
    }
}

fn layout_file(cue: &Path, line: u32, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedLayout,
        format!("{}:{line}: {detail}", cue.display()),
    )
}
