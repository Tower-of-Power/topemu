// SPDX-License-Identifier: MPL-2.0
//! CUE grammar and bounds for disc import. Keywords are ASCII
//! case-insensitive. Paths stay inside the CUE's parent directory.
//!
//! # Used in
//!
//! Host disc import (`top-content`): every CUE/BIN, CUE/WAVE, CUE/FLAC,
//! CUE/OGG and CUE/MP3 container, and the embedded CUE sheets built by
//! `top-mmi-synth`. Timeline assembly is in `timeline.rs`; FILE payload
//! probing is in `import.rs`.
//!
//! # Overview
//!
//! One session, 1-99 tracks numbered consecutively from 01, 1-99 FILE
//! declarations, at most 100 index entries per track. Legacy directives
//! outside the table below are explicit `UnsupportedLayout` errors, never
//! silently skipped timing. All bounds are checked before allocating or
//! converting.
//!
//! # Behaviour and quirks
//!
//! ## CUE grammar and bounds
//!
//! One session, 1–99 tracks numbered consecutively from 01, 1–99 FILE declarations,
//! and at most 100 index entries per track (00–99). Reject unused FILE declarations
//! and re-opening the same resolved member in another FILE block; multiple tracks
//! inside one block are supported. Keywords and enum tokens are ASCII case-insensitive.
//! Accept spaces/tabs, LF/CRLF, a final line without newline, UTF-8 (optional UTF-8 BOM),
//! and BOM-marked UTF-16LE/BE converted strictly to UTF-8. Reject invalid encoding/NUL.
//! Limit original and converted text to 1 MiB each, 16384 lines, 4096 UTF-8 bytes per
//! line and 1024 UTF-8 bytes per member path. Check before allocating/converting.
//!
//! ```text
//! | Directive | Accepted form and ordering |
//! | `FILE path type` | Before its tracks. Path is unquoted without whitespace, or double-quoted including spaces; no escape syntax inside quotes. Type is BINARY, WAVE, MP3 or the project extensions FLAC and OGG. |
//! | `TRACK nn type` | Inside current FILE. Type is AUDIO, MODE1/2048, MODE1/2352, MODE2/2352 or CDI/2352, which is the same as MODE2/2352 (`doc`: libodraw, "CUE sheet format", track types). The Mode 2 types without sync and header (MODE2/2048, /2324, /2336, CDI/2336) are refused. |
//! | `FLAGS ...` | Once per track, before indices. PRE and DCP accepted; data bit derives from track type. PRE on data, 4CH, SCMS or unknown flags fail. |
//! | `PREGAP mm:ss:ff` | At most once, before indices. Adds virtual sectors; never consumes file bytes. |
//! | `INDEX nn mm:ss:ff` | Exactly one INDEX 01; optional 00 first and 02–99 afterwards. Numbers strictly increase; times strictly increase except equal 00/01 may describe an empty stored gap. No missing or duplicate 01. |
//! | `POSTGAP mm:ss:ff` | Once, after all indices. Adds virtual sectors after the stored extent. |
//! | `REM text`, `TITLE`, `PERFORMER`, `SONGWRITER`, `CATALOG`, `ISRC` | Preserve bounded text as provenance, with track/global scope. No CD-TEXT/MCN/ISRC Q synthesis in v1. Preserve REM LOOPSTART/LOOPEND/LOOPLENGTH verbatim for a future MD+ adapter; never loop on the host. |
//! ```
//!
//! Blank lines and full-line `;` or `//` comments are ignored. Unknown directives,
//! multi-session/layout REM commands (SESSION, LEAD-OUT, RUN-OUT, MSF), CDTEXTFILE,
//! and non-listed track/file types are explicit `UnsupportedLayout/UnsupportedFormat`,
//! not silently skipped timing. Metadata strings use the same quoting rule as paths.
//! Time is decimal `mm:ss:ff`, two digits per field, seconds 00–59 and frames 00–74;
//! `f = 4500*mm + 75*ss + ff`. All arithmetic is checked. Lead-out in the current
//! transport's absolute coordinate must be strictly below 450000, and every track
//! must have at least one sector at/after INDEX 01 before the next track start.
//!
//! Resolve relative paths from the CUE's parent. Accept `/` or `\` as separators;
//! reject absolute/drive/UNC paths and `..` escape outside that root, including via
//! symlinks. Search exact spelling first, then a unique ASCII-case-insensitive match
//! per component; diagnose multiple case-fold matches even if one spelling is exact.
//! No Unicode normalization or filesystem traversal order chooses a winner. Relative
//! subdirectories are allowed. Missing, unreadable and ambiguous members are distinct
//! errors. Never use a basename match from another library directory.
//!
//!
//! # Known unknowns
//!
//!
//! # References
//!
//! 1. **CUE** — [GNU ccd2cue manual](https://www.gnu.org/software/ccd2cue/manual/ccd2cue.html); [CUE conventions](https://wiki.hydrogenaudio.org/index.php?title=Cue_sheet); [libodraw CUE document](https://github.com/libyal/libodraw/blob/main/documentation/CUE%20sheet%20format.asciidoc) §§2.7, 2.9, 5.3, 5.6, 5.8, 5.10, 6.1. File-format documentation; no silicon confidence claim.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use super::error::{DiscError, ErrorKind};
use super::model::TextRecord;

