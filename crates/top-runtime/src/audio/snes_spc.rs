// SPDX-License-Identifier: MPL-2.0
//! Standalone SNES `.spc` (SPC700 v0.30) parser and S-SMP + S-DSP player
//! (E-SNES-MUSIC, #969).
//!
//! # Overview
//!
//! Parses standard SPC700 v0.30 audio dumps (66,048-byte fixed image plus
//! optional extended `xid6` chunk) and executes them using **only** the
//! `top-spc700` S-SMP core and `top-sdsp` S-DSP core — no S-CPU, no S-PPU,
//! and no SNES motherboard or cartridge state.
//!
//! Native `32,000 Hz` S-DSP output (`1` stereo sample every `32` S-DSP steps =
//! `768` APU resonator ticks at `24.576 MHz`) is projected onto `TopEmu`'s
//! canonical `48,000 Hz` output grid (`512` APU ticks per output frame, exact
//! integer `2/3` ratio) through [`SnesMixer`] with zero floating-point math.
//!
//! # File format (`SPC700 v0.30`)
//!
//! ```text
//! Offset            Size     Field
//! $00000..$00021    33 B     Magic "SNES-SPC700 Sound File Data v0.30"
//! $00021..$00023     2 B     Fixed marker bytes ($1A, $1A)
//! $00023             1 B     ID666 tag flag ($1A = present, $1B = absent)
//! $00024             1 B     Version minor (30 = $1E)
//! $00025..$0002C     7 B     SPC700 registers: PC (u16 LE), A, X, Y, PSW, SP
//! $0002C..$0002E     2 B     Reserved
//! $0002E..$00100   210 B     ID666 tag (text or binary format)
//! $00100..$10100   64 KiB    S-SMP ARAM ($0000..=$FFFF, incl. $00F0..=$00FF I/O)
//! $10100..$10180   128 B     S-DSP registers ($00..=$7F)
//! $10180..$101C0    64 B     Unused / emulator-reserved
//! $101C0..$10200    64 B     Extra RAM backing $FFC0..=$FFFF when IPL is disabled
//! $10200..          var.     Optional extended ID666 ("xid6") chunk
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Extra RAM at `$FFC0..=$FFFF`.** The 64-byte extra RAM block at
//!    `$101C0..$10200` is loaded into physical ARAM `$FFC0..=$FFFF`, while the
//!    S-SMP's read-only IPL overlay uses `TopEmu`'s clean-room [`OPEN_IPL`].
//!    When `CONTROL.7` (`$00F1`) is `0`, S-SMP reads `$FFC0..=$FFFF` directly
//!    from `extra_ram`; when `CONTROL.7` is `1`, reads see `OPEN_IPL` while
//!    S-DSP and writes still target `extra_ram`.
//! 2. **`TEST` register (`$00F0`).** Many `.spc` dumpers leave ARAM `$00F0`
//!    zeroed; [`SpcSmp::load_spc_io`] always keeps `TEST = $0A` (RAM writable,
//!    timers enabled, normal wait states) while restoring `CONTROL`, `DSPADDR`,
//!    inbound CPU ports `$F4..=$F7`, `AUXIO4..5`, and timer targets/outputs.
//! 3. **Text vs binary ID666 detection.** Distinguishes text and binary ID666
//!    tags using the play/fade byte fields (`$A9..$B1`), date separators, the
//!    7-byte binary-zero gap (`$A2..$A9`), and emulator ID bytes (`$D1`/`$D2`).
//! 4. **Extended `xid6` chunk.** Valid `xid6` sub-chunks enrich title, game,
//!    artist, dumper, comments, and 64 kHz timing ticks; unknown IDs with known
//!    types are skipped, while truncated chunks or unknown sub-chunk types stop
//!    `xid6` parsing cleanly without failing valid `.spc` data.
//! 5. **Fade-out and repeat.** When `repeat` is disabled, playback renders at
//!    unity gain for `play_frames`, applies an integer linear ramp to zero over
//!    `fade_frames`, and marks the stream finished. When `repeat` is enabled,
//!    fade-out is suppressed so looping SPC drivers continue seamlessly.
//!
//! # References
//!
//! 1. Public SPC700 v0.30 & ID666 / `xid6` file format specification
//!    (`SNESdev` Wiki / `SnesLab`).
//! 2. `crates/top-spc700/src/smp.rs` — standalone `Smp` and `load_spc_io`.
//! 3. `crates/top-sdsp/src/dsp.rs` — 32-step `Dsp` sequencer.
//! 4. `crates/top-core/src/snes/audio.rs` and `crates/top-audio/src/snes.rs` —
//!    exact integer 32 kHz → 48 kHz `SnesMixer` projection.

use std::{
    collections::VecDeque,
    fmt, fs,
    io::{self, Read as _},
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use top_core::snes::{
    OPEN_IPL, SnesMixer, SpcDsp, SpcDspPort, SpcRamDisable, SpcRegisters, SpcSmp,
};

use super::{
    AudioFamily, AudioOutput, MasterVolume, StereoFrame,
    ring::{DRAINING, PRIMING, QUIET, Ring},
};

/// Required 33-byte magic signature of an SPC700 v0.30 file.
pub const SPC_MAGIC: &[u8; 33] = b"SNES-SPC700 Sound File Data v0.30";

/// Minimum valid size of an SPC700 v0.30 file (256-byte header + 64 KiB ARAM +
/// 128-byte DSP registers + 64-byte unused + 64-byte extra RAM).
pub const SPC_MIN_LEN: usize = 0x1_0200;

/// Maximum `.spc` file size read from disk (2 MiB, generous bound for `xid6`).
pub const MAX_SPC_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Native nominal S-DSP output sample rate in Hz (`24,576,000 / 768`).
pub const NATIVE_SAMPLE_RATE: u32 = 32_000;

/// Canonical resampled output sample rate in Hz (`24,576,000 / 512`).
pub const OUTPUT_SAMPLE_RATE: u32 = 48_000;

/// Default play duration before fade-out when ID666 omits a length (3 minutes).
pub const DEFAULT_PLAY_SECONDS: u32 = 180;

/// Default fade-out duration when ID666 omits a fade length (10 seconds).
pub const DEFAULT_FADE_MS: u32 = 10_000;

/// APU resonator ticks per native `32,000 Hz` S-DSP sample (`32 * 24`).
const NATIVE_SAMPLE_TICKS: u64 = 768;

/// APU resonator ticks per canonical `48,000 Hz` output frame (`24,576,000 / 48,000`).
const OUTPUT_FRAME_TICKS: u64 = 512;

/// Non-zero `48,000 Hz` output rate constructed without panicking.
const OUTPUT_RATE: NonZeroU32 = NonZeroU32::MIN.saturating_add(OUTPUT_SAMPLE_RATE - 1);

const HEADER_LEN: usize = 0x100;
const ARAM_LEN: usize = 0x1_0000;
const DSP_OFFSET: usize = HEADER_LEN + ARAM_LEN;
const DSP_LEN: usize = 128;
const EXTRA_RAM_OFFSET: usize = DSP_OFFSET + DSP_LEN + 64;
const EXTRA_RAM_LEN: usize = 64;

const BLOCK_FRAMES: usize = 256;
const PRIME_FRAMES: usize = 16 * BLOCK_FRAMES;
const CAPACITY: usize = 2 * PRIME_FRAMES;
const REFILL_WAIT: Duration = Duration::from_millis(2);

/// Errors returned when parsing or loading an `.spc` file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpcError {
    /// Input was shorter than the minimum 66,048-byte SPC700 v0.30 layout.
    Truncated { expected: usize, actual: usize },
    /// Missing `"SNES-SPC700 Sound File Data v0.30"` header magic.
    InvalidMagic,
    /// Bytes `$21..$23` did not hold the fixed `$1A, $1A` marker.
    InvalidHeaderMarker,
    /// On-disk file exceeded [`MAX_SPC_FILE_BYTES`].
    FileTooLarge { limit: u64, actual: u64 },
    /// Filesystem read error.
    Io(String),
}

