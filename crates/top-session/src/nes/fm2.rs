// SPDX-License-Identifier: MPL-2.0
//! Public FM2 v3 text movie parser and importer into timestamped [`NesMovie`] streams
//! (ADR-0029 §7.3).
//!
//! # Overview
//!
//! Parses the public FM2 version 3 text format (`<key> <value>` header lines followed
//! by pipe-delimited `|cmd|p0|p1|p2|` frame rows) and converts it into a portable
//! cold-boot [`NesMovie`] on `DomainId::Nes`.
//!
//! # Conversion contract and quirks
//!
//! 1. **Timestamped host events, never `$4016` clocking (ADR-0029 §7.3):** Frame `k`
//!    maps deterministically to `Time::nes(k * tb.full_frame_ticks())` on the target
//!    console profile's `DomainId::Nes` timebase (`714,736` half-master ticks on NTSC,
//!    `1,063,920` on PAL). Lag-frame polling differences from FCEUX are intentionally
//!    not modeled by clocking frames on guest `$4016` strobes.
//! 2. **Accepted syntax:** Both LF (`\n`) and CRLF (`\r\n`) line endings are accepted,
//!    and an optional leading UTF-8 BOM is stripped. Blank lines (empty or whitespace
//!    only) and column-0 `#`-prefixed comment lines are ignored; trailing whitespace
//!    in header values (such as `palFlag 0 `) and indented `#` comments are rejected.
//!    Non-input lines appearing after the first `|` input row are rejected.
//! 3. **Controller bit order (`RLDUTSBA`):** Standard gamepad columns must be 8
//!    characters wide in FM2 order `R, L, D, U, T (Start), S (Select), B, A`, mapped
//!    onto [`JoyButton`] serial bits (`0x80` down to `0x01`). Any character other than
//!    `'.'` or `' '` sets that button. Disconnected ports (`port0 0` or `port1 0`) must
//!    have empty pad columns and emit `NesHostEvent::Attach { port, connected: false }`
//!    at tick 0 on detachable profiles; detaching hardwired pads on `FamicomRf` is
//!    refused.
//! 4. **Command bits:** Bit 0 (`0x01`) emits `NesHostEvent::Reset` (soft reset). All
//!    other command bits — hard reset (`0x02`), FDS disk insert/select (`0x04`/`0x08`),
//!    Vs. System insert coin (`0x10`), and any unrecognized upper bits (`0x20..=0x80`) —
//!    are refused with typed [`Fm2Unsupported`] errors.
//! 5. **`microphone 1` header metadata:** Public FM2 v3 records `microphone 1` in the
//!    header without a dedicated per-frame microphone column or documented `cmd` bit
//!    in standard `|cmd|p0|p1|p2|` rows. Import accepts `microphone 1` only as header
//!    metadata on profiles where `NesConsoleProfile::has_pad2_mic()` is true
//!    (`FamicomRf`), leaves the microphone at its cold-boot inactive level, and refuses
//!    `microphone 1` on profiles without a controller-2 microphone.
//! 6. **Deduplicated pad transitions:** Connected ports always emit their frame-0
//!    `NesHostEvent::Pad` state at tick 0, and subsequent frames emit a `Pad` event
//!    only when a port's button mask changes.
//!
//! # References
//!
//! 1. `docs/adr/0029-nes-family.md:355–357`, ADR-0029 §7.3 timestamped movie policy.
//! 2. `crates/top-core/src/nes/joy.rs:10–21`, `JoyButton` bit assignments.
//! 3. `crates/top-core/src/nes/profile.rs:11–110`, `NesConsoleProfile` timing and I/O
//!    capabilities (`has_pad2_mic`, `FamicomRf` hardwired pads, `timebase`).
//! 4. `crates/top-session/src/nes/movie.rs:12–71`, `NesMovie` and `NesMovieEntry`.
//! 5. Public FM2 v3 text movie format specification (`TASVideos` / FCEUX FM2 docs).