pub(super) const MAX_TEXT: u64 = 1024 * 1024;
const MAX_LINES: usize = 16_384;
const MAX_LINE: usize = 4096;
const MAX_PATH: usize = 1024;
const MAX_FILES: usize = 99;
const MAX_TRACKS: usize = 99;
const MAX_INDICES: usize = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileKind {
    Binary,
    Wave,
    Mp3,
    Flac,
    Ogg,
}

impl FileKind {
    fn parse(token: &str) -> Option<Self> {
        if token.eq_ignore_ascii_case("BINARY") {
            Some(Self::Binary)
        } else if token.eq_ignore_ascii_case("WAVE") {
            Some(Self::Wave)
        } else if token.eq_ignore_ascii_case("MP3") {
            Some(Self::Mp3)
        } else if token.eq_ignore_ascii_case("FLAC") {
            Some(Self::Flac)
        } else if token.eq_ignore_ascii_case("OGG") {
            Some(Self::Ogg)
        } else {
            None
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Binary => "BINARY",
            Self::Wave => "WAVE",
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::Ogg => "OGG",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TrackKind {
    Audio,
    Mode1Cooked,
    Mode1Raw,
    Mode2Raw,
}

impl TrackKind {
    fn parse(token: &str) -> Option<Self> {
        if token.eq_ignore_ascii_case("AUDIO") {
            Some(Self::Audio)
        } else if token.eq_ignore_ascii_case("MODE1/2048") {
            Some(Self::Mode1Cooked)
        } else if token.eq_ignore_ascii_case("MODE1/2352") {
            Some(Self::Mode1Raw)
        } else if token.eq_ignore_ascii_case("MODE2/2352") || token.eq_ignore_ascii_case("CDI/2352")
        {
            Some(Self::Mode2Raw)
        } else {
            None
        }
    }

    pub(crate) fn data(self) -> bool {
        !matches!(self, Self::Audio)
    }

    pub(crate) fn mode2(self) -> bool {
        matches!(self, Self::Mode2Raw)
    }

    pub(crate) fn width(self) -> u32 {
        match self {
            Self::Mode1Cooked => 2048,
            Self::Audio | Self::Mode1Raw | Self::Mode2Raw => 2352,
        }
    }
}

#[allow(clippy::struct_excessive_bools)] // Each flag is an independent CUE state bit.
#[derive(Clone, Debug)]
pub(crate) struct CueTrack {
    pub number: u8,
    pub kind: TrackKind,
    pub pre: bool,
    pub dcp: bool,
    pub pregap: Option<u32>,
    pub indices: Vec<(u8, u32)>,
    pub postgap: Option<u32>,
    pub line: u32,
    flags_seen: bool,
    postgap_seen: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct CueFile {
    pub path: String,
    pub kind: FileKind,
    pub tracks: Vec<CueTrack>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct CueSheet {
    pub files: Vec<CueFile>,
    pub texts: Vec<TextRecord>,
    pub sessions: Option<Vec<u8>>,
}

pub(crate) fn load_sheet(path: &Path) -> Result<CueSheet, DiscError> {
    let bytes = read_bounded(path)?;
    let text = decode_text(path, &bytes)?;
    parse_sheet(path, &text)
}

pub(crate) fn load_mdplus_sheet(path: &Path) -> Result<CueSheet, DiscError> {
    let bytes = read_bounded(path)?;
    let text = decode_text(path, &bytes)?;
    // Validate only the MD+ extension; all C1 grammar and member rules remain shared.
    for (index, raw) in split_lines(&text).enumerate() {
        super::mdplus::validate_rem(path, index + 1, raw)?;
    }
    parse_sheet(path, &text).map_err(|error| {
        if error.kind() == ErrorKind::UnsupportedFormat {
            DiscError::new(error.kind(), format!("MegaSD MD+ supports uncompressed WAV/BIN only; MP3, FLAC and OGG import is refused without explicit transcoding. {}", error.detail()))
        } else { error }
    })
}

pub(super) fn read_bounded(path: &Path) -> Result<Vec<u8>, DiscError> {
    let meta = fs::metadata(path).map_err(|error| io_at(path, "stat cue", &error))?;
    if meta.len() > MAX_TEXT {
        return Err(bound(path, 0, "cue bytes", MAX_TEXT, meta.len()));
    }
    let declared = meta.len();
    let cap = declared.saturating_add(1);
    let file = File::open(path).map_err(|error| io_at(path, "open cue", &error))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve(usize_from(cap)?)
        .map_err(|_| alloc_failed("cue read"))?;
    file.take(cap)
        .read_to_end(&mut bytes)
        .map_err(|error| io_at(path, "read cue", &error))?;
    let observed = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if observed > declared || observed > MAX_TEXT {
        let limit = if observed > MAX_TEXT {
            MAX_TEXT
        } else {
            declared
        };
        return Err(bound(path, 0, "cue bytes", limit, observed));
    }
    Ok(bytes)
}

pub(super) fn decode_text(path: &Path, bytes: &[u8]) -> Result<String, DiscError> {
    if bytes.starts_with(&[0xff, 0xfe]) {
        decode_utf16(path, &bytes[2..], false)
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        decode_utf16(path, &bytes[2..], true)
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        utf8(path, &bytes[3..])
    } else {
        utf8(path, bytes)
    }
}

fn utf8(path: &Path, bytes: &[u8]) -> Result<String, DiscError> {
    let text = std::str::from_utf8(bytes).map_err(|_| encoding(path, "cue is not UTF-8"))?;
    if text.contains('\0') {
        return Err(encoding(path, "NUL in cue text"));
    }
    Ok(text.to_owned())
}

fn decode_utf16(path: &Path, bytes: &[u8], big_endian: bool) -> Result<String, DiscError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(encoding(path, "odd UTF-16 length"));
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    match utf16_utf8_len(pairs, big_endian) {
        Utf16Len::Encoding => return Err(encoding(path, "invalid UTF-16")),
        Utf16Len::Nul => return Err(encoding(path, "NUL in cue text")),
        Utf16Len::Over(observed) => {
            return Err(bound(path, 0, "converted cue bytes", MAX_TEXT, observed));
        }
        Utf16Len::Fits => {}
    }
    let mut units = Vec::new();
    units
        .try_reserve(pairs.len())
        .map_err(|_| alloc_failed("cue conversion"))?;
    for pair in pairs {
        units.push(utf16_unit(*pair, big_endian));
    }
    String::from_utf16(&units).map_err(|_| encoding(path, "invalid UTF-16"))
}

enum Utf16Len {
    Fits,
    Encoding,
    Nul,
    Over(u64),
}

fn utf16_utf8_len(pairs: &[[u8; 2]], big_endian: bool) -> Utf16Len {
    let mut total = 0u64;
    let mut index = 0usize;
    while index < pairs.len() {
        let unit = utf16_unit(pairs[index], big_endian);
        if unit == 0 {
            return Utf16Len::Nul;
        }
        let (advance, encoded) = if (0xD800..=0xDBFF).contains(&unit) {
            let Some(next) = pairs.get(index + 1) else {
                return Utf16Len::Encoding;
            };
            let low = utf16_unit(*next, big_endian);
            if !(0xDC00..=0xDFFF).contains(&low) {
                return Utf16Len::Encoding;
            }
            (2usize, 4u64)
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            return Utf16Len::Encoding;
        } else if unit < 0x80 {
            (1, 1)
        } else if unit < 0x800 {
            (1, 2)
        } else {
            (1, 3)
        };
        total = match total.checked_add(encoded) {
            Some(sum) => sum,
            None => return Utf16Len::Over(u64::MAX),
        };
        if total > MAX_TEXT {
            return Utf16Len::Over(total);
        }
        index += advance;
    }
    Utf16Len::Fits
}

fn utf16_unit(pair: [u8; 2], big_endian: bool) -> u16 {
    if big_endian {
        u16::from_be_bytes(pair)
    } else {
        u16::from_le_bytes(pair)
    }
}

fn encoding(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::TextEncoding,
        format!("{}: {detail}", path.display()),
    )
}

pub(super) fn parse_sheet(path: &Path, text: &str) -> Result<CueSheet, DiscError> {
    let mut files = Vec::new();
    let mut texts = Vec::new();
    let mut lines = 0usize;
    let mut sessions = super::session::SessionMarkers::default();
    for (index, raw) in split_lines(text).enumerate() {
        lines += 1;
        if lines > MAX_LINES {
            return Err(bound(
                path,
                lines,
                "lines",
                count_u64(MAX_LINES),
                count_u64(lines),
            ));
        }
        if raw.len() > MAX_LINE {
            return Err(bound(
                path,
                lines,
                "line bytes",
                count_u64(MAX_LINE),
                count_u64(raw.len()),
            ));
        }
        let line_no = u32::try_from(index + 1).unwrap_or(u32::MAX);
        if is_ignorable(raw) {
            continue;
        }
        dispatch(path, line_no, raw, &mut files, &mut texts, &mut sessions)?;
    }
    let sessions = sessions
        .finish()
        .map_err(|reason| layout(path, u32::try_from(lines).unwrap_or_default(), reason))?;
    finish_open_file(path, &files)?;
    if files.is_empty() {
        return Err(syntax(path, 1, "FILE", "cue has no FILE"));
    }
    let tracks = files.iter().map(|file| file.tracks.len()).sum::<usize>();
    if tracks == 0 {
        return Err(syntax(path, 1, "TRACK", "cue has no TRACK"));
    }
    check_track_numbers(path, &files)?;

    Ok(CueSheet {
        files,
        texts,
        sessions,
    })
}

fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    let mut ended = false;
    std::iter::from_fn(move || {
        if ended {
            return None;
        }
        if rest.is_empty() {
            ended = true;
            return None;
        }
        if let Some(pos) = rest.find('\n') {
            let (line, tail) = rest.split_at(pos);
            rest = &tail[1..];
            Some(line.strip_suffix('\r').unwrap_or(line))
        } else {
            ended = true;
            Some(rest.strip_suffix('\r').unwrap_or(rest))
        }
    })
}

fn is_ignorable(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with("//")
}

fn dispatch(
    path: &Path,
    line: u32,
    raw: &str,
    files: &mut Vec<CueFile>,
    texts: &mut Vec<TextRecord>,
    sessions: &mut super::session::SessionMarkers,
) -> Result<(), DiscError> {
    let trimmed = raw.trim();
    let (keyword, args) = split_keyword(trimmed);
    let column = column_of(raw, keyword);
    match keyword_kind(keyword) {
        Keyword::File => push_file(path, line, column, args, files)?,
        Keyword::Track => {
            push_track(path, line, column, args, files)?;
            if let Some(track) = files.last().and_then(|file| file.tracks.last()) {
                sessions.track(track.number);
            }
        }
        Keyword::Flags => push_flags(path, line, column, args, files)?,
        Keyword::Pregap => push_pregap(path, line, column, args, files)?,
        Keyword::Index => push_index(path, line, column, args, files)?,
        Keyword::Postgap => push_postgap(path, line, column, args, files)?,
        Keyword::Text(tag) => {
            let (directive, value) = split_keyword(args);
            if tag == "REM" && directive.eq_ignore_ascii_case("SESSION") {
                let next_track =
                    u8::try_from(files.iter().map(|file| file.tracks.len()).sum::<usize>() + 1)
                        .map_err(|_| layout(path, line, "too many tracks"))?;
                sessions
                    .declare(value, next_track)
                    .map_err(|reason| layout(path, line, reason))?;
            } else {
                push_text(path, line, column, tag, args, files, texts)?;
            }
        }
        Keyword::CdText => {
            return Err(layout(path, line, "CDTEXTFILE is outside the v1 subset"));
        }
        Keyword::Unknown => {
            return Err(layout(path, line, format!("unknown directive {keyword}")));
        }
    }
    Ok(())
}

enum Keyword {
    File,
    Track,
    Flags,
    Pregap,
    Index,
    Postgap,
    Text(&'static str),
    CdText,
    Unknown,
}

fn keyword_kind(keyword: &str) -> Keyword {
    if keyword.eq_ignore_ascii_case("FILE") {
        Keyword::File
    } else if keyword.eq_ignore_ascii_case("TRACK") {
        Keyword::Track
    } else if keyword.eq_ignore_ascii_case("FLAGS") {
        Keyword::Flags
    } else if keyword.eq_ignore_ascii_case("PREGAP") {
        Keyword::Pregap
    } else if keyword.eq_ignore_ascii_case("INDEX") {
        Keyword::Index
    } else if keyword.eq_ignore_ascii_case("POSTGAP") {
        Keyword::Postgap
    } else if keyword.eq_ignore_ascii_case("REM") {
        Keyword::Text("REM")
    } else if keyword.eq_ignore_ascii_case("TITLE") {
        Keyword::Text("TITLE")
    } else if keyword.eq_ignore_ascii_case("PERFORMER") {
        Keyword::Text("PERFORMER")
    } else if keyword.eq_ignore_ascii_case("SONGWRITER") {
        Keyword::Text("SONGWRITER")
    } else if keyword.eq_ignore_ascii_case("CATALOG") {
        Keyword::Text("CATALOG")
    } else if keyword.eq_ignore_ascii_case("ISRC") {
        Keyword::Text("ISRC")
    } else if keyword.eq_ignore_ascii_case("CDTEXTFILE") {
        Keyword::CdText
    } else {
        Keyword::Unknown
    }
}

fn push_file(
    path: &Path,
    line: u32,
    column: usize,
    args: &str,
    files: &mut Vec<CueFile>,
) -> Result<(), DiscError> {
    finish_open_file(path, files)?;
    if files.len() >= MAX_FILES {
        return Err(bound(
            path,
            line_usize(line),
            "FILE declarations",
            count_u64(MAX_FILES),
            count_u64(files.len()).saturating_add(1),
        ));
    }
    let (member, rest) = take_token(path, line, column, args)?;
    if member.len() > MAX_PATH {
        return Err(bound(
            path,
            line_usize(line),
            "path bytes",
            count_u64(MAX_PATH),
            count_u64(member.len()),
        ));
    }
    let (kind_token, extra) = take_token(path, line, column, rest)?;
    if !extra.is_empty() {
        return Err(syntax(
            path,
            line,
            "FILE",
            "unexpected tokens after the file type",
        ));
    }
    let Some(kind) = FileKind::parse(&kind_token) else {
        return Err(unsupported_format(
            path,
            line,
            format!("FILE type {kind_token} is not in the v1 subset"),
        ));
    };
    files.push(CueFile {
        path: member,
        kind,
        tracks: Vec::new(),
        line,
    });
    Ok(())
}

fn push_track(
    path: &Path,
    line: u32,
    column: usize,
    args: &str,
    files: &mut [CueFile],
) -> Result<(), DiscError> {
    let total: usize = files.iter().map(|item| item.tracks.len()).sum();
    if total >= MAX_TRACKS {
        return Err(bound(
            path,
            line_usize(line),
            "tracks",
            count_u64(MAX_TRACKS),
            count_u64(total).saturating_add(1),
        ));
    }
    let file = current_file(path, line, files)?;
    finish_track(path, file)?;
    let (number_token, rest) = take_token(path, line, column, args)?;
    let (kind_token, extra) = take_token(path, line, column, rest)?;
    if !extra.is_empty() {
        return Err(syntax(
            path,
            line,
            "TRACK",
            "unexpected tokens after the track type",
        ));
    }
    let number = track_number(path, line, &number_token)?;
    let Some(kind) = TrackKind::parse(&kind_token) else {
        return Err(unsupported_format(
            path,
            line,
            format!("TRACK type {kind_token} is not in the v1 subset"),
        ));
    };
    file.tracks.push(CueTrack {
        number,
        kind,
        pre: false,
        dcp: false,
        pregap: None,
        indices: Vec::new(),
        postgap: None,
        line,
        flags_seen: false,
        postgap_seen: false,
    });
    Ok(())
}

fn push_flags(
    path: &Path,
    line: u32,
    _column: usize,
    args: &str,
    files: &mut [CueFile],
) -> Result<(), DiscError> {
    let track = current_track(path, line, files)?;
    if track.flags_seen {
        return Err(syntax(path, line, "FLAGS", "FLAGS is repeated"));
    }
    if !track.indices.is_empty() || track.postgap_seen {
        return Err(syntax(
            path,
            line,
            "FLAGS",
            "FLAGS must come before indices",
        ));
    }
    if args.trim().is_empty() {
        return Err(syntax(path, line, "FLAGS", "FLAGS needs a flag"));
    }
    let (pre, dcp) = parse_flags(path, line, args, track.kind)?;
    track.pre = pre;
    track.dcp = dcp;
    track.flags_seen = true;
    Ok(())
}

fn parse_flags(
    path: &Path,
    line: u32,
    args: &str,
    kind: TrackKind,
) -> Result<(bool, bool), DiscError> {
    let mut pre = false;
    let mut dcp = false;
    for token in args.split_whitespace() {
        if token.eq_ignore_ascii_case("PRE") {
            if pre {
                return Err(syntax(path, line, "FLAGS", "PRE is repeated"));
            }
            if kind.data() {
                return Err(layout(path, line, "PRE is not valid on a data track"));
            }
            pre = true;
        } else if token.eq_ignore_ascii_case("DCP") {
            if dcp {
                return Err(syntax(path, line, "FLAGS", "DCP is repeated"));
            }
            dcp = true;
        } else if token.eq_ignore_ascii_case("4CH") || token.eq_ignore_ascii_case("SCMS") {
            return Err(layout(path, line, format!("flag {token} is outside v1")));
        } else {
            return Err(layout(path, line, format!("unknown flag {token}")));
        }
    }
    Ok((pre, dcp))
}

fn push_pregap(
    path: &Path,
    line: u32,
    column: usize,
    args: &str,
    files: &mut [CueFile],
) -> Result<(), DiscError> {
    let track = current_track(path, line, files)?;
    if track.pregap.is_some() {
        return Err(syntax(path, line, "PREGAP", "PREGAP is repeated"));
    }
    if !track.indices.is_empty() || track.postgap_seen {
        return Err(syntax(
            path,
            line,
            "PREGAP",
            "PREGAP must come before indices",
        ));
    }
    let (token, extra) = take_token(path, line, column, args)?;
    if !extra.is_empty() {
        return Err(syntax(
            path,
            line,
            "PREGAP",
            "unexpected tokens after the time",
        ));
    }
    track.pregap = Some(parse_time(path, line, "PREGAP", &token)?);
    Ok(())
}

fn push_index(
    path: &Path,
    line: u32,
    column: usize,
    args: &str,
    files: &mut [CueFile],
) -> Result<(), DiscError> {
    let track = current_track(path, line, files)?;
    if track.postgap_seen {
        return Err(syntax(
            path,
            line,
            "INDEX",
            "INDEX must come before POSTGAP",
        ));
    }
    if track.indices.len() >= MAX_INDICES {
        return Err(bound(
            path,
            line_usize(line),
            "indices",
            count_u64(MAX_INDICES),
            count_u64(track.indices.len()).saturating_add(1),
        ));
    }
    let (number_token, rest) = take_token(path, line, column, args)?;
    let (time_token, extra) = take_token(path, line, column, rest)?;
    if !extra.is_empty() {
        return Err(syntax(
            path,
            line,
            "INDEX",
            "unexpected tokens after the time",
        ));
    }
    let number = index_number(path, line, &number_token)?;
    let frames = parse_time(path, line, "INDEX", &time_token)?;
    validate_index(path, line, track, number, frames)?;
    track.indices.push((number, frames));
    Ok(())
}

fn validate_index(
    path: &Path,
    line: u32,
    track: &CueTrack,
    number: u8,
    frames: u32,
) -> Result<(), DiscError> {
    if let Some(&(prev_n, prev_t)) = track.indices.last() {
        if number <= prev_n {
            return Err(invalid(
                path,
                line,
                format!("index {number:02} does not follow {prev_n:02}"),
            ));
        }
        if frames < prev_t || (frames == prev_t && !(prev_n == 0 && number == 1)) {
            return Err(invalid(
                path,
                line,
                format!("index {number:02} time does not increase"),
            ));
        }
    } else if number > 1 {
        return Err(invalid(
            path,
            line,
            format!("index {number:02} appears before INDEX 01"),
        ));
    }
    if number == 0 && !track.indices.is_empty() {
        return Err(invalid(path, line, "INDEX 00 is not the first index"));
    }
    Ok(())
}

fn push_postgap(
    path: &Path,
    line: u32,
    column: usize,
    args: &str,
    files: &mut [CueFile],
) -> Result<(), DiscError> {
    let track = current_track(path, line, files)?;
    if track.postgap_seen {
        return Err(syntax(path, line, "POSTGAP", "POSTGAP is repeated"));
    }
    if track.indices.is_empty() {
        return Err(syntax(
            path,
            line,
            "POSTGAP",
            "POSTGAP must follow the indices",
        ));
    }
    let (token, extra) = take_token(path, line, column, args)?;
    if !extra.is_empty() {
        return Err(syntax(
            path,
            line,
            "POSTGAP",
            "unexpected tokens after the time",
        ));
    }
    track.postgap = Some(parse_time(path, line, "POSTGAP", &token)?);
    track.postgap_seen = true;
    Ok(())
}

fn push_text(
    path: &Path,
    line: u32,
    column: usize,
    tag: &'static str,
    args: &str,
    files: &[CueFile],
    texts: &mut Vec<TextRecord>,
) -> Result<(), DiscError> {
    if tag == "REM" && session_rem(args) {
        return Err(layout(
            path,
            line,
            format!("REM {} is a layout command outside v1", args.trim()),
        ));
    }
    let value = if args.starts_with('"') {
        let (token, extra) = take_token(path, line, column, args)?;
        if !extra.is_empty() {
            return Err(syntax(
                path,
                line,
                tag,
                "unexpected tokens after the quoted text",
            ));
        }
        token
    } else if quoted_metadata(tag) && args.split_whitespace().nth(1).is_some() {
        return Err(syntax(path, line, tag, "multiword text must be quoted"));
    } else {
        args.trim().to_string()
    };
    if value.len() > MAX_LINE {
        return Err(bound(
            path,
            line_usize(line),
            "text bytes",
            count_u64(MAX_LINE),
            count_u64(value.len()),
        ));
    }
    let track = files
        .last()
        .and_then(|file| file.tracks.last().map(|track| track.number));
    texts.push(TextRecord {
        track,
        tag: tag.to_string(),
        value,
    });
    Ok(())
}

fn quoted_metadata(tag: &str) -> bool {
    matches!(tag, "TITLE" | "PERFORMER" | "SONGWRITER")
}

fn session_rem(args: &str) -> bool {
    let first = args.split_whitespace().next().unwrap_or("");
    ["LEAD-OUT", "RUN-OUT", "MSF"]
        .iter()
        .any(|word| first.eq_ignore_ascii_case(word))
}

fn finish_open_file(path: &Path, files: &[CueFile]) -> Result<(), DiscError> {
    let Some(file) = files.last() else {
        return Ok(());
    };
    if file.tracks.is_empty() {
        return Err(syntax(
            path,
            file.line,
            "FILE",
            format!("unused FILE {}", file.path),
        ));
    }
    finish_track(path, file)
}

fn finish_track(path: &Path, file: &CueFile) -> Result<(), DiscError> {
    let Some(track) = file.tracks.last() else {
        return Ok(());
    };
    require_index_01(path, track)
}

fn require_index_01(path: &Path, track: &CueTrack) -> Result<(), DiscError> {
    if !track.indices.iter().any(|(number, _)| *number == 1) {
        return Err(syntax(
            path,
            track.line,
            "INDEX",
            format!("track {:02} is missing INDEX 01", track.number),
        ));
    }
    if track
        .indices
        .iter()
        .filter(|(number, _)| *number == 1)
        .count()
        != 1
    {
        return Err(syntax(
            path,
            track.line,
            "INDEX",
            format!("track {:02} has a duplicate INDEX 01", track.number),
        ));
    }
    Ok(())
}

fn check_track_numbers(path: &Path, files: &[CueFile]) -> Result<(), DiscError> {
    let mut expected = 1u8;
    for file in files {
        for track in &file.tracks {
            if track.number != expected {
                let kind = if files
                    .iter()
                    .flat_map(|item| &item.tracks)
                    .filter(|item| item.number == track.number)
                    .count()
                    > 1
                {
                    format!("duplicate track {:02}", track.number)
                } else {
                    format!(
                        "track {:02} is not consecutive (expected {:02})",
                        track.number, expected
                    )
                };
                return Err(syntax(path, track.line, "TRACK", kind));
            }
            expected = expected.saturating_add(1);
        }
    }
    Ok(())
}

fn current_file<'a>(
    path: &Path,
    line: u32,
    files: &'a mut [CueFile],
) -> Result<&'a mut CueFile, DiscError> {
    files
        .last_mut()
        .ok_or_else(|| syntax(path, line, "TRACK", "TRACK is outside a FILE"))
}

fn current_track<'a>(
    path: &Path,
    line: u32,
    files: &'a mut [CueFile],
) -> Result<&'a mut CueTrack, DiscError> {
    let file = current_file(path, line, files)?;
    file.tracks
        .last_mut()
        .ok_or_else(|| syntax(path, line, "TRACK", "directive is outside a TRACK"))
}

