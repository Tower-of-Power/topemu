// SPDX-License-Identifier: MPL-2.0
//! The `.neo` cartridge container: header, region order and its limits (S-NG-CART, part 3).
//!
//! This module is the specification, the reader ([`NeoFile::parse`], F-NG-CONTENT,
//! #889) and the writer ([`NeoFile::encode`], F-NG-NEO, #958). `.neo` is a
//! container made by third-party tools and read by several emulators. It is not
//! our prepared-image format (`prepared.rs`). Region meaning is in
//! [`super::layout`]. Identification against the recipes is in
//! [`super::import`] (`Importer::import_neo`). The policy that decides which
//! cartridges may be written, and the typed refusals, are in [`super::export`].
//!
//! # Used in
//!
//! Importing a user's `.neo` file, exporting a cartridge to `.neo` for use in
//! other emulators, and the Geolith oracle runs (Geolith runs only `.neo`, so a
//! `.neo` we export is the only way it sees our cartridge; the Geolith row in
//! `docs/process/CLEAN-ROOM.md` says it confirms reproduction, never decryption).
//!
//! # Overview
//!
//! A `.neo` file is a 4096-byte header followed by the six regions as raw
//! bytes, in a fixed order, with no padding between them. The header is
//! publicly documented by the tools that write it. This spec records what the
//! pinned Geolith loader reads, which is the practical definition \[1].
//!
//! # Header layout
//!
//! All integers are little-endian. Offsets are from the start of the file.
//!
//! ```text
//! offset  size  field
//!  0       4    magic: 'N' 'E' 'O' $01
//!  4       4    P size in bytes
//!  8       4    S size
//! 12       4    M1 size
//! 16       4    V1 size (ADPCM-A data, or the single shared V)
//! 20       4    V2 size (ADPCM-B data), 0 when V is shared
//! 24       4    C size
//! 28       4    year
//! 32       4    genre
//! 36       4    screenshot index
//! 40       4    NGH number (the game id; hex on display, e.g. 0x242)
//! 44      33    name, NUL padded
//! 77      17    manufacturer, NUL padded
//! 94 ..4095     reserved / padding
//! ```
//!
//! # Data layout
//!
//! Region bytes start at file offset 4096 and follow in this order, each with
//! the size the header gives:
//!
//! ```text
//! P | S | M1 | V1 | V2 (only when V2 size is not zero) | C
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **P is stored in member byte order.** The 16-bit words of P keep the byte
//!    order of the dump members (little-endian words). A reader swaps the two
//!    bytes of every word to get the big-endian bytes the 68000 sees. The
//!    normalized P region of [`super::layout`] is the swapped form. On export
//!    the swap is undone. Confidence `consensus` (Geolith swaps at load; `FBNeo` reads the same
//!    member order and swaps on access; the software list loads P members with a
//!    word swap) \[1]\[2].
//! 2. **M1 is stored once**, at its member length. The reader does not need a
//!    doubled image (layout quirk 10).
//! 3. **C is stored in cartridge byte order**, the pair-interleaved order of
//!    layout quirk 5. The Neo Geo CD sprite order is different and is never
//!    stored in `.neo` \[1].
//! 4. **Shared V.** V2 size zero means V1 serves both ADPCM buses. The reader
//!    uses the same bytes and the same length for ADPCM-A and ADPCM-B
//!    (`pcm_buses` quirk 2). A non-zero V2 is the separate ADPCM-B region \[1].
//!    A `.neo` cannot say "separate V-B of length zero" and cannot say "V-B is
//!    a different 24-bit window onto V-A".
//! 5. **Sizes must match the file.** A strict reader requires `4096 + sum of
//!    the region sizes` to equal the file length. Geolith does not check the
//!    length at all \[1]. Contract: strict, with a typed error naming the
//!    expected and actual lengths. Whether to tolerate trailing bytes written
//!    by some tools is U-2425.
//! 6. **What `.neo` cannot represent.** Each point is a reason to refuse an
//!    export or to demand a recipe on import (plan D6).
//!    - *No recipe, set name, parent or BIOS.* The file names a game only by NGH
//!      and the free-text name. NGH is not unique: one NGH covers two different
//!      titles in the pinned Geolith loader, which separates them by P size \[1].
//!    - *No device or protection record.* A cartridge with a running device
//!      (bank scramble, RAM, serial protection, fix-bank type) is identified
//!      by Geolith with NGH plus probes at fixed byte offsets in the file
//!      \[1]. We never do that. Import requires a layer 2 recipe, found by NGH
//!      and the SHA-1 of the normalized regions. An unidentified file with an
//!      NGH that needs a device is refused with `RecipeRequired`.
//!    - *Decrypted data only.* The file holds the bytes after the static
//!      decryption the tool applied. The file does not say which transform ran.
//!      A different tool can produce a different S for the same title (Geolith
//!      repairs one such case in code \[1]). The recipe pins the normalized
//!      hashes, so a wrong S fails identification rather than running.
//!    - *No cartridge RAM size and no initial RAM contents.*
//!    - *No fix-bank type, no Z80 bank profile, no ADPCM routing beyond shared
//!      or separate.*
//!    - *No region declared size beyond the stored size.* The unfilled tail of
//!      a P region (layout quirk 3) is not representable, so a `.neo` P is
//!      exactly as long as its data.
//!    - *No encrypted M1 and no microcontroller member.*
//!    - *Size fields are 32 bits*, so a region is under 4 GiB. Real regions are
//!      far below that (C is at most 64 MiB in the catalogue).
//! 7. **Metadata.** Name, manufacturer, year, genre and screenshot are display
//!    data. They never feed identity. The text encoding of name and manufacturer
//!    is not defined in the loader (U-2425). The reader treats the bytes as
//!    ASCII and replaces any byte above `$7F` and any control byte with `?` for
//!    display, so a file cannot put an escape sequence in a title.
//! 8. **Export rule.** Export is allowed only for a recipe whose behaviour a
//!    plain `.neo` reproduces: no running device, V-B absent or non-empty, P
//!    larger than zero, and every region fully determined by the stored bytes.
//!    Otherwise the exporter refuses with a typed error naming the missing
//!    capability (plan D6). The header gets the NGH from the recipe, the
//!    metadata from layer 1 and zero for year, genre or screenshot when the
//!    catalogue has no value. The policy is [`super::export`].
//! 9. **Round trip.** Import then export must reproduce the same region bytes
//!    and the same NGH. The file hash can differ when metadata or reserved bytes
//!    differ, because those bytes are not identity.
//! 10. **Writer.** [`NeoFile::encode`] is the inverse of [`NeoFile::parse`]. It
//!     writes the magic, the six little-endian sizes, the metadata fields, zero
//!     for every reserved byte and the regions in file order, P with the two
//!     bytes of every word swapped back (quirk 1). V2 is written only when
//!     [`NeoFile::vb`] is present, and an empty V-B is refused, because a zero V2
//!     size reads back as "shared" (quirk 4). Name and manufacturer are written
//!     as printable ASCII (any other byte becomes `?`), cut to 32 and 16 bytes so
//!     that each field keeps a NUL terminator. The output is deterministic: the
//!     same [`NeoFile`] always gives the same bytes. Confidence `project design`
//!     (the writer follows the reader's field layout; no other tool's writer was
//!     read).
//!
//! # Known unknowns
//!
//! - U-2425: trailing bytes, name encoding, the use of reserved header bytes,
//!   and writer differences between tools.
//!
//! # References
//!
//! 1. Geolith loader (`ref: Geolith@b165a0d:src/geo_neo.c:49-140` for the header,
//!    sizes and region order, `:142-340` for the NGH handling and byte probes,
//!    `:266-285` for the S repair; `ref: Geolith@b165a0d:src/geo_m68k.c:1471-1479`
//!    for the P swap). Confidence `single-source (Geolith)` for the container,
//!    as the clean-room row states that Geolith reads `.neo` we export.
//! 2. MAME software list word-swap members, CC0-1.0 (`ref:
//!    MAME@7713cf7:hash/neogeo.xml:34-70`) and `FBNeo` P handling (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:3743-3755`).
//!
//! Provenance. The field order, sizes and the 4096-byte data start were read from
//! the loader above. The header fields at offset 94 and beyond were not read
//! (the loader ignores them). The public documentation of the format by its
//! authors was not re-read for this spec.

