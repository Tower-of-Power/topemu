// SPDX-License-Identifier: MPL-2.0

use ::elf::{ElfBytes, abi, endian::AnyEndian, file::Class};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use core::{fmt::Display, ops::Range};
use gimli::{Dwarf, EndianSlice, FileEntry, LineProgramHeader, RunTimeEndian, Section, Unit};

use super::{
    ADDRESS_LIMIT, MAX_NAME, MAX_RECORDS, ParseResult, Parsed, SourceLine, map, normalize_path,
};

type ArmElf<'a> = ElfBytes<'a, AnyEndian>;
type Reader<'a> = EndianSlice<'a, RunTimeEndian>;

pub(super) fn parse(bytes: &[u8]) -> ParseResult<Parsed> {
    let elf = ArmElf::minimal_parse(bytes).map_err(message)?;
    let hdr = &elf.ehdr;
    if hdr.class != Class::ELF32 || hdr.e_machine != abi::EM_ARM || hdr.e_type != abi::ET_EXEC {
        return Err("expected a linked ARM ELF32 executable".into());
    }
    let mut parsed = Parsed::default();
    symbols(&elf, &mut parsed)?;
    match source(&elf) {
        Ok(lines) => parsed.lines = lines,
        Err(error) => parsed.warning = Some(format!("DWARF lines skipped: {error}")),
    }
    Ok(parsed)
}

fn symbols(elf: &ArmElf<'_>, parsed: &mut Parsed) -> ParseResult<()> {
    let Some(headers) = elf.section_headers() else {
        return Ok(());
    };
    let tables = [
        elf.symbol_table().map_err(message)?,
        elf.dynamic_symbol_table().map_err(message)?,
    ];
    for (table, strings) in tables.into_iter().flatten() {
        for index in 0..table.len() {
            let symbol = table.get(index).map_err(message)?;
            let kind = symbol.st_symtype();
            if symbol.st_shndx == abi::SHN_UNDEF
                || symbol.st_shndx >= abi::SHN_LORESERVE
                || !matches!(kind, abi::STT_FUNC | abi::STT_OBJECT | abi::STT_NOTYPE)
                || (kind == abi::STT_FUNC && symbol.st_value & 1 != 0)
            {
                continue;
            }
            let section = headers.get(usize::from(symbol.st_shndx)).map_err(message)?;
            if section.sh_flags & u64::from(abi::SHF_ALLOC) == 0 {
                continue;
            }
            let name_offset = usize::try_from(symbol.st_name).map_err(message)?;
            let name = strings.get(name_offset).map_err(message)?;
            if !name.is_empty() && !name.starts_with(".L") && !map::mapping_symbol(name) {
                parsed.symbol(name, u32::try_from(symbol.st_value).map_err(message)?)?;
            }
        }
    }
    Ok(())
}

fn source(elf: &ArmElf<'_>) -> ParseResult<Vec<SourceLine>> {
    if elf
        .section_header_by_name(".zdebug_line")
        .map_err(message)?
        .is_some()
    {
        return Err("compressed DWARF line section".into());
    }
    if dwarf_bytes(elf, ".debug_line")?.is_empty() {
        return Ok(Vec::new());
    }
    let order = match elf.ehdr.endianness {
        AnyEndian::Big => RunTimeEndian::Big,
        AnyEndian::Little => RunTimeEndian::Little,
    };
    let dwarf =
        Dwarf::load(|id| dwarf_bytes(elf, id.name()).map(|bytes| EndianSlice::new(bytes, order)))?;
    let code: Vec<_> = elf
        .section_headers()
        .into_iter()
        .flatten()
        .filter(|header| {
            header.sh_flags & u64::from(abi::SHF_EXECINSTR) != 0
                && header.sh_flags & u64::from(abi::SHF_ALLOC) != 0
        })
        .map(|header| {
            header.sh_addr
                ..header
                    .sh_addr
                    .saturating_add(header.sh_size)
                    .min(ADDRESS_LIMIT)
        })
        .collect();
    let mut result = Vec::new();
    let mut programs = BTreeSet::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next().map_err(message)? {
        let mut unit = dwarf.unit(header).map_err(message)?;
        let program = unit
            .line_program
            .take()
            .filter(|program| programs.insert(program.header().offset().0));
        if let Some(program) = program {
            read_program(&dwarf, &unit, program, &code, &mut result)?;
        }
    }
    if programs.is_empty() {
        return Err("no compilation unit references .debug_line".into());
    }
    Ok(result)
}

