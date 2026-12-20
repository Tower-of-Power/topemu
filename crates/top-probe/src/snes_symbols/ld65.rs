// SPDX-License-Identifier: MPL-2.0
//! `ld65` `--dbgfile` (version 2, pinned `cc65 V2.19` / `V2.18`) importer for
//! 24-bit 65C816 SNES programs.
//!
//! Reads `file`, `seg`, `scope`, `sym`, `span`, and `line` records, resolves
//! 24-bit bank/segment relocations, qualifies scoped and cheap-local symbols,
//! and prioritizes C source lines (`type=1`) over generated assembly lines.

use super::{
    ImportError, ImportErrorKind, MAX_BYTES, MAX_ROWS, MAX_SYMBOLS, ParsedImport, RawSymbol,
    SnesCpu, SnesImporter, SnesSymbolKind, SymbolDiagnostic, SymbolDiagnosticKind,
    source::{RawSourceFile, RawSourceRow},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};

/// Returns `true` if `text` starts with an `ld65` version record (`version\t...`).
#[must_use]
pub(super) fn is_dbg_file(text: &str) -> bool {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| line.starts_with("version\t"))
}

struct Segment {
    start: u64,
    bank: Option<u32>,
    ooffs: Option<u32>,
    is_rw: bool,
}

impl Segment {
    fn runtime_base(&self) -> u64 {
        match self.bank {
            Some(bank) if bank > 0 && bank <= 0xff && self.start <= 0xffff => {
                (u64::from(bank) << 16) | self.start
            }
            _ => self.start,
        }
    }
}

struct Span {
    segment: u32,
    start: u64,
    size: u32,
}

struct Scope {
    name: String,
    parent: Option<u32>,
}

struct Label {
    line_no: usize,
    name: String,
    value: u64,
    segment: Option<u32>,
    scope: Option<u32>,
    parent: Option<u32>,
    is_equ: bool,
}

struct LineRecord {
    line_no: usize,
    file: u32,
    number: u32,
    c_source: bool,
    spans: Vec<u32>,
}

#[derive(Default)]
struct ParsedDb {
    files: BTreeMap<u32, String>,
    segments: BTreeMap<u32, Segment>,
    spans: BTreeMap<u32, Span>,
    scopes: BTreeMap<u32, Scope>,
    labels: BTreeMap<u32, Label>,
    lines: Vec<LineRecord>,
    diagnostics: Vec<SymbolDiagnostic>,
}

pub(super) fn parse(origin: &str, text: &str) -> Result<ParsedImport, ImportError> {
    if text.len() > MAX_BYTES {
        return Err(ImportError {
            importer: SnesImporter::Ld65,
            origin: origin.to_string(),
            kind: ImportErrorKind::TooLarge {
                len: text.len(),
                limit: MAX_BYTES,
            },
        });
    }

    let mut db = ParsedDb::default();
    let mut versioned = false;
    for (idx, record) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = record.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((kind, rest)) = record.split_once('\t') else {
            db.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("missing tab separator in ld65 record"),
                },
            );
            continue;
        };
        let pairs = split_pairs(rest);
        if kind == "version" {
            versioned = true;
            match get_u64(&pairs, "major") {
                Some(2) => {}
                Some(other) => {
                    return Err(ImportError {
                        importer: SnesImporter::Ld65,
                        origin: origin.to_string(),
                        kind: ImportErrorKind::UnsupportedVersion {
                            detail: format!("unsupported ld65 debug info major version {other}"),
                        },
                    });
                }
                None => {
                    return Err(ImportError {
                        importer: SnesImporter::Ld65,
                        origin: origin.to_string(),
                        kind: ImportErrorKind::MalformedHeader {
                            line: Some(line_no),
                            detail: String::from("missing major version in ld65 header"),
                        },
                    });
                }
            }
            continue;
        }
        db.ingest_record(origin, line_no, kind, &pairs)?;
    }

    if !versioned {
        return Err(ImportError {
            importer: SnesImporter::Ld65,
            origin: origin.to_string(),
            kind: ImportErrorKind::MalformedHeader {
                line: None,
                detail: String::from("missing ld65 'version' record"),
            },
        });
    }

    db.build(origin)
}

impl ParsedDb {
    fn push_diag(&mut self, origin: &str, kind: SymbolDiagnosticKind) {
        self.diagnostics.push(SymbolDiagnostic {
            importer: SnesImporter::Ld65,
            origin: origin.to_string(),
            kind,
        });
    }

