// SPDX-License-Identifier: MPL-2.0
//! File frames to the absolute timeline: track extents, virtual and stored
//! gaps, and the 150-frame bias applied exactly once.
//!
//! # Used in
//!
//! Host disc import (CUE, ISO and CHD all assemble through this timeline;
//! CHD gap rules are in `chd.rs`). The drive consumes absolute frames
//! (`top_mcd::cdd`); filesystem offsets never do.
//!
//! # Overview
//!
//! Three coordinates stay distinct: FILE frame `f` (CUE index time, no
//! bias), signed program LBA `l`, and absolute drive frame `a = l + 150`.
//! Track 1 INDEX 01 maps to `a = 150` with a single materialized 150-sector
//! initial gap whether or not `PREGAP 00:02:00` is declared. Audio is
//! decode/trim/normalized once per FILE, then indexed at sample-pair
//! offset `588*f`; rate conversion and padding happen once per FILE, not
//! per track.
//!
//! # Behaviour and quirks
//!
//! ## Timeline, gaps and length
//!
//! Use three different coordinates: FILE frame `f` above; signed program LBA `l`;
//! and absolute drive frame `a = l + 150`. The present `CdToc` uses `a`, including
//! the bias (`crates/top-mcd/src/cdd.rs`, `CdToc::new`). Convert exactly once at
//! the host boundary. CUE indices contain no extra 150-frame bias. Sector headers,
//! Q and CDD reports use the same `a`; filesystem offsets never do.
//!
//! For track `t`, let `s` be its INDEX 00 if present, otherwise INDEX 01. Its stored
//! extent ends at the next track's `s` in the same FILE, or at the member's EOF.
//! Later INDEX 02–99 subdivide this extent; they never terminate the track. Every
//! index must be inside its extent; no overlap, backward time or unreferenced prefix
//! is accepted. The first track in each FILE must have `s=0`. For decoded audio,
//! decode/trim/normalize the entire FILE once, then use CUE frame `f` at normalized
//! sample-pair offset `588*f`. Never reset resampling at an index or packet boundary.
//!
//! Append, in order, a track's virtual PREGAP, stored INDEX 00..01, stored program
//! and virtual POSTGAP. The PREGAP and stored gap are additive if both are declared;
//! record them separately. Track start is the beginning of its first pregap extent;
//! INDEX 01 is the first program sector. POSTGAP belongs to the preceding track,
//! retains its last index and advances its relative time. Virtual audio is zero
//! PCM. Virtual data carries an empty sector of the declared mode with
//! constructed checksums.
//!
//! A legacy first track normally maps INDEX 01 to `a=150`. Its FILE INDEX 01 is
//! zero, and it has no stored INDEX 00. An absent PREGAP or an explicit
//! `PREGAP 00:02:00` produces one materialized virtual gap, `a=\[0,150)` (LBA
//! \[-150,0)). A first audio track with a verified CD-i Ready label can have
//! a stored INDEX 00 at frame 0 and a later INDEX 01. Other legacy initial
//! pregaps return `UnsupportedLayout`. There is no further
//! lead-in: TOC Q and the physical lead-in are not synthesized, and no lead-out
//! sector body is materialized past the exclusive lead-out point. Lead-out is that
//! exclusive end of the final postgap. TOC lead-out reports do not grant access to
//! invented lead-out sectors.
//!
//! For audio, let `D` be frames actually decoded through clean EOF, `T` removed by
//! the trim policy, `N=D-T`, and input rate `R`. The normalized pair count is
//! `M=ceil(N*44100/R)`; its FILE frame length is `F=ceil(M/588)`. Only the final
//! partial sector of the FILE is zero-padded. Its final stored extent length is
//! `F-s_last`, not an estimate from bitrate, file bytes, packet count, duration tags
//! or FLAC STREAMINFO. Check declared trustworthy counts against actual decode;
//! truncation/corruption fails instead of producing shortened playable content.
//! Rate conversion and padding happen once per FILE, not once per track.
//!
//! ### Worked examples (project expectations, independently calculable)
//!
//! 1. A 1000-sector BINARY data FILE with track 1 INDEX 01=0 is followed by a
//!    separate 100-sector audio FILE, track 2 PREGAP=00:02:00, INDEX 01=0,
//!    POSTGAP=00:00:10. Initial gap is `\[0,150)`, data `\[150,1150)`, track 2
//!    virtual gap `\[1150,1300)`, audio `\[1300,1400)`, postgap `\[1400,1410)`.
//!    Track 2 INDEX 01 is absolute 1300 = 00:17:25, program LBA 1150. Lead-out
//!    is 1410 = 00:18:60, LBA 1260. No second 150 is added to the FILE index.
//! 2. One 900-sector 2352 BINARY FILE: track 1 INDEX 01=0; track 2 INDEX 00=600,
//!    INDEX 01=750, INDEX 02=825. Track 1 program is absolute `\[150,750)`;
//!    track 2 stored gap `\[750,900)`, program `\[900,1050)`, INDEX 02 at 975.
//!    Lead-out=1050 (LBA 900). Sector 899 has track 02/index 00, relative 00:00:01;
//!    sector 900 has relative zero. Adding track 2 PREGAP=75 inserts `\[750,825)`,
//!    moves its stored gap to `\[825,975)`, INDEX 01 to 975, INDEX 02 to 1050 and
//!    lead-out to 1125. The 150 stored sectors are consumed only once in both cases.
//! 3. Decoded/trimmed mono at 48000 Hz has `N=48001`. Then `M=44101`, `F=76`,
//!    final-sector padding is `76*588-44101=587` pairs. In a shared audio FILE,
//!    a final track starting at FILE frame 10 has 66 sectors through EOF. Mono
//!    duplication changes bytes per pair, never these counts.
//!
//!
//! # Known unknowns
//!
//!
//! # References
//!
//! 1. **H1-H3** — 2352-byte audio sectors (588 pairs, 75/s), Mode 1 sync/header/2048/EDC/ECC, and P-W/Q packing: ECMA-130 recording format and the drive contract in `crates/top-mcd/src/cdd.rs`; `official` for formats, gate publication timing U-0213 `unknown`.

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