impl fmt::Display for SpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { expected, actual } => {
                write!(
                    f,
                    "SPC file is truncated ({actual} bytes; expected at least {expected} bytes)."
                )
            }
            Self::InvalidMagic => {
                f.write_str("Not a valid SPC700 v0.30 file (missing header magic).")
            }
            Self::InvalidHeaderMarker => {
                f.write_str("Not a valid SPC700 v0.30 file (invalid header marker).")
            }
            Self::FileTooLarge { limit, actual } => {
                write!(
                    f,
                    "SPC file is too large ({actual} bytes; maximum supported is {limit} bytes)."
                )
            }
            Self::Io(detail) => write!(f, "Could not read SPC file: {detail}"),
        }
    }
}

impl std::error::Error for SpcError {}

/// Detected encoding of the embedded ID666 tag in an `.spc` header.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Id666Format {
    /// Header byte `$23` marked the file as containing no ID666 tag (`$1B`).
    #[default]
    None,
    /// ASCII text ID666 layout.
    Text,
    /// Binary ID666 layout.
    Binary,
}

/// Song metadata extracted from an `.spc` file's ID666 and optional `xid6` tags.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SpcMetadata {
    /// Detected ID666 encoding.
    pub format: Id666Format,
    /// Song title.
    pub title: Option<String>,
    /// Game title.
    pub game: Option<String>,
    /// Composer / artist name.
    pub artist: Option<String>,
    /// Dumper credit.
    pub dumper: Option<String>,
    /// Free-form comments.
    pub comments: Option<String>,
    /// Tagged play duration before fade-out, in milliseconds.
    pub play_ms: Option<u32>,
    /// Tagged fade-out duration, in milliseconds.
    pub fade_ms: Option<u32>,
    /// Whether a valid `"xid6"` extended chunk header was present.
    pub has_xid6: bool,
}

impl SpcMetadata {
    /// Effective play duration before fade-out, in milliseconds.
    /// Falls back to [`DEFAULT_PLAY_SECONDS`] when untagged or zero.
    #[must_use]
    pub fn effective_play_ms(&self) -> u32 {
        self.play_ms
            .filter(|&ms| ms > 0)
            .unwrap_or(DEFAULT_PLAY_SECONDS * 1_000)
    }

    /// Effective fade-out duration, in milliseconds.
    /// Uses the tagged fade duration when present, else [`DEFAULT_FADE_MS`].
    #[must_use]
    pub fn effective_fade_ms(&self) -> u32 {
        self.fade_ms.unwrap_or(DEFAULT_FADE_MS)
    }

    /// Total track duration (`effective_play_ms + effective_fade_ms`) in milliseconds.
    #[must_use]
    pub fn total_duration_ms(&self) -> u32 {
        self.effective_play_ms()
            .saturating_add(self.effective_fade_ms())
    }

    /// Display title, falling back to `fallback` when untagged.
    #[must_use]
    pub fn display_title(&self, fallback: &str) -> String {
        self.title
            .as_deref()
            .filter(|text| !text.is_empty())
            .unwrap_or(fallback)
            .to_owned()
    }

    /// Combined `"Game · Artist"` subtitle when either field is tagged.
    #[must_use]
    pub fn subtitle(&self) -> Option<String> {
        match (self.game.as_deref(), self.artist.as_deref()) {
            (Some(game), Some(artist)) => Some(format!("{game} · {artist}")),
            (Some(game), None) => Some(game.to_owned()),
            (None, Some(artist)) => Some(artist.to_owned()),
            (None, None) => None,
        }
    }
}

/// Validated SPC700 v0.30 snapshot ready for standalone playback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpcFile {
    /// Initial SPC700 architectural registers (`PC`, `A`, `X`, `Y`, `PSW`, `SP`).
    pub registers: SpcRegisters,
    /// Full 64 KiB S-SMP ARAM image (`$0000..=$FFFF`, including `$00F0..=$00FF` I/O).
    pub aram: Box<[u8; ARAM_LEN]>,
    /// Initial 128-byte S-DSP register image (`$00..=$7F`).
    pub dsp_regs: [u8; DSP_LEN],
    /// 64-byte extra RAM backing `$FFC0..=$FFFF` when IPL ROM is disabled.
    pub extra_ram: [u8; EXTRA_RAM_LEN],
    /// Parsed ID666 / `xid6` metadata.
    pub metadata: SpcMetadata,
}

impl SpcFile {
    /// Parse a complete SPC700 v0.30 file from raw bytes.
    ///
    /// # Errors
    /// Returns [`SpcError::Truncated`], [`SpcError::InvalidMagic`], or
    /// [`SpcError::InvalidHeaderMarker`] if the header or fixed image is malformed.
    ///
    /// # Panics
    /// Never panics by construction: `validate_header` guarantees
    /// `bytes.len() >= SPC_MIN_LEN`, so all fixed header, ARAM, DSP, and extra
    /// RAM slices are in bounds.
    pub fn parse(bytes: &[u8]) -> Result<Self, SpcError> {
        validate_header(bytes)?;
        let pc = u16::from_le_bytes([bytes[0x25], bytes[0x26]]);
        let registers = SpcRegisters {
            pc,
            a: bytes[0x27],
            x: bytes[0x28],
            y: bytes[0x29],
            psw: bytes[0x2a],
            sp: bytes[0x2b],
        };
        let mut aram = vec![0_u8; ARAM_LEN].into_boxed_slice();
        aram.copy_from_slice(&bytes[HEADER_LEN..DSP_OFFSET]);
        let aram: Box<[u8; ARAM_LEN]> = aram
            .try_into()
            .unwrap_or_else(|_| unreachable!("ARAM_LEN fixed allocation"));
        let mut dsp_regs = [0_u8; DSP_LEN];
        dsp_regs.copy_from_slice(&bytes[DSP_OFFSET..DSP_OFFSET + DSP_LEN]);
        let mut extra_ram = [0_u8; EXTRA_RAM_LEN];
        extra_ram.copy_from_slice(&bytes[EXTRA_RAM_OFFSET..EXTRA_RAM_OFFSET + EXTRA_RAM_LEN]);
        let metadata = parse_metadata_validated(bytes);
        Ok(Self {
            registers,
            aram,
            dsp_regs,
            extra_ram,
            metadata,
        })
    }

