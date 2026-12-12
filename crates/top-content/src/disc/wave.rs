// SPDX-License-Identifier: MPL-2.0
//! WAVE reader. 16-bit 44100 Hz PCM stays a byte copy. Other allowed PCM is
//! normalized by `pcm-triangle-v1` during the hashed read. A native `fLaC`
//! stream declared as WAVE is handed to the FLAC decoder.
//!
//! The RIFF size is the container. Chunks, including an odd-size pad byte,
//! must lie inside it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::error::{DiscError, ErrorKind};
use super::normalize::{self, OUTPUT_RATE, SampleKind};

const MIN_RATE: u32 = 8_000;
const MAX_RATE: u32 = 192_000;
const PCM_GUID: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];
const FLOAT_GUID: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WaveMeta {
    pub channels: u16,
    pub rate: u32,
    pub data_offset: u64,
    /// Source sample frames `N`.
    pub pairs: u64,
    /// Normalized CD frames `F`.
    pub frames: u32,
    pub block_align: u16,
    pub kind: SampleKind,
    pub container_bits: u16,
    pub valid_bits: u16,
    /// Normalized pairs `M`.
    pub output_pairs: u64,
}

impl WaveMeta {
    /// 16-bit signed 44100 Hz. `expand_pcm` copies these bytes.
    pub(crate) fn is_identity(self) -> bool {
        self.rate == OUTPUT_RATE
            && self.kind == SampleKind::Signed
            && self.container_bits == 16
            && self.valid_bits == 16
            && matches!(self.channels, 1 | 2)
    }

    /// Probed format label. It stays outside the canonical hash.
    #[must_use]
    pub(crate) fn probed(self) -> String {
        let family = match self.kind {
            SampleKind::Float32 | SampleKind::Float64 => "float",
            SampleKind::Unsigned8 | SampleKind::Signed => "pcm",
        };
        format!("WAVE {family} {} Hz {} ch", self.rate, self.channels)
    }
}

/// PCM placement, or a FLAC stream that was declared as WAVE.
pub(crate) enum WaveBody {
    Pcm(WaveMeta),
    NativeFlac,
}

/// A forward reader. `skip` may seek or may hash, depending on the pass.
pub(crate) trait ChunkSource {
    fn position(&self) -> u64;
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), DiscError>;
    fn skip(&mut self, count: u64) -> Result<(), DiscError>;
}

/// Validate the container and return PCM placement. Does not read the PCM.
pub(crate) fn survey(file: &mut File, path: &Path, file_len: u64) -> Result<WaveBody, DiscError> {
    if native_flac(file, path, file_len)? {
        return Ok(WaveBody::NativeFlac);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_at(path, &error))?;
    let mut source = Seeking {
        file,
        path,
        pos: 0,
        limit: file_len,
    };
    walk(&mut source, path, file_len, |_, _| Ok(())).map(WaveBody::Pcm)
}

fn native_flac(file: &mut File, path: &Path, file_len: u64) -> Result<bool, DiscError> {
    if file_len < 4 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_at(path, &error))?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).map_err(|error| {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
            truncated(path, "WAVE header is truncated")
        } else {
            io_at(path, &error)
        }
    })?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| io_at(path, &error))?;
    Ok(&magic == b"fLaC")
}

/// Walk the whole container. `on_pcm` is called with the source at the first
/// byte of the data chunk and may read up to that chunk's declared size.
/// The same walker then skips any unread body and the pad byte and checks
/// every following chunk.
pub(crate) fn consume<S, F>(
    source: &mut S,
    path: &Path,
    file_len: u64,
    on_pcm: F,
) -> Result<WaveMeta, DiscError>
where
    S: ChunkSource,
    F: FnOnce(&mut S, &WaveMeta) -> Result<(), DiscError>,
{
    walk(source, path, file_len, on_pcm)
}

pub(crate) fn expand_pcm(encoded: &[u8], channels: u16, raw: &mut [u8; 2352]) {
    raw.fill(0);
    if channels == 2 {
        let count = encoded.len().min(raw.len());
        raw[..count].copy_from_slice(&encoded[..count]);
        return;
    }
    let mut out = 0usize;
    let (samples, _) = encoded.as_chunks::<2>();
    for sample in samples {
        if out + 4 > raw.len() {
            break;
        }
        raw[out..out + 2].copy_from_slice(sample);
        raw[out + 2..out + 4].copy_from_slice(sample);
        out += 4;
    }
}

