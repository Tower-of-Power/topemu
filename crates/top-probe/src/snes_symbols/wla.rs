// SPDX-License-Identifier: MPL-2.0
//! `WLA-DX` `.sym` importer (pinned `wla-dx a8880e7`, versions 1 through 3).
//!
//! Parses `[information]`, `[labels]`, `[definitions]`, `[source files]`,
//! `[source files v2]`, `[addr-to-line mapping]`, and `[addr-to-line mapping v2]`,
//! cleanly skipping benign metadata sections (`[sections]`, `[ramsections]`,
//! `[rom checksum]`, `[header]`, `[breakpoints]`, `[comments]`).

use super::{
    ImportError, ImportErrorKind, MAX_BYTES, MAX_ROWS, MAX_SYMBOLS, ParsedImport, RawSymbol,
    SnesCpu, SnesImporter, SnesSymbolKind, SymbolDiagnostic, SymbolDiagnosticKind, hex_u8, hex_u16,
    hex_u32, hex_u64,
    source::{RawSourceFile, RawSourceRow},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Section {
    None,
    Information,
    Labels,
    Definitions,
    SourceFilesV1,
    SourceFilesV2,
    AddrToLineV1,
    AddrToLineV2,
    Ignored,
}

struct MappingEntry {
    address: u32,
    rom_offset: Option<u32>,
    file: Option<String>,
    line: u32,
}

/// Returns `true` if `text` contains a recognised `WLA-DX` `.sym` section header.
#[must_use]
pub(crate) fn is_wla_sym(text: &str) -> bool {
    text.lines().any(|raw| {
        let trimmed = raw.trim();
        matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "[information]"
                | "[labels]"
                | "[symbols]"
                | "[definitions]"
                | "[source files]"
                | "[source files v2]"
                | "[addr-to-line mapping]"
                | "[addr-to-line mapping v2]"
        )
    })
}

pub(crate) fn parse(
    origin: &str,
    text: &str,
    cpu: SnesCpu,
    importer: SnesImporter,
) -> Result<ParsedImport, ImportError> {
    if text.len() > MAX_BYTES {
        return Err(ImportError {
            importer,
            origin: origin.to_string(),
            kind: ImportErrorKind::TooLarge {
                len: text.len(),
                limit: MAX_BYTES,
            },
        });
    }

    let mut parser = WlaParser::new(origin, cpu, importer);
    parser.read_lines(text)?;
    parser.finish()
}

struct WlaParser<'a> {
    origin: &'a str,
    cpu: SnesCpu,
    importer: SnesImporter,
    section: Section,
    saw_known_section: bool,
    warned_sections: BTreeSet<String>,
    symbols: Vec<RawSymbol>,
    definitions: Vec<(String, u64)>,
    file_table: BTreeMap<(u16, u16), String>,
    source_files: Vec<RawSourceFile>,
    mappings: Vec<MappingEntry>,
    diagnostics: Vec<SymbolDiagnostic>,
}

