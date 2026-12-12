// SPDX-License-Identifier: MPL-2.0
//! Cartridge payload normalization and metadata. See cartridge.md, ROM header
//! and File normalization. Probes use a virtual small-image mirror.

use alloc::vec::Vec;

const BLOCK: usize = 0x4000;
const PREFIX: usize = 0x200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Auto,
    Raw,
    Swapped,
    CopierRaw,
    CopierSwapped,
    Smd,
    BareSmd,
    Mdx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    Container,
    PartChain,
    Allocation,
}

#[derive(Debug)]
pub struct Image {
    bytes: Vec<u8>,
    format: Format,
}

impl Image {
    /// Adopts bytes already in the cartridge's native bus order.
    #[must_use]
    pub fn from_raw(bytes: alloc::boxed::Box<[u8]>) -> Self {
        Self {
            bytes: bytes.into_vec(),
            format: Format::Raw,
        }
    }

    /// Decodes one payload. Select `Mdx` explicitly for legacy MDX.
    ///
    /// # Errors
    /// An identified malformed container, incomplete split image or failed allocation.
    pub fn load(bytes: &[u8], format: Format) -> Result<Self, ImageError> {
        let format = if format == Format::Auto {
            detect(bytes, bytes.len() as u64)
        } else {
            format
        };
        let mut out = Vec::new();
        decode(bytes, format, false, &mut out)?;
        Ok(Self { bytes: out, format })
    }

    /// Decodes a complete, ordered SMD chain.
    ///
    /// # Errors
    /// A malformed part, inconsistent continuation flags or failed allocation.
    pub fn split_smd(parts: &[&[u8]]) -> Result<Self, ImageError> {
        if parts.is_empty() {
            return Err(ImageError::PartChain);
        }
        let mut out = Vec::new();
        for (index, part) in parts.iter().enumerate() {
            if part.get(8..11) != Some(&[0xaa, 0xbb, 6]) {
                return Err(ImageError::PartChain);
            }
            decode(part, Format::Smd, index + 1 < parts.len(), &mut out)?;
        }
        Ok(Self {
            bytes: out,
            format: Format::Smd,
        })
    }

    /// The 16-byte system name at `$100` of the payload that
    /// [`Self::load`] with [`Format::Auto`] decodes a file to, read from
    /// `bytes`, a prefix of the file, and `len`, the whole file's length,
    /// without decoding the rest. The container and byte order are
    /// detected by the loader's own rules, which need the length for the
    /// copier prefix. The prefix must be the whole file or at least its
    /// first `$400` bytes, and an SMD image needs its first `$4200`.
    /// `None` when the prefix is too short.
    #[must_use]
    pub fn system_name(bytes: &[u8], len: u64) -> Option<[u8; 16]> {
        let format = detect(bytes, len);
        let byte = |offset: usize| -> Option<u8> {
            match format {
                Format::Swapped => bytes.get(offset ^ 1),
                Format::CopierRaw => bytes.get(PREFIX + offset),
                Format::CopierSwapped => bytes.get(PREFIX + (offset ^ 1)),
                Format::Smd | Format::BareSmd => {
                    let base = if format == Format::Smd { PREFIX } else { 0 };
                    let block = base + offset / BLOCK * BLOCK;
                    let within = offset % BLOCK;
                    // Decoded even bytes come from a block's second half.
                    let half = if within % 2 == 0 { BLOCK / 2 } else { 0 };
                    bytes.get(block + half + within / 2)
                }
                Format::Auto | Format::Raw | Format::Mdx => bytes.get(offset),
            }
            .copied()
        };
        let mut name = [0; 16];
        for (i, out) in name.iter_mut().enumerate() {
            *out = byte(0x100 + i)?;
        }
        Some(name)
    }