    /// Validate an SPC700 v0.30 image and parse only its ID666 / `xid6` metadata.
    ///
    /// # Errors
    /// Returns [`SpcError`] if the image is truncated or fails header validation.
    pub fn parse_metadata(bytes: &[u8]) -> Result<SpcMetadata, SpcError> {
        validate_header(bytes)?;
        Ok(parse_metadata_validated(bytes))
    }

    /// Read and parse an `.spc` file from disk, bounded to [`MAX_SPC_FILE_BYTES`].
    ///
    /// # Errors
    /// Returns [`SpcError::Io`], [`SpcError::FileTooLarge`], or header validation errors.
    pub fn from_file(path: &Path) -> Result<Self, SpcError> {
        let bytes = read_spc_bytes(path)?;
        Self::parse(&bytes)
    }

    /// Read and parse only the validated metadata of an `.spc` file from disk.
    ///
    /// # Errors
    /// Returns [`SpcError::Io`], [`SpcError::FileTooLarge`], or header validation errors.
    pub fn metadata_from_file(path: &Path) -> Result<SpcMetadata, SpcError> {
        let bytes = read_spc_bytes(path)?;
        Self::parse_metadata(&bytes)
    }
}

fn read_spc_bytes(path: &Path) -> Result<Vec<u8>, SpcError> {
    let file = fs::File::open(path).map_err(|error| SpcError::Io(error.to_string()))?;
    let meta = file
        .metadata()
        .map_err(|error| SpcError::Io(error.to_string()))?;
    if !meta.is_file() {
        return Err(SpcError::Io("Path is not a regular file.".into()));
    }
    if meta.len() > MAX_SPC_FILE_BYTES {
        return Err(SpcError::FileTooLarge {
            limit: MAX_SPC_FILE_BYTES,
            actual: meta.len(),
        });
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(SPC_MIN_LEN));
    file.take(MAX_SPC_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| SpcError::Io(error.to_string()))?;
    let actual = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if actual > MAX_SPC_FILE_BYTES {
        return Err(SpcError::FileTooLarge {
            limit: MAX_SPC_FILE_BYTES,
            actual,
        });
    }
    Ok(bytes)
}

fn validate_header(bytes: &[u8]) -> Result<(), SpcError> {
    if bytes.len() < SPC_MIN_LEN {
        return Err(SpcError::Truncated {
            expected: SPC_MIN_LEN,
            actual: bytes.len(),
        });
    }
    if &bytes[..SPC_MAGIC.len()] != SPC_MAGIC {
        return Err(SpcError::InvalidMagic);
    }
    if bytes[0x21] != 0x1a || bytes[0x22] != 0x1a {
        return Err(SpcError::InvalidHeaderMarker);
    }
    Ok(())
}

fn parse_metadata_validated(bytes: &[u8]) -> SpcMetadata {
    let mut metadata = if bytes[0x23] == 0x1a {
        parse_id666(&bytes[..HEADER_LEN])
    } else {
        SpcMetadata {
            format: Id666Format::None,
            ..SpcMetadata::default()
        }
    };
    if let Some(tail) = bytes.get(SPC_MIN_LEN..) {
        apply_xid6(&mut metadata, tail);
    }
    metadata
}

fn parse_id666(header: &[u8]) -> SpcMetadata {
    let binary = is_binary_id666(header);
    let mut metadata = SpcMetadata {
        format: if binary {
            Id666Format::Binary
        } else {
            Id666Format::Text
        },
        title: decode_tag_text(&header[0x2e..0x4e]),
        game: decode_tag_text(&header[0x4e..0x6e]),
        dumper: decode_tag_text(&header[0x6e..0x7e]),
        comments: decode_tag_text(&header[0x7e..0x9e]),
        artist: None,
        play_ms: None,
        fade_ms: None,
        has_xid6: false,
    };
    if binary {
        let play_secs = u32::from_le_bytes([header[0xa9], header[0xaa], header[0xab], 0]);
        let fade_ms = u32::from_le_bytes([header[0xac], header[0xad], header[0xae], header[0xaf]]);
        if play_secs > 0 {
            metadata.play_ms = Some(play_secs.saturating_mul(1_000));
        }
        if fade_ms > 0 || play_secs > 0 {
            metadata.fade_ms = Some(fade_ms);
        }
        metadata.artist = decode_tag_text(&header[0xb0..0xd0]);
    } else {
        if let Some(secs) = parse_ascii_u32(&header[0xa9..0xac])
            && secs > 0
        {
            metadata.play_ms = Some(secs.saturating_mul(1_000));
        }
        if let Some(fade) = parse_ascii_u32(&header[0xac..0xb1]) {
            metadata.fade_ms = Some(fade);
        }
        metadata.artist = decode_tag_text(&header[0xb1..0xd1]);
    }
    metadata
}

fn is_ascii_time_byte(byte: u8) -> bool {
    byte == 0 || byte == b' ' || byte.is_ascii_digit()
}

fn is_binary_id666(header: &[u8]) -> bool {
    // Non-ASCII-digit bytes in the play/fade fields ($A9..$B0) require binary format.
    if header[0xa9..0xb0].iter().any(|&b| !is_ascii_time_byte(b)) {
        return true;
    }
    // Text dates use '/' or '-' separators; text format stores an ASCII digit emulator id at $D2.
    if header[0x9e..0xa9].iter().any(|&b| b == b'/' || b == b'-') || header[0xd2].is_ascii_digit() {
        return false;
    }
    // Non-zero bytes in $A2..$A9 indicate an ASCII date string when printable.
    if header[0xa2..0xa9].iter().any(|&b| b != 0)
        && header[0x9e..0xa9]
            .iter()
            .all(|&b| b == 0 || (0x20..=0x7e).contains(&b))
    {
        return false;
    }
    // In binary format $B0 is the first byte of the artist string (not part of ASCII fade).
    if !is_ascii_time_byte(header[0xb0]) {
        return true;
    }
    // Non-ASCII bytes in $9E..$A2 indicate a packed binary date.
    if header[0x9e..0xa2]
        .iter()
        .any(|&b| b != 0 && !(0x20..=0x7e).contains(&b))
    {
        return true;
    }
    // Raw binary emulator ID (1..=9) at $D1 with $D2 == 0 indicates binary format.
    if (1..=9).contains(&header[0xd1]) && header[0xd2] == 0 {
        return true;
    }
    false
}

