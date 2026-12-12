// SPDX-License-Identifier: MPL-2.0
//! Bounded, in-memory IPS, BPS and UPS transforms.
//!
//! Format contract: `docs/specs/content/patch-formats.md`.

use sha1::{Digest, Sha1};
use std::fmt;

/// Maximum size of a returned patched image.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Supported patch signatures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatchFormat {
    Ips,
    Bps,
    Ups,
}

/// Input or output whose integrity failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HashSubject {
    Patch,
    Base,
    Result,
}

/// Invalid patch data or failed integrity verification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PatchError {
    UnknownFormat,
    WrongMagic,
    Truncated,
    InvalidData(&'static str),
    OffsetOverflow,
    OutputTooLarge,
    AllocationFailed,
    SizeMismatch,
    CrcMismatch(HashSubject),
    Sha1Mismatch(HashSubject),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat => f.write_str("The patch format is unsupported."),
            Self::WrongMagic => f.write_str("The patch does not match its listed format."),
            Self::Truncated => f.write_str("The patch is incomplete."),
            Self::InvalidData(reason) => write!(f, "The patch contains invalid data ({reason})."),
            Self::OffsetOverflow => f.write_str("The patch refers to an invalid offset."),
            Self::OutputTooLarge => f.write_str("The patched ROM exceeds the supported size."),
            Self::AllocationFailed => {
                f.write_str("There is not enough memory to apply this patch.")
            }
            Self::SizeMismatch => f.write_str("The ROM size does not match the patch."),
            Self::CrcMismatch(subject) | Self::Sha1Mismatch(subject) => {
                let name = match subject {
                    HashSubject::Patch => "patch",
                    HashSubject::Base => "base ROM",
                    HashSubject::Result => "patched ROM",
                };
                let algorithm = if matches!(self, Self::CrcMismatch(_)) {
                    "CRC32"
                } else {
                    "SHA-1"
                };
                write!(f, "The {name} failed its {algorithm} check.")
            }
        }
    }
}

impl std::error::Error for PatchError {}

/// Detect a supported format from its complete magic bytes.
#[must_use]
pub fn detect(patch: &[u8]) -> Option<PatchFormat> {
    if patch.starts_with(b"PATCH") {
        Some(PatchFormat::Ips)
    } else if patch.starts_with(b"BPS1") {
        Some(PatchFormat::Bps)
    } else if patch.starts_with(b"UPS1") {
        Some(PatchFormat::Ups)
    } else {
        None
    }
}

/// Apply a patch without modifying either input.
///
/// # Errors
/// Rejects malformed data, invalid embedded checksums, and oversized outputs.
pub fn apply(format: PatchFormat, base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
    if detect(patch) != Some(format) {
        return Err(PatchError::WrongMagic);
    }
    match format {
        PatchFormat::Ips => ips(base, patch),
        PatchFormat::Bps => bps(base, patch),
        PatchFormat::Ups => ups(base, patch),
    }
}

/// Detect and apply a patch only when all three SHA-1 digests match.
///
/// # Errors
/// Returns a typed hash mismatch before returning any result; also propagates
/// format, malformed-data, allocation and output-limit errors.
pub fn apply_verified(
    base: &[u8],
    patch: &[u8],
    expected_patch_sha1: [u8; 20],
    expected_base_sha1: [u8; 20],
    expected_result_sha1: [u8; 20],
) -> Result<Vec<u8>, PatchError> {
    check_sha1(patch, expected_patch_sha1, HashSubject::Patch)?;
    check_sha1(base, expected_base_sha1, HashSubject::Base)?;
    let result = apply(detect(patch).ok_or(PatchError::UnknownFormat)?, base, patch)?;
    check_sha1(&result, expected_result_sha1, HashSubject::Result)?;
    Ok(result)
}

fn check_sha1(bytes: &[u8], expected: [u8; 20], subject: HashSubject) -> Result<(), PatchError> {
    if <[u8; 20]>::from(Sha1::digest(bytes)) != expected {
        return Err(PatchError::Sha1Mismatch(subject));
    }
    Ok(())
}

