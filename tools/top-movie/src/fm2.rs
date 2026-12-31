// SPDX-License-Identifier: MPL-2.0
//! Public FM2 v3 text movies, and their conversion to a movie that is not bound
//! to a machine (ADR-0042 §2.14).
//!
//! # Overview
//!
//! Reads the public FM2 version 3 text format (`<key> <value>` header lines followed
//! by pipe-delimited `|cmd|p0|p1|p2|` frame rows). [`import`] makes a movie of the
//! common container out of it: it starts at power-on, holds the input and has no
//! manifest and no anchors, so it is not a verified run of the original author.
//!
//! # Conversion contract and quirks
//!
//! 1. **One row is one turn.** Row `k` is admitted before field `k` runs, so the
//!    converter needs no timing of a console. How rows line up with the fields of
//!    the recording emulator is `U-3796`, and its lag frames are not modelled.
//! 2. **Accepted syntax:** Both LF (`\n`) and CRLF (`\r\n`) line endings are accepted,
//!    and an optional leading UTF-8 BOM is stripped. Blank lines (empty or whitespace
//!    only) and column-0 `#`-prefixed comment lines are ignored; trailing whitespace
//!    in header values (such as `palFlag 0 `) and indented `#` comments are rejected.
//!    Non-input lines appearing after the first `|` input row are rejected.
//! 3. **Controller bit order (`RLDUTSBA`):** Standard gamepad columns must be 8
//!    characters wide in FM2 order `R, L, D, U, T (Start), S (Select), B, A`, mapped
//!    onto the serial bits of the controller (`0x80` down to `0x01`). Any character
//!    other than `'.'` or `' '` sets that button. Disconnected ports (`port0 0` or
//!    `port1 0`) must have empty pad columns.
//! 4. **Command bits:** Bit 0 (`0x01`) is a soft reset, admitted before the pads of
//!    its row. All other command bits — hard reset (`0x02`), FDS disk insert/select
//!    (`0x04`/`0x08`), Vs. System insert coin (`0x10`), and any unrecognized upper
//!    bits (`0x20..=0x80`) — are refused with typed [`Fm2Unsupported`] errors.
//! 5. **`microphone 1` header metadata:** Public FM2 v3 records `microphone 1` in the
//!    header without a dedicated per-frame microphone column or documented `cmd` bit
//!    in standard `|cmd|p0|p1|p2|` rows. The microphone stays quiet, and the flag is
//!    kept as a text about the movie.
//! 6. **Deduplicated pad transitions:** Both ports have a record in turn 0, and later
//!    turns have one only when the buttons of a port change.
//! 7. **What the movie cannot say:** no host event unplugs the pad of a port, so
//!    [`import`] refuses `port0 0` and `port1 0`. The timing (`palFlag`) is a text
//!    about the movie: only the live console that the movie is bound to has one.
//!
//! # References
//!
//! 1. `docs/adr/0042-movie-container.md` §2.14, converters and what they cannot know.
//! 2. `docs/unknowns/U-3796-community-movie-frame-alignment.md`.
//! 3. `crates/top-session/src/nes/host.rs`, `pad_bits`: host buttons to serial bits.
//! 4. Public FM2 v3 text movie format specification (`TASVideos` / FCEUX FM2 docs).

use std::fmt;

use top_host_api::{HostEvent, HostEventKind, ResetKind, Time};
use top_workbench::{
    ANCHOR_INTERVAL, BenchMovie, InputRouter, Manifest, MovieDefect, MovieStart, Recorder, Route,
    SeatIndex,
};

const FLAG_PAL: u8 = 1 << 0;
const FLAG_MICROPHONE: u8 = 1 << 1;
const FLAG_NEW_PPU: u8 = 1 << 2;

const CMD_SOFT_RESET: u8 = 0x01;
const CMD_HARD_RESET: u8 = 0x02;
const CMD_FDS_INSERT: u8 = 0x04;
const CMD_FDS_SELECT: u8 = 0x08;
const CMD_VS_INSERT_COIN: u8 = 0x10;

/// The serial bits of the columns `RLDUTSBA`, in that order.
const FM2_BUTTON_ORDER: [u8; 8] = [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01];

/// The host button of each serial bit, from bit 0 (A) up. The NES session
/// reads a pad event the other way round.
const HOST_BUTTONS: [u8; 8] = [8, 0, 2, 3, 4, 5, 6, 7];