use std::fmt;

/// Bytes before the first region.
pub const HEADER_BYTES: usize = 4096;
/// The four bytes at offset 0.
pub const MAGIC: [u8; 4] = *b"NEO\x01";

/// Why a `.neo` file could not be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NeoError {
    /// The file is shorter than the header.
    Truncated,
    /// The file does not start with the `.neo` magic.
    BadMagic,
    /// `4096 + sum of the region sizes` differs from the file length (quirk 5).
    SizeMismatch {
        /// The length the header implies.
        expected: u64,
        /// The length of the file.
        actual: u64,
    },
    /// The 68000 program has an odd length, so it is not whole 16-bit words.
    OddProgram,
    /// A region does not fit the 32-bit size field of the header (writer).
    RegionTooLarge(&'static str),
    /// V-B is present and empty, which a `.neo` reads back as "shared" (writer, quirk 10).
    EmptyVb,
}

impl fmt::Display for NeoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str(".neo file is shorter than its 4096-byte header"),
            Self::BadMagic => f.write_str("not a .neo file"),
            Self::SizeMismatch { expected, actual } => write!(
                f,
                ".neo file has {actual} bytes but its header describes {expected}"
            ),
            Self::OddProgram => f.write_str(".neo program region is not whole 16-bit words"),
            Self::RegionTooLarge(region) => {
                write!(f, "region {region} is too large for a .neo size field")
            }
            Self::EmptyVb => f.write_str("an empty V-B cannot be stored in a .neo file"),
        }
    }
}