use alloc::{string::String, vec::Vec};
use core::fmt;
use top_core::nes::prelude::*;
use top_core::nes::{JoyButton, NesConsoleProfile, NesHostEvent};
use top_host_api::{DomainId, StateContext, StateError, Time};

use super::{NesMovie, NesMovieEntry, NesSession};

const FLAG_PAL: u8 = 1 << 0;
const FLAG_FOURSCORE: u8 = 1 << 1;
const FLAG_MICROPHONE: u8 = 1 << 2;
const FLAG_FDS: u8 = 1 << 3;
const FLAG_NEW_PPU: u8 = 1 << 4;
const FLAG_BINARY: u8 = 1 << 5;

const CMD_SOFT_RESET: u8 = 0x01;
const CMD_HARD_RESET: u8 = 0x02;
const CMD_FDS_INSERT: u8 = 0x04;
const CMD_FDS_SELECT: u8 = 0x08;
const CMD_VS_INSERT_COIN: u8 = 0x10;

/// FM2 v3 standard gamepad column order (`RLDUTSBA`) mapped to [`JoyButton`].
const FM2_BUTTON_ORDER: [JoyButton; 8] = [
    JoyButton::Right,
    JoyButton::Left,
    JoyButton::Down,
    JoyButton::Up,
    JoyButton::Start,
    JoyButton::Select,
    JoyButton::B,
    JoyButton::A,
];

/// Parsed FM2 v3 header metadata.
///
/// Fields and flag getters for features refused by [`parse_fm2`] (`port2`,
/// `savestate`, [`Self::fourscore`], [`Self::fds`], and [`Self::binary`]) are
/// retained as format-faithful header metadata and always remain at their
/// default values (`0`, `None`, `false`) on validated headers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fm2Header {
    pub version: u32,
    pub emu_version: Option<String>,
    pub rerecord_count: Option<u64>,
    pub rom_filename: Option<String>,
    pub rom_checksum: Option<String>,
    pub guid: Option<String>,
    pub port0: u8,
    pub port1: u8,
    /// Expansion port device id; format-faithful metadata, always `0` after [`parse_fm2`] validation.
    pub port2: u8,
    /// Savestate header payload; format-faithful metadata, always `None` after [`parse_fm2`] validation.
    pub savestate: Option<String>,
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

    /// Whether `fourscore 1` was declared in the header (format-faithful metadata;
    /// always `false` after [`parse_fm2`] validation).
    #[must_use]
    pub const fn fourscore(&self) -> bool {
        (self.flags & FLAG_FOURSCORE) != 0
    }

    /// Whether `microphone 1` was declared in the header.
    #[must_use]
    pub const fn microphone(&self) -> bool {
        (self.flags & FLAG_MICROPHONE) != 0
    }

    /// Whether `FDS 1` was declared in the header (format-faithful metadata;
    /// always `false` after [`parse_fm2`] validation).
    #[must_use]
    pub const fn fds(&self) -> bool {
        (self.flags & FLAG_FDS) != 0
    }

    /// Whether `NewPPU 1` was declared in the header.
    #[must_use]
    pub const fn new_ppu(&self) -> bool {
        (self.flags & FLAG_NEW_PPU) != 0
    }

    /// Whether `binary 1` was declared in the header (format-faithful metadata;
    /// always `false` after [`parse_fm2`] validation).
    #[must_use]
    pub const fn binary(&self) -> bool {
        (self.flags & FLAG_BINARY) != 0
    }
}

/// One decoded FM2 v3 input frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fm2Frame {
    /// Whether the soft-reset command bit (`0x01`) is asserted on this row.
    pub soft_reset: bool,
    /// Port 0 button mask in [`JoyButton`] serial order (`0` when `port0 == 0`).
    pub port0: u8,
    /// Port 1 button mask in [`JoyButton`] serial order (`0` when `port1 == 0`).
    pub port1: u8,
}

