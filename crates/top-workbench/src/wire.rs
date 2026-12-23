// SPDX-License-Identifier: MPL-2.0
//! Byte primitives shared by the bench file and the bench movie.
//!
//! Integers are big-endian. Every count and every length is a `u64`, so no
//! value has a size the encoder must refuse.

use alloc::{string::String, vec::Vec};

use crate::{PadMap, Route, SeatIndex};

/// Why a container could not be read. Nothing was loaded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileError {
    /// The magic number is not the expected one.
    WrongKind,
    /// A container version this build does not read.
    Version(u16),
    /// The bytes changed since they were written, or the end is missing.
    Checksum,
    /// A length or a count goes beyond the end.
    Truncated,
    /// A tag without a meaning, invalid text or bytes after the end.
    Malformed,
    /// A host event, or a value inside one, that this build does not know.
    UnknownEvent(u16),
    /// An active entry of a kind or class that this build does not know.
    UnknownEntry(u16),
    /// A binding section of a movie that this build does not know.
    UnknownSection([u8; 4]),
}

pub(crate) fn put_len(out: &mut Vec<u8>, len: usize) {
    out.extend((len as u64).to_be_bytes());
}

pub(crate) fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_len(out, bytes.len());
    out.extend(bytes);
}

pub(crate) fn put_text(out: &mut Vec<u8>, text: &str) {
    put_bytes(out, text.as_bytes());
}

/// `0 | 1 value:u64`.
pub(crate) fn put_option(out: &mut Vec<u8>, value: Option<u64>) {
    out.push(u8::from(value.is_some()));
    out.extend(value.iter().flat_map(|value| value.to_be_bytes()));
}

/// `magic version body checksum`.
pub(crate) fn seal(magic: [u8; 4], version: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 14);
    out.extend(magic);
    out.extend(version.to_be_bytes());
    out.extend(body);
    out.extend(xxh64(&out).to_be_bytes());
    out
}

/// Check the frame and return its body.
pub(crate) fn open(magic: [u8; 4], version: u16, bytes: &[u8]) -> Result<Reader<'_>, FileError> {
    open_one_of(magic, &[version], bytes).map(|(_, body)| body)
}

/// Check the frame of a container that this build reads in several versions.
/// Returns the version and the body.
pub(crate) fn open_one_of<'a>(
    magic: [u8; 4],
    versions: &[u16],
    bytes: &'a [u8],
) -> Result<(u16, Reader<'a>), FileError> {
    let mut head = Reader(bytes);
    if head.array().ok() != Some(magic) {
        return Err(FileError::WrongKind);
    }
    let found = u16::from_be_bytes(head.array()?);
    if !versions.contains(&found) {
        return Err(FileError::Version(found));
    }
    let (body, sum) = head.0.split_last_chunk().ok_or(FileError::Truncated)?;
    if xxh64(&bytes[..bytes.len() - 8]) != u64::from_be_bytes(*sum) {
        return Err(FileError::Checksum);
    }
    Ok((found, Reader(body)))
}

pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], FileError> {
        let (head, rest) = self.0.split_first_chunk().ok_or(FileError::Truncated)?;
        self.0 = rest;
        Ok(*head)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, FileError> {
        self.array().map(|[byte]| byte)
    }

    pub(crate) fn u16(&mut self) -> Result<u16, FileError> {
        self.array().map(u16::from_be_bytes)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, FileError> {
        self.array().map(u32::from_be_bytes)
    }

    pub(crate) fn u64(&mut self) -> Result<u64, FileError> {
        self.array().map(u64::from_be_bytes)
    }

    pub(crate) fn flag(&mut self) -> Result<bool, FileError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(FileError::Malformed),
        }
    }

    pub(crate) fn option<T>(
        &mut self,
        item: impl FnOnce(&mut Self) -> Result<T, FileError>,
    ) -> Result<Option<T>, FileError> {
        if self.flag()? {
            item(self).map(Some)
        } else {
            Ok(None)
        }
    }

    pub(crate) fn seat(&mut self) -> Result<SeatIndex, FileError> {
        self.u8().map(SeatIndex)
    }

    pub(crate) fn bytes(&mut self) -> Result<&'a [u8], FileError> {
        let len = usize::try_from(self.u64()?).map_err(|_| FileError::Truncated)?;
        let (head, rest) = self.0.split_at_checked(len).ok_or(FileError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }

    pub(crate) fn text(&mut self) -> Result<String, FileError> {
        core::str::from_utf8(self.bytes()?)
            .map(String::from)
            .map_err(|_| FileError::Malformed)
    }

    /// A counted list. Every item takes at least one byte, so a false count
    /// ends at the end of the input and reserves no memory.
    pub(crate) fn list<T>(
        &mut self,
        item: impl Fn(&mut Self) -> Result<T, FileError>,
    ) -> Result<Vec<T>, FileError> {
        let count = self.u64()?;
        let mut items = Vec::new();
        for _ in 0..count {
            items.push(item(self)?);
        }
        Ok(items)
    }

    pub(crate) fn finish(self) -> Result<(), FileError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(FileError::Malformed)
        }
    }
}