/// A movie of this format is of one console.
const SEAT: SeatIndex = SeatIndex(0);

/// Parsed FM2 v3 header metadata.
///
/// What [`parse_fm2`] refuses has no field here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fm2Header {
    pub emu_version: Option<String>,
    pub rerecord_count: Option<u64>,
    pub rom_filename: Option<String>,
    pub rom_checksum: Option<String>,
    pub guid: Option<String>,
    pub port0: u8,
    pub port1: u8,
    pub subtitles: Vec<(u64, String)>,
    pub comments: Vec<String>,
    flags: u8,
}

impl Fm2Header {
    /// Whether `palFlag 1` was declared in the header.
    #[must_use]
    pub const fn pal_flag(&self) -> bool {
        (self.flags & FLAG_PAL) != 0
    }

    /// Whether `microphone 1` was declared in the header.
    #[must_use]
    pub const fn microphone(&self) -> bool {
        (self.flags & FLAG_MICROPHONE) != 0
    }

    /// Whether `NewPPU 1` was declared in the header.
    #[must_use]
    pub const fn new_ppu(&self) -> bool {
        (self.flags & FLAG_NEW_PPU) != 0
    }
}

/// One decoded FM2 v3 input frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fm2Frame {
    /// Whether the soft-reset command bit (`0x01`) is asserted on this row.
    pub soft_reset: bool,
    /// Port 0 button mask in serial order, A in bit 0 (`0` when `port0 == 0`).
    pub port0: u8,
    /// Port 1 button mask in serial order, A in bit 0 (`0` when `port1 == 0`).
    pub port1: u8,
}

/// Parsed FM2 v3 movie ready for inspection or [`import`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fm2Movie {
    pub header: Fm2Header,
    pub frames: Vec<Fm2Frame>,
}

/// Specific FM2 v3 feature that `TopEmu` cannot reproduce faithfully.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fm2Unsupported {
    /// Binary input log (`binary 1`).
    BinaryLog,
    /// Movie anchored to an external savestate (`savestate` header present).
    Savestate,
    /// Famicom Disk System movie (`FDS 1`).
    Fds,
    /// Four Score 4-player adapter (`fourscore 1`).
    FourScore,
    /// Unsupported controller device on `port0` or `port1` (only `0` none and `1` gamepad are supported).
    PortDevice { port: u8, device: u8 },
    /// Non-zero Famicom expansion port (`port2 != 0`).
    ExpansionPort(u8),
    /// A port without a pad (`port0 0` or `port1 0`). No host event unplugs it.
    DetachedPad { port: u8 },
    /// Hard reset / power-cycle command bit (`0x02`) on an input row.
    HardReset { line: usize },
    /// FDS disk command bit (`0x04` insert or `0x08` select) on an input row.
    FdsCommand { line: usize, command: u8 },
    /// Vs. System insert-coin command bit (`0x10`) on an input row.
    VsInsertCoin { line: usize },
    /// Unrecognized command bit outside `0x01..=0x10` on an input row.
    UnknownCommand { line: usize, command: u8 },
}

impl fmt::Display for Fm2Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::BinaryLog => f.write_str("unsupported FM2 binary input log (binary 1)"),
            Self::Savestate => f.write_str("unsupported FM2 savestate-anchored movie"),
            Self::Fds => f.write_str("unsupported FM2 Famicom Disk System movie (FDS 1)"),
            Self::FourScore => f.write_str("unsupported FM2 Four Score movie (fourscore 1)"),
            Self::PortDevice { port, device } => {
                write!(f, "unsupported FM2 port{port} device id {device}")
            }
            Self::ExpansionPort(device) => {
                write!(f, "unsupported FM2 expansion port2 device id {device}")
            }
            Self::DetachedPad { port } => {
                write!(
                    f,
                    "a movie cannot hold port{port} without a pad (port{port} 0)"
                )
            }
            Self::HardReset { line } => {
                write!(f, "FM2 line {line}: unsupported hard reset command (0x02)")
            }
            Self::FdsCommand { line, command } => {
                write!(
                    f,
                    "FM2 line {line}: unsupported FDS command bits (0x{command:02x})"
                )
            }
            Self::VsInsertCoin { line } => {
                write!(
                    f,
                    "FM2 line {line}: unsupported Vs. System insert coin command (0x10)"
                )
            }
            Self::UnknownCommand { line, command } => {
                write!(
                    f,
                    "FM2 line {line}: unsupported unknown command bits (0x{command:02x})"
                )
            }
        }
    }
}