fn track_number(path: &Path, line: u32, token: &str) -> Result<u8, DiscError> {
    let value = two_digits(token)
        .ok_or_else(|| syntax(path, line, "TRACK", "track number must be two digits"))?;
    if value == 0 {
        return Err(syntax(path, line, "TRACK", "track 00 is not valid"));
    }
    u8::try_from(value).map_err(|_| syntax(path, line, "TRACK", "track number overflowed"))
}

fn index_number(path: &Path, line: u32, token: &str) -> Result<u8, DiscError> {
    let value = two_digits(token)
        .ok_or_else(|| syntax(path, line, "INDEX", "index number must be two digits"))?;
    u8::try_from(value).map_err(|_| syntax(path, line, "INDEX", "index number overflowed"))
}

pub(crate) fn parse_time(
    path: &Path,
    line: u32,
    directive: &str,
    token: &str,
) -> Result<u32, DiscError> {
    let mut parts = token.split(':');
    let (Some(mm), Some(ss), Some(ff), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(syntax(
            path,
            line,
            directive,
            format!("malformed time {token}"),
        ));
    };
    let mm = two_digits(mm)
        .ok_or_else(|| syntax(path, line, directive, format!("malformed time {token}")))?;
    let ss = two_digits(ss)
        .ok_or_else(|| syntax(path, line, directive, format!("malformed time {token}")))?;
    let ff = two_digits(ff)
        .ok_or_else(|| syntax(path, line, directive, format!("malformed time {token}")))?;
    if ss > 59 || ff > 74 {
        return Err(syntax(
            path,
            line,
            directive,
            format!("malformed time {token}"),
        ));
    }
    mm.checked_mul(4500)
        .and_then(|minutes| {
            ss.checked_mul(75)
                .and_then(|seconds| minutes.checked_add(seconds))
        })
        .and_then(|sum| sum.checked_add(ff))
        .ok_or_else(|| {
            DiscError::new(
                ErrorKind::ArithmeticOverflow,
                format!("{}:{line}: time {token} overflowed", path.display()),
            )
        })
}