fn decode_tag_text(raw: &[u8]) -> Option<String> {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let slice = &raw[..end];
    let text = match std::str::from_utf8(slice) {
        Ok(valid) => valid.to_owned(),
        Err(_) => slice.iter().map(|&b| char::from(b)).collect(),
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn parse_ascii_u32(raw: &[u8]) -> Option<u32> {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let text = std::str::from_utf8(&raw[..end]).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    text.parse::<u32>().ok()
}

fn apply_xid6(metadata: &mut SpcMetadata, tail: &[u8]) {
    if tail.len() < 8 || &tail[..4] != b"xid6" {
        return;
    }
    metadata.has_xid6 = true;
    let declared = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
    let declared_len = usize::try_from(declared).unwrap_or(usize::MAX);
    let payload = &tail[8..];
    let payload = &payload[..payload.len().min(declared_len)];

    let mut intro_ticks: Option<u32> = None;
    let mut loop_ticks: Option<u32> = None;
    let mut end_ticks: Option<u32> = None;
    let mut fade_ticks: Option<u32> = None;
    let mut loop_count: Option<u32> = None;

    let mut offset = 0_usize;
    while let Some(header) = payload.get(offset..offset + 4) {
        let id = header[0];
        let kind = header[1];
        let value = u16::from_le_bytes([header[2], header[3]]);
        offset += 4;
        match kind {
            0 => {
                if id == 0x35 {
                    loop_count = Some(u32::from(value));
                }
            }
            1 => {
                let len = usize::from(value);
                let padded = len.saturating_add(3) & !3;
                let Some(raw) = payload.get(offset..offset.saturating_add(len)) else {
                    break;
                };
                offset = offset.saturating_add(padded);
                let text = decode_tag_text(raw);
                if text.is_some() {
                    match id {
                        0x01 => metadata.title = text,
                        0x02 => metadata.game = text,
                        0x03 => metadata.artist = text,
                        0x04 => metadata.dumper = text,
                        0x07 => metadata.comments = text,
                        _ => {}
                    }
                }
            }
            4 => {
                let len = usize::from(value);
                let padded = len.saturating_add(3) & !3;
                if len == 4 {
                    let Some(raw) = payload.get(offset..offset.saturating_add(4)) else {
                        break;
                    };
                    let ticks = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                    match id {
                        0x30 => intro_ticks = Some(ticks),
                        0x31 => loop_ticks = Some(ticks),
                        0x32 => end_ticks = Some(ticks),
                        0x33 => fade_ticks = Some(ticks),
                        _ => {}
                    }
                }
                offset = offset.saturating_add(padded);
            }
            _ => break,
        }
    }

    if intro_ticks.is_some() || loop_ticks.is_some() || end_ticks.is_some() {
        let intro = u64::from(intro_ticks.unwrap_or(0));
        let loop_len = u64::from(loop_ticks.unwrap_or(0));
        let loops = u64::from(loop_count.unwrap_or(1));
        let end = u64::from(end_ticks.unwrap_or(0));
        let total_ticks = intro
            .saturating_add(loop_len.saturating_mul(loops))
            .saturating_add(end);
        let play_ms = u32::try_from(total_ticks / 64).unwrap_or(u32::MAX);
        if play_ms > 0 {
            metadata.play_ms = Some(play_ms);
        }
    }
    if let Some(ticks) = fade_ticks {
        metadata.fade_ms = Some(ticks / 64);
    }
}

fn ms_to_frames(ms: u32) -> u64 {
    u64::from(ms) * u64::from(OUTPUT_SAMPLE_RATE) / 1_000
}

fn apply_fade(frame: StereoFrame, pos: u64, play_frames: u64, fade_frames: u64) -> StereoFrame {
    if fade_frames == 0 {
        return [0, 0];
    }
    let into_fade = pos.saturating_sub(play_frames);
    let remaining = fade_frames.saturating_sub(into_fade);
    if remaining == 0 {
        return [0, 0];
    }
    let num = i128::from(remaining);
    let den = i128::from(fade_frames);
    frame.map(|channel| {
        let scaled = (i128::from(channel) * num) / den;
        i16::try_from(scaled).unwrap_or(0)
    })
}

struct DspBridge<'a> {
    dsp: &'a mut SpcDsp,
    mixer: &'a mut SnesMixer,
    apu_ticks: &'a mut u64,
    pending: &'a mut VecDeque<StereoFrame>,
}

impl SpcDspPort for DspBridge<'_> {
    fn read_register(&mut self, address: u8) -> u8 {
        self.dsp.read_register(address)
    }

    fn write_register(&mut self, address: u8, value: u8) {
        self.dsp.write_register(address, value);
    }

    fn tick(&mut self, aram: &mut [u8]) {
        self.dsp.tick(aram);
        if let Some(stems) = self.dsp.take_sample() {
            *self.apu_ticks = self.apu_ticks.saturating_add(NATIVE_SAMPLE_TICKS);
            loop {
                let end = self
                    .mixer
                    .index()
                    .saturating_add(1)
                    .saturating_mul(OUTPUT_FRAME_TICKS);
                if end > *self.apu_ticks {
                    break;
                }
                self.pending
                    .push_back(self.mixer.close(OUTPUT_FRAME_TICKS).stereo);
            }
            let start = self.mixer.index().saturating_mul(OUTPUT_FRAME_TICKS);
            self.mixer
                .change(self.apu_ticks.saturating_sub(start), stems.output);
        }
    }
}

/// Standalone S-SMP + S-DSP player that renders canonical `48,000 Hz` stereo
/// PCM directly from a parsed [`SpcFile`] without any S-CPU, S-PPU, or SNES board.
#[allow(clippy::struct_excessive_bools)] // Independent transport state flags.
pub struct SpcPlayer {
    initial: SpcFile,
    smp: SpcSmp,
    dsp: SpcDsp,
    mixer: SnesMixer,
    apu_ticks: u64,
    pending: VecDeque<StereoFrame>,
    play_frames: u64,
    fade_frames: u64,
    total_frames: u64,
    track_frame: u64,
    rendered_frames: u64,
    playing: bool,
    paused: bool,
    repeat: bool,
    finished: bool,
}

impl SpcPlayer {
    /// Construct a player from a parsed [`SpcFile`], ready to render immediately.
    #[must_use]
    pub fn new(spc: SpcFile) -> Self {
        let play_frames = ms_to_frames(spc.metadata.effective_play_ms());
        let fade_frames = ms_to_frames(spc.metadata.effective_fade_ms());
        let total_frames = play_frames.saturating_add(fade_frames);
        let (smp, dsp) = build_apu(&spc);
        Self {
            initial: spc,
            smp,
            dsp,
            mixer: SnesMixer::default(),
            apu_ticks: 0,
            pending: VecDeque::with_capacity(8),
            play_frames,
            fade_frames,
            total_frames,
            track_frame: 0,
            rendered_frames: 0,
            playing: true,
            paused: false,
            repeat: false,
            finished: false,
        }
    }

    /// Restore the S-SMP, S-DSP, mixer, and timeline back to the initial `.spc` snapshot.
    pub fn reset(&mut self) {
        let (smp, dsp) = build_apu(&self.initial);
        self.smp = smp;
        self.dsp = dsp;
        self.mixer = SnesMixer::default();
        self.apu_ticks = 0;
        self.pending.clear();
        self.track_frame = 0;
        self.rendered_frames = 0;
        self.finished = false;
    }