impl<'a> WlaParser<'a> {
    fn new(origin: &'a str, cpu: SnesCpu, importer: SnesImporter) -> Self {
        Self {
            origin,
            cpu,
            importer,
            section: Section::None,
            saw_known_section: false,
            warned_sections: BTreeSet::new(),
            symbols: Vec::new(),
            definitions: Vec::new(),
            file_table: BTreeMap::new(),
            source_files: Vec::new(),
            mappings: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn push_diag(&mut self, kind: SymbolDiagnosticKind) {
        self.diagnostics.push(SymbolDiagnostic {
            importer: self.importer,
            origin: self.origin.to_string(),
            kind,
        });
    }

    fn read_lines(&mut self, text: &str) -> Result<(), ImportError> {
        for (idx, raw) in text.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                self.enter_section(trimmed);
                continue;
            }
            match self.section {
                Section::None => {
                    self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                        line: Some(line_no),
                        detail: String::from("entry outside any WLA-DX section"),
                    });
                }
                Section::Information | Section::Ignored => {}
                Section::Labels => self.parse_label(line_no, trimmed)?,
                Section::Definitions => self.parse_definition(line_no, trimmed),
                Section::SourceFilesV1 => self.parse_source_file_v1(line_no, trimmed),
                Section::SourceFilesV2 => self.parse_source_file_v2(line_no, trimmed),
                Section::AddrToLineV1 => self.parse_mapping_v1(line_no, trimmed)?,
                Section::AddrToLineV2 => self.parse_mapping_v2(line_no, trimmed)?,
            }
        }
        Ok(())
    }

    fn enter_section(&mut self, header: &str) {
        let lower = header.to_ascii_lowercase();
        self.section = match lower.as_str() {
            "[information]" => {
                self.saw_known_section = true;
                Section::Information
            }
            "[labels]" | "[symbols]" => {
                self.saw_known_section = true;
                Section::Labels
            }
            "[definitions]" => {
                self.saw_known_section = true;
                Section::Definitions
            }
            "[source files]" => {
                self.saw_known_section = true;
                Section::SourceFilesV1
            }
            "[source files v2]" => {
                self.saw_known_section = true;
                Section::SourceFilesV2
            }
            "[addr-to-line mapping]" => {
                self.saw_known_section = true;
                Section::AddrToLineV1
            }
            "[addr-to-line mapping v2]" => {
                self.saw_known_section = true;
                Section::AddrToLineV2
            }
            "[sections]" | "[ramsections]" | "[rom checksum]" | "[header]" | "[breakpoints]"
            | "[comments]" | "[symbol-file]" => {
                self.saw_known_section = true;
                Section::Ignored
            }
            _ => {
                if self.warned_sections.insert(lower) {
                    self.push_diag(SymbolDiagnosticKind::UnsupportedFeature {
                        detail: format!("unknown WLA-DX section {header}"),
                    });
                }
                Section::Ignored
            }
        };
    }

    fn parse_label(&mut self, line_no: usize, line: &str) -> Result<(), ImportError> {
        let body = strip_semicolon_comment(line);
        let mut parts = body.split_whitespace();
        let Some(addr_tok) = parts.next() else {
            return Ok(());
        };
        let Some(name) = parts.next() else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("missing label name"),
            });
            return Ok(());
        };
        if parts.next().is_some() {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("unexpected trailing tokens after label"),
            });
            return Ok(());
        }
        let Some(address) = self.parse_cpu_address(line_no, addr_tok, Some(name)) else {
            return Ok(());
        };
        if self.symbols.len() >= MAX_SYMBOLS {
            return Err(ImportError {
                importer: self.importer,
                origin: self.origin.to_string(),
                kind: ImportErrorKind::LimitExceeded {
                    detail: String::from("too many symbols"),
                },
            });
        }
        self.symbols.push(RawSymbol {
            cpu: self.cpu,
            name: name.to_string(),
            address,
            size: None,
            rom_offset: None,
            kind: SnesSymbolKind::Label,
            rank: 0,
            importer: self.importer,
            origin: self.origin.to_string(),
        });
        Ok(())
    }

    fn parse_definition(&mut self, line_no: usize, line: &str) {
        let body = strip_semicolon_comment(line);
        let mut parts = body.split_whitespace();
        let Some(val_tok) = parts.next() else {
            return;
        };
        let Some(name) = parts.next() else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("missing definition name"),
            });
            return;
        };
        if parts.next().is_some() {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("unexpected trailing tokens in definition"),
            });
            return;
        }
        let Some(value) = hex_u64(val_tok) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid definition value '{val_tok}'"),
            });
            return;
        };
        self.definitions.push((name.to_string(), value));
    }

    fn parse_source_file_v1(&mut self, line_no: usize, line: &str) {
        let Some((id_tok, rest)) = split_first_ws(line) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("malformed [source files] entry"),
            });
            return;
        };
        let Some((crc_tok, path_raw)) = split_first_ws(rest) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("missing path in [source files] entry"),
            });
            return;
        };
        let Some(file_id) = hex_u16(id_tok) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid source file ID '{id_tok}'"),
            });
            return;
        };
        let Some(crc32) = hex_u32(crc_tok) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid source file CRC32 '{crc_tok}'"),
            });
            return;
        };
        self.register_source_file(line_no, 0, file_id, crc32, path_raw.trim());
    }

    fn parse_source_file_v2(&mut self, line_no: usize, line: &str) {
        let Some((id_tok, rest)) = split_first_ws(line) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("malformed [source files v2] entry"),
            });
            return;
        };
        let Some((crc_tok, path_raw)) = split_first_ws(rest) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("missing path in [source files v2] entry"),
            });
            return;
        };
        let Some((obj_tok, file_tok)) = id_tok.split_once(':') else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("expected OOOO:FFFF source ID, got '{id_tok}'"),
            });
            return;
        };
        let (Some(obj_id), Some(file_id)) = (hex_u16(obj_tok), hex_u16(file_tok)) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid source file ID '{id_tok}'"),
            });
            return;
        };
        let Some(crc32) = hex_u32(crc_tok) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid source file CRC32 '{crc_tok}'"),
            });
            return;
        };
        self.register_source_file(line_no, obj_id, file_id, crc32, path_raw.trim());
    }

    fn register_source_file(
        &mut self,
        line_no: usize,
        obj_id: u16,
        file_id: u16,
        crc32: u32,
        path: &str,
    ) {
        if path.is_empty() {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("empty source file path"),
            });
            return;
        }
        let path_owned = path.to_string();
        self.file_table
            .insert((obj_id, file_id), path_owned.clone());
        self.source_files.push(RawSourceFile {
            path: path_owned,
            comp_dir: None,
            crc32: Some(crc32),
            importer: self.importer,
            origin: self.origin.to_string(),
        });
    }

    fn parse_mapping_v1(&mut self, line_no: usize, line: &str) -> Result<(), ImportError> {
        let body = strip_semicolon_comment(line);
        let mut parts = body.split_whitespace();
        let (Some(addr_tok), Some(loc_tok), None) = (parts.next(), parts.next(), parts.next())
        else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("expected 'BB:OOOO FFFF:LLLL' in [addr-to-line mapping]"),
            });
            return Ok(());
        };
        let Some(address) = self.parse_cpu_address(line_no, addr_tok, None) else {
            return Ok(());
        };
        let Some((file_tok, line_tok)) = loc_tok.split_once(':') else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid source reference '{loc_tok}'"),
            });
            return Ok(());
        };
        let (Some(file_id), Some(src_line)) = (hex_u16(file_tok), hex_u32(line_tok)) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid file:line hex pair '{loc_tok}'"),
            });
            return Ok(());
        };
        self.push_mapping(line_no, address, None, 0, file_id, src_line)
    }

    fn parse_mapping_v2(&mut self, line_no: usize, line: &str) -> Result<(), ImportError> {
        let body = strip_semicolon_comment(line);
        let mut parts = body.split_whitespace();
        let (Some(rom_tok), Some(bank_off_tok), Some(cpu_tok), Some(loc_tok), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from(
                    "expected 'ROMADDR BB:OFFSET CPUADDR OOOO:FFFF:LLLLLLLL' in [addr-to-line mapping v2]",
                ),
            });
            return Ok(());
        };
        let Some(rom_offset) = hex_u32(rom_tok) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid ROM address '{rom_tok}'"),
            });
            return Ok(());
        };
        let Some((bank_tok, offset_tok)) = bank_off_tok.split_once(':') else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid bank:offset '{bank_off_tok}'"),
            });
            return Ok(());
        };
        let (Some(bank), Some(_offset), Some(cpu_addr)) =
            (hex_u8(bank_tok), hex_u16(offset_tok), hex_u16(cpu_tok))
        else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid bank/address '{bank_off_tok} {cpu_tok}'"),
            });
            return Ok(());
        };
        let address = match self.cpu {
            SnesCpu::Scpu => (u32::from(bank) << 16) | u32::from(cpu_addr),
            SnesCpu::Spc700 => {
                if bank != 0 {
                    let full = (u64::from(bank) << 16) | u64::from(cpu_addr);
                    self.push_diag(SymbolDiagnosticKind::AddressOutOfRange {
                        line: Some(line_no),
                        name: None,
                        address: full,
                    });
                    return Ok(());
                }
                u32::from(cpu_addr)
            }
        };
        let mut loc_parts = loc_tok.split(':');
        let (Some(obj_tok), Some(file_tok), Some(src_line_tok), None) = (
            loc_parts.next(),
            loc_parts.next(),
            loc_parts.next(),
            loc_parts.next(),
        ) else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid OOOO:FFFF:LLLLLLLL reference '{loc_tok}'"),
            });
            return Ok(());
        };
        let (Some(obj_id), Some(file_id), Some(src_line)) =
            (hex_u16(obj_tok), hex_u16(file_tok), hex_u32(src_line_tok))
        else {
            self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: format!("invalid hex in source reference '{loc_tok}'"),
            });
            return Ok(());
        };
        self.push_mapping(
            line_no,
            address,
            Some(rom_offset),
            obj_id,
            file_id,
            src_line,
        )
    }

    fn push_mapping(
        &mut self,
        line_no: usize,
        address: u32,
        rom_offset: Option<u32>,
        obj_id: u16,
        file_id: u16,
        src_line: u32,
    ) -> Result<(), ImportError> {
        if self.mappings.len() >= MAX_ROWS {
            return Err(ImportError {
                importer: self.importer,
                origin: self.origin.to_string(),
                kind: ImportErrorKind::LimitExceeded {
                    detail: String::from("too many address-to-line entries"),
                },
            });
        }
        if src_line == 0 {
            self.mappings.push(MappingEntry {
                address,
                rom_offset,
                file: None,
                line: 0,
            });
            return Ok(());
        }
        let Some(file_path) = self.file_table.get(&(obj_id, file_id)).cloned() else {
            self.push_diag(SymbolDiagnosticKind::UnresolvedReference {
                line: Some(line_no),
                detail: format!("unknown source file {obj_id:04X}:{file_id:04X}"),
            });
            return Ok(());
        };
        self.mappings.push(MappingEntry {
            address,
            rom_offset,
            file: Some(file_path),
            line: src_line,
        });
        Ok(())
    }

    fn parse_cpu_address(
        &mut self,
        line_no: usize,
        token: &str,
        name: Option<&str>,
    ) -> Option<u32> {
        if let Some((bank_tok, off_tok)) = token.split_once(':') {
            let Some(bank) = hex_u64(bank_tok) else {
                self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: format!("invalid bank '{bank_tok}'"),
                });
                return None;
            };
            let Some(offset) = hex_u64(off_tok) else {
                self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: format!("invalid offset '{off_tok}'"),
                });
                return None;
            };
            if offset > 0xffff || bank > 0xff {
                let raw_addr = bank.saturating_mul(0x1_0000).saturating_add(offset);
                self.push_diag(SymbolDiagnosticKind::AddressOutOfRange {
                    line: Some(line_no),
                    name: name.map(ToString::to_string),
                    address: raw_addr,
                });
                return None;
            }
            let full = (bank << 16) | offset;
            if full > u64::from(self.cpu.mask()) {
                self.push_diag(SymbolDiagnosticKind::AddressOutOfRange {
                    line: Some(line_no),
                    name: name.map(ToString::to_string),
                    address: full,
                });
                return None;
            }
            return u32::try_from(full).ok();
        }
        if self.cpu == SnesCpu::Spc700 {
            let Some(raw) = hex_u64(token) else {
                self.push_diag(SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: format!("invalid SPC700 address '{token}'"),
                });
                return None;
            };
            if raw > u64::from(self.cpu.mask()) {
                self.push_diag(SymbolDiagnosticKind::AddressOutOfRange {
                    line: Some(line_no),
                    name: name.map(ToString::to_string),
                    address: raw,
                });
                return None;
            }
            return u32::try_from(raw).ok();
        }
        self.push_diag(SymbolDiagnosticKind::MalformedRecord {
            line: Some(line_no),
            detail: format!("expected BB:OOOO address, got '{token}'"),
        });
        None
    }

    fn finish(self) -> Result<ParsedImport, ImportError> {
        if !self.saw_known_section && self.symbols.is_empty() {
            return Err(ImportError {
                importer: self.importer,
                origin: self.origin.to_string(),
                kind: ImportErrorKind::UnrecognizedFormat {
                    detail: String::from("missing WLA-DX section header"),
                },
            });
        }
        let mut source_rows = Vec::new();
        for (idx, entry) in self.mappings.iter().enumerate() {
            let Some(file) = entry.file.as_ref() else {
                continue;
            };
            let len = self
                .mappings
                .get(idx + 1)
                .filter(|next| {
                    (next.address >> 16) == (entry.address >> 16) && next.address > entry.address
                })
                .map_or(1, |next| next.address - entry.address);
            source_rows.push(RawSourceRow {
                file: file.clone(),
                comp_dir: None,
                line: entry.line,
                column: None,
                address: entry.address,
                len,
                rom_offset: entry.rom_offset,
                importer: self.importer,
                origin: self.origin.to_string(),
            });
        }
        Ok(ParsedImport {
            symbols: self.symbols,
            definitions: self.definitions,
            source_files: self.source_files,
            source_rows,
            diagnostics: self.diagnostics,
        })
    }
}

fn strip_semicolon_comment(line: &str) -> &str {
    line.split(';').next().unwrap_or(line).trim()
}

fn split_first_ws(input: &str) -> Option<(&str, &str)> {
    let trimmed = input.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let split = trimmed.find(char::is_whitespace)?;
    let (head, tail) = trimmed.split_at(split);
    Some((head, tail.trim_start()))
}
