// SPDX-License-Identifier: MPL-2.0
//! VCDIFF patches, the format of `.xdelta` files — a host-side byte transform.
//!
//! # Used in
//!
//! [`super::apply`]. This is not hardware behaviour. The core of the format
//! comes from its RFC \[1]. The parts xdelta3 adds to it are not in the RFC:
//! they come from xdelta's published manual \[2] and from running its command
//! line tool on synthetic data and looking at the files it wrote \[3]. No
//! implementation source was consulted.
//!
//! # Overview
//!
//! A patch is a header and a sequence of windows. Each window makes the next
//! part of the output from three sections: bytes to add, instructions, and
//! copy addresses. A copy reads one segment of the ROM (or of the output of
//! earlier windows) followed by what the window has made so far.
//!
//! # Register / port map
//!
//! ```text
//! file     D6 C3 C4 00, indicator, [compressor id], [length, app header],
//!          windows until the end of the file
//! indicator    bit 0 secondary compression, 1 own code table, 2 app header
//! window   indicator, [segment length, segment position], length of the rest,
//!          output length, compressed sections, three section lengths,
//!          [Adler-32], data, instructions, addresses
//! indicator    bit 0 segment of the ROM, 1 of the output, 2 Adler-32
//! compressed   bit 0 data, 1 instructions, 2 addresses
//! integer  7 bits per byte, most significant first, high bit = more follow
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Instructions** \[1] §5.6. One code byte is one or two instructions of
//!    the default code table; a size of zero in the table means that the size
//!    follows in the instruction section. See `instructions`.
//! 2. **Addresses** \[1] §5.1 and §5.3. An address is absolute, relative to
//!    the current position, relative to one of the last four, or one byte that
//!    selects one of 768 remembered addresses. Both caches start at zero in
//!    each window. See `Addresses`.
//! 3. **Copies** \[1] §3. A copy lies wholly in the segment or wholly in the
//!    window; one that crosses is refused. A copy from the window may overlap
//!    its own output, which repeats a pattern.
//! 4. **Checksum** \[3]. The Adler-32 of a window's output, most significant
//!    byte first, stands between the section lengths and the sections. The
//!    tool writes it by default, but may be told not to \[2]. Nothing in the
//!    format describes the ROM, so a wrong ROM shows as a wrong checksum, or
//!    not at all: [`super::Applied::checked`] is false when a window has none.
//! 5. **Secondary compression** \[2] \[3]. LZMA is on by default when the tool
//!    has it; its id is 2. A compressed section is its unpacked length and
//!    then a piece of an xz stream. Each of the three kinds has one stream,
//!    which goes on from window to window and never ends. The tool's other
//!    compressors have no published format and are refused.
//! 6. **Application header** \[2] \[3]. File names and digests for the tool.
//!    Skipped.
//! 7. **Host policy.** An own code table is refused: \[1] §7 defines it, but no
//!    known tool writes it. The output, and what each of the three kinds
//!    unpacks to in the whole file, are limited to 64 MiB. So is the
//!    dictionary of each xz stream, which grows with what the stream gives.
//!
//! # Known unknowns
//!
//! - The format does not say how many windows follow, so a file cut exactly
//!   between two windows is a valid patch with a shorter result.
//!
//! # References
//!
//! 1. [RFC 3284](https://www.rfc-editor.org/rfc/rfc3284.txt), `documented`.
//! 2. [Xdelta manual](https://jmacd.github.io/xdelta/), `documented`.
//! 3. Files written by the xdelta 3.2.2 command line tool from synthetic
//!    data, `measured`. One is in `crates/top-content/tests/vcdiff.rs`.

use std::io::{Cursor, Read as _};

use lzma_rust2::XzReader;

use super::{HashSubject, MAX_OUTPUT_BYTES, PatchError, Reader, grow, size};

pub(super) const MAGIC: [u8; 4] = [0xd6, 0xc3, 0xc4, 0];

const LZMA: u8 = 2;
/// The dictionary of the tool's highest level is 64 MiB.
const LZMA_MEMORY_KIB: u32 = 65 * 1024;