struct Seeking<'a> {
    file: &'a mut File,
    path: &'a Path,
    pos: u64,
    limit: u64,
}

impl ChunkSource for Seeking<'_> {
    fn position(&self) -> u64 {
        self.pos
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), DiscError> {
        let need = u64::try_from(buf.len()).map_err(|_| overflow(self.path))?;
        let next = self
            .pos
            .checked_add(need)
            .ok_or_else(|| overflow(self.path))?;
        if next > self.limit {
            return Err(truncated(self.path, "WAVE header is truncated"));
        }
        self.file.read_exact(buf).map_err(|error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                truncated(self.path, "WAVE header is truncated")
            } else {
                io_at(self.path, &error)
            }
        })?;
        self.pos = next;
        Ok(())
    }

    fn skip(&mut self, count: u64) -> Result<(), DiscError> {
        let next = self
            .pos
            .checked_add(count)
            .ok_or_else(|| overflow(self.path))?;
        if next > self.limit {
            return Err(truncated(self.path, "chunk extends past the file"));
        }
        self.file
            .seek(SeekFrom::Start(next))
            .map_err(|error| io_at(self.path, &error))?;
        self.pos = next;
        Ok(())
    }
}

fn walk<S, F>(source: &mut S, path: &Path, file_len: u64, on_pcm: F) -> Result<WaveMeta, DiscError>
where
    S: ChunkSource,
    F: FnOnce(&mut S, &WaveMeta) -> Result<(), DiscError>,
{
    let container_end = read_container(source, path, file_len)?;
    let mut on_pcm = Some(on_pcm);
    let mut format = None;
    let mut data = None;
    while source.position().saturating_add(8) <= container_end {
        let mut chunk = [0u8; 8];
        source.read_exact(&mut chunk)?;
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        let body = source.position();
        let end = body.checked_add(size).ok_or_else(|| overflow(path))?;
        let padded = size + (size & 1);
        let next = body.checked_add(padded).ok_or_else(|| overflow(path))?;
        if end > container_end {
            return Err(truncated(path, "chunk extends past the RIFF container"));
        }
        if next > container_end {
            return Err(truncated(
                path,
                "chunk padding extends past the RIFF container",
            ));
        }
        if &chunk[0..4] == b"fmt " {
            if data.is_some() {
                return Err(corrupt(path, "fmt chunk follows data"));
            }
            if format.is_some() {
                return Err(corrupt(path, "WAVE has more than one fmt chunk"));
            }
            format = Some(read_fmt(source, path, size)?);
        } else if &chunk[0..4] == b"data" {
            if data.is_some() {
                return Err(corrupt(path, "WAVE has more than one data chunk"));
            }
            let Some(parsed) = format else {
                return Err(corrupt(path, "data chunk appears before fmt"));
            };
            let meta = accept(path, parsed, body, size)?;
            // One call. Survey reads nothing; the hashed pass reads the PCM.
            // Either way the pad is `size`'s odd byte, not a count of pairs.
            let Some(read_pcm) = on_pcm.take() else {
                return Err(corrupt(path, "WAVE has more than one data chunk"));
            };
            read_pcm(source, &meta)?;
            let read = source
                .position()
                .checked_sub(body)
                .ok_or_else(|| overflow(path))?;
            if read > size {
                return Err(corrupt(path, "PCM read past the data chunk"));
            }
            source.skip(padded - read)?;
            data = Some(meta);
        } else {
            source.skip(padded)?;
        }
    }
    if source.position() < container_end {
        return Err(truncated(path, "truncated chunk header"));
    }
    if source.position() > container_end {
        return Err(corrupt(path, "chunk walked past the RIFF container"));
    }
    if file_len > container_end {
        return Err(corrupt(path, "data outside the RIFF container"));
    }
    data.ok_or_else(|| truncated(path, "WAVE is missing data"))
}