fn two_digits(token: &str) -> Option<u32> {
    let bytes = token.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit() {
        Some(u32::from(bytes[0] - b'0') * 10 + u32::from(bytes[1] - b'0'))
    } else {
        None
    }
}

fn split_keyword(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    let end = line.find(char::is_whitespace).unwrap_or(line.len());
    let (keyword, rest) = line.split_at(end);
    (keyword, rest.trim_start())
}

fn take_token<'a>(
    path: &Path,
    line: u32,
    column: usize,
    input: &'a str,
) -> Result<(String, &'a str), DiscError> {
    let input = input.trim_start();
    if input.is_empty() {
        return Err(syntax_at(path, line, column, "missing token"));
    }
    if let Some(rest) = input.strip_prefix('"') {
        let Some(end) = rest.find('"') else {
            return Err(syntax_at(path, line, column, "unclosed quote"));
        };
        let (body, after) = rest.split_at(end);
        let after = &after[1..];
        if let Some(next) = after.chars().next()
            && !next.is_whitespace()
        {
            return Err(syntax_at(
                path,
                line,
                column,
                "quoted token is not separated from the next token",
            ));
        }
        Ok((body.to_string(), after.trim_start()))
    } else {
        let end = input.find(char::is_whitespace).unwrap_or(input.len());
        let (body, after) = input.split_at(end);
        Ok((body.to_string(), after.trim_start()))
    }
}

