// SPDX-License-Identifier: MPL-2.0
//! In-memory patch formats — IPS, BPS, UPS and VCDIFF host-side byte
//! transforms. VCDIFF, the format of `.xdelta` files, is in `patch/vcdiff.rs`.
//!
//! # Used in
//!
//! Host-side content loading in `top-content`. This is not hardware
//! behaviour. It is derived exclusively from public format descriptions;
//! no emulator or patcher implementation source was consulted. Confidence
//! for the format facts is `single-source` (published format descriptions
//! \[1]\[2]\[3]). No file I/O or content-specific exceptions are part of
//! this module.
//!
//! # Overview
//!
//! `detect` recognizes magic; `apply` checks the requested magic and the
//! embedded checksums; `apply_reporting` also says whether there were any.
//! `apply_verified` checks patch, base and result SHA-1
//! (`[u8; 20]`) before returning bytes; `apply_verified_sha256` checks base
//! SHA-256 and optional patch/result SHA-256 (`[u8; 32]`). All outputs are
//! limited to 64 MiB ([`MAX_OUTPUT_BYTES`]). Checked arithmetic, bounded
//! reads, fallible reservation and copy-range checks reject malformed input.
//! See [`apply`], [`apply_verified`] and [`apply_verified_sha256`].
//!
//! # Register / port map
//!
//! ```text
//! IPS   PATCH, then records, then EOF [optional 3-byte size]
//!       record: 3-byte BE address, 2-byte BE length, literal bytes
//!       length 0: 2-byte BE repeat count, 1 repeated byte
//! BPS   BPS1, source size, target size, metadata length, metadata,
//!       actions, 3 little-endian CRC32 (source, target, patch)
//!       varint: 7 payload bits/byte, high bit marks the last byte
//!       action: low 2 bits type, remaining bits + 1 = length
//! UPS   UPS1, input size, output size (BPS varint), blocks, footer
//!       block: relative skip, XOR bytes through a zero terminator
//!       footer: 3 little-endian CRC32 (input, output, patch)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **IPS** \[1]. `PATCH` introduces records; `EOF` ends them. Integers
//!    are big endian. Each record has a three-byte address and two-byte
//!    length followed by that many literal bytes. Length zero instead
//!    introduces a two-byte repeat count and one repeated byte. Records
//!    apply in file order. An optional three-byte size after EOF removes
//!    bytes beyond that size. There are no embedded integrity checks.
//!    Project policy: writes past the current end zero-fill gaps; an
//!    optional size larger than the current result also zero-extends it.
//!    Reject any other trailer length. The reserved address spelling
//!    `EOF` cannot introduce a record. See `ips`.
//! 2. **BPS** \[2]. `BPS1`, source size, target size, metadata length and
//!    metadata precede actions. Integers use seven payload bits per byte,
//!    high bit marking the last byte; each continuation adds the next
//!    place value before decoding further digits. An action's low two
//!    bits select `SourceRead`, `TargetRead`, `SourceCopy` or `TargetCopy`; its
//!    remaining bits plus one give the length. `SourceRead` uses the current
//!    output position; `TargetRead` consumes patch literals. Copy actions
//!    move their own initially-zero cursor by a signed relative offset
//!    (low bit is sign, remaining bits magnitude), then advance it while
//!    copying. `TargetCopy` reads already-emitted bytes, including overlap.
//!    Metadata is skipped without interpretation. Three little-endian
//!    CRC32 values cover source, target and patch; the patch CRC excludes
//!    only its own four bytes. Actions must produce exactly the target
//!    size and consume exactly the action region. See `bps` and
//!    `Reader::varint`.
//! 3. **UPS** \[3]. `UPS1` precedes input and output sizes using the same
//!    integer encoding as BPS. Blocks contain a relative skip followed by
//!    XOR bytes through a zero terminator. The terminator also advances
//!    the cursor by one unchanged byte. Missing bytes past either file's
//!    end are zero. The footer has little-endian input, output and patch
//!    CRC32 values, with the patch CRC excluding itself. The format is
//!    bidirectional: match the supplied base against either endpoint's
//!    size and CRC, then transform to the other endpoint. Runs may cover
//!    the longer endpoint even when shrinking; bytes outside the selected
//!    output are discarded. See `ups`.
//! 4. **Host API policy.** [`detect`] recognizes magic from the complete
//!    signature; [`apply`] checks the requested magic and embedded
//!    checksums. [`apply_verified`] checks patch and base SHA-1 before
//!    applying, then the result SHA-1 before returning bytes. Digests are
//!    binary `[u8; 20]` values. All outputs are limited to 64 MiB.
//!    Checked arithmetic, bounded reads, fallible reservation and
//!    copy-range checks reject malformed input.
//! 5. **The image that patches change.** [`base_image`] alone decides it, so
//!    the hacks library and ROM overlays (ADR-0043 §2.3) name a game by the
//!    same SHA-1.
//!
//! # Known unknowns
//!
//! - None recorded; every format fact above is `single-source` \[1]\[2]\[3].
//!
//! # References
//!
//! 1. [IPS format, SnesLab](https://www.sneslab.net/wiki/IPS_file_format).
//! 2. byuu, [BPS description, archived copy](https://github.com/btimofeev/UniPatcher/wiki/BPS-%28old-doc%29).
//! 3. byuu, [UPS specification, 2008-04-18, archived copy](https://github.com/btimofeev/UniPatcher/wiki/UPS).