fn check_crc(bytes: &[u8], expected: u32, subject: HashSubject) -> Result<(), PatchError> {
    if crc32fast::hash(bytes) != expected {
        return Err(PatchError::CrcMismatch(subject));
    }
    Ok(())
}

fn size(value: u64) -> Result<usize, PatchError> {
    let value = usize::try_from(value).map_err(|_| PatchError::OutputTooLarge)?;
    if value > MAX_OUTPUT_BYTES {
        return Err(PatchError::OutputTooLarge);
    }
    Ok(value)
}

fn grow(output: &mut Vec<u8>, len: usize) -> Result<(), PatchError> {
    size(len as u64)?;
    if len > output.len() {
        output
            .try_reserve_exact(len - output.len())
            .map_err(|_| PatchError::AllocationFailed)?;
        output.resize(len, 0);
    }
    Ok(())
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], PatchError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(PatchError::OffsetOverflow)?;
        let bytes = self.bytes.get(self.pos..end).ok_or(PatchError::Truncated)?;
        self.pos = end;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, PatchError> {
        Ok(self.take(1)?[0])
    }

    fn be(&mut self, len: usize) -> Result<usize, PatchError> {
        Ok(self
            .take(len)?
            .iter()
            .fold(0, |v, b| (v << 8) | usize::from(*b)))
    }

    fn varint(&mut self) -> Result<u64, PatchError> {
        let mut value = 0u64;
        let mut place = 1u64;
        loop {
            let byte = self.byte()?;
            value = value
                .checked_add(
                    u64::from(byte & 0x7f)
                        .checked_mul(place)
                        .ok_or(PatchError::OffsetOverflow)?,
                )
                .ok_or(PatchError::OffsetOverflow)?;
            if byte & 0x80 != 0 {
                return Ok(value);
            }
            place = place.checked_mul(128).ok_or(PatchError::OffsetOverflow)?;
            value = value.checked_add(place).ok_or(PatchError::OffsetOverflow)?;
        }
    }

    fn done(&self) -> bool {
        self.pos == self.bytes.len()
    }
}

fn ips(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
    let mut output = Vec::new();
    grow(&mut output, base.len())?;
    output.copy_from_slice(base);
    let mut reader = Reader {
        bytes: patch,
        pos: 5,
    };
    loop {
        let address = reader.take(3)?;
        if address == b"EOF" {
            if !reader.done() {
                let len = reader.be(3)?;
                if !reader.done() {
                    return Err(PatchError::InvalidData("IPS trailer"));
                }
                grow(&mut output, len)?;
                output.truncate(len);
            }
            return Ok(output);
        }
        let start = address
            .iter()
            .fold(0usize, |v, b| (v << 8) | usize::from(*b));
        let len = reader.be(2)?;
        if len == 0 {
            let count = reader.be(2)?;
            let byte = reader.byte()?;
            let end = start.checked_add(count).ok_or(PatchError::OffsetOverflow)?;
            grow(&mut output, end)?;
            output[start..end].fill(byte);
        } else {
            let data = reader.take(len)?;
            let end = start.checked_add(len).ok_or(PatchError::OffsetOverflow)?;
            grow(&mut output, end)?;
            output[start..end].copy_from_slice(data);
        }
    }
}

// Split the footer before parsing, so operand reads cannot consume CRC bytes.
fn footer(patch: &[u8]) -> Result<(Reader<'_>, [u32; 3]), PatchError> {
    let end = patch
        .len()
        .checked_sub(12)
        .filter(|end| *end >= 4)
        .ok_or(PatchError::Truncated)?;
    let mut crc = [0; 3];
    for (slot, bytes) in crc.iter_mut().zip(patch[end..].as_chunks::<4>().0) {
        *slot = u32::from_le_bytes(*bytes);
    }
    check_crc(&patch[..patch.len() - 4], crc[2], HashSubject::Patch)?;
    Ok((
        Reader {
            bytes: &patch[..end],
            pos: 4,
        },
        crc,
    ))
}

fn relative(cursor: usize, encoded: u64) -> Result<usize, PatchError> {
    let magnitude = usize::try_from(encoded >> 1).map_err(|_| PatchError::OffsetOverflow)?;
    if encoded & 1 == 0 {
        cursor.checked_add(magnitude)
    } else {
        cursor.checked_sub(magnitude)
    }
    .ok_or(PatchError::OffsetOverflow)
}

