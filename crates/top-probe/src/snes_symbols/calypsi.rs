// SPDX-License-Identifier: MPL-2.0
//! Calypsi 65816 ELF/DWARF importer (`e_machine = 257` / `EM_65816`).
//!
//! Reads 32-bit little-endian linked ELF executables (`ET_EXEC`) using the
//! workspace's existing `elf` (`=0.8.0`) and `gimli` (`=0.32.3`) crates:
//! - Extracts `.symtab` / `.dynsym` functions, objects, and labels with 24-bit
//!   addresses and optional byte sizes.
//! - Extracts uncompressed DWARF line programs (file, line, column, address,
//!   length). Compressed, truncated, or malformed DWARF sections emit a
//!   structured diagnostic while preserving ELF symbols and never panicking.

use super::{
    ImportError, ImportErrorKind, MAX_BYTES, MAX_PATH, MAX_ROWS, MAX_SYMBOLS, ParsedImport,
    RawSymbol, SnesCpu, SnesImporter, SnesSymbolKind, SymbolDiagnostic, SymbolDiagnosticKind,
    source::{RawSourceFile, RawSourceRow},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Display;
use elf::{ElfBytes, abi, endian::AnyEndian};
use gimli::{
    ColumnType, Dwarf, EndianSlice, FileEntry, LineProgramHeader, RunTimeEndian, Section, Unit,
};

/// Official ELF `e_machine` value for the WDC 65816 / 65C816 (`EM_65816`, `0x0101`).
pub const EM_65816: u16 = 257;

const DWARF32_TOMBSTONE: u64 = 0xffff_fffe;

type DwarfSlice<'a> = EndianSlice<'a, RunTimeEndian>;

#[derive(Clone)]
struct DwarfPos {
    path: String,
    comp_dir: Option<String>,
    line: u32,
    column: Option<u32>,
}

/// Returns `true` if `bytes` begin with a 32-bit little-endian `EM_65816` ELF header.
#[must_use]
pub(super) fn is_calypsi_elf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF")
        && bytes.get(4) == Some(&1)
        && bytes.get(5) == Some(&1)
        && bytes
            .get(18..20)
            .is_some_and(|m| u16::from_le_bytes([m[0], m[1]]) == EM_65816)
}

pub(super) fn parse(origin: &str, bytes: &[u8]) -> Result<ParsedImport, ImportError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImportError {
            importer: SnesImporter::CalypsiElf,
            origin: origin.to_string(),
            kind: ImportErrorKind::TooLarge {
                len: bytes.len(),
                limit: MAX_BYTES,
            },
        });
    }
    if !bytes.starts_with(b"\x7fELF") {
        return Err(ImportError {
            importer: SnesImporter::CalypsiElf,
            origin: origin.to_string(),
            kind: ImportErrorKind::UnrecognizedFormat {
                detail: String::from("missing ELF magic header"),
            },
        });
    }
    let elf = ElfBytes::<AnyEndian>::minimal_parse(bytes).map_err(|err| ImportError {
        importer: SnesImporter::CalypsiElf,
        origin: origin.to_string(),
        kind: ImportErrorKind::MalformedHeader {
            line: None,
            detail: msg(err),
        },
    })?;
    if elf.ehdr.e_machine != EM_65816 {
        return Err(ImportError {
            importer: SnesImporter::CalypsiElf,
            origin: origin.to_string(),
            kind: ImportErrorKind::UnsupportedMachine {
                machine: elf.ehdr.e_machine,
            },
        });
    }
    if elf.ehdr.e_type != abi::ET_EXEC {
        return Err(ImportError {
            importer: SnesImporter::CalypsiElf,
            origin: origin.to_string(),
            kind: ImportErrorKind::MalformedHeader {
                line: None,
                detail: String::from("expected a linked ELF executable (ET_EXEC)"),
            },
        });
    }

    let mut diagnostics = Vec::new();
    let symbols = extract_symbols(&elf, origin, &mut diagnostics)?;
    let zero_is_mapped = elf.section_headers().is_some_and(|headers| {
        headers.iter().any(|h| {
            h.sh_flags & u64::from(abi::SHF_ALLOC) != 0 && h.sh_addr == 0 && h.sh_size != 0
        })
    });

    let (source_files, source_rows) = extract_dwarf(&elf, origin, zero_is_mapped, &mut diagnostics);

    Ok(ParsedImport {
        symbols,
        definitions: Vec::new(),
        source_files,
        source_rows,
        diagnostics,
    })
}