pub(crate) fn put_route(out: &mut Vec<u8>, route: &Route) {
    match route {
        Route::Seat { seat, port } => out.extend([1, seat.0, *port]),
        Route::Mirror { seats } => {
            out.push(2);
            put_len(out, seats.len());
            out.extend(seats.iter().flat_map(|&(seat, port)| [seat.0, port]));
        }
        Route::Mapped { seat, port, map } => {
            out.extend([3, seat.0, *port]);
            out.extend(map.0.iter().flat_map(|buttons| buttons.to_be_bytes()));
        }
    }
}

pub(crate) fn read_route(from: &mut Reader<'_>) -> Result<Route, FileError> {
    Ok(match from.u8()? {
        1 => Route::Seat {
            seat: from.seat()?,
            port: from.u8()?,
        },
        2 => Route::Mirror {
            seats: from.list(|from| Ok((from.seat()?, from.u8()?)))?,
        },
        3 => {
            let (seat, port) = (from.seat()?, from.u8()?);
            let mut map = [0; 16];
            for buttons in &mut map {
                *buttons = from.u16()?;
            }
            Route::Mapped {
                seat,
                port,
                map: PadMap(map),
            }
        }
        _ => return Err(FileError::Malformed),
    })
}

const P1: u64 = 0x9e37_79b1_85eb_ca87;
const P2: u64 = 0xc2b2_ae3d_27d4_eb4f;
const P3: u64 = 0x1656_67b1_9e37_79f9;
const P4: u64 = 0x85eb_ca77_c2b2_ae63;
const P5: u64 = 0x27d4_eb2f_1656_67c5;

/// XXH64 with seed 0, from draft-josefsson-xxhash-00 §3: the digest of
/// `docs/specs/STATE-FILE-FORMAT.md`. The crate that holds the streaming
/// form depends on the state layer, which this crate may not name.
pub(crate) fn xxh64(bytes: &[u8]) -> u64 {
    const fn round(lane: u64, word: u64) -> u64 {
        lane.wrapping_add(word.wrapping_mul(P2))
            .rotate_left(31)
            .wrapping_mul(P1)
    }

    let mut rest = bytes;
    let mut hash = P5;
    if bytes.len() >= 32 {
        let mut lanes = [P1.wrapping_add(P2), P2, 0, 0_u64.wrapping_sub(P1)];
        while let Some((stripe, tail)) = rest.split_first_chunk::<32>() {
            let mut words = &stripe[..];
            for lane in &mut lanes {
                if let Some((word, next)) = words.split_first_chunk() {
                    *lane = round(*lane, u64::from_le_bytes(*word));
                    words = next;
                }
            }
            rest = tail;
        }
        hash = lanes
            .iter()
            .zip([1, 7, 12, 18])
            .fold(0, |sum: u64, (lane, by)| {
                sum.wrapping_add(lane.rotate_left(by))
            });
        for lane in lanes {
            hash = (hash ^ round(0, lane)).wrapping_mul(P1).wrapping_add(P4);
        }
    }
    hash = hash.wrapping_add(bytes.len() as u64);
    while let Some((word, tail)) = rest.split_first_chunk() {
        hash = (hash ^ round(0, u64::from_le_bytes(*word)))
            .rotate_left(27)
            .wrapping_mul(P1)
            .wrapping_add(P4);
        rest = tail;
    }
    if let Some((word, tail)) = rest.split_first_chunk() {
        hash = (hash ^ u64::from(u32::from_le_bytes(*word)).wrapping_mul(P1))
            .rotate_left(23)
            .wrapping_mul(P2)
            .wrapping_add(P3);
        rest = tail;
    }
    for &byte in rest {
        hash = (hash ^ u64::from(byte).wrapping_mul(P5))
            .rotate_left(11)
            .wrapping_mul(P1);
    }
    hash = (hash ^ hash >> 33).wrapping_mul(P2);
    hash = (hash ^ hash >> 29).wrapping_mul(P3);
    hash ^ hash >> 32
}