    /// Start or resume playback. Restarts from the initial snapshot if stopped or finished.
    pub fn play(&mut self) {
        if !self.playing || self.finished {
            self.reset();
        }
        self.playing = true;
        self.paused = false;
    }

    /// Pause or resume playback while preserving exact S-SMP and S-DSP state.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether playback is currently paused.
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.paused
    }

    /// Toggle repeat mode. When enabled, fade-out is suppressed and playback
    /// loops continuously instead of ending at `total_frames`.
    pub fn set_repeat(&mut self, repeat: bool) {
        self.repeat = repeat;
        if repeat {
            self.finished = false;
        }
    }

    /// Whether repeat mode is enabled.
    #[must_use]
    pub const fn repeat(&self) -> bool {
        self.repeat
    }

    /// Stop playback and reset S-SMP, S-DSP, and position back to the start.
    pub fn stop(&mut self) {
        self.reset();
        self.playing = false;
        self.paused = false;
    }

    /// Whether playback is started (even if currently paused).
    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Whether non-repeating playback has completed its duration and fade-out.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// Current playback position within the track window, in `48,000 Hz` frames.
    #[must_use]
    pub const fn position_frames(&self) -> u64 {
        self.track_frame
    }

    /// Total `48,000 Hz` frames rendered since start or last reset (monotonic).
    #[must_use]
    pub const fn rendered_frames(&self) -> u64 {
        self.rendered_frames
    }

    /// Number of `48,000 Hz` frames before fade-out begins.
    #[must_use]
    pub const fn play_frames(&self) -> u64 {
        self.play_frames
    }

    /// Number of `48,000 Hz` frames in the linear fade-out tail.
    #[must_use]
    pub const fn fade_frames(&self) -> u64 {
        self.fade_frames
    }

    /// Total `48,000 Hz` frames (`play_frames + fade_frames`).
    #[must_use]
    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// Metadata parsed from the loaded `.spc` file.
    #[must_use]
    pub fn metadata(&self) -> &SpcMetadata {
        &self.initial.metadata
    }

    /// Render up to `output.len()` canonical `48,000 Hz` stereo frames.
    ///
    /// Returns the number of active frames rendered before pausing, stopping,
    /// or finishing. Any remaining elements of `output` are filled with silence.
    ///
    /// # Panics
    /// Never panics by construction: `written` counts iterations over `output`,
    /// so `written <= output.len()` always holds.
    #[must_use]
    pub fn render(&mut self, output: &mut [StereoFrame]) -> usize {
        if !self.playing || self.paused || self.finished {
            output.fill([0, 0]);
            return 0;
        }
        let mut written = 0_usize;
        for slot in output.iter_mut() {
            if !self.repeat && self.track_frame >= self.total_frames {
                self.finished = true;
                break;
            }
            while self.pending.is_empty() {
                let mut bridge = DspBridge {
                    dsp: &mut self.dsp,
                    mixer: &mut self.mixer,
                    apu_ticks: &mut self.apu_ticks,
                    pending: &mut self.pending,
                };
                let _ = self.smp.step_cycle(&mut bridge);
            }
            let raw = self.pending.pop_front().unwrap_or([0, 0]);
            *slot = if !self.repeat && self.track_frame >= self.play_frames {
                apply_fade(raw, self.track_frame, self.play_frames, self.fade_frames)
            } else {
                raw
            };
            written += 1;
            self.rendered_frames = self.rendered_frames.saturating_add(1);
            self.track_frame = self.track_frame.saturating_add(1);
            if self.repeat {
                if self.play_frames > 0 && self.track_frame >= self.play_frames {
                    self.track_frame = 0;
                }
            } else if self.track_frame >= self.total_frames {
                self.finished = true;
                break;
            }
        }
        output[written..].fill([0, 0]);
        written
    }
}

fn build_apu(spc: &SpcFile) -> (SpcSmp, SpcDsp) {
    let mut smp = SpcSmp::new(OPEN_IPL, SpcRamDisable::Ignored);
    let aram = smp.aram_mut();
    aram[..0xffc0].copy_from_slice(&spc.aram[..0xffc0]);
    // Extra RAM backs $FFC0..=$FFFF for both S-DSP and S-SMP when IPL is disabled.
    aram[0xffc0..ARAM_LEN].copy_from_slice(&spc.extra_ram);
    let mut io_regs = [0_u8; 16];
    io_regs.copy_from_slice(&spc.aram[0x00f0..0x0100]);
    smp.load_spc_io(&io_regs);
    let _ = smp.cpu_mut().debug_set_registers(spc.registers);

    let mut dsp = SpcDsp::new();
    for (index, &value) in spc.dsp_regs.iter().enumerate() {
        if let Ok(address) = u8::try_from(index) {
            dsp.write_register(address, value);
        }
    }
    (smp, dsp)
}

/// Threaded `48,000 Hz` playback controller for [`SpcPlayer`], paired with a
/// pull-based [`AudioOutput`] ring for host audio devices.
///
/// Dropping [`SpcAudio`] cleanly stops and joins the background worker thread
/// and flushes the ring to silence.
pub struct SpcAudio {
    ring: Arc<Ring>,
    sender: Option<SyncSender<Request>>,
    worker: Option<JoinHandle<Box<SpcPlayer>>>,
}

impl SpcAudio {
    /// Spawn a background SPC playback worker for `spc`.
    ///
    /// # Errors
    /// Returns an error if the background audio worker thread cannot be spawned.
    pub fn spawn(
        spc: SpcFile,
        repeat: bool,
        volume: MasterVolume,
    ) -> io::Result<(Self, AudioOutput)> {
        let mut player = Box::new(SpcPlayer::new(spc));
        player.set_repeat(repeat);
        Self::spawn_player(player, repeat, volume)
    }

    /// Spawn a background SPC playback worker resuming an existing [`SpcPlayer`].
    ///
    /// # Errors
    /// Returns an error if the background audio worker thread cannot be spawned.
    pub fn spawn_player(
        mut player: Box<SpcPlayer>,
        repeat: bool,
        volume: MasterVolume,
    ) -> io::Result<(Self, AudioOutput)> {
        player.set_repeat(repeat);
        player.play();
        let ring = Arc::new(Ring::new(CAPACITY));
        let output = AudioOutput::new(ring.clone(), OUTPUT_RATE, volume, AudioFamily::MegaDrive);
        let (sender, receiver) = mpsc::sync_channel(0);
        let worker_ring = ring.clone();
        let worker = thread::Builder::new()
            .name("snes-spc-audio".into())
            .spawn(move || run_worker(player, &receiver, &worker_ring))?;
        Ok((
            Self {
                ring,
                sender: Some(sender),
                worker: Some(worker),
            },
            output,
        ))
    }

    /// Update repeat mode live on the worker thread.
    ///
    /// # Errors
    /// Returns an error if the worker thread has exited.
    pub fn set_repeat(&mut self, repeat: bool) -> io::Result<()> {
        self.request(WorkerCommand::SetRepeat(repeat))
    }