fn extract_symbols(
    elf: &ElfBytes<'_, AnyEndian>,
    origin: &str,
    diagnostics: &mut Vec<SymbolDiagnostic>,
) -> Result<Vec<RawSymbol>, ImportError> {
    let mut found = Vec::new();
    let Some(headers) = elf.section_headers() else {
        return Ok(found);
    };
    let tables = [
        elf.symbol_table()
            .map_err(|err| elf_header_err(origin, err))?,
        elf.dynamic_symbol_table()
            .map_err(|err| elf_header_err(origin, err))?,
    ];
    for (syms, names) in tables.into_iter().flatten() {
        for idx in 0..syms.len() {
            let sym = syms.get(idx).map_err(|err| elf_header_err(origin, err))?;
            if sym.st_shndx == abi::SHN_UNDEF || sym.st_shndx >= abi::SHN_LORESERVE {
                continue;
            }
            let (kind, rank) = match sym.st_symtype() {
                abi::STT_FUNC => (SnesSymbolKind::Function, 0u8),
                abi::STT_OBJECT => (SnesSymbolKind::Object, 0u8),
                abi::STT_NOTYPE => (SnesSymbolKind::Label, 1u8),
                _ => continue,
            };
            let section = headers
                .get(usize::from(sym.st_shndx))
                .map_err(|err| elf_header_err(origin, err))?;
            if section.sh_flags & u64::from(abi::SHF_ALLOC) == 0 {
                continue;
            }
            let Ok(name_idx) = usize::try_from(sym.st_name) else {
                continue;
            };
            let name = names
                .get(name_idx)
                .map_err(|err| elf_header_err(origin, err))?;
            if name.is_empty() || name.starts_with(".L") {
                continue;
            }
            if sym.st_value > u64::from(SnesCpu::Scpu.mask()) {
                diagnostics.push(SymbolDiagnostic {
                    importer: SnesImporter::CalypsiElf,
                    origin: origin.to_string(),
                    kind: SymbolDiagnosticKind::AddressOutOfRange {
                        line: None,
                        name: Some(name.to_string()),
                        address: sym.st_value,
                    },
                });
                continue;
            }
            let Ok(address) = u32::try_from(sym.st_value) else {
                continue;
            };
            if found.len() >= MAX_SYMBOLS {
                return Err(ImportError {
                    importer: SnesImporter::CalypsiElf,
                    origin: origin.to_string(),
                    kind: ImportErrorKind::LimitExceeded {
                        detail: String::from("too many ELF symbols"),
                    },
                });
            }
            let size = (sym.st_size > 0)
                .then(|| u32::try_from(sym.st_size).ok())
                .flatten();
            found.push(RawSymbol {
                cpu: SnesCpu::Scpu,
                name: name.to_string(),
                address,
                size,
                rom_offset: None,
                kind,
                rank,
                importer: SnesImporter::CalypsiElf,
                origin: origin.to_string(),
            });
        }
    }
    Ok(found)
}

fn extract_dwarf(
    elf: &ElfBytes<'_, AnyEndian>,
    origin: &str,
    zero_is_mapped: bool,
    diagnostics: &mut Vec<SymbolDiagnostic>,
) -> (Vec<RawSourceFile>, Vec<RawSourceRow>) {
    match compressed_dwarf_section(elf) {
        Ok(Some(section)) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::CalypsiElf,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::UnsupportedFeature {
                    detail: format!("compressed DWARF ({section}) is unsupported; skipping DWARF"),
                },
            });
            return (Vec::new(), Vec::new());
        }
        Ok(None) => {}
        Err(detail) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::CalypsiElf,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::MalformedDwarf { detail },
            });
            return (Vec::new(), Vec::new());
        }
    }

    match elf.section_header_by_name(".debug_line") {
        Ok(None) => return (Vec::new(), Vec::new()),
        Ok(Some(_)) => {}
        Err(err) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::CalypsiElf,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::MalformedDwarf { detail: msg(err) },
            });
            return (Vec::new(), Vec::new());
        }
    }

    match parse_dwarf_lines(elf, origin, zero_is_mapped, diagnostics) {
        Ok(parsed) => parsed,
        Err(detail) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::CalypsiElf,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::MalformedDwarf { detail },
            });
            (Vec::new(), Vec::new())
        }
    }
}

