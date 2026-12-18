// SPDX-License-Identifier: MPL-2.0
//! The ELF loader (header sections 1 to 3): the header and section checks, the segment
//! layout, symbol resolution, relocations, initialisation arrays and the entry. It works on
//! the pristine image and never modifies it, so a reset relinks from scratch.

use alloc::{string::String, vec, vec::Vec};
use core::fmt;

use super::host;

/// Base address and capacity of the text segment (header section 3).
pub(super) const TEXT_BASE: u32 = 0x0010_0000;
const TEXT_CAP: u64 = 0x10_0000;
/// Base address and capacity of the data and bss segment.
pub(super) const DATA_BASE: u32 = 0x0020_0000;
const DATA_CAP: u64 = 0x8_0000;
/// Base address and capacity of the read-only data segment.
pub(super) const RODATA_BASE: u32 = 0x0030_0000;
const RODATA_CAP: u64 = 0x8_0000;
/// Granularity of every mapped region.
pub(super) const PAGE: usize = 4096;

const HEADER_LEN: usize = 52;
const SECTION_LEN: usize = 40;
const SYMBOL_LEN: usize = 16;

const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_RELA: u32 = 4;
const SHT_NOBITS: u32 = 8;
const SHT_REL: u32 = 9;
const SHT_INIT_ARRAY: u32 = 14;
const SHT_PREINIT_ARRAY: u32 = 16;
const SHT_NULL: u32 = 0;

const SHF_WRITE: u32 = 1;
const SHF_ALLOC: u32 = 2;
const SHF_EXECINSTR: u32 = 4;

const SHN_UNDEF: u16 = 0;
const SHN_ABS: u16 = 0xfff1;
const SHN_RESERVED: u16 = 0xff00;

const STB_WEAK: u8 = 2;
const STT_FUNC: u8 = 2;

pub(super) const R_ARM_ABS32: u32 = 2;
pub(super) const R_ARM_REL32: u32 = 3;
pub(super) const R_ARM_THM_CALL: u32 = 10;
pub(super) const R_ARM_THM_JUMP24: u32 = 30;
pub(super) const R_ARM_TARGET1: u32 = 38;
pub(super) const R_ARM_THM_MOVW_ABS_NC: u32 = 47;
pub(super) const R_ARM_THM_MOVT_ABS: u32 = 48;

/// A loaded segment, named by the typed errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Executable sections.
    Text,
    /// Writable sections and `.bss`.
    Data,
    /// Read-only data.
    Rodata,
}

/// Why an image cannot start (header section 8). A load error carries no partial image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElfError {
    /// Not the hardware's header: ELF32, little endian, `ET_REL`, `EM_ARM`.
    NotElf,
    /// An offset, size or string table reaches past the file.
    Truncated,
    /// No `SHT_SYMTAB` section.
    NoSymbolTable,
    /// No usable `elf_main` or `main`.
    NoEntry,
    /// A symbol in `SHN_COMMON` or another reserved section, or in a section that is not loaded.
    UnsupportedSymbol,
    /// A relocation names an undefined symbol the host table lacks.
    UnresolvedSymbol(String),
    /// A relocation type (or an instruction at its place) the loader does not apply.
    UnsupportedRelocation(u32),
    /// A relocation outside its section, or a branch displacement beyond 16 MiB.
    RelocationRange,
    /// A segment overflows its capacity.
    SegmentTooLarge(Segment),
}

impl fmt::Display for ElfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotElf => f.write_str("not a little-endian ELF32 relocatable Arm object"),
            Self::Truncated => f.write_str("ELF image truncated"),
            Self::NoSymbolTable => f.write_str("ELF image has no symbol table"),
            Self::NoEntry => f.write_str("ELF image has no Thumb elf_main or main"),
            Self::UnsupportedSymbol => f.write_str("ELF symbol in an unsupported section"),
            Self::UnresolvedSymbol(name) => write!(f, "ELF symbol {name} is unresolved"),
            Self::UnsupportedRelocation(kind) => {
                write!(f, "ELF relocation type {kind} unsupported")
            }
            Self::RelocationRange => f.write_str("ELF relocation out of range"),
            Self::SegmentTooLarge(segment) => write!(f, "ELF {segment:?} segment too large"),
        }
    }
}