use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::{fmt, sync::Arc};

use crate::{Family, pce};

mod vcdiff;

/// Maximum size of a returned patched image.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Supported patch signatures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatchFormat {
    Ips,
    Bps,
    Ups,
    /// The format of `.xdelta` files.
    Vcdiff,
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
    /// A valid patch that needs something this module does not have.
    Unsupported(&'static str),
    OffsetOverflow,
    OutputTooLarge,
    AllocationFailed,
    SizeMismatch,
    CrcMismatch(HashSubject),
    Adler32Mismatch(HashSubject),
    Sha1Mismatch(HashSubject),
    Sha256Mismatch(HashSubject),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat => f.write_str("The patch format is unsupported."),
            Self::WrongMagic => f.write_str("The patch does not match its listed format."),
            Self::Truncated => f.write_str("The patch is incomplete."),
            Self::InvalidData(reason) => write!(f, "The patch contains invalid data ({reason})."),
            Self::Unsupported(what) => {
                write!(f, "The patch uses {what}, which is not supported.")
            }
            Self::OffsetOverflow => f.write_str("The patch refers to an invalid offset."),
            Self::OutputTooLarge => f.write_str("The patched ROM exceeds the supported size."),
            Self::AllocationFailed => {
                f.write_str("There is not enough memory to apply this patch.")
            }
            Self::SizeMismatch => f.write_str("The ROM size does not match the patch."),
            Self::CrcMismatch(subject)
            | Self::Adler32Mismatch(subject)
            | Self::Sha1Mismatch(subject)
            | Self::Sha256Mismatch(subject) => {
                let name = match subject {
                    HashSubject::Patch => "patch",
                    HashSubject::Base => "base ROM",
                    HashSubject::Result => "patched ROM",
                };
                let algorithm = match self {
                    Self::CrcMismatch(_) => "CRC32",
                    Self::Adler32Mismatch(_) => "Adler-32",
                    Self::Sha1Mismatch(_) => "SHA-1",
                    Self::Sha256Mismatch(_) => "SHA-256",
                    _ => unreachable!(),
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
    } else if patch.starts_with(&vcdiff::MAGIC) {
        Some(PatchFormat::Vcdiff)
    } else {
        None
    }
}

/// Apply a patch without modifying either input.
///
/// # Errors
/// Rejects malformed data, invalid embedded checksums, and oversized outputs.
pub fn apply(format: PatchFormat, base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
    apply_reporting(format, base, patch).map(|applied| applied.bytes)
}

/// The result of a patch, and whether the patch could tell a wrong base.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Applied {
    pub bytes: Vec<u8>,
    /// The patch held a checksum of its base or of all of its result, and it
    /// matched. Never true for IPS.
    pub checked: bool,
}