fn dwarf_bytes<'a>(elf: &ArmElf<'a>, name: &str) -> ParseResult<&'a [u8]> {
    let Some(header) = elf.section_header_by_name(name).map_err(message)? else {
        return Ok(&[]);
    };
    let (bytes, compression) = elf.section_data(&header).map_err(message)?;
    if compression.is_some() {
        return Err(format!("compressed section {name}"));
    }
    Ok(bytes)
}

fn read_program<'a>(
    dwarf: &Dwarf<Reader<'a>>,
    unit: &Unit<Reader<'a>>,
    program: gimli::IncompleteLineProgram<Reader<'a>>,
    code: &[Range<u64>],
    result: &mut Vec<SourceLine>,
) -> ParseResult<()> {
    let mut matrix = program.rows();
    let mut files = BTreeMap::<u64, Arc<str>>::new();
    let mut previous = None;
    let mut pending = Vec::new();
    while let Some((header, row)) = matrix.next_row().map_err(message)? {
        let address = row.address();
        if let Some(start) = previous {
            if address < start {
                return Err("DWARF line addresses run backwards".into());
            }
            if address > start {
                finish_rows(&mut pending, result, code, start, address);
            }
        }
        if row.end_sequence() {
            pending.clear();
            previous = None;
            continue;
        }
        previous = Some(address);
        let Some(line) = row.line() else { continue };
        let Ok(start) = u32::try_from(address) else {
            continue;
        };
        if row.isa() == 1 || !code.iter().any(|section| section.contains(&address)) {
            continue;
        }
        let file = if let Some(path) = files.get(&row.file_index()) {
            Arc::clone(path)
        } else {
            let entry = row.file(header).ok_or("invalid DWARF file index")?;
            let path = source_path(dwarf, unit, entry, header)?;
            files.insert(row.file_index(), Arc::clone(&path));
            path
        };
        if pending.len() + result.len() >= MAX_RECORDS {
            return Err("too many DWARF lines".into());
        }
        pending.push(SourceLine {
            file,
            line: u32::try_from(line.get()).map_err(message)?,
            start,
            end: address,
            statement: row.is_stmt(),
        });
    }
    if previous.is_some() {
        return Err("DWARF line sequence has no end row".into());
    }
    Ok(())
}

fn finish_rows(
    pending: &mut Vec<SourceLine>,
    result: &mut Vec<SourceLine>,
    code: &[Range<u64>],
    start: u64,
    next: u64,
) {
    // At repeated PCs the last matrix row is used for display, while all
    // statements at that PC remain available for breakpoint lookup.
    if let Some(section) = code.iter().find(|section| section.contains(&start)) {
        result.extend(pending.drain(..).rev().map(|mut row| {
            row.end = next.min(section.end);
            row
        }));
    } else {
        pending.clear();
    }
}

fn source_path<'a>(
    dwarf: &Dwarf<Reader<'a>>,
    unit: &Unit<Reader<'a>>,
    file: &FileEntry<Reader<'a>>,
    header: &LineProgramHeader<Reader<'a>>,
) -> ParseResult<Arc<str>> {
    let name = dwarf.attr_string(unit, file.path_name()).map_err(message)?;
    let name = name.to_string().map_err(message)?;
    let dir = file
        .directory(header)
        .map(|attribute| dwarf.attr_string(unit, attribute))
        .transpose()
        .map_err(message)?;
    let directory = dir
        .as_ref()
        .map(Reader::to_string)
        .transpose()
        .map_err(message)?
        .unwrap_or("");
    let compilation = unit
        .comp_dir
        .as_ref()
        .map(Reader::to_string)
        .transpose()
        .map_err(message)?
        .unwrap_or("");
    if name.is_empty() || name.len() + directory.len() + compilation.len() > MAX_NAME {
        return Err("invalid or oversized DWARF source path".into());
    }
    let base = join(
        compilation,
        if directory == compilation {
            ""
        } else {
            directory
        },
    );
    Ok(normalize_path(&join(&base, name)).into())
}

fn join(base: &str, path: &str) -> String {
    if base.is_empty()
        || base == "."
        || path.starts_with(['/', '\\'])
        || path.as_bytes().get(1) == Some(&b':')
    {
        return path.into();
    }
    if path.is_empty() || path == "." {
        return base.into();
    }
    format!("{}/{path}", base.trim_end_matches(['/', '\\']))
}

fn message(error: impl Display) -> String {
    error.to_string()
}