fn compressed_dwarf_section<'a>(elf: &ElfBytes<'a, AnyEndian>) -> Result<Option<&'a str>, String> {
    let (Some(headers), Some(names)) = elf.section_headers_with_strtab().map_err(msg)? else {
        return Ok(None);
    };
    for header in headers {
        let Ok(name_idx) = usize::try_from(header.sh_name) else {
            continue;
        };
        let name = names.get(name_idx).map_err(msg)?;
        if name.starts_with(".zdebug_")
            || (name.starts_with(".debug_")
                && header.sh_flags & u64::from(abi::SHF_COMPRESSED) != 0)
        {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

fn parse_dwarf_lines(
    elf: &ElfBytes<'_, AnyEndian>,
    origin: &str,
    zero_is_mapped: bool,
    diagnostics: &mut Vec<SymbolDiagnostic>,
) -> Result<(Vec<RawSourceFile>, Vec<RawSourceRow>), String> {
    let endian = match elf.ehdr.endianness {
        AnyEndian::Little => RunTimeEndian::Little,
        AnyEndian::Big => RunTimeEndian::Big,
    };
    let dwarf = Dwarf::load(|id| -> Result<_, String> {
        let bytes = if let Some(header) = elf.section_header_by_name(id.name()).map_err(msg)? {
            elf.section_data(&header).map_err(msg)?.0
        } else {
            &[]
        };
        if bytes.len() > MAX_BYTES {
            return Err(String::from("DWARF section exceeds debugger size limit"));
        }
        Ok(EndianSlice::new(bytes, endian))
    })?;

    let mut source_files = Vec::new();
    let mut seen_files = BTreeSet::new();
    let mut rows = Vec::new();
    let mut programs = BTreeSet::new();
    let mut units = dwarf.units();

    while let Some(header) = units.next().map_err(msg)? {
        let mut unit = dwarf.unit(header).map_err(msg)?;
        let Some(program) = unit.line_program.take() else {
            continue;
        };
        if !programs.insert(program.header().offset().0) {
            continue;
        }
        read_line_program(
            &dwarf,
            &unit,
            program,
            origin,
            zero_is_mapped,
            &mut seen_files,
            &mut source_files,
            &mut rows,
            diagnostics,
        )?;
    }

    if programs.is_empty() && !dwarf.debug_line.reader().is_empty() {
        return Err(String::from(
            "no compilation unit references the DWARF line section",
        ));
    }

    Ok((source_files, rows))
}

struct SequenceSink<'a> {
    origin: &'a str,
    zero_is_mapped: bool,
    rows: &'a mut Vec<RawSourceRow>,
    diagnostics: &'a mut Vec<SymbolDiagnostic>,
}

#[allow(clippy::too_many_arguments)]
fn read_line_program<'a>(
    dwarf: &Dwarf<DwarfSlice<'a>>,
    unit: &Unit<DwarfSlice<'a>>,
    program: gimli::IncompleteLineProgram<DwarfSlice<'a>>,
    origin: &str,
    zero_is_mapped: bool,
    seen_files: &mut BTreeSet<String>,
    source_files: &mut Vec<RawSourceFile>,
    rows: &mut Vec<RawSourceRow>,
    diagnostics: &mut Vec<SymbolDiagnostic>,
) -> Result<(), String> {
    let mut matrix = program.rows();
    let mut file_cache: BTreeMap<u64, (String, Option<String>)> = BTreeMap::new();
    let mut sequence: Vec<(u64, Option<DwarfPos>)> = Vec::new();

    while let Some((header, row)) = matrix.next_row().map_err(msg)? {
        let address = row.address();
        if row.end_sequence() {
            let mut sink = SequenceSink {
                origin,
                zero_is_mapped,
                rows: &mut *rows,
                diagnostics: &mut *diagnostics,
            };
            finish_sequence(&sequence, address, &mut sink)?;
            sequence.clear();
            continue;
        }
        if sequence.last().is_some_and(|&(prev, _)| prev > address) {
            return Err(String::from("DWARF line sequence addresses run backwards"));
        }
        let pos = if let Some(line_nz) = row.line() {
            let line = u32::try_from(line_nz.get())
                .map_err(|_| String::from("DWARF line out of range"))?;
            let column = match row.column() {
                ColumnType::LeftEdge => None,
                ColumnType::Column(col) => u32::try_from(col.get()).ok(),
            };
            let idx = row.file_index();
            let (path, comp_dir) = if let Some(cached) = file_cache.get(&idx) {
                cached.clone()
            } else {
                let entry = row
                    .file(header)
                    .ok_or_else(|| String::from("invalid DWARF source file index"))?;
                let resolved = resolve_dwarf_file(dwarf, unit, entry, header)?;
                if seen_files.insert(resolved.0.clone()) {
                    source_files.push(RawSourceFile {
                        path: resolved.0.clone(),
                        comp_dir: resolved.1.clone(),
                        crc32: None,
                        importer: SnesImporter::CalypsiElf,
                        origin: origin.to_string(),
                    });
                }
                file_cache.insert(idx, resolved.clone());
                resolved
            };
            Some(DwarfPos {
                path,
                comp_dir,
                line,
                column,
            })
        } else {
            None
        };
        sequence.push((address, pos));
        if sequence.len() > MAX_ROWS {
            return Err(String::from("too many DWARF line rows"));
        }
    }
    if !sequence.is_empty() {
        return Err(String::from("DWARF line sequence missing end_sequence row"));
    }
    Ok(())
}

