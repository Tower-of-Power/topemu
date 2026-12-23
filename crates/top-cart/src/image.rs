// SPDX-License-Identifier: MPL-2.0
//! Mega Drive cartridge image normalization and ROM header (loader-side; a passive cartridge never parses its own header).
//!
//! # Used in
//!
//! Loader input for every Mega Drive board profile in `crate::board`.
//!
//! # Overview
//!
//! CPU reads see only the resulting normalized image and board profile. Keep the backing byte length; do not
//! force checksum correction, pad to satisfy mapper registers, or change the header.
//!
//! # Register / port map
//!
//!
//!```text
//! Offsets | Field | Consumer
//! `$000–$0FF` | 68000 vector table. Initial SSP at `$000`, initial PC at `$004`, both longs. | CPU reset and exception cycles. This precedes the metadata header.
//! `$100–$10F` | System name, e.g. `SEGA MEGA DRIVE` or `SEGA GENESIS` | TMSS boot software on equipped boards accepts either `"SEGA"` at `$100–$103` or `" SEGA"` (leading ASCII space `$20`) at `$100–$104`; see `crates/top-core/src/md/board.rs` (TMSS §2 Step 4). Flash-cart firmware can use a longer mapper marker such as `SEGA SSF`.
//! `$110–$11F` | Copyright/licensee and date | Tools and software.
//! `$120–$14F`, `$150–$17F` | Domestic and export names | Tools and menus.
//! `$180–$18D` | Type, product identifier and revision. Conventional layout has type at `$180–$181`, separator at `$182`, product at `$183–$18A`, separator at `$18B`, revision at `$18C–$18D`. | Tools, software and profile identification.
//! `$18E–$18F` | Checksum, sum of big-endian words from `$200` over the ROM modulo 65536 | Manufacturing validation, game code or loader. Preserve mismatching stored values.
//! `$190–$19F` | I/O codes such as `J` for a standard pad | Software and loader peripheral hints.
//! `$1A0–$1A7` | ROM start/end, two longs | Declared CPU range. Mapper aperture and physical image length may differ.
//! `$1A8–$1AF` | Work RAM start/end, two longs. Sega convention `$FF0000–$FFFFFF`. | Metadata.
//! `$1B0–$1BB` | External memory declaration | Loader hint. Actual decode is a board property.
//! `$1BC–$1C7` | Modem data | Software convention.
//! `$1C8–$1EF` | Reserved in Sega's base header. SVP and later software use parts of it. | Board or software specific.
//! `$1F0–$1FF` | Territory (e.g. `JUE`, with later hexadecimal bitfield conventions: 1 Japan NTSC, 2 domestic PAL, 4 export NTSC, 8 export PAL) | Software and loader. Console territory comes from its configured hardware.
//! Offset | Meaning
//! `$1B0–$1B1` | ASCII `RA` for external RAM convention. `FL` is a later SGDK flash convention recognized by Genesis Plus GX.
//! `$1B2` | Conventional fixed bits 7 and 5 set, bits 2–0 clear. Bit 6 indicates retained data. Bits 4–3 encode both lanes (00), other/serial (01), even/high (10), odd/low (11). Retained examples are `E0`, `E8`, `F0`, `F8` respectively. Clear bit 6 for volatile profiles.
//! `$1B3` | Bits 7–5 are device type, 001 SRAM (`$20`), 010 EEPROM (`$40`). Bits 4–0 reserved.
//! `$1B4–$1B7`, `$1B8–$1BB` | Inclusive start/end addresses as two longs. An EEPROM declaration can put the same control-port address in both fields. It does not encode serial pin assignments, part number, or capacity.
//!```
//!
//!
//!```text
//! Representation | Recognition and conversion | Evidence
//! Raw big-endian `.bin`, `.md`, `.gen`, `.rom` | Byte offset equals canonical payload offset. `SEGA` at `$100` is positive evidence. Suffix is a hint. Keep headerless raw if no stronger signature applies. | \[4\], \[5\], K5
//! Word-swapped raw | `ESAG` at `$100` is evidence. Swap adjacent bytes in each complete pair. A trailing byte stays in place and the absent partner remains absent. | \[4\], \[5\] (trailing-byte rule is project policy)
//! Linear with 512-byte copier prefix | If raw header evidence is absent, `SEGA`/`ESAG` at `$300` and length congruent to `$200` modulo `$400` identify the common case. Remove exactly 512 bytes, then apply the detected byte order. | \[4\]
//! Super Magic Drive `.smd` | A 512-byte header followed by whole `$4000`-byte blocks. Header byte 0 is payload block count for the part, byte 1 is `03`, byte 2 is `40` if more parts follow and `00` for single/last. Bytes 8–10 are `AA BB 06`; `AA BB 07` identifies save data. For each block the first `$2000` payload bytes populate odd offsets and the second `$2000` populate even offsets. Each half is consumed in order. | \[4\], \[5\], \[6\]
//! Headerless or nonstandard SMD | If raw signatures are absent, look for `EA` and `SG` in the first block at payload offsets `$0080` and `$2080` respectively, with a whole block payload. With a prefix the file offsets are `$0280` and `$2280`. An explicit format override resolves ambiguous images and variants missing the marker. | \[4\], \[5\]
//! Split SMD | Decode the parts independently in declared order and concatenate their payloads. Require a complete part chain, with whole blocks per part. Header count is a validation hint where the historical format can express the length. | \[6\] (chain validation is project policy)
//! Legacy `.mdx` | Genesis Plus GX's MDX cartridge convention discards the first four and final one bytes, then XORs each payload byte with `$40`. Require explicit selection or suffix plus validation. Optical data uses separate media handling. | \[5\]
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **ROM header fields, external-memory declaration and loader corrections.**
//!
//! Offsets are inclusive byte offsets within the normalized payload. Numbers are
//! big-endian. Header names are fixed-width fields conventionally padded with
//! spaces. \[1\] documents the following layout.
//!
//!
//!```text
//! Offsets | Field | Consumer
//! `$000–$0FF` | 68000 vector table. Initial SSP at `$000`, initial PC at `$004`, both longs. | CPU reset and exception cycles. This precedes the metadata header.
//! `$100–$10F` | System name, e.g. `SEGA MEGA DRIVE` or `SEGA GENESIS` | TMSS boot software on equipped boards accepts either `"SEGA"` at `$100–$103` or `" SEGA"` (leading ASCII space `$20`) at `$100–$104`; see `crates/top-core/src/md/board.rs` (TMSS §2 Step 4). Flash-cart firmware can use a longer mapper marker such as `SEGA SSF`.
//! `$110–$11F` | Copyright/licensee and date | Tools and software.
//! `$120–$14F`, `$150–$17F` | Domestic and export names | Tools and menus.
//! `$180–$18D` | Type, product identifier and revision. Conventional layout has type at `$180–$181`, separator at `$182`, product at `$183–$18A`, separator at `$18B`, revision at `$18C–$18D`. | Tools, software and profile identification.
//! `$18E–$18F` | Checksum, sum of big-endian words from `$200` over the ROM modulo 65536 | Manufacturing validation, game code or loader. Preserve mismatching stored values.
//! `$190–$19F` | I/O codes such as `J` for a standard pad | Software and loader peripheral hints.
//! `$1A0–$1A7` | ROM start/end, two longs | Declared CPU range. Mapper aperture and physical image length may differ.
//! `$1A8–$1AF` | Work RAM start/end, two longs. Sega convention `$FF0000–$FFFFFF`. | Metadata.
//! `$1B0–$1BB` | External memory declaration | Loader hint. Actual decode is a board property.
//! `$1BC–$1C7` | Modem data | Software convention.
//! `$1C8–$1EF` | Reserved in Sega's base header. SVP and later software use parts of it. | Board or software specific.
//! `$1F0–$1FF` | Territory (e.g. `JUE`, with later hexadecimal bitfield conventions: 1 Japan NTSC, 2 domestic PAL, 4 export NTSC, 8 export PAL) | Software and loader. Console territory comes from its configured hardware.
//!```
//!
//! A passive cartridge has no metadata parser. Initial vectors and TMSS reads
//! are memory transactions. The board does not change its lane wiring, territory,
//! bank count or RAM when those header bytes are changed (\[1\], \[2\], \[3\], K1).
//! The special SVP signature and startup are covered in E2.10.
//!
//! External memory layout (\[1\], \[7\], \[11\]):
//!
//!
//!```text
//! Offset | Meaning
//! `$1B0–$1B1` | ASCII `RA` for external RAM convention. `FL` is a later SGDK flash convention recognized by Genesis Plus GX.
//! `$1B2` | Conventional fixed bits 7 and 5 set, bits 2–0 clear. Bit 6 indicates retained data. Bits 4–3 encode both lanes (00), other/serial (01), even/high (10), odd/low (11). Retained examples are `E0`, `E8`, `F0`, `F8` respectively. Clear bit 6 for volatile profiles.
//! `$1B3` | Bits 7–5 are device type, 001 SRAM (`$20`), 010 EEPROM (`$40`). Bits 4–0 reserved.
//! `$1B4–$1B7`, `$1B8–$1BB` | Inclusive start/end addresses as two longs. An EEPROM declaration can put the same control-port address in both fields. It does not encode serial pin assignments, part number, or capacity.
//!```
//!
//! Loader corrections for false headers (each item verified against its cited source). The board
//! never reads these fields, so each rule below is loader policy, not a
//! hardware claim: (1) a fitted save device with no `RA` declaration is
//! recovered only from a verified board profile, never by guessing; (2) where
//! a profile identifies a serial EEPROM, that identification wins over an
//! SRAM declaration — the reference database annotates shipped titles with
//! an invalid SRAM header and with an SRAM hack on an EEPROM board (\[7\], \[9\]);
//! (3) a start of `$FF0000` declares console RAM by mistake and selects no
//! device, a start at or above `$800000` falls back to 64 KiB at `$200000`,
//! and an end before the start or a span of 64 KiB or more clamps the span
//! to 64 KiB (\[7\]); (4) the declared ROM end never truncates the image — the
//! file length wins (\[4\], \[10\]); (5) territory comes from the console, as
//! stated above, never from `$1F0` (a host may read the field before
//! power-on to choose which console to build,
//! `crates/top-content/src/region.rs`); (6) a stored checksum mismatch is
//! preserved, as stated above, and keys nothing by itself; (7) an
//! extended-SSF system string on a title the reference loader knows expects
//! the standard mapper falls back to the standard mapper with SRAM — the
//! reference names patched and homebrew titles that indicate the extended
//! mapper incorrectly (\[8\]). Confidence: `single-source` per rule (\[7\], \[9\]).
//!
//!
//! 2. **File normalization formats.**
//!
//! These are loader formats. CPU reads see only the resulting image and board
//! profile. For each transformation keep the backing byte length, and do not
//! force checksum correction, pad to satisfy mapper registers, or change the
//! header. A container may be larger than any one profile can address.
//!
//!
//!```text
//! Representation | Recognition and conversion | Evidence
//! Raw big-endian `.bin`, `.md`, `.gen`, `.rom` | Byte offset equals canonical payload offset. `SEGA` at `$100` is positive evidence. Suffix is a hint. Keep headerless raw if no stronger signature applies. | \[4\], \[5\], K5
//! Word-swapped raw | `ESAG` at `$100` is evidence. Swap adjacent bytes in each complete pair. A trailing byte stays in place and the absent partner remains absent. | \[4\], \[5\] (trailing-byte rule is project policy)
//! Linear with 512-byte copier prefix | If raw header evidence is absent, `SEGA`/`ESAG` at `$300` and length congruent to `$200` modulo `$400` identify the common case. Remove exactly 512 bytes, then apply the detected byte order. | \[4\]
//! Super Magic Drive `.smd` | A 512-byte header followed by whole `$4000`-byte blocks. Header byte 0 is payload block count for the part, byte 1 is `03`, byte 2 is `40` if more parts follow and `00` for single/last. Bytes 8–10 are `AA BB 06`; `AA BB 07` identifies save data. For each block the first `$2000` payload bytes populate odd offsets and the second `$2000` populate even offsets. Each half is consumed in order. | \[4\], \[5\], \[6\]
//! Headerless or nonstandard SMD | If raw signatures are absent, look for `EA` and `SG` in the first block at payload offsets `$0080` and `$2080` respectively, with a whole block payload. With a prefix the file offsets are `$0280` and `$2280`. An explicit format override resolves ambiguous images and variants missing the marker. | \[4\], \[5\]
//! Split SMD | Decode the parts independently in declared order and concatenate their payloads. Require a complete part chain, with whole blocks per part. Header count is a validation hint where the historical format can express the length. | \[6\] (chain validation is project policy)
//! Legacy `.mdx` | Genesis Plus GX's MDX cartridge convention discards the first four and final one bytes, then XORs each payload byte with `$40`. Require explicit selection or suffix plus validation. Optical data uses separate media handling. | \[5\]
//!```
//!
//! Treat malformed identified containers as format errors and leave ambiguous raw
//! payloads available through an override. ZIP or other open archive wrappers
//! carry named payloads and have independent validation, ordering and member
//! selection. A wrapper does not select a board. Combined or split-chip files
//! can specify segment order, lane and decode in metadata. An unrecognized
//! open format is a loader gap, tracked in [U-0166]. The detector/ambiguity policy is a
//! project choice. Two detector details are adopted: the 512-byte prefix is stripped only
//! when a probe then succeeds (`SEGA`/`ESAG` at the shifted `$100`, or the
//! interleaved `EA`/`SG` pair at the shifted offsets), never on length
//! alone; and an image shorter than 1 KiB is mirror-padded to 1 KiB before
//! probing, by mirroring rather than zero-fill (\[4\]). How a
//! non-power-of-two image reads above twice its size is D12 /
//! [U-0261].
//!
//!
//! # Known unknowns
//!
//! - [U-0166] — SMD lane order and copier variants.
//! - [U-0261] — how a non-power-of-two image reads above twice its size.
//! - [U-0018] — generic fallback for missing or bad board metadata.
//!
//! # References
//!
//! 1. Header and external RAM convention, development board word writes | [Sega Genesis Software Manual](https://segaretro.org/images/9/95/GenesisSoftwareManual.pdf), 1991/07/09 reference 229 “Cartridge,” §§1–3 pp. 1–3 and 02/20/92 S-W revision p. 86. Territory extensions: ref: Genesis-Plus-GX@2499cd3:core/loadrom.c:1078–1117 | `official` for the manual fields, `single-source` for latter parser conventions
//!
//! 2. Connector wiring and access selects | [Melair cartridge pinout](https://mrmelair.com/2019/01/17/sega-megadrive-genesis-cartridge-pinout/), [ChN cartridge build and pinout](https://www.chn-dev.net/Projects/MultiConsoleCopier/), Sega MDII service manuals 001, 001-2, 001-3 schematics for board connections | `single-source` for select windows and timing interpretation
//!
//! 3. TMSS boot cartridge read and distinction between console and metadata | Sega Genesis Technical Bulletin #18 and [Plutiedev ROM header](https://www.plutiedev.com/rom-header), System Type; [MegaDrive Wiki, TMSS](https://md.railgun.works/index.php?title=Trademark_Security_System) | `official` for requirement, `single-source` for read observation
//!
//! 4. Loader transforms including SMD lane order and signature | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:662–753 | `single-source` for detection
//!
//! 5. SMD lane order, alternate suffixes, MDX and detection | ref: Genesis-Plus-GX@2499cd3:core/loadrom.c:202–282, 639–682; ref: PicoDrive@91a378c:pico/cart.c:23, 692–710, 799–817 | `consensus` for lane conversion in Genesis Plus GX and jgenesis, `single-source` for MDX
//!
//! 6. SMD prefix and part metadata | [Charles MacDonald, Super Magic Drive file format information](https://www.neperos.com/article/pidmogc7910c284e), §1, format verified on a physical copier | `hw-measured` for the header; see D7 for the lane-example conflict
//!
//! 7. SRAM header corrections, fill choices, other flash convention | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sram.c:48–155 | `single-source`
//!
//! 8. Sega mapper and lock-on implementation | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1223–1329, 2287–2314 | `single-source`
//!
//! 9. EEPROM part and board map, phase and generic lane wrappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_i2c.c:65–155, 178–264, 286–618, 623–890; [author's Genesis Serial EEPROM notes](https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf) | `single-source` for PCB/part mapping
//!
//! 10. Full-byte selector, identity startup and mapping detection in jgenesis | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:123–217 | `single-source`
//!
//! 11. Header-derived lane ranges and save evidence, lock-on metadata | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external.rs:12–112; ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:72–124 | `single-source`
//!
//! [U-0018]: archived source
//! [U-0166]: archived source
//! [U-0261]: archived source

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
/// (crates/top-cart/src/lib.rs, ROM header, S1).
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
    /// The territory field, `$1F0–$1FF` (crates/top-cart/src/lib.rs, ROM header, S1).
    #[must_use]
    pub fn territory(self) -> &'a [u8] {
        &self.bytes[0x1f0..0x200]
    }
    /// The territories the territory field declares, for display and for
    /// the host's automatic console choice. The board never reads this field, and a console's territory is its
    /// configured hardware (crates/top-cart/src/lib.rs, loader correction 5).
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

    /// The flash board of an `FL` declaration, when its save area is a whole
    /// number of words in the first 4 MiB. The loader does not select it on its
    /// own (`crates/top-cart/src/flash.rs`, rule 2).
    #[must_use]
    pub fn flash_save(self) -> Option<crate::Flash> {
        let (start, end) = self.save_range();
        (&self.bytes[0x1b0..0x1b2] == b"FL"
            && start % 2 == 0
            && end % 2 == 1
            && start < end
            && end < 0x40_0000)
            .then(|| crate::Flash::s29gl064n(start, end))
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