fn column_of(raw: &str, keyword: &str) -> usize {
    raw.find(keyword)
        .map_or(1, |offset| raw[..offset].chars().count() + 1)
}

/// Resolve the binary BIN files referenced by a CUE sheet without reading
/// their contents. An unreadable member does not hide the other references.
///
/// # Errors
/// Returns an error if the sheet cannot be read or parsed.
pub fn cue_bin_members(path: &Path) -> Result<Vec<PathBuf>, DiscError> {
    Ok(load_sheet(path)?
        .files
        .into_iter()
        .filter(|file| file.kind == FileKind::Binary)
        .filter_map(|file| {
            let member = resolve_member(path, &file.path).ok()?;
            member
                .extension()?
                .eq_ignore_ascii_case("bin")
                .then_some(member)
        })
        .collect())
}

/// Paths to watch for repairs to a CUE whose media could not be probed.
/// A missing member contributes the directory where lookup stopped.
///
/// # Errors
/// Returns an error if the sheet cannot be read or parsed.
pub fn cue_watch_paths(path: &Path) -> Result<Vec<PathBuf>, DiscError> {
    let mut paths = Vec::new();
    for file in load_sheet(path)?.files {
        let _ = resolve_member_with(path, &file.path, |entry| paths.push(entry.to_owned()));
    }
    paths.sort_unstable();
    paths.dedup();
    Ok(paths)
}