/// Parsed FM2 v3 movie ready for inspection or import into a [`NesSession`].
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
    /// FM2 `palFlag` conflicts with the target console profile's timing.
    TimingMismatch {
        pal_flag: bool,
        profile: NesConsoleProfile,
    },
    /// Dendy timing has no FM2 v3 header flag and cannot be matched unambiguously.
    DendyProfile,
    /// `microphone 1` requested on a console profile without a controller-2 microphone.
    Microphone(NesConsoleProfile),
    /// Detaching a hardwired controller (`port0 0` or `port1 0`) on `FamicomRf`.
    DetachedHardwiredPad { port: u8 },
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
            Self::TimingMismatch { pal_flag, profile } => {
                let flag = u8::from(pal_flag);
                write!(
                    f,
                    "FM2 palFlag {flag} does not match console profile {profile:?}"
                )
            }
            Self::DendyProfile => {
                f.write_str("FM2 has no Dendy timing flag and cannot target Dendy profile")
            }
            Self::Microphone(profile) => {
                write!(
                    f,
                    "FM2 microphone 1 is unsupported on console profile {profile:?}"
                )
            }
            Self::DetachedHardwiredPad { port } => {
                write!(
                    f,
                    "cannot detach hardwired FamicomRf pad on port{port} (port{port} 0)"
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

impl core::error::Error for Fm2Unsupported {}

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
    /// Frame timestamp overflowed the live `DomainId::Nes` tick range.
    TimestampOverflow { frame: usize },
    /// Movie uses a feature that cannot be reproduced on `TopEmu` or the target profile.
    Unsupported(Fm2Unsupported),
    /// Import requires a cold-boot `DomainId::Nes` session at tick 0.
    NotColdBoot(Time),
    /// Active integrity claim refused movie import.
    IntegrityRefused,
    /// Capturing the cold-boot `File` checkpoint failed.
    State(StateError),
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
            Self::TimestampOverflow { frame } => {
                write!(f, "FM2 frame {frame}: timestamp overflowed DomainId::Nes")
            }
            Self::Unsupported(reason) => fmt::Display::fmt(&reason, f),
            Self::NotColdBoot(cut) => {
                write!(f, "FM2 import requires cold boot at Nes(0), found {cut:?}")
            }
            Self::IntegrityRefused => f.write_str("FM2 import refused under active integrity gate"),
            Self::State(err) => write!(f, "FM2 checkpoint capture failed: {err:?}"),
        }
    }
}

impl core::error::Error for Fm2Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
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
            version,
            emu_version: self.emu_version,
            rerecord_count: self.rerecord_count,
            rom_filename: self.rom_filename,
            rom_checksum: self.rom_checksum,
            guid: self.guid,
            port0: pad_zero_dev,
            port1: pad_one_dev,
            port2: expansion_dev,
            savestate: self.savestate,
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
            buttons |= button as u8;
        }
        count += 1;
    }
    if count != FM2_BUTTON_ORDER.len() {
        return Err(Fm2Error::InvalidPadField { line, port });
    }
    Ok(buttons)
}

fn validate_profile(header: &Fm2Header, profile: NesConsoleProfile) -> Result<(), Fm2Error> {
    match (profile, header.pal_flag()) {
        (
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::FamicomRf
            | NesConsoleProfile::AvFamicom,
            false,
        )
        | (NesConsoleProfile::PalNes, true) => {}
        (NesConsoleProfile::Dendy, _) => {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::DendyProfile));
        }
        (_, pal_flag) => {
            return Err(Fm2Error::Unsupported(Fm2Unsupported::TimingMismatch {
                pal_flag,
                profile,
            }));
        }
    }
    if header.microphone() && !profile.has_pad2_mic() {
        return Err(Fm2Error::Unsupported(Fm2Unsupported::Microphone(profile)));
    }
    if profile == NesConsoleProfile::FamicomRf {
        if header.port0 == 0 {
            return Err(Fm2Error::Unsupported(
                Fm2Unsupported::DetachedHardwiredPad { port: 0 },
            ));
        }
        if header.port1 == 0 {
            return Err(Fm2Error::Unsupported(
                Fm2Unsupported::DetachedHardwiredPad { port: 1 },
            ));
        }
    }
    Ok(())
}