fn bps(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
    let (mut reader, crc) = footer(patch)?;
    if reader.varint()? != base.len() as u64 {
        return Err(PatchError::SizeMismatch);
    }
    check_crc(base, crc[0], HashSubject::Base)?;
    let target_size = size(reader.varint()?)?;
    let metadata_size =
        usize::try_from(reader.varint()?).map_err(|_| PatchError::OffsetOverflow)?;
    reader.take(metadata_size)?;
    let mut output = Vec::new();
    grow(&mut output, target_size)?;
    let (mut pos, mut source_cursor, mut target_cursor) = (0usize, 0usize, 0usize);
    while !reader.done() {
        let action = reader.varint()?;
        let len = usize::try_from((action >> 2) + 1).map_err(|_| PatchError::OffsetOverflow)?;
        let end = pos
            .checked_add(len)
            .filter(|end| *end <= target_size)
            .ok_or(PatchError::InvalidData("BPS output range"))?;
        match action & 3 {
            0 => {
                let bytes = base
                    .get(pos..end)
                    .ok_or(PatchError::InvalidData("BPS source range"))?;
                output[pos..end].copy_from_slice(bytes);
            }
            1 => output[pos..end].copy_from_slice(reader.take(len)?),
            2 => {
                source_cursor = relative(source_cursor, reader.varint()?)?;
                let source_end = source_cursor
                    .checked_add(len)
                    .ok_or(PatchError::OffsetOverflow)?;
                let bytes = base
                    .get(source_cursor..source_end)
                    .ok_or(PatchError::InvalidData("BPS source copy range"))?;
                output[pos..end].copy_from_slice(bytes);
                source_cursor = source_end;
            }
            3 => {
                target_cursor = relative(target_cursor, reader.varint()?)?;
                if target_cursor >= pos {
                    return Err(PatchError::InvalidData("BPS target copy precedes output"));
                }
                for dest in pos..end {
                    output[dest] = output[target_cursor];
                    target_cursor += 1;
                }
            }
            _ => unreachable!(),
        }
        pos = end;
    }
    if pos != target_size {
        return Err(PatchError::InvalidData("BPS incomplete output"));
    }
    check_crc(&output, crc[1], HashSubject::Result)?;
    Ok(output)
}

fn ups(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
    let (mut reader, crc) = footer(patch)?;
    let source_size = reader.varint()?;
    let target_size = reader.varint()?;
    let base_crc = crc32fast::hash(base);
    let (output_size, result_crc) = if base.len() as u64 == source_size && base_crc == crc[0] {
        (target_size, crc[1])
    } else if base.len() as u64 == target_size && base_crc == crc[1] {
        (source_size, crc[0])
    } else if base.len() as u64 != source_size && base.len() as u64 != target_size {
        return Err(PatchError::SizeMismatch);
    } else {
        return Err(PatchError::CrcMismatch(HashSubject::Base));
    };
    let output_size = size(output_size)?;
    let extent = source_size.max(target_size);
    let mut output = Vec::new();
    grow(&mut output, output_size)?;
    let common = base.len().min(output_size);
    output[..common].copy_from_slice(&base[..common]);
    let mut cursor = 0u64;
    while !reader.done() {
        cursor = cursor
            .checked_add(reader.varint()?)
            .ok_or(PatchError::OffsetOverflow)?;
        loop {
            let xor = reader.byte()?;
            if xor == 0 {
                if cursor > extent {
                    return Err(PatchError::InvalidData("UPS terminator range"));
                }
                cursor = cursor.checked_add(1).ok_or(PatchError::OffsetOverflow)?;
                break;
            }
            if cursor >= extent {
                return Err(PatchError::InvalidData("UPS XOR range"));
            }
            if cursor < output_size as u64 {
                output[usize::try_from(cursor).map_err(|_| PatchError::OffsetOverflow)?] ^= xor;
            }
            cursor = cursor.checked_add(1).ok_or(PatchError::OffsetOverflow)?;
        }
    }
    check_crc(&output, result_crc, HashSubject::Result)?;
    Ok(output)
}