/// Resolve a CUE path token against the sheet's parent. Rejects escapes.
pub(crate) fn resolve_member(cue: &Path, token: &str) -> Result<PathBuf, DiscError> {
    resolve_member_with(cue, token, |_| {})
}

fn resolve_member_with(
    cue: &Path,
    token: &str,
    mut watch: impl FnMut(&Path),
) -> Result<PathBuf, DiscError> {
    let parent = match cue.parent() {
        Some(path) if !path.as_os_str().is_empty() => path,
        _ => Path::new("."),
    };
    let root =
        fs::canonicalize(parent).map_err(|error| io_at(cue, "stat cue directory", &error))?;
    let parts = lexical(cue, token)?;
    let mut current = root.clone();
    for part in &parts {
        watch(&current);
        let name = pick_component(cue, token, &current, part)?;
        current.push(&name);
        if fs::symlink_metadata(&current)
            .map_err(|error| io_at(cue, "stat member", &error))?
            .file_type()
            .is_symlink()
        {
            current = fs::canonicalize(&current).map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    missing(cue, token)
                } else {
                    io_at(cue, "resolve symlink", &error)
                }
            })?;
            if !current.starts_with(&root) {
                return Err(unsafe_path(cue, token, "symlink leaves the cue directory"));
            }
        }
    }
    if !current.starts_with(&root) {
        return Err(unsafe_path(cue, token, "path leaves the cue directory"));
    }
    let meta = fs::metadata(&current).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            missing(cue, token)
        } else {
            io_at(cue, "stat member", &error)
        }
    })?;
    watch(&current);
    if !meta.is_file() {
        return Err(io_msg(cue, token, "open", "not a regular file"));
    }
    Ok(current)
}