impl core::error::Error for ElfError {}

/// What the loader may accept beyond tier T0 (header section 2.3, note 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadOptions {
    /// Accept `MOVW` and `MOVT` relocations, which only `Armv7-M` objects contain.
    pub tier1: bool,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self { tier1: true }
    }
}

/// A linked program: the three segments, the entry and the initialisation function list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    /// Text, padded to a multiple of 4 KiB.
    pub text: Vec<u8>,
    /// Initial data and zeroed bss, padded to a multiple of 4 KiB (at least one page).
    pub data: Vec<u8>,
    /// Read-only data, padded to a multiple of 4 KiB.
    pub rodata: Vec<u8>,
    /// Address of `elf_main` or `main`, bit 0 set.
    pub entry: u32,
    /// Pre-init pointers then init pointers, in section order, as stored in the arrays.
    pub init: Vec<u32>,
    /// How many leading entries of `init` come from pre-init arrays.
    pub preinit: usize,
}

#[derive(Clone, Copy)]
struct Section {
    kind: u32,
    flags: u32,
    offset: u32,
    size: u32,
    link: u32,
    info: u32,
    align: u32,
}

#[derive(Clone, Copy)]
struct Place {
    segment: Segment,
    /// Offset inside the segment buffer.
    offset: usize,
    size: usize,
    /// The section is `SHF_EXECINSTR` and `SHT_PROGBITS`.
    code: bool,
}

#[derive(Clone, Copy)]
struct Symbol {
    name: u32,
    value: u32,
    info: u8,
    shndx: u16,
}

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

const fn base_of(segment: Segment) -> u32 {
    match segment {
        Segment::Text => TEXT_BASE,
        Segment::Data => DATA_BASE,
        Segment::Rodata => RODATA_BASE,
    }
}

const fn capacity_of(segment: Segment) -> u64 {
    match segment {
        Segment::Text => TEXT_CAP,
        Segment::Data => DATA_CAP,
        Segment::Rodata => RODATA_CAP,
    }
}

const fn index_of(segment: Segment) -> usize {
    match segment {
        Segment::Text => 0,
        Segment::Data => 1,
        Segment::Rodata => 2,
    }
}

fn contents_of<'a>(bytes: &'a [u8], section: &Section) -> &'a [u8] {
    if section.kind == SHT_NOBITS || section.kind == SHT_NULL {
        return &[];
    }
    &bytes[section.offset as usize..][..section.size as usize]
}

fn loaded(section: &Section) -> bool {
    section.flags & SHF_ALLOC != 0
        && matches!(
            section.kind,
            SHT_PROGBITS | SHT_NOBITS | SHT_INIT_ARRAY | SHT_PREINIT_ARRAY
        )
}

fn classify(section: &Section) -> Segment {
    if section.flags & SHF_EXECINSTR != 0 {
        Segment::Text
    } else if section.flags & SHF_WRITE != 0 {
        Segment::Data
    } else {
        Segment::Rodata
    }
}

/// Whether the leading bytes are the header of an image this loader reads.
#[must_use]
pub fn header_ok(image: &[u8]) -> bool {
    image.len() >= HEADER_LEN
        && image.starts_with(b"\x7fELF\x01\x01\x01")
        && le16(image, 16) == 1
        && le16(image, 18) == 40
        && le32(image, 20) == 1
}

/// Reads the string at `offset` of the string table, up to its terminator.
fn string(table: &[u8], offset: u32) -> &[u8] {
    let start = (offset as usize).min(table.len());
    let tail = &table[start..];
    let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
    &tail[..end]
}