    /// Pause or resume rendering on the worker thread.
    ///
    /// # Errors
    /// Returns an error if the worker thread has exited.
    pub fn set_paused(&mut self, paused: bool) -> io::Result<()> {
        self.request(WorkerCommand::SetPaused(paused))
    }

    /// Stop playback, reset the player to the start, and discard queued PCM.
    ///
    /// # Errors
    /// Returns an error if the worker thread has exited.
    pub fn stop(&mut self) -> io::Result<()> {
        self.request(WorkerCommand::Stop)
    }

    /// Stop the worker thread and return the paused [`SpcPlayer`] so playback
    /// can be resumed later without keeping a thread or audio stream open.
    #[must_use]
    pub fn pause_and_take(mut self) -> Option<Box<SpcPlayer>> {
        self.sender.take();
        let player = self.worker.take().and_then(|handle| handle.join().ok());
        self.ring.flush(QUIET);
        player.map(|mut p| {
            p.set_paused(true);
            p
        })
    }

    /// Update output gain immediately without interrupting rendering.
    pub fn set_master_volume(&self, volume: MasterVolume) {
        self.ring.volume.store(volume.packed(), Relaxed);
    }

    /// Canonical `48,000 Hz` stereo frames delivered to the consumer since start.
    #[must_use]
    pub fn frames_delivered(&self) -> u64 {
        self.ring.frames_delivered()
    }

    /// Whether the track has finished rendering and drained its queued audio.
    #[must_use]
    pub fn drained(&self) -> bool {
        Ring::mode(self.ring.gate()) == DRAINING && self.ring.observed_fill() == 0
    }

    fn request(&mut self, command: WorkerCommand) -> io::Result<()> {
        let disconnected = || io::Error::new(io::ErrorKind::BrokenPipe, "SPC audio worker exited");
        let (ack, reply) = mpsc::sync_channel(0);
        self.sender
            .as_ref()
            .ok_or_else(disconnected)?
            .send(Request { command, ack })
            .map_err(|_| disconnected())?;
        reply.recv().map_err(|_| disconnected())
    }
}

impl Drop for SpcAudio {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.ring.flush(QUIET);
    }
}

struct Request {
    command: WorkerCommand,
    ack: SyncSender<()>,
}

enum WorkerCommand {
    SetRepeat(bool),
    SetPaused(bool),
    Stop,
}