pub(super) fn lexical(cue: &Path, token: &str) -> Result<Vec<String>, DiscError> {
    if token.is_empty() || token.as_bytes().contains(&0) {
        return Err(DiscError::new(
            ErrorKind::TextEncoding,
            format!("{}: empty or NUL path", cue.display()),
        ));
    }
    if token.starts_with('/') || token.starts_with('\\') || token.starts_with("//") {
        return Err(unsafe_path(cue, token, "absolute or UNC path"));
    }
    if token.len() >= 2 && token.as_bytes()[1] == b':' {
        return Err(unsafe_path(cue, token, "drive path"));
    }
    let mut parts = Vec::new();
    for part in token.split(['/', '\\']) {
        if part == "." {
            continue;
        }
        if part.is_empty() {
            return Err(unsafe_path(cue, token, "empty path component"));
        }
        if part == ".." {
            if parts.pop().is_none() {
                return Err(unsafe_path(cue, token, "path escapes the cue directory"));
            }
            continue;
        }
        parts.push(part.to_string());
    }
    if parts.is_empty() {
        return Err(unsafe_path(cue, token, "path has no member name"));
    }
    Ok(parts)
}

fn pick_component(cue: &Path, token: &str, dir: &Path, name: &str) -> Result<String, DiscError> {
    let mut found = Vec::new();
    let entries = fs::read_dir(dir).map_err(|error| io_at(cue, "read directory", &error))?;
    for entry in entries {
        let entry = entry.map_err(|error| io_at(cue, "read directory", &error))?;
        let file_name = entry.file_name();
        let Some(text) = file_name.to_str() else {
            continue;
        };
        if text.eq_ignore_ascii_case(name) {
            found.push(text.to_string());
            if found.len() > 8 {
                break;
            }
        }
    }
    match found.len() {
        0 => Err(missing(cue, token)),
        1 => Ok(found.remove(0)),
        _ => Err(DiscError::new(
            ErrorKind::AmbiguousMember,
            format!(
                "{}: member {token} matches {}",
                cue.display(),
                found.join(", ")
            ),
        )),
    }
}