impl std::error::Error for NeoError {}

/// A `.neo` file with its regions in normalized form ([`super::layout`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoFile {
    /// The NGH game number.
    pub ngh: u32,
    /// Release year as the header gives it.
    pub year: u32,
    /// Genre code.
    pub genre: u32,
    /// Screenshot index.
    pub screenshot: u32,
    /// Display name, printable ASCII (quirk 7).
    pub name: String,
    /// Display manufacturer, printable ASCII (quirk 7).
    pub manufacturer: String,
    /// P as big-endian 16-bit words (the stored order is swapped back, quirk 1).
    pub p: Vec<u8>,
    /// S.
    pub s: Vec<u8>,
    /// M1, stored once.
    pub m1: Vec<u8>,
    /// V1: ADPCM-A, or the single shared V.
    pub va: Vec<u8>,
    /// V2: ADPCM-B, absent when its size is zero (quirk 4).
    pub vb: Option<Vec<u8>>,
    /// C in cartridge byte order.
    pub c: Vec<u8>,
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Longest name and manufacturer the writer stores, leaving a NUL terminator.
const NAME_BYTES: usize = 32;
const MANUFACTURER_BYTES: usize = 16;

fn put_text(header: &mut [u8], at: usize, field: usize, text: &str) {
    let cut = field - 1;
    for (slot, ch) in header[at..at + cut].iter_mut().zip(text.chars()) {
        *slot = if (' '..='~').contains(&ch) {
            ch as u8
        } else {
            b'?'
        };
    }
}

fn display_text(field: &[u8]) -> String {
    field
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| {
            if (0x20..0x7f).contains(&b) {
                char::from(b)
            } else {
                '?'
            }
        })
        .collect()
}

impl NeoFile {
    /// Read a whole `.neo` file held in memory. The caller bounds the input.
    ///
    /// # Errors
    /// [`NeoError::Truncated`], [`NeoError::BadMagic`], [`NeoError::SizeMismatch`]
    /// or [`NeoError::OddProgram`].
    pub fn parse(bytes: &[u8]) -> Result<Self, NeoError> {
        if bytes.len() < HEADER_BYTES {
            return Err(NeoError::Truncated);
        }
        if bytes[..4] != MAGIC {
            return Err(NeoError::BadMagic);
        }
        let sizes: Vec<u64> = (0..6).map(|i| u64::from(le32(bytes, 4 + 4 * i))).collect();
        let expected = sizes
            .iter()
            .fold(HEADER_BYTES as u64, |total, size| total + size);
        let actual = bytes.len() as u64;
        if expected != actual {
            return Err(NeoError::SizeMismatch { expected, actual });
        }
        // The sum equals the file length, so every size fits `usize` and every slice is in range.
        let mut at = HEADER_BYTES;
        let mut take = |size: u64| {
            let len = usize::try_from(size).unwrap_or(0);
            let part = bytes[at..at + len].to_vec();
            at += len;
            part
        };
        let mut p = take(sizes[0]);
        let s = take(sizes[1]);
        let m1 = take(sizes[2]);
        let va = take(sizes[3]);
        let vb = take(sizes[4]);
        let c = take(sizes[5]);
        if p.len() % 2 != 0 {
            return Err(NeoError::OddProgram);
        }
        for word in p.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
        Ok(Self {
            ngh: le32(bytes, 40),
            year: le32(bytes, 28),
            genre: le32(bytes, 32),
            screenshot: le32(bytes, 36),
            name: display_text(&bytes[44..77]),
            manufacturer: display_text(&bytes[77..94]),
            p,
            s,
            m1,
            va,
            vb: (sizes[4] != 0).then_some(vb),
            c,
        })
    }
}