pub(crate) fn assemble(
    cue: &Path,
    files: &[PlannedFile],
    markers: Option<Vec<u8>>,
) -> Result<BuiltDisc, DiscError> {
    assemble_with_ready(cue, files, markers, None)
}

pub(super) fn assemble_with_ready(
    cue: &Path,
    files: &[PlannedFile],
    markers: Option<Vec<u8>>,
    ready_prefix: Option<u32>,
) -> Result<BuiltDisc, DiscError> {
    let mut tracks = Vec::new();
    let mut cursor = 0u32;
    for (file_index, file) in files.iter().enumerate() {
        let extents = extents(cue, file)?;
        for extent in extents {
            let marked = markers.is_some();
            if marked && extent.explicit_index_00 && extent.stored_gap == 0 {
                return Err(invalid(
                    cue,
                    "session-aware CUE has an empty stored INDEX 00",
                ));
            }
            let ready_prefix = ready_prefix.filter(|_| extent.number == 1 && !marked);
            let (pregap, virtual_status) = if let Some(prefix) = ready_prefix {
                (prefix, top_core::CdRawStatus::Unavailable)
            } else {
                (
                    virtual_pregap(cue, &extent, marked)?,
                    top_core::CdRawStatus::Synthesized,
                )
            };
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
                mode2: extent.mode2,
                start,
                index_one,
                indices,
                pregap,
                declared_pregap: extent.pregap_directive,
                virtual_status,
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
        markers,
        ..BuiltDisc::default()
    })
}

struct Extent {
    number: u8,
    control: u8,
    data: bool,
    mode2: bool,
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
        mode2: track.kind.mode2(),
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

fn virtual_pregap(cue: &Path, extent: &Extent, marked: bool) -> Result<u32, DiscError> {
    if extent.number != 1 || marked {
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
    } else if pregap > 0 {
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
        FileKind::Mp3 | FileKind::Flac | FileKind::Ogg => {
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