impl std::error::Error for Fm2Unsupported {}

/// Error returned while parsing or importing an FM2 v3 movie.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fm2Error {
    /// Required FM2 v3 header key was absent.
    MissingHeader(&'static str),
    /// `version` header was not `3`.
    UnsupportedVersion(u32),
    /// Header line was syntactically invalid or used an unrecognized key.
    MalformedHeader { line: usize, detail: &'static str },
    /// Header line had a syntactically invalid value for a known key.
    InvalidHeaderValue { line: usize, key: &'static str },
    /// Non-repeatable header key appeared more than once.
    DuplicateHeader { line: usize, key: &'static str },
    /// Input row was syntactically invalid.
    MalformedInput { line: usize, detail: &'static str },
    /// Controller column did not match the declared port device length or emptiness.
    InvalidPadField { line: usize, port: u8 },
    /// Movie uses a feature that cannot be reproduced on `TopEmu`.
    Unsupported(Fm2Unsupported),
    /// The movie does not fit the container.
    Defect(MovieDefect),
}

impl fmt::Display for Fm2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::MissingHeader(key) => write!(f, "missing required FM2 header '{key}'"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported FM2 version {version} (expected 3)")
            }
            Self::MalformedHeader { line, detail } => {
                write!(f, "FM2 line {line}: malformed header ({detail})")
            }
            Self::InvalidHeaderValue { line, key } => {
                write!(f, "FM2 line {line}: invalid value for FM2 header '{key}'")
            }
            Self::DuplicateHeader { line, key } => {
                write!(f, "FM2 line {line}: duplicate FM2 header '{key}'")
            }
            Self::MalformedInput { line, detail } => {
                write!(f, "FM2 line {line}: malformed input row ({detail})")
            }
            Self::InvalidPadField { line, port } => {
                write!(f, "FM2 line {line}: invalid pad column for port{port}")
            }
            Self::Unsupported(reason) => fmt::Display::fmt(&reason, f),
            Self::Defect(defect) => write!(f, "the movie does not fit the container: {defect:?}"),
        }
    }
}

impl std::error::Error for Fm2Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Unsupported(reason) = self {
            Some(reason)
        } else {
            None
        }
    }
}

#[derive(Default)]
struct HeaderBuilder {
    version: Option<u32>,
    emu_version: Option<String>,
    rerecord_count: Option<u64>,
    pal_flag: Option<bool>,
    rom_filename: Option<String>,
    rom_checksum: Option<String>,
    guid: Option<String>,
    fourscore: Option<bool>,
    microphone: Option<bool>,
    port0: Option<u8>,
    port1: Option<u8>,
    port2: Option<u8>,
    fds: Option<bool>,
    new_ppu: Option<bool>,
    savestate: Option<String>,
    binary: Option<bool>,
    subtitles: Vec<(u64, String)>,
    comments: Vec<String>,
}

impl HeaderBuilder {
    fn parse_line(&mut self, line: usize, raw: &str) -> Result<(), Fm2Error> {
        let (key, value) = raw.split_once(' ').unwrap_or((raw, ""));
        if key.is_empty() {
            return Err(Fm2Error::MalformedHeader {
                line,
                detail: "empty header key",
            });
        }
        if self.parse_flag_or_port(line, key, value)? {
            return Ok(());
        }
        self.parse_metadata(line, key, value)
    }

    fn parse_flag_or_port(
        &mut self,
        line: usize,
        key: &str,
        value: &str,
    ) -> Result<bool, Fm2Error> {
        let (slot, label) = match key {
            "palFlag" => (&mut self.pal_flag, "palFlag"),
            "fourscore" => (&mut self.fourscore, "fourscore"),
            "microphone" => (&mut self.microphone, "microphone"),
            "FDS" => (&mut self.fds, "FDS"),
            "NewPPU" => (&mut self.new_ppu, "NewPPU"),
            "binary" => (&mut self.binary, "binary"),
            "port0" => {
                set_once(
                    &mut self.port0,
                    parse_u8(line, "port0", value)?,
                    line,
                    "port0",
                )?;
                return Ok(true);
            }
            "port1" => {
                set_once(
                    &mut self.port1,
                    parse_u8(line, "port1", value)?,
                    line,
                    "port1",
                )?;
                return Ok(true);
            }
            "port2" => {
                set_once(
                    &mut self.port2,
                    parse_u8(line, "port2", value)?,
                    line,
                    "port2",
                )?;
                return Ok(true);
            }
            _ => return Ok(false),
        };
        set_once(slot, parse_bool_flag(line, label, value)?, line, label)?;
        Ok(true)
    }