fn build_movie_entries(
    movie: &Fm2Movie,
    profile: NesConsoleProfile,
) -> Result<Vec<NesMovieEntry>, Fm2Error> {
    let tb = profile.timebase();
    let frame_ticks = tb.full_frame_ticks();
    let mut entries = Vec::new();

    if movie.header.port0 == 0 {
        entries.push(NesMovieEntry {
            accepted_at: Time::nes(0),
            at: Time::nes(0),
            event: NesHostEvent::Attach {
                port: 0,
                connected: false,
            },
        });
    }
    if movie.header.port1 == 0 {
        entries.push(NesMovieEntry {
            accepted_at: Time::nes(0),
            at: Time::nes(0),
            event: NesHostEvent::Attach {
                port: 1,
                connected: false,
            },
        });
    }

    let mut last_pads: [Option<u8>; 2] = [None, None];
    for (index, frame) in movie.frames.iter().enumerate() {
        let frame_index =
            u64::try_from(index).map_err(|_| Fm2Error::TimestampOverflow { frame: index })?;
        let edge = frame_index
            .checked_mul(frame_ticks)
            .filter(|&e| tb.is_live(Time::nes(e)))
            .ok_or(Fm2Error::TimestampOverflow { frame: index })?;
        let at = Time::nes(edge);

        if frame.soft_reset {
            entries.push(NesMovieEntry {
                accepted_at: at,
                at,
                event: NesHostEvent::Reset,
            });
        }
        if movie.header.port0 == 1 && last_pads[0] != Some(frame.port0) {
            entries.push(NesMovieEntry {
                accepted_at: at,
                at,
                event: NesHostEvent::Pad {
                    port: 0,
                    buttons: frame.port0,
                },
            });
            last_pads[0] = Some(frame.port0);
        }
        if movie.header.port1 == 1 && last_pads[1] != Some(frame.port1) {
            entries.push(NesMovieEntry {
                accepted_at: at,
                at,
                event: NesHostEvent::Pad {
                    port: 1,
                    buttons: frame.port1,
                },
            });
            last_pads[1] = Some(frame.port1);
        }
    }

    Ok(entries)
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
                header = Some(core::mem::take(&mut builder).finish()?);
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

/// Parse and convert an FM2 v3 text movie into a portable cold-boot [`NesMovie`] for `session`.
///
/// Captures a cold-boot `StateContext::File` checkpoint from `session` without activating
/// recording on `session`, and maps frame `k` onto deterministic `DomainId::Nes` cut
/// `Time::nes(k * tb.full_frame_ticks())`.
///
/// # Errors
/// Returns [`Fm2Error`] if an integrity claim is active, `session` is not at cold boot
/// `Time::nes(0)`, parsing fails, the movie is incompatible with the session's
/// [`NesConsoleProfile`], frame timestamps overflow, or checkpoint capture fails.
pub fn import_fm2(text: &str, session: &mut NesSession) -> Result<NesMovie, Fm2Error> {
    session
        .gate
        .check()
        .map_err(|_| Fm2Error::IntegrityRefused)?;
    let cut = session.cut();
    if cut.domain != DomainId::Nes || cut.edge != 0 {
        return Err(Fm2Error::NotColdBoot(cut));
    }
    let parsed = parse_fm2(text)?;
    let profile = session.system().nes_config().profile;
    validate_profile(&parsed.header, profile)?;
    let entries = build_movie_entries(&parsed, profile)?;
    let checkpoint = session
        .save_bytes(StateContext::File)
        .map_err(Fm2Error::State)?;
    Ok(NesMovie::from_parts(
        checkpoint,
        session.peer_identity(),
        session.system.nes_seed(),
        entries,
    ))
}

impl NesSession {
    /// Import an FM2 v3 text movie anchored to this cold-boot session.
    ///
    /// # Errors
    /// Returns [`Fm2Error`] under the same conditions as [`import_fm2`].
    pub fn import_fm2(&mut self, text: &str) -> Result<NesMovie, Fm2Error> {
        import_fm2(text, self)
    }
}