fn read_container(
    source: &mut impl ChunkSource,
    path: &Path,
    file_len: u64,
) -> Result<u64, DiscError> {
    if file_len < 4 {
        return Err(truncated(path, "WAVE header is truncated"));
    }
    let mut magic = [0u8; 4];
    source.read_exact(&mut magic)?;
    if &magic == b"fLaC" {
        return Err(corrupt(path, "native FLAC marker inside a RIFF walk"));
    }
    if file_len < 12 {
        return Err(truncated(path, "WAVE header is truncated"));
    }
    let mut rest = [0u8; 8];
    source.read_exact(&mut rest)?;
    if &magic != b"RIFF" || &rest[4..8] != b"WAVE" {
        return Err(DiscError::new(
            ErrorKind::DeclarationMismatch,
            format!(
                "{}: WAVE declaration does not match the member",
                path.display()
            ),
        ));
    }
    let riff_size = u64::from(u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]));
    let container_end = riff_size.checked_add(8).ok_or_else(|| overflow(path))?;
    if container_end > file_len {
        return Err(truncated(path, "RIFF size extends past the file"));
    }
    if container_end < 12 {
        return Err(truncated(path, "RIFF size leaves no WAVE form"));
    }
    Ok(container_end)
}

fn read_fmt(source: &mut impl ChunkSource, path: &Path, size: u64) -> Result<Format, DiscError> {
    if size < 16 {
        return Err(corrupt(path, "fmt chunk is shorter than 16 bytes"));
    }
    let mut head = [0u8; 16];
    source.read_exact(&mut head)?;
    let mut format = Format::from_head(&head);
    let mut taken = 16u64;
    if format.tag == 0xFFFE {
        if size < 40 {
            return Err(corrupt(path, "extensible fmt is shorter than 40 bytes"));
        }
        let mut extra = [0u8; 24];
        source.read_exact(&mut extra)?;
        taken = 40;
        format.cb_size = u16::from_le_bytes([extra[0], extra[1]]);
        format.valid_bits = u16::from_le_bytes([extra[2], extra[3]]);
        format.channel_mask = u32::from_le_bytes([extra[4], extra[5], extra[6], extra[7]]);
        format.guid = extra[8..24].try_into().unwrap_or([0; 16]);
        format.extensible = true;
        if u64::from(format.cb_size) + 18 > size {
            return Err(corrupt(path, "extensible cbSize exceeds fmt chunk"));
        }
        if format.cb_size < 22 {
            return Err(corrupt(path, "extensible cbSize is shorter than 22"));
        }
    }
    let rest = size - taken;
    let pad = size & 1;
    source.skip(rest.saturating_add(pad))?;
    Ok(format)
}

#[derive(Clone, Copy)]
struct Format {
    tag: u16,
    channels: u16,
    rate: u32,
    byte_rate: u32,
    block_align: u16,
    bits: u16,
    valid_bits: u16,
    channel_mask: u32,
    cb_size: u16,
    guid: [u8; 16],
    extensible: bool,
}

impl Format {
    fn from_head(bytes: &[u8; 16]) -> Self {
        Self {
            tag: u16::from_le_bytes([bytes[0], bytes[1]]),
            channels: u16::from_le_bytes([bytes[2], bytes[3]]),
            rate: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            byte_rate: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            block_align: u16::from_le_bytes([bytes[12], bytes[13]]),
            bits: u16::from_le_bytes([bytes[14], bytes[15]]),
            valid_bits: 0,
            channel_mask: 0,
            cb_size: 0,
            guid: [0; 16],
            extensible: false,
        }
    }
}