    fn parse_metadata(&mut self, line: usize, key: &str, value: &str) -> Result<(), Fm2Error> {
        match key {
            "version" => {
                let parsed = parse_u32(line, "version", value)?;
                set_once(&mut self.version, parsed, line, "version")?;
            }
            "emuVersion" => {
                if value.is_empty() {
                    return Err(Fm2Error::InvalidHeaderValue {
                        line,
                        key: "emuVersion",
                    });
                }
                set_once(
                    &mut self.emu_version,
                    String::from(value),
                    line,
                    "emuVersion",
                )?;
            }
            "rerecordCount" => {
                let parsed = parse_u64(line, "rerecordCount", value)?;
                set_once(&mut self.rerecord_count, parsed, line, "rerecordCount")?;
            }
            "romFilename" => {
                set_once(
                    &mut self.rom_filename,
                    String::from(value),
                    line,
                    "romFilename",
                )?;
            }
            "romChecksum" => {
                set_once(
                    &mut self.rom_checksum,
                    String::from(value),
                    line,
                    "romChecksum",
                )?;
            }
            "guid" => set_once(&mut self.guid, String::from(value), line, "guid")?,
            "savestate" => {
                set_once(&mut self.savestate, String::from(value), line, "savestate")?;
            }
            "subtitle" => {
                let (frame_str, text) = value.split_once(' ').unwrap_or((value, ""));
                let frame = parse_u64(line, "subtitle", frame_str)?;
                self.subtitles.push((frame, String::from(text)));
            }
            "comment" => self.comments.push(String::from(value)),
            _ => {
                if self.binary == Some(true) {
                    return Err(Fm2Error::Unsupported(Fm2Unsupported::BinaryLog));
                }
                return Err(Fm2Error::MalformedHeader {
                    line,
                    detail: "unknown header key",
                });
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Fm2Header, Fm2Error> {
        let version = self.version.ok_or(Fm2Error::MissingHeader("version"))?;
        if version != 3 {
            return Err(Fm2Error::UnsupportedVersion(version));
        }
        let pal_flag = self.pal_flag.ok_or(Fm2Error::MissingHeader("palFlag"))?;
        let pad_zero_dev = self.port0.ok_or(Fm2Error::MissingHeader("port0"))?;
        let pad_one_dev = self.port1.ok_or(Fm2Error::MissingHeader("port1"))?;
        let expansion_dev = self.port2.unwrap_or(0);
        let fourscore = self.fourscore.unwrap_or(false);
        let microphone = self.microphone.unwrap_or(false);
        let fds = self.fds.unwrap_or(false);
        let new_ppu = self.new_ppu.unwrap_or(false);
        let binary = self.binary.unwrap_or(false);

        if binary {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::BinaryLog));
        }
        if self.savestate.is_some() {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::Savestate));
        }
        if fds {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::Fds));
        }
        if fourscore {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::FourScore));
        }
        if pad_zero_dev > 1 {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::PortDevice {
                port: 0,
                device: pad_zero_dev,
            }));
        }
        if pad_one_dev > 1 {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::PortDevice {
                port: 1,
                device: pad_one_dev,
            }));
        }
        if expansion_dev != 0 {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::ExpansionPort(
                expansion_dev,
            )));
        }

        let mut flags = 0u8;
        if pal_flag {
            flags |= FLAG_PAL;
        }
        if microphone {
            flags |= FLAG_MICROPHONE;
        }
        if new_ppu {
            flags |= FLAG_NEW_PPU;
        }

        Ok(Fm2Header {
            emu_version: self.emu_version,
            rerecord_count: self.rerecord_count,
            rom_filename: self.rom_filename,
            rom_checksum: self.rom_checksum,
            guid: self.guid,
            port0: pad_zero_dev,
            port1: pad_one_dev,
            subtitles: self.subtitles,
            comments: self.comments,
            flags,
        })
    }
}

fn set_once<T>(
    slot: &mut Option<T>,
    value: T,
    line: usize,
    key: &'static str,
) -> Result<(), Fm2Error> {
    if slot.is_some() {
        return Err(Fm2Error::DuplicateHeader { line, key });
    }
    *slot = Some(value);
    Ok(())
}