const NEAR: usize = 4;
const SAME: usize = 3 * 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Operation {
    Add,
    Run,
    /// With its address mode.
    Copy(usize),
}

/// An operation and its size, zero when the size is coded separately.
type Instruction = (Operation, usize);

/// The default code table (\[1] §5.6).
fn instructions(code: u8) -> (Instruction, Option<Instruction>) {
    use Operation::{Add, Copy, Run};
    let code = usize::from(code);
    match code {
        0 => ((Run, 0), None),
        1..=18 => ((Add, code - 1), None),
        19..=162 => {
            let (mode, slot) = ((code - 19) / 16, (code - 19) % 16);
            ((Copy(mode), if slot == 0 { 0 } else { slot + 3 }), None)
        }
        163..=234 => {
            let (mode, slot) = ((code - 163) / 12, (code - 163) % 12);
            ((Add, slot / 3 + 1), Some((Copy(mode), slot % 3 + 4)))
        }
        235..=246 => {
            let (mode, slot) = ((code - 235) / 4 + 6, (code - 235) % 4);
            ((Add, slot + 1), Some((Copy(mode), 4)))
        }
        _ => ((Copy(code - 247), 4), Some((Add, 1))),
    }
}

/// The address section of a window and the addresses it remembers.
struct Addresses<'a> {
    reader: Reader<'a>,
    near: [usize; NEAR],
    next: usize,
    same: [usize; SAME],
}

impl<'a> Addresses<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            reader: Reader { bytes, pos: 0 },
            near: [0; NEAR],
            next: 0,
            same: [0; SAME],
        }
    }

    fn next(&mut self, mode: usize, here: usize) -> Result<usize, PatchError> {
        let address = match mode {
            0 => Some(self.length()?),
            1 => here.checked_sub(self.length()?),
            2..=5 => self.near[mode - 2].checked_add(self.length()?),
            _ => Some(self.same[(mode - 6) * 256 + usize::from(self.reader.byte()?)]),
        }
        .filter(|address| *address < here)
        .ok_or(PatchError::InvalidData("VCDIFF copy address"))?;
        self.near[self.next] = address;
        self.next = (self.next + 1) % NEAR;
        self.same[address % SAME] = address;
        Ok(address)
    }

    fn length(&mut self) -> Result<usize, PatchError> {
        length(&mut self.reader)
    }
}