    /// Reads the normalized header and checks the container from the whole
    /// file or its first [`HEADER_PREFIX`] bytes and total length.
    ///
    /// # Errors
    /// The container is malformed or is one part of a split image.
    pub fn header_from_prefix(prefix: &[u8], len: u64) -> Result<Option<[u8; 0x200]>, ImageError> {
        let format = detect(prefix, len);
        if matches!(format, Format::Smd | Format::BareSmd) {
            let start = if format == Format::Smd {
                PREFIX as u64
            } else {
                0
            };
            let payload = len.checked_sub(start).ok_or(ImageError::Container)?;
            validate_smd(prefix, format, payload, false)?;
        }
        Ok(read_header(prefix, format))
    }

    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    #[must_use]
    pub fn header(&self) -> Option<Header<'_>> {
        Some(Header {
            bytes: self.bytes.first_chunk()?,
        })
    }

    /// Sums complete big-endian words. An unmatched trailer is preserved.
    #[must_use]
    pub fn checksum(&self) -> u16 {
        self.bytes
            .get(0x200..)
            .unwrap_or_default()
            .chunks_exact(2)
            .fold(0, |sum, word| {
                sum.wrapping_add(u16::from_be_bytes([word[0], word[1]]))
            })
    }
}

/// Territories declared by a header, as the bits of the later hexadecimal
/// convention: 1 Japan NTSC, 2 domestic PAL, 4 export NTSC, 8 export PAL
/// (cartridge.md, ROM header, S1).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Territories(u8);

impl Territories {
    pub const JAPAN: Self = Self(1);
    pub const DOMESTIC_PAL: Self = Self(2);
    pub const EXPORT_NTSC: Self = Self(4);
    pub const EXPORT_PAL: Self = Self(8);

    /// Reads the field in either convention. Spaces and NULs pad it.
    ///
    /// - Letters, the earlier convention of the spec's `JUE` example:
    ///   `J` Japan, `U` export NTSC, `E` export PAL, in any order.
    /// - One hexadecimal digit, the later bitfield.
    ///
    /// `E` alone fits both: Europe as a letter, and as a digit `1110` in
    /// binary, domestic PAL, export NTSC and export PAL. The letter wins. That choice is ours: the spec gives both
    /// conventions and no rule between them. Anything else, or no
    /// territory at all, is `None`.
    #[must_use]
    pub fn parse(field: &[u8]) -> Option<Self> {
        let text = field
            .iter()
            .map(u8::to_ascii_uppercase)
            .filter(|byte| !matches!(byte, b' ' | 0));
        let mut bits = 0;
        let mut letters = true;
        let mut count = 0;
        let mut digit = None;
        for byte in text {
            count += 1;
            let letter = [
                (b'J', Self::JAPAN),
                (b'U', Self::EXPORT_NTSC),
                (b'E', Self::EXPORT_PAL),
            ]
            .into_iter()
            .find(|(code, _)| *code == byte);
            if let Some((_, territory)) = letter {
                bits |= territory.0;
            } else {
                letters = false;
            }
            digit = char::from(byte).to_digit(16);
        }
        let bits = if letters {
            bits
        } else if count == 1 {
            u8::try_from(digit?).ok()?
        } else {
            return None;
        };
        (bits != 0).then_some(Self(bits))
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Short names in bit order, for a list: Japan, Asia, USA, Europe.
    /// Domestic PAL is the PAL machines sold under the Japanese model,
    /// in Asia; export NTSC is the Americas, named by its main market.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        [
            (Self::JAPAN, "Japan"),
            (Self::DOMESTIC_PAL, "Asia"),
            (Self::EXPORT_NTSC, "USA"),
            (Self::EXPORT_PAL, "Europe"),
        ]
        .into_iter()
        .filter(move |(bit, _)| self.contains(*bit))
        .map(|(_, name)| name)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Header<'a> {
    bytes: &'a [u8; 0x200],
}