fn finish_sequence(
    sequence: &[(u64, Option<DwarfPos>)],
    end: u64,
    sink: &mut SequenceSink<'_>,
) -> Result<(), String> {
    let Some(&(first, _)) = sequence.first() else {
        return Ok(());
    };
    if is_tombstone(first, sink.zero_is_mapped) {
        return Ok(());
    }
    for (idx, (address, pos)) in sequence.iter().enumerate() {
        let Some(pos) = pos else {
            continue;
        };
        let next = sequence.get(idx + 1).map_or(end, |&(n, _)| n);
        if next <= *address {
            continue;
        }
        if *address > u64::from(SnesCpu::Scpu.mask()) {
            sink.diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::CalypsiElf,
                origin: sink.origin.to_string(),
                kind: SymbolDiagnosticKind::AddressOutOfRange {
                    line: None,
                    name: None,
                    address: *address,
                },
            });
            continue;
        }
        let Ok(addr) = u32::try_from(*address) else {
            continue;
        };
        let len = u32::try_from(next.saturating_sub(*address)).unwrap_or(1);
        if sink.rows.len() >= MAX_ROWS {
            return Err(String::from("too many DWARF line rows"));
        }
        sink.rows.push(RawSourceRow {
            file: pos.path.clone(),
            comp_dir: pos.comp_dir.clone(),
            line: pos.line,
            column: pos.column,
            address: addr,
            len: len.max(1),
            rom_offset: None,
            importer: SnesImporter::CalypsiElf,
            origin: sink.origin.to_string(),
        });
    }
    Ok(())
}

fn resolve_dwarf_file<'a>(
    dwarf: &Dwarf<DwarfSlice<'a>>,
    unit: &Unit<DwarfSlice<'a>>,
    entry: &FileEntry<DwarfSlice<'a>>,
    header: &LineProgramHeader<DwarfSlice<'a>>,
) -> Result<(String, Option<String>), String> {
    let name = dwarf
        .attr_string(unit, entry.path_name())
        .map_err(msg)?
        .to_string()
        .map_err(msg)?;
    let directory = entry
        .directory(header)
        .map(|val| dwarf.attr_string(unit, val))
        .transpose()
        .map_err(msg)?;
    if directory.is_none() && (header.version() >= 5 || entry.directory_index() != 0) {
        return Err(String::from("invalid DWARF source directory index"));
    }
    let dir = directory
        .map(|d| d.to_string().map_err(msg))
        .transpose()?
        .unwrap_or("");
    let comp = unit
        .comp_dir
        .map(|d| d.to_string().map_err(msg))
        .transpose()?
        .unwrap_or("");
    if name.is_empty() || name.len() + dir.len() + comp.len() > MAX_PATH || name.contains('\0') {
        return Err(String::from("invalid or oversized DWARF source path"));
    }
    let from_dir = join_path(if dir == comp { "" } else { dir }, name);
    let path = join_path(comp, &from_dir);
    let comp_dir = (!comp.is_empty()).then(|| comp.to_string());
    Ok((path, comp_dir))
}

fn is_tombstone(address: u64, zero_is_mapped: bool) -> bool {
    (address == 0 && !zero_is_mapped)
        || (DWARF32_TOMBSTONE..=u64::from(u32::MAX)).contains(&address)
        || address >= u64::MAX - 1
}

fn is_absolute(path: &str) -> bool {
    path.starts_with(['/', '\\'])
        || matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

fn join_path(base: &str, path: &str) -> String {
    if base.is_empty() || base == "." || is_absolute(path) {
        return path.to_string();
    }
    format!("{}/{path}", base.trim_end_matches(['/', '\\']))
}

fn elf_header_err(origin: &str, err: impl Display) -> ImportError {
    ImportError {
        importer: SnesImporter::CalypsiElf,
        origin: origin.to_string(),
        kind: ImportErrorKind::MalformedHeader {
            line: None,
            detail: msg(err),
        },
    }
}

fn msg(err: impl Display) -> String {
    err.to_string()
}