fn run_worker(
    mut player: Box<SpcPlayer>,
    receiver: &Receiver<Request>,
    ring: &Ring,
) -> Box<SpcPlayer> {
    ring.flush(PRIMING);
    let mut block = [[0_i16; 2]; BLOCK_FRAMES];
    loop {
        let active = player.is_playing() && !player.paused() && !player.is_finished();
        let request = if active {
            if CAPACITY - ring.fill() >= BLOCK_FRAMES {
                match receiver.try_recv() {
                    Ok(request) => request,
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => {
                        let rendered = player.render(&mut block);
                        if rendered > 0 {
                            let mut writer = ring.writer();
                            for &frame in &block[..rendered] {
                                if !writer.push(frame) {
                                    break;
                                }
                            }
                        }
                        if player.is_finished() {
                            ring.set_mode(DRAINING);
                        } else if matches!(Ring::mode(ring.gate()), PRIMING | DRAINING)
                            && ring.fill() >= PRIME_FRAMES
                        {
                            ring.unmute();
                        }
                        continue;
                    }
                }
            } else {
                match receiver.recv_timeout(REFILL_WAIT) {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => continue,
                }
            }
        } else {
            let Ok(request) = receiver.recv() else { break };
            request
        };

        match request.command {
            WorkerCommand::SetRepeat(enabled) => {
                player.set_repeat(enabled);
                if enabled && Ring::mode(ring.gate()) == DRAINING {
                    if ring.observed_fill() >= PRIME_FRAMES {
                        ring.unmute();
                    } else {
                        ring.set_mode(PRIMING);
                    }
                }
            }
            WorkerCommand::SetPaused(paused) => {
                player.set_paused(paused);
                if paused {
                    ring.flush(QUIET);
                } else if player.is_playing() && !player.is_finished() {
                    ring.flush(PRIMING);
                }
            }
            WorkerCommand::Stop => {
                player.stop();
                ring.flush(QUIET);
            }
        }
        let _ = request.ack.send(());
    }
    player
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid SPC700 v0.30 binary with a hand-assembled SPC700
    /// tone driver and looping BRR square wave.
    ///
    /// Program at `$0200`:
    /// - `8F 4C F2` (`MOV $F2, #$4C`) -> select DSP `KON`
    /// - `8F 01 F3` (`MOV $F3, #$01`) -> key on voice 0
    /// - `2F FE`    (`BRA -2`)        -> idle loop while S-DSP plays
    ///
    /// Sample directory at `$0300` (`DIR = $03`), BRR looping square wave at `$0400`.
    fn synthetic_tone_spc_bytes(play_secs: u32, fade_ms: u32, binary_tag: bool) -> Vec<u8> {
        let mut raw = vec![0_u8; SPC_MIN_LEN];
        raw[..SPC_MAGIC.len()].copy_from_slice(SPC_MAGIC);
        raw[0x21] = 0x1a;
        raw[0x22] = 0x1a;
        raw[0x23] = 0x1a; // ID666 present
        raw[0x24] = 30; // Version minor 0.30
        raw[0x25..0x27].copy_from_slice(&0x0200_u16.to_le_bytes()); // PC
        raw[0x27] = 0x11; // A
        raw[0x28] = 0x22; // X
        raw[0x29] = 0x33; // Y
        raw[0x2a] = 0x00; // PSW (P=0)
        raw[0x2b] = 0xef; // SP

        // Shared ID666 string fields
        write_padded(&mut raw[0x2e..0x4e], b"Synthetic Square");
        write_padded(&mut raw[0x4e..0x6e], b"TopEmu Test Suite");
        write_padded(&mut raw[0x6e..0x7e], b"UnitTest");
        write_padded(&mut raw[0x7e..0x9e], b"Clean-room SPC fixture");

        if binary_tag {
            raw[0x9e..0xa2].copy_from_slice(&0x07e9_0101_u32.to_le_bytes());
            raw[0xa9..0xac].copy_from_slice(&play_secs.to_le_bytes()[..3]);
            raw[0xac..0xb0].copy_from_slice(&fade_ms.to_le_bytes());
            write_padded(&mut raw[0xb0..0xd0], b"Binary Composer");
            raw[0xd1] = 1; // Binary emulator ID
            raw[0xd2] = 0;
        } else {
            write_padded(&mut raw[0x9e..0xa9], b"12/21/2026");
            let play_text = format!("{play_secs}");
            let fade_text = format!("{fade_ms}");
            write_padded(&mut raw[0xa9..0xac], play_text.as_bytes());
            write_padded(&mut raw[0xac..0xb1], fade_text.as_bytes());
            write_padded(&mut raw[0xb1..0xd1], b"Text Composer");
            raw[0xd2] = b'1';
        }

        // ARAM starts at 0x100.
        let aram = &mut raw[HEADER_LEN..DSP_OFFSET];
        aram[0x00f1] = 0x00; // IPL disabled, timers off
        // Hand-assembled SPC700 driver at $0200.
        aram[0x0200..0x0208].copy_from_slice(&[
            0x8f, 0x4c, 0xf2, // MOV $F2, #$4C (DSPADDR = KON)
            0x8f, 0x01, 0xf3, // MOV $F3, #$01 (DSPDATA = key on voice 0)
            0x2f, 0xfe, // BRA -2
        ]);
        // Sample directory at $0300: entry 0 start=$0400, loop=$0400.
        aram[0x0300..0x0304].copy_from_slice(&[0x00, 0x04, 0x00, 0x04]);
        // Looping BRR square wave at $0400: shift=11, filter=0, loop=1, end=1 ($B3).
        aram[0x0400..0x0409]
            .copy_from_slice(&[0xb3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);

        // DSP registers at 0x10100.
        let dsp = &mut raw[DSP_OFFSET..DSP_OFFSET + DSP_LEN];
        dsp[0x00] = 0x7f; // V0VOLL = +127
        dsp[0x01] = 0x40; // V0VOLR = +64 (distinct stereo balance)
        dsp[0x02] = 0x00; // V0PITCHL
        dsp[0x03] = 0x10; // V0PITCHH = $1000 (1.0x native rate)
        dsp[0x04] = 0x00; // V0SRCN = 0
        dsp[0x05] = 0x00; // V0ADSR1 = GAIN mode
        dsp[0x07] = 0x7f; // V0GAIN = direct full level ($7F0)
        dsp[0x0c] = 0x7f; // MVOLL = +127
        dsp[0x1c] = 0x7f; // MVOLR = +127
        dsp[0x5d] = 0x03; // DIR = $03 ($0300)
        dsp[0x6c] = 0x20; // FLG = unmuted, not reset, echo writes disabled

        raw
    }

    fn write_padded(dst: &mut [u8], src: &[u8]) {
        let len = dst.len().min(src.len());
        dst[..len].copy_from_slice(&src[..len]);
    }

    fn peak_abs(frames: &[StereoFrame]) -> (i32, i32) {
        frames.iter().fold((0, 0), |(l, r), &[fl, fr]| {
            (l.max(i32::from(fl).abs()), r.max(i32::from(fr).abs()))
        })
    }

    #[test]
    fn parses_text_and_binary_id666_tags_and_registers() {
        let text_bytes = synthetic_tone_spc_bytes(125, 4500, false);
        let text_spc = SpcFile::parse(&text_bytes).unwrap();
        assert_eq!(text_spc.registers.pc, 0x0200);
        assert_eq!(text_spc.registers.a, 0x11);
        assert_eq!(text_spc.registers.x, 0x22);
        assert_eq!(text_spc.registers.y, 0x33);
        assert_eq!(text_spc.registers.psw, 0x00);
        assert_eq!(text_spc.registers.sp, 0xef);
        assert_eq!(text_spc.metadata.format, Id666Format::Text);
        assert_eq!(text_spc.metadata.title.as_deref(), Some("Synthetic Square"));
        assert_eq!(text_spc.metadata.game.as_deref(), Some("TopEmu Test Suite"));
        assert_eq!(text_spc.metadata.artist.as_deref(), Some("Text Composer"));
        assert_eq!(text_spc.metadata.play_ms, Some(125_000));
        assert_eq!(text_spc.metadata.fade_ms, Some(4_500));
        assert!(!text_spc.metadata.has_xid6);

        let bin_bytes = synthetic_tone_spc_bytes(180, 10_000, true);
        let bin_spc = SpcFile::parse(&bin_bytes).unwrap();
        assert_eq!(bin_spc.metadata.format, Id666Format::Binary);
        assert_eq!(bin_spc.metadata.title.as_deref(), Some("Synthetic Square"));
        assert_eq!(bin_spc.metadata.artist.as_deref(), Some("Binary Composer"));
        assert_eq!(bin_spc.metadata.play_ms, Some(180_000));
        assert_eq!(bin_spc.metadata.fade_ms, Some(10_000));
    }

    #[test]
    fn parses_xid6_extensions_and_skips_unknown_or_truncated_chunks_gracefully() {
        let mut bytes = synthetic_tone_spc_bytes(60, 2000, false);
        let mut xid6_body = Vec::new();
        // Sub-chunk 0x01 (title, string, padded to 4 bytes).
        let long_title = b"Extended Symphony Title Over 32 Chars\0";
        xid6_body.push(0x01);
        xid6_body.push(0x01);
        xid6_body.extend_from_slice(&u16::try_from(long_title.len()).unwrap().to_le_bytes());
        xid6_body.extend_from_slice(long_title);
        while !xid6_body.len().is_multiple_of(4) {
            xid6_body.push(0);
        }
        // Sub-chunk 0x30 (intro ticks = 3 * 64_000 = 3s).
        xid6_body.extend_from_slice(&[0x30, 0x04, 0x04, 0x00]);
        xid6_body.extend_from_slice(&(3_u32 * 64_000).to_le_bytes());
        // Sub-chunk 0x33 (fade ticks = 64_000 = 1s).
        xid6_body.extend_from_slice(&[0x33, 0x04, 0x04, 0x00]);
        xid6_body.extend_from_slice(&64_000_u32.to_le_bytes());
        // Unknown sub-chunk 0x7F (string) should be skipped safely.
        xid6_body.extend_from_slice(&[0x7f, 0x01, 0x03, 0x00, b'x', b'y', b'z', 0x00]);

        bytes.extend_from_slice(b"xid6");
        bytes.extend_from_slice(&u32::try_from(xid6_body.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(&xid6_body);

        let parsed = SpcFile::parse(&bytes).unwrap();
        assert!(parsed.metadata.has_xid6);
        assert_eq!(
            parsed.metadata.title.as_deref(),
            Some("Extended Symphony Title Over 32 Chars")
        );
        assert_eq!(parsed.metadata.play_ms, Some(3_000));
        assert_eq!(parsed.metadata.fade_ms, Some(1_000));

        // Truncated xid6 payload must still parse the base SPC without error.
        let mut truncated_xid6 = synthetic_tone_spc_bytes(60, 2000, false);
        truncated_xid6.extend_from_slice(b"xid6");
        truncated_xid6.extend_from_slice(&999_u32.to_le_bytes());
        truncated_xid6.extend_from_slice(&[0x01, 0x01, 0x20, 0x00, b'A', b'B']);
        let parsed_trunc = SpcFile::parse(&truncated_xid6).unwrap();
        assert!(parsed_trunc.metadata.has_xid6);
        assert_eq!(
            parsed_trunc.metadata.title.as_deref(),
            Some("Synthetic Square")
        );

        // Non-xid6 trailing junk is ignored cleanly.
        let mut junk = synthetic_tone_spc_bytes(60, 2000, false);
        junk.extend_from_slice(b"JUNK1234");
        let parsed_junk = SpcFile::parse(&junk).unwrap();
        assert!(!parsed_junk.metadata.has_xid6);
    }

    #[test]
    fn rejects_truncated_bad_magic_and_bad_marker_inputs() {
        let short = vec![0_u8; SPC_MIN_LEN - 1];
        assert_eq!(
            SpcFile::parse(&short),
            Err(SpcError::Truncated {
                expected: SPC_MIN_LEN,
                actual: SPC_MIN_LEN - 1,
            })
        );

        let mut bad_magic = synthetic_tone_spc_bytes(10, 1000, false);
        bad_magic[0] = b'X';
        assert_eq!(SpcFile::parse(&bad_magic), Err(SpcError::InvalidMagic));

        let mut bad_marker = synthetic_tone_spc_bytes(10, 1000, false);
        bad_marker[0x21] = 0x00;
        assert_eq!(
            SpcFile::parse(&bad_marker),
            Err(SpcError::InvalidHeaderMarker)
        );
    }

    #[test]
    fn synthetic_spc_produces_non_silent_stereo_48khz_pcm_and_runs_extra_ram() {
        let bytes = synthetic_tone_spc_bytes(2, 500, false);
        let spc = SpcFile::parse(&bytes).unwrap();
        let mut player = SpcPlayer::new(spc);

        let mut pcm = vec![[0_i16; 2]; 512];
        let rendered = player.render(&mut pcm);
        assert_eq!(rendered, 512);
        let (peak_l, peak_r) = peak_abs(&pcm);
        assert!(peak_l > 4_000, "left channel should be audible: {peak_l}");
        assert!(peak_r > 2_000, "right channel should be audible: {peak_r}");
        assert!(
            peak_l > peak_r,
            "left volume ($7F) should exceed right volume ($40): L={peak_l} R={peak_r}"
        );

        // Verify extra RAM ($FFC0..=$FFFF) executes when IPL is disabled (CONTROL.7 == 0).
        let mut extra_bytes = synthetic_tone_spc_bytes(2, 500, false);
        extra_bytes[0x25..0x27].copy_from_slice(&0xffc0_u16.to_le_bytes()); // PC = $FFC0
        // Fill ARAM $FFC0..$FFFF with STOP ($FF), put real driver in extra_ram ($101C0..$10200).
        extra_bytes[HEADER_LEN + 0xffc0..DSP_OFFSET].fill(0xff);
        extra_bytes[EXTRA_RAM_OFFSET..EXTRA_RAM_OFFSET + 8]
            .copy_from_slice(&[0x8f, 0x4c, 0xf2, 0x8f, 0x01, 0xf3, 0x2f, 0xfe]);
        let extra_spc = SpcFile::parse(&extra_bytes).unwrap();
        let mut extra_player = SpcPlayer::new(extra_spc);
        let mut extra_pcm = vec![[0_i16; 2]; 512];
        assert_eq!(extra_player.render(&mut extra_pcm), 512);
        let (extra_l, _) = peak_abs(&extra_pcm);
        assert!(
            extra_l > 4_000,
            "extra_ram driver at $FFC0 must execute when IPL disabled: {extra_l}"
        );
    }

    #[test]
    fn duration_fade_out_repeat_pause_and_clean_stop() {
        let mut bytes = synthetic_tone_spc_bytes(1, 1000, false);
        // Use xid6 to set a short deterministic duration: 50 ms play + 50 ms fade.
        let mut xid6 = Vec::new();
        xid6.extend_from_slice(&[0x30, 0x04, 0x04, 0x00]);
        xid6.extend_from_slice(&3_200_u32.to_le_bytes()); // 3200 / 64 = 50 ms = 2400 frames
        xid6.extend_from_slice(&[0x33, 0x04, 0x04, 0x00]);
        xid6.extend_from_slice(&3_200_u32.to_le_bytes()); // 50 ms fade = 2400 frames
        bytes.extend_from_slice(b"xid6");
        bytes.extend_from_slice(&u32::try_from(xid6.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(&xid6);

        let spc = SpcFile::parse(&bytes).unwrap();
        let mut player = SpcPlayer::new(spc.clone());
        assert_eq!(player.play_frames(), 2_400);
        assert_eq!(player.fade_frames(), 2_400);
        assert_eq!(player.total_frames(), 4_800);

        // Render full-gain region.
        let mut body = vec![[0_i16; 2]; 2_400];
        assert_eq!(player.render(&mut body), 2_400);
        let (body_peak, _) = peak_abs(&body[512..]);
        assert!(body_peak > 4_000);

        // Pause produces silence and preserves position.
        player.set_paused(true);
        let mut paused_buf = vec![[123_i16; 2]; 64];
        assert_eq!(player.render(&mut paused_buf), 0);
        assert!(paused_buf.iter().all(|&f| f == [0, 0]));
        assert_eq!(player.position_frames(), 2_400);
        player.set_paused(false);

        // Render fade-out region + extra tail to verify clean end.
        let mut fade = vec![[0_i16; 2]; 3_000];
        let rendered = player.render(&mut fade);
        assert_eq!(rendered, 2_400);
        assert!(player.is_finished());
        let (early_fade_peak, _) = peak_abs(&fade[..400]);
        let (late_fade_peak, _) = peak_abs(&fade[2_000..2_400]);
        assert!(
            early_fade_peak > late_fade_peak,
            "fade-out must attenuate: early={early_fade_peak} late={late_fade_peak}"
        );
        assert!(fade[2_400..].iter().all(|&f| f == [0, 0]));

        // Repeat keeps producing full-amplitude audio past total_frames.
        let mut repeating = SpcPlayer::new(spc.clone());
        repeating.set_repeat(true);
        let mut chunk = vec![[0_i16; 2]; 1_000];
        for _ in 0..7 {
            assert_eq!(repeating.render(&mut chunk), 1_000);
            assert!(!repeating.is_finished());
        }
        assert_eq!(repeating.rendered_frames(), 7_000);
        let (repeat_peak, _) = peak_abs(&chunk);
        assert!(
            repeat_peak > 4_000,
            "repeating playback must stay audible past total_frames: {repeat_peak}"
        );

        // Clean stop resets position and silences output.
        repeating.stop();
        assert!(!repeating.is_playing());
        assert_eq!(repeating.position_frames(), 0);
        assert_eq!(repeating.render(&mut chunk), 0);
        assert!(chunk.iter().all(|&f| f == [0, 0]));

        // Threaded SpcAudio delivers audible frames and supports pause_and_take + drop.
        let (mut audio, mut output) = SpcAudio::spawn(spc, false, MasterVolume::default()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut pulled = vec![[0_i16; 2]; 256];
        let mut audible = false;
        while std::time::Instant::now() < deadline {
            output.pull(&mut pulled);
            if peak_abs(&pulled).0 > 1_000 {
                audible = true;
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(audible, "SpcAudio worker must emit audible 48 kHz PCM");
        audio.set_repeat(true).unwrap();
        let resumed = audio.pause_and_take().expect("worker returned player");
        assert!(resumed.paused());
        assert!(resumed.repeat());
    }
}