/// [`apply`], and say whether the patch had a checksum to compare.
///
/// # Errors
/// The errors of [`apply`].
pub fn apply_reporting(
    format: PatchFormat,
    base: &[u8],
    patch: &[u8],
) -> Result<Applied, PatchError> {
    if detect(patch) != Some(format) {
        return Err(PatchError::WrongMagic);
    }
    let (bytes, checked) = match format {
        PatchFormat::Ips => (ips(base, patch)?, false),
        PatchFormat::Bps => (bps(base, patch)?, true),
        PatchFormat::Ups => (ups(base, patch)?, true),
        PatchFormat::Vcdiff => vcdiff::vcdiff(base, patch)?,
    };
    Ok(Applied { bytes, checked })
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

/// Detect and apply a patch only when the base SHA-256 (and optional patch
/// and result SHA-256 digests) match.
///
/// # Errors
/// Returns [`PatchError::Sha256Mismatch`] before returning any result; also
/// propagates format, malformed-data, allocation and output-limit errors.
pub fn apply_verified_sha256(
    base: &[u8],
    patch: &[u8],
    expected_patch_sha256: Option<[u8; 32]>,
    expected_base_sha256: [u8; 32],
    expected_result_sha256: Option<[u8; 32]>,
) -> Result<Vec<u8>, PatchError> {
    if let Some(expected) = expected_patch_sha256 {
        check_sha256(patch, expected, HashSubject::Patch)?;
    }
    check_sha256(base, expected_base_sha256, HashSubject::Base)?;
    let result = apply(detect(patch).ok_or(PatchError::UnknownFormat)?, base, patch)?;
    if let Some(expected) = expected_result_sha256 {
        check_sha256(&result, expected, HashSubject::Result)?;
    }
    Ok(result)
}

/// The unpatched image of a cartridge, as patches change it and as its SHA-1
/// names it.
#[derive(Clone, Debug)]
pub struct BaseImage {
    pub bytes: Arc<Vec<u8>>,
    /// How a PC Engine card made from `bytes` has to start.
    pub card: Option<pce::Options>,
}

/// Get the image that patches change from a file's bytes, after extraction
/// from an archive. Those bytes are the image, except for a PC Engine card:
/// its image is without the copier header and in CPU order, and the mapper is
/// read from the unpatched card, so that a patched copy keeps it.
///
/// # Errors
/// Returns why a PC Engine card cannot be prepared.
pub fn base_image(
    bytes: Arc<Vec<u8>>,
    family: Family,
    card: pce::Options,
) -> Result<BaseImage, pce::HuCardError> {
    if !family.is_pc_engine() {
        return Ok(BaseImage { bytes, card: None });
    }
    let prepared = pce::prepare_hucard(&bytes, card, &[])?;
    let card = pce::Options {
        encoding: Some(pce::Encoding::CpuOrder),
        mapper: prepared.mapper().into(),
    };
    Ok(BaseImage {
        bytes: Arc::new(prepared.rom),
        card: Some(card),
    })
}

fn check_sha1(bytes: &[u8], expected: [u8; 20], subject: HashSubject) -> Result<(), PatchError> {
    if <[u8; 20]>::from(Sha1::digest(bytes)) != expected {
        return Err(PatchError::Sha1Mismatch(subject));
    }
    Ok(())
}

fn check_sha256(bytes: &[u8], expected: [u8; 32], subject: HashSubject) -> Result<(), PatchError> {
    if <[u8; 32]>::from(Sha256::digest(bytes)) != expected {
        return Err(PatchError::Sha256Mismatch(subject));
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

/// Lengthen with zeros, up to the limit. A patch may do this for each of
/// millions of records, so memory grows in steps: with an exact size each time,
/// the copies of the output would take time quadratic in its size.
pub(crate) fn grow(output: &mut Vec<u8>, len: usize) -> Result<(), PatchError> {
    size(len as u64)?;
    if len > output.len() {
        if len > output.capacity() {
            let capacity = output
                .capacity()
                .saturating_mul(2)
                .clamp(len, MAX_OUTPUT_BYTES);
            output
                .try_reserve_exact(capacity - output.len())
                .map_err(|_| PatchError::AllocationFailed)?;
        }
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

    /// Seven payload bits per byte, high bit marking the last byte; each
    /// continuation adds the next place value before further digits (BPS
    /// and UPS \[2]\[3], `single-source`).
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

/// IPS \[1]: records apply in file order; writes past the end zero-fill
/// gaps, and an optional size larger than the result zero-extends it.
/// Any other trailer length is rejected, and `EOF` cannot open a record.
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

/// BPS \[2]: `SourceRead` at the output position, `TargetRead` literals,
/// SourceCopy/TargetCopy through their own signed-relative cursors (the
/// target cursor must precede the output position, so overlap reads
/// already-emitted bytes). Metadata is skipped uninterpreted; actions
/// must produce exactly the target size.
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

/// UPS \[3]: bidirectional. The base is matched against either endpoint
/// by size and CRC, then transformed to the other. The zero terminator
/// also advances the cursor by one unchanged byte; bytes past either
/// file's end read as zero, and bytes outside the selected output are
/// discarded even when a run covers the longer endpoint.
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

#[cfg(test)]
mod tests {
    use super::{MAX_OUTPUT_BYTES, PatchError, grow};

    #[test]
    fn many_small_steps_move_the_output_only_a_few_times() {
        let mut output = Vec::new();
        grow(&mut output, 1000).unwrap();
        assert!(output.capacity() < 2000, "the first size is exact");
        let mut moves = 0;
        for len in 1001..100_000 {
            let before = output.capacity();
            grow(&mut output, len).unwrap();
            assert_eq!(output.len(), len);
            moves += usize::from(output.capacity() != before);
        }
        assert!(moves < 20, "{moves} moves");
    }

    #[test]
    fn the_output_stops_at_the_limit() {
        let mut output = Vec::new();
        assert_eq!(
            grow(&mut output, MAX_OUTPUT_BYTES + 1),
            Err(PatchError::OutputTooLarge)
        );
        assert_eq!(output.capacity(), 0);
        grow(&mut output, MAX_OUTPUT_BYTES - 1).unwrap();
        grow(&mut output, MAX_OUTPUT_BYTES).unwrap();
        assert!(output.capacity() < MAX_OUTPUT_BYTES + MAX_OUTPUT_BYTES / 2);
    }
}