impl<'a> Header<'a> {
    /// A header read on its own, as [`header_from_prefix`] returns it.
    #[must_use]
    pub const fn new(bytes: &'a [u8; 0x200]) -> Self {
        Self { bytes }
    }
    #[must_use]
    pub fn bytes(self) -> &'a [u8; 0x200] {
        self.bytes
    }
    #[must_use]
    pub fn system(self) -> &'a [u8] {
        &self.bytes[0x100..0x110]
    }
    #[must_use]
    pub fn product(self) -> &'a [u8] {
        &self.bytes[0x183..0x18b]
    }
    #[must_use]
    pub fn stored_checksum(self) -> u16 {
        u16::from_be_bytes([self.bytes[0x18e], self.bytes[0x18f]])
    }
    /// The territory field, `$1F0–$1FF` (cartridge.md, ROM header, S1).
    #[must_use]
    pub fn territory(self) -> &'a [u8] {
        &self.bytes[0x1f0..0x200]
    }
    /// The territories the territory field declares, for display. The
    /// board never reads this field, and a console's territory is its
    /// configured hardware (cartridge.md, loader correction 5).
    #[must_use]
    pub fn territories(self) -> Option<Territories> {
        Territories::parse(self.territory())
    }
    #[must_use]
    pub fn rom_range(self) -> (u32, u32) {
        (self.long(0x1a0), self.long(0x1a4))
    }

    /// Corrects a parallel RAM declaration without rewriting the image.
    /// Board metadata takes precedence over this hint.
    #[must_use]
    pub fn parallel_save(self) -> Option<crate::ParallelSave> {
        use crate::{Lane, ParallelKind, ParallelSave, SaveGate};
        if &self.bytes[0x1b0..0x1b2] != b"RA"
            || self.bytes[0x1b2] & 0xa7 != 0xa0
            || self.bytes[0x1b3] != 0x20
        {
            return None;
        }
        let lane = match (self.bytes[0x1b2] >> 3) & 3 {
            0 => Lane::Both,
            2 => Lane::Even,
            3 => Lane::Odd,
            _ => return None,
        };
        let (mut start, mut end) = self.save_range();
        if start == 0xff_0000 {
            return None;
        }
        if start >= 0x80_0000 {
            start = 0x20_0000;
            end = 0x20_ffff;
        } else if end.checked_sub(start).is_none_or(|span| span >= 0x1_0000) {
            end = start + 0xffff;
        }
        if end >= 0x80_0000 {
            return None;
        }
        match lane {
            Lane::Odd => {
                start |= 1;
                if end == 0 {
                    return None;
                }
                end = (end - 1) | 1;
            }
            Lane::Even => {
                start = start.checked_add(start & 1)?;
                end &= !1;
            }
            Lane::Both => {}
        }
        let span = end.checked_sub(start)?;
        Some(ParallelSave {
            start,
            end,
            lane,
            bytes: if lane == Lane::Both {
                span + 1
            } else {
                span / 2 + 1
            },
            kind: ParallelKind::Sram,
            retained: self.bytes[0x1b2] & 0x40 != 0,
            gate: SaveGate::Standard {
                protect_wired: true,
            },
            other_lane_rom: true,
        })
    }

    #[must_use]
    pub fn save_range(self) -> (u32, u32) {
        (self.long(0x1b4), self.long(0x1b8))
    }

    fn long(self, at: usize) -> u32 {
        u32::from_be_bytes([
            self.bytes[at],
            self.bytes[at + 1],
            self.bytes[at + 2],
            self.bytes[at + 3],
        ])
    }
}

fn probe<const N: usize>(bytes: &[u8], at: usize, tag: &[u8; N]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    tag.iter().enumerate().all(|(i, &byte)| {
        let offset = at + i;
        let offset = if bytes.len() < 1024 && offset < 1024 {
            offset % bytes.len()
        } else {
            offset
        };
        bytes.get(offset) == Some(&byte)
    })
}

fn linear(bytes: &[u8], at: usize) -> Option<bool> {
    if probe(bytes, at + 0x100, b"SEGA") {
        Some(false)
    } else if probe(bytes, at + 0x100, b"ESAG") {
        Some(true)
    } else {
        None
    }
}

fn interleaved(bytes: &[u8], at: usize) -> bool {
    probe(bytes, at + 0x80, b"EA") && probe(bytes, at + 0x2080, b"SG")
}

/// How many bytes from the start of a file [`header_from_prefix`] needs:
/// a copier prefix and one SMD block.
pub const HEADER_PREFIX: usize = PREFIX + BLOCK;

/// The 512-byte header of an image, read from the first bytes of its file
/// with the detection [`Image::load`] uses for `Format::Auto`. `len` is the
/// whole file's length, which the copier convention tests. A library reads
/// metadata this way without loading a large file (reference 337).
#[must_use]
pub fn header_from_prefix(prefix: &[u8], len: usize) -> Option<[u8; 0x200]> {
    Image::header_from_prefix(prefix, len as u64).ok().flatten()
}