    fn ingest_record(
        &mut self,
        origin: &str,
        line_no: usize,
        kind: &str,
        pairs: &[(&str, &str)],
    ) -> Result<(), ImportError> {
        match kind {
            "file" => self.ingest_file(origin, line_no, pairs),
            "seg" => self.ingest_seg(origin, line_no, pairs),
            "span" => self.ingest_span(origin, line_no, pairs),
            "scope" => self.ingest_scope(origin, line_no, pairs),
            "sym" => self.ingest_sym(origin, line_no, pairs)?,
            "line" => self.ingest_line(origin, line_no, pairs),
            _ => {}
        }
        Ok(())
    }

    fn ingest_file(&mut self, origin: &str, line_no: usize, pairs: &[(&str, &str)]) {
        let (Some(id), Some(name)) = (get_u32(pairs, "id"), get_quoted(pairs, "name")) else {
            self.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("invalid ld65 file record"),
                },
            );
            return;
        };
        self.files.insert(id, name.to_string());
    }

    fn ingest_seg(&mut self, origin: &str, line_no: usize, pairs: &[(&str, &str)]) {
        let (Some(id), Some(start)) = (get_u32(pairs, "id"), get_u64(pairs, "start")) else {
            self.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("invalid ld65 seg record"),
                },
            );
            return;
        };
        self.segments.insert(
            id,
            Segment {
                start,
                bank: get_u32(pairs, "bank"),
                ooffs: get_u32(pairs, "ooffs"),
                is_rw: get_field(pairs, "type") == Some("rw"),
            },
        );
    }

    fn ingest_span(&mut self, origin: &str, line_no: usize, pairs: &[(&str, &str)]) {
        let (Some(id), Some(segment), Some(start), Some(size)) = (
            get_u32(pairs, "id"),
            get_u32(pairs, "seg"),
            get_u64(pairs, "start"),
            get_u32(pairs, "size"),
        ) else {
            self.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("invalid ld65 span record"),
                },
            );
            return;
        };
        self.spans.insert(
            id,
            Span {
                segment,
                start,
                size,
            },
        );
    }

    fn ingest_scope(&mut self, origin: &str, line_no: usize, pairs: &[(&str, &str)]) {
        let Some(id) = get_u32(pairs, "id") else {
            self.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("invalid ld65 scope record"),
                },
            );
            return;
        };
        self.scopes.insert(
            id,
            Scope {
                name: get_quoted(pairs, "name").unwrap_or("").to_string(),
                parent: get_u32(pairs, "parent"),
            },
        );
    }

    fn ingest_sym(
        &mut self,
        origin: &str,
        line_no: usize,
        pairs: &[(&str, &str)],
    ) -> Result<(), ImportError> {
        if get_field(pairs, "type") == Some("imp") {
            return Ok(());
        }
        let Some(value) = get_u64(pairs, "val") else {
            return Ok(());
        };
        let (Some(id), Some(name)) = (get_u32(pairs, "id"), get_quoted(pairs, "name")) else {
            self.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("invalid ld65 sym record"),
                },
            );
            return Ok(());
        };
        if self.labels.len() >= MAX_SYMBOLS {
            return Err(ImportError {
                importer: SnesImporter::Ld65,
                origin: origin.to_string(),
                kind: ImportErrorKind::LimitExceeded {
                    detail: String::from("too many symbols in ld65 file"),
                },
            });
        }
        self.labels.insert(
            id,
            Label {
                line_no,
                name: name.to_string(),
                value,
                segment: get_u32(pairs, "seg"),
                scope: get_u32(pairs, "scope"),
                parent: get_u32(pairs, "parent"),
                is_equ: get_field(pairs, "type") == Some("equ"),
            },
        );
        Ok(())
    }

    fn ingest_line(&mut self, origin: &str, line_no: usize, pairs: &[(&str, &str)]) {
        let (Some(file), Some(number)) = (get_u32(pairs, "file"), get_u32(pairs, "line")) else {
            self.push_diag(
                origin,
                SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: String::from("invalid ld65 line record"),
                },
            );
            return;
        };
        let spans = get_field(pairs, "span")
            .map(|list| list.split('+').filter_map(parse_u32).collect())
            .unwrap_or_default();
        self.lines.push(LineRecord {
            line_no,
            file,
            number,
            c_source: get_u32(pairs, "type") == Some(1),
            spans,
        });
    }

    fn qualified(&self, label: &Label) -> String {
        let mut chain = Vec::new();
        let mut scope = label.scope;
        while let Some(found) = scope.and_then(|id| self.scopes.get(&id)) {
            if !found.name.is_empty() {
                chain.push(found.name.as_str());
            }
            scope = found.parent;
            if chain.len() > 64 {
                break;
            }
        }
        chain.reverse();
        chain.push(&label.name);
        chain.join("::")
    }

    fn build(mut self, origin: &str) -> Result<ParsedImport, ImportError> {
        let (symbols, definitions) = self.build_symbols(origin);
        let (source_files, source_rows) = self.build_rows(origin)?;
        Ok(ParsedImport {
            symbols,
            definitions,
            source_files,
            source_rows,
            diagnostics: self.diagnostics,
        })
    }

    fn build_symbols(&mut self, origin: &str) -> (Vec<RawSymbol>, Vec<(String, u64)>) {
        let mut symbols = Vec::new();
        let mut definitions = Vec::new();
        let mut diags = Vec::new();
        for label in self.labels.values() {
            let name = match label.parent.and_then(|id| self.labels.get(&id)) {
                Some(parent) => format!("{}:{}", self.qualified(parent), label.name),
                None => self.qualified(label),
            };
            if label.is_equ && label.segment.is_none() {
                definitions.push((name, label.value));
                continue;
            }
            let (addr, rom_offset) = match label.segment {
                Some(seg_id) => match self.segments.get(&seg_id) {
                    Some(seg) => {
                        let base = seg.runtime_base();
                        let relocated = match seg.bank {
                            Some(bank) if bank > 0 && bank <= 0xff && label.value <= 0xffff => {
                                (u64::from(bank) << 16) | label.value
                            }
                            _ => label.value,
                        };
                        let rom = seg.ooffs.and_then(|ooffs| {
                            let rel = relocated.checked_sub(base)?;
                            let rel_u32 = u32::try_from(rel).ok()?;
                            ooffs.checked_add(rel_u32)
                        });
                        (relocated, rom)
                    }
                    None => {
                        diags.push(SymbolDiagnostic {
                            importer: SnesImporter::Ld65,
                            origin: origin.to_string(),
                            kind: SymbolDiagnosticKind::UnresolvedReference {
                                line: Some(label.line_no),
                                detail: format!("symbol '{name}' references unknown seg {seg_id}"),
                            },
                        });
                        (label.value, None)
                    }
                },
                None => (label.value, None),
            };
            if addr > u64::from(SnesCpu::Scpu.mask()) {
                diags.push(SymbolDiagnostic {
                    importer: SnesImporter::Ld65,
                    origin: origin.to_string(),
                    kind: SymbolDiagnosticKind::AddressOutOfRange {
                        line: Some(label.line_no),
                        name: Some(name),
                        address: addr,
                    },
                });
                continue;
            }
            if let Ok(address) = u32::try_from(addr) {
                symbols.push(RawSymbol {
                    cpu: SnesCpu::Scpu,
                    name,
                    address,
                    size: None,
                    rom_offset,
                    kind: SnesSymbolKind::Label,
                    rank: 0,
                    importer: SnesImporter::Ld65,
                    origin: origin.to_string(),
                });
            }
        }
        self.diagnostics.extend(diags);
        (symbols, definitions)
    }

    fn build_rows(
        &mut self,
        origin: &str,
    ) -> Result<(Vec<RawSourceFile>, Vec<RawSourceRow>), ImportError> {
        let mut c_covered: BTreeMap<(u32, u64), u64> = BTreeMap::new();
        for line in self.lines.iter().filter(|line| line.c_source) {
            for span in line.spans.iter().filter_map(|id| self.spans.get(id)) {
                let end = c_covered.entry((span.segment, span.start)).or_insert(0);
                *end = (*end).max(span.start.saturating_add(u64::from(span.size)));
            }
        }
        let mut registered_files = BTreeSet::new();
        let mut source_files = Vec::new();
        let mut source_rows = Vec::new();
        let mut diags = Vec::new();

        for pass_c in [true, false] {
            for line in self.lines.iter().filter(|line| line.c_source == pass_c) {
                let Some(path) = self.files.get(&line.file) else {
                    diags.push(SymbolDiagnostic {
                        importer: SnesImporter::Ld65,
                        origin: origin.to_string(),
                        kind: SymbolDiagnosticKind::UnresolvedReference {
                            line: Some(line.line_no),
                            detail: format!("line record references unknown file {}", line.file),
                        },
                    });
                    continue;
                };
                if registered_files.insert(line.file) {
                    source_files.push(RawSourceFile {
                        path: path.clone(),
                        comp_dir: None,
                        crc32: None,
                        importer: SnesImporter::Ld65,
                        origin: origin.to_string(),
                    });
                }
                for &span_id in &line.spans {
                    self.emit_line_span(
                        origin,
                        line,
                        path,
                        span_id,
                        pass_c,
                        &c_covered,
                        &mut source_rows,
                        &mut diags,
                    )?;
                }
            }
        }
        self.diagnostics.extend(diags);
        Ok((source_files, source_rows))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_line_span(
        &self,
        origin: &str,
        line: &LineRecord,
        path: &str,
        span_id: u32,
        pass_c: bool,
        c_covered: &BTreeMap<(u32, u64), u64>,
        source_rows: &mut Vec<RawSourceRow>,
        diags: &mut Vec<SymbolDiagnostic>,
    ) -> Result<(), ImportError> {
        let Some(span) = self.spans.get(&span_id) else {
            diags.push(SymbolDiagnostic {
                importer: SnesImporter::Ld65,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::UnresolvedReference {
                    line: Some(line.line_no),
                    detail: format!("line record references unknown span {span_id}"),
                },
            });
            return Ok(());
        };
        if !pass_c && span_inside_c(c_covered, span) {
            return Ok(());
        }
        if span.size == 0 {
            return Ok(());
        }
        let Some(seg) = self.segments.get(&span.segment) else {
            diags.push(SymbolDiagnostic {
                importer: SnesImporter::Ld65,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::UnresolvedReference {
                    line: Some(line.line_no),
                    detail: format!("span {span_id} references unknown seg {}", span.segment),
                },
            });
            return Ok(());
        };
        if seg.is_rw && seg.ooffs.is_none() {
            return Ok(());
        }
        let addr = seg.runtime_base().saturating_add(span.start);
        if addr > u64::from(SnesCpu::Scpu.mask()) {
            diags.push(SymbolDiagnostic {
                importer: SnesImporter::Ld65,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::AddressOutOfRange {
                    line: Some(line.line_no),
                    name: None,
                    address: addr,
                },
            });
            return Ok(());
        }
        if source_rows.len() >= MAX_ROWS {
            return Err(ImportError {
                importer: SnesImporter::Ld65,
                origin: origin.to_string(),
                kind: ImportErrorKind::LimitExceeded {
                    detail: String::from("too many source rows in ld65 file"),
                },
            });
        }
        if let Ok(address) = u32::try_from(addr) {
            let rom_offset = seg.ooffs.and_then(|ooffs| {
                u32::try_from(span.start)
                    .ok()
                    .and_then(|rel| ooffs.checked_add(rel))
            });
            source_rows.push(RawSourceRow {
                file: path.to_string(),
                comp_dir: None,
                line: line.number,
                column: None,
                address,
                len: span.size,
                rom_offset,
                importer: SnesImporter::Ld65,
                origin: origin.to_string(),
            });
        }
        Ok(())
    }
}