fn count_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

fn line_usize(line: u32) -> usize {
    usize::try_from(line).unwrap_or(usize::MAX)
}

fn usize_from(value: u64) -> Result<usize, DiscError> {
    usize::try_from(value)
        .map_err(|_| DiscError::new(ErrorKind::ArithmeticOverflow, "length did not fit in usize"))
}

fn syntax(path: &Path, line: u32, directive: &str, detail: impl AsRef<str>) -> DiscError {
    DiscError::new(
        ErrorKind::CueSyntax,
        format!(
            "{}:{line}: {directive}: {}",
            path.display(),
            detail.as_ref()
        ),
    )
}

fn syntax_at(path: &Path, line: u32, column: usize, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::CueSyntax,
        format!("{}:{line}:{column}: {detail}", path.display()),
    )
}

fn layout(path: &Path, line: u32, detail: impl AsRef<str>) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedLayout,
        format!("{}:{line}: {}", path.display(), detail.as_ref()),
    )
}

fn unsupported_format(path: &Path, line: u32, detail: impl AsRef<str>) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedFormat,
        format!(
            "{}:{line}: {} unsupported in this build",
            path.display(),
            detail.as_ref()
        ),
    )
}

fn invalid(path: &Path, line: u32, detail: impl AsRef<str>) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidTimeline,
        format!("{}:{line}: {}", path.display(), detail.as_ref()),
    )
}

fn bound(path: &Path, line: usize, what: &str, limit: u64, observed: u64) -> DiscError {
    DiscError::new(
        ErrorKind::BoundExceeded,
        format!(
            "{}:{line}: {what} bound {limit}, observed {observed}",
            path.display()
        ),
    )
}

fn missing(cue: &Path, member: &str) -> DiscError {
    DiscError::new(
        ErrorKind::MissingMember,
        format!("{}: missing member {member}", cue.display()),
    )
    .with_missing_member(member)
}

fn unsafe_path(cue: &Path, member: &str, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsafePath,
        format!("{}: member {member}: {detail}", cue.display()),
    )
}

fn io_at(path: &Path, operation: &str, error: &std::io::Error) -> DiscError {
    io_msg(path, "", operation, &error.to_string())
}

fn io_msg(cue: &Path, member: &str, operation: &str, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{}: {operation} {member}: {detail}", cue.display()),
    )
}

fn alloc_failed(stage: &str) -> DiscError {
    DiscError::new(
        ErrorKind::AllocationFailed,
        format!("allocation failed during {stage}"),
    )
}
