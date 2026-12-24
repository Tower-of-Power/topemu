// SPDX-License-Identifier: MPL-2.0
//! The Q subchannel, and sidecar files that carry the disc's real one.
//!
//! ## Overview
//!
//! Each frame has 96 subcode symbols with one bit of each channel, P in bit
//! 7 to W in bit 0. The 96 bits of Q make 12 bytes: control and mode, nine
//! bytes of content, and a check code. Some discs hold deliberate errors in
//! Q that a CUE image cannot record. A sidecar file lists those frames, and
//! an importer applies it to the subcode it builds.
//!
//! ## Format map
//!
//! | Byte of Q | Mode 1 in the program and lead-out | Mode 1 in the lead-in |
//! |---|---|---|
//! | 0 | control (bits 7–4), mode (bits 3–0) | same |
//! | 1 | track, BCD; `$AA` lead-out | 0 |
//! | 2 | index, BCD | point: `$01`–`$99`, `$A0`–`$A2` |
//! | 3–5 | time in the track, falling in a pause | running time |
//! | 6 | 0 | 0 |
//! | 7–9 | absolute time | the point's address or value |
//! | 10–11 | check code, high byte first | same |
//!
//! | Sidecar | Header | Entry |
//! |---|---|---|
//! | SBI | `"SBI"`, 0 | absolute time (3, BCD), format (1), then format 1: Q bytes 0–9; format 2: Q bytes 3–5; format 3: Q bytes 7–9 |
//! | LSD | none | absolute time (3, BCD), Q bytes 0–11 |
//!
//! ## Behaviour and quirks
//!
//! 1. **Check code.** CRC-16 with polynomial x¹⁶ + x¹² + x⁵ + 1 from zero,
//!    most significant bit first, stored inverted. Official \[1].
//! 2. **SBI cannot say what the check code was.** Every frame it lists is
//!    taken to have a wrong one, and [`Sidecar::apply`] writes the inverse
//!    of the right code. A drive that ignores such frames behaves the same
//!    for any wrong value; a program that reads the two bytes would see a
//!    made-up value, so [`SidecarKind::has_check_code`] says which it is.
//!    High confidence for the format \[2], \[3]; the value is project policy.
//! 3. **LSD keeps all twelve bytes**, and they are used unchanged. Medium
//!    confidence, single source \[3].
//! 4. **Only Q changes.** A sidecar never touches P or R–W.
//! 5. **Refusals.** A bad header, a cut entry, an unknown entry format, an
//!    address that is not BCD and a frame listed twice are errors. Project
//!    policy: a file read by halves would look like a bad copy.
//!
//! Catalogue numbers (mode 2), recording codes (mode 3) and the
//! multi-session modes are named and not decoded: drives return their bytes.
//!
//! ## References
//!
//! - \[1] ECMA-130, *Data interchange on read-only 120 mm optical data
//!   disks (CD-ROM)*, clause 22.
//! - \[2] psx-spx, "CDROM Subchannels" and "CDROM Subchannel Images".
//!   <https://psx-spx.consoledev.net/cdromformat/>,
//!   <https://psx-spx.consoledev.net/cdromfileformats/>
//! - \[3] `DuckStation` at `0421aada3a8df2239d2f514f753caf944b7d0831`,
//!   `src/core/cdrom_subq_replacement.cpp:21-37` for both layouts and
//!   `:85-88` for the check code of an SBI entry. Read for facts; it accepts
//!   entry format 1 only.

use alloc::{boxed::Box, vec::Vec};

/// Packed subcode symbols of one frame.
pub const SYMBOLS: usize = 96;
/// Bytes of one channel of one frame.
pub const CHANNEL_BYTES: usize = 12;

const Q_BIT: u8 = 0x40;

/// Absolute frames of an MSF address in BCD, or `None` if it is not one.
#[must_use]
pub fn bcd_frames(msf: [u8; 3]) -> Option<u32> {
    let digits = |value: u8| {
        (value >> 4 < 10 && (value & 15) < 10)
            .then(|| u32::from(value >> 4) * 10 + u32::from(value & 15))
    };
    let [minutes, seconds, frames] = [digits(msf[0])?, digits(msf[1])?, digits(msf[2])?];
    (seconds < 60 && frames < 75).then_some((minutes * 60 + seconds) * 75 + frames)
}

