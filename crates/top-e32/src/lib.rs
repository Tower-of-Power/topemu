// SPDX-License-Identifier: MPL-2.0
//! Symbian E32 image: the executable and DLL file format of the first-generation kernel (EKA1).
//!
//! # Used in
//!
//! - Nokia N-Gage and N-Gage QD (Symbian OS 6.1): every game executable, every game DLL and
//!   every system library is an E32 image. Family `ngage`, plan `docs/research/ngage/plan.md`,
//!   tickets E-01 and E-03 to E-06.
//!
//! # Overview
//!
//! An image is a fixed header followed by a code section (text, then the import address
//! table, then the export directory), an optional data section, an import section and two
//! relocation sections. Images link to other images **by ordinal only**: the import section
//! names each library and the import address table holds one ordinal per imported function,
//! which the loader replaces with an address. All words are little-endian.
//!
//! This crate holds the structures and a bounds-checked reader. It does not load, relocate or
//! link: that is loader policy and belongs to the operating-system crate.
//!
//! # File map
//!
//! ```text
//! offset  field                      offset  field
//! 0x00    UID 1 (kind of image)      0x44    BSS size
//! 0x04    UID 2                      0x48    entry point (offset in code)
//! 0x08    UID 3 (identity)           0x4C    code base (linked address)
//! 0x0C    UID checksum               0x50    data base (linked address)
//! 0x10    signature "EPOC"           0x54    number of imported DLLs
//! 0x14    CPU                        0x58    export directory offset
//! 0x18    code checksum              0x5C    export directory count
//! 0x1C    data checksum              0x60    text size
//! 0x20    tool version               0x64    code offset
//! 0x24    time (64 bits)             0x68    data offset
//! 0x2C    flags                      0x6C    import offset
//! 0x30    code size                  0x70    code relocation offset
//! 0x34    data size                  0x74    data relocation offset
//! 0x38    heap minimum               0x78    priority
//! 0x3C    heap maximum               0x7C    end of header
//! 0x40    stack size
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The header is 0x7C bytes and the CPU field holds 0x1000 for x86 and 0x2000 for ARM
//!    \[1] (`single-source`, read as a search excerpt).
//! 2. Every other field position above is **recalled** by the author of the research note and
//!    was not read from a document in that session \[2]. It is a lead, not a specification:
//!    U-5320 asks for the check. For that reason [`Header::parse`] rejects only what cannot be
//!    an image at all (too short, wrong signature); it does not judge field values.
//! 3. The meaning of the flag bits (bit 0 DLL, bit 1 no entry-point calls, bit 2 fixed
//!    address) is recalled \[2].
//! 4. The import section, the relocation blocks and the export directory layouts in
//!    [`sections`] are recalled with lower confidence \[2]. Each reader says which rule it
//!    assumes.
//! 5. Images of this OS version are not compressed \[2] (recalled).
//! 6. The UID checksum algorithm is not implemented: it was not sourced (U-5320).
//!
//! # Known unknowns
//!
//! - U-5320: the whole layout, to verify against the conversion tool's documentation and
//!   sample images identified by hash.
//! - U-5390: which ordinals the library imports; [`names::SYSTEM_TABLES`] is empty until the
//!   census and the definition files supply the data.
//!
//! # References
//!
//! 1. Virus Bulletin, September 2005, article on Symbian OS malware (header size, CPU field).
//! 2. `docs/research/ngage/README.md`, section 4 (the recalled layout and its confidence).
//! 3. J. Sales et al., "Symbian OS Internals", Wiley 2005, ch. 10 (the loader; describes the
//!    second-generation format, used only for vocabulary).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod image;
pub mod names;
pub mod sections;

pub use image::{Cpu, Flags, Header, ToolVersion};

/// A part of the file, for error reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Header,
    Code,
    Data,
    Import,
    ExportDirectory,
    CodeRelocation,
    DataRelocation,
}

/// Why a byte string was not accepted as an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageError {
    /// The file ends inside the named part.
    Truncated(Section),
    /// The signature word is not "EPOC"; the value found is carried.
    BadSignature(u32),
    /// A header field places the named part outside the file.
    OutOfBounds(Section),
    /// The named part contradicts itself (for example a relocation block shorter than its
    /// own header).
    Malformed(Section),
}

/// Read a little-endian 32-bit word, or `None` past the end.
pub(crate) fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let raw: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

/// Read a little-endian 16-bit word, or `None` past the end.
pub(crate) fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let raw: [u8; 2] = bytes.get(offset..end)?.try_into().ok()?;
    Some(u16::from_le_bytes(raw))
}

/// Convert a header word to a file position.
pub(crate) fn position(word: u32, section: Section) -> Result<usize, ImageError> {
    usize::try_from(word).map_err(|_| ImageError::OutOfBounds(section))
}