fn read_header(prefix: &[u8], format: Format) -> Option<[u8; 0x200]> {
    let mut header = [0; 0x200];
    let linear = |at: usize| prefix.get(at..at + 0x200);
    let swap = |bytes: &[u8], header: &mut [u8; 0x200]| {
        for (out, pair) in header.chunks_exact_mut(2).zip(bytes.chunks_exact(2)) {
            out.copy_from_slice(&[pair[1], pair[0]]);
        }
    };
    match format {
        Format::Raw => header.copy_from_slice(linear(0)?),
        Format::Swapped => swap(linear(0)?, &mut header),
        Format::CopierRaw => header.copy_from_slice(linear(PREFIX)?),
        Format::CopierSwapped => swap(linear(PREFIX)?, &mut header),
        format @ (Format::Smd | Format::BareSmd) => {
            let at = if format == Format::Smd { PREFIX } else { 0 };
            let (odd, even) = prefix.get(at..at + BLOCK)?.split_at(BLOCK / 2);
            for (i, out) in header.chunks_exact_mut(2).enumerate() {
                out.copy_from_slice(&[even[i], odd[i]]);
            }
        }
        Format::Auto | Format::Mdx => return None,
    }
    Some(header)
}

/// `bytes` is the file or a prefix of it (see [`Image::system_name`] and
/// [`header_from_prefix`]); `len` is the file's length.
fn detect(bytes: &[u8], len: u64) -> Format {
    if let Some(swapped) = linear(bytes, 0) {
        return if swapped {
            Format::Swapped
        } else {
            Format::Raw
        };
    }
    if len % 0x400 == PREFIX as u64
        && let Some(swapped) = linear(bytes, PREFIX)
    {
        return if swapped {
            Format::CopierSwapped
        } else {
            Format::CopierRaw
        };
    }
    if bytes
        .get(8..11)
        .is_some_and(|tag| matches!(tag, [0xaa, 0xbb, 6 | 7]))
        || interleaved(bytes, PREFIX)
    {
        Format::Smd
    } else if interleaved(bytes, 0) {
        Format::BareSmd
    } else {
        Format::Raw
    }
}

fn decode(bytes: &[u8], format: Format, more: bool, out: &mut Vec<u8>) -> Result<(), ImageError> {
    let payload = match format {
        Format::CopierRaw | Format::CopierSwapped | Format::Smd => {
            bytes.get(PREFIX..).ok_or(ImageError::Container)?
        }
        Format::Mdx => bytes
            .get(4..bytes.len().saturating_sub(1))
            .ok_or(ImageError::Container)?,
        _ => bytes,
    };
    if matches!(format, Format::Smd | Format::BareSmd) {
        validate_smd(bytes, format, payload.len() as u64, more)?;
    }
    out.try_reserve(payload.len())
        .map_err(|_| ImageError::Allocation)?;
    match format {
        Format::Smd | Format::BareSmd => {
            for block in payload.chunks_exact(BLOCK) {
                let (odd, even) = block.split_at(BLOCK / 2);
                for (&hi, &lo) in even.iter().zip(odd) {
                    out.extend([hi, lo]);
                }
            }
        }
        Format::Swapped | Format::CopierSwapped => {
            let pairs = payload.chunks_exact(2);
            out.extend(pairs.clone().flat_map(|p| [p[1], p[0]]));
            out.extend_from_slice(pairs.remainder());
        }
        Format::Mdx => out.extend(payload.iter().map(|byte| byte ^ 0x40)),
        _ => out.extend_from_slice(payload),
    }
    Ok(())
}

fn validate_smd(bytes: &[u8], format: Format, payload: u64, more: bool) -> Result<(), ImageError> {
    if payload == 0 || payload % BLOCK as u64 != 0 {
        return Err(ImageError::Container);
    }
    if format == Format::Smd {
        match bytes.get(8..11) {
            Some([0xaa, 0xbb, 7]) => return Err(ImageError::Container),
            Some([0xaa, 0xbb, 6]) => {
                let count = payload / BLOCK as u64;
                if bytes[1] != 3
                    || !matches!(bytes[2], 0 | 0x40)
                    || (count <= 255 && u64::from(bytes[0]) != count)
                {
                    return Err(ImageError::Container);
                }
                if (bytes[2] == 0x40) != more {
                    return Err(ImageError::PartChain);
                }
            }
            _ if more => return Err(ImageError::PartChain),
            _ => {}
        }
    }
    Ok(())
}
