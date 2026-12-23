// SPDX-License-Identifier: MPL-2.0
//! The variable parts of an E32 image: import section, relocation sections, export directory.
//!
//! Every layout here is recalled with lower confidence than the header (crate header,
//! quirk 4; U-5320). The readers are bounds-checked and keep the raw words, so that a wrong
//! assumption shows up as an error or as odd data, never as a silent mislink.

use alloc::vec::Vec;

use crate::image::Header;
use crate::{ImageError, Section, position, u16_at, u32_at};

/// One imported DLL as the import section lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportBlock {
    /// Offset of the zero-terminated library name, from the start of the import section.
    pub name_offset: u32,
    /// The words that follow the count. Their meaning in this OS generation is not verified
    /// (a copy of the ordinals, or positions of the slots): U-5320. The ordinals themselves
    /// are read from the import address table with [`import_slots`].
    pub entries: Vec<u32>,
}

/// The import section: a size word, then one block per imported DLL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSection {
    /// The first word of the section, taken to be its size in bytes.
    pub size: u32,
    pub blocks: Vec<ImportBlock>,
}

impl ImportSection {
    /// Read the import section of an image whose header is `header`.
    ///
    /// Assumed layout: size word; then, `dll_ref_count` times, a name offset, an entry count
    /// and that many words.
    ///
    /// # Errors
    ///
    /// [`ImageError::Truncated`] when the file ends inside the section, which is also how a
    /// wrong entry count shows.
    pub fn parse(bytes: &[u8], header: &Header) -> Result<Self, ImageError> {
        let word = |at: usize| u32_at(bytes, at).ok_or(ImageError::Truncated(Section::Import));
        let base = position(header.import_offset, Section::Import)?;
        let size = word(base)?;
        let mut cursor = base.saturating_add(4);
        let mut blocks = Vec::new();
        for _ in 0..header.dll_ref_count {
            let name_offset = word(cursor)?;
            let count = word(cursor.saturating_add(4))?;
            cursor = cursor.saturating_add(8);
            let mut entries = Vec::new();
            for _ in 0..count {
                entries.push(word(cursor)?);
                cursor = cursor.saturating_add(4);
            }
            blocks.push(ImportBlock {
                name_offset,
                entries,
            });
        }
        Ok(Self { size, blocks })
    }
}

/// The zero-terminated name of an imported DLL, without the terminator; `None` when the
/// offset is outside the file or no terminator follows.
#[must_use]
pub fn import_name<'a>(bytes: &'a [u8], header: &Header, block: &ImportBlock) -> Option<&'a [u8]> {
    let base = usize::try_from(header.import_offset).ok()?;
    let start = base.checked_add(usize::try_from(block.name_offset).ok()?)?;
    let tail = bytes.get(start..)?;
    let len = tail.iter().position(|&byte| byte == 0)?;
    tail.get(..len)
}

/// A library name of the form `STEM[xxxxxxxx].EXT`, where the bracket holds the third UID of
/// the library in hexadecimal (recalled). Names without a bracket are accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DllName<'a> {
    /// The name up to the bracket, or up to the first dot when there is no bracket.
    pub stem: &'a [u8],
    /// The UID in the bracket, when present and well formed.
    pub uid3: Option<u32>,
}

impl<'a> DllName<'a> {
    #[must_use]
    pub fn parse(raw: &'a [u8]) -> Self {
        let open = raw.iter().position(|&byte| byte == b'[');
        let close = raw.iter().position(|&byte| byte == b']');
        match (open, close) {
            (Some(open), Some(close)) if close > open => {
                let uid3 = raw
                    .get(open + 1..close)
                    .and_then(|hex| core::str::from_utf8(hex).ok())
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok());
                Self {
                    stem: raw.get(..open).unwrap_or(raw),
                    uid3,
                }
            }
            _ => {
                let dot = raw
                    .iter()
                    .position(|&byte| byte == b'.')
                    .unwrap_or(raw.len());
                Self {
                    stem: raw.get(..dot).unwrap_or(raw),
                    uid3: None,
                }
            }
        }
    }
}

/// Read `count` consecutive slots of the import address table, starting `skip` slots in.
/// Before loading, each slot holds the ordinal of the imported function (recalled). Whether
/// a zero word separates the slots of two libraries is not known (U-5320), so the caller
/// chooses `skip`.
///
/// # Errors
///
/// [`ImageError::Truncated`] when the file ends inside the table.
pub fn import_slots(
    bytes: &[u8],
    header: &Header,
    skip: usize,
    count: usize,
) -> Result<Vec<u32>, ImageError> {
    let table = header.import_address_table()?;
    let mut slots = Vec::new();
    for index in skip..skip.saturating_add(count) {
        let at = table.saturating_add(index.saturating_mul(4));
        slots.push(u32_at(bytes, at).ok_or(ImageError::Truncated(Section::Code))?);
    }
    Ok(slots)
}

