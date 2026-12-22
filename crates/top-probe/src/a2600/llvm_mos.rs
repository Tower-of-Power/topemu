// SPDX-License-Identifier: MPL-2.0
//! Linked llvm-mos ELF files: the symbol table and the DWARF line table, placed
//! on the 6507's bus and in the cartridge image.
//!
//! The format rules are the numbered quirks in the header of [`super`]
//! (items 12 to 16).

use super::{ImageLayout, MAX_BYTES, MAX_ROWS, Place, WINDOW, source::RawRow};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Display;
use elf::{ElfBytes, abi, endian::AnyEndian};
use gimli::{Dwarf, EndianSlice, RunTimeEndian};

/// `e_machine` of the MOS 6502 back end.
const MACHINE: u16 = crate::symbols::EM_MOS;
/// The bits of a linked address above the 16 the 6507 sees say what a segment is.
const KIND_SHIFT: u32 = 24;
/// Fixed program memory.
const KIND_FIXED: u32 = 0;
/// A switchable ROM bank: its number is in bits 16..24.
const KIND_BANK: u32 = 1;
const MAX_PATH: usize = 4096;

pub(super) struct Parsed {
    pub symbols: Vec<(String, Place)>,
    pub rows: Vec<RawRow>,
    pub warnings: BTreeSet<String>,
}

/// Where a console puts the linked addresses of an ELF file. The ELF and DWARF
/// reading is the same for every MOS 6502 console; only this differs.
pub(crate) trait Placement {
    type Place: Copy;
    /// The place of a symbol's address. `rom` is false for a section with no
    /// bytes in the file.
    fn symbol(&self, vma: u64, rom: bool) -> Option<Self::Place>;
    /// The place of a byte of code. `None` outside cartridge ROM.
    fn code(&self, vma: u64) -> Option<Self::Place>;
}

/// A run of bytes of one source line.
#[allow(clippy::struct_field_names, reason = "`line` is the source line")]
pub(crate) struct Line<P> {
    pub file: String,
    pub line: u32,
    pub place: P,
    pub len: u32,
}

pub(crate) struct Image<P> {
    pub symbols: Vec<(String, P)>,
    pub rows: Vec<Line<P>>,
    pub warnings: BTreeSet<String>,
}

impl Placement for Map {
    type Place = Place;

    fn symbol(&self, vma: u64, rom: bool) -> Option<Place> {
        self.place(vma, rom)
    }

    fn code(&self, vma: u64) -> Option<Place> {
        self.place(vma, true).filter(|place| place.image.is_some())
    }
}

/// Whether `bytes` start an ELF file of the MOS 6502 back end. Nothing else is
/// looked at.
pub(super) fn is_elf(bytes: &[u8]) -> bool {
    // Little-endian 32-bit files, which is what the back end writes.
    bytes.starts_with(b"\x7fELF")
        && bytes.get(4) == Some(&1)
        && bytes.get(5) == Some(&1)
        && bytes
            .get(18..20)
            .is_some_and(|machine| u16::from_le_bytes([machine[0], machine[1]]) == MACHINE)
}

fn message(error: impl Display) -> String {
    error.to_string()
}

/// How the linked addresses of one program map to its image.
struct Map {
    image_len: u32,
    bank_len: u32,
    /// The program has switchable ROM banks, so its fixed part is the last bank.
    banked: bool,
}

impl Map {
    /// The image offset of the byte at linked address `vma`, when it is cartridge
    /// ROM.
    fn image(&self, vma: u64) -> Option<u32> {
        let vma = u32::try_from(vma).ok()?;
        let window = vma & 0xffff;
        if window & WINDOW == 0 {
            return None;
        }
        let offset = match vma >> KIND_SHIFT {
            KIND_FIXED if self.banked => {
                self.image_len.checked_sub(self.bank_len)? + window % self.bank_len
            }
            KIND_FIXED => window % self.image_len,
            KIND_BANK => ((vma >> 16) & 0xff) * self.bank_len + window % self.bank_len,
            _ => return None,
        };
        (offset < self.image_len).then_some(offset)
    }