struct Image<'a> {
    bytes: &'a [u8],
    sections: Vec<Section>,
    symbols: Vec<Symbol>,
    strings: &'a [u8],
    places: Vec<Option<Place>>,
    buffers: [Vec<u8>; 3],
    options: LoadOptions,
}

/// Links `image` into the fixed segment map.
///
/// # Errors
/// Every [`ElfError`], with no partial result.
pub fn link(image: &[u8], options: LoadOptions) -> Result<Linked, ElfError> {
    if image.len() < 4 || &image[..4] != b"\x7fELF" {
        return Err(ElfError::NotElf);
    }
    if image.len() < HEADER_LEN {
        return Err(ElfError::Truncated);
    }
    if !header_ok(image) {
        return Err(ElfError::NotElf);
    }
    let mut img = Image {
        bytes: image,
        sections: Vec::new(),
        symbols: Vec::new(),
        strings: &[],
        places: Vec::new(),
        buffers: [Vec::new(), Vec::new(), Vec::new()],
        options,
    };
    img.read_sections()?;
    img.read_symbols()?;
    img.layout()?;
    img.fill();
    img.relocate()?;
    let (init, preinit) = img.init_functions()?;
    let entry = img.entry()?;
    let [mut text, mut data, mut rodata] = img.buffers;
    for buffer in [&mut text, &mut data, &mut rodata] {
        buffer.resize(buffer.len().div_ceil(PAGE) * PAGE, 0);
    }
    if data.is_empty() {
        data.resize(PAGE, 0);
    }
    Ok(Linked {
        text,
        data,
        rodata,
        entry,
        init,
        preinit,
    })
}

impl<'a> Image<'a> {
    fn read_sections(&mut self) -> Result<(), ElfError> {
        let bytes = self.bytes;
        let offset = u64::from(le32(bytes, 32));
        let entry_size = u64::from(le16(bytes, 46));
        let count = u64::from(le16(bytes, 48));
        let names = usize::from(le16(bytes, 50));
        if count == 0 {
            return Ok(());
        }
        if entry_size < SECTION_LEN as u64 || offset + entry_size * count > bytes.len() as u64 {
            return Err(ElfError::Truncated);
        }
        if names >= count as usize {
            return Err(ElfError::Truncated);
        }
        for index in 0..count {
            let at = (offset + entry_size * index) as usize;
            let section = Section {
                kind: le32(bytes, at + 4),
                flags: le32(bytes, at + 8),
                offset: le32(bytes, at + 16),
                size: le32(bytes, at + 20),
                link: le32(bytes, at + 24),
                info: le32(bytes, at + 28),
                align: le32(bytes, at + 32),
            };
            if section.kind != SHT_NULL
                && section.kind != SHT_NOBITS
                && u64::from(section.offset) + u64::from(section.size) > bytes.len() as u64
            {
                return Err(ElfError::Truncated);
            }
            self.sections.push(section);
        }
        Ok(())
    }