/// Read the export directory: one word per export, ordinal N at index N - 1. Whether a word
/// is an offset in the code section or a linked address is not verified (U-5320).
///
/// # Errors
///
/// [`ImageError::Truncated`] when the file ends inside the directory.
pub fn export_directory(bytes: &[u8], header: &Header) -> Result<Vec<u32>, ImageError> {
    let base = position(header.export_dir_offset, Section::ExportDirectory)?;
    let mut exports = Vec::new();
    let mut cursor = base;
    for _ in 0..header.export_dir_count {
        let word = u32_at(bytes, cursor).ok_or(ImageError::Truncated(Section::ExportDirectory))?;
        exports.push(word);
        cursor = cursor.saturating_add(4);
    }
    Ok(exports)
}

/// What a relocation entry asks for, from its top four bits (recalled).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelocKind {
    /// 0: filler that keeps a block a multiple of four bytes.
    Padding,
    /// 1: the word points into the code section.
    Text,
    /// 2: the word points into the data section.
    Data,
    /// 3: the loader decides from the value of the word.
    Inferred,
    /// Any other value, kept for the report.
    Other(u16),
}

/// One relocation: a kind and a twelve-bit offset inside the block's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RelocEntry {
    pub kind: RelocKind,
    pub offset: u16,
}

impl RelocEntry {
    #[must_use]
    pub const fn from_raw(raw: u16) -> Self {
        let kind = match raw >> 12 {
            0 => RelocKind::Padding,
            1 => RelocKind::Text,
            2 => RelocKind::Data,
            3 => RelocKind::Inferred,
            other => RelocKind::Other(other),
        };
        Self {
            kind,
            offset: raw & 0x0FFF,
        }
    }
}

/// The relocations of one 4 KiB page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelocBlock {
    /// Offset of the page inside the section being relocated.
    pub page_offset: u32,
    pub entries: Vec<RelocEntry>,
}

/// A relocation section: size, number of relocations, then blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelocSection {
    pub size: u32,
    pub count: u32,
    pub blocks: Vec<RelocBlock>,
}

impl RelocSection {
    /// Read the relocation section at file offset `section_offset` (one of the two header
    /// fields). `section` names it in errors. A zero offset means the image has none.
    ///
    /// Assumed layout: a size word and a count word; then blocks of a page offset, a block
    /// size that includes those two words, and sixteen-bit entries. Reading stops when
    /// `count` entries other than padding have been seen; whether the count excludes padding
    /// is itself assumed (U-5320).
    ///
    /// # Errors
    ///
    /// [`ImageError::Truncated`] when the file ends inside the section and
    /// [`ImageError::Malformed`] when a block is shorter than its own header.
    pub fn parse(
        bytes: &[u8],
        section_offset: u32,
        section: Section,
    ) -> Result<Option<Self>, ImageError> {
        if section_offset == 0 {
            return Ok(None);
        }
        let word = |at: usize| u32_at(bytes, at).ok_or(ImageError::Truncated(section));
        let base = position(section_offset, section)?;
        let size = word(base)?;
        let count = word(base.saturating_add(4))?;
        let mut cursor = base.saturating_add(8);
        let mut seen: u32 = 0;
        let mut blocks = Vec::new();
        while seen < count {
            let page_offset = word(cursor)?;
            let block_size = position(word(cursor.saturating_add(4))?, section)?;
            if block_size < 8 {
                return Err(ImageError::Malformed(section));
            }
            let mut entries = Vec::new();
            let mut at = cursor.saturating_add(8);
            let end = cursor.saturating_add(block_size);
            while at.saturating_add(2) <= end {
                let raw = u16_at(bytes, at).ok_or(ImageError::Truncated(section))?;
                let entry = RelocEntry::from_raw(raw);
                if entry.kind != RelocKind::Padding {
                    seen = seen.saturating_add(1);
                }
                entries.push(entry);
                at = at.saturating_add(2);
            }
            blocks.push(RelocBlock {
                page_offset,
                entries,
            });
            cursor = end;
        }
        Ok(Some(Self {
            size,
            count,
            blocks,
        }))
    }
}