    fn place(&self, vma: u64, rom: bool) -> Option<Place> {
        let address = u32::try_from(vma).ok()? & 0xffff;
        Some(Place::new(
            address,
            if rom { self.image(vma) } else { None },
        ))
    }
}

pub(super) fn parse(bytes: &[u8], layout: ImageLayout) -> Result<Parsed, String> {
    let image = read(bytes, |banked| Map {
        image_len: layout.image_len.max(1),
        bank_len: layout.bank_len.max(1),
        banked,
    })?;
    Ok(Parsed {
        symbols: image.symbols,
        rows: image
            .rows
            .into_iter()
            .map(|row| RawRow {
                file: row.file,
                line: row.line,
                place: row.place,
                len: row.len,
            })
            .collect(),
        warnings: image.warnings,
    })
}

/// Read a linked llvm-mos ELF file. `placement` is told whether the program
/// loads anything into a switchable bank.
pub(crate) fn read<M: Placement>(
    bytes: &[u8],
    placement: impl FnOnce(bool) -> M,
) -> Result<Image<M::Place>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("file exceeds the debugger's size limit".into());
    }
    if !is_elf(bytes) {
        return Err("not a linked llvm-mos ELF file".into());
    }
    let elf = ElfBytes::<AnyEndian>::minimal_parse(bytes).map_err(message)?;
    if elf.ehdr.e_type != abi::ET_EXEC {
        return Err("expected a linked ELF executable".into());
    }
    let banked = elf.segments().is_some_and(|segments| {
        segments.iter().any(|segment| {
            segment.p_type == abi::PT_LOAD
                && segment.p_filesz != 0
                && segment.p_vaddr >> KIND_SHIFT == u64::from(KIND_BANK)
        })
    });
    let map = placement(banked);
    let mut warnings = BTreeSet::new();
    let symbols = symbols(&elf, &map)?;
    let rows = match lines(&elf, &map) {
        Ok(rows) => rows,
        Err(error) => {
            warnings.insert(format!("source lines not loaded: {error}"));
            Vec::new()
        }
    };
    Ok(Image {
        symbols,
        rows,
        warnings,
    })
}

/// The names of the symbol table: functions and objects first, so that they
/// are what a place is called when an untyped marker shares it.
fn symbols<M: Placement>(
    elf: &ElfBytes<AnyEndian>,
    map: &M,
) -> Result<Vec<(String, M::Place)>, String> {
    let Some((table, names)) = elf.symbol_table().map_err(message)? else {
        return Ok(Vec::new());
    };
    let headers = elf.section_headers().ok_or("the file has no sections")?;
    let mut found = Vec::new();
    for index in 0..table.len() {
        let symbol = table.get(index).map_err(message)?;
        if symbol.st_shndx == abi::SHN_UNDEF
            || symbol.st_shndx >= abi::SHN_LORESERVE
            || !matches!(
                symbol.st_symtype(),
                abi::STT_FUNC | abi::STT_OBJECT | abi::STT_NOTYPE
            )
        {
            continue;
        }
        let section = headers.get(usize::from(symbol.st_shndx)).map_err(message)?;
        if section.sh_flags & u64::from(abi::SHF_ALLOC) == 0 {
            continue;
        }
        let name = names.get(symbol.st_name as usize).map_err(message)?;
        if name.is_empty() || name.starts_with(".L") {
            continue;
        }
        let rom = section.sh_type != abi::SHT_NOBITS;
        let Some(place) = map.symbol(symbol.st_value, rom) else {
            continue;
        };
        let rank = u8::from(symbol.st_symtype() == abi::STT_NOTYPE);
        found.push((rank, index, name.to_string(), place));
    }
    found.sort_by_key(|&(rank, index, ..)| (rank, index));
    Ok(found
        .into_iter()
        .map(|(_, _, name, place)| (name, place))
        .collect())
}

/// A DWARF location: file and line.
type Position = (String, u32);