/// Seven bits per byte, most significant first (\[1] §2).
fn integer(reader: &mut Reader<'_>) -> Result<u64, PatchError> {
    let mut value = 0u64;
    loop {
        let byte = reader.byte()?;
        value = value.checked_mul(128).ok_or(PatchError::OffsetOverflow)? | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
}

fn length(reader: &mut Reader<'_>) -> Result<usize, PatchError> {
    usize::try_from(integer(reader)?).map_err(|_| PatchError::OffsetOverflow)
}

/// The three xz streams, one for each kind of section.
struct Lzma {
    streams: [XzReader<Cursor<Vec<u8>>>; 3],
    unpacked: [usize; 3],
}

impl Lzma {
    fn new() -> Self {
        Self {
            streams: std::array::from_fn(|_| {
                XzReader::new_mem_limit(Cursor::default(), false, LZMA_MEMORY_KIB)
            }),
            unpacked: [0; 3],
        }
    }

    fn unpack(&mut self, kind: usize, section: &[u8]) -> Result<Vec<u8>, PatchError> {
        let mut reader = Reader {
            bytes: section,
            pos: 0,
        };
        let len = size(integer(&mut reader)?)?;
        self.unpacked[kind] = size((self.unpacked[kind] + len) as u64)?;
        let stream = &mut self.streams[kind];
        stream
            .inner_mut()
            .get_mut()
            .extend_from_slice(&section[reader.pos..]);
        let mut bytes = Vec::new();
        grow(&mut bytes, len)?;
        // The stream has no end, so ask for exactly what the section holds.
        stream
            .read_exact(&mut bytes)
            .map_err(|_| PatchError::InvalidData("VCDIFF LZMA section"))?;
        Ok(bytes)
    }
}

/// Where the segment of a window comes from.
#[derive(Clone, Copy)]
enum Origin {
    Base,
    Output,
}

struct Segment {
    origin: Origin,
    start: usize,
    len: usize,
}

/// A window as the file holds it: sections may still be compressed.
struct Window<'a> {
    segment: Segment,
    len: usize,
    checksum: Option<usize>,
    packed: u8,
    /// Data, instructions and addresses.
    sections: [&'a [u8]; 3],
}

/// Apply a patch. Also returns whether every window had a checksum.
pub(super) fn vcdiff(base: &[u8], patch: &[u8]) -> Result<(Vec<u8>, bool), PatchError> {
    let mut reader = Reader {
        bytes: patch,
        pos: MAGIC.len(),
    };
    let indicator = reader.byte()?;
    if indicator & !7 != 0 {
        return Err(PatchError::InvalidData("VCDIFF header"));
    }
    let compressor = if indicator & 1 == 0 {
        None
    } else {
        Some(reader.byte()?)
    };
    if indicator & 2 != 0 {
        return Err(PatchError::Unsupported("its own VCDIFF code table"));
    }
    if indicator & 4 != 0 {
        let len = length(&mut reader)?;
        reader.take(len)?;
    }
    if reader.done() {
        return Err(PatchError::Truncated);
    }
    let mut lzma = Lzma::new();
    let mut output = Vec::new();
    let mut checked = true;
    while !reader.done() {
        checked &= window(base, &mut reader, compressor, &mut lzma, &mut output)?;
    }
    Ok((output, checked))
}

/// Append one window to the output. Returns whether it had a checksum.
fn window(
    base: &[u8],
    patch: &mut Reader<'_>,
    compressor: Option<u8>,
    lzma: &mut Lzma,
    output: &mut Vec<u8>,
) -> Result<bool, PatchError> {
    let window = parse(patch, base.len(), output.len())?;
    if window.packed != 0 {
        match compressor {
            Some(LZMA) => (),
            Some(_) => {
                return Err(PatchError::Unsupported(
                    "a secondary compression other than LZMA",
                ));
            }
            None => return Err(PatchError::InvalidData("VCDIFF compressed sections")),
        }
    }
    let mut unpacked = <[Vec<u8>; 3]>::default();
    let mut sections = window.sections;
    for (kind, (section, bytes)) in sections.iter_mut().zip(&mut unpacked).enumerate() {
        if window.packed & (1 << kind) != 0 {
            *bytes = lzma.unpack(kind, section)?;
            *section = bytes;
        }
    }
    let start = output.len();
    grow(output, start + window.len)?;
    execute(base, &window.segment, sections, output, start)?;
    if let Some(expected) = window.checksum
        && adler32(&output[start..]) as usize != expected
    {
        return Err(PatchError::Adler32Mismatch(HashSubject::Result));
    }
    Ok(window.checksum.is_some())
}

fn parse<'a>(
    patch: &mut Reader<'a>,
    base_len: usize,
    output_len: usize,
) -> Result<Window<'a>, PatchError> {
    let indicator = patch.byte()?;
    let (origin, available) = match indicator & !4 {
        0 => (None, 0),
        1 => (Some(Origin::Base), base_len),
        2 => (Some(Origin::Output), output_len),
        _ => return Err(PatchError::InvalidData("VCDIFF window")),
    };
    let segment = if let Some(origin) = origin {
        let len = length(patch)?;
        let start = length(patch)?;
        if start.checked_add(len).is_none_or(|end| end > available) {
            return Err(match origin {
                Origin::Base => PatchError::SizeMismatch,
                Origin::Output => PatchError::InvalidData("VCDIFF segment"),
            });
        }
        Segment { origin, start, len }
    } else {
        Segment {
            origin: Origin::Base,
            start: 0,
            len: 0,
        }
    };
    let encoded = length(patch)?;
    let mut encoding = Reader {
        bytes: patch.take(encoded)?,
        pos: 0,
    };
    let len = length(&mut encoding)?;
    if output_len
        .checked_add(len)
        .is_none_or(|end| end > MAX_OUTPUT_BYTES)
    {
        return Err(PatchError::OutputTooLarge);
    }
    let packed = encoding.byte()?;
    if packed & !7 != 0 {
        return Err(PatchError::InvalidData("VCDIFF compressed sections"));
    }
    let lengths = [
        length(&mut encoding)?,
        length(&mut encoding)?,
        length(&mut encoding)?,
    ];
    let checksum = if indicator & 4 == 0 {
        None
    } else {
        Some(encoding.be(4)?)
    };
    let [data, codes, addresses] = lengths;
    let sections = [
        encoding.take(data)?,
        encoding.take(codes)?,
        encoding.take(addresses)?,
    ];
    if !encoding.done() {
        return Err(PatchError::InvalidData("VCDIFF window length"));
    }
    Ok(Window {
        segment,
        len,
        checksum,
        packed,
        sections,
    })
}