/// The check code of the first ten bytes of a channel (quirk 1).
#[must_use]
pub fn check_code(content: &[u8; 10]) -> u16 {
    let mut code = 0u16;
    for &byte in content {
        code ^= u16::from(byte) << 8;
        for _ in 0..8 {
            code = (code << 1) ^ if code & 0x8000 == 0 { 0 } else { 0x1021 };
        }
    }
    !code
}

/// What a Q channel says, decoded only as far as every drive needs it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QContent {
    /// Mode 1 with a track number, or `$AA` for the lead-out.
    Position {
        /// Raw byte: BCD track number, or `$AA`.
        track: u8,
        /// Raw byte: BCD index.
        index: u8,
        /// Raw BCD time in the track.
        relative: [u8; 3],
        /// Raw BCD absolute time.
        absolute: [u8; 3],
    },
    /// Mode 1 with track 0: one entry of the table of contents.
    Toc {
        point: u8,
        running: [u8; 3],
        /// The point's address, or the values of `$A0` and `$A1`.
        value: [u8; 3],
    },
    /// Any other mode, with its number.
    Other(u8),
}

/// The twelve Q bytes of one frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SubQ(pub [u8; CHANNEL_BYTES]);

impl SubQ {
    /// Collects Q from the packed symbols.
    #[must_use]
    pub fn unpack(symbols: &[u8; SYMBOLS]) -> Self {
        let mut bytes = [0; CHANNEL_BYTES];
        for (i, symbol) in symbols.iter().enumerate() {
            bytes[i / 8] |= u8::from(symbol & Q_BIT != 0) << (7 - i % 8);
        }
        Self(bytes)
    }

    /// Writes Q into the packed symbols and leaves the other channels.
    pub fn pack(self, symbols: &mut [u8; SYMBOLS]) {
        for (i, symbol) in symbols.iter_mut().enumerate() {
            *symbol &= !Q_BIT;
            if (self.0[i / 8] >> (7 - i % 8)) & 1 != 0 {
                *symbol |= Q_BIT;
            }
        }
    }

    /// Builds Q from its first ten bytes with the right check code.
    #[must_use]
    pub fn sealed(content: [u8; 10]) -> Self {
        Self::with_code(content, check_code(&content))
    }

    fn with_code(content: [u8; 10], code: u16) -> Self {
        let mut bytes = [0; CHANNEL_BYTES];
        bytes[..10].copy_from_slice(&content);
        bytes[10..].copy_from_slice(&code.to_be_bytes());
        Self(bytes)
    }

    /// The first ten bytes.
    #[must_use]
    pub fn content(self) -> [u8; 10] {
        core::array::from_fn(|i| self.0[i])
    }

    /// True when the check code matches.
    #[must_use]
    pub fn is_valid(self) -> bool {
        check_code(&self.content()) == u16::from_be_bytes([self.0[10], self.0[11]])
    }

    /// The four control bits: pre-emphasis 1, copy permitted 2, data 4,
    /// four channels 8.
    #[must_use]
    pub const fn control(self) -> u8 {
        self.0[0] >> 4
    }

    /// The Q mode, called ADR.
    #[must_use]
    pub const fn mode(self) -> u8 {
        self.0[0] & 15
    }

    /// Splits the content by mode. It does not look at the check code.
    #[must_use]
    pub const fn decode(self) -> QContent {
        let q = self.0;
        let (first, second) = ([q[3], q[4], q[5]], [q[7], q[8], q[9]]);
        match (self.mode(), q[1]) {
            (1, 0) => QContent::Toc {
                point: q[2],
                running: first,
                value: second,
            },
            (1, track) => QContent::Position {
                track,
                index: q[2],
                relative: first,
                absolute: second,
            },
            (mode, _) => QContent::Other(mode),
        }
    }
}

/// Which file a sidecar came from. This is the origin mark of the frames it
/// changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SidecarKind {
    Sbi,
    Lsd,
}

impl SidecarKind {
    /// True when the check code of a changed frame is the disc's own and not
    /// a stand-in for "wrong" (quirk 2).
    #[must_use]
    pub const fn has_check_code(self) -> bool {
        matches!(self, Self::Lsd)
    }
}