/// The line table, as rows that each cover the bytes of one run of one line.
fn lines<M: Placement>(elf: &ElfBytes<AnyEndian>, map: &M) -> Result<Vec<Line<M::Place>>, String> {
    if elf
        .section_header_by_name(".debug_line")
        .map_err(message)?
        .is_none()
    {
        return Ok(Vec::new());
    }
    if let (Some(headers), Some(names)) = elf.section_headers_with_strtab().map_err(message)? {
        for header in headers {
            let name = names.get(header.sh_name as usize).map_err(message)?;
            if name.starts_with(".zdebug_")
                || (name.starts_with(".debug_")
                    && header.sh_flags & u64::from(abi::SHF_COMPRESSED) != 0)
            {
                return Err(format!("compressed DWARF ({name}) is unsupported"));
            }
        }
    }
    let endian = match elf.ehdr.endianness {
        AnyEndian::Little => RunTimeEndian::Little,
        AnyEndian::Big => RunTimeEndian::Big,
    };
    let dwarf = Dwarf::load(|id| -> Result<_, String> {
        let bytes = if let Some(header) = elf.section_header_by_name(id.name()).map_err(message)? {
            elf.section_data(&header).map_err(message)?.0
        } else {
            &[]
        };
        if bytes.len() > MAX_BYTES {
            return Err("a DWARF section exceeds the debugger's size limit".into());
        }
        Ok(EndianSlice::new(bytes, endian))
    })?;
    let mut rows = Vec::new();
    let mut programs = BTreeSet::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next().map_err(message)? {
        let mut unit = dwarf.unit(header).map_err(message)?;
        let Some(program) = unit.line_program.take() else {
            continue;
        };
        if !programs.insert(program.header().offset().0) {
            continue;
        }
        let comp_dir = unit
            .comp_dir
            .map(|dir| dir.to_string().map_err(message))
            .transpose()?
            .unwrap_or("");
        let mut matrix = program.rows();
        let mut files: BTreeMap<u64, String> = BTreeMap::new();
        let mut sequence: Vec<(u64, Option<Position>)> = Vec::new();
        while let Some((header, row)) = matrix.next_row().map_err(message)? {
            let address = row.address();
            if row.end_sequence() {
                finish(map, &sequence, address, &mut rows);
                sequence.clear();
                if rows.len() > MAX_ROWS {
                    return Err("too many source rows".into());
                }
                continue;
            }
            // A row that is not a statement start continues the one before it.
            if !row.is_stmt() {
                continue;
            }
            if sequence.last().is_some_and(|&(last, _)| last > address) {
                return Err("a line sequence runs backwards".into());
            }
            let location = match row.line() {
                None => None,
                Some(line) => {
                    let line =
                        u32::try_from(line.get()).map_err(|_| "a source line is out of range")?;
                    let index = row.file_index();
                    let path = if let Some(path) = files.get(&index) {
                        path.clone()
                    } else {
                        let entry = row.file(header).ok_or("invalid DWARF source file index")?;
                        let path = file_path(&dwarf, &unit, entry, header, comp_dir)?;
                        files.insert(index, path.clone());
                        path
                    };
                    Some((path, line))
                }
            };
            sequence.push((address, location));
            if sequence.len() > MAX_ROWS {
                return Err("too many source rows".into());
            }
        }
        if !sequence.is_empty() {
            return Err("a line sequence has no end row".into());
        }
    }
    Ok(rows)
}

/// The path of the file an entry of the line table's file list names.
fn file_path<'a>(
    dwarf: &Dwarf<EndianSlice<'a, RunTimeEndian>>,
    unit: &gimli::Unit<EndianSlice<'a, RunTimeEndian>>,
    entry: &gimli::FileEntry<EndianSlice<'a, RunTimeEndian>>,
    header: &gimli::LineProgramHeader<EndianSlice<'a, RunTimeEndian>>,
    comp_dir: &str,
) -> Result<String, String> {
    let name = dwarf
        .attr_string(unit, entry.path_name())
        .map_err(message)?
        .to_string()
        .map_err(message)?;
    let directory = entry
        .directory(header)
        .map(|dir| dwarf.attr_string(unit, dir))
        .transpose()
        .map_err(message)?
        .map(|dir| dir.to_string().map_err(message))
        .transpose()?
        .unwrap_or("");
    source_path(name, directory, comp_dir)
}