impl NeoFile {
    /// Write the file: the inverse of [`NeoFile::parse`] (quirk 10).
    ///
    /// # Errors
    /// [`NeoError::OddProgram`] for a P that is not whole words,
    /// [`NeoError::EmptyVb`] for a present and empty V-B and
    /// [`NeoError::RegionTooLarge`] for a region over `u32::MAX` bytes.
    pub fn encode(&self) -> Result<Vec<u8>, NeoError> {
        if !self.p.len().is_multiple_of(2) {
            return Err(NeoError::OddProgram);
        }
        if self.vb.as_ref().is_some_and(Vec::is_empty) {
            return Err(NeoError::EmptyVb);
        }
        let empty = Vec::new();
        let parts: [(&'static str, &Vec<u8>); 6] = [
            ("P", &self.p),
            ("S", &self.s),
            ("M1", &self.m1),
            ("V1", &self.va),
            ("V2", self.vb.as_ref().unwrap_or(&empty)),
            ("C", &self.c),
        ];
        let mut total = HEADER_BYTES;
        let mut header = vec![0_u8; HEADER_BYTES];
        header[..4].copy_from_slice(&MAGIC);
        for (index, (name, bytes)) in parts.iter().enumerate() {
            let size = u32::try_from(bytes.len()).map_err(|_| NeoError::RegionTooLarge(name))?;
            header[4 + 4 * index..8 + 4 * index].copy_from_slice(&size.to_le_bytes());
            total = total.saturating_add(bytes.len());
        }
        header[28..32].copy_from_slice(&self.year.to_le_bytes());
        header[32..36].copy_from_slice(&self.genre.to_le_bytes());
        header[36..40].copy_from_slice(&self.screenshot.to_le_bytes());
        header[40..44].copy_from_slice(&self.ngh.to_le_bytes());
        put_text(&mut header, 44, NAME_BYTES + 1, &self.name);
        put_text(&mut header, 77, MANUFACTURER_BYTES + 1, &self.manufacturer);
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&header);
        for word in self.p.as_chunks::<2>().0 {
            out.extend_from_slice(&[word[1], word[0]]);
        }
        for (_, bytes) in &parts[1..] {
            out.extend_from_slice(bytes);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(p: &[u8], s: &[u8], m1: &[u8], v1: &[u8], v2: &[u8], c: &[u8]) -> Vec<u8> {
        let mut out = vec![0_u8; HEADER_BYTES];
        out[..4].copy_from_slice(&MAGIC);
        for (i, part) in [p, s, m1, v1, v2, c].iter().enumerate() {
            out[4 + 4 * i..8 + 4 * i]
                .copy_from_slice(&u32::try_from(part.len()).unwrap().to_le_bytes());
        }
        out[28..32].copy_from_slice(&1994_u32.to_le_bytes());
        out[40..44].copy_from_slice(&0x242_u32.to_le_bytes());
        out[44..49].copy_from_slice(b"Title");
        out[77..79].copy_from_slice(b"\x1bX");
        for part in [p, s, m1, v1, v2, c] {
            out.extend_from_slice(part);
        }
        out
    }

    #[test]
    fn regions_are_read_in_order_and_p_is_swapped_back() {
        let bytes = file(&[1, 2, 3, 4], &[5; 32], &[6; 3], &[7; 5], &[], &[8; 128]);
        let neo = NeoFile::parse(&bytes).unwrap();
        assert_eq!(neo.p, [2, 1, 4, 3]);
        assert_eq!(neo.s, [5; 32]);
        assert_eq!(neo.m1, [6; 3]);
        assert_eq!(neo.va, [7; 5]);
        assert_eq!(neo.vb, None);
        assert_eq!(neo.c.len(), 128);
        assert_eq!((neo.ngh, neo.year), (0x242, 1994));
        assert_eq!(neo.name, "Title");
        assert_eq!(neo.manufacturer, "?X");
    }

    #[test]
    fn a_nonzero_v2_is_a_separate_adpcm_b_region() {
        let bytes = file(&[0; 2], &[0; 32], &[0], &[1], &[9, 9], &[0; 128]);
        assert_eq!(NeoFile::parse(&bytes).unwrap().vb, Some(vec![9, 9]));
    }

    #[test]
    fn the_length_must_match_the_header_exactly() {
        let mut bytes = file(&[0; 2], &[0; 32], &[0], &[1], &[], &[0; 128]);
        let expected = bytes.len() as u64;
        bytes.push(0);
        assert_eq!(
            NeoFile::parse(&bytes),
            Err(NeoError::SizeMismatch {
                expected,
                actual: expected + 1
            })
        );
        bytes.truncate(bytes.len() - 2);
        assert_eq!(
            NeoFile::parse(&bytes),
            Err(NeoError::SizeMismatch {
                expected,
                actual: expected - 1
            })
        );
    }

    #[test]
    fn short_and_foreign_files_are_refused() {
        assert_eq!(NeoFile::parse(&[0; 10]), Err(NeoError::Truncated));
        let mut bytes = file(&[0; 2], &[0; 32], &[0], &[1], &[], &[0; 128]);
        bytes[0] = b'X';
        assert_eq!(NeoFile::parse(&bytes), Err(NeoError::BadMagic));
        let odd = file(&[1, 2, 3], &[0; 32], &[0], &[1], &[], &[0; 128]);
        assert_eq!(NeoFile::parse(&odd), Err(NeoError::OddProgram));
    }

    #[test]
    fn huge_declared_sizes_cannot_overflow_the_check() {
        let mut bytes = vec![0_u8; HEADER_BYTES];
        bytes[..4].copy_from_slice(&MAGIC);
        for i in 0..6 {
            bytes[4 + 4 * i..8 + 4 * i].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        assert!(matches!(
            NeoFile::parse(&bytes),
            Err(NeoError::SizeMismatch { .. })
        ));
    }

    fn sample(vb: Option<Vec<u8>>) -> NeoFile {
        NeoFile {
            ngh: 0x242,
            year: 1994,
            genre: 3,
            screenshot: 7,
            name: "Title".to_owned(),
            manufacturer: "Maker".to_owned(),
            p: vec![2, 1, 4, 3],
            s: vec![5; 32],
            m1: vec![6; 3],
            va: vec![7; 5],
            vb,
            c: vec![8; 128],
        }
    }

    #[test]
    fn encode_is_the_inverse_of_parse() {
        for vb in [None, Some(vec![9, 9])] {
            let neo = sample(vb);
            let bytes = neo.encode().unwrap();
            assert_eq!(NeoFile::parse(&bytes).unwrap(), neo);
            assert_eq!(&bytes[4..8], &4_u32.to_le_bytes());
            // P is stored in member order: the two bytes of every word are swapped back.
            assert_eq!(&bytes[HEADER_BYTES..HEADER_BYTES + 4], &[1, 2, 3, 4]);
            // Reserved bytes are zero.
            assert!(bytes[94..HEADER_BYTES].iter().all(|&b| b == 0));
            assert_eq!(neo.encode().unwrap(), bytes);
        }
    }

    #[test]
    fn text_fields_are_printable_ascii_and_keep_a_terminator() {
        let mut neo = sample(None);
        neo.name = "x".repeat(60);
        neo.manufacturer = "caf\u{e9}\u{1b}".to_owned();
        let bytes = neo.encode().unwrap();
        assert_eq!(bytes[44 + 32], 0);
        let back = NeoFile::parse(&bytes).unwrap();
        assert_eq!(back.name, "x".repeat(32));
        assert_eq!(back.manufacturer, "caf??");
        neo.manufacturer = "m".repeat(40);
        let bytes = neo.encode().unwrap();
        assert_eq!(bytes[77 + 16], 0);
        assert_eq!(NeoFile::parse(&bytes).unwrap().manufacturer, "m".repeat(16));
    }

    #[test]
    fn the_writer_refuses_what_the_reader_could_not_read_back() {
        let mut neo = sample(None);
        neo.p = vec![1, 2, 3];
        assert_eq!(neo.encode(), Err(NeoError::OddProgram));
        assert_eq!(sample(Some(Vec::new())).encode(), Err(NeoError::EmptyVb));
    }
}