fn parse_bool_flag(line: usize, key: &'static str, value: &str) -> Result<bool, Fm2Error> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(Fm2Error::InvalidHeaderValue { line, key }),
    }
}

fn parse_u8(line: usize, key: &'static str, value: &str) -> Result<u8, Fm2Error> {
    value
        .parse::<u8>()
        .map_err(|_| Fm2Error::InvalidHeaderValue { line, key })
}

fn parse_u32(line: usize, key: &'static str, value: &str) -> Result<u32, Fm2Error> {
    value
        .parse::<u32>()
        .map_err(|_| Fm2Error::InvalidHeaderValue { line, key })
}

fn parse_u64(line: usize, key: &'static str, value: &str) -> Result<u64, Fm2Error> {
    value
        .parse::<u64>()
        .map_err(|_| Fm2Error::InvalidHeaderValue { line, key })
}

fn parse_input_row(line: usize, raw: &str, header: &Fm2Header) -> Result<Fm2Frame, Fm2Error> {
    let Some(body) = raw.strip_prefix('|').and_then(|s| s.strip_suffix('|')) else {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "input row must start and end with '|'",
        });
    };
    let mut fields = body.split('|');
    let Some(cmd_field) = fields.next() else {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "missing command field",
        });
    };
    let Some(pad_zero_field) = fields.next() else {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "missing port0 field",
        });
    };
    let Some(pad_one_field) = fields.next() else {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "missing port1 field",
        });
    };
    let Some(expansion_field) = fields.next() else {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "missing port2 field",
        });
    };
    if fields.next().is_some() {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "unexpected extra pipe-delimited field",
        });
    }

    let cmd = cmd_field
        .parse::<u8>()
        .map_err(|_| Fm2Error::MalformedInput {
            line,
            detail: "invalid command byte",
        })?;
    if (cmd & CMD_HARD_RESET) != 0 {
        return Err(Fm2Error::Unsupported(Fm2Unsupported::HardReset { line }));
    }
    if (cmd & (CMD_FDS_INSERT | CMD_FDS_SELECT)) != 0 {
        return Err(Fm2Error::Unsupported(Fm2Unsupported::FdsCommand {
            line,
            command: cmd,
        }));
    }
    if (cmd & CMD_VS_INSERT_COIN) != 0 {
        return Err(Fm2Error::Unsupported(Fm2Unsupported::VsInsertCoin { line }));
    }
    if (cmd & !CMD_SOFT_RESET) != 0 {
        return Err(Fm2Error::Unsupported(Fm2Unsupported::UnknownCommand {
            line,
            command: cmd,
        }));
    }

    let pad_zero_buttons = parse_pad_field(line, 0, header.port0, pad_zero_field)?;
    let pad_one_buttons = parse_pad_field(line, 1, header.port1, pad_one_field)?;
    if !expansion_field.is_empty() {
        return Err(Fm2Error::MalformedInput {
            line,
            detail: "non-empty port2 field when port2 is 0",
        });
    }

    Ok(Fm2Frame {
        soft_reset: (cmd & CMD_SOFT_RESET) != 0,
        port0: pad_zero_buttons,
        port1: pad_one_buttons,
    })
}

fn parse_pad_field(line: usize, port: u8, device: u8, field: &str) -> Result<u8, Fm2Error> {
    if device == 0 {
        if field.is_empty() {
            return Ok(0);
        }
        return Err(Fm2Error::InvalidPadField { line, port });
    }
    let mut buttons = 0u8;
    let mut count = 0usize;
    for ch in field.chars() {
        let Some(&button) = FM2_BUTTON_ORDER.get(count) else {
            return Err(Fm2Error::InvalidPadField { line, port });
        };
        if ch != '.' && ch != ' ' {
            buttons |= button;
        }
        count += 1;
    }
    if count != FM2_BUTTON_ORDER.len() {
        return Err(Fm2Error::InvalidPadField { line, port });
    }
    Ok(buttons)
}