    fn contents(&self, section: &Section) -> &'a [u8] {
        contents_of(self.bytes, section)
    }

    fn read_symbols(&mut self) -> Result<(), ElfError> {
        let table = self
            .sections
            .iter()
            .find(|s| s.kind == SHT_SYMTAB)
            .copied()
            .ok_or(ElfError::NoSymbolTable)?;
        let strings = self
            .sections
            .get(table.link as usize)
            .copied()
            .ok_or(ElfError::Truncated)?;
        let strings = self.contents(&strings);
        if strings.last() != Some(&0) {
            return Err(ElfError::Truncated);
        }
        let raw = self.contents(&table);
        if raw.len() % SYMBOL_LEN != 0 {
            return Err(ElfError::Truncated);
        }
        self.symbols = raw
            .chunks_exact(SYMBOL_LEN)
            .map(|entry| Symbol {
                name: le32(entry, 0),
                value: le32(entry, 4),
                info: entry[12],
                shndx: le16(entry, 14),
            })
            .collect();
        self.strings = strings;
        Ok(())
    }

    fn layout(&mut self) -> Result<(), ElfError> {
        let mut cursor = [0_u64; 3];
        self.places = vec![None; self.sections.len()];
        for bss_pass in [false, true] {
            for (index, section) in self.sections.iter().enumerate() {
                if !loaded(section) || (section.kind == SHT_NOBITS) != bss_pass {
                    continue;
                }
                let segment = classify(section);
                let slot = index_of(segment);
                let align = u64::from(section.align.max(1));
                let start = cursor[slot].div_ceil(align) * align;
                let end = start + u64::from(section.size);
                if end > capacity_of(segment) {
                    return Err(ElfError::SegmentTooLarge(segment));
                }
                cursor[slot] = end;
                self.places[index] = Some(Place {
                    segment,
                    offset: start as usize,
                    size: section.size as usize,
                    code: segment == Segment::Text && section.kind == SHT_PROGBITS,
                });
            }
        }
        for (buffer, used) in self.buffers.iter_mut().zip(cursor) {
            *buffer = vec![0; used as usize];
        }
        Ok(())
    }

    fn fill(&mut self) {
        for index in 0..self.sections.len() {
            let section = self.sections[index];
            let Some(place) = self.places[index] else {
                continue;
            };
            if section.kind == SHT_NOBITS {
                continue;
            }
            let (from, size) = (section.offset as usize, section.size as usize);
            let to = &mut self.buffers[index_of(place.segment)][place.offset..][..size];
            to.copy_from_slice(&self.bytes[from..from + size]);
        }
    }

    fn name(&self, symbol: &Symbol) -> &[u8] {
        string(self.strings, symbol.name)
    }

    /// The address of symbol `index` and whether it is a Thumb function.
    fn resolve(&self, index: usize) -> Result<(u32, bool), ElfError> {
        let symbol = *self.symbols.get(index).ok_or(ElfError::Truncated)?;
        let kind = symbol.info & 15;
        let function = |value: u32| (value, kind == STT_FUNC && value & 1 == 1);
        match symbol.shndx {
            SHN_UNDEF => {
                if index == 0 {
                    return Ok((0, false));
                }
                if let Some(found) = host::symbol(self.name(&symbol)) {
                    return Ok(found);
                }
                if symbol.info >> 4 == STB_WEAK {
                    return Ok((0, false));
                }
                let name = String::from_utf8_lossy(self.name(&symbol)).into_owned();
                Err(ElfError::UnresolvedSymbol(name))
            }
            SHN_ABS => Ok(function(symbol.value)),
            shndx if shndx >= SHN_RESERVED => Err(ElfError::UnsupportedSymbol),
            shndx => {
                let place = self
                    .places
                    .get(usize::from(shndx))
                    .copied()
                    .flatten()
                    .ok_or(ElfError::UnsupportedSymbol)?;
                let base = base_of(place.segment).wrapping_add(place.offset as u32);
                Ok(function(base.wrapping_add(symbol.value)))
            }
        }
    }

    fn relocate(&mut self) -> Result<(), ElfError> {
        for index in 0..self.sections.len() {
            let section = self.sections[index];
            let explicit = match section.kind {
                SHT_REL => false,
                SHT_RELA => true,
                _ => continue,
            };
            let Some(target) = self.places.get(section.info as usize).copied().flatten() else {
                continue;
            };
            let array = matches!(
                self.sections[section.info as usize].kind,
                SHT_INIT_ARRAY | SHT_PREINIT_ARRAY
            );
            let entry = if explicit { 12 } else { 8 };
            let raw = self.contents(&section).to_vec();
            if raw.len() % entry != 0 {
                return Err(ElfError::Truncated);
            }
            for record in raw.chunks_exact(entry) {
                let (offset, info) = (le32(record, 0) as usize, le32(record, 4));
                let addend = explicit.then(|| le32(record, 8));
                self.apply(target, offset, info, addend, array)?;
            }
        }
        Ok(())
    }

    fn apply(
        &mut self,
        target: Place,
        offset: usize,
        info: u32,
        explicit: Option<u32>,
        array: bool,
    ) -> Result<(), ElfError> {
        let kind = info & 0xff;
        let supported = match kind {
            R_ARM_ABS32 | R_ARM_TARGET1 => true,
            R_ARM_REL32 | R_ARM_THM_CALL | R_ARM_THM_JUMP24 => !array,
            R_ARM_THM_MOVW_ABS_NC | R_ARM_THM_MOVT_ABS => !array && self.options.tier1,
            _ => false,
        };
        if !supported {
            return Err(ElfError::UnsupportedRelocation(kind));
        }
        if offset + 4 > target.size {
            return Err(ElfError::RelocationRange);
        }
        let (symbol, thumb) = self.resolve((info >> 8) as usize)?;
        let place = base_of(target.segment).wrapping_add((target.offset + offset) as u32);
        let at = target.offset + offset;
        let buffer = &mut self.buffers[index_of(target.segment)];
        let word = u32::from_le_bytes([buffer[at], buffer[at + 1], buffer[at + 2], buffer[at + 3]]);
        let t = u32::from(thumb);
        match kind {
            R_ARM_ABS32 | R_ARM_TARGET1 => {
                let addend = explicit.unwrap_or(word);
                let value = symbol.wrapping_add(addend) | t;
                buffer[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            R_ARM_REL32 => {
                let addend = explicit.unwrap_or(word);
                let value = (symbol.wrapping_add(addend) | t).wrapping_sub(place);
                buffer[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            R_ARM_THM_CALL | R_ARM_THM_JUMP24 => {
                let first = u16::from_le_bytes([buffer[at], buffer[at + 1]]);
                let second = u16::from_le_bytes([buffer[at + 2], buffer[at + 3]]);
                let branch = first & 0xf800 == 0xf000 && second & 0xd000 == 0x9000;
                let call = first & 0xf800 == 0xf000 && second & 0xd000 == 0xd000;
                if !(branch || call) {
                    return Err(ElfError::UnsupportedRelocation(kind));
                }
                let field = decode_branch(first, second);
                let addend = explicit.map_or(field, |a| a as i32);
                let distance = i64::from(symbol & !1) + i64::from(addend) - i64::from(place);
                if !(-(1 << 24)..(1 << 24)).contains(&distance) {
                    return Err(ElfError::RelocationRange);
                }
                let (first, second) = encode_branch(first, second, distance as i32);
                buffer[at..at + 2].copy_from_slice(&first.to_le_bytes());
                buffer[at + 2..at + 4].copy_from_slice(&second.to_le_bytes());
            }
            R_ARM_THM_MOVW_ABS_NC | R_ARM_THM_MOVT_ABS => {
                let first = u16::from_le_bytes([buffer[at], buffer[at + 1]]);
                let second = u16::from_le_bytes([buffer[at + 2], buffer[at + 3]]);
                let movt = kind == R_ARM_THM_MOVT_ABS;
                let opcode = if movt { 0xf2c0 } else { 0xf240 };
                if first & 0xfbf0 != opcode || second & 0x8000 != 0 {
                    return Err(ElfError::UnsupportedRelocation(kind));
                }
                let addend = explicit.unwrap_or_else(|| decode_move(first, second));
                let value = symbol.wrapping_add(addend);
                let half = if movt { value >> 16 } else { value | t };
                let (first, second) = encode_move(first, second, half & 0xffff);
                buffer[at..at + 2].copy_from_slice(&first.to_le_bytes());
                buffer[at + 2..at + 4].copy_from_slice(&second.to_le_bytes());
            }
            _ => unreachable!("supported types are listed above"),
        }
        Ok(())
    }

    fn init_functions(&self) -> Result<(Vec<u32>, usize), ElfError> {
        let mut list = Vec::new();
        let mut preinit = 0;
        for kind in [SHT_PREINIT_ARRAY, SHT_INIT_ARRAY] {
            for (index, section) in self.sections.iter().enumerate() {
                let Some(place) = self.places[index].filter(|_| section.kind == kind) else {
                    continue;
                };
                if place.size % 4 != 0 {
                    return Err(ElfError::Truncated);
                }
                let buffer = &self.buffers[index_of(place.segment)][place.offset..][..place.size];
                list.extend(buffer.chunks_exact(4).map(|word| le32(word, 0)));
            }
            if kind == SHT_PREINIT_ARRAY {
                preinit = list.len();
            }
        }
        Ok((list, preinit))
    }

    fn entry(&self) -> Result<u32, ElfError> {
        let find = |wanted: &[u8]| {
            let named = |symbol: &&Symbol| symbol.shndx != SHN_UNDEF && self.name(symbol) == wanted;
            self.symbols
                .iter()
                .enumerate()
                .filter(|(_, symbol)| named(symbol))
                .map(|(index, _)| index)
                .next()
        };
        let index = find(b"elf_main").or_else(|| find(b"main"));
        let index = index.ok_or(ElfError::NoEntry)?;
        let shndx = usize::from(self.symbols[index].shndx);
        let code = self
            .places
            .get(shndx)
            .copied()
            .flatten()
            .is_some_and(|place| place.code);
        if !code {
            return Err(ElfError::NoEntry);
        }
        let (value, _) = self.resolve(index).map_err(|_| ElfError::NoEntry)?;
        if value & 1 == 0 {
            return Err(ElfError::NoEntry);
        }
        Ok(value)
    }
}

/// The signed byte displacement held by a `BL` or `B.W` (Armv7-M ARM, `BL` encoding T1).
pub(super) fn decode_branch(first: u16, second: u16) -> i32 {
    let (first, second) = (u32::from(first), u32::from(second));
    let s = first >> 10 & 1;
    let j1 = second >> 13 & 1;
    let j2 = second >> 11 & 1;
    let i1 = !(j1 ^ s) & 1;
    let i2 = !(j2 ^ s) & 1;
    let field = s << 24 | i1 << 23 | i2 << 22 | (first & 0x3ff) << 12 | (second & 0x7ff) << 1;
    ((field << 7) as i32) >> 7
}

/// Re-encodes `distance` into the branch, keeping the instruction's own opcode bits.
pub(super) fn encode_branch(first: u16, second: u16, distance: i32) -> (u16, u16) {
    let d = distance as u32;
    let s = d >> 24 & 1;
    let i1 = d >> 23 & 1;
    let i2 = d >> 22 & 1;
    let j1 = !(i1 ^ s) & 1;
    let j2 = !(i2 ^ s) & 1;
    let first = (u32::from(first) & 0xf800) | s << 10 | (d >> 12 & 0x3ff);
    let second = (u32::from(second) & 0xd000) | j1 << 13 | j2 << 11 | (d >> 1 & 0x7ff);
    (first as u16, second as u16)
}

/// The 16-bit immediate of a `MOVW` or `MOVT` (encoding T3: `imm4:i:imm3:imm8`).
pub(super) fn decode_move(first: u16, second: u16) -> u32 {
    let (first, second) = (u32::from(first), u32::from(second));
    (first & 0xf) << 12 | (first >> 10 & 1) << 11 | (second >> 12 & 7) << 8 | (second & 0xff)
}

/// Re-encodes the immediate, keeping the opcode and `Rd`.
pub(super) fn encode_move(first: u16, second: u16, value: u32) -> (u16, u16) {
    let first = (u32::from(first) & 0xfbf0) | (value >> 12 & 0xf) | (value >> 11 & 1) << 10;
    let second = (u32::from(second) & 0x8f00) | (value >> 8 & 7) << 12 | (value & 0xff);
    (first as u16, second as u16)
}