fn accept(
    path: &Path,
    format: Format,
    data_offset: u64,
    data_len: u64,
) -> Result<WaveMeta, DiscError> {
    if !matches!(format.channels, 1 | 2) {
        return Err(unsupported_wave(path, &format, "channel count"));
    }
    if !(MIN_RATE..=MAX_RATE).contains(&format.rate) {
        return Err(unsupported_wave(path, &format, "sample rate"));
    }
    accept_mask(path, &format)?;
    let (kind, valid_bits) = sample_kind(path, &format)?;
    let width = bytes_per_sample(path, format.bits)?;
    let align = format
        .channels
        .checked_mul(width)
        .ok_or_else(|| overflow(path))?;
    if format.block_align != align {
        return Err(corrupt(path, "block align does not match the sample width"));
    }
    let expect_rate = u32::from(format.block_align)
        .checked_mul(format.rate)
        .ok_or_else(|| overflow(path))?;
    if format.byte_rate != expect_rate {
        return Err(corrupt(path, "byte rate does not match the fmt fields"));
    }
    if !data_len.is_multiple_of(u64::from(format.block_align)) {
        return Err(corrupt(path, "data chunk is not a whole number of samples"));
    }
    let pairs = data_len / u64::from(format.block_align);
    if pairs == 0 {
        return Err(DiscError::new(
            ErrorKind::InvalidSamples,
            format!("{}: WAVE data chunk has no samples", path.display()),
        ));
    }
    let output_pairs = normalize::resampled_pairs(pairs, format.rate)?;
    let frames = normalize::file_frames(output_pairs).map_err(|_| overflow(path))?;
    Ok(WaveMeta {
        channels: format.channels,
        rate: format.rate,
        data_offset,
        pairs,
        frames,
        block_align: format.block_align,
        kind,
        container_bits: format.bits,
        valid_bits,
        output_pairs,
    })
}

fn bytes_per_sample(path: &Path, bits: u16) -> Result<u16, DiscError> {
    if bits == 0 || !bits.is_multiple_of(8) {
        return Err(corrupt(path, "sample width is not a whole number of bytes"));
    }
    Ok(bits / 8)
}

fn accept_mask(path: &Path, format: &Format) -> Result<(), DiscError> {
    if !format.extensible || format.channel_mask == 0 {
        return Ok(());
    }
    let ok = match format.channels {
        1 => matches!(format.channel_mask, 0x1 | 0x4),
        2 => format.channel_mask == 0x3,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(unsupported_wave(path, format, "channel mask"))
    }
}

fn sample_kind(path: &Path, format: &Format) -> Result<(SampleKind, u16), DiscError> {
    let pcm = if format.extensible {
        if format.guid == PCM_GUID {
            true
        } else if format.guid == FLOAT_GUID {
            false
        } else {
            return Err(unsupported_wave(path, format, "subformat"));
        }
    } else {
        match format.tag {
            1 => true,
            3 => false,
            _ => return Err(unsupported_wave(path, format, "format tag")),
        }
    };
    let declared = if format.extensible {
        format.valid_bits
    } else {
        format.bits
    };
    let valid = if declared == 0 { format.bits } else { declared };
    if valid == 0 || valid > format.bits {
        return Err(corrupt(path, "valid bits exceed the container"));
    }
    if pcm {
        integer_kind(path, format, valid)
    } else {
        float_kind(path, format, valid)
    }
}

fn integer_kind(path: &Path, format: &Format, valid: u16) -> Result<(SampleKind, u16), DiscError> {
    match format.bits {
        8 if valid == 8 => Ok((SampleKind::Unsigned8, 8)),
        16 | 24 | 32 => Ok((SampleKind::Signed, valid)),
        _ => Err(unsupported_wave(path, format, "bit depth")),
    }
}

fn float_kind(path: &Path, format: &Format, valid: u16) -> Result<(SampleKind, u16), DiscError> {
    if valid != format.bits {
        return Err(corrupt(path, "float valid bits must span the container"));
    }
    match format.bits {
        32 => Ok((SampleKind::Float32, 32)),
        64 => Ok((SampleKind::Float64, 64)),
        _ => Err(unsupported_wave(path, format, "float width")),
    }
}

fn unsupported_wave(path: &Path, format: &Format, what: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedFormat,
        format!(
            "{}: WAVE {} Hz {}-bit {} ch tag {} {what} is unsupported in this build",
            path.display(),
            format.rate,
            format.bits,
            format.channels,
            format.tag
        ),
    )
}

fn corrupt(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::DecodeCorrupt,
        format!("{}: {detail}", path.display()),
    )
}

fn truncated(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::DecodeTruncated,
        format!("{}: {detail}", path.display()),
    )
}

fn overflow(path: &Path) -> DiscError {
    DiscError::new(
        ErrorKind::ArithmeticOverflow,
        format!("{}: WAVE size overflowed", path.display()),
    )
}

fn io_at(path: &Path, error: &std::io::Error) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{}: read WAVE: {error}", path.display()),
    )
}