/// Parse an FM2 v3 text movie and validate profile-independent headers and input rows.
///
/// # Errors
/// Returns [`Fm2Error`] for missing or malformed headers, non-v3 versions, malformed
/// input rows, invalid pad fields, or unsupported FM2 features (`binary 1`, `savestate`,
/// `FDS 1`, `fourscore 1`, unsupported port devices, `port2 != 0`, or non-soft-reset
/// command bits).
pub fn parse_fm2(text: &str) -> Result<Fm2Movie, Fm2Error> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut builder = HeaderBuilder::default();
    let mut header: Option<Fm2Header> = None;
    let mut frames = Vec::new();

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('|') {
            if header.is_none() {
                header = Some(std::mem::take(&mut builder).finish()?);
            }
            if let Some(parsed_header) = header.as_ref() {
                frames.push(parse_input_row(line_no, line, parsed_header)?);
            }
        } else if header.is_some() {
            return Err(Fm2Error::MalformedInput {
                line: line_no,
                detail: "unexpected non-input line after input log began",
            });
        } else {
            builder.parse_line(line_no, line)?;
        }
    }

    let header = header.map_or_else(|| builder.finish(), Ok)?;
    Ok(Fm2Movie { header, frames })
}

/// Convert a parsed movie. It is not bound to a machine, so it says nothing of
/// the game, and a live console has to be bound to it before it can be checked.
///
/// The subtitles become texts about the movie, each with its row in front.
///
/// # Errors
/// Refuses a port without a pad, and a movie that the container cannot hold.
pub fn import(movie: &Fm2Movie) -> Result<BenchMovie, Fm2Error> {
    for (port, device) in [(0, movie.header.port0), (1, movie.header.port1)] {
        if device == 0 {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::DetachedPad { port }));
        }
    }
    // The records have no time of their own, so this only says "at the start".
    let cut = Time::nes(0);
    let route = |port| Route::Seat { seat: SEAT, port };
    let start = MovieStart::PowerOn {
        router: InputRouter::new(vec![route(0), route(1)]),
    };
    let mut recorder =
        Recorder::new(Manifest::Unbound, start, ANCHOR_INTERVAL).map_err(Fm2Error::Defect)?;
    let mut held = [None; 2];
    for frame in &movie.frames {
        let mut input = |kind| recorder.input(SEAT, cut, HostEvent { at: None, kind });
        if frame.soft_reset {
            input(HostEventKind::Reset(ResetKind::Soft));
        }
        for ((port, held), pad) in (0..).zip(&mut held).zip([frame.port0, frame.port1]) {
            if held.replace(pad) != Some(pad) {
                let buttons = host_buttons(pad);
                input(HostEventKind::Pad { port, buttons });
            }
        }
        recorder.end_turn();
    }
    let mut converted = recorder.finish(None).map_err(Fm2Error::Defect)?;
    if let (Some(counters), Some(count)) = (&mut converted.counters, movie.header.rerecord_count) {
        counters.rerecords = count;
    }
    converted.metadata = about(&movie.header);
    Ok(converted)
}

fn host_buttons(pad: u8) -> u16 {
    let bits = (0u8..8).zip(HOST_BUTTONS);
    bits.filter(|&(bit, _)| pad & (1u8 << bit) != 0)
        .fold(0, |mask, (_, button)| mask | (1u16 << button))
}

/// What the header says of the movie, which no machine reads.
fn about(header: &Fm2Header) -> Vec<(String, String)> {
    let mut about = vec![("origin".to_owned(), "imported:fm2".to_owned())];
    let mut add = |key: &str, value: String| about.push((key.to_owned(), value));
    let (mut authors, mut others) = (Vec::new(), Vec::new());
    for comment in &header.comments {
        match comment.strip_prefix("author ") {
            Some(author) => authors.push(author),
            None => others.push(comment.as_str()),
        }
    }
    if !authors.is_empty() {
        add("author", authors.join("\n"));
    }
    if !others.is_empty() {
        add("comment", others.join("\n"));
    }
    add("fm2.palFlag", u8::from(header.pal_flag()).to_string());
    add("fm2.microphone", u8::from(header.microphone()).to_string());
    add("fm2.NewPPU", u8::from(header.new_ppu()).to_string());
    for (key, value) in [
        ("fm2.romFilename", &header.rom_filename),
        ("fm2.romChecksum", &header.rom_checksum),
        ("fm2.emuVersion", &header.emu_version),
        ("fm2.guid", &header.guid),
    ] {
        if let Some(value) = value {
            add(key, value.clone());
        }
    }
    for (row, text) in &header.subtitles {
        add("fm2.subtitle", format!("{row} {text}"));
    }
    about
}

#[cfg(test)]
#[path = "fm2_tests.rs"]
mod tests;