/// Why a sidecar was refused. `entry` counts from zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SidecarError {
    /// The SBI file identifier is missing.
    Header,
    /// The file ends inside an entry.
    Truncated { entry: usize },
    /// The address is not a BCD time.
    Address { entry: usize },
    /// SBI entry format other than 1, 2 or 3.
    Format { entry: usize, format: u8 },
    /// The same absolute frame is listed twice.
    Duplicate { frame: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Change {
    All([u8; 12]),
    Content([u8; 10]),
    Relative([u8; 3]),
    Absolute([u8; 3]),
}

/// The Q channels of a sidecar file, by absolute frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sidecar {
    kind: SidecarKind,
    changes: Box<[(u32, Change)]>,
}

/// Takes `N` bytes off the front.
fn take<const N: usize>(rest: &mut &[u8], entry: usize) -> Result<[u8; N], SidecarError> {
    let (head, tail) = rest
        .split_first_chunk::<N>()
        .ok_or(SidecarError::Truncated { entry })?;
    *rest = tail;
    Ok(*head)
}

impl Sidecar {
    /// Parses an SBI file.
    ///
    /// # Errors
    /// See [`SidecarError`]; nothing is taken from a refused file.
    pub fn parse_sbi(bytes: &[u8]) -> Result<Self, SidecarError> {
        let rest = bytes.strip_prefix(b"SBI\0").ok_or(SidecarError::Header)?;
        Self::parse(SidecarKind::Sbi, rest, |rest, entry| {
            let [format] = take(rest, entry)?;
            Ok(match format {
                1 => Change::Content(take(rest, entry)?),
                2 => Change::Relative(take(rest, entry)?),
                3 => Change::Absolute(take(rest, entry)?),
                _ => return Err(SidecarError::Format { entry, format }),
            })
        })
    }

    /// Parses an LSD file.
    ///
    /// # Errors
    /// See [`SidecarError`]; nothing is taken from a refused file.
    pub fn parse_lsd(bytes: &[u8]) -> Result<Self, SidecarError> {
        Self::parse(SidecarKind::Lsd, bytes, |rest, entry| {
            take(rest, entry).map(Change::All)
        })
    }

    fn parse(
        kind: SidecarKind,
        mut rest: &[u8],
        change: impl Fn(&mut &[u8], usize) -> Result<Change, SidecarError>,
    ) -> Result<Self, SidecarError> {
        let mut changes = Vec::new();
        while !rest.is_empty() {
            let entry = changes.len();
            let address = take(&mut rest, entry)?;
            let frame = bcd_frames(address).ok_or(SidecarError::Address { entry })?;
            changes.push((frame, change(&mut rest, entry)?));
        }
        changes.sort_unstable_by_key(|(frame, _)| *frame);
        if let Some(pair) = changes.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(SidecarError::Duplicate { frame: pair[0].0 });
        }
        Ok(Self {
            kind,
            changes: changes.into_boxed_slice(),
        })
    }

    #[must_use]
    pub const fn kind(&self) -> SidecarKind {
        self.kind
    }

    /// The absolute frames the file changes, in ascending order, with the
    /// 150-frame bias like every position in this crate.
    pub fn frames(&self) -> impl Iterator<Item = u32> + '_ {
        self.changes.iter().map(|(frame, _)| *frame)
    }

    /// Applies the file to the subcode of one frame. Returns the origin mark
    /// when the frame is listed, and `None` when it was left alone.
    pub fn apply(&self, frame: u32, symbols: &mut [u8; SYMBOLS]) -> Option<SidecarKind> {
        let at = self
            .changes
            .binary_search_by_key(&frame, |(frame, _)| *frame)
            .ok()?;
        let mut content = SubQ::unpack(symbols).content();
        match self.changes[at].1 {
            Change::All(bytes) => {
                SubQ(bytes).pack(symbols);
                return Some(self.kind);
            }
            Change::Content(bytes) => content = bytes,
            Change::Relative(time) => content[3..6].copy_from_slice(&time),
            Change::Absolute(time) => content[7..].copy_from_slice(&time),
        }
        SubQ::with_code(content, !check_code(&content)).pack(symbols);
        Some(self.kind)
    }
}