/// Run the instructions of a window, which must fill `output` from `start`.
fn execute(
    base: &[u8],
    segment: &Segment,
    [data, codes, addresses]: [&[u8]; 3],
    output: &mut [u8],
    start: usize,
) -> Result<(), PatchError> {
    let mut data = Reader {
        bytes: data,
        pos: 0,
    };
    let mut codes = Reader {
        bytes: codes,
        pos: 0,
    };
    let mut addresses = Addresses::new(addresses);
    let mut pos = start;
    while !codes.done() {
        let (first, second) = instructions(codes.byte()?);
        for (operation, table_size) in [Some(first), second].into_iter().flatten() {
            let len = if table_size == 0 {
                length(&mut codes)?
            } else {
                table_size
            };
            let next = pos
                .checked_add(len)
                .filter(|next| *next <= output.len())
                .ok_or(PatchError::InvalidData("VCDIFF output range"))?;
            match operation {
                Operation::Add => output[pos..next].copy_from_slice(data.take(len)?),
                Operation::Run => output[pos..next].fill(data.byte()?),
                Operation::Copy(mode) => {
                    let here = segment.len + pos - start;
                    let address = addresses.next(mode, here)?;
                    if address >= segment.len {
                        let distance = here - address;
                        for write in pos..next {
                            output[write] = output[write - distance];
                        }
                    } else if len <= segment.len - address {
                        let read = segment.start + address;
                        match segment.origin {
                            Origin::Base => {
                                output[pos..next].copy_from_slice(&base[read..read + len]);
                            }
                            Origin::Output => output.copy_within(read..read + len, pos),
                        }
                    } else {
                        return Err(PatchError::InvalidData("VCDIFF copy range"));
                    }
                }
            }
            pos = next;
        }
    }
    if pos == output.len() && data.done() && addresses.reader.done() {
        Ok(())
    } else {
        Err(PatchError::InvalidData("VCDIFF incomplete window"))
    }
}

fn adler32(bytes: &[u8]) -> u32 {
    const MODULUS: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes are the most that cannot overflow before the reduction.
    for chunk in bytes.chunks(5552) {
        for byte in chunk {
            a += u32::from(*byte);
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::{
        Operation::{Add, Copy, Run},
        adler32, instructions,
    };

    #[test]
    fn the_default_code_table_has_the_published_corners() {
        // RFC 3284 section 5.6: the first and last index of the table's lines.
        for (code, expected) in [
            (0, ((Run, 0), None)),
            (1, ((Add, 0), None)),
            (18, ((Add, 17), None)),
            (19, ((Copy(0), 0), None)),
            (20, ((Copy(0), 4), None)),
            (34, ((Copy(0), 18), None)),
            (35, ((Copy(1), 0), None)),
            (162, ((Copy(8), 18), None)),
            (163, ((Add, 1), Some((Copy(0), 4)))),
            (165, ((Add, 1), Some((Copy(0), 6)))),
            (174, ((Add, 4), Some((Copy(0), 6)))),
            (234, ((Add, 4), Some((Copy(5), 6)))),
            (235, ((Add, 1), Some((Copy(6), 4)))),
            (246, ((Add, 4), Some((Copy(8), 4)))),
            (247, ((Copy(0), 4), Some((Add, 1)))),
            (255, ((Copy(8), 4), Some((Add, 1)))),
        ] {
            assert_eq!(instructions(code), expected, "code {code}");
        }
    }

    #[test]
    fn adler32_of_known_text() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }
}