/// Turn one sequence into rows. A row covers the bytes up to the next statement
/// row, and rows of one line that touch are one row.
fn finish<M: Placement>(
    map: &M,
    sequence: &[(u64, Option<Position>)],
    end: u64,
    rows: &mut Vec<Line<M::Place>>,
) {
    let mut last: Option<(usize, u64)> = None;
    for (index, (address, location)) in sequence.iter().enumerate() {
        let Some((file, line)) = location else {
            last = None;
            continue;
        };
        let next = sequence.get(index + 1).map_or(end, |&(next, _)| next);
        // Rows at one address: the last of them is the line of the instruction.
        if next <= *address {
            continue;
        }
        let Some(place) = map.code(*address) else {
            last = None;
            continue;
        };
        let Ok(len) = u32::try_from(next - address) else {
            last = None;
            continue;
        };
        if let Some((at, reaches)) = last
            && reaches == *address
            && rows[at].file == *file
            && rows[at].line == *line
        {
            rows[at].len = rows[at].len.saturating_add(len);
        } else {
            rows.push(Line {
                file: file.clone(),
                line: *line,
                place,
                len,
            });
            last = Some((rows.len() - 1, *address));
        }
        if let Some((_, reaches)) = &mut last {
            *reaches = next;
        }
    }
}

fn absolute(path: &str) -> bool {
    path.starts_with(['/', '\\'])
        || matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

/// The path of a source file. A file under the compilation directory is named
/// relative to it, which is where a host looks for it beside the image.
fn source_path(name: &str, directory: &str, comp_dir: &str) -> Result<String, String> {
    if name.is_empty() || name.len() + directory.len() > MAX_PATH || name.contains('\0') {
        return Err("invalid or oversized DWARF source path".into());
    }
    let joined = if directory.is_empty() || absolute(name) {
        name.to_string()
    } else {
        format!("{}/{name}", directory.trim_end_matches(['/', '\\']))
    };
    let relative = match joined.strip_prefix(comp_dir) {
        Some(rest) if !comp_dir.is_empty() && rest.starts_with('/') => rest.trim_start_matches('/'),
        _ => joined.as_str(),
    };
    let mut relative = relative;
    while let Some(rest) = relative.strip_prefix("./") {
        relative = rest;
    }
    Ok(relative.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_under_the_compilation_directory_are_relative() {
        assert_eq!(
            source_path("kernel.c", "/work/game", "/work/game").unwrap(),
            "kernel.c"
        );
        assert_eq!(source_path("kernel.c", ".", ".").unwrap(), "kernel.c");
        assert_eq!(
            source_path("src/a.c", "/work/game", "/work/game").unwrap(),
            "src/a.c"
        );
        assert_eq!(
            source_path("/elsewhere/a.h", "/work/game", "/work/game").unwrap(),
            "/elsewhere/a.h"
        );
        assert_eq!(source_path("a.c", "", "").unwrap(), "a.c");
        assert!(source_path("", "/x", "/x").is_err());
    }

    #[test]
    fn linked_addresses_map_to_the_image() {
        let plain = Map {
            image_len: 4096,
            bank_len: 4096,
            banked: false,
        };
        assert_eq!(plain.image(0xf000), Some(0));
        assert_eq!(plain.image(0xfffc), Some(0xffc));
        assert_eq!(plain.image(0xa0), None);
        let banked = Map {
            image_len: 32768,
            bank_len: 2048,
            banked: true,
        };
        assert_eq!(banked.image(0x0101_3008), Some(0x808));
        assert_eq!(banked.image(0x0108_1000), Some(0x4000));
        assert_eq!(banked.image(0xf800), Some(0x7800));
        assert_eq!(banked.image(0xfffc), Some(0x7ffc));
        // Cartridge RAM and a bank the image does not have are no ROM.
        assert_eq!(banked.image(0x0200_1000), None);
        assert_eq!(banked.image(0x01ff_1000), None);
    }

    #[test]
    fn only_a_6502_elf_is_one() {
        let mut header = [0_u8; 20];
        header[..6].copy_from_slice(b"\x7fELF\x01\x01");
        header[18..].copy_from_slice(&MACHINE.to_le_bytes());
        assert!(is_elf(&header));
        header[18] = 0;
        assert!(!is_elf(&header));
        assert!(!is_elf(b"a2600 F000 name\n"));
    }
}