fn span_inside_c(c_covered: &BTreeMap<(u32, u64), u64>, span: &Span) -> bool {
    c_covered
        .range(..=(span.segment, span.start))
        .next_back()
        .is_some_and(|(&(seg, _), &end)| {
            seg == span.segment && span.start.saturating_add(u64::from(span.size)) <= end
        })
}

fn split_pairs(rest: &str) -> Vec<(&str, &str)> {
    let mut pairs = Vec::new();
    let (mut start, mut quoted) = (0usize, false);
    for (index, byte) in rest.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b',' if !quoted => {
                if let Some(pair) = rest[start..index].split_once('=') {
                    pairs.push(pair);
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    if let Some(pair) = rest[start..].split_once('=') {
        pairs.push(pair);
    }
    pairs
}

fn get_field<'a>(pairs: &[(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find_map(|&(name, value)| (name == key).then_some(value))
}

fn get_quoted<'a>(pairs: &[(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    get_field(pairs, key)?.strip_prefix('"')?.strip_suffix('"')
}

fn parse_u64(value: &str) -> Option<u64> {
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()
    } else {
        value.parse().ok()
    }
}

fn parse_u32(value: &str) -> Option<u32> {
    u32::try_from(parse_u64(value)?).ok()
}

fn get_u64(pairs: &[(&str, &str)], key: &str) -> Option<u64> {
    parse_u64(get_field(pairs, key)?)
}

fn get_u32(pairs: &[(&str, &str)], key: &str) -> Option<u32> {
    parse_u32(get_field(pairs, key)?)
}
